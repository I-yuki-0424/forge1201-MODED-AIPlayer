//! Jobs across a host restart and the bots' way back to their jobs (unit a3c): service/index.js `restore()` with jobs.js `_rebuild(j)` for
//! the build and pit jobs (construct jobs: construct.rs `construct_restore`), workers.js `_resume(rec)` for a bot that comes online,
//! jobs.js `assign` / `unassign` / `unassignMany`, workers.js `resumeBot`, and `startJob` / `pauseJob` of a build job (a restored job that
//! comes back paused must be startable again).
//!
//! As JS: a job that was running comes back running when the setting `resumeJobs` is not off, else paused; finished and cancelled stay;
//! its crew (`bots`) and the bots' posts (`homes`, the ledger's `adopt`) come back, and its bots work again as soon as they are online.
//! Beyond JS (the brief of unit a3c): the ledger's done units are kept as well (`done`: region -> ranges `[first, last]`), so the progress
//! survives the restart; a gated layer (a pit) is still read again before the front moves past it, so the world stays the truth. JS
//! ignores the extra key (a console can still switch between BOT_RUNTIME=js and rust on the same data).

use super::builder::{build_view, BBot, BJob, LEASE_MS, MAX_FILE};
use super::pit::{PJob, Todo};
use super::proto::{bot_name_ok, nbt_name_ok, Error};
use super::{lock, wall, Inner, Service};
use crate::proto::json::Json;
use crate::skills::runner::{j, Cancel};
use crate::work::builder::cells::Abs;
use crate::work::builder::job::{create_build_job, ledger_opts, lk, Shared};
use crate::work::builder::plan;
use crate::work::jobs::blueprint;
use crate::work::jobs::crew::Ledger as Crew;
use crate::work::jobs::pit::{Method, PitBox};
use crate::work::jobs::pit_job::{create_pit_job, pit_ledger, PitOpts};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// The most bots a restored job keeps, the most ranges per region read back.
const MAX_CREW: usize = 64;
const MAX_RANGES: usize = 100_000;
/// jobs.js ACTIVE
const ACTIVE: [&str; 3] = ["running", "paused", "ready"];

/// The bot names of a saved list (`bots`), checked and distinct.
pub fn names_of(v: &Json) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for b in v.items() {
        if let Some(s) = b.str().filter(|s| bot_name_ok(s)) {
            if !out.iter().any(|x| x == s) && out.len() < MAX_CREW {
                out.push(s.to_string());
            }
        }
    }
    out
}

/// jobs.js: `finished` and `cancelled` stay, `running` comes back running when resuming, everything else paused.
pub fn state_after(was: &str, resume: bool) -> &'static str {
    match was {
        "finished" => "finished",
        "cancelled" => "cancelled",
        "running" if resume => "running",
        _ => "paused",
    }
}

/// The ledger's posts (`ledger.homes()`, the JS object).
pub fn homes_json<M: Clone>(l: &Crew<M>) -> Json {
    Json::Obj(l.homes().into_iter().map(|(b, r)| (b, j::s(&r))).collect())
}

/// The ledger's done units: `{region: [[first, last], ...]}`.
pub fn done_json<M: Clone>(l: &Crew<M>) -> Json {
    Json::Obj(
        l.done_ranges()
            .into_iter()
            .map(|(r, rs)| {
                let a = rs
                    .iter()
                    .map(|x| j::a(vec![j::i(x[0] as i64), j::i(x[1] as i64)]))
                    .collect();
                (r, j::a(a))
            })
            .collect(),
    )
}

/// A saved job's `homes` and `done` back into its fresh ledger (closed: known regions only, bot names checked, units in range).
/// Returns (posts adopted, units marked done).
pub fn adopt_saved<M: Clone>(l: &mut Crew<M>, jj: &Json) -> (usize, usize) {
    let homes: Vec<(String, String)> = match jj.get("homes") {
        Json::Obj(o) => o
            .iter()
            .filter(|(n, _)| bot_name_ok(n))
            .filter_map(|(n, r)| r.str().map(|r| (n.clone(), r.to_string())))
            .take(MAX_CREW)
            .collect(),
        _ => Vec::new(),
    };
    let posts = if homes.is_empty() {
        0
    } else {
        l.adopt(&homes, None)
    };
    let mut units = 0;
    if let Json::Obj(o) = jj.get("done") {
        for (rid, rs) in o {
            let Some(n) = l.regions.get(rid).map(|r| r.n) else {
                continue;
            };
            let mut list = Vec::new();
            for x in rs.items().iter().take(MAX_RANGES) {
                let ab = x.items();
                let (Some(a), Some(b)) = (
                    ab.first().and_then(Json::int),
                    ab.get(1).and_then(Json::int),
                ) else {
                    continue;
                };
                if a < 0 || b < a || a as usize >= n {
                    continue;
                }
                list.extend(a as usize..=(b as usize).min(n - 1));
            }
            units += l.restore_done(rid, &list);
        }
    }
    (posts, units)
}

/// A build job as state.json keeps it (jobs.js's saved shape, plus `done`).
pub fn build_saved(jb: &BJob) -> Json {
    let l = lk(&jb.sh.ledger);
    j::o(vec![
        ("id", j::s(&jb.id)),
        ("kind", j::s("build")),
        ("name", j::s(&jb.name)),
        ("spec", jb.spec.clone()),
        ("state", j::s(&jb.state)),
        ("created", j::n(jb.created)),
        (
            "bots",
            j::a(jb.bots.iter().map(|b| j::s(&b.name)).collect()),
        ),
        ("homes", homes_json(&l)),
        ("done", done_json(&l)),
    ])
}

/// A pit job's `homes` and `done` (appended to pit.rs's saved shape).
pub fn pit_progress(jb: &PJob) -> Vec<(&'static str, Json)> {
    let l = lock(&jb.job.ledger);
    vec![
        ("homes", homes_json(&l.inner)),
        ("done", done_json(&l.inner)),
    ]
}

/// A build bot record with nothing running.
pub fn new_bbot(name: &str) -> BBot {
    BBot {
        name: name.to_string(),
        order: 0,
        cancel: Cancel::default(),
        running: false,
        ended: None,
        last: None,
        resume_at: None,
        cool: 0,
        retired: None,
        idle_since: None,
        auto_tries: 0,
    }
}

/// A saved pit spec's box, checked as createPit checks it (sides, depth).
pub fn pit_box_of(spec: &Json) -> Result<PitBox, Error> {
    let b = PitBox::of(spec.get("box")).map_err(Error::invalid)?;
    let ok = b.x0 <= b.x1
        && b.z0 <= b.z1
        && b.bottom <= b.top
        && i64::from(b.x1) - i64::from(b.x0) < super::pit::MAX_SIDE
        && i64::from(b.z1) - i64::from(b.z0) < super::pit::MAX_SIDE
        && i64::from(b.top) - i64::from(b.bottom) < super::pit::MAX_DEPTH;
    if ok {
        Ok(b)
    } else {
        Err(Error::invalid("spec.box: not a pit box"))
    }
}

impl Service {
    /// The build jobs as state.json keeps them.
    pub(super) fn builds_saved(&self) -> Vec<Json> {
        lock(&self.builds).jobs.iter().map(build_saved).collect()
    }

    /// jobs.js `_rebuild(j)` for the build and pit jobs of state.json; the other kinds are returned (kept as they were).
    pub(super) fn jobs_restore(&self, jobs: Vec<Json>, resume: bool) -> Vec<Json> {
        let mut rest = Vec::new();
        for jj in jobs {
            let kind = jj.get("kind").str().unwrap_or("").to_string();
            let id = jj.get("id").str().unwrap_or("").to_string();
            let r = match kind.as_str() {
                "build" => self.build_restore(&jj, resume),
                "pit" => self.pit_restore(&jj, resume),
                _ => {
                    rest.push(jj);
                    continue;
                }
            };
            match r {
                Ok(line) => self.note("info", &line),
                Err(e) => self.note("warn", &format!("job {id} not restored: {}", e.msg)),
            }
        }
        rest
    }

    /// A build job's blueprint (`jobs/<file>`) and its ledger, as `build_from` makes them.
    fn build_shared(&self, spec: &Json) -> Result<(Arc<Shared>, Json), Error> {
        let file = spec.get("file").str().unwrap_or("");
        if !nbt_name_ok(file) {
            return Err(Error::invalid("spec.file: a structure file name"));
        }
        let o = spec.get("origin");
        let c = |k: &str| super::proto::int_in(o.get(k), -30_000_000, 30_000_000, "spec.origin");
        let origin = [c("x")? as i32, c("y")? as i32, c("z")? as i32];
        let p = self.cfg.data.join("jobs").join(file);
        let meta = std::fs::metadata(&p)
            .map_err(|_| Error::new("not_found", format!("no file jobs/{file}")))?;
        if meta.len() > MAX_FILE {
            return Err(Error::invalid(format!(
                "jobs/{file}: larger than {MAX_FILE} bytes"
            )));
        }
        let buf =
            std::fs::read(&p).map_err(|e| Error::new("internal", format!("jobs/{file}: {e}")))?;
        let bp = blueprint::read(&buf)
            .map_err(|e| Error::invalid(format!("not a usable structure: {e:?}")))?;
        let cells: Vec<Abs> = blueprint::cells(&bp)
            .into_iter()
            .map(|c| Abs {
                p: [c.x, c.y, c.z],
                block: c.block,
                props: c.props,
            })
            .collect();
        let zones = spec.get("zones").int().unwrap_or(1).clamp(1, 8);
        let mode = crate::work::builder::order::Mode::of(spec.get("mode").str().unwrap_or("area"));
        let window = spec.get("window").int().unwrap_or(0).clamp(0, 64);
        let po = plan::Opts {
            zones: zones as f64,
            mode,
            window: window as f64,
            weights: crate::work::builder::policy::from_env(std::path::Path::new(".")),
            ..plan::Opts::default()
        };
        let clocks = self.clocks;
        let clock: crate::work::builder::job::Clock = Arc::new(move || clocks.wall());
        let sh = create_build_job(&cells, origin, ledger_opts(LEASE_MS, Some(6.0)), &po, clock)
            .map_err(Error::invalid)?;
        let pl = &sh.core.plan;
        let summary = j::o(vec![
            ("size", j::arr3(bp.size)),
            ("count", j::i(pl.count as i64)),
            (
                "unsupported",
                j::a(pl.unsupported.iter().map(|s| j::s(s)).collect()),
            ),
            (
                "materials",
                Json::Obj(
                    pl.materials
                        .iter()
                        .map(|(k, v)| (k.clone(), j::n(*v)))
                        .collect(),
                ),
            ),
            (
                "skipped",
                j::o(vec![
                    ("flow", j::i(pl.skipped.flow as i64)),
                    ("derived", j::i(pl.skipped.derived as i64)),
                    ("unbuildable", j::i(pl.skipped.unbuildable as i64)),
                ]),
            ),
        ]);
        Ok((sh, summary))
    }

    fn build_restore(&self, jj: &Json, resume: bool) -> Result<String, Error> {
        let id = jj.get("id").str().unwrap_or("");
        if id.is_empty() || self.is_build(id) {
            return Err(Error::invalid("no id, or a job with that id exists"));
        }
        let spec = jj.get("spec");
        let (sh, summary) = self.build_shared(spec)?;
        let (posts, units) = adopt_saved(&mut lk(&sh.ledger), jj);
        let state = state_after(jj.get("state").str().unwrap_or(""), resume);
        let created = jj.get("created").num().unwrap_or(0.0);
        let dim = spec.get("dim").str().map(str::to_string);
        let jb = BJob {
            id: id.to_string(),
            name: jj
                .get("name")
                .str()
                .unwrap_or("build")
                .chars()
                .take(60)
                .collect(),
            spec: spec.clone(),
            summary,
            state: state.into(),
            created,
            started: created,
            ended: None,
            sh,
            bots: names_of(jj.get("bots"))
                .iter()
                .map(|n| new_bbot(n))
                .collect(),
            repairs: 0,
            repair_at: None,
            diff: None,
            dim,
            recent: Arc::new(Mutex::new(VecDeque::new())),
            pushed: state.into(),
        };
        let n = jb.bots.len();
        lock(&self.builds).jobs.push(jb);
        Ok(format!(
            "job {id} restored: build, {state}, {n} bots, {posts} posts, {units} units done"
        ))
    }

    fn pit_restore(&self, jj: &Json, resume: bool) -> Result<String, Error> {
        let id = jj.get("id").str().unwrap_or("");
        if id.is_empty() || lock(&self.pits).get(id).is_some() {
            return Err(Error::invalid("no id, or a job with that id exists"));
        }
        let spec = jj.get("spec");
        let bx = pit_box_of(spec)?;
        let lanes = spec.get("lanes").int().unwrap_or(0).clamp(0, 32);
        let method = Method::parse(spec.get("method").str().unwrap_or("rows"))
            .ok_or_else(|| Error::invalid("spec.method: expert, sweep or rows"))?;
        let road = match spec.get("road") {
            Json::Bool(b) => *b,
            v if v.is_null() || v.absent() => true,
            v => v.num().is_some_and(|x| x != 0.0) || v.str().is_some_and(|s| !s.is_empty()),
        };
        let plants = spec.get("plants").bool() == Some(true);
        let dim = match spec.get("dim").str() {
            Some(d) if !d.is_empty() => {
                crate::work::world::dimensions::need(Some(d), d).map_err(Error::invalid)?
            }
            _ => "overworld".to_string(),
        };
        let clocks = self.clocks;
        let clock: crate::build::ledger::Clock = Arc::new(move || clocks.wall());
        let job = create_pit_job(
            &bx,
            &PitOpts {
                lanes: lanes as usize,
                method,
                tile: crate::work::jobs::pit::TILE,
                road,
                plants,
            },
            |plan| pit_ledger(plan, clock),
        )
        .map_err(Error::invalid)?;
        let (posts, units) = adopt_saved(&mut lock(&job.ledger).inner, jj);
        let state = state_after(jj.get("state").str().unwrap_or(""), resume);
        // _pitPolicy(depot)
        let depot = spec.get("depot");
        let mut pol = Vec::new();
        if matches!(depot, Json::Obj(_)) {
            pol.push(("depot", depot.clone()));
            pol.push(("storeMin", depot.get("minValue").clone()));
        }
        let discard = lock(&self.inner).settings.get("discardWorn").bool() != Some(false);
        pol.push(("discardWorn", j::b(discard)));
        let bots = names_of(jj.get("bots"));
        let n = bots.len();
        let jb = PJob {
            id: id.to_string(),
            name: jj
                .get("name")
                .str()
                .unwrap_or("pit")
                .chars()
                .take(60)
                .collect(),
            spec: spec.clone(),
            bx,
            dim: Some(dim),
            state: state.into(),
            created: jj.get("created").num().unwrap_or(0.0),
            started: (state != "paused").then(wall),
            ended: None,
            crew: bots.clone(),
            bots,
            job,
            policy: j::o(pol),
            repairs: 0,
            repair_at: None,
            auto: None,
            recent: VecDeque::new(),
            events: Arc::new(Mutex::new(VecDeque::new())),
            dump_queue: VecDeque::new(),
        };
        lock(&self.pits).jobs.push(jb);
        Ok(format!(
            "job {id} restored: pit, {state}, {n} bots, {posts} posts, {units} units done"
        ))
    }

    /// workers.js `_resume(rec)` for the pit and build jobs of the bots that came online (bots.js: on `spawn`). A worker still recorded
    /// went with the old connection (a bot comes online only on a new one): it is replaced.
    pub(super) fn jobs_resume(&self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let mut todo = Todo::default();
        let mut lines = Vec::new();
        {
            let mut g = lock(&self.inner);
            {
                let mut p = lock(&self.pits);
                for n in names {
                    if let Some(pb) = p.bots.get_mut(n) {
                        if pb.worker.as_ref().is_some_and(|w| !w.dump) {
                            pb.worker = None;
                        }
                    }
                    self.pit_resume(&mut g, &mut p, n, &mut todo);
                }
                self.pit_apply(&mut g, &mut p, &mut todo);
            }
            let mut r = lock(&self.builds);
            for jb in r.jobs.iter_mut().filter(|j| j.state == "running") {
                for bi in 0..jb.bots.len() {
                    let b = &jb.bots[bi];
                    if !names.contains(&b.name) || b.retired.is_some() {
                        continue;
                    }
                    let mine = g
                        .bots
                        .get(&b.name)
                        .is_some_and(|rec| rec.job.str() == Some(jb.id.as_str()));
                    if mine && self.order_worker(&mut g, jb, bi) {
                        lines.push(format!("job {}: {} back to work", jb.id, jb.bots[bi].name));
                    }
                }
            }
        }
        self.pit_notes(todo);
        for l in lines {
            self.note("info", &l);
        }
    }

    /// The state of a job of any kind (None: no such job).
    fn job_state(&self, id: &str) -> Option<String> {
        if let Some(j) = lock(&self.pits).get(id) {
            return Some(j.state.clone());
        }
        if let Some(j) = lock(&self.builds).jobs.iter().find(|j| j.id == id) {
            return Some(j.state.clone());
        }
        lock(&self.constructs).get(id).map(|j| j.state.clone())
    }

    /// Is `id` a job of the host (rebuilt, or kept as it was)?
    pub(super) fn job_known(&self, id: &str) -> bool {
        self.job_state(id).is_some()
            || lock(&self.inner)
                .jobs
                .iter()
                .any(|j| j.get("id").str() == Some(id))
    }

    /// jobs.js `assign(id, names)`: the job must be active; each bot exists and works on no other active job; running: their workers start.
    pub(super) fn assign(&self, id: &str, names: &[String]) -> Result<Json, Error> {
        let state = self
            .job_state(id)
            .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
        if !ACTIVE.contains(&state.as_str()) {
            return Err(Error::new("conflict", format!("job is {state}")));
        }
        let other: Vec<(String, Option<String>)> = {
            let g = lock(&self.inner);
            let mut v = Vec::new();
            for n in names {
                let Some(r) = g.bots.get(n) else {
                    return Err(Error::new("not_found", format!("no bot {n}")));
                };
                v.push((
                    n.clone(),
                    r.job.str().filter(|j| *j != id).map(str::to_string),
                ));
            }
            v
        };
        for (n, o) in &other {
            if let Some(o) = o {
                if self
                    .job_state(o)
                    .is_some_and(|s| ACTIVE.contains(&s.as_str()))
                {
                    return Err(Error::new("conflict", format!("bot {n} works on {o}")));
                }
            }
        }
        let running = state == "running";
        let mut todo = Todo::default();
        let v = {
            let mut g = lock(&self.inner);
            let mut p = lock(&self.pits);
            if p.get(id).is_some() {
                for n in names {
                    self.pit_assign(&mut g, &mut p, id, n);
                    if running {
                        self.pit_resume(&mut g, &mut p, n, &mut todo);
                    }
                }
                self.pit_apply(&mut g, &mut p, &mut todo);
                Service::dirty(&mut g);
                p.get(id).map(|jb| self.pit_view(&g, &p, jb, wall(), false))
            } else {
                None
            }
        };
        let v = match v {
            Some(v) => v,
            None if self.is_build(id) => {
                let mut g = lock(&self.inner);
                let mut r = lock(&self.builds);
                let jb = r
                    .jobs
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
                for n in names {
                    if let Some(rec) = g.bots.get_mut(n) {
                        rec.job = j::s(id);
                    }
                    let bi = match jb.bots.iter().position(|b| b.name == *n) {
                        Some(i) => i,
                        None => {
                            jb.bots.push(new_bbot(n));
                            jb.bots.len() - 1
                        }
                    };
                    jb.bots[bi].retired = None;
                    if running && !jb.bots[bi].running {
                        self.order_worker(&mut g, jb, bi);
                    }
                }
                Service::dirty(&mut g);
                build_view(jb, false)
            }
            None => {
                let sites = {
                    let c = lock(&self.constructs);
                    let d = c
                        .get(id)
                        .and_then(|j| j.spec.get("dim").str().map(str::to_string))
                        .unwrap_or_else(|| "overworld".into());
                    drop(c);
                    self.supply_sites(&d)
                };
                let mut g = lock(&self.inner);
                let mut c = lock(&self.constructs);
                let jl = c.lines.clone();
                let jb = c
                    .jobs
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
                for n in names {
                    if let Some(rec) = g.bots.get_mut(n) {
                        rec.job = j::s(id);
                    }
                    if !jb.members.contains(n) {
                        jb.members.push(n.clone());
                    }
                    let live = jb.bots.iter().any(|b| b.name == *n && b.ended.is_none());
                    if running && !live {
                        self.order_drive(&mut g, jb, n, &sites, &jl);
                    }
                }
                Service::dirty(&mut g);
                super::construct::view(jb)
            }
        };
        self.pit_notes(todo);
        Ok(v)
    }

    /// jobs.js `unassign(id, name)` / `unassignMany(id, names)`: the bots leave the crew; a bot whose job it was is freed and its worker stops.
    pub(super) fn unassign(&self, id: &str, names: &[String]) -> Result<Json, Error> {
        if self.job_state(id).is_none() {
            return Err(Error::new("not_found", format!("no job {id}")));
        }
        let mut g = lock(&self.inner);
        let free = |g: &mut Inner, n: &str| -> bool {
            match g.bots.get_mut(n) {
                Some(rec) if rec.job.str() == Some(id) => {
                    rec.job = Json::Null;
                    true
                }
                _ => false,
            }
        };
        let v = {
            let mut p = lock(&self.pits);
            if p.get(id).is_some() {
                for n in names {
                    if let Some(jb) = p.jobs.iter_mut().find(|j| j.id == id) {
                        jb.bots.retain(|b| b != n);
                    }
                    if free(&mut g, n) {
                        if let Some(w) = p.bots.get(n).and_then(|b| b.worker.as_ref()) {
                            w.cancel.cancel();
                        }
                    }
                }
                p.get(id).map(|jb| self.pit_view(&g, &p, jb, wall(), false))
            } else {
                None
            }
        };
        let v = match v {
            Some(v) => v,
            None if self.is_build(id) => {
                let mut r = lock(&self.builds);
                let jb = r
                    .jobs
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
                for n in names {
                    if let Some(i) = jb.bots.iter().position(|b| b.name == *n) {
                        let b = jb.bots.remove(i);
                        if free(&mut g, n) {
                            b.cancel.cancel();
                        }
                    }
                }
                build_view(jb, false)
            }
            None => {
                let mut c = lock(&self.constructs);
                let jb = c
                    .jobs
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
                for n in names {
                    jb.members.retain(|b| b != n);
                    if free(&mut g, n) {
                        for b in jb.bots.iter().filter(|b| b.name == *n) {
                            b.cancel.cancel();
                        }
                    }
                }
                super::construct::view(jb)
            }
        };
        Service::dirty(&mut g);
        Ok(v)
    }

    /// workers.js `resumeBot(name)`: un-retire a bot (after a kit, materials, a look in the game) and put it back to work.
    pub(super) fn resume_bot(&self, name: &str) -> Result<Json, Error> {
        let mut todo = Todo::default();
        let job = {
            let g = lock(&self.inner);
            let r = g
                .bots
                .get(name)
                .ok_or_else(|| Error::new("not_found", format!("no bot {name}")))?;
            r.job.str().map(str::to_string)
        };
        {
            let mut g = lock(&self.inner);
            {
                let mut p = lock(&self.pits);
                if let Some(pb) = p.bots.get_mut(name) {
                    pb.retired = None;
                    pb.missing = None;
                    pb.wait_for = None;
                    pb.fixes = 0;
                    pb.cool = 0;
                    pb.cool_at = None;
                }
                self.pit_resume(&mut g, &mut p, name, &mut todo);
                self.pit_apply(&mut g, &mut p, &mut todo);
            }
            let mut r = lock(&self.builds);
            for jb in r.jobs.iter_mut() {
                let Some(bi) = jb.bots.iter().position(|b| b.name == name) else {
                    continue;
                };
                let b = &mut jb.bots[bi];
                b.retired = None;
                b.cool = 0;
                if jb.state == "running" && job.as_deref() == Some(jb.id.as_str()) && !b.running {
                    self.order_worker(&mut g, jb, bi);
                }
            }
            Service::dirty(&mut g);
        }
        self.pit_notes(todo);
        self.construct_resume(&[name.to_string()]);
        let g = lock(&self.inner);
        let r = g
            .bots
            .get(name)
            .ok_or_else(|| Error::new("not_found", format!("no bot {name}")))?;
        Ok(self.view(&g, r))
    }

    /// jobs.js `startJob(id)` of a build job (a paused one: after a restart with `resumeJobs` off, or a pause): its bots work again.
    pub(super) fn build_start(&self, id: &str) -> Result<Json, Error> {
        let mut g = lock(&self.inner);
        let mut r = lock(&self.builds);
        let jb = r
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
        if !["ready", "paused"].contains(&jb.state.as_str()) {
            return Err(Error::new("conflict", format!("job is {}", jb.state)));
        }
        if jb.bots.is_empty() {
            return Err(Error::new("conflict", "no bots assigned"));
        }
        jb.state = "running".into();
        for bi in 0..jb.bots.len() {
            let n = jb.bots[bi].name.clone();
            if let Some(rec) = g.bots.get_mut(&n) {
                if rec.job.is_null() {
                    rec.job = j::s(id);
                }
            }
            let b = &jb.bots[bi];
            if !b.running || b.cancel.is_set() {
                self.order_worker(&mut g, jb, bi);
            }
        }
        Service::dirty(&mut g);
        Ok(build_view(jb, false))
    }

    /// jobs.js `pauseJob(id)` of a build job: its workers stop, the job is `paused`.
    pub(super) fn build_pause(&self, id: &str) -> Result<Json, Error> {
        let mut g = lock(&self.inner);
        let mut r = lock(&self.builds);
        let jb = r
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
        if jb.state != "running" {
            return Err(Error::new("conflict", format!("job is {}", jb.state)));
        }
        jb.state = "paused".into();
        for b in &mut jb.bots {
            b.cancel.cancel();
            b.resume_at = None;
        }
        Service::dirty(&mut g);
        Ok(build_view(jb, false))
    }

    /// jobs.js `startJob(id)` of a paused construct job: its crew gets drives again (the build resumes with a survey: the world is the truth).
    pub(super) fn construct_start(&self, id: &str) -> Result<Json, Error> {
        let members = {
            let mut g = lock(&self.inner);
            let mut c = lock(&self.constructs);
            let jb = c
                .jobs
                .iter_mut()
                .find(|j| j.id == id)
                .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
            if !["ready", "paused"].contains(&jb.state.as_str()) {
                return Err(Error::new("conflict", format!("job is {}", jb.state)));
            }
            jb.state = "running".into();
            for n in &jb.members {
                if let Some(rec) = g.bots.get_mut(n) {
                    if rec.job.is_null() {
                        rec.job = j::s(id);
                    }
                }
            }
            Service::dirty(&mut g);
            jb.members.clone()
        };
        self.construct_resume(&members);
        let c = lock(&self.constructs);
        let jb = c
            .get(id)
            .ok_or_else(|| Error::new("not_found", format!("no job {id}")))?;
        Ok(super::construct::view(jb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::jobs::pit_job::CrewPit;

    fn pit(lanes: usize) -> CrewPit {
        let bx = PitBox {
            x0: 0,
            z0: 0,
            x1: 15,
            z1: 15,
            top: 70,
            bottom: 67,
        };
        let clock: crate::build::ledger::Clock = Arc::new(|| 1000.0);
        create_pit_job(
            &bx,
            &PitOpts {
                lanes,
                method: Method::Rows,
                tile: crate::work::jobs::pit::TILE,
                road: true,
                plants: false,
            },
            |plan| pit_ledger(plan, clock),
        )
        .expect("pit")
    }

    /// The saved shape of a ledger (posts and done units), through JSON text as state.json holds it.
    fn saved_of<M: Clone>(l: &Crew<M>) -> Json {
        let v = j::o(vec![("homes", homes_json(l)), ("done", done_json(l))]);
        Json::parse(&v.to_string()).expect("json")
    }

    #[test]
    fn a3c_pit_progress_round_trips() {
        let a = pit(1);
        {
            let mut l = lock(&a.ledger);
            let rid = l
                .inner
                .regions
                .values()
                .next()
                .map(|r| r.id.clone())
                .expect("region");
            for u in [0, 1, 2, 5, 6, 20] {
                l.inner.done("Pit1", &rid, u, 1000.0);
            }
            assert_eq!(
                l.inner.adopt(&[("Pit1".into(), rid.clone())], Some(1000.0)),
                1
            );
        }
        let saved = saved_of(&lock(&a.ledger).inner);
        assert_eq!(
            saved.get("done").to_string(),
            r#"{"c0_0":[[0,2],[5,6],[20,20]]}"#
        );
        assert_eq!(saved.get("homes").to_string(), r#"{"Pit1":"c0_0"}"#);
        let b = pit(1);
        let (posts, units) = adopt_saved(&mut lock(&b.ledger).inner, &saved);
        assert_eq!((posts, units), (1, 6));
        let (la, lb) = (lock(&a.ledger), lock(&b.ledger));
        assert_eq!(la.inner.done_ranges(), lb.inner.done_ranges());
        assert_eq!(la.inner.homes(), lb.inner.homes());
        assert_eq!(
            la.inner.progress().to_json().to_string(),
            lb.inner.progress().to_json().to_string()
        );
    }

    #[test]
    fn a3c_gated_layer_is_read_again_after_restore() {
        // a pit layer whose rows are all done waits for its check (the world is the truth) before the front moves on
        let b = pit(1);
        let mut l = lock(&b.ledger);
        let rows = l
            .inner
            .regions
            .values()
            .next()
            .map(|r| r.rows)
            .expect("region");
        let saved =
            Json::parse(&format!(r#"{{"done":{{"c0_0":[[0,{}]]}}}}"#, rows - 1)).expect("json");
        assert_eq!(adopt_saved(&mut l.inner, &saved), (0, rows));
        let r = l.inner.regions.values().next().expect("region");
        assert_eq!((r.front, r.settled[0]), (0, rows as i32));
        let c = l
            .inner
            .need_check("Pit1", 1000.0)
            .expect("a check of layer 0");
        assert_eq!(c.layer, 0);
    }

    #[test]
    fn a3c_adopt_refuses_what_does_not_fit() {
        let b = pit(1);
        let mut l = lock(&b.ledger);
        let n = l
            .inner
            .regions
            .values()
            .next()
            .map(|r| r.n)
            .expect("region");
        let bad = Json::parse(&format!(
            r#"{{"homes":{{"no":"c0_0","Pit1":"c9_9","Pit2":7,"Pit3":"c0_0"}},"done":{{"c9_9":[[0,3]],"c0_0":[[-1,2],[5,3],[{n},{}],"x",[1],[3,3],[3,3],[{},{}]]}}}}"#,
            n + 5,
            n - 1,
            n + 99
        ))
        .expect("json");
        // only Pit3's post; only unit 3 (once) and the last unit (a range clipped to the region)
        assert_eq!(adopt_saved(&mut l.inner, &bad), (1, 2));
        assert_eq!(
            l.inner.done_ranges(),
            vec![("c0_0".to_string(), vec![[3, 3], [n - 1, n - 1]])]
        );
        // not an object: nothing
        assert_eq!(
            adopt_saved(
                &mut l.inner,
                &Json::parse(r#"{"homes":[1],"done":"x"}"#).expect("json")
            ),
            (0, 0)
        );
    }

    #[test]
    fn a3c_build_progress_round_trips() {
        let cells: Vec<Abs> = (0..4)
            .flat_map(|x| {
                (0..4).map(move |z| Abs {
                    p: [x, 0, z],
                    block: "stone".into(),
                    props: Vec::new(),
                })
            })
            .collect();
        let mk = || {
            let clock: crate::work::builder::job::Clock = Arc::new(|| 1000.0);
            create_build_job(
                &cells,
                [100, 64, 100],
                ledger_opts(LEASE_MS, Some(6.0)),
                &plan::Opts::default(),
                clock,
            )
            .expect("build")
        };
        let a = mk();
        let saved = {
            let mut l = lk(&a.ledger);
            // the first unit of every region (and the last one where a region has more)
            let all: Vec<(String, usize)> =
                l.regions.values().map(|r| (r.id.clone(), r.n)).collect();
            assert!(!all.is_empty());
            for (rid, n) in &all {
                l.done("Bd1", rid, 0, 1000.0);
                l.done("Bd1", rid, n - 1, 1000.0);
            }
            saved_of(&l)
        };
        let b = mk();
        let (_, units) = adopt_saved(&mut lk(&b.ledger), &saved);
        assert_eq!(units as f64, lk(&a.ledger).progress().done);
        assert!(units >= 1);
        assert_eq!(lk(&a.ledger).done_ranges(), lk(&b.ledger).done_ranges());
        assert_eq!(
            lk(&a.ledger).progress().to_json().to_string(),
            lk(&b.ledger).progress().to_json().to_string()
        );
    }

    #[test]
    fn a3c_states_and_names_as_js() {
        assert_eq!(state_after("running", true), "running");
        assert_eq!(state_after("running", false), "paused");
        assert_eq!(state_after("ready", true), "paused");
        assert_eq!(state_after("finished", true), "finished");
        assert_eq!(state_after("cancelled", false), "cancelled");
        assert_eq!(state_after("", true), "paused");
        let v = Json::parse(r#"["Bd1","Bd1","x","../etc",7,"Bd_2"]"#).expect("json");
        assert_eq!(names_of(&v), vec!["Bd1".to_string(), "Bd_2".to_string()]);
    }

    #[test]
    fn a3c_saved_pit_box_is_checked() {
        let ok = Json::parse(r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":70,"bottom":60}}"#)
            .expect("json");
        assert!(pit_box_of(&ok).is_ok());
        for b in [
            r#"{"box":{"x0":15,"z0":0,"x1":0,"z1":15,"top":70,"bottom":60}}"#,
            r#"{"box":{"x0":0,"z0":0,"x1":5000,"z1":15,"top":70,"bottom":60}}"#,
            r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":-64,"bottom":319}}"#,
            r#"{"box":{"x0":0,"z0":0,"x1":15,"z1":15,"top":1000,"bottom":-64}}"#,
            r#"{"box":{"x0":0.5,"z0":0,"x1":15,"z1":15,"top":70,"bottom":60}}"#,
            r#"{"box":null}"#,
        ] {
            assert!(pit_box_of(&Json::parse(b).expect("json")).is_err(), "{b}");
        }
    }

    #[test]
    fn a3c_wire_assign_unassign_resume_bot() {
        use super::super::proto::{parse, Method};
        let req = |m: &str, a: &str| format!(r#"{{"v":1,"id":3,"m":"{m}","a":{a}}}"#);
        assert_eq!(
            parse(&req("assign", r#"{"id":"j3","bots":["Bd1","Bd2"]}"#))
                .map(|r| r.m)
                .ok(),
            Some(Method::Assign {
                id: "j3".into(),
                bots: vec!["Bd1".into(), "Bd2".into()]
            })
        );
        assert_eq!(
            parse(&req("unassign", r#"{"id":"j3","bots":["Bd1"]}"#))
                .map(|r| r.m)
                .ok(),
            Some(Method::Unassign {
                id: "j3".into(),
                bots: vec!["Bd1".into()]
            })
        );
        assert_eq!(
            parse(&req("resume_bot", r#"{"name":"Bd1"}"#))
                .map(|r| r.m)
                .ok(),
            Some(Method::ResumeBot { name: "Bd1".into() })
        );
        for (m, a) in [
            ("assign", r#"{"id":"j3","bots":[]}"#),
            ("assign", r#"{"id":"j3","bots":["Bd1","Bd1"]}"#),
            ("assign", r#"{"id":"../j3","bots":["Bd1"]}"#),
            ("assign", r#"{"id":"j3","bots":["a b"]}"#),
            ("assign", r#"{"id":"j3","bots":"Bd1"}"#),
            ("assign", r#"{"id":"j3","bots":["Bd1"],"x":1}"#),
            ("unassign", r#"{"bots":["Bd1"]}"#),
            ("unassign", r#"{"id":7,"bots":["Bd1"]}"#),
            ("resume_bot", r#"{"name":"x"}"#),
            ("resume_bot", r#"{"name":"Bd1","job":"j3"}"#),
            ("resume_bot", "[]"),
        ] {
            let r = parse(&req(m, a));
            assert!(r.is_err(), "{m} {a}: {r:?}");
        }
    }
}
