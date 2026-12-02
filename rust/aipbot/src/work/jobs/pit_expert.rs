//! src/work/jobs/pit_expert.js, the pure half: the chunk as the station planner sees it (`buildModel`), the hop to the best column with a
//! floor (`hopStation`), the footing beside an isolated fragment (`footingStation`). The unit runner of the `expert` method is
//! `pit_unit::UnitRun::run_expert` (it walks and digs through the unit's own cell rule).

use super::pit::{bare, unbreakable, PitState, PitWorld, Plan, Region, C3};
use crate::experts::pit::model::{self as M, Grid, AIR, H, N, ND, ROCK, SOLID, WATER};
use crate::skills::world::K;
use aipcore::jsmath::hypot;

pub const MAX_FAILS_ROW: u32 = 6;
pub const UNIT_MS: f64 = 6.0 * 60000.0;
pub const LAST_CELLS: usize = 8;
pub const FOOT_MAX: i32 = 8;

/// A chosen station in model coordinates: column, depth, the count it digs, its score; `fy` = the feet level of a footing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub x: usize,
    pub z: usize,
    pub depth: usize,
    pub n: usize,
    pub score: f64,
    pub fy: Option<i32>,
}

/// pit_expert.js `buildModel(c, ox, oz, yb)`. `open(c)`: the unit's cell test (a plant of a plant-clearing pit is a cell to dig);
/// `own(c)`: a block that is the bots' way, not ore (the bot's temp view, the shared registry except `lake`) or an aerial tree block.
#[allow(clippy::too_many_arguments)]
pub fn build_model(
    w: &dyn PitWorld,
    plan: &Plan,
    st: &PitState,
    region: &Region,
    ox: i32,
    oz: i32,
    yb: i32,
    open: &dyn Fn(C3) -> bool,
    own: &dyn Fn(C3) -> bool,
) -> Grid {
    let meta = &region.meta;
    let mut m = M::grid();
    for (x, mx) in m.iter_mut().enumerate() {
        for (z, col) in mx.iter_mut().enumerate() {
            let (wx, wz) = (ox + x as i32, oz + z as i32);
            let inside = wx <= meta.r.x1 && wz <= meta.r.z1;
            let keep = if inside {
                plan.road.keep.get(&(wx, wz)).copied()
            } else {
                None
            };
            for (y, cell) in col.iter_mut().enumerate() {
                let wy = yb + y as i32;
                if !inside || wy < meta.bottom {
                    *cell = ROCK;
                    continue;
                }
                let c = [wx, wy, wz];
                match w.kind(wx, wy, wz) {
                    K::Air | K::Climb => {
                        if !open(c) {
                            *cell = SOLID;
                        }
                    }
                    K::Water | K::Liquid => *cell = WATER,
                    K::Solid | K::Partial => {
                        let name = w.name(wx, wy, wz);
                        let name = bare(name.as_deref().unwrap_or(""));
                        *cell = if wy > meta.top
                            || unbreakable(Some(name))
                            || keep.is_some_and(|k| wy <= k)
                            || st.accepted.contains(&c)
                            || own(c)
                        {
                            ROCK
                        } else {
                            SOLID
                        };
                    }
                    _ => *cell = ROCK,
                }
            }
        }
    }
    m
}

/// pit_expert.js `hopStation(m, bot, skip)`.
pub fn hop_station(m: &Grid, bot: [usize; 2], skip: &dyn Fn(usize, usize) -> bool) -> Option<Pick> {
    let tb = M::table(m, bot);
    let mut best: Option<Pick> = None;
    for x in 0..N {
        for z in 0..N {
            if !tb.ok[x][z] || skip(x, z) {
                continue;
            }
            for d in 0..ND {
                let n = tb.nd[x][z][d] + tb.nw[x][z][d];
                if n == 0 {
                    continue;
                }
                let score =
                    n as f64 - 0.15 * hypot([x as f64 - bot[0] as f64, z as f64 - bot[1] as f64]);
                if best.is_none_or(|b| score > b.score) {
                    best = Some(Pick {
                        x,
                        z,
                        depth: d + 1,
                        n,
                        score,
                        fy: None,
                    });
                }
            }
        }
    }
    best
}

/// pit_expert.js `footingStation(m, w, ox, oz, yb, skip)`.
pub fn footing_station(
    m: &Grid,
    w: &dyn PitWorld,
    ox: i32,
    oz: i32,
    yb: i32,
    skip: &dyn Fn(usize, usize) -> bool,
) -> Option<Pick> {
    let mut starts: Vec<[i32; 3]> = Vec::new();
    for x in 0..N as i32 {
        for z in 0..N as i32 {
            for y in -1..H as i32 {
                let (wx, wy, wz) = (ox + x, yb + y, oz + z);
                let fl = w.kind(wx, wy - 1, wz);
                if (fl == K::Solid || fl == K::Partial)
                    && w.kind(wx, wy, wz) == K::Air
                    && w.kind(wx, wy + 1, wz) == K::Air
                {
                    starts.push([x, z, y]);
                }
            }
        }
    }
    if starts.is_empty() {
        return None;
    }
    let mut best: Option<Pick> = None;
    for x in 0..N {
        for z in 0..N {
            if skip(x, z) {
                continue;
            }
            for fy in 0..=3usize {
                if m[x][z][fy] != AIR || m[x][z][fy + 1] != AIR {
                    continue;
                }
                let set = M::dig_set(m, x, z, fy as i32, H as i32);
                if set.is_empty() {
                    continue;
                }
                let mut d = i32::MAX;
                for s in &starts {
                    d = d.min(
                        (s[0] - x as i32).abs()
                            + (s[1] - z as i32).abs()
                            + 2 * (s[2] - fy as i32).abs(),
                    );
                }
                if d > FOOT_MAX {
                    continue;
                }
                let score = set.len() as f64 - 0.6 * f64::from(d);
                if best.is_none_or(|b| score > b.score) {
                    best = Some(Pick {
                        x,
                        z,
                        depth: H,
                        n: set.len(),
                        score,
                        fy: Some(fy as i32),
                    });
                }
            }
        }
    }
    best
}
