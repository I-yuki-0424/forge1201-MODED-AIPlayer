//! src/work/bot/reflex.js, the pure parts: `dropBelow` (free cells under the feet), `escapeCell` (out of lava), `ceilingAbove` (the roof
//! over a water column within reach), `airNear` (the nearest air from a head under water). The watcher (`attach`: the fall, lava and breath
//! reflexes on the physics tick, `bot.__preempt`) is not ported yet: it plugs into the host as a per-bot check in `SvcBrain::tick` that
//! sets `Rules::preempt` and runs its small job as a task of its own before the command resumes (docs/proposed/bot-rust/work-bot.md).

use crate::skills::world::K;

/// reflex.js FALL_MIN, WATER_AT, LAVA_MS
pub const FALL_MIN: i32 = 5;
pub const WATER_AT: f64 = 3.2;
pub const LAVA_MS: f64 = 20000.0;

/// reflex.js `dropBelow(kindAt, x, y, z, limit)`: free cells (air, climb) under (x, y, z) until something else; `limit` when nothing within
/// it; None when a chunk is not loaded.
pub fn drop_below(
    kind_at: &mut dyn FnMut(i32, i32, i32) -> K,
    x: i32,
    y: i32,
    z: i32,
    limit: i32,
) -> Option<i32> {
    for d in 1..=limit {
        match kind_at(x, y - d, z) {
            K::Unknown => return None,
            K::Air | K::Climb => {}
            _ => return Some(d - 1),
        }
    }
    Some(limit)
}

/// reflex.js `escapeCell(kindAt, f, r)`: the nearest standable cell (air, air, solid floor) within `r` with no lava (danger) beside it or
/// beside its floor; the first of equal distance in the JS's loop order. (cell, distance)
pub fn escape_cell(
    kind_at: &mut dyn FnMut(i32, i32, i32) -> K,
    f: [i32; 3],
    r: i32,
) -> Option<([i32; 3], f64)> {
    let mut best: Option<([i32; 3], f64)> = None;
    for dx in -r..=r {
        for dz in -r..=r {
            for dy in -2..=5 {
                let (x, y, z) = (f[0] + dx, f[1] + dy, f[2] + dz);
                if kind_at(x, y, z) != K::Air
                    || kind_at(x, y + 1, z) != K::Air
                    || kind_at(x, y - 1, z) != K::Solid
                {
                    continue;
                }
                let lava = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(a, b)| {
                    kind_at(x + a, y, z + b) == K::Danger
                        || kind_at(x + a, y - 1, z + b) == K::Danger
                });
                if lava {
                    continue;
                }
                let d = aipcore::jsmath::hypot2(f64::from(dx), f64::from(dz)) + f64::from(dy.abs());
                if best.is_none_or(|b| d < b.1) {
                    best = Some(([x, y, z], d));
                }
            }
        }
    }
    best
}

fn water(n: Option<&str>) -> bool {
    matches!(
        n,
        Some("water" | "bubble_column" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant")
    )
}
fn air(n: Option<&str>) -> bool {
    matches!(n, Some("air" | "cave_air" | "void_air"))
}

/// reflex.js `ceilingAbove(nameAt, pos, reach)`: the first block above the water column the eye is in, when it is solid (not air, water,
/// lava, bedrock, a container or a bed) and within `reach` of the eye.
pub fn ceiling_above(
    name_at: &mut dyn FnMut(i32, i32, i32) -> Option<String>,
    pos: [f64; 3],
    reach: f64,
) -> Option<[i32; 3]> {
    let (x, z, eye) = (pos[0].floor() as i32, pos[2].floor() as i32, pos[1] + 1.62);
    let mut y = eye.floor() as i32;
    if name_at(x, y, z).as_deref() != Some("water") {
        return None;
    }
    while y < eye.floor() as i32 + 8 && name_at(x, y + 1, z).as_deref() == Some("water") {
        y += 1;
    }
    let top = name_at(x, y + 1, z)?;
    if top.is_empty()
        || matches!(
            top.as_str(),
            "air" | "cave_air" | "void_air" | "water" | "bubble_column" | "lava"
        )
        || top.contains("bedrock")
        || top.contains("chest")
        || top.contains("barrel")
        || top.contains("shulker")
        || top.ends_with("_bed")
    {
        return None;
    }
    (f64::from(y + 1) + 0.5 - eye <= reach).then_some([x, y + 1, z])
}

/// reflex.js `airNear(nameAt, pos, {max, r})`: a breadth-first swim through water (six neighbours, up first) to an air cell whose cell below
/// is water or air. (cell, steps)
pub fn air_near(
    name_at: &mut dyn FnMut(i32, i32, i32) -> Option<String>,
    pos: [f64; 3],
    max: usize,
    r: i32,
) -> Option<([i32; 3], u32)> {
    let (sx, sy, sz) = (
        pos[0].floor() as i32,
        (pos[1] + 1.62).floor() as i32,
        pos[2].floor() as i32,
    );
    if !water(name_at(sx, sy, sz).as_deref()) {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    seen.insert([sx, sy, sz]);
    let mut q: Vec<([i32; 3], u32)> = vec![([sx, sy, sz], 0)];
    let mut i = 0;
    while i < q.len() && i < max {
        let ([x, y, z], d) = q[i];
        for [dx, dy, dz] in [
            [0, 1, 0],
            [1, 0, 0],
            [-1, 0, 0],
            [0, 0, 1],
            [0, 0, -1],
            [0, -1, 0],
        ] {
            let c = [x + dx, y + dy, z + dz];
            if seen.contains(&c) || (c[0] - sx).abs() > r || (c[2] - sz).abs() > r || c[1] < sy - 3
            {
                continue;
            }
            seen.insert(c);
            let n = name_at(c[0], c[1], c[2]);
            if air(n.as_deref()) {
                let below = name_at(c[0], c[1] - 1, c[2]);
                if water(below.as_deref()) || air(below.as_deref()) {
                    return Some((c, d + 1));
                }
            }
            if water(n.as_deref()) {
                q.push((c, d + 1));
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // test_work_reflex_pure.js, the pure cases
    #[test]
    fn drop_below_like_the_js() {
        let col =
            |floor: i32| move |_x: i32, y: i32, _z: i32| if y <= floor { K::Solid } else { K::Air };
        assert_eq!(drop_below(&mut col(0), 0, 10, 0, 40), Some(9));
        assert_eq!(drop_below(&mut col(9), 0, 10, 0, 40), Some(0));
        assert_eq!(
            drop_below(
                &mut |_, y, _| if y == 4 { K::Water } else { K::Air },
                0,
                10,
                0,
                40
            ),
            Some(5)
        );
        assert_eq!(drop_below(&mut |_, _, _| K::Air, 0, 10, 0, 12), Some(12));
        assert_eq!(
            drop_below(
                &mut |_, y, _| if y < 6 { K::Unknown } else { K::Air },
                0,
                10,
                0,
                40
            ),
            None
        );
        assert_eq!(
            drop_below(
                &mut |_, y, _| if y > 7 {
                    K::Climb
                } else if y == 7 {
                    K::Solid
                } else {
                    K::Air
                },
                0,
                10,
                0,
                40
            ),
            Some(2)
        );
    }

    #[test]
    fn escape_cell_like_the_js() {
        let lava = |x: i32, y: i32, z: i32| {
            [[0, 0, 0], [1, 0, 0], [0, 0, 1], [-1, 0, 0], [0, 0, -1]].contains(&[x, y, z])
        };
        let c = escape_cell(
            &mut |x, y, z| {
                if lava(x, y, z) {
                    K::Danger
                } else if y < 0 {
                    if lava(x, y + 1, z) {
                        K::Danger
                    } else {
                        K::Solid
                    }
                } else {
                    K::Air
                }
            },
            [0, 0, 0],
            5,
        );
        let (c, d) = c.expect("a cell");
        assert!(!lava(c[0], c[1], c[2]) && d <= 3.0);
        assert_eq!(escape_cell(&mut |_, _, _| K::Danger, [0, 0, 0], 5), None);
    }

    #[test]
    fn breath_like_the_js() {
        let pocket = |roof: &'static str, top: i32| {
            move |_x: i32, y: i32, _z: i32| -> Option<String> {
                Some(
                    if (13..=top).contains(&y) {
                        "water"
                    } else if y == top + 1 {
                        roof
                    } else {
                        "stone"
                    }
                    .to_string(),
                )
            }
        };
        assert_eq!(
            ceiling_above(&mut pocket("stone", 17), [10.3, 13.0, 1.5], 4.5),
            Some([10, 18, 1])
        );
        assert_eq!(
            ceiling_above(&mut pocket("air", 17), [10.3, 13.0, 1.5], 4.5),
            None
        );
        assert_eq!(
            ceiling_above(&mut pocket("stone", 22), [10.3, 13.0, 1.5], 4.5),
            None
        );
        assert_eq!(
            ceiling_above(&mut pocket("chest", 17), [10.3, 13.0, 1.5], 4.5),
            None
        );
        assert_eq!(
            ceiling_above(&mut |_, _, _| Some("air".into()), [0.0, 64.0, 0.0], 4.5),
            None
        );
        let lid = |open: fn(i32, i32) -> bool| {
            move |x: i32, y: i32, z: i32| -> Option<String> {
                Some(
                    if x.abs() > 6 || z.abs() > 6 || y < 60 {
                        "stone"
                    } else if y <= 64 {
                        "water"
                    } else if y == 65 {
                        if open(x, z) {
                            "air"
                        } else {
                            "cobblestone"
                        }
                    } else {
                        "air"
                    }
                    .to_string(),
                )
            }
        };
        let a =
            air_near(&mut lid(|x, z| x == 3 && z == 0), [0.5, 61.0, 0.5], 600, 10).expect("air");
        assert_eq!(a.0, [3, 65, 0]);
        let b = air_near(&mut lid(|_, _| true), [0.5, 61.0, 0.5], 600, 10).expect("air");
        assert_eq!(b.0, [0, 65, 0]);
        assert_eq!(
            air_near(&mut lid(|_, _| false), [0.5, 61.0, 0.5], 600, 10),
            None
        );
    }
}
