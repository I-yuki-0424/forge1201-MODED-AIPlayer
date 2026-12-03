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
//!   {"op":"creative","p","slot","item"}  {"op":"block","x","y","z"}
//!
//! The world rules over time are on: fluids and item entities (fluid.rs) and redstone with pistons (redstone.rs); every cell they change goes
//! to the clients on the tick it changes. One tick runs in vanilla's order (level.rs, `Server::tick`): block ticks, fluid ticks, (random
//! ticks: not yet), block events, entities, one block-entity ticker list (moving pistons and furnaces in the order they were made; hoppers
//! and the other ticking block entities hold a place in it but do nothing yet), then the players. Dispensers fire and containers tell their
//! comparators inside the step that changes them.
//!
//! Files: mod.rs (the loop, players' lifecycle, health, the clock, the client's copy of the slots), world.rs (setblock, fill, clone, block tests,
//! the sky), commands.rs (the other commands and `execute`), dig.rs (digging), place.rs (using an item on a block: menus, toggles, beds,
//! placement, buckets, flint and steel, portals), items.rs (items with components, SNBT), players.rs (the player), containers.rs (menus and
//! clicks), craft.rs (crafting results, furnaces), entities.rs (item entities and their packets, redstone's effects, comparator readings),
//! food.rs (FoodData, exhaustion, eating), tracking.rs (players seeing each other).
mod commands; mod containers; mod craft; mod dig; mod entities; mod food; mod items; mod tracking; mod place; mod players; mod world;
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
pub fn load_regions(dir: &str, d: &Data, cx: i32, cz: i32, r: i32) -> Result<Tile, String> {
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
            if let Ok(Some(root)) = reg.chunk_nbt(lx, lz) { chunks[(z * w + x) as usize] = chunk_sections(&root, d, &mut unknown); }
        }
    } }
    Ok(Tile { name: dir.to_string(), site: [cx * 16 + 8, 64, cz * 16 + 8], cx0: cx - r, cz0: cz - r, w, h, chunks })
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
    pub rules: HashMap<String, String>,
    /// Item and block tags (minecraft:logs -> names) from the front end's capture of the server's `tags` packet.
    pub item_tags: HashMap<String, Vec<String>>, pub block_tags: HashMap<String, Vec<String>>,
    pub objectives: HashMap<String, String>, pub scores: HashMap<(String, String), i64>, pub entity_tags: HashSet<(String, String)>,
    pub forced: HashSet<(i32, i32)>,
    /// The stack (with its components) of each item entity of fluid.rs, and the position and motion its clients were last sent.
    pub ent_items: HashMap<u32, Item>, sent_ents: HashMap<u32, ([f64; 3], [f64; 3])>,
    /// The comparator reading of every non-empty container (redstone.rs reads it through `Rs.container_signal`); `be_dirty`: Items changed.
    signals: Rc<RefCell<HashMap<[i32; 3], i32>>>, be_dirty: bool,
    /// Furnaces at work.
    furn: HashMap<[i32; 3], craft::Furn>,
    pub rng: u64,
    /// `tick freeze`: the level stops (no world clocks, no game time), the players keep ticking (TickRateManager).
    pub frozen: bool,
    /// The server's tick count (MinecraftServer.tickCount): runs on while frozen; ServerPlayerGameMode counts digs on it.
    pub now: i64,
}

impl Server {
    pub fn new(d: Rc<Data>, mut s: Sim) -> Server {
        // the world rules over time (the RL `run` mode leaves both off)
        // the world rules over time (SIM_FLUIDS=0 / SIM_REDSTONE=0 switch one off, to find which rule a divergence comes from)
        s.fluids = std::env::var("SIM_FLUIDS").map_or(true, |v| v != "0"); s.redstone = std::env::var("SIM_REDSTONE").map_or(true, |v| v != "0");
        let signals: Rc<RefCell<HashMap<[i32; 3], i32>>> = Rc::default();
        let read = signals.clone();
        s.rs.container_signal = Some(Box::new(move |p| read.borrow().get(&p).copied().unwrap_or(0)));
        let rules = [("keepInventory", "false"), ("doDaylightCycle", "true"), ("doMobSpawning", "true"), ("naturalRegeneration", "true"), ("sendCommandFeedback", "true"), ("logAdminCommands", "true"),
            ("doTileDrops", "true"), ("doWeatherCycle", "true"), ("fallDamage", "true"), ("spawnRadius", "10"), ("randomTickSpeed", "3"), ("doImmediateRespawn", "false"), ("commandBlockOutput", "true"), ("mobGriefing", "true"), ("doFireTick", "true"), ("announceAdvancements", "true")]
            .iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Server { d, s, players: vec![], next_eid: 100, bes: HashMap::new(), out: vec![], day: 6000, daylight: true, spawn: [8.0, f64::NAN, 8.0], difficulty: 2, seed: "0".into(), rules,
            item_tags: HashMap::new(), block_tags: HashMap::new(), objectives: HashMap::new(), scores: HashMap::new(), entity_tags: HashSet::new(), forced: HashSet::new(),
            ent_items: HashMap::new(), sent_ents: HashMap::new(), signals, be_dirty: false, furn: HashMap::new(), rng: 0x9E3779B97F4A7C15, frozen: false, now: 0 }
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
        let (_, n) = container_of(&self.name_at(c))?;
        self.be_dirty = true;
        if !self.bes.contains_key(&c) { crate::redstone::register_ticker(&mut self.s, c); }
        let v = self.bes.entry(c).or_insert_with(|| vec![None; n]);
        if v.len() != n { *v = vec![None; n]; }
        Some(v)
    }
    /// Clearable.tryClear / removeBlockEntity: the block at `c` is replaced.
    pub fn drop_be(&mut self, c: [i32; 3]) -> Vec<Slot> { self.be_dirty = true; self.furn.remove(&c); self.bes.remove(&c).unwrap_or_default() }

    // ---- the clock ----
    /// One game tick (MinecraftServer.tickServer -> tickChildren): the time to every player every 20 ticks (synchronizeTime, before the level
    /// ticks, so with the previous tick's times); ServerLevel.tick step by step (level.rs: tickTime with the day time, block ticks, fluid
    /// ticks, block events, entities, block entities), each step's drops, dispensers and container readings handled before the next, the
    /// server's own block-entity tickers (furnaces) at their place in the list; then the players (ServerPlayer.doTick).
    fn tick(&mut self) {
        self.now += 1;
        if self.now % 20 == 0 { let t = J::o(vec![("age", J::nums(&[0.0, self.s.tick as f64])), ("time", J::nums(&[0.0, self.day as f64]))]); for pi in 0..self.players.len() { self.send(pi, "update_time", t.clone()); } }
        if !self.frozen {
            let mut ev = vec![];
            // the simulator's own RL body has no part in serve: kept alive, or its clock would stop on its death
            self.s.dead = false; self.s.hp = 20.0; self.s.air = 300.0; self.s.food = 20.0;
            // ServerLevel.tickTime: the day time moves with the game time, before the block ticks
            if self.daylight && self.rules.get("doDaylightCycle").map_or(true, |v| v == "true") { self.day += 1; }
            crate::level::begin(&mut self.s);
            while let Some(step) = crate::level::next(&mut self.s) {
                if let crate::level::Step::Ticker(p) = step { self.tick_block_entity(p); }
                self.effects();
                self.refresh_signals();
            }
            self.s.body_clock(1, &mut ev);
            self.track_items();
        }
        self.pick_up();
        for pi in 0..self.players.len() {
            if self.players[pi].dead { continue; }
            self.delayed_destroy(pi);
            // Player.aiStep on Peaceful: a heart every 20 ticks, a food point every 10 (naturalRegeneration)
            if self.difficulty == 0 && self.rules.get("naturalRegeneration").map_or(true, |v| v == "true") {
                let p = &mut self.players[pi];
                if p.hp < 20.0 && self.now % 20 == 0 { p.hp = (p.hp + 1.0).min(20.0); }
                if p.food < 20 && self.now % 10 == 0 { p.food += 1; }
            }
            // LivingEntity.tick -> updatingUsingItem, then Player.tick -> FoodData.tick
            self.eat_tick(pi);
            self.food_tick(pi);
            if self.players[pi].dead { continue; }
            self.check_menu(pi);
            self.health(pi);
        }
        self.track_players();
    }
    /// ServerPlayer.sendHealth: update_health when health, food or saturation changed.
    fn health(&mut self, pi: usize) {
        let p = &mut self.players[pi];
        let now = (p.hp, p.food, p.sat);
        if now == p.sent_health { return; }
        p.sent_health = now;
        self.send(pi, "update_health", J::o(vec![("health", J::n(now.0)), ("food", J::n(now.1)), ("foodSaturation", J::n(now.2))]));
    }

    // ---- players ----
    fn join(&mut self, name: &str) -> usize {
        if let Some(pi) = self.pidx(name) { self.players.remove(pi); }
        let eid = self.next_eid; self.next_eid += 1;
        self.players.push(Player::new(name, eid));
        let pi = self.players.len() - 1;
        let sp = self.world_spawn();
        self.send(pi, "spawn_position", J::o(vec![("location", J::o(vec![("x", J::n(sp[0].floor())), ("y", J::n(sp[1].floor())), ("z", J::n(sp[2].floor()))])), ("angle", J::n(0))]));
        self.send(pi, "difficulty", J::o(vec![("difficulty", J::n(self.difficulty as f64)), ("difficultyLocked", J::Bool(false))]));
        // PlayerList.placeNewPlayer: the selected hotbar slot (ClientboundSetCarriedItemPacket)
        let held = self.players[pi].held;
        self.send(pi, "held_item_slot", J::o(vec![("slot", J::n(held as f64))]));
        self.info_join(pi);
        self.full_state(pi);
        self.teleport(pi, sp[0], sp[1], sp[2], Some(0.0), Some(0.0));
        self.pair_items(pi);
        let t = J::o(vec![("age", J::nums(&[0.0, self.s.tick as f64])), ("time", J::nums(&[0.0, self.day as f64]))]);
        self.send(pi, "update_time", t);
        self.health(pi);
        pi
    }
    /// The world spawn: SIM_SPAWN (the real server's for the seed), its y on the top block when not given (ServerPlayer.adjustSpawnLocation
    /// spreads players within spawnRadius at random; here the spawn itself, so runs are reproducible).
    pub fn world_spawn(&self) -> [f64; 3] {
        let (x, z) = (self.spawn[0].floor() as i32, self.spawn[2].floor() as i32);
        let y = if self.spawn[1].is_finite() { self.spawn[1] } else { self.top(x, z) as f64 };
        [x as f64 + 0.5, y, z as f64 + 0.5]
    }
    /// The first cell above the highest block with a collision box (Heightmap MOTION_BLOCKING, near enough for the spawn).
    pub fn top(&self, x: i32, z: i32) -> i32 {
        let mut y = MINY + HEIGHT - 1;
        while y > MINY && self.s.blk(x, y, z).map_or(true, |b| { let k = self.d.block(b).kind; matches!(k, Kind::Air | Kind::Passable | Kind::Climb) }) { y -= 1; }
        y + 1
    }
    /// ServerPlayer.teleportTo: the position packet; moves are ignored until the client confirms it (awaitingPositionFromClient).
    pub fn teleport(&mut self, pi: usize, x: f64, y: f64, z: f64, yaw: Option<f64>, pitch: Option<f64>) {
        let p = &mut self.players[pi];
        p.pos = [x, y, z]; p.fall = 0.0;
        if let Some(v) = yaw { p.yaw = v; } if let Some(v) = pitch { p.pitch = v; }
        let id = p.next_tp; p.next_tp += 1; p.tp_wait = Some(id);
        let (yw, pt) = (p.yaw, p.pitch);
        self.send(pi, "position", J::o(vec![("x", J::n(x)), ("y", J::n(y)), ("z", J::n(z)), ("yaw", J::n(yw)), ("pitch", J::n(pt)), ("flags", J::n(0)), ("teleportId", J::n(id))]));
    }
    /// handleMovePlayer: the client's position, look and ground flag, then the fall (ServerPlayer.doCheckFallDamage -> Entity.checkFallDamage).
    fn moved(&mut self, pi: usize, q: &J) {
        if self.players[pi].tp_wait.is_some() || self.players[pi].dead { return; }
        let old_y = self.players[pi].pos[1];
        let (from, was_ground) = (self.players[pi].pos, self.players[pi].ground);
        {
            let p = &mut self.players[pi];
            if !q.get("x").is_null() { p.pos = [q.get("x").f(), q.get("y").f(), q.get("z").f()]; }
            if !q.get("yaw").is_null() { p.yaw = q.get("yaw").f(); p.pitch = q.get("pitch").f(); }
            if !q.get("ground").is_null() { p.ground = q.get("ground").b(); }
        }
        self.move_exhaustion(pi, from, was_ground);
        let p = &self.players[pi];
        let (pos, ground, gm) = (p.pos, p.ground, p.gm);
        if gm == 1 || gm == 3 { self.players[pi].fall = 0.0; return; }
        let dy = pos[1] - old_y;
        let feet = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
        let at = |s: &Server, c: [i32; 3]| s.name_at(c);
        // touching water (Entity.updateInWaterStateAndDoWaterCurrentPushing), a climbable block (LivingEntity.onClimbable) or a cobweb
        // (makeStuckInBlock) resets the fall
        let (f0, f1) = (at(self, feet), at(self, [feet[0], feet[1] + 1, feet[2]]));
        let wet = |n: &str, c: [i32; 3]| n == "water" || n == "bubble_column" || self.s.blk(c[0], c[1], c[2]).map_or(false, |b| self.d.prop(b, "waterlogged") == Some("true"));
        if wet(&f0, feet) || wet(&f1, [feet[0], feet[1] + 1, feet[2]]) || crate::sim::shapeless_climb(&f0) || matches!(f0.as_str(), "ladder" | "scaffolding" | "cobweb" | "powder_snow") { self.players[pi].fall = 0.0; }
        if ground {
            let fall = self.players[pi].fall;
            self.players[pi].fall = 0.0;
            if fall > 0.0 && self.rules.get("fallDamage").map_or(true, |v| v == "true") {
                // Block.fallOn of the block under the feet (Entity.getOnPosLegacy: 0.2 below): slime takes all (unless sneaking), hay and honey
                // 0.2, beds 0.5; LivingEntity.calculateFallDamage = ceil((fall - safe_fall_distance 3) * multiplier)
                let under = at(self, [feet[0], (pos[1] - 0.2).floor() as i32, feet[2]]);
                let mult = match under.as_str() { "slime_block" if !self.players[pi].sneak => 0.0, "hay_block" | "honey_block" => 0.2, n if n.ends_with("_bed") => 0.5, "pointed_dripstone" => 2.0, "powder_snow" => 0.0, _ => 1.0 };
                let dmg = ((fall - 3.0) * mult).ceil();
                if dmg > 0.0 { self.hurt(pi, dmg, "fall"); }
            }
        } else if dy < 0.0 { self.players[pi].fall -= dy; }
        // the void: 4 a tick below the world (Entity.checkBelowWorld -> onBelowWorld)
        if pos[1] < (MINY - 64) as f64 { self.hurt(pi, 4.0, "outOfWorld"); }
    }
    /// LivingEntity.hurt (no armour, no protection: falls bypass armour).
    pub fn hurt(&mut self, pi: usize, amount: f64, _cause: &str) {
        let p = &mut self.players[pi];
        if p.dead || p.gm == 1 || p.gm == 3 { return; }
        p.hp = (p.hp - amount).max(0.0);
        if p.hp <= 0.0 { self.die(pi); } else { self.health(pi); }
    }
    /// ServerPlayer.die: health 0 (the client's death screen; mineflayer emits `death` and sends the respawn), deathCount scores, the pack
    /// dropped (keepInventory false: Inventory.dropAll), the open menu closed.
    pub fn die(&mut self, pi: usize) {
        self.close_menu(pi, true);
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
        self.health(pi);
        self.sync(pi);
    }
    /// handleClientCommand(PERFORM_RESPAWN) -> PlayerList.respawn: the respawn point (a bed: BedBlock.findStandUpPosition; a forced point
    /// from the spawnpoint command where a body fits), else the world spawn with "block.minecraft.spawn.not_valid"; a new inventory menu.
    fn respawn(&mut self, pi: usize) {
        if !self.players[pi].dead { return; }
        let mut at = None;
        if let Some((c, _, forced)) = self.players[pi].spawn {
            let n = self.name_at(c);
            if n.ends_with("_bed") { at = self.stand_up(c); }
            else if forced && self.fits(c) { at = Some([c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5]); }
            if at.is_none() { self.players[pi].spawn = None; self.say(pi, "block.minecraft.spawn.not_valid", "You have no home bed or charged respawn anchor, or it was obstructed", false); }
        }
        let [x, y, z] = at.unwrap_or_else(|| self.world_spawn());
        let p = &mut self.players[pi];
        p.dead = false; p.hp = 20.0; p.food = 20; p.sat = 5.0; p.exh = 0.0; p.food_timer = 0; p.sprint = false; p.fall = 0.0; p.sneak = false; p.sent_health = (-1.0, -1, -1.0);
        p.inv_state = 0; p.inv_remote = vec![None; 46]; p.inv_rcarried = None; p.counter = 0;
        let gm = p.gm;
        self.send(pi, "respawn", J::o(vec![("gamemode", J::n(gm))]));
        self.teleport(pi, x, y, z, None, None);
        self.health(pi);
        self.full_state(pi);
        let sp = self.world_spawn();
        self.send(pi, "spawn_position", J::o(vec![("location", J::o(vec![("x", J::n(sp[0].floor())), ("y", J::n(sp[1].floor())), ("z", J::n(sp[2].floor()))])), ("angle", J::n(0))]));
    }
    /// Can a player stand with the feet in `c` (no collision in the cell and the one above, no fluid)?
    pub fn fits(&self, c: [i32; 3]) -> bool {
        (0..2).all(|k| self.s.blk(c[0], c[1] + k, c[2]).map_or(false, |b| { let bl = self.d.block(b); matches!(bl.kind, Kind::Air | Kind::Passable) }))
    }
    /// BedBlock.findStandUpPosition: a free cell around the foot and the head, then on top of the bed.
    fn stand_up(&self, c: [i32; 3]) -> Option<[f64; 3]> {
        let b = self.s.blk(c[0], c[1], c[2])?;
        let facing = self.d.prop(b, "facing").unwrap_or("north").to_string();
        let foot = self.d.prop(b, "part") == Some("foot");
        let f = place::DIRS.iter().find(|d| d.0 == facing).map(|d| d.1).unwrap_or([0, 0, -1]);
        let other = if foot { [c[0] + f[0], c[1], c[2] + f[2]] } else { [c[0] - f[0], c[1], c[2] - f[2]] };
        for base in [c, other] { for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
            for dy in [0, -1, 1] { let q = [base[0] + dx, base[1] + dy, base[2] + dz]; if self.fits(q) && self.solid(q[0], q[1] - 1, q[2]) { return Some([q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5]); } }
        } }
        if self.fits([c[0], c[1] + 1, c[2]]) { Some([c[0] as f64 + 0.5, c[1] as f64 + 0.5625, c[2] as f64 + 0.5]) } else { None }
    }

    pub fn handle(&mut self, q: &J) -> J {
        let i = |k: &str| q.get(k).i() as i32;
        let pi = self.pidx(q.get("p").s());
        let mut extra: Vec<(&str, J)> = vec![];
        match q.get("op").s() {
            "chunk" => {
                let (cx, cz) = (i("cx"), i("cz"));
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
            "spawn" => { self.spawn = [q.get("x").f(), if q.get("y").is_null() { f64::NAN } else { q.get("y").f() }, q.get("z").f()]; if !q.get("seed").is_null() { self.seed = q.get("seed").s().to_string(); } }
            "tick" => { for _ in 0..q.get("n").i().max(1) { self.tick(); } }
            "cmd" => { let o = self.command(q.get("line").s()); extra.push(("out_text", J::st(&o))); }
            "join" => { let p = self.join(q.get("p").s()); extra.push(("eid", J::n(self.players[p].eid))); }
            "leave" => if let Some(p) = pi { self.close_menu(p, false); self.info_leave(p); self.players.remove(p); },
            op => {
                let Some(p) = pi else { return J::o(vec![("error", J::st(&format!("{}: no player {}", op, q.get("p").s())))]) };
                match op {
                    "move" => self.moved(p, q),
                    "confirm" => { if self.players[p].tp_wait == Some(i("tp")) { self.players[p].tp_wait = None; } }
                    // handleSetCarriedItem: a new slot stops the item in use
                    "held" => { let s = i("slot"); if (0..9).contains(&s) { if self.players[p].held != s as usize { self.players[p].using = None; } self.players[p].held = s as usize; } }
                    // ServerboundPlayerCommandPacket: 0 press shift, 1 release, 3 start sprinting, 4 stop
                    "action" => match i("a") { 0 => { self.players[p].sneak = true; self.sneak_meta(p); } 1 => { self.players[p].sneak = false; self.sneak_meta(p); } 3 => self.players[p].sprint = true, 4 => self.players[p].sprint = false, _ => {} },
                    "dig" => self.dig_action(p, q),
                    "use_on" => self.use_on(p, q),
                    // ServerboundUseItemPacket carries the look (handleUseItem: absRotateTo when it differs)
                    "use" => {
                        if !q.get("yaw").is_null() { self.players[p].yaw = q.get("yaw").f(); self.players[p].pitch = q.get("pitch").f(); }
                        self.use_item(p, q.get("hand").i() as usize); self.ack(p, q);
                    }
                    "click" => self.click(p, q),
                    "close" => { if self.players[p].open.as_ref().map_or(false, |o| o.id as i64 == q.get("win").i()) { self.close_menu(p, false); } }
                    "respawn" => self.respawn(p),
                    "creative" => {
                        // handleSetCreativeModeSlot: slots 1..45 of the inventory menu, in creative only
                        let s = i("slot");
                        if self.players[p].creative() && (1..46).contains(&s) { self.players[p].inv[s as usize] = Item::from_json(q.get("item")); }
                    }
                    o => return J::o(vec![("error", J::st(&format!("unknown op {}", o)))]),
                }
            }
        }
        // what the request set off: redstone's drops and dispensers, the comparators' readings, the item entities' packets
        self.effects();
        self.refresh_signals();
        self.effects();
        self.flush_items();
        // The vanilla order of a tick (MinecraftServer.tickChildren, every packet held by suspendFlushing until the tick's end):
        //   ServerLevel.tick -> ServerChunkCache.tick -> ChunkHolder.broadcastChanges: every block changed since the last tick, to every client of
        //     the chunk (this answer's `changes`, which the front end delivers before `out`): a placement's cell, a dig's air, a setblock;
        //   ServerPlayer.tick -> containerMenu.broadcastChanges: the slots that differ from the client's copy (a placement's used item, a dig's
        //     drops, give and clear), each with the next state id;
        //   ServerGamePacketListenerImpl.tick: the block-change acknowledgement.
        // A packet's handler sends only what vanilla sends at once: handleUseItemOn's two block updates, a refused dig's block update, a click's
        // answer (handleContainerClick); its block changes wait in the journal for the next tick.
        let tick = q.get("op").s() == "tick";
        if tick { for p in 0..self.players.len() { self.sync(p); self.acks(p); } }
        let changes = if tick { self.changes() } else { J::Arr(vec![]) };
        let mut v = vec![("changes", changes), ("out", J::Arr(std::mem::take(&mut self.out)))];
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
    let mut i = 0;
    while i < args.len() {
        let v = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() { "--regions" => regions = v, "--trace" => trace = v, "--cx" => cx = v.parse().unwrap_or(0), "--cz" => cz = v.parse().unwrap_or(0), "--r" => r = v.parse().unwrap_or(16), "--data" => data = v, _ => {} }
        i += 2;
    }
    if !std::path::Path::new(&data).exists() { data = "tools/sim/data/data-1.21.1.json".into(); }
    let d = Rc::new(Data::from_file(&data)?);
    let srv = open(d, &regions, &trace, cx, cz, r)?;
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
    } else { (Rc::new(load_regions(regions, &d, cx, cz, r)?), HashMap::new()) };
    let mut s = Sim::new(d.clone(), tile, 1);
    s.vine = vine;
    s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
    let mut srv = Server::new(d, s);
    srv.spawn = [cx as f64 * 16.0 + 8.0, f64::NAN, cz as f64 * 16.0 + 8.0];
    Ok(srv)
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
        let tile = Rc::new(Tile { name: "t".into(), site: [0, 64, 0], cx0: -1, cz0: -1, w: 3, h: 3, chunks });
        let mut s = Sim::new(d.clone(), tile, 1);
        s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
        let mut srv = Server::new(d, s);
        srv.spawn = [0.5, 64.0, 0.5];
        srv.handle(&json::parse(r#"{"op":"join","p":"A"}"#).unwrap());
        srv.handle(&json::parse(r#"{"op":"confirm","p":"A","tp":1}"#).unwrap());
        srv
    }
    pub fn q(s: &mut Server, line: &str) -> J { s.handle(&json::parse(line).unwrap()) }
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
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":100,"z":0.5,"ground":false}"#);
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":70,"z":0.5,"ground":false}"#);
        q(&mut s, r#"{"op":"move","p":"A","x":0.5,"y":64,"z":0.5,"ground":true}"#);
        assert!(s.players[0].dead);
        assert_eq!(cmd(&mut s, "scoreboard players get A d"), "A has 1 [d]");
        assert!(s.players[0].inv.iter().all(|x| x.is_none()));
        let a = q(&mut s, r#"{"op":"respawn","p":"A"}"#);
        assert!(!s.players[0].dead && s.players[0].hp == 20.0);
        assert_eq!(s.players[0].pos, [3.5, 64.0, 3.5]);
        assert!(a.get("out").arr().iter().any(|p| p.at(1).s() == "respawn"));
    }
}
