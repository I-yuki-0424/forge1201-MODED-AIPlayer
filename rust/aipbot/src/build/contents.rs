//! The data side of src/native/inventory/contents.js the build target reads: `fromBlockEntity` (a block entity's `Items`) and
//! `blueprintContainers` (the containers of a blueprint whose block entity holds items, as set_contents goals; a double chest is one goal of
//! 54 slots at its right half). The click planning (`planClicks`, `compare`, `signalOf`) is the inventory's and is not here.

use crate::proto::nbt::Nbt;
use crate::work::jobs::blueprint::{Blueprint, BpBlock};
use crate::work::js;
use crate::work::nbtfile::{js_string, list, simple_is_empty, simple_number, simple_truthy};
use crate::work::pat::{bare, shulker};
use std::collections::{HashMap, HashSet};

/// One stack of a goal: slot, item (bare), count.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub slot: f64,
    pub item: String,
    pub count: f64,
}

/// `fromBlockEntity(be)` as (stacks without components, how many had components).
pub fn from_block_entity(be: &Nbt) -> (Vec<Slot>, usize) {
    let items = match be.get("Items") {
        Some(l @ Nbt::List(..)) => list(l),
        _ => &[],
    };
    let mut keep: Vec<Slot> = Vec::new();
    let mut skipped = 0usize;
    for it in items {
        let Some(id) = it.get("id").filter(|v| simple_truthy(v)) else {
            continue;
        };
        let slot = it.get("Slot").map(simple_number).unwrap_or(f64::NAN);
        let count = match it.get("count").or_else(|| it.get("Count")) {
            Some(c) => simple_number(c),
            None => 1.0,
        };
        if !(slot.fract() == 0.0 && slot.is_finite())
            || slot < 0.0
            || count.is_nan()
            || count <= 0.0
        {
            continue;
        }
        let extra = it.get("components").or_else(|| it.get("tag"));
        if extra.is_some_and(|e| !simple_is_empty(e)) {
            skipped += 1;
            continue;
        }
        keep.push(Slot {
            slot,
            item: bare(&js_string(id)).to_string(),
            count,
        });
    }
    keep.sort_by(|a, b| a.slot.total_cmp(&b.slot));
    (keep, skipped)
}

/// `CONTAINER`: the screens set_contents can fill.
pub fn is_container(n: &str) -> bool {
    matches!(
        n,
        "chest" | "trapped_chest" | "barrel" | "hopper" | "dropper" | "dispenser"
    ) || shulker(n)
}

fn step(d: &str) -> Option<(i32, i32)> {
    Some(match d {
        "north" => (0, -1),
        "east" => (1, 0),
        "south" => (0, 1),
        "west" => (-1, 0),
        _ => return None,
    })
}

/// `chestHalf(b, p)`: (is the first = right half, the partner's cell).
fn chest_half(
    b: &BpBlock,
    name: &str,
    props: &[(String, String)],
) -> Option<(bool, (i32, i32, i32))> {
    let t = js::get(props, "type")?;
    let f = js::get(props, "facing")?;
    if !matches!(bare(name), "chest" | "trapped_chest") || (t != "left" && t != "right") {
        return None;
    }
    step(f)?;
    let turn = if t == "left" {
        super::rules::cw(f)
    } else {
        super::rules::ccw(f)
    };
    let (dx, dz) = step(turn?)?;
    Some((t == "right", (b.x + dx, b.y, b.z + dz)))
}

/// A container goal of a blueprint, in world cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Container {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block: String,
    pub double: bool,
    pub skipped: usize,
    pub contents: Vec<Slot>,
}

/// `blueprintContainers(bp, origin)`.
pub fn blueprint_containers(bp: &Blueprint, origin: [i32; 3]) -> Vec<Container> {
    let mut at: HashMap<(i32, i32, i32), &BpBlock> = HashMap::new();
    for b in &bp.blocks {
        at.insert((b.x, b.y, b.z), b);
    }
    let items_of = |b: &BpBlock| match &b.nbt {
        Some(n) => from_block_entity(n),
        None => (Vec::new(), 0),
    };
    let mut done: HashSet<(i32, i32, i32)> = HashSet::new();
    let mut out = Vec::new();
    for b in &bp.blocks {
        let key = (b.x, b.y, b.z);
        if done.contains(&key) {
            continue;
        }
        let Some(p) = bp.palette.get(b.s as usize) else {
            continue;
        };
        let name = bare(&p.name);
        if !is_container(name) {
            continue;
        }
        let half = chest_half(b, &p.name, &p.props);
        let mut cell = b;
        let (contents, skipped, double);
        let other = half.and_then(|(_, partner)| at.get(&partner).copied());
        let pair = match (half, other) {
            (Some((first, partner)), Some(o)) => {
                let op = bp.palette.get(o.s as usize);
                let oh = op.and_then(|op| chest_half(o, &op.name, &op.props));
                match (op, oh) {
                    (Some(op), Some((ofirst, opartner)))
                        if bare(&op.name) == name && ofirst != first && opartner == key =>
                    {
                        Some((first, partner, o))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some((first, partner, o)) = pair {
            done.insert(partner);
            double = true;
            let (fb, sb) = if first { (b, o) } else { (o, b) };
            let (a, sa) = items_of(fb);
            let (c, sc) = items_of(sb);
            cell = fb;
            let mut all = a;
            all.extend(c.into_iter().map(|s| Slot {
                slot: s.slot + 27.0,
                ..s
            }));
            contents = all;
            skipped = sa + sc;
        } else {
            let (k, s) = items_of(b);
            contents = k;
            skipped = s;
            double = false;
        }
        if contents.is_empty() {
            continue;
        }
        out.push(Container {
            x: origin[0] + cell.x,
            y: origin[1] + cell.y,
            z: origin[2] + cell.z,
            block: name.to_string(),
            double,
            skipped,
            contents,
        });
    }
    out
}
