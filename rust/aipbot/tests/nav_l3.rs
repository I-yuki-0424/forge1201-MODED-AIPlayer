//! L3 of nav and experts/ground (docs/proposed/bot-rust/nav-experts.md): plan.js's glue and search (through aipcore::nav), go.js's steps,
//! progressDist and digCostFor, shelter.js's canDigIn, ground.js, against the JS originals on generated worlds
//! (tests/fixtures/nav_l3.jsonl.gz, written by scripts/bot/nav_fixtures.js), exactly: paths, costs, expansions, every float bit for bit.

use aipbot::data::{vanilla_material, Registry};
use aipbot::experts::ground::{column_top, ground_above};
use aipbot::host::Kit;
use aipbot::nav::go::{progress_dist, steps, DigCost};
use aipbot::nav::plan::{self, Goal, NavRules, PlanOpts, M};
use aipbot::nav::shelter::can_dig_in;
use aipbot::proto::json::Json;
use aipbot::skills::options::{Rules, Site};
use aipbot::skills::world::Wv;
use aipcore::nav::{Start, NK};
use aipcore::world::World;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

fn lines(name: &str) -> Vec<Json> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let raw = std::fs::read(&p).expect("fixture");
    let text = aipbot::zlib::gunzip(&raw).expect("gunzip");
    String::from_utf8(text)
        .expect("utf8")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| Json::parse(l).expect("json"))
        .collect()
}
fn f(j: &Json) -> f64 {
    j.float().unwrap_or(f64::NAN)
}
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}
fn i(j: &Json) -> i64 {
    j.int().unwrap_or(i64::MIN)
}
fn c3(j: &Json) -> [i32; 3] {
    if j.has("x") {
        [
            i(j.get("x")) as i32,
            i(j.get("y")) as i32,
            i(j.get("z")) as i32,
        ]
    } else {
        [i(j.at(0)) as i32, i(j.at(1)) as i32, i(j.at(2)) as i32]
    }
}
fn key(s: &str) -> [i32; 3] {
    let v: Vec<i32> = s.split(',').map(|x| x.parse().unwrap_or(0)).collect();
    [v[0], v[1], v[2]]
}
fn set(j: &Json) -> HashSet<[i32; 3]> {
    j.items()
        .iter()
        .map(|v| key(v.str().unwrap_or("0,0,0")))
        .collect()
}

#[derive(Clone, Default)]
struct Tw {
    cells: HashMap<[i32; 3], u32>,
    unloaded: HashSet<(i32, i32)>,
}
impl World for Tw {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if self.unloaded.contains(&(x, z)) {
            return None;
        }
        Some(self.cells.get(&[x, y, z]).copied().unwrap_or(0))
    }
}
fn tw(d: &Json) -> Rc<Tw> {
    let mut w = Tw::default();
    for c in d.get("cells").items() {
        w.cells.insert(c3(c), i(c.at(3)) as u32);
    }
    for u in d.get("unloaded").items() {
        w.unloaded.insert((i(u.at(0)) as i32, i(u.at(1)) as i32));
    }
    Rc::new(w)
}

/// another bot's floor (world.js `avoidFloor`)
struct Avoid(HashSet<[i32; 3]>);
impl Site for Avoid {
    fn avoid_floor(&self, _me: &str, _dim: &str, c: [i32; 3]) -> bool {
        self.0.contains(&c)
    }
}

fn view<'a>(w: &Rc<Tw>, kit: &'a Kit, rules: &'a Rules) -> Wv<'a> {
    let w = w.clone();
    Wv::over(
        Rc::new(move || Box::new((*w).clone()) as Box<dyn World>),
        &kit.reg,
        &kit.table,
        rules,
        "me",
        "overworld",
        -64,
        384,
    )
}

fn nk_name(k: NK) -> &'static str {
    match k {
        NK::Stand => "stand",
        NK::Swim => "swim",
        NK::Climb => "climb",
    }
}
fn move_name(m: M) -> &'static str {
    match m {
        M::Start => "start",
        M::Walk => "walk",
        M::Dig => "dig",
        M::Drop => "drop",
        M::Bridge => "bridge",
        M::Up => "up",
        M::Pillar => "pillar",
        M::Descend => "descend",
        M::Digdown => "digdown",
        M::Climb => "climb",
        M::Swim => "swim",
    }
}
fn opt_num(j: &Json) -> Option<f64> {
    if j.is_null() || j.absent() {
        None
    } else {
        Some(f(j))
    }
}

#[test]
fn plan_glue_search_steps_shelter_ground() {
    let kit = Kit::new(Arc::new(Registry::vanilla())).expect("kit");
    let t = std::sync::Arc::new(kit.table.clone());
    let (mut cells, mut plans, mut full, mut partial, mut none, mut grounds, mut nodes) =
        (0, 0, 0, 0, 0, 0, 0usize);
    let mut moves: HashMap<&'static str, usize> = HashMap::new();
    for (wi, l) in lines("nav_l3.jsonl.gz").iter().enumerate() {
        if l.get("world").absent() {
            continue;
        }
        let w = tw(l.get("world"));
        let r = l.get("rules");
        let costs: HashMap<String, Option<f64>> = r
            .get("costs")
            .obj()
            .iter()
            .map(|(k, v)| (k.clone(), opt_num(v)))
            .collect();
        let prot = set(r.get("prot"));
        let keep = set(r.get("keep"));
        let temp = set(r.get("temp"));
        let mut rules = Rules {
            avoid_floor: true,
            site: Arc::new(Avoid(set(r.get("avoid")))),
            ..Rules::default()
        };
        rules.max_drop = f(r.get("maxDrop"));
        let mut wv = view(&w, &kit, &rules);
        let mut dig = |n: &str| costs.get(n).copied().flatten();
        for q in l.get("q").items() {
            match q.get("t").str() {
                Some("cell") => {
                    let [x, y, z] = c3(q.get("c"));
                    let ctx = format!("world {wi} cell {x},{y},{z}");
                    assert_eq!(
                        q.get("sky").bool(),
                        Some(plan::sees_sky(&mut wv, x, y, z, 319)),
                        "{ctx} seesSky"
                    );
                    assert_eq!(
                        q.get("skyLevel").int(),
                        plan::sky_level(&mut wv, x, y, z, 319).map(i64::from),
                        "{ctx} skyLevel"
                    );
                    let placed = q.get("placed").bool() == Some(true);
                    assert_eq!(
                        q.get("nk").str(),
                        plan::node_kind_of(&mut wv, x, y, z, placed).map(nk_name),
                        "{ctx} nodeKindOf"
                    );
                    let mut p = |a: i32, b: i32, c: i32| prot.contains(&[a, b, c]);
                    let d = plan::dig_cost(&mut wv, &mut dig, &mut p, x, y, z);
                    let jd = opt_num(q.get("dig"));
                    assert!(
                        match (d, jd) {
                            (Some(a), Some(b)) => same(a, b),
                            (None, None) => true,
                            _ => false,
                        },
                        "{ctx} digCost: rust {d:?}, JS {jd:?}"
                    );
                    let mut k = |a: i32, b: i32, c: i32| keep.contains(&[a, b, c]);
                    // unit b2night: Rust's canDigIn also wants the hole's walls solid (shelter::walled); JS is frozen, so the
                    // oracle is JS's answer and that rule
                    let walled = aipbot::nav::shelter::walled(&mut wv, [x, y, z]);
                    assert_eq!(
                        q.get("canDigIn").bool().map(|v| v && walled),
                        Some(can_dig_in(&mut wv, [x, y, z], &mut dig, &mut k)),
                        "{ctx} canDigIn"
                    );
                    assert_eq!(
                        q.get("top").int(),
                        column_top(&mut wv, x, z, y - 4, y + 20).map(i64::from),
                        "{ctx} columnTop"
                    );
                    cells += 1;
                }
                Some("ground") => {
                    let c = c3(q.get("c"));
                    let g =
                        ground_above(&mut wv, c, i(q.get("radius")) as i32, i(q.get("up")) as i32);
                    let jr = q.get("r");
                    match g {
                        None => assert!(
                            jr.is_null(),
                            "world {wi} groundAbove {c:?}: rust none, JS {jr}"
                        ),
                        Some((cell, level)) => assert!(
                            c3(jr) == cell && i(jr.get("level")) == i64::from(level),
                            "world {wi} groundAbove {c:?}: rust {cell:?} {level}, JS {jr}"
                        ),
                    }
                    grounds += 1;
                }
                Some("plan") => {
                    let s = q.get("start");
                    let sc = c3(s);
                    let start = Start {
                        x: sc[0],
                        y: sc[1],
                        z: sc[2],
                        placed: s.get("placed").bool() == Some(true),
                        ground: s.get("ground").bool() == Some(true),
                    };
                    let surface = q.get("surface").bool() == Some(true);
                    let g = q.get("goal");
                    let goal = if surface {
                        let gl = Goal::surface(&mut wv, sc);
                        assert!(
                            matches!(gl, Goal::Surface { s } if same(s, f(g.get("S")))),
                            "world {wi}: surface goal {gl:?}, JS {g}"
                        );
                        gl
                    } else {
                        Goal::cell(
                            i(g.get("x")) as i32,
                            g.get("y").int().map(|v| v as i32),
                            i(g.get("z")) as i32,
                            f(g.get("near")),
                            f(g.get("nearY")),
                        )
                    };
                    let mut pr = |a: i32, b: i32, c: i32, _n: &str| prot.contains(&[a, b, c]);
                    let mut kp = |a: i32, b: i32, c: i32| keep.contains(&[a, b, c]);
                    let mut tm = |a: i32, b: i32, c: i32| temp.contains(&[a, b, c]);
                    let mut dg = |n: &str| costs.get(n).copied().flatten();
                    let mut nr = NavRules {
                        dig: Some(&mut dg),
                        protected: Some(&mut pr),
                        keep: if q.get("keep").bool() == Some(true) {
                            Some(&mut kp)
                        } else {
                            None
                        },
                        is_temp: Some(&mut tm),
                    };
                    let o = PlanOpts {
                        no_dig: q.get("noDig").bool() == Some(true),
                        no_place: q.get("noPlace").bool() == Some(true),
                        max_nodes: Some(f(q.get("maxNodes"))),
                        foot_nodes: opt_num(q.get("footNodes")),
                        blocks: f(q.get("blocks")),
                        foreign_floor: q.get("foreignFloor").bool() == Some(true),
                        score_y0: if surface {
                            None
                        } else {
                            Some(f64::from(sc[1]))
                        },
                    };
                    let p = plan::plan(&mut wv, t.clone(), &mut nr, start, &goal, &o);
                    let jr = q.get("r");
                    let ctx = format!("world {wi} plan from {sc:?} to {g}");
                    match (&p, jr.is_null()) {
                        (None, true) => none += 1,
                        (Some(p), false) => {
                            assert_eq!(
                                p.partial,
                                jr.get("partial").bool() == Some(true),
                                "{ctx} partial"
                            );
                            assert!(
                                same(p.expanded, f(jr.get("expanded"))),
                                "{ctx} expanded: rust {}, JS {}",
                                p.expanded,
                                f(jr.get("expanded"))
                            );
                            assert_eq!(p.foot, jr.get("foot").bool() == Some(true), "{ctx} foot");
                            let jp = jr.get("path").items();
                            assert_eq!(p.path.len(), jp.len(), "{ctx} path length");
                            for (k, (n, e)) in p.path.iter().zip(jp).enumerate() {
                                let dig: Vec<[i32; 3]> =
                                    e.get("dig").items().iter().map(c3).collect();
                                let place = if e.get("place").is_null() {
                                    None
                                } else {
                                    Some(c3(e.get("place")))
                                };
                                assert!(
                                    [n.x, n.y, n.z] == c3(e)
                                        && Some(nk_name(n.kind)) == e.get("kind").str()
                                        && Some(move_name(n.mv)) == e.get("move").str()
                                        && n.dig == dig
                                        && n.place == place
                                        && Some(n.placed) == e.get("placed").bool()
                                        && same(n.g, f(e.get("g"))),
                                    "{ctx} node {k}: rust {n:?}, JS {e}"
                                );
                                *moves.entry(move_name(n.mv)).or_default() += 1;
                            }
                            nodes += p.path.len();
                            if p.partial {
                                partial += 1;
                            } else {
                                full += 1;
                            }
                            let st = steps(&p.path);
                            let js = q.get("steps").items();
                            assert_eq!(st.len(), js.len(), "{ctx} steps");
                            for (a, b) in st.iter().zip(js) {
                                let end = a.cells.last().map(|c| [c.x, c.y, c.z]);
                                assert!(
                                    Some(a.kind) == b.get("kind").str()
                                        && a.cells.len() as i64 == i(b.get("n"))
                                        && Some(a.after_place) == b.get("ap").bool()
                                        && end == Some(c3(b.get("end"))),
                                    "{ctx} step: rust {} x{} ap {}, JS {b}",
                                    a.kind,
                                    a.cells.len(),
                                    a.after_place
                                );
                            }
                        }
                        _ => panic!(
                            "{ctx}: rust {:?}, JS {jr}",
                            p.as_ref().map(|p| p.path.len())
                        ),
                    }
                    if !surface {
                        let ty = g.get("y").int().map(|v| v as i32);
                        let pd =
                            progress_dist(sc, [i(g.get("x")) as i32, i(g.get("z")) as i32], ty);
                        assert!(same(pd, f(q.get("prog"))), "{ctx} progressDist");
                    }
                    for e in q.get("is").items() {
                        let c = c3(e.at(0));
                        assert_eq!(
                            e.at(1).bool(),
                            Some(goal.is(&mut wv, c, NK::Stand)),
                            "{ctx} goal.is {c:?}"
                        );
                        assert!(same(goal.h(c), f(e.at(2))), "{ctx} goal.h {c:?}");
                    }
                    plans += 1;
                }
                _ => {}
            }
        }
    }
    eprintln!(
        "nav: {cells} cells, {grounds} ground searches, {plans} plans ({full} full, {partial} partial, {none} no start), {nodes} path nodes; moves {moves:?}"
    );
    assert!(cells > 3000 && plans > 400 && full > 50 && partial > 50);
    for m in ["walk", "dig", "drop", "up", "pillar", "bridge", "digdown"] {
        assert!(
            moves.get(m).copied().unwrap_or(0) > 0,
            "no {m} move in the plans"
        );
    }
}

#[test]
fn dig_cost_for_every_block() {
    let reg = Arc::new(Registry::vanilla());
    // b2minea 538ef931: the needs-tool blocks take mineable/pickaxe (vanilla_material), so their JS dig costs are retired; every other block compared
    let remapped: HashSet<String> = {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/data_tables.json.gz");
        let t = Json::parse(
            &String::from_utf8(
                aipbot::zlib::gunzip(&std::fs::read(p).expect("fixture")).expect("gunzip"),
            )
            .expect("utf8"),
        )
        .expect("json");
        t.get("blocks")
            .items()
            .iter()
            .filter_map(|b| {
                let m = b.get("material").str()?;
                (vanilla_material(m.to_string()) != m)
                    .then(|| b.get("name").str().unwrap().to_string())
            })
            .collect()
    };
    assert!(
        remapped.contains("gold_ore") && remapped.len() < 200,
        "{}",
        remapped.len()
    );
    let mut n = 0;
    for l in lines("nav_l3.jsonl.gz") {
        if l.get("t").str() != Some("digcost") {
            continue;
        }
        let items: Vec<(i32, String)> = l
            .get("items")
            .items()
            .iter()
            .filter_map(|v| {
                let name = v.str()?;
                Some((reg.item_id(name)? as i32, name.to_string()))
            })
            .collect();
        let mut dc = DigCost::new(reg.clone(), items);
        for e in l.get("r").items() {
            let name = e.at(0).str().unwrap_or("");
            if remapped.contains(name) {
                continue;
            }
            let (a, b) = (dc.cost(name), opt_num(e.at(1)));
            assert!(
                match (a, b) {
                    (Some(a), Some(b)) => same(a, b),
                    (None, None) => true,
                    _ => false,
                },
                "{name} with {}: rust {a:?}, JS {b:?}",
                l.get("items")
            );
            n += 1;
        }
    }
    assert!(n > 5000, "{n}");
}

/// unit lat's calibration (TASK-20261208-094, docs/proposed/sim-real/unit-lat.md "Calibration"): the walker's search time per node,
/// every plan of the fixture run LAT_REPS times (default 20) with the same rules as above, wall time over aipcore::work's node count.
/// Ignored: `cargo test --release --test nav_l3 bench_lat -- --ignored --nocapture`; prints `BENCH lat node_ns=..`.
#[test]
#[ignore]
fn bench_lat_node_ns() {
    struct Shared(Rc<Tw>);
    impl World for Shared {
        fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
            if self.0.unloaded.contains(&(x, z)) {
                return None;
            }
            Some(self.0.cells.get(&[x, y, z]).copied().unwrap_or(0))
        }
    }
    let reps: usize = std::env::var("LAT_REPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    let kit = Kit::new(Arc::new(Registry::vanilla())).expect("kit");
    let t = std::sync::Arc::new(kit.table.clone());
    let (mut ns_all, mut nodes_all, mut ns_big, mut nodes_big, mut plans) =
        (0f64, 0u64, 0f64, 0u64, 0);
    for l in lines("nav_l3.jsonl.gz").iter() {
        if l.get("world").absent() {
            continue;
        }
        let w = tw(l.get("world"));
        let r = l.get("rules");
        let costs: HashMap<String, Option<f64>> = r
            .get("costs")
            .obj()
            .iter()
            .map(|(k, v)| (k.clone(), opt_num(v)))
            .collect();
        let (prot, keep, temp) = (set(r.get("prot")), set(r.get("keep")), set(r.get("temp")));
        let mut rules = Rules {
            avoid_floor: true,
            site: Arc::new(Avoid(set(r.get("avoid")))),
            ..Rules::default()
        };
        rules.max_drop = f(r.get("maxDrop"));
        let w2 = w.clone();
        let mut wv = Wv::over(
            Rc::new(move || Box::new(Shared(w2.clone())) as Box<dyn World>),
            &kit.reg,
            &kit.table,
            &rules,
            "me",
            "overworld",
            -64,
            384,
        );
        for q in l.get("q").items() {
            if q.get("t").str() != Some("plan") {
                continue;
            }
            let s = q.get("start");
            let sc = c3(s);
            let start = Start {
                x: sc[0],
                y: sc[1],
                z: sc[2],
                placed: s.get("placed").bool() == Some(true),
                ground: s.get("ground").bool() == Some(true),
            };
            let surface = q.get("surface").bool() == Some(true);
            let g = q.get("goal");
            let goal = if surface {
                Goal::surface(&mut wv, sc)
            } else {
                Goal::cell(
                    i(g.get("x")) as i32,
                    g.get("y").int().map(|v| v as i32),
                    i(g.get("z")) as i32,
                    f(g.get("near")),
                    f(g.get("nearY")),
                )
            };
            let o = PlanOpts {
                no_dig: q.get("noDig").bool() == Some(true),
                no_place: q.get("noPlace").bool() == Some(true),
                max_nodes: Some(f(q.get("maxNodes"))),
                foot_nodes: opt_num(q.get("footNodes")),
                blocks: f(q.get("blocks")),
                foreign_floor: q.get("foreignFloor").bool() == Some(true),
                score_y0: if surface {
                    None
                } else {
                    Some(f64::from(sc[1]))
                },
            };
            for _ in 0..reps {
                let mut pr = |a: i32, b: i32, c: i32, _n: &str| prot.contains(&[a, b, c]);
                let mut kp = |a: i32, b: i32, c: i32| keep.contains(&[a, b, c]);
                let mut tm = |a: i32, b: i32, c: i32| temp.contains(&[a, b, c]);
                let mut dg = |n: &str| costs.get(n).copied().flatten();
                let mut nr = NavRules {
                    dig: Some(&mut dg),
                    protected: Some(&mut pr),
                    keep: if q.get("keep").bool() == Some(true) {
                        Some(&mut kp)
                    } else {
                        None
                    },
                    is_temp: Some(&mut tm),
                };
                let n0 = aipcore::work::nodes();
                let t0 = std::time::Instant::now();
                let _ = plan::plan(&mut wv, t.clone(), &mut nr, start, &goal, &o);
                let ns = t0.elapsed().as_nanos() as f64;
                let n = aipcore::work::nodes() - n0;
                ns_all += ns;
                nodes_all += n;
                if n >= 1000 {
                    ns_big += ns;
                    nodes_big += n;
                }
                plans += 1;
            }
        }
    }
    println!(
        "BENCH lat plans={plans} nodes={nodes_all} node_ns={:.0} big_nodes={nodes_big} big_node_ns={:.0}",
        ns_all / nodes_all.max(1) as f64,
        ns_big / nodes_big.max(1) as f64
    );
}
