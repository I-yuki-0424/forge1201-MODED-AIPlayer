//! src/work/bot/water.js: water in a pit. `inWater`, `shoreCell` (breadth-first through water and air to a dry standing cell), `floodPlan`
//! (the fluid that runs into the open cells around the bot, and its sources inside the box, in filling order) and `rescue` (to the shore,
//! a server lift, a footing, then the inflow filled). [`surface`] is env.js `surface` (jump held up through deep water, a roof over the
//! column dug once); the swim to the shore walks with NAV under the operator's cancel only (env.js `navFree`: drowning, which stops a
//! unit, must not stop the walk out of the water).

use super::env::{out_json, BotEnv};
use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::K;
use crate::work::jobs::pit::{
    is_fluid, order_fill, seal_list, Fill, PitBox, PitWorld, C3, SEAL_BRIDGE, SEAL_ITEMS,
};
use crate::work::jobs::pit_env::{ok_of, reason_of, Obj};
use crate::work::jobs::pit_lake::{seal_item, truthy};
use std::collections::{HashSet, VecDeque};

const D6: [C3; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

fn wet(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    matches!(w.kind(x, y, z), K::Water | K::Liquid)
}
fn roomy(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    matches!(w.kind(x, y, z), K::Air | K::Climb | K::Water | K::Liquid)
}

/// water.js `inWater(w, f)`: the feet or head cell holds water.
pub fn in_water(w: &dyn PitWorld, f: C3) -> bool {
    wet(w, f[0], f[1], f[2]) || wet(w, f[0], f[1] + 1, f[2])
}

/// water.js `shoreCell(w, f, R)`.
pub fn shore_cell(w: &dyn PitWorld, f: C3, r: i32) -> Option<C3> {
    let mut seen: HashSet<C3> = HashSet::from([f]);
    let mut frontier = vec![f];
    let mut d = 0;
    while d <= r * 2 && !frontier.is_empty() {
        let mut hits: Vec<C3> = frontier
            .iter()
            .copied()
            .filter(|c| {
                w.kind(c[0], c[1], c[2]) == K::Air
                    && w.kind(c[0], c[1] + 1, c[2]) == K::Air
                    && w.kind(c[0], c[1] - 1, c[2]) == K::Solid
            })
            .collect();
        if !hits.is_empty() {
            let md = |c: &C3| (c[0] - f[0]).abs() + (c[2] - f[2]).abs();
            hits.sort_by(|a, b| a[1].cmp(&b[1]).then_with(|| md(a).cmp(&md(b))));
            return Some(hits[0]);
        }
        let mut next = Vec::new();
        for c in &frontier {
            for e in D6 {
                let n = [c[0] + e[0], c[1] + e[1], c[2] + e[2]];
                if seen.contains(&n)
                    || (n[0] - f[0])
                        .abs()
                        .max((n[1] - f[1]).abs())
                        .max((n[2] - f[2]).abs())
                        > r
                    || !roomy(w, n[0], n[1], n[2])
                {
                    continue;
                }
                seen.insert(n);
                next.push(n);
            }
        }
        frontier = next;
        d += 1;
    }
    None
}

/// water.js `floodPlan(w, box, centre, {R, max})`: (fill order, unsupported, inside, outside).
pub fn flood_plan(
    w: &dyn PitWorld,
    b: &PitBox,
    centre: C3,
    r: i32,
    max: usize,
) -> (Fill, usize, usize) {
    let in_box = |x: i32, z: i32| x >= b.x0 && x <= b.x1 && z >= b.z0 && z <= b.z1;
    let mut faces: Vec<C3> = Vec::new();
    for x in centre[0] - r..=centre[0] + r {
        for z in centre[2] - r..=centre[2] + r {
            if !in_box(x, z) {
                continue;
            }
            for y in centre[1] - 2..=centre[1] + 3 {
                if w.kind(x, y, z) != K::Air {
                    continue;
                }
                for e in D6 {
                    if e[1] == -1 {
                        continue;
                    }
                    let q = [x + e[0], y + e[1], z + e[2]];
                    if is_fluid(w, q[0], q[1], q[2]) && !faces.contains(&q) {
                        faces.push(q);
                    }
                }
            }
        }
    }
    let mut want = faces.clone();
    let inside = faces.iter().filter(|f| in_box(f[0], f[2])).count();
    let outside = faces.len() - inside;
    let mut queue: VecDeque<C3> = faces
        .iter()
        .copied()
        .filter(|f| in_box(f[0], f[2]))
        .collect();
    while want.len() < max {
        let Some(c) = queue.pop_front() else {
            break;
        };
        for e in D6 {
            if e[1] == -1 {
                continue;
            }
            let n = [c[0] + e[0], c[1] + e[1], c[2] + e[2]];
            if want.contains(&n) || !in_box(n[0], n[2]) || !is_fluid(w, n[0], n[1], n[2]) {
                continue;
            }
            want.push(n);
            queue.push_back(n);
        }
    }
    let mut cut: Vec<C3> = want.into_iter().take(max).collect();
    cut.sort_by(|p, q| p[1].cmp(&q[1]));
    (order_fill(w, &cut), inside, outside)
}

fn place_args(c: C3, item: &str, blind: bool) -> Json {
    let mut v = vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
        ("item", j::s(item)),
        ("fluid", j::b(true)),
        ("temp", j::s("rescue")),
    ];
    if blind {
        v.push(("blind", j::b(true)));
    }
    j::o(v)
}

fn fatal3(r: &Json) -> bool {
    matches!(reason_of(r), Some("died" | "disconnected" | "cancelled"))
}

/// The inflow filled (up to three rounds): Some(the failure) or None.
async fn fill(env: &mut BotEnv, b: &PitBox, f: C3, max: usize, out: &mut Obj) -> Option<Json> {
    for _round in 0..3 {
        let (plan, _, _) = flood_plan(env, b, f, 8, max);
        // B2 (unit b2pit): the inflow's cells with no solid face are reached by a chain of fills from the nearest one (pit::seal_bridge)
        let h = env.feet();
        let avoid = [h, [h[0], h[1] + 1, h[2]]];
        let cells = match seal_list(env, &plan, &avoid, SEAL_BRIDGE) {
            Ok(v) => v,
            Err(_) => plan.fill.clone(),
        };
        if cells.is_empty() {
            break;
        }
        for c in &cells {
            let mut item = seal_item(env, 1.0);
            // B2 (unit b2pit): nothing to fill with is not the end of the rescue: a block from the undug part of the pit beside the bot,
            // as the seal takes one (pit.js `harvest`), before `missing_item`
            if item.is_none() && env.within.is_some() {
                let items = j::a(SEAL_ITEMS.iter().map(|s| j::s(s)).collect());
                let hv = out_json(&env.run_o("harvest", j::o(vec![("items", items)])).await);
                if ok_of(&hv) && truthy(hv.get("detail").get("got")) {
                    out.add("harvested", 1.0);
                    item = seal_item(env, 1.0);
                }
            }
            let Some(item) = item else {
                let mut o = out.clone();
                o.set("ok", j::b(false));
                o.set("reason", j::s("missing_item"));
                o.set(
                    "detail",
                    j::o(vec![
                        ("why", j::s("no block to stop the water with")),
                        ("tried", j::a(SEAL_ITEMS.iter().map(|s| j::s(s)).collect())),
                    ]),
                );
                return Some(o.json());
            };
            let mut p = out_json(&env.exec_free("place", place_args(*c, &item, false)).await);
            if !ok_of(&p) && matches!(reason_of(&p), Some("unreachable" | "not_visible" | "stuck"))
            {
                let bl = out_json(&env.exec_free("place", place_args(*c, &item, true)).await);
                if ok_of(&bl) {
                    p = bl;
                }
            }
            if !ok_of(&p) {
                if fatal3(&p) {
                    let mut o = out.clone();
                    o.set("ok", j::b(false));
                    o.set("reason", p.get("reason").clone());
                    o.set("detail", p.get("detail").clone());
                    return Some(o.json());
                }
                continue;
            }
            out.add("filled", 1.0);
        }
        if plan.unsupported.is_empty() && flood_plan(env, b, f, 8, max).0.fill.is_empty() {
            break;
        }
    }
    None
}

/// env.js `drowning()` without its water test (the caller asks `env.in_water()`): the air supply is below 9 of 20, the point where the unit's
/// watch stops the unit (host/service/pit.rs `drowning`). The one case in which being in water is a danger that comes before the work.
pub fn air_low(env: &BotEnv) -> bool {
    env.io
        .bot()
        .session
        .state
        .oxygen_level
        .is_some_and(|o| o < AIR_LOW)
}

/// The air supply (of 20) below which a bot in water first goes up.
pub const AIR_LOW: f64 = 9.0;

/// env.js `surface(maxMs)`: up to the surface from deep water: jump held, the look up, a roof over the column dug once when it is within
/// reach; ends with the head out of the water and jump still held (the caller's walk takes the controls over), or after `max_ms`.
pub async fn surface(env: &mut BotEnv, max_ms: f64) -> Json {
    use crate::act::Key;
    let head = |env: &BotEnv| {
        let p = env.io.bot().act.body.entity.pos;
        env.name([
            p[0].floor() as i32,
            (p[1] + 1.62).floor() as i32,
            p[2].floor() as i32,
        ])
        .as_deref()
            == Some("water")
    };
    let t0 = env.now();
    let mut dug = false;
    {
        let mut b = env.io.bot();
        b.set_control(Key::Sprint, false);
        b.set_control(Key::Sneak, false);
        b.set_control(Key::Forward, false);
        let yaw = b.act.body.entity.yaw;
        b.look(yaw, std::f64::consts::FRAC_PI_2, true);
        b.set_control(Key::Jump, true);
    }
    while head(env) {
        let now = env.now();
        if now - t0 > max_ms {
            return j::o(vec![
                ("ok", j::b(false)),
                ("reason", j::s("timeout")),
                ("ms", j::n(now - t0)),
            ]);
        }
        if !dug {
            let pos = env.io.bot().act.body.entity.pos;
            let roof = {
                let mut nm = |x: i32, y: i32, z: i32| env.name([x, y, z]);
                super::reflex::ceiling_above(&mut nm, pos, 4.5)
            };
            if let Some(r) = roof {
                dug = true;
                let started = env.io.bot().dig(r, true).is_ok();
                // `await bot.dig(b, true)` (a refused dig is caught: nothing to wait for)
                while started && env.io.bot().act.digger.target() == Some(r) {
                    env.sleep_ms(50.0).await;
                }
            }
        }
        env.sleep_ms(100.0).await;
    }
    j::o(vec![("ok", j::b(true)), ("ms", j::n(env.now() - t0))])
}

async fn swim(env: &mut BotEnv, shore: Option<C3>) {
    if let Some(s) = shore {
        let mut m = if env.work.settings.nav {
            // env.js `navFree`: the walk under the operator's cancel, not the unit's
            let unit = std::mem::replace(&mut env.unit, env.cancel.clone());
            let r = env
                .nav_go(
                    crate::nav::go::Target::cell(s),
                    crate::nav::go::GoOpts {
                        near: Some(0.0),
                        near_y: Some(1.0),
                        ..crate::nav::go::GoOpts::default()
                    },
                )
                .await;
            env.unit = unit;
            Some(r)
        } else {
            None
        };
        if !m.as_ref().is_some_and(ok_of) {
            m = Some(out_json(&env.exec_free("move_to", j::cell(s)).await));
        }
        if let Some(m) = m.filter(|m| !ok_of(m)) {
            env.recover(2, reason_of(&m)).await;
        }
    } else {
        env.recover(2, Some("in_water")).await;
    }
}

/// water.js `rescue(env, box, {why, maxFill})`: {ok, surfaced, filled, why, ...}; never fails by panic.
pub async fn rescue(env: &mut BotEnv, b: &PitBox, why: Option<&str>, max_fill: usize) -> Json {
    let mut out = Obj::new(vec![
        ("ok", j::b(true)),
        ("surfaced", j::b(false)),
        ("filled", j::i(0)),
        ("why", j::opt_s(why)),
    ]);
    let mut f = env.feet();
    if in_water(env, f) {
        let mut shore = shore_cell(env, f, 20);
        // deep water first goes up (env.surface): no shore within reach, or water two cells over the feet
        if shore.is_none() || (wet(env, f[0], f[1] + 1, f[2]) && wet(env, f[0], f[1] + 2, f[2])) {
            let r = surface(env, 20000.0).await;
            let rose = if ok_of(&r) {
                "ok".to_string()
            } else {
                reason_of(&r).unwrap_or("failed").to_string()
            };
            out.set("rose", j::s(&rose));
            f = env.feet();
            shore = shore_cell(env, f, 20);
        }
        out.set("surfaced", j::b(true));
        swim(env, shore).await;
        f = env.feet();
        if in_water(env, f) {
            let l = env.lift_to(f, 14, 4, 12, "job", "").await;
            out.set("lifted", j::b(ok_of(&l)));
            f = env.feet();
        }
        if in_water(env, f) {
            let _ = surface(env, 8000.0).await;
            f = env.feet();
            let mut foot: Option<C3> = None;
            let solid_face = |w: &dyn PitWorld, c: C3| {
                D6.iter()
                    .any(|e| e[1] != 1 && w.kind(c[0] + e[0], c[1] + e[1], c[2] + e[2]) == K::Solid)
            };
            let mut cands: Vec<(C3, f64, bool)> = Vec::new();
            for a in -2..=2 {
                for e in -2..=2 {
                    let c = [f[0] + a, f[1], f[2] + e];
                    if (a == 0 && e == 0)
                        || !wet(env, c[0], c[1], c[2])
                        || PitWorld::kind(env, c[0], c[1] + 1, c[2]) != K::Air
                        || PitWorld::kind(env, c[0], c[1] + 2, c[2]) != K::Air
                        || !solid_face(env, c)
                    {
                        continue;
                    }
                    cands.push((
                        c,
                        aipcore::jsmath::hypot([f64::from(a), f64::from(e)]),
                        false,
                    ));
                }
            }
            let mut steps: Vec<(C3, f64, bool)> = Vec::new();
            if cands.is_empty() {
                for e in D6 {
                    if e[0] == 0 && e[2] == 0 {
                        continue;
                    }
                    let c = [f[0] + e[0], f[1], f[2] + e[2]];
                    let k = |dy: i32| PitWorld::kind(env, c[0], c[1] + dy, c[2]);
                    if wet(env, c[0], c[1], c[2])
                        && k(1) == K::Solid
                        && k(2) == K::Air
                        && k(3) == K::Air
                        && wet(env, f[0], f[1], f[2])
                        && PitWorld::kind(env, f[0], f[1] + 1, f[2]) == K::Air
                    {
                        steps.push((c, 1.0, true));
                    }
                }
            }
            cands.sort_by(|a, b| crate::work::jobs::pit::js_cmp(a.1 - b.1));
            let all: Vec<(C3, f64, bool)> = cands.into_iter().take(4).chain(steps).collect();
            for (c, _, step) in all {
                let Some(item) = seal_item(env, 1.0) else {
                    break;
                };
                let mut p = if step {
                    j::o(vec![("ok", j::b(false))])
                } else {
                    out_json(&env.exec_free("place", place_args(c, &item, false)).await)
                };
                if !ok_of(&p) {
                    p = out_json(&env.exec_free("place", place_args(c, &item, true)).await);
                }
                if !ok_of(&p) {
                    continue;
                }
                out.add("filled", 1.0);
                out.set("footing", j::arr3(c));
                if step {
                    let a = j::o(vec![
                        ("x", j::i(c[0].into())),
                        ("y", j::i((c[1] + 1).into())),
                        ("z", j::i(c[2].into())),
                        ("collect", j::b(false)),
                        ("blind", j::b(true)),
                    ]);
                    let m = env.exec_free("mine", a).await;
                    if !m.ok {
                        continue;
                    }
                    out.set("step", j::arr3([c[0], c[1] + 1, c[2]]));
                }
                foot = Some([c[0], c[1] + 1, c[2]]);
                break;
            }
            if foot.is_none() {
                if let Some(e) = fill(env, b, f, max_fill, &mut out).await {
                    if matches!(reason_of(&e), Some("died" | "disconnected")) {
                        return e;
                    }
                }
            }
            f = env.feet();
            shore = foot.or_else(|| shore_cell(env, f, 20));
            swim(env, shore).await;
            f = env.feet();
            if in_water(env, f) {
                out.set("ok", j::b(false));
                out.set("reason", j::s("stuck"));
                out.set(
                    "detail",
                    j::o(vec![
                        ("why", j::s("still in water after the rescue")),
                        ("at", j::cell(f)),
                        ("shore", shore.map_or(Json::Null, j::cell)),
                    ]),
                );
                return out.json();
            }
        }
    }
    if let Some(e) = fill(env, b, f, max_fill, &mut out).await {
        return e;
    }
    out.json()
}
