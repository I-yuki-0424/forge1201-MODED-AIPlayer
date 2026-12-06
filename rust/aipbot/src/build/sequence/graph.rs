//! The order's hard edges from block semantics (docs/proposed/BUILD-ORDER-v1.md section 3): "A before B" when B cannot stand, or would
//! react wrongly, without A in its final state. Support (blocks that need the block under them, gravity blocks), attachment (wall torches,
//! ladders, wall signs, buttons and levers on a wall or ceiling, tripwire hooks), an observer after the cell it watches. Fluids go last
//! (a phase, `fluid`). Everything else the dry build finds (`solve`).

use super::dry::Want;
use std::collections::HashMap;

pub type Cell = [i32; 3];
/// cell -> the cells that must stand before it, each with the reason
pub type Preds = HashMap<Cell, Vec<(Cell, &'static str)>>;

fn prop<'a>(w: &'a Want, k: &str) -> Option<&'a str> {
    w.decided
        .iter()
        .find(|(a, _)| a == k)
        .map(|(_, v)| v.as_str())
}

fn dir(f: &str) -> Option<Cell> {
    Some(match f {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        _ => return None,
    })
}

fn add(a: Cell, b: Cell) -> Cell {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn fluid(n: &str) -> bool {
    n == "water" || n == "lava"
}

/// The cell a block hangs on, if it hangs on one other than the one under it.
fn attached_to(c: Cell, w: &Want) -> Option<Cell> {
    let n = w.name.as_str();
    let facing = prop(w, "facing").and_then(dir);
    let wall = n.ends_with("_wall_torch")
        || n == "wall_torch"
        || n == "ladder"
        || n.ends_with("_wall_sign")
        || n.ends_with("_wall_banner")
        || n.ends_with("_wall_head")
        || n.ends_with("_wall_skull")
        || n == "tripwire_hook"
        || n == "cocoa";
    if wall {
        // these face away from the block they hang on
        return facing.map(|f| [c[0] - f[0], c[1] - f[1], c[2] - f[2]]);
    }
    if n.ends_with("_button") || n == "lever" || n == "grindstone" {
        return match prop(w, "face") {
            Some("floor") => Some(add(c, [0, -1, 0])),
            Some("ceiling") => Some(add(c, [0, 1, 0])),
            Some("wall") => facing.map(|f| [c[0] - f[0], c[1] - f[1], c[2] - f[2]]),
            _ => None,
        };
    }
    if n.ends_with("_hanging_sign") || (n == "lantern" && prop(w, "hanging") == Some("true")) {
        return Some(add(c, [0, 1, 0]));
    }
    None
}

fn needs_under(n: &str) -> bool {
    forgeaip_sim::sim::needs_floor(n)
        || forgeaip_sim::sim::gravity_block(n)
        || n.ends_with("anvil")
        || n == "scaffolding"
        || n.ends_with("_bed")
        || n == "pointed_dripstone"
}

/// The hard edges of a blueprint (only between its own cells: a block on the ground needs nothing).
pub fn preds(want: &HashMap<Cell, Want>) -> Preds {
    let mut p: Preds = HashMap::new();
    let mut edge = |a: Cell, b: Cell, why: &'static str| {
        if a != b && want.contains_key(&a) {
            p.entry(b).or_default().push((a, why));
        }
    };
    for (&c, w) in want {
        let n = w.name.as_str();
        if needs_under(n) {
            edge(add(c, [0, -1, 0]), c, "support");
        }
        if let Some(a) = attached_to(c, w) {
            edge(a, c, "attached");
        }
        if n == "observer" {
            if let Some(f) = prop(w, "facing").and_then(dir) {
                edge(add(c, f), c, "watched");
            }
        }
        // a piston's head and the piston: the body first (the head is set by the body when it extends)
        if n == "piston_head" {
            if let Some(f) = prop(w, "facing").and_then(dir) {
                edge([c[0] - f[0], c[1] - f[1], c[2] - f[2]], c, "piston body");
            }
        }
    }
    p
}

/// Cells outside the blueprint a temporary block may not take (Fable, 2026-12-06): an observer's watched cell (a block there fires it) and
/// the free neighbours of redstone components (a temporary block is a full, conducting cube: it powers or cuts what touches it).
pub fn no_temp(want: &HashMap<Cell, Want>) -> std::collections::HashSet<Cell> {
    let mut out = std::collections::HashSet::new();
    for (&c, w) in want {
        let n = w.name.as_str();
        if n == "observer" {
            if let Some(f) = prop(w, "facing").and_then(dir) {
                out.insert(add(c, f));
            }
        }
        if super::plan::redstone(n) {
            for d in [
                [0, -1, 0],
                [0, 1, 0],
                [0, 0, -1],
                [0, 0, 1],
                [-1, 0, 0],
                [1, 0, 0],
            ] {
                out.insert(add(c, d));
            }
        }
    }
    out.retain(|c| !want.contains_key(c));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(name: &str, props: &[(&str, &str)]) -> Want {
        let mut decided: Vec<(String, String)> = props
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        decided.sort();
        Want {
            spec: String::new(),
            name: name.into(),
            decided,
        }
    }

    #[test]
    fn torches_rails_and_observers_get_their_edges() {
        let mut want = HashMap::new();
        want.insert([0, 0, 0], w("stone", &[]));
        want.insert([0, 1, 0], w("rail", &[("shape", "north_south")]));
        want.insert([1, 0, 0], w("redstone_wall_torch", &[("facing", "east")]));
        want.insert([0, 0, 2], w("observer", &[("facing", "north")]));
        want.insert([0, 0, 1], w("stone", &[]));
        let p = preds(&want);
        assert_eq!(p[&[0, 1, 0]], vec![([0, 0, 0], "support")]);
        assert_eq!(p[&[1, 0, 0]], vec![([0, 0, 0], "attached")]);
        assert_eq!(p[&[0, 0, 2]], vec![([0, 0, 1], "watched")]);
        assert!(!p.contains_key(&[0, 0, 0]));
    }
}
