//! src/skills/commands/item.js: equip, eat, toss, and the hand helpers every command uses (`holdItem`, `holdOrFail`, `count`). Inputs: the
//! hotbar keys, number-key swaps and shift-clicks in the player's own inventory (window 0), the use button, Q and F.

use crate::act::inputs::{Drop, Frame};
use crate::bot::Bot;
use crate::client::inv::Item;
use crate::proto::json::Json;
use crate::skills::runner::{err, fail, j, Ctx, Reason, R};

/// Player inventory window (id 0) slots.
pub const HEAD: i64 = 5;
pub const CHEST: i64 = 6;
pub const LEGS: i64 = 7;
pub const FEET: i64 = 8;
pub const HOTBAR0: i64 = 36;
pub const OFF_HAND: i64 = 45;

/// Which stacks of a name count (`ok(item)` of the JS: any, or a fresh one, not the worn one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Any,
    NotWorn,
}

impl Pick {
    pub fn ok(self, bot: &Bot, rules: &crate::skills::options::Rules, it: &Item) -> bool {
        match self {
            Pick::Any => true,
            Pick::NotWorn => !worn(bot, rules, it),
        }
    }
}

/// options.js `isWorn` of a stack.
pub fn worn(bot: &Bot, rules: &crate::skills::options::Rules, it: &Item) -> bool {
    let max = bot
        .kit
        .reg
        .item_by_name(&it.name)
        .and_then(|d| d.max_durability);
    crate::skills::options::is_worn(&rules.opts, it, max)
}

/// item.js `count`: the stacks of `name` in the inventory range plus the off hand.
pub fn count(bot: &Bot, name: &str) -> i64 {
    let inv = &bot.inv.inventory;
    let n: i64 = inv
        .items()
        .iter()
        .filter(|(_, i)| &*i.name == name)
        .map(|(_, i)| i64::from(i.count))
        .sum();
    n + inv
        .slot(OFF_HAND)
        .filter(|i| &*i.name == name)
        .map_or(0, |i| i64::from(i.count))
}

/// item.js `resolveItemName`: "minecraft:stone" -> "stone"; a namespaced mod id kept when the registry knows it, else its bare part.
pub fn resolve_item_name(bot: &Bot, id: &str) -> String {
    let lower = id.to_lowercase();
    let s = lower
        .strip_prefix("minecraft:")
        .unwrap_or(&lower)
        .to_string();
    if bot.kit.reg.item_by_name(&s).is_some() || !s.contains(':') {
        return s;
    }
    let bare = &s[s.find(':').map_or(0, |i| i + 1)..];
    if bot.kit.reg.item_by_name(bare).is_some() {
        bare.to_string()
    } else {
        s
    }
}

/// item.js `slotOf`: the selected hotbar slot first, then the hotbar, then the main inventory; -1 when none.
pub fn slot_of(bot: &Bot, rules: &crate::skills::options::Rules, name: &str, ok: Pick) -> i64 {
    let s = &bot.inv.inventory;
    let is = |i: i64| {
        s.slot(i)
            .is_some_and(|it| &*it.name == name && ok.ok(bot, rules, it))
    };
    let sel = HOTBAR0 + i64::from(bot.inv.quick_bar.unwrap_or(0));
    if is(sel) {
        return sel;
    }
    for i in HOTBAR0..HOTBAR0 + 9 {
        if is(i) {
            return i;
        }
    }
    for i in 9..36 {
        if is(i) {
            return i;
        }
    }
    -1
}

/// `bot.heldItem?.name`
pub fn held_name(bot: &Bot) -> Option<String> {
    bot.inv.held().map(|i| i.name.to_string())
}

/// The name of a window-0 slot.
pub fn slot_name(bot: &Bot, slot: i64) -> Option<String> {
    bot.inv.inventory.slot(slot).map(|i| i.name.to_string())
}

/// item.js `click`: a click in the player's inventory (its packet now), its promise awaited while the clock ticks, then `settled`.
pub async fn click(
    cx: &mut Ctx,
    slot: i64,
    button: i64,
    mode: i64,
    settled: impl FnMut(&mut Ctx) -> bool + Send,
) -> R<()> {
    let r = cx.bot().click(slot as i16, button as i8, mode as i32);
    let r: R<()> = r.map(|_| ()).map_err(|e| {
        err(
            Reason::NotConfirmed,
            j::o(vec![("error", j::s(&inv_message(&e)))]),
        )
    });
    let mut once = Some(r);
    cx.during(move |_| once.take(), 20.0, Reason::NotConfirmed)
        .await?;
    cx.until_f(settled, 20.0, Reason::NotConfirmed, Frame::default())
        .await?;
    Ok(())
}

/// The message of a refused click as `String(error.message).slice(0, 200)`.
pub fn inv_message(e: &crate::client::inv::InvError) -> String {
    let s = match e {
        crate::client::inv::InvError::Failed(m) => m.clone(),
        other => format!("{other:?}"),
    };
    s.chars().take(200).collect()
}

/// item.js `holdItem`: a stack of `name` in the main hand (hotbar key, or a number-key swap into the hotbar first).
pub async fn hold_item(cx: &mut Ctx, name: &str, ok: Pick) -> R<()> {
    {
        let b = cx.bot();
        if b.inv
            .held()
            .is_some_and(|h| &*h.name == name && ok.ok(&b, &cx.rules, h))
        {
            return Ok(());
        }
    }
    let slot = slot_of(&cx.bot(), &cx.rules, name, ok);
    if slot < 0 {
        return fail(Reason::MissingItem, j::o(vec![("item", j::s(name))]));
    }
    if slot >= HOTBAR0 {
        cx.tick(Frame {
            hotbar: Some((slot - HOTBAR0) as i32),
            ..Frame::default()
        })
        .await?;
    } else {
        let hb = {
            let b = cx.bot();
            (0..9)
                .find(|&i| b.inv.inventory.slot(HOTBAR0 + i).is_none())
                .or(b.inv.quick_bar.map(i64::from))
        };
        cx.phase(
            "swap_to_hotbar",
            vec![
                ("from", j::i(slot)),
                ("hotbar", hb.map_or(Json::Null, j::i)),
            ],
        );
        let h = hb.unwrap_or(0);
        let name2 = name.to_string();
        click(cx, slot, h, 2, move |cx| {
            slot_name(&cx.bot(), HOTBAR0 + h).as_deref() == Some(&name2)
        })
        .await?;
        cx.tick(Frame {
            hotbar: hb.map(|v| v as i32),
            ..Frame::default()
        })
        .await?;
    }
    let name2 = name.to_string();
    cx.until_f(
        move |cx| {
            let b = cx.bot();
            b.inv
                .held()
                .is_some_and(|h| *h.name == *name2 && ok.ok(&b, &cx.rules, h))
        },
        10.0,
        Reason::NotConfirmed,
        Frame::default(),
    )
    .await?;
    Ok(())
}

/// item.js `holdOrFail`: atomic mode never swaps (a different item in the hand is the unmet precondition `need`); otherwise holdItem.
pub async fn hold_or_fail(cx: &mut Ctx, name: &str, ok: Pick, need: &str) -> R<()> {
    if !cx.atomic {
        return hold_item(cx, name, ok).await;
    }
    {
        let b = cx.bot();
        if b.inv
            .held()
            .is_some_and(|h| &*h.name == name && ok.ok(&b, &cx.rules, h))
        {
            return Ok(());
        }
    }
    fail(
        Reason::PreconditionFailed,
        j::o(vec![(
            "unmet",
            j::a(vec![j::o(vec![("need", j::s(need)), ("item", j::s(name))])]),
        )]),
    )
}

/// item.js ARMOR_SUFFIX
fn fits(dest: &str, item: &str) -> bool {
    match dest {
        "head" => {
            item.ends_with("_helmet")
                || item == "turtle_helmet"
                || item.ends_with("_head")
                || item == "carved_pumpkin"
        }
        "chest" => item.ends_with("_chestplate") || item == "elytra",
        "legs" => item.ends_with("_leggings"),
        "feet" => item.ends_with("_boots"),
        _ => false,
    }
}

/// equip {item, dest}
pub async fn equip(cx: &mut Ctx, a: &Json) -> R<Json> {
    let item = a.get("item").str().unwrap_or("").to_string();
    let dest = a.get("dest").str().unwrap_or("hand").to_string();
    if dest == "hand" {
        hold_item(cx, &item, Pick::Any).await?;
        let q = cx.bot().inv.quick_bar;
        return Ok(j::o(vec![(
            "slot",
            q.map_or(Json::Null, |v| j::i(v.into())),
        )]));
    }
    if dest == "off_hand" {
        if slot_name(&cx.bot(), OFF_HAND).as_deref() == Some(&item) {
            return Ok(j::o(vec![]));
        }
        hold_item(cx, &item, Pick::Any).await?;
        cx.phase("swap_hands", vec![]);
        cx.tick(Frame {
            swap: true,
            ..Frame::default()
        })
        .await?;
        let it = item.clone();
        cx.until_f(
            move |cx| slot_name(&cx.bot(), OFF_HAND).as_deref() == Some(&it),
            20.0,
            Reason::NotConfirmed,
            Frame::default(),
        )
        .await?;
        return Ok(j::o(vec![]));
    }
    if !fits(&dest, &item) {
        return fail(
            Reason::InvalidArgs,
            j::o(vec![
                ("item", j::s(&item)),
                ("dest", j::s(&dest)),
                ("why", j::s("item does not fit that slot")),
            ]),
        );
    }
    let target = match dest.as_str() {
        "head" => HEAD,
        "chest" => CHEST,
        "legs" => LEGS,
        _ => FEET,
    };
    if slot_name(&cx.bot(), target).as_deref() == Some(&item) {
        return Ok(j::o(vec![]));
    }
    let from = slot_of(&cx.bot(), &cx.rules, &item, Pick::Any);
    if from < 0 {
        return fail(Reason::MissingItem, j::o(vec![("item", j::s(&item))]));
    }
    let empty = cx.bot().inv.inventory.slot(target).is_none();
    let it = item.clone();
    if empty {
        cx.phase("shift_click", vec![("from", j::i(from))]);
        click(cx, from, 0, 1, move |cx| {
            slot_name(&cx.bot(), target).as_deref() == Some(&it)
        })
        .await?;
    } else {
        cx.phase("swap_armor", vec![("from", j::i(from))]);
        click(cx, from, 0, 0, move |cx| {
            cx.bot().inv.inventory.slot(from).is_none()
        })
        .await?;
        click(cx, target, 0, 0, move |cx| {
            slot_name(&cx.bot(), target).as_deref() == Some(&it)
        })
        .await?;
        click(cx, from, 0, 0, move |cx| {
            let b = cx.bot();
            b.inv.inventory.slot(from).is_some() && b.inv.inventory.selected.is_none()
        })
        .await?;
    }
    Ok(j::o(vec![]))
}

/// eat {item?}
pub async fn eat(cx: &mut Ctx, a: &Json) -> R<Json> {
    if cx.bot().session.state.food.is_some_and(|f| f >= 20) {
        return fail(
            Reason::InvalidTarget,
            j::o(vec![("why", j::s("not hungry (food 20)"))]),
        );
    }
    let name: Option<String> = match a.get("item").str() {
        Some(s) => Some(s.to_string()),
        None => {
            let b = cx.bot();
            let reg = &b.kit.reg;
            let pts = |n: &str| {
                reg.item_id(n)
                    .and_then(|id| reg.food(id))
                    .map(|f| f.food_points)
            };
            let mut foods: Vec<(String, f64)> = b
                .inv
                .inventory
                .items()
                .iter()
                .filter_map(|(_, i)| pts(&i.name).map(|p| (i.name.to_string(), p)))
                .collect();
            foods.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
            foods.first().map(|f| f.0.clone())
        }
    };
    let is_food = |cx: &Ctx, n: &str| {
        let b = cx.bot();
        b.kit
            .reg
            .item_id(n)
            .and_then(|id| b.kit.reg.food(id))
            .is_some()
    };
    let name = match name {
        Some(n) if is_food(cx, &n) => n,
        Some(n) => return fail(Reason::InvalidArgs, j::o(vec![("item", j::s(&n))])),
        None => return fail(Reason::MissingItem, j::o(vec![("item", j::s("food"))])),
    };
    hold_item(cx, &name, Pick::Any).await?;
    let (n0, f0) = {
        let b = cx.bot();
        (count(&b, &name), b.session.state.food)
    };
    cx.phase(
        "eat",
        vec![
            ("item", j::s(&name)),
            ("food", f0.map_or(Json::Null, |f| j::i(f.into()))),
        ],
    );
    let nm = name.clone();
    cx.until_f(
        move |cx| count(&cx.bot(), &nm) < n0,
        60.0,
        Reason::NotConfirmed,
        Frame {
            use_: true,
            pitch: Some(0.6),
            ..Frame::default()
        },
    )
    .await?;
    cx.tick(Frame::default()).await?;
    cx.until_f(
        move |cx| match (cx.bot().session.state.food, f0) {
            (Some(f), Some(f0)) => f > f0,
            _ => false,
        },
        20.0,
        Reason::NotConfirmed,
        Frame::default(),
    )
    .await?;
    let f1 = cx.bot().session.state.food;
    Ok(j::o(vec![
        ("item", j::s(&name)),
        (
            "food",
            j::a(vec![
                f0.map_or(Json::Null, |f| j::i(f.into())),
                f1.map_or(Json::Null, |f| j::i(f.into())),
            ]),
        ),
    ]))
}

/// toss {item, count}
pub async fn toss(cx: &mut Ctx, a: &Json) -> R<Json> {
    let item = a.get("item").str().unwrap_or("").to_string();
    let n = a.get("count").int().unwrap_or(1);
    let have = count(&cx.bot(), &item);
    if have < n {
        return fail(
            Reason::MissingItem,
            j::o(vec![
                ("item", j::s(&item)),
                ("have", j::i(have)),
                ("want", j::i(n)),
            ]),
        );
    }
    let target = have - n;
    cx.phase("toss", vec![("item", j::s(&item)), ("count", j::i(n))]);
    while count(&cx.bot(), &item) > target {
        hold_item(cx, &item, Pick::Any).await?;
        let (before, in_hand) = {
            let b = cx.bot();
            (
                count(&b, &item),
                b.inv.held().map_or(0, |h| i64::from(h.count)),
            )
        };
        let left = before - target;
        cx.phase(
            "drop",
            vec![("in_hand", j::i(in_hand)), ("left", j::i(left))],
        );
        cx.tick(Frame {
            drop: Some(if left >= in_hand {
                Drop::Stack
            } else {
                Drop::One
            }),
            ..Frame::default()
        })
        .await?;
        let it = item.clone();
        cx.until_f(
            move |cx| count(&cx.bot(), &it) < before,
            20.0,
            Reason::NotConfirmed,
            Frame::default(),
        )
        .await?;
    }
    let left = count(&cx.bot(), &item);
    Ok(j::o(vec![("item", j::s(&item)), ("left", j::i(left))]))
}
