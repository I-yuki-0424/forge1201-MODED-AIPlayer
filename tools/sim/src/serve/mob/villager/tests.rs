//! The villager against vanilla 1.21.1 (each test names what it holds to).
use super::behaviors::{HarvestFarmland, TradeWithVillager, VillagerMakeLove};
use super::gossip::{GossipType, Gossips};
use super::sensors::{hostile_distance, is_close_hostile};
use super::*;
use crate::jrand::JRandom;
use crate::serve::mob::brain::behavior::Task;
use crate::serve::mob::brain::sensor::SensorImpl;
use crate::serve::mob::brain::{Act, Exp, MemSt, Schedule};
use crate::serve::mob::Liv;
use crate::serve::mob::spawn;
use crate::serve::mob::tests::flat;
use crate::serve::tests::q;

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s }
fn put(s: &mut Server, p: [i32; 3], name: &str, props: &[(&str, &str)]) {
    let pr: Vec<(String, String)> = props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let st = if pr.is_empty() { s.d.bid(name) } else { s.d.state_of(name, &pr).expect("state") };
    s.s.set(p[0], p[1], p[2], st);
}
fn tick(s: &mut Server) -> crate::json::J { q(s, r#"{"op":"tick"}"#) }
fn vil(s: &Server, id: i32) -> &Vil { s.ents.get(id).and_then(|m| m.vil.as_deref()).expect("villager") }
fn brain(s: &Server, id: i32) -> &Brain { s.ents.get(id).and_then(|m| m.brain.as_deref()).expect("brain") }
/// Runs `f` with the mob and its brain taken out, as during its brain's tick.
fn with<R>(s: &mut Server, id: i32, f: impl FnOnce(&mut Server, &mut Mob, &mut Brain) -> R) -> R {
    let i = s.ents.ix[&id];
    let mut m = s.ents.mobs[i].take().expect("mob");
    let mut br = m.brain.take().expect("brain");
    let r = f(s, &mut m, &mut br);
    m.brain = Some(br);
    s.ents.mobs[i] = Some(m);
    r
}
fn red_bed(s: &mut Server, head: [i32; 3]) {
    put(s, head, "red_bed", &[("facing", "north"), ("part", "head"), ("occupied", "false")]);
    put(s, [head[0], head[1], head[2] + 1], "red_bed", &[("facing", "north"), ("part", "foot"), ("occupied", "false")]);
}
fn occupied(s: &Server, p: [i32; 3]) -> String { s.s.blk(p[0], p[1], p[2]).and_then(|b| s.d.prop_any(b, "occupied")).unwrap_or_default() }

/// Villager.createAttributes (speed 0.5, follow range 48), 0.6 x 1.95 with eye 1.62, CREATURE that never despawns, tracking range 10;
/// the brain: MEMORY_TYPES and SENSOR_TYPES in order, core + idle active, the default schedule for adults; a summoned villager takes
/// its type from the biome and has no profession.
#[test]
fn villager_attributes_dimensions_and_brain() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 3.5]);
    let m = s.ents.get(id).expect("villager");
    assert_eq!((m.a.speed.value(), m.a.follow.base, m.max_hp()), (0.5, 48.0, 20.0));
    assert_eq!((m.w, m.h, m.eye), (0.6, 1.95, 1.62));
    assert_eq!((Kind::Villager.cat(), Kind::Villager.tracking(), Kind::of("minecraft:villager")), (super::super::Cat::Creature, 10, Some(Kind::Villager)));
    assert!(!s.remove_when_far(m) && m.can_pick_up && !m.baby);
    let v = vil(&s, id);
    assert_eq!((v.prof, v.level, v.ty, v.food), (Prof::None, 1, VType::Plains, 0));
    let br = brain(&s, id);
    let sn: Vec<&str> = br.sensors.iter().map(|x| x.imp.name()).collect();
    assert_eq!(sn, ["nearest_living_entities", "nearest_players", "nearest_items", "nearest_bed", "hurt_by", "villager_hostiles", "villager_babies", "secondary_pois", "golem_detected"]);
    assert_eq!(br.sensors[8].scan, 200);
    assert_eq!(br.sensors[7].scan, 40);
    assert!(br.is_active(Act::Core) && br.schedule.name == "villager_default");
    assert!(MEMORY_TYPES.iter().all(|&mm| br.check(mm, MemSt::Registered)));
    assert_eq!((VType::by_biome("minecraft:snowy_taiga"), VType::by_biome("mangrove_swamp"), VType::by_biome("forest")), (VType::Snow, VType::Swamp, VType::Plains));
}

/// AcquirePoi -> AssignProfessionFromJobSite: a fletching table next to an unemployed villager becomes its potential job site (one ticket
/// taken) and, within 2 of it, its JOB_SITE and the fletcher profession (entity event 14, the brain refreshed with the fletcher's work
/// package). Breaking the table: ValidateNearbyPoi forgets the job site and ResetProfession (level 1, no xp) makes it unemployed again.
#[test]
fn villager_profession_from_fletching_table_and_reset() {
    let mut s = world();
    put(&mut s, [2, 64, 0], "fletching_table", &[]);
    let id = spawn::summon(&mut s, Kind::Villager, [2.5, 64.0, 1.5]);
    let mut got = false;
    for _ in 0..300 { tick(&mut s); if vil(&s, id).prof == Prof::Fletcher { got = true; break; } }
    assert!(got, "no profession");
    assert_eq!(gpos(brain(&s, id), Mem::JobSite), Some([2, 64, 0]));
    assert_eq!(s.s.rt.poi.get_free_tickets([2, 64, 0]), 0);
    assert!(!brain(&s, id).has(Mem::PotentialJobSite));
    put(&mut s, [2, 64, 0], "air", &[]);
    for _ in 0..3 { tick(&mut s); }
    assert_eq!(vil(&s, id).prof, Prof::None);
    assert!(!brain(&s, id).has(Mem::JobSite));
}

/// Brain.updateActivityFromSchedule with Schedule.VILLAGER_DEFAULT: idle from 10, work from 2000 (JOB_SITE present), meet from 9000
/// (MEETING_POINT present), idle from 11000, rest from 12000 until 10 the next day; without a meeting point MEET falls back to IDLE; a
/// baby's VILLAGER_BABY plays from 3000.
#[test]
fn villager_schedule_switches_activities_through_a_day() {
    let mut s = world();
    put(&mut s, [3, 64, 0], "fletching_table", &[]);
    put(&mut s, [-3, 64, 0], "bell", &[]);
    let id = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 0.5]);
    let mut br = brain(&s, id).clone();
    br.put(Mem::JobSite, gval([3, 64, 0]));
    br.put(Mem::MeetingPoint, gval([-3, 64, 0]));
    let mut g = 100_000;
    let mut at = |br: &mut Brain, day: i64| { g += 21; br.update_activity_from_schedule(day, g); br.active_non_core() };
    assert_eq!(at(&mut br, 1000), Some(Act::Idle));
    assert_eq!(at(&mut br, 2000), Some(Act::Work));
    assert_eq!(at(&mut br, 9000), Some(Act::Meet));
    assert_eq!(at(&mut br, 11000), Some(Act::Idle));
    assert_eq!(at(&mut br, 12000), Some(Act::Rest));
    assert_eq!(at(&mut br, 24005), Some(Act::Rest));
    assert_eq!(at(&mut br, 24010), Some(Act::Idle));
    br.erase(Mem::MeetingPoint);
    assert_eq!(at(&mut br, 9500), Some(Act::Idle));
    // at most once in 21 ticks of game time
    br.last_schedule_update = 0;
    br.update_activity_from_schedule(13000, 10);
    assert_eq!(br.active_non_core(), Some(Act::Idle));
    assert_eq!(Schedule::villager_baby().activity_at(3000), Act::Play);
    assert_eq!(Schedule::villager_baby().activity_at(12500), Act::Rest);
    // the real brain switches on its own through UpdateActivityFromSchedule (priority 99)
    s.day = 12500;
    for _ in 0..30 { tick(&mut s); }
    assert_eq!(brain(&s, id).active_non_core(), Some(Act::Rest));
}

/// At night (REST) a villager claims the bed next to it (AcquirePoi HOME, ticket taken), lies down (SleepInBed: OCCUPIED on both halves,
/// SLEEPING pose 0.2 x 0.2 at the bed + 0.6875, LAST_SLEPT) and stays; at day the schedule leaves REST, WakeUp stands it up, the bed is free
/// again and LAST_WOKEN is set.
#[test]
fn villager_sleeps_in_claimed_bed_at_night_and_wakes_at_day() {
    let mut s = world();
    s.day = 12100;
    red_bed(&mut s, [2, 64, 0]);
    let id = spawn::summon(&mut s, Kind::Villager, [3.5, 64.0, 0.5]);
    let mut slept = false;
    for _ in 0..300 { tick(&mut s); if vil(&s, id).sleeping.is_some() { slept = true; break; } }
    assert!(slept, "never slept");
    assert_eq!(gpos(brain(&s, id), Mem::Home), Some([2, 64, 0]));
    assert_eq!((occupied(&s, [2, 64, 0]), occupied(&s, [2, 64, 1])), ("true".to_string(), "true".to_string()));
    let m = s.ents.get(id).expect("v");
    assert!((m.pos[0] - 2.5).abs() < 0.1 && (m.pos[2] - 0.5).abs() < 0.1 && (m.w, m.h) == (0.2, 0.2), "{:?}", m.pos);
    assert!(m.pos[1] > 64.4 && m.pos[1] <= 64.6875);
    assert!(brain(&s, id).has(Mem::LastSlept));
    assert_eq!(s.s.rt.poi.get_free_tickets([2, 64, 0]), 0);
    for _ in 0..40 { tick(&mut s); }
    assert!(vil(&s, id).sleeping.is_some(), "woke at night");
    s.day = 24000 * 2 + 100;
    for _ in 0..30 { tick(&mut s); }
    assert!(vil(&s, id).sleeping.is_none(), "still asleep by day");
    assert_eq!(occupied(&s, [2, 64, 0]), "false");
    assert!(brain(&s, id).has(Mem::LastWoken));
    let m = s.ents.get(id).expect("v");
    assert_eq!((m.w, m.h), (0.6, 1.95));
}

/// VillagerHostilesSensor's acceptable distances (zombie 8, pillager 15, vindicator 10, evoker 12; a skeleton is no hostile to it) on the
/// squared distance, and VillagerPanicTrigger: a zombie 5 blocks away makes a villager PANIC.
#[test]
fn villager_panics_near_a_zombie() {
    assert_eq!((hostile_distance("zombie"), hostile_distance("pillager"), hostile_distance("vindicator"), hostile_distance("evoker"), hostile_distance("skeleton")), (Some(8.0), Some(15.0), Some(10.0), Some(12.0), None));
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 0.5]);
    let m = s.ents.get(id).expect("v").clone();
    let z = |x: f64| Liv { id: 99, pos: [0.5 + x, 64.0, 0.5], eye: 1.74, w: 0.6, h: 1.95, alive: true, player: None, spectator: false, creative: false, sneak: false, kind: Some(Kind::Zombie), baby: false };
    assert!(is_close_hostile(&m, &z(8.0)) && !is_close_hostile(&m, &z(8.001)));
    let sk = Liv { kind: Some(Kind::Skeleton), ..z(1.0) };
    assert!(!is_close_hostile(&m, &sk));
    spawn::summon(&mut s, Kind::Zombie, [5.5, 64.0, 0.5]);
    let mut p = false;
    for _ in 0..60 { tick(&mut s); if brain(&s, id).is_active(Act::Panic) { p = true; break; } }
    assert!(p, "no panic");
    assert!(brain(&s, id).has(Mem::NearestHostile));
}

/// Villager.spawnGolemIfNeeded(.., 3) as VillagerPanicTrigger calls it: three villagers that slept within 24000 ticks and have no
/// GOLEM_DETECTED_RECENTLY summon an iron golem (SpawnUtil.trySpawnMob, LEGACY_IRON_GOLEM) and all get GOLEM_DETECTED_RECENTLY for 599
/// ticks; two are not enough, and a villager that slept 24000 ticks ago does not count.
#[test]
fn villager_golem_summoned_by_three_panicking_villagers() {
    let mut s = world();
    let t = s.game_time();
    let ids: Vec<i32> = (0..3).map(|i| spawn::summon(&mut s, Kind::Villager, [i as f64 * 1.5 + 0.5, 64.0, 0.5])).collect();
    for _ in 0..2 { tick(&mut s); }
    let now = s.game_time();
    for (k, &id) in ids.iter().enumerate() { if let Some(b) = s.ents.get_mut(id).and_then(|m| m.brain.as_mut()) { b.put(Mem::LastSlept, MemVal::Long(if k == 2 { now - 24000 } else { now - 100 })); } }
    let golems = |s: &Server| s.ents.live().filter(|m| m.kind == Kind::IronGolem).count();
    with(&mut s, ids[0], |s, m, br| s.spawn_golem_if_needed(m, br, 3));
    assert_eq!(golems(&s), 0, "the third slept 24000 ticks ago");
    if let Some(b) = s.ents.get_mut(ids[2]).and_then(|m| m.brain.as_mut()) { b.put(Mem::LastSlept, MemVal::Long(now - 23999)); }
    with(&mut s, ids[0], |s, m, br| s.spawn_golem_if_needed(m, br, 4));
    assert_eq!(golems(&s), 0, "four needed");
    with(&mut s, ids[0], |s, m, br| s.spawn_golem_if_needed(m, br, 3));
    assert_eq!(golems(&s), 1);
    for &id in &ids { assert_eq!(brain(&s, id).ttl(Mem::GolemDetectedRecently), 599); assert!(!s.villager_wants_golem(id)); }
    let _ = t;
}

/// GolemSensor (rate 200): an iron golem among the nearest living entities sets GOLEM_DETECTED_RECENTLY (599), and then no golem is
/// summoned however many villagers want one.
#[test]
fn villager_no_golem_summoned_when_one_is_detected() {
    let mut s = world();
    let ids: Vec<i32> = (0..3).map(|i| spawn::summon(&mut s, Kind::Villager, [i as f64 * 1.5 + 0.5, 64.0, 0.5])).collect();
    let g = spawn::summon(&mut s, Kind::IronGolem, [0.5, 64.0, 6.5]);
    tick(&mut s);
    let now = s.game_time();
    for &id in &ids { if let Some(b) = s.ents.get_mut(id).and_then(|m| m.brain.as_mut()) { b.put(Mem::LastSlept, MemVal::Long(now)); } }
    with(&mut s, ids[0], |s, m, br| {
        br.put(Mem::NearestLivingEntities, MemVal::Entities(vec![ids[1], g]));
        sensors::Golem.do_tick(s, m, br);
        assert_eq!(br.ttl(Mem::GolemDetectedRecently), 599);
        assert!(!s.wants_to_spawn_golem(br));
        s.spawn_golem_if_needed(m, br, 1);
    });
    assert_eq!(s.ents.live().filter(|m| m.kind == Kind::IronGolem).count(), 1);
}

/// GossipContainer: add with the max rule (minor positive caps at 25, a merge over the max keeps max(max, old)), removal under 2, the
/// weighted reputation, decay per day (minor negative -20, major positive never), transferFrom with its decay per transfer (major positive
/// 20 - 20 never travels; major negative 25 -> 15; minor negative 25 -> 5) and the draws of a seeded random.
#[test]
fn villager_gossip_transfer_and_decay() {
    let (p, q2) = (0x1111u128 << 64 | 7, 0x2222u128 << 64 | 9);
    let mut g = Gossips::default();
    g.add(p, GossipType::MinorPositive, 20);
    g.add(p, GossipType::MinorPositive, 10);
    assert_eq!(g.value(p, GossipType::MinorPositive), 25);
    g.add(p, GossipType::MinorNegative, 25);
    g.add(p, GossipType::MajorPositive, 20);
    assert_eq!(g.reputation(p, &|_| true), 25 - 25 + 100);
    g.add(q2, GossipType::Trading, 1);
    assert_eq!(g.value(q2, GossipType::Trading), 0, "under 2 is removed");
    g.decay();
    assert_eq!((g.value(p, GossipType::MinorPositive), g.value(p, GossipType::MinorNegative), g.value(p, GossipType::MajorPositive)), (24, 5, 20));
    g.decay();
    assert_eq!(g.value(p, GossipType::MinorNegative), 0);
    // transfer: one target with major positive 20 and major negative 25 (|weights| 100 and 125)
    let mut src = Gossips::default();
    src.add(p, GossipType::MajorNegative, 25);
    src.add(p, GossipType::MajorPositive, 20);
    src.add(q2, GossipType::MinorNegative, 25);
    let mut r = JRandom::new(42);
    let picked = src.select_for_transfer(&mut r, 10);
    // the same ten draws by hand: running sums of |value x weight| over the unpacked list
    let list = src.unpack();
    let mut sums = vec![]; let mut j = 0;
    for e in &list { j += (e.2 * e.1.weight()).abs(); sums.push(j - 1); }
    let mut r2 = JRandom::new(42);
    let mut want = vec![];
    for _ in 0..10 { let m = r2.next_int_b(j); let n = sums.iter().position(|&x| x >= m).unwrap_or(0); if !want.contains(&n) { want.push(n); } }
    let want: Vec<_> = want.into_iter().map(|k| list[k]).collect();
    assert_eq!(picked, want);
    let mut dst = Gossips::default();
    dst.add(p, GossipType::MajorNegative, 30);
    dst.transfer_from(&src, &mut JRandom::new(42), 10);
    assert_eq!(dst.value(p, GossipType::MajorPositive), 0);
    assert_eq!(dst.value(p, GossipType::MajorNegative), 30, "merged by max");
    if picked.iter().any(|e| e.0 == q2) { assert_eq!(dst.value(q2, GossipType::MinorNegative), 5); }
    assert_eq!(gossip::uuid_hash(0x0000_0001_0000_0002_0000_0003_0000_0004u128), (1 ^ 3) ^ (2 ^ 4));
}

/// A villager picks up a loaf of bread lying next to it (Mob.aiStep pickup, InventoryCarrier.pickUpItem into its 8 slots); a farmer with
/// 40 bread meeting another villager (TradeWithVillager.tick within sqrt 5) throws half of it (20) towards the other, who picks it up.
#[test]
fn villager_food_pickup_and_sharing() {
    let mut s = world();
    let a = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 0.5]);
    let b = spawn::summon(&mut s, Kind::Villager, [2.0, 64.0, 0.5]);
    tick(&mut s);
    crate::fluid::spawn(&mut s.s, "bread", 3, [1.0, 64.0, 0.5], [0.0; 3], 0);
    for _ in 0..3 { tick(&mut s); }
    let got: u32 = [a, b].iter().map(|&id| vil(&s, id).count("bread")).sum();
    assert_eq!(got, 3);
    let mut have = [vil(&s, a).count("bread"), vil(&s, b).count("bread")];
    if let Some(v) = s.ents.get_mut(a).and_then(|m| m.vil.as_mut()) { v.prof = Prof::Farmer; v.inv = Default::default(); v.inv[0] = Some(Item::new("bread", 40)); }
    have[0] = 40;
    let before_b = have[1];
    with(&mut s, a, |s, m, br| {
        br.put(Mem::InteractionTarget, MemVal::Entity(b));
        let mut t = TradeWithVillager { trades: vec![] };
        let l = s.game_time();
        t.tick(s, m, br, l);
        assert_eq!(m.vil.as_ref().map(|v| v.count("bread")), Some(20));
    });
    assert!(s.s.fl.items.iter().any(|e| e.item == "bread" && e.n == 20));
    let mut ok = false;
    for _ in 0..200 { tick(&mut s); if vil(&s, b).count("bread") > before_b { ok = true; break; } }
    assert!(ok, "the other did not pick it up");
}

/// VillagerMakeLove at its birth time: both eat and digest 12 food, a free reachable bed is taken (one ticket) and a baby villager is born
/// at the parent (age -24000, the baby brain and schedule, HOME = that bed, entity event 12), both parents age 6000 (no longer canBreed);
/// with no free bed: angry particles and no baby.
#[test]
fn villager_breeding_makes_a_baby_with_a_free_bed() {
    let mut s = world();
    red_bed(&mut s, [4, 64, 0]);
    let a = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 0.5]);
    let b = spawn::summon(&mut s, Kind::Villager, [1.5, 64.0, 0.5]);
    for &id in &[a, b] { if let Some(v) = s.ents.get_mut(id).and_then(|m| m.vil.as_mut()) { v.inv[0] = Some(Item::new("bread", 3)); } }
    for _ in 0..3 { tick(&mut s); }
    assert!(can_breed(s.ents.get(a).expect("a")) && s.ents.get(a).map_or(false, |m| m.ground));
    let n0 = s.ents.count();
    with(&mut s, a, |s, m, br| {
        br.put(Mem::BreedTarget, MemVal::Entity(b));
        let mut t = VillagerMakeLove { birth: 0 };
        let l = s.game_time();
        t.tick(s, m, br, l);
        assert_eq!((m.own.age, m.vil.as_ref().map(|v| (v.food, v.count("bread")))), (6000, Some((0, 0))));
    });
    assert_eq!(s.ents.count(), n0 + 1);
    let c = s.ents.live().find(|m| m.kind == Kind::Villager && m.baby).expect("baby");
    assert_eq!((c.own.age, c.brain.as_ref().map(|b| b.schedule.name)), (-24000, Some("villager_baby")));
    assert_eq!(c.brain.as_ref().and_then(|b| gpos(b, Mem::Home)), Some([4, 64, 0]));
    assert_eq!(s.ents.get(b).map(|m| m.own.age), Some(6000));
    assert!(!can_breed(s.ents.get(b).expect("b")));
    assert_eq!(s.s.rt.poi.get_free_tickets([4, 64, 0]), 0);
    // no free bed left: no second baby
    for &id in &[a, b] { if let Some(m) = s.ents.get_mut(id) { m.own.age = 0; if let Some(v) = m.vil.as_mut() { v.food = 12; } } }
    with(&mut s, a, |s, m, br| { br.put(Mem::BreedTarget, MemVal::Entity(b)); VillagerMakeLove { birth: 0 }.tick(s, m, br, 0); });
    assert_eq!(s.ents.count(), n0 + 1);
}

/// HarvestFarmland for a farmer standing in a field: a ripe wheat (age 7) over farmland is broken, the next tick wheat seeds from its
/// inventory are planted there (wheat age 0, one seed used), then it moves on.
#[test]
fn villager_farmer_harvests_and_replants() {
    let mut s = world();
    put(&mut s, [0, 63, 0], "farmland", &[]);
    put(&mut s, [0, 64, 0], "wheat", &[("age", "7")]);
    let id = spawn::summon(&mut s, Kind::Villager, [0.5, 63.9375, 0.5]);
    if let Some(v) = s.ents.get_mut(id).and_then(|m| m.vil.as_mut()) { v.prof = Prof::Farmer; v.inv[0] = Some(Item::new("wheat_seeds", 5)); }
    with(&mut s, id, |s, m, br| {
        m.pos = [0.5, 63.9375, 0.5];
        let mut h = HarvestFarmland::default();
        assert!(h.extra(s, m, br));
        assert_eq!(h.pos, Some([0, 64, 0]));
        h.start(s, m, br, 100);
        h.tick(s, m, br, 100);
        assert_eq!(s.s.name(0, 64, 0), "air");
        h.tick(s, m, br, 101);
        assert_eq!(s.s.name(0, 64, 0), "wheat");
        assert_eq!(s.s.blk(0, 64, 0).and_then(|b| s.d.prop_any(b, "age")).as_deref(), Some("0"));
        assert_eq!(m.vil.as_ref().map(|v| v.count("wheat_seeds")), Some(4));
        h.tick(s, m, br, 102);
        assert_eq!(h.pos, None);
        assert_eq!(h.worked, 3);
    });
}

/// The client view: spawn_entity of type villager with its entity data (VillagerData type/profession/level at index 18); a player's right
/// click on an adult without offers makes it unhappy (DATA_UNHAPPY_COUNTER 17 = 40, counting down a tick at a time); a player's hit
/// gives a minor negative gossip of 25 (getPlayerReputation -25) and the angry particles (entity event 13).
#[test]
fn villager_client_view_unhappy_and_reputation() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 2.0]);
    let out = format!("{:?}", tick(&mut s));
    assert!(out.contains("villager_data") && out.contains("\"villager\""), "{}", &out[..out.len().min(400)]);
    s.interact_entity(0, id, 0);
    assert_eq!(vil(&s, id).unhappy, 40);
    let out = format!("{:?}", tick(&mut s));
    assert_eq!(vil(&s, id).unhappy, 39);
    assert!(out.contains("mob_meta"));
    let pe = s.players[0].eid;
    s.player_attack(0, id);
    assert_eq!(s.villager_reputation(id, pe), -25);
    let out = format!("{:?}", tick(&mut s));
    assert!(out.contains("entity_status") && out.contains("13"));
}

/// Villager.die: the witnesses (the visible villagers) get a major negative gossip of 25 about the killer, and its HOME, JOB_SITE and
/// MEETING_POINT tickets are released (releaseAllPois).
#[test]
fn villager_death_tells_witnesses_and_releases_pois() {
    let mut s = world();
    red_bed(&mut s, [3, 64, 3]);
    let a = spawn::summon(&mut s, Kind::Villager, [0.5, 64.0, 0.5]);
    let w = spawn::summon(&mut s, Kind::Villager, [2.5, 64.0, 0.5]);
    for _ in 0..25 { tick(&mut s); }
    s.s.rt.poi.take(&|t| t == crate::poi::PoiType::Home, |_, _| true, [3, 64, 3], 1);
    if let Some(b) = s.ents.get_mut(a).and_then(|m| m.brain.as_mut()) { b.put(Mem::Home, gval([3, 64, 3])); }
    assert_eq!(s.s.rt.poi.get_free_tickets([3, 64, 3]), 0);
    let pe = s.players[0].eid;
    with(&mut s, a, |s, m, br| {
        br.put(Mem::NearestVisibleLivingEntities, MemVal::Visible(crate::serve::mob::brain::NearestVisible::new(vec![w])));
        let src = Src { ty: "player_attack", attacker: Some(pe), direct: Some(pe), pos: None, direct_vel: None };
        let b = std::mem::replace(br, Brain::new(s, &[], vec![]));
        m.brain = Some(Box::new(b));
        s.mob_die(m, src);
        if let Some(b) = m.brain.take() { *br = *b; }
    });
    assert_eq!(s.ents.get(w).and_then(|m| m.vil.as_ref()).map(|v| v.gossips.value(uuid_of(&s, pe), GossipType::MajorNegative)), Some(25));
    assert_eq!(s.s.rt.poi.get_free_tickets([3, 64, 3]), 1);
    let _ = Exp::of(MemVal::Unit);
}
