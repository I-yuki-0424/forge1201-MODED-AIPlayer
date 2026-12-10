//! src/work/jobs/build.js `createBuildJob`: the Litematica station builder as a worker job (work/bot/worker.rs): one crew ledger region
//! (`b0`, one row per unit) whose gate is run.js `gateOf` and whose pick is posts.js `order`, the unit runner ([`super::run`]), the idle
//! fetch, the final look (`sweep`: what the world lacks reopens its units, then the tidy of what the bots left in the box) and `cleanup`.
//!
//! Several bots share one job ([`Shared`]); each runs its own [`BuildWorker`] (the worker's `Job`) over its own env. The ledger's hooks
//! read the job's state ([`Core`]) and the world of the bot that claims (the JS reads `job.world`, the world object of the last bot that ran
//! a unit: in the host every bot reads the one shared world store, so the claiming bot's view is the same world).
//!
//! Locks: the crew ledger, then the job's state (`crew`, `sup`), then a bot's world; never the other way (the unit runner releases the job's
//! state before it touches the ledger).

use super::cells::{Abs, Counts};
use super::gate::{self, Crew};
use super::plan::{self, needs_of, Plan};
use super::posts::{self, Units};
use super::run::{self, ok_of, travel, view};
use super::trips::{self, RestockOpts};
use super::{K, P3};
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::exec::Io;
use crate::skills::runner::j;
use crate::skills::world::Wv;
use crate::skills::Rules;
use crate::work::bot::env::BotEnv;
use crate::work::bot::worker::{self, Check, Claim, FailInfo, Job, Ledger, Unit};
use crate::work::jobs::crew::{self, LedgerView, Pos, RegionHooks, RegionSpec};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// The crew ledger of a build (meta: the region's JSON).
pub type CrewLedger = crew::Ledger<Json>;
/// Where the other bots stand, as the unit reads it.
pub type Others = Arc<dyn Fn() -> Vec<[f64; 3]> + Send + Sync>;
/// A clock (ms): the bots' wall clock.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

pub fn lk<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `plan.supplyMem` (item -> containers it was taken from) and `plan.wanted` (item -> when somebody lacked it).
#[derive(Default)]
pub struct SupplyMem {
    pub mem: HashMap<String, HashSet<P3>>,
    pub wanted: Counts,
}

/// The claiming bot (set by [`BotLedger::claim`] around the ledger's claim): the hooks read its world and its clock.
#[derive(Clone)]
pub struct GateCtx {
    pub io: Arc<Io>,
    pub rules: Arc<Rules>,
    pub now: f64,
}

/// The job's state the bots and the hooks share (the JS `plan` and `job` objects).
pub struct Core {
    pub plan: Plan,
    pub crew: Mutex<Crew>,
    pub sup: Mutex<SupplyMem>,
    pub ctx: Mutex<Option<GateCtx>>,
    /// `bot.__tempTry` per bot
    pub temp_try: Mutex<HashMap<String, f64>>,
    /// `bot.__bedsOwn === plan` per bot
    pub beds_own: Mutex<HashSet<String>>,
    /// the tidy's ground (unit b2tidy, [`plan::tidy_ground`]): what stood round the box before the crew's first unit
    pub ground: Mutex<Option<HashSet<P3>>>,
    pub clock: Clock,
    /// `env.others()` as a replay answers it (the recorded calls); None: the env's
    pub others: Option<Others>,
    trace: bool,
    t0: f64,
}

impl Core {
    /// The job's state as a replay starts it (the unit L4: the recorded crew and supply memory, no clock of its own, no trace).
    pub fn replay(
        plan: Plan,
        crew: Crew,
        sup: SupplyMem,
        temp_try: HashMap<String, f64>,
        beds_own: HashSet<String>,
        others: Option<Others>,
    ) -> Core {
        Core {
            plan,
            crew: Mutex::new(crew),
            sup: Mutex::new(sup),
            ctx: Mutex::new(None),
            temp_try: Mutex::new(temp_try),
            beds_own: Mutex::new(beds_own),
            ground: Mutex::new(None),
            clock: Arc::new(|| 0.0),
            others,
            trace: false,
            t0: 0.0,
        }
    }
    /// A `BUILD_TRACE` line (the JS `console.log('[build] ...')`), on stderr.
    pub fn trace(&self, env: &BotEnv, m: &str) {
        if self.trace {
            eprintln!("[build] {:.0}s {m}", (env.now() - self.t0) / 1000.0);
        }
    }
}

/// One build job (the JS `job`): its state and its crew ledger.
pub struct Shared {
    pub core: Arc<Core>,
    pub ledger: Arc<Mutex<CrewLedger>>,
}

/// The ledger's unit states and bots as the builder's gate and posts read them.
struct LvUnits<'a, 'b>(&'a LedgerView<'b>);
impl Units for LvUnits<'_, '_> {
    fn state(&self, u: usize) -> u8 {
        self.0.state.get(u).copied().unwrap_or(0)
    }
    fn attempts(&self, u: usize) -> u32 {
        self.0.attempts.get(u).map_or(0, |&a| u32::from(a))
    }
    fn bot(&self, id: &str) -> Option<(bool, f64)> {
        self.0.bot(id).map(|b| (b.alive, b.left_at))
    }
}

/// A copy of what [`Units`] reads, taken under the ledger's lock (idle, the views).
pub struct UnitsSnap {
    pub state: Vec<u8>,
    pub attempts: Vec<u8>,
    pub bots: Vec<(String, bool, f64)>,
}
impl Units for UnitsSnap {
    fn state(&self, u: usize) -> u8 {
        self.state.get(u).copied().unwrap_or(0)
    }
    fn attempts(&self, u: usize) -> u32 {
        self.attempts.get(u).map_or(0, |&a| u32::from(a))
    }
    fn bot(&self, id: &str) -> Option<(bool, f64)> {
        self.bots.iter().find(|b| b.0 == id).map(|b| (b.1, b.2))
    }
}
impl UnitsSnap {
    pub fn of(l: &CrewLedger) -> UnitsSnap {
        let r = l.regions.get(&"b0".to_string());
        UnitsSnap {
            state: r.map(|r| r.state.clone()).unwrap_or_default(),
            attempts: r.map(|r| r.attempts.clone()).unwrap_or_default(),
            bots: l
                .bots
                .iter()
                .map(|b| (b.id.clone(), b.alive, b.left_at))
                .collect(),
        }
    }
}

/// build.js's region hooks: `gate: (u, bot, pos) => R.gateOf(plan, job, u, bot, pos)`, `pick: (cands, o) => R.pickNear(plan, job, cands, o)`.
struct Hooks {
    core: Arc<Core>,
}
impl Hooks {
    fn now(&self) -> (Option<GateCtx>, f64) {
        let c = lk(&self.core.ctx).clone();
        let now = c.as_ref().map_or_else(|| (self.core.clock)(), |c| c.now);
        (c, now)
    }
}
impl RegionHooks for Hooks {
    fn gate_in(&mut self, u: usize, bot: &str, pos: Pos, l: &LedgerView<'_>) -> bool {
        let (ctx, now) = self.now();
        let units = LvUnits(l);
        let plan = &self.core.plan;
        let mut crew = lk(&self.core.crew);
        match ctx.filter(|_| crew.world_of.is_some()) {
            Some(c) => {
                let b = c.io.bot();
                let mut w = Wv::of(&b, &c.rules);
                gate::gate_of(
                    plan,
                    &mut crew,
                    &units,
                    u,
                    Some(bot),
                    Some([pos.x, pos.z]),
                    Some(&mut w),
                    now,
                )
            }
            None => gate::gate_of(
                plan,
                &mut crew,
                &units,
                u,
                Some(bot),
                Some([pos.x, pos.z]),
                None,
                now,
            ),
        }
    }
    fn pick_in(
        &mut self,
        cands: Vec<usize>,
        pos: Pos,
        bot: &str,
        l: &LedgerView<'_>,
    ) -> Vec<usize> {
        let (_, now) = self.now();
        let units = LvUnits(l);
        let mut crew = lk(&self.core.crew);
        posts::order(
            &self.core.plan,
            &mut crew.posts,
            &units,
            &cands,
            [pos.x, pos.z],
            bot,
            now,
        )
    }
}

/// `createBuildJob(cells, origin, ledgerOpts, planOpts)`. `ledger`: the service's options over build.js's `{holdMs: 2000, noShun: true}`.
pub fn create_build_job(
    cells: &[Abs],
    origin: P3,
    ledger: crew::Opts,
    po: &plan::Opts,
    clock: Clock,
) -> Result<Arc<Shared>, String> {
    let plan = plan::plan_build(cells, origin, po)?;
    let now = clock();
    let crew = Crew {
        late_ok: Some(false),
        last_progress: now,
        ..Crew::default()
    };
    let rows = plan.units.len();
    let b = plan.bx;
    let anchor = Pos {
        x: f64::from(b[0] + b[1]) / 2.0,
        z: f64::from(b[2] + b[3]) / 2.0,
    };
    let meta = j::o(vec![
        ("tile", j::s("b0")),
        ("minY", j::i(plan.min_y.into())),
    ]);
    let core = Arc::new(Core {
        plan,
        crew: Mutex::new(crew),
        sup: Mutex::new(SupplyMem::default()),
        ctx: Mutex::new(None),
        temp_try: Mutex::new(HashMap::new()),
        beds_own: Mutex::new(HashSet::new()),
        ground: Mutex::new(None),
        clock,
        others: None,
        trace: std::env::var("BUILD_TRACE").is_ok_and(|v| !v.is_empty()),
        t0: now,
    });
    let mut l = CrewLedger::new(ledger);
    if rows > 0 {
        let mut sp = RegionSpec::<Json>::new("b0", anchor, 1, rows);
        sp.meta = meta;
        sp.hooks = Some(Box::new(Hooks { core: core.clone() }));
        l.add_region(sp)?;
    }
    Ok(Arc::new(Shared {
        core,
        ledger: Arc::new(Mutex::new(l)),
    }))
}

/// build.js's ledger options (`{holdMs: 2000, noShun: true, ...ledgerOpts}`; the service passes `leaseMs: 45000`, a rebuilt job also
/// `maxAttempts: 6`).
pub fn ledger_opts(lease_ms: f64, max_attempts: Option<f64>) -> crew::Opts {
    crew::Opts {
        hold_ms: 2000.0,
        no_shun: true,
        lease_ms,
        max_attempts: max_attempts.unwrap_or(crew::Opts::default().max_attempts),
        ..crew::Opts::default()
    }
}

impl Shared {
    /// A bot's worker job over this build.
    pub fn worker(self: &Arc<Self>, io: Arc<Io>, rules: Arc<Rules>) -> BuildWorker {
        BuildWorker {
            sh: self.clone(),
            ledger: Arc::new(Mutex::new(BotLedger {
                inner: self.ledger.clone(),
                core: self.core.clone(),
                io,
                rules,
            })),
        }
    }

    /// `job.diff(w)`: the plan cells the world does not hold right.
    pub fn diff(&self, w: &mut dyn super::View) -> Vec<usize> {
        plan::diff_build(&self.core.plan, w)
    }

    /// `job.sweep(env, now)`: the final look when every unit is settled (see build.js).
    pub async fn sweep(&self, env: &mut BotEnv, now: f64) -> Json {
        let plan = &self.core.plan;
        let gave_up = {
            let mut c = lk(&self.core.crew);
            if now - c.audit_at < 8000.0 {
                return j::o(vec![("busy", j::b(true))]);
            }
            c.audit_at = now;
            c.audit_gave_up
        };
        let mut missing = if gave_up {
            Vec::new()
        } else {
            view(env, |w| plan::diff_build(plan, w))
        };
        {
            let mut c = lk(&self.core.crew);
            if !c.audit_gave_up {
                if c.audit_best.is_none_or(|b| missing.len() < b) {
                    c.audit_best = Some(missing.len());
                    c.audit_stale = 0;
                } else {
                    c.audit_stale += 1;
                }
                if c.audit_round >= 30 || c.audit_stale >= 4 {
                    c.audit_gave_up = true;
                    missing.clear();
                }
            }
        }
        if missing.is_empty() {
            let go = {
                let mut c = lk(&self.core.crew);
                if c.tidy_rounds < 20 {
                    c.tidy_rounds += 1;
                    Some(c.tidy_rounds)
                } else {
                    None
                }
            };
            if let Some(round) = go {
                let p = env.io.bot().act.body.entity.pos;
                let mut ex = view(env, |w| plan::extras_of(plan, w));
                let all = ex.len();
                ex = plan::tidy_extras(plan, lk(&self.core.ground).as_ref(), ex);
                if ex.len() < all {
                    self.core.trace(
                        env,
                        &format!(
                            "tidy: {} of {all} extras were there before the build: left alone",
                            all - ex.len()
                        ),
                    );
                }
                let d = |c: &(P3, String)| {
                    crate::work::js::hypot(f64::from(c.0[0]) - p[0], f64::from(c.0[2]) - p[2])
                };
                ex.sort_by(|a, b| d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal));
                let mut done = 0;
                for (c, _) in ex.iter().take(40) {
                    if env.cancel.is_set() {
                        break;
                    }
                    let t = travel(env, *c, 3.0, 12, 3, 3000.0, None, false).await;
                    if !ok_of(&t) {
                        continue;
                    }
                    let a = j::o(vec![
                        ("x", j::i(c[0].into())),
                        ("y", j::i(c[1].into())),
                        ("z", j::i(c[2].into())),
                        ("collect", j::b(false)),
                        ("blind", j::b(true)),
                    ]);
                    let mut m = run::exec(env, "mine", a, 300).await;
                    if !ok_of(&m) {
                        let a = j::o(vec![
                            ("x", j::i(c[0].into())),
                            ("y", j::i(c[1].into())),
                            ("z", j::i(c[2].into())),
                            ("collect", j::b(false)),
                        ]);
                        m = run::exec(env, "mine", a, 300).await;
                    }
                    if ok_of(&m) {
                        done += 1;
                    }
                }
                self.core.trace(
                    env,
                    &format!(
                        "tidy round {round}: {} left behind, {done} taken away",
                        ex.len()
                    ),
                );
                if done > 0 {
                    let ar = lk(&self.core.crew).audit_round;
                    return j::o(vec![
                        ("region", j::s("b0")),
                        ("round", j::i(ar.into())),
                        ("checked", j::i(plan.count as i64)),
                        ("reopened", j::i(0)),
                        ("gaveUp", j::i(0)),
                        ("tidy", j::i(done)),
                    ]);
                }
            }
            return j::o(vec![]);
        }
        let mut units: Vec<usize> = Vec::new();
        for &i in &missing {
            if let Some(&u) = plan.unit_of.get(&plan.cells[i].k) {
                if !units.contains(&u) {
                    units.push(u);
                }
            }
        }
        let mut reopened = 0;
        {
            let mut l = lk(&self.ledger);
            for u in units {
                if l.requeue_unit("b0", u, now, 0.0) {
                    reopened += 1;
                }
            }
        }
        let round = {
            let mut c = lk(&self.core.crew);
            c.audit_round += 1;
            c.audit_round
        };
        if reopened == 0 {
            return j::o(vec![]);
        }
        let c0 = &plan.cells[missing[0]];
        j::o(vec![
            ("region", j::s("b0")),
            ("round", j::i(round.into())),
            ("checked", j::i(plan.count as i64)),
            ("reopened", j::i(reopened)),
            ("gaveUp", j::i(0)),
            (
                "first",
                j::o(vec![
                    ("block", j::s(&c0.block)),
                    ("x", j::i(c0.p[0].into())),
                    ("y", j::i(c0.p[1].into())),
                    ("z", j::i(c0.p[2].into())),
                ]),
            ),
        ])
    }

    /// Takes the tidy's ground once, before the crew's first unit (unit b2tidy): skipped while the box's middle is not loaded.
    pub fn note_ground(&self, env: &BotEnv) {
        if lk(&self.core.ground).is_some() {
            return;
        }
        let plan = &self.core.plan;
        let b = plan.bx;
        let g = view(env, |w| {
            if super::View::kind(w, (b[0] + b[1]) / 2, plan.ground_top, (b[2] + b[3]) / 2)
                == K::Unknown
            {
                return None;
            }
            Some(plan::tidy_ground(plan, w))
        });
        if let Some(g) = g {
            let mut c = lk(&self.core.ground);
            if c.is_none() {
                self.core.trace(
                    env,
                    &format!("tidy ground: {} cells round the box", g.len()),
                );
                *c = Some(g);
            }
        }
    }

    /// `job.idle(env, id, now)`: a bot with an area and nothing to claim fills its pack with the materials of its area's first open units
    /// (at most once every two minutes).
    pub async fn idle(&self, env: &mut BotEnv, id: &str, now: f64) {
        if env.sites.is_none() {
            return;
        }
        self.note_ground(env);
        let plan = &self.core.plan;
        let snap = UnitsSnap::of(&lk(&self.ledger));
        let p = env.io.bot().act.body.entity.pos;
        let u = {
            let mut c = lk(&self.core.crew);
            let z = posts::post_of(plan, &mut c.posts, &snap, id, Some([p[0], p[2]]), now);
            if z < 0 || now - c.posts.fetched.get(id).copied().unwrap_or(0.0) < 120000.0 {
                return;
            }
            let [a, b] = plan.zone_units[z as usize];
            let mut u = a;
            while u < b && matches!(snap.state(u), 2 | 3) {
                u += 1;
            }
            if u >= b {
                return;
            }
            c.posts.fetched.insert(id.to_string(), now);
            u
        };
        let tw = trips::temp_wish(&self.core, env);
        let mut want = view(env, |w| needs_of(plan.unit_cells(u), Some(w)));
        if let Some((it, n)) = &tw {
            super::cells::cset(&mut want, it, *n);
        }
        let need = trips::batch_for(&self.core, env, u, &want);
        let rs = trips::restock(
            &self.core,
            env,
            &need,
            RestockOpts {
                trigger: Some(need.clone()),
                soft: tw.iter().map(|t| t.0.clone()).collect(),
                topup: false,
                reserve: 3.0,
                ..RestockOpts::default()
            },
        )
        .await;
        self.core.trace(
            env,
            &format!(
                "{id} idle fetch: {} trips={} items={}",
                if ok_of(&rs) { "ok" } else { "short" },
                rs.get("trips").num().unwrap_or(0.0),
                need.len()
            ),
        );
    }

    /// The units' states (pending, leased, done, stuck) and the cells right in the world (`diff` over the given view).
    pub fn progress(&self) -> UnitsSnap {
        UnitsSnap::of(&lk(&self.ledger))
    }
}

/// The ledger as one bot's worker sees it: the build's crew ledger, with the claiming bot handed to the hooks.
pub struct BotLedger {
    inner: Arc<Mutex<CrewLedger>>,
    core: Arc<Core>,
    io: Arc<Io>,
    rules: Arc<Rules>,
}
impl Ledger for BotLedger {
    fn join(&mut self, id: &str) {
        Ledger::join(&mut *lk(&self.inner), id)
    }
    fn leave(&mut self, id: &str, now: f64) {
        Ledger::leave(&mut *lk(&self.inner), id, now)
    }
    fn heartbeat(&mut self, id: &str, now: f64) {
        Ledger::heartbeat(&mut *lk(&self.inner), id, now)
    }
    fn lease_ms(&self) -> f64 {
        Ledger::lease_ms(&*lk(&self.inner))
    }
    fn claim(&mut self, id: &str, pos: [f64; 2], now: f64, batch: f64) -> Option<Claim> {
        *lk(&self.core.ctx) = Some(GateCtx {
            io: self.io.clone(),
            rules: self.rules.clone(),
            now,
        });
        let c = Ledger::claim(&mut *lk(&self.inner), id, pos, now, batch);
        *lk(&self.core.ctx) = None;
        c
    }
    fn gate(&self) -> bool {
        Ledger::gate(&*lk(&self.inner))
    }
    fn need_check(&mut self, id: &str, now: f64) -> Option<Check> {
        Ledger::need_check(&mut *lk(&self.inner), id, now)
    }
    fn check_done(&mut self, id: &str, region: &Json, layer: i64, now: f64, ok: bool) {
        Ledger::check_done(&mut *lk(&self.inner), id, region, layer, now, ok)
    }
    fn finished(&self) -> bool {
        Ledger::finished(&*lk(&self.inner))
    }
    fn leased(&self) -> usize {
        Ledger::leased(&*lk(&self.inner))
    }
    fn check_busy(&self, now: f64) -> bool {
        Ledger::check_busy(&*lk(&self.inner), now)
    }
    fn take_in_way(&mut self, id: &str, now: f64) -> Option<Json> {
        Ledger::take_in_way(&mut *lk(&self.inner), id, now)
    }
    fn release(&mut self, id: &str, region: &Json, unit: i64, now: f64, hold_ms: f64) {
        Ledger::release(&mut *lk(&self.inner), id, region, unit, now, hold_ms)
    }
    fn done(&mut self, id: &str, region: &Json, unit: i64, now: f64) {
        Ledger::done(&mut *lk(&self.inner), id, region, unit, now)
    }
    fn fail(
        &mut self,
        id: &str,
        region: &Json,
        unit: i64,
        reason: &str,
        now: f64,
        detail: &Json,
    ) -> FailInfo {
        Ledger::fail(&mut *lk(&self.inner), id, region, unit, reason, now, detail)
    }
    fn forfeit(&mut self, id: &str, now: f64) -> bool {
        Ledger::forfeit(&mut *lk(&self.inner), id, now)
    }
}

/// One bot's worker job over a build (the JS `job` object the worker loop calls).
pub struct BuildWorker {
    pub sh: Arc<Shared>,
    ledger: Arc<Mutex<BotLedger>>,
}

impl Job for BuildWorker {
    fn ledger(&self) -> Arc<Mutex<dyn Ledger>> {
        self.ledger.clone()
    }
    fn run_unit<'a>(
        &'a mut self,
        _region: &'a Json,
        u: &'a Unit,
        env: &'a mut BotEnv,
    ) -> Step<'a, Json> {
        let sh = self.sh.clone();
        Box::pin(async move {
            let n = usize::try_from(u.unit).unwrap_or(usize::MAX);
            sh.note_ground(env);
            run::run_unit(&sh, n, env).await
        })
    }
    fn cleanup<'a>(&'a mut self, env: &'a mut BotEnv) -> Option<Step<'a, ()>> {
        Some(Box::pin(async move {
            env.pack.reserve = Vec::new();
        }))
    }
    fn sweep<'a>(&'a mut self, env: &'a mut BotEnv, now: f64) -> Option<Step<'a, Json>> {
        let sh = self.sh.clone();
        Some(Box::pin(async move { sh.sweep(env, now).await }))
    }
    fn idle<'a>(&'a mut self, env: &'a mut BotEnv, id: &'a str, now: f64) -> Option<Step<'a, ()>> {
        let sh = self.sh.clone();
        Some(Box::pin(async move { sh.idle(env, id, now).await }))
    }
}

/// worker.rs's heartbeat of a build worker (the ledger's lease is 45 s, the unit budget 150 s).
pub fn heart(w: &BuildWorker, id: &str) -> (worker::Heart, Arc<std::sync::atomic::AtomicBool>) {
    worker::heart_of(w, id)
}
