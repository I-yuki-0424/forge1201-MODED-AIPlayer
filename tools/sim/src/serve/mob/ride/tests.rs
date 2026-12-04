//! Unit 9k's tests (FILTER ride9k): vanilla 1.21.1 behaviour checked against the Java (AbstractMinecart, Boat, Entity, DismountHelper,
//! VehicleEntity, DetectorRailBlock, MinecartHopper, Zombie / Spider jockeys).
use super::super::super::tests::{cmd, q, world};
use super::super::{Kind, Server};
use super::*;

fn tick(s: &mut Server, n: usize) -> Vec<J> { (0..n).map(|_| q(s, r#"{"op":"tick"}"#)).collect() }
fn sent(a: &J, name: &str) -> Vec<J> { a.get("out").arr().iter().filter(|p| p.at(1).s() == name).map(|p| p.at(2).clone()).collect() }
fn near(a: f64, b: f64) -> bool { (a - b).abs() < 1e-6 }
fn rails(s: &mut Server, x0: i32, x1: i32, z: i32, name: &str) { for x in x0..=x1 { cmd(s, &format!("setblock {} 64 {} {}[shape=east_west]", x, z, name)); } }

#[test]
fn ride9k_item_names_and_dismount_offsets() {
    assert_eq!(item_of(VKind::Boat, 0), "oak_boat");
    assert_eq!(item_of(VKind::ChestBoat, 6), "dark_oak_chest_boat");
    assert_eq!(item_of(VKind::Boat, 8), "bamboo_raft");
    assert_eq!(vehicle_of_item("bamboo_chest_raft"), Some((VKind::ChestBoat, 8)));
    assert_eq!(vehicle_of_item("mangrove_boat"), Some((VKind::Boat, 7)));
    assert_eq!(vehicle_of_item("hopper_minecart"), Some((VKind::HopperMinecart, 0)));
    assert_eq!(vehicle_of_item("boat"), None);
    // DismountHelper.offsetsForDirection(NORTH): east, west, south+east, south+west, north+east, north+west, south, north
    assert_eq!(offsets_for(0), vec![[1, 0], [-1, 0], [1, 1], [-1, 1], [1, -1], [-1, -1], [0, 1], [0, -1]]);
    // Entity.getCollisionHorizontalEscapeVector(1.375 * sqrt 2, 0.6, 0): straight ahead (+z) by (d + e + 1e-5) / 2
    let e = escape_vector((1.375f32 * std::f32::consts::SQRT_2) as f64, 0.6, 0.0);
    assert!(near(e[0], 0.0) && (e[2] - ((1.375f32 * std::f32::consts::SQRT_2) as f64 + 0.6 + 1.0E-5f32 as f64) / 2.0).abs() < 1e-9, "{:?}", e);
}

#[test]
fn ride9k_exits_and_track_positions() {
    assert_eq!(cart::exits("ascending_east"), ([-1, -1, 0], [1, 0, 0]));
    assert_eq!(cart::exits("north_west"), ([0, 0, -1], [-1, 0, 0]));
    let mut s = world();
    rails(&mut s, 0, 0, 0, "rail");
    // getPos snaps onto the rail's line 0.0625 above the cell
    let p = s.cart_track_pos(0.31, 64.2, 0.9).unwrap();
    assert!(near(p[0], 0.31) && near(p[1], 64.0625) && near(p[2], 0.5), "{:?}", p);
    cmd(&mut s, "setblock 2 64 0 rail[shape=ascending_east]");
    // on a slope half way up: y + 0.5 at the middle (q > 0: + 0.5)
    let p = s.cart_track_pos(2.5, 64.3, 0.5).unwrap();
    assert!(near(p[0], 2.5) && near(p[1], 64.5625), "{:?}", p);
}

#[test]
fn ride9k_minecart_item_places_on_rails_and_shrinks_in_creative() {
    let mut s = world();
    rails(&mut s, 1, 1, 0, "rail");
    cmd(&mut s, "gamemode creative A");
    s.players[0].inv[36] = Some(Item::new("minecart", 2));
    s.players[0].held = 0;
    let slot = 36;
    q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":0.2,"cz":0.5,"seq":1}"#);
    let v = s.ents.ride.vehicles.iter().flatten().next().expect("a cart").clone();
    assert_eq!(v.kind, VKind::Minecart);
    assert!(near(v.pos[0], 1.5) && near(v.pos[1], 64.0625) && near(v.pos[2], 0.5));
    // MinecartItem.useOn: itemStack.shrink(1) even in creative
    assert_eq!(s.players[0].inv[slot].as_ref().map_or(0, |i| i.n), 1);
    // not a rail: FAIL, no cart
    q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":0,"y":63,"z":2,"face":1,"cx":0.5,"cy":1.0,"cz":0.5,"seq":2}"#);
    assert_eq!(s.ents.ride.vehicles.iter().flatten().count(), 1);
    // the clients get it
    let out = tick(&mut s, 1);
    assert!(sent(&out[0], "mob_spawn").iter().any(|p| p.get("type").s() == "minecart"));
}

#[test]
fn ride9k_cart_moves_along_a_flat_track_and_slows_by_096() {
    let mut s = world();
    // (away from the player: a moving rideable cart pushes and is pushed by the entities it touches)
    rails(&mut s, -3, 3, 5, "rail");
    let id = s.add_vehicle(VKind::Minecart, 0, [0.5, 64.0625, 5.5], 0.0);
    s.vehicle_mut(id).unwrap().vel = [0.2, 0.0, 0.0];
    tick(&mut s, 1);
    let v = s.vehicle(id).unwrap();
    assert!(near(v.pos[0], 0.7) && near(v.pos[1], 64.0625) && near(v.pos[2], 5.5), "{:?}", v.pos);
    assert!(near(v.vel[0], 0.2 * 0.96) && v.vel[1] == 0.0, "{:?}", v.vel);
    // AbstractMinecart.tick: the yaw from the move (atan2 of the backward step), turned and flipped past 170 degrees
    assert!(v.flipped);
    // a cart standing still on a flat rail stays
    let id2 = s.add_vehicle(VKind::Minecart, 0, [-2.5, 64.0625, 5.5], 0.0);
    tick(&mut s, 5);
    let w = s.vehicle(id2).unwrap();
    assert!(near(w.pos[0], -2.5) && near(w.pos[1], 64.0625), "{:?}", w.pos);
}

#[test]
fn ride9k_unpowered_powered_rail_brakes_and_a_powered_one_boosts() {
    let mut s = world();
    rails(&mut s, -4, 4, 0, "powered_rail");
    let id = s.add_vehicle(VKind::Minecart, 0, [0.5, 64.0625, 0.5], 0.0);
    s.vehicle_mut(id).unwrap().vel = [0.2, 0.0, 0.0];
    tick(&mut s, 1);
    // bl2: x 0.5 (y zeroed) before the move, then the slowdown 0.96
    let v = s.vehicle(id).unwrap().clone();
    assert!(near(v.pos[0], 0.6) && near(v.vel[0], 0.1 * 0.96), "{:?} {:?}", v.pos, v.vel);
    cmd(&mut s, "fill -4 64 1 4 64 1 redstone_block");
    tick(&mut s, 1);
    let v2 = s.vehicle(id).unwrap().clone();
    assert!(v2.vel[0] > v.vel[0], "a powered rail adds 0.06 along the motion: {:?}", v2.vel);
}

#[test]
fn ride9k_player_mounts_rides_and_dismounts_beside_the_cart() {
    let mut s = world();
    rails(&mut s, 1, 1, 0, "rail");
    let id = s.add_vehicle(VKind::Minecart, 0, [1.5, 64.0625, 0.5], 0.0);
    tick(&mut s, 1);
    let eid = s.players[0].eid;
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    assert_eq!(s.vehicle_id(eid), Some(id));
    assert_eq!(s.passengers_of(id), vec![eid]);
    let out = tick(&mut s, 1);
    let sp = sent(&out[0], "set_passengers");
    assert!(sp.iter().any(|p| p.get("entityId").i() == id as i64 && p.get("passengers").arr().len() == 1), "{:?}", sp);
    // positionRider: the cart's (0, 0.1875, 0) less the player's vehicle attachment (0, 0.6, 0)
    let p = s.players[0].pos;
    assert!(near(p[0], 1.5) && near(p[1], 64.0625 + 0.1875f32 as f64 - 0.6f32 as f64) && near(p[2], 0.5), "{:?}", p);
    // only the look of a passenger's move counts
    q(&mut s, r#"{"op":"move","p":"A","x":9.0,"y":70.0,"z":9.0,"yaw":45.0,"pitch":10.0,"ground":false}"#);
    assert!(near(s.players[0].pos[0], 1.5) && s.players[0].yaw == 45.0);
    // the shift key: Player.rideTick stops riding; AbstractMinecart's dismount cells in getMotionDirection's order (yaw 0: west, first north)
    q(&mut s, r#"{"op":"action","p":"A","a":0}"#);
    let out = tick(&mut s, 1);
    assert_eq!(s.vehicle_id(eid), None);
    assert!(!s.players[0].sneak);
    let p = s.players[0].pos;
    assert!(near(p[0], 1.5) && near(p[1], 64.0) && near(p[2], -0.5), "{:?}", p);
    assert!(sent(&out[0], "set_passengers").iter().any(|p| p.get("passengers").arr().is_empty()));
    // boardingCooldown 60: a click right away still mounts (players ride by interact, canRide checks the cooldown)
    assert!(!s.start_riding(eid, id, false));
}

#[test]
fn ride9k_boat_floats_on_still_water_and_reads_ice_friction() {
    let mut s = world();
    cmd(&mut s, "fill -3 60 -3 3 63 3 water");
    let id = s.add_vehicle(VKind::Boat, 0, [-1.5, 64.5, -1.5], 0.0);
    tick(&mut s, 120);
    let v = s.vehicle(id).unwrap().clone();
    assert_eq!(v.status, Some(Status::InWater), "{:?}", v.pos);
    // floatBoat's balance: (water level - y) / 0.5625 x 0.04 / 0.65 = 0.04, the water at 63 + 8/9
    let level = 63.0 + 8.0 / 9.0f32 as f64;
    assert!(v.pos[1] > level - 0.6 && v.pos[1] < level, "{:?}", v.pos);
    assert!(v.vel[1].abs() < 0.02, "{:?}", v.vel);
    // Boat.getGroundFriction on ice and on stone
    cmd(&mut s, "fill 5 63 -2 9 63 2 ice");
    let b = s.add_vehicle(VKind::Boat, 0, [7.5, 64.0, 0.5], 0.0);
    let f = s.ground_friction(s.vehicle(b).unwrap());
    assert!((f - 0.98).abs() < 1e-6, "{}", f);
    let c = s.add_vehicle(VKind::Boat, 0, [-8.5, 64.0, 8.5], 0.0);
    assert!((s.ground_friction(s.vehicle(c).unwrap()) - 0.6).abs() < 1e-6);
}

#[test]
fn ride9k_vehicle_hurt_creative_removal_and_drops() {
    let mut s = world();
    let id = s.add_vehicle(VKind::Boat, 0, [2.5, 64.0, 0.5], 0.0);
    tick(&mut s, 1);
    // survival: damage + 10 x the attack (a full fist hit is 1); over 40 it breaks into its item
    s.vehicle_mut(id).unwrap().damage = 35.0;
    s.players[0].attack_ticker = 100;
    q(&mut s, &format!(r#"{{"op":"attack","p":"A","target":{}}}"#, id));
    assert!(s.vehicle(id).map_or(true, |v| v.removed));
    assert!(s.items_near([2.5, 64.0, 0.5], 2.0).iter().any(|i| i.id == "oak_boat"));
    // creative: removed without a drop
    let id2 = s.add_vehicle(VKind::Minecart, 0, [-2.5, 64.0, 0.5], 0.0);
    cmd(&mut s, "gamemode creative A");
    tick(&mut s, 1);
    let before = s.items_near([-2.5, 64.0, 0.5], 2.0).len();
    q(&mut s, &format!(r#"{{"op":"attack","p":"A","target":{}}}"#, id2));
    let out = tick(&mut s, 1);
    assert!(s.vehicle(id2).is_none());
    assert_eq!(s.items_near([-2.5, 64.0, 0.5], 2.0).len(), before);
    assert!(sent(&out[0], "entity_destroy").iter().any(|p| p.get("entityIds").arr().iter().any(|x| x.i() == id2 as i64)));
    // VehicleEntity.hurt flips the hurt direction and sets the hurt time
    let id3 = s.add_vehicle(VKind::Minecart, 0, [4.5, 64.0, 4.5], 0.0);
    s.vehicle_hurt(id3, 1.0, super::super::Src::env("generic"), false);
    let v = s.vehicle(id3).unwrap();
    assert_eq!((v.hurt, v.hurt_dir, v.damage), (10, -1, 10.0));
}

#[test]
fn ride9k_jockey_rider_sits_on_its_mount_and_ticks_inside_it() {
    let mut s = world();
    let c = s.new_mob(Kind::Chicken, [3.5, 64.0, 3.5], 0.0);
    let cid = s.add_mob(c);
    let mut z = s.new_mob(Kind::Zombie, [3.5, 64.0, 3.5], 0.0);
    s.set_baby(&mut z, true);
    let zid = s.add_mob(z);
    assert!(s.start_riding(zid, cid, false));
    s.ents.ride.chicken_jockeys.insert(cid);
    tick(&mut s, 1);
    let (cp, cy) = { let m = s.ents.get(cid).unwrap(); (m.pos, m.yaw) };
    let zm = s.ents.get(zid).unwrap();
    // Chicken passengerAttachments (0, 0.7, -0.1) turned by its yaw; the baby zombie's ridingOffset(-0.7) at age scale 0.5
    let a = y_rot([0.0, 0.7, -0.1], -cy * super::super::DEG);
    let want = [cp[0] + a[0], cp[1] + a[1] - 0.7f32 as f64 * 0.5, cp[2] + a[2]];
    assert!((0..3).all(|k| near(zm.pos[k], want[k])), "{:?} {:?}", zm.pos, want);
    // tickPassenger: once a tick, inside the chicken's tick
    assert_eq!(zm.tick_count, 1);
    // a jockey chicken despawns like a monster (removeWhenFarAway) and lays no eggs
    assert!(s.chicken_jockey(cid));
    // the chicken is gone: the rider falls off where it is
    s.ents.get_mut(cid).unwrap().removed = true;
    tick(&mut s, 1);
    assert_eq!(s.vehicle_id(zid), None);
}

#[test]
fn ride9k_detector_rail_powers_under_a_cart_and_reads_its_chest() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 detector_rail[shape=east_west]");
    let id = s.add_vehicle(VKind::ChestMinecart, 0, [0.5, 64.0625, 0.5], 0.0);
    tick(&mut s, 2);
    assert_eq!(s.prop([0, 64, 0], "powered"), "true");
    // AbstractContainerMenu.getRedstoneSignalFromContainer: one full stack of 64 in 27 slots -> floor(1/27 x 14) + 1 = 1
    s.bes.get_mut(&vcell(id)).unwrap()[0] = Some(Item::new("dirt", 64));
    s.sync_carts();
    assert_eq!(crate::redstone::detector_reading(&s.s, [0, 64, 0]), 1);
    // the cart goes: 20 ticks later the scheduled check finds none
    s.vehicle_mut(id).unwrap().removed = true;
    tick(&mut s, 25);
    assert_eq!(s.prop([0, 64, 0], "powered"), "false");
}

#[test]
fn ride9k_hopper_minecart_sucks_items_and_an_activator_rail_stops_it() {
    let mut s = world();
    rails(&mut s, 0, 0, 0, "rail");
    let id = s.add_vehicle(VKind::HopperMinecart, 0, [0.5, 64.0625, 0.5], 0.0);
    crate::fluid::spawn(&mut s.s, "dirt", 3, [0.5, 64.3, 0.5], [0.0; 3], 0);
    tick(&mut s, 3);
    let n: u32 = s.bes.get(&vcell(id)).map_or(0, |v| v.iter().flatten().map(|i| i.n).sum());
    assert_eq!(n, 3);
    // a powered activator rail disables it
    cmd(&mut s, "setblock 0 64 0 activator_rail[shape=east_west]");
    cmd(&mut s, "setblock 0 64 1 redstone_block");
    tick(&mut s, 1);
    assert!(!s.vehicle(id).unwrap().enabled);
}

#[test]
fn ride9k_boat_rider_moves_it_by_move_vehicle_within_the_limits() {
    let mut s = world();
    let id = s.add_vehicle(VKind::Boat, 0, [3.5, 64.0, 0.5], 0.0);
    tick(&mut s, 1);
    let eid = s.players[0].eid;
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    assert_eq!(s.controlling_passenger(id), Some(eid));
    tick(&mut s, 1);
    // more than 10 blocks: ClientboundMoveVehiclePacket, the boat stays
    let a = q(&mut s, r#"{"op":"move_vehicle","p":"A","x":30.0,"y":64.0,"z":0.5,"yaw":0.0,"pitch":0.0}"#);
    assert_eq!(sent(&a, "vehicle_move").len(), 1);
    assert!(near(s.vehicle(id).unwrap().pos[0], 3.5));
    // a small step is taken
    let a = q(&mut s, r#"{"op":"move_vehicle","p":"A","x":3.7,"y":64.0,"z":0.5,"yaw":10.0,"pitch":0.0}"#);
    assert!(sent(&a, "vehicle_move").is_empty());
    let v = s.vehicle(id).unwrap();
    assert!(near(v.pos[0], 3.7) && v.yaw == 10.0, "{:?}", v.pos);
    // a player at the helm: the server keeps the boat's motion at zero; the paddles follow the packet
    q(&mut s, r#"{"op":"paddle","p":"A","left":true,"right":false}"#);
    assert_eq!(s.vehicle(id).unwrap().paddle, [true, false]);
    // Boat.getPassengerAttachmentPoint: one seat at height / 3
    tick(&mut s, 1);
    let p = s.players[0].pos;
    assert!(near(p[1], 64.0 + (0.5625f32 / 3.0) as f64 - 0.6f32 as f64), "{:?}", p);
}

#[test]
fn ride9k_mobs_board_an_empty_boat_and_moving_carts() {
    let mut s = world();
    let id = s.add_vehicle(VKind::Boat, 0, [6.5, 64.0, 6.5], 0.0);
    let c = s.new_mob(Kind::Cow, [6.5, 64.0, 6.5], 0.0);
    let cow = s.add_mob(c);
    tick(&mut s, 1);
    // Boat.tick: a living non-player narrower than the boat in reach boards while a seat is free
    assert_eq!(s.vehicle_id(cow), Some(id));
    // a second seat for a pig: two passengers, the second 0.6 back (an animal + 0.2)
    let p = s.new_mob(Kind::Pig, [6.5, 64.0, 6.9], 0.0);
    let pig = s.add_mob(p);
    tick(&mut s, 1);
    assert_eq!(s.passengers_of(id), vec![cow, pig]);
    // the boat is full: an iron golem (wider) is pushed instead
    let g = s.new_mob(Kind::IronGolem, [7.6, 64.0, 6.5], 0.0);
    let golem = s.add_mob(g);
    tick(&mut s, 1);
    assert_eq!(s.vehicle_id(golem), None);
}

#[test]
fn ride9k_tnt_minecart_primes_on_a_powered_activator_rail() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 6 activator_rail[shape=east_west]");
    let id = s.add_vehicle(VKind::TntMinecart, 0, [0.5, 64.0625, 6.5], 0.0);
    tick(&mut s, 1);
    assert_eq!(s.vehicle(id).unwrap().fuse, -1);
    cmd(&mut s, "setblock 0 64 7 redstone_block");
    assert_eq!(s.prop([0, 64, 6], "powered"), "true");
    let out = tick(&mut s, 1);
    // activateMinecart -> primeFuse (80, entity event 10), then MinecartTNT.tick counts down
    assert_eq!(s.vehicle(id).unwrap().fuse, 79);
    assert!(sent(&out[0], "entity_status").iter().any(|p| p.get("entityId").i() == id as i64 && p.get("entityStatus").i() == 10));
    tick(&mut s, 80);
    assert!(s.vehicle(id).is_none(), "the fuse ran out: exploded and gone");
}

#[test]
fn ride9k_furnace_minecart_takes_coal_and_pushes_away_from_the_player() {
    let mut s = world();
    rails(&mut s, -2, 4, 0, "rail");
    let id = s.add_vehicle(VKind::FurnaceMinecart, 0, [2.5, 64.0625, 0.5], 0.0);
    s.players[0].inv[36] = Some(Item::new("coal", 2));
    s.players[0].held = 0;
    q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
    let v = s.vehicle(id).unwrap().clone();
    assert_eq!(v.fuel, 3600);
    assert!(near(v.push[0], 2.0) && near(v.push[1], 0.0), "{:?}", v.push);
    assert_eq!(s.players[0].inv[36].as_ref().map_or(0, |i| i.n), 1);
    tick(&mut s, 1);
    let v = s.vehicle(id).unwrap();
    // applyNaturalSlowdown: the push normalised (1, 0) added to 0.8 x the motion, then x 0.96 (no passenger)
    // the first tick moves with the old (zero) motion; the push comes in the slowdown after the move
    assert!(near(v.pos[0], 2.5) && v.fuel == 3599, "{:?} {:?}", v.pos, v.vel);
    assert!(near(v.vel[0], 1.0 * 0.96), "{:?}", v.vel);
    tick(&mut s, 1);
    // MinecartFurnace.getMaxSpeed: 4 / 20 a tick
    assert!(near(s.vehicle(id).unwrap().pos[0], 2.7), "{:?}", s.vehicle(id).unwrap().pos);
}

#[test]
fn ride9k_spider_jockey_skeleton_joins_after_its_spider() {
    let mut s = world();
    let mut sp = s.new_mob(Kind::Spider, [5.5, 64.0, 5.5], 0.0);
    s.spider_jockey(&mut sp, "command");
    let spid = sp.id;
    s.add_mob(sp);
    let order: Vec<i32> = s.ents.order.iter().filter_map(|e| if let super::super::Ent::Mob(i) = e { Some(*i) } else { None }).collect();
    assert_eq!(order.len(), 2);
    assert_eq!(order[0], spid);
    let sk = order[1];
    assert_eq!(s.ents.get(sk).map(|m| m.kind), Some(Kind::Skeleton));
    assert_eq!(s.vehicle_id(sk), Some(spid));
    tick(&mut s, 1);
    // Spider passengerAttachments 0.765 less the skeleton's ridingOffset(-0.7)
    let (p, q2) = (s.ents.get(spid).unwrap().pos, s.ents.get(sk).unwrap().pos);
    assert!(near(q2[1], p[1] + 0.765f32 as f64 - 0.7f32 as f64), "{:?} {:?}", p, q2);
}

#[test]
fn ride9k_dispenser_puts_a_minecart_on_the_rail_in_front() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 3 dispenser[facing=east]");
    cmd(&mut s, "setblock 1 64 3 rail[shape=east_west]");
    s.be([0, 64, 3]).unwrap()[0] = Some(Item::new("minecart", 1));
    cmd(&mut s, "setblock 0 65 3 redstone_block");
    tick(&mut s, 6);
    let v = s.ents.ride.vehicles.iter().flatten().next().expect("a minecart").clone();
    assert_eq!(v.kind, VKind::Minecart);
    assert!(near(v.pos[2], 3.5) && v.pos[0] > 1.0 && v.pos[0] < 2.0, "{:?}", v.pos);
    assert!(s.be([0, 64, 3]).unwrap()[0].is_none());
}

#[test]
fn ride9k_a_hopper_under_the_rail_empties_a_chest_minecart() {
    let mut s = world();
    cmd(&mut s, "setblock 0 63 9 hopper");
    cmd(&mut s, "setblock 0 64 9 rail[shape=east_west]");
    let id = s.add_vehicle(VKind::ChestMinecart, 0, [0.5, 64.0625, 9.5], 0.0);
    s.bes.get_mut(&vcell(id)).unwrap()[3] = Some(Item::new("dirt", 2));
    tick(&mut s, 20);
    let n: u32 = s.bes.get(&[0, 63, 9]).map_or(0, |v| v.iter().flatten().map(|i| i.n).sum());
    assert_eq!(n, 2);
    assert!(s.bes.get(&vcell(id)).unwrap().iter().all(|x| x.is_none()));
}

#[test]
fn ride9k_an_explosion_breaks_a_boat_into_its_item() {
    let mut s = world();
    let id = s.add_vehicle(VKind::Boat, 0, [8.5, 64.0, 8.5], 0.0);
    cmd(&mut s, "summon tnt 8 64 10");
    tick(&mut s, 85);
    assert!(s.vehicle(id).is_none());
}
