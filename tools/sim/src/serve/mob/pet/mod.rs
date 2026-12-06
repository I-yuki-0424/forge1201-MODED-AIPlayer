//! The pet family of vanilla 1.21.1 (unit U7, docs/proposed/fabric-engine/unit-U7.md):
//!   TamableAnimal: DATA_FLAGS_ID (bit 0 sitting pose, bit 2 tame), DATA_OWNERUUID_ID (the owner's entity id stands for the UUID), orderedToSit,
//!     tame / setTame with applyTamingSideEffects, the taming events 7 / 6, isOwnedBy, canAttack, unableToMoveToOwner, shouldTryTeleportToOwner
//!     (144), tryToTeleportToOwner (10 tries at -3..3, -1..1, -3..3, |dx| or |dz| >= 2, canTeleportTo: WALKABLE, no leaves below unless it
//!     flies, no collision of the moved box), TamableAnimalPanicGoal (the teleport before PanicGoal.tick), SitWhenOrderedToGoal,
//!     FollowOwnerGoal (the water malus 0 while it runs, the 10 tick recalculation, the teleport), OwnerHurtByTargetGoal, OwnerHurtTargetGoal
//!     (the owner's lastHurtByMob / lastHurtMob and their timestamps: Store), wantsToAttack, die's owner message (not modelled: no chat).
//!   Wolf, Cat and Ocelot (wolf.rs, cat.rs), Parrot (parrot.rs), Rabbit (rabbit.rs), Fox (fox.rs).
//!   The family's spawn rules (checkWolfSpawnRules, Ocelot's, Parrot's, Rabbit's, Fox's, Goat's, Armadillo's, Mooshroom's, PolarBear's: the
//!     block below in the type's tag and isBrightEnoughToSpawn) and their SpawnGroupData.
//!   PolarBear and MushroomCow (bear.rs).
//! Unit U10 adds Bee and its hives (bee.rs), FlyingPathNavigation for the flying kinds (fly.rs), Goat and GoatAi (goat.rs).
//! Armadillo with ArmadilloAi (armadillo.rs), Panda (panda.rs), Sniffer with SnifferAi (sniffer.rs).
//! Not here (unit U10, open): Allay (declared, not implemented).
pub mod armadillo;
pub mod bear;
pub mod bee;
pub mod fly;
pub mod cat;
pub mod fox;
pub mod goat;
pub mod panda;
pub mod sniffer;
pub mod parrot;
pub mod rabbit;
pub mod wolf;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod u10_tests;
#[cfg(test)]
mod goat_tests;
#[cfg(test)]
mod armadillo_tests;
#[cfg(test)]
mod panda_tests;
#[cfg(test)]
mod sniffer_tests;

use super::super::items::Slot;
use super::blocks::Pt;
use super::goals::{self, reduced, set_look_at, Cond, Tgt, G};
use super::path::{path_type_static, Path};
use super::{bb_of, collides, Kind, Liv, Mob, Server, Src};
use crate::json::J;
use std::collections::HashMap;

/// The family's state a pet carries.
#[derive(Clone, Debug, Default)]
pub struct Pet {
    /// TamableAnimal: DATA_FLAGS_ID, the owner (entity id), its UUID as read, orderedToSit.
    pub flags: u8, pub owner: Option<i32>, pub owner_uuid: Option<u128>, pub sit: bool,
    /// Wolf: DATA_INTERESTED_ID, DATA_COLLAR_COLOR (also Cat's), the variant (Wolf, Cat, Parrot, Rabbit, Fox: the type's index), isWet,
    /// isShaking, shakeAnim, shakeAnimO, the body armour (wolf armour).
    pub interested: bool, pub collar: u8, pub variant: i32, pub wet: bool, pub shaking: bool, pub shake: f32, pub shake_o: f32, pub armor: Slot,
    /// Cat: IS_LYING (PolarBear: DATA_STANDING_ID), RELAX_STATE_ONE; Ocelot: DATA_TRUSTING.
    pub lying: bool, pub relax: bool, pub trusting: bool,
    /// Parrot: partyParrot, jukebox, flapSpeed, flapping, flap; Entity.noGravity of the flying mobs.
    pub party: bool, pub jukebox: Option<[i32; 3]>, pub flap_speed: f32, pub flapping: f32, pub flap: f32, pub no_gravity: bool, pub ride_cooldown: i32,
    /// Rabbit: jumpTicks, jumpDuration, wasOnGround, jumpDelayTicks, moreCarrotTicks, RabbitJumpControl's jump / canJump, the move control's
    /// nextJumpSpeed.
    pub jump_ticks: i32, pub jump_duration: i32, pub was_ground: bool, pub jump_delay: i32, pub more_carrot: i32, pub rjump: bool, pub can_jump: bool, pub next_jump_speed: f64,
    /// Fox: DATA_FLAGS_ID (MushroomCow: 1 while it holds a flower's stew effect; PolarBear's warningSoundTicks use jump_delay), the trusted players (DATA_TRUSTED_ID_0 / 1), ticksSinceEaten, the held item.
    pub fox_flags: u8, pub trusted: [Option<i32>; 2], pub eaten: i32,
    /// Bee's own state (bee.rs, unit U10).
    pub bee: bee::BeeSt,
    /// Goat's own state (goat.rs, unit U10).
    pub goat: goat::GoatSt,
    /// Armadillo's own state (armadillo.rs, unit U10).
    pub arm: armadillo::ArmSt,
    /// Panda's own state (panda.rs, unit U10).
    pub panda: panda::PandaSt,
    /// Sniffer's own state (sniffer.rs, unit U10).
    pub snif: sniffer::SnifSt,
}

/// The players' combat memory the owner goals read (LivingEntity.lastHurtByMob, lastHurtByMobTimestamp, lastHurtMob, lastHurtMobTimestamp).
#[derive(Clone, Debug, Default)]
pub struct Store { pub hurt_by: HashMap<i32, (i32, i32)>, pub hurt: HashMap<i32, (i32, i32)>,
    /// Player.getShoulderEntityLeft / Right (the parrots themselves) and timeEntitySatOnShoulder, by the player's entity id.
    pub shoulders: HashMap<i32, ([Option<Box<Mob>>; 2], i64)>,
    /// The beehives' and bee nests' block entities (bee.rs).
    pub hives: bee::Hives }

/// What a family avoid / target goal looks at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PW { Llama, Player, Wolf, Monster, Prey, Rabbit, Chicken, Skeleton, AngryPlayer, FoxPrey, FoxFish, Creeper, Turtle, Fox, Ocelot, Cat, WildWolf }

/// The family's goals (goals.rs `G::Pet`).
#[derive(Clone, Debug)]
pub enum GP {
    /// SitWhenOrderedToGoal.
    Sit,
    /// FollowOwnerGoal (speed, startDistance, stopDistance, timeToRecalcPath, oldWaterCost, the owner).
    Follow { speed: f64, start: f32, stop: f32, recalc: i32, old_water: Option<f32>, owner: Option<i32> },
    /// TamableAnimalPanicGoal (PANIC_ENVIRONMENTAL_CAUSES when `env`) around a PanicGoal; RabbitPanicGoal (`rabbit`: the speed each tick).
    Panic { env: bool, rabbit: bool, g: Box<G> },
    /// OwnerHurtByTargetGoal / OwnerHurtTargetGoal (`by`): the remembered mob and timestamp.
    Owner { by: bool, t: Tgt, ts: i32, who: Option<i32> },
    /// BegGoal (the player, lookTime).
    Beg { player: Option<i32>, look: i32 },
    /// AvoidEntityGoal and its kinds: what, maxDist, walkSpeed, sprintSpeed, toAvoid, the path.
    Avoid { who: PW, dist: f32, walk: f64, sprint: f64, to_avoid: Option<i32>, path: Option<Path> },
    /// NearestAttackableTargetGoal / NonTameRandomTargetGoal (`non_tame`) with the family's selectors.
    Target { t: Tgt, want: PW, interval: i32, non_tame: bool, target: Option<i32> },
    /// ResetUniversalAngerTargetGoal(alertOthersOfSameType true).
    ResetAnger { ts: i32 },
    /// CatTemptGoal / OcelotTemptGoal (TemptGoal with canScare): the inner goal, Cat's selectedPlayer.
    Tempt { g: Box<G>, cat: bool, selected: Option<i32> },
    /// OcelotAttackGoal (the target, attackTime).
    OcelotAttack { target: Option<i32>, time: i32 },
    /// CatLieOnBedGoal / CatSitOnBlockGoal (MoveToBlockGoal).
    OnBlock { mtb: Mtb, bed: bool },
    /// Cat.CatRelaxOnOwnerGoal: needs a sleeping owner (players do not sleep here: // UNIT sleeping).
    RelaxOnOwner,
    /// Parrot.ParrotWanderGoal (WaterAvoidingRandomFlyingGoal 1.0), LandOnOwnersShoulderGoal, FollowMobGoal(1, 3, 7).
    ParrotWander { speed: f64, want: [f64; 3] }, Shoulder { riding: bool }, FollowMob { following: Option<i32>, recalc: i32 },
    /// Rabbit.RaidGardenGoal (MoveToBlockGoal 0.7, 16), EvilRabbitAttackGoal (MeleeAttackGoal 1.4 true with its reach).
    RaidGarden { mtb: Mtb, wants: bool, can: bool },
    /// The fox's goals (fox.rs).
    Fox(fox::GF),
    /// PolarBearMeleeAttackGoal, PolarBearHurtByTargetGoal (around the vanilla goals), PolarBearAttackPlayersGoal (bear.rs).
    BearMelee(Box<G>), BearHurtBy(Box<G>), BearPlayers { t: Tgt, target: Option<i32> },
    /// The bee's goals (bee.rs, unit U10).
    Bee(bee::GB),
    /// The panda's goals (panda.rs, unit U10).
    Panda(panda::GPa),
}
/// MoveToBlockGoal's state: speedModifier, nextStartTick, tryTicks, maxStayTicks, blockPos, reachedTarget, searchRange, verticalSearchRange.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mtb { pub speed: f64, pub next_start: i32, pub try_ticks: i32, pub max_stay: i32, pub pos: [i32; 3], pub reached: bool, pub range: i32, pub vrange: i32 }
impl Mtb { pub fn new(speed: f64, range: i32, vrange: i32) -> Mtb { Mtb { speed, range, vrange, ..Mtb::default() } } }

impl GP {
    pub fn flags(&self) -> u8 {
        use goals::{JUMP, LOOK, MOVE, TARGET};
        match self {
            GP::Sit => JUMP | MOVE, GP::Follow { .. } | GP::OcelotAttack { .. } | GP::Tempt { .. } => MOVE | LOOK, GP::Panic { .. } | GP::Avoid { .. } | GP::ParrotWander { .. } | GP::FollowMob { .. } => MOVE,
            GP::Owner { .. } | GP::Target { .. } => TARGET, GP::ResetAnger { .. } | GP::RelaxOnOwner | GP::Shoulder { .. } => 0, GP::Beg { .. } => LOOK,
            GP::OnBlock { .. } => MOVE | JUMP, GP::RaidGarden { .. } => MOVE | JUMP,
            GP::Fox(f) => f.flags(),
            GP::Bee(b) => b.flags(),
            GP::Panda(x) => x.flags(),
            GP::BearMelee(_) => MOVE | LOOK, GP::BearHurtBy(_) | GP::BearPlayers { .. } => TARGET,
        }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GP::OcelotAttack { .. } | GP::OnBlock { .. } | GP::RaidGarden { .. }) || matches!(self, GP::Fox(f) if f.every_tick()) || matches!(self, GP::Bee(b) if b.every_tick()) || matches!(self, GP::Panda(x) if x.every_tick()) || matches!(self, GP::Tempt { .. } | GP::BearMelee(_)) }
}

/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { matches!(k, Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Parrot | Kind::Rabbit | Kind::Fox | Kind::PolarBear | Kind::Mooshroom | Kind::Bee | Kind::Goat | Kind::Armadillo | Kind::Panda | Kind::Sniffer) }
/// The type's class extends TamableAnimal.
pub fn tamable(k: Kind) -> bool { matches!(k, Kind::Wolf | Kind::Cat | Kind::Parrot) }
/// ItemTags.*_FOOD of the family (Animal.isFood); Parrot's isFood is false.
pub fn is_food(k: Kind, id: &str) -> bool {
    match k {
        Kind::Wolf => wolf::is_meat(id),
        Kind::Cat | Kind::Ocelot => matches!(id, "cod" | "salmon"),
        Kind::Rabbit => matches!(id, "carrot" | "golden_carrot" | "dandelion"),
        Kind::Fox => matches!(id, "sweet_berries" | "glow_berries"),
        Kind::Mooshroom => id == "wheat",
        Kind::Bee => bee::BEE_FOOD.contains(&id),
        Kind::Goat => id == "wheat",
        Kind::Armadillo => id == "spider_eye",
        Kind::Panda => id == "bamboo",
        Kind::Sniffer => id == "torchflower_seeds",
        _ => false,
    }
}
/// The variants' registry names (the index is the synched value).
pub fn variant_name(k: Kind, v: i32) -> &'static str {
    let l: &[&str] = match k { Kind::Wolf => &wolf::VARIANTS, Kind::Cat => &cat::VARIANTS, Kind::Parrot => &parrot::VARIANTS, Kind::Fox => &["red", "snow"], _ => &[] };
    if k == Kind::Rabbit { return rabbit::variant_name(v); }
    l.get(v as usize).copied().unwrap_or("")
}

pub(crate) fn st(m: &mut Mob) -> &mut Pet { m.pet.get_or_insert_with(Box::default) }
pub(crate) fn pv(m: &Mob) -> Pet { m.pet.as_deref().cloned().unwrap_or_default() }
pub fn is_tame(m: &Mob) -> bool { m.pet.as_ref().map_or(false, |p| p.flags & 4 != 0) }
pub fn sitting_pose(m: &Mob) -> bool { m.pet.as_ref().map_or(false, |p| p.flags & 1 != 0) }
pub fn ordered_to_sit(m: &Mob) -> bool { m.pet.as_ref().map_or(false, |p| p.sit) }
pub fn owner(m: &Mob) -> Option<i32> { m.pet.as_ref().and_then(|p| p.owner) }
/// TamableAnimal.setInSittingPose.
pub fn set_sitting_pose(m: &mut Mob, b: bool) { let p = st(m); let f = if b { p.flags | 1 } else { p.flags & !1 }; if f != p.flags { p.flags = f; m.dirty.own = true; } }
/// TamableAnimal.setOrderedToSit.
pub fn set_ordered_to_sit(m: &mut Mob, b: bool) { st(m).sit = b; }
/// TamableAnimal.setTame(tame, applySideEffects): Wolf.applyTamingSideEffects (max health 40 and full when tame, else 8).
pub fn set_tame(m: &mut Mob, b: bool, side: bool) {
    let p = st(m); let f = if b { p.flags | 4 } else { p.flags & !4 };
    if f != p.flags { p.flags = f; m.dirty.own = true; }
    if side && m.kind == Kind::Wolf {
        if b { m.a.max_health.base = 40.0; m.set_hp(40.0); } else { m.a.max_health.base = 8.0; }
    }
}
/// TamableAnimal.tame(player).
pub fn tame(m: &mut Mob, player: i32) { set_tame(m, true, true); st(m).owner = Some(player); m.dirty.own = true; }

impl Server {
    /// TamableAnimal.getOwner: the owner player when it is in the level.
    pub fn pet_owner(&self, m: &Mob) -> Option<Liv> { owner(m).or_else(|| m.pet.as_ref().and_then(|p| p.owner_uuid).and_then(|u| self.entity_by_uuid(u))).and_then(|o| self.liv(o)).filter(|l| l.player.is_some()) }
    /// TamableAnimal.unableToMoveToOwner (isPassenger, mayBeLeashed: mob/leash.rs).
    pub fn unable_to_move_to_owner(&self, m: &Mob) -> bool { ordered_to_sit(m) || self.vehicle_id(m.id).is_some() || super::leash::may_be_leashed(m) || self.pet_owner(m).map_or(false, |o| o.spectator) }
    /// TamableAnimal.shouldTryTeleportToOwner.
    pub fn should_teleport_to_owner(&self, m: &Mob) -> bool { self.pet_owner(m).map_or(false, |o| super::dist2(m.pos, o.pos) >= 144.0) }
    /// TamableAnimal.tryToTeleportToOwner: 10 tries around the owner's cell.
    pub fn teleport_to_owner(&mut self, m: &mut Mob) {
        let Some(o) = self.pet_owner(m) else { return };
        let c = [o.pos[0].floor() as i32, o.pos[1].floor() as i32, o.pos[2].floor() as i32];
        for _ in 0..10 {
            let j = m.rng.next_int_between_inclusive(-3, 3);
            let k = m.rng.next_int_between_inclusive(-3, 3);
            if j.abs() >= 2 || k.abs() >= 2 {
                let l = m.rng.next_int_between_inclusive(-1, 1);
                if self.maybe_teleport_to(m, [c[0] + j, c[1] + l, c[2] + k]) { return; }
            }
        }
    }
    fn maybe_teleport_to(&mut self, m: &mut Mob, p: [i32; 3]) -> bool {
        if path_type_static(&self.s, &self.ents.table, p) != Pt::Walkable { return false; }
        let below = self.s.name(p[0], p[1] - 1, p[2]).to_string();
        if m.kind != Kind::Parrot && below.ends_with("_leaves") { return false; }
        let cur = m.cell();
        let b = m.bb();
        let d = [(p[0] - cur[0]) as f64, (p[1] - cur[1]) as f64, (p[2] - cur[2]) as f64];
        if collides(&self.s, &[b[0] + d[0], b[1] + d[1], b[2] + d[2], b[3] + d[0], b[4] + d[1], b[5] + d[2]]) { return false; }
        // Entity.moveTo(x + 0.5, y, z + 0.5, yaw, pitch), then the navigation stops
        m.pos = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5]; m.old = m.pos;
        m.nav.stop();
        true
    }
    /// TamableAnimal.canAttack: never the owner.
    pub fn pet_can_attack(&self, m: &Mob, l: &Liv) -> bool { owner(m) != Some(l.id) }
    /// TamableAnimal.wantsToAttack and Wolf's.
    pub fn wants_to_attack(&self, m: &Mob, t: &Liv, own: &Liv) -> bool {
        if m.kind != Kind::Wolf { return true; }
        match t.kind {
            Some(Kind::Creeper) | Some(Kind::Ghast) => false,
            Some(Kind::Wolf) => self.ents.get(t.id).map_or(true, |w| !is_tame(w) || owner(w) != Some(own.id)),
            Some(k) => {
                let o = self.ents.get(t.id);
                if k.family() == super::Fam::Horse && o.map_or(false, |o| super::horse::tamed(o)) { return false; }
                !(tamable(k) && o.map_or(false, is_tame))
            }
            None => true,   // Player.canHarmPlayer: no teams here, pvp on
        }
    }
    /// The players' LivingEntity.setLastHurtByMob (a player hurt by a living attacker) and setLastHurtMob (a player's attack that hurt).
    pub fn pet_note_player_hurt(&mut self, pi: usize, attacker: Option<i32>) {
        let Some(a) = attacker else { return };
        if self.liv(a).is_none() { return; }
        let (eid, tc) = (self.players[pi].eid, self.players[pi].tick_count as i32);
        self.ents.pet.hurt_by.insert(eid, (a, tc));
    }
    pub fn pet_note_player_attack(&mut self, pi: usize, target: i32) {
        let (eid, tc) = (self.players[pi].eid, self.players[pi].tick_count as i32);
        self.ents.pet.hurt.insert(eid, (target, tc));
    }

    // ---- hooks of mob/mod.rs ----
    /// Mob.finalizeSpawn of the kinds that set their variant before AgeableMob's (Wolf, Rabbit, Fox, Parrot, Ocelot's group data).
    pub fn pet_finalize_pre(&mut self, m: &mut Mob, reason: &str, group: &mut Option<super::spawn::Group>) {
        use super::spawn::Group;
        let p = m.cell();
        match m.kind {
            Kind::Wolf => {
                let v = match *group { Some(Group::Herd { variant, .. }) => variant, _ => { let v = wolf::spawn_variant(self.ents.biomes.at(p)); *group = Some(Group::Herd { count: 0, baby_chance: 0.05, should_spawn_baby: false, variant: v }); v } };
                st(m).variant = v; m.dirty.own = true;
            }
            Kind::Rabbit => {
                let v0 = rabbit::random_variant(self, p);
                let v = match *group { Some(Group::Herd { variant, .. }) => variant, _ => { *group = Some(Group::Herd { count: 0, baby_chance: 1.0, should_spawn_baby: true, variant: v0 }); v0 } };
                rabbit::set_variant(m, v);
            }
            Kind::Fox => { self.fox_finalize(m, reason, group); return; }
            Kind::Goat => self.goat_finalize(m),
            Kind::Panda => self.panda_finalize(m, group),
            Kind::Parrot => {
                // Util.getRandom(Variant.values(), level random), AgeableMobGroupData(false)
                let v = self.s.rt.random.next_int_b(5);
                st(m).variant = v; m.dirty.own = true;
                if group.is_none() { *group = Some(Group::Ageable { count: 0, baby_chance: 0.05, should_spawn_baby: false }); }
            }
            Kind::Ocelot | Kind::PolarBear => { if group.is_none() { *group = Some(Group::Ageable { count: 0, baby_chance: 1.0, should_spawn_baby: true }); } }
            _ => {}
        }
        self.pet_ageable(m, group);
        let _ = reason;
    }
    /// AgeableMob.finalizeSpawn with the family's group data (AgeableMobGroupData or a herd with a variant).
    pub fn pet_ageable(&mut self, m: &mut Mob, group: &mut Option<super::spawn::Group>) {
        use super::spawn::Group;
        if group.is_none() { *group = Some(Group::Ageable { count: 0, baby_chance: 0.05, should_spawn_baby: true }); }
        let (count, chance, baby) = match group { Some(Group::Ageable { count, baby_chance, should_spawn_baby }) | Some(Group::Herd { count, baby_chance, should_spawn_baby, .. }) => (count, *baby_chance, *should_spawn_baby), _ => return };
        let c = *count;
        *count += 1;
        if baby && c > 0 && self.s.rt.random.next_float() <= chance { self.set_age(m, -24000); }
    }
    /// The kinds that roll after Mob.finalizeSpawn (Cat: the variant, the swamp hut's black cat).
    pub fn pet_finalize_post(&mut self, m: &mut Mob) { if m.kind == Kind::Cat { self.cat_finalize_post(m); } }
    /// Mob.tick's end for the family (Wolf.tick's wetness and shake, Cat.tick, Fox.tick).
    pub fn pet_tick_post(&mut self, m: &mut Mob) {
        match m.kind { Kind::Wolf => self.wolf_tick(m), Kind::Fox => self.fox_tick(m), Kind::PolarBear => self.bear_tick(m), Kind::Bee => self.bee_tick(m), Kind::Armadillo => self.armadillo_tick(m), Kind::Panda => self.panda_tick(m), Kind::Sniffer => self.sniffer_tick(m), _ => {} }
    }
    /// The family's aiStep before LivingEntity.aiStep (Parrot: the jukebox and the imitation draw).
    pub fn pet_ai_step_pre(&mut self, m: &mut Mob) { if m.kind == Kind::Parrot { self.parrot_ai_step_pre(m); } if m.kind == Kind::Fox { self.fox_ai_step_pre(m); } if m.kind == Kind::Goat { self.goat_ai_step_pre(m); } }
    /// The family's aiStep after LivingEntity.aiStep (Wolf's shake and anger, Parrot's flapping, Rabbit's jump clock, Fox's eating).
    pub fn pet_ai_step_post(&mut self, m: &mut Mob) {
        match m.kind {
            Kind::Wolf => self.wolf_ai_step(m),
            Kind::Parrot => parrot::calculate_flapping(m),
            Kind::Rabbit => rabbit::ai_step(m),
            Kind::Fox => self.fox_ai_step_post(m),
            Kind::Bee => self.bee_ai_step(m),
            Kind::Panda => self.panda_pickup(m),
            _ => {}
        }
    }
    /// Mob.customServerAiStep of the family (Cat and Ocelot's pose, Rabbit's jumps).
    pub fn pet_custom_step(&mut self, m: &mut Mob) {
        match m.kind { Kind::Rabbit => self.rabbit_custom_step(m), Kind::Cat | Kind::Ocelot => cat::custom_step(m), Kind::Bee => self.bee_custom_step(m), Kind::Armadillo => self.armadillo_custom_step(m), _ => {} }
    }
    /// The type's hurt before LivingEntity.hurt: Wolf and Parrot stop sitting, Fox wakes; Rabbit's and Cat's fall immunity is the tag's.
    pub fn pet_hurt_pre(&mut self, m: &mut Mob, src: &Src) {
        if src.bypasses_invulnerability() && false { return; }
        if matches!(m.kind, Kind::Wolf | Kind::Parrot) { set_ordered_to_sit(m, false); }
        if m.kind == Kind::Fox { fox::hurt_pre(m); }
        // Bee.hurt: beePollinateGoal.stopPollinating
        if m.kind == Kind::Bee { st(m).bee.pollinating = false; }
        if m.kind == Kind::Panda { panda::hurt_pre(m); }
    }
    /// LivingEntity.actuallyHurt's replacement: Wolf.actuallyHurt with armour absorbing the damage (true: the health is untouched).
    pub fn pet_actually_hurt(&mut self, m: &mut Mob, src: &Src, f: f32) -> bool { m.kind == Kind::Wolf && self.wolf_armor_absorb(m, src, f) }
    /// LivingEntity.die's family part (Wolf.die clears the shake; TamableAnimal's death message is chat: not modelled).
    pub fn pet_die(&mut self, m: &mut Mob) {
        if m.kind == Kind::Wolf { let p = st(m); p.wet = false; p.shaking = false; p.shake = 0.0; p.shake_o = 0.0; }
        // Mob.dropCustomDeathLoot: the body armour (drop chance 2: always) with the loot rule, not for a baby
        if m.kind == Kind::Wolf && self.rule("doMobLoot") && !m.baby { if let Some(a) = st(m).armor.take() { self.spawn_at_item(m, a, 0.0); } }
        if m.kind == Kind::Fox { self.fox_drop_held(m); }
        if m.kind == Kind::Sniffer { sniffer::die(m); }
    }
    /// The kinds' mobInteract before Animal's (true: the action was consumed).
    pub fn pet_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(k) = self.ents.get(target).map(|m| m.kind) else { return false };
        if !mine(k) { return false; }
        let Some(&i) = self.ents.ix.get(&target) else { return false };
        let Some(mut m) = self.ents.mobs[i].take() else { return false };
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let r = if !m.alive() { false } else {
            match k {
                Kind::Wolf => self.wolf_interact(pi, &mut m, slot, &held),
                Kind::Cat => self.cat_interact(pi, &mut m, slot, &held),
                Kind::Ocelot => self.ocelot_interact(pi, &mut m, slot, &held),
                Kind::Parrot => self.parrot_interact(pi, &mut m, slot, &held),
                Kind::Mooshroom => self.mooshroom_interact(pi, &mut m, slot, &held),
                Kind::Goat => self.goat_interact(pi, &mut m, slot, &held),
                Kind::Armadillo => self.armadillo_interact(pi, &mut m, slot, &held),
                Kind::Panda => self.panda_interact(pi, &mut m, slot, &held),
                _ => self.animal_mob_interact(pi, &mut m, slot, &held),
            }
        };
        self.ents.mobs[i] = Some(m);
        self.sync(pi);
        r
    }
    /// Animal.canMate for the family.
    pub fn pet_can_mate(&self, m: &Mob, o: &Mob) -> bool {
        if o.id == m.id || o.kind != m.kind { return false; }
        let love = m.own.in_love > 0 && o.own.in_love > 0;
        match m.kind {
            Kind::Wolf => is_tame(m) && is_tame(o) && !sitting_pose(o) && love,
            Kind::Cat => is_tame(m) && is_tame(o) && love,
            Kind::Parrot => false,
            Kind::Sniffer => sniffer::mate_state_ok(m) && sniffer::mate_state_ok(o) && love,
            _ => love,
        }
    }
    /// AgeableMob.getBreedOffspring of the family.
    pub fn pet_offspring(&mut self, m: &mut Mob, o: &mut Mob) -> Option<Mob> {
        let mut c = self.new_mob(m.kind, m.pos, 0.0);
        match m.kind {
            Kind::Wolf | Kind::Cat => {
                // the variant of either parent (the parent's random), then the owner and a parent's collar when tame
                let v = if m.rng.next_bool() { pv(m).variant } else { pv(o).variant };
                st(&mut c).variant = v;
                if is_tame(m) {
                    st(&mut c).owner = owner(m); set_tame(&mut c, true, true);
                    let col = if m.rng.next_bool() { pv(m).collar } else { pv(o).collar };
                    st(&mut c).collar = col;
                }
            }
            Kind::Rabbit => { let v = rabbit::offspring_variant(self, m, o); rabbit::set_variant(&mut c, v); }
            Kind::Fox => { self.fox_offspring(m, o, &mut c); }
            Kind::Ocelot | Kind::PolarBear | Kind::Bee | Kind::Armadillo => {}
            Kind::Mooshroom => { let v = self.mooshroom_offspring(m, o); st(&mut c).variant = v; }
            Kind::Goat => self.goat_offspring(m, o, &mut c),
            Kind::Panda => self.panda_offspring(m, o, &mut c),
            _ => return None,
        }
        Some(c)
    }
    /// The family's entity data (pairing: what is not at its default; afterwards the dirty values).
    pub fn pet_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let p = pv(m);
        if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); }
        if tamable(m.kind) {
            if p.flags != 0 || !all { out.push(e(17, "byte", J::n(p.flags as f64))); }
            if p.owner.is_some() || !all { out.push(e(18, "optional_uuid", p.owner.and_then(|o| self.uuid_of(o)).or(p.owner_uuid).map_or(J::Null, |u| J::st(&format!("{u:032x}"))))); }
        }
        match m.kind {
            Kind::Wolf => {
                if p.interested || !all { out.push(e(19, "boolean", J::Bool(p.interested))); }
                if p.collar != 14 || !all { out.push(e(20, "int", J::n(p.collar as f64))); }
                if m.own.anger_time != 0 || !all { out.push(e(21, "int", J::n(m.own.anger_time as f64))); }
                if p.variant != wolf::PALE || !all { out.push(e(22, "wolf_variant", J::n(p.variant as f64))); }
            }
            Kind::Cat => {
                if p.variant != 1 || !all { out.push(e(19, "cat_variant", J::n(p.variant as f64))); }
                if p.lying || !all { out.push(e(20, "boolean", J::Bool(p.lying))); }
                if p.relax || !all { out.push(e(21, "boolean", J::Bool(p.relax))); }
                if p.collar != 14 || !all { out.push(e(22, "int", J::n(p.collar as f64))); }
            }
            Kind::Ocelot => { if p.trusting || !all { out.push(e(17, "boolean", J::Bool(p.trusting))); } }
            Kind::Parrot => { if p.variant != 0 || !all { out.push(e(19, "int", J::n(p.variant as f64))); } }
            Kind::PolarBear => { if p.lying || !all { out.push(e(17, "boolean", J::Bool(p.lying))); } }
            Kind::Mooshroom => { if p.variant != 0 || !all { out.push(e(17, "string", J::st(if p.variant == 1 { "brown" } else { "red" }))); } }
            Kind::Rabbit => { if p.variant != 0 || !all { out.push(e(17, "int", J::n(p.variant as f64))); } }
            Kind::Bee => bee::meta(m, all, &mut out),
            Kind::Goat => goat::meta(m, all, &mut out),
            Kind::Armadillo => armadillo::meta(m, all, &mut out),
            Kind::Panda => panda::meta(m, all, &mut out),
            Kind::Sniffer => sniffer::meta(m, all, &mut out),
            Kind::Fox => {
                if p.variant != 0 || !all { out.push(e(17, "int", J::n(p.variant as f64))); }
                if p.fox_flags != 0 || !all { out.push(e(18, "byte", J::n(p.fox_flags as f64))); }
                for (k, t) in p.trusted.iter().enumerate() { if t.is_some() || !all { out.push(e(19 + k as i64, "optional_uuid", t.and_then(|o| self.uuid_of(o)).map_or(J::Null, |u| J::st(&format!("{u:032x}"))))); } }
            }
            _ => {}
        }
        out
    }
    /// The family's readAdditionalSaveData: TamableAnimal's Owner and Sitting, the variants, CollarColor, Trusting, Wolf's anger, Fox's
    /// Sleeping / Sitting / Crouching and Trusted, Rabbit's MoreCarrotTicks. The owner's UUID names a player only while one has it.
    pub fn pet_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let int = |k: &str| t.get(k).map(|v| v.int() as i32);
        let s = |k: &str| t.get(k).map(|v| v.str().trim_start_matches("minecraft:").to_string());
        if tamable(m.kind) {
            if let Some(u) = t.get("Owner").and_then(saved_uuid) {
                st(m).owner_uuid = Some(u);
                // the owner is found by its UUID (pet_owner: the players' offline UUIDs, serve/players.rs)
                set_tame(m, true, false);
                // Wolf: the max health of a tame wolf is the saved attribute's; applyTamingSideEffects is not called here
                if m.kind == Kind::Wolf { m.a.max_health.base = 40.0; }
            }
            let sit = int("Sitting").unwrap_or(0) != 0;
            set_ordered_to_sit(m, sit); set_sitting_pose(m, sit);
        }
        if let Some(c) = int("CollarColor") { st(m).collar = (c & 15) as u8; }
        match m.kind {
            Kind::Wolf => {
                if let Some(v) = s("variant").and_then(|v| wolf::VARIANTS.iter().position(|x| *x == v)) { st(m).variant = v as i32; }
                m.own.anger_time = int("AngerTime").unwrap_or(0);
            }
            Kind::Cat => { if let Some(v) = s("variant").and_then(|v| cat::VARIANTS.iter().position(|x| *x == v)) { st(m).variant = v as i32; } }
            Kind::Parrot => st(m).variant = int("Variant").unwrap_or(0),
            Kind::Ocelot => st(m).trusting = int("Trusting").unwrap_or(0) != 0,
            Kind::Rabbit => { rabbit::set_variant(m, int("RabbitType").unwrap_or(0)); st(m).more_carrot = int("MoreCarrotTicks").unwrap_or(0); }
            Kind::Fox => fox::read(m, t, &s, &int),
            Kind::Mooshroom => st(m).variant = if s("Type").as_deref() == Some("brown") { 1 } else { 0 },
            Kind::PolarBear => m.own.anger_time = int("AngerTime").unwrap_or(0),
            Kind::Bee => bee::read(m, t),
            Kind::Goat => goat::read(m, t),
            Kind::Armadillo => armadillo::read(m, t),
            Kind::Panda => panda::read(m, t),
            _ => {}
        }
        m.dirty.own = true;
    }
}
fn saved_uuid(n: &crate::nbt::N) -> Option<u128> {
    match n { crate::nbt::N::Ints(v) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None }
}

/// Mob.getWalkTargetValue of the family (Bee: air).
pub fn walk_target(srv: &Server, m: &Mob, p: [i32; 3]) -> Option<f32> { if m.kind == Kind::Bee { Some(bee::walk_target(srv, p)) } else { None } }
/// Mob.removeWhenFarAway of the kinds that override it (Cat, Ocelot).
pub fn remove_when_far(m: &Mob) -> Option<bool> { if matches!(m.kind, Kind::Cat | Kind::Ocelot) { Some(cat::remove_when_far(m)) } else { None } }
/// Mob.getMaxHeadYRot of the kinds that override it (Goat 15; LookControl.clampHeadRotationToBody, BodyRotationControl).
pub fn max_head_y_rot(m: &Mob) -> f32 { match m.kind { Kind::Goat => 15.0, Kind::Sniffer => 50.0, Kind::Armadillo => armadillo::max_head_y_rot(m), _ => 75.0 } }
/// The type's hurt amount before LivingEntity.hurt (Armadillo: (f - 1) / 2 while scared).
pub fn hurt_amount(m: &Mob, f: f32) -> f32 { if m.kind == Kind::Armadillo { armadillo::hurt_amount(m, f) } else { f } }
/// Animal.canFallInLove's family part (Armadillo: not while scared).
pub fn can_fall_in_love(m: &Mob) -> bool { !armadillo::scared(m) }
/// The body rotation control does nothing (Armadillo's while scared).
pub fn body_frozen(m: &Mob) -> bool { armadillo::scared(m) }
/// Entity.discardFriction (Goat's long jump).
pub fn discard_friction(m: &Mob) -> bool { m.kind == Kind::Goat && goat::discard_friction(m) }
/// The type's calculateFallDamage reduction (Goat: 10).
pub fn fall_reduction(k: Kind) -> i32 { if k == Kind::Goat { 10 } else { 0 } }
/// Entity.isNoGravity (the parrot's FlyingMoveControl sets it).
pub fn no_gravity(m: &Mob) -> bool { m.pet.as_ref().map_or(false, |p| p.no_gravity) }
/// The family's move controls before MoveControl.tick: RabbitMoveControl's speed (then the base runs), FlyingMoveControl (instead of it).
pub fn move_control(srv: &mut Server, m: &mut Mob) -> bool {
    match m.kind { Kind::Rabbit => { srv.rabbit_move_control_pre(m); false } Kind::Parrot => { fly::fly_move_control(m, 10.0, false); true } Kind::Bee => { fly::fly_move_control(m, 20.0, true); true } Kind::Panda => panda::move_blocked(srv, m), _ => false }
}
/// SpawnPlacementTypes.ON_GROUND for ocelots and parrots: leaves (isValidSpawn OCELOT_OR_PARROT) hold them.
pub fn placement(srv: &Server, kind: Kind, p: [i32; 3]) -> Option<bool> {
    let below = srv.bf([p[0], p[1] - 1, p[2]]);
    let ok = matches!((kind, below.spawn), (Kind::Ocelot | Kind::Parrot, super::blocks::SpawnRule::OcelotParrot) | (Kind::PolarBear, super::blocks::SpawnRule::PolarBear));
    if !ok { return None; }
    let empty = |q: [i32; 3]| { let b = srv.bf(q); !b.full && !b.signal && b.fluid == 0 && !b.no_spawn_inside && !(b.danger || b.burning) };
    Some(empty(p) && empty([p[0], p[1] + 1, p[2]]))
}
/// The family's spawn rules (SpawnPlacements.checkSpawnRules) and its placement (ON_GROUND, the ocelot and parrot heights).
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], _reason: &str) -> Option<bool> {
    let below = srv.s.name(p[0], p[1] - 1, p[2]).to_string();
    let on = |l: &[&str]| l.contains(&below.as_str());
    let tag: bool = match kind {
        Kind::Wolf => on(&["grass_block", "snow", "snow_block", "coarse_dirt", "podzol"]),
        Kind::Fox => on(&["grass_block", "snow", "snow_block", "podzol", "coarse_dirt"]),
        Kind::Rabbit => on(&["grass_block", "snow", "snow_block", "sand"]),
        // Goat.checkGoatSpawnRules: GOATS_SPAWNABLE_ON
        Kind::Goat => on(&["grass_block", "stone", "snow", "snow_block", "packed_ice", "gravel"]),
        // Armadillo.checkArmadilloSpawnRules: ARMADILLO_SPAWNABLE_ON (BADLANDS_TERRACOTTA)
        Kind::Armadillo => on(&["grass_block", "red_sand", "coarse_dirt", "terracotta", "white_terracotta", "yellow_terracotta", "orange_terracotta", "red_terracotta", "brown_terracotta", "light_gray_terracotta"]),
        Kind::Parrot => on(&["grass_block", "air"]) || below.ends_with("_leaves") || is_log(&below),
        // Ocelot.checkOcelotSpawnRules: nextInt(3) != 0 (the block test is checkSpawnObstruction's: ocelot_obstruction)
        Kind::Ocelot => return Some(srv.s.rt.random.next_int_b(3) != 0),
        Kind::Cat => return None,
        Kind::PolarBear | Kind::Mooshroom => return bear::spawn_rule(srv, kind, p),
        _ => return None,
    };
    Some(tag && bright_enough(srv, p))
}
/// Animal.isBrightEnoughToSpawn: raw brightness above 8.
pub fn bright_enough(srv: &mut Server, p: [i32; 3]) -> bool { srv.s.rt.day = srv.day; crate::ticking::raw_brightness(&mut srv.s, p, 0) > 8 }
fn is_log(n: &str) -> bool { n.ends_with("_log") || n.ends_with("_wood") || n.ends_with("_stem") || n.ends_with("_hyphae") || n == "mangrove_roots" }
/// Ocelot.checkSpawnObstruction: unobstructed, no liquid, at or above the sea level, on grass or leaves.
pub fn ocelot_obstruction(srv: &Server, m: &Mob) -> bool {
    if srv.box_liquid(&m.bb()) { return false; }
    let c = m.cell();
    if c[1] < 63 { return false; }
    let n = srv.s.name(c[0], c[1] - 1, c[2]);
    n == "grass_block" || n.ends_with("_leaves")
}

// ---- goals ----
/// Mob.registerGoals of the family.
pub fn register(srv: &mut Server, m: &mut Mob) {
    match m.kind {
        Kind::Wolf => wolf::register(srv, m),
        Kind::Cat | Kind::Ocelot => cat::register(srv, m),
        Kind::Parrot => parrot::register(srv, m),
        Kind::Rabbit => rabbit::register(srv, m),
        Kind::Fox => fox::register(srv, m),
        Kind::PolarBear | Kind::Mooshroom => bear::register(srv, m),
        Kind::Bee => bee::register(srv, m),
        Kind::Goat => goat::init(srv, m),
        Kind::Armadillo => armadillo::init(srv, m),
        Kind::Panda => panda::register(srv, m),
        Kind::Sniffer => sniffer::init(srv, m),
        _ => {}
    }
}
pub(crate) fn look(d: f32) -> G { G::LookAt { dist: d, prob: 0.02, at: None, time: 0 } }
pub(crate) fn rl() -> G { G::RandomLook { rx: 0.0, rz: 0.0, time: 0 } }
pub(crate) fn stroll(s: f64, prob: f32) -> G { G::Stroll { speed: s, interval: 120, prob, want: [0.0; 3], force: false } }
pub(crate) fn tg(see: bool) -> Tgt { Tgt { must_see: see, unseen_memory: 60, ..Tgt::default() } }
pub(crate) fn panic(speed: f64, env: bool) -> GP { GP::Panic { env, rabbit: false, g: Box::new(G::Panic { speed, pos: [0.0; 3] }) } }
pub(crate) fn follow(speed: f64, start: f32, stop: f32) -> GP { GP::Follow { speed, start, stop, recalc: 0, old_water: None, owner: None } }
pub(crate) fn target(want: PW, see: bool, interval: i32, non_tame: bool) -> GP { GP::Target { t: tg(see), want, interval: reduced(interval), non_tame, target: None } }
/// Llama.LlamaAttackWolfGoal: NearestAttackableTargetGoal<Wolf>(16, mustSee false, mustReach true: not modelled) for wild wolves.
pub fn llama_attack_wolf() -> GP { target(PW::WildWolf, false, 16, false) }
pub(crate) fn avoid(who: PW, dist: f32, walk: f64, sprint: f64) -> GP { GP::Avoid { who, dist, walk, sprint, to_avoid: None, path: None } }

/// DamageTypeTags.PANIC_ENVIRONMENTAL_CAUSES.
fn env_panic(t: &str) -> bool { matches!(t, "cactus" | "freeze" | "hot_floor" | "in_fire" | "lava" | "lightning_bolt" | "on_fire") }
fn d2(a: [f64; 3], b: [f64; 3]) -> f64 { super::dist2(a, b) }

/// Does `l` match what a family goal wants?
fn wanted(srv: &Server, m: &Mob, w: PW, l: &Liv) -> bool {
    let k = l.kind;
    match w {
        PW::Player => l.player.is_some(),
        PW::AngryPlayer => l.player.is_some() && super::golem::is_angry_at(srv, m, l),
        PW::Llama => matches!(k, Some(Kind::Llama | Kind::TraderLlama)),
        PW::Wolf => k == Some(Kind::Wolf),
        PW::Monster => k.map_or(false, |k| k.monster()),
        PW::Prey => matches!(k, Some(Kind::Sheep | Kind::Rabbit | Kind::Fox)),
        PW::Rabbit => k == Some(Kind::Rabbit),
        PW::Chicken => k == Some(Kind::Chicken),
        PW::Skeleton => matches!(k, Some(Kind::Skeleton | Kind::Stray | Kind::WitherSkeleton | Kind::Bogged)),
        PW::FoxPrey => matches!(k, Some(Kind::Chicken | Kind::Rabbit)),
        PW::FoxFish => matches!(k, Some(Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish)),
        PW::Creeper => k == Some(Kind::Creeper),
        // Turtle.BABY_ON_LAND_SELECTOR (turtles are not modelled: never present)
        PW::Turtle => k == Some(Kind::Turtle) && l.baby,
        PW::Fox => k == Some(Kind::Fox),
        PW::Ocelot => k == Some(Kind::Ocelot),
        PW::Cat => k == Some(Kind::Cat),
        PW::WildWolf => k == Some(Kind::Wolf) && !srv.ents.get(l.id).map_or(false, is_tame),
    }
}
/// EntityGetter.getNearestEntity over the box inflated by (follow, 4, follow) for the goal's class and selector (players by Level.getNearestPlayer).
fn nearest(srv: &mut Server, m: &mut Mob, w: PW, c: &Cond) -> Option<i32> {
    let eye = [m.pos[0], m.eye_y(), m.pos[2]];
    if matches!(w, PW::Player | PW::AngryPlayer) {
        let mut best: Option<(f64, i32)> = None;
        for pi in 0..srv.players.len() {
            let l = srv.player_liv(pi);
            if w == PW::AngryPlayer && !super::golem::is_angry_at(srv, m, &l) { continue; }
            if !srv.cond_test(m, c, &l) { continue; }
            let d = d2(l.pos, eye);
            if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
        }
        return best.map(|b| b.1);
    }
    let f = c.range.max(0.0);
    let b = m.bb();
    let mut best: Option<(f64, i32)> = None;
    for l in srv.entities_in([b[0] - f, b[1] - 4.0, b[2] - f, b[3] + f, b[4] + 4.0, b[5] + f], Some(m.id)) {
        if l.player.is_some() || !l.alive || !wanted(srv, m, w, &l) { continue; }
        if !srv.cond_test(m, c, &l) { continue; }
        let d = d2(l.pos, eye);
        if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
    }
    best.map(|b| b.1)
}
/// TargetGoal.canAttack without mustReach: the conditions and the tamable's canAttack.
fn can_attack(srv: &mut Server, m: &mut Mob, l: &Liv, c: &Cond) -> bool { srv.pet_can_attack(m, l) && srv.cond_test(m, c, l) }
/// AvoidEntityGoal's class with the kind's extra predicate (Ocelot / Rabbit: the player not in creative is the default selector's).
fn avoid_pred(srv: &Server, m: &Mob, w: PW, l: &Liv) -> bool {
    if !wanted(srv, m, w, l) { return false; }
    // EntitySelector.NO_CREATIVE_OR_SPECTATOR (the default avoid predicate)
    !(l.player.is_some() && (l.creative || l.spectator))
}

pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GP) -> bool {
    match g {
        GP::Sit => {
            if !is_tame(m) || m.in_water || !m.ground { return false; }
            let Some(o) = srv.pet_owner(m) else { return true };
            let hurt = srv.ents.pet.hurt_by.contains_key(&o.id) && srv.ents.pet.hurt_by.get(&o.id).map_or(false, |h| srv.liv(h.0).map_or(false, |l| l.alive));
            if d2(m.pos, o.pos) < 144.0 && hurt { false } else { ordered_to_sit(m) }
        }
        GP::Follow { start, owner: ow, .. } => {
            let Some(o) = srv.pet_owner(m) else { return false };
            if srv.unable_to_move_to_owner(m) { return false; }
            if d2(m.pos, o.pos) < (*start * *start) as f64 { return false; }
            *ow = Some(o.id); true
        }
        GP::Panic { env, g, .. } => {
            if *env && !(m.kind == Kind::PolarBear && m.baby) && !goals::last_damage_source(srv, m).map_or(false, env_panic) { return false; }
            goals::goal_can_use(srv, m, g)
        }
        GP::Owner { by, t, ts, who } => {
            if !is_tame(m) || ordered_to_sit(m) { return false; }
            let Some(o) = srv.pet_owner(m) else { return false };
            let map = if *by { &srv.ents.pet.hurt_by } else { &srv.ents.pet.hurt };
            let (h, i) = map.get(&o.id).copied().map_or((None, 0), |(a, b)| (Some(a), b));
            *who = h;
            let _ = t;
            let Some(l) = h.and_then(|h| srv.liv(h)) else { return false };
            i != *ts && can_attack(srv, m, &l, &Cond::combat(-1.0)) && srv.wants_to_attack(m, &l, &o)
        }
        GP::Beg { player, .. } => {
            let c = Cond::non_combat(8.0);
            *player = srv.nearest_player(m, &c, [m.pos[0], m.eye_y(), m.pos[2]]);
            player.map_or(false, |p| holds_beg(srv, m, p))
        }
        GP::Avoid { who, dist, to_avoid, path, .. } => {
            // AvoidEntityGoal.canUse: the nearest of the class in the box inflated by maxDist (3 up and down), then a position away
            let w = *who;
            let r = *dist as f64;
            let b = m.bb();
            // TargetingConditions.forCombat().range(maxDist) with the goal's predicates; players come with the entity search
            let mut best: Option<(f64, Liv)> = None;
            for l in srv.entities_in([b[0] - r, b[1] - 3.0, b[2] - r, b[3] + r, b[4] + 3.0, b[5] + r], Some(m.id)) {
                if !avoid_pred(srv, m, w, &l) || !srv.cond_test(m, &Cond::combat(r), &l) { continue; }
                let d = d2(l.pos, m.pos);
                if best.as_ref().map_or(true, |x| d < x.0) { best = Some((d, l)); }
            }
            let Some((_, l)) = best else { return false };
            // the kinds' extra conditions
            if !avoid_extra(srv, m, w, &l) { return false; }
            *to_avoid = Some(l.id);
            let away = [2.0 * m.pos[0] - l.pos[0], 2.0 * m.pos[1] - l.pos[1], 2.0 * m.pos[2] - l.pos[2]];
            let Some(p) = super::brain::behaviors::default_pos_towards(srv, m, 16, 7, away, std::f32::consts::FRAC_PI_2 as f64) else { return false };
            if d2(p, l.pos) < d2(m.pos, l.pos) { return false; }
            *path = srv.create_path(m, [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32], 0);
            path.is_some()
        }
        GP::Target { t, want, interval, non_tame, target } => {
            if *non_tame && is_tame(m) { return false; }
            if *interval > 0 && m.rng.next_int_b(*interval) != 0 { return false; }
            // LlamaAttackWolfGoal.getFollowDistance: a quarter
            let f = m.a.follow.value() * if *want == PW::WildWolf { 0.25 } else { 1.0 };
            let c = if t.must_see { Cond::combat(f) } else { Cond { los: false, ..Cond::combat(f) } };
            *target = nearest(srv, m, *want, &c);
            target.is_some()
        }
        GP::ResetAnger { ts } => srv.rule("universalAnger") && m.hurt_by.and_then(|h| srv.liv(h)).map_or(false, |l| l.player.is_some()) && m.hurt_by_ts > *ts,
        GP::Tempt { g, cat: c, .. } => {
            if *c && is_tame(m) { return false; }
            goals::goal_can_use(srv, m, g)
        }
        GP::OcelotAttack { target, .. } => { *target = m.target; target.is_some() }
        GP::OnBlock { mtb, bed } => cat::on_block_can_use(srv, m, mtb, *bed),
        GP::RelaxOnOwner => false,   // the owner never sleeps here (// UNIT sleeping)
        GP::ParrotWander { want, .. } => parrot::wander_can_use(srv, m, want),
        GP::Shoulder { .. } => parrot::shoulder_can_use(srv, m),
        GP::FollowMob { following, .. } => parrot::follow_mob_can_use(srv, m, following),
        GP::RaidGarden { mtb, wants, can } => rabbit::raid_can_use(srv, m, mtb, wants, can),
        GP::Fox(f) => fox::can_use(srv, m, f),
        GP::BearMelee(g) | GP::BearHurtBy(g) => goals::goal_can_use(srv, m, g),
        GP::BearPlayers { target, .. } => bear::players_can_use(srv, m, target),
        GP::Bee(b) => bee::can_use(srv, m, b),
        GP::Panda(x) => panda::can_use(srv, m, x),
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GP) -> bool {
    match g {
        GP::Sit => ordered_to_sit(m),
        GP::Follow { stop, owner: ow, .. } => {
            if m.nav.is_done() || srv.unable_to_move_to_owner(m) { return false; }
            let Some(o) = ow.and_then(|o| srv.liv(o)) else { return false };
            !(d2(m.pos, o.pos) <= (*stop * *stop) as f64)
        }
        GP::Panic { g, .. } => goals::goal_continue(srv, m, g),
        GP::Owner { t, .. } | GP::Target { t, .. } => goals::target_continue(srv, m, t),
        GP::Beg { player, look } => {
            let Some(l) = player.and_then(|p| srv.liv(p)) else { return false };
            if !l.alive || d2(m.pos, l.pos) > 64.0 { return false; }
            *look > 0 && holds_beg(srv, m, l.id)
        }
        GP::Avoid { .. } => !m.nav.is_done(),
        GP::ResetAnger { .. } => false,
        GP::Tempt { g, .. } => goals::goal_continue(srv, m, g),
        GP::OcelotAttack { target, .. } => {
            let Some(l) = target.and_then(|t| srv.liv(t)) else { return false };
            if !l.alive { return false; }
            if d2(m.pos, l.pos) > 225.0 { return false; }
            if !m.nav.is_done() { return true; }
            *target = m.target; target.is_some()
        }
        GP::OnBlock { mtb, bed } => cat::on_block_continue(srv, m, mtb, *bed),
        GP::RelaxOnOwner => false,
        GP::ParrotWander { .. } => !m.nav.is_done(),
        GP::Shoulder { riding } => !*riding && !ordered_to_sit(m),
        GP::FollowMob { following, .. } => following.and_then(|f| srv.liv(f)).map_or(false, |l| !m.nav.is_done() && d2(m.pos, l.pos) > 9.0),
        GP::RaidGarden { mtb, can, .. } => *can && rabbit::raid_continue(srv, m, mtb),
        GP::Fox(f) => fox::can_continue(srv, m, f),
        GP::BearMelee(g) | GP::BearHurtBy(g) => goals::goal_continue(srv, m, g),
        GP::BearPlayers { t, .. } => goals::target_continue(srv, m, t),
        GP::Bee(b) => bee::can_continue(srv, m, b),
        GP::Panda(x) => panda::can_continue(srv, m, x),
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GP) {
    match g {
        GP::Sit => { m.nav.stop(); set_sitting_pose(m, true); }
        GP::Follow { recalc, old_water, .. } => { *recalc = 0; *old_water = Some(m.malus[Pt::Water as usize].unwrap_or(Pt::Water.malus())); m.malus[Pt::Water as usize] = Some(0.0); }
        GP::Panic { g, .. } => goals::goal_start(srv, m, g),
        GP::Owner { by, t, ts, who } => {
            m.target = *who;
            if let Some(o) = srv.pet_owner(m) { let map = if *by { &srv.ents.pet.hurt_by } else { &srv.ents.pet.hurt }; *ts = map.get(&o.id).map_or(0, |x| x.1); }
            t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0;
        }
        GP::Target { t, target, .. } => { m.target = *target; t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        GP::Beg { look, .. } => { set_interested(m, true); *look = reduced(40 + m.rng.next_int_b(40)); }
        GP::Avoid { walk, path, .. } => { if m.kind == Kind::Wolf { m.target = None; } let (p, s) = (path.take(), *walk); srv.move_to_path(m, p, s); }
        GP::ResetAnger { ts } => {
            *ts = m.hurt_by_ts;
            m.forget_and_refresh_anger();
            // alertOthersOfSameType: the same type within the follow range (10 up) that is not allied to the player
            let f = m.a.follow.value();
            let b = super::bb_of(m.pos, m.w, m.h);
            for l in srv.entities_in([b[0] - f, b[1] - 10.0, b[2] - f, b[3] + f, b[4] + 10.0, b[5] + f], Some(m.id)) {
                if l.kind != Some(m.kind) { continue; }
                if let Some(o) = srv.ents.get_mut(l.id) { if o.id != m.id && o.target.is_none() { o.forget_and_refresh_anger(); } }
            }
        }
        GP::Tempt { g, .. } => goals::goal_start(srv, m, g),
        GP::OcelotAttack { .. } => {}
        GP::OnBlock { mtb, bed } => cat::on_block_start(srv, m, mtb, *bed),
        GP::RelaxOnOwner => {}
        GP::ParrotWander { speed, want } => { let (w, s) = (*want, *speed); srv.move_to_pos(m, w, s); }
        GP::Shoulder { riding } => { *riding = false; m.nav.stop(); }
        GP::FollowMob { recalc, .. } => { *recalc = 0; }
        GP::RaidGarden { mtb, .. } => rabbit::mtb_start(srv, m, mtb),
        GP::Fox(f) => fox::start(srv, m, f),
        GP::BearMelee(g) => goals::goal_start(srv, m, g),
        GP::BearHurtBy(g) => { goals::goal_start(srv, m, g); bear::cub_alert(srv, m); }
        GP::BearPlayers { t, target } => { m.target = *target; t.unseen = 0; }
        GP::Bee(b) => bee::start(srv, m, b),
        GP::Panda(x) => panda::start(srv, m, x),
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GP) {
    match g {
        GP::Sit => set_sitting_pose(m, false),
        GP::Follow { old_water, owner: ow, .. } => { *ow = None; m.nav.stop(); m.malus[Pt::Water as usize] = *old_water; }
        GP::Panic { g, .. } => goals::goal_stop(srv, m, g),
        GP::Owner { t, .. } | GP::Target { t, .. } => { m.target = None; t.target_mob = None; }
        GP::Beg { player, .. } => { set_interested(m, false); *player = None; }
        GP::Avoid { to_avoid, .. } => *to_avoid = None,
        GP::Tempt { g, .. } => goals::goal_stop(srv, m, g),
        GP::OcelotAttack { target, .. } => { *target = None; m.nav.stop(); }
        GP::OnBlock { bed, .. } => cat::on_block_stop(m, *bed),
        GP::ParrotWander { .. } => {}
        GP::FollowMob { following, .. } => { *following = None; m.nav.stop(); }
        GP::RaidGarden { .. } => {}
        GP::Fox(f) => fox::stop(srv, m, f),
        GP::BearMelee(g) => { bear::set_standing(m, false); goals::goal_stop(srv, m, g); }
        GP::BearHurtBy(g) => goals::goal_stop(srv, m, g),
        GP::BearPlayers { t, .. } => { m.target = None; t.target_mob = None; }
        GP::Bee(b) => bee::stop(srv, m, b),
        GP::Panda(x) => panda::stop(srv, m, x),
        _ => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GP) {
    match g {
        GP::Follow { speed, recalc, owner: ow, .. } => {
            let bl = srv.should_teleport_to_owner(m);
            let Some(o) = ow.and_then(|o| srv.liv(o)) else { return };
            if !bl { let x = if sitting_pose(m) && m.kind == Kind::Wolf { 20.0 } else { 40.0 }; set_look_at(m, [o.pos[0], o.eye_y(), o.pos[2]], 10.0, x); }
            *recalc -= 1;
            if *recalc <= 0 {
                *recalc = reduced(10);
                if bl { srv.teleport_to_owner(m); } else { let s = *speed; srv.move_to_entity(m, &o, s); }
            }
        }
        GP::Panic { g, rabbit: rb, .. } => {
            if tamable(m.kind) && !srv.unable_to_move_to_owner(m) && srv.should_teleport_to_owner(m) { srv.teleport_to_owner(m); }
            goals::goal_tick(srv, m, g);
            // RabbitPanicGoal.tick: the speed modifier follows the goal's
            if *rb { if let G::Panic { speed, .. } = **g { srv.rabbit_set_speed(m, speed); } }
        }
        GP::Beg { player, look } => {
            if let Some(l) = player.and_then(|p| srv.liv(p)) { let x = if sitting_pose(m) { 20.0 } else { 40.0 }; set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, x); }
            *look -= 1;
        }
        GP::Avoid { sprint, walk, to_avoid, .. } => {
            if m.kind == Kind::Wolf { m.target = None; }
            let Some(l) = to_avoid.and_then(|t| srv.liv(t)) else { return };
            let s = if d2(m.pos, l.pos) < 49.0 { *sprint } else { *walk };
            m.nav.speed = s;
            if m.kind == Kind::Rabbit { srv.rabbit_set_speed(m, s); }
        }
        GP::Tempt { g, cat: c, selected } => {
            goals::goal_tick(srv, m, g);
            if *c {
                // CatTemptGoal.tick: the selected player is kept or forgotten at random
                let p = if let G::Tempt { player, .. } = **g { player } else { None };
                if selected.is_none() && m.rng.next_int_b(reduced(600)) == 0 { *selected = p; } else if m.rng.next_int_b(reduced(500)) == 0 { *selected = None; }
            }
        }
        GP::OcelotAttack { target, time } => {
            let Some(l) = target.and_then(|t| srv.liv(t)) else { return };
            set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 30.0, 30.0);
            let d = (m.w * 2.0 * m.w * 2.0) as f64;
            let e = d2(m.pos, l.pos);
            let f = if e > d && e < 16.0 { 1.33 } else if e < 225.0 { 0.6 } else { 0.8 };
            srv.move_to_entity(m, &l, f);
            *time = (*time - 1).max(0);
            if !(e > d) && *time <= 0 { *time = 20; srv.do_hurt_target(m, &l); }
        }
        GP::OnBlock { mtb, bed } => cat::on_block_tick(srv, m, mtb, *bed),
        GP::Shoulder { riding } => parrot::shoulder_tick(srv, m, riding),
        GP::FollowMob { following, recalc } => parrot::follow_mob_tick(srv, m, following, recalc),
        GP::RaidGarden { mtb, can, .. } => rabbit::raid_tick(srv, m, mtb, can),
        GP::Fox(f) => fox::tick(srv, m, f),
        GP::Bee(b) => bee::tick(srv, m, b),
        GP::Panda(x) => panda::tick(srv, m, x),
        GP::BearMelee(g) => {
            let before = if let G::Melee { attack, .. } = **g { attack } else { 0 };
            goals::goal_tick(srv, m, g);
            let after = if let G::Melee { attack, .. } = **g { attack } else { 0 };
            if let Some(t) = m.target.and_then(|t| srv.liv(t)) {
                // the goal's own copy is the one ticking: the adjusted cooldown goes back into it
                let mut a = after;
                bear::melee_after_into(m, &t, before, &mut a);
                if let G::Melee { attack, .. } = &mut **g { *attack = a; }
            }
        }
        _ => {}
    }
}
/// BegGoal.playerHoldingInteresting: a bone or the wolf's food in either hand.
fn holds_beg(srv: &Server, m: &Mob, pid: i32) -> bool {
    let Some(p) = srv.players.iter().find(|p| p.eid == pid) else { return false };
    [p.held_item(), &p.inv[45]].iter().any(|s| s.as_ref().map_or(false, |i| i.id == "bone" || is_food(m.kind, &i.id)))
}
fn set_interested(m: &mut Mob, b: bool) { if pv(m).interested != b { st(m).interested = b; m.dirty.own = true; } }
/// The kinds' extra avoid conditions (WolfAvoidEntityGoal: wild, the llama's strength roll; Ocelot / Cat / Rabbit's).
fn avoid_extra(srv: &mut Server, m: &mut Mob, w: PW, l: &Liv) -> bool {
    match (m.kind, w) {
        (Kind::Wolf, PW::Llama) => !is_tame(m) && srv.ents.get(l.id).map_or(0, |o| o.hb.as_ref().map_or(0, |h| h.strength)) >= m.rng.next_int_b(5),
        (Kind::Rabbit, _) => rabbit::variant(m) != rabbit::EVIL,
        // Fox: AVOID_PLAYERS (not sneaking), not trusted, not defending; wild wolves only
        (Kind::Fox, PW::Player) => !l.sneak && !fox::trusts(m, l.id) && !fox::flag(m, fox::DEFENDING),
        (Kind::Fox, PW::Wolf) => !srv.ents.get(l.id).map_or(false, is_tame) && !fox::flag(m, fox::DEFENDING),
        _ => true,
    }
}
/// ItemStack.hurtAndBreak on a hand slot (creative: none; Unbreaking is not drawn here).
pub fn hurt_hand(srv: &mut Server, pi: usize, slot: usize, n: u32) -> bool {
    if srv.players[pi].creative() { return false; }
    let max = srv.players[pi].inv[slot].as_ref().map_or(0, |i| srv.d.max_damage(&i.id));
    let Some(it) = srv.players[pi].inv[slot].as_mut() else { return false };
    if max == 0 || it.c.unbreakable { return false; }
    it.c.damage += n;
    if it.c.damage >= max { srv.players[pi].inv[slot] = None; return true; }
    false
}
/// Liv's box (players included).
pub fn liv_bb(l: &Liv) -> [f64; 6] { bb_of(l.pos, l.w, l.h) }
