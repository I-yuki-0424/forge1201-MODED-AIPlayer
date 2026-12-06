//! Unit W9 tests: LootTable.fill (slots, splitting, the chest functions), the server's unpacking on first access, and the oracle comparison
//! (`wg9_oracle_loot`: every container of SIM_WG_ORACLE/w9/*/*/containers.json filled from its table and seed, every slot's ItemStack.save
//! tag compared key by key).
use super::super::items::{Item, Slot};
use super::super::loot::Ctx;
use super::super::save_ents::{item_tag, snbt};
use super::super::Server;
use super::fill;
use crate::jrand::JRandom;
use crate::json;
use crate::nbt::{comp, N};

fn d() -> crate::data::Data { crate::data::Data::parse(super::super::DATA_1211).unwrap_or_else(|e| panic!("data {e}")) }

/// Fill a fresh container of `n` slots from `table` with `seed` (as unpackLootTable with a seed).
fn filled(dd: &crate::data::Data, table: &str, seed: i64, n: usize) -> Vec<Slot> {
    let mut x = Ctx::new(dd); x.origin = [0.5, 64.5, 0.5];
    let mut v = vec![None; n];
    fill(table, &x, &mut v, &mut JRandom::new(seed));
    v
}

/// shuffleAndSplitItems keeps every item (the stacks are split, never lost) and spreads them over distinct slots; a seed gives the same
/// container every time.
#[test]
fn wg9_fill_keeps_items_and_is_seeded() {
    let dd = d();
    for seed in 1..40i64 {
        let x = { let mut x = Ctx::new(&dd); x.origin = [0.5, 64.5, 0.5]; x };
        let rolled = super::super::loot::roll_with("chests/desert_pyramid", &x, &mut JRandom::new(seed));
        let v = filled(&dd, "chests/desert_pyramid", seed, 27);
        let sum = |f: &dyn Fn(&Item) -> bool| v.iter().flatten().filter(|i| f(i)).map(|i| i.n).sum::<u32>();
        assert!(v.iter().flatten().count() >= rolled.len().min(27), "split stacks take more slots");
        for id in ["bone", "gunpowder", "rotten_flesh", "string", "gold_ingot", "iron_ingot", "emerald", "sand"] {
            let want: u32 = rolled.iter().filter(|i| i.id == id).map(|i| i.n).sum();
            assert_eq!(sum(&|i: &Item| i.id == id), want, "{id} seed {seed}");
        }
        assert_eq!(v, filled(&dd, "chests/desert_pyramid", seed, 27));
    }
}

/// Util.shuffle is Fisher-Yates from the end with nextInt(j); Mth.nextInt(a, b) draws nextInt(b - a + 1) + a and nothing when a >= b.
#[test]
fn wg9_shuffle_order() {
    let mut v: Vec<i32> = (0..6).collect();
    let mut r = JRandom::new(3);
    super::shuffle(&mut v, &mut r);
    let mut q = JRandom::new(3);
    let mut w: Vec<i32> = (0..6).collect();
    for j in (2..=6usize).rev() { let k = q.next_int_b(j as i32) as usize; w.swap(j - 1, k); }
    assert_eq!(v, w);
    let mut a = JRandom::new(9); let b = JRandom::new(9);
    assert_eq!(super::next_int(&mut a, 4, 4), 4);
    assert_eq!(a.state(), b.state(), "no draw");
}

/// The chest-only functions: a stew's effect (duration x 20, 160 left out as the codec's default), a goat horn's instrument from the tag,
/// the ominous bottle's amplifier (0 = no patch), item_name, set_enchantments on a book.
#[test]
fn wg9_chest_functions() {
    let dd = d();
    let x = Ctx::new(&dd);
    let f = |s: &str| json::parse(s).unwrap_or(json::J::Null);
    let mut it = Item::new("suspicious_stew", 1);
    super::func_more(&f(r#"{"function":"minecraft:set_stew_effect","effects":[{"type":"minecraft:night_vision","duration":8}]}"#), &mut it, &x, &mut JRandom::new(1));
    assert_eq!(it.c.extra, vec![("suspicious_stew_effects".to_string(), "[{id:\"minecraft:night_vision\"}]".to_string())]);
    let mut it = Item::new("goat_horn", 1);
    let mut r = JRandom::new(5); let k = JRandom::new(5).next_int_b(4) as usize;
    super::func_more(&f(r##"{"function":"minecraft:set_instrument","options":"#minecraft:regular_goat_horns"}"##), &mut it, &x, &mut r);
    let names = ["ponder", "sing", "seek", "feel"];
    assert_eq!(it.c.extra[0].1, format!("\"minecraft:{}_goat_horn\"", names[k]));
    let mut it = Item::new("ominous_bottle", 1);
    super::func_more(&f(r#"{"function":"minecraft:set_ominous_bottle_amplifier","amplifier":0}"#), &mut it, &x, &mut JRandom::new(1));
    assert!(it.c.extra.is_empty());
    super::func_more(&f(r#"{"function":"minecraft:set_ominous_bottle_amplifier","amplifier":3}"#), &mut it, &x, &mut JRandom::new(1));
    assert_eq!(it.c.extra[0], ("ominous_bottle_amplifier".to_string(), "3".to_string()));
    let mut it = Item::new("map", 1);
    super::func_more(&f(r#"{"function":"minecraft:set_name","name":{"translate":"filled_map.buried_treasure"},"target":"item_name"}"#), &mut it, &x, &mut JRandom::new(1));
    let t = item_tag(&it);
    assert_eq!(t.get("components").and_then(|c| c.get("minecraft:item_name")).map(|v| v.str().to_string()).as_deref(), Some(r#"{"translate":"filled_map.buried_treasure"}"#));
    let mut it = Item::new("book", 1);
    super::func_more(&f(r#"{"function":"minecraft:set_enchantments","enchantments":{"minecraft:wind_burst":1.0},"add":false}"#), &mut it, &x, &mut JRandom::new(1));
    assert_eq!((it.id.as_str(), it.c.stored.clone()), ("enchanted_book", vec![("wind_burst".to_string(), 1)]));
}

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("wg9-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::create_dir_all(&p);
    p
}
/// A server on a fresh flat world (bedrock, a layer of chests), the spawn chunk generated.
fn flat_chests(tag: &str) -> (Server, std::path::PathBuf) {
    let dir = tmp(tag);
    let l: Vec<N> = [("minecraft:bedrock", 1), ("minecraft:chest", 1)].iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    let g = comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into()))]))]);
    let dims = comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]);
    let w = comp(vec![("seed", N::Long(8)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)), ("dimensions", dims)]);
    let root = comp(vec![("Data", comp(vec![("WorldGenSettings", w), ("LevelName", N::Str("wg9".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).unwrap_or_else(|e| panic!("level.dat {e}"));
    let mut s = super::super::open(super::super::tests::d(), &dir.join("region").display().to_string(), "", 0, 0, 2).unwrap_or_else(|e| panic!("open {e}"));
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(0); }
    s.gen_around(0, 0, 0);
    (s, dir)
}
fn loot_tag(p: [i32; 3], table: &str, seed: i64) -> N {
    comp(vec![("id", N::Str("minecraft:chest".into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2])), ("LootTable", N::Str(table.into())), ("LootTableSeed", N::Long(seed))])
}

/// A generated chest unpacks on its first access (Server::be: opening, a dispenser's or crafter's read) with LootTable.fill on its seed;
/// the table is taken off the generator's tag, so the saved chunk holds the Items; a second access draws nothing new. A comparator's
/// reading sees the loot before anything unpacked it; a broken chest drops it.
#[test]
fn wg9_server_unpacks_on_first_access() {
    let (mut s, dir) = flat_chests("open");
    let p = [3, -63, 4];
    assert_eq!(s.name_at(p), "chest");
    if let Some(g) = s.wgen.as_mut() { g.bes.entry((0, 0)).or_default().push(loot_tag(p, "minecraft:chests/simple_dungeon", 77)); }
    let dd = d();
    let want = filled(&dd, "chests/simple_dungeon", 77, 27);
    assert!(want.iter().any(|x| x.is_some()));
    assert!(s.signal_of(p) > 0, "the comparator reads the packed loot");
    assert!(s.loot_pending(p).is_some(), "a reading leaves it packed");
    let got = s.be(p).cloned().unwrap_or_default();
    assert_eq!(got, want);
    assert!(s.loot_pending(p).is_none());
    assert_eq!(s.be(p).cloned().unwrap_or_default(), want, "unpacked once");
    let tag = s.chunk_tag(0, 0, 0, None);
    let be = tag.get("block_entities").map(|l| l.list().to_vec()).unwrap_or_default();
    let at: Vec<&N> = be.iter().filter(|e| e.get("x").map(|v| v.int()) == Some(3) && e.get("y").map(|v| v.int()) == Some(-63) && e.get("z").map(|v| v.int()) == Some(4)).collect();
    assert_eq!(at.len(), 1);
    assert!(at[0].get("LootTable").is_none());
    assert_eq!(at[0].get("Items").map(|l| l.list().len()), Some(want.iter().flatten().count()));
    // a second chest broken before anyone opened it: Containers.dropContents reads the loot
    let q = [6, -63, 6];
    if let Some(g) = s.wgen.as_mut() { g.bes.entry((0, 0)).or_default().push(loot_tag(q, "minecraft:chests/simple_dungeon", 5)); }
    let dropped = s.drop_be(q);
    assert_eq!(dropped, filled(&dd, "chests/simple_dungeon", 5, 27));
    let _ = std::fs::remove_dir_all(&dir);
}

/// ExplorationMapFunction: an empty map is marked and the mark is never saved; with no generator the map stays empty; a found buried
/// treasure makes filled_map with map_id 0 then 1 and the red_x decoration at the chunk's corner + (9, 0, 9) (seed 42 around 0 0).
#[test]
fn wg9_exploration_map() {
    let dd = d();
    let f = json::parse(r#"{"function":"minecraft:exploration_map","decoration":"minecraft:red_x","skip_existing_chunks":false,"zoom":1}"#).unwrap_or(json::J::Null);
    let x = Ctx::new(&dd);
    let mut it = Item::new("map", 1);
    super::func_more(&f, &mut it, &x, &mut JRandom::new(1));
    assert!(item_tag(&it).get("components").is_none(), "the mark is not a component");
    let mut v = vec![Some(it.clone())];
    super::super::loot_map::resolve(None, &mut v, [0.5, 64.5, 0.5], &mut Default::default(), "");
    assert_eq!(v[0].as_ref().map(|i| (i.id.as_str(), i.c.extra.len())), Some(("map", 0)));
    let g = crate::wg::WorldGen::new(42, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let st = crate::wg::structure::Structures::new(&g, 42);
    let mut maps = super::super::loot_map::Maps::default();
    let mut v = vec![Some(it.clone()), Some(it)];
    super::super::loot_map::resolve(Some(&st), &mut v, [0.5, 64.5, 0.5], &mut maps, "");
    let found = super::super::loot_map::nearest(&st, &["minecraft:buried_treasure".to_string()], [0, 64, 0], 50, false, &mut Default::default());
    let Some(p) = found else { panic!("no buried treasure within 50 chunks of 0 0 for seed 42") };
    assert_eq!((p[0] & 15, p[1], p[2] & 15), (9, 0, 9));
    let t = v[0].as_ref().map(item_tag).unwrap_or(N::Comp(vec![]));
    assert_eq!(t.get("id").map(|v| v.str().to_string()).as_deref(), Some("minecraft:filled_map"));
    let c = t.get("components").cloned().unwrap_or(N::Comp(vec![]));
    assert_eq!(c.get("minecraft:map_id").map(|v| v.int()), Some(0));
    assert_eq!(v[1].as_ref().map(item_tag).and_then(|t| t.get("components").and_then(|c| c.get("minecraft:map_id")).map(|v| v.int())), Some(1));
    let deco = c.get("minecraft:map_decorations").and_then(|m| m.get("+")).cloned().unwrap_or(N::Comp(vec![]));
    assert_eq!(deco.get("type").map(|v| v.str().to_string()).as_deref(), Some("minecraft:red_x"));
    let dbl = |v: &N| if let N::Double(d) = v { *d } else { f64::NAN };
    assert_eq!((deco.get("x").map(dbl), deco.get("z").map(dbl)), (Some(p[0] as f64), Some(p[2] as f64)));
    // skip_existing_chunks: the second search passes the referenced start
    let mut refs = Default::default();
    let a = super::super::loot_map::nearest(&st, &["minecraft:buried_treasure".to_string()], [0, 64, 0], 50, true, &mut refs);
    let b = super::super::loot_map::nearest(&st, &["minecraft:buried_treasure".to_string()], [0, 64, 0], 50, true, &mut refs);
    assert_eq!(a, found);
    assert!(b != a);
}

/// The oracle's containers (unit W9 sets: SIM_WG_ORACLE/w9/<set>/<seed>[-dim]/containers.json): each one filled from its table and seed,
/// every slot's tag compared with the real server's ItemStack.save.
#[test]
fn wg9_oracle_loot() {
    use std::io::Write;
    let Ok(root) = std::env::var("SIM_WG_ORACLE") else { println!("SKIP wg9 loot: SIM_WG_ORACLE unset"); return };
    let dd = d();
    let mut lines = vec![];
    let mut sets: Vec<std::path::PathBuf> = vec![];
    for a in std::fs::read_dir(std::path::Path::new(&root).join("w9")).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default() {
        for b in std::fs::read_dir(&a).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default() { if b.join("containers.json").exists() { sets.push(b); } }
    }
    sets.sort();
    let (mut all, mut eq_all) = (0, 0);
    for dir in sets {
        let name = format!("{}/{}", dir.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        let Ok(txt) = std::fs::read_to_string(dir.join("containers.json")) else { continue };
        let Ok(j) = json::parse(&txt) else { continue };
        let (mut n, mut eq) = (0, 0);
        // the exploration maps: the set's own generator searched (loot_map.rs), map ids counted over the set from 0
        let sname = dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let (sd, dim) = match sname.split_once('-') { Some((a, "end")) => (a.to_string(), "minecraft:the_end"), Some((a, "nether")) => (a.to_string(), "minecraft:the_nether"), _ => (sname.clone(), "minecraft:overworld") };
        let wg = sd.parse::<i64>().ok().and_then(|sd| crate::wg::WorldGen::new(sd, dim, None).ok().map(|g| (sd, g)));
        let st = wg.as_ref().map(|(sd, g)| crate::wg::structure::Structures::new(g, *sd));
        let mut maps = super::super::loot_map::Maps::default();
        let mut keys: Vec<&String> = j.obj().iter().map(|(k, _)| k).collect();
        keys.sort();
        for k in keys {
            for c in j.get(k).arr() {
                n += 1;
                let table = c.get("table").s().trim_start_matches("minecraft:").to_string();
                let seed: i64 = c.get("seed").s().parse().unwrap_or(0);
                let pos: Vec<i64> = c.get("pos").arr().iter().map(|v| v.i()).collect();
                let size = c.get("size").i() as usize;
                let mut x = Ctx::new(&dd);
                if pos.len() == 3 { x.origin = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5]; }
                let mut v = vec![None; size];
                fill(&table, &x, &mut v, &mut JRandom::new(seed));
                super::super::loot_map::resolve(st.as_ref(), &mut v, x.origin, &mut maps, "");
                let mut want: Vec<Option<N>> = vec![None; size];
                for it in c.get("items").arr() { let k = it.at(0).i() as usize; if k < size { want[k] = snbt(it.at(1).s()); } }
                let mut bad = None;
                for i in 0..size {
                    let got = v[i].as_ref().map(item_tag);
                    let d = match (&got, &want[i]) { (None, None) => None, (Some(a), Some(b)) => crate::nbt::diff(a, b, 0.0, ""), (a, b) => Some(format!("{:?} vs {:?}", a.as_ref().map(|_| "item"), b.as_ref().map(|_| "item"))) };
                    if let Some(d) = d { bad = Some(format!("slot {i}: {d}")); break; }
                }
                match bad { None => eq += 1, Some(b) => println!("wg9 loot {name} {:?} {table} seed {seed}: {b}", pos) }
            }
        }
        all += n; eq_all += eq;
        lines.push(format!("ORACLE loot {name} {eq}/{n} containers equal"));
    }
    if !lines.is_empty() { lines.push(format!("ORACLE loot all {eq_all}/{all} containers equal")); }
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{}\n", lines.join("\n")).as_bytes());
    let _ = out.flush();
}
