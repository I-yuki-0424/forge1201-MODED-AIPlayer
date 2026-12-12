//! move.js `Mover`: the mover of one bot, every method as an async fn over the bot's [`Io`] (the task's bot), with the JS order of every input
//! and wait. mineflayer's calls are the Rust bot's: `bot.look(yaw, pitch, true)` [`Bot::look`], `setControlState` [`Bot::set_control`],
//! `_client.write('block_place', ...)` a `BlockPlace` packet, `swingArm` [`Bot::swing_arm`], `bot.dig(block, true)` [`Bot::dig`] awaited
//! until the digger's note (finished or cleared: resolved; aborted: rejected), `equip` / `unequip` / `setQuickBarSlot` the native
//! inventory's (synchronous here: their packets go out at once). `sleep(ms)` is the bot's wall clock, resumed at each physics tick
//! (nav::env::sleep_wall), so a wait ends at the first tick boundary at or after its time.

use super::plan::{
    All, Goal, Kinds, Last, LavaCache, MView, MkWorld, PathNode, PlanOpts, PlanRun, Sliced,
    ViewMemo, Why,
};
use super::sight::{self, BotWorld};
use super::{
    block_at, bot_world, bridge_lean, count_of, feet, offset_state, pack_of, placeable_state,
    plans, tool_for, Blk, Cell, MoverHooks, MoverRef, LEAN,
};
use crate::act::jsmath::atan2;
use crate::act::{FallGuard, Key};
use crate::bot::{Bot, Note};
use crate::build::facts::MoverFacts;
use crate::proto::v767::{play_s, types};
use crate::skills::exec::{Io, NextTick, Slice, Slices, Turn};
use crate::skills::planner::table_rc;
use crate::skills::runner::Cancel;
use aipcore::crew::{rule, Kind, Move};
use aipcore::fx::{cell as ckey, FxMap};
use aipcore::jsmath::{hypot, hypot2};
use aipcore::world::{Rules, World};
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;
use std::sync::{Arc, MutexGuard};

/// The fall guard's open columns (`g.allow`).
type Allow = Option<Vec<((i32, i32), f64)>>;

/// A step's result (`{ok, why}`).
#[derive(Clone, Debug, PartialEq)]
pub struct StepResult {
    pub ok: bool,
    pub why: Option<String>,
}
impl StepResult {
    fn ok() -> StepResult {
        StepResult {
            ok: true,
            why: None,
        }
    }
    fn no(why: impl Into<String>) -> StepResult {
        StepResult {
            ok: false,
            why: Some(why.into()),
        }
    }
}

/// `follow`'s result: the index reached, and why it stopped early.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    pub i: usize,
    pub why: Option<String>,
}

/// `goto`'s result (`{ok, why, steps, nodes, region, from}`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GotoResult {
    pub ok: bool,
    pub why: Option<String>,
    pub steps: usize,
    pub nodes: Option<f64>,
    pub region: Option<HashSet<[i32; 3]>>,
    pub from: Option<[i32; 3]>,
}

/// Its parts, for A/B runs (`BUILD_KEEP` = the sum; 0 = none, 1 or unset = all): 1 the goto prologue, 2 `behind`, 4 `temps::release`.
pub fn keep_bits() -> u8 {
    static BITS: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *BITS.get_or_init(|| match std::env::var("BUILD_KEEP").ok().as_deref() {
        None | Some("1") => 7,
        Some(v) => v.parse().unwrap_or(7),
    })
}
fn access_kept() -> bool {
    keep_bits() & 1 != 0
}

/// `goto`'s options (`{goal, cancel, tries, maxNodes, box, lavaCost, maxDrop}` with their defaults; `budgetMs` 4000).
pub struct GotoOpts<'g> {
    pub goal: Option<&'g mut Goal>,
    pub cancel: Cancel,
    pub tries: u32,
    pub max_nodes: f64,
    pub bx: Option<[f64; 6]>,
    pub lava_cost: f64,
    pub max_drop: Option<f64>,
    pub budget_ms: f64,
}
impl Default for GotoOpts<'_> {
    fn default() -> Self {
        GotoOpts {
            goal: None,
            cancel: Cancel::default(),
            tries: 6,
            max_nodes: 40000.0,
            bx: None,
            lava_cost: 0.0,
            max_drop: None,
            budget_ms: 4000.0,
        }
    }
}

/// `flood()`'s result: `{from, cost, placed, complete, at}`.
#[derive(Clone, Debug, PartialEq)]
pub struct FloodResult {
    pub from: [i32; 3],
    pub cost: Vec<([i32; 3], f64)>,
    pub placed: Vec<([i32; 3], f64)>,
    pub complete: bool,
    pub at: f64,
}

/// The last flood's nodes (`this._flood`).
#[derive(Clone, Debug)]
struct FloodMemo {
    from: [i32; 3],
    at: f64,
    nodes: Option<All>,
    temps: f64,
}

/// A way to place (place.js `ways(...)[0]`: the clicked block, its face, the hit point, sneaking, an exact look).
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub n: [i32; 3],
    pub face: &'static str,
    pub hit: [f64; 3],
    pub sneak: bool,
    /// (yaw, pitch)
    pub aim: Option<(f64, f64)>,
}

/// `dig(c, {tool})`: `undefined` (the best tool for the block), `null` (the bare hand), or that stack (its window-0 slot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigTool {
    Auto,
    Hand,
    Slot(i64),
}

/// `click`'s options.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClickOpts {
    pub sneak: bool,
    pub keep_sneak: bool,
    pub aim: Option<(f64, f64)>,
}

const AIRISH: [&str; 6] = [
    "air",
    "cave_air",
    "void_air",
    "water",
    "lava",
    "bubble_column",
];
fn airish(n: &str) -> bool {
    AIRISH.contains(&n)
}

/// A reader factory over the bot's own world.
struct BotMk<'b>(&'b Bot);
impl MkWorld for BotMk<'_> {
    fn mk(&self) -> Box<dyn World + '_> {
        bot_world(self.0)
    }
}

/// canDig through a memo kept by the caller's View (`view.digC`, which planRust's canDig shares with the view).
struct DigMemo<'a> {
    inner: &'a mut dyn Rules,
    memo: &'a mut FxMap<u64, bool>,
}
impl Rules for DigMemo<'_> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        if k != rule::CAN_DIG {
            return self.inner.rule(k, x, y, z);
        }
        let c = ckey(x, y, z);
        if let Some(&v) = self.memo.get(&c) {
            return if v { 1.0 } else { 0.0 };
        }
        let v = self.inner.rule(k, x, y, z);
        let b = v != 0.0 && !v.is_nan();
        self.memo.insert(c, b);
        if b {
            1.0
        } else {
            0.0
        }
    }
}

/// JS `Number.prototype.toFixed(n)` for the trace and the logs (halves of the exact value go up, away from zero).
pub fn to_fixed(x: f64, n: usize) -> String {
    if !x.is_finite() {
        return format!("{x}");
    }
    let neg = x < 0.0;
    let a = x.abs();
    // the exact decimal expansion (a double's fraction has at most 1074 binary digits; 80 decimals is exact for |x| >= 2^-26)
    let exact = format!("{:.*}", n + 80, a);
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let keep = &frac[..n.min(frac.len())];
    let rest = &frac[n.min(frac.len())..];
    let up = rest.as_bytes().first().is_some_and(|&c| c >= b'5');
    let mut digits: Vec<u8> = int.bytes().chain(keep.bytes()).collect();
    if up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let s = String::from_utf8(digits).unwrap_or_default();
    let (ip, fp) = s.split_at(s.len() - n);
    let body = if n == 0 {
        ip.to_string()
    } else {
        format!("{}.{}", if ip.is_empty() { "0" } else { ip }, fp)
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

fn c3(c: [i32; 3]) -> Cell {
    (c[0], c[1], c[2])
}

/// The mover of one bot (move.js `class Mover`).
pub struct Mover<H: MoverHooks> {
    pub io: Arc<Io>,
    pub hooks: H,
    /// the last moves and digs (kept for a death's report)
    pub trace: VecDeque<String>,
    /// the temporary blocks this mover placed: cell -> item
    pub mine: HashMap<Cell, String>,
    mine_set: HashSet<Cell>,
    /// how each was placed ('pillar', 'bridge')
    pub mine_how: HashMap<Cell, &'static str>,
    /// `badPillar` / `badBridge` (the rules' noPillar / noBridge)
    pub facts: MoverFacts,
    /// `lavaCache(bot)`
    pub lava: LavaCache,
    seq: i32,
    lean_from: Option<[i32; 3]>,
    pub walk_back_why: Option<String>,
    pub unpillar_why: Option<String>,
    /// (M5) walks refused for a personal column over the cap
    pub pillar_capped: usize,
    /// why the last `dig` returned false ("refused": mayDig said no; the client's own error; "aborted"; "stays <block>")
    pub dig_why: String,
    /// a copy of the trace for a reader outside the mover's task (build/drive.rs: the pump's death and stall reports)
    pub trace_sink: Option<Arc<std::sync::Mutex<VecDeque<String>>>>,
    behind_log: u32,
    no_start_log: u32,
    diag_at: f64,
    between_at: f64,
    walk_depth: u32,
    flood_memo: Option<FloodMemo>,
}

/// Runs `f` with the planner's kinds over the job's rules of this moment (one synchronous piece).
#[allow(clippy::too_many_arguments)]
fn with_rules<H: MoverHooks, T>(
    bot: &Bot,
    hooks: &H,
    me: &MoverRef<'_>,
    lava: &mut LavaCache,
    drop_mask: u32,
    mut dig_memo: Option<&mut FxMap<u64, bool>>,
    mut goal: Option<&mut Goal>,
    f: impl FnOnce(&mut Kinds<'_>) -> T,
) -> T {
    let pack = pack_of(bot);
    let now = hooks.now(bot);
    let mk = BotMk(bot);
    let t = table_rc(bot);
    let mask = hooks.mask() & !drop_mask;
    let reg = &bot.kit.reg;
    let mut f = Some(f);
    let mut out = None;
    hooks.rules(bot, me, &mut |job: &mut dyn Rules| {
        let Some(f) = f.take() else { return };
        let mut dm;
        let job: &mut dyn Rules = match dig_memo.as_deref_mut() {
            Some(memo) => {
                dm = DigMemo { inner: job, memo };
                &mut dm
            }
            None => job,
        };
        let mut k = Kinds {
            job,
            mk: &mk,
            reg,
            t: t.clone(),
            mask,
            tools: &pack,
            lava: &mut *lava,
            now,
            goal: goal.as_deref_mut(),
        };
        out = Some(f(&mut k));
    });
    match (out, f) {
        (Some(v), _) => v,
        // (the hooks gave no rules: every job rule absent)
        (None, Some(f)) => {
            let mut none = aipcore::world::NoRules;
            let mut k = Kinds {
                job: &mut none,
                mk: &mk,
                reg,
                t,
                mask: 0,
                tools: &pack,
                lava,
                now,
                goal,
            };
            f(&mut k)
        }
        // (f, once taken, returns into `out` in the same call)
        (None, None) => unreachable!("mover: the rules' callback took f and gave nothing"),
    }
}

impl<H: MoverHooks> Mover<H> {
    /// move.js `new Mover(bot, rules, {log})`: the fall guard installed on the bot (once; FG.install).
    pub fn new(io: Arc<Io>, hooks: H) -> Mover<H> {
        {
            let mut b = io.bot();
            if b.act.body.guard.is_none() {
                b.act.body.guard = Some(FallGuard::default());
            }
        }
        Mover {
            io,
            hooks,
            trace: VecDeque::new(),
            mine: HashMap::new(),
            mine_set: HashSet::new(),
            mine_how: HashMap::new(),
            facts: MoverFacts::default(),
            lava: LavaCache::default(),
            seq: 0,
            lean_from: None,
            walk_back_why: None,
            unpillar_why: None,
            dig_why: String::new(),
            pillar_capped: 0,
            trace_sink: None,
            behind_log: 0,
            no_start_log: 0,
            diag_at: 0.0,
            between_at: 0.0,
            walk_depth: 0,
            flood_memo: None,
        }
    }

    // ---- the bot ---------------------------------------------------------------------------------------------------------------------

    fn bot(&self) -> MutexGuard<'_, Bot> {
        self.io.bot()
    }
    /// `Date.now()`
    pub fn now(&self) -> f64 {
        let b = self.bot();
        self.hooks.now(&b)
    }
    async fn sleep(&self, ms: f64) {
        crate::nav::env::sleep_wall(self.io.clone(), ms).await;
    }
    fn feet(&self) -> [i32; 3] {
        feet(&self.bot())
    }
    fn pos(&self) -> [f64; 3] {
        self.bot().act.body.entity.pos
    }
    fn on_ground(&self) -> bool {
        self.bot().act.body.entity.on_ground
    }
    fn set_control(&self, k: Key, v: bool) {
        self.bot().set_control(k, v);
    }
    fn block_at(&self, c: [i32; 3]) -> Option<Blk> {
        block_at(&self.bot(), c[0], c[1], c[2])
    }
    fn name_or(&self, c: [i32; 3]) -> String {
        self.block_at(c).map_or_else(|| "?".into(), |b| b.name)
    }
    fn health(&self) -> f64 {
        self.bot().session.state.health.map_or(0.0, f64::from)
    }
    fn username(&self) -> String {
        self.bot().session.state.username.clone()
    }
    fn max_drop_default(&self) -> f64 {
        if self.health() >= 16.0 {
            6.0
        } else {
            4.0
        }
    }
    fn temp(&self) -> Option<String> {
        self.hooks.temp(&self.bot())
    }
    fn own_temp(&self, c: Cell) -> bool {
        self.hooks.own_temp(&self.bot(), c) == Some(true)
    }
    fn own_pillar(&self, c: Cell) -> bool {
        self.hooks.own_pillar(&self.bot(), c) == Some(true)
    }
    /// `!this.rules.mayDig || this.rules.mayDig(c)`
    fn may_dig(&self, c: Cell) -> bool {
        self.hooks.may_dig(&self.bot(), c) != Some(false)
    }
    fn build_block(&self, c: Cell) -> Option<String> {
        self.hooks.build_block(&self.bot(), c)
    }
    fn temps(&self) -> f64 {
        match self.temp() {
            Some(t) => count_of(&self.bot(), &t),
            None => 0.0,
        }
    }
    fn mine_set(&mut self, c: Cell, item: &str) {
        self.mine.insert(c, item.to_string());
        self.mine_set.insert(c);
    }
    fn mine_delete(&mut self, c: Cell) {
        self.mine.remove(&c);
        self.mine_set.remove(&c);
    }
    fn is_pillar(&self, c: Cell) -> bool {
        self.mine_how.get(&c) == Some(&"pillar")
    }
    fn on_untemp(&mut self, c: Cell) {
        let b = self.io.bot();
        self.hooks.on_untemp(&b, c);
    }
    fn on_temp_fail(&mut self, c: Cell, why: &str) {
        let b = self.io.bot();
        self.hooks.on_temp_fail(&b, c, why);
    }
    fn log(&mut self, line: &str) {
        self.hooks.log(line);
    }
    /// `bot._client.write('block_place', {...})` with this mover's sequence.
    fn block_place(&mut self, n: [i32; 3], face: i32, cursor: [f64; 3]) {
        self.seq += 1;
        let p = play_s::BlockPlace {
            hand: 0,
            location: types::Position {
                x: n[0],
                y: n[1],
                z: n[2],
            },
            direction: face,
            cursor_x: cursor[0] as f32,
            cursor_y: cursor[1] as f32,
            cursor_z: cursor[2] as f32,
            inside_block: false,
            sequence: self.seq,
        };
        self.bot().out.push(play_s::Packet::BlockPlace(p));
    }

    /// A View of this moment (`this.view()` with `memo` as its caches; a fresh memo is `new View(bot, rules)`).
    pub fn with_view<T>(&mut self, memo: &mut ViewMemo, f: impl FnOnce(&mut MView<'_>) -> T) -> T {
        self.with_view_mask(memo, 0, f)
    }
    fn with_view_mask<T>(
        &mut self,
        memo: &mut ViewMemo,
        drop_mask: u32,
        f: impl FnOnce(&mut MView<'_>) -> T,
    ) -> T {
        let b = self.io.bot();
        let me = MoverRef {
            facts: &self.facts,
            mine: &self.mine_set,
        };
        with_rules(
            &b,
            &self.hooks,
            &me,
            &mut self.lava,
            drop_mask,
            None,
            None,
            |k| {
                let (mk, reg, t, mask) = (k.mk, k.reg, k.t.clone(), k.mask);
                let mut v = MView::new(k, mk, reg, t, mask, memo);
                f(&mut v)
            },
        )
    }
    /// `goal(x, y, z)` asked now (outside a search).
    fn goal_at(&mut self, goal: &mut Goal, c: [i32; 3]) -> bool {
        let b = self.io.bot();
        let me = MoverRef {
            facts: &self.facts,
            mine: &self.mine_set,
        };
        with_rules(
            &b,
            &self.hooks,
            &me,
            &mut self.lava,
            0,
            None,
            Some(goal),
            |k| k.rule(rule::GOAL, c[0], c[1], c[2]) != 0.0,
        )
    }

    /// move.js `plan(view, start, goal, h, o)`: the Rust search, one slice per call of the bot's world (sliced as the task says), counted in
    /// [`super::PLANS`]. `drop_mask`: job rules taken out (the diagnosis); `dig_memo`: the caller's View's canDig memo (surface).
    #[allow(clippy::result_large_err)]
    pub async fn plan(
        &mut self,
        start: [i32; 3],
        goal: &mut Goal,
        h: [i32; 3],
        o: &PlanOpts,
        drop_mask: u32,
        mut dig_memo: Option<&mut FxMap<u64, bool>>,
    ) -> Result<Vec<PathNode>, Last> {
        let t0 = self.now();
        plans(|p| {
            p.n += 1;
            p.rust += 1;
        });
        let mut run = {
            let b = self.io.bot();
            PlanRun::new(
                table_rc(&b),
                start,
                h,
                o,
                self.hooks.mask() & !drop_mask,
                &[],
            )
        };
        let sliced = self.io.slices() == Slices::Live;
        let r = loop {
            let s = {
                let b = self.io.bot();
                let me = MoverRef {
                    facts: &self.facts,
                    mine: &self.mine_set,
                };
                let hooks = &self.hooks;
                with_rules(
                    &b,
                    hooks,
                    &me,
                    &mut self.lava,
                    drop_mask,
                    dig_memo.as_deref_mut(),
                    Some(&mut *goal),
                    |k| {
                        let w = bot_world(&b);
                        run.slice(w, k, &mut || hooks.now(&b))
                    },
                )
            };
            match s {
                Sliced::Done(r) => break r,
                Sliced::Yield if sliced => Slice::next(&self.io).await,
                Sliced::Yield => {}
            }
        };
        if !sliced {
            for _ in 0..run.yields() {
                let after = self.io.sig().turns;
                Turn {
                    io: self.io.clone(),
                    after,
                }
                .await;
            }
        }
        let ms = self.now() - t0;
        let failed = r.is_err() && !o.flood;
        plans(|p| {
            p.ms += ms;
            if failed {
                p.failed += 1;
            }
        });
        r
    }

    // ---- reading -----------------------------------------------------------------------------------------------------------------------

    /// move.js `_ownFloor(c)`: does the bot stand on a temporary block of its own at cell c?
    pub fn own_floor(&self, c: Option<[i32; 3]>) -> bool {
        let Some(c) = c else { return false };
        let k = (c[0], c[1] - 1, c[2]);
        self.mine.contains_key(&k) || self.own_temp(k)
    }

    /// move.js `canReach(to, {maxNodes, budgetMs})`: the route's length, or None.
    pub async fn can_reach(
        &mut self,
        to: [i32; 3],
        max_nodes: f64,
        budget_ms: f64,
    ) -> Option<usize> {
        let start = self.feet();
        let temps = self.temps();
        let o = PlanOpts {
            max_nodes,
            temps,
            budget_ms,
            max_drop: self.max_drop_default(),
            ..PlanOpts::default()
        };
        let mut g = move |_: &mut super::GoalCx<'_>, x: i32, y: i32, z: i32| [x, y, z] == to;
        self.plan(start, &mut g, to, &o, 0, None)
            .await
            .ok()
            .map(|r| r.len())
    }
    /// move.js `canReachGoal(goal, to, {maxNodes, budgetMs})`.
    pub async fn can_reach_goal(
        &mut self,
        goal: &mut Goal,
        to: [i32; 3],
        max_nodes: f64,
        budget_ms: f64,
    ) -> Option<usize> {
        let start = self.feet();
        let temps = self.temps();
        let o = PlanOpts {
            max_nodes,
            temps,
            budget_ms,
            max_drop: self.max_drop_default(),
            ..PlanOpts::default()
        };
        self.plan(start, goal, to, &o, 0, None)
            .await
            .ok()
            .map(|r| r.len())
    }

    /// move.js `flood({maxNodes, budgetMs})` (defaults 4000, 250): every cell the bot can get to from where it stands.
    pub async fn flood(&mut self, max_nodes: f64, budget_ms: f64) -> FloodResult {
        let start = self.feet();
        let temps = self.temps();
        let o = PlanOpts {
            max_nodes,
            temps,
            budget_ms,
            max_drop: self.max_drop_default(),
            flood: true,
            ..PlanOpts::default()
        };
        let mut g = |_: &mut super::GoalCx<'_>, _: i32, _: i32, _: i32| false;
        let l = self.plan(start, &mut g, start, &o, 0, None).await;
        let at = self.now();
        let (cost, placed, complete, nodes) = match l {
            Err(l) => {
                let complete = l.region();
                (l.best, l.placed.unwrap_or_default(), complete, l.all)
            }
            // (a flood's goal accepts nothing: never a route)
            Ok(_) => (Vec::new(), Vec::new(), false, None),
        };
        self.flood_memo = Some(FloodMemo {
            from: start,
            at,
            nodes,
            temps,
        });
        FloodResult {
            from: start,
            cost,
            placed,
            complete,
            at,
        }
    }

    /// move.js `_fromFlood(start, to, temps)`: the route to `to` out of the last flood from `start`, or None.
    pub fn from_flood(
        &mut self,
        start: [i32; 3],
        to: [i32; 3],
        temps: f64,
    ) -> Option<Vec<PathNode>> {
        let now = self.now();
        let f = self.flood_memo.as_ref()?;
        let nodes = f.nodes.as_ref()?;
        if f.from != start || now - f.at > 15000.0 || f.temps != temps {
            return None;
        }
        let i = nodes.rec_of(to, false).or_else(|| nodes.rec_of(to, true))?;
        let out = nodes.route(i);
        if out.len() > 1 {
            self.flood_memo = None;
        }
        plans(|p| p.flood += 1);
        Some(out)
    }

    /// move.js `note(what)`: the last moves and digs.
    pub fn note(&mut self, what: &str) {
        let (p, now) = {
            let b = self.bot();
            (b.act.body.entity.pos, self.hooks.now(&b))
        };
        let t = crate::rl::events::iso(now);
        let hms = t.get(11..19).unwrap_or("");
        self.trace.push_back(format!(
            "{hms} {what} @{},{},{}",
            to_fixed(p[0], 1),
            to_fixed(p[1], 1),
            to_fixed(p[2], 1)
        ));
        if self.trace.len() > 14 {
            self.trace.pop_front();
        }
        if let Some(s) = &self.trace_sink {
            *s.lock().unwrap_or_else(|e| e.into_inner()) = self.trace.clone();
        }
    }

    /// The temporary blocks this mover placed, replaced as a whole (drive.js: `m.mine = mv.mine` shares one Map between two movers,
    /// `mv.mine.clear()` at a death).
    pub fn set_mine(&mut self, m: HashMap<Cell, String>) {
        self.mine_set = m.keys().copied().collect();
        self.mine = m;
    }

    // ---- inputs ------------------------------------------------------------------------------------------------------------------------

    /// move.js `look(yaw, pitch)`: the look forced, then 110 ms for the server to have it.
    pub async fn look(&mut self, yaw: f64, pitch: f64) {
        self.bot().look(yaw, pitch, true);
        self.sleep(110.0).await;
    }
    /// move.js `lookAtPoint(p)`: from the eye at `entity.eyeHeight || 1.62`.
    pub async fn look_at_point(&mut self, p: [f64; 3]) {
        let (pos, eh) = {
            let b = self.bot();
            (b.act.body.entity.pos, b.act.body.eye_height)
        };
        let e = [pos[0], pos[1] + if eh != 0.0 { eh } else { 1.62 }, pos[2]];
        let yaw = atan2(-(p[0] - e[0]), -(p[2] - e[2]));
        let pitch = atan2(p[1] - e[1], hypot2(p[0] - e[0], p[2] - e[2]));
        self.look(yaw, pitch).await;
    }

    /// move.js `hold(item)`.
    pub async fn hold(&mut self, item: &str) -> bool {
        let mut b = self.bot();
        if b.inv.held().is_some_and(|h| &*h.name == item) {
            return true;
        }
        let Some(slot) = b
            .inv
            .inventory
            .items()
            .iter()
            .find(|(_, i)| &*i.name == item)
            .map(|(s, _)| *s as i64)
        else {
            return false;
        };
        if b.inv_op(|inv, out| inv.equip(slot, "hand", out)).is_err() {
            return false;
        }
        b.inv.held().is_some_and(|h| &*h.name == item)
    }

    /// move.js `holdNothing()`: an empty hand.
    pub async fn hold_nothing(&mut self) -> bool {
        let free = {
            let b = self.bot();
            if b.inv.held().is_none() {
                return true;
            }
            (0..9).find(|&i| b.inv.inventory.slot(36 + i).is_none())
        };
        if let Some(i) = free {
            self.bot().select(i);
            self.sleep(60.0).await;
            return true;
        }
        let mut b = self.bot();
        let _ = b.inv_op(|inv, out| inv.unequip("hand", out));
        b.inv.held().is_none()
    }

    /// move.js `placeItem(name, c, props)`: true, or why not. The click is found by place.js `ways` (the hooks' [`MoverHooks::ways`]).
    pub async fn place_item(
        &mut self,
        name: &str,
        c: [i32; 3],
        props: &[(String, String)],
    ) -> Result<(), String> {
        if !self.hold(name).await {
            return Err(format!("cannot hold {name}"));
        }
        let me = self.feet();
        let w = {
            let b = self.bot();
            self.hooks
                .ways(&b, name, c, props, me, false)
                .or_else(|| self.hooks.ways(&b, name, c, props, me, true))
        };
        let Some(w) = w else {
            return Err(format!(
                "no face in sight from {},{},{}",
                me[0], me[1], me[2]
            ));
        };
        self.click(
            w.n,
            w.face,
            w.hit,
            ClickOpts {
                sneak: w.sneak,
                keep_sneak: false,
                aim: w.aim,
            },
        )
        .await;
        for _ in 0..10 {
            if self.block_at(c).is_some_and(|b| b.name == name) {
                return Ok(());
            }
            self.sleep(50.0).await;
        }
        let bb = self.block_at(c);
        Err(format!(
            "clicked face {} of {},{},{}, the cell holds {}",
            w.face,
            w.n[0],
            w.n[1],
            w.n[2],
            bb.map_or_else(|| "null".into(), |b| b.name)
        ))
    }

    /// `await bot.dig(block, true)`: Ok when it finished or the server cleared the cell, Err when mineflayer throws (not loaded, not
    /// diggable) or the dig was aborted.
    async fn dig_raw(&self, c: [i32; 3]) -> Result<(), String> {
        let n1 = {
            let mut b = self.bot();
            b.dig(c, true)?;
            b.act.notes.len()
        };
        let ends0 = self.io.sig().ends;
        loop {
            {
                let b = self.bot();
                if let Some(Note::Dig(d, _)) = b.act.notes.get(n1) {
                    return match d {
                        crate::act::digger::Done::Aborted => Err("aborted".into()),
                        _ => Ok(()),
                    };
                }
                if b.act.digger.target() != Some(c) {
                    // (the notes were taken by someone else: the dig is over)
                    return Ok(());
                }
            }
            if self.io.sig().ends > ends0 {
                return Err("the bot ended".into());
            }
            let after = self.io.sig().ticks;
            NextTick {
                io: self.io.clone(),
                after,
            }
            .await;
        }
    }

    /// move.js `dig(c, {tool})`: break the block at c with the tool its material asks for (the best tier carried), the bare hand, or a
    /// given stack. True when the cell is empty afterwards.
    pub async fn dig(&mut self, c: [i32; 3], want: DigTool) -> bool {
        let block = self.block_at(c);
        if let Some(b) = &block {
            let w = format!("dig {} {},{},{}", b.name, c[0], c[1], c[2]);
            self.note(&w);
        }
        self.dig_why.clear();
        let Some(block) = block else { return true };
        if airish(&block.name) {
            return true;
        }
        if !self.may_dig(c3(c)) {
            self.dig_why = "refused".into();
            return false;
        }
        {
            let mut b = self.bot();
            let tool: Option<i64> = match want {
                DigTool::Auto => {
                    let items: Vec<(usize, String, i32)> = b
                        .inv
                        .inventory
                        .items()
                        .iter()
                        .map(|(s, i)| (*s, i.name.to_string(), i.id))
                        .collect();
                    let pack: Vec<(String, i32)> =
                        items.iter().map(|(_, n, id)| (n.clone(), *id)).collect();
                    let def = b.kit.reg.block_of_state(block.state);
                    def.and_then(|d| tool_for(&pack, &d.material, &d.name))
                        .map(|i| items[i].0 as i64)
                }
                DigTool::Hand => None,
                DigTool::Slot(s) => Some(s),
            };
            let held = b.inv.held().map(|i| i.name.to_string());
            if want == DigTool::Hand
                && held.as_deref().is_some_and(|h| {
                    ["_pickaxe", "_axe", "_shovel", "_hoe", "shears", "_sword"]
                        .iter()
                        .any(|s| h.ends_with(s))
                })
            {
                let _ = b.inv_op(|inv, out| inv.unequip("hand", out));
            }
            if let Some(slot) = tool {
                let tname = b.inv.inventory.slot(slot).map(|i| i.name.to_string());
                let held = b.inv.held().map(|i| i.name.to_string());
                if held.is_none() || held != tname {
                    let _ = b.inv_op(|inv, out| inv.equip(slot, "hand", out));
                }
            }
        }
        if let Err(e) = self.dig_raw(c).await {
            // (TASK-097 M4: why digs of the bot's own temporary block fail; the reason joins the ledger's failure key)
            self.dig_why = e.chars().take(24).collect();
            return false;
        }
        let after = self.block_at(c);
        let gone = match &after {
            None => true,
            Some(a) => airish(&a.name) || (!a.block_box && a.name != block.name),
        };
        // (JS `after.boundingBox === 'empty'`: a state's box is 'block' or 'empty')
        if gone {
            let b = self.io.bot();
            self.hooks.on_dug(&b, c3(c), &block.name);
        } else {
            self.dig_why = format!("stays {}", after.as_ref().map_or("?", |a| a.name.as_str()));
        }
        gone
    }

    /// move.js `surface(cancel)`: under water with little air, to the nearest cell where the head is in the air, by the shortest plan.
    pub async fn surface(&mut self, cancel: &Cancel) -> bool {
        let mut memo = ViewMemo::default();
        let f = self.feet();
        let out = self.with_view(&mut memo, |v| {
            let mut out: Vec<([i32; 3], f64)> = Vec::new();
            for dy in -2..=6 {
                for dx in -6..=6 {
                    for dz in -6..=6 {
                        let (x, y, z) = (f[0] + dx, f[1] + dy, f[2] + dz);
                        let hk = v.kind(x, y + 1, z);
                        if v.free(x, y, z)
                            && hk == Kind::Free
                            && (v.stands(x, y - 1, z)
                                || v.kind(x, y, z) == Kind::Water
                                || v.kind(x, y - 1, z) == Kind::Water)
                        {
                            let d = f64::from(dx.abs())
                                + f64::from(dy.abs()) * 0.5
                                + f64::from(dz.abs());
                            out.push(([x, y, z], d));
                        }
                    }
                }
            }
            out.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            out
        });
        let line = format!(
            "{}: out of breath at {},{},{}: to air ({} cells)",
            self.username(),
            f[0],
            f[1],
            f[2],
            out.len()
        );
        self.log(&line);
        for (c, _) in out.iter().take(4) {
            let c = *c;
            let mut g = move |_: &mut super::GoalCx<'_>, x: i32, y: i32, z: i32| [x, y, z] == c;
            let o = PlanOpts {
                max_nodes: 4000.0,
                temps: 0.0,
                ..PlanOpts::default()
            };
            // (the same View for every plan: its canDig memo with it)
            let route = self.plan(f, &mut g, c, &o, 0, Some(memo.dig_memo())).await;
            let Ok(route) = route else { continue };
            let end = route.len() - 1;
            self.follow(&route, 1, end, cancel, false).await;
            let (wet, oxy) = {
                let b = self.bot();
                (b.act.body.entity.in_water, b.session.state.oxygen_level)
            };
            if !wet || oxy.is_some_and(|o| o > 12.0) {
                return true;
            }
        }
        self.set_control(Key::Jump, true);
        self.sleep(2500.0).await;
        self.set_control(Key::Jump, false);
        false
    }

    /// move.js `lean(dx, dz)`: sneak to the edge of the bot's cell toward (dx, dz) and lean over it.
    pub async fn lean(&mut self, dx: i32, dz: i32) {
        let f = self.feet();
        let edge = [
            f64::from(f[0]) + 0.5 + f64::from(dx) * LEAN,
            f64::from(f[2]) + 0.5 + f64::from(dz) * LEAN,
        ];
        self.lean_from = Some(f);
        self.set_control(Key::Sneak, true);
        for _ in 0..60 {
            let p = self.pos();
            let (ex, ez) = (edge[0] - p[0], edge[1] - p[2]);
            if ex * f64::from(dx) + ez * f64::from(dz) < 0.04 {
                break;
            }
            {
                let mut b = self.bot();
                b.look(atan2(-f64::from(dx), -f64::from(dz)), 0.0, true);
                b.set_control(Key::Forward, true);
            }
            self.sleep(50.0).await;
        }
        self.set_control(Key::Forward, false);
        self.sleep(150.0).await;
    }
    /// move.js `unlean()`: back to the cell it leaned from.
    pub async fn unlean(&mut self) {
        let f = self.lean_from.take().unwrap_or_else(|| self.feet());
        self.walk_to(f, false, true, 1500.0).await;
        self.set_control(Key::Sneak, false);
    }

    /// move.js `click(n, face, hit, {sneak, keepSneak, aim})`: a vanilla use packet on face `face` of block n at point `hit`.
    pub async fn click(&mut self, n: [i32; 3], face: &str, hit: [f64; 3], o: ClickOpts) {
        if o.sneak {
            self.set_control(Key::Sneak, true);
            self.sleep(60.0).await;
        }
        match o.aim {
            Some((yaw, pitch)) => self.look(yaw, pitch).await,
            None => self.look_at_point(hit).await,
        }
        let cur = [
            hit[0] - f64::from(n[0]),
            hit[1] - f64::from(n[1]),
            hit[2] - f64::from(n[2]),
        ];
        self.block_place(n, sight::face_num(face), cur);
        self.bot().swing_arm();
        self.sleep(120.0).await;
        if o.sneak && !o.keep_sneak {
            self.set_control(Key::Sneak, false);
            self.sleep(60.0).await;
        }
    }

    /// move.js `walkTo(c, {jump, sneak, timeout})` (timeout 2500): walk the body to the centre of cell c with the bot's physics.
    pub async fn walk_to(&mut self, c: [i32; 3], jump: bool, sneak: bool, timeout: f64) -> bool {
        let t0 = self.now();
        let (tx, tz) = (f64::from(c[0]) + 0.5, f64::from(c[2]) + 0.5);
        self.set_control(Key::Sneak, sneak);
        let arrived = loop {
            let (p, og, pitch) = {
                let b = self.bot();
                let e = &b.act.body.entity;
                (e.pos, e.on_ground, e.pitch)
            };
            let (dx, dz) = (tx - p[0], tz - p[2]);
            let d = hypot2(dx, dz);
            if d < 0.18 && (p[1] - f64::from(c[1])).abs() < 0.6 && og {
                break true;
            }
            if self.now() - t0 > timeout {
                break false;
            }
            {
                let mut b = self.bot();
                b.look(atan2(-dx, -dz), pitch, true);
                b.set_control(Key::Forward, d > 0.12);
                b.set_control(Key::Sprint, false);
                let og = b.act.body.entity.on_ground;
                b.set_control(Key::Jump, jump && og && p[1] < f64::from(c[1]) - 0.5);
            }
            self.sleep(50.0).await;
        };
        {
            let mut b = self.bot();
            b.set_control(Key::Forward, false);
            b.set_control(Key::Jump, false);
            b.set_control(Key::Sneak, false);
        }
        if !arrived {
            return false;
        }
        for _ in 0..10 {
            let v = self.bot().act.body.entity.vel;
            if hypot2(v[0], v[2]) <= 0.02 {
                break;
            }
            self.sleep(50.0).await;
        }
        true
    }

    /// Up or down a scaffolding column to feet height `y` (TASK-090): jump rises, sneak sinks, the body kept on the column's centre; it ends
    /// standing on the stable top of the block under the feet (inside the column or on its top).
    pub async fn climb_to(&mut self, y: i32, timeout: f64) -> bool {
        let t0 = self.now();
        let (cx, cz) = {
            let p = self.bot().act.body.entity.pos;
            (p[0].floor() + 0.5, p[2].floor() + 0.5)
        };
        let ty = f64::from(y);
        let ok = loop {
            let (p, pitch) = {
                let b = self.bot();
                (b.act.body.entity.pos, b.act.body.entity.pitch)
            };
            let up = p[1] < ty + 0.05;
            let down = p[1] > ty + 0.2;
            if !up && !down {
                break true;
            }
            if self.now() - t0 > timeout {
                break false;
            }
            {
                let mut b = self.bot();
                let (dx, dz) = (cx - p[0], cz - p[2]);
                let off = hypot2(dx, dz) > 0.15;
                if off {
                    b.look(atan2(-dx, -dz), pitch, true);
                }
                b.set_control(Key::Forward, off);
                b.set_control(Key::Sprint, false);
                b.set_control(Key::Jump, up);
                b.set_control(Key::Sneak, down);
            }
            self.sleep(50.0).await;
        };
        {
            let mut b = self.bot();
            b.set_control(Key::Forward, false);
            b.set_control(Key::Jump, false);
            b.set_control(Key::Sneak, false);
        }
        if !ok {
            return false;
        }
        for _ in 0..10 {
            let (og, vy) = {
                let b = self.bot();
                (b.act.body.entity.on_ground, b.act.body.entity.vel[1])
            };
            if og && vy.abs() < 0.01 {
                break;
            }
            self.sleep(50.0).await;
        }
        self.feet()[1] == y
    }

    /// move.js `_temp(c, how, item)`: a temporary block this mover is about to put at c, registered before the click.
    fn temp_at(&mut self, c: [i32; 3], how: &'static str, item: &str) {
        self.mine_set(c3(c), item);
        self.mine_how.insert(c3(c), how);
        let b = self.io.bot();
        self.hooks.on_temp(&b, c3(c), how, item);
    }

    /// move.js `pillar(c)`: jump and put the temporary block into the cell the feet leave.
    pub async fn pillar(&mut self, c: &PathNode) -> bool {
        let below = [c.x, c.y - 1, c.z];
        let own = if !c.temp_only {
            self.build_block(c3(below))
        } else {
            None
        };
        let Some(item) = own.clone().or_else(|| self.temp()) else {
            return false;
        };
        if !self.hold(&item).await {
            return false;
        }
        let p = self.pos();
        if hypot2(
            f64::from(below[0]) + 0.5 - p[0],
            f64::from(below[2]) + 0.5 - p[2],
        ) > 0.2
        {
            self.walk_to(below, false, true, 1500.0).await;
        }
        let yaw = self.bot().act.body.entity.yaw;
        self.look(yaw, -PI / 2.0).await;
        let under = self.block_at([below[0], below[1] - 1, below[2]]);
        let sneak = under.is_some_and(|u| crate::build::vanilla::interactive(&u.name));
        if sneak {
            self.set_control(Key::Sneak, true);
            self.sleep(60.0).await;
        }
        self.set_control(Key::Jump, true);
        let mut placed = false;
        let mut i = 0;
        while i < 30 && !placed {
            i += 1;
            self.sleep(50.0).await;
            let (pos, vel) = {
                let b = self.bot();
                (b.act.body.entity.pos, b.act.body.entity.vel)
            };
            if pos[1] > f64::from(below[1]) + 1.12 && vel[1] > -0.2 {
                let sup_c = [below[0], below[1] - 1, below[2]];
                let into = {
                    let b = self.bot();
                    match block_at(&b, sup_c[0], sup_c[1], sup_c[2]) {
                        None => sup_c,
                        Some(s) if !s.block_box || placeable_state(&b.kit.table, s.state) => sup_c,
                        Some(_) => below,
                    }
                };
                if own.is_none() {
                    self.temp_at(into, "pillar", &item);
                }
                self.block_place(sup_c, 1, [0.5, 1.0, 0.5]);
                self.bot().swing_arm();
                placed = true;
            }
        }
        self.set_control(Key::Jump, false);
        for _ in 0..30 {
            self.sleep(50.0).await;
            let (og, y) = {
                let b = self.bot();
                (b.act.body.entity.on_ground, b.act.body.entity.pos[1])
            };
            if og && y >= f64::from(c.y) - 0.01 {
                break;
            }
        }
        if sneak {
            self.set_control(Key::Sneak, false);
        }
        self.feet()[1] == c.y
    }

    /// move.js `step(prev, s)`: one planned step from the cell before it.
    pub async fn step(&mut self, prev: &PathNode, s: &PathNode) -> StepResult {
        for d in s.dig.clone().unwrap_or_default() {
            if !self.dig(d, DigTool::Auto).await {
                return StepResult::no(format!("dig {},{},{}", d[0], d[1], d[2]));
            }
        }
        match s.mv {
            Move::Walk => {
                if self.walk_to(s.cell(), false, false, 2500.0).await {
                    StepResult::ok()
                } else {
                    StepResult::no("walk")
                }
            }
            Move::Up => {
                if self.walk_to(s.cell(), true, false, 2500.0).await {
                    StepResult::ok()
                } else {
                    StepResult::no("up")
                }
            }
            Move::Drop => {
                let cols = [(s.x, s.z, Some(f64::from(prev.y - s.y) + 0.5))];
                let prev_allow = self.guard_open(&cols);
                let ok = self.walk_to(s.cell(), false, false, 3500.0).await;
                self.guard_close(prev_allow);
                if ok {
                    StepResult::ok()
                } else {
                    StepResult::no("drop")
                }
            }
            Move::Down => {
                for _ in 0..30 {
                    if self.feet()[1] <= s.y {
                        break;
                    }
                    self.sleep(50.0).await;
                }
                if self.feet()[1] == s.y {
                    StepResult::ok()
                } else {
                    StepResult::no("down")
                }
            }
            Move::Pillar => {
                {
                    let b = self.io.bot();
                    self.hooks.on_pillar(&b, s);
                }
                if self.pillar(s).await {
                    return StepResult::ok();
                }
                let until = self.now() + 45000.0;
                self.facts
                    .bad_pillar
                    .insert((prev.x, prev.y, prev.z), until);
                StepResult::no(format!(
                    "pillar (in {}, under {}, over the head {})",
                    self.name_or([prev.x, prev.y, prev.z]),
                    self.name_or([prev.x, prev.y - 1, prev.z]),
                    self.name_or([prev.x, prev.y + 2, prev.z])
                ))
            }
            Move::Bridge => self.bridge(prev, s).await,
            Move::Sink => self.sink(prev, s).await,
            Move::Climb => {
                if s.x != prev.x || s.z != prev.z {
                    if self.walk_to(s.cell(), false, false, 2500.0).await {
                        StepResult::ok()
                    } else {
                        StepResult::no("climb in")
                    }
                } else if self
                    .climb_to(s.y, 2000.0 + 400.0 * f64::from((s.y - prev.y).abs()))
                    .await
                {
                    StepResult::ok()
                } else {
                    StepResult::no(format!("climb to {}", s.y))
                }
            }
            Move::Swim | Move::Start => {
                StepResult::no(format!("unknown move {}", super::move_name(s.mv)))
            }
        }
    }

    fn guard_open(&self, cols: &[(i32, i32, Option<f64>)]) -> Option<Allow> {
        let mut b = self.bot();
        b.act.body.guard.as_mut().map(|g| g.open(cols))
    }
    fn guard_close(&self, prev: Option<Allow>) {
        if let Some(prev) = prev {
            let mut b = self.bot();
            if let Some(g) = b.act.body.guard.as_mut() {
                g.close(prev);
            }
        }
    }

    /// The bridge move of `step`: sneak out over the edge, click the support's side face toward the gap, then walk onto the new block.
    async fn bridge(&mut self, prev: &PathNode, s: &PathNode) -> StepResult {
        let (dx, dz) = (s.x - prev.x, s.z - prev.z);
        let Some(place) = s.place else {
            return StepResult::no("bridge place");
        };
        let own = self.build_block(c3(place));
        let Some(item) = own.clone().or_else(|| self.temp()) else {
            return StepResult::no("bridge: no temporary block");
        };
        if !self.hold(&item).await {
            return StepResult::no("bridge: no temporary block");
        }
        let top_of = |b: Option<Blk>| {
            b.filter(|b| !b.shapes.is_empty()).map_or(1.0, |b| {
                b.shapes
                    .iter()
                    .fold(f64::NEG_INFINITY, |m, q| aipcore::jsmath::max(m, q[4]))
            })
        };
        let top0 = top_of(self.block_at([prev.x, prev.y - 1, prev.z]));
        let lean = bridge_lean(top0);
        let edge = [
            f64::from(prev.x) + 0.5 + f64::from(dx) * lean,
            f64::from(prev.z) + 0.5 + f64::from(dz) * lean,
        ];
        let (fdx, fdz) = (f64::from(dx), f64::from(dz));
        self.set_control(Key::Sneak, true);
        // (the JS try block: an early return carries its result through the finally)
        let early: Option<StepResult> = 'body: {
            for _ in 0..60 {
                let p = self.pos();
                let (ex, ez) = (edge[0] - p[0], edge[1] - p[2]);
                if (ex * fdx + ez * fdz).abs() < 0.04 || (ex * fdx + ez * fdz) < 0.0 {
                    break;
                }
                {
                    let mut b = self.bot();
                    b.look(atan2(-fdx, -fdz), 0.0, true);
                    b.set_control(Key::Forward, true);
                }
                self.sleep(50.0).await;
            }
            self.set_control(Key::Forward, false);
            self.sleep(150.0).await;
            let p = self.pos();
            let eye = [p[0], p[1] + 1.27, p[2]];
            let sup = [prev.x, prev.y - 1, prev.z];
            let face = if dx > 0 {
                "east"
            } else if dx < 0 {
                "west"
            } else if dz > 0 {
                "south"
            } else {
                "north"
            };
            let plane = [
                f64::from(sup[0]) + 0.5 + fdx * 0.4999,
                0.0,
                f64::from(sup[2]) + 0.5 + fdz * 0.4999,
            ];
            let stop = top_of(self.block_at(sup));
            let hit = [
                if dx != 0 {
                    plane[0]
                } else {
                    f64::from(sup[0]) + 0.5
                },
                f64::from(sup[1]) + aipcore::jsmath::min(0.5, stop / 2.0),
                if dz != 0 {
                    plane[2]
                } else {
                    f64::from(sup[2]) + 0.5
                },
            ];
            let r = {
                let b = self.bot();
                let mut w = bot_world(&b);
                sight::ray_first(
                    &mut BotWorld {
                        w: &mut *w,
                        reg: &b.kit.reg,
                    },
                    eye,
                    hit,
                )
            };
            if r.is_none_or(|r| r.cell != sup) {
                let until = self.now() + 60000.0;
                self.facts
                    .bad_bridge
                    .insert(((prev.x, prev.y, prev.z), s.x, s.z), until);
                let ray = match r {
                    Some(r) => format!(
                        "hit {} at {},{},{}",
                        self.name_or(r.cell),
                        r.cell[0],
                        r.cell[1],
                        r.cell[2]
                    ),
                    None => "hit nothing".into(),
                };
                break 'body Some(StepResult::no(format!(
                    "bridge: the support side is not in sight (support {}, the ray {}, eye {},{},{})",
                    self.name_or(sup),
                    ray,
                    to_fixed(eye[0], 2),
                    to_fixed(eye[1], 2),
                    to_fixed(eye[2], 2)
                )));
            }
            self.look_at_point(hit).await;
            if own.is_none() {
                self.temp_at(place, "bridge", &item);
            }
            let cur = [
                hit[0] - f64::from(sup[0]),
                hit[1] - f64::from(sup[1]),
                hit[2] - f64::from(sup[2]),
            ];
            self.block_place(sup, sight::face_num(face), cur);
            self.bot().swing_arm();
            self.sleep(200.0).await;
            None
        };
        // finally
        self.set_control(Key::Forward, false);
        if self.block_at(place).is_none_or(|nb| !nb.block_box) {
            self.walk_to(prev.cell(), false, true, 1500.0).await;
        }
        self.set_control(Key::Sneak, false);
        if let Some(r) = early {
            return r;
        }
        if self.block_at(place).is_none_or(|bb| !bb.block_box) {
            return StepResult::no("bridge place");
        }
        if self.walk_to(s.cell(), false, false, 2500.0).await {
            StepResult::ok()
        } else {
            StepResult::no("bridge walk")
        }
    }

    /// move.js `sink(prev, s)`: a temporary block under the block the bot stands on, then that block dug; the bot lands one lower.
    pub async fn sink(&mut self, prev: &PathNode, s: &PathNode) -> StepResult {
        let (Some(under), Some(cell)) = (s.sink, s.place) else {
            return StepResult::no("sink: nothing placed under the floor");
        };
        let Some(item) = self.temp() else {
            return StepResult::no("sink: no temporary block");
        };
        if !self.hold(&item).await {
            return StepResult::no("sink: no temporary block");
        }
        self.walk_to(prev.cell(), false, true, 1500.0).await;
        self.set_control(Key::Sneak, true);
        let r: Option<StepResult> = 'body: {
            let yaw = self.bot().act.body.entity.yaw;
            self.look(yaw, -PI / 2.0).await;
            self.temp_at(cell, "pillar", &item);
            self.block_place(under, 0, [0.5, 0.0, 0.5]);
            self.bot().swing_arm();
            let mut placed = false;
            let mut i = 0;
            while i < 20 && !placed {
                i += 1;
                self.sleep(50.0).await;
                placed = self.block_at(cell).is_some_and(|nb| nb.block_box);
            }
            if !placed {
                self.on_temp_fail(c3(cell), "sink: the server placed nothing under the floor");
                break 'body Some(StepResult::no("sink: nothing placed under the floor"));
            }
            if !self.dig(under, DigTool::Auto).await {
                break 'body Some(StepResult::no(format!(
                    "sink: dig {},{},{}",
                    under[0], under[1], under[2]
                )));
            }
            for _ in 0..30 {
                if self.feet()[1] <= s.y {
                    break;
                }
                self.sleep(50.0).await;
            }
            None
        };
        self.set_control(Key::Sneak, false);
        if let Some(r) = r {
            return r;
        }
        let ok = self.feet()[1] == s.y;
        plans(|p| if ok { p.sinks += 1 } else { p.sink_failed += 1 });
        if ok {
            StepResult::ok()
        } else {
            StepResult::no("sink: did not come down")
        }
    }

    /// move.js `follow(route, i0, i1, cancel, opts)`: a run of ground moves without stopping, the planned drops' columns open to the fall
    /// guard while it is walked.
    pub async fn follow(
        &mut self,
        route: &[PathNode],
        i0: usize,
        i1: usize,
        cancel: &Cancel,
        breath: bool,
    ) -> Walk {
        let mut drops = Vec::new();
        for k in i0.max(1)..=i1 {
            if route[k].mv == Move::Drop {
                drops.push((
                    route[k].x,
                    route[k].z,
                    Some(f64::from(route[k - 1].y - route[k].y) + 0.5),
                ));
            }
        }
        if drops.is_empty() {
            return self.follow_in(route, i0, i1, cancel, breath).await;
        }
        let prev = self.guard_open(&drops);
        let r = self.follow_in(route, i0, i1, cancel, breath).await;
        self.guard_close(prev);
        r
    }

    async fn follow_in(
        &mut self,
        route: &[PathNode],
        i0: usize,
        i1: usize,
        cancel: &Cancel,
        breath: bool,
    ) -> Walk {
        let cells: Vec<[i32; 3]> = {
            let mut seen = HashSet::new();
            let mut v = Vec::new();
            for c in &route[i0.saturating_sub(1)..=i1] {
                if seen.insert(c.cell()) {
                    v.push(c.cell());
                }
            }
            v
        };
        let has = |c: [i32; 3]| cells.contains(&c);
        let mut i = i0;
        let mut t0 = self.now();
        let mut stuck = 0u32;
        let mut last_d = f64::INFINITY;
        // (the JS View of the walk: its cells, lava and canDig cleared every tick, deadly kept)
        let mut memo = ViewMemo::default();
        let ret: Option<Walk> = 'body: {
            while i <= i1 && !cancel.is_set() {
                let c = route[i].clone();
                let last = i == i1;
                let (p, og, wet, oxy) = {
                    let b = self.bot();
                    let e = &b.act.body.entity;
                    (e.pos, e.on_ground, e.in_water, b.session.state.oxygen_level)
                };
                let (dx, dz) = (f64::from(c.x) + 0.5 - p[0], f64::from(c.z) + 0.5 - p[2]);
                let d = hypot2(dx, dz);
                let f = self.feet();
                if og
                    && !has(f)
                    && !has([f[0], f[1] - 1, f[2]])
                    && !cells.iter().any(|k| {
                        (k[0] - f[0]).abs() <= 1
                            && (k[2] - f[2]).abs() <= 1
                            && (k[1] - f[1]).abs() <= 1
                    })
                {
                    break 'body Some(Walk {
                        i,
                        why: Some(format!("off the route at {},{},{}", f[0], f[1], f[2])),
                    });
                }
                memo.clear_cells();
                memo.clear_lava();
                memo.clear_dig();
                if breath && wet && oxy.is_some_and(|o| o <= 8.0) {
                    break 'body Some(Walk {
                        i,
                        why: Some("out of breath".into()),
                    });
                }
                if matches!(c.mv, Move::Walk | Move::Up | Move::Drop) {
                    let q = self.block_at([c.x, c.y - 1, c.z]);
                    if q.is_some_and(|q| (!q.block_box || q.name == "lava") && q.name != "water") {
                        break 'body Some(Walk {
                            i,
                            why: Some(format!("the floor at {},{},{} is gone", c.x, c.y - 1, c.z)),
                        });
                    }
                }
                if [0, 1, -1].iter().any(|&dy| {
                    self.block_at([c.x, c.y + dy, c.z])
                        .is_some_and(|q| matches!(q.name.as_str(), "lava" | "fire" | "soul_fire"))
                }) {
                    break 'body Some(Walk {
                        i,
                        why: Some(format!("lava at {},{},{}", c.x, c.y, c.z)),
                    });
                }
                if d < if last { 0.15 } else { 0.35 }
                    && ((p[1] - f64::from(c.y)).abs() < 0.6
                        || (wet && c.mv == Move::Swim && (p[1] - f64::from(c.y)).abs() < 1.0))
                {
                    i += 1;
                    t0 = self.now();
                    stuck = 0;
                    last_d = f64::INFINITY;
                    continue;
                }
                if self.now() - t0 > 4000.0 {
                    let nm = |s: &Self, dy: i32| s.name_or([c.x, c.y + dy, c.z]);
                    break 'body Some(Walk {
                        i,
                        why: Some(format!(
                            "no progress toward {},{},{} ({}; there {}/{}/{}; bot at {},{},{} ground {})",
                            c.x,
                            c.y,
                            c.z,
                            super::move_name(c.mv),
                            nm(self, -1),
                            nm(self, 0),
                            nm(self, 1),
                            to_fixed(p[0], 1),
                            to_fixed(p[1], 1),
                            to_fixed(p[2], 1),
                            og
                        )),
                    });
                }
                if d > last_d - 0.005 {
                    stuck += 1;
                } else {
                    stuck = 0;
                }
                last_d = d;
                {
                    let mut b = self.bot();
                    b.look(atan2(-dx, -dz), 0.0, true);
                    b.set_control(Key::Forward, true);
                    b.set_control(Key::Sprint, false);
                }
                let up = c.y > f[1] && c.mv == Move::Up;
                let nx = route.get(i + 1).cloned();
                let pv = if i > 0 {
                    route.get(i - 1).cloned()
                } else {
                    None
                };
                let turn = match (&nx, &pv) {
                    (Some(nx), Some(pv)) => nx.x - c.x != c.x - pv.x || nx.z - c.z != c.z - pv.z,
                    _ => true,
                };
                let (room, why_room, hot, fatal, edgy) = self.with_view(&mut memo, |v| {
                    // (the jump's room: only when it is asked, as the JS && chain)
                    let mut room = true;
                    let mut why_room = String::new();
                    if up && d < 1.4 && og {
                        let blocked = !v.free(f[0], f[1] + 2, f[2])
                            || !v.fits(c.x, c.y, c.z)
                            || !v.stands(c.x, c.y - 1, c.z);
                        if blocked {
                            room = false;
                            why_room = format!(
                                "no room to jump to {},{},{} (over the head {}, there {}/{} on {})",
                                c.x,
                                c.y,
                                c.z,
                                v.name_or(f[0], f[1] + 2, f[2]),
                                v.name_or(c.x, c.y, c.z),
                                v.name_or(c.x, c.y + 1, c.z),
                                v.name_or(c.x, c.y - 1, c.z)
                            );
                        }
                    }
                    if !room {
                        return (room, why_room, false, false, false);
                    }
                    let hot = [[1, 0], [-1, 0], [0, 1], [0, -1]].iter().any(|[dx, dz]| {
                        lava_at(v, c.x + dx, c.y - 1, c.z + dz)
                            || lava_at(v, c.x + dx, c.y, c.z + dz)
                    });
                    let fatal = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]]
                        .iter()
                        .any(|[dx, dz]| {
                            v.free(c.x + dx, c.y - 1, c.z + dz)
                                && v.deadly(c.x + dx, c.y - 1, c.z + dz)
                        });
                    // careful = not drop / swim && c.y >= f.y && (hot || fatal || ((last || turn) && d < 1.2 && (isEdgy(c) || isEdgy(f))))
                    let pre = c.mv != Move::Drop && c.mv != Move::Swim && c.y >= f[1];
                    let edgy = pre
                        && !(hot || fatal)
                        && (last || turn)
                        && d < 1.2
                        && (is_edgy(v, c.cell()) || is_edgy(v, f));
                    (room, why_room, hot, fatal, edgy)
                });
                if !room {
                    break 'body Some(Walk {
                        i,
                        why: Some(why_room),
                    });
                }
                let og_now = self.on_ground();
                let jump = if wet {
                    c.y >= f[1]
                } else {
                    (up && d < 1.4 && og_now) || (stuck > 6 && og_now && c.y >= f[1])
                };
                let careful = c.mv != Move::Drop
                    && c.mv != Move::Swim
                    && c.y >= f[1]
                    && (hot || fatal || edgy);
                {
                    let mut b = self.bot();
                    b.set_control(Key::Jump, jump);
                    b.set_control(
                        Key::Sneak,
                        careful || (last && d < 0.6 && c.mv != Move::Drop && c.y >= f[1]),
                    );
                }
                self.sleep(50.0).await;
            }
            None
        };
        {
            let mut b = self.bot();
            for k in [Key::Forward, Key::Jump, Key::Sneak, Key::Sprint] {
                b.set_control(k, false);
            }
        }
        if let Some(r) = ret {
            return r;
        }
        for _ in 0..10 {
            let v = self.bot().act.body.entity.vel;
            if hypot2(v[0], v[2]) <= 0.03 {
                break;
            }
            self.sleep(50.0).await;
        }
        Walk { i, why: None }
    }

    // ---- columns ---------------------------------------------------------------------------------------------------------------------

    /// move.js `walkBack(cancel)`: standing beside the top of its own pillar, back onto it, its own bridge block dug from there, and the
    /// pillar dug down as the bot comes down. The blocks dug, 0 when it is not standing so.
    pub async fn walk_back(&mut self, cancel: &Cancel) -> usize {
        let f = self.feet();
        let own = |s: &Self, x: i32, y: i32, z: i32| {
            s.mine.contains_key(&(x, y, z)) || s.own_temp((x, y, z))
        };
        self.walk_back_why = None;
        let under = (f[0], f[1] - 1, f[2]);
        if own(self, under.0, under.1, under.2) && self.is_pillar(under) {
            return 0;
        }
        let floor_own = own(self, under.0, under.1, under.2);
        let mut memo = ViewMemo::default();
        let mut why = String::from("no pillar top of its own beside it");
        for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let t = [f[0] + dx, f[1], f[2] + dz];
            let tb = (t[0], t[1] - 1, t[2]);
            let pil = self.is_pillar(tb) || self.own_pillar(tb);
            if !pil {
                continue;
            }
            let (fits, names) = self.with_view(&mut memo, |v| {
                let fits = v.fits(t[0], t[1], t[2]);
                (
                    fits,
                    (v.name_or(t[0], t[1], t[2]), v.name_or(t[0], t[1] + 1, t[2])),
                )
            });
            if !fits {
                why = format!(
                    "the pillar top {},{},{} is not free ({} / {})",
                    t[0], t[1], t[2], names.0, names.1
                );
                continue;
            }
            if !own(self, t[0], t[1] - 2, t[2])
                && !self.with_view(&mut memo, |v| v.stands(t[0], t[1] - 2, t[2]))
            {
                why = "a one-block pillar over a gap".into();
                continue;
            }
            if !self.walk_to(t, false, true, 2000.0).await
                && !self.walk_to(t, false, false, 2000.0).await
            {
                let p = self.pos();
                self.walk_back_why = Some(format!(
                    "the walk onto {},{},{} did not arrive (at {},{},{})",
                    t[0],
                    t[1],
                    t[2],
                    to_fixed(p[0], 2),
                    to_fixed(p[1], 2),
                    to_fixed(p[2], 2)
                ));
                return 0;
            }
            let b = [f[0], f[1] - 1, f[2]];
            let mut no = |_: &mut super::GoalCx<'_>, _: i32, _: i32, _: i32| false;
            if !floor_own {
                return self.unpillar(None, &mut no, cancel, false).await;
            }
            if self.dig(b, DigTool::Auto).await {
                self.mine_delete(c3(b));
                self.mine_how.remove(&c3(b));
                self.on_untemp(c3(b));
            } else {
                let w = format!("walk back: dig failed ({})", self.dig_why);
                self.on_temp_fail(c3(b), &w);
            }
            return 1 + self.unpillar(None, &mut no, cancel, false).await;
        }
        self.walk_back_why = Some(why);
        0
    }

    /// move.js `ontoColumn(accept)`: standing on a bridge block of its own beside the top of its own pillar, back onto the column's top and
    /// the bridge block dug, when `accept(top, bridge)` says so.
    pub async fn onto_column(
        &mut self,
        accept: &mut (dyn FnMut([i32; 3], [i32; 3]) -> bool + Send),
    ) -> bool {
        let f = self.feet();
        let b = [f[0], f[1] - 1, f[2]];
        if !self.own_floor(Some(f)) || self.is_pillar(c3(b)) {
            return false;
        }
        let mut memo = ViewMemo::default();
        for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let t = [f[0] + dx, f[1], f[2] + dz];
            let tb = (t[0], t[1] - 1, t[2]);
            let pil = self.is_pillar(tb) || self.own_pillar(tb);
            if !pil || !self.with_view(&mut memo, |v| v.fits(t[0], t[1], t[2])) || !accept(t, b) {
                continue;
            }
            if !self.walk_to(t, false, true, 2000.0).await {
                return false;
            }
            if self.dig(b, DigTool::Auto).await {
                self.mine_delete(c3(b));
                self.mine_how.remove(&c3(b));
                self.on_untemp(c3(b));
            } else {
                let w = format!("onto column: dig failed ({})", self.dig_why);
                self.on_temp_fail(c3(b), &w);
            }
            return true;
        }
        false
    }

    /// move.js `_behind(prev, route, i)`: the bot has just stepped off cell `prev` sideways: prev's floor, if it is a temporary block of its
    /// own, and the column under it are dug from here, top-down, while each is in reach and in sight and the rest of the route does not
    /// stand on it. The blocks dug.
    pub async fn behind(&mut self, prev: Option<&PathNode>, route: &[PathNode], i: usize) -> usize {
        let Some(prev) = prev else { return 0 };
        // (TASK-097 M4) what the bot leaves behind stays its access while it works in the area; the sweep takes it with the area
        if keep_bits() & 2 != 0 {
            return 0;
        }
        let at = self.feet();
        if at[0] == prev.x && at[2] == prev.z {
            return 0;
        }
        let mut n = 0;
        let mut leaned = false;
        let mut why: Option<String> = None;
        let mut y = prev.y - 1;
        while y > prev.y - 8 {
            let c = [prev.x, y, prev.z];
            let k = c3(c);
            y -= 1;
            if !(self.mine.contains_key(&k) || self.own_temp(k)) {
                why = None;
                break;
            }
            if route[i.min(route.len())..]
                .iter()
                .any(|q| q.x == c[0] && q.z == c[2] && q.y - 1 == c[1])
            {
                why = Some("the route stands on it".into());
                break;
            }
            if self.block_at(c).is_none_or(|b| !b.block_box) {
                why = None;
                break;
            }
            if !self.may_dig(k) {
                why = Some("a crew member on it or its route".into());
                break;
            }
            let mut memo = ViewMemo::default();
            let fluid = self.with_view(&mut memo, |v| {
                [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]]
                    .iter()
                    .any(|[dx, dy, dz]| {
                        v.name(c[0] + dx, c[1] + dy, c[2] + dz)
                            .is_some_and(|n| n == "water" || n == "lava")
                    })
            });
            if fluid {
                why = Some("a fluid beside it".into());
                break;
            }
            let sees_top = |s: &Self, leaned: bool| {
                let b = s.bot();
                let p = b.act.body.entity.pos;
                let eye = [p[0], p[1] + if leaned { 1.27 } else { 1.62 }, p[2]];
                let hit = [
                    f64::from(c[0]) + 0.5,
                    f64::from(c[1]) + 0.999,
                    f64::from(c[2]) + 0.5,
                ];
                if hypot([hit[0] - eye[0], hit[1] - eye[1], hit[2] - eye[2]]) > 4.4 {
                    return false;
                }
                let mut w = bot_world(&b);
                sight::ray_first(
                    &mut BotWorld {
                        w: &mut *w,
                        reg: &b.kit.reg,
                    },
                    eye,
                    hit,
                )
                .is_some_and(|r| r.cell == c)
            };
            let mut ok = !leaned
                && {
                    let fe = self.feet();
                    let b = self.bot();
                    let mut w = bot_world(&b);
                    sight::clickable(
                        &mut BotWorld {
                            w: &mut *w,
                            reg: &b.kit.reg,
                        },
                        c,
                        fe,
                        sight::REACH,
                        None,
                    )
                    .is_some()
                }
                && (c[1] >= self.feet()[1] || sees_top(self, leaned));
            if !ok && !leaned && (c[0] - at[0]).abs() + (c[2] - at[2]).abs() == 1 {
                self.lean(c[0] - at[0], c[2] - at[2]).await;
                leaned = true;
            }
            if !ok && leaned {
                ok = sees_top(self, leaned);
            }
            if !ok {
                let fe = self.feet();
                why = Some(format!(
                    "not in sight ({}, at {},{},{})",
                    if leaned { "leaning" } else { "upright" },
                    fe[0],
                    fe[1],
                    fe[2]
                ));
                break;
            }
            if !self.dig(c, DigTool::Auto).await {
                let w = format!("left behind: dig failed ({})", self.dig_why);
                self.on_temp_fail(k, &w);
                why = Some(format!("the dig failed ({})", self.dig_why));
                break;
            }
            self.mine_delete(k);
            self.mine_how.remove(&k);
            self.on_untemp(k);
            n += 1;
        }
        if leaned {
            self.unlean().await;
        }
        if let Some(why) = why {
            self.behind_log += 1;
            if self.behind_log <= 40 {
                let line = format!(
                    "[temps] {} left its column at {},{} after {} from {},{},{}: {}",
                    self.username(),
                    prev.x,
                    prev.z,
                    n,
                    at[0],
                    at[1],
                    at[2],
                    why
                );
                self.log(&line);
            }
        }
        n
    }

    /// move.js `unpillar(to, goal, cancel, {any})`: standing on its own pillar and going somewhere else, dig it down from the top, a block
    /// at a time. The blocks taken down.
    pub async fn unpillar(
        &mut self,
        to: Option<[i32; 3]>,
        goal: &mut Goal,
        cancel: &Cancel,
        any: bool,
    ) -> usize {
        let mut n = 0;
        self.unpillar_why = None;
        while n < 80 && !cancel.is_set() {
            let f = self.feet();
            let k = (f[0], f[1] - 1, f[2]);
            // Some(Some(item)): its own by this mover; Some(None): its own by the ledger (or any temp); None: not its own
            let name: Option<Option<String>> = if let Some(it) = self.mine.get(&k) {
                Some(Some(it.clone()))
            } else {
                let b = self.bot();
                let mine = any || self.hooks.own_temp(&b, k) == Some(true);
                (mine && self.hooks.is_temp(&b, k) == Some(true)).then_some(None)
            };
            let Some(name) = name else {
                self.unpillar_why = (n == 0).then(|| "not on a temporary block of its own".into());
                break;
            };
            if self.goal_at(goal, f) {
                break;
            }
            if to.is_some_and(|to| to[0] == f[0] && to[2] == f[2] && to[1] >= f[1] - 1) {
                self.unpillar_why = Some("the next stance is on this column".into());
                break;
            }
            let b = self.block_at([k.0, k.1, k.2]);
            if b.is_none()
                || name
                    .as_ref()
                    .is_some_and(|nm| b.as_ref().is_some_and(|b| b.name != *nm))
            {
                self.mine_delete(k);
                self.unpillar_why = Some(format!(
                    "the block under it is {}",
                    b.map_or_else(|| "not loaded".into(), |b| b.name)
                ));
                break;
            }
            let mut memo = ViewMemo::default();
            let (stands, lava, gap) = self.with_view(&mut memo, |v| {
                let stands = v.stands_with(f[0], f[1] - 2, f[2], false);
                let lava = stands && v.near_lava(f[0], f[1] - 1, f[2]);
                (stands, lava, v.name_or(f[0], f[1] - 2, f[2]))
            });
            if !stands || lava {
                // (JS: `v.nearLava(...)` asked again for the reason: a memo hit)
                let lava = lava
                    || (!stands
                        && self.with_view(&mut memo, |v| v.near_lava(f[0], f[1] - 1, f[2])));
                self.unpillar_why = Some(if lava {
                    "lava beside it".into()
                } else {
                    format!("a gap under it ({gap})")
                });
                break;
            }
            let fluid = self.with_view(&mut memo, |v| {
                [[1, 0], [-1, 0], [0, 1], [0, -1]].iter().any(|[dx, dz]| {
                    v.name(f[0] + dx, f[1] - 1, f[2] + dz)
                        .is_some_and(|n| n == "water" || n == "lava")
                })
            });
            if fluid {
                self.unpillar_why = Some("it holds back a fluid".into());
                break;
            }
            if !self.may_dig(k) {
                self.unpillar_why = Some("a crew member on it or its route".into());
                break;
            }
            if !self.dig([k.0, k.1, k.2], DigTool::Auto).await {
                let w = format!("unpillar: dig failed ({})", self.dig_why);
                self.on_temp_fail(k, &w);
                self.unpillar_why = Some(format!("the dig failed ({})", self.dig_why));
                break;
            }
            self.mine_delete(k);
            self.on_untemp(k);
            let landed = |s: &Self| s.feet()[1] < f[1] && s.on_ground();
            for _ in 0..40 {
                if landed(self) {
                    break;
                }
                self.sleep(50.0).await;
            }
            if !landed(self) {
                self.unpillar_why = Some("did not land".into());
                break;
            }
            n += 1;
        }
        if n > 0 {
            self.note(&format!("unpillar {n}"));
        }
        n
    }

    /// move.js `spread(others)`: waiting or idle, two cells from every other bot and not beside a drop. `others`: their positions.
    pub async fn spread(&mut self, others: &[[f64; 3]]) -> bool {
        let p = self.pos();
        let close = others
            .iter()
            .filter(|q| hypot2(q[0] - p[0], q[2] - p[2]) < 1.6 && (q[1] - p[1]).abs() < 2.0)
            .count();
        if close == 0 {
            return false;
        }
        let f = self.feet();
        let others: Vec<[f64; 3]> = others.to_vec();
        // (the View made before the walk, kept by the goal for the whole walk, as the JS closure keeps `v`)
        let mut memo = ViewMemo::default();
        let mut g = move |cx: &mut super::GoalCx<'_>, x: i32, y: i32, z: i32| {
            if !(hypot2(f64::from(x - f[0]), f64::from(z - f[2])) >= 2.0 && (y - f[1]).abs() <= 1) {
                return false;
            }
            let mut v = cx.view(&mut memo);
            let edgy = [[1, 0], [-1, 0], [0, 1], [0, -1]].iter().any(|[dx, dz]| {
                for k in 1..=3 {
                    if !v.free(x + dx, y - k, z + dz) {
                        return false;
                    }
                }
                true
            });
            v.fits(x, y, z)
                && v.stands(x, y - 1, z)
                && !edgy
                && !v.near_lava(x, y, z)
                && others.iter().all(|q| {
                    hypot2(q[0] - (f64::from(x) + 0.5), q[2] - (f64::from(z) + 0.5)) >= 2.0
                })
        };
        let r = self
            .goto(
                f,
                GotoOpts {
                    goal: Some(&mut g),
                    max_nodes: 3000.0,
                    tries: 1,
                    ..GotoOpts::default()
                },
            )
            .await;
        r.ok
    }

    /// move.js `unsink()`: powder snow in the body's cells dug out; bamboo and dripstone (random offsets) beside it cut.
    pub async fn unsink(&mut self) {
        let f = self.feet();
        for y in [f[1] + 1, f[1]] {
            if self
                .block_at([f[0], y, f[2]])
                .is_some_and(|b| b.name == "powder_snow")
            {
                self.dig([f[0], y, f[2]], DigTool::Auto).await;
            }
        }
        for [dx, dz] in [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]] {
            for y in [f[1], f[1] + 1] {
                let c = [f[0] + dx, y, f[2] + dz];
                let off = {
                    let b = self.bot();
                    block_at(&b, c[0], c[1], c[2])
                        .is_some_and(|q| offset_state(&b.kit.table, q.state))
                };
                if off && self.may_dig(c3(c)) {
                    self.dig(c, DigTool::Auto).await;
                }
            }
        }
    }

    // ---- the walk ----------------------------------------------------------------------------------------------------------------------

    /// move.js `goto(to, o)`: walk to `to` (or any cell `o.goal` accepts); when the outermost walk ends, its route is no longer the crew's to
    /// keep off (rules.onRouteDone).
    pub async fn goto(&mut self, to: [i32; 3], o: GotoOpts<'_>) -> GotoResult {
        self.walk_depth += 1;
        let r = self.goto_in(to, o).await;
        self.walk_depth -= 1;
        if self.walk_depth == 0 {
            let b = self.io.bot();
            self.hooks.on_route_done(&b);
        }
        r
    }

    /// (M4) What every walk did before it planned: powder snow aside, back onto its pillar's top and the bridge dug, its pillar dug down.
    async fn undo_access(&mut self, to: Option<[i32; 3]>, g: &mut Goal, cancel: &Cancel) {
        let f = self.feet();
        if !self.goal_at(g, f) {
            self.walk_back(cancel).await;
        }
        self.unpillar(to, g, cancel, false).await;
    }

    /// (M4) Standing on a column of its own with the goal lower than a drop takes: only digging it down leads there.
    fn must_come_down(&self, to: [i32; 3], max_drop: Option<f64>) -> bool {
        let f = self.feet();
        self.own_floor(Some(f))
            && f64::from(f[1] - to[1]) > max_drop.unwrap_or_else(|| self.max_drop_default())
    }

    /// (M5) The height a route would raise a personal column to, when it is over the cap: the reason. A column is the run of the bot's own
    /// pillar blocks under a cell (the ones standing and the ones the route places); `hooks.pillar_cap()` None = no cap.
    fn over_cap(&self, route: &[PathNode]) -> Option<String> {
        let cap = self.hooks.pillar_cap()?;
        // (standing: a block of its own now: `mine_how` keeps cells already dug, the mover's `mine` and the ledger do not)
        column_over_cap(route, cap, &|c| {
            self.mine.contains_key(&c) || self.own_temp(c)
        })
    }

    async fn goto_in(&mut self, to: [i32; 3], o: GotoOpts<'_>) -> GotoResult {
        let GotoOpts {
            goal,
            cancel,
            tries,
            max_nodes,
            bx,
            lava_cost,
            max_drop: md,
            budget_ms,
        } = o;
        let mut cell_goal =
            move |_: &mut super::GoalCx<'_>, x: i32, y: i32, z: i32| [x, y, z] == to;
        let g: &mut Goal = match goal {
            Some(g) => g,
            None => &mut cell_goal,
        };
        let mut steps = 0usize;
        let mut last: Option<String> = None;
        self.unsink().await;
        // (TASK-097 M4) the bot's own access is no longer dug before every walk: the plan starts from it. It is dug (walked back, unpillared:
        // what every walk did before) when the way leads down off a column the bot cannot step down from, and when the plan finds no route
        // from it; the keep rule is `BUILD_KEEP=0` for the old order.
        let keep = access_kept();
        let mut undone = !keep;
        if !keep || self.must_come_down(to, md) {
            undone = true;
            self.undo_access(Some(to), g, &cancel).await;
        }
        let mut t = 0;
        while t < tries && !cancel.is_set() {
            let try_no = t;
            t += 1;
            let start = self.feet();
            if self.goal_at(g, start) {
                return GotoResult {
                    ok: true,
                    steps,
                    ..GotoResult::default()
                };
            }
            // (the try's View: its cells read before the plan stay as read, as the JS `view` of the try)
            let mut memo = ViewMemo::default();
            let temps = self.temps();
            if self.with_view(&mut memo, |v| v.kind(start[0], start[1], start[2])) == Kind::Unknown
            {
                self.sleep(1000.0).await;
                continue;
            }
            let max_drop = md.unwrap_or_else(|| self.max_drop_default());
            let flood_route =
                if bx.is_none() && lava_cost == 0.0 && md.is_none() && self.goal_at(g, to) {
                    self.from_flood(start, to, temps)
                } else {
                    None
                };
            let popts = PlanOpts {
                max_nodes,
                temps,
                bx,
                lava_cost,
                max_drop,
                budget_ms,
                ..PlanOpts::default()
            };
            let planned = match flood_route {
                Some(r) => Ok(r),
                None => self.plan(start, g, to, &popts, 0, None).await,
            };
            let route = match planned {
                Ok(r) => r,
                Err(_) if !undone && self.own_floor(Some(start)) => {
                    // no route from the kept access: the bot's own blocks go (the old prologue), then the same try again
                    undone = true;
                    t -= 1;
                    self.undo_access(Some(to), g, &cancel).await;
                    continue;
                }
                Err(l) => {
                    match self
                        .no_plan(
                            l, start, to, g, &popts, temps, try_no, tries, steps, &mut memo,
                        )
                        .await
                    {
                        // (in the air: wait to land, then the next try)
                        None => continue,
                        Some(r) => return r,
                    }
                }
            };
            let mut route = route;
            if self.over_cap(&route).is_some() {
                // (TASK-097 M5) another way with no more new blocks than the cap (standing structure instead of a tall column)
                let cap = f64::from(self.hooks.pillar_cap().unwrap_or(0));
                let o2 = PlanOpts {
                    temps: temps.min(cap),
                    ..popts.clone()
                };
                if let Ok(r) = self.plan(start, g, to, &o2, 0, None).await {
                    route = r;
                }
            }
            if let Some(why) = self.over_cap(&route) {
                // a personal column over the cap: the claim gets "needs access" instead of a 30-high pillar
                self.pillar_capped += 1;
                self.note(&why);
                return GotoResult {
                    ok: false,
                    why: Some(why),
                    steps,
                    ..GotoResult::default()
                };
            }
            {
                let b = self.io.bot();
                self.hooks.on_route(&b, &route);
                let cells: Vec<[i32; 3]> = route.iter().map(PathNode::cell).collect();
                self.hooks.on_phase(&b, &cells);
            }
            let mut i = 1;
            let mut broke = false;
            while i < route.len() && !cancel.is_set() {
                let s = route[i].clone();
                if self.hooks.has_between() && self.now() - self.between_at > 2000.0 {
                    self.between_at = self.now();
                    let io = self.io.clone();
                    let fut = self.hooks.between(&io);
                    if let Some(f) = fut {
                        f.await;
                    };
                }
                let ground = |s: &PathNode| {
                    matches!(s.mv, Move::Walk | Move::Up | Move::Drop | Move::Swim) && !s.digs()
                };
                if ground(&s) {
                    let leaving = self.own_floor(Some(route[i - 1].cell()));
                    let mut j = i;
                    while !leaving && j + 1 < route.len() && ground(&route[j + 1]) {
                        j += 1;
                    }
                    let a = &route[i - 1];
                    let moves: String = route[i..=j]
                        .iter()
                        .map(|c| super::move_name(c.mv).chars().next().unwrap_or('?'))
                        .collect();
                    let w = format!(
                        "follow {},{},{}->{},{},{} ({} cells: {})",
                        a.x,
                        a.y,
                        a.z,
                        route[j].x,
                        route[j].y,
                        route[j].z,
                        j - i + 1,
                        moves
                    );
                    self.note(&w);
                    let r = self.follow(&route, i, j, &cancel, true).await;
                    if r.why.as_deref() == Some("out of breath") {
                        self.surface(&cancel).await;
                        last = Some("out of breath".into());
                        broke = true;
                        break;
                    }
                    steps += r.i - i;
                    if r.i <= j {
                        last = r.why;
                        broke = true;
                        break;
                    }
                    i = j + 1;
                    if leaving && !route[i - 1].off {
                        let prev = route.get(i - 2).cloned();
                        self.behind(prev.as_ref(), &route, i).await;
                    }
                    continue;
                }
                let a = &route[i - 1];
                let w = format!(
                    "{} {},{},{}->{},{},{}{}",
                    super::move_name(s.mv),
                    a.x,
                    a.y,
                    a.z,
                    s.x,
                    s.y,
                    s.z,
                    if s.digs() { " dig" } else { "" }
                );
                self.note(&w);
                let prev = route[i - 1].clone();
                let r = self.step(&prev, &s).await;
                let at = self.feet();
                if !r.ok || at != s.cell() {
                    last = Some(if r.ok {
                        format!(
                            "ended at {},{},{} not {},{},{} ({})",
                            at[0],
                            at[1],
                            at[2],
                            s.x,
                            s.y,
                            s.z,
                            super::move_name(s.mv)
                        )
                    } else {
                        r.why.unwrap_or_default()
                    });
                    broke = true;
                    break;
                }
                steps += 1;
                i += 1;
                let way_back = (s.off || s.mv == Move::Bridge)
                    && i == route.len()
                    && self.is_pillar((route[i - 2].x, route[i - 2].y - 1, route[i - 2].z));
                if s.mv != Move::Pillar && s.mv != Move::Sink && !way_back {
                    let prev = route.get(i - 2).cloned();
                    self.behind(prev.as_ref(), &route, i).await;
                }
            }
            if !broke && !cancel.is_set() {
                let f = self.feet();
                if self.goal_at(g, f) {
                    return GotoResult {
                        ok: true,
                        steps,
                        ..GotoResult::default()
                    };
                }
            }
        }
        GotoResult {
            ok: false,
            why: Some(last.unwrap_or_else(|| "cancelled".into())),
            steps,
            ..GotoResult::default()
        }
    }

    /// The failed plan of a try of `_goto`: the diagnosis (at most every five minutes), the wait to land (Some(None)-like: `Retry`), or the
    /// result.
    #[allow(clippy::too_many_arguments)]
    async fn no_plan(
        &mut self,
        l: Last,
        start: [i32; 3],
        to: [i32; 3],
        g: &mut Goal,
        popts: &PlanOpts,
        temps: f64,
        try_no: u32,
        tries: u32,
        steps: usize,
        memo: &mut ViewMemo,
    ) -> Option<GotoResult> {
        if matches!(l.why, Why::Nodes | Why::Time) && self.now() - self.diag_at > 300000.0 {
            self.diag_at = self.now();
            for (name, kind) in [
                ("doomed", rule::DOOMED),
                ("occupied", rule::OCCUPIED),
                ("columnBusy", rule::COLUMN_BUSY),
                ("noPillar", rule::NO_PILLAR),
                ("noTemp", rule::NO_TEMP),
            ] {
                if self.hooks.mask() & (1 << kind) == 0 {
                    continue;
                }
                let o2 = PlanOpts {
                    budget_ms: 1500.0,
                    ..popts.clone()
                };
                if let Ok(ok) = self.plan(start, g, to, &o2, 1 << kind, None).await {
                    let line = format!(
                        "[diag] {}: no way to {},{},{} with the crew's rules, a way of {} steps without '{}'",
                        self.username(),
                        to[0],
                        to[1],
                        to[2],
                        ok.len(),
                        name
                    );
                    self.log(&line);
                    break;
                }
            }
        }
        let on_ground = self.on_ground();
        if l.nodes <= 2.0 && try_no + 1 < tries && !on_ground {
            self.sleep(700.0).await;
            return None;
        }
        if l.nodes <= 2.0 {
            plans(|p| p.no_start += 1);
            self.no_start_log += 1;
            if self.no_start_log <= 20 {
                let (py, og) = {
                    let b = self.bot();
                    (b.act.body.entity.pos[1], b.act.body.entity.on_ground)
                };
                let line = format!(
                    "[move] {}: no start at {},{},{} (in {}, on {}, body at {}, on the ground {})",
                    self.username(),
                    start[0],
                    start[1],
                    start[2],
                    self.name_or(start),
                    self.name_or([start[0], start[1] - 1, start[2]]),
                    to_fixed(py, 3),
                    og
                );
                self.log(&line);
            }
        }
        let closest = l.closest.map_or(String::new(), |c| {
            format!(", closest {},{},{} ({} temps)", c.x, c.y, c.z, c.t)
        });
        let tname = self.temp().unwrap_or_else(|| "null".into());
        let (k0, k1, k2, st, lv) = self.with_view(memo, |v| {
            (
                kind_name(v.kind(to[0], to[1], to[2])),
                kind_name(v.kind(to[0], to[1] + 1, to[2])),
                kind_name(v.kind(to[0], to[1] - 1, to[2])),
                v.stands(to[0], to[1] - 1, to[2]),
                v.near_lava(to[0], to[1], to[2]),
            )
        });
        let region = l.region().then(|| l.best.iter().map(|e| e.0).collect());
        Some(GotoResult {
            ok: false,
            nodes: Some(l.nodes),
            region,
            why: Some(format!(
                "no plan ({}, {} cells from {},{},{}{}; {} {}; goal {}/{} over {}{}{})",
                l.why.as_str(),
                l.nodes,
                start[0],
                start[1],
                start[2],
                closest,
                temps,
                tname,
                k0,
                k1,
                k2,
                if st { " stands" } else { "" },
                if lv { " lava" } else { "" }
            )),
            from: Some(start),
            steps,
        })
    }
}

fn lava_at(v: &mut MView<'_>, x: i32, y: i32, z: i32) -> bool {
    v.name(x, y, z).is_some_and(|n| n == "lava")
}
/// `_follow`'s `deep`: a body fits there with four free cells under it.
fn deep(v: &mut MView<'_>, x: i32, y: i32, z: i32) -> bool {
    if !v.fits(x, y, z) {
        return false;
    }
    for k in 1..=4 {
        if !v.free(x, y - k, z) {
            return false;
        }
    }
    true
}
/// `_follow`'s `isEdgy(c)`.
fn is_edgy(v: &mut MView<'_>, q: [i32; 3]) -> bool {
    [
        [1, 0],
        [-1, 0],
        [0, 1],
        [0, -1],
        [1, 1],
        [1, -1],
        [-1, 1],
        [-1, -1],
    ]
    .iter()
    .any(|[dx, dz]| {
        deep(v, q[0] + dx, q[1], q[2] + dz)
            || lava_at(v, q[0] + dx, q[1] - 1, q[2] + dz)
            || lava_at(v, q[0] + dx, q[1], q[2] + dz)
    })
}

/// View.kind's string ('free', 'solid', 'avoid', 'water', 'unknown'; an overlay's other value).
pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Free => "free",
        Kind::Solid => "solid",
        Kind::Avoid => "avoid",
        Kind::Water => "water",
        Kind::Unknown => "unknown",
        Kind::Other => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::to_fixed;

    #[test]
    fn to_fixed_as_js() {
        assert_eq!(to_fixed(0.25, 1), "0.3");
        assert_eq!(to_fixed(-0.25, 1), "-0.3");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(64.0, 1), "64.0");
        assert_eq!(to_fixed(9.96, 1), "10.0");
        assert_eq!(to_fixed(0.04, 1), "0.0");
        assert_eq!(to_fixed(-0.04, 1), "-0.0");
        assert_eq!(to_fixed(2.5, 0), "3");
    }
}

/// (TASK-097 M5) The reason when `route` raises a personal column over `cap` blocks: a column is the run of pillar blocks under the cell a
/// `Move::Pillar` step leaves (the ones standing, `own(cell)`, and the ones the route places before it).
pub fn column_over_cap(route: &[PathNode], cap: i32, own: &dyn Fn(Cell) -> bool) -> Option<String> {
    let mut planned: HashSet<Cell> = HashSet::new();
    for s in route {
        if s.mv != Move::Pillar {
            continue;
        }
        let at = (s.x, s.y - 1, s.z);
        planned.insert(at);
        let mut h = 0;
        let mut y = at.1;
        while h <= cap && (planned.contains(&(at.0, y, at.2)) || own((at.0, y, at.2))) {
            h += 1;
            y -= 1;
        }
        if h > cap {
            return Some(format!(
                "needs access: a personal column over {cap} at {},{} (standing {} + planned)",
                at.0,
                at.2,
                h - 1
            ));
        }
    }
    None
}

#[cfg(test)]
mod m4_tests {
    use super::*;

    fn step(x: i32, y: i32, z: i32, mv: Move) -> PathNode {
        PathNode {
            x,
            y,
            z,
            mv,
            dig: None,
            place: None,
            off: false,
            temp_only: false,
            sink: None,
        }
    }

    #[test]
    fn move_m4_cap_counts_standing_and_planned_blocks() {
        let route: Vec<PathNode> = (1..=5).map(|i| step(0, 10 + i, 0, Move::Pillar)).collect();
        // five new blocks over a cap of 4: refused at the fifth
        let r = column_over_cap(&route, 4, &|_| false).unwrap_or_default();
        assert!(r.contains("needs access") && r.contains("0,0"), "{r}");
        // four new blocks are within the cap
        assert!(column_over_cap(&route[..4], 4, &|_| false).is_none());
        // two standing under the first one count: two new ones reach the cap, three go over
        let own = |c: Cell| c.0 == 0 && c.2 == 0 && (8..=9).contains(&c.1);
        assert!(column_over_cap(&route[..2], 4, &own).is_none());
        assert!(column_over_cap(&route[..3], 4, &own).is_some());
        // another column's blocks do not count, and walking is free
        let mut mixed = vec![step(5, 10, 5, Move::Walk)];
        mixed.extend(route[..4].iter().cloned());
        assert!(column_over_cap(&mixed, 4, &|c| c.0 == 7).is_none());
    }
}
