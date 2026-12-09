//! The random-tick engine of the level (ServerChunkCache.tickChunks -> ServerLevel.tickChunk), the level's own random (Level.random and
//! Level.randValue), sky darkening, light levels for the blocks that read them, and the dispatch of the block hooks of this unit (fire.rs,
//! gravity.rs, plants.rs) from the level machinery in redstone.rs. Runs when `Rt.on` is set (the test server sets it; SIM_BLOCKS=0 turns it
//! off); the RL `run` mode leaves it off and keeps sim.rs's dug-column gravity.
//!
//! One random-tick phase (level.rs, between the fluid ticks and the block events): the loaded chunks shuffled with Level.random
//! (Util.shuffle); per chunk a player is close enough to (ChunkMap.anyPlayerCloseEnoughForSpawning: chunk distance <= 8 by
//! DistanceManager's naturalSpawnChunkCounter and < 128 blocks from the chunk centre; block ticking needs simulation distance + 1, which the
//! test profile's 8 always covers): thunder (no draw while it does not rain), `randomTickSpeed` precipitation tries at nextInt(48) == 0 (a
//! position from getBlockRandomPos; rain is off and biomes are absent, so nothing freezes), then for every randomly ticking section
//! `randomTickSpeed` positions from getBlockRandomPos (randValue = randValue * 3 + 1013904223) with the block's randomTick, then the fluid's
//! (lava's LiquidBlock.randomTick ticks its fluid, then the fluid ticks again: vanilla does both).
//!
//! A section's ticking count (LevelChunkSection tickingBlockCount + tickingFluidCount) and its light emitters are indexed once from the
//! tile's palettes and the edits, then kept by `changed` (Sim::set).
//!
//! Light: the light engine of light.rs (LevelLightEngine, unit 7a), read as the level reads it. Raw brightness = max(sky - skyDarken, block) (LevelLightEngine.getRawBrightness); skyDarken follows Level.updateSkyBrightness
//! from the day time (no rain or thunder).
//!
//! Not modelled: natural spawning's draws from Level.random between chunks (no spawning), lightning, freezing and snow (no biomes, no
//! weather), the chunk list order before the shuffle (vanilla: ChunkMap's hash order; here the tile's order).
use crate::jrand::{self, JRandom};
use crate::sim::Sim;
use crate::tile::{MINY, SECS};

pub type P = [i32; 3];

/// The level state this unit adds (owned by Sim).
pub struct Rt {
    /// Random ticks, fire, falling blocks and the growth blocks run (the server sets it).
    pub on: bool,
    /// Level.random: every draw of the level's blocks (shuffle, random ticks, fire, scheduled-tick delays, item velocities).
    pub random: JRandom,
    /// Level.randValue (getBlockRandomPos).
    pub rand_value: i32,
    /// Game rules randomTickSpeed and doFireTick, the difficulty id (fire spread), the day time (sky darkening), doEntityDrops.
    pub speed: i32, pub fire_tick: bool, pub difficulty: i32, pub day: i64, pub entity_drops: bool,
    /// The non-spectator players' positions (chunk eligibility).
    pub players: Vec<[f64; 3]>,
    /// Per section (chunk x, section index, chunk z): (randomly ticking cells, light emitters, LevelChunkSection.tickingFluidCount).
    sections: crate::wg::fx::FxMap<(i32, i32, i32), (u32, u32, i32)>,
    /// Per block state: it holds a fluid (BlockState.getFluidState is not empty), built with `sections`.
    fluid: Vec<bool>,
    built: bool,
    /// The level's light engine (light.rs).
    pub light: crate::light::Light,
    /// The level's points of interest (poi.rs, ServerLevel.getPoiManager).
    pub poi: crate::poi::PoiManager,
    /// The falling block entities (gravity.rs) and their events for the server.
    pub falling: Vec<crate::gravity::FallingEnt>, pub fev: Vec<crate::gravity::FallEv>,
    /// Seeds of the entities' own random sources (Entity.random; vanilla seeds them from the clock).
    pub entity_seed: i64,
    /// The item entities' and experience orbs' counter (ItemEntity / ExperienceOrb Entity.random; the DT runner's third counter, seed + 3000).
    pub item_seed: i64,
    /// TNT lit this step (TntBlock.explode from fire or a redstone signal): the server primes it (serve/mob/boom.rs).
    pub tnt_lit: Vec<P>,
    /// The chunks of this tick's random-tick phase, shuffled, and whether the next one has had its spawning step (level.rs).
    pub queue: std::collections::VecDeque<(i32, i32)>, pub spawned: bool, pub spawning: bool,
    /// The level's weather (weather.rs, unit U9).
    pub wx: crate::weather::Weather,
    /// Bells rung by redstone this step, for the server's BellBlockEntity.onHit (serve/mob/bell.rs).
    pub bells: Vec<P>,
    /// A non-spectator position that counts as a player for the chunk loop (the differential test's phantom, serve/dt.rs).
    pub phantom: Option<[f64; 3]>,
    /// Unit unload: the level's chunk ticket levels (tickets.rs).
    pub tickets: crate::tickets::Tickets,
    /// A player's dig pops its drops into the world (Block.popResource) instead of the pack (the test worlds' auto-pickup mod); the
    /// differential test's vanilla server has no such mod.
    pub pop_drops: bool,
    /// Unit E3: the players' chunk box (min x, min z, max x, max z) of this chunk loop, set by `chunks_begin`: a chunk more than 8 chunks
    /// outside it has no player close enough, without the per-player test.
    near_box: Option<[i32; 4]>,
    /// The chunk of each of `players` as `chunks_begin` saw them (unit E5: close_enough without two floors per player and chunk).
    near_cs: Vec<(i32, i32)>,
}
impl Default for Rt {
    fn default() -> Rt {
        Rt { on: false, random: JRandom::new(0x2545F491), rand_value: JRandom::new(0x9E3779B9).next_int(), speed: 3, fire_tick: true, difficulty: 2, day: 6000, entity_drops: true,
            players: vec![], sections: Default::default(), fluid: vec![], built: false, light: Default::default(), poi: Default::default(), falling: vec![], fev: vec![], entity_seed: 0x5851F42D, item_seed: 0x1D3A_17E5, tnt_lit: vec![], queue: Default::default(), spawned: false, spawning: false, wx: Default::default(), bells: vec![], phantom: None, tickets: Default::default(), pop_drops: false, near_box: None, near_cs: vec![] }
    }
}
impl Rt {
    /// A new item entity's or experience orb's own random (Entity.random): the next value of the item counter (an LCG, as the DT mod's).
    pub fn item_rng(&mut self) -> JRandom { self.item_seed = self.item_seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); JRandom::new(self.item_seed) }
}

fn ticks_randomly(s: &Sim, id: u16) -> bool { s.d.fact(id).random || s.d.block(id).name == "lava" }
/// FluidState.isEmpty is false: a liquid, a waterlogged block, kelp, seagrass, a bubble column.
fn holds_fluid(s: &Sim, id: u16) -> bool {
    matches!(s.d.block(id).name.as_str(), "water" | "lava" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column") || crate::redstone::pr(&s.d, id, "waterlogged") == "true"
}
fn sec_key(p: P) -> Option<(i32, i32, i32)> { let i = (p[1] - MINY) >> 4; if (0..SECS as i32).contains(&i) { Some((p[0] >> 4, i, p[2] >> 4)) } else { None } }

/// Builds the section index from the tile's palettes (LevelChunkSection.recalcBlockCounts: only randomly ticking fluids, i.e. lava, count
/// as ticking fluids), then the edits made so far (setBlockState: every non-empty fluid counts, see `adjust`).
fn build(s: &mut Sim) {
    let fl: Vec<bool> = (0..s.d.blocks.len()).map(|i| holds_fluid(s, i as u16)).collect();
    s.rt.fluid = fl;
    let mut m: crate::wg::fx::FxMap<(i32, i32, i32), (u32, u32, i32)> = Default::default();
    let t = s.tile.clone();
    for (cx, cz) in t.loaded() { if let Some(c) = t.chunk(cx, cz) { chunk_counts(s, c, cx, cz, &mut m); } }
    let edits: Vec<((i32, i32, i32), u16)> = s.edits.iter().map(|(k, v)| (*k, *v)).collect();
    for ((x, y, z), new) in edits {
        let Some(old) = t.get(x, y, z) else { continue };
        let Some(k) = sec_key([x, y, z]) else { continue };
        let e = m.entry(k).or_default();
        adjust(s, e, old, new);
    }
    s.rt.sections = m; s.rt.built = true;
}
/// LevelChunkSection.recalcBlockCounts of one chunk's sections into the index.
fn chunk_counts(s: &Sim, c: &crate::tile::Chunk, cx: i32, cz: i32, m: &mut crate::wg::fx::FxMap<(i32, i32, i32), (u32, u32, i32)>) {
    for (i, sec) in c.secs.iter().enumerate() {
        let mut cnt = (0u32, 0u32, 0i32);
        let mut add = |id: u16, n: u32| { if ticks_randomly(s, id) { cnt.0 += n; } if s.d.fact(id).light > 0 { cnt.1 += n; } if s.d.block(id).name == "lava" { cnt.2 += n as i32; } };
        match sec {
            crate::tile::Section::Uniform(b) => add(*b, 4096),
            crate::tile::Section::Pal(pal, idx) => { let mut n = vec![0u32; pal.len()]; for &k in idx { n[k as usize] += 1; } for (k, &b) in pal.iter().enumerate() { if n[k] > 0 { add(b, n[k]); } } }
            crate::tile::Section::Raw(v) => for &b in v { add(b, 1) },
        }
        if cnt != (0, 0, 0) { m.insert((cx, i as i32, cz), cnt); }
    }
}
/// Unit W10: a chunk that came into the level after the index was built (read or generated): its sections' counts (LevelChunk's
/// sections recalcBlockCounts on load); the cells set in it since count through `changed` as before.
pub fn add_chunk(s: &mut Sim, cx: i32, cz: i32) {
    if !s.rt.built { return; }
    let t = s.tile.clone();
    let Some(c) = t.chunk(cx, cz) else { return };
    let mut m = std::mem::take(&mut s.rt.sections);
    for i in 0..SECS as i32 { m.remove(&(cx, i, cz)); }
    chunk_counts(s, c, cx, cz, &mut m);
    s.rt.sections = m;
}
/// Unit W10: a chunk that left the level: its sections leave the index.
pub fn remove_chunk(s: &mut Sim, cx: i32, cz: i32) { for i in 0..SECS as i32 { s.rt.sections.remove(&(cx, i, cz)); } }
/// LevelChunkSection.setBlockState's counters. Vanilla counts every non-empty fluid into tickingFluidCount here (recalcBlockCounts only the
/// randomly ticking ones), so a section a fluid was set in ticks randomly (and one whose water was replaced can go negative, as Java's short).
fn adjust(s: &Sim, e: &mut (u32, u32, i32), old: u16, new: u16) {
    if ticks_randomly(s, old) { e.0 = e.0.saturating_sub(1); } if ticks_randomly(s, new) { e.0 += 1; }
    if s.d.fact(old).light > 0 { e.1 = e.1.saturating_sub(1); } if s.d.fact(new).light > 0 { e.1 += 1; }
    let f = |id: u16| s.rt.fluid.get(id as usize).copied().unwrap_or(false);
    if f(old) { e.2 -= 1; } if f(new) { e.2 += 1; }
}
/// LevelChunkSection.setBlockState's counters and the column's heightmap, after Sim::set wrote `new` over `old` at p.
pub fn changed(s: &mut Sim, p: P, old: u16, new: u16) {
    if old == new { return; }
    crate::light::on_set(s, p, old, new);
    if !s.rt.built || s.tile.get(p[0], p[1], p[2]).is_none() { return; }
    let Some(k) = sec_key(p) else { return };
    let mut e = s.rt.sections.get(&k).copied().unwrap_or_default();
    adjust(s, &mut e, old, new);
    s.rt.sections.insert(k, e);
}

// ---- light ----
/// The sky light at p (LightLayer.SKY): SkyLightSectionStorage.getLightValue of the light engine (light.rs), as the level reads it during a
/// tick (the values of the last run).
pub fn sky_light(s: &mut Sim, p: P) -> i32 {
    if !s.rt.light.built { crate::light::build(s); }
    s.rt.light.sky_value(p)
}
/// The block light at p (LightLayer.BLOCK): BlockLightSectionStorage.getLightValue.
pub fn block_light(s: &mut Sim, p: P) -> i32 {
    if !s.rt.light.built { crate::light::build(s); }
    s.rt.light.block_value(p)
}
/// Level.updateSkyBrightness without rain or thunder: (1 - (0.5 + 2 clamp(cos(timeOfDay * 2pi), -0.25, 0.25))) * 11.
pub fn sky_darken(day: i64) -> i32 {
    let d = jrand::frac(day as f64 / 24000.0 - 0.25);                         // DimensionType.timeOfDay
    let e = 0.5 - (d * std::f64::consts::PI).cos() / 2.0;
    let tod = ((d * 2.0 + e) / 3.0) as f32;
    let f = 0.5 + 2.0 * (jrand::mth_cos(tod * (std::f32::consts::PI * 2.0)) as f64).clamp(-0.25, 0.25);
    ((1.0 - f) * 11.0) as i32
}
/// LevelLightEngine.getRawBrightness(pos, darken): max(sky - darken, block).
pub fn raw_brightness(s: &mut Sim, p: P, darken: i32) -> i32 {
    let sky = sky_light(s, p) - darken;
    if sky >= 15 { return sky; }
    sky.max(block_light(s, p))
}
/// LevelReader.getMaxLocalRawBrightness(pos): with the level's sky darkening.
pub fn local_brightness(s: &mut Sim, p: P) -> i32 { let d = crate::weather::sky_darken(s.rt.day, &s.rt.wx); raw_brightness(s, p, d) }

// ---- the random-tick phase ----
/// Level.getBlockRandomPos(x, y, z, mask).
pub fn block_random_pos(rt: &mut Rt, x: i32, y: i32, z: i32, mask: i32) -> P {
    rt.rand_value = rt.rand_value.wrapping_mul(3).wrapping_add(1013904223);
    let m = rt.rand_value >> 2;
    let p = [x + (m & 15), y + (m >> 16 & mask), z + (m >> 8 & 15)];
    if rt.random.traced() { jrand::trace_line(format!("P {} {} {}", p[0], p[1], p[2])); }
    p
}
/// ChunkMap.anyPlayerCloseEnoughForSpawning: a player within chunk distance 8 (DistanceManager.hasPlayersNearby) and less than 128 blocks
/// (squared 16384) from the chunk's centre.
fn close_enough(rt: &Rt, cx: i32, cz: i32) -> bool {
    if let Some(b) = rt.near_box { if cx < b[0] - 8 || cz < b[1] - 8 || cx > b[2] + 8 || cz > b[3] + 8 { return false; } }
    let near = |q: &[f64; 3], (px, pz): (i32, i32)| {
        let (dx, dz) = ((cx * 16 + 8) as f64 - q[0], (cz * 16 + 8) as f64 - q[2]);
        (cx - px).abs().max((cz - pz).abs()) <= 8 && dx * dx + dz * dz < 16384.0
    };
    if rt.near_cs.len() == rt.players.len() { return rt.players.iter().zip(&rt.near_cs).any(|(q, &c)| near(q, c)); }
    rt.players.iter().any(|q| near(q, ((q[0].floor() as i32) >> 4, (q[2].floor() as i32) >> 4)))
}
/// ServerChunkCache.tickChunks' test of a listed chunk: ServerLevel.isNaturalSpawningAllowed (its entity sections TICKING; unit unload)
/// and anyPlayerCloseEnoughForSpawning.
fn allowed(rt: &Rt, cx: i32, cz: i32) -> bool { rt.tickets.entity_listed((cx, cz)) && close_enough(rt, cx, cz) }
/// ServerChunkCache.tickChunks' chunk loop: the loaded chunks shuffled with Level.random, ServerLevel.tickChunk for each one near a player.
pub fn tick_chunks(s: &mut Sim) {
    chunks_begin(s);
    let speed = s.rt.speed;
    while let Some((cx, cz)) = s.rt.queue.pop_front() { if allowed(&s.rt, cx, cz) && s.rt.tickets.block_range((cx, cz)) { tick_chunk(s, cx, cz, speed); } }
}
/// The chunk list of ServerChunkCache.tickChunks, shuffled with Level.random, into `queue`.
pub fn chunks_begin(s: &mut Sim) {
    if !s.rt.built { build(s); }
    let t = s.tile.clone();
    let mut list: Vec<(i32, i32)> = t.loaded();                              // unit W10: the window's chunks, then the extra ones by load
    // unit unload: only the BLOCK_TICKING chunks (ChunkHolder.getTickingChunk) are in the list vanilla shuffles
    if s.rt.tickets.on { let tk = &s.rt.tickets; list.retain(|&c| tk.listed(c)); }
    jrand::shuffle(&mut list, &mut s.rt.random);
    s.rt.near_cs = s.rt.players.iter().map(|q| ((q[0].floor() as i32) >> 4, (q[2].floor() as i32) >> 4)).collect();
    s.rt.near_box = s.rt.near_cs.iter().copied()
        .fold(None, |b: Option<[i32; 4]>, (x, z)| Some(b.map_or([x, z, x, z], |b| [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)])));
    s.rt.queue = list.into(); s.rt.spawned = false; s.rt.wx.thunder_rolled = false;
}
/// The next chunk of the loop that a player is close enough to (anyPlayerCloseEnoughForSpawning), its spawning step first when
/// `spawning`: Some((cx, cz, true)) asks the server to spawn there, Some((cx, cz, false)) ran its random ticks; None at the end.
pub fn chunks_next(s: &mut Sim) -> Option<(i32, i32, bool)> {
    loop {
        let &(cx, cz) = s.rt.queue.front()?;
        if !allowed(&s.rt, cx, cz) { s.rt.queue.pop_front(); continue; }
        if s.rt.spawning && !s.rt.spawned { s.rt.spawned = true; return Some((cx, cz, true)); }
        // unit unload: tickChunk only where ServerLevel.shouldTickBlocksAt (the ticking tracker's BLOCK_TICKING)
        if !s.rt.tickets.block_range((cx, cz)) { s.rt.queue.pop_front(); s.rt.spawned = false; continue; }
        // tickChunk's thunder: a strike goes to the server (level.rs Step::Thunder) before the rest of the chunk's tick (weather.rs)
        if !s.rt.wx.thunder_rolled { s.rt.wx.thunder_rolled = true; if let Some(p) = crate::weather::thunder_roll(s, cx, cz) { s.rt.wx.strike = Some(p); return Some((cx, cz, false)); } }
        s.rt.queue.pop_front(); s.rt.spawned = false; s.rt.wx.thunder_rolled = false;
        let speed = s.rt.speed;
        tick_chunk_rest(s, cx, cz, speed);
        return Some((cx, cz, false));
    }
}
/// ServerLevel.tickChunk(chunk, randomTickSpeed).
pub fn tick_chunk(s: &mut Sim, cx: i32, cz: i32, speed: i32) {
    let _ = crate::weather::thunder_roll(s, cx, cz);                           // thunder: without a server the strike is dropped
    tick_chunk_rest(s, cx, cz, speed);
}
/// ServerLevel.tickChunk after the thunder step: ice and snow, then the random ticks.
pub fn tick_chunk_rest(s: &mut Sim, cx: i32, cz: i32, speed: i32) {
    let (j, k) = (cx * 16, cz * 16);
    for _ in 0..speed {                                                        // iceandsnow
        if s.rt.random.next_int_b(48) == 0 { let p = block_random_pos(&mut s.rt, j, 0, k, 15); tick_precipitation(s, p); }
    }
    if speed <= 0 { return; }
    for m in 0..SECS as i32 {                                                  // tickBlocks
        if s.rt.sections.get(&(cx, m, cz)).map_or(true, |e| e.0 == 0 && e.2 <= 0) { continue; }   // LevelChunkSection.isRandomlyTicking
        let o = MINY + 16 * m;
        for _ in 0..speed {
            let p = block_random_pos(&mut s.rt, j, o, k, 15);
            let Some(st) = s.blk(p[0], p[1], p[2]) else { continue };
            if s.d.fact(st).random { random_tick(s, p, st); }
            if s.d.block(st).name == "lava" { crate::fire::lava_random_tick(s, p); }      // FluidState.randomTick (LavaFluid)
        }
    }
}
/// ServerLevel.tickPrecipitation (weather.rs).
fn tick_precipitation(s: &mut Sim, p: P) { crate::weather::tick_precipitation(s, p); }

// ---- dispatch of the block hooks (called from redstone.rs's Level machinery when `rt.on`) ----
/// Block.randomTick of the state at p.
pub fn random_tick(s: &mut Sim, p: P, st: u16) {
    let n = s.d.block(st).name.clone();
    match n.as_str() {
        "lava" => crate::fire::lava_random_tick(s, p),                             // LiquidBlock.randomTick -> LavaFluid.randomTick
        "turtle_egg" => crate::serve::mob::hatch::turtle_egg_random_tick(s, p, st),   // TurtleEggBlock (serve/mob/hatch.rs)
        "frosted_ice" => crate::serve::mob::mech::frosted_random_tick(s, p, st),      // IceBlock.randomTick (serve/mob/mech.rs)
        "pointed_dripstone" => crate::dripstone::random_tick(s, p, st),               // PointedDripstoneBlock.randomTick (dripstone.rs, unit DT9)
        _ => crate::plants::random_tick(s, p, st, &n),
    }
}
/// Block.tick of a scheduled tick; false when no block of this unit owns it.
pub fn tick(s: &mut Sim, p: P, st: u16) -> bool {
    let n = s.d.block(st).name.clone();
    if n == "fire" { crate::fire::tick(s, p, st); return true; }
    // FrogspawnBlock.tick, SnifferEggBlock.tick (serve/mob/hatch.rs)
    if n == "frogspawn" { crate::serve::mob::hatch::frogspawn_tick(s, p, st); return true; }
    if n == "sniffer_egg" { crate::serve::mob::hatch::sniffer_egg_tick(s, p, st); return true; }
    // FrostedIceBlock.tick (serve/mob/mech.rs)
    if n == "frosted_ice" { crate::serve::mob::mech::frosted_tick(s, p, st); return true; }
    // SculkCatalystBlock.tick: the bloom ends (serve/mob/sculk.rs)
    if n == "sculk_catalyst" { crate::serve::mob::sculk::catalyst_tick(s, p, st); return true; }
    if crate::gravity::is_fallable(&n) { crate::gravity::tick(s, p, st, &n); return true; }
    if n == "pointed_dripstone" { crate::dripstone::tick(s, p, st); return true; }  // dripstone.rs (unit DT9)
    crate::plants::tick(s, p, st, &n)
}
/// BlockBehaviour.updateShape of the state at p for its neighbour in `dir` (now nst); None when no block of this unit owns it.
pub fn update_shape(s: &mut Sim, p: P, st: u16, dir: usize, nst: u16) -> Option<u16> {
    let n = s.d.block(st).name.clone();
    match n.as_str() {
        "fire" | "soul_fire" => Some(crate::fire::update_shape(s, p, st, &n)),
        "frogspawn" => Some(if crate::serve::mob::hatch::frogspawn_survives(s, p) { st } else { s.d.air }),
        _ if crate::gravity::is_fallable(&n) => Some(crate::gravity::update_shape(s, p, st, &n)),
        _ => crate::plants::update_shape(s, p, st, &n, dir, nst),
    }
}
/// Block.onPlace of the new state at p (old was there before).
pub fn on_place(s: &mut Sim, p: P, st: u16, old: u16) {
    let n = s.d.block(st).name.clone();
    // TntBlock.onPlace: a new TNT block with a redstone signal next to it is lit (explode) and removed
    if n == "tnt" { if s.d.block(old).name != "tnt" && crate::redstone::neighbor_signal(s, p) { s.rt.tnt_lit.push(p); crate::redstone::remove(s, p); } return; }
    if n == "fire" || n == "soul_fire" { crate::fire::on_place(s, p, st, old, &n); return; }
    // CarvedPumpkinBlock.onPlace (jack o'lanterns too): a new block of its kind tries to make a golem (serve/mob/golem.rs)
    if n == "carved_pumpkin" || n == "jack_o_lantern" { if s.d.block(old).name != n { crate::serve::mob::golem::try_spawn_golem(s, p); } return; }
    if crate::gravity::is_fallable(&n) { crate::gravity::on_place(s, p, &n); return; }
    // FrostedIceBlock.onPlace (serve/mob/mech.rs)
    if n == "frosted_ice" { crate::serve::mob::mech::frosted_on_place(s, p, st); return; }
    // the hatching blocks' onPlace (serve/mob/hatch.rs)
    match n.as_str() { "turtle_egg" => return crate::serve::mob::hatch::turtle_egg_on_place(s, p, st), "frogspawn" => return crate::serve::mob::hatch::frogspawn_on_place(s, p, st), "sniffer_egg" => return crate::serve::mob::hatch::sniffer_egg_on_place(s, p, st), _ => {} }
    crate::plants::on_place(s, p, st, &n);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::data::Data;
    use crate::tile::{Chunk, Section, Tile};
    use std::rc::Rc;

    /// A flat 1.21.1 world of 3 x 3 chunks (stone below y = 64, air above) with the level rules on and one player at the centre.
    pub(crate) fn world() -> (Sim, i32) {
        let d = Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).expect("tables"));
        let (stone, air) = (d.bid("stone"), d.air);
        let chunks = (0..9).map(|_| Some(Chunk { secs: (0..SECS).map(|i| Section::Uniform(if i < 8 { stone } else { air })).collect() })).collect();
        let tile = Rc::new(Tile { extra: Default::default(), name: "flat".into(), site: [24, 64, 24], cx0: 0, cz0: 0, w: 3, h: 3, chunks });
        let mut s = Sim::new(d, tile, 7);
        s.fluids = true; s.redstone = true; s.rt.on = true; s.hostile_scale = 0.0;
        s.rt.players = vec![[24.5, 64.0, 24.5]];
        (s, 24)
    }
    pub(crate) fn adv(s: &mut Sim, n: i64) { let mut ev = vec![]; s.advance(n, &mut ev); }

    /// The expected Level state after one tick_chunks over the 9 chunks of `world()`, with `ticking` randomly ticking sections and blocks
    /// that draw nothing: the shuffle (8 draws), per chunk 3 x nextInt(48) (a hit draws a precipitation position), 3 positions per section.
    fn expect(r: &mut JRandom, v: &mut i32, ticking: usize) {
        let mut rt = Rt::default(); rt.rand_value = *v;
        let mut list: Vec<i32> = (0..9).collect();
        jrand::shuffle(&mut list, r);
        for _ in 0..9 { for _ in 0..3 { if r.next_int_b(48) == 0 { block_random_pos(&mut rt, 0, 0, 0, 15); } } }
        for _ in 0..3 * ticking { block_random_pos(&mut rt, 0, 0, 0, 15); }
        *v = rt.rand_value;
    }
    /// getBlockRandomPos: randValue = randValue * 3 + 1013904223, m = randValue >> 2, (m & 15, m >> 16 & 15, m >> 8 & 15); one per
    /// position, three per randomly ticking section and tick at randomTickSpeed 3, none for a section with nothing that ticks randomly.
    #[test]
    fn random_tick_positions_per_section() {
        let mut rt = Rt::default();
        rt.rand_value = 7;
        let v = 7i32.wrapping_mul(3).wrapping_add(1013904223);
        let m = v >> 2;
        assert_eq!(block_random_pos(&mut rt, 16, 64, 32, 15), [16 + (m & 15), 64 + (m >> 16 & 15), 32 + (m >> 8 & 15)]);
        let (mut s, c) = world();
        let (mut r, mut v) = (s.rt.random.clone(), s.rt.rand_value);
        tick_chunks(&mut s);
        expect(&mut r, &mut v, 0);
        assert_eq!((s.rt.rand_value, s.rt.random.state()), (v, r.state()), "stone and air sections draw no positions");
        let farm = s.d.bid("farmland");
        s.set(c, 64, c, farm);                                                     // one randomly ticking block (farmland, dry: no draw)
        s.set(c + 16, 64, c, farm);
        tick_chunks(&mut s);
        expect(&mut r, &mut v, 2);
        assert_eq!((s.rt.rand_value, s.rt.random.state()), (v, r.state()));
        // no player near: the chunks are shuffled, nothing else
        s.rt.players.clear();
        tick_chunks(&mut s);
        let mut list: Vec<i32> = (0..9).collect(); jrand::shuffle(&mut list, &mut r);
        assert_eq!((s.rt.rand_value, s.rt.random.state()), (v, r.state()));
    }
    /// The sky is open above the top cell; under a roof light comes in sideways, losing one a cell; block light from a torch; changes show
    /// after the light engine's run (between ticks).
    #[test]
    fn light_levels() {
        let (mut s, c) = world();
        assert_eq!(sky_light(&mut s, [c, 64, c]), 15);
        let stone = s.d.bid("stone");
        for x in -3..=3 { for z in -3..=3 { s.set(c + x, 66, c + z, stone); } }
        assert_eq!(sky_light(&mut s, [c, 64, c]), 15, "read during the tick: the light of the last run");
        crate::light::run(&mut s);
        assert_eq!(sky_light(&mut s, [c, 64, c]), 11, "3 cells in from the open edge, then 1 down");
        assert_eq!(block_light(&mut s, [c, 64, c]), 0);
        let torch = s.d.bid("torch");
        s.set(c + 2, 64, c, torch);
        crate::light::run(&mut s);
        assert_eq!(block_light(&mut s, [c, 64, c]), 12);
        assert!(sky_darken(6000) == 0 && sky_darken(18000) == 11, "{} {}", sky_darken(6000), sky_darken(18000));
    }
}
