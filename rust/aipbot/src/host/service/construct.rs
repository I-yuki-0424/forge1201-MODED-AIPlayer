//! The construct job in the host (src/work/service/construct.js): a .litematic placement built by a survival crew (build/drive.rs). As in JS,
//! the construct job is not a worker job: every bot of the crew runs `drive` (one [`brain::Kind::Job`] order per bot, its future the drive's),
//! the crew shares one `BuildJob`. Its pit phase would run through the worker loop (build::drive::run::PitWork); no pit job is ported, so
//! the drive runs without one (as the JS drive with `pitWork` null: the build digs its own clear tasks).
//!
//! The .litematic is read from the service's data dir (`jobs/<file>`, written there by the caller as construct.js stores `jobs/<id>.litematic`):
//! no bytes cross the socket (the 4 KiB args cap).

use super::brain::{JobMake, JobRun};
use super::proto::{ConstructSpec, DetailOpts, Error};
use crate::build::drive::run::{drive, DriveOpts};
use crate::build::drive::Crew;
use crate::build::job::BuildJob;
use crate::build::recover::Recover;
use crate::build::supply::Site;
use crate::build::target::Target;
use crate::proto::json::Json;
use crate::skills::runner::{j, Cancel, Outcome, Reason};
use crate::work::jobs::litematic;
use std::path::Path;
use std::sync::Arc;

/// The largest .litematic the host reads.
pub const MAX_FILE: u64 = 32 * 1024 * 1024;

/// Job lines that repeat once per cell ("parked place ...", "scaffold at ..."): 45,831 and 29,558 of the 86,886 lines of the 211-minute msbuild
/// run (18.8 MB). The first `LINE_HEAD` of each kind pass whole, then one in `LINE_EVERY`; the rest are not relayed.
const LINE_HEAD: u64 = 20;
const LINE_EVERY: u64 = 200;

/// Counts the lines of the repeating kinds of one job.
#[derive(Default)]
pub(super) struct LineCap(std::collections::HashMap<String, u64>);

impl LineCap {
    /// `m` as it is to be relayed, or None (left out).
    pub(super) fn pass(&mut self, m: &str) -> Option<String> {
        let kind = if m.starts_with("scaffold at ") {
            "scaffold at".to_string()
        } else if let Some(r) = m.strip_prefix("parked ") {
            format!("parked {}", r.split(' ').next().unwrap_or(""))
        } else {
            return Some(m.to_string());
        };
        let n = self.0.entry(kind.clone()).or_insert(0);
        *n += 1;
        if *n <= LINE_HEAD {
            Some(m.to_string())
        } else if (*n - LINE_HEAD).is_multiple_of(LINE_EVERY) {
            Some(format!(
                "{m} ({kind}: line {n}, the {} before it not shown)",
                LINE_EVERY - 1
            ))
        } else {
            None
        }
    }
}

/// One bot of a construct job: its order and the drive's end.
pub struct CBot {
    pub name: String,
    pub order: u64,
    pub cancel: Cancel,
    pub ended: Option<String>,
    /// the connection the order went to (its `Ctl`): an order of an older connection ended with it
    pub ctl: usize,
}

/// A construct job of the host.
pub struct CJob {
    pub id: String,
    pub name: String,
    pub crew: Arc<Crew>,
    /// the JS job's `spec` (file, placement, dim, origin): state.json keeps it in the JS shape
    pub spec: Json,
    pub summary: Json,
    pub state: String,
    pub created: f64,
    /// the crew (JS `job.bots`): the bots a drive is started for, again after a reconnect or a restart
    pub members: Vec<String>,
    /// the drives, the newest per bot
    pub bots: Vec<CBot>,
    /// orders of drives replaced by a newer one (their ends are only noted)
    pub old: Vec<u64>,
    /// the pit job of the build's current pit round (pit.rs `pit_factory`; worked by each bot's `HostPitWork`)
    pub slot: super::pit::PitSlot,
}

/// The host's construct jobs.
#[derive(Default)]
pub struct Registry {
    pub jobs: Vec<CJob>,
    /// the jobs' log lines, noted by the service's pass (a drive logs with its job locked: the note's own lock is not taken there)
    pub lines: Lines,
}

/// The construct jobs' log lines (noted by the service's pass).
pub type Lines = Arc<std::sync::Mutex<std::collections::VecDeque<String>>>;

/// `dimensions.canon`: overworld, nether, end.
fn canon(d: &str) -> String {
    d.trim_start_matches("minecraft:")
        .replace("the_nether", "nether")
        .replace("the_end", "end")
}

impl super::Service {
    /// The construct jobs' views (status, before the service's own lock).
    pub(super) fn construct_views(&self) -> Vec<Json> {
        let r = super::lock(&self.constructs);
        r.jobs.iter().map(view).collect()
    }
    /// The construct jobs as state.json keeps them.
    pub(super) fn construct_saved(&self) -> Vec<Json> {
        let r = super::lock(&self.constructs);
        r.jobs.iter().map(saved).collect()
    }
    /// The jobs' log lines as notes.
    pub(super) fn construct_notes(&self) {
        let q = super::lock(&self.constructs).lines.clone();
        let l: Vec<String> = super::lock(&q).drain(..).collect();
        for m in l {
            self.note("info", &m);
        }
    }

    /// construct.js `_supplySites(job)`: tagged containers a bot may take from, of purpose materials, tools or free, in the job's dimension
    /// (read when a drive starts, as the JS reads it in `_driveConstruct`).
    pub(super) fn supply_sites(&self, dim: &str) -> Vec<Site> {
        let s = crate::work::shared::read(&self.ws.sites);
        s.list()
            .into_iter()
            .filter(|x| {
                ["materials", "tools", "free"].contains(&x.purpose.as_str())
                    && s.withdrawable(x)
                    && canon(x.dim.as_deref().unwrap_or("overworld")) == canon(dim)
            })
            .map(|x| Site {
                x: x.x,
                y: x.y,
                z: x.z,
                holds_all: None,
                holds_at: 0.0,
            })
            .collect()
    }

    /// construct.js `_constructImpl(target, id)`: the build job (its log the job's lines) and its crew, with the pit factory of job.js
    /// `planPit` (its jobs kept in the slot for the crew's pit workers).
    fn crew_for(&self, t: Target, id: &str) -> (Arc<Crew>, super::pit::PitSlot) {
        let lines = super::lock(&self.constructs).lines.clone();
        let idl = id.to_string();
        let cap = std::sync::Mutex::new(LineCap::default());
        let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |m: &str| {
            let Some(m) = super::lock(&cap).pass(m) else {
                return;
            };
            let mut q = super::lock(&lines);
            q.push_back(format!("job {idl}: {m}"));
            while q.len() > 4000 {
                q.pop_front();
            }
        });
        let clocks = self.clocks;
        let now: crate::build::ledger::Clock = Arc::new(move || clocks.wall());
        let temp_only = crate::work::shared::read(&self.ws.temp_blocks).only();
        // the site's terrain through the pit (job.js planPit -> the work layer's pit job, worked by each bot's pit worker: pit.rs)
        let slot: super::pit::PitSlot = Arc::new(std::sync::Mutex::new(None));
        let crew = crew_of(t, now.clone(), log, temp_only);
        crew.job().pit_factory = Some(super::pit::pit_factory(slot.clone(), now));
        (crew, slot)
    }

    /// workers.js `_startWorker` -> `_driveConstruct` for one bot: a drive order (the bot's job set to this one). False when the bot is gone.
    /// `lines`: the registry's log lines (the pit worker's unit notes go there; the registry may be locked by the caller).
    pub(super) fn order_drive(
        &self,
        g: &mut super::Inner,
        jb: &mut CJob,
        n: &str,
        sites: &[Site],
        lines: &Lines,
    ) -> bool {
        let seq = g.cmd_seq + 1;
        let scripts_on = g.settings.get("scripts").bool() != Some(false);
        let defend = g.settings.get("defend").bool() != Some(false);
        // construct.js `pitWork` (BUILD_PIT=0: none, the JS's switch for a like-for-like A/B)
        let pit = match g.bots.get(n) {
            None => return false,
            Some(r) => (std::env::var("BUILD_PIT").ok().as_deref() != Some("0")).then(|| {
                let jdim = jb
                    .spec
                    .get("dim")
                    .str()
                    .and_then(|d| crate::work::world::dimensions::canon(Some(d)));
                let lines = lines.clone();
                let note: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |m: &str| {
                    let mut q = super::lock(&lines);
                    q.push_back(m.to_string());
                    while q.len() > 4000 {
                        q.pop_front();
                    }
                });
                Arc::new(super::pit::HostPitWork::new(
                    jb.slot.clone(),
                    self.pit_wctx(r),
                    n,
                    jdim,
                    scripts_on,
                    defend,
                    self.kit.reg.clone(),
                    note,
                ))
            }),
        };
        let Some(r) = g.bots.get_mut(n) else {
            return false;
        };
        g.cmd_seq = seq;
        let cancel = Cancel::default();
        r.job = j::s(&jb.id);
        r.ctl.order(super::brain::Order {
            id: seq,
            name: "construct".into(),
            args: Json::Null,
            routed: false,
            cancel: cancel.clone(),
            kind: super::brain::Kind::Job(run_of(
                jb.crew.clone(),
                n.to_string(),
                sites.to_vec(),
                pit,
            )),
        });
        let ctl = Arc::as_ptr(&r.ctl) as usize;
        if let Some(i) = jb.bots.iter().position(|b| b.name == n) {
            let b = jb.bots.remove(i);
            jb.old.push(b.order);
        }
        jb.bots.push(CBot {
            name: n.to_string(),
            order: seq,
            cancel,
            ended: None,
            ctl,
        });
        true
    }

    /// construct.js `createConstruct(spec)`: the target from the placed .litematic, the crew, one drive order per bot.
    pub(super) fn create_construct(&self, spec: &ConstructSpec) -> Result<Json, Error> {
        {
            let g = super::lock(&self.inner);
            for n in &spec.bots {
                let Some(r) = g.bots.get(n) else {
                    return Err(Error::new("not_found", format!("no bot {n}")));
                };
                if r.state != "online" {
                    return Err(Error::new("conflict", format!("bot {n} is {}", r.state)));
                }
                if r.script.is_some() || r.cmd.as_ref().is_some_and(|c| c.status == "running") {
                    return Err(Error::new("conflict", format!("bot {n} is busy")));
                }
            }
        }
        if super::lock(&self.constructs).jobs.iter().any(|j| {
            j.state == "running"
                && j.bots
                    .iter()
                    .any(|b| b.ended.is_none() && spec.bots.contains(&b.name))
        }) {
            return Err(Error::new(
                "conflict",
                "a bot is in a running construct job",
            ));
        }
        let t = target_of(&self.cfg.data, spec)?;
        let (bx, size) = (t.bx, t.size);
        let count: f64 = t.items.iter().map(|e| e.1).sum();
        let materials = Json::Obj(t.items.iter().map(|(k, v)| (k.clone(), j::n(*v))).collect());
        let portals = t.portals.len();
        let id = {
            let mut g = super::lock(&self.inner);
            g.seq += 1.0;
            format!("j{}", crate::work::js::num_str(g.seq))
        };
        let (crew, slot) = self.crew_for(t, &id);
        let dim = spec.dim.clone().unwrap_or_else(|| "overworld".into());
        let sites = self.supply_sites(&dim);
        let name = spec.name.clone().unwrap_or_else(|| "litematic".into());
        let placement = j::o(vec![
            ("pos", j::cell(spec.pos)),
            ("rotation", j::s(&spec.rotation)),
            ("mirror", j::s(&spec.mirror)),
        ]);
        let jspec = j::o(vec![
            ("file", j::s(&spec.file)),
            ("placement", placement),
            ("dim", spec.dim.as_deref().map_or(Json::Null, j::s)),
            ("origin", j::cell(bx)),
        ]);
        let summary = j::o(vec![
            ("size", j::arr3(size)),
            ("count", j::n(count)),
            ("materials", materials),
            ("portals", j::i(portals as i64)),
        ]);
        let mut jb = CJob {
            id: id.clone(),
            name,
            crew,
            spec: jspec,
            summary,
            state: "running".into(),
            created: super::wall(),
            members: spec.bots.clone(),
            bots: Vec::new(),
            old: Vec::new(),
            slot,
        };
        {
            let jl = super::lock(&self.constructs).lines.clone();
            let mut g = super::lock(&self.inner);
            for n in &spec.bots {
                self.order_drive(&mut g, &mut jb, n, &sites, &jl);
            }
            super::Service::dirty(&mut g);
        }
        let v = view(&jb);
        super::lock(&self.constructs).jobs.push(jb);
        self.note(
            "info",
            &format!(
                "job {id}: construct with {} bots, {} sites",
                spec.bots.len(),
                sites.len()
            ),
        );
        Ok(v)
    }

    /// workers.js `_resume(rec)` for the construct jobs: each bot of `names` that is online, belongs to a running construct job (its `job`)
    /// and has no live drive there (none yet after a restart, or the last one ended or went with an older connection) gets a new drive.
    /// Called by the pass for the bots that came online. Lock order: the service's, then the registry's.
    pub(super) fn construct_resume(&self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let dims: Vec<(String, String)> = super::lock(&self.constructs)
            .jobs
            .iter()
            .filter(|j| j.state == "running")
            .map(|j| {
                (
                    j.id.clone(),
                    j.spec.get("dim").str().unwrap_or("overworld").to_string(),
                )
            })
            .collect();
        if dims.is_empty() {
            return;
        }
        let sites: Vec<(String, Vec<Site>)> = dims
            .into_iter()
            .map(|(id, d)| (id, self.supply_sites(&d)))
            .collect();
        let mut lines = Vec::new();
        {
            let mut g = super::lock(&self.inner);
            let mut r = super::lock(&self.constructs);
            let jl = r.lines.clone();
            for jb in r.jobs.iter_mut().filter(|j| j.state == "running") {
                let Some((_, s)) = sites.iter().find(|(id, _)| *id == jb.id) else {
                    continue;
                };
                for n in names {
                    if !jb.members.contains(n) {
                        continue;
                    }
                    let Some(rec) = g.bots.get(n) else { continue };
                    if rec.state != "online" || rec.job.str() != Some(jb.id.as_str()) {
                        continue;
                    }
                    let ctl = Arc::as_ptr(&rec.ctl) as usize;
                    if jb
                        .bots
                        .iter()
                        .any(|b| b.name == *n && b.ended.is_none() && b.ctl == ctl)
                    {
                        continue;
                    }
                    if self.order_drive(&mut g, jb, n, s, &jl) {
                        lines.push(format!("job {}: {n} back to work", jb.id));
                    }
                }
            }
        }
        for l in lines {
            self.note("info", &l);
        }
    }

    /// jobs.js `_rebuild(j)` for the construct jobs of state.json (construct.js `_rebuildConstruct`: the same file and placement; the world is
    /// the truth, so the build starts with a survey): a job that was running comes back running when `resumeJobs` is not off, else paused;
    /// finished and cancelled stay. Its bots get their drives when they come online (`construct_resume`). The others are left to the caller.
    pub(super) fn construct_restore(&self, jobs: &[Json], resume: bool) -> Vec<Json> {
        let mut rest = Vec::new();
        for jj in jobs {
            if jj.get("kind").str() != Some("construct") {
                rest.push(jj.clone());
                continue;
            }
            let (id, spec) = (jj.get("id").str().unwrap_or(""), jj.get("spec"));
            let built = spec_of(spec).and_then(|cs| target_of(&self.cfg.data, &cs));
            let t = match (id.is_empty(), built) {
                (false, Ok(x)) => x,
                (_, Err(e)) => {
                    self.note("warn", &format!("job {id}: not restored ({})", e.msg));
                    continue;
                }
                (true, _) => continue,
            };
            let size = t.size;
            let count: f64 = t.items.iter().map(|e| e.1).sum();
            let materials = Json::Obj(t.items.iter().map(|(k, v)| (k.clone(), j::n(*v))).collect());
            let portals = t.portals.len();
            let (crew, slot) = self.crew_for(t, id);
            let was = jj.get("state").str().unwrap_or("");
            let state = if was == "finished" || was == "cancelled" {
                was
            } else if was == "running" && resume {
                "running"
            } else {
                "paused"
            };
            let members: Vec<String> = jj
                .get("bots")
                .items()
                .iter()
                .filter_map(|b| {
                    b.str()
                        .filter(|s| super::proto::bot_name_ok(s))
                        .map(str::to_string)
                })
                .collect();
            let jb = CJob {
                id: id.to_string(),
                name: jj.get("name").str().unwrap_or("litematic").to_string(),
                crew,
                spec: spec.clone(),
                summary: j::o(vec![
                    ("size", j::arr3(size)),
                    ("count", j::n(count)),
                    ("materials", materials),
                    ("portals", j::i(portals as i64)),
                ]),
                state: state.into(),
                created: jj.get("created").num().unwrap_or(0.0),
                members,
                bots: Vec::new(),
                old: Vec::new(),
                slot,
            };
            super::lock(&self.constructs).jobs.push(jb);
        }
        rest
    }

    /// `jobDetail(id, o)` of a construct job; with `o.build` also what a test harness reads of the build (construct.js `buildDetail`).
    pub(super) fn job_detail(&self, id: &str, o: Option<&DetailOpts>) -> Result<Json, Error> {
        let mut v = self.job_view_full(id)?;
        if let Some(o) = o {
            let r = super::lock(&self.constructs);
            let jb = r
                .get(id)
                .ok_or_else(|| Error::new("not_found", format!("no construct job {id}")))?;
            let b = build_detail(&jb.crew, o);
            if let Json::Obj(f) = &mut v {
                f.push(("build".into(), b));
            }
        }
        Ok(v)
    }

    /// jobs.js `pauseJob(id)`: the job must be running; every bot's drive is cancelled (each releases its own blocks first, as JS `_stopWorker`
    /// and drive.js's leaving); the job is `paused`. (Resuming is not ported: a paused construct job stays paused.)
    pub(super) fn pause_job(&self, id: &str) -> Result<Json, Error> {
        let mut r = super::lock(&self.constructs);
        let jb = r
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| Error::new("not_found", format!("no construct job {id}")))?;
        if jb.state != "running" {
            return Err(Error::new("conflict", format!("job is {}", jb.state)));
        }
        jb.state = "paused".into();
        for b in &jb.bots {
            b.cancel.cancel();
        }
        let v = view(jb);
        drop(r);
        self.note("info", &format!("job {id} paused"));
        Ok(v)
    }

    fn job_view_full(&self, id: &str) -> Result<Json, Error> {
        let r = super::lock(&self.constructs);
        let jb = r
            .get(id)
            .ok_or_else(|| Error::new("not_found", format!("no construct job {id}")))?;
        let mut v = view(jb);
        let job = jb.crew.job();
        let hist: Vec<Json> = job
            .history
            .iter()
            .rev()
            .take(20)
            .rev()
            .map(|h| {
                j::o(vec![
                    ("t", j::n(h.t)),
                    ("why", j::s(&h.why)),
                    ("stage", j::s(h.stage.name())),
                    ("right", j::i(h.right as i64)),
                    ("parked", j::i(h.parked as i64)),
                ])
            })
            .collect();
        let parked: Vec<Json> = job
            .parked
            .iter()
            .take(200)
            .map(|(k, w)| j::o(vec![("k", j::s(k)), ("why", j::s(w))]))
            .collect();
        let stats = Json::Obj(
            job.stats
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        if let Json::Obj(o) = &mut v {
            o.push(("history".into(), j::a(hist)));
            o.push(("parked".into(), j::a(parked)));
            o.push(("stats".into(), stats));
        }
        Ok(v)
    }

    /// `cancelJob(id)`: every bot's drive is cancelled (each releases its own blocks first, as JS `leaving`).
    pub(super) fn cancel_job(&self, id: &str) -> Result<Json, Error> {
        let mut r = super::lock(&self.constructs);
        let jb = r
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| Error::new("not_found", format!("no construct job {id}")))?;
        for b in &jb.bots {
            b.cancel.cancel();
        }
        if jb.state == "running" {
            jb.state = "cancelled".into();
        }
        Ok(j::o(vec![("ok", j::b(true))]))
    }

    /// `wrapJob(id)`: the build's wrap-up (job.js `wrapUp`: only the temporary blocks are work from now on).
    pub(super) fn wrap_job(&self, id: &str) -> Result<Json, Error> {
        let r = super::lock(&self.constructs);
        let jb = r
            .get(id)
            .ok_or_else(|| Error::new("not_found", format!("no construct job {id}")))?;
        jb.crew.job().wrap_up();
        Ok(j::o(vec![("ok", j::b(true))]))
    }
}

/// JS `Math.round` (half up toward +infinity).
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `{bot, n}` of the ledger's `max()`.
fn who_n(v: &(Option<String>, f64)) -> Json {
    j::o(vec![("bot", j::opt_s(v.0.as_deref())), ("n", j::n(v.1))])
}

fn counts(c: &crate::work::ordmap::Counts) -> Json {
    Json::Obj(c.iter().map(|(k, n)| (k.clone(), j::n(*n))).collect())
}

/// temps.js `status()` as its JSON; `n` with the drive's own counters (shapes, shapesLate, converted: JS adds them to `ledger.n` when first counted).
pub fn ledger_status_json(s: &crate::build::ledger::Status, crew: &Crew) -> Json {
    let t = &s.n;
    let mut n = vec![
        ("intended".to_string(), j::n(t.intended)),
        ("placed".into(), j::n(t.placed)),
        ("never".into(), j::n(t.never)),
        ("removed".into(), j::n(t.removed)),
        ("replaced".into(), j::n(t.replaced)),
        ("released".into(), j::n(t.released)),
        ("orphaned".into(), j::n(t.orphaned)),
        ("kept".into(), j::n(t.kept)),
        ("failed".into(), counts(&t.failed)),
    ];
    {
        let ds = crew.ds();
        if !ds.ledger_shapes.is_empty() {
            n.push(("shapes".into(), counts(&ds.ledger_shapes)));
        }
        if !ds.ledger_shapes_late.is_empty() {
            n.push(("shapesLate".into(), counts(&ds.ledger_shapes_late)));
        }
        if ds.ledger_converted > 0.0 {
            n.push(("converted".into(), j::n(ds.ledger_converted)));
        }
    }
    if let Some(r) = t.restored {
        n.push(("restored".into(), j::n(r)));
    }
    j::o(vec![
        ("inPlace", j::i(s.in_place as i64)),
        ("pending", j::i(s.pending as i64)),
        ("due", j::i(s.due as i64)),
        ("kept", j::i(s.kept as i64)),
        ("loose", who_n(&s.loose)),
        ("looseEver", who_n(&s.loose_ever)),
        ("looseOver2s", j::n(s.loose_over2s)),
        ("looseHow", counts(&s.loose_how)),
        ("peak", who_n(&s.peak)),
        ("peakEver", who_n(&s.peak_ever)),
        ("over2", j::n(s.over2)),
        ("n", Json::Obj(n)),
        ("byHow", counts(&s.by_how)),
    ])
}

/// job.js `result` as its JSON.
pub fn result_json(r: &crate::build::job::BuildResult) -> Json {
    j::o(vec![
        ("ok", j::b(r.ok)),
        ("right", j::i(r.right as i64)),
        ("dynamic", j::i(r.dynamic as i64)),
        (
            "parked",
            j::a(
                r.parked
                    .iter()
                    .map(|(k, w)| j::o(vec![("k", j::s(k)), ("why", j::s(w))]))
                    .collect(),
            ),
        ),
        ("minutes", j::n(r.minutes)),
        (
            "stats",
            Json::Obj(
                r.stats
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
        ),
    ])
}

/// job.js `status()` as its JSON (temps: the ledger's status without reset).
pub fn status_json(job: &mut BuildJob, crew: &Crew) -> Json {
    let mut by = crate::work::ordmap::Counts::new();
    for t in job.tasks.values() {
        crate::work::ordmap::bump(&mut by, t.get().kind.name(), 1.0);
    }
    let temps = job.f.ledger.status(false);
    let right = job.history.last().map_or(0, |h| h.right);
    j::o(vec![
        ("temps", ledger_status_json(&temps, crew)),
        (
            "stage",
            j::s(if job.done { "done" } else { job.stage.name() }),
        ),
        (
            "time",
            Json::Obj(
                job.time
                    .iter()
                    .map(|(k, v)| (k.clone(), j::n(js_round(v / 1000.0))))
                    .collect(),
            ),
        ),
        ("work", counts(&by)),
        ("claimed", j::i(job.claims.len() as i64)),
        ("parked", j::i(job.parked.len() as i64)),
        ("right", j::i(right as i64)),
        ("total", j::i(job.t.n as i64)),
        (
            "stats",
            Json::Obj(
                job.stats
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
        ),
        (
            "frontier",
            if job.frontier.is_finite() {
                j::n(job.frontier - f64::from(job.t.bx[1]))
            } else {
                Json::Null
            },
        ),
        (
            "result",
            job.result.as_ref().map_or(Json::Null, result_json),
        ),
    ])
}

/// One history entry as its JSON.
pub fn hist_json(h: &crate::build::job::Hist) -> Json {
    j::o(vec![
        ("t", j::n(h.t)),
        ("why", j::s(&h.why)),
        ("stage", j::s(h.stage.name())),
        ("right", j::i(h.right as i64)),
        ("dynamic", j::i(h.dynamic as i64)),
        ("unknown", j::i(h.unknown as i64)),
        ("by", counts(&h.by)),
        ("parked", j::i(h.parked as i64)),
    ])
}

/// construct.js `buildDetail(build, bot, o)`: what a test harness reads of the build, in the JS's shape and order of reads (status, then the
/// ledger's status with the reset). `leftover`: the bots' worlds are not read here (whyNot of a task that is not parked reads '?').
pub fn build_detail(crew: &Arc<Crew>, o: &DetailOpts) -> Json {
    let mut job = crew.job();
    let status = status_json(&mut job, crew);
    let ts = job.f.ledger.status(o.reset);
    let temps = ledger_status_json(&ts, crew);
    let open = job
        .f
        .ledger
        .map
        .values()
        .filter(|e| e.keep.is_none())
        .count();
    let pit = match (&job.pit_phase, &job.pit_impl) {
        (Some(_), Some(p)) => {
            let g = Json::parse(&p.progress()).unwrap_or(Json::Null);
            j::o(vec![
                ("round", j::i(i64::from(job.pit_rounds))),
                ("done", g.get("done").clone()),
                ("units", g.get("total").clone()),
                ("stuck", g.get("stuck").clone()),
                ("leased", g.get("leased").clone()),
                ("regionsDone", g.get("regionsDone").clone()),
            ])
        }
        _ => Json::Null,
    };
    let pauses = crew.pauses.as_ref().map_or(Json::Null, |p| {
        let p = crate::build::drive::lk(p);
        let since = if o.since_ms > 0.0 {
            (job.now)() - o.since_ms
        } else {
            0.0
        };
        crate::build::pauses::table_json(&p.table(since))
    });
    let byname = |m: &crate::work::ordmap::OrdMap<String, f64>| {
        Json::Obj(m.iter().map(|(k, n)| (k.clone(), j::n(*n))).collect())
    };
    let mut out = vec![
        ("status".to_string(), status),
        ("temps".into(), temps),
        ("open".into(), j::i(open as i64)),
        (
            "result".into(),
            job.result.as_ref().map_or(Json::Null, result_json),
        ),
        (
            "history".into(),
            j::a(job.history.iter().map(hist_json).collect()),
        ),
        ("pit".into(), pit),
        ("pauses".into(), pauses),
        ("peakByBot".into(), byname(&job.f.ledger.peak_ever)),
        ("looseByBot".into(), byname(&job.f.ledger.loose_ever)),
    ];
    if o.leftover.is_some() {
        let lo = job.leftover::<crate::build::drive::jobbot::DBot>(None);
        out.push((
            "leftover".into(),
            j::o(vec![
                ("n", j::i(lo.n as i64)),
                ("byWhy", counts(&lo.by_why)),
                ("cells", j::a(lo.cells)),
            ]),
        ));
    }
    if let Some(cells) = &o.cells {
        let l = &job.f.ledger;
        out.push((
            "classified".into(),
            j::a(
                cells
                    .iter()
                    .map(|c| {
                        let (cause, why) = l.classify((c[0], c[1], c[2]));
                        j::o(vec![
                            ("cause", j::s(&cause.to_string())),
                            ("why", j::s(&why)),
                        ])
                    })
                    .collect(),
            ),
        ));
    }
    if o.items {
        let mut it: Vec<String> = Vec::new();
        for e in job.f.ledger.map.values().chain(job.f.ledger.hist.values()) {
            if !it.iter().any(|x| **x == *e.item) {
                it.push(e.item.to_string());
            }
        }
        out.push(("items".into(), j::a(it.iter().map(|s| j::s(s)).collect())));
    }
    Json::Obj(out)
}

impl Registry {
    pub fn get(&self, id: &str) -> Option<&CJob> {
        self.jobs.iter().find(|j| j.id == id)
    }
    /// A bot's order ended: Some(the log line) when it was a construct order (its `ended` kept). workers.js `_workerEnded` -> `_maybeFinish`:
    /// the job is `finished` when the build is done and no drive is left ("finished" is the drive's own word for a done build); a job whose
    /// drives all ended otherwise stays `running` (its bots start again when they come back online: `construct_resume`), as in JS.
    pub fn ended(&mut self, bot: &str, order: u64, o: &Outcome) -> Option<String> {
        for jb in &mut self.jobs {
            if jb.old.contains(&order) {
                jb.old.retain(|x| *x != order);
                return Some(format!("job {}: {bot} ended (an earlier drive)", jb.id));
            }
            if let Some(b) = jb
                .bots
                .iter_mut()
                .find(|b| b.name == bot && b.order == order)
            {
                let e = o
                    .detail
                    .get("ended")
                    .str()
                    .map(str::to_string)
                    .unwrap_or_else(|| o.reason.map_or("error", |r| r.as_str()).to_string());
                b.ended = Some(e.clone());
                // (the job's lock is not taken here: the service's lock is held)
                if jb.state == "running"
                    && jb.bots.iter().all(|b| b.ended.is_some())
                    && jb
                        .bots
                        .iter()
                        .any(|b| b.ended.as_deref() == Some("finished"))
                {
                    jb.state = "finished".into();
                }
                return Some(format!("job {}: {bot} ended {e}", jb.id));
            }
        }
        None
    }
}

/// The target of a placement read from `data/jobs/<file>`: (target, the placed name).
pub fn target_of(data: &Path, spec: &ConstructSpec) -> Result<Target, Error> {
    let p = data.join("jobs").join(&spec.file);
    let meta = std::fs::metadata(&p)
        .map_err(|_| Error::new("not_found", format!("no file jobs/{}", spec.file)))?;
    if meta.len() > MAX_FILE {
        return Err(Error::invalid(format!(
            "jobs/{}: larger than {MAX_FILE} bytes",
            spec.file
        )));
    }
    let buf = std::fs::read(&p)
        .map_err(|e| Error::new("internal", format!("jobs/{}: {e}", spec.file)))?;
    let parsed = litematic::parse(&buf)
        .map_err(|e| Error::invalid(format!("not a usable litematic: {e:?}")))?;
    let pl = litematic::Placement {
        pos: spec.pos,
        rotation: spec.rotation.clone(),
        mirror: spec.mirror.clone(),
        sub_regions: 0,
    };
    let (bp, origin, _) = litematic::place(&parsed, &pl, true)
        .map_err(|e| Error::invalid(format!("not a usable litematic: {e:?}")))?;
    Target::new(&bp, origin).map_err(|e| Error::invalid(format!("not a usable litematic: {e}")))
}

/// construct.js `createConstruct`'s job: the build job and its crew.
pub fn crew_of(
    t: Target,
    now: crate::build::ledger::Clock,
    log: Arc<dyn Fn(&str) + Send + Sync>,
    temp_only: Vec<String>,
) -> Arc<Crew> {
    let pauses = crate::build::pauses::Pauses::new(now.clone(), now.clone());
    let mut job = BuildJob::new(Arc::new(t), now, log);
    job.temp_only = temp_only;
    Crew::new(
        job,
        Some(Arc::new(std::sync::Mutex::new(pauses))),
        Arc::new(Recover::new()),
    )
}

/// The order of one bot: `drive(build, name, bot, {cancel, supplySites})`, its end as the order's outcome (`{ended}`).
pub fn run_of(
    crew: Arc<Crew>,
    name: String,
    sites: Vec<Site>,
    pit: Option<Arc<super::pit::HostPitWork>>,
) -> JobRun {
    let pit_work = pit
        .clone()
        .map(|p| p as Arc<dyn crate::build::drive::run::PitWork>);
    // the pit worker's lease heartbeat and the unit's stop at every physics tick of the drive (pit.rs `HostPitWork::pulse`)
    let pulse = pit.map(|p| {
        Arc::new(move |b: &crate::bot::Bot, r: &crate::skills::Rules, now: f64| p.pulse(b, r, now))
            as super::brain::Pulse
    });
    let make: JobMake = Arc::new(move |io, rules, cancel| {
        let crew = crew.clone();
        let name = name.clone();
        let sites = sites.clone();
        let pit_work = pit_work.clone();
        Box::pin(async move {
            let ended = drive(
                crew,
                &name,
                io,
                rules,
                DriveOpts {
                    cancel,
                    supply_sites: sites,
                    pit_work,
                },
            )
            .await;
            let detail = j::o(vec![("ended", j::s(&ended))]);
            if ended == "finished" {
                Outcome {
                    ok: true,
                    reason: None,
                    detail,
                    ticks: 0,
                    ms: 0.0,
                    phases: Vec::new(),
                    trace: Vec::new(),
                }
            } else {
                let r = if ended == "cancelled" {
                    Reason::Cancelled
                } else if ended == "disconnected" {
                    Reason::Disconnected
                } else {
                    Reason::Internal
                };
                Outcome::failed(r, detail)
            }
        })
    });
    JobRun { make, pulse }
}

/// The job's view (views.js `_jobView` for a construct job: id, kind, name, state, bots, the build's progress).
pub fn view(jb: &CJob) -> Json {
    let job = jb.crew.job();
    let total: f64 = job.t.items.iter().map(|e| e.1).sum();
    let last = job.history.last();
    let progress = j::o(vec![
        ("total", j::n(total)),
        ("done", j::n(last.map_or(0.0, |h| h.right as f64))),
        ("stuck", j::i(job.parked.len() as i64)),
        ("leased", j::i(job.claims.len() as i64)),
        ("pending", j::i(job.tasks.len() as i64)),
        ("finished", j::b(job.done)),
        ("stage", j::s(job.stage.name())),
    ]);
    j::o(vec![
        ("id", j::s(&jb.id)),
        ("kind", j::s("construct")),
        ("name", j::s(&jb.name)),
        ("state", j::s(&jb.state)),
        ("spec", jb.spec.clone()),
        ("summary", jb.summary.clone()),
        ("bots", j::a(jb.members.iter().map(|b| j::s(b)).collect())),
        (
            "ended",
            Json::Obj(
                jb.bots
                    .iter()
                    .filter_map(|b| b.ended.as_ref().map(|e| (b.name.clone(), j::s(e))))
                    .collect(),
            ),
        ),
        ("created", j::n(jb.created)),
        ("progress", progress),
    ])
}

/// The job as state.json keeps it (the JS shape: id, kind, name, spec, state, bots, created).
pub fn saved(jb: &CJob) -> Json {
    j::o(vec![
        ("id", j::s(&jb.id)),
        ("kind", j::s("construct")),
        ("name", j::s(&jb.name)),
        ("spec", jb.spec.clone()),
        (
            "state",
            j::s(if jb.state == "running" {
                "running"
            } else {
                &jb.state
            }),
        ),
        ("bots", j::a(jb.members.iter().map(|b| j::s(b)).collect())),
        ("created", j::n(jb.created)),
    ])
}

/// A construct job's saved spec back as the arguments it was created with (state.json: file, placement {pos, rotation, mirror}, dim).
pub fn spec_of(s: &Json) -> Result<ConstructSpec, Error> {
    let file = s.get("file").str().unwrap_or("");
    if !super::proto::litematic_name_ok(file) {
        return Err(Error::invalid("spec.file: a .litematic name"));
    }
    let p = s.get("placement");
    let c = |k: &str| -> Result<i32, Error> {
        super::proto::int_in(
            p.get("pos").get(k),
            -30_000_000,
            30_000_000,
            "spec.placement.pos",
        )
        .map(|v| v as i32)
    };
    let pick = |k: &str, l: &[&str]| -> String {
        p.get(k)
            .str()
            .filter(|v| l.contains(v))
            .unwrap_or("NONE")
            .to_string()
    };
    Ok(ConstructSpec {
        file: file.to_string(),
        pos: [c("x")?, c("y")?, c("z")?],
        rotation: pick(
            "rotation",
            &[
                "NONE",
                "CLOCKWISE_90",
                "CLOCKWISE_180",
                "COUNTERCLOCKWISE_90",
            ],
        ),
        mirror: pick("mirror", &["NONE", "LEFT_RIGHT", "FRONT_BACK"]),
        name: None,
        bots: Vec::new(),
        dim: s.get("dim").str().map(str::to_string),
    })
}

#[cfg(test)]
mod line_cap_tests {
    use super::*;

    #[test]
    fn repeating_kinds_are_capped_the_rest_pass() {
        let mut c = LineCap::default();
        let (mut place, mut scaf, mut other) = (0, 0, 0);
        for i in 0..75_000u64 {
            let m = match i % 3 {
                0 => format!("parked place {i},-30,5 (white_concrete): no stance reaches it"),
                1 => format!("scaffold at {i},-30,5 for place {i},-29,5 (white_concrete)"),
                _ => format!("Bd9d: supply trip {i}"),
            };
            if let Some(o) = c.pass(&m) {
                match i % 3 {
                    0 => place += 1,
                    1 => scaf += 1,
                    _ => other += 1,
                }
                assert!(o.starts_with(&m));
            }
        }
        // 25,000 lines of each repeating kind: the first 20, then one in 200
        assert_eq!((place, scaf), (20 + 24_980 / 200, 20 + 24_980 / 200));
        assert_eq!(other, 25_000);
        // the kinds count apart ("parked scaffold" is not "parked place")
        let mut c = LineCap::default();
        for _ in 0..LINE_HEAD {
            assert!(c.pass("parked place 1,1,1 (x)").is_some());
        }
        assert!(c.pass("parked place 1,1,1 (x)").is_none());
        assert!(c
            .pass("parked scaffold 1,1,1 (outside): no stance")
            .is_some());
    }
}
