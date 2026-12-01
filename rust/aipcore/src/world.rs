//! Cell reads. Every module reads the world as state ids through [`World`] and looks the id up in the [`Table`](crate::table::Table).
//! On wasm the reads go to the bot's chunk store in JS (`abi::HostWorld`, one import call per cell, cached per search by [`Cached`]);
//! a world mirror kept in Rust can replace it later behind the same trait. Tests use [`Grid`].

use crate::fx::{cell, FxMap};

/// A world as state ids: `None` when the cell's chunk is not loaded.
pub trait World {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32>;
}

/// The extra facts a module asks the caller for, by kind (a module numbers its own kinds). The JS side answers from closures
/// (the build job's ledger, claims, other bots); the answer is a number (booleans 0/1, costs, Infinity for "never").
pub trait Rules {
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> f64;
}

/// No rules (every answer 0).
pub struct NoRules;
impl Rules for NoRules {
    fn rule(&mut self, _: u32, _: i32, _: i32, _: i32) -> f64 {
        0.0
    }
}

/// What a sliced search holds in place of its world and its rules between two slices (`park` / `resume`): a parked search keeps
/// neither, so it is `Send` and outlives the borrow its world came from; the caller hands it the world as it is at the next slice.
/// It implements neither trait: a parked search cannot run.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gone;

/// A world read once per cell for the life of one search (the world does not change under a synchronous search).
pub struct Cached<W> {
    pub inner: W,
    map: FxMap<u64, Option<u32>>,
}

impl<W> Cached<W> {
    /// The cells read so far over another world (a sliced search's next slice): what was read stays as it was read.
    pub fn swap<W2>(self, inner: W2) -> (Cached<W2>, W) {
        (
            Cached {
                inner,
                map: self.map,
            },
            self.inner,
        )
    }
}

impl<W: World> Cached<W> {
    pub fn new(inner: W) -> Self {
        Cached {
            inner,
            map: FxMap::default(),
        }
    }
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

impl<W: World> World for Cached<W> {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let k = cell(x, y, z);
        if let Some(&v) = self.map.get(&k) {
            return v;
        }
        let v = self.inner.state(x, y, z);
        self.map.insert(k, v);
        v
    }
}

/// A world from a map (tests): cells not in it hold `fill`, cells outside `loaded` (when set) are not loaded.
#[derive(Default, Clone)]
pub struct Grid {
    pub cells: FxMap<u64, u32>,
    pub fill: u32,
    pub loaded: Option<(i32, i32, i32, i32, i32, i32)>,
}

impl Grid {
    pub fn set(&mut self, x: i32, y: i32, z: i32, s: u32) {
        self.cells.insert(cell(x, y, z), s);
    }
}

impl World for Grid {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if let Some((x0, y0, z0, x1, y1, z1)) = self.loaded {
            if x < x0 || x > x1 || y < y0 || y > y1 || z < z0 || z > z1 {
                return None;
            }
        }
        Some(self.cells.get(&cell(x, y, z)).copied().unwrap_or(self.fill))
    }
}

impl<W: World + ?Sized> World for &mut W {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        (**self).state(x, y, z)
    }
}
