//! L3 parity of the shared registries and the crew planner's facts with the JS originals (docs/proposed/bot-rust/work-data.md): every result of
//! the generated operation sequences of scripts/bot/work_fixtures.js (`--only registries`) recomputed in Rust and compared exactly.
#![allow(clippy::type_complexity)]

mod work_common;
use work_common::*;

use aipbot::build::facts::{BotFacts, CrewRules, Depot, JobFacts, MoverFacts};
use aipbot::build::ledger::{self, Cell, Entry, Mark, State, TempLedger};
use aipbot::build::target::Target;
use aipbot::data::Registry;
use aipbot::proto::json::Json;
use aipbot::work::jobs::litematic as L;
use aipbot::work::js::num_str;
use aipbot::work::nbtfile::js_entries;
use aipbot::work::sites::{self as SI, From, SiteSpec, Sites};
use aipbot::work::tempblocks::{self as TB, TempBlocks};
use aipbot::work::temps::{self, AddSpec, Other, Temps};
use aipbot::work::values;
use aipbot::work::world::enderstorage::{self as ES, ColourArg};
use aipcore::world::{NoRules, Rules, World};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

fn clock() -> (Arc<Mutex<f64>>, ledger::Clock) {
    let t = Arc::new(Mutex::new(1000.0));
    let c = t.clone();
    (t, Arc::new(move || *c.lock().unwrap()))
}
fn i(j: &Json) -> i32 {
    j.num().expect("number") as i32
}
fn cell(j: &Json, k: usize) -> Cell {
    (i(j.at(k)), i(j.at(k + 1)), i(j.at(k + 2)))
}
fn counts_json(c: &[(String, f64)]) -> Json {
    Json::Obj(
        js_entries(c)
            .into_iter()
            .map(|(k, v)| (k.to_string(), jn(*v)))
            .collect(),
    )
}
fn opt_s(v: &Option<String>) -> String {
    v.clone().unwrap_or_else(|| "~".into())
}
fn opt_a(v: &Option<std::sync::Arc<str>>) -> String {
    v.as_ref()
        .map(|x| x.to_string())
        .unwrap_or_else(|| "~".into())
}
fn mark(m: &Option<Mark>) -> String {
    m.as_ref()
        .map(|m| format!("{}/{}", num_str(m.at), m.why))
        .unwrap_or_else(|| "~".into())
}
fn ent(e: Option<&Entry>) -> String {
    let Some(e) = e else { return "null".into() };
    let fails = js_entries(&e.fails)
        .into_iter()
        .map(|(k, v)| format!("{k}={}", num_str(*v)))
        .collect::<Vec<_>>()
        .join(";");
    [
        e.k(),
        e.item.to_string(),
        e.how.to_string(),
        e.by.to_string(),
        e.step.to_string(),
        e.state.name().into(),
        num_str(e.at),
        num_str(e.seen_at),
        mark(&e.released),
        mark(&e.orphan),
        opt_a(&e.keep),
        fails,
        opt_a(&e.last_fail),
        (e.refused as u8).to_string(),
        e.ended_at.map(num_str).unwrap_or_else(|| "~".into()),
        opt_a(&e.into),
    ]
    .join("|")
}
fn bot_n(b: &(Option<String>, f64)) -> Json {
    obj(vec![
        ("bot", b.0.clone().map(Json::Str).unwrap_or(Json::Null)),
        ("n", jn(b.1)),
    ])
}

#[test]
fn ledger_sequences_equal_js() {
    let f = fixture("work_registries.json.gz");
    let mut bad = Vec::new();
    for (run, ops) in f.get("ledger").items().iter().enumerate() {
        let (t, c) = clock();
        let mut l = TempLedger::new(c);
        for (step, row) in ops.items().iter().enumerate() {
            let (op, want) = (row.at(0), row.at(1));
            let name = s(op.at(0));
            let got: Json = match name.as_str() {
                "tick" => {
                    *t.lock().unwrap() += op.at(1).num().unwrap();
                    Json::Null
                }
                "begin" => Json::Str(l.begin(&s(op.at(1)), &s(op.at(2)))),
                "intend" => Json::Str(ent(Some(l.intend(
                    cell(op, 1),
                    &s(op.at(4)),
                    &s(op.at(5)),
                    &s(op.at(6)),
                )))),
                "observe" => Json::Str(ent(l.observe(cell(op, 1), &s(op.at(4))).as_ref())),
                "check" => Json::Str(ent(l.check(cell(op, 1), &s(op.at(4))).as_ref())),
                "removed" => Json::Str(ent(l.removed(cell(op, 1)).as_ref())),
                "fail" => Json::Str(ent(l.fail(cell(op, 1), &s(op.at(4))))),
                "release" => {
                    let even = |e: &Entry| e.c.1 % 2 == 0;
                    let stay: Option<&dyn Fn(&Entry) -> bool> = if s(op.at(2)) == "even" {
                        Some(&even)
                    } else {
                        None
                    };
                    Json::Str(
                        l.release(&s(op.at(1)), stay, &s(op.at(3)))
                            .iter()
                            .map(|e| e.k())
                            .collect::<Vec<_>>()
                            .join(";"),
                    )
                }
                "orphan" => Json::Str(
                    l.orphan(&s(op.at(1)), &s(op.at(2)))
                        .iter()
                        .map(|e| e.k())
                        .collect::<Vec<_>>()
                        .join(";"),
                ),
                "keep" => Json::Str(ent(l.keep(cell(op, 1), &s(op.at(4))))),
                "sample" => {
                    let f = if op.at(2).is_null() {
                        None
                    } else {
                        Some(cell(op.at(2), 0))
                    };
                    let n = l.sample(&s(op.at(1)), f);
                    Json::Str(format!("{n}|{}", l.last_loose.join(";")))
                }
                "status" => {
                    let st = l.status(op.at(1).bool() == Some(true));
                    let mut nn = vec![
                        ("intended", jn(st.n.intended)),
                        ("placed", jn(st.n.placed)),
                        ("never", jn(st.n.never)),
                        ("removed", jn(st.n.removed)),
                        ("replaced", jn(st.n.replaced)),
                        ("released", jn(st.n.released)),
                        ("orphaned", jn(st.n.orphaned)),
                        ("kept", jn(st.n.kept)),
                        ("failed", counts_json(&st.n.failed)),
                    ];
                    if let Some(r) = st.n.restored {
                        nn.push(("restored", jn(r)));
                    }
                    let j = Json::Arr(vec![
                        jn(st.in_place as f64),
                        jn(st.pending as f64),
                        jn(st.due as f64),
                        jn(st.kept as f64),
                        bot_n(&st.loose),
                        bot_n(&st.loose_ever),
                        jn(st.loose_over2s),
                        counts_json(&st.loose_how),
                        bot_n(&st.peak),
                        bot_n(&st.peak_ever),
                        jn(st.over2),
                        obj(nn),
                        counts_json(&st.by_how),
                    ]);
                    let w = Json::parse(&s(want)).unwrap();
                    check(
                        &mut bad,
                        &format!("ledger run {run} step {step} status"),
                        &j,
                        &w,
                    );
                    continue;
                }
                "classify" => {
                    let (c, w) = l.classify(cell(op, 1));
                    Json::Str(format!("{c}|{w}"))
                }
                "table" => {
                    let cells: Vec<Cell> = op.at(1).items().iter().map(|c| cell(c, 0)).collect();
                    let (t5, why) = l.table(&cells);
                    let j = obj(vec![
                        ("total", jn(t5[0] as f64)),
                        ("a", jn(t5[1] as f64)),
                        ("b", jn(t5[2] as f64)),
                        ("c", jn(t5[3] as f64)),
                        ("d", jn(t5[4] as f64)),
                        ("why", counts_json(&why)),
                    ]);
                    check(
                        &mut bad,
                        &format!("ledger run {run} step {step} table"),
                        &j,
                        &Json::parse(&s(want)).unwrap(),
                    );
                    continue;
                }
                "query" => {
                    let (by, c) = (s(op.at(1)), cell(op, 2));
                    let due = l.get(c).is_some_and(TempLedger::due);
                    Json::Str(format!(
                        "{}|{}|{}|{}|{}|{}|{}",
                        l.in_place(&by),
                        l.has(c) as u8,
                        l.size(),
                        l.of(&by).len(),
                        due as u8,
                        l.step_of(&by),
                        l.list(|e| e.state == State::Pending).len()
                    ))
                }
                o => panic!("unknown op {o}"),
            };
            if !matches!(got, Json::Null) || !want.is_null() {
                let w = if want.is_null() {
                    Json::Null
                } else {
                    Json::Str(s(want))
                };
                check(
                    &mut bad,
                    &format!("ledger run {run} step {step} {op}"),
                    &got,
                    &w,
                );
            }
        }
    }
    report("ledger", &bad);
}

fn rec_c(r: Option<&temps::Rec>) -> String {
    let Some(r) = r else { return "null".into() };
    [
        r.dim.to_string(),
        r.x.to_string(),
        r.y.to_string(),
        r.z.to_string(),
        opt_a(&r.item),
        r.kind.to_string(),
        opt_a(&r.by),
        opt_a(&r.job),
        num_str(r.at),
        opt_a(&r.claim_by),
        if r.claim_by.is_some() {
            num_str(r.claim_until)
        } else {
            "~".into()
        },
    ]
    .join("|")
}
fn str_or_null(j: &Json) -> Option<String> {
    j.str().map(str::to_string)
}
fn add_spec(e: &Json) -> AddSpec {
    AddSpec {
        dim: str_or_null(e.get("dim")),
        x: e.get("x").num().unwrap_or(f64::NAN),
        y: e.get("y").num().unwrap_or(f64::NAN),
        z: e.get("z").num().unwrap_or(f64::NAN),
        item: str_or_null(e.get("item")),
        kind: str_or_null(e.get("kind")),
        by: str_or_null(e.get("by")),
        job: str_or_null(e.get("job")),
        at: e.get("at").num(),
    }
}
fn temps_json(v: &[temps::Rec]) -> Json {
    Json::Arr(
        v.iter()
            .map(|r| {
                obj(vec![
                    ("dim", Json::Str(r.dim.to_string())),
                    ("x", jn(r.x as f64)),
                    ("y", jn(r.y as f64)),
                    ("z", jn(r.z as f64)),
                    (
                        "item",
                        r.item
                            .as_ref()
                            .map(|v| Json::Str(v.to_string()))
                            .unwrap_or(Json::Null),
                    ),
                    ("kind", Json::Str(r.kind.to_string())),
                    (
                        "by",
                        r.by.as_ref()
                            .map(|v| Json::Str(v.to_string()))
                            .unwrap_or(Json::Null),
                    ),
                    (
                        "job",
                        r.job
                            .as_ref()
                            .map(|v| Json::Str(v.to_string()))
                            .unwrap_or(Json::Null),
                    ),
                    ("at", jn(r.at)),
                ])
            })
            .collect(),
    )
}

#[test]
fn temps_registry_sequences_equal_js() {
    let f = fixture("work_registries.json.gz");
    let mut bad = Vec::new();
    for (run, ops) in f.get("temps").items().iter().enumerate() {
        let (t, c) = clock();
        let alive: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(
            ["A", "B", "C"].iter().map(|s| s.to_string()).collect(),
        ));
        let others: Arc<Mutex<Vec<Other>>> = Arc::new(Mutex::new(Vec::new()));
        let mut tm = Temps::new(c.clone());
        let (a2, o2) = (alive.clone(), others.clone());
        tm.attach(
            Some(Arc::new(move |n: &str| a2.lock().unwrap().contains(n))),
            Some(Arc::new(move || o2.lock().unwrap().clone())),
        );
        for (step, row) in ops.items().iter().enumerate() {
            let (op, want) = (row.at(0), row.at(1));
            let label = format!("temps run {run} step {step} {op}");
            let got: Option<Json> = match s(op.at(0)).as_str() {
                "tick" => {
                    *t.lock().unwrap() += op.at(1).num().unwrap();
                    None
                }
                "alive" => {
                    *alive.lock().unwrap() = op.at(1).items().iter().map(s).collect();
                    None
                }
                "others" => {
                    *others.lock().unwrap() = op
                        .at(1)
                        .items()
                        .iter()
                        .map(|o| Other {
                            name: s(o.get("name")),
                            x: o.get("x").num().unwrap(),
                            y: o.get("y").num().unwrap(),
                            z: o.get("z").num().unwrap(),
                        })
                        .collect();
                    None
                }
                "add" => Some(Json::Str(rec_c(tm.add(&add_spec(op.at(1)))))),
                "remove" => Some(jn(tm.remove(&s(op.at(1)), cell(op, 2)) as u8 as f64)),
                "get" => {
                    let (d, c) = (s(op.at(1)), cell(op, 2));
                    Some(Json::Str(format!(
                        "{}|{}|{}",
                        rec_c(tm.get(&d, c)),
                        tm.has(&d, c) as u8,
                        tm.size()
                    )))
                }
                "counts" => {
                    check(
                        &mut bad,
                        &label,
                        &counts_json(&tm.counts()),
                        &Json::parse(&s(want)).unwrap(),
                    );
                    None
                }
                "toJSON" => {
                    check(
                        &mut bad,
                        &label,
                        &temps_json(&tm.to_json()),
                        &Json::parse(&s(want)).unwrap(),
                    );
                    None
                }
                "sample" => {
                    let o = tm.sample(op.at(1).num().unwrap()).clone();
                    let j = obj(vec![
                        ("seconds", jn(o.seconds)),
                        ("samples", jn(o.samples)),
                        ("by", counts_json(&o.by)),
                        ("how", counts_json(&o.how)),
                        ("cellBound", jn(o.cell_bound)),
                    ]);
                    check(&mut bad, &label, &j, &Json::parse(&s(want)).unwrap());
                    None
                }
                "claim" => Some(jn(tm.claim(
                    &s(op.at(1)),
                    cell(op, 2),
                    &s(op.at(5)),
                    op.at(6).num().unwrap(),
                ) as u8 as f64)),
                "view" => {
                    let (b, d) = (
                        s(op.at(1)),
                        aipbot::work::fixtures::dim_of(Some(&s(op.at(2)))),
                    );
                    let p = op.at(3);
                    let pos = [
                        p.at(0).num().unwrap(),
                        p.at(1).num().unwrap(),
                        p.at(2).num().unwrap(),
                    ];
                    let v = tm.view_list(&b, &d, Some(pos));
                    let keys = v
                        .iter()
                        .map(|r| format!("{},{},{}", r.x, r.y, r.z))
                        .collect::<Vec<_>>()
                        .join(";");
                    let mc: String = tm
                        .list(|_| true)
                        .iter()
                        .map(|r| if tm.may_clean(&b, r) { '1' } else { '0' })
                        .collect();
                    Some(Json::Str(format!("{}|{keys}|{mc}", v.len())))
                }
                "vop" => {
                    let (b, d, what, key) = (
                        s(op.at(1)),
                        aipbot::work::fixtures::dim_of(Some(&s(op.at(2)))),
                        s(op.at(3)),
                        s(op.at(4)),
                    );
                    let c = cell(op, 5);
                    Some(jn(match what.as_str() {
                        "set" => {
                            tm.view_set(&b, &d, c.0, c.1, c.2, Some("dirt"));
                            1.0
                        }
                        "delete" => tm.view_delete(&d, &key) as u8 as f64,
                        _ => tm.view_has(&d, &key) as u8 as f64,
                    }))
                }
                "clean" => {
                    let b = s(op.at(1));
                    let f0 = cell(op.at(2), 0);
                    let bx = op.at(3);
                    let boxed = if bx.is_null() {
                        None
                    } else {
                        Some([
                            i(bx.get("x0")),
                            i(bx.get("x1")),
                            i(bx.get("z0")),
                            i(bx.get("z1")),
                            i(bx.get("top")),
                            i(bx.get("bottom")),
                        ])
                    };
                    let radius = op.at(4).num().filter(|r| *r != 0.0).unwrap_or(12.0);
                    let kinds: Vec<String> = if op.at(6).is_null() {
                        temps::KINDS.iter().map(|k| k.to_string()).collect()
                    } else {
                        op.at(6).items().iter().map(s).collect()
                    };
                    let kr: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
                    let q = temps::CleanQuery {
                        kinds: &kr,
                        boxed,
                        radius,
                        reach: op.at(5).bool() == Some(true),
                    };
                    let list = temps::clean_candidates(&tm, &b, "overworld", f0, &q);
                    Some(Json::Str(
                        list.iter()
                            .map(|r| format!("{},{},{}", r.x, r.y, r.z))
                            .collect::<Vec<_>>()
                            .join(";"),
                    ))
                }
                "load" => {
                    let list: Vec<AddSpec> = op.at(1).items().iter().map(add_spec).collect();
                    let mut u = Temps::new(c.clone());
                    u.load(&list);
                    check(
                        &mut bad,
                        &label,
                        &temps_json(&u.to_json()),
                        &Json::parse(&s(want)).unwrap(),
                    );
                    None
                }
                o => panic!("unknown op {o}"),
            };
            if let Some(g) = got {
                check(&mut bad, &label, &g, want);
            }
        }
    }
    for row in f.get("hnb").items() {
        let m = row.at(0);
        let k = |x: i32, y: i32, z: i32| {
            m.get(&format!("{x},{y},{z}"))
                .str()
                .unwrap_or("air")
                .to_string()
        };
        let got = temps::holds_nothing_back(&k, (0, 0, 0)) as u8 as f64;
        check(
            &mut bad,
            &format!("holdsNothingBack {m}"),
            &jn(got),
            row.at(1),
        );
    }
    report("temps", &bad);
}

#[test]
fn tempblocks_equal_js() {
    let f = fixture("work_registries.json.gz");
    let reg = Registry::vanilla();
    let mut bad = Vec::new();
    let policy: Vec<(String, f64)> = vec![("oak_planks".into(), 3.0), ("iron_ore".into(), 9.0)];
    let vo = |n: &str| values::value_of(n, &policy);
    for mode in f.get("tempblocks").items() {
        let env = s(mode.at(0));
        let mut tb = TempBlocks::from_env(if env.is_empty() { None } else { Some(&env) });
        for row in mode.at(1).items() {
            let what = s(row.at(0));
            let label = format!("tempblocks [{env}] {row}");
            match what.as_str() {
                "isTemp" => {
                    let n = s(row.at(1));
                    let g = format!(
                        "{}{}{}",
                        tb.is_temp(&n, None, None) as u8,
                        tb.is_temp(&n, Some(&reg), None) as u8,
                        tb.is_temp(&n, Some(&reg), Some(&vo)) as u8
                    );
                    check(&mut bad, &label, &Json::Str(g), row.at(2));
                }
                "order" => {
                    let held: Vec<(String, f64)> = row
                        .at(1)
                        .items()
                        .iter()
                        .map(|h| (s(h.get("name")), h.get("count").num().unwrap()))
                        .collect();
                    let min = row.at(2).num().unwrap_or(0.0);
                    let hand = row.at(3).bool() == Some(true);
                    let r = if row.at(4).bool() == Some(true) {
                        Some(&reg)
                    } else {
                        None
                    };
                    let v: Option<&dyn Fn(&str) -> f64> =
                        if r.is_some() { Some(&vo) } else { None };
                    let order = tb.order(&held, r, hand, v).join(",");
                    let choose = tb
                        .choose(&held, r, min, hand, v)
                        .unwrap_or_else(|| "~".into());
                    let mut m: Vec<(String, f64)> = Vec::new();
                    for (n, c) in &held {
                        match m.iter_mut().find(|e| e.0 == *n) {
                            Some(e) => e.1 += c,
                            None => m.push((n.clone(), *c)),
                        }
                    }
                    let res = tb.reserve(&m, row.at(8).num().unwrap(), r, v);
                    let rj = Json::Arr(
                        res.iter()
                            .map(|(k, c)| Json::Arr(vec![Json::Str(k.clone()), jn(*c)]))
                            .collect(),
                    );
                    check(
                        &mut bad,
                        &format!("{label} order"),
                        &Json::Str(order),
                        row.at(5),
                    );
                    check(
                        &mut bad,
                        &format!("{label} choose"),
                        &Json::Str(choose),
                        row.at(6),
                    );
                    check(
                        &mut bad,
                        &format!("{label} reserve"),
                        &rj,
                        &Json::parse(&s(row.at(7))).unwrap(),
                    );
                }
                "setExtra" => {
                    let r = tb.set_extra_str("stone, minecraft:dirt,stone").unwrap();
                    let j = Json::Arr(r.into_iter().map(Json::Str).collect());
                    check(&mut bad, &label, &j, &Json::parse(&s(row.at(1))).unwrap());
                    check(
                        &mut bad,
                        &label,
                        &Json::Str(tb.preferred().into()),
                        row.at(2),
                    );
                    check(&mut bad, &label, &Json::Str(tb.only().join(",")), row.at(3));
                    check(&mut bad, &label, &Json::Str(tb.base().join(",")), row.at(4));
                }
                "setExtraBad" => check(
                    &mut bad,
                    &label,
                    &Json::Str(tb.set_extra_str("Bad").err().unwrap_or_default()),
                    row.at(1),
                ),
                "setExtraMany" => check(
                    &mut bad,
                    &label,
                    &Json::Str(tb.set_extra_str("a,b,c,d,e,f").err().unwrap_or_default()),
                    row.at(1),
                ),
                "afterSet" => {
                    check(
                        &mut bad,
                        &label,
                        &jn(tb.is_temp("stone", None, None) as u8 as f64),
                        row.at(1),
                    );
                    check(
                        &mut bad,
                        &label,
                        &jn(tb.is_temp("pumpkin", None, None) as u8 as f64),
                        row.at(2),
                    );
                    let o = tb
                        .order(
                            &[("cobblestone".into(), 9.0), ("stone".into(), 3.0)],
                            None,
                            false,
                            None,
                        )
                        .join(",");
                    check(&mut bad, &label, &Json::Str(o), row.at(3));
                }
                "freeHeld" => {
                    let items: Vec<(String, f64)> = vec![
                        ("dirt".into(), 30.0),
                        ("minecraft:dirt".into(), 5.0),
                        ("stone".into(), 3.0),
                        ("oak_planks".into(), 10.0),
                    ];
                    let reserve: Vec<(String, f64)> =
                        vec![("dirt".into(), 10.0), ("oak_planks".into(), 12.0)];
                    let r = TB::free_held(&items, &reserve);
                    let j = Json::Arr(
                        r.iter()
                            .map(|(n, c)| {
                                obj(vec![("name", Json::Str(n.clone())), ("count", jn(*c))])
                            })
                            .collect(),
                    );
                    check(&mut bad, &label, &j, &Json::parse(&s(row.at(1))).unwrap());
                }
                o => panic!("unknown {o}"),
            }
        }
    }
    report("tempblocks", &bad);
}

fn colour_arg(j: &Json) -> ColourArg {
    match j.num() {
        Some(n) => ColourArg::Index(n),
        None => ColourArg::Name(s(j)),
    }
}
fn site_spec(j: &Json) -> SiteSpec {
    let st = |k: &str| match j.get(k) {
        Json::Null => None,
        v => Some(s(v)),
    };
    SiteSpec {
        name: st("name"),
        x: j.get("x").num(),
        y: j.get("y").num(),
        z: j.get("z").num(),
        purpose: st("purpose"),
        tags: if j.has("tags") {
            Some(j.get("tags").items().iter().map(s).collect())
        } else {
            None
        },
        dim: st("dim"),
        twin: st("twin"),
        leads: st("leads"),
        ender: if j.has("ender") {
            let e = j.get("ender");
            Some((
                colour_arg(e.get("left")),
                colour_arg(e.get("middle")),
                colour_arg(e.get("right")),
                e.get("owner").str().map(str::to_string),
            ))
        } else {
            None
        },
        label: st("label"),
        via: st("via"),
    }
}
fn sc(s: Option<&SI::Site>) -> String {
    let Some(s) = s else { return "null".into() };
    [
        s.name.clone(),
        s.x.to_string(),
        s.y.to_string(),
        s.z.to_string(),
        s.purpose.clone(),
        opt_s(&s.label),
        opt_s(&s.via),
        s.ender
            .as_ref()
            .map(|e| {
                format!(
                    "{}/{}/{}/{}",
                    e.left,
                    e.middle,
                    e.right,
                    e.owner.clone().unwrap_or_else(|| "~".into())
                )
            })
            .unwrap_or_else(|| "~".into()),
        opt_s(&s.dim),
        opt_s(&s.twin),
        opt_s(&s.leads),
        opt_s(&s.linked),
    ]
    .join("|")
}
fn from_of(j: &Json) -> Option<From> {
    if j.is_null() {
        return None;
    }
    Some(From {
        x: j.get("x").num().unwrap(),
        z: j.get("z").num().unwrap(),
        dim: j.get("dim").str().map(str::to_string),
    })
}

#[test]
fn sites_sequences_equal_js() {
    let f = fixture("work_registries.json.gz");
    let mut bad = Vec::new();
    for (run, ops) in f.get("sites").items().iter().enumerate() {
        let first = &ops.items()[0];
        let stored: Vec<SiteSpec> = first.at(1).items().iter().map(site_spec).collect();
        let mut st = Sites::new(&stored);
        let mig = Json::Arr(
            st.migrated
                .iter()
                .map(|(n, was, now)| {
                    obj(vec![
                        ("name", Json::Str(n.clone())),
                        (
                            "was",
                            Json::Arr(was.iter().map(|w| Json::Str(w.clone())).collect()),
                        ),
                        ("now", Json::Str(now.clone())),
                    ])
                })
                .collect(),
        );
        let got = format!(
            "{}|{}",
            st.list()
                .into_iter()
                .map(|x| sc(Some(x)))
                .collect::<Vec<_>>()
                .join("#"),
            mig
        );
        let want = s(first.at(2));
        let (gl, gw) = got.rsplit_once('|').unwrap();
        let (wl, ww) = want.rsplit_once('|').unwrap();
        if gl != wl {
            bad.push(format!("sites run {run} new: js {wl}\n rust {gl}"));
        }
        check(
            &mut bad,
            &format!("sites run {run} migrated"),
            &Json::parse(gw).unwrap(),
            &Json::parse(ww).unwrap(),
        );
        for (step, row) in ops.items().iter().enumerate().skip(1) {
            let (op, want) = (row.at(0), row.at(1));
            let label = format!("sites run {run} step {step} {op}");
            let from = if matches!(op.at(2), Json::Obj(_)) {
                from_of(op.at(2))
            } else {
                None
            };
            let res: Result<String, String> = match s(op.at(0)).as_str() {
                "add" => st
                    .add(&site_spec(op.at(1)), op.at(2).bool() == Some(true))
                    .map(|x| sc(Some(&x))),
                "remove" => st.remove(&s(op.at(1))).map(|r| (r as u8).to_string()),
                "find" => Ok(sc(st.find(&s(op.at(1)), from.as_ref()).as_ref())),
                "pick" => Ok(sc(st.pick(&s(op.at(1)), from.as_ref()).as_ref())),
                "findAll" => Ok(st
                    .find_all(&s(op.at(1)), from.as_ref())
                    .iter()
                    .map(|x| sc(Some(x)))
                    .collect::<Vec<_>>()
                    .join("#")),
                "sources" => {
                    let from = from_of(op.at(1));
                    let p = op.at(2).str().map(str::to_string);
                    Ok(st
                        .sources(from.as_ref(), p.as_deref())
                        .iter()
                        .map(|x| sc(Some(x)))
                        .collect::<Vec<_>>()
                        .join("#"))
                }
                "placeFor" => Ok(sc(st.place_for(&s(op.at(1)), from.as_ref(), &[]).as_ref())),
                "storesFor" => Ok(st
                    .stores_for(&s(op.at(1)), from.as_ref(), &[])
                    .iter()
                    .map(|x| sc(Some(x)))
                    .collect::<Vec<_>>()
                    .join("#")),
                "classSite" => Ok(sc(st.class_site(&s(op.at(1)), &[]).as_ref())),
                "through" => {
                    let c = cell(op.at(1), 0);
                    st.through(c.0, c.1, c.2).map(|r| match r {
                        None => "null".into(),
                        Some((x, y, z, via)) => obj(vec![
                            ("x", jn(x as f64)),
                            ("y", jn(y as f64)),
                            ("z", jn(z as f64)),
                            ("via", Json::Arr(via.into_iter().map(Json::Str).collect())),
                        ])
                        .to_string(),
                    })
                }
                "setReach" => st
                    .set_reach(op.at(1).num().unwrap())
                    .map(|_| num_str(st.reach)),
                "withdrawable" => {
                    Ok((st.withdrawable_at(Some(&s(op.at(1))), None) as u8).to_string())
                }
                "list" => Ok(st
                    .list()
                    .into_iter()
                    .map(|x| sc(Some(x)))
                    .collect::<Vec<_>>()
                    .join("#")),
                o => panic!("unknown {o}"),
            };
            let g = match res {
                Ok(v) => v,
                Err(e) => format!("ERR {e}"),
            };
            let w = if let Some(n) = want.num() {
                num_str(n)
            } else {
                s(want)
            };
            let (gj, wj) = (Json::parse(&g), Json::parse(&w));
            match (gj, wj) {
                (Ok(a @ Json::Obj(_)), Ok(b @ Json::Obj(_))) => check(&mut bad, &label, &a, &b),
                _ => {
                    if g != w {
                        bad.push(format!("{label}:\n   js   {w}\n   rust {g}"));
                    }
                }
            }
        }
    }
    // classify over every name
    let p = fixture("work_patterns.json.gz");
    let names: Vec<String> = p.get("names").items().iter().map(s).collect();
    for (n, w) in names.iter().zip(p.get("fn").get("classify").items()) {
        if SI::classify(n, &[]) != s(w) {
            bad.push(format!(
                "classify {n:?}: js {} rust {}",
                s(w),
                SI::classify(n, &[])
            ));
        }
    }
    for (n, w) in names.iter().zip(p.get("fn").get("value_of").items()) {
        if num_str(values::value_of(n, &[])) != s(w) {
            bad.push(format!("valueOf {n:?}"));
        }
    }
    report("sites", &bad);
}

#[test]
fn ender_storage_equal_js() {
    let f = fixture("work_registries.json.gz");
    let e = f.get("ender");
    let mut bad = Vec::new();
    for (c, w) in e.get("cols").items().iter().zip(e.get("colours").items()) {
        let g = match ES::colour(&colour_arg(c)) {
            Ok(v) => v.to_string(),
            Err(m) => format!("ERR {m}"),
        };
        check(&mut bad, &format!("colour {c}"), &Json::Str(g), w);
    }
    for (k, w) in e.get("keys").items().iter().zip(e.get("parsed").items()) {
        let g = match ES::parse_key(&s(k)) {
            None => "null".into(),
            Some((f, t)) => format!("{}|{}", ES::key_of(&f, &t), ES::label(&f)),
        };
        check(&mut bad, &format!("parseKey {k}"), &Json::Str(g), w);
    }
    let items: Vec<ES::Stack> = e
        .get("items")
        .items()
        .iter()
        .map(|it| {
            let id = it.get("id").str().map(str::to_string);
            ES::Stack {
                slot: 0.0,
                id: id.clone().unwrap_or_else(|| "undefined".into()),
                sum_id: id.unwrap_or_default(),
                count: it.get("Count").num().unwrap_or(f64::NAN),
                tag: None,
            }
        })
        .collect();
    let sum = Json::Arr(
        ES::summarize(&items)
            .into_iter()
            .map(|(k, v)| Json::Arr(vec![Json::Str(k), jn(v)]))
            .collect(),
    );
    check(&mut bad, "summarize", &sum, e.get("summary"));
    // the two data files, the newer one wins
    let dir = std::env::temp_dir().join(format!("aipbot-ender-{}", std::process::id()));
    let ed = dir.join("EnderStorage");
    std::fs::create_dir_all(&ed).unwrap();
    for (name, key, secs) in [("data1.dat", "d1", 1000u64), ("data2.dat", "d2", 2000)] {
        let p = ed.join(name);
        std::fs::write(&p, base64(&s(e.get(key)))).unwrap();
        let fh = std::fs::File::options().write(true).open(&p).unwrap();
        fh.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }
    let store = ES::read_store(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let got = match store {
        None => Json::Null,
        Some((file, _, freqs)) => obj(vec![
            (
                "file",
                file.map(|f| {
                    Json::Str(
                        std::path::Path::new(&f)
                            .file_name()
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    )
                })
                .unwrap_or(Json::Null),
            ),
            (
                "frequencies",
                Json::Arr(
                    freqs
                        .iter()
                        .map(|q| {
                            Json::Arr(vec![
                                Json::Str(q.key.clone()),
                                Json::Str(q.ty.clone()),
                                Json::Str(q.freq.left.clone()),
                                Json::Str(q.freq.middle.clone()),
                                Json::Str(q.freq.right.clone()),
                                Json::Str(q.freq.owner.clone().unwrap_or_else(|| "~".into())),
                                jn(q.size),
                                jn(q.used as f64),
                                Json::Arr(
                                    q.items
                                        .iter()
                                        .map(|(k, v)| Json::Arr(vec![Json::Str(k.clone()), jn(*v)]))
                                        .collect(),
                                ),
                                Json::Arr(
                                    q.slots
                                        .iter()
                                        .map(|x| {
                                            Json::Arr(vec![
                                                jn(x.slot),
                                                Json::Str(x.id.clone()),
                                                jn(x.count),
                                                jn(x.tag.is_some() as u8 as f64),
                                            ])
                                        })
                                        .collect(),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
    };
    check(&mut bad, "readStore", &got, e.get("store"));
    report("ender", &bad);
}

/// The fixture's world: a dense region of state ids, unloaded chunks, air elsewhere in loaded chunks.
struct FxWorld {
    r: [i32; 6],
    cells: Vec<u32>,
    unloaded: HashSet<(i32, i32)>,
}
impl World for FxWorld {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if self
            .unloaded
            .contains(&(x.div_euclid(16), z.div_euclid(16)))
        {
            return None;
        }
        let [x0, y0, z0, w, h, d] = self.r;
        if x < x0 || y < y0 || z < z0 || x >= x0 + w || y >= y0 + h || z >= z0 + d {
            return Some(0);
        }
        // the generator's loop order: x, then y, then z
        Some(self.cells[(((x - x0) * h + (y - y0)) * d + (z - z0)) as usize])
    }
}
fn key3(k: &str) -> Cell {
    let v: Vec<i32> = k.split(',').map(|p| p.parse().unwrap()).collect();
    (v[0], v[1], v[2])
}

#[test]
fn crew_facts_equal_drive_rules() {
    let f = fixture("work_registries.json.gz");
    let reg = Registry::vanilla();
    let fx = f.get("facts");
    let pl = fx.get("placement");
    let buf = std::fs::read(format!(
        "{}/tests/fixtures/litematic/{}",
        env!("CARGO_MANIFEST_DIR"),
        s(pl.at(0))
    ))
    .unwrap();
    let parsed = L::parse(&buf).unwrap();
    let (bp, origin, _) = L::place(
        &parsed,
        &L::Placement {
            pos: [i(pl.at(3)), i(pl.at(4)), i(pl.at(5))],
            rotation: s(pl.at(1)),
            mirror: s(pl.at(2)),
            sub_regions: 0,
        },
        true,
    )
    .unwrap();
    let t = Arc::new(Target::new(&bp, origin).unwrap());
    let mut bad = Vec::new();
    let mut asked = 0usize;
    for (si, sc) in fx.get("scen").items().iter().enumerate() {
        let r = sc.get("region");
        let region = [
            i(r.at(0)),
            i(r.at(1)),
            i(r.at(2)),
            i(r.at(3)),
            i(r.at(4)),
            i(r.at(5)),
        ];
        let cells: Vec<u32> = sc
            .get("cells")
            .items()
            .iter()
            .map(|c| c.num().unwrap() as u32)
            .collect();
        let unloaded: HashSet<(i32, i32)> = sc
            .get("unloaded")
            .items()
            .iter()
            .map(|k| {
                let v: Vec<i32> = s(k).split(',').map(|p| p.parse().unwrap()).collect();
                (v[0], v[1])
            })
            .collect();
        let mut job = JobFacts::new(t.clone(), TempLedger::new(Arc::new(|| 5000.0)));
        for e in sc.get("ledger").items() {
            let c = cell(e, 0);
            job.ledger.intend(c, &s(e.at(3)), &s(e.at(4)), &s(e.at(5)));
            let en = job.ledger.map.get_mut(&c).unwrap();
            en.state = if s(e.at(6)) == "placed" {
                State::Placed
            } else {
                State::Pending
            };
            if e.at(7).num() == Some(1.0) {
                en.released = Some(Mark {
                    at: 0.0,
                    why: "x".into(),
                });
            }
            if e.at(8).num() == Some(1.0) {
                en.orphan = Some(Mark {
                    at: 0.0,
                    why: "died".into(),
                });
            }
        }
        for tk in sc.get("tasks").items() {
            job.tasks.insert(key3(&s(tk.at(0))), s(tk.at(1)));
        }
        for c in sc.get("claims").items() {
            job.claims.insert(key3(&s(c.at(0))), s(c.at(1)));
        }
        for b in sc.get("bots").items() {
            job.bots.insert(
                s(b.at(0)),
                b.at(1).items().iter().map(|c| cell(c, 0)).collect(),
            );
        }
        for rt in sc.get("routes").items() {
            job.routes.insert(
                s(rt.at(0)),
                (
                    rt.at(1).items().iter().map(|k| key3(&s(k))).collect(),
                    rt.at(2).num().unwrap(),
                ),
            );
        }
        for c in sc.get("columns").items() {
            let v: Vec<i32> = s(c.at(0)).split(',').map(|p| p.parse().unwrap()).collect();
            job.columns
                .insert((v[0], v[1]), (s(c.at(1)), c.at(2).num().unwrap()));
        }
        for d in sc.get("depot").items() {
            job.depot.push(Depot {
                x: i(d.get("x")),
                y: i(d.get("y")),
                z: i(d.get("z")),
                fx: d.get("fx").num().unwrap_or(0.0) as i32,
                fy: d.get("fy").num().unwrap_or(1.0) as i32,
                fz: d.get("fz").num().unwrap_or(0.0) as i32,
            });
        }
        job.sites = sc.get("sites").items().iter().map(|c| cell(c, 0)).collect();
        job.anchor_at = if sc.get("anchorAt").is_null() {
            None
        } else {
            Some(cell(sc.get("anchorAt"), 0))
        };
        for b in sc.get("res").items() {
            let me = s(b.get("me"));
            let p = b.get("pos");
            let pos = [
                p.get("x").num().unwrap(),
                p.get("y").num().unwrap(),
                p.get("z").num().unwrap(),
            ];
            let crew: Vec<[f64; 3]> = b
                .get("crew")
                .items()
                .iter()
                .map(|c| {
                    [
                        c.at(0).num().unwrap(),
                        c.at(1).num().unwrap(),
                        c.at(2).num().unwrap(),
                    ]
                })
                .collect();
            let items: Vec<(String, f64)> = b
                .get("items")
                .items()
                .iter()
                .map(|c| (s(c.at(0)), c.at(1).num().unwrap()))
                .collect();
            let mine: HashSet<Cell> = b.get("mine").items().iter().map(|k| key3(&s(k))).collect();
            let mut mover = MoverFacts::default();
            for e in b.get("badPillar").items() {
                mover
                    .bad_pillar
                    .insert(key3(&s(e.at(0))), e.at(1).num().unwrap());
            }
            for e in b.get("badBridge").items() {
                let k = s(e.at(0));
                let (c, tt) = k.split_once('>').unwrap();
                let tv: Vec<i32> = tt.split(',').map(|p| p.parse().unwrap()).collect();
                mover
                    .bad_bridge
                    .insert((key3(c), tv[0], tv[1]), e.at(1).num().unwrap());
            }
            let world = FxWorld {
                r: region,
                cells: cells.clone(),
                unloaded: unloaded.clone(),
            };
            let bf = BotFacts {
                name: &me,
                pos,
                crew: &crew,
                items: &items,
                mine: &mine,
                now: 5000.0,
            };
            let mut cr = CrewRules::new(&job, bf, &mover, &reg, world, NoRules);
            for q in b.get("q").items() {
                let (k, x, y, z) = (
                    q.at(0).num().unwrap() as u32,
                    i(q.at(1)),
                    i(q.at(2)),
                    i(q.at(3)),
                );
                let v = cr.rule(k, x, y, z);
                asked += 1;
                if num_str(v) != s(q.at(4)) {
                    bad.push(format!(
                        "scenario {si} bot {me} rule {k} at {x},{y},{z}: js {} rust {}",
                        s(q.at(4)),
                        num_str(v)
                    ));
                }
            }
            for m in b.get("more").items() {
                let c = cell(m, 0);
                let g = format!(
                    "{}{}{}{}",
                    cr.is_temp(c) as u8,
                    cr.own_pillar(c) as u8,
                    cr.may_dig(c) as u8,
                    cr.build_block(c.0, c.1, c.2).unwrap_or_else(|| "~".into())
                );
                let w = format!("{}{}{}{}", s(m.at(3)), s(m.at(4)), s(m.at(5)), s(m.at(6)));
                if g != w {
                    bad.push(format!(
                        "scenario {si} bot {me} closures at {c:?}: js {w} rust {g}"
                    ));
                }
            }
        }
    }
    assert!(asked > 50_000, "only {asked} rule answers compared");
    report("facts", &bad);
}
