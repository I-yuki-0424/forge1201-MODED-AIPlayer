//! Vehicles and riding as vanilla 1.21.1 (unit 9k, docs/proposed/fabric-engine/unit-9k.md). The passenger relation is generic over the
//! entity kinds (players, mobs, vehicles: an entity id each) so that other families (horses, pigs, striders) mount through the same calls:
//!   Entity:        startRiding (the cycle check, canRide with boardingCooldown and the shift key, canAddPassenger, addPassenger putting a
//!                  player first), stopRiding / removeVehicle / removePassenger (boardingCooldown 60), ejectPassengers (last first),
//!                  positionRider with getPassengerRidingPosition and getVehicleAttachmentPoint (EntityAttachments of the types, scaled for
//!                  babies, turned by the vehicle's yRot), rideTick, getControllingPassenger, push(Entity), getCollisionHorizontalEscapeVector.
//!   LivingEntity:  stopRiding -> dismountVehicle (getDismountLocationForPassenger), rideTick (fall distance reset); Player.rideTick (the
//!                  shift key dismounts); Mob.rideTick (the body follows a PathfinderMob vehicle).
//!   ServerLevel:   tick's entity loop (an entity with a vehicle is skipped, or stops riding when the vehicle is gone), tickNonPassenger /
//!                  tickPassenger (the passengers tick inside their vehicle's tick, depth first).
//!   DismountHelper and AbstractMinecart / Boat.getDismountLocationForPassenger.
//!   VehicleEntity: hurt (hurt time, direction, damage x 10, creative removal), destroy (the item; container vehicles spill their contents).
//!   The packets: ServerboundPlayerInputPacket (`steer`: setPlayerInput), ServerboundMoveVehiclePacket (`move_vehicle`: handleMoveVehicle
//!   with the "moved too quickly" and "moved wrongly" checks and ClientboundMoveVehiclePacket), ServerboundPaddleBoatPacket (`paddle`), the
//!   passenger's own move packets (only the look counts), use_entity on a vehicle (interact / attack); ServerEntity's pairing and
//!   sendChanges of the vehicles and ClientboundSetPassengersPacket.
//!   Mob jockeys: Zombie.finalizeSpawn's chicken jockey (an untaken chicken within 5, 3, 5 or a new one), Spider.finalizeSpawn's skeleton.
//! boat.rs: Boat and ChestBoat, BoatItem; cart.rs: AbstractMinecart and its kinds, MinecartItem, the detector rail's carts.
pub mod boat;
pub mod cart;
#[cfg(test)]
mod tests;

use super::super::items::{Item, Slot};
use super::{bb_of, meets, Ent, Kind, Mob, Server, Src};
use crate::jrand::{mth_cos, mth_sin, JRandom};
use crate::json::J;
use std::collections::{HashMap, HashSet};

/// Boat.Type in ordinal order (DATA_ID_TYPE).
pub const WOODS: [&str; 9] = ["oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove", "bamboo"];

/// The vehicle types the server models.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum VKind { Boat, ChestBoat, Minecart, ChestMinecart, FurnaceMinecart, HopperMinecart, TntMinecart }
impl VKind {
    pub const ALL: [VKind; 7] = [VKind::Boat, VKind::ChestBoat, VKind::Minecart, VKind::ChestMinecart, VKind::FurnaceMinecart, VKind::HopperMinecart, VKind::TntMinecart];
    pub fn name(self) -> &'static str {
        match self { VKind::Boat => "boat", VKind::ChestBoat => "chest_boat", VKind::Minecart => "minecart", VKind::ChestMinecart => "chest_minecart",
            VKind::FurnaceMinecart => "furnace_minecart", VKind::HopperMinecart => "hopper_minecart", VKind::TntMinecart => "tnt_minecart" }
    }
    pub fn of(n: &str) -> Option<VKind> { VKind::ALL.iter().copied().find(|k| k.name() == n.trim_start_matches("minecraft:")) }
    pub fn boat(self) -> bool { matches!(self, VKind::Boat | VKind::ChestBoat) }
    pub fn cart(self) -> bool { !self.boat() }
    /// EntityType.Builder.sized: boats 1.375 x 0.5625, minecarts 0.98 x 0.7.
    pub fn dims(self) -> (f32, f32) { if self.boat() { (1.375, 0.5625) } else { (0.98, 0.7) } }
    /// ContainerEntity.getContainerSize (ChestBoat 27, MinecartChest 27, MinecartHopper 5).
    pub fn size(self) -> usize { match self { VKind::ChestBoat | VKind::ChestMinecart => 27, VKind::HopperMinecart => 5, _ => 0 } }
    /// EntityType.clientTrackingRange (chunks).
    pub fn tracking(self) -> i32 { if self.boat() { 10 } else { 8 } }
    /// Boat.getMaxPassengers (ChestBoat: 1); a minecart takes one (Entity.canAddPassenger: no passenger yet).
    pub fn max_passengers(self) -> usize { match self { VKind::Boat => 2, _ => 1 } }
}
/// VehicleEntity.getDropItem: the boat's or raft's item by its wood, the minecarts' own.
pub fn item_of(k: VKind, wood: u8) -> String {
    let w = WOODS.get(wood as usize).copied().unwrap_or("oak");
    match k {
        VKind::Boat => if w == "bamboo" { "bamboo_raft".into() } else { format!("{}_boat", w) },
        VKind::ChestBoat => if w == "bamboo" { "bamboo_chest_raft".into() } else { format!("{}_chest_boat", w) },
        _ => k.name().into(),
    }
}
/// The vehicle an item makes (BoatItem's type and chest flag, MinecartItem's type).
pub fn vehicle_of_item(id: &str) -> Option<(VKind, u8)> {
    let id = id.trim_start_matches("minecraft:");
    if let Some(k) = VKind::of(id) { if k.cart() { return Some((k, 0)); } }
    if id == "bamboo_raft" { return Some((VKind::Boat, 8)); }
    if id == "bamboo_chest_raft" { return Some((VKind::ChestBoat, 8)); }
    if let Some(w) = id.strip_suffix("_chest_boat") { return WOODS.iter().position(|x| *x == w).map(|i| (VKind::ChestBoat, i as u8)); }
    if let Some(w) = id.strip_suffix("_boat") { return WOODS.iter().position(|x| *x == w).map(|i| (VKind::Boat, i as u8)); }
    None
}
/// The block entity map's key of a vehicle's container: a cell no block can be at (the menus, clicks and hoppers find Items by cell).
pub fn vcell(id: i32) -> [i32; 3] { [id, -(1 << 28), 0x7E57] }

/// Boat.Status.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status { InWater, UnderWater, UnderFlowingWater, OnLand, InAir }

/// The player's input while riding (ServerPlayer.setPlayerInput: xxa, zza, jumping; the shift key goes to the player).
#[derive(Clone, Copy, Debug, Default)]
pub struct Input { pub xxa: f32, pub zza: f32, pub jump: bool }

/// A boat or minecart.
#[derive(Clone, Debug)]
pub struct Vehicle {
    pub id: i32, pub kind: VKind, pub wood: u8,
    pub pos: [f64; 3], pub old: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32, pub yaw_o: f32,
    pub ground: bool, pub hcoll: bool, pub vcoll: bool, pub fall: f32, pub removed: bool, pub first_tick: bool, pub tick_count: i32, pub rng: JRandom,
    pub in_water: bool, pub fh_water: f64, pub fh_lava: f64,
    /// VehicleEntity: DATA_ID_HURT, DATA_ID_HURTDIR, DATA_ID_DAMAGE.
    pub hurt: i32, pub hurt_dir: i32, pub damage: f32,
    // Boat
    pub status: Option<Status>, pub old_status: Option<Status>, pub water_level: f64, pub land_friction: f32, pub inv_friction: f32, pub out_of_control: f32,
    pub delta_rot: f32, pub paddle: [bool; 2], pub paddle_pos: [f32; 2], pub last_yd: f64, pub bubble_time: i32, pub above_bubble: bool, pub bubble_down: bool,
    // AbstractMinecart, MinecartFurnace (fuel, xPush / zPush), MinecartHopper (enabled), MinecartTNT (fuse)
    pub flipped: bool, pub on_rails: bool, pub fuel: i32, pub push: [f64; 2], pub enabled: bool, pub fuse: i32,
    /// ServerEntity: (position sent, yaw byte, pitch byte), tick count, teleport delay, ground, motion sent; hasImpulse and hurtMarked;
    /// the entity data as last sent.
    pub sent: Option<([f64; 3], i64, i64)>, pub track_ticks: i64, pub track_delay: i32, pub track_ground: bool, pub sent_vel: [f64; 3],
    pub impulse: bool, pub hurt_marked: bool, pub sent_meta: Vec<(i64, &'static str, f64)>,
    /// Entity.uuid (a new vehicle's from its id, as the mobs'); Boat's Leashable.LeashData (mob/mech.rs).
    pub uuid: u128, pub leash: Option<Box<super::leash::Data>>,
    /// Entity.remainingFireTicks (-getFireImmuneTicks() = -1 when new; Entity.load of a tag without Fire: 0, until the first move).
    pub fire: i32,
}
impl Vehicle {
    pub fn w(&self) -> f32 { self.kind.dims().0 }
    pub fn h(&self) -> f32 { self.kind.dims().1 }
    pub fn bb(&self) -> [f64; 6] { bb_of(self.pos, self.w(), self.h()) }
    pub fn cell(&self) -> [i32; 3] { [self.pos[0].floor() as i32, self.pos[1].floor() as i32, self.pos[2].floor() as i32] }
    /// The entity data as (index, serializer, value): VehicleEntity 8-10, Boat 11-14, AbstractMinecart 11-13, MinecartFurnace 14.
    pub fn meta(&self) -> Vec<(i64, &'static str, f64)> {
        let mut v = vec![(8, "int", self.hurt as f64), (9, "int", self.hurt_dir as f64), (10, "float", self.damage as f64)];
        if self.kind.boat() { v.extend([(11, "int", self.wood as f64), (12, "boolean", self.paddle[0] as i64 as f64), (13, "boolean", self.paddle[1] as i64 as f64), (14, "int", self.bubble_time as f64)]); }
        else {
            // DATA_ID_DISPLAY_BLOCK (the air state), DATA_ID_DISPLAY_OFFSET (getDefaultDisplayOffset: 6, chest 8, hopper 1), DATA_ID_CUSTOM_DISPLAY
            let off = match self.kind { VKind::ChestMinecart => 8, VKind::HopperMinecart => 1, _ => 6 };
            v.extend([(11, "int", 0.0), (12, "int", off as f64), (13, "boolean", 0.0)]);
            if self.kind == VKind::FurnaceMinecart { v.push((14, "boolean", (self.fuel > 0) as i64 as f64)); }
        }
        v
    }
    /// SynchedEntityData's defaults (getNonDefaultValues at pairing).
    fn default_meta(&self) -> Vec<(i64, &'static str, f64)> {
        let mut d = Vehicle::new(self.id, self.kind, 0, self.pos, 0.0, JRandom::new(0));
        d.fuel = 0; d.meta()
    }
    pub fn new(id: i32, kind: VKind, wood: u8, pos: [f64; 3], yaw: f32, rng: JRandom) -> Vehicle {
        Vehicle { id, kind, wood, pos, old: pos, vel: [0.0; 3], yaw, pitch: 0.0, yaw_o: yaw, ground: false, hcoll: false, vcoll: false, fall: 0.0, removed: false, first_tick: true,
            tick_count: 0, rng, in_water: false, fh_water: 0.0, fh_lava: 0.0, hurt: 0, hurt_dir: 1, damage: 0.0,
            status: None, old_status: None, water_level: 0.0, land_friction: 0.0, inv_friction: 0.0, out_of_control: 0.0, delta_rot: 0.0, paddle: [false; 2], paddle_pos: [0.0; 2],
            last_yd: 0.0, bubble_time: 0, above_bubble: false, bubble_down: false,
            flipped: false, on_rails: false, fuel: 0, push: [0.0; 2], enabled: true, fuse: -1,
            sent: None, track_ticks: 0, track_delay: 0, track_ground: false, sent_vel: [0.0; 3], impulse: false, hurt_marked: false, sent_meta: vec![],
            uuid: ((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128, leash: None, fire: -1 }
    }
}

/// The level's riding state: the vehicles, who rides what, the players' inputs, what the clients were told.
#[derive(Default)]
pub struct Rides {
    pub vehicles: Vec<Option<Box<Vehicle>>>,
    /// Entity.vehicle and Entity.passengers (in order) for every entity kind.
    pub vehicle_of: HashMap<i32, i32>, pub passengers: HashMap<i32, Vec<i32>>,
    /// Entity.boardingCooldown.
    pub cooldown: HashMap<i32, i32>,
    /// Chicken.isChickenJockey.
    pub chicken_jockeys: HashSet<i32>,
    /// Passengers made by finalizeSpawn before their vehicle is in the level (addFreshEntityWithPassengers adds them after it).
    pub pending: Vec<Mob>,
    /// The riding players' input and their deltaMovement (LivingEntity.travel in the player's doTick; rideTick zeroes it).
    pub input: HashMap<i32, Input>, pub pvel: HashMap<i32, [f64; 3]>,
    /// ServerEntity.lastPassengers of each vehicle; the (player, vehicle) pairs whose pairing sent the passengers.
    pub sent_passengers: HashMap<i32, Vec<i32>>, pub paired: HashSet<(i32, i32)>,
    /// ServerGamePacketListenerImpl.lastVehicle with vehicleFirstGood and vehicleLastGood, per player.
    pub vgood: HashMap<i32, (i32, [f64; 3], [f64; 3])>,
    /// Lava hurts and ejections a vehicle's tick asks for, done once it is back in the level.
    pub lava_pending: Vec<i32>, pub eject_after: Vec<i32>,
    /// Detector rails a cart's checkInsideBlocks touched; MinecartTNT explosions due (cart, speed squared).
    pub detectors: Vec<[i32; 3]>, pub explode: Vec<(i32, f64)>,
    /// ServerEntity.wasRiding of the mobs.
    pub was_riding: HashSet<i32>,
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (0..3).map(|k| (a[k] - b[k]).powi(2)).sum() }
/// Vec3.yRot(f).
pub fn y_rot(v: [f64; 3], f: f32) -> [f64; 3] { let (g, h) = (mth_cos(f) as f64, mth_sin(f) as f64); [v[0] * g + v[2] * h, v[1], v[2] * g - v[0] * h] }
fn wrap(f: f32) -> f32 { super::wrap(f) }

impl Server {
    // ---- lookup over every entity kind ----
    pub fn vehicle(&self, id: i32) -> Option<&Vehicle> { self.ents.ride.vehicles.iter().flatten().find(|v| v.id == id).map(|b| &**b) }
    pub fn vehicle_mut(&mut self, id: i32) -> Option<&mut Vehicle> { self.ents.ride.vehicles.iter_mut().flatten().find(|v| v.id == id).map(|b| &mut **b) }
    fn vtake(&mut self, id: i32) -> Option<Box<Vehicle>> { self.ents.ride.vehicles.iter_mut().find(|v| v.as_ref().map_or(false, |v| v.id == id))?.take() }
    fn vput(&mut self, v: Box<Vehicle>) { if let Some(s) = self.ents.ride.vehicles.iter_mut().find(|s| s.is_none()) { *s = Some(v); } }
    fn pidx_of(&self, eid: i32) -> Option<usize> { self.players.iter().position(|p| p.eid == eid) }
    /// Entity.position of a player, mob or vehicle.
    pub fn ent_pos(&self, id: i32) -> Option<[f64; 3]> {
        if let Some(pi) = self.pidx_of(id) { return Some(self.players[pi].pos); }
        if let Some(m) = self.ents.get(id) { return Some(m.pos); }
        self.vehicle(id).map(|v| v.pos)
    }
    /// The entity's width and height (EntityDimensions of its pose and age).
    fn ent_dims(&self, id: i32) -> Option<(f32, f32)> {
        if let Some(pi) = self.pidx_of(id) { return Some((0.6, self.players[pi].height() as f32)); }
        if let Some(m) = self.ents.get(id) { return Some((m.w, m.h)); }
        self.vehicle(id).map(|v| v.kind.dims())
    }
    fn ent_box(&self, id: i32) -> Option<[f64; 6]> { let p = self.ent_pos(id)?; let (w, h) = self.ent_dims(id)?; Some(bb_of(p, w, h)) }
    fn ent_yaw(&self, id: i32) -> f32 {
        if let Some(pi) = self.pidx_of(id) { return self.players[pi].yaw as f32; }
        if let Some(m) = self.ents.get(id) { return m.yaw; }
        self.vehicle(id).map_or(0.0, |v| v.yaw)
    }
    /// Entity.isRemoved (a dead player counts: its entity is replaced on respawn).
    pub fn ent_removed(&self, id: i32) -> bool {
        if let Some(pi) = self.pidx_of(id) { return self.players[pi].dead; }
        if let Some(m) = self.ents.get(id) { return m.removed; }
        self.vehicle(id).map_or(true, |v| v.removed)
    }
    fn ent_vel(&self, id: i32) -> [f64; 3] {
        if self.pidx_of(id).is_some() { return self.ents.ride.pvel.get(&id).copied().unwrap_or([0.0; 3]); }
        if let Some(m) = self.ents.get(id) { return m.vel; }
        self.vehicle(id).map_or([0.0; 3], |v| v.vel)
    }
    fn ent_set_vel(&mut self, id: i32, v: [f64; 3]) {
        if let Some(m) = self.ents.get_mut(id) { m.vel = v; return; }
        if let Some(x) = self.vehicle_mut(id) { x.vel = v; }
    }
    /// Entity.push(x, y, z): the motion plus the push, hasImpulse (a player's own client moves it: not modelled).
    fn ent_push(&mut self, id: i32, d: [f64; 3]) {
        if let Some(m) = self.ents.get_mut(id) { for k in 0..3 { m.vel[k] += d[k]; } m.impulse = true; return; }
        if let Some(v) = self.vehicle_mut(id) { for k in 0..3 { v.vel[k] += d[k]; } v.impulse = true; }
    }
    /// Entity.isPushable: living entities alive, not spectators, not on a ladder; boats and minecarts.
    fn ent_pushable(&self, id: i32) -> bool {
        if let Some(pi) = self.pidx_of(id) { let p = &self.players[pi]; return !p.dead && p.gm != 3; }
        if let Some(m) = self.ents.get(id) { return m.alive() && !self.on_climbable(m); }
        self.vehicle(id).map_or(false, |v| !v.removed)
    }
    fn set_ent_pos(&mut self, id: i32, p: [f64; 3]) {
        if let Some(pi) = self.pidx_of(id) { self.players[pi].pos = p; return; }
        if let Some(&i) = self.ents.ix.get(&id) {
            if let Some(mut m) = self.ents.mobs.get_mut(i).and_then(|s| s.take()) { m.pos = p; self.refile(&mut m); self.ents.mobs[i] = Some(m); }
            return;
        }
        if let Some(v) = self.vehicle_mut(id) { v.pos = p; }
    }

    // ---- the passenger relation (Entity) ----
    pub fn vehicle_id(&self, id: i32) -> Option<i32> { self.ents.ride.vehicle_of.get(&id).copied() }
    pub fn passengers_of(&self, id: i32) -> Vec<i32> { self.ents.ride.passengers.get(&id).cloned().unwrap_or_default() }
    /// Entity.getRootVehicle.
    pub fn root_vehicle(&self, mut id: i32) -> i32 { let mut n = 0; while let Some(v) = self.vehicle_id(id) { id = v; n += 1; if n > 64 { break; } } id }
    /// Entity.getControllingPassenger: Boat's first passenger when living; Mob's first passenger when it is a mob (canControlVehicle); none
    /// for minecarts and players. Other families (UNIT 9h: horses, pigs, striders) override it for their own kinds.
    pub fn controlling_passenger(&self, v: i32) -> Option<i32> {
        let first = *self.ents.ride.passengers.get(&v)?.first()?;
        let living = self.pidx_of(first).is_some() || self.ents.get(first).is_some();
        if let Some(x) = self.vehicle(v) { return (x.kind.boat() && living).then_some(first); }
        // Pig and AbstractHorse: a player in the saddle (mob/breed.rs)
        if let Some(p) = self.fam_controller(v, first) { return Some(p); }
        if self.ents.get(v).is_some() { return self.ents.get(first).is_some().then_some(first); }
        None
    }
    /// Entity.canAddPassenger: a boat takes two (a chest boat one) and none while its eyes are in water; anything else one.
    fn can_add_passenger(&mut self, v: i32) -> bool {
        let n = self.passengers_of(v).len();
        if let Some(x) = self.vehicle(v) {
            if x.kind.boat() { let (k, eye) = (x.kind, [x.pos[0], x.pos[1] + 0.5625, x.pos[2]]); return n < k.max_passengers() && !self.vehicle_eye_in_water(eye); }
            return n == 0;
        }
        // Camel.canAddPassenger (mob/horse/)
        if let Some(b) = self.fam_can_add_passenger(v, n) { return b; }
        n == 0
    }
    /// Entity.isEyeInFluid(WATER) of an entity whose eyes are at `eye` (updateFluidOnEyes: the water's surface above the eye, less 0.11111111).
    fn vehicle_eye_in_water(&mut self, eye: [f64; 3]) -> bool {
        let d = eye[1] - 0.11111111f32 as f64;
        let c = [eye[0].floor() as i32, d.floor() as i32, eye[2].floor() as i32];
        self.water_height(c).map_or(false, |h| c[1] as f64 + h as f64 > d)
    }
    /// FluidState.getHeight of water at `c`: 1 under more water, else its amount / 9; None when there is no water.
    pub fn water_height(&mut self, c: [i32; 3]) -> Option<f32> {
        let fs = crate::fluid::fluid_at(&mut self.s, c)?;
        if fs.f != crate::fluid::Fl::Water { return None; }
        let above = crate::fluid::fluid_at(&mut self.s, [c[0], c[1] + 1, c[2]]).map_or(false, |a| a.f == crate::fluid::Fl::Water);
        Some(if above { 1.0 } else { (if fs.falling { 8 } else { fs.amount }) as f32 / 9.0 })
    }
    /// Entity.canRide: the shift key up and no boarding cooldown.
    fn can_ride(&self, id: i32) -> bool {
        let shift = self.pidx_of(id).map_or(false, |pi| self.players[pi].sneak);
        !shift && self.ents.ride.cooldown.get(&id).copied().unwrap_or(0) <= 0
    }
    /// Entity.startRiding(vehicle, force).
    pub fn start_riding(&mut self, rider: i32, v: i32, force: bool) -> bool {
        if self.vehicle_id(rider) == Some(v) || rider == v { return false; }
        // no cycles: the vehicle may not ride the rider
        let mut e = v; let mut n = 0;
        while let Some(x) = self.vehicle_id(e) { if x == rider { return false; } e = x; n += 1; if n > 64 { return false; } }
        if !(force || (self.can_ride(rider) && self.can_add_passenger(v))) { return false; }
        if self.vehicle_id(rider).is_some() { self.stop_riding(rider); }
        self.ents.ride.vehicle_of.insert(rider, v);
        // Entity.addPassenger: a player goes first unless the first passenger is a player
        let first_player = self.passengers_of(v).first().map_or(false, |f| self.pidx_of(*f).is_some());
        let list = self.ents.ride.passengers.entry(v).or_default();
        if !list.is_empty() && self.players.iter().any(|p| p.eid == rider) && !first_player { list.insert(0, rider); } else { list.push(rider); }
        // addPassenger's ENTITY_MOUNT (mech.rs)
        self.mech_mount(rider, v, true);
        // Mob.startRiding: the lead is dropped (leash.rs)
        self.leash_on_mount(rider);
        true
    }
    /// Entity.removeVehicle -> removePassenger (boardingCooldown 60).
    fn remove_vehicle(&mut self, rider: i32) -> Option<i32> {
        let v = self.ents.ride.vehicle_of.remove(&rider)?;
        if let Some(l) = self.ents.ride.passengers.get_mut(&v) { l.retain(|x| *x != rider); if l.is_empty() { self.ents.ride.passengers.remove(&v); } }
        self.ents.ride.cooldown.insert(rider, 60);
        // removePassenger's ENTITY_DISMOUNT (mech.rs)
        self.mech_mount(rider, v, false);
        Some(v)
    }
    /// LivingEntity.stopRiding (players and mobs dismount; a vehicle riding something just leaves it).
    pub fn stop_riding(&mut self, rider: i32) {
        let Some(v) = self.remove_vehicle(rider) else { return };
        if self.vehicle(rider).is_some() { return; }
        self.ents.ride.pvel.remove(&rider);
        // dismountVehicle
        let p = if self.ent_removed(rider) { self.ent_pos(rider) }
            else if !self.ent_removed(v) && !self.ent_pos(v).map_or(false, |q| { let n = self.name_at([q[0].floor() as i32, q[1].floor() as i32, q[2].floor() as i32]); n == "nether_portal" || n == "end_portal" || n == "end_gateway" }) { self.dismount_location(v, rider) }
            else { match (self.ent_pos(rider), self.ent_pos(v)) { (Some(a), Some(b)) => Some([a[0], a[1].max(b[1]), a[2]]), (a, _) => a } };
        if let Some(p) = p { self.set_ent_pos(rider, p); }
    }
    /// Entity.ejectPassengers: the last passenger first.
    pub fn eject_passengers(&mut self, v: i32) { for r in self.passengers_of(v).into_iter().rev() { self.stop_riding(r); } }

    // ---- positions ----
    /// getPassengerAttachmentPoint of the vehicle (EntityType passengerAttachments, Boat's and AbstractMinecart's overrides; the AT_HEIGHT
    /// fallback (0, height, 0) for the others), scaled by a baby's age scale, turned by the vehicle's yRot (EntityAttachments.transformPoint).
    fn passenger_point(&self, v: i32, rider: i32) -> [f64; 3] {
        let ix = self.passengers_of(v).iter().position(|x| *x == rider).unwrap_or(0);
        let rider_animal = self.ents.get(rider).map_or(false, |m| m.kind.animal());
        if let Some(x) = self.vehicle(v) {
            if x.kind.boat() {
                // Boat.getPassengerAttachmentPoint: the second seat; ChestBoat's single seat 0.15 forward
                let mut g = if x.kind == VKind::ChestBoat { 0.15f32 } else { 0.0 };
                let n = self.passengers_of(v).len();
                if n > 1 { g = if ix == 0 { 0.2 } else { -0.6 }; if rider_animal { g += 0.2; } }
                let y = if x.wood == 8 { (x.h() * 0.8888889f32) as f64 } else { (x.h() / 3.0) as f64 };
                return y_rot([0.0, y, g as f64], -x.yaw * super::DEG);
            }
            // AbstractMinecart: villagers sit lower
            if self.ents.get(rider).map_or(false, |m| m.kind == Kind::Villager) { return [0.0; 3]; }
            return y_rot([0.0, 0.1875f32 as f64, 0.0], -x.yaw * super::DEG);
        }
        // the passengerAttachments of unit U2's kinds and Pig, Cow, Sheep (mob/horse/)
        if let Some(p) = self.fam_passenger_point(v, rider, ix) { return p; }
        if let Some(m) = self.ents.get(v) {
            let s = if m.baby { 0.5 } else { 1.0 };
            let p = match m.kind { Kind::Chicken => [0.0, 0.7, -0.1], Kind::Spider => [0.0, 0.765f32 as f64, 0.0], Kind::Zombie => [0.0, 2.0125f32 as f64, 0.0], k => [0.0, k.dims().1 as f64, 0.0] };
            return y_rot([p[0] * s, p[1] * s, p[2] * s], -m.yaw * super::DEG);
        }
        let h = self.ent_dims(v).map_or(0.0, |d| d.1 as f64);
        [0.0, h, 0.0]
    }
    /// getVehicleAttachmentPoint of the rider: Player.DEFAULT_VEHICLE_ATTACHMENT (0, 0.6, 0), ridingOffset(-0.7) of zombies and skeletons
    /// (scaled for babies), the feet for the rest.
    fn vehicle_point(&self, rider: i32) -> [f64; 3] {
        if self.pidx_of(rider).is_some() { return [0.0, 0.6f32 as f64, 0.0]; }
        if let Some(m) = self.ents.get(rider) { if matches!(m.kind, Kind::Zombie | Kind::Skeleton) { return [0.0, 0.7f32 as f64 * if m.baby { 0.5 } else { 1.0 }, 0.0]; } }
        [0.0; 3]
    }
    /// Entity.positionRider (with Boat's turn and clampRotation, Chicken's body rotation).
    pub fn position_rider(&mut self, v: i32, rider: i32) {
        if self.vehicle_id(rider) != Some(v) { return; }
        let Some(vp) = self.ent_pos(v) else { return };
        let (a, b) = (self.passenger_point(v, rider), self.vehicle_point(rider));
        let q = [vp[0] + a[0], vp[1] + a[1], vp[2] + a[2]];
        self.set_ent_pos(rider, [q[0] - b[0], q[1] - b[1], q[2] - b[2]]);
        let full = self.vehicle(v).map_or(false, |x| self.passengers_of(v).len() == x.kind.max_passengers());
        if let Some((dr, by)) = self.vehicle(v).filter(|x| x.kind.boat()).map(|x| (x.delta_rot, x.yaw)) {
            if let Some(m) = self.ents.get_mut(rider) {
                m.yaw += dr; m.head += dr;
                // Boat.clampRotation
                m.body = by;
                let f = wrap(m.yaw - by); let g = f.clamp(-105.0, 105.0);
                m.yaw_o += g - f; m.yaw += g - f; m.head = m.yaw;
                if m.kind.animal() && full { let i = if m.id % 2 == 0 { 90.0 } else { 270.0 }; m.body += i; m.head += i; }
            }
        }
        if let Some(body) = self.ents.get(v).filter(|m| m.kind == Kind::Chicken).map(|m| m.body) { if let Some(m) = self.ents.get_mut(rider) { m.body = body; } }
    }
    /// The block's collision shape unless it is climbable or an open trapdoor (DismountHelper.nonClimbableShape): its top, or None.
    fn non_climbable_top(&self, c: [i32; 3]) -> Option<f64> {
        let bf = self.bf(c);
        if bf.climbable || (bf.trapdoor && self.prop(c, "open") == "true") { return None; }
        let id = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        crate::fluid::coll(&self.d, id).iter().map(|b| b[4]).fold(None, |m: Option<f64>, y| Some(m.map_or(y, |m| m.max(y))))
    }
    fn block_top(&self, c: [i32; 3]) -> Option<f64> {
        let id = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        crate::fluid::coll(&self.d, id).iter().map(|b| b[4]).fold(None, |m: Option<f64>, y| Some(m.map_or(y, |m| m.max(y))))
    }
    /// CollisionGetter.getBlockFloorHeight(shape, below): the shape's top, else the top of the one below less 1 when that one is full height.
    fn floor_height(&self, c: [i32; 3], climb: bool) -> f64 {
        let f = |q: [i32; 3]| if climb { self.non_climbable_top(q) } else { self.block_top(q) };
        match f(c) { Some(y) => y, None => match f([c[0], c[1] - 1, c[2]]) { Some(d) if d >= 1.0 => d - 1.0, _ => f64::NEG_INFINITY } }
    }
    /// The rider's dismount poses with their (width, height): Player STANDING, CROUCHING, SWIMMING; a mob STANDING.
    fn dismount_poses(&self, rider: i32) -> Vec<(f32, f32)> {
        if self.pidx_of(rider).is_some() { return vec![(0.6, 1.8), (0.6, 1.5), (0.6, 0.6)]; }
        vec![self.ent_dims(rider).unwrap_or((0.6, 1.8))]
    }
    /// Entity.getDismountLocationForPassenger with the overrides of Boat and AbstractMinecart.
    pub fn dismount_location(&mut self, v: i32, rider: i32) -> Option<[f64; 3]> {
        let vb = self.ent_box(v)?;
        let vp = self.ent_pos(v)?;
        let fallback = [vp[0], vb[4], vp[2]];
        // Pig's and AbstractHorse's getDismountLocationForPassenger (mob/breed.rs, mob/horse/)
        if self.ents.get(v).is_some() { if let Some(p) = self.fam_dismount(v, rider) { return Some(p); } }
        let Some(x) = self.vehicle(v).cloned() else { return Some(fallback) };
        let rw = self.ent_dims(rider).map_or(0.6, |d| d.0);
        let poses = self.dismount_poses(rider);
        if x.kind.boat() {
            // Boat: one step out sideways from the rider's look (getCollisionHorizontalEscapeVector), the floor there or one below
            let e = escape_vector((x.w() * std::f32::consts::SQRT_2) as f64, rw as f64, self.ent_yaw(rider));
            let (d, z) = (x.pos[0] + e[0], x.pos[2] + e[2]);
            let c = [d.floor() as i32, vb[4].floor() as i32, z.floor() as i32];
            let below = [c[0], c[1] - 1, c[2]];
            if self.water_height(below).is_none() {
                let mut list = vec![];
                let f = self.floor_height(c, false); if f.is_finite() && f < 1.0 { list.push([d, c[1] as f64 + f, z]); }
                let g = self.floor_height(below, false); if g.is_finite() && g < 1.0 { list.push([d, below[1] as f64 + g, z]); }
                for &(w, h) in &poses { for p in &list { if !super::collides(&self.s, &bb_of(*p, w, h)) { return Some(*p); } } }
            }
            return Some(fallback);
        }
        // AbstractMinecart: the cells around in DismountHelper.offsetsForDirection(getMotionDirection) at heights 0, 1, -1
        let dir = cart::motion_direction(&x);
        let offs = offsets_for(dir);
        let bp = x.cell();
        for (pi, &(w, h)) in poses.iter().enumerate() {
            let f = w.min(1.0) as f64 / 2.0;
            let heights: &[i32] = if pi == 2 { &[0, 1] } else { &[0, 1, -1] };
            for &i in heights { for js in &offs {
                let c = [bp[0] + js[0], bp[1] + i, bp[2] + js[1]];
                let d = self.floor_height(c, true);
                if d.is_finite() && d < 1.0 {
                    let p = [c[0] as f64 + 0.5, c[1] as f64 + d, c[2] as f64 + 0.5];
                    if !super::collides(&self.s, &[p[0] - f, p[1], p[2] - f, p[0] + f, p[1] + h as f64, p[2] + f]) { return Some(p); }
                }
            } }
        }
        Some(fallback)
    }

    // ---- the entity phase ----
    /// ServerLevel.tick's loop for an entity with a vehicle (checkDespawn first): true when its vehicle ticks it; when the vehicle is gone or
    /// does not carry it any more it stops riding and ticks on its own.
    pub fn ride_skip(&mut self, id: i32) -> bool {
        let Some(v) = self.vehicle_id(id) else { return false };
        if !self.ent_removed(v) && self.passengers_of(v).contains(&id) {
            if let Some(&i) = self.ents.ix.get(&id) {
                if let Some(mut m) = self.ents.mobs.get_mut(i).and_then(|s| s.take()) {
                    if !m.removed { if self.difficulty == 0 && m.kind.monster() { m.removed = true; } else { self.check_despawn(&mut m); } }
                    self.ents.mobs[i] = Some(m);
                }
            }
            return true;
        }
        self.stop_riding(id);
        false
    }
    /// The passengers of `v` after its tick (ServerLevel.tickNonPassenger's loop -> tickPassenger).
    pub fn tick_passengers(&mut self, v: i32) { for r in self.passengers_of(v) { self.tick_passenger(v, r, 0); } }
    /// ServerLevel.tickPassenger.
    fn tick_passenger(&mut self, v: i32, r: i32, depth: u32) {
        if self.ent_removed(r) || self.vehicle_id(r) != Some(v) { self.stop_riding(r); return; }
        self.ride_tick(v, r);
        if depth < 16 { for p in self.passengers_of(r) { self.tick_passenger(r, p, depth + 1); } }
    }
    /// rideTick of each kind: Player (the shift key dismounts), Mob / LivingEntity / Entity (motion zero, the tick, positionRider, the fall
    /// distance reset, the body of a mob vehicle), a vehicle on a vehicle.
    fn ride_tick(&mut self, v: i32, r: i32) {
        if let Some(pi) = self.pidx_of(r) {
            if self.players[pi].sneak { self.stop_riding(r); self.players[pi].sneak = false; self.sneak_meta(pi); return; }
            self.ents.ride.pvel.insert(r, [0.0; 3]);
            self.position_rider(v, r);
            return;
        }
        if let Some(&i) = self.ents.ix.get(&r) {
            let Some(mut m) = self.ents.mobs.get_mut(i).and_then(|s| s.take()) else { return };
            m.old = m.pos; m.yaw_o = m.yaw; m.pitch_o = m.pitch;
            m.tick_count += 1;
            m.vel = [0.0; 3];
            self.mob_tick(&mut m);
            self.ents.mobs[i] = Some(m);
            self.position_rider(v, r);
            let body = self.ents.get(v).filter(|_| self.controlling_passenger(v) == Some(r)).map(|x| x.body);
            if let Some(m) = self.ents.get_mut(r) { m.fall = 0.0; if let Some(b) = body { m.body = b; } }
            return;
        }
        if self.vehicle(r).is_some() {
            if let Some(x) = self.vehicle_mut(r) { x.old = x.pos; x.yaw_o = x.yaw; x.tick_count += 1; x.vel = [0.0; 3]; }
            self.vehicle_tick(r);
            self.position_rider(v, r);
        }
    }
    /// A vehicle in the entity list (tickNonPassenger): skipped while it rides; else its tick, then its passengers'.
    pub fn vehicle_tick_root(&mut self, id: i32) {
        if self.vehicle(id).map_or(true, |v| v.removed) || self.ride_skip(id) { return; }
        if !self.vehicle(id).map_or(false, |v| self.s.blk(v.pos[0].floor() as i32, 0, v.pos[2].floor() as i32).is_some()) { return; }
        if let Some(x) = self.vehicle_mut(id) { x.old = x.pos; x.yaw_o = x.yaw; x.tick_count += 1; }
        self.vehicle_tick(id);
        self.tick_passengers(id);
    }
    fn vehicle_tick(&mut self, id: i32) {
        let Some(mut v) = self.vtake(id) else { return };
        if v.kind.boat() { self.boat_tick(&mut v); } else { self.cart_tick(&mut v); }
        self.vput(v);
        // the entity checks that need the vehicle back in the level
        if self.vehicle(id).map_or(false, |v| v.kind.boat()) { self.boat_after_tick(id); } else { self.cart_after_tick(id); }
    }
    /// Entity.baseTick's boardingCooldown, for every entity once a tick (the server counts them in its entity phase).
    pub fn ride_cooldowns(&mut self) { self.ents.ride.cooldown.retain(|_, c| { *c -= 1; *c > 0 }); }
    /// Entity.setRemoved: a removed entity leaves its vehicle and its passengers leave it; the removed vehicles leave the level (with
    /// entity_destroy). Runs as the entity phase sweeps.
    pub fn ride_sweep(&mut self) {
        let gone: Vec<i32> = self.ents.ride.vehicle_of.keys().chain(self.ents.ride.passengers.keys()).copied().filter(|id| self.ent_removed(*id)).collect();
        for id in gone {
            if self.vehicle_id(id).is_some() { self.stop_riding(id); }
            self.eject_passengers(id);
        }
        let dead: Vec<i32> = self.ents.ride.vehicles.iter().flatten().filter(|v| v.removed).map(|v| v.id).collect();
        if dead.is_empty() { return; }
        // Boat.remove: a leashed boat drops its lead (mob/mech.rs)
        for id in &dead { self.mech_boat_removed(*id); }
        for id in &dead { self.ents.ev.push(super::track::Ev::Gone(*id)); self.bes.remove(&vcell(*id)); self.ents.ride.sent_passengers.remove(id); }
        self.ents.ride.vehicles.retain(|v| v.as_ref().map_or(false, |v| !v.removed));
        self.ents.order.retain(|e| !matches!(e, Ent::Vehicle(i) if dead.contains(i)));
        self.sync_carts();
    }
    /// Chicken.isChickenJockey (removeWhenFarAway, no eggs, 10 experience).
    pub fn chicken_jockey(&self, id: i32) -> bool { self.ents.ride.chicken_jockeys.contains(&id) }

    // ---- spawning ----
    /// ServerLevel.addFreshEntity of a vehicle.
    pub fn add_vehicle(&mut self, kind: VKind, wood: u8, pos: [f64; 3], yaw: f32) -> i32 {
        let id = self.alloc_eid();
        let rng = self.ents.rng();
        let v = Vehicle::new(id, kind, wood, pos, yaw, rng);
        if kind.size() > 0 { self.bes.insert(vcell(id), vec![None; kind.size()]); }
        self.ents.ride.vehicles.push(Some(Box::new(v)));
        self.ents.order.push(Ent::Vehicle(id));
        if kind.cart() { self.sync_carts(); }
        id
    }
    /// SummonCommand for the vehicles: None when `t` is no vehicle.
    pub fn summon_vehicle(&mut self, t: &str, pos: [f64; 3]) -> Option<String> {
        let k = VKind::of(t)?;
        let id = self.add_vehicle(k, 0, pos, 0.0);
        // SummonCommand.createEntity: EntityType.loadEntityRecursive of the command's tag; Entity.load reads Fire (absent: 0)
        if let Some(v) = self.vehicle_mut(id) { v.fire = 0; }
        let n = match k { VKind::Boat => "Oak Boat", VKind::ChestBoat => "Oak Boat with Chest", VKind::Minecart => "Minecart", VKind::ChestMinecart => "Minecart with Chest",
            VKind::FurnaceMinecart => "Minecart with Furnace", VKind::HopperMinecart => "Minecart with Hopper", VKind::TntMinecart => "Minecart with TNT" };
        Some(format!("Summoned new {}", n))
    }
    /// Zombie.finalizeSpawn's chicken jockey (a baby with canSpawnJockey): 1 in 20 the first chicken within 5, 3, 5 that nobody rides
    /// (EntitySelector.ENTITY_NOT_BEING_RIDDEN), else 1 in 20 a new chicken (finalizeSpawn JOCKEY, added at once). The zombie rides it.
    pub fn chicken_jockey_roll(&mut self, m: &mut Mob, reason: &str) {
        if (self.s.rt.random.next_float() as f64) < 0.05 {
            let b = m.bb(); let q = [b[0] - 5.0, b[1] - 3.0, b[2] - 5.0, b[3] + 5.0, b[4] + 3.0, b[5] + 5.0];
            let found = self.entities_in(q, Some(m.id)).into_iter().find(|l| l.kind == Some(Kind::Chicken) && l.alive && self.passengers_of(l.id).is_empty() && self.vehicle_id(l.id).is_none());
            if let Some(c) = found { self.ents.ride.chicken_jockeys.insert(c.id); self.start_riding(m.id, c.id, false); }
        } else if (self.s.rt.random.next_float() as f64) < 0.05 {
            let mut c = self.new_mob(Kind::Chicken, m.pos, m.yaw);
            let mut g = None;
            self.finalize_spawn(&mut c, "jockey", &mut g);
            let cid = c.id;
            self.ents.ride.chicken_jockeys.insert(cid);
            self.start_riding(m.id, cid, false);
            self.add_mob(c);
        }
        let _ = reason;
    }
    /// Spider.finalizeSpawn's skeleton jockey: the skeleton rides the spider and joins the level after it (addFreshEntityWithPassengers).
    pub fn spider_jockey(&mut self, spider: &mut Mob, reason: &str) {
        let mut sk = self.new_mob(Kind::Skeleton, spider.pos, spider.yaw);
        let mut g = None;
        self.finalize_spawn(&mut sk, reason, &mut g);
        self.start_riding(sk.id, spider.id, false);
        self.ents.ride.pending.push(sk);
    }
    /// The passengers waiting for `id` to join the level.
    pub fn add_pending_passengers(&mut self, id: i32) {
        let (now, keep): (Vec<Mob>, Vec<Mob>) = std::mem::take(&mut self.ents.ride.pending).into_iter().partition(|m| self.vehicle_id(m.id) == Some(id));
        self.ents.ride.pending = keep;
        for m in now { let r = self.add_mob(m); self.position_rider(id, r); }
    }

    // ---- players ----
    /// handleMovePlayer for a passenger: only the look counts (absMoveTo at the player's own position). True when the player rides.
    pub fn ride_look(&mut self, pi: usize, yaw: f64, pitch: f64) -> bool {
        if self.vehicle_id(self.players[pi].eid).is_none() { return false; }
        self.players[pi].yaw = super::wrap(yaw as f32) as f64; self.players[pi].pitch = super::wrap(pitch as f32) as f64;
        true
    }
    /// ServerboundPlayerInputPacket -> ServerPlayer.setPlayerInput (only while riding; out-of-range values keep the old ones).
    pub fn steer(&mut self, pi: usize, q: &J) {
        let eid = self.players[pi].eid;
        if self.vehicle_id(eid).is_none() { return; }
        let (x, z) = (q.get("sideways").f() as f32, q.get("forward").f() as f32);
        let inp = self.ents.ride.input.entry(eid).or_default();
        if (-1.0..=1.0).contains(&x) { inp.xxa = x; }
        if (-1.0..=1.0).contains(&z) { inp.zza = z; }
        inp.jump = q.get("jump").b();
        let shift = q.get("sneak").b();
        if self.players[pi].sneak != shift { self.players[pi].sneak = shift; self.sneak_meta(pi); }
    }
    /// handlePaddleBoat: the controlled boat's paddles.
    pub fn paddle(&mut self, pi: usize, q: &J) {
        let eid = self.players[pi].eid;
        let Some(v) = self.vehicle_id(eid) else { return };
        if self.controlling_passenger(v) != Some(eid) { return; }
        let (l, r) = (q.get("left").b(), q.get("right").b());
        if let Some(b) = self.vehicle_mut(v).filter(|b| b.kind.boat()) { b.paddle = [l, r]; }
    }
    /// handleMoveVehicle: the root vehicle the player controls moves where the client says unless it moved too quickly (more than 10 blocks
    /// from where the tick began, less its own motion) or wrongly (more than 0.25 from where the server's move put it, into a collision);
    /// then ClientboundMoveVehiclePacket puts the client back.
    pub fn move_vehicle(&mut self, pi: usize, q: &J) {
        let (g, h, i) = (q.get("x").f(), q.get("y").f(), q.get("z").f());
        let (yr, xr) = (q.get("yaw").f() as f32, q.get("pitch").f() as f32);
        if g.is_nan() || h.is_nan() || i.is_nan() || !yr.is_finite() || !xr.is_finite() { return self.kick(pi, "multiplayer.disconnect.invalid_vehicle_movement"); }
        if self.players[pi].tp_wait.is_some() { return; }
        let eid = self.players[pi].eid;
        let root = self.root_vehicle(eid);
        let Some(&(last, first, lastg)) = self.ents.ride.vgood.get(&eid) else { return };
        if root == eid || self.controlling_passenger(root) != Some(eid) || root != last { return; }
        // a living vehicle (pig, horse, camel: mob/horse/)
        if self.ents.get(root).is_some() { return self.move_mob_vehicle(pi, root, [g, h, i], [yr, xr], first, lastg); }
        let Some(mut v) = self.vehicle(root).cloned() else { return };
        let (d, e, f) = (v.pos[0], v.pos[1], v.pos[2]);
        let (g, h, i) = (g.clamp(-3.0e7, 3.0e7), h.clamp(-2.0e7, 2.0e7), i.clamp(-3.0e7, 3.0e7));
        let (j, k) = (wrap(yr), wrap(xr));
        let (l, m, n) = (g - first[0], h - first[1], i - first[2]);
        let o: f64 = v.vel.iter().map(|x| x * x).sum();
        if l * l + m * m + n * n - o > 100.0 { return self.send_vehicle_move(pi, &v); }
        let deflate = |b: [f64; 6]| [b[0] + 0.0625, b[1] + 0.0625, b[2] + 0.0625, b[3] - 0.0625, b[4] - 0.0625, b[5] - 0.0625];
        let bl = !super::collides(&self.s, &deflate(v.bb()));
        let (l, m, n) = (g - lastg[0], h - lastg[1] - 1.0E-6, i - lastg[2]);
        self.vmove(&mut v, [l, m, n], true);
        let (l, n) = (g - v.pos[0], i - v.pos[2]);
        // (m > -0.5 || m < 0.5) is always true: the vertical difference never counts
        let bl3 = l * l + n * n > 0.0625;
        v.pos = [g, h, i]; v.yaw = j % 360.0; v.pitch = k.clamp(-90.0, 90.0) % 360.0;
        let bl4 = !super::collides(&self.s, &deflate(v.bb()));
        if bl && (bl3 || !bl4) {
            v.pos = [d, e, f];
            if let Some(x) = self.vehicle_mut(root) { x.pos = v.pos; x.yaw = v.yaw; x.pitch = v.pitch; }
            return self.send_vehicle_move(pi, &v);
        }
        if let Some(x) = self.vehicle_mut(root) { x.pos = v.pos; x.yaw = v.yaw; x.pitch = v.pitch; x.ground = v.ground; x.fall = v.fall; x.hcoll = v.hcoll; x.vcoll = v.vcoll; }
        if let Some(gd) = self.ents.ride.vgood.get_mut(&eid) { gd.2 = [g, h, i]; }
    }
    fn send_vehicle_move(&mut self, pi: usize, v: &Vehicle) {
        self.send(pi, "vehicle_move", J::o(vec![("x", J::n(v.pos[0])), ("y", J::n(v.pos[1])), ("z", J::n(v.pos[2])), ("yaw", J::n(v.yaw as f64)), ("pitch", J::n(v.pitch as f64))]));
    }
    /// What the connection's tick and the player's doTick do for riders, after the level's tick: lastVehicle with vehicleFirstGood /
    /// vehicleLastGood; LivingEntity.aiStep's input decay (x 0.98) and travel's moveRelative for the player's motion (Player.getFlyingSpeed
    /// 0.02, sprinting 0.026; air friction 0.91), which a minecart reads (moveAlongTrack).
    pub fn ride_player_ticks(&mut self) {
        for pi in 0..self.players.len() {
            let eid = self.players[pi].eid;
            let root = self.root_vehicle(eid);
            if root != eid && self.controlling_passenger(root) == Some(eid) {
                let p = self.ent_pos(root).unwrap_or([0.0; 3]);
                self.ents.ride.vgood.insert(eid, (root, p, p));
            } else { self.ents.ride.vgood.remove(&eid); }
            if self.vehicle_id(eid).is_none() { self.ents.ride.input.remove(&eid); continue; }
            let inp = self.ents.ride.input.entry(eid).or_default();
            inp.xxa *= 0.98; inp.zza *= 0.98;
            let (x, z) = (inp.xxa as f64, inp.zza as f64);
            let speed = if self.players[pi].sprint { 0.025999999f32 } else { 0.02f32 } as f64;
            let d = x * x + z * z;
            let mut vel = [0.0; 3];
            if d >= 1.0E-7 {
                let (mut a, mut b) = (x, z);
                if d > 1.0 { let l = d.sqrt(); a /= l; b /= l; }
                a *= speed; b *= speed;
                let yaw = self.players[pi].yaw as f32 * super::DEG;
                let (h, i) = (mth_sin(yaw) as f64, mth_cos(yaw) as f64);
                vel = [a * i - b * h, 0.0, b * i + a * h];
            }
            self.ents.ride.pvel.insert(eid, [vel[0] * 0.91f32 as f64, 0.0, vel[2] * 0.91f32 as f64]);
        }
    }
    /// PlayerList.remove: a player leaving takes a root vehicle that carries only them along (it is saved with the player); else it just
    /// stops riding.
    pub fn ride_leave(&mut self, pi: usize) {
        let eid = self.players[pi].eid;
        if self.vehicle_id(eid).is_none() { return; }
        let root = self.root_vehicle(eid);
        let players = self.all_passengers(root).iter().filter(|x| self.pidx_of(**x).is_some()).count();
        if players == 1 {
            for r in self.all_passengers(root) { if r != eid { self.discard(r); } }
            self.remove_vehicle(eid);
            self.discard(root);
            self.ride_sweep();
        } else { self.stop_riding(eid); }
        self.ents.ride.input.remove(&eid); self.ents.ride.pvel.remove(&eid); self.ents.ride.vgood.remove(&eid);
    }
    /// Entity.getIndirectPassengers.
    fn all_passengers(&self, v: i32) -> Vec<i32> { let mut out = vec![]; for p in self.passengers_of(v) { out.push(p); out.extend(self.all_passengers(p)); } out }
    /// Entity.discard of a mob or vehicle.
    fn discard(&mut self, id: i32) {
        if let Some(m) = self.ents.get_mut(id) { m.removed = true; }
        if let Some(v) = self.vehicle_mut(id) { v.removed = true; }
    }

    // ---- use and attack ----
    /// Player.interactOn for a vehicle: Boat.interact (rides unless sneaking or out of control), ChestBoat (rides when it can, else its
    /// chest), Minecart (rides when empty and not sneaking), the container minecarts (their menu), MinecartFurnace (fuel and the push).
    pub fn interact_vehicle(&mut self, pi: usize, id: i32, hand: usize) {
        let p = &self.players[pi];
        let Some(v) = self.vehicle(id).cloned() else { return };
        if v.removed || p.dead { return; }
        let (b, e) = (v.bb(), p.eye());
        let r = if p.creative() { 5.0 } else { 3.0 } + 1.0;
        let dd: f64 = (0..3).map(|k| (b[k] - e[k]).max(e[k] - b[k + 3]).max(0.0).powi(2)).sum();
        if !(dd < r * r) { return; }
        let (eid, sneak) = (p.eid, p.sneak);
        if p.gm == 3 { if v.kind.size() > 0 { self.open_vehicle_menu(pi, &v); } return; }
        // Boat's Leashable part of Entity.interact (ChestBoat: not while sneaking; mob/mech.rs)
        if v.kind.boat() && !(v.kind == VKind::ChestBoat && sneak) && self.mech_boat_leash_interact(pi, id, hand) { return; }
        match v.kind {
            VKind::Boat => if !sneak && v.out_of_control < 60.0 { self.start_riding(eid, id, false); },
            VKind::ChestBoat => {
                if !sneak && v.out_of_control < 60.0 && self.start_riding(eid, id, false) { return; }
                if self.can_add_passenger(id) && !sneak { return; }
                self.open_vehicle_menu(pi, &v);
            }
            VKind::Minecart => if !sneak && self.passengers_of(id).is_empty() { self.start_riding(eid, id, false); },
            VKind::ChestMinecart | VKind::HopperMinecart => self.open_vehicle_menu(pi, &v),
            VKind::FurnaceMinecart => {
                let slot = if hand == 1 { 45 } else { 36 + self.players[pi].held.min(8) };
                let fuel_item = self.players[pi].inv[slot].as_ref().map_or(false, |i| i.id == "coal" || i.id == "charcoal");
                let creative = self.players[pi].creative();
                let pp = self.players[pi].pos;
                if fuel_item && v.fuel + 3600 <= 32000 {
                    if !creative { if let Some(it) = self.players[pi].inv[slot].as_mut() { it.n -= 1; if it.n == 0 { self.players[pi].inv[slot] = None; } } }
                    if let Some(x) = self.vehicle_mut(id) { x.fuel += 3600; }
                }
                if let Some(x) = self.vehicle_mut(id) { if x.fuel > 0 { x.push = [x.pos[0] - pp[0], x.pos[2] - pp[2]]; } }
                self.sync(pi);
            }
            VKind::TntMinecart => {}
        }
    }
    /// ContainerEntity.interactWithContainerVehicle -> openMenu: the chest (9x3) or hopper menu over the vehicle's Items.
    fn open_vehicle_menu(&mut self, pi: usize, v: &Vehicle) {
        use super::super::containers::Kind as MK;
        let mk = if v.kind == VKind::HopperMinecart { MK::Hopper } else { MK::Chest(3) };
        let title = match v.kind { VKind::ChestBoat => format!("{} Boat with Chest", cap(WOODS.get(v.wood as usize).copied().unwrap_or("oak"))), VKind::HopperMinecart => "Minecart with Hopper".into(), _ => "Minecart with Chest".into() };
        let title = if v.kind == VKind::ChestBoat && v.wood == 8 { "Bamboo Raft with Chest".to_string() } else { title };
        self.w9_unpack_cart(v.id);
        self.bes.entry(vcell(v.id)).or_insert_with(|| vec![None; v.kind.size()]);
        self.open_menu_as(pi, mk, vec![vcell(v.id)], Some(title), None);
    }
    /// ContainerEntity.isChestVehicleStillValid for an open menu over vehicle cells: None when the cells are no vehicle's.
    pub fn vehicle_menu_valid(&self, pi: usize, cells: &[[i32; 3]]) -> Option<bool> {
        let c = *cells.first()?;
        let v = self.ents.ride.vehicles.iter().flatten().find(|v| vcell(v.id) == c)?;
        let p = &self.players[pi];
        Some(!v.removed && dist2(p.pos, v.pos) <= 64.0)
    }
    /// Player.attack on a vehicle: the attack strength scale on the weapon's damage (no critical hit, sweep or knockback: not living), then
    /// VehicleEntity.hurt.
    pub fn attack_vehicle(&mut self, pi: usize, id: i32) {
        if self.players[pi].dead || self.players[pi].gm == 3 || self.vehicle(id).map_or(true, |v| v.removed) { return; }
        let held = self.players[pi].held_item().as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let mut f = (1.0 + super::goals::weapon_damage(&held)) as f32;
        let delay = (1.0 / super::attack_speed(&held) * 20.0) as f32;
        let h = ((self.players[pi].attack_ticker as f32 + 0.5) / delay).clamp(0.0, 1.0);
        f *= 0.2 + h * h * 0.8;
        self.players[pi].attack_ticker = 0;
        let eid = self.players[pi].eid;
        let creative = self.players[pi].creative();
        let src = Src { ty: "player_attack", attacker: Some(eid), direct: Some(eid), pos: Some(self.players[pi].pos), direct_vel: None };
        self.vehicle_hurt(id, f, src, creative);
    }
    /// VehicleEntity.hurt: the hurt direction flips, hurt time 10, hurtMarked, damage + f x 10; a creative attacker removes it, above 40 (or a
    /// source that destroys it: fire or explosions for TNT minecarts) it is destroyed.
    pub fn vehicle_hurt(&mut self, id: i32, f: f32, src: Src, creative: bool) -> bool {
        let Some(v) = self.vehicle_mut(id) else { return false };
        if v.removed { return true; }
        v.hurt_dir = -v.hurt_dir; v.hurt = 10; v.hurt_marked = true; v.impulse = true;
        v.damage += f * 10.0;
        let destroys = v.kind == VKind::TntMinecart && (src.is_fire() || src.is_explosion());
        if (creative || v.damage <= 40.0) && !destroys { if creative { self.eject_passengers(id); if let Some(v) = self.vehicle_mut(id) { v.removed = true; } } }
        else { self.vehicle_destroy(id, &src); }
        true
    }
    /// VehicleEntity.destroy (MinecartTNT's own; the container vehicles drop their contents: chestVehicleDestroyed).
    pub fn vehicle_destroy(&mut self, id: i32, src: &Src) {
        let Some(v) = self.vehicle(id).cloned() else { return };
        if v.kind == VKind::TntMinecart {
            let d = v.vel[0] * v.vel[0] + v.vel[2] * v.vel[2];
            if src.is_fire() || src.is_explosion() || d >= 0.01f32 as f64 {
                if v.fuse < 0 { if let Some(x) = self.vehicle_mut(id) { x.fuse = 80; let a = x.rng.next_int_b(20); let b = x.rng.next_int_b(20); x.fuse = a + b; } self.ents.ev.push(super::track::Ev::Status(id, 10)); }
                return;
            }
        }
        // kill: removed, passengers off
        if let Some(x) = self.vehicle_mut(id) { x.removed = true; }
        self.eject_passengers(id);
        if self.rule("doEntityDrops") { self.drop_at(v.pos, Item::new(&item_of(v.kind, v.wood), 1)); }
        if v.kind.size() > 0 && self.rule("doEntityDrops") {
            self.w9_unpack_cart(id);
            let items: Vec<Slot> = self.bes.remove(&vcell(id)).unwrap_or_default();
            for it in items.into_iter().flatten() { for (eid, n) in crate::fluid::drop_item_stack(&mut self.s, v.pos, &it.id, it.n) { self.ent_items.insert(eid, it.with(n)); } }
        }
    }
    /// Entity.spawnAtLocation(stack, 0): an item entity with Level.random's little hop and the default pickup delay.
    fn drop_at(&mut self, p: [f64; 3], it: Item) {
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, p, vel, 10);
        self.ent_items.insert(id, it);
    }

    // ---- pushing ----
    /// Entity.push(Entity) (the generic one): both apart by 0.05 along the larger axis distance, each unless it carries passengers or is
    /// not pushable.
    fn push_generic(&mut self, this: i32, other: i32) {
        if self.root_vehicle(this) == self.root_vehicle(other) { return; }
        let (Some(a), Some(b)) = (self.ent_pos(this), self.ent_pos(other)) else { return };
        let (mut d, mut e) = (b[0] - a[0], b[2] - a[2]);
        let mut f = d.abs().max(e.abs());
        if f < 0.01f32 as f64 { return; }
        f = f.sqrt(); d /= f; e /= f;
        let g = (1.0 / f).min(1.0);
        d *= g; e *= g; d *= 0.05f32 as f64; e *= 0.05f32 as f64;
        if self.passengers_of(this).is_empty() && self.ent_pushable(this) { self.ent_push(this, [-d, 0.0, -e]); }
        if self.passengers_of(other).is_empty() && self.ent_pushable(other) { self.ent_push(other, [d, 0.0, e]); }
    }
    /// entity.push(other) dispatched on the pushed entity's class: Boat.push, AbstractMinecart.push, else Entity.push.
    pub fn push_by(&mut self, this: i32, other: i32) {
        match self.vehicle(this).map(|v| (v.kind, v.bb())) {
            Some((k, bb)) if k.boat() => {
                let ob = self.ent_box(other).unwrap_or([0.0; 6]);
                let other_boat = self.vehicle(other).map_or(false, |o| o.kind.boat());
                if (other_boat && ob[1] < bb[4]) || (!other_boat && ob[1] <= bb[1]) { self.push_generic(this, other); }
            }
            Some(_) => self.cart_push(this, other),
            None => self.push_generic(this, other),
        }
    }
    /// LivingEntity.pushEntities' part for the vehicles a mob touches (doPush -> vehicle.push(mob)).
    pub fn vehicles_pushed_by(&mut self, m: &Mob) {
        if self.ents.ride.vehicles.is_empty() { return; }
        let b = m.bb();
        let ids: Vec<i32> = self.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed && meets(&v.bb(), &b)).map(|v| v.id).collect();
        let mid = m.id;
        for id in ids {
            if self.root_vehicle(id) == self.root_vehicle(mid) { continue; }
            // the mob is out of the level while it ticks: push with its own position
            let Some(v) = self.vehicle(id).cloned() else { continue };
            let (mut d, mut e) = (m.pos[0] - v.pos[0], m.pos[2] - v.pos[2]);
            if v.kind.boat() {
                if !(b[1] <= v.bb()[1]) { continue; }
                let mut f = d.abs().max(e.abs());
                if f < 0.01f32 as f64 { continue; }
                f = f.sqrt(); d /= f; e /= f; let g = (1.0 / f).min(1.0); d *= g * 0.05f32 as f64; e *= g * 0.05f32 as f64;
                if self.passengers_of(id).is_empty() { self.ent_push(id, [-d, 0.0, -e]); }
            } else {
                let f = d * d + e * e;
                if f < 1.0E-4f32 as f64 { continue; }
                let f = f.sqrt(); d /= f; e /= f; let g = (1.0 / f).min(1.0); d *= g * 0.1f32 as f64 * 0.5; e *= g * 0.1f32 as f64 * 0.5;
                self.ent_push(id, [-d, 0.0, -e]);
            }
        }
    }

    // ---- what the clients see ----
    /// ServerEntity pairing and sendChanges for the vehicles; ClientboundSetPassengersPacket when a vehicle's passengers change (to its
    /// watchers) and at pairing; then the riders' connection-side state.
    pub fn track_vehicles(&mut self) {
        let list: Vec<(i32, VKind, [f64; 3], [f64; 3], f32, f32)> = self.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed).map(|v| (v.id, v.kind, v.pos, v.vel, v.yaw, v.pitch)).collect();
        for pv in 0..self.players.len() {
            for &(id, k, pos, vel, yaw, pitch) in &list {
                let w = self.watches(pv, pos, k.tracking()); let has = self.players[pv].tracking.contains(&id);
                if w && !has {
                    self.spawn_object_to(pv, id, k.name(), pos, vel, yaw, pitch, 0);
                    let Some(v) = self.vehicle(id) else { continue };
                    let (now, def) = (v.meta(), v.default_meta());
                    let m: Vec<J> = now.iter().zip(def.iter()).filter(|(a, b)| a.2 != b.2).map(|(a, _)| meta_j(a)).collect();
                    if !m.is_empty() { self.send(pv, "mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(m))])); }
                } else if !w && has { self.destroy_for(pv, id); }
            }
        }
        for (id, ..) in &list { self.send_vehicle_changes(*id); }
        // set_passengers: on a change to every watcher (and a player vehicle itself), at pairing to the new watcher
        let mut vids: Vec<i32> = self.ents.ride.passengers.keys().chain(self.ents.ride.sent_passengers.keys()).copied().collect();
        vids.sort(); vids.dedup();
        for vid in vids {
            let now = self.passengers_of(vid);
            let pk = J::o(vec![("entityId", J::n(vid)), ("passengers", J::Arr(now.iter().map(|x| J::n(*x)).collect()))]);
            if self.ents.ride.sent_passengers.get(&vid).cloned().unwrap_or_default() != now {
                for pv in 0..self.players.len() {
                    if self.players[pv].tracking.contains(&vid) || self.players[pv].eid == vid || now.contains(&self.players[pv].eid) {
                        self.send(pv, "set_passengers", pk.clone()); let e = self.players[pv].eid; self.ents.ride.paired.insert((e, vid));
                    }
                }
                if now.is_empty() { self.ents.ride.sent_passengers.remove(&vid); } else { self.ents.ride.sent_passengers.insert(vid, now.clone()); }
            }
            for pv in 0..self.players.len() {
                let e = self.players[pv].eid;
                let sees = self.players[pv].tracking.contains(&vid);
                if !sees { self.ents.ride.paired.remove(&(e, vid)); continue; }
                if !now.is_empty() && self.ents.ride.paired.insert((e, vid)) { self.send(pv, "set_passengers", pk.clone()); }
            }
        }
        self.ride_player_ticks();
    }
    /// ServerEntity.sendChanges of a vehicle every 3 ticks (or on hasImpulse / dirty data): a passenger only its look; else the motion,
    /// the move (relative, look, both or a teleport) and the changed data; hurtMarked's motion.
    fn send_vehicle_changes(&mut self, id: i32) {
        let riding = self.vehicle_id(id).is_some();
        let Some(v) = self.vehicle(id) else { return };
        let angle = |a: f32| (a * 256.0f32 / 360.0f32).floor() as i64;
        let meta = v.meta();
        let (pos, yaw, pitch, ground, vel, impulse, hurt) = (v.pos, v.yaw, v.pitch, v.ground, v.vel, v.impulse, v.hurt_marked);
        let (mut base, mut y0, mut x0) = v.sent.unwrap_or((pos, angle(yaw), angle(pitch)));
        let tick = v.track_ticks;
        let mut delay = v.track_delay;
        let mut tg = if v.sent.is_none() { ground } else { v.track_ground };
        let mut sent_vel = v.sent_vel;
        let old_meta = if v.sent_meta.is_empty() { v.default_meta() } else { v.sent_meta.clone() };
        let dirty = meta != old_meta;
        let mut pk: Vec<(&str, J)> = vec![];
        let idj = || ("entityId", J::n(id));
        let due = tick % 3 == 0 || impulse || dirty;
        if due {
            let (i, j) = (angle(yaw), angle(pitch));
            if riding {
                if (i - y0).abs() >= 1 || (j - x0).abs() >= 1 { pk.push(("entity_look", J::o(vec![idj(), ("yaw", J::n(i as i8 as f64)), ("pitch", J::n(j as i8 as f64)), ("onGround", J::Bool(ground))]))); y0 = i; x0 = j; }
            } else {
                delay += 1;
                let moved = dist2(pos, base) >= 7.6293945E-6f32 as f64;
                let bl3 = moved || tick % 60 == 0;
                let bl4 = (i - y0).abs() >= 1 || (j - x0).abs() >= 1;
                let enc: Vec<i64> = (0..3).map(|k| (pos[k] * 4096.0).round() as i64 - (base[k] * 4096.0).round() as i64).collect();
                let far = enc.iter().any(|v| *v < -32768 || *v > 32767);
                let (ya, xa) = (i as i8 as f64, j as i8 as f64);
                let (mut sp, mut sl) = (false, false);
                let mut mv: Option<(&str, J)> = None;
                if far || delay > 400 || tg != ground {
                    tg = ground; delay = 0;
                    mv = Some(("entity_teleport", J::o(vec![idj(), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))])));
                    sp = true; sl = true;
                } else if !bl3 || !bl4 {
                    if bl3 { mv = Some(("rel_entity_move", J::o(vec![idj(), ("dX", J::n(enc[0] as f64)), ("dY", J::n(enc[1] as f64)), ("dZ", J::n(enc[2] as f64)), ("onGround", J::Bool(ground))]))); sp = true; }
                    else if bl4 { mv = Some(("entity_look", J::o(vec![idj(), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))]))); sl = true; }
                } else {
                    mv = Some(("entity_move_look", J::o(vec![idj(), ("dX", J::n(enc[0] as f64)), ("dY", J::n(enc[1] as f64)), ("dZ", J::n(enc[2] as f64)), ("yaw", J::n(ya)), ("pitch", J::n(xa)), ("onGround", J::Bool(ground))])));
                    sp = true; sl = true;
                }
                if tick > 0 {
                    let d = dist2(vel, sent_vel);
                    let l: f64 = vel.iter().map(|x| x * x).sum();
                    if d > 1.0E-7 || d > 0.0 && l == 0.0 { sent_vel = vel; pk.push(("entity_velocity", J::o(vec![idj(), ("velocity", vel_json(vel))]))); }
                }
                if let Some(x) = mv { pk.push(x); }
                if sp { base = pos; }
                if sl { y0 = i; x0 = j; }
            }
            let ch: Vec<J> = meta.iter().zip(old_meta.iter()).filter(|(a, b)| a.2 != b.2).map(|(a, _)| meta_j(a)).collect();
            if !ch.is_empty() { pk.push(("mob_meta", J::o(vec![idj(), ("metadata", J::Arr(ch))]))); }
        }
        let hurt_pk = hurt.then(|| J::o(vec![idj(), ("velocity", vel_json(vel))]));
        if let Some(v) = self.vehicle_mut(id) {
            if due { v.impulse = false; v.sent_meta = meta; }
            v.sent = Some((base, y0, x0)); v.track_ticks = tick + 1; v.track_delay = delay; v.track_ground = tg; v.sent_vel = sent_vel; v.hurt_marked = false;
        }
        for (n, j) in pk { self.to_watchers(id, n, j); }
        if let Some(j) = hurt_pk { self.to_watchers(id, "entity_velocity", j); }
    }
}

/// ClientboundSetEntityMotionPacket: blocks per tick x 8000, clamped to 3.9.
fn vel_json(v: [f64; 3]) -> J { let q = |x: f64| J::n((x.clamp(-3.9, 3.9) * 8000.0) as i64 as f64); J::o(vec![("x", q(v[0])), ("y", q(v[1])), ("z", q(v[2]))]) }
fn meta_j(a: &(i64, &'static str, f64)) -> J {
    let v = if a.1 == "boolean" { J::Bool(a.2 != 0.0) } else { J::n(a.2) };
    J::Arr(vec![J::n(a.0 as f64), J::st(a.1), v])
}
fn cap(s: &str) -> String { s.split('_').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }).collect::<Vec<_>>().join(" ") }
/// Entity.getCollisionHorizontalEscapeVector.
pub fn escape_vector(d: f64, e: f64, f: f32) -> [f64; 3] {
    let g = (d + e + 1.0E-5f32 as f64) / 2.0;
    let h = -mth_sin(f * super::DEG); let i = mth_cos(f * super::DEG);
    let j = h.abs().max(i.abs());
    [h as f64 * g / j as f64, 0.0, i as f64 * g / j as f64]
}
/// Direction as (stepX, stepZ): 0 north, 1 east, 2 south, 3 west (clockwise).
pub fn step_of(dir: usize) -> [i32; 2] { [[0, -1], [1, 0], [0, 1], [-1, 0]][dir & 3] }
/// DismountHelper.offsetsForDirection.
pub fn offsets_for(dir: usize) -> Vec<[i32; 2]> {
    let (d, d2) = (step_of(dir), step_of(dir + 1));
    let (d3, d4) = (step_of(dir + 3), step_of(dir + 2));
    vec![d2, d3, [d4[0] + d2[0], d4[1] + d2[1]], [d4[0] + d3[0], d4[1] + d3[1]], [d[0] + d2[0], d[1] + d2[1]], [d[0] + d3[0], d[1] + d3[1]], d4, d]
}

impl Server {
    /// HopperBlockEntity.getEntityContainer: the container vehicles whose box meets the cell, one of them by Level.random.
    pub fn vehicle_container_at(&mut self, p: [i32; 3]) -> Option<([i32; 3], usize)> {
        let q = [p[0] as f64, p[1] as f64, p[2] as f64, p[0] as f64 + 1.0, p[1] as f64 + 1.0, p[2] as f64 + 1.0];
        let list: Vec<(i32, usize)> = self.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed && v.kind.size() > 0 && meets(&v.bb(), &q)).map(|v| (v.id, v.kind.size())).collect();
        if list.is_empty() { return None; }
        let k = self.s.rt.random.next_int_b(list.len() as i32) as usize;
        let (id, n) = list[k];
        self.w9_unpack_cart(id);
        Some((vcell(id), n))
    }
}

impl Server {
    /// Explosion.explode's entity loop for the vehicles in `bx` (the source left out): the damage by distance and exposure
    /// (getSeenPercent) to VehicleEntity.hurt, then the push (no knockback resistance), from the eyes' height.
    pub fn explode_vehicles(&mut self, c: [f64; 3], q: f32, source: Option<i32>, src: Src, bx: [f64; 6]) {
        let list: Vec<(i32, [f64; 3], [f64; 6], f64)> = self.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed && Some(v.id) != source && meets(&v.bb(), &bx))
            .map(|v| (v.id, v.pos, v.bb(), if v.kind.boat() { 0.5625 } else { (0.7f32 * 0.85f32) as f64 })).collect();
        for (id, p, bb, eye) in list {
            let dist = dist2(p, c).sqrt() / q as f64;
            if dist > 1.0 { continue; }
            let (mut w, mut x, mut y) = (p[0] - c[0], p[1] + eye - c[1], p[2] - c[2]);
            let z = (w * w + x * x + y * y).sqrt();
            if z == 0.0 { continue; }
            w /= z; x /= z; y /= z;
            let e = (1.0 - dist) * self.seen_percent(c, bb) as f64;
            let dmg = ((e * e + e) / 2.0 * 7.0 * q as f64 + 1.0) as f32;
            self.vehicle_hurt(id, dmg, src, false);
            let aa = (1.0 - dist) * self.seen_percent(c, bb) as f64;
            if let Some(v) = self.vehicle_mut(id) { v.vel = [v.vel[0] + w * aa, v.vel[1] + x * aa, v.vel[2] + y * aa]; v.impulse = true; }
        }
    }
    /// The dispenser's behaviour for boats (BoatDispenseItemBehavior: on or over water 1.25 out of the centre, the dispenser's facing as
    /// the yaw) and minecarts (on a rail in front, or on one below the empty cell in front). False: the default throw.
    pub fn dispense_vehicle(&mut self, c: [i32; 3], f: [i32; 3], item: &str) -> bool {
        let Some((k, wood)) = vehicle_of_item(item) else { return false };
        let ctr = [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5];
        let front = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
        let below = [front[0], front[1] - 1, front[2]];
        if k.boat() {
            let d = 0.5625 + 1.375f32 as f64 / 2.0;
            let h = if self.water_height(front).is_some() { 1.0 }
                else if !self.name_at(front).ends_with("air") || self.water_height(below).is_none() { return false; } else { 0.0 };
            // Direction.toYRot: south 0, west 90, north 180, east 270 (up and down: 270)
            let yaw = match f { [0, 0, 1] => 0.0, [-1, 0, 0] => 90.0, [0, 0, -1] => 180.0, _ => 270.0 };
            let p = [ctr[0] + f[0] as f64 * d, ctr[1] + (f[1] as f32 * 1.125f32) as f64 + h, ctr[2] + f[2] as f64 * d];
            self.add_vehicle(k, wood, p, yaw);
            return true;
        }
        let rail = |n: &str| matches!(n, "rail" | "powered_rail" | "detector_rail" | "activator_rail");
        let g = if rail(&self.name_at(front)) { if self.prop(front, "shape").starts_with("ascending") { 0.6 } else { 0.1 } }
            else {
                if !self.name_at(front).ends_with("air") || !rail(&self.name_at(below)) { return false; }
                if f != [0, -1, 0] && self.prop(below, "shape").starts_with("ascending") { -0.4 } else { -0.9 }
            };
        let p = [ctr[0] + f[0] as f64 * 1.125, ctr[1].floor() + f[1] as f64 + g, ctr[2] + f[2] as f64 * 1.125];
        self.add_vehicle(k, 0, p, 0.0);
        true
    }
}
