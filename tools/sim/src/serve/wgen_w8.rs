//! Unit W8: what a generated chunk carries into the level beside its blocks when it becomes FULL (ChunkStatusTasks.full: the LevelChunk
//! made from the ProtoChunk with its block entities and its entities, postLoadProtoChunk's addWorldGenChunkEntities), and the points of
//! interest of its sections (PoiManager.ensureLoadedAndValid: a section without saved POI data that mayHavePoi is filled by
//! updateFromSection the first time it is asked; here when the chunk becomes FULL, as poi::build does for the chunks a level opens with).
use super::super::Server;
use super::Gen;
use crate::nbt::N;

/// The block entity type of a block (BlockEntityType's valid blocks), for the tags a piece left without an id; None: no block entity.
pub fn be_type(name: &str) -> Option<String> {
    let t = match name {
        "spawner" => "mob_spawner",
        "trapped_chest" | "chest" | "barrel" | "dispenser" | "dropper" | "hopper" | "furnace" | "blast_furnace" | "smoker" | "beehive" | "bee_nest" | "lectern"
        | "brewing_stand" | "jukebox" | "bell" | "campfire" | "soul_campfire" | "decorated_pot" | "trial_spawner" | "vault" | "end_gateway" | "end_portal" => name,
        n if n.ends_with("shulker_box") => "shulker_box",
        n if n.ends_with("_sign") && n.contains("hanging") => "hanging_sign",
        n if n.ends_with("_sign") => "sign",
        n if n.ends_with("_bed") => "bed",
        n if n.ends_with("_banner") => "banner",
        n if n.ends_with("suspicious_sand") || n.ends_with("suspicious_gravel") => "brushable_block",
        _ => return None,
    };
    Some(format!("minecraft:{t}"))
}

impl Server {
    /// The chunk `c` made FULL: the block entities the pieces left in it (with id and position, kept for ChunkSerializer.write: `save.rs`
    /// writes them for a chunk no region held), its entities (a type the server models: setPersistenceRequired, finalizeSpawn STRUCTURE
    /// as the pieces call it, added to the level), and its POI.
    pub(super) fn w8_full(&mut self, g: &mut Gen, c: (i32, i32)) {
        self.w8_take_bes(g, c);
        if let Some(list) = g.pending_ents.remove(&c) {
            for (id, v) in list {
                let Some(kind) = super::super::mob::Kind::of(&id) else { continue };   // a type the server does not model (chest minecart, allay)
                let mut m = self.new_mob(kind, v, 0.0);
                m.persistent = true;
                let mut group = None;
                self.finalize_spawn(&mut m, "structure", &mut group);
                self.add_mob(m);
            }
        }
        self.w8_poi(c);
    }
    /// The block entities the decoration left in chunk `c` as saved tags (with id and position; the cell must still hold a block entity
    /// block); merged over what the chunk had (a later tag at a cell replaces the earlier: ProtoChunk / LevelChunk.setBlockEntity).
    fn w8_take_bes(&mut self, g: &mut Gen, c: (i32, i32)) {
        if let Some(list) = g.pending_bes.remove(&c) {
            let mut tags: Vec<N> = vec![];
            for (p, mut n) in list {
                // a later block entity at the same cell replaces the earlier (ProtoChunk.setBlockEntity)
                tags.retain(|t| ["x", "y", "z"].iter().map(|k| t.get(k).map_or(i32::MIN, |v| v.int() as i32)).collect::<Vec<_>>() != p.to_vec());
                let Some(b) = self.s.blk(p[0], p[1], p[2]) else { continue };
                // the cell must still hold a block with a block entity (a later write replaced it: LevelChunk.setBlockState removes it)
                let Some(id) = be_type(&self.d.block(b).name) else { continue };
                if !matches!(&n, N::Comp(_)) { n = N::Comp(vec![]); }
                if n.get("id").is_none() { n.put("id", N::Str(id)); }
                n.put("x", N::Int(p[0])); n.put("y", N::Int(p[1])); n.put("z", N::Int(p[2]));
                tags.push(n);
            }
            if tags.is_empty() { return; }
            let e = g.bes.entry(c).or_default();
            let pos = |t: &N| ["x", "y", "z"].map(|k| t.get(k).map_or(i32::MIN, |v| v.int() as i32));
            for t in tags { let p = pos(&t); e.retain(|o| pos(o) != p); e.push(t); }
        }
    }
    /// The cells where the decorated copy `f` of saved chunk `c` differs from the level: the decoration's writes into it.
    pub(super) fn w8_diff(&self, f: &crate::wg::feature::region::FChunk, c: (i32, i32)) -> Vec<([i32; 3], u16)> {
        let b = crate::wg::feature::bs::bs();
        let same = b.d.blocks.len() == self.d.blocks.len();
        let mut out = vec![];
        for y in f.min_y..f.min_y + f.height { for z in 0..16 { for x in 0..16 {
            let (ax, az) = (c.0 * 16 + x, c.1 * 16 + z);
            let Some(now) = self.s.blk(ax, y, az) else { continue };
            let s = f.get(x, y, z);
            let id = if same { s } else { match self.parse_state(&b.to_str(s)) { Some(i) => i, None => continue } };
            if id != now && (same || b.from_str(&format!("minecraft:{}", self.d.block(now).name)) != Some(s)) { out.push(([ax, y, az], id)); }
        } } }
        out
    }
    /// Vanilla's WorldGenRegion writes into the 3 x 3 around the decorated chunk even where a neighbour is a FULL LevelChunk (a saved
    /// chunk the level holds): LevelChunk.setBlockState with its heightmaps, light check, onRemove / onPlace, and the level's
    /// onBlockStateChange (POI), no neighbour or shape updates and nothing sent to clients: Level.setBlock with UPDATE_KNOWN_SHAPE (16)
    /// alone. The final state of each changed cell is written, in (y, z, x) order. Block entities the decoration left there are merged
    /// into what the chunk saves; entities are dropped (LevelChunk.addEntity does nothing).
    pub(super) fn w8_write_saved(&mut self, g: &mut Gen, writes: &[([i32; 3], u16)], chunks: &[(i32, i32)]) {
        for &(p, id) in writes { crate::redstone::level_set(&mut self.s, p, id, 16); }
        for &c in chunks { self.w8_take_bes(g, c); g.pending_ents.remove(&c); }
    }
    /// PoiManager.updateFromSection for the sections of chunk `c` that may hold a POI state (once the level's POI manager is built).
    fn w8_poi(&mut self, c: (i32, i32)) {
        if !self.s.rt.poi.built { return; }
        let ty = |s: &Server, b: u16| s.s.rt.poi.type_of_state(b);
        for sy in crate::tile::MINY >> 4..(crate::tile::MINY + crate::tile::HEIGHT) >> 4 {
            let mut found = vec![];
            for y in 0..16 { for z in 0..16 { for x in 0..16 {
                let p = [c.0 * 16 + x, sy * 16 + y, c.1 * 16 + z];
                if let Some(t) = self.s.blk(p[0], p[1], p[2]).and_then(|b| ty(self, b)) { found.push((p, t)); }
            } } }
            if found.is_empty() { continue; }
            self.s.rt.poi.check_consistency_with_blocks((c.0, sy, c.1), &found);
        }
    }
}

impl Server {
    /// The biome spawnOriginalMobs reads: WorldGenRegion.getBiome = BiomeManager.getBiome (the fiddled zoom with the obfuscated seed) over
    /// the region's noise biomes, the quart y clamped to the dimension (ChunkAccess.getNoiseBiome): a quart of a chunk the level holds from
    /// the level's biome map, of a chunk the decorator holds from its BIOMES grid, else from the biome source.
    pub(super) fn w8_spawn_biome(&self, g: &Gen, x: i32, y: i32, z: i32) -> String {
        let seed = crate::rsupport::obfuscate_seed(g.seed);
        let (i, j, k) = (x - 2, y - 2, z - 2);
        let (l, m, n) = (i >> 2, j >> 2, k >> 2);
        let (d, e, f) = ((i & 3) as f64 / 4.0, (j & 3) as f64 / 4.0, (k & 3) as f64 / 4.0);
        let (mut o, mut best) = (0, f64::INFINITY);
        for q in 0..8 {
            let (b1, b2, b3) = (q & 4 == 0, q & 2 == 0, q & 1 == 0);
            let v = super::super::structs::fiddled_distance(seed, if b1 { l } else { l + 1 }, if b2 { m } else { m + 1 }, if b3 { n } else { n + 1 },
                if b1 { d } else { d - 1.0 }, if b2 { e } else { e - 1.0 }, if b3 { f } else { f - 1.0 });
            if best > v { o = q; best = v; }
        }
        let (qx, qy, qz) = (if o & 4 == 0 { l } else { l + 1 }, if o & 2 == 0 { m } else { m + 1 }, if o & 1 == 0 { n } else { n + 1 });
        let dt = super::super::dims::dim_type(g.dim);
        let (lo, hi) = (dt.min_y >> 2, ((dt.min_y + dt.height) >> 2) - 1);
        let qy = qy.clamp(lo, hi);
        let c = (qx >> 2, qz >> 2);
        if self.ents.biomes.map.contains_key(&c) { return self.ents.biomes.noise_at_quart(qx, qy, qz).to_string(); }
        let table = &crate::wg::surface::biome_table().0;
        let name = |b: u16| table.get(b as usize).map_or("plains".to_string(), |i| i.name.trim_start_matches("minecraft:").to_string());
        if let Some(f) = g.dec.as_ref().and_then(|dec| dec.w.chunks.get(&c)) {
            let flo = f.min_y >> 2;
            if let Some(&b) = f.biomes.get((((qy - flo) * 4 + (qz & 3)) * 4 + (qx & 3)) as usize) { return name(b); }
        }
        match g.wg { Some(wg) => wg.biome_at(qx, qy, qz).trim_start_matches("minecraft:").to_string(), None => "plains".into() }
    }
    /// Block.updateFromNeighbourShapes of the post-processing for the blocks whose shape the server's own rules (redstone.rs) do not
    /// model: fences (FenceBlock.updateShape: connectsTo with the neighbour's sturdy face, same fence family, a gate across), iron bars and
    /// panes (IronBarsBlock.updateShape), by the library's port (tmpl::update_shape), the sides in UPDATE_SHAPE_ORDER (W, E, N, S; the
    /// vertical sides keep these states). A neighbour the tile does not hold yet is read from the decorator (vanilla's level.getBlockState
    /// brings that chunk to FULL: its blocks are the decorated proto chunk's).
    pub(super) fn w8_side_shapes(&self, g: &Gen, st: u16, p: [i32; 3]) -> u16 {
        use crate::wg::feature::bs::{bs, Dir as D};
        let b = bs();
        let (Some(wg), Some(dec)) = (g.wg, g.dec.as_ref()) else { return st };
        if b.d.blocks.len() != self.d.blocks.len() { return st; }
        let n = b.name(st);
        if !(b.tag(st, "minecraft:fences") || n == "iron_bars" || n.ends_with("glass_pane")) { return st; }
        let w = crate::wg::feature::region::World::new(wg);
        let mut s = st;
        for (d, dx, dz) in [(D::West, -1, 0), (D::East, 1, 0), (D::North, 0, -1), (D::South, 0, 1)] {
            let q = (p[0] + dx, p[1], p[2] + dz);
            let ns = match self.s.blk(q.0, q.1, q.2) { Some(x) => x, None => dec.w.get(q) };
            s = crate::wg::structure::tmpl::update_shape(&w, s, d, ns, (p[0], p[1], p[2]));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::d;
    use super::super::{Gen, Source};
    use super::super::super::Server;
    use crate::nbt::{comp, N};

    fn tmp(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("wg8-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        let _ = std::fs::create_dir_all(&p);
        p
    }
    /// A world folder whose level.dat names a flat overworld of `layers`; the server opened on it (generation radius 0: the join makes
    /// the spawn chunk 0, 0 only).
    fn flat(tag: &str, layers: &[(&str, i32)]) -> (Server, std::path::PathBuf) {
        let dir = tmp(tag);
        let l: Vec<N> = layers.iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
        let g = comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into()))]))]);
        let dims = comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]);
        let w = comp(vec![("seed", N::Long(8)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)), ("dimensions", dims)]);
        let root = comp(vec![("Data", comp(vec![("WorldGenSettings", w), ("LevelName", N::Str("wg8".into()))]))]);
        std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).expect("level.dat");
        let s = super::super::super::open(d(), &dir.join("region").display().to_string(), "", 0, 0, 2).expect("open");
        (s, dir)
    }
    fn gen_spawn(s: &mut Server) { if let Some(g) = s.wgen.as_mut() { g.radius = Some(0); } s.gen_around(0, 0, 0); }

    #[test]
    fn wg8_block_entity_types() {
        assert_eq!(super::be_type("spawner").as_deref(), Some("minecraft:mob_spawner"));
        assert_eq!(super::be_type("chest").as_deref(), Some("minecraft:chest"));
        assert_eq!(super::be_type("red_shulker_box").as_deref(), Some("minecraft:shulker_box"));
        assert_eq!(super::be_type("suspicious_sand").as_deref(), Some("minecraft:brushable_block"));
        assert_eq!(super::be_type("oak_wall_hanging_sign").as_deref(), Some("minecraft:hanging_sign"));
        assert_eq!(super::be_type("stone"), None);
    }

    /// A piece's chest (LootTable, LootTableSeed) reaches the generated chunk's block entities and ChunkSerializer's tag; a block entity
    /// whose cell no longer holds a block entity block is dropped; a later one at the same cell replaces the earlier.
    #[test]
    fn wg8_generated_block_entities_saved() {
        let (mut s, dir) = flat("be", &[("minecraft:bedrock", 1), ("minecraft:chest", 1)]);
        let loot = |seed: i64| comp(vec![("LootTable", N::Str("minecraft:chests/simple_dungeon".into())), ("LootTableSeed", N::Long(seed))]);
        if let Some(g) = s.wgen.as_mut() {
            g.pending_bes.insert((0, 0), vec![([3, -63, 4], loot(1)), ([3, -63, 4], loot(7)), ([5, -64, 5], loot(2))]);
        }
        gen_spawn(&mut s);
        let tags = s.wgen.as_ref().and_then(|g| g.be_tags(0, 0)).cloned().expect("tags");
        assert_eq!(tags.len(), 1, "the bedrock cell has no block entity");
        let t = &tags[0];
        assert_eq!(t.get("id").map(|x| x.str().to_string()).as_deref(), Some("minecraft:chest"));
        assert_eq!((t.get("x").map(|x| x.int()), t.get("y").map(|x| x.int()), t.get("z").map(|x| x.int())), (Some(3), Some(-63), Some(4)));
        assert_eq!(t.get("LootTableSeed").map(|x| x.int()), Some(7));
        let tag = s.chunk_tag(0, 0, 0, None);
        // every chest of the layer is saved (unit SV2: a container nobody filled, with its defaults); the generated one keeps its tag
        let be = tag.get("block_entities").map(|l| l.list().to_vec()).unwrap_or_default();
        let at = |e: &N, k: &str| e.get(k).map(|x| x.int());
        let made: Vec<&N> = be.iter().filter(|e| (at(e, "x"), at(e, "y"), at(e, "z")) == (Some(3), Some(-63), Some(4))).collect();
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].get("LootTable").map(|x| x.str().to_string()).as_deref(), Some("minecraft:chests/simple_dungeon"));
        assert_eq!(be.iter().filter(|e| e.get("LootTable").is_some()).count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The entities a piece adds (an elder guardian of a monument, a witch of a swamp hut) become persistent mobs of the level when their
    /// chunk is FULL; a type the server does not model (a chest minecart) is left out.
    #[test]
    fn wg8_structure_entities_join_the_level() {
        let (mut s, dir) = flat("ents", &[("minecraft:bedrock", 1), ("minecraft:stone", 3)]);
        if let Some(g) = s.wgen.as_mut() {
            g.pending_ents.insert((0, 0), vec![("minecraft:witch".into(), [4.5, -60.0, 4.5]), ("minecraft:chest_minecart".into(), [6.5, -59.5, 6.5])]);
            g.pending_ents.insert((1, 0), vec![("minecraft:witch".into(), [20.5, -60.0, 4.5])]);
        }
        let before = s.ents.live().count();
        gen_spawn(&mut s);
        let mobs: Vec<_> = s.ents.live().filter(|m| m.kind == super::super::super::mob::Kind::Witch).collect();
        assert_eq!(s.ents.live().count() - before, 1);
        assert_eq!(mobs.len(), 1);
        assert!(mobs[0].persistent);
        assert_eq!(mobs[0].pos, [4.5, -60.0, 4.5]);
        assert!(s.wgen.as_ref().map_or(false, |g| g.pending_ents.contains_key(&(1, 0))), "chunk 1, 0 is not FULL yet");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The POI blocks of a generated chunk are in the level's POI manager (PoiManager.updateFromSection of a section without POI data).
    #[test]
    fn wg8_poi_of_generated_chunks() {
        let (mut s, dir) = flat("poi", &[("minecraft:bedrock", 1), ("minecraft:bee_nest", 1)]);
        assert!(s.s.rt.poi.built);
        gen_spawn(&mut s);
        assert_eq!(s.s.rt.poi.get_type([7, -63, 9]).map(|t| t.name()), Some("bee_nest"));
        assert_eq!(s.s.rt.poi.get_in_chunk(&|_| true, 0, 0, crate::poi::Occupancy::Any).count(), 256);
        assert!(s.s.rt.poi.get_type([7, -64, 9]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One pipeline: the noise generator's decorator owns the structure Placer (the starts that give beards, references, saved starts
    /// and the placed pieces) when the world generates features, none without.
    #[test]
    fn wg8_one_structure_pipeline() {
        let mut g = Gen::new(0, 42, Source::Noise("minecraft:overworld".into()), true);
        assert!(g.init().is_ok());
        assert!(g.st().is_some() && g.dec.as_ref().map_or(false, |d| d.structures.is_some()));
        let mut g2 = Gen::new(0, 42, Source::Noise("minecraft:overworld".into()), false);
        assert!(g2.init().is_ok());
        assert!(g2.st().is_none());
    }

    /// The post-processing's side shapes of a fence: a sturdy face and a fence of the same family connect, air does not; a neighbour the
    /// tile does not hold reads from the decorator (void air here: none).
    #[test]
    fn wg8_post_processing_fence_shapes() {
        let (mut s, dir) = flat("fence", &[("minecraft:bedrock", 1), ("minecraft:stone", 3)]);
        gen_spawn(&mut s);
        let mut g = Gen::new(0, 42, Source::Noise("minecraft:nether".into()), true);
        assert!(g.init().is_ok());
        let st = |s: &Server, n: &str| s.parse_state(n).expect(n);
        let fence = st(&s, "oak_fence");
        s.s.edits.insert((5, -59, 5), fence);
        s.s.edits.insert((6, -59, 5), st(&s, "stone"));
        s.s.edits.insert((5, -59, 4), st(&s, "oak_fence"));
        s.s.edits.insert((4, -59, 5), st(&s, "nether_brick_fence"));
        let got = s.w8_side_shapes(&g, fence, [5, -59, 5]);
        assert_eq!(got, st(&s, "oak_fence[east=true,north=true,south=false,west=false,waterlogged=false]"));
        // at the tile's edge (x 15 -> 16 unloaded): the decorator holds nothing there, so no connection
        let got = s.w8_side_shapes(&g, st(&s, "oak_fence[east=true]"), [15, -59, 5]);
        assert_eq!(got, fence);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new chunk's decoration writes into a saved FULL neighbour: the cells its decorated copy changed are set in the level (flags 16:
    /// no neighbour updates), the block entities it left there are saved with that chunk, its entities are dropped.
    #[test]
    fn wg8_decoration_writes_into_saved_neighbours() {
        let (mut s, dir) = flat("nb", &[("minecraft:bedrock", 1), ("minecraft:stone", 3)]);
        gen_spawn(&mut s);
        let mut g = Gen::new(0, 42, Source::Noise("minecraft:overworld".into()), true);
        assert!(g.init().is_ok());
        let Some(wg) = g.wg else { panic!("no generator") };
        let mut f = s.fchunk_of_tile((0, 0), wg).expect("copy");
        assert!(s.w8_diff(&f, (0, 0)).is_empty(), "an unchanged copy writes nothing");
        let b = crate::wg::feature::bs::bs();
        f.set_raw(3, -60, 3, b.id("chest"));
        f.set_raw(4, -61, 3, b.air);
        let w = s.w8_diff(&f, (0, 0));
        assert_eq!(w.len(), 2);
        g.pending_bes.insert((0, 0), vec![([3, -60, 3], comp(vec![("LootTable", N::Str("minecraft:chests/simple_dungeon".into())), ("LootTableSeed", N::Long(5))]))]);
        g.pending_ents.insert((0, 0), vec![("minecraft:witch".into(), [1.5, -60.0, 1.5])]);
        let before = s.ents.live().count();
        s.w8_write_saved(&mut g, &w, &[(0, 0)]);
        assert_eq!(s.name_at([3, -60, 3]), "chest");
        assert_eq!(s.name_at([4, -61, 3]), "air");
        assert_eq!(s.ents.live().count(), before, "LevelChunk.addEntity does nothing");
        assert_eq!(g.be_tags(0, 0).map(|v| v.len()), Some(1));
        s.wgen = Some(Box::new(g));
        let tag = s.chunk_tag(0, 0, 0, Some(comp(vec![("block_entities", N::List(vec![]))])));
        let be = tag.get("block_entities").map(|l| l.list().to_vec()).unwrap_or_default();
        assert_eq!(be.len(), 1);
        assert_eq!(be[0].get("LootTableSeed").map(|x| x.int()), Some(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A player walking over a fresh Nether (generation radius 2, one FULL chunk a tick): the CARVERS workers change nothing the level
    /// gets (every generated cell equal with 0 and with 3 workers), and the ticks' times are printed.
    #[test]
    fn wg8_workers_change_nothing_walking() {
        let run = |threads: usize| -> (Server, Vec<f64>, std::path::PathBuf) {
            let dir = tmp(&format!("walk{threads}"));
            let mut s = super::super::super::open(d(), &dir.join("region").display().to_string(), "", 0, 0, 6).expect("open");
            s.set_world_seed(42);
            s.gen_enable(&dir.display().to_string(), super::super::super::dims::NETHER);
            if let Some(g) = s.wgen.as_mut() { g.radius = Some(2); g.per_tick = Some(1); g.threads = Some(threads); }
            s.spawn = [0.5, 70.0, 0.5];
            crate::serve::tests::q(&mut s, r#"{"op":"join","p":"A"}"#);
            let mut ms = vec![];
            for t in 0..120 {
                s.players[0].pos = [0.5 + t as f64 * 0.4, 70.0, 0.5];
                let t0 = std::time::Instant::now();
                s.gen_tick();
                ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            (s, ms, dir)
        };
        let (a, ma, da) = run(0);
        let (b, mb, db) = run(3);
        assert_eq!(a.wgen.as_ref().map(|g| g.full.clone()), b.wgen.as_ref().map(|g| g.full.clone()));
        let full = a.wgen.as_ref().map_or(vec![], |g| g.full.clone());
        assert!(full.len() > 25, "the walk generated {} chunks", full.len());
        for &(cx, cz) in &full { for y in 0..128 { for z in 0..16 { for x in 0..16 {
            assert_eq!(a.s.blk(cx * 16 + x, y, cz * 16 + z), b.s.blk(cx * 16 + x, y, cz * 16 + z), "{cx},{cz} {x} {y} {z}");
        } } } }
        let stat = |m: &[f64]| { let mut v = m.to_vec(); v.sort_by(|x, y| x.total_cmp(y)); (v[v.len() / 2], v[v.len() - 1], v.iter().sum::<f64>()) };
        println!("wg8 walk ({} chunks): tick ms median / max / total without workers {:?}, with 3 {:?}", full.len(), stat(&ma), stat(&mb));
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }
}
