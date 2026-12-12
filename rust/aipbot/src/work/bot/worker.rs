//! src/work/bot/worker.js `runWorker`: one pure bot claims units from the crew ledger, runs them with the action layer, reports. The loop is
//! the same for every job kind; the job supplies `runUnit`. The ledger (jobs/crew.js) and the jobs (pit, build ...) are the next port: they
//! plug in through [`Ledger`] and [`Job`], whose methods are the JS methods the loop calls, named and shaped as there.
//!
//! The ledger's heartbeat (a `setInterval` while the bot works its claim) is a [`Heart`] the driver pulses every pass (the host's brain);
//! the display hooks (`act`, `sub`) are the env's `act` / `sub` strings.
//!
//! Kept as in the JS: a recovery script per reason runs at most ten times in a row; a failed unit with nothing to fight goes through the fix
//! and the wait (never straight back to a claim); the job's end pass runs up to three rounds.

use super::env::{BotEnv, Moved};
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::j;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// worker.js MAX_BAD_STREAK, AUDIT_EVERY, HANDLER_TRIES
pub const MAX_BAD_STREAK: u32 = 12;
pub const AUDIT_EVERY: u32 = 5;
pub const HANDLER_TRIES: u32 = 10;

/// worker.js `backoffMs(n)`: ms between attempts after the n-th failure in a row.
pub fn backoff_ms(n: u32) -> f64 {
    const B: [f64; 6] = [1000.0, 1000.0, 2000.0, 2000.0, 3000.0, 5000.0];
    B[(n.clamp(1, 6) - 1) as usize]
}

/// A unit of a claim (`u`: its number and the job's own fields).
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub unit: i64,
    pub data: Json,
}

/// A region's `meta` as the JS object (crew.js hands the region's meta to `claim` and `needCheck` callers as is).
pub trait MetaJson {
    fn meta_json(&self) -> Json;
}
impl MetaJson for Json {
    fn meta_json(&self) -> Json {
        self.clone()
    }
}

/// `L.claim(...)`'s answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub region: Json,
    /// the region's `meta`
    pub meta: Json,
    pub role: Json,
    pub units: Vec<Unit>,
}

/// `L.needCheck(...)`'s answer: a layer to read before the one below opens.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub region: Json,
    pub layer: i64,
    /// the region's `meta`
    pub meta: Json,
}

/// `L.fail(...)`'s answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FailInfo {
    pub parked: bool,
    pub held: bool,
    pub why: Json,
}

/// jobs/crew.js `Ledger`, the calls the worker makes.
pub trait Ledger: Send {
    fn join(&mut self, id: &str);
    fn leave(&mut self, id: &str, now: f64);
    fn heartbeat(&mut self, id: &str, now: f64);
    fn lease_ms(&self) -> f64;
    /// `batch` as the JS number (`Infinity`: every claimable unit of the row)
    fn claim(&mut self, id: &str, pos: [f64; 2], now: f64, batch: f64) -> Option<Claim>;
    /// `L.gate` (the layer gate is on)
    fn gate(&self) -> bool {
        false
    }
    fn need_check(&mut self, _id: &str, _now: f64) -> Option<Check> {
        None
    }
    fn check_done(&mut self, _id: &str, _region: &Json, _layer: i64, _now: f64, _ok: bool) {}
    fn finished(&self) -> bool;
    /// `L.progress().leased`
    fn leased(&self) -> usize;
    fn check_busy(&self, _now: f64) -> bool {
        false
    }
    /// `L.takeInWay(id, now)`: `{by, cell}` of a unit this bot stands in the way of
    fn take_in_way(&mut self, _id: &str, _now: f64) -> Option<Json> {
        None
    }
    fn release(&mut self, id: &str, region: &Json, unit: i64, now: f64, hold_ms: f64);
    fn done(&mut self, id: &str, region: &Json, unit: i64, now: f64);
    fn fail(
        &mut self,
        id: &str,
        region: &Json,
        unit: i64,
        reason: &str,
        now: f64,
        detail: &Json,
    ) -> FailInfo;
    fn forfeit(&mut self, _id: &str, _now: f64) -> bool {
        false
    }
}

/// A job as the worker runs it (createPitJob, createBuildJob ...): `runUnit` and the optional parts.
pub trait Job: Send {
    fn ledger(&self) -> Arc<Mutex<dyn Ledger>>;
    fn run_unit<'a>(
        &'a mut self,
        region: &'a Json,
        u: &'a Unit,
        env: &'a mut BotEnv,
    ) -> Step<'a, Json>;
    fn cleanup<'a>(&'a mut self, _env: &'a mut BotEnv) -> Option<Step<'a, ()>> {
        None
    }
    /// `job.audit(env, now, {full})`: `{checked, reopened: [...], gaveUp: [...]}`; None: no audit; Err: it threw
    fn audit(&mut self, _env: &mut BotEnv, _now: f64, _full: bool) -> Option<Result<Json, String>> {
        None
    }
    /// `job.checkLayer` exists
    fn has_check_layer(&self) -> bool {
        false
    }
    fn check_layer<'a>(
        &'a mut self,
        _env: &'a mut BotEnv,
        _ck: &'a Check,
        _now: f64,
    ) -> Step<'a, Json> {
        Box::pin(async { j::o(vec![("reopened", j::i(0))]) })
    }
    fn sweep<'a>(&'a mut self, _env: &'a mut BotEnv, _now: f64) -> Option<Step<'a, Json>> {
        None
    }
    fn idle<'a>(
        &'a mut self,
        _env: &'a mut BotEnv,
        _id: &'a str,
        _now: f64,
    ) -> Option<Step<'a, ()>> {
        None
    }
    fn rescue<'a>(&'a mut self, _env: &'a mut BotEnv, _reason: &'a str) -> Option<Step<'a, Json>> {
        None
    }
}

/// The ledger's heartbeat while the bot works its claim (worker.js's `setInterval(... L.heartbeat ..., max(1000, leaseMs / 3))`).
#[derive(Clone)]
pub struct Heart {
    ledger: Arc<Mutex<dyn Ledger>>,
    id: String,
    every: f64,
    working: Arc<AtomicBool>,
    last: Arc<Mutex<f64>>,
}

fn lk<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Heart {
    /// Called by the driver every pass: a heartbeat when one is due and the bot works a claim.
    pub fn pulse(&self, now: f64) {
        let mut last = lk(&self.last);
        if now - *last >= self.every {
            *last = now;
            if self.working.load(Ordering::SeqCst) {
                lk(&self.ledger).heartbeat(&self.id, now);
            }
        }
    }
}

/// What the worker reports (`onEvent(name, detail)`).
pub type OnEvent = Box<dyn FnMut(&str, Json) + Send>;
/// A recovery script for a reason (`handlers[reason]`: a script, or chosen from the failed result).
pub type Handler = Box<dyn Fn(&Json) -> Option<Json> + Send>;

/// runWorker's options.
pub struct Opts {
    pub policy: Option<super::janitor::Policy>,
    pub poll_ms: f64,
    pub batch: f64,
    pub backoff: fn(u32) -> f64,
    pub handlers: Vec<(String, Handler)>,
    pub on_event: OnEvent,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            policy: None,
            poll_ms: 500.0,
            batch: 1.0,
            backoff: backoff_ms,
            handlers: Vec::new(),
            on_event: Box::new(|_, _| {}),
        }
    }
}

/// runWorker's result: `{ended, units, failed, last?}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub ended: String,
    pub units: u32,
    pub failed: u32,
    pub last: Option<String>,
}

impl Ended {
    fn of(e: &str, units: u32, failed: u32) -> Ended {
        Ended {
            ended: e.into(),
            units,
            failed,
            last: None,
        }
    }
    pub fn to_json(&self) -> Json {
        let mut v = vec![
            ("ended", j::s(&self.ended)),
            ("units", j::i(i64::from(self.units))),
            ("failed", j::i(i64::from(self.failed))),
        ];
        if let Some(l) = &self.last {
            v.push(("last", j::s(l)));
        }
        j::o(v)
    }
}

fn reason_of(r: &Json) -> String {
    r.get("reason").str().unwrap_or("").to_string()
}
fn ok_of(r: &Json) -> bool {
    r.get("ok").bool() == Some(true)
}

/// The heartbeat the driver pulses for this worker.
pub fn heart_of(job: &dyn Job, id: &str) -> (Heart, Arc<AtomicBool>) {
    let ledger = job.ledger();
    let every = (lk(&ledger).lease_ms() / 3.0).max(1000.0);
    let working = Arc::new(AtomicBool::new(false));
    (
        Heart {
            ledger,
            id: id.to_string(),
            every,
            working: working.clone(),
            last: Arc::new(Mutex::new(f64::NEG_INFINITY)),
        },
        working,
    )
}

/// worker.js `runWorker(job, id, env, opts)` (module doc). `working`: the flag of this worker's [`Heart`].
pub async fn run_worker(
    job: &mut dyn Job,
    id: &str,
    env: &mut BotEnv,
    o: &mut Opts,
    working: &AtomicBool,
) -> Ended {
    let l = job.ledger();
    let (mut units, mut failed, mut idle, mut streak) = (0u32, 0u32, 0u32, 0u32);
    let (mut since_audit, mut final_audits, mut sweep_waits, mut far_fails) =
        (AUDIT_EVERY, 0u32, 0u32, 0u32);
    let mut tries: Vec<(String, u32)> = Vec::new();
    lk(&l).join(id);
    let out = loop {
        if env.cancel.is_set() {
            break None;
        }
        if env.wrong_dimension() {
            lk(&l).leave(id, env.now());
            let have = env.dimension();
            (o.on_event)(
                "wrong_dimension",
                j::o(vec![("id", j::s(id)), ("have", j::s(&have))]),
            );
            break Some(Ended::of("wrong_dimension", units, failed));
        }
        if since_audit >= AUDIT_EVERY {
            since_audit = 0;
            env.act = Some("audit".into());
            audit(job, env, id, false, &mut o.on_event);
        }
        env.act = Some("night".into());
        if let Some((waited, _)) = env.night_guard().await {
            if waited > 0.0 {
                (o.on_event)(
                    "night",
                    j::o(vec![("id", j::s(id)), ("waited", j::n(waited))]),
                );
            }
        }
        env.act = Some("claim".into());
        let pos = {
            let p = env.io.bot().act.body.entity.pos;
            [p[0], p[2]]
        };
        let now = env.now();
        let claim = lk(&l).claim(id, pos, now, o.batch);
        working.store(claim.is_some(), Ordering::SeqCst);
        let Some(claim) = claim else {
            // the layer gate: the layer above is read before the one below opens
            if lk(&l).gate() && job.has_check_layer() {
                let ck = lk(&l).need_check(id, env.now());
                if let Some(ck) = ck {
                    env.act = Some("check".into());
                    let now = env.now();
                    let res = job.check_layer(env, &ck, now).await;
                    let reopened = res.get("reopened").num().unwrap_or(0.0);
                    lk(&l).check_done(id, &ck.region, ck.layer, env.now(), reopened == 0.0);
                    (o.on_event)("layer_check", j::merge(j::o(vec![("id", j::s(id))]), res));
                    continue;
                }
            }
            let finished = lk(&l).finished();
            if finished {
                // job.sweep (a pit's chunk by chunk look) when the job has one, else the whole range once more (three rounds at most)
                let now = env.now();
                let before = env.act.replace("sweep".into());
                let swept = match job.sweep(env, now) {
                    Some(f) => Some(f.await),
                    None => None,
                };
                if swept.is_none() {
                    env.act = before;
                }
                match swept {
                    Some(sw) => {
                        if !sw.get("region").is_null() && !sw.get("region").absent() {
                            (o.on_event)(
                                "sweep",
                                j::merge(j::o(vec![("id", j::s(id))]), sw.clone()),
                            );
                            if sw.get("reopened").num().unwrap_or(0.0) != 0.0
                                || sw.get("gaveUp").num().unwrap_or(0.0) != 0.0
                            {
                                (o.on_event)(
                                    "audit",
                                    j::o(vec![
                                        ("id", j::s(id)),
                                        ("checked", sw.get("checked").clone()),
                                        ("reopened", sw.get("reopened").clone()),
                                        ("gaveUp", sw.get("gaveUp").clone()),
                                        ("first", sw.get("first").clone()),
                                    ]),
                                );
                            }
                            continue;
                        }
                        if sw.get("busy").bool() == Some(true) {
                            sweep_waits += 1;
                            if sweep_waits < 900 {
                                env.sleep_ms(o.poll_ms).await;
                                continue;
                            }
                        }
                    }
                    None => {
                        if final_audits < 3 {
                            final_audits += 1;
                            if audit(job, env, id, true, &mut o.on_event) > 0 {
                                continue;
                            }
                        }
                    }
                }
            }
            if lk(&l).finished() {
                env.act = Some("end".into());
                end_pass(job, env, id, &mut o.on_event).await;
                break Some(Ended::of("finished", units, failed));
            }
            if lk(&l).leased() == 0 && !lk(&l).check_busy(env.now()) {
                idle += 1;
                if idle > 20 {
                    lk(&l).leave(id, env.now());
                    break Some(Ended::of("stalled", units, failed));
                }
            }
            let in_way = lk(&l).take_in_way(id, env.now());
            if let Some(w) = in_way {
                env.act = Some("yield".into());
                let r = env.step_aside().await;
                (o.on_event)(
                    "yield",
                    j::o(vec![
                        ("id", j::s(id)),
                        ("for", w.get("by").clone()),
                        ("cell", w.get("cell").clone()),
                        ("ok", j::b(ok_of(&r))),
                    ]),
                );
                continue;
            }
            env.act = Some("idle".into());
            let now = env.now();
            if let Some(f) = job.idle(env, id, now) {
                f.await;
            }
            env.sleep_ms(o.poll_ms).await;
            continue;
        };
        idle = 0;
        let mut ended: Option<Ended> = None;
        for (ui, u) in claim.units.iter().enumerate() {
            if env.cancel.is_set() {
                lk(&l).leave(id, env.now());
                ended = Some(Ended::of("cancelled", units, failed));
                break;
            }
            // water is terrain (the planners swim through it): the job's rescue (surface, shore, lift, fill, water.js) runs before a unit only
            // when the bot is in danger there (the air is low, env.js `drowning()`); a bot that is stuck in it fails its unit and gets the rescue
            // below, after the failure. Ankle-deep or swimmable water no longer sends the bot to the shore before every unit.
            if env.in_water() && super::water::air_low(env) {
                env.act = Some("rescue".into());
                let rr = match job.rescue(env, "in_water") {
                    Some(f) => Some(f.await),
                    None => None,
                };
                if let Some(rr) = rr {
                    (o.on_event)("rescue", j::merge(j::o(vec![("id", j::s(id))]), rr.clone()));
                    let r = reason_of(&rr);
                    if !ok_of(&rr) && (r == "died" || r == "disconnected") {
                        lk(&l).leave(id, env.now());
                        ended = Some(Ended::of(&r, units, failed));
                        break;
                    }
                }
            }
            // attacked while working: kill what attacks (guard.js), then work on
            if env.guard.is_some() && super::guard::threat(env).is_some() {
                env.act = Some("defend".into());
                let d = super::guard::defend(env).await;
                (o.on_event)("defend", j::merge(j::o(vec![("id", j::s(id))]), d.clone()));
                if let Some(e) = d
                    .get("ended")
                    .str()
                    .filter(|e| *e == "died" || *e == "disconnected")
                {
                    lk(&l).leave(id, env.now());
                    ended = Some(Ended::of(e, units, failed));
                    break;
                }
            }
            if let Some(p) = o.policy.clone() {
                env.act = Some("janitor".into());
                let m = super::upkeep::maintain(env, &p).await;
                if !ok_of(&m) {
                    (o.on_event)(
                        "janitor_failed",
                        j::o(vec![
                            ("id", j::s(id)),
                            ("reason", m.get("reason").clone()),
                            ("detail", m.get("detail").clone()),
                        ]),
                    );
                }
            }
            let t0 = env.now();
            env.act = Some("unit".into());
            let r = job.run_unit(&claim.region, u, env).await;
            (o.on_event)(
                "unit",
                j::o(vec![
                    ("id", j::s(id)),
                    ("region", claim.region.clone()),
                    ("unit", j::i(u.unit)),
                    ("role", claim.role.clone()),
                    ("ok", j::b(ok_of(&r))),
                    ("reason", r.get("reason").clone()),
                    ("ms", j::n(env.now() - t0)),
                    ("detail", r.get("detail").clone()),
                ]),
            );
            since_audit += 1;
            if ok_of(&r) && r.get("partial").bool() == Some(true) {
                let hold = r
                    .get("holdMs")
                    .num()
                    .filter(|v| *v != 0.0)
                    .unwrap_or(5000.0);
                lk(&l).release(id, &claim.region, u.unit, env.now(), hold);
                units += 1;
                streak = 0;
                env.remember_good();
                env.sleep_ms(300.0).await;
                continue;
            }
            if !ok_of(&r) && (reason_of(&r) == "wrong_dimension" || env.wrong_dimension()) {
                let now = env.now();
                lk(&l).fail(
                    id,
                    &claim.region,
                    u.unit,
                    "wrong_dimension",
                    now,
                    &Json::Null,
                );
                for rest in &claim.units[ui + 1..] {
                    lk(&l).fail(id, &claim.region, rest.unit, "cancelled", now, &Json::Null);
                }
                lk(&l).leave(id, now);
                let have = env.dimension();
                (o.on_event)(
                    "wrong_dimension",
                    j::o(vec![("id", j::s(id)), ("have", j::s(&have))]),
                );
                ended = Some(Ended::of("wrong_dimension", units, failed));
                break;
            }
            let stage = r.get("detail").get("stage").str().unwrap_or("");
            if !ok_of(&r)
                && ["rejoin", "gap", "gap_edge", "station"].contains(&stage)
                && !r.get("detail").get("botSide").absent()
            {
                far_fails += 1;
            } else if ok_of(&r) {
                far_fails = 0;
            }
            if far_fails >= 4 && lk(&l).forfeit(id, env.now()) {
                far_fails = 0;
                (o.on_event)(
                    "forfeit",
                    j::o(vec![("id", j::s(id)), ("region", claim.region.clone())]),
                );
            }
            if ok_of(&r) {
                lk(&l).done(id, &claim.region, u.unit, env.now());
                units += 1;
                streak = 0;
                for t in tries.iter_mut() {
                    t.1 = 0;
                }
                env.remember_good();
                continue;
            }
            failed += 1;
            since_audit = AUDIT_EVERY;
            // (JS: `await setImmediate`: one event-loop turn before the next round)
            env.sleep_ms(0.0).await;
            let reason = reason_of(&r);
            let fi = lk(&l).fail(
                id,
                &claim.region,
                u.unit,
                &reason,
                env.now(),
                r.get("detail"),
            );
            if fi.parked {
                (o.on_event)(
                    "parked",
                    j::o(vec![
                        ("id", j::s(id)),
                        ("region", claim.region.clone()),
                        ("unit", j::i(u.unit)),
                        ("reason", j::s(&reason)),
                        ("why", fi.why.clone()),
                        ("detail", r.get("detail").clone()),
                    ]),
                );
            }
            if reason == "died" || reason == "disconnected" {
                lk(&l).leave(id, env.now());
                ended = Some(Ended::of(&reason, units, failed));
                break;
            }
            for rest in &claim.units[ui + 1..] {
                let now = env.now();
                lk(&l).fail(id, &claim.region, rest.unit, "cancelled", now, &Json::Null);
            }
            // stopped by an attack (not by the operator): fight, then claim again
            if reason == "cancelled" && !env.cancel.is_set() && env.guard.is_some() {
                let d = super::guard::defend(env).await;
                (o.on_event)("defend", j::merge(j::o(vec![("id", j::s(id))]), d.clone()));
                if let Some(e) = d
                    .get("ended")
                    .str()
                    .filter(|e| *e == "died" || *e == "disconnected")
                {
                    lk(&l).leave(id, env.now());
                    ended = Some(Ended::of(e, units, failed));
                    break;
                }
                if d.get("fought").num().unwrap_or(0.0) > 0.0 {
                    break;
                }
            }
            let needs = reason == "missing_tool" || reason == "missing_item";
            if needs && recover(o, &mut tries, env, &reason, &r).await {
                break;
            }
            if needs {
                lk(&l).leave(id, env.now());
                let why = format!(
                    "waiting for {}",
                    if reason == "missing_tool" {
                        "a tool"
                    } else {
                        "an item"
                    }
                );
                bring_back(env, id, &why, &mut o.on_event).await;
                let mut e = Ended::of("unhealthy", units, failed);
                e.last = Some(reason.clone());
                ended = Some(e);
                break;
            }
            streak += 1;
            if streak >= MAX_BAD_STREAK {
                lk(&l).leave(id, env.now());
                bring_back(
                    env,
                    id,
                    &format!("{streak} failures in a row ({reason})"),
                    &mut o.on_event,
                )
                .await;
                let mut e = Ended::of("unhealthy", units, failed);
                e.last = Some(reason.clone());
                ended = Some(e);
                break;
            }
            (o.on_event)(
                "recover",
                j::o(vec![
                    ("id", j::s(id)),
                    ("streak", j::i(i64::from(streak))),
                    ("reason", j::s(&reason)),
                ]),
            );
            env.act = Some("recover".into());
            if let Some(f) = job.rescue(env, &reason) {
                let rr = f.await;
                if rr.get("filled").num().unwrap_or(0.0) != 0.0
                    || rr.get("surfaced").bool() == Some(true)
                {
                    (o.on_event)("rescue", j::merge(j::o(vec![("id", j::s(id))]), rr));
                }
            }
            env.recover((streak + 1) as i32, Some(&reason)).await;
            if !(fi.parked || fi.held) {
                env.act = Some("backoff".into());
                let ms = (o.backoff)(streak);
                let mut t = 0.0;
                while t < ms && !env.cancel.is_set() {
                    env.sleep_ms((ms - t).min(500.0)).await;
                    t += 500.0;
                }
            }
            break;
        }
        if ended.is_some() {
            break ended;
        }
    };
    working.store(false, Ordering::SeqCst);
    env.act = None;
    if let Some(e) = out {
        return e;
    }
    lk(&l).leave(id, env.now());
    if let Some(f) = job.cleanup(env) {
        f.await;
    }
    Ended::of("cancelled", units, failed)
}

/// worker.js `audit(full)`: finished units with a leftover go back to pending; the count reopened.
fn audit(job: &mut dyn Job, env: &mut BotEnv, id: &str, full: bool, on: &mut OnEvent) -> usize {
    let now = env.now();
    match job.audit(env, now, full) {
        None => 0,
        Some(Err(e)) => {
            on(
                "audit_failed",
                j::o(vec![
                    ("id", j::s(id)),
                    ("reason", j::s(&e.chars().take(80).collect::<String>())),
                ]),
            );
            0
        }
        Some(Ok(a)) => {
            let (re, gu) = (a.get("reopened").items(), a.get("gaveUp").items());
            if !re.is_empty() || !gu.is_empty() {
                let first = re.first().or(gu.first()).cloned().unwrap_or(Json::Null);
                on(
                    "audit",
                    j::o(vec![
                        ("id", j::s(id)),
                        ("checked", a.get("checked").clone()),
                        ("reopened", j::i(re.len() as i64)),
                        ("gaveUp", j::i(gu.len() as i64)),
                        ("first", first),
                    ]),
                );
            }
            re.len()
        }
    }
}

/// worker.js `bringBack(why)`: a bot that cannot go on is put back on its feet (env.goBack) before it rests.
async fn bring_back(env: &mut BotEnv, id: &str, why: &str, on: &mut OnEvent) {
    let r = env.go_back(why).await;
    on(
        "sent_back",
        j::o(vec![
            ("id", j::s(id)),
            ("ok", j::b(ok_of(&r))),
            ("reason", r.get("reason").clone()),
            ("why", j::s(why)),
        ]),
    );
}

/// worker.js `recover(reason, failed)`: the recovery script for what the bot lacks (at most HANDLER_TRIES runs of one script for one reason
/// in a row). True when it ran to `ok`.
async fn recover(
    o: &mut Opts,
    tries: &mut Vec<(String, u32)>,
    env: &mut BotEnv,
    reason: &str,
    failed: &Json,
) -> bool {
    let Some(sc) = o
        .handlers
        .iter()
        .find(|h| h.0 == reason)
        .and_then(|h| (h.1)(failed))
    else {
        return false;
    };
    let key = format!("{reason}:{}", sc.get("name").str().unwrap_or("undefined"));
    let n = match tries.iter_mut().find(|t| t.0 == key) {
        Some(t) => {
            t.1 += 1;
            t.1
        }
        None => {
            tries.push((key, 1));
            1
        }
    };
    if n > HANDLER_TRIES {
        return false;
    }
    env.act = Some("script".into());
    let out = match super::script::validate(&sc) {
        Ok(v) => super::script::run_script(&v, env, None).await.to_json(),
        Err(e) => j::o(vec![
            ("ok", j::b(false)),
            ("ended", j::s("error")),
            ("reason", j::s(&e.chars().take(80).collect::<String>())),
            ("steps", j::i(0)),
            ("log", j::a(vec![])),
        ]),
    };
    (o.on_event)(
        "script",
        j::o(vec![
            ("id", j::s(&env.me)),
            ("name", sc.get("name").clone()),
            ("reason", j::s(reason)),
            ("ended", out.get("ended").clone()),
            ("ok", out.get("ok").clone()),
            ("steps", out.get("steps").clone()),
            ("log", out.get("log").clone()),
        ]),
    );
    ok_of(&out)
}

/// worker.js `endPass()`: the job's end (its cleanup; nav's sweep), again after a death or while this bot's fresh movement blocks remain,
/// up to three rounds.
async fn end_pass(job: &mut dyn Job, env: &mut BotEnv, id: &str, on: &mut OnEvent) {
    const MOVES: [&str; 4] = ["pillar", "bridge", "scaffold", "reflex"];
    for round in 0..3 {
        let deaths0 = env.io.sig().deaths;
        let t0 = env.now();
        if let Some(f) = job.cleanup(env) {
            f.await;
        }
        let died = env.io.sig().deaths > deaths0;
        if !died && env.work.settings.nav {
            let _ = crate::nav::go::sweep(env, 60, f64::INFINITY).await;
        }
        let fresh = match &env.work.ws {
            Some(ws) => {
                let me = env.me.clone();
                crate::work::shared::read(&ws.temps)
                    .list(|r| {
                        r.by.as_deref() == Some(me.as_str())
                            && MOVES.contains(&&*r.kind)
                            && r.at >= t0
                    })
                    .len()
            }
            None => 0,
        };
        if env.cancel.is_set() || (!died && fresh == 0) {
            return;
        }
        if !died {
            on(
                "end_again",
                j::o(vec![
                    ("id", j::s(id)),
                    ("round", j::i(round + 1)),
                    ("fresh", j::i(fresh as i64)),
                ]),
            );
            continue;
        }
        on(
            "end_after_death",
            j::o(vec![("id", j::s(id)), ("round", j::i(round + 1))]),
        );
        // the respawn (at most 30 s), then 2 s
        let t = env.now();
        while env.now() - t < 30000.0 && !env.io.bot().alive() {
            env.sleep_ms(250.0).await;
        }
        env.sleep_ms(2000.0).await;
    }
}

/// The `moved` hook type re-exported for job drivers.
pub type MovedHook = Moved;
