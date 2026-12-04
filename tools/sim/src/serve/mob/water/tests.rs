//! Unit U6's checks against vanilla 1.21.1 (guardians, squids, fish, dolphins, the water navigation, the drowned's switch). Every name
//! carries u6fam.
use super::super::super::effect::Eff;
use super::super::tests::flat;
use super::super::spawn;
use super::*;
use crate::serve::tests::{cmd, q};

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
/// A pool of water from y 58 to 63 over x, z in -6..=6 (the stone dug out).
fn pool(s: &mut Server) { let w = s.d.bid("water"); for x in -6..=6 { for z in -6..=6 { for y in 58..=63 { s.s.set(x, y, z, w); } } } }
fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn put(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }
fn held(s: &Server) -> Option<(String, u32)> { s.players[0].inv[36].as_ref().map(|i| (i.id.clone(), i.n)) }

/// The family's kinds run (43 implemented in all), their classes, tags and attributes.
#[test]
fn u6fam_kinds_and_classes() {
    for k in [Kind::Guardian, Kind::ElderGuardian, Kind::Squid, Kind::GlowSquid, Kind::Cod, Kind::Salmon, Kind::Pufferfish, Kind::TropicalFish, Kind::Dolphin] {
        assert!(k.implemented() && mine(k) && Kind::of(k.name()) == Some(k) && k.family() == super::super::Fam::Water, "{:?}", k);
    }
    // unit U8's amphibians (the tadpole is an AbstractFish here too)
    for k in [Kind::Axolotl, Kind::Turtle, Kind::Frog, Kind::Tadpole] { assert!(k.implemented() && super::super::amphib::mine(k) && mine(k) == (k == Kind::Tadpole)); }
    assert!(water_animal(Kind::Dolphin) && water_animal(Kind::GlowSquid) && !water_animal(Kind::Guardian) && schooling(Kind::TropicalFish) && !schooling(Kind::Pufferfish));
    assert!(not_scary(Kind::Dolphin) && !not_scary(Kind::Drowned) && is_fish_item("cooked_salmon") && !is_fish_item("kelp"));
    assert_eq!((max_spawn_cluster(Kind::Salmon), max_spawn_cluster(Kind::Cod), max_spawn_cluster(Kind::Squid), max_spawn_cluster(Kind::Horse)), (5, 8, 4, 6));
    assert_eq!((ambient_interval(Kind::Cod), ambient_interval(Kind::Guardian), ambient_interval(Kind::Zombie)), (Some(120), Some(160), None));
    assert_eq!((bucket_kind("salmon_bucket"), bucket_item(Kind::TropicalFish), bucket_item(Kind::Dolphin)), (Some(Kind::Salmon), Some("tropical_fish_bucket"), None));
    assert!(events_only(Kind::GlowSquid) && events_only(Kind::ElderGuardian) && !events_only(Kind::Cod) && !pushed_by_fluid(Kind::Dolphin) && pushed_by_fluid(Kind::Guardian));
}

/// TropicalFish.packVariant: the pattern's packed id (base | index << 8) and the two colours; COMMON_VARIANTS' first (STRIPEY, ORANGE, GRAY).
#[test]
fn u6fam_tropical_variants() {
    assert_eq!(pack_variant(7, 1, 7), 257 | 1 << 16 | 7 << 24);
    assert_eq!(pack_variant(0, 0, 0), 0);
    assert_eq!(pack_variant(11, 15, 15), 1281 | 15 << 16 | 15 << 24);
    let (p, a, b) = COMMON[0]; assert_eq!((p, a, b), (7, 1, 7));
    let (p, a, b) = COMMON[21]; assert_eq!((p, a, b), (6, 4, 4));
    let mut s = world(); pool(&mut s);
    let id = spawn::summon(&mut s, Kind::TropicalFish, [0.5, 60.0, 0.5]);
    let m = get(&s, id);
    let v = m.wat.as_ref().unwrap().variant;
    let common = COMMON.iter().any(|&(p, a, b)| pack_variant(p, a, b) == v);
    assert!(common != m.wat.as_ref().unwrap().lone, "variant {} lone {}", v, m.wat.as_ref().unwrap().lone);
}

/// Pufferfish: the puff state machine (inflateCounter 1 -> state 1, over 40 -> 2; deflateTimer over 60 -> 1, over 100 -> 0) and the sizes 0.5 /
/// 0.7 / 1.0 of 0.7.
#[test]
fn u6fam_pufferfish_puffs() {
    let mut s = world(); pool(&mut s);
    let mut m = s.new_mob(Kind::Pufferfish, [0.5, 60.0, 0.5], 0.0);
    assert!((m.w - 0.35).abs() < 1e-6 && (m.h - 0.35).abs() < 1e-6);
    m.wat.as_mut().unwrap().inflate = 1;
    s.water_tick_pre(&mut m);
    assert_eq!((m.wat.as_ref().unwrap().puff, m.wat.as_ref().unwrap().inflate), (1, 2));
    assert!((m.w - 0.7 * 0.7).abs() < 1e-6);
    m.wat.as_mut().unwrap().inflate = 41;
    s.water_tick_pre(&mut m);
    assert_eq!(m.wat.as_ref().unwrap().puff, 2);
    assert!((m.w - 0.7).abs() < 1e-6 && (m.eye - 0.455).abs() < 1e-6);
    m.wat.as_mut().unwrap().inflate = 0; m.wat.as_mut().unwrap().deflate = 61;
    s.water_tick_pre(&mut m);
    assert_eq!(m.wat.as_ref().unwrap().puff, 1);
    m.wat.as_mut().unwrap().deflate = 101;
    s.water_tick_pre(&mut m);
    assert_eq!(m.wat.as_ref().unwrap().puff, 0);
}

/// A puffed pufferfish touching a survival player stings for 1 + state and poisons for 60 x state ticks.
#[test]
fn u6fam_pufferfish_stings_players() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Pufferfish, [1.0, 64.0, 0.5], 0.0);
    m.wat.as_mut().unwrap().puff = 2;
    s.add_mob(m);
    let hp = s.players[0].hp;
    s.water_player_tick(0);
    assert_eq!(s.players[0].hp, hp - 3.0);
    assert_eq!(s.players[0].fx.get(Eff::Poison).map(|i| (i.dur, i.amp)), Some((120, 0)));
}

/// SwimNodeEvaluator: a path through a pool reaches a target in the water; a target in the stone is not reached (the path ends at the
/// closest water node).
#[test]
fn u6fam_swim_path() {
    let mut s = world(); pool(&mut s);
    let m = s.new_mob(Kind::Cod, [-4.5, 60.0, -4.5], 0.0);
    let p = swim::find_swim_path(&s, &m, [4, 61, 4], 1).unwrap();
    assert!(p.reached && p.nodes.len() > 3, "{:?}", p.nodes.len());
    assert!(p.nodes.iter().all(|n| s.bf(n.pos()).fluid == 1));
    let p2 = swim::find_swim_path(&s, &m, [4, 50, 4], 0).unwrap();
    assert!(!p2.reached);
    assert!(swim::pathfindable_water(s.bf([0, 60, 0])) && !swim::pathfindable_water(s.bf([0, 70, 0])));
}

/// A summoned cod swims: the water navigation makes paths and FishMoveControl moves it; it never leaves the pool.
#[test]
fn u6fam_fish_swim_in_pool() {
    let mut s = world(); pool(&mut s);
    let id = spawn::summon(&mut s, Kind::Cod, [0.5, 60.0, 0.5]);
    let start = get(&s, id).pos;
    for _ in 0..400 { tick(&mut s); }
    let m = get(&s, id);
    assert!(m.alive() && m.in_water && m.air == 300);
    assert!(m.pos != start);
    assert!(m.pos[1] < 64.0 && m.pos[0].abs() < 7.0 && m.pos[2].abs() < 7.0, "{:?}", m.pos);
}

/// WaterAnimal.handleAirSupply: out of water a cod loses one air a tick and drowns at -20; a dolphin's air refills to 4800 out of water.
#[test]
fn u6fam_air_supply() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Cod, [0.5, 64.0, 0.5]);
    tick(&mut s);
    let a = get(&s, id).air;
    assert!(a < 300, "{}", a);
    tick(&mut s);
    assert_eq!(get(&s, id).air, a - 1);
    let d = spawn::summon(&mut s, Kind::Dolphin, [2.5, 64.0, 2.5]);
    let mut m = get(&s, d); m.air = 100; put(&mut s, m);
    tick(&mut s);
    assert_eq!(get(&s, d).air, 4800);
}

/// Bucketable.bucketMobPickup: a water bucket takes the fish (Health in the bucket's entity data); MobBucketItem puts water and a fish from
/// the bucket that does not despawn.
#[test]
fn u6fam_fish_bucket() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Salmon, [1.5, 64.0, 0.5]);
    cmd(&mut s, "give A minecraft:water_bucket 1");
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    assert_eq!(held(&s), Some(("salmon_bucket".into(), 1)));
    assert!(s.ents.get(id).map_or(true, |m| m.removed));
    let it = s.players[0].inv[36].clone().unwrap();
    assert_eq!(it.c.extra, vec![("bucket_entity_data".to_string(), "{Health:3.0f}".to_string())]);
    s.players[0].pitch = 90.0;
    q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":3}"#);
    assert_eq!(held(&s), Some(("bucket".into(), 1)));
    let f: Vec<Mob> = s.ents.live().filter(|m| m.kind == Kind::Salmon).cloned().collect();
    assert_eq!(f.len(), 1);
    assert!(f[0].wat.as_ref().unwrap().from_bucket && custom_persistence(&f[0]) && !remove_when_far(&f[0]));
    assert_eq!(s.s.name(0, 64, 0), "water");
}

/// Squid: the constructor reseeds the random with the id and draws tentacleSpeed; out of water it falls by gravity (x 0.98) only.
#[test]
fn u6fam_squid_seed_and_fall() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Squid, [0.5, 70.0, 0.5], 0.0);
    let mut r = JRandom::new(m.id as i64);
    let f = r.next_float();
    assert_eq!(m.wat.as_ref().unwrap().tent_speed, 1.0 / (f + 1.0) * 0.2);
    assert_eq!(m.rng.next_int_b(1 << 20), r.next_int_b(1 << 20));
    m.vel = [0.3, 0.0, 0.3];
    s.water_ai_step_post(&mut m);
    assert_eq!(m.vel, [0.0, (0.0 - 0.08) * 0.98f32 as f64, 0.0]);
}

/// Squid.hurt with an attacker squirts ink (the sound's two draws and 30 x 3 particle draws); GlowSquid goes dark for 100 ticks.
#[test]
fn u6fam_squid_ink_and_dark() {
    let mut s = world(); pool(&mut s);
    let id = spawn::summon(&mut s, Kind::GlowSquid, [0.5, 60.0, 0.5]);
    let mut m = get(&s, id);
    let mut r = m.rng.clone();
    let e = s.players[0].eid;
    let src = Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: Some(s.players[0].pos), direct_vel: None };
    assert!(s.mob_hurt(&mut m, 1.0, src));
    assert_eq!(m.wat.as_ref().unwrap().dark, 100);
    // LivingEntity.hurt's hurt sound (2), then the ink's sound (2) and particles (90)
    for _ in 0..94 { r.next_float(); }
    assert_eq!(m.rng.next_int_b(1000), r.next_int_b(1000));
}

/// GuardianAttackGoal.tick: attackTime 0 sets the laser target (entity event 21); at the attack duration the target takes 1 (+2 hard) of
/// indirect magic, then the melee damage 6 counts only its excess over the 1 inside the invulnerability window; the target is dropped.
#[test]
fn u6fam_guardian_laser() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Guardian, [4.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    let e = s.players[0].eid;
    m.target = Some(e);
    let mut t = -1;
    s.guardian_attack_tick(&mut m, &mut t);
    assert_eq!((t, m.wat.as_ref().unwrap().attack_target), (0, e));
    assert!(s.ents.ev.iter().any(|v| matches!(v, super::super::track::Ev::Status(i, 21) if *i == id)));
    let hp = s.players[0].hp;
    t = 79;
    s.guardian_attack_tick(&mut m, &mut t);
    assert_eq!(s.players[0].hp, hp - 1.0 - (6.0 - 1.0));
    assert!(m.target.is_none());
}

/// Guardian.hurt: a direct living attacker takes 2 thorns while the spikes are out (not moving); not while moving.
#[test]
fn u6fam_guardian_spikes() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Guardian, [1.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    let e = s.players[0].eid;
    let src = Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: Some(s.players[0].pos), direct_vel: None };
    let hp = s.players[0].hp;
    s.water_hurt_pre(&mut m, &src);
    assert_eq!(s.players[0].hp, hp - 2.0);
    s.players[0].invulnerable_time = 0;
    set_moving(&mut m, true);
    s.water_hurt_pre(&mut m, &src);
    assert_eq!(s.players[0].hp, hp - 2.0);
    // the stroll goal was triggered
    assert!(m.goals.list.iter().any(|w| matches!(w.g, G::Water(GW::Swim { force: true, .. }))));
}

/// ElderGuardian.customServerAiStep: Mining Fatigue III for 6000 ticks to a survival player within 50 when (tickCount + id) % 1200 == 0,
/// then restrictTo its cell with radius 16; persistent.
#[test]
fn u6fam_elder_curse() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::ElderGuardian, [10.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    assert!(m.persistent);
    m.tick_count = 1200 - m.id.rem_euclid(1200);
    s.water_custom_step(&mut m);
    assert_eq!(s.players[0].fx.get(Eff::MiningFatigue).map(|i| (i.dur, i.amp)), Some((6000, 2)));
    assert_eq!(m.wat.as_ref().unwrap().restrict, Some((m.cell(), 16)));
    assert!(within_restriction(&m, m.cell()) && !within_restriction(&m, [m.cell()[0] + 16, m.cell()[1], m.cell()[2]]));
}

/// The spawn rules: checkSurfaceWaterAnimalSpawnRules (13 below sea level up to it, water below, water above), checkGlowSquidSpawnRules
/// (33 below sea level, dark, in water), IN_WATER placement.
#[test]
fn u6fam_spawn_rules() {
    let mut s = world(); pool(&mut s);
    assert_eq!(spawn_rules(&mut s, Kind::Cod, [0, 60, 0], "natural"), Some(true));
    assert_eq!(spawn_rules(&mut s, Kind::Cod, [0, 63, 0], "natural"), Some(false));
    assert_eq!(spawn_rules(&mut s, Kind::Squid, [0, 58, 0], "natural"), Some(false));
    assert_eq!(spawn_rules(&mut s, Kind::Zombie, [0, 60, 0], "natural"), None);
    assert_eq!(spawn_rules(&mut s, Kind::GlowSquid, [0, 60, 0], "natural"), Some(false));
    assert_eq!((placement(&s, Kind::Dolphin, [0, 60, 0]), placement(&s, Kind::Dolphin, [0, 64, 0]), placement(&s, Kind::Zombie, [0, 60, 0])), (Some(true), Some(false), None));
    let m = s.new_mob(Kind::Guardian, [0.5, 60.0, 0.5], 0.0);
    assert!(walk_target(&mut s, &m, [0, 60, 0]).unwrap() >= 9.5);
    assert_eq!(walk_target(&mut s, &m, [0, 64, 0]), None);
}

/// Drowned.updateSwimming: in water and searching for land it takes its water navigation (the ground one kept aside), back on land the
/// ground one with its own path again.
#[test]
fn u6fam_drowned_navigation_switch() {
    let mut s = world(); pool(&mut s);
    let mut m = s.new_mob(Kind::Drowned, [0.5, 60.0, 0.5], 0.0);
    assert_eq!(m.wat.as_ref().unwrap().navk, NavK::Ground);
    m.nav.speed = 0.7;
    s.water_drowned_switch(&mut m, true);
    assert_eq!((m.wat.as_ref().unwrap().navk, m.nav.speed), (NavK::Water, 0.0));
    assert!(s.water_nav_kind(&m).is_some());
    s.water_drowned_switch(&mut m, false);
    assert_eq!((m.wat.as_ref().unwrap().navk, m.nav.speed), (NavK::Ground, 0.7));
}

/// Schooling: the second cod of a pack follows the first (SchoolSpawnGroupData), the leader's school grows; stopFollowing shrinks it.
#[test]
fn u6fam_schooling() {
    let mut s = world(); pool(&mut s);
    let mut g = None;
    let mut a = s.new_mob(Kind::Cod, [0.5, 60.0, 0.5], 0.0);
    s.finalize_spawn(&mut a, "natural", &mut g);
    let la = s.add_mob(a);
    let mut b = s.new_mob(Kind::Cod, [1.5, 60.0, 0.5], 0.0);
    s.finalize_spawn(&mut b, "natural", &mut g);
    assert_eq!(b.wat.as_ref().unwrap().leader, Some(la));
    assert_eq!(get(&s, la).wat.as_ref().unwrap().school, 2);
    s.stop_following(&mut b);
    assert_eq!((b.wat.as_ref().unwrap().leader, get(&s, la).wat.as_ref().unwrap().school), (None, 1));
}

/// Dolphin.mobInteract: a fish item sets GOT_FISH and is used up; the treasure goal then gives up (no structure search) and forgets it.
#[test]
fn u6fam_dolphin_fish() {
    let mut s = world(); pool(&mut s);
    let id = spawn::summon(&mut s, Kind::Dolphin, [1.5, 62.0, 0.5]);
    assert_eq!(get(&s, id).air, 4800);
    cmd(&mut s, "give A minecraft:cod 2");
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    assert_eq!(held(&s), Some(("cod".into(), 1)));
    assert!(get(&s, id).wat.as_ref().unwrap().got_fish);
    for _ in 0..4 { tick(&mut s); }
    assert!(!get(&s, id).wat.as_ref().unwrap().got_fish);
}

/// SmoothSwimmingMoveControl: in water the speed is speed x 0.02 and the pitch turns at most 5 a tick; FishMoveControl lerps the speed by
/// 0.125 and rises 0.005 with its eyes in water.
#[test]
fn u6fam_move_controls() {
    let mut s = world(); pool(&mut s);
    let mut d = s.new_mob(Kind::Dolphin, [0.5, 60.0, 0.5], 0.0);
    d.in_water = true;
    d.nav.path = Some(swim::find_swim_path(&s, &d, [4, 59, 4], 0).unwrap());
    goals::set_wanted(&mut d, [4.5, 55.0, 4.5], 1.0);
    swim::smooth_swimming_move_control(&mut d, 85, 10, 0.02, 0.1, true);
    assert_eq!(d.speed, (1.0 * d.a.speed.value()) as f32 * 0.02);
    assert_eq!(d.pitch, 5.0);
    assert!(d.vel[1] == 0.005);
    let mut f = s.new_mob(Kind::Cod, [0.5, 60.0, 0.5], 0.0);
    f.eye_water = true;
    f.nav.path = d.nav.path.clone();
    goals::set_wanted(&mut f, [4.5, 60.0, 4.5], 1.0);
    swim::fish_move_control(&mut f);
    assert_eq!(f.speed, 0.125 * f.a.speed.value() as f32);
    assert_eq!(f.vel[1], 0.005);
}
