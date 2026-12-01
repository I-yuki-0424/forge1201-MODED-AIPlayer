//! src/experts/route/router.js: the chunk-exit walk. For a target the policy decides, chunk by chunk, where to leave the chunk the bot stands
//! in; the action layer's `move_to` walks between such cells; in the destination chunk the policy makes waypoints, one per 3 blocks of the
//! straight-line distance. A failed move is remembered (tabu); chunks already walked count. The decision is aipcore::route::decide over
//! the bot's world view and the planner's reach (skills::planner::reachable, 2,500 cells, radius 32).

use super::policy::Params;
use crate::nav::env::{exec, Env, ExecO, R};
use crate::proto::json::Json;
use crate::skills::planner;
use crate::skills::runner::j;
use crate::skills::world::{standable, Wv};
use aipcore::jsmath::{hypot, round};
use aipcore::route::{decide, Cells, Input};

pub const VIA: usize = 10;
pub const NEAR: f64 = 3.0;
pub const MAX_DECISIONS: f64 = 120.0;
pub const PATIENCE: u32 = 8;
pub const GAIN: f64 = 2.0;
pub const MAX_FAILS_ROW: u32 = 4;
pub const WP_EVERY: f64 = 3.0;
pub const REACH_NODES: f64 = 2500.0;
pub const REACH_RADIUS: i32 = 32;

fn fatal(r: &str) -> bool {
    matches!(r, "died" | "disconnected" | "cancelled")
}
fn chunk_of(v: i32) -> i32 {
    v.div_euclid(16)
}
fn hd(a: [i32; 3], x: i32, z: i32) -> f64 {
    hypot([f64::from(a[0] - x), f64::from(a[2] - z)])
}

/// candidates.js `stands(w, x, z, y0, y1)`: standable levels of the column, top first.
pub fn stands(w: &mut Wv, x: i32, z: i32, y0: i32, y1: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut y = y1;
    while y >= y0 {
        if standable(w, x, y, z) {
            out.push(y);
        }
        y -= 1;
    }
    out
}

/// router.js `levelOf(w, to, here)`.
pub fn level_of(w: &mut Wv, to: &To, here: [i32; 3]) -> Option<i32> {
    if let Some(y) = to.y {
        return Some(y);
    }
    if let Some(l) = to.level {
        return Some(l);
    }
    let mut ys = stands(
        w,
        to.x,
        to.z,
        (-63).max(here[1] - 24),
        318.min(here[1] + 24),
    );
    ys.sort_by_key(|y| (y - here[1]).abs());
    ys.first().copied()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct To {
    pub x: i32,
    pub z: i32,
    pub y: Option<i32>,
    pub level: Option<i32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    pub near: Option<f64>,
    pub near_y: Option<f64>,
    pub max_decisions: Option<f64>,
    pub back: bool,
    pub no_frontier: bool,
}

struct AvoidRules<'w, 'a>(&'w mut Wv<'a>);
impl aipcore::world::Rules for AvoidRules<'_, '_> {
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> f64 {
        if kind == aipcore::route::RULE_AVOID_FLOOR && self.0.avoid_floor(x, y, z) {
            1.0
        } else {
            0.0
        }
    }
}

/// router.js `route(env, to, o)`: {ok: true, legs, walked, route} or {ok: false, reason, detail: {legs, at, remaining, ...}, route}.
pub async fn route(env: &mut dyn Env, to: To, o: Opts, model: &Params) -> Json {
    let near = o.near.unwrap_or(NEAR);
    let max_dec = o
        .max_decisions
        .filter(|m| *m != 0.0)
        .unwrap_or(MAX_DECISIONS);
    let h0 = env.here();
    let mut visits: Vec<(i32, i32, f64)> = vec![(chunk_of(h0[0]), chunk_of(h0[2]), 1.0)];
    let mut failed: Vec<(i32, i32, i32)> = Vec::new();
    let mut prev: Option<(i32, i32)> = None;
    let mut mv: Option<(f64, f64)> = None;
    let mut st: Vec<(String, Json)> = vec![
        ("decisions".into(), j::n(0.0)),
        ("fails".into(), j::n(0.0)),
        ("prepMs".into(), j::n(0.0)),
        ("thinkMs".into(), j::n(0.0)),
        ("thinkMaxMs".into(), j::n(0.0)),
        ("execMs".into(), j::n(0.0)),
        ("model".into(), j::s(&model.name)),
        ("reachNodes".into(), j::n(0.0)),
    ];
    fn add(st: &mut Vec<(String, Json)>, k: &str, v: f64) {
        match st.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = j::n(e.1.num().unwrap_or(0.0) + v),
            None => st.push((k.to_string(), j::n(0.0 + v))),
        }
    }
    let start = env.here();
    let (mut legs, mut stalls, mut fails_row, mut no_gain) = (0u32, 0u32, 0u32, 0u32);
    let mut best = hd(start, to.x, to.z);
    let mut wp: Option<(i32, i32)> = None;
    let mut last: Option<R> = None;
    let mut ty: Option<i32> = None;
    let out = |st: &Vec<(String, Json)>, r: Json| {
        j::merge(r, j::o(vec![("route", Json::Obj(st.clone()))]))
    };
    macro_rules! fail {
        ($reason:expr, $detail:expr) => {{
            let at = env.here();
            let base = j::o(vec![
                ("legs", j::n(f64::from(legs))),
                ("at", j::cell(at)),
                ("remaining", j::n(round(hd(at, to.x, to.z)))),
            ]);
            return out(
                &st,
                j::o(vec![
                    ("ok", j::b(false)),
                    ("reason", j::s($reason)),
                    ("detail", j::merge(base, $detail)),
                ]),
            );
        }};
    }
    let mut decisions = 0.0;
    while decisions < max_dec {
        if env.cancel().is_set() {
            return out(
                &st,
                j::o(vec![
                    ("ok", j::b(false)),
                    ("reason", j::s("cancelled")),
                    ("detail", j::o(vec![("legs", j::n(f64::from(legs)))])),
                ]),
            );
        }
        if env.wrong_dim() {
            return out(&st, j::o(vec![("ok", j::b(false)), ("reason", j::s("wrong_dimension")), ("detail", j::o(vec![("legs", j::n(f64::from(legs))), ("why", j::s("the bot is not in the dimension of the target (a respawn): the coordinates are not this dimension's"))]))]));
        }
        let here = env.here();
        let d = hd(here, to.x, to.z);
        if ty.is_none() {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            ty = level_of(&mut Wv::of(&b, &rules), &to, here);
        }
        let v_ok = to
            .level
            .is_none_or(|l| f64::from((here[1] - l).abs()) <= o.near_y.unwrap_or(8.0));
        if wp.is_some_and(|w| w.0 <= 0) && !v_ok && d > near {
            wp = None;
        }
        if v_ok && (d <= near || wp.is_some_and(|w| w.0 <= 0)) {
            if let Some(y) = to.y {
                if here[1] != y || d > 0.5 {
                    let t0 = env.now();
                    let r = exec(env, "move_to", j::cell([to.x, y, to.z]), ExecO::default()).await;
                    add(&mut st, "execMs", env.now() - t0);
                    if !r.ok {
                        let det =
                            j::merge(obj(&r.detail), j::o(vec![("stage", j::s("last step"))]));
                        fail!(r.reason(), det);
                    }
                }
            }
            return out(
                &st,
                j::o(vec![
                    ("ok", j::b(true)),
                    ("legs", j::n(f64::from(legs))),
                    (
                        "walked",
                        j::n(round(hd(start, env.here()[0], env.here()[2]))),
                    ),
                ]),
            );
        }
        let here0 = env.here();
        let in_dest = chunk_of(here[0]) == chunk_of(to.x) && chunk_of(here[2]) == chunk_of(to.z);
        let d3 = match ty {
            None => d,
            Some(t) => hypot([d, f64::from(t - here[1])]),
        };
        if in_dest && wp.is_none() {
            let n = (d3 / WP_EVERY).floor() as i32;
            wp = Some((n, n));
        }
        let t0 = env.now();
        let decided = {
            let io = env.io().clone();
            let rules = env.rules().clone();
            let b = io.bot();
            let reach = planner::reachable(&b, &rules, here, REACH_NODES, REACH_RADIUS);
            let flat: Vec<f64> = reach
                .cells
                .iter()
                .flat_map(|c| [f64::from(c.0), f64::from(c.1), f64::from(c.2), c.3])
                .collect();
            let mut w = Wv::of(&b, &rules);
            let world = w.view().map(crate::skills::planner::Dyn);
            let table = crate::nav::plan::table_rc(&b);
            let use_rules = w.has_avoid();
            let r = match (world, model.model()) {
                (Some(world), Some(m)) => {
                    let mut cells = Cells::new(world, &table, AvoidRules(&mut w), use_rules);
                    let inp = Input {
                        here: (here[0], here[1], here[2]),
                        to: (to.x, to.z),
                        ty,
                        in_dest,
                        wp_left: wp.map_or(0, |w| w.0),
                        stalls: f64::from(stalls),
                        legs: f64::from(legs),
                        fails_leg: f64::from(fails_row),
                        back: stalls >= 2 || o.back,
                        no_frontier: o.no_frontier,
                        reach: &flat,
                        radius: f64::from(REACH_RADIUS),
                        complete: (reach.cells.len() as f64) < REACH_NODES,
                        visits: &visits,
                        failed: &failed,
                        prev,
                        mv,
                    };
                    decide(&mut cells, &inp, &m).map(|dc| {
                        let c = dc.cands[dc.pick];
                        let way = if c.rc.is_some() {
                            reach.path([c.x, c.y, c.z])
                        } else {
                            None
                        };
                        (
                            c,
                            dc.cands.len(),
                            dc.scores[dc.pick],
                            reach.cells.len(),
                            way,
                        )
                    })
                }
                _ => None,
            };
            r
        };
        let Some((c, _k, _score, nodes, way)) = decided else {
            let (reason, det) = match last.as_ref() {
                Some(l) => (l.reason().to_string(), obj(&l.detail)),
                None => ("unreachable".to_string(), j::o(vec![])),
            };
            let det = j::merge(
                det,
                j::o(vec![(
                    "why",
                    j::s("no cell to stand on at the border of the chunk toward the target"),
                )]),
            );
            fail!(&reason, det);
        };
        add(&mut st, "reachNodes", nodes as f64);
        add(&mut st, "prepMs", env.now() - t0);
        add(&mut st, "decisions", 1.0);
        decisions += 1.0;
        let t2 = env.now();
        let mut r = exec(env, "move_to", j::cell([c.x, c.y, c.z]), ExecO::default()).await;
        if !r.ok && !fatal(r.reason()) && c.rc.is_some() {
            if let Some(way) = way {
                add(&mut st, "via", 1.0);
                if way.len() > 2 {
                    r = R::ok();
                    let mut i = VIA;
                    while i < way.len() + VIA - 1 && r.ok {
                        let qi = i.min(way.len() - 1);
                        let q = way[qi];
                        r = exec(env, "move_to", j::cell(q), ExecO::default()).await;
                        if r.ok && qi == way.len() - 1 {
                            break;
                        }
                        i += VIA;
                    }
                }
            }
        }
        add(&mut st, "execMs", env.now() - t2);
        if r.ok {
            let after = env.here();
            let key = (chunk_of(after[0]), chunk_of(after[2]));
            let fresh = !visits.iter().any(|v| (v.0, v.1) == key);
            let da = hd(after, to.x, to.z);
            mv = Some((
                f64::from(after[0] - here0[0]),
                f64::from(after[2] - here0[2]),
            ));
            prev = Some((chunk_of(here0[0]), chunk_of(here0[2])));
            match visits.iter_mut().find(|v| (v.0, v.1) == key) {
                Some(v) => v.2 += 1.0,
                None => visits.push((key.0, key.1, 1.0)),
            }
            legs += 1;
            fails_row = 0;
            if in_dest {
                if let Some(w) = wp.as_mut() {
                    w.0 -= 1;
                }
            }
            if fresh || da < best - GAIN {
                no_gain = 0;
            } else {
                no_gain += 1;
                if no_gain >= PATIENCE {
                    fail!("stuck", j::o(vec![("why", j::s("8 legs in a row ended in chunks already walked, no closer than 2 blocks"))]));
                }
            }
            best = f64::min(best, da);
            continue;
        }
        add(&mut st, "fails", 1.0);
        fails_row += 1;
        last = Some(r.clone());
        if fatal(r.reason()) {
            return out(
                &st,
                j::o(vec![
                    ("ok", j::b(false)),
                    ("reason", j::s(r.reason())),
                    ("detail", j::o(vec![("legs", j::n(f64::from(legs)))])),
                ]),
            );
        }
        failed.push((c.x, c.y, c.z));
        if fails_row >= 2 {
            stalls += 1;
        }
        if fails_row >= MAX_FAILS_ROW {
            let det = j::merge(
                obj(&r.detail),
                j::o(vec![
                    ("why", j::s("4 exits in a row could not be walked")),
                    ("tried", j::cell([c.x, c.y, c.z])),
                ]),
            );
            fail!(r.reason(), det);
        }
    }
    let why = format!("more than {} decisions", crate::nav::go::num_text(max_dec));
    fail!("timeout", j::o(vec![("why", j::s(&why))]));
}

fn obj(d: &Json) -> Json {
    match d {
        Json::Obj(_) => d.clone(),
        _ => j::o(vec![]),
    }
}
