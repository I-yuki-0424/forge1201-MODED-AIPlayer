//! The JS unit tests of the ported data modules whose cases the L3 fixtures do not reach by construction (tests/test_litematic_pure.js,
//! test_build_temps_pure.js, test_work_temps_pure.js, test_work_tempblocks_pure.js, test_work_ender_pure.js, test_work_dimensions_pure.js):
//! the same inputs, the same assertions.

#![allow(clippy::too_many_arguments)]

use aipbot::build::ledger::{State, TempLedger};
use aipbot::proto::nbt::Nbt;
use aipbot::work::jobs::{blueprint as B, litematic as L};
use aipbot::work::nbtfile;
use aipbot::work::sites::{classify, From, SiteSpec, Sites};
use aipbot::work::tempblocks::TempBlocks;
use aipbot::work::temps::{holds_nothing_back, AddSpec, Other, Temps};
use aipbot::work::world::dimensions as D;
use std::sync::{Arc, Mutex};

fn s(v: &str) -> Nbt {
    Nbt::String(v.into())
}
fn i(v: i32) -> Nbt {
    Nbt::Int(v)
}
fn c(v: Vec<(&str, Nbt)>) -> Nbt {
    Nbt::Compound(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// test_litematic_pure.js `make`: one region, `cells(x, y, z) -> palette index`, packed as Litematica does (no padding across longs).
fn make(
    pos: [i32; 3],
    size: [i32; 3],
    palette: &[(&str, &[(&str, &str)])],
    cells: &dyn Fn(i32, i32, i32) -> u64,
    negative: bool,
) -> Vec<u8> {
    let [ax, ay, az] = size;
    let vol = (ax * ay * az) as usize;
    let mut bits = 0;
    while (1usize << bits) < palette.len() {
        bits += 1;
    }
    let bits = bits.max(2);
    let mut longs = vec![0u64; (vol * bits).div_ceil(64).max(1)];
    let mut n = 0usize;
    for y in 0..ay {
        for z in 0..az {
            for x in 0..ax {
                let v = cells(x, y, z);
                let bit = n * bits;
                let (w, off) = (bit / 64, bit % 64);
                longs[w] |= v << off;
                if off + bits > 64 {
                    longs[w + 1] |= v >> (64 - off);
                }
                n += 1;
            }
        }
    }
    let sz = if negative { size.map(|v| -v) } else { size };
    let pal = Nbt::List(
        10,
        palette
            .iter()
            .map(|(n, p)| {
                let mut o = vec![("Name", s(&format!("minecraft:{n}")))];
                if !p.is_empty() {
                    o.push(("Properties", c(p.iter().map(|(k, v)| (*k, s(v))).collect())));
                }
                c(o)
            })
            .collect(),
    );
    let root = c(vec![
        ("Version", i(7)),
        ("MinecraftDataVersion", i(5023)),
        (
            "Metadata",
            c(vec![
                ("Name", s("t")),
                ("Author", s("a")),
                ("TotalBlocks", i(0)),
                ("TotalVolume", i(vol as i32)),
                (
                    "EnclosingSize",
                    c(vec![("x", i(ax)), ("y", i(ay)), ("z", i(az))]),
                ),
            ]),
        ),
        (
            "Regions",
            c(vec![(
                "r",
                c(vec![
                    (
                        "Position",
                        c(vec![("x", i(pos[0])), ("y", i(pos[1])), ("z", i(pos[2]))]),
                    ),
                    (
                        "Size",
                        c(vec![("x", i(sz[0])), ("y", i(sz[1])), ("z", i(sz[2]))]),
                    ),
                    ("BlockStatePalette", pal),
                    (
                        "BlockStates",
                        Nbt::LongArray(longs.into_iter().map(|v| v as i64).collect()),
                    ),
                    ("TileEntities", Nbt::List(10, Vec::new())),
                    ("Entities", Nbt::List(10, Vec::new())),
                ]),
            )]),
        ),
    ]);
    nbtfile::write_file(&root)
}

#[test]
fn litematic_bit_packing_across_longs_corrupt_files_negative_sizes() {
    // 5 bits per entry (17..32 palette entries), 4x4x4 cells, every cell its own pattern
    let names: Vec<String> = (0..20)
        .map(|k| {
            if k == 0 {
                "air".to_string()
            } else {
                format!("block_{k}")
            }
        })
        .collect();
    let pal: Vec<(&str, &[(&str, &str)])> = names.iter().map(|n| (n.as_str(), &[][..])).collect();
    let f = |x: i32, y: i32, z: i32| ((x * 7 + y * 3 + z * 5 + 1) % 20) as u64;
    let parsed = L::parse(&make([0, 0, 0], [4, 4, 4], &pal, &f, false)).unwrap();
    let r = &parsed.regions[0];
    let mut k = 0;
    for y in 0..4 {
        for z in 0..4 {
            for x in 0..4 {
                assert_eq!(r.idx[k] as u64, f(x, y, z), "cell {x},{y},{z}");
                k += 1;
            }
        }
    }
    let b = L::to_blueprint(&parsed, false).unwrap();
    assert_eq!(
        b.blocks.len(),
        64 - r.idx.iter().filter(|v| **v == 0).count(),
        "air cells dropped"
    );
    // a corrupt file is refused with a reason, never a crash
    let good = make(
        [0, 0, 0],
        [2, 2, 2],
        &[("air", &[]), ("stone", &[])],
        &|_, _, _| 1,
        false,
    );
    let e = L::parse(b"not a litematic at all, just some text of enough length").unwrap_err();
    assert!(
        e.contains("not an NBT") || e.contains("not a litematic"),
        "{e}"
    );
    assert!(L::parse(&good[..20]).is_err());
    for cut in [30, 60, good.len() - 9] {
        let _ = L::parse(&good[..cut]); // any answer but a panic
    }
    // negative region size: the region extends towards smaller coordinates from its Position
    let p = L::parse(&make(
        [10, 5, 20],
        [3, 2, 4],
        &[("air", &[]), ("stone", &[])],
        &|_, _, _| 1,
        true,
    ))
    .unwrap();
    assert_eq!(p.regions[0].min, [8, 4, 17]);
    assert_eq!(L::to_blueprint(&p, false).unwrap().offset, Some([8, 4, 17]));
    // placement: origin, mirror first, rotation, with a state that turns
    let parsed = L::parse(&make(
        [0, 0, 0],
        [3, 1, 2],
        &[
            ("air", &[]),
            ("stone", &[]),
            ("oak_stairs", &[("facing", "north"), ("half", "bottom")]),
        ],
        &|x, _, z| {
            if x == 0 && z == 0 {
                2
            } else if x == 2 && z == 1 {
                1
            } else {
                0
            }
        },
        false,
    ))
    .unwrap();
    let at = |r: &(B::Blueprint, [i32; 3], usize), x: i32, y: i32, z: i32| {
        r.0.blocks
            .iter()
            .find(|b| b.x == x - r.1[0] && b.y == y - r.1[1] && b.z == z - r.1[2])
            .map(|b| r.0.palette[b.s as usize].clone())
    };
    let pl = |rot: &str, mir: &str| {
        L::place(
            &parsed,
            &L::Placement {
                pos: [100, 64, 200],
                rotation: rot.into(),
                mirror: mir.into(),
                sub_regions: 0,
            },
            false,
        )
        .unwrap()
    };
    let r = pl("NONE", "NONE");
    assert_eq!(r.1, [100, 64, 200]);
    assert_eq!(at(&r, 100, 64, 200).unwrap().name, "minecraft:oak_stairs");
    assert_eq!(at(&r, 102, 64, 201).unwrap().name, "minecraft:stone");
    let r = pl("CLOCKWISE_90", "NONE");
    assert_eq!(
        aipbot::work::js::get(&at(&r, 100, 64, 200).unwrap().props, "facing"),
        Some("east")
    );
    assert_eq!(at(&r, 99, 64, 202).unwrap().name, "minecraft:stone");
    let r = pl("NONE", "LEFT_RIGHT");
    assert_eq!(
        aipbot::work::js::get(&at(&r, 100, 64, 200).unwrap().props, "facing"),
        Some("south")
    );
    assert_eq!(at(&r, 102, 64, 199).unwrap().name, "minecraft:stone");
    let r = pl("COUNTERCLOCKWISE_90", "NONE");
    assert_eq!(at(&r, 101, 64, 198).unwrap().name, "minecraft:stone");
    assert_eq!(
        aipbot::work::js::get(&at(&r, 100, 64, 200).unwrap().props, "facing"),
        Some("west")
    );
    assert!(L::place(
        &parsed,
        &L::Placement {
            pos: [0, 0, 0],
            rotation: "SIDEWAYS".into(),
            mirror: "NONE".into(),
            sub_regions: 0
        },
        false
    )
    .is_err());
}

#[test]
fn litematic_round_trip_through_the_job_file_keeps_block_entities() {
    for f in ["iron-farm-34.litematic", "easy-ironfarm-fixd.litematic"] {
        let buf = std::fs::read(format!(
            "{}/tests/fixtures/litematic/{f}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let (bp, _, _) = L::place(
            &L::parse(&buf).unwrap(),
            &L::Placement {
                pos: [0, 0, 0],
                rotation: "NONE".into(),
                mirror: "NONE".into(),
                sub_regions: 0,
            },
            false,
        )
        .unwrap();
        let tiles = bp.blocks.iter().filter(|b| b.nbt.is_some()).count();
        let back = B::read(&B::write(&bp)).unwrap();
        assert_eq!(back.size, bp.size, "{f}");
        assert_eq!(back.blocks.len(), bp.blocks.len(), "{f}");
        assert_eq!(
            back.blocks.iter().filter(|b| b.nbt.is_some()).count(),
            tiles,
            "{f}: block entities kept"
        );
        assert!(
            L::is_litematic(&buf) && !L::is_litematic(&B::write(&B::empty(1.0, 1.0, 1.0).unwrap()))
        );
    }
    // the material list of the owner's easy iron farm (the file says 1514 blocks)
    let buf = std::fs::read(format!(
        "{}/tests/fixtures/litematic/easy-ironfarm-fixd.litematic",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let p = L::parse(&buf).unwrap();
    assert_eq!(p.meta.total_blocks, Some(1514.0));
    let b = L::to_blueprint(&p, false).unwrap();
    assert_eq!(b.size, [45, 23, 46]);
    assert_eq!(b.blocks.len(), 1514);
    let m: std::collections::HashMap<String, f64> = L::materials(&b).into_iter().collect();
    assert_eq!(
        (
            m["stone_bricks"],
            m["stone_brick_wall"],
            m["glass"],
            m["birch_trapdoor"],
            m["white_bed"],
            m["redstone"]
        ),
        (364.0, 348.0, 222.0, 48.0, 12.0, 8.0)
    );
    assert!(!m.contains_key("water") && !m.contains_key("piston_head"));
}

fn ledger(t: &Arc<Mutex<f64>>) -> TempLedger {
    let c = t.clone();
    TempLedger::new(Arc::new(move || *c.lock().unwrap()))
}

#[test]
fn ledger_late_placement_refused_click_restore_release_table_peaks() {
    // a placement the server applies late is still registered
    let t = Arc::new(Mutex::new(0.0));
    let mut l = ledger(&t);
    let c = (1, 2, 3);
    l.intend(c, "minecraft:pumpkin", "pillar", "a");
    *t.lock().unwrap() = 1000.0;
    l.check(c, "air");
    assert!(
        l.has(c) && l.get(c).unwrap().state == State::Pending,
        "not settled as never placed before LATE_MS"
    );
    *t.lock().unwrap() = 1500.0;
    l.observe(c, "pumpkin");
    assert_eq!(l.get(c).unwrap().state, State::Placed);
    assert_eq!(l.in_place("a"), 1);
    assert_eq!(l.classify(c).0, 'b');
    // a refused click is settled at once; an old pending one after LATE_MS
    let t = Arc::new(Mutex::new(0.0));
    let mut l = ledger(&t);
    let (a, b) = ((0, 0, 0), (1, 0, 0));
    l.intend(a, "dirt", "bridge", "x");
    l.intend(b, "dirt", "bridge", "x");
    l.observe(a, "air");
    *t.lock().unwrap() = 100.0;
    l.check(a, "air");
    assert!(!l.has(a));
    l.check(b, "air");
    assert!(l.has(b));
    *t.lock().unwrap() = 6000.0;
    l.check(b, "air");
    assert!(!l.has(b));
    assert_eq!(l.n.never, 2.0);
    // removal ends the entry; another block replaces it; the same name later is not ours again
    let mut l = ledger(&t);
    let (a, b) = ((0, 0, 0), (0, 1, 0));
    l.intend(a, "dirt", "pillar", "x");
    l.observe(a, "dirt");
    l.observe(a, "air");
    l.intend(b, "dirt", "pillar", "x");
    l.observe(b, "dirt");
    l.observe(b, "smooth_stone");
    assert!(!l.has(a) && !l.has(b));
    assert_eq!((l.n.removed, l.n.replaced), (1.0, 1.0));
    l.observe(b, "dirt");
    assert!(!l.has(b));
    assert_eq!(l.classify(b).0, 'a');
    // a block the server puts back soon after its removal was never removed
    l.observe(a, "dirt");
    assert!(l.has(a), "restored within RESTORE_MS");
    assert_eq!((l.n.removed, l.n.restored), (0.0, Some(1.0)));
    // release by step, the next step keeps what it names; orphans; keep; the cause table
    let mut l = ledger(&t);
    l.begin("a", "claim");
    let col = [(0, 70, 0), (0, 71, 0)];
    let far = (9, 70, 9);
    for c in [col[0], col[1], far] {
        l.intend(c, "dirt", "pillar", "a");
        l.observe(c, "dirt");
    }
    assert_eq!(l.in_place("a"), 3);
    l.begin("a", "claim");
    let stay = |e: &aipbot::build::ledger::Entry| e.c.0 == 0 && e.c.2 == 0;
    let rel = l.release("a", Some(&stay), "step done");
    assert_eq!(
        rel.iter().map(|e| e.k()).collect::<Vec<_>>(),
        vec!["9,70,9"]
    );
    assert!(!TempLedger::due(l.get(col[0]).unwrap()) && TempLedger::due(l.get(far).unwrap()));
    l.fail(far, "no face in sight");
    l.intend((5, 5, 5), "dirt", "pillar", "b");
    l.observe((5, 5, 5), "dirt");
    l.orphan("b", "died");
    l.intend((6, 5, 5), "dirt", "seal", "b");
    l.observe((6, 5, 5), "dirt");
    l.keep((6, 5, 5), "seal: holds a fluid back");
    let (t5, why) = l.table(&[col[0], far, (5, 5, 5), (6, 5, 5), (7, 7, 7)]);
    assert_eq!(t5, [5, 1, 1, 2, 1]);
    assert!(
        why.iter()
            .any(|(k, _)| k.starts_with("c: no face in sight")),
        "{why:?}"
    );
    assert!(
        why.iter().any(|(k, _)| k.starts_with("c: orphaned (died)")),
        "{why:?}"
    );
    // peaks and the two-per-bot standard
    let mut l = ledger(&t);
    for y in 0..4 {
        l.intend((0, y, 0), "dirt", "pillar", "a");
        l.observe((0, y, 0), "dirt");
    }
    l.intend((3, 0, 0), "dirt", "bridge", "b");
    l.observe((3, 0, 0), "dirt");
    let st = l.status(true);
    assert_eq!(st.peak, (Some("a".into()), 4.0));
    assert_eq!(st.over2, 1.0);
    assert_eq!(l.over_how, vec![("pillar:3".to_string(), 1.0)]);
    assert_eq!(l.status(false).peak.1, 0.0);
    assert_eq!(l.status(false).peak_ever.1, 4.0);
    let mut l = ledger(&t);
    for y in 70..76 {
        l.intend((0, y, 0), "pumpkin", "pillar", "a");
        l.observe((0, y, 0), "pumpkin");
    }
    assert_eq!(l.sample("a", Some((0, 76, 0))), 0, "standing on its column");
    for x in [1, 2, 3] {
        l.intend((x, 75, 0), "pumpkin", "bridge", "a");
        l.observe((x, 75, 0), "pumpkin");
    }
    assert_eq!(l.sample("a", Some((3, 76, 0))), 8);
    let st = l.status(false);
    assert_eq!(st.loose, (Some("a".into()), 8.0));
    assert_eq!(st.loose_how, vec![("bridge:2,pillar:6".to_string(), 1.0)]);
}

fn add(
    t: &mut Temps,
    dim: &str,
    x: f64,
    y: f64,
    z: f64,
    item: &str,
    kind: &str,
    by: &str,
) -> Option<aipbot::work::temps::Rec> {
    t.add(&AddSpec {
        dim: Some(dim.into()),
        x,
        y,
        z,
        item: Some(item.into()),
        kind: Some(kind.into()),
        by: Some(by.into()),
        ..Default::default()
    })
    .cloned()
}

#[test]
fn temps_registry_view_and_holds_nothing_back() {
    let now = Arc::new(Mutex::new(1000.0));
    let n2 = now.clone();
    let mut t = Temps::new(Arc::new(move || *n2.lock().unwrap()));
    add(
        &mut t,
        "overworld",
        1.0,
        2.0,
        3.0,
        "cobblestone",
        "seal",
        "A",
    );
    add(&mut t, "nether", 1.0, 2.0, 3.0, "dirt", "pillar", "B");
    assert_eq!(
        t.size(),
        2,
        "the same cell in another dimension is another block"
    );
    assert_eq!(
        t.counts(),
        vec![("seal".to_string(), 1.0), ("pillar".to_string(), 1.0)]
    );
    add(&mut t, "overworld", 1.0, 2.0, 3.0, "dirt", "pillar", "C");
    assert_eq!(t.size(), 2);
    assert_eq!(
        t.get("overworld", (1, 2, 3)).unwrap().by.as_deref(),
        Some("C")
    );
    assert!(
        t.add(&AddSpec {
            x: 1.5,
            y: 2.0,
            z: 3.0,
            ..Default::default()
        })
        .is_none(),
        "a cell is whole numbers"
    );
    assert_eq!(
        add(&mut t, "overworld", 9.0, 9.0, 9.0, "x", "bogus", "A")
            .unwrap()
            .kind
            .as_ref(),
        "pillar"
    );
    assert!(t.remove("overworld", (1, 2, 3)));
    assert!(!t.remove("overworld", (1, 2, 3)));
    *now.lock().unwrap() += 4.0 * 24.0 * 3600.0 * 1000.0;
    assert!(t.to_json().is_empty(), "older than three days is not kept");
    // the env.temp view: its own pillar; an orphan of a gone bot after 20 s with nobody near it
    let now = Arc::new(Mutex::new(1000.0));
    let n2 = now.clone();
    let mut t = Temps::new(Arc::new(move || *n2.lock().unwrap()));
    t.attach(
        Some(Arc::new(|n: &str| n != "B")),
        Some(Arc::new(Vec::<Other>::new)),
    );
    t.view_set("A", "overworld", 5, 60, 5, None);
    add(&mut t, "overworld", 100.0, 60.0, 100.0, "x", "pillar", "B");
    add(&mut t, "overworld", 3.0, 64.0, 2.0, "x", "reflex", "B");
    add(&mut t, "overworld", 2.0, 64.0, 2.0, "x", "seal", "B");
    add(&mut t, "overworld", 4.0, 64.0, 4.0, "x", "rescue", "B");
    let pos = Some([0.0, 64.0, 0.0]);
    assert_eq!(t.view_list("A", "overworld", pos).len(), 1);
    *now.lock().unwrap() += 30000.0;
    let mut keys: Vec<String> = t
        .view_list("A", "overworld", pos)
        .iter()
        .map(|r| format!("{},{},{}", r.x, r.y, r.z))
        .collect();
    keys.sort();
    assert_eq!(keys, vec!["3,64,2", "5,60,5"]);
    assert!(
        t.view_has("overworld", "5,60,5")
            && t.view_delete("overworld", "5,60,5")
            && !t.view_delete("overworld", "nonsense")
    );
    assert!(t.view_list("A", "nether", pos).is_empty());
    // holdsNothingBack: water beside or above keeps it; below does not; unloaded never safe
    let w = |m: Vec<((i32, i32, i32), &'static str)>| {
        move |x: i32, y: i32, z: i32| {
            m.iter()
                .find(|e| e.0 == (x, y, z))
                .map(|e| e.1)
                .unwrap_or("air")
                .to_string()
        }
    };
    assert!(holds_nothing_back(&w(vec![]), (0, 0, 0)));
    assert!(!holds_nothing_back(
        &w(vec![((1, 0, 0), "water")]),
        (0, 0, 0)
    ));
    assert!(!holds_nothing_back(
        &w(vec![((0, 1, 0), "water")]),
        (0, 0, 0)
    ));
    assert!(holds_nothing_back(
        &w(vec![((0, -1, 0), "water")]),
        (0, 0, 0)
    ));
    assert!(!holds_nothing_back(
        &w(vec![((0, 0, 1), "unknown")]),
        (0, 0, 0)
    ));
}

#[test]
fn tempblocks_sites_dimensions() {
    let tb = TempBlocks::from_env(None);
    for n in [
        "cobblestone",
        "minecraft:dirt",
        "end_stone",
        "blackstone",
        "netherrack",
        "basalt",
        "create:limestone",
        "terracotta",
        "sandstone",
        "tuff",
    ] {
        assert!(tb.is_temp(n, None, None), "{n}");
    }
    for n in [
        "sand",
        "red_sand",
        "gravel",
        "white_concrete_powder",
        "anvil",
        "dragon_egg",
        "scaffolding",
        "cobblestone_slab",
        "stone_stairs",
        "cobblestone_wall",
        "diamond_block",
        "oak_planks",
        "glass",
        "iron_ore",
        "obsidian",
    ] {
        assert!(!tb.is_temp(n, None, None), "{n}");
    }
    let held: Vec<(String, f64)> = [
        ("sand", 64.0),
        ("end_stone", 40.0),
        ("basalt", 12.0),
        ("dirt", 3.0),
        ("cobblestone", 5.0),
        ("diamond", 2.0),
    ]
    .iter()
    .map(|(n, c)| (n.to_string(), *c))
    .collect();
    assert_eq!(
        tb.order(&held, None, false, None),
        vec!["cobblestone", "dirt", "end_stone", "basalt"]
    );
    assert_eq!(
        tb.order(&held, None, true, None),
        vec!["dirt", "cobblestone", "end_stone", "basalt"]
    );
    assert_eq!(
        tb.choose(&held, None, 0.0, false, None).as_deref(),
        Some("cobblestone")
    );
    assert_eq!(
        tb.choose(&held, None, 6.0, false, None).as_deref(),
        Some("end_stone")
    );
    assert_eq!(tb.choose(&held, None, 99.0, false, None), None);
    let m = |v: &[(&str, f64)]| {
        v.iter()
            .map(|(n, c)| (n.to_string(), *c))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        tb.reserve(
            &m(&[
                ("cobblestone", 200.0),
                ("end_stone", 30.0),
                ("sand", 500.0),
                ("diamond", 3.0)
            ]),
            64.0,
            None,
            None
        ),
        m(&[("cobblestone", 64.0)])
    );
    assert_eq!(
        tb.reserve(
            &m(&[("cobblestone", 20.0), ("end_stone", 30.0), ("dirt", 40.0)]),
            64.0,
            None,
            None
        ),
        m(&[("dirt", 40.0), ("end_stone", 24.0)])
    );
    // the test worlds: TEMP_BLOCK=pumpkin makes pumpkins the only temporary block
    let only = TempBlocks::from_env(Some("pumpkin"));
    assert!(only.is_temp("pumpkin", None, None) && !only.is_temp("cobblestone", None, None));
    assert_eq!(only.only(), vec!["pumpkin"]);
    // sites: purposes, old names, migration, the upkeep's targets
    let spec = |n: &str, x: f64, p: Option<&str>, tags: Option<Vec<&str>>| SiteSpec {
        name: Some(n.into()),
        x: Some(x),
        y: Some(1.0),
        z: Some(1.0),
        purpose: p.map(str::to_string),
        tags: tags.map(|t| t.iter().map(|s| s.to_string()).collect()),
        ..Default::default()
    };
    let mut st = Sites::default();
    assert_eq!(
        st.add(&spec("a", 1.0, Some("trash"), None), false)
            .unwrap()
            .purpose,
        "trash"
    );
    assert_eq!(
        st.add(&spec("b", 2.0, None, Some(vec!["junk"])), false)
            .unwrap()
            .purpose,
        "trash"
    );
    assert!(st
        .add(&spec("e", 5.0, Some("wood"), None), false)
        .unwrap_err()
        .contains("unknown purpose"));
    assert!(st
        .add(&spec("e", 5.0, None, Some(vec!["ore", "any"])), false)
        .unwrap_err()
        .contains("choose one purpose"));
    assert!(st
        .add(&spec("e", 5.0, None, None), false)
        .unwrap_err()
        .contains("choose a purpose"));
    assert_eq!(st.find("junk", None).unwrap().name, "a");
    let mig = Sites::new(&[
        spec("m", 0.0, None, Some(vec!["storage", "ore"])),
        spec("t", 1.0, None, Some(vec!["tools", "storage"])),
    ]);
    assert_eq!(
        mig.list()
            .iter()
            .map(|x| format!("{}:{}", x.name, x.purpose))
            .collect::<Vec<_>>(),
        vec!["m:ore", "t:tools"]
    );
    assert_eq!(mig.migrated.len(), 2);
    let mut up = Sites::default();
    up.add(&spec("tc", 0.0, Some("tools"), None), false)
        .unwrap();
    assert!(up.place_for("diamond", None, &[]).is_none());
    up.add(&spec("any1", 9.0, Some("any"), None), false)
        .unwrap();
    assert_eq!(up.place_for("dirt", None, &[]).unwrap().name, "any1");
    up.add(&spec("tr", 8.0, Some("trash"), None), false)
        .unwrap();
    assert_eq!(up.place_for("dirt", None, &[]).unwrap().name, "tr");
    assert_eq!(
        up.place_for("iron_pickaxe", None, &[]).unwrap().name,
        "any1",
        "a tool never goes into a tools chest"
    );
    assert_eq!(
        (
            classify("dirt", &[]),
            classify("oak_log", &[]),
            classify("diamond", &[])
        ),
        ("trash", "any", "ore")
    );
    assert!(
        up.sources(
            Some(&From {
                x: 0.0,
                z: 0.0,
                dim: None
            }),
            None
        )
        .iter()
        .all(|s| s.purpose != "any"),
        "any is insert-only"
    );
    // dimensions
    assert_eq!(
        D::canon(Some("minecraft:the_nether")).as_deref(),
        Some("nether")
    );
    assert_eq!(D::canon(Some("a:b/../c")), None);
    let r = D::designate_default(
        &D::RangeSpec {
            x0: Some(0.0),
            x1: Some(10.0),
            z0: Some(0.0),
            z1: Some(10.0),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!((r.y0, r.y1), (-59, 319));
    let e = D::designate_default(
        &D::RangeSpec {
            dim: Some(Some("nether".into())),
            x0: Some(0.0),
            x1: Some(10.0),
            z0: Some(0.0),
            z1: Some(10.0),
            y0: Some(0.0),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(e.warnings.iter().any(|w| w.contains("lower bedrock")));
    assert_eq!(
        D::convert(17.0, 64.0, -9.0, "overworld", "nether").unwrap(),
        (2.0, 64.0, -2.0, "nether".into(), true)
    );
}
