//! How chunks reach the players, in game ticks (unit chunks, TASK-20261208-094; docs/proposed/sim-real/unit-chunks.md).
//!
//! - [`ChunkSender`]: net.minecraft.server.network.PlayerChunkSender of 1.21.1, line by line (batches between `chunk_batch_start` and
//!   `chunk_batch_finished`, the quota fed by the client's `desiredChunksPerTick`, at most one unacknowledged batch until the first
//!   acknowledgement and ten after it, nearest first, the forget packet only for a chunk that was not pending).
//! - [`View`]: net.minecraft.server.level.ChunkTrackingView.Positioned (the round view with its border ring) and `difference`.
//! - [`Loader`]: the part of ChunkMap that makes a chunk FULL on worker threads. The real server loads or generates a chunk a player
//!   newly needs asynchronously; it becomes sendable later. Here that is a deterministic schedule in game ticks: requests wait in a queue
//!   (nearest to a player first, then request order), `workers` of them run at once, each takes the profile's latency (generation of a new
//!   chunk, or loading of a saved one), and a chunk is sendable from the tick its work ends. It gates sending only: serve's world (its
//!   generation, ticking, saving) is not touched by it.
//! - [`SimProfile`]: the numbers of that model and of the client's per-chunk processing time, from SIM_PROFILE=quiet|loaded|<file>.
//!
//! Nothing here reads wall time.

use std::collections::{BTreeMap, BTreeSet, HashSet};

/// unit lat: ns per search node on an idle machine (measured once on the VPS, docs/proposed/sim-real/unit-lat.md "Calibration").
pub const QUIET_NODE_NS: f64 = 3400.0;
/// unit lat: the same under four CPU-heavy jobs (B1's machine).
pub const LOADED_NODE_NS: f64 = 4500.0;
/// unit lat: packet latency under load, server to client and client to server, in ticks: 0, the measured wake-up delay under load (p99
/// 2.4 ms, max 10 ms at nice 0) is far below a tick (docs/proposed/sim-real/unit-lat.md).
pub const LOADED_S2C_TICKS: u32 = 0;
pub const LOADED_C2S_TICKS: u32 = 0;

/// The model's numbers (SIM_PROFILE). Evidence and guesses: docs/proposed/sim-real/unit-chunks.md.
#[derive(Clone, Debug, PartialEq)]
pub struct SimProfile {
    pub name: String,
    /// ticks one worker needs to generate a chunk no save holds (to FULL)
    pub gen_ticks: u32,
    /// ticks one worker needs to load a saved chunk (region file to FULL)
    pub load_ticks: u32,
    /// chunks worked on at once (vanilla: availableProcessors - 1, at least 1; the T26 containers have 2 CPUs: 1)
    pub workers: u32,
    /// the chunks of the region cache count as newly generated (the T26 worlds are new random-seed worlds; the CI's cache stands in for them)
    pub fresh: bool,
    /// the client's time per chunk of a batch, in ns, as it measures it between chunk_batch_start and chunk_batch_finished (the simulated
    /// client reports this instead of wall time)
    pub client_chunk_ns: f64,
    /// the server's view distance (server.properties view-distance); None: SIM_VIEW (the front end's default)
    pub view: Option<i32>,
    /// the chunks around the world spawn that are FULL before anyone joins (square radius; MinecraftServer.prepareLevels, spawnChunkRadius 2)
    pub spawn_ready: i32,
    /// unit lat (docs/proposed/sim-real/unit-lat.md): game ticks between the server writing a packet and the client seeing it (the
    /// network and the client's reader), on top of the lockstep's own order (0: as before)
    pub s2c_ticks: u32,
    /// unit lat: game ticks between the client writing a packet and the server handling it (0: as before)
    pub c2s_ticks: u32,
    /// unit lat: the bot host's time per search node expanded (aipcore::work), in ns; a bot whose pass costs `floor(nodes x node_ns /
    /// 50 ms)` = d >= 1 ticks thinks for d ticks: its packets reach the server d ticks later and it reads nothing new meanwhile (0: free)
    pub node_ns: f64,
}

impl SimProfile {
    /// The default: a machine with nothing else running (and SIM_VIEW's view distance, as before this unit).
    pub fn quiet() -> SimProfile {
        SimProfile { name: "quiet".into(), gen_ticks: 1, load_ticks: 1, workers: 1, fresh: true, client_chunk_ns: 500_000.0, view: None, spawn_ready: 2,
            s2c_ticks: 0, c2s_ticks: 0, node_ns: QUIET_NODE_NS }
    }
    /// The T26 server under machine load (B1 of 2026-12-07: four bots walking out from the spawn lost their chunks after 20-85 s,
    /// 70-180 blocks out; one chunk per 10 to 16 ticks on one worker reproduces that, docs/proposed/sim-real/unit-chunks.md).
    pub fn loaded() -> SimProfile {
        SimProfile { name: "loaded".into(), gen_ticks: 12, load_ticks: 12, workers: 1, fresh: true, client_chunk_ns: 2_000_000.0, view: Some(10), spawn_ready: 2,
            s2c_ticks: LOADED_S2C_TICKS, c2s_ticks: LOADED_C2S_TICKS, node_ns: LOADED_NODE_NS }
    }
    /// `quiet`, `loaded`, or the text of a profile file: `key = value` lines (`#` comments), `base = quiet|loaded` first if wanted.
    pub fn parse(text: &str) -> Result<SimProfile, String> {
        match text.trim() {
            "" | "quiet" => return Ok(SimProfile::quiet()),
            "loaded" => return Ok(SimProfile::loaded()),
            _ => {}
        }
        let mut p = SimProfile::quiet();
        p.name = "file".into();
        for (i, line) in text.lines().enumerate() {
            let l = line.split('#').next().unwrap_or("").trim();
            if l.is_empty() { continue; }
            let (k, v) = l.split_once('=').ok_or_else(|| format!("profile line {}: no '='", i + 1))?;
            let (k, v) = (k.trim(), v.trim());
            let bad = |what: &str| format!("profile line {}: {k}: {what}", i + 1);
            let int = |v: &str| v.parse::<i64>().map_err(|_| bad("a whole number"));
            match k {
                "base" => { let name = p.name.clone(); p = match v { "quiet" => SimProfile::quiet(), "loaded" => SimProfile::loaded(), _ => return Err(bad("quiet or loaded")) }; p.name = name; }
                "name" => p.name = v.to_string(),
                "gen_ticks" => p.gen_ticks = u32::try_from(int(v)?).map_err(|_| bad("0 or more"))?,
                "load_ticks" => p.load_ticks = u32::try_from(int(v)?).map_err(|_| bad("0 or more"))?,
                "workers" => { p.workers = u32::try_from(int(v)?).map_err(|_| bad("1 or more"))?; if p.workers == 0 { return Err(bad("1 or more")); } }
                "fresh" => p.fresh = match v { "true" | "1" => true, "false" | "0" => false, _ => return Err(bad("true or false")) },
                "client_chunk_ns" => { p.client_chunk_ns = v.parse::<f64>().map_err(|_| bad("a number"))?; if !(p.client_chunk_ns.is_finite() && p.client_chunk_ns >= 0.0) { return Err(bad("0 or more")); } }
                "view" => p.view = if v == "default" { None } else { Some(int(v)?.clamp(2, 32) as i32) },
                "spawn_ready" => p.spawn_ready = int(v)?.clamp(0, 32) as i32,
                "s2c_ticks" => p.s2c_ticks = u32::try_from(int(v)?).map_err(|_| bad("0 or more"))?.min(1200),
                "c2s_ticks" => p.c2s_ticks = u32::try_from(int(v)?).map_err(|_| bad("0 or more"))?.min(1200),
                "node_ns" => { p.node_ns = v.parse::<f64>().map_err(|_| bad("a number"))?; if !(p.node_ns.is_finite() && p.node_ns >= 0.0) { return Err(bad("0 or more")); } }
                _ => return Err(format!("profile line {}: unknown key {k}", i + 1)),
            }
        }
        Ok(p)
    }
    /// SIM_PROFILE: unset, `quiet`, `loaded`, or a file path.
    pub fn from_env() -> Result<SimProfile, String> {
        match std::env::var("SIM_PROFILE") {
            Err(_) => Ok(SimProfile::quiet()),
            Ok(v) if v.trim().is_empty() || v == "quiet" || v == "loaded" => SimProfile::parse(&v),
            Ok(path) => {
                let t = std::fs::read_to_string(&path).map_err(|e| format!("SIM_PROFILE {path}: {e}"))?;
                let mut p = SimProfile::parse(&t)?;
                if p.name == "file" { p.name = path; }
                Ok(p)
            }
        }
    }
    /// The process's profile, read once ([`SimProfile::from_env`]).
    pub fn global() -> Result<&'static SimProfile, String> {
        static P: std::sync::OnceLock<Result<SimProfile, String>> = std::sync::OnceLock::new();
        P.get_or_init(SimProfile::from_env).as_ref().map_err(|e| e.clone())
    }
    /// One line for the log.
    pub fn describe(&self) -> String {
        format!("{}: gen {} ticks, load {} ticks, {} worker(s), fresh {}, client {} ns/chunk, view {}, spawn ready {}, latency s2c {} c2s {} ticks, {} ns/node",
            self.name, self.gen_ticks, self.load_ticks, self.workers, self.fresh, self.client_chunk_ns, self.view.map_or("SIM_VIEW".to_string(), |v| v.to_string()),
            self.spawn_ready, self.s2c_ticks, self.c2s_ticks, self.node_ns)
    }
    /// unit lat: the delays are all off (the lockstep runs as before this unit).
    pub fn no_latency(&self) -> bool { self.s2c_ticks == 0 && self.c2s_ticks == 0 && self.node_ns == 0.0 }
}

// ---- ChunkTrackingView ---------------------------------------------------------------------------------------------------------------

/// ChunkTrackingView.isWithinDistance(centre x, centre z, view, x, z, include outer ring).
pub fn within(cx: i32, cz: i32, view: i32, x: i32, z: i32, outer: bool) -> bool {
    let n = 0.max((x - cx).abs() - 1);
    let o = 0.max((z - cz).abs() - 1);
    let p = 0.max(n.max(o) - if outer { 1 } else { 0 }) as i64;
    let q = n.min(o) as i64;
    q * q + p * p < (view as i64) * (view as i64)
}

/// ChunkTrackingView.Positioned: a player's chunk and the view distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View { pub cx: i32, pub cz: i32, pub r: i32 }

impl View {
    fn min_x(&self) -> i32 { self.cx - self.r - 1 }
    fn min_z(&self) -> i32 { self.cz - self.r - 1 }
    fn max_x(&self) -> i32 { self.cx + self.r + 1 }
    fn max_z(&self) -> i32 { self.cz + self.r + 1 }
    pub fn contains(&self, x: i32, z: i32) -> bool { within(self.cx, self.cz, self.r, x, z, true) }
    fn intersects(&self, o: &View) -> bool { self.min_x() <= o.max_x() && self.max_x() >= o.min_x() && self.min_z() <= o.max_z() && self.max_z() >= o.min_z() }
    /// Every chunk of the view, x outer, z inner (Positioned.forEach).
    pub fn chunks(&self) -> Vec<(i32, i32)> {
        let mut v = vec![];
        for x in self.min_x()..=self.max_x() { for z in self.min_z()..=self.max_z() { if self.contains(x, z) { v.push((x, z)); } } }
        v
    }
}

/// One step of ChunkTrackingView.difference(old, new, added, removed), in vanilla's order: true = the chunk enters the view.
pub fn difference(old: Option<View>, new: Option<View>) -> Vec<(bool, (i32, i32))> {
    let mut out = vec![];
    if old == new { return out; }
    if let (Some(a), Some(b)) = (old, new) {
        if a.intersects(&b) {
            for x in a.min_x().min(b.min_x())..=a.max_x().max(b.max_x()) {
                for z in a.min_z().min(b.min_z())..=a.max_z().max(b.max_z()) {
                    let (i, j) = (a.contains(x, z), b.contains(x, z));
                    if i != j { out.push((j, (x, z))); }
                }
            }
            return out;
        }
    }
    if let Some(a) = old { out.extend(a.chunks().into_iter().map(|c| (false, c))); }
    if let Some(b) = new { out.extend(b.chunks().into_iter().map(|c| (true, c))); }
    out
}

// ---- PlayerChunkSender ---------------------------------------------------------------------------------------------------------------

pub const MIN_CHUNKS_PER_TICK: f32 = 0.01;
pub const MAX_CHUNKS_PER_TICK: f32 = 64.0;
pub const START_CHUNKS_PER_TICK: f32 = 9.0;
pub const MAX_UNACKNOWLEDGED_BATCHES: i32 = 10;

/// PlayerChunkSender: one per connection.
#[derive(Clone, Debug)]
pub struct ChunkSender {
    /// pendingChunks (a LongOpenHashSet in Java; its iteration order only matters for ties, here broken by (z, x))
    pending: BTreeSet<(i32, i32)>,
    memory: bool,
    pub desired: f32,
    pub quota: f32,
    pub unacked: i32,
    pub max_unacked: i32,
}

impl ChunkSender {
    /// `memory`: Connection.isMemoryConnection (the integrated server's own player); the bots are remote players: false.
    pub fn new(memory: bool) -> ChunkSender {
        ChunkSender { pending: BTreeSet::new(), memory, desired: START_CHUNKS_PER_TICK, quota: 0.0, unacked: 0, max_unacked: 1 }
    }
    pub fn mark_pending(&mut self, c: (i32, i32)) { self.pending.insert(c); }
    /// dropChunk: true when the forget packet goes out (the chunk was not pending and the player is alive).
    pub fn drop_chunk(&mut self, c: (i32, i32), alive: bool) -> bool { !self.pending.remove(&c) && alive }
    pub fn is_pending(&self, c: (i32, i32)) -> bool { self.pending.contains(&c) }
    pub fn pending_len(&self) -> usize { self.pending.len() }
    /// Forgets everything pending (a change of level: the client starts from an empty level).
    pub fn clear_pending(&mut self) { self.pending.clear(); }
    /// sendNextChunks: the chunks of the batch to send now, nearest to the player's chunk first (the caller sends chunk_batch_start,
    /// them, chunk_batch_finished with their number); None when no batch goes out this tick. Every pending chunk is sendable here
    /// (the [`Loader`] marks a chunk pending only once it is FULL and never unloads it).
    pub fn next_batch(&mut self, centre: (i32, i32)) -> Option<Vec<(i32, i32)>> {
        if self.unacked >= self.max_unacked { return None; }
        let f = 1.0f32.max(self.desired);
        self.quota = (self.quota + self.desired).min(f);
        if self.quota < 1.0 || self.pending.is_empty() { return None; }
        let list = self.collect(centre);
        if list.is_empty() { return None; }
        self.unacked += 1;
        self.quota -= list.len() as f32;
        Some(list)
    }
    /// collectChunksToSend.
    fn collect(&mut self, centre: (i32, i32)) -> Vec<(i32, i32)> {
        let i = self.quota.floor() as i64;
        let d2 = |c: &(i32, i32)| { let (dx, dz) = ((c.0 - centre.0) as i64, (c.1 - centre.1) as i64); dx * dx + dz * dz };
        let mut all: Vec<(i32, i32)> = self.pending.iter().copied().collect();
        all.sort_by_key(|c| (d2(c), c.1, c.0));
        if !self.memory && self.pending.len() as i64 > i { all.truncate(i.max(0) as usize); }
        for c in &all { self.pending.remove(c); }
        all
    }
    /// onChunkBatchReceivedByClient.
    pub fn on_batch_received(&mut self, f: f32) {
        self.unacked -= 1;
        self.desired = if f.is_nan() { MIN_CHUNKS_PER_TICK } else { f.clamp(MIN_CHUNKS_PER_TICK, MAX_CHUNKS_PER_TICK) };
        if self.unacked == 0 { self.quota = 1.0; }
        self.max_unacked = MAX_UNACKNOWLEDGED_BATCHES;
    }
}

// ---- the loader ----------------------------------------------------------------------------------------------------------------------

/// A chunk of a level: (level, x, z).
pub type Key = (u8, i32, i32);

/// The schedule that makes chunks FULL (module doc).
#[derive(Clone, Debug)]
pub struct Loader {
    gen_ticks: u32,
    load_ticks: u32,
    workers: u32,
    fresh: bool,
    ready: HashSet<Key>,
    /// requested, not started: the request's number
    queued: BTreeMap<Key, u64>,
    /// started: (the tick it is done, the start's number, the chunk)
    busy: Vec<(u64, u64, Key)>,
    seq: u64,
    /// chunks made FULL so far: (generated, loaded)
    pub made: (u64, u64),
}

impl Loader {
    pub fn new(p: &SimProfile) -> Loader {
        Loader { gen_ticks: p.gen_ticks, load_ticks: p.load_ticks, workers: p.workers.max(1), fresh: p.fresh, ready: HashSet::new(), queued: BTreeMap::new(),
            busy: vec![], seq: 0, made: (0, 0) }
    }
    pub fn is_ready(&self, k: Key) -> bool { self.ready.contains(&k) }
    /// A chunk that is FULL from the start (the spawn chunks).
    pub fn set_ready(&mut self, k: Key) { self.ready.insert(k); }
    pub fn queued(&self) -> usize { self.queued.len() }
    /// A player needs the chunk (its ticket): queued unless it is ready or on its way.
    pub fn request(&mut self, k: Key) {
        if self.ready.contains(&k) || self.queued.contains_key(&k) || self.busy.iter().any(|b| b.2 == k) { return; }
        self.seq += 1;
        self.queued.insert(k, self.seq);
    }
    /// One tick at `now`: the work that ends now makes its chunks FULL (returned in the order the work ended), requests no player needs
    /// any more are dropped (`need` = None), the free workers take the queued chunks nearest to a player (`need` = the chessboard
    /// distance; ties by request order). `saved`: the chunk is held by a save (load latency) rather than new (generation latency).
    pub fn tick(&mut self, now: u64, need: impl Fn(Key) -> Option<i32>, saved: impl Fn(Key) -> bool) -> Vec<Key> {
        let mut out = vec![];
        self.busy.sort_by_key(|b| (b.0, b.1));
        while let Some(&(t, _, k)) = self.busy.first() {
            if t > now { break; }
            self.busy.remove(0);
            self.ready.insert(k);
            out.push(k);
        }
        let mut pri: Vec<(i32, u64, Key)> = vec![];
        let mut gone = vec![];
        for (&k, &s) in &self.queued {
            match need(k) { Some(d) => pri.push((d, s, k)), None => gone.push(k) }
        }
        for k in gone { self.queued.remove(&k); }
        pri.sort();
        let mut next = pri.into_iter();
        while (self.busy.len() as u32) < self.workers {
            let Some((_, _, k)) = next.next() else { break };
            self.queued.remove(&k);
            let new = self.fresh || !saved(k);
            if new { self.made.0 += 1; } else { self.made.1 += 1; }
            let lat = if new { self.gen_ticks } else { self.load_ticks };
            if lat == 0 { self.ready.insert(k); out.push(k); continue; }
            self.seq += 1;
            self.busy.push((now + lat as u64, self.seq, k));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The view of distance 4 against ChunkTrackingView.isWithinDistance by hand: the straight radius is 5 with the ring (4 without), corners cut.
    #[test]
    fn chunks094_view_is_vanillas_round_view() {
        let v = View { cx: 0, cz: 0, r: 4 };
        assert!(v.contains(5, 0) && v.contains(0, -5) && !v.contains(6, 0));
        assert!(v.contains(4, 4) && v.contains(5, 3) && !v.contains(5, 4));
        assert!(within(0, 0, 4, 4, 0, false) && !within(0, 0, 4, 5, 0, false));
        assert_eq!(v.chunks().len(), 109);
        // one chunk east: what leaves and what enters, in vanilla's x-then-z order
        let d = difference(Some(v), Some(View { cx: 1, cz: 0, r: 4 }));
        let added: Vec<_> = d.iter().filter(|e| e.0).map(|e| e.1).collect();
        let removed: Vec<_> = d.iter().filter(|e| !e.0).map(|e| e.1).collect();
        assert_eq!(added.len(), removed.len());
        assert!(added.iter().all(|c| c.0 >= 4) && removed.iter().all(|c| c.0 <= -3));
        assert_eq!(added.first(), Some(&(4, -5)));
        // from nothing: every chunk enters; far away: all leave first, then all enter
        assert_eq!(difference(None, Some(v)).len(), 109);
        let far = difference(Some(v), Some(View { cx: 100, cz: 0, r: 4 }));
        assert!(far[..109].iter().all(|e| !e.0) && far[109..].iter().all(|e| e.0));
    }

    /// PlayerChunkSender's start values and pacing: one batch of 9 (START_CHUNKS_PER_TICK) and nothing more until the client answers;
    /// then up to 10 unanswered batches at the client's rate, the quota capped at max(1, desired).
    #[test]
    fn chunks094_batch_sizes_and_pacing_follow_vanilla() {
        let mut s = ChunkSender::new(false);
        for x in -5..=5 { for z in -5..=5 { s.mark_pending((x, z)); } }
        assert_eq!((s.desired, s.unacked, s.max_unacked), (9.0, 0, 1));
        let b = s.next_batch((0, 0)).unwrap_or_default();
        assert_eq!(b.len(), 9);
        assert_eq!(b[0], (0, 0));
        assert_eq!(s.quota, 0.0);
        assert!(s.next_batch((0, 0)).is_none(), "one unacknowledged batch at most before the first answer");
        s.on_batch_received(2.5);
        assert_eq!((s.unacked, s.max_unacked, s.quota, s.desired), (0, 10, 1.0, 2.5));
        // quota 1 + 2.5 capped at 2.5: two chunks, 0.5 left; next tick 0.5 + 2.5 = 3.0 capped at 2.5: two again
        assert_eq!(s.next_batch((0, 0)).map(|b| b.len()), Some(2));
        assert_eq!(s.quota, 0.5);
        assert_eq!(s.next_batch((0, 0)).map(|b| b.len()), Some(2));
        // a slow client: 0.25 per tick: a chunk every fourth tick
        let mut t = ChunkSender::new(false);
        for x in 0..20 { t.mark_pending((x, 0)); }
        let _ = t.next_batch((0, 0));
        t.on_batch_received(0.25);
        let sent: Vec<usize> = (0..8).map(|_| t.next_batch((0, 0)).map_or(0, |b| b.len())).collect();
        assert_eq!(sent, vec![1, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(t.unacked, 2);
        // ten unanswered batches stop the sender; NaN answers count as the minimum
        let mut u = ChunkSender::new(false);
        for x in 0..100 { u.mark_pending((x, 0)); }
        let _ = u.next_batch((0, 0));
        u.on_batch_received(64.0);
        let mut n = 0;
        while u.next_batch((0, 0)).is_some() { n += 1; if n > 20 { break; } }
        // 64 a tick: a batch of 64, then the other 27 the next tick (the quota refills to 64 while batches are unanswered), then nothing pending
        assert_eq!((n, u.unacked), (2, 2));
        u.on_batch_received(f32::NAN);
        assert_eq!(u.desired, MIN_CHUNKS_PER_TICK);
        assert_eq!(ChunkSender::new(false).drop_chunk((1, 1), true), true);
        let mut w = ChunkSender::new(false);
        w.mark_pending((1, 1));
        assert!(!w.drop_chunk((1, 1), true), "a pending chunk is dropped without a forget packet");
    }

    /// Nearest first (ChunkPos.distanceSquared to the player's chunk), the farther ones left pending for the next batch.
    #[test]
    fn chunks094_nearest_first() {
        let mut s = ChunkSender::new(false);
        for c in [(5, 5), (0, 3), (1, 0), (-2, -2), (0, 0), (3, 0), (0, -1)] { s.mark_pending(c); }
        s.desired = 4.0;
        let b = s.next_batch((0, 0)).unwrap_or_default();
        assert_eq!(b, vec![(0, 0), (0, -1), (1, 0), (-2, -2)]);
        assert_eq!(s.pending_len(), 3);
        s.on_batch_received(64.0);
        let b = s.next_batch((5, 4)).unwrap_or_default();
        assert_eq!(b, vec![(5, 5), (3, 0), (0, 3)]);
        // with ten unacknowledged allowed, the rate decides: 10 batches of one at 1 per tick, then the eleventh waits
        let mut t = ChunkSender::new(false);
        for x in 0..30 { t.mark_pending((x, 0)); }
        t.desired = 1.0;
        let _ = t.next_batch((0, 0));
        t.on_batch_received(1.0);
        let n = (0..15).filter(|_| t.next_batch((0, 0)).is_some()).count();
        assert_eq!(n, 10);
    }

    /// The ack-driven rate: the faster the client says it is, the more chunks per tick (7 000 000 / ns per chunk, ChunkBatchSizeCalculator).
    #[test]
    fn chunks094_ack_driven_rate() {
        // every batch answered before the next tick: the answer puts the quota back to 1 (nothing unanswered), the tick adds `desired`
        // capped at max(1, desired): floor(min(1 + d, max(1, d))) chunks a tick
        let rate = |desired: f32| {
            let mut s = ChunkSender::new(false);
            for x in 0..5000 { s.mark_pending((x % 100, x / 100)); }
            let _ = s.next_batch((0, 0));
            s.on_batch_received(desired);
            let mut sent = 0;
            for _ in 0..40 {
                if let Some(b) = s.next_batch((0, 0)) { sent += b.len(); s.on_batch_received(desired); }
            }
            sent
        };
        assert_eq!(rate(7.0e6 / 2.0e6), 120);   // the start estimate (2 ms a chunk): 3.5 a tick -> 3
        assert_eq!(rate(7.0e6 / 0.5e6), 560);   // quiet's client: 14 a tick
        assert_eq!(rate(0.5), 40);
        assert_eq!(rate(1000.0), 40 * 64);
        // answers that come later: unanswered batches keep the quota running at the client's rate (0.5 a tick: a chunk every other tick)
        let mut s = ChunkSender::new(false);
        for x in 0..100 { s.mark_pending((x, 0)); }
        let _ = s.next_batch((0, 0));
        s.on_batch_received(0.5);
        let n: usize = (0..40).map(|_| s.next_batch((0, 0)).map_or(0, |b| b.len())).sum();
        assert_eq!((n, s.unacked), (10, 10));
    }

    fn view_need(views: &[View]) -> impl Fn(Key) -> Option<i32> + '_ {
        move |k: Key| views.iter().filter(|v| v.contains(k.1, k.2)).map(|v| (k.1 - v.cx).abs().max((k.2 - v.cz).abs())).min()
    }

    /// A chunk under generation arrives after the profile's latency; one worker works off the queue nearest first; saved chunks take
    /// the load latency unless the profile counts them as fresh.
    #[test]
    fn chunks094_chunk_under_generation_arrives_after_latency() {
        let mut p = SimProfile::loaded();
        p.view = Some(2);
        p.gen_ticks = 4;
        let mut l = Loader::new(&p);
        let v = [View { cx: 0, cz: 0, r: 2 }];
        for c in [(2, 0), (0, 0), (1, 0)] { l.request((0, c.0, c.1)); }
        let mut when = vec![];
        for now in 0..20u64 {
            for k in l.tick(now, view_need(&v), |_| false) { when.push((now, (k.1, k.2))); }
        }
        assert_eq!(when, vec![(4, (0, 0)), (8, (1, 0)), (12, (2, 0))]);
        assert!(l.is_ready((0, 1, 0)));
        // a request nobody needs any more is dropped before it starts
        l.request((0, 50, 50));
        assert_eq!(l.tick(20, view_need(&v), |_| false), vec![]);
        assert_eq!(l.queued(), 0);
        // saved chunks with fresh off: the load latency
        let mut q = SimProfile::quiet();
        q.fresh = false;
        q.load_ticks = 2;
        q.gen_ticks = 7;
        let mut m = Loader::new(&q);
        m.request((0, 0, 0));
        m.request((0, 1, 0));
        let mut got = vec![];
        for now in 0..20u64 { for k in m.tick(now, view_need(&v), |k| k.1 == 0) { got.push((now, k.1)); } }
        assert_eq!(got, vec![(2, 0), (9, 1)]);
        assert_eq!(m.made, (1, 1));
        // latency 0: ready in the tick it is requested, no worker limit
        let mut z = SimProfile::quiet();
        z.gen_ticks = 0;
        let mut n = Loader::new(&z);
        for x in -1..=1 { n.request((0, x, 0)); }
        assert_eq!(n.tick(0, view_need(&v), |_| false).len(), 3);
    }

    /// The whole path (view -> loader -> sender -> batches) twice with the same profile: the same arrival ticks; a different profile:
    /// different ones. A player walking east one chunk every 20 ticks.
    #[test]
    fn chunks094_same_profile_same_arrival_ticks() {
        fn run(p: &SimProfile) -> Vec<(u64, i32, i32)> {
            let mut l = Loader::new(p);
            let mut s = ChunkSender::new(false);
            let r = p.view.unwrap_or(4);
            let mut view: Option<View> = None;
            let mut got = vec![];
            for now in 0..400u64 {
                let v = View { cx: (now / 20) as i32, cz: 0, r };
                for (add, c) in difference(view, Some(v)) {
                    if add { if l.is_ready((0, c.0, c.1)) { s.mark_pending(c); } else { l.request((0, c.0, c.1)); } } else { s.drop_chunk(c, true); }
                }
                view = Some(v);
                let vs = [v];
                for k in l.tick(now, view_need(&vs), |_| false) { if v.contains(k.1, k.2) { s.mark_pending((k.1, k.2)); } }
                if let Some(b) = s.next_batch((v.cx, v.cz)) {
                    for c in &b { got.push((now, c.0, c.1)); }
                    // the client's answer with the profile's processing time, as net/mod.rs computes it in the simulation
                    s.on_batch_received((7.0e6 / p.client_chunk_ns) as f32);
                }
            }
            got
        }
        let (q, l) = (SimProfile::quiet(), SimProfile::loaded());
        assert_eq!(run(&q), run(&q));
        assert_eq!(run(&l), run(&l));
        assert_ne!(run(&q), run(&l));
        // loaded: 12 ticks a chunk on one worker: at most a chunk every 12 ticks, and the walk outruns it
        let lr = run(&l);
        assert!(lr.len() <= 34, "{}", lr.len());
        assert!(run(&q).len() > lr.len());
    }

    #[test]
    fn chunks094_profiles_parse() {
        assert_eq!(SimProfile::parse("quiet"), Ok(SimProfile::quiet()));
        assert_eq!(SimProfile::parse("loaded"), Ok(SimProfile::loaded()));
        let p = SimProfile::parse("# a test\nbase = loaded\nname = x\ngen_ticks = 9\nworkers=3\nfresh = false\nclient_chunk_ns = 1e6\nview = default\n");
        let p = p.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((p.name.as_str(), p.gen_ticks, p.load_ticks, p.workers, p.fresh, p.client_chunk_ns, p.view), ("x", 9, 12, 3, false, 1e6, None));
        assert!(SimProfile::parse("workers = 0").is_err());
        assert!(SimProfile::parse("speed = 3").is_err());
        assert!(SimProfile::parse("gen_ticks = -1").is_err());
    }
}
