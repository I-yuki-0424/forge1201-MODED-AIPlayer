//! Redstone and pistons as vanilla 1.21.1 runs them, for the test server (docs/proposed/SIM-SERVER-v1.md, TASK-20261130-085).
//!
//! This file is also the level's block machinery: Level.setBlock (LevelChunk.setBlockState's onRemove / abort / onPlace / block entity, then
//! the updates only if the cell still holds the new state), the CollectingNeighborUpdater (Multi, Simple, Shape and FullNeighborUpdate),
//! destroyBlock / removeBlock (leaving the cell's fluid), the block ticks (LevelTicks, level.rs), block events and the block-entity ticker
//! list (LevelChunk.updateBlockEntityTicker: rebinding keeps a ticker's place). It runs when `Sim.redstone` or `Sim.fluids` is set (the RL
//! `run` mode sets neither); the redstone blocks' behaviour only with `redstone`, the liquids' (fluid.rs hooks) only with `fluids`. Entry
//! points:
//! - `on_set` from `Sim::set`: a change from a player (placement or break) is `Level.setBlock(pos, state, 3)` with the placement state and
//!   setPlacedBy; a same-block change is a right click.
//! - `level_set`, `update_neighbors`, `level_destroy`, `shaped`: Level.setBlock with flags, blockUpdated, destroyBlock and
//!   updateFromNeighbourShapes for fluids, block entities and commands (no placement state).
//! - level.rs drives one `ServerLevel.tick`: block ticks (`tick_scheduled`), block events (`run_block_event`), the ticker list
//!   (`tickers_begin` / `tickers_next` / `tickers_end`: moving pistons tick here, the server's own block entities come back to it).
//! With `Sim.rt.on` the blocks of ticking.rs (fire.rs, gravity.rs, plants.rs) take their updateShape, onPlace and scheduled tick from here
//! first (`schedule_block`, `set_flags`, `destroy`, `remove`, `neighbor_changed_at` are their way back in).
//! The server provides `Rs.container_signal` (comparator reading of a container, block-entity inventories live elsewhere; a blocked chest,
//! ChestBlock.isChestBlockedAt with a conductor above either half, reads 0 here) and drains
//! `Rs.out` (blocks destroyed with drops, droppers / dispensers firing) after each step of the tick; it calls `use_block` on a right click
//! of a redstone component (`use_block_facing` with the player's facing for fence gates) and `container_changed` when an inventory changes
//! (BlockEntity.setChanged). For the components in components.rs (a child module) it also keeps `Rs.bodies` (the players' boxes), calls
//! `inside_cell` from Entity.checkInsideBlocks (players' moves, items' moves), `openers` when a chest, trapped chest or barrel menu opens or
//! closes, and sets `Rs.viewers`, `Rs.day` and `Rs.sky_darken` before each tick.
//!
//! Every neighbour update names its source block type (Level.updateNeighborsAt / neighborChanged(pos, block, fromPos)): blockUpdated after a
//! setBlock names the old block, the others the calling block, as vanilla does (doors and rails read it).
//!
//! Bounds (so nothing loops for ever): one chain of neighbour / shape updates stops after MAX_CHAIN updates (vanilla
//! max-chained-neighbor-updates, 1,000,000), shape updates recurse at most 512 deep (Level.setBlock recursionLeft), one game tick runs at most
//! MAX_TICKS scheduled ticks (ServerLevel.tick, 65,536) and MAX_EVENTS block events (vanilla: none); anything cut is counted in `Rs.skipped`.
//!
//! Simplified (documented, not modelled): slime / honey (sticky blocks are pushed as normal blocks), entities moved by pistons, item
//! frames under comparators, TNT (no priming, no explosions), sculk sensors (no vibrations: their facts only), the world border, a cell set
//! to an air variant in an all-air section (LevelChunk returns early there), the source position of a neighbour update (no modelled block
//! reads it). components.rs lists its own approximations and hooks. Support (`isFaceSturdy` FULL / CENTER / RIGID), redstone conductors,
//! signal sources, analog outputs, push reactions and block entities come from the game's own per-state table (data/blockfacts-1.21.1.json,
//! `Data::fact`).
use crate::data::{Data, Push};
use crate::level::{LevelTicks, Phase, Step};
use crate::sim::{Sim, FACES};
use crate::tile::{HEIGHT, MINY};
use std::collections::{HashMap, VecDeque};

#[path = "components.rs"]
mod components;
#[path = "support.rs"]
mod support;
pub use components::{inside_cell, lightning_strike, lectern_page, openers, sky_darken, target_hit, triggers};

pub type P = [i32; 3];
// Direction.get3DDataValue (= sim::FACES): down, up, north, south, west, east.
const DOWN: usize = 0; const UP: usize = 1; const NORTH: usize = 2; const SOUTH: usize = 3; const WEST: usize = 4; const EAST: usize = 5;
const DIR: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
const ALL: [usize; 6] = [DOWN, UP, NORTH, SOUTH, WEST, EAST];             // Direction.values()
const HORIZ: [usize; 4] = [NORTH, EAST, SOUTH, WEST];                      // Direction.Plane.HORIZONTAL
const UPDATE_ORDER: [usize; 6] = [WEST, EAST, DOWN, UP, NORTH, SOUTH];     // NeighborUpdater.UPDATE_ORDER
const SHAPE_ORDER: [usize; 6] = [WEST, EAST, NORTH, SOUTH, DOWN, UP];      // BlockBehaviour.UPDATE_SHAPE_ORDER
const POW: [&str; 16] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15"];
// Block.UPDATE_* flags of Level.setBlock.
const NEIGHBORS: u32 = 1; const KNOWN_SHAPE: u32 = 16; const NO_DROPS: u32 = 32; const MOVED: u32 = 64;
const REC: i32 = 512;
pub const MAX_CHAIN: usize = 1_000_000;
pub const MAX_TICKS: usize = 65_536;
pub const MAX_EVENTS: usize = 65_536;
// TickPriority.
const EXTREMELY_HIGH: i8 = -3; const VERY_HIGH: i8 = -2; const HIGH: i8 = -1; const NORMAL: i8 = 0;

/// What the server must act on: a block destroyed with its drops (Block.dropResources), a dropper / dispenser firing (DispenserBlock.dispenseFrom),
/// a crafter's tick (CrafterBlock.dispenseFrom), a level event (ServerLevel.levelEvent: type, cell, data), an iron golem made by a carved
/// pumpkin (CarvedPumpkinBlock.spawnGolemInWorld: the server adds it at the cell, serve/mob/golem.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect { Drop(P, u16), Fire(P), Craft(P), LevelEvent(i32, P, u16), Golem(P), SnowGolem(P), Wither(P),
    /// SculkShriekerBlockEntity.tryRespond after the shrieker's tick (serve/mob/boss/shrieker.rs).
    Shriek(P),
    /// NoteBlock.playNote's GameEvent.NOTE_BLOCK_PLAY (serve/mob/boss/vibration.rs).
    Note(P),
    /// A mob out of a hatching block (serve/mob/hatch.rs): its kind code, position, yaw and the block's cell.
    Hatch { kind: u8, pos: [f64; 3], yaw: f32, home: P },
    /// A Level.random.nextFloat (a sound's pitch) made while drops wait in `out`: drawn after them, in the order vanilla draws (components.rs).
    Draw,
    /// Level.playSound(null, x, y, z, sound, BLOCKS, volume, pitch) of a block entity (unit h-sound): the container openers' sounds, sent to the
    /// players near it (serve/sound.rs). `pitch` None = the Level.random draw (`nextFloat() * 0.1 + 0.9`) still to make, behind the drops waiting.
    Sound { pos: [f64; 3], name: &'static str, vol: f32, pitch: Option<f32> } }

/// PistonMovingBlockEntity.
#[derive(Clone, Copy, Debug)]
pub struct Mover { pub pos: P, pub moved: u16, pub dir: usize, pub extending: bool, pub source: bool, pub progress: f32, progress_o: f32, last_ticked: i64 }

/// One entry of CollectingNeighborUpdater's stack: MultiNeighborUpdate, SimpleNeighborUpdate, ShapeUpdate, FullNeighborUpdate (the state
/// captured when it was queued: Level.neighborChanged(state, pos, ...), as updateNeighbourForOutputSignal queues it).
#[derive(Clone, Copy)]
enum Upd { Multi { at: P, skip: Option<usize>, idx: usize, src: u16 }, Simple { at: P, src: u16 }, Shape { dir: usize, state: u16, at: P, from: P, flags: u32, rec: i32 }, Full { at: P, state: u16, src: u16 } }

/// What a block-entity ticker is bound to (LevelChunk.RebindableTickingBlockEntityWrapper): nothing (NULL_TICKER, the wrapper leaves the
/// list), the moving piston at its cell, or a block entity the server owns (furnaces, hoppers ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bound { Null, Mover, Other }
/// Level.blockEntityTickers / pendingBlockEntityTickers / tickingBlockEntities and LevelChunk.tickersInLevel.
#[derive(Default)]
struct Tickers { list: Vec<u32>, pending: Vec<u32>, wraps: HashMap<u32, (P, Bound)>, at: HashMap<P, u32>, next: u32, ticking: bool, idx: usize }

pub struct Rs {
    /// The level's game time: of the tick being run, between ticks the last one run (ServerLevel.getGameTime).
    pub time: i64,
    /// The block ticks (ServerLevel.blockTicks).
    pub ticks: LevelTicks<u16>,
    /// LevelAccessor.nextSubTickCount: one counter for block and fluid ticks.
    pub sub: u64,
    events: VecDeque<(P, u16, u8, u8)>,
    /// Block events run in this tick (the MAX_EVENTS bound).
    pub(crate) count_events: usize,
    /// The moving pistons' block entities per cell (LevelChunk.blockEntities).
    pub movers: HashMap<P, Mover>,
    tickers: Tickers,
    /// ComparatorBlockEntity.output.
    output: HashMap<P, i32>,
    /// RedstoneTorchBlock.RECENT_TOGGLES.
    toggles: VecDeque<(P, i64)>,
    stack: Vec<Upd>, added: Vec<Upd>, count: usize,
    /// RedStoneWireBlock.shouldSignal == false (while a wire computes its own strength).
    no_wire: bool, inner: bool,
    /// ServerLevel.handlingTick: true from the block ticks through the block events.
    pub handling: bool,
    /// Where the level is within its tick (level.rs).
    pub phase: Phase,
    /// The analog output of the container at a cell (AbstractContainerMenu.getRedstoneSignalFromBlockEntity); None = 0.
    pub container_signal: Option<Box<dyn Fn(P) -> i32>>,
    pub out: Vec<Effect>,
    /// SculkSensorBlockEntity.lastVibrationFrequency per sensor (serve/mob/boss/vibration.rs sets it).
    pub sculk_freq: HashMap<P, i32>,
    /// The jukeboxes playing a song (JukeboxSongPlayer.isPlaying), their signal 15 (serve/dt9.rs).
    pub playing: HashMap<P, i32>,
    /// PistonMovingBlockEntity.NOCLIP (push.rs) and each item entity's Entity.pistonDeltas with their game time.
    pub noclip: Option<usize>, pub piston_deltas: HashMap<u32, (i64, [f64; 3])>,
    pub skipped: u64,
    /// The players' boxes (entity id, AABB) pressure plates and tripwire see; the server keeps them current (spectators and the dead left out).
    pub bodies: Vec<(u32, [f64; 6])>,
    /// The minecarts' boxes with their container reading (-1: no container) for detector rails (ride/cart.rs keeps them current).
    pub carts: Vec<([f64; 6], i32)>,
    /// ContainerOpenersCounter.openCount of chests, trapped chests and barrels; the players with each one's menu open (the server's, for
    /// recheckOpeners).
    pub openers: HashMap<P, i32>, pub viewers: HashMap<P, i32>,
    /// The level's day time after tickTime and its skyDarken (updateSkyBrightness, before tickTime): daylight detectors.
    pub day: i64, pub sky_darken: i32,
    /// level.rs: the chunk loop of the random-tick phase has begun; the entity phase has handed the server its mobs.
    pub chunks_started: Option<()>, pub mobs_done: bool,
    /// The custom spawners' step of this tick's chunk phase ran (serve/mob/phantom.rs).
    pub custom_done: bool,
    /// The item frames per (cell, facing): how many, the reading of one (serve/hanging.rs keeps it; ComparatorBlock.getItemFrame).
    pub frames: HashMap<(P, usize), (u32, i32)>,
}
impl Default for Rs {
    fn default() -> Rs {
        Rs { time: 0, ticks: LevelTicks::default(), sub: 0, events: VecDeque::new(), count_events: 0, movers: HashMap::new(), tickers: Tickers::default(), output: HashMap::new(), toggles: VecDeque::new(),
            stack: vec![], added: vec![], count: 0, no_wire: false, inner: false, handling: false, phase: Phase::Idle, container_signal: None, out: vec![], skipped: 0, sculk_freq: HashMap::new(), playing: HashMap::new(), noclip: None, piston_deltas: HashMap::new(),
            bodies: vec![], carts: vec![], openers: HashMap::new(), viewers: HashMap::new(), day: 6000, sky_darken: 0, chunks_started: None, mobs_done: false, custom_done: false, frames: HashMap::new() }
    }
}
impl Rs {
    /// LevelAccessor.nextSubTickCount.
    pub fn next_sub(&mut self) -> u64 { let s = self.sub; self.sub += 1; s }
    /// The block events waiting (tests, diagnostics).
    pub fn events_len(&self) -> usize { self.events.len() }
    /// The block-entity tickers in the level's list (and pending), live ones only, in tick order.
    pub fn tickers(&self) -> Vec<(P, Bound)> {
        self.tickers.list.iter().chain(self.tickers.pending.iter()).filter_map(|id| self.tickers.wraps.get(id).copied()).filter(|w| w.1 != Bound::Null).collect()
    }
}

// ---- states ----
fn off(p: P, d: usize) -> P { let v = FACES[d]; [p[0] + v[0], p[1] + v[1], p[2] + v[2]] }
fn off_n(p: P, d: usize, n: i32) -> P { let v = FACES[d]; [p[0] + v[0] * n, p[1] + v[1] * n, p[2] + v[2] * n] }
fn opp(d: usize) -> usize { d ^ 1 }
fn cw(d: usize) -> usize { match d { NORTH => EAST, EAST => SOUTH, SOUTH => WEST, WEST => NORTH, x => x } }
fn ccw(d: usize) -> usize { match d { NORTH => WEST, WEST => SOUTH, SOUTH => EAST, EAST => NORTH, x => x } }
fn dir_of(s: &str) -> usize { DIR.iter().position(|x| *x == s).unwrap_or(NORTH) }
fn tf(b: bool) -> &'static str { if b { "true" } else { "false" } }
/// PointedDripstoneBlock.calculateDripstoneThickness for a dripstone at p whose tip points `tip` (a direction name, "up" or "down");
/// `merge`: placement passes !isSecondaryUseActive, updateShape whether the state is TIP_MERGE now.
pub(crate) fn dripstone_thickness(s: &Sim, p: P, tip: &str, merge: bool) -> &'static str {
    let d = &s.d;
    let (t, o) = if tip == "up" { (UP, DOWN) } else { (DOWN, UP) };
    let is_pd = |q: P, dir: usize| { let b = get(s, q); nm(d, b) == "pointed_dripstone" && pr(d, b, "vertical_direction") == DIR[dir] };
    let f = off(p, t);
    if is_pd(f, o) { if !merge && pr(d, get(s, f), "thickness") != "tip_merge" { "tip" } else { "tip_merge" } }
    else if !is_pd(f, t) { "tip" }
    else { let th = pr(d, get(s, f), "thickness"); if th != "tip" && th != "tip_merge" { if !is_pd(off(p, o), t) { "base" } else { "middle" } } else { "frustum" } }
}
/// ScaffoldingBlock.getDistance: 0 on a sturdy top, else the scaffolding below's distance, or one more than the nearest horizontal neighbour's
/// (Direction.Plane.HORIZONTAL order: north, east, south, west; stops at 1), at most 7.
pub(crate) fn scaffold_distance(s: &Sim, p: P) -> i32 {
    let d = &s.d;
    let below = get(s, off(p, DOWN));
    let mut i = 7;
    if nm(d, below) == "scaffolding" { i = pr(d, below, "distance").parse().unwrap_or(7); }
    else if sturdy(d, below, UP, false) { return 0; }
    for dir in [NORTH, EAST, SOUTH, WEST] {
        let b = get(s, off(p, dir));
        if nm(d, b) == "scaffolding" { i = i.min(pr(d, b, "distance").parse::<i32>().unwrap_or(7) + 1); if i == 1 { break; } }
    }
    i
}
/// ScaffoldingBlock.isBottom.
pub(crate) fn scaffold_bottom(s: &Sim, p: P, i: i32) -> bool { i > 0 && nm(&s.d, get(s, off(p, DOWN))) != "scaffolding" }
pub(crate) fn get(s: &Sim, p: P) -> u16 { s.blk(p[0], p[1], p[2]).unwrap_or(s.d.air) }
fn nm(d: &Data, id: u16) -> &str { &d.block(id).name }
/// Property k of state id, decoded from the state id (Block.props holds only what the movement reads).
pub(crate) fn pr<'a>(d: &'a Data, id: u16, k: &str) -> &'a str {
    let (min, sp) = match d.props_of.get(nm(d, id)) { Some(x) => x, None => return "" };
    let mut stride = 1usize;
    for (name, vals) in sp.iter().rev() {
        let n = vals.len().max(1);
        if name == k { return vals.get((id.saturating_sub(*min) as usize / stride) % n).map_or("", |v| v.as_str()); }
        stride *= n;
    }
    ""
}
fn on(d: &Data, id: u16, k: &str) -> bool { pr(d, id, k) == "true" }
fn facing(d: &Data, id: u16) -> usize { dir_of(pr(d, id, "facing")) }
fn power(d: &Data, id: u16) -> i32 { pr(d, id, "power").parse().unwrap_or(0) }
fn air(d: &Data, id: u16) -> bool { matches!(nm(d, id), "air" | "cave_air" | "void_air") }
fn ty(d: &Data, id: u16) -> u16 { d.bid(nm(d, id)) }
fn piston(n: &str) -> bool { n == "piston" || n == "sticky_piston" }
fn button(n: &str) -> bool { n.ends_with("_button") }
fn diode(n: &str) -> bool { n == "repeater" || n == "comparator" }
/// The state with property k set to v (prismarine order: the last property varies fastest).
pub(crate) fn with(d: &Data, id: u16, k: &str, v: &str) -> u16 {
    let (min, sp) = match d.props_of.get(nm(d, id)) { Some(x) => x, None => return id };
    let mut stride = 1usize;
    for (name, vals) in sp.iter().rev() {
        let n = vals.len().max(1);
        if name == k {
            let cur = (id.saturating_sub(*min) as usize / stride) % n;
            return vals.iter().position(|x| x == v).map_or(id, |new| (id as usize - cur * stride + new * stride) as u16);
        }
        stride *= n;
    }
    id
}
pub(crate) fn state(d: &Data, name: &str, kv: &[(&str, &str)]) -> u16 { kv.iter().fold(d.bid(name), |id, (k, v)| with(d, id, k, v)) }
/// BlockState.isFaceSturdy(face) with SupportType FULL, or (`centre`) Block.canSupportCenter = SupportType.CENTER: the game's table (Data::facts),
/// which reads getBlockSupportShape (soul sand and mud full, leaves empty, snow layers by height), not the collision boxes.
fn sturdy(d: &Data, id: u16, face: usize, centre: bool) -> bool { if centre { d.sturdy_center(id, face) } else { d.sturdy(id, face) } }
/// BlockState.isRedstoneConductor (the game's table).
fn conductor(d: &Data, id: u16) -> bool { d.fact(id).conductor }
/// BlockState.hasAnalogOutputSignal (the game's table).
fn analog(d: &Data, id: u16) -> bool { d.fact(id).analog }
/// BlockState.getPistonPushReaction (the game's table; PistonBaseBlock.isPushable keeps its own exceptions in code, see `pushable`).
fn reaction(d: &Data, id: u16) -> Push { d.fact(id).push }

// ---- scheduled ticks (LevelTicks), block events, block-entity tickers, the neighbour updater ----
/// LevelAccessor.scheduleTick(pos, block, delay, priority): due at the level's game time + delay (between ticks: the last tick's time).
fn schedule(s: &mut Sim, p: P, id: u16, delay: i64, prio: i8) {
    let t = ty(&s.d, id);
    if s.rs.ticks.has_scheduled(p, t) { return; }                  // LevelChunkTicks.schedule: one per position and block
    let (at, sub) = (s.rs.time + delay, s.rs.next_sub());
    s.rs.ticks.schedule(p, t, at, prio, sub);
}
fn has_scheduled(s: &Sim, p: P, id: u16) -> bool { s.rs.ticks.has_scheduled(p, ty(&s.d, id)) }
fn will_tick(s: &Sim, p: P, id: u16) -> bool { s.rs.ticks.will_tick(p, ty(&s.d, id)) }
/// ServerLevel.tickBlock: a collected block tick runs only if the cell still holds that block (level.rs drives it).
pub(crate) fn tick_scheduled(s: &mut Sim, p: P, ty0: u16) {
    let st = get(s, p);
    if ty(&s.d, st) == ty0 { tick_block(s, p, st); }
}
/// Level.blockEvent: the events are a linked set (an equal event already queued is dropped).
fn block_event(s: &mut Sim, p: P, id: u16, a: u8, b: u8) { let e = (p, ty(&s.d, id), a, b); if !s.rs.events.contains(&e) { s.rs.events.push_back(e); } }
/// ServerLevel.runBlockEvents, one event (doBlockEvent: only if the cell still holds that block); false when none is left. No cap (vanilla
/// has none); MAX_EVENTS events in one tick count as a loop and drop the rest into `skipped`.
pub(crate) fn run_block_event(s: &mut Sim) -> bool {
    let Some((p, ty0, a, b)) = s.rs.events.pop_front() else { return false };
    s.rs.count_events += 1;
    if s.rs.count_events > MAX_EVENTS { s.rs.skipped += 1 + s.rs.events.len() as u64; s.rs.events.clear(); return false; }
    let st = get(s, p);
    // doBlockEvent -> triggerEvent: only pistons change the world (note blocks, bells and chests play, shake or open on the clients)
    if ty(&s.d, st) == ty0 && piston(nm(&s.d, st)) { trigger_event(s, p, st, a, b); }
    true
}
/// LevelChunk.updateBlockEntityTicker with a ticker: the wrapper at the cell is rebound (it keeps its place in the list), else a new one is
/// added (Level.addBlockEntityTicker: to the pending list while the block entities tick).
fn bind_ticker(s: &mut Sim, p: P, b: Bound) {
    let t = &mut s.rs.tickers;
    if let Some(id) = t.at.get(&p) { if let Some(w) = t.wraps.get_mut(id) { w.1 = b; } return; }
    let id = t.next; t.next += 1;
    t.wraps.insert(id, (p, b)); t.at.insert(p, id);
    if t.ticking { t.pending.push(id); } else { t.list.push(id); }
}
/// LevelChunk.removeBlockEntityTicker: the wrapper is rebound to NULL_TICKER (it leaves the list when next reached).
fn unbind_ticker(s: &mut Sim, p: P) { let t = &mut s.rs.tickers; if let Some(id) = t.at.remove(&p) { if let Some(w) = t.wraps.get_mut(&id) { w.1 = Bound::Null; } } }
/// BlockState.getTicker on the server side (the blocks whose block entity has a server ticker in 1.21.1; a jukebox only with a record, a
/// daylight detector only in a dimension with sky light).
fn server_ticker(s: &Sim, st: u16) -> bool {
    let n = nm(&s.d, st);
    matches!(n, "beacon" | "calibrated_sculk_sensor" | "campfire" | "soul_campfire" | "bell" | "end_gateway" | "furnace" | "blast_furnace" | "smoker" | "brewing_stand" | "hopper"
        | "conduit" | "sculk_catalyst" | "spawner" | "shulker_box" | "vault" | "beehive" | "bee_nest" | "crafter" | "sculk_sensor" | "sculk_shrieker" | "trial_spawner")
        || n.ends_with("_shulker_box") || n.ends_with("_sign") || (n == "jukebox" && on(&s.d, st, "has_record")) || (n == "daylight_detector" && !s.fl.nether)
}
/// LevelChunk.setBlockState's block-entity part after onPlace (the new state has a block entity): a kept or new one gets its ticker bound,
/// or removed when the state has none. Moving pistons get theirs from Level.setBlockEntity (`add_mover`).
fn block_entity_placed(s: &mut Sim, p: P, st: u16) {
    if !s.d.fact(st).be || nm(&s.d, st) == "moving_piston" { return; }
    if server_ticker(s, st) { bind_ticker(s, p, Bound::Other); } else { unbind_ticker(s, p); }
}
/// A block entity of the loaded world the server meets for the first time (its chunk was loaded before the simulator knew it): its ticker
/// joins the list now (vanilla: at chunk load, in the chunk's block-entity order).
pub fn register_ticker(s: &mut Sim, p: P) {
    let st = get(s, p);
    if s.d.fact(st).be && server_ticker(s, st) && !s.rs.tickers.at.contains_key(&p) { bind_ticker(s, p, Bound::Other); }
}
/// Level.tickBlockEntities, begin: the pending tickers join the list; tickingBlockEntities on.
pub(crate) fn tickers_begin(s: &mut Sim) {
    let t = &mut s.rs.tickers;
    t.ticking = true;
    let p = std::mem::take(&mut t.pending);
    t.list.extend(p);
    t.idx = 0;
}
/// The next ticker of the list: a moving piston ticks here (BoundTickingBlockEntity: not removed, the cell still a moving piston); the server's
/// own come back as Step::Ticker. None at the end of the list.
pub(crate) fn tickers_next(s: &mut Sim) -> Option<Step> {
    loop {
        let t = &mut s.rs.tickers;
        let id = *t.list.get(t.idx)?;
        t.idx += 1;
        let Some(&(p, b)) = t.wraps.get(&id) else { continue };
        match b {
            Bound::Null => continue,
            Bound::Mover => { if s.rs.movers.contains_key(&p) && nm(&s.d, get(s, p)) == "moving_piston" { mover_tick(s, p); } return Some(Step::Ran); }
            Bound::Other if nm(&s.d, get(s, p)) == "daylight_detector" => { components::daylight_tick(s, p); return Some(Step::Ran); }
            Bound::Other => return Some(Step::Ticker(p)),
        }
    }
}
/// Level.tickBlockEntities, end: the removed wrappers are gone from the list (iterator.remove), tickingBlockEntities off.
pub(crate) fn tickers_end(s: &mut Sim) {
    let t = &mut s.rs.tickers;
    let wraps = &mut t.wraps;
    t.list.retain(|id| { let keep = wraps.get(id).map_or(false, |w| w.1 != Bound::Null); if !keep { wraps.remove(id); } keep });
    t.ticking = false;
}
/// CollectingNeighborUpdater.addAndRun: depth first, like recursion, but on an explicit stack.
fn add(s: &mut Sim, u: Upd) {
    let nested = s.rs.count > 0;
    s.rs.count += 1;
    if s.rs.count > MAX_CHAIN { s.rs.skipped += 1; } else if nested { s.rs.added.push(u); } else { s.rs.stack.push(u); }
    if !nested { run_updates(s); }
}
fn run_updates(s: &mut Sim) {
    loop {
        let mut a = std::mem::take(&mut s.rs.added); a.reverse(); s.rs.stack.extend(a);
        let mut u = match s.rs.stack.pop() { Some(u) => u, None => break };
        loop {
            let more = step_update(s, &mut u);
            if !more { break; }
            if !s.rs.added.is_empty() { s.rs.stack.push(u); break; }
        }
    }
    s.rs.count = 0;
}
fn step_update(s: &mut Sim, u: &mut Upd) -> bool {
    match u {
        Upd::Multi { at, skip, idx, src } => {                                    // MultiNeighborUpdate.runNext
            let q = off(*at, UPDATE_ORDER[*idx]);
            *idx += 1;
            if *idx < 6 && Some(UPDATE_ORDER[*idx]) == *skip { *idx += 1; }
            let more = *idx < 6;
            neighbor_changed(s, q, *src);
            more
        }
        Upd::Simple { at, src } => { neighbor_changed(s, *at, *src); false }
        Upd::Full { at, state, src } => { neighbor_changed_state(s, *at, *state, *src); false }     // FullNeighborUpdate: the captured state
        Upd::Shape { dir, state, at, from, flags, rec } => {                 // NeighborUpdater.executeShapeUpdate
            let cur = get(s, *at);
            let n = update_shape(s, *at, cur, *dir, *state, *from);
            update_or_destroy(s, cur, n, *at, *flags, *rec);
            false
        }
    }
}
/// Level.updateNeighborsAt(pos, block): `src` is the block type (default state id) the neighbours are told changed.
fn update_neighbors_at(s: &mut Sim, p: P, src: u16) { add(s, Upd::Multi { at: p, skip: None, idx: 0, src }); }
fn update_neighbors_except(s: &mut Sim, p: P, skip: usize, src: u16) { add(s, Upd::Multi { at: p, skip: Some(skip), idx: if UPDATE_ORDER[0] == skip { 1 } else { 0 }, src }); }
/// Level.neighborChanged(pos, block, fromPos).
fn notify(s: &mut Sim, p: P, src: u16) { add(s, Upd::Simple { at: p, src }); }
/// BlockBehaviour.updateNeighbourShapes.
fn neighbour_shapes(s: &mut Sim, st: u16, p: P, flags: u32, rec: i32) {
    for d in SHAPE_ORDER { add(s, Upd::Shape { dir: opp(d), state: st, at: off(p, d), from: p, flags, rec }); }
}
/// updateIndirectNeighbourShapes: only redstone wire has one (RedStoneWireBlock: the wires a step up or down beside a connected side).
fn indirect_shapes(s: &mut Sim, st: u16, p: P, flags: u32, rec: i32) {
    let d = s.d.clone();
    if nm(&d, st) != "redstone_wire" { return; }
    for dir in HORIZ {
        if pr(&d, st, DIR[dir]) == "none" || nm(&d, get(s, off(p, dir))) == "redstone_wire" { continue; }
        for v in [DOWN, UP] {
            let m = off(off(p, dir), v);
            if nm(&d, get(s, m)) == "redstone_wire" { let q = off(m, opp(dir)); let qs = get(s, q); add(s, Upd::Shape { dir: opp(dir), state: qs, at: m, from: q, flags, rec }); }
        }
    }
}
/// Level.updateNeighbourForOutputSignal: the comparators beside a container, or behind a conductor beside it, each as a FullNeighborUpdate
/// with the comparator's state as it is now (Level.neighborChanged(state, ...)).
fn output_update(s: &mut Sim, p: P, src: u16) {
    let d = s.d.clone();
    for dir in HORIZ {
        let q = off(p, dir);
        if s.blk(q[0], q[1], q[2]).is_none() { continue; }
        let qs = get(s, q);
        if nm(&d, qs) == "comparator" { add(s, Upd::Full { at: q, state: qs, src }); }
        else if conductor(&d, qs) { let q2 = off(q, dir); let s2 = get(s, q2); if nm(&d, s2) == "comparator" { add(s, Upd::Full { at: q2, state: s2, src }); } }
    }
}
/// The world write; the simulator's journal sees it, the hook does not.
fn put(s: &mut Sim, p: P, b: u16) { let was = s.rs.inner; s.rs.inner = true; s.set(p[0], p[1], p[2], b); s.rs.inner = was; }
/// Level.setBlock(pos, state, flags, recursionLeft).
fn set_block(s: &mut Sim, p: P, new: u16, flags: u32, rec: i32) -> bool {
    let old = match s.blk(p[0], p[1], p[2]) { Some(b) => b, None => return false };
    if old == new { return false; }                                       // LevelChunk.setBlockState: the same state, null
    put(s, p, new);
    after_put(s, p, old, new, flags, rec)
}
/// The rest of Level.setBlock once the section holds the new state: LevelChunk.setBlockState's onRemove, its abort when onRemove replaced the
/// block (null: no onPlace, no updates, setBlock false), onPlace and the block entity; then Level.setBlock's updates, only if the cell still
/// holds exactly the new state (Level.java:226): flag 1 blockUpdated + updateNeighbourForOutputSignal, unless flag 16 the shape updates with
/// flags & ~33 and recursion - 1 (old's indirect, new's neighbour shapes, new's indirect).
fn after_put(s: &mut Sim, p: P, old: u16, new: u16, flags: u32, rec: i32) -> bool {
    let moving = flags & MOVED != 0;
    on_remove(s, p, old, new, moving);
    if ty(&s.d, get(s, p)) != ty(&s.d, new) { return false; }
    on_place(s, p, new, old, moving);
    block_entity_placed(s, p, new);
    if get(s, p) != new { return true; }
    if flags & NEIGHBORS != 0 { update_neighbors_at(s, p, ty(&s.d, old)); if analog(&s.d, new) { output_update(s, p, ty(&s.d, new)); } }
    if flags & KNOWN_SHAPE == 0 && rec > 0 {
        let f = flags & !(NEIGHBORS | NO_DROPS);
        indirect_shapes(s, old, p, f, rec - 1); neighbour_shapes(s, new, p, f, rec - 1); indirect_shapes(s, new, p, f, rec - 1);
    }
    // Level.onBlockStateChange, after the updates (a nested change of this cell has reported itself first): the POI index
    crate::poi::on_block_state_change(s, p, old, new);
    true
}
/// Block.updateOrDestroy.
fn update_or_destroy(s: &mut Sim, old: u16, new: u16, p: P, flags: u32, rec: i32) {
    if new == old { return; }
    if air(&s.d, new) { destroy_block(s, p, flags & NO_DROPS == 0, rec); } else { set_block(s, p, new, flags & !NO_DROPS, rec); }
}
/// Level.destroyBlock: the drops (Block.dropResources, the server's), then the cell's fluid as a block (FluidState.createLegacyBlock: a
/// waterlogged block leaves its water), flags 3.
fn destroy_block(s: &mut Sim, p: P, drop: bool, rec: i32) -> bool {
    let st = get(s, p);
    if air(&s.d, st) { return false; }
    if drop { s.rs.out.push(Effect::Drop(p, st)); }
    let f = crate::fluid::legacy_block(s, p);
    set_block(s, p, f, 3, rec)
}
/// Level.removeBlock: the cell's fluid as a block, flags 3 (| 64 when moved).
fn remove_block(s: &mut Sim, p: P, moving: bool) -> bool { let f = crate::fluid::legacy_block(s, p); set_block(s, p, f, 3 | if moving { MOVED } else { 0 }, REC) }

// ---- the level's entry points for the rest of the simulator (fluids, the server, commands) ----
/// Level.setBlock(pos, state, flags) from outside the updater (a fluid tick, a bucket, a command, a block entity): the updates it sets off run
/// before it returns, unless an update chain is already running (then they join it, as CollectingNeighborUpdater does). True if the cell
/// changed and onRemove kept the new block.
pub fn level_set(s: &mut Sim, p: P, st: u16, flags: u32) -> bool { s.rs.time = s.rs.time.max(s.tick); set_block(s, p, st, flags, REC) }
/// Level.blockUpdated / updateNeighborsAt(pos, block): the six neighbours' neighborChanged.
pub fn update_neighbors(s: &mut Sim, p: P) { s.rs.time = s.rs.time.max(s.tick); let src = ty(&s.d, get(s, p)); update_neighbors_at(s, p, src); }
/// Level.destroyBlock(pos, drop) from outside the updater (setblock / fill `destroy`): the drop goes to `out`.
pub fn level_destroy(s: &mut Sim, p: P, drop: bool) -> bool { s.rs.time = s.rs.time.max(s.tick); destroy_block(s, p, drop, REC) }
/// Block.updateFromNeighbourShapes (BlockInput.place of /setblock and /fill).
pub fn shaped(s: &mut Sim, st: u16, p: P) -> u16 { from_neighbour_shapes(s, st, p) }
/// Level.scheduleTick(pos, fluid, delay) of fluid.rs: the shared subTickOrder, NORMAL priority, due at game time + delay.
pub(crate) fn schedule_fluid(s: &mut Sim, p: P, ty: u8, delay: i64) {
    if s.fl.ticks.has_scheduled(p, ty) { return; }
    let (at, sub) = (s.rs.time + delay, s.rs.next_sub());
    s.fl.ticks.schedule(p, ty, at, NORMAL, sub);
}
/// LevelTicks.copyAreaFrom of the block ticks (CloneCommands): the ticks waiting in lo..=hi again at `off` from it.
pub fn copy_block_ticks(s: &mut Sim, lo: P, hi: P, off: P) { s.rs.ticks.copy_area(lo, hi, off); }
/// LevelAccessor.scheduleTick(pos, block, delay) of the blocks of ticking.rs (NORMAL priority; dropped while one waits).
pub(crate) fn schedule_block(s: &mut Sim, p: P, id: u16, delay: i64) { schedule(s, p, id, delay, NORMAL); }
/// Level.removeBlock(pos, false) from inside a tick: the cell's fluid as a block, flags 3.
pub(crate) fn remove(s: &mut Sim, p: P) -> bool { remove_block(s, p, false) }
/// Level.neighborChanged(pos, block, fromPos): a SimpleNeighborUpdate through the updater, naming the block now at pos (IceBlock.melt: water).
pub(crate) fn neighbor_changed_at(s: &mut Sim, p: P) { let src = ty(&s.d, get(s, p)); notify(s, p, src); }
/// Level.setBlock(pos, state, flags) from inside the updater or a tick (the recursion left of a fresh call).
pub(crate) fn set_flags(s: &mut Sim, p: P, st: u16, flags: u32) -> bool { set_block(s, p, st, flags, REC) }
/// Level.destroyBlock(pos, drop) from inside a tick.
pub(crate) fn destroy(s: &mut Sim, p: P, drop: bool) -> bool { destroy_block(s, p, drop, REC) }
/// The flags of Level.setBlock for callers outside.
pub const FLAG_NEIGHBORS: u32 = NEIGHBORS; pub const FLAG_CLIENTS: u32 = 2; pub const FLAG_KNOWN_SHAPE: u32 = KNOWN_SHAPE;
/// BlockState.updateShape(dir, neighbour) from outside (StructureTemplate.updateShapeAtEdge of a grown tree: grow.rs).
pub(crate) fn shape_update(s: &mut Sim, p: P, st: u16, dir: usize, nst: u16, np: P) -> u16 { update_shape(s, p, st, dir, nst, np) }
/// Block.updateFromNeighbourShapes.
fn from_neighbour_shapes(s: &mut Sim, mut st: u16, p: P) -> u16 { for dir in SHAPE_ORDER { let q = off(p, dir); let qs = get(s, q); st = update_shape(s, p, st, dir, qs, q); } st }

// ---- signals (SignalGetter, each block's getSignal / getDirectSignal) ----
/// BlockState.isSignalSource (the game's table; RedStoneWireBlock.isSignalSource answers shouldSignal).
fn is_source(s: &Sim, id: u16) -> bool { s.d.fact(id).source && !(s.rs.no_wire && nm(&s.d, id) == "redstone_wire") }
/// Level.getSignal(pos, dir): what the block at q gives toward -dir, plus the strong power a conductor holds.
fn signal(s: &Sim, q: P, dir: usize) -> i32 {
    let st = get(s, q);
    let i = block_signal(s, q, st, dir);
    if conductor(&s.d, st) { i.max(direct_to(s, q)) } else { i }
}
fn has_signal(s: &Sim, q: P, dir: usize) -> bool { signal(s, q, dir) > 0 }
/// SignalGetter.getDirectSignalTo.
fn direct_to(s: &Sim, q: P) -> i32 { let mut m = 0; for d in ALL { let r = off(q, d); m = m.max(block_direct(s, r, get(s, r), d)); if m >= 15 { break; } } m }
/// Level.hasNeighborSignal (TntBlock asks it).
pub(crate) fn neighbor_signal(s: &Sim, p: P) -> bool { has_neighbor_signal(s, p) }
fn has_neighbor_signal(s: &Sim, p: P) -> bool { ALL.iter().any(|&d| has_signal(s, off(p, d), d)) }
fn best_neighbor_signal(s: &Sim, p: P) -> i32 { let mut m = 0; for d in ALL { m = m.max(signal(s, off(p, d), d)); if m >= 15 { return 15; } } m }
fn block_signal(s: &Sim, q: P, st: u16, dir: usize) -> i32 {
    let d = &s.d;
    let lit = |k: &str| if on(d, st, k) { 15 } else { 0 };
    match nm(d, st) {
        "redstone_block" => 15,
        "redstone_wire" => wire_signal(s, q, st, dir),
        "redstone_torch" => if dir != UP { lit("lit") } else { 0 },
        "redstone_wall_torch" => if facing(d, st) != dir { lit("lit") } else { 0 },
        "repeater" | "observer" => if facing(d, st) == dir { lit("powered") } else { 0 },
        "comparator" => if on(d, st, "powered") && facing(d, st) == dir { *s.rs.output.get(&q).unwrap_or(&0) } else { 0 },
        n if n == "lever" || button(n) => lit("powered"),
        _ => components::signal(s, q, st, dir),
    }
}
fn block_direct(s: &Sim, q: P, st: u16, dir: usize) -> i32 {
    let d = &s.d;
    match nm(d, st) {
        "redstone_wire" | "repeater" | "comparator" | "observer" => block_signal(s, q, st, dir),
        "redstone_torch" | "redstone_wall_torch" => if dir == DOWN { block_signal(s, q, st, dir) } else { 0 },
        n if n == "lever" || button(n) => if on(d, st, "powered") && attached_dir(d, st) == dir { 15 } else { 0 },
        _ => components::direct(s, q, st, dir),
    }
}
/// SignalGetter.getControlInputSignal.
fn control_input(s: &Sim, q: P, dir: usize, diodes_only: bool) -> i32 {
    let st = get(s, q); let n = nm(&s.d, st);
    if diodes_only { return if diode(n) { block_direct(s, q, st, dir) } else { 0 }; }
    match n { "redstone_block" => 15, "redstone_wire" => power(&s.d, st), _ => if is_source(s, st) { block_direct(s, q, st, dir) } else { 0 } }
}
/// FaceAttachedHorizontalDirectionalBlock.getConnectedDirection (lever, buttons): the support is the other way.
fn attached_dir(d: &Data, st: u16) -> usize { match pr(d, st, "face") { "floor" => UP, "ceiling" => DOWN, _ => facing(d, st) } }

// ---- redstone wire (RedStoneWireBlock, 1.21.1 default evaluator) ----
fn wire_signal(s: &Sim, q: P, st: u16, dir: usize) -> i32 {
    if s.rs.no_wire || dir == DOWN { return 0; }
    let i = power(&s.d, st);
    if i == 0 || dir == UP { return i; }
    if pr(&s.d, connection_state(s, st, q), DIR[opp(dir)]) != "none" { i } else { 0 }
}
/// RedStoneWireBlock.canSurviveOn: isFaceSturdy(UP) or a hopper.
fn can_survive_on(d: &Data, below: u16) -> bool { sturdy(d, below, UP, false) || nm(d, below) == "hopper" }
/// DiodeBlock.canSurviveOn: isFaceSturdy(UP, SupportType.RIGID).
fn diode_survives_on(d: &Data, below: u16) -> bool { d.sturdy_rigid(below, UP) }
/// RedStoneWireBlock.shouldConnectTo.
fn should_connect(s: &Sim, st: u16, dir: Option<usize>) -> bool {
    let d = &s.d;
    match nm(d, st) {
        "redstone_wire" => true,
        "repeater" => { let f = facing(d, st); dir == Some(f) || dir == Some(opp(f)) }
        "observer" => dir == Some(facing(d, st)),
        _ => is_source(s, st) && dir.is_some(),
    }
}
/// RedStoneWireBlock.getConnectingSide.
fn connecting_side(s: &Sim, p: P, dir: usize, open_above: bool) -> &'static str {
    let d = &s.d;
    let q = off(p, dir); let qs = get(s, q);
    if open_above && (nm(d, qs).ends_with("_trapdoor") || can_survive_on(d, qs)) && should_connect(s, get(s, off(q, UP)), None) {
        return if sturdy(d, qs, opp(dir), false) { "up" } else { "side" };
    }
    if !should_connect(s, qs, Some(dir)) && (conductor(d, qs) || !should_connect(s, get(s, off(q, DOWN)), None)) { "none" } else { "side" }
}
fn wire_open_above(s: &Sim, p: P) -> bool { !conductor(&s.d, get(s, off(p, UP))) }
fn is_dot(d: &Data, st: u16) -> bool { HORIZ.iter().all(|&h| pr(d, st, DIR[h]) == "none") }
fn is_cross(d: &Data, st: u16) -> bool { HORIZ.iter().all(|&h| pr(d, st, DIR[h]) != "none") }
fn cross(d: &Data) -> u16 { state(d, "redstone_wire", &[("north", "side"), ("east", "side"), ("south", "side"), ("west", "side")]) }
/// RedStoneWireBlock.getConnectionState (with getMissingConnections).
fn connection_state(s: &Sim, st: u16, p: P) -> u16 {
    let d = &s.d;
    let dot = is_dot(d, st);
    let mut c = with(d, d.bid("redstone_wire"), "power", pr(d, st, "power"));
    let open = wire_open_above(s, p);
    for h in HORIZ { c = with(d, c, DIR[h], connecting_side(s, p, h, open)); }
    if dot && is_dot(d, c) { return c; }
    let conn = |h: usize| pr(d, c, DIR[h]) != "none";
    let (ns, ew) = (!conn(NORTH) && !conn(SOUTH), !conn(EAST) && !conn(WEST));
    let mut r = c;
    if !conn(WEST) && ns { r = with(d, r, "west", "side"); }
    if !conn(EAST) && ns { r = with(d, r, "east", "side"); }
    if !conn(NORTH) && ew { r = with(d, r, "north", "side"); }
    if !conn(SOUTH) && ew { r = with(d, r, "south", "side"); }
    r
}
/// RedStoneWireBlock.updateShape.
fn wire_shape(s: &Sim, p: P, st: u16, dir: usize, nst: u16) -> u16 {
    let d = &s.d;
    if dir == DOWN { return if can_survive_on(d, nst) { st } else { d.air }; }
    if dir == UP { return connection_state(s, st, p); }
    let side = connecting_side(s, p, dir, wire_open_above(s, p));
    if (side != "none") == (pr(d, st, DIR[dir]) != "none") && !is_cross(d, st) { with(d, st, DIR[dir], side) }
    else { connection_state(s, with(d, with(d, cross(d), "power", pr(d, st, "power")), DIR[dir], side), p) }
}
/// RedStoneWireBlock.calculateTargetStrength.
fn wire_target(s: &mut Sim, p: P) -> i32 {
    s.rs.no_wire = true;
    let i = best_neighbor_signal(s, p);
    s.rs.no_wire = false;
    let d = &s.d;
    let wp = |id: u16| if nm(d, id) == "redstone_wire" { power(d, id) } else { 0 };
    let mut j = 0;
    if i < 15 {
        let up_cond = conductor(d, get(s, off(p, UP)));
        for h in HORIZ {
            let q = off(p, h); let qs = get(s, q);
            j = j.max(wp(qs));
            if conductor(d, qs) && !up_cond { j = j.max(wp(get(s, off(q, UP)))); } else if !conductor(d, qs) { j = j.max(wp(get(s, off(q, DOWN)))); }
        }
    }
    i.max(j - 1)
}
/// java.util.HashSet<BlockPos> iteration order (capacity 16, Vec3i.hashCode): the order vanilla notifies the cells around a wire in.
fn java_order(ps: &[P]) -> Vec<P> {
    let mut v: Vec<(i32, usize, P)> = ps.iter().enumerate().map(|(i, p)| {
        let h = p[1].wrapping_add(p[2].wrapping_mul(31)).wrapping_mul(31).wrapping_add(p[0]);
        ((h ^ ((h as u32) >> 16) as i32) & 15, i, *p)
    }).collect();
    v.sort();
    v.into_iter().map(|x| x.2).collect()
}
/// RedStoneWireBlock.updatePowerStrength.
fn wire_update(s: &mut Sim, p: P, st: u16) {
    let i = wire_target(s, p);
    if power(&s.d, st) == i { return; }
    if get(s, p) == st { let n = with(&s.d, st, "power", POW[i.clamp(0, 15) as usize]); set_block(s, p, n, 2, REC); }
    let mut ps = vec![p];
    ps.extend(ALL.iter().map(|&d| off(p, d)));
    let w = s.d.bid("redstone_wire");
    for q in java_order(&ps) { update_neighbors_at(s, q, w); }
}
/// RedStoneWireBlock.updateNeighborsOfNeighboringWires / checkCornerChangeAt.
fn wire_corners(s: &mut Sim, p: P) {
    let d = s.d.clone();
    let w = d.bid("redstone_wire");
    let corner = |s: &mut Sim, q: P| if nm(&d, get(s, q)) == "redstone_wire" { update_neighbors_at(s, q, w); for dir in ALL { update_neighbors_at(s, off(q, dir), w); } };
    for h in HORIZ { corner(s, off(p, h)); }
    for h in HORIZ { let q = off(p, h); let c = conductor(&d, get(s, q)); corner(s, off(q, if c { UP } else { DOWN })); }
}

// ---- torches, diodes, observer ----
/// RedstoneTorchBlock / RedstoneWallTorchBlock.hasNeighborSignal.
fn torch_powered(s: &Sim, p: P, st: u16) -> bool {
    if nm(&s.d, st) == "redstone_wall_torch" { let back = opp(facing(&s.d, st)); has_signal(s, off(p, back), back) } else { has_signal(s, off(p, DOWN), DOWN) }
}
/// RedstoneTorchBlock.isToggledTooFrequently: eight toggles within 60 ticks burn a torch out.
fn too_often(s: &mut Sim, p: P, add: bool) -> bool {
    if add { s.rs.toggles.push_back((p, s.rs.time)); }
    s.rs.toggles.iter().filter(|t| t.0 == p).count() >= 8
}
fn torch_tick(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    let pw = torch_powered(s, p, st);
    while s.rs.toggles.front().map_or(false, |t| s.rs.time - t.1 > 60) { s.rs.toggles.pop_front(); }
    if on(&d, st, "lit") {
        if pw { set_block(s, p, with(&d, st, "lit", "false"), 3, REC); if too_often(s, p, true) { let now = get(s, p); schedule(s, p, now, 160, NORMAL); } }
    } else if !pw && !too_often(s, p, false) { set_block(s, p, with(&d, st, "lit", "true"), 3, REC); }
}
/// DiodeBlock.getInputSignal (+ ComparatorBlock's container reading).
fn diode_input(s: &Sim, p: P, st: u16) -> i32 {
    let d = &s.d;
    let f = facing(d, st); let q = off(p, f);
    let mut i = signal(s, q, f);
    if i < 15 { let qs = get(s, q); if nm(d, qs) == "redstone_wire" { i = i.max(power(d, qs)); } }
    if nm(d, st) == "comparator" {
        let qs = get(s, q);
        // getAnalogOutputSignal: the state-based blocks here, the containers through the server (a blocked chest reads 0)
        let read = |c: P| if nm(d, get(s, c)) == "detector_rail" { components::detector_analog(s, c) } else if matches!(nm(d, get(s, c)), "sculk_sensor" | "calibrated_sculk_sensor") { if pr(d, get(s, c), "sculk_sensor_phase") == "active" { s.rs.sculk_freq.get(&c).copied().unwrap_or(0) } else { 0 } } else { match components::analog_of(d, get(s, c)) { Some(v) => v, None => if chest_blocked(s, c) { 0 } else { s.rs.container_signal.as_ref().map_or(0, |f| f(c).clamp(0, 15)) } } };
        if analog(d, qs) { i = read(q); } else if i < 15 && conductor(d, qs) {
            // the frame behind (exactly one facing this way) and the block there, the larger (unit DT14)
            let q2 = off(q, f);
            let fr = s.rs.frames.get(&(q2, f)).and_then(|&(n, v)| if n == 1 { Some(v) } else { None });
            let b = if analog(d, get(s, q2)) { Some(read(q2)) } else { None };
            if let Some(j) = fr.into_iter().chain(b).max() { i = j; }
        }
    }
    i
}
/// ChestBlock.getContainer(..., false) is empty: the chest, or the other half of a double chest (DoubleBlockCombiner.combineWithNeigbour),
/// has a redstone conductor above it (isBlockedChestByBlock; cats are not modelled), so ChestBlock.getAnalogOutputSignal reads 0.
fn chest_blocked(s: &Sim, c: P) -> bool {
    let d = &s.d;
    let st = get(s, c);
    let n = nm(d, st);
    if n != "chest" && n != "trapped_chest" { return false; }
    let up = |q: P| conductor(d, get(s, off(q, UP)));
    if up(c) { return true; }
    let t = pr(d, st, "type");
    if t == "single" { return false; }
    let f = facing(d, st);
    let q = off(c, if t == "left" { cw(f) } else { ccw(f) });
    let qs = get(s, q);
    nm(d, qs) == n && facing(d, qs) == f && pr(d, qs, "type") != "single" && pr(d, qs, "type") != t && up(q)
}
/// DiodeBlock.getAlternateSignal (repeaters read only diodes at their sides).
fn diode_side(s: &Sim, p: P, st: u16) -> i32 {
    let f = facing(&s.d, st); let only = nm(&s.d, st) == "repeater";
    control_input(s, off(p, cw(f)), cw(f), only).max(control_input(s, off(p, ccw(f)), ccw(f), only))
}
fn repeater_locked(s: &Sim, p: P, st: u16) -> bool { nm(&s.d, st) == "repeater" && diode_side(s, p, st) > 0 }
/// DiodeBlock / ComparatorBlock.shouldTurnOn.
fn diode_on(s: &Sim, p: P, st: u16) -> bool {
    let i = diode_input(s, p, st);
    if nm(&s.d, st) == "repeater" { return i > 0; }
    if i == 0 { return false; }
    let j = diode_side(s, p, st);
    i > j || (i == j && pr(&s.d, st, "mode") == "compare")
}
/// ComparatorBlock.calculateOutputSignal.
fn comparator_out(s: &Sim, p: P, st: u16) -> i32 {
    let i = diode_input(s, p, st);
    if i == 0 { return 0; }
    let j = diode_side(s, p, st);
    if j > i { 0 } else if pr(&s.d, st, "mode") == "subtract" { i - j } else { i }
}
fn diode_delay(d: &Data, st: u16) -> i64 { if nm(d, st) == "repeater" { 2 * pr(d, st, "delay").parse::<i64>().unwrap_or(1) } else { 2 } }
/// DiodeBlock.shouldPrioritize: the diode in front faces another way.
fn diode_first(s: &Sim, p: P, st: u16) -> bool { let f = opp(facing(&s.d, st)); let q = get(s, off(p, f)); diode(nm(&s.d, q)) && facing(&s.d, q) != f }
/// DiodeBlock / ComparatorBlock.checkTickOnNeighbor.
fn diode_check(s: &mut Sim, p: P, st: u16) {
    if nm(&s.d, st) == "comparator" {
        if will_tick(s, p, st) { return; }
        let (i, j) = (comparator_out(s, p, st), *s.rs.output.get(&p).unwrap_or(&0));
        if i != j || on(&s.d, st, "powered") != diode_on(s, p, st) { let pr = if diode_first(s, p, st) { HIGH } else { NORMAL }; schedule(s, p, st, 2, pr); }
        return;
    }
    if repeater_locked(s, p, st) { return; }
    let pw = on(&s.d, st, "powered");
    if pw != diode_on(s, p, st) && !will_tick(s, p, st) {
        let pr = if diode_first(s, p, st) { EXTREMELY_HIGH } else if pw { VERY_HIGH } else { HIGH };
        schedule(s, p, st, diode_delay(&s.d, st), pr);
    }
}
/// DiodeBlock.tick (repeater).
fn repeater_tick(s: &mut Sim, p: P, st: u16) {
    if repeater_locked(s, p, st) { return; }
    let d = s.d.clone();
    let (pw, want) = (on(&d, st, "powered"), diode_on(s, p, st));
    if pw && !want { set_block(s, p, with(&d, st, "powered", "false"), 2, REC); }
    else if !pw {
        set_block(s, p, with(&d, st, "powered", "true"), 2, REC);
        if !want { let now = get(s, p); schedule(s, p, now, diode_delay(&d, st), VERY_HIGH); }
    }
}
/// ComparatorBlock.refreshOutputState.
fn comparator_refresh(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    let i = comparator_out(s, p, st);
    let j = s.rs.output.insert(p, i).unwrap_or(0);
    if j != i || pr(&d, st, "mode") == "compare" {
        let (want, pw) = (diode_on(s, p, st), on(&d, st, "powered"));
        if pw != want { set_block(s, p, with(&d, st, "powered", tf(want)), 2, REC); }
        front_update(s, p, st);
    }
}
/// DiodeBlock / ObserverBlock.updateNeighborsInFront: the cell they output into, then its other neighbours.
fn front_update(s: &mut Sim, p: P, st: u16) { let (f, src) = (facing(&s.d, st), ty(&s.d, st)); let q = off(p, opp(f)); notify(s, q, src); update_neighbors_except(s, q, f, src); }
/// ObserverBlock.startSignal.
fn observer_start(s: &mut Sim, p: P, st: u16) { if !has_scheduled(s, p, st) { schedule(s, p, st, 2, NORMAL); } }
/// ObserverBlock.tick: on for two ticks, then off.
fn observer_tick(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    if on(&d, st, "powered") { set_block(s, p, with(&d, st, "powered", "false"), 2, REC); }
    else { set_block(s, p, with(&d, st, "powered", "true"), 2, REC); let now = get(s, p); schedule(s, p, now, 2, NORMAL); }
    front_update(s, p, st);
}
/// LeverBlock / ButtonBlock.updateNeighbours: the cell and the block it hangs on.
fn attached_update(s: &mut Sim, p: P, st: u16) { let src = ty(&s.d, st); update_neighbors_at(s, p, src); let a = opp(attached_dir(&s.d, st)); update_neighbors_at(s, off(p, a), src); }
fn button_ticks(n: &str) -> i64 { if n == "stone_button" || n == "polished_blackstone_button" { 20 } else { 30 } }

// ---- pistons (PistonBaseBlock, PistonStructureResolver, PistonMovingBlockEntity) ----
/// PistonBaseBlock.getNeighborSignal: any side but the front, and quasi-connectivity: the neighbours of the cell above.
fn piston_powered(s: &Sim, p: P, f: usize) -> bool {
    if ALL.iter().any(|&d| d != f && has_signal(s, off(p, d), d)) || has_signal(s, p, DOWN) { return true; }
    let a = off(p, UP);
    ALL.iter().any(|&d| d != DOWN && has_signal(s, off(a, d), d))
}
/// The moving piston at a cell (the block entity the client is sent): moved state, piston facing, extending, progress.
#[allow(dead_code)]
pub fn moving(s: &Sim, p: P) -> Option<Mover> { s.rs.movers.get(&p).copied() }
/// Level.setBlockEntity(MovingPistonBlock.newMovingBlockEntity(...)): the cell's block entity replaced (the old one setRemoved), its ticker
/// rebound in place or added (LevelChunk.addAndRegisterBlockEntity -> updateBlockEntityTicker).
fn add_mover(s: &mut Sim, pos: P, moved: u16, dir: usize, extending: bool, source: bool) {
    s.rs.movers.insert(pos, Mover { pos, moved, dir, extending, source, progress: 0.0, progress_o: 0.0, last_ticked: 0 });
    bind_ticker(s, pos, Bound::Mover);
}
/// PistonMovingBlockEntity.saveAdditional's fields of the moving piston at a cell: moved state, direction, progressO, extending, source.
pub fn mover_save(s: &Sim, p: P) -> Option<(u16, usize, f32, bool, bool)> { s.rs.movers.get(&p).map(|m| (m.moved, m.dir, m.progress_o, m.extending, m.source)) }
/// The comparators' block entities (ComparatorBlockEntity.output) of a chunk, sorted by cell.
pub fn comparator_outputs(s: &Sim, cx: i32, cz: i32) -> Vec<(P, i32)> {
    let mut v: Vec<(P, i32)> = s.rs.output.iter().filter(|(p, _)| p[0] >> 4 == cx && p[2] >> 4 == cz).map(|(p, o)| (*p, *o)).collect();
    v.sort(); v
}
/// Level.removeBlockEntity of a moving piston (its ticker to NULL).
fn remove_mover(s: &mut Sim, p: P) { s.rs.movers.remove(&p); unbind_ticker(s, p); }
fn moving_state(d: &Data, f: usize, sticky: bool) -> u16 { state(d, "moving_piston", &[("facing", DIR[f]), ("type", if sticky { "sticky" } else { "normal" })]) }
/// PistonBaseBlock.checkIfExtend.
fn check_extend(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    let f = facing(&d, st);
    let pw = piston_powered(s, p, f);
    let ext = on(&d, st, "extended");
    if pw && !ext {
        if resolve(s, p, f, true).is_some() { block_event(s, p, st, 0, f as u8); }
    } else if !pw && ext {
        let b2 = off_n(p, f, 2); let s2 = get(s, b2);
        let mut id = 1;
        if nm(&d, s2) == "moving_piston" && facing(&d, s2) == f {
            if let Some(m) = s.rs.movers.get(&b2) { if m.extending && (m.progress_o < 0.5 || s.rs.time == m.last_ticked || s.rs.handling) { id = 2; } }
        }
        block_event(s, p, st, id, f as u8);
    }
}
/// PistonBaseBlock.isPushable.
fn pushable(s: &Sim, st: u16, q: P, mv: usize, allow_destroy: bool, piston_facing: usize) -> bool {
    let d = &s.d;
    if q[1] < MINY || q[1] > MINY + HEIGHT - 1 || s.blk(q[0], q[1], q[2]).is_none() { return false; }
    if air(d, st) { return true; }
    let n = nm(d, st);
    if matches!(n, "obsidian" | "crying_obsidian" | "respawn_anchor" | "reinforced_deepslate") { return false; }
    if (mv == DOWN && q[1] == MINY) || (mv == UP && q[1] == MINY + HEIGHT - 1) { return false; }
    if piston(n) { return !on(d, st, "extended") && !d.fact(st).be; }
    if d.block(st).hard < 0.0 { return false; }                                                   // getDestroySpeed == -1
    match reaction(d, st) { Push::Block => false, Push::Destroy => allow_destroy, Push::PushOnly => mv == piston_facing, Push::Normal => !d.fact(st).be }
}
/// PistonStructureResolver.isSticky.
fn sticky_block(d: &Data, st: u16) -> bool { matches!(nm(d, st), "slime_block" | "honey_block") }
/// PistonStructureResolver.canStickToEachOther: slime and honey never, else either one sticky.
fn stick_together(d: &Data, a: u16, b: u16) -> bool {
    let (x, y) = (nm(d, a), nm(d, b));
    if (x == "honey_block" && y == "slime_block") || (x == "slime_block" && y == "honey_block") { return false; }
    sticky_block(d, a) || sticky_block(d, b)
}
/// PistonStructureResolver: toPush / toDestroy built by addBlockLine and addBranchingBlocks (slime and honey drag their neighbours).
struct Resolver<'a> { s: &'a Sim, piston: P, mv: usize, push: Vec<P>, destroy: Vec<P> }
impl Resolver<'_> {
    /// PistonStructureResolver.addBlockLine.
    fn line(&mut self, bp: P, dir: usize) -> bool {
        let (s, mv) = (self.s, self.mv);
        let mut st = get(s, bp);
        if air(&s.d, st) || !pushable(s, st, bp, mv, false, dir) || bp == self.piston || self.push.contains(&bp) { return true; }
        let mut i = 1;
        if i + self.push.len() > 12 { return false; }
        while sticky_block(&s.d, st) {
            let b2 = off_n(bp, opp(mv), i as i32);
            let st2 = st;
            st = get(s, b2);
            if air(&s.d, st) || !stick_together(&s.d, st2, st) || !pushable(s, st, b2, mv, false, opp(mv)) || b2 == self.piston { break; }
            i += 1;
            if i + self.push.len() > 12 { return false; }
        }
        let mut j = 0;
        for k in (0..i).rev() { self.push.push(off_n(bp, opp(mv), k as i32)); j += 1; }
        let mut k = 1;
        loop {
            let b3 = off_n(bp, mv, k);
            if let Some(l) = self.push.iter().position(|&q| q == b3) {
                self.reorder(j, l);
                for m in 0..=l + j {
                    let b4 = self.push[m];
                    if sticky_block(&s.d, get(s, b4)) && !self.branch(b4) { return false; }
                }
                return true;
            }
            st = get(s, b3);
            if air(&s.d, st) { return true; }
            if !pushable(s, st, b3, mv, true, mv) || b3 == self.piston { return false; }
            if reaction(&s.d, st) == Push::Destroy { self.destroy.push(b3); return true; }
            if self.push.len() >= 12 { return false; }
            self.push.push(b3);
            j += 1; k += 1;
        }
    }
    /// PistonStructureResolver.reorderListAtCollision.
    fn reorder(&mut self, i: usize, j: usize) {
        let n = self.push.len();
        let mut v: Vec<P> = self.push[..j].to_vec();
        v.extend_from_slice(&self.push[n - i..]);
        v.extend_from_slice(&self.push[j..n - i]);
        self.push = v;
    }
    /// PistonStructureResolver.addBranchingBlocks: the sides off the push axis.
    fn branch(&mut self, bp: P) -> bool {
        let st = get(self.s, bp);
        for &d in &ALL {
            if d >> 1 == self.mv >> 1 { continue; }
            let b2 = off(bp, d);
            if stick_together(&self.s.d, get(self.s, b2), st) && !self.line(b2, d) { return false; }
        }
        true
    }
}
/// PistonStructureResolver.resolve: the blocks that move (in toPush order) and the ones it destroys, or None.
fn resolve(s: &Sim, p: P, f: usize, extending: bool) -> Option<(Vec<P>, Vec<P>)> {
    let (mv, start) = if extending { (f, off(p, f)) } else { (opp(f), off_n(p, f, 2)) };
    let st = get(s, start);
    if !pushable(s, st, start, mv, false, f) {
        return if extending && reaction(&s.d, st) == Push::Destroy { Some((vec![], vec![start])) } else { None };
    }
    let mut r = Resolver { s, piston: p, mv, push: vec![], destroy: vec![] };
    if !r.line(start, mv) { return None; }
    let mut i = 0;
    while i < r.push.len() {
        let q = r.push[i];
        if sticky_block(&s.d, get(s, q)) && !r.branch(q) { return None; }
        i += 1;
    }
    Some((r.push, r.destroy))
}
/// PistonBaseBlock.moveBlocks.
fn move_blocks(s: &mut Sim, p: P, f: usize, extending: bool, sticky: bool) -> bool {
    let d = s.d.clone();
    let head_at = off(p, f);
    if !extending && nm(&d, get(s, head_at)) == "piston_head" { set_block(s, head_at, d.air, 20, REC); }
    let (push, destroy) = match resolve(s, p, f, extending) { Some(r) => r, None => return false };
    let states: Vec<u16> = push.iter().map(|&q| get(s, q)).collect();
    let mut left: Vec<(P, u16)> = push.iter().copied().zip(states.iter().copied()).collect();    // the map of moved cells, minus the ones refilled
    let mv = if extending { f } else { opp(f) };
    let mut gone = vec![];
    for &q in destroy.iter().rev() { let st = get(s, q); s.rs.out.push(Effect::Drop(q, st)); set_block(s, q, d.air, 18, REC); gone.push(st); }
    for (l, &q) in push.iter().enumerate().rev() {
        let to = off(q, mv);
        left.retain(|e| e.0 != to);
        set_block(s, to, moving_state(&d, f, false), 68, REC);
        add_mover(s, to, states[l], f, extending, false);
    }
    if extending {
        left.retain(|e| e.0 != head_at);
        set_block(s, head_at, moving_state(&d, f, sticky), 68, REC);
        let head = state(&d, "piston_head", &[("facing", DIR[f]), ("type", if sticky { "sticky" } else { "normal" }), ("short", "false")]);
        add_mover(s, head_at, head, f, true, true);
    }
    let order = java_order(&left.iter().map(|e| e.0).collect::<Vec<_>>());
    for &q in &order { set_block(s, q, d.air, 82, REC); }
    for &q in &order { let st = left.iter().find(|e| e.0 == q).map_or(d.air, |e| e.1); indirect_shapes(s, st, q, 2, REC); neighbour_shapes(s, d.air, q, 2, REC); }
    for (k, &q) in destroy.iter().rev().enumerate() { indirect_shapes(s, gone[k], q, 2, REC); update_neighbors_at(s, q, ty(&d, gone[k])); }
    for (l, &q) in push.iter().enumerate().rev() { update_neighbors_at(s, q, ty(&d, states[l])); }
    if extending { update_neighbors_at(s, head_at, d.bid("piston_head")); }
    true
}
/// PistonBaseBlock.triggerEvent: 0 extend, 1 retract, 2 retract while the block in front is still moving out.
fn trigger_event(s: &mut Sim, p: P, st: u16, id: u8, param: u8) -> bool {
    let d = s.d.clone();
    let f = facing(&d, st);
    let sticky = nm(&d, st) == "sticky_piston";
    let ext = with(&d, st, "extended", "true");
    let pw = piston_powered(s, p, f);
    if pw && id != 0 { set_block(s, p, ext, 2, REC); return false; }
    if !pw && id == 0 { return false; }
    if id == 0 {
        if !move_blocks(s, p, f, true, sticky) { return false; }
        set_block(s, p, ext, 67, REC);
        support::pitch_draw(s);   // playSound(PISTON_EXTEND, level.random pitch) (unit DT7)
        return true;
    }
    let front = off(p, f);
    if s.rs.movers.contains_key(&front) { final_tick(s, front); }
    let mp = moving_state(&d, f, sticky);
    set_block(s, p, mp, 20, REC);
    let base = with(&d, d.bid(nm(&d, st)), "facing", DIR[(param & 7).min(5) as usize]);
    add_mover(s, p, base, f, false, true);
    update_neighbors_at(s, p, ty(&d, mp));
    neighbour_shapes(s, mp, p, 2, REC);
    // playSound(PISTON_CONTRACT, level.random pitch) after every retract branch (unit DT7)
    if !sticky { remove_block(s, front, false); support::pitch_draw(s); return true; }
    let b2 = off_n(p, f, 2); let s2 = get(s, b2);
    if nm(&d, s2) == "moving_piston" {
        if let Some(m) = s.rs.movers.get(&b2).copied() { if m.dir == f && m.extending { final_tick(s, b2); support::pitch_draw(s); return true; } }
    }
    let pull = id == 1 && !air(&d, s2) && pushable(s, s2, b2, opp(f), false, f) && (reaction(&d, s2) == Push::Normal || piston(nm(&d, s2)));
    if pull { move_blocks(s, p, f, false, sticky); } else { remove_block(s, front, false); }
    support::pitch_draw(s);
    true
}
/// PistonMovingBlockEntity.finalTick of the moving piston at `p`: the move ends now (a retract cuts an extension short): the block entity
/// goes (removeBlockEntity, setRemoved), then, if the cell is still a moving piston, the moved block (air for the source) with flags 3 and
/// a neighborChanged of the cell.
fn final_tick(s: &mut Sim, p: P) {
    let Some(m) = s.rs.movers.get(&p).copied() else { return };
    if m.progress_o >= 1.0 { return; }
    if let Some(x) = s.rs.movers.get_mut(&p) { x.progress = 1.0; x.progress_o = 1.0; }
    remove_mover(s, p);
    if nm(&s.d, get(s, p)) != "moving_piston" { return; }
    let st = if m.source { s.d.air } else { from_neighbour_shapes(s, m.moved, p) };
    set_block(s, p, st, 3, REC);
    let src = ty(&s.d, st);
    notify(s, p, src);
}
/// PistonMovingBlockEntity.tick: progress 0 -> 0.5 -> 1, then (the third tick after the event) the block entity goes and the moved block is
/// placed: flags 84 and updateOrDestroy when its shape update says air, else flags 67 (waterlogged off) and a neighborChanged.
fn mover_tick(s: &mut Sim, p: P) {
    let t = s.rs.time;
    let Some(m) = s.rs.movers.get_mut(&p) else { return };
    m.last_ticked = t;
    m.progress_o = m.progress;
    if m.progress_o < 1.0 {
        let f = m.progress + 0.5;
        crate::push::move_collided(s, p, f);                                     // moveCollidedEntities (push.rs, unit DT9)
        if let Some(m) = s.rs.movers.get_mut(&p) { m.progress = f.min(1.0); }
        return;
    }
    let moved = m.moved;
    remove_mover(s, p);
    if nm(&s.d, get(s, p)) != "moving_piston" { return; }
    let st = from_neighbour_shapes(s, moved, p);
    if air(&s.d, st) { set_block(s, p, moved, 84, REC); update_or_destroy(s, moved, st, p, 3, REC); }
    else {
        let st = if on(&s.d, st, "waterlogged") { with(&s.d, st, "waterlogged", "false") } else { st };
        set_block(s, p, st, 67, REC); let src = ty(&s.d, st); notify(s, p, src);
    }
}

// ---- per-block behaviour ----
/// Block.neighborChanged of the block at p (Simple and Multi updates read the cell's state when they run).
fn neighbor_changed(s: &mut Sim, p: P, src: u16) { let st = get(s, p); neighbor_changed_state(s, p, st, src); }
/// BlockBehaviour.neighborChanged of state `st` at p (a FullNeighborUpdate passes the state it captured). Redstone blocks only with
/// `Sim::redstone`, liquids only with `Sim::fluids`.
fn neighbor_changed_state(s: &mut Sim, p: P, st: u16, src: u16) {
    let d = s.d.clone();
    let n = nm(&d, st);
    if matches!(n, "water" | "lava") { if s.fluids { crate::fluid::liquid_neighbor_changed(s, p, st); } return; }   // LiquidBlock.neighborChanged
    // TntBlock.neighborChanged: a signal lights it (the server primes it, serve/mob/boom.rs) and the block goes
    if n == "tnt" { if s.rt.on && has_neighbor_signal(s, p) { s.rt.tnt_lit.push(p); remove_block(s, p, false); } return; }
    // FrostedIceBlock.neighborChanged (serve/mob/mech.rs)
    if n == "frosted_ice" { if s.rt.on { let f = nm(&d, src) == "frosted_ice"; crate::serve::mob::mech::frosted_neighbor_changed(s, p, f); } return; }
    if !s.redstone { return; }
    match n {
        // PistonHeadBlock.neighborChanged: passed on to the base while the head can survive
        "piston_head" => if head_survives(s, p, st) { let b = off(p, opp(facing(&d, st))); notify(s, b, src); },
        "redstone_wire" => if can_survive_on(&d, get(s, off(p, DOWN))) { wire_update(s, p, st) } else { s.rs.out.push(Effect::Drop(p, st)); remove_block(s, p, false); },
        "redstone_torch" | "redstone_wall_torch" => if on(&d, st, "lit") == torch_powered(s, p, st) && !will_tick(s, p, st) { schedule(s, p, st, 2, NORMAL); },
        "repeater" | "comparator" => {
            if diode_survives_on(&d, get(s, off(p, DOWN))) { diode_check(s, p, st); }
            else { s.rs.out.push(Effect::Drop(p, st)); remove_block(s, p, false); for dir in ALL { update_neighbors_at(s, off(p, dir), ty(&d, st)); } }
        }
        "piston" | "sticky_piston" => check_extend(s, p, st),
        "hopper" => { let en = !has_neighbor_signal(s, p); if en != on(&d, st, "enabled") { set_block(s, p, with(&d, st, "enabled", tf(en)), 2, REC); } }   // HopperBlock.checkPoweredState
        "dropper" | "dispenser" => {                                                                                                                       // DispenserBlock.neighborChanged
            let pw = has_neighbor_signal(s, p) || has_neighbor_signal(s, off(p, UP));
            let t = on(&d, st, "triggered");
            if pw && !t { schedule(s, p, st, 4, NORMAL); set_block(s, p, with(&d, st, "triggered", "true"), 2, REC); }
            else if !pw && t { set_block(s, p, with(&d, st, "triggered", "false"), 2, REC); }
        }
        "redstone_lamp" => {                                                                                                                                // RedstoneLampBlock
            let lit = on(&d, st, "lit");
            if lit != has_neighbor_signal(s, p) { if lit { schedule(s, p, st, 4, NORMAL); } else { set_block(s, p, with(&d, st, "lit", "true"), 2, REC); } }
        }
        _ => if !support::neighbor_changed(s, p, st) { components::neighbor_changed(s, p, st, src) },   // unit DT7: the sponge
    }
}
/// PistonHeadBlock.canSurvive: the fitting base behind it (isFittingBase), or a moving piston of the same facing.
fn head_survives(s: &Sim, p: P, st: u16) -> bool {
    let d = &s.d;
    let b = get(s, off(p, opp(facing(d, st)))); let bn = nm(d, b);
    let base = if pr(d, st, "type") == "sticky" { "sticky_piston" } else { "piston" };
    (bn == base && on(d, b, "extended") && facing(d, b) == facing(d, st)) || (bn == "moving_piston" && facing(d, b) == facing(d, st))
}
/// BlockBehaviour.updateShape of the block at p (state st) for a change of its neighbour in `dir` (now nst at np). Liquids and blocks that
/// hold water schedule their fluid tick here (LiquidBlock / SimpleWaterloggedBlock / SeagrassBlock / BubbleColumnBlock.updateShape).
fn update_shape(s: &mut Sim, p: P, st: u16, dir: usize, nst: u16, _np: P) -> u16 {
    let d = s.d.clone();
    let n = nm(&d, st);
    // GrowingPlantHeadBlock / BodyBlock.updateShape: kelp schedules its water unless it converts (head under kelp, body under no kelp) (unit DT9)
    let kelp_converts = dir == UP && match n { "kelp" => matches!(nm(&d, nst), "kelp" | "kelp_plant"), "kelp_plant" => !matches!(nm(&d, nst), "kelp" | "kelp_plant"), _ => false };
    if s.fluids && !kelp_converts { crate::fluid::fluid_update_shape(s, p, st, nst); }
    if s.rt.on { if let Some(n) = crate::ticking::update_shape(s, p, st, dir, nst) { return n; } }     // fire, falling blocks, plants
    if !s.redstone { return st; }
    match n {
        "redstone_wire" => wire_shape(s, p, st, dir, nst),
        // NetherPortalBlock.updateShape (serve/portal.rs, unit U16)
        "nether_portal" => crate::serve::portal::nether_portal_shape(s, p, st, dir, nst),
        "observer" => { if facing(&d, st) == dir && !on(&d, st, "powered") { observer_start(s, p, st); } st }
        "piston_head" => if dir == opp(facing(&d, st)) && !head_survives(s, p, st) { d.air } else { st },
        "redstone_torch" => if dir == DOWN && !sturdy(&d, nst, UP, true) { d.air } else { st },
        "redstone_wall_torch" => if dir == opp(facing(&d, st)) && !sturdy(&d, nst, facing(&d, st), false) { d.air } else { st },
        "repeater" | "comparator" => {
            // DiodeBlock.updateShape (canSurvive on RIGID), RepeaterBlock.updateShape: LOCKED again for any direction off the facing's axis
            if dir == DOWN && !diode_survives_on(&d, nst) { return d.air; }
            if n == "repeater" && (dir >> 1) != (facing(&d, st) >> 1) { return with(&d, st, "locked", tf(repeater_locked(s, p, st))); }
            st
        }
        _ if n == "lever" || button(n) => { let a = attached_dir(&d, st); if dir == opp(a) && !sturdy(&d, nst, a, false) { d.air } else { st } }
        _ => match support::update_shape(s, p, st, dir, nst) { Some(x) => x, None => components::update_shape(s, p, st, dir, nst, _np) },   // unit DT7
    }
}
/// onPlace of the new block.
fn on_place(s: &mut Sim, p: P, st: u16, old: u16, moving: bool) {
    let d = s.d.clone();
    let (n, same) = (nm(&d, st), nm(&d, st) == nm(&d, old));
    if matches!(n, "water" | "lava") { if s.fluids { crate::fluid::liquid_on_place(s, p, st); } return; }   // LiquidBlock.onPlace
    if s.rt.on { crate::ticking::on_place(s, p, st, old); }                                                   // fire, falling blocks, plants
    if !s.redstone { return; }
    match n {
        "redstone_wire" => if !same { wire_update(s, p, st); for v in [UP, DOWN] { update_neighbors_at(s, off(p, v), ty(&d, st)); } wire_corners(s, p); },
        "redstone_torch" | "redstone_wall_torch" => for dir in ALL { update_neighbors_at(s, off(p, dir), ty(&d, st)); },
        "repeater" | "comparator" => { if n == "comparator" && !same { s.rs.output.insert(p, 0); } front_update(s, p, st); }
        "piston" | "sticky_piston" => if !same && !s.rs.movers.contains_key(&p) { check_extend(s, p, st); },
        "observer" => if !same && on(&d, st, "powered") && !has_scheduled(s, p, st) { let u = with(&d, st, "powered", "false"); set_block(s, p, u, 18, REC); front_update(s, p, u); },
        "hopper" => if !same { neighbor_changed(s, p, ty(&d, st)); },
        _ => if !support::on_place(s, p, st, old) { components::on_place(s, p, st, old, moving) },   // unit DT7
    }
}
/// onRemove of the old block; BlockBehaviour.onRemove's default (and every override that calls it): a block entity goes when the block
/// changes (removeBlockEntity, its ticker to NULL); MovingPistonBlock.onRemove instead ends its move (finalTick).
fn on_remove(s: &mut Sim, p: P, st: u16, new: u16, moving: bool) {
    let d = s.d.clone();
    let (n, same) = (nm(&d, st), nm(&d, st) == nm(&d, new));
    if n == "moving_piston" { if !same && s.rs.movers.contains_key(&p) { final_tick(s, p); } return; }
    if !same && d.fact(st).be { unbind_ticker(s, p); }
    if !s.redstone { return; }
    match n {
        "redstone_wire" => if !moving && !same { for dir in ALL { update_neighbors_at(s, off(p, dir), ty(&d, st)); } wire_update(s, p, st); wire_corners(s, p); },
        "redstone_torch" | "redstone_wall_torch" => if !moving { for dir in ALL { update_neighbors_at(s, off(p, dir), ty(&d, st)); } },
        "repeater" | "comparator" => if !moving && !same { if n == "comparator" { s.rs.output.remove(&p); } front_update(s, p, st); },
        "observer" => if !same && on(&d, st, "powered") && has_scheduled(s, p, st) { front_update(s, p, with(&d, st, "powered", "false")); },
        "piston_head" => if !same {                                                                                       // PistonHeadBlock.onRemove: the base goes too
            let b = off(p, opp(facing(&d, st))); let bs = get(s, b);
            let base = if pr(&d, st, "type") == "sticky" { "sticky_piston" } else { "piston" };
            if nm(&d, bs) == base && on(&d, bs, "extended") && facing(&d, bs) == facing(&d, st) { destroy_block(s, b, true, REC); }
        },
        _ if n == "lever" || button(n) => if !moving && !same && on(&d, st, "powered") { attached_update(s, p, st); },
        _ => components::on_remove(s, p, st, new, moving),
    }
}
/// getStateForPlacement where it reads the world, applied to whatever state the placer wrote.
fn placement_state(s: &Sim, p: P, st: u16) -> u16 {
    let d = &s.d;
    match nm(d, st) {
        "redstone_wire" => connection_state(s, cross(d), p),
        "repeater" => { let u = with(d, st, "powered", "false"); with(d, u, "locked", tf(repeater_locked(s, p, u))) }
        "comparator" | "observer" => with(d, st, "powered", "false"),
        "redstone_torch" | "redstone_wall_torch" => with(d, st, "lit", "true"),
        "piston" | "sticky_piston" => with(d, st, "extended", "false"),
        "hopper" => with(d, st, "enabled", "true"),
        "dropper" | "dispenser" => with(d, st, "triggered", "false"),
        "redstone_lamp" => with(d, st, "lit", tf(has_neighbor_signal(s, p))),
        _ => components::placement(s, p, st),
    }
}
/// Block.tick of a scheduled tick.
fn tick_block(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    if s.rt.on && crate::ticking::tick(s, p, st) { return; }                                                 // fire, falling blocks, plants
    if !s.redstone { return; }
    match nm(&d, st) {
        "redstone_torch" | "redstone_wall_torch" => torch_tick(s, p, st),
        "repeater" => repeater_tick(s, p, st),
        "comparator" => comparator_refresh(s, p, st),
        "observer" => observer_tick(s, p, st),
        "dropper" | "dispenser" => s.rs.out.push(Effect::Fire(p)),
        "redstone_lamp" => if on(&d, st, "lit") && !has_neighbor_signal(s, p) { set_block(s, p, with(&d, st, "lit", "false"), 2, REC); },
        n if button(n) => if on(&d, st, "powered") { let u = with(&d, st, "powered", "false"); set_block(s, p, u, 3, REC); attached_update(s, p, u); },
        _ => if !support::tick(s, p, st) { components::tick(s, p, st) },   // unit DT7
    }
}

// ---- the hooks ----
/// Sim::set from outside: Level.setBlock(pos, state, 3) of a player (getStateForPlacement where it reads the world, setPlacedBy). A change
/// of the same block (a lever pulled, a comparator's mode) is the right click's update.
pub fn on_set(s: &mut Sim, p: P, old: u16, new: u16) {
    if s.rs.inner || old == new { return; }
    s.rs.time = s.rs.time.max(s.tick);
    let d = s.d.clone();
    let placed = nm(&d, old) != nm(&d, new) && !air(&d, new);
    let mut new = new;
    if placed && s.redstone { let f = placement_state(s, p, new); if f != new { put(s, p, f); new = f; } }
    if !after_put(s, p, old, new, 3, REC) || !s.redstone { return; }
    let n = nm(&d, new);
    if placed {
        if piston(n) { check_extend(s, p, new); }                                                           // PistonBaseBlock.setPlacedBy
        if diode(n) && diode_on(s, p, new) { schedule(s, p, new, 1, NORMAL); }                             // DiodeBlock.setPlacedBy
        components::placed_by(s, p, new);
    } else if nm(&d, old) == n {
        if n == "lever" { attached_update(s, p, new); }                                                     // LeverBlock.pull: updateNeighbours after setBlock 3
        if button(n) && on(&d, new, "powered") { attached_update(s, p, new); schedule(s, p, new, button_ticks(n), NORMAL); }   // ButtonBlock.press
        if n == "comparator" && pr(&d, old, "mode") != pr(&d, new, "mode") { comparator_refresh(s, p, new); }
    }
}
/// A right click on a redstone component (LeverBlock.pull, ButtonBlock.press, RepeaterBlock / ComparatorBlock.useWithoutItem). False: not one.
#[allow(dead_code)]
pub fn use_block(s: &mut Sim, p: P) -> bool { use_block_facing(s, p, None) }
/// use_block with the player's horizontal facing (Entity.getDirection: "north", ...), which a fence gate opening reads; also doors,
/// trapdoors, note blocks and daylight detectors (components.rs).
pub fn use_block_facing(s: &mut Sim, p: P, look: Option<&str>) -> bool {
    let d = s.d.clone();
    let st = get(s, p); let n = nm(&d, st);
    s.rs.time = s.rs.time.max(s.tick);
    let done = match n {
        "lever" => { let u = with(&d, st, "powered", tf(!on(&d, st, "powered"))); set_block(s, p, u, 3, REC); attached_update(s, p, u); true }
        "repeater" => { let k = pr(&d, st, "delay").parse::<usize>().unwrap_or(1) % 4 + 1; set_block(s, p, with(&d, st, "delay", POW[k]), 3, REC); true }
        "comparator" => { let u = with(&d, st, "mode", if pr(&d, st, "mode") == "compare" { "subtract" } else { "compare" }); set_block(s, p, u, 2, REC); comparator_refresh(s, p, u); true }
        _ if button(n) => { if !on(&d, st, "powered") { let u = with(&d, st, "powered", "true"); set_block(s, p, u, 3, REC); attached_update(s, p, u); schedule(s, p, u, button_ticks(n), NORMAL); } true }
        _ => components::use_block(s, p, st, look.map(dir_of)),
    };
    done
}
/// SculkSensorBlock.activate after the vibration's frequency was kept: ACTIVE with the power, the 30-tick block tick, the neighbours and the
/// block below updated, the click sound's pitch on the level's random (not waterlogged). False when the sensor is not INACTIVE.
pub fn sculk_activate(s: &mut Sim, p: P, power: i32, freq: i32) -> bool {
    let d = s.d.clone();
    let st = get(s, p);
    let n = nm(&d, st);
    if !(n == "sculk_sensor" || n == "calibrated_sculk_sensor") || pr(&d, st, "sculk_sensor_phase") != "inactive" { return false; }
    // getActiveTicks: CalibratedSculkSensorBlock 10, SculkSensorBlock 30
    let active = if n == "calibrated_sculk_sensor" { 10 } else { 30 };
    s.rs.time = s.rs.time.max(s.tick);
    s.rs.sculk_freq.insert(p, freq);
    let u = with(&d, with(&d, st, "sculk_sensor_phase", "active"), "power", POW[power.clamp(0, 15) as usize]);
    set_block(s, p, u, 3, REC);
    schedule(s, p, u, active, NORMAL);
    let t = ty(&d, u); update_neighbors_at(s, p, t); update_neighbors_at(s, off(p, DOWN), t);
    // tryResonateVibration and SCULK_SENSOR_TENDRILS_CLICKING follow at the server (serve/mob/boss/vibration.rs)
    if !on(&d, st, "waterlogged") { let _ = s.rt.random.next_float(); }
    true
}
/// CalibratedSculkSensorBlockEntity.VibrationUser.getBackSignal: Level.getSignal of the cell behind (FACING's opposite).
pub fn calibrated_back_signal(s: &Sim, p: P) -> i32 { let dir = opp(facing(&s.d, get(s, p))); signal(s, off(p, dir), dir) }
/// Block.onExplosionHit under Explosion.BlockInteraction.TRIGGER_BLOCK (the wind charges, serve/mob/boss/wind.rs) when the explosion can
/// trigger blocks: LeverBlock.pull, ButtonBlock.press (not powered), DoorBlock.setOpen of the lower half (not iron, not powered: flags 10),
/// TrapDoorBlock.toggle (not iron, not powered), FenceGateBlock (not powered: OPEN flipped with setBlockAndUpdate, the sound's pitch on the
/// level's random), AbstractCandleBlock.extinguish (lit candles and candle cakes: flags 11). Whether the block reacted.
pub fn wind_hit(s: &mut Sim, p: P) -> bool {
    let d = s.d.clone();
    let st = get(s, p); let n = nm(&d, st);
    s.rs.time = s.rs.time.max(s.tick);
    let powered = on(&d, st, "powered");
    match n {
        "lever" => use_block_facing(s, p, None),
        _ if button(n) => !powered && use_block_facing(s, p, None),
        _ if n.ends_with("_door") => n != "iron_door" && pr(&d, st, "half") == "lower" && !powered && use_block_facing(s, p, None),
        _ if n.ends_with("_trapdoor") => n != "iron_trapdoor" && !powered && use_block_facing(s, p, None),
        _ if n.ends_with("_fence_gate") => {
            if powered { return false; }
            set_block(s, p, with(&d, st, "open", tf(!on(&d, st, "open"))), 3, REC);
            let _ = s.rt.random.next_float();
            true
        }
        _ if (n == "candle" || n.ends_with("_candle") || n.ends_with("candle_cake")) && on(&d, st, "lit") => { set_block(s, p, with(&d, st, "lit", "false"), 11, REC); true }
        // UNIT U9: BellBlock.attemptToRing (the bell's block entity lives with unit U9)
        _ => false,
    }
}
/// BlockEntity.setChanged of a container -> Level.updateNeighbourForOutputSignal: its comparators re-read it, now.
#[allow(dead_code)]
pub fn container_changed(s: &mut Sim, p: P) { s.rs.time = s.rs.time.max(s.tick); let src = ty(&s.d, get(s, p)); output_update(s, p, src); }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile::{Chunk, Section, Tile, SECS};
    use std::rc::Rc;

    fn data() -> Rc<Data> { Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap()) }
    /// A flat world: stone up to y = -1, air above, chunks -w..w; redstone on.
    fn world(w: i32) -> Sim {
        let d = data();
        let (stone, air) = (d.bid("stone"), d.air);
        let n = 2 * w;
        let chunks = (0..n * n).map(|_| Some(Chunk { secs: (0..SECS).map(|i| Section::Uniform(if i < 4 { stone } else { air })).collect() })).collect();
        let tile = Rc::new(Tile { extra: Default::default(), name: "flat".into(), site: [0; 3], cx0: -w, cz0: -w, w: n, h: n, chunks });
        let mut s = Sim::new(d, tile, 1);
        s.redstone = true; s.tick = 1000;
        s
    }
    fn spec(d: &Data, sp: &str) -> u16 {
        let (name, props) = match sp.find('[') { Some(i) => (&sp[..i], sp[i + 1..].trim_end_matches(']')), None => (sp, "") };
        props.split(',').filter(|x| !x.is_empty()).fold(d.bid(name), |id, kv| { let mut it = kv.split('='); with(d, id, it.next().unwrap(), it.next().unwrap()) })
    }
    fn place(s: &mut Sim, p: P, sp: &str) { let b = spec(&s.d.clone(), sp); s.set(p[0], p[1], p[2], b); }
    fn name(s: &Sim, p: P) -> String { nm(&s.d, get(s, p)).to_string() }
    fn prop(s: &Sim, p: P, k: &str) -> String { pr(&s.d, get(s, p), k).to_string() }
    fn tick(s: &mut Sim, n: i64) { let mut ev = vec![]; s.advance(n, &mut ev); }

    #[test]
    fn wire_from_a_redstone_block_lights_15_down_to_1() {
        let mut s = world(2);
        for x in 1..=16 { place(&mut s, [x, 0, 0], "redstone_wire"); }
        place(&mut s, [0, 0, 0], "redstone_block");
        for x in 1..=16 { assert_eq!(prop(&s, [x, 0, 0], "power"), (16 - x).to_string(), "wire at x={}", x); }
        // a straight line: every wire, the ends included, runs east-west (RedStoneWireBlock.getConnectionState)
        for x in 1..=16 { assert_eq!((prop(&s, [x, 0, 0], "east"), prop(&s, [x, 0, 0], "west"), prop(&s, [x, 0, 0], "north")), ("side".into(), "side".into(), "none".into())); }
        s.set(0, 0, 0, s.d.air);
        for x in 1..=16 { assert_eq!(prop(&s, [x, 0, 0], "power"), "0"); }
    }
    #[test]
    fn a_torch_on_a_powered_block_turns_off_two_ticks_later() {
        let mut s = world(1);
        place(&mut s, [0, 0, 0], "smooth_stone");
        place(&mut s, [0, 1, 0], "redstone_torch");
        assert_eq!(prop(&s, [0, 1, 0], "lit"), "true");
        place(&mut s, [1, 0, 0], "lever[face=wall,facing=east,powered=false]");
        assert!(use_block(&mut s, [1, 0, 0]));
        tick(&mut s, 1);
        assert_eq!(prop(&s, [0, 1, 0], "lit"), "true");
        tick(&mut s, 1);
        assert_eq!(prop(&s, [0, 1, 0], "lit"), "false");
        assert!(use_block(&mut s, [1, 0, 0]));
        tick(&mut s, 2);
        assert_eq!(prop(&s, [0, 1, 0], "lit"), "true");
    }
    #[test]
    fn a_repeater_delays_by_its_setting() {
        let mut s = world(1);
        place(&mut s, [0, 0, 0], "repeater[facing=west,delay=2]");                 // input from the west, output east
        place(&mut s, [1, 0, 0], "redstone_wire");
        place(&mut s, [-1, 0, 0], "lever[face=floor,facing=north,powered=false]");
        use_block(&mut s, [-1, 0, 0]);
        tick(&mut s, 3);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [1, 0, 0], "power")), ("false".into(), "0".into()));
        tick(&mut s, 1);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [1, 0, 0], "power")), ("true".into(), "15".into()));
        use_block(&mut s, [-1, 0, 0]);
        tick(&mut s, 3);
        assert_eq!(prop(&s, [0, 0, 0], "powered"), "true");
        tick(&mut s, 1);
        assert_eq!(prop(&s, [0, 0, 0], "powered"), "false");
    }
    #[test]
    fn a_side_repeater_locks_a_repeater() {
        let mut s = world(1);
        place(&mut s, [0, 0, 0], "repeater[facing=west]");
        place(&mut s, [0, 0, 1], "repeater[facing=south]");                      // points north into the first one's side
        place(&mut s, [0, 0, 2], "redstone_block");
        tick(&mut s, 2);
        assert_eq!(prop(&s, [0, 0, 0], "locked"), "true");
        place(&mut s, [-1, 0, 0], "redstone_block");
        tick(&mut s, 4);
        assert_eq!(prop(&s, [0, 0, 0], "powered"), "false");
    }
    fn piston_row(n: i32, what: &str) -> Sim {
        let mut s = world(2);
        place(&mut s, [0, 0, 0], "piston[facing=east]");
        for x in 1..=n { place(&mut s, [x, 0, 0], what); }
        place(&mut s, [-1, 0, 0], "redstone_block");
        s
    }
    #[test]
    fn a_piston_pushes_twelve_blocks_in_the_vanilla_ticks() {
        let mut s = piston_row(12, "smooth_stone");
        assert_eq!(prop(&s, [0, 0, 0], "extended"), "false");                     // the block event runs in the next tick
        tick(&mut s, 1);
        assert_eq!(prop(&s, [0, 0, 0], "extended"), "true");
        for x in 1..=13 { assert_eq!(name(&s, [x, 0, 0]), "moving_piston"); }
        tick(&mut s, 1);
        assert_eq!(name(&s, [1, 0, 0]), "moving_piston");
        tick(&mut s, 1);
        assert_eq!((name(&s, [1, 0, 0]), prop(&s, [1, 0, 0], "type")), ("piston_head".into(), "normal".into()));
        for x in 2..=13 { assert_eq!(name(&s, [x, 0, 0]), "smooth_stone"); }
        assert!(s.rs.movers.is_empty());
        // unpowered: the plain piston leaves the row where it is
        s.set(-1, 0, 0, s.d.air);
        tick(&mut s, 3);
        assert_eq!((name(&s, [0, 0, 0]), prop(&s, [0, 0, 0], "extended"), name(&s, [1, 0, 0]), name(&s, [2, 0, 0])), ("piston".into(), "false".into(), "air".into(), "smooth_stone".into()));
    }
    #[test]
    fn a_piston_refuses_thirteen_blocks_and_obsidian() {
        let mut s = piston_row(13, "smooth_stone");
        tick(&mut s, 5);
        assert_eq!((prop(&s, [0, 0, 0], "extended"), name(&s, [1, 0, 0])), ("false".into(), "smooth_stone".into()));
        let mut s = piston_row(1, "obsidian");
        tick(&mut s, 5);
        assert_eq!((prop(&s, [0, 0, 0], "extended"), name(&s, [1, 0, 0])), ("false".into(), "obsidian".into()));
        let mut s = piston_row(1, "hopper");
        tick(&mut s, 5);
        assert_eq!(prop(&s, [0, 0, 0], "extended"), "false");
    }
    #[test]
    fn a_piston_breaks_a_torch_and_wire_in_its_way() {
        let mut s = world(2);
        place(&mut s, [0, 0, 0], "piston[facing=east]");
        place(&mut s, [1, 0, 0], "smooth_stone");
        place(&mut s, [2, 0, 0], "torch");
        place(&mut s, [-1, 0, 0], "redstone_block");
        tick(&mut s, 3);
        assert_eq!((name(&s, [2, 0, 0]), name(&s, [1, 0, 0])), ("smooth_stone".into(), "piston_head".into()));
        assert!(s.rs.out.iter().any(|e| matches!(e, Effect::Drop(p, _) if *p == [2, 0, 0])));
    }
    #[test]
    fn a_sticky_piston_pulls_one_block() {
        let mut s = world(2);
        place(&mut s, [0, 0, 0], "sticky_piston[facing=east]");
        place(&mut s, [1, 0, 0], "smooth_stone");
        place(&mut s, [2, 0, 0], "smooth_stone");
        place(&mut s, [-1, 0, 0], "redstone_block");
        tick(&mut s, 3);
        assert_eq!((name(&s, [1, 0, 0]), prop(&s, [1, 0, 0], "type"), name(&s, [3, 0, 0])), ("piston_head".into(), "sticky".into(), "smooth_stone".into()));
        s.set(-1, 0, 0, s.d.air);
        tick(&mut s, 1);
        assert_eq!((name(&s, [0, 0, 0]), name(&s, [1, 0, 0])), ("moving_piston".into(), "moving_piston".into()));
        tick(&mut s, 2);
        assert_eq!((name(&s, [0, 0, 0]), prop(&s, [0, 0, 0], "extended")), ("sticky_piston".into(), "false".into()));
        assert_eq!((name(&s, [1, 0, 0]), name(&s, [2, 0, 0]), name(&s, [3, 0, 0])), ("smooth_stone".into(), "air".into(), "smooth_stone".into()));
    }
    #[test]
    fn quasi_connectivity_waits_for_a_block_update() {
        let mut s = world(2);
        place(&mut s, [0, 0, 0], "piston[facing=east]");
        place(&mut s, [-1, 1, 0], "redstone_block");                              // diagonally above: powers the cell over the piston's neighbour
        tick(&mut s, 5);
        assert_eq!(prop(&s, [0, 0, 0], "extended"), "false");
        place(&mut s, [0, 0, 1], "smooth_stone");                                 // any neighbour change
        tick(&mut s, 1);
        assert_eq!(prop(&s, [0, 0, 0], "extended"), "true");
    }
    #[test]
    fn an_observer_pulses_once_for_two_ticks() {
        let mut s = world(1);
        place(&mut s, [0, 0, 0], "observer[facing=west]");                       // watches x = -1, outputs to x = 1
        place(&mut s, [1, 0, 0], "redstone_wire");
        place(&mut s, [-1, 0, 0], "smooth_stone");
        let mut seen = vec![];
        for _ in 0..8 { tick(&mut s, 1); seen.push((prop(&s, [0, 0, 0], "powered") == "true", prop(&s, [1, 0, 0], "power"))); }
        let on: Vec<bool> = seen.iter().map(|x| x.0).collect();
        assert_eq!(on, vec![false, true, true, false, false, false, false, false]);
        assert_eq!(seen[1].1, "15");
        assert_eq!(seen[3].1, "0");
    }
    #[test]
    fn a_hopper_locks_and_a_dropper_fires_on_the_rising_edge() {
        let mut s = world(1);
        place(&mut s, [0, 0, 0], "hopper");
        place(&mut s, [2, 0, 0], "dropper[facing=up]");
        assert_eq!(prop(&s, [0, 0, 0], "enabled"), "true");
        place(&mut s, [1, 0, 0], "redstone_block");
        assert_eq!((prop(&s, [0, 0, 0], "enabled"), prop(&s, [2, 0, 0], "triggered")), ("false".into(), "true".into()));
        tick(&mut s, 4);
        assert_eq!(s.rs.out, vec![Effect::Fire([2, 0, 0])]);
    }
    #[test]
    fn a_comparator_reads_a_container_through_the_callback() {
        let mut s = world(1);
        s.rs.container_signal = Some(Box::new(|p| if p == [0, 0, -1] { 7 } else { 0 }));
        place(&mut s, [0, 0, -1], "hopper");
        place(&mut s, [0, 0, 0], "comparator[facing=north]");                     // input from the north
        place(&mut s, [0, 0, 1], "redstone_wire");
        tick(&mut s, 2);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [0, 0, 1], "power")), ("true".into(), "7".into()));
    }
    #[test]
    fn a_torch_clock_burns_out() {
        let mut s = world(1);
        // a wall torch whose output comes back into its own block through wire and a repeater: a fast clock, eight toggles in 60 ticks burn it
        // out for 160 ticks (RedstoneTorchBlock.isToggledTooFrequently)
        place(&mut s, [0, 0, 0], "smooth_stone");
        place(&mut s, [1, 0, 0], "repeater[facing=east]");                       // input east, output west into the block
        for p in [[1, 0, 1], [2, 0, 1], [2, 0, 0]] { place(&mut s, p, "redstone_wire"); }
        place(&mut s, [0, 0, 1], "redstone_wall_torch[facing=south]");
        let mut lit = vec![];
        for _ in 0..240 { tick(&mut s, 1); lit.push(prop(&s, [0, 0, 1], "lit") == "true"); }
        let flips = |a: usize, b: usize| lit[a..b].windows(2).filter(|w| w[0] != w[1]).count();
        assert!(flips(0, 60) >= 7, "toggles in the first 60 ticks: {}", flips(0, 60));
        let longest_off = lit.split(|x| *x).map(|r| r.len()).max().unwrap_or(0);
        assert!((150..=170).contains(&longest_off), "burnt out for {} ticks", longest_off);
        assert_eq!(s.rs.skipped, 0);
    }

    /// The game's facts table: wire and a repeater survive on soul sand, mud and (RIGID) a hopper, not on leaves; glowstone and sea lanterns
    /// are no conductors (a torch on a powered one stays lit), slime is; carpets are pushed, anvils refuse, moss blocks are destroyed.
    #[test]
    fn support_conductors_and_push_reactions_come_from_the_game_table() {
        let mut s = world(2);
        for (x, floor) in [(0, "soul_sand"), (2, "mud"), (4, "oak_leaves[persistent=true]"), (6, "hopper")] {
            place(&mut s, [x, 0, 0], floor);
            place(&mut s, [x, 1, 0], "redstone_wire");
            place(&mut s, [x, 0, 2], floor);
            place(&mut s, [x, 1, 2], "repeater[facing=north]");
        }
        // a neighbour update on each, so canSurvive is asked
        for x in [0, 2, 4, 6] { place(&mut s, [x + 1, 1, 0], "smooth_stone"); place(&mut s, [x + 1, 1, 2], "smooth_stone"); }
        assert_eq!((name(&s, [0, 1, 0]), name(&s, [2, 1, 0]), name(&s, [4, 1, 0]), name(&s, [6, 1, 0])), ("redstone_wire".into(), "redstone_wire".into(), "air".into(), "redstone_wire".into()));
        assert_eq!((name(&s, [0, 1, 2]), name(&s, [2, 1, 2]), name(&s, [4, 1, 2]), name(&s, [6, 1, 2])), ("repeater".into(), "repeater".into(), "air".into(), "repeater".into()));
        // glowstone is not a conductor: a torch on it stays lit when a lever powers it; on slime it goes out
        let mut s = world(2);
        for (x, b) in [(0, "glowstone"), (3, "slime_block")] {
            place(&mut s, [x, 0, 0], b);
            place(&mut s, [x, 1, 0], "redstone_torch");
            place(&mut s, [x + 1, 0, 0], "lever[face=wall,facing=east,powered=false]");
            use_block(&mut s, [x + 1, 0, 0]);
        }
        tick(&mut s, 4);
        assert_eq!((prop(&s, [0, 1, 0], "lit"), prop(&s, [3, 1, 0], "lit")), ("true".into(), "false".into()));
        // push reactions
        let mut s = piston_row(1, "white_carpet");
        tick(&mut s, 3);
        assert_eq!(name(&s, [2, 0, 0]), "white_carpet", "carpets are pushed (NORMAL)");
        let mut s = piston_row(1, "anvil");
        tick(&mut s, 3);
        assert_eq!((prop(&s, [0, 0, 0], "extended"), name(&s, [1, 0, 0])), ("false".into(), "anvil".into()), "anvils refuse (BLOCK)");
        let mut s = piston_row(1, "moss_block");
        tick(&mut s, 3);
        assert_eq!((name(&s, [1, 0, 0]), name(&s, [2, 0, 0])), ("piston_head".into(), "air".into()), "moss is destroyed (DESTROY)");
    }

    /// Level.setBlock (Level.java:226): when onPlace rewrites its own cell (a powered observer turning itself off with flags 18), the outer
    /// neighbour and shape updates are skipped, so a piston beside it that waits for an update (quasi-connected) stays where it is; a plain
    /// block set the same way updates it and it extends.
    #[test]
    fn set_block_skips_its_updates_when_on_place_rewrote_the_cell() {
        for (what, extends) in [("observer[facing=up,powered=true]", false), ("smooth_stone", true)] {
            let mut s = world(2);
            place(&mut s, [1, 0, 0], "piston[facing=east]");
            place(&mut s, [2, 1, 0], "redstone_block");                          // powers the cell above the piston: QC, no update to it
            tick(&mut s, 3);
            assert_eq!(prop(&s, [1, 0, 0], "extended"), "false");
            let st = spec(&s.d.clone(), what);
            assert_eq!(level_set(&mut s, [0, 0, 0], st, 3), true);
            tick(&mut s, 3);
            assert_eq!(prop(&s, [1, 0, 0], "extended") == "true", extends, "{}", what);
        }
    }
    /// ServerLevel.handlingTick is true from the block ticks through the block events and false for entities and block entities; a piston
    /// asked to retract while it holds (its front + 2 still moving out at progress 0.5, not yet ticked this tick) sends event 2 (the block is
    /// left behind), outside it event 1 (PistonBaseBlock.checkIfExtend).
    #[test]
    fn handling_tick_covers_block_ticks_fluid_ticks_and_block_events() {
        let mut s = world(2);
        s.fluids = true;
        place(&mut s, [0, 0, 0], "observer[facing=west]");
        place(&mut s, [-1, 0, 0], "smooth_stone");                               // the observer's tick, due in 2
        place(&mut s, [4, 0, 4], "water");                                       // a fluid tick, due in 5
        place(&mut s, [0, 0, 3], "piston[facing=east]");
        tick(&mut s, 1);
        place(&mut s, [-1, 0, 3], "redstone_block");                             // a block event next tick
        tick(&mut s, 3);
        place(&mut s, [-1, 0, 3], "air");
        let mut seen = vec![];
        crate::level::begin(&mut s);
        while crate::level::next(&mut s).is_some() { seen.push((s.rs.phase, s.rs.handling)); }
        for (ph, h) in &seen { assert_eq!(*h, matches!(ph, Phase::BlockTicks | Phase::FluidTicks | Phase::BlockEvents), "{:?}", ph); }
        assert!(seen.iter().any(|x| x.0 == Phase::BlockEvents) && seen.iter().any(|x| x.0 == Phase::FluidTicks));
        // the retract while the front + 2 moves out
        for (handling, id) in [(false, 1u8), (true, 2u8)] {
            let mut s = world(2);
            let d = s.d.clone();
            let base = spec(&d, "sticky_piston[facing=east,extended=true]");
            s.edits.insert((0, 0, 0), base);
            s.edits.insert((1, 0, 0), spec(&d, "piston_head[facing=east,type=sticky]"));
            s.edits.insert((2, 0, 0), spec(&d, "moving_piston[facing=east]"));
            s.rs.time = s.tick;
            s.rs.movers.insert([2, 0, 0], Mover { pos: [2, 0, 0], moved: d.bid("smooth_stone"), dir: EAST, extending: true, source: false, progress: 1.0, progress_o: 0.5, last_ticked: s.tick - 1 });
            s.rs.handling = handling;
            check_extend(&mut s, [0, 0, 0], base);
            assert_eq!(s.rs.events.front().map(|e| e.2), Some(id), "handling {}", handling);
        }
    }
    /// The fluid tick a piston's move sets off is due 5 ticks after the tick the move happened in (the shape update of the cell it left, at the
    /// level's game time): a sticky piston pulling a block away from a walled-in water source lets the water in exactly 5 ticks after its
    /// retract event, i.e. 6 ticks after the power went.
    #[test]
    fn a_fluid_tick_from_a_piston_move_is_due_from_that_tick() {
        let mut s = world(2);
        s.fluids = true;
        for p in [[-1, 0, 0], [0, 0, -1], [0, 0, 1], [0, 1, 0]] { place(&mut s, p, "smooth_stone"); }
        place(&mut s, [3, 0, 0], "sticky_piston[facing=west]");
        place(&mut s, [2, 0, 0], "smooth_stone");
        place(&mut s, [4, 0, 0], "redstone_block");
        tick(&mut s, 4);
        assert_eq!((name(&s, [1, 0, 0]), name(&s, [2, 0, 0])), ("smooth_stone".into(), "piston_head".into()));
        place(&mut s, [0, 0, 0], "water");
        tick(&mut s, 10);
        assert_eq!(name(&s, [1, 0, 0]), "smooth_stone");
        place(&mut s, [4, 0, 0], "air");                                         // the retract event runs in the next tick
        tick(&mut s, 5);
        assert_eq!(name(&s, [1, 0, 0]), "air");
        tick(&mut s, 1);
        assert_eq!((name(&s, [1, 0, 0]), prop(&s, [1, 0, 0], "level")), ("water".into(), "1".into()));
    }
    /// PistonHeadBlock.neighborChanged passes an update of the head on to the base: an extended piston held by quasi-connected power retracts
    /// when that power goes next to its head.
    #[test]
    fn an_update_at_the_head_reaches_the_piston() {
        let mut s = world(2);
        place(&mut s, [0, 0, 0], "piston[facing=east]");
        place(&mut s, [1, 1, 0], "redstone_block");                              // QC power over the front; no update to the piston
        place(&mut s, [0, 0, 1], "smooth_stone");                                // an update: it extends
        tick(&mut s, 3);
        assert_eq!((prop(&s, [0, 0, 0], "extended"), name(&s, [1, 0, 0])), ("true".into(), "piston_head".into()));
        place(&mut s, [1, 1, 0], "air");                                         // updates the head only
        tick(&mut s, 3);
        assert_eq!((prop(&s, [0, 0, 0], "extended"), name(&s, [1, 0, 0])), ("false".into(), "air".into()));
    }
    /// One ticker list for the block entities: a moving piston replaced at the same cell keeps its place (LevelChunk.updateBlockEntityTicker
    /// rebinds the wrapper); furnaces join the same list in the order they were placed.
    #[test]
    fn block_entity_tickers_keep_their_place_when_rebound() {
        let mut s = world(2);
        let (stone, dirt) = (s.d.bid("stone"), s.d.bid("dirt"));
        place(&mut s, [5, 0, 5], "furnace");
        add_mover(&mut s, [0, 0, 0], stone, EAST, true, false);
        place(&mut s, [5, 0, 6], "furnace");
        add_mover(&mut s, [0, 0, 0], dirt, EAST, true, false);
        let t = s.rs.tickers();
        assert_eq!(t, vec![([5, 0, 5], Bound::Other), ([0, 0, 0], Bound::Mover), ([5, 0, 6], Bound::Other)]);
        assert_eq!(s.rs.movers[&[0, 0, 0]].moved, s.d.bid("dirt"));
        place(&mut s, [5, 0, 5], "air");
        assert_eq!(s.rs.tickers().len(), 2);
    }

    // ---- the iron farm: litematic reader (gzip + NBT, Litematica's packed palette indexes) ----
    fn gunzip(b: &[u8]) -> Option<Vec<u8>> {
        if b.len() < 18 || b[0] != 0x1f || b[1] != 0x8b { return None; }
        let fl = b[3]; let mut p = 10usize;
        if fl & 4 != 0 { p += 2 + u16::from_le_bytes([b[p], b[p + 1]]) as usize; }
        for bit in [8u8, 16] { if fl & bit != 0 { while *b.get(p)? != 0 { p += 1; } p += 1; } }
        if fl & 2 != 0 { p += 2; }
        crate::inflate::inflate(b.get(p..)?).ok()
    }
    /// (size, cells: (x, y, z, block name, props)) of the first region.
    fn litematic(path: &str) -> Option<([i32; 3], Vec<(P, String, Vec<(String, String)>)>, Vec<crate::nbt::N>)> {
        use crate::nbt::N;
        let root = crate::nbt::parse(&gunzip(&std::fs::read(path).ok()?)?).ok()?;
        let (_, r) = match root.get("Regions")? { N::Comp(v) => v.first()?.clone(), _ => return None };
        let sz = r.get("Size")?;
        let size = [sz.get("x")?.int() as i32, sz.get("y")?.int() as i32, sz.get("z")?.int() as i32];
        let pal: Vec<(String, Vec<(String, String)>)> = r.get("BlockStatePalette")?.list().iter().map(|e| {
            let n = e.get("Name").map_or("air", |n| n.str()).trim_start_matches("minecraft:").to_string();
            let kv = match e.get("Properties") { Some(N::Comp(v)) => v.iter().map(|(k, x)| (k.clone(), x.str().to_string())).collect(), _ => vec![] };
            (n, kv)
        }).collect();
        let longs = match r.get("BlockStates")? { N::Longs(l) => l.clone(), _ => return None };
        let bits = (usize::BITS - (pal.len().max(2) - 1).leading_zeros()).max(2) as usize;
        let (sx, sy, sz_) = (size[0].abs(), size[1].abs(), size[2].abs());
        let mut cells = vec![];
        for i in 0..(sx * sy * sz_) as usize {
            let (bit, w) = (i * bits, i * bits / 64);
            let o = bit % 64;
            let mut v = (*longs.get(w)? as u64) >> o;
            if o + bits > 64 { v |= (*longs.get(w + 1)? as u64) << (64 - o); }
            let e = &pal[(v & ((1 << bits) - 1)) as usize % pal.len()];
            if e.0 == "air" { continue; }
            let (x, rest) = (i as i32 % sx, i as i32 / sx);
            cells.push(([x, rest / sz_, rest % sz_], e.0.clone(), e.1.clone()));
        }
        let tes = r.get("TileEntities").map(|t| t.list().to_vec()).unwrap_or_default();
        Some((size, cells, tes))
    }
    #[test]
    fn the_iron_farm_built_bottom_up_comes_to_rest_as_vanilla() {
        let path = "/tests/fixtures/iron-farm-34.litematic";
        let alt = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/iron-farm-34.litematic");
        let (size, cells, tes) = match litematic(path).or_else(|| litematic(alt)) { Some(x) => x, None => { eprintln!("iron-farm-34.litematic not found: skipped"); return; } };
        let mut s = world(4);
        s.pos = [-60, 0, -60]; s.hostile_scale = 0.0;                              // the bot stands outside the build
        let d = s.d.clone();
        let base = [-24, 0, -24];
        let at = |c: P| [c[0] + base[0], c[1] + base[1], c[2] + base[2]];
        let id_of = |n: &str, kv: &[(String, String)]| kv.iter().fold(d.bid(n), |id, (k, v)| with(&d, id, k, v));
        // the blocks the moving pistons of the snapshot carry (a moving piston is not placed; what it moves is)
        let moved: HashMap<P, String> = tes.iter().filter(|t| t.get("id").map_or(false, |i| i.str() == "minecraft:piston") && t.get("source").map_or(0, |v| v.int()) == 0)
            .filter_map(|t| Some(([t.get("x")?.int() as i32, t.get("y")?.int() as i32, t.get("z")?.int() as i32], t.get("blockState")?.str().trim_start_matches("minecraft:").to_string()))).collect();
        // the builder's order: bottom-up, power sources after the rest (src/build/machine.js), never into an occupied cell
        let source = |n: &str| matches!(n, "redstone_torch" | "redstone_wall_torch" | "redstone_block");
        let mut order: Vec<&(P, String, Vec<(String, String)>)> = cells.iter().filter(|c| c.1 != "piston_head").collect();
        order.sort_by_key(|c| (source(&c.1), c.0[1], c.0[2], c.0[0]));
        assert!(size[1] > 0 && !order.is_empty());
        let mut occupied = 0;
        for (c, n, kv) in order {
            let b = if n == "moving_piston" { match moved.get(c) { Some(m) => d.bid(m), None => continue } } else { id_of(n, kv) };
            let p = at(*c);
            if !crate::sim::replaceable(&name(&s, p)) { occupied += 1; continue; }
            s.set(p[0], p[1], p[2], b);
            tick(&mut s, 1);
        }
        assert_eq!(occupied, 0, "cells taken before the builder got to them");
        tick(&mut s, 400);
        // at rest: nothing scheduled or moving, nothing cut by the bounds
        assert_eq!((s.rs.skipped, s.rs.ticks.count(), s.rs.movers.len(), s.rs.events.len()), (0, 0, 0, 0));
        // every component agrees with its inputs (the fixpoint vanilla rests in)
        for (c, n, _) in &cells {
            let p = at(*c); let st = get(&s, p);
            match n.as_str() {
                "sticky_piston" | "piston" => assert_eq!(on(&d, st, "extended"), piston_powered(&s, p, facing(&d, st)), "piston {:?}", c),
                "redstone_torch" | "redstone_wall_torch" => assert_eq!(on(&d, st, "lit"), !torch_powered(&s, p, st), "torch {:?}", c),
                "repeater" => assert!(repeater_locked(&s, p, st) || on(&d, st, "powered") == diode_on(&s, p, st), "repeater {:?}", c),
                "redstone_wire" => { let mut t = Sim::new(d.clone(), s.tile.clone(), 1); t.edits = s.edits.clone(); assert_eq!(power(&d, st), wire_target(&mut t, p), "wire {:?}", c); }
                _ => {}
            }
        }
        // wires: the blueprint's shapes, all of them
        let wires: Vec<_> = cells.iter().filter(|c| c.1 == "redstone_wire").collect();
        let shaped = wires.iter().filter(|(c, _, kv)| HORIZ.iter().all(|&h| kv.iter().find(|k| k.0 == DIR[h]).map(|k| k.1.as_str()) == Some(pr(&d, get(&s, at(*c)), DIR[h])))).count();
        assert_eq!(shaped, wires.len(), "wire shapes");
        // The blueprint was saved while a change climbed the torch tower (x 21, z 22; torches at y 32 and 34 both off): below it the world
        // must equal the blueprint, above it the blueprint holds the previous phase. The pistons follow: layers y 6 and 20 as saved, 34 and 48
        // the other way. The clock's two pistons (y 1) rest retracted: its hoppers are empty here (the saved one held items).
        let lit_bp = |c: &P| cells.iter().find(|e| e.0 == *c).map_or(false, |e| e.2.iter().any(|k| k.0 == "lit" && k.1 == "true"));
        for y in (2..=46).step_by(2) {
            let c = [21, y, 22];
            assert_eq!(on(&d, get(&s, at(c)), "lit"), lit_bp(&c) == (y <= 32), "tower torch at y {}", y);
        }
        let (mut same, mut total) = (0, 0);
        for (c, n, kv) in cells.iter().filter(|c| piston(&c.1)) {
            let p = at(*c); let st = get(&s, p);
            assert_eq!((nm(&d, st), pr(&d, st, "facing")), (n.as_str(), kv.iter().find(|k| k.0 == "facing").map_or("", |k| k.1.as_str())), "piston {:?}", c);
            let ext = on(&d, st, "extended");
            let head = nm(&d, get(&s, off(p, facing(&d, st))));
            assert_eq!(head == "piston_head", ext, "the head of {:?}", c);
            let want = kv.iter().any(|k| k.0 == "extended" && k.1 == "true");
            let expect = if c[1] == 1 { false } else if c[1] >= 34 { !want } else { want };
            assert_eq!(ext, expect, "piston {:?}", c);
            total += 1; if ext == want { same += 1; }
        }
        eprintln!("iron farm: {} pistons, {} in the saved phase; {} wires with the saved shapes", total, same, wires.len());
    }
}
/// DetectorRailBlock.getAnalogOutputSignal at `p` (the comparator's reading of a container minecart on it).
pub fn detector_reading(s: &Sim, p: P) -> i32 { components::detector_analog(s, p) }

/// BigDripleafBlock.entityInside (unit DT11, serve/pmove.rs): an entity on the ground above y + 0.6875 tilts an unpowered level leaf to UNSTABLE
/// (setBlock flag 2) and its tick comes 10 ticks later.
pub(crate) fn dripleaf_tilt(s: &mut Sim, p: P, on_ground: bool, y: f64) {
    let Some(st) = s.blk(p[0], p[1], p[2]) else { return };
    let d = s.d.clone();
    if d.block(st).name != "big_dripleaf" || pr(&d, st, "tilt") != "none" || !(on_ground && y > p[1] as f64 + 0.6875f32 as f64) || has_neighbor_signal(s, p) { return; }
    let st2 = with(&d, st, "tilt", "unstable");
    set_block(s, p, st2, 2, REC);
    schedule_block(s, p, st2, 10);
}
