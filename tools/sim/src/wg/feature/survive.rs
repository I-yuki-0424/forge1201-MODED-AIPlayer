//! Unit W3a: BlockState.canSurvive for the blocks the 1.21.1 features place through SimpleBlockFeature, would_survive predicates and their own
//! checks (BushBlock and its subclasses, DoublePlantBlock, SugarCaneBlock, CactusBlock, WaterlilyBlock, seagrass, kelp, SeaPickleBlock,
//! SmallDripleafBlock, SporeBlossomBlock, MushroomBlock, CarpetBlock, the fires). Every other block survives (BlockBehaviour.canSurvive).
use super::bs::{bs, rel, Dir, S, HORIZ, F_LIQUID, F_SOLID, F_SOURCE};
use super::region::World;

type P = (i32, i32, i32);
fn below(p: P) -> P { (p.0, p.1 - 1, p.2) }
fn above(p: P) -> P { (p.0, p.1 + 1, p.2) }

/// BushBlock.mayPlaceOn: dirt or farmland.
fn bush_on(s: S) -> bool { let b = bs(); b.tag(s, "minecraft:dirt") || b.name(s) == "farmland" }

/// BlockState.canSurvive(level, pos).
pub fn can_survive(w: &World, s: S, p: P) -> bool {
    let b = bs();
    let name = b.name(s);
    let half_upper = || b.get(s, "half").as_deref() == Some("upper");
    let dn = w.get(below(p));
    match name {
        // DoublePlantBlock (tall flowers, tall grass, large fern): the upper half needs its lower half
        "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant" => {
            if half_upper() { b.is(dn, s) && b.get(dn, "half").as_deref() == Some("lower") } else { bush_on(dn) }
        }
        "tall_seagrass" => {
            if half_upper() { b.is(dn, s) && b.get(dn, "half").as_deref() == Some("lower") } else {
                let f = w.get(p);
                b.sturdy(dn, Dir::Up) && b.name(dn) != "magma_block" && b.water(f) && b.source(f)
            }
        }
        "small_dripleaf" => {
            if half_upper() { b.is(dn, s) && b.get(dn, "half").as_deref() == Some("lower") } else {
                let f = w.get(p);
                b.tag(dn, "minecraft:small_dripleaf_placeable") || (b.water(f) && b.has(f, F_SOURCE) && bush_on(dn))
            }
        }
        "azalea" | "flowering_azalea" | "mangrove_propagule" => {
            if name == "mangrove_propagule" && b.get(s, "hanging").as_deref() == Some("true") { return b.name(w.get(above(p))) == "mangrove_leaves"; }
            b.name(dn) == "clay" || bush_on(dn)
        }
        "crimson_roots" | "warped_roots" | "nether_sprouts" => b.tag(dn, "minecraft:nylium") || b.name(dn) == "soul_soil" || bush_on(dn),
        "crimson_fungus" | "warped_fungus" => b.tag(dn, "minecraft:nylium") || matches!(b.name(dn), "mycelium" | "soul_soil") || bush_on(dn),
        "dead_bush" => b.tag(dn, "minecraft:dead_bush_may_place_on"),
        "wither_rose" => bush_on(dn) || matches!(b.name(dn), "netherrack" | "soul_sand" | "soul_soil"),
        "brown_mushroom" | "red_mushroom" => {
            // MushroomBlock.canSurvive: #mushroom_grow_block, or getRawBrightness < 13 and a solid-render block below. At FEATURES the
            // oracle never shows a mushroom off #mushroom_grow_block (on stone, under snow): the light read there is 13 or more
            b.tag(dn, "minecraft:mushroom_grow_block")
        }
        "lily_pad" => {
            let up = w.get(p);
            ((b.water(dn) && b.has(dn, F_SOURCE)) || matches!(b.name(dn), "ice" | "frosted_ice")) && !b.fluid(up)
        }
        "seagrass" => b.sturdy(dn, Dir::Up) && b.name(dn) != "magma_block",
        "kelp" | "kelp_plant" => {
            // GrowingPlantBlock.canSurvive: KelpBlock.canAttachTo (not magma), then the head, the body or a sturdy top face
            b.name(dn) != "magma_block" && (matches!(b.name(dn), "kelp" | "kelp_plant") || b.sturdy(dn, Dir::Up))
        }
        "sea_pickle" => top_face(dn) || b.sturdy(dn, Dir::Up),
        "spore_blossom" => b.sturdy_center(w.get(above(p)), Dir::Down) && !b.water(w.get(p)),
        "moss_carpet" => !b.air(dn),
        "sugar_cane" => {
            if b.is(dn, s) { return true; }
            if b.tag(dn, "minecraft:dirt") || b.tag(dn, "minecraft:sand") {
                let q = below(p);
                for d in HORIZ {
                    let n = w.get(rel(q, d));
                    if b.water(n) || b.name(n) == "frosted_ice" { return true; }
                }
            }
            false
        }
        "cactus" => {
            for d in HORIZ {
                let n = w.get(rel(p, d));
                if b.has(n, F_SOLID) || b.lava(n) { return false; }
            }
            (b.name(dn) == "cactus" || b.tag(dn, "minecraft:sand")) && !b.has(w.get(above(p)), F_LIQUID)
        }
        "soul_fire" => b.tag(dn, "minecraft:soul_fire_base_blocks"),
        "fire" => b.sturdy(dn, Dir::Up) || super::bs::DIRS.iter().any(|&d| b.d.fact(w.get(rel(p, d))).ignite > 0),
        _ => {
            if is_bush(name) { bush_on(dn) } else { true }
        }
    }
}
/// The plain BushBlock subclasses (flowers, grass, saplings, berry bushes, petals).
fn is_bush(n: &str) -> bool {
    matches!(n, "short_grass" | "fern" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip"
        | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "torchflower" | "sweet_berry_bush" | "pink_petals")
        || n.ends_with("_sapling")
}
/// The collision shape's top face is not empty (a box reaching y = 1).
fn top_face(s: S) -> bool {
    let b = bs();
    let blk = b.d.block(s);
    b.d.shapes.get(blk.coll as usize).map_or(false, |l| blk.coll != crate::data::NO_SHAPE && l.iter().any(|c| c[4] >= 1.0))
}
