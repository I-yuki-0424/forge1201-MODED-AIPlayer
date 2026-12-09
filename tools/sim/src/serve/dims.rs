//! The dimensions (unit U16): the Nether and the End as levels of their own next to the overworld (MinecraftServer.levels), and the travel
//! between them (ServerPlayer.changeDimension, PlayerList.respawn, TeleportCommand, `execute in`).
//!
//! A level is the per-level part of the server (the Sim with its blocks, ticks, light, POI and weather, the block entities, the item
//! entities and falling blocks, the mobs (with the dragon fight in the End), the forced chunks, the random sequences and structures, the
//! entity sections) and its players. The server works on one level at a time, the active one, in its own fields as before; the others
//! are parked (`Dims.parked`, each a Server holding only its level's fields) and swapped in to run (`with_level`). A world with only one
//! level never parks anything and runs exactly as before (the same packets, the same draws): the other levels are made only when the
//! world folder holds DIM-1 / DIM1 regions (`dims_open`) or something travels there (a portal, `execute in`, a respawn).
//!
//! MinecraftServer.tickChildren: every level in order (overworld, the nether, the end), each with synchronizeTime every 20 ticks before its
//! ServerLevel.tick; only the overworld runs tickTime (the others read its game and day time: DerivedLevelData); then the connections.
//! A level whose dimension type has a fixed time (the nether 18000, the end 6000) reads that for its sky (DimensionType.timeOfDay).
//! Players belong to one level: packets of a level go to its players only; requests naming a player run in the player's level.
//!
//! The DimensionType of each level (data/minecraft/dimension_type): the overworld with sky light, natural, scale 1, y -64..320; the nether
//! no sky light, a ceiling, ultraWarm (water evaporates, lava ticks every 10 and flows 7: fluid.rs `nether`), scale 8, y 0..256 with a
//! logical height of 128, fixed time 18000; the end no sky light, fixed time 6000, y 0..256.
//!
//! Differences: the levels share the tile format (y -64..320) whatever their dimension type's height; a level made without saved regions is
//! generated where needed (wgen.rs, unit W6; air without world generation); the tab list and the commands' `@a` see the players of every level only inside a command; mobs and
//! items do not travel (only players); the other differences are in docs/proposed/fabric-engine/unit-U16.md.
use super::players::Player;
use super::Server;
use crate::json::J;
use std::collections::{HashMap, HashSet};

pub const OVERWORLD: u8 = 0;
pub const NETHER: u8 = 1;
pub const END: u8 = 2;
/// The level keys (ResourceKey<Level>).
pub const KEYS: [&str; 3] = ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"];
/// The dimension types' ids in the client's registry (minecraft:overworld, overworld_caves, the_end, the_nether in registry order).
pub const TYPE_IDS: [i32; 3] = [0, 3, 2];
/// The level folder of each dimension under the world folder (DimensionType.getStorageFolder).
pub const FOLDERS: [&str; 3] = ["", "DIM-1", "DIM1"];

/// A dimension argument (DimensionArgument): overworld, the_nether, the_end with or without the namespace.
pub fn parse(s: &str) -> Option<u8> {
    match s.trim_start_matches("minecraft:") { "overworld" => Some(OVERWORLD), "the_nether" => Some(NETHER), "the_end" => Some(END), _ => None }
}

/// The DimensionType of a level (vanilla's data pack values).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DimType {
    pub fixed_time: Option<i64>, pub sky: bool, pub ceiling: bool, pub ultrawarm: bool, pub natural: bool, pub scale: f64,
    pub bed_works: bool, pub anchor_works: bool, pub min_y: i32, pub height: i32, pub logical: i32,
}
pub fn dim_type(d: u8) -> DimType {
    match d {
        NETHER => DimType { fixed_time: Some(18000), sky: false, ceiling: true, ultrawarm: true, natural: false, scale: 8.0, bed_works: false, anchor_works: true, min_y: 0, height: 256, logical: 128 },
        END => DimType { fixed_time: Some(6000), sky: false, ceiling: false, ultrawarm: false, natural: false, scale: 1.0, bed_works: false, anchor_works: false, min_y: 0, height: 256, logical: 256 },
        _ => DimType { fixed_time: None, sky: true, ceiling: false, ultrawarm: false, natural: true, scale: 1.0, bed_works: true, anchor_works: false, min_y: -64, height: 384, logical: 384 },
    }
}
/// DimensionType.getTeleportationScale(from, to): from's coordinate scale over to's.
pub fn teleportation_scale(from: u8, to: u8) -> f64 { dim_type(from).scale / dim_type(to).scale }
/// Level.getMaxBuildHeight / min(maxBuild, minBuild + logicalHeight) - 1 (PortalForcer's top).
pub fn portal_top(d: u8) -> i32 { let t = dim_type(d); (t.min_y + t.height).min(t.min_y + t.logical) - 1 }

/// The portal a PortalProcessor stands in (the Portal block).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalKind { Nether, End, Gateway }

/// Entity.portalProcess (PortalProcessor: the portal, its entry cell, portalTime, insidePortalThisTick) and Entity.portalCooldown.
#[derive(Clone, Debug, Default)]
pub struct Portal { pub kind: Option<PortalKind>, pub entry: [i32; 3], pub time: i32, pub inside: bool, pub cooldown: i32 }

/// The server's levels and the travel state of its players.
#[derive(Default)]
pub struct Dims {
    /// The active level's dimension.
    pub dim: u8,
    /// The other levels (each a Server holding that level's fields; its `dims.dim` names it).
    pub parked: Vec<Box<Server>>,
    /// The world folder and the window of chunks loaded around a centre (cx, cz, r) of the first level.
    pub root: String, pub center: (i32, i32, i32),
    /// Each player's portal processor and cooldown, by entity id.
    pub portal: HashMap<i32, Portal>,
    /// During a command that sees every level: each player's level by entity id (the players are all in the active level's list).
    pub merged: Option<HashMap<i32, u8>>, pub in_cmd: bool,
    /// The players whose connection tick ran this request in another level (they moved), and the players who won the game (the credits:
    /// ServerPlayer.wonGame) or have seen them (seenCredits).
    pub conn_done: HashSet<i32>, pub won: HashSet<i32>, pub seen_credits: HashSet<i32>,
    /// The end gateways' block entities by level and cell (portal.rs).
    pub gateways: HashMap<(u8, [i32; 3]), super::portal::Gateway>,
    /// Mobs that went through a portal this tick: (the level left, the mob as it was, the portal, the cell entered).
    pub mob_moves: Vec<(u8, super::mob::Mob, PortalKind, [i32; 3])>,
}

impl Server {
    // ---- the levels ----
    /// The dimensions of every level, in vanilla's order (overworld, nether, end).
    pub fn level_dims(&self) -> Vec<u8> { let mut v: Vec<u8> = std::iter::once(self.dims.dim).chain(self.dims.parked.iter().map(|l| l.dims.dim)).collect(); v.sort(); v }
    pub fn has_level(&self, d: u8) -> bool { self.dims.dim == d || self.dims.parked.iter().any(|l| l.dims.dim == d) }
    /// The parked level of a dimension (read only).
    pub fn level(&self, d: u8) -> Option<&Server> { if self.dims.dim == d { Some(self) } else { self.dims.parked.iter().find(|l| l.dims.dim == d).map(|b| b.as_ref()) } }
    /// Exchanges the active level with the parked one at `i` (the players too unless a command sees them all).
    fn swap_slot(&mut self, i: usize) {
        if i >= self.dims.parked.len() { return; }
        let mut o = self.dims.parked.remove(i);
        std::mem::swap(&mut self.s, &mut o.s);
        std::mem::swap(&mut self.bes, &mut o.bes);
        std::mem::swap(&mut self.ent_items, &mut o.ent_items);
        std::mem::swap(&mut self.sent_ents, &mut o.sent_ents);
        std::mem::swap(&mut self.sent_falling, &mut o.sent_falling);
        std::mem::swap(&mut self.signals, &mut o.signals);
        std::mem::swap(&mut self.be_dirty, &mut o.be_dirty);
        std::mem::swap(&mut self.furn, &mut o.furn);
        std::mem::swap(&mut self.hop, &mut o.hop);
        std::mem::swap(&mut self.forced, &mut o.forced);
        std::mem::swap(&mut self.ents, &mut o.ents);
        std::mem::swap(&mut self.saved, &mut o.saved);
        std::mem::swap(&mut self.player_sections, &mut o.player_sections);
        std::mem::swap(&mut self.obj_sent, &mut o.obj_sent);
        if self.dims.merged.is_none() { std::mem::swap(&mut self.players, &mut o.players); }
        std::mem::swap(&mut self.wgen, &mut o.wgen);
        std::mem::swap(&mut self.w10, &mut o.w10);                              // unit W11: each level follows its players with its own state
        std::mem::swap(&mut self.dims.dim, &mut o.dims.dim);
        self.dims.parked.insert(i, o);
    }
    /// Makes the level of `d` the active one; false when there is none.
    pub fn swap_to(&mut self, d: u8) -> bool {
        if self.dims.dim == d { return true; }
        match self.dims.parked.iter().position(|l| l.dims.dim == d) { Some(i) => { self.swap_slot(i); true } None => false }
    }
    /// Runs `f` with the level of `d` active, then makes the level active before it active again. None when there is no such level.
    pub fn with_level<R>(&mut self, d: u8, f: impl FnOnce(&mut Server) -> R) -> Option<R> {
        let home = self.dims.dim;
        if !self.swap_to(d) { return None; }
        let r = f(self);
        self.swap_to(home);
        Some(r)
    }

    /// The world folder behind `regions` (the region folder of the level the server was opened on): which dimension that level is, and the
    /// other dimensions whose regions are saved there, loaded now (MinecraftServer.createLevels makes every level at start; here only those
    /// with saved regions).
    pub fn dims_open(&mut self, regions: &str, cx: i32, cz: i32, r: i32) {
        let dir = std::path::Path::new(regions).parent().map(|p| p.display().to_string()).unwrap_or_default();
        let dim = if dir.ends_with("DIM1") { END } else if dir.ends_with("DIM-1") { NETHER } else { OVERWORLD };
        let root = if dim == OVERWORLD { dir } else { std::path::Path::new(&dir).parent().map(|p| p.display().to_string()).unwrap_or_default() };
        self.dims.dim = dim; self.dims.root = root; self.dims.center = (cx, cz, r);
        if dim != OVERWORLD || self.dims.root.is_empty() { return; }
        for d in [NETHER, END] { if has_regions(&self.region_dir(d)) { self.ensure_level(d); } }
    }
    fn region_dir(&self, d: u8) -> String {
        if self.dims.root.is_empty() { return String::new(); }
        if d == OVERWORLD { format!("{}/region", self.dims.root) } else { format!("{}/{}/region", self.dims.root, FOLDERS[d as usize]) }
    }
    /// The level of `d`, made when missing: from the saved regions, entities, random sequences and raids of its DIM folder within the
    /// window (centred on the first level's centre scaled by the coordinate scales; the End on its origin), else an empty level of air.
    /// The End's EndDragonFight from level.dat's Data.DragonFight, or a new one (ServerLevel's constructor).
    pub fn ensure_level(&mut self, d: u8) -> bool {
        if d > END { return false; }
        if self.has_level(d) { return true; }
        let (cx0, cz0, r) = self.dims.center;
        let first = self.level_dims().first().copied().unwrap_or(OVERWORLD);
        let k = teleportation_scale(first, d);
        let r = if d == END { r.max(7) } else { r };
        let (cx, cz) = if d == END { (0, 0) } else { (((cx0 * 16 + 8) as f64 * k).floor() as i32 >> 4, ((cz0 * 16 + 8) as f64 * k).floor() as i32 >> 4) };
        let dir = self.region_dir(d);
        let saved = has_regions(&dir);
        let d2 = self.d.clone();
        let (tile, biomes, disk, structs) = if saved { match super::load_regions_full(&dir, &d2, cx, cz, r) { Ok(x) => x, Err(_) => (empty_tile(&d2, &dir, cx, cz, r), Default::default(), crate::light::Disk::new(), Default::default()) } }
            else if self.wgen.is_some() { (unloaded_tile(&dir, cx, cz, r), Default::default(), crate::light::Disk::new(), Default::default()) }
            else { (empty_tile(&d2, &dir, cx, cz, r), Default::default(), crate::light::Disk::new(), Default::default()) };
        let mut s = crate::sim::Sim::new(d2.clone(), std::rc::Rc::new(tile), 1);
        s.rt.light.disk = disk;
        s.rt.light.no_sky = !dim_type(d).sky;
        s.fl.nether = dim_type(d).ultrawarm;
        s.hostile_scale = 0.0; s.tick = self.s.tick; s.journal = Some(vec![]);
        // the item entities' ids apart from the other levels' (the clients key them by id)
        s.next_id = 1 + (d as u32) * 0x0100_0000;
        let mut t = Server::new(d2, s);
        t.next_eid = self.next_eid; t.seed = self.seed.clone(); t.spawn = self.spawn; t.rules = self.rules.clone(); t.difficulty = self.difficulty; t.day = self.day;
        t.item_tags = self.item_tags.clone(); t.block_tags = self.block_tags.clone();
        t.ents.biomes = biomes;
        t.saved.structs = structs;
        if let Ok(v) = self.seed.trim().parse::<i64>() { t.set_world_seed(v); } else { t.saved.seqs = super::loot::Seqs::new(self.saved.seqs.world_seed); }
        if saved { t.open_saved(&dir, cx, cz, r); }
        // unit W6: the level generates the chunks its regions lack (wgen.rs) when the first level does
        if self.wgen.is_some() { let root = self.dims.root.clone(); t.gen_enable(&root, d); }
        if d == END && t.ents.boss.dragon.fight.is_none() { t.start_dragon_fight([0; 3]); }
        t.dims.dim = d;
        t.out.clear();
        self.next_eid = self.next_eid.max(t.next_eid);
        self.dims.parked.push(Box::new(t));
        true
    }

    // ---- the tick ----
    /// MinecraftServer.tickChildren over every level (`tick` when there is more than one): the first runs as the one level always did; each
    /// other gets the time packet with the first level's times, runs at the shared game time and its fixed day time, and does not move the clock.
    pub(super) fn tick_levels(&mut self) {
        // a player moved by a request before this tick has its connection tick in its new level
        self.dims.conn_done.clear();
        let order = self.level_dims();
        let first = order[0];
        let mut time = (0i64, 0i64);
        for d in order {
            self.with_level(d, |s| {
                if d == first { s.tick_level(true); time = (s.s.tick, s.day); return; }
                if s.now % 20 == 0 { let t = J::o(vec![("age", J::nums(&[0.0, time.0 as f64])), ("time", J::nums(&[0.0, time.1 as f64]))]); for pi in 0..s.players.len() { s.send(pi, "update_time", t.clone()); } }
                s.s.tick = if s.frozen { time.0 } else { time.0 - 1 };
                let real = s.day;
                if let Some(f) = dim_type(d).fixed_time { s.day = f; }
                s.tick_level(false);
                s.day = real;
                s.s.tick = time.0;
            });
        }
    }
    /// The rest of a request that ticked, for every level but the active one (the active one's is `handle`'s): what the tick set off, each
    /// player's broadcastChanges and connection tick (not twice for a player that moved in), and the level's block changes, as
    /// [[dimension, changes]].
    pub(super) fn dims_tick_tail(&mut self) -> J {
        let mut out = vec![];
        let home = self.dims.dim;
        for d in self.level_dims() {
            if d == home { continue; }
            self.with_level(d, |s| {
                s.lit_tnt(); s.effects(); s.refresh_signals(); s.effects(); s.flush_items();
                crate::poi::run_tasks(&mut s.s);
                for p in 0..s.players.len() { s.sync(p); }
                let mut p = 0;
                while p < s.players.len() {
                    if s.dims.conn_done.contains(&s.players[p].eid) { p += 1; continue; }
                    s.acks(p);
                    if s.conn_tick(p) { p += 1; }
                }
                out.push(J::Arr(vec![J::n(d as f64), s.changes()]));
            });
        }
        self.dims.conn_done.clear();
        J::Arr(out)
    }
    /// A request for another level: a player's (the level the player is in), `chunk` / `block` with a `dim`; `join` drops the name from the
    /// other levels first. None: the active level answers.
    pub(super) fn dims_route(&mut self, q: &J) -> Option<J> {
        let op = q.get("op").s();
        match op {
            "tick" | "cmd" | "tags" | "spawn" => None,
            "chunk" | "block" => {
                let d = dim_arg(q.get("dim"))?;
                if d == self.dims.dim { return None; }
                if !self.has_level(d) { return Some(J::o(vec![("cells", J::Null), ("s", J::n(-1))])); }
                let mut q2 = q.clone();
                if let J::Obj(v) = &mut q2 { v.retain(|(k, _)| k != "dim"); }
                self.with_level(d, |s| s.handle(&q2))
            }
            "join" => { let name = q.get("p").s().to_string(); for l in self.dims.parked.iter_mut() { l.players.retain(|p| p.name != name); } None }
            _ => {
                let name = q.get("p").s();
                if name.is_empty() || self.pidx(name).is_some() { return None; }
                let d = self.dims.parked.iter().find(|l| l.pidx(name).is_some())?.dims.dim;
                self.with_level(d, |s| s.handle(q))
            }
        }
    }

    // ---- the players ----
    /// The dimension of the player at `pi` (its level, or during a command that sees every level, the one it is in).
    pub fn player_dim(&self, pi: usize) -> u8 {
        let Some(p) = self.players.get(pi) else { return self.dims.dim };
        self.dims.merged.as_ref().and_then(|m| m.get(&p.eid).copied()).unwrap_or(self.dims.dim)
    }
    /// The level key of a player (the Dimension of its saved data).
    pub fn player_dim_key(&self, pi: usize) -> &'static str { KEYS[self.player_dim(pi) as usize] }
    /// ClientboundRespawnPacket's params: the game mode, and once there is more than one level the dimension (its key and type id), the
    /// data kept (0 nothing, 1 attributes, 2 metadata, 3 both) and the portal cooldown (CommonPlayerSpawnInfo).
    pub fn respawn_packet(&self, pi: usize, gm: u8, d: u8, keep: u8) -> J {
        let mut v = vec![("gamemode", J::n(gm as f64))];
        if !self.dims.parked.is_empty() || d != self.dims.dim {
            let cd = self.players.get(pi).and_then(|p| self.dims.portal.get(&p.eid)).map_or(0, |p| p.cooldown);
            v.push(("dimension", J::st(KEYS[d as usize]))); v.push(("dimensionType", J::n(TYPE_IDS[d as usize] as f64)));
            v.push(("copyMetadata", J::n(keep as f64))); v.push(("portalCooldown", J::n(cd as f64)));
        }
        J::o(v)
    }
    /// ServerPlayer.changeDimension to the level of `to` at `pos` (made when missing): within the same level the teleport alone; else the
    /// respawn packet (both kinds of data kept), the difficulty, the player off its level (removePlayerImmediately: gone from its viewers'
    /// screens), into the new one (setServerLevel, the teleport, addDuringTeleport), the abilities, PlayerList.sendLevelInfo (time, default
    /// spawn, weather, LEVEL_CHUNKS_LOAD_START), sendAllPlayerInfo (every slot, the selected slot), the active effects, then the
    /// transition's portal sound (level event 1032 to the player) and the health, food and experience sent again. True when the player
    /// left the active level.
    pub fn change_dimension(&mut self, pi: usize, to: u8, pos: [f64; 3], yaw: f64, pitch: f64, sound: bool) -> bool {
        self.change_dimension_with(pi, to, sound, move |_, _| (pos, yaw, pitch))
    }
    /// change_dimension with the position, yaw and pitch found in the new level (`dest` sees the player there at its index).
    pub fn change_dimension_with(&mut self, pi: usize, to: u8, sound: bool, dest: impl FnOnce(&mut Server, usize) -> ([f64; 3], f64, f64)) -> bool {
        if pi >= self.players.len() || !self.ensure_level(to) { return false; }
        let from = self.player_dim(pi);
        if from == to {
            let (pos, yaw, pitch) = dest(self, pi);
            self.conn_teleport(pi, pos[0], pos[1], pos[2], yaw, pitch);
            self.reset_position(pi);
            if sound { self.portal_sound(pi); }
            return false;
        }
        let gm = self.players[pi].gm;
        let r = self.respawn_packet(pi, gm, to, 3);
        self.send(pi, "respawn", r);
        let diff = self.difficulty as f64;
        self.send(pi, "difficulty", J::o(vec![("difficulty", J::n(diff)), ("difficultyLocked", J::Bool(false))]));
        self.ride_leave(pi);
        self.untrack(pi);
        let eid = self.players[pi].eid;
        { let p = &mut self.players[pi]; p.tracking.clear(); p.sent = None; p.dig = None; }
        self.player_sections.remove(&eid);
        self.dims.conn_done.insert(eid);
        if let Some(m) = self.dims.merged.as_mut() { m.insert(eid, to); }
        if self.dims.merged.is_some() {
            self.with_level(to, |s| { let (pos, yaw, pitch) = dest(s, pi); s.arrive(pi, pos, yaw, pitch, sound) });
            return false;
        }
        let p = self.players.remove(pi);
        self.with_level(to, |s| { s.players.push(p); let n = s.players.len() - 1; let (pos, yaw, pitch) = dest(s, n); s.arrive(n, pos, yaw, pitch, sound); });
        true
    }
    /// The new level's side of changeDimension (after the respawn packet).
    fn arrive(&mut self, pi: usize, pos: [f64; 3], yaw: f64, pitch: f64, sound: bool) {
        self.conn_teleport(pi, pos[0], pos[1], pos[2], yaw, pitch);
        self.reset_position(pi);
        let gm = self.players[pi].gm;
        let flags = match gm { 1 => 13, 3 => 7, _ => 0 };
        self.send(pi, "abilities", J::o(vec![("flags", J::n(flags)), ("flyingSpeed", J::n(0.05)), ("walkingSpeed", J::n(0.1))]));
        self.level_info(pi);
        self.full_state(pi);
        let held = self.players[pi].held;
        self.send(pi, "held_item_slot", J::o(vec![("slot", J::n(held as f64))]));
        self.send_effects(pi);
        if sound { self.portal_sound(pi); }
        self.players[pi].sent_health = (-1.0, -1, -1.0);
        self.pair_items(pi);
    }
    /// PlayerList.sendLevelInfo: the time, the default spawn, the weather while it rains, LEVEL_CHUNKS_LOAD_START.
    pub(super) fn level_info(&mut self, pi: usize) {
        let t = J::o(vec![("age", J::nums(&[0.0, self.s.tick as f64])), ("time", J::nums(&[0.0, self.day as f64]))]);
        self.send(pi, "update_time", t);
        let sp = self.world_spawn();
        self.send(pi, "spawn_position", J::o(vec![("location", J::o(vec![("x", J::n(sp[0].floor())), ("y", J::n(sp[1].floor())), ("z", J::n(sp[2].floor()))])), ("angle", J::n(0))]));
        self.weather_join(pi);
        self.send(pi, "game_state_change", J::o(vec![("reason", J::st("level_chunks_load_start")), ("gameMode", J::n(0))]));
    }
    /// PlayerList.sendActivePlayerEffects.
    pub(super) fn send_effects(&mut self, pi: usize) {
        let eid = self.players[pi].eid;
        let list: Vec<J> = self.players[pi].fx.list.iter().map(|i| J::o(vec![("entityId", J::n(eid)), ("effectId", J::n(i.eff.id())), ("amplifier", J::n(i.amp)), ("duration", J::n(i.dur)), ("flags", J::n(i.flags(false)))])).collect();
        for j in list { self.send(pi, "entity_effect", j); }
    }
    /// DimensionTransition.PLAY_PORTAL_SOUND: level event 1032 at the origin to the player.
    fn portal_sound(&mut self, pi: usize) {
        self.send(pi, "world_event", J::o(vec![("effectId", J::n(1032)), ("location", J::o(vec![("x", J::n(0)), ("y", J::n(0)), ("z", J::n(0))])), ("data", J::n(0)), ("global", J::Bool(false))]));
    }
    /// PlayerList.respawn's dimension: a dead player respawns in the overworld (its respawn dimension; anchors are not modelled), so one
    /// in another level moves there first; a player back from the End's credits respawns with everything kept. True when done here.
    pub(super) fn dims_respawn(&mut self, pi: usize) -> bool {
        let eid = self.players[pi].eid;
        if self.dims.won.remove(&eid) { self.credits_respawn(pi); return true; }
        if self.dims.dim == OVERWORLD || !self.has_level(OVERWORLD) { return false; }
        let p = self.players.remove(pi);
        self.with_level(OVERWORLD, |s| { s.players.push(p); let n = s.players.len() - 1; s.respawn_player(n); });
        true
    }
    /// PlayerList.respawn(player, true, CHANGED_DIMENSION) after the credits: the respawn point (or the world spawn) in the overworld with
    /// the inventory, health, food and effects kept; the respawn packet keeps the attributes (1).
    fn credits_respawn(&mut self, pi: usize) {
        if self.dims.dim != OVERWORLD && self.has_level(OVERWORLD) {
            let p = self.players.remove(pi);
            self.with_level(OVERWORLD, |s| { s.players.push(p); let n = s.players.len() - 1; s.credits_respawn(n); });
            return;
        }
        let plan = self.respawn_point(pi);
        let ([x, y, z], yaw) = match plan { Some((v, yaw)) => (v, Some(yaw)), None => (self.adjusted_spawn(pi), None) };
        let gm = self.players[pi].gm;
        { let p = &mut self.players[pi]; p.dead = false; p.fall = 0.0; p.sent_health = (-1.0, -1, -1.0); p.tracking.clear(); p.sent = None; }
        let r = self.respawn_packet(pi, gm, self.dims.dim, 1);
        self.send(pi, "respawn", r);
        self.teleport(pi, x, y, z, yaw, if yaw.is_some() { Some(0.0) } else { None });
        let sp = self.world_spawn();
        self.send(pi, "spawn_position", J::o(vec![("location", J::o(vec![("x", J::n(sp[0].floor())), ("y", J::n(sp[1].floor())), ("z", J::n(sp[2].floor()))])), ("angle", J::n(0))]));
        let diff = self.difficulty as f64;
        self.send(pi, "difficulty", J::o(vec![("difficulty", J::n(diff)), ("difficultyLocked", J::Bool(false))]));
        self.send(pi, "experience", J::o(vec![("experienceBar", J::n(0)), ("level", J::n(0)), ("totalExperience", J::n(0))]));
        self.send_effects(pi);
        self.level_info(pi);
        self.full_state(pi);
        self.pair_items(pi);
    }
    /// ServerPlayer.showEndCredits: off the level (its viewers lose it) waiting for the client's respawn; WIN_GAME the first time.
    pub(super) fn show_end_credits(&mut self, pi: usize) {
        self.ride_leave(pi);
        self.untrack(pi);
        let eid = self.players[pi].eid;
        if self.dims.won.insert(eid) {
            self.send(pi, "game_state_change", J::o(vec![("reason", J::st("win_game")), ("gameMode", J::n(0))]));
            self.dims.seen_credits.insert(eid);
        }
        self.players[pi].dead = true;
    }

    // ---- commands ----
    /// A command once there are other levels (or one may be made by `execute in`): every player is in the active level's list for the
    /// command's run (the selectors see every level), each tagged with its level; afterwards each goes back to its level.
    pub(super) fn dims_command(&mut self, line: &str) -> Option<String> {
        if self.dims.in_cmd { return None; }
        if self.dims.parked.is_empty() && !line.contains(" in ") { return None; }
        self.dims.in_cmd = true;
        let home = self.dims.dim;
        if !self.dims.parked.is_empty() { self.dims_merge(); }
        let o = self.command(line);
        self.swap_to(home);
        if self.dims.merged.is_some() { self.dims_unmerge(); }
        self.dims.in_cmd = false;
        Some(o)
    }
    fn dims_merge(&mut self) {
        if self.dims.merged.is_some() { return; }
        let mut of = HashMap::new();
        for p in &self.players { of.insert(p.eid, self.dims.dim); }
        for l in self.dims.parked.iter_mut() { let d = l.dims.dim; for p in l.players.drain(..) { of.insert(p.eid, d); self.players.push(p); } }
        self.dims.merged = Some(of);
    }
    fn dims_unmerge(&mut self) {
        let of = self.dims.merged.take().unwrap_or_default();
        let all: Vec<Player> = std::mem::take(&mut self.players);
        for p in all {
            let d = of.get(&p.eid).copied().unwrap_or(self.dims.dim);
            if d == self.dims.dim { self.players.push(p); continue; }
            match self.dims.parked.iter_mut().find(|l| l.dims.dim == d) { Some(l) => l.players.push(p), None => self.players.push(p) }
        }
    }
    /// `execute in <dimension>`: the source's level (made when missing). Err: the command's answer.
    pub(super) fn dims_exec_in(&mut self, arg: &str) -> Result<(), String> {
        let Some(d) = parse(arg) else { return Err(format!("Unknown dimension '{}'", arg)) };
        if d == self.dims.dim { return Ok(()); }
        if !self.dims.in_cmd { return Ok(()); }
        if !self.ensure_level(d) { return Err(format!("Unknown dimension '{}'", arg)); }
        self.dims_merge();
        self.swap_to(d);
        Ok(())
    }
    /// `execute at <player>`: the player's level becomes the source's.
    pub(super) fn dims_exec_at(&mut self, pi: usize) { let d = self.player_dim(pi); if d != self.dims.dim && self.dims.merged.is_some() { self.swap_to(d); } }
    /// `execute if dimension <d>`.
    pub(super) fn dims_is(&self, arg: &str) -> bool { parse(arg) == Some(self.dims.dim) }
    /// TeleportCommand.performTeleport -> ServerPlayer.teleportTo(level, ...): a player of another level changes dimension to the source's.
    /// True when done here.
    pub(super) fn dims_teleport(&mut self, pi: usize, x: f64, y: f64, z: f64, yaw: Option<f64>, pitch: Option<f64>) -> bool {
        if self.player_dim(pi) == self.dims.dim { return false; }
        let (yw, pt) = (yaw.unwrap_or(self.players[pi].yaw), pitch.unwrap_or(self.players[pi].pitch));
        self.players[pi].fall = 0.0;
        let to = self.dims.dim;
        self.change_dimension(pi, to, [x, y, z], yw, pt, false);
        true
    }
}

fn dim_arg(j: &J) -> Option<u8> { match j { J::Null => None, J::Str(s) => parse(s), x => Some(x.i() as u8) } }
/// A region folder with a region file holding data.
fn has_regions(dir: &str) -> bool {
    if dir.is_empty() { return false; }
    std::fs::read_dir(dir).map_or(false, |r| r.filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().ends_with(".mca") && e.metadata().map_or(false, |m| m.len() > 8192)))
}
/// A window of chunks none of which is loaded yet (unit W6: a level that generates them, wgen.rs).
pub fn unloaded_tile(name: &str, cx: i32, cz: i32, r: i32) -> crate::tile::Tile {
    let (w, h) = (2 * r + 1, 2 * r + 1);
    crate::tile::Tile { extra: Default::default(), name: name.to_string(), site: [cx * 16 + 8, 64, cz * 16 + 8], cx0: cx - r, cz0: cz - r, w, h, chunks: (0..w * h).map(|_| None).collect() }
}
/// A window of chunks of air (a level without saved regions and without world generation).
pub fn empty_tile(d: &crate::data::Data, name: &str, cx: i32, cz: i32, r: i32) -> crate::tile::Tile {
    let (w, h) = (2 * r + 1, 2 * r + 1);
    let chunk = || Some(crate::tile::Chunk { secs: vec![crate::tile::Section::Uniform(d.air); crate::tile::SECS] });
    crate::tile::Tile { extra: Default::default(), name: name.to_string(), site: [cx * 16 + 8, 64, cz * 16 + 8], cx0: cx - r, cz0: cz - r, w, h, chunks: (0..w * h).map(|_| chunk()).collect() }
}
