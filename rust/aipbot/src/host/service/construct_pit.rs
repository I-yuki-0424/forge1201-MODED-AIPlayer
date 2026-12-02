//! The construct job's pit phase in the host (construct.js `_driveConstruct`'s `work`: the bot's work env and the worker's options; job.js
//! `planPit`'s `pit.createPitJob(box, PIT_LEDGER, {lanes, method, road: false, plants: true})`; drive.js `clearByPit` runs `runWorker` over it).
//!
//! Interim (build crews part): the pit part of TASK-087 wires the same seam with its own worker plumbing (heartbeat through the brain's pulse,
//! the unit's stop, the tool scripts); when it merges, its version replaces this one. This one: the heartbeat is pulsed from the worker's own
//! polls (every pass of the bot's task), no recovery scripts (construct.js passes them when `settings.scripts`: a missing tool or item ends the
//! unit as a failure here), no policy (as construct.js: the env's policy is unset).

use super::brain::WorkCtx;
use crate::build::drive::run::PitWork;
use crate::build::drive::{Dx, Tok};
use crate::build::job::{PitFactory, PitHandle};
use crate::build::ledger::{Cell, Clock};
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::Cancel;
use crate::work::bot::worker::{self, Heart};
use crate::work::jobs::crew::{self, Ledger as CrewLedger, Pos, RegionSpec};
use crate::work::jobs::pit::{Meta, Method, PitBox, Plan, TILE};
use crate::work::jobs::pit_job::{create_pit_job, PitJob, PitOpts};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};

/// The pit job of a construct job's current round (set by the factory when job.rs plans a round).
pub type CrewPit = PitJob<CrewLedger<Meta>>;
pub type Slot = Arc<Mutex<Option<CrewPit>>>;

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// common.js PIT_LEDGER (`gate: true, leaseMs: 45000, maxAttempts: 10, maxLead: Infinity, lanes: true, sameLimit: 2, holdMs: 5000`) with
/// createPitJob's `lookahead: 2`.
fn pit_ledger(plan: &Plan, clock: Clock) -> CrewLedger<Meta> {
    let o = crew::Opts {
        gate: true,
        lease_ms: 45000.0,
        max_attempts: 10.0,
        max_lead: f64::INFINITY,
        lanes: true,
        same_limit: 2.0,
        hold_ms: 5000.0,
        lookahead: 2.0,
        ..crew::Opts::default()
    };
    let mut l = CrewLedger::with_clock(o, clock);
    for r in &plan.regions {
        // (plan_pit makes ids unique and layers / rows >= 1: an add that fails is the JS's throw)
        let _ = l.add_region(RegionSpec {
            id: r.id.clone(),
            anchor: Pos {
                x: r.anchor[0],
                z: r.anchor[1],
            },
            layers: r.layers.max(0) as usize,
            rows: r.rows.max(0) as usize,
            deps: Vec::new(),
            meta: r.meta.clone(),
            hooks: None,
        });
    }
    l
}

struct Handle(Option<CrewPit>);
impl PitHandle for Handle {
    fn wrap_up(&mut self) {
        if let Some(p) = &self.0 {
            p.wrap_up();
        }
    }
    fn progress(&self) -> String {
        self.0.as_ref().map_or("{}".into(), |p| {
            lock(&p.ledger).inner.progress().to_json().to_string()
        })
    }
    fn regions(&self) -> usize {
        self.0.as_ref().map_or(0, |p| p.plan.regions.len())
    }
}

/// job.rs's `pit_factory`: a round's pit job, kept in `slot` for the crew's workers.
pub fn factory(slot: Slot, clock: Clock) -> PitFactory {
    Arc::new(
        move |b: crate::build::job::PitBox, lanes: usize, method: &str| {
            let bx = PitBox {
                x0: b.x0,
                z0: b.z0,
                x1: b.x1,
                z1: b.z1,
                top: b.top,
                bottom: b.bottom,
            };
            let c = clock.clone();
            let made = create_pit_job(
                &bx,
                &PitOpts {
                    lanes,
                    method: Method::parse(method).unwrap_or(Method::Sweep),
                    tile: TILE,
                    road: false,
                    plants: true,
                },
                |plan| pit_ledger(plan, c),
            );
            // (a plan error, the unit cap of a huge site: the JS throws out of planPit; here no pit job, and the drive ends the phase)
            let job = made.ok();
            *lock(&slot) = job.clone();
            Box::new(Handle(job)) as Box<dyn PitHandle>
        },
    )
}

/// One bot's pit work for its construct drive.
pub struct ConstructPit {
    pub slot: Slot,
    pub wctx: WorkCtx,
    pub name: String,
    /// the job's dimension (canonical: overworld, nether, end)
    pub dim: String,
    /// the order's cancel (the env's)
    pub cancel: Cancel,
    /// the box and dimension the last run worked (take_temps)
    last: Mutex<Option<(PitBox, String)>>,
}

impl ConstructPit {
    pub fn new(slot: Slot, wctx: WorkCtx, name: &str, dim: &str, cancel: Cancel) -> ConstructPit {
        ConstructPit {
            slot,
            wctx,
            name: name.to_string(),
            dim: dim.to_string(),
            cancel,
            last: Mutex::new(None),
        }
    }
}

/// The worker's future with its heartbeat pulsed before every poll (worker.js's interval).
struct Pulsed<F> {
    inner: Pin<Box<F>>,
    heart: Heart,
    io: Arc<crate::skills::exec::Io>,
}
impl<F: Future> Future for Pulsed<F> {
    type Output = F::Output;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let now = self.io.bot().act.at.wall;
        self.heart.pulse(now);
        self.inner.as_mut().poll(cx)
    }
}

impl PitWork for ConstructPit {
    fn run<'a>(&'a self, dx: &'a Dx, _cancel: Tok) -> Step<'a, Option<String>> {
        Box::pin(async move {
            let job = lock(&self.slot).clone()?;
            let bx = job.plan.box_;
            let mut rules = (*dx.rules).clone();
            rules.mine_box = Some(crate::skills::options::MineBox {
                x0: bx.x0,
                x1: bx.x1,
                z0: bx.z0,
                z1: bx.z1,
                top: bx.top,
                bottom: bx.bottom,
            });
            // env.js configure's planNodes (the service's `o.planNodes || 6000`)
            rules.opts.plan_nodes = 6000.0;
            let mut env = self
                .wctx
                .env(dx.io.clone(), Arc::new(rules), self.cancel.clone());
            env.sites = Some({
                let g = crate::work::shared::read(&self.wctx.ws.sites);
                crate::work::sites::Sites {
                    map: g.map.clone(),
                    migrated: Vec::new(),
                    reach: g.reach,
                }
            });
            env.job_dim = Some(self.dim.clone());
            env.within = Some(bx.to_json());
            env.work.worker = true;
            env.guard = Some(crate::work::bot::guard::Guard::default());
            env.guard_since = env.now();
            *lock(&self.last) = Some((bx, self.dim.clone()));
            let mut job2 = job.clone();
            let (heart, working) = worker::heart_of(&job2, &self.name);
            let mut o = worker::Opts {
                policy: None,
                poll_ms: 1000.0,
                batch: 1,
                backoff: worker::backoff_ms,
                handlers: Vec::new(),
                on_event: Box::new(|_: &str, _: Json| {}),
            };
            let name = self.name.clone();
            let io = dx.io.clone();
            let e = Pulsed {
                inner: Box::pin(async {
                    worker::run_worker(&mut job2, &name, &mut env, &mut o, &working).await
                }),
                heart,
                io,
            }
            .await;
            Some(e.ended)
        })
    }
    fn take_temps(&self, name: &str, margin: i32) -> Vec<(Cell, String)> {
        let Some((b, dim)) = lock(&self.last).clone() else {
            return Vec::new();
        };
        let mut t = crate::work::shared::write(&self.wctx.ws.temps);
        let hits: Vec<(Cell, String)> = t
            .list(|q| {
                q.by.as_deref() == Some(name)
                    && *q.dim == *dim
                    && q.x >= b.x0 - margin
                    && q.x <= b.x1 + margin
                    && q.z >= b.z0 - margin
                    && q.z <= b.z1 + margin
                    && q.y >= b.bottom - margin
                    && q.y <= b.top + margin
            })
            .into_iter()
            .map(|q| ((q.x, q.y, q.z), q.kind.to_string()))
            .collect();
        for (c, _) in &hits {
            t.remove(&dim, *c);
        }
        hits
    }
}
