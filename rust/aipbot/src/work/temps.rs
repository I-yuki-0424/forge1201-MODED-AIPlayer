//! Port of src/work/bot/temps.js `Temps`: the blocks the bots put down that are not part of any build (water seals, pillars, reflex blocks,
//! scaffolds, rescue fills, lake floors, bridges, the End road). ONE registry for the whole service (every bot, every dimension), kept across
//! restarts. Only the data and the decisions are here: `cleanTemps`, `toTerrain` and `uncover` (which break blocks through the action layer)
//! are behaviour and are ported on top of this (they use `list`, `may_clean`, `claim`, `holds_nothing_back`, `remove`).

use super::js::{hypot, num_str};
use super::ordmap::{bump, Counts, OrdMap};
use crate::build::ledger::Clock;
use std::sync::Arc;

pub const MAX: usize = 4000;
pub const MAX_AGE_MS: f64 = 3.0 * 24.0 * 3600.0 * 1000.0;
pub const LATE_MS: f64 = 5000.0;
pub const ORPHAN_MS: f64 = 20000.0;
pub const ORPHAN_CLEAR: f64 = 3.0;
pub const KINDS: [&str; 8] = [
    "seal", "pillar", "scaffold", "reflex", "rescue", "lake", "bridge", "road",
];
pub fn clean_near(k: &str) -> bool {
    matches!(k, "pillar" | "scaffold" | "reflex" | "bridge")
}
pub fn holds_back(k: &str) -> bool {
    matches!(k, "seal" | "rescue" | "lake")
}
pub fn cell_bound(k: &str) -> bool {
    matches!(k, "seal" | "rescue" | "lake" | "road")
}

/// (the dimension's index in `Temps::dims`, x, y, z)
pub type Key = (u16, i32, i32, i32);

/// One registered block.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    // (the strings repeat across entries: shared, interned per registry)
    pub dim: Arc<str>,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub item: Option<Arc<str>>,
    pub kind: Arc<str>,
    pub by: Option<Arc<str>>,
    pub job: Option<Arc<str>>,
    pub at: f64,
    pub claim_by: Option<Arc<str>>,
    pub claim_until: f64,
}

/// A registration request (`add(e)`): numbers as given (a cell must be whole numbers), the rest as `String(v)` of truthy values.
#[derive(Clone, Debug, Default)]
pub struct AddSpec {
    pub dim: Option<String>,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub item: Option<String>,
    pub kind: Option<String>,
    pub by: Option<String>,
    pub job: Option<String>,
    /// load(): a stored time
    pub at: Option<f64>,
}

/// Another bot where the service sees it (`others()`): name and position.
#[derive(Clone, Debug, PartialEq)]
pub struct Other {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// The two-per-bot measure (`over`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Over {
    pub seconds: f64,
    pub samples: f64,
    pub by: Counts,
    pub how: Counts,
    pub cell_bound: f64,
}

pub type AliveFn = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub type OthersFn = Arc<dyn Fn() -> Vec<Other> + Send + Sync>;

pub struct Temps {
    pub map: OrdMap<Key, Rec>,
    /// the dimensions seen, by index (the key's first part)
    dims: Vec<Arc<str>>,
    pool: std::collections::HashSet<Arc<str>>,
    now: Clock,
    alive: Option<AliveFn>,
    others: Option<OthersFn>,
    pub over: Option<Over>,
    /// toTerrain's count of blocks that became terrain (absent in JS until the first)
    pub converted: f64,
}

fn int(v: f64) -> Option<i32> {
    (v.is_finite() && v.fract() == 0.0 && v.abs() <= i32::MAX as f64).then_some(v as i32)
}
/// `near(bot, r, d)`.
pub fn near(p: Option<[f64; 3]>, r: &Rec, d: f64) -> bool {
    p.is_some_and(|p| {
        hypot(p[0] - r.x as f64 - 0.5, p[2] - r.z as f64 - 0.5) <= d
            && (p[1] - r.y as f64).abs() <= d
    })
}

impl Temps {
    pub fn new(now: Clock) -> Temps {
        Temps {
            map: OrdMap::new(),
            dims: Vec::new(),
            pool: std::collections::HashSet::new(),
            now,
            alive: None,
            others: None,
            over: None,
            converted: 0.0,
        }
    }
    pub fn now(&self) -> f64 {
        (self.now)()
    }
    fn intern(&mut self, s: &str) -> Arc<str> {
        if let Some(a) = self.pool.get(s) {
            return a.clone();
        }
        let a: Arc<str> = Arc::from(s);
        self.pool.insert(a.clone());
        a
    }
    fn dim_index(&self, d: &str) -> Option<u16> {
        self.dims.iter().position(|x| &**x == d).map(|p| p as u16)
    }
    fn dim_key(&mut self, d: &str) -> (u16, Arc<str>) {
        if let Some(i) = self.dim_index(d) {
            return (i, self.dims[i as usize].clone());
        }
        let a = self.intern(d);
        self.dims.push(a.clone());
        ((self.dims.len() - 1) as u16, a)
    }
    fn key_of(&self, dim: &str, c: (i32, i32, i32)) -> Option<Key> {
        self.dim_index(dim).map(|i| (i, c.0, c.1, c.2))
    }
    /// `attach({alive, others})`.
    pub fn attach(&mut self, alive: Option<AliveFn>, others: Option<OthersFn>) {
        self.alive = alive;
        self.others = others;
    }
    fn others(&self) -> Option<Vec<Other>> {
        self.others.as_ref().map(|f| f())
    }

    /// `mayClean(bot, r)`: its own block yes; another bot's only when that bot is gone, the block older than ORPHAN_MS and nobody near it.
    pub fn may_clean(&self, bot: &str, r: &Rec) -> bool {
        match &r.by {
            None => return true,
            Some(b) if &**b == bot => return true,
            _ => {}
        }
        let by = r.by.as_deref().unwrap_or("");
        let Some(alive) = &self.alive else {
            return false;
        };
        if alive(by) || self.now() - r.at < ORPHAN_MS {
            return false;
        }
        let Some(list) = self.others() else {
            return false;
        };
        !list.iter().any(|o| {
            o.name != bot
                && hypot(o.x - r.x as f64 - 0.5, o.z - r.z as f64 - 0.5) <= ORPHAN_CLEAR
                && o.y >= r.y as f64 - ORPHAN_CLEAR
                && o.y <= r.y as f64 + ORPHAN_CLEAR + 1.0
        })
    }

    pub fn size(&self) -> usize {
        self.map.len()
    }

    /// `add(e)`: register a placed block; a cell is listed once (the newest placement wins, moved to the end).
    pub fn add(&mut self, e: &AddSpec) -> Option<&Rec> {
        let (x, y, z) = (int(e.x)?, int(e.y)?, int(e.z)?);
        let (di, dim) = self.dim_key(
            e.dim
                .as_deref()
                .filter(|d| !d.is_empty())
                .unwrap_or("overworld"),
        );
        let kind = self.intern(
            e.kind
                .as_deref()
                .filter(|k| KINDS.contains(k))
                .unwrap_or("pillar"),
        );
        let k: Key = (di, x, y, z);
        let mut opt = |v: &Option<String>| {
            v.as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| self.intern(s))
        };
        let (item, by, job) = (opt(&e.item), opt(&e.by), opt(&e.job));
        let rec = Rec {
            dim,
            x,
            y,
            z,
            item,
            kind,
            by,
            job,
            at: self.now(),
            claim_by: None,
            claim_until: 0.0,
        };
        self.map.delete(&k);
        self.map.set(k, rec);
        while self.map.len() > MAX {
            match self.map.first_key().cloned() {
                Some(f) => {
                    self.map.delete(&f);
                }
                None => break,
            }
        }
        self.map.get(&k)
    }
    pub fn get(&self, dim: &str, c: (i32, i32, i32)) -> Option<&Rec> {
        self.map.get(&self.key_of(dim, c)?)
    }
    pub fn has(&self, dim: &str, c: (i32, i32, i32)) -> bool {
        self.key_of(dim, c).is_some_and(|k| self.map.has(&k))
    }
    /// `remove(dim, c)`: forget a cell.
    pub fn remove(&mut self, dim: &str, c: (i32, i32, i32)) -> bool {
        match self.key_of(dim, c) {
            Some(k) => self.map.delete(&k).is_some(),
            None => false,
        }
    }
    pub fn list(&self, pred: impl Fn(&Rec) -> bool) -> Vec<&Rec> {
        self.map.values().filter(|r| pred(r)).collect()
    }
    /// `counts()`: per kind, in first-seen order.
    pub fn counts(&self) -> Counts {
        let mut o = Counts::new();
        for r in self.map.values() {
            bump(&mut o, &r.kind, 1.0);
        }
        o
    }
    /// `toJSON()`: the entries younger than three days, the newest MAX.
    pub fn to_json(&self) -> Vec<Rec> {
        let t = self.now();
        let l: Vec<&Rec> = self.list(|r| t - r.at < MAX_AGE_MS);
        let skip = l.len().saturating_sub(MAX);
        l[skip..]
            .iter()
            .map(|r| Rec {
                claim_by: None,
                claim_until: 0.0,
                ..(*r).clone()
            })
            .collect()
    }
    /// `load(list)`: stored rows (a row with a cell that is not whole numbers, or a dimension of 80 characters or more, is ignored).
    pub fn load(&mut self, list: &[AddSpec]) {
        let skip = list.len().saturating_sub(MAX);
        for r in &list[skip..] {
            let ok_dim = r
                .dim
                .as_ref()
                .is_some_and(|d| d.encode_utf16().count() < 80);
            if !ok_dim || int(r.x).is_none() || int(r.y).is_none() || int(r.z).is_none() {
                continue;
            }
            let at = r.at;
            let dim = r
                .dim
                .clone()
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| "overworld".into());
            if self.add(r).is_some() {
                if let Some(at) = at.filter(|a| a.is_finite()) {
                    if let Some(key) = self.key_of(&dim, (r.x as i32, r.y as i32, r.z as i32)) {
                        if let Some(rec) = self.map.get_mut(&key) {
                            rec.at = at;
                        }
                    }
                }
            }
        }
    }

    /// `sample(dt)`: one second of the two-per-bot measure.
    pub fn sample(&mut self, dt: f64) -> &Over {
        let mut spots: OrdMap<String, (i32, i32, i32)> = OrdMap::new();
        for q in self.others().unwrap_or_default() {
            spots.set(
                q.name.clone(),
                (
                    q.x.floor() as i32,
                    (q.y + 0.16).floor() as i32,
                    q.z.floor() as i32,
                ),
            );
        }
        let mut per: OrdMap<String, Counts> = OrdMap::new();
        let mut bound = 0.0;
        for r in self.map.values() {
            if cell_bound(&r.kind) {
                bound += 1.0;
                continue;
            }
            let Some(by) = &r.by else { continue };
            let by = by.to_string();
            let f = spots.get(&by).copied();
            let mut h = per.get(&by).cloned().unwrap_or_default();
            if let Some(f) = f {
                if &*r.kind == "pillar"
                    && r.x == f.0
                    && r.z == f.2
                    && r.y < f.1
                    && self.column(r, f)
                {
                    match h.iter_mut().find(|e| e.0 == "column") {
                        Some(e) => e.1 = 1.0,
                        None => h.push(("column".into(), 1.0)),
                    }
                    per.set(by, h);
                    continue;
                }
            }
            bump(&mut h, &r.kind, 1.0);
            per.set(by, h);
        }
        let o = self.over.get_or_insert_with(Over::default);
        o.samples += 1.0;
        if bound > o.cell_bound {
            o.cell_bound = bound;
        }
        for (by, h) in per.iter() {
            let n: f64 = h.iter().map(|e| e.1).sum();
            if n <= 2.0 {
                continue;
            }
            o.seconds += dt;
            bump(&mut o.by, by, dt);
            let mut parts: Vec<String> = h
                .iter()
                .map(|(a, b)| format!("{a}:{}", num_str(*b)))
                .collect();
            parts.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            bump(&mut o.how, &parts.join(","), dt);
        }
        o
    }
    /// `_column(r, f)`: is `r` part of the unbroken column of registered blocks from just under the feet `f` down?
    fn column(&self, r: &Rec, f: (i32, i32, i32)) -> bool {
        let mut y = f.1 - 1;
        while y > r.y {
            if !self.has(&r.dim, (r.x, y, r.z)) {
                return false;
            }
            y -= 1;
        }
        true
    }

    /// `claim(dim, c, who, ms)`: true when `who` may take the block (a claim ends after `ms`).
    pub fn claim(&mut self, dim: &str, c: (i32, i32, i32), who: &str, ms: f64) -> bool {
        let now = self.now();
        let Some(k) = self.key_of(dim, c) else {
            return false;
        };
        let w = self.intern(who);
        let Some(r) = self.map.get_mut(&k) else {
            return false;
        };
        if r.claim_by.as_deref().is_some_and(|b| b != who) && r.claim_until > now {
            return false;
        }
        r.claim_by = Some(w);
        r.claim_until = now + ms;
        true
    }

    /// `view(bot)`'s list: what this bot placed of the movement kinds, and those another bot left within 10 blocks that this bot may clean.
    pub fn view_list(&self, bot: &str, dim: &str, pos: Option<[f64; 3]>) -> Vec<&Rec> {
        self.list(|r| {
            &*r.dim == dim
                && clean_near(&r.kind)
                && (r.by.as_deref() == Some(bot) || (near(pos, r, 10.0) && self.may_clean(bot, r)))
        })
    }
    /// `view(bot).set(key, c)`: a pillar block of this bot.
    pub fn view_set(&mut self, bot: &str, dim: &str, x: i32, y: i32, z: i32, item: Option<&str>) {
        self.add(&AddSpec {
            dim: Some(dim.into()),
            x: x as f64,
            y: y as f64,
            z: z as f64,
            item: item.map(str::to_string),
            kind: Some("pillar".into()),
            by: Some(bot.into()),
            ..Default::default()
        });
    }
    /// `view(bot).delete(key)` ("x,y,z").
    pub fn view_delete(&mut self, dim: &str, key: &str) -> bool {
        match parse_key(key) {
            Some(c) => self.remove(dim, c),
            None => false,
        }
    }
    /// `view(bot).has(key)`.
    pub fn view_has(&self, dim: &str, key: &str) -> bool {
        parse_key(key).is_some_and(|c| self.has(dim, c))
    }

    /// Bytes held (memory accounting, estimated: the entry and its map slots, the interned strings once).
    pub fn bytes(&self) -> usize {
        self.map.len() * (std::mem::size_of::<Rec>() + 64)
            + self.pool.iter().map(|s| s.len() + 32).sum::<usize>()
    }
}

/// /^(-?\d+),(-?\d+),(-?\d+)$/ with `+m[i]`.
fn parse_key(k: &str) -> Option<(i32, i32, i32)> {
    let p: Vec<&str> = k.split(',').collect();
    if p.len() != 3 {
        return None;
    }
    let one = |s: &str| {
        let d = s.strip_prefix('-').unwrap_or(s);
        if d.is_empty() || !d.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<i64>().ok().and_then(|v| i32::try_from(v).ok())
    };
    Some((one(p[0])?, one(p[1])?, one(p[2])?))
}

/// The kind of a cell as the skills world model gives it (`w.kindAt`): only 'unknown' and the fluids matter here.
pub fn fluid_kind(k: &str) -> bool {
    k == "water" || k == "liquid" || k == "danger"
}

/// `holdsNothingBack(w, c)`: may the block be broken without letting something in (no fluid beside or above it, every such cell loaded)?
pub fn holds_nothing_back(kind_at: &dyn Fn(i32, i32, i32) -> String, c: (i32, i32, i32)) -> bool {
    for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, 1, 0)] {
        let k = kind_at(c.0 + dx, c.1 + dy, c.2 + dz);
        if k == "unknown" || fluid_kind(&k) {
            return false;
        }
    }
    true
}

/// `cleanTemps`'s list (before any block is tried): the registered blocks of `dim` of the given kinds inside the pit's box (two cells
/// around, three up and down; with `reach` the bot's own movement blocks anywhere), or without a box within `radius` of the bot, nearest
/// first. `f0`: the bot's feet cell.
/// What `cleanTemps` looks at: the kinds, the pit's box [x0, x1, z0, z1, top, bottom] (None: within `radius` of the bot), and `reach`
/// (the job's end: the bot's own movement blocks count wherever they stand).
pub struct CleanQuery<'q> {
    pub kinds: &'q [&'q str],
    pub boxed: Option<[i32; 6]>,
    pub radius: f64,
    pub reach: bool,
}

pub fn clean_candidates<'a>(
    temps: &'a Temps,
    bot: &str,
    dim: &str,
    f0: (i32, i32, i32),
    q: &CleanQuery,
) -> Vec<&'a Rec> {
    let (kinds, boxed, radius, reach) = (q.kinds, q.boxed, q.radius, q.reach);
    let own = |r: &Rec| reach && r.by.as_deref() == Some(bot) && clean_near(&r.kind);
    let in_box = |r: &Rec| match boxed {
        None => true,
        // [x0, x1, z0, z1, top, bottom]
        Some([x0, x1, z0, z1, top, bottom]) => {
            (r.x >= x0 - 2
                && r.x <= x1 + 2
                && r.z >= z0 - 2
                && r.z <= z1 + 2
                && r.y <= top + 3
                && r.y >= bottom - 3)
                || own(r)
        }
    };
    let d = |r: &Rec| hypot(f0.0 as f64 - r.x as f64, f0.2 as f64 - r.z as f64);
    let mut todo = temps.list(|r| {
        &*r.dim == dim
            && kinds.contains(&&*r.kind)
            && in_box(r)
            && (boxed.is_some() || d(r) <= radius)
    });
    todo.sort_by(|a, b| {
        hypot(a.x as f64 - f0.0 as f64, a.z as f64 - f0.2 as f64)
            .total_cmp(&hypot(b.x as f64 - f0.0 as f64, b.z as f64 - f0.2 as f64))
    });
    todo
}
