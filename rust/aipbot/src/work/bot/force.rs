//! src/work/bot/force.js: when a bot that does nothing is pushed (the decision, pure; the service carries it out): `fall` (it has not moved
//! for 30 s and stands high: the block under it is broken) and `kill` (its units failed for 60 s, or a forced fall did not move it).

use crate::skills::world::K;
use std::collections::HashMap;

pub const STILL_MS: f64 = 30_000.0;
pub const ERROR_MS: f64 = 60_000.0;
pub const REPEAT_MS: f64 = 120_000.0;
pub const BUSY_MS: f64 = 20_000.0;

/// force.js WAITING: activities in which standing still is the job.
pub fn waiting(a: &str) -> bool {
    matches!(a, "idle" | "line" | "chest" | "bed" | "queued")
}
/// force.js NEEDS
pub fn needs(r: &str) -> bool {
    matches!(r, "missing_item" | "missing_tool")
}
/// force.js NOT_ERRORS
pub fn not_error(r: &str) -> bool {
    matches!(r, "cancelled" | "wrong_dimension")
}

#[derive(Clone, Debug, Default, PartialEq)]
struct S {
    born: f64,
    err_since: f64,
    last_ok: f64,
    fall_at: f64,
    last_force: f64,
    err_reason: Option<String>,
}

/// What the service sees of a bot (`decide`'s `v`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub working: bool,
    pub act: Option<String>,
    pub sub: Option<String>,
    pub still_ms: f64,
    /// None: unknown
    pub busy_ms: Option<f64>,
    pub high: bool,
    pub now: f64,
}

/// A push (`{action, cause, stillMs, errorMs}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Push {
    pub action: &'static str,
    pub cause: String,
    pub still_ms: f64,
    pub error_ms: f64,
}

/// force.js `Force`. `now`: the clock of `born` (a bot first seen).
pub struct Force {
    pub still_ms: f64,
    pub error_ms: f64,
    pub repeat_ms: f64,
    pub busy_ms: f64,
    bots: HashMap<String, S>,
    now: Box<dyn Fn() -> f64 + Send + Sync>,
}

impl Force {
    pub fn new(now: Box<dyn Fn() -> f64 + Send + Sync>) -> Force {
        Force {
            still_ms: STILL_MS,
            error_ms: ERROR_MS,
            repeat_ms: REPEAT_MS,
            busy_ms: BUSY_MS,
            bots: HashMap::new(),
            now,
        }
    }
    fn s(&mut self, name: &str) -> &mut S {
        let born = (self.now)();
        self.bots.entry(name.to_string()).or_insert_with(|| S {
            born,
            ..S::default()
        })
    }
    /// A unit's result: the error clock starts at the first failure after a success and stops at the next success.
    pub fn unit(&mut self, name: &str, ok: bool, reason: Option<&str>, now: f64) {
        let s = self.s(name);
        let r = reason.unwrap_or("");
        if ok || r == "died" || r == "disconnected" {
            s.err_since = 0.0;
            s.err_reason = None;
            s.fall_at = 0.0;
            if ok {
                s.last_ok = now;
            }
            return;
        }
        if not_error(r) || needs(r) {
            return;
        }
        if s.err_since == 0.0 {
            s.err_since = now;
            s.err_reason = Some(if r.is_empty() {
                "unknown".into()
            } else {
                r.to_string()
            });
        }
    }
    pub fn reset(&mut self, name: &str) {
        self.bots.remove(name);
    }
    /// What to do with the bot now, or None.
    pub fn decide(&mut self, name: &str, v: &View) -> Option<Push> {
        let (still_ms, error_ms, busy_ms, repeat_ms) =
            (self.still_ms, self.error_ms, self.busy_ms, self.repeat_ms);
        let s = self.s(name).clone();
        let now = v.now;
        if !v.working {
            return None;
        }
        let err_for = if s.err_since != 0.0 {
            now - s.err_since
        } else {
            0.0
        };
        if err_for >= error_ms {
            return Some(Push {
                action: "kill",
                cause: format!("errors:{}", s.err_reason.as_deref().unwrap_or("")),
                still_ms: v.still_ms,
                error_ms: err_for,
            });
        }
        let is_waiting =
            v.act.as_deref().is_some_and(waiting) || v.sub.as_deref().is_some_and(waiting);
        if v.busy_ms.is_some_and(|b| b < busy_ms) {
            return None;
        }
        let still = v.still_ms;
        let idle_since_ok = now - aipcore::jsmath::max(s.last_ok, s.born);
        if is_waiting || still < still_ms || idle_since_ok < still_ms {
            return None;
        }
        if s.fall_at != 0.0 && now - s.fall_at >= still_ms {
            return Some(Push {
                action: "kill",
                cause: "still_after_fall".into(),
                still_ms: still,
                error_ms: err_for,
            });
        }
        if v.high && s.fall_at == 0.0 && !(s.last_force != 0.0 && now - s.last_force < repeat_ms) {
            return Some(Push {
                action: "fall",
                cause: "still".into(),
                still_ms: still,
                error_ms: err_for,
            });
        }
        None
    }
    /// The service did it: the next push waits `repeat_ms`; a fall starts the clock for the kill that may follow.
    pub fn did(&mut self, name: &str, action: &str, now: f64) {
        let s = self.s(name);
        s.last_force = now;
        if action == "fall" {
            s.fall_at = now;
        } else {
            s.err_since = 0.0;
            s.err_reason = None;
            s.fall_at = 0.0;
        }
    }
}

fn free(k: K) -> bool {
    matches!(k, K::Air | K::Climb)
}

/// force.js `isHigh(kindAt, f, min, limit)`: free air of at least `min` cells below the block the bot stands on (or below its feet).
pub fn is_high(
    kind_at: &mut dyn FnMut(i32, i32, i32) -> K,
    f: [i32; 3],
    min: i32,
    limit: i32,
) -> bool {
    let under = kind_at(f[0], f[1] - 1, f[2]);
    let y = if free(under) { f[1] } else { f[1] - 1 };
    let mut n = 0;
    for d in 1..=limit {
        let k = kind_at(f[0], y - d, f[2]);
        if k == K::Unknown {
            return false;
        }
        if !free(k) {
            break;
        }
        n += 1;
    }
    n >= min
}

/// force.js `isAbyss(kindAt, f, limit)`: nothing at all to land on within `limit` cells.
pub fn is_abyss(kind_at: &mut dyn FnMut(i32, i32, i32) -> K, f: [i32; 3], limit: i32) -> bool {
    let under = kind_at(f[0], f[1] - 1, f[2]);
    let y = if free(under) { f[1] } else { f[1] - 1 };
    for d in 1..=limit {
        let k = kind_at(f[0], y - d, f[2]);
        if k == K::Unknown || !free(k) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fall_then_kill() {
        let mut f = Force::new(Box::new(|| 0.0));
        let v = |now: f64, still: f64| View {
            working: true,
            act: Some("unit".into()),
            still_ms: still,
            high: true,
            now,
            ..View::default()
        };
        assert_eq!(f.decide("a", &v(10_000.0, 40_000.0)), None);
        let p = f.decide("a", &v(40_000.0, 40_000.0)).map(|p| p.action);
        assert_eq!(p, Some("fall"));
        f.did("a", "fall", 40_000.0);
        assert_eq!(f.decide("a", &v(50_000.0, 50_000.0)), None);
        assert_eq!(
            f.decide("a", &v(70_000.0, 70_000.0)).map(|p| p.action),
            Some("kill")
        );
        f.unit("b", false, Some("stuck"), 1000.0);
        assert_eq!(
            f.decide("b", &v(61_000.0, 0.0)).map(|p| p.cause),
            Some("errors:stuck".to_string())
        );
    }

    #[test]
    fn high_and_abyss() {
        let mut k = |_: i32, y: i32, _: i32| if y >= 60 { K::Air } else { K::Solid };
        assert!(is_high(&mut k, [0, 64, 0], 2, 40));
        let mut k2 = |_: i32, y: i32, _: i32| if y == 63 { K::Solid } else { K::Air };
        assert!(is_abyss(&mut k2, [0, 64, 0], 40));
        assert!(!is_abyss(&mut k, [0, 64, 0], 40));
    }
}
