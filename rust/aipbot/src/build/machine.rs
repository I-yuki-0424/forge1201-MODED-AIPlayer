//! The data side of src/build/machine.js: the machines of a target (redstone parts within two cells of each other, with what their pistons
//! can push), which part is a power source, whether a machine is powered by what the world holds, and the order rule `waits`. The watch
//! (`attach`: counting piston fires from block updates) is behaviour and stays with the drive's port.

use super::rules::vec_of;
use super::state::{self as S, St};
use super::target::Target;
use crate::work::pat::alt;
use std::collections::HashMap;
use std::sync::Mutex;

/// `PART`.
pub fn is_part(n: &str) -> bool {
    alt(
        n,
        &[
            "redstone_wire",
            "redstone_torch",
            "redstone_wall_torch",
            "redstone_block",
            "repeater",
            "comparator",
            "piston",
            "sticky_piston",
            "piston_head",
            "observer",
            "lever",
            "daylight_detector",
            "target",
            "tripwire_hook",
            "hopper",
            "dropper",
            "dispenser",
            "note_block",
            "redstone_lamp",
            "lectern",
            "trapped_chest",
            "detector_rail",
            "powered_rail",
            "activator_rail",
            "sculk_sensor",
            "calibrated_sculk_sensor",
        ],
        &["_button", "_pressure_plate"],
        &[],
    )
}
/// `SOURCE`.
pub fn is_source_name(n: &str) -> bool {
    matches!(
        n,
        "redstone_torch" | "redstone_wall_torch" | "redstone_block"
    )
}
/// `isSource(w)`: a lever that is on counts.
pub fn is_source(w: &St) -> bool {
    let n = S::bare(&w.name);
    is_source_name(n) || (n == "lever" && w.prop("powered") == Some("true"))
}

/// A machine's gate: its id, the cells of its region that are not sources, and the 5 s cache of `waits` (shared by every source of it).
#[derive(Debug)]
pub struct Machine {
    pub id: usize,
    pub cells: Vec<usize>,
    cache: Mutex<Option<(f64, bool)>>,
}

impl Machine {
    /// machine.js's `m.at`, `m.left` (the "cells still open" answer of the last 5 s) set from outside: the crew L4 starts the machines where
    /// the recorded JS job's stood (BuildJob::load); None forgets it.
    pub fn set_cache(&self, v: Option<(f64, bool)>) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }
}

/// `machines(t)`.
#[derive(Debug, Default)]
pub struct Machines {
    /// source cell -> its machine (an index into `machines`)
    pub gate: HashMap<usize, usize>,
    /// in `gate`'s insertion order
    pub gate_order: Vec<usize>,
    pub machines: Vec<Machine>,
    /// observer cell -> the cell it watches
    pub watch: HashMap<usize, usize>,
    pub groups: usize,
    pub group_of: HashMap<usize, usize>,
    /// group -> its sources, in order
    pub sources: HashMap<usize, Vec<usize>>,
}

/// `machines(t)`, computed once per target.
pub fn machines(t: &Target) -> &Machines {
    t.machines.get_or_init(|| compute(t))
}

fn compute(t: &Target) -> Machines {
    let mut parts = Vec::new();
    for i in 0..t.n {
        if t.is_air(i) {
            continue;
        }
        if is_part(S::bare(&t.state_of(i).name)) {
            parts.push(i);
        }
    }
    let is_part_cell: std::collections::HashSet<usize> = parts.iter().copied().collect();
    let mut group: HashMap<usize, usize> = HashMap::new();
    let mut g = 0usize;
    for &p in &parts {
        if group.contains_key(&p) {
            continue;
        }
        let mut q = vec![p];
        group.insert(p, g);
        let mut k = 0;
        while k < q.len() {
            let c = t.cell(q[k]);
            k += 1;
            for dx in -2..=2 {
                for dy in -2..=2 {
                    for dz in -2..=2 {
                        let (x, y, z) = (c[0] + dx, c[1] + dy, c[2] + dz);
                        if !t.inside(x, y, z) {
                            continue;
                        }
                        let j = t.idx(x, y, z);
                        if is_part_cell.contains(&j) && !group.contains_key(&j) {
                            group.insert(j, g);
                            q.push(j);
                        }
                    }
                }
            }
        }
        g += 1;
    }
    let mut boxes: HashMap<usize, [i32; 6]> = HashMap::new();
    let grow = |boxes: &mut HashMap<usize, [i32; 6]>, id: usize, x: i32, y: i32, z: i32| {
        let r = boxes.entry(id).or_insert([x, x, y, y, z, z]);
        r[0] = r[0].min(x);
        r[1] = r[1].max(x);
        r[2] = r[2].min(y);
        r[3] = r[3].max(y);
        r[4] = r[4].min(z);
        r[5] = r[5].max(z);
    };
    for &p in &parts {
        let c = t.cell(p);
        let id = group[&p];
        let w = t.state_of(p);
        grow(&mut boxes, id, c[0] - 1, c[1] - 1, c[2] - 1);
        grow(&mut boxes, id, c[0] + 1, c[1] + 1, c[2] + 1);
        if S::bare(&w.name).ends_with("piston") {
            if let Some(d) = w.prop("facing").and_then(vec_of) {
                grow(
                    &mut boxes,
                    id,
                    c[0] + d[0] * 13,
                    c[1] + d[1] * 13,
                    c[2] + d[2] * 13,
                );
            }
        }
    }
    let mut m = Machines {
        groups: g,
        ..Default::default()
    };
    let mut by_group: HashMap<usize, usize> = HashMap::new();
    let b = t.bx;
    let s = t.size;
    for &p in &parts {
        let w = t.state_of(p);
        let n = S::bare(&w.name);
        if is_source(w) {
            let id = group[&p];
            let mi = match by_group.get(&id) {
                Some(&mi) => mi,
                None => {
                    let r = boxes[&id];
                    let mut l = Vec::new();
                    for y in r[2].max(b[1])..=r[3].min(b[1] + s[1] - 1) {
                        for z in r[4].max(b[2])..=r[5].min(b[2] + s[2] - 1) {
                            for x in r[0].max(b[0])..=r[1].min(b[0] + s[0] - 1) {
                                let j = t.idx(x, y, z);
                                if t.is_air(j) {
                                    continue;
                                }
                                if !is_source(t.state_of(j)) {
                                    l.push(j);
                                }
                            }
                        }
                    }
                    m.machines.push(Machine {
                        id,
                        cells: l,
                        cache: Mutex::new(None),
                    });
                    by_group.insert(id, m.machines.len() - 1);
                    m.machines.len() - 1
                }
            };
            if m.gate.insert(p, mi).is_none() {
                m.gate_order.push(p);
            }
        }
        if n == "observer" {
            if let Some(d) = w.prop("facing").and_then(vec_of) {
                let c = t.cell(p);
                if t.inside(c[0] + d[0], c[1] + d[1], c[2] + d[2]) {
                    m.watch
                        .insert(p, t.idx(c[0] + d[0], c[1] + d[1], c[2] + d[2]));
                }
            }
        }
    }
    for &p in &m.gate_order {
        m.sources.entry(group[&p]).or_default().push(p);
    }
    m.group_of = group;
    m
}

/// `powered(t, i, have)`: is the machine of part i powered yet (every source of it stands in the world)? `have(j)`: the state in cell j.
pub fn powered(t: &Target, i: usize, have: &dyn Fn(usize) -> Option<St>) -> bool {
    let m = machines(t);
    let Some(id) = m.group_of.get(&i) else {
        return true;
    };
    let Some(src) = m.sources.get(id).filter(|s| !s.is_empty()) else {
        return true;
    };
    src.iter()
        .all(|&j| have(j).is_some_and(|h| S::bare(&h.name) == S::bare(&t.state_of(j).name)))
}

/// `waits(t, tk, open, now)`: why a place or fix of cell `i` waits for its machine, or None. `open(j)`: is cell j still to place.
pub fn waits(
    t: &Target,
    i: Option<usize>,
    open: &dyn Fn(usize) -> bool,
    now: f64,
) -> Option<&'static str> {
    let i = i?;
    let m = machines(t);
    if let Some(&mi) = m.gate.get(&i) {
        let mac = &m.machines[mi];
        let mut c = mac.cache.lock().unwrap_or_else(|e| e.into_inner());
        let left = match *c {
            Some((at, left)) if now - at <= 5000.0 => left,
            _ => {
                let left = mac.cells.iter().any(|&j| open(j));
                *c = Some((now, left));
                left
            }
        };
        if left {
            return Some("a power source: placed when its machine stands");
        }
    }
    if let Some(&wi) = m.watch.get(&i) {
        if open(wi) {
            return Some("an observer: placed when the cell it watches stands");
        }
    }
    None
}
