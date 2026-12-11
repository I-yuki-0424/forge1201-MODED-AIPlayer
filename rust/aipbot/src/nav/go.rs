//! src/nav/go.js: the walker. Plan a segment (plan.rs), carry it out with the action layer's own commands and the work layer's moves,
//! replan, until the goal holds. Temporary blocks are its business from placement to removal: a pillar run is one move, a bridge takes each
//! block away once passed, the last block and any registered block of this bot within reach is broken as soon as it stands on something
//! else; removal never walks (`left`); a walk that ends without its goal sweeps its own blocks within 48 (never placing).
//!
//! Line for line with the JS; its wall-clock waits (`sleep`) and reads (`Date.now`) go through the [`Env`]'s clock.

use super::env::{exec, run_move, Env, ExecO, Spot, TempRec, R};
use super::plan::{self, Goal, NavRules, PathNode, PlanOpts, M};
use super::shelter;
use crate::proto::json::Json;
use crate::skills::commands::block::refusal;
use crate::skills::options::{dim_of, is_bed, is_box};
use crate::skills::runner::j;
use crate::skills::world::{Wv, K};
use crate::skills::Reason;
use aipcore::jsmath::{hypot, round};
use aipcore::nav::{Start, NK};
use std::collections::{HashMap, HashSet};

/// B2 (unit b2nav): how many blocks around the bot, on the goal's side, the walker looks for columns of chunks it does not have yet.
pub const CHUNK_EDGE: i32 = 4;
/// B2: the longest a walk waits at one spot for chunks the server has not sent yet (a slow server paces its chunks by the client's
/// chunk_batch_received answer; under load the bot reaches the edge of what it has long before the rest arrives).
pub const CHUNK_WAIT_MS: f64 = 30000.0;
/// B2: one poll of that wait.
const CHUNK_POLL_MS: f64 = 500.0;

/// B2: some column within [`CHUNK_EDGE`] blocks of `here`, on the goal's side of it (positive dot product with the way to `t`), is in a
/// chunk the bot does not have. A plan that gets nowhere there may be stopped by the missing chunks, not by the terrain.
pub fn chunk_edge_ahead(
    loaded: &mut dyn FnMut([i32; 3]) -> bool,
    here: [i32; 3],
    t: [i32; 2],
) -> bool {
    let (gx, gz) = (t[0] - here[0], t[1] - here[2]);
    if gx == 0 && gz == 0 {
        return false;
    }
    for dx in -CHUNK_EDGE..=CHUNK_EDGE {
        for dz in -CHUNK_EDGE..=CHUNK_EDGE {
            if dx * gx + dz * gz <= 0 {
                continue;
            }
            if !loaded([here[0] + dx, here[1], here[2] + dz]) {
                return true;
            }
        }
    }
    false
}

/// B2: what [`wait_chunks`] saw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChunkWait {
    /// every column ahead is loaded: the way is closed by the terrain
    NoEdge,
    /// the missing chunks came after waiting so long (ms): plan again
    Arrived(f64),
    /// they did not come within the budget (or the walk was cancelled or its deadline passed) after waiting so long (ms)
    GaveUp(f64),
}

/// B2: waits (polls of [`CHUNK_POLL_MS`], up to `budget` ms) while the bot stands at the edge of its loaded chunks toward `t`.
pub async fn wait_chunks(
    env: &mut dyn Env,
    t: [i32; 2],
    budget: f64,
    deadline: Option<f64>,
) -> ChunkWait {
    let mut waited = 0.0;
    loop {
        let here = env.here();
        let edge = {
            let e: &dyn Env = env;
            chunk_edge_ahead(&mut |c| e.loaded_at(c), here, t)
        };
        if !edge {
            return if waited == 0.0 {
                ChunkWait::NoEdge
            } else {
                ChunkWait::Arrived(waited)
            };
        }
        if waited >= budget
            || env.cancel().is_set()
            || deadline.is_some_and(|d| d != 0.0 && env.now() > d)
        {
            return ChunkWait::GaveUp(waited);
        }
        env.sleep(CHUNK_POLL_MS).await;
        waited += CHUNK_POLL_MS;
    }
}

/// go.js FATAL
pub fn fatal(r: &str) -> bool {
    matches!(r, "died" | "disconnected" | "cancelled" | "wrong_dimension")
}
/// go.js WALKS
fn walks(m: M) -> bool {
    matches!(m, M::Walk | M::Up | M::Drop | M::Swim | M::Climb)
}
/// a registered block not seen yet is kept this long (the server may apply the placement late)
pub const LATE_MS: f64 = 5000.0;
/// movement blocks (temps.js CLEAN_NEAR plus scaffold)
pub fn movement_kind(k: &str) -> bool {
    matches!(k, "pillar" | "bridge" | "scaffold" | "reflex")
}

/// A walk's target: a cell, a column at any level (y and level None), a column near a level, or the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub x: i32,
    pub z: i32,
    pub y: Option<i32>,
    pub level: Option<i32>,
    pub surface: bool,
}

impl Target {
    pub fn cell(c: [i32; 3]) -> Target {
        Target {
            x: c[0],
            z: c[2],
            y: Some(c[1]),
            level: None,
            surface: false,
        }
    }
    pub fn surface() -> Target {
        Target {
            x: 0,
            z: 0,
            y: None,
            level: None,
            surface: true,
        }
    }
    pub fn to_json(&self) -> Json {
        if self.surface {
            return j::o(vec![("surface", j::b(true))]);
        }
        let mut kv = vec![("x", j::i(self.x.into()))];
        if let Some(y) = self.y {
            kv.push(("y", j::i(y.into())));
        }
        kv.push(("z", j::i(self.z.into())));
        if let Some(l) = self.level {
            kv.push(("level", j::i(l.into())));
        }
        j::o(kv)
    }
}

/// go.js's options `o`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GoOpts {
    pub near: Option<f64>,
    pub near_y: Option<f64>,
    pub no_place: bool,
    pub no_dig: bool,
    pub max_segments: Option<u32>,
    pub max_nodes: Option<f64>,
    pub foot_nodes: Option<f64>,
    pub no_shelter: bool,
    pub no_sweep: bool,
    /// ms since the epoch on the env's clock
    pub deadline: Option<f64>,
    pub stuck_after: Option<u32>,
    pub dig_structure: bool,
}

/// `progressDist(a, t)`: across, and up or down when the goal has a level (a 3-argument hypot, the zero included).
pub fn progress_dist(a: [i32; 3], t: [i32; 2], ty: Option<i32>) -> f64 {
    hypot([
        f64::from(a[0] - t[0]),
        f64::from(a[2] - t[1]),
        ty.map_or(0.0, |ty| f64::from(a[1] - ty)),
    ])
}

/// go.js `digCostFor(bot)`: what breaking a block costs with the bot's pack (None: never), memoised by name for one plan.
pub struct DigCost {
    reg: std::sync::Arc<crate::data::Registry>,
    tools: HashSet<i32>,
    /// the pack's tools (name) as `bot.inventory.items()` reads them when a name is first asked: (item name)
    items: Vec<String>,
    memo: HashMap<String, Option<f64>>,
}

/// go.js's list of blocks a walk never breaks
fn never_dug(n: &str) -> bool {
    matches!(
        n,
        "chest"
            | "trapped_chest"
            | "ender_chest"
            | "barrel"
            | "furnace"
            | "blast_furnace"
            | "smoker"
            | "crafting_table"
            | "spawner"
            | "end_portal_frame"
            | "bedrock"
            | "reinforced_deepslate"
    )
}

fn tool_suffix(n: &str) -> bool {
    ["_pickaxe", "_axe", "_shovel", "_hoe", "_sword"]
        .iter()
        .any(|s| n.ends_with(s) && n.len() > s.len())
}

impl DigCost {
    pub fn of(bot: &crate::bot::Bot) -> DigCost {
        let items: Vec<(i32, String)> = bot
            .inv
            .inventory
            .items()
            .iter()
            .map(|(_, i)| (i.id, i.name.to_string()))
            .collect();
        DigCost::new(bot.kit.reg.clone(), items)
    }
    /// Over a registry and the pack's stacks (item id, name), in `bot.inventory.items()` order.
    pub fn new(reg: std::sync::Arc<crate::data::Registry>, items: Vec<(i32, String)>) -> DigCost {
        DigCost {
            reg,
            tools: items.iter().map(|i| i.0).collect(),
            items: items.into_iter().map(|i| i.1).collect(),
            memo: HashMap::new(),
        }
    }
    pub fn cost(&mut self, name: &str) -> Option<f64> {
        if let Some(c) = self.memo.get(name) {
            return *c;
        }
        let mut c = None;
        if let Some(b) = self.reg.block_by_name(name) {
            if b.diggable
                && b.hardness.is_finite()
                && b.hardness >= 0.0
                && b.hardness < 20.0
                && !is_box(name)
                && !is_bed(name)
                && !never_dug(name)
            {
                let harvest = match &b.harvest_tools {
                    None => true,
                    Some(ids) => ids.iter().any(|id| self.tools.contains(&(*id as i32))),
                };
                let tool_fits = !b.material.is_empty()
                    && self.items.iter().any(|n| {
                        tool_suffix(n) && b.material.contains(n.rsplit('_').next().unwrap_or(""))
                    });
                let v = b.hardness
                    * if tool_fits {
                        0.5
                    } else if harvest {
                        2.5
                    } else {
                        6.0
                    };
                c = if v > 12.0 { None } else { Some(v) };
            }
        }
        self.memo.insert(name.to_string(), c);
        c
    }
}

fn key(c: [i32; 3]) -> String {
    format!("{},{},{}", c[0], c[1], c[2])
}

/// go.js `ownTemp(env)` for a registry snapshot: is the block at `c` a movement block this bot placed?
pub fn own_temp(t: Option<&dyn super::env::TempList>, dim: &str, me: &str, c: [i32; 3]) -> bool {
    t.and_then(|t| t.get(dim, c))
        .is_some_and(|r| r.by.as_deref() == Some(me) && movement_kind(&r.kind))
}

/// go.js `steps(path)`: the plan cut into what the action layer runs.
#[derive(Clone, Debug, PartialEq)]
pub struct StepRun {
    pub kind: &'static str,
    pub cells: Vec<PathNode>,
    pub after_place: bool,
}

pub fn steps(path: &[PathNode]) -> Vec<StepRun> {
    let mut out: Vec<StepRun> = Vec::new();
    for n in path.iter().skip(1) {
        let last = out.last_mut();
        if walks(n.mv) && n.dig.is_empty() {
            match last {
                Some(l) if l.kind == "walk" && l.cells.len() < 16 && !l.after_place => {
                    l.cells.push(n.clone())
                }
                _ => {
                    let ap = out
                        .last()
                        .is_some_and(|l| matches!(l.kind, "pillar" | "bridge" | "descend"));
                    out.push(StepRun {
                        kind: "walk",
                        cells: vec![n.clone()],
                        after_place: ap,
                    })
                }
            }
            continue;
        }
        if n.mv == M::Pillar {
            match last {
                Some(l)
                    if l.kind == "pillar"
                        && l.cells.last().is_some_and(|e| e.x == n.x && e.z == n.z) =>
                {
                    l.cells.push(n.clone())
                }
                _ => out.push(run_of("pillar", n)),
            }
            continue;
        }
        if n.mv == M::Descend {
            match last {
                Some(l)
                    if l.kind == "descend"
                        && l.cells
                            .last()
                            .is_some_and(|e| e.x == n.x && e.z == n.z && e.y == n.y + 1) =>
                {
                    l.cells.push(n.clone())
                }
                _ => out.push(run_of("descend", n)),
            }
            continue;
        }
        if n.mv == M::Bridge {
            match last {
                Some(l)
                    if l.kind == "bridge"
                        && l.cells.last().is_some_and(|e| e.y == n.y)
                        && l.cells.len() < 32 =>
                {
                    l.cells.push(n.clone())
                }
                _ => out.push(run_of("bridge", n)),
            }
            continue;
        }
        out.push(run_of(
            if n.mv == M::Digdown { "digdown" } else { "dig" },
            n,
        ));
    }
    out
}

fn run_of(kind: &'static str, n: &PathNode) -> StepRun {
    StepRun {
        kind,
        cells: vec![n.clone()],
        after_place: false,
    }
}

fn open(k: K) -> bool {
    matches!(k, K::Air | K::Climb | K::Water)
}

fn kind_at(env: &dyn Env, c: [i32; 3]) -> K {
    let io = env.io().clone();
    let rules = env.rules().clone();
    let b = io.bot();
    let k = Wv::of(&b, &rules).kind_at(c[0], c[1], c[2]);
    k
}

fn name_at(env: &dyn Env, c: [i32; 3]) -> String {
    let io = env.io().clone();
    let rules = env.rules().clone();
    let b = io.bot();
    let n = Wv::of(&b, &rules)
        .name_at(c[0], c[1], c[2])
        .unwrap_or("")
        .to_string();
    n
}

fn me_dim(env: &dyn Env) -> (String, String) {
    let b = env.io().bot();
    let st = &b.session.state;
    (st.username.clone(), dim_of(st.game.dimension.as_deref()))
}

/// B2 (unit b2mbfall): `c` is in the column right under the body at `p` (the body's box over it, at most 3 blocks above it): the bot stands
/// on it or is still dropping onto it after a move that returned before it landed (mine_b-s007: the end pass mined its own pillar block
/// 95,39,20 while the bot dropped onto it and the bot fell 40 blocks).
pub fn over_cell(p: [f64; 3], c: [i32; 3]) -> bool {
    let (x, y, z) = (f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
    p[0] + 0.3 > x
        && p[0] - 0.3 < x + 1.0
        && p[2] + 0.3 > z
        && p[2] - 0.3 < z + 1.0
        && p[1] + 1e-3 >= y + 1.0
        && p[1] - (y + 1.0) < 3.0
}

fn mine_args(c: [i32; 3], collect: bool, blind: bool) -> Json {
    let mut kv = vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
        ("collect", j::b(collect)),
    ];
    if blind {
        kv.push(("blind", j::b(true)));
    }
    j::o(kv)
}

fn ticks(n: u64) -> ExecO {
    ExecO {
        max_ticks: Some(n),
        cancel: None,
    }
}

/// go.js `tidy(env, {reach})`: break this bot's movement blocks within reach (never the one under its feet, never walking).
pub struct Tidied {
    pub removed: u32,
    pub left: Vec<TempRec>,
}

pub async fn tidy(env: &mut dyn Env, reach: f64) -> Tidied {
    let mut out = Tidied {
        removed: 0,
        left: Vec::new(),
    };
    let Some(t) = env.temps() else {
        return out;
    };
    let (me, dim) = me_dim(env);
    let f = env.here();
    let mine: Vec<TempRec> = t
        .list()
        .into_iter()
        .filter(|r| r.dim == dim && r.by.as_deref() == Some(me.as_str()) && movement_kind(&r.kind))
        .collect();
    for r in mine {
        if env.cancel().is_set() {
            break;
        }
        let c = r.cell;
        if kind_at(env, c) != K::Solid {
            if env.now() - r.at >= LATE_MS {
                t.remove(&dim, c);
            }
            continue;
        }
        let nm = name_at(env, c);
        let other = r.item.as_deref().is_some_and(|it| {
            !it.is_empty() && !nm.ends_with(it.strip_prefix("minecraft:").unwrap_or(it))
        });
        if other || env.keep(c) == Some(true) {
            t.remove(&dim, c);
            continue;
        }
        let p = env.io().bot().act.body.entity.pos;
        let (x, y, z) = (f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
        let under = (c[1] == f[1] - 1
            && p[0] + 0.3 > x
            && p[0] - 0.3 < x + 1.0
            && p[2] + 0.3 > z
            && p[2] - 0.3 < z + 1.0)
            || over_cell(p, c);
        if under {
            out.left.push(r);
            continue;
        }
        let d = hypot([x + 0.5 - p[0], y + 0.5 - (p[1] + 1.62), z + 0.5 - p[2]]);
        if d > reach + 0.6 {
            out.left.push(r);
            continue;
        }
        let collect = !env.no_collect();
        let mut m = exec(env, "mine", mine_args(c, collect, false), ticks(200)).await;
        if !m.ok && kind_at(env, c) == K::Solid {
            m = exec(env, "mine", mine_args(c, false, true), ticks(200)).await;
        }
        if m.ok || kind_at(env, c) != K::Solid {
            t.remove(&dim, c);
            out.removed += 1;
        } else {
            out.left.push(r);
        }
    }
    out
}

/// go.js `stepOff(env, here, goal)`: a standing cell next to `here` on ground that is not a registered block, still a goal cell.
pub fn step_off(env: &dyn Env, here: [i32; 3], goal: &Goal) -> Option<[i32; 3]> {
    let t = env.temps();
    let (_, dim) = me_dim(env);
    let io = env.io().clone();
    let rules = env.rules().clone();
    let b = io.bot();
    let mut w = Wv::of(&b, &rules);
    for [dx, dz] in [
        [1, 0],
        [-1, 0],
        [0, 1],
        [0, -1],
        [1, 1],
        [1, -1],
        [-1, 1],
        [-1, -1],
    ] {
        for dy in [0, 1, -1] {
            let c = [here[0] + dx, here[1] + dy, here[2] + dz];
            if plan::node_kind_of(&mut w, c[0], c[1], c[2], false) != Some(NK::Stand) {
                continue;
            }
            if t.as_ref()
                .is_some_and(|t| t.has(&dim, [c[0], c[1] - 1, c[2]]))
            {
                continue;
            }
            if goal.is(&mut w, c, NK::Stand) {
                return Some(c);
            }
        }
    }
    None
}

/// go.js `clearCell(env, c)`: break `c` until it is passable (a falling block above refills it: up to six times).
pub async fn clear_cell(env: &mut dyn Env, c: [i32; 3]) -> R {
    for _ in 0..6 {
        if open(kind_at(env, c)) {
            return R::ok();
        }
        let mut m = exec(env, "mine", mine_args(c, false, false), ticks(400)).await;
        if !m.ok && !open(kind_at(env, c)) && !fatal(m.reason()) {
            m = exec(env, "mine", mine_args(c, false, true), ticks(400)).await;
        }
        if !m.ok && fatal(m.reason()) {
            return m;
        }
        if !m.ok && !open(kind_at(env, c)) {
            return m;
        }
        env.sleep(120.0).await;
    }
    let k = kind_at(env, c);
    if open(k) {
        return R::ok();
    }
    R::fail(
        "stuck",
        j::o(vec![
            (
                "why",
                j::s(&if k == K::Solid {
                    "a falling block keeps filling the cell".to_string()
                } else {
                    format!(
                        "the {} block was not broken",
                        crate::skills::world::kind_name(k)
                    )
                }),
            ),
            ("cell", j::cell(c)),
        ]),
    )
}

/// go.js `perform(env, s)`: carry out one step.
pub async fn perform(env: &mut dyn Env, s: &StepRun) -> R {
    let Some(end) = s.cells.last().cloned() else {
        return R::fail("internal", j::o(vec![("why", j::s("an empty step"))]));
    };
    let endc = [end.x, end.y, end.z];
    match s.kind {
        "walk" => {
            let r = exec(
                env,
                "move_to",
                j::cell(endc),
                ticks(60 + 40 * s.cells.len() as u64),
            )
            .await;
            if r.ok || fatal(r.reason()) {
                return r;
            }
            env.say(&format!(
                "    walk to the run's end failed: {} ticks {:?}",
                r.reason(),
                r.ticks
            ));
            for c in &s.cells {
                let q = exec(env, "move_to", j::cell([c.x, c.y, c.z]), ticks(120)).await;
                if !q.ok {
                    return q;
                }
            }
            R::ok()
        }
        "dig" => {
            for c in &end.dig {
                let r = clear_cell(env, *c).await;
                if !r.ok {
                    return r;
                }
            }
            exec(env, "move_to", j::cell(endc), ticks(160)).await
        }
        "digdown" => {
            let f0 = env.here();
            let Some(&fl) = end.dig.first() else {
                return R::fail("internal", j::o(vec![("why", j::s("no floor to dig"))]));
            };
            if !open(kind_at(env, fl)) {
                let m = exec(env, "mine", mine_args(fl, false, true), ticks(400)).await;
                if !m.ok && fatal(m.reason()) {
                    return m;
                }
            }
            let r = clear_cell(env, fl).await;
            if !r.ok {
                return r;
            }
            for _ in 0..40 {
                let f = env.here();
                if f[1] < f0[1] && env.io().bot().act.body.entity.on_ground {
                    return R::ok();
                }
                env.sleep(100.0).await;
            }
            R::fail(
                "stuck",
                j::o(vec![(
                    "why",
                    j::s("the floor was broken but the bot did not come down"),
                )]),
            )
        }
        "pillar" => {
            run_move(
                env,
                "pillar",
                j::o(vec![("levels", j::i(s.cells.len() as i64))]),
            )
            .await
        }
        "descend" => {
            run_move(
                env,
                "descend",
                j::o(vec![("levels", j::i(s.cells.len() as i64))]),
            )
            .await
        }
        "bridge" => {
            let f = env.here();
            let cells = s
                .cells
                .iter()
                .map(|c| j::o(vec![("x", j::i(c.x.into())), ("z", j::i(c.z.into()))]))
                .collect();
            run_move(
                env,
                "bridge",
                j::o(vec![("y", j::i(f[1].into())), ("cells", j::a(cells))]),
            )
            .await
        }
        other => R::fail(
            "internal",
            j::o(vec![("why", j::s(&format!("no step {other}")))]),
        ),
    }
}

/// go.js `sweep(env, {max, radius})`: walk to each movement block of this bot still registered in its dimension, nearest first, never
/// placing, and break it. {removed, left, cells}.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swept {
    pub removed: u32,
    pub left: u32,
    pub cells: Vec<Json>,
}

pub async fn sweep(env: &mut dyn Env, max: u32, radius: f64) -> Swept {
    let mut out = Swept::default();
    let Some(t) = env.temps() else {
        return out;
    };
    let (me, dim) = me_dim(env);
    let mut tried: HashSet<String> = HashSet::new();
    for _ in 0..max {
        if env.cancel().is_set() {
            break;
        }
        let f = env.here();
        let mut list: Vec<TempRec> = t
            .list()
            .into_iter()
            .filter(|r| {
                r.dim == dim
                    && r.by.as_deref() == Some(me.as_str())
                    && movement_kind(&r.kind)
                    && !tried.contains(&key(r.cell))
                    && hypot([f64::from(r.cell[0] - f[0]), f64::from(r.cell[2] - f[2])]) <= radius
            })
            .collect();
        let d3 = |c: [i32; 3]| {
            hypot([
                f64::from(c[0] - f[0]),
                f64::from(c[1] - f[1]),
                f64::from(c[2] - f[2]),
            ])
        };
        list.sort_by(|a, b| {
            d3(a.cell)
                .partial_cmp(&d3(b.cell))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let Some(r) = list.first().cloned() else {
            break;
        };
        let c = r.cell;
        if kind_at(env, c) == K::Unknown
            && hypot([f64::from(c[0] - f[0]), f64::from(c[2] - f[2])]) > 100.0
        {
            out.left = list.len() as u32;
            break;
        }
        let before = t.size();
        let td = tidy(env, 4.2).await;
        out.removed += td.removed;
        if t.size() < before {
            continue;
        }
        let tg = Target::cell([c[0], c[1] + 1, c[2]]);
        let opt = GoOpts {
            near: Some(3.0),
            near_y: Some(3.0),
            no_place: true,
            no_shelter: true,
            max_segments: Some(12),
            no_sweep: true,
            ..GoOpts::default()
        };
        let g = if env.has_nav() {
            match env.nav(tg, opt) {
                Some(s) => s.await,
                None => Json::Null,
            }
        } else {
            go(env, tg, opt).await
        };
        let td = tidy(env, 4.2).await;
        out.removed += td.removed;
        if t.size() >= before {
            tried.insert(key(c));
            out.left += 1;
            if out.cells.len() < 20 {
                let why = if g.get("ok").bool() == Some(true) {
                    "reached, not broken".to_string()
                } else {
                    g.get("reason")
                        .str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("unreachable")
                        .to_string()
                };
                out.cells
                    .push(j::merge(j::cell(c), j::o(vec![("why", j::s(&why))])));
            }
        }
    }
    out
}

/// The walk's counters (go.js `info`), in the JS key order (later keys in the order they were first set).
#[derive(Clone, Debug, Default)]
struct Info(Vec<(String, f64)>);

impl Info {
    fn new() -> Info {
        Info(
            [
                "segments",
                "steps",
                "pillars",
                "bridges",
                "digs",
                "removed",
                "left",
                "replans",
                "fights",
                "planCpuMs",
                "planMs",
                "moveMs",
                "sweepMs",
                "waitMs",
            ]
            .iter()
            .map(|k| (k.to_string(), 0.0))
            .collect(),
        )
    }
    fn add(&mut self, k: &str, v: f64) {
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 += v,
            None => self.0.push((k.to_string(), 0.0 + v)),
        }
    }
    fn set(&mut self, k: &str, v: f64) {
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k.to_string(), v)),
        }
    }
    fn json(&self, at: [i32; 3]) -> Json {
        let mut kv: Vec<(String, Json)> =
            self.0.iter().map(|(k, v)| (k.clone(), j::n(*v))).collect();
        kv.push(("at".into(), j::cell(at)));
        Json::Obj(kv)
    }
}

/// The failed step a walk remembers ({step, reason, why?, at, reflex?}).
#[derive(Clone, Debug)]
struct Failed {
    step: &'static str,
    reason: Option<String>,
    why: Option<Json>,
    at: [i32; 3],
    reflex: bool,
}

impl Failed {
    fn json(&self) -> Json {
        let mut kv = vec![("step", j::s(self.step))];
        kv.push(("reason", self.reason.as_deref().map_or(Json::Null, j::s)));
        if let Some(w) = &self.why {
            kv.push(("why", w.clone()));
        }
        kv.push(("at", j::cell(self.at)));
        if self.reflex {
            kv.push(("reflex", j::b(true)));
        }
        j::o(kv)
    }
    /// `${failed.why || failed.reason}`
    fn why_text(&self) -> String {
        match &self.why {
            Some(Json::Str(s)) if !s.is_empty() => s.clone(),
            Some(Json::Null) | None | Some(Json::Str(_)) => {
                self.reason.clone().unwrap_or_else(|| "undefined".into())
            }
            Some(Json::Bool(false)) => self.reason.clone().unwrap_or_else(|| "undefined".into()),
            Some(Json::Num(n)) if *n == 0.0 || n.is_nan() => {
                self.reason.clone().unwrap_or_else(|| "undefined".into())
            }
            Some(Json::Num(n)) => num_text(*n),
            Some(Json::Bool(true)) => "true".into(),
            Some(_) => "[object Object]".into(),
        }
    }
}

/// A number as a JS template string writes it (integers without a fraction; -0 as 0).
pub fn num_text(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        }
    } else {
        format!("{n}")
    }
}

/// `{ ok, reason?, detail? }` of the walk, before `done` adds `detail.nav`.
fn res(ok: bool, reason: Option<&str>, detail: Option<Json>) -> Json {
    let mut kv = vec![("ok", j::b(ok))];
    if let Some(r) = reason {
        kv.push(("reason", j::s(r)));
    }
    if let Some(d) = detail {
        kv.push(("detail", d));
    }
    j::o(kv)
}

/// go.js `go(env, target, o)`: walk to `target`. {ok, reason?, detail: {nav: {segments, steps, ...}}, left?}.
pub fn go<'a>(env: &'a mut dyn Env, target: Target, o: GoOpts) -> super::env::Step<'a, Json> {
    Box::pin(async move {
        if o.dig_structure {
            env.set_dig_structure(true);
        }
        let mut r = walk(env, target, o).await;
        let reason = r.get("reason").str().unwrap_or("").to_string();
        if r.get("ok").bool() != Some(true)
            && !o.no_sweep
            && !matches!(
                reason.as_str(),
                "cancelled" | "died" | "disconnected" | "wrong_dimension"
            )
        {
            let ts = env.now();
            let sw = sweep(env, 12, if o.deadline.is_some() { 8.0 } else { 48.0 }).await;
            if r.get("detail").has("nav") {
                let dt = env.now() - ts;
                r = with_nav(r, |nav| {
                    let mut kv = nav.obj().to_vec();
                    set_kv(&mut kv, "sweptAfter", j::n(f64::from(sw.removed)));
                    let prev = nav.get("sweepMs").num().unwrap_or(0.0);
                    set_kv(&mut kv, "sweepMs", j::n(prev + dt));
                    Json::Obj(kv)
                });
            }
        }
        if o.dig_structure {
            env.set_dig_structure(false);
        }
        r
    })
}

fn set_kv(kv: &mut Vec<(String, Json)>, k: &str, v: Json) {
    match kv.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => kv.push((k.to_string(), v)),
    }
}

fn with_nav(r: Json, f: impl FnOnce(&Json) -> Json) -> Json {
    let mut kv = r.obj().to_vec();
    if let Some(d) = kv.iter_mut().find(|e| e.0 == "detail") {
        let mut dk = d.1.obj().to_vec();
        if let Some(n) = dk.iter_mut().find(|e| e.0 == "nav") {
            n.1 = f(&n.1);
        }
        d.1 = Json::Obj(dk);
    }
    Json::Obj(kv)
}

fn here_json(c: [i32; 3]) -> Json {
    j::cell(c)
}

async fn walk(env: &mut dyn Env, target: Target, o: GoOpts) -> Json {
    let mut info = Info::new();
    let surface = target.surface;
    let lvl = target.level.is_some() && target.y.is_none();
    let ty = if surface {
        None
    } else {
        target.y.or(if lvl { target.level } else { None })
    };
    let t = [target.x, target.z];
    let near = o.near.unwrap_or(1.0);
    let near_y = o.near_y.unwrap_or(if lvl { 8.0 } else { 1.0 });
    let goal = if surface {
        let h = env.here();
        let io = env.io().clone();
        let rules = env.rules().clone();
        let b = io.bot();
        let g = Goal::surface(&mut Wv::of(&b, &rules), h);
        g
    } else {
        Goal::cell(t[0], ty, t[1], near, near_y)
    };
    macro_rules! done {
        ($r:expr) => {{
            let r: Json = $r;
            let at = env.here();
            let d = r.get("detail").clone();
            let d = j::merge(
                if d.is_null() || d.absent() {
                    j::o(vec![])
                } else {
                    d
                },
                j::o(vec![("nav", info.json(at))]),
            );
            return j::merge(r, j::o(vec![("detail", d)]));
        }};
    }
    env.say(&format!(
        "goal {} near {near}/{near_y} from {:?}",
        if surface {
            "surface".to_string()
        } else {
            target.to_json().to_string()
        },
        env.here()
    ));
    let mut refused: HashSet<[i32; 3]> = HashSet::new();
    let mut best_d = if surface {
        f64::INFINITY
    } else {
        progress_dist(env.here(), t, ty)
    };
    let (mut still, mut fails_here, mut first_fail_at, mut swept, mut no_node) =
        (0u32, 0u32, 0.0f64, false, 0u32);
    let mut last_fail: Option<String> = None;
    let max_seg = o.max_segments.filter(|m| *m > 0).unwrap_or(80);
    // B2: where the walk last waited for chunks and how long it has waited there
    let (mut chunk_at, mut chunk_waited) = (None::<[i32; 3]>, 0.0f64);
    let goal_here = |env: &dyn Env, goal: &Goal| -> bool {
        let h = env.here();
        let io = env.io().clone();
        let rules = env.rules().clone();
        let b = io.bot();
        let v = goal.is(&mut Wv::of(&b, &rules), h, NK::Stand);
        v
    };
    let mut night_retries = 0u32;
    let mut seg = 0;
    while seg < max_seg {
        seg += 1;
        if env.cancel().is_set() {
            done!(res(false, Some("cancelled"), None));
        }
        if env.wrong_dim() {
            done!(res(false, Some("wrong_dimension"), None));
        }
        if let Some(dl) = o.deadline.filter(|d| *d != 0.0) {
            if env.now() > dl && !goal_here(env, &goal) {
                done!(res(
                    false,
                    Some("timeout"),
                    Some(j::o(vec![("why", j::s("the caller's deadline passed"))]))
                ));
            }
        }
        let here = env.here();
        if goal_here(env, &goal) {
            let mut td = tidy(env, 4.2).await;
            info.add("removed", f64::from(td.removed));
            if td
                .left
                .iter()
                .any(|r| r.cell[0] == here[0] && r.cell[2] == here[2] && r.cell[1] == here[1] - 1)
            {
                if let Some(off) = step_off(env, here, &goal) {
                    if exec(env, "move_to", j::cell(off), ticks(120)).await.ok {
                        td = tidy(env, 4.2).await;
                        info.add("removed", f64::from(td.removed));
                    }
                }
            }
            if !o.no_sweep && !swept {
                swept = true;
                let ts = env.now();
                let sw = sweep(
                    env,
                    12,
                    if o.deadline.is_some_and(|d| d != 0.0) {
                        8.0
                    } else {
                        48.0
                    },
                )
                .await;
                info.add("sweepMs", env.now() - ts);
                info.add("removed", f64::from(sw.removed));
                if sw.left != 0 {
                    info.set("sweptLeft", f64::from(sw.left));
                }
                if !goal_here(env, &goal) {
                    continue;
                }
                td = tidy(env, 4.2).await;
            }
            info.set("left", td.left.len() as f64);
            let mut r = res(true, None, None);
            if !td.left.is_empty() {
                r = j::merge(
                    r,
                    j::o(vec![(
                        "left",
                        j::a(td.left.iter().map(|r| j::cell(r.cell)).collect()),
                    )]),
                );
            }
            done!(r);
        }
        // the night under the open sky: dig in until the morning
        let sky = {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let v = plan::sees_sky(&mut Wv::of(&b, &rules), here[0], here[1], here[2], 319);
            v
        };
        if !o.no_shelter && shelter::night_now(env) && sky {
            let mut dc = DigCost::of(&env.io().bot());
            let sh = shelter::shelter(env, &mut |n: &str| dc.cost(n), 12.0 * 60000.0).await;
            info.add("nights", 1.0);
            info.add("waited", sh.waited);
            env.say(&format!("night: {:?}", sh));
            // (unit b2night: a breached shelter, however short, sends the walker back to dig in again)
            if sh.ok
                && ((sh.waited != 0.0 && !sh.waited.is_nan())
                    || sh.reason.as_deref() == Some("breached"))
            {
                continue;
            }
            // unit b2night: a reflex (a creeper, a zombie) cancelled the digging: the walker waits until the reflex lets go and digs in
            // again where the bot is, instead of walking on through the night (at most six times a walk)
            if !sh.ok
                && sh.reason.as_deref() == Some("cancelled")
                && !env.cancel().is_set()
                && night_retries < 6
            {
                night_retries += 1;
                let mut i = 0;
                while i < 150 && env.rules().preempted() {
                    env.sleep(100.0).await;
                    i += 1;
                }
                continue;
            }
        }
        let y0 = here[1];
        let score_y0 = if surface { None } else { Some(f64::from(y0)) };
        // under water: up to the surface first
        let (in_water, on_node) = {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let iw = b.act.body.entity.in_water;
            let n = plan::node_kind_of(&mut Wv::of(&b, &rules), here[0], here[1], here[2], false)
                .is_some();
            (iw, n)
        };
        if in_water && !on_node {
            env.set_control(crate::act::Key::Jump, true);
            let mut i = 0;
            loop {
                if i >= 60 {
                    break;
                }
                let (iw, n) = {
                    let h = env.here();
                    let io = env.io().clone();
                    let rules = env.rules().clone();
                    let b = io.bot();
                    let iw = b.act.body.entity.in_water;
                    let n = plan::node_kind_of(&mut Wv::of(&b, &rules), h[0], h[1], h[2], false)
                        .is_some();
                    (iw, n)
                };
                if !(iw && !n) {
                    break;
                }
                env.sleep(100.0).await;
                i += 1;
            }
            env.set_control(crate::act::Key::Jump, false);
            let h = env.here();
            let n = {
                let io = env.io().clone();
                let rules = env.rules().clone();
                let b = io.bot();
                let v =
                    plan::node_kind_of(&mut Wv::of(&b, &rules), h[0], h[1], h[2], false).is_some();
                v
            };
            if n {
                continue;
            }
        }
        // the block under the feet counts as a temporary block of its own when anybody's registered block is there
        let temps = env.temps();
        let (me, dim) = me_dim(env);
        let under = [here[0], here[1] - 1, here[2]];
        let foreign = temps.as_ref().is_some_and(|t| t.get(&dim, under).is_some());
        let own0 = |c: [i32; 3]| own_temp(temps.as_deref(), &dim, &me, c);
        let own = |c: [i32; 3]| own0(c) || (foreign && c == under);
        let under_temp = own(under);
        let (ground, in_water_now) = {
            let b = env.io().bot();
            (b.act.body.entity.on_ground, b.act.body.entity.in_water)
        };
        let start = Start {
            x: here[0],
            y: here[1],
            z: here[2],
            placed: under_temp,
            ground: ground && !in_water_now,
        };
        let tp = env.now();
        let spots: Vec<Spot> = env.spots();
        let pack = env.pack_blocks();
        let has_keep = env.keep([here[0], here[1], here[2]]).is_some();
        // planAsync: one slice per event-loop turn, each on the bot's world and the rules as they are at that turn (the JS rules are
        // closures read when asked: the registry, the structure, the refusals); the pack's dig costs are read once per plan (digCostFor)
        let sliced = env.sliced();
        let mut dc = DigCost::of(&env.io().bot());
        let mut run = plan::NavRun::new(
            plan::table_rc(&env.io().bot()),
            start,
            &goal,
            &PlanOpts {
                no_dig: o.no_dig,
                no_place: o.no_place,
                max_nodes: Some(o.max_nodes.filter(|n| *n != 0.0).unwrap_or(14000.0)),
                foot_nodes: o.foot_nodes,
                blocks: pack,
                foreign_floor: foreign && !own0(under),
                score_y0,
            },
        );
        let planned = loop {
            let s = {
                let io = env.io().clone();
                let rules = env.rules().clone();
                let b = io.bot();
                let mut dig = |n: &str| dc.cost(n);
                let envr: &dyn Env = &*env;
                let mut protected = |x: i32, y: i32, z: i32, n: &str| {
                    protected_for(
                        &b,
                        &rules,
                        envr,
                        &refused,
                        &spots,
                        (&me, &dim),
                        temps.as_deref(),
                        [x, y, z],
                        n,
                    )
                };
                let mut keep = |x: i32, y: i32, z: i32| envr.keep([x, y, z]) == Some(true);
                let mut is_temp = |x: i32, y: i32, z: i32| own([x, y, z]);
                let mut nr = NavRules {
                    dig: Some(&mut dig),
                    protected: Some(&mut protected),
                    keep: if has_keep { Some(&mut keep) } else { None },
                    is_temp: Some(&mut is_temp),
                };
                let mut w = Wv::of(&b, &rules);
                run.slice(&mut w, &mut nr)
            };
            match s {
                plan::Sliced::Done(p) => break p,
                plan::Sliced::Yield if sliced => env.next_slice().await,
                plan::Sliced::Yield => {}
            }
        };
        // the turns the sliced searches gave back, when they were not given between the slices
        if !sliced && run.yields() > 0 {
            env.plan_turns(run.yields()).await;
        }
        info.add("segments", 1.0);
        info.add("planMs", env.now() - tp);
        let Some(planned) = planned else {
            env.sleep(400.0).await;
            info.add("waitMs", 400.0);
            no_node += 1;
            if no_node > 20 {
                done!(res(
                    false,
                    Some("stuck"),
                    Some(j::o(vec![
                        (
                            "why",
                            j::s("the bot is not standing anywhere the planner can start from")
                        ),
                        ("at", here_json(here)),
                    ]))
                ));
            }
            continue;
        };
        if planned.path.len() <= 1 {
            // B2: at the edge of the loaded chunks toward the goal the missing chunks close the way, not the terrain: wait for them
            // (up to CHUNK_WAIT_MS at one spot) and plan again; the wait is not a segment
            if !surface {
                if chunk_at != Some(here) {
                    (chunk_at, chunk_waited) = (Some(here), 0.0);
                }
                let left = CHUNK_WAIT_MS - chunk_waited;
                if left > 0.0 {
                    match wait_chunks(env, t, left, o.deadline).await {
                        ChunkWait::NoEdge => {}
                        ChunkWait::Arrived(ms) => {
                            if nav_trace() {
                                eprintln!("[nav] chunks arrived after {ms} ms at {here:?}");
                            }
                            chunk_waited += ms;
                            info.add("chunkWaitMs", ms);
                            seg -= 1;
                            continue;
                        }
                        ChunkWait::GaveUp(ms) => {
                            if nav_trace() {
                                eprintln!("[nav] no chunks after {ms} ms at {here:?}");
                            }
                            info.add("chunkWaitMs", ms)
                        }
                    }
                }
            }
            done!(res(
                false,
                Some("unreachable"),
                Some(j::o(vec![
                    (
                        "why",
                        j::s(if planned.partial {
                            "no move gets the bot any closer (every way is closed or unsafe)"
                        } else {
                            "no way"
                        })
                    ),
                    ("expanded", j::n(planned.expanded)),
                ]))
            ));
        }
        let list = steps(&planned.path);
        if nav_trace() {
            let l: Vec<String> = list
                .iter()
                .map(|s| {
                    let c: Vec<String> = s
                        .cells
                        .iter()
                        .map(|n| format!("{},{},{}", n.x, n.y, n.z))
                        .collect();
                    format!("{}[{}]", s.kind, c.join(" "))
                })
                .collect();
            eprintln!(
                "[nav] {:?} plan{} {}",
                env.here(),
                if planned.partial { " (partial)" } else { "" },
                l.join(" ")
            );
        }
        let mut failed: Option<Failed> = None;
        for s in &list {
            if env.cancel().is_set() {
                done!(res(false, Some("cancelled"), None));
            }
            if let Some(dl) = o.deadline.filter(|d| *d != 0.0) {
                if env.now() > dl {
                    done!(res(
                        false,
                        Some("timeout"),
                        Some(j::o(vec![(
                            "why",
                            j::s("the caller's deadline passed (between steps)")
                        )]))
                    ));
                }
            }
            feed(env).await;
            let tm = env.now();
            let r = perform(env, s).await;
            info.add("moveMs", env.now() - tm);
            if !r.ok && r.reason() == "cancelled" && !env.cancel().is_set() {
                let mut i = 0;
                while i < 150 && env.rules().preempted() {
                    env.sleep(100.0).await;
                    i += 1;
                }
                info.add("fights", 1.0);
                failed = Some(Failed {
                    step: s.kind,
                    reason: Some("interrupted".into()),
                    why: None,
                    at: env.here(),
                    reflex: true,
                });
                break;
            }
            info.add("steps", 1.0);
            match s.kind {
                "pillar" => info.add("pillars", s.cells.len() as f64),
                "bridge" => info.add("bridges", s.cells.len() as f64),
                "dig" | "digdown" => info.add("digs", 1.0),
                _ => {}
            }
            if !r.ok
                && (s.kind == "dig" || s.kind == "digdown")
                && matches!(r.reason(), "protected" | "invalid_target")
            {
                let tg = r.detail.get("target");
                let cells: Vec<[i32; 3]> = if !tg.absent() && !tg.is_null() {
                    vec![[
                        tg.get("x").num().unwrap_or(f64::NAN) as i32,
                        tg.get("y").num().unwrap_or(f64::NAN) as i32,
                        tg.get("z").num().unwrap_or(f64::NAN) as i32,
                    ]]
                } else {
                    s.cells.last().map(|c| c.dig.clone()).unwrap_or_default()
                };
                for c in cells {
                    refused.insert(c);
                }
            }
            if !r.ok {
                let d = &r.detail;
                let why = {
                    let w = d.get("why");
                    let truthy = |v: &Json| match v {
                        Json::Null => false,
                        Json::Bool(b) => *b,
                        Json::Num(n) => *n != 0.0 && !n.is_nan(),
                        Json::Str(s) => !s.is_empty(),
                        _ => !v.absent(),
                    };
                    if d.absent() || d.is_null() {
                        None
                    } else if truthy(w) {
                        Some(w.clone())
                    } else {
                        let g = d.get("goal");
                        if g.absent() {
                            None
                        } else {
                            Some(g.clone())
                        }
                    }
                };
                let f = Failed {
                    step: s.kind,
                    reason: r.reason.clone(),
                    why,
                    at: env.here(),
                    reflex: false,
                };
                if fatal(r.reason()) {
                    let rr = r.reason().to_string();
                    done!(res(
                        false,
                        Some(&rr),
                        Some(j::o(vec![("failed", f.json())]))
                    ));
                }
                failed = Some(f);
                break;
            }
            if matches!(s.kind, "walk" | "dig" | "digdown") {
                let td = tidy(env, 4.2).await;
                info.add("removed", f64::from(td.removed));
            }
        }
        if let Some(f) = failed.as_ref() {
            if nav_trace() {
                eprintln!("[nav] {:?} failed {}", env.here(), f.json());
                let h = env.here();
                for dy in -1..=2 {
                    let mut row = Vec::new();
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            let n = name_at(env, [h[0] + dx, h[1] + dy, h[2] + dz]);
                            row.push(format!(
                                "{dx},{dz}:{}",
                                n.strip_prefix("minecraft:").unwrap_or(&n)
                            ));
                        }
                    }
                    eprintln!("[nav]   dy {dy}: {}", row.join(" "));
                }
            }
            info.add("replans", 1.0);
            let k = format!("{},{},{}:{}", f.at[0], f.at[1], f.at[2], f.step);
            if f.reason.as_deref() != Some("interrupted") {
                if last_fail.as_deref() == Some(k.as_str()) {
                    fails_here += 1;
                } else {
                    fails_here = 1;
                    first_fail_at = env.now();
                }
                last_fail = Some(k);
            }
            if fails_here >= 4 && env.now() - first_fail_at > 60000.0 {
                let reason = f
                    .reason
                    .clone()
                    .filter(|r| !r.is_empty())
                    .unwrap_or("stuck".into());
                let why = format!(
                    "the same step failed four times here: {} ({})",
                    f.step,
                    f.why_text()
                );
                done!(res(
                    false,
                    Some(&reason),
                    Some(j::o(vec![("why", j::s(&why)), ("failed", f.json())]))
                ));
            }
            let ms = f64::min(4000.0, 250.0 * f64::from(1u32 << fails_here.min(4)));
            env.sleep(ms).await;
            info.add("waitMs", ms);
        }
        let now = env.here();
        let d = if surface {
            0.0
        } else {
            progress_dist(now, t, ty)
        };
        let interrupted = failed
            .as_ref()
            .is_some_and(|f| f.reason.as_deref() == Some("interrupted"));
        if !surface && !interrupted {
            if d < best_d - 2.0 {
                best_d = d;
                still = 0;
            } else {
                still += 1;
                let sa = o.stuck_after.filter(|s| *s != 0).unwrap_or(8);
                if still >= sa {
                    let mut kv = vec![(
                        "why",
                        j::s(&format!(
                            "{sa} segments without getting closer ({} blocks left)",
                            num_text(round(d))
                        )),
                    )];
                    if let Some(f) = failed.as_ref() {
                        kv.push(("failed", f.json()));
                    }
                    done!(res(false, Some("stuck"), Some(j::o(kv))));
                }
            }
        }
    }
    done!(res(
        false,
        Some("timeout"),
        Some(j::o(vec![(
            "why",
            j::s(&format!("more than {max_seg} segments"))
        )]))
    ));
}

/// NAV_TRACE=1: the walker prints each plan (steps and cells) and each failed step to stderr (diagnosis of a simulated run, unit B1).
fn nav_trace() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("NAV_TRACE").is_ok_and(|v| v == "1"))
}

/// `feed`'s rule: eat between steps when the food bar is below 18, hurt or not, or below 20 when hurt below 12. Vanilla heals only from
/// 18 food up: move_b's bot lost its last 13 health to arrows at 17 food (unit SIMDET), and later walked into five zombies and a
/// skeleton at full health but 17 food, so it healed nothing in the fight and died (unit B1). A player keeps the bar topped up in a cave.
pub fn wants_meal(food: i64, hp: f64) -> bool {
    food < 18 || (hp < 12.0 && food < 20)
}

/// go.js watch's `feed`: hunger is fed between steps. A meal a reflex took the body from (a fight: the sword in hand, the use key
/// let go) is eaten again once the reflex is over, at most twice more: before, the walk went on hurt and hungry with the food unused
/// until its next step, and move_b's bot died at 2 health with 31 cooked beef in its pack (unit SIMDET).
async fn feed(env: &mut dyn Env) {
    for _ in 0..3 {
        let (food, health) = {
            let b = env.io().bot();
            (b.session.state.food, b.session.state.health)
        };
        let Some(food) = food else { return };
        let hp = health.map_or(f64::NAN, f64::from);
        if !wants_meal(i64::from(food), hp) {
            return;
        }
        let r = exec(env, "eat", j::o(vec![]), ticks(200)).await;
        if r.ok || r.reason() != "cancelled" || env.cancel().is_set() {
            return;
        }
        let mut i = 0;
        while i < 150 && env.rules().preempted() {
            env.sleep(100.0).await;
            i += 1;
        }
    }
}

/// go.js `protectedFor(env, refused)`: cells the walk leaves alone (containers and beds, the structure, another bot's temporary blocks,
/// what `mine` would refuse, another bot's feet).
#[allow(clippy::too_many_arguments)]
pub fn protected_for(
    bot: &crate::bot::Bot,
    rules: &crate::skills::Rules,
    env: &dyn Env,
    refused: &HashSet<[i32; 3]>,
    spots: &[Spot],
    (me, dim): (&str, &str),
    temps: Option<&dyn super::env::TempList>,
    c: [i32; 3],
    n: &str,
) -> bool {
    if refused.contains(&c) {
        return true;
    }
    if is_box(n) || is_bed(n) {
        return true;
    }
    if env.keep(c) == Some(true) {
        return true;
    }
    if let Some(r) = temps.and_then(|t| t.get(dim, c)) {
        if r.by.as_deref().is_some_and(|b| !b.is_empty() && b != me) {
            return true;
        }
    }
    let plain = n.strip_prefix("minecraft:").unwrap_or(n);
    if refusal(bot, rules, c, plain).is_some() {
        return true;
    }
    spots.iter().any(|s| {
        let fy = s.pos[1].floor() as i32;
        s.name != me
            && s.pos[0].floor() as i32 == c[0]
            && s.pos[2].floor() as i32 == c[2]
            && (fy - 1 == c[1] || fy == c[1] || fy + 1 == c[1])
    })
}

/// A reason of the closed list as text (for callers comparing results).
pub fn reason_str(r: Reason) -> &'static str {
    r.as_str()
}

#[cfg(test)]
mod b1_tests {
    #[test]
    fn b1_feed_keeps_the_food_bar_at_18_even_at_full_health() {
        assert!(super::wants_meal(17, 20.0));
        assert!(super::wants_meal(14, 20.0));
        assert!(!super::wants_meal(18, 20.0));
        assert!(!super::wants_meal(18, 12.0));
        assert!(super::wants_meal(19, 11.0));
        assert!(!super::wants_meal(20, 3.0));
    }
}
