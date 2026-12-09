//! Unit W6 tests: the level's generator from level.dat, flat and debug chunks, a saved world that never makes a generator, the marks of
//! NOISE and CARVERS, saving a generated world and opening it again, and the oracle comparison of the chunks a fresh server on seed 42
//! serves to a player at 0, 0 (overworld, a Nether arrival, an End arrival) with the real server's `full` and `post` dumps:
//! `ORACLE served ...`.
use super::tests::{d, q, world};
use super::wgen::{self, Gen, Source};
use super::Server;
use crate::json::{self, J};
use crate::nbt::{comp, N};
use crate::wg::feature::bs::bs;
use std::collections::HashMap;

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("wg6-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::create_dir_all(&p);
    p
}
fn write_level(dir: &std::path::Path, seed: i64, generator: N) {
    let dims = comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", generator)]))]);
    let w = comp(vec![("seed", N::Long(seed)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)), ("dimensions", dims)]);
    let root = comp(vec![("Data", comp(vec![("WorldGenSettings", w), ("LevelName", N::Str("wg6".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).expect("level.dat");
}
fn flat_gen(layers: &[(&str, i32)], biome: &str) -> N {
    let l: Vec<N> = layers.iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str(biome.into()))]))])
}

#[test]
fn wg6_settings_from_level_dat() {
    let dir = tmp("settings");
    // no level.dat: the server's seed and the default preset
    assert_eq!(wgen::settings(&dir.display().to_string(), 0, 99), (99, Source::Noise("minecraft:overworld".into()), true));
    assert_eq!(wgen::settings("", 1, 5).1, Source::Noise("minecraft:nether".into()));
    write_level(&dir, 7, flat_gen(&[("minecraft:bedrock", 1), ("minecraft:stone", 3)], "minecraft:desert"));
    let (seed, src, f) = wgen::settings(&dir.display().to_string(), 0, 99);
    assert_eq!((seed, f), (7, true));
    assert_eq!(src, Source::Flat(vec![("minecraft:bedrock".into(), 1), ("minecraft:stone".into(), 3)], "minecraft:desert".into()));
    // a dimension level.dat does not name: its default noise settings
    assert_eq!(wgen::settings(&dir.display().to_string(), 2, 99).1, Source::Noise("minecraft:end".into()));
    let noise = comp(vec![("type", N::Str("minecraft:noise".into())), ("settings", N::Str("minecraft:large_biomes".into()))]);
    write_level(&dir, -3, noise);
    assert_eq!(wgen::settings(&dir.display().to_string(), 0, 99), (-3, Source::Noise("minecraft:large_biomes".into()), true));
    let debug = comp(vec![("type", N::Str("minecraft:debug".into()))]);
    write_level(&dir, 1, debug);
    assert_eq!(wgen::settings(&dir.display().to_string(), 0, 99).1, Source::Debug);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wg6_debug_grid_states() {
    let d = d();
    // DebugLevelSource.getBlockStateFor: odd positive x and z only, k = (x / 2) * GRID_WIDTH + z / 2 in registry order
    let n = d.unknown as i32;
    let w = (n as f64).sqrt().ceil() as i32;
    assert_eq!(wgen::debug_state(&d, 1, 1), 0);
    assert_eq!(wgen::debug_state(&d, 1, 3), 1);
    assert_eq!(wgen::debug_state(&d, 3, 1), w as u16);
    assert_eq!(wgen::debug_state(&d, 2, 1), d.air);
    assert_eq!(wgen::debug_state(&d, -1, 1), d.air);
    assert_eq!(wgen::debug_state(&d, 2 * w + 1, 2 * w + 1), d.air);
}

#[test]
fn wg6_saved_world_never_makes_a_generator() {
    // every chunk the player needs is loaded: no generator, no change
    let mut s = world();
    s.wgen = Some(Box::new(Gen::new(0, 1, Source::Noise("minecraft:overworld".into()), true)));
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(4); }
    let before: Vec<Option<u16>> = (-16..32).flat_map(|x| (-16..32).map(move |z| (x, z))).map(|(x, z)| s.s.blk(x, 63, z)).collect();
    q(&mut s, r#"{"op":"tick","n":3}"#);
    assert_eq!(s.gen_around(0, 0, 5), 0);
    let g = s.wgen.as_ref().expect("gen");
    assert!(!g.made_generator() && g.chunks == 0);
    let after: Vec<Option<u16>> = (-16..32).flat_map(|x| (-16..32).map(move |z| (x, z))).map(|(x, z)| s.s.blk(x, 63, z)).collect();
    assert_eq!(before, after);
}

#[test]
fn wg6_flat_world_generated_saved_and_reopened() {
    let dir = tmp("flat");
    write_level(&dir, 11, flat_gen(&[("minecraft:bedrock", 1), ("minecraft:dirt", 2), ("minecraft:grass_block", 1)], "minecraft:plains"));
    let regions = dir.join("region").display().to_string();
    let mut s = super::open(d(), &regions, "", 0, 0, 2).expect("open");
    assert!(s.wgen.is_some());
    assert!(s.s.blk(0, -64, 0).is_none());
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(1); }
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    assert_eq!(s.wgen.as_ref().map(|g| g.chunks), Some(9));
    let n = |s: &Server, x, y, z| s.s.blk(x, y, z).map(|b| s.d.block(b).name.clone());
    for (x, z) in [(-16, -16), (0, 0), (31, 31)] {
        assert_eq!(n(&s, x, -64, z).as_deref(), Some("bedrock"));
        assert_eq!(n(&s, x, -63, z).as_deref(), Some("dirt"));
        assert_eq!(n(&s, x, -62, z).as_deref(), Some("dirt"));
        assert_eq!(n(&s, x, -61, z).as_deref(), Some("grass_block"));
        assert_eq!(n(&s, x, -60, z).as_deref(), Some("air"));
    }
    assert!(s.s.blk(32, -64, 0).is_none(), "outside the radius stays unloaded");
    assert_eq!(s.ents.biomes.at([5, -60, 5]), "plains");
    // the player stands on the generated ground
    let p = s.players[s.pidx("A").expect("A")].pos;
    assert_eq!(p[1], -60.0);
    // a tick with the player at the edge: the next ring
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(2); g.per_tick = Some(4); }
    q(&mut s, r#"{"op":"tick","n":1}"#);
    assert_eq!(s.wgen.as_ref().map(|g| g.chunks), Some(13), "at most per_tick chunks a tick, nearest first");
    // distance 2, then north to south, west to east: the first four are -2..1 of row -2
    assert!(s.s.blk(-32, -64, -32).is_some() && s.s.blk(16, -64, -32).is_some() && s.s.blk(32, -64, -32).is_none() && s.s.blk(-32, -64, 0).is_none());
    q(&mut s, r#"{"op":"tick","n":3}"#);
    assert_eq!(s.wgen.as_ref().map(|g| g.chunks), Some(25));
    // saved, then opened again: the same chunks, nothing generated again
    s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000);
    assert_eq!(s.command("save-all flush"), "Saving the game (this may take a moment!)\nSaved the game");
    let mut s2 = super::open(d(), &regions, "", 0, 0, 2).expect("open again");
    if let Some(g) = s2.wgen.as_mut() { g.radius = Some(2); }
    q(&mut s2, r#"{"op":"join","p":"A"}"#);
    assert_eq!(s2.wgen.as_ref().map(|g| g.chunks), Some(0));
    for x in -32..48 { for z in -32..48 { for y in -64..-56 { assert_eq!(s2.s.blk(x, y, z), s.s.blk(x, y, z), "{x} {y} {z}"); } } }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wg6_noise_and_carver_postprocessing_marks() {
    // doFill marks the aquifer's fluids it wants updated; carveBlock its fluids
    let g = crate::wg::WorldGen::new(42, "minecraft:overworld", None).expect("wg");
    let (mut marks, mut fluid) = (0, 0);
    for cx in -2..=2 {
        let (p, _, post) = g.generate_carved_post(cx, 0, Default::default());
        for &(x, y, z) in &post {
            assert!((x >> 4, z >> 4) == (cx, 0), "{x} {y} {z}");
            let s = p.get(x & 15, y, z & 15);
            marks += 1;
            if s.starts_with("minecraft:water") || s.starts_with("minecraft:lava") { fluid += 1; }
        }
    }
    // the marks are fluids (a later carver may have replaced a few: it carves stone, not fluids)
    assert!(marks > 0 && fluid * 10 >= marks * 9, "{fluid}/{marks}");
}

#[test]
fn wg6_new_levels_are_unloaded_until_generated() {
    // dims.rs makes a level without regions as unloaded chunks (not air) when the world generates; the generator settings per dimension
    let dir = tmp("levels");
    write_level(&dir, 5, flat_gen(&[("minecraft:stone", 1)], "minecraft:plains"));
    let regions = dir.join("region").display().to_string();
    let mut s = super::open(d(), &regions, "", 0, 0, 2).expect("open");
    assert!(s.ensure_level(super::dims::NETHER));
    let (unloaded, src, seed) = s.with_level(super::dims::NETHER, |l| (l.s.blk(0, 64, 0).is_none(), l.wgen.as_ref().map(|g| g.source.clone()), l.wgen.as_ref().map(|g| g.seed))).expect("nether");
    assert!(unloaded);
    assert_eq!(src, Some(Source::Noise("minecraft:nether".into())));
    assert_eq!(seed, Some(5));
    // without world generation (SIM_WORLDGEN=0 or an in-memory world) a new level is air, as before
    let mut w = world();
    assert!(w.ensure_level(super::dims::END));
    assert_eq!(w.with_level(super::dims::END, |l| l.s.blk(0, 64, 0).map(|b| l.d.block(b).name.clone())).flatten().as_deref(), Some("air"));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the oracle ----
fn oracle_dir(name: &str) -> Option<String> {
    let root = std::env::var("SIM_WG_ORACLE").ok()?;
    let d = format!("{root}/{name}");
    if std::path::Path::new(&format!("{d}/done.json")).exists() { Some(d) } else { None }
}
fn read(p: &str) -> Option<J> { json::parse(&std::fs::read_to_string(p).ok()?).ok() }
/// The structure piece boxes of a set (structures.json): cells the structures unit (W5) places.
fn piece_boxes(dir: &str) -> Vec<[i32; 6]> {
    let sj = read(&format!("{dir}/structures.json")).unwrap_or(J::Null);
    let mut boxes: Vec<[i32; 6]> = vec![];
    for (_, starts) in sj.obj() { for st in starts.arr() { for pc in st.get("pieces").arr() {
        let v = [0, 1, 2, 3, 4, 5].map(|i| pc.get("box").at(i).i() as i32);
        if !boxes.contains(&v) { boxes.push(v); }
    } } }
    boxes
}
/// Compares the level's chunks `chunks` with the oracle's `full` (the tile: blocks as FULL left them) and `post` (the level's blocks after
/// the post-processing) dumps. Returns the ORACLE line.
pub(super) fn compare(s: &Server, dir: &str, label: &str, seed: &str, chunks: &[(i32, i32)]) -> String {
    let b = bs();
    let boxes = piece_boxes(dir);
    let in_piece = |x: i32, y: i32, z: i32| boxes.iter().any(|q| x >= q[0] && x <= q[3] && y >= q[1] && y <= q[4] && z >= q[2] && z <= q[5]);
    let (mut exact, mut exact_free, mut n) = (0, 0, 0);
    let (mut cells, mut full_ok, mut post_ok, mut free_ok, mut free_cells) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut pairs: HashMap<(String, String, &str), u64> = HashMap::new();
    let mut bad_chunks = vec![];
    let (mut post_changed, mut post_changed_ok, mut post_only, mut missed) = (0u64, 0u64, vec![], vec![]);
    for &(cx, cz) in chunks {
        let (Some(of), Some(op)) = (read(&format!("{dir}/full/{cx}_{cz}.json")), read(&format!("{dir}/post/{cx}_{cz}.json"))) else { continue };
        n += 1;
        let (mut bad, mut bad_free) = (0u64, 0u64);
        // the cells the oracle's post-processing changed, and the cells where only the post stage differs
        let cells_of = |o: &J| -> Vec<String> {
            let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
            o.get("sections").arr().iter().flat_map(|sec| (0..4096usize).map(move |i| if sec.arr().is_empty() { sec.i() } else { sec.at(i).i() })).map(|k| pal.get(k as usize).copied().unwrap_or("?").to_string()).collect()
        };
        let (fa, pa) = (cells_of(&of), cells_of(&op));
        let min_y = of.get("minY").i() as i32;
        for (i, (a, p)) in fa.iter().zip(pa.iter()).enumerate() {
            let i = i as i32;
            let (x, y, z) = ((cx << 4) + (i & 15), min_y + (i >> 8), (cz << 4) + ((i >> 4) & 15));
            let full_got = s.s.tile.get(x, y, z).map(|id| b.to_str(id)).unwrap_or_default();
            let post_got = s.s.blk(x, y, z).map(|id| b.to_str(id)).unwrap_or_default();
            if a != p { post_changed += 1; if post_got == *p { post_changed_ok += 1; } else if missed.len() < 12 { missed.push(format!("{x} {y} {z} {a} -> {p} got {post_got}")); } }
            if full_got == *a && post_got != *p && post_only.len() < 12 { post_only.push(format!("{x} {y} {z} want {p} got {post_got}")); }
        }
        for (stage, o) in [("full", &of), ("post", &op)] {
            let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
            let min_y = o.get("minY").i() as i32;
            for (si, sec) in o.get("sections").arr().iter().enumerate() { for i in 0..4096i32 {
                let (x, y, z) = ((cx << 4) + (i & 15), min_y + si as i32 * 16 + (i >> 8), (cz << 4) + ((i >> 4) & 15));
                let want = pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i as usize).i() } as usize).copied().unwrap_or("?");
                let got = if stage == "full" { s.s.tile.get(x, y, z) } else { s.s.blk(x, y, z) };
                let got = got.map_or("unloaded".to_string(), |id| b.to_str(id));
                let ok = got == want;
                let piece = in_piece(x, y, z);
                if stage == "full" { cells += 1; if ok { full_ok += 1; } if !piece { free_cells += 1; if ok { free_ok += 1; } } } else if ok { post_ok += 1; }
                if !ok { bad += 1; if !piece { bad_free += 1; } *pairs.entry((want.to_string(), got, stage)).or_default() += 1; }
            } }
        }
        if bad == 0 { exact += 1; } else { bad_chunks.push(format!("{cx},{cz}:{bad}")); }
        if bad_free == 0 { exact_free += 1; }
    }
    let mut pv: Vec<_> = pairs.into_iter().collect();
    pv.sort_by(|a, b| b.1.cmp(&a.1));
    for ((want, got, st), k) in pv.iter().take(25) { println!("  {label} {st}: want {want} got {got}: {k}"); }
    println!("  {label} chunks with differences: {}", bad_chunks.join(" "));
    println!("  {label} cells the post-processing changed in the oracle: {post_changed_ok}/{post_changed} reproduced; cells right at full, wrong at post: {}; missed: {}", post_only.join("; "), missed.join("; "));
    format!("ORACLE served {seed} {exact}/{n} chunks exact ({label}; full {full_ok}/{cells} cells, post {post_ok}/{cells}; outside structure pieces {free_ok}/{free_cells} full cells, {exact_free}/{n} chunks exact)")
}
/// Unit W8: the entities generation put into the compared chunks (the oracle's entities.json: the ProtoChunk's entities at SPAWN) against
/// the level's mobs in those chunks, by type, position and yaw. None without the dump.
fn entities_line(s: &Server, dir: &str, label: &str, chunks: &[(i32, i32)]) -> Option<String> {
    let o = read(&format!("{dir}/entities.json"))?;
    // the roots (a jockey's rider is in its vehicle's Passengers), with whether they carry a passenger
    let mut want: Vec<(String, [f64; 3], f32, bool)> = vec![];
    for &(cx, cz) in chunks { for e in o.get(&format!("{cx}_{cz}")).arr() {
        let p = e.get("pos");
        want.push((e.get("id").s().to_string(), [p.at(0).f(), p.at(1).f(), p.at(2).f()], e.get("rot").at(0).f() as f32, e.get("nbt").s().contains("Passengers:")));
    } }
    let got: Vec<(String, [f64; 3], f32, bool)> = s.ents.live().filter(|m| chunks.contains(&(((m.pos[0].floor() as i32) >> 4), ((m.pos[2].floor() as i32) >> 4))) && s.vehicle_id(m.id).is_none())
        .map(|m| (format!("minecraft:{}", m.kind.name()), m.pos, m.yaw, !s.passengers_of(m.id).is_empty())).collect();
    let mut left = got.clone();
    let (mut ok, mut draws) = (0, 0);
    for w in &want {
        match left.iter().position(|g| g.0 == w.0 && g.1 == w.1 && g.2 == w.2 && g.3 == w.3) {
            Some(i) => {
                left.remove(i); ok += 1;
                // finalizeSpawn's draws on the WorldGenRegion's random: the follow range's random_spawn_bonus, a sheep's colour
                let nbt = o.get(&format!("{}_{}", (w.1[0].floor() as i32) >> 4, (w.1[2].floor() as i32) >> 4)).arr().iter()
                    .find(|e| e.get("pos").at(0).f() == w.1[0] && e.get("pos").at(1).f() == w.1[1] && e.get("pos").at(2).f() == w.1[2]).map(|e| e.get("nbt").s().to_string()).unwrap_or_default();
                // the root's own attributes come after its Passengers (CompoundTag sorts the keys)
                let bonus = nbt.rfind("id:\"minecraft:random_spawn_bonus\"").and_then(|k| nbt[..k].rfind("amount:").map(|a| nbt[a + 7..k].trim_end_matches([',', 'd']).to_string()))
                    .and_then(|v| v.parse::<f64>().ok());
                let color = nbt.find("Color:").and_then(|k| nbt[k + 6..].split('b').next().and_then(|v| v.parse::<u8>().ok()));
                let m = s.ents.live().find(|m| m.pos == w.1 && s.vehicle_id(m.id).is_none());
                let same = m.map_or(false, |m| m.a.follow.get("random_spawn_bonus") == bonus && color.map_or(true, |c| m.own.color == c));
                if same { draws += 1; } else {
                    let ours = m.map(|m| (m.a.follow.get("random_spawn_bonus"), m.own.color, s.passengers_of(m.id).iter().filter_map(|&p| s.ents.get(p)).map(|p| p.a.follow.get("random_spawn_bonus")).collect::<Vec<_>>()));
                    println!("  {label} entity {w:?}: finalizeSpawn draws differ (oracle bonus {bonus:?} colour {color:?}; ours {ours:?}; oracle nbt {nbt})");
                }
            }
            None => println!("  {label} entity missing: {w:?}"),
        }
    }
    for g in &left { println!("  {label} entity not in the oracle: {g:?}"); }
    Some(format!("ORACLE served-entities 42 {ok}/{} generated entities equal by type, position, yaw and rider ({label}; the server made {}; {draws}/{ok} with the same finalizeSpawn draws)", want.len(), got.len()))
}
fn timing(s: &Server, label: &str) {
    if let Some(g) = s.wgen.as_ref() {
        let n = g.chunks.max(1) as f64;
        println!("  {label}: {} chunks FULL; ms setup {:.0}, structures+beards {:.0}, carvers+features {:.0}, full/light/spawn/post {:.0}; {:.1} ms per FULL chunk",
            g.chunks, g.ms[0], g.ms[1], g.ms[2], g.ms[3], (g.ms[1] + g.ms[2] + g.ms[3]) / n);
    }
}
fn served_overworld() -> Vec<String> {
    let Some(dir) = oracle_dir("42") else { println!("SKIP served 42: SIM_WG_ORACLE unset"); return vec![] };
    let world = tmp("served");
    let regions = world.join("region").display().to_string();
    let mut s = super::open(d(), &regions, "", 0, 0, 8).expect("open");
    s.set_world_seed(42);
    let root = world.display().to_string();
    s.gen_enable(&root, 0);
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(2); }
    s.spawn = [0.5, f64::NAN, 0.5];
    // the join generates the spawn area (no tick: the level's ticks would go on from there, the oracle's stop at post)
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    timing(&s, "overworld 42");
    println!("  overworld 42: {} mobs spawned at generation", s.ents.live().count());
    let chunks: Vec<(i32, i32)> = (-2..=2).flat_map(|z| (-2..=2).map(move |x| (x, z))).collect();
    let mut out = vec![compare(&s, &dir, "overworld player at 0,0", "42", &chunks)];
    out.extend(entities_line(&s, &dir, "overworld player at 0,0", &chunks));
    // saved and opened again: the same chunks
    s.save.dir = Some(root.clone()); s.save.stamp = Some(1_700_000_000);
    s.command("save-all flush");
    let mut s2 = super::open(d(), &regions, "", 0, 0, 8).expect("reopen");
    let mut same = 0;
    for &(cx, cz) in &chunks {
        let eq = (-64..320).all(|y| (0..16).all(|z| (0..16).all(|x| s2.s.blk(cx * 16 + x, y, cz * 16 + z) == s.s.blk(cx * 16 + x, y, cz * 16 + z))));
        let bio = s2.ents.biomes.at([cx * 16, 64, cz * 16]) == s.ents.biomes.at([cx * 16, 64, cz * 16]);
        if eq && bio { same += 1; }
    }
    out.push(format!("ORACLE served-reopen 42 {same}/{} chunks equal after save and reopen", chunks.len()));
    // generation goes on from the saved proto chunks (the decorated ring, the chunks at CARVERS) as in the server that made them
    if let Some(g) = s2.wgen.as_mut() { g.radius = Some(3); g.per_tick = Some(usize::MAX); }
    q(&mut s2, r#"{"op":"join","p":"B"}"#);
    s.gen_around(0, 0, 3);
    let ring: Vec<(i32, i32)> = (-3..=3).flat_map(|z| (-3..=3).map(move |x| (x, z))).filter(|c: &(i32, i32)| c.0.abs() == 3 || c.1.abs() == 3).collect();
    let mut cont = 0;
    for &(cx, cz) in &ring {
        let eq = (-64..320).all(|y| (0..16).all(|z| (0..16).all(|x| { let (a, b) = (s2.s.blk(cx * 16 + x, y, cz * 16 + z), s.s.blk(cx * 16 + x, y, cz * 16 + z)); a.is_some() && a == b })));
        if eq { cont += 1; }
    }
    out.push(format!("ORACLE served-continue 42 {cont}/{} chunks of the next ring equal, generated after reopening and in the server that saved", ring.len()));
    let _ = std::fs::remove_dir_all(&world);
    out
}
fn served_arrival(set: &str, dim: u8, pos: [f64; 3], radius: i32, chunks: Vec<(i32, i32)>) -> Option<String> {
    let Some(dir) = oracle_dir(set) else { println!("SKIP served {set}: SIM_WG_ORACLE unset"); return None };
    let world = tmp(&format!("arrive{dim}"));
    let regions = world.join("region").display().to_string();
    let mut s = super::open(d(), &regions, "", 0, 0, 8).expect("open");
    s.set_world_seed(42);
    let root = world.display().to_string();
    s.gen_enable(&root, 0);
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(radius); }
    s.spawn = [0.5, f64::NAN, 0.5];
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    // the arrival: the level made, its generation radius, the player moved there, one tick
    assert!(s.ensure_level(dim));
    // one batch: the whole square in the arrival's tick (the oracle decorates its 5 x 5 at once)
    s.with_level(dim, |l| if let Some(g) = l.wgen.as_mut() { g.radius = Some(radius); g.per_tick = Some(usize::MAX); });
    let pi = s.pidx("A").expect("A");
    assert!(s.change_dimension(pi, dim, pos, 0.0, 0.0, false));
    // the level's chunk loading of the tick (ServerLevel.tick would then run the dragon fight, which builds the exit portal)
    s.with_level(dim, |l| l.gen_tick());
    let label = format!("{set} arrival");
    let line = s.with_level(dim, |l| { timing(l, &label); (compare(l, &dir, &label, "42", &chunks), entities_line(l, &dir, &label, &chunks)) });
    let _ = std::fs::remove_dir_all(&world);
    line.map(|(a, b)| match b { Some(b) => format!("{a}\n{b}"), None => a })
}

/// The fresh server of seed 42 with a player at 0, 0 (generation radius 2: the oracle's 5 x 5 FULL, its 7 x 7 decorated row by row),
/// a Nether arrival at 0, 0 (radius 1: the oracle's 3 x 3) and an End arrival (the dragon arena's ticket generates the window; the
/// oracle's 3 x 3 of the island compared). The ORACLE lines come last, in one write.
#[test]
fn wg6_oracle_served_chunks() {
    use std::io::Write;
    let mut lines = served_overworld();
    let three: Vec<(i32, i32)> = (-1..=1).flat_map(|z| (-1..=1).map(move |x| (x, z))).collect();
    lines.extend(served_arrival("42-nether", super::dims::NETHER, [0.5, 70.0, 0.5], 1, three.clone()));
    lines.extend(served_arrival("42-end", super::dims::END, [100.5, 49.0, 0.5], 1, three));
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{}\n", lines.join("\n")).as_bytes());
    let _ = out.flush();
    if !lines.is_empty() && std::env::args().skip(1).any(|a| a.starts_with("wg6_oracle")) { std::process::exit(0); }
}

/// Unit r5fluid (docs/proposed/sim-real/unit-r5fluid.md): the fluid cells of mine_b's box + ring (x, z -1..16, y bottom..top) of a fresh
/// server on `seed` with a player at 0, 0, before and after `ticks` game ticks: (lava, water) by block name, as mine_b's scan counts kinds.
fn r5_fluids(seed: i64, top: i32, ticks: i64) -> ((u32, u32), (u32, u32), usize) {
    let world = tmp(&format!("r5f{seed}"));
    let regions = world.join("region").display().to_string();
    let mut s = super::open(d(), &regions, "", 0, 0, 4).expect("open");
    s.set_world_seed(seed);
    let root = world.display().to_string();
    s.gen_enable(&root, 0);
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(3); g.per_tick = Some(usize::MAX); }
    s.w10.radius = Some(3);
    s.spawn = [0.5, f64::NAN, 0.5];
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    let dd = d();
    let count = |s: &mut Server| {
        let (mut lava, mut water) = (0, 0);
        for y in -59..=top { for x in -1..=16 { for z in -1..=16 {
            let Some(st) = s.s.blk(x, y, z) else { continue };
            match dd.block(st).name.as_str() { "lava" => lava += 1, "water" => water += 1, _ => {} }
        } } }
        (lava, water)
    };
    let before = count(&mut s);
    let waiting = s.s.fl.ticks.of_chunk(0, 0).len() + s.s.fl.ticks.of_chunk(0, 1).len() + s.s.fl.ticks.of_chunk(1, 0).len();
    let mut after = before;
    for k in 0..ticks / 100 {
        // only the level's scheduled fluid ticks (ServerLevel.tick's fluidTicks.tick), 100 game ticks: the rest of a server tick is not the question
        for _ in 0..100 {
            s.s.rs.time = s.s.rs.time.max(s.s.tick) + 1;
            s.s.tick = s.s.rs.time;
            let t = s.s.rs.time;
            s.s.fl.ticks.collect(t, 65536);
            while let Some((p, ty)) = s.s.fl.ticks.next() { crate::fluid::tick_scheduled(&mut s.s, p, ty); }
        }
        after = count(&mut s);
        println!("  r5fluid {seed} tick {} lava {} water {} fluid ticks waiting {}", (k + 1) * 100, after.0, after.1, s.s.fl.ticks.count());
    }
    let _ = std::fs::remove_dir_all(&world);
    (before, after, waiting)
}

#[test]
fn r5fluid_generation_fluid_ticks_flow() {
    // seed 9208748567382084859 (B2 line real-mnb-q6): fresh generation holds lava 739 / water 19 in the box + ring, as the real server's
    // generation (wg-oracle features dump) does; the real test world scanned lava 666 / water 140 after its springs had flowed
    let (before, after, waiting) = r5_fluids(9208748567382084859, 72, 600);
    println!("R5FLUID q6 generated lava {} water {}, after 600 ticks lava {} water {} (generation fluid ticks waiting at join: {waiting})", before.0, before.1, after.0, after.1);
    assert_eq!(before, (739, 19), "fresh generation = the real server's (oracle) counts");
    assert!(waiting > 0, "springs schedule their fluid ticks");
    // the real test world's scan, exactly (mine_b-b2v-1207-2152/mine_b-w6.json): the springs' fluid ticks were all it lacked
    assert_eq!(after, (666, 140), "after the generation fluid ticks = the real scan");
    // seed 6787335518947524859 (real-mnb-r5, top 131): the real scan's ring held lava 1; the lava spring at 11, 22, 18 flows into the ring
    // (the water pool at 3, 31, -1 depends on the decoration order: in 3 of 7 orders of the oracle, so it is no server gap)
    let (b5, a5, _) = r5_fluids(6787335518947524859, 131, 600);
    println!("R5FLUID r5 generated lava {} water {}, after 600 ticks lava {} water {}", b5.0, b5.1, a5.0, a5.1);
    assert_eq!(b5.0, 0, "no lava in the box + ring at generation");
    assert!(a5.0 >= 1, "the lava spring reaches the ring");
}
