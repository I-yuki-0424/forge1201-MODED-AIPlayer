//! src/skills/geometry.js: look angles, view rays, aim points (V8's Math.atan2 / Math.hypot: act::jsmath, aipcore::jsmath). `viewDir`,
//! `rayBox` and `raycast` are the body's (act::inputs), not written twice.

use super::world::Wv;
use crate::act::jsmath::atan2;
use aipcore::jsmath::{hypot, hypot2};
use aipcore::table::Box6;

pub use crate::act::inputs::{ray_box, view_dir, BLOCK_REACH, ENTITY_REACH, EYE};

pub type V3 = [f64; 3];

/// The protocol's faces: 0 down, 1 up, 2 north (-z), 3 south (+z), 4 west (-x), 5 east (+x).
pub const FACES: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// geometry.js `lookAngles`: (yaw, pitch) from `eye` at `p`.
pub fn look_angles(eye: V3, p: V3) -> (f64, f64) {
    let (dx, dy, dz) = (p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]);
    (atan2(-dx, -dz), atan2(dy, hypot2(dx, dz)))
}

/// geometry.js `angleDiff`: a - b in (-PI, PI].
pub fn angle_diff(a: f64, b: f64) -> f64 {
    let two = 2.0 * std::f64::consts::PI;
    let mut d = (a - b) % two;
    if d > std::f64::consts::PI {
        d -= two;
    }
    if d <= -std::f64::consts::PI {
        d += two;
    }
    d
}

/// A raycast hit (geometry.js `raycast`'s {x, y, z, face, t, point}).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub cell: [i32; 3],
    pub face: i32,
    pub t: f64,
    pub point: V3,
}

/// geometry.js `raycast` over a shapes accessor.
pub fn raycast(
    o: V3,
    d: V3,
    max: f64,
    shapes: &mut dyn FnMut(i32, i32, i32) -> Vec<Box6>,
) -> Option<RayHit> {
    crate::act::inputs::raycast(o, d, max, shapes).map(|(cell, face, t, point)| RayHit {
        cell,
        face,
        t,
        point,
    })
}

/// One aim point (geometry.js `aimPoints` entry).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub point: V3,
    pub face: i32,
    pub dist: f64,
}

/// geometry.js `aimPoints(eye, cell, w.shapesAt, {reach, face, limit})`: visible points on the block, nearest first.
pub fn aim_points(
    eye: V3,
    cell: [i32; 3],
    w: &mut Wv,
    reach: f64,
    face: Option<i32>,
    limit: usize,
) -> Vec<Aim> {
    let mut out: Vec<Aim> = Vec::new();
    let mut shapes = w.shapes_at(cell[0], cell[1], cell[2]);
    if shapes.is_empty() {
        shapes = w.outline(cell[0], cell[1], cell[2]);
    }
    let own = shapes.clone();
    let (cx, cy, cz) = (f64::from(cell[0]), f64::from(cell[1]), f64::from(cell[2]));
    for s in &shapes {
        let bx = [
            cx + s[0],
            cy + s[1],
            cz + s[2],
            cx + s[3],
            cy + s[4],
            cz + s[5],
        ];
        for (f, &n) in FACES.iter().enumerate() {
            if face.is_some_and(|ff| ff != f as i32) {
                continue;
            }
            let axis = if n[0] != 0 {
                0
            } else if n[1] != 0 {
                1
            } else {
                2
            };
            let pos = n[0] + n[1] + n[2] > 0;
            let plane = if pos { bx[axis + 3] } else { bx[axis] };
            let ea = eye[axis];
            if if pos { ea <= plane } else { ea >= plane } {
                continue;
            }
            let (a1, a2) = match axis {
                0 => (1, 2),
                1 => (0, 2),
                _ => (0, 1),
            };
            for (u, v) in [
                (0.5, 0.5),
                (0.25, 0.25),
                (0.75, 0.25),
                (0.25, 0.75),
                (0.75, 0.75),
            ] {
                let mut p = [0.0; 3];
                p[axis] = plane;
                p[a1] = bx[a1] + (bx[a1 + 3] - bx[a1]) * u;
                p[a2] = bx[a2] + (bx[a2 + 3] - bx[a2]) * v;
                let dist = hypot([p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]]);
                if dist > reach {
                    continue;
                }
                let d = [
                    (p[0] - eye[0]) / dist,
                    (p[1] - eye[1]) / dist,
                    (p[2] - eye[2]) / dist,
                ];
                let hit = raycast(eye, d, dist + 0.01, &mut |x, y, z| {
                    if [x, y, z] == cell {
                        own.clone()
                    } else {
                        w.shapes_at(x, y, z)
                    }
                });
                if let Some(h) = hit {
                    if h.cell == cell {
                        out.push(Aim {
                            point: p,
                            face: h.face,
                            dist,
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        a.dist
            .partial_cmp(&b.dist)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(limit);
    out
}

/// geometry.js `distToBox`.
pub fn dist_to_box(p: V3, b: Box6) -> f64 {
    let m =
        |lo: f64, a: f64, hi: f64| aipcore::jsmath::max(aipcore::jsmath::max(lo - a, 0.0), a - hi);
    hypot([
        m(b[0], p[0], b[3]),
        m(b[1], p[1], b[4]),
        m(b[2], p[2], b[5]),
    ])
}

/// geometry.js `entityBox`.
pub fn entity_box(pos: V3, w: f64, h: f64) -> Box6 {
    [
        pos[0] - w / 2.0,
        pos[1],
        pos[2] - w / 2.0,
        pos[0] + w / 2.0,
        pos[1] + h,
        pos[2] + w / 2.0,
    ]
}
