//! Unit DT7's tests (`cargo test dtb`): catalogue 2 (block behaviour, the n1_ scenarios) run on the Rust server, with the values the real
//! Fabric 1.21.1 server's dumps gave (real-20261206-064015).
use super::dt::run_one;
use crate::json::{self, J};

fn scen(name: &str) -> Vec<J> {
    let p = format!("{}/dt/{}.json", env!("CARGO_MANIFEST_DIR"), name);
    let sc = json::parse(&std::fs::read_to_string(p).expect("scenario")).expect("json");
    run_one(super::tests::d(), &sc).get("steps").arr().to_vec()
}
fn blk(st: &J, at: &str) -> String { let b = st.get("blocks").get(at).s(); if b.is_empty() { "air".into() } else { b.to_string() } }
fn items(st: &J) -> Vec<(String, i64)> {
    st.get("entities").arr().iter().filter(|e| e.get("type").s() == "minecraft:item").map(|e| (e.get("nbt").get("Item").get("id").s().to_string(), e.get("nbt").get("Item").get("count").i())).collect()
}

/// BlockInput.place loads the tag of `setblock ...barrel{Items:[...]}`; /data merge calls setChanged, so the comparator reads the new count.
#[test]
fn dtb_setblock_tag_and_data_merge_reach_the_comparator() {
    let st = scen("n1_comp_barrel");
    assert_eq!(blk(&st[2], "2,0,2"), "minecraft:barrel[facing=north,open=false]");
    assert_eq!(blk(&st[3], "2,0,4"), "minecraft:redstone_wire[east=none,north=side,power=1,south=side,west=none]");
    assert_eq!(blk(&st[st.len() - 1], "2,0,4"), "minecraft:redstone_wire[east=none,north=side,power=3,south=side,west=none]");
}
/// The block state before a tag keeps its properties (a dispenser facing east).
#[test]
fn dtb_state_properties_before_a_tag() {
    let st = scen("n1_disp_flint_candle");
    assert_eq!(blk(&st[0], "1,0,3"), "minecraft:dispenser[facing=east,triggered=false]");
}
/// FenceBlock.updateShape connects to a fence gate across its side (FenceGateBlock.connectsToDirection); StairBlock.getStairsShape.
#[test]
fn dtb_fence_to_gate_and_stairs_shape() {
    let st = scen("n1_gate_signal");
    assert_eq!(blk(&st[0], "2,0,2"), "minecraft:oak_fence[east=false,north=false,south=false,waterlogged=false,west=true]");
    let st = scen("n1_waterlog_stairs");
    assert_eq!(blk(&st[1], "3,0,2"), "minecraft:oak_stairs[facing=west,half=bottom,shape=outer_right,waterlogged=false]");
}
/// Torches, wall torches, ladders, vines and snow layers pop when their support is removed.
#[test]
fn dtb_supports_removed_pop_blocks() {
    let st = scen("n1_pop_torch_rail");
    assert_eq!((blk(&st[1], "2,1,3"), blk(&st[1], "3,0,3"), blk(&st[1], "5,1,3")), ("air".into(), "air".into(), "air".into()));
    let st = scen("n1_pop_ladder_vine");
    assert_eq!((blk(&st[1], "3,0,3"), blk(&st[1], "3,1,3")), ("air".into(), "air".into()));
    let st = scen("n1_pop_snow");
    assert_eq!((blk(&st[1], "2,1,3"), blk(&st[1], "4,1,3")), ("air".into(), "air".into()));
    let st = scen("n1_pop_banner_sign");
    assert_eq!(["2,1,3", "2,0,4", "4,1,3"].map(|p| blk(&st[1], p)), ["air", "air", "air"].map(String::from));
}
/// BedBlock.updateShape: the head goes with its foot; a door drops one item (its loot table drops only the lower half).
#[test]
fn dtb_bed_halves_and_door_loot() {
    let st = scen("n1_pop_bed");
    assert_eq!(blk(&st[2], "3,0,3"), "air");
    let st = scen("n1_pop_door");
    assert_eq!(items(&st[1]), vec![("minecraft:oak_door".to_string(), 1)]);
}
/// ChorusPlantBlock / ChorusFlowerBlock: a scheduled tick in 1 when the support goes, destroyBlock on it, from the bottom up.
#[test]
fn dtb_chorus_breaks_from_the_bottom() {
    let st = scen("n1_pop_chorus");
    assert_eq!(blk(&st[2], "2,0,3"), "minecraft:chorus_plant[down=true,east=false,north=false,south=false,up=true,west=false]");
    assert_eq!(blk(&st[3], "2,0,3"), "air");
    assert_eq!(blk(&st[4], "2,2,3"), "minecraft:chorus_flower[age=5]");
    assert_eq!(blk(&st[5], "2,2,3"), "air");
}
/// SpongeBlock.tryAbsorbWater on placement: the pool's water is gone and the sponge is wet.
#[test]
fn dtb_sponge_absorbs() {
    let st = scen("n1_sponge");
    assert_eq!(blk(&st[2], "3,0,3"), "minecraft:wet_sponge");
    assert_eq!(blk(&st[2], "1,0,1"), "air");
}
/// ComposterBlock.onPlace at level 7 schedules the ready tick (20): level 8.
#[test]
fn dtb_composter_ready_tick() {
    let st = scen("n1_comp_composter");
    assert_eq!(blk(&st[6], "2,0,2"), "minecraft:composter[level=7]");
    assert_eq!(blk(&st[7], "2,0,2"), "minecraft:composter[level=8]");
}
/// SummonCommand of an item: the tag's Item, Motion, Rotation and Health all 0 (Entity.load), at the position.
#[test]
fn dtb_summoned_item() {
    let st = scen("n1_plate_wood_item");
    let e = st[1].get("entities").arr()[0].get("nbt").clone();
    assert_eq!(e.get("Pos").arr().iter().map(|x| x.f()).collect::<Vec<_>>(), vec![2.5, 0.3, 2.5]);
    assert_eq!(e.get("Rotation").arr()[0].f(), 0.0);
    assert_eq!(e.get("Health").i(), 0);
}
/// An arrow from a dispenser hitting a target block: TargetBlock.onProjectileHit (power from the hit's distance to the face centre, 20 ticks).
#[test]
fn dtb_arrow_powers_target() {
    let st = scen("n1_target_arrow");
    assert_eq!(blk(&st[4], "5,0,3"), "minecraft:target[power=12]");
}
/// PitcherCropBlock.randomTick and BuddingAmethystBlock.randomTick on the seeded Level.random.
#[test]
fn dtb_pitcher_and_amethyst_grow() {
    let st = scen("n1_rt_pitcher");
    assert_eq!(blk(&st[1], "1,0,1"), "minecraft:pitcher_crop[age=1,half=lower]");
    assert_eq!(blk(&st[1], "3,0,5"), "minecraft:pitcher_crop[age=2,half=lower]");
    let st = scen("n1_rt_amethyst");
    assert_eq!(blk(&st[1], "3,1,4"), "minecraft:small_amethyst_bud[facing=south,waterlogged=false]");
}
/// WeatheringCopper (ChangeOverTimeBlock.changeOverTime) and MushroomBlock.randomTick on the seeded Level.random (real-20261206-072346).
#[test]
fn dtb_copper_weathers_and_mushrooms_spread() {
    let st = scen("n1_rt_copper");
    assert_eq!(["0,0,0", "6,0,0", "0,0,6", "6,0,6"].map(|p| blk(&st[1], p)),
        ["minecraft:weathered_copper", "minecraft:weathered_cut_copper", "minecraft:weathered_copper", "minecraft:exposed_copper"].map(String::from));
    let st = scen("n1_rt_mushroom");
    assert_eq!(blk(&st[2], "3,0,0"), "minecraft:red_mushroom");
    assert_eq!(blk(&st[2], "5,0,6"), "minecraft:brown_mushroom");
}
/// ChorusFlowerBlock.randomTick on end stone: the flower becomes a plant (getStateWithConnections) and a flower grows above.
#[test]
fn dtb_chorus_flower_grows() {
    let st = scen("n1_rt_chorus_flower");
    assert_eq!(blk(&st[1], "4,0,4"), "minecraft:chorus_plant[down=true,east=false,north=false,south=false,up=true,west=false]");
    assert_eq!(blk(&st[1], "4,2,4"), "minecraft:chorus_flower[age=0]");
}
/// VineBlock.randomTick: the vine climbs into the air above with the faces it keeps (nextBoolean per side).
#[test]
fn dtb_vine_spreads_up() {
    let st = scen("n1_rt_vines");
    assert_eq!(blk(&st[1], "3,4,3"), "minecraft:vine[east=false,north=true,south=false,up=false,west=false]");
}
