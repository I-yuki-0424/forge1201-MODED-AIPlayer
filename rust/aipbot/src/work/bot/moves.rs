//! src/work/bot/moves.js: the movements only the work layer uses, written like the action layer's commands (an async fn over the runner's
//! `Ctx`, per-tick input frames, a named reason) but not registered among the action layer's COMMANDS (the RL action matrix stays as it was
//! trained): pillar, descend, harvest, mine_hand, take_usable, deposit_many, take_many, take_shulker, stash_worn, and bridge.js's bridge and
//! sneak_walk. [`run_move`] is moves.js `runMove`.
//!
//! What the JS read from `bot.__*`: the temporary-block registry (`__temps`) is the action layer's `Rules::site` (only when `Rules::temps`),
//! the operator's temporary blocks and the job's hold-back (`__reserve`) are [`Pack`].

use super::Pack;
use crate::act::inputs::{Cell, Frame};
use crate::act::jsmath::atan2;
use crate::client::inv::Item;
use crate::proto::json::Json;
use crate::skills::commands::block::{drop_of, mine};
use crate::skills::commands::gui::{
    close_window, in_container, in_player, is_container, open_at, station,
};
use crate::skills::commands::item::{count, hold_item, inv_message, Pick};
use crate::skills::exec::Io;
use crate::skills::motion::{centre, feet_cell, hdist};
use crate::skills::options::{MineBox, Temp};
use crate::skills::runner::{err, fail, finish, j, Cancel, Ctx, Fail, Outcome, Reason, R};
use crate::skills::world::K;
use crate::skills::Rules;
use std::sync::Arc;

/// moves.js HAND_ITEMS: blocks a bot breaks without a tool.
pub const HAND_ITEMS: [&str; 3] = ["dirt", "coarse_dirt", "grass_block"];
/// moves.js PLACE_ABOVE: the feet this far above the old floor, the placed block no longer touches the body.
pub const PLACE_ABOVE: f64 = 1.002;

// ---- small readers (never across an await)

pub(crate) fn feet(cx: &Ctx) -> [i32; 3] {
    feet_cell(cx.me().pos)
}
pub(crate) fn kind(cx: &Ctx, c: [i32; 3]) -> K {
    cx.world(|w| w.kind_at(c[0], c[1], c[2]))
}
pub(crate) fn name_at(cx: &Ctx, c: [i32; 3]) -> Option<String> {
    cx.world(|w| w.name_at(c[0], c[1], c[2]).map(str::to_string))
}
pub(crate) fn me_name(cx: &Ctx) -> String {
    cx.bot().session.state.username.clone()
}
pub(crate) fn dim(cx: &Ctx) -> String {
    super::dim_of(&cx.bot())
}
/// `bot.__temps.get(dimOf(bot), cell)` (None without a registry)
pub(crate) fn temp_at(cx: &Ctx, c: [i32; 3]) -> Option<Temp> {
    if !cx.rules.temps {
        return None;
    }
    cx.rules.site.temp(&dim(cx), c)
}
/// `T.add({dim, x, y, z, item, kind, by})` when the bot has a registry
pub(crate) fn temp_add(cx: &Ctx, c: [i32; 3], item: &str, kind: &str) {
    if !cx.rules.temps {
        return;
    }
    cx.rules.site.add_temp(Temp {
        dim: dim(cx),
        cell: c,
        item: item.to_string(),
        kind: kind.to_string(),
        by: me_name(cx),
    });
}
pub(crate) fn temp_remove(cx: &Ctx, c: [i32; 3]) {
    if cx.rules.temps {
        cx.rules.site.remove_temp(&dim(cx), c);
    }
}
/// fixtures.js `coversContainer(w, f)`: the block under the feet cell is the top of a container.
pub(crate) fn covers_container(cx: &Ctx, f: [i32; 3]) -> bool {
    crate::work::fixtures::covers_container(name_at(cx, [f[0], f[1] - 1, f[2]]).as_deref())
}
/// `!bot.inventory.items().some((i) => i.name.endsWith('_pickaxe') && !options.isWorn(bot, i))`
pub(crate) fn hand_only(cx: &Ctx) -> bool {
    let b = cx.bot();
    !b.inv.inventory.items().iter().any(|(_, i)| {
        i.name.ends_with("_pickaxe") && !crate::skills::commands::item::worn(&b, &cx.rules, i)
    })
}
/// `bot.registry.blocksByName[n] && count(bot, n) >= 1`
fn have_block(cx: &Ctx, n: &str) -> bool {
    let b = cx.bot();
    b.kit.reg.block_by_name(n).is_some() && count(&b, n) >= 1
}
fn args_mine(c: [i32; 3], extra: Vec<(&str, Json)>) -> Json {
    let mut kv = vec![
        ("x", j::i(c[0].into())),
        ("y", j::i(c[1].into())),
        ("z", j::i(c[2].into())),
    ];
    kv.extend(extra);
    j::o(kv)
}
fn reason_in(e: &Fail, list: &[Reason]) -> bool {
    list.contains(&e.reason)
}
/// The centring step of pillar and descend: a body more than 0.15 off the middle of `f` walks (sneaking) to within 0.12; a failure is
/// ignored (`.catch(() => null)`).
async fn centre_on(cx: &mut Ctx, f: [i32; 3]) {
    let mid = centre(f);
    if hdist(cx.me().pos, mid) > 0.15 {
        let _ = cx
            .until(
                move |cx| hdist(cx.me().pos, mid) <= 0.12,
                25.0,
                Reason::Stuck,
                move |cx| {
                    let p = cx.me().pos;
                    Frame {
                        forward: hdist(p, mid) > 0.1,
                        sneak: true,
                        yaw: Some(atan2(-(mid[0] - p[0]), -(mid[2] - p[2]))),
                        ..Frame::default()
                    }
                },
            )
            .await;
    }
}
fn look_frame(yaw: f64, pitch: f64) -> Frame {
    Frame {
        yaw: Some(yaw),
        pitch: Some(pitch),
        ..Frame::default()
    }
}
/// `ctx.until(pred, ticks, reason, frame)` whose predicate may throw (bridge.js `fellIf`).
pub(crate) async fn until_r(
    cx: &mut Ctx,
    mut pred: impl FnMut(&mut Ctx) -> R<bool> + Send,
    ticks: f64,
    reason: Reason,
    mut frame: impl FnMut(&mut Ctx) -> Frame + Send,
) -> R<u64> {
    let n = (ticks * cx.scale()).ceil() as u64;
    for i in 0..n {
        if pred(cx)? {
            return Ok(i);
        }
        let f = frame(cx);
        cx.tick(f).await?;
    }
    if pred(cx)? {
        return Ok(n);
    }
    fail(
        reason,
        j::o(vec![
            ("waited_ticks", j::i(n as i64)),
            ("phase", j::s(&cx.phase_name)),
        ]),
    )
}
/// `try { await ctx.until(got, 12, 'not_confirmed', frame); } catch (e) { await ctx.idle(10); if (!got()) throw e; }`
async fn confirm_place(cx: &mut Ctx, cell: [i32; 3], item: &str, frame: Frame) -> R<()> {
    let it = item.to_string();
    let got = move |cx: &mut Ctx| name_at(cx, cell).as_deref() == Some(it.as_str());
    let g2 = got.clone();
    match cx.until_f(got, 12.0, Reason::NotConfirmed, frame).await {
        Ok(_) => Ok(()),
        Err(e) => {
            cx.idle(10).await?;
            if !g2(cx) {
                return Err(e);
            }
            Ok(())
        }
    }
}

/// A box `{x0, x1, z0, z1, top, bottom}` from JSON.
pub fn mine_box_of(v: &Json) -> Option<MineBox> {
    Some(MineBox {
        x0: v.get("x0").int()? as i32,
        x1: v.get("x1").int()? as i32,
        z0: v.get("z0").int()? as i32,
        z1: v.get("z1").int()? as i32,
        top: v.get("top").int()? as i32,
        bottom: v.get("bottom").int()? as i32,
    })
}
fn names_of(v: &Json) -> Option<Vec<String>> {
    match v {
        Json::Arr(a) => Some(
            a.iter()
                .map(|x| x.str().unwrap_or("").to_string())
                .collect(),
        ),
        _ => None,
    }
}
fn cell_json(c: Option<[i32; 3]>) -> Json {
    c.map_or(Json::Null, j::cell)
}

/// pillar {levels, items?, within?}: rise `levels` blocks on a column of temporary blocks, the one two below broken each level (moves.js).
pub async fn pillar(cx: &mut Ctx, pk: &Pack, a: &Json) -> R<Json> {
    let levels = match a.get("levels").int() {
        Some(l) if (1..=320).contains(&l) => l,
        _ => {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![("why", j::s("levels 1..320"))]),
            )
        }
    };
    let items = names_of(a.get("items"));
    let within = mine_box_of(a.get("within"));
    let start = feet(cx);
    if !cx.me().on_ground {
        cx.until_f(
            |cx| cx.me().on_ground,
            40.0,
            Reason::Stuck,
            Frame::default(),
        )
        .await?;
    }
    let mut prev: Option<[i32; 3]> = None;
    let mut placed: i64 = 0;
    for i in 0..levels {
        let f = feet(cx);
        if kind(cx, [f[0], f[1] - 1, f[2]]) != K::Solid {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![
                    ("why", j::s("nothing solid under the feet")),
                    ("at", j::cell(f)),
                    ("done", j::i(placed)),
                ]),
            );
        }
        centre_on(cx, f).await;
        if let Some(under) = temp_at(cx, [f[0], f[1] - 1, f[2]]) {
            let me = me_name(cx);
            if !under.by.is_empty()
                && under.by != me
                && under.kind != "road"
                && under.kind != "seal"
                && under.kind != "rescue"
            {
                return fail(
                    Reason::InvalidTarget,
                    j::o(vec![
                        ("why", j::s("standing on another bot's block")),
                        ("crowded", j::b(true)),
                        ("at", j::cell(f)),
                        ("done", j::i(placed)),
                        ("by", j::s(&under.by)),
                    ]),
                );
            }
        }
        if covers_container(cx, f) {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![
                    (
                        "why",
                        j::s("standing on a container: a pillar here would cover it"),
                    ),
                    ("at", j::cell(f)),
                    ("done", j::i(placed)),
                ]),
            );
        }
        for dy in [2, 1] {
            let c = [f[0], f[1] + dy, f[2]];
            if kind(cx, c) == K::Air {
                continue;
            }
            cx.phase("pillar_clear_overhead", vec![("cell", j::cell(c))]);
            let r = mine(
                cx,
                &args_mine(c, vec![("collect", j::b(false)), ("hand", j::b(true))]),
            )
            .await
            .err();
            if r.is_some() || kind(cx, c) != K::Air {
                let mut d = vec![
                    ("why", j::s("no head room above for the jump")),
                    ("at", j::cell(c)),
                    ("done", j::i(placed)),
                ];
                if let Some(r) = &r {
                    d.push(("cause", j::s(r.reason.as_str())));
                }
                return fail(Reason::InvalidTarget, j::o(d));
            }
        }
        let hand = hand_only(cx);
        let pick = |cx: &Ctx| -> Option<String> {
            match &items {
                Some(list) => {
                    let mut all: Vec<&str> = if hand {
                        HAND_ITEMS.to_vec()
                    } else {
                        Vec::new()
                    };
                    all.extend(list.iter().map(String::as_str));
                    all.into_iter()
                        .find(|n| have_block(cx, n))
                        .map(str::to_string)
                }
                None => pk.choose(&cx.bot(), 1.0, hand),
            }
        };
        let mut item = pick(cx);
        let mut harvest: Option<Json> = None;
        if item.is_none() {
            if let Some(b) = within {
                harvest = Some(harvest_block(cx, pk, f, b, items.as_deref()).await?);
                item = pick(cx);
            }
        }
        let Some(item) = item else {
            let first = items
                .as_ref()
                .and_then(|l| l.first().cloned())
                .unwrap_or_else(|| pk.first_base());
            let mut d = vec![
                ("item", j::s(&first)),
                ("why", j::s("no low-value block to stack")),
                (
                    "tried",
                    match &items {
                        Some(l) => j::a(l.iter().map(|s| j::s(s)).collect()),
                        None => j::s("any placeable low-value block"),
                    },
                ),
                ("done", j::i(placed)),
            ];
            if let Some(h) = harvest {
                d.push(("harvest", h));
            }
            return fail(Reason::MissingItem, j::o(d));
        };
        hold_item(cx, &item, Pick::Any).await?;
        let look = look_frame(cx.me().yaw, -std::f64::consts::FRAC_PI_2);
        cx.phase(
            "pillar_jump",
            vec![("level", j::i(i + 1)), ("of", j::i(levels))],
        );
        cx.tick(Frame { jump: true, ..look }).await?;
        let fy = f64::from(f[1]);
        cx.until_f(
            move |cx| cx.me().pos[1] >= fy + PLACE_ABOVE,
            14.0,
            Reason::Stuck,
            Frame { jump: true, ..look },
        )
        .await?;
        let cell = f;
        temp_add(cx, cell, &item, "pillar");
        cx.tick(Frame { use_: true, ..look }).await?;
        cx.tick(look).await?;
        confirm_place(cx, cell, &item, look).await?;
        let fy1 = f[1] + 1;
        cx.until_f(
            move |cx| cx.me().on_ground && feet(cx)[1] == fy1,
            30.0,
            Reason::Stuck,
            look,
        )
        .await?;
        placed += 1;
        if let Some(p) = prev {
            cx.phase("pillar_unstack", vec![("cell", j::cell(p))]);
            let mut k = 0;
            while k < 2 && kind(cx, p) == K::Solid {
                let r = mine(
                    cx,
                    &args_mine(
                        p,
                        vec![
                            ("collect", j::b(false)),
                            ("blind", j::b(true)),
                            ("hand", j::b(true)),
                        ],
                    ),
                )
                .await;
                if let Err(e) = r {
                    if !reason_in(
                        &e,
                        &[
                            Reason::InvalidTarget,
                            Reason::MissingTool,
                            Reason::NotVisible,
                            Reason::Timeout,
                            Reason::NotConfirmed,
                        ],
                    ) {
                        return Err(e);
                    }
                }
                k += 1;
            }
            if cx.rules.temps && kind(cx, p) != K::Solid {
                temp_remove(cx, p);
            }
        }
        prev = Some(cell);
    }
    let top = feet(cx);
    Ok(j::o(vec![
        ("from", j::cell(start)),
        ("top", j::cell(top)),
        ("last", cell_json(prev)),
        ("levels", j::i(placed)),
    ]))
}

/// One step of `descend` from the feet cell (moves.js `descendStep`, pure).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DescendStep {
    PlaceBreak,
    Break,
    Stop(String),
}

/// moves.js `descendStep(kindAt, f)`.
pub fn descend_step(kind_at: &mut dyn FnMut(i32, i32, i32) -> K, f: [i32; 3]) -> DescendStep {
    if kind_at(f[0], f[1] - 1, f[2]) != K::Solid {
        return DescendStep::Stop("nothing solid under the feet".into());
    }
    let k = kind_at(f[0], f[1] - 2, f[2]);
    match k {
        K::Solid => DescendStep::Break,
        K::Air | K::Climb => DescendStep::PlaceBreak,
        K::Unknown => DescendStep::Stop("the cell below is not loaded".into()),
        other => DescendStep::Stop(format!("{} below", crate::skills::world::kind_name(other))),
    }
}

/// descend {levels}: the reverse of the pillar (moves.js).
pub async fn descend(cx: &mut Ctx, pk: &Pack, a: &Json) -> R<Json> {
    let levels = match a.get("levels").int() {
        Some(l) if (1..=320).contains(&l) => l,
        _ => {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![("why", j::s("levels 1..320"))]),
            )
        }
    };
    if !cx.me().on_ground {
        cx.until_f(
            |cx| cx.me().on_ground,
            40.0,
            Reason::Stuck,
            Frame::default(),
        )
        .await?;
    }
    let start = feet(cx);
    let mut done: i64 = 0;
    let mut stopped: Option<String> = None;
    for _ in 0..levels {
        let f0 = feet(cx);
        centre_on(cx, f0).await;
        let f = feet(cx);
        let step = cx.world(|w| descend_step(&mut |x, y, z| w.kind_at(x, y, z), f));
        if let DescendStep::Stop(why) = &step {
            if done == 0 {
                return fail(
                    Reason::InvalidTarget,
                    j::o(vec![("why", j::s(why)), ("at", j::cell(f))]),
                );
            }
            stopped = Some(why.clone());
            break;
        }
        let under = [f[0], f[1] - 1, f[2]];
        let below = [f[0], f[1] - 2, f[2]];
        if covers_container(cx, f) {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![
                    ("why", j::s("standing on a container")),
                    ("at", j::cell(f)),
                    ("done", j::i(done)),
                ]),
            );
        }
        if step == DescendStep::PlaceBreak {
            let hand = hand_only(cx);
            let item = pk.choose(&cx.bot(), 1.0, hand);
            let Some(item) = item else {
                return fail(
                    Reason::MissingItem,
                    j::o(vec![
                        ("item", j::s(&pk.first_base())),
                        ("why", j::s("no low-value block to go down on")),
                        ("tried", j::s("any placeable low-value block")),
                        ("done", j::i(done)),
                    ]),
                );
            };
            hold_item(cx, &item, Pick::Any).await?;
            cx.phase("descend_place", vec![("cell", j::cell(below))]);
            temp_add(cx, below, &item, "pillar");
            cx.tick(Frame {
                use_: true,
                cell: Some(Cell {
                    x: under[0],
                    y: under[1],
                    z: under[2],
                    face: Some(0),
                    cursor: None,
                }),
                ..Frame::default()
            })
            .await?;
            cx.tick(Frame::default()).await?;
            confirm_place(cx, below, &item, Frame::default()).await?;
        }
        cx.phase("descend_break", vec![("cell", j::cell(under))]);
        let r = mine(
            cx,
            &args_mine(
                under,
                vec![
                    ("collect", j::b(false)),
                    ("blind", j::b(true)),
                    ("hand", j::b(true)),
                ],
            ),
        )
        .await;
        if let Err(e) = r {
            if e.reason != Reason::InvalidTarget {
                return Err(e);
            }
        }
        let fy = f[1] - 1;
        cx.until_f(
            move |cx| cx.me().on_ground && feet(cx)[1] == fy,
            100.0,
            Reason::Stuck,
            Frame::default(),
        )
        .await?;
        done += 1;
        if step == DescendStep::Break {
            break;
        }
    }
    let mut out = vec![
        ("from", j::cell(start)),
        ("at", j::cell(feet(cx))),
        ("levels", j::i(done)),
    ];
    if let Some(s) = stopped {
        out.push(("stopped", j::s(&s)));
    }
    Ok(j::o(out))
}

/// moves.js `harvestBlock(ctx, f, within, items)`: one stackable block out of the undug part of the pit box beside the bot. {tried, got}.
pub async fn harvest_block(
    cx: &mut Ctx,
    pk: &Pack,
    f: [i32; 3],
    within: MineBox,
    items: Option<&[String]>,
) -> R<Json> {
    let list: Option<Vec<String>> = items.map(<[String]>::to_vec);
    let wanted = |cx: &Ctx, n: &str| -> bool {
        (match &list {
            Some(l) if !l.is_empty() => l.iter().any(|x| x == n),
            _ => false,
        }) || pk.is_temp(&cx.bot(), n)
    };
    let have = |cx: &Ctx| -> Option<String> {
        list.as_ref()
            .and_then(|l| l.iter().find(|n| have_block(cx, n)).cloned())
            .or_else(|| pk.choose(&cx.bot(), 1.0, false))
    };
    let inside = |c: [i32; 3]| {
        c[0] >= within.x0
            && c[0] <= within.x1
            && c[2] >= within.z0
            && c[2] <= within.z1
            && c[1] <= within.top
            && c[1] >= within.bottom
    };
    let wet = |cx: &Ctx, c: [i32; 3]| {
        [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ]
        .iter()
        .any(|d| {
            matches!(
                kind(cx, [c[0] + d[0], c[1] + d[1], c[2] + d[2]]),
                K::Water | K::Liquid | K::Danger
            )
        })
    };
    let mut cand = Vec::new();
    for dy in [1, 0] {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            cand.push([f[0] + dx, f[1] + dy, f[2] + dz]);
        }
    }
    cand.push([f[0], f[1] + 2, f[2]]);
    let (mut tried, mut got): (i64, Option<String>) = (0, None);
    for c in cand {
        if tried >= 6 {
            break;
        }
        if !inside(c) || kind(cx, c) != K::Solid || wet(cx, c) {
            continue;
        }
        let (bname, drop) = {
            let b = cx.bot();
            let sid = {
                let mut w = crate::skills::world::Wv::of(&b, &cx.rules);
                (
                    w.sid(c[0], c[1], c[2]),
                    w.name_at(c[0], c[1], c[2]).map(str::to_string),
                )
            };
            (sid.1, sid.0.and_then(|s| drop_of(&b, s)))
        };
        let Some(drop) = drop else { continue };
        if !wanted(cx, &drop) {
            continue;
        }
        tried += 1;
        cx.phase(
            "pillar_harvest",
            vec![
                ("cell", j::cell(c)),
                ("block", bname.as_deref().map_or(Json::Null, j::s)),
            ],
        );
        let _ = mine(cx, &args_mine(c, vec![("collect", j::b(true))])).await;
        if let Some(g) = have(cx) {
            got = Some(g);
            break;
        }
    }
    Ok(j::o(vec![
        ("tried", j::i(tried)),
        ("got", got.as_deref().map_or(Json::Null, j::s)),
    ]))
}

/// The work moves' names and tick budgets (moves.js MOVES with bridge.js's).
pub fn ticks(name: &str, a: &Json) -> Option<u64> {
    let n = |k: &str| a.get(k).items().len().max(1) as u64;
    let levels = || {
        a.get("levels")
            .num()
            .filter(|v| *v != 0.0 && !v.is_nan())
            .unwrap_or(1.0)
    };
    Some(match name {
        "descend" => (200.0 + 200.0 * levels()) as u64,
        "mine_hand" => 400,
        "harvest" => 700,
        "pillar" => (200.0 + 260.0 * levels()) as u64,
        "take_usable" | "stash_worn" => 800,
        "deposit_many" | "take_many" => 400 + 120 * n("items"),
        "take_shulker" => 500,
        "bridge" => 120 + 160 * n("cells"),
        "sneak_walk" => 80 + 60 * n("cells"),
        _ => return None,
    })
}
/// moves.js `Object.keys(MOVES)` (the order of the `known` list).
pub const MOVE_NAMES: [&str; 11] = [
    "descend",
    "mine_hand",
    "harvest",
    "pillar",
    "take_usable",
    "deposit_many",
    "stash_worn",
    "take_many",
    "take_shulker",
    "bridge",
    "sneak_walk",
];

/// The JS function name of a move (the corpus' `run` lines carry it).
pub fn fn_name(name: &str) -> &'static str {
    match name {
        "descend" => "descend",
        "mine_hand" => "mineHand",
        "harvest" => "harvest",
        "pillar" => "pillar",
        "take_usable" => "takeUsable",
        "deposit_many" => "depositMany",
        "stash_worn" => "stashWorn",
        "take_many" => "takeMany",
        "take_shulker" => "takeShulker",
        "bridge" => "bridge",
        "sneak_walk" => "sneakWalk",
        _ => "",
    }
}
/// The move of a JS function name.
pub fn move_of_fn(f: &str) -> Option<&'static str> {
    MOVE_NAMES.iter().copied().find(|m| fn_name(m) == f)
}

async fn dispatch(cx: &mut Ctx, pk: &Pack, name: &str, a: &Json) -> R<Json> {
    match name {
        "pillar" => pillar(cx, pk, a).await,
        "descend" => descend(cx, pk, a).await,
        "mine_hand" => {
            mine(
                cx,
                &j::o(vec![
                    ("x", a.get("x").clone()),
                    ("y", a.get("y").clone()),
                    ("z", a.get("z").clone()),
                    ("collect", j::b(false)),
                    ("hand", j::b(true)),
                ]),
            )
            .await
        }
        "harvest" => {
            let f = feet(cx);
            let items = names_of(a.get("items")).unwrap_or_default();
            match mine_box_of(a.get("within")) {
                Some(b) => harvest_block(cx, pk, f, b, Some(&items)).await,
                // `a.within` undefined: `within.x0` throws a TypeError in JS (an internal error)
                None => fail(
                    Reason::Internal,
                    j::o(vec![(
                        "error",
                        j::s("TypeError: Cannot read properties of undefined (reading 'x0')"),
                    )]),
                ),
            }
        }
        "take_usable" => take_usable(cx, a).await,
        "deposit_many" => deposit_many(cx, a).await,
        "take_many" => take_many(cx, a).await,
        "take_shulker" => take_shulker(cx, a).await,
        "stash_worn" => stash_worn(cx, a).await,
        "bridge" => super::bridge::bridge(cx, pk, a).await,
        "sneak_walk" => super::bridge::sneak_walk(cx, a).await,
        _ => fail(Reason::InvalidArgs, j::o(vec![])),
    }
}

/// How a work move runs (`runMove(bot, name, args, {cancel, maxTicks})`; `body`: the bot's skills body; `cancel_at`: replays only).
#[derive(Clone, Default)]
pub struct MoveOpts {
    pub cancel: Cancel,
    pub max_ticks: Option<u64>,
    pub body: Option<i64>,
    pub cancel_at: Option<u64>,
}

/// moves.js `runMove(bot, name, args, opts)`: never fails, always an [`Outcome`].
pub async fn run_move(
    io: Arc<Io>,
    rules: Arc<Rules>,
    pk: &Pack,
    name: &str,
    a: &Json,
    o: MoveOpts,
) -> Outcome {
    let Some(t) = ticks(name, a) else {
        return Outcome::failed(
            Reason::InvalidArgs,
            j::o(vec![
                ("why", j::s(&format!("unknown move {name}"))),
                ("known", j::a(MOVE_NAMES.iter().map(|m| j::s(m)).collect())),
            ]),
        );
    };
    let max_ticks = o.max_ticks.filter(|m| *m > 0).unwrap_or(t);
    let t0 = io.bot().act.at.wall;
    let mut cx = Ctx::new(
        io,
        rules,
        o.body.unwrap_or(crate::skills::SKILL_BODY),
        false,
        max_ticks,
        o.cancel,
    );
    cx.cancel_at = o.cancel_at;
    let r = dispatch(&mut cx, pk, name, a).await;
    finish(cx, r, t0)
}

// ---- tools and containers

/// moves.js TIER_ORDER
pub const TIER_ORDER: [&str; 6] = ["netherite", "diamond", "iron", "stone", "golden", "wooden"];

/// A stack as the tool choice reads it (name, uses left).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolStack {
    pub slot: usize,
    pub name: String,
    pub id: i32,
    pub max_durability: Option<u32>,
    pub damage: i64,
}

impl ToolStack {
    pub fn of(bot: &crate::bot::Bot, slot: usize, it: &Item) -> ToolStack {
        ToolStack {
            slot,
            name: it.name.to_string(),
            id: it.id,
            max_durability: bot
                .kit
                .reg
                .item_by_name(&it.name)
                .and_then(|d| d.max_durability),
            damage: crate::skills::options::damage_of(it),
        }
    }
    /// options.js `usesLeft` (null: it does not wear out)
    pub fn uses_left(&self) -> Option<f64> {
        crate::skills::options::uses_left(self.max_durability, self.damage)
    }
}

/// moves.js `wornOut(item)` with options.js DEFAULTS (wornMin 8, wornReserve 0.06).
pub fn worn_out(s: &ToolStack) -> bool {
    match s.uses_left() {
        Some(left) => {
            let m = f64::from(s.max_durability.unwrap_or(0));
            left <= aipcore::jsmath::max(8.0, (m * 0.06).ceil())
        }
        None => false,
    }
}

/// moves.js `pickUsable(items, cls)`: the best usable tool of the class (tier, then uses left) and how many of the class are worn.
pub fn pick_usable(items: &[ToolStack], cls: &str) -> (Option<ToolStack>, usize) {
    let tier = |n: &str| {
        let t = n.split('_').next().unwrap_or("");
        TIER_ORDER
            .iter()
            .position(|x| *x == t)
            .unwrap_or(TIER_ORDER.len()) as f64
    };
    let suffix = format!("_{cls}");
    let of_class: Vec<&ToolStack> = items.iter().filter(|i| i.name.ends_with(&suffix)).collect();
    let mut usable: Vec<&ToolStack> = of_class.iter().copied().filter(|i| !worn_out(i)).collect();
    // `null - x` is `-x` in JS: a stack that does not wear out counts as 0 uses left in the comparison
    let ul = |s: &ToolStack| s.uses_left().unwrap_or(0.0);
    super::v8sort::sort(&mut usable, |a, b| {
        let d = tier(&a.name) - tier(&b.name);
        if d != 0.0 {
            d
        } else {
            ul(b) - ul(a)
        }
    });
    let worn = of_class.len() - usable.len();
    (usable.first().map(|s| (*s).clone()), worn)
}

fn cell_arg(a: &Json) -> Option<[i32; 3]> {
    Some([
        a.get("x").int()? as i32,
        a.get("y").int()? as i32,
        a.get("z").int()? as i32,
    ])
}
/// `openAt(ctx, station(ctx, CONTAINERS, {x, y, z}, 'container'), openBox)`
async fn open_box(cx: &mut Ctx, a: &Json) -> R<()> {
    let (cell, name) = station(cx, is_container, cell_arg(a), "container")?;
    open_at(cx, cell, &name).await
}
/// `bot.clickWindow(slot, 0, 1)` awaited by `ctx.during(.., 60)`: the click's error as gui.js reports it.
async fn shift_click(cx: &mut Ctx, slot: usize) -> R<()> {
    let r = cx.bot().click(slot as i16, 0, 1);
    let r: R<()> = r.map(|_| ()).map_err(|e| {
        err(
            Reason::NotConfirmed,
            j::o(vec![("error", j::s(&inv_message(&e)))]),
        )
    });
    let mut once = Some(r);
    cx.during(move |_| once.take(), 60.0, Reason::NotConfirmed)
        .await
}
fn container_stacks(cx: &Ctx) -> Vec<ToolStack> {
    let b = cx.bot();
    b.inv.current.as_ref().map_or(Vec::new(), |w| {
        w.container_items()
            .iter()
            .map(|(s, i)| ToolStack::of(&b, *s, i))
            .collect()
    })
}
/// `try { .. } finally { bot.closeWindow(win) }`
fn close(cx: &Ctx) {
    let mut b = cx.bot();
    if b.inv.current.is_some() {
        close_window(&mut b);
    }
}

/// take_usable {class, x, y, z}: one usable tool of the class out of the container (moves.js `takeUsable`).
pub async fn take_usable(cx: &mut Ctx, a: &Json) -> R<Json> {
    let cls = a.get("class").str().unwrap_or("").to_string();
    if !["pickaxe", "axe", "shovel", "sword", "hoe"].contains(&cls.as_str()) {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![(
                "why",
                j::s("class: pickaxe, axe, shovel, sword or hoe"),
            )]),
        );
    }
    open_box(cx, a).await?;
    let r = take_usable_in(cx, &cls).await;
    close(cx);
    r
}
async fn take_usable_in(cx: &mut Ctx, cls: &str) -> R<Json> {
    let (pick, worn) = pick_usable(&container_stacks(cx), cls);
    let Some(pick) = pick else {
        return fail(
            Reason::MissingItem,
            j::o(vec![
                ("item", j::s(cls)),
                ("where", j::s("container")),
                ("why", j::s(&format!("no usable {cls} in the container"))),
                ("worn", j::i(worn as i64)),
            ]),
        );
    };
    let before = in_player(&cx.bot(), pick.id);
    let left = pick.uses_left().map_or(Json::Null, j::n);
    cx.phase(
        "take_usable",
        vec![
            ("item", j::s(&pick.name)),
            ("left", left.clone()),
            ("slot", j::i(pick.slot as i64)),
        ],
    );
    shift_click(cx, pick.slot).await?;
    let id = pick.id;
    cx.until_f(
        move |cx| in_player(&cx.bot(), id) > before,
        20.0,
        Reason::NotConfirmed,
        Frame::default(),
    )
    .await?;
    Ok(j::o(vec![
        ("item", j::s(&pick.name)),
        ("left", left),
        ("skippedWorn", j::i(worn as i64)),
    ]))
}

/// `/^[a-z0-9_]+(:[a-z0-9_]+)?$/`
fn item_re(s: &str) -> bool {
    let w = |t: &str| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    match s.split_once(':') {
        Some((a, b)) => w(a) && w(b),
        None => w(s),
    }
}
/// The `items: [{item, count}]` check of deposit_many / take_many.
fn item_list(a: &Json) -> R<Vec<(String, i64)>> {
    let v = a.get("items");
    let list = v.items();
    if !matches!(v, Json::Arr(_)) || list.is_empty() || list.len() > 60 {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![("why", j::s("items: 1 to 60 of {item, count}"))]),
        );
    }
    let mut out = Vec::new();
    for o in list {
        let it = o.get("item").str().unwrap_or("");
        let n = o.get("count").int();
        if !matches!(o, Json::Obj(_)) || !item_re(it) || !n.is_some_and(|n| (1..=2304).contains(&n))
        {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![(
                    "why",
                    j::s("each item: {item: name, count: 1..2304}"),
                )]),
            );
        }
        out.push((it.to_string(), n.unwrap_or(1)));
    }
    Ok(out)
}
fn item_id(cx: &Ctx, name: &str) -> Option<(i32, i64)> {
    let b = cx.bot();
    let id = b.kit.reg.item_by_name(name)?;
    Some((id.id as i32, i64::from(id.stack_size)))
}
/// moves.js `roomFor(win, it)`: an empty container slot, or a stack of the item that is not full.
fn room_for(cx: &Ctx, id: i32, max: i64) -> bool {
    let b = cx.bot();
    b.inv.current.as_ref().is_some_and(|w| {
        w.slots[..w.inventory_start.min(w.slots.len())]
            .iter()
            .any(|s| match s {
                None => true,
                Some(s) => s.id == id && i64::from(s.count) < max,
            })
    })
}
fn helper(r: Result<(), crate::client::inv::InvError>) -> R<()> {
    r.map_err(|e| {
        err(
            Reason::NotConfirmed,
            j::o(vec![("error", j::s(&inv_message(&e)))]),
        )
    })
}

/// deposit_many {items: [{item, count}], x, y, z}: several kinds into the container through one open window (moves.js `depositMany`).
pub async fn deposit_many(cx: &mut Ctx, a: &Json) -> R<Json> {
    let items = item_list(a)?;
    open_box(cx, a).await?;
    let r = deposit_many_in(cx, &items).await;
    close(cx);
    r
}
async fn deposit_many_in(cx: &mut Ctx, items: &[(String, i64)]) -> R<Json> {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (name, want) in items {
        let Some((id, max)) = item_id(cx, name) else {
            failed.push(j::o(vec![
                ("item", j::s(name)),
                ("reason", j::s("invalid_args")),
            ]));
            continue;
        };
        let have = in_player(&cx.bot(), id);
        let n = (*want).min(have);
        if n < 1 {
            failed.push(j::o(vec![
                ("item", j::s(name)),
                ("reason", j::s("missing_item")),
            ]));
            continue;
        }
        let c0 = in_container(&cx.bot(), id);
        if !room_for(cx, id, max) {
            failed.push(j::o(vec![
                ("item", j::s(name)),
                ("reason", j::s("container_full")),
            ]));
            continue;
        }
        cx.phase("deposit", vec![("item", j::s(name)), ("count", j::i(n))]);
        let r: R<()> = async {
            let op = {
                let mut b = cx.bot();
                b.inv_op(|inv, out| inv.deposit(id, Some(n), out))
            };
            let mut once = Some(helper(op));
            cx.during(move |_| once.take(), 60.0, Reason::NotConfirmed)
                .await?;
            cx.until_f(
                move |cx| in_container(&cx.bot(), id) >= c0 + n,
                20.0,
                Reason::NotConfirmed,
                Frame::default(),
            )
            .await?;
            Ok(())
        }
        .await;
        match r {
            Ok(()) => done.push(j::o(vec![("item", j::s(name)), ("moved", j::i(n))])),
            Err(e) => {
                // (`/destination full/` never matches a SkillError's message: only the second test decides)
                let full = e.reason == Reason::NotConfirmed
                    && in_container(&cx.bot(), id) < c0 + n
                    && !room_for(cx, id, max);
                let part = in_container(&cx.bot(), id) - c0;
                if part > 0 {
                    done.push(j::o(vec![
                        ("item", j::s(name)),
                        ("moved", j::i(part)),
                        ("partial", j::b(true)),
                    ]));
                }
                let mut f = vec![
                    ("item", j::s(name)),
                    (
                        "reason",
                        j::s(if full {
                            "container_full"
                        } else {
                            e.reason.as_str()
                        }),
                    ),
                ];
                if part > 0 {
                    f.push(("moved", j::i(part)));
                }
                failed.push(j::o(f));
                if !full
                    && matches!(
                        e.reason,
                        Reason::Died | Reason::Disconnected | Reason::Cancelled
                    )
                {
                    return Err(e);
                }
            }
        }
    }
    Ok(j::o(vec![("done", j::a(done)), ("failed", j::a(failed))]))
}

/// take_many {items: [{item, count}], x, y, z}: several kinds out of the container through one open window (moves.js `takeMany`).
pub async fn take_many(cx: &mut Ctx, a: &Json) -> R<Json> {
    let items = item_list(a)?;
    open_box(cx, a).await?;
    let r = take_many_in(cx, &items).await;
    close(cx);
    r
}
fn container_nonempty(cx: &mut Ctx) -> bool {
    cx.bot()
        .inv
        .current
        .as_ref()
        .is_some_and(|w| !w.container_items().is_empty())
}
async fn take_many_in(cx: &mut Ctx, items: &[(String, i64)]) -> R<Json> {
    let _ = cx
        .until_f(
            container_nonempty,
            20.0,
            Reason::NotConfirmed,
            Frame::default(),
        )
        .await;
    let (mut got, mut missing) = (Vec::new(), Vec::new());
    let mut missing_names: Vec<String> = Vec::new();
    for (name, want) in items {
        let Some((id, _)) = item_id(cx, name) else {
            missing.push(j::o(vec![
                ("item", j::s(name)),
                ("want", j::i(*want)),
                ("why", j::s("unknown item")),
            ]));
            missing_names.push(name.clone());
            continue;
        };
        let there = in_container(&cx.bot(), id);
        let n = (*want).min(there);
        if n < 1 {
            missing.push(j::o(vec![("item", j::s(name)), ("want", j::i(*want))]));
            missing_names.push(name.clone());
            continue;
        }
        let before = in_player(&cx.bot(), id);
        cx.phase("take_many", vec![("item", j::s(name)), ("count", j::i(n))]);
        let r: R<()> = async {
            let op = {
                let mut b = cx.bot();
                b.inv_op(|inv, out| inv.withdraw(id, Some(n), out))
            };
            let mut once = Some(helper(op));
            cx.during(move |_| once.take(), 60.0, Reason::NotConfirmed)
                .await?;
            cx.until_f(
                move |cx| in_player(&cx.bot(), id) > before,
                20.0,
                Reason::NotConfirmed,
                Frame::default(),
            )
            .await?;
            Ok(())
        }
        .await;
        if let Err(e) = r {
            // every runner error is a SkillError: the pack counts as full and the run stops
            let _ = e;
            missing.push(j::o(vec![
                ("item", j::s(name)),
                ("want", j::i(*want)),
                ("why", j::s("pack full")),
            ]));
            missing_names.push(name.clone());
            break;
        }
        let moved = in_player(&cx.bot(), id) - before;
        got.push(j::o(vec![("item", j::s(name)), ("moved", j::i(moved))]));
        if moved < *want {
            missing.push(j::o(vec![
                ("item", j::s(name)),
                ("want", j::i(*want - moved)),
            ]));
            missing_names.push(name.clone());
        }
    }
    let shulkers = if missing_names.is_empty() {
        Vec::new()
    } else {
        shulkers_holding(cx, &missing_names)
    };
    let mut out = vec![("got", j::a(got)), ("missing", j::a(missing))];
    if !shulkers.is_empty() {
        out.push((
            "shulkers",
            j::a(shulkers.iter().map(Shulker::to_json).collect()),
        ));
    }
    Ok(j::o(out))
}

/// A shulker box in the open container that holds wanted items (moves.js `shulkersHolding`).
#[derive(Clone, Debug)]
pub struct Shulker {
    pub slot: usize,
    pub name: String,
    pub has: Vec<(String, i64)>,
}
impl Shulker {
    fn to_json(&self) -> Json {
        j::o(vec![
            ("slot", j::i(self.slot as i64)),
            ("name", j::s(&self.name)),
            (
                "has",
                Json::Obj(
                    self.has
                        .iter()
                        .map(|(k, v)| (k.clone(), j::i(*v)))
                        .collect(),
                ),
            ),
        ])
    }
}
/// `/(^|_)shulker_box$/`
pub fn is_shulker(n: &str) -> bool {
    n == "shulker_box" || n.ends_with("_shulker_box")
}
/// moves.js `shulkerHolds(bot, it)`: what a shulker box stack holds (its `container` component), item name -> count in first-seen order.
pub fn shulker_holds(bot: &crate::bot::Bot, it: &Item) -> Vec<(String, i64)> {
    use crate::proto::v767::types::SlotComponentData as D;
    let mut out: Vec<(String, i64)> = Vec::new();
    // the `container` component (type 52; the codec names its shape after bundle_contents): its slots, an empty one skipped
    let slots: Vec<(i32, i64)> = it
        .wire
        .components
        .iter()
        .find(|c| c.type_.0 == 52)
        .map(|c| match &c.data {
            D::BundleContents(b) => b
                .contents
                .iter()
                .filter_map(|s| {
                    s.anon1.as_ref().map(|a| {
                        (
                            a.item_id,
                            if s.item_count == 0 {
                                1
                            } else {
                                i64::from(s.item_count)
                            },
                        )
                    })
                })
                .collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default();
    for (id, n) in slots {
        if let Some(r) = u32::try_from(id).ok().and_then(|i| bot.kit.reg.item(i)) {
            match out.iter_mut().find(|e| e.0 == r.name) {
                Some(e) => e.1 += n,
                None => out.push((r.name.clone(), n)),
            }
        }
    }
    out
}
fn shulkers_holding(cx: &Ctx, want: &[String]) -> Vec<Shulker> {
    let b = cx.bot();
    let Some(w) = b.inv.current.as_ref() else {
        return Vec::new();
    };
    let mut out: Vec<Shulker> = Vec::new();
    for (slot, it) in w.container_items() {
        if !is_shulker(&it.name) {
            continue;
        }
        let has = shulker_holds(&b, it);
        if want
            .iter()
            .any(|n| has.iter().any(|(k, c)| k == n && *c != 0))
        {
            out.push(Shulker {
                slot,
                name: it.name.to_string(),
                has,
            });
        }
    }
    let score = |o: &Shulker| -> i64 {
        want.iter()
            .map(|k| o.has.iter().find(|e| &e.0 == k).map_or(0, |e| e.1))
            .sum()
    };
    out.sort_by_key(|o| std::cmp::Reverse(score(o)));
    out
}

/// take_shulker {items: [name], x, y, z}: lift one shulker box that holds any of `items` out of the container (moves.js `takeShulker`).
pub async fn take_shulker(cx: &mut Ctx, a: &Json) -> R<Json> {
    let v = a.get("items");
    let list = v.items();
    if !matches!(v, Json::Arr(_))
        || list.is_empty()
        || list.len() > 60
        || list.iter().any(|n| !n.str().is_some_and(item_re))
    {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![("why", j::s("items: 1 to 60 item names"))]),
        );
    }
    let want: Vec<String> = list
        .iter()
        .filter_map(|n| n.str().map(str::to_string))
        .collect();
    open_box(cx, a).await?;
    let r = take_shulker_in(cx, &want).await;
    close(cx);
    r
}
async fn take_shulker_in(cx: &mut Ctx, want: &[String]) -> R<Json> {
    let _ = cx
        .until_f(
            container_nonempty,
            20.0,
            Reason::NotConfirmed,
            Frame::default(),
        )
        .await;
    let best = shulkers_holding(cx, want).into_iter().next();
    let Some(best) = best else {
        return Ok(j::o(vec![("took", Json::Null)]));
    };
    let id = {
        let b = cx.bot();
        b.inv
            .current
            .as_ref()
            .and_then(|w| {
                w.slots
                    .get(best.slot)
                    .and_then(|s| s.as_ref())
                    .map(|i| i.id)
            })
            .unwrap_or(-1)
    };
    let before = in_player(&cx.bot(), id);
    let has = best.to_json().get("has").clone();
    cx.phase(
        "take_shulker",
        vec![("box", j::s(&best.name)), ("has", has.clone())],
    );
    shift_click(cx, best.slot).await?;
    cx.until_f(
        move |cx| in_player(&cx.bot(), id) > before,
        20.0,
        Reason::NotConfirmed,
        Frame::default(),
    )
    .await?;
    Ok(j::o(vec![("took", j::s(&best.name)), ("has", has)]))
}

/// stash_worn {item, damage, x, y, z}: one exact stack (that much wear) into the container (moves.js `stashWorn`).
pub async fn stash_worn(cx: &mut Ctx, a: &Json) -> R<Json> {
    let (Some(item), Some(damage)) = (
        a.get("item").str().map(str::to_string),
        a.get("damage").int(),
    ) else {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![("why", j::s("item and damage"))]),
        );
    };
    open_box(cx, a).await?;
    let r = stash_worn_in(cx, &item, damage).await;
    close(cx);
    r
}
async fn stash_worn_in(cx: &mut Ctx, item: &str, damage: i64) -> R<Json> {
    let found = {
        let b = cx.bot();
        b.inv.current.as_ref().and_then(|w| {
            w.items()
                .iter()
                .find(|(_, i)| &*i.name == item && crate::skills::options::damage_of(i) == damage)
                .map(|(s, i)| (*s, i.id))
        })
    };
    let Some((slot, id)) = found else {
        return fail(
            Reason::MissingItem,
            j::o(vec![
                ("item", j::s(item)),
                (
                    "why",
                    j::s(&format!("no {item} with {damage} wear in the pack")),
                ),
            ]),
        );
    };
    let in_box = move |cx: &Ctx| in_container(&cx.bot(), id);
    let before = in_box(cx);
    cx.phase(
        "stash_worn",
        vec![("item", j::s(item)), ("damage", j::i(damage))],
    );
    shift_click(cx, slot).await?;
    cx.until_f(
        move |cx| in_box(cx) > before,
        20.0,
        Reason::NotConfirmed,
        Frame::default(),
    )
    .await?;
    Ok(j::o(vec![("item", j::s(item)), ("damage", j::i(damage))]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, max: Option<u32>, damage: i64) -> ToolStack {
        ToolStack {
            slot: 0,
            name: name.into(),
            id: 0,
            max_durability: max,
            damage,
        }
    }

    #[test]
    fn descend_steps() {
        let mut k = |_: i32, y: i32, _: i32| {
            if y == 63 {
                K::Solid
            } else if y == 62 {
                K::Air
            } else {
                K::Solid
            }
        };
        assert_eq!(descend_step(&mut k, [0, 64, 0]), DescendStep::PlaceBreak);
        let mut k2 = |_: i32, y: i32, _: i32| if y == 62 { K::Water } else { K::Solid };
        assert_eq!(
            descend_step(&mut k2, [0, 64, 0]),
            DescendStep::Stop("water below".into())
        );
        let mut k3 = |_: i32, _: i32, _: i32| K::Air;
        assert_eq!(
            descend_step(&mut k3, [0, 64, 0]),
            DescendStep::Stop("nothing solid under the feet".into())
        );
    }

    #[test]
    fn usable_tools_best_tier_then_most_uses() {
        let items = vec![
            st("iron_pickaxe", Some(250), 10),
            st("diamond_pickaxe", Some(1561), 1559),
            st("stone_pickaxe", Some(131), 0),
            st("iron_pickaxe", Some(250), 0),
            st("iron_axe", Some(250), 0),
        ];
        let (p, worn) = pick_usable(&items, "pickaxe");
        assert_eq!(worn, 1);
        let p = p.expect("a pick");
        assert_eq!((p.name.as_str(), p.damage), ("iron_pickaxe", 0));
        assert!(worn_out(&st("diamond_pickaxe", Some(1561), 1500)));
        assert!(!worn_out(&st("diamond_pickaxe", Some(1561), 1400)));
    }

    #[test]
    fn budgets() {
        let a = Json::parse(r#"{"levels":3}"#).unwrap_or(Json::Null);
        assert_eq!(ticks("pillar", &a), Some(980));
        assert_eq!(ticks("descend", &a), Some(800));
        let b =
            Json::parse(r#"{"y":5,"cells":[{"x":1,"z":2},{"x":2,"z":2}]}"#).unwrap_or(Json::Null);
        assert_eq!(ticks("bridge", &b), Some(440));
        assert_eq!(ticks("sneak_walk", &b), Some(200));
        assert_eq!(ticks("nope", &b), None);
        assert_eq!(move_of_fn("takeMany"), Some("take_many"));
    }
}
