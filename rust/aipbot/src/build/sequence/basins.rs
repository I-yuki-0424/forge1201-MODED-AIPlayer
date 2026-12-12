//! The static partial order, part 2 (unit U1b): water. A basin is a 6-connected set of fluid cells (sources, flowing cells, bubble
//! columns, waterlogged blocks). Every blueprint cell that touches a basin by a face (its walls, floor, the blocks a bubble column stands
//! on) goes before every bucket of that basin, through one gate node (walls -> gate -> buckets: linear in the basin's size), so no water
//! runs before what holds it stands and no circuit beside it is washed away. A waterlogged block is placed dry with the walls and gets its
//! water as its own bucket step. Cells within one of a basin take no temporary block (a temporary would hold or divert the water).
//! A nether portal is handled the same way: its frame (the faces of the portal cells) before any portal cell.

use super::edges::{add, why, Cell, Graph, Model, Step, FACES};
use std::collections::{HashMap, HashSet};

pub struct Basins {
    pub basins: usize,
    pub buckets: usize,
}

fn wet(m: &Model, c: Cell) -> bool {
    match m.at(c) {
        Some(i) => m.source(i) || m.logged(i) || portal(m, i),
        None => m.derived.contains_key(&c),
    }
}

/// A nether portal block: lit after its whole frame stands (else the frame's next block breaks it), like water after its walls.
fn portal(m: &Model, i: u32) -> bool {
    m.name(i) == "nether_portal"
}

pub fn add_edges(m: &Model, g: &mut Graph) -> Basins {
    let mut seen: HashSet<Cell> = HashSet::new();
    let mut starts: Vec<Cell> = m
        .cells
        .iter()
        .enumerate()
        .filter(|(i, _)| m.source(*i as u32) || m.logged(*i as u32) || portal(m, *i as u32))
        .map(|(_, c)| *c)
        .collect();
    let mut der: Vec<Cell> = m.derived.keys().copied().collect();
    der.sort();
    starts.extend(der);
    let mut out = Basins {
        basins: 0,
        buckets: 0,
    };
    for s in starts {
        if !seen.insert(s) {
            continue;
        }
        let mut comp = vec![s];
        let mut k = 0;
        while k < comp.len() {
            let c = comp[k];
            k += 1;
            for d in FACES {
                let n = add(c, d);
                if wet(m, n) && seen.insert(n) {
                    comp.push(n);
                }
            }
        }
        let inside: HashSet<Cell> = comp.iter().copied().collect();
        let gate = g.add(Step::Gate);
        let mut walls: HashMap<u32, ()> = HashMap::new();
        let mut buckets = Vec::new();
        for &c in &comp {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let n = add(c, [dx, dy, dz]);
                        if !m.idx.contains_key(&n) {
                            g.no_temp.insert(n);
                        }
                    }
                }
            }
            if let Some(i) = m.at(c) {
                if m.logged(i) {
                    // the block itself holds water like a wall; its water is a bucket after the gate
                    walls.insert(g.place[i as usize], ());
                    let b = g.add(Step::Bucket(i));
                    g.bucket.insert(i, b);
                    g.edge(g.place[i as usize], b, why::LOGGED);
                    buckets.push(b);
                } else {
                    buckets.push(g.place[i as usize]);
                }
            }
            for d in FACES {
                let n = add(c, d);
                if inside.contains(&n) {
                    continue;
                }
                if let Some(j) = m.at(n) {
                    walls.insert(g.place[j as usize], ());
                }
            }
        }
        let mut wl: Vec<u32> = walls.into_keys().collect();
        wl.sort();
        for w in wl {
            g.edge(w, gate, why::WALL);
        }
        for b in &buckets {
            g.edge(gate, *b, why::WATER);
        }
        out.basins += 1;
        out.buckets += buckets.len();
    }
    g.no_temp.retain(|c| !m.idx.contains_key(c));
    out
}

#[cfg(test)]
mod tests {
    use super::super::edges::{base, Model};
    use super::*;

    #[test]
    fn order_plan_water_waits_for_every_wall_of_its_basin() {
        // a 1 x 1 pool: floor, four walls, the source, and a waterlogged slab beside it in the same basin
        let mut cells: Vec<([i32; 3], &str, &[(&str, &str)])> = vec![
            ([2, 0, 2], "stone", &[]),
            ([2, 0, 3], "stone", &[]),
            ([2, 1, 1], "stone", &[]),
            ([1, 1, 2], "stone", &[]),
            ([3, 1, 2], "stone", &[]),
            ([1, 1, 3], "stone", &[]),
            ([3, 1, 3], "stone", &[]),
            ([2, 1, 4], "stone", &[]),
        ];
        cells.push(([2, 1, 2], "water", &[("level", "0")]));
        cells.push((
            [2, 1, 3],
            "stone_slab",
            &[("type", "bottom"), ("waterlogged", "true")],
        ));
        let b = super::super::edges::tests::bp(&cells);
        let m = Model::new(&b);
        let mut g = base(&m);
        let r = add_edges(&m, &mut g);
        assert_eq!((r.basins, r.buckets), (1, 2));
        let src = g.place[m.at([2, 1, 2]).unwrap() as usize];
        let gate = g.preds[src as usize][0].0;
        assert_eq!(g.nodes[gate as usize], Step::Gate);
        // every stone and the slab (dry) before the gate
        assert_eq!(g.preds[gate as usize].len(), 9);
        assert!(g.no_temp.contains(&[2, 2, 2]));
    }
}
