//! L3 parity of the crew ledger (rust/aipbot/src/work/jobs/crew.rs) with src/work/jobs/crew.js: the operation sequences of
//! scripts/bot/build_crew_fixtures.js replayed step by step; every step's result, its logged events, a hash of the whole ledger state
//! (the full state every 40 steps), report() every 20 steps and the region hooks' call counts compared exactly. Every difference is reported.

mod work_common;

use aipbot::build::ledger::Clock;
use aipbot::proto::json::Json;
use aipbot::skills::l4::diff;
use aipbot::work::jobs::crew::{Ledger, Opts, Pos, RegionHooks, RegionSpec};
use aipbot::work::js::{fnv, num_str, FNV0};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use work_common::fixture;

/// A number of the fixture (JSON cannot hold Infinity / NaN: they come as strings).
fn fnum(j: &Json) -> f64 {
    match j {
        Json::Num(x) => *x,
        Json::Str(s) if s == "Infinity" => f64::INFINITY,
        Json::Str(s) if s == "-Infinity" => f64::NEG_INFINITY,
        _ => f64::NAN,
    }
}
fn us(j: &Json) -> usize {
    j.num().unwrap_or(0.0) as usize
}
fn st(j: &Json) -> &str {
    j.str().unwrap_or("")
}
fn o(v: Vec<(&str, Json)>) -> Json {
    Json::Obj(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn s(v: &str) -> Json {
    Json::Str(v.into())
}
fn n(v: f64) -> Json {
    Json::Num(v)
}

/// The fixture's hooks: deterministic in their arguments and in how often they were called.
struct H {
    gate: Option<(i64, i64)>,
    pick: Option<(String, i64, i64)>,
    g: Arc<AtomicU64>,
    p: Arc<AtomicU64>,
}
fn bh(bot: &str) -> i64 {
    bot.encode_utf16().map(i64::from).sum()
}
impl RegionHooks for H {
    fn has_gate(&self) -> bool {
        self.gate.is_some()
    }
    fn gate(&mut self, u: usize, bot: &str, pos: Pos) -> bool {
        let g = self.g.fetch_add(1, Relaxed) as i64 + 1;
        let (m, salt) = self.gate.unwrap_or((1, 0));
        let h = u as i64 * 31 + bh(bot) * 7 + g * 13 + salt + pos.x.floor() as i64;
        ((h % m) + m) % m != 0
    }
    fn has_pick(&self) -> bool {
        self.pick.is_some()
    }
    fn pick(&mut self, cands: Vec<usize>, pos: Pos, _bot: &str) -> Vec<usize> {
        let p = self.p.fetch_add(1, Relaxed) as usize + 1;
        let Some((kind, salt, rows)) = self.pick.clone() else {
            return cands;
        };
        match kind.as_str() {
            "rev" => cands.into_iter().rev().collect(),
            "rot" => {
                if cands.is_empty() {
                    return cands;
                }
                let q = p % cands.len();
                cands[q..].iter().chain(&cands[..q]).copied().collect()
            }
            "near" => {
                let px = ((pos.x.floor() as i64 % 7) + 7) % 7;
                let mut c = cands;
                c.sort_by_key(|&r| (((r as i64) * 5 + salt) % 7 - px).abs());
                c
            }
            _ => {
                let mut c = cands.clone();
                if let Some(&f) = cands.first() {
                    c.push(f);
                }
                c.push((rows + salt % 2) as usize);
                c
            }
        }
    }
}

struct Case {
    l: Ledger<Json>,
    counts: Vec<(Arc<AtomicU64>, Arc<AtomicU64>)>,
}
impl Case {
    fn add(&mut self, sp: &Json) -> Option<String> {
        let (g, p) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let gate = (!sp.get("gate").is_null()).then(|| {
            (
                fnum(sp.get("gate").get("m")) as i64,
                fnum(sp.get("gate").get("salt")) as i64,
            )
        });
        let pick = (!sp.get("pick").is_null()).then(|| {
            (
                st(sp.get("pick").get("kind")).to_string(),
                fnum(sp.get("pick").get("salt")) as i64,
                fnum(sp.get("pick").get("rows")) as i64,
            )
        });
        let has = gate.is_some() || pick.is_some();
        let anchor = if sp.get("anchorDefault").bool() == Some(true) {
            Pos::default()
        } else {
            Pos {
                x: fnum(sp.get("anchor").get("x")),
                z: fnum(sp.get("anchor").get("z")),
            }
        };
        let spec = RegionSpec {
            id: st(sp.get("id")).into(),
            anchor,
            layers: us(sp.get("layers")),
            rows: us(sp.get("rows")),
            deps: sp
                .get("deps")
                .items()
                .iter()
                .map(|d| st(d).to_string())
                .collect(),
            meta: sp.get("meta").clone(),
            hooks: has.then(|| {
                Box::new(H {
                    gate,
                    pick,
                    g: g.clone(),
                    p: p.clone(),
                }) as Box<dyn RegionHooks>
            }),
        };
        match self.l.add_region(spec) {
            Ok(()) => {
                self.counts.push((g, p));
                None
            }
            Err(e) => Some(e),
        }
    }
    fn gc(&self) -> Json {
        Json::Arr(
            self.counts
                .iter()
                .map(|(g, p)| Json::Arr(vec![n(g.load(Relaxed) as f64), n(p.load(Relaxed) as f64)]))
                .collect(),
        )
    }
}

fn ns(x: f64) -> String {
    num_str(x)
}
fn jv(j: &Json) -> String {
    match j {
        Json::Null => String::new(),
        Json::Num(x) => num_str(*x),
        Json::Str(s) => s.clone(),
        Json::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}
/// The fixture's `stateStr(L)`.
fn state_str(l: &Ledger<Json>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let dots = |v: Vec<String>| v.join(".");
    for r in l.regions.values() {
        let ck = r.checking.as_ref().map_or("-".to_string(), |c| {
            format!("{}@{}@{}", c.bot, c.layer, ns(c.until))
        });
        let les: Vec<String> = r.lessees.iter().map(|(k, v)| format!("{k}={v}")).collect();
        parts.push(
            [
                r.id.clone(),
                r.front.to_string(),
                r.keeper.to_string(),
                r.done_n.to_string(),
                r.stuck_n.to_string(),
                r.leased_n.to_string(),
                r.state.iter().map(|x| x.to_string()).collect::<String>(),
                dots(r.attempts.iter().map(|x| x.to_string()).collect()),
                dots(r.owner.iter().map(|x| x.to_string()).collect()),
                dots(r.until.iter().map(|x| ns(*x)).collect()),
                dots(r.avoid.iter().map(|x| x.to_string()).collect()),
                dots(r.hold.iter().map(|x| ns(*x)).collect()),
                dots(r.same.iter().map(|x| x.to_string()).collect()),
                dots(r.settled.iter().map(|x| x.to_string()).collect()),
                r.checked.iter().map(|x| x.to_string()).collect::<String>(),
                ck,
                les.join(","),
            ]
            .join(":"),
        );
    }
    for b in &l.bots {
        let leases: Vec<String> = b.leases.keys().map(|(r, u)| format!("{r}#{u}")).collect();
        parts.push(
            [
                b.id.clone(),
                b.idx.to_string(),
                b.home.clone().unwrap_or("~".into()),
                b.last.clone().unwrap_or("~".into()),
                leases.join(","),
                ns(b.done),
                ns(b.failed),
                ns(b.faults),
                b.alive.to_string(),
                ns(b.left_at),
                b.skip
                    .as_ref()
                    .map_or("-".into(), |k| format!("{}@{}", k.region, ns(k.until))),
            ]
            .join(":"),
        );
    }
    parts.push(format!(
        "L={}",
        l.leased.keys().cloned().collect::<Vec<_>>().join(",")
    ));
    parts.push(format!(
        "S={}",
        l.stuck
            .iter()
            .map(|x| format!("{}/{}/{}/{}/{}", x.region, x.unit, x.layer, x.row, x.reason))
            .collect::<Vec<_>>()
            .join(",")
    ));
    parts.push(format!(
        "W={}",
        l.in_way
            .iter()
            .map(|(k, w)| {
                let cell = if aipbot::rl::run_env::truthy(&w.cell) {
                    [w.cell.get("x"), w.cell.get("y"), w.cell.get("z")]
                        .iter()
                        .map(|v| jv(v))
                        .collect::<Vec<_>>()
                        .join(",")
                } else {
                    "null".into()
                };
                format!("{k}/{}/{}/{cell}", ns(w.at), w.by)
            })
            .collect::<Vec<_>>()
            .join(",")
    ));
    parts.push(format!("G={}", l.log.len()));
    parts.join("|")
}

fn report_json(l: &Ledger<Json>) -> Json {
    let mut r = l.report().to_json();
    if let Json::Obj(kv) = &mut r {
        for (k, v) in kv.iter_mut() {
            if k == "bots" {
                let e: Vec<Json> = v
                    .obj()
                    .iter()
                    .map(|(a, b)| Json::Arr(vec![s(a), b.clone()]))
                    .collect();
                *v = Json::Arr(e);
            }
        }
    }
    r
}

/// One step through the Rust ledger: its result as the fixture writes it.
fn step(c: &mut Case, a: &Json, now: f64) -> Json {
    let l = &mut c.l;
    let bot = st(a.get("bot"));
    let region = st(a.get("region"));
    let unit = us(a.get("unit"));
    match st(a.get("op")) {
        "claim" => {
            let pos = Pos {
                x: fnum(a.get("pos").get("x")),
                z: fnum(a.get("pos").get("z")),
            };
            let batch = if a.get("dflt").bool() == Some(true) {
                1.0
            } else {
                fnum(a.get("batch"))
            };
            match l.claim(bot, pos, now, batch) {
                None => Json::Null,
                Some(k) => o(vec![
                    ("region", s(&k.region)),
                    ("meta", k.meta.clone()),
                    (
                        "units",
                        Json::Arr(
                            k.units
                                .iter()
                                .map(|u| {
                                    o(vec![
                                        ("unit", n(u.unit as f64)),
                                        ("layer", n(u.layer as f64)),
                                        ("row", n(u.row as f64)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    ("role", s(k.role())),
                ]),
            }
        }
        "done" => {
            l.done(bot, region, unit, now);
            Json::Null
        }
        "fail" => {
            let d = if a.get("dflt").bool() == Some(true) {
                Json::Null
            } else {
                a.get("detail").clone()
            };
            let reason = st(a.get("reason"));
            let v = l.fail(bot, region, unit, reason, now, &d);
            o(vec![
                ("v", v.map_or(Json::Null, |v| v.to_json())),
                (
                    "sig",
                    aipbot::work::jobs::crew::failure_sig(reason, &d).map_or(Json::Null, |x| s(&x)),
                ),
                (
                    "bs",
                    Json::Bool(aipbot::work::jobs::crew::is_bot_side(reason, &d)),
                ),
            ])
        }
        "release" => {
            let hold = if a.get("hold").is_null() {
                0.0
            } else {
                fnum(a.get("hold"))
            };
            Json::Bool(l.release(bot, region, unit, now, hold))
        }
        "heartbeat" => {
            l.heartbeat(bot, now);
            Json::Null
        }
        "reap" => {
            l.reap(now);
            Json::Null
        }
        "leave" => {
            l.leave(bot, now);
            Json::Null
        }
        "join" => {
            l.join(bot);
            Json::Null
        }
        "forfeit" => {
            let ms = if a.get("ms").is_null() {
                600000.0
            } else {
                fnum(a.get("ms"))
            };
            Json::Bool(l.forfeit(bot, now, ms))
        }
        "adopt" => {
            let map: Vec<(String, String)> = a
                .get("map")
                .items()
                .iter()
                .map(|e| (st(e.at(0)).to_string(), st(e.at(1)).to_string()))
                .collect();
            // `at`: the adopt's own `now`; absent: the injected clock (the step's time, as Date.now in the fixture)
            let t = (!a.get("at").is_null()).then(|| fnum(a.get("at")));
            n(l.adopt(&map, t) as f64)
        }
        "requeueUnit" => {
            let hold = if a.get("hold").is_null() {
                0.0
            } else {
                fnum(a.get("hold"))
            };
            Json::Bool(l.requeue_unit(region, unit, now, hold))
        }
        "reopen" => Json::Bool(l.reopen(region, unit, now)),
        "requeueStuck" => {
            let mode = st(a.get("mode")).to_string();
            let mut f = |x: &aipbot::work::jobs::crew::Stuck| match mode.as_str() {
                "all" => true,
                "odd" => x.unit % 2 == 1,
                _ => x.reason != "stuck",
            };
            n(l.requeue_stuck(now, &mut f) as f64)
        }
        "needCheck" => match l.need_check(bot, now) {
            None => Json::Null,
            Some(k) => o(vec![
                ("region", s(&k.region)),
                ("layer", n(k.layer as f64)),
                ("meta", k.meta),
            ]),
        },
        "checkDone" => Json::Bool(l.check_done(
            bot,
            region,
            us(a.get("layer")),
            now,
            a.get("clear").bool() == Some(true),
        )),
        "checkBusy" => Json::Bool(l.check_busy(now)),
        "takeInWay" => match l.take_in_way(bot, now) {
            None => Json::Null,
            Some(w) => o(vec![("at", n(w.at)), ("by", s(&w.by)), ("cell", w.cell)]),
        },
        "homes" => Json::Arr(
            l.homes()
                .iter()
                .map(|(k, v)| Json::Arr(vec![s(k), s(v)]))
                .collect(),
        ),
        "add" => c.add(a.get("spec")).map_or(Json::Null, |e| s(&e)),
        op => s(&format!("unknown op {op}")),
    }
}

#[test]
fn build_crew_l3() {
    let f = fixture("build_crew.json.gz");
    let (mut steps, mut checks, mut nbad) = (0u64, 0u64, 0u64);
    let mut bad: Vec<String> = Vec::new();
    let mut check = |what: String, rec: &Json, mine: &Json, checks: &mut u64| {
        *checks += 1;
        if let Some(d) = diff(rec, mine, &what) {
            nbad += 1;
            if bad.len() < 40 {
                bad.push(format!(
                    "{d} | rust {}",
                    mine.to_string().chars().take(300).collect::<String>()
                ));
            }
        }
    };
    for (ci, case) in f.get("cases").items().iter().enumerate() {
        let op = case.get("opts");
        let d = Opts::default();
        let g = |k: &str, dv: f64| {
            if op.has(k) {
                fnum(op.get(k))
            } else {
                dv
            }
        };
        let b = |k: &str| op.get(k).bool() == Some(true);
        let opts = Opts {
            lease_ms: g("leaseMs", d.lease_ms),
            max_attempts: g("maxAttempts", d.max_attempts),
            crowd: g("crowd", d.crowd),
            max_lead: g("maxLead", d.max_lead),
            lanes: b("lanes"),
            same_limit: g("sameLimit", d.same_limit),
            hold_ms: g("holdMs", d.hold_ms),
            gate: b("gate"),
            no_shun: b("noShun"),
            lookahead: g("lookahead", d.lookahead),
        };
        let clock_v = Arc::new(AtomicU64::new(0));
        let cv = clock_v.clone();
        let clock: Clock = Arc::new(move || f64::from_bits(cv.load(Relaxed)));
        let mut c = Case {
            l: Ledger::with_clock(opts, clock),
            counts: Vec::new(),
        };
        for sp in case.get("regions").items() {
            let err = c.add(sp);
            check(
                format!("case {ci} addRegion"),
                sp.get("err"),
                &err.map_or(Json::Null, |e| s(&e)),
                &mut checks,
            );
        }
        let mut gc_last = Json::Arr(Vec::new());
        for (si, rec) in case.get("steps").items().iter().enumerate() {
            steps += 1;
            let a = rec.get("st");
            let now = fnum(a.get("now"));
            clock_v.store(now.to_bits(), Relaxed);
            let at = format!("case {ci} step {si} {}", st(a.get("op")));
            let r = step(&mut c, a, now);
            check(format!("{at} result"), rec.get("r"), &r, &mut checks);
            let ev = rec.get("ev").items();
            let log: Vec<&Json> = c.l.log.iter().collect();
            let k = ev.len().min(log.len());
            let mine = Json::Arr(log[log.len() - k..].iter().map(|e| (*e).clone()).collect());
            check(
                format!("{at} events"),
                &Json::Arr(ev.to_vec()),
                &mine,
                &mut checks,
            );
            let ss = state_str(&c.l);
            let h = fnv(FNV0, ss.as_bytes());
            check(
                format!("{at} state hash"),
                rec.get("h"),
                &n(h as f64),
                &mut checks,
            );
            if rec.has("s") {
                check(format!("{at} state"), rec.get("s"), &s(&ss), &mut checks);
            }
            if rec.has("rep") {
                check(
                    format!("{at} report"),
                    rec.get("rep"),
                    &report_json(&c.l),
                    &mut checks,
                );
            }
            if rec.has("gc") {
                gc_last = rec.get("gc").clone();
            }
            check(format!("{at} hook calls"), &gc_last, &c.gc(), &mut checks);
        }
    }
    eprintln!(
        "build_crew_l3: {} cases, {steps} steps, {checks} comparisons, {nbad} differences",
        f.get("cases").items().len()
    );
    for b in &bad {
        eprintln!("  {b}");
    }
    assert!(steps > 1000, "too few steps: {steps}");
    assert_eq!(nbad, 0, "{nbad} differences");
}
