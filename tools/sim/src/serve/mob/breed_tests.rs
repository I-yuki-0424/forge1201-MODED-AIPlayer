//! Unit U2's checks of breeding and the farm animals against vanilla 1.21.1 (Animal, AgeableMob, BreedGoal, Cow, Sheep, Pig, MilkBucketItem).
use super::super::super::tests::{cmd, q};
use super::super::tests::flat;
use super::*;

fn add(s: &mut Server, k: Kind, x: f64, z: f64) -> i32 { let mut m = s.new_mob(k, [x, 64.0, z], 0.0); m.ground = true; s.add_mob(m) }
fn interact(s: &mut Server, id: i32) { q(s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id)); }
fn tick(s: &mut Server, n: usize) { for _ in 0..n { q(s, r#"{"op":"tick"}"#); } }
fn held(s: &Server) -> Option<(String, u32)> { s.players[0].inv[36].as_ref().map(|i| (i.id.clone(), i.n)) }

/// Animal.mobInteract: wheat puts an adult cow in love (600, the love cause, one wheat used); in love it takes no more.
#[test]
fn wheat_puts_a_cow_in_love_u2fam() {
    let mut s = flat(3);
    let c = add(&mut s, Kind::Cow, 1.5, 0.5);
    cmd(&mut s, "give A minecraft:wheat 3");
    interact(&mut s, c);
    let m = s.ents.get(c).unwrap();
    assert_eq!((m.own.in_love, m.own.love_cause), (600, Some(s.players[0].eid)));
    assert_eq!(held(&s), Some(("wheat".into(), 2)));
    interact(&mut s, c);
    assert_eq!(held(&s), Some(("wheat".into(), 2)), "in love: no more food taken");
}
/// BreedGoal: two cows in love find each other (within 8), after adjustedTickDelay(60) closer than 3 a calf appears at age -24000;
/// both parents go to age 6000 out of love.
#[test]
fn two_cows_in_love_make_a_calf_u2fam() {
    let mut s = flat(3);
    let a = add(&mut s, Kind::Cow, 3.5, 3.5);
    let b = add(&mut s, Kind::Cow, 5.5, 3.5);
    for id in [a, b] { if let Some(m) = s.ents.get_mut(id) { m.own.in_love = 600; } }
    let mut born = None;
    for t in 0..300 { tick(&mut s, 1); if s.ents.count() == 3 { born = Some(t); break; } }
    assert!(born.is_some(), "no calf in 300 ticks");
    let calf = s.ents.live().find(|m| m.id != a && m.id != b).unwrap();
    assert!(calf.baby && calf.own.age > -24000 - 1 && calf.own.age <= -24000 + 2, "{}", calf.own.age);
    assert!((calf.h - 1.4 * 0.5).abs() < 1e-6, "a calf is half size");
    for id in [a, b] { let m = s.ents.get(id).unwrap(); assert!(m.own.age > 5990 && m.own.age <= 6000 && m.own.in_love == 0, "{} {}", m.own.age, m.own.in_love); }
}
/// AgeableMob.ageUp(getSpeedUpSecondsWhenFeeding(-age), true): a calf fed wheat grows 10 % of what is left (24000 -> 2400 ticks) and the
/// growth is remembered in forcedAge; growing up through ageUp sets the forced age as the new age.
#[test]
fn feeding_a_calf_speeds_its_growth_u2fam() {
    assert_eq!(speed_up_seconds(24000), 120);
    assert_eq!(speed_up_seconds(19), 0);
    let mut s = flat(3);
    let c = add(&mut s, Kind::Cow, 1.5, 0.5);
    { let mut m = s.ents.get(c).cloned().unwrap(); s.set_age(&mut m, -24000); *s.ents.get_mut(c).unwrap() = m; }
    cmd(&mut s, "give A minecraft:wheat 1");
    interact(&mut s, c);
    let m = s.ents.get(c).unwrap();
    assert_eq!((m.own.age, m.own.forced_age, m.baby), (-21600, 2400, true));
    let mut m = m.clone();
    m.own.age = -100;
    s.age_up(&mut m, 10, true);
    assert_eq!((m.own.age, m.baby), (2500, false), "grown: the forced age becomes the age");
}
/// Cow.mobInteract: a bucket becomes a milk bucket; MilkBucketItem: drunk in 32 ticks, every effect gone, the bucket back.
#[test]
fn milking_a_cow_and_drinking_the_milk_u2fam() {
    let mut s = flat(3);
    let c = add(&mut s, Kind::Cow, 1.5, 0.5);
    cmd(&mut s, "give A minecraft:bucket 1");
    interact(&mut s, c);
    assert_eq!(held(&s), Some(("milk_bucket".into(), 1)));
    cmd(&mut s, "effect give A minecraft:speed 60 1");
    assert!(!s.players[0].fx.list.is_empty());
    q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":3}"#);
    tick(&mut s, 31);
    assert!(!s.players[0].fx.list.is_empty(), "not yet");
    tick(&mut s, 1);
    assert!(s.players[0].fx.list.is_empty());
    assert_eq!(held(&s), Some(("bucket".into(), 1)));
}
/// Sheep.shear: shears take 1 + nextInt(3) wool of the sheep's colour and one point of the shears; a sheared sheep takes none; a dye
/// recolours an unsheared sheep only.
#[test]
fn shearing_and_dyeing_sheep_u2fam() {
    let mut s = flat(3);
    let id = add(&mut s, Kind::Sheep, 1.5, 0.5);
    s.ents.get_mut(id).unwrap().own.color = 14;
    cmd(&mut s, "give A minecraft:shears 1");
    let before = s.s.fl.items.len();
    interact(&mut s, id);
    let wool: Vec<_> = s.s.fl.items[before..].iter().map(|e| e.item.clone()).collect();
    assert!((1..=3).contains(&wool.len()) && wool.iter().all(|w| w == "red_wool"), "{:?}", wool);
    assert!(s.ents.get(id).unwrap().own.sheared);
    assert_eq!(s.players[0].inv[36].as_ref().unwrap().c.damage, 1);
    let n = s.s.fl.items.len();
    interact(&mut s, id);
    assert_eq!(s.s.fl.items.len(), n, "sheared: nothing");
    s.ents.get_mut(id).unwrap().own.sheared = false;
    cmd(&mut s, "clear A");
    cmd(&mut s, "give A minecraft:blue_dye 2");
    interact(&mut s, id);
    assert_eq!((s.ents.get(id).unwrap().own.color, held(&s)), (11, Some(("blue_dye".into(), 1))));
}
/// Sheep.getOffspringColor: the two-dye recipes (red + yellow orange, blue + white light blue, blue + red purple ...), none for others.
#[test]
fn lamb_colours_from_the_dye_recipes_u2fam() {
    assert_eq!(mix_dyes(14, 4), Some(1));
    assert_eq!(mix_dyes(0, 11), Some(3));
    assert_eq!(mix_dyes(14, 11), Some(10));
    assert_eq!(mix_dyes(6, 10), Some(2));
    assert_eq!(mix_dyes(0, 15), Some(7));
    assert_eq!(mix_dyes(0, 0), None);
    assert_eq!(mix_dyes(12, 13), None);
}
/// Pig: a saddle (SaddleItem.interactLivingEntity), then a click rides it; it obeys only a rider holding a carrot on a stick, whose use
/// boosts it (140 + nextInt(841) ticks) for 7 points of the stick.
#[test]
fn saddled_pig_ridden_with_a_carrot_on_a_stick_u2fam() {
    let mut s = flat(3);
    let p = add(&mut s, Kind::Pig, 1.5, 0.5);
    cmd(&mut s, "give A minecraft:saddle 1");
    interact(&mut s, p);
    assert!(s.ents.get(p).unwrap().own.saddle);
    assert_eq!(held(&s), None);
    interact(&mut s, p);
    let eid = s.players[0].eid;
    assert_eq!(s.vehicle_id(eid), Some(p));
    assert_eq!(s.controlling_passenger(p), None, "no stick: the pig walks on its own");
    cmd(&mut s, "give A minecraft:carrot_on_a_stick 1");
    assert_eq!(s.controlling_passenger(p), Some(eid));
    q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":4}"#);
    let m = s.ents.get(p).unwrap();
    assert!(m.own.boosting && (140..=980).contains(&m.own.boost_total), "{}", m.own.boost_total);
    assert_eq!(s.players[0].inv[36].as_ref().unwrap().c.damage, 7);
    // Pig.tickRidden: the pig takes the rider's look and its motion stays zero (the rider's client moves it)
    s.players[0].yaw = 90.0;
    tick(&mut s, 1);
    let m = s.ents.get(p).unwrap();
    assert_eq!((m.yaw, m.vel[0], m.vel[2]), (90.0, 0.0, 0.0), "{:?}", s.vehicle_id(s.players[0].eid));
}
