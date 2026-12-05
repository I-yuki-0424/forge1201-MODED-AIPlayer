//! Unit DT2 (TASK-20261203-089): bone meal as vanilla 1.21.1 applies it, from a player (BoneMealItem.useOn) and from a dispenser (the
//! OptionalDispenseItemBehavior of DispenseItemBehavior.bootStrap): BoneMealItem.growCrop over the BonemealableBlocks below and
//! BoneMealItem.growWaterPlant (seagrass), every draw from Level.random in vanilla's order.
//!
//! BonemealableBlocks here: GrassBlock (the 128 walks of performBonemeal, short grass grown on, the biome's first flower feature one time in 8,
//! else the placed feature grass_bonemeal: both through the world generation's feature code on the live level, grow.rs), TallGrassBlock
//! (short grass and fern: tall grass and large fern), SaplingBlock (isBonemealSuccess 0.45, advanceTree: grow.rs), CropBlock (wheat,
//! carrots, potatoes; BeetrootBlock's increase / 3, TorchflowerCropBlock's 1), StemBlock (with the random tick at age 7), SweetBerryBushBlock,
//! CocoaBlock. Open: the other BonemealableBlocks (mushrooms, fungi, nylium, moss, azalea, big dripleaf, glow berries, vines, mangrove
//! propagules, pitcher crops, pink petals, sea pickles, kelp, bamboo, tall flowers) are not valid targets yet, and growWaterPlant's corals of
//! the warm ocean (BiomeTags.PRODUCES_CORALS_FROM_BONEMEAL) are not placed: seagrass only.
use crate::redstone as rs;
use crate::sim::Sim;
use crate::wg::feature::bs::bs;
use crate::wg::feature::features::{self, Cfg};
use crate::wg::feature::place::{registry, Conf, Placed};
use std::sync::Arc;

type P = [i32; 3];
const UP: usize = 1;
fn get(s: &Sim, p: P) -> u16 { rs::get(s, p) }
fn nm(s: &Sim, id: u16) -> &str { &s.d.block(id).name }
fn above(p: P) -> P { [p[0], p[1] + 1, p[2]] }
fn below(p: P) -> P { [p[0], p[1] - 1, p[2]] }
fn age(s: &Sim, st: u16) -> i32 { rs::pr(&s.d, st, "age").parse().unwrap_or(0) }
fn is_air(s: &Sim, id: u16) -> bool { matches!(nm(s, id), "air" | "cave_air" | "void_air") }
/// BlockState.isCollisionShapeFullBlock.
fn full_block(s: &Sim, id: u16) -> bool {
    let b = s.d.block(id);
    if b.coll == crate::data::NO_SHAPE { return b.kind == crate::data::Kind::Solid; }
    s.d.shapes.get(b.coll as usize).map_or(false, |v| v.len() == 1 && v[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
}
/// BushBlock.mayPlaceOn: BlockTags.DIRT or farmland.
fn bush_soil(s: &Sim, id: u16) -> bool { nm(s, id) == "farmland" || bs().tag(crate::grow::to_s(s, id), "minecraft:dirt") }
fn crop(n: &str) -> bool { matches!(n, "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop") }
fn max_age(n: &str) -> i32 { match n { "beetroots" => 3, "torchflower_crop" => 2, _ => 7 } }

/// BonemealableBlock.isValidBonemealTarget of the block at `p`; None when the block is not one this file knows.
fn valid_target(s: &Sim, p: P, st: u16) -> Option<bool> {
    let n = nm(s, st);
    Some(match n {
        "grass_block" => is_air(s, get(s, above(p))),
        "short_grass" | "fern" => true,
        _ if n.ends_with("_sapling") && n != "bamboo_sapling" => true,
        _ if crop(n) => age(s, st) < max_age(n),
        "pumpkin_stem" | "melon_stem" => age(s, st) != 7,
        "sweet_berry_bush" => age(s, st) < 3,
        "cocoa" => age(s, st) < 2,
        _ => return None,
    })
}
/// BonemealableBlock.isBonemealSuccess (SaplingBlock: Level.random.nextFloat() < 0.45; the others true).
fn success(s: &mut Sim, st: u16) -> bool {
    let n = nm(s, st);
    if n.ends_with("_sapling") { return (s.rt.random.next_float() as f64) < 0.45; }
    true
}
/// BonemealableBlock.performBonemeal.
fn perform(s: &mut Sim, p: P, st: u16) {
    let n = nm(s, st).to_string();
    match n.as_str() {
        "grass_block" => grass(s, p),
        "short_grass" | "fern" => tall_grass(s, p, &n),
        _ if n.ends_with("_sapling") => crate::grow::advance_tree(s, p, st),
        _ if crop(&n) => {
            // CropBlock.growCrops: getBonemealAgeIncrease = Mth.nextInt(level.random, 2, 5) (BeetrootBlock / 3, TorchflowerCropBlock 1)
            let inc = match n.as_str() { "torchflower_crop" => 1, "beetroots" => crate::jrand::mth_next_int(&mut s.rt.random, 2, 5) / 3, _ => crate::jrand::mth_next_int(&mut s.rt.random, 2, 5) };
            let i = (age(s, st) + inc).min(max_age(&n));
            let u = rs::with(&s.d, st, "age", &i.to_string());
            rs::level_set(s, p, u, 2);
        }
        "pumpkin_stem" | "melon_stem" => {
            let i = (age(s, st) + crate::jrand::mth_next_int(&mut s.rt.random, 2, 5)).min(7);
            let u = rs::with(&s.d, st, "age", &i.to_string());
            rs::level_set(s, p, u, 2);
            if i == 7 { crate::plants::random_tick(s, p, u, &n); }
        }
        "sweet_berry_bush" => { let u = rs::with(&s.d, st, "age", &(age(s, st) + 1).min(3).to_string()); rs::level_set(s, p, u, 2); }
        "cocoa" => { let u = rs::with(&s.d, st, "age", &(age(s, st) + 1).to_string()); rs::level_set(s, p, u, 2); }
        _ => {}
    }
}
/// DoublePlantBlock.placeAt(level, state, pos, flags): the lower half, then the upper (neither waterlogged here: no fluid where these grow).
fn double_plant(s: &mut Sim, block: &str, p: P, flags: u32) {
    let lo = rs::state(&s.d, block, &[("half", "lower")]);
    let hi = rs::state(&s.d, block, &[("half", "upper")]);
    rs::level_set(s, p, lo, flags);
    rs::level_set(s, above(p), hi, flags);
}
/// TallGrassBlock.performBonemeal: tall grass (large fern from a fern) where it survives and the cell above is empty.
fn tall_grass(s: &mut Sim, p: P, n: &str) {
    let block = if n == "fern" { "large_fern" } else { "tall_grass" };
    if bush_soil(s, get(s, below(p))) && is_air(s, get(s, above(p))) { double_plant(s, block, p, 2); }
}

/// DoublePlantBlock.updateShape of the tall plants that stand on soil: the half facing its partner's cell goes when the partner is not the
/// other half of the same block; otherwise BushBlock.updateShape (canSurvive: the lower half on BlockTags.DIRT or farmland, the upper half
/// on the lower). None for other blocks.
pub fn double_plant_shape(s: &Sim, p: P, st: u16, n: &str, dir: usize, nst: u16) -> Option<u16> {
    if !matches!(n, "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant") { return None; }
    let half = rs::pr(&s.d, st, "half");
    let lower = half == "lower";
    let partner = nm(s, nst) == n && rs::pr(&s.d, nst, "half") != half;
    if (dir == 0 || dir == 1) && lower == (dir == UP) && !partner { return Some(s.d.air); }
    let survives = if lower { bush_soil(s, get(s, below(p))) } else { let b = get(s, below(p)); nm(s, b) == n && rs::pr(&s.d, b, "half") == "lower" };
    Some(if survives { st } else { s.d.air })
}
/// BiomeGenerationSettings.getFlowerFeatures().get(0) of a biome: the configured features of its placed features step by step
/// (ConfiguredFeature.getFeatures: itself, then its configuration's features), the first of type flower; its RandomPatchConfiguration's
/// placed feature.
fn flower_feature(biome: &str) -> Option<Arc<Placed>> {
    fn walk(c: &Conf) -> Option<Arc<Placed>> {
        if c.kind == "minecraft:flower" { if let Cfg::Patch { feature, .. } = &c.parsed { return Some(feature.clone()); } }
        let sub: Vec<&Arc<Placed>> = match &c.parsed {
            Cfg::Patch { feature, .. } => vec![feature],
            Cfg::Selector { features, default } => features.iter().map(|f| &f.0).chain(std::iter::once(default)).collect(),
            Cfg::SimpleSelector(v) => v.iter().collect(),
            Cfg::Bool(a, b) => vec![a, b],
            Cfg::VegPatch { veg, .. } => vec![veg],
            _ => vec![],
        };
        sub.into_iter().find_map(|p| walk(&p.feature))
    }
    let reg = registry();
    let b = if biome.contains(':') { biome.to_string() } else { format!("minecraft:{biome}") };
    for step in crate::wg::data().get("biome_features").get(&b).arr() {
        for f in step.arr() { if let Some(pl) = reg.placed.get(f.s()) { if let Some(x) = walk(&pl.feature) { return Some(x); } } }
    }
    None
}
/// PlacedFeature.place of `pl` at `p` on the live level with Level.random (SimpleBlockFeature and DoublePlantBlock.placeAt: flags 2).
fn place_small(s: &mut Sim, pl: &Placed, p: P) {
    let Some(mut w) = crate::grow::live_world(s, p, [p[0] - 1, p[1] - 1, p[2] - 1], [p[0] + 1, p[1] + 2, p[2] + 1]) else { return };
    let mut r = crate::grow::take_rng(s);
    features::place_placed(pl, &mut w, &mut r, (p[0], p[1], p[2]), false);
    crate::grow::give_rng(s, &r);
    crate::grow::replay(s, &mut w, 2);
}
/// GrassBlock.performBonemeal(level, level.random, pos, state).
fn grass(s: &mut Sim, p: P) {
    let up = above(p);
    let bonemeal = registry().placed.get("minecraft:grass_bonemeal").cloned();
    'walk: for i in 0..128 {
        let mut q = up;
        for _ in 0..i / 16 {
            let r = &mut s.rt.random;
            let dx = r.next_int_b(3) - 1;
            let dy = (r.next_int_b(3) - 1) * r.next_int_b(3) / 2;
            let dz = r.next_int_b(3) - 1;
            q = [q[0] + dx, q[1] + dy, q[2] + dz];
            if nm(s, get(s, below(q))) != "grass_block" || full_block(s, get(s, q)) { continue 'walk; }
        }
        let st = get(s, q);
        if nm(s, st) == "short_grass" && s.rt.random.next_int_b(10) == 0 { tall_grass(s, q, "short_grass"); }
        if is_air(s, st) {
            let pl = if s.rt.random.next_int_b(8) == 0 {
                let biome = s.rt.wx.biomes.at(q).to_string();
                match flower_feature(&biome) { Some(f) => f, None => continue }
            } else {
                match bonemeal.as_ref() { Some(f) => f.clone(), None => continue }
            };
            place_small(s, &pl, q);
        }
    }
}

/// BoneMealItem.growCrop(stack, level, pos): true (and one item used) when the block is a valid target; the growth only on success.
pub fn grow_crop(s: &mut Sim, p: P) -> bool {
    let st = get(s, p);
    if valid_target(s, p, st) != Some(true) { return false; }
    if success(s, st) { perform(s, p, st); }
    true
}
/// BoneMealItem.growWaterPlant(stack, level, pos, face): a water cell with a full fluid amount; 128 walks placing seagrass (open: corals).
pub fn grow_water_plant(s: &mut Sim, p: P) -> bool {
    let st = get(s, p);
    if nm(s, st) != "water" || crate::fluid::fluid_at(s, p).map_or(true, |f| f.amount != 8) { return false; }
    let seagrass = s.d.bid("seagrass");
    'walk: for i in 0..128 {
        let mut q = p;
        for _ in 0..i / 16 {
            let r = &mut s.rt.random;
            let dx = r.next_int_b(3) - 1;
            let dy = (r.next_int_b(3) - 1) * r.next_int_b(3) / 2;
            let dz = r.next_int_b(3) - 1;
            q = [q[0] + dx, q[1] + dy, q[2] + dz];
            if full_block(s, get(s, q)) { continue 'walk; }
        }
        // SeagrassBlock.canSurvive (BushBlock: mayPlaceOn the block below: a sturdy top, not magma)
        let dn = get(s, below(q));
        if !(s.d.sturdy(dn, UP) && nm(s, dn) != "magma_block") { continue; }
        let here = get(s, q);
        if nm(s, here) == "water" && crate::fluid::fluid_at(s, q).map_or(false, |f| f.amount == 8) { rs::level_set(s, q, seagrass, 3); }
        else if nm(s, here) == "seagrass" && s.rt.random.next_int_b(10) == 0 {
            // SeagrassBlock.performBonemeal: tall seagrass when water is above
            if nm(s, get(s, above(q))) == "water" { double_plant(s, "tall_seagrass", q, 2); }
        }
    }
    true
}
/// BoneMealItem.useOn: growCrop at the clicked cell, else growWaterPlant in front of a sturdy face. True when an item is used.
pub fn use_on(s: &mut Sim, c: P, face: usize) -> bool {
    if grow_crop(s, c) { return true; }
    let f = crate::sim::FACES[face];
    s.d.sturdy(get(s, c), face) && grow_water_plant(s, [c[0] + f[0], c[1] + f[1], c[2] + f[2]])
}
/// The dispenser's bone meal behaviour: growCrop, else growWaterPlant, at the cell in front. True when an item is used.
pub fn dispense(s: &mut Sim, front: P) -> bool { grow_crop(s, front) || grow_water_plant(s, front) }

#[cfg(test)]
mod tests {
    use super::*;
    /// Plains' first flower feature is flower_plain's inner simple_block (the noise provider of dandelions, tulips ...).
    #[test]
    fn dtg_plains_flower_feature_is_flower_plain() {
        let f = flower_feature("plains");
        assert!(f.is_some());
        assert_eq!(f.map(|p| p.feature.kind.clone()).as_deref(), Some("minecraft:simple_block"));
        assert!(registry().placed.contains_key("minecraft:grass_bonemeal"));
    }
}
