//! The name and shape rules the JS modules keep as regexes and sets, as functions (no regex dependency). Each says where its JS original lives; the
//! parity test (tests/data_table.rs) compares the table built from them with the JS table, state by state.

use super::defs::{BoundingBox, Box6};

/// src/skills/world.js `kindOf`: the walking kind of a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Air,
    Solid,
    Water,
    Climb,
    Liquid,
    Danger,
    Partial,
}

impl Kind {
    /// src/nav/rust.js KIND_CODE.
    pub fn code(self) -> u32 {
        match self {
            Kind::Partial => 0,
            Kind::Air => 1,
            Kind::Solid => 2,
            Kind::Water => 3,
            Kind::Climb => 4,
            Kind::Liquid => 5,
            Kind::Danger => 6,
        }
    }
}

const DANGER: &[&str] = &[
    "lava",
    "fire",
    "soul_fire",
    "magma_block",
    "cactus",
    "sweet_berry_bush",
    "wither_rose",
    "powder_snow",
    "cobweb",
    "campfire",
    "soul_campfire",
    "pointed_dripstone",
    "nether_portal",
    "end_portal",
    "end_gateway",
];
const LIQUID: &[&str] = &["water", "lava", "bubble_column"];
const WATER: &[&str] = &["water", "seagrass", "tall_seagrass", "kelp", "kelp_plant"];
const WORLD_CLIMB: &[&str] = &["ladder", "vine"];
const INTERACTIVE: &[&str] = &[
    "chest",
    "barrel",
    "crafting_table",
    "furnace",
    "smoker",
    "door",
    "trapdoor",
    "fence_gate",
    "lever",
    "button",
    "bed",
    "anvil",
    "shulker_box",
    "hopper",
    "dispenser",
    "dropper",
    "brewing_stand",
    "enchanting_table",
    "loom",
    "grindstone",
    "stonecutter",
    "cartography_table",
    "smithing_table",
    "note_block",
    "redstone_wire",
    "repeater",
    "comparator",
    "daylight_detector",
    "bell",
    "lectern",
    "composter",
    "cake",
    "beacon",
    "sign",
    "hanging_sign",
];
const CREW_CLIMB: &[&str] = &[
    "vine",
    "ladder",
    "scaffolding",
    "twisting_vines",
    "twisting_vines_plant",
    "weeping_vines",
    "weeping_vines_plant",
    "cave_vines",
    "cave_vines_plant",
];
const AVOID_IN: &[&str] = &[
    "lava",
    "fire",
    "soul_fire",
    "nether_portal",
    "end_portal",
    "end_gateway",
    "cobweb",
    "sweet_berry_bush",
    "bubble_column",
    "wither_rose",
    "magma_block",
    "campfire",
    "soul_campfire",
    "pointed_dripstone",
    "cactus",
    "moving_piston",
];
const NO_STAND: &[&str] = &[
    "magma_block",
    "campfire",
    "soul_campfire",
    "cactus",
    "pointed_dripstone",
    "honey_block",
    "slime_block",
    "powder_snow",
    "scaffolding",
    "hopper",
    "composter",
];
const PLACEABLE: &[&str] = &[
    "air",
    "cave_air",
    "void_air",
    "water",
    "short_grass",
    "tall_grass",
    "fern",
    "large_fern",
    "dead_bush",
    "bush",
    "short_dry_grass",
    "tall_dry_grass",
    "vine",
    "glow_lichen",
    "snow",
    "seagrass",
    "tall_seagrass",
    "crimson_roots",
    "warped_roots",
    "nether_sprouts",
    "hanging_roots",
    "leaf_litter",
];
const OFFSET: &[&str] = &["bamboo", "bamboo_sapling", "pointed_dripstone"];
const PHYS_CLIMBABLE: &[&str] = &[
    "ladder",
    "vine",
    "scaffolding",
    "weeping_vines",
    "weeping_vines_plant",
    "twisting_vines",
    "twisting_vines_plant",
    "cave_vines",
    "cave_vines_plant",
];
const FALLING: &[&str] = &[
    "sand",
    "red_sand",
    "gravel",
    "suspicious_sand",
    "suspicious_gravel",
    "pointed_dripstone",
    "anvil",
    "chipped_anvil",
    "damaged_anvil",
    "scaffolding",
    "dragon_egg",
];

fn is_in(set: &[&str], n: &str) -> bool {
    set.contains(&n)
}

/// Regex `(^|_)(w1|w2|...)$`: the name is one of the words, or ends with `_` + one of them.
fn ends_word(words: &[&str], n: &str) -> bool {
    words.iter().any(|w| {
        n == *w
            || (n.len() > w.len() && n.ends_with(w) && n.as_bytes()[n.len() - w.len() - 1] == b'_')
    })
}

/// src/skills/world.js INTERACTIVE.
pub fn is_interactive(n: &str) -> bool {
    ends_word(INTERACTIVE, n)
}

/// src/skills/world.js `kindOf` (the block's name, bounding box and collision boxes).
pub fn kind_of(name: &str, bbox: BoundingBox, shapes: &[Box6]) -> Kind {
    if is_in(DANGER, name) {
        return Kind::Danger;
    }
    if is_in(WATER, name) {
        return Kind::Water;
    }
    if is_in(WORLD_CLIMB, name) {
        return Kind::Climb;
    }
    if is_in(LIQUID, name) {
        return Kind::Liquid;
    }
    if bbox == BoundingBox::Empty {
        return Kind::Air;
    }
    if shapes.len() == 1 {
        let s = &shapes[0];
        if s[0] <= 0.0 && s[1] <= 0.0 && s[2] <= 0.0 && s[3] >= 1.0 && s[4] >= 0.8 && s[5] >= 1.0 {
            return Kind::Solid;
        }
    }
    Kind::Partial
}

/// src/nav/plan.js FALLING.
pub fn is_falling(n: &str) -> bool {
    if is_in(FALLING, n) {
        return true;
    }
    // [a-z_]+_concrete_powder
    match n.strip_suffix("_concrete_powder") {
        Some(p) => !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'),
        None => false,
    }
}

/// src/nav/plan.js SKY_BLOCK (/leaves|water|cobweb/, unanchored).
pub fn is_sky_block(n: &str) -> bool {
    n.contains("leaves") || n.contains("water") || n.contains("cobweb")
}

/// src/build/move.js CLIMB.
pub fn crew_climb(n: &str) -> bool {
    is_in(CREW_CLIMB, n)
}
/// src/build/move.js AVOID_IN.
pub fn crew_avoid_in(n: &str) -> bool {
    is_in(AVOID_IN, n)
}
/// src/build/move.js NO_STAND (`.*_fence`, `.*_wall`, `.*_fence_gate`, `.*_bed` are suffix tests).
pub fn crew_no_stand(n: &str) -> bool {
    is_in(NO_STAND, n)
        || n.ends_with("_fence")
        || n.ends_with("_wall")
        || n.ends_with("_fence_gate")
        || n.ends_with("_bed")
}
/// src/build/move.js PLACEABLE.
pub fn crew_placeable(n: &str) -> bool {
    is_in(PLACEABLE, n)
}
/// src/build/move.js OFFSET.
pub fn crew_offset(n: &str) -> bool {
    is_in(OFFSET, n)
}

fn mid(s: &Box6) -> bool {
    s[0] < 0.8 && s[3] > 0.2 && s[2] < 0.8 && s[5] > 0.2
}

/// src/build/move.js `standsOn`.
pub fn stands_on(name: &str, bbox: BoundingBox, shapes: &[Box6]) -> bool {
    if bbox != BoundingBox::Block || crew_no_stand(name) {
        return false;
    }
    let top = shapes
        .iter()
        .map(|s| s[4])
        .fold(f64::NEG_INFINITY, f64::max);
    (0.85..=1.0 + 1e-6).contains(&top) && shapes.iter().any(|s| s[4] >= 0.85 && mid(s))
}

/// src/build/move.js `partialOn`: the top of the partial block under the cell's middle.
pub fn partial_on(name: &str, bbox: BoundingBox, shapes: &[Box6]) -> Option<f64> {
    if bbox != BoundingBox::Block || crew_no_stand(name) {
        return None;
    }
    let top = shapes
        .iter()
        .filter(|s| mid(s))
        .map(|s| s[4])
        .fold(f64::NEG_INFINITY, f64::max);
    if top == f64::NEG_INFINITY {
        return None;
    }
    (top > 0.0 && top < 0.85).then_some(top)
}

/// src/native/physics/blocks.js CLIMBABLE.
pub fn ph_climbable(n: &str) -> bool {
    is_in(PHYS_CLIMBABLE, n)
}
/// blocks.js `fenceLike`.
pub fn ph_fence_like(n: &str) -> bool {
    n.ends_with("_fence") || n.ends_with("_wall") || n.ends_with("_fence_gate")
}
/// Friction in thousandths (blocks.js FRICTION, default 0.6).
pub fn ph_friction_milli(n: &str) -> u32 {
    match n {
        "ice" | "packed_ice" | "frosted_ice" => 980,
        "blue_ice" => 989,
        "slime_block" => 800,
        _ => 600,
    }
}
/// Speed factor in thousandths (SPEED, default 1).
pub fn ph_speed_milli(n: &str) -> u32 {
    match n {
        "soul_sand" | "honey_block" => 400,
        _ => 1000,
    }
}
/// Jump factor in thousandths (JUMP, default 1).
pub fn ph_jump_milli(n: &str) -> u32 {
    if n == "honey_block" {
        500
    } else {
        1000
    }
}
/// blocks.js WATER_PLANTS: always hold a water source.
pub fn ph_water_plant(n: &str) -> bool {
    matches!(n, "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regex_equivalents() {
        assert!(
            is_interactive("chest")
                && is_interactive("oak_door")
                && is_interactive("trapped_chest")
                && is_interactive("oak_wall_hanging_sign")
        );
        assert!(
            !is_interactive("chestnut")
                && !is_interactive("stone")
                && !is_interactive("xdoor")
                && !is_interactive("")
        );
        assert!(
            is_falling("sand")
                && is_falling("white_concrete_powder")
                && !is_falling("_concrete_powder")
                && !is_falling("white2_concrete_powder")
        );
        assert!(!is_falling("red_sandstone") && !is_falling("concrete_powder"));
        assert!(
            crew_no_stand("oak_fence")
                && crew_no_stand("_wall")
                && crew_no_stand("red_bed")
                && !crew_no_stand("fence")
                && !crew_no_stand("bedrock")
        );
        assert!(
            is_sky_block("oak_leaves")
                && is_sky_block("water")
                && is_sky_block("cobweb")
                && !is_sky_block("stone")
        );
    }

    #[test]
    fn stands_and_partial() {
        let full = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        let slab = [[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]];
        assert!(stands_on("stone", BoundingBox::Block, &full));
        assert!(!stands_on("stone", BoundingBox::Block, &[]));
        assert!(!stands_on("stone", BoundingBox::Empty, &full));
        assert_eq!(partial_on("stone", BoundingBox::Block, &slab), Some(0.5));
        assert_eq!(partial_on("stone", BoundingBox::Block, &full), None);
        assert_eq!(partial_on("oak_fence", BoundingBox::Block, &slab), None);
        assert_eq!(kind_of("stone", BoundingBox::Block, &full), Kind::Solid);
        assert_eq!(kind_of("stone", BoundingBox::Block, &slab), Kind::Partial);
        assert_eq!(kind_of("vine", BoundingBox::Empty, &[]), Kind::Climb);
    }
}
