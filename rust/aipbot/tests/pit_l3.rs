//! L3 parity of the pit's pure parts with src/work/jobs/pit.js (docs/proposed/bot-rust/pit-jobs.md): the fixtures of scripts/bot/pit_fixtures.js
//! (planPit with its errors, unitCells, lineCells, sealPlan / orderFill / exposed / isFluid, cellState, audit over the crew ledger) compared
//! exactly; every difference is reported.

mod pit_common;
mod work_common;

use aipbot::proto::json::Json;
use aipbot::skills::l4::diff;
use aipbot::skills::runner::j;
use aipbot::work::bot::{enddump, exit, water};
use aipbot::work::jobs::pit::{self, AuditState, PitBox, PitLedger, PitState, PlanOpts};
use pit_common::{c3, cells, W};
use work_common::fixture;

fn cj(c: &[pit::C3]) -> Json {
    j::a(c.iter().map(|&q| j::arr3(q)).collect())
}

/// crew.js `Ledger` as far as the audit moves it (state, doneN, stuckN; `reopen`, `requeueUnit`).
struct TL {
    regs: Vec<(String, i64, Vec<u8>)>,
}
impl PitLedger for TL {
    fn region(&self, id: &str) -> Option<(i64, i64, i64)> {
        let r = self.regs.iter().find(|r| r.0 == id)?;
        let done = r.2.iter().filter(|&&s| s == pit::DONE).count() as i64;
        Some((r.1, r.2.len() as i64, done))
    }
    fn state(&self, id: &str, u: i64) -> u8 {
        self.regs
            .iter()
            .find(|r| r.0 == id)
            .and_then(|r| r.2.get(u as usize).copied())
            .unwrap_or(0)
    }
    fn requeue_unit(&mut self, id: &str, u: i64, _now: f64, _hold: f64) -> bool {
        let Some(r) = self.regs.iter_mut().find(|r| r.0 == id) else {
            return false;
        };
        let s = &mut r.2[u as usize];
        if *s != pit::DONE && *s != pit::STUCK {
            return false;
        }
        *s = pit::PENDING;
        true
    }
    fn reopen(&mut self, id: &str, u: i64, _now: f64) -> bool {
        let Some(r) = self.regs.iter_mut().find(|r| r.0 == id) else {
            return false;
        };
        let s = &mut r.2[u as usize];
        if *s != pit::DONE {
            return false;
        }
        *s = pit::PENDING;
        true
    }
}

#[derive(Default)]
struct Chk {
    bad: Vec<String>,
    n: usize,
}
impl Chk {
    fn eq(&mut self, what: String, rec: &Json, mine: &Json) {
        self.n += 1;
        if let Some(d) = diff(rec, mine, &what) {
            self.bad.push(d);
        }
    }
    fn done(&self, name: &str) {
        let shown: Vec<&str> = self.bad.iter().take(40).map(String::as_str).collect();
        assert!(
            self.bad.is_empty(),
            "{name}: {} of {} checks differ:\n{}",
            self.bad.len(),
            self.n,
            shown.join("\n")
        );
        eprintln!("{name}: {} of {} checks equal", self.n, self.n);
    }
}

fn plan_of(b: &Json, o: &Json) -> Result<pit::Plan, String> {
    let bx = PitBox::of(b)?;
    let opts = PlanOpts {
        lanes: o.get("lanes").num().unwrap_or(0.0) as usize,
        tile: o.get("tile").num().unwrap_or(5.0),
        road: o.get("road").bool().unwrap_or(true),
        ..PlanOpts::default()
    };
    pit::plan_pit(&bx, o.get("method").str().unwrap_or("rows"), &opts)
}

#[test]
fn pit_pure_l3() {
    let f = fixture("pit_l3.json.gz");
    let names = f.get("names");
    let mut ck = Chk::default();
    for (i, c) in f.get("plans").items().iter().enumerate() {
        let r = plan_of(c.get("box"), c.get("opts"));
        match (&r, c.get("error").str()) {
            (Err(e), Some(want)) => ck.eq(format!("plan {i} error"), &j::s(want), &j::s(e)),
            (Err(e), None) => ck.eq(format!("plan {i}"), &Json::Null, &j::s(e)),
            (Ok(_), Some(want)) => ck.eq(format!("plan {i}"), &j::s(want), &Json::Null),
            (Ok(p), None) => {
                ck.eq(
                    format!("plan {i} units"),
                    c.get("unitsTotal"),
                    &j::i(p.regions.iter().map(|r| r.layers * r.rows).sum()),
                );
                if !c.get("plan").is_null() {
                    ck.eq(format!("plan {i}"), c.get("plan"), &pit::plan_json(p));
                }
                for (k, u) in c.get("units").items().iter().enumerate() {
                    let id = u.get("region").str().unwrap_or("");
                    let Some(reg) = p.regions.iter().find(|r| r.id == id) else {
                        ck.bad.push(format!("plan {i} unit {k}: no region {id}"));
                        continue;
                    };
                    let cs = pit::unit_cells(p, reg, u.get("u").num().unwrap_or(0.0) as i64);
                    let mine = j::o(vec![
                        ("cells", cj(&cs.cells)),
                        ("station", cs.station.map_or(Json::Null, j::arr3)),
                    ]);
                    ck.eq(format!("plan {i} unit {k}"), u.get("cells"), &mine);
                }
            }
        }
    }
    for (i, c) in f.get("lines").items().iter().enumerate() {
        let y = c.get("y").num().unwrap_or(0.0) as i32;
        let got = pit::line_cells(c3(c.get("a")), c3(c.get("b")), y);
        ck.eq(format!("line {i}"), c.get("cells"), &cj(&got));
    }
    for (i, wc) in f.get("seals").items().iter().enumerate() {
        let w = W::of(wc.get("world"), names);
        for (k, c) in wc.get("cases").items().iter().enumerate() {
            let sp = pit::seal_plan(&w, &cells(c.get("cells")));
            ck.eq(format!("seal {i}.{k} fill"), c.get("fill"), &cj(&sp.fill));
            ck.eq(
                format!("seal {i}.{k} unsupported"),
                c.get("unsupported"),
                &cj(&sp.unsupported),
            );
            let (fc, cc) = (c3(c.get("f")), c3(c.get("c")));
            ck.eq(
                format!("seal {i}.{k} exposed"),
                c.get("exposed"),
                &j::b(pit::exposed(&w, fc, cc)),
            );
            ck.eq(
                format!("seal {i}.{k} fluid"),
                c.get("fluid"),
                &j::b(pit::is_fluid(&w, fc[0], fc[1], fc[2])),
            );
        }
    }
    for (i, a) in f.get("audits").items().iter().enumerate() {
        let o = j::o(vec![
            ("method", a.get("method").clone()),
            ("road", a.get("road").clone()),
            ("lanes", a.get("lanes").clone()),
        ]);
        let p = match plan_of(a.get("box"), &o) {
            Ok(p) => p,
            Err(e) => {
                ck.bad.push(format!("audit {i}: plan {e}"));
                continue;
            }
        };
        let mut st = PitState {
            clear_plants: a.get("clearPlants").bool().unwrap_or(false),
            ..PitState::default()
        };
        for k in a.get("accepted").items() {
            let v: Vec<i32> = k
                .str()
                .unwrap_or("")
                .split(',')
                .map(|x| x.parse().unwrap_or(0))
                .collect();
            st.accepted.insert([v[0], v[1], v[2]]);
        }
        let w = W::of(a.get("world"), names);
        for (k, cs) in a.get("cellStates").items().iter().enumerate() {
            let id = cs.get("region").str().unwrap_or("");
            let Some(reg) = p.regions.iter().find(|r| r.id == id) else {
                ck.bad.push(format!("audit {i}: no region {id}"));
                continue;
            };
            let (wrong, unknown) =
                pit::cell_state(&p, &st, reg, cs.get("u").num().unwrap_or(0.0) as i64, &w);
            ck.eq(
                format!("audit {i} cellState {k}"),
                cs.get("wrong"),
                &cj(&wrong),
            );
            ck.eq(
                format!("audit {i} cellState {k} unknown"),
                cs.get("unknown"),
                &j::i(unknown as i64),
            );
        }
        let mut tl = TL {
            regs: a
                .get("states")
                .items()
                .iter()
                .map(|s| {
                    let id = s.get("region").str().unwrap_or("").to_string();
                    let rows = p.regions.iter().find(|r| r.id == id).map_or(1, |r| r.rows);
                    let v = s
                        .get("state")
                        .items()
                        .iter()
                        .map(|x| x.num().unwrap_or(0.0) as u8)
                        .collect();
                    (id, rows, v)
                })
                .collect(),
        };
        let mut ast = AuditState::default();
        let calls = a.get("calls").items();
        for (k, c) in calls.iter().enumerate() {
            // the states the call started from (the JS flips some PENDING units to DONE between calls)
            for (r, s) in tl.regs.iter_mut().zip(c.get("before").items()) {
                r.2 = s
                    .items()
                    .iter()
                    .map(|x| x.num().unwrap_or(0.0) as u8)
                    .collect();
            }
            let res = pit::audit(
                &p,
                &st,
                &mut tl,
                &w,
                1000.0 * k as f64,
                &mut ast,
                c.get("budget").num().unwrap_or(0.0) as usize,
                c.get("full").bool().unwrap_or(false),
                c.get("maxReopen").num().unwrap_or(0.0) as u32,
            );
            ck.eq(format!("audit {i} call {k}"), c.get("res"), &res);
            let mine_after = j::a(
                tl.regs
                    .iter()
                    .map(|r| j::a(r.2.iter().map(|&s| j::i(s.into())).collect()))
                    .collect(),
            );
            ck.eq(
                format!("audit {i} call {k} states"),
                c.get("after"),
                &mine_after,
            );
        }
    }
    for (i, wc) in f.get("water").items().iter().enumerate() {
        let w = W::of(wc.get("world"), names);
        let bx = PitBox::of(wc.get("box")).expect("box");
        for (k, c) in wc.get("cases").items().iter().enumerate() {
            let fc = c3(c.get("f"));
            let tag = format!("water {i}.{k}");
            ck.eq(
                format!("{tag} inWater"),
                c.get("inWater"),
                &j::b(water::in_water(&w, fc)),
            );
            let sr = c.get("shoreR").num().unwrap_or(0.0) as i32;
            ck.eq(
                format!("{tag} shore"),
                c.get("shore"),
                &water::shore_cell(&w, fc, sr).map_or(Json::Null, j::cell),
            );
            let (fp, inside, outside) = water::flood_plan(
                &w,
                &bx,
                fc,
                c.get("R").num().unwrap_or(0.0) as i32,
                c.get("max").num().unwrap_or(0.0) as usize,
            );
            let mine = j::o(vec![
                ("fill", cj(&fp.fill)),
                ("unsupported", cj(&fp.unsupported)),
                ("inside", j::i(inside as i64)),
                ("outside", j::i(outside as i64)),
            ]);
            ck.eq(format!("{tag} flood"), c.get("flood"), &mine);
            let sides = exit::sides(&bx, fc);
            let sj = j::a(
                sides
                    .iter()
                    .map(|s| {
                        j::o(vec![
                            ("x", j::i(s.x.into())),
                            ("z", j::i(s.z.into())),
                            ("ox", j::i(s.ox.into())),
                            ("oz", j::i(s.oz.into())),
                        ])
                    })
                    .collect(),
            );
            ck.eq(format!("{tag} sides"), c.get("sides"), &sj);
            let gj = j::a(
                sides
                    .iter()
                    .map(|s| exit::ground(&w, &bx, s).map_or(Json::Null, j::cell))
                    .collect(),
            );
            ck.eq(format!("{tag} grounds"), c.get("grounds"), &gj);
            ck.eq(
                format!("{tag} inPit"),
                c.get("inPit"),
                &j::b(exit::in_pit(&w, &bx, fc)),
            );
        }
    }
    for (i, d) in f.get("dumps").items().iter().enumerate() {
        let items: Vec<(String, f64)> = d
            .get("items")
            .items()
            .iter()
            .map(|e| {
                (
                    e.get("name").str().unwrap_or("").to_string(),
                    e.get("count").num().unwrap_or(0.0),
                )
            })
            .collect();
        let policy: Vec<(String, f64)> = d
            .get("policy")
            .get("value")
            .obj()
            .iter()
            .map(|(k, v)| (k.clone(), v.num().unwrap_or(0.0)))
            .collect();
        let plan = enddump::plan_dump(&items, &policy);
        let mine = j::a(
            plan.iter()
                .map(|(n, c)| j::o(vec![("name", j::s(n)), ("count", j::n(*c))]))
                .collect(),
        );
        ck.eq(format!("dump {i}"), d.get("plan"), &mine);
    }
    ck.done("pit L3");
}
