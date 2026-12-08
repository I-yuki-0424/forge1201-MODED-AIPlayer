//! Saving the world as vanilla 1.21.1 does (unit SV): MinecraftServer.saveEverything (the players' files, every level's chunks, entities,
//! POI and saved data, level.dat), in files vanilla loads. Only on an explicit request (the CI never saves): `save-all [flush]`, `save-off` /
//! `save-on`, `stop`, and the autosave every 6000 ticks (MinecraftServer.computeNextAutosaveInterval at 20 TPS) only with SIM_AUTOSAVE=1;
//! all of it only when a save directory is set (SIM_SAVE or `serve --save DIR`). Without one the commands answer as before and nothing
//! on disk is read or written.
//!
//! Per level (DIM-1 / DIM1 under the world folder for the nether and the end, dims.rs FOLDERS):
//!   region/r.X.Z.mca: ChunkSerializer.write of every loaded chunk that changed (an edited cell, a block entity, a scheduled tick) or has no
//!     saved copy: DataVersion 3955, xPos / yPos / zPos, LastUpdate, InhabitedTime, Status, sections (block_states and biomes palettes,
//!     BlockLight / SkyLight of the light engine's layers over the light section range), isLightOn, block_entities, block_ticks /
//!     fluid_ticks (delay = trigger - game time, priority), PostProcessing, Heightmaps (the four FULL keeps), structures. A chunk with a
//!     saved copy keeps the copy's other fields (InhabitedTime, structures, PostProcessing, block entities the server does not model) and
//!     an unchanged chunk keeps its stored bytes, as vanilla leaves a chunk it never marked unsaved.
//!   entities/r.X.Z.mca: EntityStorage.storeEntities of every loaded chunk (and every chunk holding a modelled entity): {DataVersion,
//!     Position, Entities}; the stored entities of types the server does not load stay; an empty chunk is removed.
//!   poi/r.X.Z.mca: SectionStorage's {DataVersion, Sections: {y: {Valid, Records: [{pos, type, free_tickets}]}}} of the loaded chunks.
//!   data/: random_sequences.dat, raids.dat (raids_end.dat in the End: DimensionType's file suffix), chunks.dat (the forced chunks);
//!     scoreboard.dat in the overworld.
//! level.dat (the saved one updated, else a new one with the vanilla dimensions), playerdata/<uuid>.dat (ServerPlayer.saveWithoutId),
//! read back when a player joins (only with a save directory).
use super::items::Slot;
use super::players::Player;
use super::save_ents::{dl, effect_read, effect_tag, fl, item_tag};
use super::Server;
use crate::anvil_save::{self as av, Raw};
use crate::nbt::{comp, uuid as nuuid, N};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const DATA_VERSION: i32 = 3955;
/// MinecraftServer.computeNextAutosaveInterval at 20 ticks a second: 300 s.
pub const AUTOSAVE_TICKS: i32 = 6000;

/// The save settings: the world folder written to, save-off (ServerLevel.noSave), the autosave and its countdown, a fixed timestamp
/// for the region files (tests).
#[derive(Default, Clone, Debug)]
pub struct SaveCfg { pub dir: Option<String>, pub off: bool, pub auto: bool, pub until: i32, pub stamp: Option<u32> }
impl SaveCfg {
    /// SIM_SAVE=DIR (the world folder written to, may be the one read) and SIM_AUTOSAVE=1.
    pub fn from_env() -> SaveCfg {
        SaveCfg { dir: std::env::var("SIM_SAVE").ok().filter(|s| !s.is_empty()), auto: std::env::var("SIM_AUTOSAVE").map_or(false, |v| v == "1"), until: AUTOSAVE_TICKS, ..Default::default() }
    }
}
fn dv(mut t: N) -> N { t.put("DataVersion", N::Int(DATA_VERSION)); t }
/// SavedData.save: {data, DataVersion}.
fn saved_data(data: N) -> N { comp(vec![("data", data), ("DataVersion", N::Int(DATA_VERSION))]) }
fn write_gz(path: &str, t: &N) -> Result<(), String> {
    if let Some(p) = std::path::Path::new(path).parent() { std::fs::create_dir_all(p).map_err(|e| format!("{}: {}", p.display(), e))?; }
    let tmp = format!("{}.tmp", path);
    std::fs::write(&tmp, crate::deflate::gzip(&crate::nbt::write(t))).map_err(|e| format!("{}: {}", tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {}", path, e))
}
fn same_dir(a: &str, b: &str) -> bool { match (std::fs::canonicalize(a), std::fs::canonicalize(b)) { (Ok(x), Ok(y)) => x == y, _ => a == b } }
/// UUID.toString.
pub fn uuid_str(u: u128) -> String { let h = format!("{:032x}", u); format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32]) }
fn level_dir(root: &str, d: u8) -> String { let f = super::dims::FOLDERS[d as usize]; if f.is_empty() { root.to_string() } else { format!("{}/{}", root, f) } }
fn chunk_ix(cx: i32, cz: i32) -> usize { (cz.rem_euclid(32) * 32 + cx.rem_euclid(32)) as usize }
fn reg_of(cx: i32, cz: i32) -> (i32, i32) { (cx.div_euclid(32), cz.div_euclid(32)) }
/// The block entity type of a container block of the server.
fn be_id(name: &str) -> &'static str {
    match name { "trapped_chest" => "minecraft:trapped_chest", "barrel" => "minecraft:barrel", "hopper" => "minecraft:hopper", "dispenser" => "minecraft:dispenser", "dropper" => "minecraft:dropper", "crafter" => "minecraft:crafter", "brewing_stand" => "minecraft:brewing_stand",
        "furnace" => "minecraft:furnace", "blast_furnace" => "minecraft:blast_furnace", "smoker" => "minecraft:smoker", n if n.ends_with("shulker_box") => "minecraft:shulker_box", _ => "minecraft:chest" }
}
pub(crate) fn pos_of(t: &N) -> Option<[i32; 3]> { Some([t.get("x")?.int() as i32, t.get("y")?.int() as i32, t.get("z")?.int() as i32]) }
/// The fluid tick types of fluid.rs (FS.ty).
const FLUIDS: [&str; 4] = ["minecraft:water", "minecraft:flowing_water", "minecraft:lava", "minecraft:flowing_lava"];

impl Server {
    // ---- the commands ----
    /// SaveAllCommand, SaveOffCommand, SaveOnCommand, StopCommand with a save directory (commands.rs answers them as before without one).
    pub fn save_command(&mut self, w: &[String]) -> String {
        match w.first().map(|s| s.as_str()).unwrap_or("") {
            "save-all" => match self.save_all(true) { Ok(()) => "Saving the game (this may take a moment!)\nSaved the game".into(), Err(_) => "Saving the game (this may take a moment!)\nUnable to save the game (is there enough disk space?)".into() },
            "save-off" => if self.save.off { "Saving is already turned off".into() } else { self.save.off = true; "Automatic saving is now disabled".into() },
            "save-on" => if !self.save.off { "Saving is already turned on".into() } else { self.save.off = false; "Automatic saving is now enabled".into() },
            "stop" => { let _ = self.save_all(true); "Stopping the server".into() }
            _ => String::new(),
        }
    }
    /// MinecraftServer.tickServer's autosave countdown (only with SIM_AUTOSAVE=1 and a save directory): saveEverything(.., false) every
    /// 6000 ticks; levels with save-off keep their chunks unsaved, the players and level.dat are saved.
    pub fn autosave_tick(&mut self) {
        if !self.save.auto || self.save.dir.is_none() { return; }
        self.save.until -= 1;
        if self.save.until <= 0 { self.save.until = AUTOSAVE_TICKS; let _ = self.save_all(false); }
    }

    // ---- saveEverything ----
    /// PlayerList.saveAll, then every level's chunks and data (unless save-off and not forced), then level.dat.
    pub fn save_all(&mut self, forced: bool) -> Result<(), String> {
        let out = self.save.dir.clone().ok_or("no save directory")?;
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {}", out, e))?;
        let src = self.dims.root.clone();
        let stamp = self.save.stamp.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)); // wall: file metadata stamps (session.lock, LastPlayed; `save.stamp` fixes them), never game state
        self.save_players(&out)?;
        if !self.save.off || forced {
            for d in self.level_dims() {
                let r = self.with_level(d, |s| s.save_level(&src, &out, d, stamp));
                r.unwrap_or(Ok(()))?;
            }
        }
        self.save_level_dat(&src, &out)
    }
    /// Every player of every level, with its level.
    fn all_players(&self) -> Vec<(&Player, u8)> {
        let mut v: Vec<(&Player, u8)> = self.players.iter().enumerate().map(|(i, p)| (p, self.player_dim(i))).collect();
        for l in &self.dims.parked { for p in &l.players { v.push((p, l.dims.dim)); } }
        v
    }
    fn save_players(&self, out: &str) -> Result<(), String> {
        for (p, d) in self.all_players() { write_gz(&format!("{}/playerdata/{}.dat", out, uuid_str(super::players::offline_uuid(&p.name))), &self.player_tag(p, d))?; }
        Ok(())
    }

    // ---- one level ----
    /// ServerLevel.save: the chunks (region), the entities, the POI and the level's saved data, from the active level's fields.
    fn save_level(&mut self, src_root: &str, out_root: &str, d: u8, stamp: u32) -> Result<(), String> {
        self.presave();                                                         // getOffers of the level's villagers (save_keys.rs)
        let out = level_dir(out_root, d);
        let src = if src_root.is_empty() { None } else { Some(level_dir(src_root, d)) };
        let same = src.as_ref().map_or(false, |s| same_dir(s, &out));
        let t = self.s.tile.clone();
        let loaded: Vec<(i32, i32)> = t.loaded();                              // unit W10: with the chunks beyond the window
        // the chunks changed since they were read (LevelChunk.isUnsaved): an edited cell, a container, a waiting tick, a gateway
        let mut dirty: HashSet<(i32, i32)> = self.s.edits.keys().map(|&(x, _, z)| (x >> 4, z >> 4)).collect();
        dirty.extend(self.bes.keys().map(|c| (c[0] >> 4, c[2] >> 4)));
        dirty.extend(self.w10.dirty.iter().copied());                          // unit W10: parked chunks whose edits were folded in
        dirty.extend(self.dims.gateways.keys().filter(|k| k.0 == d).map(|k| (k.1[0] >> 4, k.1[2] >> 4)));
        for &(cx, cz) in &loaded { if !self.s.rs.ticks.of_chunk(cx, cz).is_empty() || !self.s.fl.ticks.of_chunk(cx, cz).is_empty() { dirty.insert((cx, cz)); } }
        let loaded_set: HashSet<(i32, i32)> = loaded.iter().copied().collect();
        // region/
        let regs: BTreeSet<(i32, i32)> = loaded.iter().map(|&(x, z)| reg_of(x, z)).collect();
        self.store_kind(src.as_deref(), &out, "region", same, &regs, stamp, |s, cx, cz, old| {
            if !loaded_set.contains(&(cx, cz)) || (old.is_some() && !dirty.contains(&(cx, cz))) { return None; }
            let src = old.and_then(|r| av::decompress(&r.0));
            Some(Some(s.chunk_tag(cx, cz, d, src)))
        })?;
        // unit W6: the generated proto chunks that are not FULL yet (wgen.rs)
        if self.wgen.is_some() { self.save_protos(&format!("{}/region", out), stamp)?; }
        // entities/: the loaded chunks and every chunk holding a modelled entity
        let mut ent_chunks: HashMap<(i32, i32), Vec<N>> = loaded.iter().map(|&c| (c, vec![])).collect();
        // the mobs and vehicles with their passengers, arrows, primed TNT, falling blocks, knots (save_more.rs)
        for (c, t) in self.more_entity_tags() { ent_chunks.entry(c).or_default().push(t); }
        for c in self.ents.boss.dragon.crystals.iter().filter(|c| !c.removed) { if let Some(t) = self.save_crystal(c.id) { let mut t = t; t.put("UUID", nuuid(c.uuid)); ent_chunks.entry(((c.pos[0].floor() as i32) >> 4, (c.pos[2].floor() as i32) >> 4)).or_default().push(t); } }
        for e in self.s.fl.items.iter().filter(|e| e.n > 0) { let t = self.item_ent_tag(e); ent_chunks.entry(((e.pos[0].floor() as i32) >> 4, (e.pos[2].floor() as i32) >> 4)).or_default().push(t); }
        let regs: BTreeSet<(i32, i32)> = ent_chunks.keys().map(|&(x, z)| reg_of(x, z)).collect();
        self.store_kind(src.as_deref(), &out, "entities", same, &regs, stamp, |_, cx, cz, old| {
            let mine = ent_chunks.get(&(cx, cz))?;
            // the stored entities the server did not load stay (all of them outside the loaded window)
            let kept: Vec<N> = old.and_then(|r| av::decompress(&r.0)).map(|t| t.get("Entities").map_or(vec![], |l| l.list().to_vec())).unwrap_or_default().into_iter()
                .filter(|e| !loaded_set.contains(&(cx, cz)) || { let id = e.get("id").map_or("", |x| x.str()); id != "minecraft:end_crystal" && super::mob::Kind::of(id).is_none() && !super::save_more::modelled(id) }).collect();
            let all: Vec<N> = kept.into_iter().chain(mine.iter().cloned()).collect();
            if all.is_empty() { return Some(None); }
            Some(Some(comp(vec![("DataVersion", N::Int(DATA_VERSION)), ("Position", N::Ints(vec![cx, cz])), ("Entities", N::List(all))])))
        })?;
        // poi/
        let regs: BTreeSet<(i32, i32)> = loaded.iter().map(|&(x, z)| reg_of(x, z)).collect();
        self.store_kind(src.as_deref(), &out, "poi", same, &regs, stamp, |s, cx, cz, old| {
            if !loaded_set.contains(&(cx, cz)) { return None; }
            let t = s.poi_tag(cx, cz);
            if t.is_none() && old.is_some() { return None; }
            Some(t)
        })?;
        // data/
        let data = format!("{}/data", out);
        write_gz(&format!("{}/random_sequences.dat", data), &self.seqs_tag())?;
        let raids = if d == super::dims::END { "raids_end.dat" } else { "raids.dat" };
        write_gz(&format!("{}/{}", data, raids), &self.raids_tag())?;
        let mut forced: Vec<i64> = self.forced.iter().map(|&(x, z)| (x as u32 as i64) | ((z as u32 as i64) << 32)).collect(); forced.sort();
        write_gz(&format!("{}/chunks.dat", data), &saved_data(comp(vec![("Forced", N::Longs(forced))])))?;
        if d == super::dims::OVERWORLD { write_gz(&format!("{}/scoreboard.dat", data), &self.scoreboard_tag())?; }
        Ok(())
    }
    /// One storage kind (region, entities, poi) of a level: the source's region files the save does not touch copied as they are; each
    /// touched region file read, its chunks given to `f` (Some(Some(tag)): store the tag; Some(None): remove; None: keep as stored), written.
    /// Unit P03: a save folder other than the world folder is the world's copy-on-write overlay (vanilla has one folder): a source file is
    /// copied only while the save folder lacks it, a touched region starts from the save folder's file when there is one, and an emptied
    /// one is kept as an empty file.
    #[allow(clippy::too_many_arguments)]
    fn store_kind(&self, src: Option<&str>, out: &str, kind: &str, same: bool, regs: &BTreeSet<(i32, i32)>, stamp: u32, mut f: impl FnMut(&Server, i32, i32, Option<Raw>) -> Option<Option<N>>) -> Result<(), String> {
        let (sdir, odir) = (src.map(|s| format!("{}/{}", s, kind)), format!("{}/{}", out, kind));
        if let (Some(sd), false) = (&sdir, same) {
            for e in std::fs::read_dir(sd).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let touched = av::region_xz(&name).map_or(false, |r| regs.contains(&r));
                let to = format!("{}/{}", odir, name);
                if touched || !(name.ends_with(".mca") || name.ends_with(".mcc")) || std::path::Path::new(&to).exists() { continue; }
                std::fs::create_dir_all(&odir).map_err(|e| e.to_string())?;
                std::fs::copy(e.path(), &to).map_err(|e| e.to_string())?;
            }
        }
        for &(rx, rz) in regs {
            let file = format!("r.{}.{}.mca", rx, rz);
            let mut chunks = av::read_raw(&format!("{}/{}", odir, file)).or_else(|| sdir.as_ref().and_then(|d| av::read_raw(&format!("{}/{}", d, file)))).unwrap_or_else(|| vec![None; 1024]);
            for lz in 0..32 { for lx in 0..32 {
                let (cx, cz) = (rx * 32 + lx, rz * 32 + lz);
                let i = chunk_ix(cx, cz);
                match f(self, cx, cz, chunks[i].clone()) { Some(Some(t)) => chunks[i] = Some((av::compress(&t), stamp)), Some(None) => chunks[i] = None, None => {} }
            } }
            let to = format!("{}/{}", odir, file);
            // unit P03: an emptied region the world folder still holds stays in the save folder as an empty file (its header): removing
            // it would let the world's older copy through again
            if !same && chunks.iter().all(|c| c.is_none()) && sdir.as_ref().map_or(false, |d| std::path::Path::new(&format!("{}/{}", d, file)).exists()) {
                std::fs::create_dir_all(&odir).map_err(|e| e.to_string())?;
                std::fs::write(&to, vec![0u8; 8192]).map_err(|e| e.to_string())?;
            } else { av::write_region(&to, &chunks)?; }
        }
        Ok(())
    }

    // ---- the chunk ----
    /// ChunkSerializer.write of the loaded chunk (cx, cz) over its stored copy `src` (when there is one).
    pub fn chunk_tag(&self, cx: i32, cz: i32, d: u8, src: Option<N>) -> N {
        let dt = super::dims::dim_type(d);
        let (min_s, max_s) = (dt.min_y >> 4, (dt.min_y + dt.height) >> 4);
        let fresh = src.is_none();
        let mut t = src.unwrap_or_else(|| N::Comp(vec![]));
        t.put("DataVersion", N::Int(DATA_VERSION));
        t.put("xPos", N::Int(cx)); t.put("yPos", N::Int(min_s)); t.put("zPos", N::Int(cz));
        t.put("LastUpdate", N::Long(self.s.tick));
        if fresh { t.put("InhabitedTime", N::Long(0)); t.put("Status", N::Str("minecraft:full".into())); }
        // sections over the light engine's range (minLightSection .. maxLightSection)
        let old: HashMap<i32, N> = t.get("sections").map_or(vec![], |l| l.list().to_vec()).into_iter().filter_map(|s| Some((s.get("Y")?.int() as i32, s))).collect();
        let lit = self.s.rt.light.built;
        let bio = self.ents.biomes.map.get(&(cx, cz));
        let def_biome = match d { super::dims::NETHER => "nether_wastes", super::dims::END => "the_end", _ => "plains" };
        let mut secs = vec![];
        let mut any_light = !fresh && !lit;
        let mut be_cells: Vec<[i32; 3]> = vec![];                               // the section scan's block-entity cells (unit SV2)
        for y in min_s - 1..max_s + 1 {
            let o = old.get(&y);
            // the stored section's other keys (a light mod's state) stay
            let mut v: Vec<(String, N)> = match o { Some(N::Comp(c)) => c.iter().filter(|e| !matches!(e.0.as_str(), "Y" | "block_states" | "biomes" | "BlockLight" | "SkyLight")).cloned().collect(), _ => vec![] };
            if (min_s..max_s).contains(&y) {
                let mut blocks = vec![0u16; 4096];
                for (i, b) in blocks.iter_mut().enumerate() { *b = self.s.blk(cx * 16 + (i & 15) as i32, y * 16 + (i >> 8) as i32, cz * 16 + ((i >> 4) & 15) as i32).unwrap_or(self.d.air); }
                for (i, b) in blocks.iter().enumerate() { if self.d.fact(*b).be { be_cells.push([cx * 16 + (i & 15) as i32, y * 16 + (i >> 8) as i32, cz * 16 + ((i >> 4) & 15) as i32]); } }
                v.push(("block_states".into(), av::states_tag(&self.d, &blocks)));
                let si = y + 4;
                let b = match bio.and_then(|b| b.get(si as usize)) { Some(cells) => av::biomes_tag(&self.ents.biomes.names, cells), None => o.and_then(|o| o.get("biomes").cloned()).unwrap_or_else(|| comp(vec![("palette", N::List(vec![N::Str(av::ns(def_biome))]))])) };
                v.push(("biomes".into(), b));
            }
            let (sky, block) = if lit {
                let (s, b) = self.s.rt.light.layers(cx, y, cz);
                let arr = |l: Option<&crate::light::Layer>| l.filter(|l| !l.is_empty()).map(|l| N::Bytes(l.bytes().into_iter().map(|x| x as i8).collect()));
                (if dt.sky { arr(s) } else { None }, arr(b))
            } else { (o.and_then(|o| o.get("SkyLight").cloned()), o.and_then(|o| o.get("BlockLight").cloned())) };
            if let Some(b) = block { v.push(("BlockLight".into(), b)); any_light = true; }
            if let Some(s) = sky { v.push(("SkyLight".into(), s)); any_light = true; }
            if !v.is_empty() { v.push(("Y".into(), N::Byte(y as i8))); secs.push(N::Comp(v)); }
        }
        t.put("sections", N::List(secs));
        // isLightOn: set with the engine's light; a stored chunk keeps its flag (and its layers) when the engine has not run
        if lit { t.put("isLightOn", N::Byte(1)); } else if fresh || !any_light { t.remove("isLightOn"); }
        // unit W8: a chunk generated here (no region held it) carries the block entities its features and structure pieces made
        // (and the ones a new chunk's decoration left in a saved neighbour, at cells the stored list does not hold)
        // whose cell still holds a block with a block entity, where the list holds none
        let mut be = self.block_entities(cx, cz, d, t.get("block_entities"), &be_cells);
        for e in self.wgen.as_ref().and_then(|g| g.be_tags(cx, cz)).map_or(&[][..], |v| &v[..]) {
            let Some(p) = pos_of(e) else { continue };
            if be.iter().any(|o| pos_of(o) == Some(p)) || super::wgen::be_type(&self.name_at(p)).is_none() { continue; }
            be.push(e.clone());
        }
        t.put("block_entities", N::List(be));
        // LevelChunkTicks.save: delay from the game time, priority
        let now = self.s.rs.time.max(self.s.tick);
        let tick = |i: String, p: [i32; 3], at: i64, pr: i8| comp(vec![("i", N::Str(i)), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2])), ("t", N::Int((at - now) as i32)), ("p", N::Int(pr as i32))]);
        t.put("block_ticks", N::List(self.s.rs.ticks.of_chunk(cx, cz).into_iter().map(|(at, pr, p, k)| tick(av::ns(&self.d.block(k).name), p, at, pr)).collect()));
        t.put("fluid_ticks", N::List(self.s.fl.ticks.of_chunk(cx, cz).into_iter().map(|(at, pr, p, k)| tick(FLUIDS[(k as usize).min(3)].to_string(), p, at, pr)).collect()));
        if fresh { t.put("PostProcessing", N::List((min_s..max_s).map(|_| N::List(vec![])).collect())); }
        t.put("Heightmaps", self.heightmaps(cx, cz, dt.min_y, dt.height));
        if fresh { t.put("structures", match self.wgen.as_ref().filter(|g| g.is_generated((cx, cz))) { Some(g) => g.structures_tag(cx, cz), None => comp(vec![("References", N::Comp(vec![])), ("starts", N::Comp(vec![]))]) }); }
        t
    }
    /// Heightmap.Types kept after FULL: WORLD_SURFACE (not air), OCEAN_FLOOR (blocksMotion), MOTION_BLOCKING (blocksMotion or a fluid),
    /// MOTION_BLOCKING_NO_LEAVES (and not leaves); each column's highest such cell + 1.
    fn heightmaps(&self, cx: i32, cz: i32, min_y: i32, height: i32) -> N {
        let mut hm = [[min_y; 256]; 4];
        for i in 0..256usize {
            let (x, z) = (cx * 16 + (i & 15) as i32, cz * 16 + (i >> 4) as i32);
            let mut left = 4;
            let mut y = min_y + height - 1;
            while y >= min_y && left > 0 {
                let id = self.s.blk(x, y, z).unwrap_or(self.d.air);
                let name = self.d.block(id).name.as_str();
                if !matches!(name, "air" | "cave_air" | "void_air") {
                    let motion = self.d.fact(id).motion;
                    let fluid = matches!(name, "water" | "lava" | "bubble_column") || self.d.props_of_state(id).iter().any(|(k, v)| k == "waterlogged" && v == "true");
                    let hits = [true, motion, motion || fluid, (motion || fluid) && !name.ends_with("_leaves")];
                    for k in 0..4 { if hits[k] && hm[k][i] == min_y { hm[k][i] = y + 1; left -= 1; } }
                }
                y -= 1;
            }
        }
        let keys = ["WORLD_SURFACE", "OCEAN_FLOOR", "MOTION_BLOCKING", "MOTION_BLOCKING_NO_LEAVES"];
        N::Comp(keys.iter().zip(hm.iter()).map(|(k, c)| (k.to_string(), av::heightmap(c, min_y, height))).collect())
    }
    /// The chunk's block entities: the stored ones whose block is unchanged, the server's containers (over the stored tag when there is
    /// one: Items, a furnace's times, a hopper's cooldown) and end gateways (Age, ExactTeleport, exit_portal).
    /// `cells`: the chunk's block-entity blocks; a container among them with neither state nor stored tag saves vanilla's new block entity.
    fn block_entities(&self, cx: i32, cz: i32, d: u8, old: Option<&N>, cells_be: &[[i32; 3]]) -> Vec<N> {
        let mine = |p: [i32; 3]| p[0] >> 4 == cx && p[2] >> 4 == cz;
        let mut stored: Vec<N> = old.map_or(vec![], |l| l.list().to_vec());
        stored.retain(|e| pos_of(e).map_or(false, |p| { let now = self.s.blk(p[0], p[1], p[2]); now == self.s.tile.get(p[0], p[1], p[2]) && !self.bes.contains_key(&p) }));
        let mut cells: Vec<&[i32; 3]> = self.bes.keys().filter(|p| mine(**p)).collect();
        cells.sort();
        for &p in cells {
            let name = self.name_at(p);
            if super::containers::container_of(&name).is_none() { continue; }
            let base = old.and_then(|l| l.list().iter().find(|e| pos_of(e) == Some(p) && self.s.tile.get(p[0], p[1], p[2]) == self.s.blk(p[0], p[1], p[2])).cloned());
            let mut e = base.unwrap_or_else(|| comp(vec![("id", N::Str(be_id(&name).into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2]))]));
            self.container_keys(p, &name, Some(&self.bes[&p]), &mut e);
            if name == "crafter" { self.crafter_save(p, &mut e); }
            stored.push(e);
        }
        // a container block entity the server holds no Items for (placed, never filled): its saveAdditional with every field new (unit SV2)
        // (not where the generator left a tag for the cell: a structure's chest keeps its LootTable, chunk_tag adds it: unit W8)
        let made: Vec<[i32; 3]> = self.wgen.as_ref().and_then(|g| g.be_tags(cx, cz)).map_or(vec![], |v| v.iter().filter_map(pos_of).collect());
        for &p in cells_be {
            if self.bes.contains_key(&p) || made.contains(&p) || stored.iter().any(|e| pos_of(e) == Some(p)) { continue; }
            let name = self.name_at(p);
            if super::containers::container_of(&name).is_none() { continue; }
            let mut e = self.container_tag(p, &name, be_id(&name), None);
            if name == "crafter" { self.crafter_save(p, &mut e); }
            stored.push(e);
        }
        self.dt9_save(cells_be, &made, &mut stored);                           // beehives, campfires, signs, sculk sensors, jukeboxes, lecterns (unit DT9)
        // PistonMovingBlockEntity and ComparatorBlockEntity (saveAdditional)
        let mut mv: Vec<[i32; 3]> = self.s.rs.movers.keys().filter(|p| mine(**p)).copied().collect();
        mv.sort();
        for p in mv {
            let Some((moved, dir, prog, ext, src)) = crate::redstone::mover_save(&self.s, p) else { continue };
            if stored.iter().any(|e| pos_of(e) == Some(p)) { continue; }
            stored.push(comp(vec![("id", N::Str("minecraft:piston".into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2])), ("blockState", av::state_tag(&self.d, moved)),
                ("facing", N::Int(dir as i32)), ("progress", N::Float(prog)), ("extending", N::Byte(ext as i8)), ("source", N::Byte(src as i8))]));
        }
        for (p, o) in crate::redstone::comparator_outputs(&self.s, cx, cz) {
            if stored.iter().any(|e| pos_of(e) == Some(p)) || self.name_at(p) != "comparator" { continue; }
            stored.push(comp(vec![("id", N::Str("minecraft:comparator".into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2])), ("OutputSignal", N::Int(o))]));
        }
        // CampfireBlockEntity.saveAdditional of a campfire the server cooks nothing on (unit DT11; the cooking itself is not modelled, unit DT7)
        for &p in cells_be {
            if stored.iter().any(|e| pos_of(e) == Some(p)) || made.contains(&p) || !matches!(self.name_at(p).as_str(), "campfire" | "soul_campfire") { continue; }
            stored.push(comp(vec![("id", N::Str("minecraft:campfire".into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2])), ("Items", N::List(vec![])),
                ("CookingTimes", N::Ints(vec![0; 4])), ("CookingTotalTimes", N::Ints(vec![0; 4]))]));
        }
        let mut gw: Vec<(&[i32; 3], &super::portal::Gateway)> = self.dims.gateways.iter().filter(|(k, _)| k.0 == d && mine(k.1)).map(|(k, g)| (&k.1, g)).collect();
        gw.sort_by_key(|x| *x.0);
        for (&p, g) in gw {
            let i = stored.iter().position(|e| pos_of(e) == Some(p));
            let mut e = i.map(|i| stored.remove(i)).unwrap_or_else(|| comp(vec![("id", N::Str("minecraft:end_gateway".into())), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2]))]));
            e.put("Age", N::Long(g.age));
            if g.exact { e.put("ExactTeleport", N::Byte(1)); }
            if let Some(x) = g.exit { e.put("exit_portal", N::Ints(x.to_vec())); }
            stored.push(e);
        }
        // LevelChunk.getBlockEntityNbtForSaving: keepPacked false on every block entity it writes
        for e in stored.iter_mut() { if e.get("keepPacked").is_none() { e.put("keepPacked", N::Byte(0)); } }
        stored
    }
    /// PoiManager's column of (cx, cz) as SectionStorage writes it; None without any section.
    fn poi_tag(&self, cx: i32, cz: i32) -> Option<N> {
        let poi = &self.s.rt.poi;
        let mut secs = vec![];
        for sy in -4..20 {
            let Some(sec) = poi.section((cx, sy, cz)) else { continue };
            let mut recs: Vec<_> = poi.get_in_chunk(&|_| true, cx, cz, crate::poi::Occupancy::Any).filter(|r| r.pos()[1] >> 4 == sy).collect();
            recs.sort_by_key(|r| r.pos());
            let r = recs.iter().map(|r| comp(vec![("pos", N::Ints(r.pos().to_vec())), ("type", N::Str(av::ns(r.poi_type().name()))), ("free_tickets", N::Int(r.free_tickets()))])).collect();
            secs.push((sy.to_string(), comp(vec![("Valid", N::Byte(sec.is_valid() as i8)), ("Records", N::List(r))])));
        }
        if secs.is_empty() { return None; }
        Some(comp(vec![("Sections", N::Comp(secs)), ("DataVersion", N::Int(DATA_VERSION))]))
    }

    // ---- saved data ----
    /// RandomSequences.save.
    pub fn seqs_tag(&self) -> N {
        let q = &self.saved.seqs;
        let mut keys: Vec<&String> = q.map.keys().collect(); keys.sort();
        let seqs = keys.into_iter().map(|k| { let x = &q.map[k]; (k.clone(), comp(vec![("source", N::Longs(vec![x.lo, x.hi]))])) }).collect();
        saved_data(comp(vec![("salt", N::Int(q.salt)), ("include_world_seed", N::Byte(!q.no_world_seed as i8)), ("include_sequence_id", N::Byte(!q.no_sequence_id as i8)), ("sequences", N::Comp(seqs))]))
    }
    /// Raids.save: NextAvailableID, Tick, each Raid.save (the heroes as UUIDs).
    pub fn raids_tag(&self) -> N {
        use super::mob::illager::raid::St;
        let ill = &self.ents.ill;
        let mut ids: Vec<&i32> = ill.raids.keys().collect(); ids.sort();
        let raids = ids.into_iter().map(|id| {
            let r = &ill.raids[id];
            let st = match r.status { St::Victory => "victory", St::Loss => "loss", St::Stopped => "stopped", _ => "ongoing" };
            comp(vec![("Id", N::Int(r.id)), ("Started", N::Byte(r.started as i8)), ("Active", N::Byte(r.active as i8)), ("TicksActive", N::Long(r.ticks_active)), ("BadOmenLevel", N::Int(r.omen)),
                ("GroupsSpawned", N::Int(r.groups_spawned)), ("PreRaidTicks", N::Int(r.cooldown)), ("PostRaidTicks", N::Int(r.post)), ("TotalHealth", N::Float(r.total_health)), ("NumGroups", N::Int(r.num_groups)),
                ("Status", N::Str(st.into())), ("CX", N::Int(r.center[0])), ("CY", N::Int(r.center[1])), ("CZ", N::Int(r.center[2])),
                ("HeroesOfTheVillage", N::List(r.heroes.iter().filter_map(|&e| self.uuid_of(e)).map(nuuid).collect()))])
        }).collect();
        saved_data(comp(vec![("NextAvailableID", N::Int(ill.next_id)), ("Tick", N::Int(ill.tick as i32)), ("Raids", N::List(raids))]))
    }
    /// ScoreboardSaveData: the objectives (dummy display) and the scores.
    fn scoreboard_tag(&self) -> N {
        let mut objs: Vec<(&String, &String)> = self.objectives.iter().collect(); objs.sort();
        let o = objs.into_iter().map(|(n, c)| comp(vec![("Name", N::Str(n.clone())), ("CriteriaName", N::Str(c.clone())), ("DisplayName", N::Str(crate::json::J::Str(n.clone()).dump())), ("RenderType", N::Str("integer".into())), ("display_auto_update", N::Byte(0))])).collect();
        let mut sc: Vec<(&(String, String), &i64)> = self.scores.iter().collect(); sc.sort();
        let s = sc.into_iter().map(|((obj, n), v)| comp(vec![("Name", N::Str(n.clone())), ("Objective", N::Str(obj.clone())), ("Score", N::Int(*v as i32)), ("Locked", N::Byte(1))])).collect();
        saved_data(comp(vec![("Objectives", N::List(o)), ("PlayerScores", N::List(s)), ("Teams", N::List(vec![])), ("DisplaySlots", N::Comp(vec![]))]))
    }

    // ---- level.dat ----
    /// PrimaryLevelData.setTagData over the saved level.dat (its WorldGenSettings, data packs, border and the rest kept), else a new one.
    fn save_level_dat(&self, src: &str, out: &str) -> Result<(), String> {
        let old = if src.is_empty() { None } else { crate::rsupport::read_gz_nbt(&format!("{}/level.dat", src)) }.or_else(|| crate::rsupport::read_gz_nbt(&format!("{}/level.dat", out)));
        let mut root = old.unwrap_or_else(|| comp(vec![("Data", N::Comp(vec![]))]));
        let mut data = root.remove("Data").unwrap_or_else(|| N::Comp(vec![]));
        let first = self.level_dims().first().copied().unwrap_or(0);
        let ow = self.level(first).unwrap_or(self);
        let seed = self.seed.trim().parse::<i64>().unwrap_or(self.saved.seqs.world_seed);
        if data.get("WorldGenSettings").is_none() { data.put("WorldGenSettings", world_gen(seed)); }
        if let Some(w) = data.get_mut("WorldGenSettings") { w.put("seed", N::Long(seed)); }
        let wx = &ow.s.rt.wx;
        let sp = self.world_spawn();
        let rules = { let mut r: Vec<(&String, &String)> = self.rules.iter().collect(); r.sort(); N::Comp(r.into_iter().map(|(k, v)| (k.clone(), N::Str(v.clone()))).collect()) };
        let sp_ = &ow.ents.traders.spawner;
        let set: Vec<(&str, N)> = vec![("DataVersion", N::Int(DATA_VERSION)), ("version", N::Int(19133)), ("Time", N::Long(ow.s.tick)), ("DayTime", N::Long(self.day)),
            ("LastPlayed", N::Long(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64))), // wall: file metadata stamps (session.lock, LastPlayed; `save.stamp` fixes them), never game state
            ("clearWeatherTime", N::Int(wx.clear_time)), ("rainTime", N::Int(wx.rain_time)), ("raining", N::Byte(wx.raining as i8)), ("thunderTime", N::Int(wx.thunder_time)), ("thundering", N::Byte(wx.thundering as i8)),
            ("GameRules", rules), ("Difficulty", N::Byte(self.difficulty as i8)), ("SpawnX", N::Int(sp[0].floor() as i32)), ("SpawnY", N::Int(sp[1].floor() as i32)), ("SpawnZ", N::Int(sp[2].floor() as i32)), ("SpawnAngle", N::Float(0.0)),
            ("WanderingTraderSpawnDelay", N::Int(sp_.spawn_delay)), ("WanderingTraderSpawnChance", N::Int(sp_.chance)), ("initialized", N::Byte(1)),
            ("Version", comp(vec![("Id", N::Int(DATA_VERSION)), ("Name", N::Str("1.21.1".into())), ("Series", N::Str("main".into())), ("Snapshot", N::Byte(0))]))];
        for (k, v) in set { data.put(k, v); }
        for (k, v) in [("LevelName", N::Str("world".into())), ("GameType", N::Int(0)), ("hardcore", N::Byte(0)), ("allowCommands", N::Byte(0)), ("DifficultyLocked", N::Byte(0)), ("WasModded", N::Byte(0)),
            ("ServerBrands", N::List(vec![N::Str("vanilla".into())])), ("DataPacks", comp(vec![("Enabled", N::List(vec![N::Str("vanilla".into())])), ("Disabled", N::List(vec![]))])),
            ("enabled_features", N::List(vec![N::Str("minecraft:vanilla".into())])), ("BorderCenterX", N::Double(0.0)), ("BorderCenterZ", N::Double(0.0)), ("BorderSize", N::Double(5.9999968e7)),
            ("BorderSafeZone", N::Double(5.0)), ("BorderDamagePerBlock", N::Double(0.2)), ("BorderSizeLerpTarget", N::Double(5.9999968e7)), ("BorderSizeLerpTime", N::Long(0)), ("BorderWarningBlocks", N::Double(5.0)), ("BorderWarningTime", N::Double(15.0)),
            ("CustomBossEvents", N::Comp(vec![])), ("ScheduledEvents", N::List(vec![])), ("WanderingTraderId", nuuid(0))] {
            if data.get(k).is_none() { data.put(k, v); }
        }
        // the End's EndDragonFight (only the End level has one)
        if let Some(f) = self.level(super::dims::END).and_then(|l| l.ents.boss.dragon.fight.as_ref()) { data.put("DragonFight", f.save()); }
        root.put("Data", data);
        write_gz(&format!("{}/level.dat", out), &root)
    }
    /// The fields of level.dat the server keeps and the CI does not read (only with a save directory): the game and day time, the game
    /// rules, the difficulty and the spawn.
    pub fn load_level_extra(&mut self, root: &str) {
        let Some(l) = crate::rsupport::read_gz_nbt(&format!("{}/level.dat", root)) else { return };
        let Some(d) = l.get("Data") else { return };
        if let Some(t) = d.get("Time") { self.s.tick = t.int(); self.s.rs.time = t.int(); }
        if let Some(t) = d.get("DayTime") { self.day = t.int(); }
        if let Some(N::Comp(r)) = d.get("GameRules") { for (k, v) in r { self.rules.insert(k.clone(), v.str().to_string()); } }
        if let Some(x) = d.get("Difficulty") { self.difficulty = (x.int() as usize).min(3); }
        if let (Some(x), Some(y), Some(z)) = (d.get("SpawnX"), d.get("SpawnY"), d.get("SpawnZ")) { self.spawn = [x.int() as f64, y.int() as f64, z.int() as f64]; }
    }

    /// What the CI does not read from the chunks and a saved world needs back (only with a save directory, every level): the containers'
    /// Items and a furnace's times from block_entities, and the waiting block and fluid ticks (LevelChunkTicks.unpack: due at the game
    /// time + the saved delay, in the stored order).
    pub fn load_saved_chunks(&mut self) {
        for d in self.level_dims() {
            let root = self.dims.root.clone();
            if root.is_empty() { return; }
            self.with_level(d, |s| { s.load_chunk_extra(&format!("{}/region", level_dir(&root, d))); s.load_poi_tickets(&format!("{}/poi", level_dir(&root, d))); });
        }
    }
    /// Unit W10: ChunkMap.save of the active level before chunks beyond the window unload (wgen_w10.rs).
    pub(super) fn w10_save_level(&mut self) -> Result<(), String> {
        let out = self.save.dir.clone().ok_or("no save directory")?;
        let (src, d) = (self.dims.root.clone(), self.dims.dim);
        let stamp = self.save.stamp.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)); // wall: file metadata stamps (session.lock, LastPlayed; `save.stamp` fixes them), never game state
        self.save_level(&src, &out, d, stamp)
    }
    fn load_chunk_extra(&mut self, dir: &str) { let l = self.s.tile.loaded(); self.load_chunk_extra_of(dir, &l); }
    /// The block entities' contents and the scheduled ticks of the chunks `list` from the region files in `dir` (unit W10: also one chunk
    /// that came into the level later).
    pub(super) fn load_chunk_extra_of(&mut self, dir: &str, list: &[(i32, i32)]) {
        let mut regs: HashMap<(i32, i32), Option<crate::anvil::Region>> = HashMap::new();
        let d = self.d.clone();
        for &(cx, cz) in list {
            let reg = regs.entry(reg_of(cx, cz)).or_insert_with(|| crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, cx.div_euclid(32), cz.div_euclid(32))).ok());
            let Some(reg) = reg.as_mut() else { continue };
            let Ok(Some(root)) = reg.chunk_nbt(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize) else { continue };
            for e in root.get("block_entities").map_or(&[][..], |l| l.list()) {
                let (Some(p), Some(items)) = (pos_of(e), e.get("Items")) else { continue };
                let list: Vec<(usize, super::items::Item)> = items.list().iter().filter_map(|i| Some(((i.get("Slot")?.int() & 255) as usize, super::items::Item::from_nbt(&super::saved::to_item_nbt(i), &d)?))).collect();
                let Some(slots) = self.be(p) else { continue };
                for (k, it) in list { if k < slots.len() { slots[k] = Some(it); } }
                if let Some(b) = e.get("BurnTime") { let mut f = super::craft::Furn::default(); f.lit = b.int() as i32; f.dur = f.lit; f.cook = e.get("CookTime").map_or(0, |v| v.int() as i32); f.total = e.get("CookTimeTotal").map_or(0, |v| v.int() as i32); self.furn.insert(p, f); }
                if let Some(c) = e.get("TransferCooldown") { self.hop.entry(p).or_default().cooldown = c.int() as i32; }
                self.load_recipes_used(p, e);
            }
            let now = self.s.rs.time.max(self.s.tick);
            for e in root.get("block_ticks").map_or(&[][..], |l| l.list()) {
                let (Some(p), Some(i)) = (pos_of(e), e.get("i")) else { continue };
                let k = d.bid(i.str().trim_start_matches("minecraft:"));
                if k == d.unknown { continue; }
                let sub = self.s.rs.next_sub();
                self.s.rs.ticks.schedule(p, k, now + e.get("t").map_or(0, |v| v.int()), e.get("p").map_or(0, |v| v.int() as i8), sub);
            }
            for e in root.get("fluid_ticks").map_or(&[][..], |l| l.list()) {
                let (Some(p), Some(i)) = (pos_of(e), e.get("i")) else { continue };
                let Some(k) = FLUIDS.iter().position(|f| *f == i.str()) else { continue };
                let sub = self.s.rs.next_sub();
                self.s.fl.ticks.schedule(p, k as u8, now + e.get("t").map_or(0, |v| v.int()), e.get("p").map_or(0, |v| v.int() as i8), sub);
            }
        }
    }

    // ---- players ----
    /// ServerPlayer.addAdditionalSaveData with Player's and LivingEntity's and Entity.saveWithoutId.
    pub fn player_tag(&self, p: &Player, d: u8) -> N {
        // Inventory.save: 0-8 the hotbar, 9-35 the rest, 100-103 the armour from the feet, -106 the offhand (InventoryMenu slots here)
        let mut inv = vec![];
        let mut add = |slot: i32, it: &Slot| if let Some(it) = it { let mut t = item_tag(it); if let N::Comp(c) = &mut t { c.insert(0, ("Slot".into(), N::Byte(slot as i8))); } inv.push(t); };
        for k in 0..9 { add(k, &p.inv[36 + k as usize]); }
        for k in 9..36 { add(k, &p.inv[k as usize]); }
        for (k, m) in [(100, 8), (101, 7), (102, 6), (103, 5)] { add(k, &p.inv[m]); }
        add(-106, &p.inv[45]);
        let gm = p.gm as i32;
        let abil = comp(vec![("walkSpeed", N::Float(0.1)), ("flySpeed", N::Float(0.05)), ("mayfly", N::Byte((gm == 1 || gm == 3) as i8)), ("flying", N::Byte((gm == 3) as i8)), ("invulnerable", N::Byte((gm == 1 || gm == 3) as i8)),
            ("mayBuild", N::Byte((gm == 0 || gm == 1) as i8)), ("instabuild", N::Byte((gm == 1) as i8))]);
        let mut v = vec![("Pos", dl(&p.pos)), ("Motion", dl(&p.vel)), ("Rotation", fl(&[p.yaw as f32, p.pitch as f32])), ("FallDistance", N::Float(p.fall as f32)), ("Fire", N::Short(p.fire.clamp(-32768, 32767) as i16)),
            ("Air", N::Short(p.air as i16)), ("OnGround", N::Byte(p.ground as i8)), ("Invulnerable", N::Byte(0)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(super::players::offline_uuid(&p.name))),
            ("Health", N::Float(p.hp as f32)), ("HurtTime", N::Short(p.hurt_time as i16)), ("HurtByTimestamp", N::Int(0)), ("DeathTime", N::Short(0)), ("AbsorptionAmount", N::Float(p.fx.absorption)),
            ("attributes", N::List(vec![comp(vec![("id", N::Str("minecraft:generic.max_health".into())), ("base", N::Double(p.attrs.max_health.base))])])),
            ("FallFlying", N::Byte(0)), ("Brain", comp(vec![("memories", N::Comp(vec![]))])), ("DataVersion", N::Int(DATA_VERSION)),
            ("Inventory", N::List(inv)), ("SelectedItemSlot", N::Int(p.held as i32)), ("SleepTimer", N::Short(0)), ("XpP", N::Float(0.0)), ("XpLevel", N::Int(0)), ("XpTotal", N::Int(0)), ("XpSeed", N::Int(0)), ("Score", N::Int(0)),
            ("foodLevel", N::Int(p.food)), ("foodTickTimer", N::Int(p.food_timer)), ("foodSaturationLevel", N::Float(p.sat as f32)), ("foodExhaustionLevel", N::Float(p.exh as f32)),
            ("abilities", abil), ("EnderItems", N::List(vec![])), ("playerGameType", N::Int(gm)), ("seenCredits", N::Byte(self.dims.seen_credits.contains(&p.eid) as i8)),
            ("recipeBook", comp(vec![("recipes", N::List(vec![])), ("toBeDisplayed", N::List(vec![]))])), ("Dimension", N::Str(super::dims::KEYS[d as usize].into())), ("spawn_extra_particles_on_fall", N::Byte(0))];
        if !p.fx.list.is_empty() { v.push(("active_effects", N::List(p.fx.list.iter().map(effect_tag).collect()))); }
        if let Some((c, a, forced)) = p.spawn { v.extend([("SpawnX", N::Int(c[0])), ("SpawnY", N::Int(c[1])), ("SpawnZ", N::Int(c[2])), ("SpawnAngle", N::Float(a as f32)), ("SpawnForced", N::Byte(forced as i8)), ("SpawnDimension", N::Str(super::dims::KEYS[0].into()))]); }
        // the experience, ender chest, attributes and RootVehicle (save_more.rs)
        let mut t = dv(comp(v));
        self.player_more(p, &mut t);
        t
    }
    /// PlayerDataStorage.load into the player at `pi` (only with a save directory): health, food, the inventory, the selected slot, the game
    /// mode, the effects, fire, the fall, the respawn point; the saved position and look when the save is of the player's level. None
    /// without a file.
    pub fn load_player(&mut self, pi: usize) -> Option<(u8, [f64; 3], f64, f64, Option<N>)> {
        let dir = self.save.dir.clone()?;
        let name = self.players.get(pi)?.name.clone();
        let t = crate::rsupport::read_gz_nbt(&format!("{}/playerdata/{}.dat", dir, uuid_str(super::players::offline_uuid(&name))))?;
        let d = self.d.clone();
        let f = |k: &str| t.get(k).map(|v| match v { N::Float(x) => *x as f64, N::Double(x) => *x, x => x.int() as f64 });
        // the experience, ender chest and attributes (save_more.rs)
        self.load_player_more(pi, &t);
        let p = &mut self.players[pi];
        if let Some(h) = f("Health") { p.hp = h; }
        if let Some(x) = t.get("foodLevel") { p.food = x.int() as i32; }
        if let Some(x) = f("foodSaturationLevel") { p.sat = x; }
        if let Some(x) = f("foodExhaustionLevel") { p.exh = x; }
        if let Some(x) = t.get("foodTickTimer") { p.food_timer = x.int() as i32; }
        if let Some(x) = t.get("SelectedItemSlot") { p.held = (x.int() as usize).min(8); }
        if let Some(x) = t.get("playerGameType") { p.gm = (x.int() as u8).min(3); }
        if let Some(x) = t.get("Fire") { p.fire = x.int() as i32; }
        if let Some(x) = f("FallDistance") { p.fall = x; }
        if let Some(x) = f("AbsorptionAmount") { p.fx.absorption = x as f32; }
        p.inv = vec![None; 46];
        for e in t.get("Inventory").map_or(&[][..], |l| l.list()) {
            let Some(it) = super::items::Item::from_nbt(&super::saved::to_item_nbt(e), &d) else { continue };
            let s = e.get("Slot").map_or(-1, |v| v.int() as i8 as i32);
            let m = match s { 0..=8 => 36 + s as usize, 9..=35 => s as usize, 100..=103 => (108 - s) as usize, -106 => 45, _ => continue };
            p.inv[m] = Some(it);
        }
        p.fx.list.clear();
        for e in t.get("active_effects").map_or(&[][..], |l| l.list()) { if let Some(i) = effect_read(e) { let at = p.fx.list.iter().position(|x| x.eff > i.eff).unwrap_or(p.fx.list.len()); p.fx.list.insert(at, i); } }
        p.fx.dirty = true;
        if let (Some(x), Some(y), Some(z)) = (t.get("SpawnX"), t.get("SpawnY"), t.get("SpawnZ")) { p.spawn = Some(([x.int() as i32, y.int() as i32, z.int() as i32], f("SpawnAngle").unwrap_or(0.0), t.get("SpawnForced").map_or(false, |v| v.int() != 0))); }
        let dim = t.get("Dimension").map_or("minecraft:overworld", |v| v.str());
        // a player saved in another level goes there after joining (mob/mech.rs `mech_join_dimension`)
        let dim = super::dims::parse(dim).unwrap_or(self.player_dim(pi));
        let pos = t.get("Pos").map(|l| l.list().iter().map(|v| match v { N::Double(x) => *x, N::Float(x) => *x as f64, x => x.int() as f64 }).collect::<Vec<f64>>())?;
        if pos.len() != 3 || pos.iter().any(|v| !v.is_finite()) { return None; }
        let rot = t.get("Rotation").map_or(vec![], |l| l.list().iter().map(|v| match v { N::Float(x) => *x as f64, x => x.int() as f64 }).collect());
        Some((dim, [pos[0], pos[1], pos[2]], rot.first().copied().unwrap_or(0.0), rot.get(1).copied().unwrap_or(0.0), t.get("RootVehicle").cloned()))
    }
}

/// WorldGenSettings of a new world: the seed, features, no bonus chest, and vanilla's three dimensions (noise generators).
fn world_gen(seed: i64) -> N {
    let noise = |settings: &str, bs: N| comp(vec![("type", N::Str("minecraft:noise".into())), ("settings", N::Str(settings.into())), ("biome_source", bs)]);
    let multi = |p: &str| comp(vec![("type", N::Str("minecraft:multi_noise".into())), ("preset", N::Str(p.into()))]);
    let dim = |t: &str, g: N| comp(vec![("type", N::Str(t.into())), ("generator", g)]);
    comp(vec![("seed", N::Long(seed)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)), ("dimensions", comp(vec![
        ("minecraft:overworld", dim("minecraft:overworld", noise("minecraft:overworld", multi("minecraft:overworld")))),
        ("minecraft:the_nether", dim("minecraft:the_nether", noise("minecraft:nether", multi("minecraft:nether")))),
        ("minecraft:the_end", dim("minecraft:the_end", noise("minecraft:end", comp(vec![("type", N::Str("minecraft:the_end".into()))])))),
    ]))])
}
