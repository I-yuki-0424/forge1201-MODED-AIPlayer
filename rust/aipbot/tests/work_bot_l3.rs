//! L3 parity of the work bot's pure parts with the JS originals (docs/proposed/bot-rust/work-bot.md): the fixtures of
//! scripts/bot/work_bot_fixtures.js (abyss / bridge planning, descendStep, pickUsable, force, escape, problems, the janitor's plan and spots,
//! script validate) compared exactly; every difference is reported.

mod work_common;

use aipbot::proto::json::Json;
use aipbot::skills::l4::diff;
use aipbot::skills::runner::j;
use aipbot::skills::world::K;
use aipbot::work::bot::{abyss, escape, force, janitor, moves, problems, script};
use aipbot::work::sites::{SiteSpec, Sites};
use aipbot::work::tempblocks::TempBlocks;
use work_common::fixture;

struct W {
    x0: i32,
    y0: i32,
    z0: i32,
    nx: i32,
    ny: i32,
    nz: i32,
    k: Vec<u8>,
}
impl W {
    fn of(s: &Json) -> W {
        let n = |k: &str| s.get(k).num().unwrap_or(0.0) as i32;
        W {
            x0: n("x0"),
            y0: n("y0"),
            z0: n("z0"),
            nx: n("nx"),
            ny: n("ny"),
            nz: n("nz"),
            k: s.get("k").str().unwrap_or("").as_bytes().to_vec(),
        }
    }
    fn kind(&self, x: i32, y: i32, z: i32) -> K {
        let (a, b, c) = (x - self.x0, y - self.y0, z - self.z0);
        if a < 0 || b < 0 || c < 0 || a >= self.nx || b >= self.ny || c >= self.nz {
            return K::Unknown;
        }
        match self.k[((b * self.nz + c) * self.nx + a) as usize] {
            b'a' => K::Air,
            b's' => K::Solid,
            b'p' => K::Partial,
            b'w' => K::Water,
            b'l' => K::Liquid,
            b'd' => K::Danger,
            b'c' => K::Climb,
            _ => K::Unknown,
        }
    }
}
fn c3(v: &Json) -> [i32; 3] {
    [
        v.get("x").num().unwrap_or(0.0) as i32,
        v.get("y").num().unwrap_or(0.0) as i32,
        v.get("z").num().unwrap_or(0.0) as i32,
    ]
}
fn cells(v: &[[i32; 3]]) -> Json {
    j::a(v.iter().map(|c| j::cell(*c)).collect())
}
fn res_json(r: Result<abyss::Plan, abyss::No>, toward: bool) -> Json {
    match r {
        Ok(p) => p.to_json(toward),
        Err(n) => j::o(vec![
            ("ok", j::b(false)),
            ("reason", j::s(n.reason)),
            ("detail", n.detail),
        ]),
    }
}
fn site_spec(v: &Json) -> SiteSpec {
    SiteSpec {
        name: v.get("name").str().map(str::to_string),
        x: v.get("x").num(),
        y: v.get("y").num(),
        z: v.get("z").num(),
        purpose: v.get("purpose").str().map(str::to_string),
        ..SiteSpec::default()
    }
}

struct Report {
    n: u64,
    nbad: u64,
    bad: Vec<String>,
}
impl Report {
    fn check(&mut self, what: &str, rec: &Json, mine: &Json) {
        self.n += 1;
        if let Some(d) = diff(rec, mine, what) {
            self.nbad += 1;
            if self.bad.len() < 40 {
                self.bad.push(format!(
                    "{d} | rust {}",
                    mine.to_string().chars().take(400).collect::<String>()
                ));
            }
        }
    }
}

#[test]
fn work_bot_l3() {
    let f = fixture("work_bot_l3.json.gz");
    let mut r = Report {
        n: 0,
        nbad: 0,
        bad: Vec::new(),
    };
    // ---- worlds
    for wc in f.get("worlds").items() {
        let w = W::of(wc.get("world"));
        let mut k = |x: i32, y: i32, z: i32| w.kind(x, y, z);
        for c in wc.get("cases").items() {
            let (a, b, cc) = (c3(c.get("a")), c3(c.get("b")), c3(c.get("c")));
            let min_y = c.get("minY").num().unwrap_or(-64.0) as i32;
            let below = match abyss::below(&mut k, a[0], a[1], a[2], min_y) {
                abyss::Below::Floor(y)
                | abyss::Below::Hazard(y)
                | abyss::Below::Water(y)
                | abyss::Below::Unknown(y)
                | abyss::Below::Abyss(y) => {
                    (y, abyss::below(&mut k, a[0], a[1], a[2], min_y).kind())
                }
            };
            r.check(
                "below",
                c.get("below"),
                &j::o(vec![("kind", j::s(below.1)), ("y", j::i(below.0.into()))]),
            );
            r.check(
                "stand",
                c.get("stand"),
                &cells(&abyss::stand_cells(&mut k, cc, a, 3)),
            );
            let gap =
                abyss::gap_on(&mut k, a, [b[0], b[2]], min_y).map_or(Json::Null, |(e, at)| {
                    j::o(vec![
                        (
                            "edge",
                            j::o(vec![("x", j::i(e[0].into())), ("z", j::i(e[1].into()))]),
                        ),
                        ("atEdge", j::b(at)),
                    ])
                });
            r.check("gap", c.get("gap"), &gap);
            if !c.get("launch").is_null() {
                r.check(
                    "launch",
                    c.get("launch"),
                    &cells(&abyss::launch_cells(&mut k, a, [b[0], b[2]], min_y, 4, 3)),
                );
            }
            r.check(
                "high",
                c.get("high"),
                &j::b(force::is_high(&mut k, a, 2, 12)),
            );
            r.check(
                "abyss",
                c.get("abyss"),
                &j::b(force::is_abyss(&mut k, a, 12)),
            );
            let d = match moves::descend_step(&mut k, a) {
                moves::DescendStep::PlaceBreak => j::o(vec![("act", j::s("place_break"))]),
                moves::DescendStep::Break => j::o(vec![("act", j::s("break"))]),
                moves::DescendStep::Stop(why) => {
                    j::o(vec![("act", j::s("stop")), ("reason", j::s(&why))])
                }
            };
            r.check("descend", c.get("descend"), &d);
            r.check(
                "shulker",
                c.get("shulker"),
                &janitor::shulker_spot(&mut k, a).map_or(Json::Null, j::cell),
            );
            r.check(
                "free",
                c.get("free"),
                &cells(&janitor::free_spots(&mut k, a, 2)),
            );
            if !c.get("attach").is_null() {
                r.check(
                    "attach",
                    c.get("attach"),
                    &cells(&janitor::attach_spots(&mut k, a, 2)),
                );
            }
            // plan / planToward: maxLen and the target's y come with the case
            let max_len = c.get("maxLen").num().unwrap_or(40.0) as usize;
            let max_len_t = c.get("maxLenT").num().unwrap_or(40.0) as usize;
            let ty = c.get("toY").num().map(|v| v as i32);
            r.check(
                "plan",
                c.get("plan"),
                &res_json(abyss::plan(&mut k, a, [b[0], b[2]], ty, max_len), false),
            );
            r.check(
                "toward",
                c.get("toward"),
                &res_json(abyss::plan_toward(&mut k, a, [b[0], b[2]], max_len_t), true),
            );
        }
    }
    // ---- pickUsable
    for c in f.get("pick_usable").items() {
        let items: Vec<moves::ToolStack> = c
            .get("items")
            .items()
            .iter()
            .map(|i| moves::ToolStack {
                slot: i.get("slot").num().unwrap_or(0.0) as usize,
                name: i.get("name").str().unwrap_or("").to_string(),
                id: 0,
                max_durability: i.get("maxDurability").num().map(|v| v as u32),
                damage: i.get("durabilityUsed").num().unwrap_or(0.0) as i64,
            })
            .collect();
        let (p, worn) = moves::pick_usable(&items, c.get("cls").str().unwrap_or(""));
        let mine = j::o(vec![
            (
                "pick",
                p.map_or(Json::Null, |p| {
                    j::o(vec![
                        ("slot", j::i(p.slot as i64)),
                        ("name", j::s(&p.name)),
                        ("durabilityUsed", j::i(p.damage)),
                    ])
                }),
            ),
            ("worn", j::i(worn as i64)),
        ]);
        r.check(
            "pick_usable",
            &j::o(vec![
                ("pick", c.get("pick").clone()),
                ("worn", c.get("worn").clone()),
            ]),
            &mine,
        );
    }
    // ---- force
    for steps in f.get("force").items() {
        let now = std::sync::Arc::new(std::sync::Mutex::new(1000.0));
        let n2 = now.clone();
        let mut fo = force::Force::new(Box::new(move || {
            *n2.lock().unwrap_or_else(|e| e.into_inner())
        }));
        for s in steps.items() {
            let t = s
                .get("now")
                .num()
                .or_else(|| s.get("v").get("now").num())
                .unwrap_or(0.0);
            if let Ok(mut g) = now.lock() {
                *g = t;
            }
            let name = s.get("name").str().unwrap_or("");
            match s.get("op").str() {
                Some("unit") => fo.unit(
                    name,
                    s.get("ok").bool() == Some(true),
                    s.get("reason").str(),
                    t,
                ),
                Some("did") => fo.did(name, s.get("action").str().unwrap_or(""), t),
                _ => {
                    let v = s.get("v");
                    let view = force::View {
                        working: v.get("working").bool() == Some(true),
                        act: v.get("act").str().map(str::to_string),
                        sub: v.get("sub").str().map(str::to_string),
                        still_ms: v.get("stillMs").num().unwrap_or(0.0),
                        busy_ms: v.get("busyMs").num(),
                        high: v.get("high").bool() == Some(true),
                        now: t,
                    };
                    let mine = fo.decide(name, &view).map_or(Json::Null, |p| {
                        j::o(vec![
                            ("action", j::s(p.action)),
                            ("cause", j::s(&p.cause)),
                            ("stillMs", j::n(p.still_ms)),
                            ("errorMs", j::n(p.error_ms)),
                        ])
                    });
                    r.check("force", s.get("r"), &mine);
                }
            }
        }
    }
    // ---- escape
    for steps in f.get("escape").items() {
        let mut h = escape::History::default();
        for s in steps.items() {
            let p = s.get("pos");
            let pos = [
                p.get("x").num().unwrap_or(0.0),
                p.get("y").num().unwrap_or(0.0),
                p.get("z").num().unwrap_or(0.0),
            ];
            let (fix, n, _) = escape::pick(
                &mut h,
                s.get("level").num().unwrap_or(2.0) as i32,
                s.get("reason").str(),
                pos,
                s.get("now").num().unwrap_or(0.0),
            );
            r.check(
                "escape",
                &j::o(vec![
                    ("fix", s.get("fix").clone()),
                    ("n", s.get("n").clone()),
                    ("size", s.get("size").clone()),
                ]),
                &j::o(vec![
                    ("fix", j::s(fix)),
                    ("n", j::i(n.into())),
                    ("size", j::i(h.len() as i64)),
                ]),
            );
        }
    }
    // ---- problems
    for c in f.get("headings").items() {
        r.check(
            "heading",
            c.get("h"),
            &j::s(problems::heading_of(c.get("yaw").num().unwrap_or(0.0))),
        );
    }
    for c in f.get("problems").items() {
        let mut p = problems::Problems::default();
        for row in c.get("list").items() {
            p.list.push(row.clone());
        }
        let want = c.get("n").num().unwrap_or(8.0) as usize;
        r.check("problems.common", c.get("common"), &p.common(want));
    }
    // ---- janitor.plan
    let tb = TempBlocks::from_env(Some("pumpkin"));
    for c in f.get("janitor").items() {
        let specs: Vec<SiteSpec> = c.get("sites").items().iter().map(site_spec).collect();
        let sites = Sites::new(&specs);
        let use_sites = c.get("hasSites").bool() == Some(true);
        let o = c.get("over");
        let mut p = janitor::Policy::default();
        if o.has("depot") {
            let d = o.get("depot");
            p.depot = Some(janitor::Depot {
                kind: d.get("kind").str().unwrap_or("chest").to_string(),
                cell: c3(d),
                item: None,
            });
        }
        if let Some(v) = o.get("storeMin").num() {
            p.store_min = v;
        }
        if let Some(v) = o.get("freeTarget").num() {
            p.free_target = v;
        }
        if let Some(v) = o.get("freeLow").num() {
            p.free_low = Some(v);
        }
        if let Some(v) = o.get("discardWorn").bool() {
            p.discard_worn = v;
        }
        let inv = janitor::Inv {
            items: c
                .get("items")
                .items()
                .iter()
                .map(|i| {
                    (
                        i.get("name").str().unwrap_or("").to_string(),
                        i.get("count").num().unwrap_or(0.0),
                    )
                })
                .collect(),
            slots_free: c.get("slotsFree").num().unwrap_or(0.0),
            worn: c
                .get("worn")
                .items()
                .iter()
                .map(|w| janitor::Worn {
                    name: w.get("name").str().unwrap_or("").to_string(),
                    damage: w.get("damage").num().unwrap_or(0.0) as i64,
                    left: w.get("left").num().unwrap_or(0.0),
                    keep: w.get("keep").bool() == Some(true),
                })
                .collect(),
        };
        let ops = janitor::plan(&inv, &p, use_sites.then_some(&sites), &tb);
        let mine = j::a(
            ops.iter()
                .map(|o| {
                    let mut kv = vec![
                        ("op", j::s(o.op)),
                        ("item", j::s(&o.item)),
                        ("count", j::n(o.count)),
                    ];
                    if let Some(d) = o.damage {
                        kv.push(("damage", j::i(d)));
                    }
                    kv.push(("why", j::s(o.why)));
                    j::o(kv)
                })
                .collect(),
        );
        r.check("janitor.plan", c.get("ops"), &mine);
    }
    // ---- script.validate
    for c in f.get("validate").items() {
        let mine = match script::validate(c.get("script")) {
            Ok(v) => j::o(vec![("ok", v)]),
            Err(e) => j::o(vec![("err", j::s(&e))]),
        };
        r.check("script.validate", c.get("r"), &mine);
    }
    eprintln!("work bot L3: {} of {} checks equal", r.n - r.nbad, r.n);
    for b in &r.bad {
        eprintln!("  {b}");
    }
    assert_eq!(r.nbad, 0, "work bot L3: differences (above)");
}
