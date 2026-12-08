//! A count of the search work done on this thread (TASK-20261208-094, unit lat, docs/proposed/sim-real/unit-lat.md): every node the
//! path searches expand (walk's A* and reach, nav's A*, the crew search) adds one. The simulated server (`aipbot sim serve`) reads it
//! around each bot's pass and turns it into game ticks of thinking time with the profile's cost per node (SIM_PROFILE). It is a plain
//! count: deterministic for a deterministic search, no clock read, no effect on any result.

use std::cell::Cell;

thread_local! {
    static NODES: Cell<u64> = const { Cell::new(0) };
}

/// One more node expanded.
#[inline]
pub fn node() {
    NODES.with(|c| c.set(c.get().wrapping_add(1)));
}

/// The nodes expanded on this thread so far (wraps; take differences).
pub fn nodes() -> u64 {
    NODES.with(|c| c.get())
}
