//! Unit SV2: the keys vanilla 1.21.1 saves that the server's own state did not give (docs/proposed/fabric-engine/unit-SV2.md), measured by
//! the differential test in strict mode (scripts/dt/compare.py STRICT=1).
//! - Container block entities: BaseContainerBlockEntity / RandomizableContainerBlockEntity.saveAdditional with ContainerHelper.saveAllItems
//!   (chests, barrels, dispensers, droppers, hoppers, furnaces, crafters always write `Items`, even empty; shulker boxes only a non-empty
//!   list: saveAllItems(tag, items, false)); HopperBlockEntity `TransferCooldown` (cooldownTime, -1 at first); AbstractFurnaceBlockEntity
//!   `BurnTime`, `CookTime`, `CookTimeTotal` (shorts, 0 at first) and `RecipesUsed` (recipesUsed: recipe id -> count, setRecipeUsed on every
//!   smelt, cleared by awardUsedRecipesAndPopExperience when a player takes the result); a container block the server holds no state for yet
//!   (placed, never filled) saves the same defaults; LevelChunk.getBlockEntityNbtForSaving adds `keepPacked` false.
//! - The summon command's tag load (Entity.load -> readAdditionalSaveData): Zombie (and its subclasses) and Piglin call setBaby, whose
//!   getAttribute(MOVEMENT_SPEED) makes the instance, so AttributeMap.save writes it from the first dump on.
use super::items::Slot;
use super::mob::{Kind, Mob};
use super::Server;
use crate::nbt::{comp, N};
use std::collections::HashMap;

/// AbstractFurnaceBlockEntity.recipesUsed of every furnace, blast furnace and smoker (Object2IntOpenHashMap; insertion order here).
#[derive(Default)]
pub struct Keys { pub rec_used: HashMap<[i32; 3], Vec<(String, i32)>> }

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
