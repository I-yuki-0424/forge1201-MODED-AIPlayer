//! The client clock at the server's tick rate: src/transport/time_scale.js. The game-time clock (`performance.now()` as the JS scales it)
//! runs `k` times as fast as the real one, continuous across changes of `k`; the physics poll comes every 50 / k real ms, one tick per poll
//! (`maxCatchupTicks: 1`). `k` starts at GAME_SPEED and follows `set_ticking_state` (rate / 20, clamped to 0.1..10). The JS keeps one rate per
//! process (every bot of a process plays on one server); here one [`TimeScale`] per server.

pub const MIN: f64 = 0.1;
pub const MAX: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeScale {
    k: f64,
    base_real: f64,
    base_scaled: f64,
}

impl TimeScale {
    /// A clock at rate `k` whose game time equals real time `real` (ms) now.
    pub fn new(real: f64, k: f64) -> TimeScale {
        let mut t = TimeScale {
            k: 1.0,
            base_real: real,
            base_scaled: real,
        };
        let _ = t.set(real, k);
        t
    }
    pub fn scale(&self) -> f64 {
        self.k
    }
    /// Game time (ms) at real time `real` (ms).
    pub fn now(&self, real: f64) -> f64 {
        self.base_scaled + (real - self.base_real) * self.k
    }
    /// The real period of the physics poll (ms).
    pub fn period(&self) -> f64 {
        50.0 / self.k
    }
    /// `setTimeScale(next)` at real time `real`: refuses a rate outside [MIN, MAX] (JS throws); returns the rate in force.
    pub fn set(&mut self, real: f64, next: f64) -> Result<f64, String> {
        if !(MIN..=MAX).contains(&next) {
            return Err(format!("time scale must be in [{MIN}, {MAX}], got {next}"));
        }
        if next == self.k {
            return Ok(self.k);
        }
        self.base_scaled += (real - self.base_real) * self.k;
        self.base_real = real;
        self.k = next;
        Ok(self.k)
    }
    /// `follow(bot)`'s handler of `set_ticking_state`: the clock at rate / 20, clamped. None when the rate is not positive (ignored).
    pub fn ticking_state(&mut self, real: f64, tick_rate: f64) -> Option<f64> {
        // `!(rate > 0)` in JS: NaN is refused too
        if tick_rate.is_nan() || tick_rate <= 0.0 {
            return None;
        }
        let want = tick_rate / 20.0;
        self.set(
            real,
            aipcore::jsmath::min(MAX, aipcore::jsmath::max(MIN, want)),
        )
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_across_changes_and_clamped() {
        let mut c = TimeScale::new(1000.0, 1.0);
        assert_eq!(c.now(1100.0), 1100.0);
        assert_eq!(c.ticking_state(1100.0, 80.0), Some(4.0));
        assert_eq!(c.now(1100.0), 1100.0);
        assert_eq!(c.now(1112.5), 1150.0);
        assert_eq!(c.period(), 12.5);
        assert_eq!(c.ticking_state(1200.0, 1000.0), Some(10.0));
        assert_eq!(c.ticking_state(1200.0, 0.0), None);
        assert!(c.set(0.0, 11.0).is_err());
    }
}
