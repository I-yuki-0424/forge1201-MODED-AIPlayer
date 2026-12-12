//! Port of src/build/move.js (docs/proposed/bot-rust/build-crews.md): survival movement for builders. A plan over standing cells (the Rust
//! crew search, aipcore::crew) with the moves a player makes (walk, step up, drop, pillar up on a temporary block, bridge over a gap, break
//! what is in the way, dig down, sink), and their execution with the bot's own physics and inputs (look, forward, jump, sneak, a click, a
//! dig). Every move is checked against where the server puts the bot; a move that does not end where planned ends the run, the caller plans
//! again.
//!
//! - this file: the constants, the name rules (as the table's crew bits), the plan's result types, the process counters ([`PLANS`]),
//!   [`MoverHooks`] (what the mover asks of and tells the build job), `feet`, `tool_for`, `dig_ticks_of`;
//! - `plan`: the search glue (move.js `plan` / `plan0` / `planRust` and the parts of `View` the mover itself reads: [`plan::MView`]);
//! - `sight`: the pieces of src/build/place.js the mover uses (`rayFirst`, `clickable`, `faceOf`, `full`, `botWorld`);
//! - `moves`: the [`Mover`] and its methods (async, over the bot's [`crate::skills::exec::Io`]).
//!
//! JS `planJs` is not ported: the JS default for the crew search is the Rust core (`core.enabled('crew')`, ACCEPTED on the Fabric profile).

pub mod moves;
pub mod plan;
pub mod sight;

pub use moves::{
    kind_name, to_fixed, ClickOpts, DigTool, FloodResult, GotoOpts, GotoResult, Mover, StepResult,
    Walk, Way,
};
pub use plan::{
    FloodNode, GoalCx, Kinds, Last, LavaCache, MView, PathNode, PlanOpts, PlanRun, Sliced,
    ViewMemo, Why,
};

use crate::bot::Bot;
use crate::data::dig::{dig_time, DigQuery};
use crate::data::Registry;
use aipcore::crew::Move;
use aipcore::flags::{CREW_OFFSET, CREW_PLACEABLE};
use aipcore::table::Table;
use aipcore::world::{Rules, World};
use std::collections::HashSet;
use std::sync::Mutex;

/// A cell (the ledger's).
pub type Cell = super::ledger::Cell;

/// move.js `COST`.
pub mod cost {
    pub const WALK: f64 = 4.6;
    pub const DIAG: f64 = 6.5;
    pub const UP: f64 = 9.0;
    pub const DROP: f64 = 5.0;
    pub const PILLAR: f64 = 14.0;
    pub const BRIDGE: f64 = 40.0;
    pub const TEMP: f64 = 6.0;
    pub const SWIM: f64 = 8.0;
    pub const LAVA: f64 = 60.0;
}

/// move.js `LEAN`: how far the centre goes out when leaning over an edge (0.1 beyond it, 0.2 of the body still on the block).
pub const LEAN: f64 = 0.6;
/// move.js `LEAN_DEPTH`: how deep a column of its own the bot can take back from the cell beside its top.
pub const LEAN_DEPTH: f64 = aipcore::crew::LEAN_DEPTH;

/// move.js `bridgeLean(supportTop)`: how far past its cell's middle a bridging body leans toward the gap (from a partial floor no further
/// than its own cell).
pub fn bridge_lean(support_top: f64) -> f64 {
    if support_top < 0.99 {
        0.5 - 0.3 - 0.01
    } else {
        LEAN
    }
}

/// move.js `leaveColumn(col, move, orth, level, depth)`: `Some(false)` 'go', `Some(true)` 'last', `None` never (aipcore's, the one the search
/// uses).
pub fn leave_column(col: i32, mv: Move, orth: bool, level: bool, depth: f64) -> Option<bool> {
    aipcore::crew::leave_column(col, mv, orth, level, depth)
}

/// move.js `PLACEABLE` of a state (the table's crew bit, computed from the same regex in data::table).
pub fn placeable_state(t: &Table, s: u32) -> bool {
    t.flags(s) & CREW_PLACEABLE != 0
}
/// move.js `OFFSET` of a state.
pub fn offset_state(t: &Table, s: u32) -> bool {
    t.flags(s) & CREW_OFFSET != 0
}

/// The move names in the order of aipcore's `Move` (move.js `MOVES`).
pub fn move_name(m: Move) -> &'static str {
    match m {
        Move::Start => "start",
        Move::Walk => "walk",
        Move::Up => "up",
        Move::Drop => "drop",
        Move::Swim => "swim",
        Move::Bridge => "bridge",
        Move::Pillar => "pillar",
        Move::Down => "down",
        Move::Sink => "sink",
        Move::Climb => "climb",
    }
}

/// move.js `PLANS`: the searches of the process, for the progress line (`rust` counts every search: all are the Rust core's here).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plans {
    pub n: u64,
    pub ms: f64,
    pub failed: u64,
    pub flood: u64,
    pub sinks: u64,
    pub sink_failed: u64,
    pub rust: u64,
    pub no_start: u64,
}
pub static PLANS: Mutex<Plans> = Mutex::new(Plans {
    n: 0,
    ms: 0.0,
    failed: 0,
    flood: 0,
    sinks: 0,
    sink_failed: 0,
    rust: 0,
    no_start: 0,
});
/// Changes the counters.
pub fn plans(f: impl FnOnce(&mut Plans)) {
    f(&mut PLANS.lock().unwrap_or_else(|e| e.into_inner()));
}
/// A copy of the counters.
pub fn plans_now() -> Plans {
    *PLANS.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the mover reads of itself in the job's rules (`noPillar` / `noBridge` and `bot.__mine`).
pub struct MoverRef<'a> {
    pub facts: &'a crate::build::facts::MoverFacts,
    pub mine: &'a HashSet<Cell>,
}

/// What the mover asks of the build job and tells it: move.js's `rules` object (src/build/drive.js `rules(job, bot)`), its writers and the
/// reads the mover makes outside the planner, plus the job's hooks on the mover (`between`, `bot.__onPhase`, `log`). The drive implements
/// it over the build job (its `CrewRules` for [`MoverHooks::rules`]); the tests over a fake.
pub trait MoverHooks: Send + Sync {
    /// The job's rules for one synchronous piece (a planner slice, a goal, one of the mover's views) over `bot` as it is now: `f` gets them
    /// (the rule kinds of aipcore::crew::rule except the planner's own GOAL, DIG_TICKS, LAVA_REGION, which the mover answers).
    fn rules(&self, bot: &Bot, me: &MoverRef<'_>, f: &mut dyn FnMut(&mut dyn Rules));
    /// The job's facts for one whole search, copied once (None: the job has no such copy): `rules_on` then answers from it without the job's lock.
    fn snapshot(&self, _bot: &Bot) -> Option<Snap> {
        None
    }
    /// `rules` over a `snapshot` of this hooks' (the default: the live job).
    fn rules_on(
        &self,
        bot: &Bot,
        me: &MoverRef<'_>,
        _snap: &Snap,
        f: &mut dyn FnMut(&mut dyn Rules),
    ) {
        self.rules(bot, me, f)
    }
    /// Which rule kinds exist (bit k: kind k; planRust's `mask` without the planner's kinds).
    fn mask(&self) -> u32;
    /// `rules.temp()`: the item for temporary blocks, or None.
    fn temp(&self, bot: &Bot) -> Option<String>;
    /// `rules.ownTemp` (None: the rule is absent).
    fn own_temp(&self, bot: &Bot, c: Cell) -> Option<bool>;
    /// `rules.ownPillar` (None: absent).
    fn own_pillar(&self, bot: &Bot, c: Cell) -> Option<bool>;
    /// `rules.isTemp` (None: absent).
    fn is_temp(&self, bot: &Bot, c: Cell) -> Option<bool>;
    /// `rules.mayDig` (None: absent).
    fn may_dig(&self, bot: &Bot, c: Cell) -> Option<bool>;
    /// `rules.buildBlock`: the blueprint's plain block the bot carries for the cell (None: none, or the rule is absent).
    fn build_block(&self, bot: &Bot, c: Cell) -> Option<String>;
    /// `rules.onTemp(cell, how, item)`: a temporary block is about to be placed there (before the click).
    fn on_temp(&mut self, bot: &Bot, c: Cell, how: &str, item: &str);
    /// `rules.onUntemp(cell)`: this mover dug its temporary block there.
    fn on_untemp(&mut self, bot: &Bot, c: Cell);
    /// `rules.onDug(cell, name)`: this mover broke a block there.
    fn on_dug(&mut self, bot: &Bot, c: Cell, name: &str);
    /// `rules.onTempFail(cell, why)`: a removal that did not work.
    fn on_temp_fail(&mut self, bot: &Bot, c: Cell, why: &str);
    /// `rules.onRoute(route)`: the blocks the route stands on.
    fn on_route(&mut self, bot: &Bot, route: &[PathNode]);
    /// `rules.onRouteDone()`.
    fn on_route_done(&mut self, bot: &Bot);
    /// `rules.onPillar(step)`.
    fn on_pillar(&mut self, bot: &Bot, s: &PathNode);
    /// `bot.__onPhase({phase: 'walk', cells})`: the planned way for the in-game display.
    fn on_phase(&mut self, _bot: &Bot, _cells: &[[i32; 3]]) {}
    /// Whether the job has a `between` hook (`mover.between`).
    fn has_between(&self) -> bool {
        false
    }
    /// `await this.between()` (a colleague beside it waiting for items is served, pool.js): the drive's own future.
    fn between<'a>(
        &'a mut self,
        _io: &'a std::sync::Arc<crate::skills::exec::Io>,
    ) -> Option<crate::nav::env::Step<'a, ()>> {
        None
    }
    /// place.js `ways(P.botWorld(bot), c, {name: item, props}, item, [me], {max: 1, sneakAlways})[0]` (build/place.rs's): None by default.
    #[allow(clippy::too_many_arguments)]
    fn ways(
        &self,
        _bot: &Bot,
        _item: &str,
        _c: [i32; 3],
        _props: &[(String, String)],
        _me: [i32; 3],
        _sneak_always: bool,
    ) -> Option<Way> {
        None
    }
    /// The mover's `log` (the drive's job log).
    fn log(&mut self, _line: &str) {}
    /// `Date.now()` as the mover reads it, for the plan's slices and budget, the 5 s lava regions, the bad pillar / bridge times: by default
    /// the bot's wall clock (constant inside one pass, as the JS game clock on the simulator).
    fn now(&self, bot: &Bot) -> f64 {
        bot.act.at.wall
    }
}

/// The bot's own world (its snapshot with its predictions in front), as mineflayer's `bot.world`; an empty world when it has none.
pub fn bot_world(bot: &Bot) -> Box<dyn World + '_> {
    struct NoWorld;
    impl World for NoWorld {
        fn state(&mut self, _: i32, _: i32, _: i32) -> Option<u32> {
            None
        }
    }
    match bot.session.world() {
        Some(w) => Box::new(bot.act.overlay.over(w.snapshot_for(bot.session.bot))),
        None => Box::new(NoWorld),
    }
}

/// `bot.blockAt(p, false)` as the mover reads it: (state, name, boundingBox is 'block', shapes), None when not loaded.
#[derive(Clone, Debug)]
pub struct Blk {
    pub state: u32,
    pub name: String,
    pub block_box: bool,
    pub shapes: Vec<[f64; 6]>,
}

pub fn block_at(bot: &Bot, x: i32, y: i32, z: i32) -> Option<Blk> {
    let s = bot_world(bot).state(x, y, z)?;
    Some(blk_of(&bot.kit.reg, &bot.kit.table, s))
}
pub fn blk_of(reg: &Registry, t: &Table, s: u32) -> Blk {
    Blk {
        state: s,
        name: reg.state_name(s).to_string(),
        block_box: t.flags(s) & aipcore::flags::BLOCK_BOX != 0,
        shapes: reg.shapes(s).map(<[_]>::to_vec).unwrap_or_default(),
    }
}

/// move.js `feet(bot)`: the cell of the body's feet (module doc of move.js: on the ground on a partial block the feet are the cell over it).
pub fn feet(bot: &Bot) -> [i32; 3] {
    let e = &bot.act.body.entity;
    let mut w = bot_world(bot);
    feet_in(&mut *w, &bot.kit.reg, &bot.kit.table, e.pos, e.on_ground)
}

/// [`feet`] over any world (the L3 fixtures).
pub fn feet_in(
    w: &mut dyn World,
    reg: &Registry,
    t: &Table,
    p: [f64; 3],
    on_ground: bool,
) -> [i32; 3] {
    let x = p[0].floor() as i32;
    let z = p[2].floor() as i32;
    let plain = [x, (p[1] + 0.16).floor() as i32, z];
    if !on_ground {
        return plain;
    }
    let y0 = (p[1] - 0.01).floor() as i32;
    let mut top = |cx: i32, cz: i32| -> Option<f64> {
        let s = w.state(cx, y0, cz)?;
        let b = blk_of(reg, t, s);
        if !b.block_box || b.shapes.is_empty() {
            return None;
        }
        let mut t = f64::NEG_INFINITY;
        for q in &b.shapes {
            let (cxf, czf) = (f64::from(cx), f64::from(cz));
            if cxf + q[0] < p[0] + 0.3
                && cxf + q[3] > p[0] - 0.3
                && czf + q[2] < p[2] + 0.3
                && czf + q[5] > p[2] - 0.3
            {
                t = aipcore::jsmath::max(t, f64::from(y0) + q[4]);
            }
        }
        ((t - p[1]).abs() < 0.06).then_some(t)
    };
    let mut cells = vec![(x, z)];
    for cx in [(p[0] - 0.3).floor() as i32, (p[0] + 0.29).floor() as i32] {
        for cz in [(p[2] - 0.3).floor() as i32, (p[2] + 0.29).floor() as i32] {
            if !cells.contains(&(cx, cz)) {
                cells.push((cx, cz));
            }
        }
    }
    for (cx, cz) in cells {
        if top(cx, cz).is_none() {
            continue;
        }
        return [cx, y0 + 1, cz];
    }
    plain
}

/// move.js `TIER`.
const TIER: [&str; 6] = ["netherite", "diamond", "iron", "golden", "stone", "wooden"];

/// move.js `toolFor(bot, block)` over the pack `items` ((name, item id) in `bot.inventory.items()` order) and the block's material: the
/// tool class of the material (pickaxe, shovel, axe, hoe; shears for leaves, wool, cobwebs by name), the best tier carried (a stable sort
/// on TIER's index, -1 for a name outside it): its index in `items`, or None.
pub fn tool_for(items: &[(String, i32)], material: &str, name: &str) -> Option<usize> {
    let cls = if material.contains("pickaxe") {
        "pickaxe"
    } else if material.contains("shovel") {
        "shovel"
    } else if material.contains("axe") {
        "axe"
    } else if material.contains("hoe") {
        "hoe"
    } else if name.contains("leaves") || name.contains("wool") || name.contains("cobweb") {
        "shears"
    } else {
        return None;
    };
    let suffix = format!("_{cls}");
    let mut cand: Vec<usize> = (0..items.len())
        .filter(|&i| {
            if cls == "shears" {
                items[i].0 == "shears"
            } else {
                items[i].0.ends_with(&suffix)
            }
        })
        .collect();
    let tier = |n: &str| {
        let first = n.split('_').next().unwrap_or("");
        TIER.iter()
            .position(|t| *t == first)
            .map_or(-1, |p| p as i64)
    };
    cand.sort_by_key(|&i| tier(&items[i].0));
    cand.first().copied()
}

/// A hooks' copy of the job's facts for one search (see [`MoverHooks::snapshot`]).
pub type Snap = std::sync::Arc<dyn std::any::Any + Send + Sync>;

/// The pack as `toolFor` reads it: (name, item id) of `bot.inventory.items()`.
pub fn pack_of(bot: &Bot) -> Vec<(String, i32)> {
    bot.inv
        .inventory
        .items()
        .iter()
        .map(|(_, i)| (i.name.to_string(), i.id))
        .collect()
}

/// move.js `digTicksOf(bot, b)`: ticks to dig state `s` with the tool the dig will use (prismarine's `digTime(tool.type, false, false,
/// false, [], {})`: on the ground, not in water, no enchantments, no effects), `ceil(ms / 50) + 2`.
pub fn dig_ticks_of(reg: &Registry, items: &[(String, i32)], s: u32) -> f64 {
    let Some(def) = reg.block_of_state(s) else {
        // (prismarine throws on an unknown block: move.js catches it)
        return 40.0;
    };
    let tool = tool_for(items, &def.material, &def.name);
    let ms = dig_time(
        reg,
        def,
        &DigQuery {
            held: tool.and_then(|t| u32::try_from(items[t].1).ok()),
            ..DigQuery::default()
        },
    );
    (ms / 50.0).ceil() + 2.0
}

/// Counts the temporary item in the pack (`bot.inventory.items().filter(name === t).reduce(count)`).
pub fn count_of(bot: &Bot, item: &str) -> f64 {
    bot.inv
        .inventory
        .items()
        .iter()
        .filter(|(_, i)| &*i.name == item)
        .map(|(_, i)| f64::from(i.count))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_lean_and_tiers() {
        assert_eq!(bridge_lean(1.0), LEAN);
        assert_eq!(bridge_lean(0.5), 0.5 - 0.3 - 0.01);
        let items = vec![
            ("wooden_pickaxe".to_string(), 1),
            ("iron_pickaxe".to_string(), 2),
            ("copper_pickaxe".to_string(), 3),
            ("stone_axe".to_string(), 4),
            ("shears".to_string(), 5),
        ];
        // (an unknown tier sorts first, as TIER.indexOf gives -1)
        assert_eq!(tool_for(&items, "mineable/pickaxe", "stone"), Some(2));
        assert_eq!(tool_for(&items, "mineable/axe", "oak_log"), Some(3));
        assert_eq!(
            tool_for(&items, "leaves;mineable/hoe", "oak_leaves"),
            None,
            "hoe before the leaves' shears"
        );
        assert_eq!(tool_for(&items, "default", "white_wool"), Some(4));
        assert_eq!(tool_for(&items, "default", "glass"), None);
    }

    struct Mk(aipcore::world::Grid);
    impl plan::MkWorld for Mk {
        fn mk(&self) -> Box<dyn World + '_> {
            Box::new(self.0.clone())
        }
    }
    fn kit() -> (std::sync::Arc<Registry>, std::sync::Arc<Table>) {
        let reg = std::sync::Arc::new(Registry::vanilla());
        let k = crate::bot::Kit::new(reg.clone()).expect("kit");
        (reg, std::sync::Arc::new(k.table.clone()))
    }
    fn state(reg: &Registry, n: &str) -> u32 {
        reg.block_by_name(n).expect(n).default_state
    }

    /// tests/test_build_partial_pure.js part 1 (feet) and the bridge lean (b081r4 / b081z5).
    #[test]
    fn feet_over_partial_blocks_and_the_bridge_lean() {
        let (reg, t) = kit();
        let mut g = aipcore::world::Grid::default();
        g.set(0, 76, 0, state(&reg, "smooth_stone_slab"));
        g.set(5, 76, 0, state(&reg, "white_bed"));
        g.set(9, 75, 0, state(&reg, "stone"));
        let f = |g: &mut aipcore::world::Grid, p: [f64; 3], og: bool| feet_in(g, &reg, &t, p, og);
        assert_eq!(
            f(&mut g, [0.5, 76.5, 0.5], true),
            [0, 77, 0],
            "on a slab: the cell over it"
        );
        assert_eq!(f(&mut g, [5.5, 76.5625, 0.5], true), [5, 77, 0], "on a bed");
        assert_eq!(
            f(&mut g, [9.5, 76.0, 0.5], true),
            [9, 76, 0],
            "negative control: a full block, its own cell"
        );
        assert_eq!(
            f(&mut g, [0.5, 76.5, 0.5], false),
            [0, 76, 0],
            "negative control: in the air, the plain rule"
        );
        assert_eq!(
            f(&mut g, [10.2, 76.0, 0.5], true),
            [9, 76, 0],
            "on the edge of the block beside"
        );
        assert!(
            0.5 + bridge_lean(0.5) + 0.3 < 1.0,
            "off a slab the body keeps out of the next cell"
        );
        assert_eq!(bridge_lean(1.0), LEAN);
    }

    /// tests/test_build_partial_pure.js part 4: a claimed block of its own column still stands for the way down (unpillar's
    /// `stands(.., {doomedToo: false})`).
    #[test]
    fn doomed_too_false_stands_for_the_way_down() {
        let (reg, t) = kit();
        let mut g = aipcore::world::Grid::default();
        let p = state(&reg, "pumpkin");
        g.set(0, 64, 0, p);
        g.set(0, 65, 0, p);
        struct Doomed;
        impl Rules for Doomed {
            fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
                match k {
                    aipcore::crew::rule::DOOMED => f64::from(u8::from((x, y, z) == (0, 64, 0))),
                    aipcore::crew::rule::CAN_DIG => 1.0,
                    _ => 0.0,
                }
            }
        }
        let mk = Mk(g);
        let mut lava = LavaCache::default();
        let mut job = Doomed;
        let mut k = Kinds {
            job: &mut job,
            mk: &mk,
            reg: &reg,
            t: t.clone(),
            mask: 1 << aipcore::crew::rule::DOOMED,
            tools: &[],
            lava: &mut lava,
            now: 0.0,
            goal: None,
        };
        let mut memo = ViewMemo::default();
        let mut v = MView::new(
            &mut k,
            &mk,
            &reg,
            t,
            1 << aipcore::crew::rule::DOOMED,
            &mut memo,
        );
        assert!(!v.stands(0, 64, 0), "doomed to a route");
        assert!(v.stands_with(0, 64, 0, false), "it stands for the way down");
        assert!(
            !v.stands_with(0, 63, 0, false),
            "negative control: air does not stand either way"
        );
    }
}
