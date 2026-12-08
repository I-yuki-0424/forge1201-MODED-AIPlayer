//! THE world store (BOT-RUST-v1 section 3, docs/proposed/bot-rust/world.md): one [`World`] per (server, dimension), shared by every
//! bot of the host, held in [`Worlds`].
//!
//! A column lives while at least one bot tracks it. Its trackers are ordered; the first is the **primary**, and only the primary's
//! packets write the column. The other trackers' packets are not applied; each is kept for a short window (`window`, default 5 s)
//! in that tracker's handover log, and when the primary unloads the column or leaves, the next tracker becomes primary and its log
//! is replayed (its last full chunk, if one is in the window, then its later updates in order). Its stream is a complete history of
//! the column from its own chunk on, so the replay ends where its own JS bot would be; this covers updates the old primary never saw
//! because the server had already forgotten the chunk for it. Cases and their stale windows: world.md.
//!
//! Sections are copy-on-write: a column holds `Arc<[Arc<Section>]>`, a reader clones that one Arc per column ([`super::Snapshot`])
//! and reads without a lock; a write clones the column's section list and the one section it changes when a reader still holds them.
//! Every write gives the section a new version from the world's clock (unique for the world's life, also across unload and reload).

use super::container::Container;
use super::decode::{self, BlockEntity, ColumnData, Error, Widths};
use crate::host::sched::{now_real, Clocks};
use aipcore::fx::FxMap;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

/// A bot of the host.
pub type BotId = u32;

/// A dimension's shape (from the server's `dimension_type` registry) and the global palette widths (from the block and biome registries).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dim {
    pub min_y: i32,
    pub height: u32,
    pub widths: Widths,
}

/// One block section: its states and the version of its last write.
#[derive(Clone, Debug)]
pub struct Section {
    pub states: Container,
    pub version: u64,
}

pub(crate) type Secs = Arc<[Arc<Section>]>;

/// What a packet did to the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Written (the bot is the column's primary, or it is the column's first tracker).
    Applied,
    /// Not applied: the bot tracks the column but is not its primary (kept in its handover log).
    Shadowed,
    /// Not applied: the bot does not track the column (mineflayer ignores these too).
    Untracked,
}

/// Counters of one world (relaxed atomics; for metrics and tests).
#[derive(Default, Debug)]
pub struct Stats {
    pub chunks: AtomicU64,
    pub chunks_shadowed: AtomicU64,
    pub updates: AtomicU64,
    pub updates_shadowed: AtomicU64,
    pub untracked: AtomicU64,
    pub promotions: AtomicU64,
    pub replayed: AtomicU64,
    pub log_dropped: AtomicU64,
    pub sections_shared: AtomicU64,
}

/// A snapshot of [`Stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub chunks: u64,
    pub chunks_shadowed: u64,
    pub updates: u64,
    pub updates_shadowed: u64,
    pub untracked: u64,
    pub promotions: u64,
    pub replayed: u64,
    pub log_dropped: u64,
    pub sections_shared: u64,
}

enum Op {
    // a tracker's full chunk: sections equal to the store's when it arrived are that same Arc (no copy)
    Chunk(Vec<Arc<Section>>, Arc<[Container]>, Vec<BlockEntity>),
    Set(i32, i32, i32, u32),
    Entity(BlockEntity),
    Biomes(Vec<Container>),
}

struct Log {
    bot: BotId,
    /// (the world's clock in ms when logged: game ms in a simulated run, [`World::now`], Op)
    ops: Vec<(f64, Op)>,
}

/// The most ops one handover log keeps (beyond it the oldest go, counted in `log_dropped`).
const LOG_CAP: usize = 8192;

pub(crate) struct ColState {
    pub(crate) secs: Secs,
    biomes: Arc<[Container]>,
    entities: FxMap<(u8, i32, u8), BlockEntity>,
    pub(crate) trackers: Vec<BotId>,
    logs: Vec<Log>,
}

pub(crate) struct Col {
    pub(crate) st: RwLock<ColState>,
}

#[inline]
pub(crate) fn key(cx: i32, cz: i32) -> u64 {
    (cx as u32 as u64) << 32 | cz as u32 as u64
}

fn read<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}
fn write<T>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}

/// One dimension of one server, shared by every bot of the host that is in it.
pub struct World {
    pub dim: Dim,
    n: usize,
    pub(crate) cols: RwLock<FxMap<u64, Arc<Col>>>,
    clock: AtomicU64,
    window: Duration,
    /// the host's clocks for the handover window (game time in a simulated run); None: `sched::now_real`
    clocks: Option<Clocks>,
    pub stats: Stats,
}

impl World {
    pub fn new(dim: Dim) -> World {
        World::with_window(dim, Duration::from_secs(5))
    }

    /// `window`: how long a non-primary tracker's packets are kept for a handover.
    pub fn with_window(dim: Dim, window: Duration) -> World {
        World {
            dim,
            n: (dim.height / 16) as usize,
            cols: RwLock::new(FxMap::default()),
            clock: AtomicU64::new(1),
            window,
            clocks: None,
            stats: Stats::default(),
        }
    }

    /// The same world timing its handover window on `c` (the host's clocks; game time under `aipbot sim serve` / `sim run`).
    pub fn clocked(self, c: Option<Clocks>) -> World {
        World { clocks: c, ..self }
    }

    /// The handover window's clock (ms).
    fn now(&self) -> f64 {
        self.clocks.map_or_else(now_real, |c| c.real())
    }

    /// Is an entry logged at `t` still in the window at `now`?
    fn in_window(&self, now: f64, t: f64) -> bool {
        now - t <= self.window.as_secs_f64() * 1000.0
    }

    /// Sections per column.
    pub fn sections(&self) -> usize {
        self.n
    }

    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Relaxed)
    }

    /// The section index and in-section index of a cell, `None` outside the dimension's sections.
    #[inline]
    pub(crate) fn locate(&self, x: i32, y: i32, z: i32) -> Option<(usize, u32)> {
        let dy = y.wrapping_sub(self.dim.min_y);
        let s = dy >> 4;
        if s < 0 || s as usize >= self.n {
            return None;
        }
        Some((
            s as usize,
            (((dy & 15) << 8) | ((z & 15) << 4) | (x & 15)) as u32,
        ))
    }

    // ---- packets (the functions the client calls; every one takes the bot whose connection received it) ----

    /// `map_chunk`: decode the body and load the column for `bot`. A decode error changes nothing.
    pub fn map_chunk(&self, bot: BotId, body: &[u8]) -> Result<Outcome, Error> {
        let m = decode::map_chunk(body)?;
        let data = decode::column(m.data, self.n, self.dim.widths)?;
        Ok(self.load(bot, m.x, m.z, data, m.entities))
    }

    /// A decoded column arrives on `bot`'s connection.
    pub fn load(
        &self,
        bot: BotId,
        cx: i32,
        cz: i32,
        data: ColumnData,
        entities: Vec<BlockEntity>,
    ) -> Outcome {
        if data.states.len() != self.n || data.biomes.len() != self.n {
            // not reachable through map_chunk (it decodes exactly n sections); a caller's mistake is refused, not half-applied
            self.stats.untracked.fetch_add(1, Relaxed);
            return Outcome::Untracked;
        }
        let k = key(cx, cz);
        let mut cols = write(&self.cols);
        if let Some(c) = cols.get(&k).cloned() {
            let mut st = write(&c.st);
            match st.trackers.iter().position(|&b| b == bot) {
                Some(0) => {
                    let secs = fresh(data.states);
                    self.write_chunk(&mut st, secs, data.biomes.into(), entities);
                    self.stats.chunks.fetch_add(1, Relaxed);
                    Outcome::Applied
                }
                Some(_) => {
                    self.shadow_chunk(&mut st, bot, data, entities);
                    self.stats.chunks_shadowed.fetch_add(1, Relaxed);
                    Outcome::Shadowed
                }
                None => {
                    st.trackers.push(bot);
                    // its chunk is the start of its handover log: if it becomes primary within the window, the column is its view
                    self.shadow_chunk(&mut st, bot, data, entities);
                    self.stats.chunks_shadowed.fetch_add(1, Relaxed);
                    Outcome::Shadowed
                }
            }
        } else {
            let secs: Secs = data
                .states
                .into_iter()
                .map(|states| {
                    Arc::new(Section {
                        states,
                        version: self.tick(),
                    })
                })
                .collect();
            let mut st = ColState {
                secs,
                biomes: data.biomes.into(),
                entities: FxMap::default(),
                trackers: vec![bot],
                logs: Vec::new(),
            };
            set_entities(&mut st, entities);
            cols.insert(
                k,
                Arc::new(Col {
                    st: RwLock::new(st),
                }),
            );
            self.stats.chunks.fetch_add(1, Relaxed);
            Outcome::Applied
        }
    }

    /// `unload_chunk` on `bot`'s connection: the bot stops tracking the column (the next tracker becomes primary; the last one frees it).
    pub fn unload(&self, bot: BotId, cx: i32, cz: i32) -> Outcome {
        let k = key(cx, cz);
        let mut cols = write(&self.cols);
        let Some(c) = cols.get(&k).cloned() else {
            self.stats.untracked.fetch_add(1, Relaxed);
            return Outcome::Untracked;
        };
        let mut st = write(&c.st);
        let r = self.untrack(&mut st, bot);
        if st.trackers.is_empty() {
            drop(st);
            cols.remove(&k);
        }
        r
    }

    /// The bot leaves this world (disconnect, dimension change, or mineflayer's `switchWorld` in the same world): it stops tracking every column.
    pub fn release(&self, bot: BotId) {
        let mut cols = write(&self.cols);
        cols.retain(|_, c| {
            let mut st = write(&c.st);
            if st.trackers.contains(&bot) {
                self.untrack(&mut st, bot);
            }
            !st.trackers.is_empty()
        });
    }

    fn untrack(&self, st: &mut ColState, bot: BotId) -> Outcome {
        let Some(i) = st.trackers.iter().position(|&b| b == bot) else {
            self.stats.untracked.fetch_add(1, Relaxed);
            return Outcome::Untracked;
        };
        st.trackers.remove(i);
        st.logs.retain(|l| l.bot != bot);
        if i == 0 {
            if let Some(&next) = st.trackers.first() {
                self.promote(st, next);
            }
        }
        Outcome::Applied
    }

    /// `next` became primary: replay its handover log (in the window) onto the column.
    fn promote(&self, st: &mut ColState, next: BotId) {
        self.stats.promotions.fetch_add(1, Relaxed);
        let Some(li) = st.logs.iter().position(|l| l.bot == next) else {
            return;
        };
        let log = st.logs.swap_remove(li);
        let now = self.now();
        for (t, op) in log.ops {
            if !self.in_window(now, t) {
                continue;
            }
            self.stats.replayed.fetch_add(1, Relaxed);
            self.apply(st, op);
        }
    }

    fn apply(&self, st: &mut ColState, op: Op) {
        match op {
            Op::Chunk(secs, biomes, e) => self.write_chunk(st, secs, biomes, e),
            Op::Set(x, y, z, v) => self.write_cell(st, x, y, z, v),
            Op::Entity(e) => set_entities(st, vec![e]),
            Op::Biomes(b) => st.biomes = b.into(),
        }
    }

    fn log(&self, st: &mut ColState, bot: BotId, op: Op) {
        let now = self.now();
        let i = match st.logs.iter().position(|l| l.bot == bot) {
            Some(i) => i,
            None => {
                st.logs.push(Log {
                    bot,
                    ops: Vec::new(),
                });
                st.logs.len() - 1
            }
        };
        let l = &mut st.logs[i];
        if matches!(op, Op::Chunk(..)) {
            l.ops.clear(); // a full chunk supersedes everything before it
        } else {
            let keep = l.ops.iter().position(|(t, _)| self.in_window(now, *t));
            let old = keep.unwrap_or(l.ops.len());
            if l.ops.len() - old >= LOG_CAP {
                l.ops.drain(..=old);
                self.stats.log_dropped.fetch_add(1, Relaxed);
            } else if old > 0 {
                l.ops.drain(..old);
            }
        }
        l.ops.push((now, op));
    }

    /// Drop handover-log entries older than the window in every column (the host calls it now and then: a log is otherwise only
    /// trimmed when its tracker receives another packet for that column).
    pub fn sweep(&self) {
        let now = self.now();
        let cols = read(&self.cols);
        for c in cols.values() {
            let mut st = write(&c.st);
            for l in &mut st.logs {
                l.ops.retain(|(t, _)| self.in_window(now, *t));
            }
            st.logs.retain(|l| !l.ops.is_empty());
        }
    }

    /// A non-primary tracker's full chunk. Equal to the column as it is now (the usual case: two bots near each other get the same
    /// chunk): its log starts here with nothing to keep (a later replay of its updates is the suffix from this point). Otherwise
    /// it is logged, sharing every section that equals the store's.
    fn shadow_chunk(
        &self,
        st: &mut ColState,
        bot: BotId,
        data: ColumnData,
        entities: Vec<BlockEntity>,
    ) {
        let same_biomes = st.biomes[..] == data.biomes[..];
        let mut same = same_biomes;
        let secs: Vec<Arc<Section>> = data
            .states
            .into_iter()
            .enumerate()
            .map(|(i, states)| match st.secs.get(i) {
                Some(old) if old.states == states => old.clone(),
                _ => {
                    same = false;
                    Arc::new(Section { states, version: 0 })
                }
            })
            .collect();
        if same {
            st.logs.retain(|l| l.bot != bot);
            for e in entities {
                self.log(st, bot, Op::Entity(e));
            }
            return;
        }
        let biomes: Arc<[Container]> = if same_biomes {
            st.biomes.clone()
        } else {
            data.biomes.into()
        };
        self.log(st, bot, Op::Chunk(secs, biomes, entities));
    }

    fn write_chunk(
        &self,
        st: &mut ColState,
        new: Vec<Arc<Section>>,
        biomes: Arc<[Container]>,
        entities: Vec<BlockEntity>,
    ) {
        let mut secs: Vec<Arc<Section>> = Vec::with_capacity(self.n);
        for (i, mut sec) in new.into_iter().enumerate() {
            match st.secs.get(i) {
                // the same states as now: keep the section, its version and its memory (a reload, a second bot's identical copy)
                Some(old) if Arc::ptr_eq(old, &sec) || old.states == sec.states => {
                    self.stats.sections_shared.fetch_add(1, Relaxed);
                    secs.push(old.clone())
                }
                _ => {
                    Arc::make_mut(&mut sec).version = self.tick();
                    secs.push(sec)
                }
            }
        }
        st.secs = secs.into();
        if st.biomes[..] != biomes[..] {
            st.biomes = biomes;
        }
        // prismarine reloads into the existing column object: block entities already there stay unless the packet replaces them
        set_entities(st, entities);
    }

    fn write_cell(&self, st: &mut ColState, x: i32, y: i32, z: i32, v: u32) {
        let Some((s, i)) = self.locate(x, y, z) else {
            return;
        };
        if st.secs[s].states.get(i) == Some(v) {
            return; // prismarine's set of the same value changes nothing (no palette entry, no growth)
        }
        let direct = self.dim.widths.state_bits;
        let version = self.tick();
        let secs = Arc::make_mut(&mut st.secs);
        let sec = Arc::make_mut(&mut secs[s]);
        sec.states.set(i, v, direct);
        sec.version = version;
    }

    /// `block_change` body on `bot`'s connection.
    pub fn block_change(&self, bot: BotId, body: &[u8]) -> Result<Outcome, Error> {
        let (x, y, z, v) = decode::block_change(body)?;
        Ok(self.set(bot, x, y, z, v))
    }

    /// `multi_block_change` body on `bot`'s connection (the records are in one section: one column).
    pub fn multi_block_change(&self, bot: BotId, body: &[u8]) -> Result<Outcome, Error> {
        let recs = decode::multi_block_change(body)?;
        Ok(self.set_many(bot, &recs))
    }

    /// One block update from `bot`'s connection.
    pub fn set(&self, bot: BotId, x: i32, y: i32, z: i32, v: u32) -> Outcome {
        self.set_many(bot, &[(x, y, z, v)])
    }

    /// Block updates from `bot`'s connection, applied in order (each record's column decides on its own).
    pub fn set_many(&self, bot: BotId, recs: &[(i32, i32, i32, u32)]) -> Outcome {
        let cols = read(&self.cols);
        let mut out = Outcome::Untracked;
        let mut i = 0;
        while i < recs.len() {
            let k = key(recs[i].0 >> 4, recs[i].2 >> 4);
            let mut j = i + 1;
            while j < recs.len() && key(recs[j].0 >> 4, recs[j].2 >> 4) == k {
                j += 1;
            }
            out = match cols.get(&k) {
                None => {
                    self.stats.untracked.fetch_add(1, Relaxed);
                    Outcome::Untracked
                }
                Some(c) => {
                    let mut st = write(&c.st);
                    match st.trackers.iter().position(|&b| b == bot) {
                        Some(0) => {
                            for &(x, y, z, v) in &recs[i..j] {
                                self.write_cell(&mut st, x, y, z, v);
                            }
                            self.stats.updates.fetch_add((j - i) as u64, Relaxed);
                            Outcome::Applied
                        }
                        Some(_) => {
                            for &(x, y, z, v) in &recs[i..j] {
                                self.log(&mut st, bot, Op::Set(x, y, z, v));
                            }
                            self.stats
                                .updates_shadowed
                                .fetch_add((j - i) as u64, Relaxed);
                            Outcome::Shadowed
                        }
                        None => {
                            self.stats.untracked.fetch_add(1, Relaxed);
                            Outcome::Untracked
                        }
                    }
                }
            };
            i = j;
        }
        out
    }

    /// `explosion` on `bot`'s connection: mineflayer sets every affected cell to air (0) at once; the server's block updates follow.
    pub fn explosion(
        &self,
        bot: BotId,
        x: f64,
        y: f64,
        z: f64,
        offsets: &[(i8, i8, i8)],
    ) -> Outcome {
        let recs: Vec<_> = offsets
            .iter()
            .map(|&(dx, dy, dz)| {
                // mineflayer: new Vec3(x, y, z).offset(dx, dy, dz), then the world floors it
                (
                    (x + dx as f64).floor() as i32,
                    (y + dy as f64).floor() as i32,
                    (z + dz as f64).floor() as i32,
                    0,
                )
            })
            .collect();
        self.set_many(bot, &recs)
    }

    /// `tile_entity_data` body on `bot`'s connection.
    pub fn block_entity_data(&self, bot: BotId, body: &[u8]) -> Result<Outcome, Error> {
        let (x, y, z, kind, nbt) = decode::block_entity_data(body)?;
        let e = BlockEntity {
            x: (x & 15) as u8,
            y,
            z: (z & 15) as u8,
            kind,
            nbt: nbt.map(Box::from),
        };
        Ok(self.with_tracked(bot, x >> 4, z >> 4, |w, st, primary| {
            if primary {
                set_entities(st, vec![e]);
            } else {
                w.log(st, bot, Op::Entity(e));
            }
        }))
    }

    /// `chunk_biomes` body on `bot`'s connection.
    pub fn chunk_biomes(&self, bot: BotId, body: &[u8]) -> Result<Outcome, Error> {
        let list = decode::chunk_biomes(body)?;
        let mut decoded = Vec::with_capacity(list.len());
        for (x, z, b) in list {
            decoded.push((x, z, decode::biomes(b, self.n, self.dim.widths)?));
        }
        let mut out = Outcome::Untracked;
        for (cx, cz, b) in decoded {
            out = self.with_tracked(bot, cx, cz, |w, st, primary| {
                if primary {
                    st.biomes = b.into();
                } else {
                    w.log(st, bot, Op::Biomes(b));
                }
            });
        }
        Ok(out)
    }

    fn with_tracked(
        &self,
        bot: BotId,
        cx: i32,
        cz: i32,
        f: impl FnOnce(&World, &mut ColState, bool),
    ) -> Outcome {
        let cols = read(&self.cols);
        let Some(c) = cols.get(&key(cx, cz)) else {
            self.stats.untracked.fetch_add(1, Relaxed);
            return Outcome::Untracked;
        };
        let mut st = write(&c.st);
        match st.trackers.iter().position(|&b| b == bot) {
            Some(i) => {
                f(self, &mut st, i == 0);
                if i == 0 {
                    Outcome::Applied
                } else {
                    Outcome::Shadowed
                }
            }
            None => {
                self.stats.untracked.fetch_add(1, Relaxed);
                Outcome::Untracked
            }
        }
    }

    // ---- readers ----

    pub(crate) fn col(&self, cx: i32, cz: i32) -> Option<Arc<Col>> {
        read(&self.cols).get(&key(cx, cz)).cloned()
    }

    /// The direct reader: one cell under the locks (for a single lookup; a search takes a [`super::Snapshot`]).
    /// `None` when the column is not loaded; 0 above and below the sections (prismarine's `getBlockStateId`).
    pub fn state(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        let cols = read(&self.cols);
        let c = cols.get(&key(x >> 4, z >> 4))?;
        let st = read(&c.st);
        match self.locate(x, y, z) {
            Some((s, i)) => st.secs[s].states.get(i),
            None => Some(0),
        }
    }

    /// The biome id at a cell (prismarine `getBiome`): `None` when the column is not loaded, 0 outside the sections.
    pub fn biome(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        let c = self.col(x >> 4, z >> 4)?;
        let st = read(&c.st);
        match self.locate(x, y, z) {
            Some((s, _)) => {
                let dy = (y - self.dim.min_y) & 15;
                let i = (((dy >> 2) << 4) | (((z & 15) >> 2) << 2) | ((x & 15) >> 2)) as u32;
                st.biomes.get(s).and_then(|b| b.get(i))
            }
            None => Some(0),
        }
    }

    /// The block entity at a cell (its type and raw network NBT), if its column is loaded and holds one.
    pub fn block_entity(&self, x: i32, y: i32, z: i32) -> Option<BlockEntity> {
        let c = self.col(x >> 4, z >> 4)?;
        let st = read(&c.st);
        st.entities
            .get(&((x & 15) as u8, y, (z & 15) as u8))
            .cloned()
    }

    /// Every block entity of a column (any order).
    pub fn block_entities(&self, cx: i32, cz: i32) -> Vec<BlockEntity> {
        self.col(cx, cz)
            .map(|c| read(&c.st).entities.values().cloned().collect())
            .unwrap_or_default()
    }

    /// The version of section `sy` (0 = the lowest) of a column: `None` when the column is not loaded. Changes on every write.
    pub fn version(&self, cx: i32, sy: usize, cz: i32) -> Option<u64> {
        let c = self.col(cx, cz)?;
        let st = read(&c.st);
        st.secs.get(sy).map(|s| s.version)
    }

    /// The column's trackers, primary first.
    pub fn trackers(&self, cx: i32, cz: i32) -> Vec<BotId> {
        self.col(cx, cz)
            .map(|c| read(&c.st).trackers.clone())
            .unwrap_or_default()
    }

    /// Does `bot` track the column?
    pub fn tracks(&self, bot: BotId, cx: i32, cz: i32) -> bool {
        self.col(cx, cz)
            .map(|c| read(&c.st).trackers.contains(&bot))
            .unwrap_or(false)
    }

    pub fn columns(&self) -> usize {
        read(&self.cols).len()
    }

    pub fn counts(&self) -> Counts {
        let s = &self.stats;
        Counts {
            chunks: s.chunks.load(Relaxed),
            chunks_shadowed: s.chunks_shadowed.load(Relaxed),
            updates: s.updates.load(Relaxed),
            updates_shadowed: s.updates_shadowed.load(Relaxed),
            untracked: s.untracked.load(Relaxed),
            promotions: s.promotions.load(Relaxed),
            replayed: s.replayed.load(Relaxed),
            log_dropped: s.log_dropped.load(Relaxed),
            sections_shared: s.sections_shared.load(Relaxed),
        }
    }

    /// Bytes held: columns, sections (a section shared by several columns' lists counts once per list it is in: an upper bound
    /// only while a reader holds an old list), biomes, block entities, handover logs.
    pub fn bytes(&self) -> usize {
        let cols = read(&self.cols);
        let mut n = cols.capacity() * (8 + std::mem::size_of::<Arc<Col>>());
        for c in cols.values() {
            let st = read(&c.st);
            n += std::mem::size_of::<Col>() + 16;
            n += st.secs.len() * std::mem::size_of::<Arc<Section>>() + 16;
            n += st
                .secs
                .iter()
                .map(|s| {
                    16 + std::mem::size_of::<Section>() - std::mem::size_of::<Container>()
                        + s.states.bytes()
                })
                .sum::<usize>();
            n += 16 + st.biomes.iter().map(Container::bytes).sum::<usize>();
            n += st.entities.capacity() * (std::mem::size_of::<((u8, i32, u8), BlockEntity)>() + 1);
            n += st
                .entities
                .values()
                .map(|e| e.nbt.as_ref().map_or(0, |b| b.len()))
                .sum::<usize>();
            n += st.trackers.capacity() * 4;
            for l in &st.logs {
                n += std::mem::size_of::<Log>()
                    + l.ops.capacity() * std::mem::size_of::<(f64, Op)>()
                    + l.ops
                        .iter()
                        .map(|(_, o)| match o {
                            Op::Chunk(secs, biomes, _) => {
                                secs.iter()
                                    .zip(st.secs.iter())
                                    .filter(|(a, b)| !Arc::ptr_eq(a, b))
                                    .map(|(a, _)| a.states.bytes())
                                    .sum::<usize>()
                                    + if Arc::ptr_eq(biomes, &st.biomes) {
                                        0
                                    } else {
                                        biomes.iter().map(Container::bytes).sum::<usize>()
                                    }
                            }
                            Op::Biomes(b) => b.iter().map(Container::bytes).sum::<usize>(),
                            _ => 0,
                        })
                        .sum::<usize>();
            }
        }
        n
    }
}

// Sections of a decoded column, versions not yet given (write_chunk gives them).
fn fresh(states: Vec<Container>) -> Vec<Arc<Section>> {
    states
        .into_iter()
        .map(|states| Arc::new(Section { states, version: 0 }))
        .collect()
}

fn set_entities(st: &mut ColState, entities: Vec<BlockEntity>) {
    for e in entities {
        let k = (e.x, e.y, e.z);
        if e.nbt.is_some() {
            st.entities.insert(k, e);
        } else {
            // mineflayer stores `undefined`: the same as none
            st.entities.remove(&k);
        }
    }
}

/// Every world of the host: (server id, dimension key) -> [`World`], and which world each bot is in.
#[derive(Default)]
pub struct Worlds {
    inner: Mutex<WorldsInner>,
    /// the host's clocks for the worlds' handover windows ([`Worlds::set_clocks`])
    clocks: std::sync::OnceLock<Clocks>,
}

#[derive(Default)]
struct WorldsInner {
    worlds: HashMap<(String, String), Arc<World>>,
    bots: HashMap<BotId, (String, String)>,
}

impl Worlds {
    pub fn new() -> Worlds {
        Worlds::default()
    }

    /// The host's clocks: every world created from now on times its handover window on them (the simulated host's game clock).
    pub fn set_clocks(&self, c: Clocks) {
        let _ = self.clocks.set(c);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, WorldsInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The world (server, dimension key) if it exists.
    pub fn get(&self, server: &str, dim_key: &str) -> Option<Arc<World>> {
        self.lock()
            .worlds
            .get(&(server.to_string(), dim_key.to_string()))
            .cloned()
    }

    /// `bot` is now in (server, dimension key) (`login`, or a `respawn` into another dimension): it leaves its previous world
    /// (every column there released) and gets the new one, created with `dim` if no bot is in it yet. Entering the world it is
    /// already in changes nothing. An existing world keeps its shape: a `dim` that differs is refused (`Err` with the world's).
    pub fn enter(
        &self,
        bot: BotId,
        server: &str,
        dim_key: &str,
        dim: Dim,
    ) -> Result<Arc<World>, Dim> {
        let k = (server.to_string(), dim_key.to_string());
        let mut g = self.lock();
        if let Some(w) = g.worlds.get(&k) {
            if w.dim != dim {
                return Err(w.dim);
            }
        }
        if g.bots.get(&bot) == Some(&k) {
            if let Some(w) = g.worlds.get(&k) {
                return Ok(w.clone());
            }
        }
        if let Some(old) = g.bots.remove(&bot) {
            leave(&mut g, bot, &old);
        }
        let w = g
            .worlds
            .entry(k.clone())
            .or_insert_with(|| Arc::new(World::new(dim).clocked(self.clocks.get().copied())))
            .clone();
        g.bots.insert(bot, k);
        Ok(w)
    }

    /// mineflayer's `switchWorld` without a change of world (a respawn whose dimension type changed but whose name did not, or
    /// `copyMetadata` false): the bot's columns are all released; it stays in the world.
    pub fn reset(&self, bot: BotId) {
        let g = self.lock();
        if let Some(k) = g.bots.get(&bot) {
            if let Some(w) = g.worlds.get(k) {
                w.release(bot);
            }
        }
    }

    /// The bot disconnected.
    pub fn leave(&self, bot: BotId) {
        let mut g = self.lock();
        if let Some(old) = g.bots.remove(&bot) {
            leave(&mut g, bot, &old);
        }
    }

    /// The world `bot` is in.
    pub fn of(&self, bot: BotId) -> Option<Arc<World>> {
        let g = self.lock();
        g.bots.get(&bot).and_then(|k| g.worlds.get(k)).cloned()
    }

    pub fn count(&self) -> usize {
        self.lock().worlds.len()
    }
}

// A world no bot is in is dropped (its columns are all released by then).
fn leave(g: &mut WorldsInner, bot: BotId, k: &(String, String)) {
    if let Some(w) = g.worlds.get(k) {
        w.release(bot);
    }
    if !g.bots.values().any(|v| v == k) {
        g.worlds.remove(k);
    }
}
