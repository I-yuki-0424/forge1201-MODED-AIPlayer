//! The builder's L4 on the corpus (FORMAT 7 kinds `bplan`, `bstation`, `bunit`; docs/proposed/bot-rust/corpus.md): a recorded plan is planned
//! again from its blueprint and options, a recorded station choice is made again on the recorded bot's world at that line (the inputs that come
//! from outside the choice, other bots' positions, failed stations, the reach answers, `lateOk`, are the recorded ones).

use super::cells::Abs;
use super::gate;
use super::order::Mode;
use super::plan::{self, Plan};
use super::stations::{self, Choose, Diag, SView, Station};
use super::{Key, View, P3};
use crate::proto::json::Json;
use crate::skills::runner::j;
use std::collections::{HashMap, HashSet};

fn txt(v: &Json) -> String {
    match v {
        Json::Str(s) => s.clone(),
        Json::Null => "null".into(),
        o => o.to_string(),
    }
}
fn c3(v: &Json) -> P3 {
    [
        v.at(0).num().unwrap_or(0.0) as i32,
        v.at(1).num().unwrap_or(0.0) as i32,
        v.at(2).num().unwrap_or(0.0) as i32,
    ]
}
fn n(v: f64) -> Json {
    Json::Num(if v == 0.0 { 0.0 } else { v })
}

/// A plan from a recorded spec (`bplan.spec` / the L3 fixtures): cells [x, y, z, block, [[k, v]...]], origin, zones, mode, window, groundTop,
/// weights, unknown (the blocks `known` refused).
pub fn plan_of_spec(spec: &Json) -> Result<Plan, String> {
    let cells: Vec<Abs> = spec
        .get("cells")
        .items()
        .iter()
        .map(|c| Abs {
            p: c3(c),
            block: txt(c.at(3)),
            props: c
                .at(4)
                .items()
                .iter()
                .map(|e| (txt(e.at(0)), txt(e.at(1))))
                .collect(),
        })
        .collect();
    let unknown: Vec<String> = spec.get("unknown").items().iter().map(txt).collect();
    let known = |b: &str| !unknown.iter().any(|u| u == b);
    let weights: Option<Vec<f64>> = match spec.get("weights") {
        Json::Arr(v) => Some(v.iter().map(|x| x.num().unwrap_or(0.0)).collect()),
        _ => None,
    };
    let o = spec.get("origin");
    let origin = [
        o.get("x").num().unwrap_or(0.0) as i32,
        o.get("y").num().unwrap_or(0.0) as i32,
        o.get("z").num().unwrap_or(0.0) as i32,
    ];
    let opts = plan::Opts {
        known: if unknown.is_empty() {
            None
        } else {
            Some(&known)
        },
        ground_top: spec.get("groundTop").num().map(|v| v as i32),
        zones: spec.get("zones").num().unwrap_or(1.0),
        mode: Mode::of(spec.get("mode").str().unwrap_or("area")),
        window: spec.get("window").num().unwrap_or(0.0),
        weights,
    };
    plan::plan_build(&cells, origin, &opts)
}

/// The recorded shape of a station (record.js `bstation.r`, builder_fixtures.js `stationOut`).
pub fn station_json(st: &Option<Station>) -> Json {
    let Some(st) = st else { return Json::Null };
    j::o(vec![
        ("S", j::arr3(st.s)),
        ("kind", j::s(st.kind.name())),
        (
            "serves",
            j::a(
                st.serves
                    .iter()
                    .map(|v| {
                        j::a(vec![
                            j::i(v.cell as i64),
                            j::s(v.sup.map_or("self", |d| d.name())),
                            v.temp.map_or(Json::Null, j::arr3),
                            j::b(v.jump),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("base", st.base.map_or(Json::Null, j::arr3)),
        (
            "bridge",
            st.bridge.map_or(Json::Null, |b| {
                j::a(vec![
                    j::i(b.g.into()),
                    j::i(b.from[0].into()),
                    j::i(b.from[1].into()),
                    j::i(b.from[2].into()),
                    j::b(b.far),
                ])
            }),
        ),
        ("score", n(st.score)),
    ])
}

/// The diagnostics as the JS object holds them (keys set at least once).
pub fn diag_json(d: &Diag) -> Json {
    j::o(
        d.entries()
            .into_iter()
            .map(|(k, v)| (k, j::i(v.into())))
            .collect(),
    )
}

/// The plan's fingerprint for `bplan` (units and supports in order).
pub fn plan_shape(p: &Plan) -> Json {
    j::o(vec![
        (
            "units",
            j::a(
                p.units
                    .iter()
                    .map(|u| j::a(u.iter().map(|&i| j::i(i as i64)).collect()))
                    .collect(),
            ),
        ),
        (
            "sups",
            j::a(
                p.cells
                    .iter()
                    .map(|c| c.sup.map_or(Json::Null, |d| j::s(d.name())))
                    .collect(),
            ),
        ),
    ])
}

/// A recorded `bstation` made again on `w` (the recorded bot's world at that line): (the answer, the diagnostics, reach queries the
/// recording does not hold).
pub fn replay_station(p: &Plan, w: &mut dyn View, rec: &Json) -> (Json, Json, u32) {
    let todo: Vec<usize> = rec
        .get("todo")
        .items()
        .iter()
        .map(|v| v.num().unwrap_or(0.0) as usize)
        .collect();
    let late = rec.get("lateOk").bool();
    let avoid: Vec<[f64; 3]> = rec
        .get("avoid")
        .items()
        .iter()
        .map(|v| {
            [
                v.at(0).num().unwrap_or(0.0),
                v.at(1).num().unwrap_or(0.0),
                v.at(2).num().unwrap_or(0.0),
            ]
        })
        .collect();
    let skip: HashSet<P3> = rec
        .get("skip")
        .items()
        .iter()
        .filter_map(|v| v.str().and_then(Key::parse).map(|k| k.p))
        .collect();
    let answers: Option<HashMap<P3, bool>> = match rec.get("reach") {
        Json::Arr(v) => Some(
            v.iter()
                .map(|q| (c3(q), q.at(3).bool().unwrap_or(false)))
                .collect(),
        ),
        _ => None,
    };
    let missing = std::cell::Cell::new(0u32);
    let reach = |q: P3| match answers.as_ref().and_then(|a| a.get(&q)) {
        Some(&v) => v,
        None => {
            missing.set(missing.get() + 1);
            false
        }
    };
    let ok =
        |w: &mut dyn View, c: &super::cells::Cell, l: &HashSet<Key>| gate::ready_local(p, c, w, l);
    let first = |w: &mut dyn View, c: &super::cells::Cell| gate::cell_ready(p, late, c, w);
    let mut dg = Diag::default();
    let got = {
        let mut view = SView::new(w, &p.cell_set);
        let ch = Choose {
            from: Some(c3(rec.get("from"))),
            avoid,
            skip,
            ok: Some(&ok),
            first: Some(&first),
            reach: if answers.is_some() {
                Some(&reach)
            } else {
                None
            },
            diag: rec.get("diag").bool().unwrap_or(false),
            ..Choose::default()
        };
        stations::choose_station(&mut view, p, &todo, &ch, &mut dg)
    };
    (station_json(&got), diag_json(&dg), missing.get())
}
