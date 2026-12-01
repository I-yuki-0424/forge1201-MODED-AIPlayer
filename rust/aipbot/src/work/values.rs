//! The data side of src/work/bot/janitor.js that the registries read: item values (0 worthless .. 100 never discarded), and the tool and
//! food classes. The upkeep planner itself (`plan`, `restock`, `maintain`) is the janitor port's.

pub const DEFAULT_VALUE: f64 = 50.0;

/// `VALUES`.
pub fn table_value(name: &str) -> Option<f64> {
    Some(match name {
        "dirt" | "grass_block" | "coarse_dirt" | "gravel" | "poisonous_potato" => 0.0,
        "sand" | "red_sand" | "dripstone_block" | "calcite" | "smooth_basalt" => 2.0,
        "cobblestone" | "cobbled_deepslate" | "stone" | "deepslate" => 5.0,
        "andesite" | "diorite" | "granite" | "tuff" => 3.0,
        "netherrack" | "rotten_flesh" => 1.0,
        "flint" => 8.0,
        "spider_eye" | "arrow" => 4.0,
        "bone" => 6.0,
        "string" => 10.0,
        "gunpowder" => 12.0,
        "coal" => 40.0,
        "charcoal" => 35.0,
        "raw_copper" => 45.0,
        "copper_ingot" | "quartz" => 50.0,
        "raw_iron" | "raw_gold" | "create:brass_ingot" => 70.0,
        "iron_ingot" | "gold_ingot" => 75.0,
        "redstone" | "create:andesite_alloy" => 55.0,
        "lapis_lazuli" | "create:raw_zinc" => 60.0,
        "clay_ball" | "oak_planks" => 25.0,
        "oak_log" | "spruce_log" | "birch_log" => 30.0,
        "stick" => 15.0,
        "diamond"
        | "emerald"
        | "netherite_ingot"
        | "netherite_scrap"
        | "ancient_debris"
        | "enchanted_golden_apple" => 100.0,
        "create:zinc_ingot" => 65.0,
        _ => return None,
    })
}

/// A job's value policy (`policy.value`: item -> value, the operator's overrides).
pub type ValuePolicy = Vec<(String, f64)>;

/// `valueOf(name, policy)`.
pub fn value_of(name: &str, policy: &[(String, f64)]) -> f64 {
    if let Some((_, v)) = policy.iter().find(|(k, _)| k == name) {
        return *v;
    }
    table_value(name).unwrap_or(DEFAULT_VALUE)
}

/// `TOOL`: /(_pickaxe|_axe|_shovel|_hoe|_sword|_helmet|_chestplate|_leggings|_boots|^shield$|^bow$|^crossbow$|^trident$|^shears$|^elytra$|fishing_rod|bucket|^flint_and_steel$|wrench|goggles)/
pub fn is_tool(n: &str) -> bool {
    [
        "_pickaxe",
        "_axe",
        "_shovel",
        "_hoe",
        "_sword",
        "_helmet",
        "_chestplate",
        "_leggings",
        "_boots",
        "fishing_rod",
        "bucket",
        "wrench",
        "goggles",
    ]
    .iter()
    .any(|s| n.contains(s))
        || matches!(
            n,
            "shield" | "bow" | "crossbow" | "trident" | "shears" | "elytra" | "flint_and_steel"
        )
}

/// `FOOD`: /^(bread|cooked_[a-z_]+|baked_potato|apple|golden_apple|carrot|golden_carrot|pumpkin_pie|beef|porkchop|mutton|chicken|cod|salmon|dried_kelp|melon_slice|sweet_berries|cookie|mushroom_stew)$/
pub fn is_food(n: &str) -> bool {
    matches!(
        n,
        "bread"
            | "baked_potato"
            | "apple"
            | "golden_apple"
            | "carrot"
            | "golden_carrot"
            | "pumpkin_pie"
            | "beef"
            | "porkchop"
            | "mutton"
            | "chicken"
            | "cod"
            | "salmon"
            | "dried_kelp"
            | "melon_slice"
            | "sweet_berries"
            | "cookie"
            | "mushroom_stew"
    ) || n
        .strip_prefix("cooked_")
        .is_some_and(|r| crate::work::pat::az_(r, true))
}
