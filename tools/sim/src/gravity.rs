//! Falling blocks as vanilla 1.21.1 runs them (FallingBlock, ConcretePowderBlock, AnvilBlock, DragonEggBlock, BrushableBlock and
//! FallingBlockEntity), for the test server's level (ticking.rs dispatches here when `rt.on`; the RL rules keep sim.rs's dug-column
//! timestamps).
//!
//! - FallingBlock.onPlace and updateShape schedule the block's tick 2 ticks on (dragon egg 5); any neighbour change does, so sand moved by a
//!   piston, revealed by redstone or placed over air falls. ConcretePowderBlock.updateShape turns it to concrete when it touches water
//!   (touchesLiquid, with its quirk of reading its own cell for DOWN).
//! - FallingBlock.tick / BrushableBlock.tick: when the cell below isFree (air, fire, a liquid, replaceable) and above the world's floor,
//!   FallingBlockEntity.fall: the entity at the cell's bottom centre, the cell set to its fluid's block (flags 3). Suspicious sand and gravel
//!   fall with disableDrop; anvils hurt entities (setHurtsEntities 2, 40).
//! - FallingBlockEntity.tick in the entity phase (level.rs): time + 1, gravity 0.04, Entity.move (the 0.98 box against block collision
//!   boxes, y first; checkFallDamage: fallOn of the block under it, farmland's trampling draw, the anvil's damage chance from the entity's own
//!   random), concrete powder meeting water on the way (a fast fall checks the cells it passed for a water source); on the ground or in
//!   water: motion x (0.7, -0.5, 0.7), then the landing unless the cell is a moving piston: placed when the cell can be replaced and the cell
//!   below is not free (concrete powder in water also lands), waterlogged in a water source, onLand (concrete powder hardens); else broken
//!   into its item (spawnAtLocation: ItemEntity with Level.random's motion, pickup delay 10) unless dropItem is off or doEntityDrops; after
//!   100 ticks below / above the world or 600 ticks it is dropped; then motion x 0.98.
//!
//! Not modelled: entities hurt by falling anvils or dripstone (the damage chance of the anvil itself is), scaffolding and pointed dripstone
//! (their own ticks), block-entity data carried by a falling block, cobwebs and other blocks slowing it (makeStuckInBlock), falling through
//! water resetting the fall distance (Entity.move's clip), entities pushing it, portals, a snow layer's context-dependent replaceability (the
//! context-free table is used). Falling blocks tick before item entities in the entity phase (vanilla: one list in spawn order).
use crate::jrand::JRandom;
use crate::redstone::{self as rs, P};
use crate::sim::Sim;
use crate::tile::{HEIGHT, MINY};

/// A FallingBlockEntity.
#[derive(Clone, Debug)]
pub struct FallingEnt {
    pub id: u32, pub state: u16, pub pos: [f64; 3], pub vel: [f64; 3], pub ground: bool, pub time: i32,
    pub fall: f32, pub drop: bool, pub cancel: bool, hurt: Option<(f32, i32)>, rng: JRandom, pub gone: bool,
}
impl FallingEnt {
    /// FallingBlockEntity's hurtEntities: (fallDamagePerDistance, fallDamageMax) when it hurts.
    pub fn hurt(&self) -> Option<(f32, i32)> { self.hurt }
    /// A falling block read from a saved world (EntityType.loadEntityRecursive; its own random seeded like a new one's).
    #[allow(clippy::too_many_arguments)]
    pub fn saved(s: &mut Sim, state: u16, pos: [f64; 3], vel: [f64; 3], ground: bool, time: i32, fall: f32, drop: bool, cancel: bool, hurt: Option<(f32, i32)>) -> u32 {
        s.rt.entity_seed = s.rt.entity_seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let id = s.next_id; s.next_id += 1;
        s.rt.falling.push(FallingEnt { id, state, pos, vel, ground, time, fall, drop, cancel, hurt, rng: JRandom::new(s.rt.entity_seed), gone: false });
        s.rt.fev.push(FallEv::Spawn(id));
        id
    }
}
/// What the server tells the clients: a falling block appeared or went (landed, broke, despawned).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FallEv { Spawn(u32), Gone(u32) }

const HALF: f64 = 0.49;
const TALL: f64 = 0.98;

/// The blocks that fall (FallingBlock subclasses and BrushableBlock; scaffolding and pointed dripstone fall by their own rules, not here).
pub fn is_fallable(n: &str) -> bool {
    matches!(n, "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "anvil" | "chipped_anvil" | "damaged_anvil" | "dragon_egg") || n.ends_with("_concrete_powder")
}
/// FallingBlock.getDelayAfterPlace (DragonEggBlock: 5).
fn delay(n: &str) -> i64 { if n == "dragon_egg" { 5 } else { 2 } }
/// FallingBlock.isFree: air, the fire tag, a liquid, a replaceable block.
pub fn is_free(s: &Sim, id: u16) -> bool {
    let n = s.d.block(id).name.as_str();
    matches!(n, "air" | "cave_air" | "void_air" | "fire" | "soul_fire" | "water" | "lava") || s.d.fact(id).replaceable
}
fn water_at(s: &mut Sim, p: P) -> bool { crate::fluid::fluid_at(s, p).map_or(false, |f| f.f == crate::fluid::Fl::Water) }
/// ConcretePowderBlock.touchesLiquid (the first look, for DOWN, reads the powder's own cell; the faces of the neighbour are its own).
fn touches_liquid(s: &mut Sim, p: P) -> bool {
    let mut m = p;
    for (k, f) in crate::sim::FACES.iter().enumerate() {
        let st = rs::get(s, m);
        if k != 0 || water_at(s, m) {
            m = [p[0] + f[0], p[1] + f[1], p[2] + f[2]];
            let ns = rs::get(s, m);
            let _ = st;
            if water_at(s, m) && !s.d.sturdy(ns, k ^ 1) { return true; }
        }
    }
    false
}
fn concrete_of(s: &Sim, n: &str) -> u16 { s.d.bid(n.trim_end_matches("_powder")) }
/// FallingBlock.updateShape / BrushableBlock.updateShape / ConcretePowderBlock.updateShape.
pub fn update_shape(s: &mut Sim, p: P, st: u16, n: &str) -> u16 {
    if n.ends_with("_concrete_powder") && touches_liquid(s, p) { return concrete_of(s, n); }
    let id = s.d.bid(n);
    rs::schedule_block(s, p, id, delay(n));
    st
}
/// FallingBlock.onPlace / BrushableBlock.onPlace.
pub fn on_place(s: &mut Sim, p: P, n: &str) { let id = s.d.bid(n); rs::schedule_block(s, p, id, delay(n)); }
/// FallingBlock.tick / BrushableBlock.tick -> FallingBlockEntity.fall.
pub fn tick(s: &mut Sim, p: P, st: u16, _n: &str) {
    let b = rs::get(s, [p[0], p[1] - 1, p[2]]);
    if !(is_free(s, b) && p[1] >= MINY) { return; }
    fall(s, p, st);
}
/// FallingBlockEntity.fall: the cell turns into its fluid (or air) and the entity starts with the state (waterlogged dropped).
pub fn fall(s: &mut Sim, p: P, st: u16) { fall_id(s, p, st); }
/// FallingBlockEntity.fall, returning the new entity's id.
pub fn fall_id(s: &mut Sim, p: P, st: u16) -> u32 {
    let n = s.d.block(st).name.clone();
    let state = if s.d.prop_any(st, "waterlogged").is_some() { rs::with(&s.d, st, "waterlogged", "false") } else { st };
    let f = crate::fluid::legacy_block(s, p);
    rs::set_flags(s, p, f, 3);
    s.rt.entity_seed = s.rt.entity_seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let id = s.next_id; s.next_id += 1;
    let mut e = FallingEnt { id, state, pos: [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], vel: [0.0; 3], ground: false, time: 0, fall: 0.0, drop: true,
        cancel: false, hurt: None, rng: JRandom::new(s.rt.entity_seed), gone: false };
    if n.starts_with("suspicious_") { e.cancel = true; }                           // disableDrop
    if n.ends_with("anvil") { e.hurt = Some((2.0, 40)); }                           // AnvilBlock.falling: setHurtsEntities(2, 40)
    s.rt.falling.push(e);
    s.rt.fev.push(FallEv::Spawn(id));
    id
}
/// FallingBlockEntity.setHurtsEntities (PointedDripstoneBlock.spawnFallingStalactite's tip: dripstone.rs, unit DT9).
pub fn set_hurts(s: &mut Sim, id: u32, per: f32, max: i32) { if let Some(e) = s.rt.falling.iter_mut().find(|e| e.id == id) { e.hurt = Some((per, max)); } }

/// Collision boxes of a state (cell coordinates).
fn coll(s: &Sim, id: u16) -> Vec<[f64; 6]> {
    let b = s.d.block(id);
    if b.coll != crate::data::NO_SHAPE { s.d.shapes.get(b.coll as usize).cloned().unwrap_or_default() } else if b.kind == crate::data::Kind::Solid { vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] } else { vec![] }
}
/// Entity.collide without step-up: the box against the block collision boxes, y first, then the larger of x / z last (Direction.axisStepOrder).
fn collide(s: &Sim, b: &[f64; 6], v: [f64; 3]) -> [f64; 3] {
    let lo = |i: usize| (b[i] + v[i].min(0.0)).floor() as i32 - 1; let hi = |i: usize| (b[i + 3] + v[i].max(0.0)).floor() as i32 + 1;
    let mut boxes = vec![];
    for x in lo(0)..=hi(0) { for y in lo(1)..=hi(1) { for z in lo(2)..=hi(2) {
        let id = match s.blk(x, y, z) { Some(i) => i, None => { boxes.push([x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0]); continue; } };
        for c in coll(s, id) { boxes.push([x as f64 + c[0], y as f64 + c[1], z as f64 + c[2], x as f64 + c[3], y as f64 + c[4], z as f64 + c[5]]); }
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
fn cell(p: [f64; 3]) -> P { [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32] }
/// FallingBlockEntity.causeFallDamage: no entities are hurt here (no mobs; players are the server's), the anvil's own damage chance is drawn.
fn cause_fall_damage(s: &Sim, e: &mut FallingEnt, f: f32) {
    let Some((per, max)) = e.hurt else { return };
    let i = (f - 1.0).ceil() as i32;
    if i < 0 { return; }
    let h = ((i as f32 * per).floor() as i32).min(max) as f32;
    let anvil = s.d.block(e.state).name.ends_with("anvil");
    if anvil && h > 0.0 && e.rng.next_float() < 0.05 + i as f32 * 0.05 {
        let n = s.d.block(e.state).name.clone();
        let facing = rs::pr(&s.d, e.state, "facing").to_string();
        match n.as_str() {                                                          // AnvilBlock.damage
            "anvil" => e.state = rs::state(&s.d, "chipped_anvil", &[("facing", &facing)]),
            "chipped_anvil" => e.state = rs::state(&s.d, "damaged_anvil", &[("facing", &facing)]),
            _ => e.cancel = true,
        }
    }
}
/// Entity.move(SELF, motion) for a falling block: the collision, the ground flag, checkFallDamage, the motion cut on collisions.
fn mover(s: &mut Sim, e: &mut FallingEnt) {
    let v = e.vel;
    let bb = [e.pos[0] - HALF, e.pos[1], e.pos[2] - HALF, e.pos[0] + HALF, e.pos[1] + TALL, e.pos[2] + HALF];
    let m = collide(s, &bb, v);
    if m.iter().map(|x| x * x).sum::<f64>() > 1e-7 { for k in 0..3 { e.pos[k] += m[k]; } }
    let (hx, hz) = ((v[0] - m[0]).abs() >= 1e-5, (v[2] - m[2]).abs() >= 1e-5);    // !Mth.equal
    e.ground = v[1] != m[1] && v[1] < 0.0;
    let on = [e.pos[0].floor() as i32, (e.pos[1] - 0.2).floor() as i32, e.pos[2].floor() as i32];   // getOnPosLegacy
    if e.ground {
        if e.fall > 0.0 {
            let st = rs::get(s, on);
            if s.d.block(st).name == "farmland" {                                    // FarmBlock.fallOn: the draw, then trampling for a 0.98 box
                let f = e.fall;
                if s.rt.random.next_float() < f - 0.5 && 0.98f32 * 0.98 * 0.98 > 0.512 { let dirt = s.d.bid("dirt"); rs::set_flags(s, on, dirt, 3); }
            }
            let f = e.fall;
            cause_fall_damage(s, e, f);
        }
        e.fall = 0.0;
    } else if m[1] < 0.0 { e.fall -= m[1] as f32; }
    if hx { e.vel[0] = 0.0; } if hz { e.vel[2] = 0.0; }
    if v[1] != m[1] { e.vel[1] = 0.0; }                                             // Block.updateEntityAfterFallOn
}
/// The cells a fast concrete powder passed (ClipContext COLLIDER + SOURCE_ONLY from the old position): the first one with a water source,
/// unless a collision box or another source comes first.
fn clip_water(s: &mut Sim, from: [f64; 3], to: [f64; 3]) -> Option<P> {
    let (a, b) = (cell(from), cell(to));
    let step = if b[1] < a[1] { -1 } else { 1 };
    let mut y = a[1];
    loop {
        let q = [b[0], y, b[2]];
        if let Some(f) = crate::fluid::fluid_at(s, q) { if f.source { return if f.f == crate::fluid::Fl::Water { Some(q) } else { None }; } }
        if s.blk(q[0], q[1], q[2]).map_or(false, |id| !coll(s, id).is_empty()) && y != a[1] { return None; }
        if y == b[1] { return None; }
        y += step;
    }
}
/// Entity.spawnAtLocation(block): an item entity at the entity's position with ItemEntity's random motion, pickup delay 10.
fn spawn_item(s: &mut Sim, e: &FallingEnt) {
    if !s.rt.entity_drops { return; }
    let name = s.d.block(e.state).name.clone();
    if !s.d.item_ix.contains_key(&name) { return; }
    let vx = s.rt.random.next_double() * 0.2 - 0.1;
    let vz = s.rt.random.next_double() * 0.2 - 0.1;
    crate::fluid::spawn(s, &name, 1, e.pos, [vx, 0.2, vz], 10);
}
/// FallingBlockEntity.tick.
fn tick_one(s: &mut Sim, e: &mut FallingEnt) {
    let air = matches!(s.d.block(e.state).name.as_str(), "air" | "cave_air" | "void_air");
    if air { e.gone = true; return; }
    let n = s.d.block(e.state).name.clone();
    e.time += 1;
    e.vel[1] -= 0.04;                                                               // applyGravity
    let old = e.pos;
    mover(s, e);
    let mut bp = cell(e.pos);
    let concrete = n.ends_with("_concrete_powder");
    let mut in_water = concrete && water_at(s, bp);
    let d2 = e.vel.iter().map(|x| x * x).sum::<f64>();
    if concrete && d2 > 1.0 { if let Some(h) = clip_water(s, old, e.pos) { bp = h; in_water = true; } }
    if e.ground || in_water {
        let here = rs::get(s, bp);
        e.vel = [e.vel[0] * 0.7, e.vel[1] * -0.5, e.vel[2] * 0.7];
        if s.d.block(here).name != "moving_piston" {
            if !e.cancel {
                let replace = s.d.fact(here).replaceable || crate::sim::replaceable(&s.d.block(here).name);
                let below = rs::get(s, [bp[0], bp[1] - 1, bp[2]]);
                let free = is_free(s, below) && (!concrete || !in_water);
                // canSurvive: true for the FallingBlock subclasses; ScaffoldingBlock: getDistance < 7
                let survive = !free && (n != "scaffolding" || rs::scaffold_distance(s, bp) < 7)
                    && (n != "pointed_dripstone" || crate::dripstone::survives(s, bp, e.state));   // PointedDripstoneBlock.canSurvive (unit DT9)
                if replace && survive {
                    let src_water = crate::fluid::fluid_at(s, bp).map_or(false, |f| f.f == crate::fluid::Fl::Water && f.source);
                    if s.d.prop_any(e.state, "waterlogged").is_some() && src_water { e.state = rs::with(&s.d, e.state, "waterlogged", "true"); }
                    if rs::set_flags(s, bp, e.state, 3) {
                        e.gone = true;
                        // Fallable.onLand: ConcretePowderBlock hardens when shouldSolidify (the replaced state holds water or it touches water)
                        if concrete && (water_at_state(s, here) || touches_liquid(s, bp)) { let c = concrete_of(s, &n); rs::set_flags(s, bp, c, 3); }
                    } else if e.drop { e.gone = true; spawn_item(s, e); }
                } else { e.gone = true; if e.drop { spawn_item(s, e); } }
            } else { e.gone = true; }
        }
    } else if (e.time > 100 && (bp[1] <= MINY || bp[1] > MINY + HEIGHT - 1)) || e.time > 600 {
        if e.drop { spawn_item(s, e); }
        e.gone = true;
    }
    e.vel = [e.vel[0] * 0.98, e.vel[1] * 0.98, e.vel[2] * 0.98];
}
/// The fluid of a state is water (canSolidify): water itself, a waterlogged block, the underwater plants.
fn water_at_state(s: &Sim, id: u16) -> bool {
    let n = s.d.block(id).name.as_str();
    n == "water" || matches!(n, "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column") || s.d.prop_any(id, "waterlogged").as_deref() == Some("true")
}
/// The falling blocks' part of the entity phase, in the order they were made.
pub fn tick_entities(s: &mut Sim) {
    if s.rt.falling.is_empty() { return; }
    let mut list = std::mem::take(&mut s.rt.falling);
    for e in list.iter_mut() { if !e.gone && (!s.rt.tickets.on || s.rt.tickets.ticks_at(e.pos)) { tick_one(s, e); } }   // unit unload: tickets.rs
    let mut ev = std::mem::take(&mut s.rt.fev);
    list.retain(|e| { if e.gone { ev.push(FallEv::Gone(e.id)); } !e.gone });
    // entities made during this phase (none today) stay after the old ones
    list.extend(std::mem::take(&mut s.rt.falling));
    s.rt.falling = list; s.rt.fev = ev;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ticking::tests::{adv, world};
    fn name(s: &Sim, p: P) -> String { s.name(p[0], p[1], p[2]).to_string() }

    /// Sand placed over air leaves its cell 2 ticks later (FallingBlock.onPlace -> scheduleTick 2 -> fall) and lands on the floor as a block
    /// after the fall: 0.04 gravity, 0.98 drag, 10 cells take 24 moves, the first in the tick it leaves its cell (the entity phase follows the
    /// block ticks).
    #[test]
    fn sand_over_air_falls_on_the_vanilla_tick_and_lands() {
        let (mut s, c) = world();
        let sand = s.d.bid("sand");
        s.set(c, 74, c, sand);
        adv(&mut s, 1);
        assert_eq!(name(&s, [c, 74, c]), "sand");
        adv(&mut s, 1);
        assert_eq!(name(&s, [c, 74, c]), "air", "the block tick 2 ticks after the placement");
        assert_eq!(s.rt.falling.len(), 1);
        assert!(s.rt.fev.contains(&FallEv::Spawn(s.rt.falling[0].id)));
        let mut n = 0;
        while name(&s, [c, 64, c]) != "sand" && n < 100 { adv(&mut s, 1); n += 1; }
        assert_eq!(n, 23, "landed after {} more ticks", n);
        assert!(s.rt.falling.is_empty());
    }
    /// A piston pushes a sand block out over air; the moved sand's onPlace schedules its tick, and it falls 2 ticks after the move ends.
    #[test]
    fn a_piston_pushes_sand_which_then_falls() {
        let (mut s, c) = world();
        let (sand, stone) = (s.d.bid("sand"), s.d.bid("stone"));
        let piston = rs::state(&s.d, "piston", &[("facing", "east")]);
        s.set(c, 66, c, stone);                                                    // a stand under the piston and under the sand
        s.set(c + 1, 66, c, stone);
        s.set(c, 67, c, piston);
        s.set(c + 1, 67, c, sand);
        adv(&mut s, 5);
        assert_eq!(name(&s, [c + 1, 67, c]), "sand", "supported");
        let power = s.d.bid("redstone_block");
        s.set(c - 1, 67, c, power);
        let mut seen_moved = false; let mut fell_at = None;
        for t in 0..20 {
            adv(&mut s, 1);
            if name(&s, [c + 2, 67, c]) == "sand" { seen_moved = true; }
            if seen_moved && fell_at.is_none() && !s.rt.falling.is_empty() { fell_at = Some(t); }
        }
        assert!(seen_moved && fell_at.is_some(), "pushed and fell");
        let mut n = 0;
        while name(&s, [c + 2, 64, c]) != "sand" && n < 60 { adv(&mut s, 1); n += 1; }
        assert_eq!(name(&s, [c + 2, 64, c]), "sand");
    }
    /// Concrete powder falling into water hardens where it stops.
    #[test]
    fn concrete_powder_hardens_in_water() {
        let (mut s, c) = world();
        let water = s.d.state_of("water", &[("level".into(), "0".into())]).unwrap();
        let glass = s.d.bid("glass");
        for x in -1..=1 { for z in -1..=1 { if x != 0 || z != 0 { s.set(c + x, 64, c + z, glass); } } }
        s.set(c, 64, c, water);
        let powder = s.d.bid("white_concrete_powder");
        s.set(c, 70, c, powder);
        adv(&mut s, 40);
        assert_eq!(name(&s, [c, 64, c]), "white_concrete");
    }
    /// Sand falling onto a torch stops in the torch's cell (the torch has no collision box), which cannot be replaced: it breaks into its item.
    #[test]
    fn sand_onto_a_torch_breaks_into_an_item() {
        let (mut s, c) = world();
        let (sand, torch) = (s.d.bid("sand"), s.d.bid("torch"));
        s.set(c, 64, c, torch);
        s.set(c, 70, c, sand);
        adv(&mut s, 40);
        assert_eq!(name(&s, [c, 64, c]), "torch");
        assert!(s.rt.falling.is_empty());
        assert!(s.fl.items.iter().any(|e| e.item == "sand"), "dropped as an item");
    }
}
