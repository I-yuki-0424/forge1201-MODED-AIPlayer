//! L3 of `client::inv` against the JS on generated input (fixture: scripts/bot/inv_fixtures.js -> tests/fixtures/inv-1.21.1.jsonl.gz):
//! the name facts of every 1.21.1 item (menu.js factsOf), click sequences on random menus of every layout through the native Menu (menu.js's
//! JS rules; here aipcore::menu behind the marshalling of src/core/menu.js) with windows.js's changed slots, and mineflayer's strategies on the
//! native click (src/native/inventory/mineflayer.js over mineflayer 4.39's real plugins on a fake bot fed real packets): packets byte-equal,
//! errors, and the state after them.

use aipbot::client::inv::native::{diff, Menu};
use aipbot::client::inv::ops::{Transfer, Win};
use aipbot::client::inv::{contents, craft, item, InvError, Inventory, Item, ItemTable};
use aipbot::data::Registry;
use aipbot::proto::json::b64_decode;
use aipbot::proto::json::Json;
use aipbot::proto::v767::{play_c, play_s, V767};
use aipbot::proto::{Dir, Protocol, State};

fn parse(s: &str) -> Result<Json, String> {
    Json::parse(s).map_err(|e| format!("{e:?}"))
}
use std::sync::Arc;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/inv-1.21.1.jsonl.gz"
);

fn lines() -> Vec<Json> {
    let gz = std::fs::read(FIXTURE).expect("fixture");
    let raw = aipbot::zlib::gunzip(&gz).expect("gunzip");
    String::from_utf8(raw)
        .expect("utf8")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| parse(l).expect("json"))
        .collect()
}

fn table() -> Arc<ItemTable> {
    Arc::new(ItemTable::new(&Registry::vanilla()))
}

#[test]
fn facts_of_every_item_name() {
    let mut n = 0;
    for l in lines().iter().filter(|l| l.get("e").str() == Some("facts")) {
        for r in l.get("rows").items() {
            let name = r.at(0).str().unwrap_or("");
            let want = r.at(1).int().unwrap_or(-1);
            assert_eq!(i64::from(item::facts_of(name)), want, "facts of {name:?}");
            n += 1;
        }
    }
    assert!(n > 1300, "{n} names");
    eprintln!("facts: {n} names equal");
}

fn stack(j: &Json, t: &ItemTable) -> Option<Item> {
    let name = j.at(0).str()?;
    let id = t.id(name).unwrap_or(-1);
    let mut it = Item::new(id, j.at(1).int().unwrap_or(0) as i32, t);
    it.comp = Arc::from(j.at(2).str().unwrap_or(""));
    Some(it)
}
fn enc(s: &Option<Item>) -> String {
    match s {
        Some(s) if s.count > 0 => format!("{}x{}{}", s.name, s.count, s.comp),
        _ => "-".into(),
    }
}
fn encj(j: &Json) -> String {
    match j.at(0).str() {
        Some(n) => format!(
            "{}x{}{}",
            n,
            j.at(1).int().unwrap_or(0),
            j.at(2).str().unwrap_or("")
        ),
        None => "-".into(),
    }
}

#[test]
fn menu_clicks_equal_menu_js() {
    let t = table();
    let (mut menus, mut clicks) = (0, 0);
    for l in lines().iter().filter(|l| l.get("e").str() == Some("menu")) {
        let ty = l.get("type").str().unwrap_or("");
        let mut m = Menu::new(ty).unwrap_or_else(|| panic!("layout {ty}"));
        assert_eq!(m.size(), l.get("slots").items().len(), "{ty} size");
        m.slots = l
            .get("slots")
            .items()
            .iter()
            .map(|j| stack(j, &t))
            .collect();
        m.carried = stack(l.get("carried"), &t);
        m.offhand = stack(l.get("offhand"), &t);
        menus += 1;
        for (k, st) in l.get("steps").items().iter().enumerate() {
            let c = st.get("c");
            let (s, b, md) = (
                c.at(0).int().unwrap_or(0),
                c.at(1).int().unwrap_or(0),
                c.at(2).int().unwrap_or(0),
            );
            let before = m.slots.clone();
            let drops = m.click(s, b, md, &t);
            let changed = diff(&before, &m.slots);
            let ctx = format!("menu {menus} {ty} step {k} click ({s},{b},{md})");
            let want: Vec<String> = st.get("slots").items().iter().map(encj).collect();
            let mine: Vec<String> = m.slots.iter().map(enc).collect();
            assert_eq!(mine, want, "{ctx}: slots");
            assert_eq!(enc(&m.carried), encj(st.get("carried")), "{ctx}: carried");
            assert_eq!(enc(&m.offhand), encj(st.get("offhand")), "{ctx}: off hand");
            let qc: Vec<i64> = st
                .get("qc")
                .items()
                .iter()
                .map(|x| x.int().unwrap_or(-9))
                .collect();
            let mut mq = vec![m.qc_status, m.qc_type];
            mq.extend(&m.qc_slots);
            assert_eq!(mq, qc, "{ctx}: drag state");
            let dw: Vec<String> = st.get("drops").items().iter().map(encj).collect();
            let dm: Vec<String> = drops.iter().map(|d| enc(&Some(d.clone()))).collect();
            assert_eq!(dm, dw, "{ctx}: drops");
            let cw: Vec<usize> = st
                .get("changed")
                .items()
                .iter()
                .map(|x| x.int().unwrap_or(-1) as usize)
                .collect();
            assert_eq!(changed, cw, "{ctx}: changed slots");
            clicks += 1;
        }
    }
    assert!(menus > 1000);
    eprintln!("menu: {menus} menus, {clicks} clicks equal");
}

/// The id of a clientbound play packet by its name (the fixture keeps names and bodies).
fn decode_c(name: &str, body: &[u8]) -> play_c::Packet {
    for id in 0..200 {
        if let Ok(aipbot::proto::v767::Packet::PlayC(p)) =
            V767::decode(State::Play, Dir::ToClient, id, body)
        {
            if p.name() == name {
                return p;
            }
        }
    }
    panic!("no {name}");
}

fn run_op(
    inv: &mut Inventory,
    op: &str,
    a: &Json,
    out: &mut Vec<play_s::Packet>,
) -> Result<(), InvError> {
    let i = |k: usize| a.at(k).int().unwrap_or(0);
    let cnt = |k: usize| a.at(k).int();
    match op {
        "withdraw" => inv.withdraw(i(0) as i32, cnt(1), out),
        "deposit" => inv.deposit(i(0) as i32, cnt(1), out),
        "transfer" => {
            let g = |k: &str| a.get(k).int();
            inv.transfer(
                Transfer {
                    window: Win::Active,
                    item_type: g("itemType").unwrap_or(0) as i32,
                    count: g("count"),
                    source_start: g("sourceStart").unwrap_or(0),
                    source_end: g("sourceEnd"),
                    dest_start: g("destStart").unwrap_or(0),
                    dest_end: g("destEnd"),
                },
                out,
            )
        }
        "putAway" => inv.put_away(i(0), out),
        "moveSlotItem" => inv.move_slot_item(i(0), i(1), out),
        "clickWindow" => inv.click_into(i(0), i(1) as i8, i(2) as i32, out),
        "tossStack" => inv.toss_stack(i(0), out),
        "toss" => inv.toss(i(0) as i32, cnt(1), out),
        "equip" => inv.equip(i(0), a.at(1).str().unwrap_or(""), out),
        "unequip" => inv.unequip(a.at(0).str().unwrap_or(""), out),
        "setQuickBarSlot" => inv.select_into(i(0), out),
        o => panic!("op {o}"),
    }
}

#[test]
fn strategies_equal_mineflayer_on_the_native_click() {
    let t = table();
    let (mut n, mut with_err, mut packets) = (0, 0, 0);
    let mut by_op: std::collections::BTreeMap<String, u32> = Default::default();
    for l in lines().iter().filter(|l| l.get("e").str() == Some("op")) {
        let mut inv = Inventory::with_table(t.clone());
        for p in l.get("pre").items() {
            let body = b64_decode(p.at(1).str().unwrap_or("")).expect("b64");
            let _ = inv.packet(&decode_c(p.at(0).str().unwrap_or(""), &body));
        }
        let op = l.get("op").str().unwrap_or("");
        let ctx = format!(
            "op #{} {op} {:?}",
            l.get("n").int().unwrap_or(-1),
            l.get("args")
        );
        let mut out = Vec::new();
        let r = run_op(&mut inv, op, l.get("args"), &mut out);
        let werr = l.get("err").str();
        match (&r, werr) {
            (Ok(()), None) => {}
            (Err(InvError::Failed(m)), Some(w)) => {
                if !(m.starts_with("AssertionError") || m.starts_with("TypeError")) {
                    assert_eq!(m, w, "{ctx}: error");
                }
                with_err += 1;
            }
            _ => panic!("{ctx}: result {r:?}, JS error {werr:?}"),
        }
        let want = l.get("out").items();
        let mine: Vec<(String, String)> = out
            .iter()
            .map(|p| {
                let mut w = Vec::new();
                p.write(&mut w);
                (p.name().to_string(), aipbot::proto::json::b64_encode(&w))
            })
            .collect();
        let wantv: Vec<(String, String)> = want
            .iter()
            .map(|p| {
                (
                    p.at(0).str().unwrap_or("").to_string(),
                    p.at(1).str().unwrap_or("").to_string(),
                )
            })
            .collect();
        assert_eq!(mine, wantv, "{ctx}: packets");
        packets += mine.len();
        let after = l.get("after");
        let rows: Vec<(i64, String, i64)> = after
            .get("rows")
            .items()
            .iter()
            .map(|r| {
                (
                    r.at(0).int().unwrap_or(-1),
                    r.at(1).str().unwrap_or("").to_string(),
                    r.at(2).int().unwrap_or(0),
                )
            })
            .collect();
        let mrows: Vec<(i64, String, i64)> = inv
            .rows()
            .into_iter()
            .map(|(i, nm, c)| (i, nm.to_string(), c))
            .collect();
        assert_eq!(mrows, rows, "{ctx}: rows");
        assert_eq!(
            inv.quick_bar.map(i64::from),
            after.get("quick").int(),
            "{ctx}: quickBarSlot"
        );
        let win = after.get("win");
        let ww = win
            .at(0)
            .int()
            .map(|id| (id, win.at(1).str().unwrap_or("").to_string()));
        assert_eq!(
            inv.window().map(|(i, k)| (i64::from(i), k.to_string())),
            ww,
            "{ctx}: window"
        );
        let sel = after.get("sel");
        let ws = sel
            .at(0)
            .str()
            .map(|nm| (nm.to_string(), sel.at(1).int().unwrap_or(0)));
        assert_eq!(
            inv.active()
                .selected
                .as_ref()
                .map(|s| (s.name.to_string(), i64::from(s.count))),
            ws,
            "{ctx}: cursor"
        );
        n += 1;
        *by_op.entry(op.to_string()).or_default() += 1;
    }
    assert!(n > 2000);
    eprintln!("strategies: {n} ops ({with_err} with an error), {packets} packets equal; {by_op:?}");
}

fn goals(j: &Json) -> Vec<contents::Goal> {
    j.items()
        .iter()
        .map(|g| contents::Goal {
            slot: g.get("slot").int().unwrap_or(-1),
            item: g.get("item").str().unwrap_or("").to_string(),
            count: g.get("count").int().unwrap_or(0),
            comp: g.get("comp").str().unwrap_or("").to_string(),
        })
        .collect()
}

#[test]
fn contents_plans_equal_contents_js() {
    let t = table();
    let mut n = 0;
    let mut clicks = 0;
    for l in lines()
        .iter()
        .filter(|l| l.get("e").str() == Some("contents"))
    {
        let ty = l.get("type").str().unwrap_or("");
        let mut m = Menu::new(ty).unwrap_or_else(|| panic!("layout {ty}"));
        m.slots = l
            .get("slots")
            .items()
            .iter()
            .map(|j| stack(j, &t))
            .collect();
        m.carried = stack(l.get("carried"), &t);
        let goal = goals(l.get("goal"));
        let exact = l.get("exact").bool().unwrap_or(false);
        let p = contents::plan_clicks(&m, &goal, exact, &t);
        let ctx = format!("contents #{n} {ty} goal {goal:?} exact {exact}");
        let wc: Vec<(i64, i64, i64)> = l
            .get("clicks")
            .items()
            .iter()
            .map(|c| {
                (
                    c.at(0).int().unwrap_or(0),
                    c.at(1).int().unwrap_or(0),
                    c.at(2).int().unwrap_or(0),
                )
            })
            .collect();
        assert_eq!(p.clicks, wc, "{ctx}: clicks");
        let we: Vec<String> = l.get("end").items().iter().map(encj).collect();
        assert_eq!(
            p.menu.slots.iter().map(enc).collect::<Vec<_>>(),
            we,
            "{ctx}: end state"
        );
        assert_eq!(
            enc(&p.menu.carried),
            encj(l.get("endCarried")),
            "{ctx}: end carried"
        );
        assert_eq!(
            p.no_room,
            l.get("noRoom").bool().unwrap_or(false),
            "{ctx}: noRoom"
        );
        let wm: Vec<(String, i64, Option<String>)> = l
            .get("missing")
            .items()
            .iter()
            .map(|x| {
                (
                    x.get("item").str().unwrap_or("").to_string(),
                    x.get("need").int().unwrap_or(0),
                    x.get("why").str().map(str::to_string),
                )
            })
            .collect();
        let mm: Vec<(String, i64, Option<String>)> = p
            .missing
            .iter()
            .map(|x| (x.item.clone(), x.need, x.why.map(str::to_string)))
            .collect();
        assert_eq!(mm, wm, "{ctx}: missing");
        let wcmp: Vec<contents::Diff> = l
            .get("compare")
            .items()
            .iter()
            .map(|d| {
                let w = d.get("want");
                let h = d.get("have");
                (
                    d.get("slot").int().unwrap_or(-1),
                    w.get("item")
                        .str()
                        .map(|i| (i.to_string(), w.get("count").int().unwrap_or(0))),
                    h.get("item").str().map(|i| {
                        (
                            i.to_string(),
                            h.get("count").int().unwrap_or(0),
                            h.get("comp").str().unwrap_or("").to_string(),
                        )
                    }),
                )
            })
            .collect();
        assert_eq!(
            contents::compare(&p.menu, &goal, exact),
            wcmp,
            "{ctx}: compare"
        );
        clicks += p.clicks.len();
        n += 1;
    }
    assert!(n >= 500);
    eprintln!("contents: {n} plans, {clicks} planned clicks equal");
}

#[test]
fn signals_equal_contents_js() {
    let t = table();
    let l = lines()
        .into_iter()
        .find(|l| l.get("e").str() == Some("signal"))
        .expect("signal record");
    let mut n = 0;
    for s in l.get("sig").items() {
        let rows: Vec<(String, i64)> = s
            .at(0)
            .items()
            .iter()
            .map(|r| {
                (
                    r.at(0).str().unwrap_or("").to_string(),
                    r.at(1).int().unwrap_or(0),
                )
            })
            .collect();
        let rr: Vec<(&str, i64)> = rows.iter().map(|(a, b)| (a.as_str(), *b)).collect();
        let size = s.at(1).int().unwrap_or(1) as usize;
        assert_eq!(
            contents::signal_of(&rr, size, |it| t.max_stack(it)),
            s.at(2).int().unwrap_or(-1),
            "signal of {rows:?} in {size}"
        );
        n += 1;
    }
    for c in l.get("cfs").items() {
        let (size, ms, st) = (
            c.at(0).int().unwrap_or(0) as usize,
            c.at(1).int().unwrap_or(0),
            c.at(2).int().unwrap_or(0),
        );
        let r = contents::contents_for_signal(size, "dirt", ms, st);
        match (c.at(3).str(), r) {
            (Some(msg), Err(e)) => assert_eq!(e, msg),
            (None, Ok(v)) => {
                let w: Vec<(i64, i64)> = c
                    .at(3)
                    .items()
                    .iter()
                    .map(|x| (x.at(0).int().unwrap_or(-1), x.at(1).int().unwrap_or(-1)))
                    .collect();
                assert_eq!(
                    v.iter().map(|g| (g.slot, g.count)).collect::<Vec<_>>(),
                    w,
                    "contentsForSignal {size} {ms} {st}"
                );
            }
            (w, r) => panic!("contentsForSignal {size} {ms} {st}: JS {w:?}, mine {r:?}"),
        }
        n += 1;
    }
    eprintln!("signals: {n} equal");
}

fn recipe_key(r: &craft::CraftRecipe) -> String {
    let shape = r.in_shape.as_ref().map_or("null".to_string(), |s| {
        format!(
            "[{}]",
            s.iter()
                .map(|row| format!(
                    "[{}]",
                    row.iter()
                        .map(|c| c.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                ))
                .collect::<Vec<_>>()
                .join(",")
        )
    });
    let ing = r.ingredients.as_ref().map_or("null".to_string(), |i| {
        format!(
            "[{}]",
            i.iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(",")
        )
    });
    format!("[{},{shape},{ing}]", r.result.1)
}

/// mineflayer's craft plugin on the native click (scripts/bot/inv_fixtures.js `oneCraft`): recipesFor / recipesAll lists, and bot.craft against
/// a scripted server: every packet byte-equal in order, the waits resolved where JS resumed (end of a server macrotask, or the 1 s timer), the
/// error and the state after it.
#[test]
fn crafts_equal_mineflayer_craft() {
    let t = table();
    let (mut n, mut ran, mut errs, mut packets, mut timers) = (0, 0, 0, 0, 0);
    for l in lines().iter().filter(|l| l.get("e").str() == Some("craft")) {
        let mut inv = Inventory::with_table(t.clone());
        for p in l.get("pre").items() {
            let body = b64_decode(p.at(1).str().unwrap_or("")).expect("b64");
            let _ = inv.packet(&decode_c(p.at(0).str().unwrap_or(""), &body));
        }
        let item = t.id(l.get("item").str().unwrap_or("")).expect("item");
        let cnt = l.get("count").int().unwrap_or(1);
        let ctx = format!(
            "craft #{} {:?} x{cnt}",
            l.get("n").int().unwrap_or(-1),
            l.get("item").str()
        );
        let keys = |v: Vec<craft::CraftRecipe>| v.iter().map(recipe_key).collect::<Vec<_>>();
        let want = |k: &str| {
            l.get("lists")
                .get(k)
                .items()
                .iter()
                .map(|x| x.str().unwrap_or("").to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(inv.recipes_for(item, cnt, false)),
            want("noTable"),
            "{ctx}: recipesFor without a table"
        );
        assert_eq!(
            keys(inv.recipes_for(item, cnt, true)),
            want("table"),
            "{ctx}: recipesFor with a table"
        );
        assert_eq!(
            keys(inv.recipes_all(item, true)),
            want("all"),
            "{ctx}: recipesAll"
        );
        n += 1;
        let Some(rk) = l.get("recipe").str() else {
            continue;
        };
        let recipe = inv
            .recipes_all(item, true)
            .into_iter()
            .find(|r| recipe_key(r) == rk)
            .expect("recipe");
        let table = l.get("table").bool().unwrap_or(false);
        let werr = l.get("err").str();
        let mut m = match craft::Craft::new(&recipe, table) {
            Ok(m) => m,
            Err(_) => {
                assert!(werr.is_some(), "{ctx}: mine refuses the recipe, JS crafted");
                errs += 1;
                continue;
            }
        };
        ran += 1;
        let mut queue: std::collections::VecDeque<play_s::Packet> = Default::default();
        let mut clicks = 0i64;
        let mut now = 0.0;
        let mut step;
        let poll = |m: &mut craft::Craft,
                    inv: &mut Inventory,
                    now: f64,
                    queue: &mut std::collections::VecDeque<play_s::Packet>,
                    clicks: &mut i64| {
            let mut out = Vec::new();
            let s = m.poll(inv, now, &mut out);
            *clicks += out
                .iter()
                .filter(|p| matches!(p, play_s::Packet::WindowClick(_)))
                .count() as i64;
            queue.extend(out);
            s
        };
        step = poll(&mut m, &mut inv, now, &mut queue, &mut clicks);
        for (k, e) in l.get("timeline").items().iter().enumerate() {
            match e.at(0).str().unwrap_or("") {
                "out" => {
                    let p = queue.pop_front().unwrap_or_else(|| {
                        panic!(
                            "{ctx}: event {k}: JS wrote {:?}, mine nothing (state {step:?})",
                            e.at(1).str()
                        )
                    });
                    let mut w = Vec::new();
                    p.write(&mut w);
                    assert_eq!(
                        (p.name(), aipbot::proto::json::b64_encode(&w)),
                        (
                            e.at(1).str().unwrap_or(""),
                            e.at(2).str().unwrap_or("").to_string()
                        ),
                        "{ctx}: event {k}: packet (mine {})",
                        p.to_json()
                    );
                    packets += 1;
                }
                "in" => {
                    let body = b64_decode(e.at(2).str().unwrap_or("")).expect("b64");
                    let _ = inv.packet(&decode_c(e.at(1).str().unwrap_or(""), &body));
                }
                "batch" => step = poll(&mut m, &mut inv, now, &mut queue, &mut clicks),
                "timer" => {
                    if let craft::Step::Waiting(craft::Wait::Slot0 { deadline, .. }) = step {
                        if e.at(1).int() == Some(clicks) {
                            now = deadline;
                            timers += 1;
                            step = poll(&mut m, &mut inv, now, &mut queue, &mut clicks);
                        }
                    }
                }
                o => panic!("{ctx}: event {o}"),
            }
        }
        assert!(queue.is_empty(), "{ctx}: mine sent more: {queue:?}");
        match (&step, werr) {
            (craft::Step::Done(Ok(())), None) => {}
            (craft::Step::Done(Err(_)), Some(_)) => errs += 1,
            (s, w) => panic!("{ctx}: mine {s:?}, JS error {w:?}"),
        }
        let after = l.get("after");
        let rows: Vec<(i64, String, i64)> = after
            .get("rows")
            .items()
            .iter()
            .map(|r| {
                (
                    r.at(0).int().unwrap_or(-1),
                    r.at(1).str().unwrap_or("").to_string(),
                    r.at(2).int().unwrap_or(0),
                )
            })
            .collect();
        let mrows: Vec<(i64, String, i64)> = inv
            .rows()
            .into_iter()
            .map(|(i, nm, c)| (i, nm.to_string(), c))
            .collect();
        assert_eq!(mrows, rows, "{ctx}: rows");
        let win = after.get("win");
        let ww = win
            .at(0)
            .int()
            .map(|id| (id, win.at(1).str().unwrap_or("").to_string()));
        assert_eq!(
            inv.window().map(|(i, k)| (i64::from(i), k.to_string())),
            ww,
            "{ctx}: window"
        );
        let sel = after.get("sel");
        let ws = sel
            .at(0)
            .str()
            .map(|nm| (nm.to_string(), sel.at(1).int().unwrap_or(0)));
        assert_eq!(
            inv.active()
                .selected
                .as_ref()
                .map(|s| (s.name.to_string(), i64::from(s.count))),
            ws,
            "{ctx}: cursor"
        );
    }
    assert!(n >= 300);
    eprintln!("crafts: {n} recipe lists equal; {ran} crafts run ({errs} with an error), {packets} packets equal, {timers} 1 s timeouts");
}
