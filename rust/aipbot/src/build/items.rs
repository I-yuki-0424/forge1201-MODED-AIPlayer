//! Port of src/build/items.js: the crew's item entities on the site (TASK-20261125-081). Every dropped stack that appears near the build
//! gets a cause at its spawn, told apart by what the crew did in the moment before:
//!   toss     a bot threw it (the pool's hand-over when the bot is a giver of an open request, else rubble or a full pack's spill)
//!   dig      a bot dug the cell it lies in and the drop did not go into the pack (a full pack)
//!   death    a dead bot's pack
//!   popped   a block of the site turned into air without a dig of the crew (lost its support, washed away, moved by a piston)
//!   unknown  none of these
//! and an end: picked up (by whom), despawned (gone after about five minutes on the ground) or gone early (merged, burnt, out of sight).
//! One registry per job, fed by every bot of the crew (they see the same entity ids). `ground()` and `despawned()` feed the material ledger.
//!
//! The JS `attach(name, bot, hooks)` listened to mineflayer's events and wrapped `bot.dig` / `toss` / `tossStack`; here the build's drive
//! calls the feed methods from the bot's client state: [`ItemWatch::spawn`] (entitySpawn of an item), [`ItemWatch::seen`] (the entity's
//! metadata and position as that bot sees them: `r.ent` is the first seer's entity object, whose `getDroppedItem()` the JS reads live),
//! [`ItemWatch::lost`] (entityGone), [`ItemWatch::collected`] (playerCollect), [`ItemWatch::dug`] (before a dig), [`ItemWatch::tossed`]
//! (before a toss), [`ItemWatch::block`] (a block update of a cell inside the box: the caller checks `t.inside`), [`ItemWatch::refresh`]
//! (the drive's 900 ms sampler). A death is the job's `drops` list, handed to `spawn` (the JS read `job.drops` there). The clock is injected.

use crate::build::ledger::Clock;
use crate::work::js::{hypot, hypot3, num_str};
use crate::work::ordmap::{bump, Counts, OrdMap};
use std::collections::HashSet;
use std::sync::Arc;

/// An item entity lives 6000 ticks (five minutes) on the ground; gone after this long without a pickup it despawned.
pub const DESPAWN_MS: f64 = 280000.0;
/// Around the box: the foot of a fall, the chest beside the site.
pub const MARGIN: f64 = 24.0;

/// A log line sink (`job.log`).
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

fn key(x: i64, y: i64, z: i64) -> String {
    format!("{x},{y},{z}")
}
fn floor(v: f64) -> i64 {
    v.floor() as i64
}
/// `/air$/`
fn ends_air(s: &str) -> bool {
    s.ends_with("air")
}

/// `job.t.box`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiteBox {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub sx: f64,
    pub sy: f64,
    pub sz: f64,
}

/// One of `job.drops` as the cause reads it: where a crew member died and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Death {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub at: f64,
    pub by: String,
}

/// `{ by, at, x, y, z, why }`
#[derive(Clone, Debug, PartialEq)]
pub struct Toss {
    pub by: String,
    pub at: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub why: String,
}
/// `{ by, at, free }`
#[derive(Clone, Debug, PartialEq)]
pub struct Dig {
    pub by: String,
    pub at: f64,
    pub free: f64,
}
/// `{ old, now, at }`: a block of the box that turned into air.
#[derive(Clone, Debug, PartialEq)]
pub struct Gone {
    pub old: String,
    pub now: String,
    pub at: f64,
}

/// Why an item entity is there (`{cause, by, detail}`; absent fields are None).
#[derive(Clone, Debug, PartialEq)]
pub struct Cause {
    pub cause: &'static str,
    pub by: Option<String>,
    pub detail: Option<String>,
}

/// `r.ent`: the first seer's entity, as that bot sees it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Ent {
    /// the bot whose entity object it is
    pub of: String,
    pub pos: [f64; 3],
    /// `getDroppedItem()`: name and count (None: no metadata yet)
    pub item: Option<(String, f64)>,
}

/// One item entity: `{ id, at, pos, item, count, cause, by, detail, seers, fate, fateBy, ent }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub id: String,
    pub at: f64,
    pub pos: [i64; 3],
    pub item: Option<String>,
    pub count: f64,
    pub cause: Cause,
    /// a JS Set: insertion order
    pub seers: Vec<String>,
    /// picked | despawned | early
    pub fate: Option<&'static str>,
    pub fate_by: Option<String>,
    pub ent: Option<Ent>,
}

/// `{ spawned: {cause: n}, picked: {crew: n, other: n}, despawned: n, early: n }`
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ItemStats {
    pub spawned: Counts,
    pub picked_crew: f64,
    pub picked_other: f64,
    pub despawned: f64,
    pub early: f64,
}

/// `summary()`'s entry: the stats plus what lies on the ground now.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub stats: ItemStats,
    pub ground: f64,
}

pub struct ItemWatch {
    now: Clock,
    log: Log,
    /// `job.t.box` (None: everything is near)
    pub box_: Option<SiteBox>,
    /// `job.t.items`: the items the blueprint builds with
    pub items: HashSet<String>,
    /// entity id -> record
    pub recs: OrdMap<String, Rec>,
    pub tosses: std::collections::VecDeque<Toss>,
    /// cell key -> dig
    pub digs: OrdMap<String, Dig>,
    /// cell key -> a block of the box that turned into air
    pub gone: OrdMap<String, Gone>,
    pub by_item: OrdMap<String, ItemStats>,
    pub logged: u32,
}

impl ItemWatch {
    pub fn new(box_: Option<SiteBox>, items: HashSet<String>, now: Clock, log: Log) -> ItemWatch {
        ItemWatch {
            now,
            log,
            box_,
            items,
            recs: OrdMap::new(),
            tosses: std::collections::VecDeque::new(),
            digs: OrdMap::new(),
            gone: OrdMap::new(),
            by_item: OrdMap::new(),
            logged: 0,
        }
    }

    fn t(&self) -> f64 {
        (self.now)()
    }

    /// `near(p)`: around the box (MARGIN, and 40 more below).
    pub fn near(&self, p: [f64; 3]) -> bool {
        let Some(b) = self.box_ else {
            return true;
        };
        p[0] >= b.x - MARGIN
            && p[0] <= b.x + b.sx + MARGIN
            && p[2] >= b.z - MARGIN
            && p[2] <= b.z + b.sz + MARGIN
            && p[1] >= b.y - MARGIN - 40.0
            && p[1] <= b.y + b.sy + MARGIN
    }
    /// `_it(item)`: the item's stats, made on first use.
    fn it(&mut self, item: &str, f: impl FnOnce(&mut ItemStats)) {
        let k = item.to_string();
        match self.by_item.get_mut(&k) {
            Some(s) => f(s),
            None => {
                let mut s = ItemStats::default();
                f(&mut s);
                self.by_item.set(k, s);
            }
        }
    }

    /// A bot threw something (bot.toss / tossStack): `why` hand-over or drop. `pos`: the bot's position + 1.3 up.
    pub fn tossed(&mut self, by: &str, pos: [f64; 3], why: &str) {
        let t = self.t();
        self.tosses.push_back(Toss {
            by: by.to_string(),
            at: t,
            x: pos[0],
            y: pos[1],
            z: pos[2],
            why: why.to_string(),
        });
        while self.tosses.front().is_some_and(|s| t - s.at > 10000.0) {
            self.tosses.pop_front();
        }
    }
    /// A bot of the crew digs cell c with `free` empty slots in its pack.
    pub fn dug(&mut self, by: &str, c: [i64; 3], free: f64) {
        let at = self.t();
        self.digs.set(
            key(c[0], c[1], c[2]),
            Dig {
                by: by.to_string(),
                at,
                free,
            },
        );
        if self.digs.len() > 4000 {
            let t = self.t();
            let old: Vec<String> = self
                .digs
                .iter()
                .filter(|(_, d)| t - d.at > 10000.0)
                .map(|(k, _)| k.clone())
                .collect();
            for k in old {
                self.digs.delete(&k);
            }
        }
    }
    /// A block update: a cell of the box that had a block and has none now (`old` / `new`: the names, None when the JS had none).
    pub fn block(&mut self, c: [i64; 3], old: Option<&str>, new: Option<&str>) {
        let Some(old) = old.filter(|o| !o.is_empty()) else {
            return;
        };
        if Some(old) == new {
            return;
        }
        let nn = new.unwrap_or("");
        if !ends_air(nn) && new != Some("water") && new != Some("moving_piston") {
            return;
        }
        if ends_air(old) {
            return;
        }
        let at = self.t();
        self.gone.set(
            key(c[0], c[1], c[2]),
            Gone {
                old: old.to_string(),
                now: nn.to_string(),
                at,
            },
        );
        if self.gone.len() > 4000 {
            let t = self.t();
            let old: Vec<String> = self
                .gone
                .iter()
                .filter(|(_, g)| t - g.at > 10000.0)
                .map(|(k, _)| k.clone())
                .collect();
            for k in old {
                self.gone.delete(&k);
            }
        }
    }

    /// Why an item entity that appeared at p at time t is there (`t` None: now). `drops`: the job's dead bots' packs.
    pub fn cause(&self, p: [f64; 3], t: Option<f64>, drops: &[Death]) -> Cause {
        let t = t.unwrap_or_else(|| self.t());
        let f = [floor(p[0]), floor(p[1]), floor(p[2])];
        for d in drops {
            if (t - d.at).abs() < 3000.0
                && hypot(d.x - f[0] as f64, d.z - f[2] as f64) <= 3.0
                && (d.y - f[1] as f64).abs() <= 3.0
            {
                return Cause {
                    cause: "death",
                    by: Some(d.by.clone()),
                    detail: None,
                };
            }
        }
        let mut toss: Option<(&Toss, f64)> = None;
        for s in &self.tosses {
            if t - s.at > 2500.0 || t < s.at - 500.0 {
                continue;
            }
            let dd = hypot3(s.x - p[0], s.y - p[1], s.z - p[2]);
            let closer = match toss {
                None => true,
                Some((_, d)) => dd < d,
            };
            if dd < 4.0 && closer {
                toss = Some((s, dd));
            }
        }
        if let Some((s, _)) = toss {
            return Cause {
                cause: "toss",
                by: Some(s.by.clone()),
                detail: Some(s.why.clone()),
            };
        }
        // the cell it lies in or the one under it (a drop spawns at the centre of the broken block and falls)
        for dy in [0i64, -1, -2] {
            for (dx, dz) in [(0i64, 0i64), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                let k = key(f[0] + dx, f[1] + dy, f[2] + dz);
                let Some(g) = self.gone.get(&k) else {
                    continue;
                };
                if t - g.at > 1500.0 {
                    continue;
                }
                if let Some(d) = self.digs.get(&k) {
                    if t - d.at < 15000.0 {
                        return Cause {
                            cause: "dig",
                            by: Some(d.by.clone()),
                            detail: Some(format!(
                                "{} at {k}, {} slots free",
                                g.old,
                                num_str(d.free)
                            )),
                        };
                    }
                }
                // what changed beside it just before: its support or the block that held it
                let mut nb: Vec<String> = Vec::new();
                for (ex, ey, ez) in [
                    (0i64, -1i64, 0i64),
                    (1, 0, 0),
                    (-1, 0, 0),
                    (0, 0, 1),
                    (0, 0, -1),
                    (0, 1, 0),
                ] {
                    let kk = key(f[0] + dx + ex, f[1] + dy + ey, f[2] + dz + ez);
                    if let Some(gg) = self.gone.get(&kk) {
                        if t - gg.at < 3000.0 {
                            let by = match self.digs.get(&kk) {
                                Some(dd) if t - dd.at < 15000.0 => format!(" dug by {}", dd.by),
                                _ => String::new(),
                            };
                            nb.push(format!("{}->{} at {kk}{by}", gg.old, gg.now));
                        }
                    }
                }
                let now = if g.now != "air" {
                    format!(" (now {})", g.now)
                } else {
                    String::new()
                };
                let beside = if nb.is_empty() {
                    "nothing changed".to_string()
                } else {
                    nb.join(", ")
                };
                return Cause {
                    cause: "popped",
                    by: None,
                    detail: Some(format!("{} at {k}{now}; beside it {beside}", g.old)),
                };
            }
        }
        Cause {
            cause: "unknown",
            by: None,
            detail: None,
        }
    }

    /// An item entity bot `name` sees appear at `pos` (its metadata `item` if it came with the spawn). The caller passes item entities
    /// only (the JS returned for any other `e.name`).
    pub fn spawn(
        &mut self,
        name: &str,
        id: i64,
        pos: [f64; 3],
        item: Option<(String, f64)>,
        drops: &[Death],
    ) {
        if !self.near(pos) {
            return;
        }
        let id = id.to_string();
        if let Some(r) = self.recs.get_mut(&id) {
            if !r.seers.iter().any(|s| s == name) {
                r.seers.push(name.to_string());
            }
            return;
        }
        let c = self.cause(pos, None, drops);
        let at = self.t();
        let r = Rec {
            id: id.clone(),
            at,
            pos: [floor(pos[0]), floor(pos[1]), floor(pos[2])],
            item: None,
            count: 0.0,
            cause: c,
            seers: vec![name.to_string()],
            fate: None,
            fate_by: None,
            ent: Some(Ent {
                of: name.to_string(),
                pos,
                item,
            }),
        };
        self.recs.set(id, r);
    }
    /// Bot `name`'s view of entity id changed (metadata, position): read when it is the record's entity (the first seer's object).
    pub fn seen(&mut self, name: &str, id: i64, pos: [f64; 3], item: Option<(String, f64)>) {
        if let Some(r) = self.recs.get_mut(&id.to_string()) {
            if let Some(e) = r.ent.as_mut().filter(|e| e.of == name) {
                e.pos = pos;
                e.item = item;
            }
        }
    }

    /// `_resolve(r)`: the stack's kind and count (the metadata comes after the spawn).
    fn resolve(&mut self, id: &str) {
        let Some(r) = self.recs.get(&id.to_string()) else {
            return;
        };
        let Some((name, count)) = r.ent.as_ref().and_then(|e| e.item.clone()) else {
            return;
        };
        let first = r.item.is_none();
        let count = if count == 0.0 || count.is_nan() {
            1.0
        } else {
            count
        };
        let (cause, detail, by, pos) = (
            r.cause.cause,
            r.cause.detail.clone(),
            r.cause.by.clone(),
            r.pos,
        );
        if let Some(r) = self.recs.get_mut(&id.to_string()) {
            r.item = Some(name.clone());
            r.count = count;
        }
        if first {
            self.it(&name, |s| bump(&mut s.spawned, cause, count));
            let build = self.items.contains(&name);
            if build
                && cause != "death"
                && !(cause == "toss" && detail.as_deref() == Some("hand-over"))
                && self.logged < 300
            {
                self.logged += 1;
                let by = by
                    .filter(|b| !b.is_empty())
                    .map_or(String::new(), |b| format!(" by {b}"));
                let det = detail
                    .filter(|d| !d.is_empty())
                    .map_or(String::new(), |d| format!(" ({d})"));
                (self.log)(&format!(
                    "[items] {cause} {} {name} at {},{},{}{by}{det}",
                    num_str(count),
                    pos[0],
                    pos[1],
                    pos[2]
                ));
            }
        }
    }
    /// Reads every open record's stack (the drive's sampler, about every second).
    pub fn refresh(&mut self) {
        let ids: Vec<String> = self
            .recs
            .iter()
            .filter(|(_, r)| r.fate.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            self.resolve(&id);
        }
    }
    /// `collector` (a username or entity name) picked up entity id.
    pub fn collect(&mut self, id: i64, collector: &str, crew: bool) {
        let id = id.to_string();
        match self.recs.get(&id) {
            Some(r) if r.fate.is_none() => {}
            _ => return,
        }
        self.resolve(&id);
        let (item, count) = {
            let Some(r) = self.recs.get_mut(&id) else {
                return;
            };
            r.fate = Some("picked");
            r.fate_by = Some(collector.to_string());
            (r.item.clone(), r.count)
        };
        if let Some(item) = item {
            self.it(&item, |s| {
                if crew {
                    s.picked_crew += count;
                } else {
                    s.picked_other += count;
                }
            });
        }
    }
    /// The playerCollect hook: `who` the collector's username or entity name (None: unknown, '?'), `crew(name)`.
    pub fn collected(&mut self, id: i64, who: Option<&str>, crew: &dyn Fn(&str) -> bool) {
        let n = who.filter(|w| !w.is_empty());
        self.collect(id, n.unwrap_or("?"), n.is_some_and(crew));
    }
    /// Bot `name` no longer sees entity id.
    pub fn lost(&mut self, name: &str, id: i64) {
        let id = id.to_string();
        let now = self.t();
        let (fate, item, count, cause, by, pos) = {
            let Some(r) = self.recs.get_mut(&id) else {
                return;
            };
            if r.fate.is_some() {
                return;
            }
            // the bot dropped its entity object: the record's `ent` (if it was this bot's) is that object, never updated again
            if let Some(e) = r.ent.as_mut().filter(|e| e.of == name) {
                e.of.clear();
            }
            if let Some(i) = r.seers.iter().position(|s| s == name) {
                r.seers.remove(i);
            }
            if !r.seers.is_empty() {
                return;
            }
            let age = now - r.at;
            let fate = if age >= DESPAWN_MS {
                "despawned"
            } else {
                "early"
            };
            r.fate = Some(fate);
            r.ent = None;
            (
                fate,
                r.item.clone(),
                r.count,
                r.cause.cause,
                r.cause.by.clone(),
                r.pos,
            )
        };
        if let Some(it) = &item {
            self.it(it, |s| {
                if fate == "despawned" {
                    s.despawned += count;
                } else {
                    s.early += count;
                }
            });
        }
        if let Some(it) = item {
            if fate == "despawned" && self.items.contains(&it) && self.logged < 300 {
                self.logged += 1;
                let by = by
                    .filter(|b| !b.is_empty())
                    .map_or(String::new(), |b| format!(" by {b}"));
                (self.log)(&format!(
                    "[items] despawned {} {it} at {},{},{} ({cause}{by})",
                    num_str(count),
                    pos[0],
                    pos[1],
                    pos[2]
                ));
            }
        }
    }
    /// Items lying on the site now (stacks still seen by some bot), by item.
    pub fn ground(&self) -> Counts {
        let mut o = Counts::new();
        for r in self.recs.values() {
            if r.fate.is_none() {
                if let Some(it) = &r.item {
                    bump(&mut o, it, r.count);
                }
            }
        }
        o
    }
    pub fn despawned(&self) -> Counts {
        let mut o = Counts::new();
        for (it, s) in self.by_item.iter() {
            if s.despawned != 0.0 {
                o.push((it.clone(), s.despawned));
            }
        }
        o
    }
    /// Per item: what appeared on the ground by cause, what was picked up, what despawned (`only`: a filter of items).
    pub fn summary(&self, only: Option<&dyn Fn(&str) -> bool>) -> Vec<(String, Summary)> {
        let mut o: Vec<(String, Summary)> = Vec::new();
        for (it, s) in self.by_item.iter() {
            if only.is_some_and(|f| !f(it)) {
                continue;
            }
            o.push((
                it.clone(),
                Summary {
                    stats: s.clone(),
                    ground: 0.0,
                },
            ));
        }
        for (it, n) in self.ground() {
            if let Some(e) = o.iter_mut().find(|e| e.0 == it) {
                e.1.ground = n;
            }
        }
        o
    }
}
