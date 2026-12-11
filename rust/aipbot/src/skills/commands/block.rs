//! src/skills/commands/block.js: move_to, look_at, mine, place (+ blind, + recipe, jump-place), pour, activate, tunnel. Each walks
//! (motion), aims the crosshair and presses attack or use; success is the block change the server sends back.

use super::entity::collect_drops;
use super::item::{count, hold_or_fail, resolve_item_name, Pick};
use crate::act::inputs::{Cell, Frame};
use crate::bot::Bot;
use crate::data::PropValue;
use crate::proto::json::Json;
use crate::skills::geometry::{aim_points, look_angles, raycast, view_dir, FACES, V3};
use crate::skills::motion::{
    aim_at_block, approach_block, approach_until, cell_goal, centre, clear_of_entities, feet_cell,
    follow, hdist, yaw_to, FnGoal, Goal, ReachGoal, AIM_REACH,
};
use crate::skills::options::{container_top, dim_of, Temp};
use crate::skills::runner::{err, fail, j, r2, Ctx, Reason, R};
use crate::skills::world::{
    is_interactive, kind_name, passable, standable, state_name, swimmable, Wv, K,
};
use aipcore::jsmath::hypot;
use std::sync::Arc;

pub const LOOK_RANGE: f64 = 64.0;
/// the server refuses digs beyond 6 blocks from the eye; stay well inside
pub const BLIND_REACH: f64 = 5.0;

/// block.js REPLACEABLE
pub fn replaceable(n: &str) -> bool {
    matches!(
        n,
        "air"
            | "cave_air"
            | "void_air"
            | "grass"
            | "tall_grass"
            | "fern"
            | "large_fern"
            | "dead_bush"
            | "snow"
            | "seagrass"
            | "tall_seagrass"
            | "bubble_column"
            | "vine"
            | "glow_lichen"
    )
}
fn fluid(n: &str) -> bool {
    n == "water" || n == "lava"
}
fn airish(n: &str) -> bool {
    matches!(n, "air" | "cave_air" | "void_air")
}

/// What `bot.blockAt(cell)` gives the commands: the state, its name, whether it is diggable.
#[derive(Clone, Debug)]
pub struct Blk {
    pub state: u32,
    pub name: String,
    pub diggable: bool,
}

pub fn block_at(w: &mut Wv, c: [i32; 3]) -> Option<Blk> {
    let s = w.sid(c[0], c[1], c[2])?;
    let def = w.reg.block_of_state(s);
    Some(Blk {
        state: s,
        name: state_name(w.reg, s).to_string(),
        diggable: def.is_some_and(|d| d.diggable),
    })
}

fn props_json(bot: &Bot, s: u32) -> Json {
    match bot.kit.reg.state_properties(s) {
        None => j::o(vec![]),
        Some(ps) => j::o(
            ps.into_iter()
                .map(|(k, v)| {
                    (
                        k,
                        match v {
                            PropValue::Bool(b) => j::b(b),
                            // prismarine-block gives every other property as its string ("delay": "1")
                            PropValue::Str(s) => j::s(s),
                        },
                    )
                })
                .collect(),
        ),
    }
}

/// `b.getProperties().waterlogged === 'true'` (prismarine gives booleans as strings in getProperties? it gives booleans: String() of either is the same).
fn waterlogged(bot: &Bot, s: u32) -> Option<bool> {
    match bot.kit.reg.state_property(s, "waterlogged") {
        Some(PropValue::Bool(b)) => Some(b),
        Some(PropValue::Str(v)) => Some(v == "true"),
        None => None,
    }
}

/// block.js `bestTool`: the tool in the inventory that breaks the block fastest among those that harvest it ((None, ms) = bare hand);
/// None when nothing harvests it. With `retireWorn` a nearly broken stack is no candidate unless `ignore_wear`.
pub fn best_tool(
    bot: &Bot,
    rules: &crate::skills::options::Rules,
    state: u32,
    ignore_wear: bool,
) -> Option<(Option<String>, f64)> {
    let reg = &bot.kit.reg;
    let def = reg.block_of_state(state)?;
    let mut names: Vec<Option<String>> = vec![None];
    for (_, i) in bot.inv.inventory.items() {
        if !ignore_wear && super::item::worn(bot, rules, i) {
            continue;
        }
        let n = Some(i.name.to_string());
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let effects: Vec<(u32, i32)> = bot
        .session
        .state
        .me()
        .map(|m| {
            m.effects()
                .iter()
                .filter_map(|e| u32::try_from(e.id).ok().map(|id| (id, e.amplifier)))
                .collect()
        })
        .unwrap_or_default();
    let mut best: Option<(Option<String>, f64)> = None;
    for name in names {
        let id = name.as_deref().and_then(|n| reg.item_id(n));
        if let Some(ht) = &def.harvest_tools {
            if !id.is_some_and(|i| ht.contains(&i)) {
                continue;
            }
        }
        let q = crate::data::dig::DigQuery {
            held: id,
            creative: false,
            in_water: false,
            not_on_ground: false,
            enchantments: &[],
            effects: &effects,
        };
        let ms = crate::data::dig::dig_time(reg, def, &q);
        if best.as_ref().is_none_or(|b| ms < b.1) {
            best = Some((name, ms));
        }
    }
    best
}

/// block.js `dropOf`: the item the block drops (its first listed drop), or None.
pub fn drop_of(bot: &Bot, state: u32) -> Option<String> {
    let reg = &bot.kit.reg;
    let d = *reg.block_of_state(state)?.drops.first()?;
    reg.item(d).map(|i| i.name.clone())
}

/// block.js HAND_OK
fn hand_ok(n: &str) -> bool {
    n == "cobweb"
}

/// block.js `faceToward`: the face of the block at `c` that looks toward `eye`.
pub fn face_toward(eye: V3, c: [i32; 3]) -> i32 {
    let d = [
        eye[0] - (f64::from(c[0]) + 0.5),
        eye[1] - (f64::from(c[1]) + 0.5),
        eye[2] - (f64::from(c[2]) + 0.5),
    ];
    let a = d.map(f64::abs);
    let m = aipcore::jsmath::max(aipcore::jsmath::max(a[0], a[1]), a[2]);
    let k = a.iter().position(|&v| v == m).unwrap_or(0);
    match k {
        1 => {
            if d[1] < 0.0 {
                0
            } else {
                1
            }
        }
        2 => {
            if d[2] < 0.0 {
                2
            } else {
                3
            }
        }
        _ => {
            if d[0] < 0.0 {
                4
            } else {
                5
            }
        }
    }
}

/// block.js `refusal`: why `mine` refuses the block `name` at `cell` for this bot (Some(None): a fixture, no reason text), or None.
pub fn refusal(
    bot: &Bot,
    rules: &crate::skills::options::Rules,
    cell: [i32; 3],
    name: &str,
) -> Option<Option<&'static str>> {
    if !rules.is_own(cell) && rules.site.fixture(name, cell) {
        return Some(None);
    }
    if let Some(mb) = rules.mine_box {
        let [x, y, z] = cell;
        let inside = x >= mb.x0 - 2
            && x <= mb.x1 + 2
            && z >= mb.z0 - 2
            && z <= mb.z1 + 2
            && y <= mb.top + 3
            && y >= mb.bottom - 3;
        if !inside {
            let dim = dim_of(bot.session.state.game.dimension.as_deref());
            let t = if rules.temps {
                rules.site.temp(&dim, cell)
            } else {
                None
            };
            if !t.is_some_and(|t| t.by == bot.session.state.username) {
                return Some(Some("outside the work area"));
            }
        }
    }
    None
}

/// B2 (unit b2mbfall): the bot stands on `cell` (or on gravity blocks stacked on it) and is held now, but with them gone it would drop more
/// than 3 blocks (fall damage): real-mnb-t6 mined the block it had just bridged onto over a 34-block cave, mine_b-s007 the pillar block the
/// router had walked it onto over a 5-block drop. Decidable from the state alone, so the instruction refuses it.
pub fn footing_over_drop(bot: &Bot, cell: [i32; 3]) -> bool {
    let p = bot.act.body.entity.pos;
    let feet = (p[1] + 1e-3).floor() as i32;
    if cell[1] >= feet || cell[1] < feet - 5 {
        return false;
    }
    let Some(world) = bot.session.world() else {
        return false;
    };
    let reg = &bot.kit.reg;
    let mut real = bot.act.overlay.over(world.snapshot_for(bot.session.bot));
    let cells = crate::work::jobs::pit_live::falling_column(reg, &mut real, cell, feet - 1);
    if cells.last().map_or(cell[1], |q| q[1]) != feet - 1 {
        return false;
    }
    if !crate::act::fallguard::held(reg, &mut real, p[0], p[1], p[2], 3.0) {
        return false;
    }
    let mut gone = crate::work::jobs::pit_live::Without {
        w: bot.act.overlay.over(world.snapshot_for(bot.session.bot)),
        cells,
    };
    !crate::act::fallguard::held(reg, &mut gone, p[0], p[1], p[2], 3.0)
}

/// block.js `standerOn`: another player whose feet stand on the top of `cell`.
pub fn stander_on(bot: &Bot, c: [i32; 3]) -> Option<String> {
    let st = &bot.session.state;
    let (x, y, z) = (f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
    for e in st.entities() {
        if Some(e.id) == st.me || e.ty != Some(crate::client::state::Ty::Player) {
            continue;
        }
        let p = e.position;
        if p[0] + 0.3 > x
            && p[0] - 0.3 < x + 1.0
            && p[2] + 0.3 > z
            && p[2] - 0.3 < z + 1.0
            && (p[1] - (y + 1.0)).abs() < 0.25
        {
            return Some(e.username.clone().unwrap_or_else(|| "player".into()));
        }
    }
    None
}

/// `bot.digTime(block)` of a state (the native dig time of the bot's held item and effects), ms.
pub fn dig_time_of(bot: &mut Bot, state: u32) -> f64 {
    bot.with_ctx(|body, ctx| crate::act::inputs::dig_time(body, ctx, state))
        .unwrap_or(f64::INFINITY)
}

fn cell_of(a: &Json) -> [i32; 3] {
    [
        a.get("x").int().unwrap_or(0) as i32,
        a.get("y").int().unwrap_or(0) as i32,
        a.get("z").int().unwrap_or(0) as i32,
    ]
}

/// move_to {x, y, z}
pub async fn move_to(cx: &mut Ctx, a: &Json) -> R<Json> {
    let t = cell_of(a);
    let (b, st, sw) = cx.world(|w| {
        (
            block_at(w, t),
            standable(w, t[0], t[1], t[2]),
            swimmable(w, t[0], t[1], t[2]),
        )
    });
    if b.is_none() {
        return fail(
            Reason::Unreachable,
            j::o(vec![
                ("why", j::s("target chunk not loaded")),
                ("target", j::cell(t)),
            ]),
        );
    }
    if !st && !sw {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s("a player cannot stand there")),
                ("target", j::cell(t)),
            ]),
        );
    }
    let mut g = cell_goal(t, &format!("cell {},{},{}", t[0], t[1], t[2]), !st);
    let end = follow(cx, &mut g).await?;
    let p = cx.me().pos;
    Ok(j::o(vec![
        ("cell", end.map_or(Json::Null, j::cell)),
        ("pos", j::a(p.iter().map(|v| j::n(r2(*v))).collect())),
    ]))
}

/// look_at {x, y, z} | {entity}
pub async fn look_at(cx: &mut Ctx, a: &Json) -> R<Json> {
    if let Some(id) = a.get("entity").int() {
        let ent = {
            let b = cx.bot();
            let st = &b.session.state;
            st.entity(id as i32)
                .filter(|e| Some(e.id) != st.me)
                .map(|e| (e.position, e.height, e.name(&b.kit.reg).map(str::to_string)))
        };
        let Some((p, h, name)) = ent else {
            return fail(Reason::InvalidTarget, j::o(vec![("entity", j::i(id))]));
        };
        let h = if h != 0.0 { h } else { 1.0 };
        let (yaw, pitch) = look_angles(cx.me().eye, [p[0], p[1] + h / 2.0, p[2]]);
        cx.tick(crate::skills::runner::look(yaw, pitch)).await?;
        return Ok(j::o(vec![
            ("entity", j::i(id)),
            ("name", name.as_deref().map_or(Json::Null, j::s)),
        ]));
    }
    let cell = cell_of(a);
    let (loaded, shapes) = cx.world(|w| {
        (
            w.sid(cell[0], cell[1], cell[2]).is_some(),
            w.shapes_at(cell[0], cell[1], cell[2]).len(),
        )
    });
    if !loaded {
        return fail(
            Reason::Unreachable,
            j::o(vec![("why", j::s("target chunk not loaded"))]),
        );
    }
    if shapes == 0 {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s("nothing to look at in that cell")),
                ("target", j::cell(cell)),
            ]),
        );
    }
    let eye = cx.me().eye;
    let pts = cx.world(|w| aim_points(eye, cell, w, LOOK_RANGE, None, 5));
    for p in &pts {
        let (yaw, pitch) = look_angles(cx.me().eye, p.point);
        cx.tick(crate::skills::runner::look(yaw, pitch)).await?;
        let me = cx.me();
        let hit = cx.world(|w| {
            raycast(
                me.eye,
                view_dir(me.yaw, me.pitch),
                LOOK_RANGE,
                &mut |x, y, z| w.shapes_at(x, y, z),
            )
        });
        if let Some(h) = hit {
            if h.cell == cell {
                return Ok(j::o(vec![
                    ("face", j::i(h.face.into())),
                    ("dist", j::n(r2(h.t))),
                ]));
            }
        }
    }
    fail(
        Reason::NotVisible,
        j::o(vec![
            ("target", j::cell(cell)),
            ("tried", j::i(pts.len() as i64)),
        ]),
    )
}

/// mine {x, y, z, collect?, blind?} (`hand`: work layer only, not in the schema)
pub async fn mine(cx: &mut Ctx, a: &Json) -> R<Json> {
    let cell = cell_of(a);
    let [x, y, z] = cell;
    let collect = a.get("collect").bool().unwrap_or(true);
    let blind = a.get("blind").bool().unwrap_or(false);
    let hand = a.get("hand").bool().unwrap_or(false);
    if crate::bot::fall_trace() {
        let p = cx.me().pos;
        if (p[1] - f64::from(y + 1)).abs() < 0.6
            && p[0] + 0.3 > f64::from(x)
            && p[0] - 0.3 < f64::from(x + 1)
            && p[2] + 0.3 > f64::from(z)
            && p[2] - 0.3 < f64::from(z + 1)
        {
            eprintln!(
                "[fall-trace] mine under the feet {cell:?} {a} from {}",
                std::backtrace::Backtrace::force_capture()
                    .to_string()
                    .lines()
                    .filter(|l| l.contains("aipbot::"))
                    .take(14)
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join(" < ")
            );
        }
    }
    let (b0, kind) = cx.world(|w| (block_at(w, cell), w.kind_at(x, y, z)));
    let Some(b0) = b0 else {
        return fail(
            Reason::Unreachable,
            j::o(vec![("why", j::s("target chunk not loaded"))]),
        );
    };
    if airish(&b0.name) || !b0.diggable || kind == K::Liquid || kind == K::Water {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![("block", j::s(&b0.name)), ("target", j::cell(cell))]),
        );
    }
    let (no, on) = {
        let b = cx.bot();
        (refusal(&b, &cx.rules, cell, &b0.name), stander_on(&b, cell))
    };
    if let Some(why) = no {
        let mut d = vec![("block", j::s(&b0.name)), ("target", j::cell(cell))];
        if let Some(w) = why {
            d.push(("why", j::s(w)));
        }
        return fail(Reason::Protected, j::o(d));
    }
    if footing_over_drop(&cx.bot(), cell) {
        return fail(
            Reason::Unreachable,
            j::o(vec![
                ("why", j::s("the cell holds the bot up over a drop")),
                ("block", j::s(&b0.name)),
                ("target", j::cell(cell)),
            ]),
        );
    }
    if let Some(p) = on {
        return fail(
            Reason::PreconditionFailed,
            j::o(vec![
                (
                    "unmet",
                    j::a(vec![j::o(vec![
                        ("need", j::s("no_player_on_it")),
                        ("player", j::s(&p)),
                        ("cell", j::cell(cell)),
                    ])]),
                ),
                ("block", j::s(&b0.name)),
                ("target", j::cell(cell)),
            ]),
        );
    }
    let (tool, any) = {
        let b = cx.bot();
        let t = best_tool(&b, &cx.rules, b0.state, false).or_else(|| {
            if hand || hand_ok(&b0.name) {
                Some(best_tool(&b, &cx.rules, b0.state, true).unwrap_or((None, 0.0)))
            } else {
                None
            }
        });
        let any = if cx.rules.opts.retire_worn {
            best_tool(&b, &cx.rules, b0.state, true)
        } else {
            None
        };
        (t, any)
    };
    let Some((tool, _)) = tool else {
        let mut d = vec![("block", j::s(&b0.name))];
        if let Some((Some(n), _)) = any {
            d.push(("worn", j::s(&n)));
        }
        return fail(Reason::MissingTool, j::o(d));
    };
    let drop = drop_of(&cx.bot(), b0.state);
    let before = drop.as_deref().map_or(0, |d| count(&cx.bot(), d));
    let b0name = b0.name.clone();
    let gone = move |cx: &Ctx| cx.world(|w| block_at(w, cell).is_some_and(|b| b.name != b0name));
    let ticks_now = |cx: &Ctx| (dig_time_of(&mut cx.bot(), b0.state) / 50.0).ceil();
    let tool_json = tool.as_deref().map_or(Json::Null, j::s);
    if blind {
        let eye = cx.me().eye;
        let d = hypot([
            eye[0] - (f64::from(x) + 0.5),
            eye[1] - (f64::from(y) + 0.5),
            eye[2] - (f64::from(z) + 0.5),
        ]);
        if d > BLIND_REACH {
            return fail(
                Reason::NotVisible,
                j::o(vec![
                    ("target", j::cell(cell)),
                    ("why", j::s("too far to dig without a line of sight")),
                    ("dist", j::n(r2(d))),
                ]),
            );
        }
        if let Some(t) = &tool {
            hold_or_fail(cx, t, Pick::NotWorn, "tool_held").await?;
        }
        let face = face_toward(eye, cell);
        let dig_ticks = ticks_now(cx);
        cx.phase(
            "dig_blind",
            vec![
                ("block", j::s(&b0.name)),
                ("tool", tool_json.clone()),
                ("ticks", j::n(dig_ticks)),
            ],
        );
        let deadline = cx.t as f64 + dig_ticks + 40.0;
        while !gone(cx) && (cx.t as f64) < deadline {
            cx.tick(Frame {
                attack: true,
                cell: Some(Cell {
                    x,
                    y,
                    z,
                    face: Some(face),
                    cursor: None,
                }),
                ..Frame::default()
            })
            .await?;
        }
        if !gone(cx) {
            return fail(
                Reason::NotConfirmed,
                j::o(vec![
                    ("why", j::s("blind dig did not break the block")),
                    ("block", j::s(&b0.name)),
                ]),
            );
        }
    } else {
        let not_on: Arc<dyn Fn([i32; 3]) -> bool + Send + Sync> =
            Arc::new(move |c| !(c[0] == x && c[2] == z && c[1] == y + 1));
        approach_block(cx, cell, None, Some(not_on.clone())).await?;
        if let Some(t) = &tool {
            hold_or_fail(cx, t, Pick::NotWorn, "tool_held").await?;
        }
        let dig_ticks = ticks_now(cx);
        cx.phase(
            "dig",
            vec![
                ("block", j::s(&b0.name)),
                ("tool", tool_json.clone()),
                ("ticks", j::n(dig_ticks)),
            ],
        );
        let mut attempt = 0;
        while !gone(cx) {
            if attempt >= 4 {
                return fail(
                    Reason::NotConfirmed,
                    j::o(vec![
                        ("why", j::s("block still there after 4 dig attempts")),
                        ("block", j::s(&b0.name)),
                    ]),
                );
            }
            if attempt > 0 {
                approach_block(cx, cell, None, Some(not_on.clone())).await?;
            }
            aim_at_block(cx, cell, None, Frame::default()).await?;
            let me = cx.me();
            let look = (me.yaw, me.pitch);
            let deadline = cx.t as f64 + dig_ticks + 30.0;
            while !gone(cx) && (cx.t as f64) < deadline {
                match crate::skills::motion::crosshair(cx) {
                    Some(crate::skills::motion::Cross::Block { cell: c, .. }) if c == cell => {}
                    _ => break,
                }
                cx.tick(Frame {
                    attack: true,
                    yaw: Some(look.0),
                    pitch: Some(look.1),
                    ..Frame::default()
                })
                .await?;
            }
            attempt += 1;
        }
    }
    cx.tick(Frame::default()).await?;
    cx.rules.unmark(cell);
    if cx.rules.temps {
        let dim = dim_of(cx.bot().session.state.game.dimension.as_deref());
        cx.rules.site.remove_temp(&dim, cell);
    }
    let mut missed: Option<Reason> = None;
    if let (Some(d), true) = (&drop, collect) {
        if let Err(e) = collect_drops(cx, cell, d, before).await {
            if !matches!(
                e.reason,
                Reason::NotConfirmed
                    | Reason::Unreachable
                    | Reason::Stuck
                    | Reason::PreconditionFailed
            ) {
                return Err(e);
            }
            missed = Some(e.reason);
        }
    }
    let got = drop.as_deref().map_or(0, |d| count(&cx.bot(), d) - before);
    let mut out = vec![
        ("block", j::s(&b0.name)),
        ("tool", tool_json),
        ("drop", drop.as_deref().map_or(Json::Null, j::s)),
        ("got", j::i(got)),
    ];
    if let Some(m) = missed {
        out.push(("drop_missed", j::s(m.as_str())));
    }
    Ok(j::o(out))
}

/// A support a block can be placed against (block.js `supports` entry).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    pub cell: [i32; 3],
    pub face: i32,
    pub interactive: bool,
}

/// block.js `supports`: solid neighbours with the face toward `cell` (not interactive ones first).
pub fn supports(w: &mut Wv, cell: [i32; 3]) -> Vec<Support> {
    let mut out = Vec::new();
    for (f, d) in FACES.iter().enumerate() {
        let n = [cell[0] - d[0], cell[1] - d[1], cell[2] - d[2]];
        if w.kind_at(n[0], n[1], n[2]) == K::Solid {
            let inter = w.name_at(n[0], n[1], n[2]).is_some_and(is_interactive);
            out.push(Support {
                cell: n,
                face: f as i32,
                interactive: inter,
            });
        }
    }
    out.sort_by_key(|s| s.interactive);
    out
}

/// block.js `overlaps`: the player's box at `pos` overlaps the cell.
pub fn overlaps(pos: V3, c: [i32; 3]) -> bool {
    let (x, y, z) = (f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
    pos[0] + 0.3 > x
        && pos[0] - 0.3 < x + 1.0
        && pos[2] + 0.3 > z
        && pos[2] - 0.3 < z + 1.0
        && pos[1] + 1.8 > y
        && pos[1] < y + 1.0
}

fn support_json(s: &Support) -> Json {
    j::cell(s.cell)
}

fn add_temp(cx: &Ctx, cell: [i32; 3], item: &str, temp: Option<&str>) {
    if let (Some(kind), true) = (temp, cx.rules.temps) {
        let (dim, by) = {
            let b = cx.bot();
            (
                dim_of(b.session.state.game.dimension.as_deref()),
                b.session.state.username.clone(),
            )
        };
        cx.rules.site.add_temp(Temp {
            dim,
            cell,
            item: item.to_string(),
            kind: kind.to_string(),
            by,
        });
    }
}

/// The step off the target cell when the body pokes into it (block.js `place`'s clear_cell, also placeWithRecipe's).
async fn clear_cell(cx: &mut Ctx, cell: [i32; 3]) -> R<()> {
    let pos = cx.me().pos;
    let mut mid = centre(feet_cell(pos));
    if overlaps(pos, cell) {
        cx.phase("clear_cell", vec![]);
        let f0 = feet_cell(pos);
        if f0[0] == cell[0] && f0[2] == cell[2] {
            let n = cx.world(|w| {
                [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .map(|(a, b)| [f0[0] + a, f0[1], f0[2] + b])
                    .find(|c| standable(w, c[0], c[1], c[2]))
            });
            if let Some(n) = n {
                mid = centre(n);
            }
        }
        cx.until(
            move |cx| !overlaps(cx.me().pos, cell),
            30.0,
            Reason::Stuck,
            move |cx| {
                let p = cx.me().pos;
                Frame {
                    forward: hdist(p, mid) > 0.08,
                    yaw: Some(yaw_to(p, mid)),
                    ..Frame::default()
                }
            },
        )
        .await?;
        cx.until_f(
            |cx| {
                let v = cx.me().vel;
                aipcore::jsmath::hypot2(v[0], v[2]) < 0.03
            },
            10.0,
            Reason::Stuck,
            Frame::default(),
        )
        .await?;
    }
    Ok(())
}

/// The goal of an approach to the placement faces of `refs` (place, pour).
fn faces_goal(
    refs: &[Support],
    cell: [i32; 3],
    reach: f64,
    ok2: Box<dyn Fn([i32; 3]) -> bool + Send>,
    label: &str,
) -> Goal {
    let [x, y, z] = cell;
    let goals: Vec<ReachGoal> = refs
        .iter()
        .map(|r| ReachGoal {
            cell: r.cell,
            reach,
            face: Some(r.face),
            ok: Box::new(|_| true),
        })
        .collect();
    let goals = Arc::new(std::sync::Mutex::new(goals));
    let g2 = goals.clone();
    Goal::new(
        FnGoal {
            is_goal: Box::new(move |w, c| {
                let free = !(c[0] == x && c[2] == z && (c[1] == y || c[1] + 1 == y));
                free && ok2(c) && {
                    let mut gs = goals.lock().unwrap_or_else(|e| e.into_inner());
                    gs.iter_mut()
                        .any(|g| crate::skills::planner::PlanGoal::is_goal(g, w, c))
                }
            }),
            h: Box::new(move |w, c| {
                let mut gs = g2.lock().unwrap_or_else(|e| e.into_inner());
                gs.iter_mut()
                    .map(|g| crate::skills::planner::PlanGoal::h(g, w, c))
                    .fold(f64::INFINITY, aipcore::jsmath::min)
            }),
        },
        label,
    )
}

/// place {x, y, z, item, fluid?, temp?, recipe?, block?, blind?}
pub async fn place(cx: &mut Ctx, a: &Json) -> R<Json> {
    let cell = cell_of(a);
    let [x, y, z] = cell;
    let item = a.get("item").str().unwrap_or("").to_string();
    let fluid_ok = a.get("fluid").bool().unwrap_or(false);
    let temp = a.get("temp").str().map(str::to_string);
    let recipe = if a.get("recipe").is_null() {
        None
    } else {
        Some(a.get("recipe").clone())
    };
    let block = a.get("block").str().map(str::to_string);
    let blind = a.get("blind").bool().unwrap_or(false);
    let expect = block.clone().unwrap_or_else(|| item.clone());
    if cx.bot().kit.reg.block_by_name(&expect).is_none() {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![
                ("item", j::s(&item)),
                ("block", block.as_deref().map_or(Json::Null, j::s)),
                ("why", j::s("not a placeable block item")),
            ]),
        );
    }
    let (cur, below) = cx.world(|w| {
        (
            block_at(w, cell),
            w.name_at(x, y - 1, z).map(str::to_string),
        )
    });
    let Some(cur) = cur else {
        return fail(
            Reason::Unreachable,
            j::o(vec![("why", j::s("target chunk not loaded"))]),
        );
    };
    if !replaceable(&cur.name) && !(fluid_ok && fluid(&cur.name)) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s(&format!("cell holds {}", cur.name))),
                ("target", j::cell(cell)),
            ]),
        );
    }
    if count(&cx.bot(), &item) < 1 {
        return fail(Reason::MissingItem, j::o(vec![("item", j::s(&item))]));
    }
    let covers = below.as_deref().is_some_and(container_top);
    if !fluid_ok && covers && !(recipe.is_some() && cx.rules.is_own([x, y - 1, z])) {
        return fail(
            Reason::Protected,
            j::o(vec![
                ("why", j::s("a block there would cover a container")),
                ("block", j::s(&item)),
                ("target", j::cell(cell)),
            ]),
        );
    }
    if let Some(r) = recipe {
        return place_with_recipe(cx, cell, &item, &expect, &r, temp.as_deref()).await;
    }
    let refs = cx.world(|w| supports(w, cell));
    if refs.is_empty() {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s("no solid neighbour to place against")),
                ("target", j::cell(cell)),
            ]),
        );
    }
    if blind {
        return place_blind(cx, cell, &item, &refs, temp.as_deref()).await;
    }
    let refs2 = refs.clone();
    let seen = move |cx: &mut Ctx| -> Vec<Support> {
        let eye = cx.me().eye;
        let mut out = Vec::new();
        for r in &refs2 {
            let pts = cx.world(|w| aim_points(eye, r.cell, w, AIM_REACH, Some(r.face), 5));
            if !clear_of_entities(cx, pts).is_empty() {
                out.push(*r);
            }
        }
        if out.is_empty()
            && refs2.iter().any(|r| {
                !cx.world(|w| aim_points(eye, r.cell, w, AIM_REACH, Some(r.face), 1))
                    .is_empty()
            })
        {
            cx.phase("entity_in_the_way", vec![]);
        }
        out
    };
    let refs3 = refs.clone();
    let mut make = move |_: &mut Ctx, reach: f64, ok2: Box<dyn Fn([i32; 3]) -> bool + Send>| {
        faces_goal(&refs3, cell, reach, ok2, "reach placement face")
    };
    let seen1 = seen.clone();
    let mut visible = move |cx: &mut Ctx| if seen1(cx).is_empty() { None } else { Some(()) };
    approach_until(cx, &mut make, &mut visible, j::cell(cell)).await?;
    hold_or_fail(cx, &item, Pick::Any, "item_held").await?;
    clear_cell(cx, cell).await?;
    let it = item.clone();
    let placed = move |cx: &mut Ctx| cx.world(|w| w.name_at(x, y, z) == Some(it.as_str()));
    let mut tried = 0;
    let seen2 = seen;
    for r in seen2(cx) {
        let sneak = r.interactive;
        cx.phase(
            "place",
            vec![
                ("against", support_json(&r)),
                ("face", j::i(r.face.into())),
                ("sneak", j::b(sneak)),
            ],
        );
        let hit = match aim_at_block(
            cx,
            r.cell,
            Some(r.face),
            Frame {
                sneak,
                ..Frame::default()
            },
        )
        .await
        {
            Ok(h) => h,
            Err(e) if e.reason == Reason::NotVisible => continue,
            Err(e) => return Err(e),
        };
        let me = cx.me();
        let look = Frame {
            yaw: Some(me.yaw),
            pitch: Some(me.pitch),
            sneak,
            ..Frame::default()
        };
        add_temp(cx, cell, &item, temp.as_deref());
        cx.tick(Frame { use_: true, ..look }).await?;
        cx.tick(look).await?;
        match cx
            .until_f(placed.clone(), 10.0, Reason::NotConfirmed, look)
            .await
        {
            Ok(_) => {
                cx.rules.mark_placed(&item, cell);
                let face = match hit {
                    crate::skills::motion::Cross::Block { face, .. } => face,
                    _ => r.face,
                };
                return Ok(j::o(vec![
                    ("against", support_json(&r)),
                    ("face", j::i(face.into())),
                ]));
            }
            Err(e) if e.reason == Reason::NotConfirmed => {}
            Err(e) => return Err(e),
        }
        tried += 1;
        if tried >= 3 {
            break;
        }
    }
    fail(
        if tried > 0 {
            Reason::NotConfirmed
        } else {
            Reason::NotVisible
        },
        j::o(vec![("target", j::cell(cell)), ("tried", j::i(tried))]),
    )
}

fn cursor_of(face: i32, hy: f64) -> [f64; 3] {
    let n = FACES[face.clamp(0, 5) as usize];
    let c = |v: i32, mid: f64| {
        if v > 0 {
            1.0
        } else if v < 0 {
            0.0
        } else {
            mid
        }
    };
    [c(n[0], 0.5), c(n[1], hy), c(n[2], 0.5)]
}

/// block.js `placeBlind`
async fn place_blind(
    cx: &mut Ctx,
    cell: [i32; 3],
    item: &str,
    refs: &[Support],
    temp: Option<&str>,
) -> R<Json> {
    let [x, y, z] = cell;
    let eye = cx.me().eye;
    let face_mid = |r: &Support| {
        let n = FACES[r.face as usize];
        [
            f64::from(r.cell[0]) + 0.5 + f64::from(n[0]) * 0.5,
            f64::from(r.cell[1]) + 0.5 + f64::from(n[1]) * 0.5,
            f64::from(r.cell[2]) + 0.5 + f64::from(n[2]) * 0.5,
        ]
    };
    let mut cands: Vec<(Support, f64)> = refs
        .iter()
        .filter(|r| !r.interactive)
        .map(|r| {
            let m = face_mid(r);
            (*r, hypot([m[0] - eye[0], m[1] - eye[1], m[2] - eye[2]]))
        })
        .filter(|o| o.1 <= BLIND_REACH - 0.5)
        .collect();
    cands.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    if cands.is_empty() {
        return fail(
            Reason::Unreachable,
            j::o(vec![
                (
                    "why",
                    j::s("no support face within reach for a blind click"),
                ),
                ("target", j::cell(cell)),
            ]),
        );
    }
    if overlaps(cx.me().pos, cell) {
        return fail(
            Reason::PreconditionFailed,
            j::o(vec![(
                "unmet",
                j::a(vec![j::o(vec![
                    ("need", j::s("cell_free")),
                    ("cell", j::cell(cell)),
                ])]),
            )]),
        );
    }
    hold_or_fail(cx, item, Pick::Any, "item_held").await?;
    let it = item.to_string();
    let placed = move |cx: &mut Ctx| cx.world(|w| w.name_at(x, y, z) == Some(it.as_str()));
    for (r, _) in cands.iter().take(3) {
        let cursor = cursor_of(r.face, 0.5);
        cx.phase(
            "place_blind",
            vec![("against", support_json(r)), ("face", j::i(r.face.into()))],
        );
        add_temp(cx, cell, item, temp);
        cx.tick(Frame {
            use_: true,
            cell: Some(Cell {
                x: r.cell[0],
                y: r.cell[1],
                z: r.cell[2],
                face: Some(r.face),
                cursor: Some(cursor),
            }),
            ..Frame::default()
        })
        .await?;
        cx.tick(Frame::default()).await?;
        match cx
            .until_f(placed.clone(), 10.0, Reason::NotConfirmed, Frame::default())
            .await
        {
            Ok(_) => {
                cx.rules.mark_placed(item, cell);
                return Ok(j::o(vec![
                    ("against", support_json(r)),
                    ("face", j::i(r.face.into())),
                    ("blind", j::b(true)),
                ]));
            }
            Err(e) if e.reason == Reason::NotConfirmed => {}
            Err(e) => return Err(e),
        }
    }
    fail(
        Reason::NotConfirmed,
        j::o(vec![("target", j::cell(cell)), ("blind", j::b(true))]),
    )
}

/// A placement recipe (work/jobs/orient.js): support, face, hy, yRot, pitch, sneak.
struct Recipe {
    support: String,
    face: i32,
    hy: Option<f64>,
    y_rot: f64,
    pitch: String,
    sneak: bool,
}

fn recipe_of(r: &Json) -> Recipe {
    Recipe {
        support: r.get("support").str().unwrap_or("").to_string(),
        face: r.get("face").int().unwrap_or(1) as i32,
        hy: r.get("hy").float(),
        y_rot: r.get("yRot").float().unwrap_or(0.0),
        pitch: r.get("pitch").str().unwrap_or("level").to_string(),
        sneak: r.get("sneak").bool().unwrap_or(false),
    }
}

fn dir_of(s: &str) -> Option<[i32; 3]> {
    Some(match s {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        _ => return None,
    })
}

fn recipe_look(r: &Recipe) -> (f64, f64) {
    let pi = std::f64::consts::PI;
    (
        ((180.0 - r.y_rot) * pi) / 180.0,
        match r.pitch.as_str() {
            "up" => pi / 2.0,
            "down" => -pi / 2.0,
            _ => 0.0,
        },
    )
}

/// block.js `jumpPlace`
async fn jump_place(
    cx: &mut Ctx,
    cell: [i32; 3],
    sup: [i32; 3],
    expect: &str,
    r: &Recipe,
    item: &str,
    temp: Option<&str>,
) -> R<Json> {
    let [x, y, z] = cell;
    let cursor = cursor_of(r.face, r.hy.unwrap_or(0.5));
    let (yaw, pitch) = recipe_look(r);
    let look = Frame {
        yaw: Some(yaw),
        pitch: Some(pitch),
        ..Frame::default()
    };
    let ex = expect.to_string();
    let placed = move |cx: &mut Ctx| cx.world(|w| w.name_at(x, y, z) == Some(ex.as_str()));
    if !cx.me().on_ground {
        cx.until_f(
            |cx| cx.me().on_ground,
            40.0,
            Reason::Stuck,
            Frame::default(),
        )
        .await?;
    }
    let mid = centre(cell);
    if hdist(cx.me().pos, mid) > 0.15 {
        cx.until(
            move |cx| hdist(cx.me().pos, mid) <= 0.12,
            25.0,
            Reason::Stuck,
            move |cx| {
                let p = cx.me().pos;
                Frame {
                    forward: hdist(p, mid) > 0.1,
                    sneak: true,
                    yaw: Some(yaw_to(p, mid)),
                    ..Frame::default()
                }
            },
        )
        .await?;
    }
    let mut attempt = 0;
    while attempt < 2 && !placed(cx) {
        cx.phase(
            "jump_place",
            vec![("cell", j::cell(cell)), ("against", j::cell(sup))],
        );
        cx.tick(Frame { jump: true, ..look }).await?;
        cx.until_f(
            move |cx| cx.me().pos[1] >= f64::from(y) + 1.002,
            14.0,
            Reason::Stuck,
            Frame { jump: true, ..look },
        )
        .await?;
        add_temp(cx, cell, item, temp);
        cx.tick(Frame {
            use_: true,
            cell: Some(Cell {
                x: sup[0],
                y: sup[1],
                z: sup[2],
                face: Some(r.face),
                cursor: Some(cursor),
            }),
            ..look
        })
        .await?;
        cx.tick(look).await?;
        match cx
            .until_f(placed.clone(), 12.0, Reason::NotConfirmed, look)
            .await
        {
            Ok(_) => {}
            Err(e) if e.reason == Reason::NotConfirmed => cx.idle(10).await?,
            Err(e) => return Err(e),
        }
        cx.until_f(|cx| cx.me().on_ground, 30.0, Reason::Stuck, look)
            .await?;
        attempt += 1;
    }
    if !placed(cx) {
        let now = cx.world(|w| w.name_at(x, y, z).map(str::to_string));
        return fail(
            Reason::NotConfirmed,
            j::o(vec![
                ("target", j::cell(cell)),
                ("jump", j::b(true)),
                ("now", now.as_deref().map_or(Json::Null, j::s)),
            ]),
        );
    }
    cx.rules.mark_placed(expect, cell);
    Ok(j::o(vec![
        ("against", j::cell(sup)),
        ("face", j::i(r.face.into())),
        ("recipe", j::b(true)),
        ("jump", j::b(true)),
    ]))
}

/// block.js `placeWithRecipe`
async fn place_with_recipe(
    cx: &mut Ctx,
    cell: [i32; 3],
    item: &str,
    expect: &str,
    rj: &Json,
    temp: Option<&str>,
) -> R<Json> {
    let [x, y, z] = cell;
    let r = recipe_of(rj);
    let Some(d) = dir_of(&r.support) else {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![
                ("why", j::s("bad recipe support")),
                ("recipe", rj.clone()),
            ]),
        );
    };
    let sup = [x + d[0], y + d[1], z + d[2]];
    let sb = cx.world(|w| w.name_at(sup[0], sup[1], sup[2]).map(str::to_string));
    if sb.as_deref().is_none_or(|n| replaceable(n) || fluid(n)) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                (
                    "why",
                    j::s("the recipe support is not a block that can be clicked"),
                ),
                ("support", j::cell(sup)),
                ("block", sb.as_deref().map_or(Json::Null, j::s)),
                ("target", j::cell(cell)),
            ]),
        );
    }
    let sneak = r.sneak || sb.as_deref().is_some_and(is_interactive);
    let f0 = feet_cell(cx.me().pos);
    let jumpable = r.support == "down"
        && f0 == cell
        && cx.world(|w| {
            w.kind_at(x, y + 2, z) == K::Air
                && w.kind_at(x, y + 1, z) == K::Air
                && w.kind_at(x, y - 1, z) == K::Solid
        });
    let dist = move |c: [i32; 3]| {
        hypot([
            f64::from(c[0]) + 0.5 - (f64::from(sup[0]) + 0.5),
            f64::from(c[1]) + 1.62 - (f64::from(sup[1]) + 0.5),
            f64::from(c[2]) + 0.5 - (f64::from(sup[2]) + 0.5),
        ])
    };
    let mut make = move |_: &mut Ctx, reach: f64, ok2: Box<dyn Fn([i32; 3]) -> bool + Send>| {
        let free = move |c: [i32; 3]| {
            (jumpable && c == cell) || !(c[0] == x && c[2] == z && (c[1] == y || c[1] + 1 == y))
        };
        Goal::new(
            FnGoal {
                is_goal: Box::new(move |_, c| free(c) && ok2(c) && dist(c) <= reach + 0.5),
                h: Box::new(move |_, c| aipcore::jsmath::max(0.0, dist(c) - reach)),
            },
            "reach placement face",
        )
    };
    let mut visible = |_: &mut Ctx| Some(());
    approach_until(cx, &mut make, &mut visible, j::cell(cell)).await?;
    hold_or_fail(cx, item, Pick::Any, "item_held").await?;
    if jumpable && feet_cell(cx.me().pos) == cell {
        return jump_place(cx, cell, sup, expect, &r, item, temp).await;
    }
    clear_cell(cx, cell).await?;
    let cursor = cursor_of(r.face, r.hy.unwrap_or(0.5));
    let (yaw, pitch) = recipe_look(&r);
    let look = Frame {
        yaw: Some(yaw),
        pitch: Some(pitch),
        sneak,
        ..Frame::default()
    };
    let ex = expect.to_string();
    let placed = move |cx: &mut Ctx| cx.world(|w| w.name_at(x, y, z) == Some(ex.as_str()));
    cx.phase(
        "place",
        vec![
            ("against", j::cell(sup)),
            ("face", j::i(r.face.into())),
            ("hy", r.hy.map_or(Json::Null, j::n)),
            ("yRot", j::n(r.y_rot)),
            ("pitch", j::s(&r.pitch)),
            ("sneak", j::b(sneak)),
        ],
    );
    for _ in 0..2 {
        cx.tick(look).await?;
        cx.tick(look).await?;
        add_temp(cx, cell, item, temp);
        cx.tick(Frame {
            use_: true,
            cell: Some(Cell {
                x: sup[0],
                y: sup[1],
                z: sup[2],
                face: Some(r.face),
                cursor: Some(cursor),
            }),
            ..look
        })
        .await?;
        cx.tick(look).await?;
        match cx
            .until_f(placed.clone(), 10.0, Reason::NotConfirmed, look)
            .await
        {
            Ok(_) => {
                cx.rules.mark_placed(expect, cell);
                return Ok(j::o(vec![
                    ("against", j::cell(sup)),
                    ("face", j::i(r.face.into())),
                    ("recipe", j::b(true)),
                ]));
            }
            Err(e) if e.reason == Reason::NotConfirmed => {}
            Err(e) => return Err(e),
        }
    }
    let now = cx.world(|w| w.name_at(x, y, z).map(str::to_string));
    fail(
        Reason::NotConfirmed,
        j::o(vec![
            ("target", j::cell(cell)),
            (
                "recipe",
                j::o(vec![
                    ("support", j::s(&r.support)),
                    ("face", j::i(r.face.into())),
                    ("hy", r.hy.map_or(Json::Null, j::n)),
                    ("yRot", j::n(r.y_rot)),
                    ("pitch", j::s(&r.pitch)),
                ]),
            ),
            ("now", now.as_deref().map_or(Json::Null, j::s)),
        ]),
    )
}

/// pour {x, y, z, item, waterlog?}
pub async fn pour(cx: &mut Ctx, a: &Json) -> R<Json> {
    let cell = cell_of(a);
    let item = a.get("item").str().unwrap_or("").to_string();
    let waterlog = a.get("waterlog").bool().unwrap_or(false);
    if item != "water_bucket" && item != "lava_bucket" {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![
                ("item", j::s(&item)),
                ("why", j::s("pour needs a water or lava bucket")),
            ]),
        );
    }
    let Some(cur) = cx.world(|w| block_at(w, cell)) else {
        return fail(
            Reason::Unreachable,
            j::o(vec![("why", j::s("target chunk not loaded"))]),
        );
    };
    if count(&cx.bot(), &item) < 1 {
        return fail(Reason::MissingItem, j::o(vec![("item", j::s(&item))]));
    }
    let fl = if item.starts_with("lava") {
        "lava"
    } else {
        "water"
    };
    let done = move |cx: &mut Ctx| {
        let b = cx.world(|w| block_at(w, cell));
        match b {
            None => false,
            Some(b) => {
                if waterlog {
                    waterlogged(&cx.bot(), b.state) == Some(true)
                } else {
                    b.name == fl
                }
            }
        }
    };
    if done(cx) {
        return Ok(j::o(vec![("already", j::b(true))]));
    }
    if waterlog {
        if waterlogged(&cx.bot(), cur.state).is_none() {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![
                    ("why", j::s(&format!("{} cannot be waterlogged", cur.name))),
                    ("target", j::cell(cell)),
                ]),
            );
        }
        if fl != "water" {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![("why", j::s("only water waterlogs"))]),
            );
        }
        approach_block(cx, cell, None, None).await?;
        hold_or_fail(cx, &item, Pick::Any, "item_held").await?;
        let hit = aim_at_block(cx, cell, None, Frame::default()).await?;
        let me = cx.me();
        let look = Frame {
            yaw: Some(me.yaw),
            pitch: Some(me.pitch),
            ..Frame::default()
        };
        let hf = match hit {
            crate::skills::motion::Cross::Block { face, .. } => face,
            _ => 1,
        };
        cx.phase(
            "pour",
            vec![("block", j::s(&cur.name)), ("face", j::i(hf.into()))],
        );
        cx.tick(Frame { use_: true, ..look }).await?;
        cx.tick(look).await?;
        cx.until_f(done, 20.0, Reason::NotConfirmed, look).await?;
        return Ok(j::o(vec![
            ("block", j::s(&cur.name)),
            ("waterlog", j::b(true)),
        ]));
    }
    if !replaceable(&cur.name) && !fluid(&cur.name) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s(&format!("cell holds {}", cur.name))),
                ("target", j::cell(cell)),
            ]),
        );
    }
    let refs = cx.world(|w| supports(w, cell));
    if refs.is_empty() {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s("no solid neighbour to aim at")),
                ("target", j::cell(cell)),
            ]),
        );
    }
    let refs2 = refs.clone();
    let seen = move |cx: &mut Ctx| -> Vec<Support> {
        let eye = cx.me().eye;
        refs2
            .iter()
            .filter(|r| {
                !cx.world(|w| aim_points(eye, r.cell, w, AIM_REACH, Some(r.face), 1))
                    .is_empty()
            })
            .copied()
            .collect()
    };
    let refs3 = refs.clone();
    let mut make = move |_: &mut Ctx, reach: f64, ok2: Box<dyn Fn([i32; 3]) -> bool + Send>| {
        faces_goal(&refs3, cell, reach, ok2, "reach pouring face")
    };
    let s1 = seen.clone();
    let mut visible = move |cx: &mut Ctx| if s1(cx).is_empty() { None } else { Some(()) };
    approach_until(cx, &mut make, &mut visible, j::cell(cell)).await?;
    hold_or_fail(cx, &item, Pick::Any, "item_held").await?;
    let mut tried = 0;
    let s2 = seen;
    for r in s2(cx) {
        let hit = match aim_at_block(
            cx,
            r.cell,
            Some(r.face),
            Frame {
                sneak: r.interactive,
                ..Frame::default()
            },
        )
        .await
        {
            Ok(h) => h,
            Err(e) if e.reason == Reason::NotVisible => continue,
            Err(e) => return Err(e),
        };
        let me = cx.me();
        let look = Frame {
            yaw: Some(me.yaw),
            pitch: Some(me.pitch),
            sneak: r.interactive,
            ..Frame::default()
        };
        let hf = match hit {
            crate::skills::motion::Cross::Block { face, .. } => face,
            _ => r.face,
        };
        cx.phase(
            "pour",
            vec![("against", j::cell(r.cell)), ("face", j::i(hf.into()))],
        );
        cx.tick(Frame { use_: true, ..look }).await?;
        cx.tick(look).await?;
        match cx.until_f(done, 20.0, Reason::NotConfirmed, look).await {
            Ok(_) => {
                return Ok(j::o(vec![
                    ("against", j::cell(r.cell)),
                    ("face", j::i(hf.into())),
                ]))
            }
            Err(e) if e.reason == Reason::NotConfirmed => {}
            Err(e) => return Err(e),
        }
        tried += 1;
        if tried >= 3 {
            break;
        }
    }
    fail(
        if tried > 0 {
            Reason::NotConfirmed
        } else {
            Reason::NotVisible
        },
        j::o(vec![("target", j::cell(cell)), ("tried", j::i(tried))]),
    )
}

/// activate {x, y, z, item?, sneak?, blind?}
pub async fn activate(cx: &mut Ctx, a: &Json) -> R<Json> {
    let cell = cell_of(a);
    let [x, y, z] = cell;
    let item = a.get("item").str().map(str::to_string);
    let sneak = a.get("sneak").bool().unwrap_or(false);
    let blind = a.get("blind").bool().unwrap_or(false);
    let Some(b0) = cx.world(|w| block_at(w, cell)) else {
        return fail(
            Reason::Unreachable,
            j::o(vec![("why", j::s("target chunk not loaded"))]),
        );
    };
    if item.is_none() && !is_interactive(&b0.name) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("block", j::s(&b0.name)),
                (
                    "why",
                    j::s("not an interactive block (give item to use a tool on it)"),
                ),
            ]),
        );
    }
    let s0 = b0.state;
    let changed = move |cx: &mut Ctx| cx.world(|w| block_at(w, cell).map(|b| b.state)) != Some(s0);
    if blind {
        let eye = cx.me().eye;
        let d = hypot([
            eye[0] - (f64::from(x) + 0.5),
            eye[1] - (f64::from(y) + 0.5),
            eye[2] - (f64::from(z) + 0.5),
        ]);
        if d > BLIND_REACH {
            return fail(
                Reason::NotVisible,
                j::o(vec![
                    ("target", j::cell(cell)),
                    ("why", j::s("too far to use without a line of sight")),
                    ("dist", j::n(r2(d))),
                ]),
            );
        }
        let face = face_toward(eye, cell);
        cx.phase(
            "use_blind",
            vec![("block", j::s(&b0.name)), ("face", j::i(face.into()))],
        );
        let me = cx.me();
        cx.tick(Frame {
            yaw: Some(me.yaw),
            pitch: Some(me.pitch),
            sneak: false,
            ..Frame::default()
        })
        .await?;
        let me = cx.me();
        cx.tick(Frame {
            yaw: Some(me.yaw),
            pitch: Some(me.pitch),
            use_: true,
            cell: Some(Cell {
                x,
                y,
                z,
                face: Some(face),
                cursor: Some([0.5, 0.5, 0.5]),
            }),
            ..Frame::default()
        })
        .await?;
        cx.until(changed, 12.0, Reason::NotConfirmed, |cx| {
            let me = cx.me();
            Frame {
                yaw: Some(me.yaw),
                pitch: Some(me.pitch),
                ..Frame::default()
            }
        })
        .await?;
        let b1 = cx.world(|w| block_at(w, cell));
        let b = cx.bot();
        return Ok(j::o(vec![
            ("block", j::s(&b0.name)),
            ("now", b1.as_ref().map_or(Json::Null, |b| j::s(&b.name))),
            ("from", props_json(&b, s0)),
            ("to", b1.map_or(Json::Null, |x| props_json(&b, x.state))),
            ("window", Json::Null),
            ("blind", j::b(true)),
        ]));
    }
    approach_block(cx, cell, None, None).await?;
    if let Some(it) = &item {
        let n = resolve_item_name(&cx.bot(), it);
        hold_or_fail(cx, &n, Pick::Any, "item_held").await?;
    }
    let hit = aim_at_block(
        cx,
        cell,
        None,
        Frame {
            sneak,
            ..Frame::default()
        },
    )
    .await?;
    let me = cx.me();
    let look = Frame {
        yaw: Some(me.yaw),
        pitch: Some(me.pitch),
        sneak,
        ..Frame::default()
    };
    let hf = match hit {
        crate::skills::motion::Cross::Block { face, .. } => face,
        _ => 1,
    };
    cx.phase(
        "use",
        vec![
            ("block", j::s(&b0.name)),
            ("face", j::i(hf.into())),
            ("item", item.as_deref().map_or(Json::Null, j::s)),
            ("sneak", j::b(sneak)),
        ],
    );
    cx.tick(Frame { use_: true, ..look }).await?;
    let ch = changed;
    cx.until_f(
        move |cx| ch(cx) || cx.bot().inv.current.is_some(),
        20.0,
        Reason::NotConfirmed,
        look,
    )
    .await?;
    let window = cx.bot().inv.window().map(|w| w.1.to_string());
    {
        let mut b = cx.bot();
        if b.inv.current.is_some() {
            let c = b.inv.close();
            b.out
                .push(crate::proto::v767::play_s::Packet::CloseWindow(c));
        }
    }
    let b1 = cx.world(|w| block_at(w, cell));
    let b = cx.bot();
    Ok(j::o(vec![
        ("block", j::s(&b0.name)),
        ("now", b1.as_ref().map_or(Json::Null, |b| j::s(&b.name))),
        ("from", props_json(&b, s0)),
        ("to", b1.map_or(Json::Null, |x| props_json(&b, x.state))),
        ("window", window.as_deref().map_or(Json::Null, j::s)),
    ]))
}

/// block.js DIRS
pub fn dir_xz(dir: &str) -> Option<(i32, i32)> {
    Some(match dir {
        "north" => (0, -1),
        "south" => (0, 1),
        "west" => (-1, 0),
        "east" => (1, 0),
        _ => return None,
    })
}

/// block.js `tunnelCells`: (to, clear, floor).
pub fn tunnel_cells(f: [i32; 3], dir: &str, dy: i32) -> ([i32; 3], Vec<[i32; 3]>, [i32; 3]) {
    let (dx, dz) = dir_xz(dir).unwrap_or((0, 0));
    let (x, z) = (f[0] + dx, f[2] + dz);
    let to = [x, f[1] + dy, z];
    let clear = if dy == 0 {
        vec![[x, f[1] + 1, z], [x, f[1], z]]
    } else if dy < 0 {
        vec![[x, f[1] + 1, z], [x, f[1], z], [x, f[1] - 1, z]]
    } else {
        vec![[f[0], f[1] + 2, f[2]], [x, f[1] + 2, z], [x, f[1] + 1, z]]
    };
    (to, clear, [x, to[1] - 1, z])
}

/// block.js `tunnelProblem`: why a tunnel step cannot be dug from feet cell `f` (world only), or None.
pub fn tunnel_problem(w: &mut Wv, f: [i32; 3], dir: &str, dy: i32) -> Option<String> {
    let (_, clear, floor) = tunnel_cells(f, dir, dy);
    let fk = w.kind_at(floor[0], floor[1], floor[2]);
    if fk == K::Unknown {
        return Some("not loaded".into());
    }
    if fk != K::Solid {
        return Some("no floor to stand on".into());
    }
    let mut solid = 0;
    for c in &clear {
        let k = w.kind_at(c[0], c[1], c[2]);
        if k == K::Unknown {
            return Some("not loaded".into());
        }
        if passable(k) {
            continue;
        }
        if k != K::Solid && k != K::Partial {
            return Some(format!("cell holds {}", kind_name(k)));
        }
        solid += 1;
        for (a, b, e) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            let n = [c[0] + a, c[1] + b, c[2] + e];
            if clear.contains(&n) {
                continue;
            }
            let kn = w.kind_at(n[0], n[1], n[2]);
            if kn == K::Water
                || kn == K::Liquid
                || w.name_at(n[0], n[1], n[2])
                    .is_some_and(|s| s.contains("lava"))
            {
                return Some("fluid behind".into());
            }
        }
    }
    if solid > 0 {
        None
    } else {
        Some("nothing to dig (a walk)".into())
    }
}

/// tunnel {dir, dy}
pub async fn tunnel(cx: &mut Ctx, a: &Json) -> R<Json> {
    let dir = a.get("dir").str().unwrap_or("north").to_string();
    let dy = a.get("dy").int().unwrap_or(0) as i32;
    let f = feet_cell(cx.me().pos);
    if !cx.world(|w| standable(w, f[0], f[1], f[2])) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s("not standing on ground")),
                ("at", j::cell(f)),
            ]),
        );
    }
    if let Some(why) = cx.world(|w| tunnel_problem(w, f, &dir, dy)) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("why", j::s(&why)),
                ("dir", j::s(&dir)),
                ("dy", j::i(dy.into())),
            ]),
        );
    }
    let (to, clear, _) = tunnel_cells(f, &dir, dy);
    let mut mined = 0;
    let mut tools = Vec::new();
    for c in clear {
        let mut n = 0;
        while !passable(cx.world(|w| w.kind_at(c[0], c[1], c[2]))) {
            if n >= 6 {
                return fail(
                    Reason::NotConfirmed,
                    j::o(vec![
                        ("why", j::s("cell keeps filling (falling blocks)")),
                        ("cell", j::cell(c)),
                    ]),
                );
            }
            cx.phase("tunnel_dig", vec![("cell", j::cell(c))]);
            let r = Box::pin(mine(cx, &j::cell(c))).await?;
            tools.push(r.get("tool").clone());
            mined += 1;
            cx.idle(4).await?;
            n += 1;
        }
    }
    cx.phase("tunnel_step", vec![("to", j::cell(to))]);
    let mut g = cell_goal(to, &format!("tunnel {dir} {dy}"), false);
    let end = follow(cx, &mut g).await?;
    Ok(j::o(vec![
        ("to", end.map_or(Json::Null, j::cell)),
        ("mined", j::i(mined)),
        ("tools", j::a(tools)),
    ]))
}

/// The JSON of an error kept for the callers (unused helper to keep `err` in scope for later commands).
pub fn not_visible(cell: [i32; 3]) -> crate::skills::runner::Fail {
    err(Reason::NotVisible, j::o(vec![("target", j::cell(cell))]))
}
