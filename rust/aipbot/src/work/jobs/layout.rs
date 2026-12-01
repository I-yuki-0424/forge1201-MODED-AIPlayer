//! Port of src/work/jobs/layout.js: a floor, a wall, the four walls of a room or a solid fill of one block type, as the cell list a structure is.

use crate::work::world::dimensions::{self, Learned};

pub const MAX_CELLS: usize = 40_000;
pub const MAX_SIDE: i32 = 256;
pub const MAX_HEIGHT: i32 = 64;
pub const MAX_FILL_HEIGHT: i32 = 256;
pub const KINDS: [&str; 4] = ["floor", "wall", "room", "fill"];

/// The operator's request; numbers as given (None = undefined; a value that is no number is NaN).
#[derive(Clone, Debug, Default)]
pub struct LayoutSpec {
    pub kind: String,
    pub block: Option<String>,
    pub x0: Option<f64>,
    pub z0: Option<f64>,
    pub x1: Option<f64>,
    pub z1: Option<f64>,
    pub y: Option<f64>,
    pub height: Option<f64>,
    pub dim: Option<String>,
    pub limits: Option<Learned>,
}

/// A layout cell relative to the minimum corner.
#[derive(Clone, Debug, PartialEq)]
pub struct LCell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub origin: [i32; 3],
    pub size: [i32; 3],
    pub cells: Vec<LCell>,
    pub count: usize,
    pub describe: String,
    pub block: String,
    pub kind: String,
    pub height: i32,
    /// [x0, z0, x1, z1]
    pub boxes: Vec<[i32; 4]>,
    pub along: Option<char>,
}

fn block_ok(b: &str) -> bool {
    // /^([a-z0-9_.-]{1,32}:)?[a-z0-9_]{1,64}$/
    let (ns, name) = match b.split_once(':') {
        Some((a, n)) => (Some(a), n),
        None => (None, b),
    };
    let ns_ok = ns.is_none_or(|a| {
        (1..=32).contains(&a.len())
            && a.bytes().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'.' | b'-')
            })
    });
    ns_ok
        && (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}
fn not_placeable(b: &str) -> bool {
    matches!(
        b,
        "air"
            | "cave_air"
            | "void_air"
            | "water"
            | "lava"
            | "bedrock"
            | "barrier"
            | "structure_void"
            | "jigsaw"
            | "command_block"
    )
}

/// `layout(s)`.
pub fn layout(s: &LayoutSpec) -> Result<Layout, String> {
    if !KINDS.contains(&s.kind.as_str()) {
        return Err(format!("kind: one of {}", KINDS.join(", ")));
    }
    let block_in = s.block.as_deref().unwrap_or("");
    if s.block.is_none()
        || !block_ok(block_in)
        || not_placeable(block_in.strip_prefix("minecraft:").unwrap_or(block_in))
    {
        return Err(
            "block: a placeable block such as cobblestone, oak_planks or create:andesite_casing"
                .into(),
        );
    }
    let mut v = [0i32; 5];
    for (i, (k, x)) in [
        ("x0", s.x0),
        ("z0", s.z0),
        ("x1", s.x1),
        ("z1", s.z1),
        ("y", s.y),
    ]
    .into_iter()
    .enumerate()
    {
        match x {
            Some(x) if x.is_finite() && x.fract() == 0.0 && x.abs() <= 29_999_000.0 => {
                v[i] = x as i32
            }
            _ => return Err(format!("{k} must be an integer")),
        }
    }
    let [sx0, sz0, sx1, sz1, sy] = v;
    let height_v = if s.kind == "floor" {
        1.0
    } else {
        s.height.unwrap_or(3.0)
    };
    let max_h = if s.kind == "fill" {
        MAX_FILL_HEIGHT
    } else {
        MAX_HEIGHT
    };
    if !(height_v.is_finite()
        && height_v.fract() == 0.0
        && height_v >= 1.0
        && height_v <= max_h as f64)
    {
        return Err(format!("height: 1..{max_h}"));
    }
    let height = height_v as i32;
    let p = dimensions::profile(s.dim.as_deref().unwrap_or("overworld"), s.limits)?;
    if sy < p.min_y || sy + height - 1 > p.max_y {
        return Err(format!(
            "the layers must lie between y {} and y {} in {}",
            p.min_y, p.max_y, p.name
        ));
    }
    let block = block_in
        .strip_prefix("minecraft:")
        .unwrap_or(block_in)
        .to_string();
    let (x0, x1, z0, z1) = (sx0.min(sx1), sx0.max(sx1), sz0.min(sz1), sz0.max(sz1));
    if s.kind == "wall" && x0 != x1 && z0 != z1 {
        return Err("a wall runs straight: along x (z from = z to) or along z (x from = x to). Drag a line on the map, or make one pair of numbers equal.".into());
    }
    if x1 - x0 >= MAX_SIDE || z1 - z0 >= MAX_SIDE {
        return Err(format!("at most {MAX_SIDE} blocks per side"));
    }
    let mut flat: Vec<(i32, i32)> = Vec::new();
    if s.kind == "room" {
        if x1 - x0 < 1 || z1 - z0 < 1 {
            return Err(
                "a room needs at least 2 x 2 blocks (for one straight line use a wall)".into(),
            );
        }
        for x in x0..=x1 {
            for z in z0..=z1 {
                if x == x0 || x == x1 || z == z0 || z == z1 {
                    flat.push((x, z));
                }
            }
        }
    } else {
        for x in x0..=x1 {
            for z in z0..=z1 {
                flat.push((x, z));
            }
        }
    }
    let count = flat.len() * height as usize;
    if count > MAX_CELLS {
        return Err(format!(
            "{count} blocks is too many (at most {MAX_CELLS}): make it smaller or split it"
        ));
    }
    let mut cells = Vec::with_capacity(count);
    for (x, z) in &flat {
        for dy in 0..height {
            cells.push(LCell {
                x: x - x0,
                y: dy,
                z: z - z0,
            });
        }
    }
    let (w, d) = (x1 - x0 + 1, z1 - z0 + 1);
    let along = (s.kind == "wall").then_some(if x0 != x1 || z0 == z1 { 'x' } else { 'z' });
    let y = sy;
    let describe = match s.kind.as_str() {
        "fill" => format!("a solid block of {w} × {d} × {height} ({count} {block}), y {y} to {}, from x {x0} to {x1} and z {z0} to {z1}", y + height - 1),
        "floor" => format!("a floor of {w} × {d} ({count} {block}) at y {y}, from x {x0} to {x1} and z {z0} to {z1}"),
        "wall" => {
            let a = along == Some('x');
            format!(
                "a wall {} long and {height} high ({count} {block}), along {} from {}, y {y} to {}",
                if a { w } else { d },
                if a { 'x' } else { 'z' },
                if a { format!("x {x0} to {x1} at z {z0}") } else { format!("z {z0} to {z1} at x {x0}") },
                y + height - 1
            )
        }
        _ => format!("the four walls of a {w} × {d} room, {height} high ({count} {block}), y {y} to {}; the inside stays open", y + height - 1),
    };
    let boxes = if s.kind == "room" {
        vec![
            [x0, z0, x1, z0],
            [x0, z1, x1, z1],
            [x0, z0 + 1, x0, z1 - 1],
            [x1, z0 + 1, x1, z1 - 1],
        ]
    } else {
        vec![[x0, z0, x1, z1]]
    };
    Ok(Layout {
        origin: [x0, y, z0],
        size: [w, height, d],
        cells,
        count,
        describe,
        block,
        kind: s.kind.clone(),
        height,
        boxes,
        along,
    })
}
