//! Port of src/build/recover.js (docs/proposed/bot-rust/build-crews.md): can a bot get a block back by breaking it, with the tools it
//! carries? A built block dug out to open a cell the build order closed in is put back afterwards, so it must come back as its own item.
//! Vanilla's answer comes from the loot tables (minecraft-data 1.21.1 `blockLoot`, generated into `loot.txt` by scripts/bot/build_loot.js)
//! and the block's harvest tools and drops (`data::Registry`); the tool's enchantments from its item components. Mods bring their own
//! rules: [`Recover::register`] adds a rule that is asked first.

use crate::client::inv::item::Item;
use crate::data::Registry;
use crate::proto::v767::types::SlotComponentData;
use crate::work::ordmap::OrdMap;
use std::collections::HashMap;
use std::sync::OnceLock;

/// One drop of a block's loot table: the item, its chance (None: absent, read as 1), whether it needs Silk Touch or its absence.
#[derive(Clone, Debug, PartialEq)]
pub struct Drop {
    pub item: String,
    pub chance: Option<f64>,
    pub silk_touch: bool,
    pub no_silk_touch: bool,
}

/// minecraft-data 1.21.1 `blockLoot`: block name -> its drops in order.
pub fn loot() -> &'static HashMap<String, Vec<Drop>> {
    static L: OnceLock<HashMap<String, Vec<Drop>>> = OnceLock::new();
    L.get_or_init(|| parse_loot(include_str!("loot.txt")))
}

/// The table's text form: one line per block, `block item,chance,silk,nosilk;item,...` (chance empty when absent); `#` comments.
pub fn parse_loot(text: &str) -> HashMap<String, Vec<Drop>> {
    let mut out = HashMap::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (block, rest) = line.split_once(' ').unwrap_or((line, ""));
        let mut drops = Vec::new();
        for d in rest.split(';').filter(|d| !d.is_empty()) {
            let f: Vec<&str> = d.split(',').collect();
            let get = |i: usize| f.get(i).copied().unwrap_or("");
            drops.push(Drop {
                item: get(0).to_string(),
                chance: get(1).parse::<f64>().ok(),
                silk_touch: get(2) == "1",
                no_silk_touch: get(3) == "1",
            });
        }
        out.insert(block.to_string(), drops);
    }
    out
}

/// `enchantsOf(bot, it)`: the enchantments of an item stack, name -> level in the order they came (the `enchantments` component; stored
/// enchantments of a book are not the tool's). An id the registry does not know is skipped. (JS falls back to prismarine-item's NBT
/// `enchants` when the component gave nothing: on 1.21.1 that getter returns the component object, not a list, or no list at all, so
/// the fallback never adds anything; not ported.)
pub fn enchants_of(reg: &Registry, it: Option<&Item>) -> OrdMap<String, f64> {
    let mut out = OrdMap::new();
    let Some(it) = it else { return out };
    for c in &it.wire.components {
        let SlotComponentData::Enchantments(e) = &c.data else {
            continue;
        };
        for en in &e.enchantments {
            let name = reg
                .enchantments()
                .iter()
                .find(|d| i64::from(d.id) == i64::from(en.id))
                .map(|d| d.name.as_str())
                .unwrap_or("");
            if !name.is_empty() {
                out.set(name.to_string(), f64::from(en.level));
            }
        }
    }
    out
}

/// `TOOLISH`: /(_pickaxe|_axe|_shovel|_hoe|shears|_sword)$/
pub fn toolish(n: &str) -> bool {
    ["_pickaxe", "_axe", "_shovel", "_hoe", "shears", "_sword"]
        .iter()
        .any(|s| n.ends_with(s))
}

/// What a registered rule is asked: the block, the item wanted back, the tool (None: the bare hand) and its enchantments.
pub struct RuleCtx<'a> {
    pub reg: &'a Registry,
    pub block: &'a str,
    pub item: &'a str,
    pub tool: Option<&'a Item>,
    pub enchants: &'a OrdMap<String, f64>,
}
/// A mod rule: Some(true / false) decides, None leaves it to vanilla.
pub type Rule = Box<dyn Fn(&RuleCtx) -> Option<bool> + Send + Sync>;

/// What `getBack` returns: `{ok: true, tool}` (None: the hand does it) or `{ok: false, why}`.
#[derive(Clone, Debug, PartialEq)]
pub enum Back<'a> {
    Ok(Option<&'a Item>),
    No(String),
}

/// The rules (recover.js `RULES`, module state in JS: one per host here) and the vanilla answer.
#[derive(Default)]
pub struct Recover {
    rules: Vec<Rule>,
}

impl Recover {
    pub fn new() -> Recover {
        Recover::default()
    }
    /// `register(rule)`: asked before vanilla, in the order registered.
    pub fn register(&mut self, rule: Rule) {
        self.rules.push(rule);
    }

    /// `gives(bot, blockName, item, tool)`: does breaking `block` with `tool` give `item` back? The block must be harvestable with the
    /// tool, and a drop of `item` must hold under the tool's Silk Touch; a drop by chance below one half does not count.
    pub fn gives(&self, reg: &Registry, block: &str, item: &str, tool: Option<&Item>) -> bool {
        let enchants = enchants_of(reg, tool);
        let ctx = RuleCtx {
            reg,
            block,
            item,
            tool,
            enchants: &enchants,
        };
        for r in &self.rules {
            if let Some(v) = r(&ctx) {
                return v;
            }
        }
        // `registry.blocksByName[name]` is exact (Registry::block_by_name also takes `minecraft:` names)
        let Some(b) = reg.block_by_name(block).filter(|b| b.name == block) else {
            return false;
        };
        if let Some(h) = &b.harvest_tools {
            let ok = tool
                .is_some_and(|t| u32::try_from(t.id).is_ok_and(|id| h.binary_search(&id).is_ok()));
            if !ok {
                return false;
            }
        }
        let Some(l) = loot().get(block) else {
            // no loot table of its own (wall torches, wall signs share the standing block's): the block's drop list, without conditions
            return b
                .drops
                .iter()
                .any(|&id| reg.item(id).is_some_and(|r| r.name == item));
        };
        let silk = enchants
            .get(&"silk_touch".to_string())
            .copied()
            .unwrap_or(0.0)
            > 0.0;
        l.iter().any(|d| {
            d.item == item
                && d.chance.unwrap_or(1.0) >= 0.5
                && !(d.silk_touch && !silk)
                && !(d.no_silk_touch && silk)
        })
    }

    /// `getBack(bot, blockName, item)`: the tool to break `block` with to get `item` back, among the tools in `items` (the inventory's
    /// `items()` in its order): the one with the fewest enchantments (Silk Touch is kept for where it is needed), else the hand.
    pub fn get_back<'a>(
        &self,
        reg: &Registry,
        items: &'a [Item],
        block: &str,
        item: &str,
    ) -> Back<'a> {
        let mut tools: Vec<(usize, &Item)> = items
            .iter()
            .filter(|i| toolish(&i.name))
            .map(|i| (enchants_of(reg, Some(i)).len(), i))
            .collect();
        // Array.prototype.sort is stable
        tools.sort_by_key(|t| t.0);
        for (_, t) in &tools {
            if self.gives(reg, block, item, Some(t)) {
                return Back::Ok(Some(t));
            }
        }
        if self.gives(reg, block, item, None) {
            return Back::Ok(None);
        }
        let l = loot().get(block);
        let d = l.and_then(|l| l.iter().find(|x| x.item == item));
        Back::No(match (l, d) {
            (None, _) => "no loot table, not in its drops".to_string(),
            (Some(_), None) => format!("{block} never drops {item}"),
            (Some(_), Some(d)) if d.silk_touch => "needs Silk Touch".to_string(),
            _ => "no tool that harvests it".to_string(),
        })
    }
}

/// The recover cases of tests/test_build_unblock_pure.js (there on the 1.20.1 registry, here on 1.21.1: the same loot for these blocks).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::v767::types::{
        SlotAnon, SlotComponent, SlotComponentDataEnchantments,
        SlotComponentDataEnchantmentsEnchantments, SlotComponentType,
    };
    use std::sync::Arc;

    fn item(reg: &Registry, name: &str, enchants: &[&str]) -> Item {
        let id = reg.item_id(name).expect("item") as i32;
        let mut components = Vec::new();
        if !enchants.is_empty() {
            components.push(SlotComponent {
                type_: SlotComponentType::ENCHANTMENTS,
                data: SlotComponentData::Enchantments(SlotComponentDataEnchantments {
                    enchantments: enchants
                        .iter()
                        .map(|e| SlotComponentDataEnchantmentsEnchantments {
                            id: reg.enchantment_by_name(e).expect("enchantment").id as i32,
                            level: 1,
                        })
                        .collect(),
                    show_tooltip: true,
                }),
            });
        }
        Item {
            id,
            count: 1,
            name: Arc::from(name),
            wire: Arc::new(SlotAnon {
                item_id: id,
                added_component_count: components.len() as i32,
                components,
                ..SlotAnon::default()
            }),
            comp: Arc::from(""),
        }
    }
    fn ok(b: &Back) -> bool {
        matches!(b, Back::Ok(_))
    }
    fn tool<'a>(b: &Back<'a>) -> Option<&'a str> {
        match b {
            Back::Ok(Some(t)) => Some(&t.name),
            _ => None,
        }
    }

    #[test]
    fn silk_touch_pickaxes_and_drop_lists() {
        let reg = Registry::vanilla();
        let rc = Recover::new();
        let plain = [item(&reg, "diamond_pickaxe", &[])];
        let silky = [
            item(&reg, "diamond_pickaxe", &[]),
            item(&reg, "iron_pickaxe", &["silk_touch"]),
        ];
        let g = rc.get_back(&reg, &plain, "glass", "glass");
        assert!(matches!(&g, Back::No(w) if w.contains("Silk Touch")));
        assert_eq!(
            tool(&rc.get_back(&reg, &silky, "glass", "glass")),
            Some("iron_pickaxe")
        );
        assert_eq!(
            tool(&rc.get_back(&reg, &silky, "smooth_stone", "smooth_stone")),
            Some("diamond_pickaxe"),
            "Silk Touch is kept for where it is needed"
        );
        let iron = [item(&reg, "iron_pickaxe", &[])];
        assert!(!ok(&rc.get_back(&reg, &iron, "obsidian", "obsidian")));
        assert!(ok(&rc.get_back(&reg, &plain, "obsidian", "obsidian")));
        assert!(!ok(&rc.get_back(&reg, &plain, "stone", "stone")));
        assert!(ok(&rc.get_back(&reg, &plain, "hopper", "hopper")));
        assert!(
            ok(&rc.get_back(&reg, &plain, "redstone_wall_torch", "redstone_torch")),
            "no loot table of its own: its drop list"
        );
        assert!(
            !ok(&rc.get_back(&reg, &[], "smooth_stone", "smooth_stone")),
            "by hand smooth stone drops nothing"
        );
    }

    #[test]
    fn a_registered_rule_decides_first() {
        let reg = Registry::vanilla();
        let mut rc = Recover::new();
        let gold = [item(&reg, "golden_pickaxe", &[])];
        assert!(
            !ok(&rc.get_back(&reg, &gold, "glass", "glass")),
            "negative control"
        );
        rc.register(Box::new(|c: &RuleCtx| {
            (c.block == "glass" && c.tool.is_some_and(|t| &*t.name == "golden_pickaxe"))
                .then_some(true)
        }));
        assert!(ok(&rc.get_back(&reg, &gold, "glass", "glass")));
    }

    #[test]
    fn the_loot_table_is_whole() {
        let l = loot();
        assert_eq!(l.len(), 925);
        let stone = &l["stone"];
        assert_eq!(stone.len(), 2);
        assert_eq!(
            (
                stone[1].item.as_str(),
                stone[1].chance,
                stone[1].no_silk_touch
            ),
            ("cobblestone", Some(0.5), true)
        );
    }
}
