//! src/work/builder/cells.js: what a blueprint cell IS for the builder (its item, its kind, what it hangs on, the material list, whether a world
//! block matches it). Pure.

use super::{Dir, Key, View, P3};
use crate::work::jobs::orient;
use crate::work::js::{self, Props};
use crate::work::pat::bare;

/// A cell of the plan. The blueprint part (`x..props`, `waterlog`/`of`, the lighting of a portal) comes from planBuild; the rest is set by the
/// order (order.js `plan`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub p: P3,
    pub block: String,
    pub props: Props,
    /// the water of a waterlogged block (placed after the block; `of` is that block)
    pub waterlog: bool,
    pub of: Option<String>,
    /// a portal or soul fire: lit with flint and steel
    pub ignite: bool,
    /// a portal's obsidian frame (cell keys)
    pub frame: Vec<P3>,
    pub body: usize,
    pub body_cells: Vec<P3>,
    // ---- the order's
    pub k: Key,
    pub fluid: bool,
    pub zone: usize,
    pub late: bool,
    pub sup: Option<Dir>,
    pub seed: bool,
    pub seq: usize,
    pub temp_in_struct: bool,
    pub layer: i32,
    pub pre: Vec<Key>,
    pub dirs: Vec<Dir>,
}

impl Cell {
    pub fn plain(p: P3, block: &str, props: Props) -> Cell {
        Cell {
            p,
            block: block.to_string(),
            props,
            k: Key::pos(p),
            ..Cell::default()
        }
    }
    pub fn prop(&self, k: &str) -> Option<&str> {
        js::get(&self.props, k)
    }
}

/// `SKIP`.
pub fn skip(n: &str) -> bool {
    matches!(
        n,
        "air"
            | "cave_air"
            | "void_air"
            | "structure_void"
            | "jigsaw"
            | "structure_block"
            | "barrier"
    )
}

fn ends_any(n: &str, set: &[&str]) -> bool {
    set.iter().any(|s| n.ends_with(s))
}

/// `NEEDS_SUPPORT`: `/(torch|ladder|...|comparator|(^|_)door)$/`.
pub fn needs_support(n: &str) -> bool {
    ends_any(
        n,
        &[
            "torch",
            "ladder",
            "button",
            "lever",
            "sign",
            "pressure_plate",
            "carpet",
            "banner",
            "rail",
            "lantern",
            "vine",
            "redstone_wire",
            "repeater",
            "comparator",
        ],
    ) || n == "door"
        || n.ends_with("_door")
}

/// `IGNITE`.
pub fn ignite_name(n: &str) -> bool {
    matches!(n, "nether_portal" | "soul_fire")
}
/// `FLUID`.
pub fn fluid_name(n: &str) -> bool {
    matches!(n, "water" | "lava")
}
/// cells.js `REPLACEABLE`.
pub fn replaceable(n: &str) -> bool {
    matches!(
        n,
        "air"
            | "cave_air"
            | "void_air"
            | "grass"
            | "tall_grass"
            | "short_grass"
            | "fern"
            | "snow"
            | "dead_bush"
    )
}

/// `itemFor(block)`: mod blocks keep their namespace; the wall forms give the standing item.
pub fn item_for(block: &str) -> String {
    let n = bare(block);
    if n.contains(':') {
        return n.to_string();
    }
    let m = match n {
        "wall_torch" => "torch",
        "redstone_wall_torch" => "redstone_torch",
        "soul_wall_torch" => "soul_torch",
        "wall_sign" => "oak_sign",
        "water" => "water_bucket",
        "lava" => "lava_bucket",
        "redstone_wire" => "redstone",
        "nether_portal" => "flint_and_steel",
        "soul_fire" => "flint_and_steel",
        _ => "",
    };
    if !m.is_empty() {
        return m.to_string();
    }
    // n.replace(/^(.*)_wall_(sign|banner|head)$/, '$1_$2'): the greedy group takes the LAST "_wall_" before the suffix
    for suf in ["sign", "banner", "head"] {
        if let Some(pre) = n.strip_suffix(suf).and_then(|r| r.strip_suffix("_wall_")) {
            if crate::work::pat::no_lt(pre) {
                return format!("{pre}_{suf}");
            }
        }
    }
    n.to_string()
}

/// `kindOf(c)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Block,
    Attached,
    Fluid,
    Flow,
    Derived,
    Ignite,
}

/// `kindOf(c)` of a blueprint cell (name, props, ignite flag).
pub fn kind_of(block: &str, props: &[(String, String)], ignite: bool) -> Kind {
    let n = bare(block);
    if ignite {
        return Kind::Ignite;
    }
    if fluid_name(n) {
        // p.level && p.level !== '0'
        return match js::get(props, "level") {
            Some(l) if !l.is_empty() && l != "0" => Kind::Flow,
            _ => Kind::Fluid,
        };
    }
    if orient::derived_cell(n, props) {
        return Kind::Derived;
    }
    if needs_support(n) {
        Kind::Attached
    } else {
        Kind::Block
    }
}
pub fn kind_of_cell(c: &Cell) -> Kind {
    kind_of(&c.block, &c.props, c.ignite)
}

/// wall forms: `/(wall_sign|wall_torch|wall_hanging_sign)$/`
fn wall_hung(n: &str) -> bool {
    ends_any(n, &["wall_sign", "wall_torch", "wall_hanging_sign"])
}
/// `/(^|_)(sign|torch|redstone_wire|repeater|comparator|pressure_plate|carpet)$/`
fn floor_hung(n: &str) -> bool {
    [
        "sign",
        "torch",
        "redstone_wire",
        "repeater",
        "comparator",
        "pressure_plate",
        "carpet",
    ]
    .iter()
    .any(|s| n == *s || n.strip_suffix(s).is_some_and(|r| r.ends_with('_')))
}

/// `supportKey(c)`: the cell a block needs to stand or hang on.
pub fn support_key(p: P3, block: &str, props: &[(String, String)]) -> Option<P3> {
    let n = bare(block);
    if wall_hung(n) {
        if let Some(f) = js::get(props, "facing").and_then(Dir::of) {
            let d = f.opp().v();
            return Some([p[0] + d[0], p[1] + d[1], p[2] + d[2]]);
        }
    }
    if floor_hung(n) {
        return Some([p[0], p[1] - 1, p[2]]);
    }
    None
}

/// A blueprint cell as planBuild's `abs`: position, bare block, props.
#[derive(Clone, Debug, PartialEq)]
pub struct Abs {
    pub p: P3,
    pub block: String,
    pub props: Props,
}

/// `unbuildable(abs)`: key -> reason, in the order JS's Map holds them.
pub fn unbuildable(abs: &[Abs]) -> Vec<(P3, String)> {
    let mut at: std::collections::HashMap<P3, usize> = std::collections::HashMap::new();
    for (i, c) in abs.iter().enumerate() {
        at.insert(c.p, i);
    }
    let needs = |n: &str| -> Option<&'static str> {
        if wall_hung(n) {
            Some("wall")
        } else if floor_hung(n) {
            Some("floor")
        } else {
            None
        }
    };
    let weak = |n: &str| {
        ends_any(
            n,
            &[
                "torch",
                "redstone_wire",
                "repeater",
                "comparator",
                "pressure_plate",
                "carpet",
                "button",
                "lever",
                "rail",
                "ladder",
                "banner",
            ],
        )
    };
    let mut out: crate::work::ordmap::OrdMap<P3, String> = crate::work::ordmap::OrdMap::new();
    for c in abs {
        let n = bare(&c.block);
        if needs(n).is_none() {
            continue;
        }
        let key = support_key(c.p, &c.block, &c.props);
        let sup = key.and_then(|k| at.get(&k)).map(|&i| &abs[i]);
        match sup {
            Some(s) if !skip(bare(&s.block)) => {
                let sb = bare(&s.block);
                if weak(sb) || fluid_name(sb) {
                    out.set(
                        c.p,
                        format!("{n}: its support is {sb}, which cannot carry it"),
                    );
                }
            }
            _ => {
                out.set(
                    c.p,
                    format!("{n}: its support cell is empty in the blueprint"),
                );
            }
        }
    }
    let mut again = true;
    while again {
        again = false;
        for c in abs {
            let n = bare(&c.block);
            if needs(n).is_none() || out.has(&c.p) {
                continue;
            }
            // out.has(supportKey(c)): a key that is null never matches
            if support_key(c.p, &c.block, &c.props).is_some_and(|k| out.has(&k)) {
                out.set(c.p, format!("{n}: its support is unbuildable"));
                again = true;
            }
        }
    }
    out.iter().map(|(k, v)| (*k, v.clone())).collect()
}

/// An ordered `{ item: n }` (JS object insertion order; item names are never integer-like).
pub type Counts = Vec<(String, f64)>;

pub fn cget(m: &Counts, k: &str) -> f64 {
    m.iter().find(|e| e.0 == k).map_or(0.0, |e| e.1)
}
pub fn chas(m: &Counts, k: &str) -> bool {
    m.iter().any(|e| e.0 == k)
}
/// `m[k] = v`.
pub fn cset(m: &mut Counts, k: &str, v: f64) {
    match m.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => m.push((k.to_string(), v)),
    }
}
/// `m[k] = (m[k] || 0) + n`.
pub fn cadd(m: &mut Counts, k: &str, n: f64) {
    match m.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += n,
        None => m.push((k.to_string(), n)),
    }
}

/// `materialsOf(cells)`.
pub fn materials_of(cells: &[Cell]) -> Counts {
    let mut m = Counts::new();
    let mut lights = 0u32;
    for c in cells {
        let k = kind_of_cell(c);
        let n = bare(&c.block);
        if k == Kind::Flow || k == Kind::Derived {
            continue;
        }
        if k == Kind::Ignite {
            lights += 1;
            continue;
        }
        if k == Kind::Fluid {
            cadd(&mut m, &item_for(n), 1.0);
            continue;
        }
        // Number(p.layers || 1): '' is falsy too
        let num_or1 = |k: &str| match js::get(&c.props, k) {
            Some(v) if !v.is_empty() => js::number(v),
            _ => 1.0,
        };
        let n_items = if n.ends_with("_slab") && c.prop("type") == Some("double") {
            2.0
        } else if n == "snow" {
            num_or1("layers")
        } else if n.ends_with("candle") {
            num_or1("candles")
        } else if n == "sea_pickle" {
            num_or1("pickles")
        } else {
            1.0
        };
        cadd(&mut m, &item_for(n), n_items);
        if c.prop("waterlogged") == Some("true") {
            cadd(&mut m, "water_bucket", 1.0);
        }
    }
    if lights > 0 {
        cadd(
            &mut m,
            "flint_and_steel",
            (lights as f64 / 20.0).ceil() + 1.0,
        );
    }
    m
}

/// `ignitions(abs)`: the lighting cells (soul fire first, then one per portal body) and the portal cells that are not placed.
pub fn ignitions(abs: &[Abs]) -> (Vec<Cell>, Vec<P3>) {
    let mut at: std::collections::HashMap<P3, usize> = std::collections::HashMap::new();
    for (i, c) in abs.iter().enumerate() {
        at.insert(c.p, i);
    }
    let mut cells = Vec::new();
    let mut drop: Vec<P3> = Vec::new();
    let mut drop_set = std::collections::HashSet::new();
    for c in abs {
        if bare(&c.block) == "soul_fire" {
            let mut x = Cell::plain(c.p, "soul_fire", c.props.clone());
            x.ignite = true;
            cells.push(x);
        }
    }
    const NB: [[i32; 3]; 6] = [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
    ];
    let is_por = |i: usize| bare(&abs[i].block) == "nether_portal";
    let mut seen = std::collections::HashSet::new();
    for (si, s) in abs.iter().enumerate() {
        if !is_por(si) || seen.contains(&s.p) {
            continue;
        }
        let mut body: Vec<usize> = Vec::new();
        let mut st = vec![si];
        seen.insert(s.p);
        while let Some(a) = st.pop() {
            body.push(a);
            let ap = abs[a].p;
            for d in NB {
                let q = [ap[0] + d[0], ap[1] + d[1], ap[2] + d[2]];
                if let Some(&qi) = at.get(&q) {
                    if is_por(qi) && !seen.contains(&q) {
                        seen.insert(q);
                        st.push(qi);
                    }
                }
            }
        }
        let y0 = body.iter().map(|&b| abs[b].p[1]).min().unwrap_or(0);
        let mut low: Vec<usize> = body
            .iter()
            .copied()
            .filter(|&b| abs[b].p[1] == y0)
            .collect();
        let len = body.len() as f64;
        let cx = body.iter().fold(0.0, |a, &b| a + abs[b].p[0] as f64) / len;
        let cz = body.iter().fold(0.0, |a, &b| a + abs[b].p[2] as f64) / len;
        let h = |b: usize| js::hypot(abs[b].p[0] as f64 - cx, abs[b].p[2] as f64 - cz);
        low.sort_by(|&a, &b| h(a).total_cmp(&h(b)));
        let pick = low[0];
        let in_body: std::collections::HashSet<P3> = body.iter().map(|&b| abs[b].p).collect();
        let axis = js::get(&abs[pick].props, "axis").unwrap_or("x").to_string();
        let plane: [[i32; 3]; 4] = if axis == "x" {
            [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0]]
        } else {
            [[0, 0, 1], [0, 0, -1], [0, 1, 0], [0, -1, 0]]
        };
        let mut frame: Vec<P3> = Vec::new();
        for &b in &body {
            let bp = abs[b].p;
            for d in plane {
                let k = [bp[0] + d[0], bp[1] + d[1], bp[2] + d[2]];
                if !in_body.contains(&k)
                    && at
                        .get(&k)
                        .is_some_and(|&i| bare(&abs[i].block) == "obsidian")
                    && !frame.contains(&k)
                {
                    frame.push(k);
                }
            }
        }
        for &b in &body {
            if b != pick && drop_set.insert(abs[b].p) {
                drop.push(abs[b].p);
            }
        }
        let mut x = Cell::plain(
            abs[pick].p,
            "nether_portal",
            vec![("axis".to_string(), axis)],
        );
        x.ignite = true;
        x.frame = frame;
        x.body = body.len();
        x.body_cells = body.iter().map(|&b| abs[b].p).collect();
        cells.push(x);
    }
    (cells, drop)
}

/// `house({...})`: a plain house, cells relative to the corner.
#[allow(clippy::too_many_arguments)]
pub fn house(
    w: i32,
    d: i32,
    h: i32,
    wall: &str,
    floor: &str,
    roof: Option<&str>,
    glass: &str,
    door: &str,
) -> Vec<Abs> {
    let mut cells = Vec::new();
    let dx = w / 2;
    let c = |p: P3, b: &str| Abs {
        p,
        block: b.to_string(),
        props: Vec::new(),
    };
    for x in 0..w {
        for z in 0..d {
            cells.push(c([x, 0, z], floor));
        }
    }
    for y in 1..=h {
        for x in 0..w {
            for z in 0..d {
                if x != 0 && z != 0 && x != w - 1 && z != d - 1 {
                    continue;
                }
                if z == 0 && x == dx && y <= 2 {
                    cells.push(c([x, y, z], door));
                    continue;
                }
                let window = y == 2
                    && if z == 0 || z == d - 1 {
                        x % 3 == 1 && x != dx
                    } else {
                        z % 3 == 1
                    };
                cells.push(c([x, y, z], if window { glass } else { wall }));
            }
        }
    }
    for x in 0..w {
        for z in 0..d {
            cells.push(c([x, h + 1, z], roof.unwrap_or(wall)));
        }
    }
    cells
}

/// A block read from the world: its state (for the property reads).
pub fn state_matches(w: &dyn View, s: Option<u32>, c: &Cell) -> bool {
    let Some(s) = s else { return false };
    if w.name_of(s) != c.block {
        return false;
    }
    orient::static_props(&c.block, &c.props)
        .iter()
        .all(|(k, v)| w.prop_of(s, k).unwrap_or("undefined") == v)
}

/// `useMismatch(b, c)`: the first property right-clicking has to fix, or None. `s` None: no block (every wanted value differs from
/// `String(undefined)`).
pub fn use_mismatch(w: &dyn View, s: Option<u32>, c: &Cell) -> Option<(String, String)> {
    orient::use_props(&c.block, &c.props)
        .into_iter()
        .find(|(k, v)| s.and_then(|s| w.prop_of(s, k)).unwrap_or("undefined") != v)
}
