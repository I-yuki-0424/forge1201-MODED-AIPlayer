//! The work layer's state shared by all bots of a host (docs/proposed/bot-rust/work-data.md section 3): which state is per world, per
//! service, per job and per bot, and how bot threads read and write it.
//!
//! | Scope | State | Lock | Written by | Read by |
//! | :-- | :-- | :-- | :-- | :-- |
//! | world (server, dimension) | blocks, block entities | `world::World` (copy-on-write sections) | the primary tracker's packets | every planner (snapshot) |
//! | service (one per host and server) | `Temps` (keyed by dimension), `Sites`, `Placed`, `TempBlocks` | one `RwLock` each | a bot's place / mine, the console | cleanups, upkeep, `isFixture` |
//! | job (one crew) | `JobFacts` (target, ledger, tasks, claims, stations, columns, routes, depot) | `RwLock` | claims, reports, block updates | the crew planner (`CrewRules`) |
//! | bot | position, crew positions it sees, pack, `mine`, `MoverFacts` | none (its own thread) | its client and mover | its own searches |
//!
//! Discipline: a search takes the job's read lock for one slice (aipcore's planner yields every few thousand nodes, as the JS search did on
//! the event loop) and releases it between slices, so writers (another bot reporting a placement, the ledger observing a block update)
//! wait at most one slice; no lock is held across a slice boundary or across two locks (job before service when both are needed, never
//! the reverse). Writes are short (one ledger call, one claim). The service registries are read and written per call, never across a search.

use super::fixtures::Placed;
use super::sites::Sites;
use super::tempblocks::TempBlocks;
use super::temps::Temps;
use crate::build::facts::JobFacts;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// The service's registries (one per host and server).
pub struct WorkShared {
    pub temps: RwLock<Temps>,
    pub sites: RwLock<Sites>,
    pub placed: RwLock<Placed>,
    pub temp_blocks: RwLock<TempBlocks>,
}

impl WorkShared {
    pub fn new(temps: Temps, sites: Sites, temp_blocks: TempBlocks) -> Arc<WorkShared> {
        Arc::new(WorkShared {
            temps: RwLock::new(temps),
            sites: RwLock::new(sites),
            placed: RwLock::new(Placed::default()),
            temp_blocks: RwLock::new(temp_blocks),
        })
    }
    /// `isFixture(name, x, y, z)`: takes the two read locks it needs, in the order placed, sites.
    pub fn is_fixture(&self, name: &str, c: (i32, i32, i32)) -> bool {
        let p = read(&self.placed);
        let s = read(&self.sites);
        super::fixtures::is_fixture(&p, &s, name, c)
    }
}

/// A job's facts shared by its crew.
pub type Job = Arc<RwLock<JobFacts>>;

/// A read lock that survives a panicked writer (the data is still the last consistent write: every writer changes one entry at a time).
pub fn read<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}
/// The write lock, likewise.
pub fn write<T>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}
