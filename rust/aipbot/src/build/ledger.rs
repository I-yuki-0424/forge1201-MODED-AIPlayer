//! Port of src/build/temps.js `TempLedger`: the build's temporary blocks from the click to their removal (pillars, bridges, scaffolds, fills,
//! seals, escape blocks), the steps that release them, the placers that orphan them, the one rule that keeps one, the two-per-bot measure
//! and the cause table of blocks found standing at the end. One ledger per build job, shared by its crew (job state). Pure: the caller gives
//! names and positions; the clock is injected.

use crate::work::ordmap::{bump, Counts, OrdMap};
use std::sync::Arc;

pub type Cell = (i32, i32, i32);
pub const HIST_MAX: usize = 50_000;
pub const LATE_MS: f64 = 5000.0;
pub const RESTORE_MS: f64 = 15000.0;
pub const LEAN_DEPTH: i32 = 4;

fn bare(n: &str) -> &str {
    n.strip_prefix("minecraft:").unwrap_or(n)
}
fn air(n: &str) -> bool {
    matches!(n, "air" | "cave_air" | "void_air")
}
pub fn key(c: Cell) -> String {
    format!("{},{},{}", c.0, c.1, c.2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Placed,
    Removed,
    Never,
    Replaced,
}
impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Pending => "pending",
            State::Placed => "placed",
            State::Removed => "removed",
            State::Never => "never",
            State::Replaced => "replaced",
        }
    }
}

/// `{at, why}` of a release or an orphaning.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: f64,
    pub why: Arc<str>,
}

/// One ledger entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub c: Cell,
    // (names, purposes, bots and steps repeat across entries: shared, interned per ledger)
    pub item: Arc<str>,
    pub how: Arc<str>,
    pub by: Arc<str>,
    pub step: Arc<str>,
    pub state: State,
    pub at: f64,
    pub seen_at: f64,
    pub released: Option<Mark>,
    pub orphan: Option<Mark>,
    pub keep: Option<Arc<str>>,
    pub fails: Counts,
    pub last_fail: Option<Arc<str>>,
    pub refused: bool,
    pub ended_at: Option<f64>,
    pub into: Option<Arc<str>>,
    /// job.js `e.wetOk`: a fluid beside it may run (the box is done); set by the job, not by the ledger
    pub wet_ok: bool,
    /// job.js `e.convert`: why the block is turned into terrain at the end; set by the job
    pub convert: Option<Arc<str>>,
}
impl Entry {
    pub fn k(&self) -> String {
        key(self.c)
    }
}

/// The counters `n`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub intended: f64,
    pub placed: f64,
    pub never: f64,
    pub removed: f64,
    pub replaced: f64,
    pub released: f64,
    pub orphaned: f64,
    pub kept: f64,
    pub failed: Counts,
    /// absent in JS until the first restore
    pub restored: Option<f64>,
}

/// `status()`.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub in_place: usize,
    pub pending: usize,
    pub due: usize,
    pub kept: usize,
    pub loose: (Option<String>, f64),
    pub loose_ever: (Option<String>, f64),
    pub loose_over2s: f64,
    pub loose_how: Counts,
    pub peak: (Option<String>, f64),
    pub peak_ever: (Option<String>, f64),
    pub over2: f64,
    pub n: Totals,
    pub by_how: Counts,
}

/// The clock (ms), `Date.now` by default.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
/// `Date.now` on the host's clock (`sched::now_wall`: the system clock on a live host, the fixed epoch + game ms under `aipbot sim serve`).
pub fn wall_clock() -> Clock {
    Arc::new(|| crate::host::sched::now_wall().floor())
}

pub struct TempLedger {
    now: Clock,
    /// alive entries
    pub map: OrdMap<Cell, Entry>,
    /// the last ended entry per cell
    pub hist: OrdMap<Cell, Entry>,
    pub steps: OrdMap<String, Arc<str>>,
    pub seq: u64,
    pub n: Totals,
    pub by_how: Counts,
    pub peak: OrdMap<String, f64>,
    pub peak_ever: OrdMap<String, f64>,
    pub over_events: f64,
    pub over_how: Counts,
    pub loose_peak: OrdMap<String, f64>,
    pub loose_ever: OrdMap<String, f64>,
    pub loose_over_seconds: f64,
    pub loose_over_how: Counts,
    pub last_loose: Vec<String>,
    /// the interned strings of the entries
    pool: std::collections::HashSet<Arc<str>>,
}

/// `loose(by, f)`.
pub struct Loose {
    pub n: usize,
    pub hs: Counts,
    pub cells: Vec<String>,
}

impl TempLedger {
    pub fn new(now: Clock) -> TempLedger {
        TempLedger {
            now,
            map: OrdMap::new(),
            hist: OrdMap::new(),
            steps: OrdMap::new(),
            seq: 0,
            n: Totals::default(),
            by_how: Counts::new(),
            peak: OrdMap::new(),
            peak_ever: OrdMap::new(),
            over_events: 0.0,
            over_how: Counts::new(),
            loose_peak: OrdMap::new(),
            loose_ever: OrdMap::new(),
            loose_over_seconds: 0.0,
            loose_over_how: Counts::new(),
            last_loose: Vec::new(),
            pool: std::collections::HashSet::new(),
        }
    }
    fn intern(&mut self, s: &str) -> Arc<str> {
        if let Some(a) = self.pool.get(s) {
            return a.clone();
        }
        let a: Arc<str> = Arc::from(s);
        self.pool.insert(a.clone());
        a
    }
    pub fn now(&self) -> f64 {
        (self.now)()
    }

    /// `loose(by, f)`: blocks of `by` that stand beyond the column under its feet `f`.
    pub fn loose(&self, by: &str, f: Option<Cell>) -> Loose {
        let mut n = 0;
        let mut hs = Counts::new();
        let mut cells = Vec::new();
        let mut way: Option<&Entry> = None;
        if let Some(f) = f {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let mut y = f.1 - 1;
                while y >= f.1 - 1 - LEAN_DEPTH && way.is_none() {
                    if let Some(q) = self.map.get(&(f.0 + dx, y, f.2 + dz)) {
                        if &*q.by == by && &*q.how == "pillar" && q.released.is_none() {
                            way = Some(q);
                        }
                        break;
                    }
                    y -= 1;
                }
                if way.is_some() {
                    break;
                }
            }
        }
        for e in self.map.values() {
            let under = f.is_some_and(|f| e.c.0 == f.0 && e.c.2 == f.2 && e.c.1 < f.1);
            let on_way = way.is_some_and(|w| {
                e.released.is_none() && e.c.0 == w.c.0 && e.c.2 == w.c.2 && e.c.1 <= w.c.1
            });
            if &*e.by == by && e.state == State::Placed && &*e.how != "fixture" && !under && !on_way
            {
                n += 1;
                bump(&mut hs, &e.how, 1.0);
                if cells.len() < 6 {
                    cells.push(format!(
                        "{} {}{}{}",
                        e.how,
                        e.k(),
                        if e.released.is_some() {
                            " released"
                        } else {
                            ""
                        },
                        e.last_fail
                            .as_ref()
                            .map(|l| format!(" ({l})"))
                            .unwrap_or_default()
                    ));
                }
            }
        }
        Loose { n, hs, cells }
    }

    /// `sample(by, f)`: one sample of bot `by` standing at `f` (once a second).
    pub fn sample(&mut self, by: &str, f: Option<Cell>) -> usize {
        let Loose { n, hs, cells } = self.loose(by, f);
        self.last_loose = cells;
        let nf = n as f64;
        if nf > self.loose_peak.get(&by.to_string()).copied().unwrap_or(0.0) {
            self.loose_peak.set(by.to_string(), nf);
        }
        if nf > self.loose_ever.get(&by.to_string()).copied().unwrap_or(0.0) {
            self.loose_ever.set(by.to_string(), nf);
        }
        if n > 2 {
            self.loose_over_seconds += 1.0;
            bump(&mut self.loose_over_how, &how_key(&hs), 1.0);
        }
        n
    }

    /// `begin(by, label)`: a new step for bot `by`; its id.
    pub fn begin(&mut self, by: &str, label: &str) -> String {
        self.seq += 1;
        let id = format!("{label}#{}", self.seq);
        let a = self.intern(&id);
        self.steps.set(by.to_string(), a);
        id
    }
    pub fn step_of(&self, by: &str) -> String {
        self.steps
            .get(&by.to_string())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "none".into())
    }
    fn step_arc(&mut self, by: &str) -> Arc<str> {
        match self.steps.get(&by.to_string()) {
            Some(s) => s.clone(),
            None => self.intern("none"),
        }
    }
    pub fn get(&self, c: Cell) -> Option<&Entry> {
        self.map.get(&c)
    }
    /// A ledger holding only the alive entries (what `get` / `has` / `list` read): the copy a search reads without the job's lock.
    pub fn alive_copy(&self) -> TempLedger {
        let mut l = TempLedger::new(self.now.clone());
        l.map = self.map.clone();
        l
    }
    pub fn has(&self, c: Cell) -> bool {
        self.map.has(&c)
    }
    pub fn size(&self) -> usize {
        self.map.len()
    }
    pub fn list(&self, pred: impl Fn(&Entry) -> bool) -> Vec<&Entry> {
        self.map.values().filter(|e| pred(e)).collect()
    }
    pub fn of(&self, by: &str) -> Vec<&Entry> {
        self.list(|e| &*e.by == by)
    }
    /// `inPlace(by)`.
    pub fn in_place(&self, by: &str) -> usize {
        self.map
            .values()
            .filter(|e| &*e.by == by && e.state == State::Placed)
            .count()
    }

    /// `intend(c, item, how, by)`: registered before the click.
    pub fn intend(&mut self, c: Cell, item: &str, how: &str, by: &str) -> &Entry {
        let step = self.step_arc(by);
        let same =
            matches!(self.map.get(&c), Some(old) if old.state == State::Placed && &*old.by == by);
        if same {
            let how = self.intern(how);
            if let Some(old) = self.map.get_mut(&c) {
                old.step = step;
                old.how = how;
            }
        } else {
            let e = Entry {
                c,
                item: self.intern(bare(item)),
                how: self.intern(how),
                by: self.intern(by),
                step,
                state: State::Pending,
                at: self.now(),
                seen_at: 0.0,
                released: None,
                orphan: None,
                keep: None,
                fails: Counts::new(),
                last_fail: None,
                refused: false,
                ended_at: None,
                into: None,
                wet_ok: false,
                convert: None,
            };
            self.map.set(c, e);
            self.hist.delete(&c);
            self.n.intended += 1.0;
            bump(&mut self.by_how, how, 1.0);
        }
        self.map.get(&c).expect("just set")
    }

    /// `observe(c, name)`: a block change the server sent. The entry after it (or the restored one), None when the cell has none.
    pub fn observe(&mut self, c: Cell, name: &str) -> Option<Entry> {
        let n = bare(name);
        let Some(e) = self.map.get(&c) else {
            let restore = matches!(self.hist.get(&c), Some(h) if h.state == State::Removed && &*h.item == n && self.now() - h.ended_at.unwrap_or(f64::NAN) < RESTORE_MS);
            if restore {
                let mut e = self.hist.delete(&c)?;
                e.state = State::Placed;
                e.ended_at = None;
                self.map.set(c, e.clone());
                self.n.removed -= 1.0;
                self.n.restored = Some(self.n.restored.unwrap_or(0.0) + 1.0);
                return Some(e);
            }
            return None;
        };
        if n == &*e.item {
            if e.state == State::Pending {
                let now = self.now();
                let by = e.by.to_string();
                if let Some(e) = self.map.get_mut(&c) {
                    e.state = State::Placed;
                    e.seen_at = now;
                }
                self.n.placed += 1.0;
                self.peak_of(&by);
            }
            return self.map.get(&c).cloned();
        }
        if e.state == State::Pending {
            if air(n) {
                if let Some(e) = self.map.get_mut(&c) {
                    e.refused = true;
                }
            }
            return self.map.get(&c).cloned();
        }
        if air(n) || n == "water" || n == "lava" {
            return self.end(c, State::Removed, None);
        }
        self.end(c, State::Replaced, Some(n))
    }

    /// `check(c, name)`: the caller read the cell itself.
    pub fn check(&mut self, c: Cell, name: &str) -> Option<Entry> {
        let e = self.map.get(&c)?;
        let n = bare(name);
        if e.state == State::Pending && (air(n) || n == "water" || n == "lava") {
            return if e.refused || self.now() - e.at > LATE_MS {
                self.end(c, State::Never, None)
            } else {
                Some(e.clone())
            };
        }
        self.observe(c, name)
    }

    /// `removed(c)`: it was dug.
    pub fn removed(&mut self, c: Cell) -> Option<Entry> {
        let e = self.map.get(&c)?;
        let how = if e.state == State::Pending {
            State::Never
        } else {
            State::Removed
        };
        self.end(c, how, None)
    }

    /// `fail(c, reason)`: a removal that did not work.
    pub fn fail(&mut self, c: Cell, reason: &str) -> Option<&Entry> {
        let r = if reason.is_empty() {
            "failed".to_string()
        } else {
            utf16_head(reason, 60)
        };
        self.map.get(&c)?;
        let ra = self.intern(&r);
        let e = self.map.get_mut(&c)?;
        bump(&mut e.fails, &r, 1.0);
        e.last_fail = Some(ra);
        bump(&mut self.n.failed, &r, 1.0);
        self.map.get(&c)
    }

    /// `release(by, {stay, why})`: the step that needed `by`'s blocks is over. The entries released now.
    pub fn release(
        &mut self,
        by: &str,
        stay: Option<&dyn Fn(&Entry) -> bool>,
        why: &str,
    ) -> Vec<Entry> {
        let now = self.now();
        let step = self.step_arc(by);
        let why_a = self.intern(why);
        let mut out = Vec::new();
        let mut released = 0.0;
        for (_, e) in self.map.iter_mut() {
            if &*e.by != by || e.released.is_some() || e.orphan.is_some() {
                continue;
            }
            if stay.is_some_and(|s| s(e)) {
                e.step = step.clone();
                continue;
            }
            e.released = Some(Mark {
                at: now,
                why: why_a.clone(),
            });
            released += 1.0;
            out.push(e.clone());
        }
        self.n.released += released;
        out
    }

    /// `orphan(by, why)`: the placer is gone.
    pub fn orphan(&mut self, by: &str, why: &str) -> Vec<Entry> {
        let now = self.now();
        let why_a = self.intern(why);
        let mut out = Vec::new();
        let mut k = 0.0;
        for (_, e) in self.map.iter_mut() {
            if &*e.by == by && e.orphan.is_none() {
                e.orphan = Some(Mark {
                    at: now,
                    why: why_a.clone(),
                });
                k += 1.0;
                out.push(e.clone());
            }
        }
        self.n.orphaned += k;
        out
    }

    /// `keep(c, rule)`.
    pub fn keep(&mut self, c: Cell, rule: &str) -> Option<&Entry> {
        self.map.get(&c)?;
        let ra = self.intern(rule);
        let e = self.map.get_mut(&c)?;
        if e.keep.as_deref() != Some(rule) {
            e.keep = Some(ra);
            self.n.kept += 1.0;
        }
        self.map.get(&c)
    }

    /// Lift the keep rule of the entries `pred` selects (TASK-092: the crew's access columns, kept until the build wraps up). The count.
    pub fn unkeep(&mut self, pred: impl Fn(&Entry) -> bool) -> usize {
        let mut k = 0;
        for (_, e) in self.map.iter_mut() {
            if e.keep.is_some() && pred(e) {
                e.keep = None;
                k += 1;
            }
        }
        k
    }

    /// `due(e)`: its step is over or its placer is gone, and no rule keeps it.
    pub fn due(e: &Entry) -> bool {
        (e.released.is_some() || e.orphan.is_some()) && e.keep.is_none()
    }

    fn end(&mut self, c: Cell, how: State, into: Option<&str>) -> Option<Entry> {
        let now = self.now();
        let into = into.map(|i| self.intern(i));
        let mut e = self.map.delete(&c)?;
        e.state = how;
        e.ended_at = Some(now);
        if into.is_some() {
            e.into = into;
        }
        match how {
            State::Removed => self.n.removed += 1.0,
            State::Never => self.n.never += 1.0,
            _ => self.n.replaced += 1.0,
        }
        // (JS: hist.set on a present key keeps its place; it was deleted when the entry was intended, so it is new here)
        self.hist.set(c, e.clone());
        if self.hist.len() > HIST_MAX {
            if let Some(k) = self.hist.first_key().copied() {
                self.hist.delete(&k);
            }
        }
        Some(e)
    }

    fn peak_of(&mut self, by: &str) {
        let n = self.in_place(by) as f64;
        if n > self.peak.get(&by.to_string()).copied().unwrap_or(0.0) {
            self.peak.set(by.to_string(), n);
        }
        if n > self.peak_ever.get(&by.to_string()).copied().unwrap_or(0.0) {
            self.peak_ever.set(by.to_string(), n);
        }
        if n == 3.0 {
            self.over_events += 1.0;
            let mut hs = Counts::new();
            for q in self.map.values() {
                if &*q.by == by && q.state == State::Placed {
                    bump(&mut hs, &q.how, 1.0);
                }
            }
            bump(&mut self.over_how, &how_key(&hs), 1.0);
        }
    }

    /// `status({reset})`.
    pub fn status(&mut self, reset: bool) -> Status {
        let (mut in_place, mut pending, mut due, mut kept) = (0, 0, 0, 0);
        for e in self.map.values() {
            if e.state == State::Placed {
                in_place += 1;
            } else {
                pending += 1;
            }
            if Self::due(e) {
                due += 1;
            }
            if e.keep.is_some() {
                kept += 1;
            }
        }
        let max = |m: &OrdMap<String, f64>| {
            let (mut b, mut v) = (None, 0.0);
            for (k, n) in m.iter() {
                if *n > v {
                    v = *n;
                    b = Some(k.clone());
                }
            }
            (b, v)
        };
        let out = Status {
            in_place,
            pending,
            due,
            kept,
            loose: max(&self.loose_peak),
            loose_ever: max(&self.loose_ever),
            loose_over2s: self.loose_over_seconds,
            loose_how: self.loose_over_how.clone(),
            peak: max(&self.peak),
            peak_ever: max(&self.peak_ever),
            over2: self.over_events,
            n: self.n.clone(),
            by_how: self.by_how.clone(),
        };
        if reset {
            self.peak.clear();
            self.loose_peak.clear();
        }
        out
    }

    /// `classify(c)`: the cause of a temporary block found standing: ('a' never registered | 'b' never released | 'c' removal failed | 'd' kept, why).
    pub fn classify(&self, c: Cell) -> (char, String) {
        let Some(e) = self.map.get(&c) else {
            return (
                'a',
                match self.hist.get(&c) {
                    Some(h) => format!(
                        "placed again after its entry ended ({}, {} by {})",
                        h.state.name(),
                        h.how,
                        h.by
                    ),
                    None => "no entry".into(),
                },
            );
        };
        if let Some(k) = &e.keep {
            return ('d', k.to_string());
        }
        if e.released.is_none() && e.orphan.is_none() {
            return (
                'b',
                format!(
                    "{} of {}, step {} still open{}",
                    e.how,
                    e.by,
                    e.step,
                    if e.state == State::Pending {
                        " (never seen placed)"
                    } else {
                        ""
                    }
                ),
            );
        }
        (
            'c',
            match (&e.last_fail, &e.orphan) {
                (Some(l), _) => l.to_string(),
                (None, Some(o)) => format!("orphaned ({}), not tried yet", o.why),
                (None, None) => "released, not tried yet".into(),
            },
        )
    }

    /// `table(cells)`: (total, a, b, c, d, why counts).
    pub fn table(&self, cells: &[Cell]) -> ([usize; 5], Counts) {
        let mut t = [0usize; 5];
        let mut why = Counts::new();
        for &c in cells {
            let (cause, w) = self.classify(c);
            t[0] += 1;
            t[(cause as u8 - b'a' + 1) as usize] += 1;
            let w = format!("{cause}: {}", table_why(&w));
            bump(&mut why, &w, 1.0);
        }
        (t, why)
    }

    /// Bytes held (memory accounting, estimated: the entry, its map slots (a hash slot and a B-tree slot per map), the fail counts, the
    /// interned strings once).
    pub fn bytes(&self) -> usize {
        let e = |e: &Entry| std::mem::size_of::<Entry>() + 48 + e.fails.capacity() * 32;
        self.map.values().map(e).sum::<usize>()
            + self.hist.values().map(e).sum::<usize>()
            + self.pool.iter().map(|s| s.len() + 32).sum::<usize>()
    }
}

/// `Object.entries(hs).map(([k, v]) => `${k}:${v}`).sort().join(',')`.
pub fn how_key(hs: &Counts) -> String {
    let mut v: Vec<String> = hs
        .iter()
        .map(|(k, n)| format!("{k}:{}", crate::work::js::num_str(*n)))
        .collect();
    v.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    v.join(",")
}

/// `s.slice(0, n)` (UTF-16 units).
pub fn utf16_head(s: &str, n: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&u)
}

/// `r.why.replace(/-?\d+/g, '#').replace(/step \S+/, 'step').slice(0, 70)`.
fn table_why(w: &str) -> String {
    let mut a = String::new();
    let cs: Vec<char> = w.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let neg = cs[i] == '-' && cs.get(i + 1).is_some_and(|c| c.is_ascii_digit());
        if cs[i].is_ascii_digit() || neg {
            i += if neg { 1 } else { 0 };
            while i < cs.len() && cs[i].is_ascii_digit() {
                i += 1;
            }
            a.push('#');
            continue;
        }
        a.push(cs[i]);
        i += 1;
    }
    // the leftmost "step " followed by one or more non-whitespace characters
    let mut b = a.clone();
    let mut from = 0;
    while let Some(q) = a[from..].find("step ") {
        let p = from + q;
        let rest = &a[p + 5..];
        if rest
            .chars()
            .next()
            .is_some_and(|c| !crate::work::js::is_js_space(c))
        {
            let end = rest
                .find(crate::work::js::is_js_space)
                .unwrap_or(rest.len());
            b = format!("{}step{}", &a[..p], &rest[end..]);
            break;
        }
        from = p + 1;
    }
    utf16_head(&b, 70)
}
