//! The station builder's job in the host (src/work/service/jobs.js `_buildFrom` and the parts of workers.js a build job uses): a blueprint
//! (structure NBT the caller wrote to `<data>/jobs/<file>`, as `_buildFrom` stores it) becomes a build job (work::builder::job), and every
//! bot of the crew runs worker.rs's loop over it (one [`brain::Kind::Job`] order per bot; its future is the bot's `runWorker`).
//!
//! As workers.js: the worker's env is the work env with `worker` on, the service's sites, the job's dimension; a missing item is fetched by
//! script.js `fetchScript` (setting `scripts`); a pickaxe from a tools container first (the `stock-tools-build` script). When a worker ends
//! (`_workerEnded`): a death resumes it after 4 s, `unhealthy` cools it down (5 s doubling to 120 s; a missing item where the crew has
//! containers is a `supply` problem, not a wait), a finished ledger finishes the job after the quick repair passes (`_maybeFinish`: stuck
//! units requeued after 3, 6, 12, 24, 48, 60 s). Timers run on the service clock.
//!
//! A worker in another dimension than the job's first goes through a tagged gate (`_enterDim`: walk to the origin with `gateOnly`); a
//! `wrong_dimension` end resumes it after 2 s, a failed entry is retried by the idle supervisor. Build jobs come back after a host
//! restart with their done units and posts (resume.rs, unit a3c). Not ported (each answered as the JS service without it): the automatic
//! repair rounds of a finished job (`_watchRepair`), the end-of-job dump (`_endDump`), auto-kit, the tool scripts of `missing_tool` (the
//! built-in replace-tool scripts are not in the host).

use super::brain::{JobMake, JobRun, Kind, Order, WorkCtx};
use super::proto::{BuildSpec, Error};
use super::{lock, Inner};
use crate::proto::json::Json;
use crate::skills::runner::{j, Cancel, Outcome, Reason};
use crate::work::bot::env::BotEnv;
use crate::work::bot::worker::{self, run_worker, Ended, Opts};
use crate::work::builder::cells::Abs;
use crate::work::builder::job::{create_build_job, ledger_opts, Shared};
use crate::work::builder::{plan, View, K};
use crate::work::jobs::blueprint;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

/// The largest structure file the host reads.
pub const MAX_FILE: u64 = 32 * 1024 * 1024;
/// jobs.js `_buildFrom`'s ledger: `leaseMs: 45000`.
pub const LEASE_MS: f64 = 45000.0;
/// workers.js QUICK_REPAIRS, `repairMs` (3000), `coolMs` (5000)
pub const QUICK_REPAIRS: u32 = 6;
pub const REPAIR_MS: f64 = 3000.0;
pub const COOL_MS: f64 = 5000.0;

/// One bot of a build job.
pub struct BBot {
    pub name: String,
    pub order: u64,
    pub cancel: Cancel,
    pub running: bool,
    pub ended: Option<String>,
    pub last: Option<String>,
    pub resume_at: Option<f64>,
    pub cool: u32,
    pub retired: Option<String>,
    /// `_watchResume`: since when the bot has had no worker, and its automatic tries
    pub idle_since: Option<f64>,
    pub auto_tries: u32,
}

/// A build job of the host.
pub struct BJob {
    pub id: String,
    pub name: String,
    pub spec: Json,
    pub summary: Json,
    pub state: String,
    pub created: f64,
    pub started: f64,
    pub ended: Option<f64>,
    pub sh: Arc<Shared>,
    pub bots: Vec<BBot>,
    pub repairs: u32,
    pub repair_at: Option<f64>,
    pub diff: Option<f64>,
    pub dim: Option<String>,
    /// `job.recent`: the last 120 units
    pub recent: Arc<Mutex<VecDeque<Json>>>,
    /// the state last pushed to the clients (event `job`)
    pub pushed: String,
}

/// The host's build jobs.
#[derive(Default)]
pub struct Registry {
    pub jobs: Vec<BJob>,
}

/// workers.js RETRIABLE
fn retriable(s: &crate::work::jobs::crew::Stuck) -> bool {
    !matches!(s.reason.as_str(), "protected" | "invalid_args")
}

/// The job's dimension as `dimensions.canon` names it.
fn canon_dim(d: &str) -> String {
    match d.trim_start_matches("minecraft:") {
        "the_nether" | "nether" => "nether".into(),
        "the_end" | "end" => "end".into(),
        o => o.to_string(),
    }
}

/// script.js `fetchScript(detail)`: take each item the failure names from any container, the first one held ends it `ok`.
pub fn fetch_script(detail: &Json) -> Option<Json> {
    let item_ok = |n: &str| {
        !n.is_empty()
            && n.len() <= 64
            && n.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_:".contains(&b))
    };
    let mut names: Vec<String> = Vec::new();
    let mut add = |v: &Json| {
        if let Json::Str(s) = v {
            if item_ok(s) && !names.contains(s) {
                names.push(s.clone());
            }
        }
    };
    add(detail.get("item"));
    for t in detail.get("tried").items().iter() {
        add(t);
    }
    if names.is_empty() {
        return None;
    }
    let mut steps = Vec::new();
    for n in names.iter().take(10) {
        steps.push(j::o(vec![
            (
                "take",
                j::o(vec![
                    ("item", j::s(n)),
                    ("count", j::i(64)),
                    ("from", j::s("any")),
                ]),
            ),
            ("optional", j::b(true)),
        ]));
        steps.push(j::o(vec![
            ("if", j::o(vec![("has", j::s(n))])),
            ("then", j::a(vec![j::o(vec![("return", j::s("ok"))])])),
        ]));
    }
    steps.push(j::o(vec![("return", j::s("fail"))]));
    let sc = j::o(vec![("name", j::s("fetch-item")), ("steps", j::a(steps))]);
    crate::work::bot::script::validate(&sc).ok()
}

/// The heartbeat of a worker pulsed at every poll of its future (worker.js's `setInterval`).
struct Pulse<'a, T> {
    fut: Pin<Box<dyn Future<Output = T> + Send + 'a>>,
    heart: worker::Heart,
    io: Arc<crate::skills::exec::Io>,
}
impl<T> Future for Pulse<'_, T> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let now = self.io.bot().act.at.wall;
        self.heart.pulse(now);
        self.fut.as_mut().poll(cx)
    }
}

/// The service's sites as a work env reads them.
fn sites_of(ws: &crate::work::shared::WorkShared) -> crate::work::sites::Sites {
    let s = crate::work::shared::read(&ws.sites);
    crate::work::sites::Sites {
        map: s.map.clone(),
        migrated: Vec::new(),
        reach: s.reach,
    }
}

/// What one worker's future needs.
#[derive(Clone)]
struct WorkerSpec {
    sh: Arc<Shared>,
    name: String,
    wctx: WorkCtx,
    dim: Option<String>,
    /// the job's origin `{x, y, z}` (where `_enterDim` walks to in the job's dimension)
    origin: Json,
    scripts: bool,
    recent: Arc<Mutex<VecDeque<Json>>>,
}

/// workers.js `_startWorker` for a build job: the env, the stock-tools script, `runWorker` with its handlers; the outcome's detail is the
/// worker's end (`{ended, units, failed, last?}`, and `diff` when the ledger finished).
fn worker_run(w: WorkerSpec) -> JobRun {
    let make: JobMake = Arc::new(move |io, rules, cancel| {
        let w = w.clone();
        Box::pin(async move {
            let mut env: BotEnv = w.wctx.env(io.clone(), rules, cancel);
            env.work.worker = true;
            env.sites = Some(sites_of(&w.wctx.ws));
            env.job_dim = w.dim.as_deref().map(canon_dim);
            // workers.js `_enterDim`: into the job's dimension through a tagged gate first (never a server move)
            if let Some(d) = env.job_dim.clone() {
                if env.dimension() != d {
                    let o = &w.origin;
                    let at = j::o(vec![
                        ("x", o.get("x").clone()),
                        ("z", o.get("z").clone()),
                        ("y", o.get("y").clone()),
                        ("dim", j::s(&d)),
                        ("gateOnly", j::b(true)),
                    ]);
                    let sites = sites_of(&w.wctx.ws);
                    let r = crate::work::bot::journey::journey(&mut env, &sites, &at).await;
                    if r.get("ok").bool() != Some(true) {
                        return Outcome::failed(
                            Reason::Unreachable,
                            j::o(vec![("ended", j::s("enter_failed")), ("enter", r)]),
                        );
                    }
                }
            }
            // a pickaxe from the tools container first (the build's stock-tools script)
            let tools = env
                .sites
                .as_ref()
                .is_some_and(|s| s.list().iter().any(|x| x.purpose == "tools"));
            if w.scripts && tools {
                let sc = j::o(vec![
                    ("name", j::s("stock-tools-build")),
                    (
                        "steps",
                        j::a(vec![
                            j::o(vec![
                                (
                                    "take_tool",
                                    j::o(vec![
                                        ("class", j::s("pickaxe")),
                                        ("from", j::s("tools")),
                                        ("until", j::i(1)),
                                    ]),
                                ),
                                ("optional", j::b(true)),
                            ]),
                            j::o(vec![("return", j::s("ok"))]),
                        ]),
                    ),
                ]);
                if let Ok(v) = crate::work::bot::script::validate(&sc) {
                    crate::work::bot::script::run_script(&v, &mut env, None).await;
                }
            }
            let mut job = w.sh.worker(io.clone(), env.rules.clone());
            let (heart, working) = worker::heart_of(&job, &w.name);
            let recent = w.recent.clone();
            let mut handlers: Vec<(String, worker::Handler)> = Vec::new();
            if w.scripts {
                handlers.push((
                    "missing_item".into(),
                    Box::new(|r: &Json| fetch_script(r.get("detail"))),
                ));
            }
            let mut o = Opts {
                poll_ms: 1000.0,
                handlers,
                on_event: Box::new(move |ev: &str, d: Json| {
                    if ev == "unit" {
                        let det = d.get("detail");
                        let mut q = lock(&recent);
                        q.push_back(j::o(vec![
                            ("t", j::n(super::wall())),
                            ("bot", d.get("id").clone()),
                            ("region", d.get("region").clone()),
                            ("unit", d.get("unit").clone()),
                            ("ok", d.get("ok").clone()),
                            ("reason", d.get("reason").clone()),
                            ("ms", d.get("ms").clone()),
                            ("stage", det.get("stage").clone()),
                            ("cell", det.get("cell").clone()),
                            ("why", det.get("why").clone()),
                        ]));
                        while q.len() > 120 {
                            q.pop_front();
                        }
                    }
                }),
                ..Opts::default()
            };
            let ended: Ended = Pulse {
                fut: Box::pin(run_worker(&mut job, &w.name, &mut env, &mut o, &working)),
                heart,
                io: io.clone(),
            }
            .await;
            let mut detail = ended.to_json();
            if ended.ended == "finished" {
                let d = crate::work::builder::run::view(&env, |v| w.sh.diff(v).len());
                detail = j::merge(detail, j::o(vec![("diff", j::i(d as i64))]));
            }
            Outcome {
                ok: ended.ended == "finished",
                reason: if ended.ended == "finished" {
                    None
                } else if ended.ended == "cancelled" {
                    Some(Reason::Cancelled)
                } else {
                    Some(Reason::Internal)
                },
                detail,
                ticks: 0,
                ms: 0.0,
                phases: Vec::new(),
                trace: Vec::new(),
            }
        })
    });
    JobRun { make, pulse: None }
}

/// A world view over a store snapshot (the job's progress in its detail: what the service's bots hold).
struct SnapView<'a> {
    snap: crate::world::Snapshot<'a>,
    reg: &'a crate::data::Registry,
    table: &'a aipcore::table::Table,
}
impl View for SnapView<'_> {
    fn sid(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.snap.state(x, y, z)
    }
    fn kind_of(&self, s: u32) -> K {
        crate::skills::world::kind_of_state(self.table, s, false)
    }
    fn name_of(&self, s: u32) -> &str {
        crate::work::pat::bare(self.reg.state_name(s))
    }
    fn prop_of(&self, s: u32, k: &str) -> Option<&str> {
        self.reg.state_property(s, k).map(|v| match v {
            crate::data::PropValue::Bool(true) => "true",
            crate::data::PropValue::Bool(false) => "false",
            crate::data::PropValue::Str(t) => t,
        })
    }
}

impl super::Service {
    /// The order of one worker (a resumed one too): its record's work env, the job's spec.
    pub(super) fn order_worker(&self, g: &mut Inner, jb: &mut BJob, bi: usize) -> bool {
        let scripts = g.settings.get("scripts").bool() != Some(false);
        let name = jb.bots[bi].name.clone();
        let seq = g.cmd_seq + 1;
        let Some(r) = g.bots.get_mut(&name) else {
            return false;
        };
        if r.state != "online" {
            return false;
        }
        g.cmd_seq = seq;
        let Some(r) = g.bots.get_mut(&name) else {
            return false;
        };
        let ctl = r.ctl.clone();
        let wctx = WorkCtx {
            work: self.work.clone(),
            ws: self.ws.clone(),
            per_bot: r.per_bot.clone(),
            rcon: self
                .rcon
                .clone()
                .map(|l| Arc::new(move |c: &str| l.command(c)) as crate::work::bot::env::Rcon),
            moved: {
                let c = ctl.clone();
                Some(Arc::new(move |m: Json| c.moved(m)) as crate::work::bot::env::Moved)
            },
        };
        let cancel = Cancel::default();
        r.job = j::s(&jb.id);
        ctl.order(Order {
            id: seq,
            name: "build".into(),
            args: Json::Null,
            routed: false,
            cancel: cancel.clone(),
            kind: Kind::Job(worker_run(WorkerSpec {
                sh: jb.sh.clone(),
                name: name.clone(),
                wctx,
                dim: jb.dim.clone(),
                origin: jb.spec.get("origin").clone(),
                scripts,
                recent: jb.recent.clone(),
            })),
        });
        let b = &mut jb.bots[bi];
        b.order = seq;
        b.cancel = cancel;
        b.running = true;
        b.ended = None;
        b.resume_at = None;
        b.retired = None;
        true
    }

    /// jobs.js `_buildFrom(b, origin, spec, structure, extra)` with `spec.start`: the blueprint read from `jobs/<file>`, the build job, one
    /// worker per bot.
    pub(super) fn build_from(&self, spec: &BuildSpec) -> Result<Json, Error> {
        {
            let g = lock(&self.inner);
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
        let busy = |names: &[String]| {
            lock(&self.builds).jobs.iter().any(|j| {
                j.state == "running"
                    && j.bots
                        .iter()
                        .any(|b| (b.running || b.resume_at.is_some()) && names.contains(&b.name))
            })
        };
        if busy(&spec.bots) {
            return Err(Error::new("conflict", "a bot works on a running build job"));
        }
        let p = self.cfg.data.join("jobs").join(&spec.file);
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
        // one area per bot (builder/posts.js): the number asked for, else the bots named, else one
        let zones = spec.zones.unwrap_or(spec.bots.len() as i64).clamp(1, 8);
        let mode = crate::work::builder::order::Mode::of(&spec.mode);
        let weights = crate::work::builder::policy::from_env(std::path::Path::new("."));
        let po = plan::Opts {
            zones: zones as f64,
            mode,
            window: spec.window as f64,
            weights,
            ..plan::Opts::default()
        };
        let clocks = self.clocks;
        let clock: crate::work::builder::job::Clock = Arc::new(move || clocks.wall());
        let sh = create_build_job(&cells, spec.origin, ledger_opts(LEASE_MS, None), &po, clock)
            .map_err(Error::invalid)?;
        let id = {
            let mut g = lock(&self.inner);
            g.seq += 1.0;
            format!("j{}", crate::work::js::num_str(g.seq))
        };
        let plan = &sh.core.plan;
        let materials = Json::Obj(
            plan.materials
                .iter()
                .map(|(k, v)| (k.clone(), j::n(*v)))
                .collect(),
        );
        let summary = j::o(vec![
            ("size", j::arr3(bp.size)),
            ("count", j::i(plan.count as i64)),
            (
                "unsupported",
                j::a(plan.unsupported.iter().map(|s| j::s(s)).collect()),
            ),
            ("materials", materials),
            (
                "skipped",
                j::o(vec![
                    ("flow", j::i(plan.skipped.flow as i64)),
                    ("derived", j::i(plan.skipped.derived as i64)),
                    ("unbuildable", j::i(plan.skipped.unbuildable as i64)),
                ]),
            ),
        ]);
        let mut sp = vec![
            ("structure", Json::Null),
            ("origin", j::cell(spec.origin)),
            ("file", j::s(&spec.file)),
            ("zones", j::i(zones)),
            ("mode", j::s(&spec.mode)),
            ("window", j::i(spec.window)),
        ];
        if let Some(t) = spec.tile {
            sp.push(("tile", j::i(t)));
        }
        sp.push(("dim", spec.dim.as_deref().map_or(Json::Null, j::s)));
        let now = self.clocks.wall();
        let mut jb = BJob {
            id: id.clone(),
            name: spec.name.clone().unwrap_or_else(|| "build".into()),
            spec: j::o(sp),
            summary,
            state: "running".into(),
            created: super::wall(),
            started: super::wall(),
            ended: None,
            sh,
            bots: spec
                .bots
                .iter()
                .map(|n| BBot {
                    name: n.clone(),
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
                })
                .collect(),
            repairs: 0,
            repair_at: None,
            diff: None,
            dim: spec.dim.clone(),
            recent: Arc::new(Mutex::new(VecDeque::new())),
            pushed: "running".into(),
        };
        let _ = now;
        {
            let mut g = lock(&self.inner);
            for bi in 0..jb.bots.len() {
                self.order_worker(&mut g, &mut jb, bi);
            }
            super::Service::dirty(&mut g);
        }
        let v = build_view(&jb, false);
        let n = jb.bots.len();
        lock(&self.builds).jobs.push(jb);
        self.note(
            "info",
            &format!("job {id} created: build with {n} bots, {zones} areas"),
        );
        Ok(v)
    }

    /// Whether `id` is a build job of the host.
    pub(super) fn is_build(&self, id: &str) -> bool {
        lock(&self.builds).jobs.iter().any(|j| j.id == id)
    }

    /// The build jobs' views (status).
    pub(super) fn build_views(&self) -> Vec<Json> {
        lock(&self.builds)
            .jobs
            .iter()
            .map(|j| build_view(j, false))
            .collect()
    }

    /// `jobDetail(id)` of a build job: the view with the ledger's report, the recent units, the region, and the cells the service's
    /// worlds hold right (`cells: {count, right, unloaded}`: the progress, read from the host's world store, never a verdict).
    pub(super) fn build_detail(&self, id: &str) -> Result<Json, Error> {
        let (v, sh, dim) = {
            let r = lock(&self.builds);
            let jb = r
                .jobs
                .iter()
                .find(|j| j.id == id)
                .ok_or_else(|| Error::new("not_found", format!("no build job {id}")))?;
            (build_view(jb, true), jb.sh.clone(), jb.dim.clone())
        };
        let sc = super::proto::Scope {
            dim: Some(canon_dim(dim.as_deref().unwrap_or("overworld"))),
            bot: None,
        };
        let worlds = self.worlds_in(&sc);
        let plan = &sh.core.plan;
        let cells = match worlds.first() {
            Some(w) => {
                let mut v = SnapView {
                    snap: w.snapshot(),
                    reg: &self.kit.reg,
                    table: &self.kit.table,
                };
                let unloaded = plan
                    .cells
                    .iter()
                    .filter(|c| v.sid(c.p[0], c.p[1], c.p[2]).is_none())
                    .count();
                let missing = sh.diff(&mut v).len();
                j::o(vec![
                    ("count", j::i(plan.count as i64)),
                    ("right", j::i(plan.count as i64 - missing as i64)),
                    ("unloaded", j::i(unloaded as i64)),
                ])
            }
            None => Json::Null,
        };
        Ok(j::merge(v, j::o(vec![("cells", cells)])))
    }

    /// `cancelJob(id)` of a build job: every worker's order cancelled, the bots freed.
    pub(super) fn build_cancel(&self, id: &str) -> Result<Json, Error> {
        let mut g = lock(&self.inner);
        let mut r = lock(&self.builds);
        let jb = r
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| Error::new("not_found", format!("no build job {id}")))?;
        if !matches!(jb.state.as_str(), "running" | "ready" | "paused") {
            return Err(Error::new("conflict", format!("job is {}", jb.state)));
        }
        jb.state = "cancelled".into();
        jb.ended = Some(super::wall());
        for b in &mut jb.bots {
            b.cancel.cancel();
            b.resume_at = None;
            if let Some(rec) = g.bots.get_mut(&b.name) {
                if rec.job.str() == Some(id) {
                    rec.job = Json::Null;
                }
            }
        }
        super::Service::dirty(&mut g);
        Ok(build_view(jb, false))
    }

    /// A bot's order ended (`_workerEnded`): true with a note line when it was a build worker. The service's lock is held.
    pub(super) fn build_ended(
        &self,
        g: &mut Inner,
        bot: &str,
        order: u64,
        o: &Outcome,
    ) -> Option<String> {
        let now = self.clocks.wall();
        let has_sources = {
            let s = crate::work::shared::read(&self.ws.sites);
            !s.sources(None, None).is_empty()
        };
        let mut r = lock(&self.builds);
        let jb = r.jobs.iter_mut().find(|j| {
            j.bots
                .iter()
                .any(|b| b.name == bot && b.order == order && b.running)
        })?;
        let bi = jb
            .bots
            .iter()
            .position(|b| b.name == bot && b.order == order)?;
        let e = o
            .detail
            .get("ended")
            .str()
            .map(str::to_string)
            .unwrap_or_else(|| o.reason.map_or("error", |r| r.as_str()).to_string());
        let units = o.detail.get("units").num().unwrap_or(0.0);
        let mut last = o.detail.get("last").str().map(str::to_string);
        if let Some(d) = o.detail.get("diff").num() {
            jb.diff = Some(d);
        }
        let running_job = jb.state == "running";
        let b = &mut jb.bots[bi];
        b.running = false;
        b.ended = Some(e.clone());
        // a finished unit resets the supervisor's tries (workers.js: `rec.autoTries = 0` on every unit done)
        if units > 0.0 {
            b.auto_tries = 0;
        }
        let mut line = format!("job {}: {bot} ended {e}", jb.id);
        if running_job && !b.cancel.is_set() {
            match e.as_str() {
                "died" => b.resume_at = Some(now + 4000.0),
                // `_startWorker` walks it to the gate of the job's dimension (`_enterDim`); a failed entry is retried by the supervisor
                "wrong_dimension" => b.resume_at = Some(now + 2000.0),
                "enter_failed" => {
                    line = format!(
                        "{line}; bot {bot}: could not get into {} ({})",
                        jb.dim.as_deref().unwrap_or("overworld"),
                        o.detail
                            .get("enter")
                            .get("reason")
                            .str()
                            .unwrap_or("undefined")
                    )
                }
                "unhealthy" => {
                    let missing = matches!(last.as_deref(), Some("missing_item" | "missing_tool"));
                    if missing && has_sources {
                        last = Some("supply".into());
                    }
                    if last.as_deref() == Some("missing_tool") {
                        b.retired = Some("waiting for a tool (the replace-tool scripts are not ported to the host)".into());
                    } else {
                        if units > 0.0 {
                            b.cool = 0;
                        }
                        b.cool += 1;
                        let k = 2f64.powi((b.cool - 1).min(6) as i32).min(24.0);
                        b.resume_at = Some(now + COOL_MS * k);
                        b.retired = Some(format!(
                            "cooling down after {} (try {}), resumes by itself",
                            last.as_deref().unwrap_or("repeated failures"),
                            b.cool
                        ));
                    }
                }
                "error" => b.retired = Some(format!("error: {}", o.detail)),
                _ => {}
            }
            if let Some(rt) = &b.retired {
                line = format!("{line}; bot {bot} {rt}");
            }
        }
        b.last = last;
        let finished = crate::work::bot::worker::Ledger::finished(&*crate::work::builder::job::lk(
            &jb.sh.ledger,
        ));
        if running_job && finished {
            if let Some(l) = maybe_finish(jb, g, now) {
                line = format!("{line}; {l}");
            }
        }
        Some(line)
    }

    /// The build jobs' timers (resumed workers, quick repair passes) and the `job` events of changed states. Called by the pass.
    pub(super) fn builds_pass(&self) {
        let now = self.clocks.wall();
        let mut notes = Vec::new();
        let mut events = Vec::new();
        {
            let mut g = lock(&self.inner);
            let mut r = lock(&self.builds);
            for jb in &mut r.jobs {
                if jb.state == "running" {
                    for bi in 0..jb.bots.len() {
                        if jb.bots[bi].resume_at.is_some_and(|t| now >= t) {
                            jb.bots[bi].resume_at = None;
                            if self.order_worker(&mut g, jb, bi) {
                                notes.push(format!(
                                    "job {}: {} back to work",
                                    jb.id, jb.bots[bi].name
                                ));
                            }
                        }
                    }
                    // `_watchResume`: a bot of the running job with no worker, no script and no command is put back to work after a pause that
                    // grows with each try (6 s, 12 s ... 2 min; 5 min while it waits for a tool); cooling bots have their own timer
                    let finished = crate::work::bot::worker::Ledger::finished(
                        &*crate::work::builder::job::lk(&jb.sh.ledger),
                    );
                    for bi in 0..jb.bots.len() {
                        let b = &jb.bots[bi];
                        let free = g.bots.get(&b.name).is_some_and(|r| {
                            r.state == "online"
                                && r.script.is_none()
                                && !r.cmd.as_ref().is_some_and(|c| c.status == "running")
                        });
                        if b.running
                            || b.resume_at.is_some()
                            || !free
                            || finished
                            || b.cancel.is_set()
                        {
                            jb.bots[bi].idle_since = None;
                            continue;
                        }
                        let Some(since) = b.idle_since else {
                            jb.bots[bi].idle_since = Some(now);
                            continue;
                        };
                        let waiting = b
                            .retired
                            .as_deref()
                            .is_some_and(|r| r.starts_with("waiting"));
                        let pause = if waiting {
                            300000.0
                        } else {
                            (6000.0 * 2f64.powi(b.auto_tries.min(4) as i32)).min(120000.0)
                        };
                        if now - since < pause {
                            continue;
                        }
                        jb.bots[bi].auto_tries += 1;
                        jb.bots[bi].idle_since = None;
                        let tries = jb.bots[bi].auto_tries;
                        if self.order_worker(&mut g, jb, bi) {
                            notes.push(format!(
                                "bot {} was idle on running job {}: resumed automatically (try {tries})",
                                jb.bots[bi].name, jb.id
                            ));
                        }
                    }
                    if jb.repair_at.is_some_and(|t| now >= t) {
                        jb.repair_at = None;
                        let n = crate::work::builder::job::lk(&jb.sh.ledger)
                            .requeue_stuck(now, &mut retriable);
                        if n > 0 {
                            for bi in 0..jb.bots.len() {
                                self.order_worker(&mut g, jb, bi);
                            }
                            notes.push(format!("job {}: repair pass, {n} units requeued", jb.id));
                        } else if let Some(l) = maybe_finish(jb, &mut g, now) {
                            notes.push(l);
                        }
                    }
                }
                if jb.state != jb.pushed {
                    jb.pushed = jb.state.clone();
                    events.push(super::proto::event("job", build_view(jb, false)));
                }
            }
        }
        for n in notes {
            self.note("info", &n);
        }
        for e in events {
            self.broadcast(&e);
        }
    }
}

/// workers.js `_maybeFinish(job)`: when no worker runs, a quick repair pass for the stuck units (six at most), else the job is finished.
fn maybe_finish(jb: &mut BJob, g: &mut Inner, now: f64) -> Option<String> {
    if jb.bots.iter().any(|b| b.running) {
        return None;
    }
    let (stuck_n, any_retriable) = {
        let l = crate::work::builder::job::lk(&jb.sh.ledger);
        (l.stuck.len(), l.stuck.iter().any(retriable))
    };
    if any_retriable && jb.repairs < QUICK_REPAIRS {
        jb.repairs += 1;
        let wait = (REPAIR_MS * 2f64.powi(jb.repairs as i32 - 1)).min(60000.0);
        jb.repair_at = Some(now + wait);
        return Some(format!(
            "job {}: {stuck_n} stuck units, repair pass {} of {QUICK_REPAIRS} in {} s",
            jb.id,
            jb.repairs,
            (wait / 1000.0).round()
        ));
    }
    jb.state = "finished".into();
    jb.ended = Some(super::wall());
    for b in &jb.bots {
        if let Some(r) = g.bots.get_mut(&b.name) {
            if r.job.str() == Some(jb.id.as_str()) {
                r.job = Json::Null;
            }
        }
    }
    super::Service::dirty(g);
    let p = crate::work::builder::job::lk(&jb.sh.ledger).progress();
    Some(format!(
        "job {} finished: {}{}",
        jb.id,
        p.to_json(),
        jb.diff.map_or(String::new(), |d| format!(" diff {d}"))
    ))
}

/// views.js `_jobView(job, full)` of a build job.
pub fn build_view(jb: &BJob, full: bool) -> Json {
    let l = crate::work::builder::job::lk(&jb.sh.ledger);
    let p = l.progress();
    let b = jb.sh.core.plan.bx;
    let workers = jb.bots.iter().filter(|b| b.running).count();
    let mut v = vec![
        ("id", j::s(&jb.id)),
        ("kind", j::s("build")),
        ("name", j::s(&jb.name)),
        ("state", j::s(&jb.state)),
        ("spec", jb.spec.clone()),
        ("progress", p.to_json()),
        (
            "bots",
            j::a(jb.bots.iter().map(|b| j::s(&b.name)).collect()),
        ),
        ("stuck", j::i(l.stuck.len() as i64)),
        ("repairs", j::i(jb.repairs.into())),
        ("auto", Json::Null),
        ("workers", j::i(workers as i64)),
        ("created", j::n(jb.created)),
        ("started", j::n(jb.started)),
        ("ended", jb.ended.map_or(Json::Null, j::n)),
        ("diff", jb.diff.map_or(Json::Null, j::n)),
        ("summary", jb.summary.clone()),
        (
            "box",
            j::o(vec![
                ("x0", j::i(b[0].into())),
                ("x1", j::i(b[1].into())),
                ("z0", j::i(b[2].into())),
                ("z1", j::i(b[3].into())),
                ("y0", j::i(b[4].into())),
                ("y1", j::i(b[5].into())),
            ]),
        ),
        ("lanes", Json::Null),
        (
            "retired",
            Json::Obj(
                jb.bots
                    .iter()
                    .filter_map(|b| b.retired.as_ref().map(|r| (b.name.clone(), j::s(r))))
                    .collect(),
            ),
        ),
    ];
    let blocked =
        jb.state == "running" && workers == 0 && !crate::work::bot::worker::Ledger::finished(&*l);
    v.push((
        "blocked",
        if blocked {
            j::s("no bot is working")
        } else {
            Json::Null
        },
    ));
    if full {
        v.push(("report", l.report().to_json()));
        v.push((
            "recent",
            j::a(
                lock(&jb.recent)
                    .iter()
                    .rev()
                    .take(60)
                    .rev()
                    .cloned()
                    .collect(),
            ),
        ));
        let regions: Vec<Json> = l
            .regions
            .values()
            .map(|r| {
                j::o(vec![
                    ("id", j::s(&r.id)),
                    (
                        "anchor",
                        j::o(vec![("x", j::n(r.anchor.x)), ("z", j::n(r.anchor.z))]),
                    ),
                    ("n", j::i(r.n as i64)),
                    ("done", j::n(r.done_n as f64)),
                    ("stuck", j::n(r.stuck_n as f64)),
                    ("leased", j::n(r.leased_n as f64)),
                    ("meta", r.meta.clone()),
                ])
            })
            .collect();
        v.push(("regions", j::a(regions)));
        let st: Vec<Json> = l
            .regions
            .get(&"b0".to_string())
            .map(|r| r.state.iter().map(|&s| j::i(s.into())).collect())
            .unwrap_or_default();
        v.push(("units", j::a(st)));
    }
    j::o(v)
}
