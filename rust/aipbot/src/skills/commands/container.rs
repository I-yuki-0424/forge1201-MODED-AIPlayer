//! src/skills/commands/container.js: set_contents (TASK-20261125-076): make a container hold given items in given slots, or the fewest of
//! an item for a comparator strength, from the bot's own pack. An instruction of the command stack: its preconditions (in reach, the items in
//! the pack) are preconditions.rs's; the command never walks by itself in atomic mode. The screen opens with the use key; the clicks are
//! planned on the game's own rules (client::inv::contents over the native menu) and graded from the full window contents the server sends
//! back after a sync, never from the prediction. One re-plan from the server's state when the first round did not land.

use crate::act::inputs::Frame;
use crate::bot::Bot;
use crate::client::inv::contents::{self, Goal};
use crate::proto::json::Json;
use crate::proto::v767::play_s;
use crate::skills::motion::{aim_at_block, approach_block, Cross};
use crate::skills::runner::{fail, j, Ctx, Reason, R};

pub const CLICKS_PER_TICK: usize = 8;

/// native CONTAINER: containers whose screen is a plain slot grid.
pub fn is_container(n: &str) -> bool {
    let shulker = n == "shulker_box"
        || n.strip_suffix("_shulker_box")
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase()));
    matches!(
        n,
        "chest" | "trapped_chest" | "barrel" | "hopper" | "dispenser" | "dropper"
    ) || shulker
}

/// container.js `sizeOf`: the slots of the container block's screen (a chest joined to its neighbour is 54).
pub fn size_of(bot: &Bot, name: Option<&str>, state: Option<u32>) -> usize {
    match name {
        Some("hopper") => 5,
        Some("dropper" | "dispenser") => 9,
        Some("chest" | "trapped_chest") => {
            let t = state
                .and_then(|s| bot.kit.reg.state_property(s, "type"))
                .map(|v| v.text().to_string());
            if matches!(t.as_deref(), Some("left" | "right")) {
                54
            } else {
                27
            }
        }
        _ => 27,
    }
}

fn max_stack(bot: &Bot, item: &str) -> Option<i64> {
    bot.kit
        .reg
        .item_by_name(item)
        .map(|i| i64::from(i.stack_size))
}

/// container.js `goalOf`: the goal list (validated against the window's size), or the contents for `signal`.
pub fn goal_of(bot: &Bot, a: &Json, size: usize) -> R<Vec<Goal>> {
    if let Some(sig) = a.get("signal").int() {
        let item = a.get("item").str().unwrap_or("");
        let Some(ms) = max_stack(bot, item) else {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![("item", j::s(item)), ("why", j::s("unknown item"))]),
            );
        };
        return contents::contents_for_signal(size, item, ms, sig).map_err(|e| {
            crate::skills::runner::err(Reason::InvalidArgs, j::o(vec![("why", j::s(&e))]))
        });
    }
    let mut out = Vec::new();
    for c in a.get("contents").items() {
        let slot = c.get("slot").int().unwrap_or(0);
        let item = c.get("item").str().unwrap_or("");
        let count = c.get("count").int().unwrap_or(0);
        if slot >= size as i64 {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![(
                    "why",
                    j::s(&format!(
                        "slot {slot} is outside the container's {size} slots"
                    )),
                )]),
            );
        }
        let Some(ms) = max_stack(bot, item) else {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![("item", j::s(item)), ("why", j::s("unknown item"))]),
            );
        };
        if count > ms.min(99) {
            return fail(
                Reason::InvalidArgs,
                j::o(vec![(
                    "why",
                    j::s(&format!(
                        "{count} {item} do not fit in one slot (at most {ms})"
                    )),
                )]),
            );
        }
    }
    for c in a.get("contents").items() {
        out.push(Goal {
            slot: c.get("slot").int().unwrap_or(0),
            item: c.get("item").str().unwrap_or("").to_string(),
            count: c.get("count").int().unwrap_or(0),
            comp: String::new(),
        });
    }
    Ok(out)
}

/// container.js `needOf`: the items the goal needs in all, per item name.
pub fn need_of(bot: &Bot, a: &Json, size: usize) -> Vec<(String, i64)> {
    if let Some(sig) = a.get("signal").int() {
        if sig == 0 {
            return Vec::new();
        }
        let item = a.get("item").str().unwrap_or("");
        let ms = max_stack(bot, item).unwrap_or(64);
        return match contents::contents_for_signal(size, item, ms, sig) {
            Ok(g) => vec![(item.to_string(), g.iter().map(|c| c.count).sum())],
            Err(_) => Vec::new(),
        };
    }
    let mut m: Vec<(String, i64)> = Vec::new();
    for c in a.get("contents").items() {
        let item = c.get("item").str().unwrap_or("").to_string();
        let n = c.get("count").int().unwrap_or(0);
        match m.iter_mut().find(|e| e.0 == item) {
            Some(e) => e.1 += n,
            None => m.push((item, n)),
        }
    }
    m
}

fn close_window(bot: &mut Bot) {
    if bot.inv.current.is_some() {
        let c = bot.inv.close();
        bot.out.push(play_s::Packet::CloseWindow(c));
    } else if let Some(c) = bot.inv.close_native() {
        bot.out.push(play_s::Packet::CloseWindow(c));
    }
}

/// container.js `openWindow`: approach, aim, press use, wait for the native client's loaded window.
async fn open_window(cx: &mut Ctx, cell: [i32; 3]) -> R<()> {
    approach_block(cx, cell, None, None).await?;
    let hit = aim_at_block(
        cx,
        cell,
        None,
        Frame {
            sneak: false,
            ..Frame::default()
        },
    )
    .await?;
    let me = cx.me();
    let look = Frame {
        yaw: Some(me.yaw),
        pitch: Some(me.pitch),
        sneak: false,
        ..Frame::default()
    };
    let face = match hit {
        Cross::Block { face, .. } => face,
        _ => 1,
    };
    cx.phase("open", vec![("face", j::i(face.into()))]);
    cx.tick(Frame { use_: true, ..look }).await?;
    cx.until_f(
        |cx| cx.bot().inv.native.cur.as_ref().is_some_and(|c| c.loaded),
        20.0,
        Reason::NotConfirmed,
        look,
    )
    .await?;
    let (menu, ty) = {
        let b = cx.bot();
        let c = b.inv.native.cur.as_ref();
        (
            c.is_some_and(|c| c.menu.is_some()),
            c.map_or(String::new(), |c| c.ty.clone()),
        )
    };
    if !menu {
        close_window(&mut cx.bot());
        return fail(
            Reason::InvalidTarget,
            j::o(vec![(
                "why",
                j::s(&format!("the screen {ty} is not a container grid")),
            )]),
        );
    }
    Ok(())
}

/// set_contents {x, y, z, contents | signal + item, exact?}
pub async fn set_contents(cx: &mut Ctx, a: &Json) -> R<Json> {
    let cell = [
        a.get("x").int().unwrap_or(0) as i32,
        a.get("y").int().unwrap_or(0) as i32,
        a.get("z").int().unwrap_or(0) as i32,
    ];
    let exact = a.get("exact").bool().unwrap_or(false);
    let b0 = cx.world(|w| w.name_at(cell[0], cell[1], cell[2]).map(str::to_string));
    let Some(b0) = b0 else {
        return fail(
            Reason::Unreachable,
            j::o(vec![("why", j::s("target chunk not loaded"))]),
        );
    };
    if !is_container(&b0) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![
                ("block", j::s(&b0)),
                ("why", j::s("not a container with a slot grid")),
            ]),
        );
    }
    open_window(cx, cell).await?;
    let r = set_contents_open(cx, a, &b0, exact).await;
    close_window(&mut cx.bot());
    r
}

async fn set_contents_open(cx: &mut Ctx, a: &Json, b0: &str, exact: bool) -> R<Json> {
    let size = cx
        .bot()
        .inv
        .native
        .cur
        .as_ref()
        .and_then(|c| c.menu.as_ref())
        .map_or(0, |m| m.n);
    let goal = goal_of(&cx.bot(), a, size)?;
    let mut last: Vec<contents::Diff> = Vec::new();
    for round in 0..2 {
        let plan = {
            let b = cx.bot();
            let Some(m) = b.inv.native.menu() else {
                return fail(Reason::NotConfirmed, j::o(vec![]));
            };
            contents::plan_clicks(m, &goal, exact, &b.inv.items)
        };
        if !plan.missing.is_empty() {
            let miss: Vec<Json> = plan
                .missing
                .iter()
                .map(|m| {
                    let mut kv = vec![("item", j::s(&m.item)), ("need", j::i(m.need))];
                    if let Some(w) = m.why {
                        kv.push(("why", j::s(w)));
                    }
                    j::o(kv)
                })
                .collect();
            return fail(
                Reason::MissingItem,
                j::o(vec![("where", j::s("pack")), ("missing", j::a(miss))]),
            );
        }
        if plan.no_room {
            return fail(
                Reason::InvalidTarget,
                j::o(vec![("why", j::s("the container holds items that must come out and the pack has no room for them"))]),
            );
        }
        cx.phase(
            "click",
            vec![
                ("round", j::i(round)),
                ("clicks", j::i(plan.clicks.len() as i64)),
                ("slots", j::i(goal.len() as i64)),
            ],
        );
        for (i, &(s, b, m)) in plan.clicks.iter().enumerate() {
            let _ = cx.bot().click(s as i16, b as i8, m as i32);
            if (i + 1) % CLICKS_PER_TICK == 0 {
                cx.tick(Frame::default()).await?;
            }
        }
        cx.tick(Frame::default()).await?;
        let (wid, seen0) = {
            let mut b = cx.bot();
            let wid = b.inv.native.window_id();
            let seen = b.inv.set_window_items.get(&wid).copied().unwrap_or(0);
            let s = b.inv.sync();
            b.out.push(play_s::Packet::WindowClick(s));
            (wid, seen)
        };
        cx.during(
            move |cx| {
                if cx
                    .bot()
                    .inv
                    .set_window_items
                    .get(&wid)
                    .copied()
                    .unwrap_or(0)
                    > seen0
                {
                    Some(Ok(()))
                } else {
                    None
                }
            },
            40.0,
            Reason::NotConfirmed,
        )
        .await?;
        last = {
            let b = cx.bot();
            match b.inv.native.menu() {
                Some(m) => contents::compare(m, &goal, exact),
                None => Vec::new(),
            }
        };
        if last.is_empty() {
            break;
        }
        let corr = cx.bot().inv.native.stats.corrections;
        cx.phase(
            "replan",
            vec![
                ("differs", j::i(last.len() as i64)),
                ("corrections", j::i(corr as i64)),
            ],
        );
    }
    let corr = cx.bot().inv.native.stats.corrections;
    if !last.is_empty() {
        let d: Vec<Json> = last
            .iter()
            .take(8)
            .map(|(s, want, have)| {
                j::o(vec![
                    ("slot", j::i(*s)),
                    (
                        "want",
                        want.as_ref().map_or(Json::Null, |w| {
                            j::o(vec![("item", j::s(&w.0)), ("count", j::i(w.1))])
                        }),
                    ),
                    (
                        "have",
                        have.as_ref().map_or(Json::Null, |h| {
                            j::o(vec![("item", j::s(&h.0)), ("count", j::i(h.1))])
                        }),
                    ),
                ])
            })
            .collect();
        return fail(
            Reason::NotConfirmed,
            j::o(vec![
                ("differs", j::a(d)),
                ("corrections", j::i(corr as i64)),
            ]),
        );
    }
    let (held, size) = {
        let b = cx.bot();
        let m = b.inv.native.menu();
        let held: Vec<(String, i64)> = m
            .map(|m| {
                m.slots
                    .iter()
                    .take(size)
                    .flatten()
                    .map(|s| (s.name.to_string(), i64::from(s.count)))
                    .collect()
            })
            .unwrap_or_default();
        (held, size)
    };
    let signal = {
        let b = cx.bot();
        let refs: Vec<(&str, i64)> = held.iter().map(|(n, c)| (n.as_str(), *c)).collect();
        contents::signal_of(&refs, size, |n| max_stack(&b, n).unwrap_or(64))
    };
    Ok(j::o(vec![
        ("block", j::s(b0)),
        ("size", j::i(size as i64)),
        ("slots", j::i(goal.len() as i64)),
        ("signal", j::i(signal)),
        ("corrections", j::i(corr as i64)),
    ]))
}
