//! Tests of unit M (FILTER mfin): frost walker, frosted ice, soul speed, leashed boats, the game events' frequencies and posting, and the
//! saving items (attributes, the other entities with Passengers, experience and the ender chest, POI tickets) as round trips.
use super::items::Item;
use super::mob::boss::vibration::Ge;
use super::mob::mech::{self, Wearer};
use super::mob::ride::VKind;
use super::mob::Kind;
use super::tests::{cmd, world};
use super::Server;
use crate::jrand::JRandom;
use crate::nbt::{self, N};

fn boots(e: &str, l: i32) -> Item { let mut it = Item::new("iron_boots", 1); it.c.ench.push((e.to_string(), l)); it }
fn zombie(s: &mut Server, pos: [f64; 3]) -> i32 { super::mob::spawn::summon(s, Kind::Zombie, pos) }
fn cand(s: &Server, c: [i32; 3]) -> Option<Ge> { s.ents.boss.vib.sensors.get(&c).and_then(|d| d.candidate.map(|x| x.0.ev)) }
fn name(s: &Server, c: [i32; 3]) -> String { s.name_at(c) }

/// VibrationSystem.VIBRATION_FREQUENCY_FOR_EVENT for the events unit M posts.
#[test]
fn event_frequencies_mfin() {
    let want = [(Ge::Flap, 1), (Ge::ProjectileShoot, 3), (Ge::ItemInteractFinish, 3), (Ge::InstrumentPlay, 3), (Ge::Unequip, 4), (Ge::Equip, 5), (Ge::EntityDismount, 5),
        (Ge::EntityMount, 6), (Ge::Shear, 6), (Ge::Drink, 8), (Ge::Eat, 8), (Ge::BlockClose, 9), (Ge::BlockDeactivate, 9), (Ge::BlockOpen, 10), (Ge::BlockActivate, 10),
        (Ge::PrimeFuse, 10), (Ge::BlockChange, 11), (Ge::FluidPickup, 12), (Ge::BlockPlace, 13), (Ge::FluidPlace, 13), (Ge::Teleport, 14), (Ge::LightningStrike, 14)];
    for (e, f) in want { assert_eq!(e.frequency(), f, "{:?}", e); }
    // the warden hears every vibration but FLAP; ProjectileShoot and ItemInteractFinish are ignored from a sneaking source
    assert!(!mech::flapping(&{ let mut s = world(); let id = super::mob::spawn::summon(&mut s, Kind::Bee, [0.5, 70.0, 0.5]); let mut m = s.ents.get(id).cloned().expect("bee"); m.ground = false; m.tick_count = 3; m }));
    assert!(Ge::ProjectileShoot.ignored_sneaking() && Ge::ItemInteractFinish.ignored_sneaking() && !Ge::Equip.ignored_sneaking());
}

/// The flapping kinds: the bee every 2nd tick off the ground, the allay off the ground, the phantom on (id x 3 + tickCount) % 25, the bat
/// awake every 10th; equipable items.
#[test]
fn flapping_kinds_mfin() {
    let mut s = world();
    let mut get = |k: Kind| { let id = super::mob::spawn::summon(&mut s, k, [0.5, 70.0, 0.5]); s.ents.get(id).cloned().expect("mob") };
    let mut bee = get(Kind::Bee); bee.ground = false; bee.tick_count = 4; assert!(mech::flapping(&bee)); bee.ground = true; assert!(!mech::flapping(&bee));
    let mut allay = get(Kind::Allay); allay.ground = false; assert!(mech::flapping(&allay));
    let mut ph = get(Kind::Phantom); ph.tick_count = (25 - (ph.id * 3) % 25) % 25; assert!(mech::flapping(&ph)); ph.tick_count += 1; assert!(!mech::flapping(&ph));
    let mut bat = get(Kind::Bat); bat.tick_count = 20; if let Some(c) = bat.cave.as_mut() { c.resting = false; } assert!(mech::flapping(&bat)); bat.tick_count = 21; assert!(!mech::flapping(&bat));
    assert!(mech::equipable("iron_helmet") && mech::equipable("elytra") && mech::equipable("carved_pumpkin") && mech::equipable("zombie_head") && !mech::equipable("iron_sword"));
}

/// ReplaceDisk of frost walker II: radius 4, the water sources under the disk (centre within 4) with air above become frosted ice; a cell
/// with a block above stays water.
#[test]
fn frost_walker_freezes_water_mfin() {
    assert_eq!((mech::frost_radius(1), mech::frost_radius(2), mech::frost_radius(20)), (3, 4, 16));
    let mut s = world();
    for x in -6..=6 { for z in -6..=6 { cmd(&mut s, &format!("setblock {} 63 {} minecraft:water", x, z)); } }
    cmd(&mut s, "setblock 2 64 2 minecraft:stone");
    let id = zombie(&mut s, [0.5, 64.0, 0.5]);
    let m = s.ents.get(id).cloned().expect("zombie");
    let w = Wearer { liv: m.liv(), ground: true, vehicle: false, moved: [0.0; 3], tick: 1, w: 0.6, h: 1.95 };
    s.frost_walk(&w, 2);
    for x in -6..=6 { for z in -6..=6 {
        let inside = (x as f64) * (x as f64) + (z as f64) * (z as f64) < 16.0 && !(x == 2 && z == 2);
        assert_eq!(name(&s, [x, 63, z]) == "frosted_ice", inside, "{} {}", x, z);
    } }
}

/// FrostedIceBlock.tick alone in daylight: age 0 -> 1 -> 2 -> 3, then water; neighborChanged melts a frosted block with fewer than two
/// frosted neighbours.
#[test]
fn frosted_ice_ages_and_melts_mfin() {
    let mut s = world();
    let p = [0, 70, 0];
    cmd(&mut s, "setblock 0 70 0 minecraft:frosted_ice");
    for want in ["1", "2", "3"] {
        let st = s.s.blk(0, 70, 0).expect("cell");
        mech::frosted_tick(&mut s.s, p, st);
        let st = s.s.blk(0, 70, 0).expect("cell");
        assert_eq!(crate::redstone::pr(&s.d, st, "age"), want);
    }
    let st = s.s.blk(0, 70, 0).expect("cell");
    mech::frosted_tick(&mut s.s, p, st);
    assert_eq!(name(&s, p), "water");
    // neighbours: a pair melts, a block with two frosted neighbours stays
    // set without updates (setblock's neighbour updates would melt the pair as it is built)
    let fi = s.d.bid("frosted_ice");
    for x in 0..3 { s.s.set(x, 72, 0, fi); }
    assert!(!mech::fewer_neighbours(&s.s, [1, 72, 0], 2));
    mech::frosted_neighbor_changed(&mut s.s, [1, 72, 0], true);
    assert_eq!(name(&s, [1, 72, 0]), "frosted_ice");
    mech::frosted_neighbor_changed(&mut s.s, [0, 72, 0], true);
    assert_eq!(name(&s, [0, 72, 0]), "water");
}

/// Soul speed III on soul sand: the speed modifier 0.0405 + 0.021 (float), the movement efficiency (the block speed factor 1), one draw of
/// the level's random per location change; off the soul block on the ground both go.
#[test]
fn soul_speed_location_effects_mfin() {
    assert_eq!(mech::soul_speed_amount(3), (0.0405f32 + 0.0105f32 * 2.0) as f64);
    let mut s = world();
    cmd(&mut s, "setblock 0 63 0 minecraft:soul_sand");
    let id = zombie(&mut s, [0.5, 64.0, 0.5]);
    let mut m = s.ents.get(id).cloned().expect("zombie");
    m.equip[2] = Some(boots("soul_speed", 3)); m.ground = true;
    let mut r = s.s.rt.random.clone(); let _ = r.next_float();
    s.mech_mob_changed_block(&mut m, false);
    assert_eq!(s.s.rt.random.state(), r.state());
    assert_eq!(m.a.speed.get(mech::SOUL_SPEED_ID), Some(mech::soul_speed_amount(3)));
    assert_eq!(s.mech_speed_factor(m.id, 0.4), 1.0);
    // the same cell: no change, no draw
    let r = s.s.rt.random.clone();
    s.mech_mob_changed_block(&mut m, false);
    assert_eq!(s.s.rt.random.state(), r.state());
    m.pos = [3.5, 64.0, 0.5];
    s.mech_mob_changed_block(&mut m, false);
    assert_eq!(m.a.speed.get(mech::SOUL_SPEED_ID), None);
    assert_eq!(s.mech_speed_factor(m.id, 0.4), 0.4);
}

/// Soul speed's TICK effects every 5th tick on the ground moving on a soul block: two doubles of the entity's random for the particle, the
/// level's 0.35 chance (every tick) and then the sound's pitch on the entity's random.
#[test]
fn soul_speed_tick_draws_mfin() {
    let mut s = world();
    cmd(&mut s, "setblock 0 63 0 minecraft:soul_sand");
    let id = zombie(&mut s, [0.5, 64.0, 0.5]);
    let mut m = s.ents.get(id).cloned().expect("zombie");
    m.equip[2] = Some(boots("soul_speed", 1)); m.ground = true; m.vel = [0.1, 0.0, 0.0];
    for t in [10, 11] {
        m.tick_count = t;
        let (mut e, mut l) = (m.rng.clone(), s.s.rt.random.clone());
        if t % 5 == 0 { let _ = e.next_double(); let _ = e.next_double(); }
        if l.next_float() < 0.35 && t % 5 == 0 { let _ = e.next_float(); }
        s.mech_mob_tick_effects(&mut m);
        assert_eq!((m.rng.state(), s.s.rt.random.state()), (e.state(), l.state()), "tick {}", t);
    }
}

/// A sculk sensor hears a player mounting a boat (ENTITY_MOUNT, 6), a lever pulled (BLOCK_ACTIVATE), a lit TNT (PRIME_FUSE) and a
/// zombie's new helmet (EQUIP).
#[test]
fn sensors_hear_unit_m_events_mfin() {
    let fresh = || { let mut s = world(); cmd(&mut s, "setblock 0 64 0 minecraft:sculk_sensor"); s };
    let c = [0, 64, 0];
    let mut s = fresh();
    let b = s.add_vehicle(VKind::Boat, 0, [3.5, 64.0, 0.5], 0.0);
    let eid = s.players[0].eid;
    assert!(s.start_riding(eid, b, true));
    assert_eq!(cand(&s, c), Some(Ge::EntityMount));
    let mut s = fresh();
    cmd(&mut s, "setblock 2 64 0 minecraft:lever[face=floor]");
    let old = s.s.blk(2, 64, 0).expect("lever");
    crate::redstone::use_block(&mut s.s, [2, 64, 0]);
    s.mech_used_block(0, [2, 64, 0], old);
    assert_eq!(cand(&s, c), Some(Ge::BlockActivate));
    let mut s = fresh();
    s.tnt_lit([3, 64, 0]);
    assert_eq!(cand(&s, c), Some(Ge::PrimeFuse));
    let mut s = fresh();
    let id = zombie(&mut s, [2.5, 64.0, 0.5]);
    let mut m = s.ents.get(id).cloned().expect("zombie");
    m.first_tick = false; m.equip = Default::default();
    s.mech_mob_equip(&m);
    assert_eq!(cand(&s, c), None);
    m.equip[5] = Some(Item::new("iron_helmet", 1));
    s.mech_mob_equip(&m);
    assert_eq!(cand(&s, c), Some(Ge::Equip));
}

/// A boat on a lead: past 6 Boat.elasticRangeLeashBehaviour (0.2 of the direction x (distance - 6) against the motion), past 10 the lead
/// drops with an item.
#[test]
fn leashed_boat_mfin() {
    let mut s = world();
    let b = s.add_vehicle(VKind::Boat, 0, [8.5, 64.0, 0.5], 0.0);
    let eid = s.players[0].eid;
    let mut v = s.vehicle(b).cloned().expect("boat");
    s.boat_set_leashed(&mut v, eid);
    v.vel = [0.0; 3];
    s.mech_boat_tick_leash(&mut v);
    let f = super::mob::leash::distance_to(v.pos, s.players[0].pos) as f64;
    assert!((v.vel[0] - (-1.0 * (f - 6.0) * 0.2f32 as f64)).abs() < 1e-9, "{:?}", v.vel);
    let items = s.s.fl.items.len();
    v.pos = [12.5, 64.0, 0.5];
    s.mech_boat_tick_leash(&mut v);
    assert!(v.leash.is_none());
    assert_eq!(s.s.fl.items.len(), items + 1);
}

/// AttributeMap.save / load: bases and the permanent modifiers come back; transient ones are not written.
#[test]
fn attributes_round_trip_mfin() {
    use super::mob::attr::{Attrs, Op};
    let mut a = Kind::Zombie.attrs();
    a.follow.set("random_spawn_bonus", Op::MulBase, 0.125);
    a.kb_res.set("random_spawn_bonus", Op::Add, 0.03);
    a.speed.set("attacking", Op::Add, 0.5);
    a.max_health.base = 31.0;
    let t = super::save_more::attrs_tag(&a, &Kind::Zombie.attrs(), &[0, 1]);
    let back = nbt::parse(&nbt::write(&crate::nbt::comp(vec![("a", t)]))).expect("bytes");
    let mut b = Kind::Zombie.attrs();
    super::save_more::attrs_read(&mut b, back.get("a").expect("a"));
    assert_eq!((b.max_health.base, b.follow.value(), b.kb_res.value()), (31.0, a.follow.value(), a.kb_res.value()));
    assert_eq!(b.speed.get("attacking"), None);
    let mut p = Attrs::player(); p.max_health.base = 40.0;
    let mut q = Attrs::player();
    super::save_more::attrs_read(&mut q, &super::save_more::attrs_tag(&p, &Attrs::player(), &[0]));
    assert_eq!(q.max_health.base, 40.0);
    p.luck.base = 1.0;
    assert_eq!(super::save_more::attrs_tag(&p, &Attrs::player(), &[0]).list().len(), 2);
}

/// The other entities round trip through their tags: an arrow, primed TNT, a knot, a falling block, a chest minecart with its items, a
/// leashed boat, a zombie riding a chicken (Passengers).
#[test]
fn entities_round_trip_mfin() {
    let mut s = world();
    let z = zombie(&mut s, [2.5, 64.0, 2.5]);
    let ch = super::mob::spawn::summon(&mut s, Kind::Chicken, [2.5, 64.0, 2.5]);
    assert!(s.start_riding(z, ch, true));
    s.prime_tnt([4, 64, 4], None, Some(33));
    let k = s.knot_at([6, 64, 6]);
    let cart = s.add_vehicle(VKind::ChestMinecart, 0, [8.5, 64.0, 8.5], 0.0);
    if let Some(v) = s.bes.get_mut(&super::mob::ride::vcell(cart)) { v[4] = Some(Item::new("diamond", 3)); }
    let boat = s.add_vehicle(VKind::Boat, 3, [10.5, 64.0, 2.5], 0.0);
    let mut v = s.vehicle(boat).cloned().expect("boat"); s.boat_set_leashed(&mut v, k); if let Some(x) = s.vehicle_mut(boat) { *x = v; }
    let sand = s.d.bid("sand");
    crate::gravity::FallingEnt::saved(&mut s.s, sand, [1.5, 70.0, 1.5], [0.0, -0.5, 0.0], false, 7, 2.0, true, false, None);
    let tags: Vec<N> = s.more_entity_tags().into_iter().map(|x| x.1).collect();
    let ids: Vec<String> = tags.iter().map(|t| t.get("id").map_or("", |x| x.str()).to_string()).collect();
    for want in ["minecraft:chicken", "minecraft:tnt", "minecraft:leash_knot", "minecraft:chest_minecart", "minecraft:boat", "minecraft:falling_block"] { assert!(ids.iter().any(|x| x == want), "{} in {:?}", want, ids); }
    assert!(!ids.iter().any(|x| x == "minecraft:zombie"), "the rider is nested");
    let chicken = tags.iter().find(|t| t.get("id").map_or("", |x| x.str()) == "minecraft:chicken").expect("chicken");
    assert_eq!(chicken.get("Passengers").map(|l| l.list().len()), Some(1));
    let mut s2 = world();
    for t in &tags { let back = nbt::parse(&nbt::write(t)).expect("bytes"); s2.load_entity(&back); }
    let z2 = s2.ents.live().find(|m| m.kind == Kind::Zombie).map(|m| m.id).expect("zombie back");
    let c2 = s2.vehicle_id(z2).expect("riding");
    assert_eq!(s2.ents.get(c2).map(|m| m.kind), Some(Kind::Chicken));
    assert_eq!(s2.ents.tnt.iter().map(|t| t.fuse).collect::<Vec<_>>(), vec![33]);
    assert!(s2.ents.leash.knots.iter().any(|k| k.pos == [6, 64, 6]));
    let c2 = s2.ents.ride.vehicles.iter().flatten().find(|v| v.kind == VKind::ChestMinecart).map(|v| v.id).expect("cart");
    assert_eq!(s2.bes.get(&super::mob::ride::vcell(c2)).and_then(|v| v[4].clone()), Some(Item::new("diamond", 3)));
    let b2 = s2.ents.ride.vehicles.iter().flatten().find(|v| v.kind == VKind::Boat).cloned().expect("boat");
    assert_eq!(b2.wood, 3);
    assert_eq!(b2.leash.as_ref().and_then(|d| d.delayed), Some(super::mob::leash::Delayed::Pos([6, 64, 6])));
    assert!(s2.s.rt.falling.iter().any(|e| e.state == sand && e.time == 7));
    // the second save gives the same tags (the generated UUIDs aside)
    let mut again: Vec<N> = s2.more_entity_tags().into_iter().map(|x| x.1).collect();
    let strip = |t: &mut N| { t.put("UUID", N::Int(0)); if let Some(N::List(l)) = t.get("Passengers").cloned() { let l: Vec<N> = l.into_iter().map(|mut p| { p.put("UUID", N::Int(0)); p }).collect(); t.put("Passengers", N::List(l)); } };
    let mut first = tags.clone();
    for t in first.iter_mut().chain(again.iter_mut()) { strip(t); }
    for t in &first {
        let id = t.get("id").map_or("", |x| x.str());
        if matches!(id, "minecraft:boat") { continue; }
        assert!(again.iter().any(|u| nbt::diff(t, u, 0.0, "").is_none()), "{} not saved the same", id);
    }
}

/// The player's experience, ender chest and attributes go into its tag and come back.
#[test]
fn player_xp_and_ender_chest_mfin() {
    let mut s = world();
    let eid = s.players[0].eid;
    { let x = s.ents.thrown.xp.entry(eid).or_default(); x.level = 7; x.progress = 0.25; x.total = 120; x.score = 99; }
    s.players[0].ender[3] = Some(Item::new("emerald", 12));
    s.players[0].xp_seed = -5;
    s.players[0].attrs.max_health.base = 30.0;
    let t = s.player_tag(&s.players[0], 0);
    let back = nbt::parse(&nbt::write(&t)).expect("bytes");
    let mut s2 = world();
    s2.load_player_more(0, &back);
    let e2 = s2.players[0].eid;
    let x = s2.ents.thrown.xp.get(&e2).cloned().expect("xp");
    assert_eq!((x.level, x.progress, x.total, x.score), (7, 0.25, 120, 99));
    assert_eq!(s2.players[0].ender[3], Some(Item::new("emerald", 12)));
    assert_eq!((s2.players[0].xp_seed, s2.players[0].attrs.max_health.base), (-5, 30.0));
}

/// A stored record's free tickets are taken over by the record of the same type; another type is refused.
#[test]
fn poi_tickets_mfin() {
    let mut s = world();
    cmd(&mut s, "setblock 3 64 3 minecraft:composter");
    let c = [3, 64, 3];
    if s.s.rt.poi.get_type(c).is_none() { s.s.rt.poi.add(c, crate::poi::PoiType::for_state(&s.d, s.s.blk(3, 64, 3).expect("b")).expect("poi")); }
    assert_eq!(s.s.rt.poi.get_free_tickets(c), 1);
    assert!(s.s.rt.poi.set_free_tickets(c, "minecraft:farmer", 0));
    assert_eq!(s.s.rt.poi.get_free_tickets(c), 0);
    assert!(!s.s.rt.poi.set_free_tickets(c, "minecraft:armorer", 1));
    assert!(!s.s.rt.poi.set_free_tickets([9, 64, 9], "minecraft:farmer", 1));
}

/// A tick count's flyDist flap: a parrot flaps again only after its flyDist passed nextFlap; the JRandom states are untouched by events.
#[test]
fn parrot_fly_dist_flap_mfin() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 minecraft:sculk_sensor");
    let id = super::mob::spawn::summon(&mut s, Kind::Parrot, [2.5, 66.0, 0.5]);
    let mut m = s.ents.get(id).cloned().expect("parrot");
    if let Some(p) = m.pet.as_mut() { p.flap_speed = 1.0; }
    let r = s.s.rt.random.clone();
    s.mech_after_move(&mut m, [0.5, 0.0, 0.0], true);
    assert_eq!(cand(&s, [0, 64, 0]), Some(Ge::Flap));
    let p = s.ents.mech.per.get(&id).cloned().expect("per");
    assert!((p.next_flap - (p.fly_dist + 0.5)).abs() < 1e-6);
    s.mech_after_move(&mut m, [0.1, 0.0, 0.0], true);
    assert_eq!(s.ents.mech.per.get(&id).map(|p| p.next_flap), Some(p.next_flap));
    assert_eq!(s.s.rt.random.state(), r.state());
    let _ = JRandom::new(0);
}
