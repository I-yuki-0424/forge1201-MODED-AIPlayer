//! Readers of a [`World`]: the per-search [`Snapshot`] and the direct reader (`World::state`, and `&World` as an aipcore world).
//!
//! A snapshot takes one `Arc` of a column's section list the first time a search reads that column and keeps it for its life: the
//! search sees every column it touched as it was at that first read, never holds a lock while it runs, and never sees a section
//! half-written (writers copy a section a reader still holds). [`Snapshot::is_current`] says whether every column it holds is still
//! the world's current one (a plan cache can stamp a plan with it, or with [`World::version`] per section).

use super::store::{key, BotId, Secs, World};
use aipcore::fx::FxMap;
use std::sync::Arc;

/// A consistent, lock-free view of the columns a search reads.
pub struct Snapshot<'w> {
    world: &'w World,
    bot: Option<BotId>,
    slab: Vec<(u64, Option<Secs>)>,
    index: FxMap<u64, u32>,
    last: Option<(u64, u32)>,
}

impl World {
    /// A snapshot of every loaded column (whoever tracks it).
    pub fn snapshot(&self) -> Snapshot<'_> {
        Snapshot::new(self, None)
    }

    /// A snapshot that sees only the columns `bot` tracks: what its own mineflayer world would hold (a column only other bots
    /// track reads as not loaded). The parity runs need this; a planner may use [`World::snapshot`] to see further.
    pub fn snapshot_for(&self, bot: BotId) -> Snapshot<'_> {
        Snapshot::new(self, Some(bot))
    }
}

impl<'w> Snapshot<'w> {
    fn new(world: &'w World, bot: Option<BotId>) -> Snapshot<'w> {
        Snapshot {
            world,
            bot,
            slab: Vec::new(),
            index: FxMap::default(),
            last: None,
        }
    }

    fn fetch(&self, cx: i32, cz: i32) -> Option<Secs> {
        let c = self.world.col(cx, cz)?;
        let st = c.st.read().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = self.bot {
            if !st.trackers.contains(&b) {
                return None;
            }
        }
        Some(st.secs.clone())
    }

    #[inline]
    fn column(&mut self, x: i32, z: i32) -> Option<&Secs> {
        let k = key(x >> 4, z >> 4);
        let i = match self.last {
            Some((lk, li)) if lk == k => li,
            _ => {
                let i = match self.index.get(&k) {
                    Some(&i) => i,
                    None => {
                        let s = self.fetch(x >> 4, z >> 4);
                        self.slab.push((k, s));
                        let i = self.slab.len() as u32 - 1;
                        self.index.insert(k, i);
                        i
                    }
                };
                self.last = Some((k, i));
                i
            }
        };
        self.slab[i as usize].1.as_ref()
    }

    /// The state at a cell: `None` when its column is not loaded (at the snapshot's first read of it), 0 above and below the sections.
    #[inline]
    pub fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let loc = self.world.locate(x, y, z);
        let secs = self.column(x, z)?;
        match loc {
            Some((s, i)) => secs[s].states.get(i),
            None => Some(0),
        }
    }

    /// The version of a section as this snapshot holds it (`None`: the column was not loaded or not read).
    pub fn version(&self, cx: i32, sy: usize, cz: i32) -> Option<u64> {
        let i = *self.index.get(&key(cx, cz))?;
        self.slab[i as usize].1.as_ref()?.get(sy).map(|s| s.version)
    }

    /// Are all columns this snapshot read still the world's current ones (no write, load or unload since)?
    pub fn is_current(&self) -> bool {
        self.slab.iter().all(|(k, held)| {
            let (cx, cz) = ((k >> 32) as u32 as i32, *k as u32 as i32);
            let now = self.fetch(cx, cz);
            match (held, &now) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
        })
    }

    /// Columns read so far.
    pub fn columns(&self) -> usize {
        self.slab.len()
    }

    /// Forget everything read (the next read takes the world's current columns).
    pub fn refresh(&mut self) {
        self.slab.clear();
        self.index.clear();
        self.last = None;
    }
}

impl aipcore::world::World for Snapshot<'_> {
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        Snapshot::state(self, x, y, z)
    }
}

/// The direct reader as an aipcore world (locks per cell: for a few reads, not a search).
impl aipcore::world::World for &World {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        World::state(self, x, y, z)
    }
}
