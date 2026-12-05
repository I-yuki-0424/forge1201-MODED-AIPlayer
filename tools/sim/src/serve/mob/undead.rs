//! The zombie and skeleton families of vanilla 1.21.1 (unit U1, docs/proposed/fabric-engine/unit-U1.md):
//!   Zombie's subclasses: Husk (Zombie.finalizeSpawn and goals, no sun burning, hunger on a bare-handed hit, the water conversion to a
//!     zombie with level event 1041), Drowned (the water conversion target of zombies, populateDefaultEquipmentSlots' trident / fishing rod
//!     and the nautilus shell, no door breaking, the goals: DrownedGoToWaterGoal, DrownedTridentAttackGoal (RangedAttackGoal 40 / 10 with the
//!     ThrownTrident), DrownedAttackGoal (okTarget), DrownedGoToBeachGoal (MoveToBlockGoal 8 / 2), DrownedSwimUpGoal, RandomStrollGoal; the
//!     targets with okTarget; DrownedMoveControl and travel's swimming; checkDrownedSpawnRules and the IN_WATER placement), ZombieVillager
//!     (the random profession of its constructor, villager data / gossips / offers / xp carried both ways, curing with a golden apple under
//!     weakness: startConverting with strength, getConversionProgress' iron bars and beds, finishConversion into a villager with nausea and
//!     the ZOMBIE_VILLAGER_CURED reputation; removeWhenFarAway), ZombifiedPiglin (golden sword, no reinforcements, the attacking speed bonus,
//!     NeutralMob anger with the alert of the others every 4-6 s, setTarget's alert interval and lastHurtByPlayer,
//!     ResetUniversalAngerTargetGoal with alertOthersOfSameType, the spawn rule), the zombie's conversion clock (Zombie.tick:
//!     inWaterTime, startUnderWaterConversion, convertToZombieType = Mob.convertTo + handleAttributes + setCanBreakDoors),
//!     Zombie.killedEntity (a villager killed on normal or hard becomes a zombie villager), Zombie.finalizeSpawn for every subclass
//!     (supportsBreakDoorGoal, the subclasses' populateDefaultEquipmentSlots, randomizeReinforcementsChance), babies' dimensions.
//!   AbstractSkeleton's subclasses: Stray (slowness arrows, spawn under the sky), WitherSkeleton (stone sword, attack damage 4, wither on
//!     hit, burning arrows, the AbstractPiglin target), Bogged (poison arrows, attack intervals 50 / 70, shearing: the bogged/shear loot
//!     table), Skeleton.tick's powder-snow conversion into a stray (inPowderSnowTime 140, conversion 300, level event 1048).
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::attr::Op;
use super::blocks::Pt;
use super::goals::{self, reduced, Cond, Tgt, Want, G};
use super::villager::{Prof, Rep, VType, Vil};
use super::{spawn, Kind, Liv, Mob, Server};
use crate::json::J;

/// The family state a U1 mob carries beyond `Own`.
#[derive(Clone, Debug, Default)]
pub struct Und {
    /// ZombieVillager: its villager data, gossips, offers and xp (a Vil holds them), the conversion (time, starter).
    pub zv: Option<Box<Vil>>, pub zv_time: i32, pub zv_converting: bool, pub zv_starter: Option<i32>,
    /// Skeleton: inPowderSnowTime, the stray conversion (DATA_STRAY_CONVERSION_ID) and its clock.
    pub powder_time: i32, pub freeze: bool, pub freeze_time: i32,
    /// Bogged: DATA_SHEARED.
    pub sheared: bool,
    /// ZombifiedPiglin: ticksUntilNextAlert.
    pub alert: i32,
    /// Drowned: searchingForLand, the swimming flag (updateSwimming).
    pub land: bool, pub swimming: bool,
    /// Witch: usingTime, DATA_USING_ITEM; Raider.DATA_IS_CELEBRATING is never set.
    pub using_time: i32, pub drinking: bool,
}

/// The family's own goals (goals.rs `G::U1`).
#[derive(Clone, Debug)]
pub enum G1 {
    /// RangedAttackGoal (speed, attackIntervalMin, attackIntervalMax, attackRadius) with its target, seeTime and attackTime; `trident`:
    /// DrownedTridentAttackGoal (the trident in the main hand, the item in use).
    Ranged { speed: f64, min: i32, max: i32, radius: f32, target: Option<i32>, see: i32, attack: i32, trident: bool },
    /// DrownedAttackGoal: ZombieAttackGoal with okTarget.
    DrownedMelee(Box<G>),
    /// DrownedGoToWaterGoal.
    ToWater { want: [f64; 3] },
    /// DrownedGoToBeachGoal (MoveToBlockGoal: nextStartTick, tryTicks, maxStayTicks, blockPos).
    ToBeach { next: i32, try_ticks: i32, stay: i32, pos: [i32; 3] },
    /// DrownedSwimUpGoal.
    SwimUp { stuck: bool },
    /// RandomStrollGoal (interval 120, DefaultRandomPos 10 / 7).
    Stroll { want: [f64; 3] },
    /// NearestAttackableTargetGoal<Player> with Drowned.okTarget.
    DrownedTarget { t: Tgt, target: Option<i32> },
    /// ResetUniversalAngerTargetGoal with alertOthersOfSameType (ZombifiedPiglin).
    ResetAnger { ts: i32 },
}
impl G1 {
    pub fn flags(&self) -> u8 {
        match self {
            G1::Ranged { .. } => goals::MOVE | goals::LOOK, G1::DrownedMelee(_) => goals::MOVE | goals::LOOK, G1::ToWater { .. } | G1::Stroll { .. } => goals::MOVE,
            G1::ToBeach { .. } => goals::MOVE | goals::JUMP, G1::SwimUp { .. } => 0, G1::DrownedTarget { .. } => goals::TARGET, G1::ResetAnger { .. } => 0,
        }
    }
    pub fn every_tick(&self) -> bool { matches!(self, G1::Ranged { .. } | G1::DrownedMelee(_) | G1::ToBeach { .. }) }
}

/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { matches!(k.family(), super::Fam::Zombie | super::Fam::Skeleton | super::Fam::Witch) }
/// The type's class extends Zombie.
pub fn zombie_like(k: Kind) -> bool { matches!(k, Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin) }
/// The type's class extends AbstractSkeleton.
pub fn skeleton_like(k: Kind) -> bool { matches!(k, Kind::Skeleton | Kind::Stray | Kind::WitherSkeleton | Kind::Bogged) }
/// Zombie.isSunSensitive (Husk, ZombifiedPiglin: no; Drowned: yes) for the undead that burn in the sun (AbstractSkeleton: all).
pub fn sun_sensitive(k: Kind) -> bool { !matches!(k, Kind::Husk | Kind::ZombifiedPiglin | Kind::Zoglin) }    // Zoglin has no isSunBurnTick (unit DT8)
/// Zombie.supportsBreakDoorGoal (Drowned: no).
pub fn supports_doors(k: Kind) -> bool { k != Kind::Drowned }
/// HurtByTargetGoal.alertOthers: getEntitiesOfClass(the mob's class) takes the subclasses, less the classes the goal ignores (a zombie's
/// alert skips zombified piglins).
pub fn alert_class(me: Kind, other: Option<Kind>) -> bool {
    let Some(o) = other else { return false };
    if me == Kind::Zombie { return zombie_like(o) && o != Kind::ZombifiedPiglin; }
    o == me
}
/// HurtByTargetGoal's toIgnoreDamage classes: Drowned ignores drowned, Witch ignores raiders.
pub fn ignores_damage_from(me: Kind, from: Option<Kind>) -> bool {
    let Some(f) = from else { return false };
    match me { Kind::Drowned => f == Kind::Drowned, Kind::Dolphin => matches!(f, Kind::Guardian | Kind::ElderGuardian), Kind::Witch => f.illager() || matches!(f, Kind::Witch | Kind::Ravager), _ => false }
}
/// AbstractSkeleton.getHardAttackInterval / getAttackInterval (Bogged: 50 / 70).
pub fn bow_interval(k: Kind, difficulty: usize) -> i32 { match (k, difficulty == 3) { (Kind::Bogged, true) => 50, (Kind::Bogged, false) => 70, (_, true) => 20, _ => 40 } }
/// Mob.removeWhenFarAway of the family (ZombieVillager: not while converting or once it has traded).
pub fn remove_when_far(m: &Mob) -> bool {
    if m.kind != Kind::ZombieVillager { return true; }
    let u = m.und.as_deref();
    !u.map_or(false, |u| u.zv_converting) && u.and_then(|u| u.zv.as_ref()).map_or(0, |v| v.xp) == 0
}
/// Mob.setTarget's override of ZombifiedPiglin, called where a target goal sets the target: a first target samples the alert interval
/// (UniformInt 80..120 on its random); a player target counts as lastHurtByPlayer.
pub fn on_set_target(srv: &Server, m: &mut Mob, old: Option<i32>) {
    if m.kind != Kind::ZombifiedPiglin { return; }
    if old.is_none() && m.target.is_some() { let a = m.rng.next_int_between_inclusive(80, 120); if let Some(u) = m.und.as_mut() { u.alert = a; } }
    if let Some(t) = m.target { if srv.players.iter().any(|p| p.eid == t) { m.hurt_by_player = Some(t); m.hurt_by_player_time = m.tick_count; } }
}

/// Mob.registerGoals of the family (and the constructors' malus and state).
pub fn register(srv: &mut Server, m: &mut Mob) {
    m.und = Some(Box::default());
    let fol = m.a.follow.value();
    let tg = |see: bool| Tgt { must_see: see, unseen_memory: 60, ..Tgt::default() };
    let near = |want: Want, see: bool| G::Nearest { t: tg(see), want, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false };
    let hurt = |alert: bool| G::HurtBy { t: tg(true), ts: 0, alert };
    let look = |d: f32| G::LookAt { dist: d, prob: 0.02, at: None, time: 0 };
    let rl = || G::RandomLook { rx: 0.0, rz: 0.0, time: 0 };
    let melee = |zombie: bool, skeleton: bool, speed: f64| G::Melee { speed, unseen: false, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie, spider: false, skeleton };
    let stroll = |s: f64| G::Stroll { speed: s, interval: 120, prob: 0.001, want: [0.0; 3], force: false };
    // Drowned's two navigations (mob/water/swim.rs)
    if m.kind == Kind::Drowned { super::water::drowned_init(m); }
    let fol_w = m.a.follow.value();
    let (g, t) = (&mut m.goals, &mut m.targets);
    match m.kind {
        // Zombie.registerGoals + addBehaviourGoals (Husk and ZombieVillager inherit them)
        Kind::Husk | Kind::ZombieVillager => {
            g.add(4, G::TurtleEgg { next_start: 0 }); g.add(8, look(8.0)); g.add(8, rl());
            g.add(2, melee(true, false, 1.0)); g.add(6, super::illager::goals::zombie_village_goal()); g.add(7, stroll(1.0));
            t.add(1, hurt(true)); t.add(2, near(Want::Player, true)); t.add(3, near(Want::Villager, false)); t.add(3, near(Want::Golem, true));
            // the turtle target (Turtle.BABY_ON_LAND_SELECTOR): turtles are not modelled, the goal draws its interval and finds none
            t.add(5, near(Want::Turtle, true));
        }
        Kind::Drowned => {
            g.add(4, G::TurtleEgg { next_start: 0 }); g.add(8, look(8.0)); g.add(8, rl());
            g.add(1, G::U1(G1::ToWater { want: [0.0; 3] }));
            g.add(2, G::U1(G1::Ranged { speed: 1.0, min: 40, max: 40, radius: 10.0, target: None, see: 0, attack: -1, trident: true }));
            g.add(2, G::U1(G1::DrownedMelee(Box::new(melee(true, false, 1.0)))));
            g.add(5, G::U1(G1::ToBeach { next: 0, try_ticks: 0, stay: 0, pos: [0; 3] }));
            g.add(6, G::U1(G1::SwimUp { stuck: false }));
            g.add(7, G::U1(G1::Stroll { want: [0.0; 3] }));
            t.add(1, hurt(true));
            t.add(2, G::U1(G1::DrownedTarget { t: tg(true), target: None }));
            t.add(3, near(Want::Villager, false)); t.add(3, near(Want::Golem, true));
            // axolotls and turtles are not modelled: the goals draw their interval and find none
            t.add(3, near(Want::Turtle, true)); t.add(5, near(Want::Turtle, true));
            m.malus[Pt::Water as usize] = Some(0.0);
        }
        Kind::ZombifiedPiglin => {
            g.add(4, G::TurtleEgg { next_start: 0 }); g.add(8, look(8.0)); g.add(8, rl());
            g.add(2, melee(true, false, 1.0)); g.add(7, stroll(1.0));
            t.add(1, hurt(true)); t.add(2, near(Want::AngryPlayer, true)); t.add(3, G::U1(G1::ResetAnger { ts: 0 }));
            m.malus[Pt::Lava as usize] = Some(8.0);
        }
        // AbstractSkeleton.registerGoals (WitherSkeleton adds its AbstractPiglin target first: piglins are the nether unit's, none is found)
        Kind::Stray | Kind::WitherSkeleton | Kind::Bogged => {
            if m.kind == Kind::WitherSkeleton { t.add(3, near(Want::Turtle, true)); }
            g.add(2, G::RestrictSun); g.add(3, G::FleeSun { want: [0.0; 3] }); g.add(5, stroll(1.0)); g.add(6, look(8.0)); g.add(6, rl());
            t.add(1, hurt(false)); t.add(2, near(Want::Player, true)); t.add(3, near(Want::Golem, true)); t.add(3, near(Want::Turtle, true));
            g.add(4, melee(false, true, 1.2));
        }
        // Witch.registerGoals: NearestHealableRaiderTargetGoal never runs without a raid; NearestAttackableWitchTargetGoal's canAttack stays
        // true while that goal's cooldown is not above 0
        Kind::Witch => {
            // Raider.registerGoals (PatrollingMonster's first: mob/illager/)
            super::illager::raider_goals(g);
            g.add(1, G::Float);
            g.add(2, G::U1(G1::Ranged { speed: 1.0, min: 60, max: 60, radius: 10.0, target: None, see: 0, attack: -1, trident: false }));
            g.add(2, stroll(1.0)); g.add(3, look(8.0)); g.add(3, rl());
            t.add(1, hurt(false));
            // NearestHealableRaiderTargetGoal (2) and NearestAttackableWitchTargetGoal (3) (mob/illager/goals.rs)
            super::illager::goals::witch_targets(t, fol_w);
        }
        _ => {}
    }
    // ZombieVillager's constructor: a random profession (Registry.getRandom on its random)
    if m.kind == Kind::ZombieVillager {
        let k = m.rng.next_int_b(Prof::ALL.len() as i32) as usize;
        let mut v = Vil::new(VType::Plains); v.prof = Prof::ALL[k];
        if let Some(u) = m.und.as_mut() { u.zv = Some(Box::new(v)); }
    }
    let _ = srv;
}

impl Server {
    /// Zombie.finalizeSpawn (after Mob.finalizeSpawn's common part) for the subclasses, AbstractSkeleton's for stray / bogged / wither
    /// skeleton, Raider's for the witch.
    pub fn u1_finalize(&mut self, m: &mut Mob, reason: &str, group: &mut Option<spawn::Group>, special: f32) {
        if zombie_like(m.kind) {
            if m.kind == Kind::ZombieVillager { let b = self.ents.biomes.at(m.cell()).to_string(); if let Some(v) = m.und.as_mut().and_then(|u| u.zv.as_mut()) { v.ty = VType::by_biome(&b); } }
            m.can_pick_up = self.s.rt.random.next_float() < 0.55 * special;
            if group.is_none() { let b = self.s.rt.random.next_float() < 0.05; *group = Some(spawn::Group::Zombie { baby: b, jockey: true }); }
            if let Some(spawn::Group::Zombie { baby, jockey }) = *group {
                if baby {
                    self.set_baby(m, true);
                    // chicken jockeys: the draws (riding is not modelled)
                    if jockey { if (self.s.rt.random.next_float() as f64) < 0.05 {} else if (self.s.rt.random.next_float() as f64) < 0.05 {} }
                }
                let bd = supports_doors(m.kind) && self.s.rt.random.next_float() < special * 0.1;
                m.own.break_doors = bd;
                self.u1_populate(m, special);
                self.enchant_equipment(m, special);
            }
            self.u1_zombie_attributes(m, special);
            // Drowned.finalizeSpawn: the nautilus shell in the off hand, a guaranteed drop
            if m.kind == Kind::Drowned && m.equip[1].is_none() && self.s.rt.random.next_float() < 0.03 { m.equip[1] = Some(Item::new("nautilus_shell", 1)); m.drop_chance[1] = 2.0; m.dirty.equip = true; }
        } else if skeleton_like(m.kind) {
            if m.kind == Kind::WitherSkeleton { m.equip[0] = Some(Item::new("stone_sword", 1)); m.dirty.equip = true; goals::reassess_weapon(self, m); }
            else {
                self.populate_equipment(m, special);
                m.equip[0] = Some(Item::new("bow", 1)); m.dirty.equip = true;
                goals::reassess_weapon(self, m);
                self.enchant_equipment(m, special);
            }
            goals::reassess_weapon(self, m);
            m.can_pick_up = self.s.rt.random.next_float() < 0.55 * special;
            if m.kind == Kind::WitherSkeleton { m.a.damage.base = 4.0; goals::reassess_weapon(self, m); }
        } else if m.kind == Kind::Witch {
            // PatrollingMonster.finalizeSpawn: the patrol-leader roll (Witch.canBeLeader is false); Raider.setCanJoinRaid
            if !matches!(reason, "patrol" | "event" | "structure") { let _ = self.s.rt.random.next_float() < 0.06; }
        }
    }
    /// The subclasses' populateDefaultEquipmentSlots (Husk and ZombieVillager: Zombie's; Drowned: the trident or fishing rod roll only;
    /// ZombifiedPiglin: a golden sword).
    fn u1_populate(&mut self, m: &mut Mob, special: f32) {
        match m.kind {
            Kind::Drowned => {
                if (self.s.rt.random.next_float() as f64) > 0.9 {
                    let i = self.s.rt.random.next_int_b(16);
                    m.equip[0] = Some(Item::new(if i < 10 { "trident" } else { "fishing_rod" }, 1)); m.dirty.equip = true;
                }
            }
            Kind::ZombifiedPiglin => { m.equip[0] = Some(Item::new("golden_sword", 1)); m.dirty.equip = true; }
            _ => {
                self.populate_equipment(m, special);
                if self.s.rt.random.next_float() < if self.difficulty == 3 { 0.05 } else { 0.01 } {
                    let i = self.s.rt.random.next_int_b(3);
                    m.equip[0] = Some(Item::new(if i == 0 { "iron_sword" } else { "iron_shovel" }, 1)); m.dirty.equip = true;
                }
            }
        }
    }
    /// Zombie.handleAttributes with the subclasses' randomizeReinforcementsChance (ZombifiedPiglin: 0, no draw) and setCanBreakDoors.
    pub fn u1_zombie_attributes(&mut self, m: &mut Mob, special: f32) {
        if m.kind == Kind::ZombifiedPiglin { m.a.reinforce.base = 0.0; } else { m.a.reinforce.base = m.rng.next_double() * 0.1f32 as f64; }
        m.a.reinforce.touch();
        let v = m.rng.next_double() * 0.05f32 as f64;
        m.a.kb_res.set("random_spawn_bonus", Op::Add, v);
        let d = m.rng.next_double() * 1.5 * special as f64;
        if d > 1.0 { m.a.follow.set("zombie_random_spawn_bonus", Op::MulTotal, d); }
        if m.rng.next_float() < special * 0.05 {
            let v = m.rng.next_double() * 0.25 + 0.5; m.a.reinforce.set("leader_zombie_bonus", Op::Add, v);
            let v = m.rng.next_double() * 3.0 + 1.0; m.a.max_health.set("leader_zombie_bonus", Op::MulTotal, v);
            m.own.break_doors = supports_doors(m.kind);
        }
    }

    // ---- the ticks ----
    /// The types' tick before Mob.tick: Zombie.tick's conversion clock (zombies and husks convert), ZombieVillager.tick's curing,
    /// Skeleton.tick's powder snow. Whether the mob was replaced (it is gone then).
    pub fn u1_tick(&mut self, m: &mut Mob) -> bool {
        if !m.alive() { return false; }
        match m.kind {
            Kind::Zombie | Kind::Husk => {
                if m.own.converting {
                    m.own.conversion -= 1;
                    if m.own.conversion < 0 {
                        let to = if m.kind == Kind::Zombie { Kind::Drowned } else { Kind::Zombie };
                        self.convert_zombie_type(m, to);
                        self.level_event(if m.kind == Kind::Zombie { 1040 } else { 1041 }, m.cell(), 0);
                        return true;
                    }
                } else if m.eye_water { m.own.in_water_time += 1; if m.own.in_water_time >= 600 { m.own.conversion = 300; m.own.converting = true; m.dirty.own = true; } }
                else { m.own.in_water_time = -1; }
            }
            Kind::ZombieVillager => {
                if m.und.as_ref().map_or(false, |u| u.zv_converting) {
                    let i = self.zv_conversion_progress(m);
                    let done = m.und.as_mut().map_or(false, |u| { u.zv_time -= i; u.zv_time <= 0 });
                    if done { self.zv_finish(m); return true; }
                }
            }
            Kind::Skeleton => {
                if self.in_powder_snow(m) {
                    let u = m.und.get_or_insert_with(Box::default);
                    let mut done = false;
                    if u.freeze { u.freeze_time -= 1; done = u.freeze_time < 0; }
                    else { u.powder_time += 1; if u.powder_time >= 140 { u.freeze_time = 300; u.freeze = true; m.dirty.own = true; } }
                    if done { self.convert_to(m, Kind::Stray, true); self.level_event(1048, m.cell(), 0); return true; }
                } else {
                    let u = m.und.get_or_insert_with(Box::default);
                    u.powder_time = -1;
                    if u.freeze { u.freeze = false; m.dirty.own = true; }
                }
            }
            _ => {}
        }
        false
    }
    /// Entity.isInPowderSnow: a powder snow cell inside the box (PowderSnowBlock.entityInside of the last move).
    fn in_powder_snow(&self, m: &Mob) -> bool {
        let b = m.bb();
        for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
            if self.s.name(x, y, z) == "powder_snow" { return true; }
        } } }
        false
    }
    /// Mob.convertTo(type, keepEquipment): the new mob at the old one's position and angles, its baby flag, persistence, the equipment
    /// with its drop chances and canPickUpLoot when kept; added to the level, the old one discarded. The new mob's id.
    pub fn convert_to(&mut self, m: &mut Mob, kind: Kind, keep: bool) -> i32 {
        let mut n = self.new_mob(kind, m.pos, m.yaw);
        n.pitch = m.pitch; n.pitch_o = m.pitch;
        // setBaby: AgeableMob's is setAge(-24000)
        if kind == Kind::Villager { if m.baby { self.ageable_set_age(&mut n, -24000); } } else { self.set_baby(&mut n, m.baby); }
        n.persistent = m.persistent;
        if keep {
            n.can_pick_up = m.can_pick_up;
            for s in 0..6 { if let Some(it) = m.equip[s].take() { n.equip[s] = Some(it); n.drop_chance[s] = m.drop_chance[s]; n.dirty.equip = true; } }
            if skeleton_like(kind) { goals::reassess_weapon(self, &mut n); }
        }
        m.removed = true;
        self.add_mob(n)
    }
    /// Zombie.convertToZombieType: convertTo with the equipment, then the new zombie's handleAttributes and its door breaking.
    fn convert_zombie_type(&mut self, m: &mut Mob, kind: Kind) {
        let doors = m.own.break_doors;
        let id = self.convert_to(m, kind, true);
        let (_, special) = self.local_difficulty();
        let Some(&i) = self.ents.ix.get(&id) else { return };
        let Some(mut z) = self.ents.mobs[i].take() else { return };
        self.u1_zombie_attributes(&mut z, special);
        z.own.break_doors = supports_doors(kind) && doors;
        self.ents.mobs[i] = Some(z);
    }
    /// The family's aiStep before LivingEntity.aiStep (Witch.aiStep; Drowned.updateSwimming).
    pub fn u1_ai_step(&mut self, m: &mut Mob) {
        if m.kind == Kind::Witch { self.witch_ai_step(m); }
        if m.kind == Kind::Drowned {
            let swim = m.in_water && self.drowned_wants_to_swim(m);
            if let Some(u) = m.und.as_mut() { u.swimming = swim; }
            // Drowned.updateSwimming's navigation switch (mob/water/swim.rs)
            self.water_drowned_switch(m, swim);
        }
    }
    /// Drowned.wantsToSwim: searching for land, or the target is in water.
    fn drowned_wants_to_swim(&self, m: &Mob) -> bool {
        if m.und.as_ref().map_or(false, |u| u.land) { return true; }
        m.target.map_or(false, |t| self.ents.get(t).map_or_else(|| self.players.iter().find(|p| p.eid == t).map_or(false, |p| self.name_at([p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32]) == "water"), |o| o.in_water))
    }
    /// Drowned.travel: swimming in water (0.01 relative, x 0.9). True when it handled the travel.
    pub fn u1_travel(&mut self, m: &mut Mob, input: [f64; 3]) -> bool {
        if m.kind != Kind::Drowned || !(m.in_water && self.drowned_wants_to_swim(m)) { return false; }
        self.move_relative(m, 0.01, input);
        let v = m.vel; self.do_move(m, v);
        m.vel = [m.vel[0] * 0.9, m.vel[1] * 0.9, m.vel[2] * 0.9];
        true
    }
    /// ZombifiedPiglin.customServerAiStep: the attacking speed bonus while angry (not as a baby), updatePersistentAnger, maybeAlertOthers,
    /// and lastHurtByPlayerTime set to the tick count while angry.
    pub fn u1_custom_step(&mut self, m: &mut Mob) {
        if m.kind != Kind::ZombifiedPiglin { return; }
        let angry = m.own.anger_time > 0;
        if angry { if !m.baby && !m.a.speed.has("attacking") { m.a.speed.set("attacking", Op::Add, 0.05); } } else { m.a.speed.remove("attacking"); }
        self.update_persistent_anger(m, true);
        if m.target.is_some() { self.zp_maybe_alert(m); }
        if m.own.anger_time > 0 { m.hurt_by_player_time = m.tick_count; }
    }
    /// ZombifiedPiglin.maybeAlertOthers / alertOthers: every 4-6 s while it sees its target, the zombified piglins around (follow range,
    /// 10 up and down) without a target take it.
    fn zp_maybe_alert(&mut self, m: &mut Mob) {
        let Some(u) = m.und.as_mut() else { return };
        if u.alert > 0 { u.alert -= 1; return; }
        let Some(t) = m.target.and_then(|t| self.liv(t)) else { return };
        if self.sees(m, &t) {
            let d = m.a.follow.value();
            let b = [m.pos[0] - d, m.pos[1] - 10.0, m.pos[2] - d, m.pos[0] + 1.0 + d, m.pos[1] + 1.0 + 10.0, m.pos[2] + 1.0 + d];
            for l in self.entities_in(b, Some(m.id)) {
                if l.kind != Some(Kind::ZombifiedPiglin) { continue; }
                if let Some(o) = self.ents.get_mut(l.id) { if o.target.is_none() { let old = o.target; o.target = Some(t.id); let mut ob = o.clone(); on_set_target(self, &mut ob, old); if let Some(o) = self.ents.get_mut(l.id) { *o = ob; } } }
            }
        }
        let a = m.rng.next_int_between_inclusive(80, 120);
        if let Some(u) = m.und.as_mut() { u.alert = a; }
    }

    // ---- attacks ----
    /// After Mob.doHurtTarget's hit, before Zombie's fire: Zombie.killedEntity for a villager the hit killed (normal: half the time, hard:
    /// always) turns it into a zombie villager.
    pub fn u1_killed(&mut self, m: &mut Mob, t: &Liv) {
        if !zombie_like(m.kind) || t.kind != Some(Kind::Villager) { return; }
        if self.ents.get(t.id).map_or(true, |v| v.hp > 0.0 || v.removed) { return; }
        if !(self.difficulty == 2 || self.difficulty == 3) { return; }
        if self.difficulty != 3 && m.rng.next_bool() { return; }
        let Some(&i) = self.ents.ix.get(&t.id) else { return };
        let Some(mut v) = self.ents.mobs[i].take() else { return };
        let zid = self.convert_to(&mut v, Kind::ZombieVillager, false);
        let data = v.vil.clone();
        self.ents.mobs[i] = Some(v);
        let Some(&k) = self.ents.ix.get(&zid) else { return };
        let Some(mut z) = self.ents.mobs[k].take() else { return };
        let mut g = Some(spawn::Group::Zombie { baby: false, jockey: true });
        self.finalize_spawn(&mut z, "conversion", &mut g);
        if let (Some(d), Some(u)) = (data, z.und.as_mut()) {
            let mut nv = Vil::new(d.ty); nv.prof = d.prof; nv.level = d.level; nv.gossips = d.gossips.clone(); nv.offers = d.offers.clone(); nv.xp = d.xp;
            u.zv = Some(Box::new(nv));
        }
        z.dirty.own = true;
        self.ents.mobs[k] = Some(z);
        self.level_event(1026, m.cell(), 0);
    }
    /// The subclasses' doHurtTarget after Mob's and Zombie's: Husk's hunger (140 x the effective difficulty, bare-handed), WitherSkeleton's
    /// wither (200).
    pub fn u1_hurt_target(&mut self, m: &mut Mob, t: &Liv) {
        match m.kind {
            Kind::Husk if m.equip[0].is_none() => { let (f, _) = self.local_difficulty(); self.liv_effect(t.id, Inst::new(Eff::Hunger, 140 * f as i32, 0)); }
            Kind::WitherSkeleton => { self.liv_effect(t.id, Inst::new(Eff::Wither, 200, 0)); }
            _ => {}
        }
    }
    /// AbstractSkeleton.getArrow of the subclasses: Stray's slowness (600), Bogged's poison (100), WitherSkeleton's burning arrow (100 s).
    pub fn u1_arrow(&mut self, m: &Mob, a: &mut super::arrow::Arrow) {
        match m.kind {
            Kind::Stray => a.fx.push(Inst::new(Eff::Slowness, 600, 0)),
            Kind::Bogged => a.fx.push(Inst::new(Eff::Poison, 100, 0)),
            Kind::WitherSkeleton => a.fire = 2000,
            _ => {}
        }
    }
    /// Drowned.performRangedAttack: a ThrownTrident from the eyes - 0.1, shot at a third of the target's height (+ 0.2 x the distance) at 1.6
    /// with the difficulty's spread; the shoot sound's pitch on the drowned's random.
    pub fn drowned_throw(&mut self, m: &mut Mob, t: &Liv) {
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let pos = [m.pos[0], m.eye_y() - 0.1f32 as f64, m.pos[2]];
        let (d, e, g) = (t.pos[0] - m.pos[0], t.pos[1] + t.h as f64 * 0.3333333333333333 - pos[1], t.pos[2] - m.pos[2]);
        let h = (d * d + g * g).sqrt();
        let (v, yaw, pitch) = super::thrown::shoot(&mut rng, [d, e + h * 0.2f32 as f64, g], 1.6, (14 - self.difficulty as i32 * 4) as f32);
        let a = super::arrow::Arrow { id, pos, vel: v, yaw, pitch, yaw_o: yaw, pitch_o: pitch, owner: Some(m.id), left_owner: false, damage: 2.0, in_ground: false, last_state: None, life: 0, shake: 0,
            removed: false, rng, in_water: false, first: true, fire: 0, hit_ground_sent: false, fx: vec![], trident: true, dealt: false };
        self.ents.arrows.push(a);
        self.ents.order.push(super::Ent::Arrow(id));
        self.ents.ev.push(super::track::Ev::SpawnArrow(id));
        let _ = m.rng.next_float();
    }

    // ---- interactions ----
    /// Mob.interact of the family: ZombieVillager.mobInteract (a golden apple under weakness starts the cure), Bogged's shears. True when
    /// it was one of theirs.
    pub fn u1_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(kind) = self.ents.get(target).map(|m| m.kind) else { return false };
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let creative = self.players[pi].creative();
        let Some(&i) = self.ents.ix.get(&target) else { return false };
        match (kind, held.as_str()) {
            (Kind::ZombieVillager, "golden_apple") => {
                let Some(mut m) = self.ents.mobs[i].take() else { return false };
                if m.fx.has(Eff::Weakness) {
                    if !creative { if let Some(it) = self.players[pi].inv[slot].as_mut() { it.n -= 1; if it.n == 0 { self.players[pi].inv[slot] = None; } } }
                    let t = m.rng.next_int_b(2401) + 3600;
                    let eid = self.players[pi].eid;
                    self.zv_start(&mut m, Some(eid), t);
                }
                self.ents.mobs[i] = Some(m);
                self.sync(pi);
                true
            }
            (Kind::Bogged, "shears") => {
                let Some(mut m) = self.ents.mobs[i].take() else { return false };
                if !m.und.as_ref().map_or(false, |u| u.sheared) && m.alive() {
                    // Bogged.shear: the bogged/shear loot table at the head, then DATA_SHEARED
                    let d = self.d.clone();
                    let mut x = super::super::loot::Ctx::new(&d);
                    x.origin = m.pos;
                    x.this = Some(super::super::loot::EntInfo { ty: m.kind.name().into(), on_fire: m.on_fire(), mainhand: m.equip[0].clone() });
                    let mut level = std::mem::replace(&mut self.s.rt.random, crate::jrand::JRandom::new(0));
                    let stacks = super::super::loot::roll("shearing/bogged", &x, &mut self.saved.seqs, &mut level);
                    self.s.rt.random = level;
                    let h = m.h as f64;
                    for it in stacks { self.spawn_at_item(&m, it, h); }
                    if let Some(u) = m.und.as_mut() { u.sheared = true; }
                    m.dirty.own = true;
                    self.mech_sheared(pi, m.pos);
                    if !creative { self.wear_slot(pi, slot, 1); }
                }
                self.ents.mobs[i] = Some(m);
                self.sync(pi);
                true
            }
            _ => false,
        }
    }
    /// ItemStack.hurtAndBreak on a hand's stack (no Unbreaking roll here: the tests' shears are plain).
    fn wear_slot(&mut self, pi: usize, slot: usize, n: u32) {
        let max = self.players[pi].inv[slot].as_ref().map_or(0, |it| self.d.max_damage(&it.id));
        if let Some(it) = self.players[pi].inv[slot].as_mut() { if max > 0 { it.c.damage += n; if it.c.damage >= max { self.players[pi].inv[slot] = None; } } }
    }
    /// ZombieVillager.startConverting: the starter, the time, DATA_CONVERTING_ID, weakness off, strength on (amplifier min(difficulty - 1, 0)),
    /// entity event 16.
    pub fn zv_start(&mut self, m: &mut Mob, starter: Option<i32>, t: i32) {
        if let Some(u) = m.und.as_mut() { u.zv_starter = starter; u.zv_time = t; u.zv_converting = true; }
        m.dirty.own = true;
        self.mob_remove_effect(m, Eff::Weakness);
        let amp = (self.difficulty as i32 - 1).min(0);
        self.mob_add_effect(m, Inst::new(Eff::Strength, t, amp));
        self.ents.ev.push(super::track::Ev::Status(m.id, 16));
    }
    /// ZombieVillager.getConversionProgress: 1, and 1 in 100 a look at the 8-cube around (int-truncated corners) for iron bars and beds,
    /// each found (up to 14) adding 1 with chance 0.3.
    fn zv_conversion_progress(&mut self, m: &mut Mob) -> i32 {
        let mut i = 1;
        if m.rng.next_float() < 0.01 {
            let mut j = 0;
            let (x, y, z) = (m.pos[0] as i32, m.pos[1] as i32, m.pos[2] as i32);
            let mut k = x - 4;
            while k < x + 4 && j < 14 {
                let mut l = y - 4;
                while l < y + 4 && j < 14 {
                    let mut n = z - 4;
                    while n < z + 4 && j < 14 {
                        let b = self.s.name(k, l, n);
                        if b == "iron_bars" || b.ends_with("_bed") { if m.rng.next_float() < 0.3 { i += 1; } j += 1; }
                        n += 1;
                    }
                    l += 1;
                }
                k += 1;
            }
        }
        i
    }
    /// ZombieVillager.finishConversion: convertTo(VILLAGER) without the equipment (dropPreservedEquipment: the guaranteed drops fall), the
    /// villager data, gossips, offers and xp, finalizeSpawn(CONVERSION), refreshBrain, the cure's reputation for the starter, nausea 200,
    /// level event 1027.
    fn zv_finish(&mut self, m: &mut Mob) {
        for s in 0..6 { if m.equip[s].is_some() && m.drop_chance[s] > 1.0 { if let Some(it) = m.equip[s].take() { self.spawn_at_item(m, it, 0.0); } } }
        let data = m.und.as_ref().and_then(|u| u.zv.clone());
        let starter = m.und.as_ref().and_then(|u| u.zv_starter);
        let id = self.convert_to(m, Kind::Villager, false);
        let Some(&i) = self.ents.ix.get(&id) else { return };
        let Some(mut v) = self.ents.mobs[i].take() else { return };
        if let (Some(d), Some(vv)) = (data, v.vil.as_mut()) {
            vv.ty = d.ty; vv.set_prof(d.prof); vv.level = d.level; vv.gossips = d.gossips.clone(); vv.offers = d.offers.clone(); vv.xp = d.xp;
        }
        let mut g = None;
        self.finalize_spawn(&mut v, "conversion", &mut g);
        if let Some(mut br) = v.brain.take() { self.villager_refresh_brain(&mut v, &mut br); v.brain = Some(br); }
        if let Some(p) = starter { if self.players.iter().any(|q| q.eid == p) { self.reputation_event(Rep::ZombieVillagerCured, p, &mut v); } }
        self.mob_add_effect(&mut v, Inst::new(Eff::Nausea, 200, 0));
        v.dirty.own = true;
        self.ents.mobs[i] = Some(v);
        self.level_event(1027, m.cell(), 0);
    }

    // ---- what the clients see ----
    /// The family's synched data: Zombie (16 baby, 17 special type, 18 drowned conversion) and ZombieVillager (19 converting, 20 villager
    /// data); Skeleton (16 stray conversion), Bogged (16 sheared); Witch (16 celebrating, 17 using item).
    pub fn u1_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let u = m.und.as_deref();
        if zombie_like(m.kind) {
            if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); }
            if m.own.converting { out.push(e(18, "boolean", J::Bool(true))); }
            if m.kind == Kind::ZombieVillager {
                if u.map_or(false, |u| u.zv_converting) || !all { out.push(e(19, "boolean", J::Bool(u.map_or(false, |u| u.zv_converting)))); }
                if let Some(v) = u.and_then(|u| u.zv.as_ref()) { out.push(e(20, "villager_data", J::o(vec![("villagerType", J::n(v.ty as i64 as f64)), ("villagerProfession", J::n(v.prof as i64 as f64)), ("level", J::n(v.level as f64))]))); }
            }
        } else if m.kind == Kind::Bogged {
            let s = u.map_or(false, |u| u.sheared); if s || !all { out.push(e(16, "boolean", J::Bool(s))); }
        } else if m.kind == Kind::Skeleton {
            let f = u.map_or(false, |u| u.freeze); if f || !all { out.push(e(16, "boolean", J::Bool(f))); }
        } else if m.kind == Kind::Witch {
            let d = u.map_or(false, |u| u.drinking); if d || !all { out.push(e(17, "boolean", J::Bool(d))); }
        }
        out
    }
}

// ---- the family's goals (goals.rs dispatches G::U1 here) ----
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut G1) -> bool {
    match g {
        G1::Ranged { target, trident, .. } => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)).filter(|t| t.alive) else { return false };
            *target = Some(t.id);
            !*trident || m.equip[0].as_ref().map_or(false, |i| i.id == "trident")
        }
        G1::DrownedMelee(inner) => goals::goal_can_use(srv, m, inner) && drowned_ok(srv, m.target),
        G1::ToWater { want } => {
            if !srv.is_day() || m.in_water { return false; }
            let c = m.cell();
            for _ in 0..10 {
                let p = [c[0] + m.rng.next_int_b(20) - 10, c[1] + 2 - m.rng.next_int_b(8), c[2] + m.rng.next_int_b(20) - 10];
                if srv.s.name(p[0], p[1], p[2]) == "water" { *want = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5]; return true; }
            }
            false
        }
        G1::ToBeach { next, pos, .. } => {
            // MoveToBlockGoal.canUse first (its draws), then the drowned's conditions
            if *next > 0 { *next -= 1; return false; }
            *next = reduced(200 + m.rng.next_int_b(200));
            match find_beach(srv, m) { Some(p) => *pos = p, None => return false }
            !srv.is_day() && m.in_water && m.pos[1] >= (SEA - 3) as f64
        }
        G1::SwimUp { .. } => !srv.is_day() && m.in_water && m.pos[1] < (SEA - 2) as f64,
        G1::Stroll { want } => {
            if m.no_action >= 100 || m.rng.next_int_b(reduced(120)) != 0 { return false; }
            match goals::default_random_pos(srv, m, 10, 7) { Some(p) => { *want = p; true } None => false }
        }
        G1::DrownedTarget { target, .. } => {
            if m.rng.next_int_b(reduced(10)) != 0 { return false; }
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            let c = Cond::combat(m.a.follow.value());
            *target = srv.nearest_player_where(m, &c, eye, &|s: &Server, _m: &Mob, l: &Liv| drowned_ok(s, Some(l.id)));
            target.is_some()
        }
        G1::ResetAnger { ts } => srv.rule("universalAnger") && m.hurt_by.and_then(|h| srv.liv(h)).map_or(false, |l| l.player.is_some()) && m.hurt_by_ts > *ts,
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut G1) -> bool {
    match g {
        G1::Ranged { target, .. } => { let alive = target.and_then(|t| srv.liv(t)).map_or(false, |l| l.alive); can_use(srv, m, g) || alive && !m.nav.is_done() }
        G1::DrownedMelee(inner) => goals::goal_continue(srv, m, inner) && drowned_ok(srv, m.target),
        G1::ToWater { .. } | G1::Stroll { .. } => !m.nav.is_done(),
        G1::ToBeach { try_ticks, stay, pos, .. } => *try_ticks >= -*stay && *try_ticks <= 1200 && beach_ok(srv, *pos),
        G1::SwimUp { stuck } => { let s = *stuck; can_use(srv, m, g) && !s }
        G1::DrownedTarget { t, .. } => goals::target_continue(srv, m, t),
        G1::ResetAnger { .. } => can_use(srv, m, g),
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut G1) {
    match g {
        G1::Ranged { trident, .. } => { if *trident { set_aggressive(m, true); m.using = Some(72000); m.using_ticks = 0; m.dirty.living_flags = true; } }
        G1::DrownedMelee(inner) => goals::goal_start(srv, m, inner),
        G1::ToWater { want } | G1::Stroll { want } => { let w = *want; srv.move_to_pos(m, w, 1.0); }
        G1::ToBeach { try_ticks, stay, pos, .. } => {
            if let Some(u) = m.und.as_mut() { u.land = false; }
            let p = *pos;
            srv.move_to_pos(m, [p[0] as f64 + 0.5, (p[1] + 1) as f64, p[2] as f64 + 0.5], 1.0);
            *try_ticks = 0;
            let a = m.rng.next_int_b(1200) + 1200;
            *stay = m.rng.next_int_b(a) + 1200;
        }
        G1::SwimUp { stuck } => { if let Some(u) = m.und.as_mut() { u.land = true; } *stuck = false; }
        G1::DrownedTarget { t, target } => { let old = m.target; m.target = *target; on_set_target(srv, m, old); t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        G1::ResetAnger { ts } => {
            *ts = m.hurt_by_ts;
            m.forget_and_refresh_anger();
            // getNearbyMobsOfSameType: the follow range box (10 up and down), the others without a target
            let d = m.a.follow.value();
            let c = [m.pos[0].floor(), m.pos[1].floor(), m.pos[2].floor()];
            let b = [c[0] - d, c[1] - 10.0, c[2] - d, c[0] + 1.0 + d, c[1] + 11.0, c[2] + 1.0 + d];
            for l in srv.entities_in(b, Some(m.id)) {
                if l.kind != Some(m.kind) { continue; }
                if let Some(o) = srv.ents.get_mut(l.id) { if o.target.is_none() { o.forget_and_refresh_anger(); } }
            }
        }
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut G1) {
    match g {
        G1::Ranged { target, see, attack, trident, .. } => {
            *target = None; *see = 0; *attack = -1;
            if *trident { if m.using.is_some() { m.using = None; m.using_ticks = 0; m.dirty.living_flags = true; } set_aggressive(m, false); }
        }
        G1::DrownedMelee(inner) => goals::goal_stop(srv, m, inner),
        G1::ToWater { .. } | G1::Stroll { .. } => m.nav.stop(),
        G1::ToBeach { .. } => {}
        G1::SwimUp { .. } => { if let Some(u) = m.und.as_mut() { u.land = false; } }
        G1::DrownedTarget { t, .. } => { m.target = None; t.target_mob = None; }
        G1::ResetAnger { .. } => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut G1) {
    match g {
        // RangedAttackGoal.tick
        G1::Ranged { speed, min, max, radius, target, see, attack, trident } => {
            let Some(t) = target.and_then(|t| srv.liv(t)) else { return };
            let d = super::dist2(m.pos, t.pos);
            let bl = srv.sees(m, &t);
            if bl { *see += 1; } else { *see = 0; }
            if !(d > (*radius * *radius) as f64) && *see >= 5 { m.nav.stop(); } else { srv.move_to_entity(m, &t, *speed); }
            goals::set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 30.0, 30.0);
            *attack -= 1;
            if *attack == 0 {
                if !bl { return; }
                let f = d.sqrt() as f32 / *radius;
                let gg = f.clamp(0.1, 1.0);
                if *trident { srv.drowned_throw(m, &t); } else if m.kind == Kind::SnowGolem { srv.snow_golem_throw(m, &t); } else { srv.witch_throw(m, &t, gg); }
                *attack = (f * (*max - *min) as f32 + *min as f32).floor() as i32;
            } else if *attack < 0 {
                let x = d.sqrt() / *radius as f64;
                *attack = (*min as f64 + x * (*max - *min) as f64).floor() as i32;
            }
        }
        G1::DrownedMelee(inner) => goals::goal_tick(srv, m, inner),
        // MoveToBlockGoal.tick (acceptedDistance 1, a new path every 40 tries)
        G1::ToBeach { try_ticks, pos, .. } => {
            let p = [pos[0], pos[1] + 1, pos[2]];
            let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
            if !(super::dist2(c, m.pos) < 1.0) {
                *try_ticks += 1;
                if *try_ticks % 40 == 0 { srv.move_to_pos(m, [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], 1.0); }
            } else { *try_ticks -= 1; }
        }
        // DrownedSwimUpGoal.tick
        G1::SwimUp { stuck } => {
            if m.pos[1] < (SEA - 1) as f64 && (m.nav.is_done() || close_to_next(m)) {
                let to = [m.pos[0], (SEA - 1) as f64, m.pos[2]];
                match super::golem::default_random_pos_towards(srv, m, 4, 8, to, std::f32::consts::FRAC_PI_2 as f64) {
                    None => { *stuck = true; }
                    Some(v) => { srv.move_to_pos(m, v, 1.0); }
                }
            }
        }
        _ => {}
    }
}
/// The overworld's sea level.
pub const SEA: i32 = 63;
/// Drowned.closeToNextPos: the path's target within 2.
fn close_to_next(m: &Mob) -> bool {
    m.nav.path.as_ref().map_or(false, |p| { let t = p.target; super::dist2(m.pos, [t[0] as f64, t[1] as f64, t[2] as f64]) < 4.0 })
}
/// Drowned.okTarget: at night anything, by day only a target in water.
fn drowned_ok(srv: &Server, t: Option<i32>) -> bool {
    let Some(t) = t else { return false };
    if !srv.is_day() { return true; }
    if let Some(o) = srv.ents.get(t) { return o.in_water; }
    srv.players.iter().find(|p| p.eid == t).map_or(false, |p| srv.name_at([p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32]) == "water")
}
/// DrownedGoToBeachGoal.isValidTarget: two empty cells above a block one can stand on.
fn beach_ok(srv: &Server, p: [i32; 3]) -> bool {
    let empty = |q: [i32; 3]| srv.bf(q).air;
    empty([p[0], p[1] + 1, p[2]]) && empty([p[0], p[1] + 2, p[2]]) && srv.bf(p).solid
}
/// MoveToBlockGoal.findNearestBlock (search range 8, vertical 2, from the mob's cell: the vertical offsets 0, 1, -1, 2, -2 less one).
fn find_beach(srv: &Server, m: &Mob) -> Option<[i32; 3]> {
    let b = m.cell();
    let (i, j) = (8, 2);
    let mut k = 0;
    while k <= j {
        for l in 0..i {
            let mut mm = 0;
            while mm <= l {
                let mut n = if mm < l && mm > -l { l } else { 0 };
                while n <= l {
                    let p = [b[0] + mm, b[1] + k - 1, b[2] + n];
                    if beach_ok(srv, p) { return Some(p); }
                    n = if n > 0 { -n } else { 1 - n };
                }
                mm = if mm > 0 { -mm } else { 1 - mm };
            }
        }
        k = if k > 0 { -k } else { 1 - k };
    }
    None
}
/// Mob.setAggressive.
fn set_aggressive(m: &mut Mob, b: bool) { if m.aggressive != b { m.aggressive = b; m.dirty.mob_flags = true; } }
/// DrownedMoveControl.tick: swimming towards the wanted position (lerped speed, 0.005 sideways and 0.1 up per speed), rising after a
/// target above or while searching for land; out of water it sinks 0.008 off the ground and runs MoveControl. True when it handled the tick.
pub fn drowned_move_control(srv: &mut Server, m: &mut Mob) -> bool {
    if m.kind != Kind::Drowned { return false; }
    let swim = m.in_water && srv.drowned_wants_to_swim(m);
    if !swim { if !m.ground { m.vel[1] += -0.008; } return false; }
    let up = m.target.and_then(|t| srv.liv(t)).map_or(false, |t| t.pos[1] > m.pos[1]) || m.und.as_ref().map_or(false, |u| u.land);
    if up { m.vel[1] += 0.002; }
    if m.mv.op != 1 || m.nav.is_done() { m.speed = 0.0; return true; }
    let (d, mut e, f) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
    let g = (d * d + e * e + f * f).sqrt();
    e /= g;
    let h = (super::atan2(f, d) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0;
    let r = super::wrap(h - m.yaw).clamp(-90.0, 90.0);
    let mut y = m.yaw + r; if y < 0.0 { y += 360.0; } else if y > 360.0 { y -= 360.0; }
    m.yaw = y; m.body = y;
    let i = (m.mv.speed * m.a.speed.value()) as f32;
    let j = m.speed + 0.125 * (i - m.speed);
    m.speed = j;
    m.vel = [m.vel[0] + j as f64 * d * 0.005, m.vel[1] + j as f64 * e * 0.1, m.vel[2] + j as f64 * f * 0.005];
    true
}
/// SpawnPlacements of the family: Drowned IN_WATER (water here, no conductor above); the others ON_GROUND (spawn.rs). None: not ours.
pub fn placement(srv: &Server, kind: Kind, p: [i32; 3]) -> Option<bool> {
    if kind != Kind::Drowned { return None; }
    Some(srv.s.name(p[0], p[1], p[2]) == "water" && !srv.bf([p[0], p[1] + 1, p[2]]).conductor)
}
/// The spawn rules of the family's kinds (Drowned.checkDrownedSpawnRules, Husk.checkHuskSpawnRules, Stray.checkStraySpawnRules,
/// ZombifiedPiglin.checkZombifiedPiglinSpawnRules; the rest are Monster.checkMonsterSpawnRules in spawn.rs). None: not ours.
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], reason: &str) -> Option<bool> {
    let spawner = matches!(reason, "spawner" | "trial_spawner");
    match kind {
        Kind::Drowned => {
            if srv.s.name(p[0], p[1] - 1, p[2]) != "water" && !spawner { return Some(false); }
            let ignores_light = spawner;
            let bl = srv.difficulty != 0 && (ignores_light || spawn::dark_enough(srv, p)) && (spawner || srv.s.name(p[0], p[1], p[2]) == "water");
            if bl && spawner { return Some(true); }
            let biome = srv.ents.biomes.at(p).to_string();
            // BiomeTags.MORE_FREQUENT_DROWNED_SPAWNS: the rivers
            Some(if biome == "river" || biome == "frozen_river" { srv.s.rt.random.next_int_b(15) == 0 && bl } else { srv.s.rt.random.next_int_b(40) == 0 && p[1] < SEA - 5 && bl })
        }
        Kind::Husk | Kind::Stray => {
            let monster = monster_rules(srv, kind, p, reason);
            if !monster { return Some(false); }
            if spawner { return Some(true); }
            let mut q = p;
            if kind == Kind::Stray { loop { q[1] += 1; if srv.s.name(q[0], q[1], q[2]) != "powder_snow" { break; } } q[1] -= 1; }
            Some(crate::ticking::sky_light(&mut srv.s, q) >= 15)
        }
        Kind::ZombifiedPiglin => Some(srv.difficulty != 0 && srv.s.name(p[0], p[1] - 1, p[2]) != "nether_wart_block"),
        _ => None,
    }
}
/// Monster.checkMonsterSpawnRules (the zombie's: the same rule for these non fire-immune kinds).
fn monster_rules(srv: &mut Server, _kind: Kind, p: [i32; 3], reason: &str) -> bool { spawn::spawn_rules(srv, Kind::Zombie, p, reason) }
/// A zombie villager's villager data, gossips, offers and xp.
pub fn zv_data(m: &Mob) -> Option<&Vil> { m.und.as_ref().and_then(|u| u.zv.as_deref()) }
