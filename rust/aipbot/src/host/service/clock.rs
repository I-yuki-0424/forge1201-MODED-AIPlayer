//! The harness's grant of game time (docs/proposed/bot-rust/harness-clock.md). Under `aipbot sim serve --pace follow` the JS harness's
//! clock IS the host's game clock (scripts/sim/front/follow.js): the host pushes `clock` events, and a harness with nothing in flight
//! (no RCON or socket request unanswered) and only timers left asks `clock {until}`: the game may run as fast as the CPU allows up to
//! `until`, because nothing the harness could do happens before its next timer. Every other request withdraws the grant (the harness is
//! acting again), so the game is back at its pace while the harness works, as before. On a live host (`aipbot serve`) a grant is
//! answered and ignored: a real server paces itself.

use crate::proto::json::Json;
use crate::skills::runner::j;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// A call that wakes the simulation thread from its pacing wait.
pub type Waker = Box<dyn Fn() + Send>;

/// One pending grant (game ms; 0 = none), whether the host follows grants at all, and who is woken when a grant arrives.
#[derive(Default)]
pub struct Gate {
    until: AtomicU64,
    follow: AtomicBool,
    late: AtomicU64,
    waker: Mutex<Option<Waker>>,
}

impl Gate {
    /// The simulated host follows grants (`--pace follow`).
    pub fn enable(&self) {
        self.follow.store(true, Ordering::SeqCst);
    }
    /// Called on every grant: the simulated host's pacing wait ends at once instead of at its tick (a request costs its round trip).
    pub fn set_waker(&self, w: Waker) {
        if let Ok(mut g) = self.waker.lock() {
            *g = Some(w);
        }
    }
    pub fn follows(&self) -> bool {
        self.follow.load(Ordering::SeqCst)
    }
    /// A `clock` request: the new grant replaces the old one (0 withdraws it). The answer is the host's game time.
    pub fn grant(&self, until: f64, now: f64) -> Json {
        let f = self.follows();
        if f {
            self.until.store(until.max(0.0).to_bits(), Ordering::SeqCst);
            let w = self.waker.lock();
            if let Ok(w) = w {
                if let Some(wake) = w.as_ref() {
                    wake();
                }
            }
        }
        j::o(vec![("t", j::n(now)), ("follow", j::b(f))])
    }
    /// A harness request that came while a grant was running (it then took effect at a wall-time-dependent tick): the first 20 are
    /// logged with the game time, so a run that is not repeatable says which request of the harness was not counted as in flight.
    pub fn late(&self, what: &str, now: f64) {
        let n = self.late.fetch_add(1, Ordering::SeqCst);
        if n < 20 {
            println!(
                "[det] a request during a grant at {now:.0} ms: {}",
                what.chars().take(120).collect::<String>()
            );
        }
    }
    /// Any other request or RCON command: the harness acts, the game goes back to its pace.
    pub fn withdraw(&self) {
        self.until.store(0f64.to_bits(), Ordering::SeqCst);
    }
    /// The granted game time, if one is pending.
    pub fn until(&self) -> Option<f64> {
        let u = f64::from_bits(self.until.load(Ordering::SeqCst));
        (u > 0.0).then_some(u)
    }
    /// The grant `u` was reached: cleared unless a newer one replaced it meanwhile.
    pub fn reached(&self, u: f64) {
        let _ = self.until.compare_exchange(
            u.to_bits(),
            0f64.to_bits(),
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }
}

/// Is this pushed line an event the harness may act on (it then withdraws a grant)? Everything but views, notes and clock events.
pub fn acts_on(line: &str) -> bool {
    const PASSIVE: [&str; 3] = [r#"{"ev":"views""#, r#"{"ev":"note""#, r#"{"ev":"clock""#];
    line.starts_with(r#"{"ev":""#) && !PASSIVE.iter().any(|p| line.starts_with(p))
}

/// The `clock` event: the host's game time (ms) at a tick boundary.
pub fn event(t: f64) -> String {
    super::proto::event("clock", j::o(vec![("t", j::n(t))]))
}

/// The `clock` event with the traffic of the simulator's outside clients (`ext`: connections, closed, bytes in, bytes out;
/// net::mem::external_counts) once one has connected: the harness that runs them grants time only when its own counts agree (unit SIMDET2).
pub fn event_ext(t: f64, ext: [u64; 4]) -> String {
    if ext[0] == 0 {
        return event(t);
    }
    let e = j::a(ext.iter().map(|v| j::n(*v as f64)).collect());
    super::proto::event("clock", j::o(vec![("t", j::n(t)), ("ext", e)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_is_held_until_reached_or_replaced() {
        let g = Gate::default();
        // a live host answers and ignores
        assert_eq!(g.grant(500.0, 100.0).get("follow").bool(), Some(false));
        assert_eq!(g.until(), None);
        g.enable();
        g.grant(500.0, 100.0);
        assert_eq!(g.until(), Some(500.0));
        // replaced before it was reached: the old target does not clear the new one
        g.grant(900.0, 450.0);
        g.reached(500.0);
        assert_eq!(g.until(), Some(900.0));
        g.reached(900.0);
        assert_eq!(g.until(), None);
        g.grant(1200.0, 950.0);
        g.withdraw();
        assert_eq!(g.until(), None);
        g.grant(0.0, 950.0);
        assert_eq!(g.until(), None);
        assert_eq!(event(1250.0), r#"{"ev":"clock","d":{"t":1250}}"#);
        assert_eq!(event_ext(1250.0, [0; 4]), event(1250.0));
        assert_eq!(
            event_ext(50.0, [1, 0, 30, 4000]),
            r#"{"ev":"clock","d":{"t":50,"ext":[1,0,30,4000]}}"#
        );
        assert!(!acts_on(&event_ext(50.0, [1, 0, 30, 4000])));
        assert!(!acts_on(&event(1250.0)));
        assert!(!acts_on(r#"{"ev":"views","d":{}}"#));
        assert!(!acts_on(r#"{"ev":"note","d":{}}"#));
        assert!(acts_on(r#"{"ev":"cmd","d":{}}"#));
        assert!(acts_on(r#"{"ev":"script","d":{}}"#));
        assert!(!acts_on(r#"{"id":3,"ok":true,"r":{}}"#));
    }

    #[test]
    fn a_grant_wakes_the_simulation_thread() {
        let g = Gate::default();
        let (tx, rx) = std::sync::mpsc::channel::<u8>();
        g.set_waker(Box::new(move || {
            let _ = tx.send(1);
        }));
        // not following: no grant, nobody woken
        g.grant(500.0, 100.0);
        assert!(rx.try_recv().is_err());
        g.enable();
        g.grant(500.0, 100.0);
        assert_eq!(rx.try_recv().ok(), Some(1));
        g.withdraw();
        assert!(rx.try_recv().is_err());
    }
}
