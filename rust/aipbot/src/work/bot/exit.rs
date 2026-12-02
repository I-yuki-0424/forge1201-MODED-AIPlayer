//! src/work/bot/exit.js: leaving a pit. A way out on foot first (the planner finds one or not), else a lift for a long climb, else the
//! corridor to the nearest edge at the bot's depth, a pillar up to the ground outside, the step off, the last block taken away.
//! `inPit` / `sides` / `ground` are pure over the world (`PitWorld`).

use super::env::{out_json, BotEnv};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::K;
use crate::work::jobs::pit::{bare, line_cells, PitBox, PitWorld, C3};
use crate::work::jobs::pit_env::{detail_with, failed, ok_of, reason_of};

fn solid(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    w.kind(x, y, z) == K::Solid
}
fn air(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    w.kind(x, y, z) == K::Air
}
/// exit.js `standable(w, c)` (air for body and head, solid below)
pub fn standable(w: &dyn PitWorld, c: C3) -> bool {
    solid(w, c[0], c[1] - 1, c[2]) && air(w, c[0], c[1], c[2]) && air(w, c[0], c[1] + 1, c[2])
}

/// A side of the box: the edge cell inside at the bot's row and the column just outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub x: i32,
    pub z: i32,
    pub ox: i32,
    pub oz: i32,
}

/// exit.js `sides(box, f)`: nearest first.
pub fn sides(b: &PitBox, f: C3) -> Vec<Side> {
    let cx = b.x1.min(b.x0.max(f[0]));
    let cz = b.z1.min(b.z0.max(f[2]));
    let mut all = vec![
        Side {
            x: b.x0,
            z: cz,
            ox: b.x0 - 1,
            oz: cz,
        },
        Side {
            x: b.x1,
            z: cz,
            ox: b.x1 + 1,
            oz: cz,
        },
        Side {
            x: cx,
            z: b.z0,
            ox: cx,
            oz: b.z0 - 1,
        },
        Side {
            x: cx,
            z: b.z1,
            ox: cx,
            oz: b.z1 + 1,
        },
    ];
    all.sort_by_key(|s| (s.x - f[0]).abs() + (s.z - f[2]).abs());
    all
}

fn tree_ground(n: &str) -> bool {
    n.ends_with("_leaves")
        || n.ends_with("_log")
        || n.ends_with("_wood")
        || n.ends_with("_vine")
        || n.ends_with("_vines")
        || n == "vine"
}

/// exit.js `ground(w, box, side)`: the highest standable cell (not on a tree) up to six steps out and two to the side.
pub fn ground(w: &dyn PitWorld, b: &PitBox, s: &Side) -> Option<C3> {
    let top = 319.min(b.top + 4);
    let (ux, uz) = ((s.ox - s.x).signum(), (s.oz - s.z).signum());
    let mut best: Option<(C3, i32)> = None;
    for k in 1..=6 {
        for lat in -2..=2 {
            let x = s.x + ux * k + if uz != 0 { lat } else { 0 };
            let z = s.z + uz * k + if ux != 0 { lat } else { 0 };
            let mut y = top;
            while y >= b.bottom {
                if !standable(w, [x, y, z]) {
                    y -= 1;
                    continue;
                }
                if tree_ground(bare(w.name(x, y - 1, z).as_deref().unwrap_or(""))) {
                    y -= 1;
                    continue;
                }
                let d = k + lat.abs();
                if best.is_none_or(|(c, bd)| y > c[1] || (y == c[1] && d < bd)) {
                    best = Some(([x, y, z], d));
                }
                break;
            }
        }
    }
    best.map(|b| b.0)
}

fn rim(w: &dyn PitWorld, b: &PitBox, f: C3) -> Option<i32> {
    sides(b, f)
        .iter()
        .filter_map(|s| ground(w, b, s))
        .map(|g| g[1])
        .max()
}

/// exit.js `inPit(env, box)`.
pub fn in_pit(w: &dyn PitWorld, b: &PitBox, f: C3) -> bool {
    if f[0] < b.x0 - 1 || f[0] > b.x1 + 1 || f[2] < b.z0 - 1 || f[2] > b.z1 + 1 {
        return false;
    }
    match rim(w, b, f) {
        Some(r) => f[1] < r - 1,
        None => f[1] < b.top,
    }
}

fn lift_opts() -> (i32, i32, i32) {
    (3, 2, 3)
}

/// exit.js `leavePit(env, box, {corridorMax})`: {ok, how: already | walked | lifted | pillar, levels?, dug?} or the failure.
pub async fn leave_pit(env: &mut BotEnv, b: &PitBox, corridor_max: u32) -> Json {
    let f = env.feet();
    let order = sides(b, f);
    let r = rim(env, b, f);
    if f[1] > b.top || r.is_some_and(|r| f[1] >= r) {
        return j::o(vec![("ok", j::b(true)), ("how", j::s("already"))]);
    }
    for s in order.iter().take(2) {
        if let Some(g) = ground(env, b, s) {
            let m = env.exec_o("move_to", j::cell(g), false, None, None).await;
            if m.ok {
                return j::o(vec![("ok", j::b(true)), ("how", j::s("walked"))]);
            }
        }
    }
    let s = order[0];
    let grounds: Vec<C3> = {
        let mut v: Vec<C3> = order.iter().filter_map(|x| ground(env, b, x)).collect();
        v.sort_by(|a, c| c[1].cmp(&a[1]));
        v
    };
    let Some(g) = ground(env, b, &s).or_else(|| grounds.first().copied()) else {
        return failed(
            "unreachable",
            j::o(vec![
                ("why", j::s("no ground to step onto next to the pit")),
                (
                    "side",
                    j::o(vec![
                        ("x", j::i(s.x.into())),
                        ("z", j::i(s.z.into())),
                        ("ox", j::i(s.ox.into())),
                        ("oz", j::i(s.oz.into())),
                    ]),
                ),
            ]),
        );
    };
    let top = grounds.first().copied().unwrap_or(g);
    let (ra, dn, up) = lift_opts();
    if top[1] - f[1] > 8 {
        let l = env.lift_to(top, ra, dn, up, "job", "").await;
        if ok_of(&l) {
            return j::o(vec![
                ("ok", j::b(true)),
                ("how", j::s("lifted")),
                ("levels", j::i((top[1] - f[1]).into())),
                ("dug", j::i(0)),
            ]);
        }
    }
    let at = [s.x, f[1], s.z];
    let mut dug = 0;
    for _ in 0..corridor_max {
        let here = env.feet();
        if here[0] == at[0] && here[2] == at[2] {
            break;
        }
        if standable(env, at)
            && env
                .exec_o("move_to", j::cell(at), false, None, None)
                .await
                .ok
        {
            break;
        }
        let next = line_cells(here, at, here[1])
            .into_iter()
            .find(|c| !air(env, c[0], c[1], c[2]) || !air(env, c[0], c[1] + 1, c[2]));
        let Some(next) = next else {
            break;
        };
        for c in [next, [next[0], next[1] + 1, next[2]]] {
            if air(env, c[0], c[1], c[2]) {
                continue;
            }
            let a = j::o(vec![
                ("x", j::i(c[0].into())),
                ("y", j::i(c[1].into())),
                ("z", j::i(c[2].into())),
                ("collect", j::b(false)),
            ]);
            let mut r = out_json(&env.exec_o("mine", a, false, None, None).await);
            if !ok_of(&r) && reason_of(&r) == Some("missing_tool") {
                r = out_json(&env.run_o("mine_hand", j::cell(c)).await);
            }
            if !ok_of(&r) && !air(env, c[0], c[1], c[2]) {
                let d = detail_with(&r, vec![("stage", j::s("corridor")), ("cell", j::cell(c))]);
                return j::o(vec![
                    ("ok", j::b(false)),
                    ("reason", r.get("reason").clone()),
                    ("detail", d),
                ]);
            }
            dug += 1;
        }
        let _ = env
            .exec_o("move_to", j::cell(next), false, None, None)
            .await;
    }
    let here = env.feet();
    if here[0] != at[0] || here[2] != at[2] {
        let l = env.lift_to(g, ra, dn, up, "job", "").await;
        if ok_of(&l) {
            return j::o(vec![
                ("ok", j::b(true)),
                ("how", j::s("lifted")),
                ("dug", j::i(dug)),
            ]);
        }
        return failed(
            "unreachable",
            j::o(vec![
                (
                    "why",
                    j::s("could not reach the edge of the pit at this depth"),
                ),
                ("at", j::cell(at)),
                ("here", j::cell(here)),
                ("dug", j::i(dug)),
            ]),
        );
    }
    let levels = g[1] - here[1];
    if levels < 1 {
        return j::o(vec![("ok", j::b(true)), ("how", j::s("already"))]);
    }
    let p = out_json(
        &env.run_o("pillar", j::o(vec![("levels", j::i(levels.into()))]))
            .await,
    );
    if !ok_of(&p) {
        let d = detail_with(
            &p,
            vec![
                ("stage", j::s("pillar")),
                ("levels", j::i(levels.into())),
                ("dug", j::i(dug)),
            ],
        );
        return j::o(vec![
            ("ok", j::b(false)),
            ("reason", p.get("reason").clone()),
            ("detail", d),
        ]);
    }
    let out = ground(env, b, &s);
    let m = match out {
        Some(o) => Some(out_json(
            &env.exec_o("move_to", j::cell(o), false, None, None).await,
        )),
        None => None,
    };
    if !m.as_ref().is_some_and(ok_of) {
        let reason = m
            .as_ref()
            .and_then(|m| reason_of(m).map(str::to_string))
            .unwrap_or_else(|| "unreachable".into());
        let mut d = vec![("why", j::s("could not step off the pillar"))];
        let top = p.get("detail").get("top");
        if !top.absent() {
            d.push(("top", top.clone()));
        }
        return failed(&reason, j::o(d));
    }
    let last = p.get("detail").get("last");
    let last = (!last.absent() && !last.is_null()).then(|| crate::work::jobs::pit_env::c3(last));
    let _ = super::climb::finish_pillar(env, last).await;
    j::o(vec![
        ("ok", j::b(true)),
        ("how", j::s("pillar")),
        ("levels", j::i(levels.into())),
        ("dug", j::i(dug)),
    ])
}
