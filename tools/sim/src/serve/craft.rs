//! Crafting and smelting. The result slot of the 2x2 grid (InventoryMenu) and of the crafting table (CraftingMenu) is what RecipeManager finds
//! for the grid (ShapedRecipe with its mirror, ShapelessRecipe; data-1.21.1.json `s` / `i`, one entry per ingredient alternative); taking it
//! (ResultSlot.onTake) uses one of each ingredient and gives the crafting remainders back. Furnaces follow AbstractFurnaceBlockEntity.serverTick.
use super::items::{Item, Slot};
use super::Server;
use crate::data::Data;
use crate::json::J;
use crate::sim::Sim;

/// RecipeManager.getRecipeFor(CRAFTING, CraftingInput): the result for a `w` x `w` grid (row-major). CraftingInput trims the grid to the
/// bounding box of its filled cells; a shaped pattern (trimmed the same way) matches it as it is or mirrored (ShapedRecipePattern.matches);
/// a shapeless recipe matches the same multiset of items. Components are not compared (Ingredient tests the item).
pub fn craft(d: &Data, grid: &[Slot], w: usize) -> Option<Item> {
    let filled: Vec<usize> = (0..grid.len()).filter(|&i| grid[i].is_some()).collect();
    if filled.is_empty() { return None; }
    let (r0, r1) = (filled.iter().map(|i| i / w).min()?, filled.iter().map(|i| i / w).max()?);
    let (c0, c1) = (filled.iter().map(|i| i % w).min()?, filled.iter().map(|i| i % w).max()?);
    let (h, cw) = (r1 - r0 + 1, c1 - c0 + 1);
    let at = |r: usize, c: usize| grid[(r0 + r) * w + c0 + c].as_ref().map_or("", |i| i.id.as_str());
    let mut have: Vec<&str> = filled.iter().map(|&i| grid[i].as_ref().map_or("", |x| x.id.as_str())).collect();
    have.sort_unstable();
    for rec in &d.recipes {
        if !rec.shape.is_empty() {
            let pat = trim(&rec.shape);
            if pat.len() != h || pat.first().map_or(0, |r| r.len()) != cw { continue; }
            let fits = |mirror: bool| (0..h).all(|r| (0..cw).all(|c| pat[r].get(if mirror { cw - 1 - c } else { c }).map_or("", |s| s.as_str()) == at(r, c)));
            if fits(false) || fits(true) { return Some(Item::new(&rec.result, rec.count)); }
        } else if !rec.ingr.is_empty() && rec.ingr.len() == have.len() {
            let mut want: Vec<&str> = rec.ingr.iter().map(|s| s.as_str()).collect();
            want.sort_unstable();
            if want == have { return Some(Item::new(&rec.result, rec.count)); }
        }
    }
    None
}
/// A pattern without its empty outer rows and columns.
fn trim(p: &[Vec<String>]) -> Vec<Vec<String>> {
    let w = p.iter().map(|r| r.len()).max().unwrap_or(0);
    let full = |r: usize, c: usize| p[r].get(c).map_or(false, |s| !s.is_empty());
    let rows: Vec<usize> = (0..p.len()).filter(|&r| (0..w).any(|c| full(r, c))).collect();
    let cols: Vec<usize> = (0..w).filter(|&c| (0..p.len()).any(|r| full(r, c))).collect();
    let (Some(&ra), Some(&rb), Some(&ca), Some(&cb)) = (rows.first(), rows.last(), cols.first(), cols.last()) else { return vec![] };
    (ra..=rb).map(|r| (ca..=cb).map(|c| p[r].get(c).cloned().unwrap_or_default()).collect()).collect()
}
/// Item.getCraftingRemainingItem: what a used ingredient leaves in the grid.
pub fn remainder(id: &str) -> Option<&'static str> {
    match id { "water_bucket" | "lava_bucket" | "milk_bucket" | "powder_snow_bucket" => Some("bucket"), "honey_bottle" | "dragon_breath" => Some("glass_bottle"), _ => None }
}

/// The furnace state of AbstractFurnaceBlockEntity: litTime, litDuration, cookingProgress, cookingTotalTime, and what the open menus were sent.
#[derive(Clone, Copy, Default)]
pub struct Furn { pub lit: i32, pub dur: i32, pub cook: i32, pub total: i32, sent: [i32; 4],
    /// The total came from a block entity tag (unit DT7): kept until a smelt or an emptied input sets it again (setItem(0) / serverTick).
    pub pin: bool }

const COLORS: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
/// The 1.21.1 smelting recipes (RecipeType.SMELTING: the furnace): result of an input item.
pub fn smelting(id: &str) -> Option<String> {
    if let Some(r) = blasting(id) { return Some(r); }
    if let Some(r) = smoking(id) { return Some(r); }
    let s = |r: &str| Some(r.to_string());
    match id {
        "sand" | "red_sand" => return s("glass"), "cobblestone" => return s("stone"), "cobbled_deepslate" => return s("deepslate"), "stone" => return s("smooth_stone"),
        "sandstone" => return s("smooth_sandstone"), "red_sandstone" => return s("smooth_red_sandstone"), "quartz_block" => return s("smooth_quartz"), "basalt" => return s("smooth_basalt"),
        "clay_ball" => return s("brick"), "netherrack" => return s("nether_brick"), "clay" => return s("terracotta"), "wet_sponge" => return s("sponge"),
        "chorus_fruit" => return s("popped_chorus_fruit"), "cactus" => return s("green_dye"), "sea_pickle" => return s("lime_dye"),
        "stone_bricks" => return s("cracked_stone_bricks"), "nether_bricks" => return s("cracked_nether_bricks"), "polished_blackstone_bricks" => return s("cracked_polished_blackstone_bricks"),
        "deepslate_bricks" => return s("cracked_deepslate_bricks"), "deepslate_tiles" => return s("cracked_deepslate_tiles"),
        _ => {}
    }
    // logs_that_burn: the overworld logs and woods, stripped or not, give charcoal
    let wood = (id.ends_with("_log") || id.ends_with("_wood")) && !id.contains("crimson") && !id.contains("warped");
    if wood { return s("charcoal"); }
    // coloured terracotta -> glazed terracotta
    if let Some(c) = id.strip_suffix("_terracotta") { if COLORS.contains(&c) { return Some(format!("{}_glazed_terracotta", c)); } }
    None
}
/// RecipeType.BLASTING: the ores, raw metals and ancient debris, and the iron, gold and chain tools and armour that melt to nuggets.
pub fn blasting(id: &str) -> Option<String> {
    let s = |r: &str| Some(r.to_string());
    let metal = |p: &str| matches!(id.strip_prefix(p), Some("pickaxe" | "shovel" | "axe" | "hoe" | "sword" | "helmet" | "chestplate" | "leggings" | "boots" | "horse_armor"));
    match id {
        "raw_iron" | "iron_ore" | "deepslate_iron_ore" => s("iron_ingot"), "raw_gold" | "gold_ore" | "deepslate_gold_ore" | "nether_gold_ore" => s("gold_ingot"),
        "raw_copper" | "copper_ore" | "deepslate_copper_ore" => s("copper_ingot"), "coal_ore" | "deepslate_coal_ore" => s("coal"), "diamond_ore" | "deepslate_diamond_ore" => s("diamond"),
        "emerald_ore" | "deepslate_emerald_ore" => s("emerald"), "lapis_ore" | "deepslate_lapis_ore" => s("lapis_lazuli"), "redstone_ore" | "deepslate_redstone_ore" => s("redstone"),
        "nether_quartz_ore" => s("quartz"), "ancient_debris" => s("netherite_scrap"),
        _ if metal("iron_") => s("iron_nugget"),
        _ if metal("golden_") => s("gold_nugget"),
        "chainmail_helmet" | "chainmail_chestplate" | "chainmail_leggings" | "chainmail_boots" => s("iron_nugget"),
        _ => None,
    }
}
/// RecipeType.SMOKING: the raw foods and kelp.
pub fn smoking(id: &str) -> Option<String> {
    Some(match id { "beef" => "cooked_beef", "porkchop" => "cooked_porkchop", "chicken" => "cooked_chicken", "mutton" => "cooked_mutton", "rabbit" => "cooked_rabbit", "cod" => "cooked_cod",
        "salmon" => "cooked_salmon", "potato" => "baked_potato", "kelp" => "dried_kelp", _ => return None }.to_string())
}
/// AbstractFurnaceBlockEntity: the recipe of furnace type `kind` (0 furnace, 1 blast furnace, 2 smoker) for an input item and its cooking time
/// (the recipe's: 200 smelting, 100 blasting and smoking). Also AbstractFurnaceMenu.canSmelt, which asks the menu's own recipe type.
pub fn cooking(kind: u8, id: &str) -> Option<(String, i32)> {
    match kind { 1 => blasting(id).map(|r| (r, 100)), 2 => smoking(id).map(|r| (r, 100)), _ => smelting(id).map(|r| (r, 200)) }
}
fn recipe(block: &str, input: &str) -> Option<(String, i32)> {
    cooking(match block { "blast_furnace" => 1, "smoker" => 2, _ => 0 }, input)
}

impl Server {
    /// A block-entity ticker of the level's list that the server owns (level.rs Step::Ticker), at its place in Level.tickBlockEntities:
    /// furnaces, blast furnaces and smokers, hoppers (hopper.rs); the other ticking block entities do nothing yet.
    pub fn tick_block_entity(&mut self, c: [i32; 3]) {
        match self.name_at(c).as_str() { "furnace" | "blast_furnace" | "smoker" => self.tick_furnace(c), "hopper" => self.hopper_tick(c), "beehive" | "bee_nest" => self.bee_hive_tick(c), "sculk_catalyst" => self.catalyst_be_tick(c), "end_gateway" => self.gateway_tick(c), "crafter" => self.crafter_tick(c),
            "brewing_stand" => self.brew_tick(c), "campfire" | "soul_campfire" => self.campfire_tick(c), "jukebox" => self.jukebox_tick(c), _ => {} }   // unit DT9
    }
    /// AbstractFurnaceBlockEntity.serverTick of a furnace, blast furnace or smoker with Items: burn down, light from the fuel slot when the
    /// input can be smelted (the fuel's remainder, a bucket, stays), cook one tick, smelt at the total; unlit, the progress falls back 2 a tick;
    /// the block's `lit` follows (setBlock flags 3); the four values go to the players who have the menu open (ClientboundContainerSetDataPacket).
    fn tick_furnace(&mut self, c: [i32; 3]) {
        {
            let name = self.name_at(c);
            let Some(mut v) = self.bes.get(&c).cloned() else { return };
            let mut f = self.furn.get(&c).copied().unwrap_or_default();
            let rec = v[0].as_ref().and_then(|i| recipe(&name, &i.id));
            // cookingTotalTime: getTotalCookTime when the input changes (setItem) or a smelt ends, so it stays when the input is used up
            // (unit SV2); a total loaded from a block tag stays until its smelt ends or the input goes (unit DT7)
            if v[0].is_none() { f.pin = false; }
            if !f.pin { if let Some(r) = rec.as_ref() { f.total = r.1; } }
            let can = rec.as_ref().map_or(false, |(r, _)| v[2].as_ref().map_or(true, |o| o.id == *r && o.c == Default::default() && o.n < o.max(&self.d)));
            let was = f.lit > 0;
            if f.lit > 0 { f.lit -= 1; }
            if f.lit > 0 || (v[0].is_some() && v[1].is_some()) {
                if f.lit == 0 && can {
                    // the fuel: burn time per AbstractFurnaceBlockEntity.getFuel, halved in a blast furnace or smoker
                    let fuel = v[1].as_ref().map_or(0.0, |i| Sim::fuel_value(&i.id)) as i32 / if name == "furnace" { 1 } else { 2 };
                    f.lit = fuel; f.dur = fuel;
                    if f.lit > 0 { if let Some(mut x) = v[1].take() { let rem = remainder(&x.id); x.n -= 1; v[1] = if x.n > 0 { Some(x) } else { rem.map(|r| Item::new(r, 1)) }; } }
                }
                if f.lit > 0 && can {
                    f.cook += 1;
                    if f.cook == f.total || (!f.pin && f.cook > f.total) {
                        f.cook = 0; f.pin = false;
                        if let Some((r, _)) = rec.as_ref() {
                            v[2] = Some(match v[2].take() { Some(o) => o.with(o.n + 1), None => Item::new(r, 1) });
                            if let Some(i) = v[0].as_ref() { let i = i.id.clone(); self.furnace_recipe_used(c, &name, &i); }
                            if let Some(mut x) = v[0].take() { x.n -= 1; if x.n > 0 { v[0] = Some(x); } }
                        }
                    }
                } else { f.cook = 0; }
            } else if f.cook > 0 { f.cook = (f.cook - 2).clamp(0, f.total); }
            if was != (f.lit > 0) { if let Some(b) = self.s.blk(c[0], c[1], c[2]) {
                let mut kv = self.d.props_of_state(b);
                if let Some(e) = kv.iter_mut().find(|e| e.0 == "lit") { e.1 = (f.lit > 0).to_string(); }
                if let Some(st) = self.d.state_of(&name, &kv) { crate::redstone::level_set(&mut self.s, c, st, 3); }
            } }
            if self.bes.get(&c) != Some(&v) { if let Some(b) = self.be(c) { *b = v; } }
            let now = [f.lit, f.dur, f.cook, f.total];
            if now != f.sent {
                let sent = f.sent;
                f.sent = now;
                for pi in 0..self.players.len() {
                    let Some(id) = self.players[pi].open.as_ref().filter(|o| o.cells.first() == Some(&c)).map(|o| o.id) else { continue };
                    for k in 0..4 { if now[k] != sent[k] { self.send(pi, "craft_progress_bar", J::o(vec![("windowId", J::n(id)), ("property", J::n(k as f64)), ("value", J::n(now[k]))])); } }
                }
            }
            if f.lit == 0 && f.cook == 0 && f.dur == 0 && f.total == 0 && !f.pin { self.furn.remove(&c); } else { self.furn.insert(c, f); }
        }
    }
    /// The furnace values to a player who just opened its menu (AbstractContainerMenu.sendAllDataToRemote).
    pub fn furnace_data(&mut self, pi: usize, c: [i32; 3], id: u8) {
        let f = self.furn.get(&c).copied().unwrap_or_default();
        let total = if self.name_at(c) == "furnace" { 200 } else { 100 };
        for (k, v) in [f.lit, f.dur, f.cook, if f.total > 0 { f.total } else { total }].into_iter().enumerate() {
            self.send(pi, "craft_progress_bar", J::o(vec![("windowId", J::n(id)), ("property", J::n(k as f64)), ("value", J::n(v))]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid(w: usize, cells: &[(usize, &str)]) -> Vec<Slot> { let mut g = vec![None; w * w]; for (i, n) in cells { g[*i] = Some(Item::new(n, 1)); } g }
    /// Shaped recipes anywhere in the grid and mirrored, shapeless ones in any order, nothing for a wrong pattern; the 2x2 grid cannot hold a
    /// 3-wide recipe.
    #[test]
    fn grid_matching_follows_shaped_and_shapeless_recipes() {
        let d = super::super::tests::d();
        let r = |g: &[Slot], w| craft(&d, g, w).map(|i| (i.id, i.n));
        assert_eq!(r(&grid(2, &[(0, "oak_log")]), 2), Some(("oak_planks".into(), 4)));
        assert_eq!(r(&grid(3, &[(8, "oak_log")]), 3), Some(("oak_planks".into(), 4)));
        assert_eq!(r(&grid(2, &[(0, "oak_planks"), (2, "oak_planks")]), 2), Some(("stick".into(), 4)));
        assert_eq!(r(&grid(3, &[(2, "coal"), (5, "stick")]), 3), Some(("torch".into(), 4)));
        assert_eq!(r(&grid(2, &[(0, "oak_planks"), (1, "oak_planks"), (2, "oak_planks"), (3, "oak_planks")]), 2), Some(("crafting_table".into(), 1)));
        // a pickaxe: three planks over two sticks; an axe and its mirror image
        let pick = grid(3, &[(0, "oak_planks"), (1, "oak_planks"), (2, "oak_planks"), (4, "stick"), (7, "stick")]);
        assert_eq!(r(&pick, 3), Some(("wooden_pickaxe".into(), 1)));
        let axe = grid(3, &[(0, "oak_planks"), (1, "oak_planks"), (3, "oak_planks"), (4, "stick"), (7, "stick")]);
        let axe_m = grid(3, &[(1, "oak_planks"), (2, "oak_planks"), (5, "oak_planks"), (4, "stick"), (7, "stick")]);
        assert_eq!((r(&axe, 3), r(&axe_m, 3)), (Some(("wooden_axe".into(), 1)), Some(("wooden_axe".into(), 1))));
        assert_eq!(r(&grid(3, &[(0, "oak_planks"), (4, "stick")]), 3), None);
        assert_eq!(r(&grid(2, &[(0, "stick"), (1, "stick"), (3, "dirt")]), 2), None);
    }
    /// The three recipe types: the furnace smelts everything (ores, food, logs, sand, glazed terracotta), the blast furnace only ores, raw metals and
    /// the metal tools and armour (to nuggets), the smoker only food; 200 ticks for smelting, 100 for the other two.
    #[test]
    fn furnace_recipe_types() {
        let c = |k: u8, i: &str| cooking(k, i);
        assert_eq!(c(0, "iron_ore"), Some(("iron_ingot".into(), 200)));
        assert_eq!(c(1, "iron_ore"), Some(("iron_ingot".into(), 100)));
        assert_eq!(c(1, "coal_ore"), Some(("coal".into(), 100)));
        assert_eq!(c(1, "golden_pickaxe"), Some(("gold_nugget".into(), 100)));
        assert_eq!(c(1, "chainmail_boots"), Some(("iron_nugget".into(), 100)));
        assert_eq!(c(1, "iron_nugget"), None);
        assert_eq!((c(1, "sand"), c(1, "beef"), c(1, "oak_log")), (None, None, None));
        assert_eq!(c(2, "kelp"), Some(("dried_kelp".into(), 100)));
        assert_eq!((c(2, "iron_ore"), c(2, "sand")), (None, None));
        assert_eq!(c(0, "beef"), Some(("cooked_beef".into(), 200)));
        assert_eq!(c(0, "stripped_birch_wood"), Some(("charcoal".into(), 200)));
        assert_eq!(c(0, "crimson_stem"), None);
        assert_eq!(c(0, "white_terracotta"), Some(("white_glazed_terracotta".into(), 200)));
        assert_eq!(c(0, "terracotta"), None);
        assert_eq!(c(0, "cobblestone"), Some(("stone".into(), 200)));
    }
}
