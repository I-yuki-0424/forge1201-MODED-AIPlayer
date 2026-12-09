//! World rules over time for `serve` (SIM-SERVER-v1): fluids (vanilla 1.21.1 FlowingFluid / WaterFluid / LavaFluid / LiquidBlock), buckets
//! (BucketItem.use) and item entities (ItemEntity). Plain data and rules, no packets: the server reads `Sim::fl.items` / `fl.ev` and calls
//! `use_bucket`, `toss`, `pop_resource`, `drop_pack`, `pickups`.
//!
//! On only when `Sim::fluids` (the RL `run` keeps the instant flood of sim.rs) and with the per-state tables (data-1.21.1.json: fluid `level`,
//! `waterlogged`, collision shapes; blocksMotion and canBeReplaced from the game's facts table). The fluid ticks are a LevelTicks of their own
//! (`Fluids::ticks`, ServerLevel.fluidTicks), fed as vanilla feeds it: from inside the level's neighbour updater (redstone.rs calls
//! LiquidBlock.onPlace / neighborChanged / updateShape and the waterlogged blocks' updateShape here), at the level's game time, with the
//! subTickOrder shared with the block ticks; level.rs runs them right after the block ticks and ticks the item entities in its entity phase.
//! Every write goes through Level.setBlock with vanilla's flags (`redstone::level_set`). Nothing scans the world.
//!
//! Item entities tick as ItemEntity.tick (Entity.baseTick, Entity.move): water and lava push them (FlowingFluid.getFlow,
//! Entity.updateFluidHeightAndDoFluidPushing, twice a tick), the vanilla float constants, moveTowardsClosestSpace out of a block, fire and
//! lava damage from the second tick, the void; merging by item and components (`key`); one item at a time in the level's entity phase, so a
//! move that ends in a hopper hands over to the server (HopperBlock.entityInside) before the item's tick goes on. Containers.dropItemStack
//! for spilled containers. Not modelled for items: the supporting block's x / z for the friction cell, block speed factors (soul sand,
//! honey), stuck multipliers (cobweb, berries, powder snow), slime / bed bounces, cactus and fire blocks, bubble columns, pistons moving them.
//!
//! Simplified (documented, not fitted): fire, basalt from blue ice is kept (lava's random fire spread is fire.rs's, rising lava's 1/4 wait draws
//! Level.random); drops
//! broken by water go through the server (its loot table, unit DT9); a bucket ray hits a fluid source as a box of the fluid's height;
//! kelp / seagrass do not take the bucket's target as a container; every waterlogged state, kelp, seagrass and bubble column schedules its
//! water on any shape update (vanilla: each block's updateShape, a few only when they survive).
use crate::data::{Data, Kind, NO_SHAPE};
use crate::level::LevelTicks;
use crate::sim::{Sim, FACES};
use std::rc::Rc;
use crate::serve::ctx::Ctx;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fl { Water, Lava }
/// A FluidState: type, amount 1..8 (a source is 8), source, falling (FlowingFluid.FALLING).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FS { pub f: Fl, pub amount: u8, pub source: bool, pub falling: bool }
impl FS {
    fn source(f: Fl) -> FS { FS { f, amount: 8, source: true, falling: false } }
    fn flowing(f: Fl, amount: u8, falling: bool) -> FS { FS { f, amount, source: false, falling } }
    /// The scheduled-tick type: WATER, FLOWING_WATER, LAVA and FLOWING_LAVA are four Fluid objects in vanilla.
    fn ty(self) -> u8 { (self.f == Fl::Lava) as u8 * 2 + !self.source as u8 }
}
/// What FlowingFluid.canHoldFluid says of a block: `Free` = no motion-blocking shape (replaced, its drops popped), `Wall` = never (solid, door,
/// sign, ladder, sugar cane, bubble column, portals, kelp, seagrass), `Logger(waterlogged)` = SimpleWaterloggedBlock (takes a water source only).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold { Free, Wall, Logger(bool) }
/// Per block state: its fluid, BlockBehaviour.isSolid (legacy solid), blocksMotion, canHoldFluid, whether it is a LiquidBlock.
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct St { fs: Option<FS>, solid: bool, motion: bool, hold: Hold, liquid: bool }
const WALL: St = St { fs: None, solid: true, motion: true, hold: Hold::Wall, liquid: false };

/// An item entity (ItemEntity): `pos` is the bottom centre of its 0.25 box; `delay` the pickup delay; `age` counts to the 6000-tick despawn;
/// `key` stands for its stack's components (0: none; the server sets it, items merge only with equal keys); `fire` remainingFireTicks,
/// `first` firstTick, `water` wasTouchingWater, `fh` the fluid heights of the last push (water, lava).
#[derive(Clone, Debug)]
pub struct ItemEnt { pub id: u32, pub item: String, pub n: u32, pub pos: [f64; 3], pub vel: [f64; 3], pub ground: bool, pub delay: i32, pub age: i32, pub ticks: i64, pub hp: f64,
    pub key: u64, pub fire: i32, first: bool, water: bool, fh: [f64; 2],
    /// Entity.random (Rt::item_rng) and the yRot the constructor drew from it (saved as Rotation).
    pub rng: crate::jrand::JRandom, pub yrot: f32,
    /// Entity.fallDistance (checkFallDamage: grows by each downward move, reset on landing and in water, halved in lava).
    pub fall: f32 }
/// What the server must tell the clients: an item entity appeared, went (picked up whole, merged away, burnt, despawned), or its count changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ItemEv { Spawn(u32), Gone(u32), Count(u32, u32) }
/// A pickup (ItemEntity.playerTouch): entity, player, item, count taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Pickup { pub entity: u32, pub player: u32, pub item: String, pub n: u32 }
/// The result of a bucket use the server applies to the hand: the item now in it, the cells that changed.
#[derive(Clone, Debug, PartialEq)]
pub struct BucketUse { pub item: &'static str, pub cells: Vec<[i32; 3]> }

/// The world-rules state a Sim carries. `nether`: the dimension is ultraWarm (lava ticks 10 and flows 7, water evaporates).
#[derive(Default)]
pub struct Fluids {
    pub nether: bool,
    /// The fluid ticks (ServerLevel.fluidTicks; their subTickOrder comes from the block ticks' counter, Rs::next_sub).
    pub ticks: LevelTicks<u8>,
    pub items: Vec<ItemEnt>, pub ev: Vec<ItemEv>,
    /// The entity phase in progress (level.rs): the next item, the end of the list when the phase began (EntityTickList: entities added
    /// while it ticks wait a tick), an item between its move and the rest of its tick, the hopper cells its move ended inside (in
    /// Entity.checkInsideBlocks order) for the server's HopperBlock.entityInside.
    cursor: usize, end: usize, mid: Option<([f64; 3], bool)>, pub inside: Vec<[i32; 3]>,
    tab: Option<Rc<Vec<St>>>,
}
impl Fluids {
    /// getTickDelay: water 5, lava 30 (10 ultraWarm).
    pub fn delay(&self, f: Fl) -> i64 { match f { Fl::Water => 5, Fl::Lava if self.nether => 10, Fl::Lava => 30 } }
    /// getDropOff: water 1, lava 2 (1 ultraWarm).
    fn drop_off(&self, f: Fl) -> u8 { if f == Fl::Lava && !self.nether { 2 } else { 1 } }
    /// getSlopeFindDistance: water 4, lava 2 (4 ultraWarm).
    fn slope(&self, f: Fl) -> i32 { if f == Fl::Lava && !self.nether { 2 } else { 4 } }
    /// Ticks scheduled and not yet run (tests, diagnostics).
    #[allow(dead_code)]
    pub fn scheduled(&self) -> usize { self.ticks.count() }
}
/// Level.scheduleTick(pos, fluid, getTickDelay): the fluid type's own delay.
fn schedule(s: &mut Sim, p: [i32; 3], fs: FS) { let d = s.fl.delay(fs.f); crate::redstone::schedule_fluid(s, p, fs.ty(), d); }
/// Level.setBlock from a fluid rule (Level's updates included, redstone.rs).
fn set(s: &mut Sim, p: [i32; 3], st: u16, flags: u32) -> bool { crate::redstone::level_set(s, p, st, flags) }

fn add(p: [i32; 3], f: usize) -> [i32; 3] { [p[0] + FACES[f][0], p[1] + FACES[f][1], p[2] + FACES[f][2]] }
const DOWN: usize = 0; const UP: usize = 1;
/// Collision boxes of a state in cell coordinates (a full cube for a solid block of tables without shapes).
pub(crate) fn coll(d: &Data, id: u16) -> &[[f64; 6]] {
    const FULL: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    let b = d.block(id);
    if b.coll != NO_SHAPE { d.shapes.get(b.coll as usize).map_or(&[], |v| v.as_slice()) } else if b.kind == Kind::Solid { &FULL } else { &[] }
}
fn build(d: &Data) -> Vec<St> {
    (0..d.blocks.len()).map(|i| {
        let id = i as u16;
        let b = d.block(id);
        let n = b.name.as_str();
        if n == "unknown" || n.starts_with('?') { return WALL; }
        let props = d.props_of_state(id);
        let prop = |k: &str| props.iter().find(|p| p.0 == k).map(|p| p.1.as_str());
        let lvl = |l: u8| if l == 0 { None } else if l >= 8 { Some((8, true)) } else { Some((8 - l, false)) };
        // LiquidBlock: level 0 source, 1..7 flowing 8 - level, 8.. falling; waterlogged blocks and underwater plants hold a water source
        let fs = match n {
            "water" | "lava" => { let f = if n == "water" { Fl::Water } else { Fl::Lava };
                Some(match lvl(prop("level").and_then(|v| v.parse().ok()).unwrap_or(0)) { None => FS::source(f), Some((a, fall)) => FS::flowing(f, a, fall) }) }
            "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column" => Some(FS::source(Fl::Water)),
            _ if prop("waterlogged") == Some("true") => Some(FS::source(Fl::Water)),
            _ => None,
        };
        // BlockBehaviour.calculateSolid: forceSolidOn, else the collision shape's bounds average >= 0.7291666 or a full height
        let bx = coll(d, id);
        let solid = n.ends_with("_sign") || n.ends_with("_banner") || n.ends_with("_pressure_plate") || (!bx.is_empty() && {
            let mut bb = [1.0f64, 1.0, 1.0, 0.0, 0.0, 0.0];
            for x in bx { for k in 0..3 { bb[k] = bb[k].min(x[k]); bb[k + 3] = bb[k + 3].max(x[k + 3]); } }
            let s = [bb[3] - bb[0], bb[4] - bb[1], bb[5] - bb[2]];
            (s[0] + s[1] + s[2]) / 3.0 >= 0.7291666666666666 || s[1] >= 1.0
        });
        let motion = if d.facts.is_empty() { solid && n != "cobweb" && n != "bamboo_sapling" } else { d.fact(id).motion };   // BlockStateBase.blocksMotion (the game's table)
        let never = n.ends_with("_door") || n.ends_with("_sign") || matches!(n, "ladder" | "sugar_cane" | "bubble_column" | "nether_portal" | "end_portal"
            | "end_gateway" | "structure_void" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass");
        let hold = match prop("waterlogged") { Some(v) => Hold::Logger(v == "true"), None if never || motion => Hold::Wall, None => Hold::Free };
        St { fs, solid, motion, hold, liquid: n == "water" || n == "lava" }
    }).collect()
}
/// The rules' view of the world: the per-state table and the tables.
struct R { t: Rc<Vec<St>>, d: Rc<Data> }
impl R {
    fn of(s: &mut Sim) -> R {
        if s.fl.tab.is_none() { s.fl.tab = Some(Rc::new(build(&s.d))); }
        R { t: s.fl.tab.clone().unwrap_or_default(), d: s.d.clone() }
    }
    fn id(&self, s: &Sim, p: [i32; 3]) -> u16 { s.blk(p[0], p[1], p[2]).unwrap_or(self.d.unknown) }
    fn st(&self, s: &Sim, p: [i32; 3]) -> St { s.blk(p[0], p[1], p[2]).and_then(|i| self.t.get(i as usize).copied()).unwrap_or(WALL) }
    fn fs(&self, s: &Sim, p: [i32; 3]) -> Option<FS> { self.st(s, p).fs }
    /// The block state of a fluid state (FlowingFluid.createLegacyBlock: level 0 source, 8 - amount flowing, + 8 falling).
    fn legacy(&self, fs: FS) -> u16 {
        let l = if fs.source { 0 } else { 8 - fs.amount.min(8) + if fs.falling { 8 } else { 0 } };
        self.d.state_of(if fs.f == Fl::Water { "water" } else { "lava" }, &[("level".into(), l.to_string())]).unwrap_or(self.d.air)
    }
    fn with_prop(&self, id: u16, k: &str, v: &str) -> Option<u16> {
        let mut kv = self.d.props_of_state(id);
        kv.iter_mut().find(|e| e.0 == k)?.1 = v.to_string();
        self.d.state_of(&self.d.block(id).name, &kv)
    }
    /// FluidState.getHeight: a full block under the same fluid, else amount / 9.
    fn height(&self, s: &Sim, p: [i32; 3], fs: FS) -> f64 {
        if self.fs(s, add(p, UP)).map_or(false, |a| a.f == fs.f) { 1.0 } else { fs.amount as f64 / 9.0 }
    }
    /// FlowingFluid.canPassThroughWall: false when the two collision shapes' faces toward each other together cover the whole face
    /// (Shapes.mergedFaceOccludes), sampled on an 8 x 8 grid (shapes in 1/16 steps on half and quarter lines are exact).
    fn wall(&self, s: &Sim, a: [i32; 3], b: [i32; 3], f: usize) -> bool {
        let (sa, sb) = (coll(&self.d, self.id(s, a)), coll(&self.d, self.id(s, b)));
        let ax = if FACES[f][0] != 0 { 0 } else if FACES[f][1] != 0 { 1 } else { 2 };
        let pos = FACES[f][ax] > 0;
        let (u, v) = ((ax + 1) % 3, (ax + 2) % 3);
        let touches = |x: &[f64; 6], out: bool| if out { x[ax + 3] >= 1.0 - 1e-7 } else { x[ax] <= 1e-7 };
        let faces: Vec<&[f64; 6]> = sa.iter().filter(|x| touches(x, pos)).chain(sb.iter().filter(|x| touches(x, !pos))).collect();
        if faces.is_empty() { return false; }
        (0..64).all(|k| { let (pu, pv) = ((k % 8) as f64 / 8.0 + 1.0 / 16.0, (k / 8) as f64 / 8.0 + 1.0 / 16.0);
            faces.iter().any(|x| x[u] <= pu && pu <= x[u + 3] && x[v] <= pv && pv <= x[v + 3]) })
    }
    /// FlowingFluid.canHoldFluid for a fluid state of type `nf`.
    fn holds(&self, st: St, nf: FS) -> bool { match st.hold { Hold::Free => true, Hold::Wall => false, Hold::Logger(l) => !l && nf.f == Fl::Water && nf.source } }
    /// FlowingFluid.getNewLiquid: the strongest same-fluid side neighbour minus the drop-off; two side sources over a solid block or a source
    /// make a source (water only: waterSourceConversion on, lavaSourceConversion off); the same fluid above makes a falling 8.
    fn new_liquid(&self, s: &Sim, p: [i32; 3], f: Fl) -> Option<FS> {
        let (mut max, mut src) = (0u8, 0);
        for fi in 2..6 {
            let q = add(p, fi);
            if let Some(o) = self.fs(s, q) { if o.f == f && !self.wall(s, p, q, fi) { if o.source { src += 1; } max = max.max(o.amount); } }
        }
        if f == Fl::Water && src >= 2 {
            let b = self.st(s, add(p, DOWN));
            if b.solid || b.fs.map_or(false, |x| x.f == f && x.source) { return Some(FS::source(f)); }
        }
        if self.fs(s, add(p, UP)).map_or(false, |a| a.f == f) && !self.wall(s, p, add(p, UP), UP) { return Some(FS::flowing(f, 8, true)); }
        let k = max as i32 - s.fl.drop_off(f) as i32;
        if k <= 0 { None } else { Some(FS::flowing(f, k as u8, false)) }
    }
    /// FlowingFluid.canSpreadTo: the target's fluid may be replaced (empty; water only from above by lava; lava at height >= 4/9 by water),
    /// no wall between, and the block holds the fluid.
    fn can_spread(&self, s: &Sim, from: [i32; 3], fi: usize, to: [i32; 3], nf: FS) -> bool {
        let st = self.st(s, to);
        let ok = match st.fs { None => true, Some(o) if o.f == Fl::Water => fi == DOWN && nf.f == Fl::Lava, Some(o) => self.height(s, to, o) >= 0.44444445 && nf.f == Fl::Water };
        ok && !self.wall(s, from, to, fi) && self.holds(st, nf)
    }
    /// FlowingFluid.canPassThrough: not a source of this fluid, no wall, holds flowing fluid.
    fn passes(&self, s: &Sim, from: [i32; 3], fi: usize, to: [i32; 3], f: Fl) -> bool {
        let st = self.st(s, to);
        !st.fs.map_or(false, |o| o.f == f && o.source) && !self.wall(s, from, to, fi) && self.holds(st, FS::flowing(f, 1, false))
    }
    /// FlowingFluid.isWaterHole: the fluid can go down from `p` (the same fluid below, or a block that holds it).
    fn hole(&self, s: &Sim, p: [i32; 3], f: Fl) -> bool {
        let b = add(p, DOWN);
        if self.wall(s, p, b, DOWN) { return false; }
        let st = self.st(s, b);
        st.fs.map_or(false, |o| o.f == f) || self.holds(st, FS::flowing(f, 1, false))
    }
    /// FlowingFluid.getSlopeDistance: steps to the nearest hole within getSlopeFindDistance, 1000 when none.
    fn slope(&self, s: &Sim, p: [i32; 3], depth: i32, from: usize, f: Fl) -> i32 {
        let mut best = 1000;
        for fi in (2..6).filter(|&fi| fi != from) {
            let q = add(p, fi);
            if !self.passes(s, p, fi, q, f) { continue; }
            if self.hole(s, q, f) { return depth; }
            if depth < s.fl.slope(f) { best = best.min(self.slope(s, q, depth + 1, fi ^ 1, f)); }
        }
        best
    }
    /// FlowingFluid.getSpread: the side cells nearest to a drop (all of them when none is within reach), with the fluid each would get.
    fn spread_dirs(&self, s: &Sim, p: [i32; 3], f: Fl) -> Vec<(usize, FS)> {
        let (mut best, mut out) = (1000, vec![]);
        for fi in 2..6 {
            let q = add(p, fi);
            if !self.passes(s, p, fi, q, f) { continue; }
            let j = if self.hole(s, q, f) { 0 } else { self.slope(s, q, 1, fi ^ 1, f) };
            if j < best { out.clear(); }
            if j <= best { best = j; if let Some(nf) = self.new_liquid(s, q, f) { out.push((fi, nf)); } }
        }
        out
    }
    /// FlowingFluid.spreadTo (+ LavaFluid.spreadTo: lava falling into water makes stone; WaterFluid.beforeDestroyingBlock pops the drops,
    /// lava burns them).
    fn spread_to(&self, s: &mut Sim, to: [i32; 3], fi: usize, nf: FS) {
        let st = self.st(s, to);
        if nf.f == Fl::Lava && fi == DOWN && st.fs.map_or(false, |o| o.f == Fl::Water) {
            if st.liquid { set(s, to, self.d.bid("stone"), 3); }
            return;
        }
        // SimpleWaterloggedBlock.placeLiquid: waterlogged with flags 3, then the water's tick
        if let Hold::Logger(_) = st.hold {
            if let Some(w) = self.with_prop(self.id(s, to), "waterlogged", "true") { set(s, to, w, 3); schedule(s, to, nf); }
            return;
        }
        if nf.f == Fl::Water && !st.liquid && !s.name(to[0], to[1], to[2]).ends_with("air") { drop_block(s, to); }   // WaterFluid.beforeDestroyingBlock
        set(s, to, self.legacy(nf), 3);
    }
    fn spread_sides(&self, s: &mut Sim, p: [i32; 3], fs: FS) {
        let left = if fs.falling { 7 } else { fs.amount as i32 - s.fl.drop_off(fs.f) as i32 };
        if left <= 0 { return; }
        for (fi, nf) in self.spread_dirs(s, p, fs.f) { let q = add(p, fi); if self.can_spread(s, p, fi, q, nf) { self.spread_to(s, q, fi, nf); } }
    }
    /// FlowingFluid.spread: down first (and sideways too when three side sources feed it), else sideways unless it stands over a hole.
    fn spread(&self, s: &mut Sim, p: [i32; 3], fs: FS) {
        let b = add(p, DOWN);
        match self.new_liquid(s, b, fs.f).filter(|nb| self.can_spread(s, p, DOWN, b, *nb)) {
            Some(nb) => {
                self.spread_to(s, b, DOWN, nb);
                let srcs = (2..6).filter(|&fi| self.fs(s, add(p, fi)).map_or(false, |o| o.f == fs.f && o.source)).count();
                if srcs >= 3 { self.spread_sides(s, p, fs); }
            }
            None if fs.source || !self.hole(s, p, fs.f) => self.spread_sides(s, p, fs),
            None => {}
        }
    }
    /// FlowingFluid.tick: a flowing cell takes the state its neighbours give it (air with flags 3 when it dries up; else setBlock flags 2, its
    /// tick after getSpreadDelay, updateNeighborsAt), then spreads.
    fn tick(&self, s: &mut Sim, p: [i32; 3], mut fs: FS) {
        if !fs.source {
            let nf = self.new_liquid(s, p, fs.f);
            match nf {
                None => { set(s, p, self.d.air, 3); return; }
                Some(n) if n != fs => {
                    // LavaFluid.getSpreadDelay (before the setBlock): rising lava waits 4x with 3/4 chance; setBlock's onPlace schedules first
                    // (LiquidBlock.onPlace), so this schedule only counts when that one was refused
                    let lava_wait = fs.f == Fl::Lava && !fs.falling && !n.falling && n.amount > fs.amount && s.rt.random.next_int_b(4) != 0;   // level.getRandom()
                    let st = self.legacy(n);
                    set(s, p, st, 2);
                    let delay = s.fl.delay(n.f) * if lava_wait { 4 } else { 1 };
                    crate::redstone::schedule_fluid(s, p, n.ty(), delay);
                    crate::redstone::update_neighbors(s, p);
                    fs = n;
                }
                _ => {}
            }
        }
        self.spread(s, p, fs);
    }
    /// LiquidBlock.shouldSpreadLiquid: lava touching water from above or the side (UP, N, S, W, E) turns to obsidian (source) or cobblestone,
    /// over soul soil beside blue ice to basalt (setBlockAndUpdate), and then does not spread.
    fn should_spread(&self, s: &mut Sim, p: [i32; 3], st: St) -> bool {
        let Some(fs) = st.fs else { return false };
        if fs.f == Fl::Lava && st.liquid {
            let soul = s.name(p[0], p[1] - 1, p[2]) == "soul_soil";
            for fi in [UP, 2, 3, 4, 5] {
                let q = add(p, fi);
                if self.fs(s, q).map_or(false, |o| o.f == Fl::Water) { set(s, p, self.d.bid(if fs.source { "obsidian" } else { "cobblestone" }), 3); return false; }
                if soul && s.name(q[0], q[1], q[2]) == "blue_ice" { set(s, p, self.d.bid("basalt"), 3); return false; }
            }
        }
        true
    }
}
/// LiquidBlock.neighborChanged / onPlace of the liquid block `st` at p: its fluid's tick unless lava turned to stone.
pub(crate) fn liquid_neighbor_changed(s: &mut Sim, p: [i32; 3], st: u16) {
    let r = R::of(s);
    let Some(x) = r.t.get(st as usize).copied() else { return };
    let Some(fs) = x.fs else { return };
    if r.should_spread(s, p, x) { schedule(s, p, fs); }
}
pub(crate) fn liquid_on_place(s: &mut Sim, p: [i32; 3], st: u16) { liquid_neighbor_changed(s, p, st); }
/// The fluid side of BlockBehaviour.updateShape for the state `st` at p beside `nst`: LiquidBlock schedules its fluid's tick when it or the
/// neighbour holds a source; a waterlogged block (SimpleWaterloggedBlock and the others with WATERLOGGED), kelp, seagrass and bubble columns
/// schedule water.
pub(crate) fn fluid_update_shape(s: &mut Sim, p: [i32; 3], st: u16, nst: u16) {
    let r = R::of(s);
    let (Some(x), Some(y)) = (r.t.get(st as usize).copied(), r.t.get(nst as usize).copied()) else { return };
    let Some(fs) = x.fs else { return };
    if x.liquid { if fs.source || y.fs.map_or(false, |o| o.source) { schedule(s, p, fs); } return; }
    schedule(s, p, FS::source(Fl::Water));
}
/// FluidState.createLegacyBlock of the cell's fluid (air when it holds none): what Level.removeBlock / destroyBlock leave.
pub fn legacy_block(s: &mut Sim, p: [i32; 3]) -> u16 { let r = R::of(s); r.fs(s, p).map_or(r.d.air, |fs| r.legacy(fs)) }
/// ServerLevel.tickFluid: a collected fluid tick runs only if the cell still holds that fluid type.
pub(crate) fn tick_scheduled(s: &mut Sim, p: [i32; 3], ty: u8) {
    let r = R::of(s);
    let Some(fs) = r.fs(s, p) else { return };
    if fs.ty() == ty { r.tick(s, p, fs); }
}
/// FluidState.tick of the cell's fluid, whatever its type (LevelChunk.postProcessGeneration, unit W6 serve/gen.rs).
pub(crate) fn tick_at(s: &mut Sim, p: [i32; 3]) { let r = R::of(s); if let Some(fs) = r.fs(s, p) { r.tick(s, p, fs); } }
/// The item entities' part of the level's entity phase (ItemEntity.tick of each, in the order they were added).

impl ItemEnt {
    /// ItemEntity.health as saved (a short).
    pub fn health(&self) -> i16 { self.hp as i16 }
}
/// Explosion.explode's hit on the item entity `i`: ItemEntity.hurt (`dmg`; health = (int)((float)health - dmg), gone at 0; a nether star
/// is not hurt by explosions), then the knockback added to its motion.
pub fn explosion_hit(s: &mut Sim, i: usize, dmg: Option<f32>, kb: [f64; 3]) {
    let Some(e) = s.fl.items.get_mut(i) else { return };
    if let Some(f) = dmg { if e.item != "nether_star" { e.hp = ((e.hp as f32 - f) as i32) as f64; if e.hp <= 0.0 { e.n = 0; } } }
    e.vel = [e.vel[0] + kb[0], e.vel[1] + kb[1], e.vel[2] + kb[2]];
}
/// Block.dropResources of a block a fluid washes away (WaterFluid.beforeDestroyingBlock, Level.destroyBlock): the server pops its loot
/// table (Effect::Drop, right after this fluid tick: nothing between draws from Level.random) (unit DT9).
fn drop_block(s: &mut Sim, p: [i32; 3]) {
    let Some(id) = s.blk(p[0], p[1], p[2]) else { return };
    s.rs.out.push(crate::redstone::Effect::Drop(p, id));
}
/// The fluid in a cell (None = empty), for the server and tests.
#[allow(dead_code)]
pub fn fluid_at(s: &mut Sim, p: [i32; 3]) -> Option<FS> { let r = R::of(s); r.fs(s, p) }

// ---- buckets (BucketItem.use, SolidBucketItem) ----

/// The look vector of a yaw / pitch in degrees, Minecraft's convention (Entity.calculateViewVector: yaw 0 = +z, pitch 90 = down).
pub fn look(yaw: f64, pitch: f64) -> [f64; 3] {
    crate::deg::view_vector(pitch as f32, yaw as f32)
}
/// Entry distance and face of a ray into a box (the face is the protocol face index of the side entered).
fn ray_face(o: [f64; 3], d: [f64; 3], b: &[f64; 6]) -> Option<(f64, usize)> {
    let (mut tmin, mut tmax, mut face) = (f64::NEG_INFINITY, f64::INFINITY, 0);
    for i in 0..3 {
        if d[i].abs() < 1e-12 { if o[i] < b[i] || o[i] > b[i + 3] { return None; } continue; }
        let (mut t1, mut t2) = ((b[i] - o[i]) / d[i], (b[i + 3] - o[i]) / d[i]);
        if t1 > t2 { std::mem::swap(&mut t1, &mut t2); }
        if t1 > tmin { tmin = t1; face = [[5, 4], [1, 0], [3, 2]][i][(d[i] > 0.0) as usize]; }
        tmax = tmax.min(t2);
        if tmin > tmax { return None; }
    }
    if tmin < 0.0 { None } else { Some((tmin, face)) }
}
/// Level.clip from the eye: the first cell whose outline boxes (or, with `sources`, a fluid source's box: ClipContext.Fluid.SOURCE_ONLY)
/// the ray enters within `reach`, and the face it enters. An unloaded cell stops the ray.
pub fn clip(s: &mut Sim, eye: [f64; 3], dir: [f64; 3], reach: f64, sources: bool) -> Option<([i32; 3], usize)> {
    let r = R::of(s);
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len < 1e-9 { return None; }
    let dv = [dir[0] / len, dir[1] / len, dir[2] / len];
    let mut c = [eye[0].floor() as i32, eye[1].floor() as i32, eye[2].floor() as i32];
    let (mut step, mut tmax, mut tdel) = ([0i32; 3], [f64::MAX; 3], [f64::MAX; 3]);
    for i in 0..3 {
        if dv[i] > 0.0 { step[i] = 1; tdel[i] = 1.0 / dv[i]; tmax[i] = (c[i] as f64 + 1.0 - eye[i]) / dv[i]; }
        else if dv[i] < 0.0 { step[i] = -1; tdel[i] = -1.0 / dv[i]; tmax[i] = (eye[i] - c[i] as f64) / -dv[i]; }
    }
    for _ in 0..64 {
        let id = s.blk(c[0], c[1], c[2])?;
        let off = |b: &[f64; 6]| [c[0] as f64 + b[0], c[1] as f64 + b[1], c[2] as f64 + b[2], c[0] as f64 + b[3], c[1] as f64 + b[4], c[2] as f64 + b[5]];
        let mut best: Option<(f64, usize)> = None;
        let mut take = |h: Option<(f64, usize)>| if let Some(h) = h { if best.map_or(true, |b| h.0 < b.0) { best = Some(h); } };
        for b in r.d.aim_boxes(id) { take(ray_face(eye, dv, &off(b))); }
        if let Some(fs) = r.t.get(id as usize).and_then(|x| x.fs).filter(|f| sources && f.source) {
            take(ray_face(eye, dv, &off(&[0.0, 0.0, 0.0, 1.0, r.height(s, c, fs), 1.0])));
        }
        if let Some((h, f)) = best { if h <= reach { return Some((c, f)); } }
        let i = if tmax[0] < tmax[1] { if tmax[0] < tmax[2] { 0 } else { 2 } } else if tmax[1] < tmax[2] { 1 } else { 2 };
        if tmax[i] > reach { return None; }
        c[i] += step[i]; tmax[i] += tdel[i];
    }
    None
}
/// BucketItem.use / SolidBucketItem: `item` in the hand, the eye and look (degrees) of the player, interaction range 4.5. `bucket` picks up a
/// fluid source (LiquidBlock level 0), a waterlogged block's water or powder snow; `water_bucket` / `lava_bucket` empty into the clicked
/// waterloggable block (water) or the cell in front of the clicked face (BucketItem.emptyContents, once more in front of the face when the
/// first target cannot take it); water evaporates in the nether. None = refused (the hand keeps its item).
pub fn use_bucket(s: &mut Sim, eye: [f64; 3], yaw: f64, pitch: f64, item: &str) -> Option<BucketUse> {
    let r = R::of(s);
    let dir = look(yaw, pitch);
    let f = match item { "water_bucket" => Some(Fl::Water), "lava_bucket" => Some(Fl::Lava), "bucket" | "powder_snow_bucket" => None, _ => return None };
    let (p, face) = clip(s, eye, dir, 4.5, item == "bucket")?;
    let rel = add(p, face);
    let st = r.st(s, p);
    let done = |item: &'static str, c: [i32; 3]| Some(BucketUse { item, cells: vec![c] });
    match (item, f) {
        ("bucket", _) => {                                               // BucketPickup.pickupBlock
            let id = r.id(s, p);
            // LiquidBlock / PowderSnowBlock.pickupBlock: air with flags 11; SimpleWaterloggedBlock.pickupBlock: waterlogged off with flags 3
            if st.liquid && st.fs.map_or(false, |x| x.source) {
                set(s, p, r.d.air, 11);
                return done(if st.fs.map_or(false, |x| x.f == Fl::Lava) { "lava_bucket" } else { "water_bucket" }, p);
            }
            if st.hold == Hold::Logger(true) { let w = r.with_prop(id, "waterlogged", "false")?; set(s, p, w, 3); return done("water_bucket", p); }
            if s.name(p[0], p[1], p[2]) == "powder_snow" { set(s, p, r.d.air, 11); return done("powder_snow_bucket", p); }
            None
        }
        (_, None) => {                                                   // powder snow: a block placed like any other (BlockItem.place)
            let repl = |s: &Sim, c: [i32; 3]| s.blk(c[0], c[1], c[2]).map_or(false, |b| r.d.fact(b).replaceable);   // BlockBehaviour.canBeReplaced
            let t = if repl(s, p) { p } else { rel };
            if !repl(s, t) { return None; }
            s.set(t[0], t[1], t[2], r.d.bid("powder_snow"));
            done("bucket", t)
        }
        (_, Some(f)) => {
            let target = if f == Fl::Water && matches!(st.hold, Hold::Logger(_)) { p } else { rel };
            if empty_into(&r, s, f, target) { return done("bucket", target); }
            if target != rel && empty_into(&r, s, f, rel) { return done("bucket", rel); }
            None
        }
    }
}
/// BucketItem.emptyContents at one cell: air, a block replaceable by fluid (BlockBehaviour.canBeReplaced(Fluid): replaceable or not solid,
/// broken with its drops: Level.destroyBlock) or a waterloggable block for water (placeLiquid: flags 3 and the water's tick); the source
/// with flags 11.
fn empty_into(r: &R, s: &mut Sim, f: Fl, p: [i32; 3]) -> bool {
    let st = r.st(s, p);
    let can_replace = r.d.fact(r.id(s, p)).replaceable || !st.solid;
    let logs = f == Fl::Water && st.hold == Hold::Logger(false);
    if s.blk(p[0], p[1], p[2]).is_none() || !(can_replace || logs) { return false; }
    if s.fl.nether && f == Fl::Water { return true; }                   // ultraWarm: the water evaporates
    if logs { if let Some(w) = r.with_prop(r.id(s, p), "waterlogged", "true") { set(s, p, w, 3); schedule(s, p, FS::source(Fl::Water)); } return true; }
    if !st.liquid && !s.name(p[0], p[1], p[2]).ends_with("air") { drop_block(s, p); let l = legacy_block(s, p); set(s, p, l, 3); }   // Level.destroyBlock(pos, true)
    set(s, p, r.legacy(FS::source(f)), 11);
    true
}
/// A dispenser's water or lava bucket (DispenseItemBehavior -> BucketItem.emptyContents without a player): true if the fluid went in.
pub fn empty_bucket(s: &mut Sim, p: [i32; 3], item: &str) -> bool {
    let f = match item { "water_bucket" => Fl::Water, "lava_bucket" => Fl::Lava, _ => return false };
    let r = R::of(s);
    empty_into(&r, s, f, p)
}
/// A dispenser's empty bucket (DispenseItemBehavior: BucketPickup.pickupBlock at the cell in front): the filled bucket, or None.
pub fn fill_bucket(s: &mut Sim, p: [i32; 3]) -> Option<&'static str> {
    let r = R::of(s);
    let st = r.st(s, p);
    if st.liquid && st.fs.map_or(false, |x| x.source) {
        set(s, p, r.d.air, 11);
        return Some(if st.fs.map_or(false, |x| x.f == Fl::Lava) { "lava_bucket" } else { "water_bucket" });
    }
    if st.hold == Hold::Logger(true) { let w = r.with_prop(r.id(s, p), "waterlogged", "false")?; set(s, p, w, 3); return Some("water_bucket"); }
    if s.name(p[0], p[1], p[2]) == "powder_snow" { set(s, p, r.d.air, 11); return Some("powder_snow_bucket"); }
    None
}

// ---- item entities (ItemEntity) ----

const HALF: f64 = 0.125; const TALL: f64 = 0.25;                      // EntityType.ITEM sized(0.25, 0.25)
pub fn bbox(p: [f64; 3]) -> [f64; 6] { [p[0] - HALF, p[1], p[2] - HALF, p[0] + HALF, p[1] + TALL, p[2] + HALF] }
pub fn meets(a: &[f64; 6], b: &[f64; 6]) -> bool { (0..3).all(|i| a[i] < b[i + 3] && a[i + 3] > b[i]) }   // AABB.intersects
/// An item entity with the given motion and pickup delay; returns its id (from `Sim::next_id`, shared with the mobs).
pub fn spawn(s: &mut Sim, item: &str, n: u32, pos: [f64; 3], vel: [f64; 3], delay: i32) -> u32 {
    let id = s.next_id; s.next_id += 1;
    // new ItemEntity(EntityType, Level): Entity.<init> (remainingFireTicks = -getFireImmuneTicks()), bobOffs = random.nextFloat() * PI * 2,
    // yRot = random.nextFloat() * 360 from the item's own random
    let mut rng = s.rt.item_rng();
    let _bob = rng.next_float();
    let yrot = rng.next_float() * 360.0f32;
    s.fl.items.push(ItemEnt { id, item: item.to_string(), n, pos, vel, ground: false, delay, age: 0, ticks: 0, hp: 5.0, key: 0, fire: -1, first: true, water: false, fh: [0.0; 2], fall: 0.0, rng, yrot });
    s.fl.ev.push(ItemEv::Spawn(id));
    id
}
/// Block.popResource: a block's drop at a random point within 0.25 of the cell centre (lowered by half the item's height), the ItemEntity
/// constructor's motion (+-0.1, 0.2, +-0.1) and the default pickup delay 10.
pub fn pop_resource(s: &mut Sim, cell: [i32; 3], item: &str, n: u32) -> u32 {
    // Mth.nextDouble(level.random, -0.25, 0.25) per axis, then new ItemEntity(level, x, y, z, stack)'s motion from level.random
    let r = &mut s.rt.random;
    let mut o = || r.next_double() * 0.5 - 0.25;
    let pos = [cell[0] as f64 + 0.5 + o(), cell[1] as f64 + 0.5 + o() - TALL / 2.0, cell[2] as f64 + 0.5 + o()];
    let vel = item_ctor_motion(&mut s.rt.random);
    spawn(s, item, n, pos, vel, 10)
}
/// Player.drop(stack, false, true) (the Q key, `toss`): from 0.3 under the eye, 0.3 along the look plus up 0.1 with the vanilla spread,
/// pickup delay 40. `eye` = the player's eye, yaw / pitch in degrees.
pub fn toss(s: &mut Sim, eye: [f64; 3], yaw: f64, pitch: f64, item: &str, n: u32) -> u32 {
    // Mth.sin / cos of (float) angle x 0.017453292F, the look's part of the velocity in float
    let (x, y) = (pitch as f32 * 0.017453292f32, yaw as f32 * 0.017453292f32);
    let (sp, cp, sy, cy) = (crate::jrand::mth_sin(x), crate::jrand::mth_cos(x), crate::jrand::mth_sin(y), crate::jrand::mth_cos(y));
    let (a, m) = (s.rng.f() * std::f64::consts::TAU, 0.02 * s.rng.f());
    let up = (s.rng.f() - s.rng.f()) * 0.1;
    let vel = [(-sy * cp * 0.3f32) as f64 + a.cos() * m, (-sp * 0.3f32 + 0.1f32 + up as f32) as f64, (cy * cp * 0.3f32) as f64 + a.sin() * m];
    spawn(s, item, n, [eye[0], eye[1] - 0.3, eye[2]], vel, 40)
}
/// Inventory.dropAll on death: Player.drop(stack, true, false) per stack: a random direction at up to 0.5 horizontally, 0.2 up, delay 40.
pub fn drop_pack(s: &mut Sim, eye: [f64; 3], stacks: &[(String, u32)]) -> Vec<u32> {
    stacks.iter().map(|(item, n)| {
        let (m, a) = (s.rng.f() * 0.5, s.rng.f() * std::f64::consts::TAU);
        spawn(s, item, *n, [eye[0], eye[1] - 0.3, eye[2]], [-a.sin() * m, 0.2, a.cos() * m], 40)
    }).collect()
}
// ---- the fluids' push on entities (FlowingFluid.getFlow, Entity.updateFluidHeightAndDoFluidPushing) ----

fn v_len(v: [f64; 3]) -> f64 { (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() }
/// Vec3.normalize: zero under a length of 1e-4.
fn v_norm(v: [f64; 3]) -> [f64; 3] { let d = v_len(v); if d < 1.0e-4 { [0.0; 3] } else { [v[0] / d, v[1] / d, v[2] / d] } }
fn v_scale(v: [f64; 3], k: f64) -> [f64; 3] { [v[0] * k, v[1] * k, v[2] * k] }
fn v_add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
/// Direction.Plane.HORIZONTAL's order: north, east, south, west (FACES indices).
const PLANE: [usize; 4] = [2, 5, 3, 4];
impl R {
    /// FlowingFluid.getOwnHeight, a float: amount / 9 (no fluid: 0).
    fn own(fs: Option<FS>) -> f32 { fs.map_or(0.0, |x| x.amount as f32 / 9.0) }
    /// FlowingFluid.getHeight, a float: 1 under the same fluid, else getOwnHeight.
    fn height32(&self, s: &Sim, p: [i32; 3], fs: FS) -> f32 { if self.fs(s, add(p, UP)).map_or(false, |a| a.f == fs.f) { 1.0 } else { Self::own(Some(fs)) } }
    /// FlowingFluid.isSolidFace: never for the same fluid nor for ice (IceBlock: ice, frosted ice); always UP; else the neighbour's face
    /// `dir` (the one facing away from the fluid, as vanilla asks) is sturdy.
    fn solid_face(&self, s: &Sim, p: [i32; 3], dir: usize, f: Fl) -> bool {
        if self.fs(s, p).map_or(false, |x| x.f == f) { return false; }
        if dir == UP { return true; }
        let id = self.id(s, p);
        !matches!(self.d.block(id).name.as_str(), "ice" | "frosted_ice") && self.d.sturdy(id, dir)
    }
    /// FlowingFluid.getFlow: over N, E, S, W the height difference to each neighbour of the same fluid or none (an empty cell that does not
    /// block motion looks at the cell below it, against 8/9), in floats; a falling fluid beside a solid face turns down (-6); normalised.
    fn flow(&self, s: &Sim, p: [i32; 3], fs: FS) -> [f64; 3] {
        let affects = |o: Option<FS>| o.map_or(true, |x| x.f == fs.f);
        let (mut dx, mut dz) = (0.0f64, 0.0f64);
        for &dir in &PLANE {
            let q = add(p, dir);
            let nf = self.fs(s, q);
            if !affects(nf) { continue; }
            let mut f = Self::own(nf);
            let mut g = 0.0f32;
            if f == 0.0 {
                if !self.st(s, q).motion {
                    let b = self.fs(s, add(q, DOWN));
                    if affects(b) { f = Self::own(b); if f > 0.0 { g = Self::own(Some(fs)) - (f - 0.8888889); } }
                }
            } else if f > 0.0 { g = Self::own(Some(fs)) - f; }
            if g != 0.0 { dx += (FACES[dir][0] as f32 * g) as f64; dz += (FACES[dir][2] as f32 * g) as f64; }
        }
        let mut v = [dx, 0.0, dz];
        if fs.falling {
            for &dir in &PLANE {
                let q = add(p, dir);
                if self.solid_face(s, q, dir, fs.f) || self.solid_face(s, add(q, UP), dir, fs.f) { v = v_add(v_norm(v), [0.0, -6.0, 0.0]); break; }
            }
        }
        v_norm(v)
    }
}
/// Entity.updateFluidHeightAndDoFluidPushing for an item: the box deflated by 0.001; every cell of fluid `f` whose surface (y + getHeight as
/// a float sum) reaches the box's bottom touches it: the height is the largest reach, each flow is scaled by that running maximum while it
/// is under 0.4 (as vanilla) and summed; the mean, normalised (not a player), times `k`, at least 0.0045 when the item is nearly still
/// sideways, goes onto the motion. Returns whether the fluid touched the box; the height goes to `fh`.
fn push(r: &R, s: &Sim, e: &mut ItemEnt, f: Fl, k: f64) -> bool {
    let (touched, h) = push_box(r, s, bbox(e.pos), &mut e.vel, f, k, false);
    e.fh[(f == Fl::Lava) as usize] = h;
    touched
}
/// Entity.updateFluidHeightAndDoFluidPushing for any box (the mobs use it too; a player's push is not normalised): whether fluid `f`
/// touched the box and its height.
fn push_box(r: &R, s: &Sim, b: [f64; 6], vel: &mut [f64; 3], f: Fl, k: f64, player: bool) -> (bool, f64) {
    let bb = [b[0] + 0.001, b[1] + 0.001, b[2] + 0.001, b[3] - 0.001, b[4] - 0.001, b[5] - 0.001];
    let (mut h, mut touched, mut sum, mut o) = (0.0f64, false, [0.0f64; 3], 0);
    for x in bb[0].floor() as i32..bb[3].ceil() as i32 { for y in bb[1].floor() as i32..bb[4].ceil() as i32 { for z in bb[2].floor() as i32..bb[5].ceil() as i32 {
        let Some(fs) = r.fs(s, [x, y, z]).filter(|q| q.f == f) else { continue };
        let top = (y as f32 + r.height32(s, [x, y, z], fs)) as f64;
        if top < bb[1] { continue; }
        touched = true;
        h = h.max(top - bb[1]);
        let v = r.flow(s, [x, y, z], fs);
        sum = v_add(sum, if h < 0.4 { v_scale(v, h) } else { v });
        o += 1;
    } } }
    if v_len(sum) > 0.0 {
        if o > 0 { sum = v_scale(sum, 1.0 / o as f64); }
        if !player { sum = v_norm(sum); }
        sum = v_scale(sum, k);
        if vel[0].abs() < 0.003 && vel[2].abs() < 0.003 && v_len(sum) < 0.0045000000000000005 { sum = v_scale(v_norm(sum), 0.0045000000000000005); }
        *vel = v_add(*vel, sum);
    }
    (touched, h)
}
/// Entity.updateFluidHeightAndDoFluidPushing for an entity's box (`lava` picks the fluid): (touched, height).
pub(crate) fn entity_push(s: &mut Sim, b: [f64; 6], vel: &mut [f64; 3], lava: bool, k: f64) -> (bool, f64) {
    let r = R::of(s);
    push_box(&r, s, b, vel, if lava { Fl::Lava } else { Fl::Water }, k, false)
}
/// The fluid height of a cell as entities see it (FluidState.getHeight, a float): 0 without fluid of that kind.
pub(crate) fn fluid_height(s: &mut Sim, p: [i32; 3], lava: bool) -> f64 {
    let r = R::of(s);
    match r.fs(s, p) { Some(fs) if (fs.f == Fl::Lava) == lava => r.height32(s, p, fs) as f64, _ => 0.0 }
}
/// Entity.updateInWaterStateAndDoFluidPushing: water (0.014; touching it puts a fire out, clearFire), then lava (0.0023333, 0.007 ultraWarm).
fn fluids(r: &R, s: &Sim, e: &mut ItemEnt) {
    e.fh = [0.0; 2];
    let was = e.water;
    e.water = push(r, s, e, Fl::Water, 0.014);
    if e.water && !was && !e.first { splash(e); }
    if e.water { e.fire = 0; e.fall = 0.0; }                                  // updateInWaterStateAndDoFluidPushing: resetFallDistance, clearFire
    push(r, s, e, Fl::Lava, if s.fl.nether { 0.007 } else { 0.0023333333333333335 });
}

/// Entity.doWaterSplashEffect for an item (width 0.25): the sound's pitch (two nextFloat) and the particles' offsets (ServerLevel.addParticle
/// does nothing, its arguments are still drawn): 6 bubbles (three nextDouble each) and 6 splashes (two each), all from the item's random.
fn splash(e: &mut ItemEnt) {
    e.rng.next_float(); e.rng.next_float();
    for _ in 0..6 { e.rng.next_double(); e.rng.next_double(); e.rng.next_double(); }
    for _ in 0..6 { e.rng.next_double(); e.rng.next_double(); }
}

// ---- the item's tick (ItemEntity.tick, Entity.baseTick, Entity.move) ----

/// Entity.move for an item (no step-up): the box against the block collision boxes, y first, then the larger of x / z last
/// (Direction.axisStepOrder). Returns the clipped motion.
fn collide(r: &R, s: &Sim, b: &[f64; 6], v: [f64; 3], ctx: &Ctx) -> [f64; 3] {
    let lo = |i: usize| (b[i] + v[i].min(0.0)).floor() as i32 - 1; let hi = |i: usize| (b[i + 3] + v[i].max(0.0)).floor() as i32 + 1;
    let mut boxes = vec![];
    for x in lo(0)..=hi(0) { for y in lo(1)..=hi(1) { for z in lo(2)..=hi(2) {
        for c in cell_coll(r, s, [x, y, z], ctx).iter() { boxes.push([x as f64 + c[0], y as f64 + c[1], z as f64 + c[2], x as f64 + c[3], y as f64 + c[4], z as f64 + c[5]]); }
    } } }
    let mut bb = *b; let mut out = [0.0; 3];
    let order = if v[0].abs() < v[2].abs() { [1, 2, 0] } else { [1, 0, 2] };
    for ax in order {
        let mut d = v[ax];
        for c in &boxes {
            if !(0..3).filter(|&k| k != ax).all(|k| bb[k] < c[k + 3] - 1e-7 && bb[k + 3] > c[k] + 1e-7) { continue; }
            if d > 0.0 && c[ax] >= bb[ax + 3] - 1e-7 { d = d.min(c[ax] - bb[ax + 3]); }
            else if d < 0.0 && c[ax + 3] <= bb[ax] + 1e-7 { d = d.max(c[ax + 3] - bb[ax]); }
        }
        bb[ax] += d; bb[ax + 3] += d; out[ax] = d;
    }
    out
}
/// The collision boxes of state `id` at height `y` for the item's EntityCollisionContext (scaffolding and powder snow depend on it: serve/ctx.rs).
fn coll_ctx<'a>(r: &'a R, id: u16, y: i32, ctx: &Ctx) -> std::borrow::Cow<'a, [[f64; 6]]> {
    let st = std::borrow::Cow::Borrowed(coll(&r.d, id));
    if Ctx::dynamic(&r.d, id) { ctx.shapes(&r.d, id, y, st) } else { st }
}
/// The collision boxes of a cell: a moving block's (MovingPistonBlock.getCollisionShape: push.rs, unit DT9), else its state's.
fn cell_coll<'a>(r: &'a R, s: &Sim, p: [i32; 3], ctx: &Ctx) -> std::borrow::Cow<'a, [[f64; 6]]> {
    if !s.rs.movers.is_empty() && s.rs.movers.contains_key(&p) { return std::borrow::Cow::Owned(crate::push::moving_shape(s, p)); }
    coll_ctx(r, r.id(s, p), p[1], ctx)
}
/// Entity.move(MoverType.PISTON, v) of an item entity: limitPistonMovement (one axis, at most 0.51 a game tick per axis with the earlier
/// pushes), the block collisions, a blocked axis' motion zeroed, onGround from a downward vertical collision, fallDistance (unit DT9).
pub(crate) fn piston_move(s: &mut Sim, id: u32, v: [f64; 3]) {
    if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] <= 1.0E-7 { return; }
    let t = s.rs.time;
    let e = s.rs.piston_deltas.entry(id).or_insert((t, [0.0; 3]));
    if e.0 != t { *e = (t, [0.0; 3]); }
    let ax = if v[0] != 0.0 { 0 } else if v[1] != 0.0 { 1 } else { 2 };
    let c = (v[ax] + e.1[ax]).clamp(-0.51, 0.51);
    let dd = c - e.1[ax];
    e.1[ax] = c;
    if dd.abs() <= 1.0E-5f32 as f64 { return; }
    let mut v = [0.0; 3]; v[ax] = dd;
    let r = R::of(s);
    let Some(ix) = s.fl.items.iter().position(|e| e.id == id) else { return };
    let ctx = item_ctx(&s.fl.items[ix]);
    let b = bbox(s.fl.items[ix].pos);
    let m = collide(&r, s, &b, v, &ctx);
    let e = &mut s.fl.items[ix];
    for k in 0..3 { e.pos[k] += m[k]; }
    if m[0] != v[0] { e.vel[0] = 0.0; }
    if m[2] != v[2] { e.vel[2] = 0.0; }
    let vert = m[1] != v[1];
    e.ground = vert && v[1] < 0.0;
    if vert { e.vel[1] = 0.0; }
    if e.ground { e.fall = 0.0; } else if m[1] < 0.0 { e.fall -= m[1] as f32; }
}
/// new EntityCollisionContext(item): its y, never descending (an item does not sneak), its fallDistance, no powder-snow walking.
fn item_ctx(e: &ItemEnt) -> Ctx { Ctx { bottom: e.pos[1], descending: false, fall: e.fall, walks_on_powder: false } }
/// !Level.noCollision for blocks: a block collision box meets `b`.
fn blocked(r: &R, s: &Sim, b: &[f64; 6], ctx: &Ctx) -> bool {
    for x in b[0].floor() as i32 - 1..=b[3].floor() as i32 + 1 { for y in b[1].floor() as i32 - 1..=b[4].floor() as i32 + 1 { for z in b[2].floor() as i32 - 1..=b[5].floor() as i32 + 1 {
        for c in cell_coll(r, s, [x, y, z], ctx).iter() { if meets(b, &[x as f64 + c[0], y as f64 + c[1], z as f64 + c[2], x as f64 + c[3], y as f64 + c[4], z as f64 + c[5]]) { return true; } }
    } } }
    false
}
/// BlockState.isCollisionShapeFullBlock: the collision shape is the whole cube.
pub(crate) fn full_cube(d: &Data, id: u16) -> bool { coll(d, id) == [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] }
/// Entity.moveTowardsClosestSpace from the box's centre: of N, S, W, E, UP the nearest face whose neighbour is not a full cube (UP when
/// none), the motion x 0.75 and its axis set to 0.1..0.3 that way (nextFloat, floats).
fn to_space(r: &R, s: &mut Sim, e: &mut ItemEnt) {
    let b = bbox(e.pos);
    let c = [e.pos[0], (b[1] + b[4]) / 2.0, e.pos[2]];
    let bp = [c[0].floor() as i32, c[1].floor() as i32, c[2].floor() as i32];
    let axis = |d: usize| (0..3).find(|&k| FACES[d][k] != 0).unwrap_or(1);
    let (mut dir, mut g) = (UP, f64::MAX);
    for d in [2, 3, 4, 5, UP] {
        if full_cube(&r.d, r.id(s, add(bp, d))) { continue; }
        let h = c[axis(d)] - bp[axis(d)] as f64;
        let i = if FACES[d][axis(d)] > 0 { 1.0 - h } else { h };
        if i < g { g = i; dir = d; }
    }
    let j = e.rng.next_float() * 0.2 + 0.1;
    let mut v = v_scale(e.vel, 0.75);
    v[axis(dir)] = (FACES[dir][axis(dir)] as f32 * j) as f64;
    e.vel = v;
}
/// Block.getFriction (floats) of the block at ItemEntity.getBlockPosBelowThatAffectsMyMovement = getOnPos(0.999999F): the cell under the
/// item's centre (the supporting block's x / z is not modelled).
fn friction(s: &Sim, p: [f64; 3]) -> f32 {
    match s.name(p[0].floor() as i32, (p[1] - 0.999999f32 as f64).floor() as i32, p[2].floor() as i32) { "ice" | "packed_ice" | "frosted_ice" => 0.98, "blue_ice" => 0.989, "slime_block" => 0.8, _ => 0.6 }
}
fn mergeable(e: &ItemEnt, max: u32) -> bool { e.n > 0 && e.delay != 32767 && e.age < 6000 && e.n < max }
/// ItemEntity.fireImmune: the fire-resistant items (netherite and ancient debris).
fn fire_immune(item: &str) -> bool { item.starts_with("netherite") || item == "ancient_debris" }
/// Entity.isInLava: not on the entity's first tick.
fn in_lava(e: &ItemEnt) -> bool { !e.first && e.fh[1] > 0.0 }
/// ItemEntity.hurt: health 5 (an int) down; discarded at 0.
fn hurt(e: &mut ItemEnt, k: f64) { e.hp = (e.hp - k).trunc(); if e.hp <= 0.0 { e.n = 0; } }

/// The entity phase begins (level.rs): the items of the list now tick (EntityTickList: one added meanwhile waits a tick).
pub(crate) fn items_begin(s: &mut Sim) { s.fl.cursor = 0; s.fl.end = s.fl.items.len(); s.fl.mid = None; s.fl.inside.clear(); }
/// The next items tick (ServerLevel.tickNonPassenger -> ItemEntity.tick). When an item's move ends in hopper cells it stops there and returns
/// the item's id: the server runs HopperBlock.entityInside for `inside` while the item lives, then calls again, which ends that item's tick
/// and goes on. None at the end of the phase (the items gone have left the list).
pub(crate) fn items_next(s: &mut Sim) -> Option<u32> {
    if s.fl.items.is_empty() { s.fl.mid = None; return None; }
    let r = R::of(s);
    if s.fl.mid.is_some() { let i = s.fl.cursor; tick_b(&r, s, i); s.fl.cursor += 1; }
    while s.fl.cursor < s.fl.end.min(s.fl.items.len()) {
        let i = s.fl.cursor;
        // unit unload: an item outside the entity tick list or inEntityTickingRange does not tick (tickets.rs)
        if s.rt.tickets.on && !s.rt.tickets.ticks_at(s.fl.items[i].pos) { s.fl.cursor += 1; continue; }
        if s.fl.items[i].n > 0 && tick_a(&r, s, i) { return Some(s.fl.items[i].id); }
        tick_b(&r, s, i);
        s.fl.cursor += 1;
    }
    s.fl.cursor = 0; s.fl.end = 0;
    sweep(s);
    None
}
/// The items gone (count 0: picked up, merged, burnt, despawned, taken by a hopper) leave the list (Entity.discard).
pub fn sweep(s: &mut Sim) { let ev = &mut s.fl.ev; s.fl.items.retain(|e| { if e.n == 0 { ev.push(ItemEv::Gone(e.id)); } e.n > 0 }); }
/// ItemEntity.tick up to the end of Entity.move, where checkInsideBlocks runs: tickCount + 1; Entity.baseTick (the fluids push, fire burns 1
/// every 20 ticks outside lava, lava sets 15 s of fire and hurts 4 but not on the first tick, the void discards); the pickup delay; the
/// motion in water (x 0.99F, +5e-4F up while under 0.06F) or lava (0.95F) above 0.1F of the fluid, else gravity 0.04; inside a block
/// (noPhysics) moveTowardsClosestSpace and a plain move; else the move (on the ground and still only every 4th tick): the box clipped,
/// the position moved when the move is over 1e-7, the sideways motion zeroed on a collision (Mth.equal), the vertical one on landing
/// (Block.updateEntityAfterFallOn). True when the move ended in hopper cells (`inside`, x then y then z).
fn tick_a(r: &R, s: &mut Sim, i: usize) -> bool {
    let mut e = s.fl.items[i].clone();
    e.ticks += 1;
    fluids(r, s, &mut e);
    let immune = fire_immune(&e.item);
    if e.fire > 0 {
        if immune { e.fire = (e.fire - 4).max(0); } else { if e.fire % 20 == 0 && !in_lava(&e) { hurt(&mut e, 1.0); } e.fire -= 1; }
    }
    // Entity.lavaHurt: igniteForSeconds(15), then hurt(lava, 4) which succeeds while the item is not removed: the burn sound's pitch draws
    if in_lava(&e) && !immune { e.fire = e.fire.max(300); if e.n > 0 { hurt(&mut e, 4.0); e.rng.next_float(); } }
    if in_lava(&e) { e.fall *= 0.5; }                                         // Entity.baseTick: lavaHurt, fallDistance *= 0.5F
    if e.pos[1] < (crate::tile::MINY - 64) as f64 { e.n = 0; }
    e.first = false;
    s.fl.mid = None; s.fl.inside.clear();
    if e.n == 0 { s.fl.items[i] = e; return false; }
    if e.delay > 0 && e.delay != 32767 { e.delay -= 1; }
    let old = e.pos;
    let up = |y: f64| y + if y < 0.06f32 as f64 { 5.0e-4f32 as f64 } else { 0.0 };
    if e.water && e.fh[0] > 0.1f32 as f64 { let w = 0.99f32 as f64; e.vel = [e.vel[0] * w, up(e.vel[1]), e.vel[2] * w]; }
    else if in_lava(&e) && e.fh[1] > 0.1f32 as f64 { let l = 0.95f32 as f64; e.vel = [e.vel[0] * l, up(e.vel[1]), e.vel[2] * l]; }
    else { e.vel[1] -= 0.04; }
    let b = bbox(e.pos);
    let noph = blocked(r, s, &[b[0] + 1e-7, b[1] + 1e-7, b[2] + 1e-7, b[3] - 1e-7, b[4] - 1e-7, b[5] - 1e-7], &item_ctx(&e));
    if noph { to_space(r, s, &mut e); }
    let go = !e.ground || e.vel[0] * e.vel[0] + e.vel[2] * e.vel[2] > 1.0e-5f32 as f64 || (e.ticks + e.id as i64) % 4 == 0;
    let mut cells = vec![];
    let on_fire = !immune && e.fire > 0;                                      // Entity.move: wasOnFire = isOnFire()
    if go && noph { for k in 0..3 { e.pos[k] += e.vel[k]; } }
    else if go {
        let v = e.vel;
        let m = collide(r, s, &bbox(e.pos), v, &item_ctx(&e));
        if m[0] * m[0] + m[1] * m[1] + m[2] * m[2] > 1e-7 { for k in 0..3 { e.pos[k] += m[k]; } }
        let eq = |a: f64, b: f64| (b - a).abs() < 1.0e-5f32 as f64;
        e.ground = v[1] != m[1] && v[1] < 0.0;
        if !eq(v[0], m[0]) { e.vel[0] = 0.0; }
        if !eq(v[2], m[2]) { e.vel[2] = 0.0; }
        if v[1] != m[1] { e.vel[1] = 0.0; }
        // Entity.checkFallDamage(collided y, onGround): a landing with fallDistance > 0 calls fallOn of the block under it (getOnPosLegacy);
        // FarmBlock.fallOn draws level.random.nextFloat() before it asks whether the entity is a LivingEntity (an item never tramples)
        if e.ground && e.fall > 0.0 && s.name(e.pos[0].floor() as i32, (e.pos[1] - 0.2f32 as f64).floor() as i32, e.pos[2].floor() as i32) == "farmland" { s.rt.random.next_float(); }
        if e.ground { e.fall = 0.0; } else if m[1] < 0.0 { e.fall -= m[1] as f32; }
        let b = bbox(e.pos);
        burn_end(s, &mut e, &b, on_fire);
        for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
            let n = s.name(x, y, z);
            if n == "hopper" || crate::redstone::triggers(n) { cells.push([x, y, z]); }
        } } }
    }
    s.fl.items[i] = e;
    s.fl.mid = Some((old, go));
    s.fl.inside = cells;
    !s.fl.inside.is_empty()
}
/// The end of Entity.move (not noPhysics): no fire or lava cell in the box deflated by 1e-6 -> remainingFireTicks at most 0 becomes
/// -getFireImmuneTicks() (-1), and an item that was on fire in water or a bubble column draws the extinguish sound's pitch (two nextFloat);
/// still on fire there -> -1 (rain is not modelled: the runner's weather is clear).
fn burn_end(s: &Sim, e: &mut ItemEnt, b: &[f64; 6], was_on_fire: bool) {
    let wet = e.water || s.name(e.pos[0].floor() as i32, e.pos[1].floor() as i32, e.pos[2].floor() as i32) == "bubble_column";
    let d = 1.0e-6;
    let mut hot = false;
    // BlockGetter.getBlockStatesIfLoaded: floor(min) .. ceil(max) - 1 per axis
    for x in (b[0] + d).floor() as i32..(b[3] - d).ceil() as i32 { for y in (b[1] + d).floor() as i32..(b[4] - d).ceil() as i32 { for z in (b[2] + d).floor() as i32..(b[5] - d).ceil() as i32 {
        if matches!(s.name(x, y, z), "fire" | "soul_fire" | "lava") { hot = true; }
    } } }
    if !hot {
        if e.fire <= 0 { e.fire = -1; }
        if was_on_fire && wet { e.rng.next_float(); e.rng.next_float(); }
    }
    if e.fire > 0 && !fire_immune(&e.item) && wet { e.fire = -1; }
}
/// ItemEntity.tick after the move: drag 0.98 and, on the ground, the block's friction x 0.98F sideways and a bounce (vy x -0.5) when it
/// moved; the merge with neighbours (every 2 ticks after a cell change, else every 40); age + 1; the fluids push again; despawn at 6000.
fn tick_b(r: &R, s: &mut Sim, i: usize) {
    let Some((old, went)) = s.fl.mid.take() else { return };
    s.fl.inside.clear();
    let mut e = s.fl.items[i].clone();
    if went {
        let f = if e.ground { friction(s, e.pos) * 0.98 } else { 0.98f32 } as f64;
        e.vel = [e.vel[0] * f, e.vel[1] * 0.98, e.vel[2] * f];
        if e.ground && e.vel[1] < 0.0 { e.vel[1] *= -0.5; }
    }
    let moved = (0..3).any(|k| old[k].floor() != e.pos[k].floor());
    let max = s.d.stack_size(&e.item);                              // ItemStack.getMaxStackSize (the item tables)
    let merge = e.ticks % (if moved { 2 } else { 40 }) == 0 && mergeable(&e, max);
    s.fl.items[i] = e;
    if merge { merge_near(s, i, max); }
    let mut e = s.fl.items[i].clone();
    e.age += 1;
    fluids(r, s, &mut e);
    if e.age >= 6000 { e.n = 0; }
    s.fl.items[i] = e;
}
/// ItemEntity.mergeWithNeighbours / tryToMerge / merge: boxes within 0.5 sideways, same item and components (`key`), the sum within the
/// stack size; the smaller stack into the larger (up to min(max, 64)), the pickup delay the larger, the age the smaller.
fn merge_near(s: &mut Sim, i: usize, max: u32) {
    let b = bbox(s.fl.items[i].pos); let near = [b[0] - 0.5, b[1], b[2] - 0.5, b[3] + 0.5, b[4], b[5] + 0.5];
    for j in 0..s.fl.items.len() {
        let (a, o) = (&s.fl.items[i], &s.fl.items[j]);
        if j == i || a.n == 0 || !mergeable(o, max) || o.item != a.item || o.key != a.key || a.n + o.n > max || !meets(&near, &bbox(o.pos)) { continue; }
        let (dst, src) = if o.n < a.n { (i, j) } else { (j, i) };
        let (sd, ss) = (s.fl.items[src].delay, s.fl.items[src].age);
        let moved = s.fl.items[src].n.min(max.min(64).saturating_sub(s.fl.items[dst].n));
        let d = &mut s.fl.items[dst];
        d.n += moved; d.delay = d.delay.max(sd); d.age = d.age.min(ss);
        let id = d.id; let dn = d.n;
        s.fl.items[src].n -= moved;
        s.fl.ev.push(ItemEv::Count(id, dn));
        if s.fl.items[i].n == 0 { break; }
    }
}
/// Containers.dropItemStack at the cell of `at`: one random point in it (0.125..0.875 sideways, 0..0.75 up), the stack split into item
/// entities of 10..30 (nextInt(21) + 10), each with the motion triangle(0, 0.11485) / triangle(0.2, ...) and no pickup delay. Returns the
/// (entity, count) made.
/// new ItemEntity(level, x, y, z, stack): the motion (nextDouble * 0.2 - 0.1, 0.2, nextDouble * 0.2 - 0.1) drawn from level.random.
pub fn item_ctor_motion(r: &mut crate::jrand::JRandom) -> [f64; 3] { let a = r.next_double() * 0.2 - 0.1; let b = r.next_double() * 0.2 - 0.1; [a, 0.2, b] }
pub fn drop_item_stack(s: &mut Sim, at: [f64; 3], item: &str, mut n: u32) -> Vec<(u32, u32)> {
    let (h, w) = (0.75, 0.125);
    let r = &mut s.rt.random;
    let pos = [at[0].floor() + r.next_double() * h + w, at[1].floor() + r.next_double() * h, at[2].floor() + r.next_double() * h + w];
    let mut out = vec![];
    while n > 0 {
        let r = &mut s.rt.random;
        let k = (r.next_int_b(21) as u32 + 10).min(n);
        n -= k;
        item_ctor_motion(r);                                                      // the constructor's motion, replaced below
        let vel = [r.triangle(0.0, 0.11485000171139836), r.triangle(0.2, 0.11485000171139836), r.triangle(0.0, 0.11485000171139836)];
        out.push((spawn(s, item, k, pos, vel, 0), k));
    }
    out
}
/// Player.aiStep touching items (ItemEntity.playerTouch): every item whose pickup delay is over and whose box meets a player's box inflated
/// by (1, 0.5, 1). `players`: (id, feet, body height: 1.8 standing, 1.5 sneaking); `take(entity, player, item, n)` = how many the pack takes
/// (Inventory.add, the server's inventory). Call once per game tick after `Sim::advance`.
pub fn pickups(s: &mut Sim, players: &[(u32, [f64; 3], f64)], take: &mut dyn FnMut(u32, u32, &str, u32) -> u32) -> Vec<Pickup> {
    let mut out = vec![];
    for e in s.fl.items.iter_mut().filter(|e| e.n > 0 && e.delay == 0) {
        for &(pid, f, h) in players {
            if !meets(&[f[0] - 1.3, f[1] - 0.5, f[2] - 1.3, f[0] + 1.3, f[1] + h + 0.5, f[2] + 1.3], &bbox(e.pos)) { continue; }
            let k = take(e.id, pid, &e.item, e.n).min(e.n);
            if k == 0 { continue; }
            e.n -= k;
            out.push(Pickup { entity: e.id, player: pid, item: e.item.clone(), n: k });
            if e.n == 0 { break; }
            s.fl.ev.push(ItemEv::Count(e.id, e.n));
        }
    }
    let ev = &mut s.fl.ev;
    s.fl.items.retain(|e| { if e.n == 0 { ev.push(ItemEv::Gone(e.id)); } e.n > 0 });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile::{Chunk, Section, Tile};

    /// A flat 1.21.1 world, 3 x 3 chunks: stone below y = 64, air above; fluids on. Returns the sim and the centre column.
    fn world() -> (Sim, i32) {
        let d = Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).expect("tables"));
        let (stone, air) = (d.bid("stone"), d.air);
        let chunks = (0..9).map(|_| Some(Chunk { secs: (0..crate::tile::SECS).map(|i| Section::Uniform(if i < 8 { stone } else { air })).collect() })).collect();
        let tile = Rc::new(Tile { extra: Default::default(), name: "flat".into(), site: [24, 64, 24], cx0: 0, cz0: 0, w: 3, h: 3, chunks });
        let mut s = Sim::new(d, tile, 7);
        s.fluids = true; s.hostile_scale = 0.0;
        (s, 24)
    }
    fn src(s: &Sim, f: &str) -> u16 { s.d.state_of(f, &[("level".into(), "0".into())]).unwrap() }
    fn adv(s: &mut Sim, n: i64) { let mut ev = vec![]; s.advance(n, &mut ev); }
    fn level(s: &mut Sim, p: [i32; 3]) -> Option<u8> { fluid_at(s, p).map(|f| if f.source { 0 } else { 8 - f.amount }) }

    #[test]
    fn a_water_source_on_flat_stone_spreads_a_radius_7_diamond_one_ring_per_5_ticks() {
        let (mut s, c) = world();
        let w = src(&s, "water");
        s.set(c, 64, c, w);
        adv(&mut s, 4);
        assert_eq!(level(&mut s, [c + 1, 64, c]), None, "nothing before the first 5-tick step");
        adv(&mut s, 1);
        for p in [[c + 1, 64, c], [c - 1, 64, c], [c, 64, c + 1], [c, 64, c - 1]] { assert_eq!(level(&mut s, p), Some(1)); }
        adv(&mut s, 29);                                                  // t = 34: ring 7 not yet
        assert_eq!(level(&mut s, [c + 7, 64, c]), None);
        adv(&mut s, 1);                                                   // t = 35
        let mut n = 0;
        for dx in -9i32..=9 { for dz in -9i32..=9 {
            let d = dx.abs() + dz.abs();
            let l = level(&mut s, [c + dx, 64, c + dz]);
            if d <= 7 { assert_eq!(l, Some(d as u8), "level at {},{}", dx, dz); n += 1; } else { assert_eq!(l, None, "dry at {},{}", dx, dz); }
        } }
        assert_eq!(n, 113);
        adv(&mut s, 100);
        assert_eq!(level(&mut s, [c + 8, 64, c]), None, "the diamond is stable");
        assert_eq!(s.fl.scheduled(), 0, "and nothing stays scheduled");
        assert_eq!(s.name(c, 63, c), "stone");
    }
    #[test]
    fn two_sources_one_apart_make_an_infinite_source_and_removing_the_source_dries_the_flow() {
        let (mut s, c) = world();
        let w = src(&s, "water");
        s.set(c - 1, 64, c, w); s.set(c + 1, 64, c, w);
        adv(&mut s, 10);
        assert_eq!(level(&mut s, [c, 64, c]), Some(0), "the middle became a source");
        let (mut t, _) = world();
        t.set(c, 64, c, w);
        adv(&mut t, 40);
        t.set(c, 64, c, t.d.air);
        adv(&mut t, 200);
        assert!((-8..=8).all(|d| level(&mut t, [c + d, 64, c]).is_none()), "the flow dries up once its source is gone");
    }
    #[test]
    fn water_prefers_the_way_to_the_nearest_drop_and_falls_down_a_hole() {
        let (mut s, c) = world();
        s.set(c + 2, 63, c, s.d.air); s.set(c + 2, 62, c, s.d.air);
        s.set(c, 64, c, src(&s, "water"));
        adv(&mut s, 5);
        assert_eq!(level(&mut s, [c + 1, 64, c]), Some(1));
        for p in [[c - 1, 64, c], [c, 64, c + 1], [c, 64, c - 1]] { assert_eq!(level(&mut s, p), None, "only toward the hole"); }
        adv(&mut s, 15);
        let f = fluid_at(&mut s, [c + 2, 62, c]).expect("water in the hole");
        assert!(f.falling && !f.source);
    }
    #[test]
    /// The torch's drop goes to the server as Effect::Drop (its loot table there, unit DT9).
    fn flowing_water_breaks_a_torch_and_queues_its_drop() {
        let (mut s, c) = world();
        let torch = s.d.bid("torch");
        s.set(c + 1, 64, c, torch);
        s.fl.ev.clear();
        s.set(c, 64, c, src(&s, "water"));
        adv(&mut s, 5);
        assert_eq!(s.name(c + 1, 64, c), "water");
        assert!(s.rs.out.iter().any(|e| matches!(e, crate::redstone::Effect::Drop(p, st) if *p == [c + 1, 64, c] && s.d.block(*st).name == "torch")));
    }
    #[test]
    fn lava_spreads_three_cells_in_the_overworld_and_seven_in_the_nether() {
        for (nether, reach) in [(false, 3), (true, 7)] {
            let (mut s, c) = world();
            s.fl.nether = nether;
            s.set(c, 64, c, src(&s, "lava"));
            adv(&mut s, if nether { 15 } else { 45 });
            assert_eq!(level(&mut s, [c + 1, 64, c]), Some(if nether { 1 } else { 2 }), "one step after one lava delay");
            adv(&mut s, 400);
            assert!(fluid_at(&mut s, [c + reach, 64, c]).is_some(), "reaches {}", reach);
            assert!(fluid_at(&mut s, [c + reach + 1, 64, c]).is_none(), "and no farther");
        }
    }
    #[test]
    fn lava_and_water_make_obsidian_cobblestone_and_stone() {
        // a lava source touched by water: obsidian at once
        let (mut s, c) = world();
        s.set(c, 64, c, src(&s, "lava"));
        adv(&mut s, 1);
        s.set(c + 1, 64, c, src(&s, "water"));
        adv(&mut s, 1);
        assert_eq!(s.name(c, 64, c), "obsidian");
        // flowing lava touched by water: cobblestone
        let (mut s, c) = world();
        s.set(c, 64, c, src(&s, "lava"));
        adv(&mut s, 40);
        assert_eq!(level(&mut s, [c + 1, 64, c]), Some(2));
        s.set(c + 2, 64, c, src(&s, "water"));
        adv(&mut s, 1);
        assert_eq!(s.name(c + 1, 64, c), "cobblestone");
        assert_eq!(s.name(c, 64, c), "lava", "the source does not touch water");
        // lava flowing down onto water: stone
        let (mut s, c) = world();
        s.set(c, 63, c, src(&s, "water"));                               // a water source in a one-block pit
        s.set(c + 1, 64, c, src(&s, "lava"));
        adv(&mut s, 100);
        assert_eq!(s.name(c, 63, c), "stone");
    }
    #[test]
    fn buckets_place_pick_up_and_waterlog() {
        let (mut s, c) = world();
        let eye = [c as f64 + 0.5, 65.62, c as f64 + 0.5 - 1.5];
        // look down onto the stone 2 cells ahead: the source goes on top of it
        let u = use_bucket(&mut s, eye, 0.0, 45.0, "water_bucket").expect("placed");
        assert_eq!(u.item, "bucket");
        let at = u.cells[0];
        assert_eq!(at[1], 64);
        assert_eq!(level(&mut s, at), Some(0));
        let u = use_bucket(&mut s, eye, 0.0, 45.0, "bucket").expect("picked up");
        assert_eq!((u.item, u.cells[0]), ("water_bucket", at));
        assert!(fluid_at(&mut s, at).is_none());
        assert!(use_bucket(&mut s, eye, 0.0, -30.0, "bucket").is_none(), "nothing to pick up in the air");
        // a bottom slab takes the water as waterlogged and gives it back
        let slab = s.d.bid("oak_slab");
        s.set(at[0], at[1], at[2], slab);
        let u = use_bucket(&mut s, eye, 0.0, 45.0, "water_bucket").expect("waterlogged");
        assert_eq!(u.cells[0], at);
        assert_eq!(s.d.prop(s.blk(at[0], at[1], at[2]).unwrap(), "waterlogged"), Some("true"));
        adv(&mut s, 5);
        assert_eq!(level(&mut s, [at[0] + 1, 64, at[2]]), Some(1), "a waterlogged slab is a source");
        let u = use_bucket(&mut s, eye, 0.0, 45.0, "bucket").expect("unwaterlogged");
        assert_eq!((u.item, s.name(at[0], at[1], at[2])), ("water_bucket", "oak_slab"));
        // lava next to a slab goes in front of the clicked face, water evaporates in the nether
        let u = use_bucket(&mut s, eye, 0.0, 45.0, "lava_bucket").expect("lava placed");
        assert_ne!(u.cells[0], at);
        s.fl.nether = true;
        let before = s.edits.len();
        assert!(use_bucket(&mut s, [c as f64 + 5.5, 65.62, c as f64 + 3.5], 0.0, 60.0, "water_bucket").is_some());
        assert_eq!(s.edits.len(), before, "evaporated");
    }
    #[test]
    fn a_tossed_item_lands_ahead_and_is_picked_up_only_after_40_ticks() {
        let (mut s, c) = world();
        let feet = [c as f64 + 0.5, 64.0, c as f64 + 0.5];
        let id = toss(&mut s, [feet[0], feet[1] + 1.62, feet[2]], 0.0, 0.0, "cobblestone", 5);
        let mut got = vec![];
        for t in 1..=60 {
            adv(&mut s, 1);
            let e = s.fl.items.iter().find(|e| e.id == id).cloned();
            let land = e.as_ref().map(|e| [e.pos[0], 64.0, e.pos[2]]);
            // a second player standing where the item comes down; the thrower is far enough away
            let mut take = |_e: u32, _p: u32, _i: &str, n: u32| n;
            let p = pickups(&mut s, &[(9, land.unwrap_or(feet), 1.8)], &mut take);
            if !p.is_empty() { got.push((t, p)); break; }
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, 40, "pickup delay 40");
        assert_eq!(got[0].1[0], Pickup { entity: id, player: 9, item: "cobblestone".into(), n: 5 });
        assert!(s.fl.items.is_empty() && s.fl.ev.contains(&ItemEv::Gone(id)));
        // where it comes to rest (+z at yaw 0): 0.3 a tick along the look with drag 0.98 for the ~12 ticks of the 1.32-block fall (about 3.1
        // blocks), then a slide on stone (friction 0.6 x 0.98): about 3.5 blocks ahead of the thrower's centre
        let (mut s, c) = world();
        let id = toss(&mut s, [c as f64 + 0.5, 65.62, c as f64 + 0.5], 0.0, 0.0, "dirt", 1);
        adv(&mut s, 40);
        let e = s.fl.items.iter().find(|e| e.id == id).unwrap();
        let ahead = e.pos[2] - (c as f64 + 0.5);
        assert!(e.ground && (3.0..4.0).contains(&ahead) && (e.pos[0] - c as f64 - 0.5).abs() < 0.3, "landed {:.2} ahead, {:.2} aside, ground {}", ahead, e.pos[0] - c as f64 - 0.5, e.ground);
        assert!((e.pos[1] - 64.0).abs() < 1e-6);
        let mut none = |_e: u32, _p: u32, _i: &str, _n: u32| 0;
        let mut stuck = s.fl.items.clone(); stuck.iter_mut().for_each(|e| e.delay = 0); s.fl.items = stuck;
        assert!(pickups(&mut s, &[(9, [c as f64 + 0.5, 64.0, c as f64 + 2.0], 1.8)], &mut none).is_empty(), "a full pack takes nothing");
        assert_eq!(s.fl.items.len(), 1);
    }
    #[test]
    fn items_merge_despawn_and_burn() {
        let (mut s, c) = world();
        let p = [c as f64 + 0.5, 64.0, c as f64 + 0.5];
        let a = spawn(&mut s, "dirt", 3, p, [0.0; 3], 10);
        let b = spawn(&mut s, "dirt", 5, [p[0] + 0.6, 64.0, p[2]], [0.0; 3], 0);
        spawn(&mut s, "stone", 1, [p[0] - 0.4, 64.0, p[2]], [0.0; 3], 0);
        adv(&mut s, 39);
        assert_eq!(s.fl.items.len(), 3, "a still item looks for neighbours every 40 ticks");
        adv(&mut s, 1);
        assert_eq!(s.fl.items.len(), 2);
        let m = s.fl.items.iter().find(|e| e.item == "dirt").unwrap();
        assert_eq!((m.id, m.n), (b, 8), "the smaller stack goes into the larger");
        assert!(s.fl.ev.contains(&ItemEv::Gone(a)));
        adv(&mut s, 6000 - 40);
        assert!(s.fl.items.is_empty(), "despawned at age 6000");
        s.set(c, 64, c, src(&s, "lava"));
        let l = spawn(&mut s, "dirt", 1, p, [0.0; 3], 0);
        let n = spawn(&mut s, "netherite_ingot", 1, p, [0.0; 3], 0);
        // Entity.isInLava is false on the first tick; then 4 a tick on 5 health (an int): gone on the third tick
        adv(&mut s, 2);
        assert!(s.fl.items.iter().any(|e| e.id == l));
        adv(&mut s, 1);
        assert!(s.fl.items.iter().all(|e| e.id != l) && s.fl.items.iter().any(|e| e.id == n), "lava burns all but netherite");
    }
    /// ItemEntity.merge counts against ItemStack.getMaxStackSize from the item tables: water buckets (1) never merge, empty buckets (16) do.
    #[test]
    fn items_merge_up_to_the_items_own_stack_size() {
        let (mut s, c) = world();
        let p = [c as f64 + 0.5, 64.0, c as f64 + 0.5];
        spawn(&mut s, "water_bucket", 1, p, [0.0; 3], 0);
        spawn(&mut s, "water_bucket", 1, [p[0] + 0.3, 64.0, p[2]], [0.0; 3], 0);
        spawn(&mut s, "bucket", 10, [p[0], 64.0, p[2] + 2.0], [0.0; 3], 0);
        spawn(&mut s, "bucket", 6, [p[0] + 0.3, 64.0, p[2] + 2.0], [0.0; 3], 0);
        spawn(&mut s, "bucket", 1, [p[0] - 0.3, 64.0, p[2] + 2.0], [0.0; 3], 0);
        adv(&mut s, 40);
        let n = |s: &Sim, it: &str| { let mut v: Vec<u32> = s.fl.items.iter().filter(|e| e.item == it).map(|e| e.n).collect(); v.sort(); v };
        assert_eq!(n(&s, "water_bucket"), vec![1, 1]);
        assert_eq!(n(&s, "bucket"), vec![1, 16]);
    }
    /// FlowingFluid.getFlow + Entity.updateFluidHeightAndDoFluidPushing: an item in a 1-wide channel is pushed downstream by 0.014 twice a
    /// tick (in baseTick and after the move); in water above 0.1 it keeps x 0.99F and floats up 5e-4F instead of falling, and the drag 0.98F
    /// follows the move. It rides the stream to its end; lava pushes 0.0023333 a call.
    #[test]
    fn a_water_channel_carries_an_item_downstream() {
        let (mut s, c) = world();
        let stone = s.d.bid("stone");
        for x in c - 9..=c + 9 { s.set(x, 64, c - 1, stone); s.set(x, 64, c + 1, stone); }
        s.set(c, 64, c, src(&s, "water"));
        adv(&mut s, 60);
        assert_eq!(level(&mut s, [c + 2, 64, c]), Some(2));
        let id = spawn(&mut s, "dirt", 1, [c as f64 + 2.5, 64.0, c as f64 + 0.5], [0.0; 3], 0);
        adv(&mut s, 1);
        let e = s.fl.items.iter().find(|e| e.id == id).unwrap().clone();
        let want = 0.014 * (0.99f32 as f64) * (0.98f32 as f64) + 0.014;
        assert!((e.vel[0] - want).abs() < 1e-12 && e.vel[2].abs() < 1e-12, "{:?}", e.vel);
        assert!((e.vel[1] - 5.0e-4f32 as f64 * 0.98).abs() < 1e-12, "floats: {:?}", e.vel);
        adv(&mut s, 30);
        let e = s.fl.items.iter().find(|e| e.id == id).unwrap().clone();
        assert!(e.pos[0] > c as f64 + 8.0 && (e.pos[2] - c as f64 - 0.5).abs() < 0.2, "carried to the stream's end: {:?}", e.pos);
        // the same in lava, much slower: 0.0023333 a push, drag 0.95F
        let (mut s, c) = world();
        for x in c - 5..=c + 5 { s.set(x, 64, c - 1, stone); s.set(x, 64, c + 1, stone); }
        s.set(c, 64, c, src(&s, "lava"));
        adv(&mut s, 200);
        let id = spawn(&mut s, "netherite_ingot", 1, [c as f64 + 1.5, 64.0, c as f64 + 0.5], [0.0; 3], 0);
        adv(&mut s, 2);
        let e = s.fl.items.iter().find(|e| e.id == id).unwrap().clone();
        // firstTick ends with baseTick, so the motion is already "in lava" (x 0.95F) on the first tick; the first push of a still item is
        // raised to 0.0045
        let k = 0.0023333333333333335;
        let v1 = 0.0045000000000000005 * (0.95f32 as f64) * (0.98f32 as f64) + k;
        let want = (v1 + k) * (0.95f32 as f64) * (0.98f32 as f64) + k;
        assert!((e.vel[0] - want).abs() < 1e-12, "{:?} want {}", e.vel, want);
    }
    #[test]
    fn a_dug_cell_next_to_water_fills_over_time_only_with_the_flag() {
        let (mut s, c) = world();
        s.set(c, 64, c, src(&s, "water"));
        adv(&mut s, 40);
        s.set(c, 63, c + 2, s.d.air);                                    // dig the stone under the flow
        assert_eq!(s.name(c, 63, c + 2), "air");
        adv(&mut s, 5);
        assert!(fluid_at(&mut s, [c, 63, c + 2]).map_or(false, |f| f.falling));
        let (mut t, _) = world();
        t.fluids = false;
        t.set(c, 64, c, src(&t, "water"));
        adv(&mut t, 40);
        assert_eq!(t.name(c + 1, 64, c), "air", "off: no flow over time (the RL rules)");
        assert_eq!(t.fl.scheduled(), 0);
    }
}
