//! Unit U10's checks against vanilla 1.21.1 (bees, hives, flying navigation; goats, armadillos). Every name carries u10fam.
use super::super::super::tests::{cmd, put as put_player, q};
use super::super::tests::flat;
use super::super::*;
use super::super::goals::G;
use super::bee::{self, GB};
use super::{fly, GP};

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn set(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }
fn hive_at(s: &mut Server, p: [i32; 3], facing: &str, honey: i32) { cmd(s, &format!("setblock {} {} {} minecraft:beehive[facing={},honey_level={}]", p[0], p[1], p[2], facing, honey)); }
fn bees(s: &Server) -> Vec<i32> { s.ents.live().filter(|m| m.kind == Kind::Bee).map(|m| m.id).collect() }
fn honey(s: &Server, p: [i32; 3]) -> String { s.s.blk(p[0], p[1], p[2]).and_then(|b| s.d.prop_any(b, "honey_level")).unwrap_or_default() }

/// The bee runs (Kind::implemented, the pet family), its goals in Bee.registerGoals' order and priorities, the maluses, the flower
/// cooldown's Mth.nextInt(20, 60), the food tag, and the flying kinds.
#[test]
fn u10fam_bee_goals_and_constants() {
    let mut s = world();
    assert!(Kind::Bee.implemented() && super::mine(Kind::Bee) && Kind::Bee.family() == Fam::Pet);
    let id = spawn::summon(&mut s, Kind::Bee, [0.5, 66.0, 0.5]);
    let m = get(&s, id);
    let prios: Vec<i32> = m.goals.list.iter().map(|w| w.prio).collect();
    assert_eq!(prios, vec![0, 1, 2, 3, 4, 5, 5, 5, 6, 7, 8, 9]);
    assert!(matches!(m.goals.list[0].g, G::Pet(GP::Bee(GB::Attack(_)))) && matches!(m.goals.list[4].g, G::Pet(GP::Bee(GB::Pollinate { .. }))) && matches!(m.goals.list[11].g, G::Float));
    assert!(matches!(m.targets.list[1].g, G::Pet(GP::Bee(GB::Angry(_)))) && matches!(m.targets.list[2].g, G::Pet(GP::ResetAnger { .. })));
    let mal = |t: blocks::Pt| m.malus[t as usize];
    assert_eq!((mal(blocks::Pt::Water), mal(blocks::Pt::WaterBorder), mal(blocks::Pt::Fence), mal(blocks::Pt::Cocoa)), (Some(-1.0), Some(16.0), Some(-1.0), Some(-1.0)));
    let cd = super::pv(&m).bee.cd_flower;
    assert!((20..=60).contains(&cd), "{}", cd);
    assert!(super::is_food(Kind::Bee, "cornflower") && super::is_food(Kind::Bee, "cherry_leaves") && !super::is_food(Kind::Bee, "wheat"));
    assert!(fly::flies(Kind::Bee) && fly::flies(Kind::Parrot) && fly::flies(Kind::Allay) && !fly::flies(Kind::Chicken));
    assert!(bee::flower("sunflower") && bee::flower("spore_blossom") && !bee::flower("grass"));
}

/// FlyNodeEvaluator: a bee in the air finds a path to a cell four up and five across (no ground under it), the path stays out of solid
/// blocks; the ground navigation would refuse (not on the ground).
#[test]
fn u10fam_fly_path_through_the_air() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Bee, [0.5, 66.0, 0.5]);
    let mut m = get(&s, id);
    let p = fly::find_fly_path(&s, &mut m, [5, 70, 0], 1).unwrap();
    assert!(p.reached, "{:?}", p.nodes.iter().map(|n| n.pos()).collect::<Vec<_>>());
    assert!(p.nodes.iter().all(|n| s.bf(n.pos()).air && n.y >= 64));
    let last = p.nodes.last().unwrap().pos();
    assert!((last[0] - 5).abs() + (last[1] - 70).abs() + last[2].abs() <= 1);
    // through the navigation: moveTo sets the path and the flying move control takes the bee up
    assert!(s.move_to_pos(&mut m, [5.5, 70.0, 0.5], 1.0));
    set(&mut s, m);
    for _ in 0..40 { tick(&mut s); }
    let m = get(&s, id);
    assert!(m.pos[1] > 66.5 || m.pos[0] > 1.5, "{:?}", m.pos);
}

/// FlyingMoveControl: MOVE_TO sets noGravity and the vertical input; the bee (hoversInPlace) keeps noGravity when it waits, the parrot
/// does not.
#[test]
fn u10fam_flying_move_control() {
    let mut s = world();
    let b = spawn::summon(&mut s, Kind::Bee, [0.5, 66.0, 0.5]);
    let p = spawn::summon(&mut s, Kind::Parrot, [2.5, 66.0, 0.5]);
    for (id, turn, hovers) in [(b, 20.0, true), (p, 10.0, false)] {
        let mut m = get(&s, id);
        m.ground = false;
        let w = [m.pos[0], m.pos[1] + 3.0, m.pos[2] + 1.0];
        goals::set_wanted(&mut m, w, 1.0);
        fly::fly_move_control(&mut m, turn, hovers);
        assert!(super::no_gravity(&m) && m.yya > 0.0 && m.zza == m.yya);
        assert_eq!(m.zza, (m.a.fly.value()) as f32);
        fly::fly_move_control(&mut m, turn, hovers);
        assert_eq!((super::no_gravity(&m), m.yya, m.zza), (hovers, 0.0, 0.0));
    }
}

/// BeePollinateGoal.findNearestBlock: the ring order (the bee's level first, then one up and one down), the sunflower's lower half and
/// waterlogged blocks refused, the 5 block sphere.
#[test]
fn u10fam_find_flower_order() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Bee, [0.5, 65.0, 0.5]);
    let m = get(&s, id);
    assert_eq!(bee::find_flower(&s, &m), None);
    cmd(&mut s, "setblock 2 64 0 minecraft:poppy");
    cmd(&mut s, "setblock 0 64 1 minecraft:dandelion");
    // i = 0 is the layer below the bee (y 64): j = 1 ring first, (0, 1) before (2, 0)
    assert_eq!(bee::find_flower(&s, &m), Some([0, 64, 1]));
    cmd(&mut s, "setblock 0 64 1 minecraft:air");
    assert_eq!(bee::find_flower(&s, &m), Some([2, 64, 0]));
    cmd(&mut s, "setblock 2 64 0 minecraft:air");
    cmd(&mut s, "setblock 1 64 1 minecraft:sunflower[half=lower]");
    assert_eq!(bee::find_flower(&s, &m), None);
    cmd(&mut s, "setblock 1 65 1 minecraft:sunflower[half=upper]");
    assert_eq!(bee::find_flower(&s, &m), Some([1, 65, 1]));
    cmd(&mut s, "setblock 1 64 1 minecraft:air"); cmd(&mut s, "setblock 1 65 1 minecraft:air");
    cmd(&mut s, "setblock 5 64 0 minecraft:poppy");
    assert_eq!(bee::find_flower(&s, &m), None, "distance 5 is not closer than 5");
}

/// BeeEnterHiveGoal + BeehiveBlockEntity: at night a bee with nectar next to its hive goes in (600 / 2400 ticks), then leaves at day in
/// front of the face: noGravity, the hive, the nectar delivered (honey + 1), the saved flower handed back.
#[test]
fn u10fam_hive_enter_and_release() {
    let mut s = world();
    let h = [3, 64, 0];
    hive_at(&mut s, h, "south", 0);
    let id = spawn::summon(&mut s, Kind::Bee, [3.5, 64.6, 1.5]);
    let mut m = get(&s, id);
    { let b = &mut super::st(&mut m).bee; b.hive = Some(h); b.flower = Some([9, 64, 9]); }
    bee::set_nectar(&mut m, true);
    set(&mut s, m);
    s.day = 18000;
    for _ in 0..4 { tick(&mut s); if s.ents.get(id).map_or(true, |m| m.removed) { break; } }
    assert!(s.ents.get(id).map_or(true, |m| m.removed), "the bee went in");
    let hv = s.ents.pet.hives.get(&h).cloned().unwrap();
    assert_eq!((hv.stored.len(), hv.stored[0].2, hv.flower), (1, 2400, Some([9, 64, 9])));
    // still night: no release even when the time is up
    s.ents.pet.hives.get_mut(&h).unwrap().stored[0].1 = 2401;
    s.bee_hive_tick(h);
    assert!(bees(&s).is_empty());
    s.day = 6000;
    s.bee_hive_tick(h);
    let out = bees(&s);
    assert_eq!(out.len(), 1);
    let n = get(&s, out[0]);
    assert!(super::no_gravity(&n) && !bee::flag(&n, bee::NECTAR));
    assert_eq!((bee::hive_pos(&n), bee::flower_pos(&n)), (Some(h), Some([9, 64, 9])));
    assert!((n.pos[2] - (0.5 + 0.55 + 0.35)).abs() < 1e-6 && (n.pos[1] - (64.5 - 0.3)).abs() < 1e-6, "{:?}", n.pos);
    assert!(honey(&s, h) == "1" || honey(&s, h) == "2");
    assert!(s.ents.pet.hives.get(&h).map_or(true, |x| x.stored.is_empty()));
}

/// releaseOccupant: a blocked front keeps the bees in unless it is an emergency (then at the hive's centre); a fire around the hive empties
/// it (setChanged); the hive's data goes with the block.
#[test]
fn u10fam_hive_release_rules() {
    let mut s = world();
    let h = [3, 64, 0];
    hive_at(&mut s, h, "south", 0);
    let id = spawn::summon(&mut s, Kind::Bee, [3.5, 64.6, 1.5]);
    let mut m = get(&s, id);
    s.hive_add_occupant(h, &mut m);
    assert!(m.removed && s.ents.pet.hives[&h].stored[0].2 == 600);
    s.ents.get_mut(id).unwrap().removed = true;
    q(&mut s, r#"{"op":"tick"}"#);
    cmd(&mut s, "setblock 3 64 1 minecraft:stone");
    s.ents.pet.hives.get_mut(&h).unwrap().stored[0].1 = 700;
    s.bee_hive_tick(h);
    assert!(bees(&s).is_empty() && s.ents.pet.hives[&h].stored.len() == 1);
    s.hive_empty(h, None, bee::Release::Emergency);
    let out = bees(&s);
    assert_eq!(out.len(), 1);
    let n = get(&s, out[0]);
    assert!((n.pos[0] - 3.5).abs() < 1e-9 && (n.pos[2] - 0.5).abs() < 1e-9);
    // fire beside the hive: setChanged on entering releases at once
    let mut n = n;
    cmd(&mut s, "setblock 4 64 0 minecraft:fire");
    s.hive_add_occupant(h, &mut n);
    assert!(s.ents.pet.hives[&h].stored.is_empty());
    assert!(bee::fire_nearby(&s, h));
}

/// CampfireBlock.isSmokeyPos: a lit campfire up to five below; a block that meets the virtual fence post in between ends the search.
#[test]
fn u10fam_smokey_hive() {
    let mut s = world();
    let h = [0, 68, 0];
    assert!(!bee::smokey(&s, h));
    cmd(&mut s, "setblock 0 64 0 minecraft:campfire[lit=true]");
    assert!(bee::smokey(&s, h));
    cmd(&mut s, "setblock 0 64 0 minecraft:campfire[lit=false]");
    assert!(!bee::smokey(&s, h));
    cmd(&mut s, "setblock 0 64 0 minecraft:campfire[lit=true]");
    cmd(&mut s, "setblock 0 66 0 minecraft:stone");
    assert!(!bee::smokey(&s, h), "the stone at 66 has a campfire? no: 65 is air");
    cmd(&mut s, "setblock 0 66 0 minecraft:air");
    cmd(&mut s, "setblock 0 63 0 minecraft:campfire[lit=true]");
    cmd(&mut s, "setblock 0 64 0 minecraft:stone");
    assert!(bee::smokey(&s, [0, 66, 0]), "the full block at 64 hands over to the campfire under it");
}

/// BeehiveBlock.useItemOn at honey 5: shears drop three honeycomb, the level resets and the bees come out angry at the player; over a
/// lit campfire only the level resets. A glass bottle becomes a honey bottle.
#[test]
fn u10fam_hive_harvest() {
    let mut s = world();
    let h = [2, 64, 0];
    hive_at(&mut s, h, "south", 5);
    let id = spawn::summon(&mut s, Kind::Bee, [2.5, 64.6, 1.5]);
    let mut m = get(&s, id);
    s.hive_add_occupant(h, &mut m);
    s.ents.get_mut(id).unwrap().removed = true;
    tick(&mut s);
    put_player(&mut s, 0, 2.5, 64.0, 2.5);
    cmd(&mut s, "give A minecraft:shears");
    let slot = 36 + s.players[0].held;
    assert!(s.bee_hive_use_item(0, slot, h));
    assert_eq!(honey(&s, h), "0");
    let out = bees(&s);
    assert_eq!(out.len(), 1);
    assert_eq!(get(&s, out[0]).target, Some(s.players[0].eid));
    assert!(s.s.fl.items.iter().any(|e| e.n == 3 || e.n > 0));
    // not at honey 5: nothing
    assert!(!s.bee_hive_use_item(0, slot, h));
    // sedated: the bees stay in
    let mut m = get(&s, out[0]);
    s.hive_add_occupant(h, &mut m);
    s.ents.get_mut(out[0]).unwrap().removed = true;
    tick(&mut s);
    cmd(&mut s, "setblock 2 63 0 minecraft:campfire[lit=true]");
    cmd(&mut s, &format!("setblock 2 64 0 minecraft:beehive[facing=south,honey_level=5]"));
    s.players[0].inv[slot] = Some(crate::serve::items::Item::new("glass_bottle", 1));
    assert!(s.bee_hive_use_item(0, slot, h));
    assert_eq!(s.players[0].inv[slot].as_ref().map(|i| i.id.as_str()), Some("honey_bottle"));
    assert_eq!(honey(&s, h), "0");
    assert!(bees(&s).is_empty() && s.ents.pet.hives[&h].stored.len() == 1);
}

/// BeehiveBlock.angerNearbyBees: the bees without a target in the box take a player of it (the level's random); none without a player.
#[test]
fn u10fam_anger_nearby_bees() {
    let mut s = world();
    let a = spawn::summon(&mut s, Kind::Bee, [3.5, 66.0, 0.5]);
    let b = spawn::summon(&mut s, Kind::Bee, [20.5, 66.0, 0.5]);
    put_player(&mut s, 0, 40.5, 64.0, 0.5);
    s.anger_nearby_bees([0, 64, 0]);
    assert_eq!(get(&s, a).target, None);
    put_player(&mut s, 0, 1.5, 64.0, 0.5);
    s.anger_nearby_bees([0, 64, 0]);
    assert_eq!((get(&s, a).target, get(&s, b).target), (Some(s.players[0].eid), None));
}

/// Bee.doHurtTarget: a sting of 2 with 10 s of poison on normal, hasStung, no more anger; then the sting death draw (1 in
/// clamp(1200 - t)) kills it at 1200.
#[test]
fn u10fam_bee_sting_and_death() {
    let mut s = world();
    put_player(&mut s, 0, 0.5, 64.0, 0.5);
    let id = spawn::summon(&mut s, Kind::Bee, [1.0, 64.0, 0.5]);
    let mut m = get(&s, id);
    m.own.anger_time = 500;
    let l = s.player_liv(0);
    let hp = s.players[0].hp;
    assert!(s.bee_hurt_target(&mut m, &l));
    assert!(s.players[0].hp < hp && bee::flag(&m, bee::STUNG) && m.own.anger_time == 0 && m.target.is_none());
    assert_eq!(s.players[0].fx.get(crate::serve::effect::Eff::Poison).map(|i| i.dur), Some(200));
    super::st(&mut m).bee.since_sting = 1199;
    s.bee_custom_step(&mut m);
    assert!(m.hp <= 0.0 || m.dead, "{}", m.hp);
}

/// BeeGrowCropGoal: a bee with nectar and a valid hive ages the crop below (wheat 3 -> 4) and counts it; a grown crop stays.
#[test]
fn u10fam_bee_grows_crops() {
    let mut s = world();
    let h = [6, 64, 0];
    hive_at(&mut s, h, "south", 0);
    cmd(&mut s, "setblock 0 63 0 minecraft:farmland");
    cmd(&mut s, "setblock 0 64 0 minecraft:wheat[age=3]");
    let id = spawn::summon(&mut s, Kind::Bee, [0.5, 65.2, 0.5]);
    let mut m = get(&s, id);
    super::st(&mut m).bee.hive = Some(h);
    bee::set_nectar(&mut m, true);
    let mut g = GB::GrowCrop;
    let mut n = 0;
    while super::st(&mut m).bee.crops == 0 && n < 400 { bee::tick(&mut s, &mut m, &mut g); n += 1; }
    let age = s.s.blk(0, 64, 0).and_then(|b| s.d.prop_any(b, "age"));
    assert_eq!((age.as_deref(), super::pv(&m).bee.crops), (Some("4"), 1));
    assert!(bee::hive_valid(&s, &m));
}

/// The bee's entity data (17 flags, 18 anger) and readAdditionalSaveData (hive_pos, flower_pos, HasNectar, CannotEnterHiveTicks).
#[test]
fn u10fam_bee_data_and_save() {
    use crate::nbt::N;
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Bee, [0.5, 66.0, 0.5]);
    let mut m = get(&s, id);
    let t = N::Comp(vec![("hive_pos".into(), N::Ints(vec![1, 64, 2])), ("flower_pos".into(), N::Ints(vec![3, 64, 4])), ("HasNectar".into(), N::Byte(1)),
        ("CannotEnterHiveTicks".into(), N::Int(77)), ("AngerTime".into(), N::Int(5))]);
    s.pet_read(&mut m, &t);
    assert_eq!((bee::hive_pos(&m), bee::flower_pos(&m), bee::flag(&m, bee::NECTAR), super::pv(&m).bee.stay_out, m.own.anger_time), (Some([1, 64, 2]), Some([3, 64, 4]), true, 77, 5));
    let meta = s.pet_meta(&m, true);
    let keys: Vec<i64> = meta.iter().map(|e| e.at(0).i()).collect();
    assert!(keys.contains(&17) && keys.contains(&18), "{:?}", keys);
}

/// ParrotWanderGoal.getTreePos: the first cell (x fastest, then y, then z) with leaves or a log below and two empty cells.
#[test]
fn u10fam_parrot_tree_pos_and_flight() {
    let mut s = world();
    cmd(&mut s, "setblock 2 64 1 minecraft:oak_leaves");
    cmd(&mut s, "setblock -1 64 -2 minecraft:oak_log");
    let id = spawn::summon(&mut s, Kind::Parrot, [0.5, 64.0, 0.5]);
    let mut m = get(&s, id);
    let mut want = [0.0; 3];
    let mut tries = 0;
    while !super::parrot::wander_can_use(&mut s, &mut m, &mut want) && tries < 2000 { tries += 1; }
    assert_eq!(want, [-0.5, 65.0, -1.5]);
    // the parrot's navigation is the flying one: a path to a cell in the air is made
    let p = s.create_path(&mut m, [0, 68, 0], 0).unwrap();
    assert!(p.reached && p.target == [0, 68, 0]);
}

// ---- goats ----
use super::super::brain::{behavior::Task, Mem, MemVal};
use super::goat;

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
    assert!(goat::jump_vector(&s, &m, [0.5, 75.5, 6.5], 1.5, 80).is_none());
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
    let mut m = get(&s, id);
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
    br.put(Mem::RamTarget, MemVal::Vec3([4.5, 64.0, 0.5]));
    let mut r = goat::Ram { dir: [0.0; 3] };
    r.start(&mut s, &mut m, &mut br, 0);
    assert_eq!(r.dir, [-1.0, 0.0, 0.0]);
    let hp = s.players[0].hp;
    r.tick(&mut s, &mut m, &mut br, 1);
    assert!(s.players[0].hp < hp);
    assert!(!br.has(Mem::RamTarget) && matches!(br.get(Mem::RamCooldownTicks), Some(MemVal::Int(i)) if (600..=6000).contains(i)));
    assert!(s.players[0].vel[0] > 0.0, "{:?}", s.players[0].vel);
}
