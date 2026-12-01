//! L3 of `client::inv` against the JS on generated input (fixture: scripts/bot/inv_fixtures.js -> tests/fixtures/inv-1.21.1.jsonl.gz):
//! the name facts of every 1.21.1 item (menu.js factsOf), click sequences on random menus of every layout through the native Menu (menu.js's
//! JS rules; here aipcore::menu behind the marshalling of src/core/menu.js) with windows.js's changed slots, and mineflayer's strategies on the
//! native click (src/native/inventory/mineflayer.js over mineflayer 4.39's real plugins on a fake bot fed real packets): packets byte-equal,
//! errors, and the state after them.

use aipbot::client::inv::native::{diff, Menu};
use aipbot::client::inv::ops::{Transfer, Win};
use aipbot::client::inv::{item, InvError, Inventory, Item, ItemTable};
use aipbot::data::Registry;
use aipbot::proto::json::b64_decode;
use aipbot::proto::v767::{play_c, play_s, V767};
use aipbot::proto::{Dir, Protocol, State};
use aipbot::rec::json::{parse, Json};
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
        for r in l.get("rows").arr() {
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
        assert_eq!(m.size(), l.get("slots").arr().len(), "{ty} size");
        m.slots = l.get("slots").arr().iter().map(|j| stack(j, &t)).collect();
        m.carried = stack(l.get("carried"), &t);
        m.offhand = stack(l.get("offhand"), &t);
        menus += 1;
        for (k, st) in l.get("steps").arr().iter().enumerate() {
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
            let want: Vec<String> = st.get("slots").arr().iter().map(encj).collect();
            let mine: Vec<String> = m.slots.iter().map(enc).collect();
            assert_eq!(mine, want, "{ctx}: slots");
            assert_eq!(enc(&m.carried), encj(st.get("carried")), "{ctx}: carried");
            assert_eq!(enc(&m.offhand), encj(st.get("offhand")), "{ctx}: off hand");
            let qc: Vec<i64> = st
                .get("qc")
                .arr()
                .iter()
                .map(|x| x.int().unwrap_or(-9))
                .collect();
            let mut mq = vec![m.qc_status, m.qc_type];
            mq.extend(&m.qc_slots);
            assert_eq!(mq, qc, "{ctx}: drag state");
            let dw: Vec<String> = st.get("drops").arr().iter().map(encj).collect();
            let dm: Vec<String> = drops.iter().map(|d| enc(&Some(d.clone()))).collect();
            assert_eq!(dm, dw, "{ctx}: drops");
            let cw: Vec<usize> = st
                .get("changed")
                .arr()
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
        for p in l.get("pre").arr() {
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
        let want = l.get("out").arr();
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
            .arr()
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
