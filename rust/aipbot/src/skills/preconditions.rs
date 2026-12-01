//! src/skills/preconditions.js: the preconditions of the instructions that act on a target (docs/implemented/COMMAND-STACK-v1.md). Each
//! condition is decidable from the current state alone; `unmet` returns [] when the instruction may run, else each unmet condition with the
//! measured value. Nothing here walks, equips or names a remedy (the router does).

use super::commands::block::{best_tool, block_at, supports, tunnel_cells, tunnel_problem};
use super::commands::container::{need_of, size_of};
use super::commands::entity::best_weapon;
use super::commands::item::{count, resolve_item_name, worn};
use super::geometry::{dist_to_box, entity_box, ENTITY_REACH, EYE};
use super::motion::{feet_cell, AIM_REACH};
use super::options::Rules;
use super::runner::{j, r2};
use super::world::{Wv, K};
use crate::bot::Bot;
use crate::proto::json::Json;

/// the figure `mine` uses for a blind dig
pub const BLIND_REACH: f64 = 5.0;

/// preconditions.js `eyeOf`: the standing eye (not the sneaking one).
pub fn eye_of(bot: &Bot) -> [f64; 3] {
    let p = bot.act.body.entity.pos;
    [p[0], p[1] + EYE, p[2]]
}

/// preconditions.js `cubeDist`: from `eye` to the nearest point of the block cube at `c`.
pub fn cube_dist(eye: [f64; 3], c: [i32; 3]) -> f64 {
    let d =
        |a: f64, lo: f64| aipcore::jsmath::max(aipcore::jsmath::max(lo - a, 0.0), a - (lo + 1.0));
    aipcore::jsmath::hypot([
        d(eye[0], f64::from(c[0])),
        d(eye[1], f64::from(c[1])),
        d(eye[2], f64::from(c[2])),
    ])
}

fn held(bot: &Bot, name: &str, rules: Option<&Rules>) -> bool {
    bot.inv
        .held()
        .is_some_and(|h| &*h.name == name && rules.is_none_or(|r| !worn(bot, r, h)))
}

fn reach(eye: [f64; 3], c: [i32; 3], max: f64) -> Option<Json> {
    let d = cube_dist(eye, c);
    if d > max {
        Some(j::o(vec![
            ("need", j::s("in_reach")),
            ("dist", j::n(r2(d))),
            ("max", j::n(r2(max))),
        ]))
    } else {
        None
    }
}

fn need(n: &str, kv: Vec<(&str, Json)>) -> Json {
    let mut v = vec![("need", j::s(n))];
    v.extend(kv);
    j::o(v)
}

fn cell_of(a: &Json) -> [i32; 3] {
    [
        a.get("x").int().unwrap_or(0) as i32,
        a.get("y").int().unwrap_or(0) as i32,
        a.get("z").int().unwrap_or(0) as i32,
    ]
}

/// preconditions.js `unmet(bot, name, args)`.
pub fn unmet(bot: &mut Bot, rules: &Rules, name: &str, a: &Json) -> Vec<Json> {
    let eye = eye_of(bot);
    let mut out: Vec<Json> = Vec::new();
    match name {
        "mine" => {
            let cell = cell_of(a);
            let (b, kind) = {
                let mut w = Wv::of(bot, rules);
                (block_at(&mut w, cell), w.kind_at(cell[0], cell[1], cell[2]))
            };
            let Some(b) = b else {
                return vec![need("chunk_loaded", vec![("cell", j::cell(cell))])];
            };
            if matches!(b.name.as_str(), "air" | "cave_air" | "void_air")
                || !b.diggable
                || kind == K::Liquid
                || kind == K::Water
            {
                return out;
            }
            let max = if a.get("blind").bool().unwrap_or(false) {
                BLIND_REACH
            } else {
                AIM_REACH
            };
            out.extend(reach(eye, cell, max));
            if let Some((Some(t), _)) = best_tool(bot, rules, b.state, false) {
                if !held(bot, &t, Some(rules)) {
                    out.push(need("tool_held", vec![("item", j::s(&t))]));
                }
            }
            out
        }
        "place" => {
            let cell = cell_of(a);
            let item = a.get("item").str().unwrap_or("").to_string();
            let have = count(bot, &item);
            let mut w = Wv::of(bot, rules);
            if block_at(&mut w, cell).is_none() {
                let mut v = Vec::new();
                if have < 1 {
                    v.push(need(
                        "item_in_pack",
                        vec![("item", j::s(&item)), ("count", j::i(1))],
                    ));
                }
                v.push(need("chunk_loaded", vec![("cell", j::cell(cell))]));
                return v;
            }
            let rd = a.get("recipe").get("support").str().and_then(|s| match s {
                "north" => Some([0, 0, -1]),
                "south" => Some([0, 0, 1]),
                "west" => Some([-1, 0, 0]),
                "east" => Some([1, 0, 0]),
                "up" => Some([0, 1, 0]),
                "down" => Some([0, -1, 0]),
                _ => None,
            });
            let refs: Vec<[i32; 3]> = match rd {
                Some(d) if !a.get("recipe").is_null() => {
                    vec![[cell[0] + d[0], cell[1] + d[1], cell[2] + d[2]]]
                }
                _ => supports(&mut w, cell).iter().map(|s| s.cell).collect(),
            };
            drop(w);
            if !refs.is_empty() {
                let near = refs
                    .iter()
                    .map(|r| cube_dist(eye, *r))
                    .fold(f64::INFINITY, |m, v| if v < m { v } else { m });
                if near > AIM_REACH {
                    out.push(need(
                        "in_reach",
                        vec![("dist", j::n(r2(near))), ("max", j::n(r2(AIM_REACH)))],
                    ));
                }
            }
            let p = bot.act.body.entity.pos;
            let ox = |v: f64, lo: i32| v + 0.3 > f64::from(lo) && v - 0.3 < f64::from(lo) + 1.0;
            if ox(p[0], cell[0])
                && ox(p[2], cell[2])
                && p[1] < f64::from(cell[1]) + 1.0
                && p[1] + 1.8 > f64::from(cell[1])
            {
                out.push(need("cell_free", vec![("cell", j::cell(cell))]));
            }
            if have < 1 {
                out.push(need(
                    "item_in_pack",
                    vec![("item", j::s(&item)), ("count", j::i(1))],
                ));
            } else if !held(bot, &item, None) {
                out.push(need("item_held", vec![("item", j::s(&item))]));
            }
            out
        }
        "activate" => {
            let cell = cell_of(a);
            if Wv::of(bot, rules).sid(cell[0], cell[1], cell[2]).is_none() {
                return vec![need("chunk_loaded", vec![("cell", j::cell(cell))])];
            }
            out.extend(reach(eye, cell, AIM_REACH));
            if let Some(it) = a.get("item").str() {
                let n = resolve_item_name(bot, it);
                if count(bot, &n) < 1 {
                    out.push(need(
                        "item_in_pack",
                        vec![("item", j::s(&n)), ("count", j::i(1))],
                    ));
                } else if !held(bot, &n, None) {
                    out.push(need("item_held", vec![("item", j::s(&n))]));
                }
            }
            out
        }
        "set_contents" => {
            let cell = cell_of(a);
            let (name, state) = {
                let mut w = Wv::of(bot, rules);
                let b = block_at(&mut w, cell);
                (b.as_ref().map(|b| b.name.clone()), b.map(|b| b.state))
            };
            for (item, n) in need_of(bot, a, size_of(bot, name.as_deref(), state)) {
                if count(bot, &item) < n {
                    out.push(need(
                        "item_in_pack",
                        vec![("item", j::s(&item)), ("count", j::i(n))],
                    ));
                }
            }
            if name.is_none() {
                out.push(need("chunk_loaded", vec![("cell", j::cell(cell))]));
                return out;
            }
            out.extend(reach(eye, cell, AIM_REACH));
            out
        }
        "attack" => {
            let id = a.get("entity").int().unwrap_or(-1) as i32;
            let st = &bot.session.state;
            let Some(e) = st.entity(id).filter(|e| Some(e.id) != st.me) else {
                return out;
            };
            let w = if e.width != 0.0 { e.width } else { 0.6 };
            let h = if e.height != 0.0 { e.height } else { 1.8 };
            let d = dist_to_box(eye, entity_box(e.position, w, h));
            if d > ENTITY_REACH - 0.2 {
                out.push(need(
                    "in_reach",
                    vec![("dist", j::n(r2(d))), ("max", j::n(r2(ENTITY_REACH - 0.2)))],
                ));
            }
            if let (Some(wp), _) = best_weapon(bot) {
                if !held(bot, &wp, None) {
                    out.push(need("tool_held", vec![("item", j::s(&wp))]));
                }
            }
            out
        }
        "tunnel" => {
            let f = feet_cell(bot.act.body.entity.pos);
            let dir = a.get("dir").str().unwrap_or("north").to_string();
            let dy = a.get("dy").int().unwrap_or(0) as i32;
            let mut first: Option<u32> = None;
            {
                let mut w = Wv::of(bot, rules);
                if tunnel_problem(&mut w, f, &dir, dy).is_some() {
                    return out;
                }
                for c in tunnel_cells(f, &dir, dy).1 {
                    let Some(b) = block_at(&mut w, c) else {
                        continue;
                    };
                    if w.kind_at(c[0], c[1], c[2]) != K::Solid {
                        continue;
                    }
                    first = Some(b.state);
                    break;
                }
            }
            if let Some(s) = first {
                if let Some((Some(t), _)) = best_tool(bot, rules, s, false) {
                    if !held(bot, &t, Some(rules)) {
                        out.push(need("tool_held", vec![("item", j::s(&t))]));
                    }
                }
            }
            out
        }
        _ => out,
    }
}
