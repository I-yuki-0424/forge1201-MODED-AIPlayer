//! Unit unload of TASK-20261208-094 (docs/proposed/sim-real/unit-unload.md): vanilla 1.21.1's chunk ticket levels (DistanceManager),
//! so that only the chunks a player, the spawn or a forceload holds are FULL, tick blocks or tick entities.
//! - Two trackers, as DistanceManager: the main one (`ticketTracker`: what is loaded and at which FullChunkStatus) and the ticking one
//!   (`tickingTicketsTracker`: inEntityTickingRange / inBlockTickingRange). A ticket at level L gives a chunk at Chebyshev distance d the
//!   level L + d (ChunkTracker propagation); a chunk takes the lowest level of all tickets.
//! - Player (main): PlayerTicketTracker puts a PLAYER ticket at level 31 (ENTITY_TICKING) on every chunk within the server's view distance
//!   of the player (updatePlayerTickets(serverViewDistance)), so the level is 31 + max(0, d - view). Player (ticking): one ticket at the
//!   player's chunk at level max(0, 31 - simulationDistance) (getPlayerTicketLevel). Every player counts (spectators too:
//!   spectatorsGenerateChunks is true by default).
//! - START (overworld only): ServerLevel.setDefaultSpawnPos adds a region ticket at the spawn chunk with radius spawnChunkRadius + 1, level
//!   33 - (radius + 1) = 30 by default, into both trackers (addRegionTicket).
//! - FORCED (forceload): level 31 at each forced chunk, both trackers (updateChunkForced).
//! - Levels: <= 33 FULL (the chunk is in the level, its entity sections TRACKED: in getAllEntities, counted by NaturalSpawner.createState),
//!   <= 32 BLOCK_TICKING (in ServerChunkCache.tickChunks' list, shuffled), <= 31 ENTITY_TICKING (entity sections TICKING: in the
//!   entityTickList, so checkDespawn runs; isNaturalSpawningAllowed). The entity's own tick needs the ticking tracker's level <= 31, tickChunk
//!   (random ticks) its level <= 32.
//! Off (`on` false) everything loaded counts as fully ticking (the fixed window as before: every test and the differential catalogue). The
//! served level turns it on with SIM_TICKETS=1 (scripts/sim/ci.sh); the differential test with a scenario's `wide`.

/// ChunkLevel.byStatus: FULL, BLOCK_TICKING, ENTITY_TICKING.
pub const FULL: i32 = 33;
pub const BLOCK_TICKING: i32 = 32;
pub const ENTITY_TICKING: i32 = 31;
/// The level of a chunk no ticket reaches (ChunkLevel.MAX_LEVEL + 1).
const NONE: i32 = 46;

/// SIM_TICKETS=1: the served level uses the ticket levels (default off).
pub fn env_on() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_TICKETS").is_ok_and(|v| v == "1")) }
/// SIM_VIEW: the server's view-distance, clamp(v, 2, 32) (ChunkMap.setServerViewDistance; default 10, the test worlds').
pub fn env_view() -> i32 { static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_VIEW").ok().and_then(|v| v.parse::<f64>().ok()).map_or(10, |v| v as i32).clamp(2, 32)) }
/// SIM_SIM_DIST: the server's simulation-distance (default 8, the test worlds' docker/tw/compose.yaml SIMULATION_DISTANCE).
pub fn env_sim() -> i32 { static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_SIM_DIST").ok().and_then(|v| v.parse().ok()).unwrap_or(8)) }

/// The level's tickets this tick.
#[derive(Default, Clone, Debug)]
pub struct Tickets {
    /// Whether the levels apply (off: everything loaded is FULL and ticking).
    pub on: bool,
    /// None: SIM_TICKETS decides; Some: the caller does (the differential test).
    pub want: Option<bool>,
    /// The server's view distance (clamp(view-distance, 2, 32)) and simulation distance.
    pub view: i32, pub sim: i32,
    /// The players' chunks.
    pub players: Vec<(i32, i32)>,
    /// The START ticket: the spawn chunk and its level.
    pub start: Option<(i32, i32, i32)>,
    /// The forced chunks.
    pub forced: Vec<(i32, i32)>,
    /// The differential test's chunk list cut (the real side's dt-mod ChunkTickOrder cuts the ticking list to the scenario area).
    pub area: Option<[i32; 4]>,
}

fn d(a: (i32, i32), b: (i32, i32)) -> i32 { (a.0 - b.0).abs().max((a.1 - b.1).abs()) }

impl Tickets {
    /// The main tracker's level of chunk `c`.
    pub fn main_level(&self, c: (i32, i32)) -> i32 {
        let mut l = NONE;
        for &p in &self.players { l = l.min(ENTITY_TICKING + (d(c, p) - self.view).max(0)); }
        if let Some((x, z, t)) = self.start { l = l.min(t + d(c, (x, z))); }
        for &f in &self.forced { l = l.min(ENTITY_TICKING + d(c, f)); }
        l
    }
    /// The ticking tracker's level of chunk `c`.
    pub fn tick_level(&self, c: (i32, i32)) -> i32 {
        let mut l = NONE;
        let pl = (ENTITY_TICKING - self.sim).max(0);
        for &p in &self.players { l = l.min(pl + d(c, p)); }
        if let Some((x, z, t)) = self.start { l = l.min(t + d(c, (x, z))); }
        for &f in &self.forced { l = l.min(ENTITY_TICKING + d(c, f)); }
        l
    }
    /// FullChunkStatus FULL or better: the chunk's entities are visible (getAllEntities) and its LevelChunk is there (getFullChunk).
    pub fn full(&self, c: (i32, i32)) -> bool { !self.on || self.main_level(c) <= FULL }
    /// BLOCK_TICKING: ChunkHolder.getTickingChunk is not null (ServerChunkCache.tickChunks' list), and inside the dt cut.
    pub fn listed(&self, c: (i32, i32)) -> bool {
        if !self.on { return true; }
        if let Some(a) = self.area { if c.0 < a[0] || c.1 < a[1] || c.0 > a[2] || c.1 > a[3] { return false; } }
        self.main_level(c) <= BLOCK_TICKING
    }
    /// ENTITY_TICKING: the chunk's entity sections are TICKING (entityTickList; PersistentEntitySectionManager.canPositionTick, so
    /// isNaturalSpawningAllowed).
    pub fn entity_listed(&self, c: (i32, i32)) -> bool { !self.on || self.main_level(c) <= ENTITY_TICKING }
    /// DistanceManager.inEntityTickingRange.
    pub fn entity_range(&self, c: (i32, i32)) -> bool { !self.on || self.tick_level(c) <= ENTITY_TICKING }
    /// DistanceManager.inBlockTickingRange (ServerLevel.shouldTickBlocksAt).
    pub fn block_range(&self, c: (i32, i32)) -> bool { !self.on || self.tick_level(c) <= BLOCK_TICKING }
    /// Whether an entity at `p` is in the entity tick list and ticks (both; for entities whose checkDespawn does nothing).
    pub fn ticks_at(&self, p: [f64; 3]) -> bool { let c = of(p); self.entity_listed(c) && self.entity_range(c) }
}
/// The chunk of a position.
pub fn of(p: [f64; 3]) -> (i32, i32) { ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4) }

impl crate::serve::Server {
    /// The level's tickets brought up to date (start of the level's tick, after unit W10's loading): the players' chunks, the spawn's
    /// START ticket (overworld, spawnChunkRadius), the forced chunks.
    pub fn tickets_refresh(&mut self) {
        let on = self.s.rt.tickets.want.unwrap_or_else(env_on);
        let t = &mut self.s.rt.tickets;
        t.on = on;
        if !on { return; }
        if t.view == 0 { t.view = env_view(); }
        if t.sim == 0 { t.sim = env_sim(); }
        t.players = self.players.iter().map(|p| of(p.pos)).collect();
        let r = self.rules.get("spawnChunkRadius").and_then(|v| v.parse::<i32>().ok()).unwrap_or(2).max(0) + 1;
        t.start = if self.dims.dim == crate::serve::dims::OVERWORLD && r > 1 && self.spawn[0].is_finite() && self.spawn[2].is_finite() {
            Some(((self.spawn[0].floor() as i32) >> 4, (self.spawn[2].floor() as i32) >> 4, FULL - r))
        } else { None };
        t.forced = self.forced.iter().copied().collect();
        t.forced.sort();
    }
    /// ServerLevel.tick's entity loop: an entity not in the entityTickList (its chunk below ENTITY_TICKING: no checkDespawn, no tick), or
    /// one whose checkDespawn does nothing (every non-mob) outside inEntityTickingRange.
    pub fn tickets_skip(&self, e: crate::serve::mob::Ent) -> bool {
        use crate::serve::mob::Ent;
        let (p, mob) = match e {
            Ent::Mob(id) => match self.ents.get(id) { Some(m) => (m.pos, true), None => return false },
            Ent::Vehicle(id) => match self.vehicle(id) { Some(v) => (v.pos, false), None => return false },
            Ent::Arrow(id) => match self.ents.arrows.iter().find(|a| a.id == id) { Some(a) => (a.pos, false), None => return false },
            Ent::Tnt(id) => match self.ents.tnt.iter().find(|t| t.id == id) { Some(t) => (t.pos, false), None => return false },
            Ent::Thrown(_) | Ent::Player(_) => return false,
        };
        let t = &self.s.rt.tickets;
        let c = of(p);
        !t.entity_listed(c) || (!mob && !t.entity_range(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t() -> Tickets { Tickets { on: true, view: 10, sim: 8, players: vec![(0, 0)], ..Default::default() } }
    /// One player at view 10, simulation 8: entity ticking (main) to 10, block ticking 11, FULL 12; ticking tracker: entities tick to 8,
    /// blocks to 9.
    #[test]
    fn tickets_player_view_and_simulation_distance() {
        let t = t();
        assert!(t.entity_listed((10, -10)) && !t.entity_listed((11, 0)));
        assert!(t.listed((11, 3)) && !t.listed((12, 0)));
        assert!(t.full((12, 12)) && !t.full((13, 0)));
        assert!(t.entity_range((8, 8)) && !t.entity_range((9, 0)));
        assert!(t.block_range((9, 0)) && !t.block_range((10, 0)));
    }
    /// The START ticket of spawnChunkRadius 2 (level 30): entities tick in 3 x 3, blocks in 5 x 5, FULL 7 x 7; forced chunks: level 31.
    #[test]
    fn tickets_start_and_forced() {
        let t = Tickets { on: true, view: 10, sim: 8, start: Some((100, 100, 30)), forced: vec![(-50, 0)], ..Default::default() };
        assert!(t.entity_listed((101, 99)) && t.entity_range((101, 99)) && !t.entity_listed((102, 100)));
        assert!(t.listed((102, 102)) && t.block_range((102, 102)) && !t.listed((103, 100)));
        assert!(t.full((103, 97)) && !t.full((104, 100)));
        assert!(t.entity_range((-50, 0)) && !t.entity_listed((-49, 0)) && t.listed((-49, 0)) && t.full((-48, 0)) && !t.full((-47, 0)));
        let off = Tickets::default();
        assert!(off.full((999, 999)) && off.entity_range((999, 999)) && off.listed((999, 999)));
    }
}
