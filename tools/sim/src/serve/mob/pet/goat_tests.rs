//! Unit U10's goat checks against vanilla 1.21.1 (Goat, GoatAi, LongJumpUtil, RamTarget, PrepareRamNearestTarget). Every name carries u10fam.
use super::super::super::tests::{cmd, put as put_player, q};
use super::super::tests::flat;
use super::super::*;
use super::super::brain::{behavior::Task, Mem, MemVal};
use super::goat;

fn tick(s: &mut Server) { super::super::super::tests::q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn set(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }

/// Goat.finalizeSpawn through /summon: the brain with GoatAi.initMemories (long jump 600-1200, ram 600-6000), an adult's attack damage 2,
/// the horns (one lost 1 in 10), the powder snow maluses; a kid has 1 and no horns (ageBoundaryReached).
#[test]
fn u10fam_goat_spawn_and_brain() {
    let mut s = world();
    assert!(Kind::Goat.implemented() && super::mine(Kind::Goat));
    let id = spawn::summon(&mut s, Kind::Goat, [0.5, 64.0, 0.5]);
    let m = get(&s, id);
    let br = m.brain.as_ref().unwrap();
    let int = |k: Mem| match br.get(k) { Some(MemVal::Int(i)) => *i, _ => -1 };
    assert!((600..=1200).contains(&int(Mem::LongJumpCooldownTicks)) && (600..=6000).contains(&int(Mem::RamCooldownTicks)), "{} {}", int(Mem::LongJumpCooldownTicks), int(Mem::RamCooldownTicks));
    assert_eq!(m.a.damage.base, if m.baby { 1.0 } else { 2.0 });
    assert_eq!(m.malus[blocks::Pt::PowderSnow as usize], Some(-1.0));
    let mut k = m.clone();
    s.set_baby(&mut k, true);
    assert_eq!((goat::horns(&k), k.a.damage.base), ((false, false), 1.0));
    s.set_baby(&mut k, false);
    assert_eq!((goat::horns(&k), k.a.damage.base), ((true, true), 2.0));
    assert!(super::is_food(Kind::Goat, "wheat") && !super::is_food(Kind::Goat, "carrot"));
    for _ in 0..40 { tick(&mut s); }
    assert!(s.ents.get(id).is_some());
}

/// LongJumpUtil.calculateJumpVectorForAngle: a flat jump three ahead fits under 1.5 x 0.95 with a rising start; a wall in the way or a
/// target out of reach gives none.
#[test]
fn u10fam_goat_long_jump_vector() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Goat, [0.5, 64.0, 0.5]);
    let m = get(&s, id);
    let v = goat::jump_vector(&s, &m, [3.5, 64.5, 0.5], 1.5, 65).unwrap();
    assert!(v[1] > 0.0 && v[0] > 0.0 && v[2].abs() < 1e-9);
    assert!((v[0] * v[0] + v[1] * v[1]).sqrt() <= 1.5 * 0.95 + 1e-9);
    assert!(goat::jump_vector(&s, &m, [0.5, 84.5, 6.5], 1.5, 80).is_none());
    cmd(&mut s, "fill 2 64 -1 2 70 1 minecraft:stone");
    assert!(goat::jump_vector(&s, &m, [3.5, 64.5, 0.5], 1.5, 65).is_none());
}

/// Goat.dropHorn: one horn at a time (the goat's random when both), a goat horn item, none left after two; milking an adult.
#[test]
fn u10fam_goat_horns_and_milk() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Goat, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    s.set_baby(&mut m, false);
    let n0 = s.s.fl.items.len();
    assert!(s.goat_drop_horn(&mut m));
    let (l, r) = goat::horns(&m);
    assert!(l ^ r);
    assert!(s.goat_drop_horn(&mut m) && !s.goat_drop_horn(&mut m));
    assert_eq!(s.s.fl.items.len(), n0 + 2);
    assert!(goat::snaps_horn("oak_log") && goat::snaps_horn("packed_ice") && !goat::snaps_horn("dirt"));
    set(&mut s, m);
    cmd(&mut s, "give A minecraft:bucket");
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.id.clone()), Some("milk_bucket".to_string()));
}

/// PrepareRamNearestTarget.calculateRammingStartPosition: walkable cells in the four horizontal lines (north, east, south, west) up to 7 from
/// the target, at least 4 away, the one nearest the goat that a path reaches.
#[test]
fn u10fam_goat_ram_start_position() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Goat, [8.5, 64.0, 0.5]);
    for _ in 0..5 { tick(&mut s); }
    let mut m = get(&s, id);
    assert!(m.ground, "{:?}", m.pos);
    m.pos = [8.5, 64.0, 0.5];
    assert_eq!(goat::start_position(&mut s, &mut m, [0, 64, 0]), Some([7, 64, 0]));
    cmd(&mut s, "fill 4 64 -1 4 65 1 minecraft:stone");
    // east is cut at 3 (too short): the nearest of north / south
    let p = goat::start_position(&mut s, &mut m, [0, 64, 0]).unwrap();
    assert!(p == [0, 64, -7] || p == [0, 64, 7], "{:?}", p);
}

/// RamTarget.tick: a target inside the goat's box takes the attack damage as mob_attack_no_aggro and the knockback (clamp(speed x 1.65,
/// 0.2, 3) x 2.5 away from the goat); then event 59, the cooldown (600-6000) and no ram target.
#[test]
fn u10fam_goat_ram_hits() {
    let mut s = world();
    put_player(&mut s, 0, 1.0, 64.0, 0.5);
    let id = spawn::summon(&mut s, Kind::Goat, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    s.set_baby(&mut m, false);
    let mut br = m.brain.take().unwrap();
    br.put(Mem::RamTarget, MemVal::Vec3([4.0, 64.0, 0.0]));
    let mut r = goat::Ram { dir: [0.0; 3] };
    r.start(&mut s, &mut m, &mut br, 0);
    assert_eq!(r.dir, [-1.0, 0.0, 0.0]);
    let hp = s.players[0].hp;
    r.tick(&mut s, &mut m, &mut br, 1);
    assert!(s.players[0].hp < hp);
    assert!(!br.has(Mem::RamTarget) && matches!(br.get(Mem::RamCooldownTicks), Some(MemVal::Int(i)) if (600..=6000).contains(i)));
    let e = s.players[0].eid;
    assert!(s.ents.ev.iter().any(|v| matches!(v, track::Ev::Velocity(i, v) if *i == e && v[0] > 0.0)));
}

/// The goat's hooks into the shared mob code: getMaxHeadYRot 15, calculateFallDamage - 10, the entity data (17 screaming, 18 / 19 the horns),
/// LONG_JUMPING dimensions (0.9 x 1.3 x 0.7) while mid-jump, discardFriction.
#[test]
fn u10fam_goat_hooks_and_data() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Goat, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    s.set_baby(&mut m, false);
    assert_eq!((super::max_head_y_rot(&m), super::fall_reduction(Kind::Goat), super::fall_reduction(Kind::Cow)), (15.0, 10, 0));
    let mut out = vec![];
    goat::meta(&m, false, &mut out);
    assert_eq!(out.len(), 3);
    assert!(!super::discard_friction(&m));
    super::st(&mut m).goat.discard_friction = true;
    assert!(super::discard_friction(&m));
    // the walk: a goat strolls on its own without leaving the ground for long
    for _ in 0..200 { tick(&mut s); }
    let g = get(&s, id);
    assert!(g.alive() && g.pos[1] >= 63.9, "{:?}", g.pos);
}
