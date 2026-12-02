//! src/work/bot/bed.js: setting a respawn point at a bed. The bot touches the bed (the server sets the respawn point at the touch; at night
//! the bot lies down and gets up at once). Bots sent together stand in a line at the bed (queue.js `Gates`): one at a time, in name order,
//! each with a time limit; one that fails is sent away. With RCON the server's stored spawn point is the proof.
//!
//! Kept as in the JS: the touch is the body's use button on the bed's top face (NATIVE_INPUTS, Fabric 1.21.1); mineflayer's
//! `activateBlock` path is not ported. The nearest bed is the skills world's nearest-first search within 48 (mineflayer's findBlock).

use super::env::{res_json, BotEnv};
use crate::act::inputs::{Cell, Frame};
use crate::proto::json::Json;
use crate::proto::v767::play_s;
use crate::skills::exec::NextTick;
use crate::skills::runner::j;
use crate::skills::world::{find_states, Wv, K};

const SIDES: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

fn is_bed(n: &str) -> bool {
    n.ends_with("_bed")
}

/// bed.js `findBed(bot, at, radius)`: the bed at `at` (that cell must be a bed), else the nearest bed within `radius`.
pub fn find_bed(env: &BotEnv, at: Option<[i32; 3]>, radius: i32) -> Option<([i32; 3], String)> {
    if let Some(a) = at {
        return env.name(a).filter(|n| is_bed(n)).map(|n| (a, n));
    }
    let b = env.io.bot();
    let p = b.act.body.entity.pos;
    let mut w = Wv::of(&b, &env.rules);
    let mut pred =
        |reg: &crate::data::Registry, s: u32| is_bed(crate::skills::world::state_name(reg, s));
    let f = find_states(&mut w, p, radius, &mut pred, 1, radius);
    let c = f.first().map(|q| [q.x, q.y, q.z])?;
    let n = w.name_at(c[0], c[1], c[2]).unwrap_or("").to_string();
    Some((c, n))
}

/// bed.js `bedKey`: one key for both halves of a bed.
pub fn bed_key(env: &BotEnv, bed: [i32; 3], name: &str) -> String {
    let mut best = bed;
    for [dx, dz] in SIDES {
        let o = [bed[0] + dx, bed[1], bed[2] + dz];
        if env.name(o).as_deref() == Some(name)
            && (o[0] < best[0] || (o[0] == best[0] && o[2] < best[2]))
        {
            best = o;
        }
    }
    format!("bed:{},{},{}", best[0], best[1], best[2])
}

/// bed.js `standCells(w, bed, from)`: standable cells next to a bed block, nearest to `from` first.
pub fn stand_cells(
    kind: &mut dyn FnMut([i32; 3]) -> K,
    bed: [i32; 3],
    from: [i32; 3],
) -> Vec<[i32; 3]> {
    let mut out: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -2..=2 {
        for dz in -2..=2 {
            for dy in [0, 1, -1] {
                let (x, y, z) = (bed[0] + dx, bed[1] + dy, bed[2] + dz);
                if dx == 0 && dz == 0 {
                    continue;
                }
                if kind([x, y, z]) != K::Air
                    || kind([x, y + 1, z]) != K::Air
                    || kind([x, y - 1, z]) != K::Solid
                {
                    continue;
                }
                let d = aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz)) * 2.0
                    + f64::from((from[0] - x).abs()) * 0.01
                    + f64::from((from[2] - z).abs()) * 0.01;
                out.push(([x, y, z], d));
            }
        }
    }
    out.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    out.into_iter().map(|c| c.0).collect()
}

/// bed.js `spawnOf(rcon, name)`: the respawn point the server holds for the bot (`data get entity <name> SpawnX` ...).
async fn spawn_of(env: &BotEnv) -> Option<[i32; 3]> {
    let mut v = [None; 3];
    for (i, k) in ["SpawnX", "SpawnY", "SpawnZ"].iter().enumerate() {
        let r = env
            .rcon_cmd(&format!("data get entity {} {k}", env.me))
            .await
            .ok()?;
        let t = super::env::strip_ansi(&r);
        let t = t.trim();
        // /:\s*(-?\d+)\s*$/
        v[i] = t
            .rsplit_once(':')
            .and_then(|(_, n)| n.trim().parse::<i32>().ok());
    }
    match v {
        [Some(x), y, Some(z)] => Some([x, y.unwrap_or(0), z]),
        _ => None,
    }
}

fn bed_json(b: [i32; 3]) -> Json {
    j::cell(b)
}

/// bed.js `setSpawn(o)` for one bot: `{ok, reason?, detail}`. `wait_ms`: how long it may wait in line.
pub async fn set_spawn(env: &mut BotEnv, at: Option<[i32; 3]>, wait_ms: f64) -> Json {
    let Some((bed, name)) = find_bed(env, at, 48) else {
        let why = if at.is_some() {
            "no bed at that block"
        } else {
            "no bed within 48 blocks (give x y z, or stand near one)"
        };
        return res_json(
            false,
            Some("invalid_target"),
            j::o(vec![("why", j::s(why))]),
        );
    };
    let key = bed_key(env, bed, &name);
    let who = env.me.clone();
    let mut ticket = None;
    if let Some(g) = env.work.gates.clone() {
        let e = g.enter(
            &key,
            &who,
            Some(env.cancel.clone()),
            None,
            Some(wait_ms),
            env.now(),
        );
        loop {
            match g.poll(&e, env.now()) {
                super::queue::Turn::Served(t) => {
                    ticket = Some(t);
                    break;
                }
                super::queue::Turn::Timeout(m) => {
                    return res_json(
                        false,
                        Some("timeout"),
                        j::o(vec![
                            ("why", j::s(&m.chars().take(100).collect::<String>())),
                            ("bed", bed_json(bed)),
                        ]),
                    )
                }
                super::queue::Turn::Cancelled => {
                    return res_json(
                        false,
                        Some("cancelled"),
                        j::o(vec![
                            ("why", j::s("cancelled in line")),
                            ("bed", bed_json(bed)),
                        ]),
                    )
                }
                super::queue::Turn::Waiting(_) => {}
            }
            let after = env.io.sig().ticks;
            NextTick {
                io: env.io.clone(),
                after,
            }
            .await;
        }
    }
    let evicted = |t: &Option<super::queue::Ticket>| t.as_ref().is_some_and(|t| t.evicted());
    let res = 'attempt: {
        let mut near = false;
        let from = env.feet();
        let cells = {
            let mut k = |c: [i32; 3]| env.kind(c);
            stand_cells(&mut k, bed, from)
        };
        for cell in cells.into_iter().take(4) {
            if env.cancel.is_set() || evicted(&ticket) {
                break;
            }
            let h = env.feet();
            if (h[0] - bed[0]).abs() <= 2
                && (h[2] - bed[2]).abs() <= 2
                && (h[1] - bed[1]).abs() <= 1
            {
                near = true;
                break;
            }
            let c = env.cancel.clone();
            let m = env.execute("move_to", &j::cell(cell), c, None).await;
            if m.ok {
                near = true;
                break;
            }
        }
        if env.cancel.is_set() || evicted(&ticket) {
            let ev = evicted(&ticket);
            break 'attempt res_json(
                false,
                Some(if ev { "timeout" } else { "cancelled" }),
                j::o(vec![
                    (
                        "why",
                        j::s(if ev {
                            "took longer than the time limit at the bed"
                        } else {
                            "cancelled"
                        }),
                    ),
                    ("bed", bed_json(bed)),
                ]),
            );
        }
        if !near {
            break 'attempt res_json(
                false,
                Some("unreachable"),
                j::o(vec![
                    ("why", j::s("no way to stand next to the bed")),
                    ("bed", bed_json(bed)),
                ]),
            );
        }
        if !env.name(bed).is_some_and(|n| is_bed(&n)) {
            break 'attempt res_json(
                false,
                Some("invalid_target"),
                j::o(vec![
                    ("why", j::s("the bed is gone")),
                    ("bed", bed_json(bed)),
                ]),
            );
        }
        {
            let mut b = env.io.bot();
            let c = [
                f64::from(bed[0]) + 0.5,
                f64::from(bed[1]) + 0.5,
                f64::from(bed[2]) + 0.5,
            ];
            crate::act::digger::look_at(&mut b.act.body, c, true);
        }
        let slept0 = env.io.bot().session.state.is_sleeping;
        // inputs.js activateCell(bot, bed, {blind}): the use button on the top face, one tick, released
        let body = 1_000_000_100 + i64::from(env.io.sig().ticks as u32 % 1000);
        let fr = Frame {
            use_: true,
            cell: Some(Cell {
                x: bed[0],
                y: bed[1],
                z: bed[2],
                face: Some(1),
                cursor: None,
            }),
            ..Frame::default()
        };
        env.io.bot().frame(body, &fr);
        let t0 = env.now();
        let after = env.io.sig().ticks;
        while env.io.sig().ticks <= after && env.now() - t0 < 120.0 {
            let a = env.io.sig().ticks;
            NextTick {
                io: env.io.clone(),
                after: a,
            }
            .await;
        }
        env.io.bot().frame(body, &Frame::default());
        // the 'sleep' event or 1.5 s
        let t1 = env.now();
        let mut lay = false;
        while env.now() - t1 < 1500.0 {
            if env.io.bot().session.state.is_sleeping && !slept0 {
                lay = true;
                break;
            }
            env.sleep_ms(50.0).await;
        }
        if env.io.bot().session.state.is_sleeping {
            env.sleep_ms(300.0).await;
            let mut b = env.io.bot();
            if b.session.state.is_sleeping {
                let id = b.session.state.me.unwrap_or(0);
                b.out
                    .push(play_s::Packet::EntityAction(play_s::EntityAction {
                        entity_id: id,
                        action_id: play_s::EntityActionActionId::STOP_SLEEPING,
                        jump_boost: 0,
                    }));
            }
        }
        let rcon = env.rcon.is_some();
        let mut sp = None;
        if rcon {
            env.sleep_ms(300.0).await;
            sp = spawn_of(env).await;
        }
        let same = sp.is_some_and(|s| {
            (s[0] - bed[0]).abs() <= 1 && (s[2] - bed[2]).abs() <= 1 && (s[1] - bed[1]).abs() <= 1
        });
        if rcon && !same {
            let why = match sp {
                Some(s) => format!(
                    "the server's respawn point is {} {} {}, not this bed",
                    s[0], s[1], s[2]
                ),
                None => "the server holds no respawn point for this bot".into(),
            };
            break 'attempt res_json(
                false,
                Some("not_confirmed"),
                j::o(vec![
                    ("why", j::s(&why)),
                    ("bed", bed_json(bed)),
                    ("lay", j::b(lay)),
                ]),
            );
        }
        j::o(vec![
            ("ok", j::b(true)),
            (
                "detail",
                j::o(vec![
                    ("bed", bed_json(bed)),
                    ("lay", j::b(lay)),
                    ("verified", j::b(rcon)),
                ]),
            ),
        ])
    };
    if let Some(t) = ticket {
        t.leave(env.now());
    }
    if res.get("ok").bool() != Some(true) && res.get("reason").str() != Some("cancelled") {
        let _ = env.send_away(bed).await;
    }
    res
}

/// commands.js `_checkArgs` for set_spawn: all of x, y, z or none.
pub fn check_args(args: &Json) -> Result<Option<[i32; 3]>, String> {
    let ks = ["x", "y", "z"];
    let given: Vec<&str> = ks
        .iter()
        .copied()
        .filter(|k| !args.get(k).absent())
        .collect();
    if !(given.is_empty() || given.len() == 3) {
        return Err("give all of x, y, z (the bed), or none (the nearest bed)".into());
    }
    if given.is_empty() {
        return Ok(None);
    }
    let mut c = [0; 3];
    for (i, k) in ks.iter().enumerate() {
        match args.get(k).num() {
            Some(v) if v.fract() == 0.0 && v.abs() <= 29_999_000.0 => c[i] = v as i32,
            _ => return Err(format!("{k} must be an integer")),
        }
    }
    Ok(Some(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_cells_next_to_the_bed_nearest_first() {
        // a floor at y 63 everywhere, the bed at (0, 64, 0)
        let mut k = |c: [i32; 3]| if c[1] <= 63 { K::Solid } else { K::Air };
        let c = stand_cells(&mut k, [0, 64, 0], [5, 64, 0]);
        assert_eq!(
            c.len(),
            24,
            "every cell of the 5 x 5 square but the bed's own column"
        );
        assert_eq!(c[0], [1, 64, 0], "a side cell, the one toward `from`");
        assert!(c.iter().all(|q| q[1] == 64));
    }

    #[test]
    fn check_args_like_commands_js() {
        let a = |s: &str| Json::parse(s).unwrap_or(Json::Null);
        assert_eq!(check_args(&a("{}")), Ok(None));
        assert_eq!(
            check_args(&a(r#"{"x":1,"y":64,"z":-3}"#)),
            Ok(Some([1, 64, -3]))
        );
        assert!(check_args(&a(r#"{"x":1,"y":64}"#)).is_err());
        assert!(check_args(&a(r#"{"x":1.5,"y":64,"z":2}"#)).is_err());
    }
}
