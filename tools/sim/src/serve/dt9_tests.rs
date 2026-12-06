//! Unit DT9's tests (`cargo test dt9`): the block entities of dt9.rs on the n1_ scenarios, with the values of the real Fabric 1.21.1
//! server's dumps (real-20261206-094301).
use super::dt::run_one;
use super::dt9::*;
use super::items::Item;
use crate::json::{self, J};

fn scen(name: &str) -> Vec<J> {
    let p = format!("{}/dt/{}.json", env!("CARGO_MANIFEST_DIR"), name);
    let sc = json::parse(&std::fs::read_to_string(p).expect("scenario")).expect("json");
    run_one(super::tests::d(), &sc).get("steps").arr().to_vec()
}
fn blk(st: &J, at: &str) -> String { st.get("blocks").get(at).s().trim_start_matches("minecraft:").to_string() }
fn be<'a>(st: &'a J, at: &str) -> &'a J { st.get("bes").get(at) }
fn items(st: &J) -> Vec<String> { st.get("entities").arr().iter().filter(|e| e.get("type").s() == "minecraft:item").map(|e| e.get("nbt").get("Item").get("id").s().to_string()).collect() }
fn wire(st: &J) -> String { blk(st, "2,0,4") }

/// PotionBrewing: water + nether wart -> awkward; gunpowder makes any potion a splash potion; awkward + nether wart is no mix.
#[test]
fn dt9_potion_mixes() {
    let water = super::mob::potion::stack("potion", "water");
    assert!(has_mix(&water, "nether_wart") && is_ingredient("nether_wart") && !is_ingredient("dirt"));
    assert_eq!(potion_of(&mix("nether_wart", &water)).as_deref(), Some("awkward"));
    let s = mix("gunpowder", &water);
    assert_eq!((s.id.as_str(), potion_of(&s).as_deref()), ("splash_potion", Some("water")));
    assert!(!has_mix(&super::mob::potion::stack("potion", "awkward"), "nether_wart"));
    assert!(brew_can_place(4, &Item::new("blaze_powder", 1), &None) && !brew_can_place(0, &Item::new("dirt", 1), &None));
    assert_eq!(song_of(&Item::new("music_disc_cat", 1)), Some((3700, 2)));
}
/// BrewingStandBlockEntity.serverTick: fuel 20 from blaze powder, 400 ticks, the bottles' states with flags 2, awkward potions.
#[test]
fn dt9_brewing_stand_brews() {
    let st = scen("n1_brewing");
    let b = be(&st[1], "2,0,3");
    assert_eq!((b.get("BrewTime").i(), b.get("Fuel").i()), (400, 19));
    assert_eq!(blk(&st[1], "2,0,3"), "brewing_stand[has_bottle_0=true,has_bottle_1=true,has_bottle_2=false]");
    assert_eq!(be(&st[3], "2,0,3").get("BrewTime").i(), 1);
    let it = be(&st[4], "2,0,3").get("Items").arr().to_vec();
    assert_eq!(it[0].get("components").get("minecraft:potion_contents").get("potion").s(), "minecraft:awkward");
    assert_eq!(it[2].get("count").i(), 1);
}
/// A comparator reads the brewing stand as a 5-slot container; data merge's blaze powder is taken as fuel at the next tick.
#[test]
fn dt9_brewing_stand_comparator() {
    let st = scen("n1_comp_brewing");
    assert!(wire(&st[3]).contains("power=3"), "{}", wire(&st[3]));
    assert!(wire(&st[6]).contains("power=6"), "{}", wire(&st[6]));
    assert_eq!(be(&st[6], "2,0,2").get("Fuel").i(), 20);
}
/// CampfireBlockEntity.cookTick: a tag with no CookingTotalTimes cooks at the first tick; the results drop (Containers.dropItemStack).
#[test]
fn dt9_campfire_cooks() {
    let st = scen("n1_campfire_cook");
    let mut got = items(&st[1]); got.sort();
    assert_eq!(got, ["minecraft:baked_potato", "minecraft:cooked_beef", "minecraft:cooked_porkchop"]);
    let c = be(&st[1], "2,0,3");
    assert_eq!(c.get("CookingTimes").arr().iter().map(|x| x.i()).collect::<Vec<_>>(), [1, 0, 1, 0]);
    assert!(c.get("Items").arr().is_empty());
}
/// JukeboxBlockEntity: the comparator reads the song's output (cat: 2); setblock clears the record without telling the comparator.
#[test]
fn dt9_jukebox_comparator() {
    let st = scen("n1_comp_jukebox");
    assert!(wire(&st[3]).contains("power=2"), "{}", wire(&st[3]));
    assert_eq!(blk(&st[5], "2,0,2"), "jukebox[has_record=false]");
    assert!(wire(&st[6]).contains("power=2"), "{}", wire(&st[6]));
}
/// A dropper puts a disc into the jukebox (ContainerSingleItem): has_record, the song plays (ticks_since_song_started), the second disc stays.
#[test]
fn dt9_dropper_feeds_a_jukebox() {
    let st = scen("n1_dropper_jukebox");
    assert_eq!(blk(&st[2], "2,0,3"), "jukebox[has_record=true]");
    assert_eq!(be(&st[2], "2,0,3").get("ticks_since_song_started").i(), 2);
    assert_eq!(be(&st[st.len() - 1], "2,0,3").get("ticks_since_song_started").i(), 36);
    assert_eq!(be(&st[st.len() - 1], "1,0,3").get("Items").arr().len(), 1);
    assert!(items(&st[st.len() - 1]).is_empty());
}
/// LecternBlockEntity.getRedstoneSignal: page 1 of 5 -> 4, page 4 by data merge -> 15, no page-turn pulse.
#[test]
fn dt9_lectern_page_signal() {
    let st = scen("n1_comp_lectern");
    assert!(wire(&st[3]).contains("power=4"), "{}", wire(&st[3]));
    assert_eq!(be(&st[5], "2,0,2").get("Page").i(), 4);
    assert!(wire(&st[6]).contains("power=15"), "{}", wire(&st[6]));
    assert_eq!(blk(&st[6], "2,0,2"), "lectern[facing=north,has_book=true,powered=false]");
}
/// ComposterBlock's InputContainer (from a hopper above, Level.random's chance) and OutputContainer (bone meal to the hopper below).
#[test]
fn dt9_composter_containers() {
    let st = scen("n1_composter_hopper");
    assert_eq!(blk(&st[1], "3,0,3"), "composter[level=1]");
    assert_eq!(blk(&st[5], "3,0,3"), "composter[level=1]");
    let below = be(&st[5], "3,-1,3").get("Items").arr().to_vec();
    assert_eq!((below[0].get("id").s(), below[0].get("count").i()), ("minecraft:bone_meal", 2));
    // a dropper beside it: no slots for that face, nothing thrown, nothing taken
    let st = scen("n1_dropper_composter");
    let last = &st[st.len() - 1];
    assert!(items(last).is_empty());
    assert_eq!(blk(last, "2,0,3"), "composter[level=0]");
    assert_eq!(be(last, "1,0,3").get("Items").arr()[0].get("count").i(), 16);
}
/// The keys vanilla saves: signs (front_text, back_text, is_waxed), beehives (bees), sculk sensors (listener: the selector's candidate,
/// then the vibration in travel with its delay; last_vibration_frequency).
#[test]
fn dt9_saved_keys() {
    let st = scen("n1_pop_banner_sign");
    assert_eq!(be(&st[0], "2,0,4").get("front_text").get("color").s(), "black");
    assert_eq!(be(&st[0], "2,0,4").get("is_waxed").i(), 0);
    let st = scen("n1_comp_beehive");
    assert!(be(&st[2], "2,0,2").get("bees").arr().is_empty() && !matches!(be(&st[2], "2,0,2").get("bees"), J::Null));
    let st = scen("n1_sculk_noteblock");
    let l = be(&st[1], "5,0,3").get("listener");
    assert_eq!((l.get("selector").get("tick").i(), l.get("selector").get("event").get("game_event").s()), (6000, "minecraft:note_block_play"));
    let l = be(&st[2], "5,0,3").get("listener");
    assert_eq!((l.get("event_delay").i(), l.get("event").get("distance").f()), (3, 4.0));
    assert_eq!(be(&st[5], "5,0,3").get("last_vibration_frequency").i(), 10);
}
/// HopperBlockEntity.loadAdditional: a block tag without TransferCooldown loads cooldownTime 0 (not the new block entity's -1).
#[test]
fn dt9_hopper_tag_loads_cooldown_zero() {
    let st = scen("n1_composter_hopper");
    assert_eq!(be(&st[0], "3,1,3").get("TransferCooldown").i(), 0);
    assert_eq!(be(&st[0], "3,-1,3").get("TransferCooldown").i(), -1);
}
/// WaterFluid.beforeDestroyingBlock -> Block.dropResources: ripe wheat washed away drops wheat through its loot table.
#[test]
fn dt9_water_drops_through_the_loot_table() {
    let st = scen("n1_water_breaks_plants");
    assert!(items(&st[4]).iter().any(|i| i == "minecraft:wheat"), "{:?}", items(&st[4]));
}
/// GrowingPlantHeadBlock.updateShape: a kelp head under new kelp turns into the body without scheduling its water (real: no fluid tick).
#[test]
fn dt9_kelp_conversion_schedules_no_water() {
    let st = scen("n1_rt_kelp");
    let at = |t: &J| (t.get("x").i(), t.get("y").i(), t.get("z").i());
    assert!(!st[2].get("fluid_ticks").arr().iter().any(|t| at(t) == (3, 1, 3)));
}
/// PistonMovingBlockEntity.moveCollidedEntities: the planks moving east push the torch's item to x = 3.51 + 0.125 then 4.01 + 0.125; its own
/// move west in between collides with the moving block (MovingPistonBlock.getCollisionShape), so its x motion is 0.
#[test]
fn dt9_moving_blocks_push_items() {
    let st = scen("n1_piston_destroy");
    let x = |s: &J| s.get("entities").arr()[0].get("nbt").get("Pos").arr()[0].f();
    assert!((x(&st[2]) - 3.635).abs() < 1e-9, "{}", x(&st[2]));
    assert!((x(&st[3]) - 4.135).abs() < 1e-9, "{}", x(&st[3]));
    assert_eq!(st[3].get("entities").arr()[0].get("nbt").get("Motion").arr()[0].f(), 0.0);
}
/// PointedDripstoneBlock: the ceiling removed schedules the stalactite's tick (2); both blocks fall, the tip hurting entities (6 per block,
/// 40 at most); a stalactite cannot survive on the floor, so each breaks into its item.
#[test]
fn dt9_stalactite_falls_and_breaks() {
    let st = scen("n1_dripstone_fall");
    let t = st[2].get("ticks").arr().to_vec();
    assert!(t.iter().any(|x| x.get("y").i() == 3 && x.get("t").i() == 2), "{:?}", t.len());
    let fb: Vec<&J> = st[4].get("entities").arr().iter().filter(|e| e.get("type").s() == "minecraft:falling_block").collect();
    assert_eq!(fb.len(), 2);
    assert!(fb.iter().any(|e| e.get("nbt").get("FallHurtMax").i() == 40));
    assert!(st[st.len() - 1].get("entities").arr().iter().all(|e| e.get("type").s() == "minecraft:item"));
    assert!(blk(&st[4], "3,2,3").is_empty() && blk(&st[4], "3,3,3").is_empty());
}
/// PointedDripstoneBlock.randomTick: under a dripstone block with water above the stalactite grows a stalagmite up from the floor until
/// the tips merge (randomTickSpeed 1000, the real server's draws).
#[test]
fn dt9_dripstone_grows_and_merges() {
    let st = scen("n1_rt_dripstone");
    assert_eq!(blk(&st[3], "3,1,3"), "pointed_dripstone[thickness=tip,vertical_direction=up,waterlogged=false]");
    assert_eq!(blk(&st[4], "3,2,3"), "pointed_dripstone[thickness=tip_merge,vertical_direction=up,waterlogged=false]");
    assert_eq!(blk(&st[4], "3,3,3"), "pointed_dripstone[thickness=tip_merge,vertical_direction=down,waterlogged=false]");
}
/// DropperBlock.dispenseFrom: a shulker box the shulker box refuses goes back with setItem, whose limitSize cuts the overstacked stack of 2
/// to the item's stack size 1 (vanilla; Fabric API's DropperBlockMixin only acts when there is no container).
#[test]
fn dt9_dropper_set_item_limits_an_overstacked_stack() {
    let st = scen("n1_dropper_shulker");
    let it = |s: &J| be(s, "1,0,3").get("Items").arr().iter().find(|x| x.get("Slot").i() == 1).map(|x| x.get("count").i());
    assert_eq!(it(&st[9]), Some(2));
    assert_eq!(it(&st[10]), Some(1));
    assert!(items(&st[12]).is_empty());
}
