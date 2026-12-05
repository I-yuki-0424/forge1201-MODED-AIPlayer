//! The owner's "any block" stand-ins of a teacher sample (CIRCUIT-CLASSES-v1 section 3): a block of a circuit that only has to be of a kind
//! is built with a stand-in no circuit uses, and matches every block of that kind.
//!
//! | stand-in | matches |
//! |---|---|
//! | `mud_bricks` | an opaque full cube that conducts redstone and moves with a piston like stone (concrete, wool, cobblestone, planks ...) |
//! | `prismarine_brick_slab` | any slab with the same `type` (bottom / top / double) and `waterlogged` |
//! | `purple_stained_glass` | any glass block (plain, stained, tinted): a full cube that does not conduct redstone |
//!
//! "Moves like stone" excludes what plays another part in a circuit: immovable or breaking blocks (obsidian, bedrock, block entities),
//! sticky ones (slime, honey), gravity blocks, redstone parts and power sources, soul sand / magma (bubble columns), leaves, melting ice.
//! Decoration that only looks different is in (glowstone, shroomlight, sea lantern, packed / blue ice, pumpkins: the owner's main storage
//! has them where a teacher sample has the stand-in, sorter.select 2026-12-05). Pure: no registry; the full-cube test is the caller's.

use crate::build::state as S;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wild {
    Opaque,
    Slab,
    Transparent,
}

impl Wild {
    pub fn name(self) -> &'static str {
        match self {
            Wild::Opaque => "any_opaque",
            Wild::Slab => "any_slab",
            Wild::Transparent => "any_transparent",
        }
    }
}

/// The stand-in a block name is, if any.
pub fn wild_of(name: &str) -> Option<Wild> {
    match S::bare(name) {
        "mud_bricks" => Some(Wild::Opaque),
        "prismarine_brick_slab" => Some(Wild::Slab),
        "purple_stained_glass" => Some(Wild::Transparent),
        _ => None,
    }
}

/// Glass of any kind: the transparent stand-in's family.
pub fn glass(n: &str) -> bool {
    n == "glass" || n == "tinted_glass" || n.ends_with("_stained_glass")
}

/// Full cubes that do not behave like stone in a circuit (see the module text).
fn special(n: &str) -> bool {
    const NAMES: &[&str] = &[
        "obsidian",
        "crying_obsidian",
        "bedrock",
        "reinforced_deepslate",
        "respawn_anchor",
        "ancient_debris",
        "netherite_block",
        "end_portal_frame",
        "slime_block",
        "honey_block",
        "redstone_block",
        "observer",
        "piston",
        "sticky_piston",
        "note_block",
        "dispenser",
        "dropper",
        "crafter",
        "target",
        "redstone_lamp",
        "tnt",
        "soul_sand",
        "magma_block",
        "sand",
        "red_sand",
        "gravel",
        "suspicious_sand",
        "suspicious_gravel",
        "spawner",
        "beacon",
        "jukebox",
        "chest",
        "trapped_chest",
        "barrel",
        "furnace",
        "blast_furnace",
        "smoker",
        "ender_chest",
        "lodestone",
        "scaffolding",
        "daylight_detector",
        "sculk_sensor",
        "calibrated_sculk_sensor",
        "sculk_shrieker",
        "sculk_catalyst",
        "chiseled_bookshelf",
        "decorated_pot",
        "trial_spawner",
        "vault",
        "budding_amethyst",
        "frosted_ice",
        "ice",
    ];
    NAMES.contains(&n)
        || glass(n)
        || n.ends_with("_concrete_powder")
        || n.ends_with("_leaves")
        || n.ends_with("_shulker_box")
        || n == "shulker_box"
        || n.ends_with("command_block")
        || n.ends_with("_glazed_terracotta") // pushed, never pulled by sticky pistons
}

/// Full cubes that are a circuit part of their own and also an ordinary solid block for a neighbouring unit (owner 2026-12-05: in Krebs Main
/// Storage the observer of a shulker loader is the solid block a sorter needs; one block, two units). They fit the opaque stand-in and stay
/// themselves for their own unit. A piston only while retracted (extended it is not a full cube).
pub fn shared(name: &str, props: &[(String, String)]) -> bool {
    match S::bare(name) {
        "observer" | "dropper" | "dispenser" | "crafter" | "note_block" | "redstone_lamp" => true,
        "piston" | "sticky_piston" => crate::work::js::get(props, "extended") != Some("true"),
        _ => false,
    }
}

/// Does a block (bare or namespaced name, its properties) fit the stand-in? `full_cube`: the block's collision shape is the full cube.
pub fn fits(
    w: Wild,
    name: &str,
    props: &[(String, String)],
    want_props: &[(String, String)],
    full_cube: bool,
) -> bool {
    let n = S::bare(name);
    match w {
        Wild::Opaque => full_cube && (!special(n) || shared(n, props)),
        Wild::Transparent => glass(n),
        Wild::Slab => {
            let same =
                |k: &str| crate::work::js::get(props, k) == crate::work::js::get(want_props, k);
            n.ends_with("_slab") && same("type") && same("waterlogged")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(kv: &[(&str, &str)]) -> Vec<(String, String)> {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn stand_ins_and_what_they_match() {
        assert_eq!(wild_of("minecraft:mud_bricks"), Some(Wild::Opaque));
        assert_eq!(wild_of("prismarine_brick_slab"), Some(Wild::Slab));
        assert_eq!(wild_of("purple_stained_glass"), Some(Wild::Transparent));
        assert_eq!(wild_of("white_concrete"), None);
        for n in [
            "white_concrete",
            "cobblestone",
            "white_wool",
            "oak_planks",
            "stone_bricks",
        ] {
            assert!(fits(Wild::Opaque, n, &[], &[], true), "{n}");
        }
        for n in [
            "obsidian",
            "slime_block",
            "crying_obsidian",
            "sand",
            "white_stained_glass",
            "chest",
            "ice",
        ] {
            assert!(!fits(Wild::Opaque, n, &[], &[], true), "{n}");
        }
        for n in ["observer", "dropper", "note_block"] {
            assert!(fits(Wild::Opaque, n, &[], &[], true), "{n} (shared)");
        }
        let out = p(&[("extended", "true")]);
        assert!(!fits(Wild::Opaque, "sticky_piston", &out, &[], true));
        assert!(fits(Wild::Opaque, "sticky_piston", &[], &[], true));
        for n in ["glowstone", "packed_ice", "shroomlight"] {
            assert!(fits(Wild::Opaque, n, &[], &[], true), "{n}");
        }
        assert!(!fits(Wild::Opaque, "oak_slab", &[], &[], false));
        assert!(fits(Wild::Transparent, "glass", &[], &[], true));
        assert!(fits(
            Wild::Transparent,
            "white_stained_glass",
            &[],
            &[],
            true
        ));
        assert!(!fits(Wild::Transparent, "glass_pane", &[], &[], false));
        let bottom = p(&[("type", "bottom"), ("waterlogged", "false")]);
        let top = p(&[("type", "top"), ("waterlogged", "false")]);
        assert!(fits(
            Wild::Slab,
            "smooth_stone_slab",
            &bottom,
            &bottom,
            false
        ));
        assert!(!fits(Wild::Slab, "smooth_stone_slab", &top, &bottom, false));
        assert!(!fits(Wild::Slab, "smooth_stone", &[], &bottom, true));
    }
}
