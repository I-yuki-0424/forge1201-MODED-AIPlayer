//! Fast mode (TASK-20261211-095): `SIM_FAST=1` turns on every fast-mode feature of the server (they trade exact vanilla behaviour far from
//! the players for speed; docs/proposed/sim-real/unit-fast-*.md); `SIM_<FEATURE>=0|1` overrides one feature. Off by default.

/// SIM_FAST=1, read once.
pub fn on() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_FAST").is_ok_and(|v| v == "1")) }
/// One feature's switch: its own variable (`0` or `1`) wins, else the umbrella.
pub fn feature(var: &str) -> bool { match std::env::var(var).as_deref() { Ok("1") => true, Ok("0") => false, _ => on() } }
