//! One served bot on the scheduler (docs/proposed/bot-rust/service.md section 4): the [`Ctl`] the service threads and the bot's worker
//! share (orders in, a snapshot and finished commands out), the [`SvcBrain`] that runs the bot's command as a [`Task`] at the JS moments
//! (a physicsTick after the step, the resume after the position update), the router's dependencies on this host ([`HostDeps`]) and the
//! work layer's facts for the action layer ([`HostSite`]).
//!
//! Where the work bot plugs in later: the worker loop of src/work/bot/worker.js becomes a second kind of order (a job's unit) run by the
//! same brain; `HostDeps::travel` becomes NAV + the experts (rust/aipbot/src/nav, experts) instead of the plain `move_to` it is now.

use crate::bot::{At, Bot};
use crate::host::sched::Brain;
use crate::proto::json::Json;
use crate::skills::exec::{Io, Task};
use crate::skills::options::{dim_of, Site, Temp};
use crate::skills::runner::{j, Cancel, Outcome, Reason};
use crate::skills::{self, ExecOpts, Rules};
use crate::stack::router::{self, Deps, Step, Travel};
use crate::work::bot::env::{BotEnv, PerBot, Work};
use crate::work::bot::watch::{Cx, Watcher};
use crate::work::bot::Pack;
use crate::work::shared::{read, write, WorkShared};
use crate::work::temps::{clean_near, AddSpec};
use crate::world::World;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// How often a bot's snapshot is refreshed (real ms): the first part of the mirror's staleness bound.
pub const SNAP_MS: f64 = 50.0;

/// A command for the bot's brain.
pub struct Order {
    pub id: u64,
    pub name: String,
    pub args: Json,
    /// through the router (src/stack, router.js ROUTED) or straight to the instruction
    pub routed: bool,
    pub cancel: Cancel,
    pub kind: Kind,
}

/// What an order runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// an action-layer instruction (through the router when `routed`: over the work env when the brain has the work layer)
    Instr,
    /// an operator command the work env carries out (commands.js `_exec`: move_to by climb / travel, deposit / withdraw through the
    /// container's line, build_bridge, surface)
    Op,
    /// a work-layer script (script.js `runScript` over env.js `botEnv`): its result is the script's outcome, in the detail
    Script {
        script: Json,
        policy: Option<Json>,
        sites: Option<Json>,
    },
    /// a job's bot (the construct job's drive, service/construct.rs): the job makes the task's future
    Job(JobRun),
}

/// A job's run of one bot: makes its future over the bot's Io, its world rules and the order's cancel.
#[derive(Clone)]
pub struct JobRun {
    pub make: JobMake,
    /// called at every physics tick of the bot while the job's task runs, before the task sees the tick: the worker's lease
    /// heartbeat ([`crate::work::bot::worker::Heart`]) and the unit's stop (env.js `unitCancel`, read by the JS at each of its checks)
    pub pulse: Option<Pulse>,
}
/// A job's per-tick hook: (the bot, its rules, the bot's wall clock).
pub type Pulse = Arc<dyn Fn(&Bot, &Rules, f64) + Send + Sync>;
/// The future of a job's bot.
pub type JobMake =
    Arc<dyn Fn(Arc<Io>, Arc<Rules>, Cancel) -> crate::skills::exec::Fut<Outcome> + Send + Sync>;
impl std::fmt::Debug for JobRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JobRun")
    }
}
impl PartialEq for JobRun {
    fn eq(&self, o: &JobRun) -> bool {
        Arc::ptr_eq(&self.make, &o.make)
    }
}

/// The work layer of a served bot's brain: what env.js `botEnv` is given by the service (shared by the bots of the host), and what the
/// bot keeps across its envs. Where the jobs plug in: a job's unit is one more [`Kind`] run over the same env (worker.js), with
/// `BotEnv::within` / `job_dim` / `policy` set from the job.
#[derive(Clone)]
pub struct WorkCtx {
    pub work: Arc<Mutex<Work>>,
    pub ws: Arc<WorkShared>,
    pub per_bot: PerBot,
    /// the host's RCON (None: no `--rcon`): env.js's `rcon` option
    pub rcon: Option<crate::work::bot::env::Rcon>,
    /// env.js's `moved` option (the service's `_moved`)
    pub moved: Option<crate::work::bot::env::Moved>,
}

impl WorkCtx {
    /// A work env over `io` with the service's current settings, the operator's temporary blocks, the given cancel.
    pub fn env(&self, io: Arc<Io>, rules: Arc<Rules>, cancel: Cancel) -> BotEnv {
        let pack = Pack {
            temp_blocks: read(&self.ws.temp_blocks).clone(),
            reserve: Vec::new(),
        };
        let work = lock(&self.work).clone();
        let mut env = BotEnv::new(io, rules, pack, cancel, work, self.per_bot.clone());
        env.rcon = self.rcon.clone();
        env.moved = self.moved.clone();
        env
    }
}

/// The service's site registry as the work env reads it.
fn op_sites(env: &BotEnv) -> crate::work::sites::Sites {
    match &env.work.ws {
        Some(ws) => {
            let g = read(&ws.sites);
            crate::work::sites::Sites {
                map: g.map.clone(),
                migrated: Vec::new(),
                reach: g.reach,
            }
        }
        None => crate::work::sites::Sites::new(&[]),
    }
}

/// commands.js `_exec` for the operator commands the work env carries out ([`Kind::Op`]).
pub async fn run_op(env: &mut BotEnv, name: &str, args: &Json) -> Json {
    match name {
        // another dimension (the operator's `dim`): the same route as journey, through a tagged gate; never a server move
        "move_to"
            if args.get("dim").str().is_some_and(|d| {
                crate::work::world::dimensions::canon(Some(d)) != Some(env.dimension())
            }) =>
        {
            let a = j::o(vec![
                ("x", args.get("x").clone()),
                ("y", args.get("y").clone()),
                ("z", args.get("z").clone()),
                ("dim", args.get("dim").clone()),
            ]);
            let sites = op_sites(env);
            crate::work::bot::journey::journey(env, &sites, &a).await
        }
        "journey" => {
            let sites = op_sites(env);
            crate::work::bot::journey::journey(env, &sites, args).await
        }
        // commands.js: gather {target, count = 16, radius = 32} with the operator's commands; obtain {item, count} = env.obtain
        "gather" => {
            let target = args.get("target").str().unwrap_or("").to_string();
            let count = args.get("count").int().filter(|v| *v != 0).unwrap_or(16);
            let radius = args.get("radius").int().filter(|v| *v != 0).unwrap_or(32);
            crate::work::jobs::gather::gather(
                env,
                &target,
                count,
                radius,
                crate::work::jobs::gather::Via::Command,
            )
            .await
        }
        // commands.js `_setSpawn`: the bed's line waits up to a quarter of an hour (20 bots at one bed)
        "set_spawn" => match crate::work::bot::bed::check_args(args) {
            Ok(at) => crate::work::bot::bed::set_spawn(env, at, 15.0 * 60000.0).await,
            Err(e) => crate::work::bot::env::res_json(
                false,
                Some("invalid_args"),
                j::o(vec![("why", j::s(&e))]),
            ),
        },
        "obtain" => {
            let item = args.get("item").str().unwrap_or("").to_string();
            let count = args.get("count").int().unwrap_or(1);
            let o = crate::stack::obtain::obtain(env, &item, count, 0).await;
            crate::work::bot::env::out_json(&o)
        }
        "move_to" => {
            // the same dimension: `dim` is dropped (commands.js)
            let plain;
            let args = if args.get("dim").absent() {
                args
            } else {
                plain = j::o(vec![
                    ("x", args.get("x").clone()),
                    ("y", args.get("y").clone()),
                    ("z", args.get("z").clone()),
                ]);
                &plain
            };
            let Some(t) = crate::work::bot::env::cell_of(args) else {
                return crate::work::bot::env::out_json(
                    &env.execute("move_to", args, env.cancel.clone(), None).await,
                );
            };
            let h = env.feet();
            if aipcore::jsmath::hypot2(f64::from(h[0] - t[0]), f64::from(h[2] - t[2])) > TRAVEL_FAR
            {
                let r = env
                    .travel(
                        crate::nav::go::Target::cell(t),
                        crate::nav::go::GoOpts::default(),
                    )
                    .await;
                if r.get("ok").bool() == Some(true) {
                    return j::o(vec![
                        ("ok", j::b(true)),
                        (
                            "detail",
                            j::o(vec![
                                ("how", j::s("legs")),
                                ("legs", r.get("legs").clone()),
                                ("walked", r.get("walked").clone()),
                            ]),
                        ),
                    ]);
                }
                if r.get("detail").get("stage").str() != Some("last step") {
                    return r;
                }
            }
            let r = crate::work::bot::climb::climb_to(env, t).await;
            if r.get("ok").bool() == Some(true) {
                return j::o(vec![
                    ("ok", j::b(true)),
                    (
                        "detail",
                        j::o(vec![
                            ("how", r.get("how").clone()),
                            ("levels", r.get("levels").clone()),
                        ]),
                    ),
                ]);
            }
            r
        }
        "deposit" | "withdraw" => {
            let o = env.exec_o(name, args.clone(), false, None, None).await;
            crate::work::bot::env::out_json(&o)
        }
        "build_bridge" => {
            let h = env.feet();
            let d = match args.get("dir").str() {
                Some("east") => [1, 0],
                Some("west") => [-1, 0],
                Some("south") => [0, 1],
                Some("north") => [0, -1],
                _ => {
                    return crate::work::bot::env::res_json(
                        false,
                        Some("invalid_args"),
                        j::o(vec![("why", j::s("dir: east, west, south or north"))]),
                    )
                }
            };
            let n = args
                .get("length")
                .int()
                .filter(|n| *n != 0)
                .unwrap_or(30)
                .clamp(1, 256) as i32;
            let cells: Vec<Json> = (0..n)
                .map(|i| {
                    j::o(vec![
                        ("x", j::i((h[0] + d[0] * (i + 1)).into())),
                        ("z", j::i((h[2] + d[1] * (i + 1)).into())),
                    ])
                })
                .collect();
            let a = j::o(vec![
                ("y", j::i(h[1].into())),
                ("cells", j::a(cells)),
                ("build", j::b(true)),
            ]);
            crate::work::bot::env::out_json(&env.run_o("bridge", a).await)
        }
        "surface" => {
            env.travel(
                crate::nav::go::Target::surface(),
                crate::nav::go::GoOpts::default(),
            )
            .await
        }
        n if super::operator::OPS.contains(&n) => super::operator::run(env, n, args).await,
        other => crate::work::bot::env::res_json(
            false,
            Some("refused"),
            j::o(vec![(
                "why",
                j::s(&format!("{other} is not a work-env command")),
            )]),
        ),
    }
}

/// travel.js FAR: farther than this the operator's move_to walks in legs (env.travel) before the last step.
pub const TRAVEL_FAR: f64 = 56.0;

/// The operator commands [`run_op`] carries out (the rest of the work layer's commands are not ported yet).
pub const OPS: [&str; 9] = [
    "move_to",
    "deposit",
    "withdraw",
    "build_bridge",
    "surface",
    "journey",
    "gather",
    "obtain",
    "set_spawn",
];

/// What a bot looks like from outside, refreshed every [`SNAP_MS`] by its brain.
#[derive(Clone, Debug, Default)]
pub struct Snap {
    pub online: bool,
    pub alive: bool,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub health: Option<f64>,
    pub food: Option<f64>,
    pub saturation: Option<f64>,
    pub dim: Option<String>,
    pub game_mode: Option<String>,
    pub min_y: Option<i32>,
    pub height: Option<i32>,
    pub age: Option<f64>,
    pub time_of_day: Option<f64>,
    pub quick_bar: Option<u8>,
    /// (slot, name, count, damage, max durability)
    pub items: Vec<(i64, String, i64, i64, Option<u32>)>,
    pub ticks: u64,
    pub deaths: u64,
    /// mineflayer's `bot.spawnPoint` (the spawn_position packet; 0 0 0 before it)
    pub spawn: [i32; 3],
    /// the host's real clock when it was taken
    pub at: f64,
    /// the last reflex (kind, wall ms when it fired) and how many fired (bots.js `rec.reflex`, `rec.reflexes`)
    pub reflex: Option<(String, f64)>,
    pub reflexes: u64,
}

/// Shared by the service and the bot's worker.
pub struct Ctl {
    pub name: String,
    orders: Mutex<Vec<Order>>,
    snap: Mutex<Snap>,
    done: Mutex<Vec<(u64, Outcome)>>,
    /// the brain left the worker (connection closed, removed)
    pub gone: AtomicBool,
    /// the service asks the brain to close the bot
    pub quit: AtomicBool,
    /// the world the bot is in (the shared store), for the service's block reads
    world: Mutex<Option<Arc<World>>>,
    /// notes for the service's log (level, text): the reflexes' (bots.js `_reflexEvent`)
    notes: Mutex<Vec<(&'static str, String)>>,
    /// server moves made (env.js `moved(m)`), for the service's `moved` event
    moves: Mutex<Vec<Json>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ctl {
    pub fn new(name: &str) -> Arc<Ctl> {
        Arc::new(Ctl {
            name: name.to_string(),
            orders: Mutex::new(Vec::new()),
            snap: Mutex::new(Snap::default()),
            done: Mutex::new(Vec::new()),
            gone: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            world: Mutex::new(None),
            notes: Mutex::new(Vec::new()),
            moves: Mutex::new(Vec::new()),
        })
    }
    /// A server move made (env.js `moved(m)`).
    pub fn moved(&self, m: Json) {
        lock(&self.moves).push(m);
    }
    /// Server moves since the last call.
    pub fn take_moves(&self) -> Vec<Json> {
        std::mem::take(&mut *lock(&self.moves))
    }
    /// Notes since the last call.
    pub fn take_notes(&self) -> Vec<(&'static str, String)> {
        std::mem::take(&mut *lock(&self.notes))
    }
    pub fn order(&self, o: Order) {
        lock(&self.orders).push(o);
    }
    pub fn snap(&self) -> Snap {
        lock(&self.snap).clone()
    }
    pub fn world(&self) -> Option<Arc<World>> {
        lock(&self.world).clone()
    }
    /// Finished commands since the last call.
    pub fn take_done(&self) -> Vec<(u64, Outcome)> {
        std::mem::take(&mut *lock(&self.done))
    }
}

/// The router's dependencies on this host (router.js `deps` as env.js builds them).
pub struct HostDeps {
    pub io: Arc<Io>,
    pub rules: Arc<Rules>,
    pub cancel: Cancel,
}

impl Deps for HostDeps {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, atomic: bool) -> Step<'a, Outcome> {
        let (io, rules, cancel) = (self.io.clone(), self.rules.clone(), self.cancel.clone());
        Box::pin(async move {
            skills::execute(
                io,
                rules,
                name,
                &args,
                ExecOpts {
                    atomic,
                    cancel,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    /// env.travel: NAV legs and the movement expert in JS. Until rust/aipbot/src/nav and experts are ported, a target with y is walked
    /// to with the action layer's `move_to` (one plan); one without y cannot be walked to here.
    fn travel<'a>(&'a mut self, to: Travel) -> Step<'a, Outcome> {
        let (io, rules, cancel) = (self.io.clone(), self.rules.clone(), self.cancel.clone());
        Box::pin(async move {
            let Some(y) = to.y.or(to.level) else {
                return Outcome::failed(
                    Reason::Unreachable,
                    j::o(vec![(
                        "why",
                        j::s("travel without y needs NAV (rust/aipbot/src/nav: not ported yet)"),
                    )]),
                );
            };
            let args = j::cell([to.x, y, to.z]);
            skills::execute(
                io,
                rules,
                "move_to",
                &args,
                ExecOpts {
                    cancel,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_set()
    }
}

/// The work layer's facts for the action layer, over the host's registries (bots.js: `__placed`, `__temps`, `__avoidFloor`,
/// library.js `isFixture`).
pub struct HostSite {
    pub ws: Arc<WorkShared>,
    pub placed: Arc<Mutex<HashSet<[i32; 3]>>>,
}

impl Site for HostSite {
    fn fixture(&self, name: &str, c: [i32; 3]) -> bool {
        if lock(&self.placed).contains(&c) {
            return false;
        }
        crate::skills::options::is_box(name)
            || crate::skills::options::is_bed(name)
            || read(&self.ws.sites).at(c[0], c[1], c[2]).is_some()
    }
    fn temp(&self, dim: &str, c: [i32; 3]) -> Option<Temp> {
        read(&self.ws.temps)
            .get(dim, (c[0], c[1], c[2]))
            .map(|r| Temp {
                dim: r.dim.to_string(),
                cell: [r.x, r.y, r.z],
                item: r.item.as_deref().unwrap_or("").to_string(),
                kind: r.kind.to_string(),
                by: r.by.as_deref().unwrap_or("").to_string(),
            })
    }
    fn add_temp(&self, t: Temp) {
        write(&self.ws.temps).add(&AddSpec {
            dim: Some(t.dim),
            x: f64::from(t.cell[0]),
            y: f64::from(t.cell[1]),
            z: f64::from(t.cell[2]),
            item: (!t.item.is_empty()).then_some(t.item),
            kind: (!t.kind.is_empty()).then_some(t.kind),
            by: (!t.by.is_empty()).then_some(t.by),
            job: None,
            at: None,
        });
    }
    fn remove_temp(&self, dim: &str, c: [i32; 3]) {
        write(&self.ws.temps).remove(dim, (c[0], c[1], c[2]));
    }
    fn avoid_floor(&self, me: &str, dim: &str, c: [i32; 3]) -> bool {
        read(&self.ws.temps)
            .get(dim, (c[0], c[1], c[2]))
            .is_some_and(|t| t.by.as_deref().is_some_and(|b| b != me) && clean_near(&t.kind))
    }
}

/// The brain of a served bot.
pub struct SvcBrain {
    pub ctl: Arc<Ctl>,
    pub rules: Arc<Mutex<Arc<Rules>>>,
    /// the work layer (None: the action layer and the plain router only, as before the work port)
    pub work: Option<WorkCtx>,
    task: Option<(u64, Task<Outcome>)>,
    /// the running job task's per-tick hook
    pulse: Option<Pulse>,
    seen_steps: u64,
    last_snap: f64,
    deaths: u64,
    was_alive: bool,
    /// reflex.js `attach`: the watcher (every served bot has one, bots.js)
    reflex: Watcher,
    /// what the fall reflex's block choice reads (the operator's temporary blocks), refreshed every second
    pack: Pack,
    pack_at: f64,
    last_reflex: Option<(String, f64)>,
}

impl SvcBrain {
    pub fn new(ctl: Arc<Ctl>, rules: Arc<Mutex<Arc<Rules>>>) -> SvcBrain {
        SvcBrain {
            ctl,
            rules,
            work: None,
            task: None,
            pulse: None,
            seen_steps: 0,
            last_snap: f64::NEG_INFINITY,
            deaths: 0,
            was_alive: false,
            reflex: Watcher::new(),
            pack: Pack::default(),
            pack_at: f64::NEG_INFINITY,
            last_reflex: None,
        }
    }

    /// The reflex watcher's context for one moment (`Date.now()` = the bot's wall clock), its events after.
    fn reflex_step(&mut self, bot: &mut Bot, at: At, f: impl FnOnce(&mut Watcher, &mut Cx<'_>)) {
        if at.wall - self.pack_at >= 1000.0 {
            self.pack_at = at.wall;
            if let Some(w) = &self.work {
                self.pack.temp_blocks = read(&w.ws.temp_blocks).clone();
            }
        }
        let rules = lock(&self.rules).clone();
        let mut events = Vec::new();
        {
            let mut cx = Cx {
                bot,
                rules: &rules,
                pack: &self.pack,
                now: at.wall.floor(),
                events: &mut events,
                view: None,
            };
            let fired = self.reflex.fired;
            f(&mut self.reflex, &mut cx);
            // `bot.__lastReflex` (env.js `resumable` asks again after a reflex's cancel)
            if self.reflex.fired > fired {
                if let Some(w) = &self.work {
                    *lock(&w.per_bot.last_reflex) = at.wall;
                }
            }
        }
        for (name, d) in events {
            self.reflex_event(&name, &d, at.wall);
        }
    }

    /// bots.js `_reflexEvent(rec, name, d)`: the service's notes and the bot's view.
    fn reflex_event(&mut self, name: &str, d: &Json, now: f64) {
        let me = &self.ctl.name;
        let note = match name {
            "reflex" => {
                let kind = d.get("kind").str().unwrap_or("");
                self.last_reflex = Some((kind.to_string(), now));
                let drop = d
                    .get("drop")
                    .int()
                    .filter(|v| *v != 0)
                    .map_or(String::new(), |v| format!(" ({v} blocks of air below)"));
                let bucket = if kind == "fall" {
                    if d.get("bucket").bool() == Some(true) {
                        ", water bucket"
                    } else {
                        ", no bucket"
                    }
                } else {
                    ""
                };
                let at = if d.has("at") {
                    let a: Vec<String> =
                        d.get("at").items().iter().map(|v| v.to_string()).collect();
                    let dug = if d.has("dug") && !d.get("dug").is_null() {
                        let c: Vec<String> =
                            d.get("dug").items().iter().map(|v| v.to_string()).collect();
                        format!(" (last dug {})", c.join(","))
                    } else {
                        String::new()
                    };
                    let gone = if d.get("gone").items().is_empty() {
                        String::new()
                    } else {
                        format!(
                            " gone {}",
                            d.get("gone")
                                .to_string()
                                .chars()
                                .take(400)
                                .collect::<String>()
                        )
                    };
                    format!(" at {} by null last null{dug}{gone}", a.join(" "))
                } else {
                    String::new()
                };
                if crate::nav::shelter::night_trace() {
                    let b = bot_state_line(d);
                    eprintln!("[night] {me} reflex {kind}{b}");
                }
                ("warn", format!("{me}: reflex {kind}{drop}{bucket}{at}"))
            }
            "reflex_end" => (
                "info",
                format!(
                    "{me}: reflex {} over{}; the work goes on",
                    d.get("name").str().unwrap_or(""),
                    if d.get("error").bool() == Some(true) {
                        " (failed)"
                    } else {
                        ""
                    }
                ),
            ),
            _ => return,
        };
        lock(&self.ctl.notes).push(note);
    }

    /// The brain with the work layer (scripts, the operator's work commands, the router over the work env).
    pub fn with_work(mut self, w: WorkCtx) -> SvcBrain {
        self.work = Some(w);
        self
    }

    fn start(&mut self, bot: &mut Bot, o: Order) {
        if let Some((id, _)) = self.task.take() {
            // the service refuses a second command while one runs; an order that comes anyway ends the old one as JS's `stop` would
            lock(&self.ctl.done).push((
                id,
                Outcome::failed(Reason::Cancelled, j::o(vec![("why", j::s("replaced"))])),
            ));
        }
        let rules = lock(&self.rules).clone();
        let wk = self.work.clone();
        self.pulse = match &o.kind {
            Kind::Job(r) => r.pulse.clone(),
            _ => None,
        };
        let task = if let Kind::Job(r) = &o.kind {
            let (make, cancel) = (r.make.clone(), o.cancel.clone());
            Task::new(bot, move |io| make(io, rules, cancel))
        } else if let (Some(w), true) = (wk.clone(), o.kind != Kind::Instr || o.routed) {
            let (name, args, cancel, kind) = (o.name, o.args, o.cancel, o.kind);
            Task::new(bot, move |io| {
                Box::pin(async move {
                    let mut env = w.env(io, rules, cancel);
                    match kind {
                        Kind::Instr => env.command(&name, args).await,
                        // (started above, never here)
                        Kind::Job(_) => Outcome::failed(Reason::Internal, j::o(vec![])),
                        Kind::Op => {
                            crate::work::bot::env::outcome_of(&run_op(&mut env, &name, &args).await)
                        }
                        Kind::Script {
                            script,
                            policy,
                            sites,
                        } => {
                            env.sites = match sites {
                                Some(s) => crate::work::bot::l4_work::sites_of(&s),
                                None => Some(crate::work::sites::Sites {
                                    map: read(&w.ws.sites).map.clone(),
                                    migrated: Vec::new(),
                                    reach: read(&w.ws.sites).reach,
                                }),
                            };
                            env.policy = policy.as_ref().map(crate::work::bot::upkeep::policy_of);
                            match crate::work::bot::script::validate(&script) {
                                Ok(sc) => {
                                    let out =
                                        crate::work::bot::script::run_script(&sc, &mut env, None)
                                            .await;
                                    Outcome {
                                        ok: out.ok,
                                        reason: None,
                                        detail: out.to_json(),
                                        ticks: 0,
                                        ms: 0.0,
                                        phases: Vec::new(),
                                        trace: Vec::new(),
                                    }
                                }
                                Err(e) => Outcome::failed(
                                    Reason::InvalidArgs,
                                    j::o(vec![("why", j::s(&e))]),
                                ),
                            }
                        }
                    }
                })
            })
        } else if o.routed {
            let (name, args, cancel) = (o.name, o.args, o.cancel);
            Task::new(bot, move |io| {
                Box::pin(async move {
                    let mut d = HostDeps { io, rules, cancel };
                    router::run(&mut d, &name, &args).await
                })
            })
        } else {
            skills::start(
                bot,
                rules,
                &o.name,
                &o.args,
                ExecOpts {
                    cancel: o.cancel,
                    ..ExecOpts::default()
                },
            )
        };
        // the JS's sliced searches: one slice per pass, each on the world as it is then (the packets of the pass in between)
        task.io().set_slices(crate::skills::exec::Slices::Live);
        self.task = Some((o.id, task));
    }

    fn finish_if_done(&mut self) {
        if let Some((id, t)) = self.task.as_mut() {
            if let Some(o) = t.take() {
                lock(&self.ctl.done).push((*id, o));
                self.task = None;
                self.pulse = None;
            }
        }
    }

    fn snapshot(&mut self, bot: &Bot, at: At) {
        if at.real - self.last_snap < SNAP_MS {
            return;
        }
        self.last_snap = at.real;
        let st = &bot.session.state;
        let e = &bot.act.body.entity;
        let alive = bot.alive();
        if self.was_alive && !alive {
            self.deaths += 1;
        }
        self.was_alive = alive;
        let items = bot
            .inv
            .inventory
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.as_ref().map(|it| {
                    let max = bot
                        .kit
                        .reg
                        .item_by_name(&it.name)
                        .and_then(|d| d.max_durability);
                    (
                        i as i64,
                        it.name.to_string(),
                        i64::from(it.count),
                        crate::skills::options::damage_of(it),
                        max,
                    )
                })
            })
            .collect();
        let s = Snap {
            online: bot.act.body.uses_physics() && !bot.is_closed(),
            alive,
            pos: e.pos,
            vel: e.vel,
            yaw: e.yaw,
            pitch: e.pitch,
            on_ground: e.on_ground,
            health: st.health.map(f64::from),
            food: st.food.map(f64::from),
            saturation: st.food_saturation.map(f64::from),
            dim: st.game.dimension.clone(),
            game_mode: st.game.game_mode.clone(),
            min_y: st.game.min_y,
            height: st.game.height,
            age: st.time.map(|t| t.big_age as f64),
            time_of_day: st.time.map(|t| t.time_of_day()),
            quick_bar: bot.inv.quick_bar,
            items,
            ticks: bot.stats.stepped,
            deaths: self.deaths,
            spawn: st.spawn_point,
            at: at.real,
            reflex: self.last_reflex.clone(),
            reflexes: self.reflex.fired,
        };
        *lock(&self.ctl.snap) = s;
        let w = bot.session.world().cloned();
        let mut cur = lock(&self.ctl.world);
        if cur.as_ref().map(Arc::as_ptr) != w.as_ref().map(Arc::as_ptr) {
            *cur = w;
        }
    }

    /// The bot leaves the worker: a running command ends `disconnected` (runner.js: the 'end' event).
    fn leave(&mut self) {
        self.pulse = None;
        if let Some((id, _)) = self.task.take() {
            lock(&self.ctl.done).push((id, Outcome::failed(Reason::Disconnected, j::o(vec![]))));
        }
        let mut s = lock(&self.ctl.snap);
        s.online = false;
        drop(s);
        self.ctl.gone.store(true, Ordering::SeqCst);
    }
}

impl Brain for SvcBrain {
    fn tick(&mut self, bot: &mut Bot, at: At, _ticked: bool) -> bool {
        if self.ctl.quit.load(Ordering::SeqCst) || bot.is_closed() {
            self.leave();
            return true;
        }
        // mineflayer's physicsTick: the step ran the physics (the action layer's clock)
        if bot.stats.stepped > self.seen_steps {
            self.seen_steps = bot.stats.stepped;
            // the reflex watcher is the first listener (bots.js attaches it when the bot is added; the runner's wait comes later)
            self.reflex.enabled = self
                .work
                .as_ref()
                .is_none_or(|w| lock(&w.work).settings.reflex);
            self.reflex_step(bot, at, |w, cx| {
                w.health(cx.bot, cx.now);
                w.tick(cx);
            });
            // guard.js's health listener (a worker env's guard reads it)
            if let Some(w) = &self.work {
                let hp = bot.session.state.health.map(f64::from);
                let mut h = lock(&w.per_bot.hurt);
                if let (Some(last), Some(cur)) = (h.0, hp) {
                    if cur < last {
                        h.1 = at.wall.floor();
                    }
                }
                h.0 = hp;
            }
            if let (Some(p), true) = (&self.pulse, self.task.is_some()) {
                let rules = lock(&self.rules).clone();
                p(bot, &rules, at.wall);
            }
            if let Some((_, t)) = self.task.as_mut() {
                t.physics_tick(bot);
            }
        }
        false
    }

    fn after(&mut self, bot: &mut Bot, at: At, _ticked: bool) {
        // the reflex's microtasks were queued before the command's continuation; its timers and its dig as they came due
        if self.reflex.active() {
            self.reflex_step(bot, at, |w, cx| w.after(cx));
        }
        let orders = std::mem::take(&mut *lock(&self.ctl.orders));
        for o in orders {
            self.start(bot, o);
        }
        // the JS resumes a command after the tick's position update and after each batch of packets: one resume per pass, with the
        // event-loop turns it asks for
        if let Some((_, t)) = self.task.as_mut() {
            t.run_turns(bot, 64);
        }
        self.finish_if_done();
        self.snapshot(bot, at);
    }
}

/// The mirror's form of a snapshot (docs/proposed/bot-rust/service.md section 5: what remote.js's bot object reads).
pub fn snap_json(name: &str, state: &str, s: &Snap) -> Json {
    let n = |v: Option<f64>| v.map_or(Json::Null, j::n);
    let p3 = |p: [f64; 3]| j::a(vec![j::n(p[0]), j::n(p[1]), j::n(p[2])]);
    j::o(vec![
        ("name", j::s(name)),
        ("state", j::s(state)),
        ("alive", j::b(s.alive)),
        ("pos", p3(s.pos)),
        ("vel", p3(s.vel)),
        ("yaw", j::n(s.yaw)),
        ("pitch", j::n(s.pitch)),
        ("onGround", j::b(s.on_ground)),
        ("health", n(s.health)),
        ("food", n(s.food)),
        ("foodSaturation", n(s.saturation)),
        ("dim", s.dim.as_deref().map_or(Json::Null, j::s)),
        ("dimension", j::s(&dim_of(s.dim.as_deref()))),
        ("gameMode", s.game_mode.as_deref().map_or(Json::Null, j::s)),
        ("minY", s.min_y.map_or(Json::Null, |v| j::i(v.into()))),
        ("height", s.height.map_or(Json::Null, |v| j::i(v.into()))),
        ("age", n(s.age)),
        ("timeOfDay", n(s.time_of_day)),
        (
            "quickBar",
            s.quick_bar.map_or(Json::Null, |v| j::i(v.into())),
        ),
        (
            "items",
            j::a(
                s.items
                    .iter()
                    .map(|(slot, name, count, dmg, max)| {
                        j::a(vec![
                            j::i(*slot),
                            j::s(name),
                            j::i(*count),
                            j::i(*dmg),
                            max.map_or(Json::Null, |m| j::i(m.into())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("ticks", j::i(s.ticks as i64)),
        ("spawnPoint", j::arr3(s.spawn)),
        ("deaths", j::i(s.deaths as i64)),
    ])
}

/// NIGHT_TRACE (unit b2night): the reflex event's mob and distance, for the trace line.
fn bot_state_line(d: &Json) -> String {
    match (d.get("mob").str(), d.get("dist").num()) {
        (Some(m), Some(x)) => format!(" {m} at {x}"),
        (Some(m), None) => format!(" {m}"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mirror_carries_the_spawn_point() {
        let s = Snap {
            spawn: [12, 70, -4],
            ..Snap::default()
        };
        let v = snap_json("Tag1", "online", &s);
        assert_eq!(v.get("spawnPoint").to_string(), "[12,70,-4]");
    }
}
