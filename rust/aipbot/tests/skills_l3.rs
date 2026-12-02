//! L3 of the action layer and the router (docs/proposed/bot-rust/skills.md): the pure helpers of src/skills and src/stack against their JS
//! originals on generated cases (tests/fixtures/skills_*.jsonl.gz, written by scripts/bot/skills_fixtures.js), exactly: every float bit for bit.

use aipbot::data::Registry;
use aipbot::host::Kit;
use aipbot::proto::json::Json;
use aipbot::skills::commands::block::{
    face_toward, overlaps, supports, tunnel_cells, tunnel_problem,
};
use aipbot::skills::geometry::{
    aim_points, angle_diff, dist_to_box, look_angles, raycast, view_dir,
};
use aipbot::skills::motion::{clear_line, feet_cell, step_off_cell, support_cell, CellGoal};
use aipbot::skills::options::Rules;
use aipbot::skills::planner::{kind_name as nk_name, move_name, node_kind, plan_in, reachable_in};
use aipbot::skills::world::{climbable, kind_name, kind_of_state, standable, swimmable, Wv};
use aipbot::stack::router::{aim_table, decide, stand_cells_in, Decision, Do, St, Target, View};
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
fn c3(j: &Json) -> [i32; 3] {
    if j.has("x") {
        [
            j.get("x").int().unwrap_or(0) as i32,
            j.get("y").int().unwrap_or(0) as i32,
            j.get("z").int().unwrap_or(0) as i32,
        ]
    } else {
        [
            j.at(0).int().unwrap_or(0) as i32,
            j.at(1).int().unwrap_or(0) as i32,
            j.at(2).int().unwrap_or(0) as i32,
        ]
    }
}
fn v3(j: &Json) -> [f64; 3] {
    if j.has("x") {
        [f(j.get("x")), f(j.get("y")), f(j.get("z"))]
    } else {
        [f(j.at(0)), f(j.at(1)), f(j.at(2))]
    }
}
fn boxes(j: &Json) -> Vec<[f64; 6]> {
    j.items()
        .iter()
        .map(|b| {
            [
                f(b.at(0)),
                f(b.at(1)),
                f(b.at(2)),
                f(b.at(3)),
                f(b.at(4)),
                f(b.at(5)),
            ]
        })
        .collect()
}
fn same_boxes(a: &[[f64; 6]], b: &[[f64; 6]]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.iter().zip(y).all(|(p, q)| same(*p, *q)))
}

/// A fixture world: cells, unloaded columns, air elsewhere.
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
        w.cells.insert(c3(c), c.at(3).int().unwrap_or(0) as u32);
    }
    for u in d.get("unloaded").items() {
        w.unloaded.insert((
            u.at(0).int().unwrap_or(0) as i32,
            u.at(1).int().unwrap_or(0) as i32,
        ));
    }
    Rc::new(w)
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

fn kit() -> Kit {
    Kit::new(Arc::new(Registry::vanilla())).expect("kit")
}

#[test]
fn states_kinds_shapes_and_fuel() {
    let kit = kit();
    let (mut n, mut items) = (0, 0);
    for l in lines("skills_states.jsonl.gz") {
        if let Some(item) = l.get("item").str() {
            assert!(
                same(
                    aipbot::skills::commands::gui::fuel_value(item),
                    f(l.get("fuel"))
                ),
                "fuel {item}"
            );
            items += 1;
            continue;
        }
        let s = l.get("s").int().unwrap_or(0) as u32;
        let kind = kind_name(kind_of_state(&kit.table, s, false));
        assert_eq!(Some(kind), l.get("kind").str(), "kind of state {s}");
        let sh = aipbot::act::inputs::shapes_of(&kit.reg, s);
        assert!(
            same_boxes(&sh, &boxes(l.get("shapes"))),
            "shapes of state {s}: {sh:?} vs {}",
            l.get("shapes")
        );
        let name = kit.reg.state_name(s);
        assert_eq!(
            Some(aipbot::skills::world::is_interactive(name)),
            l.get("inter").bool(),
            "isInteractive {name}"
        );
        n += 1;
    }
    eprintln!("states {n}, items {items}: all equal");
    assert!(n > 20000);
}

fn cell_json(c: Option<[i32; 3]>) -> String {
    c.map_or("null".into(), |c| format!("{},{},{}", c[0], c[1], c[2]))
}
fn jcell(j: &Json) -> String {
    if j.is_null() {
        "null".into()
    } else {
        let c = c3(j);
        format!("{},{},{}", c[0], c[1], c[2])
    }
}

#[test]
fn world_geometry_motion_block_planner() {
    let kit = kit();
    let rules = Rules::default();
    let table = std::sync::Arc::new(kit.table.clone());
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (wi, l) in lines("skills_world.jsonl.gz").iter().enumerate() {
        let wd = tw(l.get("world"));
        let mut w = view(&wd, &kit, &rules);
        let mut last_cell = [0; 3];
        for q in l.get("q").items() {
            let t = q.get("t").str().unwrap_or("");
            *counts
                .entry(match t {
                    "cell" => "cell",
                    "line" => "line",
                    "aim" => "aim",
                    "ray" => "ray",
                    "box" => "box",
                    "tunnel" => "tunnel",
                    "plan" => "plan",
                    _ => "reach",
                })
                .or_default() += 1;
            let ctx = format!(
                "world {wi} {t} {}",
                q.to_string().chars().take(200).collect::<String>()
            );
            match t {
                "cell" => {
                    let [x, y, z] = c3(q.get("c"));
                    assert_eq!(
                        Some(kind_name(w.kind_at(x, y, z))),
                        q.get("kind").str(),
                        "{ctx}"
                    );
                    assert_eq!(
                        Some(standable(&mut w, x, y, z)),
                        q.get("st").bool(),
                        "{ctx}"
                    );
                    assert_eq!(
                        Some(swimmable(&mut w, x, y, z)),
                        q.get("sw").bool(),
                        "{ctx}"
                    );
                    assert_eq!(
                        Some(climbable(&mut w, x, y, z)),
                        q.get("cl").bool(),
                        "{ctx}"
                    );
                    assert_eq!(
                        node_kind(&mut w, x, y, z).map(nk_name),
                        q.get("nk").str(),
                        "{ctx}"
                    );
                    assert!(
                        same_boxes(&w.shapes_at(x, y, z), &boxes(q.get("shapes"))),
                        "{ctx}"
                    );
                    assert!(
                        same_boxes(&w.outline(x, y, z), &boxes(q.get("outline"))),
                        "{ctx}"
                    );
                    assert_eq!(w.name_at(x, y, z), q.get("name").str(), "{ctx}");
                    let s = supports(&mut w, [x, y, z]);
                    let rs = q.get("supports").items();
                    assert_eq!(s.len(), rs.len(), "{ctx}");
                    for (a, b) in s.iter().zip(rs) {
                        assert_eq!(a.cell, c3(b.get("cell")), "{ctx}");
                        assert_eq!(Some(i64::from(a.face)), b.get("face").int(), "{ctx}");
                        assert_eq!(Some(a.interactive), b.get("interactive").bool(), "{ctx}");
                    }
                    assert_eq!(
                        cell_json(step_off_cell(&mut w, [x, y, z])),
                        jcell(q.get("stepOff")),
                        "{ctx}"
                    );
                }
                "line" => {
                    let (p, qq) = (v3(q.get("p")), v3(q.get("q")));
                    let y = q.get("y").int().unwrap_or(0) as i32;
                    assert_eq!(
                        Some(clear_line(&mut w, p, qq, y)),
                        q.get("r").bool(),
                        "{ctx}"
                    );
                    assert_eq!(
                        cell_json(support_cell(&mut w, p)),
                        jcell(q.get("sup")),
                        "{ctx}"
                    );
                    assert_eq!(feet_cell(p), c3(q.get("feet")), "{ctx}");
                }
                "aim" => {
                    let eye = v3(q.get("eye"));
                    let cell = c3(q.get("cell"));
                    last_cell = cell;
                    let face = q.get("face").int().map(|v| v as i32);
                    let r = aim_points(
                        eye,
                        cell,
                        &mut w,
                        f(q.get("reach")),
                        face,
                        q.get("limit").int().unwrap_or(4) as usize,
                    );
                    let rr = q.get("r").items();
                    assert_eq!(r.len(), rr.len(), "{ctx}");
                    for (a, b) in r.iter().zip(rr) {
                        let bp = v3(b.get("point"));
                        assert!((0..3).all(|i| same(a.point[i], bp[i])), "{ctx}");
                        assert_eq!(Some(i64::from(a.face)), b.get("face").int(), "{ctx}");
                        assert!(same(a.dist, f(b.get("dist"))), "{ctx}");
                    }
                }
                "ray" => {
                    let o = v3(q.get("o"));
                    let (yaw, pitch) = (f(q.get("yaw")), f(q.get("pitch")));
                    let d = view_dir(yaw, pitch);
                    let rd = v3(q.get("d"));
                    assert!((0..3).all(|i| same(d[i], rd[i])), "{ctx} viewDir");
                    let r = raycast(o, d, f(q.get("max")), &mut |x, y, z| w.shapes_at(x, y, z));
                    let rr = q.get("r");
                    match (r, rr.is_null()) {
                        (None, true) => {}
                        (Some(h), false) => {
                            assert_eq!(h.cell, c3(rr), "{ctx}");
                            assert_eq!(Some(i64::from(h.face)), rr.get("face").int(), "{ctx}");
                            assert!(same(h.t, f(rr.get("t"))), "{ctx}");
                            let p = v3(rr.get("point"));
                            assert!((0..3).all(|i| same(h.point[i], p[i])), "{ctx}");
                        }
                        _ => panic!("{ctx}: raycast {r:?}"),
                    }
                    let (ly, lp) = look_angles(o, v3(q.get("lp")));
                    assert!(
                        same(ly, f(q.get("look").get("yaw")))
                            && same(lp, f(q.get("look").get("pitch"))),
                        "{ctx} lookAngles"
                    );
                    assert!(
                        same(angle_diff(yaw, pitch * 3.0), f(q.get("ad"))),
                        "{ctx} angleDiff"
                    );
                    let cell = c3(q.get("cell"));
                    let cell = if q.has("cell") { cell } else { last_cell };
                    assert_eq!(
                        Some(i64::from(face_toward(o, cell))),
                        q.get("face").int(),
                        "{ctx} faceToward"
                    );
                    assert_eq!(
                        Some(overlaps(o, cell)),
                        q.get("ov").bool(),
                        "{ctx} overlaps"
                    );
                    assert!(
                        same(
                            aipbot::skills::preconditions::cube_dist(o, cell),
                            f(q.get("cube"))
                        ),
                        "{ctx} cubeDist"
                    );
                }
                "box" => {
                    let b = q.get("b");
                    let bx = [
                        f(b.at(0)),
                        f(b.at(1)),
                        f(b.at(2)),
                        f(b.at(3)),
                        f(b.at(4)),
                        f(b.at(5)),
                    ];
                    assert!(
                        same(dist_to_box(v3(q.get("p")), bx), f(q.get("r"))),
                        "{ctx}"
                    );
                }
                "tunnel" => {
                    let fc = c3(q.get("f"));
                    let dir = q.get("dir").str().unwrap_or("north");
                    let dy = q.get("dy").int().unwrap_or(0) as i32;
                    let (to, clear, floor) = tunnel_cells(fc, dir, dy);
                    let cs = q.get("cells");
                    assert_eq!(to, c3(cs.get("to")), "{ctx}");
                    assert_eq!(floor, c3(cs.get("floor")), "{ctx}");
                    assert_eq!(
                        clear,
                        cs.get("clear").items().iter().map(c3).collect::<Vec<_>>(),
                        "{ctx}"
                    );
                    assert_eq!(
                        tunnel_problem(&mut w, fc, dir, dy).as_deref(),
                        q.get("why").str(),
                        "{ctx}"
                    );
                }
                "plan" => {
                    let mut g = CellGoal {
                        t: c3(q.get("g")),
                        swim: q.get("swim").bool().unwrap_or(false),
                    };
                    let r = plan_in(
                        &mut w,
                        table.clone(),
                        c3(q.get("s")),
                        &mut g,
                        f(q.get("maxNodes")),
                    );
                    let rr = q.get("r");
                    match (r, rr.is_null()) {
                        (None, true) => {}
                        (Some(p), false) => {
                            assert_eq!(Some(p.partial), rr.get("partial").bool(), "{ctx}");
                            assert_eq!(Some(p.expanded as i64), rr.get("expanded").int(), "{ctx}");
                            let path: Vec<String> = p
                                .path
                                .iter()
                                .map(|n| {
                                    format!(
                                        "{},{},{},{},{}",
                                        n.x,
                                        n.y,
                                        n.z,
                                        nk_name(n.kind),
                                        move_name(n.mv)
                                    )
                                })
                                .collect();
                            let rp: Vec<String> = rr
                                .get("path")
                                .items()
                                .iter()
                                .map(|n| {
                                    format!(
                                        "{},{},{},{},{}",
                                        n.at(0).int().unwrap_or(0),
                                        n.at(1).int().unwrap_or(0),
                                        n.at(2).int().unwrap_or(0),
                                        n.at(3).str().unwrap_or(""),
                                        n.at(4).str().unwrap_or("")
                                    )
                                })
                                .collect();
                            assert_eq!(path, rp, "{ctx}");
                        }
                        (r, _) => panic!("{ctx}: plan {r:?}"),
                    }
                }
                _ => {
                    let r = reachable_in(
                        &mut w,
                        table.clone(),
                        c3(q.get("s")),
                        f(q.get("maxNodes")),
                        q.get("radius").int().unwrap_or(20) as i32,
                    );
                    let rc = q.get("cells").items();
                    assert_eq!(r.cells.len(), rc.len(), "{ctx}");
                    for (a, b) in r.cells.iter().zip(rc) {
                        assert_eq!([a.0, a.1, a.2], c3(b), "{ctx}");
                        assert!(same(a.3, f(b.at(3))), "{ctx}");
                    }
                }
            }
        }
    }
    eprintln!("world cases: {counts:?}");
}

fn step_json(s: &Do) -> String {
    match s {
        Do::Travel { to, exact, why } => format!("travel {to:?} exact {exact} why {why:?}"),
        Do::Unstick { region, target } => format!("unstick {region} {target:?}"),
        Do::Move { to } => format!("move {to:?}"),
        Do::Equip { item } => format!("equip {item}"),
        Do::Obtain { item, count } => format!("obtain {item} {count}"),
    }
}
fn rec_step(j: &Json) -> String {
    let to = || c3(j.get("to"));
    match j.get("do").str().unwrap_or("") {
        "travel" => format!(
            "travel {:?} exact {} why {:?}",
            to(),
            j.get("exact").bool().unwrap_or(false),
            j.get("why").str().map(str::to_string)
        ),
        "unstick" => format!(
            "unstick {} {:?}",
            j.get("region").int().unwrap_or(0),
            c3(j.get("target"))
        ),
        "move" => format!("move {:?}", to()),
        "equip" => format!("equip {}", j.get("item").str().unwrap_or("")),
        _ => format!(
            "obtain {} {}",
            j.get("item").str().unwrap_or(""),
            j.get("count").int().unwrap_or(0)
        ),
    }
}

#[test]
fn router_decide() {
    let kit = kit();
    let rules = Rules::default();
    let table = std::sync::Arc::new(kit.table.clone());
    let aim = aim_table(&kit.reg);
    let (mut n, mut by) = (0, HashMap::<String, usize>::new());
    for (wi, l) in lines("skills_decide.jsonl.gz").iter().enumerate() {
        let wd = tw(l.get("world"));
        for q in l.get("q").items() {
            let ctx = format!(
                "world {wi} {}",
                q.to_string().chars().take(300).collect::<String>()
            );
            let here = c3(q.get("here"));
            let name = q.get("name").str().unwrap_or("").to_string();
            let args = q.get("args");
            let target = if matches!(
                name.as_str(),
                "mine" | "place" | "activate" | "set_contents"
            ) {
                let c = c3(args);
                Some(Target {
                    block: true,
                    x: c[0],
                    y: c[1],
                    z: c[2],
                    pos: None,
                })
            } else {
                None
            };
            let st = St {
                travelled: q.get("st").get("travelled").int().unwrap_or(0) as usize,
                escaped: q.get("st").get("escaped").int().unwrap_or(0) as usize,
            };
            let unmet = q.get("unmet").items().to_vec();
            let (wd1, wd2) = (wd.clone(), wd.clone());
            let (t1, t2) = (table.clone(), &kit);
            let mut reach = || {
                let mut w = view(&wd1, &kit, &rules);
                reachable_in(&mut w, t1.clone(), here, 2500.0, 32)
            };
            let nm = name.clone();
            let mut cands = |t: &Target| {
                let mut w = view(&wd2, t2, &rules);
                stand_cells_in(&mut w, &t2.table, &aim, &nm, t, here, 5, 14)
            };
            let d = decide(
                &mut View {
                    target,
                    here,
                    reach: &mut reach,
                    cands: &mut cands,
                },
                &unmet,
                st,
            );
            let rd = q.get("d");
            match d {
                Decision::Steps(steps) => {
                    let mine: Vec<String> = steps.iter().map(step_json).collect();
                    let rec: Vec<String> = rd.get("steps").items().iter().map(rec_step).collect();
                    assert_eq!(mine, rec, "{ctx}");
                    *by.entry(format!(
                        "steps {}",
                        steps.iter().map(|s| s.name()).collect::<Vec<_>>().join(",")
                    ))
                    .or_default() += 1;
                }
                Decision::Fail(reason, detail) => {
                    assert_eq!(
                        Some(reason.as_str()),
                        rd.get("fail").get("reason").str(),
                        "{ctx}"
                    );
                    assert!(
                        detail.same(rd.get("fail").get("detail")),
                        "{ctx}: detail {detail} vs {}",
                        rd.get("fail").get("detail")
                    );
                    *by.entry(format!("fail {}", reason.as_str())).or_default() += 1;
                }
            }
            n += 1;
        }
    }
    eprintln!("decide: {n} cases equal: {by:?}");
}
