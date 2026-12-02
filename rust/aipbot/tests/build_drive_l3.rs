//! L3 parity of rust/aipbot/src/build/drive/pure.rs with src/build/drive.js: the cases of scripts/bot/build_drive_fixtures.js (underBody, bodyIn,
//! underCrew, holdsFluid, lavaWithin, shutsInAt, closesIn, holds, keepRubble, needsFor, materials, outOfStock) replayed and compared exactly.

mod work_common;

use aipbot::build::drive::pure::{self, Bx, HoldKind, KeepRubble, Look, NeedsIn, Seen, StockIn};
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
            let pack = c.get("pack").items();
            let stack: HashMap<String, f64> = counts(c.get("stack")).into_iter().collect();
            let dur: HashMap<String, f64> = counts(c.get("dur")).into_iter().collect();
            let mut have = Counts::new();
            let mut tools = Vec::new();
            for e in pack {
                let nm = s(e.at(0));
                aipbot::work::ordmap::bump(&mut have, &nm, n(e.at(1)));
                tools.push((nm.clone(), pure::worn(dur.get(&nm).copied(), n(e.at(2)))));
            }
            let totals = if c.get("totals").is_null() {
                None
            } else {
                Some(ord(c.get("totals")))
            };
            let crew = counts(c.get("crew"));
            let items: HashSet<String> = strs(c.get("items")).into_iter().collect();
            let kinds: Vec<String> = aipbot::build::supply::TEMPS
                .iter()
                .map(|x| x.to_string())
                .collect();
            let temp = if c.get("temp").is_null() {
                None
            } else {
                Some(s(c.get("temp")))
            };
            let oo = ord(c.get("out_of"));
            let st = |it: &str| stack.get(it).copied().unwrap_or(64.0);
            let ni = NeedsIn {
                have: &have,
                crew: &crew,
                totals: totals.as_ref(),
                stack_of: &st,
                kinds: &kinds,
                build: &|t| items.contains(t),
                temp_item: temp.as_deref(),
                tools: &tools,
                out_of: &oo,
                now: 1_700_000_000_000.0,
            };
            let r = pure::needs_for(&ni, &counts(c.get("need")));
            eq(
                "needsFor",
                i,
                format!("{r:?}"),
                format!("{:?}", counts(c.get("out"))),
            );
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
            let oo = if c.get("out_of").is_null() {
                None
            } else {
                Some(ord(c.get("out_of")))
            };
            let si = StockIn {
                sup: Some(&sup),
                left_items: &left,
                packs: &packs,
                site_holds: site.as_ref(),
                has_site: b(c.get("has_site")),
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
            let o = pure::out_of_stock(&si, oo.as_ref());
            eq(
                "outOfStock",
                i,
                format!("{o:?}"),
                format!("{:?}", strs(c.get("oos"))),
            );
        }
    }
    assert!(
        bad.is_empty(),
        "{} differences of {checks}:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(checks > 4000, "checks {checks}");
    eprintln!("build_drive_l3: {checks} checks, 0 differences");
}
