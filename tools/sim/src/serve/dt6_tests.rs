//! Unit DT6 (docs/proposed/fabric-engine/unit-DT6.md): the randoms vanilla seeds from the clock and the DT runner now seeds on both sides
//! (items' and orbs' Entity.random, ShufflingList.random, Sensor.RANDOM), checked against values of the real Fabric 1.21.1 server
//! (scripts/dt, real-20261206-041747) and against the number of draws the Java makes.
use super::*;
use crate::fluid;

fn d() -> Rc<Data> { super::super::tests::d() }
fn lcg(s: i64, n: usize) -> i64 { (0..n).fold(s, |s, _| s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)) }
fn steps(sc: &str) -> Vec<J> { run_one(d(), &json::parse(sc).unwrap()).get("steps").arr().to_vec() }
fn nums(v: &J) -> Vec<f64> { v.arr().iter().map(|x| x.f()).collect() }
/// An entity's NBT as the dump prints it (floats as Java prints them, so a Rotation reads back as the decimal the real server wrote).
fn ent(st: &J, i: usize) -> J { st.get("entities").arr()[i].get("nbt").clone() }

#[test]
fn dtu_item_yrot_is_the_second_draw_of_its_own_random() {
    // new ItemEntity: bobOffs = nextFloat * 2PI, then yRot = nextFloat * 360 from the item counter's first value (seed 1 + 3000)
    let mut srv = world(d());
    srv.s.rt.item_seed = 3001;
    let id = fluid::spawn(&mut srv.s, "stone", 1, [0.5, 0.0, 0.5], [0.0; 3], 10);
    let mut r = JRandom::new(lcg(3001, 1));
    r.next_float();
    let e = srv.s.fl.items.iter().find(|e| e.id == id).cloned();
    assert_eq!(e.map(|e| (e.yrot, e.fire)), Some((r.next_float() * 360.0, -1)));
    // the real server's dropped cobblestone of dr_dropper_chain (the scenario's only item)
    let st = steps(include_str!("../../dt/dr_dropper_chain.json"));
    assert_eq!(nums(&ent(&st[8], 0).get("Rotation")), vec![138.28053, 0.0]);
}

#[test]
fn dtu_orbs_take_the_item_counter_not_the_mob_counter() {
    let mut srv = world(d());
    srv.s.rt.item_seed = 7; srv.ents.seed = 9;
    srv.add_orb([0.5, 1.0, 0.5], 3);
    assert_eq!((srv.s.rt.item_seed, srv.ents.seed), (lcg(7, 1), 9));
    fluid::spawn(&mut srv.s, "stone", 1, [0.5, 0.0, 0.5], [0.0; 3], 10);
    assert_eq!(srv.s.rt.item_seed, lcg(7, 2));
}

#[test]
fn dtu_summoned_villager_makes_its_shuffling_lists_twice() {
    // an adult villager's registerBrainGoals makes 17 ShufflingLists (work 2, meet 3, rest 2, idle 4, panic 1, pre-raid 2, raid 2, hide 1);
    // the summon command's Entity.load -> readAdditionalSaveData -> refreshBrain makes them again; the mob counter moves once (Entity.random)
    let mut srv = world(d());
    srv.ents.shuffle_seed = 0; srv.ents.seed = 0;
    cmd(&mut srv, "summon minecraft:villager 4.5 0 4.5");
    assert_eq!(srv.ents.shuffle_seed, lcg(0, 34));
    assert_eq!(srv.ents.seed, lcg(0, 1));
}

#[test]
fn dtu_villager_wanders_as_the_real_server() {
    // mob_villager after 161 ticks (the real server with the seeded ShufflingLists and Sensor.RANDOM)
    let st = steps(include_str!("../../dt/mob_villager.json"));
    let v = ent(&st[5], 0);
    assert_eq!(nums(&v.get("Pos")), vec![-1.299884110883168, 0.0, 10.299902405015414]);
    assert_eq!(nums(&v.get("Rotation")), vec![45.000397, 0.0]);
}

#[test]
fn dtu_item_pushed_out_of_a_block_and_splashing_draws_its_own_random() {
    // ds_dispense_buckets: the dispensed items land in placed water and blocks (moveTowardsClosestSpace's nextFloat, doWaterSplashEffect's
    // 2 floats + 30 doubles, the water's clearFire): the real server's values
    let st = steps(include_str!("../../dt/ds_dispense_buckets.json"));
    let e = ent(&st[13], 0);
    assert_eq!(nums(&e.get("Pos")), vec![2.5202798075987523, 0.5816360967596461, 1.7629718623718968]);
    assert_eq!(e.get("Fire").i(), 0);
    let e = ent(&st[16], 0);
    assert_eq!(nums(&e.get("Pos")), vec![3.870351435124347, 0.0, 0.07001957367543098]);
    assert_eq!(nums(&e.get("Rotation")), vec![335.0605, 0.0]);
    assert_eq!(e.get("Fire").i(), -1);
}
