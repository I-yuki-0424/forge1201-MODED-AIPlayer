//! L1 codec parity on the recorded corpus (docs/implemented/BOT-RUST-v1.md section 4, format: docs/proposed/bot-rust/corpus.md): every `in`
//! body decodes to its recorded object, every `out` object encodes to its recorded bytes. Reads AIPBOT_CORPUS (scripts/bot/test.sh mounts
//! /mnt/data/forgeaip-play/corpus at /corpus); skips when it is absent. Files are read with `rec::corpus::Reader`.

use aipbot::proto::json::Json;
use aipbot::proto::v767::V767;
use aipbot::proto::{Dir, Protocol, State};
use aipbot::rec::corpus::{Event, Packet, Reader};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

fn check_packet(e: &str, pk: &Packet, t: &mut Tally) -> Result<(), String> {
    let st = State::from_name(&pk.state).ok_or("state")?;
    let dir = if e == "out" {
        Dir::ToServer
    } else {
        Dir::ToClient
    };
    if e == "out" && pk.id == -1 && pk.name.is_empty() {
        // a writeRaw: no packet object to compare
        return Ok(());
    }
    let (id, body, name) = (pk.id, &pk.body, pk.name.as_str());
    let key = format!("{e} {}.{name}", st.name());
    if e == "bad" {
        // minecraft-protocol could not parse it; record whether Rust can
        let r = V767::decode(st, dir, id, body)
            .map(|_| "rust decodes it".to_string())
            .unwrap_or_else(|x| format!("rust: {x}"));
        let msg = format!("{} | {r}", pk.msg);
        t.bad_js
            .entry(format!("{}.{id}", st.name()))
            .or_insert((0, msg))
            .0 += 1;
        return Ok(());
    }
    if !pk.rest.is_empty() {
        t.skipped_rest += 1;
        return Ok(());
    }
    let obj = untag(pk.obj.clone());
    let p = match V767::decode(st, dir, id, body) {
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
    if w != *body {
        t.fail(key, "re-encode of the decoded packet differs".into());
        return Ok(());
    }
    if e == "out" {
        match V767::from_json(st, dir, name, &obj) {
            Ok(q) => {
                let mut w = Vec::new();
                V767::write(&q, &mut w);
                if w != *body
                    && V767::decode(st, dir, id, &w)
                        .map(|x| V767::to_json(&x).same(&mine))
                        .unwrap_or(false)
                {
                    t.minus_zero += 1;
                    return Ok(());
                }
                if w != *body {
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
        let rd = Reader::open(f).unwrap_or_else(|e| panic!("{e}"));
        for ev in rd {
            let ev = match ev {
                Ok(ev) => ev,
                Err(e) => {
                    // a file cut by a killed process: its complete members count, the rest is reported
                    eprintln!("{}: {e}", f.display());
                    break;
                }
            };
            lines += 1;
            let r = match &ev {
                Event::In(p) => check_packet("in", p, &mut t),
                Event::Out(p) => check_packet("out", p, &mut t),
                Event::Bad(p) => check_packet("bad", p, &mut t),
                _ => Ok(()),
            };
            if let Err(e) = r {
                t.fail("malformed".into(), e);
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
