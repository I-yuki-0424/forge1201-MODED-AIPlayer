//! Unit SV2: the keys vanilla 1.21.1 saves that the server's own state did not give (docs/proposed/fabric-engine/unit-SV2.md), measured by
//! the differential test in strict mode (scripts/dt/compare.py STRICT=1).
//! - Container block entities: BaseContainerBlockEntity / RandomizableContainerBlockEntity.saveAdditional with ContainerHelper.saveAllItems
//!   (chests, barrels, dispensers, droppers, hoppers, furnaces, crafters always write `Items`, even empty; shulker boxes only a non-empty
//!   list: saveAllItems(tag, items, false)); HopperBlockEntity `TransferCooldown` (cooldownTime, -1 at first); AbstractFurnaceBlockEntity
//!   `BurnTime`, `CookTime`, `CookTimeTotal` (shorts, 0 at first) and `RecipesUsed` (recipesUsed: recipe id -> count, setRecipeUsed on every
//!   smelt, cleared by awardUsedRecipesAndPopExperience when a player takes the result); a container block the server holds no state for yet
//!   (placed, never filled) saves the same defaults; LevelChunk.getBlockEntityNbtForSaving adds `keepPacked` false.
//! - Arrows (Arrow, 1.21.1): the potion lives in the pickup item (getPickupItemStackOrigin's potion_contents): a dispensed tipped arrow saves
//!   its tipped_arrow item, a stray's or bogged's arrow a plain arrow with custom_effects (Arrow.addEffect -> withEffectAdded); a loaded
//!   arrow takes its effects back from the item (doPostHurtEffects: the potion's at duration / 8, at least 1, custom ones as they are); 600
//!   ticks in the ground turn a potion arrow into a plain one (Arrow.tick: setPickupItemStack(new ItemStack(ARROW))).
//! - Projectile.getOwner: an owner UUID not found when the arrow loads is kept and looked up again (each tick here, as checkLeftOwner asks
//!   every tick), and saved as it was.
//! - The summon command's tag load (Entity.load -> readAdditionalSaveData): Zombie (and its subclasses) and Piglin call setBaby, whose
//!   getAttribute(MOVEMENT_SPEED) makes the instance, so AttributeMap.save writes it from the first dump on.
use super::effect::Inst;
use super::items::{Item, Nbt, Slot};
use super::mob::{Kind, Mob};
use super::Server;
use crate::nbt::{comp, N};
use std::collections::HashMap;

/// AbstractFurnaceBlockEntity.recipesUsed of every furnace, blast furnace and smoker (Object2IntOpenHashMap; insertion order here).
#[derive(Default)]
pub struct Keys {
    pub rec_used: HashMap<[i32; 3], Vec<(String, i32)>>,
    /// Projectile.ownerUUID of arrows whose owner was not loaded yet (cachedOwner null), by arrow id.
    pub owners: HashMap<i32, u128>,
    /// Unit DT10: the UUIDs of players that left, by entity id (a LoveCause, an Owner, an AngryAt keeps the UUID: vanilla stores it, not
    /// the entity), and the one player name whose UUID is fixed (the differential test's FakePlayer: dt10::FAKE_UUID).
    pub gone: HashMap<i32, u128>, pub fake: Option<String>,
    /// Unit DT10: the thrown eggs and experience bottles among the snowball store's projectiles (by id: "egg", "experience_bottle").
    pub thrown_as: HashMap<i32, &'static str>,
    /// Unit DT10: the experience orbs' Entity.fallDistance (checkFallDamage after each move), by id.
    pub orb_fall: HashMap<i32, f32>,
    /// Unit DT10: the firework rockets among the snowball store's projectiles: life, lifetime.
    pub rockets: HashMap<i32, (i32, i32)>,
    /// Unit deaths: AbstractArrow.firedFromWeapon of a mob's arrow (the bow), saved as `weapon`, by arrow id.
    pub weapons: HashMap<i32, Item>,
}

/// The 1.21.1 cooking recipes (data/minecraft/recipe, from the server jar): furnace type (0 smelting, 1 blasting, 2 smoking), recipe id,
/// experience (float), the ingredient's items (tags expanded).
const COOKING: &[(u8, &str, f32, &[&str])] = &[
    (0, "baked_potato", 0.35, &["potato"]),
    (2, "baked_potato_from_smoking", 0.35, &["potato"]),
    (0, "black_glazed_terracotta", 0.1, &["black_terracotta"]),
    (0, "blue_glazed_terracotta", 0.1, &["blue_terracotta"]),
    (0, "brick", 0.3, &["clay_ball"]),
    (0, "brown_glazed_terracotta", 0.1, &["brown_terracotta"]),
    (0, "charcoal", 0.15, &["acacia_log", "acacia_wood", "birch_log", "birch_wood", "cherry_log", "cherry_wood", "dark_oak_log", "dark_oak_wood", "jungle_log", "jungle_wood", "mangrove_log", "mangrove_wood", "oak_log", "oak_wood", "spruce_log", "spruce_wood", "stripped_acacia_log", "stripped_acacia_wood", "stripped_birch_log", "stripped_birch_wood", "stripped_cherry_log", "stripped_cherry_wood", "stripped_dark_oak_log", "stripped_dark_oak_wood", "stripped_jungle_log", "stripped_jungle_wood", "stripped_mangrove_log", "stripped_mangrove_wood", "stripped_oak_log", "stripped_oak_wood", "stripped_spruce_log", "stripped_spruce_wood"]),
    (1, "coal_from_blasting_coal_ore", 0.1, &["coal_ore"]),
    (1, "coal_from_blasting_deepslate_coal_ore", 0.1, &["deepslate_coal_ore"]),
    (0, "coal_from_smelting_coal_ore", 0.1, &["coal_ore"]),
    (0, "coal_from_smelting_deepslate_coal_ore", 0.1, &["deepslate_coal_ore"]),
    (0, "cooked_beef", 0.35, &["beef"]),
    (2, "cooked_beef_from_smoking", 0.35, &["beef"]),
    (0, "cooked_chicken", 0.35, &["chicken"]),
    (2, "cooked_chicken_from_smoking", 0.35, &["chicken"]),
    (0, "cooked_cod", 0.35, &["cod"]),
    (2, "cooked_cod_from_smoking", 0.35, &["cod"]),
    (0, "cooked_mutton", 0.35, &["mutton"]),
    (2, "cooked_mutton_from_smoking", 0.35, &["mutton"]),
    (0, "cooked_porkchop", 0.35, &["porkchop"]),
    (2, "cooked_porkchop_from_smoking", 0.35, &["porkchop"]),
    (0, "cooked_rabbit", 0.35, &["rabbit"]),
    (2, "cooked_rabbit_from_smoking", 0.35, &["rabbit"]),
    (0, "cooked_salmon", 0.35, &["salmon"]),
    (2, "cooked_salmon_from_smoking", 0.35, &["salmon"]),
    (1, "copper_ingot_from_blasting_copper_ore", 0.7, &["copper_ore"]),
    (1, "copper_ingot_from_blasting_deepslate_copper_ore", 0.7, &["deepslate_copper_ore"]),
    (1, "copper_ingot_from_blasting_raw_copper", 0.7, &["raw_copper"]),
    (0, "copper_ingot_from_smelting_copper_ore", 0.7, &["copper_ore"]),
    (0, "copper_ingot_from_smelting_deepslate_copper_ore", 0.7, &["deepslate_copper_ore"]),
    (0, "copper_ingot_from_smelting_raw_copper", 0.7, &["raw_copper"]),
    (0, "cracked_deepslate_bricks", 0.1, &["deepslate_bricks"]),
    (0, "cracked_deepslate_tiles", 0.1, &["deepslate_tiles"]),
    (0, "cracked_nether_bricks", 0.1, &["nether_bricks"]),
    (0, "cracked_polished_blackstone_bricks", 0.1, &["polished_blackstone_bricks"]),
    (0, "cracked_stone_bricks", 0.1, &["stone_bricks"]),
    (0, "cyan_glazed_terracotta", 0.1, &["cyan_terracotta"]),
    (0, "deepslate", 0.1, &["cobbled_deepslate"]),
    (1, "diamond_from_blasting_deepslate_diamond_ore", 1.0, &["deepslate_diamond_ore"]),
    (1, "diamond_from_blasting_diamond_ore", 1.0, &["diamond_ore"]),
    (0, "diamond_from_smelting_deepslate_diamond_ore", 1.0, &["deepslate_diamond_ore"]),
    (0, "diamond_from_smelting_diamond_ore", 1.0, &["diamond_ore"]),
    (0, "dried_kelp_from_smelting", 0.1, &["kelp"]),
    (2, "dried_kelp_from_smoking", 0.1, &["kelp"]),
    (1, "emerald_from_blasting_deepslate_emerald_ore", 1.0, &["deepslate_emerald_ore"]),
    (1, "emerald_from_blasting_emerald_ore", 1.0, &["emerald_ore"]),
    (0, "emerald_from_smelting_deepslate_emerald_ore", 1.0, &["deepslate_emerald_ore"]),
    (0, "emerald_from_smelting_emerald_ore", 1.0, &["emerald_ore"]),
    (0, "glass", 0.1, &["red_sand", "sand"]),
    (1, "gold_ingot_from_blasting_deepslate_gold_ore", 1.0, &["deepslate_gold_ore"]),
    (1, "gold_ingot_from_blasting_gold_ore", 1.0, &["gold_ore"]),
    (1, "gold_ingot_from_blasting_nether_gold_ore", 1.0, &["nether_gold_ore"]),
    (1, "gold_ingot_from_blasting_raw_gold", 1.0, &["raw_gold"]),
    (0, "gold_ingot_from_smelting_deepslate_gold_ore", 1.0, &["deepslate_gold_ore"]),
    (0, "gold_ingot_from_smelting_gold_ore", 1.0, &["gold_ore"]),
    (0, "gold_ingot_from_smelting_nether_gold_ore", 1.0, &["nether_gold_ore"]),
    (0, "gold_ingot_from_smelting_raw_gold", 1.0, &["raw_gold"]),
    (1, "gold_nugget_from_blasting", 0.1, &["golden_axe", "golden_boots", "golden_chestplate", "golden_helmet", "golden_hoe", "golden_horse_armor", "golden_leggings", "golden_pickaxe", "golden_shovel", "golden_sword"]),
    (0, "gold_nugget_from_smelting", 0.1, &["golden_axe", "golden_boots", "golden_chestplate", "golden_helmet", "golden_hoe", "golden_horse_armor", "golden_leggings", "golden_pickaxe", "golden_shovel", "golden_sword"]),
    (0, "gray_glazed_terracotta", 0.1, &["gray_terracotta"]),
    (0, "green_dye", 1.0, &["cactus"]),
    (0, "green_glazed_terracotta", 0.1, &["green_terracotta"]),
    (1, "iron_ingot_from_blasting_deepslate_iron_ore", 0.7, &["deepslate_iron_ore"]),
    (1, "iron_ingot_from_blasting_iron_ore", 0.7, &["iron_ore"]),
    (1, "iron_ingot_from_blasting_raw_iron", 0.7, &["raw_iron"]),
    (0, "iron_ingot_from_smelting_deepslate_iron_ore", 0.7, &["deepslate_iron_ore"]),
    (0, "iron_ingot_from_smelting_iron_ore", 0.7, &["iron_ore"]),
    (0, "iron_ingot_from_smelting_raw_iron", 0.7, &["raw_iron"]),
    (1, "iron_nugget_from_blasting", 0.1, &["chainmail_boots", "chainmail_chestplate", "chainmail_helmet", "chainmail_leggings", "iron_axe", "iron_boots", "iron_chestplate", "iron_helmet", "iron_hoe", "iron_horse_armor", "iron_leggings", "iron_pickaxe", "iron_shovel", "iron_sword"]),
    (0, "iron_nugget_from_smelting", 0.1, &["chainmail_boots", "chainmail_chestplate", "chainmail_helmet", "chainmail_leggings", "iron_axe", "iron_boots", "iron_chestplate", "iron_helmet", "iron_hoe", "iron_horse_armor", "iron_leggings", "iron_pickaxe", "iron_shovel", "iron_sword"]),
    (1, "lapis_lazuli_from_blasting_deepslate_lapis_ore", 0.2, &["deepslate_lapis_ore"]),
    (1, "lapis_lazuli_from_blasting_lapis_ore", 0.2, &["lapis_ore"]),
    (0, "lapis_lazuli_from_smelting_deepslate_lapis_ore", 0.2, &["deepslate_lapis_ore"]),
    (0, "lapis_lazuli_from_smelting_lapis_ore", 0.2, &["lapis_ore"]),
    (0, "light_blue_glazed_terracotta", 0.1, &["light_blue_terracotta"]),
    (0, "light_gray_glazed_terracotta", 0.1, &["light_gray_terracotta"]),
    (0, "lime_dye_from_smelting", 0.1, &["sea_pickle"]),
    (0, "lime_glazed_terracotta", 0.1, &["lime_terracotta"]),
    (0, "magenta_glazed_terracotta", 0.1, &["magenta_terracotta"]),
    (0, "nether_brick", 0.1, &["netherrack"]),
    (0, "netherite_scrap", 2.0, &["ancient_debris"]),
    (1, "netherite_scrap_from_blasting", 2.0, &["ancient_debris"]),
    (0, "orange_glazed_terracotta", 0.1, &["orange_terracotta"]),
    (0, "pink_glazed_terracotta", 0.1, &["pink_terracotta"]),
    (0, "popped_chorus_fruit", 0.1, &["chorus_fruit"]),
    (0, "purple_glazed_terracotta", 0.1, &["purple_terracotta"]),
    (0, "quartz", 0.2, &["nether_quartz_ore"]),
    (1, "quartz_from_blasting", 0.2, &["nether_quartz_ore"]),
    (0, "red_glazed_terracotta", 0.1, &["red_terracotta"]),
    (1, "redstone_from_blasting_deepslate_redstone_ore", 0.7, &["deepslate_redstone_ore"]),
    (1, "redstone_from_blasting_redstone_ore", 0.7, &["redstone_ore"]),
    (0, "redstone_from_smelting_deepslate_redstone_ore", 0.7, &["deepslate_redstone_ore"]),
    (0, "redstone_from_smelting_redstone_ore", 0.7, &["redstone_ore"]),
    (0, "smooth_basalt", 0.1, &["basalt"]),
    (0, "smooth_quartz", 0.1, &["quartz_block"]),
    (0, "smooth_red_sandstone", 0.1, &["red_sandstone"]),
    (0, "smooth_sandstone", 0.1, &["sandstone"]),
    (0, "smooth_stone", 0.1, &["stone"]),
    (0, "sponge", 0.15, &["wet_sponge"]),
    (0, "stone", 0.1, &["cobblestone"]),
    (0, "terracotta", 0.35, &["clay"]),
    (0, "white_glazed_terracotta", 0.1, &["white_terracotta"]),
    (0, "yellow_glazed_terracotta", 0.1, &["yellow_terracotta"]),
];

/// The recipe id and experience of furnace type `kind` for an input item (RecipeManager.getRecipeFor: one recipe per type and input).
pub fn cooking_recipe(kind: u8, input: &str) -> Option<(&'static str, f32)> {
    COOKING.iter().find(|r| r.0 == kind && r.3.contains(&input)).map(|r| (r.1, r.2))
}
fn recipe_xp(id: &str) -> Option<f32> { let id = id.strip_prefix("minecraft:").unwrap_or(id); COOKING.iter().find(|r| r.1 == id).map(|r| r.2) }
pub fn furnace_kind(block: &str) -> Option<u8> { match block { "furnace" => Some(0), "blast_furnace" => Some(1), "smoker" => Some(2), _ => None } }

impl Server {
    /// The keys of a container block entity's saveAdditional (and saveWithFullMetadata's id and position): `slots` = its Items, None when the
    /// server holds none (a new block entity: every slot empty, the furnace and hopper fields at their initial values).
    pub fn container_keys(&self, p: [i32; 3], name: &str, slots: Option<&[Slot]>, e: &mut N) {
        let list = slots.map_or(N::List(vec![]), super::save_ents::items_list);
        // ContainerHelper.saveAllItems: a shulker box writes no empty list (ShulkerBoxBlockEntity.saveToTag passes false)
        if super::containers::is_shulker(name) && list.list().is_empty() { e.remove("Items"); } else { e.put("Items", list); }
        if furnace_kind(name).is_some() {
            let f = self.furn.get(&p).copied().unwrap_or_default();
            e.put("BurnTime", N::Short(f.lit as i16)); e.put("CookTime", N::Short(f.cook as i16)); e.put("CookTimeTotal", N::Short(f.total as i16));
            let used = self.keys.rec_used.get(&p).map_or(vec![], |v| v.iter().map(|(k, n)| (k.clone(), N::Int(*n))).collect());
            e.put("RecipesUsed", N::Comp(used));
        }
        if name == "brewing_stand" { self.brew_keys(p, e); }                     // unit DT9
        if name == "hopper" { e.put("TransferCooldown", N::Int(self.hop.get(&p).map_or(-1, |h| h.cooldown))); }
        e.put("keepPacked", N::Byte(0));
    }
    /// A new tag for a container block entity at `p` (BlockEntity.saveWithFullMetadata: id, x, y, z, then saveAdditional).
    pub fn container_tag(&self, p: [i32; 3], name: &str, id: &str, slots: Option<&[Slot]>) -> N {
        let mut e = comp(vec![("id", N::Str(id.into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2]))]);
        self.container_keys(p, name, slots, &mut e);
        e
    }
    /// AbstractFurnaceBlockEntity.setRecipeUsed after a smelt (serverTick: burn succeeded).
    pub fn furnace_recipe_used(&mut self, c: [i32; 3], block: &str, input: &str) {
        let Some((id, _)) = furnace_kind(block).and_then(|k| cooking_recipe(k, input)) else { return };
        let v = self.keys.rec_used.entry(c).or_default();
        let id = format!("minecraft:{}", id);
        match v.iter_mut().find(|e| e.0 == id) { Some(e) => e.1 += 1, None => v.push((id, 1)) }
    }
    /// FurnaceResultSlot.checkTakeAchievements -> awardUsedRecipesAndPopExperience: per recipe used, createExperience(count x experience,
    /// the fraction rounded up with Math.random) at the player's position; recipesUsed cleared.
    pub fn furnace_taken(&mut self, pi: usize, c: [i32; 3]) {
        let Some(used) = self.keys.rec_used.remove(&c) else { return };
        let pos = self.players[pi].pos;
        for (id, n) in used {
            let Some(f) = recipe_xp(&id) else { continue };
            let x = n as f32 * f;
            let mut j = x.floor() as i32;
            let g = x - x.floor();
            // Math.random(): unseeded in vanilla; the server's own generator stands in
            if g != 0.0 && ((self.rand() >> 11) as f64 / (1u64 << 53) as f64) < g as f64 { j += 1; }
            self.award_xp(pos, j);
        }
    }
    /// RecipesUsed of a loaded furnace (AbstractFurnaceBlockEntity.loadAdditional).
    pub fn load_recipes_used(&mut self, c: [i32; 3], e: &N) {
        let Some(N::Comp(v)) = e.get("RecipesUsed") else { return };
        let v: Vec<(String, i32)> = v.iter().map(|(k, n)| (k.clone(), n.int() as i32)).collect();
        if v.is_empty() { self.keys.rec_used.remove(&c); } else { self.keys.rec_used.insert(c, v); }
    }
}

/// The effects an arrow's pickup item gives on a hit (Arrow.doPostHurtEffects): the potion's at max(duration / 8, 1), then custom_effects.
pub fn arrow_effects(it: &Item) -> Vec<Inst> {
    let mut v: Vec<Inst> = super::mob::potion::of_item(it).map_or(vec![], |p| p.effects.iter().map(|e| Inst::new(e.0, (e.1 / 8).max(1), e.2)).collect());
    if let Some(t) = it.c.extra.iter().find(|e| e.0 == "potion_contents").and_then(|e| super::save_ents::snbt(&e.1)) {
        for e in t.get("custom_effects").map_or(&[][..], |l| l.list()) { if let Some(i) = super::save_ents::effect_read(e) { v.push(i); } }
    }
    v
}
/// MobEffectInstance.CODEC with Details' optional fields left out at their defaults (amplifier 0, duration 0, ambient false,
/// show_particles true, show_icon = show_particles), as SNBT.
fn effect_snbt(i: &Inst) -> String {
    let mut f = vec![format!("id:\"{}\"", crate::anvil_save::ns(i.eff.name()))];
    if i.amp != 0 { f.push(format!("amplifier:{}b", i.amp)); }
    if i.dur != 0 { f.push(format!("duration:{}", i.dur)); }
    if i.ambient { f.push("ambient:1b".into()); }
    if !i.visible { f.push("show_particles:0b".into()); }
    if i.icon != i.visible { f.push(format!("show_icon:{}b", i.icon as u8)); }
    format!("{{{}}}", f.join(","))
}

/// PotionContents.CODEC of a parsed potion_contents component (the full form or a bare potion id): potion, custom_color, custom_effects, as
/// typed SNBT for Comps.extra (items.rs keeps it; ItemStack.save writes it back).
pub fn potion_snbt(v: &Nbt) -> String {
    if let Some(p) = v.str() { return format!("{{potion:\"{}\"}}", crate::anvil_save::ns(super::items::bare(p))); }
    let mut f = vec![];
    if let Some(p) = v.get("potion").and_then(|x| x.str()) { f.push(format!("potion:\"{}\"", crate::anvil_save::ns(super::items::bare(p)))); }
    if let Some(c) = v.get("custom_color") { f.push(format!("custom_color:{}", c.num() as i64 as i32)); }
    if let Some(Nbt::List(l)) = v.get("custom_effects") {
        let fx: Vec<String> = l.iter().filter_map(|e| {
            let eff = super::effect::Eff::of(e.get("id")?.str()?)?;
            let g = |k: &str, d: f64| e.get(k).map_or(d, |x| x.num());
            let vis = g("show_particles", 1.0) != 0.0;
            Some(effect_snbt(&Inst::full(eff, g("duration", 0.0) as i32, g("amplifier", 0.0) as i32, g("ambient", 0.0) != 0.0, vis, g("show_icon", if vis { 1.0 } else { 0.0 }) != 0.0)))
        }).collect();
        f.push(format!("custom_effects:[{}]", fx.join(",")));
    }
    format!("{{{}}}", f.join(","))
}

impl Server {
    /// What saving a mob does to it before its tag is written (AbstractVillager.addAdditionalSaveData's getOffers: a villager whose offers
    /// were never asked for makes them now, Villager.updateTrades on its own random). Called before every save and every DT dump.
    pub fn presave(&mut self) {
        for m in self.ents.mobs.iter_mut().flatten() { if m.vil.is_some() && m.vil.as_ref().map_or(false, |v| v.offers.is_none()) { super::mob::villager::trades::get_offers(m); } }
    }
    /// AbstractArrow.getPickupItemStackOrigin: a dispensed arrow's own item, a trident, or a plain arrow carrying a mob arrow's custom effects.
    pub fn arrow_item(&self, a: &super::mob::arrow::Arrow) -> Item {
        if let Some((_, it)) = self.ents.disp.arrows.get(&a.id) { return it.clone(); }
        if a.trident { return Item::new("trident", 1); }
        let mut it = Item::new("arrow", 1);
        if !a.fx.is_empty() { it.c.extra.push(("potion_contents".into(), format!("{{custom_effects:[{}]}}", a.fx.iter().map(effect_snbt).collect::<Vec<_>>().join(",")))); }
        it
    }
    /// Arrow.tick after AbstractArrow.tick: an arrow with a potion in the ground for 600 ticks (inGroundTime: `life` counts the same ticks
    /// while it stays in) gets a plain arrow as its pickup item, so its effects are gone (broadcastEntityEvent 0: particles only).
    pub fn arrow_in_ground(&mut self, i: usize) {
        let Some(a) = self.ents.arrows.get(i) else { return };
        if !a.in_ground || a.trident || a.life < 600 { return; }
        let id = a.id;
        let potion = match self.ents.disp.arrows.get(&id) { Some((_, it)) => it.c.extra.iter().any(|e| e.0 == "potion_contents"), None => !a.fx.is_empty() };
        if !potion { return; }
        self.ents.arrows[i].fx.clear();
        if let Some(e) = self.ents.disp.arrows.get_mut(&id) { e.1 = Item::new("arrow", 1); }
    }
    /// AbstractArrow.readAdditionalSaveData of a loaded arrow (id): pickup and item (the effects from the item), the owner's UUID kept when
    /// no loaded entity has it.
    pub fn arrow_loaded(&mut self, id: i32, t: &N) {
        let d = self.d.clone();
        let pickup = t.get("pickup").map_or(0, |v| v.int()) as u8;
        let item = t.get("item").and_then(|e| Item::from_nbt(&super::saved::to_item_nbt(e), &d));
        let Some(i) = self.ents.arrows.iter().position(|a| a.id == id) else { return };
        if let Some(it) = item {
            self.ents.arrows[i].fx = arrow_effects(&it);
            // a mob's arrow (pickup DISALLOWED, an arrow or trident) is rebuilt from its effects (arrow_item); the others keep their item
            if pickup != 0 || (it.id != "arrow" && it.id != "trident") { self.ents.disp.arrows.insert(id, (pickup, it)); }
        }
        if self.ents.arrows[i].owner.is_none() { if let Some(u) = uuid_ints_read(t.get("Owner")) { self.keys.owners.insert(id, u); } }
        if let Some(w) = t.get("weapon").and_then(|e| Item::from_nbt(&super::saved::to_item_nbt(e), &d)) { self.keys.weapons.insert(id, w); }
    }
    /// Projectile.getOwner for an arrow whose owner was not loaded: found by UUID once it is.
    pub fn arrow_owner_resolve(&mut self, i: usize) {
        let Some(id) = self.ents.arrows.get(i).map(|a| a.id) else { return };
        let Some(&u) = self.keys.owners.get(&id) else { return };
        if let Some(o) = self.entity_by_uuid(u) { self.ents.arrows[i].owner = Some(o); self.keys.owners.remove(&id); }
    }
}
fn uuid_ints_read(n: Option<&N>) -> Option<u128> { match n? { N::Ints(v) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None } }

/// Entity.load of the summon command's tag: readAdditionalSaveData's getAttribute calls (Zombie.setBaby, Piglin.setBaby make the movement
/// speed instance; the other types make none there).
pub fn summon_load(m: &mut Mob) {
    if super::mob::undead::zombie_like(m.kind) || m.kind == Kind::Piglin { m.a.speed.touch(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The recipe ids the real server wrote (hp_hopper_furnace: minecraft:iron_ingot_from_smelting_raw_iron) and the per-type lookup.
    #[test]
    fn sv2_cooking_recipe_ids() {
        assert_eq!(cooking_recipe(0, "raw_iron"), Some(("iron_ingot_from_smelting_raw_iron", 0.7)));
        assert_eq!(cooking_recipe(1, "raw_iron"), Some(("iron_ingot_from_blasting_raw_iron", 0.7)));
        assert_eq!(cooking_recipe(2, "potato").map(|r| r.0), Some("baked_potato_from_smoking"));
        assert_eq!(cooking_recipe(0, "oak_log").map(|r| r.0), Some("charcoal"));
        assert_eq!(cooking_recipe(1, "potato"), None);
        assert_eq!(recipe_xp("minecraft:baked_potato"), Some(0.35));
    }
    fn be_at(s: &Server, p: [i32; 3]) -> N {
        let t = s.chunk_tag(p[0] >> 4, p[2] >> 4, super::super::dims::OVERWORLD, None);
        t.get("block_entities").map_or(&[][..], |l| l.list()).iter().find(|e| e.get("x").map(|v| v.int()) == Some(p[0] as i64) && e.get("y").map(|v| v.int()) == Some(p[1] as i64) && e.get("z").map(|v| v.int()) == Some(p[2] as i64)).cloned().expect("block entity")
    }
    fn keys(e: &N) -> Vec<String> { let mut v: Vec<String> = if let N::Comp(c) = e { c.iter().map(|x| x.0.clone()).collect() } else { vec![] }; v.sort(); v }
    fn dtw() -> Server { super::super::dt::world(super::super::tests::d()) }

    /// A placed container the server holds no Items for saves vanilla's new block entity: chests, barrels, droppers an empty Items list; a
    /// shulker box none (saveAllItems with false); every block entity keepPacked (the real server's hp_hopper_chain / fl_waterlog dumps).
    #[test]
    fn sv2_new_containers_save_vanilla_keys() {
        let mut s = dtw();
        for (i, b) in ["chest", "barrel", "dropper", "dispenser", "shulker_box"].iter().enumerate() { s.command(&format!("setblock {} 0 1 minecraft:{}", i, b)); }
        for i in 0..4 { let e = be_at(&s, [i, 0, 1]); assert_eq!(keys(&e), ["Items", "id", "keepPacked", "x", "y", "z"], "{}", i); assert!(e.get("Items").map_or(false, |l| l.list().is_empty())); }
        assert_eq!(keys(&be_at(&s, [4, 0, 1])), ["id", "keepPacked", "x", "y", "z"]);
        // a filled shulker box writes its list
        s.command("item replace block 4 0 1 container.3 with minecraft:dirt 2");
        assert_eq!(be_at(&s, [4, 0, 1]).get("Items").map(|l| l.list().len()), Some(1));
    }
    /// HopperBlockEntity: TransferCooldown -1 when new; AbstractFurnaceBlockEntity: BurnTime, CookTime, CookTimeTotal 0 and an empty
    /// RecipesUsed (hp_hopper_furnace's step 0 on the real server).
    #[test]
    fn sv2_hopper_and_furnace_defaults() {
        let mut s = dtw();
        s.command("setblock 1 0 1 minecraft:hopper"); s.command("setblock 2 0 1 minecraft:furnace");
        let h = be_at(&s, [1, 0, 1]);
        assert_eq!(keys(&h), ["Items", "TransferCooldown", "id", "keepPacked", "x", "y", "z"]);
        assert_eq!(h.get("TransferCooldown").map(|v| v.int()), Some(-1));
        let f = be_at(&s, [2, 0, 1]);
        assert_eq!(keys(&f), ["BurnTime", "CookTime", "CookTimeTotal", "Items", "RecipesUsed", "id", "keepPacked", "x", "y", "z"]);
        assert!(matches!(f.get("BurnTime"), Some(N::Short(0))) && matches!(f.get("CookTimeTotal"), Some(N::Short(0))));
        assert!(matches!(f.get("RecipesUsed"), Some(N::Comp(v)) if v.is_empty()));
    }
    /// setRecipeUsed on every smelt: a furnace fed raw iron and coal counts minecraft:iron_ingot_from_smelting_raw_iron once per ingot,
    /// keeps CookTimeTotal 200 after the input is used up, and loads RecipesUsed back.
    #[test]
    fn sv2_furnace_recipes_used() {
        let mut s = dtw();
        s.command("setblock 2 0 1 minecraft:furnace");
        s.command("item replace block 2 0 1 container.0 with minecraft:raw_iron 2");
        s.command("item replace block 2 0 1 container.1 with minecraft:coal 1");
        for _ in 0..420 { s.tick(); }
        let f = be_at(&s, [2, 0, 1]);
        let Some(N::Comp(used)) = f.get("RecipesUsed") else { panic!("RecipesUsed") };
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].0, "minecraft:iron_ingot_from_smelting_raw_iron");
        assert_eq!(used[0].1.int(), 2);
        assert_eq!(f.get("CookTimeTotal").map(|v| v.int()), Some(200));
        let mut t = dtw();
        t.load_recipes_used([2, 0, 1], &f);
        assert_eq!(t.keys.rec_used.get(&[2, 0, 1]).map(|v| v.clone()), Some(vec![("minecraft:iron_ingot_from_smelting_raw_iron".to_string(), 2)]));
        s.drop_be([2, 0, 1]);
        assert!(s.keys.rec_used.is_empty());
    }
    fn arrow_tags(s: &Server) -> Vec<N> { s.more_entity_tags().into_iter().map(|x| x.1).filter(|t| t.get("id").map(|v| v.str()) == Some("minecraft:arrow")).collect() }
    /// A dispensed tipped arrow keeps its tipped_arrow item with potion_contents (Arrow: the potion lives in the pickup item); its effects on
    /// a hit are the potion's at duration / 8; 600 ticks in the ground make it a plain arrow (Arrow.tick).
    #[test]
    fn sv2_tipped_arrow_keeps_potion() {
        let mut s = dtw();
        s.command("setblock 1 0 2 minecraft:dispenser[facing=east]");
        s.command("fill 6 0 0 6 3 4 minecraft:stone");
        s.command("item replace block 1 0 2 container.0 with minecraft:tipped_arrow[potion_contents={potion:\"minecraft:slowness\"}] 1");
        s.command("setblock 0 0 2 minecraft:redstone_block");
        for _ in 0..10 { s.tick(); }
        let t = arrow_tags(&s);
        assert_eq!(t.len(), 1);
        let it = t[0].get("item").expect("item");
        assert_eq!(it.get("id").map(|v| v.str()), Some("minecraft:tipped_arrow"));
        let pc = it.get("components").and_then(|c| c.get("minecraft:potion_contents")).expect("potion_contents");
        assert_eq!(pc.get("potion").map(|v| v.str()), Some("minecraft:slowness"));
        assert!(matches!(t[0].get("pickup"), Some(N::Byte(1))));
        let fx = &s.ents.arrows[0].fx;
        assert!(fx.len() == 1 && fx[0].dur == 1800 / 8);
        for _ in 0..620 { s.tick(); }
        let t = arrow_tags(&s);
        assert_eq!(t[0].get("item").and_then(|i| i.get("id")).map(|v| v.str()), Some("minecraft:arrow"));
        assert!(t[0].get("item").and_then(|i| i.get("components")).is_none());
        assert!(s.ents.arrows[0].fx.is_empty());
    }
    /// A stray's arrow saves a plain arrow with custom_effects (Arrow.addEffect), read back as the same effect; an arrow loaded before its
    /// owner keeps the owner's UUID (saved again) and finds the owner once it is there (Projectile.getOwner).
    #[test]
    fn sv2_mob_arrow_effects_and_lazy_owner() {
        let mut s = dtw();
        let owner: u128 = 0x1234_5678_9abc_def0_1111_2222_3333_4444;
        let tag = comp(vec![("id", N::Str("minecraft:arrow".into())), ("Pos", N::List(vec![N::Double(2.5), N::Double(0.0), N::Double(2.5)])), ("Owner", N::Ints(vec![0x1234_5678, 0x9abc_def0u32 as i32, 0x1111_2222, 0x3333_4444])),
            ("pickup", N::Byte(0)), ("inGround", N::Byte(1)),
            ("item", comp(vec![("id", N::Str("minecraft:arrow".into())), ("count", N::Int(1)), ("components", comp(vec![("minecraft:potion_contents", comp(vec![("custom_effects", N::List(vec![comp(vec![("id", N::Str("minecraft:slowness".into())), ("duration", N::Int(600))])]))]))]))]))]);
        s.load_more_entity(&tag);
        assert_eq!(s.ents.arrows.len(), 1);
        assert!(s.ents.arrows[0].owner.is_none());
        assert!(s.ents.arrows[0].fx.len() == 1 && s.ents.arrows[0].fx[0].dur == 600);
        let t = arrow_tags(&s);
        assert!(matches!(t[0].get("Owner"), Some(N::Ints(v)) if v[0] == 0x1234_5678));
        let ce = t[0].get("item").and_then(|i| i.get("components")).and_then(|c| c.get("minecraft:potion_contents")).and_then(|p| p.get("custom_effects")).expect("custom_effects");
        assert_eq!(ce.list()[0].get("duration").map(|v| v.int()), Some(600));
        assert!(ce.list()[0].get("amplifier").is_none());
        let id = super::super::mob::spawn::summon(&mut s, Kind::Skeleton, [8.5, 0.0, 8.5]);
        if let Some(m) = s.ents.get_mut(id) { m.uuid = owner; }
        s.arrow_owner_resolve(0);
        assert_eq!(s.ents.arrows[0].owner, Some(id));
        assert!(s.keys.owners.is_empty());
    }
    /// Mth.atan2 with the JVM's ASIN_TAB / COS_TAB: bits of the Java method for four inputs (JDK 21, the code of Mth copied).
    #[test]
    fn sv2_mth_atan2_matches_java() {
        let at = super::super::mob::atan2;
        for (y, x, bits) in [(0.2, 0.98, 4596421187665464806i64), (0.9, 0.3, 4608304020715660216), (-0.05, 1.1, -4636665021923310424), (0.3, 0.04, 4609156094186578483)] {
            assert_eq!(at(y, x).to_bits() as i64, bits, "{} {}", y, x);
        }
    }
    /// Zombie.readAdditionalSaveData -> setBaby(false) -> getAttribute(MOVEMENT_SPEED): a summoned zombie saves the movement speed instance
    /// before its first tick (mob_zombie's step 1 on the real server); a summoned skeleton does not.
    #[test]
    fn sv2_summoned_zombie_saves_speed() {
        let mut s = dtw();
        s.command("summon minecraft:zombie 4.5 0 4.5"); s.command("summon minecraft:skeleton 8.5 0 4.5");
        let tags = s.more_entity_tags();
        let ids = |ty: &str| -> Vec<String> { tags.iter().map(|x| &x.1).filter(|t| t.get("id").map(|v| v.str()) == Some(ty)).flat_map(|t| t.get("attributes").map_or(vec![], |l| l.list().iter().map(|a| a.get("id").map_or(String::new(), |v| v.str().to_string())).collect())).collect() };
        assert!(ids("minecraft:zombie").contains(&"minecraft:generic.movement_speed".to_string()));
        assert!(!ids("minecraft:skeleton").contains(&"minecraft:generic.movement_speed".to_string()));
    }
}
