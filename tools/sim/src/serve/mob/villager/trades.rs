//! Villager trading (unit 8f, docs/proposed/FABRIC-ENGINE-v1.md section 9 "8f. Trading"). Each function names the vanilla 1.21.1
//! class:method it follows:
//!   ItemCost, MerchantOffer (uses, maxUses, xp, priceMultiplier, demand, specialPrice, getCostA, updateDemand, satisfiedBy, take),
//!   MerchantOffers.getRecipeFor, VillagerTrades (TRADES: every profession's level 1-5 listings, the ItemListing kinds and their draws),
//!   EnchantmentHelper.enchantItem / selectEnchantment / getAvailableEnchantmentResults with the Enchantments.bootstrap definitions and
//!   the enchantment tags (VanillaEnchantmentTagsProvider), DyedItemColor.applyDyes, AbstractVillager.getOffers / addOffersFromItemListings,
//!   Villager.updateTrades, mobInteract (startTrading, updateSpecialPrices, openTradingScreen), setTradingPlayer / stopTrading /
//!   resetSpecialPrices, rewardTradeXp, shouldIncreaseLevel / increaseMerchantCareer, restock / shouldRestock / catchUpDemand /
//!   updateDemand / resendOffersToTradingPlayer, VillagerData's level thresholds, ServerGamePacketListenerImpl.handleSelectTrade.
//! The merchant menu (MerchantMenu, MerchantContainer, MerchantResultSlot) is in serve/containers.rs.
use super::{Prof, VType};
use crate::data::Data;
use crate::jrand::{mth_next_int, JRandom};
use crate::json::J;
use crate::serve::containers::Kind as MenuKind;
use crate::serve::items::{Item, Slot};
use crate::serve::mob::{Mob, Server};

/// VillagerData.NEXT_LEVEL_XP_THRESHOLDS.
pub const NEXT_LEVEL_XP: [i32; 5] = [0, 10, 70, 150, 250];
/// VillagerData.canLevelUp.
pub fn can_level_up(level: i32) -> bool { (1..5).contains(&level) }
/// VillagerData.getMinXpPerLevel.
pub fn min_xp_per_level(level: i32) -> i32 { if can_level_up(level) { NEXT_LEVEL_XP[level as usize - 1] } else { 0 } }
/// VillagerData.getMaxXpPerLevel.
pub fn max_xp_per_level(level: i32) -> i32 { if can_level_up(level) { NEXT_LEVEL_XP[level as usize] } else { 0 } }

/// ItemCost with an empty DataComponentPredicate (every 1.21.1 trade's): the item and the count.
#[derive(Clone, Debug, PartialEq)]
pub struct Cost { pub item: String, pub n: u32 }
impl Cost {
    /// new ItemCost(item, count).
    pub fn new(item: &str, n: u32) -> Cost { Cost { item: item.to_string(), n } }
    /// ItemCost.test: the same item; the empty predicate takes any components (a damaged or enchanted stack pays too).
    pub fn test(&self, s: &Slot) -> bool { s.as_ref().map_or(false, |i| i.id == self.item && i.n > 0) }
    /// ItemCost.itemStack.
    pub fn stack(&self) -> Item { Item::new(&self.item, self.n) }
}

/// MerchantOffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub a: Cost, pub b: Option<Cost>, pub result: Item, pub uses: i32, pub max_uses: i32, pub reward_exp: bool,
    pub special: i32, pub demand: i32, pub pm: f32, pub xp: i32,
}
impl Offer {
    /// new MerchantOffer(ItemCost, Optional<ItemCost>, ItemStack, maxUses, xp, priceMultiplier): no uses, rewardExp, no special price, no demand.
    pub fn new(a: Cost, b: Option<Cost>, result: Item, max_uses: i32, xp: i32, pm: f32) -> Offer {
        Offer { a, b, result, uses: 0, max_uses, reward_exp: true, special: 0, demand: 0, pm, xp }
    }
    /// MerchantOffer.getModifiedCostCount: count + max(0, floor((float)(count * demand) * priceMultiplier)) + specialPriceDiff, clamped to
    /// 1 .. the item's max stack size.
    pub fn modified_count(&self, c: &Cost, d: &Data) -> u32 {
        let i = c.n as i32;
        let j = (((i.wrapping_mul(self.demand)) as f32 * self.pm).floor() as i32).max(0);
        (i + j + self.special).clamp(1, d.stack_size(&c.item).max(1) as i32) as u32
    }
    /// MerchantOffer.getCostA.
    pub fn cost_a(&self, d: &Data) -> Item { Item::new(&self.a.item, self.modified_count(&self.a, d)) }
    /// MerchantOffer.getCostB (the base count: no demand, no special price).
    pub fn cost_b(&self) -> Slot { self.b.as_ref().map(|c| c.stack()) }
    /// MerchantOffer.updateDemand.
    pub fn update_demand(&mut self) { self.demand = self.demand + self.uses - (self.max_uses - self.uses); }
    /// MerchantOffer.resetUses.
    pub fn reset_uses(&mut self) { self.uses = 0; }
    /// MerchantOffer.isOutOfStock.
    pub fn out_of_stock(&self) -> bool { self.uses >= self.max_uses }
    /// MerchantOffer.needsRestock.
    pub fn needs_restock(&self) -> bool { self.uses > 0 }
    /// MerchantOffer.satisfiedBy(first, second).
    pub fn satisfied_by(&self, x: &Slot, y: &Slot, d: &Data) -> bool {
        if !self.a.test(x) || x.as_ref().map_or(0, |i| i.n) < self.modified_count(&self.a, d) { return false; }
        match &self.b { None => y.is_none(), Some(b) => b.test(y) && y.as_ref().map_or(0, |i| i.n) >= b.n }
    }
    /// MerchantOffer.take: the costs shrunk off the two stacks (getCostA's count, getCostB's), when satisfied.
    pub fn take(&self, x: &mut Slot, y: &mut Slot, d: &Data) -> bool {
        if !self.satisfied_by(x, y, d) { return false; }
        let k = self.cost_a(d).n;
        shrink(x, k);
        if let Some(b) = self.cost_b() { shrink(y, b.n); }
        true
    }
    /// MerchantOffer.STREAM_CODEC as serve writes it (the front end turns it into the trade_list entry): the base costs, the result, isOutOfStock,
    /// uses, maxUses, xp, specialPriceDiff, priceMultiplier, demand.
    pub fn json(&self) -> J {
        J::o(vec![("a", self.a.stack().json()), ("b", self.cost_b().map_or(J::Null, |i| i.json())), ("result", self.result.json()), ("out", J::Bool(self.out_of_stock())),
            ("uses", J::n(self.uses)), ("maxUses", J::n(self.max_uses)), ("xp", J::n(self.xp)), ("special", J::n(self.special)), ("pm", J::n(self.pm as f64)), ("demand", J::n(self.demand))])
    }
}
/// ItemStack.shrink (an emptied stack is no stack).
fn shrink(s: &mut Slot, k: u32) { if let Some(i) = s.as_mut() { i.n = i.n.saturating_sub(k); if i.n == 0 { *s = None; } } }
/// MerchantOffers.getRecipeFor(first, second, hint): the hinted offer alone when 0 < hint < size, else the first satisfied one.
pub fn recipe_for(offers: &[Offer], x: &Slot, y: &Slot, hint: i32, d: &Data) -> Option<usize> {
    if hint > 0 && (hint as usize) < offers.len() { return offers[hint as usize].satisfied_by(x, y, d).then_some(hint as usize); }
    offers.iter().position(|o| o.satisfied_by(x, y, d))
}

// ---- enchanting (EnchantmentHelper with the registry's definitions) ----
/// The item tags an enchantment definition names (VanillaItemTagsProvider).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tag { Armor, Foot, Leg, Chest, Head, Equippable, SharpWeapon, Sword, Weapon, FireAspect, Mining, MiningLoot, Durability, Bow, Crossbow, Fishing, Trident, Mace, Vanishing }
/// The exclusive-set enchantment tags (VanillaEnchantmentTagsProvider).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Excl { Armor, Boots, Bow, Crossbow, Damage, Mining, Riptide }
impl Excl {
    pub fn members(self) -> &'static [&'static str] {
        match self {
            Excl::Armor => &["protection", "blast_protection", "fire_protection", "projectile_protection"], Excl::Boots => &["frost_walker", "depth_strider"],
            Excl::Bow => &["infinity", "mending"], Excl::Crossbow => &["multishot", "piercing"],
            Excl::Damage => &["sharpness", "smite", "bane_of_arthropods", "impaling", "density", "breach"], Excl::Mining => &["fortune", "silk_touch"], Excl::Riptide => &["loyalty", "channeling"],
        }
    }
}
/// Enchantment.EnchantmentDefinition as trading reads it.
#[derive(Clone, Copy, Debug)]
pub struct EnchDef { pub name: &'static str, pub supported: Tag, pub primary: Option<Tag>, pub weight: i32, pub max: i32, pub min_cost: (i32, i32), pub max_cost: (i32, i32), pub excl: Option<Excl> }
impl EnchDef {
    /// Enchantment.Cost.calculate: base + per level x (level - 1).
    pub fn min_cost_at(&self, l: i32) -> i32 { self.min_cost.0 + self.min_cost.1 * (l - 1) }
    pub fn max_cost_at(&self, l: i32) -> i32 { self.max_cost.0 + self.max_cost.1 * (l - 1) }
    /// Enchantment.isPrimaryItem: supported and (no primary items, or one of them).
    pub fn is_primary(&self, item: &str) -> bool { in_tag(self.supported, item) && self.primary.map_or(true, |t| in_tag(t, item)) }
}
/// The registry's enchantment of that name (Registries.ENCHANTMENT lookup).
pub fn ench(name: &str) -> Option<&'static EnchDef> { ENCHS.iter().find(|e| e.name == name) }
/// Enchantment.areCompatible: different, and neither in the other's exclusive set.
pub fn compatible(a: &EnchDef, b: &EnchDef) -> bool {
    a.name != b.name && !a.excl.map_or(false, |x| x.members().contains(&b.name)) && !b.excl.map_or(false, |x| x.members().contains(&a.name))
}
/// Membership of an item in the enchantable item tags (FOOT_ARMOR ... HEAD_ARMOR, SWORDS, AXES, PICKAXES, SHOVELS, HOES, SKULLS by name).
pub fn in_tag(t: Tag, it: &str) -> bool {
    const MAT: [&str; 7] = ["leather_", "chainmail_", "golden_", "iron_", "diamond_", "netherite_", "turtle_"];
    let armor_of = |suf: &str| it.ends_with(suf) && MAT.iter().any(|m| it.starts_with(m)) && !it.ends_with("horse_armor");
    let (foot, leg, chest, head) = (armor_of("_boots"), armor_of("_leggings"), armor_of("_chestplate"), armor_of("_helmet"));
    let armor = foot || leg || chest || head;
    const TOOL: [&str; 6] = ["wooden_", "stone_", "golden_", "iron_", "diamond_", "netherite_"];
    let tool = |suf: &str| it.ends_with(suf) && TOOL.iter().any(|m| it.starts_with(m));
    let (sword, axe, pick, shovel, hoe) = (tool("_sword"), tool("_axe"), tool("_pickaxe"), tool("_shovel"), tool("_hoe"));
    let skull = matches!(it, "player_head" | "creeper_head" | "zombie_head" | "skeleton_skull" | "wither_skeleton_skull" | "dragon_head" | "piglin_head");
    let durability = armor || sword || axe || pick || shovel || hoe || matches!(it, "elytra" | "shield" | "bow" | "crossbow" | "trident" | "flint_and_steel" | "shears" | "brush" | "fishing_rod" | "carrot_on_a_stick" | "warped_fungus_on_a_stick" | "mace");
    match t {
        Tag::Armor => armor, Tag::Foot => foot, Tag::Leg => leg, Tag::Chest => chest, Tag::Head => head,
        Tag::Equippable => armor || it == "elytra" || skull || it == "carved_pumpkin",
        Tag::SharpWeapon => sword || axe, Tag::Sword => sword, Tag::Weapon => sword || axe || it == "mace", Tag::FireAspect => sword || it == "mace",
        Tag::Mining => axe || pick || shovel || hoe || it == "shears", Tag::MiningLoot => axe || pick || shovel || hoe,
        Tag::Durability => durability, Tag::Bow => it == "bow", Tag::Crossbow => it == "crossbow", Tag::Fishing => it == "fishing_rod", Tag::Trident => it == "trident",
        Tag::Mace => it == "mace", Tag::Vanishing => durability || it == "compass" || it == "carved_pumpkin" || skull,
    }
}
/// Item.getEnchantmentValue: the tool tiers (wood 15, stone 5, iron 14, diamond 10, gold 22, netherite 15), the armour materials (leather 15,
/// chainmail 12, iron 9, gold 25, diamond 10, turtle 9, netherite 15), bows, crossbows, fishing rods, tridents and books 1, the mace 15.
pub fn enchantment_value(item: &str) -> i32 {
    if matches!(item, "bow" | "crossbow" | "fishing_rod" | "trident" | "book") { return 1; }
    if item == "mace" { return 15; }
    let Some((m, k)) = item.rsplit_once('_') else { return 0 };
    match k {
        "sword" | "axe" | "pickaxe" | "shovel" | "hoe" => match m { "wooden" => 15, "stone" => 5, "iron" => 14, "diamond" => 10, "golden" => 22, "netherite" => 15, _ => 0 },
        "helmet" | "chestplate" | "leggings" | "boots" => match m { "leather" => 15, "chainmail" => 12, "iron" => 9, "golden" => 25, "diamond" => 10, "turtle" => 9, "netherite" => 15, _ => 0 },
        _ => 0,
    }
}
/// EnchantmentTags.NON_TREASURE in its order (ON_TRADED_EQUIPMENT = #non_treasure).
pub const NON_TREASURE: [&str; 35] = ["protection", "fire_protection", "feather_falling", "blast_protection", "projectile_protection", "respiration", "aqua_affinity",
    "thorns", "depth_strider", "sharpness", "smite", "bane_of_arthropods", "knockback", "fire_aspect", "looting", "sweeping_edge", "efficiency", "silk_touch",
    "unbreaking", "fortune", "power", "punch", "flame", "infinity", "luck_of_the_sea", "lure", "loyalty", "impaling", "riptide", "channeling", "multishot",
    "quick_charge", "piercing", "density", "breach"];
/// EnchantmentTags.TREASURE (DOUBLE_TRADE_PRICE = #treasure).
pub const TREASURE: [&str; 7] = ["binding_curse", "vanishing_curse", "swift_sneak", "soul_speed", "frost_walker", "mending", "wind_burst"];
/// EnchantmentTags.TRADEABLE in its order: #non_treasure, then binding_curse, vanishing_curse, frost_walker, mending.
pub fn tradeable() -> Vec<&'static str> { NON_TREASURE.iter().copied().chain(["binding_curse", "vanishing_curse", "frost_walker", "mending"]).collect() }
/// EnchantmentHelper.getAvailableEnchantmentResults: each enchantment of the stream that is primary for the item (any, for a book) at the
/// highest level whose cost range holds `i`.
pub fn available(i: i32, item: &str, stream: &[&'static str]) -> Vec<(&'static EnchDef, i32)> {
    let book = item == "book";
    let mut out = vec![];
    for e in stream.iter().filter_map(|n| ench(n)) {
        if !(e.is_primary(item) || book) { continue; }
        for l in (1..=e.max).rev() { if i >= e.min_cost_at(l) && i <= e.max_cost_at(l) { out.push((e, l)); break; } }
    }
    out
}
/// WeightedRandom.getRandomItem: nextInt(total weight), then the first entry the draw falls in (no draw for a total of 0).
fn weighted(r: &mut JRandom, list: &[(&'static EnchDef, i32)]) -> Option<(&'static EnchDef, i32)> {
    let total: i32 = list.iter().map(|e| e.0.weight).sum();
    if total <= 0 { return None; }
    let mut j = r.next_int_b(total);
    for e in list { j -= e.0.weight; if j < 0 { return Some(*e); } }
    None
}
/// EnchantmentHelper.selectEnchantment: the level raised by 1 + nextInt(v / 4 + 1) twice and the +-15 % triangle (two floats), Math.round;
/// one weighted pick, then while nextInt(50) <= level: the incompatible ones filtered out, another pick, the level halved.
pub fn select_enchantment(r: &mut JRandom, item: &str, mut i: i32, stream: &[&'static str]) -> Vec<(&'static EnchDef, i32)> {
    let mut list = vec![];
    let j = enchantment_value(item);
    if j <= 0 { return list; }
    i += 1 + r.next_int_b(j / 4 + 1) + r.next_int_b(j / 4 + 1);
    let f = (r.next_float() + r.next_float() - 1.0) * 0.15;
    let x = i as f32 + i as f32 * f;
    i = ((x as f64 + 0.5).floor() as i64).clamp(1, i32::MAX as i64) as i32;
    let mut list2 = available(i, item, stream);
    if !list2.is_empty() {
        if let Some(e) = weighted(r, &list2) { list.push(e); }
        while r.next_int_b(50) <= i {
            if let Some(last) = list.last().copied() { list2.retain(|e| compatible(last.0, e.0)); }
            if list2.is_empty() { break; }
            if let Some(e) = weighted(r, &list2) { list.push(e); }
            i /= 2;
        }
    }
    list
}
/// EnchantmentHelper.enchantItem(random, stack, level, stream): the selected enchantments on the item (a book becomes an enchanted book).
pub fn enchant_item(r: &mut JRandom, item: &str, i: i32, stream: &[&'static str]) -> Item {
    let list = select_enchantment(r, item, i, stream);
    let mut it = Item::new(if item == "book" { "enchanted_book" } else { item }, 1);
    for (e, l) in list {
        let v = if it.id == "enchanted_book" { &mut it.c.stored } else { &mut it.c.ench };
        match v.iter_mut().find(|x| x.0 == e.name) { Some(x) => x.1 = x.1.max(l), None => v.push((e.name.to_string(), l)) }
    }
    it
}

// ---- the listings (VillagerTrades.ItemListing) ----
/// The potions TippedArrowForItemsAndEmeralds draws from: BuiltInRegistries.POTION in registry order, those with effects that
/// PotionBrewing.isBrewablePotion (every one but water, mundane, thick, awkward and luck).
pub const ARROW_POTIONS: [&str; 41] = ["night_vision", "long_night_vision", "invisibility", "long_invisibility", "leaping", "long_leaping", "strong_leaping",
    "fire_resistance", "long_fire_resistance", "swiftness", "long_swiftness", "strong_swiftness", "slowness", "long_slowness", "strong_slowness", "turtle_master",
    "long_turtle_master", "strong_turtle_master", "water_breathing", "long_water_breathing", "healing", "strong_healing", "harming", "strong_harming", "poison",
    "long_poison", "strong_poison", "regeneration", "long_regeneration", "strong_regeneration", "strength", "long_strength", "strong_strength", "weakness",
    "long_weakness", "slow_falling", "long_slow_falling", "wind_charged", "weaving", "oozing", "infested"];
/// DyeColor's textureDiffuseColor by id (DyeColor.byId).
pub const DYE_DIFFUSE: [i32; 16] = [16383998, 16351261, 13061821, 3847130, 16701501, 8439583, 15961002, 4673362, 10329495, 1481884, 8991416, 3949738, 8606770, 6192150, 11546150, 1908001];
/// DyedItemColor.applyDyes on an undyed stack: the channel averages scaled by the average brightest channel, alpha 0.
pub fn apply_dyes(dyes: &[usize]) -> i32 {
    let (mut i, mut j, mut k, mut l, m) = (0i32, 0i32, 0i32, 0i32, dyes.len() as i32);
    for &d in dyes {
        let p = DYE_DIFFUSE[d & 15] | 0xFF00_0000u32 as i32;
        let (q, r, s) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
        l += q.max(r.max(s)); i += q; j += r; k += s;
    }
    let (n, o, p) = (i / m, j / m, k / m);
    let f = l as f32 / m as f32;
    let g = n.max(o.max(p)) as f32;
    let (n, o, p) = ((n as f32 * f / g) as i32, (o as f32 * f / g) as i32, (p as f32 * f / g) as i32);
    (n << 16) | (o << 8) | p
}
/// VillagerTrades.ItemListing: the kinds of the default trades (TypeSpecificTrade is used by the experimental trades only).
#[derive(Clone, Copy, Debug)]
pub enum L {
    /// EmeraldForItems(item, count, maxUses, xp[, emeralds]): priceMultiplier 0.05.
    EmeraldForItems { item: &'static str, n: u32, max_uses: i32, xp: i32, emeralds: u32 },
    /// ItemsForEmeralds(item, emeraldCost, count, maxUses (12), xp[, priceMultiplier 0.05]).
    ItemsForEmeralds { item: &'static str, cost: u32, n: u32, max_uses: i32, xp: i32, pm: f32 },
    /// SuspiciousStewForEmerald(effect, duration, xp): one emerald, 12 uses, 0.05.
    SuspiciousStew { effect: &'static str, duration: i32, xp: i32 },
    /// ItemsAndEmeraldsToItems(from, fromCount, emeraldCost, to, toCount, maxUses, xp, priceMultiplier).
    ItemsAndEmeraldsToItems { from: &'static str, from_n: u32, emeralds: u32, to: &'static str, to_n: u32, max_uses: i32, xp: i32, pm: f32 },
    /// EnchantedItemForEmeralds(item, baseEmeraldCost, maxUses, xp[, priceMultiplier 0.05]).
    EnchantedItem { item: &'static str, base: i32, max_uses: i32, xp: i32, pm: f32 },
    /// EmeraldsForVillagerTypeItem(cost, maxUses, xp, map): the items by VillagerType in registry order.
    TypeItem { cost: u32, max_uses: i32, xp: i32, items: [&'static str; 7] },
    /// TippedArrowForItemsAndEmeralds(from, fromCount, to, toCount, emeraldCost, maxUses, xp).
    TippedArrow { from: &'static str, from_n: u32, to: &'static str, to_n: u32, emeralds: u32, max_uses: i32, xp: i32 },
    /// EnchantBookForEmeralds(xp[, minLevel, maxLevel], #tradeable).
    EnchantBook { xp: i32, min: i32, max: i32 },
    /// TreasureMapForEmeralds(cost, destination, displayName, decoration, maxUses, xp).
    TreasureMap { cost: u32, dest: &'static str, name: &'static str, deco: &'static str, max_uses: i32, xp: i32 },
    /// DyedArmorForEmeralds(item, value[, maxUses 12, xp 1]).
    DyedArmor { item: &'static str, value: u32, max_uses: i32, xp: i32 },
    /// TypeSpecificTrade: the listing of the villager's type, none for the others.
    TypeSpecific(&'static [(VType, &'static L)]),
}
impl L {
    /// ItemListing.getOffer(entity, random) with the villager's type and random; None where the Java returns null.
    pub fn get_offer(&self, ty: VType, r: &mut JRandom) -> Option<Offer> {
        Some(match *self {
            L::EmeraldForItems { item, n, max_uses, xp, emeralds } => Offer::new(Cost::new(item, n), None, Item::new("emerald", emeralds), max_uses, xp, 0.05),
            L::ItemsForEmeralds { item, cost, n, max_uses, xp, pm } => Offer::new(Cost::new("emerald", cost), None, Item::new(item, n), max_uses, xp, pm),
            L::SuspiciousStew { effect, duration, xp } => {
                let mut it = Item::new("suspicious_stew", 1);
                it.c.extra.push(("suspicious_stew_effects".into(), format!("[{{duration: {}, id: \"minecraft:{}\"}}]", duration, effect)));
                Offer::new(Cost::new("emerald", 1), None, it, 12, xp, 0.05)
            }
            L::ItemsAndEmeraldsToItems { from, from_n, emeralds, to, to_n, max_uses, xp, pm } => Offer::new(Cost::new("emerald", emeralds), Some(Cost::new(from, from_n)), Item::new(to, to_n), max_uses, xp, pm),
            L::EnchantedItem { item, base, max_uses, xp, pm } => {
                let i = 5 + r.next_int_b(15);
                let it = enchant_item(r, item, i, &NON_TREASURE);
                Offer::new(Cost::new("emerald", (base + i).min(64) as u32), None, it, max_uses, xp, pm)
            }
            L::TypeItem { cost, max_uses, xp, items } => Offer::new(Cost::new(items[ty as usize], cost), None, Item::new("emerald", 1), max_uses, xp, 0.05),
            L::TippedArrow { from, from_n, to, to_n, emeralds, max_uses, xp } => {
                let p = ARROW_POTIONS[r.next_int_b(ARROW_POTIONS.len() as i32) as usize];
                let mut it = Item::new(to, to_n);
                it.c.extra.push(("potion_contents".into(), format!("{{potion: \"minecraft:{}\"}}", p)));
                Offer::new(Cost::new("emerald", emeralds), Some(Cost::new(from, from_n)), it, max_uses, xp, 0.05)
            }
            L::EnchantBook { xp, min, max } => {
                let tr = tradeable();
                let e = ench(tr[r.next_int_b(tr.len() as i32) as usize])?;
                let (i, j) = (1.max(min), e.max.min(max));
                let k = mth_next_int(r, i, j);
                let mut book = Item::new("enchanted_book", 1);
                book.c.stored.push((e.name.to_string(), k));
                let mut l = 2 + r.next_int_b(5 + k * 10) + 3 * k;
                if TREASURE.contains(&e.name) { l *= 2; }
                if l > 64 { l = 64; }
                Offer::new(Cost::new("emerald", l as u32), Some(Cost::new("book", 1)), book, 12, xp, 0.2)
            }
            // ServerLevel.findNearestMapStructure finds no structure: the server generates none
            L::TreasureMap { .. } => return None,
            L::DyedArmor { item, value, max_uses, xp } => {
                let mut it = Item::new(item, 1);
                if matches!(item, "leather_helmet" | "leather_chestplate" | "leather_leggings" | "leather_boots" | "leather_horse_armor" | "wolf_armor") {
                    let mut dyes = vec![r.next_int_b(16) as usize];
                    if r.next_float() > 0.7 { dyes.push(r.next_int_b(16) as usize); }
                    if r.next_float() > 0.8 { dyes.push(r.next_int_b(16) as usize); }
                    it.c.extra.push(("dyed_color".into(), format!("{{rgb: {}}}", apply_dyes(&dyes))));
                }
                Offer::new(Cost::new("emerald", value), None, it, max_uses, xp, 0.2)
            }
            L::TypeSpecific(m) => return m.iter().find(|e| e.0 == ty).and_then(|e| e.1.get_offer(ty, r)),
        })
    }
}
/// AbstractVillager.addOffersFromItemListings: until `i` offers were added or the list is empty, a listing removed at nextInt(size) and its
/// offer added when it makes one.
pub fn add_offers_from_item_listings(offers: &mut Vec<Offer>, listings: &[L], i: usize, ty: VType, r: &mut JRandom) {
    let mut list: Vec<&L> = listings.iter().collect();
    let mut j = 0;
    while j < i && !list.is_empty() {
        let l = list.remove(r.next_int_b(list.len() as i32) as usize);
        if let Some(o) = l.get_offer(ty, r) { offers.push(o); j += 1; }
    }
}

/// The enchantments of Enchantments.bootstrap in registry order: supported items, primary items, weight, max level, min / max cost
/// (base, per level above 1) and the exclusive set.
pub const ENCHS: [EnchDef; 42] = [
    EnchDef { name: "protection", supported: Tag::Armor, primary: None, weight: 10, max: 4, min_cost: (1, 11), max_cost: (12, 11), excl: Some(Excl::Armor) },
    EnchDef { name: "fire_protection", supported: Tag::Armor, primary: None, weight: 5, max: 4, min_cost: (10, 8), max_cost: (18, 8), excl: Some(Excl::Armor) },
    EnchDef { name: "feather_falling", supported: Tag::Foot, primary: None, weight: 5, max: 4, min_cost: (5, 6), max_cost: (11, 6), excl: None },
    EnchDef { name: "blast_protection", supported: Tag::Armor, primary: None, weight: 2, max: 4, min_cost: (5, 8), max_cost: (13, 8), excl: Some(Excl::Armor) },
    EnchDef { name: "projectile_protection", supported: Tag::Armor, primary: None, weight: 5, max: 4, min_cost: (3, 6), max_cost: (9, 6), excl: Some(Excl::Armor) },
    EnchDef { name: "respiration", supported: Tag::Head, primary: None, weight: 2, max: 3, min_cost: (10, 10), max_cost: (40, 10), excl: None },
    EnchDef { name: "aqua_affinity", supported: Tag::Head, primary: None, weight: 2, max: 1, min_cost: (1, 0), max_cost: (41, 0), excl: None },
    EnchDef { name: "thorns", supported: Tag::Armor, primary: Some(Tag::Chest), weight: 1, max: 3, min_cost: (10, 20), max_cost: (60, 20), excl: None },
    EnchDef { name: "depth_strider", supported: Tag::Foot, primary: None, weight: 2, max: 3, min_cost: (10, 10), max_cost: (25, 10), excl: Some(Excl::Boots) },
    EnchDef { name: "frost_walker", supported: Tag::Foot, primary: None, weight: 2, max: 2, min_cost: (10, 10), max_cost: (25, 10), excl: Some(Excl::Boots) },
    EnchDef { name: "binding_curse", supported: Tag::Equippable, primary: None, weight: 1, max: 1, min_cost: (25, 0), max_cost: (50, 0), excl: None },
    EnchDef { name: "soul_speed", supported: Tag::Foot, primary: None, weight: 1, max: 3, min_cost: (10, 10), max_cost: (25, 10), excl: None },
    EnchDef { name: "swift_sneak", supported: Tag::Leg, primary: None, weight: 1, max: 3, min_cost: (25, 25), max_cost: (75, 25), excl: None },
    EnchDef { name: "sharpness", supported: Tag::SharpWeapon, primary: Some(Tag::Sword), weight: 10, max: 5, min_cost: (1, 11), max_cost: (21, 11), excl: Some(Excl::Damage) },
    EnchDef { name: "smite", supported: Tag::Weapon, primary: Some(Tag::Sword), weight: 5, max: 5, min_cost: (5, 8), max_cost: (25, 8), excl: Some(Excl::Damage) },
    EnchDef { name: "bane_of_arthropods", supported: Tag::Weapon, primary: Some(Tag::Sword), weight: 5, max: 5, min_cost: (5, 8), max_cost: (25, 8), excl: Some(Excl::Damage) },
    EnchDef { name: "knockback", supported: Tag::Sword, primary: None, weight: 5, max: 2, min_cost: (5, 20), max_cost: (55, 20), excl: None },
    EnchDef { name: "fire_aspect", supported: Tag::FireAspect, primary: Some(Tag::Sword), weight: 2, max: 2, min_cost: (10, 20), max_cost: (60, 20), excl: None },
    EnchDef { name: "looting", supported: Tag::Sword, primary: None, weight: 2, max: 3, min_cost: (15, 9), max_cost: (65, 9), excl: None },
    EnchDef { name: "sweeping_edge", supported: Tag::Sword, primary: None, weight: 2, max: 3, min_cost: (5, 9), max_cost: (20, 9), excl: None },
    EnchDef { name: "efficiency", supported: Tag::Mining, primary: None, weight: 10, max: 5, min_cost: (1, 10), max_cost: (51, 10), excl: None },
    EnchDef { name: "silk_touch", supported: Tag::MiningLoot, primary: None, weight: 1, max: 1, min_cost: (15, 0), max_cost: (65, 0), excl: Some(Excl::Mining) },
    EnchDef { name: "unbreaking", supported: Tag::Durability, primary: None, weight: 5, max: 3, min_cost: (5, 8), max_cost: (55, 8), excl: None },
    EnchDef { name: "fortune", supported: Tag::MiningLoot, primary: None, weight: 2, max: 3, min_cost: (15, 9), max_cost: (65, 9), excl: Some(Excl::Mining) },
    EnchDef { name: "power", supported: Tag::Bow, primary: None, weight: 10, max: 5, min_cost: (1, 10), max_cost: (16, 10), excl: None },
    EnchDef { name: "punch", supported: Tag::Bow, primary: None, weight: 2, max: 2, min_cost: (12, 20), max_cost: (37, 20), excl: None },
    EnchDef { name: "flame", supported: Tag::Bow, primary: None, weight: 2, max: 1, min_cost: (20, 0), max_cost: (50, 0), excl: None },
    EnchDef { name: "infinity", supported: Tag::Bow, primary: None, weight: 1, max: 1, min_cost: (20, 0), max_cost: (50, 0), excl: Some(Excl::Bow) },
    EnchDef { name: "luck_of_the_sea", supported: Tag::Fishing, primary: None, weight: 2, max: 3, min_cost: (15, 9), max_cost: (65, 9), excl: None },
    EnchDef { name: "lure", supported: Tag::Fishing, primary: None, weight: 2, max: 3, min_cost: (15, 9), max_cost: (65, 9), excl: None },
    EnchDef { name: "loyalty", supported: Tag::Trident, primary: None, weight: 5, max: 3, min_cost: (12, 7), max_cost: (50, 0), excl: None },
    EnchDef { name: "impaling", supported: Tag::Trident, primary: None, weight: 2, max: 5, min_cost: (1, 8), max_cost: (21, 8), excl: Some(Excl::Damage) },
    EnchDef { name: "riptide", supported: Tag::Trident, primary: None, weight: 2, max: 3, min_cost: (17, 7), max_cost: (50, 0), excl: Some(Excl::Riptide) },
    EnchDef { name: "channeling", supported: Tag::Trident, primary: None, weight: 1, max: 1, min_cost: (25, 0), max_cost: (50, 0), excl: None },
    EnchDef { name: "multishot", supported: Tag::Crossbow, primary: None, weight: 2, max: 1, min_cost: (20, 0), max_cost: (50, 0), excl: Some(Excl::Crossbow) },
    EnchDef { name: "quick_charge", supported: Tag::Crossbow, primary: None, weight: 5, max: 3, min_cost: (12, 20), max_cost: (50, 0), excl: None },
    EnchDef { name: "piercing", supported: Tag::Crossbow, primary: None, weight: 10, max: 4, min_cost: (1, 10), max_cost: (50, 0), excl: Some(Excl::Crossbow) },
    EnchDef { name: "density", supported: Tag::Mace, primary: None, weight: 5, max: 5, min_cost: (5, 8), max_cost: (25, 8), excl: Some(Excl::Damage) },
    EnchDef { name: "breach", supported: Tag::Mace, primary: None, weight: 2, max: 4, min_cost: (15, 9), max_cost: (65, 9), excl: Some(Excl::Damage) },
    EnchDef { name: "wind_burst", supported: Tag::Mace, primary: None, weight: 2, max: 3, min_cost: (15, 9), max_cost: (65, 9), excl: None },
    EnchDef { name: "mending", supported: Tag::Durability, primary: None, weight: 2, max: 1, min_cost: (25, 25), max_cost: (75, 25), excl: None },
    EnchDef { name: "vanishing_curse", supported: Tag::Vanishing, primary: None, weight: 1, max: 1, min_cost: (25, 0), max_cost: (50, 0), excl: None },
];

// ---- generated from VillagerTrades.TRADES (1.21.1, the default trades): every profession's listings by level, in the Java's order ----
const FARMER_1: &[L] = &[
    L::EmeraldForItems { item: "wheat", n: 20, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "potato", n: 26, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "carrot", n: 22, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "beetroot", n: 15, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "bread", cost: 1, n: 6, max_uses: 16, xp: 1, pm: 0.05 },
];
const FARMER_2: &[L] = &[
    L::EmeraldForItems { item: "pumpkin", n: 6, max_uses: 12, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "pumpkin_pie", cost: 1, n: 4, max_uses: 12, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "apple", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
];
const FARMER_3: &[L] = &[
    L::ItemsForEmeralds { item: "cookie", cost: 3, n: 18, max_uses: 12, xp: 10, pm: 0.05 },
    L::EmeraldForItems { item: "melon", n: 4, max_uses: 12, xp: 20, emeralds: 1 },
];
const FARMER_4: &[L] = &[
    L::ItemsForEmeralds { item: "cake", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::SuspiciousStew { effect: "night_vision", duration: 100, xp: 15 },
    L::SuspiciousStew { effect: "jump_boost", duration: 160, xp: 15 },
    L::SuspiciousStew { effect: "weakness", duration: 140, xp: 15 },
    L::SuspiciousStew { effect: "blindness", duration: 120, xp: 15 },
    L::SuspiciousStew { effect: "poison", duration: 280, xp: 15 },
    L::SuspiciousStew { effect: "saturation", duration: 7, xp: 15 },
];
const FARMER_5: &[L] = &[
    L::ItemsForEmeralds { item: "golden_carrot", cost: 3, n: 3, max_uses: 12, xp: 30, pm: 0.05 },
    L::ItemsForEmeralds { item: "glistering_melon_slice", cost: 4, n: 3, max_uses: 12, xp: 30, pm: 0.05 },
];
const FISHERMAN_1: &[L] = &[
    L::EmeraldForItems { item: "string", n: 20, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "coal", n: 10, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsAndEmeraldsToItems { from: "cod", from_n: 6, emeralds: 1, to: "cooked_cod", to_n: 6, max_uses: 16, xp: 1, pm: 0.05 },
    L::ItemsForEmeralds { item: "cod_bucket", cost: 3, n: 1, max_uses: 16, xp: 1, pm: 0.05 },
];
const FISHERMAN_2: &[L] = &[
    L::EmeraldForItems { item: "cod", n: 15, max_uses: 16, xp: 10, emeralds: 1 },
    L::ItemsAndEmeraldsToItems { from: "salmon", from_n: 6, emeralds: 1, to: "cooked_salmon", to_n: 6, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "campfire", cost: 2, n: 1, max_uses: 12, xp: 5, pm: 0.05 },
];
const FISHERMAN_3: &[L] = &[
    L::EmeraldForItems { item: "salmon", n: 13, max_uses: 16, xp: 20, emeralds: 1 },
    L::EnchantedItem { item: "fishing_rod", base: 3, max_uses: 3, xp: 10, pm: 0.2 },
];
const FISHERMAN_4: &[L] = &[
    L::EmeraldForItems { item: "tropical_fish", n: 6, max_uses: 12, xp: 30, emeralds: 1 },
];
const FISHERMAN_5: &[L] = &[
    L::EmeraldForItems { item: "pufferfish", n: 4, max_uses: 12, xp: 30, emeralds: 1 },
    L::TypeItem { cost: 1, max_uses: 12, xp: 30, items: ["jungle_boat", "jungle_boat", "oak_boat", "acacia_boat", "spruce_boat", "dark_oak_boat", "spruce_boat"] },
];
const SHEPHERD_1: &[L] = &[
    L::EmeraldForItems { item: "white_wool", n: 18, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "brown_wool", n: 18, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "black_wool", n: 18, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "gray_wool", n: 18, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "shears", cost: 2, n: 1, max_uses: 12, xp: 1, pm: 0.05 },
];
const SHEPHERD_2: &[L] = &[
    L::EmeraldForItems { item: "white_dye", n: 12, max_uses: 16, xp: 10, emeralds: 1 },
    L::EmeraldForItems { item: "gray_dye", n: 12, max_uses: 16, xp: 10, emeralds: 1 },
    L::EmeraldForItems { item: "black_dye", n: 12, max_uses: 16, xp: 10, emeralds: 1 },
    L::EmeraldForItems { item: "light_blue_dye", n: 12, max_uses: 16, xp: 10, emeralds: 1 },
    L::EmeraldForItems { item: "lime_dye", n: 12, max_uses: 16, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "white_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "orange_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_wool", cost: 1, n: 1, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "white_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "orange_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_carpet", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
];
const SHEPHERD_3: &[L] = &[
    L::EmeraldForItems { item: "yellow_dye", n: 12, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "light_gray_dye", n: 12, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "orange_dye", n: 12, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "red_dye", n: 12, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "pink_dye", n: 12, max_uses: 16, xp: 20, emeralds: 1 },
    L::ItemsForEmeralds { item: "white_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "orange_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_bed", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
];
const SHEPHERD_4: &[L] = &[
    L::EmeraldForItems { item: "brown_dye", n: 12, max_uses: 16, xp: 30, emeralds: 1 },
    L::EmeraldForItems { item: "purple_dye", n: 12, max_uses: 16, xp: 30, emeralds: 1 },
    L::EmeraldForItems { item: "blue_dye", n: 12, max_uses: 16, xp: 30, emeralds: 1 },
    L::EmeraldForItems { item: "green_dye", n: 12, max_uses: 16, xp: 30, emeralds: 1 },
    L::EmeraldForItems { item: "magenta_dye", n: 12, max_uses: 16, xp: 30, emeralds: 1 },
    L::EmeraldForItems { item: "cyan_dye", n: 12, max_uses: 16, xp: 30, emeralds: 1 },
    L::ItemsForEmeralds { item: "white_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "orange_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
];
const SHEPHERD_5: &[L] = &[
    L::ItemsForEmeralds { item: "painting", cost: 2, n: 3, max_uses: 12, xp: 30, pm: 0.05 },
];
const FLETCHER_1: &[L] = &[
    L::EmeraldForItems { item: "stick", n: 32, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "arrow", cost: 1, n: 16, max_uses: 12, xp: 1, pm: 0.05 },
    L::ItemsAndEmeraldsToItems { from: "gravel", from_n: 10, emeralds: 1, to: "flint", to_n: 10, max_uses: 12, xp: 1, pm: 0.05 },
];
const FLETCHER_2: &[L] = &[
    L::EmeraldForItems { item: "flint", n: 26, max_uses: 12, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "bow", cost: 2, n: 1, max_uses: 12, xp: 5, pm: 0.05 },
];
const FLETCHER_3: &[L] = &[
    L::EmeraldForItems { item: "string", n: 14, max_uses: 16, xp: 20, emeralds: 1 },
    L::ItemsForEmeralds { item: "crossbow", cost: 3, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
];
const FLETCHER_4: &[L] = &[
    L::EmeraldForItems { item: "feather", n: 24, max_uses: 16, xp: 30, emeralds: 1 },
    L::EnchantedItem { item: "bow", base: 2, max_uses: 3, xp: 15, pm: 0.05 },
];
const FLETCHER_5: &[L] = &[
    L::EmeraldForItems { item: "tripwire_hook", n: 8, max_uses: 12, xp: 30, emeralds: 1 },
    L::EnchantedItem { item: "crossbow", base: 3, max_uses: 3, xp: 15, pm: 0.05 },
    L::TippedArrow { from: "arrow", from_n: 5, to: "tipped_arrow", to_n: 5, emeralds: 2, max_uses: 12, xp: 30 },
];
const LIBRARIAN_1: &[L] = &[
    L::EmeraldForItems { item: "paper", n: 24, max_uses: 16, xp: 2, emeralds: 1 },
    L::EnchantBook { xp: 1, min: 0, max: i32::MAX },
    L::ItemsForEmeralds { item: "bookshelf", cost: 9, n: 1, max_uses: 12, xp: 1, pm: 0.05 },
];
const LIBRARIAN_2: &[L] = &[
    L::EmeraldForItems { item: "book", n: 4, max_uses: 12, xp: 10, emeralds: 1 },
    L::EnchantBook { xp: 5, min: 0, max: i32::MAX },
    L::ItemsForEmeralds { item: "lantern", cost: 1, n: 1, max_uses: 12, xp: 5, pm: 0.05 },
];
const LIBRARIAN_3: &[L] = &[
    L::EmeraldForItems { item: "ink_sac", n: 5, max_uses: 12, xp: 20, emeralds: 1 },
    L::EnchantBook { xp: 10, min: 0, max: i32::MAX },
    L::ItemsForEmeralds { item: "glass", cost: 1, n: 4, max_uses: 12, xp: 10, pm: 0.05 },
];
const LIBRARIAN_4: &[L] = &[
    L::EmeraldForItems { item: "writable_book", n: 2, max_uses: 12, xp: 30, emeralds: 1 },
    L::EnchantBook { xp: 15, min: 0, max: i32::MAX },
    L::ItemsForEmeralds { item: "clock", cost: 5, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "compass", cost: 4, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
];
const LIBRARIAN_5: &[L] = &[
    L::ItemsForEmeralds { item: "name_tag", cost: 20, n: 1, max_uses: 12, xp: 30, pm: 0.05 },
];
const CARTOGRAPHER_1: &[L] = &[
    L::EmeraldForItems { item: "paper", n: 24, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "map", cost: 7, n: 1, max_uses: 12, xp: 1, pm: 0.05 },
];
const CARTOGRAPHER_2: &[L] = &[
    L::EmeraldForItems { item: "glass_pane", n: 11, max_uses: 16, xp: 10, emeralds: 1 },
    L::TreasureMap { cost: 13, dest: "on_ocean_explorer_maps", name: "filled_map.monument", deco: "ocean_monument", max_uses: 12, xp: 5 },
];
const CARTOGRAPHER_3: &[L] = &[
    L::EmeraldForItems { item: "compass", n: 1, max_uses: 12, xp: 20, emeralds: 1 },
    L::TreasureMap { cost: 14, dest: "on_woodland_explorer_maps", name: "filled_map.mansion", deco: "woodland_mansion", max_uses: 12, xp: 10 },
    L::TreasureMap { cost: 12, dest: "on_trial_chambers_maps", name: "filled_map.trial_chambers", deco: "trial_chambers", max_uses: 12, xp: 10 },
];
const CARTOGRAPHER_4: &[L] = &[
    L::ItemsForEmeralds { item: "item_frame", cost: 7, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "white_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "orange_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_banner", cost: 3, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
];
const CARTOGRAPHER_5: &[L] = &[
    L::ItemsForEmeralds { item: "globe_banner_pattern", cost: 8, n: 1, max_uses: 12, xp: 30, pm: 0.05 },
];
const CLERIC_1: &[L] = &[
    L::EmeraldForItems { item: "rotten_flesh", n: 32, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "redstone", cost: 1, n: 2, max_uses: 12, xp: 1, pm: 0.05 },
];
const CLERIC_2: &[L] = &[
    L::EmeraldForItems { item: "gold_ingot", n: 3, max_uses: 12, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "lapis_lazuli", cost: 1, n: 1, max_uses: 12, xp: 5, pm: 0.05 },
];
const CLERIC_3: &[L] = &[
    L::EmeraldForItems { item: "rabbit_foot", n: 2, max_uses: 12, xp: 20, emeralds: 1 },
    L::ItemsForEmeralds { item: "glowstone", cost: 4, n: 1, max_uses: 12, xp: 10, pm: 0.05 },
];
const CLERIC_4: &[L] = &[
    L::EmeraldForItems { item: "turtle_scute", n: 4, max_uses: 12, xp: 30, emeralds: 1 },
    L::EmeraldForItems { item: "glass_bottle", n: 9, max_uses: 12, xp: 30, emeralds: 1 },
    L::ItemsForEmeralds { item: "ender_pearl", cost: 5, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
];
const CLERIC_5: &[L] = &[
    L::EmeraldForItems { item: "nether_wart", n: 22, max_uses: 12, xp: 30, emeralds: 1 },
    L::ItemsForEmeralds { item: "experience_bottle", cost: 3, n: 1, max_uses: 12, xp: 30, pm: 0.05 },
];
const ARMORER_1: &[L] = &[
    L::EmeraldForItems { item: "coal", n: 15, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "iron_leggings", cost: 7, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::ItemsForEmeralds { item: "iron_boots", cost: 4, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::ItemsForEmeralds { item: "iron_helmet", cost: 5, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::ItemsForEmeralds { item: "iron_chestplate", cost: 9, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
];
const ARMORER_2: &[L] = &[
    L::EmeraldForItems { item: "iron_ingot", n: 4, max_uses: 12, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "bell", cost: 36, n: 1, max_uses: 12, xp: 5, pm: 0.2 },
    L::ItemsForEmeralds { item: "chainmail_boots", cost: 1, n: 1, max_uses: 12, xp: 5, pm: 0.2 },
    L::ItemsForEmeralds { item: "chainmail_leggings", cost: 3, n: 1, max_uses: 12, xp: 5, pm: 0.2 },
];
const ARMORER_3: &[L] = &[
    L::EmeraldForItems { item: "lava_bucket", n: 1, max_uses: 12, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "diamond", n: 1, max_uses: 12, xp: 20, emeralds: 1 },
    L::ItemsForEmeralds { item: "chainmail_helmet", cost: 1, n: 1, max_uses: 12, xp: 10, pm: 0.2 },
    L::ItemsForEmeralds { item: "chainmail_chestplate", cost: 4, n: 1, max_uses: 12, xp: 10, pm: 0.2 },
    L::ItemsForEmeralds { item: "shield", cost: 5, n: 1, max_uses: 12, xp: 10, pm: 0.2 },
];
const ARMORER_4: &[L] = &[
    L::EnchantedItem { item: "diamond_leggings", base: 14, max_uses: 3, xp: 15, pm: 0.2 },
    L::EnchantedItem { item: "diamond_boots", base: 8, max_uses: 3, xp: 15, pm: 0.2 },
];
const ARMORER_5: &[L] = &[
    L::EnchantedItem { item: "diamond_helmet", base: 8, max_uses: 3, xp: 30, pm: 0.2 },
    L::EnchantedItem { item: "diamond_chestplate", base: 16, max_uses: 3, xp: 30, pm: 0.2 },
];
const WEAPONSMITH_1: &[L] = &[
    L::EmeraldForItems { item: "coal", n: 15, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "iron_axe", cost: 3, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::EnchantedItem { item: "iron_sword", base: 2, max_uses: 3, xp: 1, pm: 0.05 },
];
const WEAPONSMITH_2: &[L] = &[
    L::EmeraldForItems { item: "iron_ingot", n: 4, max_uses: 12, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "bell", cost: 36, n: 1, max_uses: 12, xp: 5, pm: 0.2 },
];
const WEAPONSMITH_3: &[L] = &[
    L::EmeraldForItems { item: "flint", n: 24, max_uses: 12, xp: 20, emeralds: 1 },
];
const WEAPONSMITH_4: &[L] = &[
    L::EmeraldForItems { item: "diamond", n: 1, max_uses: 12, xp: 30, emeralds: 1 },
    L::EnchantedItem { item: "diamond_axe", base: 12, max_uses: 3, xp: 15, pm: 0.2 },
];
const WEAPONSMITH_5: &[L] = &[
    L::EnchantedItem { item: "diamond_sword", base: 8, max_uses: 3, xp: 30, pm: 0.2 },
];
const TOOLSMITH_1: &[L] = &[
    L::EmeraldForItems { item: "coal", n: 15, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "stone_axe", cost: 1, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::ItemsForEmeralds { item: "stone_shovel", cost: 1, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::ItemsForEmeralds { item: "stone_pickaxe", cost: 1, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
    L::ItemsForEmeralds { item: "stone_hoe", cost: 1, n: 1, max_uses: 12, xp: 1, pm: 0.2 },
];
const TOOLSMITH_2: &[L] = &[
    L::EmeraldForItems { item: "iron_ingot", n: 4, max_uses: 12, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "bell", cost: 36, n: 1, max_uses: 12, xp: 5, pm: 0.2 },
];
const TOOLSMITH_3: &[L] = &[
    L::EmeraldForItems { item: "flint", n: 30, max_uses: 12, xp: 20, emeralds: 1 },
    L::EnchantedItem { item: "iron_axe", base: 1, max_uses: 3, xp: 10, pm: 0.2 },
    L::EnchantedItem { item: "iron_shovel", base: 2, max_uses: 3, xp: 10, pm: 0.2 },
    L::EnchantedItem { item: "iron_pickaxe", base: 3, max_uses: 3, xp: 10, pm: 0.2 },
    L::ItemsForEmeralds { item: "diamond_hoe", cost: 4, n: 1, max_uses: 3, xp: 10, pm: 0.2 },
];
const TOOLSMITH_4: &[L] = &[
    L::EmeraldForItems { item: "diamond", n: 1, max_uses: 12, xp: 30, emeralds: 1 },
    L::EnchantedItem { item: "diamond_axe", base: 12, max_uses: 3, xp: 15, pm: 0.2 },
    L::EnchantedItem { item: "diamond_shovel", base: 5, max_uses: 3, xp: 15, pm: 0.2 },
];
const TOOLSMITH_5: &[L] = &[
    L::EnchantedItem { item: "diamond_pickaxe", base: 13, max_uses: 3, xp: 30, pm: 0.2 },
];
const BUTCHER_1: &[L] = &[
    L::EmeraldForItems { item: "chicken", n: 14, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "porkchop", n: 7, max_uses: 16, xp: 2, emeralds: 1 },
    L::EmeraldForItems { item: "rabbit", n: 4, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "rabbit_stew", cost: 1, n: 1, max_uses: 12, xp: 1, pm: 0.05 },
];
const BUTCHER_2: &[L] = &[
    L::EmeraldForItems { item: "coal", n: 15, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "cooked_porkchop", cost: 1, n: 5, max_uses: 16, xp: 5, pm: 0.05 },
    L::ItemsForEmeralds { item: "cooked_chicken", cost: 1, n: 8, max_uses: 16, xp: 5, pm: 0.05 },
];
const BUTCHER_3: &[L] = &[
    L::EmeraldForItems { item: "mutton", n: 7, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "beef", n: 10, max_uses: 16, xp: 20, emeralds: 1 },
];
const BUTCHER_4: &[L] = &[
    L::EmeraldForItems { item: "dried_kelp_block", n: 10, max_uses: 12, xp: 30, emeralds: 1 },
];
const BUTCHER_5: &[L] = &[
    L::EmeraldForItems { item: "sweet_berries", n: 10, max_uses: 12, xp: 30, emeralds: 1 },
];
const LEATHERWORKER_1: &[L] = &[
    L::EmeraldForItems { item: "leather", n: 6, max_uses: 16, xp: 2, emeralds: 1 },
    L::DyedArmor { item: "leather_leggings", value: 3, max_uses: 12, xp: 1 },
    L::DyedArmor { item: "leather_chestplate", value: 7, max_uses: 12, xp: 1 },
];
const LEATHERWORKER_2: &[L] = &[
    L::EmeraldForItems { item: "flint", n: 26, max_uses: 12, xp: 10, emeralds: 1 },
    L::DyedArmor { item: "leather_helmet", value: 5, max_uses: 12, xp: 5 },
    L::DyedArmor { item: "leather_boots", value: 4, max_uses: 12, xp: 5 },
];
const LEATHERWORKER_3: &[L] = &[
    L::EmeraldForItems { item: "rabbit_hide", n: 9, max_uses: 12, xp: 20, emeralds: 1 },
    L::DyedArmor { item: "leather_chestplate", value: 7, max_uses: 12, xp: 1 },
];
const LEATHERWORKER_4: &[L] = &[
    L::EmeraldForItems { item: "turtle_scute", n: 4, max_uses: 12, xp: 30, emeralds: 1 },
    L::DyedArmor { item: "leather_horse_armor", value: 6, max_uses: 12, xp: 15 },
];
const LEATHERWORKER_5: &[L] = &[
    L::ItemsForEmeralds { item: "saddle", cost: 6, n: 1, max_uses: 12, xp: 30, pm: 0.2 },
    L::DyedArmor { item: "leather_helmet", value: 5, max_uses: 12, xp: 30 },
];
const MASON_1: &[L] = &[
    L::EmeraldForItems { item: "clay_ball", n: 10, max_uses: 16, xp: 2, emeralds: 1 },
    L::ItemsForEmeralds { item: "brick", cost: 1, n: 10, max_uses: 16, xp: 1, pm: 0.05 },
];
const MASON_2: &[L] = &[
    L::EmeraldForItems { item: "stone", n: 20, max_uses: 16, xp: 10, emeralds: 1 },
    L::ItemsForEmeralds { item: "chiseled_stone_bricks", cost: 1, n: 4, max_uses: 16, xp: 5, pm: 0.05 },
];
const MASON_3: &[L] = &[
    L::EmeraldForItems { item: "granite", n: 16, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "andesite", n: 16, max_uses: 16, xp: 20, emeralds: 1 },
    L::EmeraldForItems { item: "diorite", n: 16, max_uses: 16, xp: 20, emeralds: 1 },
    L::ItemsForEmeralds { item: "dripstone_block", cost: 1, n: 4, max_uses: 16, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "polished_andesite", cost: 1, n: 4, max_uses: 16, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "polished_diorite", cost: 1, n: 4, max_uses: 16, xp: 10, pm: 0.05 },
    L::ItemsForEmeralds { item: "polished_granite", cost: 1, n: 4, max_uses: 16, xp: 10, pm: 0.05 },
];
const MASON_4: &[L] = &[
    L::EmeraldForItems { item: "quartz", n: 12, max_uses: 12, xp: 30, emeralds: 1 },
    L::ItemsForEmeralds { item: "orange_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "white_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "orange_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "white_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "blue_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_blue_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "gray_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "light_gray_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "black_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "red_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "pink_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "magenta_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "lime_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "green_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "cyan_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "purple_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "yellow_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
    L::ItemsForEmeralds { item: "brown_glazed_terracotta", cost: 1, n: 1, max_uses: 12, xp: 15, pm: 0.05 },
];
const MASON_5: &[L] = &[
    L::ItemsForEmeralds { item: "quartz_pillar", cost: 1, n: 1, max_uses: 12, xp: 30, pm: 0.05 },
    L::ItemsForEmeralds { item: "quartz_block", cost: 1, n: 1, max_uses: 12, xp: 30, pm: 0.05 },
];
/// VillagerTrades.TRADES.get(profession).get(level) (None: no map for the profession, or no array for the level).
pub fn listings(p: Prof, level: i32) -> Option<&'static [L]> {
    Some(match (p, level) {
        (Prof::Farmer, 1) => FARMER_1,
        (Prof::Farmer, 2) => FARMER_2,
        (Prof::Farmer, 3) => FARMER_3,
        (Prof::Farmer, 4) => FARMER_4,
        (Prof::Farmer, 5) => FARMER_5,
        (Prof::Fisherman, 1) => FISHERMAN_1,
        (Prof::Fisherman, 2) => FISHERMAN_2,
        (Prof::Fisherman, 3) => FISHERMAN_3,
        (Prof::Fisherman, 4) => FISHERMAN_4,
        (Prof::Fisherman, 5) => FISHERMAN_5,
        (Prof::Shepherd, 1) => SHEPHERD_1,
        (Prof::Shepherd, 2) => SHEPHERD_2,
        (Prof::Shepherd, 3) => SHEPHERD_3,
        (Prof::Shepherd, 4) => SHEPHERD_4,
        (Prof::Shepherd, 5) => SHEPHERD_5,
        (Prof::Fletcher, 1) => FLETCHER_1,
        (Prof::Fletcher, 2) => FLETCHER_2,
        (Prof::Fletcher, 3) => FLETCHER_3,
        (Prof::Fletcher, 4) => FLETCHER_4,
        (Prof::Fletcher, 5) => FLETCHER_5,
        (Prof::Librarian, 1) => LIBRARIAN_1,
        (Prof::Librarian, 2) => LIBRARIAN_2,
        (Prof::Librarian, 3) => LIBRARIAN_3,
        (Prof::Librarian, 4) => LIBRARIAN_4,
        (Prof::Librarian, 5) => LIBRARIAN_5,
        (Prof::Cartographer, 1) => CARTOGRAPHER_1,
        (Prof::Cartographer, 2) => CARTOGRAPHER_2,
        (Prof::Cartographer, 3) => CARTOGRAPHER_3,
        (Prof::Cartographer, 4) => CARTOGRAPHER_4,
        (Prof::Cartographer, 5) => CARTOGRAPHER_5,
        (Prof::Cleric, 1) => CLERIC_1,
        (Prof::Cleric, 2) => CLERIC_2,
        (Prof::Cleric, 3) => CLERIC_3,
        (Prof::Cleric, 4) => CLERIC_4,
        (Prof::Cleric, 5) => CLERIC_5,
        (Prof::Armorer, 1) => ARMORER_1,
        (Prof::Armorer, 2) => ARMORER_2,
        (Prof::Armorer, 3) => ARMORER_3,
        (Prof::Armorer, 4) => ARMORER_4,
        (Prof::Armorer, 5) => ARMORER_5,
        (Prof::Weaponsmith, 1) => WEAPONSMITH_1,
        (Prof::Weaponsmith, 2) => WEAPONSMITH_2,
        (Prof::Weaponsmith, 3) => WEAPONSMITH_3,
        (Prof::Weaponsmith, 4) => WEAPONSMITH_4,
        (Prof::Weaponsmith, 5) => WEAPONSMITH_5,
        (Prof::Toolsmith, 1) => TOOLSMITH_1,
        (Prof::Toolsmith, 2) => TOOLSMITH_2,
        (Prof::Toolsmith, 3) => TOOLSMITH_3,
        (Prof::Toolsmith, 4) => TOOLSMITH_4,
        (Prof::Toolsmith, 5) => TOOLSMITH_5,
        (Prof::Butcher, 1) => BUTCHER_1,
        (Prof::Butcher, 2) => BUTCHER_2,
        (Prof::Butcher, 3) => BUTCHER_3,
        (Prof::Butcher, 4) => BUTCHER_4,
        (Prof::Butcher, 5) => BUTCHER_5,
        (Prof::Leatherworker, 1) => LEATHERWORKER_1,
        (Prof::Leatherworker, 2) => LEATHERWORKER_2,
        (Prof::Leatherworker, 3) => LEATHERWORKER_3,
        (Prof::Leatherworker, 4) => LEATHERWORKER_4,
        (Prof::Leatherworker, 5) => LEATHERWORKER_5,
        (Prof::Mason, 1) => MASON_1,
        (Prof::Mason, 2) => MASON_2,
        (Prof::Mason, 3) => MASON_3,
        (Prof::Mason, 4) => MASON_4,
        (Prof::Mason, 5) => MASON_5,
        _ => return None,
    })
}

// ---- the villager's side (AbstractVillager / Villager) ----
/// AbstractVillager.getOffers: made (and filled by Villager.updateTrades) the first time they are asked for.
pub fn get_offers(m: &mut Mob) -> Option<&mut Vec<Offer>> {
    if m.vil.as_ref()?.offers.is_none() {
        if let Some(v) = m.vil.as_mut() { v.offers = Some(vec![]); }
        update_trades(m);
    }
    m.vil.as_mut()?.offers.as_mut()
}
/// Villager.updateTrades: the profession's listings at the villager's level (VillagerTrades.TRADES; the TRADE_REBALANCE feature is off),
/// two of them added (getOffers first: a villager without offers yet makes them, an updateTrades of its own, before these two).
pub fn update_trades(m: &mut Mob) {
    let Some((prof, level, ty)) = m.vil.as_ref().map(|v| (v.prof, v.level, v.ty)) else { return };
    let Some(ls) = listings(prof, level) else { return };
    if m.vil.as_ref().map_or(true, |v| v.offers.is_none()) { get_offers(m); }
    let Mob { vil, rng, .. } = m;
    let Some(v) = vil.as_mut() else { return };
    add_offers_from_item_listings(v.offers.get_or_insert_with(Vec::new), ls, 2, ty, rng);
}
/// Villager.resetSpecialPrices (getOffers: the offers are made if they were never asked for).
pub fn reset_special_prices(m: &mut Mob) { if let Some(o) = get_offers(m) { for x in o.iter_mut() { x.special = 0; } } }
/// Villager.setTradingPlayer(null): a villager that was trading stops (stopTrading: resetSpecialPrices).
pub fn set_trading_none(m: &mut Mob) {
    let was = m.vil.as_ref().map_or(false, |v| v.trading.is_some());
    if let Some(v) = m.vil.as_mut() { v.trading = None; }
    if was { reset_special_prices(m); }
}
/// Villager.stopTrading: the trading player cleared and the special prices reset.
pub fn stop_trading(m: &mut Mob) { if let Some(v) = m.vil.as_mut() { v.trading = None; } reset_special_prices(m); }
/// Villager.shouldIncreaseLevel.
pub fn should_increase_level(v: &super::Vil) -> bool { can_level_up(v.level) && v.xp >= max_xp_per_level(v.level) }
/// Villager.increaseMerchantCareer: the next level (the profession unchanged: the offers stay), and updateTrades adds the new level's two.
pub fn increase_merchant_career(m: &mut Mob) {
    if let Some(v) = m.vil.as_mut() { v.level += 1; }
    m.dirty.own = true;
    update_trades(m);
}
/// AbstractVillager.notifyTrade + Villager.rewardTradeXp: the offer's uses, ambientSoundTime = -80, the orb's 3 + nextInt(4) (+ 5 on a
/// level-up; the orb itself: mob/xp.rs), the villager's xp, lastTradedPlayer, and the 40-tick increaseMerchantCareer timer when the xp
/// reached the level's threshold.
pub fn notify_trade(m: &mut Mob, k: usize) {
    let Some(o) = get_offers(m).and_then(|o| o.get_mut(k)) else { return };
    o.uses += 1;
    let xp = o.xp;
    m.ambient = -80;
    let mut _orb = 3 + m.rng.next_int_b(4);
    let Some(v) = m.vil.as_mut() else { return };
    v.xp += xp;
    v.last_traded = v.trading;
    if should_increase_level(v) { v.merchant_timer = 40; v.level_up = true; _orb += 5; }
    // Villager.rewardTradeXp: the orb when the offer rewards experience (added to the level by mob/xp.rs)
    if get_offers(m).and_then(|o| o.get(k)).map_or(false, |o| o.reward_exp) { if let Some(v) = m.vil.as_mut() { v.orbs.push(_orb); } }
}
/// AbstractVillager.notifyTradeUpdated: the VILLAGER_YES / VILLAGER_NO sound (its pitch's two draws) when ambientSoundTime > -80 + 20.
pub fn notify_trade_updated(m: &mut Mob) { if m.ambient > -80 + 20 { m.ambient = -80; m.voice(); } }

/// Villager.customServerAiStep after the brain's tick: the merchant timer while not trading (increaseMerchantCareer; the REGENERATION
/// effect of 200 ticks is not modelled), then the TRADE reputation event from lastTradedPlayer with entity event 14.
pub fn merchant_step(srv: &mut Server, m: &mut Mob) {
    let Some(v) = m.vil.as_mut() else { return };
    if v.trading.is_none() && v.merchant_timer > 0 {
        v.merchant_timer -= 1;
        if v.merchant_timer <= 0 && v.level_up { increase_merchant_career(m); if let Some(v) = m.vil.as_mut() { v.level_up = false; } }
    }
    if let Some(p) = m.vil.as_mut().and_then(|v| v.last_traded.take()) {
        srv.reputation_event(super::Rep::Trade, p, m);
        srv.ents.ev.push(crate::serve::mob::track::Ev::Status(m.id, 14));
    }
}

impl Server {
    /// Villager.mobInteract for a player's right click: a villager spawn egg, a dead, trading or sleeping villager: PASS (Mob.mobInteract);
    /// a baby gets unhappy; an adult's offers (getOffers: made now if never asked for) empty: unhappy on the main hand, the interaction
    /// consumed; else startTrading (Stats.TALKED_TO_VILLAGER not kept).
    pub fn villager_interact(&mut self, pi: usize, target: i32, hand: usize, holding: &str) {
        let Some(m) = self.ents.get(target) else { return };
        let v = m.vil.as_ref();
        if holding == "villager_spawn_egg" || !m.alive() || v.map_or(true, |v| v.trading.is_some() || v.sleeping.is_some()) { return; }
        let Some(i) = self.ents.ix.get(&target).copied() else { return };
        let Some(mut m) = self.ents.mobs[i].take() else { return };
        if m.baby { self.set_unhappy(&mut m); } else {
            let empty = get_offers(&mut m).map_or(true, |o| o.is_empty());
            if hand == 0 && empty { self.set_unhappy(&mut m); }
            if !empty { self.start_trading(pi, &mut m); }
        }
        self.ents.mobs[i] = Some(m);
    }
    /// Villager.startTrading: updateSpecialPrices, setTradingPlayer, openTradingScreen (Merchant.openTradingScreen: ServerPlayer.openMenu
    /// with a MerchantMenu titled by the villager's type name, then the merchant_offers packet when there are offers).
    fn start_trading(&mut self, pi: usize, m: &mut Mob) {
        self.update_special_prices(pi, m);
        let eid = self.players[pi].eid;
        if let Some(v) = m.vil.as_mut() { v.trading = Some(eid); }
        let title = format!("entity.minecraft.villager.{}", m.vil.as_ref().map_or("none", |v| v.prof.name()));
        self.open_menu_as(pi, MenuKind::Merchant, vec![], Some(title), Some(m.id));
        let win = self.players[pi].open.as_ref().map_or(0, |o| o.id as i32);
        self.send_offers(pi, win, m);
    }
    /// Villager.updateSpecialPrices: every offer's special price lowered by floor(reputation x priceMultiplier) (getPlayerReputation over all
    /// gossip types); HERO_OF_THE_VILLAGE takes max(1, floor((0.3 + 0.0625 x amplifier) x the base cost's count)) off each (unit U4).
    fn update_special_prices(&mut self, pi: usize, m: &mut Mob) {
        let u = super::uuid_of(self, self.players[pi].eid);
        let rep = m.vil.as_ref().map_or(0, |v| v.gossips.reputation(u, &|_| true));
        if rep != 0 { if let Some(o) = get_offers(m) { for x in o.iter_mut() { x.special += -((rep as f32 * x.pm).floor() as i32); } } }
        let hero = self.players[pi].fx.get(crate::serve::effect::Eff::HeroOfTheVillage).map(|i| i.amp);
        if let Some(j) = hero { if let Some(o) = get_offers(m) { for x in o.iter_mut() { let d = 0.3 + 0.0625 * j as f64; let k = (d * x.a.n as f64).floor() as i32; x.special += -k.max(1); } } }
    }
    /// ServerPlayer.sendMerchantOffers (ClientboundMerchantOffersPacket): the window, the offers, the villager's level and xp, showProgress and
    /// canRestock (both true for a villager); nothing when there are no offers.
    pub fn send_offers(&mut self, pi: usize, win: i32, m: &mut Mob) {
        let Some(o) = get_offers(m).filter(|o| !o.is_empty()).map(|o| o.iter().map(|x| x.json()).collect::<Vec<_>>()) else { return };
        let (level, xp) = m.vil.as_ref().map_or((1, 0), |v| (v.level, v.xp));
        self.send(pi, "merchant_offers", J::o(vec![("windowId", J::n(win)), ("offers", J::Arr(o)), ("level", J::n(level)), ("xp", J::n(xp)), ("showProgress", J::Bool(true)), ("canRestock", J::Bool(true))]));
    }
    /// Villager.resendOffersToTradingPlayer: to the trading player's current menu id.
    fn resend_offers(&mut self, m: &mut Mob) {
        let Some(eid) = m.vil.as_ref().and_then(|v| v.trading) else { return };
        let Some(pi) = self.players.iter().position(|p| p.eid == eid) else { return };
        let win = self.players[pi].open.as_ref().map_or(0, |o| o.id as i32);
        self.send_offers(pi, win, m);
    }
    /// Villager.shouldRestock: a new restock window when 12000 ticks passed since the last restock or the day changed since the last check
    /// (resetNumberOfRestocks: catchUpDemand, no restocks today); then allowedToRestock (none today, or fewer than 2 and 2400 ticks after the
    /// last) and needsToRestock (an offer used).
    pub fn villager_should_restock(&mut self, m: &mut Mob) -> bool {
        let (gt, day) = (self.game_time(), self.day);
        let Some(v) = m.vil.as_mut() else { return false };
        let mut bl = gt > v.last_restock + 12000;
        if v.last_restock_check_day > 0 { bl |= day / 24000 > v.last_restock_check_day / 24000; }
        v.last_restock_check_day = day;
        if bl { v.last_restock = gt; self.catch_up_demand(m); if let Some(v) = m.vil.as_mut() { v.restocks_today = 0; } }
        let Some(v) = m.vil.as_ref() else { return false };
        let allowed = v.restocks_today == 0 || (v.restocks_today < 2 && gt > v.last_restock + 2400);
        allowed && get_offers(m).map_or(false, |o| o.iter().any(|x| x.needs_restock()))
    }
    /// Villager.restock: updateDemand, every offer's uses reset, the offers resent, lastRestockGameTime, one more restock today.
    pub fn villager_restock(&mut self, m: &mut Mob) {
        if let Some(o) = get_offers(m) { for x in o.iter_mut() { x.update_demand(); } for x in o.iter_mut() { x.reset_uses(); } }
        self.resend_offers(m);
        let gt = self.game_time();
        if let Some(v) = m.vil.as_mut() { v.last_restock = gt; v.restocks_today += 1; }
    }
    /// Villager.catchUpDemand: the restocks missed today (2 - restocks) as uses reset and updateDemand that many times, then the offers resent.
    fn catch_up_demand(&mut self, m: &mut Mob) {
        let i = 2 - m.vil.as_ref().map_or(0, |v| v.restocks_today);
        if let Some(o) = get_offers(m) {
            if i > 0 { for x in o.iter_mut() { x.reset_uses(); } }
            for _ in 0..i { for x in o.iter_mut() { x.update_demand(); } }
        }
        self.resend_offers(m);
    }
}
