//! Tests of the saved world (unit SV, FILTER svsave): the writers against the readers, a saved world opened again, a real chunk written back.
use super::items::Item;
use super::mob::Kind;
use super::save_ents::{item_tag, snbt};
use super::tests::{d, q, world};
use super::Server;
use crate::nbt::{self, comp, N};

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("svsave-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    p
}
fn saving(s: &mut Server, dir: &std::path::Path) { s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000); }

/// The writer is the reader's inverse for every tag type, modified UTF-8 included; trees compare as maps.
#[test]
fn nbt_writer_round_trips_svsave() {
    let t = comp(vec![("b", N::Byte(-3)), ("s", N::Short(-300)), ("i", N::Int(1 << 30)), ("l", N::Long(-1 << 40)), ("f", N::Float(0.1)), ("d", N::Double(-2.5e-7)),
        ("ba", N::Bytes(vec![1, -1, 7])), ("str", N::Str("é\u{0}x\u{1F600}".into())), ("li", N::List(vec![N::Int(1), N::Int(2)])), ("e", N::List(vec![])),
        ("c", comp(vec![("k", N::Str("v".into()))])), ("ia", N::Ints(vec![1, -2])), ("la", N::Longs(vec![i64::MIN, 5]))]);
    let back = nbt::parse(&nbt::write(&t)).expect("parse");
    // the reader is lossy on U+0000 and surrogates (from_utf8_lossy): compare the rest bit for bit
    if let Some(dd) = nbt::diff(&t, &back, 0.0, "") { assert!(dd.starts_with(".str"), "{}", dd); }
    let mut t2 = t.clone(); t2.put("str", N::Str("plain é".into()));
    assert!(nbt::same(&t2, &nbt::parse(&nbt::write(&t2)).expect("parse"), 0.0));
    let swapped = comp(vec![("x", N::Int(1)), ("y", N::Int(2))]);
    assert!(nbt::same(&swapped, &comp(vec![("y", N::Int(2)), ("x", N::Int(1))]), 0.0));
    assert!(!nbt::same(&swapped, &comp(vec![("y", N::Int(2)), ("x", N::Short(1))]), 0.0));
}

/// TagParser's typed values: suffixes, bare ints and doubles, typed arrays, quoted strings.
#[test]
fn snbt_typed_values_svsave() {
    let t = snbt("{a: 1b, b: 2s, c: 3, d: 4L, e: 1.5f, f: 2.5, g: 3d, h: [I; 1, 2], i: [L; 7], j: 'x y', k: \"q\\\"\", l: [1, 2], m: true, n: word}").expect("snbt");
    let want = comp(vec![("a", N::Byte(1)), ("b", N::Short(2)), ("c", N::Int(3)), ("d", N::Long(4)), ("e", N::Float(1.5)), ("f", N::Double(2.5)), ("g", N::Double(3.0)), ("h", N::Ints(vec![1, 2])),
        ("i", N::Longs(vec![7])), ("j", N::Str("x y".into())), ("k", N::Str("q\"".into())), ("l", N::List(vec![N::Int(1), N::Int(2)])), ("m", N::Byte(1)), ("n", N::Str("word".into()))]);
    assert_eq!(nbt::diff(&t, &want, 0.0, ""), None);
}

/// ItemStack.save then the reader: the count, enchantments, damage, unbreakable, a custom name, a shulker box's contents.
#[test]
fn item_stacks_round_trip_svsave() {
    let d = d();
    let mut sword = Item::new("diamond_sword", 1);
    sword.c.ench = vec![("sharpness".into(), 3)]; sword.c.damage = 12; sword.c.unbreakable = true; sword.c.name = Some("Edge".into());
    let mut boxi = Item::new("shulker_box", 1);
    boxi.c.container = vec![(0, Item::new("stone", 64)), (5, sword.clone())];
    for it in [Item::new("dirt", 33), sword, boxi] {
        let back = Item::from_nbt(&super::saved::to_item_nbt(&item_tag(&it)), &d).expect("item");
        assert_eq!(back, it);
    }
}

/// Every modelled family saved and loaded again writes the same tag (the save is the inverse of saved.rs's load).
#[test]
fn mobs_round_trip_through_entity_storage_svsave() {
    let mut s = world();
    let kinds = ["sheep", "zombie", "creeper", "chicken", "iron_golem", "villager", "wolf", "cat", "horse", "llama", "slime", "enderman", "bat", "piglin", "hoglin", "ghast",
        "pufferfish", "dolphin", "fox", "rabbit", "bee", "goat", "panda", "armadillo", "turtle", "axolotl", "frog", "shulker", "pillager", "vindicator", "ravager", "allay", "cow", "pig", "skeleton", "spider"];
    let mut bad = vec![];
    for (i, k) in kinds.iter().enumerate() {
        let Some(kind) = Kind::of(k) else { bad.push(format!("{}: no kind", k)); continue };
        let id = super::mob::spawn::summon(&mut s, kind, [0.5 + (i % 6) as f64, 64.0, 0.5 + (i / 6) as f64]);
        let Some(m) = s.ents.get(id).cloned() else { bad.push(format!("{}: not summoned", k)); continue };
        let t = s.mob_tag(&m);
        let back = nbt::parse(&nbt::write(&t)).expect("bytes");
        let mut s2 = world();
        let Some(id2) = s2.load_entity(&back) else { bad.push(format!("{}: not loaded", k)); continue };
        let Some(m2) = s2.ents.get(id2).cloned() else { continue };
        let t2 = s2.mob_tag(&m2);
        // the reader takes no attributes but a horse's (saved.rs): the weak panda's max health comes back from its genes only in vanilla
        let (mut t, mut t2) = (t, t2);
        if *k == "panda" { t.remove("attributes"); t2.remove("attributes"); }
        if let Some(dif) = nbt::diff(&t, &t2, 0.0, k) { bad.push(dif); }
    }
    assert!(bad.is_empty(), "{:#?}", bad);
}

/// A world saved by the server and opened again: the blocks, a chest's items, the waiting ticks, the mobs, the seed and random sequences,
/// the weather, the time, the rules, the raids; the player's data comes back on join.
#[test]
fn saved_world_opens_with_the_same_state_svsave() {
    let dir = tmp("world");
    let mut s = world();
    saving(&mut s, &dir);
    s.set_world_seed(424242);
    let _ = s.saved.seqs.get("minecraft:blocks/stone").next_long();
    s.command("setblock 2 64 2 minecraft:chest");
    s.command("setblock 4 64 4 minecraft:oak_stairs[facing=east]");
    s.command("setblock 6 66 6 minecraft:sand");
    if let Some(v) = s.be([2, 64, 2]) { v[3] = Some(Item::new("diamond", 7)); }
    s.command("gamerule doFireTick false");
    s.command("weather rain 5000");
    s.command("summon minecraft:sheep 3.5 64 3.5");
    s.day = 12345;
    let pi = 0;
    s.players[pi].inv[36] = Some(Item::new("iron_pickaxe", 1)); s.players[pi].inv[5] = Some(Item::new("iron_helmet", 1)); s.players[pi].hp = 13.0; s.players[pi].food = 9; s.players[pi].gm = 1;
    let out = s.command("save-all flush");
    assert_eq!(out, "Saving the game (this may take a moment!)\nSaved the game");
    assert!(dir.join("level.dat").exists() && dir.join("region/r.0.0.mca").exists() && dir.join("entities/r.0.0.mca").exists() && dir.join("data/random_sequences.dat").exists());
    let uuid = super::save::uuid_str(super::players::offline_uuid("A"));
    assert!(dir.join(format!("playerdata/{}.dat", uuid)).exists());
    // opened again
    let mut s2 = super::open(d(), &dir.join("region").display().to_string(), "", 0, 0, 1).expect("open");
    s2.save.dir = Some(dir.display().to_string());
    s2.load_level_extra(&dir.display().to_string());
    s2.load_saved_chunks();
    for z in -16..32 { for y in -64..100 { for x in -16..32 { assert_eq!(s2.s.blk(x, y, z), s.s.blk(x, y, z), "cell {} {} {}", x, y, z); } } }
    assert_eq!(s2.bes.get(&[2, 64, 2]).and_then(|v| v[3].clone()), Some(Item::new("diamond", 7)));
    assert_eq!(s2.seed, "424242");
    assert_eq!(s2.saved.seqs.get("minecraft:blocks/stone"), s.saved.seqs.get("minecraft:blocks/stone"));
    assert_eq!((s2.s.rt.wx.raining, s2.s.rt.wx.rain_time), (s.s.rt.wx.raining, s.s.rt.wx.rain_time));
    assert_eq!((s2.s.tick, s2.day), (s.s.tick, s.day));
    assert_eq!(s2.rules.get("doFireTick").map(|x| x.as_str()), Some("false"));
    let sheep: Vec<_> = s2.ents.live().filter(|m| m.kind == Kind::Sheep).map(|m| (m.pos, m.uuid)).collect();
    let want: Vec<_> = s.ents.live().filter(|m| m.kind == Kind::Sheep).map(|m| (m.pos, m.uuid)).collect();
    assert_eq!(sheep, want);
    assert_eq!(s2.s.rs.ticks.of_chunk(0, 0).len(), s.s.rs.ticks.of_chunk(0, 0).len());
    // the player
    q(&mut s2, r#"{"op":"join","p":"A"}"#);
    let p = &s2.players[s2.pidx("A").expect("A")];
    assert_eq!((p.hp, p.food, p.gm), (13.0, 9, 1));
    assert_eq!(p.inv[36], Some(Item::new("iron_pickaxe", 1))); assert_eq!(p.inv[5], Some(Item::new("iron_helmet", 1)));
    assert_eq!(p.pos, s.players[pi].pos);
    // saved twice: the same files' trees (timestamps fixed)
    s2.save.stamp = Some(1_700_000_000);
    let a = crate::anvil_save::read_raw(&dir.join("region/r.0.0.mca").display().to_string()).expect("raw");
    assert_eq!(s2.command("save-all"), "Saving the game (this may take a moment!)\nSaved the game");
    let b = crate::anvil_save::read_raw(&dir.join("region/r.0.0.mca").display().to_string()).expect("raw");
    for i in 0..1024 { if let (Some(x), Some(y)) = (&a[i], &b[i]) { let (x, y) = (crate::anvil_save::decompress(&x.0).expect("x"), crate::anvil_save::decompress(&y.0).expect("y")); let mut y = y; y.put("LastUpdate", x.get("LastUpdate").cloned().unwrap_or(N::Long(0))); assert_eq!(nbt::diff(&x, &y, 0.0, ""), None); } }
    let _ = std::fs::remove_dir_all(&dir);
}

/// save-off / save-on answer as vanilla; without a save directory nothing changes (the answers stay empty, no file is written).
#[test]
fn save_commands_only_with_a_directory_svsave() {
    let mut s = world();
    assert_eq!(s.command("save-all"), "");
    assert_eq!(s.command("save-off"), "");
    let dir = tmp("cmds");
    saving(&mut s, &dir);
    assert_eq!(s.command("save-off"), "Automatic saving is now disabled");
    assert_eq!(s.command("save-off"), "Saving is already turned off");
    assert_eq!(s.command("save-on"), "Automatic saving is now enabled");
    assert_eq!(s.command("save-on"), "Saving is already turned on");
    s.save.auto = true; s.save.until = 2;
    q(&mut s, r#"{"op":"tick","n":2}"#);
    assert!(dir.join("level.dat").exists());
    assert_eq!(s.save.until, super::save::AUTOSAVE_TICKS);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A chunk's tree without its sections' palettes, and the cells and biomes they hold (decoded by anvil.rs): the palette order is the
/// writer's (vanilla rebuilds it in first-occurrence order; the CI world's Fabric server with Lithium keeps the generation order), the
/// states are not.
fn split(t: &N) -> (N, Vec<u16>, Vec<[u16; 64]>, Vec<String>) {
    let d = d();
    let mut unk = std::collections::HashMap::new();
    let cells = crate::anvil::chunk_sections(t, &d, &mut unk).map(|c| (0..crate::tile::SECS).flat_map(|s| (0..4096).map(move |i| (s, i))).map(|(s, i)| c.secs[s].get(i)).collect()).unwrap_or_default();
    let mut names = vec![];
    let bio = crate::anvil::chunk_biomes(t, &mut names).unwrap_or_default();
    let bio_named: Vec<String> = bio.iter().flat_map(|b| b.iter().map(|&i| names[i as usize].clone())).collect();
    let mut t = t.clone();
    if let Some(N::List(l)) = t.get_mut("sections") { for x in l.iter_mut() { for k in ["block_states", "biomes"] { if let Some(v) = x.get_mut(k) { v.remove("palette"); v.remove("data"); } } } }
    (t, cells, bio, bio_named)
}

/// A chunk of a world the real server saved (the CI world, AIPBOT_SIM_WORLD), read and written back: the same tree but LastUpdate
/// (the game time of the save) and the palettes' order (`split`); the same cells and biomes, also when written from scratch.
#[test]
fn real_chunk_written_back_matches_svsave() {
    let world = std::env::var("AIPBOT_SIM_WORLD").unwrap_or_else(|_| "/mnt/data/forgeaip-play/sim/worlds/1082013240725284109".into());
    let reg = format!("{}/region", world);
    let Ok(mut r) = crate::anvil::Region::open(&format!("{}/r.0.0.mca", reg)) else { eprintln!("no real world at {}: skipped", world); return };
    let mut done = 0;
    for (lx, lz) in [(0usize, 0usize), (1, 0), (3, 2)] {
        let Ok(Some(src)) = r.chunk_nbt(lx, lz) else { continue };
        if src.get("Status").map_or("", |x| x.str()) != "minecraft:full" { continue; }
        let (cx, cz) = (lx as i32, lz as i32);
        let mut s = super::open(d(), &reg, "", cx, cz, 1).expect("open");
        s.load_saved_chunks();
        let mut t = s.chunk_tag(cx, cz, 0, Some(src.clone()));
        t.put("LastUpdate", src.get("LastUpdate").cloned().unwrap_or(N::Long(0)));
        let (a, b) = (split(&src), split(&t));
        assert_eq!(nbt::diff(&a.0, &b.0, 0.0, "chunk"), None);
        assert!(a.1 == b.1 && !a.1.is_empty(), "cells");
        assert_eq!(a.3, b.3, "biomes");
        // from scratch: the same cells and biomes
        let f = split(&s.chunk_tag(cx, cz, 0, None));
        assert!(a.1 == f.1, "cells from scratch");
        assert_eq!(a.3, f.3, "biomes from scratch");
        done += 1;
    }
    assert!(done > 0);
}

/// The nether and the end save into DIM-1 and DIM1 (their own data, raids_end.dat in the End; sections over y 0..256) and come back as
/// their own levels when the world is opened again.
#[test]
fn other_levels_save_into_their_dim_folders_svsave() {
    let dir = tmp("dims");
    let mut s = world();
    saving(&mut s, &dir);
    s.command("execute in minecraft:the_nether run setblock 0 64 0 minecraft:netherrack");
    s.command("execute in minecraft:the_end run setblock 1 64 1 minecraft:end_stone");
    assert_eq!(s.command("save-all"), "Saving the game (this may take a moment!)\nSaved the game");
    for f in ["DIM-1/region/r.0.0.mca", "DIM-1/data/raids.dat", "DIM1/region/r.0.0.mca", "DIM1/data/raids_end.dat", "data/raids.dat", "data/scoreboard.dat", "data/chunks.dat"] { assert!(dir.join(f).exists(), "{}", f); }
    let raw = crate::anvil_save::read_raw(&dir.join("DIM-1/region/r.0.0.mca").display().to_string()).expect("raw");
    let t = crate::anvil_save::decompress(&raw[0].as_ref().expect("chunk 0").0).expect("tree");
    assert_eq!(t.get("yPos").map(|v| v.int()), Some(0));
    let ys: Vec<i64> = t.get("sections").map(|l| l.list().iter().filter(|x| x.get("block_states").is_some()).filter_map(|x| x.get("Y").map(|y| y.int())).collect()).unwrap_or_default();
    assert_eq!(ys, (0..16).collect::<Vec<i64>>());
    let s2 = super::open(d(), &dir.join("region").display().to_string(), "", 0, 0, 1).expect("open");
    let n = s2.level(super::dims::NETHER).expect("nether");
    assert_eq!(n.name_at([0, 64, 0]), "netherrack");
    let e = s2.level(super::dims::END).expect("end");
    assert_eq!(e.name_at([1, 64, 1]), "end_stone");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saving a world opened from another folder: the stored entities of types the server does not model stay (once), the modelled ones are
/// the server's; region files the save does not touch are copied; the POI of a job site block is saved with its type and tickets.
#[test]
fn stored_entities_and_untouched_files_stay_svsave() {
    let (a, b) = (tmp("src"), tmp("dst"));
    let mut s = world();
    saving(&mut s, &a);
    s.command("summon minecraft:cow 2.5 64 2.5");
    s.command("setblock 5 64 5 minecraft:composter");
    s.command("save-all");
    // an armor stand (not modelled) in chunk (0, 0); a region file far away
    let ep = a.join("entities/r.0.0.mca").display().to_string();
    let mut raw = crate::anvil_save::read_raw(&ep).expect("entities");
    let mut ch = crate::anvil_save::decompress(&raw[0].as_ref().expect("chunk").0).expect("tree");
    let stand = comp(vec![("id", N::Str("minecraft:armor_stand".into())), ("Pos", super::save_ents::dl(&[1.0, 64.0, 1.0]))]);
    if let Some(N::List(l)) = ch.get_mut("Entities") { l.push(stand); }
    raw[0] = Some((crate::anvil_save::compress(&ch), 5));
    crate::anvil_save::write_region(&ep, &raw).expect("write");
    let far = a.join("region/r.9.9.mca");
    std::fs::copy(a.join("region/r.0.0.mca"), &far).expect("copy");
    let mut s2 = super::open(d(), &a.join("region").display().to_string(), "", 0, 0, 1).expect("open");
    saving(&mut s2, &b);
    s2.command("save-all");
    assert!(b.join("region/r.9.9.mca").exists());
    let raw = crate::anvil_save::read_raw(&b.join("entities/r.0.0.mca").display().to_string()).expect("entities");
    let ch = crate::anvil_save::decompress(&raw[0].as_ref().expect("chunk").0).expect("tree");
    let ids: Vec<String> = ch.get("Entities").map(|l| l.list().iter().map(|e| e.get("id").map_or("", |x| x.str()).to_string()).collect()).unwrap_or_default();
    assert_eq!(ids.iter().filter(|x| *x == "minecraft:armor_stand").count(), 1, "{:?}", ids);
    assert_eq!(ids.iter().filter(|x| *x == "minecraft:cow").count(), 1, "{:?}", ids);
    let raw = crate::anvil_save::read_raw(&b.join("poi/r.0.0.mca").display().to_string()).expect("poi");
    let p = crate::anvil_save::decompress(&raw[0].as_ref().expect("poi chunk").0).expect("tree");
    let rec = p.get("Sections").and_then(|x| x.get("4")).and_then(|x| x.get("Records")).map(|l| l.list().to_vec()).unwrap_or_default();
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0].get("type").map(|x| x.str()), Some("minecraft:farmer"));
    assert_eq!(rec[0].get("free_tickets").map(|x| x.int()), Some(1));
    let _ = std::fs::remove_dir_all(&a); let _ = std::fs::remove_dir_all(&b);
}

/// The heightmaps of a saved chunk: 37 longs of 9 bits; the column with a block at y 63 reads 128 (64 - -64) for WORLD_SURFACE, a leaf
/// above it counts for MOTION_BLOCKING but not for MOTION_BLOCKING_NO_LEAVES.
#[test]
fn heightmaps_svsave() {
    let mut s = world();
    s.command("setblock 0 70 0 minecraft:oak_leaves");
    let t = s.chunk_tag(0, 0, 0, None);
    let h = t.get("Heightmaps").expect("heightmaps");
    let col = |k: &str, i: usize| match h.get(k) { Some(N::Longs(l)) => { assert_eq!(l.len(), 37); ((l[i / 7] as u64 >> ((i % 7) * 9)) & 511) as i64 } _ => -1 };
    assert_eq!(col("WORLD_SURFACE", 1), 128);
    assert_eq!(col("MOTION_BLOCKING", 0), 135);
    assert_eq!(col("MOTION_BLOCKING_NO_LEAVES", 0), 128);
    assert_eq!(col("OCEAN_FLOOR", 0), 135);
}
