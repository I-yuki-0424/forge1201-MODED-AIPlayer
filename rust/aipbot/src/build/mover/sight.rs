//! The pieces of src/build/place.js the mover uses: `botWorld` (a block accessor over the bot's world), `rayFirst`, `faceOf`, `clickable`,
//! `full`, `outlineOf`. Pure, line for line. (place.js as a whole, `ways` with vanilla's placement model, is build/place.rs's; when it lands
//! these are its functions and this file goes.)

use crate::build::state as S;
use crate::data::Registry;
use aipcore::jsmath::hypot;
use aipcore::world::World;

/// place.js `REACH`, `EYE`, `EYE_SNEAK`.
pub const REACH: f64 = 4.4;
pub const EYE: f64 = 1.62;
pub const EYE_SNEAK: f64 = 1.27;

/// vanilla.js `DIRS` and `VEC`.
pub const DIRS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
pub fn vec_of(d: &str) -> [i32; 3] {
    match d {
        "down" => [0, -1, 0],
        "up" => [0, 1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        _ => [1, 0, 0],
    }
}
/// vanilla.js `FACE`: the protocol's face number.
pub fn face_num(d: &str) -> i32 {
    match d {
        "down" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        _ => 5,
    }
}

/// A block as place.js reads it: name and shapes (properties are not read by the mover's part).
#[derive(Clone, Debug, PartialEq)]
pub struct PBlock {
    pub name: String,
    pub shapes: Vec<[f64; 6]>,
}

/// place.js's world accessor: `block(x, y, z)` -> None (not loaded), or the block (AIR for air, cave_air, void_air).
pub trait PWorld {
    fn block(&mut self, x: i32, y: i32, z: i32) -> Option<PBlock>;
}

/// place.js `botWorld(bot)` over a state world.
pub struct BotWorld<'a, W: World + ?Sized> {
    pub w: &'a mut W,
    pub reg: &'a Registry,
}
impl<W: World + ?Sized> PWorld for BotWorld<'_, W> {
    fn block(&mut self, x: i32, y: i32, z: i32) -> Option<PBlock> {
        let s = self.w.state(x, y, z)?;
        let n = self.reg.state_name(s);
        if S::is_air(n) {
            return Some(PBlock {
                name: "air".into(),
                shapes: Vec::new(),
            });
        }
        Some(PBlock {
            name: n.to_string(),
            shapes: self.reg.shapes(s).map(<[_]>::to_vec).unwrap_or_default(),
        })
    }
}

fn is_air(b: &Option<PBlock>) -> bool {
    b.as_ref().is_none_or(|b| S::is_air(&b.name))
}
fn is_fluid(b: &Option<PBlock>) -> bool {
    b.as_ref()
        .is_some_and(|b| matches!(b.name.as_str(), "water" | "lava" | "bubble_column"))
}

/// place.js `full(b)`: one box, the whole cell.
pub fn full(b: Option<&PBlock>) -> bool {
    b.is_some_and(|b| b.shapes.len() == 1 && b.shapes[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
}

/// What a ray hit (`{cell, prev, unknown}`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub cell: [i32; 3],
    pub prev: Option<[i32; 3]>,
    pub unknown: bool,
}

/// place.js `rayFirst(world, a, b)`: walk the ray a -> b cell by cell; the first cell (not air or fluid) it enters, and the cell before.
pub fn ray_first(w: &mut dyn PWorld, a: [f64; 3], b: [f64; 3]) -> Option<RayHit> {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = hypot(d);
    let dir = [d[0] / len, d[1] / len, d[2] / len];
    let sign = |v: f64| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            v
        }
    };
    let step = [sign(dir[0]), sign(dir[1]), sign(dir[2])];
    let mut cell = [
        a[0].floor() as i32,
        a[1].floor() as i32,
        a[2].floor() as i32,
    ];
    let t_d: Vec<f64> = dir
        .iter()
        .map(|&v| {
            if v == 0.0 {
                f64::INFINITY
            } else {
                (1.0 / v).abs()
            }
        })
        .collect();
    let mut t_m = [0.0f64; 3];
    for i in 0..3 {
        t_m[i] = if step[i] == 0.0 {
            f64::INFINITY
        } else if step[i] > 0.0 {
            (f64::from(cell[i]) + 1.0 - a[i]) * t_d[i]
        } else {
            (a[i] - f64::from(cell[i])) * t_d[i]
        };
    }
    let mut prev = None;
    for _ in 0..64 {
        let blk = w.block(cell[0], cell[1], cell[2]);
        if blk.is_none() {
            return Some(RayHit {
                cell,
                prev,
                unknown: true,
            });
        }
        if !is_air(&blk) && !is_fluid(&blk) {
            return Some(RayHit {
                cell,
                prev,
                unknown: false,
            });
        }
        prev = Some(cell);
        let k = if t_m[0] < t_m[1] {
            if t_m[0] < t_m[2] {
                0
            } else {
                2
            }
        } else if t_m[1] < t_m[2] {
            1
        } else {
            2
        };
        if t_m[k] > len + 1e-9 {
            return None;
        }
        cell[k] += step[k] as i32;
        t_m[k] += t_d[k];
    }
    None
}

/// place.js `faceOf(b, dir)`: the face of the block's boxes that points along `dir`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub axis: usize,
    pub plane: f64,
    pub rect: [[f64; 2]; 2],
    pub others: [usize; 2],
}
pub fn face_of(b: &PBlock, dir: &str) -> Option<Face> {
    if b.shapes.is_empty() {
        return None;
    }
    let v = vec_of(dir);
    let ax = if v[0] != 0 {
        0
    } else if v[1] != 0 {
        1
    } else {
        2
    };
    let sign = v[ax];
    let mut best: Option<(f64, &[f64; 6])> = None;
    for s in &b.shapes {
        let (lo, hi) = (s[ax], s[ax + 3]);
        let pl = if sign > 0 { hi } else { lo };
        if best.is_none_or(|(bp, _)| if sign > 0 { pl > bp } else { pl < bp }) {
            best = Some((pl, s));
        }
    }
    let (pl, s) = best?;
    let o: Vec<usize> = (0..3).filter(|&a| a != ax).collect();
    Some(Face {
        axis: ax,
        plane: pl,
        rect: [[s[o[0]], s[o[0] + 3]], [s[o[1]], s[o[1] + 3]]],
        others: [o[0], o[1]],
    })
}

/// place.js `outlineOf(b)`: what the crosshair hits on a block without a collision box.
pub fn outline_of(name: &str) -> Vec<[f64; 6]> {
    let n = S::bare(name);
    if matches!(
        n,
        "torch" | "soul_torch" | "redstone_torch" | "copper_torch"
    ) {
        return vec![[0.375, 0.0, 0.375, 0.625, 0.625, 0.625]];
    }
    if n.starts_with("redstone_wire")
        || n == "tripwire"
        || n.ends_with("_carpet")
        || n == "moss_carpet"
        || n.ends_with("_rail")
        || n == "rail"
        || n.ends_with("_pressure_plate")
        || n == "lily_pad"
        || n == "snow"
    {
        return vec![[0.0, 0.0, 0.0, 1.0, 0.0625, 1.0]];
    }
    vec![[0.25, 0.0, 0.25, 0.75, 0.5, 0.75]]
}

/// What `clickable` found: the face, the hit point, the look.
#[derive(Clone, Debug, PartialEq)]
pub struct Click {
    pub face: &'static str,
    pub hit: [f64; 3],
    pub look: [f64; 3],
}

/// place.js `clickable(world, T, s, {reach, faces})`: a face of cell T's own block the standing eye at station `s` sees first.
pub fn clickable(
    w: &mut dyn PWorld,
    t: [i32; 3],
    s: [i32; 3],
    reach: f64,
    faces: Option<&[&'static str]>,
) -> Option<Click> {
    let blk = w.block(t[0], t[1], t[2]);
    if is_air(&blk) || is_fluid(&blk) {
        return None;
    }
    let mut blk = blk?;
    if blk.shapes.is_empty() {
        blk.shapes = outline_of(&blk.name);
    }
    let eye = [
        f64::from(s[0]) + 0.5,
        f64::from(s[1]) + EYE,
        f64::from(s[2]) + 0.5,
    ];
    let tf = [f64::from(t[0]), f64::from(t[1]), f64::from(t[2])];
    for &f in faces.unwrap_or(&DIRS) {
        let Some(face) = face_of(&blk, f) else {
            continue;
        };
        let v = vec_of(f);
        let mut p = [0.0; 3];
        p[face.axis] = tf[face.axis] + face.plane - f64::from(v[face.axis]) * 1e-4;
        p[face.others[0]] = tf[face.others[0]] + (face.rect[0][0] + face.rect[0][1]) / 2.0;
        p[face.others[1]] = tf[face.others[1]] + (face.rect[1][0] + face.rect[1][1]) / 2.0;
        let look = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        if look[0] * f64::from(v[0]) + look[1] * f64::from(v[1]) + look[2] * f64::from(v[2]) >= 0.0
            || hypot(look) > reach
        {
            continue;
        }
        if let Some(hit) = ray_first(w, eye, p) {
            if !hit.unknown && hit.cell == t {
                return Some(Click {
                    face: f,
                    hit: p,
                    look,
                });
            }
        }
    }
    None
}
