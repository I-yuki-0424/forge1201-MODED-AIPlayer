//! Unit U15's checks of the smaller leftovers against vanilla 1.21.1 (docs/proposed/fabric-engine/unit-U15.md).
use crate::serve::items::Item;
use super::super::tests::flat;
use super::super::track::Ev;
use super::*;

fn put_state(s: &mut Server, p: P, name: &str, props: &[(&str, &str)]) -> u16 {
    let mut st = s.d.bid(name);
    for (k, v) in props { st = rs::with(&s.d, st, k, v); }
    s.s.set(p[0], p[1], p[2], st);
    st
}
fn eggs(s: &Server, c: P) -> String { let st = s.s.blk(c[0], c[1], c[2]).unwrap(); if s.d.block(st).name == "turtle_egg" { rs::pr(&s.d, st, "eggs").to_string() } else { s.d.block(st).name.clone() } }

/// TurtleEggBlock.fallOn by a player: destroyEgg with nextInt(3) on the level's random, then the pitch draw and one egg less (flags 2).
#[test]
fn u15fam_a_player_falling_on_eggs_breaks_one() {
    let mut s = flat(3);
    let c = [1, 64, 1];
    put_state(&mut s, c, "turtle_egg", &[("eggs", "3")]);
    let mut r = s.s.rt.random.clone();
    let mut want = 3;
    for _ in 0..6 {
        if r.next_int_b(3) == 0 { let _ = r.next_float(); want -= 1; }
        s.turtle_egg_fall_on(Who::Player { sneak: false }, c);
        assert_eq!(eggs(&s, c), want.to_string());
        if want == 1 { break; }
    }
}
/// stepOn: a sneaking player never draws; a turtle, a bat and a zombie's fall never break eggs; mobs need mobGriefing.
#[test]
fn u15fam_who_tramples_eggs() {
    let mut s = flat(3);
    let c = [1, 64, 1];
    put_state(&mut s, c, "turtle_egg", &[("eggs", "2")]);
    let before = s.s.rt.random.clone().next_int_b(1000);
    s.turtle_egg_step_on(Who::Player { sneak: true }, c);
    s.turtle_egg_step_on(Who::Mob(Kind::Turtle), c);
    s.turtle_egg_fall_on(Who::Mob(Kind::Bat), c);
    s.turtle_egg_fall_on(Who::Mob(Kind::Husk), c);
    assert_eq!(s.s.rt.random.clone().next_int_b(1000), before, "no draws");
    s.rules.insert("mobGriefing".into(), "false".into());
    s.turtle_egg_fall_on(Who::Mob(Kind::Cow), c);
    assert_eq!(s.s.rt.random.clone().next_int_b(1000), before, "no griefing, no draw");
    assert_eq!(eggs(&s, c), "2");
}
/// The last egg goes through Level.destroyBlock: levelEvent 2001 and air.
#[test]
fn u15fam_the_last_egg_is_destroyed() {
    let mut s = flat(3);
    let c = [1, 64, 1];
    put_state(&mut s, c, "turtle_egg", &[("eggs", "1")]);
    s.s.rs.out.clear();
    for _ in 0..200 { s.turtle_egg_fall_on(Who::Player { sneak: false }, c); if eggs(&s, c) == "air" { break; } }
    assert_eq!(eggs(&s, c), "air");
    assert!(s.s.rs.out.iter().any(|e| matches!(e, Effect::LevelEvent(2001, p, _) if *p == c)));
}
/// ShulkerBoxBlockEntity: CONTAINER_OPEN at the first opener reaches a sculk sensor; the second opener posts nothing; the close at 0 does.
#[test]
fn u15fam_shulker_boxes_post_container_events() {
    let mut s = flat(3);
    let c = [0, 64, 0];
    put_state(&mut s, c, "shulker_box", &[]);
    put_state(&mut s, [4, 64, 0], "sculk_sensor", &[]);
    s.shulker_open_close(0, c, true);
    assert!(s.ents.boss.vib.sensors.contains_key(&[4, 64, 0]), "the sensor has a candidate");
    s.ents.boss.vib.sensors.clear();
    s.shulker_open_close(0, c, true);
    assert!(s.ents.boss.vib.sensors.is_empty());
    s.shulker_open_close(0, c, false);
    assert!(s.ents.boss.vib.sensors.is_empty());
    s.shulker_open_close(0, c, false);
    assert!(s.ents.boss.vib.sensors.contains_key(&[4, 64, 0]));
    assert_eq!(s.ents.u15.shulker_opens.get(&c), Some(&0));
    s.players[0].gm = 3;
    s.shulker_open_close(0, c, true);
    assert_eq!(s.ents.u15.shulker_opens.get(&c), Some(&0), "spectators do not count");
}
/// AbstractArrow.doKnockback with punch II on a player: (1.2, 0.1, 0) added to the velocity the hurt sends.
#[test]
fn u15fam_punch_pushes_a_player() {
    let mut s = flat(3);
    let sk = { let m = s.new_mob(Kind::Skeleton, [3.5, 64.0, 0.5], 0.0); s.add_mob(m) };
    let mut bow = Item::new("bow", 1); bow.c.ench = vec![("punch".into(), 2)];
    s.ents.get_mut(sk).unwrap().equip[0] = Some(bow);
    s.ents.ev.clear();
    s.arrow_punch_player(Some(sk), [2.0, -0.5, 0.0], 0);
    let eid = s.players[0].eid;
    let v = s.ents.ev.iter().find_map(|e| match e { Ev::Velocity(id, v) if *id == eid => Some(*v), _ => None }).expect("velocity");
    assert!((v[0] - 1.2).abs() < 1e-9 && (v[1] - 0.1).abs() < 1e-9 && v[2] == 0.0, "{:?}", v);
    s.ents.ev.clear();
    s.arrow_punch_player(None, [2.0, -0.5, 0.0], 0);
    assert!(s.ents.ev.is_empty(), "no bow, no punch");
}
/// LeashFenceKnotEntity: the add-entity packet (leash_knot at the block position) to the player in range; its removal destroys it.
#[test]
fn u15fam_knots_reach_the_clients() {
    let mut s = flat(3);
    put_state(&mut s, [2, 64, 2], "oak_fence", &[]);
    let id = s.knot_at([2, 64, 2]);
    s.out.clear();
    s.track_knots();
    let sp: Vec<J> = s.out.iter().filter(|p| p.at(1).s() == "mob_spawn").map(|p| p.at(2).clone()).collect();
    assert_eq!(sp.len(), 1);
    assert_eq!((sp[0].get("type").s(), sp[0].get("entityId").i(), sp[0].get("x").f(), sp[0].get("y").f()), ("leash_knot", id as i64, 2.0, 64.0));
    s.out.clear();
    s.track_knots();
    assert!(s.out.is_empty(), "sent once");
    s.ents.leash.knots.clear();
    s.track_knots();
    assert!(s.out.iter().any(|p| p.at(1).s() == "entity_destroy" && p.at(2).get("entityIds").at(0).i() == id as i64));
}
/// Projectile.tick: PROJECTILE_SHOOT once per projectile (hasBeenShot) at its position, heard by a sculk sensor.
#[test]
fn u15fam_a_projectile_is_shot_once() {
    let mut s = flat(3);
    put_state(&mut s, [4, 64, 0], "sculk_sensor", &[]);
    let sk = { let m = s.new_mob(Kind::Skeleton, [8.5, 64.0, 0.5], 0.0); s.add_mob(m) };
    s.projectile_shot(9999, [1.5, 65.0, 0.5], Some(sk));
    assert!(s.ents.boss.vib.sensors.contains_key(&[4, 64, 0]));
    s.ents.boss.vib.sensors.clear();
    s.projectile_shot(9999, [1.5, 65.0, 0.5], Some(sk));
    assert!(s.ents.boss.vib.sensors.is_empty(), "hasBeenShot");
}
use crate::json::J;
