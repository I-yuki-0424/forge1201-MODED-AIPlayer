//! Codec parity against minecraft-protocol (docs/proposed/bot-rust/proto-net.md): fixtures made by scripts/bot/codec_fixtures.js with
//! minecraft-protocol's own serializer. Every fixture: Rust decodes the bytes to the same object, encodes the decoded packet to the same
//! bytes, and encodes the JS object to the same bytes.

use aipbot::proto::codec::{Reader, Wr};
use aipbot::proto::json::{b64_decode, Json};
use aipbot::proto::v767::V767;
use aipbot::proto::{Dir, Protocol, State};
use std::collections::BTreeMap;

fn fixtures(path: &str) -> Option<Vec<Json>> {
    let gz = std::fs::read(path).ok()?;
    let raw = aipbot::zlib::gunzip(&gz).expect("gunzip fixtures");
    let text = String::from_utf8(raw).expect("utf-8 fixtures");
    Some(
        text.lines()
            .filter(|l| !l.is_empty())
            .map(|l| Json::parse(l).expect("fixture json"))
            .collect(),
    )
}

/// Checks one fixture; Err(reason) on any difference.
pub fn check(f: &Json) -> Result<(), String> {
    let st = State::from_name(&f.get("s").string().map_err(|e| e.0)?).ok_or("state")?;
    let dir = Dir::from_name(&f.get("d").string().map_err(|e| e.0)?).ok_or("dir")?;
    let name = f.get("n").string().map_err(|e| e.0)?;
    let bytes = b64_decode(&f.get("b").string().map_err(|e| e.0)?).map_err(|e| e.0)?;
    let obj = f.get("o");
    let mut r = Reader::new(&bytes);
    let id = r.varint().map_err(|e| e.0)?;
    let body = &bytes[r.pos()..];
    let p = V767::decode(st, dir, id, body).map_err(|e| format!("decode: {e}"))?;
    let (_, _, _, pname) = V767::meta(&p);
    if pname != name {
        return Err(format!("name {pname} != {name}"));
    }
    let j = V767::to_json(&p);
    if let Some(d) = j.diff(obj, "params") {
        return Err(format!("decoded object differs: {d}"));
    }
    let mut w = Vec::new();
    w.w_varint(id);
    V767::write(&p, &mut w);
    if w != bytes {
        return Err(format!(
            "re-encode of decoded differs ({} vs {} bytes)",
            w.len(),
            bytes.len()
        ));
    }
    let q = V767::from_json(st, dir, &name, obj).map_err(|e| format!("from_json: {e}"))?;
    let mut w2 = Vec::new();
    w2.w_varint(id);
    V767::write(&q, &mut w2);
    if w2 != bytes {
        return Err(format!(
            "encode of the JS object differs ({} vs {} bytes)",
            w2.len(),
            bytes.len()
        ));
    }
    Ok(())
}

#[test]
fn codec_767_matches_minecraft_protocol() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/codec-767.jsonl.gz"
    );
    let Some(fx) = fixtures(path) else {
        eprintln!("SKIP: no fixtures at {path} (scripts/bot/codec_fixtures.sh)");
        return;
    };
    let mut fails: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut packets = std::collections::BTreeSet::new();
    for f in &fx {
        let key = format!("{}.{}.{}", f.get("s"), f.get("d"), f.get("n"));
        packets.insert(key.clone());
        if let Err(e) = check(f) {
            let ent = fails.entry(key).or_insert((0, e));
            ent.0 += 1;
        }
    }
    eprintln!(
        "size of v767::Packet: {} bytes",
        std::mem::size_of::<aipbot::proto::v767::Packet>()
    );
    eprintln!(
        "codec parity: {} fixtures over {} packets, {} packets failing",
        fx.len(),
        packets.len(),
        fails.len()
    );
    for (k, (n, e)) in &fails {
        eprintln!("  {k}: {n} failing, first: {e}");
    }
    assert!(
        fails.is_empty(),
        "{} packets differ from minecraft-protocol",
        fails.len()
    );
    assert!(
        packets.len() >= 220,
        "fixtures cover only {} packets",
        packets.len()
    );
}

#[test]
fn unknown_id_stays_raw_and_garbage_is_an_error() {
    let p = V767::decode(State::Play, Dir::ToClient, 0x7f, &[1, 2, 3]).unwrap();
    assert_eq!(V767::meta(&p).3, "raw");
    let mut w = Vec::new();
    V767::write(&p, &mut w);
    assert_eq!(w, vec![1, 2, 3]);
    // keep_alive with a short body, and with a trailing byte
    assert!(V767::decode(State::Play, Dir::ToClient, 0x26, &[0; 7]).is_err());
    assert!(V767::decode(State::Play, Dir::ToClient, 0x26, &[0; 9]).is_err());
    // every known packet on random bytes: an error or a value, never a panic
    let mut seed = 0x1234_5678u32;
    for st in [State::Login, State::Configuration, State::Play] {
        for dir in [Dir::ToClient, Dir::ToServer] {
            for id in 0..130 {
                for len in [0usize, 1, 3, 8, 40, 300] {
                    let b: Vec<u8> = (0..len)
                        .map(|_| {
                            seed ^= seed << 13;
                            seed ^= seed >> 17;
                            seed ^= seed << 5;
                            seed as u8
                        })
                        .collect();
                    let _ = V767::decode(st, dir, id, &b);
                }
            }
        }
    }
}
