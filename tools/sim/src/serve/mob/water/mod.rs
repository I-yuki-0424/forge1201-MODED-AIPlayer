//! The water family of vanilla 1.21.1 (unit U6, docs/proposed/fabric-engine/unit-U6.md):
//!   WaterAnimal: the WATER malus 0, handleAirSupply in baseTick (drowning out of water), isPushedByFluid false, getAmbientSoundInterval 120,
//!     getBaseExperienceReward 1 + nextInt(3), checkSurfaceWaterAnimalSpawnRules; checkSpawnObstruction (entities only, liquid allowed).
//!   AbstractFish: FROM_BUCKET, the goals (PanicGoal 1.25, AvoidEntityGoal<Player> 8 / 1.6 / 1.4, FishSwimGoal), FishMoveControl, travel in water
//!     (0.01 relative, x 0.9, sinking without a target), aiStep's flop on land, Bucketable (pickup with a water bucket, the bucket's entity data,
//!     MobBucketItem's release), removeWhenFarAway / requiresCustomPersistence.
//!   AbstractSchoolingFish: leader / schoolSize, FollowFlockLeaderGoal, tick's lonely recount, finalizeSpawn's SchoolSpawnGroupData; Cod,
//!     Salmon (school of 5), TropicalFish (packed variants: COMMON_VARIANTS 9 in 10, else a random pattern and two colours, isMaxGroupSizeReached
//!     for the lone ones, BucketVariantTag), Pufferfish (PUFF_STATE with the inflate / deflate counters, PufferfishPuffGoal, the sizes,
//!     poison on touching mobs and players).
//!   Squid / GlowSquid: the seed reset to the id, tentacle phase movement, SquidRandomMovementGoal, SquidFleeGoal (with vanilla's unused
//!     normalize), travel by velocity only, ink on hurt (the 30 particles' draws), GlowSquid's dark ticks and checkGlowSquidSpawnRules.
//!   Guardian / ElderGuardian: GuardianAttackGoal (attackTime from -10, the laser target DATA_ID_ATTACK_TARGET, entity event 21, indirect magic
//!     1 / +2 hard / +2 elder, then doHurtTarget), the spikes (DATA_ID_MOVING from GuardianMoveControl; thorns 2 to a direct living attacker
//!     while retracted), GuardianAttackSelector, travel, aiStep's flop, the walk target, checkGuardianSpawnRules with canSeeSkyFromBelowWater;
//!     ElderGuardian: persistent, stroll interval 400, attack duration 60, every 1200 ticks Mining Fatigue III (6000) to survival players
//!     within 50, restrictTo its position 16 and MoveTowardsRestrictionGoal.
//!   Dolphin: air 4800 (no WaterAnimal air rule), moistness 2400 and drying out, BreathAirGoal, TryFindWaterGoal, DolphinSwimToTreasureGoal
//!     (no structure search here: // UNIT structures, so it gives up and forgets the fish), DolphinSwimWithPlayerGoal (Dolphin's Grace),
//!     RandomSwimmingGoal, DolphinJumpGoal, MeleeAttackGoal, AvoidEntityGoal<Guardian>, HurtByTargetGoal(Guardian) with alertOthers,
//!     SmoothSwimmingMoveControl / LookControl, travel, the flop on land, mobInteract with a fish.
//! Movement in water (navigation, node evaluator, controls) and the drowned's navigation switch: swim.rs.
//! Not here (// UNIT): Axolotl, Turtle, Frog, Tadpole (brains and amphibious navigation), the dolphin's PlayWithItemsGoal and FollowBoatGoal.
pub mod swim;
#[cfg(test)]
mod tests;

use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::blocks::Pt;
use super::goals::{self, reduced, Cond, Tgt, G};
use super::path::Path;
use super::{Kind, Liv, Mob, Server, Src};
use crate::jrand::{mth_cos, mth_sin, JRandom};
use crate::json::J;

/// Which navigation a mob uses (Drowned switches).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NavK { #[default] Water, Ground }

/// The family state a water mob carries.
#[derive(Clone, Debug, Default)]
pub struct Wat {
    pub navk: NavK, pub alt: Option<Box<super::path::Nav>>,
    /// AbstractFish.FROM_BUCKET.
    pub from_bucket: bool,
    /// AbstractSchoolingFish: leader, schoolSize; TropicalFish: the packed variant, isSchool.
    pub leader: Option<i32>, pub school: i32, pub variant: i32, pub lone: bool,
    /// Pufferfish: PUFF_STATE, inflateCounter, deflateTimer.
    pub puff: i32, pub inflate: i32, pub deflate: i32,
    /// Squid: tentacleMovement, tentacleSpeed, tentacleAngle, speed, rotateSpeed, the movement vector, the body rotations; GlowSquid's dark ticks.
    pub tent: f32, pub tent_speed: f32, pub tent_angle: f32, pub sq_speed: f32, pub rot_speed: f32, pub tv: [f32; 3], pub xbody: f32, pub zbody: f32, pub dark: i32,
    /// Guardian: DATA_ID_MOVING, DATA_ID_ATTACK_TARGET (0 none); Mob.restrictCenter / restrictRadius.
    pub moving: bool, pub attack_target: i32, pub restrict: Option<([i32; 3], i32)>,
    /// Dolphin: TREASURE_POS, GOT_FISH, MOISTNESS_LEVEL.
    pub treasure: [i32; 3], pub got_fish: bool, pub moist: i32,
    /// The air supply when the tick began (WaterAnimal.baseTick reads it before super.baseTick).
    pub air0: i32,
}

/// What an AvoidEntityGoal avoids.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Av { Player, Guardian }
/// How a stroll goal picks its position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SwimPos { Fish, Swimming, Stroll }

/// The family's goals (goals.rs `G::Water`).
#[derive(Clone, Debug)]
pub enum GW {
    Panic { speed: f64, pos: [f64; 3] },
    Avoid { who: Av, dist: f32, walk: f64, sprint: f64, to_avoid: Option<i32>, path: Option<Path> },
    /// RandomStrollGoal and its kinds (FishSwimGoal, RandomSwimmingGoal; Guardian's RandomStrollGoal): speed, interval, the wanted position, forceTrigger.
    Swim { speed: f64, interval: i32, want: [f64; 3], force: bool, how: SwimPos },
    Flock { recalc: i32, next_start: i32 },
    Puff,
    SquidMove, SquidFlee { ticks: i32 },
    GuardianAttack { time: i32 },
    Restrict { want: [f64; 3] },
    /// LookAtPlayerGoal(Guardian.class, 12, 0.01).
    LookAtGuardian { at: Option<i32>, time: i32 },
    /// NearestAttackableTargetGoal<LivingEntity> with GuardianAttackSelector.
    GuardianTarget { t: Tgt, target: Option<i32> },
    BreathAir, FindWater, Treasure { stuck: bool }, SwimWithPlayer { player: Option<i32> }, Jump { breached: bool },
}
impl GW {
    pub fn flags(&self) -> u8 {
        use goals::{JUMP, LOOK, MOVE};
        match self {
            GW::Panic { .. } | GW::Avoid { .. } => MOVE,
            GW::Swim { how, .. } => if *how == SwimPos::Stroll { MOVE | LOOK } else { MOVE },
            GW::Flock { .. } | GW::Puff | GW::SquidMove | GW::SquidFlee { .. } | GW::FindWater => 0,
            GW::GuardianAttack { .. } | GW::Restrict { .. } | GW::BreathAir | GW::Treasure { .. } | GW::SwimWithPlayer { .. } => MOVE | LOOK,
            GW::LookAtGuardian { .. } => LOOK, GW::GuardianTarget { .. } => goals::TARGET, GW::Jump { .. } => MOVE | JUMP,
        }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GW::SquidFlee { .. } | GW::GuardianAttack { .. }) }
}

/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { matches!(k, Kind::Guardian | Kind::ElderGuardian | Kind::Squid | Kind::GlowSquid | Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish | Kind::Dolphin | Kind::Tadpole) }
/// AbstractFish's kinds (Tadpole too: unit U8 adds its brain, controls and bucket in mob/amphib/).
pub fn fish(k: Kind) -> bool { matches!(k, Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish | Kind::Tadpole) }
pub fn schooling(k: Kind) -> bool { matches!(k, Kind::Cod | Kind::Salmon | Kind::TropicalFish) }
pub fn squid(k: Kind) -> bool { matches!(k, Kind::Squid | Kind::GlowSquid) }
pub fn guardian(k: Kind) -> bool { matches!(k, Kind::Guardian | Kind::ElderGuardian) }
/// The type's class extends WaterAnimal.
pub fn water_animal(k: Kind) -> bool { fish(k) || squid(k) || k == Kind::Dolphin }
/// EntityTypeTags.NOT_SCARY_FOR_PUFFERFISH.
pub fn not_scary(k: Kind) -> bool { matches!(k, Kind::Turtle | Kind::Guardian | Kind::ElderGuardian | Kind::Cod | Kind::Pufferfish | Kind::Salmon | Kind::TropicalFish | Kind::Dolphin | Kind::Squid | Kind::GlowSquid | Kind::Tadpole) }
/// ItemTags.FISHES.
pub fn is_fish_item(id: &str) -> bool { matches!(id, "cod" | "cooked_cod" | "salmon" | "cooked_salmon" | "pufferfish" | "tropical_fish") }
/// Bucketable.getBucketItemStack.
pub fn bucket_item(k: Kind) -> Option<&'static str> { match k { Kind::Cod => Some("cod_bucket"), Kind::Salmon => Some("salmon_bucket"), Kind::Pufferfish => Some("pufferfish_bucket"), Kind::TropicalFish => Some("tropical_fish_bucket"), _ => None } }
/// MobBucketItem's type.
pub fn bucket_kind(id: &str) -> Option<Kind> { [Kind::Cod, Kind::Salmon, Kind::Pufferfish, Kind::TropicalFish].into_iter().find(|k| bucket_item(*k) == Some(id)) }
/// Mob.getMaxSpawnClusterSize (AbstractFish 8, AbstractSchoolingFish its school size: Salmon 5) and the other families'.
pub fn max_spawn_cluster(k: Kind) -> i32 { match k { Kind::Salmon => 5, Kind::Cod | Kind::Pufferfish | Kind::TropicalFish => 8, _ => super::horse::max_spawn_cluster(k) } }
/// AbstractSchoolingFish.getMaxSchoolSize.
fn max_school(k: Kind) -> i32 { if k == Kind::Salmon { 5 } else { 8 } }
/// Mob.isMaxGroupSizeReached (TropicalFish: the lone variants).
pub fn max_group_reached(m: &Mob) -> bool { m.kind == Kind::TropicalFish && m.wat.as_ref().map_or(false, |w| w.lone) }
/// Mob.getAmbientSoundInterval: WaterAnimal 120, Guardian 160.
pub fn ambient_interval(k: Kind) -> Option<i32> { if water_animal(k) { Some(120) } else if guardian(k) { Some(160) } else { None } }
/// Entity.getMovementEmission EVENTS (no swim sound draws): squids and guardians.
pub fn events_only(k: Kind) -> bool { squid(k) || guardian(k) }
/// Entity.isPushedByFluid (WaterAnimal: false).
pub fn pushed_by_fluid(k: Kind) -> bool { !water_animal(k) && !matches!(k, Kind::Turtle | Kind::Axolotl | Kind::Frog) }
/// AbstractFish.removeWhenFarAway: not from a bucket.
pub fn remove_when_far(m: &Mob) -> bool { !(fish(m.kind) && (m.kind == Kind::Tadpole || m.wat.as_ref().map_or(false, |w| w.from_bucket))) }
/// AbstractFish.requiresCustomPersistence: from a bucket.
pub fn custom_persistence(m: &Mob) -> bool { fish(m.kind) && (m.kind == Kind::Tadpole || m.wat.as_ref().map_or(false, |w| w.from_bucket)) }
/// Pufferfish.getScale by puff state.
pub fn puff_scale(i: i32) -> f32 { match i { 0 => 0.5, 1 => 0.7, _ => 1.0 } }
/// TropicalFish.Pattern packed ids (base | index << 8) in declaration order: kob .. spotty (small), flopper .. clayfish (large).
pub const PATTERNS: [i32; 12] = [0, 256, 512, 768, 1024, 1280, 1, 257, 513, 769, 1025, 1281];
/// TropicalFish.COMMON_VARIANTS as (pattern index, base colour, pattern colour) with DyeColor ids.
pub const COMMON: [(usize, i32, i32); 22] = [(7, 1, 7), (6, 7, 7), (6, 7, 11), (11, 0, 7), (1, 11, 7), (0, 1, 0), (5, 6, 3), (9, 10, 4), (11, 0, 14), (5, 0, 4), (8, 0, 7),
    (11, 0, 1), (3, 9, 6), (4, 5, 3), (10, 14, 0), (2, 7, 14), (9, 14, 0), (6, 0, 4), (0, 14, 0), (1, 7, 0), (3, 9, 4), (6, 4, 4)];
/// TropicalFish.packVariant.
pub fn pack_variant(pattern: usize, c1: i32, c2: i32) -> i32 { PATTERNS[pattern] & 65535 | (c1 & 255) << 16 | (c2 & 255) << 24 }

fn st(m: &mut Mob) -> &mut Wat { m.wat.get_or_insert_with(Box::default) }
fn wv(m: &Mob) -> Wat { m.wat.as_deref().cloned().unwrap_or_default() }
pub fn set_moving(m: &mut Mob, b: bool) { if wv(m).moving != b { st(m).moving = b; m.dirty.own = true; } }
fn set_attack_target(m: &mut Mob, id: i32) { if wv(m).attack_target != id { st(m).attack_target = id; m.dirty.own = true; } }
/// Mob.hasRestriction && the centre is within (radius + i) + 1 of the mob (GoalUtils.mobRestricted).
pub fn restricted(m: &Mob, i: i32) -> bool {
    m.wat.as_ref().and_then(|w| w.restrict).map_or(false, |(c, r)| { let d = [c[0] as f64 + 0.5 - m.pos[0], c[1] as f64 + 0.5 - m.pos[1], c[2] as f64 + 0.5 - m.pos[2]]; let e = (r + i) as f64 + 1.0; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < e * e })
}
/// Mob.isWithinRestriction(pos).
pub fn within_restriction(m: &Mob, p: [i32; 3]) -> bool {
    match m.wat.as_ref().and_then(|w| w.restrict) { None => true, Some((c, r)) => { let d = [(c[0] - p[0]) as f64, (c[1] - p[1]) as f64, (c[2] - p[2]) as f64]; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < (r * r) as f64 } }
}
/// Pufferfish.refreshDimensions after a puff state change (EntityDimensions.scale of 0.7 x 0.7, eye 0.455).
fn set_puff(m: &mut Mob, i: i32) {
    st(m).puff = i; m.dirty.own = true;
    let (w, h, eye) = m.kind.dims(); let s = puff_scale(i);
    m.w = w * s; m.h = h * s; m.eye = eye * s;
}
/// FollowFlockLeaderGoal.nextStartTick.
fn next_start_tick(m: &mut Mob) -> i32 { reduced(200 + m.rng.next_int_b(200) % 20) }

/// The constructors and registerGoals of the family's kinds.
pub fn register(srv: &mut Server, m: &mut Mob) {
    m.wat = Some(Box::new(Wat { school: 1, moist: 2400, ..Wat::default() }));
    let g = &mut m.goals;
    let swim = |speed: f64, interval: i32, how: SwimPos| G::Water(GW::Swim { speed, interval, want: [0.0; 3], force: false, how });
    match m.kind {
        k if fish(k) => {
            g.add(0, G::Water(GW::Panic { speed: 1.25, pos: [0.0; 3] }));
            g.add(2, G::Water(GW::Avoid { who: Av::Player, dist: 8.0, walk: 1.6, sprint: 1.4, to_avoid: None, path: None }));
            g.add(4, swim(1.0, 40, SwimPos::Fish));
            if schooling(k) { let n = next_start_tick(m); m.goals.add(5, G::Water(GW::Flock { recalc: 0, next_start: n })); }
            if k == Kind::Pufferfish { m.goals.add(1, G::Water(GW::Puff)); set_puff(m, 0); m.dirty.own = false; }
        }
        k if squid(k) => {
            g.add(0, G::Water(GW::SquidMove)); g.add(1, G::Water(GW::SquidFlee { ticks: 0 }));
            // Squid's constructor: random.setSeed(id), then tentacleSpeed
            m.rng = JRandom::new(m.id as i64);
            let f = m.rng.next_float();
            st(m).tent_speed = 1.0 / (f + 1.0) * 0.2;
        }
        k if guardian(k) => {
            let fol = m.a.follow.value();
            g.add(4, G::Water(GW::GuardianAttack { time: 0 }));
            g.add(5, G::Water(GW::Restrict { want: [0.0; 3] }));
            g.add(7, swim(1.0, if k == Kind::ElderGuardian { 400 } else { 80 }, SwimPos::Stroll));
            g.add(8, G::LookAt { dist: 8.0, prob: 0.02, at: None, time: 0 });
            g.add(8, G::Water(GW::LookAtGuardian { at: None, time: 0 }));
            g.add(9, G::RandomLook { rx: 0.0, rz: 0.0, time: 0 });
            m.targets.add(1, G::Water(GW::GuardianTarget { t: Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() }, target: None }));
            let _ = fol;
            // Guardian's constructor: clientSideTailAnimation = random.nextFloat()
            let _ = m.rng.next_float();
            if k == Kind::ElderGuardian { m.persistent = true; }
        }
        Kind::Dolphin => {
            g.add(0, G::Water(GW::BreathAir)); g.add(0, G::Water(GW::FindWater)); g.add(1, G::Water(GW::Treasure { stuck: false }));
            g.add(2, G::Water(GW::SwimWithPlayer { player: None })); g.add(4, swim(1.0, 10, SwimPos::Swimming)); g.add(4, G::RandomLook { rx: 0.0, rz: 0.0, time: 0 });
            g.add(5, G::LookAt { dist: 6.0, prob: 0.02, at: None, time: 0 }); g.add(5, G::Water(GW::Jump { breached: false }));
            g.add(6, G::Melee { speed: 1.2f32 as f64, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false });
            // UNIT items: PlayWithItemsGoal (8) needs the item entities' pickup delay and water state; UNIT boats: FollowBoatGoal (8)
            g.add(9, G::Water(GW::Avoid { who: Av::Guardian, dist: 8.0, walk: 1.0, sprint: 1.0, to_avoid: None, path: None }));
            m.targets.add(1, G::HurtBy { t: Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() }, ts: 0, alert: true });
            m.air = 4800; m.can_pick_up = true;
        }
        _ => {}
    }
    if water_animal(m.kind) || guardian(m.kind) { m.malus[Pt::Water as usize] = Some(0.0); }
    // Tadpole: its brain and controls (mob/amphib/frog.rs)
    if m.kind == Kind::Tadpole { super::amphib::frog::tadpole_init(srv, m); }
}

// ---- the goals ----
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GW) -> bool {
    match g {
        GW::Panic { pos, .. } => {
            let recent = srv.game_time() - m.last_damage_stamp <= 40;
            if !m.last_damage.filter(|_| recent).map_or(false, |t| Src::env(t).panic()) { return false; }
            if m.on_fire() { if let Some(p) = look_for_water(srv, m) { *pos = [p[0] as f64, p[1] as f64, p[2] as f64]; return true; } }
            match srv.water_random_pos(m, 5, 4, None) { Some(p) => { *pos = p; true } None => false }
        }
        GW::Avoid { who, dist, to_avoid, path, .. } => {
            let d = *dist as f64;
            let b = m.bb();
            let area = [b[0] - d, b[1] - 3.0, b[2] - d, b[3] + d, b[4] + 3.0, b[5] + d];
            let c = Cond { los: true, ..Cond::combat(d) };
            let w = *who;
            let mut best: Option<(f64, Liv)> = None;
            for l in srv.entities_in(area, Some(m.id)) {
                let ok = match w { Av::Player => l.player.is_some(), Av::Guardian => l.kind.map_or(false, guardian) };
                if !ok || !l.alive || l.spectator { continue; }
                if !srv.cond_test(m, &c, &l) { continue; }
                let e = d2(l.pos, m.pos);
                if best.as_ref().map_or(true, |b| e < b.0) { best = Some((e, l)); }
            }
            let Some((_, l)) = best else { return false };
            *to_avoid = Some(l.id);
            let v = [m.pos[0] - l.pos[0], m.pos[1] - l.pos[1], m.pos[2] - l.pos[2]];
            let Some(p) = srv.water_random_pos(m, 16, 7, Some((v, std::f32::consts::FRAC_PI_2 as f64))) else { return false };
            if d2(l.pos, p) < d2(l.pos, m.pos) { return false; }
            *path = srv.create_path(m, [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32], 0);
            path.is_some()
        }
        GW::Swim { interval, want, force, how, .. } => {
            if *how == SwimPos::Fish && !can_random_swim(srv, m) { return false; }
            if !*force {
                if m.no_action >= 100 { return false; }
                if m.rng.next_int_b(reduced(*interval)) != 0 { return false; }
            }
            let p = match how { SwimPos::Stroll => srv.water_random_pos(m, 10, 7, None), _ => srv.random_swimmable_pos(m, 10, 7) };
            match p { Some(p) => { *want = p; *force = false; true } None => false }
        }
        GW::Flock { next_start, .. } => {
            let w = wv(m);
            if w.school > 1 { return false; }
            if is_follower(srv, m) { return true; }
            if *next_start > 0 { *next_start -= 1; return false; }
            *next_start = next_start_tick(m);
            srv.flock_gather(m);
            is_follower(srv, m)
        }
        GW::Puff => puff_scared(srv, m),
        GW::SquidMove => true,
        GW::SquidFlee { .. } => squid_flee_ok(srv, m),
        GW::GuardianAttack { .. } => m.target.and_then(|t| srv.liv(t)).map_or(false, |t| t.alive),
        GW::Restrict { want } => {
            let c = m.cell();
            if within_restriction(m, c) { return false; }
            let Some((rc, _)) = wv(m).restrict else { return false };
            let v = [rc[0] as f64 + 0.5 - m.pos[0], rc[1] as f64 - m.pos[1], rc[2] as f64 + 0.5 - m.pos[2]];
            match srv.water_random_pos(m, 16, 7, Some((v, std::f32::consts::FRAC_PI_2 as f64))) { Some(p) => { *want = p; true } None => false }
        }
        GW::LookAtGuardian { at, .. } => {
            if m.rng.next_float() >= 0.01 { return false; }
            let b = m.bb();
            let area = [b[0] - 12.0, b[1] - 3.0, b[2] - 12.0, b[3] + 12.0, b[4] + 3.0, b[5] + 12.0];
            let c = Cond::non_combat(12.0);
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            let mut best: Option<(f64, i32)> = None;
            for l in srv.entities_in(area, Some(m.id)) {
                if !l.kind.map_or(false, guardian) || !srv.cond_test(m, &c, &l) { continue; }
                let e = d2(l.pos, eye);
                if best.map_or(true, |b| e < b.0) { best = Some((e, l.id)); }
            }
            *at = best.map(|b| b.1);
            at.is_some()
        }
        GW::GuardianTarget { target, .. } => {
            if m.rng.next_int_b(reduced(10)) != 0 { return false; }
            let f = m.a.follow.value();
            let b = m.bb();
            let area = [b[0] - f, b[1] - 4.0, b[2] - f, b[3] + f, b[4] + 4.0, b[5] + f];
            let c = Cond::combat(f);
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            let mut best: Option<(f64, i32)> = None;
            for l in srv.entities_in(area, Some(m.id)) {
                let sel = (l.player.is_some() || l.kind.map_or(false, |k| squid(k) || k == Kind::Axolotl)) && d2(l.pos, m.pos) > 9.0;
                if !sel || !srv.cond_test(m, &c, &l) { continue; }
                let e = d2(l.pos, eye);
                if best.map_or(true, |b| e < b.0) { best = Some((e, l.id)); }
            }
            *target = best.map(|b| b.1);
            target.is_some()
        }
        GW::BreathAir => m.air < 140,
        GW::FindWater => m.ground && srv.bf(m.cell()).fluid != 1,
        GW::Treasure { .. } => { let w = wv(m); w.got_fish && m.air >= 100 }
        GW::SwimWithPlayer { player } => {
            let c = Cond { los: false, ..Cond::non_combat(10.0) };
            *player = srv.nearest_player(m, &c, m.pos);
            match *player { Some(p) => srv.players.iter().find(|q| q.eid == p).map_or(false, |q| q.swim) && m.target != Some(p), None => false }
        }
        GW::Jump { .. } => {
            if m.rng.next_int_b(reduced(10)) != 0 { return false; }
            let (i, j) = motion_dir(m.yaw);
            let b = m.cell();
            for k in [0, 1, 4, 5, 6, 7] {
                let p = [b[0] + i * k, b[1], b[2] + j * k];
                let water = srv.bf(p).fluid == 1 && !blocks_motion(srv, p);
                let surface = srv.bf([p[0], p[1] + 1, p[2]]).air && srv.bf([p[0], p[1] + 2, p[2]]).air;
                if !water || !surface { return false; }
            }
            true
        }
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GW) -> bool {
    match g {
        GW::Panic { .. } | GW::Avoid { .. } | GW::Swim { .. } | GW::Restrict { .. } => !m.nav.is_done(),
        GW::Flock { .. } => is_follower(srv, m) && wv(m).leader.and_then(|l| srv.liv(l)).map_or(false, |l| d2(l.pos, m.pos) <= 121.0),
        GW::Puff => puff_scared(srv, m),
        GW::SquidMove => true,
        GW::SquidFlee { .. } => squid_flee_ok(srv, m),
        GW::GuardianAttack { .. } => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)).filter(|t| t.alive) else { return false };
            m.kind == Kind::ElderGuardian || d2(m.pos, t.pos) > 9.0
        }
        GW::LookAtGuardian { at, time } => at.and_then(|a| srv.liv(a)).map_or(false, |l| l.alive && !(d2(m.pos, l.pos) > 144.0)) && *time > 0,
        GW::GuardianTarget { t, .. } => goals::target_continue(srv, m, t),
        GW::BreathAir => m.air < 140,
        GW::FindWater => m.ground && srv.bf(m.cell()).fluid != 1,
        GW::Treasure { stuck } => { let w = wv(m); !treasure_close(m, &w) && !*stuck && m.air >= 100 }
        GW::SwimWithPlayer { player } => player.and_then(|p| srv.players.iter().find(|q| q.eid == p)).map_or(false, |q| q.swim && d2(q.pos, m.pos) < 256.0),
        GW::Jump { .. } => {
            let d = m.vel[1];
            (!(d * d < 0.03f32 as f64) || m.pitch == 0.0 || !(m.pitch.abs() < 10.0) || !m.in_water) && !m.ground
        }
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GW) {
    match g {
        GW::Panic { speed, pos } => { let (w, sp) = (*pos, *speed); srv.move_to_pos(m, w, sp); }
        GW::Avoid { path, walk, .. } => { let p = path.clone(); srv.move_to_path(m, p, *walk); }
        GW::Swim { want, speed, .. } => { let (w, sp) = (*want, *speed); srv.move_to_pos(m, w, sp); }
        GW::Restrict { want } => { let w = *want; srv.move_to_pos(m, w, 1.0); }
        GW::Flock { recalc, .. } => *recalc = 0,
        GW::Puff => { st(m).inflate = 1; st(m).deflate = 0; }
        GW::SquidFlee { ticks } => *ticks = 0,
        GW::GuardianAttack { time } => {
            *time = -10;
            m.nav.stop();
            if let Some(t) = m.target.and_then(|t| srv.liv(t)) { goals::set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 90.0, 90.0); }
            m.impulse = true;
        }
        GW::LookAtGuardian { time, .. } => *time = reduced(40 + m.rng.next_int_b(40)),
        GW::GuardianTarget { t, target } => { m.target = *target; t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        GW::BreathAir => srv.dolphin_find_air(m),
        GW::FindWater => {
            let (x0, y0, z0) = ((m.pos[0] - 2.0).floor() as i32, (m.pos[1] - 2.0).floor() as i32, (m.pos[2] - 2.0).floor() as i32);
            let (x1, y1, z1) = ((m.pos[0] + 2.0).floor() as i32, m.pos[1].floor() as i32, (m.pos[2] + 2.0).floor() as i32);
            'o: for z in z0..=z1 { for y in y0..=y1 { for x in x0..=x1 {
                if srv.bf([x, y, z]).fluid == 1 { goals::set_wanted(m, [x as f64, y as f64, z as f64], 1.0); break 'o; }
            } } }
        }
        GW::Treasure { stuck } => {
            *stuck = false;
            m.nav.stop();
            // UNIT structures: ServerLevel.findNearestMapStructure(StructureTags.DOLPHIN_LOCATED, 50): no structure search here
            *stuck = true;
        }
        GW::SwimWithPlayer { player } => { if let Some(pi) = player.and_then(|p| srv.players.iter().position(|q| q.eid == p)) { srv.player_add_effect(pi, Inst::new(Eff::DolphinsGrace, 100, 0)); } }
        GW::Jump { .. } => {
            let (i, j) = motion_dir(m.yaw);
            m.vel = [m.vel[0] + i as f64 * 0.6, m.vel[1] + 0.7, m.vel[2] + j as f64 * 0.6];
            m.nav.stop();
        }
        _ => {}
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GW) {
    match g {
        GW::Avoid { to_avoid, .. } => *to_avoid = None,
        GW::Swim { .. } => m.nav.stop(),
        GW::Flock { .. } => srv.stop_following(m),
        GW::Puff => st(m).inflate = 0,
        GW::GuardianAttack { .. } => { set_attack_target(m, 0); m.target = None; trigger_stroll(m); }
        GW::LookAtGuardian { at, .. } => *at = None,
        GW::GuardianTarget { t, .. } => { m.target = None; t.target_mob = None; }
        GW::Treasure { stuck } => { let w = wv(m); if treasure_close(m, &w) || *stuck { st(m).got_fish = false; m.dirty.own = true; } }
        GW::SwimWithPlayer { player } => { *player = None; m.nav.stop(); }
        GW::Jump { .. } => m.pitch = 0.0,
        _ => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GW) {
    match g {
        GW::Avoid { to_avoid, walk, sprint, .. } => {
            let near = to_avoid.and_then(|a| srv.liv(a)).map_or(false, |l| d2(m.pos, l.pos) < 49.0);
            m.nav.speed = if near { *sprint } else { *walk };
        }
        GW::Flock { recalc, .. } => {
            *recalc -= 1;
            if *recalc <= 0 {
                *recalc = reduced(10);
                if is_follower(srv, m) { if let Some(l) = wv(m).leader.and_then(|l| srv.liv(l)) { srv.move_to_entity(m, &l, 1.0); } }
            }
        }
        GW::SquidMove => {
            let w = wv(m);
            if m.no_action > 100 { st(m).tv = [0.0; 3]; }
            else if m.rng.next_int_b(reduced(50)) == 0 || !m.in_water || w.tv == [0.0; 3] {
                let f = m.rng.next_float() * (std::f32::consts::PI * 2.0);
                let g = mth_cos(f) * 0.2;
                let h = -0.1 + m.rng.next_float() * 0.2;
                let j = mth_sin(f) * 0.2;
                st(m).tv = [g, h, j];
            }
        }
        GW::SquidFlee { ticks } => {
            *ticks += 1;
            let Some(l) = m.hurt_by.and_then(|a| srv.liv(a)) else { return };
            let mut v = [m.pos[0] - l.pos[0], m.pos[1] - l.pos[1], m.pos[2] - l.pos[2]];
            let c = [(m.pos[0] + v[0]).floor() as i32, (m.pos[1] + v[1]).floor() as i32, (m.pos[2] + v[2]).floor() as i32];
            let b = srv.bf(c);
            if b.fluid == 1 || b.air {
                let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                if d > 0.0 {
                    // vec3.normalize() is called and its result dropped (vanilla)
                    let mut e = 3.0;
                    if d > 5.0 { e -= (d - 5.0) / 5.0; }
                    if e > 0.0 { v = [v[0] * e, v[1] * e, v[2] * e]; }
                }
                if b.air { v[1] = 0.0; }
                st(m).tv = [v[0] as f32 / 20.0, v[1] as f32 / 20.0, v[2] as f32 / 20.0];
            }
        }
        GW::GuardianAttack { time } => srv.guardian_attack_tick(m, time),
        GW::LookAtGuardian { at, time } => {
            if let Some(l) = at.and_then(|a| srv.liv(a)) { if l.alive { goals::set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, 180.0); *time -= 1; } }
        }
        GW::BreathAir => {
            srv.dolphin_find_air(m);
            let input = [m.xxa as f64, m.yya as f64, m.zza as f64];
            srv.move_relative(m, 0.02, input);
            let v = m.vel; srv.do_move(m, v);
        }
        GW::SwimWithPlayer { player } => {
            let Some(pi) = player.and_then(|p| srv.players.iter().position(|q| q.eid == p)) else { return };
            let l = srv.player_liv(pi);
            goals::set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 21.0, 1.0);
            if d2(m.pos, l.pos) < 6.25 { m.nav.stop(); } else { srv.move_to_entity(m, &l, 4.0); }
            if srv.players[pi].swim && srv.s.rt.random.next_int_b(6) == 0 { srv.player_add_effect(pi, Inst::new(Eff::DolphinsGrace, 100, 0)); }
        }
        GW::Jump { breached } => {
            let bl = *breached;
            if !bl { *breached = srv.bf(m.cell()).fluid == 1; }
            let v = m.vel;
            if v[1] * v[1] < 0.03f32 as f64 && m.pitch != 0.0 { m.pitch = rot_lerp(0.2, m.pitch, 0.0); }
            else if (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() > 1.0E-5f32 as f64 {
                let d = (v[0] * v[0] + v[2] * v[2]).sqrt();
                let e = crate::deg::to_deg_d((-v[1]).atan2(d));      // DolphinJumpGoal.tick: Math.atan2, not Mth's
                m.pitch = e as f32;
            }
        }
        _ => {}
    }
}
fn rot_lerp(t: f32, a: f32, b: f32) -> f32 { a + t * super::wrap(b - a) }
fn d2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
/// Entity.getMotionDirection (Direction.fromYRot) as (stepX, stepZ).
fn motion_dir(yaw: f32) -> (i32, i32) { match ((yaw as f64 / 90.0 + 0.5).floor() as i32) & 3 { 0 => (0, 1), 1 => (-1, 0), 2 => (0, -1), _ => (1, 0) } }
/// BlockStateBase.blocksMotion.
fn blocks_motion(srv: &Server, p: [i32; 3]) -> bool { let n = srv.s.name(p[0], p[1], p[2]); n != "cobweb" && n != "bamboo_sapling" && srv.bf(p).solid }
/// DolphinSwimToTreasureGoal: the treasure's column at the dolphin's height within 4 of its position (closerToCenterThan).
fn treasure_close(m: &Mob, w: &Wat) -> bool { let c = [w.treasure[0] as f64 + 0.5, m.pos[1].floor() + 0.5, w.treasure[2] as f64 + 0.5]; d2(c, m.pos) < 16.0 }
/// AbstractSchoolingFish.canRandomSwim: not following (AbstractFish: always).
fn can_random_swim(srv: &Server, m: &Mob) -> bool { !schooling(m.kind) || !is_follower(srv, m) }
/// AbstractSchoolingFish.isFollower: a leader that is alive.
fn is_follower(srv: &Server, m: &Mob) -> bool { wv(m).leader.map_or(false, |l| srv.ents.get(l).map_or(false, |o| o.alive())) }
/// The forceTrigger of the guardian's stroll goal (RandomStrollGoal.trigger).
fn trigger_stroll(m: &mut Mob) { for w in m.goals.list.iter_mut() { if let G::Water(GW::Swim { force, how: SwimPos::Stroll, .. }) = &mut w.g { *force = true; } } }
/// PufferfishPuffGoal.canUse: a scary living entity within the box inflated by 2.
fn puff_scared(srv: &mut Server, m: &Mob) -> bool {
    let b = m.bb();
    srv.entities_in([b[0] - 2.0, b[1] - 2.0, b[2] - 2.0, b[3] + 2.0, b[4] + 2.0, b[5] + 2.0], Some(m.id)).iter().any(|l| scary(l))
}
/// Pufferfish.SCARY_MOB with the non-combat conditions (alive, not a spectator).
fn scary(l: &Liv) -> bool { l.alive && !l.spectator && !(l.player.is_some() && l.creative) && !l.kind.map_or(false, not_scary) }
fn squid_flee_ok(srv: &Server, m: &Mob) -> bool { m.in_water && m.hurt_by.and_then(|a| srv.liv(a)).map_or(false, |l| d2(m.pos, l.pos) < 100.0) }
/// PanicGoal.lookForWater (range 5, 1 up and down) when not inside a block.
fn look_for_water(srv: &Server, m: &Mob) -> Option<[i32; 3]> {
    let c = m.cell();
    if !srv.bf(c).empty { return None; }
    let mut cands: Vec<[i32; 3]> = vec![];
    for dy in -1..=1 { for dx in -5..=5 { for dz in -5..=5 { cands.push([dx, dy, dz]); } } }
    cands.sort_by_key(|d| d[0].abs() + d[1].abs() + d[2].abs());
    cands.into_iter().map(|d| [c[0] + d[0], c[1] + d[1], c[2] + d[2]]).find(|p| srv.bf(*p).fluid == 1)
}

impl Server {
    /// The family's finalizeSpawn before Mob's (Dolphin: the air supply, xRot 0).
    pub fn water_finalize_pre(&mut self, m: &mut Mob) { if m.kind == Kind::Dolphin { m.air = 4800; m.pitch = 0.0; } }
    /// The family's finalizeSpawn after Mob's: AbstractSchoolingFish's group (a new school or follow its leader), TropicalFish's variant.
    pub fn water_finalize_post(&mut self, m: &mut Mob, group: &mut Option<super::spawn::Group>) {
        if !schooling(m.kind) { return; }
        match *group {
            Some(super::spawn::Group::School { leader, .. }) => self.start_following(m, leader),
            _ => *group = Some(super::spawn::Group::School { leader: m.id, variant: None }),
        }
        if m.kind != Kind::TropicalFish { return; }
        let r = &mut self.s.rt.random;
        let v = if let Some(super::spawn::Group::School { variant: Some(v), .. }) = *group { v }
            else if (r.next_float() as f64) < 0.9 {
                let (p, a, b) = COMMON[r.next_int_b(COMMON.len() as i32) as usize];
                let v = pack_variant(p, a, b);
                *group = Some(super::spawn::Group::School { leader: m.id, variant: Some(v) });
                v
            } else {
                st(m).lone = true;
                let p = r.next_int_b(12) as usize; let a = r.next_int_b(16); let b = r.next_int_b(16);
                pack_variant(p, a, b)
            };
        st(m).variant = v; m.dirty.own = true;
    }
    /// AbstractSchoolingFish.startFollowing: the leader's schoolSize grows.
    fn start_following(&mut self, m: &mut Mob, leader: i32) {
        st(m).leader = Some(leader);
        if leader == m.id { st(m).school += 1; } else if let Some(o) = self.ents.get_mut(leader) { if let Some(w) = o.wat.as_mut() { w.school += 1; } }
    }
    /// AbstractSchoolingFish.stopFollowing.
    fn stop_following(&mut self, m: &mut Mob) {
        if let Some(l) = wv(m).leader { if let Some(o) = self.ents.get_mut(l) { if let Some(w) = o.wat.as_mut() { w.school -= 1; } } }
        st(m).leader = None;
    }
    /// The same kind's fish in the box inflated by 8, the mob itself among them in the level's entity order.
    fn school_list(&mut self, m: &Mob) -> Vec<i32> {
        let b = m.bb();
        let list = self.entities_in([b[0] - 8.0, b[1] - 8.0, b[2] - 8.0, b[3] + 8.0, b[4] + 8.0, b[5] + 8.0], Some(m.id));
        let key = |s: (i32, i32, i32), st: u64| (s.0, (s.2 as i64) & 0x3FFFFF, (s.1 as i64) & 0xFFFFF, st);
        let me = key(m.section, m.stamp);
        let mut out: Vec<i32> = vec![];
        let mut put = false;
        for l in list {
            let Some(o) = self.ents.get(l.id) else { continue };
            if !put && key(o.section, o.stamp) > me { out.push(m.id); put = true; }
            if o.kind == m.kind { out.push(o.id); }
        }
        if !put { out.push(m.id); }
        out
    }
    /// FollowFlockLeaderGoal.canUse's search: the fish that can be followed or are not following; the first followable one (or this fish)
    /// takes the free ones up to its school size (the limit counts itself).
    fn flock_gather(&mut self, m: &mut Mob) {
        let ids = self.school_list(m);
        let info = |srv: &Server, m: &Mob, id: i32| -> (i32, bool) {
            let w = if id == m.id { wv(m) } else { srv.ents.get(id).map(wv).unwrap_or_default() };
            let follower = w.leader.map_or(false, |l| if l == m.id { m.alive() } else { srv.ents.get(l).map_or(false, |o| o.alive()) });
            (w.school, follower)
        };
        let max = max_school(m.kind);
        let list: Vec<i32> = ids.into_iter().filter(|&id| { let (s, f) = info(self, m, id); (s > 1 && s < max) || !f }).collect();
        let leader = list.iter().copied().find(|&id| { let (s, _) = info(self, m, id); s > 1 && s < max }).unwrap_or(m.id);
        let (lsize, _) = info(self, m, leader);
        let free: Vec<i32> = list.iter().copied().filter(|&id| !info(self, m, id).1).take((max - lsize).max(0) as usize).filter(|&id| id != leader).collect();
        for id in free {
            if id == m.id { self.start_following(m, leader); continue; }
            let Some(&i) = self.ents.ix.get(&id) else { continue };
            let Some(mut o) = self.ents.mobs[i].take() else { continue };
            st(&mut o).leader = Some(leader);
            self.ents.mobs[i] = Some(o);
            if leader == m.id { st(m).school += 1; } else if let Some(l) = self.ents.get_mut(leader) { if let Some(w) = l.wat.as_mut() { w.school += 1; } }
        }
    }
    /// Pufferfish.tick before super.tick (the puff state machine); WaterAnimal.baseTick's air before super.baseTick.
    pub fn water_tick_pre(&mut self, m: &mut Mob) {
        st(m).air0 = m.air;
        if m.kind != Kind::Pufferfish || !m.alive() { return; }
        let w = wv(m);
        if w.inflate > 0 {
            if w.puff == 0 { m.voice(); set_puff(m, 1); }
            else if w.inflate > 40 && w.puff == 1 { m.voice(); set_puff(m, 2); }
            st(m).inflate += 1;
        } else if w.puff != 0 {
            if w.deflate > 60 && w.puff == 2 { m.voice(); set_puff(m, 1); }
            else if w.deflate > 100 && w.puff == 1 { m.voice(); set_puff(m, 0); }
            st(m).deflate += 1;
        }
    }
    /// After Entity / LivingEntity / Mob.baseTick: WaterAnimal.handleAirSupply (Dolphin: none, its air refills to 4800 out of water).
    pub fn water_base_tick_post(&mut self, m: &mut Mob) {
        let bubble = self.bf(m.cell()).bubble;
        if m.kind == Kind::Dolphin {
            let eye_cell = [m.pos[0].floor() as i32, m.eye_y().floor() as i32, m.pos[2].floor() as i32];
            if !(m.eye_water && !self.bf(eye_cell).bubble) { m.air = 4800; }
            return;
        }
        if !water_animal(m.kind) { return; }
        let i = wv(m).air0;
        if m.alive() && !(m.in_water || bubble) {
            m.air = i - 1;
            if m.air == -20 { m.air = 0; self.mob_hurt(m, 2.0, Src::env("drown")); }
        } else { m.air = 300; }
    }
    /// After Mob.tick: AbstractSchoolingFish.tick's recount, Dolphin.tick's moistness and flop.
    pub fn water_tick_post(&mut self, m: &mut Mob) {
        if schooling(m.kind) && wv(m).school > 1 && self.s.rt.random.next_int_b(200) == 1 {
            if self.school_list(m).len() <= 1 { st(m).school = 1; }
        }
        if m.kind == Kind::Dolphin && !m.removed {
            let wet = m.in_water || self.bf(m.cell()).bubble;
            let v = if wet { 2400 } else { wv(m).moist - 1 };
            if v != wv(m).moist { st(m).moist = v; m.dirty.own = true; }
            if v <= 0 { self.mob_hurt(m, 1.0, Src::env("dry_out")); }
            if m.ground {
                let a = (m.rng.next_float() * 2.0 - 1.0) * 0.2; let b = (m.rng.next_float() * 2.0 - 1.0) * 0.2;
                m.vel = [m.vel[0] + a as f64, m.vel[1] + 0.5, m.vel[2] + b as f64];
                m.yaw = m.rng.next_float() * 360.0;
                m.ground = false; m.impulse = true;
            }
        }
    }
    /// The family's aiStep before LivingEntity's: AbstractFish's flop, Guardian's air and flop.
    pub fn water_ai_step_pre(&mut self, m: &mut Mob) {
        if fish(m.kind) && !m.in_water && m.ground && m.vcoll {
            let a = (m.rng.next_float() * 2.0 - 1.0) * 0.05; let b = (m.rng.next_float() * 2.0 - 1.0) * 0.05;
            m.vel = [m.vel[0] + a as f64, m.vel[1] + 0.4f32 as f64, m.vel[2] + b as f64];
            m.ground = false; m.impulse = true;
            m.voice();
        }
        if guardian(m.kind) && m.alive() {
            if m.in_water || self.bf(m.cell()).bubble { m.air = 300; }
            else if m.ground {
                let a = (m.rng.next_float() * 2.0 - 1.0) * 0.4; let b = (m.rng.next_float() * 2.0 - 1.0) * 0.4;
                m.vel = [m.vel[0] + a as f64, m.vel[1] + 0.5, m.vel[2] + b as f64];
                m.yaw = m.rng.next_float() * 360.0;
                m.ground = false; m.impulse = true;
            }
            if wv(m).attack_target != 0 { m.yaw = m.head; }
        }
    }
    /// The family's aiStep after LivingEntity's: Squid's tentacles and movement, GlowSquid's dark ticks, Pufferfish's touch.
    pub fn water_ai_step_post(&mut self, m: &mut Mob) {
        if squid(m.kind) { self.squid_ai_step(m); }
        if m.kind == Kind::GlowSquid { let d = wv(m).dark; if d > 0 { st(m).dark = d - 1; m.dirty.own = true; } }
        if m.kind == Kind::Pufferfish && m.alive() && wv(m).puff > 0 {
            let b = m.bb();
            let list = self.entities_in([b[0] - 0.3, b[1] - 0.3, b[2] - 0.3, b[3] + 0.3, b[4] + 0.3, b[5] + 0.3], Some(m.id));
            for l in list {
                if l.player.is_some() || !scary(&l) { continue; }
                let i = wv(m).puff;
                let src = Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
                if self.hurt_mob_id(l.id, (1 + i) as f32, src) { self.liv_effect(l.id, Inst::new(Eff::Poison, 60 * i, 0)); }
            }
        }
    }
    /// Squid.aiStep after super.aiStep (the server's half).
    fn squid_ai_step(&mut self, m: &mut Mob) {
        let pi2 = std::f32::consts::PI * 2.0;
        let mut w = wv(m);
        w.tent += w.tent_speed;
        if (w.tent as f64) > std::f64::consts::PI * 2.0 {
            w.tent -= pi2;
            if m.rng.next_int_b(10) == 0 { w.tent_speed = 1.0 / (m.rng.next_float() + 1.0) * 0.2; }
            self.ents.ev.push(super::track::Ev::Status(m.id, 19));
        }
        let pi = std::f32::consts::PI;
        if m.in_water || self.bf(m.cell()).bubble {
            if w.tent < pi {
                let f = w.tent / pi;
                w.tent_angle = mth_sin(f * f * pi) * pi * 0.25;
                if f as f64 > 0.75 { w.sq_speed = 1.0; w.rot_speed = 1.0; } else { w.rot_speed *= 0.8; }
            } else { w.tent_angle = 0.0; w.sq_speed *= 0.9; w.rot_speed *= 0.99; }
            m.vel = [(w.tv[0] * w.sq_speed) as f64, (w.tv[1] * w.sq_speed) as f64, (w.tv[2] * w.sq_speed) as f64];
            let v = m.vel;
            let d = (v[0] * v[0] + v[2] * v[2]).sqrt();
            m.body += (-(super::atan2(v[0], v[2]) as f32) * (180.0 / pi) - m.body) * 0.1;
            m.yaw = m.body;
            w.zbody += pi * w.rot_speed * 1.5;
            w.xbody += (-(super::atan2(d, v[1]) as f32) * (180.0 / pi) - w.xbody) * 0.1;
        } else {
            w.tent_angle = mth_sin(w.tent).abs() * pi * 0.25;
            let mut e = m.vel[1];
            match m.fx.amp(Eff::Levitation) { Some(a) => e = 0.05 * (a + 1) as f64, None => e -= m.a.gravity.value() }
            m.vel = [0.0, e * 0.98f32 as f64, 0.0];
            w.xbody += (-90.0 - w.xbody) * 0.02;
        }
        m.wat = Some(Box::new(w));
    }
    /// ElderGuardian.customServerAiStep: Mining Fatigue III to the survival players within 50 every 1200 ticks, then its restriction.
    pub fn water_custom_step(&mut self, m: &mut Mob) {
        if m.kind != Kind::ElderGuardian { return; }
        if (m.tick_count + m.id) % 1200 == 0 {
            for pi in 0..self.players.len() {
                let p = &self.players[pi];
                if !(p.gm == 0 || p.gm == 2) || d2(p.pos, m.pos) >= 2500.0 || p.dead { continue; }
                let ok = p.fx.get(Eff::MiningFatigue).map_or(true, |i| i.amp < 2 || i.ends_within(1199));
                // the GUARDIAN_ELDER_EFFECT game event to each of them is not sent (the bots ignore it)
                if ok { self.player_add_effect(pi, Inst::new(Eff::MiningFatigue, 6000, 2)); }
            }
        }
        if wv(m).restrict.is_none() { st(m).restrict = Some((m.cell(), 16)); }
    }
    /// The family's travel. True when it handled it.
    pub fn water_travel(&mut self, m: &mut Mob, input: [f64; 3]) -> bool {
        if squid(m.kind) { let v = m.vel; self.do_move(m, v); return true; }
        if !m.in_water { return false; }
        let f = if fish(m.kind) { 0.01 } else if guardian(m.kind) { 0.1 } else if m.kind == Kind::Dolphin { m.speed } else { return false };
        self.move_relative(m, f, input);
        let v = m.vel; self.do_move(m, v);
        m.vel = [m.vel[0] * 0.9, m.vel[1] * 0.9, m.vel[2] * 0.9];
        let sink = if guardian(m.kind) { !wv(m).moving && m.target.is_none() } else { m.target.is_none() };
        if sink { m.vel[1] += -0.005; }
        true
    }
    /// Guardian.hurt before LivingEntity.hurt: the spikes' thorns (2) to a living direct attacker while not moving, and the stroll's trigger.
    pub fn water_hurt_pre(&mut self, m: &mut Mob, src: &Src) {
        if !guardian(m.kind) { return; }
        let avoids = matches!(src.ty, "magic" | "thorns" | "explosion" | "player_explosion" | "fireworks" | "bad_respawn_point");
        if !wv(m).moving && !avoids {
            if let Some(d) = src.direct.and_then(|d| self.liv(d)) {
                let s = Src { ty: "thorns", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
                match d.player { Some(pi) => { self.player_hurt(pi, 2.0, s); } None => { self.hurt_mob_id(d.id, 2.0, s); } }
            }
        }
        trigger_stroll(m);
    }
    /// After a counted hurt: Squid.spawnInk when it has a last attacker, GlowSquid's dark ticks.
    pub fn water_hurt_post(&mut self, m: &mut Mob) {
        if !squid(m.kind) { return; }
        if m.hurt_by.is_some() {
            m.voice();
            for _ in 0..30 { let _ = m.rng.next_float(); let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
        }
        if m.kind == Kind::GlowSquid { st(m).dark = 100; m.dirty.own = true; }
    }
    /// GuardianAttackGoal.tick.
    fn guardian_attack_tick(&mut self, m: &mut Mob, time: &mut i32) {
        let Some(t) = m.target.and_then(|t| self.liv(t)) else { return };
        m.nav.stop();
        goals::set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 90.0, 90.0);
        if !swim::line_of_sight(self, m, &t) { m.target = None; return; }
        *time += 1;
        if *time == 0 { set_attack_target(m, t.id); self.ents.ev.push(super::track::Ev::Status(m.id, 21)); }
        else if *time >= if m.kind == Kind::ElderGuardian { 60 } else { 80 } {
            let mut f = 1.0f32;
            if self.difficulty == 3 { f += 2.0; }
            if m.kind == Kind::ElderGuardian { f += 2.0; }
            let src = Src { ty: "indirect_magic", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
            match t.player { Some(pi) => { self.player_hurt(pi, f, src); } None => { self.hurt_mob_id(t.id, f, src); } }
            if let Some(t2) = self.liv(t.id) { self.do_hurt_target(m, &t2); }
            m.target = None;
        }
    }
    /// BreathAirGoal.findAirPosition: the first cell (x fastest, then y, then z) over x +-1, y up to +8, z +-1 without fluid (or a bubble
    /// column) and not a full block; else 8 up; the navigation goes one above it.
    fn dolphin_find_air(&mut self, m: &mut Mob) {
        let (x0, y0, z0) = ((m.pos[0] - 1.0).floor() as i32, m.pos[1].floor() as i32, (m.pos[2] - 1.0).floor() as i32);
        let (x1, y1, z1) = ((m.pos[0] + 1.0).floor() as i32, (m.pos[1] + 8.0).floor() as i32, (m.pos[2] + 1.0).floor() as i32);
        let mut found = None;
        'o: for z in z0..=z1 { for y in y0..=y1 { for x in x0..=x1 {
            let b = self.bf([x, y, z]);
            if (b.fluid == 0 || b.bubble) && !b.full { found = Some([x, y, z]); break 'o; }
        } } }
        let p = found.unwrap_or([m.pos[0].floor() as i32, (m.pos[1] + 8.0).floor() as i32, m.pos[2].floor() as i32]);
        self.move_to_pos(m, [p[0] as f64, (p[1] + 1) as f64, p[2] as f64], 1.0);
    }
    /// Player.touch -> Pufferfish.playerTouch: a puffed fish in the player's box inflated by (1, 0.5, 1) stings (1 + state) and poisons.
    pub fn water_player_tick(&mut self, pi: usize) {
        let p = &self.players[pi];
        if p.dead || p.gm == 3 || p.hp <= 0.0 { return; }
        let b = super::bb_of(p.pos, 0.6, p.height() as f32);
        let eid = p.eid;
        for l in self.entities_in([b[0] - 1.0, b[1] - 0.5, b[2] - 1.0, b[3] + 1.0, b[4] + 0.5, b[5] + 1.0], Some(eid)) {
            if l.kind != Some(Kind::Pufferfish) { continue; }
            let Some(i) = self.ents.get(l.id).filter(|o| !o.removed).map(|o| wv(o).puff) else { continue };
            if i <= 0 { continue; }
            let pos = self.ents.get(l.id).map(|o| o.pos);
            let src = Src { ty: "mob_attack", attacker: Some(l.id), direct: Some(l.id), pos, direct_vel: None };
            // the PUFFER_FISH_STING game event is not sent
            if self.player_hurt(pi, (1 + i) as f32, src) { self.player_add_effect(pi, Inst::new(Eff::Poison, 60 * i, 0)); }
        }
    }
    /// Mob.interact for the family: Bucketable.bucketMobPickup (fish and a water bucket), Dolphin.mobInteract (a fish). True when used.
    pub fn water_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(kind) = self.ents.get(target).map(|m| m.kind) else { return false };
        if !mine(kind) { return false; }
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let Some(&ix) = self.ents.ix.get(&target) else { return false };
        let Some(mut m) = self.ents.mobs[ix].take() else { return false };
        let mut used = false;
        if fish(kind) && held == "water_bucket" && m.alive() {
            let mut it = Item::new(bucket_item(kind).unwrap_or("cod_bucket"), 1);
            let mut tag = format!("Health:{}f", fmt_f(m.hp));
            if kind == Kind::TropicalFish { tag = format!("BucketVariantTag:{},{}", wv(&m).variant, tag); }
            it.c.extra.push(("bucket_entity_data".into(), format!("{{{}}}", tag)));
            self.fill_hand_with(pi, slot, it);
            m.removed = true;
            used = true;
        } else if kind == Kind::Dolphin && is_fish_item(&held) {
            st(&mut m).got_fish = true; m.dirty.own = true;
            self.consume_hand(pi, slot, 1);
            used = true;
        }
        self.ents.mobs[ix] = Some(m);
        if used { self.sync(pi); }
        used
    }
    /// ItemUtils.createFilledResult(hand, player, result, false): the hand's stack shrinks (not in creative) and the result takes its place or
    /// goes into the inventory.
    fn fill_hand_with(&mut self, pi: usize, slot: usize, result: Item) {
        let d = self.d.clone();
        if !self.players[pi].creative() {
            let Some(it) = self.players[pi].inv[slot].clone() else { return };
            if it.n <= 1 { self.players[pi].inv[slot] = Some(result); return; }
            self.players[pi].inv[slot] = Some(it.with(it.n - 1));
        }
        if let Some(l) = self.players[pi].add(result, &d) { self.throw(pi, l); }
    }
    /// MobBucketItem.use: the water as BucketItem.emptyContents places it, then the fish (EntityType.spawn with BUCKET at the cell's bottom
    /// centre, yaw from the level's random; loadFromBucketTag; setFromBucket). True when the item was a mob bucket.
    pub fn water_bucket_use(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        let Some(kind) = bucket_kind(&it.id) else { return false };
        let p = &self.players[pi];
        let (eye, yaw, pitch, creative) = (p.eye(), p.yaw, p.pitch, p.creative());
        let Some(u) = crate::fluid::use_bucket(&mut self.s, eye, yaw, pitch, "water_bucket") else { return true };
        let Some(&c) = u.cells.first() else { return true };
        let y = super::wrap(self.s.rt.random.next_float() * 360.0);
        let mut m = self.new_mob(kind, [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5], y);
        m.head = y; m.body = y;
        let mut g = None;
        self.finalize_spawn(&mut m, "bucket", &mut g);
        let data = it.c.extra.iter().find(|e| e.0 == "bucket_entity_data").map(|e| e.1.clone()).unwrap_or_default();
        if let Some(h) = snbt_num(&data, "Health") { m.set_hp(h as f32); }
        if kind == Kind::TropicalFish { if let Some(v) = snbt_num(&data, "BucketVariantTag") { st(&mut m).variant = v as i32; } }
        st(&mut m).from_bucket = true; m.dirty.own = true;
        self.add_mob(m);
        if !creative { self.players[pi].inv[slot] = Some(Item::new("bucket", 1)); }
        self.sync(pi);
        true
    }
    /// The family's entity data (pairing: what is not at its default; afterwards the dirty values).
    pub fn water_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let w = wv(m);
        if fish(m.kind) && (w.from_bucket || !all) { out.push(e(16, "boolean", J::Bool(w.from_bucket))); }
        match m.kind {
            Kind::Pufferfish => { if w.puff != 0 || !all { out.push(e(17, "int", J::n(w.puff as f64))); } }
            Kind::TropicalFish => { if w.variant != 0 || !all { out.push(e(17, "int", J::n(w.variant as f64))); } }
            Kind::GlowSquid => { if w.dark != 0 || !all { out.push(e(16, "int", J::n(w.dark as f64))); } }
            Kind::Guardian | Kind::ElderGuardian => {
                if w.moving || !all { out.push(e(16, "boolean", J::Bool(w.moving))); }
                if w.attack_target != 0 || !all { out.push(e(17, "int", J::n(w.attack_target as f64))); }
            }
            Kind::Dolphin => {
                if w.treasure != [0; 3] || !all { out.push(e(16, "block_pos", J::o(vec![("x", J::n(w.treasure[0] as f64)), ("y", J::n(w.treasure[1] as f64)), ("z", J::n(w.treasure[2] as f64))]))); }
                if w.got_fish || !all { out.push(e(17, "boolean", J::Bool(w.got_fish))); }
                if w.moist != 2400 || !all { out.push(e(18, "int", J::n(w.moist as f64))); }
            }
            _ => {}
        }
        out
    }
    /// The family's readAdditionalSaveData: FromBucket, PuffState (at most 2), Variant, DarkTicksRemaining, the dolphin's TreasurePos, GotFish
    /// and Moistness.
    pub fn water_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let int = |k: &str| t.get(k).map(|v| v.int() as i32);
        if fish(m.kind) { st(m).from_bucket = int("FromBucket").unwrap_or(0) != 0; }
        match m.kind {
            Kind::Pufferfish => { let p = int("PuffState").unwrap_or(0).min(2); set_puff(m, p); }
            Kind::TropicalFish => st(m).variant = int("Variant").unwrap_or(0),
            Kind::GlowSquid => st(m).dark = int("DarkTicksRemaining").unwrap_or(0),
            Kind::Dolphin => {
                st(m).treasure = [int("TreasurePosX").unwrap_or(0), int("TreasurePosY").unwrap_or(0), int("TreasurePosZ").unwrap_or(0)];
                st(m).got_fish = int("GotFish").unwrap_or(0) != 0;
                st(m).moist = int("Moistness").unwrap_or(0);
            }
            _ => {}
        }
    }
}
/// Java's Float.toString for the health values a fish has (whole and simple decimals).
pub(crate) fn fmt_f(f: f32) -> String { let s = format!("{}", f); if s.contains('.') || s.contains('E') { s } else { format!("{}.0", s) } }
/// A number of a flat SNBT compound ("{Key:1.5f,...}").
pub(crate) fn snbt_num(s: &str, key: &str) -> Option<f64> {
    s.trim_matches(|c| c == '{' || c == '}').split(',').find_map(|kv| { let (k, v) = kv.split_once(':')?; if k.trim() != key { return None; } v.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok() })
}

/// SpawnPlacementTypes.IN_WATER for the family: water at the cell and no redstone conductor above. None: not ours.
pub fn placement(srv: &Server, kind: Kind, p: [i32; 3]) -> Option<bool> {
    if !mine(kind) { return None; }
    Some(srv.bf(p).fluid == 1 && !srv.bf([p[0], p[1] + 1, p[2]]).conductor)
}
/// The family's spawn rules: WaterAnimal.checkSurfaceWaterAnimalSpawnRules (cod, salmon, pufferfish, squid, dolphin),
/// TropicalFish.checkTropicalFishSpawnRules, GlowSquid.checkGlowSquidSpawnRules, Guardian.checkGuardianSpawnRules. None: not ours.
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], reason: &str) -> Option<bool> {
    let sea = super::undead::SEA;
    let below_water = srv.bf([p[0], p[1] - 1, p[2]]).fluid == 1;
    let surface = |srv: &Server| p[1] >= sea - 13 && p[1] <= sea && below_water && srv.s.name(p[0], p[1] + 1, p[2]) == "water";
    match kind {
        Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::Squid | Kind::Dolphin => Some(surface(srv)),
        Kind::TropicalFish => Some(below_water && srv.s.name(p[0], p[1] + 1, p[2]) == "water" && (srv.ents.biomes.at(p) == "lush_caves" || surface(srv))),
        Kind::GlowSquid => { srv.s.rt.day = srv.day; Some(p[1] <= sea - 33 && crate::ticking::raw_brightness(&mut srv.s, p, 0) == 0 && srv.s.name(p[0], p[1], p[2]) == "water") }
        Kind::Guardian | Kind::ElderGuardian => {
            let a = srv.s.rt.random.next_int_b(20) == 0 || !sky_from_below_water(srv, p);
            let spawner = matches!(reason, "spawner" | "trial_spawner");
            Some(a && srv.difficulty != 0 && (spawner || srv.bf(p).fluid == 1) && below_water)
        }
        _ => None,
    }
}
/// Level.canSeeSkyFromBelowWater: from sea level down, nothing that blocks light except liquids.
fn sky_from_below_water(srv: &mut Server, p: [i32; 3]) -> bool {
    let sea = super::undead::SEA;
    if p[1] >= sea { return crate::ticking::sky_light(&mut srv.s, p) >= 15; }
    let mut q = [p[0], sea, p[2]];
    if crate::ticking::sky_light(&mut srv.s, q) < 15 { return false; }
    q[1] -= 1;
    while q[1] > p[1] {
        let b = srv.bf(q);
        if b.fluid == 0 && !b.air && (b.full || b.solid_render) { return false; }
        q[1] -= 1;
    }
    true
}
/// PathfinderMob.getWalkTargetValue of the family (WaterAnimal: 0; Guardian: 10 + the light cost in water). None: not ours.
pub fn walk_target(srv: &mut Server, m: &Mob, p: [i32; 3]) -> Option<f32> {
    if water_animal(m.kind) { return Some(0.0); }
    if guardian(m.kind) && srv.bf(p).fluid == 1 { return Some(10.0 + super::light_magic_at(srv, p) - 0.5); }
    None
}
/// The family's drowned support: a Drowned starts on its ground navigation and keeps its water one aside (swim.rs).
pub fn drowned_init(m: &mut Mob) { m.wat = Some(Box::new(Wat { navk: NavK::Ground, ..Wat::default() })); }
