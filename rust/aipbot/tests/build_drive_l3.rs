//! L3 parity of rust/aipbot/src/build/drive/pure.rs with src/build/drive.js: the cases of scripts/bot/build_drive_fixtures.js (underBody, bodyIn,
//! underCrew, holdsFluid, lavaWithin, shutsInAt, closesIn, holds, keepRubble, needsFor, materials, outOfStock) replayed and compared exactly.

mod work_common;

use aipbot::build::drive::pure::{self, Bx, HoldKind, KeepRubble, Look, Seen, StockIn};
use aipbot::build::state::St;
use aipbot::proto::json::Json;
use aipbot::work::ordmap::{Counts, OrdMap};
use std::collections::{HashMap, HashSet};
use work_common::{fixture, s};

type C3 = (i32, i32, i32);
struct W(HashMap<C3, Seen>);
impl Look for W {
    fn look(&mut self, x: i32, y: i32, z: i32) -> Option<Seen> {
        if x == 9 && z == 9 {
            return None;
        }
        Some(self.0.get(&(x, y, z)).cloned().unwrap_or(Seen {
            st: St::new("air", Vec::new()),
            empty: true,
        }))
    }
}
fn n(j: &Json) -> f64 {
    j.num().unwrap_or(f64::NAN)
}
fn c3(j: &Json) -> C3 {
    (n(j.at(0)) as i32, n(j.at(1)) as i32, n(j.at(2)) as i32)
}
fn p3(j: &Json) -> [f64; 3] {
    [n(j.at(0)), n(j.at(1)), n(j.at(2))]
}
fn props(j: &Json) -> Vec<(String, String)> {
    j.items().iter().map(|e| (s(e.at(0)), s(e.at(1)))).collect()
}
fn world(j: &Json) -> W {
    let mut m = HashMap::new();
    for e in j.items() {
        let k = s(e.at(0));
        let v: Vec<i32> = k.split(',').map(|x| x.parse().unwrap()).collect();
        m.insert(
            (v[0], v[1], v[2]),
            Seen {
                st: St::new(&s(e.at(1)), props(e.at(2))),
                empty: s(e.at(3)) == "empty",
            },
        );
    }
    W(m)
}
fn counts(j: &Json) -> Counts {
    j.items().iter().map(|e| (s(e.at(0)), n(e.at(1)))).collect()
}
fn ord(j: &Json) -> OrdMap<String, f64> {
    let mut o = OrdMap::new();
    for e in j.items() {
        o.set(s(e.at(0)), n(e.at(1)));
    }
    o
}
fn strs(j: &Json) -> Vec<String> {
    j.items().iter().map(s).collect()
}
fn b(j: &Json) -> bool {
    j.bool().unwrap_or(false)
}

#[test]
fn drive_pure_parity() {
    let fx = fixture("build_drive.json.gz");
    let mut checks = 0usize;
    let mut bad: Vec<String> = Vec::new();
    let mut eq = |what: &str, i: usize, a: String, b: String| {
        checks += 1;
        if a != b && bad.len() < 30 {
            bad.push(format!("case {i} {what}: rust {a} js {b}"));
        }
    };
    for (i, c) in fx.get("cases").items().iter().enumerate() {
        if c.has("underBody") {
            let mut w = world(c.get("w"));
            let pos = if c.get("pos").is_null() {
                None
            } else {
                Some(p3(c.get("pos")))
            };
            let ps: Vec<[f64; 3]> = c.get("players").items().iter().map(p3).collect();
            let members: HashSet<String> = strs(c.get("members")).into_iter().collect();
            let cc = c3(c.get("c"));
            let f = c3(c.get("f"));
            eq(
                "underBody",
                i,
                pure::under_body(pos, cc).to_string(),
                b(c.get("underBody")).to_string(),
            );
            let mut bodies = ps.clone();
            if let Some(p) = pos {
                bodies.push(p);
            }
            eq(
                "bodyIn",
                i,
                pure::body_in(&bodies, cc).to_string(),
                b(c.get("bodyIn")).to_string(),
            );
            let crew: Vec<[f64; 3]> = ps
                .iter()
                .enumerate()
                .filter(|(k, _)| members.contains(&format!("b{k}")))
                .map(|(_, p)| *p)
                .collect();
            eq(
                "underCrew",
                i,
                pure::under_crew(&crew, cc.0, cc.1, cc.2).to_string(),
                b(c.get("underCrew")).to_string(),
            );
            eq(
                "holdsFluid",
                i,
                pure::holds_fluid(&mut w, cc.0, cc.1, cc.2).to_string(),
                b(c.get("holdsFluid")).to_string(),
            );
            eq(
                "lava1",
                i,
                pure::lava_within(&mut w, cc, 1).to_string(),
                b(c.get("lava1")).to_string(),
            );
            eq(
                "lava2",
                i,
                pure::lava_within(&mut w, cc, 2).to_string(),
                b(c.get("lava2")).to_string(),
            );
            eq(
                "shutsInAt",
                i,
                pure::shuts_in_at(&mut w, f, cc).to_string(),
                b(c.get("shuts")).to_string(),
            );
        } else if c.has("closes") {
            let mut w = world(c.get("w"));
            let bx = c.get("box");
            let bx = Bx {
                x: n(bx.at(0)) as i32,
                y: n(bx.at(1)) as i32,
                z: n(bx.at(2)) as i32,
                sx: n(bx.at(3)) as i32,
                sy: n(bx.at(4)) as i32,
                sz: n(bx.at(5)) as i32,
            };
            let pos = p3(c.get("pos"));
            let me = (
                pos[0].floor() as i32,
                (pos[1] + 0.16).floor() as i32,
                pos[2].floor() as i32,
            );
            let ps: Vec<[f64; 3]> = c.get("players").items().iter().map(p3).collect();
            let r = pure::closes_in(&mut w, bx, me, &ps, c3(c.get("c")));
            eq("closesIn", i, r.to_string(), b(c.get("out")).to_string());
        } else if c.has("holds") {
            let mut w = world(c.get("w"));
            let cc = c3(c.get("c"));
            let kind = s(c.get("kind"));
            let portal = if c.get("portal").is_null() {
                None
            } else {
                Some(c3(c.get("portal")))
            };
            let k = match kind.as_str() {
                "seal" | "fill" => HoldKind::SealFill,
                "clear" | "untemp" => HoldKind::ClearUntemp,
                "scaffold" => HoldKind::Scaffold,
                "ignite" if portal.is_some() => HoldKind::Portal(portal.unwrap()),
                _ => HoldKind::Want,
            };
            let h = w.look(cc.0, cc.1, cc.2).map(|x| x.st);
            let pt = portal.and_then(|p| w.look(p.0, p.1, p.2)).map(|x| x.st);
            let want = St::new(&s(c.get("want").at(0)), props(c.get("want").at(1)));
            let (ok, why) = pure::holds(k, h.as_ref(), pt.as_ref(), &want);
            eq(
                "holds",
                i,
                format!("{ok} {}", why.unwrap_or_else(|| "null".into())),
                format!("{} {}", b(c.get("ok")), s(c.get("why"))),
            );
        } else if c.has("keep") {
            let kinds: Vec<String> = aipbot::build::supply::TEMPS
                .iter()
                .map(|x| x.to_string())
                .collect();
            let mut k = KeepRubble::new(
                kinds,
                strs(c.get("items")).into_iter().collect(),
                strs(c.get("available")).into_iter().collect(),
            );
            let got: Vec<bool> = c
                .get("seq")
                .items()
                .iter()
                .map(|e| k.keep(&s(e.at(0)), n(e.at(1))))
                .collect();
            let want: Vec<bool> = c.get("out").items().iter().map(b).collect();
            eq("keepRubble", i, format!("{got:?}"), format!("{want:?}"));
        } else if c.has("needs") {
            // retired (TASK-097, U3a): needsFor has no crew share and no out-of timers any more, so the JS rows no longer apply; the
            // bill, the pack sizing and the stock index are tested below
        } else if c.has("mat") {
            let sup = ord(c.get("totals"));
            let left = strs(c.get("left"));
            let packs: Vec<Counts> = c.get("packs").items().iter().map(counts).collect();
            let site = if c.get("site").is_null() {
                None
            } else {
                Some(counts(c.get("site")))
            };
            let depot: Vec<Counts> = c.get("depot").items().iter().map(counts).collect();
            let ground = counts(c.get("ground"));
            let gone = counts(c.get("gone"));
            let summary: Vec<(String, Counts)> = c
                .get("summary")
                .items()
                .iter()
                .map(|e| (s(e.at(0)), counts(e.at(1))))
                .collect();
            let items = counts(c.get("items"));
            let lost = ord(c.get("lost"));
            // the fixtures have one supply chest or none (the stock index of several is tested below)
            let sites: Vec<Option<Counts>> = if b(c.get("has_site")) {
                vec![site.clone()]
            } else {
                Vec::new()
            };
            let si = StockIn {
                sup: Some(&sup),
                left_items: &left,
                packs: &packs,
                site_holds: &sites,
                depot_holds: &depot,
                ground: &ground,
                gone: &gone,
                summary: &summary,
                items: &items,
                lost: &lost,
            };
            let m: Vec<String> = pure::materials(&si)
                .iter()
                .map(|r| {
                    format!(
                        "{} {} {} {} {} {} {} {} {} {} {} {:?}",
                        r.it,
                        r.supplied,
                        r.placed,
                        r.packs,
                        r.store,
                        r.unaccounted,
                        r.ground,
                        r.despawned,
                        r.dug_lost,
                        r.other,
                        r.need_left,
                        r.spawned
                    )
                })
                .collect();
            let mj: Vec<String> = c
                .get("materials")
                .items()
                .iter()
                .map(|r| {
                    let v: Vec<f64> = (1..=10).map(|k| n(r.at(k))).collect();
                    format!(
                        "{} {} {} {} {} {} {} {} {} {} {} {:?}",
                        s(r.at(0)),
                        v[0],
                        v[1],
                        v[2],
                        v[3],
                        v[4],
                        v[5],
                        v[6],
                        v[7],
                        v[8],
                        v[9],
                        counts(r.at(11))
                    )
                })
                .collect();
            eq("materials", i, format!("{m:?}"), format!("{mj:?}"));
            // (outOfStock rows retired with the out-of timers: the stock index answers, tested below)
        }
    }
    assert!(
        bad.is_empty(),
        "{} differences of {checks}:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(checks > 3500, "checks {checks}");
    eprintln!("build_drive_l3: {checks} checks, 0 differences");
}

/// U1, the stock index: a stock spread over several chests is fully used (on main the trip, the ledger and `outOfStock` looked at the
/// first chest only: the observers in the other chests were "unaccounted" and "out").
#[test]
fn build_drive_stock_index_all_chests() {
    let c = |v: &[(&str, f64)]| -> Counts { v.iter().map(|(k, n)| (k.to_string(), *n)).collect() };
    let chest0 = c(&[("dirt", 320.0), ("diamond_pickaxe", 2.0)]);
    let chest1 = c(&[("packed_mud", 1728.0)]);
    let chest2 = c(&[("observer", 4096.0), ("dirt", 64.0)]);
    let cells = [(0, 64, 0), (0, 64, 2), (0, 64, 4)];
    let held = [Some(&chest0), Some(&chest1), Some(&chest2)];
    let sites: Vec<_> = cells.iter().copied().zip(held).collect();
    // the nearest chest that holds a wanted item (the temporary block and tools do not count first)
    let at =
        |z: f64, w: &[(&str, f64)]| pure::pick_site(&sites, [0.0, 64.0, z], &c(w), Some("dirt"));
    assert_eq!(at(0.0, &[("observer", 10.0)]), Some(2));
    assert_eq!(
        at(0.0, &[("packed_mud", 10.0), ("observer", 10.0)]),
        Some(1)
    );
    assert_eq!(
        at(4.0, &[("packed_mud", 10.0), ("observer", 10.0)]),
        Some(2)
    );
    assert_eq!(
        at(0.0, &[("dirt", 320.0)]),
        Some(0),
        "only the temporary block wanted: the nearest holder of it"
    );
    assert_eq!(at(4.0, &[("dirt", 320.0)]), Some(2));
    assert_eq!(at(4.0, &[("dirt", 320.0), ("packed_mud", 1.0)]), Some(1));
    assert_eq!(
        at(0.0, &[("lever", 1.0)]),
        Some(0),
        "held nowhere: the nearest chest"
    );
    // a box set down beside chest 1 is chest 1's stock: an item only in that box sends the trip there, not to the nearest chest
    let boxed = pure::with_depot(&sites, &[((0, 65, 3), c(&[("lever", 9.0)]))], 16.0);
    let sites3: Vec<_> = cells
        .iter()
        .copied()
        .zip(boxed.iter().map(|h| h.as_ref()))
        .collect();
    assert_eq!(
        pure::pick_site(&sites3, [0.0, 64.0, 0.0], &c(&[("lever", 1.0)]), None),
        Some(1)
    );
    assert!(pure::holds_wanted(
        boxed[1].as_ref().unwrap_or(&Counts::new()),
        &c(&[("lever", 1.0)])
    ));
    let unread = [Some(&chest0), None, Some(&chest2)];
    let sites2: Vec<_> = cells.iter().copied().zip(unread).collect();
    assert_eq!(
        pure::pick_site(&sites2, [0.0, 64.0, 0.0], &c(&[("lever", 1.0)]), None),
        Some(1),
        "a chest not read yet may hold it"
    );
    // the ledger counts every chest; out of stock only where all of them say 0
    let ord_of = |v: &[(&str, f64)]| {
        let mut o = OrdMap::new();
        for (k, n) in v {
            o.set(k.to_string(), *n);
        }
        o
    };
    let sup = ord_of(&[("packed_mud", 1728.0), ("observer", 4096.0), ("lever", 3.0)]);
    let items = c(&[("packed_mud", 2000.0), ("observer", 0.0), ("lever", 3.0)]);
    let (none, lost) = (Counts::new(), ord_of(&[]));
    let stock = |sh: &[Option<Counts>]| {
        let si = StockIn {
            sup: Some(&sup),
            left_items: &[],
            packs: &[],
            site_holds: sh,
            depot_holds: &[],
            ground: &none,
            gone: &none,
            summary: &[],
            items: &items,
            lost: &lost,
        };
        (pure::materials(&si), pure::out_of_stock(&si))
    };
    let all = [Some(chest0.clone()), Some(chest1.clone()), Some(chest2)];
    let (m, oos) = stock(&all);
    let store = |n: &str| m.iter().find(|r| r.it == n).map(|r| r.store);
    assert_eq!(
        store("observer"),
        Some(4096.0),
        "chest 2's observers are in the store, not unaccounted"
    );
    assert_eq!(store("packed_mud"), Some(1728.0));
    assert_eq!(
        m.iter().find(|r| r.it == "observer").map(|r| r.unaccounted),
        Some(0.0)
    );
    assert_eq!(oos, vec!["lever".to_string()]);
    let (_, oos) = stock(&[Some(chest0)]);
    assert_eq!(
        oos.len(),
        3,
        "the first chest alone says everything else is out (main's verdict)"
    );
    let (_, oos) = stock(&[Some(chest1), None]);
    assert!(oos.is_empty(), "a chest not read yet: nothing is out");
}

/// U3a, the pack-sized bill: a trip's bill never needs more slots than the pack leaves, whatever the work ahead (on main the bill was the
/// whole sector's: white concrete 4701, observer 1749 ... for a 36-slot pack, which came back full of one material).
#[test]
fn build_drive_pack_bill_never_exceeds_the_pack() {
    let stack = |it: &str| {
        if it.ends_with("_pickaxe") {
            1.0
        } else if it == "ender_pearl" {
            16.0
        } else {
            64.0
        }
    };
    let slots_of = |bill: &Counts, have: &Counts| -> f64 {
        bill.iter()
            .map(|(k, n)| {
                let h = have.iter().find(|e| e.0 == *k).map_or(0.0, |e| e.1);
                ((n - h).max(0.0) / stack(k)).ceil()
            })
            .sum()
    };
    let none = |_: &str| false;
    // one material after another, as a layer of the build is: 6000 white concrete, then 26 other kinds
    let work = |extra: usize| -> Vec<(String, f64)> {
        let mut v: Vec<(String, f64)> = (0..6000)
            .map(|_| ("white_concrete".to_string(), 1.0))
            .collect();
        for k in 0..26 {
            for _ in 0..(40 + extra) {
                v.push((format!("kind_{k}"), 1.0));
            }
        }
        v
    };
    for slots in [1.0, 5.0, 12.0, 27.0, 30.0] {
        for have in [Counts::new(), vec![("white_concrete".to_string(), 100.0)]] {
            let mut up = work(0).into_iter();
            let bill = pure::pack_bill(&[], &mut up, &have, &stack, slots, &none);
            assert!(
                slots_of(&bill, &have) <= slots,
                "slots {slots}: the bill needs {} slots: {bill:?}",
                slots_of(&bill, &have)
            );
            assert!(
                !bill.is_empty(),
                "slots {slots}: a bill is made while a slot is free"
            );
        }
    }
    // the first layer's concrete fills a 27-slot kit exactly (1728 less the 100 carried), the next kinds wait for the next trip
    let have = vec![("white_concrete".to_string(), 100.0)];
    let mut up = work(0).into_iter();
    let bill = pure::pack_bill(&[], &mut up, &have, &stack, 27.0, &none);
    assert_eq!(bill, vec![("white_concrete".to_string(), 1828.0)]);
    // what the claim is blocked on comes first, then the upcoming work in claim order, partial stacks top up for free
    let want = vec![("kind_3".to_string(), 10.0)];
    let mut up = work(0).into_iter();
    let bill = pure::pack_bill(&want, &mut up, &Counts::new(), &stack, 3.0, &none);
    assert_eq!(bill[0], ("kind_3".to_string(), 10.0));
    assert_eq!(slots_of(&bill, &Counts::new()), 3.0, "{bill:?}");
    // an item the stock index says is out takes no slot
    let out = |it: &str| it == "white_concrete";
    let mut up = work(0).into_iter();
    let bill = pure::pack_bill(&[], &mut up, &Counts::new(), &stack, 2.0, &out);
    assert!(
        bill.iter().all(|e| e.0 != "white_concrete") && slots_of(&bill, &Counts::new()) <= 2.0,
        "{bill:?}"
    );
    // an unstackable item takes a slot each
    let mut up = (0..20).map(|_| ("iron_pickaxe".to_string(), 1.0));
    let bill = pure::pack_bill(&[], &mut up, &Counts::new(), &stack, 4.0, &none);
    assert_eq!(bill, vec![("iron_pickaxe".to_string(), 4.0)]);
}

/// U3b, no timers: an item with stock in another chest is fetched (the index says where), and only an item in no chest is out of stock
/// (on main a trip to chest 0 marked it out for 180 s and the claim hid it).
#[test]
fn build_drive_index_fetches_what_another_chest_holds() {
    let c = |v: &[(&str, f64)]| -> Counts { v.iter().map(|(k, n)| (k.to_string(), *n)).collect() };
    let chest0 = c(&[("dirt", 320.0), ("diamond_pickaxe", 2.0)]);
    let chest2 = c(&[("observer", 4096.0)]);
    let sites = [Some(chest0.clone()), Some(c(&[])), Some(chest2)];
    let held = pure::stocked(&sites, &[]).expect("every chest read");
    assert!(
        held.contains("observer"),
        "observers are in chest 2: fetched, not out"
    );
    assert!(held.contains("diamond_pickaxe") && held.contains("dirt"));
    assert!(!held.contains("lever"), "in no chest: out of stock");
    // a box set down beside a chest is stock too
    let held = pure::stocked(&sites, &[c(&[("lever", 3.0)])]).expect("read");
    assert!(held.contains("lever"));
    // a chest not read yet: nothing can be said to be out
    assert!(pure::stocked(&[Some(chest0), None], &[]).is_none());
    assert!(pure::stocked(&[], &[]).is_none(), "no chest at all");
    // and the wants no longer carry a crew share: all of an area's bill is asked for, less what the pack holds
    let totals = {
        let mut o = OrdMap::new();
        o.set("observer".to_string(), 4096.0);
        o
    };
    let have = c(&[("observer", 100.0)]);
    let st = |_: &str| 64.0;
    let ni = pure::NeedsIn {
        have: &have,
        totals: Some(&totals),
        stack_of: &st,
        kinds: &[],
        build: &|_| true,
        temp_item: None,
        tools: &[],
    };
    assert_eq!(
        pure::needs_for(&ni, &c(&[("observer", 1000.0)])),
        c(&[("observer", 900.0)])
    );
}
