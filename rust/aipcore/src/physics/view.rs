//! src/native/physics/blocks.js View: the cells of one tick (read once through a [`Cached`] world) and the facts of their states from the table. The facts
//! are computed in JS by `describe` (contributor in src/native/physics/core.js) and packed into the PH_* bits and the two number columns:
//!   N_PHYS0  friction | speed factor << 10 | jump factor << 20   (thousandths; n / 1000 is the same double as the JS literal)
//!   N_PHYS1  kind | fluid amount << 4 | bubble drag << 8 | trapdoor open << 9 | facing << 10 | scaffolding bottom << 13 | scaffolding distance != 0 << 14

use super::mth::f;
use super::shapes::Bx;
use crate::flags::*;
use crate::table::Table;
use crate::world::{Cached, World};

pub const K_SLIME: u32 = 1;
pub const K_HONEY: u32 = 2;
pub const K_COBWEB: u32 = 3;
pub const K_BERRY: u32 = 4;
pub const K_POWDER: u32 = 5;
pub const K_SCAFFOLD: u32 = 6;
pub const K_BUBBLE: u32 = 7;
pub const K_BED: u32 = 8;
pub const K_LADDER: u32 = 9;
pub const K_TRAPDOOR: u32 = 10;

const FULL: [Bx; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
const SCAFFOLD_BOTTOM: [Bx; 1] = [[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]];
const POWDER_FALLING: [Bx; 1] = [[0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0]];
const ABOVE_EPS: f64 = 1e-5f32 as f64;

#[derive(Clone, Copy)]
pub struct Fluid {
    pub lava: bool,
    pub amount: f64,
    pub falling: bool,
}

/// Who asks for collision boxes (EntityCollisionContext).
#[derive(Clone, Copy)]
pub struct Who {
    pub y: f64,
    pub descending: bool,
    pub fall_distance: f64,
    pub walks_on_powder_snow: bool,
}

/// The facts of one state, unpacked.
#[derive(Clone, Copy)]
pub struct Facts {
    pub s: u32,
    pub flags: u64,
    pub kind: u32,
    p1: u64,
    p0: u64,
}

impl Facts {
    #[inline]
    pub fn has(&self, b: u64) -> bool {
        self.flags & b != 0
    }
    fn milli(&self, shift: u32, def: f64) -> f64 {
        if self.p0 == 0 {
            return def;
        }
        ((self.p0 >> shift) & 1023) as f64 / 1000.0
    }
    pub fn friction(&self) -> f64 {
        self.milli(0, 0.6)
    }
    pub fn speed(&self) -> f64 {
        self.milli(10, 1.0)
    }
    pub fn jump(&self) -> f64 {
        self.milli(20, 1.0)
    }
    pub fn fluid(&self) -> Option<Fluid> {
        self.has(PH_FLUID).then(|| Fluid {
            lava: self.has(PH_LAVA),
            amount: ((self.p1 >> 4) & 15) as f64,
            falling: self.has(PH_FALLING),
        })
    }
    pub fn drag(&self) -> bool {
        self.p1 >> 8 & 1 != 0
    }
    pub fn open(&self) -> bool {
        self.p1 >> 9 & 1 != 0
    }
    pub fn facing(&self) -> u64 {
        self.p1 >> 10 & 7
    }
    fn scaffold_bottom(&self) -> bool {
        self.p1 >> 13 & 1 != 0
    }
    fn scaffold_distance(&self) -> bool {
        self.p1 >> 14 & 1 != 0
    }
}

/// Cells of a tick: a direct-mapped window of 8 x 8 x 8 cells around the body (no hashing for the cells a tick reads again and again), the rest
/// through [`Cached`]. Window entries: 0 not read yet, 1 not loaded, state id + 2.
pub struct View<'t, W: World> {
    w: Cached<W>,
    t: &'t Table,
    o: (i32, i32, i32),
    win: [u32; 512],
}

impl<'t, W: World> View<'t, W> {
    /// A view centred on the cell (x, y, z).
    pub fn new(world: W, t: &'t Table, (x, y, z): (i32, i32, i32)) -> Self {
        View {
            w: Cached::new(world),
            t,
            o: (x.wrapping_sub(4), y.wrapping_sub(4), z.wrapping_sub(4)),
            win: [0; 512],
        }
    }

    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let (dx, dy, dz) = (
            x.wrapping_sub(self.o.0) as u32,
            y.wrapping_sub(self.o.1) as u32,
            z.wrapping_sub(self.o.2) as u32,
        );
        if dx >= 8 || dy >= 8 || dz >= 8 {
            return self.w.state(x, y, z);
        }
        let i = (dx * 64 + dy * 8 + dz) as usize;
        match self.win[i] {
            0 => {
                let s = self.w.inner.state(x, y, z);
                self.win[i] = s.map_or(1, |s| s + 2);
                s
            }
            1 => None,
            v => Some(v - 2),
        }
    }

    /// The facts of the cell, or None when its chunk is not loaded.
    #[inline]
    pub fn at(&mut self, x: i32, y: i32, z: i32) -> Option<Facts> {
        let s = self.state(x, y, z)?;
        let n = |c| {
            let v = self.t.num(s, c);
            if v.is_finite() && v > 0.0 {
                v as u64
            } else {
                0
            }
        };
        let p1 = n(N_PHYS1);
        Some(Facts {
            s,
            flags: self.t.flags(s),
            kind: (p1 & 15) as u32,
            p1,
            p0: n(N_PHYS0),
        })
    }

    #[inline]
    pub fn fluid(&mut self, x: i32, y: i32, z: i32) -> Option<Fluid> {
        self.at(x, y, z).and_then(|d| d.fluid())
    }

    /// Collision boxes of a cell as `who` sees them (cell coordinates); None for an unloaded cell.
    pub fn shapes(&mut self, x: i32, y: i32, z: i32, who: &Who) -> Option<&'t [Bx]> {
        let d = self.at(x, y, z)?;
        let t: &'t Table = self.t;
        let yf = y as f64;
        Some(match d.kind {
            K_SCAFFOLD => {
                if who.y > yf + 1.0 - ABOVE_EPS && !who.descending {
                    t.shapes(d.s)
                } else if d.scaffold_distance() && d.scaffold_bottom() && who.y > yf - ABOVE_EPS {
                    &SCAFFOLD_BOTTOM
                } else {
                    &[]
                }
            }
            K_POWDER => {
                if who.fall_distance > 2.5 {
                    &POWDER_FALLING
                } else if who.walks_on_powder_snow
                    && who.y > yf + 1.0 - ABOVE_EPS
                    && !who.descending
                {
                    &FULL
                } else {
                    &[]
                }
            }
            _ => t.shapes(d.s),
        })
    }
}

/// f(amount / 9): a fluid's own height.
#[inline]
pub fn own_height(fl: Option<Fluid>) -> f64 {
    fl.map_or(0.0, |fl| f(fl.amount / 9.0))
}
