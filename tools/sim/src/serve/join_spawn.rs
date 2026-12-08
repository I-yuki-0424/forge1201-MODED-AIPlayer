//! Where a player without a respawn block appears (unit spawn, TASK-20261208-094, docs/proposed/sim-real/unit-spawn.md, D8):
//! ServerPlayer.adjustSpawnLocation with PlayerRespawnLogic.getOverworldRespawnPos of vanilla 1.21.1. Used by the join (the ServerPlayer
//! constructor) and by every return to the world spawn (findRespawnPositionAndUseSpawnBlock: a death with no bed or a missing one, the
//! End's exit): the `spawnRadius` square around the shared spawn is walked from a random start in steps of a coprime, and the first column
//! with a full upper face above no fluid whose cell the player's box fits in wins; with none, the shared spawn, moved up out of blocks and
//! down onto ground.
//!
//! The random: vanilla draws one `nextInt(k)` from `RandomSource.create()`, a NEW LegacyRandomSource seeded from
//! RandomSupport.generateUniqueSeed (nanoTime): unseedable on the real server and NOT the level random. Here the same algorithm is seeded
//! from the world seed, the player's name and the number of that name's earlier spawns, so runs repeat and no draw depends on timing.
//!
//! Only a served world scatters (`Server::scatter`, set by `serve::open`); `Server::new` (the DT runner, unit tests, the dry-build planner)
//! keeps the shared spawn cell. Not modelled: the world border (default size: no effect), the adventure game type, collisions with entities
//! (boats, shulkers).
use super::Server;
use crate::jrand::JRandom;
use crate::tile::{HEIGHT, MINY};

/// The seed of one spawn: FNV-1a of the name, the world seed and the spawn count, through the splitmix64 finaliser (LegacyRandomSource's
/// first draws of neighbouring seeds are close to each other).
fn seed_of(world: i64, name: &str, n: u32) -> i64 {
    let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let mut z = h ^ (world as u64).rotate_left(17) ^ (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as i64
}

/// Block.isFaceFull(shape, UP): the slice of the collision boxes at y = 0.9999999 covers the whole cell.
fn top_face_full(boxes: &[[f64; 6]]) -> bool {
    let top: Vec<&[f64; 6]> = boxes.iter().filter(|b| b[1] <= 0.999_999_9 && b[4] > 0.999_999_9).collect();
    let cuts = |lo: usize| {
        let mut v = vec![0.0, 1.0];
        for b in &top { for e in [b[lo], b[lo + 3]] { if e > 0.0 && e < 1.0 { v.push(e); } } }
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let (xs, zs) = (cuts(0), cuts(2));
    xs.windows(2).all(|x| zs.windows(2).all(|z| {
        let (cx, cz) = ((x[0] + x[1]) / 2.0, (z[0] + z[1]) / 2.0);
        top.iter().any(|b| b[0] <= cx && cx <= b[3] && b[2] <= cz && cz <= b[5])
    }))
}

impl Server {
    /// BlockState.getFluidState() is not empty.
    fn spawn_fluid(&self, id: u16) -> bool {
        matches!(self.d.block(id).name.as_str(), "water" | "lava" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column") || crate::redstone::pr(&self.d, id, "waterlogged") == "true"
    }
    /// The column's chunk, made when missing (ServerLevel.getChunk); false when there is none to make.
    fn spawn_chunk(&mut self, x: i32, z: i32) -> bool {
        if self.s.blk(x, 0, z).is_none() && self.wgen.is_some() { self.gen_chunks(&[(x >> 4, z >> 4)]); }
        self.s.blk(x, 0, z).is_some()
    }
    /// PlayerRespawnLogic.getOverworldRespawnPos(level, x, z). Heights as ChunkAccess.getHeight: the y of the highest block of the
    /// heightmap's kind (MINY - 1 when none).
    pub fn overworld_respawn_pos(&mut self, x: i32, z: i32) -> Option<[i32; 3]> {
        if !self.spawn_chunk(x, z) { return None; }
        let (mut motion_blocking, mut surface, mut ocean_floor) = (MINY - 1, MINY - 1, MINY - 1);
        for y in (MINY..MINY + HEIGHT).rev() {
            let Some(id) = self.s.blk(x, y, z) else { continue };
            if matches!(self.d.block(id).name.as_str(), "air" | "cave_air" | "void_air") { continue; }
            let motion = self.d.fact(id).motion;
            if surface < MINY { surface = y; }
            if motion_blocking < MINY && (motion || self.spawn_fluid(id)) { motion_blocking = y; }
            if motion { ocean_floor = y; break; }
        }
        let k = motion_blocking;
        if k < MINY || (surface <= k && surface > ocean_floor) { return None; }
        for m in (MINY..=(k + 1).min(MINY + HEIGHT - 1)).rev() {
            let Some(id) = self.s.blk(x, m, z) else { continue };
            if self.spawn_fluid(id) { break; }
            if top_face_full(&self.boxes_at([x, m, z])) { return Some([x, m + 1, z]); }
        }
        None
    }
    /// level.noCollision(player, the standing box at the bottom centre of `c`).
    fn spawn_fits(&self, pi: usize, c: [i32; 3]) -> bool {
        let (w, h) = ((0.6f32 / 2.0) as f64, 1.8f32 as f64);
        let (x, y, z) = (c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5);
        self.no_collision(pi, &[x - w, y, z - w, x + w, y + h, z + w])
    }
    /// ServerPlayer.adjustSpawnLocation(level, sharedSpawnPos).getBottomCenter() for player `pi`; the shared spawn cell itself when the
    /// level does not scatter (module doc), is not the overworld, or has no chunk at the spawn.
    pub fn adjusted_spawn(&mut self, pi: usize) -> [f64; 3] {
        let shared = self.world_spawn();
        if self.scatter.is_none() || self.dims.dim != super::dims::OVERWORLD { return shared; }
        let (sx, sy, sz) = (shared[0].floor() as i32, shared[1].floor() as i32, shared[2].floor() as i32);
        if !self.spawn_chunk(sx, sz) { return shared; }
        let name = self.players[pi].name.clone();
        let n = match self.scatter.as_mut() { Some(m) => { let e = m.entry(name.clone()).or_insert(0); *e += 1; *e - 1 } None => 0 };
        let radius = self.rules.get("spawnRadius").and_then(|v| v.parse::<i32>().ok()).unwrap_or(10).max(0);
        let side = radius as i64 * 2 + 1;
        let k = side.saturating_mul(side).min(i32::MAX as i64) as i32;
        let coprime = if k <= 16 { k - 1 } else { 17 };
        let start = JRandom::new(seed_of(self.saved.seqs.world_seed, &name, n)).next_int_b(k);
        for p in 0..k {
            let q = ((start as i64 + coprime as i64 * p as i64) % k as i64) as i32;
            let (r, s) = (q % (radius * 2 + 1), q / (radius * 2 + 1));
            if let Some(c) = self.overworld_respawn_pos(sx + r - radius, sz + s - radius) {
                if self.spawn_fits(pi, c) { return [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5]; }
            }
        }
        let mut c = [sx, sy, sz];
        while !self.spawn_fits(pi, c) && c[1] < MINY + HEIGHT - 1 { c[1] += 1; }
        while self.spawn_fits(pi, [c[0], c[1] - 1, c[2]]) && c[1] > MINY + 1 { c[1] -= 1; }
        [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5]
    }
}
