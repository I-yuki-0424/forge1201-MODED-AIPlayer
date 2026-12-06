//! Unit U2's checks of the horse family against vanilla 1.21.1 (AbstractHorse, Horse, Donkey, Mule, Llama, Camel).
use super::super::super::tests::{cmd, q};
use super::super::tests::flat;
use super::super::*;
use super::*;

fn add(s: &mut Server, k: Kind, x: f64, z: f64) -> i32 { let mut m = s.new_mob(k, [x, 64.0, z], 0.0); m.ground = true; s.add_mob(m) }
fn interact(s: &mut Server, id: i32) { q(s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id)); }
fn tick(s: &mut Server, n: usize) { for _ in 0..n { q(s, r#"{"op":"tick"}"#); } }
fn tame(s: &mut Server, id: i32) { let m = s.ents.get_mut(id).unwrap(); set_flag(m, TAME, true); }

/// AbstractHorse.finalizeSpawn: Horse.randomizeAttributes (15 + nextInt(8) + nextInt(9) health, the speed and jump from three doubles each),
/// the variant (7) and markings (5); the health is the new maximum; a herd shares its variant.
#[test]
fn a_spawned_horse_has_random_attributes_u2fam() {
    let mut s = flat(3);
    for _ in 0..20 {
        let id = spawn::summon(&mut s, Kind::Horse, [2.5, 64.0, 2.5]);
        let m = s.ents.get(id).unwrap();
        let hp = m.a.max_health.base;
        // the health stays at the constructor's 53 until the first tick's refreshDirtyAttributes (the real server saves 53: unit DT8)
        assert!((15.0..=30.0).contains(&hp) && hp.fract() == 0.0 && m.hp == 53.0, "{}", hp);
        assert!((min_speed()..=max_speed()).contains(&m.a.speed.base), "{}", m.a.speed.base);
        assert!((min_jump()..=max_jump()).contains(&m.a.jump.base), "{}", m.a.jump.base);
        let v = m.hb.as_ref().unwrap().variant;
        assert!((v & 0xFF) < 7 && (v >> 8) < 5, "{}", v);
    }
    let mut g = None;
    let mut a = s.new_mob(Kind::Horse, [0.0; 3], 0.0); s.finalize_spawn(&mut a, "natural", &mut g);
    let mut b = s.new_mob(Kind::Horse, [0.0; 3], 0.0); s.finalize_spawn(&mut b, "natural", &mut g);
    assert_eq!(a.hb.as_ref().unwrap().variant & 0xFF, b.hb.as_ref().unwrap().variant & 0xFF, "HorseGroupData");
    assert_eq!(max_spawn_cluster(Kind::Horse), 6);
    assert_eq!(max_spawn_cluster(Kind::Cow), 4);
}
/// AbstractHorse.createOffspringAttribute: the parents' mean plus their spread (plus 0.3 of the range) times (three doubles / 3 - 0.5),
/// folded back into the range; the extremes as Java's float constants give them.
#[test]
fn offspring_attributes_follow_the_formula_u2fam() {
    assert_eq!((min_jump(), max_jump()), (0.4f32 as f64, 1.0));
    assert_eq!((min_speed(), max_speed()), ((0.45f32 as f64 * 0.25) as f32 as f64, 0.3375f32 as f64));
    let mut r = crate::jrand::JRandom::new(42);
    let mut c = crate::jrand::JRandom::new(42);
    let k = (c.next_double() + c.next_double() + c.next_double()) / 3.0 - 0.5;
    let want = 25.0 + (10.0 + 0.15 * 15.0 * 2.0) * k;
    assert_eq!(offspring_attribute(20.0, 30.0, 15.0, 30.0, &mut r), want);
    // past the top it folds back
    let mut r = crate::jrand::JRandom::new(7);
    let v = offspring_attribute(30.0, 30.0, 15.0, 30.0, &mut r);
    assert!(v <= 30.0 && v >= 30.0 - 4.5 * 0.5, "{}", v);
}
/// Riding an untamed horse: RunAroundLikeCrazyGoal rolls 1 in 25 a tick of the goal; nextInt(maxTemper) < temper tames it (owner, flag,
/// event 7). With a full temper the first roll tames.
#[test]
fn riding_tames_a_horse_with_temper_u2fam() {
    let mut s = flat(3);
    let h = add(&mut s, Kind::Horse, 1.5, 0.5);
    interact(&mut s, h);
    let eid = s.players[0].eid;
    assert_eq!(s.vehicle_id(eid), Some(h));
    s.ents.get_mut(h).unwrap().hb.as_mut().unwrap().temper = 100;
    let mut tamed_at = None;
    for t in 0..2000 { tick(&mut s, 1); if tamed(s.ents.get(h).unwrap()) { tamed_at = Some(t); break; } }
    assert!(tamed_at.is_some());
    assert_eq!(s.ents.get(h).unwrap().hb.as_ref().unwrap().owner, Some(eid));
}
/// AbstractHorse.handleEating: an untamed horse eats wheat (+3 temper, mouth open), a tame adult at full health falls in love with a
/// golden carrot; a non-food item makes an untamed horse rear (makeMad).
#[test]
fn feeding_horses_temper_and_love_u2fam() {
    let mut s = flat(3);
    let h = add(&mut s, Kind::Horse, 1.5, 0.5);
    cmd(&mut s, "give A minecraft:wheat 1");
    interact(&mut s, h);
    let m = s.ents.get(h).unwrap();
    assert_eq!((m.hb.as_ref().unwrap().temper, flag(m, MOUTH)), (3, true));
    cmd(&mut s, "give A minecraft:stick 1");
    interact(&mut s, h);
    assert!(flag(s.ents.get(h).unwrap(), STANDING), "makeMad rears");
    tick(&mut s, 25);
    tame(&mut s, h);
    cmd(&mut s, "clear A");
    cmd(&mut s, "give A minecraft:golden_carrot 1");
    interact(&mut s, h);
    assert_eq!(s.ents.get(h).unwrap().own.in_love, 600);
}
/// A tame horse takes a saddle (SADDLE flag), then is ridden and controlled by the player; the jump bar (player command 5) rears it.
#[test]
fn saddled_horse_is_controlled_and_rears_on_the_jump_bar_u2fam() {
    let mut s = flat(3);
    let h = add(&mut s, Kind::Horse, 1.5, 0.5);
    tame(&mut s, h);
    cmd(&mut s, "give A minecraft:saddle 1");
    interact(&mut s, h);
    assert!(saddled(s.ents.get(h).unwrap()));
    interact(&mut s, h);
    let eid = s.players[0].eid;
    assert_eq!(s.controlling_passenger(h), Some(eid));
    q(&mut s, r#"{"op":"action","p":"A","a":5,"data":50}"#);
    assert!(flag(s.ents.get(h).unwrap(), STANDING));
    let meta = meta(s.ents.get(h).unwrap(), true);
    assert!(meta.iter().any(|e| e.at(0).f() == 17.0 && e.at(2).f() as i64 == (TAME | SADDLE | STANDING) as i64), "{:?}", meta);
}
/// AbstractChestedHorse: a tame donkey takes a chest (15 slots more); a horse and a donkey make a mule with inherited attributes.
#[test]
fn donkey_chest_and_mules_u2fam() {
    let mut s = flat(3);
    let d = add(&mut s, Kind::Donkey, 1.5, 0.5);
    tame(&mut s, d);
    cmd(&mut s, "give A minecraft:chest 1");
    interact(&mut s, d);
    let m = s.ents.get(d).unwrap();
    assert!(m.hb.as_ref().unwrap().chest);
    assert_eq!(m.hb.as_ref().unwrap().inv.len(), 16);
    let mut a = s.new_mob(Kind::Horse, [0.0; 3], 0.0);
    let mut b = s.new_mob(Kind::Donkey, [0.0; 3], 0.0);
    let c = s.horse_offspring(&mut a, &mut b).unwrap();
    assert_eq!(c.kind, Kind::Mule);
    assert!((MIN_HEALTH..=MAX_HEALTH).contains(&c.a.max_health.base));
    // canMate: tame, adult, full health, in love; mules never
    for m in [&mut a, &mut b] { set_flag(m, TAME, true); m.own.in_love = 100; }
    assert!(can_mate(&s, &a, &b));
    let mut mule = s.new_mob(Kind::Mule, [0.0; 3], 0.0); set_flag(&mut mule, TAME, true); mule.own.in_love = 100;
    assert!(!can_mate(&s, &mule, &b));
}
/// Llama: strength 1 + nextInt(3) (5 with 4 %), a variant of 4; it spits at its target (LlamaSpit: 1 damage) and stops its hurt-by goal.
#[test]
fn llamas_have_strength_and_spit_u2fam() {
    let mut s = flat(3);
    for _ in 0..10 {
        let id = spawn::summon(&mut s, Kind::Llama, [2.5, 64.0, 2.5]);
        let h = s.ents.get(id).unwrap().hb.clone().unwrap();
        assert!((1..=5).contains(&h.strength) && (0..4).contains(&h.variant));
    }
    let mut s = flat(3);
    let l = add(&mut s, Kind::Llama, 6.5, 0.5);
    let z = add(&mut s, Kind::Zombie, 0.5, 0.5);
    s.ents.get_mut(l).unwrap().target = Some(z);
    let hp = s.ents.get(z).unwrap().hp;
    let mut spat = false;
    for _ in 0..200 { tick(&mut s, 1); if !s.ents.spits.is_empty() { spat = true; } if s.ents.get(z).map_or(true, |m| m.hp < hp) { break; } }
    assert!(spat, "no spit");
    assert!(s.ents.get(z).map_or(true, |m| m.hp <= hp - 1.0 + 1e-6 || m.hp < hp));
}
/// Camel: sitDown makes LAST_POSE_CHANGE_TICK negative (the sitting box 0.945 high), refuseToMove through the 40-tick transition; standUp
/// takes 52; standUpInstantly none. Two riders fit; the jump bar dashes (cooldown 55).
#[test]
fn camel_sits_stands_and_dashes_u2fam() {
    let mut s = flat(3);
    let c = add(&mut s, Kind::Camel, 2.5, 0.5);
    let mut m = s.ents.get(c).cloned().unwrap();
    s.camel_sit_down(&mut m);
    assert!(camel::sitting(&m) && camel::refuse_to_move(&m));
    assert!((m.h - (2.375 - 1.43)).abs() < 1e-6);
    s.camel_stand_up_instantly(&mut m);
    assert!(!camel::sitting(&m) && !camel::refuse_to_move(&m));
    *s.ents.get_mut(c).unwrap() = m;
    assert_eq!(s.fam_can_add_passenger(c, 2), Some(true));
    assert_eq!(s.fam_can_add_passenger(c, 3), Some(false));
    cmd(&mut s, "give A minecraft:saddle 1");
    interact(&mut s, c);
    assert!(saddled(s.ents.get(c).unwrap()), "a camel is always tame");
    interact(&mut s, c);
    tick(&mut s, 1);
    q(&mut s, r#"{"op":"action","p":"A","a":5,"data":80}"#);
    let h = s.ents.get(c).unwrap().hb.clone().unwrap();
    assert!(h.dash && h.dash_cooldown == 55, "{} {} {:?} {:?} {}", h.dash, h.dash_cooldown, s.vehicle_id(s.players[0].eid), s.controlling_passenger(c), can_jump(s.ents.get(c).unwrap()));
}
/// Camel brain: a camel with a cactus-holding player near is tempted (TEMPTING_PLAYER, IS_TEMPTED) and walks to it.
#[test]
fn camels_follow_cactus_u2fam() {
    let mut s = flat(3);
    let c = add(&mut s, Kind::Camel, 6.5, 0.5);
    cmd(&mut s, "give A minecraft:cactus 1");
    let d0 = s.ents.get(c).unwrap().pos[0];
    tick(&mut s, 120);
    let m = s.ents.get(c).unwrap();
    let br = m.brain.as_ref().unwrap();
    assert!(br.has(brain::Mem::TemptingPlayer));
    assert!(m.pos[0] < d0, "walks towards the player: {} -> {}", d0, m.pos[0]);
}
/// Two tame horses at full health fed golden carrots breed (BreedGoal with the AbstractHorse partner class): a foal with attributes inside
/// the ranges; both parents age 6000.
#[test]
fn tame_horses_breed_a_foal_u2fam() {
    let mut s = flat(3);
    let a = add(&mut s, Kind::Horse, 3.5, 3.5);
    let b = add(&mut s, Kind::Horse, 5.5, 3.5);
    for id in [a, b] { tame(&mut s, id); let m = s.ents.get_mut(id).unwrap(); m.a.max_health.base = 20.0; m.hp = 20.0; }
    cmd(&mut s, "give A minecraft:golden_carrot 2");
    for id in [a, b] { s.players[0].pos = [s.ents.get(id).unwrap().pos[0] - 1.0, 64.0, 3.5]; interact(&mut s, id); }
    assert!(s.ents.get(a).unwrap().own.in_love > 0 && s.ents.get(b).unwrap().own.in_love > 0, "{} {} {:?} {:?}", s.ents.get(a).unwrap().own.in_love, s.ents.get(b).unwrap().own.in_love, s.players[0].inv[36], s.vehicle_id(s.players[0].eid));
    let mut born = false;
    for _ in 0..400 { tick(&mut s, 1); if s.ents.count() == 3 { born = true; break; } }
    assert!(born);
    let f = s.ents.live().find(|m| m.id != a && m.id != b).unwrap();
    assert!(f.kind == Kind::Horse && f.baby && (MIN_HEALTH..=MAX_HEALTH).contains(&f.a.max_health.base));
    assert!((min_speed()..=max_speed()).contains(&f.a.speed.base) && (min_jump()..=max_jump()).contains(&f.a.jump.base));
    let age = s.ents.get(a).unwrap().own.age; assert!((5990..=6000).contains(&age), "{}", age);
}
/// isImmobile: a grazing (eating) horse runs no AI and takes no input; the flag drops after 50 ticks (eatingCounter).
#[test]
fn an_eating_horse_is_immobile_u2fam() {
    let mut s = flat(3);
    let h = add(&mut s, Kind::Horse, 4.5, 4.5);
    set_flag(s.ents.get_mut(h).unwrap(), EATING, true);
    assert!(immobile(s.ents.get(h).unwrap()));
    let mut cleared = None;
    for t in 1..=60 { tick(&mut s, 1); if !flag(s.ents.get(h).unwrap(), EATING) { cleared = Some(t); break; } }
    assert_eq!(cleared, Some(51));
}
/// Llama: carpets are its body item (isBodyArmorItem), horse armour is not; a trader llama's despawn delay counts down from 47999.
#[test]
fn llama_carpets_and_trader_llama_despawn_u2fam() {
    let mut s = flat(3);
    let l = add(&mut s, Kind::Llama, 1.5, 0.5);
    tame(&mut s, l);
    cmd(&mut s, "give A minecraft:iron_horse_armor 1");
    interact(&mut s, l);
    assert!(s.ents.get(l).unwrap().hb.as_ref().unwrap().body.is_none());
    let eid = s.players[0].eid;
    q(&mut s, r#"{"op":"action","p":"A","a":0}"#);
    q(&mut s, r#"{"op":"steer","p":"A","sideways":0,"forward":0,"jump":false,"sneak":true}"#);
    tick(&mut s, 1);
    assert_eq!(s.vehicle_id(eid), None, "sneaking dismounts");
    q(&mut s, r#"{"op":"action","p":"A","a":1}"#);
    cmd(&mut s, "clear A");
    cmd(&mut s, "give A minecraft:red_carpet 1");
    interact(&mut s, l);
    assert_eq!(s.ents.get(l).unwrap().hb.as_ref().unwrap().body.as_ref().map(|i| i.id.clone()), Some("red_carpet".to_string()));
    let t = add(&mut s, Kind::TraderLlama, 6.5, 6.5);
    assert_eq!(s.ents.get(t).unwrap().hb.as_ref().unwrap().despawn_delay, 47999);
    tick(&mut s, 10);
    assert_eq!(s.ents.get(t).unwrap().hb.as_ref().unwrap().despawn_delay, 47989);
}
/// AbstractHorse.causeFallDamage: ceil((fall - 6) x 0.5) to the horse and to its rider.
#[test]
fn a_falling_horse_hurts_its_rider_u2fam() {
    let mut s = flat(3);
    let h = add(&mut s, Kind::Horse, 1.5, 0.5);
    interact(&mut s, h);
    let (hp_h, hp_p) = (s.ents.get(h).unwrap().hp, s.players[0].hp);
    let mut m = s.ents.get(h).cloned().unwrap();
    s.horse_fall_damage(&mut m, 16.0, 1.0);
    assert_eq!(m.hp, hp_h - 5.0);
    assert_eq!(s.players[0].hp, hp_p - 5.0);
}
/// Riding seats: a horse's rider sits at 1.44375 (a foal's at (1.6 + 0.125) / 2), a llama's 0.3 back, a pig's at 0.86875.
#[test]
fn passenger_points_of_the_kinds_u2fam() {
    let mut s = flat(3);
    let h = add(&mut s, Kind::Horse, 1.5, 0.5);
    let l = add(&mut s, Kind::Llama, 4.5, 0.5);
    let p = add(&mut s, Kind::Pig, 7.5, 0.5);
    assert_eq!(s.fam_passenger_point(h, 0, 0), Some([0.0, 1.44375f32 as f64, 0.0]));
    let q = s.fam_passenger_point(l, 0, 0).unwrap();
    assert!((q[1] - 1.37f32 as f64).abs() < 1e-9 && (q[2] + 0.3f32 as f64).abs() < 1e-6, "{:?}", q);
    assert_eq!(s.fam_passenger_point(p, 0, 0), Some([0.0, 0.86875f32 as f64, 0.0]));
    let mut m = s.ents.get(h).cloned().unwrap(); s.set_age(&mut m, -24000); *s.ents.get_mut(h).unwrap() = m;
    let q = s.fam_passenger_point(h, 0, 0).unwrap();
    assert!((q[1] - ((1.6f32 + 0.125) * 0.5) as f64).abs() < 1e-6, "{:?}", q);
}
