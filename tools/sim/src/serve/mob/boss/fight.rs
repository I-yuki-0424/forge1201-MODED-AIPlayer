//! EndDragonFight, DragonRespawnAnimation, SpikeFeature, EndPodiumFeature and EndGatewayFeature of vanilla 1.21.1 (unit U13), in the End
//! level (serve/dims.rs, unit U16: the End's level makes its fight from level.dat's Data.DragonFight or a new one; a server opened on the
//! End's own region folder has it as its one level; `start_dragon_fight` gives any level one, as vanilla's tests do); its coordinates are
//! vanilla's, around the origin, with the level's own sea level and heights:
//!   tick: the bar visible while the dragon lives, the players within 192 of (0, 128, 0) every 20 ticks (the boss bar: pink, PROGRESS, boss
//!     music and fog), and while somebody sees the bar: the state scan once the arena is loaded (an exit portal means a dragon was killed; no
//!     portal: one is built inactive and a live dragon is discarded), the respawn animation, a dragon found or made every 1200 ticks without
//!     one (at (0, 128, 0), HOLDING_PATTERN, yaw from the level's random), the crystals on the spikes counted every 100 ticks.
//!   setDragonKilled: the bar at 0 and hidden, the active exit portal, the next end gateway (20 positions at radius 96 and y 75 in the order
//!     of the gateways list, shuffled by the world seed; level event 3000), the dragon egg on the first kill.
//!   tryRespawn: four crystals on the cells two from the portal's centre one up (north, east, south, west): the old portal turned to end
//!     stone, a new inactive one, START (beams to (0, 128, 0)), PREPARING_TO_SUMMON_PILLARS (100 ticks, level events 3001), SUMMONING_PILLARS
//!     (each spike in the list's order: the beams at 0, at 39 the cube of radius 10 cleared, an explosion of power 5 and the spike rebuilt
//!     with an invulnerable crystal beaming at (0, 128, 0)), SUMMONING_DRAGON (beams to the middle, events, at 100 the dragon, the spike
//!     crystals reset, the four crystals exploded (power 6, no block damage) and discarded). A destroyed respawn crystal aborts it.
//!   the spikes: SpikeFeature.getSpikesForLevel (the world seed's nextLong & 0xFFFF shuffles 0-9: radius 2 + l / 3, height 76 + 3 l, guarded
//!     1 and 2), the top boxes the crystals are counted in.
//!   saved: EndDragonFight.Data (NeedsStateScanning, DragonKilled, PreviouslyKilled, IsRespawning, Dragon, ExitPortalLocation, Gateways).
//! Differences: the arena check and the chunk tickets: chunks are loaded or not (`skip_arena_check` as vanilla's test hook); the block
//! entity scan for the end portal reads the blocks (y, then z, then x within a chunk); the gateways' teleports and block entities are
//! serve/portal.rs's (unit U16).
use super::super::golem::{BlockPattern, Builder};
use super::super::{Kind, Mob, Server, Src};
use super::dragon;
use crate::jrand::JRandom;
use crate::json::J;
use crate::nbt::N;

/// DragonRespawnAnimation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage { Start, PreparingToSummonPillars, SummoningPillars, SummoningDragon, End }

/// SpikeFeature.EndSpike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spike { pub x: i32, pub z: i32, pub radius: i32, pub height: i32, pub guarded: bool }
impl Spike {
    /// getTopBoundingBox (DimensionType.MIN_Y to MAX_Y).
    pub fn top_bb(&self) -> [f64; 6] { [(self.x - self.radius) as f64, -2032.0, (self.z - self.radius) as f64, (self.x + self.radius) as f64, 2031.0, (self.z + self.radius) as f64] }
}
/// SpikeFeature.getSpikesForLevel.
pub fn spikes(seed: i64) -> Vec<Spike> {
    let l = JRandom::new(seed).next_long() & 65535;
    let mut list: Vec<i32> = (0..10).collect();
    // Util.toShuffledList
    let mut r = JRandom::new(l);
    for j in (2..=10).rev() { let k = r.next_int_b(j) as usize; list.swap(j as usize - 1, k); }
    (0..10).map(|i| {
        let a = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 10.0 * i as f64);
        let l = list[i];
        Spike { x: (42.0 * a.cos()).floor() as i32, z: (42.0 * a.sin()).floor() as i32, radius: 2 + l / 3, height: 76 + l * 3, guarded: l == 1 || l == 2 }
    }).collect()
}
/// The gateway position of index i (EndDragonFight.spawnNewGateway).
pub fn gateway_pos(i: i32) -> [i32; 3] {
    let a = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 20.0 * i as f64);
    [(96.0 * a.cos()).floor() as i32, 75, (96.0 * a.sin()).floor() as i32]
}
fn bedrock(s: &crate::sim::Sim, st: Option<u16>) -> bool { st.map_or(false, |b| s.d.block(b).name == "bedrock") }
/// The exit portal's BlockPattern.
pub fn exit_portal_pattern() -> BlockPattern {
    let e = "       ";
    Builder::start()
        .aisle(&[e, e, e, "   #   ", e, e, e]).aisle(&[e, e, e, "   #   ", e, e, e]).aisle(&[e, e, e, "   #   ", e, e, e])
        .aisle(&["  ###  ", " #   # ", "#     #", "#  #  #", "#     #", " #   # ", "  ###  "])
        .aisle(&[e, "  ###  ", " ##### ", " ##### ", " ##### ", "  ###  ", e])
        .where_('#', bedrock).build()
}

/// The fight (EndDragonFight's fields and its ServerBossEvent).
#[derive(Clone, Debug)]
pub struct Fight {
    pub origin: [i32; 3], pub gateways: Vec<i32>,
    pub ticks_since_dragon_seen: i32, pub crystals_alive: i32, pub ticks_since_crystals_scanned: i32, pub ticks_since_player_scan: i32,
    pub dragon_killed: bool, pub previously_killed: bool, pub skip_arena_check: bool, pub dragon_uuid: Option<u128>, pub needs_state_scanning: bool,
    pub portal: Option<[i32; 3]>, pub stage: Option<Stage>, pub respawn_time: i32, pub respawn_crystals: Option<Vec<i32>>,
    /// The boss bar: its players (entity ids), visible, progress.
    pub bar: Vec<i32>, pub bar_visible: bool, pub bar_progress: f32,
}
impl Fight {
    /// new EndDragonFight(level, seed, Data.DEFAULT or the saved data, origin).
    pub fn new(seed: i64, origin: [i32; 3]) -> Fight {
        let mut g: Vec<i32> = (0..20).collect();
        crate::jrand::shuffle(&mut g, &mut JRandom::new(seed));
        Fight { origin, gateways: g, ticks_since_dragon_seen: 0, crystals_alive: 0, ticks_since_crystals_scanned: 0, ticks_since_player_scan: 21, dragon_killed: false,
            previously_killed: false, skip_arena_check: false, dragon_uuid: None, needs_state_scanning: true, portal: None, stage: None, respawn_time: 0, respawn_crystals: None,
            bar: vec![], bar_visible: true, bar_progress: 1.0 }
    }
    /// The Data codec's read (missing fields: the defaults).
    pub fn load(seed: i64, t: &N) -> Fight {
        let mut f = Fight::new(seed, [0; 3]);
        let b = |k: &str, d: bool| t.get(k).map_or(d, |v| v.int() != 0);
        f.needs_state_scanning = b("NeedsStateScanning", true);
        f.dragon_killed = b("DragonKilled", false);
        f.previously_killed = b("PreviouslyKilled", false);
        if b("IsRespawning", false) { f.stage = Some(Stage::Start); }
        f.dragon_uuid = match t.get("Dragon") { Some(N::Ints(v)) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None };
        f.portal = match t.get("ExitPortalLocation") { Some(N::Ints(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]), _ => None };
        match t.get("Gateways") {
            Some(N::Ints(v)) => f.gateways = v.clone(),
            Some(N::List(v)) => f.gateways = v.iter().map(|x| x.int() as i32).collect(),
            _ => {}
        }
        f
    }
    /// saveData through the codec (IsRespawning is always written false, so left out as its default).
    pub fn save(&self) -> N {
        let mut v: Vec<(String, N)> = vec![("NeedsStateScanning".into(), N::Byte(self.needs_state_scanning as i8)), ("DragonKilled".into(), N::Byte(self.dragon_killed as i8)),
            ("PreviouslyKilled".into(), N::Byte(self.previously_killed as i8))];
        if let Some(u) = self.dragon_uuid { v.push(("Dragon".into(), N::Ints((0..4).map(|k| (u >> (96 - 32 * k)) as u32 as i32).collect()))); }
        if let Some(p) = self.portal { v.push(("ExitPortalLocation".into(), N::Ints(p.to_vec()))); }
        v.push(("Gateways".into(), N::Ints(self.gateways.clone())));
        N::Comp(v)
    }
}

impl Server {
    fn world_seed_i64(&self) -> i64 { self.seed.parse::<i64>().unwrap_or(self.saved.seqs.world_seed) }
    /// The level's dragon fight from scratch (Data.DEFAULT) at `origin`.
    pub fn start_dragon_fight(&mut self, origin: [i32; 3]) { let seed = self.world_seed_i64(); self.ents.boss.dragon.fight = Some(Fight::new(seed, origin)); }
    /// level.dat's Data.DragonFight.
    pub fn load_dragon_fight(&mut self, data: &N) {
        if let Some(t) = data.get("DragonFight") { let seed = self.world_seed_i64(); self.ents.boss.dragon.fight = Some(Fight::load(seed, t)); }
    }
    fn fight(&mut self) -> Option<&mut Fight> { self.ents.boss.dragon.fight.as_mut() }
    /// The live dragons (ServerLevel.getDragons).
    fn dragons(&self) -> Vec<(i32, u128)> { self.ents.live().filter(|m| m.kind == Kind::EnderDragon && m.alive()).map(|m| (m.id, m.uuid)).collect() }

    // ---- the boss bar ----
    fn fight_bar_packet(&mut self, eid: i32, action: i32, prog: f32) {
        let Some(pi) = self.players.iter().position(|p| p.eid == eid) else { return };
        let mut f = vec![("entityUUID", J::st("d7a90000000040008000000000000e0d")), ("action", J::n(action))];
        if action == 0 { f.push(("title", J::o(vec![("translate", J::st("entity.minecraft.ender_dragon"))]))); f.push(("health", J::n(prog as f64))); f.push(("color", J::n(0.0))); f.push(("dividers", J::n(0.0))); f.push(("flags", J::n(6.0))); }
        if action == 2 { f.push(("health", J::n(prog as f64))); }
        self.send(pi, "boss_bar", J::o(f));
    }
    /// ServerBossEvent.setVisible.
    fn fight_bar_visible(&mut self, v: bool) {
        let Some(f) = self.fight() else { return };
        if f.bar_visible == v { return; }
        f.bar_visible = v;
        let (list, p) = (f.bar.clone(), f.bar_progress);
        for e in list { self.fight_bar_packet(e, if v { 0 } else { 1 }, p); }
    }
    /// ServerBossEvent.setProgress.
    fn fight_bar_progress(&mut self, p: f32) {
        let Some(f) = self.fight() else { return };
        if f.bar_progress == p { return; }
        f.bar_progress = p;
        if !f.bar_visible { return; }
        let list = f.bar.clone();
        for e in list { self.fight_bar_packet(e, 2, p); }
    }
    /// updatePlayers: the living players within 192 of (0, 128, 0) above the origin see the bar.
    fn fight_update_players(&mut self) {
        let Some(f) = self.ents.boss.dragon.fight.as_ref() else { return };
        let c = [f.origin[0] as f64, (128 + f.origin[1]) as f64, f.origin[2] as f64];
        let now: Vec<i32> = self.players.iter().filter(|p| !p.dead && p.hp > 0.0 && super::super::dist2(p.pos, c) <= 192.0 * 192.0).map(|p| p.eid).collect();
        let (had, vis, prog) = (f.bar.clone(), f.bar_visible, f.bar_progress);
        for &e in &now { if !had.contains(&e) { if vis { self.fight_bar_packet(e, 0, prog); } } }
        for &e in &had { if !now.contains(&e) && vis { self.fight_bar_packet(e, 1, prog); } }
        if let Some(f) = self.fight() { f.bar = now; }
    }
    /// isArenaLoaded: the chunks x - 8 .. x + 8 of the row z + 8 around the origin's chunk.
    fn fight_arena_loaded(&self) -> bool {
        let Some(f) = self.ents.boss.dragon.fight.as_ref() else { return false };
        if f.skip_arena_check { return true; }
        let (cx, cz) = (f.origin[0] >> 4, f.origin[2] >> 4);
        (-8 + cx..=8 + cx).all(|i| self.s.blk(i * 16, 0, (8 + cz) * 16).is_some())
    }

    /// EndDragonFight.tick (ServerLevel.tick, before the entities).
    pub fn fight_tick(&mut self) {
        let Some(f) = self.fight() else { return };
        let vis = !f.dragon_killed;
        self.fight_bar_visible(vis);
        let scan = { let f = self.fight().map(|f| { f.ticks_since_player_scan += 1; f.ticks_since_player_scan >= 20 }); f.unwrap_or(false) };
        if scan { self.fight_update_players(); if let Some(f) = self.fight() { f.ticks_since_player_scan = 0; } }
        if self.ents.boss.dragon.fight.as_ref().map_or(true, |f| f.bar.is_empty()) { return; }
        let bl = self.fight_arena_loaded();
        if bl && self.ents.boss.dragon.fight.as_ref().map_or(false, |f| f.needs_state_scanning) { self.fight_scan_state(); if let Some(f) = self.fight() { f.needs_state_scanning = false; } }
        if self.ents.boss.dragon.fight.as_ref().map_or(false, |f| f.stage.is_some()) {
            if bl && self.ents.boss.dragon.fight.as_ref().map_or(false, |f| f.respawn_crystals.is_none()) { if let Some(f) = self.fight() { f.stage = None; } self.fight_try_respawn(); }
            let st = self.ents.boss.dragon.fight.as_ref().and_then(|f| f.stage);
            if let Some(st) = st {
                let t = { let Some(f) = self.fight() else { return }; let t = f.respawn_time; f.respawn_time += 1; t };
                let list = self.ents.boss.dragon.fight.as_ref().and_then(|f| f.respawn_crystals.clone()).unwrap_or_default();
                self.respawn_tick(st, &list, t);
            }
        }
        if !self.ents.boss.dragon.fight.as_ref().map_or(true, |f| f.dragon_killed) {
            let need = { let Some(f) = self.fight() else { return }; f.dragon_uuid.is_none() || { f.ticks_since_dragon_seen += 1; f.ticks_since_dragon_seen >= 1200 } };
            if need && bl { self.fight_find_or_create_dragon(); if let Some(f) = self.fight() { f.ticks_since_dragon_seen = 0; } }
            let cs = { let Some(f) = self.fight() else { return }; f.ticks_since_crystals_scanned += 1; f.ticks_since_crystals_scanned >= 100 };
            if cs && bl { self.fight_update_crystal_count(); }
        }
    }
    /// scanState.
    fn fight_scan_state(&mut self) {
        let bl = self.fight_has_active_exit_portal();
        if bl { if let Some(f) = self.fight() { f.previously_killed = true; } }
        else {
            if let Some(f) = self.fight() { f.previously_killed = false; }
            if self.fight_find_exit_portal().is_none() { self.fight_spawn_exit_portal(false); }
        }
        let list = self.dragons();
        match list.first() {
            None => { if let Some(f) = self.fight() { f.dragon_killed = true; } }
            Some(&(id, uuid)) => {
                if let Some(f) = self.fight() { f.dragon_uuid = Some(uuid); f.dragon_killed = false; }
                if !bl { if let Some(m) = self.ents.get_mut(id) { m.removed = true; } if let Some(f) = self.fight() { f.dragon_uuid = None; } }
            }
        }
        if let Some(f) = self.fight() { if !f.previously_killed && f.dragon_killed { f.dragon_killed = false; } }
    }
    /// findOrCreateDragon.
    fn fight_find_or_create_dragon(&mut self) {
        match self.dragons().first() { None => { self.fight_create_dragon(); } Some(&(_, u)) => { if let Some(f) = self.fight() { f.dragon_uuid = Some(u); } } }
    }
    /// createNewDragon: at (0, 128, 0) above the origin, HOLDING_PATTERN, linked to the fight.
    pub fn fight_create_dragon(&mut self) -> Option<i32> {
        let o = self.ents.boss.dragon.fight.as_ref()?.origin;
        let yaw = self.s.rt.random.next_float() * 360.0;
        let id = self.spawn_dragon([o[0] as f64, (128 + o[1]) as f64, o[2] as f64], yaw, Some(o));
        let u = self.ents.get(id).map(|m| m.uuid);
        if let Some(f) = self.fight() { f.dragon_uuid = u; }
        Some(id)
    }
    /// setRespawnStage.
    fn fight_set_stage(&mut self, s: Stage) {
        let Some(f) = self.fight() else { return };
        if f.stage.is_none() { return; }
        f.respawn_time = 0;
        if s == Stage::End { f.stage = None; f.dragon_killed = false; self.fight_create_dragon(); } else { f.stage = Some(s); }
    }
    /// hasActiveExitPortal: an end portal (block entity) in the chunks -8 .. 8.
    fn fight_has_active_exit_portal(&self) -> bool {
        let ep = self.d.bid("end_portal");
        for i in -8..=8 { for j in -8..=8 { if self.chunk_has(i, j, ep).is_some() { return true; } } }
        false
    }
    /// The first cell of block `b` in chunk (cx, cz) (y, then z, then x).
    fn chunk_has(&self, cx: i32, cz: i32, b: u16) -> Option<[i32; 3]> {
        if self.s.blk(cx * 16, 0, cz * 16).is_none() { return None; }
        for y in crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT { for z in 0..16 { for x in 0..16 {
            if self.s.blk(cx * 16 + x, y, cz * 16 + z) == Some(b) { return Some([cx * 16 + x, y, cz * 16 + z]); }
        } } }
        None
    }
    /// findExitPortal: the pattern at an end portal in the chunks around the origin, else down the column of the podium; the portal's
    /// location remembered when unknown.
    fn fight_find_exit_portal(&mut self) -> Option<super::super::golem::Match> {
        let o = self.ents.boss.dragon.fight.as_ref()?.origin;
        let pat = exit_portal_pattern();
        let ep = self.d.bid("end_portal");
        let (cx, cz) = (o[0] >> 4, o[2] >> 4);
        for i in -8 + cx..=8 + cx { for j in -8 + cz..=8 + cz {
            if let Some(p) = self.chunk_has(i, j, ep) {
                if let Some(mt) = pat.find(&self.s, p) {
                    let b = mt.pos(3, 3, 3);
                    if let Some(f) = self.fight() { if f.portal.is_none() { f.portal = Some(b); } }
                    return Some(mt);
                }
            }
        } }
        let j = crate::weather::motion_blocking(&self.s, o[0], o[2]);
        // a match needs bedrock within the 7-cube window of a start: the column's search skips the starts without any
        let mut rock: Vec<i32> = vec![];
        for x in o[0] - 6..=o[0] + 12 { for z in o[2] - 6..=o[2] + 12 { for y in crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT {
            if self.s.name(x, y, z) == "bedrock" { rock.push(y); }
        } } }
        let mut k = j;
        while k >= crate::tile::MINY {
            if rock.iter().any(|&y| y >= k - 6 && y <= k + 12) {
                if let Some(mt) = pat.find(&self.s, [o[0], k, o[2]]) {
                    let b = mt.pos(3, 3, 3);
                    if let Some(f) = self.fight() { if f.portal.is_none() { f.portal = Some(b); } }
                    return Some(mt);
                }
            }
            k -= 1;
        }
        None
    }
    /// updateCrystalCount: the crystals in the spikes' top boxes.
    pub fn fight_update_crystal_count(&mut self) {
        let sp = spikes(self.world_seed_i64());
        let n: usize = sp.iter().map(|s| self.crystals_in(s.top_bb()).len()).sum();
        if let Some(f) = self.fight() { f.ticks_since_crystals_scanned = 0; f.crystals_alive = n as i32; }
    }
    /// setDragonKilled.
    pub fn fight_dragon_killed(&mut self, m: &Mob) {
        if self.ents.boss.dragon.fight.as_ref().map_or(true, |f| f.dragon_uuid != Some(m.uuid)) { return; }
        self.fight_bar_progress(0.0);
        self.fight_bar_visible(false);
        self.fight_spawn_exit_portal(true);
        self.fight_spawn_new_gateway();
        let (prev, o) = { let Some(f) = self.ents.boss.dragon.fight.as_ref() else { return }; (f.previously_killed, f.origin) };
        if !prev {
            let y = crate::weather::motion_blocking(&self.s, o[0], o[2]);
            let egg = self.d.bid("dragon_egg");
            crate::redstone::level_set(&mut self.s, [o[0], y, o[2]], egg, 3);
        }
        if let Some(f) = self.fight() { f.previously_killed = true; f.dragon_killed = true; }
    }
    /// updateDragon: the bar's progress, the dragon seen.
    pub fn fight_update_dragon(&mut self, m: &Mob) {
        if !dragon::dv(m).fight { return; }
        if self.ents.boss.dragon.fight.as_ref().map_or(true, |f| f.dragon_uuid != Some(m.uuid)) { return; }
        self.fight_bar_progress(m.hp / m.max_hp());
        if let Some(f) = self.fight() { f.ticks_since_dragon_seen = 0; }
    }
    /// spawnNewGateway: the last of the list.
    fn fight_spawn_new_gateway(&mut self) {
        let Some(i) = self.fight().and_then(|f| f.gateways.pop()) else { return };
        let p = gateway_pos(i);
        self.level_event(3000, p, 0);
        self.place_end_gateway(p);
    }
    /// EndGatewayFeature.place (the delayed exit search: no exit).
    pub fn place_end_gateway(&mut self, p: [i32; 3]) {
        let (gw, air, rock) = (self.d.bid("end_gateway"), self.d.air, self.d.bid("bedrock"));
        for z in p[2] - 1..=p[2] + 1 { for y in p[1] - 2..=p[1] + 2 { for x in p[0] - 1..=p[0] + 1 {
            let (bl, bl2, bl3, bl4) = (x == p[0], y == p[1], z == p[2], (y - p[1]).abs() == 2);
            let st = if bl && bl2 && bl3 { gw } else if bl2 { air } else if bl4 && bl && bl3 { rock } else if (bl || bl3) && !bl4 { rock } else { air };
            crate::redstone::level_set(&mut self.s, [x, y, z], st, 3);
        } } }
    }
    /// spawnExitPortal: the location (the podium column's top, down through bedrock to the sea level) and EndPodiumFeature.
    pub fn fight_spawn_exit_portal(&mut self, active: bool) {
        let Some(o) = self.ents.boss.dragon.fight.as_ref().map(|f| f.origin) else { return };
        if self.ents.boss.dragon.fight.as_ref().map_or(false, |f| f.portal.is_none()) {
            let mut p = [o[0], super::super::illager::motion_blocking_no_leaves(self, o[0], o[2]) - 1, o[2]];
            while self.s.name(p[0], p[1], p[2]) == "bedrock" && p[1] > super::super::undead::SEA { p[1] -= 1; }
            if let Some(f) = self.fight() { f.portal = Some(p); }
        }
        let Some(p) = self.ents.boss.dragon.fight.as_ref().and_then(|f| f.portal) else { return };
        self.place_podium(p, active);
    }
    /// EndPodiumFeature.place.
    pub fn place_podium(&mut self, p: [i32; 3], active: bool) {
        let (rock, stone, air, portal) = (self.d.bid("bedrock"), self.d.bid("end_stone"), self.d.air, self.d.bid("end_portal"));
        for z in p[2] - 4..=p[2] + 4 { for y in p[1] - 1..=p[1] + 32 { for x in p[0] - 4..=p[0] + 4 {
            let d = ((x - p[0]).pow(2) + (y - p[1]).pow(2) + (z - p[2]).pow(2)) as f64;
            let bl = d < 2.5 * 2.5;
            if !(bl || d < 3.5 * 3.5) { continue; }
            let st = if y < p[1] { if bl { Some(rock) } else { Some(stone) } } else if y > p[1] { Some(air) } else if !bl { Some(rock) } else if active { Some(portal) } else { Some(air) };
            if let Some(st) = st { crate::redstone::level_set(&mut self.s, [x, y, z], st, 3); }
        } } }
        for i in 0..4 { crate::redstone::level_set(&mut self.s, [p[0], p[1] + i, p[2]], rock, 3); }
        for (dir, f) in [([0, 0, -1], "north"), ([1, 0, 0], "east"), ([0, 0, 1], "south"), ([-1, 0, 0], "west")] {
            let st = self.d.state_of("wall_torch", &[("facing".into(), f.into())]).unwrap_or(air);
            crate::redstone::level_set(&mut self.s, [p[0] + dir[0], p[1] + 2, p[2] + dir[2]], st, 3);
        }
    }
    /// onCrystalDestroyed: a respawn crystal aborts the respawn; else the count and the dragon's onCrystalDestroyed.
    pub fn fight_crystal_destroyed(&mut self, crystal: i32, cell: [i32; 3], src: Src) {
        let Some(f) = self.ents.boss.dragon.fight.as_ref() else { return };
        if f.stage.is_some() && f.respawn_crystals.as_ref().map_or(false, |l| l.contains(&crystal)) {
            if let Some(f) = self.fight() { f.stage = None; f.respawn_time = 0; }
            self.fight_reset_spike_crystals();
            self.fight_spawn_exit_portal(true);
            return;
        }
        self.fight_update_crystal_count();
        let Some(u) = self.ents.boss.dragon.fight.as_ref().and_then(|f| f.dragon_uuid) else { return };
        let Some(i) = self.ents.mobs.iter().position(|m| m.as_ref().map_or(false, |m| m.uuid == u && m.kind == Kind::EnderDragon && !m.removed)) else { return };
        let Some(mut m) = self.ents.mobs[i].take() else { return };
        self.dragon_crystal_destroyed(&mut m, crystal, cell, src);
        self.ents.mobs[i] = Some(m);
    }
    /// tryRespawn: the four crystals around the portal start the respawn.
    pub fn fight_try_respawn(&mut self) {
        let Some(f) = self.ents.boss.dragon.fight.as_ref() else { return };
        if !(f.dragon_killed && f.stage.is_none()) { return; }
        if f.portal.is_none() && self.fight_find_exit_portal().is_none() { self.fight_spawn_exit_portal(true); }
        let Some(b) = self.ents.boss.dragon.fight.as_ref().and_then(|f| f.portal) else { return };
        let mut list = vec![];
        for d in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
            let c = [b[0] + d[0] * 2, b[1] + 1, b[2] + d[1] * 2];
            let l2 = self.crystals_in([c[0] as f64, c[1] as f64, c[2] as f64, c[0] as f64 + 1.0, c[1] as f64 + 1.0, c[2] as f64 + 1.0]);
            if l2.is_empty() { return; }
            list.extend(l2);
        }
        self.fight_respawn_dragon(list);
    }
    /// respawnDragon.
    fn fight_respawn_dragon(&mut self, list: Vec<i32>) {
        let Some(f) = self.ents.boss.dragon.fight.as_ref() else { return };
        if !(f.dragon_killed && f.stage.is_none()) { return; }
        let stone = self.d.bid("end_stone");
        let mut guard = 0;
        while let Some(mt) = self.fight_find_exit_portal() {
            for i in 0..mt.width { for j in 0..mt.height { for k in 0..mt.depth {
                let st = mt.state(&self.s, i, j, k);
                let n = st.map_or("", |b| self.d.block(b).name.as_str());
                if n == "bedrock" || n == "end_portal" { crate::redstone::level_set(&mut self.s, mt.pos(i, j, k), stone, 3); }
            } } }
            guard += 1; if guard > 64 { break; }
        }
        if let Some(f) = self.fight() { f.stage = Some(Stage::Start); f.respawn_time = 0; }
        self.fight_spawn_exit_portal(false);
        if let Some(f) = self.fight() { f.respawn_crystals = Some(list); }
    }
    /// resetSpikeCrystals.
    pub fn fight_reset_spike_crystals(&mut self) {
        for s in spikes(self.world_seed_i64()) {
            for id in self.crystals_in(s.top_bb()) { if let Some(c) = self.crystal_mut(id) { c.invulnerable = false; } self.crystal_set_beam(id, None); }
        }
    }
    /// DragonRespawnAnimation.tick.
    fn respawn_tick(&mut self, st: Stage, list: &[i32], i: i32) {
        let mid = [0, 128, 0];
        match st {
            Stage::Start => { for &c in list { self.crystal_set_beam(c, Some(mid)); } self.fight_set_stage(Stage::PreparingToSummonPillars); }
            Stage::PreparingToSummonPillars => {
                if i < 100 { if i == 0 || i == 50 || i == 51 || i == 52 || i >= 95 { self.level_event(3001, mid, 0); } }
                else { self.fight_set_stage(Stage::SummoningPillars); }
            }
            Stage::SummoningPillars => {
                let (bl, bl2) = (i % 40 == 0, i % 40 == 39);
                if !(bl || bl2) { return; }
                let sp = spikes(self.world_seed_i64());
                let k = (i / 40) as usize;
                if k < sp.len() {
                    let s = sp[k];
                    if bl { for &c in list { self.crystal_set_beam(c, Some([s.x, s.height + 1, s.z])); } }
                    else {
                        for z in s.z - 10..=s.z + 10 { for y in s.height - 10..=s.height + 10 { for x in s.x - 10..=s.x + 10 {
                            if self.s.blk(x, y, z).is_none() || self.name_at([x, y, z]).ends_with("air") { continue; }
                            let f = crate::fluid::legacy_block(&mut self.s, [x, y, z]);
                            crate::redstone::level_set(&mut self.s, [x, y, z], f, 3);
                        } } }
                        let inter = if self.rule("blockExplosionDropDecay") { super::super::boom::Interaction::DestroyWithDecay } else { super::super::boom::Interaction::Destroy };
                        self.explode(None, [(s.x as f32 + 0.5) as f64, s.height as f64, (s.z as f32 + 0.5) as f64], 5.0, inter, None);
                        self.place_spike(s, true, Some(mid));
                    }
                } else if bl { self.fight_set_stage(Stage::SummoningDragon); }
            }
            Stage::SummoningDragon => {
                if i >= 100 {
                    self.fight_set_stage(Stage::End);
                    self.fight_reset_spike_crystals();
                    for &c in list {
                        self.crystal_set_beam(c, None);
                        // a crystal already destroyed still explodes where it was
                        let Some(p) = self.ents.boss.dragon.crystals.iter().find(|x| x.id == c).map(|x| x.pos) else { continue };
                        self.explode(Some(c), p, 6.0, super::super::boom::Interaction::Keep, None);
                        if let Some(x) = self.crystal_mut(c) { x.removed = true; }
                    }
                } else if i >= 80 { self.level_event(3001, mid, 0); }
                else if i == 0 { for &c in list { self.crystal_set_beam(c, Some(mid)); } }
                else if i < 5 { self.level_event(3001, mid, 0); }
            }
            Stage::End => {}
        }
    }
    /// SpikeFeature.placeSpike: the obsidian column, air above 65, the iron bar cage of a guarded spike, the crystal on bedrock in a fire.
    pub fn place_spike(&mut self, s: Spike, invulnerable: bool, beam: Option<[i32; 3]>) -> i32 {
        let (obs, air) = (self.d.bid("obsidian"), self.d.air);
        let r = s.radius;
        for z in s.z - r..=s.z + r { for y in crate::tile::MINY..=s.height + 10 { for x in s.x - r..=s.x + r {
            let d = ((x - s.x) as f64).powi(2) + ((z - s.z) as f64).powi(2);
            if d <= (r * r + 1) as f64 && y < s.height { crate::redstone::level_set(&mut self.s, [x, y, z], obs, 3); }
            else if y > 65 { crate::redstone::level_set(&mut self.s, [x, y, z], air, 3); }
        } } }
        if s.guarded {
            for m in -2..=2 { for n in -2..=2 { for o in 0..=3 {
                let (bl, bl2, bl3) = ((m as i32).abs() == 2, (n as i32).abs() == 2, o == 3);
                if !(bl || bl2 || bl3) { continue; }
                let bl4 = m == -2 || m == 2 || bl3;
                let bl5 = n == -2 || n == 2 || bl3;
                let b = |v: bool| if v { "true".to_string() } else { "false".to_string() };
                let st = self.d.state_of("iron_bars", &[("east".into(), b(bl5 && m != 2)), ("north".into(), b(bl4 && n != -2)), ("south".into(), b(bl4 && n != 2)), ("waterlogged".into(), "false".into()), ("west".into(), b(bl5 && m != -2))]).unwrap_or(air);
                crate::redstone::level_set(&mut self.s, [s.x + m, s.height + o, s.z + n], st, 3);
            } } }
        }
        let mut rng = self.ents.rng();
        let yaw = rng.next_float() * 360.0;
        let id = self.add_crystal([s.x as f64 + 0.5, (s.height + 1) as f64, s.z as f64 + 0.5], yaw);
        if let Some(c) = self.crystal_mut(id) { c.beam = beam; c.invulnerable = invulnerable; }
        let cell = [s.x, s.height + 1, s.z];
        let rock = self.d.bid("bedrock");
        crate::redstone::level_set(&mut self.s, [cell[0], cell[1] - 1, cell[2]], rock, 3);
        let fire = crate::fire::fire_state(&self.s, cell);
        crate::redstone::level_set(&mut self.s, cell, fire, 3);
        id
    }
}
