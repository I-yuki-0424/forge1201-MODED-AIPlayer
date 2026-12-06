//! The illagers, raids and the village leftovers of vanilla 1.21.1 (unit U4, docs/proposed/fabric-engine/unit-U4.md):
//!   PatrollingMonster (patrol target, leader, patrolling; finalizeSpawn's 0.06 leader roll with the ominous banner (drop chance 2),
//!     removeWhenFarAway, LongDistancePatrolGoal), Raider (wave, raid, canJoinRaid, ticksOutsideRaid, IS_CELEBRATING; aiStep joining the
//!     raid at its position every 20 ticks, updateNoActionTime + 2, die: the leader and the hero, pickUpItem of the banner, the goals
//!     ObtainRaidLeaderBannerGoal, PathfindToRaidGoal, RaiderMoveThroughVillageGoal, RaiderCelebration, HoldGroundAttackGoal),
//!     AbstractIllager.canAttack (no baby villagers), Pillager (crossbow, RangedCrossbowAttackGoal with the charge state machine and
//!     CrossbowItem's 25-tick charge, the arrow of performCrossbowAttack at 1.6, IS_CHARGING_CROSSBOW, its 5-slot inventory taking white
//!     banners in a raid, applyRaidBuffs' roll), Vindicator (iron axe, Johnny's target goal, VindicatorBreakDoorGoal: BreakDoorGoal with 240
//!     ticks on normal / hard), SpellcasterIllager (spellCastingTickCount, DATA_SPELL_CASTING_ID, the casting and use-spell goals), Evoker
//!     (fangs, vex summoning, wololo, AvoidEntityGoal from players), Illusioner (bow, mirror (invisibility) and blindness spells), Vex
//!     (noPhysics flight, VexMoveControl, charge, random move, owner's target, limited life), Ravager (attack, stun and roar ticks, leaves,
//!     immobility, roar damage and knockback), the witch's raid goals, MoveThroughVillageGoal (zombies), SnowGolem, PatrolSpawner, the
//!     saved raids and raiders. Open (the wandering trader, the bell, villagers' raid reactions): docs/proposed/fabric-engine/unit-U4.md.
//! Files: mod.rs (state, registration, spawn, hooks), goals.rs (the goals), raid.rs (Raids, Raid, omens, the hero, saved data), spell.rs
//! (fangs, vexes, spells, snowballs, the ravager), snow.rs (the snow golem), patrol.rs (PatrolSpawner).
pub mod goals;
pub mod patrol;
pub mod raid;
pub mod snow;
pub mod spell;
#[cfg(test)]
mod tests;

use super::super::items::Item;
use super::goals::{reduced, Cond, Tgt, Want, G};
use super::{Fam, Kind, Liv, Mob, Server};
pub use goals::IG;
use crate::json::J;
use std::collections::{BTreeMap, HashMap};

/// The level's state of the family: Raids (the SavedData: nextAvailableID, tick, the raids by id), the raid omen positions of the players
/// (ServerPlayer.raidOmenPosition, by entity id), the fangs and snowballs, and what the tracker sends next (entity events, the banners
/// taken, the doors' break progress).
#[derive(Default)]
pub struct Store {
    pub raids: BTreeMap<i32, raid::Raid>, pub next_id: i32, pub tick: i64, pub ticked: i64,
    /// PatrolSpawner.nextTick.
    pub patrol_next: i32,
    pub omen_pos: HashMap<i32, [i32; 3]>,
    pub fangs: Vec<spell::Fangs>, pub snowballs: Vec<spell::Snowball>,
    pub statuses: Vec<(i32, i8)>, pub takes: Vec<(u32, i32, i32)>, pub break_progress: Vec<(i32, [i32; 3], i32)>,
}

/// AbstractVillager's kinds (the illagers' and the zombies' AbstractVillager targets).
pub const ABSTRACT_VILLAGER: &[Kind] = &[Kind::Villager, Kind::WanderingTrader];
/// The kinds that are Raider subclasses (EntityTypeTags.RAIDERS).
pub fn raider(k: Kind) -> bool { k.illager() || matches!(k, Kind::Ravager | Kind::Witch) }
/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { k.family() == Fam::Illager || k == Kind::SnowGolem }
/// The kinds that carry `Mob::ill` (the raiders with the witch, and the vex).
pub fn has_state(k: Kind) -> bool { raider(k) || matches!(k, Kind::Vex | Kind::SnowGolem) }
/// The state of a new mob of such a kind (before registerGoals).
pub fn init(m: &mut Mob) { if has_state(m.kind) { m.ill = Some(Box::new(Ill { can_attack: true, pumpkin: m.kind == Kind::SnowGolem, ..Ill::default() })); } }
/// The spellcasters (SpellcasterIllager).
pub fn caster(k: Kind) -> bool { matches!(k, Kind::Evoker | Kind::Illusioner) }

/// The family's state beyond `Own` (raiders, vexes, ravagers, snow golems, wandering traders).
#[derive(Clone, Debug, Default)]
pub struct Ill {
    // PatrollingMonster
    pub patrol_target: Option<[i32; 3]>, pub patrol_leader: bool, pub patrolling: bool,
    // Raider: the raid's id, wave, canJoinRaid, ticksOutsideRaid, IS_CELEBRATING
    pub raid: Option<i32>, pub wave: i32, pub can_join: bool, pub outside: i32, pub celebrating: bool,
    // Pillager: IS_CHARGING_CROSSBOW, the inventory (5 slots)
    pub charging: bool, pub inv: Vec<Item>,
    // Vindicator.isJohnny
    pub johnny: bool,
    // SpellcasterIllager: spellCastingTickCount, the current spell (IllagerSpell id); Evoker.wololoTarget
    pub spell_ticks: i32, pub spell: u8, pub wololo: Option<i32>,
    // Vex: owner, boundOrigin, limitedLifeTicks (None: no limited life), DATA_FLAGS_ID charging
    pub owner: Option<i32>, pub bound: Option<[i32; 3]>, pub life: Option<i32>, pub vex_charging: bool,
    /// Vex: Entity.isNoGravity (false until the end of its first tick: Vex.tick sets it after super.tick; unit DT10)
    pub no_grav: bool,
    // Ravager: attackTick, stunnedTick, roarTick
    pub attack_tick: i32, pub stun: i32, pub roar: i32,
    // SnowGolem.DATA_PUMPKIN_ID bit 16
    pub pumpkin: bool,
    // WanderingTrader: despawnDelay, wanderTarget, restrictTo (centre, radius)
    pub despawn: i32, pub wander: Option<[i32; 3]>, pub restrict: Option<([i32; 3], f32)>,
    // Witch: NearestHealableRaiderTargetGoal.cooldown, NearestAttackableWitchTargetGoal.canAttack
    pub heal_cd: i32, pub can_attack: bool,
}

/// Raid.getLeaderBannerInstance: a white banner with the ominous patterns, the hidden tooltip and the item name.
pub fn ominous_banner() -> Item {
    let mut it = Item::new("white_banner", 1);
    let layers = [("rhombus", "cyan"), ("stripe_bottom", "light_gray"), ("stripe_center", "gray"), ("border", "light_gray"), ("stripe_middle", "black"), ("half_horizontal", "light_gray"), ("circle", "light_gray"), ("border", "black")];
    let l: Vec<String> = layers.iter().map(|(p, c)| format!("{{color:\"{}\",pattern:\"minecraft:{}\"}}", c, p)).collect();
    it.c.extra.push(("banner_patterns".into(), format!("[{}]", l.join(","))));
    it.c.extra.push(("hide_additional_tooltip".into(), "{}".into()));
    it.c.extra.push(("item_name".into(), "'{\"color\":\"gold\",\"translate\":\"block.minecraft.ominous_banner\"}'".into()));
    it.c.extra.sort();
    it
}
pub fn is_ominous_banner(it: &Option<Item>) -> bool { it.as_ref().map_or(false, |i| i.same(&ominous_banner())) }
/// Raider.isCaptain: the ominous banner on the head and a patrol leader.
pub fn is_captain(m: &Mob) -> bool { m.ill.as_ref().map_or(false, |i| i.patrol_leader) && is_ominous_banner(&m.equip[5]) }

/// Mob.registerGoals of the family's kinds.
pub fn register(srv: &mut Server, m: &mut Mob) {
    let fol = m.a.follow.value();
    let tg = |see: bool, mem: i32| Tgt { must_see: see, unseen_memory: mem, ..Tgt::default() };
    let near = |want: Want, see: bool, mem: i32| G::Nearest { t: tg(see, mem), want, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false };
    let hurt = || G::HurtBy { t: tg(true, 60), ts: 0, alert: true };
    let look = |d: f32, p: f32| G::LookAt { dist: d, prob: p, at: None, time: 0 };
    let melee = |speed: f64, unseen: bool| G::Melee { speed, unseen, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false };
    let rstroll = |s: f64| G::Ill(IG::Stroll { speed: s, want: [0.0; 3] });
    let spell = |k: u8| G::Ill(IG::Spell { kind: k, warmup: 0, next: 0, last_target: None });
    let villagers = Want::Kinds(ABSTRACT_VILLAGER);
    let (g, t) = (&mut m.goals, &mut m.targets);
    if raider(m.kind) && m.kind != Kind::Witch { raider_goals(g); }
    match m.kind {
        Kind::Pillager => {
            g.add(0, G::Float); g.add(2, G::Ill(IG::HoldGround { r2: 100.0 }));
            g.add(3, G::Ill(IG::Crossbow { speed: 1.0, r2: 64.0, state: 0, see: 0, delay: 0, path_delay: 0 }));
            g.add(8, rstroll(0.6)); g.add(9, look(15.0, 1.0)); g.add(10, look(15.0, 0.02));
            t.add(1, hurt()); t.add(2, near(Want::Player, true, 60)); t.add(3, near(villagers, false, 60)); t.add(3, near(Want::Golem, true, 60));
        }
        Kind::Vindicator => {
            g.add(0, G::Float); g.add(1, G::Ill(IG::BreakDoor { door: [0; 3], dir: [0.0; 2], passed: false, time: 0, last: -1 }));
            // AbstractIllager.RaiderOpenDoorGoal: doors are never opened by the paths here (// UNIT doors: OpenDoorGoal)
            g.add(3, G::Ill(IG::HoldGround { r2: 100.0 })); g.add(4, melee(1.0, false));
            t.add(1, hurt()); t.add(2, near(Want::Player, true, 60)); t.add(3, near(villagers, true, 60)); t.add(3, near(Want::Golem, true, 60));
            t.add(4, G::Ill(IG::Johnny(Box::new(G::Nearest { t: tg(true, 60), want: Want::Kinds(&[]), interval: 0, cond: Cond::combat(fol), target: None, spider: false }))));
            g.add(8, rstroll(0.6)); g.add(9, look(3.0, 1.0)); g.add(10, look(8.0, 0.02));
        }
        Kind::Evoker => {
            g.add(0, G::Float); g.add(1, G::Ill(IG::Casting));
            g.add(2, G::Ill(IG::Avoid { dist: 8.0, walk: 0.6, sprint: 1.0, from: None, want: [0.0; 3] }));
            g.add(4, spell(1)); g.add(5, spell(2)); g.add(6, spell(3));
            g.add(8, rstroll(0.6)); g.add(9, look(3.0, 1.0)); g.add(10, look(8.0, 0.02));
            t.add(1, hurt()); t.add(2, near(Want::Player, true, 300)); t.add(3, near(villagers, false, 300)); t.add(3, near(Want::Golem, false, 60));
        }
        Kind::Illusioner => {
            g.add(0, G::Float); g.add(1, G::Ill(IG::Casting)); g.add(4, spell(4)); g.add(5, spell(5));
            g.add(6, G::Bow { speed: 0.5, interval: 20, radius_sqr: 225.0, attack: -1, see: 0, cw: false, back: false, strafe: -1 });
            g.add(8, rstroll(0.6)); g.add(9, look(3.0, 1.0)); g.add(10, look(8.0, 0.02));
            t.add(1, hurt()); t.add(2, near(Want::Player, true, 300)); t.add(3, near(villagers, false, 300)); t.add(3, near(Want::Golem, false, 300));
        }
        Kind::Ravager => {
            g.add(0, G::Float); g.add(4, melee(1.0, true));
            g.add(5, G::Stroll { speed: 0.4, interval: 120, prob: 0.001, want: [0.0; 3], force: false }); g.add(6, look(6.0, 0.02)); g.add(10, look(8.0, 0.02));
            t.add(2, hurt()); t.add(3, near(Want::Player, true, 60)); t.add(4, near(villagers, true, 60)); t.add(4, near(Want::Golem, true, 60));
            m.malus[super::blocks::Pt::Leaves as usize] = Some(0.0);
        }
        Kind::Vex => {
            g.add(0, G::Float); g.add(4, G::Ill(IG::VexCharge)); g.add(8, G::Ill(IG::VexRandom)); g.add(9, look(3.0, 1.0)); g.add(10, look(8.0, 0.02));
            t.add(1, hurt()); t.add(2, G::Ill(IG::CopyOwnerTarget { t: tg(false, 60) })); t.add(3, near(Want::Player, true, 60));
        }
        // SnowGolem.registerGoals: RangedAttackGoal(1.25, 20, 10), WaterAvoidingRandomStrollGoal(1.0, 1.0000001E-5), LookAtPlayerGoal(6),
        // RandomLookAroundGoal, NearestAttackableTargetGoal<Mob>(10, true, false, Enemy)
        Kind::SnowGolem => {
            g.add(1, G::U1(super::undead::G1::Ranged { speed: 1.25, min: 20, max: 20, radius: 10.0, target: None, see: 0, attack: -1, trident: false }));
            g.add(2, G::Stroll { speed: 1.0, interval: 120, prob: 1.0000001E-5, want: [0.0; 3], force: false }); g.add(3, look(6.0, 0.02)); g.add(4, G::RandomLook { rx: 0.0, rz: 0.0, time: 0 });
            t.add(1, G::Nearest { t: tg(true, 60), want: Want::Monster, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false });
        }
        _ => {}
    }
    let _ = srv;
}
/// PatrollingMonster.registerGoals + Raider.registerGoals: the goals every raider starts its list with.
pub fn raider_goals(g: &mut super::goals::Sel) {
    g.add(4, G::Ill(IG::LongPatrol { cooldown: -1 }));
    g.add(1, G::Ill(IG::ObtainBanner));
    g.add(3, G::Ill(IG::ToRaid { recruit: 0 }));
    g.add(4, G::Ill(IG::RaidVillage { poi: [0; 3], visited: vec![], stuck: false }));
    g.add(5, G::Ill(IG::Celebrate));
}
/// HurtByTargetGoal(this, Raider.class): raiders ignore damage from raiders (the witch's own is undead.rs).
pub fn ignores_damage_from(me: Kind, from: Option<Kind>) -> bool { (raider(me) || me == Kind::Vex) && me != Kind::Witch && from.map_or(false, raider) }
/// AbstractIllager.canAttack: never a baby AbstractVillager.
pub fn can_attack(m: &Mob, t: &Liv) -> bool { !(m.kind.illager() && t.baby && t.kind.map_or(false, |k| ABSTRACT_VILLAGER.contains(&k))) }
/// The experience of the kinds with their own xpReward (Evoker 10, Vex 3, Ravager 20, the golem and the trader 0).
pub fn xp_reward(k: Kind) -> Option<i32> { match k { Kind::Evoker => Some(10), Kind::Vex => Some(3), Kind::Ravager => Some(20), Kind::SnowGolem | Kind::WanderingTrader => Some(0), _ => None } }
/// Raider.updateNoActionTime (+2 always) and the vex's light value 1.0 (Monster's +2 then always).
pub fn idles_fast(k: Kind) -> bool { raider(k) || k == Kind::Vex }
/// Ravager.isImmobile.
pub fn immobile(m: &Mob) -> bool { m.ill.as_ref().map_or(false, |i| m.kind == Kind::Ravager && (i.attack_tick > 0 || i.stun > 0 || i.roar > 0)) }
/// PatrollingMonster / Raider / WanderingTrader removeWhenFarAway at the distance `d` (squared) to the nearest player.
pub fn remove_when_far(m: &Mob, d: f64) -> bool {
    let Some(i) = m.ill.as_ref() else { return true };
    if m.kind == Kind::WanderingTrader || m.kind == Kind::SnowGolem { return false; }
    if !raider(m.kind) { return true; }
    if i.raid.is_some() { return false; }
    !i.patrolling || d > 16384.0
}
/// Raider.requiresCustomPersistence: in a raid.
pub fn custom_persistence(m: &Mob) -> bool { m.ill.as_ref().map_or(false, |i| i.raid.is_some()) }

impl Server {
    /// The family's finalizeSpawn before Mob.finalizeSpawn's common part: Pillager's crossbow and its enchantment rolls, Illusioner's bow,
    /// Vex's iron sword (drop chance 0) and rolls, then Raider (canJoinRaid) and PatrollingMonster (the leader roll, the banner, patrolling).
    pub fn ill_finalize_pre(&mut self, m: &mut Mob, reason: &str) {
        let (_, special) = self.local_difficulty();
        match m.kind {
            Kind::Pillager => {
                m.equip[0] = Some(Item::new("crossbow", 1)); m.dirty.equip = true;
                // populateDefaultEquipmentEnchantments: enchantSpawnedWeapon (Mob's 0.25 roll, Pillager's 1 in 300), then the armour slots
                self.enchant_spawned(m, 0, 0.25, special);
                let r = &mut self.s.rt.random;
                if r.next_int_b(300) == 0 { if let Some(it) = m.equip[0].as_mut().filter(|i| i.id == "crossbow") { super::enchant::enchant_from_provider(it, "pillager_spawn_crossbow", special, r); } }
                for s in [2usize, 3, 4, 5] { self.enchant_spawned(m, s, 0.5, special); }
            }
            Kind::Illusioner => { m.equip[0] = Some(Item::new("bow", 1)); m.dirty.equip = true; }
            Kind::Vex => { m.equip[0] = Some(Item::new("iron_sword", 1)); m.drop_chance[0] = 0.0; m.dirty.equip = true; self.enchant_equipment(m, special); }
            _ => {}
        }
        if !raider(m.kind) { return; }
        let witch_natural = m.kind == Kind::Witch && reason == "natural";
        let leader = !matches!(reason, "patrol" | "event" | "structure") && self.s.rt.random.next_float() < 0.06 && can_be_leader(m.kind);
        let Some(i) = m.ill.as_mut() else { return };
        i.can_join = !witch_natural;
        if leader { i.patrol_leader = true; }
        if i.patrol_leader { m.equip[5] = Some(ominous_banner()); m.drop_chance[5] = 2.0; m.dirty.equip = true; }
        if reason == "patrol" { i.patrolling = true; }
    }
    /// The family's finalizeSpawn after Mob's common part: Vindicator's iron axe (not in a raid) and its enchantment rolls; the snow golem
    /// and the wandering trader have none.
    pub fn ill_finalize_post(&mut self, m: &mut Mob) {
        if m.kind != Kind::Vindicator { return; }
        let (_, special) = self.local_difficulty();
        if m.ill.as_ref().map_or(true, |i| i.raid.is_none()) { m.equip[0] = Some(Item::new("iron_axe", 1)); m.dirty.equip = true; }
        self.enchant_equipment(m, special);
    }
    /// Raider.aiStep before Monster.aiStep: a raider that may join one looks for the raid at its position every 20 game ticks; in a raid
    /// a player or golem target keeps it from idling. The witch's heal cooldown (Witch.aiStep) too.
    pub fn ill_ai_step_pre(&mut self, m: &mut Mob) {
        if !m.alive() || !raider(m.kind) { return; }
        if m.kind == Kind::Witch { if let Some(i) = m.ill.as_mut() { i.heal_cd -= 1; i.can_attack = i.heal_cd <= 0; } }
        let Some((can, raid)) = m.ill.as_ref().map(|i| (i.can_join, i.raid)) else { return };
        if !can { return; }
        match raid {
            None => if self.game_time() % 20 == 0 {
                if let Some(rid) = self.raid_at(m.cell()) { if self.can_join_raid(m, rid) { let w = self.ents.ill.raids.get(&rid).map_or(0, |r| r.groups_spawned); self.join_raid(rid, w, m, None, true); } }
            },
            Some(_) => {
                let t = m.target.and_then(|t| self.liv(t));
                if t.map_or(false, |t| t.player.is_some() || t.kind == Some(Kind::IronGolem)) { m.no_action = 0; }
            }
        }
    }
    /// The kinds' aiStep after LivingEntity.aiStep: Ravager's (speed, leaves, roar, attack and stun clocks).
    pub fn ill_ai_step_post(&mut self, m: &mut Mob) {
        if m.kind == Kind::Ravager { self.ravager_ai_step(m); }
        if m.kind == Kind::SnowGolem { self.snow_golem_water(m); self.snow_golem_ai_step(m); }
    }
    /// customServerAiStep: SpellcasterIllager's spellCastingTickCount (Vindicator's setCanOpenDoors has no effect: // UNIT doors).
    pub fn ill_custom_step(&mut self, m: &mut Mob) {
        if caster(m.kind) { if let Some(i) = m.ill.as_mut() { if i.spell_ticks > 0 { i.spell_ticks -= 1; } } }
    }
    /// The kinds' tick after Mob.tick: Vex's limited life (starve damage 1 every 20 ticks once it ran out).
    pub fn ill_tick_end(&mut self, m: &mut Mob) {
        if m.kind == Kind::Vex { if let Some(i) = m.ill.as_mut() { i.no_grav = true; } }
        if m.kind == Kind::Vex && m.alive() {
            let run_out = match m.ill.as_mut().and_then(|i| i.life.as_mut()) { Some(l) => { *l -= 1; if *l <= 0 { *l = 20; true } else { false } } None => false };
            if run_out { self.mob_hurt(m, 1.0, super::Src::env("starve")); }
        }
    }
    /// Raider.die: the raid loses the wave's leader, the killer player becomes a hero, the raider leaves the raid.
    pub fn ill_die(&mut self, m: &mut Mob, src: &super::Src) {
        let Some(rid) = m.ill.as_ref().and_then(|i| i.raid) else { return };
        let (wave, leader) = m.ill.as_ref().map_or((0, false), |i| (i.wave, i.patrol_leader));
        let hero = src.attacker.filter(|a| self.players.iter().any(|p| p.eid == *a));
        if let Some(r) = self.ents.ill.raids.get_mut(&rid) {
            if leader { r.leaders.remove(&wave); }
            if let Some(h) = hero { if !r.heroes.contains(&h) { r.heroes.push(h); } }
        }
        self.remove_from_raid(rid, m, false);
    }
    /// Raider.hurt: an active raid's boss bar follows the raiders' health.
    pub fn ill_hurt(&mut self, m: &Mob) {
        if let Some(rid) = m.ill.as_ref().and_then(|i| i.raid) { if self.ents.ill.raids.get(&rid).map_or(false, |r| r.active) { self.raid_bossbar_health(rid, Some((m.id, m.hp))); } }
    }
    /// Ravager.doHurtTarget's attackTick and event 4 before Mob.doHurtTarget.
    pub fn ill_hurt_target(&mut self, m: &mut Mob) {
        if m.kind == Kind::Ravager { if let Some(i) = m.ill.as_mut() { i.attack_tick = 10; } self.ents.ev.push(super::track::Ev::Status(m.id, 4)); }
    }
    /// The family's entity data (Raider.IS_CELEBRATING 16, Pillager.IS_CHARGING_CROSSBOW 17, SpellcasterIllager.DATA_SPELL_CASTING_ID 17,
    /// Vex.DATA_FLAGS_ID 16, SnowGolem.DATA_PUMPKIN_ID 16 (default 16), WanderingTrader: AgeableMob 16 and the unhappy counter 17).
    pub fn ill_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let Some(i) = m.ill.as_ref() else { return out };
        // the witch's own data change (drinking) leaves IS_CELEBRATING out
        if raider(m.kind) && (i.celebrating || !all && m.kind != Kind::Witch) { out.push(e(16, "boolean", J::Bool(i.celebrating))); }
        match m.kind {
            Kind::Pillager => if !all || i.charging { out.push(e(17, "boolean", J::Bool(i.charging))); },
            Kind::Evoker | Kind::Illusioner => if !all || i.spell != 0 { out.push(e(17, "byte", J::n(i.spell as f64))); },
            Kind::Vex => if !all || i.vex_charging { out.push(e(16, "byte", J::n(i.vex_charging as i64 as f64))); },
            Kind::SnowGolem => if !all || !i.pumpkin { out.push(e(16, "byte", J::n(if i.pumpkin { 16.0 } else { 0.0 }))); },
            Kind::WanderingTrader => if !all { out.push(e(16, "boolean", J::Bool(m.baby))); out.push(e(17, "int", J::n(0.0))); },
            _ => {}
        }
        out
    }
}
/// PatrollingMonster.canBeLeader (Ravager and Witch: no).
pub fn can_be_leader(k: Kind) -> bool { !matches!(k, Kind::Ravager | Kind::Witch) }
/// PatrollingMonster.findPatrolTarget: the position + (-500 + nextInt(1000), 0, -500 + nextInt(1000)).
pub fn find_patrol_target(m: &mut Mob) {
    let c = m.cell();
    let (x, z) = (-500 + m.rng.next_int_b(1000), -500 + m.rng.next_int_b(1000));
    if let Some(i) = m.ill.as_mut() { i.patrol_target = Some([c[0] + x, c[1], c[2] + z]); i.patrolling = true; }
}
/// The MOTION_BLOCKING_NO_LEAVES heightmap: the cell above the highest that blocks motion or holds a fluid and is no leaves.
pub fn motion_blocking_no_leaves(srv: &Server, x: i32, z: i32) -> i32 {
    let mut y = crate::tile::MINY + crate::tile::HEIGHT - 1;
    while y >= crate::tile::MINY {
        let b = srv.bf([x, y, z]);
        if (b.solid || b.fluid != 0) && !srv.s.name(x, y, z).ends_with("_leaves") { return y + 1; }
        y -= 1;
    }
    crate::tile::MINY
}
