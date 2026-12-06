//! Unit DT4 (FILTER dtr): the causes the Level.random traces of the differential test found (docs/proposed/fabric-engine/unit-DT4.md).
use super::dt::{run_one, world};
use super::tests::d;
use crate::json::{self, J};
use crate::ticking::tests::{adv, world as flat};

fn steps(sc: &str) -> Vec<J> { run_one(d(), &json::parse(sc).unwrap()).get("steps").arr().to_vec() }
fn ticks(st: &J) -> Vec<(i64, i64)> { st.get("ticks").arr().iter().map(|t| (t.get("t").i() as i64, t.get("p").i() as i64)).collect() }

#[test]
fn dtr_item_replace_in_a_chest_tells_its_comparator() {
    // BaseContainerBlockEntity.setItem calls setChanged (Level.updateNeighbourForOutputSignal): the comparator reading the chest schedules
    // its tick during the command (rs_comparator_subtract's setup tick on the real server)
    let st = steps(r#"{"id":"t","box":[0,-1,0,4,1,4],"setup":["setblock 2 0 1 minecraft:chest","setblock 2 0 2 minecraft:comparator[facing=north]","item replace block 2 0 1 container.0 with minecraft:stone 64"],"steps":[{"ticks":2}]}"#);
    assert_eq!(ticks(&st[0]), vec![(2, 0)], "{}", st[0].dump());
    assert!(st[1].get("blocks").get("2,0,2").s().contains("powered=true"), "{}", st[1].get("blocks").dump());
}

#[test]
fn dtr_item_replace_in_a_furnace_tells_only_for_a_new_input() {
    // AbstractFurnaceBlockEntity.setItem: setChanged only for slot 0 with an item that is not the same as before
    let sc = |slot: u32| format!(r#"{{"id":"t","box":[0,-1,0,4,1,4],"setup":["setblock 2 0 1 minecraft:furnace","setblock 2 0 2 minecraft:comparator[facing=north]","item replace block 2 0 1 container.{} with minecraft:coal 64"],"steps":[]}}"#, slot);
    assert_eq!(ticks(&steps(&sc(0))[0]).len(), 1);
    assert!(ticks(&steps(&sc(1))[0]).is_empty());
}

#[test]
fn dtr_a_section_with_a_placed_fluid_ticks_randomly() {
    // LevelChunkSection.setBlockState counts every non-empty fluid into tickingFluidCount (recalcBlockCounts only the randomly ticking
    // ones): an air section with placed water draws randomTickSpeed positions per tick (getBlockRandomPos), one with stone placed does not
    let run = |b: &str| { let (mut s, _) = flat(); let id = s.d.bid(b); s.set(30, 100, 30, id); crate::ticking::tick_chunks(&mut s); (s.rt.rand_value, s.rt.random.state()) };
    let (air, water, stone) = (run("air"), run("water"), run("stone"));
    assert_eq!(air, stone);
    assert_ne!(air.0, water.0);
    assert_eq!(air.1, water.1, "water draws nothing from Level.random");
}

#[test]
fn dtr_an_item_landing_on_farmland_draws_level_random_once() {
    // Entity.checkFallDamage -> FarmBlock.fallOn draws level.random.nextFloat() before it asks for a LivingEntity
    let run = |floor: &str| {
        let (mut s, c) = flat();
        s.rt.speed = 0;
        let f = s.d.bid(floor);
        s.set(c, 63, c, f);
        crate::fluid::spawn(&mut s, "stone", 1, [c as f64 + 0.5, 65.0, c as f64 + 0.5], [0.0; 3], 10);
        adv(&mut s, 30);
        s.rt.random.clone()
    };
    let (mut stone, farm) = (run("stone"), run("farmland"));
    stone.next(24);
    assert_eq!(stone.state(), farm.state());
}

#[test]
fn dtr_an_explosion_hurts_and_pushes_item_entities() {
    // Explosion.explode's entity list holds items: ItemEntity.hurt (health = (int)(5 - 1.72)) and the knockback away from the centre
    let mut srv = world(d());
    crate::fluid::spawn(&mut srv.s, "stone", 1, [10.3, 0.0, 2.5], [0.0; 3], 10);
    srv.explode(None, [2.5, 0.0625, 2.5], 4.0, super::mob::boom::Interaction::Destroy, None);
    let e = srv.s.fl.items.iter().find(|e| e.item == "stone").expect("item");
    assert_eq!(e.health(), 3);
    assert!(e.vel[0] > 0.0 && e.vel[0] < 0.05, "{:?}", e.vel);
}

#[test]
fn dtr_items_and_mobs_count_on_one_entity_counter() {
    // Entity.ENTITY_COUNTER: an item made after a primed TNT gets the next id (ItemEntity.tick's (tickCount + id) % 4)
    let mut srv = world(d());
    let t = srv.prime_tnt([2, 0, 2], None, None);
    let i = crate::fluid::spawn(&mut srv.s, "stone", 1, [1.5, 0.0, 1.5], [0.0; 3], 10);
    let t2 = srv.prime_tnt([4, 0, 2], None, None);
    assert_eq!((i as i32, t2), (t + 1, t + 2));
}

#[test]
fn dtr_a_ray_leaving_the_top_of_a_block_does_not_hit_it() {
    // AABB.clip takes only faces the ray enters at t > 0: getSeenPercent's grid points on the ground see an explosion just above it
    let srv = world(d());
    assert!(super::mob::clip(&srv.s, [0.5, 0.0, 0.5], [3.5, 0.0625, 0.5]).is_none());
    assert_eq!(super::mob::clip(&srv.s, [0.5, 1.0, 0.5], [0.5, -0.5, 0.5]).map(|h| h.1), Some([0, -1, 0]));
}

#[test]
fn dtr_trace_records_level_random_draws() {
    // the DT_TRACE switch (off by default): a traced random logs each next(bits) with its value and the calling line
    let _ = crate::jrand::trace_take(true);
    let mut r = crate::jrand::JRandom::new(1);
    r.set_trace(true);
    let v = r.next_int_b(48);
    let mut q = crate::jrand::JRandom::new(1);
    q.next_int_b(48);
    let t = crate::jrand::trace_take(false);
    assert_eq!(t.len(), 1, "{:?}", t);
    assert!(t[0].starts_with("D 31 ") && t[0].contains("dtr_tests.rs:"), "{:?} {}", t, v);
}

#[test]
fn dtr_a_spilled_container_draws_a_position_for_every_slot() {
    // Containers.dropContents calls dropItemStack for every slot; its three position draws come before the loop that skips an empty stack
    let mut srv = world(d());
    let mut r = srv.s.rt.random.clone();
    srv.drop_contents([2, 0, 2], vec![Some(super::items::Item::new("stone", 5))], 9);
    for _ in 0..3 { r.next_double(); }
    r.next_int_b(21);
    for _ in 0..2 { r.next_double(); }
    for _ in 0..3 { r.triangle(0.0, 1.0); }
    for _ in 0..8 * 3 { r.next_double(); }
    assert_eq!(r.state(), srv.s.rt.random.state());
}
