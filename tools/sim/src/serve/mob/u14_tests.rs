//! Unit U14's checks against vanilla 1.21.1: leads (Leashable, LeadItem, LeashFenceKnotEntity), offline player UUIDs, and the rest of the
//! unit's leftovers (see docs/proposed/fabric-engine/unit-U14.md).
use super::super::items::Item;
use super::super::tests::q;
use super::leash::{self, Delayed};
use super::tests::flat;
use super::*;

fn add(s: &mut Server, k: Kind, x: f64, z: f64) -> i32 { let mut m = s.new_mob(k, [x, 64.0, z], 0.0); m.ground = true; s.add_mob(m) }
fn interact(s: &mut Server, id: i32) { q(s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id)); }
fn hold(s: &mut Server, id: &str, n: u32) { s.players[0].held = 0; s.players[0].inv[36] = Some(Item::new(id, n)); }
fn leads_on_ground(s: &Server) -> u32 { s.ent_items.values().filter(|i| i.id == "lead").map(|i| i.n).sum() }
/// Runs tickLeash on a copy of the mob (the holder stays where it is) and puts the copy back.
fn tick_leash(s: &mut Server, id: i32) { let mut m = s.ents.get(id).unwrap().clone(); s.tick_leash(&mut m); *s.ents.get_mut(id).unwrap() = m; }

/// Entity.interact: a lead in hand leashes a leashable mob (consumed outside creative); the holder's next click takes it off and drops a lead.
#[test]
fn a_lead_ties_and_unties_a_cow_u14fam() {
    let mut s = flat(3);
    let id = add(&mut s, Kind::Cow, 1.5, 0.5);
    hold(&mut s, "lead", 2);
    interact(&mut s, id);
    let eid = s.players[0].eid;
    assert_eq!(leash::holder(s.ents.get(id).unwrap()), Some(eid));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1));
    interact(&mut s, id);
    assert!(!leash::leashed(s.ents.get(id).unwrap()));
    assert_eq!(leads_on_ground(&s), 1, "dropLeash(true, !creative) spawns the lead");
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1), "untying uses no lead");
}
/// Mob.canBeLeashed: Enemy kinds refuse, with the kinds' overrides (TamableAnimal, Hoglin, Zoglin, Squid, Dolphin, Axolotl yes;
/// AbstractVillager, Panda, WaterAnimal, Turtle, AmbientCreature no; an angry wolf no).
#[test]
fn which_kinds_take_a_lead_u14fam() {
    let mut s = flat(3);
    let yes = [Kind::Cow, Kind::Hoglin, Kind::Zoglin, Kind::Squid, Kind::Dolphin, Kind::Axolotl, Kind::IronGolem, Kind::Llama, Kind::Wolf, Kind::Frog];
    let no = [Kind::Zombie, Kind::Creeper, Kind::Villager, Kind::WanderingTrader, Kind::Panda, Kind::Cod, Kind::Turtle, Kind::Bat, Kind::Tadpole, Kind::Ghast];
    for k in yes { let m = s.new_mob(k, [0.5, 64.0, 0.5], 0.0); assert!(leash::can_be_leashed(&m), "{:?}", k); }
    for k in no { let m = s.new_mob(k, [0.5, 64.0, 0.5], 0.0); assert!(!leash::can_be_leashed(&m), "{:?}", k); }
    let mut w = s.new_mob(Kind::Wolf, [0.5, 64.0, 0.5], 0.0); w.own.anger_time = 20;
    assert!(!leash::can_be_leashed(&w), "Wolf.canBeLeashed: not while angry");
    let z = add(&mut s, Kind::Zombie, 1.5, 0.5);
    hold(&mut s, "lead", 1);
    interact(&mut s, z);
    assert!(!leash::leashed(s.ents.get(z).unwrap()));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1));
}
/// Leashable.tickLeash: past 10 blocks the lead breaks (a lead drops, MOVE is switched off until updateControlFlags at tickCount % 5).
#[test]
fn the_lead_breaks_past_ten_blocks_u14fam() {
    let mut s = flat(3);
    let id = add(&mut s, Kind::Cow, 11.5, 0.5);
    let eid = s.players[0].eid;
    s.set_leashed_to_id(id, eid, true);
    s.ents.get_mut(id).unwrap().tick_count = 1;
    tick_leash(&mut s, id);
    let m = s.ents.get(id).unwrap();
    assert!(!leash::leashed(m));
    assert_eq!(m.goals.off, goals::MOVE);
    assert_eq!(leads_on_ground(&s), 1);
    let mut m = m.clone();
    m.tick_count = 5; s.leash_control_flags(&mut m);
    assert_eq!(m.goals.off, 0);
}
/// legacyElasticRangeLeashBehaviour between 6 and 10: each axis gains copySign(d * d * 0.4, d) of the unit vector to the holder;
/// checkSlowFallDistance caps the fall distance at 1.
#[test]
fn the_elastic_pull_between_six_and_ten_u14fam() {
    let mut s = flat(3);
    let id = add(&mut s, Kind::Cow, 8.5, 0.5);
    let eid = s.players[0].eid;
    s.set_leashed_to_id(id, eid, true);
    s.ents.get_mut(id).unwrap().fall = 3.0;
    tick_leash(&mut s, id);
    let m = s.ents.get(id).unwrap();
    let f = leash::distance_to(m.pos, s.players[0].pos) as f64;
    assert!((f - 8.0).abs() < 1e-6);
    let d = (0.5 - 8.5) / f;
    assert!((m.vel[0] - (-(d * d * 0.4))).abs() < 1e-12, "{:?}", m.vel);
    assert_eq!(m.vel[1], 0.0);
    assert_eq!(m.fall, 1.0);
    assert!(leash::leashed(m));
}
/// PathfinderMob: handleLeashAtDistance restricts to the holder's cell (radius 5) for water mobs that read it; the close range
/// behaviour paths to 2 short of the holder; dropLeash clears the restriction.
#[test]
fn close_range_paths_toward_the_holder_u14fam() {
    let mut s = flat(3);
    let id = add(&mut s, Kind::Cow, 5.5, 0.5);
    let eid = s.players[0].eid;
    s.set_leashed_to_id(id, eid, true);
    tick_leash(&mut s, id);
    let m = s.ents.get(id).unwrap();
    assert!(!m.nav.is_done(), "closeRangeLeashBehaviour moves the mob");
    let mut sq = s.new_mob(Kind::Squid, [2.5, 64.0, 0.5], 0.0);
    leash::restrict_to(&mut sq, [0, 64, 0], 5);
    assert_eq!(sq.wat.as_ref().and_then(|w| w.restrict), Some(([0, 64, 0], 5)));
    sq.leash = Some(Box::new(leash::Data { holder: Some(eid), delayed: None }));
    s.drop_leash(&mut sq, false, false);
    assert_eq!(sq.wat.as_ref().and_then(|w| w.restrict), None);
}
/// LeadItem.bindPlayerMobs: the player's leashed mobs within 7 move to one knot on the fence; LeashFenceKnotEntity.interact with no mob
/// of the player's discards the knot, and its mobs drop their leads on their next tick.
#[test]
fn mobs_tied_to_a_fence_knot_u14fam() {
    let mut s = flat(3);
    let fence = s.d.bid("oak_fence");
    s.s.set(3, 64, 3, fence);
    let a = add(&mut s, Kind::Cow, 1.5, 1.5);
    let b = add(&mut s, Kind::Sheep, 2.5, 0.5);
    let eid = s.players[0].eid;
    s.set_leashed_to_id(a, eid, true); s.set_leashed_to_id(b, eid, true);
    assert!(s.bind_player_mobs(0, [3, 64, 3]));
    let k = leash::holder(s.ents.get(a).unwrap()).unwrap();
    assert!(s.is_knot(k));
    assert_eq!(leash::holder(s.ents.get(b).unwrap()), Some(k), "one knot per fence");
    assert_eq!(s.knot_at([3, 64, 3]), k, "getOrCreateKnot finds it again");
    assert!(!s.bind_player_mobs(0, [3, 64, 3]), "nothing left to tie");
    interact(&mut s, k);
    assert!(s.ents.leash.knots.iter().any(|x| x.id == k && x.removed));
    tick_leash(&mut s, a);
    assert!(!leash::leashed(s.ents.get(a).unwrap()));
    assert_eq!(leads_on_ground(&s), 1);
}
/// BlockAttachedEntity.tick: survives() is asked when checkInterval++ reaches 100 (the 101st tick); without a fence the knot goes.
#[test]
fn a_knot_without_its_fence_goes_on_the_hundred_and_first_tick_u14fam() {
    let mut s = flat(3);
    let k = s.knot_at([2, 64, 2]);
    for _ in 0..100 { s.tick_knots(); }
    assert!(!s.ents.leash.knots[0].removed);
    s.tick_knots();
    assert!(s.ents.leash.knots[0].removed);
    s.sweep_knots();
    assert!(!s.is_knot(k));
}
/// Leashable.readLeashData / writeLeashData and restoreLeashFromSave: a saved UUID finds the player, a saved position makes a knot, an
/// unresolved UUID gives up after 100 ticks with a lead dropped.
#[test]
fn saved_leash_data_round_trips_u14fam() {
    use crate::nbt::N;
    let mut s = flat(3);
    let u = crate::serve::players::offline_uuid("A");
    let ints: Vec<i32> = (0..4).map(|i| (u >> (96 - 32 * i)) as u32 as i32).collect();
    let t = N::Comp(vec![("leash".into(), N::Comp(vec![("UUID".into(), N::Ints(ints.clone()))]))]);
    assert_eq!(leash::read(&t), Some(leash::Data { holder: None, delayed: Some(Delayed::Uuid(u)) }));
    let t2 = N::Comp(vec![("leash".into(), N::Ints(vec![4, 64, -2]))]);
    assert_eq!(leash::read(&t2).unwrap().delayed, Some(Delayed::Pos([4, 64, -2])));
    let id = add(&mut s, Kind::Cow, 1.5, 0.5);
    s.ents.get_mut(id).unwrap().leash = leash::read(&t).map(Box::new);
    tick_leash(&mut s, id);
    assert_eq!(leash::holder(s.ents.get(id).unwrap()), Some(s.players[0].eid));
    match leash::write(&s, s.ents.get(id).unwrap()) { Some(N::Comp(v)) => assert!(matches!(&v[0].1, N::Ints(x) if *x == ints)), o => panic!("{:?}", o) }
    let b = add(&mut s, Kind::Pig, 2.5, 0.5);
    s.ents.get_mut(b).unwrap().leash = leash::read(&t2).map(Box::new);
    tick_leash(&mut s, b);
    let k = leash::holder(s.ents.get(b).unwrap()).unwrap();
    assert!(s.is_knot(k));
    assert!(matches!(leash::write(&s, s.ents.get(b).unwrap()), Some(N::Ints(v)) if v == vec![4, 64, -2]));
    let c = add(&mut s, Kind::Pig, 3.5, 0.5);
    s.ents.get_mut(c).unwrap().leash = Some(Box::new(leash::Data { holder: None, delayed: Some(Delayed::Uuid(7)) }));
    tick_leash(&mut s, c);
    assert!(s.ents.get(c).unwrap().leash.is_some(), "kept while tickCount <= 100");
    s.ents.get_mut(c).unwrap().tick_count = 101;
    tick_leash(&mut s, c);
    assert!(s.ents.get(c).unwrap().leash.is_none());
    assert_eq!(leads_on_ground(&s), 1);
}
/// UUIDUtil.createOfflinePlayerUUID: UUID.nameUUIDFromBytes("OfflinePlayer:" + name), version 3.
#[test]
fn offline_player_uuids_u14fam() {
    let u = crate::serve::players::offline_uuid("Notch");
    assert_eq!(format!("{:032x}", u), "b50ad385829d3141a2167e7d7539ba7f");
    assert_eq!((u >> 76) & 0xF, 3);
    assert_ne!(crate::serve::players::offline_uuid("A"), crate::serve::players::offline_uuid("B"));
    let s = flat(3);
    assert_eq!(s.uuid_of(s.players[0].eid), Some(crate::serve::players::offline_uuid("A")));
    assert_eq!(s.entity_by_uuid(crate::serve::players::offline_uuid("A")), Some(s.players[0].eid));
}
/// LlamaFollowCaravanGoal.canUse with leads: a llama joins the nearest leashed llama 2 or more blocks away; Mob.startRiding drops a lead.
#[test]
fn llamas_form_a_caravan_behind_a_leashed_one_u14fam() {
    let mut s = flat(3);
    let head = add(&mut s, Kind::Llama, 1.5, 0.5);
    let tail = add(&mut s, Kind::Llama, 5.5, 0.5);
    let mut m = s.ents.get(tail).unwrap().clone();
    assert!(!horse::llama::caravan_can_use(&mut s, &mut m), "no leashed head");
    let eid = s.players[0].eid;
    s.set_leashed_to_id(head, eid, true);
    assert!(horse::llama::caravan_can_use(&mut s, &mut m));
    assert_eq!(m.hb.as_ref().unwrap().caravan_head, Some(head));
    assert_eq!(s.ents.get(head).unwrap().hb.as_ref().unwrap().caravan_tail, Some(tail));
    assert!(s.start_riding(head, tail, true));
    assert!(!leash::leashed(s.ents.get(head).unwrap()), "Mob.startRiding drops the lead");
    assert_eq!(leads_on_ground(&s), 1);
}
/// TraderLlama.maybeDespawn: led by its wandering trader it takes the trader's despawn delay - 1; at 0 it drops the lead (no item) and goes.
#[test]
fn a_trader_llama_follows_its_traders_clock_u14fam() {
    let mut s = flat(3);
    let t = add(&mut s, Kind::WanderingTrader, 1.5, 0.5);
    let l = add(&mut s, Kind::TraderLlama, 3.5, 0.5);
    s.set_leashed_to_id(l, t, true);
    s.ents.traders.traders.entry(t).or_default().despawn = 100;
    let mut m = s.ents.get(l).unwrap().clone();
    assert_eq!(s.leashed_to_trader(&m), Some(t));
    s.trader_llama_despawn(&mut m);
    assert_eq!(m.hb.as_ref().unwrap().despawn_delay, 99);
    s.ents.traders.traders.entry(t).or_default().despawn = 1;
    s.trader_llama_despawn(&mut m);
    assert!(m.removed && !leash::leashed(&m));
    assert_eq!(leads_on_ground(&s), 0);
}
/// GameEvent.BLOCK_ATTACH (10) and BLOCK_DETACH (9): their vibration frequencies.
#[test]
fn block_attach_and_detach_frequencies_u14fam() {
    assert_eq!(boss::vibration::Ge::BlockAttach.frequency(), 10);
    assert_eq!(boss::vibration::Ge::BlockDetach.frequency(), 9);
}

fn click(s: &mut Server, slot: i32, mode: i32) {
    let (win, st) = s.players[0].open.as_ref().map_or((0, s.players[0].inv_state), |o| (o.id as i32, o.state));
    q(s, &format!(r#"{{"op":"click","p":"A","win":{},"slot":{},"button":0,"mode":{},"state":{},"changed":[],"carried":null}}"#, win, slot, mode, st));
}
fn tamed_horse(s: &mut Server, k: Kind) -> i32 {
    let id = add(s, k, 1.5, 0.5);
    let m = s.ents.get_mut(id).unwrap();
    horse::set_flag(m, horse::TAME, true);
    id
}
/// AbstractHorse.mobInteract: sneaking at a tame horse opens HorseInventoryMenu (ClientboundHorseScreenOpenPacket: columns, entity id);
/// an untamed one does not. A donkey with a chest shows 2 + 15 slots.
#[test]
fn sneak_use_opens_the_horse_menu_u14fam() {
    let mut s = flat(3);
    let wild = add(&mut s, Kind::Horse, 1.5, 0.5);
    s.players[0].sneak = true;
    interact(&mut s, wild);
    assert!(s.players[0].open.is_none(), "untamed: no menu");
    let h = tamed_horse(&mut s, Kind::Donkey);
    { let m = s.ents.get_mut(h).unwrap(); m.hb.as_mut().unwrap().chest = true; horse::resize_inventory(m); }
    interact(&mut s, h);
    let o = s.players[0].open.as_ref().expect("menu");
    assert!(matches!(o.kind, crate::serve::containers::Kind::Horse { cols: 5, saddle: true, mob: Kind::Donkey }), "{:?}", o.kind);
    assert_eq!(o.kind.size(), 17);
    assert_eq!(s.menu_items(0).0.len(), 17 + 36);
}
/// HorseInventoryMenu.quickMoveStack: a saddle goes to slot 0 (the horse is saddled), horse armour to the body slot (one item: ArmorSlot,
/// the armour attribute), other items into the chest slots; with no chest they move between main and hotbar and the click returns EMPTY.
#[test]
fn shift_clicks_in_the_horse_menu_u14fam() {
    let mut s = flat(3);
    let h = tamed_horse(&mut s, Kind::Horse);
    s.players[0].inv[36] = Some(Item::new("saddle", 1));
    s.players[0].inv[37] = Some(Item::new("iron_horse_armor", 1));
    s.players[0].inv[38] = Some(Item::new("dirt", 5));
    s.players[0].sneak = true;
    interact(&mut s, h);
    // the menu: 0 saddle, 1 body, then main 2..29, hotbar 29..38
    click(&mut s, 29, crate::serve::containers::QUICK_MOVE);
    let m = s.ents.get(h).unwrap();
    assert!(horse::saddled(m));
    click(&mut s, 30, crate::serve::containers::QUICK_MOVE);
    let m = s.ents.get(h).unwrap();
    assert_eq!(m.hb.as_ref().unwrap().body.as_ref().map(|i| i.id.as_str()), Some("iron_horse_armor"));
    assert_eq!(m.a.armor.value(), 5.0);
    click(&mut s, 31, crate::serve::containers::QUICK_MOVE);
    assert!(s.players[0].inv[38].is_none() && s.players[0].inv[9].as_ref().map_or(false, |i| i.id == "dirt" && i.n == 5), "hotbar -> main");
    // and back out of the horse
    click(&mut s, 0, crate::serve::containers::QUICK_MOVE);
    assert!(!horse::saddled(s.ents.get(h).unwrap()));
}
/// HorseInventoryMenu.stillValid: closes once the player is out of the entity range + 4, or the horse is gone.
#[test]
fn the_horse_menu_closes_out_of_reach_u14fam() {
    let mut s = flat(3);
    let h = tamed_horse(&mut s, Kind::Horse);
    s.players[0].sneak = true;
    interact(&mut s, h);
    assert!(s.players[0].open.is_some());
    s.check_menu(0);
    assert!(s.players[0].open.is_some());
    s.ents.get_mut(h).unwrap().pos = [12.5, 64.0, 0.5];
    s.check_menu(0);
    assert!(s.players[0].open.is_none());
}

/// LivingEntity.decreaseAirSupply: without an oxygen bonus one air goes and nothing is drawn; respiration I keeps it when nextDouble >= 1/2.
#[test]
fn respiration_keeps_air_on_a_roll_u14fam() {
    let mut r = crate::jrand::JRandom::new(5);
    let mut c = r.clone();
    assert_eq!(enchant_more::decrease_air(300, 0.0, &mut r), 299);
    assert_eq!(r.next_int_b(1000), c.next_int_b(1000), "no draw");
    let mut r = crate::jrand::JRandom::new(9);
    let mut c = r.clone();
    let keep = c.next_double() >= 0.5;
    assert_eq!(enchant_more::decrease_air(300, 1.0, &mut r), if keep { 300 } else { 299 });
    let mut helmet = Item::new("iron_helmet", 1); helmet.c.ench = vec![("respiration".into(), 3)];
    assert_eq!(enchant_more::oxygen_bonus(Some(&helmet)), 3.0);
}
/// Depth strider III in water on the ground: the slow-down becomes 0.54600006 and the acceleration the speed; off the ground halfway.
#[test]
fn depth_strider_water_travel_u14fam() {
    let mut boots = Item::new("iron_boots", 1); boots.c.ench = vec![("depth_strider".into(), 3)];
    let h = enchant_more::water_efficiency(Some(&boots));
    assert_eq!(h, 3.0 * 0.33333334f32);
    let (f, g) = enchant_more::water_travel(0.8, 0.02, h, true, 0.25);
    assert!((f - 0.54600006).abs() < 1e-6 && (g - 0.25).abs() < 1e-6, "{} {}", f, g);
    let (f, _) = enchant_more::water_travel(0.8, 0.02, h, false, 0.25);
    assert!((f - (0.8 + (0.54600006 - 0.8) * h * 0.5)).abs() < 1e-6);
    assert_eq!(enchant_more::water_travel(0.8, 0.02, 0.0, true, 0.25), (0.8, 0.02));
}
/// Thorns III on a player's chestplate: the level's random decides (0.45), the attacker's random gives 1 .. 5 thorns damage, the piece
/// loses 2.
#[test]
fn thorns_hurts_the_attacker_u14fam() {
    let mut s = flat(3);
    let mut chest = Item::new("iron_chestplate", 1); chest.c.ench = vec![("thorns".into(), 3)];
    s.players[0].inv[6] = Some(chest);
    // a cow (no natural armour) stands in for the attacker
    let z = add(&mut s, Kind::Cow, 1.5, 0.5);
    let eid = s.players[0].eid;
    for _ in 0..20 {
        let mut m = s.ents.get(z).unwrap().clone();
        m.invul = 0; m.hp = 10.0;
        let (mut lr, mut mr) = (s.s.rt.random.clone(), m.rng.clone());
        let hit = lr.next_float() < 0.45;
        let dmg = if hit { enchant_more::thorns_damage(mr.next_float()) } else { 0.0 };
        let before = s.players[0].inv[6].as_ref().unwrap().c.damage;
        s.thorns_vs_mob(eid, &mut m);
        assert!((m.hp - (10.0 - dmg)).abs() < 1e-4, "{} {}", m.hp, dmg);
        assert_eq!(s.players[0].inv[6].as_ref().unwrap().c.damage, before + if hit { 2 } else { 0 });
        *s.ents.get_mut(z).unwrap() = m;
    }
}
/// AbstractArrow.doKnockback with punch II from the skeleton's bow: 2 x 0.6 along the arrow's horizontal motion, 0.1 up.
#[test]
fn punch_pushes_the_mob_hit_u14fam() {
    let mut s = flat(3);
    let sk = add(&mut s, Kind::Skeleton, 1.5, 0.5);
    let mut bow = Item::new("bow", 1); bow.c.ench = vec![("punch".into(), 2)];
    s.ents.get_mut(sk).unwrap().equip[0] = Some(bow);
    let c = add(&mut s, Kind::Cow, 4.5, 0.5);
    s.arrow_punch(Some(sk), [2.0, -0.5, 0.0], c);
    let v = s.ents.get(c).unwrap().vel;
    assert!((v[0] - 1.2).abs() < 1e-9 && (v[1] - 0.1).abs() < 1e-9 && v[2] == 0.0, "{:?}", v);
}

fn hatches(s: &Server) -> Vec<(u8, [f64; 3], f32)> { s.s.rs.out.iter().filter_map(|e| if let crate::redstone::Effect::Hatch { kind, pos, yaw, .. } = e { Some((*kind, *pos, *yaw)) } else { None }).collect() }
fn put_state(s: &mut Server, p: [i32; 3], name: &str, props: &[(&str, &str)]) -> u16 {
    let mut st = s.d.bid(name);
    for (k, v) in props { st = crate::redstone::with(&s.d, st, k, v); }
    s.s.set(p[0], p[1], p[2], st);
    st
}
/// TurtleEggBlock.randomTick: inside the 0.65 .. 0.69 time-of-day window no 1-in-500 draw; on sand HATCH goes up with one pitch draw, and
/// at 2 the eggs hatch into baby turtles at x + 0.3 + 0.2 j with the egg's cell as home.
#[test]
fn turtle_eggs_crack_and_hatch_u14fam() {
    let mut s = flat(3);
    let f = hatch::time_of_day(21480);
    assert!(f > 0.65 && f < 0.69, "{}", f);
    s.s.rs.day = 21480;
    put_state(&mut s, [2, 63, 2], "sand", &[]);
    let st = put_state(&mut s, [2, 64, 2], "turtle_egg", &[("hatch", "0"), ("eggs", "2")]);
    let mut c = s.s.rt.random.clone(); let _ = c.next_float();
    hatch::turtle_egg_random_tick(&mut s.s, [2, 64, 2], st);
    assert_eq!(crate::redstone::pr(&s.d, s.s.blk(2, 64, 2).unwrap(), "hatch"), "1");
    assert_eq!(s.s.rt.random.next_int_b(1 << 30), c.next_int_b(1 << 30), "one draw");
    let st = put_state(&mut s, [2, 64, 2], "turtle_egg", &[("hatch", "2"), ("eggs", "2")]);
    s.s.rs.out.clear();
    hatch::turtle_egg_random_tick(&mut s.s, [2, 64, 2], st);
    assert_eq!(s.s.name(2, 64, 2), "air");
    let h = hatches(&s);
    assert_eq!(h.len(), 2);
    assert!((h[1].1[0] - 2.5).abs() < 1e-9 && (h[1].1[2] - 2.3).abs() < 1e-9);
    for (k, p, y) in h { s.hatch_spawn(k, p, y, [2, 64, 2]); }
    let t: Vec<&Mob> = s.ents.live().filter(|m| m.kind == Kind::Turtle).collect();
    assert!(t.len() == 2 && t.iter().all(|m| m.baby && m.own.age == -24000 && m.amph.as_ref().map(|a| a.home) == Some([2, 64, 2])));
    // off sand nothing happens
    put_state(&mut s, [3, 63, 3], "stone", &[]);
    let st = put_state(&mut s, [3, 64, 3], "turtle_egg", &[("hatch", "0"), ("eggs", "1")]);
    hatch::turtle_egg_random_tick(&mut s.s, [3, 64, 3], st);
    assert_eq!(crate::redstone::pr(&s.d, s.s.blk(3, 64, 3).unwrap(), "hatch"), "0");
}
/// FrogspawnBlock.tick: over a water source with no fluid above, nextInt(2, 6) persistent tadpoles at clamped offsets, y - 0.5, yaw
/// nextInt(1, 361); without the water it is only destroyed.
#[test]
fn frogspawn_hatches_tadpoles_u14fam() {
    let mut s = flat(3);
    put_state(&mut s, [2, 63, 2], "water", &[("level", "0")]);
    let st = put_state(&mut s, [2, 64, 2], "frogspawn", &[]);
    assert!(hatch::frogspawn_survives(&s.s, [2, 64, 2]));
    let mut c = s.s.rt.random.clone();
    let n = 2 + c.next_int_b(4);
    let d = c.next_double().clamp(0.2f32 as f64, 0.7999999970197678);
    let e = c.next_double().clamp(0.2f32 as f64, 0.7999999970197678);
    let k = 1 + c.next_int_b(360);
    s.s.rs.out.clear();
    hatch::frogspawn_tick(&mut s.s, [2, 64, 2], st);
    let h = hatches(&s);
    assert_eq!(h.len() as i32, n);
    assert_eq!(h[0], (hatch::TADPOLE, [2.0 + d, 63.5, 2.0 + e], k as f32));
    assert_eq!(s.s.name(2, 64, 2), "air");
    for (k, p, y) in h { s.hatch_spawn(k, p, y, [2, 64, 2]); }
    assert!(s.ents.live().filter(|m| m.kind == Kind::Tadpole).all(|m| m.persistent));
    put_state(&mut s, [3, 63, 3], "stone", &[]);
    let st = put_state(&mut s, [3, 64, 3], "frogspawn", &[]);
    s.s.rs.out.clear();
    hatch::frogspawn_tick(&mut s.s, [3, 64, 3], st);
    assert!(hatches(&s).is_empty() && s.s.name(3, 64, 3) == "air");
}
/// SnifferEggBlock.tick: HATCH + 1 after the crack's pitch draw; at 2 a baby sniffer at the cell's centre, yaw wrapDegrees(nextFloat x 360).
#[test]
fn sniffer_eggs_hatch_u14fam() {
    let mut s = flat(3);
    put_state(&mut s, [2, 63, 2], "moss_block", &[]);
    let st = put_state(&mut s, [2, 64, 2], "sniffer_egg", &[("hatch", "1")]);
    hatch::sniffer_egg_tick(&mut s.s, [2, 64, 2], st);
    let st = s.s.blk(2, 64, 2).unwrap();
    assert_eq!(crate::redstone::pr(&s.d, st, "hatch"), "2");
    let mut c = s.s.rt.random.clone(); let _ = c.next_float(); let yaw = wrap(c.next_float() * 360.0);
    s.s.rs.out.clear();
    hatch::sniffer_egg_tick(&mut s.s, [2, 64, 2], st);
    let h = hatches(&s);
    assert_eq!(h, vec![(hatch::SNIFFER, [2.5, 64.5, 2.5], yaw)]);
    s.hatch_spawn(h[0].0, h[0].1, h[0].2, [2, 64, 2]);
    assert!(s.ents.live().any(|m| m.kind == Kind::Sniffer && m.baby));
    s.s.rs.out.clear();
    hatch::sniffer_egg_on_place(&mut s.s, [5, 64, 5], st);
    assert!(!s.s.rs.out.iter().any(|e| matches!(e, crate::redstone::Effect::LevelEvent(3009, ..))), "no moss: no boost event");
}

fn candidate(s: &Server, c: [i32; 3]) -> Option<boss::vibration::Ge> { s.ents.boss.vib.sensors.get(&c).and_then(|d| d.candidate.as_ref()).map(|x| x.0.ev) }
fn heard(s: &Server, c: [i32; 3]) -> Option<boss::vibration::Ge> { s.ents.boss.vib.sensors.get(&c).and_then(|d| d.candidate.as_ref().map(|x| x.0.ev).or(d.current.as_ref().map(|x| x.ev))) }
/// ContainerOpenersCounter: the first opener of a chest posts CONTAINER_OPEN by the player, the last closer CONTAINER_CLOSE; a sculk sensor
/// within 8 takes them as candidates.
#[test]
fn chests_post_container_open_and_close_u14fam() {
    let mut s = flat(3);
    super::super::tests::cmd(&mut s, "setblock 2 64 0 minecraft:chest");
    super::super::tests::cmd(&mut s, "setblock 5 64 0 minecraft:sculk_sensor");
    s.open_menu(0, crate::serve::containers::Kind::Chest(3), vec![[2, 64, 0]]);
    assert_eq!(candidate(&s, [5, 64, 0]), Some(boss::vibration::Ge::ContainerOpen));
    s.ents.boss.vib.sensors.clear();
    s.close_menu(0, true);
    assert_eq!(candidate(&s, [5, 64, 0]), Some(boss::vibration::Ge::ContainerClose));
}
/// Entity.checkFallDamage posts HIT_GROUND after fallOn; doWaterSplashEffect SPLASH; the sensor hears them from a falling mob.
#[test]
fn a_landing_mob_posts_hit_ground_u14fam() {
    let mut s = flat(3);
    super::super::tests::cmd(&mut s, "setblock 5 64 0 minecraft:sculk_sensor");
    // a short drop: no fall damage (ENTITY_DAMAGE, frequency 7, would win the tick's selection)
    let m = s.new_mob(Kind::Cow, [2.5, 64.6, 0.5], 0.0);
    let id = s.add_mob(m);
    for _ in 0..30 { q(&mut s, r#"{"op":"tick"}"#); if heard(&s, [5, 64, 0]).is_some() { break; } }
    assert_eq!(heard(&s, [5, 64, 0]), Some(boss::vibration::Ge::HitGround));
    assert!(s.ents.get(id).unwrap().ground);
}
