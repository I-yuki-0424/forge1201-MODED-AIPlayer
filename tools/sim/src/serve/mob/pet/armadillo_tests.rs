//! Unit U10's armadillo checks against vanilla 1.21.1 (Armadillo, ArmadilloAi). Every name carries u10fam.
use super::super::super::tests::{cmd, put as put_player, q};
use super::super::tests::flat;
use super::super::*;
use super::super::brain::{Act, Mem};
use super::armadillo::{self as arm, IDLE, ROLLING, SCARED};

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn set(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }
fn hit(s: &mut Server, id: i32, f: f32) -> f32 {
    let e = s.players[0].eid; let p = s.players[0].pos;
    let mut m = get(s, id); let h = m.hp; m.invul = 0;
    s.mob_hurt(&mut m, f, Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: Some(p), direct_vel: None });
    let d = h - m.hp; set(s, m); d
}

/// The constructor and the brain: scuteTime 6000-11999 from the mob's random, IDLE, ARMADILLO_FOOD, getMaxHeadYRot 32, the baby scale 0.6.
#[test]
fn u10fam_armadillo_spawn_and_brain() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Armadillo, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    assert!(Kind::Armadillo.implemented() && super::mine(Kind::Armadillo) && m.brain.is_some());
    let t = m.pet.as_ref().unwrap().arm.scute_time;
    assert!((6000..12000).contains(&t), "{}", t);
    assert_eq!((arm::state(&m), super::max_head_y_rot(&m)), (IDLE, 32.0));
    assert!(super::is_food(Kind::Armadillo, "spider_eye") && !super::is_food(Kind::Armadillo, "wheat"));
    s.set_baby(&mut m, true);
    assert!((m.w - 0.7 * 0.6).abs() < 1e-6, "{}", m.w);
    for _ in 0..40 { tick(&mut s); }
    assert!(s.ents.get(id).is_some());
}

/// A player's hit: DANGER_DETECTED_RECENTLY (80), rollUp (ROLLING, love reset); while scared the damage is (f - 1) / 2, the head stops
/// at the body (getMaxHeadYRot 0); ArmadilloBallUp turns ROLLING into SCARED after 10 ticks; with the player gone the armadillo unrolls
/// (UNROLLING when the memory has under 30 ticks left) and ARMADILLO_ROLLING_OUT brings it back to IDLE.
#[test]
fn u10fam_armadillo_rolls_up_and_out() {
    let mut s = world();
    put_player(&mut s, 0, 3.0, 64.0, 0.5);
    let id = spawn::summon(&mut s, Kind::Armadillo, [0.5, 64.0, 0.5]);
    for _ in 0..5 { tick(&mut s); }
    assert!(hit(&mut s, id, 1.0) > 0.0);
    let m = get(&s, id);
    assert_eq!(arm::state(&m), ROLLING);
    assert!(m.brain.as_ref().unwrap().has(Mem::DangerDetectedRecently));
    assert_eq!(super::max_head_y_rot(&m), 0.0);
    put_player(&mut s, 0, 40.0, 64.0, 0.5);
    let mut seen = vec![];
    for _ in 0..200 {
        tick(&mut s);
        let st = arm::state(&get(&s, id));
        if seen.last() != Some(&st) { seen.push(st); }
    }
    assert!(seen.contains(&SCARED), "{:?}", seen);
    assert_eq!(*seen.last().unwrap(), IDLE, "{:?}", seen);
    // scared: half of (f - 1)
    let mut m = get(&s, id);
    arm::switch_to(&mut m, SCARED);
    set(&mut s, m);
    let d = hit(&mut s, id, 5.0);
    assert!((d - 2.0).abs() < 1e-6, "{}", d);
    assert!(get(&s, id).brain.as_ref().unwrap().is_active(Act::Core));
}

/// The brush: an adult drops a scute (the brush takes 16); a baby gives none.
#[test]
fn u10fam_armadillo_brush() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Armadillo, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    s.set_baby(&mut m, false);
    set(&mut s, m);
    cmd(&mut s, "give A minecraft:brush");
    let n0 = s.s.fl.items.len();
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    assert_eq!(s.s.fl.items.len(), n0 + 1);
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.c.damage), Some(16));
    let mut out = vec![];
    arm::meta(&get(&s, id), false, &mut out);
    assert_eq!(out.len(), 1);
}
