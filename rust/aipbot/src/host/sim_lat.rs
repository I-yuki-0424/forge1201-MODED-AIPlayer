//! Latency and thinking time in game ticks for the lockstep (TASK-20261208-094, unit lat, docs/proposed/sim-real/unit-lat.md).
//!
//! In lockstep a bot sees the server's packets at the next pass and its answers reach the server in the same tick: no network, no
//! client processing, and thinking costs no game time. On a real server the bot sees the world later, and a pass that searches for
//! long lands its packets later still. Two pieces, both pure and deterministic (no clock is read):
//!
//! - [`Delay`]: one direction of one connection: frames stamped with the tick the lockstep would deliver them at today and released
//!   `ticks` (+ the sender's thinking time) later, in order (a TCP stream: a frame never overtakes an earlier one).
//! - [`Think`]: one bot's thinking time: the search nodes its passes expanded in a tick (aipcore::work) x the profile's ns per node; a
//!   tick's work of d x 50 ms or more makes the bot busy for d ticks (no pass: it reads nothing new and sends nothing; what that pass
//!   wrote reaches the server d ticks late). Less than one tick of work fits in the tick, as on a machine with time to spare.

use std::collections::VecDeque;

/// A game tick in ns.
pub const TICK_NS: f64 = 50_000_000.0;

/// One direction of one connection (module doc).
#[derive(Debug, Default)]
pub struct Delay {
    q: VecDeque<(u64, Vec<u8>)>,
    last_due: u64,
}

impl Delay {
    /// A frame the lockstep would hand over at tick `stamp`, due `ticks` later (never before an earlier frame).
    pub fn push(&mut self, stamp: u64, ticks: u64, frame: Vec<u8>) {
        let due = (stamp + ticks).max(self.last_due);
        self.last_due = due;
        self.q.push_back((due, frame));
    }
    /// The frames due at tick `now`, in order.
    pub fn due(&mut self, now: u64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while self.q.front().is_some_and(|(d, _)| *d <= now) {
            if let Some((_, f)) = self.q.pop_front() {
                out.push(f);
            }
        }
        out
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn len(&self) -> usize {
        self.q.len()
    }
}

/// Ticks of thinking for `nodes` search nodes at `node_ns` each: whole ticks only (less than a tick fits in the tick).
pub fn think_ticks(nodes: u64, node_ns: f64) -> u64 {
    if node_ns <= 0.0 || nodes == 0 {
        return 0;
    }
    (nodes as f64 * node_ns / TICK_NS).floor() as u64
}

/// One bot's thinking time (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Think {
    /// the tick `nodes` counts in
    tick: u64,
    /// nodes expanded by this bot's passes in `tick`
    nodes: u64,
    /// the first tick the bot runs a pass again (0: not busy)
    pub resume: u64,
    /// the bot was busy and has not run a pass since
    pub resumed: bool,
}

impl Think {
    /// Whether the bot may run a pass at tick `now`.
    pub fn ready(&self, now: u64) -> bool {
        now >= self.resume
    }
    /// After a pass at tick `now` that expanded `nodes`: the ticks its packets are held (0: none, the bot stays ready).
    pub fn after_pass(&mut self, now: u64, nodes: u64, node_ns: f64) -> u64 {
        if self.tick != now {
            self.tick = now;
            self.nodes = 0;
        }
        self.nodes += nodes;
        let d = think_ticks(self.nodes, node_ns);
        if d > 0 {
            self.resume = now + d + 1;
            self.resumed = true;
            self.nodes = 0;
        }
        d
    }
}
