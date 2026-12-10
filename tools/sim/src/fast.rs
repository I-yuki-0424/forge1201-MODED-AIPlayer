//! Fast mode (TASK-20261211-095): `SIM_FAST=1` turns on every fast-mode feature of the server (they trade exact vanilla behaviour far from
//! the players for speed; docs/proposed/sim-real/unit-fast-*.md); `SIM_<FEATURE>=0|1` overrides one feature. Off by default.

/// SIM_FAST=1, read once.
pub fn on() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_FAST").is_ok_and(|v| v == "1")) }
/// One feature's switch: its own variable (`0` or `1`) wins, else the umbrella.
pub fn feature(var: &str) -> bool { match std::env::var(var).as_deref() { Ok("1") => true, Ok("0") => false, _ => on() } }

// ---- unit fast-spawn (docs/proposed/sim-real/unit-fast-spawn.md): SIM_SPAWNCACHE, read once per level (never per tick); tests set `fast` ----
use crate::wg::fx::{FxMap, FxSet};
use std::cell::{Cell, RefCell};

/// The natural spawner's indexes kept by the level (`Sim::set` and the chunk loaders feed them; serve/mob/spawn.rs reads them).
#[derive(Default)]
pub struct SpawnIdx {
    /// Fast spawning (SIM_SPAWNCACHE over SIM_FAST): None until the spawner first asks.
    pub fast: Cell<Option<bool>>,
    /// Exact: the sections (cx, section, cz) `set` ever wrote a cell of (never forgotten, so a superset of the edited ones).
    pub edit_secs: FxSet<(i32, i32, i32)>,
    /// Fast: the chunks `set` ever wrote a cell of (water may be in the edits).
    pub edit_chunks: FxSet<(i32, i32)>,
    /// Fast: per chunk the `W_*` bits of its tile sections and biomes (all bits when `set` wrote in it); per chunk the bits of the chunks
    /// within `WATER_R` of it, or-ed. Forgotten on change.
    pub own: RefCell<FxMap<(i32, i32), u8>>, pub water: RefCell<FxMap<(i32, i32), u8>>,
}
/// Water in any section; water in the sections of y 48-79 (the surface water animals spawn at y 50-63 with water below and above);
/// water in the sections below y 32 (glow squids spawn at y <= 30); a lush_caves biome (tropical fish spawn there at any height).
pub const W_ANY: u8 = 1; pub const W_SEA: u8 = 2; pub const W_DEEP: u8 = 4; pub const W_LUSH: u8 = 8;
/// The reach of a water pack from its chunk: up to 8 tries (tropical fish) of at most 5 blocks each = 40 blocks < 3 chunks.
pub const WATER_R: i32 = 3;
impl SpawnIdx {
    pub fn fast(&self) -> bool { match self.fast.get() { Some(v) => v, None => { let v = feature("SIM_SPAWNCACHE"); self.fast.set(Some(v)); v } } }
    /// `Sim::set` wrote cell (x, y, z).
    pub fn set(&mut self, x: i32, y: i32, z: i32) {
        self.edit_secs.insert((x >> 4, (y - crate::tile::MINY) >> 4, z >> 4));
        if self.edit_chunks.insert((x >> 4, z >> 4)) { self.chunk_changed((x >> 4, z >> 4)); }
    }
    /// A chunk's blocks changed (loaded, unloaded, first edit): its water flags and those of the chunks within WATER_R are forgotten.
    pub fn chunk_changed(&self, c: (i32, i32)) {
        self.own.borrow_mut().remove(&c);
        let mut w = self.water.borrow_mut();
        if w.is_empty() { return; }
        for dx in -WATER_R..=WATER_R { for dz in -WATER_R..=WATER_R { w.remove(&(c.0 + dx, c.1 + dz)); } }
    }
}
