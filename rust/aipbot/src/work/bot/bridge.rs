//! src/work/bot/bridge.js: the two moves over an abyss, `bridge` (sneak to the edge, a block against the side face of the one under the
//! feet, step onto it) and `sneak_walk` (the way back). The planning (planToward, gapOn, launchCells) is in [`super::abyss`]; workOver and
//! bridgeToward are the env's ([`super::env`]).

use super::moves::{feet, kind, me_name, name_at, temp_add, temp_at, until_r};
use super::Pack;
use crate::act::inputs::Frame;
use crate::act::jsmath::atan2;
use crate::proto::json::Json;
use crate::skills::commands::block::mine;
use crate::skills::commands::item::{count, hold_item, Pick};
use crate::skills::geometry::FACES;
use crate::skills::motion::aim_at_block;
use crate::skills::runner::{fail, j, Ctx, Reason, R};
use crate::skills::world::K;

/// bridge.js BRIDGE_ITEMS
pub const BRIDGE_ITEMS: [&str; 13] = [
    "cobblestone",
    "cobbled_deepslate",
    "netherrack",
    "end_stone",
    "blackstone",
    "dirt",
    "stone",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "deepslate",
    "basalt",
];
/// bridge.js FALL: this much below the level it walks on, the bot has stepped off.
pub const FALL: f64 = 1.2;

fn yaw_of(dx: f64, dz: f64) -> f64 {
    atan2(-dx, -dz)
}

/// bridge.js `fellIf`
fn fell_if(cx: &Ctx, y: i32, placed: usize) -> R<()> {
    if cx.me().pos[1] < f64::from(y) - FALL {
        return fail(
            Reason::Stuck,
            j::o(vec![
                ("why", j::s("the bot left the bridge (it is falling)")),
                ("level", j::i(y.into())),
                ("done", j::i(placed as i64)),
            ]),
        );
    }
    Ok(())
}

/// The cells of `cells: [{x, z}]`.
fn xz_cells(v: &Json) -> Vec<[i32; 2]> {
    v.items()
        .iter()
        .map(|c| {
            [
                c.get("x").int().unwrap_or(0) as i32,
                c.get("z").int().unwrap_or(0) as i32,
            ]
        })
        .collect()
}

/// One block under the next cell, then onto it (bridge.js `extend`). `road` / `build`: the bridge's kind of temporary block, or none.
async fn extend(
    cx: &mut Ctx,
    pk: &Pack,
    y: i32,
    f: [i32; 3],
    n: [i32; 2],
    placed: &mut Vec<[i32; 3]>,
    (road, build): (bool, bool),
) -> R<()> {
    let (dx, dz) = (n[0] - f[0], n[1] - f[2]);
    if dx.abs() + dz.abs() != 1 {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![
                (
                    "why",
                    j::s("bridge cells must follow each other one step along x or z"),
                ),
                ("from", j::cell(f)),
                (
                    "to",
                    j::o(vec![("x", j::i(n[0].into())), ("z", j::i(n[1].into()))]),
                ),
            ]),
        );
    }
    let yaw = yaw_of(f64::from(dx), f64::from(dz));
    let walk = Frame {
        forward: true,
        sneak: true,
        yaw: Some(yaw),
        pitch: Some(0.0),
        ..Frame::default()
    };
    let floor = [n[0], y - 1, n[1]];
    let support = [f[0], y - 1, f[2]];
    let fk = kind(cx, floor);
    if fk == K::Air || fk == K::Water {
        let item = {
            let b = cx.bot();
            BRIDGE_ITEMS
                .iter()
                .find(|nm| {
                    b.kit.reg.block_by_name(nm).is_some()
                        && (count(&b, nm) as f64) - pk.reserved_of(nm) >= 1.0
                })
                .map(|s| s.to_string())
        }
        .or_else(|| pk.choose(&cx.bot(), 1.0, false));
        let Some(item) = item else {
            return fail(
                Reason::MissingItem,
                j::o(vec![
                    ("item", j::s(BRIDGE_ITEMS[0])),
                    (
                        "why",
                        j::s("no block to bridge with (cobblestone, netherrack, end stone ...)"),
                    ),
                    (
                        "tried",
                        j::a(BRIDGE_ITEMS.iter().map(|s| j::s(s)).collect()),
                    ),
                    ("done", j::i(placed.len() as i64)),
                ]),
            );
        };
        if kind(cx, support) != K::Solid {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![
                    ("why", j::s("nothing solid under the feet to place against")),
                    ("cell", j::cell(support)),
                    ("done", j::i(placed.len() as i64)),
                ]),
            );
        }
        hold_item(cx, &item, Pick::Any).await?;
        let (fx, fz) = (f64::from(f[0]) + 0.5, f64::from(f[2]) + 0.5);
        let (ddx, ddz) = (f64::from(dx), f64::from(dz));
        let off = move |cx: &Ctx| {
            let p = cx.me().pos;
            (p[0] - fx) * ddx + (p[2] - fz) * ddz
        };
        cx.phase("bridge_edge", vec![("cell", j::cell(f))]);
        let np = placed.len();
        until_r(
            cx,
            move |cx| {
                fell_if(cx, y, np)?;
                Ok(off(cx) >= 0.6)
            },
            40.0,
            Reason::Stuck,
            move |_| walk,
        )
        .await?;
        for _ in 0..2 {
            cx.tick(Frame {
                sneak: true,
                yaw: Some(yaw),
                pitch: Some(0.0),
                ..Frame::default()
            })
            .await?;
        }
        let face = FACES
            .iter()
            .position(|fc| fc[0] == dx && fc[1] == 0 && fc[2] == dz)
            .map_or(-1, |i| i as i32);
        cx.phase(
            "bridge_place",
            vec![("cell", j::cell(floor)), ("against", j::cell(support))],
        );
        aim_at_block(
            cx,
            support,
            Some(face),
            Frame {
                sneak: true,
                ..Frame::default()
            },
        )
        .await?;
        let me = cx.me();
        let look = Frame {
            yaw: Some(me.yaw),
            pitch: Some(me.pitch),
            sneak: true,
            ..Frame::default()
        };
        if !build {
            temp_add(cx, floor, &item, if road { "road" } else { "bridge" });
        }
        cx.tick(Frame { use_: true, ..look }).await?;
        cx.tick(look).await?;
        let it = item.clone();
        let got = move |cx: &mut Ctx| name_at(cx, floor).as_deref() == Some(it.as_str());
        let g2 = got.clone();
        if let Err(e) = cx.until_f(got, 12.0, Reason::NotConfirmed, look).await {
            cx.idle(10).await?;
            if !g2(cx) {
                return Err(e);
            }
        }
        placed.push(floor);
    }
    let np = placed.len();
    until_r(
        cx,
        move |cx| {
            fell_if(cx, y, np)?;
            let ft = feet(cx);
            Ok(ft[0] == n[0] && ft[2] == n[1] && ft[1] == y && cx.me().on_ground)
        },
        40.0,
        Reason::Stuck,
        move |_| walk,
    )
    .await?;
    Ok(())
}

/// The block the bot laid one step ago, taken away (`bridge_unlay`): only one of its own `bridge` kind; listed reasons are no failure.
async fn unlay(cx: &mut Ctx, old: [i32; 3]) -> R<()> {
    let rec = temp_at(cx, old);
    if rec.is_some_and(|r| r.kind == "bridge" && r.by == me_name(cx)) {
        cx.phase("bridge_unlay", vec![("cell", j::cell(old))]);
        let r = mine(
            cx,
            &j::o(vec![
                ("x", j::i(old[0].into())),
                ("y", j::i(old[1].into())),
                ("z", j::i(old[2].into())),
                ("collect", j::b(false)),
                ("blind", j::b(true)),
            ]),
        )
        .await;
        if let Err(e) = r {
            if !matches!(
                e.reason,
                Reason::InvalidTarget | Reason::MissingTool | Reason::Unreachable
            ) {
                return Err(e);
            }
        }
    }
    Ok(())
}

/// bridge {y, cells, keep?, road?, build?}: returns {placed: [cells], at}.
pub async fn bridge(cx: &mut Ctx, pk: &Pack, a: &Json) -> R<Json> {
    let y = a.get("y").int();
    let cells = a.get("cells");
    let list = xz_cells(cells);
    let (Some(y), true) = (
        y,
        matches!(cells, Json::Arr(_)) && !list.is_empty() && list.len() <= 64,
    ) else {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![("why", j::s("y and 1..64 cells {x, z}"))]),
        );
    };
    let y = y as i32;
    let truthy = |k: &str| {
        let v = a.get(k);
        !(v.absent() || v.is_null() || v.bool() == Some(false))
    };
    let (keep, road, build) = (truthy("keep"), truthy("road"), truthy("build"));
    if !cx.me().on_ground {
        cx.until_f(
            |cx| cx.me().on_ground,
            40.0,
            Reason::Stuck,
            Frame::default(),
        )
        .await?;
    }
    let mut placed: Vec<[i32; 3]> = Vec::new();
    for n in list {
        let f = feet(cx);
        if f[1] != y {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![
                    (
                        "why",
                        j::s(&format!(
                            "the bot stands at y {}, the bridge is at y {y}",
                            f[1]
                        )),
                    ),
                    ("at", j::cell(f)),
                ]),
            );
        }
        extend(cx, pk, y, f, n, &mut placed, (road, build)).await?;
        if !keep && !road && !build {
            unlay(cx, [f[0], y - 1, f[2]]).await?;
        }
    }
    Ok(j::o(vec![
        ("placed", j::a(placed.iter().map(|c| j::cell(*c)).collect())),
        ("at", j::cell(feet(cx))),
    ]))
}

/// sneak_walk {y, cells, unlay?}: along the cells, sneaking, each within 40 ticks; with `unlay` the bridge block just left is taken away.
pub async fn sneak_walk(cx: &mut Ctx, a: &Json) -> R<Json> {
    let mut prev = feet(cx);
    let y = a.get("y").int();
    let cells = a.get("cells");
    let list = xz_cells(cells);
    let (Some(y), true) = (
        y,
        matches!(cells, Json::Arr(_)) && !list.is_empty() && list.len() <= 128,
    ) else {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![("why", j::s("y and 1..128 cells {x, z}"))]),
        );
    };
    let y = y as i32;
    let un = {
        let v = a.get("unlay");
        !(v.absent() || v.is_null() || v.bool() == Some(false))
    };
    for n in list {
        let (nx, nz) = (f64::from(n[0]) + 0.5, f64::from(n[1]) + 0.5);
        cx.phase(
            "sneak_walk",
            vec![(
                "to",
                j::o(vec![("x", j::i(n[0].into())), ("z", j::i(n[1].into()))]),
            )],
        );
        until_r(
            cx,
            move |cx| {
                fell_if(cx, y, 0)?;
                let f = feet(cx);
                let p = cx.me().pos;
                Ok(f[0] == n[0]
                    && f[2] == n[1]
                    && aipcore::jsmath::hypot2(p[0] - nx, p[2] - nz) < 0.35)
            },
            40.0,
            Reason::Stuck,
            move |cx| {
                let p = cx.me().pos;
                Frame {
                    forward: true,
                    sneak: true,
                    pitch: Some(0.0),
                    yaw: Some(yaw_of(nx - p[0], nz - p[2])),
                    ..Frame::default()
                }
            },
        )
        .await?;
        if un && cx.rules.temps {
            let old = [prev[0], y - 1, prev[2]];
            if old[0] != n[0] || old[2] != n[1] {
                unlay(cx, old).await?;
            }
        }
        prev = [n[0], prev[1], n[1]];
    }
    Ok(j::o(vec![("at", j::cell(feet(cx)))]))
}
