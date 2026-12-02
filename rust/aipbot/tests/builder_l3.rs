//! L3 parity of the station builder's pure parts with the JS originals (docs/proposed/bot-rust/builder.md): the fixtures of
//! scripts/bot/builder_fixtures.js (planBuild in every mode, the costsim walks call by call, chooseStation with avoid / skip / reach / first /
//! diag, gateOf / plainOpen / posts on a fake clock, posts.order, the supply's pure parts, diffBuild / extrasOf) compared exactly; every
//! difference is reported.

mod work_common;

use aipbot::proto::json::Json;
use aipbot::skills::l4::diff;
use aipbot::work::builder::cells::{Abs, Cell, Counts};
use aipbot::work::builder::costsim::{self, Call};
use aipbot::work::builder::gate::{self, Crew};
use aipbot::work::builder::order::Mode;
use aipbot::work::builder::plan::{self, Levels, Plan};
use aipbot::work::builder::posts::{self, Units};
use aipbot::work::builder::stations::{self, Choose, Diag, SView, Station};
use aipbot::work::builder::supply::{self, Pack, WishOpts};
use aipbot::work::builder::{Key, VWorld, View, P3};
use std::collections::HashSet;
use work_common::fixture;

fn n(v: f64) -> Json {
    // JSON has no -0
    Json::Num(if v == 0.0 { 0.0 } else { v })
}
fn ni(v: i64) -> Json {
    Json::Num(v as f64)
}
fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}
fn a(v: Vec<Json>) -> Json {
    Json::Arr(v)
}
fn o(v: Vec<(&str, Json)>) -> Json {
    Json::Obj(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn b(v: bool) -> Json {
    Json::Bool(v)
}
fn p3(p: P3) -> Json {
    a(vec![ni(p[0] as i64), ni(p[1] as i64), ni(p[2] as i64)])
}
fn js_str(j: &Json) -> String {
    match j {
        Json::Str(s) => s.clone(),
        Json::Null => "null".into(),
        other => other.to_string(),
    }
}
fn props_of(j: &Json) -> Vec<(String, String)> {
    j.items()
        .iter()
        .map(|e| (js_str(e.at(0)), js_str(e.at(1))))
        .collect()
}
fn c3(j: &Json) -> P3 {
    [
        j.at(0).num().unwrap_or(0.0) as i32,
        j.at(1).num().unwrap_or(0.0) as i32,
        j.at(2).num().unwrap_or(0.0) as i32,
    ]
}
fn xyz(j: &Json) -> P3 {
    [
        j.get("x").num().unwrap_or(0.0) as i32,
        j.get("y").num().unwrap_or(0.0) as i32,
        j.get("z").num().unwrap_or(0.0) as i32,
    ]
}
fn counts(m: &Counts) -> Json {
    a(m.iter().map(|(k, v)| a(vec![s(k), n(*v)])).collect())
}
fn counts_of(j: &Json) -> Counts {
    j.items()
        .iter()
        .map(|e| (js_str(e.at(0)), e.at(1).num().unwrap_or(0.0)))
        .collect()
}

fn levels(l: &Levels) -> Json {
    o(vec![
        ("list", a(l.list.iter().map(|&v| ni(v as i64)).collect())),
        (
            "of",
            a(l.of
                .iter()
                .map(|(lv, us)| {
                    a(vec![
                        ni(*lv as i64),
                        a(us.iter().map(|&u| ni(u as i64)).collect()),
                    ])
                })
                .collect()),
        ),
    ])
}

fn cell_row(c: &Cell) -> Json {
    a(vec![
        s(&c.k.text()),
        s(&c.block),
        c.sup.map_or(Json::Null, |d| s(d.name())),
        b(c.seed),
        ni(c.seq as i64),
        ni(c.layer as i64),
        ni(c.zone as i64),
        b(c.late),
        b(c.temp_in_struct),
        s(&c.pre.iter().map(|k| k.text()).collect::<Vec<_>>().join("|")),
        s(&c.dirs
            .iter()
            .map(|d| d.name())
            .collect::<Vec<_>>()
            .join(",")),
        s(&c.props
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";")),
        b(c.waterlog),
        c.of.as_deref().map_or(Json::Null, s),
        b(c.ignite),
        s(&c.frame
            .iter()
            .map(|p| aipbot::work::builder::pkey(*p))
            .collect::<Vec<_>>()
            .join("|")),
        ni(c.body as i64),
    ])
}

fn summary(p: &Plan) -> Json {
    let us = |v: &[usize]| a(v.iter().map(|&u| ni(u as i64)).collect());
    o(vec![
        ("count", ni(p.count as i64)),
        ("box", a(p.bx.iter().map(|&v| ni(v as i64)).collect())),
        ("minY", ni(p.min_y as i64)),
        ("maxY", ni(p.max_y as i64)),
        ("groundTop", ni(p.ground_top as i64)),
        ("mode", s(p.mode.name())),
        ("levelWindow", ni(p.level_window as i64)),
        ("axis", s(&p.axis.to_string())),
        ("zonesN", ni(p.zones_n as i64)),
        ("list", a(p.cells.iter().map(cell_row).collect())),
        ("units", a(p.units.iter().map(|u| us(u)).collect())),
        ("deps", a(p.deps.iter().map(|u| us(u)).collect())),
        ("zoneUnits", a(p.zone_units.iter().map(|z| us(z)).collect())),
        ("zoneOfUnit", us(&p.zone_of_unit)),
        ("seedUnit", a(p.seed_unit.iter().map(|&v| b(v)).collect())),
        (
            "unitLayer",
            a(p.unit_layer.iter().map(|&v| ni(v as i64)).collect()),
        ),
        (
            "centre",
            a(p.centre
                .iter()
                .map(|c| a(vec![n(c[0]), n(c[1]), n(c[2])]))
                .collect()),
        ),
        (
            "zoneCentre",
            a(p.zone_centre
                .iter()
                .map(|c| a(vec![n(c[0]), n(c[1])]))
                .collect()),
        ),
        ("materials", counts(&p.materials)),
        (
            "unsupported",
            a(p.unsupported.iter().map(|v| s(v)).collect()),
        ),
        (
            "unbuildable",
            a(p.unbuildable
                .iter()
                .map(|(k, why)| a(vec![s(&aipbot::work::builder::pkey(*k)), s(why)]))
                .collect()),
        ),
        (
            "skipped",
            a(vec![
                ni(p.skipped.flow as i64),
                ni(p.skipped.derived as i64),
                ni(p.skipped.unbuildable as i64),
                ni(p.skipped.portal_cells as i64),
            ]),
        ),
        ("levels", levels(&p.levels)),
        ("zoneLevels", a(p.zone_levels.iter().map(levels).collect())),
    ])
}

fn station_out(st: &Option<Station>) -> Json {
    match st {
        None => Json::Null,
        Some(st) => o(vec![
            ("S", p3(st.s)),
            ("kind", s(st.kind.name())),
            (
                "serves",
                a(st.serves
                    .iter()
                    .map(|v| {
                        a(vec![
                            ni(v.cell as i64),
                            s(v.sup.map_or("self", |d| d.name())),
                            v.temp.map_or(Json::Null, p3),
                            b(v.jump),
                        ])
                    })
                    .collect()),
            ),
            ("base", st.base.map_or(Json::Null, p3)),
            (
                "bridge",
                st.bridge.map_or(Json::Null, |br| {
                    a(vec![
                        ni(br.g as i64),
                        ni(br.from[0] as i64),
                        ni(br.from[1] as i64),
                        ni(br.from[2] as i64),
                        b(br.far),
                    ])
                }),
            ),
            ("score", n(st.score)),
        ]),
    }
}

fn world_of(spec: &Json) -> VWorld {
    let mut w = VWorld::new(
        spec.get("deck").num().unwrap_or(0.0) as i32,
        spec.get("costsim").bool().unwrap_or(false),
    );
    for op in spec.get("ops").items() {
        let p = c3(op);
        if op.at(3).is_null() {
            w.waterlog(p);
        } else {
            w.set(p, &js_str(op.at(3)), &props_of(op.at(4)));
        }
    }
    w
}

fn build_plan(spec: &Json) -> Result<Plan, String> {
    let cells: Vec<Abs> = spec
        .get("cells")
        .items()
        .iter()
        .map(|c| Abs {
            p: c3(c),
            block: js_str(c.at(3)),
            props: props_of(c.at(4)),
        })
        .collect();
    let unknown: Vec<String> = spec.get("unknown").items().iter().map(js_str).collect();
    let known = |b: &str| !unknown.iter().any(|u| u == b);
    let weights: Option<Vec<f64>> = match spec.get("weights") {
        Json::Arr(v) => Some(v.iter().map(|x| x.num().unwrap_or(0.0)).collect()),
        _ => None,
    };
    let o = plan::Opts {
        known: if unknown.is_empty() {
            None
        } else {
            Some(&known)
        },
        ground_top: spec.get("groundTop").num().map(|v| v as i32),
        zones: spec.get("zones").num().unwrap_or(1.0),
        mode: Mode::of(spec.get("mode").str().unwrap_or("area")),
        window: spec.get("window").num().unwrap_or(0.0),
        weights,
    };
    plan::plan_build(&cells, xyz(spec.get("origin")), &o)
}

struct Led {
    st: Vec<u8>,
    att: Vec<u32>,
    bots: Vec<(String, bool, f64)>,
}
impl Units for Led {
    fn state(&self, u: usize) -> u8 {
        self.st.get(u).copied().unwrap_or(0)
    }
    fn attempts(&self, u: usize) -> u32 {
        self.att.get(u).copied().unwrap_or(0)
    }
    fn bot(&self, id: &str) -> Option<(bool, f64)> {
        self.bots.iter().find(|b| b.0 == id).map(|b| (b.1, b.2))
    }
}

fn reach_hash(k: u32) -> impl Fn(P3) -> bool {
    move |p: P3| {
        let h = (p[0].wrapping_mul(73856093)
            ^ p[1].wrapping_mul(19349663)
            ^ p[2].wrapping_mul(83492791)) as u32;
        h % 10 < k
    }
}

#[derive(Default)]
struct Tally {
    checks: u64,
    bad: Vec<String>,
}
impl Tally {
    fn cmp(&mut self, what: &str, rec: &Json, mine: &Json) {
        self.checks += 1;
        if let Some(d) = diff(rec, mine, "") {
            if self.bad.len() < 40 {
                self.bad.push(format!("{what}: {d}"));
            } else {
                self.bad.push(String::new());
            }
        }
    }
}

#[test]
fn builder_l3() {
    let f = fixture("builder_l3.json.gz");
    let mut t = Tally::default();
    let stack_tab: Vec<(String, f64)> = f
        .get("stack")
        .obj()
        .iter()
        .map(|(k, v)| (k.clone(), v.num().unwrap_or(0.0)))
        .collect();
    let stack = |it: &str| stack_tab.iter().find(|e| e.0 == it).map_or(0.0, |e| e.1);

    // ---- plans
    let mut plans: Vec<Option<Plan>> = Vec::new();
    for (i, case) in f.get("plans").items().iter().enumerate() {
        let spec = case.get("spec");
        let what = format!("plan {i} {}", js_str(spec.get("name")));
        match build_plan(spec) {
            Ok(p) => {
                t.cmp(&what, case.get("plan"), &summary(&p));
                plans.push(Some(p));
            }
            Err(e) => {
                t.cmp(&what, case.get("err"), &s(&e));
                plans.push(None);
            }
        }
    }

    // ---- the walks
    for (i, wk) in f.get("walks").items().iter().enumerate() {
        let Some(p) = plans
            .get(wk.get("plan").num().unwrap_or(0.0) as usize)
            .and_then(|p| p.as_ref())
        else {
            t.cmp(&format!("walk {i}"), &s("plan"), &s("missing"));
            continue;
        };
        let cs = wk.get("costsim").bool().unwrap_or(false);
        let mut trace: Vec<Call> = Vec::new();
        let res = if cs {
            let r = costsim::simulate(p, None, 8, Some(&mut trace));
            o(vec![
                ("time", n(r.time)),
                ("span", n(r.span)),
                ("temps", n(r.temps)),
                ("stations", ni(r.stations as i64)),
                ("placed", ni(r.placed as i64)),
                ("failed", ni(r.failed as i64)),
                ("climb", n(r.climb)),
                ("seeds", ni(r.seeds as i64)),
                ("perZone", a(r.per_zone.iter().map(|&v| n(v)).collect())),
            ])
        } else {
            let o0 = p.origin;
            let mut w = VWorld::new(o0[1] - 1, false);
            let r = costsim::simulate_on(
                p,
                &mut w,
                None,
                8,
                [o0[0], o0[1], o0[2] - 4],
                false,
                Some(&mut trace),
            );
            o(vec![
                ("placed", ni(r.placed as i64)),
                ("stations", ni(r.stations as i64)),
                ("failed", ni(r.failed as i64)),
            ])
        };
        let rec = wk.get("trace").items();
        t.checks += 1;
        if rec.len() != trace.len() {
            t.bad.push(format!(
                "walk {i}: {} station calls, rust {}",
                rec.len(),
                trace.len()
            ));
        }
        for (k, (r, m)) in rec.iter().zip(&trace).enumerate() {
            let mine = o(vec![
                ("from", p3(m.from)),
                ("todo", a(m.todo.iter().map(|&v| ni(v as i64)).collect())),
                ("got", station_out(&m.got)),
            ]);
            let before = t.bad.len();
            t.cmp(&format!("walk {i} call {k}"), r, &mine);
            if t.bad.len() > before {
                break;
            }
        }
        t.cmp(&format!("walk {i} result"), wk.get("res"), &res);
    }

    // ---- chooseStation, direct
    for (i, sc) in f.get("stations").items().iter().enumerate() {
        let Some(p) = plans
            .get(sc.get("plan").num().unwrap_or(0.0) as usize)
            .and_then(|p| p.as_ref())
        else {
            continue;
        };
        let mut w = world_of(sc.get("world"));
        let late = sc.get("lateOk").bool();
        let todo: Vec<usize> = sc
            .get("todo")
            .items()
            .iter()
            .map(|v| v.num().unwrap_or(0.0) as usize)
            .collect();
        let from = c3(sc.get("from"));
        let avoid: Vec<[f64; 3]> = sc
            .get("avoid")
            .items()
            .iter()
            .map(|v| {
                [
                    v.at(0).num().unwrap_or(0.0),
                    v.at(1).num().unwrap_or(0.0),
                    v.at(2).num().unwrap_or(0.0),
                ]
            })
            .collect();
        let skip: HashSet<P3> = sc
            .get("skip")
            .items()
            .iter()
            .filter_map(|v| v.str().and_then(Key::parse).map(|k| k.p))
            .collect();
        let rk = sc.get("reachK").num().map(|v| v as u32);
        let reach = rk.map(reach_hash);
        let ok = |w: &mut dyn View, c: &Cell, l: &HashSet<Key>| gate::ready_local(p, c, w, l);
        let first = |w: &mut dyn View, c: &Cell| gate::cell_ready(p, late, c, w);
        let reach_dyn: Option<&dyn Fn(P3) -> bool> =
            reach.as_ref().map(|r| r as &dyn Fn(P3) -> bool);
        let mut dg = Diag::default();
        let got = {
            let mut view = SView::new(&mut w, &p.cell_set);
            let ch = Choose {
                from: Some(from),
                avoid,
                skip,
                ok: Some(&ok),
                first: Some(&first),
                reach: reach_dyn,
                diag: true,
                ..Choose::default()
            };
            stations::choose_station(&mut view, p, &todo, &ch, &mut dg)
        };
        t.cmp(&format!("station {i}"), sc.get("got"), &station_out(&got));
        let dgj = Json::Obj(
            dg.entries()
                .into_iter()
                .map(|(k, v)| (k.to_string(), ni(v as i64)))
                .collect(),
        );
        t.cmp(&format!("station {i} diag"), sc.get("diag"), &dgj);
        let ready: Vec<Json> = todo
            .iter()
            .map(|&c| b(gate::cell_ready(p, late, &p.cells[c], &mut w)))
            .collect();
        t.cmp(&format!("station {i} ready"), sc.get("ready"), &a(ready));
        let rt: Vec<Json> = todo
            .iter()
            .map(|&c| n(stations::reach_to(from, p.cells[c].p)))
            .collect();
        t.cmp(&format!("station {i} reachTo"), sc.get("reachTo"), &a(rt));
    }

    // ---- gates
    for (i, g) in f.get("gates").items().iter().enumerate() {
        let Some(p) = plans
            .get(g.get("plan").num().unwrap_or(0.0) as usize)
            .and_then(|p| p.as_ref())
        else {
            continue;
        };
        let led = Led {
            st: g
                .get("states")
                .items()
                .iter()
                .map(|v| v.num().unwrap_or(0.0) as u8)
                .collect(),
            att: g
                .get("attempts")
                .items()
                .iter()
                .map(|v| v.num().unwrap_or(0.0) as u32)
                .collect(),
            bots: g
                .get("bots")
                .items()
                .iter()
                .map(|v| {
                    (
                        js_str(v.at(0)),
                        v.at(1).bool().unwrap_or(false),
                        v.at(2).num().unwrap_or(0.0),
                    )
                })
                .collect(),
        };
        let mut crew = Crew {
            late_ok: Some(false),
            last_progress: g.get("lastProgress").num().unwrap_or(0.0),
            late_at: g.get("lateAt").num().unwrap_or(0.0),
            ..Crew::default()
        };
        let mut world = if g.get("world").is_null() {
            None
        } else {
            Some(world_of(g.get("world")))
        };
        let mut gs = Vec::new();
        let mut rec_gs = Vec::new();
        for c in g.get("calls").items() {
            let now = c.get("now").num().unwrap_or(0.0);
            let op = c.get("op");
            match op.at(0).str() {
                Some("work") => posts::working(
                    p,
                    &mut crew.posts,
                    &js_str(op.at(1)),
                    op.at(2).num().unwrap_or(0.0) as usize,
                ),
                Some("rest") => posts::resting(&mut crew.posts, &js_str(op.at(1))),
                _ => {}
            }
            let id = c.get("id").str().map(|v| v.to_string());
            let pos = [
                c.get("pos").at(0).num().unwrap_or(0.0),
                c.get("pos").at(1).num().unwrap_or(0.0),
            ];
            let u = c.get("u").num().unwrap_or(0.0) as usize;
            let wv = world.as_mut().map(|w| w as &mut dyn View);
            let r = gate::gate_of(
                p,
                &mut crew,
                &led,
                u,
                id.as_deref(),
                id.as_ref().map(|_| pos),
                wv,
                now,
            );
            gs.push(a(vec![b(r), crew.late_ok.map_or(Json::Null, b)]));
            rec_gs.push(a(vec![c.get("g").clone(), c.get("lateOk").clone()]));
        }
        t.cmp(&format!("gates {i}"), &a(rec_gs), &a(gs));
        let mut of: Vec<(String, i64)> =
            crew.posts.of.iter().map(|(k, v)| (k.clone(), *v)).collect();
        of.sort();
        let mut own: Vec<(String, f64)> = crew
            .posts
            .own_at
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        own.sort_by(|x, y| x.0.cmp(&y.0));
        let post = o(vec![
            (
                "owner",
                a((0..p.zones_n)
                    .map(|z| {
                        crew.posts
                            .owner
                            .get(z)
                            .cloned()
                            .flatten()
                            .map_or(Json::Null, |v| s(&v))
                    })
                    .collect()),
            ),
            (
                "of",
                a(of.iter().map(|(k, v)| a(vec![s(k), ni(*v)])).collect()),
            ),
            (
                "ownAt",
                a(own.iter().map(|(k, v)| a(vec![s(k), n(*v)])).collect()),
            ),
        ]);
        t.cmp(&format!("gates {i} posts"), g.get("post"), &post);
        let first = a(crew
            .first
            .iter()
            .map(|v| v.map_or(Json::Null, |x| ni(x as i64)))
            .collect());
        t.cmp(&format!("gates {i} first"), g.get("first"), &first);
        let cands: Vec<usize> = g
            .get("cands")
            .items()
            .iter()
            .map(|v| v.num().unwrap_or(0.0) as usize)
            .collect();
        for (k, od) in g.get("orders").items().iter().enumerate() {
            let pos = [
                od.get("pos").at(0).num().unwrap_or(0.0),
                od.get("pos").at(1).num().unwrap_or(0.0),
            ];
            let now = od.get("now").num().unwrap_or(0.0);
            let r = posts::order(
                p,
                &mut crew.posts,
                &led,
                &cands,
                pos,
                &js_str(od.get("id")),
                now,
            );
            t.cmp(
                &format!("gates {i} order {k}"),
                od.get("order"),
                &a(r.iter().map(|&v| ni(v as i64)).collect()),
            );
        }
    }

    // ---- supply
    for (i, sp) in f.get("supply").items().iter().enumerate() {
        let Some(p) = plans
            .get(sp.get("plan").num().unwrap_or(0.0) as usize)
            .and_then(|p| p.as_ref())
        else {
            continue;
        };
        let mut w = world_of(sp.get("world"));
        let names: Vec<Option<(String, f64)>> = sp
            .get("slots")
            .items()
            .iter()
            .map(|v| {
                if v.is_null() {
                    None
                } else {
                    Some((js_str(v.at(0)), v.at(1).num().unwrap_or(0.0)))
                }
            })
            .collect();
        let pack = Pack {
            slots: names
                .iter()
                .map(|e| e.as_ref().map(|(n0, c)| (n0.as_str(), *c)))
                .collect(),
            stack: &stack,
        };
        let u = sp.get("unit").num().unwrap_or(0.0) as usize;
        let un = plan::needs_of(p.unit_cells(u), Some(&mut w));
        t.cmp(
            &format!("supply {i} unitNeed"),
            sp.get("unitNeed"),
            &counts(&un),
        );
        t.cmp(
            &format!("supply {i} needsAll"),
            sp.get("needsAll"),
            &counts(&plan::needs_of(p.unit_cells(u), None)),
        );
        let left = supply::remaining(p, &mut w);
        t.cmp(
            &format!("supply {i} remaining"),
            sp.get("remaining"),
            &counts(&left),
        );
        let bt = supply::batch(Some(&pack), p, u, &mut w, &un);
        t.cmp(&format!("supply {i} batch"), sp.get("batch"), &counts(&bt));
        let wo = sp.get("wo");
        let wo = WishOpts {
            reserve: wo.get("reserve").num().unwrap_or(10.0),
            max_stacks: wo.get("maxStacks").num().unwrap_or(2.0),
            share: wo.get("share").num().unwrap_or(3.0),
            topup: wo.get("topup").bool().unwrap_or(true),
        };
        t.cmp(
            &format!("supply {i} wishes"),
            sp.get("wishes"),
            &counts(&supply::wishes(&pack, &un, &left, wo)),
        );
        t.cmp(
            &format!("supply {i} surplus"),
            sp.get("surplus"),
            &counts(&supply::surplus(&pack, p, &un)),
        );
        t.cmp(
            &format!("supply {i} slotsOf"),
            sp.get("slotsOf"),
            &n(supply::slots_of(&pack, &left)),
        );
        t.cmp(
            &format!("supply {i} empty"),
            sp.get("empty"),
            &ni(pack.empty_slots() as i64),
        );
        let _ = counts_of(sp.get("unitNeed"));
    }

    // ---- diffs
    for (i, d) in f.get("diffs").items().iter().enumerate() {
        let Some(p) = plans
            .get(d.get("plan").num().unwrap_or(0.0) as usize)
            .and_then(|p| p.as_ref())
        else {
            continue;
        };
        let mut w = world_of(d.get("world"));
        let df = plan::diff_build(p, &mut w);
        t.cmp(
            &format!("diff {i}"),
            d.get("diff"),
            &a(df.iter().map(|&v| ni(v as i64)).collect()),
        );
        let ex = plan::extras_of(p, &mut w);
        let exj = a(ex
            .iter()
            .map(|(q, nm)| {
                a(vec![
                    ni(q[0] as i64),
                    ni(q[1] as i64),
                    ni(q[2] as i64),
                    s(nm),
                ])
            })
            .collect());
        t.cmp(&format!("extras {i}"), d.get("extras"), &exj);
    }

    let bad: Vec<&String> = t.bad.iter().filter(|b| !b.is_empty()).collect();
    eprintln!("builder L3: {} checks, {} differ", t.checks, t.bad.len());
    assert!(
        t.bad.is_empty(),
        "builder L3: {} of {} checks differ:\n{}",
        t.bad.len(),
        t.checks,
        bad.iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}
