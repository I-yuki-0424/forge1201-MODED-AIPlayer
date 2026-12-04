//! Unit U10's panda checks against vanilla 1.21.1 (Panda). Every name carries u10fam.
use super::super::super::tests::{cmd, q};
use super::super::tests::flat;
use super::super::*;
use super::panda::{self as pa, AGGRESSIVE, BROWN, LAZY, NORMAL, WEAK, WORRIED};

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn set(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }

/// Gene.getRandom's table and getVariantFromGenes (brown and weak recessive), setAttributes (weak 10 health, lazy 0.07 speed).
#[test]
fn u10fam_panda_genes() {
    let mut r = crate::jrand::JRandom::new(7);
    let mut c = r.clone();
    for _ in 0..50 {
        let i = c.next_int_b(16);
        let want = match i { 0 => LAZY, 1 => WORRIED, 2 => 3, 4 => AGGRESSIVE, 3 | 5..=8 => WEAK, 9 | 10 => BROWN, _ => NORMAL };
        assert_eq!(pa::random_gene(&mut r), want);
    }
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Panda, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    pa::set_genes(&mut m, BROWN, NORMAL); assert_eq!(pa::variant(&m), NORMAL);
    pa::set_genes(&mut m, BROWN, BROWN); assert_eq!(pa::variant(&m), BROWN);
    pa::set_genes(&mut m, LAZY, WEAK); assert_eq!(pa::variant(&m), LAZY);
    assert!(m.can_pick_up && super::is_food(Kind::Panda, "bamboo"));
    let mut out = vec![];
    pa::meta(&m, false, &mut out);
    assert_eq!(out.len(), 6);
    for _ in 0..40 { tick(&mut s); }
    assert!(s.ents.get(id).is_some());
}

/// A worried panda sits in thunder (unit U9's weather) and cannot act; feeding bamboo to an adult not in love makes it sit and eat;
/// a bamboo item on the ground goes into the main hand (Mob.aiStep's pickup, PANDA_ITEMS).
#[test]
fn u10fam_panda_thunder_sit_and_eat() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Panda, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    s.set_baby(&mut m, false);
    pa::set_genes(&mut m, WORRIED, WORRIED);
    set(&mut s, m);
    s.s.rt.wx.load(0, 100000, true, 100000, true);
    tick(&mut s);
    let m = get(&s, id);
    assert!(pa::scared(&s, &m) && pa::flag(&m, pa::SIT) && !pa::can_perform(&s, &m));
    // no thunder: a normal adult in love already takes the bamboo to eat
    s.s.rt.wx.load(0, 0, false, 0, false);
    let mut m = get(&s, id);
    pa::set_genes(&mut m, NORMAL, NORMAL);
    super::st(&mut m).panda.flags = 0; super::st(&mut m).panda.eat = 0;
    m.own.in_love = 100;
    set(&mut s, m);
    tick(&mut s);
    cmd(&mut s, "give A minecraft:bamboo 2");
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    let m = get(&s, id);
    assert_eq!(m.equip[0].as_ref().map(|i| i.id.as_str()), Some("bamboo"));
    assert!(pa::flag(&m, pa::SIT) && pa::eating(&m));
    // pickup: an empty-handed panda takes the bamboo item beside it
    let mut m = get(&s, id);
    m.equip[0] = None; super::st(&mut m).panda.flags = 0; super::st(&mut m).panda.eat = 0;
    set(&mut s, m);
    let _ = crate::fluid::spawn(&mut s.s, "bamboo", 1, [1.0, 64.0, 0.5], [0.0; 3], 0);
    for _ in 0..3 { tick(&mut s); }
    assert_eq!(get(&s, id).equip[0].as_ref().map(|i| i.id.as_str()), Some("bamboo"));
}

/// The roll: the first tick pushes 0.2 along the yaw with 0.27 up; it ends after 32 ticks.
#[test]
fn u10fam_panda_roll() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Panda, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    s.set_baby(&mut m, false);
    m.yaw = 0.0; m.vel = [0.0; 3];
    super::st(&mut m).panda.flags = pa::ROLL;
    s.panda_tick(&mut m);
    assert!((m.vel[2] - 0.2f32 as f64).abs() < 1e-6 && (m.vel[1] - 0.27).abs() < 1e-9, "{:?}", m.vel);
    for _ in 0..32 { s.panda_tick(&mut m); }
    assert!(!pa::flag(&m, pa::ROLL));
}
