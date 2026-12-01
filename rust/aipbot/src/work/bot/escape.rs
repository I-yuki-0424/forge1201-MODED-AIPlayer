//! src/work/bot/escape.js: which fix after a failed move or dig. The same failure in the same place gets a different fix each time (jump,
//! sidestep, return, back off, wait, lift), not the same one again. Pure; the fixes are the env's.

/// escape.js ORDER
pub const ORDER: [&str; 6] = ["jump", "sidestep", "return", "back_off", "wait", "lift"];
pub const FORGET_MS: f64 = 120_000.0;
pub const MAX_AREAS: usize = 64;

/// One area's history: how often, when last, the directions already tried.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct H {
    pub n: u32,
    pub t: f64,
    pub dirs: Vec<[i32; 2]>,
}

/// The caller's history (a JS Map in insertion order: the most recent last).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History(pub Vec<(String, H)>);

impl History {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut H> {
        self.0.iter_mut().find(|e| e.0 == key).map(|e| &mut e.1)
    }
}

/// JS `Math.floor((Number(v) || 0) / 3)` of a feet coordinate.
fn c3(v: f64) -> i64 {
    let v = if v.is_nan() { 0.0 } else { v };
    (v / 3.0).floor() as i64
}

/// escape.js `areaKey(failure, pos)`: the reason and the 3x3x3 block the bot stands in.
pub fn area_key(reason: Option<&str>, pos: [f64; 3]) -> String {
    let r = match reason {
        Some(r) if !r.is_empty() => r,
        _ => "none",
    };
    format!("{r}@{},{},{}", c3(pos[0]), c3(pos[1]), c3(pos[2]))
}

/// escape.js `pick(history, level, failure, pos, now)`: the fix to try now and how often this failure was seen here before. The area's
/// entry moves to the end of the history; the oldest areas beyond MAX_AREAS are forgotten.
pub fn pick(
    history: &mut History,
    level: i32,
    reason: Option<&str>,
    pos: [f64; 3],
    now: f64,
) -> (&'static str, u32, String) {
    let key = area_key(reason, pos);
    let old = history
        .0
        .iter()
        .position(|e| e.0 == key)
        .map(|i| history.0.remove(i).1);
    let mut h = match old {
        Some(h) if now - h.t <= FORGET_MS => h,
        // (a NaN age keeps the old entry in JS too: `now - h.t > FORGET_MS` is false)
        Some(h) if (now - h.t).is_nan() => h,
        _ => H {
            n: 0,
            t: now,
            dirs: Vec::new(),
        },
    };
    let fix = ORDER[((h.n as i32 + (level - 2).clamp(0, 2)) as usize) % ORDER.len()];
    h.n += 1;
    h.t = now;
    let n = h.n - 1;
    history.0.push((key.clone(), h));
    while history.0.len() > MAX_AREAS {
        history.0.remove(0);
    }
    (fix, n, key)
}

/// escape.js `freshDirection(h, rnd)`: a direction not tried here yet (the four shuffled by `rnd` as V8 sorts with a random comparator).
pub fn fresh_direction(h: &mut H, rnd: &mut dyn FnMut() -> f64) -> [i32; 2] {
    let mut all = vec![[1, 0], [-1, 0], [0, 1], [0, -1]];
    super::v8sort::sort(&mut all, |_, _| rnd() - 0.5);
    let fresh: Vec<[i32; 2]> = all
        .iter()
        .copied()
        .filter(|d| !h.dirs.iter().any(|x| x == d))
        .collect();
    let d = if fresh.is_empty() { all[0] } else { fresh[0] };
    h.dirs.push(d);
    if h.dirs.len() > 8 {
        h.dirs.remove(0);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_through_the_fixes() {
        let mut h = History::default();
        let p = [10.0, 64.0, -4.0];
        let a: Vec<&str> = (0..7)
            .map(|i| pick(&mut h, 2, Some("stuck"), p, 1000.0 + f64::from(i)).0)
            .collect();
        assert_eq!(
            a,
            vec!["jump", "sidestep", "return", "back_off", "wait", "lift", "jump"]
        );
        assert_eq!(
            pick(&mut h, 4, Some("stuck"), [0.0, 0.0, 0.0], 0.0).0,
            "return"
        );
        assert_eq!(area_key(None, [-1.0, 64.0, 5.0]), "none@-1,21,1");
        // forgotten after two minutes
        assert_eq!(
            pick(&mut h, 2, Some("stuck"), p, 1000.0 + 200_000.0).0,
            "jump"
        );
    }
}
