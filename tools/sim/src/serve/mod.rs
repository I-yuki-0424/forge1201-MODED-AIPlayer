//! `forgeaip-sim serve`: the game server of the packet front end (scripts/sim/front.js, docs/proposed/SIM-SERVER-v1.md). It owns every piece of
//! game state but the clock's pace: the block world (1.21.1 tables, from a server's region files or a recorded trace), block entities with Items,
//! the players (position and look as their clients report them, health, food, the 46 inventory slots, the carried stack, the open menu and its
//! state id, the respawn point, the game mode) and the game clock, which the front end steps one tick at a time. The front end is a packet
//! adapter: it turns each client packet into a request and delivers the packets of the answer.
//!
//! One JSON request per line on stdin; one JSON answer per line on stdout, in order, carrying the request's `id` (a request without an id is
//! answered only when the answer holds something: block changes or packets). Every answer may hold `changes` ([x, y, z, state] for every cell
//! that changed) and `out` ([player, packet name, params] in order; items as {id, n, ench, unb, dmg, box}).
//!   {"op":"chunk","cx","cz"}  {"op":"tick"}  {"op":"cmd","line"}  {"op":"tags","items":{..},"blocks":{..}}  {"op":"join","p"}  {"op":"leave","p"}
//!   {"op":"move","p","x","y","z","yaw","pitch","ground"}  {"op":"confirm","p","tp"}  {"op":"held","p","slot"}  {"op":"action","p","a"}
//!   {"op":"dig","p","status","x","y","z","face","seq"}  {"op":"use_on","p","hand","x","y","z","face","cx","cy","cz","seq"}  {"op":"use","p","hand","seq"}
//!   {"op":"click","p","win","state","slot","button","mode","changed":[[slot,item]],"carried"}  {"op":"close","p","win"}  {"op":"respawn","p"}
//!   {"op":"creative","p","slot","item"}  {"op":"block","x","y","z"}  {"op":"steer","p","sideways","forward","jump","sneak"}
//!   {"op":"move_vehicle","p","x","y","z","yaw","pitch"}  {"op":"paddle","p","left","right"}
//!
//! The world rules over time are on: fluids and item entities (fluid.rs) and redstone with pistons (redstone.rs); every cell they change goes
//! to the clients on the tick it changes. One tick runs in vanilla's order (level.rs, `Server::tick`): block ticks, fluid ticks, random
//! ticks (ticking.rs: fire, falling blocks and growth too; SIM_BLOCKS=0 turns them off), block events, entities (an item falling into a hopper: HopperBlock.entityInside, hopper.rs), one block-entity ticker
//! list (moving pistons, furnaces and hoppers in the order they were made; the other ticking block entities hold a place in it but do
//! nothing yet), then the players. Dispensers fire and containers tell their comparators inside the step that changes them.
//!
//! Files: mod.rs (the loop, players' lifecycle, health, the clock, the client's copy of the slots), world.rs (setblock, fill, clone, block tests,
//! the sky), commands.rs (the other commands and `execute`), dig.rs (digging), place.rs (using an item on a block: menus, toggles, beds,
//! placement, buckets, flint and steel, portals), items.rs (items with components, SNBT), players.rs (the player), containers.rs (menus and
//! clicks), craft.rs (crafting results, furnaces), hopper.rs (hoppers, HopperBlockEntity.addItem for droppers), entities.rs (item entities
//! and their packets, redstone's effects, Containers.dropContents, comparator readings),
//! falling.rs (the level's inputs for random ticks and fire, falling blocks' packets),
//! food.rs (FoodData, exhaustion, eating, the player's doTick), tracking.rs (players seeing each other, with their attributes and equipment),
//! moving.rs (handleMovePlayer: speed and collision checks, teleports and their confirmation, the connection tick, the floating kick).
mod burn;
mod commands;
pub mod selector;
pub mod spread;
mod join_spawn;
pub mod ops;
#[cfg(test)]
mod join_spawn_tests;
mod containers;
mod craft;
mod crafter;
mod item_use;
pub(crate) mod ctx;
mod dig;
mod dispense;
#[cfg(test)]
mod dt3_tests;
#[cfg(test)]
mod projh_tests;
pub mod effect;
mod entities;
mod falling;
mod food;
mod hopper;
mod items;
mod moving;
mod tracking;
pub mod chunk_send;
mod place;
mod place_h;
mod players;
mod sound;
#[cfg(test)]
mod sound_tests;
mod world;
pub mod mob;
pub mod loot; pub mod loot_fill; pub mod saved; pub mod structs;
pub mod loot_map;
pub mod dims; pub mod portal;
pub mod save; pub mod save_ents; pub mod save_more;
pub mod save_keys; pub mod save_brain; pub mod mth_tab;
pub mod wgen;
pub mod world_spawn;
pub mod dt;
pub mod hanging;
mod dt11;
mod dt13;
mod pmove;
mod dt7;
mod dt8;
pub mod dt9;
mod dt10;
#[cfg(test)]
mod wgen_tests;
#[cfg(test)] mod save_tests;
#[cfg(test)] mod save_p03_tests;
#[cfg(test)] mod fid_tests;
#[cfg(test)] mod mfin_tests;
#[cfg(test)] mod dims_tests;
#[cfg(test)] mod dtr_tests;
#[cfg(test)] mod nextfix_tests;
#[cfg(test)] mod e3_bench;
#[cfg(test)] mod dtb_tests;
#[cfg(test)] mod dt9_tests;
pub use dig::break_progress;
pub use place::placement;
use crate::anvil::{chunk_sections, Region};
use crate::data::{Data, Kind};
use crate::json::{self, J};
use crate::sim::Sim;
use crate::tile::{Chunk, Tile, HEIGHT, MINY};
use containers::container_of;
use items::{Item, Slot};
use players::Player;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::rc::Rc;

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(A[(n >> 18) as usize & 63] as char); s.push(A[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' }); s.push(if c.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    s
}

/// The world: the chunks of the region files within `r` chunks of (cx, cz), as a tile of block states.
pub fn load_regions(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<Tile, String> { load_regions_all(dir, d, cx, cz, r).map(|x| x.0) }
/// The tile and the biomes of its chunks (anvil.rs chunk_biomes), read in one pass.
pub fn load_regions_biomes(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<(Tile, mob::spawn::Biomes), String> { load_regions_all(dir, d, cx, cz, r).map(|x| (x.0, x.1)) }
/// `load_regions` with the saved light of the chunks that have it (light.rs: ChunkSerializer.read's SkyLight / BlockLight when isLightOn).
pub fn load_regions_lit(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<(Tile, crate::light::Disk), String> { load_regions_all(dir, d, cx, cz, r).map(|x| (x.0, x.2)) }
/// The tile, its chunks' biomes and their saved light, read in one pass.
pub fn load_regions_all(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<(Tile, mob::spawn::Biomes, crate::light::Disk), String> { load_regions_full(dir, d, cx, cz, r).map(|x| (x.0, x.1, x.2)) }
/// `load_regions_all` with the chunks' structure starts and references (structs.rs).
pub fn load_regions_full(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<(Tile, mob::spawn::Biomes, crate::light::Disk, structs::Structs), String> {
    let mut structs = structs::Structs::default();
    let mut biomes = mob::spawn::Biomes::default();
    let mut lights = crate::light::Disk::new();
    let (w, h) = (2 * r + 1, 2 * r + 1);
    let mut chunks: Vec<Option<Chunk>> = (0..w * h).map(|_| None).collect();
    let mut regs: HashMap<(i32, i32), Option<Region>> = HashMap::new();
    let mut unknown = HashMap::new();
    for z in 0..h { for x in 0..w {
        let (ccx, ccz) = (cx - r + x, cz - r + z);
        let (rx, rz) = (ccx.div_euclid(32), ccz.div_euclid(32));
        let reg = regs.entry((rx, rz)).or_insert_with(|| Region::open(&format!("{}/r.{}.{}.mca", dir, rx, rz)).ok());
        if let Some(reg) = reg.as_mut() {
            let (lx, lz) = (ccx.rem_euclid(32) as usize, ccz.rem_euclid(32) as usize);
            if !reg.has(lx, lz) { continue; }
            if let Ok(Some(root)) = reg.chunk_nbt(lx, lz) {
                chunks[(z * w + x) as usize] = chunk_sections(&root, d, &mut unknown);
                if let Some(b) = crate::anvil::chunk_biomes(&root, &mut biomes.names) { biomes.map.insert((ccx, ccz), b); }
                structs.read(&root, ccx, ccz);
                if chunks[(z * w + x) as usize].is_some() { if let Some(l) = crate::light::chunk_light(&root, false) { lights.insert((ccx, ccz), l); } }
            }
        }
    } }
    Ok((Tile { extra: Default::default(), name: dir.to_string(), site: [cx * 16 + 8, 64, cz * 16 + 8], cx0: cx - r, cz0: cz - r, w, h, chunks }, biomes, lights, structs))
}

pub const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

pub struct Server {
    pub d: Rc<Data>, pub s: Sim,
    pub players: Vec<Player>, next_eid: i32,
    /// Block entities' Items per cell (chests, barrels, shulker boxes, hoppers, dispensers, droppers, furnaces).
    pub bes: HashMap<[i32; 3], Vec<Slot>>,
    /// Packets to deliver: [player, name, params].
    out: Vec<J>,
    /// Day time (ClientboundSetTimePacket.dayTime); the game time is `s.tick`.
    pub day: i64, pub daylight: bool,
    pub spawn: [f64; 3], pub difficulty: usize, pub seed: String,
    pub rules: crate::wg::fx::FxMap<String, String>,
    /// Item and block tags (minecraft:logs -> names) from the front end's capture of the server's `tags` packet.
    pub item_tags: HashMap<String, Vec<String>>, pub block_tags: HashMap<String, Vec<String>>,
    pub objectives: HashMap<String, String>, pub scores: HashMap<(String, String), i64>, pub entity_tags: HashSet<(String, String)>,
    pub forced: HashSet<(i32, i32)>,
    /// The stack (with its components) of each item entity of fluid.rs, and the position and motion its clients were last sent.
    pub ent_items: HashMap<u32, Item>, sent_ents: HashMap<u32, ([f64; 3], [f64; 3])>,
    /// The position and motion each falling block's clients were last sent (falling.rs).
    sent_falling: HashMap<u32, ([f64; 3], [f64; 3])>,
    /// The comparator reading of every non-empty container (redstone.rs reads it through `Rs.container_signal`); `be_dirty`: Items changed.
    signals: Rc<RefCell<HashMap<[i32; 3], i32>>>, be_dirty: bool,
    /// Furnaces at work; hoppers' cooldown and tickedGameTime (HopperBlockEntity).
    furn: HashMap<[i32; 3], craft::Furn>, hop: HashMap<[i32; 3], hopper::Hop>,
    /// Saved keys with no other home (save_keys.rs: furnaces' recipesUsed).
    pub keys: save_keys::Keys,
    pub rng: u64,
    /// `tick freeze`: the level stops (no world clocks, no game time), the players keep ticking (TickRateManager).
    pub frozen: bool,
    /// The server's tick count (MinecraftServer.tickCount): runs on while frozen; ServerPlayerGameMode counts digs on it.
    pub now: i64,
    /// The server property allow-flight (the test profile sets it: a player hovering is not kicked; SIM_ALLOW_FLIGHT=0 gives vanilla's default).
    pub allow_flight: bool,
    /// The mobs, arrows and primed TNT (mob/: Entity, LivingEntity, Mob, the goals, pathfinding, NaturalSpawner, Explosion).
    pub ents: mob::Ents,
    /// The saved world's random sequences and structures (saved.rs).
    pub saved: saved::Saved,
    /// Each player's entity section and entry stamp (EntitySectionStorage order of getEntities); the last position and motion sent of
    /// each arrow and primed TNT.
    pub player_sections: crate::wg::fx::FxMap<i32, ((i32, i32, i32), u64, [f64; 3], usize)>, pub obj_sent: HashMap<i32, ([f64; 3], [f64; 3], i64)>,
    /// The other levels and the players' travel (dims.rs, unit U16).
    pub dims: dims::Dims,
    /// Saving (save.rs, unit SV): off unless a save directory is set.
    pub save: save::SaveCfg,
    /// World generation of the level's missing chunks (wgen.rs, unit W6): None = never generates.
    pub wgen: Option<Box<wgen::Gen>>,
    /// Unit W10: the level following its players beyond its window (wgen_w10.rs).
    pub w10: wgen::w10::Follow,
    /// CrafterBlockEntity's ticks and disabled slots per cell (crafter.rs, unit DT2).
    pub crafters: HashMap<[i32; 3], crafter::Crafter>,
    /// Brewing stands, campfires, jukeboxes, lecterns (dt9.rs, unit DT9).
    pub dt9: dt9::Store,
    /// A served world scatters joins and respawns around the spawn (join_spawn.rs, unit spawn): each name's spawns so far; None = off.
    pub scatter: Option<HashMap<String, u32>>,
    /// The operators (ops.rs, unit h-op).
    pub ops: ops::Ops,
}

impl Server {
    pub fn new(d: Rc<Data>, mut s: Sim) -> Server {
        // the world rules over time (the RL `run` mode leaves both off)
        // the world rules over time (SIM_FLUIDS=0 / SIM_REDSTONE=0 switch one off, to find which rule a divergence comes from)
        s.fluids = std::env::var("SIM_FLUIDS").map_or(true, |v| v != "0"); s.redstone = std::env::var("SIM_REDSTONE").map_or(true, |v| v != "0");
        s.rt.on = std::env::var("SIM_BLOCKS").map_or(true, |v| v != "0");          // random ticks, fire, falling blocks, growth (ticking.rs)
        crate::poi::build(&mut s);                                                  // the level's points of interest (poi.rs)
        let signals: Rc<RefCell<HashMap<[i32; 3], i32>>> = Rc::default();
        let read = signals.clone();
        s.rs.container_signal = Some(Box::new(move |p| read.borrow().get(&p).copied().unwrap_or(0)));
        let rules = [("keepInventory", "false"), ("doDaylightCycle", "true"), ("doMobSpawning", "true"), ("naturalRegeneration", "true"), ("sendCommandFeedback", "true"), ("logAdminCommands", "true"),
            ("doTileDrops", "true"), ("doWeatherCycle", "true"), ("fallDamage", "true"), ("spawnRadius", "10"), ("randomTickSpeed", "3"), ("doImmediateRespawn", "false"), ("commandBlockOutput", "true"), ("mobGriefing", "true"), ("doFireTick", "true"), ("announceAdvancements", "true"),
            ("universalAnger", "false"), ("forgiveDeadPlayers", "true"), ("snowAccumulationHeight", "1"), ("doTraderSpawning", "true")]
            .iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let d2 = d.clone();
        Server { d, s, players: vec![], next_eid: 100, bes: HashMap::new(), out: vec![], day: 6000, daylight: true, spawn: [8.0, f64::NAN, 8.0], difficulty: 2, seed: "0".into(), rules,
            item_tags: HashMap::new(), block_tags: HashMap::new(), objectives: HashMap::new(), scores: HashMap::new(), entity_tags: HashSet::new(), forced: HashSet::new(),
            ent_items: HashMap::new(), sent_ents: HashMap::new(), sent_falling: HashMap::new(), signals, be_dirty: false, furn: HashMap::new(), hop: HashMap::new(), keys: Default::default(), rng: 0x9E3779B97F4A7C15, frozen: false, now: 0,
            allow_flight: std::env::var("SIM_ALLOW_FLIGHT").map_or(true, |v| v != "0"), ents: mob::Ents::new(&d2), saved: Default::default(), player_sections: Default::default(), obj_sent: HashMap::new(), dims: Default::default(), save: Default::default(), wgen: None, w10: Default::default(), crafters: HashMap::new(), scatter: None, dt9: Default::default(), ops: ops::Ops::from_env() }
    }
    pub fn changes(&mut self) -> J {
        let j = self.s.journal.take().unwrap_or_default();
        self.s.journal = Some(vec![]);
        let mut seen: Vec<([i32; 3], u16)> = vec![];
        let mut ix: HashMap<[i32; 3], usize> = HashMap::new();
        for ((x, y, z), old) in j { if !ix.contains_key(&[x, y, z]) { ix.insert([x, y, z], seen.len()); seen.push(([x, y, z], old)); } }
        J::Arr(seen.into_iter().filter_map(|(p, old)| { let now = self.s.blk(p[0], p[1], p[2]).unwrap_or(0); if now != old { Some(J::nums(&[p[0] as f64, p[1] as f64, p[2] as f64, now as f64])) } else { None } }).collect())
    }
    pub fn solid(&self, x: i32, y: i32, z: i32) -> bool { self.s.kind(x, y, z) == Kind::Solid }
    pub fn name_at(&self, c: [i32; 3]) -> String { self.s.name(c[0], c[1], c[2]).to_string() }
    pub fn rand(&mut self) -> u64 { self.rng ^= self.rng << 13; self.rng ^= self.rng >> 7; self.rng ^= self.rng << 17; self.rng }
    pub fn send(&mut self, pi: usize, name: &str, p: J) { if let Some(pl) = self.players.get(pi) { self.out.push(J::Arr(vec![J::st(&pl.name), J::st(name), p])); } }
    pub fn pidx(&self, name: &str) -> Option<usize> { self.players.iter().position(|p| p.name == name) }
    /// A system message (ClientboundSystemChatPacket), as a translation key (what the bot code matches) with its English text.
    pub fn say(&mut self, pi: usize, key: &str, text: &str, overlay: bool) { self.send(pi, "system_chat", J::o(vec![("translate", J::st(key)), ("text", J::st(text)), ("isActionBar", J::Bool(overlay))])); }

    // ---- block entities ----
    /// The Items of the container block at `c`, made empty when the block has none yet; None when the block keeps no Items.
    pub fn be(&mut self, c: [i32; 3]) -> Option<&mut Vec<Slot>> {
        if self.wgen.is_some() { self.unpack_loot(c); }   // RandomizableContainerBlockEntity.getItem / setItem: a generated container's loot (unit W9)
        let (_, n) = container_of(&self.name_at(c))?;
        self.be_dirty = true;
        if !self.bes.contains_key(&c) { crate::redstone::register_ticker(&mut self.s, c); }
        let v = self.bes.entry(c).or_insert_with(|| vec![None; n]);
        if v.len() != n { *v = vec![None; n]; }
        Some(v)
    }
    /// Clearable.tryClear / removeBlockEntity: the block at `c` is replaced.
    pub fn drop_be(&mut self, c: [i32; 3]) -> Vec<Slot> { if self.wgen.is_some() { self.unpack_loot(c); } self.dt9_clear(c); self.be_dirty = true; self.crafters.remove(&c); self.furn.remove(&c); self.hop.remove(&c); self.keys.rec_used.remove(&c); self.bes.remove(&c).unwrap_or_default() }

    // ---- the clock ----
    /// One game tick (MinecraftServer.tickServer -> tickChildren): the time to every player every 20 ticks (synchronizeTime, before the level
    /// ticks, so with the previous tick's times); ServerLevel.tick step by step (level.rs: tickTime with the day time, block ticks, fluid
    /// ticks, block events, entities, block entities), each step's drops, dispensers and container readings handled before the next, the
    /// server's own block-entity tickers (furnaces) at their place in the list; then the players (ServerPlayer.doTick).
    fn tick(&mut self) {
        self.now += 1;
        // more than one level: MinecraftServer.tickChildren over each (dims.rs)
        if !self.dims.parked.is_empty() { self.tick_levels(); } else { self.tick_level(true); }
        // the mobs that went through a portal arrive (portal.rs)
        if !self.dims.mob_moves.is_empty() { self.dims_transfers(); }
        if self.save.auto { self.autosave_tick(); }
    }
    /// One level's part of the tick; `first`: the level that runs the clock (tickTime) and sends its own time (dims.rs for the others).
    pub(super) fn tick_level(&mut self, first: bool) {
        let mut tp = crate::tprof::mark();
        self.w10_tick();                                                        // unit W10: chunks beyond the window (wgen_w10.rs)
        self.tickets_refresh();                                                 // unit unload: the chunk ticket levels (tickets.rs)
        crate::tprof::add(0, &mut tp);
        if self.wgen.is_some() { self.gen_tick(); }                             // the missing chunks the level needs (wgen.rs)
        crate::tprof::add(1, &mut tp);
        if first && self.now % 20 == 0 { let t = J::o(vec![("age", J::nums(&[0.0, self.s.tick as f64])), ("time", J::nums(&[0.0, self.day as f64]))]); for pi in 0..self.players.len() { self.send(pi, "update_time", t.clone()); } }
        if !self.frozen {
            let mut ev = vec![];
            // the simulator's own RL body has no part in serve: kept alive, or its clock would stop on its death
            self.s.dead = false; self.s.hp = 20.0; self.s.air = 300.0; self.s.food = 20.0;
            self.level_inputs();
            // ServerLevel.updateSkyBrightness (before tickTime), then tickTime: the day time moves with the game time, before the block ticks
            self.weather_tick();                                                      // advanceWeatherCycle (mob/lightning.rs)
            self.s.rs.sky_darken = crate::weather::sky_darken(self.day, &self.s.rt.wx);
            self.sync_bodies();
            if first && self.daylight && self.rules.get("doDaylightCycle").map_or(true, |v| v == "true") { self.day += 1; }
            self.s.rs.day = self.day;
            crate::level::begin(&mut self.s);
            crate::tprof::add(2, &mut tp);
            while let Some(step) = crate::level::next(&mut self.s) {
                crate::tprof::add(3, &mut tp);
                let k = match step { crate::level::Step::Ticker(_) => 4, crate::level::Step::Inside(_) => 5, crate::level::Step::Ran => 3, crate::level::Step::SpawnState => 6, crate::level::Step::Spawn(..) => 7, crate::level::Step::Mobs => 8, crate::level::Step::Custom => 9, crate::level::Step::Thunder(_) => 10 };
                match step {
                    crate::level::Step::Ticker(p) => self.tick_block_entity(p),
                    // Entity.checkInsideBlocks of an item's move: entityInside of each hopper (HopperBlock), pressure plate and tripwire cell
                    // (redstone.rs) in order, while the item lives
                    crate::level::Step::Inside(id) => for c in std::mem::take(&mut self.s.fl.inside) {
                        if !self.s.fl.items.iter().any(|e| e.id == id && e.n > 0) { continue; }
                        if self.name_at(c) == "hopper" { self.hopper_entity_inside(c, id); } else { crate::redstone::inside_cell(&mut self.s, c); }
                    },
                    crate::level::Step::Ran => {}
                    // NaturalSpawner (mob/spawn.rs): the state before the chunk loop, then each ticking chunk before its random ticks
                    // Raids.tick comes before the chunk source's tick (mob/illager/raid.rs)
                    crate::level::Step::SpawnState => { self.raids_tick_once(); if self.ents.on { self.spawn_state(); } }
                    crate::level::Step::Spawn(cx, cz) => if self.ents.on { self.spawn_for_chunk(cx, cz); },
                    // the entity phase's mobs, arrows and primed TNT (mob/mod.rs tick_mobs)
                    crate::level::Step::Mobs => { self.raids_tick_once(); self.tick_mobs() }
                    // ServerChunkCache.tickChunks' custom spawners after the chunk loop (mob/phantom.rs)
                    // PhantomSpawner (mob/phantom.rs), then PatrolSpawner (mob/illager/patrol.rs), as ServerLevel's customSpawners list
                    crate::level::Step::Custom => if self.ents.on && (self.dims.parked.is_empty() || self.dims.dim == dims::OVERWORLD) { self.custom_spawners(); self.patrol_tick(); self.trader_spawner_tick(); },
                    // tickChunk's lightning strike (mob/lightning.rs)
                    crate::level::Step::Thunder(p) => self.thunder_strike(p),
                }
                crate::tprof::add(k, &mut tp);
                self.lit_tnt();
                self.bells_rung();
                self.effects();
                self.refresh_signals();
                crate::tprof::add(11, &mut tp);
            }
            crate::tprof::add(3, &mut tp);
            crate::fluid::sweep(&mut self.s);
            crate::tprof::add(12, &mut tp);
            self.s.body_clock(1, &mut ev);
            self.track_items();
            self.track_falling();
            self.track_mobs();
            crate::tprof::add(13, &mut tp);
        }
        self.pick_up();
        for pi in 0..self.players.len() {
            // ServerPlayer.tick: gameMode.tick (delayed destroys), spawnInvulnerableTime and invulnerableTime count down, stillValid of the menu.
            // The rest of the player's tick (eating, regeneration, FoodData, the void, the health packet) is the connection's: `conn_tick`.
            self.players[pi].old_pos = self.players[pi].pos;                      // ServerLevel.tickNonPassenger: setOldPosAndRot (unit DT11)
            // (counted down at the player's place in the entity list, mob/mod.rs tick_mobs; here when that did not run: unit deaths)
            if !std::mem::take(&mut self.players[pi].timers_ticked) { self.players[pi].tick_damage_timers(); }
            self.players[pi].attack_ticker += 1;
            // Player.tick's takeXpDelay, the orbs touched, set_experience (mob/xp.rs)
            self.xp_player_tick(pi);
            // Player.touch of slimes, Stats.TIME_SINCE_REST (mob/cave.rs)
            self.cave_player_tick(pi);
            // Player.touch of pufferfish (mob/water/)
            self.water_player_tick(pi);
            self.pet_player_tick(pi, false);
            if self.players[pi].dead { continue; }
            self.delayed_destroy(pi);
            self.check_menu(pi);
        }
        self.track_players();
        crate::tprof::add(14, &mut tp);
    }

    // ---- players ----
    /// The players' boxes for pressure plates and tripwire (Rs.bodies: alive, not spectators) and, per chest, trapped chest or barrel, how
    /// many have its menu open (Rs.viewers, for ContainerOpenersCounter.recheckOpeners).
    pub fn sync_bodies(&mut self) {
        self.s.rs.bodies = self.players.iter().filter(|p| !p.dead && p.gm != 3).map(|p| { let h = p.height(); (p.eid as u32, [p.pos[0] - 0.3, p.pos[1], p.pos[2] - 0.3, p.pos[0] + 0.3, p.pos[1] + h, p.pos[2] + 0.3]) }).collect();
        let mut v: HashMap<[i32; 3], i32> = HashMap::new();
        for p in self.players.iter().filter(|p| p.gm != 3) { if let Some(o) = &p.open { for c in &o.cells { *v.entry(*c).or_default() += 1; } } }
        self.s.rs.viewers = v;
    }
    /// Entity.ENTITY_COUNTER: one counter for every entity, so an item (ItemEntity.tick's `(tickCount + getId()) % 4`) gets the id after a
    /// mob's or a player's as in vanilla; items and falling blocks count in Sim::next_id (fluid.rs, gravity.rs), the rest here: the next of both.
    pub(crate) fn alloc_eid(&mut self) -> i32 { let id = self.next_eid.max(self.s.next_id as i32); self.next_eid = id + 1; self.s.next_id = (id + 1) as u32; id }
    fn join(&mut self, name: &str) -> usize {
        if let Some(pi) = self.pidx(name) { self.players.remove(pi); }
        let eid = self.alloc_eid();
        self.players.push(Player::new(name, eid));
        let pi = self.players.len() - 1;
        self.player_to_entity_list(pi);                                       // ServerLevel.addNewPlayer: the end of the entity list (mob/deaths.rs)
        // the player's saved data (save.rs, only with a save directory)
        let saved = if self.save.dir.is_some() { self.load_player(pi) } else { None };
        let sp = self.world_spawn();
        self.send(pi, "spawn_position", J::o(vec![("location", J::o(vec![("x", J::n(sp[0].floor())), ("y", J::n(sp[1].floor())), ("z", J::n(sp[2].floor()))])), ("angle", J::n(0))]));
        self.send(pi, "difficulty", J::o(vec![("difficulty", J::n(self.difficulty as f64)), ("difficultyLocked", J::Bool(false))]));
        // PlayerList.placeNewPlayer: the selected hotbar slot (ClientboundSetCarriedItemPacket)
        let held = self.players[pi].held;
        self.send(pi, "held_item_slot", J::o(vec![("slot", J::n(held as f64))]));
        self.info_join(pi);
        self.full_state(pi);
        // a save of another level: the spawn first, that level after the join (mob/mech.rs); RootVehicle (save_more.rs)
        let here = self.player_dim(pi);
        match saved {
            Some((d, p, yaw, pitch, rv)) if d == here => { self.teleport(pi, p[0], p[1], p[2], Some(yaw), Some(pitch)); if let Some(rv) = rv { self.load_root_vehicle(pi, &rv); } }
            Some((d, p, yaw, pitch, _)) => { let e = self.players[pi].eid; self.ents.mech.pending_dim.insert(e, (d, p, yaw, pitch)); self.teleport(pi, sp[0], sp[1], sp[2], Some(0.0), Some(0.0)); }
            None => { let at = self.adjusted_spawn(pi); self.teleport(pi, at[0], at[1], at[2], Some(0.0), Some(0.0)) }
        }
        self.pair_items(pi);
        let t = J::o(vec![("age", J::nums(&[0.0, self.s.tick as f64])), ("time", J::nums(&[0.0, self.day as f64]))]);
        self.send(pi, "update_time", t);
        self.weather_join(pi);
        // PlayerList.placeNewPlayer -> sendLevelInfo ends with LEVEL_CHUNKS_LOAD_START, to every client (the vanilla client's terrain screen
        // waits for it, else 30 s; unit h-respawn moved it here from the front end's SIM_HUMAN path)
        self.send(pi, "game_state_change", J::o(vec![("reason", J::st("level_chunks_load_start")), ("gameMode", J::n(0))]));
        self.health(pi);
        pi
    }
    /// The world spawn (shared spawn): SIM_SPAWN (the real server's for the seed), its y on the top block when not given. Where a player
    /// appears around it: `adjusted_spawn` (join_spawn.rs).
    pub fn world_spawn(&self) -> [f64; 3] {
        let (x, z) = (self.spawn[0].floor() as i32, self.spawn[2].floor() as i32);
        let y = if self.spawn[1].is_finite() { self.spawn[1] } else { self.top(x, z) as f64 };
        [x as f64 + 0.5, y, z as f64 + 0.5]
    }
    /// The first cell above the highest block with a collision box (Heightmap MOTION_BLOCKING, near enough for the spawn).
    pub fn top(&self, x: i32, z: i32) -> i32 {
        if let Some(c) = self.s.cols.borrow().get(&(x, z)) { if c[0] != i32::MIN { return c[0]; } }
        let mut y = MINY + HEIGHT - 1;
        while y > MINY && self.s.blk(x, y, z).map_or(true, |b| { let k = self.d.block(b).kind; matches!(k, Kind::Air | Kind::Passable | Kind::Climb) }) { y -= 1; }
        self.s.cols.borrow_mut().entry((x, z)).or_insert([i32::MIN; 2])[0] = y + 1;
        y + 1
    }
    /// ServerPlayer.teleportTo -> ServerGamePacketListenerImpl.teleport (moving.rs `conn_teleport`: the position packet; moves are ignored until the
    /// client confirms it) after TeleportCommand's resetFallDistance.
    pub fn teleport(&mut self, pi: usize, x: f64, y: f64, z: f64, yaw: Option<f64>, pitch: Option<f64>) {
        if self.dims.merged.is_some() && self.dims_teleport(pi, x, y, z, yaw, pitch) { return; }
        let p = &mut self.players[pi];
        p.fall = 0.0;
        let (yw, pt) = (yaw.unwrap_or(p.yaw), pitch.unwrap_or(p.pitch));
        self.conn_teleport(pi, x, y, z, yw, pt);
    }
    /// ServerPlayer.sendHealth / doTick's check: update_health when the health or the food level changed, or when the saturation became or stopped
    /// being exactly 0 (food.rs `send_health`).
    fn health(&mut self, pi: usize) { self.send_health(pi); }
    /// LivingEntity.hurt (ServerPlayer.hurt -> Player.hurt -> actuallyHurt): `take_damage` decides what counts (creative, spawn protection, the
    /// 10-tick cooldown), the health goes down, the damage type's exhaustion is added; the health packet follows on the connection's tick.
    pub fn hurt(&mut self, pi: usize, amount: f64, cause: &str) {
        // LivingEntity.hurt: fire is refused under fire resistance
        if matches!(cause, "in_fire" | "campfire" | "on_fire" | "onFire" | "lava" | "hot_floor" | "inFire") && self.players[pi].fx.has(effect::Eff::FireResistance) { return; }
        if food::air_trace() { self.air_trace_line(pi, cause); }
        let Some(dmg) = self.players[pi].take_damage(amount as f32, cause) else { return };
        let p = &mut self.players[pi];
        // actuallyHurt: resistance (getDamageAfterMagicAbsorb), then the absorption amount (effect.rs)
        let dmg = p.fx.after_resistance(cause, dmg);
        // the armour's damage_protection enchantments (feather falling, protection ...: mob/enchant.rs)
        let dmg = mob::enchant::after_magic_absorb(dmg, &p.inv[5..9], &mob::enchant::DmgTags::of_ty(cause));
        let ma = p.attrs.max_absorption.value() as f32;
        let dmg = p.fx.absorb(dmg, ma);
        self.note_hurt(pi, cause, None, dmg); let p = &mut self.players[pi];
        p.hp = (p.hp as f32 - dmg).max(0.0) as f64;
        self.exhaust(pi, Player::damage_exhaustion(cause));
        if self.players[pi].hp <= 0.0 { self.die(pi); }
    }
    /// ServerPlayer.die: health 0 (the client's death screen; mineflayer emits `death` and sends the respawn), deathCount scores, the pack
    /// dropped (keepInventory false: Inventory.dropAll), the open menu closed.
    pub fn die(&mut self, pi: usize) {
        self.log_death(pi);
        self.close_menu(pi, true);
        // tellNeutralMobsThatIDied (forgiveDeadPlayers): the iron golems angry at the player calm down (mob/golem.rs)
        self.neutral_player_died(pi);
        let keep = self.rules.get("keepInventory").map_or(false, |v| v == "true");
        let p = &mut self.players[pi];
        p.dead = true; p.hp = 0.0; p.fall = 0.0; p.dig = None; p.delayed = None; p.using = None;
        let mut lost = vec![];
        // the 2x2 grid's result is no item (InventoryMenu's ResultContainer); the rest of the 46 slots and the cursor drop
        p.inv[0] = None;
        if !keep { for s in p.inv.iter_mut() { if let Some(it) = s.take() { lost.push(it); } } }
        if let Some(c) = p.carried.take() { lost.push(c); }
        let name = p.name.clone();
        self.drop_all(pi, lost);
        self.untrack(pi);
        let objs: Vec<String> = self.objectives.iter().filter(|(_, c)| c.as_str() == "deathCount").map(|(o, _)| o.clone()).collect();
        for o in objs { *self.scores.entry((o, name.clone())).or_insert(0) += 1; }
        self.sync(pi);
    }
    pub fn handle(&mut self, q: &J) -> J {
        let i = |k: &str| q.get(k).i() as i32;
        // a request for another level runs there (dims.rs)
        if !self.dims.parked.is_empty() { if let Some(a) = self.dims_route(q) { return a; } }
        let pi = self.pidx(q.get("p").s());
        let mut extra: Vec<(&str, J)> = vec![];
        // a packet or a command is a server task (MinecraftServer.execute inside it queues, poi.rs); the tick is not
        self.s.rt.poi.in_task = !matches!(q.get("op").s(), "tick" | "chunk" | "block");
        match q.get("op").s() {
            "chunk" => {
                let (cx, cz) = (i("cx"), i("cz"));
                if self.s.blk(cx * 16, 0, cz * 16).is_none() { self.gen_chunks(&[(cx, cz)]); }
                if self.s.blk(cx * 16, 0, cz * 16).is_none() { return J::o(vec![("cells", J::Null)]); }
                let mut bytes = Vec::with_capacity(256 * HEIGHT as usize * 2);
                for y in MINY..MINY + HEIGHT { for z in 0..16 { for x in 0..16 { let s = self.s.blk(cx * 16 + x, y, cz * 16 + z).unwrap_or(0); bytes.extend_from_slice(&s.to_le_bytes()); } } }
                return J::o(vec![("minY", J::n(MINY)), ("height", J::n(HEIGHT)), ("cells", J::st(&b64(&bytes)))]);
            }
            "block" => return J::o(vec![("s", J::n(self.s.blk(i("x"), i("y"), i("z")).map_or(-1.0, |b| b as f64)))]),
            "tags" => {
                let read = |j: &J| j.obj().iter().map(|(k, v)| (items::bare(k).to_string(), v.arr().iter().map(|x| items::bare(x.s()).to_string()).collect())).collect();
                self.item_tags = read(q.get("items")); self.block_tags = read(q.get("blocks"));
            }
            "spawn" => { self.spawn = [q.get("x").f(), if q.get("y").is_null() { f64::NAN } else { q.get("y").f() }, q.get("z").f()]; if !q.get("seed").is_null() { self.seed = q.get("seed").s().to_string(); if let Ok(v) = self.seed.trim().parse::<i64>() { self.set_world_seed(v); } } }
            "tick" => { for _ in 0..q.get("n").i().max(1) { self.tick(); } }
            "cmd" => { let o = if q.get("as").s().is_empty() { self.command(q.get("line").s()) } else { self.player_command(q.get("as").s(), q.get("line").s()) }; extra.push(("out_text", J::st(&o))); }
            "join" => { self.gen_join(); let p = self.join(q.get("p").s()); let e = self.players[p].eid; extra.push(("eid", J::n(e))); self.mech_join_dimension(e); }
            "leave" => if let Some(p) = pi { self.player_gone(p); self.ride_leave(p); self.close_menu(p, false); self.info_leave(p); self.players.remove(p); },
            op => {
                let Some(p) = pi else { return J::o(vec![("error", J::st(&format!("{}: no player {}", op, q.get("p").s())))]) };
                match op {
                    "move" => self.moved(p, q),
                    "confirm" => self.accept_teleport(p, i("tp")),
                    // handleSetCarriedItem: a new slot stops the item in use
                    "held" => { let s = i("slot"); if (0..9).contains(&s) { if self.players[p].held != s as usize { self.players[p].using = None; self.players[p].attack_ticker = 0; } self.players[p].held = s as usize; } }
                    // ServerboundInteractPacket ATTACK -> Player.attack (mob/combat in mob/mod.rs); ServerboundSwingPacket
                    "attack" => self.player_attack(p, i("target")),
                    // ServerboundInteractPacket INTERACT -> Player.interactOn -> Mob.interact -> mobInteract (mob/golem.rs)
                    // INTERACT_AT first when the packet carries the hit vector (ArmorStand.interactAt: mob/armor_stand.rs, unit DT14)
                    "interact" => { let at = q.get("at").arr(); let used = at.len() == 3 && self.stand_interact_at(p, i("target"), q.get("hand").i() as usize, [at[0].f(), at[1].f(), at[2].f()]); if !used { self.interact_entity(p, i("target"), q.get("hand").i() as usize) } }
                    "swing" => {}
                    // ServerboundPlayerCommandPacket: 0 press shift, 1 release, 3 start sprinting, 4 stop
                    "action" => match i("a") { 0 => { self.players[p].sneak = true; self.sneak_meta(p); } 1 => { self.players[p].sneak = false; self.sneak_meta(p); } 3 => self.players[p].sprint = true, 4 => self.players[p].sprint = false, a => self.ride_command(p, a, i("data")) },
                    "dig" => self.dig_action(p, q),
                    "use_on" => self.use_on(p, q),
                    // ServerboundUseItemPacket carries the look (handleUseItem: absRotateTo when it differs)
                    "use" => {
                        if !q.get("yaw").is_null() { self.players[p].yaw = q.get("yaw").f(); self.players[p].pitch = q.get("pitch").f(); }
                        self.use_item(p, q.get("hand").i() as usize); self.ack(p, q);
                    }
                    "click" => self.click(p, q),
                    // ServerboundSelectTradePacket -> handleSelectTrade (containers.rs)
                    "select_trade" => self.select_trade(p, i("slot")),
                    // handleContainerClose -> ServerPlayer.doCloseContainer: whatever menu is current, no window id check
                    "close" => self.close_current(p),
                    // handleClientCommand(PERFORM_RESPAWN) -> PlayerList.respawn
                    "respawn" => self.respawn_player(p),
                    // ServerboundPlayerInputPacket, ServerboundMoveVehiclePacket, ServerboundPaddleBoatPacket (mob/ride)
                    "steer" => self.steer(p, q),
                    "move_vehicle" => self.move_vehicle(p, q),
                    "paddle" => self.paddle(p, q),
                    // handleSetCreativeModeSlot
                    "creative" => { let it = Item::from_json(q.get("item")); self.creative_slot(p, i("slot"), it) }
                    o => return J::o(vec![("error", J::st(&format!("unknown op {}", o)))]),
                }
            }
        }
        // what the request set off: redstone's drops and dispensers, the comparators' readings, the item entities' packets
        self.lit_tnt();
        self.effects();
        self.refresh_signals();
        self.effects();
        self.flush_items();
        crate::poi::run_tasks(&mut self.s);
        // The vanilla order of a tick (MinecraftServer.tickChildren, every packet held by suspendFlushing until the tick's end):
        //   ServerLevel.tick -> ServerChunkCache.tick -> ChunkHolder.broadcastChanges: every block changed since the last tick, to every client of
        //     the chunk (this answer's `changes`, which the front end delivers before `out`): a placement's cell, a dig's air, a setblock;
        //   ServerPlayer.tick -> containerMenu.broadcastChanges: the slots that differ from the client's copy (a placement's used item, a dig's
        //     drops, give and clear), each with the next state id;
        //   ServerGamePacketListenerImpl.tick: the block-change acknowledgement.
        // A packet's handler sends only what vanilla sends at once: handleUseItemOn's two block updates, a refused dig's block update, a click's
        // answer (handleContainerClick); its block changes wait in the journal for the next tick.
        let tick = q.get("op").s() == "tick";
        if tick {
            // ServerPlayer.tick's broadcastChanges for every player, then each connection's tick (ServerGamePacketListenerImpl.tick): the
            // acknowledgement, resetPosition, ServerPlayer.doTick (eating, regeneration, FoodData, the void, the health packet), tickCount, the floating check
            for p in 0..self.players.len() { self.sync(p); }
            let mut p = 0;
            while p < self.players.len() { self.acks(p); if self.conn_tick(p) { p += 1; } }
        }
        // the other levels' part of the request (dims.rs)
        let more = if tick && !self.dims.parked.is_empty() { Some(self.dims_tick_tail()) } else { None };
        let changes = if tick { self.changes() } else { J::Arr(vec![]) };
        let mut v = vec![("changes", changes), ("out", J::Arr(std::mem::take(&mut self.out)))];
        if let Some(m) = more { v.push(("dims", m)); }
        v.extend(extra);
        J::o(v)
    }
    /// The block-change sequence the client waits for: ServerGamePacketListenerImpl.ackBlockChangesUpTo keeps the highest one handled, and the
    /// connection's tick sends it (ClientboundBlockChangedAckPacket), after the level tick's block changes and the menu's slots (`acks`).
    pub fn ack(&mut self, pi: usize, q: &J) { if !q.get("seq").is_null() { let p = &mut self.players[pi]; p.ack = p.ack.max(q.get("seq").i()); } }
    /// ServerGamePacketListenerImpl.tick: the acknowledgement of every block change handled since the last tick.
    fn acks(&mut self, pi: usize) {
        let seq = std::mem::replace(&mut self.players[pi].ack, -1);
        if seq > -1 { self.send(pi, "acknowledge_player_digging", J::o(vec![("sequenceId", J::n(seq as f64))])); }
    }
    /// A block update for one cell to one player (the server's answer to a refused change).
    pub fn block_update(&mut self, pi: usize, c: [i32; 3]) {
        if let Some(b) = self.s.blk(c[0], c[1], c[2]) { self.send(pi, "block_change", J::o(vec![("location", J::o(vec![("x", J::n(c[0])), ("y", J::n(c[1])), ("z", J::n(c[2]))])), ("type", J::n(b))])); }
    }
}

/// `forgeaip-sim serve (--regions DIR --cx N --cz N [--r 16] | --trace DIR) [--data data-1.21.1.json]`
pub fn run(args: &[String]) -> Result<(), String> {
    let (mut regions, mut cx, mut cz, mut r, mut data, mut trace) = (String::new(), 0, 0, 16, format!("{}/data/data-1.21.1.json", env!("CARGO_MANIFEST_DIR")), String::new());
    let mut save = String::new();
    let mut i = 0;
    while i < args.len() {
        let v = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() { "--regions" => regions = v, "--trace" => trace = v, "--cx" => cx = v.parse().unwrap_or(0), "--cz" => cz = v.parse().unwrap_or(0), "--r" => r = v.parse().unwrap_or(16), "--data" => data = v, "--save" => save = v, _ => {} }
        i += 2;
    }
    if !std::path::Path::new(&data).exists() { data = "tools/sim/data/data-1.21.1.json".into(); }
    let d = Rc::new(Data::from_file(&data)?);
    let mut srv = open(d, &regions, &trace, cx, cz, r)?;
    if !save.is_empty() && srv.save.dir.is_none() { srv.save.dir = Some(save); if !srv.dims.root.is_empty() { let root = srv.dims.root.clone(); srv.load_level_extra(&root); srv.load_saved_chunks(); } }
    let loaded = srv.s.tile.chunks.iter().filter(|c| c.is_some()).count();
    let out = std::io::stdout();
    let mut o = std::io::BufWriter::new(out.lock());
    serve_lines(srv, loaded, &mut o)
}

/// The 1.21.1 per-state tables built into the library (data/data-1.21.1.json): what an in-process server loads without a file path.
pub const DATA_1211: &str = include_str!("../../data/data-1.21.1.json");

/// The server of `serve` without its pipe (the bot host links it in-process, docs/proposed/bot-rust/sim.md): the world from region files
/// within `r` chunks of (cx, cz), or (`trace` not empty) the first snapshot of every chunk of a recorded run; the world spawn at the centre
/// chunk's middle until a `spawn` request.
pub fn open(d: Rc<Data>, regions: &str, trace: &str, cx: i32, cz: i32, r: i32) -> Result<Server, String> {
    if !d.states { return Err("serve needs the per-state tables (gen_data.js SIM_MC_VERSION)".into()); }
    // the world: region files around a centre, or the first snapshot of every chunk of a recorded run (`--trace DIR`)
    let mut biomes = mob::spawn::Biomes::default();
    let mut disk = crate::light::Disk::new();
    let mut structs = structs::Structs::default();
    let (tile, vine) = if !trace.is_empty() {
        let mut files: Vec<String> = std::fs::read_dir(&trace).map_err(|e| format!("{}: {}", trace, e))?.filter_map(|e| e.ok()).map(|e| e.path().display().to_string()).filter(|p| p.ends_with(".jsonl")).collect();
        files.sort();
        let mut all: Option<crate::replay::Trace> = None;
        for f in &files {
            let t = crate::replay::Trace::parse(&std::fs::read_to_string(f).map_err(|e| e.to_string())?)?;
            match all.as_mut() { None => all = Some(t), Some(a) => { a.chunks.extend(t.chunks); for (k, v) in t.states { a.states.insert(k, v); } for (k, v) in t.vine_bits { a.vine_bits.insert(k, v); } } }
        }
        let t = all.ok_or("no traces")?;
        let w = crate::replay::world(&t, &d);
        (w.tile, w.vine)
    } else { let (t, b, l, st) = load_regions_full(regions, &d, cx, cz, r)?; biomes = b; disk = l; structs = st; (Rc::new(t), HashMap::new()) };
    let mut s = Sim::new(d.clone(), tile, 1);
    s.rt.light.disk = disk;
    s.vine = vine;
    s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
    let mut srv = Server::new(d, s);
    srv.spawn = [cx as f64 * 16.0 + 8.0, f64::NAN, cz as f64 * 16.0 + 8.0];
    if trace.is_empty() { srv.scatter = Some(HashMap::new()); }
    srv.ents.biomes = biomes;
    srv.saved.structs = structs;
    if trace.is_empty() { srv.open_saved(regions, cx, cz, r); srv.dims_open(regions, cx, cz, r); }
    // world generation of the chunks no region file holds (wgen.rs): only for a world opened from a folder
    if trace.is_empty() && !srv.dims.root.is_empty() { let (root, d) = (srv.dims.root.clone(), srv.dims.dim); srv.gen_enable(&root, d); }
    // the day time (unit fid, D3): a world folder's level.dat DayTime; a new world (no level.dat or no DayTime) starts at 0 as vanilla
    // (PrimaryLevelData's dayTime of a new world); the game time keeps 6000 (tick-based state of the tests)
    if trace.is_empty() && !srv.dims.root.is_empty() { srv.day = world_day_time(&srv.dims.root); }
    // saving (save.rs): only with SIM_SAVE; then level.dat's times, rules, difficulty and spawn are read too
    srv.save = save::SaveCfg::from_env();
    if srv.save.dir.is_some() && !srv.dims.root.is_empty() { let root = srv.dims.root.clone(); srv.load_level_extra(&root); srv.load_saved_chunks(); }
    Ok(srv)
}

/// level.dat's Data.DayTime of a world folder, 0 when the world has none (a new world: PrimaryLevelData starts at day time 0).
pub fn world_day_time(root: &str) -> i64 {
    crate::rsupport::read_gz_nbt(&format!("{}/level.dat", root)).and_then(|l| l.get("Data").and_then(|d| d.get("DayTime")).map(|t| t.int())).unwrap_or(0)
}

/// The pipe of `serve`: one JSON request per line in, one answer per line out (module doc).
fn serve_lines(mut srv: Server, loaded: usize, o: &mut impl Write) -> Result<(), String> {
    writeln!(o, "{}", J::o(vec![("ready", J::Bool(true)), ("chunks", J::n(loaded as f64))]).dump()).map_err(|e| e.to_string())?;
    o.flush().ok();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() { continue; }
        let ans = match json::parse(&line) {
            Ok(q) => {
                let mut a = srv.handle(&q);
                // a request without an id is answered only when there is something to deliver
                if q.get("id").is_null() && a.get("changes").arr().is_empty() && a.get("out").arr().is_empty() && a.get("error").is_null() { continue; }
                if let J::Obj(v) = &mut a { v.insert(0, ("id".into(), q.get("id").clone())); }
                a
            }
            Err(e) => J::o(vec![("error", J::st(&e))]),
        };
        writeln!(o, "{}", ans.dump()).map_err(|e| e.to_string())?;
        o.flush().ok();
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tile::Section;
    pub fn d() -> Rc<Data> { Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap()) }
    /// A 3 x 3 chunk world around (0, 0): stone up to y 63, air above; one player `A` on it at (0.5, 64, 0.5).
    pub fn world() -> Server {
        let d = d();
        let stone = d.bid("stone");
        let chunks = (0..9).map(|_| Some(Chunk { secs: (0..crate::tile::SECS).map(|s| Section::Uniform(if (s as i32) * 16 + MINY < 64 { stone } else { 0 })).collect() })).collect();
        let tile = Rc::new(Tile { extra: Default::default(), name: "t".into(), site: [0, 64, 0], cx0: -1, cz0: -1, w: 3, h: 3, chunks });
        let mut s = Sim::new(d.clone(), tile, 1);
        s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
        let mut srv = Server::new(d, s);
        srv.spawn = [0.5, 64.0, 0.5];
        srv.handle(&json::parse(r#"{"op":"join","p":"A"}"#).unwrap());
        srv.handle(&json::parse(r#"{"op":"confirm","p":"A","tp":1}"#).unwrap());
        srv
    }
    pub fn q(s: &mut Server, line: &str) -> J { s.handle(&json::parse(line).unwrap()) }
    /// A distance a move packet may not cover (more than 10 blocks in a tick) is a teleport (ServerPlayer.teleportTo), confirmed by the client.
    pub fn put(s: &mut Server, pi: usize, x: f64, y: f64, z: f64) {
        s.teleport(pi, x, y, z, None, None);
        let (name, id) = (s.players[pi].name.clone(), s.players[pi].next_tp - 1);
        q(s, &format!(r#"{{"op":"confirm","p":"{}","tp":{}}}"#, name, id));
    }
    pub fn cmd(s: &mut Server, line: &str) -> String { s.command(line) }
    /// prismarine-block's state ids: every block's default state round-trips through its properties.
    #[test]
    fn state_ids_round_trip_through_properties() {
        let d = d();
        let mut n = 0;
        for (name, (min, _)) in &d.props_of {
            let ds = d.bid(name);
            assert!(ds >= *min, "{}", name);
            assert_eq!(d.state_of(name, &d.props_of_state(ds)), Some(ds), "{}", name);
            n += 1;
        }
        assert!(n > 1000);
        let st = d.state_of("oak_stairs", &[("facing".into(), "east".into()), ("half".into(), "top".into())]).unwrap();
        let p = d.props_of_state(st);
        assert!(p.contains(&("facing".into(), "east".into())) && p.contains(&("half".into(), "top".into())));
    }
    fn packets(a: &J, name: &str) -> Vec<J> { a.get("out").arr().iter().filter(|p| p.at(1).s() == name).map(|p| p.at(2).clone()).collect() }
    /// A click on a chest with a block in hand opens it (no placement); the double chest is one 54-slot menu (right half first); a click with the
    /// current state id is answered with the differences only, the resync click (state -1, slot -999, mode 5, button 2) with every slot; closing
    /// puts the carried stack back into the pack.
    #[test]
    fn chest_menus_and_clicks() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:chest[facing=south,type=right]");
        cmd(&mut s, "setblock 2 64 0 minecraft:chest[facing=south,type=left]");
        cmd(&mut s, "item replace block 1 64 0 container.0 with minecraft:torch 16");
        cmd(&mut s, "item replace block 2 64 0 container.0 with minecraft:dirt 5");
        cmd(&mut s, "give A minecraft:pumpkin 10");
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":3}"#);
        assert_eq!(s.name_at([2, 65, 0]), "air");
        let open = packets(&a, "open_window");
        assert_eq!(open[0].get("inventoryType").s(), "generic_9x6");
        let items = packets(&a, "window_items")[0].clone();
        assert_eq!(items.get("items").arr().len(), 90);
        assert_eq!(items.get("items").at(0).get("id").s(), "torch");
        assert_eq!(items.get("items").at(27).get("id").s(), "dirt");
        let id = open[0].get("windowId").i();
        // shift-click the torches into the pack: one set_slot per changed slot, the state id counting up
        let st = items.get("stateId").i();
        let a = q(&mut s, &format!(r#"{{"op":"click","p":"A","win":{},"state":{},"slot":0,"button":0,"mode":1,"changed":[],"carried":null}}"#, id, st));
        let sl = packets(&a, "set_slot");
        assert_eq!(sl.len(), 2);
        assert!(sl.iter().any(|p| p.get("slot").i() == 89 && p.get("item").get("id").s() == "torch"));
        assert!(s.bes.get(&[1, 64, 0]).unwrap()[0].is_none());
        // the resync click: every slot again
        let a = q(&mut s, &format!(r#"{{"op":"click","p":"A","win":{},"state":-1,"slot":-999,"button":2,"mode":5,"changed":[],"carried":null}}"#, id));
        assert_eq!(packets(&a, "window_items").len(), 1);
        // pick up the dirt and close: it goes back into the pack
        let st = s.players[0].open.as_ref().unwrap().state;
        q(&mut s, &format!(r#"{{"op":"click","p":"A","win":{},"state":{},"slot":27,"button":0,"mode":0,"changed":[[27,null]],"carried":{{"id":"dirt","n":5}}}}"#, id, st));
        q(&mut s, &format!(r#"{{"op":"close","p":"A","win":{}}}"#, id));
        assert_eq!(cmd(&mut s, "clear A minecraft:dirt 0"), "Found 5 matching item(s) on player A");
        // a conductor above blocks the chest: the click is used, nothing opens, nothing is placed
        cmd(&mut s, "setblock 1 65 0 minecraft:stone");
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":4}"#);
        assert!(packets(&a, "open_window").is_empty() && s.name_at([2, 65, 0]) == "air");
    }
    /// Breaking a shulker box puts it into the pack with its contents; placing it back restores them; breaking a chest spills its items.
    #[test]
    fn shulker_box_keeps_its_contents() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 1 minecraft:red_shulker_box");
        cmd(&mut s, "item replace block 1 64 1 container.2 with minecraft:cobblestone 40");
        s.players[0].ground = true;
        q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":1,"y":64,"z":1,"face":1,"seq":1}"#);
        for _ in 0..45 { q(&mut s, r#"{"op":"tick"}"#); }
        q(&mut s, r#"{"op":"dig","p":"A","status":2,"x":1,"y":64,"z":1,"face":1,"seq":2}"#);
        assert_eq!(s.name_at([1, 64, 1]), "air");
        let bx = s.players[0].inv[36].clone().unwrap();
        assert_eq!((bx.id.as_str(), bx.c.container.clone()), ("red_shulker_box", vec![(2, Item::new("cobblestone", 40))]));
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":63,"z":1,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":3}"#);
        assert_eq!(s.name_at([2, 64, 1]), "red_shulker_box");
        assert_eq!(s.bes.get(&[2, 64, 1]).unwrap()[2], Some(Item::new("cobblestone", 40)));
        assert!(s.players[0].inv[36].is_none());
        cmd(&mut s, "setblock 1 64 2 minecraft:chest");
        cmd(&mut s, "item replace block 1 64 2 container.5 with minecraft:torch 7");
        cmd(&mut s, "give A minecraft:diamond_axe");
        q(&mut s, r#"{"op":"dig","p":"A","status":0,"x":1,"y":64,"z":2,"face":1,"seq":4}"#);
        for _ in 0..10 { q(&mut s, r#"{"op":"tick"}"#); }
        q(&mut s, r#"{"op":"dig","p":"A","status":2,"x":1,"y":64,"z":2,"face":1,"seq":5}"#);
        assert_eq!(cmd(&mut s, "clear A minecraft:torch 0"), "Found 7 matching item(s) on player A");
        assert_eq!(cmd(&mut s, "clear A minecraft:chest 0"), "Found 1 matching item(s) on player A");
        assert_eq!(s.players[0].inv[36].as_ref().unwrap().c.damage, 1);
    }
    /// Right clicks toggle properties; a bed sets the respawn point with the message the bot code waits for.
    /// A placement in vanilla's order: the handler answers only with the two block updates (handleUseItemOn); the next tick brings the
    /// chunk's block change, then the used item's slot with the next state id (broadcastChanges), then the sequence's acknowledgement.
    #[test]
    fn placement_packets_in_vanilla_order() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:cobblestone 5");
        q(&mut s, r#"{"op":"tick"}"#);
        let st0 = s.players[0].inv_state;
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":63,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":4}"#);
        assert_eq!(s.name_at([2, 64, 0]), "cobblestone");
        let names: Vec<&str> = a.get("out").arr().iter().map(|p| p.at(1).s()).collect();
        assert_eq!(names, ["block_change", "block_change"]);
        assert!(a.get("changes").arr().is_empty());
        let t = q(&mut s, r#"{"op":"tick"}"#);
        assert!(t.get("changes").arr().iter().any(|c| c.at(0).i() == 2 && c.at(1).i() == 64 && c.at(2).i() == 0));
        let names: Vec<&str> = t.get("out").arr().iter().map(|p| p.at(1).s()).filter(|n| *n == "set_slot" || *n == "acknowledge_player_digging").collect();
        assert_eq!(names, ["set_slot", "acknowledge_player_digging"]);
        let sl = packets(&t, "set_slot");
        assert_eq!((sl[0].get("slot").i(), sl[0].get("item").get("n").i(), sl[0].get("stateId").i()), (36, 4, st0 as i64 + 1));
        assert_eq!(packets(&t, "acknowledge_player_digging")[0].get("sequenceId").i(), 4);
        assert!(packets(&q(&mut s, r#"{"op":"tick"}"#), "acknowledge_player_digging").is_empty());
    }
    #[test]
    fn toggles_and_beds() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:repeater");
        cmd(&mut s, "setblock 2 64 0 minecraft:oak_trapdoor");
        cmd(&mut s, "setblock 0 64 2 minecraft:red_bed[facing=south,part=foot]");
        cmd(&mut s, "setblock 0 64 3 minecraft:red_bed[facing=south,part=head]");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":0.1,"cz":0.5}"#);
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":2,"y":64,"z":0,"face":1,"cx":0.5,"cy":0.1,"cz":0.5}"#);
        assert_eq!(cmd(&mut s, "execute if block 1 64 0 minecraft:repeater[delay=2]"), "Test passed");
        assert_eq!(cmd(&mut s, "execute if block 2 64 0 minecraft:oak_trapdoor[open=true]"), "Test passed");
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":0,"y":64,"z":2,"face":1,"cx":0.5,"cy":0.5,"cz":0.5}"#);
        assert!(packets(&a, "system_chat").iter().any(|m| m.get("translate").s() == "block.minecraft.set_spawn"));
        assert_eq!(cmd(&mut s, "data get entity A SpawnZ"), "A has the following entity data: 3");
    }
    /// A fall of 10 blocks onto stone takes 7 hearts' worth (ceil(10 - 3)); onto a hay bale 0.2 of it; a teleport resets the fall; dying drops
    /// the pack and counts in deathCount; the respawn comes at the forced spawn point with full health.
    #[test]
    fn falls_death_and_respawn() {
        let mut s = world();
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":74,"z":0.5,"ground":false}"#);
        for k in 1..=10 { q(&mut s, &format!(r#"{{"op":"move","p":"A","x":0.5,"y":{},"z":0.5,"ground":{}}}"#, 74 - k, k == 10)); }
        // the landing move's own drop is not counted (Entity.checkFallDamage on the ground): 9 blocks fallen, 6 damage
        assert_eq!(s.players[0].hp, 14.0);
        cmd(&mut s, "scoreboard objectives add d deathCount");
        cmd(&mut s, "give A minecraft:torch 5");
        cmd(&mut s, "spawnpoint A 3 64 3");
        put(&mut s, 0, 0.5, 100.0, 0.5);
        for y in [95, 90, 85, 80, 75, 70] { q(&mut s, &format!(r#"{{"op":"move","p":"A","x":0.5,"y":{},"z":0.5,"ground":false}}"#, y)); }
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"ground":true}"#);
        assert!(s.players[0].dead);
        assert_eq!(cmd(&mut s, "scoreboard players get A d"), "A has 1 [d]");
        assert!(s.players[0].inv.iter().all(|x| x.is_none()));
        let a = q(&mut s, r#"{"op":"respawn","p":"A"}"#);
        assert!(!s.players[0].dead && s.players[0].hp == 20.0);
        assert_eq!(s.players[0].pos, [3.5, 64.1, 3.5], "a forced point is its cell + 0.1 (PlayerList.respawn)");
        assert!(a.get("out").arr().iter().any(|p| p.at(1).s() == "respawn"));
    }
    /// The player functions as the requests reach them: a close of window 0 returns the carried stack (any id), a creative slot is set and sent at
    /// once, `data get entity Inventory` lists hotbar, main, armour feet to head, offhand; damage costs its exhaustion and its update_health goes
    /// out on the connection's tick, after the slots (not at once).
    #[test]
    fn player_requests_are_wired_to_the_player_functions() {
        let mut s = world();
        s.players[0].inv[36] = Some(Item::new("torch", 3)); s.players[0].inv[9] = Some(Item::new("dirt", 2));
        s.players[0].inv[5] = Some(Item::new("iron_helmet", 1)); s.players[0].inv[8] = Some(Item::new("iron_boots", 1)); s.players[0].inv[45] = Some(Item::new("shield", 1));
        let o = cmd(&mut s, "data get entity A Inventory");
        let at = |n: &str| o.find(n).unwrap_or(usize::MAX);
        assert!(at("torch") < at("dirt") && at("dirt") < at("iron_boots") && at("iron_boots") < at("iron_helmet") && at("iron_helmet") < at("shield"), "{}", o);
        s.players[0].carried = Some(Item::new("stone", 5));
        q(&mut s, r#"{"op":"close","p":"A","win":0}"#);
        assert!(s.players[0].carried.is_none());
        assert_eq!(cmd(&mut s, "clear A minecraft:stone 0"), "Found 5 matching item(s) on player A");
        s.players[0].gm = 1;
        let a = q(&mut s, r#"{"op":"creative","p":"A","slot":40,"item":{"id":"diamond","n":1}}"#);
        assert_eq!(s.players[0].inv[40].as_ref().map(|i| i.id.as_str()), Some("diamond"));
        assert!(packets(&a, "set_slot").iter().any(|p| p.get("slot").i() == 40));
        s.players[0].gm = 0; s.players[0].spawn_invulnerable = 0;
        q(&mut s, r#"{"op":"tick"}"#);
        s.out.clear();
        s.players[0].exh = 0.0;
        s.hurt(0, 3.0, "cactus");
        assert_eq!((s.players[0].hp, s.players[0].exh), (17.0, 0.1f32 as f64));   // FoodData keeps floats (unit DT11)
        assert!(s.out.iter().all(|p| p.at(1).s() != "update_health"));
        let t = q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(packets(&t, "update_health")[0].get("health").f(), 17.0);
    }
}
