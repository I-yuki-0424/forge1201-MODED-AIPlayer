//! Item entities as the clients see them (fluid.rs moves them; this file spawns them, tells the clients and gives them to players), and the
//! world rules' effects that reach the server: redstone.rs's drops and dispensers, the comparators' reading of container contents.
//!
//! Packets follow ServerEntity / ChunkMap.TrackedEntity for an item (EntityType.ITEM: updateInterval 20, trackDeltas): spawn_entity with the
//! motion and entity_metadata with the stack when it appears; every 20 ticks of its life the position (entity_teleport) when it moved and the
//! motion (entity_velocity) when it changed (Vec3.distanceToSqr > 1e-7); entity_metadata when its count changes (merge, a partial pickup);
//! collect (ClientboundTakeItemEntityPacket) on a pickup, entity_destroy when it is gone. Every player tracks every item (no view distance).
//! Item entities keep their components here (`ent_items`): fluid.rs knows only the item name, the count and a key of the components (for
//! merging). A container broken by a world rule spills through Containers.dropItemStack (pieces of 10..30, no pickup delay) after the
//! block's own drop; a dropper inserts by HopperBlockEntity.addItem (hopper.rs).
use super::containers::container_of;
use super::items::Item;
use super::Server;
use crate::fluid::{self, ItemEv};
use crate::json::J;
use crate::redstone::{self, Effect};

/// Client entity ids of item entities: fluid.rs counts from Sim::next_id (shared with mobs); this offset keeps them apart from the players'.
pub const ITEM_EID: i64 = 1 << 20;

/// Vanilla ClientboundSetEntityMotionPacket: blocks per tick x 8000, clamped to 3.9 blocks per tick.
fn vel_json(v: [f64; 3]) -> J { let q = |x: f64| J::n((x.clamp(-3.9, 3.9) * 8000.0) as i64 as f64); J::o(vec![("x", q(v[0])), ("y", q(v[1])), ("z", q(v[2]))]) }

impl Server {
    // ---- spawning (each names the vanilla call it stands for) ----
    /// The entity's stack with its components; fluid.rs merges items only with the same components (`key`).
    pub(super) fn keep(&mut self, id: u32, it: Item) {
        if it.c != Default::default() {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", it.c).hash(&mut h);
            if let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == id) { e.key = h.finish() | 1; }
        }
        self.ent_items.insert(id, it);
    }
    /// Player.drop(stack, false, true): the Q key, a click outside a window, THROW clicks, a stack a closed menu could not put back.
    pub fn throw(&mut self, pi: usize, it: Item) {
        if it.n == 0 { return; }
        let p = &self.players[pi];
        let id = fluid::toss(&mut self.s, p.eye(), p.yaw, p.pitch, &it.id, it.n);
        self.keep(id, it);
    }
    /// Block.popResource: a stack at a cell (a container's spill that the pack could not take, a block destroyed by a piston or by water).
    pub fn pop(&mut self, c: [i32; 3], it: Item) {
        if it.n == 0 { return; }
        let id = fluid::pop_resource(&mut self.s, c, &it.id, it.n);
        self.keep(id, it);
    }
    /// Containers.dropContents(level, pos, container): every slot's stack through Containers.dropItemStack at the cell (10..30 a piece, no
    /// pickup delay); an empty slot of the container's `size` draws its position too (dropItemStack draws it before its loop).
    pub fn drop_contents(&mut self, c: [i32; 3], items: Vec<super::items::Slot>, size: usize) {
        let n = items.len().max(size);
        let mut items = items.into_iter();
        for _ in 0..n {
            let at = [c[0] as f64, c[1] as f64, c[2] as f64];
            match items.next().flatten() {
                Some(it) => for (id, n) in fluid::drop_item_stack(&mut self.s, at, &it.id, it.n) { self.keep(id, it.with(n)); },
                None => { fluid::drop_item_stack(&mut self.s, at, "air", 0); }
            }
        }
    }
    /// The give command's rest that did not fit (GiveCommand: an item entity at the player, no pickup delay).
    pub fn give_rest(&mut self, pi: usize, it: Item) {
        let p = self.players[pi].pos;
        let id = fluid::spawn(&mut self.s, &it.id, it.n, p, [0.0; 3], 0);
        self.keep(id, it);
    }
    /// Inventory.dropAll on death: Player.drop(stack, true, false) per stack.
    pub fn drop_all(&mut self, pi: usize, items: Vec<Item>) {
        let eye = self.players[pi].eye();
        let stacks: Vec<(String, u32)> = items.iter().map(|i| (i.id.clone(), i.n)).collect();
        let ids = fluid::drop_pack(&mut self.s, eye, &stacks);
        for (id, it) in ids.into_iter().zip(items) { self.keep(id, it); }
    }
    /// `kill @e[type=item ...]`: the item entities within `distance` of `at` (all without it). Returns how many.
    pub fn kill_items(&mut self, at: [f64; 3], within: Option<f64>) -> usize {
        let near = |p: [f64; 3]| within.map_or(true, |r| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f64>() <= r * r);
        let mut n = 0;
        for e in self.s.fl.items.iter_mut().filter(|e| e.n > 0 && near(e.pos)) { e.n = 0; n += 1; }
        let ev = &mut self.s.fl.ev;
        self.s.fl.items.retain(|e| { if e.n == 0 { ev.push(ItemEv::Gone(e.id)); } e.n > 0 });
        n
    }
    /// The item entities within `r` of `at` (execute if entity @e[type=item,distance=..r], data get entity ... Item).
    pub fn items_near(&self, at: [f64; 3], r: f64) -> Vec<Item> {
        self.s.fl.items.iter().filter(|e| e.n > 0 && (0..3).map(|k| (e.pos[k] - at[k]).powi(2)).sum::<f64>() <= r * r)
            .map(|e| self.ent_items.get(&e.id).map_or_else(|| Item::new(&e.item, e.n), |t| t.with(e.n))).collect()
    }

    // ---- the clients' view ----
    fn to_all(&mut self, name: &str, p: J) { for pi in 0..self.players.len() { self.send(pi, name, p.clone()); } }
    fn item_of(&self, id: u32) -> Option<(Item, [f64; 3], [f64; 3])> {
        let e = self.s.fl.items.iter().find(|e| e.id == id)?;
        let it = self.ent_items.get(&id).map_or_else(|| Item::new(&e.item, e.n), |t| t.with(e.n));
        Some((it, e.pos, e.vel))
    }
    /// ServerEntity.sendPairingData for one item to one player (a join sees the items already there).
    pub fn pair_items(&mut self, pi: usize) {
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0).map(|e| e.id).collect();
        for id in ids { if let Some((it, pos, vel)) = self.item_of(id) { for (name, p) in spawn_packets(id, &it, pos, vel) { self.send(pi, name, p); } } }   // spawn_packets: one bundle
    }
    /// fluid.rs's events since the last call as packets: spawn, count, gone.
    pub fn flush_items(&mut self) {
        for ev in std::mem::take(&mut self.s.fl.ev) {
            match ev {
                ItemEv::Spawn(id) => if let Some((it, pos, vel)) = self.item_of(id) {
                    self.sent_ents.insert(id, (pos, vel));
                    // ServerEntity.addPairing for every player: one bundle each (ChunkMap.TrackedEntity.updatePlayers)
                    let pk = spawn_packets(id, &it, pos, vel);
                    for pi in 0..self.players.len() { for (name, p) in pk.iter() { self.send(pi, name, p.clone()); } }
                },
                ItemEv::Count(id, _) => if let Some((it, ..)) = self.item_of(id) { self.to_all("entity_metadata", J::o(vec![("entityId", J::n((ITEM_EID + id as i64) as f64)), ("item", it.json())])); },
                ItemEv::Gone(id) => {
                    self.ent_items.remove(&id);
                    if self.sent_ents.remove(&id).is_some() { self.to_all("entity_destroy", J::o(vec![("entityIds", J::Arr(vec![J::n((ITEM_EID + id as i64) as f64)]))])); }
                }
            }
        }
    }
    /// ServerEntity.sendChanges every updateInterval (20) ticks of each item's life: the position when it moved, the motion when it changed.
    pub fn track_items(&mut self) {
        let due: Vec<(u32, [f64; 3], [f64; 3], bool)> = self.s.fl.items.iter().filter(|e| e.n > 0 && e.ticks > 0 && e.ticks % 20 == 0).map(|e| (e.id, e.pos, e.vel, e.ground)).collect();
        for (id, pos, vel, ground) in due {
            let Some(&(p0, v0)) = self.sent_ents.get(&id) else { continue };
            let eid = J::n((ITEM_EID + id as i64) as f64);
            let moved = (0..3).any(|k| ((pos[k] * 4096.0).round() - (p0[k] * 4096.0).round()).abs() >= 1.0);
            if moved { self.to_all("entity_teleport", J::o(vec![("entityId", eid.clone()), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("yaw", J::n(0)), ("pitch", J::n(0)), ("onGround", J::Bool(ground))])); }
            let dv: f64 = (0..3).map(|k| (vel[k] - v0[k]).powi(2)).sum();
            let still = vel.iter().all(|v| *v == 0.0);
            let changed = dv > 1e-7 || (dv > 0.0 && still);
            if changed { self.to_all("entity_velocity", J::o(vec![("entityId", eid), ("velocity", vel_json(vel))])); }
            self.sent_ents.insert(id, (if moved { pos } else { p0 }, if changed { vel } else { v0 }));
        }
    }
    /// Player.aiStep -> touch -> ItemEntity.playerTouch for every living player who is not a spectator (Inventory.add takes what fits; the
    /// stack keeps its components), with the collect packet (Player.take).
    pub fn pick_up(&mut self) {
        let who: Vec<(u32, [f64; 3], f64)> = self.players.iter().filter(|p| !p.dead && p.gm != 3).map(|p| (p.eid as u32, p.pos, if p.sneak { 1.5 } else { 1.8 })).collect();
        if who.is_empty() || self.s.fl.items.is_empty() { return; }
        let d = self.d.clone();
        let (players, ents) = (&mut self.players, &self.ent_items);
        let got = fluid::pickups(&mut self.s, &who, &mut |ent, pid, item, n| {
            let Some(p) = players.iter_mut().find(|p| p.eid as u32 == pid) else { return 0 };
            let it = ents.get(&ent).map_or_else(|| Item::new(item, n), |t| t.with(n));
            n - p.add(it, &d).map_or(0, |l| l.n)
        });
        for g in got {
            self.to_all("collect", J::o(vec![("collectedEntityId", J::n((ITEM_EID + g.entity as i64) as f64)), ("collectorEntityId", J::n(g.player)), ("pickupItemCount", J::n(g.n))]));
        }
    }

    // ---- redstone's side ----
    /// AbstractContainerMenu.getRedstoneSignalFromContainer of the container at `c` (a double chest as one CompoundContainer, the right half
    /// first: the float sum's order): the fill fraction, each stack counted against Container.getMaxStackSize = min(99, its max),
    /// lerpDiscrete(f, 0, 15) = floor(f * 14) + (f > 0). A blocked chest (ChestBlock.isChestBlockedAt) reads 0: redstone.rs checks that when
    /// the comparator reads.
    pub fn signal_of(&self, c: [i32; 3]) -> i32 {
        if self.name_at(c) == "crafter" { return self.crafter_signal(c); }
        if let Some(v) = self.dt9_signal(c) { return v; }                              // jukeboxes, lecterns (unit DT9)                // CrafterBlock.getAnalogOutputSignal (crafter.rs)
        let mut cells = vec![c];
        if let Some(o) = self.chest_partner(c) { if self.prop(c, "type") == "right" { cells.push(o); } else { cells.insert(0, o); } }
        let (mut f, mut size) = (0.0f32, 0usize);
        for k in &cells {
            let Some((_, n)) = container_of(&self.name_at(*k)) else { continue };
            size += n;
            let peek = if self.wgen.is_some() { self.loot_peek(*k) } else { None };   // packed loot (unit W9)
            if let Some(v) = peek.as_ref().or(self.bes.get(k)) { for it in v.iter().flatten() { f += it.n as f32 / it.max(&self.d).min(99) as f32; } }
        }
        if size == 0 { return 0; }
        f /= size as f32;
        (f * 14.0).floor() as i32 + (f > 0.0) as i32
    }
    /// After a request that touched block-entity Items: every container whose comparator reading changed tells redstone.rs
    /// (BlockEntity.setChanged -> Level.updateNeighbourForOutputSignal).
    pub fn refresh_signals(&mut self) {
        if !self.be_dirty { return; }
        self.be_dirty = false;
        let mut cells: Vec<[i32; 3]> = self.bes.keys().copied().collect();
        let halves: Vec<[i32; 3]> = cells.iter().filter_map(|c| self.chest_partner(*c)).collect();
        cells.extend(halves);
        cells.extend(self.signals.borrow().keys().copied());
        cells.sort(); cells.dedup();
        let mut changed = vec![];
        for c in cells {
            let v = self.signal_of(c);
            let old = self.signals.borrow().get(&c).copied().unwrap_or(0);
            if v != old { if v == 0 { self.signals.borrow_mut().remove(&c); } else { self.signals.borrow_mut().insert(c, v); } changed.push(c); }
        }
        for c in changed { redstone::container_changed(&mut self.s, c); }
    }
    /// BlockEntity.setChanged of the container at `c` -> Level.updateNeighbourForOutputSignal, at once: the readings of it and of its
    /// double-chest partner brought up to date, then its comparators told (FullNeighborUpdate, whether or not the reading changed).
    pub fn container_touched(&mut self, c: [i32; 3]) {
        self.container_silent(c);
        redstone::container_changed(&mut self.s, c);
    }
    /// Container.setItem without setChanged (ItemCommands.setBlockItem): the readings brought up to date, no comparator told, so one reads
    /// the new contents only when something else updates it (as vanilla's comparators read the live container then).
    pub fn container_silent(&mut self, c: [i32; 3]) {
        let mut cells = vec![c];
        if let Some(o) = self.chest_partner(c) { cells.push(o); }
        for k in cells { let v = self.signal_of(k); if v == 0 { self.signals.borrow_mut().remove(&k); } else { self.signals.borrow_mut().insert(k, v); } }
    }
    /// redstone.rs's effects: blocks destroyed with drops (a container's Items spill too: Containers.dropContents), droppers and dispensers firing.
    pub fn effects(&mut self) {
        for e in std::mem::take(&mut self.s.rs.out) {
            match e {
                // Level.destroyBlock: Block.dropResources first, then setBlock -> onRemove -> Containers.dropContentsOnDestroy
                Effect::Drop(c, st) => {
                    let name = self.d.block(st).name.clone();
                    self.drop_resources(c, st);   // the loot table (unit DT7)
                    if container_of(&name).is_some() || self.bes.contains_key(&c) { let v = self.drop_be(c); let n = container_of(&name).filter(|_| !super::containers::is_shulker(&name)).map_or(0, |k| k.1); self.drop_contents(c, v, n); }
                }
                Effect::Fire(c) => self.dispense(c),
                // CrafterBlock.dispenseFrom (crafter.rs)
                Effect::Craft(c) => self.crafter_dispense(c),
                Effect::LevelEvent(ty, c, data) => self.level_event(ty, c, data as i32),
                Effect::Golem(c) => { self.spawn_player_golem(c); }
                // the snow golem's pattern (mob/illager/snow.rs)
                Effect::SnowGolem(c) => { self.spawn_snow_golem(c); }
                // WitherSkullBlock.checkSpawn (mob/boss/wither.rs)
                Effect::Wither(c) => { self.wither_check_spawn(c); }
                Effect::Shriek(c) => { self.shrieker_respond(c); }
                // turtle eggs, frogspawn, sniffer eggs (mob/hatch.rs)
                Effect::Hatch { kind, pos, yaw, home } => self.hatch_spawn(kind, pos, yaw, home),
                Effect::Draw => { let _ = self.s.rt.random.next_float(); }
                // a container's open / close sound (components.rs container_sound); the pitch is drawn here when drops were waiting
                Effect::Sound { pos, name, vol, pitch } => { let pitch = pitch.unwrap_or_else(|| self.s.rt.random.next_float() * 0.1f32 + 0.9f32); self.play_sound(None, pos, name, super::sound::BLOCKS, vol, pitch); }
                Effect::Note(c) => { self.game_event(super::mob::boss::vibration::Ge::NoteBlockPlay, super::mob::boss::vibration::center(c), None, None); }
            }
        }
    }
    /// DispenserBlock.dispenseFrom / DropperBlock.dispenseFrom: one item of a random filled slot (DispenserBlockEntity.getRandomSlot); a dropper
    /// puts it into the container in front (HopperBlockEntity.addItem), else both throw it (DefaultDispenseItemBehavior.spawnItem, speed 6);
    /// a dispenser empties a water or lava bucket into the cell in front and fills an empty bucket from a source there (DispenseItemBehavior
    /// of BucketItem); every other item is thrown.
    fn dispense(&mut self, c: [i32; 3]) {
        let name = self.name_at(c);
        if name != "dropper" && name != "dispenser" { return; }
        let f = super::place::DIRS.iter().find(|d| d.0 == self.prop_at(c, "facing")).map(|d| d.1).unwrap_or([0, 0, -1]);
        let front = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
        let slots: Vec<usize> = self.be(c).map_or(vec![], |v| (0..v.len()).filter(|&k| v[k].is_some()).collect());
        if slots.is_empty() { return; }                                                    // level event 1001: the click, nothing else
        // DispenserBlockEntity.getRandomSlot(level.random): every filled slot replaces the pick with chance 1 / (filled so far)
        let mut k = slots[0];
        for (j, &sl) in slots.iter().enumerate() { if self.s.rt.random.next_int_b(j as i32 + 1) == 0 { k = sl; } }
        let Some(it) = self.be(c).and_then(|v| v[k].clone()) else { return };
        let one = it.with(1);
        let take = |s: &mut Server| { if let Some(v) = s.be(c) { if let Some(x) = v[k].as_mut() { x.n -= 1; if x.n == 0 { v[k] = None; } } } };
        if name == "dropper" {
            if let Some(to) = self.cont_at(front) {
                // DropperBlock.dispenseFrom: HopperBlockEntity.addItem(dropper, container in front, one, facing.opposite) (the lowest slot that
                // is empty or takes it; face slots; the target's setChanged), then the dropper's setItem (its setChanged)
                let me = self.cont_at(c);
                let taken = self.add_item(me.as_ref(), &to, one, Some(super::place::DIRS.iter().position(|d| d.1 == [-f[0], -f[1], -f[2]]).unwrap_or(0))).is_none();
                if taken { take(self); }
                // the dropper's setItem(i, rest): limitSize(getMaxStackSize(stack)) cuts an overstacked stack to its item's size (unit DT9)
                let max = it.max(&self.d).min(99);
                if let Some(v) = self.be(c) { if let Some(x) = v[k].as_mut() { if x.n > max { x.n = max; } } }
                self.container_touched(c);
                return;
            }
        }
        // ProjectileDispenseBehavior, ShulkerBoxDispenseBehavior (dispense.rs)
        if name == "dispenser" && self.dispense_more(c, f, k, &one) { self.container_touched(c); return; }
        // BoatDispenseItemBehavior, MinecartItem's DISPENSE_ITEM_BEHAVIOR (mob/ride)
        if name == "dispenser" && self.dispense_vehicle(c, f, &one.id) { take(self); self.container_touched(c); return; }
        // DispenseItemBehavior.bootStrap: TNT primes in front (PrimedTnt at the cell's bottom centre); flint and steel lights fire where
        // BaseFireBlock.canBePlacedAt, else primes a TNT block, else fails (the item stays, no throw); shears with nothing to shear fail
        if name == "dispenser" && matches!(one.id.as_str(), "tnt" | "flint_and_steel" | "shears") {
            match one.id.as_str() {
                "tnt" => { take(self); self.prime_tnt(front, None, None); }
                "flint_and_steel" => {
                    let ok = if crate::fire::can_be_placed_at(&self.s, front) { let st = crate::fire::fire_state(&self.s, front); redstone::level_set(&mut self.s, front, st, 3); true }
                        else if self.light_block(front) { true }   // CampfireBlock / CandleBlock / CandleCakeBlock.canLight (unit DT7)
                        else if self.name_at(front) == "tnt" { self.prime_tnt(front, None, None); let a = self.d.air; redstone::level_set(&mut self.s, front, a, 3); true } else { false };
                    if ok { if let Some(v) = self.be(c) { if let Some(x) = v[k].as_mut() { x.c.damage += 1; if x.c.damage >= 64 { v[k] = None; } } } }
                }
                // ShearsDispenseItemBehavior.tryShearBeehive (unit DT7)
                _ => if self.shear_hive(front) { if let Some(v) = self.be(c) { if let Some(x) = v[k].as_mut() { x.c.damage += 1; if x.c.damage >= 238 { v[k] = None; } } } },
            }
            self.container_touched(c);
            return;
        }
        // the bone meal behaviour (OptionalDispenseItemBehavior): growCrop, else growWaterPlant in front; one used on success (bonemeal.rs)
        if name == "dispenser" && one.id == "bone_meal" { if crate::bonemeal::dispense(&mut self.s, front) { take(self); } self.container_touched(c); return; }
        // the glass bottle and honeycomb behaviours (unit DT7: dt7.rs)
        if name == "dispenser" && self.dispense_dt7(c, f, k, &it) { self.container_touched(c); return; }
        if name == "dispenser" && matches!(one.id.as_str(), "water_bucket" | "lava_bucket" | "bucket" | "powder_snow_bucket") {
            // DispenseItemBehavior of the buckets: BucketItem.emptyContents / BucketPickup.pickupBlock at the cell in front, the stack
            // consumed with the remainder (consumeWithRemainder: the slot itself when it held one, else the dispenser's first free or
            // matching slot, else thrown); nothing to empty into or pick up: thrown like any item (DefaultDispenseItemBehavior)
            let got = if one.id == "bucket" { crate::fluid::fill_bucket(&mut self.s, front) } else if one.id == "powder_snow_bucket" { self.place_powder_snow(front) } else if crate::fluid::empty_bucket(&mut self.s, front, &one.id) { Some("bucket") } else { None };
            if let Some(o) = got {
                let rem = Item::new(o, 1);
                if it.n <= 1 { if let Some(v) = self.be(c) { v[k] = Some(rem); } }
                else {
                    take(self);
                    let d = self.d.clone();
                    let mut put = false;
                    if let Some(v) = self.be(c) { if let Some(s) = v.iter_mut().find(|s| s.as_ref().map_or(true, |h| h.same(&rem) && h.n < rem.max(&d))) { match s { Some(h) => h.n += 1, None => *s = Some(rem.clone()) } put = true; } }
                    if !put { self.throw_from(c, f, rem); }
                }
                self.container_touched(c);
                return;
            }
        }
        take(self);
        self.throw_from(c, f, one);
        self.container_touched(c);
    }
    /// DefaultDispenseItemBehavior.spawnItem: from DispenserBlock.getDispensePosition (0.7 out of the centre along the facing, lowered), speed 6
    /// with a triangle spread, pickup delay 0.
    pub(super) fn throw_from(&mut self, c: [i32; 3], f: [i32; 3], one: Item) {
        // DispenserBlock.getDispensePosition: 0.7 out of the centre along the facing; spawnItem lowers it and throws with a triangle spread
        let mut pos = [c[0] as f64 + 0.5 + 0.7 * f[0] as f64, c[1] as f64 + 0.5 + 0.7 * f[1] as f64, c[2] as f64 + 0.5 + 0.7 * f[2] as f64];
        pos[1] -= if f[1] != 0 { 0.125 } else { 0.15625 };
        // new ItemEntity(level, x, y, z, stack) draws its motion from level.random first; then spawnItem's speed and triangles
        let r = &mut self.s.rt.random;
        fluid::item_ctor_motion(r);
        let g = r.next_double() * 0.1 + 0.2;
        let vel = [r.triangle(f[0] as f64 * g, 0.0172275 * 6.0), r.triangle(0.2, 0.0172275 * 6.0), r.triangle(f[2] as f64 * g, 0.0172275 * 6.0)];
        let id = fluid::spawn(&mut self.s, &one.id, 1, pos, vel, 0);
        self.keep(id, one);
    }
    pub(super) fn prop_at(&self, c: [i32; 3], k: &str) -> String { self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop_any(b, k)).unwrap_or_default() }
}

/// ServerEntity.addPairing of an item as one bundle: spawn_entity (ClientboundAddEntityPacket: the item's position and motion; the front end
/// adds the uuid and the entity type), its stack (SynchedEntityData DATA_ITEM) and ClientboundSetEntityMotionPacket (sendPairingData, trackDeltas:
/// the 1.21.1 client takes the motion only from this packet, Entity.recreateFromPacket ignores the one in the add packet; unit h-proj).
fn spawn_packets(id: u32, it: &Item, pos: [f64; 3], vel: [f64; 3]) -> Vec<(&'static str, J)> {
    let eid = J::n((ITEM_EID + id as i64) as f64);
    vec![("bundle_delimiter", J::o(vec![])),
         ("spawn_entity", J::o(vec![("entityId", eid.clone()), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("velocity", vel_json(vel))])),
         ("entity_metadata", J::o(vec![("entityId", eid.clone()), ("item", it.json())])),
         ("entity_velocity", J::o(vec![("entityId", eid), ("velocity", vel_json(vel))])),
         ("bundle_delimiter", J::o(vec![]))]
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, put, q, world};
    use super::*;
    fn all(a: &J, name: &str, into: &mut Vec<J>) { for p in a.get("out").arr() { if p.at(1).s() == name { into.push(p.at(2).clone()); } } }
    fn ticks(s: &mut Server, n: usize, name: &str) -> Vec<J> { let mut v = vec![]; for _ in 0..n { let a = q(s, r#"{"op":"tick"}"#); all(&a, name, &mut v); } v }
    fn join_b(s: &mut Server, x: f64, z: f64) {
        q(s, r#"{"op":"join","p":"B"}"#); q(s, r#"{"op":"confirm","p":"B","tp":1}"#);
        q(s, &format!(r#"{{"op":"move","p":"B","x":{},"y":64,"z":{},"ground":true}}"#, x, z));
    }
    /// A stack thrown with Q flies about 3.5 blocks ahead; the player standing there picks it up after the 40-tick delay: spawn_entity and its
    /// stack to everyone, collect, entity_destroy; the thrower's hand is empty, the catcher has the stack.
    #[test]
    fn a_toss_is_picked_up_by_another_player_after_40_ticks() {
        let mut s = world();
        join_b(&mut s, 0.5, 3.6);
        cmd(&mut s, "give A minecraft:cobblestone 5");
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"yaw":0,"pitch":0,"ground":true}"#);
        let a = q(&mut s, r#"{"op":"dig","p":"A","status":3,"x":0,"y":0,"z":0,"face":0}"#);
        let mut spawn = vec![]; all(&a, "spawn_entity", &mut spawn);
        assert_eq!(spawn.len(), 2, "one spawn_entity per player");
        assert!(s.players[0].inv[36].is_none());
        let before = ticks(&mut s, 38, "collect");
        assert!(before.is_empty(), "not before the pickup delay");
        let mut got = ticks(&mut s, 10, "collect");
        assert!(!got.is_empty());
        let c = got.remove(0);
        assert_eq!((c.get("collectorEntityId").i(), c.get("pickupItemCount").i()), (s.players[1].eid as i64, 5));
        assert_eq!(cmd(&mut s, "clear B minecraft:cobblestone 0"), "Found 5 matching item(s) on player B");
        assert!(s.s.fl.items.is_empty());
    }
    /// Dying drops the pack as item entities that keep their components; kill @e[type=item] removes them.
    #[test]
    fn death_drops_the_pack_as_item_entities() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:torch 5");
        cmd(&mut s, "give A minecraft:diamond_pickaxe[enchantments={levels:{\"minecraft:efficiency\":5}}]");
        cmd(&mut s, "kill A");
        assert_eq!(s.s.fl.items.len(), 2);
        assert!(s.ent_items.values().any(|i| i.id == "diamond_pickaxe" && i.level("efficiency") == 5));
        assert_eq!(cmd(&mut s, "execute if entity @e[type=item,distance=..3]"), "Test passed, count: 2");
        assert_eq!(cmd(&mut s, "kill @e[type=item]"), "Killed 2 entities");
        assert!(s.s.fl.items.is_empty());
    }
    /// A water bucket used looking down at the floor ahead: the source appears, the hand holds an empty bucket, and the water spreads over the
    /// next ticks, each change sent on its tick.
    #[test]
    fn water_from_a_bucket_spreads() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:water_bucket");
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"yaw":0,"pitch":45,"ground":true}"#);
        let a = q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":7}"#);
        assert_eq!(s.name_at([0, 64, 2]), "water");
        // the source goes to the clients with the next tick's block changes (ChunkHolder.broadcastChanges), not from the packet's handler
        assert!(a.get("changes").arr().is_empty());
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert!(a.get("changes").arr().iter().any(|c| c.at(0).i() == 0 && c.at(1).i() == 64 && c.at(2).i() == 2));
        assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.id.as_str()), Some("bucket"));
        let mut changed = 0;
        for _ in 0..40 { let a = q(&mut s, r#"{"op":"tick"}"#); changed += a.get("changes").arr().len(); }
        assert_eq!(s.name_at([0, 64, 6]), "water");
        assert!(changed > 20, "{} changes", changed);
        // and back into the bucket
        q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":8}"#);
        assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.id.as_str()), Some("water_bucket"));
    }
    /// A lever pulled by a right click powers the piston next to it: it extends (moving_piston, then the head) within a few ticks.
    #[test]
    fn a_lever_powers_a_piston_that_extends() {
        let mut s = world();
        cmd(&mut s, "setblock 2 64 0 minecraft:piston[facing=up]");
        cmd(&mut s, "setblock 1 64 0 minecraft:lever[face=floor,facing=east]");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":0.1,"cz":0.5,"seq":2}"#);
        assert_eq!(cmd(&mut s, "execute if block 1 64 0 minecraft:lever[powered=true]"), "Test passed");
        let mut seen = vec![];
        for _ in 0..4 { let a = q(&mut s, r#"{"op":"tick"}"#); for c in a.get("changes").arr() { seen.push(s.d.block(c.at(3).i() as u16).name.clone()); } }
        assert_eq!(cmd(&mut s, "execute if block 2 64 0 minecraft:piston[extended=true]"), "Test passed");
        assert_eq!(s.name_at([2, 65, 0]), "piston_head");
        assert!(seen.iter().any(|n| n == "moving_piston"), "{:?}", seen);
    }
    /// A log in the 2x2 grid shows four planks in the result slot; a shift click crafts them into the pack and empties the grid.
    #[test]
    fn a_crafted_plank() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:oak_log 2");
        let st = s.players[0].inv_state;
        q(&mut s, &format!(r#"{{"op":"click","p":"A","win":0,"state":{},"slot":36,"button":0,"mode":0,"changed":[],"carried":null}}"#, st));
        let st = s.players[0].inv_state;
        let a = q(&mut s, &format!(r#"{{"op":"click","p":"A","win":0,"state":{},"slot":1,"button":1,"mode":0,"changed":[],"carried":null}}"#, st));
        let mut sl = vec![]; all(&a, "set_slot", &mut sl);
        assert!(sl.iter().any(|p| p.get("slot").i() == 0 && p.get("item").get("id").s() == "oak_planks" && p.get("item").get("n").i() == 4), "{:?}", sl.iter().map(|x| x.dump()).collect::<Vec<_>>());
        let st = s.players[0].inv_state;
        q(&mut s, &format!(r#"{{"op":"click","p":"A","win":0,"state":{},"slot":0,"button":0,"mode":1,"changed":[],"carried":null}}"#, st));
        assert_eq!(cmd(&mut s, "clear A minecraft:oak_planks 0"), "Found 4 matching item(s) on player A");
        assert!(s.players[0].inv[1].is_none() && s.players[0].inv[0].is_none());
        // the second log is still on the cursor
        assert_eq!(s.players[0].carried.as_ref().map(|i| i.n), Some(1));
    }
    /// A comparator reads a chest the command filled; a dropper powered by a lever throws one item of its contents.
    #[test]
    fn comparators_read_containers_and_droppers_fire() {
        let mut s = world();
        cmd(&mut s, "setblock 5 64 0 minecraft:chest");
        cmd(&mut s, "setblock 6 64 0 minecraft:comparator[facing=west]");
        q(&mut s, r#"{"op":"cmd","line":"item replace block 5 64 0 container.0 with minecraft:dirt 64"}"#);
        // the item command tells no comparator (ItemCommands.setBlockItem: no setChanged; the real server, scripts/dt): a block beside it does
        cmd(&mut s, "setblock 6 64 1 minecraft:stone");
        for _ in 0..4 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(cmd(&mut s, "execute if block 6 64 0 minecraft:comparator[powered=true]"), "Test passed");
        cmd(&mut s, "setblock 3 64 3 minecraft:dropper[facing=up]");
        q(&mut s, r#"{"op":"cmd","line":"item replace block 3 64 3 container.4 with minecraft:cobblestone 3"}"#);
        cmd(&mut s, "setblock 2 64 3 minecraft:lever[face=floor,facing=east]");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":64,"z":3,"face":1,"cx":0.5,"cy":0.1,"cz":0.5}"#);
        let sp = ticks(&mut s, 6, "spawn_entity");
        assert_eq!(sp.len(), 1);
        assert_eq!(s.bes.get(&[3, 64, 3]).and_then(|v| v[4].clone()).map(|i| i.n), Some(2));
    }
    /// Flint and steel on the floor of an empty obsidian frame lights a portal (axis x); a furnace smelts raw iron with coal in 200 ticks.
    #[test]
    fn portals_light_and_furnaces_smelt() {
        let mut s = world();
        cmd(&mut s, "fill 10 64 3 13 68 3 minecraft:obsidian");
        cmd(&mut s, "fill 11 65 3 12 67 3 minecraft:air");
        cmd(&mut s, "give A minecraft:flint_and_steel");
        put(&mut s, 0, 11.5, 64.0, 1.5);
        q(&mut s, r#"{"op":"move","p":"A","x":11.5,"y":64,"z":1.5,"yaw":0,"pitch":20,"ground":true}"#);
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":11,"y":64,"z":3,"face":1,"cx":0.5,"cy":1,"cz":0.5}"#);
        assert_eq!(cmd(&mut s, "execute if block 12 67 3 minecraft:nether_portal[axis=x]"), "Test passed");
        assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.c.damage), Some(1));
        cmd(&mut s, "setblock 3 64 6 minecraft:furnace");
        cmd(&mut s, "item replace block 3 64 6 container.0 with minecraft:raw_iron 2");
        cmd(&mut s, "item replace block 3 64 6 container.1 with minecraft:coal 1");
        for _ in 0..201 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.bes.get(&[3, 64, 6]).and_then(|v| v[2].clone()), Some(Item::new("iron_ingot", 1)));
        assert_eq!(cmd(&mut s, "execute if block 3 64 6 minecraft:furnace[lit=true]"), "Test passed");
    }
}
