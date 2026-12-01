//! src/experts/move3/stats.js: counters of the learned walk per window (the health row of every minute takes one) and since the start.
//! `recovered`: walks that had a failed action on the way and still arrived.

use crate::proto::json::Json;
use crate::skills::runner::j;

use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub calls: f64,
    pub ok: f64,
    pub refused: f64,
    /// reason -> count, in first-seen order
    pub fail: Vec<(String, f64)>,
    pub decisions: f64,
    pub action_fails: f64,
    pub with_fail: f64,
    pub recovered: f64,
    pub wall_ms: f64,
    pub plan_ms: f64,
    pub tool_ms: f64,
    pub fell_back: f64,
    pub fell_back_ok: f64,
}

/// stats.js `round`: non-integers to one decimal (`Math.round(v * 10) / 10`).
pub fn r1(v: f64) -> f64 {
    if v.fract() == 0.0 {
        v
    } else {
        aipcore::jsmath::round(v * 10.0) / 10.0
    }
}

impl Counts {
    pub fn to_json(&self) -> Json {
        let f = |v: f64| j::n(r1(v));
        j::o(vec![
            ("calls", f(self.calls)),
            ("ok", f(self.ok)),
            ("refused", f(self.refused)),
            (
                "fail",
                Json::Obj(self.fail.iter().map(|(k, v)| (k.clone(), f(*v))).collect()),
            ),
            ("decisions", f(self.decisions)),
            ("actionFails", f(self.action_fails)),
            ("withFail", f(self.with_fail)),
            ("recovered", f(self.recovered)),
            ("wallMs", f(self.wall_ms)),
            ("planMs", f(self.plan_ms)),
            ("toolMs", f(self.tool_ms)),
            ("fellBack", f(self.fell_back)),
            ("fellBackOk", f(self.fell_back_ok)),
        ])
    }
}

fn bump(v: &mut Vec<(String, f64)>, k: &str) {
    match v.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += 1.0,
        None => v.push((k.to_string(), 1.0)),
    }
}

static STATS: Mutex<(Option<Counts>, Option<Counts>)> = Mutex::new((None, None));

fn with<T>(f: impl FnOnce(&mut Counts, &mut Counts) -> T) -> T {
    let mut g = STATS.lock().unwrap_or_else(|e| e.into_inner());
    let (w, t) = &mut *g;
    f(
        w.get_or_insert_with(Counts::default),
        t.get_or_insert_with(Counts::default),
    )
}

/// stats.js `record(r, ms)`: r is walk3's result.
pub fn record(r: &Json, ms: f64) {
    with(|w, t| {
        for s in [w, t] {
            if r.get("reason").str() == Some("refused") {
                s.refused += 1.0;
                continue;
            }
            s.calls += 1.0;
            s.wall_ms += ms;
            let m = r.get("move3");
            let n = |k: &str| m.get(k).num().unwrap_or(0.0);
            s.decisions += n("decisions");
            s.action_fails += n("fails");
            s.plan_ms += n("ms");
            s.tool_ms += n("tool");
            let ok = r.get("ok").bool() == Some(true);
            if n("fails") > 0.0 {
                s.with_fail += 1.0;
                if ok {
                    s.recovered += 1.0;
                }
            }
            if ok {
                s.ok += 1.0;
            } else {
                bump(&mut s.fail, r.get("reason").str().unwrap_or("unknown"));
            }
        }
    })
}

/// stats.js `fallback(ok)`: the walk failed and the old chain took over.
pub fn fallback(ok: bool) {
    with(|w, t| {
        for s in [w, t] {
            s.fell_back += 1.0;
            if ok {
                s.fell_back_ok += 1.0;
            }
        }
    })
}

/// `take()`: the window, and a new one.
pub fn take() -> Json {
    with(|w, _| std::mem::take(w).to_json())
}
pub fn totals() -> Json {
    with(|_, t| t.to_json())
}
pub fn reset() {
    with(|w, t| {
        *w = Counts::default();
        *t = Counts::default();
    })
}
