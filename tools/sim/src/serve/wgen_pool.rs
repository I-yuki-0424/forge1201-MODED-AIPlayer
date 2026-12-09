//! Unit W8: the CARVERS stage of the server's generation on worker threads (vanilla's ChunkMap runs each chunk's status tasks on its
//! worldgen worker threads). A chunk at CARVERS (NOISE, SURFACE, CARVERS with its Beardifier input) is a pure function of the seed, the
//! settings, the chunk and its beard, so a worker's copy of the generator (its own WorldGen: the biome lookup's cache is not shared)
//! makes the same blocks, marks and carving mask as the decorator's `ensure`. The tick hands the chunks a batch will need to the
//! workers, plus the next ring around the players (made ahead, while the tick goes on), and takes the results in its own order: what
//! the level gets does not depend on the threads' timing. SIM_GEN_THREADS (default: the machine's parallelism - 1, at most 4; 0 = none).
use super::Gen;
use crate::wg::chunk::Beard;
use crate::wg::feature::region::FChunk;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

type Done = ((i32, i32), Result<(crate::wg::surface::Proto, Vec<bool>, Vec<(i32, i32, i32)>), String>);

pub struct Pool {
    jobs: Sender<((i32, i32), Beard)>,
    done: Receiver<Done>,
    /// asked and not yet taken; results that arrived before they were needed
    asked: HashSet<(i32, i32)>,
    ready: HashMap<(i32, i32), Done>,
}

pub fn threads() -> usize {
    std::env::var("SIM_GEN_THREADS").ok().and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()).saturating_sub(1).min(4))
}

impl Pool {
    /// `n` workers, each with its own generator for (seed, dimension, settings); None without threads.
    pub fn new(n: usize, seed: i64, dim: &'static str, settings: String) -> Option<Pool> {
        if n == 0 { return None; }
        let (jt, jr) = channel::<((i32, i32), Beard)>();
        let (dt, dr) = channel::<Done>();
        let jr = Arc::new(Mutex::new(jr));
        for _ in 0..n {
            let (jr, dt, settings) = (jr.clone(), dt.clone(), settings.clone());
            let ok = std::thread::Builder::new().name("wgen".into()).spawn(move || {
                let wg = crate::wg::WorldGen::new(seed, dim, Some(&settings));
                loop {
                    let job = match jr.lock() { Ok(r) => r.recv(), Err(_) => return };
                    let Ok((c, beard)) = job else { return };
                    let out = match &wg { Ok(wg) => Ok(wg.generate_carved_post(c.0, c.1, beard)), Err(e) => Err(e.clone()) };
                    if dt.send((c, out)).is_err() { return; }
                }
            });
            if ok.is_err() { return None; }
        }
        Some(Pool { jobs: jt, done: dr, asked: HashSet::new(), ready: HashMap::new() })
    }
    /// Hands chunk `c` with its beard to the workers (once).
    pub fn ask(&mut self, c: (i32, i32), beard: Beard) -> bool {
        if self.asked.contains(&c) || self.ready.contains_key(&c) { return true; }
        if self.jobs.send((c, beard)).is_err() { return false; }
        self.asked.insert(c);
        true
    }
    pub fn has(&self, c: (i32, i32)) -> bool { self.asked.contains(&c) || self.ready.contains_key(&c) }
    /// The result for `c`, waiting for it when it was asked; None when it was never asked or a worker failed.
    pub fn take(&mut self, c: (i32, i32)) -> Option<Done> {
        if let Some(d) = self.ready.remove(&c) { return Some(d); }
        if !self.asked.contains(&c) { return None; }
        while let Ok(d) = self.done.recv() {
            self.asked.remove(&d.0);
            if d.0 == c { return Some(d); }
            self.ready.insert(d.0, d);
        }
        None
    }
}

impl Gen {
    /// Hands the CARVERS chunks of `chunks` the decorator does not hold yet to the workers (with the beards the decorator holds).
    pub(super) fn ask_carvers(&mut self, chunks: &[(i32, i32)]) {
        let (Some(pool), Some(dec)) = (self.pool.as_mut(), self.dec.as_ref()) else { return };
        for &c in chunks {
            if dec.w.chunks.contains_key(&c) || pool.has(c) || dec.cache.as_ref().is_some_and(|k| k.has(c)) { continue; }   // unit speed: a cached one is read by `ensure`
            if !pool.ask(c, dec.beards.get(&c).cloned().unwrap_or_default()) { return; }
        }
    }
    /// The asked chunks of `chunks` into the decorator, in the given order, at the point where its `ensure` would make them (what a
    /// decoration sees two chunks away depends on which chunks exist, so none is put in earlier). One the workers did not make is left
    /// to `ensure` (the same result).
    pub(super) fn carvers_on_workers(&mut self, chunks: &[(i32, i32)]) {
        let (Some(pool), Some(dec)) = (self.pool.as_mut(), self.dec.as_mut()) else { return };
        for &c in chunks {
            if dec.w.chunks.contains_key(&c) { continue; }
            let Some((_, Ok((p, mask, post)))) = pool.take(c) else { continue };
            let mut f = FChunk::from_proto(&p, mask);
            for (x, y, z) in post { f.mark_post(x, y, z); }
            if let Some(k) = &dec.cache { k.put(&f, &dec.beards.get(&c).cloned().unwrap_or_default()); }   // unit speed (wg/gcache.rs)
            dec.w.chunks.insert(c, f);
        }
    }
}

impl super::Server {
    /// After the tick's batch: the missing chunks within the generation radius + 2 of the players (the CARVERS ring the next FULL chunks'
    /// decoration needs) asked of the workers, nearest first, with their beards (the same as the batch would compute).
    pub(super) fn w8_prefetch(&mut self, centres: &[(i32, i32)], r: i32) {
        let Some(mut g) = self.wgen.take() else { return };
        if g.pool.is_some() {
            let grows = self.w10_grows();
            let t = &self.s.tile;
            let missing = |c: (i32, i32)| (grows || t.in_window(c.0, c.1)) && !t.has(c.0, c.1);   // unit W10
            let mut list: Vec<(i32, (i32, i32))> = vec![];
            for &(cx, cz) in centres { for z in cz - r - 2..=cz + r + 2 { for x in cx - r - 2..=cx + r + 2 {
                if !missing((x, z)) || list.iter().any(|e| e.1 == (x, z)) { continue; }
                list.push((centres.iter().map(|&(a, b)| (x - a).abs().max((z - b).abs())).min().unwrap_or(0), (x, z)));
            } } }
            list.sort_by_key(|e| (e.0, e.1 .1, e.1 .0));
            let features = g.features;
            let mut ask = vec![];
            if let (Some(pool), Some(dec)) = (g.pool.as_ref(), g.dec.as_mut()) {
                for (_, c) in list {
                    if dec.w.chunks.contains_key(&c) || pool.has(c) { continue; }
                    if features && !dec.beards.contains_key(&c) { if let Some(pl) = dec.structures.as_ref() { let b = pl.st.beard(c.0, c.1); dec.beards.insert(c, b); } }
                    ask.push(c);
                }
            }
            g.ask_carvers(&ask);
        }
        self.wgen = Some(g);
    }
}
