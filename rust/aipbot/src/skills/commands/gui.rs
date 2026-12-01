//! src/skills/commands/gui.js: craft, smelt, deposit, withdraw. The bot walks to the block and puts the crosshair on it like any other
//! block command; the screen is opened and clicked by mineflayer's window helpers (here: `activateBlock` with its forced look and
//! `windowOpen`, client::inv's transfer / withdraw / deposit / putAway and the craft machine), run while the clock keeps ticking.

use super::item::count;
use crate::act::conv::delta_yaw;
use crate::bot::Bot;
use crate::client::inv::craft::{Craft, CraftRecipe, Step, Wait};
use crate::client::inv::ops::{Transfer, Win};
use crate::proto::json::Json;
use crate::proto::v767::{play_s, types};
use crate::skills::motion::{aim_at_block, approach_block};
use crate::skills::runner::{fail, j, Ctx, Reason, R};
use crate::skills::world::find_states;
use std::sync::{Arc, Mutex};

pub const STATION_RANGE: i32 = 16;

/// gui.js `fuelValue`
pub fn fuel_value(name: &str) -> f64 {
    match name {
        "coal" | "charcoal" => 8.0,
        "coal_block" => 80.0,
        "blaze_rod" => 12.0,
        "lava_bucket" => 100.0,
        "stick" => 0.5,
        n if n.ends_with("_planks")
            || n.ends_with("_log")
            || n.ends_with("_wood")
            || n.ends_with("_stem") =>
        {
            1.5
        }
        _ => 0.0,
    }
}

/// gui.js CONTAINERS
pub fn is_container(n: &str) -> bool {
    matches!(
        n,
        "chest" | "trapped_chest" | "barrel" | "ender_chest" | "enderstorage:ender_chest"
    ) || n == "shulker_box"
        || n.strip_suffix("_shulker_box")
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase()))
}
fn is_furnace(n: &str) -> bool {
    matches!(n, "furnace" | "smoker" | "blast_furnace")
}
fn is_table(n: &str) -> bool {
    n == "crafting_table"
}

/// gui.js `inContainer` / `inPlayer` of the open window (`bot.currentWindow`).
pub fn in_container(bot: &Bot, id: i32) -> i64 {
    bot.inv.current.as_ref().map_or(0, |w| {
        w.container_items()
            .iter()
            .filter(|(_, i)| i.id == id)
            .map(|(_, i)| i64::from(i.count))
            .sum()
    })
}
pub fn in_player(bot: &Bot, id: i32) -> i64 {
    bot.inv.current.as_ref().map_or(0, |w| w.count(id))
}

/// `bot.closeWindow(window)`
pub fn close_window(bot: &mut Bot) {
    let c = bot.inv.close();
    bot.out.push(play_s::Packet::CloseWindow(c));
}

/// gui.js `station`: the block at the given cell if it matches, else the nearest matching block within range.
pub fn station(
    cx: &Ctx,
    pred: fn(&str) -> bool,
    at: Option<[i32; 3]>,
    what: &str,
) -> R<([i32; 3], String)> {
    if let Some(c) = at {
        let n = cx.world(|w| w.name_at(c[0], c[1], c[2]).map(str::to_string));
        return match n {
            Some(n) if pred(&n) => Ok((c, n)),
            n => fail(
                Reason::InvalidTarget,
                j::o(vec![
                    ("want", j::s(what)),
                    ("found", n.as_deref().map_or(Json::Null, j::s)),
                    ("at", j::cell(c)),
                ]),
            ),
        };
    }
    let pos = cx.me().pos;
    let hit = cx.world(|w| {
        let reg = w.reg;
        find_states(
            w,
            pos,
            STATION_RANGE,
            &mut |_, s| pred(crate::skills::world::state_name(reg, s)),
            1,
            STATION_RANGE,
        )
    });
    match hit.first() {
        Some(f) => {
            let n = cx.world(|w| w.name_at(f.x, f.y, f.z).unwrap_or("").to_string());
            Ok(([f.x, f.y, f.z], n))
        }
        None => fail(
            Reason::NoStation,
            j::o(vec![
                ("want", j::s(what)),
                ("range", j::i(STATION_RANGE.into())),
            ]),
        ),
    }
}

/// mineflayer's `activateBlock(block)` on 1.21.1: `lookAt` the block's centre (not forced: the promise waits until the look has been sent),
/// then a block_place on its top face at the face centre and a swing. The look happens now; the rest is a job that runs once the look is
/// out (the 'move' after which the sent yaw is within 0.001 of the body's).
pub fn activate_block(bot: &mut Bot, cell: [i32; 3]) -> crate::skills::exec::Job {
    let body = &bot.act.body;
    let p = body.entity.pos;
    let target = [
        f64::from(cell[0]) + 0.5,
        f64::from(cell[1]) + 0.5,
        f64::from(cell[2]) + 0.5,
    ];
    let d = [
        target[0] - p[0],
        target[1] - (p[1] + body.eye_height),
        target[2] - p[2],
    ];
    let yaw = crate::act::jsmath::atan2(-d[0], -d[2]);
    let ground = (d[0] * d[0] + d[2] * d[2]).sqrt();
    let pitch = crate::act::jsmath::atan2(d[1], ground);
    let snap = *bot.act.body.last_sent();
    let changed = bot.look(yaw, pitch, false);
    let mut done = !changed;
    Box::new(move |bot: &mut Bot| {
        if !done {
            let b = &bot.act.body;
            let sent = b.last_sent_look().0.unwrap_or(0.0);
            if *b.last_sent() != snap && delta_yaw(b.entity.yaw, sent).abs() < 0.001 {
                done = true;
            } else {
                return false;
            }
        }
        bot.out.push(play_s::Packet::BlockPlace(play_s::BlockPlace {
            hand: 0,
            location: types::Position {
                x: cell[0],
                y: cell[1],
                z: cell[2],
            },
            direction: 1,
            cursor_x: 0.5,
            cursor_y: 0.5,
            cursor_z: 0.5,
            inside_block: false,
            sequence: 0,
        }));
        bot.swing_arm();
        true
    })
}

/// gui.js `openAt`: walk to the block, aim at it, open its screen (mineflayer's openContainer / openBlock / openFurnace: activateBlock,
/// then `windowOpen`).
pub async fn open_at(cx: &mut Ctx, cell: [i32; 3], name: &str) -> R<()> {
    approach_block(cx, cell, None, None).await?;
    aim_at_block(cx, cell, None, crate::act::inputs::Frame::default()).await?;
    cx.phase("open", vec![("block", j::s(name)), ("at", j::cell(cell))]);
    let opens0 = {
        let mut b = cx.bot();
        let opens0 = b.inv.window_opens;
        let job = activate_block(&mut b, cell);
        drop(b);
        cx.io.spawn(job);
        opens0
    };
    cx.during(
        move |cx| {
            if cx.bot().inv.window_opens > opens0 {
                Some(Ok(()))
            } else {
                None
            }
        },
        40.0,
        Reason::NotConfirmed,
    )
    .await
}

fn item_id(cx: &Ctx, name: &str) -> Option<i32> {
    cx.bot().inv.items.id(name)
}

fn at_of(a: &Json) -> Option<[i32; 3]> {
    Some([
        a.get("x").int()? as i32,
        a.get("y").int()? as i32,
        a.get("z").int()? as i32,
    ])
}

/// A window helper's promise run now (its packets out at once, as the native client resolves them): the error as gui.js reports it.
fn helper(r: Result<(), crate::client::inv::InvError>) -> R<()> {
    r.map_err(|e| {
        crate::skills::runner::err(
            Reason::NotConfirmed,
            j::o(vec![("error", j::s(&super::item::inv_message(&e)))]),
        )
    })
}

/// withdraw {item, count, x, y, z, partial?}
pub async fn withdraw(cx: &mut Ctx, a: &Json) -> R<Json> {
    let item = a.get("item").str().unwrap_or("").to_string();
    let mut n = a.get("count").int().unwrap_or(1);
    let partial = a.get("partial").bool().unwrap_or(false);
    let Some(id) = item_id(cx, &item) else {
        return fail(Reason::InvalidArgs, j::o(vec![("item", j::s(&item))]));
    };
    let (cell, name) = station(cx, is_container, at_of(a), "container")?;
    open_at(cx, cell, &name).await?;
    let want1 = n.min(1);
    let _ = cx
        .until_f(
            move |cx| in_container(&cx.bot(), id) >= want1,
            20.0,
            Reason::NotConfirmed,
            Default::default(),
        )
        .await;
    let there = in_container(&cx.bot(), id);
    if there < 1 || (there < n && !partial) {
        close_window(&mut cx.bot());
        return fail(
            Reason::MissingItem,
            j::o(vec![
                ("item", j::s(&item)),
                ("where", j::s("container")),
                ("want", j::i(n)),
                ("have", j::i(there)),
            ]),
        );
    }
    let want = n;
    n = n.min(there);
    let before = in_player(&cx.bot(), id);
    let mut ph = vec![("item", j::s(&item)), ("count", j::i(n))];
    if n < want {
        ph.push(("short", j::i(want - n)));
    }
    cx.phase("withdraw", ph);
    let r = {
        let mut b = cx.bot();
        b.inv_op(|inv, out| inv.withdraw(id, Some(n), out))
    };
    let mut once = Some(helper(r));
    cx.during(move |_| once.take(), 60.0, Reason::NotConfirmed)
        .await?;
    cx.until_f(
        move |cx| in_player(&cx.bot(), id) >= before + n,
        20.0,
        Reason::NotConfirmed,
        Default::default(),
    )
    .await?;
    close_window(&mut cx.bot());
    let mut out = vec![("item", j::s(&item)), ("moved", j::i(n))];
    if n < want {
        out.push(("short", j::i(want - n)));
    }
    Ok(j::o(out))
}

/// deposit {item, count, x, y, z}
pub async fn deposit(cx: &mut Ctx, a: &Json) -> R<Json> {
    let item = a.get("item").str().unwrap_or("").to_string();
    let n = a.get("count").int().unwrap_or(1);
    let Some(id) = item_id(cx, &item) else {
        return fail(Reason::InvalidArgs, j::o(vec![("item", j::s(&item))]));
    };
    let have = count(&cx.bot(), &item);
    if have < n {
        return fail(
            Reason::MissingItem,
            j::o(vec![
                ("item", j::s(&item)),
                ("want", j::i(n)),
                ("have", j::i(have)),
            ]),
        );
    }
    let (cell, name) = station(cx, is_container, at_of(a), "container")?;
    open_at(cx, cell, &name).await?;
    let c0 = in_container(&cx.bot(), id);
    cx.phase("deposit", vec![("item", j::s(&item)), ("count", j::i(n))]);
    let r = {
        let mut b = cx.bot();
        b.inv_op(|inv, out| inv.deposit(id, Some(n), out))
    };
    let mut once = Some(helper(r));
    cx.during(move |_| once.take(), 60.0, Reason::NotConfirmed)
        .await?;
    cx.until_f(
        move |cx| in_container(&cx.bot(), id) >= c0 + n,
        20.0,
        Reason::NotConfirmed,
        Default::default(),
    )
    .await?;
    close_window(&mut cx.bot());
    Ok(j::o(vec![("item", j::s(&item)), ("moved", j::i(n))]))
}

/// `bot.craft(recipe, 1, table)` as a job beside the command: the craft machine polled at every resume (after each run of packets, at its
/// 1 s deadline), the table activated when the machine asks for its screen. The result lands in the shared slot.
fn craft_job(
    recipe: CraftRecipe,
    table: Option<[i32; 3]>,
    slot: Arc<Mutex<Option<Result<(), String>>>>,
) -> crate::skills::exec::Job {
    let mut machine: Option<Craft> = None;
    let mut started = false;
    let mut activation: Option<crate::skills::exec::Job> = None;
    Box::new(move |bot: &mut Bot| {
        let set = |r: Result<(), String>| {
            if let Ok(mut s) = slot.lock() {
                *s = Some(r);
            }
        };
        if !started {
            started = true;
            match Craft::new(&recipe, table.is_some()) {
                Ok(m) => machine = Some(m),
                Err(e) => {
                    set(Err(e));
                    return true;
                }
            }
        }
        if let Some(act) = activation.as_mut() {
            if act(bot) {
                activation = None;
            }
        }
        let Some(m) = machine.as_mut() else {
            return true;
        };
        let now = bot.act.at.real;
        let st = m.poll(&mut bot.inv, now, &mut bot.out);
        match st {
            Step::Done(r) => {
                set(r);
                true
            }
            Step::Waiting(Wait::Open { .. }) => {
                if let (Some(c), true) = (table, activation.is_none()) {
                    activation = Some(activate_block(bot, c));
                }
                false
            }
            Step::Waiting(_) => false,
        }
    })
}

/// craft {item, count?, x?, y?, z?}
pub async fn craft(cx: &mut Ctx, a: &Json) -> R<Json> {
    let item = a.get("item").str().unwrap_or("").to_string();
    let n = a.get("count").int().unwrap_or(1);
    let at = at_of(a);
    let id = item_id(cx, &item);
    let all = id.map_or(0, |id| cx.bot().inv.recipes_all(id, true).len());
    let Some(id) = id.filter(|_| all > 0) else {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![
                ("item", j::s(&item)),
                ("why", j::s("no crafting recipe")),
            ]),
        );
    };
    let before = count(&cx.bot(), &item);
    let mut table: Option<[i32; 3]> = None;
    let mut recipe = if at.is_none() {
        cx.bot().inv.recipes_for(id, n, false).into_iter().next()
    } else {
        None
    };
    if recipe.is_none() {
        recipe = cx.bot().inv.recipes_for(id, n, true).into_iter().next();
        if recipe.is_none() {
            return fail(
                Reason::MissingMaterials,
                j::o(vec![("item", j::s(&item)), ("count", j::i(n))]),
            );
        }
        table = Some(station(cx, is_table, at, "crafting_table")?.0);
    }
    let Some(recipe) = recipe else {
        return fail(Reason::Internal, j::o(vec![]));
    };
    let per = recipe.result.1;
    let times = (n as f64 / per as f64).ceil() as i64;
    if let Some(c) = table {
        approach_block(cx, c, None, None).await?;
        aim_at_block(cx, c, None, crate::act::inputs::Frame::default()).await?;
    }
    for i in 0..times {
        cx.phase(
            "craft",
            vec![
                ("item", j::s(&item)),
                ("batch", j::i(i + 1)),
                ("of", j::i(times)),
                ("table", j::b(table.is_some())),
            ],
        );
        let c0 = count(&cx.bot(), &item);
        let slot: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
        // bot.craft runs its first step now (its first click goes out at once)
        let mut job = craft_job(recipe.clone(), table, slot.clone());
        let finished = job(&mut cx.bot());
        if !finished {
            cx.io.spawn(job);
        }
        let s2 = slot.clone();
        cx.during(
            move |_| {
                let r = s2.lock().ok()?.clone()?;
                Some(r.map_err(|e| {
                    crate::skills::runner::err(
                        Reason::NotConfirmed,
                        j::o(vec![(
                            "error",
                            j::s(&format!("Error: {e}").chars().take(200).collect::<String>()),
                        )]),
                    )
                }))
            },
            100.0,
            Reason::NotConfirmed,
        )
        .await?;
        let it = item.clone();
        cx.until_f(
            move |cx| count(&cx.bot(), &it) >= c0 + per,
            20.0,
            Reason::NotConfirmed,
            Default::default(),
        )
        .await?;
    }
    let made = count(&cx.bot(), &item) - before;
    Ok(j::o(vec![
        ("item", j::s(&item)),
        ("made", j::i(made)),
        ("table", j::b(table.is_some())),
    ]))
}

/// smelt {item, count?, x?, y?, z?}
pub async fn smelt(cx: &mut Ctx, a: &Json) -> R<Json> {
    let item = a.get("item").str().unwrap_or("").to_string();
    let n = a.get("count").int().unwrap_or(1);
    let Some(id) = item_id(cx, &item) else {
        return fail(Reason::InvalidArgs, j::o(vec![("item", j::s(&item))]));
    };
    let have = count(&cx.bot(), &item);
    if have < n {
        return fail(
            Reason::MissingItem,
            j::o(vec![
                ("item", j::s(&item)),
                ("want", j::i(n)),
                ("have", j::i(have)),
            ]),
        );
    }
    // fuel: one kind, enough for the batch, the fewest items first (stable on the inventory's order)
    let fuel = {
        let b = cx.bot();
        let mut fs: Vec<(String, i32, i64)> = b
            .inv
            .inventory
            .items()
            .iter()
            .filter(|(_, i)| *i.name != *item && fuel_value(&i.name) > 0.0)
            .map(|(_, i)| {
                (
                    i.name.to_string(),
                    i.id,
                    (n as f64 / fuel_value(&i.name)).ceil() as i64,
                )
            })
            .filter(|f| count(&b, &f.0) >= f.2)
            .collect();
        fs.sort_by_key(|f| f.2);
        fs.into_iter().next()
    };
    let Some((fname, fid, fneed)) = fuel else {
        return fail(
            Reason::MissingMaterials,
            j::o(vec![
                ("why", j::s("no fuel for the batch")),
                ("item", j::s(&item)),
                ("count", j::i(n)),
            ]),
        );
    };
    let (cell, name) = station(cx, is_furnace, at_of(a), "furnace")?;
    open_at(cx, cell, &name).await?;
    let out_slot = |b: &Bot| {
        b.inv
            .current
            .as_ref()
            .and_then(|w| w.slot(2))
            .map(|i| (i.id, i64::from(i.count), i.name.to_string()))
    };
    let out0 = out_slot(&cx.bot()).map_or(0, |o| o.1);
    cx.phase(
        "load",
        vec![("fuel", j::s(&fname)), ("fuel_count", j::i(fneed))],
    );
    let put = |cx: &Ctx, ty: i32, cnt: i64, dest: i64| {
        let mut b = cx.bot();
        b.inv_op(|inv, out| {
            let w = inv.active();
            let t = Transfer {
                window: Win::Active,
                item_type: ty,
                count: Some(cnt),
                source_start: w.inventory_start as i64,
                source_end: Some(w.inventory_end as i64),
                dest_start: dest,
                dest_end: Some(dest + 1),
            };
            inv.transfer(t, out)
        })
    };
    let mut once = Some(helper(put(cx, fid, fneed, 1)));
    cx.during(move |_| once.take(), 40.0, Reason::NotConfirmed)
        .await?;
    let mut once = Some(helper(put(cx, id, n, 0)));
    cx.during(move |_| once.take(), 40.0, Reason::NotConfirmed)
        .await?;
    cx.phase("wait_smelt", vec![("ticks_expected", j::i(200 * n))]);
    cx.until_f(
        move |cx| out_slot(&cx.bot()).map_or(0, |o| o.1) - out0 >= n,
        (200 * n + 200) as f64,
        Reason::NotConfirmed,
        Default::default(),
    )
    .await?;
    let Some((oid, _, oname)) = out_slot(&cx.bot()) else {
        return fail(Reason::NotConfirmed, j::o(vec![]));
    };
    let before = in_player(&cx.bot(), oid);
    cx.phase("take", vec![("item", j::s(&oname))]);
    let r = {
        let mut b = cx.bot();
        b.inv_op(|inv, out| inv.put_away(2, out))
    };
    let mut once = Some(helper(r));
    cx.during(move |_| once.take(), 40.0, Reason::NotConfirmed)
        .await?;
    cx.until_f(
        move |cx| in_player(&cx.bot(), oid) >= before + n,
        20.0,
        Reason::NotConfirmed,
        Default::default(),
    )
    .await?;
    let made = in_player(&cx.bot(), oid) - before;
    close_window(&mut cx.bot());
    Ok(j::o(vec![
        ("input", j::s(&item)),
        ("output", j::s(&oname)),
        ("made", j::i(made)),
        ("fuel", j::s(&fname)),
    ]))
}
