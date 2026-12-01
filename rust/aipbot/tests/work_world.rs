//! L3 parity of src/work/world (mca, column, snbt, maps) with the JS originals: the fixtures of scripts/bot/work_fixtures.js `--only world`
//! (real 1.21.1 chunks and a synthetic region with every error branch) recomputed in Rust.

mod work_common;
use work_common::*;

use aipbot::proto::json::Json;
use aipbot::work::js::{self, num_str};
use aipbot::work::world::maps::MapStore;
use aipbot::work::world::mca;
use aipbot::work::world::snbt::{self, Snbt};
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(format!("{}/tests/fixtures/mca", env!("CARGO_MANIFEST_DIR")))
}
fn digest(a: &[u8]) -> u32 {
    let mut h = js::FNV0;
    for c in a.chunks(4096) {
        let hex: String = c.iter().map(|b| format!("{b:02x}")).collect();
        h = js::fnv(h, hex.as_bytes());
    }
    h
}
fn snbt_json(v: &Snbt) -> Json {
    match v {
        Snbt::Obj(o) => Json::Obj(o.iter().map(|(k, v)| (k.clone(), snbt_json(v))).collect()),
        Snbt::Arr(a) => Json::Arr(a.iter().map(snbt_json).collect()),
        Snbt::Str(s) => Json::Str(s.clone()),
        Snbt::Num(n) => Json::Num(*n),
        Snbt::Bool(b) => Json::Bool(*b),
    }
}

#[test]
fn regions_columns_snbt_and_index_equal_js() {
    let f = fixture("work_world.json.gz");
    let mut bad = Vec::new();
    for r in f.get("regions").items() {
        let (file, top) = (s(r.at(0)), r.at(1).num().map(|t| t as i32));
        let m = mca::read_region(&dir().join("region").join(&file), top).expect("read");
        let got = Json::Arr(vec![
            Json::Str(file.clone()),
            top.map(|t| jn(t as f64)).unwrap_or(Json::Null),
            Json::Arr(
                m.names
                    .iter()
                    .map(|n| n.clone().map(Json::Str).unwrap_or(Json::Null))
                    .collect(),
            ),
            jn(digest(&m.idx) as f64),
            jn(digest(&m.h) as f64),
            jn(m.chunks as f64),
            jn(m.skipped as f64),
        ]);
        check(&mut bad, &format!("readRegion {file} {top:?}"), &got, r);
    }
    for t in f.get("tops").items() {
        let (x, z) = (t.at(0).num().unwrap() as i32, t.at(1).num().unwrap() as i32);
        let fmt = |r: Result<Option<(i32, String)>, String>| match r {
            Err(_) => "ERR".to_string(),
            Ok(None) => "null".to_string(),
            Ok(Some((y, b))) => format!("{y}|{b}"),
        };
        let g1 = fmt(mca::top_at(&dir().join("region"), x, z, &mca::ground));
        let g2 = fmt(mca::top_at(&dir().join("region"), x, z, &|n: &str| {
            n != "minecraft:air"
        }));
        if g1 != s(t.at(2)) || g2 != s(t.at(3)) {
            bad.push(format!(
                "topAt {x} {z}: js {} {} rust {g1} {g2}",
                s(t.at(2)),
                s(t.at(3))
            ));
        }
    }
    for t in f.get("snbt").items() {
        let g = match snbt::parse(&s(t.at(0))) {
            Ok(v) => snbt_json(&v).to_string(),
            Err(e) => format!("ERR {e}"),
        };
        let w = s(t.at(1));
        let same = match (Json::parse(&g), Json::parse(&w)) {
            (Ok(a), Ok(b)) if !g.starts_with("ERR") => {
                let mut b2 = Vec::new();
                check(&mut b2, "", &a, &b);
                b2.is_empty() && a.to_string() == b.to_string()
            }
            _ => g == w,
        };
        if !same {
            bad.push(format!("snbt {:?}: js {w} rust {g}", s(t.at(0))));
        }
    }
    for t in f.get("replies").items() {
        let g = match snbt::from_reply(&s(t.at(0))) {
            Ok(v) => snbt_json(&v).to_string(),
            Err(e) => format!("ERR {e}"),
        };
        let w = s(t.at(1));
        let same = match (Json::parse(&g), Json::parse(&w)) {
            (Ok(a), Ok(b)) if !g.starts_with("ERR") => a.to_string() == b.to_string(),
            _ => g == w,
        };
        if !same {
            bad.push(format!("fromReply {:?}: js {w} rust {g}", s(t.at(0))));
        }
    }
    let st = MapStore::new(Some(dir()), 48);
    let ix = f.get("index");
    check(
        &mut bad,
        "available",
        &Json::Bool(st.available()),
        ix.get("available"),
    );
    let ov = Json::Arr(
        st.index("overworld")
            .unwrap()
            .iter()
            .map(|r| Json::Arr(vec![jn(r.rx as f64), jn(r.rz as f64), jn(r.bytes as f64)]))
            .collect(),
    );
    check(&mut bad, "index overworld", &ov, ix.get("overworld"));
    check(
        &mut bad,
        "index nether",
        &Json::Arr(Vec::new()),
        ix.get("nether"),
    );
    let _ = num_str;
    report("world", &bad);
}

/// maps.js's own test: a decode with fewer chunks than the last good one is read again; still short and just written keeps the last complete
/// picture (the real file is truncated here to make the short read).
#[test]
fn a_torn_region_keeps_the_last_complete_picture() {
    let w = std::env::temp_dir().join(format!("aipbot-map-{}", std::process::id()));
    std::fs::create_dir_all(w.join("region")).unwrap();
    let file = w.join("region").join("r.0.0.mca");
    let full = std::fs::read(dir().join("region").join("r.0.0.mca")).unwrap();
    std::fs::write(&file, &full).unwrap();
    let mut st = MapStore::new(Some(w.clone()), 48);
    st.reread = std::time::Duration::from_millis(1);
    assert!(st.available());
    let a = st.region("overworld", 0.0, 0.0, None).unwrap();
    let n = a.map.as_ref().unwrap().chunks;
    assert_eq!(n, 10);
    // the header lists the chunks, the file is cut: a torn read (fewer chunks), just written
    let mut torn = full.clone();
    torn.truncate(8192 + 4096 * 8);
    std::fs::write(&file, &torn).unwrap();
    let b = st.region("overworld", 0.0, 0.0, None).unwrap();
    assert_eq!(
        b.map.as_ref().unwrap().chunks,
        n,
        "the complete picture stays"
    );
    // a cached answer for the same mtime and size
    let c = st.region("overworld", 0.0, 0.0, None).unwrap();
    assert_eq!(c, b);
    assert_eq!(
        st.region("overworld", 3.0, 0.0, None).unwrap().map,
        None,
        "no file: an empty region"
    );
    assert!(st.region("overworld", 0.5, 0.0, None).is_err());
    assert!(st.region("bad dim", 0.0, 0.0, None).is_err());
    let _ = std::fs::remove_dir_all(&w);
}
