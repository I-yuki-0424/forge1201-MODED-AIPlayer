//! Redstone and pistons as vanilla 1.21.1 runs them, for the test server (docs/proposed/SIM-SERVER-v1.md, TASK-20261130-085).
//!
//! Off unless `Sim.redstone` is set (the RL `run` mode never sees it). Two hooks connect it to the simulator:
//! - `on_set` from `Sim::set`: every change from outside (a player's placement or break, a command) is `Level.setBlock(pos, state, 3)` of a
//!   player: placement state, onRemove / onPlace, neighbour updates, shape updates, setPlacedBy. A same-block change is a right click.
//! - `run` from `Sim::advance`: one `ServerLevel.tick` per game tick: scheduled block ticks, block events (pistons), block entities (moving
//!   pistons). The clock is `Sim.tick`; an outside change happens between two ticks, as a player's packet does.
//! The server provides `Rs.container_signal` (comparator reading of a container, block-entity inventories live elsewhere) and drains
//! `Rs.out` (blocks destroyed with drops, droppers / dispensers firing); it calls `use_block` on a right click of a redstone component and
//! `container_changed` when an inventory changes.
//!
//! Bounds (so nothing loops for ever): one chain of neighbour / shape updates stops after MAX_CHAIN updates (vanilla
//! max-chained-neighbor-updates, 1,000,000), shape updates recurse at most 512 deep (Level.setBlock recursionLeft), one game tick runs at most
//! MAX_TICKS scheduled ticks (ServerLevel.tick, 65,536) and MAX_EVENTS block events (vanilla: none); anything cut is counted in `Rs.skipped`.
//!
//! Simplified (documented, not modelled): slime / honey (sticky blocks are pushed as normal blocks), entities moved by pistons, item
//! frames under comparators, doors / trapdoors / rails / lamps' neighbours other than lamps and note blocks, waterlogging, the world
//! border. Support (`isFaceSturdy`, `canSupportCenter`) is read from the state's collision boxes; push reactions and redstone conductors
//! from block names (the tables carry neither).
use crate::data::{Data, Kind, NO_SHAPE};
use crate::sim::{Sim, FACES};
use crate::tile::{HEIGHT, MINY};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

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

/// What the server must act on: a block destroyed with its drops (Block.dropResources), a dropper / dispenser firing (DispenserBlock.dispenseFrom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect { Drop(P, u16), Fire(P) }

/// PistonMovingBlockEntity.
#[derive(Clone, Copy, Debug)]
pub struct Mover { pub pos: P, pub moved: u16, pub dir: usize, pub extending: bool, pub source: bool, pub progress: f32, progress_o: f32, last_ticked: i64, dead: bool }

/// One entry of CollectingNeighborUpdater's stack: MultiNeighborUpdate, SimpleNeighborUpdate, ShapeUpdate.
#[derive(Clone, Copy)]
enum Upd { Multi { at: P, skip: Option<usize>, idx: usize }, Simple { at: P }, Shape { dir: usize, state: u16, at: P, from: P, flags: u32, rec: i32 } }

pub struct Rs {
    /// The game time of the tick being run (between ticks: the last one run).
    pub time: i64,
    pending: BinaryHeap<Reverse<(i64, i8, u64, P, u16)>>, pending_set: HashSet<(P, u16)>,
    now: VecDeque<(P, u16)>, now_set: HashSet<(P, u16)>, seq: u64,
    events: VecDeque<(P, u16, u8, u8)>,
    movers: Vec<Mover>,
    /// ComparatorBlockEntity.output.
    output: HashMap<P, i32>,
    /// RedstoneTorchBlock.RECENT_TOGGLES.
    toggles: VecDeque<(P, i64)>,
    stack: Vec<Upd>, added: Vec<Upd>, count: usize,
    /// RedStoneWireBlock.shouldSignal == false (while a wire computes its own strength).
    no_wire: bool, inner: bool, handling: bool,
    /// The analog output of the container at a cell (AbstractContainerMenu.getRedstoneSignalFromBlockEntity); None = 0.
    pub container_signal: Option<Box<dyn Fn(P) -> i32>>,
    pub out: Vec<Effect>,
    pub skipped: u64,
}
impl Default for Rs {
    fn default() -> Rs {
        Rs { time: 0, pending: BinaryHeap::new(), pending_set: HashSet::new(), now: VecDeque::new(), now_set: HashSet::new(), seq: 0, events: VecDeque::new(), movers: vec![],
            output: HashMap::new(), toggles: VecDeque::new(), stack: vec![], added: vec![], count: 0, no_wire: false, inner: false, handling: false, container_signal: None, out: vec![], skipped: 0 }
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
fn get(s: &Sim, p: P) -> u16 { s.blk(p[0], p[1], p[2]).unwrap_or(s.d.air) }
fn nm(d: &Data, id: u16) -> &str { &d.block(id).name }
/// Property k of state id, decoded from the state id (Block.props holds only what the movement reads).
fn pr<'a>(d: &'a Data, id: u16, k: &str) -> &'a str {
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
fn with(d: &Data, id: u16, k: &str, v: &str) -> u16 {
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
fn state(d: &Data, name: &str, kv: &[(&str, &str)]) -> u16 { kv.iter().fold(d.bid(name), |id, (k, v)| with(d, id, k, v)) }
fn boxes(d: &Data, id: u16) -> &[[f64; 6]] {
    const FULL: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    let b = d.block(id);
    if b.coll != NO_SHAPE { d.shapes.get(b.coll as usize).map_or(&[], |v| v.as_slice()) } else if b.kind == Kind::Solid { &FULL } else { &[] }
}
/// BlockState.isFaceSturdy(face, FULL): a collision box on the face's plane that covers the whole face (`centre`: canSupportCenter, the 2x2 middle).
fn sturdy(d: &Data, id: u16, face: usize, centre: bool) -> bool {
    let (ax, hi) = match face { DOWN => (1, false), UP => (1, true), NORTH => (2, false), SOUTH => (2, true), WEST => (0, false), _ => (0, true) };
    let (lo, up) = if centre { (0.4375, 0.5625) } else { (0.0, 1.0) };
    boxes(d, id).iter().any(|b| (if hi { b[ax + 3] >= 1.0 - 1e-6 } else { b[ax] <= 1e-6 }) && (0..3).filter(|&a| a != ax).all(|a| b[a] <= lo + 1e-6 && b[a + 3] >= up - 1e-6))
}
/// BlockState.isRedstoneConductor: a full collision cube, except the blocks registered with isRedstoneConductor(never) (Blocks.java).
fn conductor(d: &Data, id: u16) -> bool {
    let n = nm(d, id);
    if matches!(n, "soul_sand" | "mud") { return true; }
    d.block(id).kind == Kind::Solid && !matches!(n, "piston" | "sticky_piston" | "observer" | "redstone_block" | "glass" | "tinted_glass" | "slime_block" | "barrier" | "spawner")
        && !n.ends_with("_stained_glass") && !n.ends_with("_leaves")
}
/// BlockState.hasAnalogOutputSignal (the containers a comparator reads).
fn analog(d: &Data, id: u16) -> bool {
    let n = nm(d, id);
    matches!(n, "chest" | "trapped_chest" | "barrel" | "hopper" | "dropper" | "dispenser" | "furnace" | "blast_furnace" | "smoker" | "brewing_stand" | "shulker_box") || n.ends_with("_shulker_box")
}
fn has_block_entity(n: &str) -> bool {
    matches!(n, "chest" | "trapped_chest" | "ender_chest" | "barrel" | "hopper" | "dropper" | "dispenser" | "furnace" | "blast_furnace" | "smoker" | "beacon" | "brewing_stand"
        | "jukebox" | "lectern" | "spawner" | "enchanting_table" | "daylight_detector" | "campfire" | "soul_campfire" | "beehive" | "bee_nest" | "sculk_sensor"
        | "calibrated_sculk_sensor" | "sculk_catalyst" | "sculk_shrieker" | "chiseled_bookshelf" | "crafter" | "trial_spawner" | "vault" | "conduit")
        || n.ends_with("_sign") || n.ends_with("_banner")
}
#[derive(PartialEq, Clone, Copy)]
enum Push { Normal, Destroy, Block, PushOnly }
/// BlockState.getPistonPushReaction (Blocks.java pushReaction), with a block entity counting as BLOCK (PistonBaseBlock.isPushable).
fn reaction(d: &Data, id: u16) -> Push {
    let b = d.block(id); let n = b.name.as_str();
    if matches!(n, "piston_head" | "moving_piston" | "obsidian" | "crying_obsidian" | "respawn_anchor" | "reinforced_deepslate") || b.hard < 0.0 { return Push::Block; }
    if n.ends_with("_glazed_terracotta") { return Push::PushOnly; }
    let destroy = matches!(n, "redstone_wire" | "redstone_torch" | "redstone_wall_torch" | "torch" | "wall_torch" | "soul_torch" | "soul_wall_torch" | "repeater" | "comparator"
        | "lever" | "ladder" | "cobweb" | "vine" | "glow_lichen" | "snow" | "fire" | "soul_fire" | "water" | "lava" | "bubble_column" | "tripwire" | "tripwire_hook" | "cake"
        | "dragon_egg" | "cocoa" | "pumpkin" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "lantern" | "soul_lantern" | "sea_pickle" | "turtle_egg" | "sniffer_egg"
        | "lily_pad" | "bamboo" | "cactus" | "sugar_cane" | "chorus_plant" | "chorus_flower" | "decorated_pot" | "bell" | "flower_pot" | "pointed_dripstone" | "big_dripleaf"
        | "small_dripleaf" | "spore_blossom" | "hanging_roots" | "frogspawn" | "shulker_box" | "candle" | "amethyst_cluster" | "sweet_berry_bush" | "suspicious_sand" | "suspicious_gravel")
        || ["_button", "_pressure_plate", "_carpet", "_leaves", "_bed", "_door", "_sapling", "_head", "_skull", "_candle", "_shulker_box", "_bud", "_coral", "_coral_fan"].iter().any(|s| n.ends_with(s))
        || n.starts_with("potted_");
    if destroy { return Push::Destroy; }
    if has_block_entity(n) { return Push::Block; }
    // no collision and no rail: plants, grass, flowers (their pushReaction(DESTROY)); fluids
    if matches!(b.kind, Kind::Air | Kind::Liquid) && !n.contains("rail") { return Push::Destroy; }
    Push::Normal
}

// ---- scheduled ticks (LevelTicks), block events, the neighbour updater ----
fn schedule(s: &mut Sim, p: P, id: u16, delay: i64, prio: i8) {
    let t = ty(&s.d, id);
    if !s.rs.pending_set.insert((p, t)) { return; }                // LevelChunkTicks.schedule: one per position and block
    s.rs.seq += 1;
    let at = s.rs.time + delay;
    s.rs.pending.push(Reverse((at, prio, s.rs.seq, p, t)));
}
fn has_scheduled(s: &Sim, p: P, id: u16) -> bool { s.rs.pending_set.contains(&(p, ty(&s.d, id))) }
fn will_tick(s: &Sim, p: P, id: u16) -> bool { s.rs.now_set.contains(&(p, ty(&s.d, id))) }
/// Level.blockEvent: the events are a linked set (an equal event already queued is dropped).
fn block_event(s: &mut Sim, p: P, id: u16, a: u8, b: u8) { let e = (p, ty(&s.d, id), a, b); if !s.rs.events.contains(&e) { s.rs.events.push_back(e); } }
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
        Upd::Multi { at, skip, idx } => {                                    // MultiNeighborUpdate.runNext
            let q = off(*at, UPDATE_ORDER[*idx]);
            *idx += 1;
            if *idx < 6 && Some(UPDATE_ORDER[*idx]) == *skip { *idx += 1; }
            let more = *idx < 6;
            neighbor_changed(s, q);
            more
        }
        Upd::Simple { at } => { neighbor_changed(s, *at); false }
        Upd::Shape { dir, state, at, from, flags, rec } => {                 // NeighborUpdater.executeShapeUpdate
            let cur = get(s, *at);
            let n = update_shape(s, *at, cur, *dir, *state, *from);
            update_or_destroy(s, cur, n, *at, *flags, *rec);
            false
        }
    }
}
fn update_neighbors_at(s: &mut Sim, p: P) { add(s, Upd::Multi { at: p, skip: None, idx: 0 }); }
fn update_neighbors_except(s: &mut Sim, p: P, skip: usize) { add(s, Upd::Multi { at: p, skip: Some(skip), idx: if UPDATE_ORDER[0] == skip { 1 } else { 0 } }); }
fn notify(s: &mut Sim, p: P) { add(s, Upd::Simple { at: p }); }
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
/// Level.updateNeighbourForOutputSignal: the comparators beside a container, or behind a conductor beside it.
fn output_update(s: &mut Sim, p: P) {
    let d = s.d.clone();
    for dir in HORIZ {
        let q = off(p, dir);
        if s.blk(q[0], q[1], q[2]).is_none() { continue; }
        let qs = get(s, q);
        if nm(&d, qs) == "comparator" { notify(s, q); } else if conductor(&d, qs) { let q2 = off(q, dir); if nm(&d, get(s, q2)) == "comparator" { notify(s, q2); } }
    }
}
/// The world write; the simulator's journal sees it, the hook does not.
fn put(s: &mut Sim, p: P, b: u16) { let was = s.rs.inner; s.rs.inner = true; s.set(p[0], p[1], p[2], b); s.rs.inner = was; }
/// Level.setBlock(pos, state, flags, recursionLeft) after the chunk's onRemove / onPlace.
fn set_block(s: &mut Sim, p: P, new: u16, flags: u32, rec: i32) -> bool {
    let old = match s.blk(p[0], p[1], p[2]) { Some(b) => b, None => return false };
    if old == new { return false; }
    put(s, p, new);
    after_set(s, p, old, new, flags, rec);
    true
}
fn after_set(s: &mut Sim, p: P, old: u16, new: u16, flags: u32, rec: i32) {
    let moving = flags & MOVED != 0;
    on_remove(s, p, old, new, moving);                                     // LevelChunk.setBlockState
    on_place(s, p, new, old, moving);
    if flags & NEIGHBORS != 0 { update_neighbors_at(s, p); if analog(&s.d, new) { output_update(s, p); } }
    if flags & KNOWN_SHAPE == 0 && rec > 0 {
        let f = flags & !(NEIGHBORS | NO_DROPS);
        indirect_shapes(s, old, p, f, rec - 1); neighbour_shapes(s, new, p, f, rec - 1); indirect_shapes(s, new, p, f, rec - 1);
    }
}
/// Block.updateOrDestroy.
fn update_or_destroy(s: &mut Sim, old: u16, new: u16, p: P, flags: u32, rec: i32) {
    if new == old { return; }
    if air(&s.d, new) { destroy_block(s, p, flags & NO_DROPS == 0, rec); } else { set_block(s, p, new, flags & !NO_DROPS, rec); }
}
/// Level.destroyBlock.
fn destroy_block(s: &mut Sim, p: P, drop: bool, rec: i32) {
    let st = get(s, p);
    if air(&s.d, st) { return; }
    if drop { s.rs.out.push(Effect::Drop(p, st)); }
    set_block(s, p, s.d.air, 3, rec);
}
fn remove_block(s: &mut Sim, p: P, moving: bool) { set_block(s, p, s.d.air, 3 | if moving { MOVED } else { 0 }, REC); }
/// Block.updateFromNeighbourShapes.
fn from_neighbour_shapes(s: &mut Sim, mut st: u16, p: P) -> u16 { for dir in SHAPE_ORDER { let q = off(p, dir); let qs = get(s, q); st = update_shape(s, p, st, dir, qs, q); } st }

// ---- signals (SignalGetter, each block's getSignal / getDirectSignal) ----
fn is_source(s: &Sim, id: u16) -> bool {
    let n = nm(&s.d, id);
    matches!(n, "redstone_block" | "redstone_torch" | "redstone_wall_torch" | "repeater" | "comparator" | "observer" | "lever") || button(n) || (n == "redstone_wire" && !s.rs.no_wire)
}
/// Level.getSignal(pos, dir): what the block at q gives toward -dir, plus the strong power a conductor holds.
fn signal(s: &Sim, q: P, dir: usize) -> i32 {
    let st = get(s, q);
    let i = block_signal(s, q, st, dir);
    if conductor(&s.d, st) { i.max(direct_to(s, q)) } else { i }
}
fn has_signal(s: &Sim, q: P, dir: usize) -> bool { signal(s, q, dir) > 0 }
/// SignalGetter.getDirectSignalTo.
fn direct_to(s: &Sim, q: P) -> i32 { let mut m = 0; for d in ALL { let r = off(q, d); m = m.max(block_direct(s, r, get(s, r), d)); if m >= 15 { break; } } m }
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
        _ => 0,
    }
}
fn block_direct(s: &Sim, q: P, st: u16, dir: usize) -> i32 {
    let d = &s.d;
    match nm(d, st) {
        "redstone_wire" | "repeater" | "comparator" | "observer" => block_signal(s, q, st, dir),
        "redstone_torch" | "redstone_wall_torch" => if dir == DOWN { block_signal(s, q, st, dir) } else { 0 },
        n if n == "lever" || button(n) => if on(d, st, "powered") && attached_dir(d, st) == dir { 15 } else { 0 },
        _ => 0,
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
fn can_survive_on(d: &Data, below: u16) -> bool { sturdy(d, below, UP, false) || nm(d, below) == "hopper" }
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
    for q in java_order(&ps) { update_neighbors_at(s, q); }
}
/// RedStoneWireBlock.updateNeighborsOfNeighboringWires / checkCornerChangeAt.
fn wire_corners(s: &mut Sim, p: P) {
    let d = s.d.clone();
    let corner = |s: &mut Sim, q: P| if nm(&d, get(s, q)) == "redstone_wire" { update_neighbors_at(s, q); for dir in ALL { update_neighbors_at(s, off(q, dir)); } };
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
        let read = |c: P| s.rs.container_signal.as_ref().map_or(0, |f| f(c).clamp(0, 15));
        if analog(d, qs) { i = read(q); } else if i < 15 && conductor(d, qs) { let q2 = off(q, f); if analog(d, get(s, q2)) { i = read(q2); } }
    }
    i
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
fn front_update(s: &mut Sim, p: P, st: u16) { let f = facing(&s.d, st); let q = off(p, opp(f)); notify(s, q); update_neighbors_except(s, q, f); }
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
fn attached_update(s: &mut Sim, p: P, st: u16) { update_neighbors_at(s, p); let a = opp(attached_dir(&s.d, st)); update_neighbors_at(s, off(p, a)); }
fn button_ticks(n: &str) -> i64 { if n == "stone_button" || n == "polished_blackstone_button" { 20 } else { 30 } }

// ---- pistons (PistonBaseBlock, PistonStructureResolver, PistonMovingBlockEntity) ----
/// PistonBaseBlock.getNeighborSignal: any side but the front, and quasi-connectivity: the neighbours of the cell above.
fn piston_powered(s: &Sim, p: P, f: usize) -> bool {
    if ALL.iter().any(|&d| d != f && has_signal(s, off(p, d), d)) || has_signal(s, p, DOWN) { return true; }
    let a = off(p, UP);
    ALL.iter().any(|&d| d != DOWN && has_signal(s, off(a, d), d))
}
fn mover_at(s: &Sim, p: P) -> Option<usize> { s.rs.movers.iter().position(|m| !m.dead && m.pos == p) }
/// The moving piston at a cell (the block entity the client is sent): moved state, piston facing, extending, progress.
#[allow(dead_code)]
pub fn moving(s: &Sim, p: P) -> Option<Mover> { mover_at(s, p).map(|i| s.rs.movers[i]) }
fn add_mover(s: &mut Sim, pos: P, moved: u16, dir: usize, extending: bool, source: bool) {
    if let Some(i) = mover_at(s, pos) { s.rs.movers[i].dead = true; }
    s.rs.movers.push(Mover { pos, moved, dir, extending, source, progress: 0.0, progress_o: 0.0, last_ticked: 0, dead: false });
}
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
            if let Some(i) = mover_at(s, b2) { let m = s.rs.movers[i]; if m.extending && (m.progress_o < 0.5 || s.rs.time == m.last_ticked || s.rs.handling) { id = 2; } }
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
    if piston(n) { return !on(d, st, "extended"); }
    match reaction(d, st) { Push::Block => false, Push::Destroy => allow_destroy, Push::PushOnly => mv == piston_facing, Push::Normal => true }
}
/// PistonStructureResolver.resolve (no slime or honey): the line of blocks that moves and the ones it destroys, or None.
fn resolve(s: &Sim, p: P, f: usize, extending: bool) -> Option<(Vec<P>, Vec<P>)> {
    let (mv, start) = if extending { (f, off(p, f)) } else { (opp(f), off_n(p, f, 2)) };
    let (mut push, mut destroy) = (vec![], vec![]);
    let st = get(s, start);
    if !pushable(s, st, start, mv, false, f) {
        return if extending && reaction(&s.d, st) == Push::Destroy { destroy.push(start); Some((push, destroy)) } else { None };
    }
    // addBlockLine(startPos, pushDirection)
    if air(&s.d, st) || start == p { return Some((push, destroy)); }
    push.push(start);
    for j in 1.. {
        let q = off_n(start, mv, j);
        let qs = get(s, q);
        if air(&s.d, qs) { break; }
        if !pushable(s, qs, q, mv, true, mv) || q == p { return None; }
        if reaction(&s.d, qs) == Push::Destroy { destroy.push(q); break; }
        if push.len() >= 12 { return None; }
        push.push(q);
    }
    Some((push, destroy))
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
    for (k, &q) in destroy.iter().rev().enumerate() { indirect_shapes(s, gone[k], q, 2, REC); update_neighbors_at(s, q); }
    for &q in push.iter().rev() { update_neighbors_at(s, q); }
    if extending { update_neighbors_at(s, head_at); }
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
        return true;
    }
    let front = off(p, f);
    if let Some(i) = mover_at(s, front) { final_tick(s, i); }
    let mp = moving_state(&d, f, sticky);
    set_block(s, p, mp, 20, REC);
    let base = with(&d, d.bid(nm(&d, st)), "facing", DIR[(param & 7).min(5) as usize]);
    add_mover(s, p, base, f, false, true);
    update_neighbors_at(s, p);
    neighbour_shapes(s, mp, p, 2, REC);
    if !sticky { remove_block(s, front, false); return true; }
    let b2 = off_n(p, f, 2); let s2 = get(s, b2);
    if nm(&d, s2) == "moving_piston" {
        if let Some(i) = mover_at(s, b2) { if s.rs.movers[i].dir == f && s.rs.movers[i].extending { final_tick(s, i); return true; } }
    }
    let pull = id == 1 && !air(&d, s2) && pushable(s, s2, b2, opp(f), false, f) && (reaction(&d, s2) == Push::Normal || piston(nm(&d, s2)));
    if pull { move_blocks(s, p, f, false, sticky); } else { remove_block(s, front, false); }
    true
}
/// PistonMovingBlockEntity.finalTick: the move ends now (a retract cuts an extension short).
fn final_tick(s: &mut Sim, i: usize) {
    let m = s.rs.movers[i];
    if m.dead || m.progress_o >= 1.0 { return; }
    s.rs.movers[i].dead = true;
    if nm(&s.d, get(s, m.pos)) != "moving_piston" { return; }
    let st = if m.source { s.d.air } else { from_neighbour_shapes(s, m.moved, m.pos) };
    set_block(s, m.pos, st, 3, REC);
    notify(s, m.pos);
}
/// PistonMovingBlockEntity.tick: progress 0 -> 0.5 -> 1, then the moved block is placed (the third tick after the event).
fn mover_tick(s: &mut Sim, i: usize) {
    let t = s.rs.time;
    let m = &mut s.rs.movers[i];
    if m.dead { return; }
    m.last_ticked = t;
    m.progress_o = m.progress;
    if m.progress_o < 1.0 { m.progress = (m.progress + 0.5).min(1.0); return; }
    m.dead = true;
    let (p, moved) = (m.pos, m.moved);
    if nm(&s.d, get(s, p)) != "moving_piston" { return; }
    let st = from_neighbour_shapes(s, moved, p);
    if air(&s.d, st) { set_block(s, p, moved, 84, REC); update_or_destroy(s, moved, st, p, 3, REC); }
    else { set_block(s, p, st, 67, REC); notify(s, p); }
}

// ---- per-block behaviour ----
/// Block.neighborChanged of the block at p.
fn neighbor_changed(s: &mut Sim, p: P) {
    let d = s.d.clone();
    let st = get(s, p);
    match nm(&d, st) {
        "redstone_wire" => if can_survive_on(&d, get(s, off(p, DOWN))) { wire_update(s, p, st) } else { s.rs.out.push(Effect::Drop(p, st)); remove_block(s, p, false); },
        "redstone_torch" | "redstone_wall_torch" => if on(&d, st, "lit") == torch_powered(s, p, st) && !will_tick(s, p, st) { schedule(s, p, st, 2, NORMAL); },
        "repeater" | "comparator" => {
            if sturdy(&d, get(s, off(p, DOWN)), UP, false) { diode_check(s, p, st); }
            else { s.rs.out.push(Effect::Drop(p, st)); remove_block(s, p, false); for dir in ALL { update_neighbors_at(s, off(p, dir)); } }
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
        "note_block" => { let pw = has_neighbor_signal(s, p); if pw != on(&d, st, "powered") { set_block(s, p, with(&d, st, "powered", tf(pw)), 3, REC); } }
        _ => {}
    }
}
/// BlockBehaviour.updateShape of the block at p (state st) for a change of its neighbour in `dir` (now nst at np).
fn update_shape(s: &mut Sim, p: P, st: u16, dir: usize, nst: u16, _np: P) -> u16 {
    let d = s.d.clone();
    let n = nm(&d, st);
    match n {
        "redstone_wire" => wire_shape(s, p, st, dir, nst),
        "observer" => { if facing(&d, st) == dir && !on(&d, st, "powered") { observer_start(s, p, st); } st }
        "piston_head" => {                                                                                       // PistonHeadBlock.canSurvive
            if dir != opp(facing(&d, st)) { return st; }
            let b = get(s, off(p, dir)); let bn = nm(&d, b);
            let base = if pr(&d, st, "type") == "sticky" { "sticky_piston" } else { "piston" };
            let fits = (bn == base && on(&d, b, "extended") && facing(&d, b) == facing(&d, st)) || (bn == "moving_piston" && facing(&d, b) == facing(&d, st));
            if fits { st } else { d.air }
        }
        "redstone_torch" => if dir == DOWN && !sturdy(&d, nst, UP, true) { d.air } else { st },
        "redstone_wall_torch" => if dir == opp(facing(&d, st)) && !sturdy(&d, nst, facing(&d, st), false) { d.air } else { st },
        "repeater" | "comparator" => {
            if dir == DOWN { return if sturdy(&d, nst, UP, false) { st } else { d.air }; }
            if n == "repeater" && dir >= NORTH && (dir >> 1) != (facing(&d, st) >> 1) { return with(&d, st, "locked", tf(repeater_locked(s, p, st))); }
            st
        }
        _ if n == "lever" || button(n) => { let a = attached_dir(&d, st); if dir == opp(a) && !sturdy(&d, nst, a, false) { d.air } else { st } }
        _ => st,
    }
}
/// onPlace of the new block.
fn on_place(s: &mut Sim, p: P, st: u16, old: u16, moving: bool) {
    let d = s.d.clone();
    let (n, same) = (nm(&d, st), nm(&d, st) == nm(&d, old));
    match n {
        "redstone_wire" => if !same { wire_update(s, p, st); for v in [UP, DOWN] { update_neighbors_at(s, off(p, v)); } wire_corners(s, p); },
        "redstone_torch" | "redstone_wall_torch" => for dir in ALL { update_neighbors_at(s, off(p, dir)); },
        "repeater" | "comparator" => { if n == "comparator" && !same { s.rs.output.insert(p, 0); } front_update(s, p, st); }
        "piston" | "sticky_piston" => if !same && mover_at(s, p).is_none() { check_extend(s, p, st); },
        "observer" => if !same && on(&d, st, "powered") && !has_scheduled(s, p, st) { let u = with(&d, st, "powered", "false"); set_block(s, p, u, 18, REC); front_update(s, p, u); },
        "hopper" => if !same { neighbor_changed(s, p); },
        _ => {}
    }
    let _ = moving;
}
/// onRemove of the old block.
fn on_remove(s: &mut Sim, p: P, st: u16, new: u16, moving: bool) {
    let d = s.d.clone();
    let (n, same) = (nm(&d, st), nm(&d, st) == nm(&d, new));
    match n {
        "redstone_wire" => if !moving && !same { for dir in ALL { update_neighbors_at(s, off(p, dir)); } wire_update(s, p, st); wire_corners(s, p); },
        "redstone_torch" | "redstone_wall_torch" => if !moving { for dir in ALL { update_neighbors_at(s, off(p, dir)); } },
        "repeater" | "comparator" => if !moving && !same { if n == "comparator" { s.rs.output.remove(&p); } front_update(s, p, st); },
        "observer" => if !same && on(&d, st, "powered") && has_scheduled(s, p, st) { front_update(s, p, with(&d, st, "powered", "false")); },
        "moving_piston" => if !same { if let Some(i) = mover_at(s, p) { s.rs.movers[i].dead = true; } },
        "piston_head" => if !same {                                                                                       // PistonHeadBlock.onRemove: the base goes too
            let b = off(p, opp(facing(&d, st))); let bs = get(s, b);
            let base = if pr(&d, st, "type") == "sticky" { "sticky_piston" } else { "piston" };
            if nm(&d, bs) == base && on(&d, bs, "extended") && facing(&d, bs) == facing(&d, st) { destroy_block(s, b, true, REC); }
        },
        _ if n == "lever" || button(n) => if !moving && !same && on(&d, st, "powered") { attached_update(s, p, st); },
        _ => {}
    }
}
/// getStateForPlacement where it reads the world, applied to whatever state the placer wrote.
fn placement_state(s: &Sim, p: P, st: u16) -> u16 {
    let d = &s.d;
    match nm(d, st) {
        "redstone_wire" => connection_state(s, cross(d), p),
        "repeater" => { let u = with(d, st, "powered", "false"); with(d, u, "locked", tf(repeater_locked(s, p, u))) }
        "comparator" | "observer" | "note_block" => with(d, st, "powered", "false"),
        "redstone_torch" | "redstone_wall_torch" => with(d, st, "lit", "true"),
        "piston" | "sticky_piston" => with(d, st, "extended", "false"),
        "hopper" => with(d, st, "enabled", "true"),
        "dropper" | "dispenser" => with(d, st, "triggered", "false"),
        "redstone_lamp" => with(d, st, "lit", tf(has_neighbor_signal(s, p))),
        _ => st,
    }
}
/// Block.tick of a scheduled tick.
fn tick_block(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    match nm(&d, st) {
        "redstone_torch" | "redstone_wall_torch" => torch_tick(s, p, st),
        "repeater" => repeater_tick(s, p, st),
        "comparator" => comparator_refresh(s, p, st),
        "observer" => observer_tick(s, p, st),
        "dropper" | "dispenser" => s.rs.out.push(Effect::Fire(p)),
        "redstone_lamp" => if on(&d, st, "lit") && !has_neighbor_signal(s, p) { set_block(s, p, with(&d, st, "lit", "false"), 2, REC); },
        n if button(n) => if on(&d, st, "powered") { let u = with(&d, st, "powered", "false"); set_block(s, p, u, 3, REC); attached_update(s, p, u); },
        _ => {}
    }
}

// ---- the hooks ----
/// Sim::set from outside: Level.setBlock(pos, state, 3) of a player (getStateForPlacement where it reads the world, setPlacedBy). A change
/// of the same block (a lever pulled, a comparator's mode) is the right click's update.
pub fn on_set(s: &mut Sim, p: P, old: u16, new: u16) {
    if s.rs.inner || old == new { return; }
    s.rs.time = s.rs.time.max(s.tick);
    s.rs.inner = true;
    let d = s.d.clone();
    let placed = nm(&d, old) != nm(&d, new) && !air(&d, new);
    let mut new = new;
    if placed { let f = placement_state(s, p, new); if f != new { put(s, p, f); new = f; } }
    after_set(s, p, old, new, 3, REC);
    let n = nm(&d, new);
    if placed {
        if piston(n) { check_extend(s, p, new); }                                                           // PistonBaseBlock.setPlacedBy
        if diode(n) && diode_on(s, p, new) { schedule(s, p, new, 1, NORMAL); }                             // DiodeBlock.setPlacedBy
    } else if nm(&d, old) == n {
        if n == "lever" { let a = opp(attached_dir(&d, new)); update_neighbors_at(s, off(p, a)); }
        if button(n) && on(&d, new, "powered") { let a = opp(attached_dir(&d, new)); update_neighbors_at(s, off(p, a)); schedule(s, p, new, button_ticks(n), NORMAL); }
        if n == "comparator" && pr(&d, old, "mode") != pr(&d, new, "mode") { comparator_refresh(s, p, new); }
    }
    s.rs.inner = false;
}
/// A right click on a redstone component (LeverBlock.pull, ButtonBlock.press, RepeaterBlock / ComparatorBlock.useWithoutItem). False: not one.
#[allow(dead_code)]
pub fn use_block(s: &mut Sim, p: P) -> bool {
    let d = s.d.clone();
    let st = get(s, p); let n = nm(&d, st);
    s.rs.time = s.rs.time.max(s.tick);
    s.rs.inner = true;
    let done = match n {
        "lever" => { let u = with(&d, st, "powered", tf(!on(&d, st, "powered"))); set_block(s, p, u, 3, REC); attached_update(s, p, u); true }
        "repeater" => { let k = pr(&d, st, "delay").parse::<usize>().unwrap_or(1) % 4 + 1; set_block(s, p, with(&d, st, "delay", POW[k]), 3, REC); true }
        "comparator" => { let u = with(&d, st, "mode", if pr(&d, st, "mode") == "compare" { "subtract" } else { "compare" }); set_block(s, p, u, 2, REC); comparator_refresh(s, p, u); true }
        _ if button(n) => { if !on(&d, st, "powered") { let u = with(&d, st, "powered", "true"); set_block(s, p, u, 3, REC); attached_update(s, p, u); schedule(s, p, u, button_ticks(n), NORMAL); } true }
        _ => false,
    };
    s.rs.inner = false;
    done
}
/// A container's contents changed (the server's inventory module): its comparators re-read it.
#[allow(dead_code)]
pub fn container_changed(s: &mut Sim, p: P) { s.rs.time = s.rs.time.max(s.tick); s.rs.inner = true; output_update(s, p); s.rs.inner = false; }
/// Sim::advance: the next `ticks` game ticks (stretches with nothing scheduled are skipped). The redstone clock runs every tick it is asked
/// for, also when `advance` stops early on the bot's death (the server's clock does not stop).
pub fn run(s: &mut Sim, ticks: i64) {
    let mut t = s.rs.time.max(s.tick);
    let end = t + ticks.max(0);
    s.rs.inner = true;
    while t < end {
        if s.rs.events.is_empty() && s.rs.movers.is_empty() {
            match s.rs.pending.peek() { None => break, Some(Reverse(top)) => if top.0 > t + 1 { t = (top.0 - 1).min(end); if t >= end { break; } } }
        }
        t += 1;
        s.rs.time = t;
        step(s);
    }
    s.rs.time = end;
    s.rs.inner = false;
}
/// ServerLevel.tick, the parts that are redstone: block ticks, block events, block entities.
fn step(s: &mut Sim) {
    let t = s.rs.time;
    // LevelTicks.tick: collect what is due, ordered by (time, priority, insertion), then run it
    s.rs.handling = true;
    while let Some(Reverse(top)) = s.rs.pending.peek() {
        if top.0 > t || s.rs.now.len() >= MAX_TICKS { break; }
        let Reverse((_, _, _, p, ty)) = s.rs.pending.pop().unwrap_or(Reverse((0, 0, 0, [0; 3], 0)));
        s.rs.pending_set.remove(&(p, ty));
        s.rs.now.push_back((p, ty)); s.rs.now_set.insert((p, ty));
    }
    while let Some((p, ty0)) = s.rs.now.pop_front() {
        s.rs.now_set.remove(&(p, ty0));
        let st = get(s, p);
        if ty(&s.d, st) == ty0 { tick_block(s, p, st); }
    }
    s.rs.handling = false;
    // ServerLevel.runBlockEvents
    let mut n = 0;
    while let Some((p, ty0, a, b)) = s.rs.events.pop_front() {
        n += 1;
        if n > MAX_EVENTS { s.rs.skipped += 1 + s.rs.events.len() as u64; s.rs.events.clear(); break; }
        let st = get(s, p);
        if ty(&s.d, st) == ty0 { trigger_event(s, p, st, a, b); }
    }
    // Level.tickBlockEntities: the moving pistons there were when the phase began, in the order they were made
    let len = s.rs.movers.len();
    for i in 0..len { mover_tick(s, i); }
    s.rs.movers.retain(|m| !m.dead);
}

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
        let tile = Rc::new(Tile { name: "flat".into(), site: [0; 3], cx0: -w, cz0: -w, w: n, h: n, chunks });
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
        assert_eq!((s.rs.skipped, s.rs.pending.len(), s.rs.movers.len(), s.rs.events.len()), (0, 0, 0, 0));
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
