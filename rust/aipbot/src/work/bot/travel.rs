//! src/work/bot/travel.js, the part NAV still uses: `digOut` (out of an enclosed place by a staircase: the router's escape after the
//! stuck-escape walk failed) with `hasExit` and `top`. The old legs of travel.js (navigator `legacy`) are not ported (work-bot.md section 8).
//!
//! Kept as in the JS: `hasExit` reads the planner's reach (sliced in JS: `reachableAsync`; one search here).

use super::env::BotEnv;
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::{standable, swimmable, Wv, K};

/// travel.js RANGE
pub const RANGE: i32 = 36;
const COMPASS: [&str; 4] = ["north", "east", "south", "west"];

/// intents.js `surface(world, x, z, top)`: the highest standable cell of the column at or below `top`; None at an unloaded cell.
fn surface(w: &mut Wv, x: i32, z: i32, top: i32) -> Option<i32> {
    let mut y = top.min(318);
    while y > -64 {
        if w.kind_at(x, y, z) == K::Unknown {
            return None;
        }
        if standable(w, x, y, z) {
            return Some(y);
        }
        y -= 1;
    }
    None
}

/// travel.js `top(world, x, z, cap)`: the highest standing cell, else the surface of open water.
pub fn top(w: &mut Wv, x: i32, z: i32, cap: i32) -> Option<i32> {
    if let Some(s) = surface(w, x, z, cap) {
        return Some(s);
    }
    let mut y = cap.min(318);
    while y > -64 {
        let k = w.kind_at(x, y, z);
        if k == K::Unknown {
            return None;
        }
        if swimmable(w, x, y, z) {
            return Some(y);
        }
        if k == K::Solid {
            return None;
        }
        y -= 1;
    }
    None
}

/// travel.js `hasExit(env, c, {sky})`: the planner's reach from `c` is not enclosed (it fills its budget, reaches the edge of the search
/// area or the edge of the loaded chunks); with `sky` a cell of it must also stand under the open sky.
pub fn has_exit(env: &BotEnv, c: [i32; 3], sky: bool) -> bool {
    let b = env.io.bot();
    let r = crate::skills::planner::reachable(&b, &env.rules, c, 3000.0, RANGE);
    let mut w = Wv::of(&b, &env.rules);
    let mut unknown = |x: i32, y: i32, z: i32| w.kind_at(x, y, z) == K::Unknown;
    let open = r.cells.len() >= 3000
        || r.cells.iter().any(|q| {
            (q.0 - c[0]).abs().max((q.2 - c[2]).abs()) >= RANGE - 2
                || unknown(q.0 + 1, q.1, q.2)
                || unknown(q.0 - 1, q.1, q.2)
                || unknown(q.0, q.1, q.2 + 1)
                || unknown(q.0, q.1, q.2 - 1)
        });
    if !open || !sky {
        return open;
    }
    let mut w = Wv::of(&b, &env.rules);
    let step = (r.cells.len() / 300).max(1);
    let mut i = 0;
    while i < r.cells.len() {
        let q = r.cells[i];
        match top(&mut w, q.0, q.2, 318) {
            None => return true,
            Some(t) if t <= q.1 + 2 => return true,
            _ => {}
        }
        i += step;
    }
    false
}

/// travel.js `digOut(env, to, {maxSteps, ceiling})`: stair steps up toward the target (`tunnel` with dy +1; under a ceiling toward the
/// target's level), turning when a step is refused, until the reach from where the bot stands is no longer enclosed. `{ok, steps, reason?}`.
pub async fn dig_out(
    env: &mut BotEnv,
    to: [i32; 3],
    to_y: Option<i32>,
    max_steps: u32,
    ceiling: bool,
) -> Json {
    let dy_of = |h: [i32; 3]| -> i32 {
        if !ceiling {
            return 1;
        }
        match to_y {
            None => 0,
            Some(y) if y > h[1] => 1,
            Some(y) if y < h[1] => -1,
            _ => 0,
        }
    };
    let head = |h: [i32; 3]| -> usize {
        let (dx, dz) = (to[0] - h[0], to[2] - h[2]);
        if dx.abs() >= dz.abs() {
            if dx > 0 {
                1
            } else {
                3
            }
        } else if dz > 0 {
            2
        } else {
            0
        }
    };
    let (mut fails, mut steps) = (0u32, 0u32);
    let mut dir = head(env.feet());
    let res = |ok: bool, reason: Option<&str>, steps: u32| {
        let mut v = vec![("ok", j::b(ok))];
        if let Some(r) = reason {
            v.push(("reason", j::s(r)));
        }
        v.push(("steps", j::i(i64::from(steps))));
        j::o(v)
    };
    while steps < max_steps {
        if env.unit.is_set() {
            return res(false, Some("cancelled"), steps);
        }
        let h = env.feet();
        if has_exit(env, h, !ceiling) {
            return res(true, None, steps);
        }
        let r = env
            .exec_o(
                "tunnel",
                j::o(vec![
                    ("dir", j::s(COMPASS[dir])),
                    ("dy", j::i(i64::from(dy_of(h)))),
                ]),
                false,
                None,
                None,
            )
            .await;
        if r.ok {
            steps += 1;
            fails = 0;
            dir = head(env.feet());
            continue;
        }
        let reason = r.reason.map(|x| x.as_str());
        if matches!(reason, Some("died" | "disconnected" | "cancelled")) {
            return res(false, reason, steps);
        }
        fails += 1;
        if fails > 8 {
            return res(false, Some(reason.unwrap_or("stuck")), steps);
        }
        dir = (dir + 1) % 4;
    }
    res(false, Some("timeout"), steps)
}
