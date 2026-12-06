//! One game tick of the level in vanilla 1.21.1's order (ServerLevel.tick), and the scheduled-tick queues it drains (LevelTicks). Used by
//! `Sim::advance` and, step by step, by the test server (serve/mod.rs `Server::tick`), which handles what a step leaves for it (drops,
//! dispensers, the block entities it owns) before the next step runs, at the moment vanilla does it.
//!
//! Order of one tick (ServerLevel.tick:328-426): handlingTick on; tickTime (gameTime + 1); block ticks, then fluid ticks (two LevelTicks,
//! each collected first and then run, at most 65,536 a tick; one subTickOrder counter for both, LevelAccessor.createTick); raids (none);
//! the chunk source: random ticks (ticking.rs: ServerChunkCache.tickChunks -> ServerLevel.tickChunk, when `rt.on`), then PoiManager.tick; block events
//! (runBlockEvents, a linked set drained until empty); handlingTick off; entities (falling blocks, then the item entities one by one: an
//! item whose move ends in a hopper comes back to the caller as Step::Inside for HopperBlock.entityInside); block entities
//! (Level.tickBlockEntities: the tickers added since the last phase first, then one list in insertion order). Players tick after the
//! level (ServerGamePacketListenerImpl.tick -> ServerPlayer.doTick), in the server.
//!
//! Not modelled here: world border, weather, the sleep skip, raids, spawning, ticket-based chunk ticking for scheduled ticks (every loaded
//! cell ticks: LevelTicks.tickCheck is always true; random ticks follow the players, ticking.rs).
use crate::sim::Sim;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};
use std::hash::Hash;

pub type P = [i32; 3];
/// ScheduledTick in DRAIN_ORDER: (triggerTick, priority, subTickOrder, pos, type).
type Tick<K> = (i64, i8, u64, P, K);

/// LevelTicks<T> with its per-chunk LevelChunkTicks: the waiting ticks (one per position and type), the ones collected for this tick.
pub struct LevelTicks<K> {
    chunks: HashMap<(i32, i32), BTreeSet<Tick<K>>>,
    pending: HashSet<(P, K)>,
    run: VecDeque<(P, K)>, run_set: HashSet<(P, K)>,
}
impl<K> Default for LevelTicks<K> {
    fn default() -> Self { LevelTicks { chunks: HashMap::new(), pending: HashSet::new(), run: VecDeque::new(), run_set: HashSet::new() } }
}
impl<K: Copy + Eq + Hash + Ord> LevelTicks<K> {
    /// LevelChunkTicks.schedule: dropped while a tick of the same position and type waits (ticksPerPosition).
    pub fn schedule(&mut self, p: P, k: K, trigger: i64, prio: i8, sub: u64) -> bool {
        if !self.pending.insert((p, k)) { return false; }
        self.chunks.entry((p[0] >> 4, p[2] >> 4)).or_default().insert((trigger, prio, sub, p, k));
        true
    }
    /// The waiting ticks of a chunk as LevelChunkTicks.save lists them (unit SV): (triggerTick, priority, pos, type) in drain order.
    pub fn of_chunk(&self, cx: i32, cz: i32) -> Vec<(i64, i8, P, K)> { self.chunks.get(&(cx, cz)).map_or(vec![], |c| c.iter().map(|t| (t.0, t.1, t.3, t.4)).collect()) }
    /// Unit W10: the waiting ticks of a chunk that left the level (saved with it).
    pub fn drop_chunk(&mut self, cx: i32, cz: i32) {
        let Some(q) = self.chunks.remove(&(cx, cz)) else { return };
        for t in q { self.pending.remove(&(t.3, t.4)); }
    }
    /// LevelTicks.hasScheduledTick: waiting (not the ones collected for this tick).
    pub fn has_scheduled(&self, p: P, k: K) -> bool { self.pending.contains(&(p, k)) }
    /// LevelTicks.willTickThisTick: collected and not yet run.
    pub fn will_tick(&self, p: P, k: K) -> bool { self.run_set.contains(&(p, k)) }
    /// LevelTicks.count: the waiting ticks.
    pub fn count(&self) -> usize { self.pending.len() }
    /// The earliest trigger time of a waiting tick.
    pub fn next_due(&self) -> Option<i64> { self.chunks.values().filter_map(|c| c.first().map(|t| t.0)).min() }
    /// LevelTicks.collectTicks (sortContainersToTick, drainContainers, drainFromCurrentContainer): the chunks whose first tick is due, merged
    /// by the INTRA_TICK_DRAIN_ORDER (priority, subTickOrder) of their heads; a chunk keeps giving ticks while its next one is due and comes
    /// before the next chunk's head. At most `max` ticks.
    pub fn collect(&mut self, now: i64, max: usize) {
        let mut heap: BinaryHeap<Reverse<(i8, u64, (i32, i32))>> = self.chunks.iter().filter_map(|(c, q)| q.first().filter(|t| t.0 <= now).map(|t| Reverse((t.1, t.2, *c)))).collect();
        let mut out: Vec<Tick<K>> = vec![];
        while self.run.len() + out.len() < max {
            let Some(Reverse((_, _, ck))) = heap.pop() else { break };
            let other = heap.peek().map(|Reverse((pr, sb, _))| (*pr, *sb));
            let Some(q) = self.chunks.get_mut(&ck) else { continue };
            if let Some(t) = q.pop_first() { out.push(t); }
            while self.run.len() + out.len() < max {
                match q.first() { Some(h) if h.0 <= now && other.map_or(true, |o| (h.1, h.2) < o) => { if let Some(t) = q.pop_first() { out.push(t); } } _ => break }
            }
            let head = q.first().map(|h| (h.0, h.1, h.2));
            match head {
                Some((tr, pr, sb)) if tr <= now && self.run.len() + out.len() < max => heap.push(Reverse((pr, sb, ck))),
                None => { self.chunks.remove(&ck); }
                _ => {}
            }
        }
        for (_, _, _, p, k) in out { self.pending.remove(&(p, k)); self.run.push_back((p, k)); self.run_set.insert((p, k)); }
    }
    /// LevelTicks.runCollectedTicks: the next collected tick (gone from willTickThisTick before it runs).
    pub fn next(&mut self) -> Option<(P, K)> { let x = self.run.pop_front()?; self.run_set.remove(&x); Some(x) }
    /// LevelTicks.copyAreaFrom (CloneCommands): every tick waiting in the box lo..=hi again at `off` from it, same trigger and priority, its
    /// subTickOrder moved past the area's largest (sub - min + max + 1).
    pub fn copy_area(&mut self, lo: P, hi: P, off: P) {
        let inside = |p: &P| (0..3).all(|k| lo[k] <= p[k] && p[k] <= hi[k]);
        let ticks: Vec<Tick<K>> = self.chunks.values().flat_map(|q| q.iter().filter(|t| inside(&t.3)).copied()).collect();
        let (Some(min), Some(max)) = (ticks.iter().map(|t| t.2).min(), ticks.iter().map(|t| t.2).max()) else { return };
        for (tr, pr, sb, p, k) in ticks { self.schedule([p[0] + off[0], p[1] + off[1], p[2] + off[2]], k, tr, pr, sb - min + max + 1); }
    }
}

/// Where the level is within its tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase { #[default] Idle, BlockTicks, FluidTicks, RandomTicks, BlockEvents, Entities, Items, BlockEntities }
/// What one step did: ran something of the level's own, reached a block-entity ticker the caller owns (furnaces, hoppers ...: their
/// state lives in the server), or stopped an item entity's tick inside hopper cells (`fl.inside`: the caller runs entityInside).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step { Ran, Ticker(P), Inside(u32),
    /// NaturalSpawner.createState (before the chunk loop) and spawnForChunk of one chunk, for the server (serve/mob/spawn.rs).
    SpawnState, Spawn(i32, i32),
    /// The server's entities of the entity phase: mobs, arrows, primed TNT (serve/mob).
    Mobs,
    /// ServerChunkCache.tickChunks' custom spawners after the chunk loop (serve/mob/phantom.rs).
    Custom,
    /// ServerLevel.tickChunk's thunder hit: the random position for findLightningTargetAround (serve/mob/lightning.rs, unit U9).
    Thunder(P) }

/// ServerLevel.tick up to the scheduled ticks: handlingTick = true, tickTime (gameTime + 1), the block ticks collected.
pub fn begin(s: &mut Sim) {
    // ThreadedLevelLightEngine.runUpdate between ticks (tryScheduleUpdate from the server's task polling): the light of the last tick's changes
    if s.rt.on { crate::light::run(s); }
    s.rs.time = s.rs.time.max(s.tick) + 1;
    s.rs.handling = true;
    s.rs.count_events = 0;
    s.rs.phase = Phase::BlockTicks;
    let t = s.rs.time;
    s.rs.ticks.collect(t, crate::redstone::MAX_TICKS);
}
/// The next step of the tick begun by `begin`; None when the tick is over.
pub fn next(s: &mut Sim) -> Option<Step> {
    loop {
        match s.rs.phase {
            Phase::Idle => return None,
            // ServerLevel.tickBlock: only if the cell still holds that block
            Phase::BlockTicks => {
                if let Some((p, ty)) = s.rs.ticks.next() { crate::redstone::tick_scheduled(s, p, ty); return Some(Step::Ran); }
                s.rs.phase = Phase::FluidTicks;
                let t = s.rs.time;
                s.fl.ticks.collect(t, crate::redstone::MAX_TICKS);
            }
            // ServerLevel.tickFluid: only if the cell still holds that fluid
            Phase::FluidTicks => {
                if let Some((p, ty)) = s.fl.ticks.next() { crate::fluid::tick_scheduled(s, p, ty); return Some(Step::Ran); }
                s.rs.phase = Phase::RandomTicks;
            }
            // ServerChunkCache.tickChunks -> ServerLevel.tickChunk (lightning, ice and snow, random ticks): ticking.rs
            Phase::RandomTicks => {
                if !s.rt.on { crate::poi::tick(s); s.rs.phase = Phase::BlockEvents; continue; }
                if s.rs.chunks_started.is_none() {
                    s.rs.chunks_started = Some(());
                    // ServerChunkCache.tickChunks: NaturalSpawner.createState, then the shuffle
                    crate::ticking::chunks_begin(s);
                    if s.rt.spawning { return Some(Step::SpawnState); }
                }
                match crate::ticking::chunks_next(s) {
                    Some((cx, cz, true)) => return Some(Step::Spawn(cx, cz)),
                    Some(_) => { if let Some(p) = s.rt.wx.strike.take() { return Some(Step::Thunder(p)); } return Some(Step::Ran) }
                    // then ServerChunkCache.tick's "unload" step: ChunkMap.tick -> PoiManager.tick, before the block events
                    None => {
                        if s.rt.spawning && !s.rs.custom_done { s.rs.custom_done = true; return Some(Step::Custom); }
                        s.rs.custom_done = false;
                        s.rs.chunks_started = None; crate::poi::tick(s); s.rs.phase = Phase::BlockEvents;
                    }
                }
            }
            // ServerLevel.runBlockEvents, still inside handlingTick
            Phase::BlockEvents => {
                if crate::redstone::run_block_event(s) { return Some(Step::Ran); }
                s.rs.handling = false;
                s.rs.phase = Phase::Entities;
                // EntityTickList.forEach iterates the list as the phase began: an item a mob, a TNT or a falling block makes now waits a tick
                crate::fluid::items_begin(s);
            }
            // entityTickList.forEach -> tickNonPassenger: falling blocks, item entities
            Phase::Entities => {
                if s.rt.spawning && !s.rs.mobs_done { s.rs.mobs_done = true; return Some(Step::Mobs); }
                s.rs.mobs_done = false;
                // falling blocks: FallingBlockEntity.tick (gravity.rs) with the level's rules, else the RL rules' dug-column timestamps
                if s.rt.on { crate::gravity::tick_entities(s); } else { let t = s.rs.time; s.gravity_until(t); }
                s.rs.phase = Phase::Items;
            }
            // the item entities, one by one (fluid.rs); a move that ends in a hopper comes back as Step::Inside (HopperBlock.entityInside)
            Phase::Items => {
                if s.fluids { if let Some(id) = crate::fluid::items_next(s) { return Some(Step::Inside(id)); } }
                s.rs.phase = Phase::BlockEntities;
                crate::redstone::tickers_begin(s);
                return Some(Step::Ran);
            }
            // Level.tickBlockEntities
            Phase::BlockEntities => {
                match crate::redstone::tickers_next(s) {
                    Some(st) => return Some(st),
                    None => { crate::redstone::tickers_end(s); s.rs.phase = Phase::Idle; return None; }
                }
            }
        }
    }
}
/// One whole tick, with nothing for a caller to handle (Sim::advance: drops and dispensers stay in `rs.out`, foreign tickers are skipped).
pub fn tick(s: &mut Sim) { begin(s); while next(s).is_some() {} }

#[cfg(test)]
mod tests {
    use super::*;
    /// LevelTicks.collectTicks merges the chunks by the (priority, subTickOrder) of their first due tick, not by trigger time: an overdue
    /// tick of one chunk runs after a due EXTREMELY_HIGH tick of another; a chunk keeps giving ticks while its next one comes first.
    #[test]
    fn collected_ticks_merge_chunks_by_priority_and_sub_tick() {
        let mut t: LevelTicks<u16> = LevelTicks::default();
        let (a, a2, b, b2) = ([0, 0, 0], [1, 0, 0], [16, 0, 0], [17, 0, 0]);
        t.schedule(a, 1, 5, 0, 1);                                            // chunk A: overdue, NORMAL
        t.schedule(b2, 1, 10, 0, 2);                                          // chunk B: due, NORMAL
        t.schedule(a2, 1, 10, -1, 5);                                         // chunk A: due, HIGH
        t.schedule(b, 1, 10, -3, 6);                                          // chunk B: due, EXTREMELY_HIGH
        t.schedule(b, 2, 11, -3, 7);                                          // not due yet
        assert!(!t.schedule(a, 1, 3, -3, 8), "one per position and type while it waits");
        t.collect(10, 65536);
        assert!(t.will_tick(b, 1) && !t.has_scheduled(b, 1) && t.has_scheduled(b, 2));
        let order: Vec<P> = std::iter::from_fn(|| t.next().map(|x| x.0)).collect();
        assert_eq!(order, vec![b, a, a2, b2]);
        assert_eq!(t.count(), 1);
        // the cap: two ticks at most
        let mut t: LevelTicks<u16> = LevelTicks::default();
        for (i, p) in [a, a2, b].iter().enumerate() { t.schedule(*p, 1, 1, 0, i as u64); }
        t.collect(1, 2);
        assert_eq!((std::iter::from_fn(|| t.next()).count(), t.count()), (2, 1));
    }
}
