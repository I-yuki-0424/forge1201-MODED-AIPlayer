//! src/work/bot/env.js `botEnv(bot, opts)`: the environment of one bot for the work layer (scripts, the upkeep, the operator's work
//! commands, later the worker loop and the jobs). Every closure of the JS env object is a method here; the JS module state it reads
//! (`bot.__temps`, `bot.__stations`, the service's lines and misses) is explicit: [`Work`] (per service, shared by the bots of a host) and
//! [`PerBot`] (kept across the envs of one bot).
//!
//! One env implements every seam the ported layers call through: `nav::env::Env` (the walker), `stack::router::Deps` (the router),
//! `reach::ReachEnv` (approach), `script::ScriptEnv` (scripts) and the upkeep (`upkeep::maintain` takes the env itself).
//!
//! What is not ported (each answers as the JS env without that part answers): the legacy navigator chain (voidnav, the learned walk,
//! the chunk router, legs: `navigator = legacy`), the experts' runner (`useExpert`: the walker is the expert with NAV on, as in JS), the
//! guard (defence, guard.js) and the drowning check (a worker's `unitCancel`), `gather` / `obtain` (jobs/gather.js, stack/obtain.js),
//! `leavePit` (exit.js), the server moves (`lift`, `rejoin`, `goBack`, `back`, `discard`): the host has no RCON (BOT-RUST-v1 section 8),
//! so they answer as JS does without RCON. Plug points for the jobs: [`BotEnv::within`], [`BotEnv::job_dim`], [`BotEnv::policy`],
//! [`BotEnv::box_`], [`BotEnv::rcon`] (a server move hook), [`Work::worker`].

use super::escape;
use super::janitor::{self, Inv, Policy};
use super::moves::{run_move, MoveOpts};
use super::queue::{Gates, Ticket, Turn};
use super::reach::ReachEnv;
use super::script::{Res, ScriptEnv};
use super::Pack;
use crate::act::Key;
use crate::nav::env::{Env, ExecO, Spot, Step, TempList, TempRec};
use crate::nav::go::{go, GoOpts, Target};
use crate::proto::json::Json;
use crate::skills::exec::{Io, NextTick};
use crate::skills::motion::feet_cell;
use crate::skills::options::MineBox;
use crate::skills::runner::{j, Cancel, Outcome, Reason};
use crate::skills::world::{Wv, K};
use crate::skills::{ExecOpts, Rules};
use crate::stack::router::{self, Deps, Travel, ROUTED};
use crate::work::shared::{read, write, WorkShared};
use crate::work::sites::{From, Site, Sites};
use crate::work::temps::AddSpec;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

/// The service's settings an env reads (index.js: `experts`, `navigator`, `stackJobs`, `teleport`).
#[derive(Clone, Debug)]
pub struct Settings {
    pub experts: bool,
    /// `navigator !== 'legacy'` (NAV, the default)
    pub nav: bool,
    pub stack_jobs: bool,
    pub teleport: String,
    /// the setting `reflex` (the reflex watcher on)
    pub reflex: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            experts: true,
            nav: true,
            stack_jobs: true,
            teleport: "off".into(),
            reflex: true,
        }
    }
}

/// script.js `Misses`: containers found without an item, for every bot, forgotten after `ttl_ms`.
pub struct Misses {
    pub ttl_ms: f64,
    m: Mutex<Vec<(String, f64)>>,
}

impl Misses {
    pub fn new(ttl_ms: f64) -> Arc<Misses> {
        Arc::new(Misses {
            ttl_ms,
            m: Mutex::new(Vec::new()),
        })
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(String, f64)>> {
        self.m.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn has(&self, k: &str, now: f64) -> bool {
        let mut m = self.lock();
        let Some(i) = m.iter().position(|e| e.0 == k) else {
            return false;
        };
        if now - m[i].1 > self.ttl_ms {
            m.remove(i);
            return false;
        }
        true
    }
    pub fn add(&self, k: &str, now: f64) {
        let mut m = self.lock();
        match m.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = now,
            None => m.push((k.to_string(), now)),
        }
        if m.len() > 500 {
            let ttl = self.ttl_ms;
            m.retain(|e| now - e.1 <= ttl);
        }
    }
    pub fn size(&self) -> usize {
        self.lock().len()
    }
}

/// Where the other bots stand (`others()`: every online bot but `me`).
pub type OthersFn = Arc<dyn Fn(&str) -> Vec<Spot> + Send + Sync>;

/// What an env shares with the other bots of its service (the JS service's members botEnv is given).
#[derive(Clone, Default)]
pub struct Work {
    pub ws: Option<Arc<WorkShared>>,
    pub gates: Option<Arc<Gates>>,
    pub stock_miss: Option<Arc<Misses>>,
    pub others: Option<OthersFn>,
    pub settings: Settings,
    /// `worker: true` (a bot working a job: the guard and the drowning check stop a unit; not ported yet)
    pub worker: bool,
}

/// The crafting table / furnace a bot placed and has not taken back (kind, cell).
pub type Stations = Vec<(String, [i32; 3])>;

/// A server move (RCON): the command -> where its reply comes (host::service::rcon_link: one thread owns the connection).
pub type Rcon =
    Arc<dyn Fn(&str) -> std::sync::mpsc::Receiver<Result<String, String>> + Send + Sync>;
/// The service's `moved(m)` (index.js `_moved`: a server move reported).
pub type Moved = Arc<dyn Fn(Json) + Send + Sync>;

/// What a bot keeps across its envs (`bot.__stations`).
#[derive(Clone, Default)]
pub struct PerBot {
    pub stations: Arc<Mutex<Stations>>,
    /// gather.js `bot.__deadOre`: cells a pick failed on (cell -> when), skipped for ten minutes
    pub dead_ore: Arc<Mutex<HashMap<[i32; 3], f64>>>,
    /// `bot.__lastReflex`: when the reflex watcher last fired (the host's brain sets it)
    pub last_reflex: Arc<Mutex<f64>>,
    /// the health readings guard.js's listener sees: (the last health, when it last dropped); the host's brain sets them every tick
    pub hurt: Arc<Mutex<(Option<f64>, f64)>>,
}

/// How the env's children run: live, the action layer and the moves as they are; the L4 replay gives them the recorded bodies and
/// cancels and applies the walks as recorded (work::bot::l4).
pub trait Feed: Send + Sync {
    /// (body, cancel_at) of an action-layer command the env starts
    fn exec(&mut self, _name: &str, _args: &Json) -> (Option<i64>, Option<u64>) {
        (None, None)
    }
    /// (body, cancel_at) of a work move
    fn run(&mut self, _name: &str, _args: &Json) -> (Option<i64>, Option<u64>) {
        (None, None)
    }
    /// A walk (`env.travel`): Some(its result) when the feed has it (a replay), None: the walker runs
    fn walk(
        &mut self,
        _io: &Arc<Io>,
        _t: &Target,
        _o: &GoOpts,
    ) -> Option<Pin<Box<dyn Future<Output = Json> + Send>>> {
        None
    }
}

/// The live feed.
pub struct Live;
impl Feed for Live {}

/// The registry of temporary blocks as the walkers read it (temps.js over the service's shared registry).
pub struct WsTemps(pub Arc<WorkShared>);

impl TempList for WsTemps {
    fn list(&self) -> Vec<TempRec> {
        read(&self.0.temps)
            .list(|_| true)
            .into_iter()
            .map(rec_of)
            .collect()
    }
    fn size(&self) -> usize {
        read(&self.0.temps).size()
    }
    fn get(&self, dim: &str, c: [i32; 3]) -> Option<TempRec> {
        read(&self.0.temps).get(dim, (c[0], c[1], c[2])).map(rec_of)
    }
    fn add(&self, dim: &str, c: [i32; 3], item: Option<&str>, kind: &str, by: &str) {
        write(&self.0.temps).add(&AddSpec {
            dim: Some(dim.to_string()),
            x: f64::from(c[0]),
            y: f64::from(c[1]),
            z: f64::from(c[2]),
            item: item.map(str::to_string),
            kind: Some(kind.to_string()),
            by: Some(by.to_string()),
            job: None,
            at: None,
        });
    }
    fn remove(&self, dim: &str, c: [i32; 3]) {
        write(&self.0.temps).remove(dim, (c[0], c[1], c[2]));
    }
}

fn rec_of(r: &crate::work::temps::Rec) -> TempRec {
    TempRec {
        dim: r.dim.to_string(),
        cell: [r.x, r.y, r.z],
        item: r.item.as_deref().map(str::to_string),
        kind: r.kind.to_string(),
        by: r.by.as_deref().map(str::to_string),
        at: r.at,
    }
}

/// env.js CHEST_OPS / CHEST_MOVES: what goes through the line at a container.
const CHEST_OPS: [&str; 2] = ["deposit", "withdraw"];
const CHEST_MOVES: [&str; 5] = [
    "take_usable",
    "stash_worn",
    "deposit_many",
    "take_many",
    "take_shulker",
];
/// env.js SENT_AWAY: a bot that failed at a container this way is sent a few blocks off
const SENT_AWAY: [&str; 5] = [
    "timeout",
    "stuck",
    "unreachable",
    "not_confirmed",
    "not_visible",
];
/// env.js BACK_TICKS: a walk back that has not arrived in 15 s is not going to
pub const BACK_TICKS: u64 = 300;

/// The upkeep's per-env memory (janitor.js hangs it on the env: `depositBackoff`, `fullBoxes`, `badBoxes`, `left`).
#[derive(Clone, Debug, Default)]
pub struct UpkeepState {
    pub deposit_backoff: f64,
    pub full_boxes: Vec<(String, f64)>,
    pub bad_boxes: Vec<String>,
    pub left: Vec<Json>,
}

/// `{ok, reason, detail}` of an env call (JS objects: reasons outside the action layer's closed list, such as `refused`, stay text).
pub fn res_json(ok: bool, reason: Option<&str>, detail: Json) -> Json {
    let mut v = vec![("ok", j::b(ok))];
    if let Some(r) = reason {
        v.push(("reason", j::s(r)));
    }
    if !detail.absent() {
        v.push(("detail", detail));
    }
    j::o(v)
}

/// An action-layer result as the JS object (`reason: null` when ok).
pub fn out_json(o: &Outcome) -> Json {
    o.to_json()
}

/// A walker's or the env's JS result as an action-layer [`Outcome`] (the router reads ok, reason, detail): a reason outside the closed
/// list (refused) becomes `unreachable` for the router's decisions, its text kept in the detail.
pub fn outcome_of(r: &Json) -> Outcome {
    let ok = r.get("ok").bool() == Some(true);
    let text = r.get("reason").str();
    let reason = if ok {
        None
    } else {
        Some(text.and_then(Reason::parse).unwrap_or(Reason::Unreachable))
    };
    let mut detail = r.get("detail").clone();
    if detail.absent() {
        detail = j::o(vec![]);
    }
    if let (Some(t), false) = (text, ok) {
        if Reason::parse(t).is_none() {
            detail = j::merge(detail, j::o(vec![("reason", j::s(t))]));
        }
    }
    Outcome {
        ok,
        reason,
        detail,
        ticks: r.get("ticks").num().unwrap_or(0.0) as u64,
        ms: 0.0,
        phases: Vec::new(),
        trace: Vec::new(),
    }
}

/// A command run under a cancel that is also set when the caller's cancel is, or the ticket's turn ran out (`{get cancelled() {return
/// base.cancelled || t.evicted}}`): checked at every resume, the line's timers applied first.
struct Linked<'a, T> {
    fut: Step<'a, T>,
    base: Cancel,
    ticket: Option<Ticket>,
    c: Cancel,
    gates: Option<Arc<Gates>>,
    io: Arc<Io>,
}

impl<T> Future for Linked<'_, T> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        if let Some(g) = &self.gates {
            let now = self.io.bot().act.at.wall;
            g.expire(now);
        }
        if self.base.is_set() || self.ticket.as_ref().is_some_and(Ticket::evicted) {
            self.c.cancel();
        }
        self.fut.as_mut().poll(cx)
    }
}

/// What a queued call runs.
enum Job {
    Exec(String, Json, Option<u64>),
    Move(String, Json),
}

/// env.js `botEnv`'s object (module doc).
pub struct BotEnv {
    pub io: Arc<Io>,
    pub rules: Arc<Rules>,
    pub pack: Pack,
    /// the caller's cancel (the operator's)
    pub cancel: Cancel,
    /// `unitCancel`: the caller's cancel, the job's wrap-up, the guard, drowning; here the caller's (the guard is not ported)
    pub unit: Cancel,
    pub work: Work,
    pub per_bot: PerBot,
    pub feed: Box<dyn Feed>,
    pub me: String,
    /// `good`: where the bot last finished a unit
    pub good: Option<[i32; 3]>,
    escapes: escape::History,
    held: HashMap<String, (Ticket, f64)>,
    visits: HashMap<String, Ticket>,
    /// a script's `env.policy` (the upkeep's), `env.sites`, `env.box`
    pub policy: Option<Policy>,
    pub sites: Option<Sites>,
    pub box_: Option<MineBox>,
    /// `env.within`: the pit job's box for pillar / harvest (set by the service)
    pub within: Option<Json>,
    /// `env.jobDim`
    pub job_dim: Option<String>,
    pub last_nav: Option<Json>,
    pub upkeep: UpkeepState,
    /// a server move (RCON `tp` and friends): the host's RCON link when it has one (BOT-RUST-v1 section 8)
    pub rcon: Option<Rcon>,
    /// `moved(m)`: a server move reported to the service
    pub moved: Option<Moved>,
    /// guard.js `attach` (a worker's env: `guard: true`); hurts before `guard_since` are not counted
    pub guard: Option<super::guard::Guard>,
    pub guard_since: f64,
    /// worker.js `act(name)`: what the bot is doing right now (the page's and the health row's name)
    pub act: Option<String>,
    /// `bot.__keep`: the cells of the structure the bot builds (a walk never digs them, a temporary block never goes there); None: no rule
    pub keep: Option<Keep>,
    /// the `keep` a walk with `digStructure` put aside (go.js restores it when the walk ends)
    keep_aside: Option<Option<Keep>>,
    /// `bot.__noCollect`: the drops of its temporary blocks are left where they fall (a builder)
    pub no_collect: bool,
    rnd: u64,
}

/// `bot.__keep(x, y, z)`: a cell of the structure being built.
pub type Keep = Arc<dyn Fn([i32; 3]) -> bool + Send + Sync>;

impl BotEnv {
    pub fn new(
        io: Arc<Io>,
        rules: Arc<Rules>,
        pack: Pack,
        cancel: Cancel,
        work: Work,
        per_bot: PerBot,
    ) -> BotEnv {
        let me = io.bot().session.state.username.clone();
        let seed = io.bot().act.at.wall.to_bits() ^ 0x9e37_79b9_7f4a_7c15;
        BotEnv {
            io,
            rules,
            pack,
            unit: cancel.clone(),
            cancel,
            work,
            per_bot,
            feed: Box::new(Live),
            me,
            good: None,
            escapes: escape::History::default(),
            held: HashMap::new(),
            visits: HashMap::new(),
            policy: None,
            sites: None,
            box_: None,
            within: None,
            job_dim: None,
            last_nav: None,
            upkeep: UpkeepState::default(),
            rcon: None,
            moved: None,
            guard: None,
            guard_since: f64::INFINITY,
            act: None,
            keep: None,
            keep_aside: None,
            no_collect: false,
            rnd: seed | 1,
        }
    }

    /// `Math.random()` (the JS randomness: excepted from parity)
    pub fn random(&mut self) -> f64 {
        let mut x = self.rnd;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rnd = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    /// `Date.now()`: the bot's wall clock (game-paced in the simulator)
    #[allow(clippy::misnamed_getters)]
    pub fn now(&self) -> f64 {
        self.io.bot().act.at.wall
    }

    /// `feet()`
    pub fn feet(&self) -> [i32; 3] {
        feet_cell(self.io.bot().act.body.entity.pos)
    }

    /// A world read (`w.kindAt`) over the bot's view.
    pub fn kind(&self, c: [i32; 3]) -> K {
        let b = self.io.bot();
        let k = Wv::of(&b, &self.rules).kind_at(c[0], c[1], c[2]);
        k
    }
    pub fn name(&self, c: [i32; 3]) -> Option<String> {
        let b = self.io.bot();
        let n = Wv::of(&b, &self.rules)
            .name_at(c[0], c[1], c[2])
            .map(str::to_string);
        n
    }

    /// `have(item)`
    pub fn have_n(&self, item: &str) -> f64 {
        let b = self.io.bot();
        b.inv
            .inventory
            .items()
            .iter()
            .filter(|(_, i)| &*i.name == item)
            .map(|(_, i)| f64::from(i.count))
            .sum()
    }

    /// `env.dimension()`
    pub fn dimension(&self) -> String {
        let d = self.io.bot().session.state.game.dimension.clone();
        let d = d.unwrap_or_else(|| "overworld".into());
        crate::work::world::dimensions::canon(Some(&d)).unwrap_or(d)
    }

    /// env.js `inWater()`: the body in water, or water (or another liquid) in the feet or head cell (water.js `inWater`).
    pub fn in_water(&self) -> bool {
        if self.io.bot().act.body.entity.in_water {
            return true;
        }
        let f = feet_cell(self.io.bot().act.body.entity.pos);
        let wet = |c: [i32; 3]| matches!(self.kind(c), K::Water | K::Liquid);
        wet(f) || wet([f[0], f[1] + 1, f[2]])
    }

    /// `env.wrongDim()`
    pub fn wrong_dimension(&self) -> bool {
        let has = self.io.bot().session.state.game.dimension.is_some();
        self.job_dim
            .as_ref()
            .is_some_and(|jd| has && self.dimension() != *jd)
    }

    /// `env.profile()` (world/dimensions.js)
    pub fn profile(&self) -> Option<crate::work::world::dimensions::Profile> {
        let (min_y, height) = {
            let b = self.io.bot();
            (b.session.state.game.min_y, b.session.state.game.height)
        };
        let learned = match (min_y, height) {
            (Some(m), Some(h)) => Some(crate::work::world::dimensions::Learned {
                min_y: f64::from(m),
                height: f64::from(h),
            }),
            _ => None,
        };
        crate::work::world::dimensions::profile(&self.dimension(), learned).ok()
    }

    /// `others()`
    pub fn others(&self) -> Vec<Spot> {
        self.work
            .others
            .as_ref()
            .map_or_else(Vec::new, |f| f(&self.me))
    }

    /// `env.rememberGood()`
    pub fn remember_good(&mut self) {
        self.good = Some(self.feet());
        self.escapes.clear();
    }

    async fn next_tick(&self) {
        let after = self.io.sig().ticks;
        NextTick {
            io: self.io.clone(),
            after,
        }
        .await;
    }

    /// `await sleep(ms)` on the bot's wall clock
    pub async fn sleep_ms(&self, ms: f64) {
        crate::nav::env::sleep_wall(self.io.clone(), ms).await;
    }

    async fn hold(&mut self, k: Key, ms: f64) {
        self.io.bot().set_control(k, true);
        self.sleep_ms(ms).await;
        self.io.bot().set_control(k, false);
    }

    // ---- the action layer ------------------------------------------------------------------------------------------------------------

    /// `execute(bot, name, args, {cancel, maxTicks})` with the feed's body.
    pub async fn execute(
        &mut self,
        name: &str,
        args: &Json,
        cancel: Cancel,
        max_ticks: Option<u64>,
    ) -> Outcome {
        if crate::bot::fall_trace() {
            eprintln!(
                "[fall-trace] {} exec {name} {} at {:?} act {:?}",
                self.me,
                args.to_string().chars().take(160).collect::<String>(),
                self.feet(),
                self.act
            );
        }
        let (body, cancel_at) = self.feed.exec(name, args);
        crate::skills::execute(
            self.io.clone(),
            self.rules.clone(),
            name,
            args,
            ExecOpts {
                max_ticks,
                cancel,
                body: body.unwrap_or(crate::skills::SKILL_BODY),
                cancel_at,
                ..ExecOpts::default()
            },
        )
        .await
    }

    /// `env.exec(name, args, o)`: through the router (setting stackJobs) unless raw; a container verb through the line; else the instruction.
    pub fn exec_o<'a>(
        &'a mut self,
        name: &'a str,
        args: Json,
        raw: bool,
        max_ticks: Option<u64>,
        cancel: Option<Cancel>,
    ) -> Step<'a, Outcome> {
        Box::pin(async move {
            if !raw && self.work.settings.stack_jobs && ROUTED.contains(&name) {
                return self.command(name, args).await;
            }
            if CHEST_OPS.contains(&name) {
                let base = self.unit.clone();
                return self
                    .queued(
                        cell_of(&args),
                        base,
                        Job::Exec(name.to_string(), args, None),
                    )
                    .await;
            }
            let c = cancel.unwrap_or_else(|| self.unit.clone());
            self.execute(name, &args, c, max_ticks).await
        })
    }

    /// `env.execFree(name, args)`: the operator's cancel only.
    pub fn exec_free<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Outcome> {
        Box::pin(async move {
            if CHEST_OPS.contains(&name) {
                let base = self.cancel.clone();
                return self
                    .queued(
                        cell_of(&args),
                        base,
                        Job::Exec(name.to_string(), args, None),
                    )
                    .await;
            }
            let c = self.cancel.clone();
            self.execute(name, &args, c, None).await
        })
    }

    /// `env.run(name, args)`: a work move (container moves through the line; pillar and harvest get the pit's box).
    pub fn run_o<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Outcome> {
        Box::pin(async move {
            if CHEST_MOVES.contains(&name) {
                let base = self.cancel.clone();
                return self
                    .queued(cell_of(&args), base, Job::Move(name.to_string(), args))
                    .await;
            }
            let mut a = args;
            if (name == "pillar" || name == "harvest") && a.get("within").absent() {
                if let Some(w) = &self.within {
                    a = j::merge(a, j::o(vec![("within", w.clone())]));
                }
            }
            let c = self.cancel.clone();
            self.move_with(name, &a, c).await
        })
    }

    async fn move_with(&mut self, name: &str, a: &Json, cancel: Cancel) -> Outcome {
        if crate::bot::fall_trace() {
            eprintln!(
                "[fall-trace] {} move {name} {} at {:?} act {:?}",
                self.me,
                a.to_string().chars().take(160).collect::<String>(),
                self.feet(),
                self.act
            );
        }
        let (body, cancel_at) = self.feed.run(name, a);
        run_move(
            self.io.clone(),
            self.rules.clone(),
            &self.pack,
            name,
            a,
            MoveOpts {
                cancel,
                max_ticks: None,
                body,
                cancel_at,
            },
        )
        .await
    }

    async fn run_job(&mut self, job: &Job, c: Cancel) -> Outcome {
        match job {
            Job::Exec(n, a, mt) => self.execute(n, a, c, *mt).await,
            Job::Move(n, a) => self.move_with(n, a, c).await,
        }
    }

    /// A job under a linked cancel (caller's or the ticket's).
    async fn linked(&mut self, job: &Job, base: Cancel, ticket: Option<Ticket>) -> Outcome {
        let c = Cancel::default();
        if base.is_set() {
            c.cancel();
        }
        let (gates, io) = (self.work.gates.clone(), self.io.clone());
        let c2 = c.clone();
        let fut: Step<'_, Outcome> = Box::pin(self.run_job(job, c2));
        Linked {
            fut,
            base,
            ticket,
            c,
            gates,
            io,
        }
        .await
    }

    fn box_key(c: [i32; 3]) -> String {
        format!("box:{},{},{}", c[0], c[1], c[2])
    }

    /// `enter(cell, base, {holdMs})`: a turn in the container's line, or the failure.
    async fn enter(
        &mut self,
        cell: [i32; 3],
        base: Cancel,
        hold_ms: Option<f64>,
    ) -> Result<Ticket, Outcome> {
        let Some(g) = self.work.gates.clone() else {
            return Err(Outcome::failed(Reason::Internal, j::o(vec![])));
        };
        let key = Self::box_key(cell);
        let e = g.enter(&key, &self.me, Some(base), hold_ms, None, self.now());
        loop {
            let line_fail = |reason: Reason, why: &str| {
                Outcome::failed(
                    reason,
                    j::o(vec![
                        ("stage", j::s("queue")),
                        ("key", j::s(&key)),
                        ("why", j::s(&why.chars().take(120).collect::<String>())),
                    ]),
                )
            };
            match g.poll(&e, self.now()) {
                Turn::Served(t) => return Ok(t),
                Turn::Timeout(m) => return Err(line_fail(Reason::Timeout, &m)),
                Turn::Cancelled => return Err(line_fail(Reason::Cancelled, "cancelled in line")),
                Turn::Waiting(_) => {}
            }
            if self.io.sig().ends > 0 {
                g.abandon(&e, self.now());
                return Err(Outcome::failed(Reason::Disconnected, j::o(vec![])));
            }
            self.next_tick().await;
        }
    }

    /// A held turn (`reserve`) of this container, if any and still usable (the 45 s give-back applied).
    fn take_held(&mut self, k: &str) -> Option<Ticket> {
        let (t, until) = self.held.remove(k)?;
        if self.now() >= until {
            t.leave(until);
            return None;
        }
        (!t.left() && !t.evicted()).then_some(t)
    }

    /// env.js `queued(cell, base, call)`.
    async fn queued(&mut self, cell: Option<[i32; 3]>, base: Cancel, job: Job) -> Outcome {
        let (Some(_), Some(cell)) = (self.work.gates.clone(), cell) else {
            return self.run_job(&job, base).await;
        };
        let k = Self::box_key(cell);
        if let Some(open) = self.visits.get(&k).cloned() {
            if !open.left() && !open.evicted() {
                open.renew(self.now());
                return self.linked(&job, base, Some(open)).await;
            }
        }
        let t = match self.take_held(&k) {
            Some(t) => t,
            None => match self.enter(cell, base.clone(), None).await {
                Ok(t) => t,
                Err(f) => return f,
            },
        };
        let mut r = self.linked(&job, base.clone(), Some(t.clone())).await;
        t.leave(self.now());
        if t.evicted() && !r.ok && !base.is_set() {
            r = Outcome {
                ok: false,
                reason: Some(Reason::Timeout),
                detail: j::merge(
                    if r.detail.is_null() || r.detail.absent() {
                        j::o(vec![])
                    } else {
                        r.detail.clone()
                    },
                    j::o(vec![
                        ("stage", j::s("queue")),
                        (
                            "why",
                            j::s("held the line longer than its time limit: next bot"),
                        ),
                    ]),
                ),
                ..r
            };
        }
        if !r.ok
            && (t.evicted() || r.reason.is_some_and(|x| SENT_AWAY.contains(&x.as_str())))
            && !base.is_set()
        {
            let _ = self.send_away(cell).await;
        }
        r
    }

    /// env.js `sendAway(cell)`: to the standable cell 5 to 9 blocks off the container that is nearest to the bot.
    pub async fn send_away(&mut self, cell: [i32; 3]) -> Json {
        let f = self.feet();
        let mut c: Vec<([i32; 3], f64)> = Vec::new();
        {
            let b = self.io.bot();
            let mut w = Wv::of(&b, &self.rules);
            for dx in -9..=9 {
                for dz in -9..=9 {
                    let d = aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz));
                    if !(5.0..=9.0).contains(&d) {
                        continue;
                    }
                    for dy in [0, 1, -1] {
                        let (x, y, z) = (cell[0] + dx, f[1] + dy, cell[2] + dz);
                        if w.kind_at(x, y, z) == K::Air
                            && w.kind_at(x, y + 1, z) == K::Air
                            && w.kind_at(x, y - 1, z) == K::Solid
                        {
                            let d =
                                aipcore::jsmath::hypot2(f64::from(x - f[0]), f64::from(z - f[2]))
                                    + f64::from((y - f[1]).abs());
                            c.push(([x, y, z], d));
                            break;
                        }
                    }
                }
            }
        }
        c.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        for (t, _) in c.into_iter().take(2) {
            // Promise.race with a 9 s sleep: here the walk is cancelled at 9 s (JS leaves it running and goes on)
            let c = Cancel::default();
            let until = self.now() + 9000.0;
            let io = self.io.clone();
            let base = self.cancel.clone();
            let c2 = c.clone();
            let target = j::cell(t);
            let fut: Step<'_, Outcome> = Box::pin(self.execute("move_to", &target, c2, Some(240)));
            let m = Deadline {
                fut,
                io,
                until,
                base,
                c,
            }
            .await;
            if m.ok {
                return j::o(vec![("ok", j::b(true)), ("to", j::cell(t))]);
            }
        }
        res_json(false, Some("unreachable"), Json::Null)
    }

    /// env.js `visit(cell, fn)`, opening half: Ok(true) when a visit was opened (close it with [`BotEnv::visit_end`]), Ok(false) when no
    /// line applies, Err(the failure) when no turn came.
    pub async fn visit_begin(&mut self, cell: [i32; 3]) -> Result<bool, Outcome> {
        let k = Self::box_key(cell);
        if self.work.gates.is_none() || self.visits.contains_key(&k) {
            return Ok(false);
        }
        let t = match self.take_held(&k) {
            Some(t) => t,
            None => {
                let base = self.cancel.clone();
                self.enter(cell, base, None).await?
            }
        };
        self.visits.insert(k, t);
        Ok(true)
    }
    pub fn visit_end(&mut self, cell: [i32; 3]) {
        if let Some(t) = self.visits.remove(&Self::box_key(cell)) {
            t.leave(self.now());
        }
    }

    /// env.js `reserve(cell)`: a turn before the walk; None = go on.
    pub async fn reserve_turn(&mut self, cell: [i32; 3]) -> Option<Outcome> {
        let g = self.work.gates.clone()?;
        let k = Self::box_key(cell);
        if self.held.contains_key(&k) {
            return None;
        }
        let base = self.cancel.clone();
        match self
            .enter(cell, base, Some(js_round(g.o.hold_ms * 1.5)))
            .await
        {
            Err(f) => Some(f),
            Ok(t) => {
                let until = self.now() + 45000.0;
                self.held.insert(k, (t, until));
                None
            }
        }
    }
    /// env.js `release(cell)`
    pub fn release_turn(&mut self, cell: [i32; 3]) {
        if let Some((t, _)) = self.held.remove(&Self::box_key(cell)) {
            t.leave(self.now());
        }
    }

    // ---- walking ---------------------------------------------------------------------------------------------------------------------

    /// `env.nav(t, o)`: nav's walker with this env (its cancel is the unit's).
    pub fn nav_go<'a>(&'a mut self, t: Target, o: GoOpts) -> Step<'a, Json> {
        Box::pin(async move {
            if let Some(f) = self.feed.walk(&self.io, &t, &o) {
                return f.await;
            }
            go(self, t, o).await
        })
    }

    /// `env.travel(t, o)` (`_travel`: NAV; the legacy chain is not ported).
    pub fn travel<'a>(&'a mut self, t: Target, o: GoOpts) -> Step<'a, Json> {
        Box::pin(async move {
            if self.work.settings.nav {
                return self.nav_go(t, o).await;
            }
            res_json(
                false,
                Some("refused"),
                j::o(vec![(
                    "why",
                    j::s("navigator legacy (voidnav, move3, the chunk router, legs) is not ported to BOT_RUNTIME=rust"),
                )]),
            )
        })
    }

    /// `env.expertMove(target, o)`: with NAV on, the walker to the cell (near 1); the experts' runner is not ported.
    pub fn expert_move<'a>(&'a mut self, target: [i32; 3]) -> Step<'a, Json> {
        Box::pin(async move {
            if self.work.settings.nav {
                let o = GoOpts {
                    near: Some(1.0),
                    near_y: Some(1.0),
                    ..GoOpts::default()
                };
                return self.nav_go(Target::cell(target), o).await;
            }
            res_json(
                false,
                Some("refused"),
                j::o(vec![(
                    "why",
                    j::s("the experts' runner is not ported (navigator legacy)"),
                )]),
            )
        })
    }

    /// `env.expertEscape(target)`: with NAV on, the walker to the target or the surface.
    pub fn expert_escape<'a>(&'a mut self, target: Option<[i32; 3]>) -> Step<'a, Json> {
        Box::pin(async move {
            if self.work.settings.nav {
                return match target {
                    Some(t) => {
                        let o = GoOpts {
                            near: Some(1.0),
                            near_y: Some(1.0),
                            ..GoOpts::default()
                        };
                        self.nav_go(Target::cell(t), o).await
                    }
                    None => self.nav_go(Target::surface(), GoOpts::default()).await,
                };
            }
            res_json(
                false,
                Some("refused"),
                j::o(vec![(
                    "why",
                    j::s("the experts' runner is not ported (navigator legacy)"),
                )]),
            )
        })
    }

    /// `env.nightGuard()`: nav's shelter outside a walk, only at night under the open sky; Some((waited, ok)) when it ran.
    pub async fn night_guard(&mut self) -> Option<(f64, bool)> {
        if !self.work.settings.nav {
            return None;
        }
        let f = self.feet();
        let sky = {
            let b = self.io.bot();
            let v = crate::nav::plan::sees_sky(&mut Wv::of(&b, &self.rules), f[0], f[1], f[2], 319);
            v
        };
        if !crate::nav::shelter::night_now(self) || !sky {
            return None;
        }
        let mut dc = crate::nav::go::DigCost::of(&self.io.bot());
        let sh =
            crate::nav::shelter::shelter(self, &mut |n: &str| dc.cost(n), 12.0 * 60000.0).await;
        Some((sh.waited, sh.ok))
    }

    /// `env.command(name, args)`: the router over this env.
    pub fn command<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Outcome> {
        Box::pin(async move { router::run(self, name, &args).await })
    }

    // ---- places to stand, server moves -----------------------------------------------------------------------------------------------

    fn safe_stand(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
        if w.kind_at(x, y, z) != K::Air
            || w.kind_at(x, y + 1, z) != K::Air
            || w.kind_at(x, y - 1, z) != K::Solid
        {
            return false;
        }
        for dx in -1..=1 {
            for dz in -1..=1 {
                let k = w.kind_at(x + dx, y, z + dz);
                if matches!(k, K::Water | K::Liquid | K::Danger) {
                    return false;
                }
                if ![1, 2, 3]
                    .iter()
                    .any(|d| w.kind_at(x + dx, y - d, z + dz) == K::Solid)
                {
                    return false;
                }
            }
        }
        true
    }
    fn walkable(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
        w.kind_at(x, y, z) == K::Air
            && w.kind_at(x, y + 1, z) == K::Air
            && w.kind_at(x, y - 1, z) == K::Solid
    }
    fn has_exit(w: &mut Wv, x: i32, y: i32, z: i32) -> u8 {
        let any = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
            Self::walkable(w, x + dx, y, z + dz)
                || (Self::walkable(w, x + dx, y + 1, z + dz) && w.kind_at(x, y + 2, z) == K::Air)
                || Self::walkable(w, x + dx, y - 1, z + dz)
        });
        u8::from(any)
    }

    /// env.js `pickCell(S, {radius, down, up})` (the same ranking as `lift`).
    pub fn pick_cell(&self, s: [i32; 3], radius: i32, down: i32, up: i32) -> Option<[i32; 3]> {
        let oth = self.others();
        let b = self.io.bot();
        let mut w = Wv::of(&b, &self.rules);
        let mut cand: Vec<([i32; 3], u8, u8, f64)> = Vec::new();
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                for y in s[1] - down..=s[1] + up {
                    let (x, z) = (s[0] + dx, s[2] + dz);
                    if !Self::walkable(&mut w, x, y, z) {
                        continue;
                    }
                    if oth.iter().any(|o| {
                        aipcore::jsmath::hypot2(
                            o.pos[0] - (f64::from(x) + 0.5),
                            o.pos[2] - (f64::from(z) + 0.5),
                        ) < 1.3
                    }) {
                        continue;
                    }
                    let safe = u8::from(Self::safe_stand(&mut w, x, y, z));
                    let exit = Self::has_exit(&mut w, x, y, z);
                    let d = aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz))
                        + f64::from((y - s[1]).abs());
                    cand.push(([x, y, z], exit, safe, d));
                }
            }
        }
        cand.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(b.2.cmp(&a.2))
                .then(a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal))
        });
        cand.first().map(|c| c.0)
    }

    /// env.js `lift(S, {radius, down, up, purpose, why})`: on foot first for a recovery (the walker), then a server move (none without
    /// RCON: refused).
    pub fn lift_to<'a>(
        &'a mut self,
        s: [i32; 3],
        radius: i32,
        down: i32,
        up: i32,
        purpose: &'a str,
        why: &'a str,
    ) -> Step<'a, Json> {
        Box::pin(async move {
            if purpose == "recover" && self.work.settings.experts {
                if let Some(c0) = self.pick_cell(s, radius, down, up) {
                    let f0 = self.feet();
                    if (c0[0] - f0[0]).abs() + (c0[1] - f0[1]).abs() + (c0[2] - f0[2]).abs() <= 16 {
                        let e = self.expert_move(c0).await;
                        if e.get("ok").bool() == Some(true) {
                            return j::o(vec![
                                ("ok", j::b(true)),
                                ("to", j::cell(c0)),
                                ("how", j::s("expert")),
                            ]);
                        }
                    }
                }
            }
            if self.rcon.is_none() {
                return res_json(false, Some("refused"), j::o(vec![("why", j::s("no RCON"))]));
            }
            let mode = self.work.settings.teleport.clone();
            if mode == "off" {
                return res_json(
                    false,
                    Some("refused"),
                    j::o(vec![
                        ("why", j::s("server moves are off (setting teleport)")),
                        ("purpose", j::s(purpose)),
                    ]),
                );
            }
            let Some(c) = self.pick_cell(s, radius, down, up) else {
                return res_json(
                    false,
                    Some("unreachable"),
                    j::o(vec![("why", j::s("no standable cell near the station"))]),
                );
            };
            let p0 = self.io.bot().act.body.entity.pos;
            let (cx, cz) = (f64::from(c[0]) + 0.5, f64::from(c[2]) + 0.5);
            let dist = crate::skills::runner::js_round(aipcore::jsmath::hypot([
                cx - p0[0],
                f64::from(c[1]) - p0[1],
                cz - p0[2],
            ]));
            if purpose == "recover"
                && mode == "near"
                && (aipcore::jsmath::hypot2(cx - p0[0], cz - p0[2]) > 16.0
                    || (f64::from(c[1]) - p0[1]).abs() > 6.0)
            {
                return res_json(
                    false,
                    Some("refused"),
                    j::o(vec![
                        (
                            "why",
                            j::s(&format!(
                                "{} blocks is too far for a recovery move (setting teleport: near)",
                                crate::work::js::num_str(dist)
                            )),
                        ),
                        ("dist", j::n(dist)),
                    ]),
                );
            }
            let from = [
                crate::skills::runner::js_round(p0[0]),
                crate::skills::runner::js_round(p0[1]),
                crate::skills::runner::js_round(p0[2]),
            ];
            let cmd = format!(
                "tp {} {} {} {}",
                self.me,
                crate::work::js::num_str(cx),
                c[1],
                crate::work::js::num_str(cz)
            );
            if let Err(e) = self.rcon_cmd(&cmd).await {
                return res_json(
                    false,
                    Some("refused"),
                    j::o(vec![(
                        "message",
                        j::s(&e.chars().take(80).collect::<String>()),
                    )]),
                );
            }
            let why = if why.is_empty() { purpose } else { why };
            self.report_move(from, c, dist, purpose, why);
            for _ in 0..30 {
                self.sleep_ms(100.0).await;
                let e = self.io.bot().act.body.entity;
                if (e.pos[0] - cx).abs() < 1.5
                    && (e.pos[1] - f64::from(c[1])).abs() < 1.5
                    && (e.pos[2] - cz).abs() < 1.5
                    && e.on_ground
                {
                    return j::o(vec![("ok", j::b(true)), ("to", j::cell(c))]);
                }
            }
            res_json(false, Some("not_confirmed"), Json::Null)
        })
    }

    /// The RCON command's reply (awaited tick by tick: the link's thread talks to the server).
    pub async fn rcon_cmd(&self, cmd: &str) -> Result<String, String> {
        let Some(r) = self.rcon.as_ref() else {
            return Err("no RCON".into());
        };
        let rx = r(cmd);
        loop {
            match rx.try_recv() {
                Ok(v) => return v,
                Err(std::sync::mpsc::TryRecvError::Empty) => self.next_tick().await,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err("rcon: the link is gone".into())
                }
            }
        }
    }

    /// `moved({kind: 'server_tp', from, to, dist, purpose, why})`
    fn report_move(&self, from: [f64; 3], to: [i32; 3], dist: f64, purpose: &str, why: &str) {
        if let Some(m) = &self.moved {
            m(j::o(vec![
                ("kind", j::s("server_tp")),
                (
                    "from",
                    j::o(vec![
                        ("x", j::n(from[0])),
                        ("y", j::n(from[1])),
                        ("z", j::n(from[2])),
                    ]),
                ),
                ("to", j::cell(to)),
                ("dist", j::n(dist)),
                ("purpose", j::s(purpose)),
                ("why", j::s(why)),
            ]));
        }
    }

    /// env.js `back(o, {purpose, why})`: the server moves the bot to the standable cell nearest the place it left (its floor may be gone);
    /// without RCON it walks (`execute move_to` with the operator's cancel).
    pub fn back_to<'a>(&'a mut self, o: [i32; 3]) -> Step<'a, Json> {
        self.back_for(o, "job", "back to the last good place")
    }
    pub fn back_for<'a>(
        &'a mut self,
        o: [i32; 3],
        purpose: &'a str,
        why: &'a str,
    ) -> Step<'a, Json> {
        Box::pin(async move {
            if self.rcon.is_none() {
                let c = self.cancel.clone();
                return out_json(&self.execute("move_to", &j::cell(o), c, None).await);
            }
            let l = self.lift_to(o, 3, 3, 2, purpose, why).await;
            if l.get("ok").bool() == Some(true) {
                j::o(vec![("ok", j::b(true)), ("to", l.get("to").clone())])
            } else {
                l
            }
        })
    }

    /// env.js `goBack(why)`: the server puts the bot back on its feet (the last good place, or the nearest standable cell); refused
    /// without RCON.
    pub fn go_back<'a>(&'a mut self, why: &'a str) -> Step<'a, Json> {
        Box::pin(async move {
            if self.rcon.is_none() {
                return res_json(false, Some("refused"), j::o(vec![("why", j::s("no RCON"))]));
            }
            let here = self.feet();
            if let Some(g) = self.good {
                if (here[0] - g[0]).abs() + (here[2] - g[2]).abs() + (here[1] - g[1]).abs() > 2 {
                    return self.back_for(g, "job", why).await;
                }
            }
            self.lift_to(here, 8, 2, 2, "job", why).await
        })
    }

    /// env.js `rejoin(S, {why})`: a bot far from its job is put by the server on the cell above the station (or the last good place) when
    /// the server says both cells there are air.
    pub fn rejoin<'a>(&'a mut self, s: Option<[i32; 3]>, why: &'a str) -> Step<'a, Json> {
        Box::pin(async move {
            if self.rcon.is_none() {
                return res_json(false, Some("refused"), j::o(vec![("why", j::s("no RCON"))]));
            }
            if self.work.settings.teleport == "off" {
                return res_json(
                    false,
                    Some("refused"),
                    j::o(vec![(
                        "why",
                        j::s("server moves are off (setting teleport)"),
                    )]),
                );
            }
            let mut tries: Vec<([i32; 3], &str)> = Vec::new();
            if let Some(s) = s {
                tries.push(([s[0], s[1] + 1, s[2]], "the station"));
            }
            if let Some(g) = self.good {
                tries.push((g, "the last good place"));
            }
            let p0 = self.io.bot().act.body.entity.pos;
            let from = [
                crate::skills::runner::js_round(p0[0]),
                crate::skills::runner::js_round(p0[1]),
                crate::skills::runner::js_round(p0[2]),
            ];
            let dim = crate::work::world::dimensions::rcon_id(&self.dimension())
                .unwrap_or_else(|_| "minecraft:overworld".into());
            for (t, name) in tries {
                let (tx, tz) = (f64::from(t[0]) + 0.5, f64::from(t[2]) + 0.5);
                let cmd = format!(
                    "execute in {dim} if block {} {} {} minecraft:air if block {} {} {} minecraft:air run tp {} {} {} {}",
                    t[0],
                    t[1],
                    t[2],
                    t[0],
                    t[1] + 1,
                    t[2],
                    self.me,
                    crate::work::js::num_str(tx),
                    t[1],
                    crate::work::js::num_str(tz)
                );
                let out = match self.rcon_cmd(&cmd).await {
                    Ok(o) => o,
                    Err(e) => {
                        return res_json(
                            false,
                            Some("refused"),
                            j::o(vec![(
                                "message",
                                j::s(&e.chars().take(80).collect::<String>()),
                            )]),
                        )
                    }
                };
                if !out.to_lowercase().contains("teleported") {
                    continue;
                }
                for _ in 0..40 {
                    self.sleep_ms(100.0).await;
                    let p = self.io.bot().act.body.entity.pos;
                    if (p[0] - tx).abs() < 2.0
                        && (p[1] - f64::from(t[1])).abs() < 3.0
                        && (p[2] - tz).abs() < 2.0
                    {
                        let dist = crate::skills::runner::js_round(aipcore::jsmath::hypot2(
                            f64::from(t[0]) - from[0],
                            f64::from(t[2]) - from[2],
                        ));
                        self.report_move(from, t, dist, "job", &format!("{why} ({name})"));
                        self.sleep_ms(600.0).await;
                        return j::o(vec![
                            ("ok", j::b(true)),
                            ("to", j::cell(t)),
                            ("at", j::s(name)),
                        ]);
                    }
                }
            }
            res_json(
                false,
                Some("unreachable"),
                j::o(vec![
                    (
                        "why",
                        j::s(
                            "far from the job and the server knows no open cell to send the bot to",
                        ),
                    ),
                    ("botSide", j::b(true)),
                    ("stage", j::s("rejoin")),
                ]),
            )
        })
    }

    /// discard.js `makeClear` (`env.discard(item, n, {damage})`): the items out of the game with the server's `clear`; None without RCON
    /// or for a bot name the server would not take.
    pub fn discard<'a>(
        &'a mut self,
        item: &'a str,
        n: i64,
        damage: Option<i64>,
    ) -> Option<Step<'a, Json>> {
        self.rcon.as_ref()?;
        if !crate::host::service::rcon_link::bot_name(&self.me) {
            return None;
        }
        Some(Box::pin(async move {
            if !crate::host::service::rcon_link::bare_or_item_id(item) || !(1..=2304).contains(&n) {
                return res_json(false, Some("invalid_args"), Json::Null);
            }
            if damage.is_some_and(|d| !(0..100000).contains(&d)) {
                return res_json(false, Some("invalid_args"), Json::Null);
            }
            let before = self.have_n(item);
            let id = if item.contains(':') {
                item.to_string()
            } else {
                format!("minecraft:{item}")
            };
            let dmg = damage.map_or(String::new(), |d| format!("{{Damage:{d}}}"));
            let cmd = format!("clear {} {id}{dmg} {n}", self.me);
            let reply = match self.rcon_cmd(&cmd).await {
                Ok(r) => r,
                Err(e) => {
                    return res_json(
                        false,
                        Some("refused"),
                        j::o(vec![(
                            "message",
                            j::s(&e.chars().take(80).collect::<String>()),
                        )]),
                    )
                }
            };
            let Some(m) = removed_of(&reply).filter(|m| *m >= 1) else {
                let clean: String = strip_ansi(&reply).trim().chars().take(100).collect();
                return res_json(false, Some("refused"), j::o(vec![("server", j::s(&clean))]));
            };
            for _ in 0..20 {
                if self.have_n(item) <= before - n.min(m) as f64 {
                    break;
                }
                self.sleep_ms(100.0).await;
            }
            j::o(vec![
                ("ok", j::b(true)),
                ("how", j::s("clear")),
                ("removed", j::i(m)),
            ])
        }))
    }

    /// env.js `stepAside()`: to the nearest standable cell away from the other bots (spacing 3).
    pub async fn step_aside(&mut self) -> Json {
        let f = self.feet();
        let oth = self.others();
        let free = |x: i32, z: i32| {
            !oth.iter().any(|o| {
                aipcore::jsmath::hypot2(
                    o.pos[0] - (f64::from(x) + 0.5),
                    o.pos[2] - (f64::from(z) + 0.5),
                ) < 3.0
            })
        };
        let mut tried = 0;
        let mut rad: i32 = 1;
        while rad <= 4 && tried < 8 {
            let mut dx = -rad;
            while dx <= rad && tried < 6 {
                let mut dz = -rad;
                while dz <= rad && tried < 6 {
                    if dx.abs().max(dz.abs()) == rad {
                        for dy in [0, 1, -1] {
                            let c = [f[0] + dx, f[1] + dy, f[2] + dz];
                            let ok = free(c[0], c[2]) && {
                                let b = self.io.bot();
                                let v =
                                    Self::walkable(&mut Wv::of(&b, &self.rules), c[0], c[1], c[2]);
                                v
                            };
                            if !ok {
                                continue;
                            }
                            tried += 1;
                            let cancel = self.cancel.clone();
                            let m = self.execute("move_to", &j::cell(c), cancel, None).await;
                            if m.ok {
                                return j::o(vec![("ok", j::b(true)), ("to", j::cell(c))]);
                            }
                            break;
                        }
                    }
                    dz += 1;
                }
                dx += 1;
            }
            rad += 1;
        }
        res_json(false, Some("unreachable"), Json::Null)
    }

    /// env.js `stepOff({maxDrop})`: over the edge of what the bot stands on (the top of a wall, a block the planner cannot start from) onto a
    /// floor at most `max_drop` below (a full block, stairs or a slab; never a liquid or a hazard), the shortest fall first, ties in the order
    /// the JS comparator's draw gives. `{ok, to}` or `{ok: false, reason: 'unreachable'}`.
    pub async fn step_off(&mut self, max_drop: i32) -> Json {
        let f = self.feet();
        let mut cands: Vec<(i32, i32, i32)> = Vec::new();
        {
            let b = self.io.bot();
            let mut w = Wv::of(&b, &self.rules);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, z) = (f[0] + dx, f[2] + dz);
                if w.kind_at(x, f[1], z) != K::Air || w.kind_at(x, f[1] + 1, z) != K::Air {
                    continue;
                }
                let mut drop = None;
                for d in 1..=max_drop {
                    let kk = w.kind_at(x, f[1] - d, z);
                    let name = w.name_at(x, f[1] - d, z).unwrap_or("");
                    if kk == K::Solid || name.ends_with("stairs") || name.ends_with("_slab") {
                        drop = Some(d);
                        break;
                    }
                    if kk != K::Air {
                        break;
                    }
                }
                if let Some(d) = drop {
                    cands.push((dx, dz, d));
                }
            }
        }
        let mut rnd = self.rnd;
        super::v8sort::sort(&mut cands, |a, b| {
            let d = f64::from(a.2 - b.2);
            if d != 0.0 {
                return d;
            }
            rnd ^= rnd << 13;
            rnd ^= rnd >> 7;
            rnd ^= rnd << 17;
            (rnd >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        });
        self.rnd = rnd;
        for (dx, dz, _) in cands {
            self.io
                .bot()
                .look(f64::from(-dx).atan2(f64::from(-dz)), 0.0, true);
            self.hold(Key::Forward, 650.0).await;
            self.sleep_ms(600.0).await;
            let g = self.feet();
            if g != f {
                return j::o(vec![("ok", j::b(true)), ("to", j::cell(g))]);
            }
        }
        res_json(false, Some("unreachable"), Json::Null)
    }

    /// planner.js `reachableAsync(w, feet(), {maxNodes, radius})` from where the bot stands (env.js `reachOf` asks 3000 / 36; the builder
    /// asks 9000 / 40 from inside the structure).
    pub fn reach_set(&self, max_nodes: f64, radius: i32) -> crate::skills::planner::ReachSet {
        let b = self.io.bot();
        let f = feet_cell(b.act.body.entity.pos);
        crate::skills::planner::reachable(&b, &self.rules, f, max_nodes, radius)
    }

    /// env.js `crowded()`: another bot within 2.5 blocks across and 4 up or down.
    pub fn crowded(&self) -> bool {
        let p = self.io.bot().act.body.entity.pos;
        self.others().iter().any(|o| {
            aipcore::jsmath::hypot2(o.pos[0] - p[0], o.pos[2] - p[2]) < 2.5
                && (o.pos[1] - p[1]).abs() < 4.0
        })
    }

    /// env.js `recover(level, failure)`: one basic fix per call (escape.js picks which).
    pub async fn recover(&mut self, level: i32, failure: Option<&str>) {
        if self.cancel.is_set() {
            return;
        }
        let f = self.feet();
        let pos = [f64::from(f[0]), f64::from(f[1]), f64::from(f[2])];
        let now = self.now();
        let (fix, _, key) = escape::pick(&mut self.escapes, level, failure, pos, now);
        match fix {
            "jump" => {
                self.hold(Key::Jump, 350.0).await;
                self.sleep_ms(250.0).await;
                self.hold(Key::Jump, 350.0).await;
            }
            "sidestep" => {
                if !self.sidestep(&key, f, 350.0).await {
                    self.hold(Key::Jump, 350.0).await;
                }
            }
            "back_off" => {
                if !self.sidestep(&key, f, 800.0).await {
                    self.hold(Key::Jump, 350.0).await;
                }
            }
            "wait" => {
                let ms = 1500.0 + (self.random() * 2000.0).floor();
                self.sleep_ms(ms).await;
            }
            "lift" => {
                let l = self.lift_to(f, 4, 1, 2, "recover", "escape").await;
                if l.get("ok").bool() == Some(true) {
                    return;
                }
                if let Some(g) = self.good {
                    let high = g[1] <= f[1] - 3 && {
                        let b = self.io.bot();
                        let mut w = Wv::of(&b, &self.rules);
                        super::force::is_high(&mut |x, y, z| w.kind_at(x, y, z), f, 2, 40)
                    };
                    if high {
                        let levels = (f[1] - g[1]).min(80);
                        let d = self
                            .run_o("descend", j::o(vec![("levels", j::i(levels.into()))]))
                            .await;
                        if d.ok || d.detail.get("levels").num().is_some_and(|v| v != 0.0) {
                            return;
                        }
                    }
                }
                if !self.sidestep(&key, f, 800.0).await {
                    self.hold(Key::Jump, 350.0).await;
                }
            }
            _ => {
                // "return": back to the last good place
                let Some(good) = self.good else { return };
                let here = self.feet();
                let dist = (here[0] - good[0]).abs()
                    + (here[2] - good[2]).abs()
                    + (here[1] - good[1]).abs();
                let far_y = (here[1] - good[1]).abs() >= 3;
                let far_xz = aipcore::jsmath::hypot2(
                    f64::from(here[0] - good[0]),
                    f64::from(here[2] - good[2]),
                ) > 24.0;
                if dist > 2
                    && self.work.settings.experts
                    && dist <= 24
                    && (self.rcon.is_none() || far_y || far_xz)
                {
                    let e = self.expert_move(good).await;
                    if e.get("ok").bool() == Some(true) {
                        return;
                    }
                }
                if dist > 2 && self.rcon.is_some() && (far_y || far_xz) {
                    let _ = self.back_to(good).await;
                } else if dist > 2 {
                    let c = self.cancel.clone();
                    let _ = self
                        .execute("move_to", &j::cell(good), c, Some(BACK_TICKS))
                        .await;
                }
            }
        }
    }

    /// recover's `sidestep(ms)`: a fresh direction with room (free feet and head cell, solid floor), faced and walked for `ms`.
    async fn sidestep(&mut self, key: &str, f: [i32; 3], ms: f64) -> bool {
        for _ in 0..4 {
            let mut rnd = self.rnd;
            let d = {
                let Some(h) = self.escapes.get_mut(key) else {
                    return false;
                };
                escape::fresh_direction(h, &mut || {
                    rnd ^= rnd << 13;
                    rnd ^= rnd >> 7;
                    rnd ^= rnd << 17;
                    (rnd >> 11) as f64 / (1u64 << 53) as f64
                })
            };
            self.rnd = rnd;
            let room = {
                let b = self.io.bot();
                let mut w = Wv::of(&b, &self.rules);
                w.kind_at(f[0] + d[0], f[1], f[2] + d[1]) == K::Air
                    && w.kind_at(f[0] + d[0], f[1] + 1, f[2] + d[1]) == K::Air
                    && w.kind_at(f[0] + d[0], f[1] - 1, f[2] + d[1]) == K::Solid
            };
            if room {
                self.io
                    .bot()
                    .look(f64::from(-d[0]).atan2(f64::from(-d[1])), 0.0, true);
                self.hold(Key::Forward, ms).await;
                return true;
            }
        }
        false
    }

    /// `usableCount(cls)` (`this.need` unset: every item can harvest)
    pub fn usable_n(&self, cls: &str) -> f64 {
        let b = self.io.bot();
        let suffix = format!("_{cls}");
        let ok: Vec<bool> = b
            .inv
            .inventory
            .items()
            .iter()
            .filter(|(_, i)| {
                let max = b
                    .kit
                    .reg
                    .item_by_name(&i.name)
                    .and_then(|d| d.max_durability);
                i.name.ends_with(&suffix)
                    && !crate::skills::options::is_worn(&self.rules.opts, i, max)
            })
            .map(|(_, i)| unbreakable(i))
            .collect();
        if ok.iter().any(|u| *u) {
            9.0
        } else {
            ok.len() as f64
        }
    }
}

/// A walk cancelled at a wall-clock deadline (send_away's 9 s race).
struct Deadline<'a> {
    fut: Step<'a, Outcome>,
    io: Arc<Io>,
    until: f64,
    base: Cancel,
    c: Cancel,
}
impl Future for Deadline<'_> {
    type Output = Outcome;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Outcome> {
        if self.base.is_set() || self.io.bot().act.at.wall >= self.until {
            self.c.cancel();
        }
        self.fut.as_mut().poll(cx)
    }
}

/// options.js `unbreakable(item)`: the `unbreakable` item component (type 4 on 1.21.1).
pub fn unbreakable(it: &crate::client::inv::Item) -> bool {
    it.wire.components.iter().any(|c| c.type_.0 == 4)
}

/// `Math.round`
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `isCell(a)`: integer x, y, z.
pub fn cell_of(a: &Json) -> Option<[i32; 3]> {
    let i = |k: &str| {
        a.get(k)
            .num()
            .filter(|v| v.fract() == 0.0)
            .map(|v| v as i32)
    };
    Some([i("x")?, i("y")?, i("z")?])
}

// ---- the seams ---------------------------------------------------------------------------------------------------------------------

impl Env for BotEnv {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    fn say(&self, m: &str) {
        if crate::nav::shelter::night_trace() {
            let (t, hp, food) = {
                let b = self.io.bot();
                let st = &b.session.state;
                (
                    st.time.as_ref().map(|t| t.time_of_day()),
                    st.health,
                    st.food,
                )
            };
            eprintln!(
                "[night] {} day {:?} hp {:?} food {:?} at {:?}: {m}",
                self.me,
                t,
                hp,
                food,
                Env::here(self)
            );
        }
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    #[allow(clippy::misnamed_getters)]
    fn cancel(&self) -> &Cancel {
        &self.unit
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, o: ExecO) -> Step<'a, Outcome> {
        self.exec_o(name, args, true, o.max_ticks, o.cancel)
    }
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Option<Step<'a, Outcome>> {
        Some(self.run_o(name, args))
    }
    fn spots(&self) -> Vec<Spot> {
        self.others()
    }
    fn wrong_dim(&self) -> bool {
        self.wrong_dimension()
    }
    fn temps(&self) -> Option<Arc<dyn TempList>> {
        self.work
            .ws
            .as_ref()
            .map(|ws| Arc::new(WsTemps(ws.clone())) as Arc<dyn TempList>)
    }
    fn temp_item(&mut self, min: u32) -> Option<String> {
        let b = self.io.bot();
        self.pack.choose(&b, f64::from(min), false)
    }
    fn pack_blocks(&self) -> f64 {
        let b = self.io.bot();
        let held = self.pack.free_held(&b);
        let v = |n: &str| crate::work::values::value_of(n, &[]);
        let names = self
            .pack
            .temp_blocks
            .order(&held, Some(&b.kit.reg), false, Some(&v));
        held.iter()
            .filter(|(n, _)| names.contains(n))
            .map(|(_, c)| *c)
            .sum()
    }
    fn pack_count(&self) -> f64 {
        let b = self.io.bot();
        let held = super::held(&b);
        let v = |n: &str| crate::work::values::value_of(n, &[]);
        let names = self
            .pack
            .temp_blocks
            .order(&held, Some(&b.kit.reg), false, Some(&v));
        held.iter()
            .filter(|(n, _)| {
                names
                    .iter()
                    .any(|m| m == n.strip_prefix("minecraft:").unwrap_or(n))
            })
            .map(|(_, c)| *c)
            .sum()
    }
    fn keep(&self, c: [i32; 3]) -> Option<bool> {
        self.keep.as_ref().map(|k| k(c))
    }
    fn set_dig_structure(&mut self, on: bool) {
        // go.js: `if (o.digStructure && bot) bot.__keep = null; ... finally { if (o.digStructure && bot) bot.__keep = keep; }`
        if on {
            self.keep_aside = Some(self.keep.take());
        } else if let Some(k) = self.keep_aside.take() {
            self.keep = k;
        }
    }
    fn no_collect(&self) -> bool {
        self.no_collect
    }
    fn within(&self) -> Option<MineBox> {
        self.within.as_ref().and_then(super::moves::mine_box_of)
    }
    fn min_y(&self) -> i32 {
        self.profile().map_or_else(
            || self.io.bot().session.state.game.min_y.unwrap_or(-64),
            |p| p.min_y,
        )
    }
}

impl BotEnv {
    /// env.js `resumable(call)`: an answer `cancelled` that a reflex caused (it fired within the last minute) is asked again once the reflex
    /// has let go, up to four calls. `routed`: through the router (`env.command`), else the instruction with the unit's cancel.
    pub async fn resumable(&mut self, name: &str, args: Json, routed: bool) -> Outcome {
        let mut r = Outcome::failed(Reason::Cancelled, j::o(vec![]));
        for _ in 0..4 {
            r = if routed {
                self.command(name, args.clone()).await
            } else {
                let c = self.unit.clone();
                self.execute(name, &args, c, None).await
            };
            let last = *self
                .per_bot
                .last_reflex
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !(!r.ok && r.reason == Some(Reason::Cancelled))
                || self.unit.is_set()
                || self.now() - last >= 60000.0
            {
                return r;
            }
            for _ in 0..300 {
                if !self.rules.preempted() {
                    break;
                }
                self.sleep_ms(100.0).await;
            }
        }
        r
    }
}

/// env.js `obtain`'s deps (src/stack/obtain.js over the work env): every instruction through the router and resumed after a reflex, gather
/// with the planner's reach, the survey and the nearest ore from gather.js.
impl crate::stack::explore::Goals for BotEnv {
    fn command<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Outcome> {
        Box::pin(async move { self.resumable(name, args, true).await })
    }
    fn gather<'a>(
        &'a mut self,
        target: &'a str,
        count: i64,
        radius: i64,
    ) -> Option<Step<'a, Outcome>> {
        Some(Box::pin(async move {
            let r = crate::work::jobs::gather::gather(
                self,
                target,
                count,
                radius,
                crate::work::jobs::gather::Via::Obtain,
            )
            .await;
            outcome_of(&r)
        }))
    }
    fn survey(&mut self, target: &str, radius: i64) -> Option<i64> {
        crate::work::jobs::gather::survey(self, target, radius)
            .get("total")
            .int()
    }
    fn workable<'a>(&'a mut self, target: &'a str, radius: i64) -> Step<'a, Option<i64>> {
        Box::pin(async move {
            let spec = {
                let b = self.io.bot();
                crate::work::jobs::gather::resolve(&b.kit.reg, target)
            };
            let Some(spec) = spec else {
                return Some(0);
            };
            let all = crate::work::jobs::gather::find(self, &spec, radius, &[]);
            let reach = crate::work::jobs::gather::reach_of(self);
            Some(crate::work::jobs::gather::workable(self, &all, Some(&reach)).len() as i64)
        })
    }
    fn nearest_ore<'a>(
        &'a mut self,
        item: &'a str,
        radius: i64,
    ) -> Option<Step<'a, Option<[i32; 3]>>> {
        Some(Box::pin(async move {
            let spec = {
                let b = self.io.bot();
                crate::work::jobs::gather::resolve(&b.kit.reg, item)
            }?;
            let mut c: Vec<_> = crate::work::jobs::gather::find(self, &spec, radius, &[])
                .into_iter()
                .filter(|q| !q.wet)
                .collect();
            c.sort_by(|a, b| {
                a.dist
                    .partial_cmp(&b.dist)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            c.first().map(|q| q.c)
        }))
    }
    fn say(&mut self, msg: &str) {
        println!("[obtain] {} {msg}", self.me);
    }
    fn can_survey(&self) -> bool {
        true
    }
}

impl Deps for BotEnv {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    /// env.js `obtain(item, n)`: the goal layer (the router asks it when `place` has no item)
    fn obtain<'a>(&'a mut self, item: &'a str, count: i64) -> Option<Step<'a, Outcome>> {
        Some(crate::stack::obtain::obtain(self, item, count, 0))
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    fn exec<'a>(
        &'a mut self,
        name: &'a str,
        args: Json,
        atomic: bool,
    ) -> router::Step<'a, Outcome> {
        Box::pin(async move {
            let (body, cancel_at) = self.feed.exec(name, &args);
            crate::skills::execute(
                self.io.clone(),
                self.rules.clone(),
                name,
                &args,
                ExecOpts {
                    atomic,
                    cancel: self.unit.clone(),
                    body: body.unwrap_or(crate::skills::SKILL_BODY),
                    cancel_at,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    fn travel<'a>(&'a mut self, to: Travel) -> router::Step<'a, Outcome> {
        Box::pin(async move {
            let t = Target {
                x: to.x,
                z: to.z,
                y: to.y,
                level: to.level,
                surface: false,
            };
            let o = GoOpts {
                near: Some(to.near),
                near_y: to.near_y,
                deadline: to.deadline,
                ..GoOpts::default()
            };
            outcome_of(&self.travel(t, o).await)
        })
    }
    fn escape<'a>(&'a mut self, target: Option<[i32; 3]>) -> Option<router::Step<'a, Outcome>> {
        Some(Box::pin(async move {
            let ceiling = target.is_some() && self.profile().is_some_and(|p| p.ceiling);
            let r = match (ceiling, target) {
                (true, Some(t)) => {
                    let o = GoOpts {
                        near: Some(3.0),
                        near_y: Some(3.0),
                        ..GoOpts::default()
                    };
                    self.nav_go(Target::cell(t), o).await
                }
                _ => self.expert_escape(None).await,
            };
            if r.get("ok").bool() == Some(true) {
                return outcome_of(&r);
            }
            // a staircase dug up out of the hole (travel.js digOut); under a ceiling toward the target
            let h = self.feet();
            let (to, to_y) = match (ceiling, target) {
                (true, Some(t)) => (t, Some(t[1])),
                _ => ([h[0] + 40, h[1], h[2]], None),
            };
            let d = super::travel::dig_out(self, to, to_y, 60, ceiling).await;
            let steps = d.get("steps").num().unwrap_or(0.0);
            if d.get("ok").bool() == Some(true) && steps > 0.0 {
                return outcome_of(&j::o(vec![
                    ("ok", j::b(true)),
                    ("detail", j::o(vec![("dugOut", j::n(steps))])),
                ]));
            }
            outcome_of(&r)
        }))
    }
    fn night<'a>(&'a mut self) -> Option<router::Step<'a, Option<(f64, bool)>>> {
        Some(Box::pin(async move {
            self.night_guard()
                .await
                .filter(|(w, _)| *w != 0.0 && !w.is_nan())
        }))
    }
    fn cancelled(&self) -> bool {
        self.unit.is_set()
    }
}

impl ReachEnv for BotEnv {
    fn here(&self) -> [i32; 3] {
        self.feet()
    }
    fn nav_on(&self) -> bool {
        self.work.settings.nav
    }
    fn reach_travel<'a>(&'a mut self, t: Target, o: GoOpts) -> Option<Step<'a, Json>> {
        Some(self.travel(t, o))
    }
    fn has_lift(&self) -> bool {
        true
    }
    fn lift<'a>(
        &'a mut self,
        at: [i32; 3],
        radius: i32,
        down: i32,
        up: i32,
        purpose: &'a str,
        why: &'a str,
    ) -> Option<Step<'a, Json>> {
        Some(self.lift_to(at, radius, down, up, purpose, why))
    }
    fn reserve<'a>(&'a mut self, c: [i32; 3]) -> Option<Step<'a, Option<Json>>> {
        self.work.gates.as_ref()?;
        Some(Box::pin(async move {
            self.reserve_turn(c).await.map(|o| out_fail(&o))
        }))
    }
    fn release(&mut self, c: [i32; 3]) {
        self.release_turn(c);
    }
    fn set_last_nav(&mut self, v: Option<Json>) {
        self.last_nav = v;
    }
}

/// A failure as `{ok: false, reason, detail}` (the shape the queue's failures have in JS).
fn out_fail(o: &Outcome) -> Json {
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", o.reason.map_or(Json::Null, |r| j::s(r.as_str()))),
        ("detail", o.detail.clone()),
    ])
}

fn res_of(o: &Outcome) -> Res {
    Res {
        ok: o.ok,
        reason: o.reason.map(|r| r.as_str().to_string()),
        detail: o.detail.clone(),
    }
}

impl ScriptEnv for BotEnv {
    fn exec<'a>(&'a mut self, name: &'a str, args: Json) -> Step<'a, Res> {
        Box::pin(async move { res_of(&self.exec_o(name, args, false, None, None).await) })
    }
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Option<Step<'a, Res>> {
        Some(Box::pin(
            async move { res_of(&self.run_o(name, args).await) },
        ))
    }
    fn have(&self, item: &str) -> f64 {
        self.have_n(item)
    }
    fn usable_count(&self, cls: &str) -> Option<f64> {
        Some(self.usable_n(cls))
    }
    fn usable_tool(&self, cls: &str) -> bool {
        self.usable_n(cls) > 0.0
    }
    fn can_craft(&self, item: &str) -> bool {
        let b = self.io.bot();
        let Some(it) = b.kit.reg.item_by_name(item) else {
            return false;
        };
        !b.inv.recipes_for(it.id as i32, 1, true).is_empty()
    }
    fn can_harvest(&self, _item: &str) -> bool {
        true
    }
    fn inv(&self) -> Inv {
        let b = self.io.bot();
        janitor::inventory_of(&b, &self.rules)
    }
    fn here(&self) -> [i32; 3] {
        self.feet()
    }
    fn pos(&self) -> Option<From> {
        let p = self.io.bot().act.body.entity.pos;
        Some(From {
            x: p[0],
            z: p[2],
            dim: Some(self.dimension()),
        })
    }
    fn sites(&self) -> Option<&Sites> {
        self.sites.as_ref()
    }
    fn in_pit(&self) -> bool {
        // exit.js inPit over the pit job's box (`within`, set for a pit worker); no box: not in a pit
        let Some(b) = self
            .within
            .as_ref()
            .and_then(|b| crate::work::jobs::pit::PitBox::of(b).ok())
        else {
            return false;
        };
        super::exit::in_pit(self, &b, self.feet())
    }
    fn name_at(&self, c: [i32; 3]) -> Option<String> {
        self.name(c)
    }
    fn approach<'a>(&'a mut self, chest: &'a Site, why: &'a str) -> Step<'a, Option<Res>> {
        Box::pin(async move {
            super::reach::approach(self, [chest.x, chest.y, chest.z], why, true)
                .await
                .map(|j| Res::of(&j))
        })
    }
    fn last_nav(&self) -> Option<Json> {
        self.last_nav.clone()
    }
    fn missed(&self, key: &str) -> bool {
        let now = self.now();
        self.work
            .stock_miss
            .as_ref()
            .is_some_and(|m| m.has(key, now))
    }
    fn mark_miss(&mut self, key: &str) {
        let now = self.now();
        if let Some(m) = &self.work.stock_miss {
            m.add(key, now);
        }
    }
    fn put_away<'a>(&'a mut self) -> Step<'a, Res> {
        Box::pin(async move {
            let Some(p) = self.policy.clone() else {
                return Res::ok();
            };
            let p = Policy {
                free_target: 36.0,
                free_low: Some(36.0),
                ..p
            };
            Res::of(&super::upkeep::maintain(self, &p).await)
        })
    }
    fn gather<'a>(&'a mut self, target: &'a str, count: i64, radius: i64) -> Option<Step<'a, Res>> {
        // env.js `gather`: the router for its commands when the setting stackJobs is on, else the instruction straight
        let via = if self.work.settings.stack_jobs {
            crate::work::jobs::gather::Via::Command
        } else {
            crate::work::jobs::gather::Via::Raw
        };
        Some(Box::pin(async move {
            Res::of(&crate::work::jobs::gather::gather(self, target, count, radius, via).await)
        }))
    }
    fn leave_pit<'a>(&'a mut self) -> Option<Step<'a, Res>> {
        // exit.js leavePit with the pit job's box (`within`); a script outside a pit job has none ("not in a pit job")
        let b = self
            .within
            .as_ref()
            .and_then(|b| crate::work::jobs::pit::PitBox::of(b).ok())?;
        Some(Box::pin(async move {
            Res::of(&super::exit::leave_pit(self, &b, 40).await)
        }))
    }
    fn lift_out<'a>(&'a mut self) -> Option<Step<'a, Res>> {
        let h = self.feet();
        Some(Box::pin(async move {
            Res::of(&self.lift_to(h, 8, 1, 2, "job", "").await)
        }))
    }
    fn back<'a>(&'a mut self, to: [i32; 3]) -> Option<Step<'a, Res>> {
        Some(Box::pin(async move { Res::of(&self.back_to(to).await) }))
    }
    fn station_spots(&self) -> Vec<[i32; 3]> {
        let f = self.feet();
        let b = self.io.bot();
        let mut w = Wv::of(&b, &self.rules);
        let mut k = |x, y, z| w.kind_at(x, y, z);
        let mut out: Vec<[i32; 3]> = janitor::shulker_spot(&mut k, f).into_iter().collect();
        out.extend(janitor::free_spots(&mut k, f, 2));
        out.extend(janitor::attach_spots(&mut k, f, 2));
        out
    }
    fn station(&self, kind: &str) -> Option<[i32; 3]> {
        self.per_bot
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|s| s.0 == kind)
            .map(|s| s.1)
    }
    fn set_station(&mut self, kind: &str, at: Option<[i32; 3]>) {
        let mut s = self
            .per_bot
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match at {
            Some(c) => match s.iter_mut().find(|x| x.0 == kind) {
                Some(x) => x.1 = c,
                None => s.push((kind.to_string(), c)),
            },
            None => s.retain(|x| x.0 != kind),
        }
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_set()
    }
}

/// discard.js `/Removed (\d+)/i`: the count the server's `clear` reply names.
fn removed_of(reply: &str) -> Option<i64> {
    let low = reply.to_ascii_lowercase();
    let i = low.find("removed ")?;
    let n: String = low[i + 8..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    n.parse().ok()
}

/// The reply text without ANSI colour codes (discard.js `reply.replace(/\x1b\[[0-9;]*m/g, '')`).
pub(crate) fn strip_ansi(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '\u{1b}' && b.get(i + 1) == Some(&'[') {
            let mut k = i + 2;
            while k < b.len() && (b[k].is_ascii_digit() || b[k] == ';') {
                k += 1;
            }
            if b.get(k) == Some(&'m') {
                i = k + 1;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clear_reply_as_discard_js_reads_it() {
        assert_eq!(removed_of("Removed 3 item(s) from player Pit1"), Some(3));
        assert_eq!(removed_of("\u{1b}[0mremoved 12 items"), Some(12));
        assert_eq!(removed_of("No items were found on player Pit1"), None);
        assert_eq!(
            strip_ansi("\u{1b}[31mNo items\u{1b}[0m found"),
            "No items found"
        );
        assert_eq!(
            strip_ansi("a\u{1b}[xb"),
            "a\u{1b}[xb",
            "not a colour code: kept"
        );
    }
}
