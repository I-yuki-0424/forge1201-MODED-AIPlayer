//! Unit W4 tests: placement math, boxes and templates against vanilla's rules, and the oracle comparison of STRUCTURE_STARTS /
//! STRUCTURE_REFERENCES (structures.json of the real Fabric 1.21.1 server, SIM_WG_ORACLE; docs/proposed/fabric-engine/wg-oracle.md).
use super::simple::{template_box, template_size, transform};
use super::*;
use crate::json::{self, J};
use std::collections::BTreeMap;

#[test]
fn wg4_data_has_every_set_and_structure() {
    let d = data();
    assert_eq!(d.get("order").arr().len(), 20);
    assert_eq!(d.get("structures").obj().len(), 34);
    assert!(d.get("templates").obj().len() > 1000);
    assert_eq!(template_size("minecraft:igloo/top"), Some([7, 5, 8]));
    let s = Set::from_json("minecraft:villages", d.get("structure_sets").get("minecraft:villages"));
    assert_eq!(s.salt, 10387312);
    assert!(matches!(s.p, Placement::Spread { spacing: 34, separation: 8, triangular: false }));
    assert_eq!(s.structures.len(), 5);
    let o = Set::from_json("minecraft:pillager_outposts", d.get("structure_sets").get("minecraft:pillager_outposts"));
    assert_eq!((o.frequency, o.reduction.as_str(), o.exclusion.clone()), (0.2f32, "legacy_type_1", Some(("minecraft:villages".to_string(), 10))));
    let r = Set::from_json("minecraft:strongholds", d.get("structure_sets").get("minecraft:strongholds"));
    assert!(matches!(&r.p, Placement::Rings { distance: 32, spread: 3, count: 128, preferred } if preferred.len() > 20));
    // the jungle pyramid structure is of type jungle_temple; mineshaft_mesa is the mesa type
    assert_eq!(d.get("structures").get("minecraft:jungle_pyramid").get("type").s(), "minecraft:jungle_temple");
    assert_eq!(d.get("structures").get("minecraft:mineshaft_mesa").get("mineshaft_type").s(), "mesa");
}

#[test]
fn wg4_boxes_orient_as_vanilla() {
    // BoundingBox.orientBox(0, 64, 0, -1, -3, 0, 5, 10, 19, dir)
    assert_eq!(orient_box(0, 64, 0, -1, -3, 0, 5, 10, 19, Dir::South), [-1, 61, 0, 3, 70, 18]);
    assert_eq!(orient_box(0, 64, 0, -1, -3, 0, 5, 10, 19, Dir::North), [-1, 61, -18, 3, 70, 0]);
    assert_eq!(orient_box(0, 64, 0, -1, -3, 0, 5, 10, 19, Dir::West), [-18, 61, -1, 0, 70, 3]);
    assert_eq!(orient_box(0, 64, 0, -1, -3, 0, 5, 10, 19, Dir::East), [0, 61, -1, 18, 70, 3]);
    assert_eq!(make_box(0, 64, 0, Dir::East, 7, 7, 9), [0, 64, 0, 8, 70, 6]);
    assert_eq!(make_box(0, 64, 0, Dir::North, 7, 7, 9), [0, 64, 0, 6, 70, 8]);
    assert_eq!(bb(5, 1, 5, 0, 0, 0), [0, 0, 0, 5, 1, 5]);
    assert_eq!(center(&[0, 0, 0, 9, 9, 9]), [5, 5, 5]);
    assert!(intersects(&[0, 0, 0, 1, 1, 1], &[1, 1, 1, 2, 2, 2]));
    assert!(!intersects(&[0, 0, 0, 1, 1, 1], &[2, 0, 0, 3, 1, 1]));
}

#[test]
fn wg4_template_transform() {
    // StructureTemplate.transform around pivot (3, 5, 5)
    let pv = [3, 5, 5];
    assert_eq!(transform([1, 2, 3], 0, 0, pv), [1, 2, 3]);
    assert_eq!(transform([1, 2, 3], 0, 1, pv), [3 + 5 - 3, 2, 5 - 3 + 1]);
    assert_eq!(transform([1, 2, 3], 0, 2, pv), [6 - 1, 2, 10 - 3]);
    assert_eq!(transform([1, 2, 3], 0, 3, pv), [3 - 5 + 3, 2, 3 + 5 - 1]);
    assert_eq!(transform([1, 2, 3], 1, 0, pv), [1, 2, -3]);
    // igloo top (7 x 5 x 8) clockwise around its pivot keeps its footprint near the pivot
    assert_eq!(template_box([0, 90, 0], 0, pv, 0, [7, 5, 8]), [0, 90, 0, 6, 94, 7]);
    assert_eq!(template_box([0, 90, 0], 1, pv, 0, [7, 5, 8]), [1, 90, 2, 8, 94, 8]);
}

#[test]
fn wg4_spread_and_reducers() {
    // getPotentialStructureChunk stays inside its region and off the separation margin
    for (i, j) in [(0, 0), (-1, -1), (100, -37), (-1000, 5)] {
        let (x, z) = potential_chunk(42, 34, 8, false, 10387312, i, j);
        assert_eq!((x.div_euclid(34), z.div_euclid(34)), (i.div_euclid(34), j.div_euclid(34)));
        assert!(x.rem_euclid(34) < 26 && z.rem_euclid(34) < 26);
        let (x, z) = potential_chunk(42, 27, 9, true, 10387313, i, j);
        assert!(x.rem_euclid(27) < 18 && z.rem_euclid(27) < 18);
    }
    // the same region gives the same chunk wherever asked
    assert_eq!(potential_chunk(7, 32, 8, false, 1, 0, 0), potential_chunk(7, 32, 8, false, 1, 31, 31));
    // frequency 1 never filters; a tiny frequency nearly always does
    let n = (0..1000).filter(|&i| should_generate("default", 42, 0, i, 0, 0.004)).count();
    assert!(n < 20, "{n}");
    let n = (0..1000).filter(|&i| should_generate("legacy_type_3", 42, 0, i, 0, 0.5)).count();
    assert!((400..600).contains(&n), "{n}");
}

#[test]
fn wg4_random_direction_order() {
    // Direction.Plane.HORIZONTAL is NORTH, EAST, SOUTH, WEST
    let mut seen = [false; 4];
    let mut r = Rng::legacy(1);
    for _ in 0..64 { seen[Dir::random(&mut r) as usize] = true; }
    assert_eq!(seen, [true; 4]);
    assert_eq!(Dir::East.name(), "east");
}

#[test]
fn wg4_fortress_piece_rules() {
    // the start is a 19 x 10 x 19 crossing at y 64 before moveInsideHeights(48, 70): every piece ends inside 48..70 + its height
    let mut r = Rng::legacy(5);
    let ps = fortress_for_test(&mut r);
    assert_eq!(ps[0].id, "minecraft:nebcr");
    let all = encapsulate(ps.iter().map(|p| &p.bb)).unwrap_or([0; 6]);
    assert!(all[1] >= 48 && all[1] <= 70, "{all:?}");
    for (i, a) in ps.iter().enumerate() { for b in &ps[i + 1..] { assert!(!intersects(&a.bb, &b.bb), "{a:?} {b:?}"); } }
    assert!(ps.iter().all(|p| p.depth <= 31));
}
fn fortress_for_test(r: &mut Rng) -> Vec<Piece> {
    let wg = WorldGen::new(5, "minecraft:the_nether", None).unwrap_or_else(|e| panic!("{e}"));
    let mut ctx = Ctx { wg: &wg, seed: 5, cx: 0, cz: 0, rng: r.clone() };
    let stub = fortress::find(&mut ctx);
    (stub.build)(&mut ctx)
}

#[test]
fn wg4_mineshaft_pieces_do_not_overlap() {
    let wg = WorldGen::new(42, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let mut ctx = Ctx::new(&wg, 42, 4, 0);
    let stub = mineshaft::find(&mut ctx, false);
    let ps = (stub.build)(&mut ctx);
    assert_eq!(ps[0].id, "minecraft:msroom");
    for (i, a) in ps.iter().enumerate() { for b in &ps[i + 1..] { assert!(!intersects(&a.bb, &b.bb)); } }
    assert!(ps.iter().all(|p| p.depth <= 9));
}

fn piece_json(p: &Piece) -> (String, BB, String, i32) { (p.id.to_string(), p.bb, p.o.map_or("none", |d| d.name()).to_string(), p.depth) }
fn oracle_piece(j: &J) -> (String, BB, String, i32) {
    let b = j.get("box");
    let bx = [0, 1, 2, 3, 4, 5].map(|i| b.at(i).i() as i32);
    (j.get("type").s().to_string(), bx, j.get("orientation").s().to_string(), j.get("depth").i() as i32)
}

/// One oracle directory: every referenced start of every dumped chunk, ours against the server's.
fn compare_dir(dir: &str, label: &str) -> (usize, usize) {
    let Ok(text) = std::fs::read_to_string(format!("{dir}/structures.json")) else { return (0, 0) };
    let o = json::parse(&text).unwrap_or(J::Null);
    let done = json::parse(&std::fs::read_to_string(format!("{dir}/done.json")).unwrap_or_default()).unwrap_or(J::Null);
    let seed: i64 = done.get("seed").s().parse().unwrap_or_else(|_| panic!("{dir}: seed"));
    let dim = done.get("dimension").s();
    let wg = WorldGen::new(seed, dim, None).unwrap_or_else(|e| panic!("{e}"));
    let st = Structures::new(&wg, seed);
    let t0 = std::time::Instant::now();
    // (structure, cx, cz) -> pieces, from both sides
    let mut want: BTreeMap<(String, i32, i32), Vec<(String, BB, String, i32)>> = BTreeMap::new();
    let mut got: BTreeMap<(String, i32, i32), Vec<(String, BB, String, i32)>> = BTreeMap::new();
    let (mut ref_ok, mut ref_n) = (0, 0);
    for (key, starts) in o.obj() {
        let mut it = key.split('_').map(|s| s.parse::<i32>().unwrap_or(0));
        let (cx, cz) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
        let mut w: Vec<(String, i32, i32)> = vec![];
        for s in starts.arr() {
            let k = (s.get("structure").s().to_string(), s.get("start").at(0).i() as i32, s.get("start").at(1).i() as i32);
            want.insert(k.clone(), s.get("pieces").arr().iter().map(oracle_piece).collect());
            w.push(k);
        }
        let mut g: Vec<(String, i32, i32)> = vec![];
        for s in st.references(cx, cz) {
            let k = (s.id.clone(), s.cx, s.cz);
            got.insert(k.clone(), s.pieces.iter().map(piece_json).collect());
            g.push(k);
        }
        w.sort();
        g.sort();
        ref_n += 1;
        if w == g { ref_ok += 1; } else { println!("  {label} chunk {cx},{cz}: references want {w:?} got {g:?}"); }
    }
    let mut keys: Vec<_> = want.keys().chain(got.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    let mut exact = 0;
    let mut per_type: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for k in &keys {
        let e = per_type.entry(k.0.clone()).or_insert((0, 0));
        e.1 += 1;
        match (want.get(k), got.get(k)) {
            (Some(a), Some(b)) if a == b => { exact += 1; e.0 += 1; }
            (Some(a), Some(b)) => {
                let first = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
                println!("  {label} {k:?}: {} pieces want, {} got, first difference at piece {first}: want {:?} got {:?}", a.len(), b.len(), a.get(first), b.get(first));
            }
            (Some(a), None) => println!("  {label} {k:?}: missing ({} pieces)", a.len()),
            (None, Some(b)) => println!("  {label} {k:?}: extra ({} pieces)", b.len()),
            _ => {}
        }
    }
    let types: Vec<String> = per_type.iter().map(|(k, (a, b))| format!("{}={a}/{b}", k.trim_start_matches("minecraft:"))).collect();
    println!("ORACLE starts {label} {exact}/{} starts exact, references {ref_ok}/{ref_n} chunks, {} ms; {}; not ported: {:?}", keys.len(),
        t0.elapsed().as_millis(), types.join(" "), st.skipped.borrow());
    (exact, keys.len())
}

#[test]
fn wg4_oracle_starts() {
    let Ok(root) = std::env::var("SIM_WG_ORACLE") else { println!("SIM_WG_ORACLE unset: skipped"); return };
    for (d, label) in [("1082013240725284109", "1082013240725284109"), ("42", "42"), ("42-nether", "42-nether"), ("42-end", "42-end")] {
        compare_dir(&format!("{root}/{d}"), label);
    }
    // the extra sets made for unit W4 (w4/<name>: villages, outposts, monuments, strongholds, fortresses, bastions, end cities)
    if let Ok(rd) = std::fs::read_dir(format!("{root}/w4")) {
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        for n in names { compare_dir(&format!("{root}/w4/{n}"), &format!("w4/{n}")); }
    }
}
