//! src/experts/pit/model.js: the cell model of ONE chunk and the features of every possible station (a line-for-line port of rl3/pitsim.py;
//! tests/golden_pit.json is the contract). `m[x][z][y]`: N x N x H cells (AIR, SOLID, ROCK, WATER); y 0..BAND-1 the band to dig, y BAND..H-1
//! the open space above it. A station is a column (x, z) and a depth (1 or 2 layers). Features are computed in f64 and stored as f32 (the
//! Float32Arrays of the JS).

use aipcore::jsmath::{hypot, min};

pub const N: usize = 16;
pub const H: usize = 6;
pub const BAND: usize = 2;
pub const AIR: i8 = 0;
pub const SOLID: i8 = 1;
pub const ROCK: i8 = 2;
pub const WATER: i8 = 3;
pub const R2: f64 = 4.05 * 4.05;
pub const K: usize = 64;
pub const ND: usize = 2;
pub const NF: usize = 17;
pub const NG: usize = 8;
pub const MAX_STATIONS: f64 = 40.0;
pub const INF: f64 = 1e6;

/// The chunk: `m[x][z][y]`.
pub type Grid = Vec<Vec<[i8; H]>>;

/// An all-air chunk.
pub fn grid() -> Grid {
    vec![vec![[AIR; H]; N]; N]
}

/// `columns(m)`: the feet level of every column (the cell above its top block, 0 on the floor) and whether it can be stood on.
pub fn columns(m: &Grid) -> (Vec<[i8; N]>, Vec<[bool; N]>) {
    let mut f = vec![[0i8; N]; N];
    let mut ok = vec![[false; N]; N];
    for x in 0..N {
        for z in 0..N {
            let mut top: i32 = -1;
            for y in (0..H).rev() {
                if m[x][z][y] != AIR {
                    top = y as i32;
                    break;
                }
            }
            f[x][z] = (top + 1) as i8;
            ok[x][z] = top < 0 || m[x][z][top as usize] != WATER;
        }
    }
    (f, ok)
}

/// `reach(f, ok, bot)`: walking distance from column `bot` (step up 1, drop up to 3, standable columns), N*N (INF when unreachable).
pub fn reach(f: &[[i8; N]], ok: &[[bool; N]], bot: [usize; 2]) -> Vec<f64> {
    let mut d = vec![INF; N * N];
    if bot[0] < N && bot[1] < N {
        d[bot[0] * N + bot[1]] = 0.0;
    }
    for _ in 0..40 {
        let mut changed = false;
        let mut nd = d.clone();
        for x in 0..N {
            for z in 0..N {
                if !ok[x][z] {
                    continue;
                }
                for (dx, dz) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                    let px = x as i32 - dx;
                    let pz = z as i32 - dz;
                    if px < 0 || px >= N as i32 || pz < 0 || pz >= N as i32 {
                        continue;
                    }
                    let (px, pz) = (px as usize, pz as usize);
                    if !ok[px][pz] {
                        continue;
                    }
                    let df = i32::from(f[x][z]) - i32::from(f[px][pz]);
                    if (-3..=1).contains(&df) && d[px * N + pz] + 1.0 < nd[x * N + z] {
                        nd[x * N + z] = d[px * N + pz] + 1.0;
                        changed = true;
                    }
                }
            }
        }
        d = nd;
        if !changed {
            break;
        }
    }
    d
}

/// `digSet(m, x, z, fz, depth)`: the cells the arm digs from column (x, z) at feet level fz: [x, z, y] (solid or water, in reach, not deeper
/// than `depth` below the surface, never the block under the feet).
pub fn dig_set(m: &Grid, x: usize, z: usize, fz: i32, depth: i32) -> Vec<[usize; 3]> {
    let mut out = Vec::new();
    let (xi, zi) = (x as i32, z as i32);
    for cx in (xi - 4).max(0)..=(xi + 4).min(N as i32 - 1) {
        for cz in (zi - 4).max(0)..=(zi + 4).min(N as i32 - 1) {
            for y in (fz - depth).max(0)..H as i32 {
                let c = m[cx as usize][cz as usize][y as usize];
                if c != SOLID && c != WATER {
                    continue;
                }
                let dy = f64::from(y - fz) - 1.12;
                let ddx = f64::from(cx - xi);
                let ddz = f64::from(cz - zi);
                let d2 = ddx * ddx + ddz * ddz + dy * dy;
                if d2 > R2 || (cx == xi && cz == zi && y == fz - 1) {
                    continue;
                }
                out.push([cx as usize, cz as usize, y as usize]);
            }
        }
    }
    out
}

/// `bandLeft(m)`: solid and water cells left.
pub fn band_left(m: &Grid) -> usize {
    m.iter()
        .flat_map(|c| c.iter())
        .flat_map(|c| c.iter())
        .filter(|&&c| c == SOLID || c == WATER)
        .count()
}

/// `table(m, bot)`.
pub struct Table {
    pub f: Vec<[i8; N]>,
    pub ok: Vec<[bool; N]>,
    pub dist: Vec<f64>,
    /// nd[x][z][d], nw[x][z][d]
    pub nd: Vec<[[usize; ND]; N]>,
    pub nw: Vec<[[usize; ND]; N]>,
}

pub fn table(m: &Grid, bot: [usize; 2]) -> Table {
    let (f, ok) = columns(m);
    let dist = reach(&f, &ok, bot);
    let mut nd = vec![[[0usize; ND]; N]; N];
    let mut nw = vec![[[0usize; ND]; N]; N];
    for x in 0..N {
        for z in 0..N {
            for d in 1..=ND {
                let (mut a, mut b) = (0, 0);
                for [cx, cz, y] in dig_set(m, x, z, i32::from(f[x][z]), d as i32) {
                    if m[cx][cz][y] == SOLID {
                        a += 1;
                    } else {
                        b += 1;
                    }
                }
                nd[x][z][d - 1] = a;
                nw[x][z][d - 1] = b;
            }
        }
    }
    Table {
        f,
        ok,
        dist,
        nd,
        nw,
    }
}

/// The state `observe` reads: {m, bot, t, lastN}.
pub struct Input<'a> {
    pub m: &'a Grid,
    pub bot: [usize; 2],
    pub t: f64,
    pub last_n: f64,
}

/// A candidate station.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cand {
    pub x: usize,
    pub z: usize,
    pub depth: usize,
    pub n: usize,
}

/// `observe(s)`: the K best stations by dig count minus distance, as the network sees them.
pub struct Obs {
    pub feats: Vec<f32>,
    pub mask: [bool; K],
    pub idx: [i32; K],
    pub glob: [f32; NG],
    pub cand: Vec<Cand>,
}

/// None when the bot's column is outside the chunk (the JS throws there).
pub fn observe(s: &Input) -> Option<Obs> {
    let (m, bot) = (s.m, s.bot);
    if bot[0] >= N || bot[1] >= N || m.len() != N || m.iter().any(|c| c.len() != N) {
        return None;
    }
    let tb = table(m, bot);
    struct It {
        x: usize,
        z: usize,
        d: usize,
        n: usize,
        score: f64,
        flat: usize,
    }
    let mut items: Vec<It> = Vec::new();
    let (mut n_valid, mut max_nd, mut raw_max) = (0usize, 1usize, 0usize);
    for x in 0..N {
        for z in 0..N {
            for d in 0..ND {
                let n = tb.nd[x][z][d] + tb.nw[x][z][d];
                if n > max_nd {
                    max_nd = n;
                }
                if n > raw_max {
                    raw_max = n;
                }
                if n > 0 && tb.dist[x * N + z] < INF / 2.0 && tb.ok[x][z] {
                    n_valid += 1;
                    items.push(It {
                        x,
                        z,
                        d,
                        n,
                        score: n as f64 - 0.35 * tb.dist[x * N + z],
                        flat: (x * N + z) * ND + d,
                    });
                }
            }
        }
    }
    // lax.top_k: the larger score first, the smaller index on ties (`b.score - a.score || a.flat - b.flat`)
    items.sort_by(|a, b| {
        let c = b.score - a.score;
        if c != 0.0 && !c.is_nan() {
            return if c > 0.0 {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            };
        }
        a.flat.cmp(&b.flat)
    });
    let left = band_left(m);
    let fb = tb.f[bot[0]][bot[1]];
    let mut feats = vec![0f32; K * NF];
    let mut mask = [false; K];
    let mut idx = [0i32; K];
    let mut cand = Vec::new();
    for k in 0..K {
        let Some(it) = items.get(k) else {
            idx[k] = 0;
            continue;
        };
        mask[k] = true;
        idx[k] = it.flat as i32;
        cand.push(Cand {
            x: it.x,
            z: it.z,
            depth: it.d + 1,
            n: it.n,
        });
        let nw = tb.nw[it.x][it.z][it.d];
        let fk = tb.f[it.x][it.z];
        let o = k * NF;
        let prev = if it.d == 1 { tb.nd[it.x][it.z][0] } else { 0 };
        let mut m2 = m.clone();
        for [cx, cz, y] in dig_set(m, it.x, it.z, i32::from(fk), it.d as i32 + 1) {
            m2[cx][cz][y] = AIR;
        }
        let (f2, ok2) = columns(&m2);
        let d2 = reach(&f2, &ok2, [it.x, it.z]);
        let mut reach_after = 0usize;
        for (i, dv) in d2.iter().enumerate() {
            if *dv < INF / 2.0 && ok2[i / N][i % N] {
                reach_after += 1;
            }
        }
        let (xf, zf) = (it.x as f64, it.z as f64);
        let edge = min(min(min(xf, (N - 1) as f64 - xf), zf), (N - 1) as f64 - zf);
        let v = [
            it.n as f64 / 48.0,
            nw as f64 / 8.0,
            min(tb.dist[it.x * N + it.z], 40.0) / 40.0,
            f64::from(i32::from(fk) - i32::from(fb)) / 3.0,
            it.n as f64 / max_nd as f64,
            it.d as f64,
            edge / 8.0,
            left as f64 / 512.0,
            if it.x == bot[0] && it.z == bot[1] {
                1.0
            } else {
                0.0
            },
            f64::from(fk) / 6.0,
            (xf - 7.5) / 8.0,
            (zf - 7.5) / 8.0,
            if it.d == 1 {
                (it.n as f64 - prev as f64) / 24.0
            } else {
                0.0
            },
            1.0,
            reach_after as f64 / 256.0,
            if reach_after < 12 { 1.0 } else { 0.0 },
            band_left(&m2) as f64 / 512.0,
        ];
        for (i, val) in v.iter().enumerate() {
            feats[o + i] = *val as f32;
        }
    }
    let glob = [
        left as f64 / 512.0,
        s.t / MAX_STATIONS,
        n_valid as f64 / 512.0,
        f64::from(fb) / 6.0,
        (bot[0] as f64 - 7.5) / 8.0,
        (bot[1] as f64 - 7.5) / 8.0,
        s.last_n / 48.0,
        raw_max as f64 / 48.0,
    ]
    .map(|v| v as f32);
    Some(Obs {
        feats,
        mask,
        idx,
        glob,
        cand,
    })
}

/// `Math.hypot(x - bot[0], z - bot[1])` (pit_expert.js `hopStation`'s soft distance; kept here with the model's geometry).
pub fn col_dist(x: usize, z: usize, bot: [usize; 2]) -> f64 {
    hypot([x as f64 - bot[0] as f64, z as f64 - bot[1] as f64])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// test_pit_expert_pure.js "digSet: the sphere of reach, never the block under the feet, nothing deeper than the depth"
    #[test]
    fn dig_set_sphere() {
        let mut m = grid();
        for col in m.iter_mut() {
            for c in col.iter_mut() {
                c[0] = SOLID;
                c[1] = SOLID;
            }
        }
        let f = 2;
        let one = dig_set(&m, 8, 8, f, 1);
        let two = dig_set(&m, 8, 8, f, 2);
        assert!(one.iter().all(|c| c[2] >= 1) && two.iter().any(|c| c[2] == 0));
        assert!(two.len() > one.len());
        assert!(!one.iter().any(|c| c[0] == 8 && c[1] == 8 && c[2] == 1));
        for c in &one {
            let (dx, dz, dy) = (
                c[0] as f64 - 8.0,
                c[1] as f64 - 8.0,
                c[2] as f64 - f64::from(f) - 1.12,
            );
            assert!(dx * dx + dz * dz + dy * dy <= R2 + 1e-9);
        }
    }

    /// test_pit_expert_pure.js "reach: step up 1, drop up to 3, water and walls stop the walk"
    #[test]
    fn reach_steps_and_water() {
        let mut m = grid();
        for col in m.iter_mut() {
            for c in col.iter_mut() {
                c[0] = SOLID;
            }
        }
        m[5][0][1] = SOLID;
        m[5][0][2] = SOLID;
        for c in m[6].iter_mut() {
            c[0] = WATER;
        }
        let (f, ok) = columns(&m);
        let d = reach(&f, &ok, [0, 0]);
        assert_eq!(d[3 * N], 3.0);
        assert!(
            d[5 * N] >= INF / 2.0,
            "a wall of height two cannot be climbed"
        );
        assert!(d[5 * N + 1] < 100.0);
        assert!(d[7 * N + 3] >= INF / 2.0, "water is not walked");
    }
}
