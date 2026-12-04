//! The crew search's glue (move.js `plan`, `plan0`, `planRust`, `decodePath`, `decodeLast`, `lavaRegion`, `lavaCache`) and the parts of
//! move.js `View` the mover and its callers read outside the search ([`MView`]).
//!
//! The search is aipcore::crew (the JS default: `core.enabled('crew')`; `planJs` is not ported). [`PlanRun`] runs it one slice at a time as
//! planRust does: a slice ends where crew_run returns 0 (every 32 nodes once 25 ms of the clock passed), the budget is the sum of the
//! slices' clock time, and between two slices the search is parked (no world, no rules) so the next slice reads the world as it is then
//! (docs/proposed/bot-rust/nav-experts.md section 5). The planner's own rule kinds (GOAL, DIG_TICKS, LAVA_REGION) are answered by
//! [`Kinds`]; the job's kinds come from the caller (`MoverHooks::rules`, the drive's `CrewRules`).

use super::{dig_ticks_of, Cell};
use crate::data::Registry;
use crate::skills::planner::Dyn;
use aipcore::crew::{self, rule, Kind, Move, Params, Parked, Search, Status};
use aipcore::fx::{cell, FxMap};
use aipcore::table::Table;
use aipcore::world::{Rules, World};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// A world reader factory: each call gives a fresh reader of the same world (the bot's `snapshot_for` with its predictions).
pub trait MkWorld {
    fn mk(&self) -> Box<dyn World + '_>;
}

/// `&mut dyn Rules` as a `Rules` value.
pub struct DynRules<'a>(pub &'a mut dyn Rules);
impl Rules for DynRules<'_> {
    #[inline]
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        self.0.rule(k, x, y, z)
    }
}

/// A search's options (plan0's `o`, with its defaults).
#[derive(Clone, Debug, PartialEq)]
pub struct PlanOpts {
    pub max_nodes: f64,
    pub temps: f64,
    /// x0 y0 z0 x1 y1 z1
    pub bx: Option<[f64; 6]>,
    pub budget_ms: f64,
    pub lava_cost: f64,
    pub max_drop: f64,
    pub flood: bool,
    pub lean_depth: f64,
    /// climb scaffolding (aipcore crew Params.climb; TASK-090): on unless BUILD_CLIMB=0
    pub climb: bool,
}
impl Default for PlanOpts {
    fn default() -> Self {
        PlanOpts {
            max_nodes: 40000.0,
            temps: 0.0,
            bx: None,
            budget_ms: 4000.0,
            lava_cost: 0.0,
            max_drop: 4.0,
            flood: false,
            lean_depth: super::LEAN_DEPTH,
            climb: std::env::var("BUILD_CLIMB").map_or(true, |v| v != "0"),
        }
    }
}

/// One entry of a route (decodePath): the first is the start.
#[derive(Clone, Debug, PartialEq)]
pub struct PathNode {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub mv: Move,
    /// the cells to break (None: JS null)
    pub dig: Option<Vec<[i32; 3]>>,
    pub place: Option<[i32; 3]>,
    pub off: bool,
    pub temp_only: bool,
    pub sink: Option<[i32; 3]>,
}
impl PathNode {
    pub fn cell(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }
    /// `s.dig && s.dig.length`
    pub fn digs(&self) -> bool {
        self.dig.as_ref().is_some_and(|d| !d.is_empty())
    }
}

/// `plan.last.why`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Nodes,
    NoMoreCells,
    Time,
}
impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Nodes => "nodes",
            Why::NoMoreCells => "no more cells",
            Why::Time => "time",
        }
    }
}

/// `plan.last.closest` (`g` rounded as JS `Math.round`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub d: f64,
    pub t: i32,
    pub g: f64,
}

/// A node of a flood's `all` (decodeLast's records): `p` is the parent's index in [`All::recs`].
#[derive(Clone, Debug, PartialEq)]
pub struct FloodNode {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub g: f64,
    pub f: f64,
    pub t: i32,
    pub p: Option<usize>,
    pub mv: Move,
    pub col: i32,
    pub off: bool,
    pub temp_only: bool,
    pub place: Option<[i32; 3]>,
    pub dig: Option<Vec<[i32; 3]>>,
    pub sink: Option<[i32; 3]>,
}

/// A flood's `all`: the nodes and the Map's keys ('x,y,z' or 'x,y,z|o') in insertion order, each to its last node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct All {
    pub recs: Vec<FloodNode>,
    pub keys: Vec<([i32; 3], bool, usize)>,
    index: HashMap<([i32; 3], bool), usize>,
}
impl All {
    /// `all.get(key)`.
    pub fn get(&self, c: [i32; 3], off: bool) -> Option<&FloodNode> {
        self.index
            .get(&(c, off))
            .map(|&k| &self.recs[self.keys[k].2])
    }
    /// The route from the flood's start to node `i` (move.js `_fromFlood`'s chain, start first).
    pub fn route(&self, i: usize) -> Vec<PathNode> {
        let mut out = Vec::new();
        let mut q = Some(i);
        while let Some(k) = q {
            let n = &self.recs[k];
            out.push(PathNode {
                x: n.x,
                y: n.y,
                z: n.z,
                mv: n.mv,
                dig: n.dig.clone(),
                place: n.place,
                off: n.off,
                temp_only: n.temp_only,
                sink: n.sink,
            });
            q = n.p;
        }
        out.reverse();
        out
    }
    /// The record index of a key.
    pub fn rec_of(&self, c: [i32; 3], off: bool) -> Option<usize> {
        self.index.get(&(c, off)).map(|&k| self.keys[k].2)
    }
}

/// `plan.last` of a search that found nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Last {
    pub why: Why,
    pub nodes: f64,
    pub closest: Option<Closest>,
    /// `best`: 'x,y,z' -> cost, in the Map's order
    pub best: Vec<([i32; 3], f64)>,
    /// `placed` (a flood): 'x,y,z' -> the temporary blocks the best way places
    pub placed: Option<Vec<([i32; 3], f64)>>,
    /// a flood's `all` (not for why 'time')
    pub all: Option<All>,
}
impl Last {
    /// `region`: `best` when searched out (why 'no more cells'), else null (absent for 'time').
    pub fn region(&self) -> bool {
        self.why == Why::NoMoreCells
    }
}

/// The 8x8x8 lava regions of one bot (move.js `lavaCache(bot)`): 'rx,ry,rz' -> lava or fire in it, dropped every 5 s.
#[derive(Clone, Debug, Default)]
pub struct LavaCache {
    at: Option<f64>,
    m: HashMap<[i32; 3], bool>,
}
impl LavaCache {
    fn fresh(&mut self, now: f64) -> &mut HashMap<[i32; 3], bool> {
        if self.at.is_none_or(|at| now - at > 5000.0) {
            self.at = Some(now);
            self.m.clear();
        }
        &mut self.m
    }
}

/// move.js `hotStates`: lava, fire, soul_fire (any state).
fn hot(reg: &Registry, s: u32) -> bool {
    matches!(reg.state_name(s), "lava" | "fire" | "soul_fire")
}

/// move.js `lavaRegion(bot, rx, ry, rz, lavaCache(bot))`: lava or fire in the region, read by state ids from `w`; a cell whose chunk is not
/// loaded makes the region hot and it is not kept.
pub fn lava_region(
    w: &mut dyn World,
    reg: &Registry,
    cache: &mut LavaCache,
    now: f64,
    r: [i32; 3],
) -> bool {
    const R: i32 = 8;
    let m = cache.fresh(now);
    if let Some(&h) = m.get(&r) {
        return h;
    }
    let (mut has, mut unknown) = (false, false);
    'x: for x in r[0] * R..r[0] * R + R {
        for y in r[1] * R..r[1] * R + R {
            if has {
                break 'x;
            }
            for z in r[2] * R..r[2] * R + R {
                match w.state(x, y, z) {
                    None => {
                        unknown = true;
                        has = true;
                        break;
                    }
                    Some(id) if hot(reg, id) => {
                        has = true;
                        break;
                    }
                    _ => {}
                }
            }
        }
        if has {
            break;
        }
    }
    if !unknown {
        m.insert(r, has);
    }
    has
}

/// A goal (`goal(x, y, z)`): it may read the world through `cx.view(memo)` (a View its caller keeps, as JS goals over `mv.view()` do).
pub type Goal = dyn FnMut(&mut GoalCx<'_>, i32, i32, i32) -> bool + Send;

/// What a goal may read: the slice's world and rules.
pub struct GoalCx<'c> {
    rules: &'c mut dyn Rules,
    mk: &'c dyn MkWorld,
    reg: &'c Registry,
    t: &'c Arc<Table>,
    mask: u32,
}
impl GoalCx<'_> {
    /// A view over the slice's world and rules, its caches in `memo`.
    pub fn view<'v>(&'v mut self, memo: &'v mut ViewMemo) -> MView<'v> {
        MView::new(
            &mut *self.rules,
            self.mk,
            self.reg,
            self.t.clone(),
            self.mask,
            memo,
        )
    }
}

/// The planner's own rule kinds over the job's: GOAL, DIG_TICKS (with the pack's tools), LAVA_REGION (the bot's region cache); the other
/// kinds go to `job`.
pub struct Kinds<'a> {
    pub job: &'a mut dyn Rules,
    pub mk: &'a dyn MkWorld,
    pub reg: &'a Registry,
    pub t: Arc<Table>,
    /// the job's mask (for the goal's views)
    pub mask: u32,
    /// `bot.inventory.items()` as (name, item id)
    pub tools: &'a [(String, i32)],
    pub lava: &'a mut LavaCache,
    pub now: f64,
    pub goal: Option<&'a mut Goal>,
}

/// The planner's kinds as mask bits.
pub const PLANNER_KINDS: u32 =
    (1 << rule::GOAL) | (1 << rule::DIG_TICKS) | (1 << rule::LAVA_REGION);

impl Rules for Kinds<'_> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        match k {
            rule::GOAL => {
                let Some(g) = self.goal.take() else {
                    return 0.0;
                };
                let (mk, reg, t, mask) = (self.mk, self.reg, self.t.clone(), self.mask);
                let r = {
                    let mut cx = GoalCx {
                        rules: &mut *self,
                        mk,
                        reg,
                        t: &t,
                        mask,
                    };
                    g(&mut cx, x, y, z)
                };
                self.goal = Some(g);
                if r {
                    1.0
                } else {
                    0.0
                }
            }
            rule::DIG_TICKS => dig_ticks_of(self.reg, self.tools, x as u32),
            rule::LAVA_REGION => {
                let mut w = self.mk.mk();
                if lava_region(&mut *w, self.reg, self.lava, self.now, [x, y, z]) {
                    1.0
                } else {
                    0.0
                }
            }
            _ => self.job.rule(k, x, y, z),
        }
    }
}

/// What a slice of a [`PlanRun`] ended with.
#[derive(Debug)]
pub enum Sliced {
    /// planRust's `await setImmediate`: the next slice reads the world as it is then
    Yield,
    /// the route (start first), or `plan.last`
    Done(Result<Vec<PathNode>, Last>),
}

/// planRust one slice at a time (module doc).
pub struct PlanRun {
    t: Arc<Table>,
    p: Params,
    mask: u32,
    over: FxMap<u64, Kind>,
    budget_ms: f64,
    spent: f64,
    parked: Option<Parked>,
    yields: usize,
}

impl PlanRun {
    /// A search from `start` toward `h` (the estimate's point) with the job's `mask` (the planner's kinds are added) and the plan's overlay.
    pub fn new(
        t: Arc<Table>,
        start: [i32; 3],
        h: [i32; 3],
        o: &PlanOpts,
        job_mask: u32,
        over: &[([i32; 3], Kind)],
    ) -> PlanRun {
        let mut ov = FxMap::default();
        for (c, k) in over {
            ov.insert(cell(c[0], c[1], c[2]), *k);
        }
        PlanRun {
            t,
            p: Params {
                start,
                h,
                max_nodes: o.max_nodes,
                temps: o.temps,
                bx: o.bx,
                lava_cost: o.lava_cost,
                max_drop: o.max_drop,
                flood: o.flood,
                lean_depth: o.lean_depth,
                climb: o.climb,
            },
            mask: job_mask | (1 << rule::CAN_DIG) | PLANNER_KINDS,
            over: ov,
            budget_ms: o.budget_ms,
            spent: 0.0,
            parked: None,
            yields: 0,
        }
    }
    /// The slices given back so far.
    pub fn yields(&self) -> usize {
        self.yields
    }

    /// One slice over `world` with `rules` (the planner's kinds and the job's), on the clock `now` (Date.now).
    pub fn slice(
        &mut self,
        world: Box<dyn World + '_>,
        rules: &mut dyn Rules,
        now: &mut dyn FnMut() -> f64,
    ) -> Sliced {
        let r = DynRules(rules);
        let mut s = match self.parked.take() {
            Some(p) => p.resume(Dyn(world), r),
            None => {
                let v = crew::View::new(
                    self.t.clone(),
                    Dyn(world),
                    r,
                    self.mask,
                    std::mem::take(&mut self.over),
                );
                Search::new(v, self.p.clone())
            }
        };
        let slice = now();
        match s.run(slice, now) {
            Status::Yield => {
                self.spent += now() - slice;
                if self.spent > self.budget_ms {
                    s.fold();
                    return Sliced::Done(Err(last_of(&s, Why::Time, false)));
                }
                self.yields += 1;
                self.parked = Some(s.park().0);
                Sliced::Yield
            }
            Status::Found(i) => Sliced::Done(Ok(path_of(&s, i))),
            Status::Done => {
                s.fold();
                let why = if s.left() {
                    Why::Nodes
                } else {
                    Why::NoMoreCells
                };
                let flood = s.p.flood;
                Sliced::Done(Err(last_of(&s, why, flood)))
            }
        }
    }
}

fn path_of<W: World, R: Rules>(s: &Search<W, R>, i: u32) -> Vec<PathNode> {
    s.path(i)
        .into_iter()
        .map(|n| PathNode {
            x: n.x,
            y: n.y,
            z: n.z,
            mv: n.mv,
            dig: n.dig.clone(),
            place: n.place,
            off: n.off,
            temp_only: n.temp_only,
            sink: n.sink,
        })
        .collect()
}

/// decodeLast over the search itself (crew.rs out::last): `all` only for a flood that ended without the budget.
fn last_of<W: World, R: Rules>(s: &Search<W, R>, why: Why, all: bool) -> Last {
    let closest = s.closest.map(|c| Closest {
        x: c.x,
        y: c.y,
        z: c.z,
        d: c.d,
        t: c.t,
        g: aipcore::jsmath::round(c.g),
    });
    let alive: Vec<_> = s.entries.iter().filter(|e| e.alive).collect();
    let best = alive
        .iter()
        .map(|e| ([e.x, e.y, e.z], e.g))
        .collect::<Vec<_>>();
    let placed = s.p.flood.then(|| {
        alive
            .iter()
            .filter(|e| e.placed)
            .map(|e| ([e.x, e.y, e.z], f64::from(e.t)))
            .collect()
    });
    let all = (all && why != Why::Time).then(|| {
        let (recs, keys) = s.flood_nodes();
        let mut idx = vec![usize::MAX; s.arena.len()];
        for (i, &q) in recs.iter().enumerate() {
            idx[q as usize] = i;
        }
        let recs: Vec<FloodNode> = recs
            .iter()
            .map(|&q| {
                let n = &s.arena[q as usize];
                FloodNode {
                    x: n.x,
                    y: n.y,
                    z: n.z,
                    g: n.g,
                    f: n.f,
                    t: n.t,
                    p: (n.p != u32::MAX).then(|| idx[n.p as usize]),
                    mv: n.mv,
                    col: n.col,
                    off: n.off,
                    temp_only: n.temp_only,
                    place: n.place,
                    dig: n.dig.clone(),
                    sink: n.sink,
                }
            })
            .collect();
        let mut out = All {
            recs,
            ..All::default()
        };
        for k in keys {
            let r = k as usize;
            let n = &out.recs[r];
            let key = ([n.x, n.y, n.z], n.off);
            match out.index.get(&key) {
                Some(&at) => out.keys[at].2 = r,
                None => {
                    out.index.insert(key, out.keys.len());
                    out.keys.push((key.0, key.1, r));
                }
            }
        }
        out
    });
    Last {
        why,
        nodes: s.n as f64,
        closest,
        best,
        placed,
        all,
    }
}

// ---- the View the mover reads ------------------------------------------------------------------------------------------------------

/// What a JS View keeps for its life: the cells it read (`cache`), nearLava (`lavaNear`), deadly (`deadC`), canDig (`digC`). A caller that
/// keeps a View across awaits keeps this (and clears what the JS clears); a fresh `ViewMemo` is a `new View`.
#[derive(Default)]
pub struct ViewMemo {
    cells: RefCell<FxMap<u64, Option<u32>>>,
    lava: FxMap<u64, bool>,
    dead: FxMap<u64, bool>,
    dig: FxMap<u64, bool>,
}
impl ViewMemo {
    /// `v.cache.clear()`
    pub fn clear_cells(&mut self) {
        self.cells.get_mut().clear();
    }
    /// `v.lavaNear.clear()`
    pub fn clear_lava(&mut self) {
        self.lava.clear();
    }
    /// `v.digC.clear()`
    pub fn clear_dig(&mut self) {
        self.dig.clear();
    }
    /// `view.digC` (planRust's canDig shares it with the view it is given)
    pub fn dig_memo(&mut self) -> &mut FxMap<u64, bool> {
        &mut self.dig
    }
}

struct MemoW<'a> {
    inner: Box<dyn World + 'a>,
    cells: &'a RefCell<FxMap<u64, Option<u32>>>,
}
impl World for MemoW<'_> {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let k = cell(x, y, z);
        if let Some(&v) = self.cells.borrow().get(&k) {
            return v;
        }
        let v = self.inner.state(x, y, z);
        self.cells.borrow_mut().insert(k, v);
        v
    }
}

/// move.js `View` for the mover's own reads (and its callers' `mv.view()`): aipcore's crew View (the same kinds the search uses) over the
/// world and the rules of this moment, with the JS View's caches in a [`ViewMemo`].
pub struct MView<'v> {
    rules: &'v mut dyn Rules,
    mk: &'v dyn MkWorld,
    reg: &'v Registry,
    t: Arc<Table>,
    mask: u32,
    memo: &'v mut ViewMemo,
}

impl<'v> MView<'v> {
    /// A view over `mk`'s world with `rules` (the planner's kinds answered: [`Kinds`]) and the job's `mask`.
    pub fn new(
        rules: &'v mut dyn Rules,
        mk: &'v dyn MkWorld,
        reg: &'v Registry,
        t: Arc<Table>,
        mask: u32,
        memo: &'v mut ViewMemo,
    ) -> MView<'v> {
        MView {
            rules,
            mk,
            reg,
            t,
            mask: mask | (1 << rule::CAN_DIG) | PLANNER_KINDS,
            memo,
        }
    }

    fn with<T>(
        &mut self,
        mask: u32,
        f: impl FnOnce(&mut crew::View<MemoW<'_>, DynRules<'_>>) -> T,
    ) -> T {
        let w = MemoW {
            inner: self.mk.mk(),
            cells: &self.memo.cells,
        };
        let mut v = crew::View::new(
            self.t.clone(),
            w,
            DynRules(&mut *self.rules),
            mask,
            FxMap::default(),
        );
        f(&mut v)
    }

    /// `view.raw(x, y, z)`: the state (None: not loaded), through the view's cache.
    pub fn raw(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        MemoW {
            inner: self.mk.mk(),
            cells: &self.memo.cells,
        }
        .state(x, y, z)
    }
    /// `(view.raw(x, y, z) || {}).name`
    pub fn name(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        self.raw(x, y, z)
            .map(|s| self.reg.state_name(s).to_string())
    }
    /// `(view.raw(..) || {}).name || '?'`
    pub fn name_or(&mut self, x: i32, y: i32, z: i32) -> String {
        self.name(x, y, z).unwrap_or_else(|| "?".into())
    }
    pub fn kind(&mut self, x: i32, y: i32, z: i32) -> Kind {
        let m = self.mask;
        self.with(m, |v| v.kind(x, y, z))
    }
    pub fn free(&mut self, x: i32, y: i32, z: i32) -> bool {
        matches!(self.kind(x, y, z), Kind::Free | Kind::Water)
    }
    pub fn fits(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.free(x, y, z) && self.free(x, y + 1, z)
    }
    pub fn placeable(&mut self, x: i32, y: i32, z: i32) -> bool {
        let m = self.mask;
        self.with(m, |v| v.placeable(x, y, z))
    }
    /// `view.stands(x, y, z, {doomedToo})`.
    pub fn stands_with(&mut self, x: i32, y: i32, z: i32, doomed_too: bool) -> bool {
        let m = if doomed_too {
            self.mask
        } else {
            self.mask & !(1 << rule::DOOMED)
        };
        self.with(m, |v| v.stands(x, y, z))
    }
    pub fn stands(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.stands_with(x, y, z, true)
    }
    pub fn partial_top(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        let m = self.mask;
        self.with(m, |v| v.partial_top(x, y, z))
    }
    pub fn near_lava(&mut self, x: i32, y: i32, z: i32) -> bool {
        let k = cell(x, y, z);
        if let Some(&v) = self.memo.lava.get(&k) {
            return v;
        }
        let m = self.mask;
        let v = self.with(m, |v| v.near_lava(x, y, z));
        self.memo.lava.insert(k, v);
        v
    }
    pub fn deadly(&mut self, x: i32, y: i32, z: i32) -> bool {
        let k = cell(x, y, z);
        if let Some(&v) = self.memo.dead.get(&k) {
            return v;
        }
        let m = self.mask;
        let v = self.with(m, |v| v.deadly(x, y, z));
        self.memo.dead.insert(k, v);
        v
    }
    pub fn diggable(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.kind(x, y, z) != Kind::Solid {
            return false;
        }
        let k = cell(x, y, z);
        if let Some(&v) = self.memo.dig.get(&k) {
            return v;
        }
        let m = self.mask;
        let v = self.with(m, |v| v.diggable(x, y, z));
        self.memo.dig.insert(k, v);
        v
    }
    pub fn dig_ticks(&mut self, x: i32, y: i32, z: i32) -> f64 {
        let m = self.mask;
        self.with(m, |v| v.dig_ticks(x, y, z))
    }
}

/// A cell key of the JS maps.
pub fn key(c: Cell) -> String {
    format!("{},{},{}", c.0, c.1, c.2)
}
