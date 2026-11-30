//! Digging as ServerPlayerGameMode counts it: handleBlockBreakAction (start, stop, abort), the delayed destroy of a dig stopped early, and
//! destroyBlock (the drops into the pack: the test worlds' auto-pickup; a shulker box keeps its contents; a container spills its own; the tool
//! takes damage).
use super::containers::{container_of, is_shulker};
use super::items::Item;
use super::Server;
use crate::data::Data;
use crate::json::J;

impl Server {
    /// Player.getDestroySpeed folded into Block.getDestroyProgress for player `pi`: the held tool and its Efficiency, a fifth with the eye in water
    /// (no Aqua Affinity on the helmet) and a fifth off the ground. (progress per tick, the tool harvests it)
    pub fn progress(&self, pi: usize, bid: u16) -> Option<(f64, bool)> {
        let p = &self.players[pi];
        let held = p.held_item();
        let (per, h) = break_progress(&self.d, bid, held.as_ref().map_or("", |i| i.id.as_str()), held.as_ref().map_or(0, |i| i.level("efficiency")))?;
        let e = p.eye();
        let wet = self.name_at([e[0].floor() as i32, e[1].floor() as i32, e[2].floor() as i32]) == "water" && p.inv[5].as_ref().map_or(true, |hm| hm.level("aqua_affinity") == 0);
        Some((per / if wet { 5.0 } else { 1.0 } / if p.ground { 1.0 } else { 5.0 }, h))
    }
    /// handlePlayerAction: digging (0 start, 1 abort, 2 stop), dropping from the selected slot (3 all, 4 one), swapping hands (6).
    pub fn dig_action(&mut self, pi: usize, q: &J) {
        let c = [q.get("x").i() as i32, q.get("y").i() as i32, q.get("z").i() as i32];
        let now = self.now;
        match q.get("status").i() {
            s @ 0..=2 => {
                if !self.players[pi].can_reach(c, 1.0) { self.block_update(pi, c); }
                else if s == 0 {
                    let Some(bid) = self.s.blk(c[0], c[1], c[2]) else { return self.ack(pi, q) };
                    if self.players[pi].creative() { if !self.destroy(pi, c) { self.block_update(pi, c); } }
                    else if self.d.block(bid).name.ends_with("air") {}
                    else if self.progress(pi, bid).map_or(false, |(per, _)| per >= 1.0) { if !self.destroy(pi, c) { self.block_update(pi, c); } }
                    else {
                        if let Some((old, _)) = self.players[pi].dig { if old != c { self.block_update(pi, old); } }
                        self.players[pi].dig = Some((c, now));
                    }
                } else if s == 2 {
                    let mut done = false;
                    if let Some((at, start)) = self.players[pi].dig {
                        if at == c {
                            if let Some(bid) = self.s.blk(c[0], c[1], c[2]).filter(|&b| !self.d.block(b).name.ends_with("air")) {
                                let per = self.progress(pi, bid).map_or(0.0, |v| v.0);
                                if per * (now - start + 1) as f64 >= 0.7 { self.players[pi].dig = None; done = self.destroy(pi, c); }
                                else if self.players[pi].delayed.is_none() { self.players[pi].dig = None; self.players[pi].delayed = Some((c, start)); }
                            }
                        }
                    }
                    if !done { self.block_update(pi, c); }
                } else { self.players[pi].dig = None; }
                self.ack(pi, q);
            }
            // Inventory.removeFromSelected: the whole stack or one, thrown (an item entity)
            3 | 4 => {
                let p = &mut self.players[pi];
                let slot = 36 + p.held;
                if let Some(mut it) = p.inv[slot].take() {
                    let thrown = if q.get("status").i() == 3 { it.split(it.n) } else { it.split(1) };
                    if it.n > 0 { p.inv[slot] = Some(it); }
                    self.throw(pi, thrown);
                }
            }
            // 5: RELEASE_USE_ITEM (releaseUsingItem: eating stops), 6: swap hands
            5 => self.players[pi].using = None,
            6 => { let p = &mut self.players[pi]; p.inv.swap(36 + p.held, 45); p.using = None; }
            _ => {}
        }
    }
    /// ServerPlayerGameMode.tick: a delayed destroy breaks the block when its progress since the dig started reaches 100 %.
    pub fn delayed_destroy(&mut self, pi: usize) {
        let Some((c, start)) = self.players[pi].delayed else { return };
        let Some(bid) = self.s.blk(c[0], c[1], c[2]).filter(|&b| !self.d.block(b).name.ends_with("air")) else { self.players[pi].delayed = None; return };
        let per = self.progress(pi, bid).map_or(0.0, |v| v.0);
        if per * (self.now - start + 1) as f64 >= 1.0 { self.players[pi].delayed = None; self.destroy(pi, c); }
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
        if creative && tool.ends_with("_sword") { return false; }
        let harvest = break_progress(&self.d, bid, &tool, 0).map_or(false, |v| v.1);
        let hard = self.d.block(bid).hard;
        let contents = if container_of(&name).is_some() { self.drop_be(c) } else { vec![] };
        let partner = self.chest_partner(c);
        // the simulator's removal, with the tool in a scratch pack so its harvest rule sees it: what else is in the pack afterwards is the drop
        self.s.inv = vec![None; 36];
        if !tool.is_empty() { self.s.give(&tool, 1); }
        let mut ev = vec![];
        self.s.break_block_pub(c, &mut ev);
        let mut drops: Vec<Item> = if creative || !harvest { vec![] } else { self.s.held().into_iter().filter_map(|(n, k)| { let k = if n == tool { k.saturating_sub(1) } else { k }; if k > 0 { Some(Item::new(&n, k)) } else { None } }).collect() };
        self.s.inv = vec![None; 36];
        if let Some(pc) = partner { self.chest_single(pc); }
        let filled: Vec<(u8, Item)> = contents.iter().enumerate().filter_map(|(k, s)| s.clone().map(|it| (k as u8, it))).collect();
        if is_shulker(&name) {
            drops.retain(|d| !is_shulker(&d.id));
            if !creative || !filled.is_empty() { let mut b = Item::new(&name, 1); b.c.container = filled; drops.push(b); }
        } else { drops.extend(filled.into_iter().map(|e| e.1)); }
        // Block.playerDestroy: Player.causeFoodExhaustion(0.005)
        self.exhaust(pi, super::food::EXH_MINE);
        if !creative { self.wear(pi, if tool.ends_with("_sword") { 2 } else if tool == "shears" || (hard > 0.0 && is_tool(&tool)) { 1 } else { 0 }); }
        let d = self.d.clone();
        for it in drops { if let Some(left) = self.players[pi].add(it, &d) { self.pop(c, left); } }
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
fn is_tool(n: &str) -> bool { n.ends_with("_pickaxe") || n.ends_with("_axe") || n.ends_with("_shovel") || n.ends_with("_hoe") || n == "mace" || n == "trident" }

/// One tick's destroy progress of block `bid` with `tool` held ("" = the hand) and its Efficiency level (Block.getDestroyProgress before the ground and
/// water factors): speed / hardness / 30 when the tool harvests it, / 100 when not (a pickaxe-only block by hand breaks, slowly, and drops nothing);
/// the tool's speed only on the blocks it is for, Efficiency (level^2 + 1) only on top of a speed above 1. None for an unbreakable block.
pub fn break_progress(d: &Data, bid: u16, tool: &str, eff: i32) -> Option<(f64, bool)> {
    let b = d.block(bid);
    if !b.diggable || b.hard < 0.0 { return None; }
    if b.hard == 0.0 { return Some((f64::INFINITY, true)); }
    let harvest = match &b.harvest { None => true, Some(list) => !tool.is_empty() && list.iter().any(|x| x == tool) };
    let mut speed = if tool.is_empty() { 1.0 } else { b.mult.iter().find(|m| m.0 == tool).map(|m| m.1).unwrap_or(1.0) };
    if speed > 1.0 && eff > 0 { speed += (eff * eff + 1) as f64; }
    Some((speed / b.hard / if harvest { 30.0 } else { 100.0 }, harvest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    fn d() -> Rc<Data> { Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap()) }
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
}
