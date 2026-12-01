//! src/experts/move3/rules.js: what each action does to a cell world and when it is allowed (a line-for-line port of rl3/sim.py, the
//! simulator the policy was trained on), over a [`View`]. tests/golden_move3.json is the contract (tests/move3_l3.rs).

use super::spec::*;
use aipcore::jsmath::hypot;

/// The world as the policy knows it (view.js `makeView`, or a test's window).
pub trait View {
    /// the cell code (spec.rs)
    fn code(&mut self, x: i32, y: i32, z: i32) -> u8;
    /// natural blocks may be dug here (the pit's box)
    fn in_box(&self, x: i32, y: i32, z: i32) -> bool;
    /// other bots' feet cells
    fn bots(&self) -> &[[i32; 3]];
}

pub fn passable(c: u8) -> bool {
    c == AIR
}
pub fn solid(c: u8) -> bool {
    c == SOLID || c == OWN || c == OTHER || c == ROCK
}
pub fn standable(v: &mut dyn View, x: i32, y: i32, z: i32) -> bool {
    passable(v.code(x, y, z)) && passable(v.code(x, y + 1, z)) && solid(v.code(x, y - 1, z))
}
pub fn diggable(v: &dyn View, c: u8, x: i32, y: i32, z: i32) -> bool {
    c == OWN || (c == SOLID && v.in_box(x, y, z))
}
pub fn bot_at(bots: &[[i32; 3]], x: i32, y: i32, z: i32) -> bool {
    bots.iter()
        .any(|b| b[0] == x && b[2] == z && (b[1] == y || b[1] + 1 == y || b[1] == y + 1))
}
/// `Math.sqrt((p.x - t.x) ** 2 + (p.z - t.z) ** 2 + (0.7 * (p.y - t.y)) ** 2)` (`** 2` is fdlibm's `x * x`)
pub fn dist3(p: [i32; 3], t: [i32; 3]) -> f64 {
    let dx = f64::from(p[0] - t[0]);
    let dz = f64::from(p[2] - t[2]);
    let dy = 0.7 * f64::from(p[1] - t[1]);
    (dx * dx + dz * dz + dy * dy).sqrt()
}

/// rules.js `fall`: the landing feet level, death, damage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fall {
    pub y: i32,
    pub dead: bool,
    pub dmg: i32,
}

/// Fall from feet cell (x, y, z); `air_at` is a level treated as air (a block just broken); `min_y` the world's floor.
pub fn fall(v: &mut dyn View, x: i32, y: i32, z: i32, air_at: Option<i32>, min_y: i32) -> Fall {
    let (mut land, mut hit) = (None, AIR);
    let mut yy = y - 1;
    while yy >= min_y {
        let c = if Some(yy) == air_at {
            AIR
        } else {
            v.code(x, yy, z)
        };
        if c != AIR && c != WATER {
            land = Some(yy + 1);
            hit = c;
            break;
        }
        yy -= 1;
    }
    let Some(land) = land else {
        return Fall {
            y,
            dead: true,
            dmg: 0,
        };
    };
    if hit == LAVA {
        return Fall {
            y,
            dead: true,
            dmg: 0,
        };
    }
    let wet = (if Some(land) == air_at {
        AIR
    } else {
        v.code(x, land, z)
    }) == WATER;
    let dist = y - land;
    Fall {
        y: land,
        dead: false,
        dmg: if wet { 0 } else { (dist - 3).max(0) },
    }
}

/// What an action does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Move,
    Place,
    Dig,
    Pillar,
    Descend,
    Wait,
}

/// One row of `results`: {valid, pos, cell?, kind}.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Res {
    pub valid: bool,
    pub pos: [i32; 3],
    pub cell: Option<[i32; 3]>,
    pub kind: Kind,
}

/// The state the rules read (walk.js `st`).
#[derive(Clone, Debug)]
pub struct State {
    pub pos: [i32; 3],
    pub tgt: [i32; 3],
    pub near: f64,
    pub near_y: f64,
    pub pack: f64,
    /// None: the JS `undefined` (MAX_HP)
    pub hp: Option<f64>,
    pub t: f64,
    pub since: f64,
    pub last: i64,
    /// 'x,z' -> count
    pub visits: std::collections::HashMap<(i32, i32), f64>,
}

impl State {
    fn hp(&self) -> f64 {
        self.hp.unwrap_or(MAX_HP)
    }
}

/// rules.js `results`: the result of every action (NA rows). `min_y`: the world's floor (default -64).
pub fn results(v: &mut dyn View, s: &State, min_y: i32) -> [Res; NA] {
    let [x, y, z] = s.pos;
    let bots: Vec<[i32; 3]> = v.bots().to_vec();
    let here = standable(v, x, y, z);
    let p = [x, y, z];
    let blank = Res {
        valid: false,
        pos: p,
        cell: None,
        kind: Kind::Wait,
    };
    let mut out = [blank; NA];
    for d in 0..4 {
        let [dx, dz] = DIRS[d];
        let (nx, nz) = (x + dx, z + dz);
        let up = standable(v, nx, y + 1, nz) && passable(v.code(x, y + 2, z));
        let leave = passable(v.code(nx, y, nz)) && passable(v.code(nx, y + 1, nz));
        let (mut land, mut run) = (None, true);
        let mut k = 0;
        while k < 4 && land.is_none() {
            run = run && passable(v.code(nx, y - k, nz));
            if leave && run && standable(v, nx, y - k, nz) {
                land = Some(y - k);
            }
            k += 1;
        }
        let ny = if up { Some(y + 1) } else { land };
        let ok = here
            && (up || land.is_some())
            && ny.is_some_and(|ny| !bot_at(&bots, nx, ny, nz) && v.code(nx, ny, nz) == AIR);
        out[WALK + d] = Res {
            valid: ok,
            pos: [nx, if ok { ny.unwrap_or(y) } else { y }, nz],
            cell: None,
            kind: Kind::Move,
        };
    }
    for d in 0..4 {
        let [dx, dz] = DIRS[d];
        let (fx, fz) = (x + dx, z + dz);
        let c = v.code(fx, y - 1, fz);
        out[BRIDGE + d] = Res {
            valid: here
                && (c == AIR || c == WATER)
                && passable(v.code(fx, y, fz))
                && passable(v.code(fx, y + 1, fz))
                && s.pack >= 1.0
                && !bot_at(&bots, fx, y, fz),
            pos: [fx, y, fz],
            cell: Some([fx, y - 1, fz]),
            kind: Kind::Place,
        };
    }
    for d in 0..4 {
        let [dx, dz] = DIRS[d];
        let (nx, nz) = (x + dx, z + dz);
        let c0 = v.code(nx, y, nz);
        let c1 = v.code(nx, y + 1, nz);
        let d0 = diggable(v, c0, nx, y, nz);
        let d1 = diggable(v, c1, nx, y + 1, nz);
        out[DIG + d] = Res {
            valid: here && (d0 || d1) && s.pack < PACK_CAP,
            pos: p,
            cell: Some([nx, if d0 { y } else { y + 1 }, nz]),
            kind: Kind::Dig,
        };
    }
    out[PILLAR] = Res {
        valid: here && passable(v.code(x, y + 2, z)) && s.pack >= 1.0,
        pos: [x, y + 1, z],
        cell: None,
        kind: Kind::Pillar,
    };
    let under = v.code(x, y - 1, z);
    out[DESCEND] = Res {
        valid: here
            && passable(v.code(x, y - 2, z))
            && passable(v.code(x, y - 3, z))
            && s.pack >= 0.0
            && under != ROCK
            && under != OTHER,
        pos: [x, y - 1, z],
        cell: None,
        kind: Kind::Descend,
    };
    let c2 = v.code(x, y + 2, z);
    out[DIGUP] = Res {
        valid: here && diggable(v, c2, x, y + 2, z) && s.pack < PACK_CAP,
        pos: p,
        cell: Some([x, y + 2, z]),
        kind: Kind::Dig,
    };
    let f = fall(v, x, y, z, Some(y - 1), min_y);
    out[DIGDOWN] = Res {
        valid: here
            && diggable(v, under, x, y - 1, z)
            && s.pack < PACK_CAP
            && !f.dead
            && s.hp() - f64::from(f.dmg) >= 5.0,
        pos: [x, f.y, z],
        cell: Some([x, y - 1, z]),
        kind: Kind::Dig,
    };
    let (mut best, mut bx, mut bz, mut any) = (-1.0f64, 0, 0, false);
    for [dx, dz] in DIRS {
        let c = v.code(x + dx, y - 1, z + dz);
        let d = hypot([f64::from(x + dx - s.tgt[0]), f64::from(z + dz - s.tgt[2])]);
        if c == OWN {
            any = true;
            if d > best {
                best = d;
                bx = x + dx;
                bz = z + dz;
            }
        }
    }
    out[UNLAY] = Res {
        valid: here && any && s.pack < PACK_CAP,
        pos: p,
        cell: Some([bx, y - 1, bz]),
        kind: Kind::Dig,
    };
    out[WAIT] = Res {
        valid: true,
        pos: p,
        cell: None,
        kind: Kind::Wait,
    };
    let (mut near, mut nb) = (99.0f64, None);
    for b in &bots {
        let d = hypot([f64::from(b[0] - x), f64::from(b[2] - z)]);
        if d < near {
            near = d;
            nb = Some(*b);
        }
    }
    let (mut sbest, mut sp, mut sok) = (-1.0f64, p, false);
    if let Some(nb) = nb {
        for d in 0..4 {
            let r = out[WALK + d];
            let dd = hypot([f64::from(r.pos[0] - nb[0]), f64::from(r.pos[2] - nb[2])]);
            if r.valid && dd > sbest && dd > near {
                sbest = dd;
                sp = r.pos;
                sok = true;
            }
        }
    }
    out[SIDESTEP] = Res {
        valid: sok && near < 3.0,
        pos: sp,
        cell: None,
        kind: Kind::Move,
    };
    out
}

pub fn mask(v: &mut dyn View, s: &State, min_y: i32) -> [bool; NA] {
    results(v, s, min_y).map(|r| r.valid)
}

/// `Math.hypot(p.x - t.x, p.z - t.z) <= near && Math.abs(p.y - t.y) <= nearY`
pub fn arrived(p: [i32; 3], t: [i32; 3], near: f64, near_y: f64) -> bool {
    hypot([f64::from(p[0] - t[0]), f64::from(p[2] - t[2])]) <= near
        && f64::from((p[1] - t[1]).abs()) <= near_y
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fn0<F: FnMut(i32, i32, i32) -> u8>(F, Vec<[i32; 3]>);
    impl<F: FnMut(i32, i32, i32) -> u8> View for Fn0<F> {
        fn code(&mut self, x: i32, y: i32, z: i32) -> u8 {
            (self.0)(x, y, z)
        }
        fn in_box(&self, _: i32, _: i32, _: i32) -> bool {
            false
        }
        fn bots(&self) -> &[[i32; 3]] {
            &self.1
        }
    }

    /// test_move3_pure.js "rules: fall damage, arrival and distance helpers"
    #[test]
    fn fall_arrival_distance() {
        let mut v = Fn0(|_, y, _| if y < 0 { SOLID } else { AIR }, vec![]);
        assert_eq!(
            fall(&mut v, 0, 10, 0, None, -64),
            Fall {
                y: 0,
                dead: false,
                dmg: 7
            }
        );
        let mut a = Fn0(|_, _, _| AIR, vec![]);
        assert!(fall(&mut a, 0, 10, 0, None, -64).dead, "an abyss");
        assert!(arrived([1, 5, 1], [2, 6, 2], 2.0, 1.0));
        assert!(!arrived([1, 5, 1], [2, 8, 2], 2.0, 1.0));
    }
}
