//! The linear-time planner (unit U2a): Kahn's algorithm over the step graph (`edges`, `basins`, `machine_edges`) with the click as an
//! OR-condition. A place step is ready when its hard predecessors are done and one of its allowed click faces (`edges::click_mask`)
//! touches a standing clickable cell (or the ground, for the bottom layer); that neighbour becomes the step's click and its edge. Ranks are
//! (wave, height, area): the wave is the synchronous wavefront step (1 + the latest of the predecessors and the click), so the order is
//! O((N + E) log N) where the old rollout (`plan.rs`) rescanned every open cell at every step.
//!
//! A cell whose predecessors are done but that has no click face for `DEFER` waves gets a planned temporary block on an allowed face (or a
//! pillar of two, the lower one clicked on something standing or on the ground), outside the blueprint and the no-temp cells; it is
//! removed right after the cell. When nothing is ready and cells remain, the hard edges hold a cycle (observers watching each other): the
//! open step with the fewest unmet predecessors goes anyway and is listed. A cell with no click and no temporary is placed anyway too and
//! counted `unordered` (the plan says so; nothing is hidden).

use super::edges::{add, why, Cell, Graph, Model, Step, FACES};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// Waves a ready cell without a click face waits for a neighbour before it gets a temporary block.
pub const DEFER: u32 = 12;

/// How a step's click is made: on a neighbour cell, the ground, a temporary block, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    None,
    /// face index (`FACES`) of the step's cell toward what it is clicked on
    Face(u8),
}

pub struct Order {
    /// the steps in order (gates included; they are no action)
    pub seq: Vec<u32>,
    pub wave: Vec<u32>,
    pub click: Vec<Click>,
    /// steps forced by a cycle of hard edges: (step, the unmet predecessors it went without)
    pub cycles: Vec<(u32, Vec<u32>)>,
    /// place steps that went without a click face or temporary
    pub unordered: Vec<u32>,
    /// temporary blocks planned (Temp nodes this planner added)
    pub temps: usize,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Ev {
    Go,
    Check,
}

/// The order. `area[cell]`: the area of each cell (ties prefer a click neighbour in the same area).
pub fn order(m: &Model, g: &mut Graph, area: &[u16]) -> Order {
    let n0 = g.nodes.len();
    let mut succ: Vec<Vec<u32>> = vec![Vec::new(); n0];
    let mut unmet: Vec<u32> = vec![0; n0];
    for (b, ps) in g.preds.iter().enumerate() {
        for (a, _) in ps {
            succ[*a as usize].push(b as u32);
        }
        unmet[b] = ps.len() as u32;
    }
    let ncell = m.cells.len();
    let mask: Vec<u8> = (0..ncell as u32)
        .map(|i| super::edges::click_mask(m, i))
        .collect();
    let mut stands = vec![false; ncell];
    // piston heads standing now, and per gate the heads it raises
    // piston heads that stand, and the temporary blocks kept standing (clickable for any cell until the end)
    let mut head_up: HashSet<Cell> = HashSet::new();
    let mut kept: HashMap<Cell, (u32, Vec<u32>)> = HashMap::new();
    let mut heads_of_gate: HashMap<u32, Vec<Cell>> = HashMap::new();
    for (h, gt) in &g.head_gate {
        heads_of_gate.entry(*gt).or_default().push(*h);
    }
    let mut temp_at: HashMap<Cell, u32> = HashMap::new();
    let mut o = Order {
        seq: Vec::with_capacity(n0),
        wave: vec![0; n0],
        click: vec![Click::None; n0],
        cycles: Vec::new(),
        unordered: Vec::new(),
        temps: 0,
    };
    let mut done = vec![false; n0];
    let mut queued = vec![false; n0];
    // temporaries planned for a cell: removed after it
    let mut temps_for: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut heap: BinaryHeap<Reverse<(u32, i32, u16, Ev, u32)>> = BinaryHeap::new();
    let ycell = |g: &Graph, n: u32| g.cell_of(n).map_or(0, |c| m.cells[c as usize][1]);
    let ar = |g: &Graph, n: u32| g.cell_of(n).map_or(u16::MAX, |c| area[c as usize]);
    // the step needs a click: a place step, or the bucket of a fluid source cell
    let needs_click = |g: &Graph, n: u32| match g.nodes[n as usize] {
        Step::Place(_) => true,
        Step::Bucket(i) => g.place[i as usize] == n,
        _ => false,
    };
    // the click face of cell i now: a standing clickable neighbour on an allowed face (same area first), the ground
    let click_of = |stands: &[bool], extra: &HashSet<Cell>, i: u32| -> Option<(u8, u32)> {
        let c = m.cells[i as usize];
        let mut best: Option<(u8, u32, bool)> = None;
        for (f, d) in FACES.iter().enumerate() {
            if mask[i as usize] & (1 << f) == 0 {
                continue;
            }
            let k = add(c, *d);
            if f == 0 && c[1] == 0 {
                return Some((0, 0));
            }
            if let Some(j) = m.at(k) {
                if stands[j as usize] && m.clickable(j) {
                    let same = area[j as usize] == area[i as usize];
                    if best.is_none_or(|b| same && !b.2) {
                        best = Some((f as u8, j, same));
                    }
                }
            } else if extra.contains(&k) && best.is_none() {
                // a piston head that stands (its machine runs) or a kept temporary block: u32::MAX marks it
                best = Some((f as u8, u32::MAX, false));
            }
        }
        best.map(|(f, j, _)| (f, j))
    };
    let pred_wave = |o: &Order, g: &Graph, n: u32| {
        g.preds[n as usize]
            .iter()
            .map(|(p, _)| o.wave[*p as usize])
            .max()
            .unwrap_or(0)
    };
    // a node whose predecessors are all done: queue it (or wait for a click)
    macro_rules! ready {
        ($n:expr) => {{
            let n: u32 = $n;
            if !queued[n as usize] && !done[n as usize] {
                let w = pred_wave(&o, g, n);
                if needs_click(g, n) {
                    let i = g.cell_of(n).unwrap_or(0);
                    match click_of(&stands, &head_up, i) {
                        Some((f, j)) => {
                            let jw = if j == 0 && m.cells[i as usize][1] == 0 && f == 0 {
                                0
                            } else if j == u32::MAX {
                                w
                            } else {
                                o.wave[g.place[j as usize] as usize]
                            };
                            o.wave[n as usize] = w.max(jw) + 1;
                            o.click[n as usize] = Click::Face(f);
                            queued[n as usize] = true;
                            heap.push(Reverse((
                                o.wave[n as usize],
                                ycell(g, n),
                                ar(g, n),
                                Ev::Go,
                                n,
                            )));
                        }
                        None => {
                            heap.push(Reverse((w + DEFER, ycell(g, n), ar(g, n), Ev::Check, n)));
                        }
                    }
                } else {
                    o.wave[n as usize] = w + if matches!(g.nodes[n as usize], Step::Gate) {
                        0
                    } else {
                        1
                    };
                    queued[n as usize] = true;
                    heap.push(Reverse((
                        o.wave[n as usize],
                        ycell(g, n),
                        ar(g, n),
                        Ev::Go,
                        n,
                    )));
                }
            }
        }};
    }
    for n in 0..n0 as u32 {
        if unmet[n as usize] == 0 {
            ready!(n);
        }
    }
    let mut left = n0;
    // cells with neither a click face nor a place for a temporary: retried when nothing else can go, then placed anyway
    let mut stuck: Vec<(u32, u32)> = Vec::new();
    loop {
        while let Some(Reverse((wv, _, _, ev, n))) = heap.pop() {
            if done[n as usize] {
                continue;
            }
            if ev == Ev::Check {
                if queued[n as usize] {
                    continue;
                }
                let i = g.cell_of(n).unwrap_or(0);
                if click_of(&stands, &head_up, i).is_some() {
                    ready!(n);
                    continue;
                }
                // a temporary block (or two) on an allowed face
                match temp_chain(m, g, &stands, &temp_at, i, mask[i as usize]) {
                    Some((chain, f, soft)) => {
                        let mut prev_w = wv;
                        let mut ts = Vec::new();
                        for t in &chain {
                            let tn = g.add(Step::Temp(*t, false));
                            g.serves.insert(tn, i);
                            o.wave.push(prev_w + 1);
                            prev_w += 1;
                            o.click.push(Click::None);
                            done.push(true);
                            queued.push(true);
                            unmet.push(0);
                            succ.push(Vec::new());
                            o.seq.push(tn);
                            temp_at.insert(*t, tn);
                            ts.push(tn);
                            o.temps += 1;
                            if !soft {
                                // away from redstone and water: it stays, any cell may be clicked on it, removed at the end
                                kept.insert(*t, (tn, Vec::new()));
                                head_up.insert(*t);
                                for d in FACES {
                                    if let Some(j) = m.at(add(*t, d)) {
                                        let pn = g.place[j as usize];
                                        if pn != n
                                            && !queued[pn as usize]
                                            && !done[pn as usize]
                                            && unmet[pn as usize] == 0
                                        {
                                            ready!(pn);
                                        }
                                    }
                                }
                            }
                        }
                        // the cell's click edge goes to the last temporary
                        if let Some(&last) = ts.last() {
                            g.edge(last, n, why::TEMP);
                            if let Some(k) = kept.get_mut(&chain[chain.len() - 1]) {
                                k.1.push(n);
                            }
                        }
                        if soft {
                            temps_for.insert(n, ts);
                        }
                        o.wave[n as usize] = prev_w + 1;
                        o.click[n as usize] = Click::Face(f);
                        queued[n as usize] = true;
                        heap.push(Reverse((
                            o.wave[n as usize],
                            ycell(g, n),
                            ar(g, n),
                            Ev::Go,
                            n,
                        )));
                    }
                    None => stuck.push((wv, n)),
                }
                continue;
            }
            done[n as usize] = true;
            left -= 1;
            o.seq.push(n);
            if let Click::Face(f) = o.click[n as usize] {
                if let Some(i) = g.cell_of(n) {
                    let c = m.cells[i as usize];
                    let k = add(c, FACES[f as usize]);
                    if let Some(j) = m.at(k) {
                        if !temp_at.contains_key(&k) {
                            g.edge(g.place[j as usize], n, why::CLICK);
                        }
                    } else if let Some(&hg) = g.head_gate.get(&k) {
                        g.edge(hg, n, why::CLICK);
                    } else if let Some(kt) = kept.get_mut(&k) {
                        if !kt.1.contains(&n) {
                            g.edge(kt.0, n, why::TEMP);
                            kt.1.push(n);
                        }
                    }
                }
            }
            let mut newly: Vec<u32> = Vec::new();
            match g.nodes[n as usize] {
                Step::Place(i) | Step::Bucket(i) if g.place[i as usize] == n => {
                    stands[i as usize] = true;
                    // the temporaries this cell was clicked on go now
                    if let Some(ts) = temps_for.remove(&n) {
                        for &t in ts.iter().rev() {
                            if let Step::Temp(at, _) = g.nodes[t as usize] {
                                let un = g.add(Step::Untemp(at, false));
                                g.serves.insert(un, i);
                                g.edge(n, un, why::TEMP);
                                o.wave.push(o.wave[n as usize] + 1);
                                o.click.push(Click::None);
                                done.push(true);
                                queued.push(true);
                                unmet.push(0);
                                succ.push(Vec::new());
                                o.seq.push(un);
                                temp_at.remove(&at);
                            }
                        }
                    }
                    if m.clickable(i) {
                        let c = m.cells[i as usize];
                        for d in FACES {
                            if let Some(j) = m.at(add(c, d)) {
                                let pn = g.place[j as usize];
                                if !queued[pn as usize]
                                    && !done[pn as usize]
                                    && unmet[pn as usize] == 0
                                {
                                    newly.push(pn);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some(hs) = heads_of_gate.get(&n) {
                for h in hs {
                    head_up.insert(*h);
                    for d in FACES {
                        if let Some(j) = m.at(add(*h, d)) {
                            let pn = g.place[j as usize];
                            if !queued[pn as usize] && !done[pn as usize] && unmet[pn as usize] == 0
                            {
                                newly.push(pn);
                            }
                        }
                    }
                }
            }
            let ss = std::mem::take(&mut succ[n as usize]);
            for &s in &ss {
                unmet[s as usize] -= 1;
                if unmet[s as usize] == 0 {
                    newly.push(s);
                }
            }
            succ[n as usize] = ss;
            for s in newly {
                ready!(s);
            }
        }
        if left == 0 {
            break;
        }
        if !stuck.is_empty() {
            let before = stuck.len();
            let mut keep = Vec::new();
            for (wv, n) in std::mem::take(&mut stuck) {
                if done[n as usize] || queued[n as usize] {
                    continue;
                }
                let i = g.cell_of(n).unwrap_or(0);
                if click_of(&stands, &head_up, i).is_some() {
                    ready!(n);
                } else {
                    keep.push((wv, n));
                }
            }
            if keep.len() < before {
                stuck = keep;
                continue;
            }
            // none can be clicked: the lowest goes without a click
            keep.sort_by_key(|&(wv, n)| (ycell(g, n), wv, n));
            let (wv, n) = keep.remove(0);
            stuck = keep;
            o.unordered.push(n);
            o.wave[n as usize] = wv.max(pred_wave(&o, g, n) + 1);
            queued[n as usize] = true;
            heap.push(Reverse((
                o.wave[n as usize],
                ycell(g, n),
                ar(g, n),
                Ev::Go,
                n,
            )));
            continue;
        }
        // a cycle: the open step with the fewest unmet predecessors (lowest first) goes without them
        let pick = (0..n0 as u32)
            .filter(|&k| !done[k as usize] && !queued[k as usize])
            .min_by_key(|&k| (unmet[k as usize], ycell(g, k), k));
        let Some(k) = pick else { break };
        let open: Vec<u32> = g.preds[k as usize]
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| !done[*p as usize])
            .collect();
        o.cycles.push((k, open));
        unmet[k as usize] = 0;
        ready!(k);
    }
    // the kept temporary blocks go last, each after every cell clicked on it (top of a pillar first)
    let top = o.wave.iter().copied().max().unwrap_or(0) + 1;
    let mut ks: Vec<(Cell, (u32, Vec<u32>))> = kept.into_iter().collect();
    ks.sort_by_key(|(c, _)| (std::cmp::Reverse(c[1]), c[0], c[2]));
    for (at, (tn, users)) in ks {
        let un = g.add(Step::Untemp(at, false));
        if let Some(&i) = g.serves.get(&tn) {
            g.serves.insert(un, i);
        }
        g.edge(tn, un, why::TEMP);
        for u in users {
            g.edge(u, un, why::TEMP);
        }
        o.wave.push(top);
        o.click.push(Click::None);
        o.seq.push(un);
    }
    o
}

/// A temporary block (or a pillar of two) for cell i on one of its allowed faces: (cells bottom-up, the cell's click face).
fn temp_chain(
    m: &Model,
    g: &Graph,
    stands: &[bool],
    temp_at: &HashMap<Cell, u32>,
    i: u32,
    mask: u8,
) -> Option<(Vec<Cell>, u8, bool)> {
    let hard = |r: Option<(Vec<Cell>, u8)>, soft: bool| r.map(|(c, f)| (c, f, soft));
    hard(temp_tier(m, g, stands, temp_at, i, mask, false), false)
        .or_else(|| hard(pillar(m, g, stands, temp_at, i, mask, false), false))
        .or_else(|| hard(temp_tier(m, g, stands, temp_at, i, mask, true), true))
        .or_else(|| hard(pillar(m, g, stands, temp_at, i, mask, true), true))
}

/// The tallest pillar of temporary blocks a cell may get (the bots pillar up to it; every block is counted in `temps`).
pub const MAX_PILLAR: i32 = 64;

/// A pillar straight down from an allowed face's cell to something standing or the ground: the shortest over the faces.
fn pillar(
    m: &Model,
    g: &Graph,
    stands: &[bool],
    temp_at: &HashMap<Cell, u32>,
    i: u32,
    mask: u8,
    soft: bool,
) -> Option<(Vec<Cell>, u8)> {
    let c = m.cells[i as usize];
    let free = |p: Cell| {
        p[1] >= 0
            && !m.idx.contains_key(&p)
            && !m.derived.contains_key(&p)
            && !m.free.contains(&p)
            && !g.no_temp.contains(&p)
            && (soft || !g.soft_no_temp.contains(&p))
            && !temp_at.contains_key(&p)
    };
    let held = |p: Cell| {
        p[1] == 0
            || FACES.iter().any(|d| {
                let k = add(p, *d);
                k != c
                    && (m
                        .at(k)
                        .is_some_and(|j| stands[j as usize] && m.clickable(j))
                        || temp_at.contains_key(&k))
            })
    };
    let mut best: Option<(Vec<Cell>, u8)> = None;
    for (f, d) in FACES.iter().enumerate() {
        if mask & (1 << f) == 0 || f == 1 {
            continue;
        }
        let mut col = Vec::new();
        let mut p = add(c, *d);
        while free(p) && (col.len() as i32) < MAX_PILLAR {
            col.push(p);
            if held(p) {
                if best.as_ref().is_none_or(|b| col.len() < b.0.len()) {
                    let mut up = col.clone();
                    up.reverse();
                    best = Some((up, f as u8));
                }
                break;
            }
            p = add(p, [0, -1, 0]);
        }
    }
    best
}

fn temp_tier(
    m: &Model,
    g: &Graph,
    stands: &[bool],
    temp_at: &HashMap<Cell, u32>,
    i: u32,
    mask: u8,
    soft: bool,
) -> Option<(Vec<Cell>, u8)> {
    let c = m.cells[i as usize];
    let free = |p: Cell| {
        p[1] >= 0
            && !m.idx.contains_key(&p)
            && !m.derived.contains_key(&p)
            && !m.free.contains(&p)
            && !g.no_temp.contains(&p)
            && (soft || !g.soft_no_temp.contains(&p))
            && !temp_at.contains_key(&p)
    };
    let held = |p: Cell| {
        p[1] == 0
            || FACES.iter().any(|d| {
                let k = add(p, *d);
                k != c
                    && (m
                        .at(k)
                        .is_some_and(|j| stands[j as usize] && m.clickable(j))
                        || temp_at.contains_key(&k))
            })
    };
    // breadth first from the allowed faces' cells through free cells: the first one that can be clicked on something standing
    let mut prev: HashMap<Cell, (Cell, u8, u32)> = HashMap::new();
    let mut q = std::collections::VecDeque::new();
    for (f, d) in FACES.iter().enumerate() {
        if mask & (1 << f) == 0 {
            continue;
        }
        let t = add(c, *d);
        if free(t) && !prev.contains_key(&t) {
            prev.insert(t, (t, f as u8, 1));
            q.push_back(t);
        }
    }
    while let Some(p) = q.pop_front() {
        let (_, f, depth) = prev[&p];
        if held(p) {
            // the chain from p back to the face cell, bottom (clicked first) to top
            let mut chain = vec![p];
            let mut k = p;
            while prev[&k].0 != k {
                k = prev[&k].0;
                chain.push(k);
            }
            return Some((chain, f));
        }
        if depth >= TEMP_REACH {
            continue;
        }
        for d in FACES {
            let n = add(p, d);
            if n != c && free(n) && !prev.contains_key(&n) {
                prev.insert(n, (p, f, depth + 1));
                q.push_back(n);
            }
        }
    }
    None
}

/// How many temporary blocks a bridge to something standing may take (breadth first, any direction).
pub const TEMP_REACH: u32 = 4;

/// The ready-width profile: per wave, the place and bucket steps in it.
pub struct Profile {
    pub steps: usize,
    pub widths: Vec<usize>,
}

pub fn profile(g: &Graph, o: &Order) -> Profile {
    let mut by: HashMap<u32, usize> = HashMap::new();
    for &n in &o.seq {
        if matches!(g.nodes[n as usize], Step::Place(_) | Step::Bucket(_)) {
            *by.entry(o.wave[n as usize]).or_default() += 1;
        }
    }
    let max = by.keys().copied().max().unwrap_or(0);
    let widths: Vec<usize> = (1..=max)
        .map(|w| by.get(&w).copied().unwrap_or(0))
        .collect();
    Profile {
        steps: widths.iter().filter(|w| **w > 0).count(),
        widths,
    }
}

impl Profile {
    /// "steps S; width p10/p50/p90/max; neck: the longest run of waves narrower than `bots`; list schedule with `bots` vs ideal"
    pub fn line(&self, bots: usize) -> String {
        let mut w: Vec<usize> = self.widths.iter().copied().filter(|x| *x > 0).collect();
        w.sort();
        let q = |p: f64| {
            w.get(((w.len() as f64 - 1.0) * p) as usize)
                .copied()
                .unwrap_or(0)
        };
        let (mut neck, mut run) = (0, 0);
        for x in &self.widths {
            if *x < bots {
                run += 1;
                neck = neck.max(run);
            } else {
                run = 0;
            }
        }
        let total: usize = w.iter().sum();
        let sched: usize = w.iter().map(|x| x.div_ceil(bots)).sum();
        let ideal = total.div_ceil(bots);
        format!(
            "WIDTH waves={} p10={} p50={} p90={} max={} neck<{bots}={} sched{bots}={} ideal={} eff={:.1}%",
            self.widths.len(),
            q(0.1),
            q(0.5),
            q(0.9),
            q(1.0),
            neck,
            sched,
            ideal,
            100.0 * ideal as f64 / sched.max(1) as f64
        )
    }
}

/// Every edge of the graph after ordering, checked: true when the order honours them all (cycle breaks excepted).
pub fn honours(g: &Graph, o: &Order) -> Vec<(u32, u32, u8)> {
    let mut pos = vec![usize::MAX; g.nodes.len()];
    for (k, &n) in o.seq.iter().enumerate() {
        pos[n as usize] = k;
    }
    let broken: HashSet<u32> = o.cycles.iter().map(|(k, _)| *k).collect();
    let mut bad = Vec::new();
    for (b, ps) in g.preds.iter().enumerate() {
        if broken.contains(&(b as u32)) {
            continue;
        }
        for (a, w) in ps {
            if pos[*a as usize] >= pos[b] {
                bad.push((*a, b as u32, *w));
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::super::edges::{base, tests::bp, Model};
    use super::*;

    #[test]
    fn order_plan_floating_cell_gets_a_temporary_and_the_order_is_linear() {
        // a stone at layer 2 over air with nothing beside it: a pillar of two temporaries under it, removed after
        let b = bp(&[([3, 0, 3], "stone", &[]), ([5, 2, 5], "stone", &[])]);
        let m = Model::new(&b);
        let mut g = base(&m);
        let area = vec![0u16; m.cells.len()];
        let o = order(&m, &mut g, &area);
        assert!(o.unordered.is_empty() && o.cycles.is_empty());
        assert_eq!(o.temps, 2);
        let kinds: Vec<Step> = o.seq.iter().map(|n| g.nodes[*n as usize]).collect();
        let untemps = kinds
            .iter()
            .filter(|k| matches!(k, Step::Untemp(..)))
            .count();
        assert_eq!(untemps, 2, "{kinds:?}");
        assert!(honours(&g, &o).is_empty());
    }
}
