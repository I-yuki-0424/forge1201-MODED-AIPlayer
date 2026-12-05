//! Unit DT2 (TASK-20261203-089): the crafter (CrafterBlock, CrafterBlockEntity) of 1.21.1. Its Items are the server's block-entity Items
//! (`bes`, 9 slots); the rest of CrafterBlockEntity is a `Crafter` per cell: craftingTicksRemaining and the disabled slots (containerData;
//! TRIGGERED is written from the block state, which CrafterBlock.neighborChanged keeps in step with it). components.rs sets TRIGGERED /
//! CRAFTING on the neighbour change and schedules the tick 4 later; the tick is redstone's Effect::Craft, handled here:
//! CrafterBlock.dispenseFrom (the recipe of the 3 x 3 grid by craft.rs, CRAFTING on with craftingTicksRemaining 6, the result and each
//! remainder through dispenseItem: into the container in front by HopperBlockEntity.addItem, one item at a time into another crafter or
//! when the stack is larger than the container's limit, else the whole stack; what is left thrown by DefaultDispenseItemBehavior.spawnItem
//! (speed 6) from 0.7 out of the centre; then one of every filled slot used, setChanged). CrafterBlockEntity.serverTick counts the ticks
//! down and turns CRAFTING off (flags 3) at 0. The comparator reads getRedstoneSignal (filled or disabled slots).
//! Open: the crafter's menu (CrafterMenu, slot toggling: a player opens the 3 x 3 dispenser menu), a hopper's canPlaceItem rule into a
//! crafter (smallerStackExist), the recipe cache (RecipeCache: the same result).
use super::items::Item;
use super::Server;
use crate::nbt::N;
use crate::redstone;

/// CrafterBlockEntity's own state beside its Items.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Crafter { pub ticks: i32, pub disabled: u16 }

/// FrontAndTop.front() of an `orientation` value ("east_up" -> east).
fn front(o: &str) -> [i32; 3] {
    let f = o.split('_').next().unwrap_or("north");
    super::place::DIRS.iter().find(|d| d.0 == f).map(|d| d.1).unwrap_or([0, 0, -1])
}

impl Server {
    /// CrafterBlock.dispenseFrom (the scheduled tick).
    pub(super) fn crafter_dispense(&mut self, c: [i32; 3]) {
        if self.name_at(c) != "crafter" { return; }
        let Some(items) = self.be(c).map(|v| v.clone()) else { return };
        // CrafterBlockEntity.asCraftInput -> getPotentialResults -> assemble; no recipe or an empty result: level event 1050 only
        let Some(result) = super::craft::craft(&self.d, &items, 3) else { return };
        if result.n == 0 { return; }
        self.crafters.entry(c).or_default().ticks = 6;
        let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        let on = redstone::with(&self.d, st, "crafting", "true");
        redstone::level_set(&mut self.s, c, on, 2);
        let o = self.d.prop_any(on, "orientation").unwrap_or_default();
        let f = front(&o);
        self.crafter_dispense_item(c, f, result);
        // Recipe.getRemainingItems of the grid, in slot order
        for it in items.iter().flatten() { if let Some(r) = super::craft::remainder(&it.id) { self.crafter_dispense_item(c, f, Item::new(r, 1)); } }
        if let Some(v) = self.be(c) { for s in v.iter_mut() { if let Some(x) = s.as_mut() { x.n -= 1; if x.n == 0 { *s = None; } } } }
        self.container_touched(c);
    }
    /// CrafterBlock.dispenseItem.
    fn crafter_dispense_item(&mut self, c: [i32; 3], f: [i32; 3], it: Item) {
        let t = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
        let face = super::place::DIRS.iter().position(|d| d.1 == [-f[0], -f[1], -f[2]]);
        let mut left = Some(it.clone());
        if let Some(to) = self.cont_at(t) {
            let me = self.cont_at(c);
            let max = it.max(&self.d).min(99);
            if self.name_at(t) == "crafter" || it.n > max {
                // one at a time while each goes in
                while let Some(x) = left.clone() {
                    if self.add_item(me.as_ref(), &to, x.with(1), face).is_some() { break; }
                    left = if x.n > 1 { Some(x.with(x.n - 1)) } else { None };
                }
            } else {
                while let Some(x) = left.clone() {
                    let n = x.n;
                    left = self.add_item(me.as_ref(), &to, x, face);
                    if left.as_ref().map_or(0, |y| y.n) == n { break; }
                }
            }
        }
        let Some(x) = left else { return };
        // DefaultDispenseItemBehavior.spawnItem(level, stack, 6, direction, centre + 0.7 * direction)
        let mut pos = [c[0] as f64 + 0.5 + 0.7 * f[0] as f64, c[1] as f64 + 0.5 + 0.7 * f[1] as f64, c[2] as f64 + 0.5 + 0.7 * f[2] as f64];
        pos[1] -= if f[1] != 0 { 0.125 } else { 0.15625 };
        let r = &mut self.s.rt.random;
        crate::fluid::item_ctor_motion(r);
        let g = r.next_double() * 0.1 + 0.2;
        let vel = [r.triangle(f[0] as f64 * g, 0.0172275 * 6.0), r.triangle(0.2, 0.0172275 * 6.0), r.triangle(f[2] as f64 * g, 0.0172275 * 6.0)];
        let id = crate::fluid::spawn(&mut self.s, &x.id, x.n, pos, vel, 0);
        self.keep(id, x);
    }
    /// CrafterBlockEntity.serverTick (the block-entity ticker).
    pub(super) fn crafter_tick(&mut self, c: [i32; 3]) {
        let Some(cr) = self.crafters.get_mut(&c) else { return };
        let i = cr.ticks - 1;
        if i < 0 { return; }
        cr.ticks = i;
        if i == 0 && self.name_at(c) == "crafter" {
            let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
            let off = redstone::with(&self.d, st, "crafting", "false");
            redstone::level_set(&mut self.s, c, off, 3);
        }
    }
    /// CrafterBlockEntity.getRedstoneSignal: the filled or disabled slots.
    pub(super) fn crafter_signal(&self, c: [i32; 3]) -> i32 {
        let dis = self.crafters.get(&c).map_or(0, |x| x.disabled);
        let v = self.bes.get(&c);
        (0..9).filter(|&k| v.and_then(|v| v.get(k)).map_or(false, |s| s.is_some()) || dis & (1 << k) != 0).count() as i32
    }
    /// CrafterBlockEntity.saveAdditional's own keys (Items are written with every container's).
    pub(super) fn crafter_save(&self, c: [i32; 3], e: &mut N) {
        let cr = self.crafters.get(&c).copied().unwrap_or_default();
        e.put("crafting_ticks_remaining", N::Int(cr.ticks));
        e.put("disabled_slots", N::Ints((0..9).filter(|k| cr.disabled & (1 << k) != 0).collect()));
        e.put("triggered", N::Int((self.prop_at_crafter(c, "triggered") == "true") as i32));
    }
    fn prop_at_crafter(&self, c: [i32; 3], k: &str) -> String { self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop_any(b, k)).unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use super::*;
    fn tick(s: &mut Server, n: usize) { for _ in 0..n { q(s, r#"{"op":"tick"}"#); } }
    /// Nine iron nuggets, a redstone block beside: TRIGGERED at once, the tick 4 later crafts an ingot thrown east (Level.random), CRAFTING
    /// on with 6 ticks (5 after the same tick's block-entity tick), off at 0; a second pulse crafts again and empties the grid.
    #[test]
    fn dtg_crafter_crafts_on_a_rising_signal() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 2 minecraft:crafter[orientation=east_up]");
        for k in 0..9 { cmd(&mut s, &format!("item replace block 1 64 2 container.{} with minecraft:iron_nugget 2", k)); }
        assert_eq!(s.crafter_signal([1, 64, 2]), 9);
        cmd(&mut s, "setblock 0 64 2 minecraft:redstone_block");
        assert!(s.name_at([1, 64, 2]) == "crafter" && s.prop_at_crafter([1, 64, 2], "triggered") == "true");
        tick(&mut s, 4);
        assert_eq!(s.prop_at_crafter([1, 64, 2], "crafting"), "true");
        assert_eq!(s.crafters.get(&[1, 64, 2]).map(|c| c.ticks), Some(5));
        assert_eq!(s.bes.get(&[1, 64, 2]).and_then(|v| v[0].as_ref()).map(|i| i.n), Some(1));
        assert!(s.s.fl.items.iter().any(|e| e.item == "iron_ingot"));
        tick(&mut s, 5);
        assert_eq!(s.prop_at_crafter([1, 64, 2], "crafting"), "false");
        cmd(&mut s, "setblock 0 64 2 minecraft:air");
        assert_eq!(s.prop_at_crafter([1, 64, 2], "triggered"), "false");
        cmd(&mut s, "setblock 0 64 2 minecraft:redstone_block");
        tick(&mut s, 4);
        assert!(s.bes.get(&[1, 64, 2]).map_or(true, |v| v.iter().all(|x| x.is_none())));
        assert_eq!(s.s.fl.items.iter().filter(|e| e.item == "iron_ingot").count(), 2);
        assert_eq!(s.crafter_signal([1, 64, 2]), 0);
    }
    /// The ingot goes into a chest in front instead of being thrown.
    #[test]
    fn dtg_crafter_fills_the_container_in_front() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 2 minecraft:crafter[orientation=east_up]");
        cmd(&mut s, "setblock 2 64 2 minecraft:chest");
        for k in 0..9 { cmd(&mut s, &format!("item replace block 1 64 2 container.{} with minecraft:iron_nugget 1", k)); }
        cmd(&mut s, "setblock 0 64 2 minecraft:redstone_block");
        tick(&mut s, 4);
        assert_eq!(s.bes.get(&[2, 64, 2]).and_then(|v| v[0].as_ref()).map(|i| (i.id.clone(), i.n)), Some(("iron_ingot".to_string(), 1)));
        assert!(!s.s.fl.items.iter().any(|e| e.item == "iron_ingot"));
    }
}
