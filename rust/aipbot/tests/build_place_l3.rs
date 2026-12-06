//! L3 parity of build::{survey, place, recover} with src/build/{survey,place,recover,fastblock}.js: the fixtures of scripts/bot/build_place_fixtures.js
//! (real Targets of the fixture litematics on generated worlds of real 1.21.1 states; every state of the registry; every block's loot) recomputed in Rust
//! and compared exactly; long outputs through the same FNV-1a digests of the same canonical lines.

mod work_common;
use work_common::*;

use aipbot::build::place::{self as P, Blk, Block, BotWorld, Station, WaysOpts};
use aipbot::build::recover::{self as RC, Back, Recover};
use aipbot::build::state::St;
use aipbot::build::survey as SV;
use aipbot::build::target::Target;
use aipbot::build::task::{RegSeen, Task};
use aipbot::client::inv::item::{canon_components, Item};
use aipbot::data::Registry;
use aipbot::proto::json::Json;
use aipbot::proto::v767::types::{
    SlotAnon, SlotComponent, SlotComponentData, SlotComponentDataEnchantments,
    SlotComponentDataEnchantmentsEnchantments, SlotComponentDataStoredEnchantments,
    SlotComponentDataStoredEnchantmentsEnchantments, SlotComponentType,
};
use aipbot::work::jobs::litematic as L;
use aipbot::work::js::{self, num_str as num, FNV0};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

fn i(j: &Json) -> i32 {
    j.num().expect("number") as i32
}
fn f(j: &Json) -> f64 {
    j.num().expect("number")
}
fn fnv_lines<I: IntoIterator<Item = String>>(lines: I) -> (usize, u32) {
    let mut h = FNV0;
    let mut n = 0;
    for l in lines {
        h = js::fnv(h, format!("{l}\n").as_bytes());
        n += 1;
    }
    (n, h)
}
fn props_s(p: &[(String, String)]) -> String {
    p.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(";")
}
fn stc_o(s: Option<&St>) -> String {
    s.map_or("~".to_string(), |s| {
        format!("{}[{}]", s.name, props_s(&s.props))
    })
}
fn v3(a: [f64; 3]) -> String {
    a.iter().map(|&v| num(v)).collect::<Vec<_>>().join(",")
}
fn c3(a: [i32; 3]) -> String {
    // a coordinate JS computes as NaN (a ray of length 0)
    a.map(|v| {
        if v == P::NAN_CELL {
            "NaN".to_string()
        } else {
            v.to_string()
        }
    })
    .join(",")
}

// ------------------------------------------------------------------------------------------------ the fixture worlds

struct FxWorld {
    r: [i32; 6],
    cells: Vec<u32>,
    unloaded: HashSet<(i32, i32)>,
}
impl FxWorld {
    fn inr(&self, x: i32, y: i32, z: i32) -> bool {
        let r = self.r;
        x >= r[0] && y >= r[1] && z >= r[2] && x < r[0] + r[3] && y < r[1] + r[4] && z < r[2] + r[5]
    }
    fn ridx(&self, x: i32, y: i32, z: i32) -> usize {
        let r = self.r;
        (((y - r[1]) * r[5] + (z - r[2])) * r[3] + (x - r[0])) as usize
    }
}
#[derive(Clone, Copy)]
struct View<'a>(&'a FxWorld);
impl aipcore::world::World for View<'_> {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let w = self.0;
        if w.unloaded.contains(&(x >> 4, z >> 4)) {
            return None;
        }
        Some(if w.inr(x, y, z) {
            w.cells[w.ridx(x, y, z)]
        } else {
            0
        })
    }
}

fn target_of(pl: &Json) -> Target {
    let buf = std::fs::read(format!(
        "{}/tests/fixtures/litematic/{}",
        env!("CARGO_MANIFEST_DIR"),
        s(pl.at(0))
    ))
    .expect("litematic");
    let parsed = L::parse(&buf).expect("parse");
    let (bp, origin, _) = L::place(
        &parsed,
        &L::Placement {
            pos: [i(pl.at(3)), i(pl.at(4)), i(pl.at(5))],
            rotation: s(pl.at(1)),
            mirror: s(pl.at(2)),
            sub_regions: 0,
        },
        pl.at(6).bool() == Some(true),
    )
    .expect("place");
    Target::new(&bp, origin).expect("target")
}

fn world_of(t: &Target, pal: &[u32], sc: &Json) -> FxWorld {
    let r = sc.get("region");
    let r = [
        i(r.at(0)),
        i(r.at(1)),
        i(r.at(2)),
        i(r.at(3)),
        i(r.at(4)),
        i(r.at(5)),
    ];
    let mut w = FxWorld {
        r,
        cells: vec![0; (r[3] * r[4] * r[5]) as usize],
        unloaded: sc
            .get("unloaded")
            .items()
            .iter()
            .map(|k| {
                let v: Vec<i32> = s(k).split(',').map(|p| p.parse().unwrap()).collect();
                (v[0], v[1])
            })
            .collect(),
    };
    for x in r[0]..r[0] + r[3] {
        for y in r[1]..r[1] + r[4] {
            for z in r[2]..r[2] + r[5] {
                if t.inside(x, y, z) {
                    let k = w.ridx(x, y, z);
                    w.cells[k] = pal[t.t[t.idx(x, y, z)] as usize];
                }
            }
        }
    }
    let ov = sc.get("ov").items();
    let mut k = 0usize;
    for p in ov.chunks(2) {
        k += f(&p[0]) as usize;
        w.cells[k] = f(&p[1]) as u32;
    }
    w
}

fn task_c(t: &Target, tk: &Task) -> String {
    let look = match &tk.fix {
        None => "N".to_string(),
        Some(fx) => match &fx.look_h {
            None => "N".to_string(),
            Some(None) => "~".to_string(),
            Some(Some(h)) => h.clone(),
        },
    };
    let _ = t;
    [
        tk.k.clone(),
        tk.kind.name().to_string(),
        tk.i.to_string(),
        format!("{},{},{}", tk.x, tk.y, tk.z),
        stc_o(tk.want.as_ref()),
        (tk.wrong as u8).to_string(),
        tk.fix.as_ref().map_or("~".to_string(), |f| num(f.clicks)),
        look,
        tk.portal.map_or("~".to_string(), |p| p.to_string()),
        (tk.waterlogged as u8).to_string(),
    ]
    .join("|")
}

fn over_of(j: &Json) -> HashMap<(i32, i32, i32), Option<Blk>> {
    let mut o = HashMap::new();
    for e in j.items() {
        let b: Option<Blk> = match s(e.at(3)).as_str() {
            "air" => Some(P::air()),
            "dirt" => Some(Block::new(
                "dirt",
                Vec::new(),
                vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
            )),
            "stone_ns" => Some(Block::new("stone", Vec::new(), Vec::new())),
            "slab" => Some(Block::new(
                "smooth_stone_slab",
                vec![("type".into(), "bottom".into())],
                vec![[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]],
            )),
            "torch" => Some(Block::new("torch", Vec::new(), Vec::new())),
            "null" => None,
            k => panic!("over kind {k}"),
        };
        o.insert((i(e.at(0)), i(e.at(1)), i(e.at(2))), b);
    }
    o
}

fn way_c(w: &P::Way) -> String {
    [
        w.si.to_string(),
        w.face.to_string(),
        c3(w.n),
        v3(w.hit),
        v3(w.look),
        (w.sneak as u8).to_string(),
        w.lean
            .map_or("~".to_string(), |l| format!("{},{}", l[0], l[1])),
        w.aim.map_or("~".to_string(), |a| {
            format!("{},{}", num(a.yaw), num(a.pitch))
        }),
        (w.under as u8).to_string(),
    ]
    .join("|")
}
fn ray_c(r: Option<P::Ray>) -> String {
    match r {
        None => "null".into(),
        Some(r) => format!(
            "{}|{}|{}",
            c3(r.cell),
            r.prev.map_or("~".to_string(), c3),
            r.unknown as u8
        ),
    }
}

#[test]
#[ignore = "retired 2026-12-07: a JS oracle; the TASK-090 builder (main since A0, b4768141) changes this on purpose against the exact Rust server (JS frozen, CLAUDE.md)"]
fn survey_and_place_equal_the_js() {
    let fx = fixture("build_place_survey.json.gz");
    let reg = Registry::vanilla();
    let mut bad = Vec::new();
    let (mut worlds, mut tasks_n, mut ways_n, mut ways_found, mut clicks_n, mut rays_n) =
        (0, 0, 0, 0, 0, 0);
    let mut kinds: HashMap<&'static str, usize> = HashMap::new();
    for pj in fx.get("placements").items() {
        let pl = pj.get("placement");
        let label = format!("{} {} {}", s(pl.at(0)), s(pl.at(1)), s(pl.at(2)));
        let t = target_of(pl);
        let pal: Vec<u32> = pj
            .get("palSid")
            .items()
            .iter()
            .map(|v| f(v) as u32)
            .collect();
        for (si, sc) in pj.get("scen").items().iter().enumerate() {
            worlds += 1;
            let w = world_of(&t, &pal, sc);
            let lab = format!("{label} world {si}");
            let mut seen = RegSeen {
                world: View(&w),
                reg: &reg,
            };
            let mut lit = HashSet::new();
            let sv = SV::survey(&t, &mut seen, &mut lit).expect("survey");
            let sv2 = SV::survey(&t, &mut seen, &mut lit).expect("survey 2");
            let js = sc.get("survey");
            for (k, v) in [
                ("unknown", sv.unknown),
                ("right", sv.right),
                ("dynamic", sv.dynamic),
                ("phased", sv.phased),
            ] {
                if f(js.get(k)) as usize != v {
                    bad.push(format!("{lab} {k}: js {} rust {v}", s(js.get(k))));
                }
            }
            let c2 = js.get("counts2");
            for (n, v) in [sv2.unknown, sv2.right, sv2.dynamic, sv2.phased]
                .into_iter()
                .enumerate()
            {
                if f(c2.at(n)) as usize != v {
                    bad.push(format!(
                        "{lab} second survey count {n}: js {} rust {v}",
                        s(c2.at(n))
                    ));
                }
            }
            // RegSeen (task.rs, facts::seen_of) gives a state's properties in the registry's order, JS (prismarine getProperties) in the
            // reverse order: compared in the JS order (no reader of `have` depends on the order)
            let have_l: Vec<String> = sv
                .have
                .iter()
                .map(|h| {
                    stc_o(
                        h.as_ref()
                            .map(|h| St::new(&h.name, h.props.iter().rev().cloned().collect()))
                            .as_ref(),
                    )
                })
                .collect();
            let (_, hh) = fnv_lines(have_l.iter().cloned());
            if f(js.get("have")) as u32 != hh {
                let mut msg = format!("{lab} have digest");
                for e in js.get("haveSome").items() {
                    let k = f(e.at(0)) as usize;
                    if have_l[k] != s(e.at(1)) {
                        msg.push_str(&format!(
                            "\n     cell {k}: js {} rust {}",
                            s(e.at(1)),
                            have_l[k]
                        ));
                        break;
                    }
                }
                bad.push(msg);
            }
            for tk in &sv.tasks {
                *kinds.entry(tk.kind.name()).or_default() += 1;
                if tk.want.is_some() {
                    *kinds.entry("(own want)").or_default() += 1;
                }
                if tk.wrong {
                    *kinds.entry("(wrong)").or_default() += 1;
                }
                if tk.waterlogged {
                    *kinds.entry("(waterlogged seal)").or_default() += 1;
                }
            }
            *kinds.entry("(phased pistons)").or_default() += sv.phased;
            *kinds.entry("(dynamic cells)").or_default() += sv.dynamic;
            *kinds.entry("(kept fluids)").or_default() += sv.kept.len();
            *kinds.entry("(unknown cells)").or_default() += sv.unknown;
            tasks_n += sv.tasks.len();
            for (name, list) in [
                ("tasks", &sv.tasks),
                ("kept", &sv.kept),
                ("tasks2", &sv2.tasks),
            ] {
                let lines: Vec<String> = list.iter().map(|tk| task_c(&t, tk)).collect();
                let (n, h) = fnv_lines(lines.iter().cloned());
                let j = js.get(name);
                if f(j.get("n")) as usize != n || f(j.get("h")) as u32 != h {
                    let mut msg = format!("{lab} {name}: js {} lines, rust {n}", s(j.get("n")));
                    for e in j.get("some").items() {
                        let k = f(e.at(0)) as usize;
                        let want = s(e.at(1));
                        let got = lines.get(k).cloned().unwrap_or_default();
                        if got != want {
                            msg.push_str(&format!(
                                "\n     line {k}: js {want}\n              rust {got}"
                            ));
                            break;
                        }
                    }
                    bad.push(msg);
                }
            }
            // place.ways
            for (q, c) in sc.get("ways").items().iter().enumerate() {
                ways_n += 1;
                let tc = [
                    i(c.get("T").at(0)),
                    i(c.get("T").at(1)),
                    i(c.get("T").at(2)),
                ];
                let wj = c.get("want");
                let want = St::new(&s(wj.at(0)), props_of(wj.at(1)));
                let stations: Vec<Station> = c
                    .get("stations")
                    .items()
                    .iter()
                    .map(|st| Station {
                        x: i(st.at(0)),
                        y: i(st.at(1)),
                        z: i(st.at(2)),
                        lean: (!st.at(3).is_null()).then(|| [i(st.at(3).at(0)), i(st.at(3).at(1))]),
                    })
                    .collect();
                let oj = c.get("opts");
                let mut o = WaysOpts::default();
                if let Some(m) = oj.at(0).num() {
                    o.max = m as usize;
                }
                if let Some(r) = oj.at(1).num() {
                    o.reach = r;
                }
                o.sneak_always = f(oj.at(2)) == 1.0;
                o.no_under = f(oj.at(3)) == 1.0;
                let bw = BotWorld::with_over(View(&w), &reg, over_of(c.get("over")));
                let res = P::ways(&bw, tc, &want, &s(c.get("item")), &stations, &o);
                if !res.is_empty() {
                    ways_found += 1;
                }
                for wy in &res {
                    if wy.under {
                        *kinds.entry("(ways under the feet)").or_default() += 1;
                    }
                    if wy.aim.is_some() {
                        *kinds.entry("(ways with an exact look)").or_default() += 1;
                    }
                    if wy.lean.is_some() {
                        *kinds.entry("(ways leaning)").or_default() += 1;
                    }
                }
                let got: Vec<String> = res.iter().map(way_c).collect();
                let want_l: Vec<String> = c.get("res").items().iter().map(s).collect();
                if got != want_l {
                    bad.push(format!(
                        "{lab} ways {q} T {tc:?} want {} item {}:\n   js   {want_l:?}\n   rust {got:?}",
                        stc_o(Some(&want)),
                        s(c.get("item"))
                    ));
                }
            }
            for (q, c) in sc.get("clicks").items().iter().enumerate() {
                clicks_n += 1;
                let tc = [
                    i(c.get("T").at(0)),
                    i(c.get("T").at(1)),
                    i(c.get("T").at(2)),
                ];
                let st = [
                    i(c.get("s").at(0)),
                    i(c.get("s").at(1)),
                    i(c.get("s").at(2)),
                ];
                let faces: Option<Vec<&'static str>> = (!c.get("faces").is_null()).then(|| {
                    c.get("faces")
                        .items()
                        .iter()
                        .map(|x| {
                            *aipbot::build::vanilla::DIRS
                                .iter()
                                .find(|d| **d == s(x))
                                .expect("dir")
                        })
                        .collect()
                });
                let reach = c.get("reach").num().unwrap_or(P::REACH);
                let bw = BotWorld::with_over(View(&w), &reg, over_of(c.get("over")));
                let got = match P::clickable(&bw, tc, st, reach, faces.as_deref()) {
                    None => "null".to_string(),
                    Some(k) => format!("{}|{}|{}", k.face, v3(k.hit), v3(k.look)),
                };
                if got != s(c.get("res")) {
                    bad.push(format!(
                        "{lab} clickable {q}: js {} rust {got}",
                        s(c.get("res"))
                    ));
                }
            }
            for (q, c) in sc.get("rays").items().iter().enumerate() {
                rays_n += 1;
                let a = [
                    f(c.get("a").at(0)),
                    f(c.get("a").at(1)),
                    f(c.get("a").at(2)),
                ];
                let b = [
                    f(c.get("b").at(0)),
                    f(c.get("b").at(1)),
                    f(c.get("b").at(2)),
                ];
                let bw = BotWorld::with_over(View(&w), &reg, over_of(c.get("over")));
                let got = ray_c(P::ray_first(&bw, a, b));
                if got != s(c.get("res")) {
                    bad.push(format!("{lab} ray {q}: js {} rust {got}", s(c.get("res"))));
                }
            }
        }
    }
    let mut ks: Vec<_> = kinds.into_iter().collect();
    ks.sort();
    eprintln!(
        "survey/place: {worlds} worlds, {tasks_n} tasks {ks:?}; ways {ways_n} cases ({ways_found} with a way), clickable {clicks_n}, rayFirst {rays_n}"
    );
    report("survey / place", &bad);
}

// ------------------------------------------------------------------------------------------------ per state

fn face_c(fc: Option<P::Face>) -> String {
    match fc {
        None => "~".into(),
        Some(fc) => format!(
            "{}:{}:{}:{},{}",
            fc.axis,
            num(fc.plane),
            fc.rect
                .iter()
                .map(|r| format!("{}/{}", num(r[0]), num(r[1])))
                .collect::<Vec<_>>()
                .join(","),
            fc.others[0],
            fc.others[1]
        ),
    }
}
fn shapes_c(sh: &[[f64; 6]]) -> String {
    sh.iter()
        .map(|b| b.iter().map(|&v| num(v)).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join(";")
}
const DIRS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
fn block_c(b: &Block) -> String {
    let fcs = DIRS
        .iter()
        .map(|d| face_c(P::face_of(Some(b), d)))
        .collect::<Vec<_>>()
        .join(" ");
    let st: String = DIRS
        .iter()
        .map(|d| if P::sturdy(Some(b), d) { '1' } else { '0' })
        .collect();
    format!(
        "{}[{}]|{}|{}|{}|{}",
        b.name,
        props_s(&b.props),
        shapes_c(&b.shapes),
        P::full(Some(b)) as u8,
        fcs,
        st
    )
}

fn clicks_c(r: &Option<aipbot::build::task::Fix>) -> String {
    match r {
        None => "null".into(),
        Some(fx) => format!(
            "{}/{}",
            num(fx.clicks),
            match &fx.look_h {
                None => "N".to_string(),
                Some(None) => "~".to_string(),
                Some(Some(h)) => h.clone(),
            }
        ),
    }
}

#[test]
fn states_equal_the_js() {
    let fx = fixture("build_place_states.json.gz");
    let reg = Registry::vanilla();
    let mut bad = Vec::new();
    let (mut states, mut pairs) = (0usize, 0usize);
    for b in fx.get("blocks").items() {
        let name = s(b.at(0));
        let def = reg.block_by_name(&name).expect("block");
        let mut h = FNV0;
        for id in def.min_state..=def.max_state {
            let blk = P::block_of_state(&reg, id);
            h = js::fnv(h, format!("{id}|{}\n", block_c(&blk)).as_bytes());
            states += 1;
        }
        if f(b.at(2)) as u32 != h {
            bad.push(format!("state blocks of {name}"));
        }
        // clicksFor
        let mut h = FNV0;
        let mut named = false;
        for p in b.at(3).items() {
            pairs += 1;
            // stOf: prismarine getProperties order (the registry's reversed)
            let js_st = |id: u32| {
                let mut st = aipbot::build::facts::seen_of(&reg, id);
                st.props.reverse();
                st
            };
            let mut w = js_st(f(p.at(0)) as u32);
            let mut hv = js_st(f(p.at(1)) as u32);
            if let Some(k) = p.at(2).str() {
                hv.props.retain(|(kk, _)| kk != k);
            }
            if f(p.at(3)) == 1.0 {
                w.name = format!("minecraft:{}", w.name);
            }
            let r = SV::clicks_for(&w, &hv);
            if !named && clicks_c(&r) != s(p.at(4)) {
                named = true;
                bad.push(format!(
                    "clicksFor {} > {}: js {} rust {}",
                    stc_o(Some(&w)),
                    stc_o(Some(&hv)),
                    s(p.at(4)),
                    clicks_c(&r)
                ));
            }
            h = js::fnv(
                h,
                format!(
                    "{}>{}={}\n",
                    stc_o(Some(&w)),
                    stc_o(Some(&hv)),
                    clicks_c(&r)
                )
                .as_bytes(),
            );
        }
        if f(b.at(4)) as u32 != h {
            bad.push(format!("clicksFor pairs of {name}"));
        }
    }
    for e in fx.get("hand").items() {
        let shapes: Vec<[f64; 6]> = e
            .at(1)
            .items()
            .iter()
            .map(|q| {
                let v: Vec<f64> = q.items().iter().map(f).collect();
                [v[0], v[1], v[2], v[3], v[4], v[5]]
            })
            .collect();
        let b = Block::new(&s(e.at(0)), Vec::new(), shapes);
        let got = block_c(&b);
        // a block without `shapes` (JS undefined) reads as an empty list here
        let want = s(e.at(2)).replace("|U|", "||");
        if got != want {
            bad.push(format!("hand block: js {want}\n   rust {got}"));
        }
    }
    for e in fx.get("clicks").items() {
        let w = St::new(&s(e.at(1)), props_of(e.at(2)));
        let hv = St::new(&s(e.at(3)), props_of(e.at(4)));
        let r = SV::clicks_for(&w, &hv);
        let got = (
            r.as_ref().map(|x| num(x.clicks)),
            r.as_ref().map(|x| match &x.look_h {
                None => "N".to_string(),
                Some(None) => "~".to_string(),
                Some(Some(h)) => h.clone(),
            }),
        );
        let want = (
            e.at(5).str().map(str::to_string),
            e.at(6).str().map(str::to_string),
        );
        if got != want {
            bad.push(format!(
                "clicksFor {}: js {want:?} rust {got:?}",
                s(e.at(0))
            ));
        }
    }
    // outlineOf over every block name and edge names (the JS list is rebuilt: every block name in registry order, then the edges)
    let mut names: Vec<String> = reg.blocks().map(|b| b.name.clone()).collect();
    for n in [
        "redstone_wire_x",
        "x_redstone_wire",
        "moss_carpet",
        "minecraft:torch",
        "minecraft:snow",
        "snow_block",
        "rail_x",
        "x_rail",
        "tripwire_hook",
    ] {
        names.push(n.into());
    }
    let (_, oh) = fnv_lines(
        names
            .iter()
            .map(|n| format!("{n}|{}", shapes_c(&P::outline_of(n)))),
    );
    if f(fx.get("outline")) as u32 != oh {
        bad.push("outlineOf digest".into());
    }
    for e in fx.get("rx").items() {
        let n = s(e.at(0));
        let got = [
            SV::replaceable(&n) as u8,
            SV::watery(&n) as u8,
            SV::fluid(Some(&St::new(
                &n,
                vec![("waterlogged".into(), "true".into())],
            ))) as u8,
        ];
        let want = [f(e.at(1)) as u8, f(e.at(2)) as u8, f(e.at(3)) as u8];
        if got != want {
            bad.push(format!("regexes of {n:?}: js {want:?} rust {got:?}"));
        }
    }
    let c = fx.get("consts");
    let consts = [
        SV::CLICKS_NOTE,
        SV::CLICKS_DELAY,
        P::REACH,
        P::EYE,
        P::EYE_SNEAK,
    ];
    for (k, v) in consts.iter().enumerate() {
        if f(c.at(k)) != *v {
            bad.push(format!("constant {k}: js {} rust {v}", s(c.at(k))));
        }
    }
    eprintln!("states: {states} states, {pairs} clicksFor pairs");
    report("states", &bad);
}

// ------------------------------------------------------------------------------------------------ recover

fn tool_of(reg: &Registry, spec: &Json) -> Item {
    let name = s(spec.at(0));
    let id = reg.item_id(&name).expect("item") as i32;
    let mut comps = Vec::new();
    for c in spec.at(1).items() {
        let list = c.at(1).items();
        let (type_, data) = if s(c.at(0)) == "ench" {
            (
                SlotComponentType::ENCHANTMENTS,
                SlotComponentData::Enchantments(SlotComponentDataEnchantments {
                    enchantments: list
                        .iter()
                        .map(|e| SlotComponentDataEnchantmentsEnchantments {
                            id: i(e.at(0)),
                            level: i(e.at(1)),
                        })
                        .collect(),
                    show_tooltip: true,
                }),
            )
        } else {
            (
                SlotComponentType::STORED_ENCHANTMENTS,
                SlotComponentData::StoredEnchantments(SlotComponentDataStoredEnchantments {
                    enchantments: list
                        .iter()
                        .map(|e| SlotComponentDataStoredEnchantmentsEnchantments {
                            id: i(e.at(0)),
                            level: i(e.at(1)),
                        })
                        .collect(),
                    show_in_tooltip: true,
                }),
            )
        };
        comps.push(SlotComponent { type_, data });
    }
    let wire = SlotAnon {
        item_id: id,
        added_component_count: comps.len() as i32,
        removed_component_count: 0,
        components: comps,
        remove_components: Vec::new(),
    };
    Item {
        id,
        count: 1,
        name: Arc::from(name.as_str()),
        comp: Arc::from(canon_components(&wire).as_str()),
        wire: Arc::new(wire),
    }
}

#[test]
fn recover_equals_the_js() {
    let fx = fixture("build_place_recover.json.gz");
    let reg = Registry::vanilla();
    let rc = Recover::new();
    let mut bad = Vec::new();
    let tools: Vec<Item> = fx
        .get("specs")
        .items()
        .iter()
        .map(|sp| tool_of(&reg, sp))
        .collect();
    for (k, t) in tools.iter().enumerate() {
        let e = RC::enchants_of(&reg, Some(t));
        let got = e
            .iter()
            .map(|(n, l)| format!("{n}={}", num(*l)))
            .collect::<Vec<_>>()
            .join(",");
        let want = s(fx.get("enchants").at(k));
        if got != want {
            bad.push(format!("enchantsOf {} ({k}): js {want} rust {got}", t.name));
        }
    }
    let invs: Vec<Vec<Item>> = fx
        .get("invs")
        .items()
        .iter()
        .map(|inv| {
            inv.items()
                .iter()
                .map(|x| tools[f(x) as usize].clone())
                .collect()
        })
        .collect();
    let (mut gives_n, mut back_n) = (0usize, 0usize);
    for b in fx.get("blocks").items() {
        let name = s(b.at(0));
        let items: Vec<String> = b.at(1).items().iter().map(s).collect();
        let gv = items
            .iter()
            .map(|it| {
                std::iter::once(None)
                    .chain(tools.iter().map(Some))
                    .map(|t| {
                        gives_n += 1;
                        if rc.gives(&reg, &name, it, t) {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ");
        if gv != s(b.at(2)) {
            bad.push(format!(
                "gives {name} {items:?}:\n   js   {}\n   rust {gv}",
                s(b.at(2))
            ));
        }
        let mut gb = Vec::new();
        for it in &items {
            for inv in &invs {
                back_n += 1;
                gb.push(match rc.get_back(&reg, inv, &name, it) {
                    Back::Ok(None) => "1:~".to_string(),
                    Back::Ok(Some(t)) => format!(
                        "1:{}",
                        inv.iter()
                            .position(|x| std::ptr::eq(x, t))
                            .expect("a stack of the inventory")
                    ),
                    Back::No(why) => format!("0:{why}"),
                });
            }
        }
        let gb = gb.join("|");
        if gb != s(b.at(3)) {
            bad.push(format!(
                "getBack {name}:\n   js   {}\n   rust {gb}",
                s(b.at(3))
            ));
        }
    }
    eprintln!(
        "recover: {} blocks, {} tools, {gives_n} gives, {back_n} getBack",
        fx.get("blocks").items().len(),
        tools.len()
    );
    report("recover", &bad);
}
