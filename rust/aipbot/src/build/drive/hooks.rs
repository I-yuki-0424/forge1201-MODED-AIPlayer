//! drive.js `rules(job, bot)`: the mover's rules for this job ([`DriveHooks`], the mover's [`MoverHooks`]), the mover as supply's and
//! pool's [`Walker`], and the job and the crew as the pool reads them ([`CrewJob`], [`JobView`], [`CrewBots`]).
//!
//! Lock order (drive.rs): the bot (its own), then the pool, then the job, then `ds`, then the leaves (item watch, snapshots, depot, locks).
//! The mover calls the hooks with its bot locked; the hooks lock the job.

use super::bot as B;
use super::{lk, Crew, Dx};
use crate::bot::Bot;
use crate::build::facts::{touches_shape, BotFacts, CrewRules, JobFacts, MoverFacts};
use crate::build::job::BuildJob;
use crate::build::ledger::Cell;
use crate::build::mover::plan::{
    Goal as MGoal, GoalCx, Kinds, LavaCache, MView, MkWorld, PathNode, ViewMemo,
};
use crate::build::mover::{
    bot_world, DigTool, GotoOpts as MGotoOpts, Mover, MoverHooks, MoverRef, Snap, Way,
};
use crate::build::place;
use crate::build::pool::{BotSnap, PoolBots, PoolJob};
use crate::build::supply::{self, GotoOpts, Stack, View, WalkView, Walked, Walker};
use crate::build::task::Task;
use crate::nav::env::Step;
use crate::skills::planner::table_rc;
use crate::work::ordmap::Counts;
use aipcore::crew::rule;
use aipcore::world::{NoRules, Rules, World};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

/// The mover's rules for one bot of the crew.
#[derive(Clone)]
pub struct DriveHooks {
    pub crew: Arc<Crew>,
    pub name: String,
    /// the bot's hands (their taps are the ones the drive's pump feeds)
    pub hands: supply::Hands,
}

/// A boxed world as a world.
pub struct Bw<'a>(pub Box<dyn World + 'a>);
impl World for Bw<'_> {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.0.state(x, y, z)
    }
}

/// The rules' world reader over the bot.
pub struct Mk<'b>(pub &'b Bot);
impl MkWorld for Mk<'_> {
    fn mk(&self) -> Box<dyn World + '_> {
        bot_world(self.0)
    }
}

/// `CrewRules` of one bot over the job's facts, handed to `f`.
pub fn with_crew_rules<T>(
    bot: &Bot,
    job: &BuildJob,
    name: &str,
    mover: &MoverFacts,
    mine: &HashSet<Cell>,
    now: f64,
    f: impl FnOnce(&mut CrewRules<'_, Bw<'_>, NoRules>) -> T,
) -> T {
    let crew = B::crew_at(bot, &|n| job.bots.has(&n.to_string()));
    let items = B::items(bot);
    with_crew_rules_on(bot, &job.f, &crew, &items, name, mover, mine, now, f)
}

/// `with_crew_rules` over a copy of the facts, the crew's positions and the pack (a search's snapshot: no job, no lock).
#[allow(clippy::too_many_arguments)]
pub fn with_crew_rules_on<T>(
    bot: &Bot,
    jf: &JobFacts,
    crew: &[[f64; 3]],
    items: &[(String, f64)],
    name: &str,
    mover: &MoverFacts,
    mine: &HashSet<Cell>,
    now: f64,
    f: impl FnOnce(&mut CrewRules<'_, Bw<'_>, NoRules>) -> T,
) -> T {
    let w = Bw(bot_world(bot));
    let mut r = CrewRules::new(
        jf,
        BotFacts {
            name,
            pos: B::pos(bot),
            crew,
            items,
            mine,
            now,
        },
        mover,
        &bot.kit.reg,
        w,
        NoRules,
    );
    f(&mut r)
}

/// What one search of a bot reads of the job, copied when the search starts ([`MoverHooks::snapshot`]).
struct RulesSnap {
    facts: JobFacts,
    crew: Vec<[f64; 3]>,
    items: Vec<(String, f64)>,
}

/// The rule kinds of drive.js `rules` plus the Mover's (planRust's mask without the planner's own).
pub fn crew_mask() -> u32 {
    CrewRules::<Bw<'_>, NoRules>::mask(0)
}

/// A move.js `View` over the job's facts (the claim's: `new View(bot, moverRules.get(name))`), `f` gets it.
#[allow(clippy::too_many_arguments)]
pub fn with_job_view<T>(
    bot: &Bot,
    jf: &JobFacts,
    members: &dyn Fn(&str) -> bool,
    name: &str,
    mover: &MoverFacts,
    mine: &HashSet<Cell>,
    lava: &mut LavaCache,
    memo: &mut ViewMemo,
    now: f64,
    f: impl FnOnce(&mut MView<'_>) -> T,
) -> T {
    let crew = B::crew_at(bot, members);
    let items = B::items(bot);
    let pack = crate::build::mover::pack_of(bot);
    let w = Bw(bot_world(bot));
    let mut r = CrewRules::new(
        jf,
        BotFacts {
            name,
            pos: B::pos(bot),
            crew: &crew,
            items: &items,
            mine,
            now,
        },
        mover,
        &bot.kit.reg,
        w,
        NoRules,
    );
    let mk = Mk(bot);
    let t = table_rc(bot);
    let mask = crew_mask();
    let mut k = Kinds {
        job: &mut r,
        mk: &mk,
        reg: &bot.kit.reg,
        t: t.clone(),
        mask,
        tools: &pack,
        lava,
        now,
        goal: None,
    };
    let mut v = MView::new(&mut k, &mk, &bot.kit.reg, t, mask, memo);
    f(&mut v)
}

/// `new View(bot, {canDig: () => false})` (pickBoxSpot's): no job rule but canDig, which says no.
pub fn with_plain_view<T>(
    bot: &Bot,
    memo: &mut ViewMemo,
    f: impl FnOnce(&mut MView<'_>) -> T,
) -> T {
    struct NoDig;
    impl Rules for NoDig {
        // canDig says no; the view has no other job rule
        fn rule(&mut self, _k: u32, _: i32, _: i32, _: i32) -> f64 {
            0.0
        }
    }
    let mut nd = NoDig;
    let pack = crate::build::mover::pack_of(bot);
    let mk = Mk(bot);
    let t = table_rc(bot);
    let mut lava = LavaCache::default();
    let now = bot.act.at.wall;
    let mut k = Kinds {
        job: &mut nd,
        mk: &mk,
        reg: &bot.kit.reg,
        t: t.clone(),
        mask: 1 << rule::CAN_DIG,
        tools: &pack,
        lava: &mut lava,
        now,
        goal: None,
    };
    let mut v = MView::new(&mut k, &mk, &bot.kit.reg, t, 1 << rule::CAN_DIG, memo);
    f(&mut v)
}

impl DriveHooks {
    fn job(&self) -> std::sync::MutexGuard<'_, BuildJob> {
        self.crew.job()
    }
    /// `rules.temp()`: the temporary kind it carries most of (a tie: the job's temporary item).
    pub fn temp_of(&self, bot: &Bot, job: &BuildJob) -> Option<String> {
        let kinds = self.crew.temp_kinds();
        let mut n: Counts = Counts::new();
        for (_, i) in bot.inv.inventory.items() {
            let nm = i.name.to_string();
            if kinds.contains(&nm) && !self.crew.builds_with(&nm) {
                crate::work::ordmap::bump(&mut n, &nm, f64::from(i.count));
            }
        }
        let mut best: Option<(String, f64)> = None;
        for (k, c) in &n {
            let take = match &best {
                None => true,
                Some((_, bc)) => *c > *bc || (*c == *bc && Some(k) == job.temp_item.as_ref()),
            };
            if take {
                best = Some((k.clone(), *c));
            }
        }
        best.map(|b| b.0)
    }
}

impl MoverHooks for DriveHooks {
    fn rules(&self, bot: &Bot, me: &MoverRef<'_>, f: &mut dyn FnMut(&mut dyn Rules)) {
        let depot = self.crew.depot_facts();
        let mut job = self.job();
        if job.f.depot != depot {
            job.f.depot = depot;
        }
        let now = self.now(bot);
        with_crew_rules(bot, &job, &self.name, me.facts, me.mine, now, |r| f(r));
    }
    /// The job's facts for one search, taken under the job's lock once (the depot, the crew and the pack outside it).
    fn snapshot(&self, bot: &Bot) -> Option<Snap> {
        let depot = self.crew.depot_facts();
        let items = B::items(bot);
        let (facts, members) = {
            let mut job = self.job();
            if job.f.depot != depot {
                job.f.depot = depot;
            }
            (
                job.f.for_search(),
                job.bots.keys().cloned().collect::<HashSet<String>>(),
            )
        };
        let crew = B::crew_at(bot, &|n| members.contains(n));
        Some(Arc::new(RulesSnap { facts, crew, items }))
    }
    fn rules_on(
        &self,
        bot: &Bot,
        me: &MoverRef<'_>,
        snap: &Snap,
        f: &mut dyn FnMut(&mut dyn Rules),
    ) {
        let Some(s) = snap.downcast_ref::<RulesSnap>() else {
            return self.rules(bot, me, f);
        };
        let now = self.now(bot);
        with_crew_rules_on(
            bot,
            &s.facts,
            &s.crew,
            &s.items,
            &self.name,
            me.facts,
            me.mine,
            now,
            |r| f(r),
        );
    }
    fn mask(&self) -> u32 {
        crew_mask()
    }
    fn temp(&self, bot: &Bot) -> Option<String> {
        let job = self.job();
        self.temp_of(bot, &job)
    }
    fn own_temp(&self, _bot: &Bot, c: Cell) -> Option<bool> {
        let job = self.job();
        Some(job.f.ledger.get(c).is_some_and(|m| *m.by == *self.name))
    }
    fn own_pillar(&self, _bot: &Bot, c: Cell) -> Option<bool> {
        let job = self.job();
        Some(
            job.f.ledger.get(c).is_some_and(|m| {
                *m.by == *self.name && &*m.how == "pillar" && m.released.is_none()
            }),
        )
    }
    fn is_temp(&self, _bot: &Bot, c: Cell) -> Option<bool> {
        Some(self.job().f.ledger.has(c))
    }
    fn may_dig(&self, bot: &Bot, c: Cell) -> Option<bool> {
        let job = self.job();
        let crew = B::crew_at(bot, &|n| job.bots.has(&n.to_string()));
        let now = self.now(bot);
        Some(
            !super::pure::under_crew(&crew, c.0, c.1, c.2)
                && !on_route_of_other(&job, &self.name, c, now),
        )
    }
    fn build_block(&self, bot: &Bot, c: Cell) -> Option<String> {
        let job = self.job();
        let it = crate::build::facts::own_block_item(&job.t, c.0, c.1, c.2)?;
        B::carries(bot, &it).then_some(it)
    }
    fn on_temp(&mut self, bot: &Bot, c: Cell, how: &str, item: &str) {
        let how = if how.is_empty() { "temp" } else { how };
        self.job().add_temp(c, how, &self.name, Some(item));
        let mut l = B::BotLook::new(bot);
        let sv = touches_shape(&mut |x, y, z| l.blk(x, y, z).map(|b| b.name), c.0, c.1, c.2);
        if let Some(sv) = sv {
            let mut ds = self.crew.ds();
            crate::work::ordmap::bump(&mut ds.ledger_shapes, sv, 1.0);
        }
    }
    fn on_untemp(&mut self, _bot: &Bot, c: Cell) {
        let mut job = self.job();
        job.drop_temp(c);
        job.inc("untemp");
    }
    fn on_dug(&mut self, _bot: &Bot, c: Cell, name: &str) {
        self.job().reopen(c, name);
    }
    fn on_temp_fail(&mut self, _bot: &Bot, c: Cell, why: &str) {
        self.job().f.ledger.fail(c, why);
    }
    fn on_route(&mut self, bot: &Bot, route: &[PathNode]) {
        let now = self.now(bot);
        let floors: HashSet<Cell> = route.iter().map(|c| (c.x, c.y - 1, c.z)).collect();
        self.job()
            .f
            .routes
            .insert(self.name.clone(), (floors, now + 30000.0));
    }
    fn on_route_done(&mut self, _bot: &Bot) {
        self.job().f.routes.remove(&self.name);
    }
    fn on_pillar(&mut self, bot: &Bot, s: &PathNode) {
        let now = self.now(bot);
        self.job()
            .f
            .columns
            .insert((s.x, s.z), (self.name.clone(), now + 20000.0));
    }
    fn has_between(&self) -> bool {
        self.crew.pool.is_some()
    }
    fn between<'a>(&'a mut self, io: &'a Arc<crate::skills::exec::Io>) -> Option<Step<'a, ()>> {
        let pool = self.crew.pool.clone()?;
        let crew = self.crew.clone();
        let name = self.name.clone();
        let io = io.clone();
        let h = self.hands.clone();
        Some(Box::pin(async move {
            let cj = CrewJob { crew: crew.clone() };
            let cb = CrewBots {
                crew: crew.clone(),
                me: name.clone(),
                io: Some(io.clone()),
            };
            let pc = crate::build::pool::Crew {
                job: &cj,
                bots: &cb,
                watch: Some(&crew.watch),
            };
            // (the giver's own mover is the one calling: pool.js reaches it through `this.movers`; here the hand-over runs without a
            // walk onto the giver's own spilled stacks)
            crate::build::pool::serve::<Mover<DriveHooks>>(&pool, &name, &h, None, &pc).await;
        }))
    }
    fn ways(
        &self,
        bot: &Bot,
        item: &str,
        c: [i32; 3],
        props: &[(String, String)],
        me: [i32; 3],
        sneak_always: bool,
    ) -> Option<Way> {
        let w = place::BotWorld::new(Bw(bot_world(bot)), &bot.kit.reg);
        let want = crate::build::state::St {
            name: item.to_string(),
            props: props.to_vec(),
        };
        let o = place::WaysOpts {
            max: 1,
            sneak_always,
            ..place::WaysOpts::default()
        };
        let r = place::ways(&w, c, &want, item, &[place::Station::at(me)], &o);
        r.first().map(way_of)
    }
    fn log(&mut self, line: &str) {
        self.crew.say(line);
    }
}

/// A place.js way as the mover's click.
pub fn way_of(w: &place::Way) -> Way {
    Way {
        n: w.n,
        face: w.face,
        hit: w.hit,
        sneak: w.sneak,
        aim: w.aim.map(|a| (a.yaw, a.pitch)),
    }
}

/// `onRouteOfOther(job, me, x, y, z)`
pub fn on_route_of_other(job: &BuildJob, me: &str, c: Cell, now: f64) -> bool {
    job.f
        .routes
        .iter()
        .any(|(n, (floors, until))| n != me && *until > now && floors.contains(&c))
}

/// The bot's hands for supply and pool.
pub fn hands_of(
    crew: &Arc<Crew>,
    name: &str,
    io: &Arc<crate::skills::exec::Io>,
    rules: Arc<crate::skills::options::Rules>,
) -> supply::Hands {
    let watch = crew.clone();
    let nm = name.to_string();
    let pool = crew.pool.clone();
    supply::Hands {
        io: io.clone(),
        rules,
        name: name.to_string(),
        pauses: crew.pauses.clone(),
        on_toss: Some(Arc::new(move |p| {
            // items.js: the toss is a hand-over when the bot is the giver of an open request
            let giver = pool.as_ref().is_some_and(|p| {
                lk(p).reqs.values().any(|r| {
                    let q = lk(r);
                    q.to == nm
                        && matches!(
                            q.state,
                            crate::build::pool::ReqState::Coming
                                | crate::build::pool::ReqState::Tossed
                        )
                })
            });
            lk(&watch.watch).tossed(&nm, p, if giver { "hand-over" } else { "drop" });
        })),
        taps: Some(Arc::new(std::sync::Mutex::new(supply::Taps::default()))),
    }
}

/// The job as the pool's async parts read it: locked per question.
pub struct CrewJob {
    pub crew: Arc<Crew>,
}
impl PoolJob for CrewJob {
    fn each_task(&self, f: &mut dyn FnMut(&Task)) {
        // (copied out first: `f` asks the job again through this view, and the job's lock is not re-entrant)
        let tasks: Vec<Task> = self
            .crew
            .job()
            .tasks
            .values()
            .map(|t| t.get().clone())
            .collect();
        for t in &tasks {
            f(t);
        }
    }
    fn parked(&self, k: &str) -> bool {
        self.crew.job().parked.has(&k.to_string())
    }
    fn no_stance(&self, k: &str) -> Option<f64> {
        self.crew.job().no_stance.get(&k.to_string()).copied()
    }
    fn claimed_by(&self, k: &str, name: &str) -> bool {
        self.crew
            .job()
            .claims
            .get(&k.to_string())
            .is_some_and(|n| n == name)
    }
    fn add_needs(&self, need: &mut Counts, tk: &Task) {
        self.crew.job().add_needs(need, tk, &|_| false);
    }
    fn last_ok(&self, name: &str) -> Option<f64> {
        self.crew.job().record(name).ok.last().copied()
    }
    fn builds_with(&self, it: &str) -> bool {
        self.crew.builds_with(it)
    }
    fn in_gate(&self, name: &str) -> bool {
        self.crew.ds().gate.inside.iter().any(|n| n == name)
    }
    fn log(&self, m: &str) {
        self.crew.say(m)
    }
}

/// The job as the pool's synchronous parts read it inside a claim (the job is locked by the caller).
pub struct JobView<'a> {
    pub job: RefCell<&'a mut BuildJob>,
    pub gate: Vec<String>,
    pub crew: &'a Crew,
}
impl PoolJob for JobView<'_> {
    fn each_task(&self, f: &mut dyn FnMut(&Task)) {
        let job = self.job.borrow();
        for t in job.tasks.values() {
            f(&t.get());
        }
    }
    fn parked(&self, k: &str) -> bool {
        self.job.borrow().parked.has(&k.to_string())
    }
    fn no_stance(&self, k: &str) -> Option<f64> {
        self.job.borrow().no_stance.get(&k.to_string()).copied()
    }
    fn claimed_by(&self, k: &str, name: &str) -> bool {
        self.job
            .borrow()
            .claims
            .get(&k.to_string())
            .is_some_and(|n| n == name)
    }
    fn add_needs(&self, need: &mut Counts, tk: &Task) {
        self.job.borrow().add_needs(need, tk, &|_| false);
    }
    fn last_ok(&self, name: &str) -> Option<f64> {
        self.job.borrow_mut().record(name).ok.last().copied()
    }
    fn builds_with(&self, it: &str) -> bool {
        self.crew.builds_with(it)
    }
    fn in_gate(&self, name: &str) -> bool {
        self.gate.iter().any(|n| n == name)
    }
    fn log(&self, m: &str) {
        self.crew.say(m)
    }
}

/// The crew's bots as the pool reads them: the others from their snapshots, this bot live (`io`; or `bot` when the caller holds it).
pub struct CrewBots {
    pub crew: Arc<Crew>,
    pub me: String,
    pub io: Option<Arc<crate::skills::exec::Io>>,
}
/// A bot's snapshot as the pool reads it.
pub fn snap_of(bot: &Bot) -> super::Snap {
    super::Snap {
        entity: B::has_entity(bot),
        pos: B::pos(bot),
        in_water: B::in_water(bot),
        feet: crate::build::mover::feet(bot),
        pack: supply::pack(bot),
        items: bot
            .inv
            .inventory
            .items()
            .into_iter()
            .map(|(_, i)| i.clone())
            .collect(),
    }
}
fn bot_snap(s: &super::Snap) -> Option<BotSnap> {
    s.entity.then(|| BotSnap {
        pos: s.pos,
        in_water: s.in_water,
        feet: s.feet,
        pack: s.pack.clone(),
    })
}
impl PoolBots for CrewBots {
    fn snap(&self, name: &str) -> Option<BotSnap> {
        if name == self.me {
            if let Some(io) = &self.io {
                return bot_snap(&snap_of(&io.bot()));
            }
        }
        lk(&self.crew.snaps)
            .get(&name.to_string())
            .and_then(bot_snap)
    }
}
/// The crew's bots for a synchronous pool question asked while the caller holds its own bot.
pub struct HeldBots<'a> {
    pub crew: &'a Crew,
    pub me: &'a str,
    pub bot: &'a Bot,
}
impl PoolBots for HeldBots<'_> {
    fn snap(&self, name: &str) -> Option<BotSnap> {
        if name == self.me {
            return bot_snap(&snap_of(self.bot));
        }
        lk(&self.crew.snaps)
            .get(&name.to_string())
            .and_then(bot_snap)
    }
}

/// A supply goal as the mover's goal.
pub fn mgoal(g: supply::Goal) -> Box<MGoal> {
    Box::new(move |_: &mut GoalCx<'_>, x, y, z| g(x, y, z))
}

/// A copy of the job's facts the rules read (the ledger's entries, tasks, claims, stations, columns, routes, depot, sites, anchor): a View
/// that outlives the job's lock (supply's and pool's `mv.view()`, read inside the searches' goals, where the job and the bot are locked).
pub fn facts_copy(job: &BuildJob, now: crate::build::ledger::Clock) -> JobFacts {
    let mut l = crate::build::ledger::TempLedger::new(now);
    l.map = job.f.ledger.map.clone();
    let mut f = JobFacts::new(job.f.t.clone(), l);
    f.tasks = job.f.tasks.clone();
    f.claims = job.f.claims.clone();
    f.bots = job.f.bots.clone();
    f.columns = job.f.columns.clone();
    f.routes = job.f.routes.clone();
    f.depot = job.f.depot.clone();
    f.sites = job.f.sites.clone();
    f.anchor_at = job.f.anchor_at;
    f.scaffold_cols = job.f.scaffold_cols.clone();
    f
}

struct SnapMk<'a> {
    world: &'a crate::world::World,
    bot: crate::world::BotId,
    overlay: &'a crate::act::overlay::Overlay,
}
impl MkWorld for SnapMk<'_> {
    fn mk(&self) -> Box<dyn World + '_> {
        Box::new(self.overlay.over(self.world.snapshot_for(self.bot)))
    }
}

/// move.js `View` as supply and pool read it: the bot's world (live, its predictions as they were) with the bot's mover rules over a copy
/// of the job's facts taken when the view was made; no lock is taken when it is read.
pub struct DView {
    world: Option<Arc<crate::world::World>>,
    bot: crate::world::BotId,
    overlay: crate::act::overlay::Overlay,
    reg: Arc<crate::data::Registry>,
    table: Arc<aipcore::table::Table>,
    jf: JobFacts,
    name: String,
    pos: [f64; 3],
    crew: Vec<[f64; 3]>,
    items: Vec<(String, f64)>,
    pack: Vec<(String, i32)>,
    mine: HashSet<Cell>,
    facts: MoverFacts,
    now: f64,
    memo: std::sync::Mutex<(ViewMemo, LavaCache)>,
}
impl DView {
    pub fn new(
        io: &Arc<crate::skills::exec::Io>,
        hooks: &DriveHooks,
        facts: MoverFacts,
        mine: HashSet<Cell>,
    ) -> DView {
        let bot = io.bot();
        let job = hooks.crew.job();
        let now = bot.act.at.wall;
        let mut jf = facts_copy(&job, job.now.clone());
        jf.depot = hooks.crew.depot_facts();
        DView {
            world: bot.session.world().cloned(),
            bot: bot.session.bot,
            overlay: bot.act.overlay.clone(),
            reg: bot.kit.reg.clone(),
            table: table_rc(&bot),
            jf,
            name: hooks.name.clone(),
            pos: B::pos(&bot),
            crew: B::crew_at(&bot, &|n| job.bots.has(&n.to_string())),
            items: B::items(&bot),
            pack: crate::build::mover::pack_of(&bot),
            mine,
            facts,
            now,
            memo: std::sync::Mutex::new((ViewMemo::default(), LavaCache::default())),
        }
    }
    fn with<T: Default>(&self, f: impl FnOnce(&mut MView<'_>) -> T) -> T {
        let Some(world) = &self.world else {
            return T::default();
        };
        let mk = SnapMk {
            world,
            bot: self.bot,
            overlay: &self.overlay,
        };
        let mut r = CrewRules::new(
            &self.jf,
            BotFacts {
                name: &self.name,
                pos: self.pos,
                crew: &self.crew,
                items: &self.items,
                mine: &self.mine,
                now: self.now,
            },
            &self.facts,
            &self.reg,
            Bw(mk.mk()),
            NoRules,
        );
        let mut g = lk(&self.memo);
        let (memo, lava) = &mut *g;
        let mask = crew_mask();
        let mut k = Kinds {
            job: &mut r,
            mk: &mk,
            reg: &self.reg,
            t: self.table.clone(),
            mask,
            tools: &self.pack,
            lava,
            now: self.now,
            goal: None,
        };
        let mut v = MView::new(&mut k, &mk, &self.reg, self.table.clone(), mask, memo);
        f(&mut v)
    }
}
impl WalkView for DView {
    fn free(&self, x: i32, y: i32, z: i32) -> bool {
        self.with(|v| v.free(x, y, z))
    }
    fn stands(&self, x: i32, y: i32, z: i32) -> bool {
        self.with(|v| v.stands(x, y, z))
    }
}

impl Walker for Mover<DriveHooks> {
    fn feet(&self) -> [i32; 3] {
        crate::build::mover::feet(&self.io.bot())
    }
    fn view(&mut self) -> View {
        let mine = self.mine.keys().copied().collect();
        Arc::new(DView::new(&self.io, &self.hooks, self.facts.clone(), mine))
    }
    fn goto<'a>(&'a mut self, to: [i32; 3], o: GotoOpts) -> Step<'a, Result<Walked, String>> {
        Box::pin(async move {
            let mut g = o.goal.map(mgoal);
            let cancel = match o.cancel {
                Some(cf) => {
                    let t = super::Tok {
                        c: Default::default(),
                        f: Arc::new(move |_| cf()),
                    };
                    lk(&self.hooks.crew_toks()).push(t.clone());
                    t.c
                }
                None => Default::default(),
            };
            let d = MGotoOpts::default();
            let r = self
                .goto(
                    to,
                    MGotoOpts {
                        goal: g.as_deref_mut(),
                        cancel,
                        tries: o.tries.unwrap_or(d.tries),
                        max_nodes: o.max_nodes.map_or(d.max_nodes, f64::from),
                        ..MGotoOpts::default()
                    },
                )
                .await;
            Ok(Walked {
                ok: r.ok,
                why: r.why,
            })
        })
    }
    fn can_reach_goal<'a>(
        &'a mut self,
        goal: supply::Goal,
        to: [i32; 3],
        max_nodes: u32,
        budget_ms: f64,
    ) -> Step<'a, Option<usize>> {
        Box::pin(async move {
            let mut g = mgoal(goal);
            self.can_reach_goal(&mut *g, to, f64::from(max_nodes), budget_ms)
                .await
        })
    }
    fn dig<'a>(&'a mut self, c: [i32; 3]) -> Step<'a, bool> {
        Box::pin(async move { self.dig(c, DigTool::Auto).await })
    }
    fn place_item<'a>(
        &'a mut self,
        name: &'a str,
        c: [i32; 3],
        facing: &'a str,
    ) -> Step<'a, Result<(), String>> {
        Box::pin(async move {
            let props = if facing.is_empty() {
                Vec::new()
            } else {
                vec![("facing".to_string(), facing.to_string())]
            };
            self.place_item(name, c, &props).await
        })
    }
}

impl DriveHooks {
    /// The bot's token registry (set by the drive when it starts; the hooks reach it through the crew's table of drives).
    pub fn crew_toks(&self) -> super::Toks {
        lk(&self.crew.ds)
            .toks
            .get(&self.name)
            .cloned()
            .unwrap_or_default()
    }
}

/// `mv.view()` of the drive: a View of this moment with the job's rules, as a closure's argument.
pub fn view_of<T>(mv: &mut Mover<DriveHooks>, f: impl FnOnce(&mut MView<'_>) -> T) -> T {
    let mut memo = ViewMemo::default();
    mv.with_view(&mut memo, f)
}

/// The drive's context's own pack snapshot (`SUP.carried(bot)`).
pub fn carried(dx: &Dx) -> Counts {
    dx.hands.carried()
}

/// `SUP.freeSlots(bot)`
pub fn free_slots(dx: &Dx) -> f64 {
    dx.hands.free_slots()
}

/// The pack's stacks.
pub fn pack(dx: &Dx) -> Vec<Stack> {
    dx.hands.pack()
}
