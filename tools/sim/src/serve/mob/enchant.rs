//! Enchantments (unit U9) as vanilla 1.21.1's data-driven enchantments run them (the table: enchant_data.rs, generated from the server's
//! data):
//!   EnchantmentHelper.selectEnchantment (the cost bonus 1 + 2 x nextInt(enchantability / 4 + 1), the +-15 % triangle, getAvailable-
//!     EnchantmentResults over the primary items with the highest level whose cost range holds the cost, WeightedRandom.getRandomItem, the
//!     extra picks while nextInt(50) <= cost with filterCompatibleEnchantments on the last pick and the cost halved), enchantItem (a book
//!     becomes an enchanted book with stored enchantments), enchantItemFromProvider with the providers (MOB_SPAWN_EQUIPMENT:
//!     EnchantmentsByCostWithDifficulty(#on_mob_spawn_equipment, 5, 17); the SingleEnchantment ones: pillager_spawn_crossbow piercing 1,
//!     raid/pillager_post_wave_3 / _5 quick charge 1 / 2, raid/vindicator(_post_wave_5) sharpness 1 / 2, enderman_loot_drop silk touch 1);
//!     ItemEnchantments.Mutable.upgrade (the higher level wins); Enchantment.areCompatible, canEnchant, isPrimaryItem; Item.getEnchantmentValue.
//!   The loot functions enchant_randomly (EnchantRandomlyFunction: the options or every enchantment, only the compatible ones unless a book,
//!     Util.getRandomSafe, Mth.nextInt over the levels) and enchant_with_levels (EnchantWithLevelsFunction: enchantItem with the levels).
//!   The effects the server applies: the damage effect (sharpness 1 + 0.5 per level above the first; smite, bane of arthropods, impaling 2.5
//!     per level against #sensitive_to_smite / _bane_of_arthropods / _impaling; power 0.5 per level + 0.5 for arrows), knockback (knockback,
//!     punch for arrows), damage_protection summed over the armour (protection, fire / blast / projectile protection 2 per level,
//!     feather falling 3 per level; none against bypasses_invulnerability) with CombatRules.getDamageAfterMagicAbsorb (clamp to 20, / 25),
//!     post_attack (fire aspect: ignite 4 s per level when the attack is direct; bane's slowness IV for 1.5 .. 1.5 + 0.5 x (level - 1) s
//!     on arthropods: // UNIT later), flame (100 fire ticks on the arrow), sweeping edge's ratio (level / (level + 1)).
//! Not modelled: the enchanting table's menu (EnchantmentMenu), anvils, grindstones; thorns (post_attack on the victim's armour);
//! respiration's air roll (`keeps_air` is ready, the mobs' air code does not call it); the attribute-based effects the movement does not read
//! (depth strider's water efficiency, soul speed, swift sneak), mending and unbreaking's durability rolls, infinity (no player bows), the
//! tooltip order.
use super::enchant_data::{Def, ALL, ITEM_TAGS, TAGS};
use crate::rsupport::Rand;
use crate::serve::items::Item;

/// The enchantment with this id (no namespace).
pub fn def(name: &str) -> Option<&'static Def> { let n = name.trim_start_matches("minecraft:"); ALL.iter().find(|d| d.name == n) }
/// An enchantment tag's members in tag order (`on_random_loot`, `#minecraft:non_treasure` ...).
pub fn tag(name: &str) -> &'static [&'static str] { let n = name.trim_start_matches('#').trim_start_matches("minecraft:"); TAGS.iter().find(|t| t.0 == n).map_or(&[], |t| t.1) }
/// The item is in the item tag enchantable/<t>.
pub fn item_in(t: &str, item: &str) -> bool { ITEM_TAGS.iter().find(|x| x.0 == t).map_or(false, |x| x.1.contains(&item)) }
/// Enchantment.isSupportedItem / canEnchant.
pub fn can_enchant(d: &Def, item: &str) -> bool { item_in(d.supported, item) }
/// Enchantment.isPrimaryItem (the primary items are the supported ones when the definition names none: the table repeats them).
pub fn is_primary(d: &Def, item: &str) -> bool { can_enchant(d, item) && item_in(d.primary, item) }
/// Enchantment.areCompatible.
pub fn compatible(a: &Def, b: &Def) -> bool { a.name != b.name && !a.exclusive.contains(&b.name) && !b.exclusive.contains(&a.name) }
/// Enchantment.getMinCost / getMaxCost (LevelBasedValue linear).
pub fn min_cost(d: &Def, l: i32) -> i32 { d.min_cost.0 + d.min_cost.1 * (l - 1) }
pub fn max_cost(d: &Def, l: i32) -> i32 { d.max_cost.0 + d.max_cost.1 * (l - 1) }

/// Item.getEnchantmentValue: the tool tiers' and armour materials' enchantability, 1 for books, bows, crossbows, tridents, fishing rods.
pub fn enchantment_value(item: &str) -> i32 {
    let tool = |m: &str| match m { "wooden" => 15, "stone" => 5, "iron" => 14, "diamond" => 10, "golden" => 22, "netherite" => 15, _ => 0 };
    let armor = |m: &str| match m { "leather" => 15, "chainmail" => 12, "iron" => 9, "golden" => 25, "diamond" => 10, "turtle" => 9, "netherite" => 15, _ => 0 };
    match item {
        "book" | "bow" | "crossbow" | "trident" | "fishing_rod" => 1,
        "mace" => 15,
        "turtle_helmet" => 9,
        _ => match item.rsplit_once('_') {
            Some((m, "sword" | "pickaxe" | "axe" | "shovel" | "hoe")) => tool(m),
            Some((m, "helmet" | "chestplate" | "leggings" | "boots")) => armor(m),
            _ => 0,
        },
    }
}

/// An EnchantmentInstance.
pub type Inst = (&'static Def, i32);
/// WeightedRandom.getRandomItem: nextInt(total weight), then the first whose weight passes it.
fn weighted(r: &mut dyn Rand, list: &[Inst]) -> Option<Inst> {
    let total: i32 = list.iter().map(|e| e.0.weight).sum();
    if total == 0 { return None; }
    let mut i = r.next_int_b(total);
    for e in list { i -= e.0.weight; if i < 0 { return Some(*e); } }
    None
}
/// EnchantmentHelper.getAvailableEnchantmentResults.
pub fn available(cost: i32, item: &str, pool: &[&str]) -> Vec<Inst> {
    let book = item == "book";
    let mut out = vec![];
    for n in pool {
        let Some(d) = def(n) else { continue };
        if !(is_primary(d, item) || book) { continue; }
        for l in (1..=d.max).rev() { if cost >= min_cost(d, l) && cost <= max_cost(d, l) { out.push((d, l)); break; } }
    }
    out
}
/// EnchantmentHelper.selectEnchantment.
pub fn select(r: &mut dyn Rand, item: &str, mut i: i32, pool: &[&str]) -> Vec<Inst> {
    let mut list = vec![];
    let j = enchantment_value(item);
    if j <= 0 { return list; }
    i += 1 + r.next_int_b(j / 4 + 1) + r.next_int_b(j / 4 + 1);
    let f = (r.next_float() + r.next_float() - 1.0) * 0.15;
    i = ((i as f32 + i as f32 * f).round() as i32).max(1);
    let mut list2 = available(i, item, pool);
    if !list2.is_empty() {
        if let Some(e) = weighted(r, &list2) { list.push(e); }
        while r.next_int_b(50) <= i {
            if let Some(last) = list.last().copied() { list2.retain(|e: &Inst| compatible(last.0, e.0)); }
            if list2.is_empty() { break; }
            if let Some(e) = weighted(r, &list2) { list.push(e); }
            i /= 2;
        }
    }
    list
}
/// ItemEnchantments.Mutable.upgrade on the stack's component (stored_enchantments for an enchanted book).
pub fn upgrade(it: &mut Item, name: &str, level: i32) {
    if level <= 0 { return; }
    let v = if it.id == "enchanted_book" { &mut it.c.stored } else { &mut it.c.ench };
    match v.iter_mut().find(|e| e.0 == name) { Some(e) => e.1 = e.1.max(level), None => v.push((name.to_string(), level)) }
}
/// EnchantmentHelper.enchantItem(random, stack, cost, pool): a book turns into an enchanted book.
pub fn enchant_item(r: &mut dyn Rand, it: &mut Item, cost: i32, pool: &[&str]) {
    let list = select(r, &it.id, cost, pool);
    if it.id == "book" { *it = Item::new("enchanted_book", it.n); }
    for (d, l) in list { upgrade(it, d.name, l); }
}
/// EnchantmentHelper.enchantItemFromProvider with the vanilla providers; `special` is DifficultyInstance.getSpecialMultiplier.
pub fn enchant_from_provider(it: &mut Item, provider: &str, special: f32, r: &mut dyn Rand) {
    let single = |name: &str, l: i32, it: &mut Item| upgrade(it, name, l);
    match provider {
        "mob_spawn_equipment" => {
            // EnchantmentsByCostWithDifficulty(#on_mob_spawn_equipment, 5, 17): Mth.randomBetweenInclusive(5, 5 + (int)(special x 17))
            let hi = 5 + (special * 17.0) as i32;
            let cost = r.next_int_b(hi - 5 + 1) + 5;
            for (d, l) in select(r, &it.id.clone(), cost, tag("on_mob_spawn_equipment")) { upgrade(it, d.name, l); }
        }
        "pillager_spawn_crossbow" => single("piercing", 1, it),
        "raid/pillager_post_wave_3" => single("quick_charge", 1, it),
        "raid/pillager_post_wave_5" => single("quick_charge", 2, it),
        "raid/vindicator" => single("sharpness", 1, it),
        "raid/vindicator_post_wave_5" => single("sharpness", 2, it),
        "enderman_loot_drop" => single("silk_touch", 1, it),
        _ => {}
    }
}
/// EnchantRandomlyFunction.run: the options (a tag, a list, one id; every enchantment when absent), only those that can enchant the item
/// unless it is a book or `only_compatible` is off, one picked by nextInt, its level by Mth.nextInt(1, max).
pub fn enchant_randomly(it: &mut Item, options: &[&str], only_compatible: bool, r: &mut dyn Rand) {
    let book = it.id == "book";
    let all: Vec<&str> = if options.is_empty() { ALL.iter().map(|d| d.name).collect() } else { options.to_vec() };
    let list: Vec<&'static Def> = all.iter().filter_map(|n| def(n)).filter(|d| !(only_compatible && !book) || can_enchant(d, &it.id)).collect();
    if list.is_empty() { return; }
    let d = list[r.next_int_b(list.len() as i32) as usize];
    let l = if 1 >= d.max { 1 } else { r.next_int_b(d.max) + 1 };
    if book { *it = Item::new("enchanted_book", it.n); }
    upgrade(it, d.name, l);
}
/// A loot table's `options` value: a tag (`#minecraft:on_random_loot`), a list of ids, or one id; empty when absent.
pub fn options_of(j: &crate::json::J) -> Vec<&'static str> {
    match j {
        crate::json::J::Null => vec![],
        crate::json::J::Arr(v) => v.iter().filter_map(|e| def(e.s()).map(|d| d.name)).collect(),
        _ => { let s = j.s(); if s.starts_with('#') { tag(s).to_vec() } else { def(s).map(|d| vec![d.name]).unwrap_or_default() } }
    }
}

// ---- effects ----
fn lvl(it: Option<&Item>, name: &str) -> i32 { it.map_or(0, |i| i.level(name)) }
/// EnchantmentHelper.modifyDamage's `minecraft:damage` effects of the weapon against a target kind (`arrow`: the direct attacker is an
/// arrow, for power).
pub fn damage_bonus(weapon: Option<&Item>, target: Option<&str>, arrow: bool) -> f32 {
    let mut f = 0.0;
    let s = lvl(weapon, "sharpness"); if s > 0 { f += 1.0 + 0.5 * (s - 1) as f32; }
    let t = target.unwrap_or("");
    let sm = lvl(weapon, "smite"); if sm > 0 && SMITE.contains(&t) { f += 2.5 * sm as f32; }
    let b = lvl(weapon, "bane_of_arthropods"); if b > 0 && BANE.contains(&t) { f += 2.5 * b as f32; }
    let im = lvl(weapon, "impaling"); if im > 0 && IMPALING.contains(&t) { f += 2.5 * im as f32; }
    let p = lvl(weapon, "power"); if p > 0 && arrow { f += 0.5 * p as f32; }
    f
}
/// EntityTypeTags.SENSITIVE_TO_SMITE, SENSITIVE_TO_BANE_OF_ARTHROPODS, SENSITIVE_TO_IMPALING.
pub const SMITE: [&str; 14] = ["skeleton", "stray", "wither_skeleton", "skeleton_horse", "bogged", "zombie_horse", "zombie", "zombie_villager", "zombified_piglin", "zoglin", "drowned", "husk", "wither", "phantom"];
pub const BANE: [&str; 5] = ["bee", "endermite", "silverfish", "spider", "cave_spider"];
pub const IMPALING: [&str; 12] = ["turtle", "axolotl", "guardian", "elder_guardian", "cod", "pufferfish", "salmon", "tropical_fish", "dolphin", "squid", "glow_squid", "tadpole"];
/// EnchantmentHelper.modifyKnockback: knockback, punch with an arrow.
pub fn knockback_bonus(weapon: Option<&Item>, arrow: bool) -> f32 { lvl(weapon, "knockback") as f32 + if arrow { lvl(weapon, "punch") as f32 } else { 0.0 } }
/// The damage source tags damage_protection reads.
pub struct DmgTags { pub fire: bool, pub explosion: bool, pub projectile: bool, pub fall: bool, pub bypass_invul: bool, pub bypass_ench: bool }
impl DmgTags {
    pub fn of(src: &super::Src) -> DmgTags { DmgTags::of_ty(src.ty) }
    /// From the damage type's id (the tags is_fire, is_explosion, is_projectile, is_fall, bypasses_invulnerability, bypasses_enchantments).
    pub fn of_ty(ty: &str) -> DmgTags {
        let ty = match ty { "onFire" => "on_fire", "inFire" => "in_fire", "outOfWorld" => "out_of_world", t => t };
        DmgTags { fire: matches!(ty, "in_fire" | "campfire" | "on_fire" | "lava" | "hot_floor" | "unattributed_fireball" | "fireball"),
            explosion: matches!(ty, "fireworks" | "explosion" | "player_explosion" | "bad_respawn_point"),
            projectile: matches!(ty, "arrow" | "trident" | "mob_projectile" | "unattributed_fireball" | "fireball" | "wither_skull" | "thrown" | "wind_charge"),
            fall: matches!(ty, "fall" | "stalagmite"), bypass_invul: matches!(ty, "out_of_world" | "generic_kill"),
            bypass_ench: matches!(ty, "sonic_boom" | "starve" | "out_of_world" | "generic_kill" | "outside_border") }
    }
}
/// EnchantmentHelper.getDamageProtection over the armour pieces.
pub fn protection(armor: &[Option<Item>], t: &DmgTags) -> f32 {
    if t.bypass_invul { return 0.0; }
    let mut f = 0.0;
    for it in armor.iter().flatten() {
        let l = it.level("protection"); f += l as f32;
        if t.fire { f += 2.0 * it.level("fire_protection") as f32; }
        if t.explosion { f += 2.0 * it.level("blast_protection") as f32; }
        if t.projectile { f += 2.0 * it.level("projectile_protection") as f32; }
        if t.fall { f += 3.0 * it.level("feather_falling") as f32; }
    }
    f
}
/// LivingEntity.getDamageAfterMagicAbsorb's enchantment part: CombatRules.getDamageAfterMagicAbsorb.
pub fn after_magic_absorb(f: f32, armor: &[Option<Item>], t: &DmgTags) -> f32 {
    if f <= 0.0 { return 0.0; }
    if t.bypass_ench { return f; }
    let k = protection(armor, t);
    if k > 0.0 { let g = k.clamp(0.0, 20.0); f * (1.0 - g / 25.0) } else { f }
}
/// Fire aspect's ignite: 4 seconds per level (the ticks).
pub fn fire_aspect_ticks(weapon: Option<&Item>) -> i32 { let l = lvl(weapon, "fire_aspect"); if l > 0 { ((4.0 * l as f32) * 20.0).floor() as i32 } else { 0 } }
/// The sweeping damage ratio of sweeping edge: level / (level + 1).
pub fn sweeping_ratio(weapon: Option<&Item>) -> f32 { let l = lvl(weapon, "sweeping_edge"); if l > 0 { l as f32 / (l as f32 + 1.0) } else { 0.0 } }
/// Respiration (generic.oxygen_bonus): LivingEntity.decreaseAirSupply keeps the air when nextInt(bonus + 1) > 0.
pub fn keeps_air(helmet: Option<&Item>, r: &mut dyn Rand) -> bool { let l = lvl(helmet, "respiration"); l > 0 && r.next_int_b(l + 1) > 0 }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jrand::JRandom;
    /// The generated table holds vanilla's numbers: sharpness 10 / 5 levels / costs 1+11, protection's exclusive set, the 42 enchantments
    /// and the order of #non_treasure.
    #[test]
    fn enchant_table_matches_data_u9fam() {
        assert_eq!(ALL.len(), 42);
        let s = def("minecraft:sharpness").expect("sharpness");
        assert_eq!((s.weight, s.max, min_cost(s, 5), max_cost(s, 5)), (10, 5, 45, 65));
        assert!(def("protection").map_or(false, |p| p.exclusive.contains(&"blast_protection")));
        assert_eq!(tag("#minecraft:on_mob_spawn_equipment")[0], "protection");
        assert_eq!(tag("on_mob_spawn_equipment").len(), 35);
        assert!(!compatible(s, def("smite").expect("smite")));
        assert!(compatible(s, def("looting").expect("looting")));
        assert!(is_primary(s, "iron_sword") && !is_primary(s, "iron_axe") && can_enchant(s, "iron_axe"));
        assert_eq!(enchantment_value("golden_helmet"), 25);
        assert_eq!(enchantment_value("iron_sword"), 14);
        assert_eq!(enchantment_value("stick"), 0);
    }
    /// getAvailableEnchantmentResults: the highest level whose cost range holds the cost, only primary items (books take all).
    #[test]
    fn available_levels_by_cost_u9fam() {
        let v = available(30, "diamond_sword", tag("non_treasure"));
        let get = |n: &str| v.iter().find(|e| e.0.name == n).map(|e| e.1);
        assert_eq!(get("sharpness"), Some(3));                                  // 23..43
        assert_eq!(get("smite"), Some(4));                                      // 29..49
        assert_eq!(get("efficiency"), None);                                    // not a sword's
        let b = available(30, "book", tag("non_treasure"));
        assert!(b.iter().any(|e| e.0.name == "efficiency"));
    }
    /// selectEnchantment with a fixed seed: the draws in vanilla's order (2 cost draws, 2 floats, the weighted pick, nextInt(50) loops),
    /// the picks compatible with each other, levels within range; an item with enchantability 0 draws nothing.
    #[test]
    fn select_draws_and_compatibility_u9fam() {
        let mut r = JRandom::new(42);
        assert!(select(&mut r, "stick", 30, tag("non_treasure")).is_empty());
        assert_eq!(r.state(), JRandom::new(42).state());
        for seed in 0..200 {
            let mut r = JRandom::new(seed);
            let v = select(&mut r, "diamond_chestplate", 30, tag("non_treasure"));
            assert!(!v.is_empty());
            for (i, a) in v.iter().enumerate() { for b in &v[i + 1..] { assert!(compatible(a.0, b.0), "{} {}", a.0.name, b.0.name); } assert!(a.1 >= 1 && a.1 <= a.0.max); }
        }
        // the first pick by hand for one seed
        let mut a = JRandom::new(7); let mut b = JRandom::new(7);
        let v = select(&mut a, "iron_sword", 10, tag("non_treasure"));
        let mut i = 10 + 1 + b.next_int_b(14 / 4 + 1) + b.next_int_b(14 / 4 + 1);
        let f = (b.next_float() + b.next_float() - 1.0) * 0.15;
        i = ((i as f32 + i as f32 * f).round() as i32).max(1);
        let list = available(i, "iron_sword", tag("non_treasure"));
        assert_eq!(v[0].0.name, weighted(&mut b, &list).expect("pick").0.name);
    }
    /// The mob spawn provider: cost 5 .. 5 + special x 17 from nextInt; enchant_randomly turns a book into an enchanted book with stored
    /// enchantments, and with options keeps to them.
    #[test]
    fn providers_and_loot_functions_u9fam() {
        let mut it = Item::new("diamond_sword", 1);
        enchant_from_provider(&mut it, "raid/vindicator_post_wave_5", 0.0, &mut JRandom::new(1));
        assert_eq!(it.c.ench, vec![("sharpness".to_string(), 2)]);
        enchant_from_provider(&mut it, "raid/vindicator", 0.0, &mut JRandom::new(1));
        assert_eq!(it.level("sharpness"), 2, "upgrade keeps the higher level");
        let mut n = 0;
        for seed in 0..50 { let mut h = Item::new("iron_helmet", 1); enchant_from_provider(&mut h, "mob_spawn_equipment", 1.0, &mut JRandom::new(seed)); if !h.c.ench.is_empty() { n += 1; } assert!(h.c.ench.iter().all(|e| can_enchant(def(&e.0).expect("def"), "iron_helmet"))); }
        assert!(n > 40);
        let mut b = Item::new("book", 1);
        enchant_randomly(&mut b, &[], true, &mut JRandom::new(3));
        assert_eq!(b.id, "enchanted_book");
        assert_eq!(b.c.stored.len(), 1);
        let mut f = Item::new("fishing_rod", 1);
        enchant_randomly(&mut f, &["sharpness", "lure"], true, &mut JRandom::new(3));
        assert_eq!(f.c.ench[0].0, "lure");
        let mut e = Item::new("book", 1);
        enchant_item(&mut JRandom::new(9), &mut e, 30, tag("on_random_loot"));
        assert_eq!(e.id, "enchanted_book");
        assert!(!e.c.stored.is_empty() && e.c.ench.is_empty());
    }
    /// The damage effects: sharpness V = 3, smite V against a zombie 12.5 (not a spider), bane against a spider; protection IV + fire
    /// protection IV against fire = 12 -> x 0.52; feather falling against falls; the cap at 20.
    #[test]
    fn damage_and_protection_effects_u9fam() {
        let mut w = Item::new("diamond_sword", 1);
        w.c.ench = vec![("sharpness".into(), 5)];
        assert_eq!(damage_bonus(Some(&w), Some("zombie"), false), 3.0);
        w.c.ench = vec![("smite".into(), 5)];
        assert_eq!(damage_bonus(Some(&w), Some("zombie"), false), 12.5);
        assert_eq!(damage_bonus(Some(&w), Some("spider"), false), 0.0);
        let mut a = Item::new("iron_chestplate", 1);
        a.c.ench = vec![("protection".into(), 4)];
        let mut bt = Item::new("iron_boots", 1);
        bt.c.ench = vec![("fire_protection".into(), 4), ("feather_falling".into(), 4)];
        let armor = [Some(bt), None, Some(a), None];
        let fire = DmgTags { fire: true, explosion: false, projectile: false, fall: false, bypass_invul: false, bypass_ench: false };
        assert_eq!(protection(&armor, &fire), 12.0);
        assert!((after_magic_absorb(10.0, &armor, &fire) - 5.2).abs() < 1e-5);
        let fall = DmgTags { fire: false, explosion: false, projectile: false, fall: true, bypass_invul: false, bypass_ench: false };
        assert_eq!(protection(&armor, &fall), 16.0);
        let mut big = Item::new("diamond_helmet", 1); big.c.ench = vec![("protection".into(), 30)];
        assert!((after_magic_absorb(10.0, &[Some(big)], &fall) - 2.0).abs() < 1e-5);
        assert_eq!(sweeping_ratio(Some(&{ let mut s = Item::new("iron_sword", 1); s.c.ench = vec![("sweeping_edge".into(), 3)]; s })), 0.75);
        assert_eq!(fire_aspect_ticks(Some(&{ let mut s = Item::new("iron_sword", 1); s.c.ench = vec![("fire_aspect".into(), 2)]; s })), 160);
    }
}
