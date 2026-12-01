//! L1 codec parity on the recorded corpus (docs/proposed/BOT-RUST-v1.md section 4, format: docs/proposed/bot-rust/corpus.md): every `in`
//! body decodes to its recorded object, every `out` object encodes to its recorded bytes. Reads AIPBOT_CORPUS (scripts/bot/test.sh mounts
//! /mnt/data/forgeaip-play/corpus at /corpus); skips when it is absent. Self-contained (its own member walk and tag conversion) so it does
//! not wait for the `rec` module; `rec::corpus` replaces the reader here once it lands.

use aipbot::proto::json::{b64_decode, Json};
use aipbot::proto::v767::V767;
use aipbot::proto::{Dir, Protocol, State};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The members of a corpus file (gzip members with the `AB` size subfield; a plain gzip file is one member).
fn members(d: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    let mut p = 0;
    while p < d.len() {
        let m = &d[p..];
        let mut size = None;
        if m.len() > 12 && m[3] & 4 != 0 {
            let xlen = u16::from_le_bytes([m[10], m[11]]) as usize;
            let mut q = 12;
            while q + 4 <= 12 + xlen && q + 4 <= m.len() {
                let len = u16::from_le_bytes([m[q + 2], m[q + 3]]) as usize;
                if m[q] == 0x41 && m[q + 1] == 0x42 && len == 4 && q + 8 <= m.len() {
                    size =
                        Some(u32::from_le_bytes([m[q + 4], m[q + 5], m[q + 6], m[q + 7]]) as usize);
                }
                q += 4 + len;
            }
        }
        let n = size.unwrap_or(m.len()).min(m.len());
        out.push(aipbot::zlib::gunzip(&m[..n])?);
        p += n;
    }
    Ok(out)
}

/// The recorder's tags to proto::json's shape: {"$b"} -> base64 string, {"$i"} -> decimal string, {"$f":"-0"} (FORMAT 2) -> the number -0.
fn untag(j: Json) -> Json {
    match j {
        Json::Obj(m) => {
            if m.len() == 1 && m[0].0 == "$f" && m[0].1 == Json::Str("-0".into()) {
                return Json::Num(-0.0);
            }
            if m.len() == 1 && (m[0].0 == "$b" || m[0].0 == "$i") {
                return m.into_iter().next().map(|x| x.1).unwrap_or(Json::Null);
            }
            Json::Obj(m.into_iter().map(|(k, v)| (k, untag(v))).collect())
        }
        Json::Arr(a) => Json::Arr(a.into_iter().map(untag).collect()),
        x => x,
    }
}

/// The recorder writes protodef's 64-bit values as [high, low] pairs where proto::json writes decimal strings: align them for comparison.
fn align(mine: &Json, rec: Json) -> Json {
    match (mine, rec) {
        (Json::Str(s), Json::Arr(a)) if a.len() == 2 => {
            let pair = Json::Arr(a);
            match (pair.j_i64(), s.parse::<i64>(), s.parse::<u64>()) {
                (Ok(v), Ok(m), _) if v == m => Json::Str(s.clone()),
                (Ok(v), _, Ok(m)) if v as u64 == m => Json::Str(s.clone()),
                _ => pair,
            }
        }
        (Json::Obj(_), Json::Obj(r)) => Json::Obj(
            r.into_iter()
                .map(|(k, v)| (k.clone(), align(mine.get(&k), v)))
                .collect(),
        ),
        (Json::Arr(m), Json::Arr(r)) if m.len() == r.len() => {
            Json::Arr(m.iter().zip(r).map(|(a, b)| align(a, b)).collect())
        }
        (_, r) => r,
    }
}

#[derive(Default)]
struct Tally {
    ok: u64,
    fail: BTreeMap<String, (u64, String)>,
    bad_js: BTreeMap<String, (u64, String)>,
    skipped_rest: u64,
    /// the recorded object lost a float's sign of zero (JSON.stringify(-0) is "0"): equal once both encodings are decoded
    minus_zero: u64,
}
impl Tally {
    fn fail(&mut self, k: String, e: String) {
        self.fail.entry(k).or_insert((0, e)).0 += 1;
    }
}

fn check_line(j: &Json, t: &mut Tally) -> Result<(), String> {
    let e = j.get("e").string().unwrap_or_default();
    if e != "in" && e != "out" && e != "bad" {
        return Ok(());
    }
    let st = State::from_name(&j.get("s").string().map_err(|e| e.0)?).ok_or("state")?;
    let dir = if e == "out" {
        Dir::ToServer
    } else {
        Dir::ToClient
    };
    if j.get("raw").j_bool().unwrap_or(false) {
        return Ok(());
    }
    let id = j.get("id").j_i32().map_err(|e| e.0)?;
    let body = b64_decode(&j.get("b").string().map_err(|e| e.0)?).map_err(|e| e.0)?;
    let name = j.get("n").string().unwrap_or_default();
    let key = format!("{e} {}.{name}", st.name());
    if e == "bad" {
        // minecraft-protocol could not parse it; record whether Rust can
        let r = V767::decode(st, dir, id, &body)
            .map(|_| "rust decodes it".to_string())
            .unwrap_or_else(|x| format!("rust: {x}"));
        let msg = format!("{} | {r}", j.get("msg").string().unwrap_or_default());
        t.bad_js
            .entry(format!("{}.{id}", st.name()))
            .or_insert((0, msg))
            .0 += 1;
        return Ok(());
    }
    if !j.get("rest").absent() {
        t.skipped_rest += 1;
        return Ok(());
    }
    let obj = untag(j.get("o").clone());
    let p = match V767::decode(st, dir, id, &body) {
        Ok(p) => p,
        Err(x) => {
            t.fail(key, format!("decode: {x}"));
            return Ok(());
        }
    };
    let mine = V767::to_json(&p);
    // `in`: the decoded object is minecraft-protocol's; `out`: the recorded object is what the bot passed to client.write (numbers for
    // mapped values, extra fields the schema ignores), so only its encoding is compared (below)
    if e == "in" {
        let obj = align(&mine, obj.clone());
        if let Some(d) = mine.diff(&obj, "o") {
            t.fail(key, format!("decoded object differs: {d}"));
            return Ok(());
        }
    }
    let mut w = Vec::new();
    V767::write(&p, &mut w);
    if w != body {
        t.fail(key, "re-encode of the decoded packet differs".into());
        return Ok(());
    }
    if e == "out" {
        match V767::from_json(st, dir, &name, &obj) {
            Ok(q) => {
                let mut w = Vec::new();
                V767::write(&q, &mut w);
                if w != body
                    && V767::decode(st, dir, id, &w)
                        .map(|x| V767::to_json(&x).same(&mine))
                        .unwrap_or(false)
                {
                    t.minus_zero += 1;
                    return Ok(());
                }
                if w != body {
                    t.fail(
                        key,
                        format!(
                            "encode of the recorded object differs ({} vs {} bytes)",
                            w.len(),
                            body.len()
                        ),
                    );
                    return Ok(());
                }
            }
            Err(x) => {
                t.fail(key, format!("from_json: {x}"));
                return Ok(());
            }
        }
    }
    t.ok += 1;
    Ok(())
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let Ok(runs) = std::fs::read_dir(root) else {
        return v;
    };
    for r in runs.flatten() {
        let Ok(fs) = std::fs::read_dir(r.path()) else {
            continue;
        };
        for f in fs.flatten() {
            let p = f.path();
            let n = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            if n.ends_with(".evl.gz") && !n.starts_with('@') {
                v.push(p);
            }
        }
    }
    v.sort();
    v
}

#[test]
fn corpus_l1_codec() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let fs = files(Path::new(&root));
    if fs.is_empty() {
        eprintln!("SKIP: corpus {root} has no .evl.gz files");
        return;
    }
    let mut t = Tally::default();
    let mut lines = 0u64;
    for f in &fs {
        let d = std::fs::read(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let ms = match members(&d) {
            Ok(m) => m,
            Err(e) => {
                // a file cut by a killed process: its complete members count, the rest is reported
                eprintln!("{}: {e}", f.display());
                continue;
            }
        };
        for m in ms {
            for l in String::from_utf8_lossy(&m).lines() {
                if l.is_empty() {
                    continue;
                }
                lines += 1;
                let j = Json::parse(l).unwrap_or_else(|e| panic!("{}: bad line: {e}", f.display()));
                if let Err(e) = check_line(&j, &mut t) {
                    t.fail("malformed".into(), e);
                }
            }
        }
    }
    eprintln!(
        "corpus L1: {} files, {lines} lines, {} packets equal, {} packet kinds failing, {} skipped (JS parsed less than the packet), {} out packets equal but for a -0 the recording wrote as 0",
        fs.len(),
        t.ok,
        t.fail.len(),
        t.skipped_rest,
        t.minus_zero
    );
    for (k, (n, e)) in &t.fail {
        eprintln!("  FAIL {k}: {n}x, first: {e}");
    }
    for (k, (n, e)) in &t.bad_js {
        eprintln!("  minecraft-protocol could not parse {k}: {n}x: {e}");
    }
    // the packets minecraft-protocol could not parse (its schema's 1.21.1 recipe types, patched in scripts/bot/proto_patches.js) must decode here
    assert!(
        t.bad_js
            .values()
            .all(|(_, e)| e.ends_with("rust decodes it")),
        "a packet neither codec decodes"
    );
    assert!(
        t.fail.is_empty(),
        "{} packet kinds differ from the corpus",
        t.fail.len()
    );
}
