//! src/work/builder/plan.js: a blueprint -> cells in placement order -> units with the units they wait for; the material needs, the diff
//! against the world, what the bots left behind. Pure.

use super::cells::{self, Abs, Cell, Counts, Kind};
use super::order::{self, Mode};
use super::{Key, View, K, P3};
use crate::work::ordmap::OrdMap;
use crate::work::pat::bare;
use std::collections::{HashMap, HashSet};

/// The levels of the plan (`levels` / `zoneLevels[z]`): the distinct unit levels sorted, and the units of each in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub list: Vec<i32>,
    pub of: OrdMapI32,
}

/// `Map(level -> [unit])` in insertion order.
pub type OrdMapI32 = Vec<(i32, Vec<usize>)>;

impl Levels {
    fn of_units(layers: &[i32], from: usize) -> Levels {
        let mut list: Vec<i32> = Vec::new();
        let mut of: OrdMapI32 = Vec::new();
        for (i, &l) in layers.iter().enumerate() {
            if !list.contains(&l) {
                list.push(l);
            }
            match of.iter_mut().find(|e| e.0 == l) {
                Some(e) => e.1.push(from + i),
                None => of.push((l, vec![from + i])),
            }
        }
        list.sort();
        Levels { list, of }
    }
    pub fn units(&self, l: i32) -> &[usize] {
        self.of.iter().find(|e| e.0 == l).map_or(&[], |e| &e.1)
    }
}

/// `{ flow, derived, unbuildable, portalCells }`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Skipped {
    pub flow: usize,
    pub derived: usize,
    pub unbuildable: usize,
    pub portal_cells: usize,
}

/// The plan (`planBuild`). `cells` are in placement order (`list`); units hold indices into it.
#[derive(Clone, Debug)]
pub struct Plan {
    /// x0, x1, z0, z1, y0, y1
    pub bx: [i32; 6],
    pub block_names: HashSet<String>,
    pub origin: P3,
    pub min_y: i32,
    pub max_y: i32,
    pub ground_top: i32,
    pub cells: Vec<Cell>,
    pub units: Vec<Vec<usize>>,
    pub deps: Vec<Vec<usize>>,
    pub unit_of: HashMap<Key, usize>,
    pub zones_n: usize,
    pub axis: char,
    pub zone_centre: Vec<[f64; 2]>,
    pub zone_units: Vec<[usize; 2]>,
    pub zone_of_unit: Vec<usize>,
    pub seed_unit: Vec<bool>,
    pub mode: Mode,
    pub level_window: usize,
    pub unit_layer: Vec<i32>,
    pub zone_levels: Vec<Levels>,
    pub levels: Levels,
    pub by_key: HashMap<Key, usize>,
    /// per unit: the mean of its cells (x, y, z)
    pub centre: Vec<[f64; 3]>,
    pub unsupported: Vec<String>,
    pub unbuildable: Vec<(P3, String)>,
    pub footprint: HashSet<(i32, i32)>,
    pub cell_set: HashSet<P3>,
    pub count: usize,
    pub skipped: Skipped,
    pub materials: Counts,
}

/// The options of `planBuild`.
pub struct Opts<'a> {
    pub known: Option<&'a dyn Fn(&str) -> bool>,
    pub ground_top: Option<i32>,
    pub zones: f64,
    pub mode: Mode,
    pub window: f64,
    /// `weights`: None = `policy.fromEnv()` was null (the fixed rule)
    pub weights: Option<Vec<f64>>,
}

impl Default for Opts<'_> {
    fn default() -> Self {
        Opts {
            known: None,
            ground_top: None,
            zones: 1.0,
            mode: Mode::Area,
            window: 0.0,
            weights: None,
        }
    }
}

/// `Math.max(1, Math.floor(v) || 1)` / `Math.max(0, Math.floor(v) || 0)`.
fn floor_or(v: f64, d: f64) -> f64 {
    let f = v.floor();
    if f.is_nan() || f == 0.0 {
        d
    } else {
        f
    }
}

/// `planBuild(cells, origin, opts)`. `cells`: the blueprint's cells relative to `origin`.
pub fn plan_build(cells: &[Abs], origin: P3, o: &Opts) -> Result<Plan, String> {
    if cells.is_empty() {
        return Err("blueprint is empty".into());
    }
    let abs: Vec<Abs> = cells
        .iter()
        .map(|c| Abs {
            p: [origin[0] + c.p[0], origin[1] + c.p[1], origin[2] + c.p[2]],
            block: bare(&c.block).to_string(),
            props: c.props.clone(),
        })
        .collect();
    let cannot = |b: &str| o.known.is_some_and(|k| !k(b));
    let mut unsupported: Vec<String> = Vec::new();
    for c in &abs {
        if !cells::skip(&c.block) && cannot(&c.block) && !unsupported.contains(&c.block) {
            unsupported.push(c.block.clone());
        }
    }
    let real: Vec<Abs> = abs
        .iter()
        .filter(|c| !cells::skip(&c.block))
        .cloned()
        .collect();
    let never = cells::unbuildable(&real);
    let never_set: HashSet<P3> = never.iter().map(|e| e.0).collect();
    let (ign_cells, ign_drop) = cells::ignitions(&real);
    let kind = |c: &Abs| cells::kind_of(&c.block, &c.props, false);
    let skipped = Skipped {
        flow: real.iter().filter(|c| kind(c) == Kind::Flow).count(),
        derived: real.iter().filter(|c| kind(c) == Kind::Derived).count(),
        unbuildable: never.len(),
        portal_cells: ign_drop.len(),
    };
    let mut placeable: Vec<Cell> = real
        .iter()
        .filter(|c| {
            !cannot(&c.block)
                && kind(c) != Kind::Flow
                && kind(c) != Kind::Derived
                && !never_set.contains(&c.p)
                && !cells::ignite_name(&c.block)
        })
        .map(|c| Cell::plain(c.p, &c.block, c.props.clone()))
        .collect();
    placeable.extend(ign_cells);
    if placeable.is_empty() {
        return Err("nothing the bots can place (every block is unsupported)".into());
    }
    let waterlog: Vec<Cell> = placeable
        .iter()
        .filter(|c| c.prop("waterlogged") == Some("true") && cells::kind_of_cell(c) != Kind::Fluid)
        .map(|c| {
            let mut w = Cell::plain(c.p, "water", vec![("level".into(), "0".into())]);
            w.waterlog = true;
            w.of = Some(c.block.clone());
            w
        })
        .collect();
    let materials = cells::materials_of(&placeable);
    let mut all: Vec<Cell> = placeable;
    all.extend(waterlog);
    let min_y = all.iter().map(|c| c.p[1]).min().unwrap_or(0);
    let max_y = all.iter().map(|c| c.p[1]).max().unwrap_or(0);
    let gt = o.ground_top.unwrap_or(origin[1] - 1);
    let zones = floor_or(o.zones, 1.0).max(1.0) as usize;
    let ord = order::plan(
        &mut all,
        &real,
        &|_x, y, _z| y <= gt,
        zones,
        o.mode,
        o.weights.as_deref(),
    );
    let x0 = all.iter().map(|c| c.p[0]).min().unwrap_or(0);
    let x1 = all.iter().map(|c| c.p[0]).max().unwrap_or(0);
    let z0 = all.iter().map(|c| c.p[2]).min().unwrap_or(0);
    let z1 = all.iter().map(|c| c.p[2]).max().unwrap_or(0);
    // cells in placement order; the units and every index refer to that order
    let mut pos_of = vec![0usize; all.len()];
    for (seq, &i) in ord.list.iter().enumerate() {
        pos_of[i] = seq;
    }
    let mut slots: Vec<Option<Cell>> = all.into_iter().map(Some).collect();
    let list: Vec<Cell> = ord
        .list
        .iter()
        .map(|&i| slots[i].take().unwrap_or_default())
        .collect();
    let units: Vec<Vec<usize>> = ord
        .units
        .iter()
        .map(|u| u.iter().map(|&i| pos_of[i]).collect())
        .collect();
    let cell_set: HashSet<P3> = real.iter().map(|c| c.p).collect();
    let mut by_key: HashMap<Key, usize> = HashMap::new();
    for (i, c) in list.iter().enumerate() {
        by_key.insert(c.k, i);
    }
    let seed_unit = units
        .iter()
        .map(|u| u.iter().any(|&i| list[i].seed))
        .collect();
    let centre = units
        .iter()
        .map(|u| {
            let l = u.len() as f64;
            let s = |k: usize| u.iter().fold(0.0, |a, &i| a + list[i].p[k] as f64) / l;
            [s(0), s(1), s(2)]
        })
        .collect();
    let block_names: HashSet<String> = real.iter().map(|c| c.block.clone()).collect();
    let footprint: HashSet<(i32, i32)> = list
        .iter()
        .filter(|c| !c.waterlog)
        .map(|c| (c.p[0], c.p[2]))
        .collect();
    let zone_levels = ord
        .zone_units
        .iter()
        .map(|&[a, b]| Levels::of_units(&ord.unit_layer[a..b], a))
        .collect();
    let levels = Levels::of_units(&ord.unit_layer, 0);
    Ok(Plan {
        bx: [x0, x1, z0, z1, min_y.max(gt + 1), max_y],
        block_names,
        origin,
        min_y,
        max_y,
        ground_top: gt,
        count: list.len(),
        cells: list,
        units,
        deps: ord.deps,
        unit_of: ord.unit_of,
        zones_n: ord.zones_n,
        axis: ord.axis,
        zone_centre: ord.centre,
        zone_units: ord.zone_units,
        zone_of_unit: ord.zone_of_unit,
        seed_unit,
        mode: o.mode,
        level_window: floor_or(o.window, 0.0).max(0.0) as usize,
        unit_layer: ord.unit_layer,
        zone_levels,
        levels,
        by_key,
        centre,
        unsupported,
        unbuildable: never,
        footprint,
        cell_set,
        skipped,
        materials,
    })
}

impl Plan {
    pub fn cell(&self, i: usize) -> &Cell {
        &self.cells[i]
    }
    pub fn unit_cells(&self, u: usize) -> impl Iterator<Item = &Cell> {
        self.units
            .get(u)
            .into_iter()
            .flatten()
            .map(|&i| &self.cells[i])
    }
    pub fn key_cell(&self, k: &Key) -> Option<&Cell> {
        self.by_key.get(k).map(|&i| &self.cells[i])
    }
}

/// `needsOf(cells, w)`: items the cells need, counting only those that do not hold their block yet.
pub fn needs_of<'a>(
    cells: impl Iterator<Item = &'a Cell>,
    mut w: Option<&mut (dyn View + '_)>,
) -> Counts {
    let mut m = Counts::new();
    for c in cells {
        if let Some(w) = w.as_deref_mut() {
            if !c.waterlog && w.name(c.p[0], c.p[1], c.p[2]) == c.block {
                continue;
            }
        }
        let it = if c.waterlog {
            "water_bucket".to_string()
        } else {
            cells::item_for(&c.block)
        };
        if c.ignite {
            cells::cset(&mut m, &it, 1.0);
            continue;
        }
        cells::cadd(&mut m, &it, 1.0);
    }
    m
}

/// `extrasOf(plan, w)`: blocks in and around the box that no cell owns and the plan never uses (temporary blocks left behind).
pub fn extras_of(plan: &Plan, w: &mut dyn View) -> Vec<(P3, String)> {
    let mut out = Vec::new();
    let b = plan.bx;
    for y in plan.ground_top + 1..=b[5] + 6 {
        for x in b[0] - 6..=b[1] + 6 {
            for z in b[2] - 6..=b[3] + 6 {
                if plan.cell_set.contains(&[x, y, z]) {
                    continue;
                }
                let k = w.kind(x, y, z);
                if k != K::Solid && k != K::Partial {
                    continue;
                }
                let n = w.name(x, y, z);
                if n.is_empty()
                    || plan.block_names.contains(n)
                    || n.contains("chest")
                    || n.contains("barrel")
                    || n.contains("shulker")
                {
                    continue;
                }
                out.push(([x, y, z], n.to_string()));
            }
        }
    }
    out
}

/// Whether `p` lies in the plan's box (the region the tests compare block for block: everything there that no cell owns must go).
pub fn in_box(plan: &Plan, p: P3) -> bool {
    let b = plan.bx;
    (b[0]..=b[1]).contains(&p[0]) && (b[4]..=b[5]).contains(&p[1]) && (b[2]..=b[3]).contains(&p[2])
}

/// The ground of the tidy (unit b2tidy): the cells of [`extras_of`]'s range OUTSIDE the box that hold something now or are not
/// loaded. Taken once before the crew places anything, so a later extra outside the box counts only where this set has no cell
/// (a cell that was air or fluid at the start: the crew put the block there). Natural terrain round the site is never dug.
pub fn tidy_ground(plan: &Plan, w: &mut dyn View) -> HashSet<P3> {
    let mut g = HashSet::new();
    let b = plan.bx;
    for y in plan.ground_top + 1..=b[5] + 6 {
        for x in b[0] - 6..=b[1] + 6 {
            for z in b[2] - 6..=b[3] + 6 {
                if in_box(plan, [x, y, z]) {
                    continue;
                }
                if matches!(w.kind(x, y, z), K::Solid | K::Partial | K::Unknown) {
                    g.insert([x, y, z]);
                }
            }
        }
    }
    g
}

/// The extras the tidy takes away: every one inside the box; outside it only those on cells the [`tidy_ground`] snapshot saw
/// empty (no snapshot: none outside the box).
pub fn tidy_extras(
    plan: &Plan,
    ground: Option<&HashSet<P3>>,
    ex: Vec<(P3, String)>,
) -> Vec<(P3, String)> {
    ex.into_iter()
        .filter(|(p, _)| in_box(plan, *p) || ground.is_some_and(|g| !g.contains(p)))
        .collect()
}

/// `diffBuild(plan, w)`: the cells (indices) whose block or state is not the wanted one, in unit order.
pub fn diff_build(plan: &Plan, w: &mut dyn View) -> Vec<usize> {
    let mut missing = Vec::new();
    for u in &plan.units {
        for &i in u {
            let c = &plan.cells[i];
            let s = w.sid(c.p[0], c.p[1], c.p[2]);
            if c.waterlog {
                if s.and_then(|s| w.prop_of(s, "waterlogged")) != Some("true") {
                    missing.push(i);
                }
                continue;
            }
            match s {
                Some(_) => {
                    if !cells::state_matches(w, s, c) || cells::use_mismatch(w, s, c).is_some() {
                        missing.push(i);
                    }
                }
                None => {
                    if w.name(c.p[0], c.p[1], c.p[2]) != c.block {
                        missing.push(i);
                    }
                }
            }
        }
    }
    missing
}

/// `Map(level -> units)` helper for callers that want the JS map's key order.
pub fn level_keys(l: &Levels) -> Vec<i32> {
    l.of.iter().map(|e| e.0).collect()
}

/// An ordered map of the plan's own (supply memory).
pub type Mem = OrdMap<String, OrdMap<P3, ()>>;

#[cfg(test)]
mod tidy_tests {
    use super::*;

    /// A world of named blocks (`air` elsewhere): air is Air, everything else Solid.
    struct W {
        at: HashMap<P3, u32>,
        names: Vec<&'static str>,
    }
    impl View for W {
        fn sid(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
            Some(self.at.get(&[x, y, z]).copied().unwrap_or(0))
        }
        fn kind_of(&self, s: u32) -> K {
            if s == 0 {
                K::Air
            } else {
                K::Solid
            }
        }
        fn name_of(&self, s: u32) -> &str {
            self.names[s as usize]
        }
        fn prop_of(&self, _s: u32, _k: &str) -> Option<&str> {
            None
        }
    }

    #[test]
    fn tidy_leaves_natural_ground_alone() {
        // the box: x 0..2, y 64..65, z 0..1; [2, 65, 1] is in it and no cell's
        let at = [[0, 64, 0], [1, 64, 0], [2, 64, 0], [0, 64, 1], [0, 65, 1]];
        let cells: Vec<Abs> = at
            .iter()
            .map(|&p| Abs {
                p,
                block: "minecraft:stone_bricks".into(),
                props: Default::default(),
            })
            .collect();
        let plan = plan_build(&cells, [0, 0, 0], &Opts::default()).expect("plan");
        assert_eq!(plan.bx, [0, 2, 0, 1, 64, 65]);
        let mut w = W {
            at: HashMap::new(),
            names: vec!["air", "grass_block", "pumpkin"],
        };
        // a natural slope east of the box before the build
        for x in 4..8 {
            for y in 64..64 + (x - 3) {
                w.at.insert([x, y, 0], 1);
            }
        }
        let ground = tidy_ground(&plan, &mut w);
        // the crew's leftovers: two temporaries outside the box, one inside it (above the cells)
        w.at.insert([-2, 65, 0], 2);
        w.at.insert([1, 70, 2], 2);
        let inside = [2, 65, 1];
        w.at.insert(inside, 2);
        let ex = extras_of(&plan, &mut w);
        assert!(
            ex.len() > 3,
            "the slope counts as extras without the ground"
        );
        let mut got: Vec<P3> = tidy_extras(&plan, Some(&ground), ex.clone())
            .into_iter()
            .map(|e| e.0)
            .collect();
        got.sort_unstable();
        let mut want = vec![[-2, 65, 0], [1, 70, 2], inside];
        want.sort_unstable();
        assert_eq!(got, want);
        // no ground taken: only the box
        let none: Vec<P3> = tidy_extras(&plan, None, ex)
            .into_iter()
            .map(|e| e.0)
            .collect();
        assert_eq!(none, vec![inside]);
    }
}
