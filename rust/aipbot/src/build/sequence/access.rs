//! Access columns (docs/proposed/BUILD-ORDER-v1.md section 6; Fable, 2026-12-06): on build_ci climbing and coming down are 81 % of the
//! crew's walking. A bot that climbs a standing scaffolding column instead of pillaring to every high cell saves most of it. The columns
//! are a small cover of the high cells: greedy set cover over (x, z) positions that hold no blueprint cell up to the column's top and are
//! not in the no-temp set (cells an observer watches). A column covers a high cell within `REACH_COLS` columns (a square) whose height it
//! reaches. The builder raises them from the ground (drive/column.rs), climbs them, and removes them by breaking the foot.

use super::graph::Cell;
use std::collections::{HashMap, HashSet};

/// Cells this many layers over the blueprint's floor count as high.
pub const HIGH: i32 = 8;
/// A column covers cells within this many columns of it (a 7 x 7 square: a bot in the column reaches 4.5 blocks from its eye).
pub const REACH_COLS: i32 = 3;

/// An access column: x, z and the highest layer a bot stands in (blueprint coordinates; the foot is wherever the ground is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub x: i32,
    pub z: i32,
    pub top: i32,
}

/// The cover of the blueprint's high cells (`cells`: every non-air cell; `no_temp`: cells a temporary block may not take).
pub fn columns(
    cells: &HashSet<Cell>,
    size: [i32; 3],
    no_temp: &HashSet<Cell>,
    raised: &HashSet<Cell>,
) -> Vec<Access> {
    // `raised`: the target's own scaffolding columns, raised from their foot anyway (drive/column.rs): nothing to cover
    let high: Vec<Cell> = cells
        .iter()
        .copied()
        .filter(|c| c[1] >= HIGH && !raised.contains(c))
        .collect();
    if high.is_empty() {
        return Vec::new();
    }
    // per column: the first layer it may not pass (the lowest blueprint or no-temp cell in it)
    let mut stop: HashMap<(i32, i32), i32> = HashMap::new();
    for c in cells.iter().chain(no_temp.iter()) {
        let e = stop.entry((c[0], c[2])).or_insert(i32::MAX);
        *e = (*e).min(c[1]);
    }
    let free_to = |x: i32, z: i32| {
        stop.get(&(x, z))
            .copied()
            .unwrap_or(i32::MAX)
            .saturating_sub(1)
    };
    let mut left: HashSet<Cell> = high.iter().copied().collect();
    let mut out = Vec::new();
    let r = REACH_COLS;
    while !left.is_empty() {
        let mut best: Option<(usize, Access)> = None;
        for x in -r..size[0].abs() + r {
            for z in -r..size[2].abs() + r {
                let ft = free_to(x, z);
                if ft < HIGH - 1 {
                    continue;
                }
                let covered: Vec<&Cell> = left
                    .iter()
                    .filter(|c| (c[0] - x).abs().max((c[2] - z).abs()) <= r && c[1] - 2 <= ft)
                    .collect();
                if covered.is_empty() {
                    continue;
                }
                let top = covered
                    .iter()
                    .map(|c| (c[1] - 1).min(ft))
                    .max()
                    .unwrap_or(ft);
                if best.as_ref().is_none_or(|b| covered.len() > b.0) {
                    best = Some((covered.len(), Access { x, z, top }));
                }
            }
        }
        let Some((_, a)) = best else {
            break;
        };
        let ft = free_to(a.x, a.z);
        left.retain(|c| !((c[0] - a.x).abs().max((c[2] - a.z).abs()) <= r && c[1] - 2 <= ft));
        out.push(a);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floating_platform_gets_one_column_that_passes_no_blueprint_cell() {
        // a 3 x 3 platform at layer 20 over open ground
        let cells: HashSet<Cell> = (0..3)
            .flat_map(|x| (0..3).map(move |z| [x, 20, z]))
            .collect();
        let cols = columns(&cells, [3, 21, 3], &HashSet::new(), &HashSet::new());
        assert_eq!(cols.len(), 1, "{cols:?}");
        let a = cols[0];
        assert!(a.top >= 18 && a.top <= 19, "{a:?}");
        assert!(
            (0..=a.top).all(|y| !cells.contains(&[a.x, y, a.z])),
            "{a:?}"
        );
    }

    #[test]
    fn an_observers_watched_cell_is_never_a_column() {
        let cells: HashSet<Cell> = [[0, 12, 0]].into_iter().collect();
        // every position within reach is forbidden but one
        let mut no_temp = HashSet::new();
        for x in -3..4 {
            for z in -3..4 {
                if (x, z) != (2, 0) {
                    no_temp.insert([x, 0, z]);
                }
            }
        }
        let cols = columns(&cells, [1, 13, 1], &no_temp, &HashSet::new());
        assert_eq!(
            cols.iter().map(|a| (a.x, a.z)).collect::<Vec<_>>(),
            vec![(2, 0)]
        );
    }

    #[test]
    fn low_builds_need_no_column() {
        let cells: HashSet<Cell> = (0..4).map(|x| [x, 0, 0]).collect();
        assert!(columns(&cells, [4, 1, 1], &HashSet::new(), &HashSet::new()).is_empty());
    }
}
