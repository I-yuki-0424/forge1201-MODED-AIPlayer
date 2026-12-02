//! Port of src/build/pauses.js: where a builder's time between two actions goes (owner list 5 Large 3.3). An ACTION is what a player's
//! hands and feet do: a dig (from its start to its end), a click (use on a block, use of an item, a window click, an attack), a tick in
//! which the body moved. Everything between two actions is a pause; every pause of more than PAUSE_MS is classified by where its
//! milliseconds went (labels: cpu, retry, wait -> bot, server, other).
//!
//! The JS module state (the records, the blocked stretches, the pause list) is one [`Pauses`] value per host. The JS found the bot by
//! AsyncLocalStorage; here every call names the bot (`None` where the JS ran outside any bot's store). `within(label, fn)` is
//! [`Pauses::within_begin`] / [`Pauses::within_end`] around the caller's code, `sync(label, fn)` is [`Pauses::sync_begin`] /
//! [`Pauses::sync_end`]. attach()'s packet hook is [`Pauses::packet`] (the bot sent a packet of that name), its physicsTick listener
//! [`Pauses::tick`]. Both JS clocks are injected: `now` (process.hrtime in ms, monotonic) and `date` (Date.now, the pauses' `at`).

use crate::build::ledger::Clock;
use crate::work::js::trim;
use crate::work::ordmap::OrdMap;
use std::collections::{HashMap, VecDeque};

pub const PAUSE_MS: f64 = 500.0;
pub const BLOCK_MS: f64 = 40.0;
/// `ACTION_PACKETS`
pub const ACTION_PACKETS: [&str; 5] = [
    "block_dig",
    "block_place",
    "use_item",
    "window_click",
    "use_entity",
];

/// The class of a label.
pub fn class_of(label: &str) -> &'static str {
    if label.starts_with("cpu") {
        "cpu"
    } else if label.starts_with("retry") {
        "retry"
    } else if label.starts_with("wait") {
        "bot"
    } else if label.starts_with("server") {
        "server"
    } else {
        "other"
    }
}

fn js_round(x: f64) -> f64 {
    crate::skills::runner::js_round(x)
}

/// One pause: `{ bot, at, ms, cls, top, fail, parts }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pause {
    pub bot: String,
    pub at: f64,
    pub ms: f64,
    pub cls: &'static str,
    pub top: String,
    pub fail: Option<String>,
    pub parts: Vec<(String, f64)>,
}

/// A bot's record.
#[derive(Clone, Debug)]
pub struct Rec {
    pub name: String,
    pub last: f64,
    pub seg: f64,
    pub stack: Vec<String>,
    pub parts: OrdMap<String, f64>,
    pub active: bool,
    pub after_fail: Option<String>,
    pub pos: Option<[f64; 3]>,
    pub sub: Option<String>,
}

/// `open(name)`: a pause still open.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub ms: f64,
    pub stack: Vec<String>,
    pub sub: Option<String>,
    pub fail: Option<String>,
}

/// A `within` in progress: the bot it charges (None: no record, the JS ran fn alone) and its label.
#[derive(Clone, Debug)]
pub struct Within {
    pub name: Option<String>,
    pub label: String,
}

/// A `sync` in progress.
#[derive(Clone, Debug)]
pub struct SyncTok {
    pub owner: String,
    pub label: String,
    pub t0: f64,
    pub within: Within,
}

/// `{ n, s }` of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Ns {
    pub n: f64,
    pub s: f64,
}

/// `table()`.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub pauses: usize,
    pub seconds: f64,
    pub by_class: Vec<(String, Ns)>,
    pub by_label: Vec<(String, Ns)>,
    pub retry_after: Vec<(String, f64)>,
}

pub struct Pauses {
    now: Clock,
    date: Clock,
    pub recs: HashMap<String, Rec>,
    /// [from, to, owner, label]: synchronous stretches of the thread (newest last, the last 120 s)
    pub blocked: VecDeque<(f64, f64, String, String)>,
    pub list: Vec<Pause>,
    /// `within`s whose end waits for a timer ([`Pauses::within_end_at`])
    pending: Vec<(f64, Within)>,
}

impl Pauses {
    /// `now`: process.hrtime in ms (monotonic); `date`: Date.now.
    pub fn new(now: Clock, date: Clock) -> Pauses {
        Pauses {
            now,
            date,
            recs: HashMap::new(),
            blocked: VecDeque::new(),
            list: Vec::new(),
            pending: Vec::new(),
        }
    }
    pub fn now(&self) -> f64 {
        (self.now)()
    }

    /// Charge the time since the last mark to the bot's current label, the thread's blocked stretches by other bots to 'cpu other'.
    fn mark(&mut self, name: &str, t: Option<f64>) {
        let t = t.unwrap_or_else(|| self.now());
        let Some(r) = self.recs.get_mut(name) else {
            return;
        };
        let (a, b) = (r.seg, t);
        r.seg = t;
        if b <= a || r.active {
            return;
        }
        let mut rest = b - a;
        for (f, to, owner, label) in self.blocked.iter().rev() {
            if *to <= a {
                break;
            }
            if owner == &r.name {
                continue;
            }
            let o = b.min(*to) - a.max(*f);
            if o > 0.0 {
                add(r, &format!("cpu other: {label}"), o);
                rest -= o;
            }
        }
        if rest > 0.0 {
            let l = r
                .sub
                .clone()
                .or_else(|| r.stack.last().cloned())
                .unwrap_or_else(|| "other: unlabelled".into());
            add(r, &l, rest);
        }
    }

    /// The bot acted: the pause since its last action is closed (and kept when long enough).
    fn act(&mut self, name: &str, t: Option<f64>) {
        let t = t.unwrap_or_else(|| self.now());
        self.mark(name, Some(t));
        let date = (self.date)();
        let Some(r) = self.recs.get_mut(name) else {
            return;
        };
        let gap = t - r.last;
        if gap > PAUSE_MS && !r.parts.is_empty() {
            let mut parts: Vec<(String, f64)> =
                r.parts.iter().map(|(k, v)| (k.clone(), *v)).collect();
            parts.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut by_class: Vec<(&'static str, f64)> = Vec::new();
            for (l, ms) in &parts {
                let c = class_of(l);
                match by_class.iter_mut().find(|e| e.0 == c) {
                    Some(e) => e.1 += ms,
                    None => by_class.push((c, *ms)),
                }
            }
            by_class.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut cls = by_class.first().map_or("other", |e| e.0);
            if r.after_fail.is_some() && cls != "retry" {
                cls = "retry";
            }
            let p = Pause {
                bot: r.name.clone(),
                at: date,
                ms: js_round(gap),
                cls,
                top: parts[0].0.clone(),
                fail: r.after_fail.clone(),
                parts: parts
                    .iter()
                    .take(4)
                    .map(|(l, ms)| (l.clone(), js_round(*ms)))
                    .collect(),
            };
            self.list.push(p);
            if self.list.len() > 200000 {
                self.list.drain(0..50000);
            }
        }
        if let Some(r) = self.recs.get_mut(name) {
            r.parts.clear();
            r.after_fail = None;
            r.last = t;
        }
    }

    /// Start tracking a bot. Idempotent (false: it was tracked already); [`Pauses::detach`] undoes it.
    pub fn attach(&mut self, name: &str) -> bool {
        if self.recs.contains_key(name) {
            return false;
        }
        let last = self.now();
        let seg = self.now();
        self.recs.insert(
            name.to_string(),
            Rec {
                name: name.to_string(),
                last,
                seg,
                stack: Vec::new(),
                parts: OrdMap::new(),
                active: false,
                after_fail: None,
                pos: None,
                sub: None,
            },
        );
        true
    }
    pub fn detach(&mut self, name: &str) {
        self.recs.remove(name);
    }

    /// The bot sent packet `pname` (`dig_status`: a block_dig's `status`).
    pub fn packet(&mut self, name: &str, pname: &str, dig_status: Option<f64>) {
        self.due();
        if !self.recs.contains_key(name) || !ACTION_PACKETS.contains(&pname) {
            return;
        }
        if pname == "block_dig" {
            match dig_status {
                Some(0.0) => {
                    self.act(name, None);
                    if let Some(r) = self.recs.get_mut(name) {
                        r.active = true;
                    }
                }
                Some(1.0) | Some(2.0) => {
                    let t = self.now();
                    if let Some(r) = self.recs.get_mut(name) {
                        r.active = false;
                        r.seg = t;
                        r.last = t;
                        r.parts.clear();
                        r.after_fail = None;
                    }
                }
                _ => {}
            }
        } else {
            self.act(name, None);
        }
    }
    /// A physics tick of the bot (`pos`: its position, None without an entity): a tick in which it moved is an action.
    pub fn tick(&mut self, name: &str, pos: Option<[f64; 3]>) {
        self.due();
        let Some(p) = pos else {
            return;
        };
        let Some(r) = self.recs.get_mut(name) else {
            return;
        };
        let q = r.pos;
        r.pos = Some(p);
        if let Some(q) = q {
            if (p[0] - q[0]).abs() + (p[1] - q[1]).abs() + (p[2] - q[2]).abs() > 0.03 {
                self.act(name, None);
            }
        }
    }

    /// A `within` whose end comes at time `at` (ms of `now()`): a timer the JS left running when its caller went on (supply's open races
    /// the window with a 5 s sleep; the sleep's label stays until the timer fires). Applied by [`Pauses::due`] at that time.
    pub fn within_end_at(&mut self, w: Within, at: f64) {
        if at <= self.now() {
            self.end_at(w, None);
        } else {
            self.pending.push((at, w));
        }
    }
    /// The timers that fired by now, in their order, each at its own time (every entry point calls it first).
    pub fn due(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let t = self.now();
        loop {
            let mut best: Option<usize> = None;
            for (i, (at, _)) in self.pending.iter().enumerate() {
                if *at <= t && best.is_none_or(|b| *at < self.pending[b].0) {
                    best = Some(i);
                }
            }
            let Some(i) = best else {
                break;
            };
            let (at, w) = self.pending.remove(i);
            self.end_at(w, Some(at));
        }
    }
    fn end_at(&mut self, w: Within, t: Option<f64>) {
        let Some(n) = w.name else {
            return;
        };
        self.mark(&n, t);
        if let Some(r) = self.recs.get_mut(&n) {
            if let Some(i) = r.stack.iter().rposition(|l| *l == w.label) {
                r.stack.remove(i);
            }
        }
    }

    /// `within(label, fn)`: before fn (the label on top of the bot's stack). `name`: the bot whose store the JS ran in (None: none).
    pub fn within_begin(&mut self, name: Option<&str>, label: &str) -> Within {
        self.due();
        let name = name.filter(|n| self.recs.contains_key(*n));
        if let Some(n) = name {
            self.mark(n, None);
            if let Some(r) = self.recs.get_mut(n) {
                r.stack.push(label.to_string());
            }
        }
        Within {
            name: name.map(str::to_string),
            label: label.to_string(),
        }
    }
    /// `within`'s `done` (after fn, also when it threw).
    pub fn within_end(&mut self, w: Within) {
        self.due();
        self.end_at(w, None);
    }

    /// `sync(label, fn)`: before fn.
    pub fn sync_begin(&mut self, name: Option<&str>, label: &str) -> SyncTok {
        let owner = name.unwrap_or("?").to_string();
        let t0 = self.now();
        let within = self.within_begin(name, &format!("cpu: {label}"));
        SyncTok {
            owner,
            label: label.to_string(),
            t0,
            within,
        }
    }
    /// `sync`'s finally.
    pub fn sync_end(&mut self, s: SyncTok) {
        self.within_end(s.within);
        let t1 = self.now();
        self.block(s.t0, t1, &s.owner, &s.label);
    }
    fn block(&mut self, t0: f64, t1: f64, owner: &str, label: &str) {
        if t1 - t0 > BLOCK_MS {
            self.blocked
                .push_back((t0, t1, owner.to_string(), format!("{label} ({owner})")));
            while self.blocked.len() > 4000
                || self.blocked.front().is_some_and(|b| b.1 < t1 - 120000.0)
            {
                self.blocked.pop_front();
            }
        }
    }
    /// A slice of synchronous work measured by the caller (from t0, ms of `now()`).
    pub fn slice(&mut self, name: Option<&str>, label: &str, t0: f64) {
        let t1 = self.now();
        let owner = name.unwrap_or("?").to_string();
        self.block(t0, t1, &owner, label);
    }

    /// A label set from outside the bot's code path, until cleared with None (an empty label clears too).
    pub fn set_sub(&mut self, name: Option<&str>, label: Option<&str>) {
        self.due();
        let Some(n) = name.filter(|n| self.recs.contains_key(*n)) else {
            return;
        };
        let n = n.to_string();
        self.mark(&n, None);
        if let Some(r) = self.recs.get_mut(&n) {
            r.sub = label.filter(|l| !l.is_empty()).map(str::to_string);
        }
    }

    /// The bot's last step failed (why; None or "" is 'failed'): the pause that follows is a retry.
    pub fn failed(&mut self, name: Option<&str>, why: Option<&str>) {
        let Some(r) = name.and_then(|n| self.recs.get_mut(n)) else {
            return;
        };
        let w = why.filter(|w| !w.is_empty()).unwrap_or("failed");
        r.after_fail = Some(slice60(&hash_digits(w)));
    }

    /// How long this bot has gone without an action (ms) and what it is in: a live view of a pause still open.
    pub fn open(&mut self, name: &str, t: Option<f64>) -> Option<Open> {
        self.due();
        let r = self.recs.get(name)?;
        let t = t.unwrap_or_else(|| self.now());
        Some(Open {
            ms: t - r.last,
            stack: r.stack.clone(),
            sub: r.sub.clone(),
            fail: r.after_fail.clone(),
        })
    }

    /// The table: pauses over PAUSE_MS since `since` (Date.now ms), by class and by label.
    pub fn table(&self, since: f64) -> Table {
        let l: Vec<&Pause> = self.list.iter().filter(|p| p.at >= since).collect();
        let mut cls: Vec<(String, (f64, f64))> = Vec::new();
        let mut top: Vec<(String, (f64, f64))> = Vec::new();
        let mut fail: Vec<(String, f64)> = Vec::new();
        let mut ms = 0.0;
        fn acc(v: &mut Vec<(String, (f64, f64))>, k: &str, s: f64) {
            match v.iter_mut().find(|e| e.0 == k) {
                Some(e) => {
                    e.1 .0 += 1.0;
                    e.1 .1 += s;
                }
                None => v.push((k.to_string(), (1.0, s))),
            }
        }
        for p in &l {
            ms += p.ms;
            acc(&mut cls, p.cls, p.ms / 1000.0);
            let lb = trim(&strip_paren(&p.top)).to_string();
            let pre = if p.cls == "bot" { "wait" } else { p.cls };
            let k = if lb.starts_with(pre) {
                lb
            } else {
                format!("{}: {lb}", p.cls)
            };
            acc(&mut top, &k, p.ms / 1000.0);
            if let Some(f) = &p.fail {
                match fail.iter_mut().find(|e| &e.0 == f) {
                    Some(e) => e.1 += 1.0,
                    None => fail.push((f.clone(), 1.0)),
                }
            }
        }
        let r1 = |mut o: Vec<(String, (f64, f64))>| -> Vec<(String, Ns)> {
            o.sort_by(|a, b| {
                b.1 .1
                    .partial_cmp(&a.1 .1)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            o.into_iter()
                .map(|(k, (n, s))| (k, Ns { n, s: js_round(s) }))
                .collect()
        };
        fail.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        fail.truncate(8);
        let mut by_label = r1(top);
        by_label.truncate(14);
        Table {
            pauses: l.len(),
            seconds: js_round(ms / 1000.0),
            by_class: r1(cls),
            by_label,
            retry_after: fail,
        }
    }
}

fn add(r: &mut Rec, label: &str, ms: f64) {
    let k = label.to_string();
    match r.parts.get_mut(&k) {
        Some(v) => *v += ms,
        None => r.parts.set(k, ms),
    }
}

/// `.replace(/-?\d+/g, '#')`
fn hash_digits(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '-' && i + 1 < c.len() && c[i + 1].is_ascii_digit() {
            i += 1;
        }
        if c[i].is_ascii_digit() {
            while i < c.len() && c[i].is_ascii_digit() {
                i += 1;
            }
            out.push('#');
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}
/// `.slice(0, 60)` in UTF-16 code units (a surrogate pair cut in half becomes U+FFFD here; JS keeps the lone surrogate).
fn slice60(s: &str) -> String {
    let u: Vec<u16> = s.encode_utf16().take(60).collect();
    String::from_utf16_lossy(&u)
}
/// `.replace(/\(.*\)$/, '')`: from the leftmost '(' after which no line terminator comes and the text ends with ')'.
fn strip_paren(s: &str) -> String {
    let lt = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    for (i, c) in s.char_indices() {
        if c != '(' {
            continue;
        }
        let rest = &s[i + 1..];
        if rest.ends_with(')') && !rest.chars().any(lt) {
            return s[..i].to_string();
        }
    }
    s.to_string()
}

/// A pause as the JS's JSON (`{bot, at, ms, cls, top, fail, parts}`) for the fixtures and the console.
pub fn pause_json(p: &Pause) -> crate::proto::json::Json {
    use crate::skills::runner::j;
    j::o(vec![
        ("bot", j::s(&p.bot)),
        ("at", j::n(p.at)),
        ("ms", j::n(p.ms)),
        ("cls", j::s(p.cls)),
        ("top", j::s(&p.top)),
        ("fail", j::opt_s(p.fail.as_deref())),
        (
            "parts",
            j::a(
                p.parts
                    .iter()
                    .map(|(l, ms)| j::a(vec![j::s(l), j::n(*ms)]))
                    .collect(),
            ),
        ),
    ])
}

/// `table()` as the JS's JSON.
pub fn table_json(t: &Table) -> crate::proto::json::Json {
    use crate::proto::json::Json;
    use crate::skills::runner::j;
    let ns = |v: &[(String, Ns)]| {
        Json::Obj(
            v.iter()
                .map(|(k, x)| (k.clone(), j::o(vec![("n", j::n(x.n)), ("s", j::n(x.s))])))
                .collect(),
        )
    };
    j::o(vec![
        ("pauses", j::i(t.pauses as i64)),
        ("seconds", j::n(t.seconds)),
        ("byClass", ns(&t.by_class)),
        ("byLabel", ns(&t.by_label)),
        (
            "retryAfter",
            Json::Obj(
                t.retry_after
                    .iter()
                    .map(|(k, n)| (k.clone(), j::n(*n)))
                    .collect(),
            ),
        ),
    ])
}
