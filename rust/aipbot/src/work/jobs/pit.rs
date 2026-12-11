//! src/work/jobs/pit.js, the pure half: the plan of an open pit (regions, lanes, the haul road, the stations of a tile), the cells of a unit,
//! the water rule's fill order, the check of a finished unit and the audit. The behaviour (runUnit, the walk to a station, the end's passes)
//! is in `pit_unit` over [`super::pit_env::PitEnv`]; the job (createPitJob) in `pit_job`. Docs: docs/proposed/bot-rust/pit-jobs.md.
//!
//! Kept as in the JS: a box value that is not an integer is refused by name; `meta.method` is absent for the rows method; the plan's errors
//! are the JS messages (the console shows them).

use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::skills::world::K;
use aipcore::jsmath::hypot;
use std::collections::{HashMap, HashSet};

pub type C3 = [i32; 3];

pub const CHUNK: i32 = 16;
pub const TILE: i32 = 5;
pub const SWEEP_R: f64 = 3.9;
pub const STATION_TICKS: u64 = 600;
pub const MAX_UNITS: i64 = 16_000_000;
pub const EXPERT_BAND: i32 = 2;
pub const MIN_LANE: f64 = 3.0;
pub const LAYER_ROUNDS: u32 = 3;
/// B2 (unit b2pit): the layer gate's rounds for a parked unit (the repair pass retries it once the range is done)
pub const LAYER_ROUNDS_STUCK: u32 = 1;
/// How often the layer gate sends a unit in `state` (DONE or STUCK) back before it leaves it (B2, unit b2pit).
pub fn layer_rounds(state: u8) -> u32 {
    if state == STUCK {
        LAYER_ROUNDS_STUCK
    } else {
        LAYER_ROUNDS
    }
}
pub const LAYER_HOLD_MS: f64 = 4000.0;
pub const AUDIT_BUDGET: usize = 48;
pub const AUDIT_REOPEN_MAX: u32 = 3;
/// B2 (unit b2pit): the longest chain of fills [`seal_bridge`] builds out to a fluid cell with no solid face
pub const SEAL_BRIDGE: usize = 6;
pub const SEAL_ITEMS: [&str; 10] = [
    "cobblestone",
    "cobbled_deepslate",
    "dirt",
    "netherrack",
    "stone",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "deepslate",
];
/// B2 (unit b2pit): more blocks a dig brings that seal as well as `SEAL_ITEMS` (full, no gravity, cheap); tried after them and before the
/// operator's temporary block. Kept apart from `SEAL_ITEMS` because that list is the harvest's argument (the JS parity logs carry it).
pub const SEAL_MORE: [&str; 14] = [
    "mossy_cobblestone",
    "coarse_dirt",
    "rooted_dirt",
    "mud",
    "packed_mud",
    "calcite",
    "dripstone_block",
    "smooth_basalt",
    "basalt",
    "blackstone",
    "sandstone",
    "red_sandstone",
    "terracotta",
    "end_stone",
];

/// crew.js unit states.
pub const PENDING: u8 = 0;
pub const LEASED: u8 = 1;
pub const DONE: u8 = 2;
pub const STUCK: u8 = 3;

/// The world as pit.js reads it (`w.kindAt`, `w.nameAt`).
pub trait PitWorld {
    fn kind(&self, x: i32, y: i32, z: i32) -> K;
    /// the block's name as mineflayer gives it, None where `nameAt` gives null
    fn name(&self, x: i32, y: i32, z: i32) -> Option<String>;
    /// skills/world.js `standable(w, x, y, z)` (`w.avoidFloor`: the env's rule, none by default)
    fn standable(&self, x: i32, y: i32, z: i32) -> bool {
        passable(self.kind(x, y, z))
            && passable(self.kind(x, y + 1, z))
            && self.kind(x, y - 1, z) == K::Solid
    }
}

pub fn bare(n: &str) -> &str {
    n.strip_prefix("minecraft:").unwrap_or(n)
}
/// `PASSABLE.has(kind)`
pub fn passable(k: K) -> bool {
    matches!(k, K::Air | K::Climb)
}
/// pit.js `UNBREAKABLE.test(name || '')` (the name as it is: no prefix stripped)
pub fn unbreakable(n: Option<&str>) -> bool {
    matches!(
        n.unwrap_or(""),
        "bedrock"
            | "barrier"
            | "end_portal_frame"
            | "end_portal"
            | "nether_portal"
            | "command_block"
            | "structure_block"
            | "jigsaw"
    )
}
/// pit.js `NOT_AIR(w, c)`
pub fn not_air(w: &dyn PitWorld, c: C3) -> bool {
    let n = w.name(c[0], c[1], c[2]).filter(|s| !s.is_empty());
    let n = n.as_deref().unwrap_or("air");
    !matches!(bare(n), "air" | "cave_air" | "void_air")
}
/// pit.js `openCell(plan, w, c)`
pub fn open_cell(clear_plants: bool, w: &dyn PitWorld, c: C3) -> bool {
    passable(w.kind(c[0], c[1], c[2])) && !(clear_plants && not_air(w, c))
}
/// pit.js `isFluid`
pub fn is_fluid(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    match w.kind(x, y, z) {
        K::Water | K::Liquid => true,
        K::Danger => w.name(x, y, z).is_some_and(|n| n.contains("lava")),
        _ => false,
    }
}
pub fn is_solid(w: &dyn PitWorld, x: i32, y: i32, z: i32) -> bool {
    w.kind(x, y, z) == K::Solid
}
const N6: [C3; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
const NEIGH4: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

/// pit.js `exposed(w, f, c)`: a fluid cell with an open neighbour other than `c`.
pub fn exposed(w: &dyn PitWorld, f: C3, c: C3) -> bool {
    N6.iter().any(|d| {
        let (x, y, z) = (f[0] + d[0], f[1] + d[1], f[2] + d[2]);
        !(x == c[0] && y == c[1] && z == c[2]) && passable(w.kind(x, y, z))
    })
}

// ---- the plan --------------------------------------------------------------------------------------------------------------------

/// The box {x0, z0, x1, z1, top, bottom} (inclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitBox {
    pub x0: i32,
    pub z0: i32,
    pub x1: i32,
    pub z1: i32,
    pub top: i32,
    pub bottom: i32,
}

impl PitBox {
    /// planPit's checks of the box values (`box.k must be an integer`).
    pub fn of(b: &Json) -> Result<PitBox, String> {
        let mut v = [0i32; 6];
        for (i, k) in ["x0", "z0", "x1", "z1", "top", "bottom"].iter().enumerate() {
            match b.get(k).num() {
                Some(x) if x.fract() == 0.0 && x.abs() <= 2_147_483_647.0 => v[i] = x as i32,
                _ => return Err(format!("box.{k} must be an integer")),
            }
        }
        Ok(PitBox {
            x0: v[0],
            z0: v[1],
            x1: v[2],
            z1: v[3],
            top: v[4],
            bottom: v[5],
        })
    }
    pub fn to_json(&self) -> Json {
        j::o(vec![
            ("x0", j::i(self.x0.into())),
            ("z0", j::i(self.z0.into())),
            ("x1", j::i(self.x1.into())),
            ("z1", j::i(self.z1.into())),
            ("top", j::i(self.top.into())),
            ("bottom", j::i(self.bottom.into())),
        ])
    }
    /// inside the columns and levels
    pub fn has(&self, c: C3) -> bool {
        c[0] >= self.x0
            && c[0] <= self.x1
            && c[2] >= self.z0
            && c[2] <= self.z1
            && c[1] <= self.top
            && c[1] >= self.bottom
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Rows,
    Sweep,
    Expert,
}
impl Method {
    pub fn parse(s: &str) -> Option<Method> {
        match s {
            "rows" => Some(Method::Rows),
            "sweep" => Some(Method::Sweep),
            "expert" => Some(Method::Expert),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Rows => "rows",
            Method::Sweep => "sweep",
            Method::Expert => "expert",
        }
    }
}

/// A rectangle of columns {x0, x1, z0, z1}.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub x1: i32,
    pub z0: i32,
    pub z1: i32,
}

/// A standing place of a sweep tile: {x, z, x0, x1, z0, z1}.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Station {
    pub x: i32,
    pub z: i32,
    pub r: Rect,
}

/// A region's `meta`: its rectangle, the box's levels and the method's own fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub r: Rect,
    pub top: i32,
    pub bottom: i32,
    pub method: Method,
    pub tile: i32,
    pub stations: Vec<Station>,
    pub band: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub id: String,
    pub anchor: [f64; 2],
    pub layers: i64,
    pub rows: i64,
    pub meta: Meta,
}

/// The haul road: cell (x, z) keeps every block at y <= keepTo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Road {
    pub keep: HashMap<(i32, i32), i32>,
    /// in order: (x, z, keepTo)
    pub cells: Vec<(i32, i32, i32)>,
}
impl Road {
    pub fn kept(&self, x: i32, z: i32, y: i32) -> bool {
        self.keep.get(&(x, z)).is_some_and(|&k| y <= k)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub box_: PitBox,
    pub layers: i64,
    pub regions: Vec<Region>,
    pub road: Road,
    pub lanes: usize,
    pub method: Method,
}

/// planPit's options.
#[derive(Clone, Copy, Debug)]
pub struct PlanOpts {
    pub chunk: i32,
    pub lanes: usize,
    pub method: Method,
    pub method_name: Option<&'static str>,
    pub tile: f64,
    pub road: bool,
}
impl Default for PlanOpts {
    fn default() -> Self {
        PlanOpts {
            chunk: CHUNK,
            lanes: 0,
            method: Method::Rows,
            method_name: None,
            tile: f64::from(TILE),
            road: true,
        }
    }
}

fn floor_div(a: i32, b: i32) -> i32 {
    a.div_euclid(b)
}

/// `n.toLocaleString('en')` of an integer.
pub fn grouped(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// pit.js `planPit(box, opts)`; `method` is given as a name to keep the JS check's order (Err: the JS error's message).
pub fn plan_pit(b: &PitBox, method: &str, o: &PlanOpts) -> Result<Plan, String> {
    if b.x1 < b.x0 || b.z1 < b.z0 || b.top < b.bottom {
        return Err("box is empty (x1<x0, z1<z0 or top<bottom)".into());
    }
    let layers = i64::from(b.top) - i64::from(b.bottom) + 1;
    let road = if o.road {
        plan_road(b, layers)?
    } else {
        Road::default()
    };
    let Some(method) = Method::parse(method) else {
        return Err("method is rows, sweep or expert".into());
    };
    if o.tile.fract() != 0.0 || !(1.0..=7.0).contains(&o.tile) {
        return Err("tile 1..7".into());
    }
    let tile = o.tile as i32;
    let mk = |id: String, r: Rect| -> Region {
        let anchor = [f64::from(r.x0 + r.x1) / 2.0, f64::from(r.z0 + r.z1) / 2.0];
        let meta = |m: Method, stations: Vec<Station>| Meta {
            r,
            top: b.top,
            bottom: b.bottom,
            method: m,
            tile,
            stations,
            band: EXPERT_BAND,
        };
        match method {
            Method::Expert => Region {
                id,
                anchor,
                layers: (layers + i64::from(EXPERT_BAND) - 1) / i64::from(EXPERT_BAND),
                rows: 1,
                meta: meta(Method::Expert, Vec::new()),
            },
            Method::Rows => Region {
                id,
                anchor,
                layers,
                rows: i64::from(r.z1 - r.z0 + 1),
                meta: meta(Method::Rows, Vec::new()),
            },
            Method::Sweep => {
                let st = stations_of(&r, tile);
                Region {
                    id,
                    anchor,
                    layers,
                    rows: st.len() as i64,
                    meta: meta(Method::Sweep, st),
                }
            }
        }
    };
    let mut regions = Vec::new();
    let chunk = o.chunk;
    for cx in floor_div(b.x0, chunk)..=floor_div(b.x1, chunk) {
        for cz in floor_div(b.z0, chunk)..=floor_div(b.z1, chunk) {
            regions.push(mk(
                format!("c{cx}_{cz}"),
                Rect {
                    x0: b.x0.max(cx * chunk),
                    x1: b.x1.min(cx * chunk + chunk - 1),
                    z0: b.z0.max(cz * chunk),
                    z1: b.z1.min(cz * chunk + chunk - 1),
                },
            ));
        }
    }
    let mut lanes_n = regions.len();
    if o.lanes > regions.len() {
        let l = lane_boxes(b, o.lanes);
        if l.len() > regions.len() {
            lanes_n = l.len();
            regions = l
                .into_iter()
                .enumerate()
                .map(|(i, r)| mk(format!("l{i}"), r))
                .collect();
        }
    }
    let units: i64 = regions.iter().map(|r| r.layers * r.rows).sum();
    if units > MAX_UNITS {
        return Err(format!(
            "this pit is {} units of work (the ledger holds at most {}): dig it in two steps (a shallower range first), or make it smaller",
            grouped(units),
            grouped(MAX_UNITS)
        ));
    }
    Ok(Plan {
        box_: *b,
        layers,
        regions,
        road,
        lanes: lanes_n,
        method,
    })
}

/// pit.js `laneBoxes(box, n)`.
pub fn lane_boxes(b: &PitBox, n: usize) -> Vec<Rect> {
    let w = f64::from(b.x1 - b.x0 + 1);
    let d = f64::from(b.z1 - b.z0 + 1);
    let mut best: Option<(usize, usize, f64)> = None;
    for cx in 1..=n {
        let mut cz = 1;
        while cx * cz <= n {
            if (w / cx as f64) < MIN_LANE && cx > 1 || (d / cz as f64) < MIN_LANE && cz > 1 {
                cz += 1;
                continue;
            }
            let count = cx * cz;
            let shape = ((w / cx as f64) / (d / cz as f64)).ln().abs();
            let score = (n - count) as f64 * 10.0 + shape;
            if best.is_none_or(|bb| score < bb.2) {
                best = Some((cx, cz, score));
            }
            cz += 1;
        }
    }
    let Some((bcx, bcz, _)) = best else {
        return vec![Rect {
            x0: b.x0,
            x1: b.x1,
            z0: b.z0,
            z1: b.z1,
        }];
    };
    let cut = |lo: i32, len: f64, k: usize| -> Vec<(i32, i32)> {
        (0..k)
            .map(|i| {
                (
                    lo + (len * i as f64 / k as f64).floor() as i32,
                    lo + (len * (i + 1) as f64 / k as f64).floor() as i32 - 1,
                )
            })
            .collect()
    };
    let mut out = Vec::new();
    for (xa, xb) in cut(b.x0, w, bcx) {
        for (za, zb) in cut(b.z0, d, bcz) {
            out.push(Rect {
                x0: xa,
                x1: xb,
                z0: za,
                z1: zb,
            });
        }
    }
    out
}

/// pit.js `ringPath`.
pub fn ring_path(x0: i32, z0: i32, x1: i32, z1: i32) -> Vec<(i32, i32)> {
    let (w, h) = (x1 - x0 + 1, z1 - z0 + 1);
    let mut p = Vec::new();
    for x in x0..=x1 {
        p.push((x, z0));
    }
    for z in z0 + 1..=z1 {
        p.push((x1, z));
    }
    if h > 1 {
        for x in (x0..x1).rev() {
            p.push((x, z1));
        }
    }
    if w > 1 {
        let mut z = z1 - 1;
        while z > z0 {
            p.push((x0, z));
            z -= 1;
        }
    }
    p
}

/// pit.js `planRoad(box, layers)`.
pub fn plan_road(b: &PitBox, layers: i64) -> Result<Road, String> {
    let mut path = Vec::new();
    let mut k = 0;
    while b.x0 + k <= b.x1 - k && b.z0 + k <= b.z1 - k && (path.len() as i64) < layers {
        path.extend(ring_path(b.x0 + k, b.z0 + k, b.x1 - k, b.z1 - k));
        k += 1;
    }
    if layers > path.len() as i64 {
        return Err(format!("pit {layers} deep needs a haul road of {layers} cells; the box has room for only {} (make the box wider, or dig less deep)", path.len()));
    }
    let mut road = Road::default();
    for (i, &(x, z)) in path.iter().take(layers as usize).enumerate() {
        let keep_to = b.top - i as i32;
        road.keep.insert((x, z), keep_to);
        road.cells.push((x, z, keep_to));
    }
    Ok(road)
}

/// pit.js `stationsOf(r, tile)`: middle first.
pub fn stations_of(r: &Rect, tile: i32) -> Vec<Station> {
    let cut = |lo: i32, hi: i32| -> Vec<(i32, i32)> {
        let len = hi - lo + 1;
        let n = (f64::from(len) / f64::from(tile)).ceil() as i32;
        (0..n)
            .map(|i| {
                (
                    lo + (f64::from(len) * f64::from(i) / f64::from(n)).floor() as i32,
                    lo + (f64::from(len) * f64::from(i + 1) / f64::from(n)).floor() as i32 - 1,
                )
            })
            .collect()
    };
    let (cx, cz) = (f64::from(r.x0 + r.x1) / 2.0, f64::from(r.z0 + r.z1) / 2.0);
    let mut out = Vec::new();
    for (xa, xb) in cut(r.x0, r.x1) {
        for (za, zb) in cut(r.z0, r.z1) {
            out.push(Station {
                x: (xa + xb) >> 1,
                z: (za + zb) >> 1,
                r: Rect {
                    x0: xa,
                    x1: xb,
                    z0: za,
                    z1: zb,
                },
            });
        }
    }
    out.sort_by(|a, b| {
        let d = hypot([f64::from(a.x) - cx, f64::from(a.z) - cz])
            - hypot([f64::from(b.x) - cx, f64::from(b.z) - cz]);
        js_cmp(d)
            .then_with(|| a.x.cmp(&b.x))
            .then_with(|| a.z.cmp(&b.z))
    });
    out
}

/// A JS comparator's number as an ordering (`a - b || ...`: 0 and NaN fall through).
pub fn js_cmp(d: f64) -> std::cmp::Ordering {
    if d < 0.0 {
        std::cmp::Ordering::Less
    } else if d > 0.0 {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

/// The cells of a unit (`unitCells`) and, for a sweep unit, the station cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cells {
    pub cells: Vec<C3>,
    pub station: Option<C3>,
}

/// pit.js `unitCells(plan, region, u)`.
pub fn unit_cells(plan: &Plan, region: &Region, u: i64) -> Cells {
    let m = &region.meta;
    let rows = region.rows.max(1);
    let layer = (u / rows) as i32;
    let row = (u % rows) as usize;
    let y = m.top - layer;
    match m.method {
        Method::Expert => {
            let top = m.top - m.band * layer;
            let mut out = Vec::new();
            let mut yy = top;
            while yy > top - m.band && yy >= m.bottom {
                for x in m.r.x0..=m.r.x1 {
                    for z in m.r.z0..=m.r.z1 {
                        if plan.road.kept(x, z, yy) {
                            continue;
                        }
                        out.push([x, yy, z]);
                    }
                }
                yy -= 1;
            }
            Cells {
                cells: out,
                station: None,
            }
        }
        Method::Sweep => {
            let Some(st) = m.stations.get(row) else {
                return Cells::default();
            };
            let mut cells: Vec<(C3, f64)> = Vec::new();
            for x in st.r.x0..=st.r.x1 {
                for z in st.r.z0..=st.r.z1 {
                    if !plan.road.kept(x, z, y) {
                        cells.push(([x, y, z], hypot([f64::from(x - st.x), f64::from(z - st.z)])));
                    }
                }
            }
            cells.sort_by(|a, b| {
                js_cmp(a.1 - b.1)
                    .then_with(|| a.0[0].cmp(&b.0[0]))
                    .then_with(|| a.0[2].cmp(&b.0[2]))
            });
            let out: Vec<C3> = cells.into_iter().map(|c| c.0).collect();
            Cells {
                station: out.first().copied(),
                cells: out,
            }
        }
        Method::Rows => {
            let z = m.r.z0 + row as i32;
            let mut out = Vec::new();
            for x in m.r.x0..=m.r.x1 {
                if plan.road.kept(x, z, y) {
                    continue;
                }
                out.push([x, y, z]);
            }
            if row % 2 == 1 {
                out.reverse();
            }
            Cells {
                cells: out,
                station: None,
            }
        }
    }
}

/// pit.js `lineCells(from, to, y)`: along x first, then z.
pub fn line_cells(from: C3, to: C3, y: i32) -> Vec<C3> {
    let (mut x, mut z) = (from[0], from[2]);
    let mut out = Vec::new();
    while x != to[0] {
        x += (to[0] - x).signum();
        out.push([x, y, z]);
    }
    while z != to[2] {
        z += (to[2] - z).signum();
        out.push([x, y, z]);
    }
    out
}

// ---- the water rule ------------------------------------------------------------------------------------------------------------

/// sealPlan / orderFill's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fill {
    pub fill: Vec<C3>,
    pub unsupported: Vec<C3>,
}

/// pit.js `sealPlan(w, cells)`: the neighbours' fluid first, the cells' own last (a Map's order: a re-set key moves to the end).
pub fn seal_plan(w: &dyn PitWorld, cells: &[C3]) -> Fill {
    let mut want: Vec<C3> = Vec::new();
    for c in cells {
        for d in NEIGH4 {
            let q = [c[0] + d[0], c[1], c[2] + d[1]];
            if is_fluid(w, q[0], q[1], q[2]) && !want.contains(&q) {
                want.push(q);
            }
        }
    }
    for c in cells {
        if is_fluid(w, c[0], c[1], c[2]) {
            want.retain(|q| q != c);
            want.push(*c);
        }
    }
    order_fill(w, &want)
}

/// B2 (unit b2pit): a fluid cell with no solid face (`Fill::unsupported`: a pond deeper than one block, lava over a cave) cannot take a
/// block, since vanilla places a block only against a neighbour's face; fluid cells are replaceable, so the fill is built out to it from
/// the nearest solid face. The cells to fill, the supported end first and `f` last: the shortest chain through fluid cells (six
/// neighbours, none of `avoid`, the dug cell) from `f` to a fluid cell that touches a solid block; None when no chain of at most `max`
/// cells exists.
pub fn seal_bridge(w: &dyn PitWorld, f: C3, avoid: &[C3], max: usize) -> Option<Vec<C3>> {
    let touches = |q: C3| {
        N6.iter()
            .any(|d| is_solid(w, q[0] + d[0], q[1] + d[1], q[2] + d[2]))
    };
    let mut prev: HashMap<C3, C3> = HashMap::new();
    let mut seen: HashSet<C3> = HashSet::from([f]);
    let mut frontier = vec![f];
    for _ in 0..max {
        let mut next = Vec::new();
        for &q in &frontier {
            if touches(q) {
                let mut out = vec![q];
                let mut k = q;
                while let Some(&p) = prev.get(&k) {
                    out.push(p);
                    k = p;
                }
                return Some(out);
            }
            // down first, then the sides, then up: the chain rests on what is below where it can
            for d in [
                [0, -1, 0],
                [1, 0, 0],
                [-1, 0, 0],
                [0, 0, 1],
                [0, 0, -1],
                [0, 1, 0],
            ] {
                let n = [q[0] + d[0], q[1] + d[1], q[2] + d[2]];
                if seen.contains(&n) || avoid.contains(&n) || !is_fluid(w, n[0], n[1], n[2]) {
                    continue;
                }
                seen.insert(n);
                prev.insert(n, q);
                next.push(n);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    None
}

/// The cells of `sp` to fill in order with every unsupported cell reached by its [`seal_bridge`] (B2, unit b2pit): `fill` first, then the
/// chains (a cell once); Err(the cells no chain reaches).
pub fn seal_list(
    w: &dyn PitWorld,
    sp: &Fill,
    avoid: &[C3],
    max: usize,
) -> Result<Vec<C3>, Vec<C3>> {
    let mut out = sp.fill.clone();
    let mut lost = Vec::new();
    for &h in &sp.unsupported {
        if out.contains(&h) {
            continue;
        }
        match seal_bridge(w, h, avoid, max) {
            Some(chain) => {
                for q in chain {
                    if !out.contains(&q) {
                        out.push(q);
                    }
                }
            }
            None => lost.push(h),
        }
    }
    if lost.is_empty() {
        Ok(out)
    } else {
        Err(lost)
    }
}

/// pit.js `orderFill(w, cells)`.
pub fn order_fill(w: &dyn PitWorld, cells: &[C3]) -> Fill {
    const SIDES: [C3; 6] = [
        [0, -1, 0],
        [1, 0, 0],
        [-1, 0, 0],
        [0, 0, 1],
        [0, 0, -1],
        [0, 1, 0],
    ];
    let mut todo = cells.to_vec();
    let mut order = Vec::new();
    let mut filled: HashSet<C3> = HashSet::new();
    let mut progress = true;
    while !todo.is_empty() && progress {
        progress = false;
        let mut i = 0;
        while i < todo.len() {
            let t = todo[i];
            let ok = SIDES.iter().any(|d| {
                let q = [t[0] + d[0], t[1] + d[1], t[2] + d[2]];
                filled.contains(&q) || is_solid(w, q[0], q[1], q[2])
            });
            if ok {
                order.push(t);
                filled.insert(t);
                todo.remove(i);
                progress = true;
            } else {
                i += 1;
            }
        }
    }
    Fill {
        fill: order,
        unsupported: todo,
    }
}

// ---- the checks of finished units ------------------------------------------------------------------------------------------------

/// The plan's shared state (`plan.accepted`, `plan.clearPlants`, the lake's and the tree pass's records, the wrap-up).
#[derive(Clone, Debug, Default)]
pub struct PitState {
    pub clear_plants: bool,
    /// cells left on purpose (fixtures, floaters, supports): the checks do not send a unit back for them
    pub accepted: HashSet<C3>,
    /// `plan.trees`: region -> {busy, by, done, again, n, error}
    pub trees: HashMap<String, TreeMark>,
    pub tree_failed: HashSet<C3>,
    /// `plan.lakeFilled`: the lake fill's blocks (in the order placed: the job's end walks them)
    pub lake_filled: Vec<C3>,
    /// `plan.floorPending`: key order kept
    pub floor_pending: Vec<C3>,
    pub floor_pending_on: bool,
    pub wrapping: bool,
    pub end_report: Json,
}

impl PitState {
    pub fn lake_has(&self, c: C3) -> bool {
        self.lake_filled.contains(&c)
    }
    pub fn lake_add(&mut self, c: C3) {
        if !self.lake_filled.contains(&c) {
            self.lake_filled.push(c);
        }
    }
    pub fn lake_delete(&mut self, c: C3) {
        self.lake_filled.retain(|q| *q != c);
    }
}

/// One region's mark of the tree pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeMark {
    pub busy: bool,
    pub by: Option<String>,
    pub done: bool,
    pub again: bool,
    pub n: u32,
    pub error: Option<String>,
}

/// B2 (unit b2pittwo): the cells of unit `u` the box's grader still counts (mine_b `layerClean`: every block that is not air, the cells the
/// unit left on purpose (`accepted`: floaters, supports) and fluids included); unloaded and unbreakable cells are not counted. A unit, and so
/// the box, is finished only when this is empty: the cells `cell_state` forgives were the dirty layers no check reported (T26 mine_b w4
/// y 11 / 29 / 43, 2026-12-07).
pub fn unit_left(plan: &Plan, region: &Region, u: i64, w: &dyn PitWorld) -> Vec<C3> {
    unit_cells(plan, region, u)
        .cells
        .into_iter()
        .filter(|c| cell_left(w, *c))
        .collect()
}

/// One cell of [`unit_left`]: loaded, not air and breakable.
pub fn cell_left(w: &dyn PitWorld, c: C3) -> bool {
    if w.kind(c[0], c[1], c[2]) == K::Unknown || !not_air(w, c) {
        return false;
    }
    let name = w.name(c[0], c[1], c[2]);
    // B2 (unit b2mineb): a box or bed the pit never placed is a fixture `mine` refuses (block.rs `refusal`) and the grader keeps
    // (scripts/t26/fixtures_kept.js): no pass goes after it
    !unbreakable(name.as_deref())
        && !name
            .as_deref()
            .is_some_and(|n| crate::skills::options::is_box(n) || crate::skills::options::is_bed(n))
}

/// B2 (unit b2pittwo): the cells the leftover pass goes after for a unit: what the checks see (`wrong`) and the cells left on purpose that
/// are still there, in that order, no fluid (the seal and the lake fill deal with those).
pub fn leftover_targets(st: &PitState, wrong: &[C3], left: &[C3], w: &dyn PitWorld) -> Vec<C3> {
    let mut out: Vec<C3> = Vec::new();
    for &c in wrong
        .iter()
        .chain(left.iter().filter(|c| st.accepted.contains(*c)))
    {
        if !out.contains(&c) && !is_fluid(w, c[0], c[1], c[2]) {
            out.push(c);
        }
    }
    out
}

/// pit.js `cellState(plan, region, u, w)`.
pub fn cell_state(
    plan: &Plan,
    st: &PitState,
    region: &Region,
    u: i64,
    w: &dyn PitWorld,
) -> (Vec<C3>, usize) {
    let mut wrong = Vec::new();
    let mut unknown = 0;
    for c in unit_cells(plan, region, u).cells {
        let k = w.kind(c[0], c[1], c[2]);
        if k == K::Unknown {
            unknown += 1;
            continue;
        }
        if (passable(k) && !(st.clear_plants && not_air(w, c)))
            || unbreakable(w.name(c[0], c[1], c[2]).as_deref())
        {
            continue;
        }
        if st.accepted.contains(&c) {
            continue;
        }
        wrong.push(c);
    }
    (wrong, unknown)
}

/// The ledger as the pit's checks use it (crew.js `Ledger`: `regions.get(id)` {rows, n, state, doneN}, `requeueUnit`, `reopen`).
pub trait PitLedger {
    /// (rows, n, doneN) of a region
    fn region(&self, id: &str) -> Option<(i64, i64, i64)>;
    fn state(&self, id: &str, u: i64) -> u8;
    fn requeue_unit(&mut self, id: &str, u: i64, now: f64, hold_ms: f64) -> bool;
    fn reopen(&mut self, id: &str, u: i64, now: f64) -> bool;
}

/// The audit's and the sweep's state (`auditState`: cursor per region, counts per "region:unit", the layer gate's rounds).
#[derive(Clone, Debug, Default)]
pub struct AuditState {
    pub cursor: HashMap<String, i64>,
    pub counts: HashMap<String, u32>,
    pub layer: HashMap<String, u32>,
}

/// One reopened unit (or given up) as the audit reports it: {region, unit, cells (first 4), n?}.
pub fn cells_json(c: &[C3]) -> Json {
    j::a(c.iter().take(4).map(|&q| j::cell(q)).collect())
}

/// pit.js `audit(plan, ledger, w, now, state, {budget, full, maxReopen})`: {checked, reopened, gaveUp}.
#[allow(clippy::too_many_arguments)]
pub fn audit(
    plan: &Plan,
    st: &PitState,
    ledger: &mut dyn PitLedger,
    w: &dyn PitWorld,
    now: f64,
    state: &mut AuditState,
    budget: usize,
    full: bool,
    max_reopen: u32,
) -> Json {
    let mut checked = 0usize;
    let (mut reopened, mut gave_up) = (Vec::new(), Vec::new());
    for region in &plan.regions {
        let Some((_, n, done_n)) = ledger.region(&region.id) else {
            continue;
        };
        if done_n == 0 {
            continue;
        }
        let mut i = if full {
            0
        } else {
            state.cursor.get(&region.id).copied().unwrap_or(0)
        };
        let mut scanned = 0;
        while scanned < n && (full || checked < budget) {
            if ledger.state(&region.id, i) == DONE {
                checked += 1;
                let (bad, _) = cell_state(plan, st, region, i, w);
                if !bad.is_empty() {
                    let key = format!("{}:{i}", region.id);
                    let c = state.counts.get(&key).copied().unwrap_or(0);
                    if c >= max_reopen {
                        if c == max_reopen {
                            state.counts.insert(key, c + 1);
                            gave_up.push(j::o(vec![
                                ("region", j::s(&region.id)),
                                ("unit", j::i(i)),
                                ("cells", cells_json(&bad)),
                            ]));
                        }
                    } else if ledger.reopen(&region.id, i, now) {
                        state.counts.insert(key, c + 1);
                        reopened.push(j::o(vec![
                            ("region", j::s(&region.id)),
                            ("unit", j::i(i)),
                            ("cells", cells_json(&bad)),
                            ("n", j::i(bad.len() as i64)),
                        ]));
                    }
                }
            }
            scanned += 1;
            i = (i + 1) % n;
        }
        if !full {
            state.cursor.insert(region.id.clone(), i);
        }
    }
    j::o(vec![
        ("checked", j::i(checked as i64)),
        ("reopened", j::a(reopened)),
        ("gaveUp", j::a(gave_up)),
    ])
}

/// The plan as JSON (the L3 fixtures' shape): {box, layers, lanes, method, regions: [{id, anchor, layers, rows, meta}], road: [[x, z, keepTo]]}.
/// A region's meta as the JS object (the plan's `meta`: x0 x1 z0 z1 top bottom, and method / band or method / tile / stations).
pub fn meta_json(m: &Meta) -> Json {
    let mut v = vec![
        ("x0", j::i(m.r.x0.into())),
        ("x1", j::i(m.r.x1.into())),
        ("z0", j::i(m.r.z0.into())),
        ("z1", j::i(m.r.z1.into())),
        ("top", j::i(m.top.into())),
        ("bottom", j::i(m.bottom.into())),
    ];
    match m.method {
        Method::Rows => {}
        Method::Expert => {
            v.push(("method", j::s("expert")));
            v.push(("band", j::i(m.band.into())));
        }
        Method::Sweep => {
            v.push(("method", j::s("sweep")));
            v.push(("tile", j::i(m.tile.into())));
            v.push((
                "stations",
                j::a(
                    m.stations
                        .iter()
                        .map(|s| {
                            j::o(vec![
                                ("x", j::i(s.x.into())),
                                ("z", j::i(s.z.into())),
                                ("x0", j::i(s.r.x0.into())),
                                ("x1", j::i(s.r.x1.into())),
                                ("z0", j::i(s.r.z0.into())),
                                ("z1", j::i(s.r.z1.into())),
                            ])
                        })
                        .collect(),
                ),
            ));
        }
    }
    j::o(v)
}

impl crate::work::bot::worker::MetaJson for Meta {
    fn meta_json(&self) -> Json {
        meta_json(self)
    }
}

pub fn plan_json(p: &Plan) -> Json {
    let meta = meta_json;
    j::o(vec![
        ("box", p.box_.to_json()),
        ("layers", j::i(p.layers)),
        ("lanes", j::i(p.lanes as i64)),
        ("method", j::s(p.method.as_str())),
        (
            "regions",
            j::a(
                p.regions
                    .iter()
                    .map(|r| {
                        j::o(vec![
                            ("id", j::s(&r.id)),
                            (
                                "anchor",
                                j::o(vec![("x", j::n(r.anchor[0])), ("z", j::n(r.anchor[1]))]),
                            ),
                            ("layers", j::i(r.layers)),
                            ("rows", j::i(r.rows)),
                            ("meta", meta(&r.meta)),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "road",
            j::a(
                p.road
                    .cells
                    .iter()
                    .map(|&(x, z, k)| j::arr3([x, z, k]))
                    .collect(),
            ),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_and_road() {
        assert_eq!(ring_path(0, 0, 2, 1).len(), 6);
        assert_eq!(ring_path(0, 0, 0, 3).len(), 4);
        let b = PitBox {
            x0: 0,
            z0: 0,
            x1: 3,
            z1: 3,
            top: 70,
            bottom: 50,
        };
        let r = plan_road(&b, 21);
        assert!(r.is_err(), "16 cells around a 4 x 4 box");
        let b2 = PitBox { bottom: 60, ..b };
        let r = plan_road(&b2, 11).expect("road");
        assert_eq!(r.cells[0], (0, 0, 70));
        assert_eq!(r.cells[10], (0, 2, 60));
    }

    /// A world of named cells: `w` water, `s` stone, else air.
    struct Cells(HashMap<C3, char>);
    impl PitWorld for Cells {
        fn kind(&self, x: i32, y: i32, z: i32) -> K {
            match self.0.get(&[x, y, z]) {
                Some('w') => K::Water,
                Some('s') => K::Solid,
                _ => K::Air,
            }
        }
        fn name(&self, x: i32, y: i32, z: i32) -> Option<String> {
            Some(
                match self.0.get(&[x, y, z]) {
                    Some('w') => "water",
                    Some('s') => "stone",
                    _ => "air",
                }
                .to_string(),
            )
        }
    }
    /// A pond `d` deep in a 7 x 7 stone basin (water x, z 1..=5, y 1..=d; stone floor y 0 and walls), dug cell (0, d, 3) open (air).
    fn pond(d: i32) -> Cells {
        let mut m = HashMap::new();
        for x in -1..=6 {
            for z in 0..=6 {
                m.insert([x, 0, z], 's');
                for y in 1..=d {
                    let inside = (1..=5).contains(&x) && (1..=5).contains(&z);
                    m.insert([x, y, z], if inside { 'w' } else { 's' });
                }
            }
        }
        m.remove(&[0, d, 3]);
        Cells(m)
    }

    #[test]
    fn b2pit_bridge_builds_out_from_the_nearest_solid_face() {
        // the water next to the dug cell, four deep: no solid face beside (1, 4, 3) but the stone wall at x 0 below the dug cell
        let w = pond(4);
        let sp = seal_plan(&w, &[[0, 4, 3]]);
        assert!(sp.fill.is_empty());
        assert_eq!(sp.unsupported, vec![[1, 4, 3]]);
        // (0, 4, 3) is the dug cell; the wall under it, (0, 3, 3), is a face of (1, 3, 3): fill that first, then (1, 4, 3) against it
        let chain = seal_bridge(&w, [1, 4, 3], &[[0, 4, 3]], SEAL_BRIDGE).expect("a chain");
        assert_eq!(chain, vec![[1, 3, 3], [1, 4, 3]]);
        // every cell of the chain is placed against a solid face or the cell before it
        let mut solid: HashSet<C3> = HashSet::new();
        for q in &chain {
            let ok = N6.iter().any(|d| {
                let n = [q[0] + d[0], q[1] + d[1], q[2] + d[2]];
                is_solid(&w, n[0], n[1], n[2]) || solid.contains(&n)
            });
            assert!(ok, "{q:?} has a face to be placed against");
            solid.insert(*q);
        }
        let list = seal_list(&w, &sp, &[[0, 4, 3]], SEAL_BRIDGE).expect("sealed");
        assert_eq!(list.last(), Some(&[1, 4, 3]));
    }

    #[test]
    fn b2pit_bridge_reaches_down_through_deep_water_and_stops_at_its_bound() {
        // a free-standing water column: the cell at the top reaches the floor 5 cells down, the bound 3 does not
        let mut m = HashMap::new();
        for y in 1..=6 {
            m.insert([0, y, 0], 'w');
        }
        m.insert([0, 0, 0], 's');
        let w = Cells(m);
        let chain = seal_bridge(&w, [0, 6, 0], &[], SEAL_BRIDGE).expect("down to the floor");
        assert_eq!(chain.first(), Some(&[0, 1, 0]));
        assert_eq!(chain.last(), Some(&[0, 6, 0]));
        assert_eq!(chain.len(), 6);
        assert!(seal_bridge(&w, [0, 6, 0], &[], 3).is_none());
        let sp = Fill {
            fill: Vec::new(),
            unsupported: vec![[0, 6, 0]],
        };
        assert_eq!(seal_list(&w, &sp, &[], 3), Err(vec![[0, 6, 0]]));
        // never through an avoided cell (the bot's own)
        assert!(seal_bridge(&w, [0, 6, 0], &[[0, 3, 0]], SEAL_BRIDGE).is_none());
    }

    #[test]
    fn b2pit_layer_gate_leaves_a_parked_unit_to_the_repair_pass() {
        assert_eq!(layer_rounds(STUCK), 1);
        assert_eq!(layer_rounds(DONE), 3);
    }

    /// B2 (unit b2pittwo): the finish condition is the grader's: a cell left on purpose still counts, a fluid counts, air does not.
    #[test]
    fn b2pittwo_a_unit_is_finished_only_when_every_cell_is_air() {
        let b = PitBox {
            x0: 0,
            z0: 0,
            x1: 3,
            z1: 3,
            top: 70,
            bottom: 67,
        };
        let o = PlanOpts {
            road: false,
            ..PlanOpts::default()
        };
        let plan = plan_pit(&b, "expert", &o).expect("plan");
        let region = plan.regions[0].clone();
        let mut m = HashMap::new();
        m.insert([1, 70, 1], 's');
        m.insert([2, 69, 2], 's');
        m.insert([3, 70, 0], 'w');
        let w = Cells(m);
        let mut st = PitState {
            clear_plants: true,
            ..PitState::default()
        };
        // the unit's band holds a stone, a stone the unit left (a support) and water
        st.accepted.insert([2, 69, 2]);
        let (wrong, _) = cell_state(&plan, &st, &region, 0, &w);
        assert!(wrong.contains(&[1, 70, 1]) && !wrong.contains(&[2, 69, 2]));
        let left = unit_left(&plan, &region, 0, &w);
        assert_eq!(left.len(), 3, "{left:?}");
        assert!(left.contains(&[2, 69, 2]) && left.contains(&[3, 70, 0]));
        // the leftover pass goes after the stone and the support, not the water
        let t = leftover_targets(&st, &wrong, &left, &w);
        assert_eq!(t, vec![[1, 70, 1], [2, 69, 2]]);
        // the next band is all air: finished
        assert!(unit_left(&plan, &region, 1, &w).is_empty());
        // an unloaded or unbreakable cell is not counted
        struct Odd;
        impl PitWorld for Odd {
            fn kind(&self, x: i32, _y: i32, _z: i32) -> K {
                if x == 0 {
                    K::Unknown
                } else {
                    K::Solid
                }
            }
            fn name(&self, x: i32, _y: i32, _z: i32) -> Option<String> {
                Some(if x == 1 { "bedrock" } else { "stone" }.to_string())
            }
        }
        assert!(!cell_left(&Odd, [0, 70, 0]));
        assert!(!cell_left(&Odd, [1, 70, 0]));
        assert!(cell_left(&Odd, [2, 70, 0]));
    }

    #[test]
    fn grouping() {
        assert_eq!(grouped(16_000_000), "16,000,000");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
    }
}
