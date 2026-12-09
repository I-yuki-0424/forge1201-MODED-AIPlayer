//! NaturalSpawner as vanilla 1.21.1 runs it from ServerChunkCache.tickChunks: createState (the mob counts by category of the mobs that may
//! despawn, LocalMobCapCalculator per player), then per ticking chunk near a player spawnForChunk: each category (MONSTER, CREATURE,
//! AMBIENT, AXOLOTLS, UNDERGROUND_WATER_CREATURE, WATER_CREATURE, WATER_AMBIENT; CREATURE only when the game time is a multiple of 400)
//! under its global cap (max x spawnable chunks / 289) and the local cap of a nearby player; spawnCategoryForChunk (getRandomPosWithin up to
//! the WORLD_SURFACE height + 1), spawnCategoryForPosition (not in a redstone conductor; three packs of up to ceil(4 nextFloat) tries walking
//! +-5; the nearest non-spectator player more than 24 blocks away and the world spawn more than 24; getRandomSpawnMobAt from the biome's
//! spawner list by weight; the pack size; isValidSpawnPostitionForType: SpawnPlacements ON_GROUND (isValidSpawn below, empty cells),
//! the type's spawn rules (Monster.checkMonsterSpawnRules with isDarkEnoughToSpawn, Animal.checkAnimalSpawnRules), no collision of the spawn
//! box; isValidPositionForMob: the walk target value and the spawn obstruction; finalizeSpawn; the cluster size 4).
//! Biomes come from the region files (anvil.rs chunk_biomes); the spawner lists and costs from the game (data/mobs-1.21.1.json).
//!
//! The biome is BiomeManager's zoomed one once the world seed is known; structures' spawn lists through mobsAt (structs.rs).
//! Not modelled: the spawn potential of the biomes with spawn costs, the chunks' inhabited time; types the server does
//! not model (bats, slimes, endermen, witches, squids, fish, axolotls, horses ...) are drawn as vanilla draws them and then refused.
use super::{bb_of, collides, meets, Cat, Kind, Mob, Server};
use crate::json::{self, J};
use std::collections::HashMap;
use std::rc::Rc;

pub const COLORS: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
const RAW: &str = include_str!("../../../data/mobs-1.21.1.json");

/// The game's tables: per biome the spawners by category ([type, weight, min, max]) and spawn costs; the entity loot tables; explosion
/// resistance per block.
pub struct Tables { pub spawners: HashMap<String, HashMap<String, Vec<(String, i32, i32, i32)>>>, pub costs: HashMap<String, HashMap<String, (f64, f64)>>, pub loot: HashMap<String, J>, pub resist: HashMap<String, f32> }
impl Tables {
    pub fn load() -> Tables {
        let j = json::parse(RAW).unwrap_or(J::Null);
        let mut spawners = HashMap::new(); let mut costs = HashMap::new();
        for (b, v) in j.get("biomes").obj() {
            let sp = v.get("spawners").obj().iter().map(|(c, l)| (c.clone(), l.arr().iter().map(|e| (e.at(0).s().to_string(), e.at(1).i() as i32, e.at(2).i() as i32, e.at(3).i() as i32)).collect())).collect();
            spawners.insert(b.clone(), sp);
            costs.insert(b.clone(), v.get("costs").obj().iter().map(|(k, c)| (k.clone(), (c.at(0).f(), c.at(1).f()))).collect());
        }
        let loot = j.get("loot").obj().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let resist = j.get("resist").obj().iter().map(|(k, v)| (k.clone(), v.f() as f32)).collect();
        Tables { spawners, costs, loot, resist }
    }
}
/// The biomes of the loaded chunks: per chunk, per section the 64 quarter cells (indexes into `names`).
#[derive(Default, Clone)]
pub struct Biomes { pub names: Vec<String>, pub map: HashMap<(i32, i32), Vec<[u16; 64]>>, /** BiomeManager's zoom seed (obfuscateSeed of the world seed) once known: structs.rs */ pub zoom: Option<i64> }
impl Biomes {
    /// ChunkAccess.getNoiseBiome at the quarter cell of a block (plains where the region files gave none).
    pub fn at(&self, p: [i32; 3]) -> &str {
        if let Some(z) = self.zoom { return self.zoomed(p, z); }   // Level.getBiome: BiomeManager.getBiome
        let (cx, cz) = (p[0] >> 4, p[2] >> 4);
        let Some(c) = self.map.get(&(cx, cz)) else { return "plains" };
        let si = ((p[1] - crate::tile::MINY) >> 4).clamp(0, crate::tile::SECS as i32 - 1) as usize;
        let (qx, qy, qz) = ((p[0] & 15) >> 2, ((p[1] - crate::tile::MINY) & 15) >> 2, (p[2] & 15) >> 2);
        self.names.get(c[si][((qy << 4) | (qz << 2) | qx) as usize] as usize).map_or("plains", |s| s.as_str())
    }
}
/// SpawnGroupData carried between the mobs of a pack.
#[derive(Clone, Copy, Debug)]
pub enum Group { Zombie { baby: bool, jockey: bool }, Ageable { count: i32, baby_chance: f32, should_spawn_baby: bool }, Spider,
    /// Horse.HorseGroupData / Llama.LlamaGroupData: AgeableMobGroupData with the herd's variant (mob/horse/).
    Herd { count: i32, baby_chance: f32, should_spawn_baby: bool, variant: i32 },
    /// AbstractSchoolingFish.SchoolSpawnGroupData (the leader) / TropicalFish.TropicalFishGroupData (with the variant) (mob/water/).
    School { leader: i32, variant: Option<i32> },
    /// Axolotl.AxolotlGroupData: the two variants and AgeableMobGroupData(false)'s count (mob/amphib/).
    Axolotl { vars: [i32; 2], count: i32 } }
/// NaturalSpawner.SpawnState: the spawnable chunk count, the counts per category, the per-player counts.
/// (Unit E3: Fx maps, only looked up, never iterated.)
pub struct State { pub chunks: i32, pub counts: FxMap<Cat, i32>, pub per_player: FxMap<i32, FxMap<Cat, i32>>, near: FxMap<(i32, i32), std::rc::Rc<[i32]>>,
    /// Unit E5: the non-spectators of this tick (entity id, chunk x, chunk z, position) in player order, so `players_near` floors no position.
    pl: Vec<(i32, i32, i32, [f64; 3])> }
type FxMap<K, V> = crate::wg::fx::FxMap<K, V>;

/// ChunkMap.playerIsCloseEnoughForSpawning: not a spectator, within chunk distance 8 and under 128 blocks of the chunk centre.
fn close_for_spawning(p: [f64; 3], (px, pz): (i32, i32), cx: i32, cz: i32) -> bool {
    let (dx, dz) = ((cx * 16 + 8) as f64 - p[0], (cz * 16 + 8) as f64 - p[2]);
    (cx - px).abs().max((cz - pz).abs()) <= 8 && dx * dx + dz * dz < 16384.0
}

impl Server {
    /// (Unit E3: the cached list shared, not copied per call.)
    fn players_near(&self, st: &mut State, cx: i32, cz: i32) -> std::rc::Rc<[i32]> {
        if let Some(v) = st.near.get(&(cx, cz)) { return v.clone(); }
        let v: std::rc::Rc<[i32]> = st.pl.iter().filter(|p| close_for_spawning(p.3, (p.1, p.2), cx, cz)).map(|p| p.0).collect();
        st.near.insert((cx, cz), v.clone());
        v
    }
    /// NaturalSpawner.createState with LocalMobCapCalculator; DistanceManager.getNaturalSpawnChunkCount: the chunks within 8 (Chebyshev) of
    /// any player.
    pub fn spawn_state(&mut self) {
        // unit E3: the chunks within 8 of a player counted on a grid over the players' box (was a set of every player's 17 x 17)
        let pc: Vec<(i32, i32)> = self.players.iter().map(|p| ((p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4)).collect();
        let chunks = match (pc.iter().map(|c| c.0).min(), pc.iter().map(|c| c.1).min(), pc.iter().map(|c| c.0).max(), pc.iter().map(|c| c.1).max()) {
            (Some(x0), Some(z0), Some(x1), Some(z1)) if (x1 - x0 + 17) as i64 * ((z1 - z0 + 17) as i64) <= 1 << 20 => {
                let (w, h) = ((x1 - x0 + 17) as usize, (z1 - z0 + 17) as usize);
                let mut g = vec![false; w * h];
                for &(px, pz) in &pc { for z in 0..17 { let r = (pz - z0) as usize + z; for x in 0..17 { g[r * w + (px - x0) as usize + x] = true; } } }
                g.iter().filter(|&&b| b).count()
            }
            _ => { let mut cells: crate::wg::fx::FxSet<(i32, i32)> = Default::default(); for &(px, pz) in &pc { for x in -8..=8 { for z in -8..=8 { cells.insert((px + x, pz + z)); } } } cells.len() }
        };
        let mut st = State { chunks: chunks as i32, counts: Default::default(), per_player: Default::default(), near: Default::default(),
            pl: self.players.iter().filter(|p| p.gm != 3).map(|p| (p.eid, (p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4, p.pos)).collect() };
        let mobs: Vec<(Cat, [f64; 3], bool)> = self.ents.live().map(|m| (m.kind.cat(), m.pos, m.persistent)).collect();
        for (cat, pos, persistent) in mobs {
            if persistent || cat == Cat::Misc { continue; }
            let (cx, cz) = ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
            if self.s.blk(cx * 16, 0, cz * 16).is_none() || !self.s.rt.tickets.full((cx, cz)) { continue; }   // getFullChunk (unit unload: FULL only)
            for &pid in self.players_near(&mut st, cx, cz).iter() { *st.per_player.entry(pid).or_default().entry(cat).or_insert(0) += 1; }
            *st.counts.entry(cat).or_insert(0) += 1;
        }
        self.ents.spawning = Some(st);
    }
    /// NaturalSpawner.spawnForChunk for one ticking chunk.
    pub fn spawn_for_chunk(&mut self, cx: i32, cz: i32) {
        let Some(mut st) = self.ents.spawning.take() else { return };
        if !self.rule("doMobSpawning") { self.ents.spawning = Some(st); return; }
        let persistent = self.game_time() % 400 == 0;
        // ServerChunkCache's spawnEnemies (MinecraftServer.isSpawningMonsters: not Peaceful) and spawnFriendlies (always on a dedicated
        // server), then spawnForChunk's filter on the categories
        let enemies = self.difficulty != 0;
        for cat in Cat::SPAWNING {
            if (!enemies && !cat.friendly()) || (cat.persistent() && !persistent) { continue; }
            // canSpawnForCategory: the global cap, then a nearby player under the local cap
            let cap = cat.max() * st.chunks / 289;
            if *st.counts.get(&cat).unwrap_or(&0) >= cap { continue; }
            let near = self.players_near(&mut st, cx, cz);
            if !near.iter().any(|p| st.per_player.get(p).map_or(true, |c| *c.get(&cat).unwrap_or(&0) < cat.max())) { continue; }
            self.spawn_category_for_chunk(&mut st, cat, cx, cz);
        }
        self.ents.spawning = Some(st);
    }
    /// The WORLD_SURFACE heightmap: the highest non-air cell of a column (MINY - 1 when none).
    pub fn surface(&self, x: i32, z: i32) -> i32 {
        if let Some(c) = self.s.cols.borrow().get(&(x, z)) { if c[1] != i32::MIN { return c[1]; } }
        let mut y = crate::tile::MINY + crate::tile::HEIGHT - 1;
        while y >= crate::tile::MINY && self.bf([x, y, z]).air { y -= 1; }
        self.s.cols.borrow_mut().entry((x, z)).or_insert([i32::MIN; 2])[1] = y;
        y
    }
    fn spawn_category_for_chunk(&mut self, st: &mut State, cat: Cat, cx: i32, cz: i32) {
        // getRandomPosWithin
        let i = cx * 16 + self.s.rt.random.next_int_b(16);
        let j = cz * 16 + self.s.rt.random.next_int_b(16);
        let k = self.surface(i, j) + 1;
        let l = self.s.rt.random.next_int_b(k - crate::tile::MINY + 1) + crate::tile::MINY;
        if l < crate::tile::MINY + 1 { return; }
        self.spawn_category_for_position(st, cat, cx, cz, [i, l, j]);
    }
    fn spawn_category_for_position(&mut self, st: &mut State, cat: Cat, cx: i32, cz: i32, p: [i32; 3]) {
        let y = p[1];
        if self.bf(p).conductor { return; }
        // Level.getSharedSpawnPos: one stored position (here computed once per call; no block changes inside the loop)
        let sp = self.world_spawn();
        let mut j = 0;
        for _ in 0..3 {
            let (mut l, mut m) = (p[0], p[2]);
            let mut data: Option<(String, i32, i32, i32)> = None;
            let mut group: Option<Group> = None;
            let mut o = (self.s.rt.random.next_float() * 4.0).ceil() as i32;
            let mut q = 0;
            while q < o {
                l += self.s.rt.random.next_int_b(6) - self.s.rt.random.next_int_b(6);
                m += self.s.rt.random.next_int_b(6) - self.s.rt.random.next_int_b(6);
                q += 1;
                let (d, e) = (l as f64 + 0.5, m as f64 + 0.5);
                // Level.getNearestPlayer(x, y, z, -1, false): non-spectators
                let mut best: Option<f64> = None;
                for pl in &self.players { if pl.gm == 3 { continue; } let f = (pl.pos[0] - d).powi(2) + (pl.pos[1] - y as f64).powi(2) + (pl.pos[2] - e).powi(2); if best.map_or(true, |b| f < b) { best = Some(f); } }
                let Some(f) = best else { continue };
                // isRightDistanceToPlayerAndSpawnPoint
                if f <= 576.0 { continue; }
                let c = [sp[0].floor() + 0.5, sp[1].floor() + 0.5, sp[2].floor() + 0.5];
                if (c[0] - d).powi(2) + (c[1] - y as f64).powi(2) + (c[2] - e).powi(2) < 576.0 { continue; }
                if !((l >> 4, m >> 4) == (cx, cz) || self.s.blk(l, 0, m).is_some()) { continue; }
                if data.is_none() {
                    // getRandomSpawnMobAt: the biome's list for the category, by weight
                    let list = self.mobs_at(cat, [l, y, m]);
                    let total: i32 = list.iter().map(|e| e.1).sum();
                    if total == 0 { break; }
                    let mut w = self.s.rt.random.next_int_b(total);
                    let mut pick = None;
                    for e in &list { w -= e.1; if w < 0 { pick = Some(e.clone()); break; } }
                    let Some(e) = pick else { break };
                    o = e.2 + self.s.rt.random.next_int_b(1 + e.3 - e.2);
                    data = Some(e);
                }
                let Some((ty, ..)) = data.clone() else { break };
                // canSpawnMobAt: the entry is in the list at this position (no draw: checked ahead of the despawn distance)
                if let Some(e) = &data { if !self.mobs_at(cat, [l, y, m]).contains(e) { continue; } }
                let Some(kind) = Kind::of(&ty) else { continue };   // a type the server does not model
                if !self.valid_spawn_position(kind, [l, y, m], f) { continue; }
                // getMobForSpawn, moveTo(x + 0.5, y, z + 0.5, nextFloat * 360, 0)
                let yaw = self.s.rt.random.next_float() * 360.0;
                let mut mob = self.new_mob(kind, [d, y as f64, e], yaw);
                if !self.valid_position_for_mob(&mob, f) { continue; }
                self.finalize_spawn(&mut mob, "natural", &mut group);
                j += 1;
                let mpos = mob.pos;
                let lone = super::water::max_group_reached(&mob);
                self.add_mob(mob);
                // afterSpawn
                *st.counts.entry(cat).or_insert(0) += 1;
                let (mx, mz) = ((mpos[0].floor() as i32) >> 4, (mpos[2].floor() as i32) >> 4);
                for &pid in self.players_near(st, mx, mz).iter() { *st.per_player.entry(pid).or_default().entry(cat).or_insert(0) += 1; }
                if j >= super::nether::max_cluster(kind).unwrap_or_else(|| super::water::max_spawn_cluster(kind)) { return; }
                if lone { break; }
            }
        }
    }
    /// NaturalSpawner.mobsAt: a structure's spawn override (structs.rs) or the biome's list at the position (Level.getBiome, zoomed).
    pub fn mobs_at(&self, cat: Cat, p: [i32; 3]) -> Vec<(String, i32, i32, i32)> {
        let bricks = self.s.name(p[0], p[1] - 1, p[2]) == "nether_bricks";
        if let Some(l) = self.saved.structs.mobs_at(cat.name(), p, bricks) { return l; }
        let biome = self.ents.biomes.at(p).to_string();
        self.ents.data.spawners.get(&biome).and_then(|b| b.get(cat.name())).cloned().unwrap_or_default()
    }
    /// NaturalSpawner.isValidSpawnPostitionForType.
    fn valid_spawn_position(&mut self, kind: Kind, p: [i32; 3], f: f64) -> bool {
        let dd = kind.cat().despawn() as f64;
        if f > dd * dd { return false; }
        if !placement_ok(self, kind, p) { return false; }
        if !spawn_rules(self, kind, p, "natural") { return false; }
        let (w, h, _) = kind.dims();
        !collides(&self.s, &bb_of([p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], w, h))
    }
    /// NaturalSpawner.isValidPositionForMob: Mob.checkSpawnRules (the walk target value) and checkSpawnObstruction (no liquid, no entity
    /// that blocks building in the box).
    fn valid_position_for_mob(&mut self, m: &Mob, f: f64) -> bool {
        let dd = m.kind.cat().despawn() as f64;
        if f > dd * dd && !m.kind.animal() { return false; }
        if super::goals::walk_target(self, m, m.cell()) < 0.0 { return false; }
        let b = m.bb();
        // Drowned.checkSpawnObstruction: liquid allowed
        if self.box_liquid(&b) && m.kind != Kind::Drowned && m.kind != Kind::Strider && !super::water::mine(m.kind) { return false; }
        // Ocelot.checkSpawnObstruction (pet/)
        if m.kind == Kind::Ocelot && !super::pet::ocelot_obstruction(self, m) { return false; }
        !self.entities_in(b, None).iter().any(|l| l.alive && meets(&l.bb(), &b))
    }
}
/// SpawnPlacementTypes.ON_GROUND.isSpawnPositionOk: the block below allows spawning (isValidSpawn), the cell and the one above are valid
/// empty spawn blocks (NaturalSpawner.isValidEmptySpawnBlock: no full collision cube, no signal source, no fluid, no rail, not dangerous).
pub fn placement_ok(srv: &Server, kind: Kind, p: [i32; 3]) -> bool {
    if let Some(r) = super::undead::placement(srv, kind, p) { return r; }
    if let Some(r) = super::water::placement(srv, kind, p) { return r; }
    if let Some(r) = super::nether::placement(srv, kind, p) { return r; }
    if let Some(r) = super::pet::placement(srv, kind, p) { return r; }
    use super::blocks::SpawnRule::*;
    let below = srv.bf([p[0], p[1] - 1, p[2]]);
    let ok = match below.spawn { Never | OcelotParrot | PolarBear => false, Always => true, FireImmune => kind.fire_immune(), Default => below.sturdy_up && below.light < 14 };
    if !ok { return false; }
    let empty = |q: [i32; 3]| { let b = srv.bf(q); !b.full && !b.signal && b.fluid == 0 && !b.no_spawn_inside && !(b.danger || b.burning && !kind.fire_immune()) };
    empty(p) && empty([p[0], p[1] + 1, p[2]])
}
/// SpawnPlacements.checkSpawnRules for the modelled types: Monster.checkMonsterSpawnRules or Animal.checkAnimalSpawnRules.
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], reason: &str) -> bool {
    if let Some(r) = super::undead::spawn_rules(srv, kind, p, reason) { return r; }
    if let Some(r) = super::cave::spawn_rules(srv, kind, p, reason) { return r; }
    if let Some(r) = super::water::spawn_rules(srv, kind, p, reason) { return r; }
    if let Some(r) = super::amphib::spawn_rules(srv, kind, p, reason) { return r; }
    if let Some(r) = super::nether::spawn_rules(srv, kind, p, reason) { return r; }
    if let Some(r) = super::pet::spawn_rules(srv, kind, p, reason) { return r; }
    if kind.monster() {
        if srv.difficulty == 0 { return false; }
        if !(reason == "spawner" || reason == "trial_spawner") && !dark_enough(srv, p) { return false; }
        let b = srv.bf([p[0], p[1] - 1, p[2]]);
        use super::blocks::SpawnRule::*;
        return match b.spawn { Never | OcelotParrot | PolarBear => false, Always => true, FireImmune => kind.fire_immune(), Default => b.sturdy_up && b.light < 14 };
    }
    // Animal: grass below (ANIMALS_SPAWNABLE_ON) and raw brightness above 8
    srv.s.rt.day = srv.day;
    srv.s.name(p[0], p[1] - 1, p[2]) == "grass_block" && crate::ticking::raw_brightness(&mut srv.s, p, 0) > 8
}
/// Monster.isDarkEnoughToSpawn: sky light over nextInt(32) refuses; block light over 0 refuses (the overworld's limit); the local
/// brightness at most UniformInt(0, 7).sample.
pub fn dark_enough(srv: &mut Server, p: [i32; 3]) -> bool {
    let sky = crate::ticking::sky_light(&mut srv.s, p);
    if sky > srv.s.rt.random.next_int_b(32) { return false; }
    if crate::ticking::block_light(&mut srv.s, p) > 0 { return false; }
    srv.s.rt.day = srv.day;
    // isThundering: getMaxLocalRawBrightness(pos, 10)
    let j = if srv.s.rt.wx.is_thundering() { crate::ticking::raw_brightness(&mut srv.s, p, 10) } else { crate::ticking::local_brightness(&mut srv.s, p) };
    j <= srv.s.rt.random.next_int_b(8)
}
/// The summon command's mob: EntityType.create, moveTo, finalizeSpawn(COMMAND) (SummonCommand.createEntity).
pub fn summon(srv: &mut Server, kind: Kind, pos: [f64; 3]) -> i32 {
    let mut m = srv.new_mob(kind, pos, 0.0);
    m.fire = 0;                                                                 // Entity.load of the command's tag: no Fire = 0 (until its first move)
    crate::serve::save_keys::summon_load(&mut m);                              // its readAdditionalSaveData's getAttribute (unit SV2)
    super::super::dt8::summon_load(srv, &mut m);                              // the families' readAdditionalSaveData of the tag (unit DT8)
    // Villager.readAdditionalSaveData of the command's tag: refreshBrain (new sensors and ShufflingLists after the constructor's)
    if kind == Kind::Villager { if let Some(mut br) = m.brain.take() { srv.villager_refresh_brain(&mut m, &mut br); m.brain = Some(br); } }
    let mut g = None;
    srv.finalize_spawn(&mut m, "command", &mut g);
    srv.add_mob(m)
}
pub fn _unused(_: Rc<()>) {}
