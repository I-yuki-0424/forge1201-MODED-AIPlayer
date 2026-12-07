//! src/nav/plan.js: the glue around the one movement planner. The search itself (`searchSteps`: moves, costs, the heap, the slices) is
//! aipcore::nav, the exact port the JS runs (src/nav/rust.js); here: the view of the world it reads (plan.js `view`, `nodeKindOf`), the
//! rules it asks (the pack's dig cost by block name, protected cells, the structure, own temporary blocks, other bots' scaffolding), the
//! goals (`cellGoal`, `surfaceGoal`) with their JS predicates for the walker, `seesSky` / `skyLevel`, and `planAsync` (on foot first, then
//! every move). The search reads the bot's own view of the world store (`snapshot_for(bot)` with its predictions) directly.
//!
//! Slices: the JS gives the event loop back every `slice` expansions and the next slice reads the world as the packets in between left it.
//! [`NavRun`] runs one slice at a time with the search parked in between (the walker hands each slice the bot's world as it is then);
//! [`plan`] runs every slice on one reading and counts them ([`Plan::yields`]): the replay of recordings without the slice boundaries.
//! docs/proposed/bot-rust/nav-experts.md, "Sliced searches".

use crate::bot::Bot;
use crate::skills::options::Rules;
use crate::skills::world::{climbable, passable, swimmable, Wv, K};
use aipcore::flags::{NAV_FALLING, NAV_NOSKY};
use aipcore::jsmath::hypot;
use aipcore::nav::{
    Found, Goal as CoreGoal, Opts, Search, Start, NK, R_AVOID, R_DIG, R_KEEP, R_PROTECTED, R_TEMP,
};
use aipcore::table::Table;
use std::cell::RefCell;
use std::sync::Arc;

pub const PILLAR: f64 = 10.0;
pub const BRIDGE: f64 = 12.0;
pub const DESCEND: f64 = 5.0;
pub const MAX_DROP: i32 = 3;
pub use aipcore::nav::{PathNode, M};

/// plan.js FLUIDS
fn fluid(k: K) -> bool {
    matches!(k, K::Water | K::Liquid | K::Danger)
}

thread_local! {
    static TABLES: RefCell<Vec<(usize, Arc<Table>)>> = const { RefCell::new(Vec::new()) };
}

/// The bot's table as aipcore's searches share it (one Arc per thread and kit).
pub fn table_rc(bot: &Bot) -> Arc<Table> {
    let k = std::sync::Arc::as_ptr(&bot.kit) as usize;
    TABLES.with(|t| {
        let mut t = t.borrow_mut();
        if let Some((_, r)) = t.iter().find(|(kk, _)| *kk == k) {
            return r.clone();
        }
        let r = Arc::new(bot.kit.table.clone());
        t.push((k, r.clone()));
        r
    })
}

/// plan.js `FALLING` (the table's bit, computed from the same name list)
pub fn is_falling(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    w.sid(x, y, z).is_some_and(|s| w.table.has(s, NAV_FALLING))
}

/// plan.js `solid(V, x, y, z)`: a solid block that is not another bot's scaffolding.
pub fn solid(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    w.kind_at(x, y, z) == K::Solid && !w.avoid_floor(x, y, z)
}

/// plan.js `nodeKindOf(V, x, y, z, placed)` over `view(w)`.
pub fn node_kind_of(w: &mut Wv, x: i32, y: i32, z: i32, placed: bool) -> Option<NK> {
    let k = w.kind_at(x, y, z);
    let h = w.kind_at(x, y + 1, z);
    if passable(k) && passable(h) && (placed || solid(w, x, y - 1, z)) {
        return Some(NK::Stand);
    }
    if swimmable_raw(w, x, y, z) {
        return Some(NK::Swim);
    }
    if climbable(w, x, y, z) {
        return Some(NK::Climb);
    }
    None
}

/// world.js `swimmable({kindAt: V.kind})` (the view's kinds; no avoid rule involved)
fn swimmable_raw(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    swimmable(w, x, y, z)
}

/// The pack's dig cost by block name (go.js `digCostFor`), memoised: None = never.
pub type DigCost<'a> = &'a mut dyn FnMut(&str) -> Option<f64>;

/// plan.js `view(w, {dig, protectedCell}).digCost(x, y, z)`: the cost of breaking the block so that the body passes, or None.
pub fn dig_cost(
    w: &mut Wv,
    dig: &mut dyn FnMut(&str) -> Option<f64>,
    protected: &mut dyn FnMut(i32, i32, i32) -> bool,
    x: i32,
    y: i32,
    z: i32,
) -> Option<f64> {
    let k = w.kind_at(x, y, z);
    if k != K::Solid && k != K::Partial {
        return None;
    }
    if protected(x, y, z) {
        return None;
    }
    let name = w.name_at(x, y, z).unwrap_or("");
    let c = dig(name)?;
    for [dx, dy, dz] in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, 0, 1], [0, 0, -1]] {
        let kk = w.kind_at(x + dx, y + dy, z + dz);
        if fluid(kk) || kk == K::Unknown {
            return None;
        }
    }
    Some(3.0 + c + if is_falling(w, x, y + 1, z) { 4.0 } else { 0.0 })
}

/// plan.js `SKY_BLOCK` on the name of an air-kind block (the table's bit).
fn no_sky(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    w.sid(x, y, z).is_some_and(|s| w.table.has(s, NAV_NOSKY))
}

/// plan.js `seesSky(w, x, y, z, top)`: every cell from y + 1 to the top lets the sky through, as far as the loaded chunk shows.
pub fn sees_sky(w: &mut Wv, x: i32, y: i32, z: i32, top: i32) -> bool {
    let mut yy = y + 1;
    while yy <= top {
        let k = w.kind_at(x, yy, z);
        if k == K::Unknown {
            return yy > y + 1;
        }
        if k != K::Air {
            return false;
        }
        if no_sky(w, x, yy, z) {
            return false;
        }
        yy += 1;
    }
    true
}

/// plan.js `skyLevel(w, x, y, z, top)`: the lowest level from `y` up at which the column sees the sky (None: not loaded that far).
pub fn sky_level(w: &mut Wv, x: i32, y: i32, z: i32, top: i32) -> Option<i32> {
    let mut yy = y;
    while yy <= top {
        if w.kind_at(x, yy, z) == K::Unknown {
            return None;
        }
        if sees_sky(w, x, yy, z, 319) {
            return Some(yy);
        }
        yy += 1;
    }
    None
}

/// A goal of the walker (plan.js `cellGoal` / `surfaceGoal`): the spec the search runs, and the JS predicate the walker asks itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    Cell {
        t: [i32; 2],
        ty: Option<i32>,
        near: f64,
        near_y: f64,
    },
    Surface {
        s: f64,
    },
}

impl Goal {
    /// `cellGoal(t, {near, nearY})` (ty None: the column at any level)
    pub fn cell(x: i32, ty: Option<i32>, z: i32, near: f64, near_y: f64) -> Goal {
        Goal::Cell {
            t: [x, z],
            ty,
            near,
            near_y,
        }
    }
    /// `surfaceGoal(w, from)`: `from.surfaceY || skyLevel(w, from) || from.y + 16`
    pub fn surface(w: &mut Wv, from: [i32; 3]) -> Goal {
        let s = sky_level(w, from[0], from[1], from[2], 319)
            .filter(|v| *v != 0)
            .unwrap_or(from[1] + 16);
        Goal::Surface { s: f64::from(s) }
    }
    pub fn spec(&self) -> CoreGoal {
        match *self {
            Goal::Cell {
                t,
                ty,
                near,
                near_y,
            } => CoreGoal::Cell {
                tx: f64::from(t[0]),
                ty: ty.map(f64::from),
                tz: f64::from(t[1]),
                near,
                near_y,
            },
            Goal::Surface { s } => CoreGoal::Surface { s },
        }
    }
    /// `goal.is(node)` for a node of kind `kind` (go.js asks it with kind 'stand')
    pub fn is(&self, w: &mut Wv, c: [i32; 3], kind: NK) -> bool {
        match *self {
            Goal::Cell {
                t,
                ty,
                near,
                near_y,
            } => {
                f64::from((c[0] - t[0]).abs()) <= near
                    && f64::from((c[2] - t[1]).abs()) <= near
                    && ty.is_none_or(|ty| f64::from((c[1] - ty).abs()) <= near_y)
                    && kind != NK::Climb
            }
            Goal::Surface { .. } => kind == NK::Stand && sees_sky(w, c[0], c[1], c[2], 319),
        }
    }
    /// `goal.h(node)`
    pub fn h(&self, c: [i32; 3]) -> f64 {
        match *self {
            Goal::Cell {
                t,
                ty,
                near,
                near_y,
            } => {
                let (dx, dz) = (f64::from(c[0] - t[0]), f64::from(c[2] - t[1]));
                let a = f64::max(0.0, hypot([dx, dz]) - near);
                match ty {
                    Some(ty) => {
                        let (yf, ty) = (f64::from(c[1]), f64::from(ty));
                        a + (f64::max(0.0, (yf - ty).abs() - near_y)
                            + 3.0 * f64::max(0.0, ty - yf - near_y))
                    }
                    None => a + 0.0,
                }
            }
            Goal::Surface { s } => f64::max(0.0, s - f64::from(c[1])) * 9.0,
        }
    }
}

/// `o.dig(name)`: the pack's cost of breaking a block (None: never)
pub type DigRule<'r> = &'r mut dyn FnMut(&str) -> Option<f64>;
/// `o.protectedCell(x, y, z)` with the cell's block name
pub type NamedCellRule<'r> = &'r mut dyn FnMut(i32, i32, i32, &str) -> bool;
/// a yes/no rule of a cell
pub type CellRule<'r> = &'r mut dyn FnMut(i32, i32, i32) -> bool;

/// The caller's rules of one search (go.js's options to `planAsync`), asked by kind.
pub struct NavRules<'r> {
    /// `o.dig(name)`; None: no dig rule
    pub dig: Option<DigRule<'r>>,
    /// `o.protectedCell(x, y, z)` (with the cell's block name as the search reads it: go.js reads `w.nameAt` itself)
    pub protected: Option<NamedCellRule<'r>>,
    /// `o.keep(x, y, z)`: cells a temporary block must not go into
    pub keep: Option<CellRule<'r>>,
    /// `o.isTemp(x, y, z)`: a movement block of this bot
    pub is_temp: Option<CellRule<'r>>,
}

/// The search options (go.js's call of `planAsync`).
#[derive(Clone, Copy, Debug)]
pub struct PlanOpts {
    pub no_dig: bool,
    pub no_place: bool,
    pub max_nodes: Option<f64>,
    pub foot_nodes: Option<f64>,
    /// `o.blocks` (Infinity: not limited)
    pub blocks: f64,
    pub foreign_floor: bool,
    /// the walker's score: Some(y0) = `h + 0.6 * max(0, y0 - y - 2)`; None = the goal's estimate
    pub score_y0: Option<f64>,
}

impl Default for PlanOpts {
    fn default() -> Self {
        PlanOpts {
            no_dig: false,
            no_place: false,
            max_nodes: None,
            foot_nodes: None,
            blocks: f64::INFINITY,
            foreign_floor: false,
            score_y0: None,
        }
    }
}

/// A plan and the turns its slices gave back.
#[derive(Clone, Debug)]
pub struct Plan {
    pub path: Vec<PathNode>,
    pub partial: bool,
    pub expanded: f64,
    /// `foot: true` (found on foot)
    pub foot: bool,
    pub yields: usize,
}

fn b(v: bool) -> f64 {
    if v {
        1.0
    } else {
        0.0
    }
}

/// The options of one search (`searchAsync(w, start, goal, o)`): read from the view and the rules at its start, as rust.js `steps` does.
fn opts_of(w: &Wv, r: &NavRules, o: &Water<'_>, weight: f64, max_nodes: f64) -> Opts {
    let Water(o, water) = *o;
    let max_drop = if w.max_drop != 0.0 && !w.max_drop.is_nan() {
        w.max_drop as i32
    } else {
        MAX_DROP
    };
    Opts {
        no_dig: o.no_dig,
        no_place: o.no_place,
        has_dig: r.dig.is_some(),
        has_protect: r.protected.is_some(),
        has_keep: r.keep.is_some(),
        has_temp: r.is_temp.is_some(),
        // world.js's view always has `avoidFloor` (rust.js FLAGS.avoid); whether it answers is `bot.__avoidFloor` at each slice (`avoid_now`)
        has_avoid: true,
        foreign_floor: o.foreign_floor,
        no_vines: w.no_vines,
        max_nodes,
        slice: 700.0,
        radius: 96.0,
        weight,
        blocks: o.blocks,
        max_drop,
        water,
    }
}

/// A world with no chunk loaded (a search resumed after its bot's world went away: every cell reads as not loaded).
struct NoWorld;
impl aipcore::world::World for NoWorld {
    fn state(&mut self, _: i32, _: i32, _: i32) -> Option<u32> {
        None
    }
}

/// Where a [`NavRun`] is (plan.js `planAsync`: the search on foot, then the one with every move).
enum Phase {
    Foot,
    All,
}

/// What one slice of a [`NavRun`] ended with.
#[derive(Debug)]
pub enum Sliced {
    /// the JS search gave the event loop back here (`await setImmediate`): the next slice reads the world as it is then
    Yield,
    /// the plan (None: the start is no node, or the world is not loaded)
    Done(Option<Plan>),
}

/// plan.js `planAsync` one slice at a time. Between two slices the search is parked (aipcore::nav `Parked`: no world, no rules, `Send`)
/// and the next slice reads the world it is given, as the JS search (the wasm core reading the bot's world) reads it after each
/// `setImmediate`. A search that ends hands over to the next one within the same slice (no turn in JS between them). The caches are
/// aipcore's: the cells and the rules' answers for one slice, the pack's dig cost per block state for the search.
pub struct NavRun {
    t: Arc<Table>,
    start: Start,
    goal: Goal,
    o: PlanOpts,
    max_nodes: f64,
    phase: Phase,
    parked: Option<Box<aipcore::nav::Parked>>,
    foot: Option<Option<Found>>,
    yields: usize,
    /// B2 (unit b2water, [`NavRun::water`]): aipcore's `Opts::water`, and a foot plan that swims more than [`SWIM_OK`] nodes is not
    /// taken while the search with every move swims less
    water: bool,
}

/// B2: the swimming nodes a plan with `water` takes on foot before the search with every move (a bridge) is asked.
pub const SWIM_OK: usize = 4;

/// The nodes of a path the bot swims.
pub fn swims(path: &[PathNode]) -> usize {
    path.iter().filter(|n| n.kind == NK::Swim).count()
}

/// The options of one search and whether it has aipcore's `water`.
#[derive(Clone, Copy)]
struct Water<'o>(&'o PlanOpts, bool);

impl NavRun {
    pub fn new(t: Arc<Table>, start: Start, goal: &Goal, o: &PlanOpts) -> NavRun {
        NavRun {
            t,
            start,
            goal: *goal,
            o: *o,
            max_nodes: o.max_nodes.unwrap_or(16000.0),
            phase: Phase::Foot,
            parked: None,
            foot: None,
            yields: 0,
            water: false,
        }
    }

    /// B2 (unit b2water): the Rust walker's searches bridge over open water rather than swim (aipcore `Opts::water`), and the plan on
    /// foot is not taken when it swims more than [`SWIM_OK`] nodes and the search with every move swims less.
    pub fn water(mut self, on: bool) -> NavRun {
        self.water = on;
        self
    }

    /// The turns given so far.
    pub fn yields(&self) -> usize {
        self.yields
    }

    /// One slice on the view `w` with the rules `r` (both as they are now).
    pub fn slice(&mut self, w: &mut Wv, r: &mut NavRules) -> Sliced {
        loop {
            let (weight, max_nodes, o) = match self.phase {
                Phase::Foot => (
                    1.0,
                    f64::min(self.max_nodes, self.o.foot_nodes.unwrap_or(9000.0)),
                    PlanOpts {
                        no_dig: true,
                        no_place: true,
                        ..self.o
                    },
                ),
                Phase::All => (1.5, self.max_nodes, self.o),
            };
            let avoid = w.has_avoid();
            let view = w.view().map(crate::skills::planner::Dyn);
            let found = match (self.parked.take(), view) {
                (Some(p), view) => {
                    let ask = AskDyn { w, r };
                    let r = match view {
                        Some(v) => step((*p).resume(v, ask), avoid),
                        None => step((*p).resume(NoWorld, ask), avoid),
                    };
                    match r {
                        Ok(f) => f,
                        Err(p) => {
                            self.parked = Some(p);
                            self.yields += 1;
                            return Sliced::Yield;
                        }
                    }
                }
                (None, None) => None,
                (None, Some(view)) => {
                    let opts = opts_of(w, r, &Water(&o, self.water), weight, max_nodes);
                    let spec = self.goal.spec();
                    let ask = AskDyn { w, r };
                    match Search::new(
                        view,
                        ask,
                        self.t.clone(),
                        opts,
                        spec,
                        o.score_y0,
                        self.start,
                    ) {
                        None => None,
                        Some(s) => match step(s, avoid) {
                            Ok(f) => f,
                            Err(p) => {
                                self.parked = Some(p);
                                self.yields += 1;
                                return Sliced::Yield;
                            }
                        },
                    }
                }
            };
            // a search ended (or could not start): planAsync's next step, synchronously
            match self.phase {
                Phase::Foot => {
                    if let Some(f) = found.as_ref() {
                        if !f.partial && !(self.water && swims(&f.path) > SWIM_OK) {
                            return Sliced::Done(Some(plan_of(f.clone(), true, self.yields)));
                        }
                    }
                    if self.o.no_dig && self.o.no_place {
                        return Sliced::Done(found.map(|f| plan_of(f, false, self.yields)));
                    }
                    self.foot = Some(found);
                    self.phase = Phase::All;
                }
                Phase::All => {
                    let foot = self.foot.take().flatten();
                    return Sliced::Done(self.finish(foot, found));
                }
            }
        }
    }

    /// planAsync's choice between the two searches.
    fn finish(&self, foot: Option<Found>, all: Option<Found>) -> Option<Plan> {
        let Some(all) = all else {
            return foot.map(|f| plan_of(f, false, self.yields));
        };
        if let Some(f) = foot.as_ref() {
            // B2: a long swim on foot gives way to the plan that swims less (it bridges)
            if self.water
                && swims(&f.path) > SWIM_OK
                && swims(&all.path) < swims(&f.path)
                && (!all.partial || f.partial)
            {
                return Some(plan_of(all, false, self.yields));
            }
            if !f.partial {
                return Some(plan_of(f.clone(), true, self.yields));
            }
            if all.partial && f.partial {
                let sc = |p: &PathNode| {
                    let h = self.goal.h([p.x, p.y, p.z]);
                    match self.o.score_y0 {
                        Some(y0) => h + 0.6 * f64::max(0.0, y0 - f64::from(p.y) - 2.0),
                        None => h,
                    }
                };
                if let (Some(la), Some(lf)) = (all.path.last(), f.path.last()) {
                    if sc(lf) <= sc(la) + 4.0 {
                        return Some(plan_of(f.clone(), true, self.yields));
                    }
                }
            }
        }
        Some(plan_of(all, false, self.yields))
    }
}

/// One slice of a search (`avoid`: `bot.__avoidFloor` is set now, rust.js `nav_step`): Ok(the result) when it ended, Err(parked) when it yields.
fn step<W: aipcore::world::World, R: aipcore::world::Rules>(
    mut s: Search<W, R>,
    avoid: bool,
) -> Result<Option<Found>, Box<aipcore::nav::Parked>> {
    s.avoid_now(avoid);
    if s.step().is_some() {
        return Err(Box::new(s.park().0));
    }
    Ok(s.found().cloned())
}

/// The rules as the search asks them (by kind, once per cell and slice).
struct AskDyn<'w, 'a, 'x, 'r> {
    w: &'w mut Wv<'a>,
    r: &'x mut NavRules<'r>,
}

impl aipcore::world::Rules for AskDyn<'_, '_, '_, '_> {
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> f64 {
        match kind {
            R_DIG => {
                let name = self.w.name_at(x, y, z).unwrap_or("");
                self.r
                    .dig
                    .as_mut()
                    .and_then(|d| d(name))
                    .unwrap_or(f64::NAN)
            }
            R_PROTECTED => {
                let name = self.w.name_at(x, y, z).unwrap_or("");
                b(self.r.protected.as_mut().is_some_and(|f| f(x, y, z, name)))
            }
            R_KEEP => b(self.r.keep.as_mut().is_some_and(|f| f(x, y, z))),
            R_TEMP => b(self.r.is_temp.as_mut().is_some_and(|f| f(x, y, z))),
            R_AVOID => b(self.w.avoid_floor(x, y, z)),
            _ => 0.0,
        }
    }
}

fn plan_of(f: Found, foot: bool, yields: usize) -> Plan {
    Plan {
        path: f.path,
        partial: f.partial,
        expanded: f.expanded,
        foot,
        yields,
    }
}

/// plan.js `planAsync(w, start, goal, o)`: on foot first (no dig, no block placed, exact A*), with every move (weighted 1.5) only when that
/// cannot reach the goal; beyond the loaded chunks the walk on foot when it gets about as far. None: the start is no node. Every slice on
/// one reading of the world ([`NavRun`] gives each slice the world of its own turn); [`Plan::yields`] counts the turns.
pub fn plan(
    w: &mut Wv,
    t: Arc<Table>,
    r: &mut NavRules,
    start: Start,
    goal: &Goal,
    o: &PlanOpts,
) -> Option<Plan> {
    let mut run = NavRun::new(t, start, goal, o);
    loop {
        if let Sliced::Done(p) = run.slice(w, r) {
            return p;
        }
    }
}

/// The reads plan.js's callers make with `P.view(w)` (no rules): the view's `kind`, for the shelter and the walker.
pub fn kind(w: &mut Wv, x: i32, y: i32, z: i32) -> K {
    w.kind_at(x, y, z)
}

/// The rules of a [`Rules`] value the search asks without a work layer (tests): none.
pub fn no_rules<'r>() -> NavRules<'r> {
    NavRules {
        dig: None,
        protected: None,
        keep: None,
        is_temp: None,
    }
}

/// A view of a bot's world with its rules (the walkers' `env.w`).
pub fn view_of<'a>(bot: &'a Bot, rules: &'a Rules) -> Wv<'a> {
    Wv::of(bot, rules)
}
