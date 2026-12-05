//! Unit W5 tests: templates, state transforms, processors and the StructurePiece helpers against vanilla's rules, and the features stage
//! inside the structure piece boxes against the oracle (SIM_WG_ORACLE), per set and structure type: `ORACLE structure-blocks <set> <type>
//! <exact cells>/<cells>`.
use super::pieces::Sp;
use super::place::Placer;
use super::tmpl::{mirror, rotate, template, Proc};
use super::*;
use crate::json::{self, J};
use crate::wg::feature::bs::bs;
use crate::wg::feature::Decorator;
use crate::wg::WorldGen;
use std::collections::BTreeMap;

#[test]
fn wg5_every_template_loads_with_its_size() {
    let d = data().get("templates");
    let mut n = 0;
    for (k, v) in d.obj() {
        let t = template(k).unwrap_or_else(|| panic!("template {k} does not load"));
        assert_eq!(t.size, [v.at(0).i() as i32, v.at(1).i() as i32, v.at(2).i() as i32], "{k}");
        assert!(!t.palettes.is_empty(), "{k}");
        n += 1;
    }
    assert_eq!(n, 1180);
    // igloo/top: a known template; block entities come last in StructureTemplate's order
    let t = template("minecraft:igloo/top").unwrap();
    let l = &t.palettes[0];
    let first_be = l.iter().position(|i| i.nbt.is_some()).unwrap_or(l.len());
    assert!(l[first_be..].iter().all(|i| i.nbt.is_some()));
}

#[test]
fn wg5_template_states_are_known_blocks() {
    // every palette state of every template resolves (an unknown name would read as air)
    let b = bs();
    for (k, _) in data().get("templates").obj() {
        let t = template(k).unwrap();
        for p in &t.palettes { for i in p { assert!(b.name(i.s) != "" , "{k}"); } }
    }
}

#[test]
fn wg5_rotate_and_mirror_states_as_vanilla() {
    let b = bs();
    let s = b.from_str("minecraft:oak_stairs[facing=north,half=bottom,shape=straight,waterlogged=false]").unwrap();
    assert_eq!(b.get(rotate(s, 1), "facing").as_deref(), Some("east"));
    assert_eq!(b.get(rotate(s, 3), "facing").as_deref(), Some("west"));
    // StairBlock.mirror: along the mirrored axis turned by 180 with left and right swapped; across it unchanged
    let o = b.from_str("minecraft:oak_stairs[facing=north,half=bottom,shape=inner_left,waterlogged=false]").unwrap();
    assert_eq!(b.to_str(mirror(o, 1)), "minecraft:oak_stairs[facing=south,half=bottom,shape=inner_right,waterlogged=false]");
    assert_eq!(mirror(o, 2), o);
    let f = b.from_str("minecraft:oak_fence[east=false,north=true,south=false,waterlogged=false,west=false]").unwrap();
    assert_eq!(b.get(rotate(f, 1), "east").as_deref(), Some("true"));
    assert_eq!(b.get(mirror(f, 1), "south").as_deref(), Some("true"));
    let r = b.from_str("minecraft:rail[shape=ascending_north,waterlogged=false]").unwrap();
    assert_eq!(b.get(rotate(r, 1), "shape").as_deref(), Some("ascending_east"));
    let c = b.from_str("minecraft:rail[shape=south_east,waterlogged=false]").unwrap();
    assert_eq!(b.get(rotate(c, 1), "shape").as_deref(), Some("south_west"));
    assert_eq!(b.get(mirror(c, 2), "shape").as_deref(), Some("south_west"));
    let sign = b.from_str("minecraft:oak_sign[rotation=3,waterlogged=false]").unwrap();
    assert_eq!(b.get(rotate(sign, 1), "rotation").as_deref(), Some("7"));
    assert_eq!(b.get(mirror(sign, 1), "rotation").as_deref(), Some("5"));
    assert_eq!(b.get(mirror(sign, 2), "rotation").as_deref(), Some("13"));
    let log = b.from_str("minecraft:oak_log[axis=x]").unwrap();
    assert_eq!(b.get(rotate(log, 3), "axis").as_deref(), Some("z"));
    let ch = b.from_str("minecraft:chest[facing=north,type=left,waterlogged=false]").unwrap();
    assert_eq!(b.get(mirror(ch, 2), "type").as_deref(), Some("right"));
}

#[test]
fn wg5_every_processor_list_parses() {
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for (k, v) in data().get("processor_lists").obj() {
        let l = Proc::list(&J::Str(k.clone()));
        assert_eq!(l.len(), v.get("processors").arr().len(), "{k}");
        for p in &l { *kinds.entry(format!("{p:?}").split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_string()).or_default() += 1; }
        for p in &l { assert!(!matches!(p, Proc::Nop), "{k}: unparsed processor"); }
    }
    assert!(kinds.contains_key("Rule") && kinds.contains_key("Capped") && kinds.contains_key("Protected") && kinds.contains_key("Rot"));
}

#[test]
fn wg5_pool_elements_carry_their_processors() {
    let mut n = 0;
    for p in super::jigsaw::pools().values() {
        for e in &p.templates {
            if let super::jigsaw::El::Single { procs, loc, .. } = e {
                assert!(!data().get("processor_lists").get(procs).is_null() || procs == "minecraft:empty", "{loc}: {procs}");
                // a few pool elements name templates the jar lacks (vanilla logs it and places an empty template)
                if template(loc).is_some() { n += 1; }
            }
        }
    }
    assert!(n > 1000);
}

#[test]
fn wg5_piece_coordinates_follow_the_orientation() {
    // StructurePiece.getWorldX/Z and setOrientation's mirror and rotation
    let b = [10, 64, 20, 16, 70, 28];
    let n = Sp::new(b, Some(Dir::North));
    assert_eq!((n.x(1, 2), n.z(1, 2), n.y(3), n.mirror, n.rot), (11, 26, 67, 0, 0));
    let s = Sp::new(b, Some(Dir::South));
    assert_eq!((s.x(1, 2), s.z(1, 2), s.mirror, s.rot), (11, 22, 1, 0));
    let w = Sp::new(b, Some(Dir::West));
    assert_eq!((w.x(1, 2), w.z(1, 2), w.mirror, w.rot), (14, 21, 1, 1));
    let e = Sp::new(b, Some(Dir::East));
    assert_eq!((e.x(1, 2), e.z(1, 2), e.mirror, e.rot), (12, 21, 0, 1));
    let o = Sp::new(b, None);
    assert_eq!((o.x(1, 2), o.y(3), o.z(1, 2)), (1, 3, 2));
}

#[test]
fn wg5_template_boxes_equal_the_piece_boxes() {
    // StructureTemplate.getBoundingBox over the loaded template equals W4's box from the size table
    for (name, rot, mirror, pivot) in [("minecraft:igloo/top", 1u8, 0u8, [3, 5, 5]), ("minecraft:ruined_portal/portal_3", 2, 2, [4, 0, 3]),
        ("minecraft:shipwreck/with_mast", 3, 0, [4, 0, 15]), ("minecraft:end_city/base_floor", 0, 0, [0, 0, 0])] {
        let t = template(name).unwrap();
        let a = super::simple::template_box([100, 60, -40], rot, pivot, mirror, t.size);
        let p = super::simple::template_piece("minecraft:x", 0, name, [100, 60, -40], rot, mirror, pivot).unwrap();
        assert_eq!(a, p.bb, "{name}");
    }
}

#[test]
fn wg5_structure_steps_in_registry_order() {
    // each structure belongs to exactly one step; the step lists are sorted by id (RegistryDataLoader's order)
    let mut all = 0;
    for s in 0..place::STEPS.len() {
        let l = place::structures_of_step(s);
        let mut sorted = l.clone();
        sorted.sort();
        assert_eq!(l, sorted);
        all += l.len();
    }
    assert_eq!(all, 34);
}

// ---------------------------------------------------------------- the oracle

fn oracle_dir(name: &str) -> Option<String> {
    let root = std::env::var("SIM_WG_ORACLE").ok()?;
    let d = format!("{root}/{name}");
    if std::path::Path::new(&format!("{d}/done.json")).exists() { Some(d) } else { None }
}
fn read(p: &str) -> Option<J> { json::parse(&std::fs::read_to_string(p).ok()?).ok() }

/// Decorates a set's chunks in its features order with structures and compares every cell of the requested chunks that lies in a piece
/// box of a referenced start (after placement), per structure. Returns the lines printed.
fn structure_blocks(name: &str, dim: &str) -> Vec<String> {
    let Some(dir) = oracle_dir(name) else { println!("SKIP structure-blocks {name}: SIM_WG_ORACLE unset or no {name}"); return vec![] };
    let done = read(&format!("{dir}/done.json")).unwrap_or(J::Null);
    let seed: i64 = done.get("seed").s().parse().unwrap_or(0);
    let req = read(&format!("{dir}/request.json")).unwrap_or(J::Null);
    let g = WorldGen::new(seed, dim, None).unwrap_or_else(|e| panic!("{e}"));
    let t0 = std::time::Instant::now();
    let mut d = Decorator::new(&g).unwrap_or_else(|e| panic!("{e}"));
    let pl = Placer::new(&g);
    let order: Vec<(i32, i32)> = done.get("featuresOrder").arr().iter().map(|c| (c.at(0).i() as i32, c.at(1).i() as i32)).collect();
    for &(cx, cz) in &order { for dx in -1..=1 { for dz in -1..=1 {
        let k = (cx + dx, cz + dz);
        if !d.beards.contains_key(&k) { d.beards.insert(k, pl.st.beard(k.0, k.1)); }
    } } }
    d.structures = Some(pl);
    for &(cx, cz) in &order { d.decorate(cx, cz); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / order.len().max(1) as f64;
    let Some(pl) = d.structures.as_ref() else { return vec![] };
    let b = bs();
    let mut per: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut pairs: BTreeMap<String, BTreeMap<(String, String), u64>> = BTreeMap::new();
    let dbg = std::env::var("W5_DEBUG").unwrap_or_default();
    // the details only with W5_VERBOSE: the default output stays small (the ORACLE lines, printed together at the end)
    let verbose = std::env::var("W5_VERBOSE").is_ok();
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/features/{cx}_{cz}.json")) else { continue };
        let Some(ch) = d.w.chunks.get(&(cx, cz)) else { continue };
        let refs = pl.st.references(cx, cz);
        if refs.is_empty() { continue; }
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let secs = o.get("sections").arr();
        let at = |x: i32, y: i32, z: i32| -> &str {
            let si = ((y - min_y) >> 4) as usize;
            let Some(sec) = secs.get(si) else { return "minecraft:void_air" };
            let i = (((y - min_y) & 15) * 256 + z * 16 + x) as usize;
            pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i).i() } as usize).copied().unwrap_or("?")
        };
        let top = min_y + secs.len() as i32 * 16;
        for x in 0..16 { for z in 0..16 { for y in min_y..top {
            let (wx, wz) = ((cx << 4) + x, (cz << 4) + z);
            let Some(s) = refs.iter().find(|s| s.pieces.iter().any(|p| super::pieces::inside(&p.bb, (wx, y, wz)))) else { continue };
            let e = per.entry(s.id.clone()).or_default();
            e.1 += 1;
            let want = at(x, y, z);
            let got = b.to_str(ch.get(wx, y, wz));
            if got == want { e.0 += 1; } else {
                *pairs.entry(s.id.clone()).or_default().entry((want.to_string(), got.clone())).or_default() += 1;
                if dbg == s.id { println!("  DIFF {name} {} {wx} {y} {wz} want {want} got {got}", s.id); }
            }
        } } }
    }
    if let Ok(cell) = std::env::var("W5_CELL") {
        let v: Vec<i32> = cell.split(',').filter_map(|x| x.parse().ok()).collect();
        if v.len() == 3 {
            let refs = pl.st.references(v[0] >> 4, v[2] >> 4);
            let keys: Vec<i64> = refs.iter().map(|s| super::place::chunk_long(s.cx, s.cz)).collect();
            println!("  CELL {cell} refs {:?} set order {:?}", refs.iter().map(|s| (s.id.clone(), s.cx, s.cz)).collect::<Vec<_>>(), super::place::long_set_order(&keys));
            if let Some(ch) = d.w.chunks.get(&(v[0] >> 4, v[2] >> 4)) {
                for dy in [-1, 0] { let q = ch.get(v[0], v[1] + dy, v[2]); println!("  CELL y{dy}: {} flags {:b}", b.to_str(q), b.flags(q)); }
            }
            for s in &refs { for (i, p) in s.pieces.iter().enumerate() {
                if super::pieces::inside(&p.bb, (v[0], v[1], v[2])) || super::pieces::inside(&p.bb, (v[0], v[1] - 1, v[2])) { println!("  CELL {} ({}, {}) piece {i} {:?}", s.id, s.cx, s.cz, p); }
            } }
        }
    }
    let mut lines = vec![];
    for (id, (e, n)) in &per {
        if let Some(p) = pairs.get(id) {
            let mut v: Vec<_> = p.iter().collect();
            v.sort_by(|a, b| b.1.cmp(a.1));
            if verbose { for ((want, got), k) in v.iter().take(8) { println!("  {name} {id} want {want} got {got}: {k}"); } }
        }
        lines.push(format!("ORACLE structure-blocks {name} {} {e}/{n}", id.trim_start_matches("minecraft:")));
    }
    let sink = pl.sink.borrow();
    if verbose { println!("  {name} {ms:.1} ms per decorated chunk with structures; {} entities, {} block entities recorded", sink.entities.len(), sink.block_entities.len()); }
    lines
}

#[test]
fn wg5_oracle_structure_blocks() {
    let mut all = vec![];
    for (name, dim) in [("1082013240725284109", "minecraft:overworld"), ("42", "minecraft:overworld"), ("42-nether", "minecraft:the_nether"),
        ("w4/42", "minecraft:overworld"), ("w4/42-nether", "minecraft:the_nether"), ("w4/42-end", "minecraft:the_end"), ("w4b/42", "minecraft:overworld"),
        ("w5/42", "minecraft:overworld"), ("w5/1082013240725284109", "minecraft:overworld")] {
        all.extend(structure_blocks(name, dim));
    }
    println!("{}", all.join("\n"));
}

/// Lists chunks with a start of the structures W4 had no oracle set for (buried treasure, desert pyramid, jungle temple, igloo, swamp hut),
/// to choose the requests of the w5 set.
#[test]
#[ignore]
fn wg5_find_starts() {
    let seed: i64 = std::env::var("W5_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(42);
    let g = WorldGen::new(seed, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let st = Structures::new(&g, seed);
    let want = ["minecraft:buried_treasure", "minecraft:desert_pyramid", "minecraft:jungle_temple", "minecraft:igloo", "minecraft:swamp_hut", "minecraft:shipwreck_beached"];
    let mut found: BTreeMap<&str, Vec<(i32, i32)>> = BTreeMap::new();
    let r = std::env::var("W5_RADIUS").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    for s in &st.sets {
        if !s.structures.iter().any(|(id, _)| want.contains(&id.as_str())) { continue; }
        for cx in -r..=r { for cz in -r..=r {
            if !st.is_structure_chunk(s, cx, cz) { continue; }
            for x in st.starts_in(cx, cz) {
                if let Some(k) = want.iter().find(|w| **w == x.id) { let v = found.entry(k).or_default(); if v.len() < 3 { v.push((cx, cz)); } }
            }
        } }
    }
    for (k, v) in &found { println!("FOUND {k} {v:?}"); }
}

#[test]
fn wg5_reference_set_order_is_fastutils() {
    use super::place::{chunk_long, long_set_order};
    // the zero key (chunk 0, 0) comes first; every key once; 40 keys force one rehash
    let keys: Vec<i64> = (-20..20).map(|i| chunk_long(i, -i)).collect();
    let o = long_set_order(&keys);
    assert_eq!(o.len(), 40);
    assert_eq!(o[0], 0);
    let mut a = o.clone();
    a.sort();
    let mut b = keys.clone();
    b.sort();
    assert_eq!(a, b);
    assert_eq!(chunk_long(-1, 2), 0x0000_0002_ffff_ffff);
}

#[test]
fn wg5_solid_render_blocks() {
    use super::tmpl::solid_render;
    let b = bs();
    for n in ["stone", "oak_planks", "deepslate", "andesite", "glass"] { assert!(solid_render(b.id(n)) == (n != "glass"), "{n}"); }
    for n in ["oak_slab", "oak_stairs", "cobweb", "rail", "air"] { assert!(!solid_render(b.id(n)), "{n}"); }
}
