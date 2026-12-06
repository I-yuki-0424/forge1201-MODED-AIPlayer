//! Unit P03 tests (FILTER p03save): a save folder other than the world folder is the world's copy-on-write overlay. A later save keeps
//! what an earlier save (the unload's, W10) wrote there, untouched or touched region alike; a chunk read back takes the save folder's copy
//! (its entities too, removed ones staying removed); saving into the world folder itself is as before.
use crate::nbt::{comp, N};
use crate::serve::mob::Kind;
use crate::serve::tests::{cmd, d, put, q};
use crate::serve::Server;

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("p03save-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::create_dir_all(&p);
    p
}
fn write_level(dir: &std::path::Path) {
    let l: Vec<N> = [("minecraft:bedrock", 1), ("minecraft:dirt", 2), ("minecraft:grass_block", 1)].iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    let g = comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into()))]))]);
    let w = vec![("seed", N::Long(11)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)),
        ("dimensions", comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]))];
    let root = comp(vec![("Data", comp(vec![("WorldGenSettings", comp(w)), ("LevelName", N::Str("p03".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).expect("level.dat");
}
/// A server on world folder `dir` (flat, window of radius 2 around 0, 0), chunks beyond it leaving 20 ticks after nobody is near.
fn open(dir: &std::path::Path) -> Server {
    let mut s = crate::serve::open(d(), &dir.join("region").display().to_string(), "", 0, 0, 2).expect("open");
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(2); g.per_tick = Some(usize::MAX); }
    s.w10.radius = Some(2);
    s.w10.keep = Some(20);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    s
}
fn saving(s: &mut Server, dir: &std::path::Path) { s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000); }
fn tick(s: &mut Server, n: i64) { q(s, &format!(r#"{{"op":"tick","n":{}}}"#, n)); }
fn name_at(s: &Server, x: i32, y: i32, z: i32) -> Option<String> { s.s.blk(x, y, z).map(|b| s.d.block(b).name.clone()) }
/// The player to chunk (cx, 0) beyond the window for a tick.
fn go(s: &mut Server, cx: i32) { put(s, 0, cx as f64 * 16.0 + 8.5, -60.0, 8.5); tick(s, 1); assert!(s.s.tile.has(cx, 0), "chunk {cx} loaded"); }
/// The player home and the chunks beyond the window unloaded (the level saved first, W10).
fn home(s: &mut Server, cx: i32) { put(s, 0, 8.5, -60.0, 8.5); tick(s, 60); assert!(!s.s.tile.has(cx, 0), "chunk {cx} unloaded"); }
/// The world: chunk (cx, 0) generated and saved into the world folder `a` itself; then the server saves into `b`.
fn scene(a: &std::path::Path, b: &std::path::Path, cx: i32) -> Server {
    write_level(a);
    let mut s = open(a);
    go(&mut s, cx);
    saving(&mut s, a);
    s.save_all(true).expect("save into the world folder");
    let reg = cx.div_euclid(32);
    assert!(a.join(format!("region/r.{reg}.0.mca")).exists(), "the world holds the chunk's region");
    saving(&mut s, b);
    s
}
/// Chunk (cx, 0) with a gold block at its (3, -60, 3), unloaded into the save folder, a later save, the chunk read back: the gold.
fn edit_survives_later_save(tag: &str, cx: i32) {
    let (a, b) = (tmp(&format!("{tag}-a")), tmp(&format!("{tag}-b")));
    let mut s = scene(&a, &b, cx);
    let x = cx * 16 + 3;
    assert_eq!(cmd(&mut s, &format!("setblock {x} -60 3 minecraft:gold_block")), format!("Changed the block at {x}, -60, 3"));
    home(&mut s, cx);
    s.save_all(true).expect("a later save");
    go(&mut s, cx);
    println!("ORACLE p03save {tag}: chunk {cx} read back from the save folder: {:?} at {x} -60 3", name_at(&s, x, -60, 3));
    assert_eq!(name_at(&s, x, -60, 3).as_deref(), Some("gold_block"));
    let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
}

/// A chunk in a region the later save does not touch (chunk 40: region 1, 0): the save folder's file is not replaced by the world's.
#[test]
fn p03save_untouched_region_keeps_earlier_save() { edit_survives_later_save("untouched", 40); }

/// A chunk in a region the later save touches (chunk 30: region 0, 0, with the window): the region starts from the save folder's file,
/// so the chunk that is no longer loaded keeps the copy saved at its unload, not the world folder's.
#[test]
fn p03save_touched_region_starts_from_save_folder() { edit_survives_later_save("touched", 30); }

/// Region files only the save does not touch: copied from the world folder while the save folder lacks them, never over its own copy.
#[test]
fn p03save_source_file_copied_only_when_missing() {
    let (a, b) = (tmp("copy-a"), tmp("copy-b"));
    write_level(&a);
    let mut s = open(&a);
    for dir in [&a, &b] { let _ = std::fs::create_dir_all(dir.join("region")); }
    std::fs::write(a.join("region/r.5.5.mca"), b"world").expect("write");
    std::fs::write(b.join("region/r.5.5.mca"), b"saved").expect("write");
    std::fs::write(a.join("region/r.6.6.mca"), b"world").expect("write");
    saving(&mut s, &b);
    s.save_all(true).expect("save");
    s.save_all(true).expect("save again");
    assert_eq!(std::fs::read(b.join("region/r.5.5.mca")).ok().as_deref(), Some(&b"saved"[..]));
    assert_eq!(std::fs::read(b.join("region/r.6.6.mca")).ok().as_deref(), Some(&b"world"[..]));
    let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
}

/// The entities of a chunk the save folder stored as empty (its cow removed after the world folder's save) stay gone when the chunk
/// is read back: the save folder's entity file decides, the world folder's older copy is not read.
#[test]
fn p03save_removed_entities_stay_removed() {
    let (a, b) = (tmp("ents-a"), tmp("ents-b"));
    write_level(&a);
    let mut s = open(&a);
    go(&mut s, 40);
    cmd(&mut s, "summon minecraft:cow 643.5 -60 3.5");
    assert_eq!(s.ents.live().filter(|m| m.kind == Kind::Cow).count(), 1);
    saving(&mut s, &a);
    s.save_all(true).expect("save into the world folder");
    let has40 = |p: &std::path::Path| crate::anvil::Region::open(&p.join("entities/r.1.0.mca").display().to_string()).map_or(false, |r| r.has(8, 0));
    assert!(has40(&a), "the world folder stores the cow");
    saving(&mut s, &b);
    cmd(&mut s, "kill @e[type=minecraft:cow]");
    tick(&mut s, 30);
    cmd(&mut s, "kill @e[type=minecraft:item]");                             // its drops too: the chunk holds no entity at all
    tick(&mut s, 1);
    assert_eq!(s.ents.live().filter(|m| m.kind == Kind::Cow).count(), 0);
    home(&mut s, 40);
    let ids = crate::anvil_save::read_raw(&b.join("entities/r.1.0.mca").display().to_string()).and_then(|r| r[8].as_ref().and_then(|c| crate::anvil_save::decompress(&c.0))).map(|t| format!("{:?}", t));
    assert!(b.join("entities/r.1.0.mca").exists() && !has40(&b), "the save folder stores chunk 40 without entities: {ids:?}");
    go(&mut s, 40);
    let cows = s.ents.live().filter(|m| m.kind == Kind::Cow).count();
    println!("ORACLE p03save entities: {cows} cows after chunk 40 came back");
    assert_eq!(cows, 0);
    let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
}

/// Saving into the world folder itself: the unload's save and a later save keep the edit; a region file the save does not touch stays.
#[test]
fn p03save_same_folder_as_before() {
    let a = tmp("same");
    let mut s = scene(&a, &a, 40);
    std::fs::write(a.join("region/r.5.5.mca"), b"world").expect("write");
    assert_eq!(cmd(&mut s, "setblock 643 -60 3 minecraft:gold_block"), "Changed the block at 643, -60, 3");
    home(&mut s, 40);
    s.save_all(true).expect("a later save");
    go(&mut s, 40);
    assert_eq!(name_at(&s, 643, -60, 3).as_deref(), Some("gold_block"));
    assert_eq!(std::fs::read(a.join("region/r.5.5.mca")).ok().as_deref(), Some(&b"world"[..]));
    let _ = std::fs::remove_dir_all(&a);
}
