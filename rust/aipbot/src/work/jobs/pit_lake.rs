//! src/work/jobs/pit_lake.js: the coffer-dam. A body of water met by the dig is replaced by blocks (layer by layer, or exactly the given
//! cells under an opened cell), column-complete, from standing places that reach the most cells, the farthest cell first. The walk to a
//! fill station is the caller's ([`StationGo`]: the unit's goToStation, or a plain move_to at the job's end).

use super::pit::{is_fluid, PitBox, PitWorld, C3, SEAL_ITEMS, SEAL_MORE};
use super::pit_env::{fatal, ok_of, reason_of, wv, ExecOpt, Obj, PitEnv};
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::runner::j;
use aipcore::jsmath::hypot;
use std::collections::{HashMap, HashSet, VecDeque};

pub const MAX_CELLS: usize = 4000;
pub const MAX_ROUNDS: u32 = 80;
pub const REACH: f64 = 4.0;
pub const EYE: f64 = 1.62;
pub const MAX_ROW_FAILS: u32 = 5;

const NB6: [C3; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// The levels a fill may touch (`slab`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slab {
    pub lo: i32,
    pub hi: i32,
}

/// pit_lake.js `component(w, box, seeds, isFluid, max, slab)`: (cells, truncated).
pub fn component(
    w: &dyn PitWorld,
    b: &PitBox,
    seeds: &[C3],
    max: usize,
    slab: Option<Slab>,
) -> (Vec<C3>, bool) {
    let lo = slab.map_or(b.bottom, |s| b.bottom.max(s.lo));
    let hi = slab.map_or(b.top + 1, |s| (b.top + 1).min(s.hi));
    let inside = |x: i32, y: i32, z: i32| {
        x >= b.x0 - 1 && x <= b.x1 + 1 && z >= b.z0 - 1 && z <= b.z1 + 1 && y >= lo && y <= hi
    };
    let mut seen: HashSet<C3> = HashSet::new();
    let mut out = Vec::new();
    let mut queue: VecDeque<C3> = VecDeque::new();
    for s in seeds {
        if !seen.contains(s) && inside(s[0], s[1], s[2]) && is_fluid(w, s[0], s[1], s[2]) {
            seen.insert(*s);
            queue.push_back(*s);
        }
    }
    let mut truncated = false;
    while let Some(c) = queue.pop_front() {
        if out.len() >= max {
            truncated = true;
            break;
        }
        out.push(c);
        for d in NB6 {
            let n = [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
            if seen.contains(&n) || !inside(n[0], n[1], n[2]) || !is_fluid(w, n[0], n[1], n[2]) {
                continue;
            }
            seen.insert(n);
            queue.push_back(n);
        }
    }
    (out, truncated)
}

fn solid_at(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    matches!(
        w.kind(x, y, z),
        crate::skills::world::K::Solid | crate::skills::world::K::Partial
    )
}
/// pit_lake.js `hasSupport(w, f)`
pub fn has_support(w: &dyn PitWorld, f: C3) -> bool {
    NB6.iter()
        .any(|d| solid_at(w, f[0] + d[0], f[1] + d[1], f[2] + d[2]))
}

/// pit_lake.js `blocked(w, eye, f)`.
pub fn blocked(w: &dyn PitWorld, eye: [f64; 3], f: C3) -> bool {
    let (tx, ty, tz) = (
        f64::from(f[0]) + 0.5,
        f64::from(f[1]) + 0.5,
        f64::from(f[2]) + 0.5,
    );
    let (dx, dy, dz) = (tx - eye[0], ty - eye[1], tz - eye[2]);
    let len = hypot([dx, dy, dz]);
    if len < 1e-6 {
        return false;
    }
    let n = 1f64.max((len * 4.0).ceil()) as i64;
    for i in 1..n {
        let t = i as f64 / n as f64;
        let (x, y, z) = (
            (eye[0] + dx * t).floor() as i32,
            (eye[1] + dy * t).floor() as i32,
            (eye[2] + dz * t).floor() as i32,
        );
        if x == f[0] && y == f[1] && z == f[2] {
            break;
        }
        if solid_at(w, x, y, z) {
            return true;
        }
    }
    false
}
pub fn eye_of(s: C3) -> [f64; 3] {
    [
        f64::from(s[0]) + 0.5,
        f64::from(s[1]) + EYE,
        f64::from(s[2]) + 0.5,
    ]
}
pub fn dist(eye: [f64; 3], f: C3) -> f64 {
    hypot([
        eye[0] - (f64::from(f[0]) + 0.5),
        eye[1] - (f64::from(f[1]) + 0.5),
        eye[2] - (f64::from(f[2]) + 0.5),
    ])
}

/// pit_lake.js `chooseStation(w, fillable, here, skip)`: (S, gain, score).
pub fn choose_station(
    w: &dyn PitWorld,
    fillable: &[C3],
    here: C3,
    skip: &dyn Fn(C3) -> bool,
) -> Option<(C3, usize, f64)> {
    let mut cand: Vec<(C3, bool)> = Vec::new();
    let mut seen: HashSet<C3> = HashSet::new();
    for f in fillable {
        for dx in -4..=4 {
            for dz in -4..=4 {
                for dy in 0..=5 {
                    let s = [f[0] + dx, f[1] + dy, f[2] + dz];
                    if seen.contains(&s) || skip(s) {
                        continue;
                    }
                    seen.insert(s);
                    cand.push((s, w.standable(s[0], s[1], s[2])));
                }
            }
        }
    }
    let mut best: Option<(C3, usize, f64)> = None;
    for (s, ok) in cand {
        if !ok {
            continue;
        }
        let eye = eye_of(s);
        let mut gain = 0;
        for f in fillable {
            if dist(eye, *f) <= REACH
                && !(f[0] == s[0] && f[2] == s[2] && (f[1] == s[1] || f[1] == s[1] + 1))
                && !blocked(w, eye, *f)
            {
                gain += 1;
            }
        }
        if gain == 0 {
            continue;
        }
        let score = gain as f64
            - 0.12
                * hypot([
                    f64::from(s[0] - here[0]),
                    f64::from(s[1] - here[1]),
                    f64::from(s[2] - here[2]),
                ]);
        if best.is_none_or(|b| score > b.2) {
            best = Some((s, gain, score));
        }
    }
    best
}

/// pit.js `sealItem(env, n)`: the usual blocks first, then the other blocks a dig brings (`SEAL_MORE`), then the temporary block.
///
/// B2 (unit b2pit): the JS gave nothing when the operator's temporary block is set (`only` mode), so a bot with two stacks of pumpkins
/// and no cobblestone yet (the first layers of a box with a pond, T26 mine_b w5) failed every seal and every water rescue with
/// `missing_item`; `temp_item` in `only` mode already offers nothing but the operator's block, so it is asked in both modes.
pub fn seal_item(env: &mut dyn PitEnv, n: f64) -> Option<String> {
    let free = |x: &str| env.have(x) - env.reserved(x);
    if let Some(x) = seal_pick(&free, n) {
        return Some(x.to_string());
    }
    env.temp_item(n as u32)
}

/// B2 (unit b2pittwo): where a seal goes decides its block. Inside the box any block does (the layer's dig takes it out with the rest); outside
/// (the ring, the walls) it stays, so a dug block first and the operator's temporary block only after a harvest was tried (`harvested`):
/// 92 pumpkins sealed the lava lake around a T26 box (mine_b w6, 2026-12-07) and the end scan failed the run on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealChoice {
    Dug(&'static str),
    Temp,
    Harvest,
}

/// The pure choice of [`seal_item_at`].
pub fn seal_choice(
    free: &dyn Fn(&str) -> f64,
    n: f64,
    in_box: bool,
    harvested: bool,
) -> SealChoice {
    match seal_pick(free, n) {
        Some(x) => SealChoice::Dug(x),
        None if in_box || harvested => SealChoice::Temp,
        None => SealChoice::Harvest,
    }
}

/// [`seal_item`] for a cell inside (`in_box`) or outside the box: None outside the box while no harvest was tried and no dug block is held.
pub fn seal_item_at(env: &mut dyn PitEnv, n: f64, in_box: bool, harvested: bool) -> Option<String> {
    let free = |x: &str| env.have(x) - env.reserved(x);
    match seal_choice(&free, n, in_box, harvested) {
        SealChoice::Dug(x) => Some(x.to_string()),
        SealChoice::Temp => env.temp_item(n as u32),
        SealChoice::Harvest => None,
    }
}

/// The block a dig brought that seals (`free` = held less reserved): `SEAL_ITEMS` in order, then `SEAL_MORE`; None = the temporary block.
pub fn seal_pick(free: &dyn Fn(&str) -> f64, n: f64) -> Option<&'static str> {
    SEAL_ITEMS
        .iter()
        .chain(SEAL_MORE.iter())
        .find(|x| free(x) >= n)
        .copied()
}

/// The cell is inside the box's columns and layers.
pub fn in_pit_box(b: &PitBox, c: C3) -> bool {
    c[0] >= b.x0
        && c[0] <= b.x1
        && c[2] >= b.z0
        && c[2] <= b.z1
        && c[1] >= b.bottom
        && c[1] <= b.top
}

/// The walk to a fill station: None when the bot stands there (or cannot be brought closer), else the failure.
pub trait StationGo: Send {
    fn go<'a>(&'a mut self, env: &'a mut dyn PitEnv, s: C3) -> Step<'a, Option<Json>>;
}

/// The end's plain walk (cleanHanging): a move_to with the station's tick budget.
pub struct MoveTo;
impl StationGo for MoveTo {
    fn go<'a>(&'a mut self, env: &'a mut dyn PitEnv, s: C3) -> Step<'a, Option<Json>> {
        Box::pin(async move {
            let m = env
                .exec(
                    "move_to",
                    j::cell(s),
                    ExecOpt::ticks(super::pit::STATION_TICKS),
                )
                .await;
            if ok_of(&m) {
                None
            } else {
                Some(m)
            }
        })
    }
}

/// fillLake's `c`: the box, the layered rule's slab, exact seeds, rounds, the size cap.
#[derive(Clone, Copy, Debug)]
pub struct LakeOpts {
    pub box_: PitBox,
    pub slab: Option<Slab>,
    pub exact: bool,
    pub rounds: u32,
    pub max: usize,
}
impl LakeOpts {
    pub fn of(b: PitBox) -> LakeOpts {
        LakeOpts {
            box_: b,
            slab: None,
            exact: false,
            rounds: MAX_ROUNDS,
            max: MAX_CELLS,
        }
    }
}

/// pit_lake.js `fillLake(c, seeds)`: {ok, cells, filled, stations, harvested, truncated, left, placed, reason?, detail?}.
pub async fn fill_lake(
    env: &mut dyn PitEnv,
    go: &mut dyn StationGo,
    o: &LakeOpts,
    seeds: &[C3],
) -> Json {
    let b = o.box_;
    let grow = |env: &dyn PitEnv, cells0: &[C3]| -> Vec<C3> {
        if o.exact {
            cells0
                .iter()
                .copied()
                .filter(|f| is_fluid(wv(env), f[0], f[1], f[2]))
                .collect()
        } else {
            component(wv(env), &b, cells0, o.max, o.slab).0
        }
    };
    let (body, truncated) = if o.exact {
        let s: Vec<C3> = seeds
            .iter()
            .copied()
            .filter(|f| f[1] >= b.bottom && f[1] <= b.top + 1)
            .collect();
        (grow(env, &s), false)
    } else {
        component(wv(env), &b, seeds, o.max, o.slab)
    };
    let mut stats = Obj::new(vec![
        ("ok", j::b(false)),
        ("cells", j::i(body.len() as i64)),
        ("filled", j::i(0)),
        ("stations", j::i(0)),
        ("harvested", j::i(0)),
        ("truncated", j::b(truncated)),
        ("left", j::i(body.len() as i64)),
        ("placed", j::a(vec![])),
    ]);
    let mut placed_all: Vec<C3> = Vec::new();
    if body.is_empty() {
        stats.set("ok", j::b(true));
        stats.set("left", j::i(0));
        return stats.json();
    }
    let mut banned: HashSet<C3> = HashSet::new();
    // B2 (unit b2pittwo): one failed harvest per fill, then the temporary block outside the box too (a harvest per cell of a lava lake)
    let mut harvest_failed = false;
    let mut cell_fails: HashMap<C3, u32> = HashMap::new();
    let mut row_fails = 0u32;
    let mut cells = body;
    let lowest_of = |env: &dyn PitEnv, cells: &[C3]| -> HashMap<(i32, i32), i32> {
        let mut m: HashMap<(i32, i32), i32> = HashMap::new();
        for f in cells {
            if !is_fluid(wv(env), f[0], f[1], f[2]) {
                continue;
            }
            let e = m.entry((f[0], f[2])).or_insert(f[1]);
            if f[1] < *e {
                *e = f[1];
            }
        }
        m
    };
    let base_ok = |low: &HashMap<(i32, i32), i32>, f: C3| {
        low.get(&(f[0], f[2])).is_some_and(|&lo| f[1] <= lo)
    };
    let done = |env: &dyn PitEnv,
                stats: &Obj,
                placed: &[C3],
                cells: &[C3],
                extra: Vec<(&str, Json)>|
     -> Json {
        let mut s = stats.clone();
        s.set("placed", j::a(placed.iter().map(|&c| j::cell(c)).collect()));
        let left = cells
            .iter()
            .filter(|f| is_fluid(wv(env), f[0], f[1], f[2]))
            .count();
        s.set("left", j::i(left as i64));
        for (k, v) in extra {
            if !v.absent() {
                s.set(k, v);
            }
        }
        s.json()
    };
    for _round in 0..o.rounds {
        if env.cancelled() {
            return done(
                env,
                &stats,
                &placed_all,
                &cells,
                vec![("reason", j::s("cancelled"))],
            );
        }
        cells = grow(env, &cells);
        let rem: Vec<C3> = cells
            .iter()
            .copied()
            .filter(|f| cell_fails.get(f).copied().unwrap_or(0) < 2)
            .collect();
        if cells.is_empty() {
            return done(env, &stats, &placed_all, &cells, vec![("ok", j::b(true))]);
        }
        let low = lowest_of(env, &cells);
        let fillable: Vec<C3> = rem
            .iter()
            .copied()
            .filter(|f| has_support(wv(env), *f) && base_ok(&low, *f))
            .collect();
        if fillable.is_empty() {
            let d = j::o(vec![
                (
                    "why",
                    j::s("fluid with no solid neighbour to place against"),
                ),
                ("cells", j::i(cells.len() as i64)),
            ]);
            return done(
                env,
                &stats,
                &placed_all,
                &cells,
                vec![("reason", j::s("unsupported")), ("detail", d)],
            );
        }
        let here = env.here();
        let st = choose_station(wv(env), &fillable, here, &|k| banned.contains(&k));
        let Some((s, _, _)) = st else {
            let mut deep = 0;
            for f in &cells {
                if let Some(&lo) = low.get(&(f[0], f[2])) {
                    deep = deep.max(f[1] - lo + 1);
                }
            }
            let reason = if stats.num("filled") > 0.0 || stats.num("stations") > 0.0 {
                "too_deep"
            } else {
                "unreachable"
            };
            let d = j::o(vec![
                (
                    "why",
                    j::s("no standing place reaches the bottom of the remaining water"),
                ),
                ("cells", j::i(cells.len() as i64)),
                ("columnDepth", j::i(deep.into())),
            ]);
            return done(
                env,
                &stats,
                &placed_all,
                &cells,
                vec![("reason", j::s(reason)), ("detail", d)],
            );
        };
        stats.add("stations", 1.0);
        if s != here {
            let g = go.go(env, s).await;
            let at = env.here();
            if g.is_some() || at != s {
                banned.insert(s);
                row_fails += 1;
                if row_fails >= MAX_ROW_FAILS {
                    let reason = g
                        .as_ref()
                        .and_then(|g| reason_of(g).map(str::to_string))
                        .unwrap_or_else(|| "unreachable".into());
                    let last = match &g {
                        None => Json::Null,
                        Some(g) => g.get("detail").clone(),
                    };
                    let mut d = vec![("why", j::s("could not stand at the fill stations"))];
                    if g.is_none() || !g.as_ref().is_some_and(|g| g.get("detail").absent()) {
                        d.push(("last", last));
                    }
                    return done(
                        env,
                        &stats,
                        &placed_all,
                        &cells,
                        vec![("reason", j::s(&reason)), ("detail", j::o(d))],
                    );
                }
                continue;
            }
        }
        let eye = eye_of(env.here());
        let mut placed = 0;
        for _guard in 0..120 {
            let low = lowest_of(env, &cells);
            let h = env.here();
            let mut todo: Vec<C3> = cells
                .iter()
                .copied()
                .filter(|f| {
                    is_fluid(wv(env), f[0], f[1], f[2])
                        && cell_fails.get(f).copied().unwrap_or(0) < 2
                        && base_ok(&low, *f)
                        && has_support(wv(env), *f)
                        && dist(eye, *f) <= REACH
                        && !(f[0] == h[0] && f[2] == h[2] && (f[1] == h[1] || f[1] == h[1] + 1))
                        && !blocked(wv(env), eye, *f)
                })
                .collect();
            if todo.is_empty() {
                break;
            }
            todo.sort_by(|a, b| super::pit::js_cmp(dist(eye, *b) - dist(eye, *a)));
            let f = todo[0];
            let inb = in_pit_box(&b, f);
            let mut item = seal_item_at(env, 1.0, inb, harvest_failed);
            if item.is_none() && env.has_run() && env.within().is_some() {
                let items = j::a(SEAL_ITEMS.iter().map(|s| j::s(s)).collect());
                let hv = env.run("harvest", j::o(vec![("items", items)])).await;
                if ok_of(&hv) && truthy(hv.get("detail").get("got")) {
                    stats.add("harvested", 1.0);
                } else {
                    harvest_failed = true;
                }
                item = seal_item_at(env, 1.0, inb, true);
            } else if item.is_none() {
                item = seal_item_at(env, 1.0, inb, true);
            }
            let Some(item) = item else {
                let d = j::o(vec![
                    ("why", j::s("no blocks left to fill the lake with")),
                    ("filled", j::n(stats.num("filled"))),
                ]);
                return done(
                    env,
                    &stats,
                    &placed_all,
                    &cells,
                    vec![("reason", j::s("missing_item")), ("detail", d)],
                );
            };
            let args = |blind: bool| {
                let mut v = vec![
                    ("x", j::i(f[0].into())),
                    ("y", j::i(f[1].into())),
                    ("z", j::i(f[2].into())),
                    ("item", j::s(&item)),
                    ("fluid", j::b(true)),
                    ("temp", j::s("lake")),
                ];
                if blind {
                    v.push(("blind", j::b(true)));
                }
                j::o(v)
            };
            let raw = |t: u64| ExecOpt {
                raw: true,
                max_ticks: Some(t),
                deadline: None,
            };
            let mut p = env.exec("place", args(false), raw(160)).await;
            if !ok_of(&p) && matches!(reason_of(&p), Some("unreachable" | "not_visible" | "stuck"))
            {
                let bl = env.exec("place", args(true), raw(80)).await;
                if ok_of(&bl) {
                    p = bl;
                }
            }
            if ok_of(&p) {
                stats.add("filled", 1.0);
                placed += 1;
                row_fails = 0;
                placed_all.push(f);
                continue;
            }
            if fatal(&p) {
                let r = p.get("reason").clone();
                let d = p.get("detail").clone();
                return done(
                    env,
                    &stats,
                    &placed_all,
                    &cells,
                    vec![("reason", r), ("detail", d)],
                );
            }
            *cell_fails.entry(f).or_insert(0) += 1;
        }
        if placed == 0 {
            banned.insert(s);
            row_fails += 1;
            if row_fails >= MAX_ROW_FAILS {
                let d = j::o(vec![(
                    "why",
                    j::s("nothing could be placed from the fill stations"),
                )]);
                return done(
                    env,
                    &stats,
                    &placed_all,
                    &cells,
                    vec![("reason", j::s("stuck")), ("detail", d)],
                );
            }
        }
    }
    let d = j::o(vec![("why", j::s(&format!("{} stations used", o.rounds)))]);
    done(
        env,
        &stats,
        &placed_all,
        &cells,
        vec![("reason", j::s("timeout")), ("detail", d)],
    )
}

/// JS truthiness of a JSON value (absent / null / false / 0 / "" are false).
pub fn truthy(v: &Json) -> bool {
    match v {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Num(x) => *x != 0.0 && !x.is_nan(),
        Json::Str(s) => !s.is_empty(),
        _ => true,
    }
}

/// The cells of `placed` of a fill's result.
pub fn placed_of(r: &Json) -> Vec<C3> {
    r.get("placed")
        .items()
        .iter()
        .map(|c| {
            [
                c.get("x").num().unwrap_or(0.0) as i32,
                c.get("y").num().unwrap_or(0.0) as i32,
                c.get("z").num().unwrap_or(0.0) as i32,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b2pit_seal_pick_takes_what_the_dig_brought_first() {
        let pack = |v: Vec<(&'static str, f64)>| {
            move |x: &str| v.iter().find(|e| e.0 == x).map_or(0.0, |e| e.1)
        };
        // cobblestone before dirt, dirt before deepslate
        let f = pack(vec![
            ("deepslate", 9.0),
            ("dirt", 3.0),
            ("cobblestone", 1.0),
        ]);
        assert_eq!(seal_pick(&f, 1.0), Some("cobblestone"));
        let f = pack(vec![("deepslate", 9.0), ("dirt", 3.0)]);
        assert_eq!(seal_pick(&f, 1.0), Some("dirt"));
        // the blocks beyond the harvest's list seal too
        let f = pack(vec![("calcite", 2.0), ("pumpkin", 128.0)]);
        assert_eq!(seal_pick(&f, 1.0), Some("calcite"));
        // only pumpkins (the test worlds' temporary block): none of the dug blocks, the caller asks temp_item (in `only` mode too)
        let f = pack(vec![("pumpkin", 128.0)]);
        assert_eq!(seal_pick(&f, 1.0), None);
        // reserved blocks do not count (free = held - reserved)
        let f = pack(vec![("cobblestone", 0.0), ("dirt", 4.0)]);
        assert_eq!(seal_pick(&f, 5.0), None);
        assert_eq!(seal_pick(&f, 4.0), Some("dirt"));
    }

    #[test]
    fn b2pittwo_seal_material_by_position() {
        let b = PitBox {
            x0: 0,
            z0: 0,
            x1: 15,
            z1: 15,
            top: 70,
            bottom: -59,
        };
        // the box and its ring
        assert!(in_pit_box(&b, [0, -59, 15]));
        assert!(!in_pit_box(&b, [-1, -54, 10]));
        assert!(!in_pit_box(&b, [4, -55, 16]));
        assert!(!in_pit_box(&b, [4, -60, 4]));
        let pumpkins = |x: &str| if x == "pumpkin" { 128.0 } else { 0.0 };
        let cobble = |x: &str| match x {
            "cobbled_deepslate" => 3.0,
            "pumpkin" => 128.0,
            _ => 0.0,
        };
        // a dug block wherever it goes
        assert_eq!(
            seal_choice(&cobble, 1.0, true, false),
            SealChoice::Dug("cobbled_deepslate")
        );
        assert_eq!(
            seal_choice(&cobble, 1.0, false, false),
            SealChoice::Dug("cobbled_deepslate")
        );
        // only the temporary block: inside the box it does (the dig takes it out), outside a harvest first, then the temporary block
        assert_eq!(seal_choice(&pumpkins, 1.0, true, false), SealChoice::Temp);
        assert_eq!(
            seal_choice(&pumpkins, 1.0, false, false),
            SealChoice::Harvest
        );
        assert_eq!(seal_choice(&pumpkins, 1.0, false, true), SealChoice::Temp);
    }
}
