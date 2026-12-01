//! src/native/physics/shapes.js: boxes, Shapes.collide per axis with the game's 1e-7 tolerance, the axis order, and the cells BlockCollisions visits.

pub type Bx = [f64; 6];
pub const EPS: f64 = 1e-7;

#[inline]
pub fn mv(b: &Bx, dx: f64, dy: f64, dz: f64) -> Bx {
    [
        b[0] + dx,
        b[1] + dy,
        b[2] + dz,
        b[3] + dx,
        b[4] + dy,
        b[5] + dz,
    ]
}

pub fn expand_towards(b: &Bx, dx: f64, dy: f64, dz: f64) -> Bx {
    [
        if dx < 0.0 { b[0] + dx } else { b[0] },
        if dy < 0.0 { b[1] + dy } else { b[1] },
        if dz < 0.0 { b[2] + dz } else { b[2] },
        if dx > 0.0 { b[3] + dx } else { b[3] },
        if dy > 0.0 { b[4] + dy } else { b[4] },
        if dz > 0.0 { b[5] + dz } else { b[5] },
    ]
}

#[inline]
pub fn deflate(b: &Bx, d: f64) -> Bx {
    [b[0] + d, b[1] + d, b[2] + d, b[3] - d, b[4] - d, b[5] - d]
}

#[inline]
pub fn intersects(a: &Bx, b: &Bx) -> bool {
    a[0] < b[3] && a[3] > b[0] && a[1] < b[4] && a[4] > b[1] && a[2] < b[5] && a[5] > b[2]
}

/// Shapes.collide on one axis (0 x, 1 y, 2 z): the largest part of `d` the box can travel.
pub fn collide_axis(axis: usize, b: &Bx, shapes: &[Bx], mut d: f64) -> f64 {
    let (o1, o2) = ((axis + 1) % 3, (axis + 2) % 3);
    for s in shapes {
        if d.abs() < EPS {
            return 0.0;
        }
        if !(b[o1] + EPS < s[o1 + 3]
            && b[o1 + 3] - EPS >= s[o1]
            && b[o2] + EPS < s[o2 + 3]
            && b[o2 + 3] - EPS >= s[o2])
        {
            continue;
        }
        if d > 0.0 {
            if s[axis] > b[axis + 3] - EPS {
                let g = s[axis] - b[axis + 3];
                if g >= -EPS && g < d {
                    d = g;
                }
            }
        } else if s[axis + 3] <= b[axis] + EPS {
            let g = s[axis + 3] - b[axis];
            if g <= EPS && g > d {
                d = g;
            }
        }
    }
    d
}

/// Entity.collideWithShapes: Y, then (|x| < |z|: Z then X, else X then Z).
pub fn collide_with_shapes(v: [f64; 3], mut b: Bx, shapes: &[Bx]) -> [f64; 3] {
    if shapes.is_empty() {
        return v;
    }
    let [mut dx, mut dy, mut dz] = v;
    if dy != 0.0 {
        dy = collide_axis(1, &b, shapes, dy);
        if dy != 0.0 {
            b = mv(&b, 0.0, dy, 0.0);
        }
    }
    let z_first = dx.abs() < dz.abs();
    if z_first && dz != 0.0 {
        dz = collide_axis(2, &b, shapes, dz);
        if dz != 0.0 {
            b = mv(&b, 0.0, 0.0, dz);
        }
    }
    if dx != 0.0 {
        dx = collide_axis(0, &b, shapes, dx);
        if !z_first && dx != 0.0 {
            b = mv(&b, dx, 0.0, 0.0);
        }
    }
    if !z_first && dz != 0.0 {
        dz = collide_axis(2, &b, shapes, dz);
    }
    [dx, dy, dz]
}

/// The cells BlockCollisions visits on one axis: floor(min - 1e-7) - 1 ..= floor(max + 1e-7) + 1.
#[inline]
pub fn range(lo: f64, hi: f64) -> (i32, i32) {
    ((lo - EPS).floor() as i32 - 1, (hi + EPS).floor() as i32 + 1)
}

/// hasLargeCollisionShape: a box reaching out of its cell (fences, walls).
#[inline]
pub fn large(sh: &[Bx]) -> bool {
    sh.iter()
        .any(|s| s[0] < 0.0 || s[1] < 0.0 || s[2] < 0.0 || s[3] > 1.0 || s[4] > 1.0 || s[5] > 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn axis_order_and_tolerance() {
        let b = [0.2, 0.0, 0.2, 0.8, 1.8, 0.8];
        let blk = [[1.0, 0.0, 1.0, 2.0, 1.0, 2.0]];
        let r = collide_with_shapes([0.3, 0.0, 0.5], b, &blk);
        assert!((r[0] - 0.2).abs() < 1e-9 && r[2] == 0.5);
        let r = collide_with_shapes([0.5, 0.0, 0.3], b, &blk);
        assert!(r[0] == 0.5 && (r[2] - 0.2).abs() < 1e-9);
        let up = [0., 1., 0., 0.6, 2.8, 0.6];
        assert_eq!(collide_axis(0, &up, &[[1., 0., 0., 2., 1., 1.]], 0.5), 0.5);
        assert_eq!(collide_axis(1, &up, &[[0., 0., 0., 1., 1., 1.]], -0.5), 0.0);
    }
}
