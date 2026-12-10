//! L3 parity of the build mover's pure parts (rust/aipbot/src/build/mover, the port of src/build/move.js) with the JS: the fixtures of
//! scripts/bot/build_mover_fixtures.js compared exactly, every difference reported.
//!
//! - plan: the mover's search glue ([`PlanRun`] slices, the budget on the search's clock, [`Kinds`]: digTicks with the pack's tools, the lava
//!   regions with unloaded chunks and the 5 s cache, the goal) over aipcore::crew against move.js `plan0` (the wasm core, the JS default):
//!   the route, plan.last (why, nodes, closest, best, placed, region, all with its node chains = the `_fromFlood` routes);
//! - leaveColumn, bridgeLean, toolFor, digTicksOf, feet, place.js rayFirst / clickable, toFixed.
//!
//! Negative controls (each must break cases, else the comparison would not see the difference): digTicks without the pack's tools, lava
//! regions that never hold lava, a clock that never advances in a slice (no budget), feet as the plain cell. (A region read as lava-free
//! where a chunk is not loaded changes no result: nearLava's own scan skips unknown cells; only the time and the cache differ.)
mod work_common;
use aipbot::bot::Kit;
use aipbot::build::mover::plan::{Kinds, Last, LavaCache, MkWorld, PlanOpts, PlanRun, Sliced};
use aipbot::build::mover::sight::{self, BotWorld};
use aipbot::build::mover::{self as mv, PathNode};
use aipbot::data::Registry;
use aipbot::proto::json::Json;
use aipbot::skills::runner::j;
use aipbot::work::js::num_str;
use aipcore::crew::{rule, Kind, Move};
use aipcore::table::Table;
use aipcore::world::{Rules, World};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use work_common::fixture;

const MOVES: [Move; 9] = [
    Move::Start,
    Move::Walk,
    Move::Up,
    Move::Drop,
    Move::Swim,
    Move::Bridge,
    Move::Pillar,
    Move::Down,
    Move::Sink,
];
fn move_idx(m: Move) -> f64 {
    MOVES.iter().position(|q| *q == m).unwrap_or(99) as f64
}

/// A fixture world: column runs, air elsewhere, chunks in `gone` not loaded.
#[derive(Clone)]
struct Fw {
    cells: Arc<HashMap<(i32, i32, i32), u32>>,
    gone: Arc<HashSet<(i32, i32)>>,
}
struct FwR<'a>(&'a Fw);
impl World for FwR<'_> {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if self.0.gone.contains(&(x >> 4, z >> 4)) {
            return None;
        }
        Some(self.0.cells.get(&(x, y, z)).copied().unwrap_or(0))
    }
}
impl MkWorld for Fw {
    fn mk(&self) -> Box<dyn World + '_> {
        Box::new(FwR(self))
    }
}
/// A world of air everywhere for the lava regions (their negative control: no region ever holds lava).
struct NoLava;
impl MkWorld for NoLava {
    fn mk(&self) -> Box<dyn World + '_> {
        struct R;
        impl World for R {
            fn state(&mut self, _: i32, _: i32, _: i32) -> Option<u32> {
                Some(0)
            }
        }
        Box::new(R)
    }
}

fn world_of(w: &Json) -> (Fw, Vec<(String, i32)>) {
    let mut cells = HashMap::new();
    for row in w.get("cols").items() {
        let v: Vec<i64> = row.items().iter().map(|q| q.int().unwrap_or(0)).collect();
        let (x, z) = (v[0] as i32, v[1] as i32);
        for r in v[2..].chunks(3) {
            for k in 0..r[1] {
                cells.insert((x, (r[0] + k) as i32, z), r[2] as u32);
            }
        }
    }
    let gone = w
        .get("gone")
        .items()
        .iter()
        .map(|g| {
            (
                g.at(0).int().unwrap_or(0) as i32,
                g.at(1).int().unwrap_or(0) as i32,
            )
        })
        .collect();
    let tools = w
        .get("tools")
        .items()
        .iter()
        .map(|t| {
            (
                t.at(0).str().unwrap_or("").to_string(),
                t.at(1).int().unwrap_or(0) as i32,
            )
        })
        .collect();
    (
        Fw {
            cells: Arc::new(cells),
            gone: Arc::new(gone),
        },
        tools,
    )
}

/// tests/test_core_crew_pure.js `hash`.
fn hash(s: u32, k: u32, x: i32, y: i32, z: i32) -> f64 {
    let mut h = (s ^ 0x9e37_79b9).wrapping_mul(0x85eb_ca6b)
        ^ k.wrapping_mul(0xc2b2_ae35)
        ^ (x as u32).wrapping_mul(0x27d4_eb2f)
        ^ (y as u32).wrapping_mul(0x1656_67b1)
        ^ (z as u32).wrapping_mul(0xd3a2_646c);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    f64::from(h) / 4_294_967_296.0
}

const H4: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// makeRules' answers.
struct FakeRules<'a> {
    s: u32,
    own: HashSet<(i32, i32, i32)>,
    reg: &'a Registry,
    w: &'a Fw,
}
impl Rules for FakeRules<'_> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        let p = |k: u32, x: i32, y: i32, z: i32| hash(self.s, k, x, y, z);
        let b = |v: bool| if v { 1.0 } else { 0.0 };
        match k {
            rule::CAN_DIG => {
                let n = FwR(self.w)
                    .state(x, y, z)
                    .map(|s| self.reg.state_name(s).to_string());
                b(
                    n.is_some_and(|n| !(n.contains("bedrock") || n.contains("chest")))
                        && p(1, x, y, z) < 0.85,
                )
            }
            rule::OWN_TEMP => b(self.own.contains(&(x, y, z)) || p(2, x, y, z) < 0.04),
            rule::OCCUPIED => b(p(3, x, y, z) < 0.03),
            rule::OTHERS_MOVE => b(p(4, x, y, z) < 0.03),
            rule::COLUMN_BUSY => b(p(5, x, 0, z) < 0.1),
            rule::BUILD_BLOCK => b(p(6, x, y, z) < 0.1),
            rule::TEMP_COST => {
                let v = p(7, x, y, z);
                if v < 0.05 {
                    f64::INFINITY
                } else if v < 0.08 {
                    f64::NAN
                } else if v < 0.2 {
                    60.0
                } else {
                    0.0
                }
            }
            rule::NO_PILLAR => b(p(8, x, y, z) < 0.1),
            rule::NO_TEMP => b(p(9, x, y, z) < 0.05),
            rule::DOOMED => b(p(10, x, y, z) < 0.03),
            rule::OTHERS_TEMP => b(p(11, x, y, z) < 0.05),
            k if (rule::NO_BRIDGE..rule::NO_BRIDGE + 4).contains(&k) => {
                let (dx, dz) = H4[(k - rule::NO_BRIDGE) as usize];
                let (tx, tz) = (x + dx, z + dz);
                b(p(12, x * 7 + tx, y, z * 7 + tz) < 0.1)
            }
            _ => 0.0,
        }
    }
}

fn mask_of(present: &[Json]) -> u32 {
    let mut m = 0u32;
    for n in present {
        let k = match n.str().unwrap_or("") {
            "ownTemp" => rule::OWN_TEMP,
            "occupied" => rule::OCCUPIED,
            "othersMove" => rule::OTHERS_MOVE,
            "columnBusy" => rule::COLUMN_BUSY,
            "buildBlock" => rule::BUILD_BLOCK,
            "tempCost" => rule::TEMP_COST,
            "noPillar" => rule::NO_PILLAR,
            "noTemp" => rule::NO_TEMP,
            "doomed" => rule::DOOMED,
            "othersTemp" => rule::OTHERS_TEMP,
            "noBridge" => {
                for i in 0..4 {
                    m |= 1 << (rule::NO_BRIDGE + i);
                }
                continue;
            }
            o => panic!("rule {o}"),
        };
        m |= 1 << k;
    }
    m
}

fn num(v: f64) -> Json {
    if v.is_nan() {
        j::s("NaN")
    } else if v == f64::INFINITY {
        j::s("Infinity")
    } else if v == f64::NEG_INFINITY {
        j::s("-Infinity")
    } else {
        j::n(v)
    }
}
fn cell(c: Option<[i32; 3]>) -> Json {
    c.map_or(Json::Null, j::arr3)
}
fn dig(d: &Option<Vec<[i32; 3]>>) -> Json {
    d.as_ref().map_or(Json::Null, |d| {
        j::a(d.iter().map(|c| j::arr3(*c)).collect())
    })
}
fn fnv(s: &str) -> f64 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    f64::from(h)
}
fn key_of(c: [i32; 3]) -> String {
    format!("{},{},{}", c[0], c[1], c[2])
}
fn rows(m: &[([i32; 3], f64)]) -> Json {
    let mut s = String::new();
    let mut first = Vec::new();
    for (c, v) in m {
        s.push_str(&format!("{}={};", key_of(*c), num_str(*v)));
        if first.len() < 40 {
            first.push(j::a(vec![j::s(&key_of(*c)), num(*v)]));
        }
    }
    j::o(vec![
        ("n", j::n(m.len() as f64)),
        ("h", j::n(fnv(&s))),
        ("first", j::a(first)),
    ])
}
fn route_json(r: &[PathNode]) -> Json {
    j::a(
        r.iter()
            .map(|n| {
                j::a(vec![
                    j::i(n.x.into()),
                    j::i(n.y.into()),
                    j::i(n.z.into()),
                    j::n(move_idx(n.mv)),
                    dig(&n.dig),
                    cell(n.place),
                    j::i(i64::from(n.off)),
                    j::i(i64::from(n.temp_only)),
                    cell(n.sink),
                ])
            })
            .collect(),
    )
}
fn last_json(l: &Last, flood: bool, samples: &Json) -> Vec<(&'static str, Json)> {
    let mut kv = vec![
        ("why", j::s(l.why.as_str())),
        ("nodes", j::n(l.nodes)),
        (
            "closest",
            l.closest.map_or(Json::Null, |c| {
                j::a(vec![
                    j::i(c.x.into()),
                    j::i(c.y.into()),
                    j::i(c.z.into()),
                    num(c.d),
                    j::i(c.t.into()),
                    num(c.g),
                ])
            }),
        ),
        ("best", rows(&l.best)),
        ("placed", l.placed.as_ref().map_or(Json::Null, |p| rows(p))),
        (
            "region",
            j::n(match l.why {
                mv::Why::Time => -1.0,
                mv::Why::Nodes => 0.0,
                mv::Why::NoMoreCells => 2.0,
            }),
        ),
        (
            "hasAll",
            j::n(if l.why == mv::Why::Time {
                -1.0
            } else if l.all.is_some() {
                1.0
            } else {
                0.0
            }),
        ),
    ];
    let _ = flood;
    if let Some(a) = &l.all {
        let keys: Vec<String> = a
            .keys
            .iter()
            .map(|(c, off, _)| {
                if *off {
                    format!("{}|o", key_of(*c))
                } else {
                    key_of(*c)
                }
            })
            .collect();
        let mut sample = Vec::new();
        for s in samples.items() {
            let kk = s.at(0).str().unwrap_or("");
            let (ks, off) = match kk.strip_suffix("|o") {
                Some(b) => (b, true),
                None => (kk, false),
            };
            let c: Vec<i32> = ks.split(',').map(|v| v.parse().unwrap_or(0)).collect();
            let mut chain = Vec::new();
            if let Some(i) = a.rec_of([c[0], c[1], c[2]], off) {
                let mut q = Some(i);
                while let Some(k) = q {
                    let n = &a.recs[k];
                    chain.push(j::a(vec![
                        j::i(n.x.into()),
                        j::i(n.y.into()),
                        j::i(n.z.into()),
                        num(n.g),
                        num(n.f),
                        j::i(n.t.into()),
                        j::n(move_idx(n.mv)),
                        j::i(n.col.into()),
                        j::i(i64::from(n.off)),
                        j::i(i64::from(n.temp_only)),
                        cell(n.place),
                        dig(&n.dig),
                        cell(n.sink),
                    ]));
                    q = n.p;
                }
                // the _fromFlood route of this key: the chain reversed, as PathNodes
                let route = a.route(i);
                assert_eq!(route.len(), chain.len());
                assert_eq!(route.last().map(PathNode::cell), Some([c[0], c[1], c[2]]));
            }
            sample.push(j::a(vec![j::s(kk), j::a(chain)]));
        }
        kv.push((
            "all",
            j::o(vec![
                ("n", j::n(keys.len() as f64)),
                ("h", j::n(fnv(&keys.join(";")))),
                ("sample", j::a(sample)),
            ]),
        ));
    }
    kv
}

/// How a control breaks the glue.
#[derive(Clone, Copy, PartialEq)]
enum Control {
    None,
    NoTools,
    NoLavaRegions,
    FrozenClock,
}

struct Kit2 {
    reg: Arc<Registry>,
    t: Arc<Table>,
}
fn kit() -> Kit2 {
    let reg = Arc::new(Registry::vanilla());
    let k = Kit::new(reg.clone()).expect("kit");
    Kit2 {
        t: Arc::new(k.table.clone()),
        reg,
    }
}

/// One plan case as the mover runs it; the result as the fixture's JSON.
fn run_plan(k: &Kit2, c: &Json, ctl: Control) -> Json {
    let (fw, tools) = world_of(c.get("world"));
    let tools = if ctl == Control::NoTools {
        Vec::new()
    } else {
        tools
    };
    let a3 = |v: &Json| {
        [
            v.at(0).int().unwrap_or(0) as i32,
            v.at(1).int().unwrap_or(0) as i32,
            v.at(2).int().unwrap_or(0) as i32,
        ]
    };
    let (start, to) = (a3(c.get("start")), a3(c.get("to")));
    let o = c.get("o");
    let bx = o.get("box");
    let opts = PlanOpts {
        max_nodes: o.get("maxNodes").num().unwrap_or(0.0),
        temps: o.get("temps").num().unwrap_or(0.0),
        bx: (!bx.is_null()).then(|| {
            let v: Vec<f64> = bx.items().iter().map(|q| q.num().unwrap_or(0.0)).collect();
            [v[0], v[1], v[2], v[3], v[4], v[5]]
        }),
        budget_ms: o.get("budgetMs").num().unwrap_or(0.0),
        lava_cost: o.get("lavaCost").num().unwrap_or(0.0),
        max_drop: o.get("maxDrop").num().unwrap_or(0.0),
        flood: o.get("flood").bool().unwrap_or(false),
        lean_depth: o.get("leanDepth").num().unwrap_or(4.0),
        climb: false,
    };
    let rs = c.get("rules");
    let s = rs.get("s").int().unwrap_or(0) as u32;
    let hcol = rs.get("hcol").int().unwrap_or(0) as i32;
    let own = (1..=hcol)
        .map(|d| (start[0], start[1] - d, start[2]))
        .collect();
    let mask = mask_of(rs.get("present").items());
    let over: Vec<([i32; 3], Kind)> = c
        .get("over")
        .items()
        .iter()
        .map(|v| {
            let k = match v.at(3).str().unwrap_or("") {
                "free" => Kind::Free,
                "solid" => Kind::Solid,
                "avoid" => Kind::Avoid,
                "water" => Kind::Water,
                "unknown" => Kind::Unknown,
                _ => Kind::Other,
            };
            (a3(v), k)
        })
        .collect();
    let timed = c.get("timed").bool().unwrap_or(false);
    let gk = c.get("gk").int().unwrap_or(0);
    let clock = Arc::new(AtomicU64::new(1e12f64.to_bits()));
    let ck = clock.clone();
    let tick = move || {
        if timed {
            let v = f64::from_bits(ck.load(Ordering::SeqCst)) + 1.0;
            ck.store(v.to_bits(), Ordering::SeqCst);
        }
    };
    let flood = opts.flood;
    let mut goal = move |_: &mut mv::GoalCx<'_>, x: i32, y: i32, z: i32| {
        tick();
        if flood {
            return false;
        }
        match gk {
            0 => [x, y, z] == to,
            1 => y >= to[1],
            _ => (x - to[0]).abs() + (z - to[2]).abs() <= 1 && y == to[1],
        }
    };
    let mut rules = FakeRules {
        s,
        own,
        reg: &k.reg,
        w: &fw,
    };
    let mut lava = LavaCache::default();
    let mut run = PlanRun::new(k.t.clone(), start, to, &opts, mask, &over);
    let now = || f64::from_bits(clock.load(Ordering::SeqCst));
    let r = loop {
        let mk: &dyn MkWorld = if ctl == Control::NoLavaRegions {
            &NoLava
        } else {
            &fw
        };
        let mut kinds = Kinds {
            job: &mut rules,
            mk,
            reg: &k.reg,
            t: k.t.clone(),
            mask,
            tools: &tools,
            lava: &mut lava,
            now: now(),
            goal: Some(&mut goal),
        };
        let frozen = now();
        let mut clk = || {
            if ctl == Control::FrozenClock {
                frozen
            } else {
                now()
            }
        };
        match run.slice(Box::new(FwR(&fw)), &mut kinds, &mut clk) {
            Sliced::Yield => continue,
            Sliced::Done(r) => break r,
        }
    };
    let res = c.get("res");
    match r {
        Ok(route) => j::o(vec![("route", route_json(&route))]),
        Err(l) => {
            let mut kv = vec![("route", Json::Null)];
            kv.extend(last_json(&l, flood, res.get("all").get("sample")));
            j::o(kv)
        }
    }
}

/// The fixture's result in the same shape (absent keys dropped).
fn expected(res: &Json) -> Json {
    let mut kv: Vec<(&str, Json)> = vec![("route", res.get("route").clone())];
    if res.get("route").is_null() {
        for k in [
            "why", "nodes", "closest", "best", "placed", "region", "hasAll",
        ] {
            kv.push((k, res.get(k).clone()));
        }
        if !res.get("all").absent() {
            kv.push(("all", res.get("all").clone()));
        }
    }
    j::o(kv)
}

#[test]
fn plan_glue_equals_move_js_plan0() {
    let k = kit();
    let f = fixture("build_mover_l3.json.gz");
    let cases = f.get("plan").items();
    let mut bad = Vec::new();
    let mut kinds: HashMap<String, usize> = HashMap::new();
    for c in cases {
        let got = run_plan(&k, c, Control::None);
        let want = expected(c.get("res"));
        let tag = if want.get("route").is_null() {
            want.get("why").str().unwrap_or("?").to_string()
        } else {
            "found".into()
        };
        *kinds.entry(tag).or_default() += 1;
        if let Some(d) = got.diff(&want, "") {
            bad.push(format!("seed {}: {d}", c.get("seed")));
        }
    }
    println!(
        "plan: {} / {} cases equal ({kinds:?})",
        cases.len() - bad.len(),
        cases.len()
    );
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
    assert!(cases.len() >= 100);
    for w in ["found", "nodes", "no more cells", "time"] {
        assert!(kinds.get(w).copied().unwrap_or(0) > 0, "no case with {w}");
    }
}

#[test]
fn negative_controls_break_plans() {
    let k = kit();
    let f = fixture("build_mover_l3.json.gz");
    let cases = f.get("plan").items();
    for (ctl, name) in [
        (Control::NoTools, "digTicks without the pack's tools"),
        (Control::NoLavaRegions, "lava regions that never hold lava"),
        (Control::FrozenClock, "a slice clock that never advances"),
    ] {
        let n = cases
            .iter()
            .filter(|c| {
                run_plan(&k, c, ctl)
                    .diff(&expected(c.get("res")), "")
                    .is_some()
            })
            .count();
        println!("control '{name}': {n} of {} cases differ", cases.len());
        assert!(n > 0, "control '{name}' changed nothing");
    }
}

#[test]
fn leave_column_bridge_lean_tool_for_dig_ticks() {
    let k = kit();
    let f = fixture("build_mover_l3.json.gz");
    let mut bad = Vec::new();
    for r in f.get("leave").items() {
        let i = |n: usize| r.at(n).int().unwrap_or(0);
        let got = mv::leave_column(
            i(0) as i32,
            MOVES[i(1) as usize],
            i(2) == 1,
            i(3) == 1,
            r.at(4).num().unwrap_or(0.0),
        );
        let got = match got {
            Some(false) => j::s("go"),
            Some(true) => j::s("last"),
            None => Json::Null,
        };
        if !got.same(r.at(5)) {
            bad.push(format!("leaveColumn {r}: rust {got}"));
        }
    }
    for r in f.get("lean").items() {
        let got = mv::bridge_lean(r.at(0).num().unwrap_or(0.0));
        if Some(got) != r.at(1).num() {
            bad.push(format!("bridgeLean {r}: rust {got}"));
        }
    }
    let n_tool = f.get("tool").items().len();
    for r in f.get("tool").items() {
        let items: Vec<(String, i32)> = r
            .at(0)
            .items()
            .iter()
            .map(|t| {
                (
                    t.at(0).str().unwrap_or("").to_string(),
                    t.at(1).int().unwrap_or(0) as i32,
                )
            })
            .collect();
        let sid = r.at(1).int().unwrap_or(0) as u32;
        let def = k.reg.block_of_state(sid).expect("state");
        let wooden = k.reg.item_by_name("wooden_pickaxe").expect("item").id;
        if def.material == "mineable/pickaxe"
            && (def.name == "crafter"
                || def
                    .harvest_tools
                    .as_ref()
                    .is_some_and(|h| !h.contains(&wooden)))
        {
            // retired: the JS oracle reads minecraft-data's incorrect_for_wooden_tool for these blocks (unit b2minea, data_dig.rs)
            continue;
        }
        let idx = mv::tool_for(&items, &def.material, &def.name);
        let want_idx = r.at(2).int().map(|v| v as usize);
        if idx != want_idx {
            bad.push(format!("toolFor {r}: rust {idx:?}"));
        }
        let t = mv::dig_ticks_of(&k.reg, &items, sid);
        if !num(t).same(r.at(3)) {
            bad.push(format!("digTicksOf {r}: rust {t}"));
        }
    }
    println!(
        "leaveColumn {}, bridgeLean {}, toolFor + digTicksOf {}: {} differ",
        f.get("leave").items().len(),
        f.get("lean").items().len(),
        n_tool,
        bad.len()
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn feet_ray_clickable_to_fixed() {
    let k = kit();
    let f = fixture("build_mover_l3.json.gz");
    let plans = f.get("plan").items();
    let worlds: Vec<Fw> = (0..30).map(|w| world_of(plans[w].get("world")).0).collect();
    let mut bad = Vec::new();
    let f3 = |v: &Json| {
        [
            v.at(0).num().unwrap_or(f64::NAN),
            v.at(1).num().unwrap_or(f64::NAN),
            v.at(2).num().unwrap_or(f64::NAN),
        ]
    };
    let i3 = |v: &Json| {
        [
            v.at(0).int().unwrap_or(0) as i32,
            v.at(1).int().unwrap_or(0) as i32,
            v.at(2).int().unwrap_or(0) as i32,
        ]
    };
    let mut partial_control = 0;
    for r in f.get("feet").items() {
        let w = &worlds[r.at(0).int().unwrap_or(0) as usize];
        let p = f3(r.at(1));
        let og = r.at(2).int() == Some(1);
        let got = mv::feet_in(&mut FwR(w), &k.reg, &k.t, p, og);
        if got != i3(r.at(3)) {
            bad.push(format!("feet {r}: rust {got:?}"));
        }
        // control: the plain cell only (no support search under the body's box)
        let plain = [
            p[0].floor() as i32,
            (p[1] + 0.16).floor() as i32,
            p[2].floor() as i32,
        ];
        if plain != i3(r.at(3)) {
            partial_control += 1;
        }
    }
    for r in f.get("ray").items() {
        let w = &worlds[r.at(0).int().unwrap_or(0) as usize];
        let mut fw = FwR(w);
        let got = sight::ray_first(
            &mut BotWorld {
                w: &mut fw,
                reg: &k.reg,
            },
            f3(r.at(1)),
            f3(r.at(2)),
        );
        let got = got.map_or(Json::Null, |h| {
            j::a(vec![
                j::arr3(h.cell),
                h.prev.map_or(Json::Null, j::arr3),
                j::i(i64::from(h.unknown)),
            ])
        });
        if !got.same(r.at(3)) {
            bad.push(format!("rayFirst {r}: rust {got}"));
        }
    }
    for r in f.get("click").items() {
        let w = &worlds[r.at(0).int().unwrap_or(0) as usize];
        let mut fw = FwR(w);
        let got = sight::clickable(
            &mut BotWorld {
                w: &mut fw,
                reg: &k.reg,
            },
            i3(r.at(1)),
            i3(r.at(2)),
            sight::REACH,
            None,
        );
        let got = got.map_or(Json::Null, |c| {
            j::a(vec![
                j::s(c.face),
                j::a(c.hit.iter().map(|v| j::n(*v)).collect()),
                j::a(c.look.iter().map(|v| j::n(*v)).collect()),
            ])
        });
        if !got.same(r.at(3)) {
            bad.push(format!("clickable {r}: rust {got}"));
        }
    }
    for r in f.get("fixed").items() {
        let got = mv::to_fixed(
            r.at(0).num().unwrap_or(0.0),
            r.at(1).int().unwrap_or(0) as usize,
        );
        if Some(got.as_str()) != r.at(2).str() {
            bad.push(format!("toFixed {r}: rust {got}"));
        }
    }
    let n_hit = f
        .get("ray")
        .items()
        .iter()
        .filter(|r| !r.at(3).is_null())
        .count();
    let n_click = f
        .get("click")
        .items()
        .iter()
        .filter(|r| !r.at(3).is_null())
        .count();
    println!(
        "feet {} (control: the plain cell differs in {partial_control}), rayFirst {} ({n_hit} hits), clickable {} ({n_click} found), toFixed {}: {} differ",
        f.get("feet").items().len(),
        f.get("ray").items().len(),
        f.get("click").items().len(),
        f.get("fixed").items().len(),
        bad.len()
    );
    assert!(partial_control > 0, "the feet control changed nothing");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The mover's futures are `Send` (a Brain on a worker thread holds them): a compile-time check.
#[allow(dead_code)]
fn mover_futures_are_send<H: mv::MoverHooks + 'static>(m: &'static mut mv::Mover<H>) {
    fn send<T: Send>(_: T) {}
    send(m.goto([0, 0, 0], mv::GotoOpts::default()));
}
