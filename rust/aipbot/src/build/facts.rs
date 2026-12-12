//! The build job's facts the crew planner reads, as Rust state with direct queries: the closures of src/build/drive.js `rules(job, bot)` and
//! the Mover's `noPillar` / `noBridge` (src/build/move.js) that `planRust` handed to the planner through `host_rule` (36.6 M calls back into
//! JS in the iron farm's profile, LLM-records 2026-12-01). `CrewRules` answers aipcore's rule kinds from them without leaving Rust.
//!
//! Ownership: `JobFacts` is per job (one crew, one target, one ledger), shared by the crew's bot threads behind an `RwLock`
//! (`work::shared::Job`); `BotFacts` is per bot and per search (its name, position, what it sees of the crew, its pack, its own claimed
//! cells, the clock); `MoverFacts` is per bot (its failed pillars and bridges). A search holds the job's read lock for one slice (the
//! planner memoizes rule answers per slice, as JS does: no other JS ran inside a slice), so a slice sees one consistent job state.

use super::ledger::{Cell, TempLedger};
use super::state as S;
use super::target::Target;
use crate::data::{PropValue, Registry};
use crate::work::pat::alt;
use aipcore::crew::rule;
use aipcore::world::{Rules, World};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A task's kind as the rules read it (drive.js reads only `untemp` and `clear`).
pub type TaskKind = String;

/// A depot box (`job.depot`): its cell and the offset of its lid cell (`fy` defaults to 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Depot {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub fx: i32,
    pub fy: i32,
    pub fz: i32,
}

/// The job state the rules read (BuildJob fields of the same names).
pub struct JobFacts {
    pub t: Arc<Target>,
    pub ledger: TempLedger,
    /// `job.tasks`: cell -> the task's kind
    pub tasks: HashMap<Cell, TaskKind>,
    /// `job.claims`: cell -> the bot that claimed it
    pub claims: HashMap<Cell, String>,
    /// `job.bots`: name -> its station cells (the first is where it stands)
    pub bots: HashMap<String, Vec<Cell>>,
    /// `job.columns`: (x, z) -> (by, until ms)
    pub columns: HashMap<(i32, i32), (String, f64)>,
    /// `job.routes`: bot -> (the floor cells of its current route, until ms)
    pub routes: HashMap<String, (HashSet<Cell>, f64)>,
    pub depot: Vec<Depot>,
    /// `job.sites`: the materials containers' cells
    pub sites: Vec<Cell>,
    pub anchor_at: Option<Cell>,
    /// the target's scaffolding columns (drive/column.rs, TASK-090; set once by the job): raised from their foot, so never a temporary block in them
    pub scaffold_cols: Vec<crate::build::drive::column::Column>,
}

impl JobFacts {
    /// What one search reads, copied (M2: the planner no longer holds the job's lock): the alive temporaries, the tasks `doomed` looks at
    /// (kind "untemp" or "clear"; the other 300k are never read), the claims, the crew's stations, the columns, the routes, the sites.
    pub fn for_search(&self) -> JobFacts {
        JobFacts {
            t: self.t.clone(),
            ledger: self.ledger.alive_copy(),
            tasks: self
                .tasks
                .iter()
                .filter(|(_, k)| matches!(k.as_str(), "untemp" | "clear"))
                .map(|(c, k)| (*c, k.clone()))
                .collect(),
            claims: self.claims.clone(),
            bots: self.bots.clone(),
            columns: self.columns.clone(),
            routes: self.routes.clone(),
            depot: self.depot.clone(),
            sites: self.sites.clone(),
            anchor_at: self.anchor_at,
            scaffold_cols: self.scaffold_cols.clone(),
        }
    }
    pub fn new(t: Arc<Target>, ledger: TempLedger) -> JobFacts {
        JobFacts {
            t,
            ledger,
            tasks: HashMap::new(),
            claims: HashMap::new(),
            bots: HashMap::new(),
            columns: HashMap::new(),
            routes: HashMap::new(),
            depot: Vec::new(),
            sites: Vec::new(),
            anchor_at: None,
            scaffold_cols: Vec::new(),
        }
    }
}

/// One bot's side of a search.
pub struct BotFacts<'a> {
    pub name: &'a str,
    /// `bot.entity.position`
    pub pos: [f64; 3],
    /// `crewAt(job, bot)`: the positions of the other crew members as this bot sees them (`bot.players` that are in `job.bots`)
    pub crew: &'a [[f64; 3]],
    /// `bot.inventory.items()` as (name, count)
    pub items: &'a [(String, f64)],
    /// `bot.__mine`: the temporary blocks it took (the mover's own cells)
    pub mine: &'a HashSet<Cell>,
    /// `Date.now()` for the slice
    pub now: f64,
}

/// A mover's memory of failed pillars and bridges (`badPillar`: cell -> until; `badBridge`: (cell, tx, tz) -> until).
#[derive(Clone, Debug, Default)]
pub struct MoverFacts {
    pub bad_pillar: HashMap<Cell, f64>,
    pub bad_bridge: HashMap<(Cell, i32, i32), f64>,
}

/// drive.js `UNBREAKABLE`.
pub fn unbreakable(n: &str) -> bool {
    matches!(
        n,
        "bedrock"
            | "barrier"
            | "end_portal_frame"
            | "end_portal"
            | "end_gateway"
            | "nether_portal"
            | "command_block"
            | "chain_command_block"
            | "repeating_command_block"
            | "structure_block"
            | "jigsaw"
            | "reinforced_deepslate"
            | "light"
    )
}
/// drive.js `CONTAINER`: /(chest|barrel|shulker_box|hopper|dropper|dispenser|furnace|smoker|crafter|_bed|lectern|brewing_stand|decorated_pot|respawn_anchor)$/
pub fn container(n: &str) -> bool {
    [
        "chest",
        "barrel",
        "shulker_box",
        "hopper",
        "dropper",
        "dispenser",
        "furnace",
        "smoker",
        "crafter",
        "_bed",
        "lectern",
        "brewing_stand",
        "decorated_pot",
        "respawn_anchor",
    ]
    .iter()
    .any(|s| n.ends_with(s))
}
/// job.js `FULL`: blocks that are full cubes.
pub fn full(n: &str) -> bool {
    alt(
        n,
        &[
            "stone",
            "smooth_stone",
            "cobblestone",
            "stone_bricks",
            "glass",
            "dirt",
            "netherrack",
            "obsidian",
            "blackstone",
            "basalt",
            "redstone_block",
            "iron_block",
            "gold_block",
            "diamond_block",
            "emerald_block",
            "lapis_block",
            "coal_block",
            "quartz_block",
            "tinted_glass",
            "sandstone",
            "end_stone",
            "purpur_block",
            "tuff",
            "calcite",
            "andesite",
            "diorite",
            "granite",
            "bricks",
            "mud_bricks",
        ],
        &[
            "_planks",
            "_concrete",
            "_terracotta",
            "_wool",
            "_stained_glass",
            "_log",
            "_wood",
        ],
        &["polished_", "deepslate"],
    )
}
/// drive.js `CONNECTS`: /(_pane|^iron_bars|_bars|_wall|_fence)$/
fn connects(n: &str) -> bool {
    n.ends_with("_pane") || n.ends_with("_bars") || n.ends_with("_wall") || n.ends_with("_fence")
}
pub const SHAPE_COST: f64 = 60.0;

/// `touchesShape(nameAt, x, y, z)`: would a full block here change a pane's, a wall's or a wire's shape beside it? 'pane' | 'wire' | None.
pub fn touches_shape(
    name_at: &mut dyn FnMut(i32, i32, i32) -> Option<String>,
    x: i32,
    y: i32,
    z: i32,
) -> Option<&'static str> {
    if name_at(x, y - 1, z).as_deref() == Some("redstone_wire") {
        return Some("wire");
    }
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let n = name_at(x + dx, y, z + dz).unwrap_or_default();
        if connects(&n) {
            return Some("pane");
        }
        if n == "redstone_wire"
            || name_at(x + dx, y - 1, z + dz).as_deref() == Some("redstone_wire")
        {
            return Some("wire");
        }
    }
    None
}

/// `ownBlockItem(job, x, y, z)`: the item of a plain full block the blueprint has in the cell (no state of its own, standing on the cell
/// below at most), else None.
pub fn own_block_item(t: &Target, x: i32, y: i32, z: i32) -> Option<String> {
    if !t.inside(x, y, z) {
        return None;
    }
    let i = t.idx(x, y, z);
    if t.is_air(i) {
        return None;
    }
    let w = t.state_of(i);
    let n = S::bare(&w.name);
    if !full(n) || !S::decided_props(&w.name, &w.props).is_empty() {
        return None;
    }
    let r = t.recipe_at(i)?;
    let item = r.item.clone()?;
    r.deps.iter().all(|d| *d == [0, -1, 0]).then_some(item)
}

/// The cell as `seen()` gives it: name and string properties (None: not loaded).
pub fn seen_of(reg: &Registry, s: u32) -> S::St {
    let mut props = Vec::new();
    if let Some(ps) = reg.state_properties(s) {
        for (k, v) in ps {
            let v = match v {
                PropValue::Bool(b) => b.to_string(),
                PropValue::Str(s) => s.to_string(),
            };
            props.push((k.to_string(), v));
        }
    }
    S::St {
        name: reg.state_name(s).to_string(),
        props,
    }
}

/// The queries, one bot, one search: the closures of `rules(job, bot)` and the Mover's.
pub struct CrewRules<'a, W: World, P: Rules> {
    pub job: &'a JobFacts,
    pub bot: BotFacts<'a>,
    pub mover: &'a MoverFacts,
    pub reg: &'a Registry,
    pub world: W,
    /// the planner's own kinds (goal, digTicks, lavaRegion)
    pub planner: P,
    /// `view.digC`: canDig per cell for the life of the view
    dig: HashMap<Cell, bool>,
}

impl<'a, W: World, P: Rules> CrewRules<'a, W, P> {
    pub fn new(
        job: &'a JobFacts,
        bot: BotFacts<'a>,
        mover: &'a MoverFacts,
        reg: &'a Registry,
        world: W,
        planner: P,
    ) -> Self {
        CrewRules {
            job,
            bot,
            mover,
            reg,
            world,
            planner,
            dig: HashMap::new(),
        }
    }
    /// The rule kinds that exist (`mask` of planRust for the drive's rules plus the Mover's), with the planner's.
    pub fn mask(planner_kinds: u32) -> u32 {
        let mut m = planner_kinds | (1 << rule::CAN_DIG);
        for k in [
            rule::OWN_TEMP,
            rule::OCCUPIED,
            rule::OTHERS_MOVE,
            rule::BUILD_BLOCK,
            rule::NO_PILLAR,
            rule::NO_TEMP,
            rule::DOOMED,
            rule::OTHERS_TEMP,
            rule::COLUMN_BUSY,
            rule::TEMP_COST,
        ] {
            m |= 1 << k;
        }
        for i in 0..4 {
            m |= 1 << (rule::NO_BRIDGE + i);
        }
        m
    }

    fn name_at(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        let s = self.world.state(x, y, z)?;
        Some(self.reg.state_name(s).to_string())
    }
    fn fluid_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        let Some(s) = self.world.state(x, y, z) else {
            return false;
        };
        let n = self.reg.state_name(s);
        n == "water"
            || n == "lava"
            || matches!(
                self.reg.state_property(s, "waterlogged"),
                Some(PropValue::Bool(true))
            )
    }

    /// `underCrew(job, bot, x, y, z)`: another crew member stands on the block or on one of the two above it.
    pub fn under_crew(&self, x: i32, y: i32, z: i32) -> bool {
        self.bot.crew.iter().any(|q| {
            (q[0] - (x as f64 + 0.5)).abs() < 0.8
                && (q[2] - (z as f64 + 0.5)).abs() < 0.8
                && q[1] >= y as f64 + 0.5
                && q[1] <= y as f64 + 3.2
        })
    }
    /// `onRouteOfOther(job, me, x, y, z)`.
    pub fn on_route_of_other(&self, c: Cell) -> bool {
        self.job.routes.iter().any(|(n, (floors, until))| {
            n != self.bot.name && *until > self.bot.now && floors.contains(&c)
        })
    }
    /// `canDig(x, y, z, b, view)` with the view's cache (an unloaded cell is never dug).
    pub fn can_dig(&mut self, x: i32, y: i32, z: i32) -> bool {
        let c = (x, y, z);
        if let Some(&v) = self.dig.get(&c) {
            return v;
        }
        let v = self.can_dig_now(x, y, z);
        self.dig.insert(c, v);
        v
    }
    fn can_dig_now(&mut self, x: i32, y: i32, z: i32) -> bool {
        // (TASK-090) never a cell of the target's scaffolding column: a bot dug its way out of the column at 40,22,6 and the 237 cells
        // over it popped (c11)
        if self
            .job
            .scaffold_cols
            .iter()
            .any(|c| c.x == x && c.z == z && (c.y0..=c.y1).contains(&y))
        {
            return false;
        }
        let Some(s) = self.world.state(x, y, z) else {
            return false;
        };
        let n = self.reg.state_name(s);
        if unbreakable(n) || container(n) {
            return false;
        }
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            if self.fluid_at(x + dx, y + dy, z + dz) {
                return false;
            }
        }
        let t = &self.job.t;
        if t.inside(x, y, z) {
            if let Some(want) = t.at(x, y, z) {
                let h = seen_of(self.reg, s);
                if S::matches(want, &h) {
                    return false;
                }
            }
        }
        !(self.under_crew(x, y, z) || self.on_route_of_other((x, y, z)))
    }
    /// `isTemp`: any temporary block of the ledger.
    pub fn is_temp(&self, c: Cell) -> bool {
        self.job.ledger.has(c)
    }
    /// `othersTemp`.
    pub fn others_temp(&self, c: Cell) -> bool {
        self.job
            .ledger
            .get(c)
            .is_some_and(|m| &*m.by != self.bot.name)
    }
    /// `othersMove`: another bot's pillar, bridge or scaffold block in use.
    pub fn others_move(&self, c: Cell) -> bool {
        self.job.ledger.get(c).is_some_and(|m| {
            &*m.by != self.bot.name
                && m.orphan.is_none()
                && (&*m.how == "pillar" || &*m.how == "bridge" || &*m.how == "scaffold")
        })
    }
    /// `ownTemp`.
    pub fn own_temp(&self, c: Cell) -> bool {
        self.job
            .ledger
            .get(c)
            .is_some_and(|m| &*m.by == self.bot.name)
    }
    /// `ownPillar`.
    pub fn own_pillar(&self, c: Cell) -> bool {
        self.job
            .ledger
            .get(c)
            .is_some_and(|m| &*m.by == self.bot.name && &*m.how == "pillar" && m.released.is_none())
    }
    /// `mayDig`.
    pub fn may_dig(&self, c: Cell) -> bool {
        !self.under_crew(c.0, c.1, c.2) && !self.on_route_of_other(c)
    }
    /// `buildBlock`: the blueprint's plain block in the cell when the bot carries it.
    pub fn build_block(&self, x: i32, y: i32, z: i32) -> Option<String> {
        let it = own_block_item(&self.job.t, x, y, z)?;
        self.bot.items.iter().any(|(n, _)| *n == it).then_some(it)
    }
    /// `doomed`: a block another bot is about to dig (near its stance), or a temporary block due to go that is not this bot's.
    pub fn doomed(&self, c: Cell) -> bool {
        let t0 = self.job.tasks.get(&c);
        if t0.is_some_and(|k| k == "untemp")
            && !self.bot.mine.contains(&c)
            && self.job.ledger.get(c).map(|e| &*e.by) != Some(self.bot.name)
        {
            return true;
        }
        let Some(by) = self.job.claims.get(&c) else {
            return false;
        };
        if by == self.bot.name {
            return false;
        }
        let Some(t) = t0 else { return false };
        if !(t == "clear" || t == "untemp") {
            return false;
        }
        let st = self.job.bots.get(by).and_then(|s| s.first());
        st.is_some_and(|st| {
            (st.0 - c.0).abs() <= 5 && (st.2 - c.2).abs() <= 5 && (st.1 - c.1).abs() <= 6
        })
    }
    /// `occupied`: a crew member's feet in the cell, looked at only within four cells of this bot.
    pub fn occupied(&self, x: i32, y: i32, z: i32) -> bool {
        let p = self.bot.pos;
        if (x as f64 + 0.5 - p[0]).abs() > 4.0
            || (z as f64 + 0.5 - p[2]).abs() > 4.0
            || (y as f64 - p[1]).abs() > 4.0
        {
            return false;
        }
        self.bot.crew.iter().any(|q| {
            q[0].floor() as i32 == x
                && q[2].floor() as i32 == z
                && (q[1] + 0.16).floor() as i32 == y
        })
    }
    /// `noTemp`: a depot box's lid cell, a cell over a materials chest (or beside it), the cell over the respawn anchor; (TASK-090) a cell of
    /// a scaffolding column of the target (a pumpkin pillar on a half-raised column stops it rising for good).
    pub fn no_temp(&self, x: i32, y: i32, z: i32) -> bool {
        self.job
            .depot
            .iter()
            .any(|d| d.x + d.fx == x && d.y + d.fy == y && d.z + d.fz == z)
            || self
                .job
                .sites
                .iter()
                .any(|c| (c.0 - x).abs() <= 1 && (c.2 - z).abs() <= 1 && y == c.1 + 1)
            || self
                .job
                .anchor_at
                .is_some_and(|a| a.0 == x && a.2 == z && a.1 + 1 == y)
            || self
                .job
                .scaffold_cols
                .iter()
                .any(|c| c.x == x && c.z == z && (c.y0..=c.y1).contains(&y))
            // (TASK-090) beside a cactus of the target: CactusBlock.canSurvive fails with any solid block beside it (the CI sample's
            // cactus broke and dropped)
            || [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
                self.job
                    .t
                    .at(x + dx, y, z + dz)
                    .is_some_and(|w| S::bare(&w.name) == "cactus")
            })
    }
    /// `columnBusy(x, z)`.
    pub fn column_busy(&self, x: i32, z: i32) -> bool {
        self.job
            .columns
            .get(&(x, z))
            .is_some_and(|(by, until)| by != self.bot.name && *until > self.bot.now)
    }
    /// `tempCost(x, y, z, view)`: never beside a pane or a wire that stands; the shape cost beside one the blueprint still wants.
    pub fn temp_cost(&mut self, x: i32, y: i32, z: i32) -> f64 {
        if touches_shape(&mut |a, b, c| self.name_at(a, b, c), x, y, z).is_some() {
            return f64::INFINITY;
        }
        let t = self.job.t.clone();
        let mut planned = |a: i32, b: i32, c: i32| {
            if t.inside(a, b, c) {
                Some(S::bare(&t.state_of(t.idx(a, b, c)).name).to_string())
            } else {
                None
            }
        };
        if touches_shape(&mut planned, x, y, z).is_some() {
            SHAPE_COST
        } else {
            0.0
        }
    }
    /// `noPillar`.
    pub fn no_pillar(&self, c: Cell) -> bool {
        self.mover.bad_pillar.get(&c).copied().unwrap_or(0.0) > self.bot.now
    }
    /// `noBridge(x, y, z, tx, tz)`.
    pub fn no_bridge(&self, c: Cell, tx: i32, tz: i32) -> bool {
        self.mover
            .bad_bridge
            .get(&(c, tx, tz))
            .copied()
            .unwrap_or(0.0)
            > self.bot.now
    }
}

fn b(v: bool) -> f64 {
    if v {
        1.0
    } else {
        0.0
    }
}

impl<W: World, P: Rules> Rules for CrewRules<'_, W, P> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        let c = (x, y, z);
        match k {
            rule::CAN_DIG => b(self.can_dig(x, y, z)),
            rule::OWN_TEMP => b(self.own_temp(c)),
            rule::OCCUPIED => b(self.occupied(x, y, z)),
            rule::OTHERS_MOVE => b(self.others_move(c)),
            rule::COLUMN_BUSY => b(self.column_busy(x, z)),
            rule::BUILD_BLOCK => b(self.build_block(x, y, z).is_some()),
            rule::TEMP_COST => self.temp_cost(x, y, z),
            rule::NO_PILLAR => b(self.no_pillar(c)),
            rule::NO_TEMP => b(self.no_temp(x, y, z)),
            rule::DOOMED => b(self.doomed(c)),
            rule::OTHERS_TEMP => b(self.others_temp(c)),
            k if (rule::NO_BRIDGE..rule::NO_BRIDGE + 4).contains(&k) => {
                let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][(k - rule::NO_BRIDGE) as usize];
                b(self.no_bridge(c, x + dx, z + dz))
            }
            _ => self.planner.rule(k, x, y, z),
        }
    }
}

/// world.js `eyeOf(p, sneak)`: the eye of a standing body with its feet at `p` (the body's centre).
pub fn eye_of(p: [f64; 3], sneak: bool) -> [f64; 3] {
    [p[0], p[1] + if sneak { 1.27 } else { 1.62 }, p[2]]
}

/// world.js `boxDist(eye, c)`: the distance from an eye to the nearest point of cell c's box (`Math.hypot` of the three gaps).
pub fn box_dist(eye: [f64; 3], c: Cell) -> f64 {
    let gap = |e: f64, v: i32| (v as f64 - e).max(0.0).max(e - (v as f64 + 1.0));
    crate::work::js::hypot3(gap(eye[0], c.0), gap(eye[1], c.1), gap(eye[2], c.2))
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use crate::build::ledger::TempLedger;
    use crate::work::jobs::blueprint::{Blueprint, BpBlock, PState};
    use std::time::Instant;

    fn target() -> Target {
        let bp = Blueprint {
            size: [1, 1, 1],
            palette: vec![PState {
                name: "minecraft:stone".into(),
                props: Vec::new(),
            }],
            blocks: vec![BpBlock {
                x: 0,
                y: 0,
                z: 0,
                s: 0,
                nbt: None,
            }],
            entities: Vec::new(),
            data_version: 0,
            offset: None,
        };
        Target::new(&bp, [0, 0, 0]).expect("target")
    }

    /// The copy a search reads keeps what the rules ask (alive temporaries, claims, the "untemp" / "clear" tasks) and leaves the 300k other
    /// tasks; the copy of a 300k-task job takes milliseconds under the job's lock, where every A* slice (up to 25 ms) held it before.
    #[test]
    fn search_copy_keeps_what_the_rules_read() {
        let mut l = TempLedger::new(Arc::new(|| 1000.0));
        for i in 0..3000 {
            l.intend((i, 70, 0), "packed_mud", "pillar", "Bd9d");
        }
        let mut f = JobFacts::new(Arc::new(target()), l);
        for i in 0..300_000i32 {
            let k = match i % 1000 {
                0 => "untemp",
                1 => "clear",
                _ => "place",
            };
            f.tasks.insert((i, -30, 5), k.to_string());
        }
        f.claims.insert((1, -30, 5), "Bd9d".into());
        f.depot.push(Depot {
            x: 1,
            y: 2,
            z: 3,
            fx: 0,
            fy: 1,
            fz: 0,
        });
        let t0 = Instant::now();
        let s = f.for_search();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "search copy: {} tasks -> {} kept, {} alive temporaries, {ms:.1} ms",
            f.tasks.len(),
            s.tasks.len(),
            s.ledger.size()
        );
        assert_eq!(s.tasks.len(), 600);
        assert_eq!(
            s.tasks.get(&(0, -30, 5)).map(String::as_str),
            Some("untemp")
        );
        assert_eq!(s.tasks.get(&(1, -30, 5)).map(String::as_str), Some("clear"));
        assert_eq!(s.tasks.get(&(2, -30, 5)), None);
        assert_eq!(s.ledger.size(), 3000);
        assert_eq!(s.ledger.get((5, 70, 0)), f.ledger.get((5, 70, 0)));
        assert_eq!(s.claims, f.claims);
        assert_eq!(s.depot, f.depot);
        assert!(s.ledger.get((5, 70, 1)).is_none());
    }
}
