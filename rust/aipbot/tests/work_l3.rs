//! L3 parity of the work/build data model with the JS originals (docs/proposed/bot-rust/work-data.md): the fixtures of scripts/bot/work_fixtures.js
//! (patterns, states, blueprints) recomputed in Rust and compared exactly; long outputs through the same FNV-1a digests of the same canonical lines.

#![allow(clippy::type_complexity)]

mod work_common;
use work_common::*;

use aipbot::build::{contents, machine, pistons, rules, state as S, target::Target, vanilla};
use aipbot::proto::json::Json;
use aipbot::work::jobs::{blueprint as B, layout as LY, litematic as L, orient as O};
use aipbot::work::js::{self, Props};
use aipbot::work::pat;
use aipbot::work::world::dimensions as D;

// ------------------------------------------------------------------------------------------------ patterns

#[test]
fn patterns_equal_the_js_regexes() {
    let f = fixture("work_patterns.json.gz");
    let names: Vec<String> = f.get("names").items().iter().map(s).collect();
    let fns: Vec<(&str, fn(&str) -> bool)> = vec![
        ("bp_air", pat::is_air_ns),
        ("st_connects", S::connects),
        ("st_face_decided", S::face_decided),
        ("r_floor", rules::floor_re),
        ("r_gravity", rules::gravity),
        ("r_pistonlike", rules::pistonlike),
        ("r_hor_opp", rules::hor_opp),
        ("r_hor_same", rules::hor_same),
        ("r_click_face", rules::click_face),
        ("r_click_axis", rules::click_axis),
        ("r_wall_attach", rules::wall_attach),
        ("r_face_attached", rules::face_attached),
        ("v_interactive", vanilla::interactive),
        ("v_hor_opp", vanilla::hor_opp),
        ("v_hor_same", vanilla::hor_same),
        ("v_pistonlike", vanilla::pistonlike),
        ("v_click_face", vanilla::click_face),
        ("v_click_axis", vanilla::click_axis),
        ("p_immovable", pistons::immovable),
        ("m_part", machine::is_part),
        ("m_source", machine::is_source_name),
        ("ct_container", contents::is_container),
        ("l_no_item", L::no_item),
        ("fx_box", aipbot::work::fixtures::is_box),
        ("fx_bed", aipbot::work::fixtures::is_bed),
        ("fx_container_top", aipbot::work::fixtures::is_container_top),
        ("j_tool", aipbot::work::values::is_tool),
        ("j_food", aipbot::work::values::is_food),
        ("tb_gravity", aipbot::work::tempblocks::gravity),
        ("tb_shape", aipbot::work::tempblocks::shape),
        ("job_full", aipbot::build::facts::full),
        ("drive_unbreakable", aipbot::build::facts::unbreakable),
        ("drive_container", aipbot::build::facts::container),
    ];
    let regex = f.get("regex");
    let mut bad = Vec::new();
    for (k, fun) in &fns {
        let want = s(regex.get(k));
        assert_eq!(want.len(), names.len(), "{k}");
        for (i, c) in want.bytes().enumerate() {
            if (c == b'1') != fun(&names[i]) {
                bad.push(format!("{k} {:?}: js {}", names[i], c as char));
            }
        }
    }
    let fnj = f.get("fn");
    let cmp = |k: &str, got: &dyn Fn(&str) -> String, bad: &mut Vec<String>| {
        for (i, w) in fnj.get(k).items().iter().enumerate() {
            let g = got(&names[i]);
            if s(w) != g {
                bad.push(format!("{k} {:?}: js {:?} rust {:?}", names[i], s(w), g));
            }
        }
    };
    cmp("orient_family", &|n| O::family(n).to_string(), &mut bad);
    cmp("orient_item_of", &|n| O::item_of(n), &mut bad);
    cmp(
        "state_item_of",
        &|n| S::item_of(n, &[]).unwrap_or_else(|| "~".into()),
        &mut bad,
    );
    cmp(
        "lit_item_count",
        &|n| {
            let (i, c) = L::item_count(n, &[]);
            format!("{}|{}", i.unwrap_or_else(|| "~".into()), js::num_str(c))
        },
        &mut bad,
    );
    cmp("lit_unwall", &|n| L::unwall(pat::bare(n)), &mut bad);
    cmp(
        "dim_of",
        &|n| aipbot::work::fixtures::dim_of(Some(n)),
        &mut bad,
    );
    cmp(
        "touches",
        &|n| {
            use aipbot::build::facts::touches_shape;
            let one = |f: &dyn Fn(i32, i32, i32) -> bool| {
                touches_shape(&mut |x, y, z| f(x, y, z).then(|| n.to_string()), 0, 0, 0)
                    .unwrap_or("~")
                    .to_string()
            };
            [
                one(&|x, y, _| y == -1 && x == 0),
                one(&|x, y, _| x == 1 && y == 0),
                one(&|x, y, _| x == 1 && y == -1),
            ]
            .join(",")
        },
        &mut bad,
    );
    let keys = [
        "lit",
        "waterlogged",
        "shape",
        "type",
        "north",
        "up",
        "open",
        "level",
        "axis",
        "age",
        "facing",
        "power",
        "half",
    ];
    cmp(
        "decided",
        &|n| {
            keys.iter()
                .map(|k| if S::decided(n, k) { '1' } else { '0' })
                .collect()
        },
        &mut bad,
    );
    let mut sorted = names.clone();
    sorted.sort_by(|a, b| js::locale_cmp(a, b));
    let want: Vec<String> = fnj.get("locale_sorted").items().iter().map(s).collect();
    for (i, (a, b)) in want.iter().zip(sorted.iter()).enumerate() {
        if a != b {
            bad.push(format!("localeCompare order at {i}: js {a:?} rust {b:?}"));
            break;
        }
    }
    report("patterns", &bad);
}

// ------------------------------------------------------------------------------------------------ states

fn rec_c(r: &Result<Option<rules::Recipe>, String>) -> String {
    let r = match r {
        Err(_) => return "ERR".into(),
        Ok(None) => return "null".into(),
        Ok(Some(r)) => r,
    };
    let look = |l: &Option<rules::Look>| match l {
        None => "~".to_string(),
        Some(l) => format!(
            "{}/{}/{}",
            l.h.as_deref().unwrap_or("~"),
            l.v.unwrap_or("~"),
            l.yaw16.map(js::num_str).unwrap_or_else(|| "~".into())
        ),
    };
    let cells = |a: &Option<Vec<[i32; 3]>>| match a {
        None => "~".to_string(),
        Some(v) => v
            .iter()
            .map(|d| format!("{},{},{}", d[0], d[1], d[2]))
            .collect::<Vec<_>>()
            .join(";"),
    };
    let room = match &r.room {
        None => "~".to_string(),
        Some(v) => v
            .iter()
            .map(|d| {
                d.map(|d| format!("{},{},{}", d[0], d[1], d[2]))
                    .unwrap_or_else(|| "~".into())
            })
            .collect::<Vec<_>>()
            .join(";"),
    };
    let op = match r.op {
        rules::Op::Place => "place",
        rules::Op::Pour => "pour",
        rules::Op::Ignite => "ignite",
    };
    [
        op.to_string(),
        r.item.clone().unwrap_or_else(|| "~".into()),
        r.face.map(|f| f.to_string()).unwrap_or_else(|| "~".into()),
        r.cursor
            .map(|c| {
                c.iter()
                    .map(|v| js::num_str(*v))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_else(|| "~".into()),
        look(&r.look),
        (r.sneak as u8).to_string(),
        js::num_str(r.clicks),
        look(&r.click_look),
        cells(&Some(r.deps.clone())),
        cells(&r.soft),
        room,
        r.again.map(|f| f.to_string()).unwrap_or_else(|| "~".into()),
        r.repeat.map(js::num_str).unwrap_or_else(|| "~".into()),
        (r.late as u8).to_string(),
        (r.portal as u8).to_string(),
        (r.waterlog as u8).to_string(),
    ]
    .join("|")
}

#[test]
#[ignore = "retired 2026-12-07: a JS oracle; the TASK-090 builder (main since A0, b4768141) changes this on purpose against the exact Rust server (JS frozen, CLAUDE.md)"]
fn states_recipes_orient_predict_equal_js() {
    let f = fixture("work_states.json.gz");
    let mut bad = Vec::new();
    let mut by_block: Vec<(String, Vec<Props>)> = Vec::new();
    let stone = S::St::new("stone", vec![]);
    let air = S::St::new("air", vec![]);
    for row in f.get("rows").items() {
        let name = s(row.at(0));
        let p = props_of(row.at(1));
        let st = S::St::new(&name, p.clone());
        let me = st.clone();
        let pats: [&dyn Fn(i32, i32, i32) -> Option<S::St>; 4] = [
            &|_, _, _| None,
            &|_, _, _| Some(stone.clone()),
            &|_, _, _| Some(air.clone()),
            &|_, _, _| Some(me.clone()),
        ];
        let rec = pats
            .iter()
            .map(|at| rec_c(&rules::recipe(&st, *at)))
            .collect::<Vec<_>>()
            .join("#");
        let others = [
            stone.clone(),
            air.clone(),
            S::St::new("piston_head", vec![]),
            S::St::new("water", vec![("level".into(), "3".into())]),
            S::St::new("water", vec![("level".into(), "0".into())]),
            st.clone(),
        ];
        let dynp: String = others
            .iter()
            .map(|h| {
                format!(
                    "{}{}{}{}",
                    S::matches(&st, h) as u8,
                    S::dynamic_pair(&st, h) as u8,
                    S::matches(h, &st) as u8,
                    S::dynamic_pair(h, &st) as u8
                )
            })
            .collect();
        let (lci, lcn) = L::item_count(&name, &p);
        let got = [
            rec,
            props_c(&S::decided_props(&name, &p)),
            stc(&S::normalise(&name, &p, None)),
            S::item_of(&name, &p).unwrap_or_else(|| "~".into()),
            dynp,
            format!("{}|{}", lci.unwrap_or_else(|| "~".into()), js::num_str(lcn)),
            (O::derived_cell(&name, &p) as u8).to_string(),
            props_c(&O::static_props(&name, &p)),
            props_c(&O::use_props(&name, &p)),
        ];
        for (k, g) in got.iter().enumerate() {
            let w = row.at(k + 2);
            let w = if let Some(n) = w.num() {
                js::num_str(n)
            } else {
                s(w)
            };
            if &w != g {
                bad.push(format!(
                    "{name} {} field {k}: js {w:?} rust {g:?}",
                    props_c(&p)
                ));
            }
        }
        match by_block.last_mut() {
            Some((n, v)) if *n == name => v.push(p),
            _ => by_block.push((name, vec![p])),
        }
    }
    // orient
    let solids: [&dyn Fn(&str) -> bool; 5] = [
        &|_| true,
        &|_| false,
        &|d| d == "down",
        &|d| d != "down",
        &|d| d == "north",
    ];
    let orient = f.get("orient").items();
    assert_eq!(orient.len(), by_block.len());
    for (row, (name, states)) in orient.iter().zip(by_block.iter()) {
        assert_eq!(&s(row.at(0)), name);
        let mut h = js::FNV0;
        for clicked in ["up", "down", "north", "south", "east", "west"] {
            for hy in [0.25, 0.75] {
                for pitch in [O::Pitch::Level, O::Pitch::Down, O::Pitch::Up] {
                    for k in 0..16 {
                        let ctx = O::Ctx {
                            clicked,
                            hy,
                            yrot: k as f64 * 22.5,
                            pitch,
                        };
                        for sol in &solids[..2] {
                            let r = O::model(name, &ctx, *sol);
                            h = js::fnv(
                                h,
                                r.map(|(n, p)| format!("{n}[{}]\n", props_c(&p)))
                                    .unwrap_or_else(|| "null\n".into())
                                    .as_bytes(),
                            );
                        }
                    }
                }
            }
        }
        if h as f64 != row.at(1).num().unwrap_or(-1.0) {
            bad.push(format!("orient model {name}"));
        }
        let mut hr = js::FNV0;
        for p in states {
            for sol in &solids {
                let rs = O::recipes(name, p, *sol);
                let line = rs
                    .iter()
                    .map(|r| {
                        format!(
                            "{},{},{},{},{},{},{}[{}]",
                            r.ctx.clicked,
                            js::num_str(r.ctx.hy),
                            js::num_str(r.ctx.yrot),
                            r.ctx.pitch.name(),
                            r.support,
                            r.face,
                            r.name,
                            props_c(&r.props)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("/");
                hr = js::fnv(hr, format!("{line}\n").as_bytes());
            }
        }
        if hr as f64 != row.at(2).num().unwrap_or(-1.0) {
            bad.push(format!("orient recipes {name}"));
        }
    }
    // predict
    let looks: Vec<[f64; 3]> = f
        .get("looks")
        .items()
        .iter()
        .map(|l| {
            [
                l.at(0).num().unwrap_or(0.0),
                l.at(1).num().unwrap_or(0.0),
                l.at(2).num().unwrap_or(0.0),
            ]
        })
        .collect();
    for (l, want) in looks.iter().zip(f.get("nearest").items()) {
        let got = format!(
            "{}|{}",
            vanilla::ordered_by_nearest(l[0], l[1], l[2]).join(","),
            vanilla::horizontal_of(l[0], l[2])
        );
        if got != s(want) {
            bad.push(format!("orderedByNearest {l:?}: js {} rust {got}", s(want)));
        }
    }
    let facings = ["north", "east", "south", "west"];
    for row in f.get("predict").items() {
        let item = s(row.at(0));
        let mut h = js::FNV0;
        let chests = |dx: i32, dy: i32, dz: i32| {
            Some(S::St::new(
                &item,
                vec![
                    (
                        "facing".into(),
                        facings[(dx + 2 * dz + 3 * dy).rem_euclid(4) as usize].into(),
                    ),
                    ("type".into(), "single".into()),
                ],
            ))
        };
        let pats: [(
            &dyn Fn(i32, i32, i32) -> Option<S::St>,
            &dyn Fn(i32, i32, i32) -> bool,
        ); 3] = [
            (&|_, _, _| None, &|_, _, _| false),
            (&|_, _, _| Some(stone.clone()), &|_, _, _| true),
            (&chests, &|_, dy, _| dy <= 0),
        ];
        for face in vanilla::DIRS {
            for look in &looks {
                for hit_y in [0.0, 0.25, 0.75, 1.0] {
                    for sneak in [false, true] {
                        for (at, solid) in &pats {
                            let g = vanilla::predict(
                                &item,
                                &vanilla::Click {
                                    face,
                                    hit_y,
                                    hit_xz: [0.5, 0.5],
                                    look: *look,
                                    sneak,
                                    at: *at,
                                    solid: *solid,
                                },
                            );
                            h = js::fnv(
                                h,
                                g.map(|g| stc(&g))
                                    .unwrap_or_else(|| "null".into())
                                    .as_bytes(),
                            );
                            h = js::fnv(h, b"\n");
                        }
                    }
                }
            }
        }
        if h as f64 != row.at(1).num().unwrap_or(-1.0) {
            bad.push(format!("predict {item}"));
        }
    }
    report("states", &bad);
}

// ------------------------------------------------------------------------------------------------ blueprints

fn bp_c(bp: &B::Blueprint) -> Json {
    let mut layers: Vec<(i32, u32)> = Vec::new();
    for b in &bp.blocks {
        let line = format!(
            "{},{},{}{}\n",
            b.x,
            b.z,
            b.s,
            if b.nbt.is_some() { ",n" } else { "" }
        );
        match layers.iter_mut().find(|e| e.0 == b.y) {
            Some(e) => e.1 = js::fnv(e.1, line.as_bytes()),
            None => layers.push((b.y, js::fnv(js::FNV0, line.as_bytes()))),
        }
    }
    layers.sort_by_key(|e| e.0);
    let mut order = js::FNV0;
    for b in &bp.blocks {
        order = js::fnv(
            order,
            format!("{},{},{},{}\n", b.x, b.y, b.z, b.s).as_bytes(),
        );
    }
    let nbt: Vec<Json> = bp
        .blocks
        .iter()
        .filter_map(|b| {
            b.nbt.as_ref().map(|n| {
                Json::Arr(vec![
                    jn(b.x as f64),
                    jn(b.y as f64),
                    jn(b.z as f64),
                    n.to_json(),
                ])
            })
        })
        .collect();
    obj(vec![
        (
            "size",
            Json::Arr(bp.size.iter().map(|v| jn(*v as f64)).collect()),
        ),
        (
            "offset",
            bp.offset
                .map(|o| {
                    obj(vec![
                        ("x", jn(o[0] as f64)),
                        ("y", jn(o[1] as f64)),
                        ("z", jn(o[2] as f64)),
                    ])
                })
                .unwrap_or(Json::Null),
        ),
        ("dataVersion", jn(bp.data_version as f64)),
        (
            "palette",
            Json::Arr(
                bp.palette
                    .iter()
                    .map(|p| Json::Str(format!("{}[{}]", p.name, props_c(&p.props))))
                    .collect(),
            ),
        ),
        ("count", jn(bp.blocks.len() as f64)),
        ("order", jn(order as f64)),
        (
            "layers",
            Json::Arr(
                layers
                    .iter()
                    .map(|(y, h)| Json::Arr(vec![jn(*y as f64), jn(*h as f64)]))
                    .collect(),
            ),
        ),
        ("nbt", Json::Arr(nbt)),
    ])
}

fn target_c(t: &Target) -> Json {
    let mut ht = js::FNV0;
    let mut hr = js::FNV0;
    for i in 0..t.n {
        ht = js::fnv(ht, format!("{}\n", t.t[i]).as_bytes());
        hr = js::fnv(
            hr,
            format!("{}\n", rec_c(&Ok(t.recipe_at(i).cloned()))).as_bytes(),
        );
    }
    let cycles = t.cycles();
    let mut hs = js::FNV0;
    for i in 0..t.n {
        let line = match t.supports_of(i) {
            None => "~".to_string(),
            Some(v) => v
                .iter()
                .map(|c| format!("{},{},{}", c[0], c[1], c[2]))
                .collect::<Vec<_>>()
                .join(";"),
        };
        hs = js::fnv(hs, format!("{line}\n").as_bytes());
    }
    let m = machine::machines(t);
    let i3 = |c: [i32; 3]| Json::Arr(c.iter().map(|v| jn(*v as f64)).collect());
    obj(vec![
        (
            "box",
            obj(vec![
                ("x", jn(t.bx[0] as f64)),
                ("y", jn(t.bx[1] as f64)),
                ("z", jn(t.bx[2] as f64)),
                ("sx", jn(t.size[0] as f64)),
                ("sy", jn(t.size[1] as f64)),
                ("sz", jn(t.size[2] as f64)),
            ]),
        ),
        ("n", jn(t.n as f64)),
        (
            "palette",
            Json::Arr(t.palette.iter().map(|p| Json::Str(stc(p))).collect()),
        ),
        ("t", jn(ht as f64)),
        ("recipe", jn(hr as f64)),
        (
            "items",
            Json::Arr(
                t.items
                    .iter()
                    .map(|(k, v)| Json::Arr(vec![Json::Str(k.clone()), jn(*v)]))
                    .collect(),
            ),
        ),
        (
            "portals",
            Json::Arr(
                t.portals
                    .iter()
                    .map(|p| {
                        obj(vec![
                            ("axis", p.axis.clone().map(Json::Str).unwrap_or(Json::Null)),
                            (
                                "cells",
                                Json::Arr(p.cells.iter().map(|c| jn(*c as f64)).collect()),
                            ),
                            ("light", i3(p.light)),
                            ("at", i3(p.at)),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "contents",
            Json::Arr(
                t.contents
                    .iter()
                    .map(|g| {
                        Json::Arr(vec![
                            Json::Str(g.k.clone()),
                            jn(g.i as f64),
                            Json::Str(g.item.clone()),
                            jn(g.count),
                            Json::Bool(g.closed),
                            Json::Arr(
                                g.slots
                                    .iter()
                                    .map(|s| {
                                        Json::Arr(vec![
                                            jn(s.slot),
                                            Json::Str(s.item.clone()),
                                            jn(s.count),
                                        ])
                                    })
                                    .collect(),
                            ),
                            jn(g.all.len() as f64),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "pistons",
            Json::Arr(
                t.pistons
                    .iter()
                    .map(|p| {
                        let op = match pistons::other_phase(t, p) {
                            Err(_) => "ERR".to_string(),
                            Ok(None) => "null".to_string(),
                            Ok(Some(v)) => v
                                .iter()
                                .map(|c| {
                                    format!(
                                        "{},{},{}:{}",
                                        c.x,
                                        c.y,
                                        c.z,
                                        c.state.as_ref().map(stc).unwrap_or_else(|| "~".into())
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(";"),
                        };
                        Json::Arr(vec![
                            jn(p.i as f64),
                            jn(p.at[0] as f64),
                            jn(p.at[1] as f64),
                            jn(p.at[2] as f64),
                            Json::Str(
                                p.f.map(|f| format!("{},{},{}", f[0], f[1], f[2]))
                                    .unwrap_or_else(|| "~".into()),
                            ),
                            Json::Bool(p.sticky),
                            Json::Bool(p.extended),
                            Json::Str(op),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "cycles",
            Json::Arr(
                cycles
                    .iter()
                    .map(|c| Json::Arr(vec![jn(c.cell as f64), jn(c.via as f64)]))
                    .collect(),
            ),
        ),
        ("supports", jn(hs as f64)),
        (
            "machines",
            obj(vec![
                (
                    "gate",
                    Json::Arr(
                        m.gate_order
                            .iter()
                            .map(|p| {
                                let mac = &m.machines[m.gate[p]];
                                let cells = mac
                                    .cells
                                    .iter()
                                    .map(|c| c.to_string())
                                    .collect::<Vec<_>>()
                                    .join(",");
                                Json::Arr(vec![
                                    jn(*p as f64),
                                    jn(mac.id as f64),
                                    jn(mac.cells.len() as f64),
                                    jn(js::fnv(js::FNV0, cells.as_bytes()) as f64),
                                ])
                            })
                            .collect(),
                    ),
                ),
                ("watch", Json::Arr(watch_order(t, m))),
                ("groups", jn(m.groups as f64)),
                ("sources", Json::Arr(sources_order(m))),
            ]),
        ),
    ])
}
/// `[...M.watch]` in insertion order (parts in cell order).
fn watch_order(t: &Target, m: &machine::Machines) -> Vec<Json> {
    let mut keys: Vec<usize> = m.watch.keys().copied().collect();
    keys.sort();
    let _ = t;
    keys.iter()
        .map(|k| Json::Arr(vec![jn(*k as f64), jn(m.watch[k] as f64)]))
        .collect()
}
/// `[...M.sources]`: groups in the order their first source appears.
fn sources_order(m: &machine::Machines) -> Vec<Json> {
    let mut seen = Vec::new();
    for p in &m.gate_order {
        let g = m.group_of[p];
        if !seen.contains(&g) {
            seen.push(g);
        }
    }
    seen.iter()
        .map(|g| {
            Json::Arr(vec![
                jn(*g as f64),
                Json::Arr(m.sources[g].iter().map(|v| jn(*v as f64)).collect()),
            ])
        })
        .collect()
}

#[test]
#[ignore = "retired 2026-12-07: a JS oracle; the TASK-090 builder (main since A0, b4768141) changes this on purpose against the exact Rust server (JS frozen, CLAUDE.md)"]
fn litematic_files_placements_and_targets_equal_js() {
    let f = fixture("work_blueprints.json.gz");
    let mut bad = Vec::new();
    for fx in f.get("files").items() {
        let name = s(fx.get("file"));
        let buf = std::fs::read(format!(
            "{}/tests/fixtures/litematic/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture file");
        check(
            &mut bad,
            &format!("{name} isLitematic"),
            &Json::Bool(L::is_litematic(&buf)),
            fx.get("isLitematic"),
        );
        let parsed = match L::parse(&buf) {
            Ok(p) => p,
            Err(e) => {
                bad.push(format!("{name}: parse failed: {e}"));
                continue;
            }
        };
        let m = &parsed.meta;
        let o = |v: Option<f64>| v.map(jn).unwrap_or(Json::Null);
        let meta = obj(vec![
            ("name", Json::Str(m.name.clone())),
            ("author", Json::Str(m.author.clone())),
            ("version", jn(m.version)),
            ("dataVersion", o(m.data_version)),
            ("totalBlocks", o(m.total_blocks)),
            ("totalVolume", o(m.total_volume)),
            (
                "enclosing",
                m.enclosing
                    .map(|e| obj(vec![("x", jn(e[0])), ("y", jn(e[1])), ("z", jn(e[2]))]))
                    .unwrap_or(Json::Null),
            ),
        ]);
        check(&mut bad, &format!("{name} meta"), &meta, fx.get("meta"));
        for (r, w) in parsed.regions.iter().zip(fx.get("regions").items()) {
            let mut h = js::FNV0;
            for v in &r.idx {
                h = js::fnv(h, format!("{v}\n").as_bytes());
            }
            let xyz = |c: [i32; 3]| {
                obj(vec![
                    ("x", jn(c[0] as f64)),
                    ("y", jn(c[1] as f64)),
                    ("z", jn(c[2] as f64)),
                ])
            };
            let got = obj(vec![
                ("name", Json::Str(r.name.clone())),
                ("pos", xyz(r.pos)),
                ("size", xyz(r.size)),
                ("min", xyz(r.min)),
                (
                    "palette",
                    Json::Arr(
                        r.palette
                            .iter()
                            .map(|p| Json::Str(format!("{}[{}]", p.name, props_c(&p.props))))
                            .collect(),
                    ),
                ),
                ("idx", jn(h as f64)),
                ("tiles", jn(r.tiles.len() as f64)),
                ("entities", jn(r.entities as f64)),
            ]);
            check(&mut bad, &format!("{name} region {}", r.name), &got, w);
        }
        let plain = L::to_blueprint(&parsed, false).expect("toBlueprint");
        check(
            &mut bad,
            &format!("{name} plain"),
            &bp_c(&plain),
            fx.get("plain"),
        );
        let mats = Json::Arr(
            L::materials(&plain)
                .into_iter()
                .map(|(k, n)| Json::Arr(vec![Json::Str(k), jn(n)]))
                .collect(),
        );
        check(
            &mut bad,
            &format!("{name} materials"),
            &mats,
            fx.get("materials"),
        );
        check(
            &mut bad,
            &format!("{name} air"),
            &bp_c(&L::to_blueprint(&parsed, true).expect("toBlueprint")),
            fx.get("air"),
        );
        for pl in fx.get("placements").items() {
            let (rotation, mirror, keep_air) = (
                s(pl.get("rotation")),
                s(pl.get("mirror")),
                pl.get("keepAir").bool() == Some(true),
            );
            let label = format!("{name} {rotation} {mirror} keepAir {keep_air}");
            let (bp, origin, ignored) = L::place(
                &parsed,
                &L::Placement {
                    pos: [100, 64, -200],
                    rotation,
                    mirror,
                    sub_regions: 2,
                },
                keep_air,
            )
            .expect("place");
            let oj = obj(vec![
                ("x", jn(origin[0] as f64)),
                ("y", jn(origin[1] as f64)),
                ("z", jn(origin[2] as f64)),
            ]);
            check(&mut bad, &format!("{label} origin"), &oj, pl.get("origin"));
            check(
                &mut bad,
                &format!("{label} ignored"),
                &jn(ignored as f64),
                pl.get("ignored"),
            );
            check(&mut bad, &format!("{label} bp"), &bp_c(&bp), pl.get("bp"));
            if keep_air {
                match Target::new(&bp, origin) {
                    Ok(t) => check(
                        &mut bad,
                        &format!("{label} target"),
                        &target_c(&t),
                        pl.get("target"),
                    ),
                    Err(e) => bad.push(format!("{label}: Target failed: {e}")),
                }
            }
        }
    }
    report("blueprints", &bad);
}

#[test]
fn blueprint_operations_equal_js() {
    let f = fixture("work_blueprints.json.gz");
    let ops = f.get("ops");
    let mut bad = Vec::new();
    let buf = std::fs::read(format!(
        "{}/tests/fixtures/litematic/sorter-cell.litematic",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture");
    let sorter = L::read(&buf, false).expect("read");
    let ss = |v: &[(&str, &str)]| {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect::<Vec<_>>()
    };
    let mut results: Vec<(String, Result<B::Blueprint, String>)> = Vec::new();
    for t in [0.0, 1.0, 2.0, 3.0, -1.0, 5.0, 1.5, -1.5, 2.5, f64::NAN] {
        results.push((
            format!("rotate {}", js::num_str(t)),
            Ok(B::rotate(&sorter, t)),
        ));
    }
    for a in ["x", "z", "y"] {
        results.push((format!("mirror {a}"), B::mirror(&sorter, a)));
    }
    results.push((
        "replace".into(),
        B::replace(
            &sorter,
            &ss(&[
                ("minecraft:hopper", "minecraft:dropper"),
                ("stone", "minecraft:oak_stairs[facing=east,half=top]"),
                ("minecraft:chest[type=single]", "barrel"),
            ]),
        ),
    ));
    results.push((
        "replace bad".into(),
        B::replace(&sorter, &ss(&[("Bad Name", "stone")])),
    ));
    results.push((
        "remove".into(),
        Ok(B::remove(
            &sorter,
            &["hopper".into(), "minecraft:comparator".into()],
        )),
    ));
    results.push((
        "crop".into(),
        B::crop(&sorter, &[0.0, 0.0, 0.0, 1.0, 2.0, 1.0]),
    ));
    results.push((
        "crop empty".into(),
        B::crop(&sorter, &[2.0, 0.0, 0.0, 1.0, 2.0, 1.0]),
    ));
    results.push((
        "fill".into(),
        B::fill(
            &sorter,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            "minecraft:oak_log[axis=x]",
        ),
    ));
    results.push((
        "fill out".into(),
        B::fill(&sorter, &[0.0, 0.0, 0.0, 99.0, 1.0, 1.0], "stone"),
    ));
    let r1 = B::rotate(&sorter, 1.0);
    results.push((
        "merge".into(),
        B::merge(&[(&sorter, [0, 0, 0]), (&r1, [-2, 1, 3])]),
    ));
    let cell = |x, y, z, b: &str, p: Props| B::Cell {
        x,
        y,
        z,
        block: b.into(),
        props: p,
    };
    results.push((
        "fromCells".into(),
        B::from_cells(&[
            cell(0, 0, 0, "stone", vec![]),
            cell(2, 1, 0, "oak_stairs[facing=west]", vec![]),
            cell(0, 3, 1, "create:x", ss(&[("a", "b")])),
        ]),
    ));
    for ((label, got), want) in results.iter().zip(ops.get("ops").items()) {
        assert_eq!(&s(want.at(0)), label);
        match got {
            Ok(bp) => check(&mut bad, label, &bp_c(bp), want.at(1)),
            Err(e) => check(&mut bad, label, &Json::Str(format!("ERR {e}")), want.at(1)),
        }
    }
    for (st, want) in ops
        .get("states")
        .items()
        .iter()
        .zip(ops.get("parse").items())
    {
        let got = match B::parse_state(&s(st)) {
            Ok(p) => format!("{}[{}]", p.name, props_c(&p.props)),
            Err(_) => "ERR".into(),
        };
        if got != s(want) {
            bad.push(format!(
                "parseState {:?}: js {:?} rust {got:?}",
                s(st),
                s(want)
            ));
        }
    }
    let known = |n: &str| !n.contains("hopper");
    let st = B::stats(&sorter, Some(&known));
    let stj = Json::Arr(vec![
        Json::Arr(st.size.iter().map(|v| jn(*v as f64)).collect()),
        jn(st.blocks as f64),
        Json::Arr(
            st.names
                .iter()
                .map(|(n, c)| Json::Arr(vec![Json::Str(n.clone()), jn(*c as f64)]))
                .collect(),
        ),
        Json::Arr(st.mods.iter().map(|m| Json::Str(m.clone())).collect()),
        jn(st.block_entities as f64),
        Json::Arr(st.unknown.iter().map(|m| Json::Str(m.clone())).collect()),
    ]);
    check(&mut bad, "stats", &stj, ops.get("stats"));
    let (w, d, grid, pal) = B::layer(&sorter, 1).expect("layer");
    let lj = Json::Arr(vec![
        jn(w as f64),
        jn(d as f64),
        Json::Arr(grid.iter().map(|v| jn(*v as f64)).collect()),
        Json::Arr(pal.into_iter().map(Json::Str).collect()),
    ]);
    check(&mut bad, "layer", &lj, ops.get("layer"));
    let cells: Vec<String> = B::cells(&sorter)
        .iter()
        .map(|c| format!("{},{},{},{}[{}]", c.x, c.y, c.z, c.block, props_c(&c.props)))
        .collect();
    check(
        &mut bad,
        "cells",
        &Json::Arr(cells.into_iter().map(Json::Str).collect()),
        ops.get("cells"),
    );
    for (inp, want) in ops.get("rotIn").items().iter().zip(ops.get("rotP").items()) {
        let (name, p) = (s(inp.at(0)), props_of(inp.at(1)));
        let mut parts: Vec<String> = (0..4)
            .map(|q| props_c(&B::rotate_props(&name, &p, q)))
            .collect();
        parts.extend(
            ['x', 'z']
                .iter()
                .map(|a| props_c(&B::mirror_props(&name, &p, *a))),
        );
        let got = parts.join("#");
        if got != s(want) {
            bad.push(format!(
                "rotate/mirror props {name} {}: js {:?} rust {got:?}",
                props_c(&p),
                s(want)
            ));
        }
    }
    // a structure file JS wrote, read here; and Rust's own file read back
    let written = base64(&s(ops.get("written")));
    let back = B::read(&written).expect("read the JS-written file");
    if bp_c(&back).to_string()
        != bp_c(&B::Blueprint {
            offset: None,
            ..sorter.clone()
        })
        .to_string()
    {
        bad.push("the JS-written structure file reads back differently".into());
    }
    let mine = B::read(&B::write(&sorter)).expect("read our own file");
    if bp_c(&mine).to_string()
        != bp_c(&B::Blueprint {
            offset: None,
            ..sorter.clone()
        })
        .to_string()
    {
        bad.push("our structure file reads back differently".into());
    }
    report("ops", &bad);
}

#[test]
fn layout_and_dimensions_equal_js() {
    let f = fixture("work_blueprints.json.gz");
    let mut bad = Vec::new();
    let ly = f.get("layout");
    for ((spec, want), werr) in ly
        .get("specs")
        .items()
        .iter()
        .zip(ly.get("layouts").items())
        .zip(ly.get("layoutErr").items())
    {
        let sp = LY::LayoutSpec {
            kind: s(spec.get("kind")),
            block: spec.get("block").str().map(str::to_string),
            x0: spec.get("x0").num(),
            z0: spec.get("z0").num(),
            x1: spec.get("x1").num(),
            z1: spec.get("z1").num(),
            y: spec.get("y").num(),
            height: spec.get("height").num(),
            dim: spec.get("dim").str().map(str::to_string),
            limits: learned_of(spec.get("limits")),
        };
        match LY::layout(&sp) {
            Ok(r) => {
                let mut h = js::FNV0;
                for c in &r.cells {
                    h = js::fnv(h, format!("{},{},{}\n", c.x, c.y, c.z).as_bytes());
                }
                let got = Json::Arr(vec![
                    obj(vec![
                        ("x", jn(r.origin[0] as f64)),
                        ("y", jn(r.origin[1] as f64)),
                        ("z", jn(r.origin[2] as f64)),
                    ]),
                    Json::Arr(r.size.iter().map(|v| jn(*v as f64)).collect()),
                    jn(r.count as f64),
                    jn(h as f64),
                    Json::Str(r.describe),
                    Json::Str(r.block),
                    Json::Str(r.kind),
                    jn(r.height as f64),
                    Json::Arr(
                        r.boxes
                            .iter()
                            .map(|b| {
                                obj(vec![
                                    ("x0", jn(b[0] as f64)),
                                    ("z0", jn(b[1] as f64)),
                                    ("x1", jn(b[2] as f64)),
                                    ("z1", jn(b[3] as f64)),
                                ])
                            })
                            .collect(),
                    ),
                    r.along
                        .map(|a| Json::Str(a.to_string()))
                        .unwrap_or(Json::Null),
                ]);
                check(&mut bad, &format!("layout {spec}"), &got, want);
            }
            Err(e) => {
                if werr.str() != Some(e.as_str()) {
                    bad.push(format!("layout {spec}: js {werr} rust ERR {e}"));
                }
            }
        }
    }
    let dm = f.get("dims");
    let names: Vec<String> = dm.get("names").items().iter().map(s).collect();
    for (n, want) in names.iter().zip(dm.get("canon").items()) {
        let got = D::canon(Some(n)).map(Json::Str).unwrap_or(Json::Null);
        check(&mut bad, &format!("canon {n:?}"), &got, want);
    }
    let learned: Vec<Option<D::Learned>> =
        dm.get("learned").items().iter().map(learned_of).collect();
    let mut k = 0;
    let profiles = dm.get("profiles").items();
    for n in &names {
        for l in &learned {
            let got = match D::profile(n, *l) {
                Err(_) => Json::Str("ERR".into()),
                Ok(p) => {
                    let pair = |b: Option<[i32; 2]>| {
                        b.map(|b| Json::Arr(vec![jn(b[0] as f64), jn(b[1] as f64)]))
                            .unwrap_or(Json::Null)
                    };
                    Json::Arr(vec![
                        Json::Str(p.name),
                        Json::Str(p.rcon),
                        Json::Bool(p.known),
                        jn(p.min_y as f64),
                        jn(p.max_y as f64),
                        pair(Some(p.work)),
                        pair(p.bedrock_lo),
                        pair(p.bedrock_hi),
                        p.void_below.map(Json::Bool).unwrap_or(Json::Null),
                        jn(p.scale as f64),
                        Json::Bool(p.ceiling),
                        Json::Bool(p.learned),
                    ])
                }
            };
            check(
                &mut bad,
                &format!("profile {n:?} {l:?}"),
                &got,
                &profiles[k],
            );
            k += 1;
        }
    }
    for r in dm.get("ranges").items() {
        let (spec, l, want) = (r.at(0), learned_of(r.at(1)), r.at(2));
        let sp = D::RangeSpec {
            dim: if spec.has("dim") {
                Some(spec.get("dim").str().map(str::to_string))
            } else {
                None
            },
            x0: spec.get("x0").num(),
            x1: spec.get("x1").num(),
            z0: spec.get("z0").num(),
            z1: spec.get("z1").num(),
            y0: spec.get("y0").num(),
            y1: spec.get("y1").num(),
        };
        let got = match D::designate_default(&sp, l) {
            Err(e) => Json::Str(format!("ERR {e}")),
            Ok(r) => Json::Arr(vec![
                Json::Str(r.dim),
                jn(r.x0 as f64),
                jn(r.z0 as f64),
                jn(r.x1 as f64),
                jn(r.z1 as f64),
                jn(r.y0 as f64),
                jn(r.y1 as f64),
                Json::Arr(r.warnings.into_iter().map(Json::Str).collect()),
            ]),
        };
        check(&mut bad, &format!("designate {spec}"), &got, want);
    }
    let mut c = dm.get("conv").items().iter();
    for (a, b) in [
        ("overworld", "nether"),
        ("nether", "overworld"),
        ("end", "overworld"),
        ("overworld", "overworld"),
        ("x:y", "nether"),
    ] {
        for p in [[17.0, 64.0, -9.0], [-1.0, 0.0, -8.0]] {
            let (x, y, z, d, e) = D::convert(p[0], p[1], p[2], a, b).expect("convert");
            let got = Json::Arr(vec![jn(x), jn(y), jn(z), Json::Str(d), Json::Bool(e)]);
            check(
                &mut bad,
                &format!("convert {a} {b}"),
                &got,
                c.next().expect("conv row"),
            );
        }
    }
    report("layout/dims", &bad);
}

fn learned_of(j: &Json) -> Option<D::Learned> {
    Some(D::Learned {
        min_y: j.get("minY").num()?,
        height: j.get("height").num()?,
    })
}
