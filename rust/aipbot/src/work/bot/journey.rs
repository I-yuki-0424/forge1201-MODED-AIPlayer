//! The long walk across dimensions: src/work/service/commands.js `_journey` (route.js's steps walked with the work env's travel, a climb
//! for the last step, a tagged gate crossed) and `_serverJump` (the server puts the bot into a dimension no gate leads to: RCON), and
//! src/work/bot/portal.js (`cross`, `leave`, `beside`: walking through a portal on purpose) with env.js `walkInto`.
//!
//! Kept as in the JS: the server jump's coordinates are written `<x>.5` (for a negative x that is x - 0.5, not the cell's middle); the
//! service's note on a server jump and its `rec.crossing` / `rec.inDim` (the dimension watch, not ported) are left out.

use super::env::{res_json, BotEnv};
use super::route::{plan, At, RouteStep};
use crate::act::jsmath::atan2;
use crate::act::Key;
use crate::nav::go::{GoOpts, Target};
use crate::proto::json::Json;
use crate::skills::runner::{j, js_round};
use crate::skills::world::K;
use crate::work::sites::Sites;
use crate::work::world::dimensions;

/// portal.js PORTAL
pub fn is_portal(n: &str) -> bool {
    matches!(
        n.strip_prefix("minecraft:").unwrap_or(n),
        "nether_portal" | "end_portal"
    )
}

fn xyz(c: [i32; 3]) -> Json {
    j::cell(c)
}

/// portal.js `beside(w, gate, from)`: standable cells next to a gate block (one per side, the level of the gate first), nearest to `from`
/// first.
pub fn beside(env: &BotEnv, gate: [i32; 3], from: [i32; 3]) -> Vec<[i32; 3]> {
    beside_in(&mut |c| env.kind(c), gate, from)
}

/// [`beside`] over any world (the L3 cases).
pub fn beside_in(
    kind: &mut dyn FnMut([i32; 3]) -> K,
    gate: [i32; 3],
    from: [i32; 3],
) -> Vec<[i32; 3]> {
    let mut out = Vec::new();
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        for dy in [0, -1, 1] {
            let c = [gate[0] + dx, gate[1] + dy, gate[2] + dz];
            if kind(c) == K::Air
                && kind([c[0], c[1] + 1, c[2]]) == K::Air
                && kind([c[0], c[1] - 1, c[2]]) == K::Solid
            {
                out.push(c);
                break;
            }
        }
    }
    let d = |a: &[i32; 3]| {
        aipcore::jsmath::hypot2(f64::from(a[0] - from[0]), f64::from(a[2] - from[2]))
    };
    out.sort_by(|a, b| d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn in_portal(env: &BotEnv) -> bool {
    let h = env.feet();
    env.name(h).is_some_and(|n| is_portal(&n))
}

/// env.js `walkInto(cell, {until, ms})`: faces the cell and keeps `forward` pressed until `until` holds or the time is up.
pub async fn walk_into(
    env: &mut BotEnv,
    cell: [i32; 3],
    until: &(dyn Fn(&BotEnv) -> bool + Sync),
    ms: f64,
) -> bool {
    let t0 = env.now();
    while !env.cancel.is_set() && env.now() - t0 < ms {
        if until(env) {
            env.io.bot().set_control(Key::Forward, false);
            return true;
        }
        {
            let mut b = env.io.bot();
            let p = b.act.body.entity.pos;
            let yaw = atan2(
                -(f64::from(cell[0]) + 0.5 - p[0]),
                -(f64::from(cell[2]) + 0.5 - p[2]),
            );
            b.look(yaw, 0.0, true);
            b.set_control(Key::Forward, true);
        }
        env.sleep_ms(100.0).await;
    }
    let r = until(env);
    env.io.bot().set_control(Key::Forward, false);
    r
}

/// portal.js `leave(env)`: out of a portal block, toward each side in turn.
pub async fn leave(env: &mut BotEnv) -> bool {
    let mut i = 0usize;
    while i < 4 && in_portal(env) {
        let h = env.feet();
        let cs = beside(env, h, h);
        let target = if cs.is_empty() {
            let d = match i {
                0 => [1, 0],
                1 => [-1, 0],
                2 => [0, 1],
                _ => [0, -1],
            };
            [h[0] + d[0], h[1], h[2] + d[1]]
        } else {
            cs[i % cs.len()]
        };
        walk_into(env, target, &|e: &BotEnv| !in_portal(e), 1500.0).await;
        i += 1;
    }
    !in_portal(env)
}

/// portal.js `cross(env, gate, {ms})`: through the gate whose portal block is at `gate`.
pub async fn cross(env: &mut BotEnv, gate: [i32; 3], ms: f64) -> Json {
    let from = env.dimension();
    if let Some(n) = env.name(gate) {
        if !is_portal(&n) {
            return res_json(
                false,
                Some("invalid_target"),
                j::o(vec![
                    (
                        "why",
                        j::s(&format!(
                            "there is {n} at {} {} {}, not a portal",
                            gate[0], gate[1], gate[2]
                        )),
                    ),
                    ("gate", xyz(gate)),
                ]),
            );
        }
    }
    if in_portal(env) && !leave(env).await {
        return res_json(
            false,
            Some("stuck"),
            j::o(vec![
                (
                    "why",
                    j::s("the bot stands in a portal and could not step out"),
                ),
                ("gate", xyz(gate)),
            ]),
        );
    }
    let here = env.feet();
    let cells = beside(env, gate, here);
    let mut there = false;
    for c in cells.iter().take(3) {
        if env
            .exec_o("move_to", j::cell(*c), false, None, None)
            .await
            .ok
        {
            there = true;
            break;
        }
    }
    let h = env.feet();
    if !there && aipcore::jsmath::hypot2(f64::from(h[0] - gate[0]), f64::from(h[2] - gate[2])) > 2.5
    {
        return res_json(
            false,
            Some("unreachable"),
            j::o(vec![
                ("why", j::s("no cell beside the gate can be reached")),
                ("gate", xyz(gate)),
            ]),
        );
    }
    let f2 = from.clone();
    let crossed = walk_into(env, gate, &move |e: &BotEnv| e.dimension() != f2, ms).await;
    if !crossed {
        return res_json(
            false,
            Some("timeout"),
            j::o(vec![
                (
                    "why",
                    j::s(&format!(
                        "still in {from} after {} s in the portal",
                        crate::work::js::num_str(js_round(ms / 1000.0))
                    )),
                ),
                ("gate", xyz(gate)),
            ]),
        );
    }
    for _ in 0..40 {
        let h = env.feet();
        if env.kind([h[0], h[1] - 1, h[2]]) != K::Unknown {
            break;
        }
        env.sleep_ms(250.0).await;
    }
    env.sleep_ms(300.0).await;
    leave(env).await;
    j::o(vec![
        ("ok", j::b(true)),
        ("from", j::s(&from)),
        ("to", j::s(&env.dimension())),
    ])
}

/// commands.js `_checkArgs` for journey: Err(why) when the arguments are not a journey's.
pub fn check_args(args: &Json) -> Result<(), String> {
    const COORD: i64 = 29_999_000;
    let int = |k: &str| -> Result<(), String> {
        match args.get(k).num() {
            Some(v) if v.fract() == 0.0 && v.abs() <= COORD as f64 => Ok(()),
            _ => Err(format!("{k} must be an integer")),
        }
    };
    int("x")?;
    int("z")?;
    if !args.get("y").absent() {
        int("y")?;
    }
    let dim = args.get("dim");
    if !dim.absent() && !dimensions::is_dim(dim.str()) {
        return Err(
            "dim: overworld, nether, end, or a dimension id such as twilightforest:twilight_forest"
                .into(),
        );
    }
    for k in ["viaNether", "viaServer"] {
        let v = args.get(k);
        if !v.absent() && v.bool().is_none() {
            return Err(format!("{k}: true or false"));
        }
    }
    if let Some(to) = dim.str().and_then(|d| dimensions::canon(Some(d))) {
        dimensions::check_point(
            &dimensions::Point {
                dim: Some(to),
                x: args.get("x").num().unwrap_or(0.0),
                y: args.get("y").num(),
                z: args.get("z").num().unwrap_or(0.0),
            },
            None,
        )?;
    }
    Ok(())
}

/// commands.js `_journey(rec, cancel, args)` over the work env (`sites`: the service's registry).
pub async fn journey(env: &mut BotEnv, sites: &Sites, args: &Json) -> Json {
    let h = env.feet();
    let from_dim = env.dimension();
    let from = At {
        dim: from_dim.clone(),
        x: f64::from(h[0]),
        y: Some(f64::from(h[1])),
        z: f64::from(h[2]),
    };
    let to_dim = match args.get("dim").str() {
        Some(d) => match dimensions::need(Some(d), d) {
            Ok(d) => d,
            Err(e) => return res_json(false, Some("invalid_args"), j::o(vec![("why", j::s(&e))])),
        },
        None => from_dim.clone(),
    };
    let y = args
        .get("y")
        .num()
        .filter(|v| v.fract() == 0.0 && v.is_finite());
    let to = At {
        dim: to_dim.clone(),
        x: args.get("x").num().unwrap_or(0.0),
        y,
        z: args.get("z").num().unwrap_or(0.0),
    };
    let mut steps = plan(
        sites,
        &from,
        &to,
        args.get("viaNether").bool() == Some(true),
    );
    if args.get("gateOnly").bool() == Some(true) && from.dim != to.dim {
        if let Some(v) = steps.as_mut() {
            if v.len() > 1 && matches!(v.last(), Some(RouteStep::Walk { gate: false, .. })) {
                v.pop();
            }
        }
    }
    let Some(steps) = steps else {
        if args.get("viaServer").bool() == Some(true) {
            return server_jump(env, &to).await;
        }
        let off = env.work.settings.teleport == "off";
        return res_json(
            false,
            Some("invalid_target"),
            j::o(vec![(
                "why",
                j::s(&format!(
                    "no tagged portal leads from {} to {}{}: tag the portal block (purpose portal; \"stands in\" = the dimension the block is in, \"leads to\" = {}, or its twin on the other side){}",
                    from.dim,
                    to.dim,
                    if off { " (server moves are off, so there is no other way)" } else { "" },
                    to.dim,
                    if off { "" } else { "; or tick \"by the server\" and give y" }
                )),
            )]),
        );
    };
    let mut log: Vec<Json> = Vec::new();
    let with_steps = |detail: &Json, log: &[Json]| -> Json {
        let base = if detail.obj().is_empty() {
            j::o(vec![])
        } else {
            detail.clone()
        };
        j::merge(base, j::o(vec![("steps", j::a(log.to_vec()))]))
    };
    for s in steps {
        if env.cancel.is_set() {
            return res_json(
                false,
                Some("cancelled"),
                j::o(vec![("steps", j::a(log.clone()))]),
            );
        }
        let r = match s {
            RouteStep::Walk { at, gate } => {
                let (wx, wz) = (at.x as i32, at.z as i32);
                let wy = at.y.map(|v| v as i32);
                let t = Target {
                    x: wx,
                    z: wz,
                    y: if gate { None } else { wy },
                    level: None,
                    surface: false,
                };
                let o = GoOpts {
                    near: gate.then_some(4.0),
                    ..GoOpts::default()
                };
                let mut r = env.travel(t, o).await;
                if r.get("ok").bool() != Some(true)
                    && !gate
                    && r.get("detail").get("stage").str() == Some("last step")
                {
                    r = match wy {
                        Some(y) => super::climb::climb_to(env, [wx, y, wz]).await,
                        // climbTo with no y: its first move_to has no y and fails there
                        None => {
                            let m = env
                                .exec_o(
                                    "move_to",
                                    j::o(vec![
                                        ("x", j::i(i64::from(wx))),
                                        ("z", j::i(i64::from(wz))),
                                    ]),
                                    false,
                                    None,
                                    None,
                                )
                                .await;
                            if m.ok {
                                j::o(vec![("ok", j::b(true)), ("how", j::s("walked"))])
                            } else {
                                res_json(false, m.reason.map(|x| x.as_str()), m.detail.clone())
                            }
                        }
                    };
                }
                if r.get("ok").bool() != Some(true) && gate {
                    if let Some(gy) = wy {
                        let dy = gy - env.feet()[1];
                        if dy.abs() > 24 {
                            let why = format!(
                                "the gate is {} levels {} the bot and no walk leads there ({}): a bed beside the gate sets its respawn there, or a way down must be built",
                                dy.abs(),
                                if dy < 0 { "below" } else { "above" },
                                r.get("reason").str().unwrap_or("undefined")
                            );
                            let d = j::merge(
                                if r.get("detail").obj().is_empty() {
                                    j::o(vec![])
                                } else {
                                    r.get("detail").clone()
                                },
                                j::o(vec![("why", j::s(&why))]),
                            );
                            r = j::merge(r.clone(), j::o(vec![("detail", d)]));
                        }
                    }
                }
                log.push(j::s(&format!(
                    "walk in {}: {}",
                    at.dim,
                    if r.get("ok").bool() == Some(true) {
                        "ok".to_string()
                    } else {
                        r.get("reason").str().unwrap_or("undefined").to_string()
                    }
                )));
                r
            }
            RouteStep::Cross(name) => {
                let Some(g) = sites.get(&name).map(|g| [g.x, g.y, g.z]) else {
                    return res_json(
                        false,
                        Some("invalid_target"),
                        j::o(vec![("steps", j::a(log.clone()))]),
                    );
                };
                let r = cross(env, g, 20000.0).await;
                log.push(j::s(&format!(
                    "cross {name}: {}",
                    if r.get("ok").bool() == Some(true) {
                        format!(
                            "{} -> {}",
                            r.get("from").str().unwrap_or(""),
                            r.get("to").str().unwrap_or("")
                        )
                    } else {
                        r.get("reason").str().unwrap_or("undefined").to_string()
                    }
                )));
                r
            }
        };
        if r.get("ok").bool() != Some(true) {
            return j::o(vec![
                ("ok", j::b(false)),
                ("reason", r.get("reason").clone()),
                ("detail", with_steps(r.get("detail"), &log)),
            ]);
        }
    }
    j::o(vec![
        ("ok", j::b(true)),
        ("detail", j::o(vec![("steps", j::a(log))])),
    ])
}

/// commands.js `_serverJump(rec, env, to)`: the server puts the bot into `to.dim` at an explicit y (RCON; a 'job' move, but never with the
/// setting teleport off).
pub async fn server_jump(env: &mut BotEnv, to: &At) -> Json {
    if env.rcon.is_none() {
        return res_json(
            false,
            Some("refused"),
            j::o(vec![("why", j::s("a server jump needs RCON"))]),
        );
    }
    if env.work.settings.teleport == "off" {
        return res_json(
            false,
            Some("refused"),
            j::o(vec![(
                "why",
                j::s("server moves are off (Automation page, \"Server moves\"): the bot goes through a tagged gate or not at all"),
            )]),
        );
    }
    let Some(y) = to.y else {
        return res_json(
            false,
            Some("invalid_args"),
            j::o(vec![(
                "why",
                j::s("a server jump needs y (the server cannot know where the floor is in a dimension nobody has loaded)"),
            )]),
        );
    };
    let learned = {
        let b = env.io.bot();
        match (b.session.state.game.min_y, b.session.state.game.height) {
            (Some(m), Some(h)) => Some(dimensions::Learned {
                min_y: f64::from(m),
                height: f64::from(h),
            }),
            _ => None,
        }
    };
    if let Err(e) = dimensions::check_point(
        &dimensions::Point {
            dim: Some(to.dim.clone()),
            x: to.x,
            y: Some(y),
            z: to.z,
        },
        learned,
    ) {
        return res_json(false, Some("invalid_args"), j::o(vec![("why", j::s(&e))]));
    }
    let Ok(id) = dimensions::rcon_id(&to.dim) else {
        return res_json(
            false,
            Some("invalid_args"),
            j::o(vec![("why", j::s("dim"))]),
        );
    };
    let n = crate::work::js::num_str;
    let cmd = format!(
        "execute in {id} run tp {} {}.5 {} {}.5",
        env.me,
        n(to.x),
        n(y),
        n(to.z)
    );
    let r = match env.rcon_cmd(&cmd).await {
        Ok(r) => super::env::strip_ansi(&r).trim().to_string(),
        Err(e) => {
            return res_json(
                false,
                Some("refused"),
                j::o(vec![(
                    "message",
                    j::s(&e.chars().take(80).collect::<String>()),
                )]),
            )
        }
    };
    if !r.to_ascii_lowercase().starts_with("teleported") {
        return res_json(
            false,
            Some("refused"),
            j::o(vec![(
                "server",
                j::s(&r.chars().take(120).collect::<String>()),
            )]),
        );
    }
    for _ in 0..40 {
        if env.dimension() == to.dim {
            break;
        }
        env.sleep_ms(250.0).await;
    }
    if env.dimension() != to.dim {
        return res_json(
            false,
            Some("timeout"),
            j::o(vec![(
                "why",
                j::s(&format!(
                    "the server said it moved the bot, but it is still in {}",
                    env.dimension()
                )),
            )]),
        );
    }
    for _ in 0..24 {
        if env.io.bot().act.body.entity.on_ground {
            break;
        }
        env.sleep_ms(250.0).await;
    }
    if !env.io.bot().act.body.entity.on_ground {
        return res_json(
            false,
            Some("stuck"),
            j::o(vec![
                (
                    "why",
                    j::s(&format!(
                        "arrived in {} but there is no floor under the bot (an abyss or an island edge): bring it back or bridge from a cell that has one",
                        to.dim
                    )),
                ),
                ("at", j::cell(env.feet())),
            ]),
        );
    }
    j::o(vec![
        ("ok", j::b(true)),
        (
            "detail",
            j::o(vec![(
                "steps",
                j::a(vec![j::s(&format!("server jump to {}", to.dim))]),
            )]),
        ),
    ])
}
