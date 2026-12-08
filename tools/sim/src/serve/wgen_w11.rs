//! Unit W11 of TASK-20261203-089 (docs/proposed/fabric-engine/unit-W11.md): the entities of the chunks beyond the window load and unload
//! with them (EntityStorage / PersistentEntitySectionManager), and a generating level's players' views load over the window's edge.
//! - Unloading (wgen_w10.rs `w10_unload_pass`): the entities of a chunk that leaves are written with it (saving on: the level's save writes
//!   entities/r.x.z.mca, as PersistentEntitySectionManager.processChunkUnload -> storeChunkSections -> EntityStorage.storeEntities; saving
//!   off: their tags parked with the chunk) and leave the level (Entity.setRemoved(UNLOADED_TO_CHUNK): no drops, no death, the clients told
//!   they are gone). Persistence plays no part: a despawning mob is stored as a persistent one (checkDespawn alone removes mobs).
//! - Entities that moved into a chunk that is not loaded are in a HIDDEN section: they do not tick (ServerLevel.tick's entityTickList holds
//!   only the TICKING sections' entities; `w11_skip`, hooked into tick_mobs) and at the next unload pass they are stored as vanilla's
//!   autoSave stores a HIDDEN chunk's sections (merged with what the chunk's storage holds: save.rs keeps the stored list and adds them).
//! - Loading: a chunk read from a region file gets its entities from entities/ (w10_attach: EntityStorage.loadEntities, the item entities
//!   too: `w11_load_items`), a parked chunk its parked tags (EntityType.loadEntitiesRecursive of each).
//! - The view (`w11_view`): a level whose window its region files did not hold entirely (the generator made some of it) loads and makes
//!   every chunk of its players' views, from inside the window too (vanilla's player tickets); a level opened on a window its region files
//!   hold entirely is the fixed set its opener chose (the CI worlds: the cached world's radius; the tests' saved worlds) and grows only once
//!   a player leaves it (unit W10).
use super::super::Server;
use crate::nbt::N;
use crate::wg::fx::{FxMap, FxSet};

type C = (i32, i32);
fn of(p: [f64; 3]) -> C { ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4) }
fn num(n: Option<&N>) -> Option<f64> { match n? { N::Float(x) => Some(*x as f64), N::Double(x) => Some(*x), x => Some(x.int() as f64) } }
fn list3(n: Option<&N>) -> Option<[f64; 3]> { let l = n?.list(); if l.len() == 3 { Some([num(l.first())?, num(l.get(1))?, num(l.get(2))?]) } else { None } }

impl Server {
    /// Whether the level's players' views load chunks over the window's edge while they stand inside it: generation on and the window not
    /// held entirely by the region files (some of it generated, or still missing). Decided at the level's first tick (module doc).
    pub(crate) fn w11_view(&self) -> bool {
        if let Some(v) = self.w10.view { return v; }
        let Some(g) = self.wgen.as_ref() else { return false };
        g.chunks > 0 || self.s.tile.chunks.iter().any(|c| c.is_none())
    }
    /// ServerLevel.tick's entity loop: an entity whose chunk is not loaded is in a HIDDEN section and is not ticked (nor asked to despawn).
    /// Only while the level follows its players (the fixed window keeps its old entity loop).
    pub fn w11_skip(&self, e: super::super::mob::Ent) -> bool {
        use super::super::mob::Ent;
        let p = match e {
            Ent::Mob(id) => match self.ents.get(id) { Some(m) => m.pos, None => return false },
            Ent::Vehicle(id) => match self.vehicle(id) { Some(v) => v.pos, None => return false },
            Ent::Arrow(id) => match self.ents.arrows.iter().find(|a| a.id == id) { Some(a) => a.pos, None => return false },
            Ent::Tnt(id) => match self.ents.tnt.iter().find(|t| t.id == id) { Some(t) => t.pos, None => return false },
            Ent::Thrown(_) | Ent::Player(_) => return false,
        };
        let c = of(p);
        !self.s.tile.has(c.0, c.1)
    }

    /// The chunks holding an entity the level stores (the root mobs and vehicles, arrows, primed TNT, falling blocks, knots, snowballs,
    /// fireballs, experience orbs, end crystals, items), from their positions.
    pub(super) fn w11_entity_chunks(&self) -> FxSet<C> {
        let mut v: FxSet<C> = self.ents.live().map(|m| of(m.pos)).collect();
        v.extend(self.ents.ride.vehicles.iter().flatten().filter(|x| !x.removed).map(|x| of(x.pos)));
        v.extend(self.ents.arrows.iter().filter(|a| !a.removed).map(|a| of(a.pos)));
        v.extend(self.ents.tnt.iter().filter(|t| !t.removed).map(|t| of(t.pos)));
        v.extend(self.s.rt.falling.iter().filter(|e| !e.gone).map(|e| of(e.pos)));
        v.extend(self.ents.leash.knots.iter().filter(|k| !k.removed).map(|k| of(k.at())));
        v.extend(self.ents.ill.snowballs.iter().filter(|x| !x.removed).map(|x| of(x.pos)));
        v.extend(self.ents.neth.balls.iter().filter(|x| !x.removed).map(|x| of(x.pos)));
        v.extend(self.ents.thrown.orbs.iter().filter(|x| !x.removed).map(|x| of(x.pos)));
        v.extend(self.ents.boss.dragon.crystals.iter().filter(|x| !x.removed).map(|x| of(x.pos)));
        v.extend(self.s.fl.items.iter().filter(|e| e.n > 0).map(|e| of(e.pos)));
        v
    }
    /// The saved tags (Entity.save, as save.rs writes them) of the entities in the chunks of `sel`, by chunk, in the save's order.
    pub(super) fn w11_tags(&self, sel: &FxSet<C>) -> FxMap<C, Vec<N>> {
        let mut out: FxMap<C, Vec<N>> = FxMap::default();
        for (c, t) in self.more_entity_tags() { if sel.contains(&c) { out.entry(c).or_default().push(t); } }
        for x in self.ents.boss.dragon.crystals.iter().filter(|x| !x.removed && sel.contains(&of(x.pos))) {
            if let Some(mut t) = self.save_crystal(x.id) { t.put("UUID", crate::nbt::uuid(x.uuid)); out.entry(of(x.pos)).or_default().push(t); }
        }
        for e in self.s.fl.items.iter().filter(|e| e.n > 0 && sel.contains(&of(e.pos))) { out.entry(of(e.pos)).or_default().push(self.item_ent_tag(e)); }
        out
    }
    /// Entity.setRemoved(UNLOADED_TO_CHUNK) of every stored entity in the chunks of `sel` (a root with its passengers): out of the level,
    /// the clients told; no drops, no death, a boat's lead kept in its tag (not dropped). The number removed.
    pub(super) fn w11_remove(&mut self, sel: &FxSet<C>) -> usize {
        let mut n = 0;
        let roots: Vec<i32> = self.ents.live().filter(|m| sel.contains(&of(m.pos))).map(|m| m.id)
            .chain(self.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed && sel.contains(&of(v.pos))).map(|v| v.id)).collect();
        let mut tree: Vec<i32> = vec![];
        for id in roots {
            if self.vehicle_id(id).is_some() { continue; }
            let ps = self.passengers_of(id);
            if ps.len() == 1 && self.players.iter().any(|p| p.eid == ps[0]) { continue; }
            let mut stack = vec![id];
            while let Some(e) = stack.pop() { if tree.contains(&e) || self.players.iter().any(|p| p.eid == e) { continue; } tree.push(e); stack.extend(self.passengers_of(e)); }
        }
        for id in tree {
            if let Some(m) = self.ents.get_mut(id) { m.removed = true; n += 1; }
            else if let Some(v) = self.vehicle_mut(id) { v.leash = None; v.removed = true; n += 1; }
        }
        for a in self.ents.arrows.iter_mut().filter(|a| !a.removed && sel.contains(&of(a.pos))) { a.removed = true; n += 1; }
        for t in self.ents.tnt.iter_mut().filter(|t| !t.removed && sel.contains(&of(t.pos))) { t.removed = true; n += 1; }
        for e in self.s.rt.falling.iter_mut().filter(|e| !e.gone && sel.contains(&of(e.pos))) { e.gone = true; n += 1; }
        for k in self.ents.leash.knots.iter_mut().filter(|k| !k.removed && sel.contains(&of(k.at()))) { k.removed = true; n += 1; }
        for x in self.ents.ill.snowballs.iter_mut().filter(|x| !x.removed && sel.contains(&of(x.pos))) { x.removed = true; n += 1; }
        for x in self.ents.neth.balls.iter_mut().filter(|x| !x.removed && sel.contains(&of(x.pos))) { x.removed = true; n += 1; }
        for x in self.ents.thrown.orbs.iter_mut().filter(|x| !x.removed && sel.contains(&of(x.pos))) { x.removed = true; n += 1; }
        for x in self.ents.boss.dragon.crystals.iter_mut().filter(|x| !x.removed && sel.contains(&of(x.pos))) { x.removed = true; n += 1; }
        let items: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && sel.contains(&of(e.pos))).map(|e| e.id).collect();
        for e in self.s.fl.items.iter_mut().filter(|e| items.contains(&e.id)) { e.n = 0; }
        for id in &items { self.ent_items.remove(id); }
        n += items.len();
        crate::fluid::sweep(&mut self.s);
        self.sweep_ents();
        self.sweep_knots();
        self.w10.ent_unloads += n;
        n
    }
    /// The entity folder (the save folder's first, then the world's own) whose storage holds chunk `c`. Unit P03: the first folder with
    /// the region file decides (the save folder's file is the newer copy of the world's: a chunk it removed has no entities left).
    pub(super) fn w11_entity_dir(&self, c: C) -> Option<String> {
        let (d, r) = self.w10_dirs("entities").into_iter().find_map(|d| crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", d, c.0.div_euclid(32), c.1.div_euclid(32))).ok().map(|r| (d, r)))?;
        r.has(c.0.rem_euclid(32) as usize, c.1.rem_euclid(32) as usize).then_some(d)
    }
    /// The chunks whose moved-in entities were stored while they were not loaded and that are loaded now (generated, or read): their
    /// stored entities come in (PersistentEntitySectionManager.requestChunkLoad when the chunk's sections become visible).
    pub(super) fn w11_stored_tick(&mut self) {
        let now: Vec<C> = self.w10.stored.iter().copied().filter(|c| self.s.tile.has(c.0, c.1)).collect();
        for c in now {
            self.w10.stored.remove(&c);
            let Some(ed) = self.w11_entity_dir(c) else { continue };
            self.load_entities(&ed, c.0, c.1, 0);
            self.w11_load_items(&ed, c);
        }
    }
    /// EntityType.loadEntitiesRecursive of parked tags (a chunk parked with saving off coming back).
    pub(super) fn w11_load_tags(&mut self, tags: Vec<N>) {
        for t in tags {
            let ok = if t.get("id").map_or("", |x| x.str()) == "minecraft:item" { self.w11_load_item(&t).is_some() } else { self.load_entity(&t).is_some() };
            if ok { self.w10.ent_restores += 1; }
        }
    }
    /// The item entities of chunk `c` from the entity storage in `dir` (EntityStorage.loadEntities; the other types: saved.rs load_entities).
    pub(super) fn w11_load_items(&mut self, dir: &str, c: C) -> usize {
        let Ok(mut reg) = crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, c.0.div_euclid(32), c.1.div_euclid(32))) else { return 0 };
        let (lx, lz) = (c.0.rem_euclid(32) as usize, c.1.rem_euclid(32) as usize);
        if !reg.has(lx, lz) { return 0; }
        let Ok(Some(root)) = reg.chunk_nbt(lx, lz) else { return 0 };
        let mut n = 0;
        for e in root.get("Entities").map_or(&[][..], |l| l.list()) {
            if e.get("id").map_or("", |x| x.str()) == "minecraft:item" && self.w11_load_item(e).is_some() { n += 1; }
        }
        n
    }
    /// ItemEntity.readAdditionalSaveData with Entity.load: Pos, Motion (a component over 10 zeroed), Rotation, FallDistance, Fire, OnGround,
    /// Health, Age, PickupDelay, Item (an empty stack: the entity is discarded). The new id.
    fn w11_load_item(&mut self, t: &N) -> Option<u32> {
        let it = super::super::items::Item::from_nbt(&super::super::saved::to_item_nbt(t.get("Item")?), &self.d)?;
        let pos = list3(t.get("Pos")).filter(|p| p.iter().all(|v| v.is_finite()))?;
        let vel = list3(t.get("Motion")).map_or([0.0; 3], |v| v.map(|x| if x.abs() > 10.0 { 0.0 } else { x }));
        let int = |k: &str, d: i64| t.get(k).map_or(d, |v| v.int());
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, pos, vel, int("PickupDelay", 0) as i32);
        let uuid = match t.get("UUID") { Some(N::Ints(v)) if v.len() == 4 => v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128), _ => 0 };
        if let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == id) {
            e.ground = int("OnGround", 0) != 0; e.age = int("Age", 0) as i32; e.hp = int("Health", 5) as f64; e.fire = int("Fire", -1) as i32;
            e.fall = num(t.get("FallDistance")).unwrap_or(0.0) as f32; e.key = uuid as u64;
            if let Some(y) = num(t.get("Rotation").and_then(|r| r.list().first())) { e.yrot = y as f32; }
        }
        self.ent_items.insert(id, it);
        Some(id)
    }
}

#[cfg(test)]
#[path = "wgen_w11_tests.rs"]
mod tests;
