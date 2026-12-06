//! Unit W10 of TASK-20261203-089 (docs/proposed/fabric-engine/unit-W10.md): the level follows its players beyond its initial window.
//! The window (serve::open's `--r`, dims.rs) stays the level's first extent, loaded as before and never unloaded; a chunk outside it comes
//! into the level (tile.rs `Extra`, after the window in every "all chunks" loop, by load sequence) when a player's view (the square of the
//! generation radius, SIM_GEN_RADIUS / SIM_VIEW) reaches it: read from the level's region file when saved there FULL (sections, biomes,
//! structures, light, block entities, scheduled ticks, entities, POI: ChunkSerializer.read / EntityStorage / SectionStorage), else made
//! by the generator (wgen.rs, as unit W6 makes a window chunk; the 5 x 5 the decoration reads is read from disk first where saved).
//! A chunk beyond the window that no player has had within the radius + 2 (vanilla's border chunks of the view) for `keep` ticks
//! leaves the level (ChunkMap.processUnloads): with saving on the level is saved first (ChunkMap.save) and the chunk is dropped with
//! what it holds; with saving off it is parked in memory with its cells (edits folded in) and biomes and comes back from there unchanged.
//! A chunk holding an entity, a block entity's contents or a scheduled tick stays loaded (nothing is lost; vanilla would save them).
use super::super::Server;
use super::Gen;
use crate::nbt::N;
use crate::tile::{Chunk, Section, MINY, SECS};
use crate::wg::fx::{FxMap, FxSet};
use std::collections::HashMap;
use std::rc::Rc;

/// SIM_FOLLOW=0 keeps the fixed window (chunks outside it stay unloaded, as before unit W10).
pub fn enabled() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_FOLLOW").map_or(true, |v| v != "0")) }
/// SIM_UNLOAD_TICKS: the ticks a chunk beyond the window stays loaded with no player near (default 100).
pub fn keep_ticks() -> i64 { static V: std::sync::OnceLock<i64> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_UNLOAD_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(100)) }

/// A chunk beyond the window parked with saving off: its cells and its biomes.
pub struct Parked { pub ch: Chunk, pub biomes: Option<Vec<[u16; 64]>> }

/// The level's state of following its players.
#[derive(Default)]
pub struct Follow {
    /// Off for this level (tests: the fixed window), the radius and the unload delay (None: SIM_GEN_RADIUS / SIM_UNLOAD_TICKS).
    pub off: bool, pub radius: Option<i32>, pub keep: Option<i64>,
    /// The last tick a player had each chunk beyond the window within the radius + 2.
    pub seen: FxMap<(i32, i32), i64>,
    /// The chunks beyond the window no region file holds FULL (looked up once; generated or left unloaded).
    pub absent: FxSet<(i32, i32)>,
    /// The chunks whose proto chunk (Status features / carvers) was looked up for the decorator.
    pub protos: FxSet<(i32, i32)>,
    /// The chunks parked with saving off, and the chunks whose parked cells differ from their stored copy (saved as changed).
    pub parked: FxMap<(i32, i32), Parked>, pub dirty: FxSet<(i32, i32)>,
    /// The players' chunks at the last load pass (the pass is skipped while they stay).
    last: Vec<(i32, i32)>,
    /// Counters: chunks read from region files, restored from the parked ones, unloaded, parked.
    pub reads: usize, pub restores: usize, pub unloads: usize, pub parks: usize,
}

/// The folder of storage `kind` (region, entities, poi) of dimension `dim` in world folder `root`.
fn kind_dir(root: &str, dim: u8, kind: &str) -> String { let r = super::region_dir(root, dim); format!("{}/{}", r.strip_suffix("/region").unwrap_or(&r), kind) }
/// The folder of storage `kind` beside a region folder.
fn beside(region: &str, kind: &str) -> String { format!("{}/{}", region.strip_suffix("/region").unwrap_or(region), kind) }

impl Server {
    fn w10_on(&self) -> bool { enabled() && !self.w10.off && !self.dims.root.is_empty() }
    /// Whether the level makes chunks outside its window (wgen.rs's filters): once a player stands outside it, or chunks beyond it are
    /// loaded. While every player stays inside the window the level is the fixed window as before (a view reaching over its edge
    /// included: the CI worlds' state stays byte-identical).
    pub(crate) fn w10_grows(&self) -> bool {
        if !self.w10_on() { return false; }
        let t = &self.s.tile;
        !t.extra.seq.is_empty() || self.players.iter().any(|p| !t.in_window((p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4))
    }
    fn w10_radius(&self) -> i32 { self.w10.radius.or(self.wgen.as_ref().and_then(|g| g.radius)).unwrap_or_else(super::radius) }
    /// The region folders a chunk is read from: the save folder's first (what the unloads saved), then the world's own.
    fn w10_dirs(&self, kind: &str) -> Vec<String> {
        let d = self.dims.dim;
        let mut v = vec![];
        if let Some(out) = self.save.dir.as_ref() { v.push(kind_dir(out, d, kind)); }
        let own = kind_dir(&self.dims.root, d, kind);
        if !v.contains(&own) { v.push(own); }
        v
    }

    /// The level's part of the tick before generation (tick_level): the chunks beyond the window within the players' radius read from
    /// their region files or restored from the parked ones (all of them: reading is cheap; generation keeps its budget), the chunks
    /// seen, the unloads.
    pub fn w10_tick(&mut self) {
        if !self.w10_on() { return; }
        let r = self.w10_radius();
        let centres: Vec<(i32, i32)> = self.players.iter().map(|p| ((p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4)).collect();
        let t = &self.s.tile;
        // while every player stands inside the window nothing comes or goes (the fixed window as before, `w10_grows`)
        let inside = |&(cx, cz): &(i32, i32), m: i32| t.in_window(cx - m, cz - m) && t.in_window(cx + m, cz + m);
        if centres.iter().all(|c| t.in_window(c.0, c.1)) && t.extra.seq.is_empty() { self.w10.last = centres; return; }
        if centres != self.w10.last {
            let mut want: Vec<(i32, (i32, i32))> = vec![];
            for &(cx, cz) in &centres {
                if inside(&(cx, cz), r) { continue; }
                for z in cz - r..=cz + r { for x in cx - r..=cx + r {
                    if t.in_window(x, z) || t.has(x, z) || (self.w10.absent.contains(&(x, z)) && !self.w10.parked.contains_key(&(x, z))) || want.iter().any(|e| e.1 == (x, z)) { continue; }
                    want.push((centres.iter().map(|&(a, b)| (x - a).abs().max((z - b).abs())).min().unwrap_or(0), (x, z)));
                } }
            }
            want.sort_by_key(|e| (e.0, e.1 .1, e.1 .0));
            let list: Vec<(i32, i32)> = want.into_iter().map(|e| e.1).collect();
            if !list.is_empty() { self.w10_load(&list); }
            // the chunks still missing are generated (gen_tick); keep the pass until none is
            let t = &self.s.tile;
            let done = centres.iter().all(|&(cx, cz)| (cz - r..=cz + r).all(|z| (cx - r..=cx + r).all(|x| t.has(x, z) || t.in_window(x, z) || (self.wgen.is_none() && self.w10.absent.contains(&(x, z))))));
            if done { self.w10.last = centres.clone(); }
        }
        let now = self.now;
        let m = r + 2;
        for &c in &self.s.tile.extra.seq {
            if centres.iter().any(|&(a, b)| (c.0 - a).abs() <= m && (c.1 - b).abs() <= m) { self.w10.seen.insert(c, now); }
        }
        if now % 20 == 0 { self.w10_unload_pass(); }
    }

    /// Brings the chunks of `list` (outside the window, not loaded) into the level from the parked ones or the region files, in order;
    /// a chunk neither holds is noted absent. The number brought in.
    pub fn w10_load(&mut self, list: &[(i32, i32)]) -> usize {
        let dirs = self.w10_dirs("region");
        let mut regs: HashMap<(usize, i32, i32), Option<crate::anvil::Region>> = HashMap::new();
        let mut n = 0;
        for &c in list {
            if self.s.tile.has(c.0, c.1) || self.s.tile.in_window(c.0, c.1) { continue; }
            if let Some(p) = self.w10.parked.remove(&c) {
                Rc::make_mut(&mut self.s.tile).put(c.0, c.1, p.ch);
                if let Some(b) = p.biomes { self.ents.biomes.map.insert(c, b); }
                self.w10_attach(c, None, None);
                self.w10.restores += 1; n += 1;
                continue;
            }
            let mut got = None;
            for (i, dir) in dirs.iter().enumerate() {
                let reg = regs.entry((i, c.0.div_euclid(32), c.1.div_euclid(32))).or_insert_with(|| crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, c.0.div_euclid(32), c.1.div_euclid(32))).ok());
                let Some(reg) = reg.as_mut() else { continue };
                let (lx, lz) = (c.0.rem_euclid(32) as usize, c.1.rem_euclid(32) as usize);
                if !reg.has(lx, lz) { continue; }
                if let Ok(Some(root)) = reg.chunk_nbt(lx, lz) { got = Some((root, dir.clone())); break; }
            }
            let Some((root, dir)) = got else { self.w10.absent.insert(c); continue };
            if self.w10_read(c, &root, &dir) { self.w10.reads += 1; n += 1; } else { self.w10.absent.insert(c); }
        }
        n
    }
    /// ChunkSerializer.read of a FULL chunk beyond the window: its sections into the level, biomes, structure starts and references,
    /// light; then what loads with it (`w10_attach`). False when the stored chunk is not FULL.
    fn w10_read(&mut self, c: (i32, i32), root: &N, dir: &str) -> bool {
        let mut unknown = HashMap::new();
        let Some(ch) = crate::anvil::chunk_sections(root, &self.d, &mut unknown) else { return false };
        Rc::make_mut(&mut self.s.tile).put(c.0, c.1, ch);
        if let Some(b) = crate::anvil::chunk_biomes(root, &mut self.ents.biomes.names) { self.ents.biomes.map.insert(c, b); }
        self.saved.structs.read(root, c.0, c.1);
        let light = crate::light::chunk_light(root, false);
        self.w10_attach(c, light, Some(dir));
        true
    }
    /// What comes into the level with a chunk: the column heights forgotten, its light (saved or lit), its sections in the random tick
    /// index, its POI (from the blocks, the stored free tickets), and from the files its block entities' contents, scheduled ticks and
    /// entities (EntityStorage.loadEntities of the chunk).
    fn w10_attach(&mut self, c: (i32, i32), light: Option<Vec<(i32, Option<crate::light::Layer>, Option<crate::light::Layer>)>>, dir: Option<&str>) {
        self.s.cols.borrow_mut().clear();
        crate::light::add_chunk_lit(&mut self.s, c.0, c.1, light);
        crate::ticking::add_chunk(&mut self.s, c.0, c.1);
        self.w8_poi(c);
        self.w10.seen.insert(c, self.now);
        let Some(dir) = dir else { return };
        self.load_chunk_extra_of(dir, &[c]);
        self.load_poi_tickets_of(&beside(dir, "poi"), &[c]);
        self.load_entities(&beside(dir, "entities"), c.0, c.1, 0);
    }

    /// The decorator's view of the chunks within 2 of the chunks `todo` about to be generated (wgen.rs gen_chunks): those beyond the
    /// window saved FULL are read into the level first (the decoration reads them as saved neighbours, as vanilla loads them), those
    /// saved as proto chunks (Status features / carvers) are read into the decorator once (as `load_protos` reads the window's).
    pub(super) fn w10_before_gen(&mut self, g: &mut Gen, todo: &[(i32, i32)]) {
        if !self.w10_grows() { return; }
        let mut ring: Vec<(i32, i32)> = vec![];
        for &(cx, cz) in todo { for dz in -2..=2 { for dx in -2..=2 {
            let c = (cx + dx, cz + dz);
            if !self.s.tile.in_window(c.0, c.1) && !self.s.tile.has(c.0, c.1) && !ring.contains(&c) { ring.push(c); }
        } } }
        ring.sort_by_key(|c| (c.1, c.0));
        let load: Vec<(i32, i32)> = ring.iter().copied().filter(|c| !self.w10.absent.contains(c) || self.w10.parked.contains_key(c)).collect();
        if !load.is_empty() { self.w10_load(&load); }
        let Some(dec) = g.dec.as_mut() else { return };
        let (min_y, h) = (dec.w.wg.level_min_y, dec.w.wg.level_height);
        let dirs = self.w10_dirs("region");
        for c in ring {
            if self.s.tile.has(c.0, c.1) || !self.w10.protos.insert(c) { continue; }
            let Some(dec) = g.dec.as_mut() else { return };
            if dec.w.chunks.contains_key(&c) { continue; }
            for dir in &dirs {
                let Ok(mut reg) = crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, c.0.div_euclid(32), c.1.div_euclid(32))) else { continue };
                let (lx, lz) = (c.0.rem_euclid(32) as usize, c.1.rem_euclid(32) as usize);
                if !reg.has(lx, lz) { continue; }
                let Ok(Some(root)) = reg.chunk_nbt(lx, lz) else { continue };
                if let Some(f) = self.proto_of(root, c, min_y, h) { dec.w.chunks.insert(c, f); }
                break;
            }
        }
    }

    // ---- unloading ----
    /// The chunks of the entities (mobs, items, arrows, primed TNT): a chunk holding one stays loaded.
    fn w10_entity_chunks(&self) -> FxSet<(i32, i32)> {
        let of = |p: [f64; 3]| ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4);
        let mut v: FxSet<(i32, i32)> = self.ents.mobs.iter().flatten().map(|m| of(m.pos)).collect();
        v.extend(self.s.fl.items.iter().filter(|e| e.n > 0).map(|e| of(e.pos)));
        v.extend(self.ents.arrows.iter().map(|a| of(a.pos)));
        v.extend(self.ents.tnt.iter().map(|t| of(t.pos)));
        v
    }
    /// ChunkMap.processUnloads for the chunks beyond the window: those not seen for `keep` ticks, in load order, leave the level.
    pub fn w10_unload_pass(&mut self) -> usize {
        let keep = self.w10.keep.unwrap_or_else(keep_ticks);
        let now = self.now;
        let old: Vec<(i32, i32)> = self.s.tile.extra.seq.iter().copied().filter(|c| now - self.w10.seen.get(c).copied().unwrap_or(i64::MIN / 2) >= keep).collect();
        if old.is_empty() { return 0; }
        let ents = self.w10_entity_chunks();
        let saving = self.save.dir.is_some() && !self.save.off;
        let mut edited: FxMap<(i32, i32), Vec<(i32, i32, i32)>> = FxMap::default();
        for &(x, y, z) in self.s.edits.keys() { edited.entry((x >> 4, z >> 4)).or_default().push((x, y, z)); }
        let held = |s: &Server, c: (i32, i32)| -> bool {
            ents.contains(&c) || s.bes.keys().any(|p| (p[0] >> 4, p[2] >> 4) == c) || !s.s.rs.ticks.of_chunk(c.0, c.1).is_empty() || !s.s.fl.ticks.of_chunk(c.0, c.1).is_empty()
                || s.dims.gateways.keys().any(|k| (k.1[0] >> 4, k.1[2] >> 4) == c) || s.forced.contains(&c)
        };
        // entities stay with their chunk loaded (they are not unloaded with it: see the unit doc)
        let go: Vec<(i32, i32)> = old.into_iter().filter(|&c| !ents.contains(&c) && (saving || !held(self, c))).collect();
        if go.is_empty() { return 0; }
        // ChunkMap.save before the unload: the level's chunks (the dropped ones among them) to the save folder
        if saving && self.w10_save_level().is_err() { return 0; }
        let n = go.len();
        for c in go {
            let cells = edited.remove(&c).unwrap_or_default();
            let Some(mut ch) = Rc::make_mut(&mut self.s.tile).take(c.0, c.1) else { continue };
            if saving {
                // the saved chunk is read back from the save folder
                for k in &cells { self.s.edits.remove(k); }
                let bes: Vec<[i32; 3]> = self.bes.keys().filter(|p| (p[0] >> 4, p[2] >> 4) == c).copied().collect();
                for p in bes { self.bes.remove(&p); self.furn.remove(&p); self.hop.remove(&p); self.crafters.remove(&p); }
                self.s.rs.ticks.drop_chunk(c.0, c.1);
                self.s.fl.ticks.drop_chunk(c.0, c.1);
                self.w10.absent.remove(&c); self.w10.dirty.remove(&c);
                self.ents.biomes.map.remove(&c);
            } else {
                if !cells.is_empty() {
                    // the edits folded into the parked cells (Section::from_blocks of the section's current cells)
                    let mut secs: Vec<usize> = cells.iter().map(|k| ((k.1 - MINY) >> 4) as usize).filter(|&i| i < SECS).collect();
                    secs.sort_unstable(); secs.dedup();
                    for si in secs {
                        let v: Vec<u16> = (0..4096).map(|i| { let (x, y, z) = (c.0 * 16 + (i & 15) as i32, MINY + si as i32 * 16 + (i >> 8) as i32, c.1 * 16 + ((i >> 4) & 15) as i32); self.s.edits.get(&(x, y, z)).copied().unwrap_or_else(|| ch.secs[si].get(i)) }).collect();
                        ch.secs[si] = Section::from_blocks(&v);
                    }
                    for k in &cells { self.s.edits.remove(k); }
                    self.w10.dirty.insert(c);
                }
                let biomes = self.ents.biomes.map.remove(&c);
                self.w10.parked.insert(c, Parked { ch, biomes });
                self.w10.parks += 1;
            }
            crate::light::remove_chunk(&mut self.s, c.0, c.1);
            crate::ticking::remove_chunk(&mut self.s, c.0, c.1);
            self.s.rt.poi.w10_unload(c.0, c.1);
            self.w10.seen.remove(&c);
            self.w10.unloads += 1;
        }
        self.s.cols.borrow_mut().clear();
        n
    }
}

#[cfg(test)]
#[path = "wgen_w10_tests.rs"]
mod tests;
