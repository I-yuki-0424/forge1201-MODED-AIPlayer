//! src/experts/route/stats.js: how often the chunk-exit router and the old leg walk were asked, how they ended, what the router cost; one
//! window (`take`) and totals since the start. Pure bookkeeping.

use crate::experts::move3::stats::r1;
use crate::proto::json::Json;
use crate::skills::runner::j;
use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq)]
struct Part {
    calls: f64,
    ok: f64,
    fail: Vec<(String, f64)>,
    legs: f64,
    decisions: f64,
    move_fails: f64,
    prep_ms: f64,
    think_ms: f64,
    think_max_ms: f64,
    exec_ms: f64,
    wall_ms: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Win {
    router: Part,
    legacy: Part,
    final_: Part,
}

fn bump(v: &mut Vec<(String, f64)>, k: &str) {
    match v.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += 1.0,
        None => v.push((k.to_string(), 1.0)),
    }
}

fn fails(v: &[(String, f64)]) -> Json {
    Json::Obj(v.iter().map(|(k, n)| (k.clone(), j::n(r1(*n)))).collect())
}

impl Win {
    fn to_json(&self) -> Json {
        let f = |v: f64| j::n(r1(v));
        let r = &self.router;
        j::o(vec![
            (
                "router",
                j::o(vec![
                    ("calls", f(r.calls)),
                    ("ok", f(r.ok)),
                    ("fail", fails(&r.fail)),
                    ("legs", f(r.legs)),
                    ("decisions", f(r.decisions)),
                    ("moveFails", f(r.move_fails)),
                    ("prepMs", f(r.prep_ms)),
                    ("thinkMs", f(r.think_ms)),
                    ("thinkMaxMs", f(r.think_max_ms)),
                    ("execMs", f(r.exec_ms)),
                    ("wallMs", f(r.wall_ms)),
                ]),
            ),
            (
                "legacy",
                j::o(vec![
                    ("calls", f(self.legacy.calls)),
                    ("ok", f(self.legacy.ok)),
                    ("fail", fails(&self.legacy.fail)),
                    ("wallMs", f(self.legacy.wall_ms)),
                ]),
            ),
            (
                "final",
                j::o(vec![
                    ("calls", f(self.final_.calls)),
                    ("ok", f(self.final_.ok)),
                    ("fail", fails(&self.final_.fail)),
                ]),
            ),
        ])
    }
}

static STATS: Mutex<(Option<Win>, Option<Win>)> = Mutex::new((None, None));

fn with<T>(f: impl FnOnce(&mut Win, &mut Win) -> T) -> T {
    let mut g = STATS.lock().unwrap_or_else(|e| e.into_inner());
    let (w, t) = &mut *g;
    f(
        w.get_or_insert_with(Win::default),
        t.get_or_insert_with(Win::default),
    )
}

/// stats.js `record(kind, r, ms)`: kind 'router' | 'legacy'.
pub fn record(router: bool, r: &Json, ms: f64) {
    with(|w, t| {
        for s in [w, t] {
            let x = if router { &mut s.router } else { &mut s.legacy };
            x.calls += 1.0;
            x.wall_ms += ms;
            if r.get("ok").bool() == Some(true) {
                x.ok += 1.0;
            } else {
                bump(&mut x.fail, r.get("reason").str().unwrap_or("unknown"));
            }
            let q = r.get("route");
            if router && !q.absent() {
                let legs = r
                    .get("legs")
                    .num()
                    .filter(|v| *v != 0.0)
                    .or_else(|| r.get("detail").get("legs").num())
                    .unwrap_or(0.0);
                x.legs += legs;
                let n = |k: &str| q.get(k).num().unwrap_or(0.0);
                x.decisions += n("decisions");
                x.move_fails += n("fails");
                x.prep_ms += n("prepMs");
                x.think_ms += n("thinkMs");
                x.think_max_ms = aipcore::jsmath::max(x.think_max_ms, n("thinkMaxMs"));
                x.exec_ms += n("execMs");
            }
        }
    })
}

/// stats.js `final(r)`: the outcome the caller of env.travel saw.
pub fn final_(r: &Json) {
    with(|w, t| {
        for s in [w, t] {
            s.final_.calls += 1.0;
            if r.get("ok").bool() == Some(true) {
                s.final_.ok += 1.0;
            } else {
                bump(
                    &mut s.final_.fail,
                    r.get("reason").str().unwrap_or("unknown"),
                );
            }
        }
    })
}

pub fn take() -> Json {
    with(|w, _| std::mem::take(w).to_json())
}
pub fn totals() -> Json {
    with(|_, t| t.to_json())
}
pub fn reset() {
    with(|w, t| {
        *w = Win::default();
        *t = Win::default();
    })
}
