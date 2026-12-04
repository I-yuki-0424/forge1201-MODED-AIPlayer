//! Port of src/build/target.js: what the box must hold when the build is done. Every cell of the blueprint's box in world coordinates (air
//! included), its normalised target state and recipe, the portals, the containers' contents, the pistons, the item bill, and (computed once,
//! on first use) the support cycles. Built once per job and shared read-only by every bot of the crew (the lazy parts are `OnceLock`s).

use super::contents::{self, Slot};
use super::pistons::{self, Piston};
use super::rules::{self, Op, Recipe};
use super::state::{self as S, St};
use super::vanilla::{self, Click};
use crate::work::jobs::blueprint::Blueprint;
use crate::work::js;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub const AIR_ID: u16 = 0;

/// The cycles and, per placed cell, the cells a click can give its state against.
type CyclesAndSupports = (Vec<Cycle>, HashMap<usize, Vec<[i32; 3]>>);

/// A portal: its cells, the lighting (the obsidian under its lowest middle cell, clicked on top) and that middle cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    pub axis: Option<String>,
    pub cells: Vec<usize>,
    pub light: [i32; 3],
    pub at: [i32; 3],
}

/// One container goal per (container, item).
#[derive(Clone, Debug, PartialEq)]
pub struct ContentsGoal {
    pub k: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub i: usize,
    pub item: String,
    pub count: f64,
    pub slots: Vec<Slot>,
    pub all: Arc<Vec<Slot>>,
    pub closed: bool,
}

/// A support cycle broken by a temporary block: the block of `cell` goes against a temporary block in `via`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    pub cell: usize,
    pub via: usize,
}

pub struct Target {
    /// the box: minimum corner and size
    pub bx: [i32; 3],
    pub size: [i32; 3],
    pub n: usize,
    pub palette: Vec<St>,
    /// palette index per cell (0 = air), x fastest, then z, then y
    pub t: Vec<u16>,
    /// recipe per cell: an index into `recipes` (u32::MAX: none), the recipes interned (most cells of a build share a few)
    recipe: Vec<u32>,
    recipes: Vec<Arc<Recipe>>,
    /// item -> how many the build uses, in first-use order
    pub items: Vec<(String, f64)>,
    pub portals: Vec<Portal>,
    pub contents: Vec<ContentsGoal>,
    pub contents_at: HashMap<(i32, i32, i32), Vec<usize>>,
    pub pistons: Vec<Piston>,
    cycles: OnceLock<CyclesAndSupports>,
    pub(crate) machines: OnceLock<super::machine::Machines>,
    rails: OnceLock<Vec<super::rails::Group>>,
}

impl Target {
    /// `new Target(bp, origin)`: `bp` a blueprint with air (litematic `place(.., keepAir)`), `origin` the world cell of its 0,0,0.
    pub fn new(bp: &Blueprint, origin: [i32; 3]) -> Result<Target, String> {
        let [sx, sy, sz] = bp.size;
        if sx < 0 || sy < 0 || sz < 0 {
            return Err("Invalid typed array length".into());
        }
        let n = sx as usize * sy as usize * sz as usize;
        let mut t = Target {
            bx: origin,
            size: bp.size,
            n,
            palette: vec![St::new("air", Vec::new())],
            t: vec![0u16; n],
            recipe: vec![u32::MAX; n],
            recipes: Vec::new(),
            items: Vec::new(),
            portals: Vec::new(),
            contents: Vec::new(),
            contents_at: HashMap::new(),
            pistons: Vec::new(),
            cycles: OnceLock::new(),
            machines: OnceLock::new(),
            rails: OnceLock::new(),
        };
        let mut pk: HashMap<String, usize> = HashMap::new();
        pk.insert(S::str_of("air", &[]), 0);
        for b in &bp.blocks {
            let Some(p) = bp.palette.get(b.s as usize) else {
                continue;
            };
            let st = S::normalise(&p.name, &p.props, b.nbt.as_deref());
            let k = S::str_of(&st.name, &st.props);
            let id = match pk.get(&k) {
                Some(&i) => i,
                None => {
                    t.palette.push(st);
                    pk.insert(k, t.palette.len() - 1);
                    t.palette.len() - 1
                }
            };
            // a Uint16Array: out-of-range writes do nothing, values wrap at 65536
            let (x, y, z) = (origin[0] + b.x, origin[1] + b.y, origin[2] + b.z);
            if let Some(i) = t.idx_checked(x, y, z) {
                t.t[i] = (id & 0xffff) as u16;
            }
        }
        // recipes (they look at neighbours)
        let mut intern: HashMap<String, u32> = HashMap::new();
        for i in 0..n {
            if t.t[i] == AIR_ID {
                continue;
            }
            let c = t.cell(i);
            let r = rules::recipe(&t.palette[t.t[i] as usize], &|dx, dy, dz| {
                t.at(c[0] + dx, c[1] + dy, c[2] + dz).cloned()
            })?;
            if let Some(r) = r {
                let key = format!("{r:?}");
                let id = match intern.get(&key) {
                    Some(&id) => id,
                    None => {
                        t.recipes.push(Arc::new(r));
                        let id = (t.recipes.len() - 1) as u32;
                        intern.insert(key, id);
                        id
                    }
                };
                t.recipe[i] = id;
            }
        }
        t.portals = t.find_portals();
        for p in &t.portals {
            for &i in &p.cells {
                t.recipe[i] = u32::MAX;
            }
        }
        let mut items: Vec<(String, f64)> = Vec::new();
        let add = |items: &mut Vec<(String, f64)>, k: &str, v: f64| match items
            .iter_mut()
            .find(|e| e.0 == k)
        {
            Some(e) => e.1 += v,
            None => items.push((k.to_string(), v)),
        };
        for i in 0..n {
            if let Some(r) = t.recipe_at(i) {
                if let Some(item) = &r.item {
                    let rep = r.repeat.filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0);
                    add(
                        &mut items,
                        item,
                        1.0 + rep + if r.again.is_some() { 1.0 } else { 0.0 },
                    );
                }
            }
        }
        if !t.portals.is_empty() {
            add(&mut items, "flint_and_steel", t.portals.len() as f64);
        }
        for g in contents::blueprint_containers(bp, origin) {
            let closed = ![
                [1, 0, 0],
                [-1, 0, 0],
                [0, 1, 0],
                [0, -1, 0],
                [0, 0, 1],
                [0, 0, -1],
            ]
            .iter()
            .any(|d| match t.at(g.x + d[0], g.y + d[1], g.z + d[2]) {
                None => true,
                Some(q) => S::is_air(S::bare(&q.name)),
            });
            let all = Arc::new(g.contents.clone());
            let mut per: Vec<(String, Vec<Slot>)> = Vec::new();
            for c in &g.contents {
                match per.iter_mut().find(|e| e.0 == c.item) {
                    Some(e) => e.1.push(c.clone()),
                    None => per.push((c.item.clone(), vec![c.clone()])),
                }
            }
            for (item, slots) in per {
                let count = slots.iter().fold(0.0, |a, c| a + c.count);
                let i = t.idx(g.x, g.y, g.z);
                t.contents.push(ContentsGoal {
                    k: format!("contents@{},{},{}:{item}", g.x, g.y, g.z),
                    x: g.x,
                    y: g.y,
                    z: g.z,
                    i,
                    item: item.clone(),
                    count,
                    slots,
                    all: all.clone(),
                    closed,
                });
                add(&mut items, &item, count);
            }
        }
        t.items = items;
        for (j, g) in t.contents.iter().enumerate() {
            t.contents_at.entry((g.x, g.y, g.z)).or_default().push(j);
        }
        t.pistons = pistons::pistons_of(&t);
        Ok(t)
    }

    /// `idx(x, y, z)` (no bounds check: callers ask `inside` first, as in JS).
    pub fn idx(&self, x: i32, y: i32, z: i32) -> usize {
        let [bx, by, bz] = self.bx;
        (((y - by) as i64 * self.size[2] as i64 + (z - bz) as i64) * self.size[0] as i64
            + (x - bx) as i64) as usize
    }
    fn idx_checked(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let [bx, by, bz] = self.bx;
        let i = ((y - by) as i64 * self.size[2] as i64 + (z - bz) as i64) * self.size[0] as i64
            + (x - bx) as i64;
        (i >= 0 && (i as usize) < self.n).then_some(i as usize)
    }
    pub fn inside(&self, x: i32, y: i32, z: i32) -> bool {
        let [bx, by, bz] = self.bx;
        x >= bx
            && y >= by
            && z >= bz
            && x < bx + self.size[0]
            && y < by + self.size[1]
            && z < bz + self.size[2]
    }
    pub fn cell(&self, i: usize) -> [i32; 3] {
        let (sx, sz) = (self.size[0] as usize, self.size[2] as usize);
        let x = i % sx;
        let z = (i / sx) % sz;
        let y = i / (sx * sz);
        [
            self.bx[0] + x as i32,
            self.bx[1] + y as i32,
            self.bx[2] + z as i32,
        ]
    }
    /// `at(x, y, z)`: the target state at a world cell (None outside the box).
    pub fn at(&self, x: i32, y: i32, z: i32) -> Option<&St> {
        if !self.inside(x, y, z) {
            return None;
        }
        self.palette.get(self.t[self.idx(x, y, z)] as usize)
    }
    pub fn state_of(&self, i: usize) -> &St {
        &self.palette[self.t[i] as usize]
    }
    pub fn is_air(&self, i: usize) -> bool {
        self.t[i] == AIR_ID
    }
    /// `this.recipe[i]`.
    pub fn recipe_at(&self, i: usize) -> Option<&Recipe> {
        self.recipes
            .get(*self.recipe.get(i)? as usize)
            .map(|r| &**r)
    }
    /// The interned recipes (memory accounting).
    pub fn recipe_count(&self) -> usize {
        self.recipes.len()
    }
    /// `recipeOf(tk)`: a task with its own wanted state (`want`, the other phase of a piston) gets that state's recipe.
    pub fn recipe_of(
        &self,
        i: usize,
        want: Option<(&St, [i32; 3])>,
    ) -> Result<Option<Recipe>, String> {
        match want {
            Some((w, c)) => rules::recipe(w, &|dx, dy, dz| {
                self.at(c[0] + dx, c[1] + dy, c[2] + dz).cloned()
            }),
            None => Ok(self.recipe_at(i).cloned()),
        }
    }
    /// How many of `item` the build uses.
    pub fn item_count(&self, item: &str) -> Option<f64> {
        self.items.iter().find(|e| e.0 == item).map(|e| e.1)
    }

    fn find_portals(&self) -> Vec<Portal> {
        let mut out = Vec::new();
        let mut seen = vec![false; self.n];
        for i in 0..self.n {
            if seen[i] || self.t[i] == AIR_ID || S::bare(&self.state_of(i).name) != "nether_portal"
            {
                continue;
            }
            let axis = self.state_of(i).prop("axis").map(str::to_string);
            let mut cells = Vec::new();
            let mut q = vec![i];
            seen[i] = true;
            while let Some(j) = q.pop() {
                cells.push(j);
                let c = self.cell(j);
                for d in [
                    [1, 0, 0],
                    [-1, 0, 0],
                    [0, 1, 0],
                    [0, -1, 0],
                    [0, 0, 1],
                    [0, 0, -1],
                ] {
                    let (x, y, z) = (c[0] + d[0], c[1] + d[1], c[2] + d[2]);
                    if !self.inside(x, y, z) {
                        continue;
                    }
                    let k = self.idx(x, y, z);
                    let s = self.state_of(k);
                    if !seen[k]
                        && S::bare(&s.name) == "nether_portal"
                        && s.prop("axis").map(str::to_string) == axis
                    {
                        seen[k] = true;
                        q.push(k);
                    }
                }
            }
            let cs: Vec<[i32; 3]> = cells.iter().map(|&j| self.cell(j)).collect();
            let min_y = cs.iter().map(|c| c[1]).min().unwrap_or(0);
            let mut low: Vec<[i32; 3]> = cs.iter().copied().filter(|c| c[1] == min_y).collect();
            low.sort_by(|a, b| a[0].cmp(&b[0]).then(a[2].cmp(&b[2])));
            let mid = low[low.len() / 2];
            out.push(Portal {
                axis,
                cells,
                light: [mid[0], mid[1] - 1, mid[2]],
                at: mid,
            });
        }
        out
    }

    /// `cycles()`: support cycles (each broken by a temporary block), computed once.
    pub fn cycles(&self) -> &[Cycle] {
        &self.cycles_and_supports().0
    }
    /// `supportsOf(i)`: the cells a click can give cell i's state against, None for a cell nothing is placed in.
    pub fn supports_of(&self, i: usize) -> Option<&[[i32; 3]]> {
        self.cycles_and_supports().1.get(&i).map(|v| v.as_slice())
    }

    /// The plan for the blueprint's rails (rails.rs), computed once: groups of touching rails, each built in its steps' order with
    /// temporary rails where the shapes need them.
    pub fn rail_groups(&self) -> &[super::rails::Group] {
        self.rails.get_or_init(|| {
            let mut list = Vec::new();
            for i in 0..self.n {
                let w = self.state_of(i);
                let n = S::bare(&w.name);
                if super::rails::is_rail(n) {
                    let sh = w.prop("shape").unwrap_or("north_south").to_string();
                    list.push((self.cell(i), n.to_string(), sh));
                }
            }
            if list.is_empty() {
                return Vec::new();
            }
            let bare_at = |p: [i32; 3]| -> Option<String> {
                self.at(p[0], p[1], p[2])
                    .map(|w| S::bare(&w.name).to_string())
            };
            let free = |p: [i32; 3]| -> bool {
                let (Some(here), Some(below)) = (bare_at(p), bare_at([p[0], p[1] - 1, p[2]]))
                else {
                    return false;
                };
                let light = S::is_air(&here)
                    || here.ends_with("_sign")
                    || here.ends_with("_banner")
                    || here.ends_with("_button")
                    || here.ends_with("_carpet");
                let above_air = bare_at([p[0], p[1] + 1, p[2]]).is_none_or(|a| S::is_air(&a));
                light
                    && (S::is_air(&here) || above_air)
                    && !S::is_air(&below)
                    && !super::rails::is_rail(&below)
                    && !rules::floor_re(&below)
                    && !rules::gravity(&below)
            };
            super::rails::plan(&list, &free)
        })
    }

    fn cycles_and_supports(&self) -> &CyclesAndSupports {
        self.cycles.get_or_init(|| self.compute_cycles())
    }

    fn compute_cycles(&self) -> CyclesAndSupports {
        const PLACED: [&str; 11] = [
            "facing",
            "half",
            "type",
            "axis",
            "face",
            "shape",
            "part",
            "hinge",
            "hanging",
            "attachment",
            "rotation",
        ];
        let mut looks: Vec<[f64; 3]> = Vec::new();
        for (x, z) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
            looks.push([x, 0.0, z]);
            looks.push([x * 0.02, -1.0, z * 0.02]);
            looks.push([x * 0.02, 1.0, z * 0.02]);
            looks.push([x, -0.5, z]);
            looks.push([x, 0.5, z]);
        }
        let want = |x: i32, y: i32, z: i32| -> Option<&St> {
            if !self.inside(x, y, z) {
                return None;
            }
            let w = &self.palette[self.t[self.idx(x, y, z)] as usize];
            (!S::is_air(S::bare(&w.name))).then_some(w)
        };
        let mut order: Vec<usize> = Vec::new();
        let mut sup: HashMap<usize, Vec<[i32; 3]>> = HashMap::new();
        for i in 0..self.n {
            let Some(r) = self.recipe_at(i) else { continue };
            if r.op != Op::Place {
                continue;
            }
            let item = r.item.clone().unwrap_or_default();
            let c = self.cell(i);
            let w = self.state_of(i);
            let wd = S::decided_props(&w.name, &w.props);
            let at = |dx: i32, dy: i32, dz: i32| {
                want(c[0] + dx, c[1] + dy, c[2] + dz).map(|q| St {
                    name: S::bare(&q.name).to_string(),
                    props: q.props.clone(),
                })
            };
            let solid = |dx: i32, dy: i32, dz: i32| want(c[0] + dx, c[1] + dy, c[2] + dz).is_some();
            let mut faces = Vec::new();
            if super::rails::is_rail(S::bare(&w.name)) {
                // a rail's shape comes from the rails around it (rails.rs plans it); it is clicked onto the block below
                order.push(i);
                sup.insert(i, vec![[c[0], c[1] - 1, c[2]]]);
                continue;
            }
            for f in vanilla::DIRS {
                let Some(v) = rules::vec_of(f) else { continue };
                let hys: &[f64] = match f {
                    "up" => &[0.0],
                    "down" => &[1.0],
                    _ => &[0.25, 0.75],
                };
                let mut ok = false;
                'looks: for lk in &looks {
                    for (hy, hx) in hys.iter().flat_map(|&hy| [(hy, 0.25), (hy, 0.75)]) {
                        let got = vanilla::predict(
                            &item,
                            &Click {
                                face: f,
                                hit_y: hy,
                                hit_xz: [hx, hx],
                                look: *lk,
                                sneak: false,
                                at: &at,
                                solid: &solid,
                            },
                        );
                        let Some(got) = got else { continue };
                        if S::bare(&got.name) != S::bare(&w.name) {
                            continue;
                        }
                        ok = wd.iter().all(|(k, val)| {
                            let g = js::get(&got.props, k);
                            !PLACED.contains(&k.as_str())
                                || g == Some(val.as_str())
                                || (k == "type"
                                    && w.name.ends_with("chest")
                                    && val == "right"
                                    && g == Some("single"))
                        });
                        if ok {
                            break 'looks;
                        }
                    }
                }
                if ok {
                    faces.push([c[0] - v[0], c[1] - v[1], c[2] - v[2]]);
                }
            }
            order.push(i);
            sup.insert(i, faces);
        }
        let mut ok = vec![false; self.n];
        let mut out = Vec::new();
        let free = |p: &[i32; 3]| {
            if self.inside(p[0], p[1], p[2]) {
                want(p[0], p[1], p[2]).is_none()
            } else {
                true
            }
        };
        for &i in &order {
            if sup[&i].iter().any(free) {
                ok[i] = true;
            }
        }
        loop {
            let mut changed = false;
            for &i in &order {
                if !ok[i]
                    && sup[&i]
                        .iter()
                        .any(|p| self.inside(p[0], p[1], p[2]) && ok[self.idx(p[0], p[1], p[2])])
                {
                    ok[i] = true;
                    changed = true;
                }
            }
            if changed {
                continue;
            }
            let Some(&i) = order.iter().find(|&&i| !ok[i] && !sup[&i].is_empty()) else {
                break;
            };
            let p = sup[&i][0];
            out.push(Cycle {
                cell: i,
                via: self.idx(p[0], p[1], p[2]),
            });
            ok[i] = true;
        }
        (out, sup)
    }

    /// `wantOf(tk)`: the task's own state or the blueprint's.
    pub fn want_of<'a>(&'a self, i: usize, want: Option<&'a St>) -> &'a St {
        want.unwrap_or_else(|| self.state_of(i))
    }

    /// Bytes held (memory accounting): the cell array, the recipe indices, the palette, the interned recipes (estimated per field).
    pub fn bytes(&self) -> usize {
        let st = |s: &St| {
            s.name.capacity()
                + s.props
                    .iter()
                    .map(|(k, v)| k.capacity() + v.capacity() + 48)
                    .sum::<usize>()
                + 48
        };
        self.t.capacity() * 2
            + self.recipe.capacity() * 4
            + self.palette.iter().map(st).sum::<usize>()
            + self.recipes.len() * (std::mem::size_of::<Recipe>() + 64)
            + self
                .portals
                .iter()
                .map(|p| p.cells.capacity() * 8 + 64)
                .sum::<usize>()
            + self.contents.len() * (std::mem::size_of::<ContentsGoal>() + 64)
            + self.pistons.capacity() * std::mem::size_of::<Piston>()
            + self
                .cycles
                .get()
                .map(|(c, s)| {
                    c.capacity() * 16 + s.values().map(|v| v.capacity() * 12 + 48).sum::<usize>()
                })
                .unwrap_or(0)
    }
}
