//! The sculk catalyst and the sculk spreading of vanilla 1.21.1 (unit U15, docs/proposed/fabric-engine/unit-U15.md), on the level's random
//! (Sim.rt.random):
//!   SculkCatalystBlockEntity.CatalystListener (radius 8, DeliveryMode BY_DISTANCE: after the other listeners, nearest first):
//!     ENTITY_DIE of a LivingEntity whose experience was not consumed: getExperienceReward (the mob's base reward, its draws), addCursors at
//!     the death position + 0.5 up when shouldDropExperience and > 0, skipDropExperience (the death drops no orbs: xp.rs), bloom (BLOOM
//!     true, a scheduled tick of 8 that clears it, the bloom sound's pitch draw);
//!   SculkCatalystBlockEntity.serverTick -> SculkSpreader.updateCursors(spreadVeins = true): each ChargeCursor.update (updateDelay,
//!     SculkBehaviour.attemptSpreadVein / attemptUseCharge / onDischarged, getValidMovementPos over the 18 non-corner neighbours shuffled,
//!     isMovementUnobstructed, the facings of the new cell, decay and update delays), levelEvent 3006 of a spent cursor, merging (level
//!     spreader: same cell and <= 1000), levelEvent 3006 per cell with charge (log1p / 2.3 + 1 << 6 | the packed faces) in
//!     Object2IntOpenHashMap's iteration order; MAX_CURSORS 32, MAX_CHARGE 1000 per cursor;
//!   SculkSpreader.createLevelSpreader (#sculk_replaceable, growth cost 10, no-growth radius 4, decay 10, additional decay 5) and
//!     createWorldGenSpreader (#sculk_replaceable_world_gen, 50, 1, 5, 10; no merging, a cursor further than 15 horizontally dies);
//!   SculkBlock.attemptUseCharge (canPlaceGrowth: at most 2 sensors / shriekers in the 9 x 3 x 9 above; growth with nextInt(growthCost) <
//!     charge: a shrieker 1 in 11 (can_summon on world generation) else a sensor, waterlogged in water; getDecayPenalty);
//!   SculkVeinBlock: attemptPlaceSculk (the faces in Direction.allShuffled order onto #sculk_replaceable, then the vein spreader around the
//!     new sculk and the neighbouring veins discharged), attemptUseCharge, onDischarged (faces on sculk removed, an empty vein becomes air or
//!     water), regrow, hasSubstrateAccess; the vein spreader (MultifaceSpreader SAME_POSITION, SAME_PLANE, WRAP_AROUND) and the same-space
//!     spreader with SculkVeinSpreaderConfig.stateCanBeReplaced; MultifaceBlock.getStateForPlacement / isValidStateForPlacement / canAttachTo;
//!   SculkBehaviour.DEFAULT (the cursor on any other block).
//! Not modelled: Block.pushEntitiesUp when sculk replaces a block under an entity, the sounds (no draws on the level's random), the
//! particles, the advancement, the cursors in the block entity's saved data, SculkPatchFeature (the spreader's world generation side is
//! here; the world comes from region files).
use super::{Kind, Mob, Server};
use crate::redstone::{self as rs, Effect};
use crate::sim::Sim;
use std::collections::{BTreeMap, HashMap, HashSet};

type P = [i32; 3];

/// Direction.values(): DOWN, UP, NORTH, SOUTH, WEST, EAST (the ordinal is the index; the opposite is index ^ 1).
pub const DIRS: [P; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
const FACE: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
fn axis(d: usize) -> usize { d / 2 }
fn rel(p: P, d: usize) -> P { [p[0] + DIRS[d][0], p[1] + DIRS[d][1], p[2] + DIRS[d][2]] }
fn add(p: P, v: P) -> P { [p[0] + v[0], p[1] + v[1], p[2] + v[2]] }
fn at(s: &Sim, p: P) -> u16 { s.blk(p[0], p[1], p[2]).unwrap_or(s.d.air) }
fn nm(s: &Sim, st: u16) -> &str { s.d.block(st).name.as_str() }
fn manhattan(a: P, b: P) -> i32 { (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() }
/// Vec3i.distSqr.
fn dist_sqr(a: P, b: P) -> f64 { let d = [(a[0] - b[0]) as f64, (a[1] - b[1]) as f64, (a[2] - b[2]) as f64]; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] }

// ---- tags and block facts ----
/// BlockTags.SCULK_REPLACEABLE (1.21.1 data).
pub fn sculk_replaceable(n: &str) -> bool {
    matches!(n, "stone" | "granite" | "diorite" | "andesite" | "tuff" | "deepslate" | "dirt" | "grass_block" | "podzol" | "coarse_dirt" | "mycelium" | "rooted_dirt"
        | "moss_block" | "mud" | "muddy_mangrove_roots" | "crimson_nylium" | "warped_nylium" | "netherrack" | "basalt" | "blackstone" | "sand" | "red_sand" | "gravel"
        | "soul_sand" | "soul_soil" | "calcite" | "smooth_basalt" | "clay" | "dripstone_block" | "end_stone" | "red_sandstone" | "sandstone" | "terracotta")
        || n.ends_with("_terracotta") && !n.ends_with("glazed_terracotta")
}
/// BlockTags.SCULK_REPLACEABLE_WORLD_GEN.
pub fn sculk_replaceable_world_gen(n: &str) -> bool {
    sculk_replaceable(n) || matches!(n, "deepslate_bricks" | "deepslate_tiles" | "cobbled_deepslate" | "cracked_deepslate_bricks" | "cracked_deepslate_tiles" | "polished_deepslate")
}
fn is_air(n: &str) -> bool { matches!(n, "air" | "cave_air" | "void_air") }
/// The block's FluidState is water (a water block of any level, the water plants, bubble columns, a waterlogged block).
fn water_fluid(s: &Sim, st: u16) -> bool {
    matches!(nm(s, st), "water" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") || rs::pr(&s.d, st, "waterlogged") == "true"
}
fn lava_fluid(s: &Sim, st: u16) -> bool { nm(s, st) == "lava" }
fn fluid_empty(s: &Sim, st: u16) -> bool { !water_fluid(s, st) && !lava_fluid(s, st) }
/// FluidState.isSourceOfType(WATER).
fn water_source(s: &Sim, st: u16) -> bool {
    (nm(s, st) == "water" && rs::pr(&s.d, st, "level") == "0") || matches!(nm(s, st), "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") || rs::pr(&s.d, st, "waterlogged") == "true"
}
/// BlockState.isFaceSturdy(face, FULL).
fn sturdy(s: &Sim, st: u16, face: usize) -> bool { s.d.sturdy(st, face) }
/// MultifaceBlock.hasFace (a boolean face property set).
pub fn has_face(s: &Sim, st: u16, d: usize) -> bool { rs::pr(&s.d, st, FACE[d]) == "true" }
fn has_any_face(s: &Sim, st: u16) -> bool { (0..6).any(|d| has_face(s, st, d)) }
/// MultifaceBlock.availableFaces as a mask by ordinal (empty for a block that is not multiface).
fn available_faces(s: &Sim, st: u16) -> u8 { if !multiface(nm(s, st)) { return 0; } (0..6).filter(|&d| has_face(s, st, d)).fold(0, |m, d| m | 1 << d) }
fn multiface(n: &str) -> bool { matches!(n, "sculk_vein" | "glow_lichen") }
/// MultifaceBlock.canAttachTo: the face toward it full on the support (or collision) shape.
fn can_attach_to(s: &Sim, d: usize, st: u16) -> bool { sturdy(s, st, d ^ 1) }
fn sculk_behaviour(n: &str) -> bool { n == "sculk" || n == "sculk_vein" }
fn vein_default(s: &Sim) -> u16 { rs::state(&s.d, "sculk_vein", &[("down", "false"), ("up", "false"), ("north", "false"), ("south", "false"), ("west", "false"), ("east", "false"), ("waterlogged", "false")]) }
fn set_face(s: &Sim, st: u16, d: usize, v: bool) -> u16 { rs::with(&s.d, st, FACE[d], if v { "true" } else { "false" }) }
/// Direction.allShuffled (Util.shuffledCopy of values(): 5 draws).
fn all_shuffled(s: &mut Sim) -> [usize; 6] { let mut v = [0, 1, 2, 3, 4, 5]; crate::jrand::shuffle(&mut v, &mut s.rt.random); v }

// ---- MultifaceSpreader with SculkVeinSpreaderConfig ----
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpreadType { SamePosition, SamePlane, WrapAround }
pub const DEFAULT_SPREAD_ORDER: [SpreadType; 3] = [SpreadType::SamePosition, SpreadType::SamePlane, SpreadType::WrapAround];
pub const SAME_SPACE: [SpreadType; 1] = [SpreadType::SamePosition];
/// SpreadType.getSpreadPos(pos, direction, direction2) as called with (pos, toward, face).
fn spread_pos(t: SpreadType, p: P, toward: usize, face: usize) -> (P, usize) {
    match t { SpreadType::SamePosition => (p, toward), SpreadType::SamePlane => (rel(p, toward), face), SpreadType::WrapAround => (rel(rel(p, toward), face), toward ^ 1) }
}
/// SculkVeinSpreaderConfig.stateCanBeReplaced.
fn vein_state_can_be_replaced(s: &Sim, from: P, to: P, d: usize, st: u16) -> bool {
    if matches!(nm(s, at(s, rel(to, d))), "sculk" | "sculk_catalyst" | "moving_piston") { return false; }
    if manhattan(from, to) == 2 { let p3 = rel(from, d ^ 1); if sturdy(s, at(s, p3), d) { return false; } }
    if !fluid_empty(s, st) && !water_fluid(s, st) { return false; }
    if matches!(nm(s, st), "fire" | "soul_fire") { return false; }
    s.d.fact(st).replaceable || is_air(nm(s, st)) || nm(s, st) == "sculk_vein" || nm(s, st) == "water" && rs::pr(&s.d, st, "level") == "0"
}
/// MultifaceBlock.isValidStateForPlacement of the sculk vein.
fn valid_for_placement(s: &Sim, st: u16, p: P, d: usize) -> bool {
    if nm(s, st) == "sculk_vein" && has_face(s, st, d) { return false; }
    let q = rel(p, d);
    can_attach_to(s, d, at(s, q))
}
/// MultifaceBlock.getStateForPlacement(state, level, pos, face) of the sculk vein.
fn state_for_placement(s: &Sim, st: u16, p: P, d: usize) -> Option<u16> {
    if !valid_for_placement(s, st, p, d) { return None; }
    let base = if nm(s, st) == "sculk_vein" { st } else if water_source(s, st) { rs::with(&s.d, vein_default(s), "waterlogged", "true") } else { vein_default(s) };
    Some(set_face(s, base, d, true))
}
/// MultifaceSpreader.getSpreadFromFaceTowardDirection with canSpreadInto.
fn spread_from_face_toward(s: &Sim, types: &[SpreadType], st: u16, p: P, face: usize, toward: usize) -> Option<(P, usize)> {
    if axis(toward) == axis(face) { return None; }
    let other = nm(s, st) != "sculk_vein";
    if !(other || has_face(s, st, face) && !has_face(s, st, toward)) { return None; }
    for &t in types {
        let (q, f) = spread_pos(t, p, toward, face);
        let st2 = at(s, q);
        if vein_state_can_be_replaced(s, p, q, f, st2) && valid_for_placement(s, st2, q, f) { return Some((q, f)); }
    }
    None
}
/// MultifaceSpreader.spreadAll: per face it can spread from (Direction order), per direction toward, the placements made (setBlock flags 2).
pub fn spread_all(s: &mut Sim, types: &[SpreadType], st: u16, p: P, _worldgen: bool) -> i64 {
    let other = nm(s, st) != "sculk_vein";
    let mut n = 0;
    for face in 0..6 {
        if !(other || has_face(s, st, face)) { continue; }
        for toward in 0..6 {
            let Some((q, f)) = spread_from_face_toward(s, types, st, p, face, toward) else { continue };
            // spreadToFace -> SpreadConfig.placeBlock (the chunk's post-processing mark of world generation is not modelled)
            let cur = at(s, q);
            if let Some(ns) = state_for_placement(s, cur, q, f) { if rs::level_set(s, q, ns, 2) { n += 1; } }
        }
    }
    n
}

// ---- SculkVeinBlock ----
/// SculkVeinBlock.regrow.
fn regrow(s: &mut Sim, p: P, st: u16, faces: u8) -> bool {
    let mut ns = vein_default(s);
    let mut any = false;
    for d in 0..6 {
        if faces >> d & 1 == 0 { continue; }
        if can_attach_to(s, d, at(s, rel(p, d))) { ns = set_face(s, ns, d, true); any = true; }
    }
    if !any { return false; }
    if !fluid_empty(s, st) { ns = rs::with(&s.d, ns, "waterlogged", "true"); }
    rs::level_set(s, p, ns, 3);
    true
}
/// SculkVeinBlock.onDischarged.
fn vein_discharged(s: &mut Sim, st: u16, p: P) {
    if nm(s, st) != "sculk_vein" { return; }
    let mut st = st;
    for d in 0..6 { if has_face(s, st, d) && nm(s, at(s, rel(p, d))) == "sculk" { st = set_face(s, st, d, false); } }
    if !has_any_face(s, st) { let here = at(s, p); st = if fluid_empty(s, here) { s.d.air } else { s.d.bid("water") }; }
    rs::level_set(s, p, st, 3);
}
/// SculkVeinBlock.hasSubstrateAccess (the level's #sculk_replaceable).
fn has_substrate_access(s: &Sim, st: u16, p: P) -> bool {
    nm(s, st) == "sculk_vein" && (0..6).any(|d| has_face(s, st, d) && sculk_replaceable(nm(s, at(s, rel(p, d)))))
}
/// SculkVeinBlock.attemptPlaceSculk.
fn attempt_place_sculk(s: &mut Sim, sp: &Spreader, p: P) -> bool {
    let st = at(s, p);
    for d in all_shuffled(s) {
        if !has_face(s, st, d) { continue; }
        let q = rel(p, d);
        if !sp.replaceable(nm(s, at(s, q))) { continue; }
        let sculk = s.d.bid("sculk");
        rs::level_set(s, q, sculk, 3);
        spread_all(s, &DEFAULT_SPREAD_ORDER, sculk, q, sp.worldgen);
        for d3 in 0..6 {
            if d3 == d ^ 1 { continue; }
            let r = rel(q, d3);
            let st4 = at(s, r);
            if nm(s, st4) == "sculk_vein" { vein_discharged(s, st4, r); }
        }
        return true;
    }
    false
}

// ---- SculkBlock ----
/// SculkBlock.canPlaceGrowth.
fn can_place_growth(s: &Sim, p: P) -> bool {
    let up = at(s, [p[0], p[1] + 1, p[2]]);
    if !(is_air(nm(s, up)) || nm(s, up) == "water") { return false; }
    let mut i = 0;
    // BlockPos.betweenClosed(pos + (-4, 0, -4), pos + (4, 2, 4)): x fastest, then y, then z
    for z in -4..=4 { for y in 0..=2 { for x in -4..=4 {
        if matches!(nm(s, at(s, [p[0] + x, p[1] + y, p[2] + z])), "sculk_sensor" | "sculk_shrieker") { i += 1; }
        if i > 2 { return false; }
    } } }
    true
}
/// SculkBlock.getDecayPenalty.
fn decay_penalty(sp: &Spreader, p: P, c: P, i: i32) -> i32 {
    let j = sp.no_growth_radius();
    let f = ((dist_sqr(p, c).sqrt() as f32) - j as f32).powi(2);
    let k = (24 - j) * (24 - j);
    let g = (f / k as f32).min(1.0);
    1.max((i as f32 * g * 0.5) as i32)
}
/// SculkBlock.attemptUseCharge.
fn sculk_use_charge(s: &mut Sim, cur: &Cursor, c: P, sp: &Spreader) -> i32 {
    let i = cur.charge;
    if i == 0 || s.rt.random.next_int_b(sp.charge_decay_rate()) != 0 { return i; }
    let p = cur.pos;
    let near = dist_sqr(p, c) < (sp.no_growth_radius() * sp.no_growth_radius()) as f64;
    if !near && can_place_growth(s, p) {
        let j = sp.growth_spawn_cost();
        if s.rt.random.next_int_b(j) < i {
            let q = [p[0], p[1] + 1, p[2]];
            // getRandomGrowthState: a shrieker 1 in 11 (SHRIEKER_PLACEMENT_RATE), waterlogged where the cell holds a fluid
            let mut g = if s.rt.random.next_int_b(11) == 0 { rs::state(&s.d, "sculk_shrieker", &[("can_summon", if sp.worldgen { "true" } else { "false" })]) } else { s.d.bid("sculk_sensor") };
            if !fluid_empty(s, at(s, q)) { g = rs::with(&s.d, g, "waterlogged", "true"); }
            rs::level_set(s, q, g, 3);
        }
        return 0.max(i - j);
    }
    if s.rt.random.next_int_b(sp.additional_decay_rate()) != 0 { i } else { i - if near { 1 } else { decay_penalty(sp, p, c, i) } }
}

// ---- SculkSpreader ----
/// SculkSpreader.ChargeCursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor { pub pos: P, pub charge: i32, pub update_delay: i32, pub decay_delay: i32, pub facings: Option<u8> }
impl Cursor { pub fn new(pos: P, charge: i32) -> Cursor { Cursor { pos, charge, update_delay: 0, decay_delay: 1, facings: None } } }
/// SculkSpreader.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spreader { pub worldgen: bool, pub cursors: Vec<Cursor> }
/// ChargeCursor.NON_CORNER_NEIGHBOURS: BlockPos.betweenClosedStream((-1,-1,-1), (1,1,1)) (x fastest, then y, then z) without corners and zero.
fn non_corner() -> Vec<P> {
    let mut v = vec![];
    for z in -1..=1 { for y in -1..=1 { for x in -1..=1 { if (x == 0 || y == 0 || z == 0) && !(x == 0 && y == 0 && z == 0) { v.push([x, y, z]); } } } }
    v
}
/// ChargeCursor.isUnobstructed.
fn unobstructed(s: &Sim, p: P, d: usize) -> bool { !sturdy(s, at(s, rel(p, d)), d ^ 1) }
/// ChargeCursor.isMovementUnobstructed.
fn movement_unobstructed(s: &Sim, a: P, b: P) -> bool {
    if manhattan(a, b) == 1 { return true; }
    let v = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let (dx, dy, dz) = (if v[0] < 0 { 4 } else { 5 }, if v[1] < 0 { 0 } else { 1 }, if v[2] < 0 { 2 } else { 3 });
    if v[0] == 0 { unobstructed(s, a, dy) || unobstructed(s, a, dz) } else if v[1] == 0 { unobstructed(s, a, dx) || unobstructed(s, a, dz) } else { unobstructed(s, a, dx) || unobstructed(s, a, dy) }
}
/// ChargeCursor.getValidMovementPos (17 draws for the shuffle).
fn valid_movement_pos(s: &mut Sim, p: P) -> Option<P> {
    let mut v = non_corner();
    crate::jrand::shuffle(&mut v, &mut s.rt.random);
    let mut m = p;
    for o in v {
        let q = add(p, o);
        let st = at(s, q);
        if sculk_behaviour(nm(s, st)) && movement_unobstructed(s, p, q) {
            m = q;
            if has_substrate_access(s, st, q) { break; }
        }
    }
    if m == p { None } else { Some(m) }
}
/// Which SculkBehaviour a cell's block has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Beh { Sculk, Vein, Default }
fn beh(s: &Sim, st: u16) -> Beh { match nm(s, st) { "sculk" => Beh::Sculk, "sculk_vein" => Beh::Vein, _ => Beh::Default } }

impl Spreader {
    /// SculkSpreader.createLevelSpreader / createWorldGenSpreader.
    pub fn level() -> Spreader { Spreader { worldgen: false, cursors: vec![] } }
    pub fn world_gen() -> Spreader { Spreader { worldgen: true, cursors: vec![] } }
    pub fn growth_spawn_cost(&self) -> i32 { if self.worldgen { 50 } else { 10 } }
    pub fn no_growth_radius(&self) -> i32 { if self.worldgen { 1 } else { 4 } }
    pub fn charge_decay_rate(&self) -> i32 { if self.worldgen { 5 } else { 10 } }
    pub fn additional_decay_rate(&self) -> i32 { if self.worldgen { 10 } else { 5 } }
    fn replaceable(&self, n: &str) -> bool { if self.worldgen { sculk_replaceable_world_gen(n) } else { sculk_replaceable(n) } }
    /// SculkSpreader.addCursors: charges of at most 1000 per cursor, at most 32 cursors.
    pub fn add_cursors(&mut self, p: P, mut i: i32) {
        while i > 0 { let j = i.min(1000); if self.cursors.len() < 32 { self.cursors.push(Cursor::new(p, j)); } i -= j; }
    }
    /// SculkBehaviour.attemptSpreadVein of the cursor's cell.
    fn attempt_spread_vein(&self, s: &mut Sim, b: Beh, p: P, st: u16, facings: Option<u8>) -> bool {
        match (b, facings) {
            (Beh::Default, None) => { let cur = at(s, p); spread_all(s, &SAME_SPACE, cur, p, self.worldgen) > 0 }
            (Beh::Default, Some(f)) if f != 0 => if !is_air(nm(s, st)) && !water_fluid(s, st) { false } else { regrow(s, p, st, f) },
            _ => spread_all(s, &DEFAULT_SPREAD_ORDER, st, p, self.worldgen) > 0,
        }
    }
    /// ChargeCursor.update.
    fn update_cursor(&self, s: &mut Sim, cur: &mut Cursor, c: P, spread: bool) {
        if cur.charge <= 0 { return; }
        if cur.update_delay > 0 { cur.update_delay -= 1; return; }
        let mut st = at(s, cur.pos);
        let mut b = beh(s, st);
        if spread && self.attempt_spread_vein(s, b, cur.pos, st, cur.facings) && b != Beh::Sculk {
            // canChangeBlockStateOnSpread (SculkBlock: false)
            st = at(s, cur.pos);
            b = beh(s, st);
        }
        cur.charge = match b {
            Beh::Sculk => sculk_use_charge(s, cur, c, self),
            Beh::Vein => if spread && attempt_place_sculk(s, self, cur.pos) { cur.charge - 1 } else if s.rt.random.next_int_b(self.charge_decay_rate()) == 0 { (cur.charge as f32 * 0.5).floor() as i32 } else { cur.charge },
            Beh::Default => if cur.decay_delay > 0 { cur.charge } else { 0 },
        };
        if cur.charge <= 0 { if b == Beh::Vein { vein_discharged(s, st, cur.pos); } return; }
        if let Some(q) = valid_movement_pos(s, cur.pos) {
            if b == Beh::Vein { vein_discharged(s, st, cur.pos); }
            cur.pos = q;
            if self.worldgen && dist_sqr(q, [c[0], q[1], c[2]]) >= 15.0 * 15.0 { cur.charge = 0; return; }
            st = at(s, q);
        }
        if sculk_behaviour(nm(s, st)) { cur.facings = Some(available_faces(s, st)); }
        // the behaviour of the cell it left (the variable is not refreshed after the move)
        cur.decay_delay = if b == Beh::Default { (cur.decay_delay - 1).max(0) } else { 1 };
        cur.update_delay = 1;
    }
    /// SculkSpreader.updateCursors.
    pub fn update_cursors(&mut self, s: &mut Sim, c: P, spread: bool) {
        if self.cursors.is_empty() { return; }
        let mut cs = std::mem::take(&mut self.cursors);
        let mut list: Vec<usize> = vec![];
        let mut map: HashMap<P, usize> = HashMap::new();
        let mut sums: Vec<(P, i32)> = vec![];
        for k in 0..cs.len() {
            let mut cur = cs[k].clone();
            self.update_cursor(s, &mut cur, c, spread);
            cs[k] = cur;
            if cs[k].charge <= 0 { s.rs.out.push(Effect::LevelEvent(3006, cs[k].pos, 0)); continue; }
            let p = cs[k].pos;
            match sums.iter_mut().find(|e| e.0 == p) { Some(e) => e.1 += cs[k].charge, None => sums.push((p, cs[k].charge)) }
            match map.get(&p).copied() {
                None => { map.insert(p, k); list.push(k); }
                Some(j) if !self.worldgen && cs[k].charge + cs[j].charge <= 1000 => {
                    // ChargeCursor.mergeWith
                    cs[j].charge += cs[k].charge; cs[k].charge = 0; cs[j].update_delay = cs[j].update_delay.min(cs[k].update_delay);
                }
                Some(j) => { list.push(k); if cs[k].charge < cs[j].charge { map.insert(p, k); } }
            }
        }
        for &(p, i) in &hash_order(&sums) {
            let Some(f) = map.get(&p).and_then(|&j| cs[j].facings) else { continue };
            if i > 0 {
                let j = ((i as f64).ln_1p() / 2.3f32 as f64) as i32 + 1;
                s.rs.out.push(Effect::LevelEvent(3006, p, ((j << 6) + f as i32) as u16));
            }
        }
        self.cursors = list.into_iter().map(|k| cs[k].clone()).collect();
    }
}

/// Vec3i.hashCode.
fn pos_hash(p: P) -> i32 { (p[1].wrapping_add(p[2].wrapping_mul(31))).wrapping_mul(31).wrapping_add(p[0]) }
/// it.unimi.dsi.fastutil.HashCommon.mix.
fn mix(x: i32) -> i32 { let h = x.wrapping_mul(0x9E37_79B9u32 as i32); h ^ ((h as u32) >> 16) as i32 }
/// The iteration order of an Object2IntOpenHashMap (expected 16, load factor 0.75) filled with these keys in order: linear probing from
/// mix(hash) & mask, a rehash to twice the table at maxFill (keys re-inserted from the highest slot down), iteration from the highest slot.
fn hash_order(keys: &[(P, i32)]) -> Vec<(P, i32)> {
    let mut n = 32usize;
    let mut t: Vec<Option<(P, i32)>> = vec![None; n];
    let place = |t: &mut Vec<Option<(P, i32)>>, n: usize, e: (P, i32)| { let mut i = mix(pos_hash(e.0)) as u32 as usize & (n - 1); while t[i].is_some() { i = (i + 1) & (n - 1); } t[i] = Some(e); };
    for (size, &e) in keys.iter().enumerate() {
        place(&mut t, n, e);
        // insert: if (size++ >= maxFill) rehash(arraySize(size + 1, f)), maxFill = min(ceil(n * 0.75), n - 1)
        if size >= (n * 3).div_ceil(4).min(n - 1) {
            let m = n * 2;
            let mut u: Vec<Option<(P, i32)>> = vec![None; m];
            for i in (0..n).rev() { if let Some(x) = t[i] { place(&mut u, m, x); } }
            t = u; n = m;
        }
    }
    t.into_iter().rev().flatten().collect()
}

/// The server's sculk state: the catalysts' spreaders (by cell), the mobs whose experience a catalyst took, the catalysts of the tile by section.
#[derive(Default)]
pub struct Store { pub spreaders: BTreeMap<P, Spreader>, pub consumed: HashSet<i32>, tile_secs: HashMap<P, Vec<P>> }

/// SculkCatalystBlock.tick: the scheduled tick 8 after a bloom clears BLOOM.
pub fn catalyst_tick(s: &mut Sim, p: P, st: u16) {
    if rs::pr(&s.d, st, "bloom") == "true" { let ns = rs::with(&s.d, st, "bloom", "false"); rs::level_set(s, p, ns, 3); }
}
/// LivingEntity.shouldDropExperience (Monster and Hoglin: always; Tadpole: never; else not as a baby).
pub fn should_drop_experience(m: &Mob) -> bool { m.kind != Kind::Tadpole && (m.kind.monster() || m.kind == Kind::Hoglin || !m.baby) }

impl Server {
    /// SculkCatalystBlockEntity.serverTick: the spreader's updateCursors with spreadVeins on.
    pub fn catalyst_be_tick(&mut self, c: P) {
        let Some(mut sp) = self.ents.sculk.spreaders.remove(&c) else { return };
        sp.update_cursors(&mut self.s, c, true);
        if !sp.cursors.is_empty() { self.ents.sculk.spreaders.insert(c, sp); }
    }
    /// The sculk catalysts that may lie within `r` of `ec` (the tile's by section, cached; the edited cells), in cell order.
    fn catalysts_near(&mut self, ec: P, r: i32) -> Vec<P> {
        let mut out: Vec<P> = vec![];
        let sec = |v: i32| v.div_euclid(16);
        for sy in sec(ec[1] - r)..=sec(ec[1] + r) { for sz in sec(ec[2] - r)..=sec(ec[2] + r) { for sx in sec(ec[0] - r)..=sec(ec[0] + r) {
            let k = [sx, sy, sz];
            if !self.ents.sculk.tile_secs.contains_key(&k) {
                let mut v = vec![];
                for y in 0..16 { for z in 0..16 { for x in 0..16 {
                    let c = [sx * 16 + x, sy * 16 + y, sz * 16 + z];
                    if let Some(b) = self.s.tile.get(c[0], c[1], c[2]) { if self.d.block(b).name == "sculk_catalyst" { v.push(c); } }
                } } }
                self.ents.sculk.tile_secs.insert(k, v);
            }
            if let Some(v) = self.ents.sculk.tile_secs.get(&k) { out.extend(v.iter().copied()); }
        } } }
        out.extend(self.s.edits.iter().filter(|(_, b)| self.d.block(**b).name == "sculk_catalyst").map(|(&(x, y, z), _)| [x, y, z]));
        out.retain(|c| (c[0] - ec[0]).abs() <= r && (c[1] - ec[1]).abs() <= r && (c[2] - ec[2]).abs() <= r && self.s.name(c[0], c[1], c[2]) == "sculk_catalyst");
        out.sort_by_key(|c| (c[1], c[2], c[0]));
        out.dedup();
        out
    }
    /// The catalysts' CatalystListener.handleGameEvent of a mob's ENTITY_DIE (GameEventDispatcher: BY_DISTANCE listeners after the others,
    /// sorted by the squared distance from the event to the listener's centre; the listener radius 8 on cells).
    pub fn sculk_catalyst_death(&mut self, m: &mut Mob) {
        let ec = super::boss::vibration::cell(m.pos);
        let sec = |v: i32| v.div_euclid(16);
        let mut list: Vec<(f64, P)> = self.catalysts_near(ec, 16).into_iter()
            .filter(|c| (0..3).all(|i| sec(c[i]) >= sec(ec[i] - 16) && sec(c[i]) <= sec(ec[i] + 16)) && dist_sqr(*c, ec) <= 64.0)
            .map(|c| (super::dist2(m.pos, super::boss::vibration::center(c)), c)).collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, c) in list {
            if self.ents.sculk.consumed.contains(&m.id) { continue; }
            // getExperienceReward (processMobExperience: no vanilla enchantment changes it)
            let i = self.mob_xp_reward(m);
            if should_drop_experience(m) && i > 0 {
                let p = super::boss::vibration::cell([m.pos[0], m.pos[1] + 0.5, m.pos[2]]);
                self.ents.sculk.spreaders.entry(c).or_insert_with(Spreader::level).add_cursors(p, i);
            }
            self.ents.sculk.consumed.insert(m.id);
            self.catalyst_bloom(c);
        }
    }
    /// CatalystListener.bloom: BLOOM on (flags 3), the tick 8 later, the sound's pitch draw on the level's random.
    fn catalyst_bloom(&mut self, c: P) {
        let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        let ns = rs::with(&self.d, st, "bloom", "true");
        rs::level_set(&mut self.s, c, ns, 3);
        rs::schedule_block(&mut self.s, c, ns, 8);
        let _pitch = self.s.rt.random.next_float();
    }
    /// LivingEntity.wasExperienceConsumed: a catalyst took this death's experience (dropExperience drops nothing).
    pub fn experience_consumed(&mut self, id: i32) -> bool { self.ents.sculk.consumed.remove(&id) }
}

#[cfg(test)]
#[path = "sculk_tests.rs"]
mod tests;
