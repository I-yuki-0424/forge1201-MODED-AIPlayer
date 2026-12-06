//! Unit W9 tests: the structure entities' yaw, their tags and markers joining the level, and the oracle comparison
//! (`wg9_oracle_structure_entities`: the server generates each overworld set of SIM_WG_ORACLE/w9 around its chunks and every root entity
//! there is compared with entities.json by type, position, yaw and each NBT key the server saves).
use super::super::super::tests::{d, q};
use super::super::super::Server;
use crate::json::{self, J};
use crate::nbt::{comp, N};
use crate::wg::structure::tmpl::{turn_yaw, How};

/// Entity.rotate + Entity.mirror - getYRot: CLOCKWISE_90 adds 90, CLOCKWISE_180 180, COUNTERCLOCKWISE_90 270 (to the wrapped yaw, the
/// raw one taken off again); FRONT_BACK negates, LEFT_RIGHT gives 180 - yaw.
#[test]
fn wg9_template_yaw() {
    assert_eq!(turn_yaw(10.0, 0, 0), 10.0);
    assert_eq!(turn_yaw(10.0, 1, 0), 100.0);
    assert_eq!(turn_yaw(10.0, 2, 0), 190.0);
    assert_eq!(turn_yaw(10.0, 3, 0), 280.0);
    assert_eq!(turn_yaw(370.0, 0, 0), -350.0, "the wrapped yaw twice, the raw one once (moveTo does not wrap)");
    assert_eq!(turn_yaw(30.0, 0, 2), -30.0);
    assert_eq!(turn_yaw(30.0, 0, 1), 150.0);
}

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("wg9e-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::create_dir_all(&p);
    p
}
/// A server on a fresh flat world (bedrock and three stone), nothing generated yet.
fn flat(tag: &str) -> (Server, std::path::PathBuf) {
    let dir = tmp(tag);
    let l: Vec<N> = [("minecraft:bedrock", 1), ("minecraft:stone", 3)].iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    let g = comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into()))]))]);
    let dims = comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]);
    let w = comp(vec![("seed", N::Long(8)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)), ("dimensions", dims)]);
    let root = comp(vec![("Data", comp(vec![("WorldGenSettings", w), ("LevelName", N::Str("wg9".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).unwrap_or_else(|e| panic!("level.dat {e}"));
    let s = super::super::super::open(d(), &dir.join("region").display().to_string(), "", 0, 0, 2).unwrap_or_else(|e| panic!("open {e}"));
    (s, dir)
}

/// A template villager keeps its tag (type, profession, age), gets the template's turned yaw and, finalized, AssignProfessionWhenSpawned and
/// the follow-range bonus; a mansion's "Group of Allays" makes one to three persistent allays; a swamp hut's cat is all black and
/// persistent; a Sentry shulker is not finalized (no follow-range bonus) and not persistent.
#[test]
fn wg9_structure_entities_join() {
    let (mut s, dir) = flat("join");
    let vd = comp(vec![("level", N::Int(2)), ("profession", N::Str("minecraft:farmer".into())), ("type", N::Str("minecraft:snow".into()))]);
    let tag = comp(vec![("id", N::Str("minecraft:villager".into())), ("Pos", N::List(vec![N::Double(3.5), N::Double(-60.0), N::Double(4.5)])),
        ("Rotation", N::List(vec![N::Float(135.0), N::Float(0.0)])), ("VillagerData", vd), ("Age", N::Int(-24000))]);
    if let Some(g) = s.wgen.as_mut() {
        g.radius = Some(0);
        g.pending_ents.insert((0, 0), vec![
            ("minecraft:villager".into(), [3.5, -60.0, 4.5], How::Template { nbt: tag, finalize: true }),
            ("minecraft:allay".into(), [8.5, -60.0, 8.5], How::Marker("Group of Allays".into())),
            ("minecraft:cat".into(), [10.5, -60.0, 10.5], How::Plain { finalize: true, persist: true, hut: true }),
            ("minecraft:shulker".into(), [12.5, -60.0, 12.5], How::Bare),
            ("minecraft:chest_minecart".into(), [6.5, -59.5, 6.5], How::Plain { finalize: false, persist: false, hut: false }),
        ]);
    }
    s.gen_around(0, 0, 0);
    let live: Vec<_> = s.ents.live().map(|m| (m.kind, m.pos, m.yaw, m.persistent)).collect();
    let vil = s.ents.live().find(|m| m.kind == super::super::super::mob::Kind::Villager).map(|m| s.mob_tag(m)).unwrap_or_else(|| panic!("no villager {live:?}"));
    assert_eq!(vil.get("Rotation").map(|l| l.list().first().map(|x| if let N::Float(f) = x { *f } else { -1.0 })), Some(Some(135.0)));
    let v = vil.get("VillagerData").unwrap_or_else(|| panic!("VillagerData"));
    assert_eq!(v.get("type").map(|x| x.str().to_string()).as_deref(), Some("minecraft:snow"));
    assert_eq!(v.get("profession").map(|x| x.str().to_string()).as_deref(), Some("minecraft:farmer"));
    assert_eq!(vil.get("AssignProfessionWhenSpawned").map(|x| x.int()), Some(1));
    assert!(vil.get("Age").map_or(false, |x| x.int() < 0), "a baby stays a baby");
    let allays = live.iter().filter(|e| e.0 == super::super::super::mob::Kind::Allay).count();
    assert!((1..=3).contains(&allays), "{allays} allays");
    assert!(live.iter().filter(|e| e.0 == super::super::super::mob::Kind::Allay).all(|e| e.3));
    let cat = s.ents.live().find(|m| m.kind == super::super::super::mob::Kind::Cat).map(|m| s.mob_tag(m)).unwrap_or_else(|| panic!("no cat"));
    assert_eq!(cat.get("variant").map(|x| x.str().to_string()).as_deref(), Some("minecraft:all_black"));
    assert_eq!(cat.get("PersistenceRequired").map(|x| x.int()), Some(1));
    let sh = s.ents.live().find(|m| m.kind == super::super::super::mob::Kind::Shulker).unwrap_or_else(|| panic!("no shulker"));
    assert!(!sh.persistent && !sh.a.follow.has("random_spawn_bonus"));
    assert_eq!(live.len(), 3 + allays, "the chest minecart is not modelled");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A mineshaft's chest minecart joins as a vehicle that saves LootTable and LootTableSeed instead of Items; breaking it unpacks the table
/// with its seed at the cart's position (the same stacks LootTable.fill gives) and drops them.
#[test]
fn wg9_chest_minecart_loot() {
    let (mut s, dir) = flat("cart");
    let tag = comp(vec![("LootTable", N::Str("minecraft:chests/abandoned_mineshaft".into())), ("LootTableSeed", N::Long(77))]);
    if let Some(g) = s.wgen.as_mut() {
        g.radius = Some(0);
        g.pending_ents.insert((0, 0), vec![("minecraft:chest_minecart".into(), [6.5, -59.5, 6.5], How::Template { nbt: tag, finalize: false })]);
    }
    s.gen_around(0, 0, 0);
    let v = s.ents.ride.vehicles.iter().flatten().find(|v| v.kind == super::super::super::mob::ride::VKind::ChestMinecart).cloned().unwrap_or_else(|| panic!("no chest minecart"));
    let t = s.vehicle_tag(&v);
    assert_eq!(t.get("LootTable").map(|x| x.str().to_string()).as_deref(), Some("minecraft:chests/abandoned_mineshaft"));
    assert_eq!(t.get("LootTableSeed").map(|x| x.int()), Some(77));
    assert!(t.get("Items").is_none());
    let dd = d();
    let mut x = super::super::super::loot::Ctx::new(&dd); x.origin = v.pos;
    let mut want = vec![None; 27];
    super::super::super::loot_fill::fill("chests/abandoned_mineshaft", &x, &mut want, &mut crate::jrand::JRandom::new(77));
    s.w9_unpack_cart(v.id);
    assert_eq!(s.bes.get(&super::super::super::mob::ride::vcell(v.id)), Some(&want));
    assert!(s.vehicle_tag(&v).get("LootTable").is_none(), "unpacked once");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Our tag against the oracle's: every key we save (the root's UUID left out: a new random one), compounds by key, lists of compounds
/// with an id (attributes) by id, the rest exactly.
fn cmp(a: &N, b: &N, at: &str) -> Option<String> {
    match (a, b) {
        (N::Comp(x), N::Comp(_)) => {
            for (k, v) in x {
                if at.is_empty() && k == "UUID" { continue; }
                match b.get(k) { Some(w) => if let Some(d) = cmp(v, w, &format!("{at}.{k}")) { return Some(d) }, None => return Some(format!("{at}.{k} not in the oracle")) }
            }
            None
        }
        (N::List(x), N::List(y)) if !x.is_empty() && x.iter().all(|e| e.get("id").is_some() && e.get("count").is_none()) => {
            if x.len() != y.len() { return Some(format!("{at}: {} entries vs {}", x.len(), y.len())); }
            for e in x {
                let id = e.get("id").map_or("", |v| v.str());
                match y.iter().find(|f| f.get("id").map_or("", |v| v.str()) == id) { Some(f) => if let Some(d) = cmp(e, f, &format!("{at}[{id}]")) { return Some(d) }, None => return Some(format!("{at}[{id}] not in the oracle")) }
            }
            None
        }
        (N::List(x), N::List(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().find_map(|(i, (v, w))| cmp(v, w, &format!("{at}[{i}]"))),
        _ => crate::nbt::diff(a, b, 0.0, at),
    }
}

/// The requested chunks in groups that touch (Chebyshev distance 1).
fn clusters(chunks: &[(i32, i32)]) -> Vec<Vec<(i32, i32)>> {
    let mut left: Vec<(i32, i32)> = chunks.to_vec();
    let mut out = vec![];
    while let Some(first) = left.pop() {
        let mut g = vec![first];
        let mut k = 0;
        while k < g.len() {
            let c = g[k];
            let (near, far): (Vec<_>, Vec<_>) = left.iter().partition(|o| (o.0 - c.0).abs() <= 1 && (o.1 - c.1).abs() <= 1);
            g.extend(near); left = far; k += 1;
        }
        out.push(g);
    }
    out
}

/// One group of a set: a fresh server of the set's seed whose window and generation radius cover the group, the player at its centre;
/// (equal, compared, not modelled) over the roots in the group's chunks.
fn served_group(seed: i64, ents: &J, made: &J, group: &[(i32, i32)], label: &str) -> (usize, usize, usize) {
    let (x0, x1) = (group.iter().map(|c| c.0).min().unwrap_or(0), group.iter().map(|c| c.0).max().unwrap_or(0));
    let (z0, z1) = (group.iter().map(|c| c.1).min().unwrap_or(0), group.iter().map(|c| c.1).max().unwrap_or(0));
    let (cx, cz) = ((x0 + x1).div_euclid(2), (z0 + z1).div_euclid(2));
    let radius = (x1 - cx).max(cx - x0).max(z1 - cz).max(cz - z0);
    let world = tmp(&format!("o{cx}_{cz}"));
    if label.starts_with("flat/") { classic_flat(&world, seed); }
    let regions = world.join("region").display().to_string();
    let Ok(mut s) = super::super::super::open(d(), &regions, "", cx, cz, radius + 4) else { return (0, 0, 0) };
    s.set_world_seed(seed);
    // the oracle server generated its requested chunks at startup (game time <= 53: a camel's LastPoseTick is max(0, t - 53) = 0)
    s.s.rs.time = 0; s.s.tick = 0;
    s.gen_enable(&world.display().to_string(), 0);
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(radius); g.per_tick = Some(usize::MAX); }
    s.spawn = [cx as f64 * 16.0 + 8.5, f64::NAN, cz as f64 * 16.0 + 8.5];
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    let mut want: Vec<(String, [f64; 3], f32, N)> = vec![];
    for &(x, z) in group {
        // the structures' entities: the ones the chunk held at FEATURES (structure_entities.json), before spawnOriginalMobs
        let mut at_features: Vec<(String, [f64; 3])> = made.get(&format!("{x}_{z}")).arr().iter().map(|e| { let p = e.get("pos"); (e.get("id").s().to_string(), [p.at(0).f(), p.at(1).f(), p.at(2).f()]) }).collect();
        for e in ents.get(&format!("{x}_{z}")).arr() {
        let p = e.get("pos");
        let key = (e.get("id").s().to_string(), [p.at(0).f(), p.at(1).f(), p.at(2).f()]);
        let Some(k) = at_features.iter().position(|f| *f == key) else { continue };
        at_features.remove(k);
        want.push((e.get("id").s().to_string(), [p.at(0).f(), p.at(1).f(), p.at(2).f()], e.get("rot").at(0).f() as f32, super::super::super::save_ents::snbt(e.get("nbt").s()).unwrap_or(N::Comp(vec![]))));
    } }
    let ids: Vec<i32> = super::MADE.with(|m| m.borrow().clone());
    let mine = |m: &super::super::super::mob::Mob| ids.contains(&m.id) && group.contains(&(((m.pos[0].floor() as i32) >> 4), ((m.pos[2].floor() as i32) >> 4)));
    let mut got: Vec<(String, [f64; 3], f32, N)> = s.ents.live().filter(|m| mine(m) && s.vehicle_id(m.id).is_none()).map(|m| (format!("minecraft:{}", m.kind.name()), m.pos, m.yaw, s.mob_tag(m))).collect();
    // the mineshafts' chest minecarts (vehicles with their packed loot)
    let in_group = |p: [f64; 3]| group.contains(&(((p[0].floor() as i32) >> 4), ((p[2].floor() as i32) >> 4)));
    got.extend(s.ents.ride.vehicles.iter().flatten().filter(|v| ids.contains(&v.id) && in_group(v.pos)).map(|v| (format!("minecraft:{}", v.kind.name()), v.pos, v.yaw, s.vehicle_tag(v))));
    let (mut eq, mut n, mut skip) = (0, 0, 0);
    for w in &want {
        if super::super::super::mob::Kind::of(&w.0).is_none() && w.0 != "minecraft:chest_minecart" { skip += 1; continue; }
        n += 1;
        // the Sentry shulkers' yaw is LivingEntity's unseeded Math.random
        let yaw_ok = |g: &(String, [f64; 3], f32, N)| w.0 == "minecraft:shulker" || g.2 == w.2;
        match got.iter().position(|g| g.0 == w.0 && g.1 == w.1 && yaw_ok(g)) {
            Some(i) => {
                let g = got.remove(i);
                let mut ours = g.3.clone();
                if w.0 == "minecraft:shulker" { ours.remove("Rotation"); }
                // a chicken's EggLayTime is drawn on its own unseeded random (Chicken's constructor: random.nextInt(6000) + 6000)
                if w.0 == "minecraft:chicken" { ours.remove("EggLayTime"); }
                match cmp(&ours, &w.3, "") { None => eq += 1, Some(dd) => println!("  wg9 {label} {} {:?}: {dd}", w.0, w.1) }
            }
            None => println!("  wg9 {label} missing {} {:?} yaw {}", w.0, w.1, w.2),
        }
    }
    for g in &got { println!("  wg9 {label} not in the oracle: {} {:?} yaw {}", g.0, g.1, g.2); }
    let _ = std::fs::remove_dir_all(&world);
    (eq, n, skip)
}

#[test]
fn wg9_oracle_structure_entities() {
    use std::io::Write;
    let Ok(root) = std::env::var("SIM_WG_ORACLE") else { println!("SKIP wg9 structure entities: SIM_WG_ORACLE unset"); return };
    let mut lines = vec![];
    // the overworld sets with structure mobs (villages, a mansion, swamp huts, an outpost's set); the End's city lies outside any window
    for set in ["w7v/1", "w7m/1", "w5/42", "w4/42", "w7v/42", "flat/42"] {
        let dir = std::path::Path::new(&root).join("w9").join(set);
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok().and_then(|t| json::parse(&t).ok());
        let (Some(ents), Some(made), Some(req)) = (read("entities.json"), read("structure_entities.json"), read("request.json")) else { println!("SKIP wg9 {set}: no structure_entities.json"); continue };
        let seed = req.get("seed").i();
        let chunks: Vec<(i32, i32)> = req.get("chunks").arr().iter().map(|c| (c.at(0).i() as i32, c.at(1).i() as i32)).collect();
        let (mut eq, mut n, mut skip) = (0, 0, 0);
        let t0 = std::time::Instant::now();
        for g in clusters(&chunks) { super::MADE.with(|m| m.borrow_mut().clear()); let (a, b, c) = served_group(seed, &ents, &made, &g, set); eq += a; n += b; skip += c; }
        lines.push(format!("ORACLE structure-entities {set} {eq}/{n} generated entities equal by type, position, yaw and every NBT key the server saves (structure pieces' entities; types not modelled: {skip}; {:.1} s)", t0.elapsed().as_secs_f64()));
    }
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{}\n", lines.join("\n")).as_bytes());
    let _ = out.flush();
}

/// level.dat of the oracle's classic flat set: bedrock, two dirt, grass; plains; features and lakes off; structure_overrides villages.
fn classic_flat(world: &std::path::Path, seed: i64) {
    let l: Vec<N> = [("minecraft:bedrock", 1), ("minecraft:dirt", 2), ("minecraft:grass_block", 1)].iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    let set = comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into())), ("features", N::Byte(0)), ("lakes", N::Byte(0)),
        ("structure_overrides", N::List(vec![N::Str("minecraft:villages".into())]))]);
    let g = comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", set)]);
    let dims = comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]);
    let w = comp(vec![("seed", N::Long(seed)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)), ("dimensions", dims)]);
    let lvl = comp(vec![("Data", comp(vec![("WorldGenSettings", w), ("LevelName", N::Str("wg9flat".into()))]))]);
    let _ = std::fs::write(world.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&lvl)));
}

/// Part 4: a classic flat world (bedrock, two dirt, grass; plains; features and lakes off; structure_overrides
/// [minecraft:villages]) served around the village the real server starts at chunk 9, 11 for seed 42 (SIM_WG_ORACLE/w9/flat/42), each
/// chunk's FULL and post-processed cells against the oracle (Gen::init_flat: the village through the flat generator's Placer).
#[test]
fn wg9_oracle_flat() {
    use std::io::Write;
    let Ok(root) = std::env::var("SIM_WG_ORACLE") else { println!("SKIP wg9 flat: SIM_WG_ORACLE unset"); return };
    let dir = format!("{root}/w9/flat/42");
    if !std::path::Path::new(&format!("{dir}/done.json")).exists() { println!("SKIP wg9 flat: no {dir}"); return; }
    let world = tmp("flat");
    classic_flat(&world, 42);
    let Ok(mut s) = super::super::super::open(d(), &world.join("region").display().to_string(), "", 9, 11, 4) else { println!("SKIP wg9 flat: open"); return };
    s.set_world_seed(42);
    s.gen_enable(&world.display().to_string(), 0);
    let chunks: Vec<(i32, i32)> = (9..=13).flat_map(|z| (7..=11).map(move |x| (x, z))).collect();
    s.gen_chunks(&chunks);
    let line = super::super::super::wgen_tests::compare(&s, &dir, "classic flat with villages, chunks 7..11 x 9..13", "42", &chunks).replacen("ORACLE served", "ORACLE flat", 1);
    let _ = std::fs::remove_dir_all(&world);
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{line}\n").as_bytes());
    let _ = out.flush();
}
