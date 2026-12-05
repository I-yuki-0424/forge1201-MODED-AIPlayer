//! Unit DT3's tests (`cargo test dtd`): the differential-test scenarios it fixed, run on the Rust server, with values from the real
//! Fabric 1.21.1 server's dumps (scripts/dt/run.sh) where the Java decides them exactly.
use super::dt::run_one;
use crate::json::{self, J};

fn scen(name: &str) -> Vec<J> {
    let p = format!("{}/dt/{}.json", env!("CARGO_MANIFEST_DIR"), name);
    let sc = json::parse(&std::fs::read_to_string(p).expect("scenario")).expect("json");
    run_one(super::tests::d(), &sc).get("steps").arr().to_vec()
}
fn ents<'a>(st: &'a J, ty: &str) -> Vec<&'a J> { st.get("entities").arr().iter().filter(|e| e.get("type").s() == ty).collect() }
fn attr_ids(e: &J) -> Vec<String> {
    let mut v: Vec<String> = e.get("nbt").get("attributes").arr().iter().map(|a| a.get("id").s().to_string()).collect();
    v.sort();
    v
}
fn v3(e: &J, k: &str) -> Vec<f64> { e.get("nbt").get(k).arr().iter().map(|x| x.f()).collect() }

/// AttributeMap.getInstance creates instances lazily and save writes only those: a golem built from blocks saves none; the summoned one
/// has follow range (Mob.finalizeSpawn's random_spawn_bonus); after a tick both have movement speed (LivingEntity.aiStep's removeFrost).
#[test]
fn dtd_attributes_saved_only_once_created() {
    let st = scen("mob_iron_golem");
    let g = ents(&st[1], "minecraft:iron_golem");
    assert_eq!(g.len(), 2);
    assert_eq!(attr_ids(g[0]), vec!["minecraft:generic.follow_range".to_string()]);
    assert!(attr_ids(g[1]).is_empty(), "{:?}", attr_ids(g[1]));
    let g = ents(&st[2], "minecraft:iron_golem");
    assert_eq!(attr_ids(g[0]), vec!["minecraft:generic.follow_range".to_string(), "minecraft:generic.movement_speed".to_string()]);
    assert_eq!(attr_ids(g[1]), vec!["minecraft:generic.movement_speed".to_string()]);
    // MoveControl.tick's yaw towards path node (7, 9) + 1.0 from (8.5, 8.5): Mth.atan2 x 57.2957763671875 (the folded float constant
    // 180F / (float) PI, which the decompiled source prints as "* 180.0F / (float)Math.PI"): the real server's 18.43496
    let g = ents(&st[5], "minecraft:iron_golem");
    assert_eq!(g[1].get("nbt").get("Rotation").arr()[0].f() as f32, 18.43496f32);
}
/// The summon command loads its tag into the minecart (Entity.load: no Fire key = 0); its first move sets -1 (Entity.move's fire check).
#[test]
fn dtd_summoned_minecart_saves_fire_zero_until_it_moves() {
    let st = scen("rs_rails_powered");
    assert_eq!(ents(&st[5], "minecraft:minecart")[0].get("nbt").get("Fire").i(), 0);
    assert_eq!(ents(&st[6], "minecraft:minecart")[0].get("nbt").get("Fire").i(), -1);
}
/// Shears on a tripwire between hooks: the hooks write the disarmed string back inside its removal, so LevelChunk.setBlockState returns
/// null, removeBlock false and destroyBlock drops nothing (the real server pops no string).
#[test]
fn dtd_shorn_tripwire_written_back_drops_nothing() {
    let st = scen("pl_tripwire");
    assert!(st[10].get("blocks").get("3,0,1").s().contains("disarmed=true"));
    assert!(ents(&st[10], "minecraft:item").is_empty());
    assert!(ents(&st[11], "minecraft:item").is_empty());
    assert_eq!(ents(&st[13], "minecraft:item").len(), 1);
}
/// An item entity collides with scaffolding through its own EntityCollisionContext: below the cell's top it passes through (the real
/// server's positions).
#[test]
fn dtd_item_passes_through_scaffolding_below_its_top() {
    let st = scen("pl_scaffolding");
    let e = ents(&st[15], "minecraft:item");
    assert_eq!(v3(e[0], "Pos")[2], 1.0495068150983975);
    let e = ents(&st[16], "minecraft:item");
    assert_eq!(v3(e[0], "Pos"), vec![0.6504635134952772, 0.0, 0.90587590927152]);
}
/// ProjectileDispenseBehavior: the arrow at getDispensePosition(0.7, (0, 0.1, 0)), Projectile.shoot(east, 1.1, 6) on its own random,
/// pickup ALLOWED; one tick later (the real server's values).
#[test]
fn dtd_dispenser_shoots_an_arrow() {
    let st = scen("ds_dispense_arrow");
    let a = ents(&st[2], "minecraft:arrow");
    assert_eq!(a.len(), 1);
    assert_eq!(v3(a[0], "Pos"), vec![3.29978682828572, 1.562729279295144, 2.5343444960339787]);
    assert_eq!(v3(a[0], "Motion"), vec![1.0887889704912475, -0.086898013853249, 0.03400105140117368]);
    assert_eq!(a[0].get("nbt").get("pickup").i(), 1);
    assert!(ents(&st[2], "minecraft:item").is_empty());
}
/// ShulkerBoxDispenseBehavior: the box placed in front facing UP (the cell below is not empty), the shears kept.
#[test]
fn dtd_dispenser_places_a_shulker_box() {
    let st = scen("ds_dispense_shulker_armor");
    assert_eq!(st[2].get("blocks").get("2,0,2").s(), "minecraft:white_shulker_box[facing=up]");
    assert!(st[2].get("entities").arr().is_empty());
}
/// ProjectileItem.DispenseConfig: arrows and snowballs 1.1 / 6, thrown potions 1.375 / 3; the others are not ported.
#[test]
fn dtd_dispense_configs() {
    assert_eq!(super::dispense::config("arrow"), Some((1.1, 6.0)));
    assert_eq!(super::dispense::config("splash_potion"), Some((1.375, 3.0)));
    assert_eq!(super::dispense::config("egg"), None);
}
