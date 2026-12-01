//! Item stacks as both views of the JS bot hold them (src/native/inventory/items.js and prismarine-item 1.18 on 1.21.1): the item id, the count,
//! the wire form exactly as the server sent it (components and removed components, kept for the click packet) and the stack's identity beyond the
//! item (`comp`: the canonical form of the components, so `isSameItemSameComponents` is a compare), plus the name facts the click rules read
//! (fuel, smeltable, shulker box, bucket, equipment part: the regexes of src/native/inventory/menu.js as string tests).

use crate::data::Registry;
use crate::proto::json::Json;
use crate::proto::v767::types::{tj_slot_component, Slot, SlotAnon};
use std::fmt::Write as _;
use std::sync::Arc;

/// Names and stack sizes by item id (minecraft-data's numbering: what prismarine-item reads for `name` and `stackSize`).
#[derive(Clone, Debug)]
pub struct ItemTable {
    names: Vec<Option<Arc<str>>>,
    stack: Vec<u32>,
    by_name: std::collections::HashMap<Arc<str>, u32>,
    unknown: Arc<str>,
    recipes: std::collections::HashMap<i32, Vec<super::craft::CraftRecipe>>,
}

impl ItemTable {
    pub fn new(reg: &Registry) -> ItemTable {
        let mut names = Vec::new();
        let mut stack = Vec::new();
        let mut by_name = std::collections::HashMap::new();
        for it in reg.items() {
            let i = it.id as usize;
            if names.len() <= i {
                names.resize(i + 1, None);
                stack.resize(i + 1, 0);
            }
            let n: Arc<str> = Arc::from(it.name.as_str());
            by_name.insert(n.clone(), it.stack_size);
            names[i] = Some(n);
            stack[i] = it.stack_size;
        }
        ItemTable {
            names,
            stack,
            by_name,
            unknown: Arc::from("unknown"),
            recipes: super::craft::recipe_table(reg),
        }
    }
    /// prismarine-item's `name`: the registry name, `unknown` for an id it does not know.
    pub fn name(&self, id: i32) -> Arc<str> {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.names.get(i).cloned().flatten())
            .unwrap_or_else(|| self.unknown.clone())
    }
    /// prismarine-item's `stackSize`: the registry's, 1 for an unknown id.
    pub fn stack_size(&self, id: i32) -> i64 {
        usize::try_from(id)
            .ok()
            .and_then(|i| {
                self.names
                    .get(i)
                    .and_then(|n| n.as_ref())
                    .map(|_| self.stack[i])
            })
            .map_or(1, i64::from)
    }
    /// items.js `maxStack` of a stack: the registry's stack size by name, 64 for a name it does not know (`unknown`).
    pub fn max_stack(&self, name: &str) -> i64 {
        self.by_name.get(name).map_or(64, |&s| i64::from(s))
    }
    /// prismarine-recipe `Recipe.find(id)`: the recipes making the item, in minecraft-data's order.
    pub fn recipes(&self, id: i32) -> &[super::craft::CraftRecipe] {
        self.recipes.get(&id).map_or(&[], |v| v.as_slice())
    }
    pub fn id(&self, name: &str) -> Option<i32> {
        let n = name.strip_prefix("minecraft:").unwrap_or(name);
        self.names
            .iter()
            .position(|x| x.as_deref() == Some(n))
            .map(|i| i as i32)
    }
}

/// One stack. Both views share it: mineflayer's window objects (a count of any sign but 0) and the native menus (a count above 0).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i32,
    pub count: i32,
    pub name: Arc<str>,
    /// The wire form as received (count aside): what the click packet writes back.
    pub wire: Arc<SlotAnon>,
    /// items.js `comp`: the components in canonical form, "" for none (removed components are not part of it, as in JS).
    pub comp: Arc<str>,
}

impl Item {
    /// prismarine-item `fromNotch`: null for a count of 0.
    pub fn from_wire(s: &Slot, t: &ItemTable) -> Option<Item> {
        let a = s.anon1.as_ref()?;
        if s.item_count == 0 {
            return None;
        }
        Some(Item {
            id: a.item_id,
            count: s.item_count,
            name: t.name(a.item_id),
            comp: Arc::from(canon_components(a).as_str()),
            wire: Arc::new(a.clone()),
        })
    }
    /// A stack made here (not from the server): no components.
    pub fn new(id: i32, count: i32, t: &ItemTable) -> Item {
        Item {
            id,
            count,
            name: t.name(id),
            wire: Arc::new(SlotAnon {
                item_id: id,
                ..SlotAnon::default()
            }),
            comp: Arc::from(""),
        }
    }
    pub fn with_count(&self, count: i32) -> Item {
        Item {
            count,
            ..self.clone()
        }
    }
    /// prismarine-item `toNotch` of this stack (the wire it came with, this count).
    pub fn to_wire(&self) -> Slot {
        Slot {
            item_count: self.count,
            anon1: Some((*self.wire).clone()),
        }
    }
}

/// `Item.toNotch` of an optional stack: an empty slot is count 0.
pub fn wire_of(s: Option<&Item>) -> Slot {
    s.map_or_else(Slot::default, Item::to_wire)
}

/// items.js `isEmpty`.
pub fn empty(s: Option<&Item>) -> bool {
    s.is_none_or(|x| x.count <= 0)
}
/// items.js `sameItemSameComponents`.
pub fn same_item_same_components(a: Option<&Item>, b: Option<&Item>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) if x.count > 0 && y.count > 0 => x.name == y.name && x.comp == y.comp,
        _ => false,
    }
}
/// windows.js `same`: both empty, or the same item, components and count.
pub fn same_stack(a: Option<&Item>, b: Option<&Item>) -> bool {
    (empty(a) && empty(b))
        || (same_item_same_components(a, b) && a.map(|x| x.count) == b.map(|x| x.count))
}
/// prismarine-item `Item.equal(a, b, matchStackSize, matchNbt)` on 1.21.1: type, metadata (always 0 here) and nbt (always null) and, when asked,
/// the count. Components are not compared.
pub fn prismarine_equal(a: Option<&Item>, b: Option<&Item>, match_count: bool) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.id == y.id && (!match_count || x.count == y.count),
        _ => false,
    }
}

/// items.js `canon(item.components)`: JSON with object keys sorted, '' for none. Only equality of two canonical forms matters (it is the stack
/// identity), so numbers are written as JSON.stringify would make them equal: -0 as 0, NaN and the infinities as null.
pub fn canon_components(a: &SlotAnon) -> String {
    if a.components.is_empty() {
        return String::new();
    }
    let j = Json::Arr(a.components.iter().map(tj_slot_component).collect());
    let mut o = String::new();
    canon(&j, &mut o);
    if o == "[]" || o == "{}" {
        String::new()
    } else {
        o
    }
}

fn canon(j: &Json, o: &mut String) {
    match j {
        Json::Null => o.push_str("null"),
        Json::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => {
            if !n.is_finite() {
                o.push_str("null");
            } else if *n == 0.0 {
                o.push('0');
            } else {
                let _ = write!(o, "{n:?}");
            }
        }
        Json::Str(s) => {
            let _ = write!(o, "{s:?}");
        }
        Json::Arr(a) => {
            o.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                canon(x, o);
            }
            o.push(']');
        }
        Json::Obj(m) => {
            let mut keys: Vec<&(String, Json)> = m.iter().collect();
            // JS sorts by UTF-16 code units: the same order as by chars for keys of the BMP (all protocol field names are ASCII)
            keys.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            o.push('{');
            for (i, (k, v)) in keys.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                let _ = write!(o, "{k:?}:");
                canon(v, o);
            }
            o.push('}');
        }
    }
}

// ---- name facts (src/native/inventory/menu.js) -----------------------------------------------------------------------------------------

/// Equipment part (menu.js `equipmentOf`): 0 main hand, 1 head, 2 chest, 3 legs, 4 feet, 5 off hand (aipcore's `F_EQUIP_SHIFT` numbering).
pub fn equipment_of(n: &str) -> u32 {
    if n.ends_with("_helmet")
        || n.ends_with("_head")
        || n.ends_with("_skull")
        || n == "turtle_helmet"
        || n == "carved_pumpkin"
    {
        1
    } else if n.ends_with("_chestplate") || n == "elytra" {
        2
    } else if n.ends_with("_leggings") {
        3
    } else if n.ends_with("_boots") {
        4
    } else if n == "shield" {
        5
    } else {
        0
    }
}

const FUEL_EXACT: &[&str] = &[
    "lava_bucket",
    "coal_block",
    "coal",
    "charcoal",
    "blaze_rod",
    "dried_kelp_block",
    "stick",
    "bamboo",
    "scaffolding",
    "bowl",
    "ladder",
    "crafting_table",
    "cartography_table",
    "fletching_table",
    "smithing_table",
    "loom",
    "composter",
    "barrel",
    "chest",
    "trapped_chest",
    "lectern",
    "note_block",
    "jukebox",
    "bookshelf",
    "chiseled_bookshelf",
    "daylight_detector",
    "bow",
    "crossbow",
    "fishing_rod",
    "azalea",
    "flowering_azalea",
    "mangrove_roots",
];
const FUEL_SUFFIX: &[&str] = &[
    "_log",
    "_wood",
    "_stem",
    "_hyphae",
    "_planks",
    "_slab",
    "_stairs",
    "_fence",
    "_fence_gate",
    "_trapdoor",
    "_door",
    "_sign",
    "_hanging_sign",
    "_pressure_plate",
    "_button",
    "_boat",
    "_chest_boat",
    "_sapling",
    "_wool",
    "_carpet",
    "_banner",
    "_shelf",
];
const NOT_WOOD_PREFIX: &[&str] = &[
    "crimson_",
    "warped_",
    "stone_",
    "polished_blackstone_",
    "iron_",
    "gold_",
    "light_weighted_",
    "heavy_weighted_",
];
const NOT_WOOD_WORD: &[&str] = &[
    "stone",
    "brick",
    "copper",
    "deepslate",
    "quartz",
    "purpur",
    "prismarine",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "blackstone",
    "sandstone",
    "mud",
    "bamboo_mosaic",
];
const NOT_WOOD_SUFFIX: &[&str] = &["slab", "stairs", "wall", "pressure_plate", "button"];

/// `^(alternatives ending in .*_x)$` for a suffix `_x`: `.*` may be empty, so it is `ends_with`.
fn ends_any(n: &str, sfx: &[&str]) -> bool {
    sfx.iter().any(|s| n.ends_with(s))
}

/// menu.js `isFuel`: FUEL and not NOT_WOOD_FUEL and not an iron / copper door or trapdoor.
pub fn is_fuel(n: &str) -> bool {
    let fuel = FUEL_EXACT.contains(&n) || ends_any(n, FUEL_SUFFIX) || n.starts_with("wooden_");
    if !fuel {
        return false;
    }
    // NOT_WOOD_FUEL: ^(crimson|warped)_ | ^(stone|...)_ | ^(.*W.*)_(slab|stairs|wall|pressure_plate|button)$
    if NOT_WOOD_PREFIX.iter().any(|p| n.starts_with(p)) {
        return false;
    }
    for s in NOT_WOOD_SUFFIX {
        if let Some(head) = n.strip_suffix(s).and_then(|h| h.strip_suffix('_')) {
            if NOT_WOOD_WORD.iter().any(|w| head.contains(w)) {
                return false;
            }
        }
    }
    // /^(iron|copper.*)_(door|trapdoor)$/
    let metal_door = n == "iron_door"
        || n == "iron_trapdoor"
        || ["_door", "_trapdoor"].iter().any(|s| {
            n.starts_with("copper") && n.len() >= "copper".len() + s.len() && n.ends_with(s)
        });
    !metal_door
}

const SMELT_EXACT: &[&str] = &[
    "raw_iron",
    "raw_gold",
    "raw_copper",
    "ancient_debris",
    "sand",
    "red_sand",
    "cobblestone",
    "cobbled_deepslate",
    "stone",
    "stone_bricks",
    "deepslate_bricks",
    "deepslate_tiles",
    "polished_blackstone_bricks",
    "nether_bricks",
    "clay_ball",
    "clay",
    "netherrack",
    "cactus",
    "kelp",
    "sea_pickle",
    "wet_sponge",
    "chorus_fruit",
    "quartz_block",
    "sandstone",
    "red_sandstone",
    "basalt",
    "potato",
    "beef",
    "porkchop",
    "chicken",
    "mutton",
    "rabbit",
    "cod",
    "salmon",
    "terracotta",
];
const SMELT_SUFFIX: &[&str] = &["_ore", "_log", "_wood", "_terracotta"];
const SMELT_GEAR: &[&str] = &[
    "sword",
    "pickaxe",
    "axe",
    "shovel",
    "hoe",
    "helmet",
    "chestplate",
    "leggings",
    "boots",
    "horse_armor",
];

/// menu.js `SMELTABLE.test(name)`.
pub fn is_smeltable(n: &str) -> bool {
    SMELT_EXACT.contains(&n)
        || ends_any(n, SMELT_SUFFIX)
        || n.starts_with("chainmail_")
        || n.strip_prefix("iron_")
            .is_some_and(|r| SMELT_GEAR.contains(&r))
        || n.strip_prefix("golden_")
            .is_some_and(|r| SMELT_GEAR.contains(&r))
}

/// menu.js `isShulker`: /(^|_)shulker_box$/.
pub fn is_shulker(n: &str) -> bool {
    n == "shulker_box" || n.ends_with("_shulker_box")
}

/// menu.js `factsOf(name).facts`: bits of aipcore::menu (fuel, smeltable, shulker box, bucket; equipment part from bit 4).
pub fn facts_of(n: &str) -> u32 {
    use aipcore::menu::{F_BUCKET, F_EQUIP_SHIFT, F_FUEL, F_SHULKER, F_SMELT};
    (if is_fuel(n) { F_FUEL } else { 0 })
        | (if is_smeltable(n) { F_SMELT } else { 0 })
        | (if is_shulker(n) { F_SHULKER } else { 0 })
        | (if n == "bucket" { F_BUCKET } else { 0 })
        | (equipment_of(n) << F_EQUIP_SHIFT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_edges() {
        assert!(
            is_fuel("oak_planks")
                && is_fuel("oak_slab")
                && is_fuel("wooden_pickaxe")
                && is_fuel("_log")
        );
        assert!(
            !is_fuel("stone_slab")
                && !is_fuel("crimson_planks")
                && !is_fuel("iron_door")
                && !is_fuel("copper_door")
        );
        // the metal-door rule only excludes names that start with copper; "copper" in the middle passes it (NOT_WOOD_FUEL has no _door)
        assert!(is_fuel("exposed_copper_trapdoor"));
        assert!(
            !is_fuel("mud_brick_slab")
                && !is_fuel("polished_blackstone_button")
                && is_fuel("bamboo_slab")
        );
        assert!(!is_fuel("bamboo_mosaic_slab") && !is_fuel("bamboo_mosaic"));
        assert!(
            is_smeltable("iron_ore")
                && is_smeltable("iron_axe")
                && !is_smeltable("iron_ingot")
                && is_smeltable("chainmail_boots")
        );
        assert_eq!(equipment_of("carved_pumpkin"), 1);
        assert_eq!(equipment_of("shield"), 5);
        assert!(is_shulker("red_shulker_box") && !is_shulker("shulker_shell"));
    }
}
