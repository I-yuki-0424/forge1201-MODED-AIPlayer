//! Digging as ServerPlayerGameMode counts it: handleBlockBreakAction (start, stop, abort), the delayed destroy of a dig stopped early, and
//! destroyBlock (the drops into the pack: the test worlds' auto-pickup; a shulker box keeps its contents; a container spills its own; the tool
//! takes damage).
use super::containers::{container_of, is_shulker};
use super::items::Item;
use super::Server;
use crate::data::Data;
use crate::json::J;

impl Server {
    /// Player.getDestroySpeed folded into Block.getDestroyProgress for player `pi` (all in f32 as the game does): the held tool and its Efficiency,
    /// a fifth with the eye in water (SUBMERGED_MINING_SPEED 0.2, no Aqua Affinity on the helmet) and a fifth off the ground. (progress per tick, the
    /// tool harvests it)
    pub fn progress(&self, pi: usize, bid: u16) -> Option<(f32, bool)> {
        let p = &self.players[pi];
        let held = p.held_item();
        let wet = self.eye_in_water(p.eye()) && p.inv[5].as_ref().map_or(true, |hm| hm.level("aqua_affinity") == 0);
        destroy_progress(&self.d, bid, held.as_ref().map_or("", |i| i.id.as_str()), held.as_ref().map_or(0, |i| i.level("efficiency")), wet, p.ground)
    }
    /// Entity.updateFluidOnEyes -> isEyeInFluid(WATER): the fluid at the cell of eyeY - 0.11111111 reaches above that point (a source and a
    /// waterlogged block 8/9 high, flowing water (8 - level)/9, any water with water above is full).
    pub fn eye_in_water(&self, eye: [f64; 3]) -> bool {
        let d = eye[1] - 0.11111111f32 as f64;
        let c = [eye[0].floor() as i32, d.floor() as i32, eye[2].floor() as i32];
        let level_of = |c: [i32; 3]| -> Option<i32> {
            let b = self.s.blk(c[0], c[1], c[2])?;
            let n = &self.d.block(b).name;
            if n == "water" { return Some(self.d.prop_any(b, "level").and_then(|v| v.parse().ok()).unwrap_or(0)); }
            let wet = self.d.prop_any(b, "waterlogged").as_deref() == Some("true") || matches!(n.as_str(), "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column");
            if wet { Some(0) } else { None }
        };
        let Some(l) = level_of(c) else { return false };
        let h = if level_of([c[0], c[1] + 1, c[2]]).is_some() || l >= 8 { 1.0 } else { (8 - l) as f64 / 9.0 };
        c[1] as f64 + h > d
    }
    /// handlePlayerAction: digging (0 start, 2 stop, 1 abort), dropping from the selected slot (3 all, 4 one), swapping hands (6).
    pub fn dig_action(&mut self, pi: usize, q: &J) {
        let c = [q.get("x").i() as i32, q.get("y").i() as i32, q.get("z").i() as i32];
        match q.get("status").i() {
            s @ 0..=2 => { self.break_action(pi, c, s); self.ack(pi, q); }
            // DROP_ITEM / DROP_ALL_ITEMS (not for spectators): Inventory.removeFromSelected, the stack thrown (an item entity)
            3 | 4 => {
                let p = &mut self.players[pi];
                if p.gm == 3 { return; }
                let slot = 36 + p.held;
                if let Some(mut it) = p.inv[slot].take() {
                    let thrown = if q.get("status").i() == 3 { it.split(it.n) } else { it.split(1) };
                    if it.n > 0 { p.inv[slot] = Some(it); }
                    self.throw(pi, thrown);
                }
            }
            // 5: RELEASE_USE_ITEM (releaseUsingItem: eating stops), 6: SWAP_ITEM_WITH_OFFHAND (not for spectators)
            5 => self.players[pi].using = None,
            6 => { let p = &mut self.players[pi]; if p.gm != 3 { p.inv.swap(36 + p.held, 45); p.using = None; } }
            _ => {}
        }
    }
    /// ServerPlayerGameMode.handleBlockBreakAction. Out of reach (canInteractWithBlock(pos, 1.0)) nothing is sent at all; at or above the build
    /// height the block's state is sent back; START in creative breaks at once (destroyAndAck); in adventure and spectator mode
    /// (blockActionRestricted: no CanDestroy component) the state is sent back; in survival START records destroyProgressStart and, for a block
    /// that breaks within a tick, destroys it ("insta mine"), else starts the dig (an older dig's cell is sent back first); STOP matches
    /// destroyPos (kept after an abort) and destroys from 70 % progress, or delays the destroy to 100 %, sending nothing when it does neither;
    /// ABORT clears isDestroyingBlock only.
    fn break_action(&mut self, pi: usize, c: [i32; 3], s: i64) {
        if !self.players[pi].can_reach(c, 1.0) { return; }
        if c[1] >= crate::tile::MINY + crate::tile::HEIGHT { return self.block_update(pi, c); }
        let now = self.now;
        match s {
            0 => {
                let gm = self.players[pi].gm;
                if gm == 1 { return self.destroy_and_ack(pi, c); }
                if gm == 2 || gm == 3 { return self.block_update(pi, c); }
                self.players[pi].dig_last.1 = now;
                let bid = self.s.blk(c[0], c[1], c[2]);
                let air = bid.map_or(true, |b| self.d.block(b).name.ends_with("air"));
                // f = 1.0 for air; else the block's progress (an unbreakable block: 0)
                let f = if air { 1.0 } else { bid.and_then(|b| self.progress(pi, b)).map_or(0.0, |v| v.0) };
                if !air && f >= 1.0 { return self.destroy_and_ack(pi, c); }
                if let Some((old, _)) = self.players[pi].dig { self.block_update(pi, old); }
                self.players[pi].dig = Some((c, now));
                self.players[pi].dig_last.0 = c;
            }
            2 => {
                let (at, start) = self.players[pi].dig_last;
                if at != c { return; }
                let Some(bid) = self.s.blk(c[0], c[1], c[2]).filter(|&b| !self.d.block(b).name.ends_with("air")) else { return };
                let g = self.progress(pi, bid).map_or(0.0, |v| v.0) * (now - start + 1) as f32;
                if g >= 0.7 { self.players[pi].dig = None; self.destroy_and_ack(pi, c); }
                else if self.players[pi].delayed.is_none() { self.players[pi].dig = None; self.players[pi].delayed = Some((c, start)); }
            }
            _ => self.players[pi].dig = None,
        }
    }
    /// ServerPlayerGameMode.destroyAndAck: a refused destroy sends the cell's state back.
    fn destroy_and_ack(&mut self, pi: usize, c: [i32; 3]) { if !self.destroy(pi, c) { self.block_update(pi, c); } }
    /// ServerPlayerGameMode.tick: a delayed destroy breaks the block when its progress since the dig started reaches 100 %; else a dig whose block
    /// has gone to air ends.
    pub fn delayed_destroy(&mut self, pi: usize) {
        if let Some((c, start)) = self.players[pi].delayed {
            let Some(bid) = self.s.blk(c[0], c[1], c[2]).filter(|&b| !self.d.block(b).name.ends_with("air")) else { self.players[pi].delayed = None; return };
            let f = self.progress(pi, bid).map_or(0.0, |v| v.0) * (self.now - start + 1) as f32;
            if f >= 1.0 { self.players[pi].delayed = None; self.destroy(pi, c); }
        } else if let Some((c, _)) = self.players[pi].dig {
            if self.s.blk(c[0], c[1], c[2]).map_or(true, |b| self.d.block(b).name.ends_with("air")) { self.players[pi].dig = None; }
        }
    }
    /// ServerPlayerGameMode.destroyBlock: the block goes with the simulator's rules (supports, vines, water flowing in, falling blocks); in
    /// survival the tool harvests the drop and takes damage (Item.mineBlock); a shulker box drops itself with its contents (its loot table copies
    /// `container`; in creative only when not empty, ShulkerBoxBlock.playerWillDestroy); any other container spills its Items
    /// (Containers.dropContents). The test worlds run simple-autopickup 1.4.20: its ServerPlayerGameModeMixin opens a drop context around
    /// ServerPlayerGameMode.destroyBlock and its ServerLevelMixin (addFreshEntity -> ItemSpawnHook.beforeSpawn) gives every item entity spawned
    /// in that context without a thrower to the breaker: the block's drops AND a broken container's spilled Items go into the pack; what does
    /// not fit spawns as item entities at the cell (Block.popResource).
    pub fn destroy(&mut self, pi: usize, c: [i32; 3]) -> bool {
        let Some(bid) = self.s.blk(c[0], c[1], c[2]) else { return false };
        let name = self.d.block(bid).name.clone();
        if name.ends_with("air") { return false; }
        let creative = self.players[pi].creative();
        let held = self.players[pi].held_item().clone();
        let tool = held.as_ref().map_or(String::new(), |i| i.id.clone());
        if !can_attack_block(&tool, creative) { return false; }
        // Block.playerWillDestroy: GUARDED_BY_PIGLINS angers the piglins around (mob/piglin.rs)
        if super::mob::piglin::guarded(&name) { self.anger_nearby_piglins(pi, false); }
        // Block.playerWillDestroy: GameEvent.BLOCK_DESTROY (mob/boss/vibration.rs)
        let pl = self.player_liv(pi);
        self.game_event(super::mob::boss::vibration::Ge::BlockDestroy, [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5], Some(&pl), Some(bid));
        let harvest = break_progress(&self.d, bid, &tool, 0).map_or(false, |v| v.1);
        let hard = self.d.block(bid).hard;
        let contents = if container_of(&name).is_some() { self.drop_be(c) } else { vec![] };
        let partner = self.chest_partner(c);
        // the simulator's removal, with the tool in a scratch pack so its harvest rule sees it: what else is in the pack afterwards is the drop
        self.s.inv = vec![None; 36];
        if !tool.is_empty() { self.s.give(&tool, 1); }
        // TripWireBlock.playerWillDestroy: shears disarm the string first (flags 4), so its removal leaves the hooks unpowered (and their
        // calculateState writes the disarmed string back when they detach, as vanilla does)
        if name == "tripwire" && tool == "shears" { let u = crate::redstone::with(&self.d, bid, "disarmed", "true"); crate::redstone::level_set(&mut self.s, c, u, 4); }
        let mut ev = vec![];
        self.s.break_block_pub(c, &mut ev);
        // Level.removeBlock's result: LevelChunk.setBlockState returns null when the old state's onRemove left another block in the cell
        // (a tripwire's hooks write the disarmed string back), so destroyBlock skips Block.destroy and playerDestroy (no drops)
        let removed = self.s.blk(c[0], c[1], c[2]).map_or(true, |b| { let n = &self.d.block(b).name; n.ends_with("air") || matches!(n.as_str(), "water" | "lava") });
        let harvest = harvest && removed;
        let mut broke: Vec<Item> = if creative || !harvest { vec![] } else { self.s.held().into_iter().filter_map(|(n, k)| { let k = if n == tool { k.saturating_sub(1) } else { k }; if k > 0 { Some(Item::new(&n, k)) } else { None } }).collect() };
        self.s.inv = vec![None; 36];
        if let Some(pc) = partner { self.chest_single(pc); }
        let filled: Vec<(u8, Item)> = contents.iter().enumerate().filter_map(|(k, s)| s.clone().map(|it| (k as u8, it))).collect();
        let mut drops: Vec<Item> = vec![];
        if creative {
            if is_shulker(&name) { if !filled.is_empty() { let mut b = Item::new(&name, 1); b.c.container = filled; drops.push(b); } } else { drops.extend(filled.into_iter().map(|e| e.1)); }
        } else {
            // Containers.dropContents (onRemove), what broke with the block, then Block.playerDestroy -> dropResources: the block's loot table
            // (serve/loot.rs) in place of the simulator's own drop, with the tool as it was before mining (a shulker box copies its contents)
            if let Some(own) = self.d.block(bid).drops.first() { if let Some(i) = broke.iter().position(|d| &d.id == own) { if broke[i].n > 1 { broke[i].n -= 1; } else { broke.remove(i); } } }
            let shulker = is_shulker(&name);
            if !shulker { drops.extend(filled.iter().map(|e| e.1.clone())); }
            drops.extend(broke);
            if harvest {
                let this = Some(super::loot::EntInfo { ty: "player".into(), on_fire: false, mainhand: held.clone() });
                let be = if shulker { Some((filled, None)) } else { None };
                let loot = self.block_loot(c, bid, Some(held.clone().unwrap_or_else(|| Item::new("air", 0))), this, None, be);
                drops.extend(loot);
                // Block.spawnAfterBreak: the ores' experience (mob/xp.rs)
                self.block_experience(c, &name, &held);
                // InfestedBlock.spawnAfterBreak (mob/cave.rs)
                self.cave_after_break(c, &name, &held);
            }
        }
        if !creative {
            // Item.mineBlock (Tool.damagePerBlock) then, when the tool harvests it, Block.playerDestroy: Player.causeFoodExhaustion(0.005)
            self.wear(pi, tool_wear(&tool, hard as f32, &name));
            if harvest { self.exhaust(pi, super::food::EXH_MINE); }
        }
        let d = self.d.clone();
        for it in drops { if self.s.rt.pop_drops { self.pop(c, it); } else if let Some(left) = self.players[pi].add(it, &d) { self.pop(c, left); } }
        // BeehiveBlock.playerDestroy (mob/pet/bee.rs)
        if !creative { self.bee_hive_broken(pi, c, &name, &held); }
        true
    }
    /// ItemStack.hurtAndBreak on the held item: Unbreakable takes nothing, Unbreaking keeps each point with chance 1 / (level + 1); the item
    /// breaks at its max damage.
    pub fn wear(&mut self, pi: usize, points: u32) {
        if points == 0 { return; }
        let slot = 36 + self.players[pi].held;
        let Some(it) = self.players[pi].inv[slot].clone() else { return };
        let max = self.d.max_damage(&it.id);
        if max == 0 || it.c.unbreakable { return; }
        let ub = it.level("unbreaking") as u64;
        let mut kept = 0;
        for _ in 0..points { if ub == 0 || self.rand() % (ub + 1) == 0 { kept += 1; } }
        let mut it = it;
        it.c.damage += kept;
        self.players[pi].inv[slot] = if it.c.damage >= max { None } else { Some(it) };
    }
}
/// Item.canAttackBlock of the held item: swords, maces and tridents (`!player.isCreative()`) cannot break blocks in creative; the debug stick never
/// (it cycles a property instead).
pub fn can_attack_block(tool: &str, creative: bool) -> bool {
    if tool == "debug_stick" { return false; }
    !(creative && (tool.ends_with("_sword") || tool == "mace" || tool == "trident"))
}
/// Item.mineBlock: the durability a block costs the tool (the Tool component's damagePerBlock, only when the block's destroy speed is not 0):
/// 2 for swords, maces and tridents, 1 for pickaxes, axes, shovels and hoes; shears take 1 on every block that is not fire (ShearsItem.mineBlock);
/// anything else has no Tool component.
pub fn tool_wear(tool: &str, hardness: f32, block: &str) -> u32 {
    if tool == "shears" { return if matches!(block, "fire" | "soul_fire") { 0 } else { 1 }; }
    if hardness == 0.0 { return 0; }
    if tool.ends_with("_sword") || tool == "mace" || tool == "trident" { 2 }
    else if tool.ends_with("_pickaxe") || tool.ends_with("_axe") || tool.ends_with("_shovel") || tool.ends_with("_hoe") { 1 } else { 0 }
}

/// One tick's destroy progress of block `bid` with `tool` held ("" = the hand) and its Efficiency level (Block.getDestroyProgress; f32 as in the
/// game, so that `>= 0.7` and `>= 1.0` fall on the same tick): Player.getDestroySpeed (the tool's speed only on the blocks it is for, Efficiency
/// level^2 + 1 only on top of a speed above 1, x 0.2 with the eye in water, / 5 off the ground) / hardness / 30 when the tool harvests it, / 100
/// when not (a pickaxe-only block by hand breaks, slowly, and drops nothing). None for an unbreakable block.
pub fn destroy_progress(d: &Data, bid: u16, tool: &str, eff: i32, wet: bool, ground: bool) -> Option<(f32, bool)> {
    let b = d.block(bid);
    if !b.diggable || b.hard < 0.0 { return None; }
    if b.hard == 0.0 { return Some((f32::INFINITY, true)); }
    let harvest = match &b.harvest { None => true, Some(list) => !tool.is_empty() && list.iter().any(|x| x == tool) };
    let mut speed = tool_speed(b, tool);
    if speed > 1.0 && eff > 0 { speed += (eff * eff + 1) as f32; }
    if wet { speed *= 0.2; }
    if !ground { speed /= 5.0; }
    Some((speed / b.hard as f32 / if harvest { 30.0 } else { 100.0 }, harvest))
}
/// Tool.getMiningSpeed of the held item on block `b` (ItemStack.getDestroySpeed; 1 by hand or with no matching rule): the block's multiplier
/// for that tool. Unit h-ore: minecraft-data 1.21.1, from which the block table comes, files the 101 blocks of #needs_stone_tool,
/// #needs_iron_tool and #needs_diamond_tool (iron, copper, gold, diamond, lapis, redstone, emerald ores, their blocks, copper building blocks,
/// obsidian, ancient debris, the crafter ...) under the material `incorrect_for_wooden_tool` (the wooden tools' deniesDrops tag) instead of
/// mineable/pickaxe, so its multipliers are 2 for the four wooden tools and nothing else. In the game (VanillaBlockTagsProvider) every one of
/// them is in #mineable/pickaxe and in no other mineable tag, and a pickaxe's Tool is [deniesDrops(tier.getIncorrectBlocksForDrops()),
/// minesAndDrops(#mineable/pickaxe, tier.getSpeed())] (DiggerItem.createToolProperties -> Tier.createToolProperties): the deniesDrops rule
/// has no speed, so every pickaxe mines them at its tier's speed (Tiers: wood 2, stone 4, iron 6, diamond 8, netherite 9, gold 12) and
/// every other tool at 1. Without this a client with a stone pickaxe finished iron ore in 23 ticks, the server counted 1 / 3 / 30 per tick
/// (0.26 < 0.7 at STOP), sent the ore back and broke it by the delayed destroy at tick 90.
pub fn tool_speed(b: &crate::data::Block, tool: &str) -> f32 {
    if tool.is_empty() { return 1.0; }
    let mut keys: Vec<&str> = b.mult.iter().map(|m| m.0.as_str()).collect();
    keys.sort_unstable();
    if keys == ["wooden_axe", "wooden_hoe", "wooden_pickaxe", "wooden_shovel"] {
        return match tool { "wooden_pickaxe" => 2.0, "stone_pickaxe" => 4.0, "iron_pickaxe" => 6.0, "diamond_pickaxe" => 8.0, "netherite_pickaxe" => 9.0, "golden_pickaxe" => 12.0, _ => 1.0 };
    }
    b.mult.iter().find(|m| m.0 == tool).map(|m| m.1 as f32).unwrap_or(1.0)
}
/// destroy_progress on the ground and dry, as f64 (the value of the f32).
pub fn break_progress(d: &Data, bid: u16, tool: &str, eff: i32) -> Option<(f64, bool)> { destroy_progress(d, bid, tool, eff, false, true).map(|(p, h)| (p as f64, h)) }

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{cmd, q, world};
    use std::rc::Rc;
    fn d() -> Rc<Data> { Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap()) }
    fn names(a: &J) -> Vec<String> { a.get("out").arr().iter().map(|p| p.at(1).s().to_string()).collect() }
    /// Destroy progress as the server counts it: stone by hand breaks (7.5 s, no drop), with a wooden pickaxe in 1.15 s and drops; Efficiency only on
    /// the right tool; short grass at once; bedrock never.
    #[test]
    fn destroy_progress_follows_the_server() {
        let d = d();
        let (hand, h0) = break_progress(&d, d.bid("stone"), "", 0).unwrap();
        assert!(!h0 && ((1.0 / hand).ceil() as i64) == 150);
        let (pick, h1) = break_progress(&d, d.bid("stone"), "wooden_pickaxe", 0).unwrap();
        assert!(h1 && ((1.0 / pick).ceil() as i64) == 23);
        let (e5, _) = break_progress(&d, d.bid("stone"), "wooden_pickaxe", 5).unwrap();
        assert!(e5 > pick * 10.0);
        assert_eq!(break_progress(&d, d.bid("dirt"), "wooden_pickaxe", 5).unwrap().0, break_progress(&d, d.bid("dirt"), "", 0).unwrap().0);
        assert!(break_progress(&d, d.bid("short_grass"), "", 0).unwrap().0 >= 1.0);
        assert!(break_progress(&d, d.bid("bedrock"), "", 0).is_none());
    }
    /// Block.getDestroyProgress in f32: stone by hand is 1 / 1.5 / 100 as the game's floats compute it (0.0066666668), and 150 ticks of it reach
    /// 1.0 on tick 150 exactly as `f * (float)(ticks)` does; water and air each take a fifth (x 0.2f and / 5f, not the f64 quotient).
    #[test]
    fn progress_is_computed_in_f32() {
        let d = d();
        let p = destroy_progress(&d, d.bid("stone"), "", 0, false, true).unwrap().0;
        assert_eq!(p, 1.0f32 / 1.5f32 / 100.0f32);
        assert!(p * 150.0 >= 1.0 && p * 149.0 < 1.0);
        let wet = destroy_progress(&d, d.bid("stone"), "", 0, true, true).unwrap().0;
        assert_eq!(wet, 1.0f32 * 0.2f32 / 1.5f32 / 100.0f32);
        let air = destroy_progress(&d, d.bid("stone"), "", 0, false, false).unwrap().0;
        assert_eq!(air, 1.0f32 / 5.0f32 / 1.5f32 / 100.0f32);
        // 0.7F is not 0.7: 0.699999988 (the STOP threshold)
        assert!((0.7f32 as f64) < 0.7);
    }
    /// Item.mineBlock and canAttackBlock: a sword takes 2 only on blocks with a destroy speed, 0 on grass or a torch; a pickaxe 1; a mace or trident
    /// 2; shears 1 on anything but fire; creative cannot break with a sword, mace or trident.
    #[test]
    fn tool_wear_and_creative_restrictions() {
        assert_eq!((tool_wear("iron_sword", 0.0, "short_grass"), tool_wear("iron_sword", 1.5, "stone"), tool_wear("iron_pickaxe", 1.5, "stone")), (0, 2, 1));
        assert_eq!((tool_wear("mace", 1.5, "stone"), tool_wear("trident", 1.5, "stone"), tool_wear("mace", 0.0, "torch")), (2, 2, 0));
        assert_eq!((tool_wear("shears", 0.0, "short_grass"), tool_wear("shears", 0.0, "fire"), tool_wear("stick", 1.5, "stone")), (1, 0, 0));
        assert!(!can_attack_block("mace", true) && !can_attack_block("trident", true) && !can_attack_block("diamond_sword", true));
        assert!(can_attack_block("mace", false) && can_attack_block("diamond_pickaxe", true) && !can_attack_block("debug_stick", false));
    }
    /// handleBlockBreakAction's packets: out of reach nothing at all (only the acknowledgement on the tick), a STOP without a START nothing, at the
    /// build height the block's state; a STOP after an ABORT still destroys (destroyPos stays); the dig's end in air ends isDestroyingBlock.
    #[test]
    fn break_action_packets_follow_the_game() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:diamond_pickaxe");
        s.players[0].ground = true;
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":0,"y":64,"z":40,"face":1,"seq":1}"#);
        assert!(names(&a).is_empty());
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":2,"x":0,"y":63,"z":0,"face":1,"seq":2}"#);
        assert!(names(&a).is_empty() && s.name_at([0, 63, 0]) == "stone");
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":0,"y":330,"z":0,"face":1,"seq":3}"#);
        assert!(names(&a).is_empty(), "too far: {:?}", names(&a));
        // a dig, an abort, then the stop: the block breaks from the 70 % rule since destroyPos and the start tick persist
        cmd(&mut s, "setblock 1 64 0 minecraft:dirt");
        q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":1,"y":64,"z":0,"face":1,"seq":4}"#);
        for _ in 0..12 { q(&mut s, r#"{"op":"tick"}"#); }
        q(&mut s, r#"{"op":"dig","p":"A","status":1,"x":1,"y":64,"z":0,"face":1,"seq":5}"#);
        assert!(s.players[0].dig.is_none());
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":2,"x":1,"y":64,"z":0,"face":1,"seq":6}"#);
        assert_eq!(s.name_at([1, 64, 0]), "air");
        assert!(!names(&a).contains(&"block_change".to_string()));
        // a STOP that neither destroys nor delays (the block still needs time): no block_change either
        cmd(&mut s, "setblock 2 64 0 minecraft:stone");
        cmd(&mut s, "give A minecraft:wooden_pickaxe");
        q(&mut s, r#"{"op":"held","p":"A","slot":1}"#);
        q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":2,"y":64,"z":0,"face":1,"seq":7}"#);
        // a second START elsewhere sends the first cell back (isDestroyingBlock)
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":3,"y":64,"z":0,"face":1,"seq":8}"#);
        assert_eq!(names(&a), ["block_change"]);
    }
    /// Unit h-ore: the blocks that need a stone (iron, diamond) pickaxe are mined at the pickaxe tier's speed, as the client counts them: iron and
    /// copper ore with a stone pickaxe in 23 ticks like coal ore (not 90), with an iron pickaxe in 15; a wooden shovel gets no speed on them
    /// (300 ticks, not 150); the crafter (needs a stone tool, drops by hand) with a wooden pickaxe in 23. Every block of the bogus wooden-only
    /// multiplier set is pickaxe-mined.
    #[test]
    fn oreh_needs_tool_blocks_take_the_pickaxe_speed() {
        let d = d();
        let ticks = |b: &str, t: &str| (1.0 / destroy_progress(&d, d.bid(b), t, 0, false, true).unwrap().0).ceil() as i64;
        assert_eq!((ticks("iron_ore", "stone_pickaxe"), ticks("copper_ore", "stone_pickaxe"), ticks("coal_ore", "stone_pickaxe")), (23, 23, 23));
        assert_eq!((ticks("iron_ore", "iron_pickaxe"), ticks("deepslate_iron_ore", "stone_pickaxe"), ticks("diamond_ore", "diamond_pickaxe")), (15, 34, 12));
        assert_eq!((ticks("iron_ore", "wooden_pickaxe"), ticks("iron_ore", "wooden_shovel"), ticks("iron_ore", "")), (150, 300, 300));
        assert_eq!((ticks("crafter", "wooden_pickaxe"), ticks("obsidian", "diamond_pickaxe")), (23, 188));
        assert!(destroy_progress(&d, d.bid("iron_ore"), "stone_pickaxe", 0, false, true).unwrap().1);
        assert!(!destroy_progress(&d, d.bid("iron_ore"), "wooden_pickaxe", 0, false, true).unwrap().1);
        // Efficiency applies on top of the tier's speed (speed > 1): stone pickaxe Efficiency II on iron ore = (4 + 5) / 3 / 30
        assert_eq!(destroy_progress(&d, d.bid("iron_ore"), "stone_pickaxe", 2, false, true).unwrap().0, 9.0f32 / 3.0 / 30.0);
    }
    /// Unit h-ore, the owner's report: the client's START then its STOP on the tick its own progress reaches 1 (23 ticks for iron and copper ore
    /// with a stone pickaxe) breaks the ore at the STOP (>= 70 %), with no block_change sending the ore back and the raw ore in the pack, exactly as
    /// coal ore did.
    #[test]
    fn oreh_client_stop_breaks_ore_at_once() {
        let mut s = world();
        s.players[0].ground = true;
        cmd(&mut s, "give A minecraft:stone_pickaxe");
        for (k, (ore, drop)) in [("iron_ore", "raw_iron"), ("copper_ore", "raw_copper"), ("coal_ore", "coal")].into_iter().enumerate() {
            let x = 1 + k as i32;
            cmd(&mut s, &format!("setblock {x} 64 0 minecraft:{ore}"));
            q(&mut s, &format!(r#"{{"op":"dig","p":"A","status":0,"x":{x},"y":64,"z":0,"face":1,"seq":{}}}"#, 10 + 2 * k));
            for _ in 0..22 { q(&mut s, r#"{"op":"tick"}"#); }
            s.out.clear();
            let a = q(&mut s, &format!(r#"{{"op":"dig","p":"A","status":2,"x":{x},"y":64,"z":0,"face":1,"seq":{}}}"#, 11 + 2 * k));
            assert_eq!(s.name_at([x, 64, 0]), "air", "{ore}: the STOP after 23 ticks breaks it");
            assert!(!names(&a).contains(&"block_change".to_string()), "{ore}: no state sent back: {:?}", names(&a));
            assert!(s.players[0].delayed.is_none());
            assert!(s.players[0].inv.iter().flatten().any(|i| i.id == drop), "{ore}: {drop} in the pack");
        }
    }
    /// Spectators cannot drop or swap hands; adventure and spectator START sends the cell back instead of digging.
    #[test]
    fn spectator_and_adventure_do_not_dig_or_drop() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:torch 5");
        cmd(&mut s, "gamemode spectator A");
        q(&mut s, r#"{"op":"dig","p":"A","status":3,"x":0,"y":0,"z":0,"face":0,"seq":1}"#);
        assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(5));
        q(&mut s, r#"{"op":"dig","p":"A","status":6,"x":0,"y":0,"z":0,"face":0,"seq":2}"#);
        assert!(s.players[0].inv[45].is_none());
        cmd(&mut s, "gamemode adventure A"); s.out.clear();
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":0,"y":63,"z":0,"face":1,"seq":3}"#);
        assert_eq!(names(&a), ["block_change"]);
        assert!(s.players[0].dig.is_none());
    }
    /// A sword on grass is free, on stone it wears 2; hand-mining stone costs no exhaustion (no correct tool), a pickaxe does (0.005); a creative mace
    /// does not break the block and gets the state sent back.
    #[test]
    fn wear_exhaustion_and_creative_mace() {
        let mut s = world();
        s.players[0].ground = true;
        cmd(&mut s, "give A minecraft:iron_sword");
        cmd(&mut s, "setblock 1 64 0 minecraft:short_grass");
        cmd(&mut s, "setblock 2 64 0 minecraft:stone");
        q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":1,"y":64,"z":0,"face":1,"seq":1}"#);
        assert_eq!(s.s.name(1, 64, 0), "air");
        assert_eq!(s.players[0].inv[36].as_ref().unwrap().c.damage, 0);
        s.players[0].exh = 0.0;
        assert!(s.destroy(0, [2, 64, 0]));
        assert_eq!(s.players[0].inv[36].as_ref().unwrap().c.damage, 2);
        assert_eq!(s.players[0].exh, 0.0, "stone by hand-or-sword: no correct tool, no playerDestroy");
        cmd(&mut s, "setblock 2 64 0 minecraft:stone");
        cmd(&mut s, "give A minecraft:stone_pickaxe");
        q(&mut s, r#"{"op":"held","p":"A","slot":1}"#);
        assert!(s.destroy(0, [2, 64, 0]));
        assert!((s.players[0].exh - 0.005).abs() < 1e-9);   // FoodData keeps floats (unit DT11)
        cmd(&mut s, "setblock 2 64 0 minecraft:stone");
        cmd(&mut s, "gamemode creative A");
        cmd(&mut s, "give A minecraft:mace");
        q(&mut s, r#"{"op":"held","p":"A","slot":3}"#); s.out.clear();
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":2,"y":64,"z":0,"face":1,"seq":2}"#);
        assert_eq!(s.name_at([2, 64, 0]), "stone");
        assert_eq!(names(&a), ["block_change"]);
    }
    /// Creative reaches half a block further (5.0 instead of 4.5).
    #[test]
    fn creative_block_range_is_five() {
        let mut s = world();
        // the eye at (0.5, 65.62, 0.5); a cell whose box is 5.4 away (4.5 + 1.0 + a bit) is out of reach in survival, in reach in creative
        let far = [0, 64, 6];
        assert!(!s.players[0].can_reach(far, 1.0));
        cmd(&mut s, "gamemode creative A");
        assert!(s.players[0].can_reach(far, 1.0));
    }
}
