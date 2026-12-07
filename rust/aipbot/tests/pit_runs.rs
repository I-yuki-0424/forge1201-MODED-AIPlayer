//! L3 parity of the pit's behaviour (runUnit with its tree pass, lake and floor fills, goToStation, stairDown, the expert) with
//! src/work/jobs/pit.js: scripts/bot/pit_run_fixtures.js drove the JS runUnit with a fake env and logged every env call (arguments,
//! result, what it changed). The Rust runUnit runs over a scripted env that answers from that log: it must ask for the same calls in the
//! same order with the same arguments, and end with the same result and plan state.

mod work_common;

use aipbot::experts::pit::policy::{self, Model};
use aipbot::nav::env::Step;
use aipbot::proto::json::Json;
use aipbot::skills::l4::diff;
use aipbot::skills::runner::j;
use aipbot::skills::world::K;
use aipbot::work::jobs::pit::{self, PitBox, PitState, PitWorld, PlanOpts, C3};
use aipbot::work::jobs::pit_env::{c3, Drop, ExecOpt, PitEnv, Temp};
use aipbot::work::jobs::pit_unit::run_unit;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use work_common::fixture;

fn block_on<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return v;
        }
    }
}

struct Script {
    x0: i32,
    y0: i32,
    z0: i32,
    nx: i32,
    ny: i32,
    nz: i32,
    k: Vec<u8>,
    n: Vec<u16>,
    names: Vec<Option<String>>,
    pos: C3,
    inv: Vec<(String, f64)>,
    temp: Vec<C3>,
    reg: HashMap<C3, String>,
    others: Vec<[f64; 3]>,
    t: f64,
    cancelled: bool,
    within: PitBox,
    log: Vec<Json>,
    i: usize,
    broken: Option<String>,
    model: Option<Arc<Model>>,
    bridge: bool,
    void_below: bool,
}

fn kind_of(l: u8) -> K {
    match l {
        b'a' => K::Air,
        b's' => K::Solid,
        b'p' => K::Partial,
        b'w' => K::Water,
        b'l' => K::Liquid,
        b'd' => K::Danger,
        b'c' => K::Climb,
        _ => K::Unknown,
    }
}
fn letter(k: &str) -> u8 {
    match k {
        "air" => b'a',
        "solid" => b's',
        "partial" => b'p',
        "water" => b'w',
        "liquid" => b'l',
        "danger" => b'd',
        "climb" => b'c',
        _ => b'u',
    }
}

impl Script {
    fn idx(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (a, b, c) = (x - self.x0, y - self.y0, z - self.z0);
        if a < 0 || b < 0 || c < 0 || a >= self.nx || b >= self.ny || c >= self.nz {
            return None;
        }
        Some(((b * self.nz + c) * self.nx + a) as usize)
    }
    /// The next logged call: compared with this one, its effects applied, its result returned.
    fn call(&mut self, f: &str, a: Json, o: Option<Json>) -> Json {
        if self.broken.is_some() {
            self.cancelled = true;
            return j::o(vec![("ok", j::b(false)), ("reason", j::s("cancelled"))]);
        }
        let Some(e) = self.log.get(self.i).cloned() else {
            self.broken = Some(format!(
                "call {} {f} {a}: the JS made no more calls",
                self.i
            ));
            self.cancelled = true;
            return j::o(vec![("ok", j::b(false)), ("reason", j::s("cancelled"))]);
        };
        let mut why = None;
        if e.get("f").str() != Some(f) {
            why = Some(format!(
                "call {}: JS {} {} / Rust {f} {a}",
                self.i,
                e.get("f"),
                e.get("a")
            ));
        } else if let Some(d) = diff(e.get("a"), &a, &format!("call {} {f} args", self.i)) {
            why = Some(d);
        } else if let Some(o) = &o {
            if let Some(d) = diff(e.get("o"), o, &format!("call {} {f} opts", self.i)) {
                why = Some(d);
            }
        }
        if let Some(w) = why {
            self.broken = Some(w);
            self.cancelled = true;
            return j::o(vec![("ok", j::b(false)), ("reason", j::s("cancelled"))]);
        }
        self.i += 1;
        self.t = e.get("t").num().unwrap_or(self.t);
        for d in e.get("d").items() {
            let c = [d.at(0), d.at(1), d.at(2)].map(|v| v.num().unwrap_or(0.0) as i32);
            if let Some(i) = self.idx(c[0], c[1], c[2]) {
                self.k[i] = letter(d.at(3).str().unwrap_or(""));
                let nm = d.at(4).str().map(str::to_string);
                let ni = match self.names.iter().position(|q| *q == nm) {
                    Some(p) => p,
                    None => {
                        self.names.push(nm);
                        self.names.len() - 1
                    }
                };
                self.n[i] = ni as u16;
            }
        }
        for v in e.get("inv").items() {
            let (k, n) = (
                v.at(0).str().unwrap_or("").to_string(),
                v.at(1).num().unwrap_or(0.0),
            );
            match self.inv.iter_mut().find(|e| e.0 == k) {
                Some(x) => x.1 = n,
                None => self.inv.push((k, n)),
            }
        }
        if !e.get("h").absent() {
            self.pos = c3(e.get("h"));
        }
        if !e.get("tv").absent() {
            self.temp = e
                .get("tv")
                .items()
                .iter()
                .map(|k| {
                    let v: Vec<i32> = k
                        .str()
                        .unwrap_or("")
                        .split(',')
                        .map(|x| x.parse().unwrap_or(0))
                        .collect();
                    [v[0], v[1], v[2]]
                })
                .collect();
        }
        if e.get("cx").num().is_some() {
            self.cancelled = true;
        }
        e.get("r").clone()
    }
}

impl PitWorld for Script {
    fn kind(&self, x: i32, y: i32, z: i32) -> K {
        self.idx(x, y, z).map_or(K::Unknown, |i| kind_of(self.k[i]))
    }
    fn name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        let i = self.idx(x, y, z)?;
        self.names.get(self.n[i] as usize).cloned().flatten()
    }
}

impl PitEnv for Script {
    fn here(&self) -> C3 {
        self.pos
    }
    fn now(&self) -> f64 {
        self.t
    }
    fn me(&self) -> Option<String> {
        Some("P1".into())
    }
    fn dim(&self) -> String {
        "overworld".into()
    }
    fn cancelled(&self) -> bool {
        self.cancelled
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, o: ExecOpt) -> Step<'a, Json> {
        let r = self.call(&format!("exec:{name}"), args, Some(o.to_json()));
        Box::pin(async move { r })
    }
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Json> {
        let r = self.call(&format!("run:{name}"), args, None);
        Box::pin(async move { r })
    }
    fn nav<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json> {
        let r = self.call("nav", t, Some(o));
        Box::pin(async move { r })
    }
    fn travel<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json> {
        let r = self.call("travel", t, Some(o));
        Box::pin(async move { r })
    }
    fn lift<'a>(&'a mut self, c: C3, o: Json) -> Step<'a, Json> {
        let r = self.call("lift", j::cell(c), Some(o));
        Box::pin(async move { r })
    }
    fn rejoin<'a>(&'a mut self, c: C3) -> Step<'a, Json> {
        let r = self.call("rejoin", j::cell(c), None);
        Box::pin(async move { r })
    }
    fn has_bridge(&self) -> bool {
        self.bridge
    }
    fn bridge_toward<'a>(&'a mut self, t: Json, o: Json) -> Step<'a, Json> {
        let r = self.call("bridge", t, Some(o));
        Box::pin(async move { r })
    }
    fn gap_on(&mut self, s: C3) -> Option<([i32; 2], bool)> {
        let r = self.call("gapOn", j::cell(s), None);
        if r.is_null() || r.absent() {
            return None;
        }
        let e = r.get("edge");
        Some((
            [
                e.get("x").num().unwrap_or(0.0) as i32,
                e.get("z").num().unwrap_or(0.0) as i32,
            ],
            r.get("atEdge").bool() == Some(true),
        ))
    }
    fn launch_cells(&mut self, s: C3) -> Vec<C3> {
        let r = self.call("launchCells", j::cell(s), None);
        r.items().iter().map(c3).collect()
    }
    fn profile(&self) -> Option<(bool, i32)> {
        Some((self.void_below, -64))
    }
    fn items<'a>(&'a mut self, near: [f64; 3], r: f64) -> Step<'a, Vec<Drop>> {
        let a = j::o(vec![
            (
                "near",
                j::o(vec![
                    ("x", j::n(near[0])),
                    ("y", j::n(near[1])),
                    ("z", j::n(near[2])),
                ]),
            ),
            ("r", j::n(r)),
        ]);
        let res = self.call("items", a, None);
        let list = res
            .items()
            .iter()
            .map(|d| Drop {
                id: d.get("id").clone(),
                name: d.get("name").str().unwrap_or("").to_string(),
            })
            .collect();
        Box::pin(async move { list })
    }
    fn have(&self, item: &str) -> f64 {
        self.inv.iter().find(|e| e.0 == item).map_or(0.0, |e| e.1)
    }
    fn temp_item(&mut self, n: u32) -> Option<String> {
        (self.have("pumpkin") >= f64::from(n)).then(|| "pumpkin".to_string())
    }
    fn temp_only(&self) -> bool {
        false
    }
    fn recover<'a>(&'a mut self, level: i32, failure: &'a Json) -> Step<'a, ()> {
        let reason = if failure.get("reason").absent() {
            Json::Null
        } else {
            failure.get("reason").clone()
        };
        self.call(
            "recover",
            j::o(vec![("level", j::i(level.into())), ("reason", reason)]),
            None,
        );
        Box::pin(async {})
    }
    fn pause<'a>(&'a mut self, ticks: u32) -> Step<'a, ()> {
        self.call("pause", j::o(vec![("ticks", j::i(ticks.into()))]), None);
        Box::pin(async {})
    }
    fn has_step_aside(&self) -> bool {
        false
    }
    fn step_aside<'a>(&'a mut self) -> Step<'a, ()> {
        Box::pin(async {})
    }
    fn within(&self) -> Option<PitBox> {
        Some(self.within)
    }
    fn temp_size(&self) -> usize {
        self.temp.len()
    }
    fn temp_has(&self, c: C3) -> bool {
        self.temp.contains(&c)
    }
    fn temp_set(&mut self, c: C3) {
        if !self.temp.contains(&c) {
            self.temp.push(c);
        }
    }
    fn temp_kind(&self, _dim: &str, c: C3) -> Option<String> {
        self.reg.get(&c).cloned()
    }
    fn temps_list(&self) -> Vec<(String, Temp)> {
        Vec::new()
    }
    fn temps_remove(&mut self, _dim: &str, _c: C3) {}
    fn others(&self) -> Vec<[f64; 3]> {
        self.others.clone()
    }
    fn clean_temp<'a>(&'a mut self) -> Step<'a, ()> {
        self.call("cleanTemp", j::o(vec![]), None);
        Box::pin(async {})
    }
    fn pit_model(&self) -> Option<Arc<Model>> {
        self.model.clone()
    }
    fn flag(&self, _name: &str) -> Option<String> {
        None
    }
}

fn cells_j(v: &[C3]) -> Json {
    j::a(v.iter().map(|&c| j::arr3(c)).collect())
}

#[test]
fn pit_runs_l3() {
    let f = fixture("pit_runs.json.gz");
    let names: Vec<Option<String>> = f
        .get("names")
        .items()
        .iter()
        .map(|v| v.str().map(str::to_string))
        .collect();
    let model = policy::load(f.get("model")).ok().map(Arc::new);
    assert!(model.is_some(), "the fixture's pit model loads");
    let (mut units, mut exact, mut calls, mut retired) = (0, 0, 0, 0);
    let mut bad: Vec<String> = Vec::new();
    for (ri, run) in f.get("runs").items().iter().enumerate() {
        let bx = PitBox::of(run.get("box")).expect("box");
        let opts = PlanOpts {
            road: run.get("road").bool().unwrap_or(false),
            ..PlanOpts::default()
        };
        let plan =
            pit::plan_pit(&bx, run.get("method").str().unwrap_or("rows"), &opts).expect("plan");
        let shared = std::sync::Arc::new(std::sync::Mutex::new(PitState {
            clear_plants: run.get("clearPlants").bool().unwrap_or(false),
            ..PitState::default()
        }));
        let w = run.get("world");
        let n = |k: &str| w.get(k).num().unwrap_or(0.0) as i32;
        let mut env = Script {
            x0: n("x0"),
            y0: n("y0"),
            z0: n("z0"),
            nx: n("nx"),
            ny: n("ny"),
            nz: n("nz"),
            k: w.get("k").str().unwrap_or("").as_bytes().to_vec(),
            n: w.get("n")
                .str()
                .unwrap_or("")
                .chars()
                .map(|c| c as u16 - 48)
                .collect(),
            names: names.clone(),
            pos: c3(run.get("start")),
            inv: run
                .get("inv")
                .items()
                .iter()
                .map(|e| {
                    (
                        e.at(0).str().unwrap_or("").to_string(),
                        e.at(1).num().unwrap_or(0.0),
                    )
                })
                .collect(),
            temp: Vec::new(),
            reg: run
                .get("reg")
                .items()
                .iter()
                .map(|r| (c3(r), r.get("kind").str().unwrap_or("").to_string()))
                .collect(),
            others: run
                .get("others")
                .items()
                .iter()
                .map(|o| {
                    [
                        o.get("x").num().unwrap_or(0.0),
                        o.get("y").num().unwrap_or(0.0),
                        o.get("z").num().unwrap_or(0.0),
                    ]
                })
                .collect(),
            t: run.get("t0").num().unwrap_or(0.0),
            cancelled: false,
            within: bx,
            log: Vec::new(),
            i: 0,
            broken: None,
            model: model.clone(),
            bridge: run.get("bridgeOn").bool() == Some(true),
            void_below: run.get("voidBelow").bool() == Some(true),
        };
        for (ui, u) in run.get("units").items().iter().enumerate() {
            // Retired (B2, unit b2pit, a deliberate Rust change): the JS parked a fluid cell with no solid face ("fluid with nothing to
            // seal it against"); the Rust seal builds a chain of fills out to it from the nearest solid face (pit::seal_bridge). From
            // such a unit on, the run's world and calls differ from the JS log by design.
            if u.to_string().contains("nothing to seal it against") {
                retired += 1;
                break;
            }
            units += 1;
            if !u.get("err").is_null() {
                bad.push(format!("run {ri} unit {ui}: the JS threw {}", u.get("err")));
                break;
            }
            env.log = u.get("log").items().to_vec();
            env.i = 0;
            calls += env.log.len();
            let id = u.get("region").str().unwrap_or("");
            let region = plan.regions.iter().find(|r| r.id == id).expect("region");
            let res = block_on(run_unit(
                &plan,
                &shared,
                region,
                u.get("u").num().unwrap_or(0.0) as i64,
                &mut env,
            ));
            let tag = format!("run {ri} ({}) unit {ui}", run.get("method"));
            if let Some(b) = env.broken.take() {
                // the same retirement when the JS's parked seal left no trace in its log (a later failure took the result's place):
                // the Rust unit built a chain of fills
                if res.to_string().contains("\"bridged\"") {
                    retired += 1;
                    break;
                }
                // Retired (B2, unit b2pittwo, a deliberate Rust change): the JS sealed a cell outside the box with the operator's temporary
                // block; the Rust seal and lake fill try a harvest first there (pit_lake::seal_choice), so from here the run differs by design
                if b.contains("Rust run:harvest") && b.contains("\"item\":\"pumpkin\"") {
                    retired += 1;
                    break;
                }
                bad.push(format!("{tag}: {b}"));
                break;
            }
            if env.i != env.log.len() {
                bad.push(format!(
                    "{tag}: Rust stopped after {} of {} calls; next JS {}",
                    env.i,
                    env.log.len(),
                    env.log[env.i]
                ));
                break;
            }
            let mut ok = true;
            if let Some(d) = diff(u.get("res"), &res, &format!("{tag} result")) {
                bad.push(d);
                ok = false;
            }
            let s = u.get("state");
            let st = shared.lock().expect("state").clone();
            let acc: Vec<C3> = {
                let mut v: Vec<C3> = st.accepted.iter().copied().collect();
                v.sort();
                v
            };
            let mut js_acc: Vec<C3> = s.get("accepted").items().iter().map(c3).collect();
            js_acc.sort();
            for (k, a, b) in [
                ("accepted", cells_j(&js_acc), cells_j(&acc)),
                (
                    "lakeFilled",
                    s.get("lakeFilled").clone(),
                    cells_j(&st.lake_filled),
                ),
                (
                    "floorPending",
                    s.get("floorPending").clone(),
                    cells_j(&st.floor_pending),
                ),
            ] {
                if let Some(d) = diff(&a, &b, &format!("{tag} {k}")) {
                    bad.push(d);
                    ok = false;
                }
            }
            let trees = j::a(
                s.get("trees")
                    .items()
                    .iter()
                    .map(|e| {
                        let m = st.trees.get(e.at(0).str().unwrap_or(""));
                        j::a(vec![
                            e.at(0).clone(),
                            m.map_or(Json::Null, |m| {
                                j::o(vec![
                                    ("busy", j::b(m.busy)),
                                    ("by", j::opt_s(m.by.as_deref())),
                                    ("done", j::b(m.done)),
                                    ("n", j::i(m.n.into())),
                                    ("error", j::opt_s(m.error.as_deref())),
                                ])
                            }),
                        ])
                    })
                    .collect(),
            );
            if st.trees.len() != s.get("trees").items().len() {
                bad.push(format!(
                    "{tag}: {} tree marks, JS {}",
                    st.trees.len(),
                    s.get("trees").items().len()
                ));
                ok = false;
            } else if let Some(d) = diff(s.get("trees"), &trees, &format!("{tag} trees")) {
                bad.push(d);
                ok = false;
            }
            if ok {
                exact += 1;
            } else {
                break;
            }
        }
    }
    let shown: Vec<&str> = bad.iter().take(25).map(String::as_str).collect();
    assert!(
        bad.is_empty(),
        "pit runs: {exact} of {units} units exact ({calls} calls, {retired} runs cut at a retired unit); {} differ:\n{}",
        bad.len(),
        shown.join("\n")
    );
    eprintln!("pit runs L3: {exact} of {units} units exact, {calls} env calls, {retired} runs cut at a retired unit");
    assert!(exact >= 600, "most of the JS units still compared: {exact}");
}
