//! Hoppers and the item flow between containers, as HopperBlockEntity (1.21.1) moves it: the ticker (pushItemsTick), tryMoveItems (eject
//! into the container in front, then suck from the container above or take the item entities over the hopper), the 8-tick cooldown and
//! its hand-off when one hopper feeds an empty one (8, or 7 when the target already ticked this game tick), HopperBlock.entityInside, and
//! the addItem rule droppers use too (the lowest slot that is empty or takes the stack; a WorldlyContainer's face slots and rules).
//!
//! A container is found as HopperBlockEntity.getContainerAt finds it: a block entity with Items (a double chest is ChestBlock's
//! CompoundContainer: the right half's 27 slots, then the left half's, never "blocked" for hoppers). WorldlyContainers: furnaces, blast
//! furnaces and smokers (AbstractFurnaceBlockEntity: up -> input, sides -> fuel, down -> result and fuel), shulker boxes (no shulker boxes
//! in). Every Items change calls BlockEntity.setChanged at once (the comparators beside the container are told).
//!
//! Not modelled: container entities (chest and hopper minecarts: getEntityContainer, and the hopper minecart itself), composters
//! (WorldlyContainerHolder), brewing stands and crafters (no block entity Items in the server yet). getItemsAtAndAbove takes the items in
//! the order they were spawned (vanilla: entity-section storage order).
use super::containers::{container_of, is_shulker};
use super::items::{Item, Slot};
use super::Server;
use crate::sim::FACES;

type P = [i32; 3];
const DOWN: usize = 0;
const UP: usize = 1;

/// HopperBlockEntity's own state: cooldownTime (a new block entity starts at -1) and tickedGameTime.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hop { pub cooldown: i32, pub ticked: i64 }
impl Default for Hop { fn default() -> Hop { Hop { cooldown: -1, ticked: 0 } } }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ck { Plain, Hopper, Furnace, Shulker, Brewing, Juke, Compost }
/// A Container: the block entities' cells in slot order with their sizes, and which rules it follows.
#[derive(Clone, Debug)]
pub struct Cont { cells: Vec<P>, size: usize, ck: Ck }
impl Cont {
    fn loc(&self, i: usize) -> (P, usize) { (self.cells[i / self.size], i % self.size) }
    fn len(&self) -> usize { self.size * self.cells.len() }
}
/// What tryMoveItems offers to suck in: the hopper's own suckInItems, or one item entity (entityInside -> addItem(container, item)).
#[derive(Clone, Copy)]
enum Src { Suck, Ent(u32) }

fn off(p: P, d: usize) -> P { [p[0] + FACES[d][0], p[1] + FACES[d][1], p[2] + FACES[d][2]] }
/// FACING_HOPPER / FACING names as FACES indices.
fn dir_of(n: &str) -> usize { match n { "up" => 1, "north" => 2, "south" => 3, "west" => 4, "east" => 5, _ => 0 } }
/// Hopper.SUCK_AABB (Block.box(0, 11, 0, 16, 32, 16)) moved to the hopper at `c`.
fn suck_box(c: P) -> [f64; 6] { [c[0] as f64, c[1] as f64 + 0.6875, c[2] as f64, c[0] as f64 + 1.0, c[1] as f64 + 2.0, c[2] as f64 + 1.0] }

impl Server {
    /// The Items of the block entity at `c` (made empty when new), without marking anything changed.
    fn items_at(&mut self, c: P, n: usize) -> &mut Vec<Slot> {
        if self.wgen.is_some() { self.unpack_loot(c); }   // a generated container's loot on the hopper's first access (unit W9)
        if !self.bes.contains_key(&c) { crate::redstone::register_ticker(&mut self.s, c); }
        let v = self.bes.entry(c).or_insert_with(|| vec![None; n]);
        if v.len() != n { *v = vec![None; n]; }
        v
    }
    /// HopperBlockEntity.getContainerAt -> getBlockContainer: the block entity's container at `p`; a chest with its other half is one
    /// CompoundContainer, the right half (DoubleBlockCombiner.BlockType.FIRST) first (ChestBlock.getContainer(..., true)).
    pub fn cont_at(&mut self, p: P) -> Option<Cont> {
        let name = self.name_at(p);
        // ComposterBlock.getContainer (a WorldlyContainerHolder first) and the jukebox's ContainerSingleItem (unit DT9: dt9.rs)
        match name.as_str() { "composter" => return Some(Cont { cells: vec![p], size: 1, ck: Ck::Compost }), "jukebox" => return Some(Cont { cells: vec![p], size: 1, ck: Ck::Juke }), _ => {} }
        // getEntityContainer: a container minecart or chest boat about the cell, one of them at random (Level.random)
        let Some((_, n)) = container_of(&name) else { return self.vehicle_container_at(p).map(|(c, n)| Cont { cells: vec![c], size: n, ck: Ck::Plain }) };
        let ck = match name.as_str() { "hopper" => Ck::Hopper, "furnace" | "blast_furnace" | "smoker" => Ck::Furnace, "brewing_stand" => Ck::Brewing, b if is_shulker(b) => Ck::Shulker, _ => Ck::Plain };
        let mut cells = vec![p];
        if let Some(o) = self.chest_partner(p) { if self.prop(p, "type") == "right" { cells.push(o); } else { cells.insert(0, o); } }
        for c in &cells { self.items_at(*c, n); }
        Some(Cont { cells, size: n, ck })
    }
    fn slot(&self, k: &Cont, i: usize) -> Slot {
        let (c, j) = k.loc(i);
        match k.ck {
            Ck::Juke => return self.dt9.juke.get(&c).and_then(|x| x.item.clone()),
            // the OutputContainer's bone meal; the InputContainer's item until its setChanged
            Ck::Compost => return if self.prop(c, "level") == "8" { Some(Item::new("bone_meal", 1)) } else { self.dt9.compost_in.as_ref().filter(|x| x.0 == c).map(|x| x.1.clone()) },
            _ => {}
        }
        self.bes.get(&c).and_then(|v| v.get(j).cloned()).flatten()
    }
    fn put(&mut self, k: &Cont, i: usize, it: Slot) {
        let (c, j) = k.loc(i);
        let it = it.filter(|x| x.n > 0);
        match k.ck {
            Ck::Juke => { if self.dt9.juke.get(&c).and_then(|x| x.item.clone()) != it { self.juke_set(c, it); } return; }
            Ck::Compost => { if self.prop(c, "level") != "8" { self.dt9.compost_in = it.map(|x| (c, x)); } return; }
            _ => {}
        }
        if let Some(v) = self.bes.get_mut(&c) { if let Some(s) = v.get_mut(j) { *s = it; } }
    }
    fn cont_empty(&self, k: &Cont) -> bool { (0..k.len()).all(|i| self.slot(k, i).is_none()) }
    /// BlockEntity.setChanged of each block entity of the container (CompoundContainer.setChanged: both halves): the comparators told.
    fn changed(&mut self, k: &Cont) {
        match k.ck { Ck::Compost => self.compost_changed(k.cells[0]), Ck::Juke => self.be_changed(k.cells[0]), _ => for c in k.cells.clone() { self.container_touched(c); } }
    }
    /// HopperBlockEntity.getSlots: a WorldlyContainer's getSlotsForFace, else every slot.
    fn slots(&self, k: &Cont, dir: usize) -> Vec<usize> {
        match k.ck {
            Ck::Furnace => match dir { DOWN => vec![2, 1], UP => vec![0], _ => vec![1] },
            // BrewingStandBlockEntity: SLOTS_FOR_UP {3}, SLOTS_FOR_DOWN {0, 1, 2, 3}, SLOTS_FOR_SIDES {0, 1, 2, 4}
            Ck::Brewing => match dir { UP => vec![3], DOWN => vec![0, 1, 2, 3], _ => vec![0, 1, 2, 4] },
            // InputContainer (level < 7): UP; OutputContainer (8): DOWN; EmptyContainer (7): none
            Ck::Compost => { let lv = self.prop(k.cells[0], "level"); if (dir == UP && lv != "7" && lv != "8") || (dir == DOWN && lv == "8") { vec![0] } else { vec![] } }
            _ => (0..k.len()).collect(),
        }
    }
    /// canPlaceItemInContainer: Container.canPlaceItem (a furnace: never the result, fuel or a bucket into an empty-of-buckets fuel slot),
    /// then a WorldlyContainer's canPlaceItemThroughFace (furnace: canPlaceItem again; shulker box: no shulker boxes), the face not asked.
    fn can_place(&self, k: &Cont, i: usize, it: &Item) -> bool {
        match k.ck {
            Ck::Furnace => i == 0 || (i == 1 && (crate::sim::Sim::fuel_value(&it.id) > 0.0 || (it.id == "bucket" && self.slot(k, 1).map_or(true, |f| f.id != "bucket")))),
            Ck::Shulker => !is_shulker(&it.id),
            Ck::Brewing => super::dt9::brew_can_place(i, it, &self.slot(k, i)),
            // JukeboxBlockEntity.canPlaceItem: a jukebox_playable stack into the empty slot
            Ck::Juke => super::dt9::song_of(it).is_some() && self.slot(k, i).is_none(),
            // InputContainer.canPlaceItemThroughFace: not changed yet, a compostable (the face is UP by its slots); never into the output
            Ck::Compost => { let lv = self.prop(k.cells[0], "level"); lv != "7" && lv != "8" && self.dt9.compost_in.is_none() && super::dt9::compost_chance(&it.id).is_some() }
            _ => true,
        }
    }
    /// canTakeItemFromContainer from below: a furnace gives only buckets out of its fuel slot (canTakeItemThroughFace).
    fn can_take(&self, k: &Cont, i: usize, it: &Item) -> bool {
        match k.ck {
            Ck::Brewing => i != 3 || it.id == "glass_bottle",                       // BrewingStandBlockEntity.canTakeItemThroughFace
            Ck::Compost => it.id == "bone_meal",                                     // OutputContainer.canTakeItemThroughFace
            _ => !(k.ck == Ck::Furnace && i == 1) || matches!(it.id.as_str(), "water_bucket" | "bucket"),
        }
    }

    /// HopperBlockEntity.addItem(from, to, stack, face): into a WorldlyContainer through `face` its face slots in order, else every slot
    /// in order, while some of the stack is left. Returns what is left.
    pub fn add_item(&mut self, from: Option<&Cont>, to: &Cont, mut it: Item, face: Option<usize>) -> Option<Item> {
        let order: Vec<usize> = match (to.ck, face) { (Ck::Furnace | Ck::Shulker | Ck::Brewing | Ck::Compost, Some(f)) => self.slots(to, f), _ => (0..to.len()).collect() };
        for i in order { if it.n == 0 { break; } it = self.move_in(from, to, it, i); }
        (it.n > 0).then_some(it)
    }
    /// HopperBlockEntity.tryMoveInItem: into an empty slot the whole stack (setItem); onto the same item and components what fits the
    /// stack's size. On a move: a hopper that was empty and is not on a custom cooldown (over 8) gets 8, or 7 when the source is a hopper
    /// that ticked no later this game tick; a furnace's new input resets the cooking (AbstractFurnaceBlockEntity.setItem); setChanged.
    fn move_in(&mut self, from: Option<&Cont>, to: &Cont, mut it: Item, i: usize) -> Item {
        if !self.can_place(to, i, &it) { return it; }
        let was_empty = self.cont_empty(to);
        let cur = self.slot(to, i);
        let moved = match cur {
            None => { if to.ck == Ck::Furnace && i == 0 { if let Some(f) = self.furn.get_mut(&to.cells[0]) { f.cook = 0; } } self.put(to, i, Some(it.clone())); it.n = 0; true }
            Some(mut h) if h.n <= h.max(&self.d) && h.same(&it) => {
                let k = it.n.min(it.max(&self.d).saturating_sub(h.n));
                it.n -= k; h.n += k;
                self.put(to, i, Some(h));
                k > 0
            }
            Some(_) => false,
        };
        if moved {
            if was_empty && to.ck == Ck::Hopper && self.hop.get(&to.cells[0]).map_or(-1, |h| h.cooldown) <= 8 {
                let tt = self.hop.get(&to.cells[0]).map_or(0, |h| h.ticked);
                let k = from.filter(|f| f.ck == Ck::Hopper).map_or(0, |f| (tt >= self.hop.get(&f.cells[0]).map_or(0, |h| h.ticked)) as i32);
                self.hop.entry(to.cells[0]).or_default().cooldown = 8 - k;
            }
            self.changed(to);
        }
        it
    }

    /// HopperBlockEntity.pushItemsTick, at the hopper's place in Level.tickBlockEntities: cooldown - 1, tickedGameTime = now; off cooldown:
    /// cooldown 0 and tryMoveItems with suckInItems.
    pub fn hopper_tick(&mut self, c: P) {
        let now = self.s.rs.time;
        let h = self.hop.entry(c).or_default();
        h.cooldown -= 1; h.ticked = now;
        if h.cooldown <= 0 { h.cooldown = 0; self.try_move_items(c, Src::Suck); }
    }
    /// HopperBlock.entityInside -> HopperBlockEntity.entityInside: an item entity whose box meets the hopper's SUCK_AABB runs tryMoveItems
    /// with that item as what to suck in.
    pub fn hopper_entity_inside(&mut self, c: P, id: u32) {
        let Some(e) = self.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { return };
        if crate::fluid::meets(&crate::fluid::bbox(e.pos), &suck_box(c)) { self.try_move_items(c, Src::Ent(id)); }
    }
    /// HopperBlockEntity.tryMoveItems: off cooldown and enabled: eject when not empty, then (`|=`, it runs either way) suck when not full;
    /// a move sets the cooldown to 8 and calls setChanged.
    fn try_move_items(&mut self, c: P, src: Src) -> bool {
        if self.hop.get(&c).map_or(-1, |h| h.cooldown) > 0 || self.prop(c, "enabled") != "true" { return false; }
        let Some(me) = self.cont_at(c) else { return false };
        let mut moved = false;
        if !self.cont_empty(&me) { moved = self.eject(c, &me); }
        let d = self.d.clone();
        let full = (0..me.len()).all(|i| self.slot(&me, i).map_or(false, |it| it.n == it.max(&d)));
        if !full { moved |= match src { Src::Suck => self.suck_in(c, &me), Src::Ent(id) => self.absorb(&me, id) }; }
        if moved { self.hop.entry(c).or_default().cooldown = 8; self.changed(&me); }
        moved
    }
    /// HopperBlockEntity.ejectItems: the container the hopper faces; nothing when isFullContainer through the opposite face (every face
    /// slot at its stack size); else one item of the first slot that can go (removeItem 1, addItem, put back when it did not).
    fn eject(&mut self, c: P, me: &Cont) -> bool {
        let f = dir_of(&self.prop(c, "facing"));
        let Some(to) = self.cont_at(off(c, f)) else { return false };
        let face = f ^ 1;
        let d = self.d.clone();
        if self.slots(&to, face).iter().all(|&i| self.slot(&to, i).map_or(false, |it| it.n >= it.max(&d))) { return false; }
        for i in 0..me.len() {
            let Some(it) = self.slot(me, i) else { continue };
            self.put(me, i, Some(it.with(it.n - 1)));
            if self.add_item(Some(me), &to, it.with(1), Some(face)).is_none() { self.changed(&to); return true; }
            self.put(me, i, Some(it));
        }
        false
    }
    /// HopperBlockEntity.suckInItems: from the container above through its DOWN face slots (the first slot that gives one item); with no
    /// container there, the item entities in SUCK_AABB unless the block above is a full collision cube (beehives and bee nests do not block).
    fn suck_in(&mut self, c: P, me: &Cont) -> bool {
        let above = off(c, UP);
        if let Some(from) = self.cont_at(above) {
            for i in self.slots(&from, DOWN) {
                let Some(it) = self.slot(&from, i) else { continue };
                if !self.can_take(&from, i, &it) { continue; }
                self.put(&from, i, Some(it.with(it.n - 1)));
                if self.add_item(Some(&from), me, it.with(1), None).is_none() { self.changed(&from); return true; }
                self.put(&from, i, Some(it));
            }
            return false;
        }
        let st = self.s.blk(above[0], above[1], above[2]).unwrap_or(self.d.air);
        if crate::fluid::full_cube(&self.d, st) && !matches!(self.d.block(st).name.as_str(), "beehive" | "bee_nest") { return false; }
        let b = suck_box(c);
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && crate::fluid::meets(&crate::fluid::bbox(e.pos), &b)).map(|e| e.id).collect();
        ids.into_iter().any(|id| self.absorb(me, id))
    }
    /// HopperBlockEntity.addItem(container, itemEntity): the entity's whole stack offered; all taken: the entity is discarded (true); else it
    /// keeps the rest (false: a partial take does not count as a move).
    fn absorb(&mut self, me: &Cont, id: u32) -> bool {
        let Some(ix) = self.s.fl.items.iter().position(|e| e.id == id && e.n > 0) else { return false };
        let (n, item) = (self.s.fl.items[ix].n, self.s.fl.items[ix].item.clone());
        let stack = self.ent_items.get(&id).map_or_else(|| Item::new(&item, n), |t| t.with(n));
        match self.add_item(None, me, stack, None) {
            None => { self.s.fl.items[ix].n = 0; true }
            Some(rest) => {
                if rest.n != n { self.s.fl.items[ix].n = rest.n; self.s.fl.ev.push(crate::fluid::ItemEv::Count(id, rest.n)); }
                false
            }
        }
    }
}

/// The hopper minecart's side of HopperBlockEntity (ride/cart.rs): its Items are a container at a cell of their own.
impl Server {
    /// HopperBlockEntity.suckInItems for a hopper that is not grid aligned: from the container at `above` through its down face (one item
    /// of the first slot that gives), else the item entities in `bx`. True when something moved.
    pub fn suck_into_cell(&mut self, above: P, cell: P, n: usize, bx: [f64; 6]) -> bool {
        let me = Cont { cells: vec![cell], size: n, ck: Ck::Plain };
        self.items_at(cell, n);
        if let Some(from) = self.cont_at(above) {
            for i in self.slots(&from, DOWN) {
                let Some(it) = self.slot(&from, i) else { continue };
                if !self.can_take(&from, i, &it) { continue; }
                self.put(&from, i, Some(it.with(it.n - 1)));
                if self.add_item(Some(&from), &me, it.with(1), None).is_none() { self.changed(&from); return true; }
                self.put(&from, i, Some(it));
            }
            return false;
        }
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && crate::fluid::meets(&crate::fluid::bbox(e.pos), &bx)).map(|e| e.id).collect();
        ids.into_iter().any(|id| self.absorb(&me, id))
    }
    /// HopperBlockEntity.addItem(container, itemEntity) into the container at `cell`.
    pub fn absorb_into_cell(&mut self, cell: P, n: usize, id: u32) -> bool { self.items_at(cell, n); let me = Cont { cells: vec![cell], size: n, ck: Ck::Plain }; self.absorb(&me, id) }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use super::*;
    fn tick(s: &mut Server, n: usize) { for _ in 0..n { q(s, r#"{"op":"tick"}"#); } }
    fn count(s: &Server, c: P) -> u32 { s.bes.get(&c).map_or(0, |v| v.iter().flatten().map(|i| i.n).sum()) }
    /// A hopper chain moves one item per 8 game ticks through each hopper: a hopper that receives into its empty inventory from a hopper
    /// that ticked earlier in the same tick (the next one in the ticker list) gets cooldown 8 - 1 = 7, so the item goes on at the next
    /// hopper's own pace; placed in the other order (the receiver ticks first) it gets 8.
    #[test]
    fn a_hopper_chain_moves_one_item_per_8_ticks_and_hands_on_the_cooldown() {
        let mut s = world();
        // A (placed first, ticks first) -> B -> C, facing east
        for x in 0..3 { cmd(&mut s, &format!("setblock {} 64 0 minecraft:hopper[facing=east]", x)); }
        cmd(&mut s, "setblock 3 64 0 minecraft:chest");
        cmd(&mut s, "item replace block 0 64 0 container.0 with minecraft:cobblestone 4");
        let mut seen = vec![];
        for t in 0..40 { tick(&mut s, 1); seen.push((t, count(&s, [0, 64, 0]), count(&s, [1, 64, 0]), count(&s, [2, 64, 0]), count(&s, [3, 64, 0]))); }
        // first item: A moves at tick 0 (cooldown -1 -> off), B receives with A ticked before B -> B.ticked (last tick) < A.ticked: k = 0, 8
        let arrive: Vec<usize> = (1..=4).map(|n| seen.iter().position(|r| r.4 == n).unwrap()).collect();
        assert_eq!(arrive.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), vec![8, 8, 8], "{:?}", seen);
        // the receiver ticks first: C (placed first) <- B <- A placed after it
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:hopper[facing=east]");
        cmd(&mut s, "setblock 0 64 0 minecraft:hopper[facing=east]");
        cmd(&mut s, "item replace block 0 64 0 container.0 with minecraft:cobblestone 1");
        tick(&mut s, 1);
        // the source (ticking second) put the item into B, which had already ticked this game tick: 8 - 1
        assert_eq!((count(&s, [1, 64, 0]), s.hop.get(&[1, 64, 0]).unwrap().cooldown), (1, 7));
        let mut s = world();
        cmd(&mut s, "setblock 0 64 0 minecraft:hopper[facing=east]");
        cmd(&mut s, "setblock 1 64 0 minecraft:hopper[facing=east]");
        cmd(&mut s, "item replace block 0 64 0 container.0 with minecraft:cobblestone 1");
        tick(&mut s, 1);
        // the source ticks first: B ticks after it in the same tick, so its 8 counts down at once to 7
        assert_eq!((count(&s, [1, 64, 0]), s.hop.get(&[1, 64, 0]).unwrap().cooldown), (1, 7));
        tick(&mut s, 7);
        assert_eq!(s.hop.get(&[1, 64, 0]).unwrap().cooldown, 0);
    }
    /// A dropper puts its item into the lowest slot that is empty or takes it (HopperBlockEntity.addItem), not the first matching stack; an
    /// empty hopper it feeds goes on cooldown 8. A chest broken by redstone (a piston's destroy here: setblock destroy) spills its stacks
    /// in pieces of 10..30 with no pickup delay (Containers.dropItemStack).
    #[test]
    fn dropper_insertion_and_container_spills() {
        let mut s = world();
        cmd(&mut s, "setblock 0 64 0 minecraft:dropper[facing=east]");
        cmd(&mut s, "setblock 1 64 0 minecraft:chest");
        cmd(&mut s, "item replace block 0 64 0 container.0 with minecraft:cobblestone 2");
        cmd(&mut s, "item replace block 1 64 0 container.5 with minecraft:cobblestone 3");
        cmd(&mut s, "setblock 0 64 1 minecraft:redstone_block");
        tick(&mut s, 4);
        let v = s.bes.get(&[1, 64, 0]).unwrap().clone();
        assert_eq!((v[0].as_ref().map(|i| i.n), v[5].as_ref().map(|i| i.n)), (Some(1), Some(3)));
        let mut s = world();
        cmd(&mut s, "setblock 0 64 0 minecraft:dropper[facing=east]");
        cmd(&mut s, "setblock 1 64 0 minecraft:hopper[facing=down]");
        cmd(&mut s, "item replace block 0 64 0 container.0 with minecraft:cobblestone 2");
        cmd(&mut s, "setblock 0 64 1 minecraft:redstone_block");
        tick(&mut s, 4);
        assert_eq!(count(&s, [1, 64, 0]), 1);
        assert!((1..=8).contains(&s.hop.get(&[1, 64, 0]).unwrap().cooldown));
        cmd(&mut s, "setblock 3 64 3 minecraft:chest");
        cmd(&mut s, "item replace block 3 64 3 container.0 with minecraft:dirt 64");
        q(&mut s, r#"{"op":"cmd","line":"setblock 3 64 3 minecraft:air destroy"}"#);
        let parts: Vec<(u32, i32)> = s.s.fl.items.iter().filter(|e| e.item == "dirt").map(|e| (e.n, e.delay)).collect();
        assert_eq!(parts.iter().map(|p| p.0).sum::<u32>(), 64);
        assert!(parts.len() >= 3 && parts.iter().all(|p| p.1 == 0 && p.0 <= 30), "{:?}", parts);
    }
    /// The comparator reads a double chest as one (the same level from either half) and a chest with a conductor above either half as 0
    /// (ChestBlock.getAnalogOutputSignal -> getContainer(..., false)); a hopper is never blocked that way.
    #[test]
    fn comparators_on_double_and_blocked_chests() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:chest[facing=south,type=right]");
        cmd(&mut s, "setblock 2 64 0 minecraft:chest[facing=south,type=left]");
        cmd(&mut s, "setblock 0 64 0 minecraft:comparator[facing=east]");
        cmd(&mut s, "setblock 3 64 0 minecraft:comparator[facing=west]");
        cmd(&mut s, "item replace block 2 64 0 container.0 with minecraft:dirt 64");
        // the item command tells no comparator (ItemCommands.setBlockItem: no setChanged; the real server, scripts/dt): a block beside each does
        cmd(&mut s, "setblock 0 64 1 minecraft:stone"); cmd(&mut s, "setblock 3 64 1 minecraft:stone");
        tick(&mut s, 4);
        // 64 of 54 x 64: f = 1/54, level 1, on both sides
        assert_eq!(cmd(&mut s, "execute if block 0 64 0 minecraft:comparator[powered=true]"), "Test passed");
        assert_eq!(cmd(&mut s, "execute if block 3 64 0 minecraft:comparator[powered=true]"), "Test passed");
        // stone over the left half blocks the pair: the next change reads 0 from either side
        cmd(&mut s, "setblock 2 65 0 minecraft:stone");
        for k in 1..4 { cmd(&mut s, &format!("item replace block 2 64 0 container.{} with minecraft:dirt 64", k)); }
        cmd(&mut s, "setblock 0 64 1 minecraft:glass"); cmd(&mut s, "setblock 3 64 1 minecraft:glass");
        tick(&mut s, 4);
        assert_eq!(cmd(&mut s, "execute if block 0 64 0 minecraft:comparator[powered=false]"), "Test passed");
        assert_eq!(cmd(&mut s, "execute if block 3 64 0 minecraft:comparator[powered=false]"), "Test passed");
        // a hopper still pulls from the blocked chest (getContainer(..., true))
        cmd(&mut s, "setblock 1 63 0 minecraft:hopper");
        tick(&mut s, 1);
        assert_eq!(count(&s, [1, 63, 0]), 1);
    }
    /// A hopper under a double chest pulls the right half's slots first (CompoundContainer), slot 0 up; a hopper facing a furnace fills the
    /// input from above and only fuel from the side; a locked hopper does nothing; a comparator follows the hopper's fill.
    #[test]
    fn suck_order_furnace_faces_lock_and_comparator() {
        let mut s = world();
        cmd(&mut s, "setblock 1 65 0 minecraft:chest[facing=south,type=right]");
        cmd(&mut s, "setblock 2 65 0 minecraft:chest[facing=south,type=left]");
        cmd(&mut s, "item replace block 2 65 0 container.0 with minecraft:dirt 1");
        cmd(&mut s, "item replace block 1 65 0 container.5 with minecraft:stone 1");
        cmd(&mut s, "setblock 1 64 0 minecraft:hopper[facing=down]");
        cmd(&mut s, "setblock 2 64 0 minecraft:hopper[facing=down]");
        tick(&mut s, 1);
        // both hoppers see the same compound: the right half (x 1) first
        let h1 = s.bes.get(&[1, 64, 0]).unwrap()[0].clone().unwrap();
        let h2 = s.bes.get(&[2, 64, 0]).unwrap()[0].clone().unwrap();
        assert_eq!((h1.id.as_str(), h2.id.as_str()), ("stone", "dirt"));
        // furnace faces
        let mut s = world();
        cmd(&mut s, "setblock 0 64 0 minecraft:furnace");
        cmd(&mut s, "setblock 0 65 0 minecraft:hopper[facing=down]");
        cmd(&mut s, "setblock 1 64 0 minecraft:hopper[facing=west]");
        cmd(&mut s, "item replace block 0 65 0 container.0 with minecraft:raw_iron 1");
        cmd(&mut s, "item replace block 1 64 0 container.0 with minecraft:raw_iron 1");
        cmd(&mut s, "item replace block 1 64 0 container.1 with minecraft:coal 1");
        tick(&mut s, 1);
        let f = s.bes.get(&[0, 64, 0]).unwrap().clone();
        assert_eq!((f[0].as_ref().map(|i| i.id.as_str()), f[1].as_ref().map(|i| i.id.as_str())), (Some("raw_iron"), Some("coal")), "input from above, fuel from the side (not the iron)");
        assert_eq!(count(&s, [1, 64, 0]), 1);
        // locked (a powered block beside): nothing moves
        let mut s = world();
        cmd(&mut s, "setblock 0 64 0 minecraft:hopper[facing=east]");
        cmd(&mut s, "setblock 1 64 0 minecraft:chest");
        cmd(&mut s, "setblock 0 64 1 minecraft:redstone_block");
        cmd(&mut s, "item replace block 0 64 0 container.0 with minecraft:dirt 5");
        tick(&mut s, 20);
        assert_eq!((count(&s, [0, 64, 0]), count(&s, [1, 64, 0])), (5, 0));
        // unlocked: one item per 8 ticks into the chest; a comparator reading the hopper follows (5 of 320: level 1, then 0)
        cmd(&mut s, "setblock 0 64 1 minecraft:air");
        cmd(&mut s, "setblock 0 64 -1 minecraft:comparator[facing=south]");
        tick(&mut s, 41);
        assert_eq!((count(&s, [0, 64, 0]), count(&s, [1, 64, 0])), (0, 5));
        assert_eq!(cmd(&mut s, "execute if block 0 64 -1 minecraft:comparator[powered=false]"), "Test passed");
    }
    /// Items over the hopper are taken: a stack dropped onto it goes in through entityInside (the stack's whole count); a stack bigger
    /// than the room left is taken in part and the rest stays an entity.
    #[test]
    fn a_hopper_takes_item_entities_whole_or_in_part() {
        let mut s = world();
        cmd(&mut s, "setblock 6 64 6 minecraft:hopper");
        let id = crate::fluid::spawn(&mut s.s, "cobblestone", 20, [6.5, 66.0, 6.5], [0.0; 3], 0);
        tick(&mut s, 30);
        assert_eq!(count(&s, [6, 64, 6]), 20);
        assert!(s.s.fl.items.iter().all(|e| e.id != id));
        // four full slots and one with 60: an entity of 10 leaves 6
        for k in 0..4 { cmd(&mut s, &format!("item replace block 6 64 6 container.{} with minecraft:stone 64", k)); }
        cmd(&mut s, "item replace block 6 64 6 container.4 with minecraft:dirt 60");
        let id = crate::fluid::spawn(&mut s.s, "dirt", 10, [6.5, 65.0, 6.5], [0.0; 3], 0);
        tick(&mut s, 3);
        assert_eq!(s.s.fl.items.iter().find(|e| e.id == id).map(|e| e.n), Some(6));
        assert_eq!(s.bes.get(&[6, 64, 6]).unwrap()[4].as_ref().map(|i| i.n), Some(64));
    }
}
