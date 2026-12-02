//! moves.js `climbTo`, `finishPillar`, `approachCells`: the operator's `move_to` climbs when there is no way up on foot (a pillar of
//! temporary blocks under the feet, the last one taken away again). Over a [`BotEnv`] (`env.exec`, `env.run`, `env.w`, `env.temp`).

use super::env::BotEnv;
use crate::proto::json::Json;
use crate::skills::runner::{j, Outcome};
use crate::skills::world::{Wv, K};
use crate::work::shared::write;

/// moves.js WALK_FAILS
const WALK_FAILS: [&str; 4] = ["unreachable", "stuck", "timeout", "not_confirmed"];

fn reason(o: &Outcome) -> Json {
    o.reason.map_or(Json::Null, |r| j::s(r.as_str()))
}

fn fail(o: &Outcome, extra: Vec<(&str, Json)>) -> Json {
    let d = if o.detail.is_null() || o.detail.absent() {
        j::o(vec![])
    } else {
        o.detail.clone()
    };
    j::o(vec![
        ("ok", j::b(false)),
        ("reason", reason(o)),
        (
            "detail",
            if extra.is_empty() {
                o.detail.clone()
            } else {
                j::merge(d, j::o(extra))
            },
        ),
    ])
}

/// moves.js `approachCells(w, t, here)`: standable cells within 6 blocks of the target column, nearest to the target first.
pub fn approach_cells(w: &mut Wv, t: [i32; 3], here: [i32; 3]) -> Vec<[i32; 3]> {
    let mut out: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -6..=6 {
        for dz in -6..=6 {
            let d = aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz));
            if !(1.0..=6.0).contains(&d) {
                continue;
            }
            let (x, z) = (t[0] + dx, t[2] + dz);
            let mut y = here[1] + 1;
            while y >= here[1] - 8 {
                if w.kind_at(x, y, z) == K::Air
                    && w.kind_at(x, y + 1, z) == K::Air
                    && w.kind_at(x, y - 1, z) == K::Solid
                {
                    out.push(([x, y, z], d));
                    break;
                }
                y -= 1;
            }
        }
    }
    out.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    out.into_iter().map(|c| c.0).collect()
}

/// moves.js `finishPillar(env, last)`: the pillar's last block taken away from where the bot stands now.
pub async fn finish_pillar(env: &mut BotEnv, last: Option<[i32; 3]>) -> Json {
    let Some(l) = last else {
        return j::o(vec![("ok", j::b(true))]);
    };
    match env.kind(l) {
        K::Unknown => j::o(vec![
            ("ok", j::b(false)),
            ("reason", j::s("unknown")),
            (
                "detail",
                j::o(vec![(
                    "why",
                    j::s("the block is not in view: it stays listed"),
                )]),
            ),
        ]),
        K::Solid => {
            let m = env
                .exec_o(
                    "mine",
                    j::merge(j::cell(l), j::o(vec![("collect", j::b(false))])),
                    false,
                    None,
                    None,
                )
                .await;
            m.to_json()
        }
        _ => j::o(vec![("ok", j::b(true))]),
    }
}

fn temp_set(env: &BotEnv, c: [i32; 3]) {
    if let Some(ws) = &env.work.ws {
        let dim = super::dim_of(&env.io.bot());
        write(&ws.temps).view_set(&env.me, &dim, c[0], c[1], c[2], None);
    }
}
fn temp_delete(env: &BotEnv, c: [i32; 3]) {
    if let Some(ws) = &env.work.ws {
        let dim = super::dim_of(&env.io.bot());
        write(&ws.temps).view_delete(&dim, &format!("{},{},{}", c[0], c[1], c[2]));
    }
}

/// moves.js `climbTo(env, t, {maxLevels: 64})`: {ok, how: walked | climbed, levels?, left?} or the failure.
pub async fn climb_to(env: &mut BotEnv, t: [i32; 3]) -> Json {
    let max_levels = 64;
    let mut r = env.exec_o("move_to", j::cell(t), false, None, None).await;
    if r.ok {
        return j::o(vec![("ok", j::b(true)), ("how", j::s("walked"))]);
    }
    let mut here = env.feet();
    let mut dy = t[1] - here[1];
    if !r.reason.is_some_and(|x| WALK_FAILS.contains(&x.as_str())) || dy < 1 {
        return fail(&r, vec![]);
    }
    if dy > max_levels {
        return j::o(vec![
            ("ok", j::b(false)),
            ("reason", j::s("invalid_args")),
            (
                "detail",
                j::o(vec![(
                    "why",
                    j::s(&format!("{dy} levels up is more than {max_levels}")),
                )]),
            ),
        ]);
    }
    let near = {
        let b = env.io.bot();
        let v = approach_cells(&mut Wv::of(&b, &env.rules), t, here);
        v
    };
    for c in near.into_iter().take(4) {
        if env
            .exec_o("move_to", j::cell(c), false, None, None)
            .await
            .ok
        {
            here = env.feet();
            dy = t[1] - here[1];
            break;
        }
    }
    if dy < 1 {
        r = env.exec_o("move_to", j::cell(t), false, None, None).await;
        return if r.ok {
            j::o(vec![("ok", j::b(true)), ("how", j::s("walked"))])
        } else {
            fail(&r, vec![])
        };
    }
    for k in 1..=dy + 1 {
        let c = [here[0], here[1] + k, here[2]];
        let kind = env.kind(c);
        if kind == K::Solid {
            let m = env
                .exec_o(
                    "mine",
                    j::merge(j::cell(c), j::o(vec![("collect", j::b(false))])),
                    false,
                    None,
                    None,
                )
                .await;
            if !m.ok && env.kind(c) == K::Solid {
                return fail(
                    &m,
                    vec![("stage", j::s("clear_roof")), ("cell", j::cell(c))],
                );
            }
        } else if !matches!(kind, K::Air | K::Climb | K::Unknown) {
            return j::o(vec![
                ("ok", j::b(false)),
                ("reason", j::s("invalid_target")),
                (
                    "detail",
                    j::o(vec![
                        (
                            "why",
                            j::s(&format!("{} in the way above the bot", kind_name(kind))),
                        ),
                        ("cell", j::cell(c)),
                    ]),
                ),
            ]);
        }
    }
    let p = env
        .run_o("pillar", j::o(vec![("levels", j::i(dy.into()))]))
        .await;
    let last = cell3(p.detail.get("last"));
    if let Some(l) = last {
        temp_set(env, l);
    }
    if !p.ok {
        return fail(
            &p,
            vec![("stage", j::s("pillar")), ("levels", j::i(dy.into()))],
        );
    }
    r = env.exec_o("move_to", j::cell(t), false, None, None).await;
    let fin = finish_pillar(env, last).await;
    let fin_ok = fin.get("ok").bool() == Some(true);
    if fin_ok {
        if let Some(l) = last {
            temp_delete(env, l);
        }
    }
    if !r.ok {
        return fail(
            &r,
            vec![
                ("stage", j::s("walk_after_climb")),
                ("levels", j::i(dy.into())),
            ],
        );
    }
    let mut out = vec![
        ("ok", j::b(true)),
        ("how", j::s("climbed")),
        ("levels", j::i(dy.into())),
    ];
    if !fin_ok {
        out.push(("left", last.map_or(Json::Null, j::cell)));
    }
    j::o(out)
}

fn cell3(v: &Json) -> Option<[i32; 3]> {
    Some([
        v.get("x").num()? as i32,
        v.get("y").num()? as i32,
        v.get("z").num()? as i32,
    ])
}

fn kind_name(k: K) -> &'static str {
    match k {
        K::Air => "air",
        K::Solid => "solid",
        K::Water => "water",
        K::Liquid => "liquid",
        K::Danger => "danger",
        K::Climb => "climb",
        K::Unknown => "unknown",
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}
