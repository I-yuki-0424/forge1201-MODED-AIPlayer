//! The split into areas (unit U2b): a k-d cut of the footprint (x, z) into `n` areas balanced by cell count, each cut at the plane that
//! the fewest hard edges cross within `SLACK` of the balanced position (the logic of job/tour.rs `tour_cut`, with the coupling term; that
//! file is not touched). Each area gets its cells' queue (the global order restricted to it) and the seam dependencies: per step, for
//! every other area, the last queue index there it must wait for (edges through gate nodes are followed to the real steps behind them).
//! A strict pop of each queue honouring those is a linear extension of the whole graph, so no interleaving of areas can deadlock.

use super::edges::{Graph, Model, Step};
use super::static_order::Order;

/// How far a cut may move off the balanced position (a share of the region's cells) to cross fewer edges.
pub const SLACK: f64 = 0.12;

/// Area per cell (0..n).
pub fn cut(m: &Model, g: &Graph, n: usize) -> Vec<u16> {
    let nc = m.cells.len();
    let mut area = vec![0u16; nc];
    // cell-to-cell edges (gates and temporaries are not geometry)
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for (b, ps) in g.preds.iter().enumerate() {
        let Some(bc) = (match g.nodes[b] {
            Step::Place(i) | Step::Bucket(i) => Some(i),
            _ => None,
        }) else {
            continue;
        };
        for (a, _) in ps {
            if let Step::Place(i) | Step::Bucket(i) = g.nodes[*a as usize] {
                if i != bc {
                    pairs.push((i, bc));
                }
            }
        }
    }
    let all: Vec<u32> = (0..nc as u32).collect();
    let mut next = 0u16;
    split(m, &pairs, all, n.max(1), &mut area, &mut next);
    area
}

fn split(
    m: &Model,
    pairs: &[(u32, u32)],
    cells: Vec<u32>,
    n: usize,
    area: &mut [u16],
    next: &mut u16,
) {
    if n <= 1 || cells.len() < 2 {
        for &c in &cells {
            area[c as usize] = *next;
        }
        *next += 1;
        return;
    }
    let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
    for &c in &cells {
        let p = m.cells[c as usize];
        for (k, a) in [0usize, 2].iter().enumerate() {
            lo[k] = lo[k].min(p[*a]);
            hi[k] = hi[k].max(p[*a]);
        }
    }
    let ax = if hi[0] - lo[0] >= hi[1] - lo[1] { 0 } else { 2 };
    let k = if ax == 0 { 0 } else { 1 };
    let width = (hi[k] - lo[k] + 1) as usize;
    let mut count = vec![0usize; width + 1];
    for &c in &cells {
        count[(m.cells[c as usize][ax] - lo[k]) as usize] += 1;
    }
    // crossings of the plane between v-1 and v: edges with one end < v and the other >= v, inside this region
    let mut inside = vec![false; m.cells.len()];
    for &c in &cells {
        inside[c as usize] = true;
    }
    let mut diff = vec![0i64; width + 2];
    for &(a, b) in pairs {
        if !inside[a as usize] || !inside[b as usize] {
            continue;
        }
        let (va, vb) = (
            m.cells[a as usize][ax] - lo[k],
            m.cells[b as usize][ax] - lo[k],
        );
        let (s, e) = (va.min(vb) as usize, va.max(vb) as usize);
        if s != e {
            diff[s + 1] += 1;
            diff[e + 1] -= 1;
        }
    }
    let n1 = n / 2;
    let frac = n1 as f64 / n as f64;
    let total = cells.len() as f64;
    let mut best: Option<(i64, f64, usize)> = None;
    let (mut left, mut cross) = (0usize, 0i64);
    for v in 1..width {
        left += count[v - 1];
        cross += diff[v];
        let share = left as f64 / total;
        let off = (share - frac).abs();
        if off > SLACK || left < n1 || cells.len() - left < n - n1 {
            continue;
        }
        if best.is_none_or(|b| cross < b.0 || (cross == b.0 && off < b.1)) {
            best = Some((cross, off, v));
        }
    }
    let v = match best {
        Some(b) => b.2,
        // no plane within the slack (one coordinate holds most cells): the balanced one
        None => {
            let mut acc = 0;
            let mut v = 1;
            for (i, c) in count.iter().enumerate() {
                acc += c;
                if acc as f64 >= frac * total {
                    v = i + 1;
                    break;
                }
            }
            v.min(width.max(2) - 1)
        }
    };
    let (a, b): (Vec<u32>, Vec<u32>) = cells
        .into_iter()
        .partition(|&c| ((m.cells[c as usize][ax] - lo[k]) as usize) < v);
    split(m, pairs, a, n1, area, next);
    split(m, pairs, b, n - n1, area, next);
}

/// The per-area queues and the seams.
pub struct Areas {
    pub n: usize,
    /// per area: its steps (graph nodes) in order
    pub queues: Vec<Vec<u32>>,
    /// per node: (its area, its index in that queue), u16::MAX for gates
    pub pos: Vec<(u16, u32)>,
    /// per node: the other areas' queue indexes it waits for, (area, index) sorted
    pub deps: Vec<Vec<(u16, u32)>>,
    /// steps with at least one cross-area dependency
    pub seam: usize,
    /// the longest chain of cross-area waits
    pub chain: usize,
}

fn merge(into: &mut Vec<(u16, u32)>, from: &[(u16, u32)]) {
    for &(a, i) in from {
        match into.iter_mut().find(|x| x.0 == a) {
            Some(x) => x.1 = x.1.max(i),
            None => into.push((a, i)),
        }
    }
}

pub fn queues(g: &Graph, o: &Order, area: &[u16], n: usize) -> Areas {
    let nn = g.nodes.len();
    let mut q: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut pos = vec![(u16::MAX, 0u32); nn];
    for &s in &o.seq {
        if g.nodes[s as usize] == Step::Gate {
            continue;
        }
        if let Some(c) = g.cell_of(s) {
            let a = area[c as usize];
            pos[s as usize] = (a, q[a as usize].len() as u32);
            q[a as usize].push(s);
        }
    }
    // what a node stands for when another waits on it: a real step itself, a gate the union of its predecessors' (in order: preds first)
    let mut reach: Vec<Vec<(u16, u32)>> = vec![Vec::new(); nn];
    let mut deps: Vec<Vec<(u16, u32)>> = vec![Vec::new(); nn];
    let mut hops = vec![0usize; nn];
    let (mut seam, mut chain) = (0, 0);
    // global rank: a predecessor that comes later is a cycle the planner broke (static_order::Order::cycles): no wait on it
    let mut rank = vec![usize::MAX; nn];
    for (k, &s) in o.seq.iter().enumerate() {
        rank[s as usize] = k;
    }
    for &s in &o.seq {
        let mut d: Vec<(u16, u32)> = Vec::new();
        let mut h = 0;
        for (p, _) in &g.preds[s as usize] {
            let p = *p as usize;
            if rank[p] > rank[s as usize] {
                continue;
            }
            if pos[p].0 == u16::MAX {
                merge(&mut d, &reach[p]);
            } else {
                merge(&mut d, &[pos[p]]);
            }
            h = h.max(hops[p] + usize::from(pos[p].0 != pos[s as usize].0 && pos[p].0 != u16::MAX));
        }
        hops[s as usize] = h;
        if pos[s as usize].0 == u16::MAX {
            reach[s as usize] = d;
            continue;
        }
        let me = pos[s as usize].0;
        d.retain(|x| x.0 != me);
        d.sort();
        if !d.is_empty() {
            seam += 1;
            chain = chain.max(h);
        }
        deps[s as usize] = d;
    }
    Areas {
        n,
        queues: q,
        pos,
        deps,
        seam,
        chain,
    }
}
