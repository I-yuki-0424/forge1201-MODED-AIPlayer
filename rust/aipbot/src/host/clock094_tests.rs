//! unit clock (TASK-20261208-094, docs/proposed/sim-real/unit-clock.md): the service's reconnect back-off and delayed save, and the
//! host's clocks, run on game time under `aipbot sim serve`: a clock that does not advance fires nothing, however much wall time passes.

use super::sched::Clocks;
use super::service::{backoff_due, save_due};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

fn cell(ms: f64) -> &'static AtomicU64 {
    Box::leak(Box::new(AtomicU64::new(ms.to_bits())))
}

#[test]
fn clock094_backoff_advances_with_game_time_only() {
    let c = cell(5000.0);
    let clocks = Clocks::virtual_in(c);
    let due = backoff_due(clocks.real(), 1000.0, 0);
    assert_eq!(due, 6000.0);
    std::thread::sleep(Duration::from_millis(30));
    assert!(
        clocks.real() < due,
        "a frozen game clock never reaches the reconnect"
    );
    c.store(5999.0f64.to_bits(), Ordering::SeqCst);
    assert!(clocks.real() < due);
    c.store(6000.0f64.to_bits(), Ordering::SeqCst);
    assert!(
        clocks.real() >= due,
        "1000 game ms later the reconnect is due"
    );
    // bots.js: x2 per attempt from 5 on no more, at most a minute
    assert_eq!(backoff_due(0.0, 1000.0, 3), 8000.0);
    assert_eq!(backoff_due(0.0, 1000.0, 9), 32000.0);
    assert_eq!(backoff_due(0.0, 5000.0, 5), 60000.0);
}

#[test]
fn clock094_save_debounce_waits_500_game_ms() {
    let c = cell(100.0);
    let clocks = Clocks::virtual_in(c);
    let dirty = Some(clocks.real());
    assert!(!save_due(None, 1e9), "nothing changed: no save");
    std::thread::sleep(Duration::from_millis(20));
    assert!(
        !save_due(dirty, clocks.real()),
        "frozen clock: the save never fires"
    );
    c.store(599.0f64.to_bits(), Ordering::SeqCst);
    assert!(!save_due(dirty, clocks.real()));
    c.store(600.0f64.to_bits(), Ordering::SeqCst);
    assert!(save_due(dirty, clocks.real()));
}

#[test]
fn clock094_virtual_clocks_ignore_wall_time() {
    let c = cell(0.0);
    let clocks = Clocks::virtual_in(c).with_epoch(1_000_000.0);
    let (r0, w0) = (clocks.real(), clocks.wall());
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!((clocks.real(), clocks.wall()), (r0, w0));
    assert_eq!(w0, 1_000_000.0);
    c.store(50.0f64.to_bits(), Ordering::SeqCst);
    assert_eq!((clocks.real(), clocks.wall()), (50.0, 1_000_050.0));
}
