//! Unit W9: the structure pieces' entities join the level as vanilla makes them (the sink's `How`, wg/structure/tmpl.rs):
//!   StructureTemplate.placeEntities: EntityType.create(the template's tag with Pos, without UUID), moveTo with the rotated / mirrored yaw,
//!     finalizeSpawn(STRUCTURE) when the piece's settings finalize entities (the jigsaw pieces: villagers keep their template type and
//!     profession and get AssignProfessionWhenSpawned, cats roll their variant, iron golems and the villages' animals their draws);
//!   the pieces' own mobs: SwampHutPiece's witch and black cat, the monument's elder guardians, the ocean ruins' drowned (persistent,
//!     finalizeSpawn), WoodlandMansionPiece's markers ("Mage" an evoker, "Warrior" a vindicator, "Group of Allays" nextInt(3) + 1 allays;
//!     persistent, finalizeSpawn), EndCityPiece's Sentry shulkers (setPos only).
//!   Every draw (finalizeSpawn's, the allays' count) is on the WorldGenRegion's random of the chunk being decorated:
//!   RandomState.getOrCreateRandomFactory("minecraft:worldgen_region_random").at(the chunk's world position), fresh for each chunk's
//!   FEATURES step, standing in for the level's random while the chunk's entities are made (as unit W8 does for spawnOriginalMobs).
use super::super::mob::ride::{vcell, VKind};
use super::super::mob::Kind;
use super::super::Server;
use super::Gen;
use crate::nbt::N;
use crate::wg::structure::tmpl::How;

impl Server {
    /// The entities the pieces left in chunk `c`, in the order the pieces made them, when `c` is FULL.
    pub(super) fn w9_spawn(&mut self, g: &Gen, c: (i32, i32), list: Vec<(String, [f64; 3], How)>) {
        let (i, j) = (c.0 * 16, c.1 * 16);
        let region = g.wg.map(|wg| wg.rs.random.from_hash_of("minecraft:worldgen_region_random").fork_positional().at(i, 0, j));
        let had = region.is_some();
        if let Some(rr) = region { self.s.rt.random.swap_alt(Some(rr)); }
        for (id, v, how) in list { self.w9_make(g, &id, v, how); }
        if had { self.s.rt.random.swap_alt(None); }
    }
    fn w9_make(&mut self, g: &Gen, id: &str, v: [f64; 3], how: How) {
        let before = self.next_eid;
        self.w9_make_one(g, id, v, how);
        #[cfg(test)]
        MADE.with(|m| m.borrow_mut().extend(before..self.next_eid));
        let _ = before;
    }
    fn w9_make_one(&mut self, g: &Gen, id: &str, v: [f64; 3], how: How) {
        let kind = Kind::of(id);
        // MineShaftCorridor.createChest's minecart (a vehicle with its loot table and seed; unpacked on first access)
        if let (Some(VKind::ChestMinecart), How::Template { nbt, .. }) = (VKind::of(id.trim_start_matches("minecraft:")), &how) {
            let Some(table) = nbt.get("LootTable").map(|t| t.str().to_string()) else { return };
            let seed = nbt.get("LootTableSeed").map_or(0, |v| v.int());
            let vid = self.add_vehicle(VKind::ChestMinecart, 0, v, 0.0);
            if let Ok(mut c) = g.maps.carts.lock() { c.insert(vid, (table, seed)); }
            return;
        }
        match how {
            How::Template { nbt, finalize } => {
                // a type the server does not model (a chest minecart, an item frame) is left out
                let Some(kind) = kind else { return };
                let yaw = nbt.get("Rotation").and_then(|r| r.list().first()).map_or(0.0, |x| if let N::Float(f) = x { *f } else { 0.0 });
                let mut m = self.new_mob(kind, v, yaw);
                self.read_entity(&mut m, &nbt);
                if finalize { let mut group = None; self.finalize_spawn(&mut m, "structure", &mut group); }
                self.add_mob(m);
            }
            How::Plain { finalize, persist, hut } => {
                let Some(kind) = kind else { return };
                let mut m = self.new_mob(kind, v, 0.0);
                if persist { m.persistent = true; }
                if finalize { let mut group = None; self.finalize_spawn(&mut m, "structure", &mut group); }
                // Cat.finalizeSpawn: inside a structure of CATS_SPAWN_AS_BLACK the variant is all black and the cat persistent
                if hut && kind == Kind::Cat { super::super::mob::pet::st(&mut m).variant = super::super::mob::pet::cat::ALL_BLACK; m.persistent = true; m.dirty.own = true; }
                self.add_mob(m);
            }
            How::Marker(name) => {
                let n = if name == "Group of Allays" { self.s.rt.random.next_int_b(3) + 1 } else { 1 };
                let Some(kind) = kind else { return };
                for _ in 0..n {
                    let mut m = self.new_mob(kind, v, 0.0);
                    m.persistent = true;
                    let mut group = None;
                    self.finalize_spawn(&mut m, "structure", &mut group);
                    self.add_mob(m);
                }
            }
            How::Bare => {
                // LivingEntity's constructor turns it by Math.random() * 2 pi degrees (unseeded): here 0
                let Some(kind) = kind else { return };
                let m = self.new_mob(kind, v, 0.0);
                self.add_mob(m);
            }
        }
    }
}

impl Server {
    /// ContainerEntity.unpackChestVehicleLootTable of a generated chest minecart (opened, broken, read by a hopper): LootTable.fill
    /// with ORIGIN = the cart's position and the table's seed (loot_fill::fill), the exploration maps resolved after.
    pub fn w9_unpack_cart(&mut self, id: i32) {
        let Some((table, seed)) = self.wgen.as_ref().and_then(|g| g.maps.carts.lock().ok()?.remove(&id)) else { return };
        let Some(pos) = self.ents.ride.vehicles.iter().flatten().find(|v| v.id == id).map(|v| v.pos) else { return };
        let d = self.d.clone();
        let mut x = super::super::loot::Ctx::new(&d);
        x.origin = pos;
        let mut slots = self.bes.remove(&vcell(id)).unwrap_or_default();
        if slots.len() != 27 { slots = vec![None; 27]; }
        let t = table.trim_start_matches("minecraft:").to_string();
        if seed != 0 { super::super::loot_fill::fill(&t, &x, &mut slots, &mut crate::jrand::JRandom::new(seed)); } else {
            let mut lv = std::mem::replace(&mut self.s.rt.random, crate::jrand::JRandom::new(0));
            super::super::loot_fill::fill(&t, &x, &mut slots, &mut lv);
            self.s.rt.random = lv;
        }
        if let Some(g) = self.wgen.as_mut() { g.w9_maps(&mut slots, pos); }
        self.bes.insert(vcell(id), slots);
    }
    /// ContainerEntity.addChestVehicleSaveData while the loot is packed: LootTable and LootTableSeed (when not 0) instead of Items.
    pub fn w9_cart_tag(&self, id: i32, t: &mut N) {
        let Some((table, seed)) = self.wgen.as_ref().and_then(|g| g.maps.carts.lock().ok()?.get(&id).cloned()) else { return };
        t.remove("Items");
        t.put("LootTable", N::Str(table));
        if seed != 0 { t.put("LootTableSeed", N::Long(seed)); }
    }
}

impl Gen {
    /// Unit W9: a flat level with structures (FlatLevelSource with structure_overrides, features and lakes off, generate_features on):
    /// the generator over the flat layers and its one biome, a decorator without features whose Placer places the overrides' structures
    /// (ChunkGenerator.applyBiomeDecoration: structure pieces step by step; FlatLevelGeneratorSettings.adjustGenerationSettings: no
    /// features). True when made (then the chunks go through the noise path's decoration); false keeps the plain layers. A flat level
    /// without structure_overrides is left as before (vanilla would take every structure set: not done), as are features or lakes on.
    pub(super) fn init_flat(&mut self) -> bool {
        if self.dec.is_some() { return true; }
        let super::Source::Flat(layers, biome) = &self.source else { return false };
        if !self.features || self.root.is_empty() { return false; }
        let Some(lvl) = crate::rsupport::read_gz_nbt(&format!("{}/level.dat", self.root)) else { return false };
        let key = super::super::dims::KEYS[self.dim as usize];
        let Some(set) = lvl.get("Data").and_then(|d| d.get("WorldGenSettings")).and_then(|w| w.get("dimensions")).and_then(|d| d.get(key)).and_then(|d| d.get("generator")).and_then(|g| g.get("settings")) else { return false };
        let on = |k: &str| set.get(k).map_or(false, |v| v.int() != 0);
        if on("features") || on("lakes") { return false; }
        let sets: Vec<String> = match set.get("structure_overrides") { Some(N::List(l)) => l.iter().map(|v| v.str().to_string()).collect(), Some(N::Str(x)) => vec![x.clone()], _ => return false };
        let b = crate::wg::feature::bs::bs();
        let mut column = vec![];
        for (st, h) in layers { let n = b.from_str(st).map_or_else(|| "minecraft:air".to_string(), |id| b.to_str(id)); for _ in 0..(*h).max(0) { column.push(n.clone()); } }
        let flat = crate::wg::Flat { column, biome: biome.clone(), sets };
        let Ok(wg) = crate::wg::WorldGen::new_flat(self.seed, flat) else { return false };
        let wg: &'static crate::wg::WorldGen = Box::leak(Box::new(wg));
        let Ok(mut dec) = crate::wg::feature::Decorator::new(wg) else { return false };
        dec.steps = vec![];
        dec.structures = Some(crate::wg::structure::place::Placer::new(wg));
        self.dec = Some(dec);
        self.wg = Some(wg);
        true
    }
}

#[cfg(test)]
thread_local!(/** The entity ids w9_spawn made (tests). */ pub static MADE: std::cell::RefCell<Vec<i32>> = const { std::cell::RefCell::new(Vec::new()) });

#[cfg(test)]
#[path = "wgen_w9_tests.rs"]
mod tests;
