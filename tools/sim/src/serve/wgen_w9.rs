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
        for (id, v, how) in list { self.w9_make(&id, v, how); }
        if had { self.s.rt.random.swap_alt(None); }
    }
    fn w9_make(&mut self, id: &str, v: [f64; 3], how: How) {
        let before = self.next_eid;
        self.w9_make_one(id, v, how);
        #[cfg(test)]
        MADE.with(|m| m.borrow_mut().extend(before..self.next_eid));
        let _ = before;
    }
    fn w9_make_one(&mut self, id: &str, v: [f64; 3], how: How) {
        let kind = Kind::of(id);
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

#[cfg(test)]
thread_local!(/** The entity ids w9_spawn made (tests). */ pub static MADE: std::cell::RefCell<Vec<i32>> = const { std::cell::RefCell::new(Vec::new()) });

#[cfg(test)]
#[path = "wgen_w9_tests.rs"]
mod tests;
