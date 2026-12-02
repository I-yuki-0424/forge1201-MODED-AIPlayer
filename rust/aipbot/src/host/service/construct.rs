//! The construct job in the host (src/work/service/construct.js): a .litematic placement built by a survival crew (build/drive.rs). As in JS,
//! the construct job is not a worker job: every bot of the crew runs `drive` (one [`brain::Kind::Job`] order per bot, its future the drive's),
//! the crew shares one `BuildJob`. Its pit phase would run through the worker loop (build::drive::run::PitWork); no pit job is ported, so
//! the drive runs without one (as the JS drive with `pitWork` null: the build digs its own clear tasks).
//!
//! The .litematic is read from the service's data dir (`jobs/<file>`, written there by the caller as construct.js stores `jobs/<id>.litematic`):
//! no bytes cross the socket (the 4 KiB args cap).

use super::brain::{JobMake, JobRun};
use super::proto::{ConstructSpec, Error};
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

/// One bot of a construct job: its order and the drive's end.
pub struct CBot {
    pub name: String,
    pub order: u64,
    pub cancel: Cancel,
    pub ended: Option<String>,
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
    pub bots: Vec<CBot>,
}

/// The host's construct jobs.
#[derive(Default)]
pub struct Registry {
    pub jobs: Vec<CJob>,
    /// the jobs' log lines, noted by the service's pass (a drive logs with its job locked: the note's own lock is not taken there)
    pub lines: Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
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
        let lines = super::lock(&self.constructs).lines.clone();
        let idl = id.clone();
        let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |m: &str| {
            let mut q = super::lock(&lines);
            q.push_back(format!("job {idl}: {m}"));
            while q.len() > 4000 {
                q.pop_front();
            }
        });
        let clocks = self.clocks;
        let now: crate::build::ledger::Clock = Arc::new(move || clocks.wall());
        let temp_only = crate::work::shared::read(&self.ws.temp_blocks).only();
        let crew = crew_of(t, now.clone(), log, temp_only);
        // the site's terrain through the pit (job.js planPit -> the work layer's pit job, worked by each bot's pit worker: pit.rs)
        let slot: super::pit::PitSlot = Arc::new(std::sync::Mutex::new(None));
        crew.job().pit_factory = Some(super::pit::pit_factory(slot.clone(), now));
        let lines2 = super::lock(&self.constructs).lines.clone();
        let pit_note: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |m: &str| {
            let mut q = super::lock(&lines2);
            q.push_back(m.to_string());
            while q.len() > 4000 {
                q.pop_front();
            }
        });
        // _supplySites: tagged containers of purpose materials, tools or free a bot may take from, in the job's dimension
        let dim = spec.dim.clone().unwrap_or_else(|| "overworld".into());
        let canon = |d: &str| {
            d.trim_start_matches("minecraft:")
                .replace("the_nether", "nether")
                .replace("the_end", "end")
        };
        let sites: Vec<Site> = {
            let s = crate::work::shared::read(&self.ws.sites);
            s.list()
                .into_iter()
                .filter(|x| {
                    ["materials", "tools", "free"].contains(&x.purpose.as_str())
                        && s.withdrawable(x)
                        && canon(x.dim.as_deref().unwrap_or("overworld")) == canon(&dim)
                })
                .map(|x| Site {
                    x: x.x,
                    y: x.y,
                    z: x.z,
                    holds_all: None,
                    holds_at: 0.0,
                })
                .collect()
        };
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
        let mut bots = Vec::new();
        {
            let mut g = super::lock(&self.inner);
            let scripts_on = g.settings.get("scripts").bool() != Some(false);
            let defend = g.settings.get("defend").bool() != Some(false);
            let jdim = spec
                .dim
                .as_deref()
                .and_then(|d| crate::work::world::dimensions::canon(Some(d)));
            for n in &spec.bots {
                let pw = g.bots.get(n).map(|r| {
                    Arc::new(super::pit::HostPitWork::new(
                        slot.clone(),
                        self.pit_wctx(r),
                        n,
                        jdim.clone(),
                        scripts_on,
                        defend,
                        self.kit.reg.clone(),
                        pit_note.clone(),
                    ))
                });
                let seq = g.cmd_seq + 1;
                g.cmd_seq = seq;
                let Some(r) = g.bots.get_mut(n) else { continue };
                let cancel = Cancel::default();
                r.job = j::s(&id);
                r.ctl.order(super::brain::Order {
                    id: seq,
                    name: "construct".into(),
                    args: Json::Null,
                    routed: false,
                    cancel: cancel.clone(),
                    kind: super::brain::Kind::Job(run_of(
                        crew.clone(),
                        n.clone(),
                        sites.clone(),
                        pw,
                    )),
                });
                bots.push(CBot {
                    name: n.clone(),
                    order: seq,
                    cancel,
                    ended: None,
                });
            }
            super::Service::dirty(&mut g);
        }
        let jb = CJob {
            id: id.clone(),
            name,
            crew,
            spec: jspec,
            summary,
            state: "running".into(),
            created: super::wall(),
            bots,
        };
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

    /// `jobDetail(id)` of a construct job.
    pub(super) fn job_detail(&self, id: &str) -> Result<Json, Error> {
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

impl Registry {
    pub fn get(&self, id: &str) -> Option<&CJob> {
        self.jobs.iter().find(|j| j.id == id)
    }
    /// A bot's order ended: true when it was a construct order (its `ended` kept; the job is done when every bot ended).
    pub fn ended(&mut self, bot: &str, order: u64, o: &Outcome) -> Option<String> {
        for jb in &mut self.jobs {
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
                // (the job's lock is not taken here: the service's lock is held; "finished" is the drive's own word for done)
                if jb.bots.iter().all(|b| b.ended.is_some()) && jb.state == "running" {
                    jb.state = if jb
                        .bots
                        .iter()
                        .any(|b| b.ended.as_deref() == Some("finished"))
                    {
                        "done".into()
                    } else {
                        "stopped".into()
                    };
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
    let mut job = BuildJob::new(Arc::new(t), now, log);
    job.temp_only = temp_only;
    Crew::new(job, None, Arc::new(Recover::new()))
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
        (
            "bots",
            j::a(jb.bots.iter().map(|b| j::s(&b.name)).collect()),
        ),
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
        (
            "bots",
            j::a(jb.bots.iter().map(|b| j::s(&b.name)).collect()),
        ),
        ("created", j::n(jb.created)),
    ])
}
