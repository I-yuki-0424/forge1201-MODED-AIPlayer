//! Unit speed (TASK-20261208-094, docs/proposed/sim-real/unit-speed.md): wall time per part of the server's tick, kept only with SIM_PROF=1
//! (profiling only: no tick reads it; without the variable no clock is read).
use std::cell::Cell;
use std::time::Instant;

pub const NAMES: [&str; 16] = ["w10", "gen", "pre", "next", "ticker", "inside", "spawnState", "spawn", "mobs", "custom", "thunder", "stepTail", "fluidSweep", "track", "players", "answer"];
thread_local! { static ACC: Cell<[u64; 16]> = const { Cell::new([0; 16]) }; }

pub fn on() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_PROF").is_ok_and(|v| v == "1")) }
/// A start mark (None when off).
// wall: profiling only (SIM_PROF)
pub fn mark() -> Option<Instant> { if on() { Some(Instant::now()) } else { None } }
/// The time since `t` to part `k`, and `t` moved to now.
pub fn add(k: usize, t: &mut Option<Instant>) {
    if let Some(t0) = t.as_mut() {
        // wall: profiling only (SIM_PROF)
        let n = Instant::now();
        let d = n.duration_since(*t0).as_nanos() as u64;
        ACC.with(|a| { let mut v = a.get(); v[k] += d; a.set(v); });
        *t0 = n;
    }
}
/// The parts so far (ms), as `name=ms` pairs.
pub fn report() -> String {
    let v = ACC.with(|a| a.get());
    NAMES.iter().zip(v.iter()).map(|(n, ns)| format!("{n}={:.0}", *ns as f64 / 1e6)).collect::<Vec<_>>().join(" ")
}
