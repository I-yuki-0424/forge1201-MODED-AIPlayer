//! Unit M of TASK-20261203-089 (docs/proposed/fabric-engine/unit-M.md): the mechanics vanilla 1.21.1 runs that tools/sim still lacked.
//!   FrostedIceBlock:  onPlace (a tick in 60..120 on the level's random), tick (1 in 3 or fewer than 4 frosted neighbours, and the local raw
//!                     brightness above 11 - age - lightBlock: slightlyMelt (age + 1 with flags 2, at age 3 IceBlock.melt) and a tick in
//!                     20..40 for each neighbour of the kind that did not melt, in Direction order; else a tick in 20..40), randomTick
//!                     (IceBlock's: block light above 11 - lightBlock melts it), neighborChanged (a frosted neighbour changed and fewer than
//!                     2 frosted neighbours: melt), melt (water with flags 3 and its neighbourChanged, nothing in an ultraWarm level).
//!   Frost walker:     LOCATION_CHANGED ReplaceDisk (radius clamp(3 + (level - 1), 0, 16), the disk under the feet: a cell whose centre is
//!                     within the radius of the position, air above, a water source, no entity that blocksBuilding in it -> frosted ice
//!                     with setBlockAndUpdate and BLOCK_PLACE from the wearer) on the ground.
//!   Soul speed:       LOCATION_CHANGED: the movement speed modifier enchantment.soul_speed/feet (+0.0405 + 0.0105 x (level - 1), ADD_VALUE)
//!                     on a soul block, kept while airborne, not in a vehicle (enchantmentActiveCheck: activeLocationDependentEnchantments);
//!                     movement efficiency 1 on a soul block (LivingEntity.getBlockSpeedFactor: Mth.lerp(1, f, 1) = 1); DamageItem 1 with
//!                     randomChance 0.04 on the level's random (drawn at every location change) on the ground on a soul block.
//!                     TICK: every 5th tick on the ground moving (horizontal >= 1e-5) on a soul block, the SOUL particles' two draws
//!                     (in_bounding_box x and z, the entity's random) and, after randomChance 0.35 (the level's random, every tick), the
//!                     soul escape sound's pitch (UniformFloat 0.6..1.0 on the entity's random).
//!   LivingEntity.onChangedBlock from baseTick's lastPos and from checkFallDamage (landing), EnchantmentHelper.tickEffects at the start of
//!   baseTick, for mobs and players (the players' random: thrown.rs's stand-in).
//!   Game events (mob/boss/vibration.rs) posted where the server acts: FLAP (Entity.move -> processFlappingMovement: the parrot's and the
//!   chicken's flyDist / nextFlap / flapSpeed, the bee every 2nd tick off the ground, the allay off the ground, the phantom by its id x 3
//!   offset every 25th, the bat awake every 10th), EQUIP / UNEQUIP (LivingEntity.onEquipItem: Equipable or not; the players' armour only),
//!   ENTITY_MOUNT / ENTITY_DISMOUNT (Entity.addPassenger / removePassenger: at the vehicle, the rider the source), TELEPORT (the enderman
//!   from its old position, the shulker from its old cell), DRINK (the witch, a player's potion) and ITEM_INTERACT_FINISH (stopUsingItem),
//!   BLOCK_OPEN / CLOSE (doors, trapdoors, gates), BLOCK_ACTIVATE / DEACTIVATE (levers, buttons), BLOCK_CHANGE (the daylight detector,
//!   flint and steel on a campfire or candle), BLOCK_PLACE (the fire it lights), FLUID_PLACE / FLUID_PICKUP (buckets), PRIME_FUSE (TNT lit
//!   by a signal or by flint and steel, the creeper's first swell), SHEAR (sheep, snow golems, bogged), PROJECTILE_SHOOT of fireballs,
//!   wither skulls, wind charges, dragon fireballs, snowballs, llama spit and shulker bullets (u15.rs `projectile_shot`).
use super::attr::{Attr, Op};
use super::boss::vibration::{center, Ge};
use super::{meets, Kind, Liv, Mob, Server};
use crate::redstone::{self as rs, P};
use crate::serve::items::{Item, Slot};
use crate::sim::Sim;
use std::collections::HashMap;

/// EnchantmentAttributeEffect.idForSlot of soul speed's speed modifier.
pub const SOUL_SPEED_ID: &str = "minecraft:enchantment.soul_speed/feet";
/// Direction.values() order.
const DIRS: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];

/// What unit M keeps per entity (mobs and players by entity id).
#[derive(Clone, Debug, Default)]
pub struct Per {
    /// LivingEntity.lastPos.
    pub last: Option<P>,
    /// activeLocationDependentEnchantments of soul speed: its speed (1), movement efficiency (2) and item damage (4) effects.
    pub ss: u8,
    /// Entity.flyDist, Parrot / Chicken nextFlap, Chicken.flapSpeed.
    pub fly_dist: f32, pub next_flap: f32, pub flap_speed: f32,
    /// The equipment as onEquipItem last saw it.
    pub equip: Option<Vec<Slot>>,
    /// A player's position a tick before (getKnownMovement).
    pub prev: Option<[f64; 3]>,
}
/// The level's unit M state.
#[derive(Clone, Debug, Default)]
pub struct Store { pub per: HashMap<i32, Per>,
    /// PlayerEnderChestContainer.activeChest of the players with the ender chest menu open (by entity id).
    pub ender_at: HashMap<i32, P>,
    /// EnderChestBlockEntity.openersCounter's openCount of each ender chest block (unit h-sound).
    pub ender_opens: HashMap<P, i32>,
    /// Players whose saved data is of another level: (level, position, yaw, pitch), applied once they joined.
    pub pending_dim: HashMap<i32, (u8, [f64; 3], f64, f64)> }
/// The cell the ender chest menu of a player keeps its slots under in `Server.bes` (no block: a virtual cell, as the vehicles').
pub fn ender_cell(eid: i32) -> P { [eid, -(1 << 29), 0xEC] }

/// BlockTags.SOUL_SPEED_BLOCKS.
pub fn soul_block(n: &str) -> bool { matches!(n, "soul_sand" | "soul_soil") }
/// Equipable.get(stack) != null: armour, animal armour, elytra, the shield, carved pumpkins and the heads.
pub fn equipable(id: &str) -> bool {
    id.ends_with("_helmet") || id.ends_with("_chestplate") || id.ends_with("_leggings") || id.ends_with("_boots") || id.ends_with("_horse_armor")
        || matches!(id, "elytra" | "shield" | "carved_pumpkin" | "wolf_armor" | "turtle_helmet") || id.ends_with("_head") || id.ends_with("_skull")
}
/// ItemStack.isSameItemSameComponents of two slots (both empty counts as the same).
fn same(a: &Slot, b: &Slot) -> bool { match (a, b) { (None, None) => true, (Some(x), Some(y)) => x.id == y.id && x.c == y.c, _ => false } }
/// Frost walker's ReplaceDisk radius: LevelBasedValue.Clamped(perLevel(3, 1), 0, 16) cast to int.
pub fn frost_radius(level: i32) -> i32 { (3.0f32 + 1.0f32 * (level - 1) as f32).clamp(0.0, 16.0) as i32 }
/// Soul speed's speed modifier: LevelBasedValue.perLevel(0.0405, 0.0105) in float.
pub fn soul_speed_amount(level: i32) -> f64 { (0.0405f32 + 0.0105f32 * (level - 1) as f32) as f64 }
/// The flapping kinds' isFlapping without the flyDist ones (Bee, Allay, Phantom, Bat; Vex and the dragon have noPhysics: Entity.move
/// returns before the emission).
pub fn flapping(m: &Mob) -> bool {
    match m.kind {
        Kind::Bee => !m.ground && m.tick_count % 2 == 0,
        Kind::Allay => !m.ground,
        Kind::Phantom => (m.id.wrapping_mul(3).wrapping_add(m.tick_count)) % 25 == 0,
        Kind::Bat => !m.cave.as_ref().map_or(false, |c| c.resting) && m.tick_count % 10 == 0,
        _ => false,
    }
}

// ---- frosted ice (the block hooks of ticking.rs and redstone.rs) ----
fn frosted(s: &Sim, p: P) -> bool { s.name(p[0], p[1], p[2]) == "frosted_ice" }
fn add(p: P, d: [i32; 3]) -> P { [p[0] + d[0], p[1] + d[1], p[2] + d[2]] }
/// FrostedIceBlock.fewerNeigboursThan.
pub fn fewer_neighbours(s: &Sim, p: P, i: i32) -> bool {
    let mut j = 0;
    for d in DIRS { if frosted(s, add(p, d)) { j += 1; if j >= i { return false; } } }
    true
}
/// IceBlock.melt (FrostedIceBlock.meltsInto: water).
pub fn ice_melt(s: &mut Sim, p: P) {
    if s.fl.nether { rs::remove(s, p); return; }
    let w = s.d.state_of("water", &[("level".into(), "0".into())]).unwrap_or(s.d.air);
    rs::level_set(s, p, w, 3);
    rs::neighbor_changed_at(s, p);
}
/// FrostedIceBlock.slightlyMelt: true when it melted.
fn slightly_melt(s: &mut Sim, p: P, st: u16) -> bool {
    let i: i32 = rs::pr(&s.d, st, "age").parse().unwrap_or(0);
    if i < 3 { let n = rs::with(&s.d, st, "age", &(i + 1).to_string()); rs::level_set(s, p, n, 2); false } else { ice_melt(s, p); true }
}
/// FrostedIceBlock.onPlace.
pub fn frosted_on_place(s: &mut Sim, p: P, st: u16) { let d = crate::jrand::mth_next_int(&mut s.rt.random, 60, 120); rs::schedule_block(s, p, st, d as i64); }
/// FrostedIceBlock.tick (the level's random).
pub fn frosted_tick(s: &mut Sim, p: P, st: u16) {
    let a = s.rt.random.next_int_b(3) == 0 || fewer_neighbours(s, p, 4);
    let age: i32 = rs::pr(&s.d, st, "age").parse().unwrap_or(0);
    let lb = s.d.fact(st).light_block as i32;
    if a && crate::ticking::local_brightness(s, p) > 11 - age - lb && slightly_melt(s, p, st) {
        for d in DIRS {
            let q = add(p, d);
            let Some(n) = s.blk(q[0], q[1], q[2]) else { continue };
            if s.d.block(n).name == "frosted_ice" && !slightly_melt(s, q, n) {
                let t = crate::jrand::mth_next_int(&mut s.rt.random, 20, 40);
                let now = s.blk(q[0], q[1], q[2]).unwrap_or(n);
                rs::schedule_block(s, q, now, t as i64);
            }
        }
    } else {
        let t = crate::jrand::mth_next_int(&mut s.rt.random, 20, 40);
        rs::schedule_block(s, p, st, t as i64);
    }
}
/// IceBlock.randomTick for frosted ice.
pub fn frosted_random_tick(s: &mut Sim, p: P, st: u16) {
    let lb = s.d.fact(st).light_block as i32;
    if crate::ticking::block_light(s, p) > 11 - lb { ice_melt(s, p); }
}
/// FrostedIceBlock.neighborChanged (`src` the changed neighbour's block).
pub fn frosted_neighbor_changed(s: &mut Sim, p: P, src_frosted: bool) { if src_frosted && fewer_neighbours(s, p, 2) { ice_melt(s, p); } }

/// The entity the location effects read.
pub struct Wearer { pub liv: Liv, pub ground: bool, pub vehicle: bool, pub moved: [f64; 3], pub tick: i32, pub w: f32, pub h: f32 }

impl Server {
    fn per(&mut self, id: i32) -> &mut Per {
        if self.ents.mech.per.len() > 4096 && !self.ents.mech.per.contains_key(&id) {
            let live: std::collections::HashSet<i32> = self.ents.live().map(|m| m.id).chain(self.players.iter().map(|p| p.eid)).collect();
            self.ents.mech.per.retain(|k, _| live.contains(k));
        }
        self.ents.mech.per.entry(id).or_default()
    }
    /// Entity.getBlockPosBelowThatAffectsMyMovement's block is a soul block.
    fn on_soul(&self, pos: [f64; 3]) -> bool { let c = [pos[0].floor() as i32, (pos[1] - 0.500001f32 as f64).floor() as i32, pos[2].floor() as i32]; soul_block(self.s.name(c[0], c[1], c[2])) }
    /// EntityGetter.isUnobstructed(null, the cell's cube): no entity that blocksBuilding (living ones, vehicles, primed TNT, crystals) meets it.
    fn cell_unobstructed(&self, c: P) -> bool {
        let b = [c[0] as f64, c[1] as f64, c[2] as f64, c[0] as f64 + 1.0, c[1] as f64 + 1.0, c[2] as f64 + 1.0];
        if self.players.iter().any(|p| p.gm != 3 && meets(&super::bb_of(p.pos, 0.6, p.height() as f32), &b)) { return false; }
        if self.ents.live().any(|m| meets(&m.bb(), &b)) { return false; }
        if self.ents.ride.vehicles.iter().flatten().any(|v| !v.removed && meets(&v.bb(), &b)) { return false; }
        if self.ents.tnt.iter().any(|t| !t.removed && meets(&super::bb_of(t.pos, 0.98, 0.98), &b)) { return false; }
        !self.ents.boss.dragon.crystals.iter().any(|x| !x.removed && meets(&super::bb_of(x.pos, 2.0, 2.0), &b))
    }
    /// ReplaceDisk.apply of frost walker at the wearer's position.
    pub fn frost_walk(&mut self, w: &Wearer, level: i32) {
        let j = frost_radius(level);
        let pos = w.liv.pos;
        let bp = [pos[0].floor() as i32, pos[1].floor() as i32 - 1, pos[2].floor() as i32];
        let ice = self.d.bid("frosted_ice");
        // BlockPos.betweenClosed: x fastest, then y (one layer), then z
        for z in bp[2] - j..=bp[2] + j { for x in bp[0] - j..=bp[0] + j {
            let q = [x, bp[1], z];
            let (dx, dz) = (x as f64 + 0.5 - pos[0], z as f64 + 0.5 - pos[2]);
            if !(dx * dx + dz * dz < (j * j) as f64) { continue; }
            if !matches!(self.s.name(x, bp[1] + 1, z), "air" | "cave_air" | "void_air") { continue; }
            let Some(st) = self.s.blk(x, bp[1], z) else { continue };
            if self.d.block(st).name != "water" || rs::pr(&self.d, st, "level") != "0" { continue; }
            if !self.cell_unobstructed(q) { continue; }
            if rs::level_set(&mut self.s, q, ice, 3) { self.game_event(Ge::BlockPlace, center(q), Some(&w.liv), None); }
        } }
    }
    /// EnchantmentHelper.runLocationChangedEffects for the feet's enchantments (in the item's order); the damage to the boots.
    fn location_changed(&mut self, w: &Wearer, boots: &Item, speed: &mut Attr) -> u32 {
        let mut dmg = 0;
        for (name, lvl) in boots.c.ench.clone() {
            match name.as_str() {
                "frost_walker" => if w.ground { self.frost_walk(w, lvl); },
                "soul_speed" => {
                    let soul = self.on_soul(w.liv.pos);
                    let ss = self.per(w.liv.id).ss;
                    let mut n = ss;
                    // the speed modifier: not in a vehicle and (active: on a soul block or airborne; inactive: on a soul block)
                    let bl = ss & 1 != 0;
                    if !w.vehicle && ((bl && (soul || !w.ground)) || (!bl && soul)) { if !bl { speed.set(SOUL_SPEED_ID, Op::Add, soul_speed_amount(lvl)); n |= 1; } }
                    else if bl { speed.remove(SOUL_SPEED_ID); n &= !1; }
                    // movement efficiency on a soul block
                    if soul { n |= 2; } else { n &= !2; }
                    // DamageItem: randomChance 0.04 first (the loot context's random: the level's), then on the ground on a soul block
                    let c = self.s.rt.random.next_float() < 0.04;
                    if c && w.ground && soul { dmg += 1; n |= 4; } else { n &= !4; }
                    self.per(w.liv.id).ss = n;
                }
                _ => {}
            }
        }
        dmg
    }
    /// EnchantmentHelper.stopLocationBasedEffects of the feet (boots gone or changed).
    fn stop_location(&mut self, id: i32, speed: &mut Attr) { let p = self.per(id); if p.ss & 1 != 0 { speed.remove(SOUL_SPEED_ID); } p.ss = 0; }
    /// The TICK effects of soul speed (particles, then the sound); `rng` the entity's random.
    fn soul_tick(&mut self, w: &Wearer, boots: &Item, rng: &mut crate::jrand::JRandom) {
        if boots.level("soul_speed") <= 0 { return; }
        let cond = w.tick % 5 == 0 && w.ground && (w.moved[0] * w.moved[0] + w.moved[2] * w.moved[2]).sqrt() >= 1.0E-5f32 as f64 && self.on_soul(w.liv.pos);
        if cond { let _x = rng.next_double(); let _z = rng.next_double(); }
        let c = self.s.rt.random.next_float() < 0.35;
        if c && cond { let _pitch = rng.next_float() * (1.0 - 0.6) + 0.6; }
    }
    /// Movement efficiency for LivingEntity.getBlockSpeedFactor: 1 when soul speed's effect is active.
    pub fn mech_speed_factor(&self, id: i32, f: f32) -> f32 { if self.ents.mech.per.get(&id).map_or(false, |p| p.ss & 2 != 0) { 1.0 } else { f } }

    // ---- the mobs' hooks ----
    fn mob_wearer(&self, m: &Mob) -> Wearer { Wearer { liv: m.liv(), ground: m.ground, vehicle: self.vehicle_id(m.id).is_some(), moved: m.vel, tick: m.tick_count, w: m.w, h: m.h } }
    /// LivingEntity.baseTick's start: EnchantmentHelper.tickEffects.
    pub fn mech_mob_tick_effects(&mut self, m: &mut Mob) {
        let Some(b) = m.equip[2].clone() else { return };
        if b.c.ench.is_empty() { return; }
        let w = self.mob_wearer(m);
        let mut r = std::mem::replace(&mut m.rng, crate::jrand::JRandom::new(0));
        self.soul_tick(&w, &b, &mut r);
        m.rng = r;
    }
    /// LivingEntity.onChangedBlock (`landed`: from checkFallDamage, else baseTick's lastPos check).
    pub fn mech_mob_changed_block(&mut self, m: &mut Mob, landed: bool) {
        let c = m.cell();
        let fresh = landed || { let p = self.per(m.id); let f = p.last != Some(c); p.last = Some(c); f };
        let worn = m.equip[2].as_ref().map_or(false, |b| !b.c.ench.is_empty());
        if !worn && self.ents.mech.per.get(&m.id).map_or(true, |p| p.ss == 0) { return; }
        let boots = m.equip[2].clone();
        let had = self.ents.mech.per.get(&m.id).map_or(0, |p| p.ss);
        let Some(b) = boots.filter(|b| b.level("frost_walker") > 0 || b.level("soul_speed") > 0) else { if had != 0 { let mut sp = m.a.speed.clone(); self.stop_location(m.id, &mut sp); m.a.speed = sp; } return };
        if !fresh { return; }
        let w = self.mob_wearer(m);
        let mut sp = m.a.speed.clone();
        let dmg = self.location_changed(&w, &b, &mut sp);
        m.a.speed = sp;
        if dmg > 0 {
            let max = self.d.max_damage(&b.id);
            if let Some(it) = m.equip[2].as_mut() { if max > 0 && !it.c.unbreakable { it.c.damage += dmg; if it.c.damage >= max { m.equip[2] = None; m.dirty.equip = true; } } }
        }
    }
    /// Entity.move's emission after the step clock: flyDist, then processFlappingMovement when the block under is air.
    pub fn mech_after_move(&mut self, m: &mut Mob, mv: [f64; 3], air_below: bool) {
        let fd = matches!(m.kind, Kind::Parrot | Kind::Chicken);
        if fd { self.per(m.id).fly_dist += ((mv[0] * mv[0] + mv[1] * mv[1] + mv[2] * mv[2]).sqrt() * 0.6) as f32; }
        if !air_below { return; }
        let flap = if fd {
            let speed = if m.kind == Kind::Parrot { m.pet.as_ref().map_or(0.0, |p| p.flap_speed) } else { self.per(m.id).flap_speed };
            let p = self.per(m.id);
            if p.fly_dist > p.next_flap { p.next_flap = p.fly_dist + speed / 2.0; true } else { false }
        } else { flapping(m) };
        if flap { let l = m.liv(); self.game_event(Ge::Flap, m.pos, Some(&l), None); }
    }
    /// Chicken.aiStep after LivingEntity.aiStep: flapSpeed.
    pub fn mech_chicken_flap(&mut self, m: &Mob) { let g = m.ground; let p = self.per(m.id); p.flap_speed = (p.flap_speed + if g { -1.0 } else { 4.0 } * 0.3).clamp(0.0, 1.0); }
    /// LivingEntity.onEquipItem for every slot that changed since the mob was last seen (not before its first tick ends).
    pub fn mech_mob_equip(&mut self, m: &Mob) {
        // the common case first: nothing changed, nothing cloned
        if self.ents.mech.per.get(&m.id).and_then(|p| p.equip.as_ref()).map_or(false, |o| o.iter().zip(m.equip.iter()).all(|(a, b)| a == b)) { return; }
        let now: Vec<Slot> = m.equip.to_vec();
        let old = self.per(m.id).equip.replace(now.clone());
        let Some(old) = old else { return };
        if m.first_tick { return; }
        for k in 0..6 {
            if same(&old[k], &now[k]) { continue; }
            let ev = if now[k].as_ref().map_or(false, |i| equipable(&i.id)) { Ge::Equip } else { Ge::Unequip };
            let l = m.liv(); self.game_event(ev, m.pos, Some(&l), None);
        }
    }
    /// EnderMan.teleport's TELEPORT from where it stood.
    pub fn mech_teleported(&mut self, m: &Mob, from: [f64; 3]) { let l = m.liv(); self.game_event(Ge::Teleport, from, Some(&l), None); }

    // ---- the players' hooks ----
    fn player_wearer(&mut self, pi: usize) -> Wearer {
        let p = &self.players[pi];
        let (pos, ground, h) = (p.pos, p.ground, p.height() as f32);
        let eid = p.eid;
        let prev = self.per(eid).prev.unwrap_or(pos);
        Wearer { liv: self.player_liv(pi), ground, vehicle: self.vehicle_id(eid).is_some(), moved: [pos[0] - prev[0], pos[1] - prev[1], pos[2] - prev[2]], tick: self.players[pi].tick_count as i32, w: 0.6, h }
    }
    /// LivingEntity.baseTick of a player: tickEffects first.
    pub fn mech_player_tick_effects(&mut self, pi: usize) {
        let Some(b) = self.players[pi].inv[8].clone() else { let e = self.players[pi].eid; let pos = self.players[pi].pos; self.per(e).prev = Some(pos); return };
        let w = self.player_wearer(pi);
        let mut r = std::mem::replace(&mut self.ents.thrown.player_rng, crate::jrand::JRandom::new(0));
        self.soul_tick(&w, &b, &mut r);
        self.ents.thrown.player_rng = r;
        let (e, pos) = (self.players[pi].eid, self.players[pi].pos);
        self.per(e).prev = Some(pos);
    }
    /// A player saved in another level: changeDimension to it with the saved position (after PlayerList.placeNewPlayer).
    pub fn mech_join_dimension(&mut self, eid: i32) {
        let Some((d, p, yaw, pitch)) = self.ents.mech.pending_dim.remove(&eid) else { return };
        let Some(pi) = self.players.iter().position(|x| x.eid == eid) else { return };
        self.change_dimension(pi, d, p, yaw, pitch, false);
    }
    /// EnderChestBlock.useWithoutItem: the player's ender chest (27 slots) in a 9 x 3 menu, the chest its active one.
    pub fn mech_open_ender(&mut self, pi: usize, c: P) {
        if self.players[pi].open.is_some() { self.close_menu(pi, true); }   // ServerPlayer.openMenu closes the open one first (before setActiveChest's stopOpen would run on the new chest)
        let eid = self.players[pi].eid;
        let cell = ender_cell(eid);
        let inv = self.players[pi].ender.clone();
        self.bes.insert(cell, inv);
        self.ents.mech.ender_at.insert(eid, c);
        // ChestMenu's constructor: PlayerEnderChestContainer.startOpen -> EnderChestBlockEntity.startOpen (not for a spectator): the opener count, onOpen at 0
        if self.players[pi].gm != 3 { self.ender_openers(c, true); }
        self.open_menu_as(pi, crate::serve::containers::Kind::Chest(3), vec![cell], Some("Ender Chest".into()), None);
    }
    /// ContainerOpenersCounter.incrementOpeners / decrementOpeners of an ender chest: onOpen / onClose play ENDER_CHEST_OPEN / CLOSE at the block's
    /// centre (BLOCKS, volume 0.5, pitch `level.random.nextFloat() * 0.1F + 0.9F`) when the count leaves or reaches 0 (unit h-sound).
    fn ender_openers(&mut self, c: P, open: bool) {
        let n = self.ents.mech.ender_opens.entry(c).or_insert(0);
        let was = *n;
        *n = if open { was + 1 } else { (was - 1).max(0) };
        if !(if open { was == 0 } else { was == 1 }) { return; }
        let pitch = self.s.rt.random.next_float() * 0.1f32 + 0.9f32;
        self.play_sound(None, [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5], if open { "block.ender_chest.open" } else { "block.ender_chest.close" }, crate::serve::sound::BLOCKS, 0.5, pitch);
    }
    /// ChestMenu.removed of the ender chest menu: PlayerEnderChestContainer.stopOpen (the active chest's stopOpen, then activeChest = null).
    pub fn mech_ender_closed(&mut self, pi: usize, cells: &[P]) {
        let eid = self.players[pi].eid;
        if cells.first() != Some(&ender_cell(eid)) { return; }
        if let Some(c) = self.ents.mech.ender_at.remove(&eid) { if self.players[pi].gm != 3 { self.ender_openers(c, false); } }
    }
    /// PlayerEnderChestContainer.stillValid: the active chest is still there and within reach (4); None for other menus.
    pub fn mech_ender_menu_valid(&self, pi: usize, cells: &[P]) -> Option<bool> {
        let eid = self.players[pi].eid;
        if cells.first() != Some(&ender_cell(eid)) { return None; }
        let c = self.ents.mech.ender_at.get(&eid)?;
        Some(self.s.name(c[0], c[1], c[2]) == "ender_chest" && self.players[pi].can_reach(*c, 4.0))
    }
    /// LivingEntity.baseTick's lastPos check of a player and its armour's onEquipItem (ArmorSlot.setByPlayer, setItemSlot).
    pub fn mech_player_tick(&mut self, pi: usize) {
        let eid = self.players[pi].eid;
        // the ender chest menu's slots are the player's own
        if let Some(v) = self.bes.get(&ender_cell(eid)) { if v.len() == 27 { self.players[pi].ender = v.clone(); } }
        let same_now = self.ents.mech.per.get(&eid).and_then(|p| p.equip.as_ref()).map_or(false, |o| o.iter().zip(self.players[pi].inv[5..9].iter()).all(|(a, b)| a == b));
        let now: Vec<Slot> = if same_now { vec![] } else { self.players[pi].inv[5..9].to_vec() };
        if same_now {} else if let Some(old) = self.per(eid).equip.replace(now.clone()) {
            if self.players[pi].gm != 3 {
                for k in 0..4 {
                    if same(&old[k], &now[k]) { continue; }
                    let ev = if now[k].as_ref().map_or(false, |i| equipable(&i.id)) { Ge::Equip } else { Ge::Unequip };
                    let l = self.player_liv(pi); self.game_event(ev, l.pos, Some(&l), None);
                }
            }
        }
        if self.players[pi].dead { return; }
        let p = &self.players[pi];
        let c = [p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32];
        let fresh = { let x = self.per(eid); let f = x.last != Some(c); x.last = Some(c); f };
        let had = self.ents.mech.per.get(&eid).map_or(0, |p| p.ss);
        let boots = self.players[pi].inv[8].clone().filter(|b| b.level("frost_walker") > 0 || b.level("soul_speed") > 0);
        let mut sp = std::mem::replace(&mut self.players[pi].attrs.speed, Attr::new(0.0, 0.0, 0.0));
        match boots {
            None => if had != 0 { self.stop_location(eid, &mut sp); },
            Some(b) if fresh => {
                let w = self.player_wearer(pi);
                let dmg = self.location_changed(&w, &b, &mut sp);
                if dmg > 0 && !self.players[pi].creative() {
                    let max = self.d.max_damage(&b.id);
                    if let Some(it) = self.players[pi].inv[8].as_mut() { if max > 0 && !it.c.unbreakable { it.c.damage += dmg; if it.c.damage >= max { self.players[pi].inv[8] = None; } } }
                }
            }
            _ => {}
        }
        self.players[pi].attrs.speed = sp;
    }
    /// ServerPlayer.completeUsingItem's end: stopUsingItem's ITEM_INTERACT_FINISH (`drink`: PotionItem's DRINK first).
    pub fn mech_use_finish(&mut self, pi: usize, drink: bool) {
        let l = self.player_liv(pi);
        if drink { self.game_event(Ge::Drink, l.pos, Some(&l), None); }
        self.game_event(Ge::ItemInteractFinish, l.pos, Some(&l), None);
    }

    // ---- blocks and items ----
    /// The block a player used (DoorBlock, TrapDoorBlock, FenceGateBlock: open / close; LeverBlock: activate / deactivate; ButtonBlock.press:
    /// activate; DaylightDetectorBlock: change), `old` its state before.
    pub fn mech_used_block(&mut self, pi: usize, c: P, old: u16) {
        let Some(st) = self.s.blk(c[0], c[1], c[2]) else { return };
        if st == old { return; }
        let n = self.d.block(st).name.clone();
        let on = |k: &str| rs::pr(&self.d, st, k) == "true";
        let ev = if n.ends_with("_door") || n.ends_with("_trapdoor") || n.ends_with("_fence_gate") { if on("open") { Ge::BlockOpen } else { Ge::BlockClose } }
            else if n == "lever" { if on("powered") { Ge::BlockActivate } else { Ge::BlockDeactivate } }
            else if n.ends_with("_button") { Ge::BlockActivate }
            else if n == "daylight_detector" { Ge::BlockChange }
            else { return };
        let l = self.player_liv(pi);
        let aff = if ev == Ge::BlockChange { Some(st) } else { None };
        self.game_event(ev, center(c), Some(&l), aff);
    }
    /// A player's event at a cell (FlintAndSteelItem's BLOCK_CHANGE / BLOCK_PLACE, BucketItem's FLUID_PICKUP / FLUID_PLACE).
    pub fn mech_player_event(&mut self, pi: usize, ev: Ge, c: P) { let l = self.player_liv(pi); self.game_event(ev, center(c), Some(&l), None); }
    /// TntBlock.useItemOn with flint and steel or a fire charge: TntBlock.explode (a primed TNT owned by the player, PRIME_FUSE), the block
    /// removed with flags 11, the item worn or used. True when it was a TNT block.
    pub fn mech_tnt_use(&mut self, pi: usize, slot: usize, c: P, it: &Item) -> bool {
        if !matches!(it.id.as_str(), "flint_and_steel" | "fire_charge") || self.s.name(c[0], c[1], c[2]) != "tnt" { return false; }
        let eid = self.players[pi].eid;
        self.prime_tnt(c, Some(eid), None);
        self.mech_player_event(pi, Ge::PrimeFuse, c);
        let air = self.d.air;
        rs::level_set(&mut self.s, c, air, 11);
        if self.players[pi].creative() { return true; }
        if it.id == "fire_charge" { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
        else { let max = self.d.max_damage(&it.id); if let Some(x) = self.players[pi].inv[slot].as_mut() { x.c.damage += 1; if max > 0 && x.c.damage >= max { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// TntBlock.explode(level, pos) of a TNT lit by a signal or fire: PRIME_FUSE with no source.
    pub fn mech_tnt_lit(&mut self, c: P) { self.game_event(Ge::PrimeFuse, center(c), None, None); }
    /// Creeper.tick: PRIME_FUSE when the swell starts.
    pub fn mech_creeper_prime(&mut self, m: &Mob) { let l = m.liv(); self.game_event(Ge::PrimeFuse, m.pos, Some(&l), None); }
    /// The SHEAR of a mob shorn by a player (Sheep, SnowGolem, Bogged .mobInteract): at the mob, the player the source.
    pub fn mech_sheared(&mut self, pi: usize, at: [f64; 3]) { let l = self.player_liv(pi); self.game_event(Ge::Shear, at, Some(&l), None); }
    /// Entity.addPassenger / removePassenger: ENTITY_MOUNT / ENTITY_DISMOUNT at the vehicle with the rider as the source.
    pub fn mech_mount(&mut self, rider: i32, v: i32, mount: bool) {
        let Some(at) = self.ent_pos(v) else { return };
        self.game_event_by(if mount { Ge::EntityMount } else { Ge::EntityDismount }, at, Some(rider));
    }
    /// Witch.aiStep: DRINK when the potion is done.
    pub fn mech_witch_drink(&mut self, m: &Mob) { let l = m.liv(); self.game_event(Ge::Drink, m.pos, Some(&l), None); }
    // ---- leashed boats (Boat implements Leashable) ----
    fn boat_link(&mut self, id: i32, holder: Option<i32>) {
        self.to_watchers(id, "attach_entity", crate::json::J::o(vec![("entityId", crate::json::J::n(id as f64)), ("vehicleId", crate::json::J::n(holder.unwrap_or(0) as f64))]));
    }
    /// Entity.spawnAtLocation(LEAD): an item entity with Level.random's hop and the default pickup delay.
    fn lead_at(&mut self, p: [f64; 3]) {
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let id = crate::fluid::spawn(&mut self.s, "lead", 1, p, vel, 10);
        self.ent_items.insert(id, Item::new("lead", 1));
    }
    /// Leashable.setLeashedTo for a boat (the link sent; a boat riding something stops).
    pub fn boat_set_leashed(&mut self, v: &mut super::ride::Vehicle, h: i32) {
        let d = v.leash.get_or_insert_with(Box::default);
        d.holder = Some(h); d.delayed = None;
        self.boat_link(v.id, Some(h));
        if self.vehicle_id(v.id).is_some() { self.stop_riding(v.id); }
    }
    /// Leashable.dropLeash for a boat.
    fn boat_drop_leash(&mut self, v: &mut super::ride::Vehicle, item: bool) {
        if !v.leash.as_ref().map_or(false, |d| d.holder.is_some()) { return; }
        v.leash = None;
        if item { self.lead_at(v.pos); }
        self.boat_link(v.id, None);
    }
    /// Leashable.tickLeash of a boat: restoreLeashFromSave, a dead holder drops it, past 10 the lead goes, past 6 Boat.elasticRangeLeashBehaviour
    /// (the direction to the holder scaled by distance - 6, 0.15 of it along the motion, else 0.2) and checkSlowFallDistance.
    pub fn mech_boat_tick_leash(&mut self, v: &mut super::ride::Vehicle) {
        if let Some(e) = v.leash.as_ref().and_then(|d| d.delayed) {
            let h = match e { super::leash::Delayed::Uuid(u) => self.entity_by_uuid(u), super::leash::Delayed::Pos(p) => Some(self.knot_at(p)) };
            match h { Some(h) => self.boat_set_leashed(v, h), None => if v.tick_count > 100 { self.lead_at(v.pos); v.leash = None; } }
        }
        let Some(h) = v.leash.as_ref().and_then(|d| d.holder) else { return };
        if v.removed || !self.leash_holder_at(h).map_or(false, |x| x.1) { self.boat_drop_leash(v, true); }
        let Some(h) = v.leash.as_ref().and_then(|d| d.holder) else { return };
        let Some((hp, _)) = self.leash_holder_at(h) else { return };
        let f = super::leash::distance_to(v.pos, hp);
        if f as f64 > super::leash::TOO_FAR { self.boat_drop_leash(v, true); }
        else if f as f64 > super::leash::ELASTIC {
            let d = [hp[0] - v.pos[0], hp[1] - v.pos[1], hp[2] - v.pos[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let k = f as f64 - 6.0;
            let n = if l < 1.0E-5f32 as f64 { [0.0; 3] } else { [d[0] / l * k, d[1] / l * k, d[2] / l * k] };
            let dot = v.vel[0] * n[0] + v.vel[1] * n[1] + v.vel[2] * n[2];
            let s = if dot > 0.0 { 0.15f32 as f64 } else { 0.2f32 as f64 };
            v.vel = [v.vel[0] + n[0] * s, v.vel[1] + n[1] * s, v.vel[2] + n[2] * s];
            if v.vel[1] > -0.5 && v.fall > 1.0 { v.fall = 1.0; }
        }
    }
    /// Entity.interact's lead part on a boat: the holder takes the lead off (ENTITY_INTERACT; an item unless creative), a lead in hand ties it.
    pub fn mech_boat_leash_interact(&mut self, pi: usize, id: i32, hand: usize) -> bool {
        let eid = self.players[pi].eid;
        let slot = if hand == 1 { 45 } else { 36 + self.players[pi].held.min(8) };
        let Some(i) = self.ents.ride.vehicles.iter().position(|v| v.as_ref().map_or(false, |v| v.id == id)) else { return false };
        let Some(mut v) = self.ents.ride.vehicles[i].take() else { return false };
        let holder = v.leash.as_ref().and_then(|d| d.holder);
        let mut done = false;
        if holder == Some(eid) {
            let creative = self.players[pi].creative();
            self.boat_drop_leash(&mut v, !creative);
            let at = v.pos;
            self.ents.ride.vehicles[i] = Some(v);
            self.game_event_by(Ge::EntityInteract, at, Some(eid));
            return true;
        }
        if self.players[pi].inv[slot].as_ref().map_or(false, |x| x.id == "lead") && holder.is_none() {
            self.boat_set_leashed(&mut v, eid);
            if !self.players[pi].creative() { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
            done = true;
        }
        self.ents.ride.vehicles[i] = Some(v);
        done
    }
    /// Boat.remove (killed or discarded) of a leashed boat: dropLeash(true, true).
    pub fn mech_boat_removed(&mut self, id: i32) {
        let Some(i) = self.ents.ride.vehicles.iter().position(|v| v.as_ref().map_or(false, |v| v.id == id)) else { return };
        let Some(mut v) = self.ents.ride.vehicles[i].take() else { return };
        self.boat_drop_leash(&mut v, true);
        self.ents.ride.vehicles[i] = Some(v);
    }
}
