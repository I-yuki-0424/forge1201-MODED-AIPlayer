//! The command stack router's pure computation: src/stack/router.js `standCells` (the standing cells from which a target is within reach and in view, nearest first).
//! The decision table and the control loop stay in JS: `decide`'s rules are a few comparisons, `isClosed` one, and `run`/`perform` await the game.
//! Aim geometry is src/skills/geometry.js (`aimPoints`, `raycast`, `rayBox`) and motion.js `reachGoal`, float operation for float operation (V8's `Math.hypot`: jsmath.rs);
//! `aimPoints(...).length > 0` is "some aim point is visible", so the search stops at the first one.

use crate::flags::R_INTERACTIVE;
use crate::jsmath::hypot;
use crate::route::Cells;
use crate::table::Box6;
use crate::world::{Rules, World};
use std::cmp::Ordering;

/// What a ray can hit per state (world.js `shapesOf`: collision boxes, small outlines for levers, buttons, torches, fence gates, cobwebs) and whether a state with no box has the
/// outline of a target (`shapesAt.outline`). Built in JS from the same functions (src/core/stack.js).
#[derive(Default)]
pub struct AimTable {
    shape: Vec<(u32, u32)>,
    outline: Vec<bool>,
    boxes: Vec<Box6>,
}

impl AimTable {
    /// `ints`: 3 per state [first box, box count, outline 0/1]; `boxes`: 6 per box.
    pub fn load(ints: &[u32], boxes: &[f64]) -> Result<AimTable, &'static str> {
        if !ints.len().is_multiple_of(3) || !boxes.len().is_multiple_of(6) {
            return Err("aim: buffer length");
        }
        let nb = (boxes.len() / 6) as u64;
        let mut t = AimTable {
            boxes: boxes.as_chunks::<6>().0.to_vec(),
            ..Default::default()
        };
        for r in ints.as_chunks::<3>().0 {
            if r[0] as u64 + r[1] as u64 > nb {
                return Err("aim: box range");
            }
            t.shape.push((r[0], r[1]));
            t.outline.push(r[2] != 0);
        }
        Ok(t)
    }
    fn shapes(&self, s: u32) -> &[Box6] {
        match self.shape.get(s as usize) {
            Some(&(a, n)) => &self.boxes[a as usize..(a + n) as usize],
            None => &[],
        }
    }
    /// `shapesAt.outline`: a state that is not air or a fluid (an id the registry does not know counts as one).
    fn outline(&self, s: u32) -> bool {
        self.outline.get(s as usize).copied().unwrap_or(true)
    }
}

const OUTLINE: Box6 = [0.125, 0.0, 0.125, 0.875, 0.8125, 0.875];
/// The protocol's faces: down, up, north (-z), south (+z), west (-x), east (+x).
const FACES: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];
const UV: [(f64, f64); 5] = [
    (0.5, 0.5),
    (0.25, 0.25),
    (0.75, 0.25),
    (0.25, 0.75),
    (0.75, 0.75),
];
/// motion.js `reachGoal`: a cell counts when its eye is within `reach` plus this margin (the bot does not stand at the centre).
const GOAL_MARGIN: f64 = 0.9;

/// geometry.js `rayBox`: the entry distance of a ray into a box, None for a miss.
fn ray_box(o: &[f64; 3], d: &[f64; 3], b: &Box6) -> Option<f64> {
    let (mut tmin, mut tmax) = (f64::NEG_INFINITY, f64::INFINITY);
    for k in 0..3 {
        let (lo, hi) = (b[k], b[k + 3]);
        if d[k].abs() < 1e-12 {
            if o[k] < lo || o[k] > hi {
                return None;
            }
            continue;
        }
        let (mut t1, mut t2) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        if t1 > tmin {
            tmin = t1;
        }
        if t2 < tmax {
            tmax = t2;
        }
        if tmin > tmax {
            return None;
        }
    }
    if tmax < 0.0 {
        return None;
    }
    Some(crate::jsmath::max(tmin, 0.0))
}

/// geometry.js `raycast` (voxel walk): the first cell whose shapes the ray hits within `max_dist`. `shapes` fills the boxes of a cell.
fn raycast(
    o: &[f64; 3],
    d: &[f64; 3],
    max_dist: f64,
    shapes: &mut impl FnMut(i32, i32, i32, &mut Vec<Box6>),
    buf: &mut Vec<Box6>,
) -> Option<(i32, i32, i32)> {
    let mut c = [
        o[0].floor() as i32,
        o[1].floor() as i32,
        o[2].floor() as i32,
    ];
    let step = [0, 1, 2].map(|k| {
        if d[k] > 0.0 {
            1
        } else if d[k] < 0.0 {
            -1
        } else {
            0
        }
    });
    let next = |c: i32, k: usize| {
        (if step[k] > 0 {
            c as f64 + 1.0 - o[k]
        } else {
            o[k] - c as f64
        }) / d[k].abs()
    };
    let mut tmax = [0, 1, 2].map(|k| {
        if d[k] != 0.0 {
            next(c[k], k)
        } else {
            f64::INFINITY
        }
    });
    let tdelta = [0, 1, 2].map(|k| {
        if d[k] != 0.0 {
            1.0 / d[k].abs()
        } else {
            f64::INFINITY
        }
    });
    for _ in 0..64 {
        shapes(c[0], c[1], c[2], buf);
        let mut best: Option<f64> = None;
        for s in buf.iter() {
            let b = [
                c[0] as f64 + s[0],
                c[1] as f64 + s[1],
                c[2] as f64 + s[2],
                c[0] as f64 + s[3],
                c[1] as f64 + s[4],
                c[2] as f64 + s[5],
            ];
            if let Some(t) = ray_box(o, d, &b) {
                if best.is_none_or(|bt| t < bt) {
                    best = Some(t);
                }
            }
        }
        if best.is_some_and(|t| t <= max_dist) {
            return Some((c[0], c[1], c[2]));
        }
        let k = if tmax[0] < tmax[1] {
            if tmax[0] < tmax[2] {
                0
            } else {
                2
            }
        } else if tmax[1] < tmax[2] {
            1
        } else {
            2
        };
        if tmax[k] > max_dist {
            return None;
        }
        c[k] += step[k];
        tmax[k] += tdelta[k];
    }
    None
}

/// geometry.js `aimPoints(eye, cell, shapesAt, {reach, face}).length > 0`.
fn aim_visible<W: World, R: Rules>(
    cells: &mut Cells<W, R>,
    aim: &AimTable,
    eye: [f64; 3],
    cell: (i32, i32, i32),
    face: Option<usize>,
    reach: f64,
) -> bool {
    let mut own: Vec<Box6> = Vec::new();
    if let Some(s) = cells.state(cell.0, cell.1, cell.2) {
        own.extend_from_slice(aim.shapes(s));
        if own.is_empty() && aim.outline(s) {
            own.push(OUTLINE);
        }
    }
    let mut shapes_at = |x: i32, y: i32, z: i32, buf: &mut Vec<Box6>| {
        buf.clear();
        if (x, y, z) == cell {
            buf.extend_from_slice(&own);
        } else if let Some(s) = cells.state(x, y, z) {
            buf.extend_from_slice(aim.shapes(s));
        }
    };
    let mut buf = Vec::new();
    let (cx, cy, cz) = (cell.0 as f64, cell.1 as f64, cell.2 as f64);
    for s in own.clone() {
        let b = [
            cx + s[0],
            cy + s[1],
            cz + s[2],
            cx + s[3],
            cy + s[4],
            cz + s[5],
        ];
        for (f, n) in FACES.iter().enumerate() {
            if face.is_some_and(|ff| ff != f) {
                continue;
            }
            let axis = if n[0] != 0 {
                0
            } else if n[1] != 0 {
                1
            } else {
                2
            };
            let sign = n[axis];
            let plane = if sign > 0 { b[axis + 3] } else { b[axis] };
            if if sign > 0 {
                eye[axis] <= plane
            } else {
                eye[axis] >= plane
            } {
                continue;
            }
            let (a1, a2) = match axis {
                0 => (1, 2),
                1 => (0, 2),
                _ => (0, 1),
            };
            for (u, v) in UV {
                let mut p = [0.0; 3];
                p[axis] = plane;
                p[a1] = b[a1] + (b[a1 + 3] - b[a1]) * u;
                p[a2] = b[a2] + (b[a2 + 3] - b[a2]) * v;
                let dist = hypot([p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]]);
                if dist > reach {
                    continue;
                }
                let d = [
                    (p[0] - eye[0]) / dist,
                    (p[1] - eye[1]) / dist,
                    (p[2] - eye[2]) / dist,
                ];
                if raycast(&eye, &d, dist + 0.01, &mut shapes_at, &mut buf) == Some(cell) {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// mine, activate, set_contents: the block itself must be in view
    Block,
    /// place: the supports the block is placed against must be in view
    Place,
    /// an entity at (x, z) (its position, not its cell)
    Entity(f64, f64),
}

pub struct Query {
    pub target: Target,
    pub t: (i32, i32, i32),
    pub here: (f64, f64, f64),
    pub radius: i32,
    pub limit: usize,
    /// AIM_REACH - 0.5
    pub reach: f64,
    /// ENTITY_REACH - 0.8
    pub entity_reach: f64,
    /// geometry.js EYE
    pub eye: f64,
}

type Cell3 = (i32, i32, i32);

/// router.js `standCells`: standing cells within the window around the target from which it is within reach (and in view), nearest to `here` first.
pub fn stand_cells<W: World, R: Rules>(
    cells: &mut Cells<W, R>,
    aim: &AimTable,
    q: &Query,
) -> Vec<Cell3> {
    let t = q.t;
    // block.js `supports`: solid neighbours a block can be placed against (not interactive ones first), with the face toward the cell
    let mut sup: Vec<(Cell3, usize, bool)> = Vec::new();
    if q.target == Target::Place {
        for (f, n) in FACES.iter().enumerate() {
            let c = (t.0 - n[0], t.1 - n[1], t.2 - n[2]);
            if cells.solid(c.0, c.1, c.2) {
                let inter = cells.has(c.0, c.1, c.2, R_INTERACTIVE);
                sup.push((c, f, inter));
            }
        }
        sup.sort_by_key(|s| s.2);
    }
    let free = |c: Cell3| !(c.0 == t.0 && c.2 == t.2 && (c.1 == t.1 || c.1 + 1 == t.1));
    let eye_of = |c: Cell3| [c.0 as f64 + 0.5, c.1 as f64 + q.eye, c.2 as f64 + 0.5];
    let goal = |cells: &mut Cells<W, R>, c: Cell3, cell: Cell3, face: Option<usize>| {
        let dist = hypot([
            c.0 as f64 + 0.5 - (cell.0 as f64 + 0.5),
            c.1 as f64 + q.eye - (cell.1 as f64 + 0.5),
            c.2 as f64 + 0.5 - (cell.2 as f64 + 0.5),
        ]);
        dist <= q.reach + GOAL_MARGIN && aim_visible(cells, aim, eye_of(c), cell, face, q.reach)
    };
    let mut out: Vec<(f64, Cell3)> = Vec::new();
    for dx in -q.radius..=q.radius {
        for dz in -q.radius..=q.radius {
            for dy in -5..=4 {
                let c = (t.0 + dx, t.1 + dy, t.2 + dz);
                if !cells.standable(c.0, c.1, c.2) {
                    continue;
                }
                let ok = match q.target {
                    Target::Block => !(c.0 == t.0 && c.2 == t.2) && goal(cells, c, t, None),
                    Target::Place => {
                        free(c) && sup.iter().any(|&(s, f, _)| goal(cells, c, s, Some(f)))
                    }
                    Target::Entity(px, pz) => {
                        hypot([c.0 as f64 + 0.5 - px, c.2 as f64 + 0.5 - pz]) <= q.entity_reach
                            && (c.1 - t.1).abs() <= 1
                    }
                };
                if ok {
                    let d = hypot([
                        c.0 as f64 - q.here.0,
                        c.1 as f64 - q.here.1,
                        c.2 as f64 - q.here.2,
                    ]);
                    out.push((d, c));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
    out.into_iter().take(q.limit).map(|o| o.1).collect()
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{fail, slice, table, with_out, HostRules, HostWorld, Slots};
    use crate::world::NoRules;
    use std::cell::RefCell;
    use std::rc::Rc;

    thread_local! {
        static AIMS: RefCell<Slots<Rc<AimTable>>> = RefCell::new(Slots::default());
    }

    /// An aim table from JS buffers (`AimTable::load`): its handle (> 0) or an error. One per registry.
    ///
    /// # Safety
    /// Pointers from `alloc` holding the given element counts.
    #[no_mangle]
    pub unsafe extern "C" fn stack_aim_load(
        ints: *const u32,
        n_ints: usize,
        boxes: *const f64,
        n_boxes: usize,
    ) -> i32 {
        match AimTable::load(slice(ints, n_ints), slice(boxes, n_boxes)) {
            Ok(t) => AIMS.with(|s| s.borrow_mut().put(Rc::new(t))) as i32,
            Err(e) => fail(-1, e),
        }
    }

    #[no_mangle]
    pub extern "C" fn stack_aim_drop(h: u32) {
        AIMS.with(|s| s.borrow_mut().take(h));
    }

    /// `standCells`. `a`: [table, aim table, world, rules ctx (0: none), target (0 block, 1 place, 2 entity), t x y z, entity x z, here x y z, radius, limit, reach, entity reach, eye].
    /// Out: x y z per cell. Returns the number of cells.
    ///
    /// # Safety
    /// `a` from `alloc`, `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn stack_stand(a: *const f64, n: usize) -> i32 {
        let a = slice(a, n);
        if a.len() != 18 {
            return fail(-1, "stack_stand: input length");
        }
        let Some(t) = table(a[0] as u32) else {
            return fail(-2, "stack_stand: no such table");
        };
        let Some(aim) = AIMS.with(|s| s.borrow().get(a[1] as u32).cloned()) else {
            return fail(-2, "stack_stand: no such aim table");
        };
        let target = match a[4] as u32 {
            0 => Target::Block,
            1 => Target::Place,
            _ => Target::Entity(a[8], a[9]),
        };
        let q = Query {
            target,
            t: (a[5] as i32, a[6] as i32, a[7] as i32),
            here: (a[10], a[11], a[12]),
            radius: a[13] as i32,
            limit: a[14] as usize,
            reach: a[15],
            entity_reach: a[16],
            eye: a[17],
        };
        let ctx = a[3] as u32;
        let r = if ctx > 0 {
            stand_cells(
                &mut Cells::new(HostWorld(a[2] as u32), &t, HostRules(ctx), true),
                &aim,
                &q,
            )
        } else {
            stand_cells(
                &mut Cells::new(HostWorld(a[2] as u32), &t, NoRules, false),
                &aim,
                &q,
            )
        };
        with_out(|o| {
            for c in &r {
                o.extend_from_slice(&[c.0 as f64, c.1 as f64, c.2 as f64]);
            }
        });
        r.len() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::{R_PASS, R_SOLID};
    use crate::table::Table;
    use crate::world::{Grid, NoRules};

    // states: 0 air, 1 stone, 2 chest (interactive, solid kind for the test)
    fn table() -> Table {
        Table::from_rows(&[
            (R_PASS, vec![], vec![]),
            (R_SOLID, vec![], vec![]),
            (R_SOLID | R_INTERACTIVE, vec![], vec![]),
        ])
    }
    fn aim() -> AimTable {
        let cube = [0., 0., 0., 1., 1., 1.];
        AimTable::load(&[0, 0, 0, 0, 1, 1, 0, 1, 1], &cube).unwrap()
    }
    fn ground() -> Grid {
        let mut g = Grid::default();
        for x in -12..=12 {
            for z in -12..=12 {
                for y in -3..=0 {
                    g.set(x, y, z, 1);
                }
            }
        }
        g
    }
    fn query(target: Target, t: Cell3) -> Query {
        Query {
            target,
            t,
            here: (0.0, 1.0, 0.0),
            radius: 5,
            limit: 14,
            reach: 4.2 - 0.5,
            entity_reach: 3.0 - 0.8,
            eye: 1.62,
        }
    }

    #[test]
    fn mining_a_surface_block_stands_near_and_in_view() {
        let t = table();
        let a = aim();
        let mut c = Cells::new(ground(), &t, NoRules, false);
        let r = stand_cells(&mut c, &a, &query(Target::Block, (4, 0, 0)));
        assert!(!r.is_empty() && r.len() <= 14);
        assert!(r.iter().all(|&(x, y, z)| y == 1 && !(x == 4 && z == 0)));
        let d = |p: &Cell3| {
            ((p.0 as f64).powi(2) + ((p.1 - 1) as f64).powi(2) + (p.2 as f64).powi(2)).sqrt()
        };
        assert!(
            r.windows(2).all(|w| d(&w[0]) <= d(&w[1])),
            "nearest first: {r:?}"
        );
    }

    #[test]
    fn a_block_buried_in_rock_has_no_standing_cell() {
        let t = table();
        let a = aim();
        let mut g = Grid::default();
        for x in -8..=8 {
            for y in -8..=8 {
                for z in -8..=8 {
                    g.set(x, y, z, 1);
                }
            }
        }
        let mut c = Cells::new(g, &t, NoRules, false);
        assert!(stand_cells(&mut c, &a, &query(Target::Block, (0, 0, 0))).is_empty());
    }

    #[test]
    fn place_needs_a_support_in_view_and_a_free_cell() {
        let t = table();
        let a = aim();
        let mut c = Cells::new(ground(), &t, NoRules, false);
        let r = stand_cells(&mut c, &a, &query(Target::Place, (3, 1, 0)));
        assert!(!r.is_empty());
        assert!(r
            .iter()
            .all(|&(x, y, z)| !(x == 3 && z == 0 && (y == 1 || y + 1 == 1))));
    }

    #[test]
    fn entities_are_judged_by_the_horizontal_distance() {
        let t = table();
        let a = aim();
        let mut c = Cells::new(ground(), &t, NoRules, false);
        let r = stand_cells(&mut c, &a, &query(Target::Entity(2.5, 0.5), (2, 1, 0)));
        assert!(!r.is_empty());
        assert!(r
            .iter()
            .all(|&(x, _, z)| (x as f64 + 0.5 - 2.5).hypot(z as f64 + 0.5 - 0.5) <= 2.2));
    }

    #[test]
    fn the_aim_table_checks_its_buffers() {
        assert!(AimTable::load(&[0, 2, 0], &[0.0; 6]).is_err());
        assert!(AimTable::load(&[0, 1], &[0.0; 6]).is_err());
        assert!(aim().outline(99));
    }
}
