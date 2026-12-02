//! src/skills/planner.js glue: the A* over body cells and the reach search are aipcore::walk (the exact port the JS runs on Fabric 1.21.1,
//! `CORE_RUST_WALK`), here reading the bot's own view of the world directly. The caller's goal is a cell (no callback) or a predicate and an
//! estimate over the world view (motion.js `reachGoal` and friends). The JS drives the search in slices of 600 expansions and gives the event
//! loop back between them (`planAsync`); [`PlanOut::yields`] counts those slices so that a command can give the same turns.

use super::options::Rules;
use super::world::Wv;
use crate::bot::Bot;
use aipcore::table::Table;
use aipcore::walk::{Env, Goal, Mv, Opts, Plan, Reach, Step, NK, R_AVOID, R_GOAL, R_H};
use aipcore::world::Rules as CoreRules;
use std::cell::RefCell;
use std::sync::Arc;

pub const MAX_DROP: i32 = 3;
pub const MAX_DROP_WATER: i32 = 8;
/// planner.js `slice` (expansions between event-loop turns)
pub const SLICE: usize = 600;

/// A path node (planner.js {x, y, z, kind, move}).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub kind: NK,
    pub mv: Mv,
}

impl Node {
    pub fn cell(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }
}

pub fn kind_name(k: NK) -> &'static str {
    match k {
        NK::Stand => "stand",
        NK::Swim => "swim",
        NK::Climb => "climb",
    }
}
pub fn move_name(m: Mv) -> &'static str {
    match m {
        Mv::Start => "start",
        Mv::Walk => "walk",
        Mv::Up => "up",
        Mv::Drop => "drop",
        Mv::Climb => "climb",
        Mv::Descend => "descend",
        Mv::Swim => "swim",
    }
}

/// What a plan returns.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanOut {
    pub path: Vec<Node>,
    pub partial: bool,
    pub expanded: usize,
    /// the slices the JS search gave back to the event loop
    pub yields: usize,
}

/// A goal of the planner: `isGoal(cell)` and `h(cell)` read the world; `native` = motion.js `cellGoal` (no callback).
pub trait PlanGoal {
    fn is_goal(&mut self, w: &mut Wv, c: [i32; 3]) -> bool;
    fn h(&mut self, w: &mut Wv, c: [i32; 3]) -> f64;
    fn native(&self) -> Option<([i32; 3], bool)> {
        None
    }
}

/// A boxed world as aipcore's searches take it.
pub struct Dyn<'a>(pub Box<dyn aipcore::world::World + 'a>);
impl aipcore::world::World for Dyn<'_> {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.0.state(x, y, z)
    }
}

thread_local! {
    // aipcore's searches share the table (an Arc): one copy per thread and kit
    static TABLES: RefCell<Vec<(usize, Arc<Table>)>> = const { RefCell::new(Vec::new()) };
}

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

struct Cb<'g, 'w, 'a> {
    w: &'w mut Wv<'a>,
    goal: Option<&'g mut dyn PlanGoal>,
}

impl CoreRules for Cb<'_, '_, '_> {
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> f64 {
        match kind {
            R_AVOID => f64::from(u8::from(self.w.avoid_floor(x, y, z))),
            R_GOAL => match self.goal.as_mut() {
                Some(g) => f64::from(u8::from(g.is_goal(self.w, [x, y, z]))),
                None => 0.0,
            },
            R_H => match self.goal.as_mut() {
                Some(g) => g.h(self.w, [x, y, z]),
                None => 0.0,
            },
            _ => 0.0,
        }
    }
}

fn opts(w: &Wv) -> Opts {
    Opts {
        no_vines: w.no_vines,
        avoid: w.has_avoid(),
        max_drop: w.max_drop,
    }
}

/// planner.js `planAsync(w, start, isGoal, h, {maxNodes})` run to its end (None: the start is no node, or the world is not loaded).
pub fn plan(
    bot: &Bot,
    rules: &Rules,
    start: [i32; 3],
    goal: &mut dyn PlanGoal,
    max_nodes: f64,
) -> Option<PlanOut> {
    let t = table_rc(bot);
    let mut cbw = Wv::of(bot, rules);
    plan_in(&mut cbw, t, start, goal, max_nodes)
}

/// [`plan`] over any world view (the L3 fixtures).
pub fn plan_in(
    cbw: &mut Wv,
    t: Arc<Table>,
    start: [i32; 3],
    goal: &mut dyn PlanGoal,
    max_nodes: f64,
) -> Option<PlanOut> {
    let mut run = PlanRun::new(t, start, max_nodes);
    loop {
        if let Walked::Done(r) = run.slice_in(cbw, goal) {
            return r;
        }
    }
}

/// What one slice of a [`PlanRun`] ended with.
#[derive(Debug)]
pub enum Walked {
    /// the JS search gave the event loop back here: the next slice reads the world as it is then
    Yield,
    /// the plan (None: the start is no node, or the world is not loaded)
    Done(Option<PlanOut>),
}

/// planner.js `planAsync` one slice at a time: between two slices the search is parked (no world, no rules: `Send`, held across an
/// await) and the next slice reads the world it is given, as the JS search reads the bot's world after each `setImmediate`. What the search
/// read before stays read (aipcore::walk keeps a search's cells for its life, as the JS planner run in Rust does); the options of the view
/// (no vines, avoid floor, max drop) are read at its first slice, as planner.js `worldOpts` at the start.
pub struct PlanRun {
    t: Arc<Table>,
    start: [i32; 3],
    max_nodes: f64,
    parked: Option<aipcore::walk::ParkedPlan>,
    yields: usize,
}

impl PlanRun {
    pub fn new(t: Arc<Table>, start: [i32; 3], max_nodes: f64) -> PlanRun {
        PlanRun {
            t,
            start,
            max_nodes,
            parked: None,
            yields: 0,
        }
    }
    /// One slice on the bot's world as it is now.
    pub fn slice(&mut self, bot: &Bot, rules: &Rules, goal: &mut dyn PlanGoal) -> Walked {
        let mut cbw = Wv::of(bot, rules);
        self.slice_in(&mut cbw, goal)
    }
    /// One slice over any world view.
    pub fn slice_in(&mut self, cbw: &mut Wv, goal: &mut dyn PlanGoal) -> Walked {
        let Some(view) = cbw.view().map(Dyn) else {
            // (the connection's world went away between two slices: no plan, as a search that cannot start)
            self.parked = None;
            return Walked::Done(None);
        };
        let o = opts(cbw);
        let g = match goal.native() {
            Some((c, swim)) => Goal::Cell {
                x: c[0],
                y: c[1],
                z: c[2],
                swim,
            },
            None => Goal::Rules,
        };
        let cb = Cb {
            w: cbw,
            goal: Some(goal),
        };
        let mut p = match self.parked.take() {
            Some(p) => p.resume(view, cb),
            None => {
                let s = self.start;
                Plan::new(
                    Env::new(view, cb, self.t.clone(), o),
                    (s[0], s[1], s[2]),
                    g,
                    self.max_nodes,
                    SLICE,
                )
            }
        };
        match p.step() {
            Step::Yield => {
                self.yields += 1;
                self.parked = Some(p.park().0);
                Walked::Yield
            }
            Step::Done(None) => Walked::Done(None),
            Step::Done(Some(r)) => Walked::Done(Some(PlanOut {
                path: r
                    .path
                    .into_iter()
                    .map(|(x, y, z, kind, mv)| Node { x, y, z, kind, mv })
                    .collect(),
                partial: r.partial,
                expanded: r.expanded,
                yields: self.yields,
            })),
        }
    }
}

/// planner.js `reachableAsync`: every node reachable from `start` within `max_nodes` settled cells and `radius` blocks.
#[derive(Clone, Debug, Default)]
pub struct ReachSet {
    pub start: [i32; 3],
    pub radius: i32,
    /// (x, y, z, cost, parent index or -1) in the order settled
    pub cells: Vec<(i32, i32, i32, f64, i32)>,
    index: std::collections::HashMap<[i32; 3], usize>,
    pub yields: usize,
}

impl ReachSet {
    fn inside(&self, c: [i32; 3]) -> bool {
        (c[0] - self.start[0]).abs() <= self.radius
            && (c[2] - self.start[2]).abs() <= self.radius
            && (c[1] - self.start[1]).abs() < 512
    }
    pub fn has(&self, c: [i32; 3]) -> bool {
        self.inside(c) && self.index.contains_key(&c)
    }
    /// The cells from the start to `c` along the search's own way (None: not reached).
    pub fn path(&self, c: [i32; 3]) -> Option<Vec<[i32; 3]>> {
        if !self.has(c) {
            return None;
        }
        let mut out = Vec::new();
        let mut i = self.index.get(&c).map_or(-1, |&i| i as i64);
        let mut g = 0;
        while i >= 0 && g < 5000 {
            let e = self.cells[i as usize];
            out.push([e.0, e.1, e.2]);
            i = i64::from(e.4);
            g += 1;
        }
        out.reverse();
        Some(out)
    }
}

pub fn reachable(
    bot: &Bot,
    rules: &Rules,
    start: [i32; 3],
    max_nodes: f64,
    radius: i32,
) -> ReachSet {
    let t = table_rc(bot);
    let mut cbw = Wv::of(bot, rules);
    reachable_in(&mut cbw, t, start, max_nodes, radius)
}

/// [`reachable`] over any world view (the L3 fixtures).
pub fn reachable_in(
    cbw: &mut Wv,
    t: Arc<Table>,
    start: [i32; 3],
    max_nodes: f64,
    radius: i32,
) -> ReachSet {
    let mut out = ReachSet {
        start,
        radius,
        ..ReachSet::default()
    };
    let Some(view) = cbw.view().map(Dyn) else {
        return out;
    };
    let o = opts(cbw);
    let cb = Cb { w: cbw, goal: None };
    let env = Env::new(view, cb, t, o);
    let mut r = Reach::new(
        env,
        (start[0], start[1], start[2]),
        max_nodes,
        f64::from(radius),
        SLICE,
    );
    loop {
        match r.step() {
            Step::Yield => out.yields += 1,
            Step::Done(v) => {
                if let Some(v) = v {
                    out.cells = v.cells;
                }
                break;
            }
        }
    }
    for (i, c) in out.cells.iter().enumerate() {
        out.index.entry([c.0, c.1, c.2]).or_insert(i);
    }
    out
}

/// planner.js `nodeKind`.
pub fn node_kind(w: &mut Wv, x: i32, y: i32, z: i32) -> Option<NK> {
    use super::world::{climbable, standable, swimmable};
    if standable(w, x, y, z) {
        Some(NK::Stand)
    } else if swimmable(w, x, y, z) {
        Some(NK::Swim)
    } else if climbable(w, x, y, z) {
        Some(NK::Climb)
    } else {
        None
    }
}
