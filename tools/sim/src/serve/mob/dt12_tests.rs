//! Unit DT12's checks against vanilla 1.21.1 (the last differences of the differential test, docs/proposed/fabric-engine/unit-DT12.md).
//! Every name carries dt12.
use super::super::tests::q;
use super::tests::flat;
use super::*;

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s }

/// MagmaCube.jumpFromGround: JUMP_STRENGTH (0.42 as a float) + size x 0.1 in floats; after the jump tick's gravity and drag the motion is
/// (0.52 - 0.08) x 0.98, the real server's 0.431199989700317 (n2_magma_cube). A slime's jump stays 0.42 (0.33319999363422365).
#[test]
fn dt12_magma_cube_jump_power() {
    for (k, want) in [(Kind::MagmaCube, 0.431199989700317), (Kind::Slime, 0.33319999363422365)] {
        let mut s = world();
        let id = spawn::summon(&mut s, k, [20.5, 64.0, 20.5]);
        if let Some(m) = s.ents.get_mut(id) { slime::set_size(m, 1, true); }
        let mut got = None;
        for _ in 0..40 { tick(&mut s); let v = s.ents.get(id).map_or(0.0, |m| m.vel[1]); if v > 0.1 { got = Some(v); break; } }
        let v = got.expect("no jump");
        assert!((v - want).abs() < 1e-12, "{k:?} {v}");
    }
}

/// SlimeMoveControl's first direction: 180 x yRot / PI of the constructor's yRot, which the DT runner fixes to 0 on both sides
/// (LivingEntity.<init>'s Math.random yaw, tools/dt-mod LivingYaw): a summoned slime's first hop goes to yaw 0 until a goal turns it.
#[test]
fn dt12_slime_move_control_starts_at_zero() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Slime, [20.5, 64.0, 20.5]);
    let m = s.ents.get(id).expect("slime");
    assert_eq!(m.cave.as_ref().map_or(0.0, |c| c.mv_yrot), 0.0);
    assert_eq!(m.yaw, 0.0);
}

/// FrogAi's LONG_JUMP activity (unit DT12, n2_frog): once LONG_JUMP_COOLDOWN_TICKS runs out on open ground every landing spot is reachable by
/// a path, so LongJumpToPreferredBlock chooses no jump and canStillUse puts back TIME_BETWEEN_LONG_JUMPS.sample / 2 (50-70) without a jump.
#[test]
fn dt12_frog_long_jump_search_sets_half_cooldown() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Frog, [20.5, 64.0, 20.5]);
    for _ in 0..5 { tick(&mut s); }
    if let Some(br) = s.ents.get_mut(id).and_then(|m| m.brain.as_mut()) { br.put(brain::Mem::LongJumpCooldownTicks, brain::MemVal::Int(1)); }
    let p0 = s.ents.get(id).map(|m| m.pos).expect("frog");
    let mut seen = None;
    for _ in 0..10 {
        tick(&mut s);
        if let Some(brain::MemVal::Int(i)) = s.ents.get(id).and_then(|m| m.brain.as_ref()).and_then(|b| b.get(brain::Mem::LongJumpCooldownTicks)).cloned() { if i > 1 { seen = Some(i); break; } }
    }
    let i = seen.expect("no cooldown after the search");
    assert!((45..=70).contains(&i), "{i}");
    let m = s.ents.get(id).expect("frog");
    assert!(!super::amphib::discard_friction(m));
    assert!((m.pos[1] - p0[1]).abs() < 1e-9, "the frog jumped");
}

/// The DT dump lists each experience orb once, in its saved form (ExperienceOrb.addAdditionalSaveData; Fire 0 before its first tick): unit
/// DT11's own orb list and unit DT10's save path had both added it after the merge (n2_cow_breed showed the breeding orb twice).
#[test]
fn dt12_dump_lists_an_orb_once() {
    let mut s = world();
    s.add_orb([20.5, 64.0, 20.5], 3);
    let d = crate::serve::dt::dump(&mut s, &[16, 60, 16, 24, 68, 24], "t");
    let crate::json::J::Arr(es) = d.get("entities") else { panic!("no entities") };
    let orbs: Vec<_> = es.iter().filter(|e| matches!(e.get("type"), crate::json::J::Str(t) if t == "minecraft:experience_orb")).collect();
    assert_eq!(orbs.len(), 1);
    assert!(matches!(orbs[0].get("nbt").get("Fire"), crate::json::J::Num(f) if *f == 0.0));
}

/// CountDownCooldownTicks.timedOut is false: the behaviour counts its memory down past the Behavior's 60 ticks (n2_axolotl, n2_camel).
#[test]
fn dt12_countdown_never_times_out() {
    use super::brain::behavior::Task;
    let mut c = super::amphib::axolotl::CountDown { mem: brain::Mem::TemptationCooldownTicks };
    assert!(!c.timed_out(60, 1000));
}

/// Bee.getAmbientSound and Tadpole's return null: Mob.playAmbientSound draws no pitch for them (n2_bee_hive).
#[test]
fn dt12_bee_and_tadpole_have_no_ambient_sound() {
    assert!(!Kind::Bee.has_ambient_sound() && !Kind::Tadpole.has_ambient_sound());
    assert!(Kind::Cow.has_ambient_sound() && Kind::Frog.has_ambient_sound());
}

/// LivingEntity.getLastDamageSource forgets the source 40 ticks after the hit, which ends PanicGoal.shouldPanic (n2_cow_attack).
#[test]
fn dt12_last_damage_source_forgotten_after_40_ticks() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Cow, [20.5, 64.0, 20.5]);
    let t = s.game_time();
    let mut m = s.ents.get(id).cloned().expect("cow");
    m.last_damage = Some("player_attack"); m.last_damage_stamp = t - 40;
    assert_eq!(goals::last_damage_source(&s, &mut m), Some("player_attack"));
    m.last_damage_stamp = t - 41;
    assert_eq!(goals::last_damage_source(&s, &mut m), None);
    assert_eq!(m.last_damage, None);
}

/// Rabbit's constructor calls setSpeedModifier(0) while the MoveControl's wanted position is (0, 0, 0): a new rabbit turns towards the origin
/// (n2_rabbit, yaw 90 after the first tick); RabbitMoveControl.setWantedPosition also serves the navigation, whose speed becomes the next jump's.
#[test]
fn dt12_rabbit_wanted_position_and_jump_speed() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Rabbit, [20.5, 64.0, 20.5]);
    let m = s.ents.get_mut(id).expect("rabbit");
    assert_eq!(m.mv.wanted, [0.0; 3]);
    goals::set_wanted(m, [18.5, 64.0, 18.5], 0.6);
    assert_eq!(m.pet.as_ref().map(|p| p.next_jump_speed), Some(0.6));
}

/// FishMoveControl and GuardianMoveControl set the speed with Mob.setSpeed, which sets zza too: AbstractFish.travel's moveRelative(0.01,
/// (xxa, yya, zza)) then pushes the fish along its yaw (n2_cod: 0.0006 sideways on the first tick of its path); no path: speed and zza 0.
#[test]
fn dt12_fish_move_control_sets_zza() {
    let mut s = world();
    let w = s.d.bid("water");
    for x in -6..=6 { for z in -6..=6 { for y in 58..=63 { s.s.set(x, y, z, w); } } }
    let mut f = s.new_mob(Kind::Cod, [0.5, 60.0, 0.5], 0.0);
    f.eye_water = true; f.in_water = true;
    f.nav.path = water::swim::find_swim_path(&s, &f, [4, 59, 4], 0);
    assert!(f.nav.path.is_some());
    goals::set_wanted(&mut f, [4.5, 60.0, 4.5], 1.0);
    water::swim::fish_move_control(&mut f);
    assert!(f.speed > 0.0 && f.zza == f.speed);
    f.nav.path = None;
    water::swim::fish_move_control(&mut f);
    assert_eq!((f.speed, f.zza), (0.0, 0.0));
}

/// Animal's constructor sets DANGER_FIRE 16 and DAMAGE_FIRE -1 for every animal (a pig's path never crosses a fire block: n2_fire_block);
/// Bee and Strider override them afterwards, monsters keep the defaults.
#[test]
fn dt12_animal_fire_maluses() {
    use super::blocks::Pt;
    let mut s = world();
    let f = |m: &Mob| (m.malus[Pt::DangerFire as usize], m.malus[Pt::DamageFire as usize]);
    assert_eq!(f(&s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0)), (Some(16.0), Some(-1.0)));
    assert_eq!(f(&s.new_mob(Kind::Cow, [0.5, 64.0, 0.5], 0.0)), (Some(16.0), Some(-1.0)));
    assert_eq!(f(&s.new_mob(Kind::Bee, [0.5, 64.0, 0.5], 0.0)).0, Some(-1.0));
    assert_eq!(f(&s.new_mob(Kind::Strider, [0.5, 64.0, 0.5], 0.0)), (Some(0.0), Some(0.0)));
    assert_eq!(f(&s.new_mob(Kind::Zombie, [0.5, 64.0, 0.5], 0.0)), (None, None));
}

/// MinecartTNT's EntityBasedExplosionDamageCalculator while primed: a rail and the block under a rail resist 0 and stay (n2_tnt_cart: the
/// redstone block under the activator rail survives, the rays go deeper into the stone); an unprimed cart's explosion destroys both.
#[test]
fn dt12_primed_tnt_cart_spares_rails() {
    for primed in [true, false] {
        let mut s = world();
        let (rail, red) = (s.d.bid("activator_rail"), s.d.bid("redstone_block"));
        s.s.set(20, 64, 20, rail); s.s.set(20, 63, 20, red);
        let calc = boss::Calc { primed_cart: primed, ..boss::Calc::default() };
        s.explode_with(None, [20.5, 64.0, 20.5], 4.0, boom::Interaction::Destroy, None, &calc);
        let name = |s: &Server, y: i32| s.s.blk(20, y, 20).map(|id| s.d.block(id).name.clone()).unwrap_or_default();
        assert_eq!((name(&s, 64) == "activator_rail", name(&s, 63) == "redstone_block"), (primed, primed), "primed {primed}");
    }
}

/// Entity.collide includes Level.getEntityCollisions: a boat lands on another boat (Boat.canVehicleCollide: boats can be collided with), so a
/// boat dropped onto one standing on the ground rests on its top (n1_disp_boat: the second dispensed boat stays on the first, OnGround).
#[test]
fn dt12_boat_lands_on_a_boat() {
    let mut s = world();
    let low = s.add_vehicle(ride::VKind::Boat, 0, [20.5, 64.0, 20.5], 0.0);
    let high = s.add_vehicle(ride::VKind::Boat, 0, [20.5, 66.0, 20.5], 0.0);
    for _ in 0..60 { tick(&mut s); }
    let (a, b) = (s.vehicle(low).map(|v| v.pos[1]).expect("low"), s.vehicle(high).map(|v| (v.pos[1], v.ground)).expect("high"));
    assert!((b.0 - (a + 0.5625)).abs() < 1e-6 && b.1, "low {a} high {b:?}");
}

/// PowderSnowBlock.entityInside: with the feet in powder snow the player is stuck (0.9, 1.5, 0.9), which resets the fall distance, so the
/// FALLING_COLLISION_SHAPE (fall distance over 2.5) no longer counts in isPlayerCollidingWithAnythingNew: the server accepts the client's
/// landing inside the snow (n3_fall_powder_snow: no teleport back to y 1.1555).
#[test]
fn dt12_powder_snow_landing_is_accepted() {
    use crate::json::{self, J};
    let p = format!("{}/dt/n3_fall_powder_snow.json", env!("CARGO_MANIFEST_DIR"));
    let sc = json::parse(&std::fs::read_to_string(p).expect("scenario")).expect("json");
    let out = crate::serve::dt::run_one(super::super::tests::d(), &sc);
    let steps = out.get("steps").arr().to_vec();
    let last = steps.last().expect("steps");
    let pl = last.get("entities").arr().iter().find(|e| e.get("type").s() == "minecraft:player").cloned().expect("player");
    assert!(matches!(pl.get("nbt").get("dt:events"), J::Arr(v) if v.is_empty()), "{:?}", pl.get("nbt").get("dt:events"));
    assert!(matches!(pl.get("nbt").get("Pos"), J::Arr(v) if matches!(v.get(1), Some(J::Num(y)) if *y == 0.0)));
}

/// FoxBehaviorGoal.hasShelter asks LevelReader.canSeeSky (the sky light 15), so a glass roof is no shelter: a fox under glass by day never
/// sleeps (n2_fox); the fox's SeekShelterGoal, FoxSearchForItemsGoal, PerchAndSearchGoal and DefendTrustedTargetGoal are registered (their draws).
#[test]
fn dt12_fox_under_glass_stays_awake() {
    let mut s = world();
    let g = s.d.bid("glass");
    for x in 15..=25 { for z in 15..=25 { s.s.set(x, 67, z, g); } }
    let id = spawn::summon(&mut s, Kind::Fox, [20.5, 64.0, 20.5]);
    for _ in 0..400 { tick(&mut s); assert!(!s.ents.get(id).map_or(false, |m| pet::fox::flag(m, pet::fox::SLEEPING)), "asleep under glass"); }
    let m = s.ents.get(id).expect("fox");
    let has = |f: &dyn Fn(&pet::fox::GF) -> bool| m.goals.list.iter().chain(m.targets.list.iter()).any(|w| matches!(&w.g, goals::G::Pet(pet::GP::Fox(x)) if f(x)));
    assert!(has(&|x| matches!(x, pet::fox::GF::Shelter { .. })) && has(&|x| matches!(x, pet::fox::GF::Perch { .. })));
    assert!(has(&|x| matches!(x, pet::fox::GF::Items)) && has(&|x| matches!(x, pet::fox::GF::Defend)));
}
