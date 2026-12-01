//! src/experts/ground.js: the ground above a stuck bot (the standing cell on the level of the open ground around it, nearest to the bot),
//! found from the loaded chunks: the tops of the columns in a ring (leaves and logs are not ground), their median level, the nearest cell
//! of that level. Pure over the skill world view.

use crate::skills::world::{Wv, K};
use aipcore::jsmath::hypot;

/// `TREE`: `(_leaves|_log|_wood|_stem|_wart_block|vine|^vine)$`
pub fn is_tree(n: &str) -> bool {
    ["_leaves", "_log", "_wood", "_stem", "_wart_block", "vine"]
        .iter()
        .any(|s| n.ends_with(s))
}

/// `columnTop(w, x, z, from, to)`: the standing cell above the top of column (x, z), or None (not loaded, or no ground in from..to).
pub fn column_top(w: &mut Wv, x: i32, z: i32, from: i32, to: i32) -> Option<i32> {
    let mut y = to;
    while y >= from {
        let k = w.kind_at(x, y, z);
        if k == K::Unknown {
            return None;
        }
        if k == K::Solid {
            let n = w.name_at(x, y, z).unwrap_or("");
            let n = n.strip_prefix("minecraft:").unwrap_or(n);
            if !is_tree(n) {
                return Some(y + 1);
            }
        }
        y -= 1;
    }
    None
}

/// `groundAbove(w, cell, {radius, up})`: { x, y, z, level } of the ground; columns 3..radius away, from 4 below to `up` above the bot.
pub fn ground_above(w: &mut Wv, cell: [i32; 3], radius: i32, up: i32) -> Option<([i32; 3], i32)> {
    let mut tops: Vec<([i32; 3], f64)> = Vec::new();
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let d = dx.abs().max(dz.abs());
            if d < 3 {
                continue;
            }
            if let Some(y) = column_top(w, cell[0] + dx, cell[2] + dz, cell[1] - 4, cell[1] + up) {
                tops.push((
                    [cell[0] + dx, y, cell[2] + dz],
                    hypot([f64::from(dx), f64::from(dz)]),
                ));
            }
        }
    }
    if tops.is_empty() {
        return None;
    }
    let mut ys: Vec<i32> = tops.iter().map(|t| t.0[1]).collect();
    ys.sort_unstable();
    let level = ys[ys.len() / 2];
    let mut here: Vec<&([i32; 3], f64)> = tops
        .iter()
        .filter(|t| (t.0[1] - level).abs() <= 1)
        .collect();
    here.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    here.first().map(|h| (h.0, level))
}
