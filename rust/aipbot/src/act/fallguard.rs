//! The fall guard: src/build/fallguard.js, which wraps the physics step of every work bot (installed at spawn by src/work/service/bots.js). A body
//! on support never moves sideways onto a column where it would fall more than `max_fall` or land on something that hurts; planned drops open
//! their columns (`allow`). Ported line by line: the same column order, the same tolerances, the same "an unloaded cell holds".

use crate::data::Registry;
use aipcore::world::World;

const HALF: f64 = 0.3;
/// BlockTags.CLIMBABLE of 1.21.1 (src/native/physics/blocks.js CLIMBABLE).
const CLIMBABLE: [&str; 9] = [
    "ladder",
    "vine",
    "scaffolding",
    "weeping_vines",
    "weeping_vines_plant",
    "twisting_vines",
    "twisting_vines_plant",
    "cave_vines",
    "cave_vines_plant",
];
/// fallguard.js HURTS.
pub const HURTS: [&str; 11] = [
    "lava",
    "magma_block",
    "fire",
    "soul_fire",
    "campfire",
    "soul_campfire",
    "cactus",
    "sweet_berry_bush",
    "wither_rose",
    "pointed_dripstone",
    "powder_snow",
];

/// The cell columns a body's box at (x, z) covers (x outer, z inner).
pub fn columns(x: f64, z: f64) -> Vec<(i32, i32)> {
    let x0 = (x - HALF + 1e-4).floor() as i32;
    let x1 = (x + HALF - 1e-4).floor() as i32;
    let z0 = (z - HALF + 1e-4).floor() as i32;
    let z1 = (z + HALF - 1e-4).floor() as i32;
    let mut out = Vec::with_capacity(4);
    for cx in x0..=x1 {
        for cz in z0..=z1 {
            out.push((cx, cz));
        }
    }
    out
}

/// Is a body with its feet at (x, y, z) held within `depth` by any column its box covers?
pub fn held<W: World + ?Sized>(
    reg: &Registry,
    world: &mut W,
    x: f64,
    y: f64,
    z: f64,
    depth: f64,
) -> bool {
    columns(x, z)
        .into_iter()
        .any(|(cx, cz)| held_in(reg, world, cx, cz, y, depth, x, z))
}

/// Does column (cx, cz) hold a body with its feet at (x, y, z) within `depth`? Only shapes under the body's box count.
#[allow(clippy::too_many_arguments)]
pub fn held_in<W: World + ?Sized>(
    reg: &Registry,
    world: &mut W,
    cx: i32,
    cz: i32,
    y: f64,
    depth: f64,
    x: f64,
    z: f64,
) -> bool {
    let (cxf, czf) = (cx as f64, cz as f64);
    let (fx0, fx1, fz0, fz1) = (
        x - HALF - cxf,
        x + HALF - cxf,
        z - HALF - czf,
        z + HALF - czf,
    );
    let under = |sh: &[f64; 6]| {
        sh[0] < fx1 - 1e-4 && sh[3] > fx0 + 1e-4 && sh[2] < fz1 - 1e-4 && sh[5] > fz0 + 1e-4
    };
    let top = (y + 1e-3).floor();
    let bottom = y.floor() - depth - 1.0;
    let mut cy = top;
    while cy >= bottom {
        let s = match world.state(cx, cy as i32, cz) {
            Some(s) => s,
            None => return true,
        };
        let name = reg.state_name(s);
        if name == "water" || name == "bubble_column" {
            return y - (cy + 1.0) <= depth + 1.0;
        }
        if CLIMBABLE.contains(&name) {
            return true;
        }
        if HURTS.contains(&name) {
            return false;
        }
        let mut t_max: Option<f64> = None;
        for sh in reg.shapes(s).unwrap_or(&[]).iter().filter(|s| under(s)) {
            t_max = Some(match t_max {
                Some(m) => aipcore::jsmath::max(m, sh[4]),
                None => sh[4],
            });
        }
        let Some(m) = t_max else {
            cy -= 1.0;
            continue;
        };
        let t = cy + m;
        if t > y + 0.01 {
            cy -= 1.0;
            continue;
        }
        return y - t <= depth;
    }
    false
}

/// One record of stops (fallguard.js `note`, without the block names under the body: those are for the logs only).
#[derive(Clone, Debug, PartialEq)]
pub struct Episode {
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub n: u32,
}

/// The guard of one bot (fallguard.js `install`'s object).
#[derive(Clone, Debug)]
pub struct FallGuard {
    /// `g.on`
    pub on: bool,
    /// `g.allow`: the columns a planned drop may fall into and how far ((x, z) -> depth); `None` = no drop open.
    pub allow: Option<Vec<((i32, i32), f64)>>,
    pub max_fall: f64,
    pub stops: u64,
    pub episodes: Vec<Episode>,
}

impl Default for FallGuard {
    fn default() -> Self {
        FallGuard {
            on: true,
            allow: None,
            max_fall: 3.0,
            stops: 0,
            episodes: Vec::new(),
        }
    }
}

/// The body before and after the physics step, as the guard sees and edits them.
pub struct Move<'a> {
    pub from: [f64; 3],
    pub pos: &'a mut [f64; 3],
    pub vel: &'a mut [f64; 3],
    /// after the step
    pub in_water: bool,
    pub in_lava: bool,
    pub elytra_flying: bool,
    /// `bot.game.gameMode` is creative or spectator
    pub flying_mode: bool,
}

impl FallGuard {
    /// The guard's part of one physics tick (the wrapper around simulatePlayer): returns true when it held the body back.
    pub fn check<W: World + ?Sized>(&mut self, reg: &Registry, world: &mut W, m: Move) -> bool {
        if !self.on || m.in_water || m.in_lava || m.elytra_flying || m.flying_mode {
            return false;
        }
        let [x0, y0, z0] = m.from;
        let (x, z) = (m.pos[0], m.pos[2]);
        if x == x0 && z == z0 {
            return false;
        }
        let y = m.pos[1];
        if held(reg, world, x, y, z, self.max_fall) {
            return false;
        }
        if !held(reg, world, x0, y0, z0, self.max_fall) {
            return false;
        }
        if let Some(allow) = &self.allow {
            for (cx, cz) in columns(x, z) {
                // a Map: the last entry of a key wins (`allowing` merges with max before it sets the map)
                if let Some(&(_, d)) = allow.iter().rev().find(|e| e.0 == (cx, cz)) {
                    if held_in(reg, world, cx, cz, y, d, x, z) {
                        return false;
                    }
                }
            }
        }
        if held(reg, world, x, y, z0, self.max_fall) {
            m.pos[2] = z0;
            m.vel[2] = 0.0;
        } else if held(reg, world, x0, y, z, self.max_fall) {
            m.pos[0] = x0;
            m.vel[0] = 0.0;
        } else {
            m.pos[0] = x0;
            m.pos[2] = z0;
            m.vel[0] = 0.0;
            m.vel[2] = 0.0;
        }
        self.stops += 1;
        self.episodes.push(Episode {
            from: [x0, y0, z0],
            to: [x, y, z],
            n: 1,
        });
        if self.episodes.len() > 16 {
            self.episodes.remove(0);
        }
        true
    }

    /// `allowing(bot, cols, fn)`'s opening: the columns `cols` ((x, z, depth)) merged into the open set (max per column); returns the previous
    /// set for [`FallGuard::close`].
    pub fn open(&mut self, cols: &[(i32, i32, Option<f64>)]) -> Option<Vec<((i32, i32), f64)>> {
        let prev = self.allow.clone();
        let mut m = prev.clone().unwrap_or_default();
        for &(x, z, d) in cols {
            let want = d.unwrap_or(self.max_fall);
            match m.iter_mut().find(|e| e.0 == (x, z)) {
                Some(e) => e.1 = aipcore::jsmath::max(e.1, want),
                None => m.push(((x, z), aipcore::jsmath::max(0.0, want))),
            }
        }
        self.allow = Some(m);
        prev
    }
    /// The end of `allowing`: the previous set back.
    pub fn close(&mut self, prev: Option<Vec<((i32, i32), f64)>>) {
        self.allow = prev;
    }
}
