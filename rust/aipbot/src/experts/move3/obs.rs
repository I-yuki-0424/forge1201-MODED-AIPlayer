//! src/experts/move3/obs.js: the observation (a line-for-line port of rl3/obs.py `observe`), a Float32Array of OBS_DIM: every number is
//! computed in f64 as JS does and stored as f32 (the typed array's rounding).

use super::rules::{self, State, View};
use super::spec::*;
use aipcore::jsmath::{clip, hypot, min};

/// obs.js `observe(v, s)`.
pub fn observe(v: &mut dyn View, s: &State) -> Vec<f32> {
    let mut out = vec![0f32; OBS_DIM];
    let [x, y, z] = s.pos;
    let bots: Vec<[i32; 3]> = v.bots().to_vec();
    let [px, py, pz] = PATCH;
    let vol = px * py * pz;
    for i in 0..px {
        for j in 0..py {
            for k in 0..pz {
                let gx = x - PR[0] + i as i32;
                let gy = y - PR[1] + j as i32;
                let gz = z - PR[2] + k as i32;
                let c = v.code(gx, gy, gz);
                let cell = (i * py + j) * pz + k;
                if rules::solid(c) {
                    out[cell] = 1.0;
                }
                if rules::diggable(v, c, gx, gy, gz) {
                    out[vol + cell] = 1.0;
                }
                if c == WATER {
                    out[2 * vol + cell] = 1.0;
                }
                if c == LAVA {
                    out[3 * vol + cell] = 1.0;
                }
                if c == OTHER
                    || bots
                        .iter()
                        .any(|b| b[0] == gx && b[2] == gz && (gy == b[1] || gy == b[1] + 1))
                {
                    out[4 * vol + cell] = 1.0;
                }
            }
        }
    }
    for i in 0..px {
        for k in 0..pz {
            let key = (x - PR[0] + i as i32, z - PR[2] + k as i32);
            let n = s.visits.get(&key).copied().unwrap_or(0.0);
            out[OBS_PATCH + i * pz + k] = (min(n, 4.0) / 4.0) as f32;
        }
    }
    let o = OBS_PATCH + OBS_VIS;
    let d = [
        f64::from(s.tgt[0] - x),
        f64::from(s.tgt[1] - y),
        f64::from(s.tgt[2] - z),
    ];
    let dh = hypot([d[0], d[2]]);
    let d3 = rules::dist3(s.pos, s.tgt);
    let floor = v.code(x, y - 1, z);
    let standable = rules::standable(v, x, y, z);
    let vec = [
        clip(d[0] / 32.0, -1.5, 1.5),
        clip(d[1] / 32.0, -1.5, 1.5),
        clip(d[2] / 32.0, -1.5, 1.5),
        clip(dh / 48.0, 0.0, 1.5),
        clip(d3 / 48.0, 0.0, 1.5),
        if dh > 1e-6 { d[0] / dh } else { 0.0 },
        if dh > 1e-6 { d[2] / dh } else { 0.0 },
        clip(s.pack / 32.0, 0.0, 2.0),
        s.hp.unwrap_or(MAX_HP) / MAX_HP,
        clip(s.since / 50.0, 0.0, 2.0),
        s.t / HORIZON,
        s.near / 3.0,
        s.near_y / 4.0,
        if v.in_box(x, y, z) { 1.0 } else { 0.0 },
        if floor == OWN { 1.0 } else { 0.0 },
        if floor == OTHER { 1.0 } else { 0.0 },
        if standable { 1.0 } else { 0.0 },
    ];
    for (i, val) in vec.iter().enumerate() {
        out[o + i] = *val as f32;
    }
    let last = clip(s.last as f64, 0.0, (NA - 1) as f64) as usize;
    out[o + vec.len() + last] = 1.0;
    let mut p = o + vec.len() + NA;
    for [dx, dz] in RAY_DIRS {
        let (mut run, mut alive) = (0i32, true);
        for k in 1..=RAY_LEN {
            alive = alive && rules::standable(v, x + k * dx, y, z + k * dz);
            if alive {
                run += 1;
            }
        }
        out[p] = (f64::from(run) / f64::from(RAY_LEN)) as f32;
        p += 1;
    }
    let mut near: Vec<(f64, f64, f64)> = bots
        .iter()
        .map(|b| {
            let (dx, dz) = (f64::from(b[0] - x), f64::from(b[2] - z));
            (dx, dz, hypot([dx, dz]))
        })
        .collect();
    near.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
    for i in 0..2 {
        let b = near.get(i);
        out[p] = b.map_or(0.0, |b| clip(b.0 / 8.0, -1.0, 1.0)) as f32;
        out[p + 1] = b.map_or(0.0, |b| clip(b.1 / 8.0, -1.0, 1.0)) as f32;
        p += 2;
    }
    debug_assert_eq!(p - o, NVEC);
    out
}
