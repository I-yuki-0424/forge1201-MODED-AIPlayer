//! Port of src/work/jobs/crew.js: the crew ledger, who does which part of a job, for any number of bots (docs/proposed/WORKERS-v1.md).
//! Pure and deterministic: every method takes `now` (ms) except `adopt`, whose JS default `Date.now()` is the injected [`Clock`].
//!
//! Parity with the JS (L3: scripts/bot/build_crew_fixtures.js -> tests/build_crew_l3.rs) keeps these JS behaviours bit for bit:
//! - the per-unit arrays have their typed-array widths: `attempts` is a `Uint8Array` (the 256th failure wraps it to 0, so a `maxAttempts`
//!   above 255 is never reached), `same` saturates at 250 in the JS itself, `owner` / `avoid` are `Int32Array`s, `until` / `hold` `Float64Array`s;
//! - the Maps and Sets (`regions`, `bots`, `leased`, `lessees`, a bot's `leases`, `inWay`) iterate in insertion order ([`OrdMap`]): which region
//!   wins a tie in `claim`, the order of `reap`'s and `leave`'s releases in the log;
//! - the objects `homes()` and `report().bots` order their keys as JS objects do (index-like bot names first, ascending), and `adopt` walks
//!   `Object.entries` of its map in that order;
//! - all numbers are f64 with JS semantics (`0 * Infinity` is NaN in a score: such a region is only taken when it is the first candidate);
//! - region ids are strings: a bot's home `''` is falsy (`homeId ? ... : null`), so such a bot is not held to it;
//! - `failureSig` slices the words to 60 UTF-16 units (a cut emoji keeps its high surrogate, so two emojis sharing it compare equal) and
//!   spells a missing coordinate `undefined`;
//! - the region hooks `gate` and `pick` are called exactly where and as often as the JS calls them (a stateful hook sees the same calls).
//!
//! Deviations (none reachable from the JS callers): `done` / `fail` on an unknown region return after the side effects the JS has before its
//! TypeError (the bot is registered, `inWay` noted); a unit index outside its region is ignored where the JS would read `undefined` from the
//! typed array and corrupt the counters; the region's `gate` / `pick` cannot throw.

use crate::build::ledger::{wall_clock, Clock};
use crate::proto::json::Json;
use crate::rl::run_env::truthy;
use crate::work::js::{hypot, num_str};
use crate::work::nbtfile::js_entries;
use crate::work::ordmap::OrdMap;
use std::collections::{HashMap, VecDeque};

pub const PENDING: u8 = 0;
pub const LEASED: u8 = 1;
pub const DONE: u8 = 2;
pub const STUCK: u8 = 3;
/// A bot that left (died, disconnected) still keeps its post this long: it comes back to it; after that another bot may take the post over.
pub const KEEP_MS: f64 = 180000.0;
/// Not the unit's fault: no attempt is counted.
pub const BOT_FAULT: [&str; 4] = ["died", "disconnected", "cancelled", "wrong_dimension"];

pub fn bot_fault(reason: &str) -> bool {
    BOT_FAULT.contains(&reason)
}

/// `playerOn(detail)`: the first entry of `detail.unmet` that says another player stands on the block, else None.
pub fn player_on(detail: &Json) -> Option<&Json> {
    if !truthy(detail) {
        return None;
    }
    match detail.get("unmet") {
        Json::Arr(a) => a
            .iter()
            .find(|u| truthy(u) && u.get("need").str() == Some("no_player_on_it")),
        _ => None,
    }
}

/// `isBotSide(reason, detail)`: a failure that says something about where the bot IS or what it lacks, not about the unit.
pub fn is_bot_side(reason: &str, detail: &Json) -> bool {
    bot_fault(reason)
        || reason == "missing_tool"
        || reason == "missing_item"
        || player_on(detail).is_some()
        || (reason == "unreachable"
            && truthy(detail)
            && (detail.get("why").str() == Some("target chunk not loaded")
                || detail.get("botSide") == &Json::Bool(true)))
}

/// `String(v)` of a JSON value (arrays joined with ',', null elements empty, objects `[object Object]`).
fn js_string(v: &Json) -> String {
    match v {
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(x) => num_str(*x),
        Json::Str(s) => s.clone(),
        Json::Arr(a) => join(a),
        Json::Obj(_) => "[object Object]".into(),
    }
}
/// `a.join(',')`.
fn join(a: &[Json]) -> String {
    a.iter()
        .map(|e| {
            if e.is_null() {
                String::new()
            } else {
                js_string(e)
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}
/// `${o.k}`: `undefined` when the key is missing.
fn prop_str(o: &Json, k: &str) -> String {
    if o.has(k) {
        js_string(o.get(k))
    } else {
        "undefined".into()
    }
}

/// [`failure_sig`] as UTF-16 units (exact also when the 60-unit cut splits a surrogate pair).
fn failure_sig16(reason: &str, detail: &Json) -> Option<Vec<u16>> {
    let d = detail;
    let c = if truthy(d.get("cell")) {
        d.get("cell")
    } else {
        d.get("target")
    };
    let integral = matches!(c.get("x"), Json::Num(x) if x.is_finite() && x.fract() == 0.0);
    let cell = if truthy(c) && integral {
        format!(
            "{},{},{}",
            prop_str(c, "x"),
            prop_str(c, "y"),
            prop_str(c, "z")
        )
    } else if let Json::Arr(a) = c {
        join(a)
    } else {
        String::new()
    };
    let stage = if truthy(d.get("stage")) {
        js_string(d.get("stage"))
    } else {
        String::new()
    };
    let words = if truthy(d.get("why")) {
        js_string(d.get("why"))
    } else if truthy(d.get("goal")) {
        js_string(d.get("goal"))
    } else {
        String::new()
    };
    let mut sig: Vec<u16> = format!("{reason}|{stage}|{cell}|").encode_utf16().collect();
    sig.extend(words.encode_utf16().take(60));
    (!cell.is_empty() || truthy(d.get("stage")) || truthy(d.get("why"))).then_some(sig)
}

/// `failureSig(reason, detail)`: what a failure looked like (reason | stage | cell | words); None: not enough to compare. (A lone surrogate
/// of a cut emoji is U+FFFD here; the ledger compares the exact UTF-16 form.)
pub fn failure_sig(reason: &str, detail: &Json) -> Option<String> {
    failure_sig16(reason, detail).map(|s| String::from_utf16_lossy(&s))
}

/// A position `{x, z}` as `claim` and the hooks see it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pos {
    pub x: f64,
    pub z: f64,
}

/// The per-region hooks of `addRegion` (build.js passes them, pit.js does not). A region without hooks, or `has_gate` / `has_pick` false,
/// is the JS `null`.
pub trait RegionHooks: Send {
    fn has_gate(&self) -> bool {
        true
    }
    /// `gate(u, botId, pos)`: may unit u be claimed now by this bot (a build: the cells it hangs on are there)?
    fn gate(&mut self, _u: usize, _bot: &str, _pos: Pos) -> bool {
        true
    }
    fn has_pick(&self) -> bool {
        true
    }
    /// `pick(candidates, {pos, bot})`: the order in which a bot is offered the claimable rows (a build: the nearest first).
    fn pick(&mut self, cands: Vec<usize>, _pos: Pos, _bot: &str) -> Vec<usize> {
        cands
    }
    /// [`RegionHooks::gate`] with what the JS hook reads of the ledger through its job (`job.ledger.regions.get(id)`, `job.ledger.bots`):
    /// build.js's gate reads the region's states and attempts (as they are at that moment of the claim) and the bots.
    fn gate_in(&mut self, u: usize, bot: &str, pos: Pos, _l: &LedgerView<'_>) -> bool {
        self.gate(u, bot, pos)
    }
    /// [`RegionHooks::pick`] with the ledger's view (build.js's posts read the states and the bots).
    fn pick_in(
        &mut self,
        cands: Vec<usize>,
        pos: Pos,
        bot: &str,
        _l: &LedgerView<'_>,
    ) -> Vec<usize> {
        self.pick(cands, pos, bot)
    }
}

/// What a region hook reads of the ledger (see [`RegionHooks::gate_in`]).
pub struct LedgerView<'a> {
    pub state: &'a [u8],
    pub attempts: &'a [u8],
    pub bots: &'a [Bot],
    pub by_id: &'a HashMap<String, usize>,
}
impl LedgerView<'_> {
    /// `ledger.bots.get(id)`
    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.by_id.get(id).and_then(|&i| self.bots.get(i))
    }
}

/// `new Ledger({...})`.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    pub lease_ms: f64,
    pub max_attempts: f64,
    pub crowd: f64,
    pub max_lead: f64,
    pub lanes: bool,
    pub same_limit: f64,
    pub hold_ms: f64,
    pub gate: bool,
    pub no_shun: bool,
    pub lookahead: f64,
}
impl Default for Opts {
    fn default() -> Self {
        Opts {
            lease_ms: 60000.0,
            max_attempts: 3.0,
            crowd: 1e6,
            max_lead: f64::INFINITY,
            lanes: false,
            same_limit: f64::INFINITY,
            hold_ms: 0.0,
            gate: false,
            no_shun: false,
            lookahead: 0.0,
        }
    }
}

/// `addRegion({id, anchor, layers, rows, deps, meta, gate, pick})`.
pub struct RegionSpec<M> {
    pub id: String,
    pub anchor: Pos,
    pub layers: usize,
    pub rows: usize,
    pub deps: Vec<String>,
    pub meta: M,
    pub hooks: Option<Box<dyn RegionHooks>>,
}
impl<M: Default> RegionSpec<M> {
    pub fn new(id: &str, anchor: Pos, layers: usize, rows: usize) -> Self {
        RegionSpec {
            id: id.into(),
            anchor,
            layers,
            rows,
            deps: Vec::new(),
            meta: M::default(),
            hooks: None,
        }
    }
}

/// The bots of the ledger as a hook reads them (beside a region borrowed mutably).
type BotsView<'a> = (&'a [Bot], &'a HashMap<String, usize>);

/// `r.checking`.
#[derive(Clone, Debug, PartialEq)]
pub struct Checking {
    pub bot: String,
    pub layer: usize,
    pub until: f64,
}

pub struct Region<M> {
    pub id: String,
    pub anchor: Pos,
    pub layers: usize,
    pub rows: usize,
    pub deps: Vec<String>,
    pub meta: M,
    pub n: usize,
    pub hooks: Option<Box<dyn RegionHooks>>,
    pub state: Vec<u8>,
    pub attempts: Vec<u8>,
    pub owner: Vec<i32>,
    pub until: Vec<f64>,
    pub avoid: Vec<i32>,
    pub hold: Vec<f64>,
    /// the last failure's signature (UTF-16), see [`failure_sig`]
    pub sig: Vec<Option<Vec<u16>>>,
    pub same: Vec<u8>,
    pub settled: Vec<i32>,
    pub checked: Vec<u8>,
    pub checking: Option<Checking>,
    pub front: usize,
    pub done_n: i64,
    pub stuck_n: i64,
    pub leased_n: i64,
    /// bot idx -> leases it holds here
    pub lessees: OrdMap<i32, i64>,
    pub keeper: i32,
}
impl<M> Region<M> {
    pub fn complete(&self) -> bool {
        self.front >= self.layers
    }
    fn has_gate(&self) -> bool {
        self.hooks.as_ref().is_some_and(|h| h.has_gate())
    }
    fn gate(&mut self, u: usize, bot: &str, pos: Pos, bv: BotsView<'_>) -> bool {
        match &mut self.hooks {
            Some(h) if h.has_gate() => h.gate_in(
                u,
                bot,
                pos,
                &LedgerView {
                    state: &self.state,
                    attempts: &self.attempts,
                    bots: bv.0,
                    by_id: bv.1,
                },
            ),
            _ => true,
        }
    }
    fn others(&self, idx: i32) -> usize {
        self.lessees.len() - usize::from(self.lessees.has(&idx))
    }
    fn is_settled(&self, l: usize, i: i64) -> bool {
        if i < 0 || i >= self.rows as i64 {
            return true;
        }
        let s = self.state[l * self.rows + i as usize];
        s == DONE || s == STUCK
    }
    /// `ok(u)` of `_open`.
    fn ok(&mut self, u: usize, bot: &str, pos: Pos, now: f64, shun: i32, bv: BotsView<'_>) -> bool {
        self.state[u] == PENDING
            && self.avoid[u] != shun
            && self.hold[u] <= now
            && (!self.has_gate() || self.gate(u, bot, pos, bv))
    }
    /// `_open(r, botId, pos, now, shun)`: the claimable rows, (layer, rows), of the front layer, else (lookahead) of a layer below whose
    /// column above is settled.
    fn open(
        &mut self,
        lookahead: f64,
        bot: &str,
        pos: Pos,
        now: f64,
        shun: i32,
        bv: BotsView<'_>,
    ) -> Option<(usize, Vec<usize>)> {
        let (f, rows) = (self.front, self.rows);
        let front: Vec<usize> = (0..rows)
            .filter(|&i| self.ok(f * rows + i, bot, pos, now, shun, bv))
            .collect();
        if !front.is_empty() {
            return Some((f, front));
        }
        // only while a unit of the front layer is still being worked (leased): a settled front waits for its check first
        if !(0..rows).any(|i| self.state[f * rows + i] == LEASED) {
            return None;
        }
        let mut k = 1usize;
        while (k as f64) <= lookahead && f + k < self.layers {
            let ll = f + k;
            let mut out = Vec::new();
            for i in 0..rows {
                let ii = i as i64;
                let allow = (f..ll).all(|l| {
                    self.is_settled(l, ii - 1)
                        && self.is_settled(l, ii)
                        && self.is_settled(l, ii + 1)
                });
                if allow && self.ok(ll * rows + i, bot, pos, now, shun, bv) {
                    out.push(i);
                }
            }
            if !out.is_empty() {
                return Some((ll, out));
            }
            k += 1;
        }
        None
    }
    /// `_advance(r)`: the front moves past every layer that is settled and (gate) checked.
    fn advance(&mut self, gate: bool) {
        while self.front < self.layers
            && self.settled[self.front] == self.rows as i32
            && (!gate || self.checked[self.front] != 0)
        {
            self.front += 1;
        }
    }
    /// `_dropLessee(r, u)`.
    fn drop_lessee(&mut self, u: usize) -> bool {
        let k = self.owner[u];
        let c = self.lessees.get(&k).copied().unwrap_or(1) - 1;
        if c <= 0 {
            self.lessees.delete(&k);
        } else {
            self.lessees.set(k, c);
        }
        self.leased_n -= 1;
        self.leased_n == 0
    }
}

/// `b.skip`: a post this bot gave up.
#[derive(Clone, Debug, PartialEq)]
pub struct Skip {
    pub region: String,
    pub until: f64,
}

#[derive(Clone, Debug)]
pub struct Bot {
    pub id: String,
    pub idx: i32,
    pub last: Option<String>,
    pub home: Option<String>,
    /// the JS key `${region}\0${unit}`
    pub leases: OrdMap<(String, usize), ()>,
    pub done: f64,
    pub failed: f64,
    pub faults: f64,
    pub alive: bool,
    pub left_at: f64,
    pub skip: Option<Skip>,
}

/// An entry of `ledger.stuck`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stuck {
    pub region: String,
    pub unit: usize,
    pub layer: usize,
    pub row: usize,
    pub reason: String,
    pub detail: Json,
}
impl Stuck {
    pub fn to_json(&self) -> Json {
        obj(vec![
            ("region", Json::Str(self.region.clone())),
            ("unit", num(self.unit)),
            ("layer", num(self.layer)),
            ("row", num(self.row)),
            ("reason", Json::Str(self.reason.clone())),
            ("detail", self.detail.clone()),
        ])
    }
}

/// A note of `inWay`: bot `by` found this bot standing on a block of its unit.
#[derive(Clone, Debug, PartialEq)]
pub struct InWay {
    pub at: f64,
    pub by: String,
    pub cell: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClaimUnit {
    pub unit: usize,
    pub layer: usize,
    pub row: usize,
}

/// `claim`'s result.
#[derive(Clone, Debug)]
pub struct Claim<M> {
    pub region: String,
    pub meta: M,
    pub units: Vec<ClaimUnit>,
    pub helper: bool,
}
impl<M> Claim<M> {
    pub fn role(&self) -> &'static str {
        if self.helper {
            "helper"
        } else {
            "owner"
        }
    }
}

/// `needCheck`'s result.
#[derive(Clone, Debug)]
pub struct CheckReq<M> {
    pub region: String,
    pub layer: usize,
    pub meta: M,
}

/// `fail`'s result (the JS returns undefined for a bot-side failure and for a unit that is not the bot's to fail: None).
#[derive(Clone, Debug, PartialEq)]
pub struct FailRes {
    pub parked: bool,
    pub same: u8,
    /// parked: `same_failure` or `attempts`
    pub why: Option<&'static str>,
    /// not parked: `holdMs > 0`
    pub held: Option<bool>,
}
impl FailRes {
    pub fn to_json(&self) -> Json {
        let mut v = vec![
            ("parked", Json::Bool(self.parked)),
            ("same", num(self.same as usize)),
        ];
        if let Some(w) = self.why {
            v.push(("why", Json::Str(w.into())));
        }
        if let Some(h) = self.held {
            v.push(("held", Json::Bool(h)));
        }
        obj(v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub total: f64,
    pub done: f64,
    pub stuck: f64,
    pub leased: f64,
    pub pending: f64,
    pub regions: f64,
    pub regions_done: f64,
    pub finished: bool,
}
impl Progress {
    fn fields(&self) -> Vec<(&'static str, Json)> {
        vec![
            ("total", Json::Num(self.total)),
            ("done", Json::Num(self.done)),
            ("stuck", Json::Num(self.stuck)),
            ("leased", Json::Num(self.leased)),
            ("pending", Json::Num(self.pending)),
            ("regions", Json::Num(self.regions)),
            ("regionsDone", Json::Num(self.regions_done)),
            ("finished", Json::Bool(self.finished)),
        ]
    }
    pub fn to_json(&self) -> Json {
        obj(self.fields())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BotReport {
    pub done: f64,
    pub failed: f64,
    pub faults: f64,
    pub alive: bool,
}

/// `report()`: the progress, a copy of the stuck list, every bot's counts (in JS object key order).
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub progress: Progress,
    pub stuck: Vec<Stuck>,
    pub bots: Vec<(String, BotReport)>,
}
impl Report {
    pub fn to_json(&self) -> Json {
        let mut v = self.progress.fields();
        v[2].1 = Json::Arr(self.stuck.iter().map(Stuck::to_json).collect());
        let bots = self
            .bots
            .iter()
            .map(|(k, b)| {
                (
                    k.clone(),
                    obj(vec![
                        ("done", Json::Num(b.done)),
                        ("failed", Json::Num(b.failed)),
                        ("faults", Json::Num(b.faults)),
                        ("alive", Json::Bool(b.alive)),
                    ]),
                )
            })
            .collect();
        v.push(("bots", Json::Obj(bots)));
        obj(v)
    }
}

fn obj(v: Vec<(&str, Json)>) -> Json {
    Json::Obj(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn num(v: usize) -> Json {
    Json::Num(v as f64)
}
fn s(v: &str) -> Json {
    Json::Str(v.into())
}
/// `Math.max(a, b)`.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}
/// `homeId ? ... : null`: a region id is truthy unless empty.
fn truthy_id(id: &Option<String>) -> Option<&str> {
    id.as_deref().filter(|s| !s.is_empty())
}

/// `claim`'s best candidate: (region id, score, others, (layer, rows)).
type Best = (String, f64, usize, (usize, Vec<usize>));

/// The ledger (JS `class Ledger`). `M` is the regions' `meta`.
pub struct Ledger<M = Json> {
    pub lease_ms: f64,
    pub max_attempts: f64,
    pub crowd: f64,
    pub max_lead: f64,
    pub lanes: bool,
    pub same_limit: f64,
    pub hold_ms: f64,
    pub gate: bool,
    pub no_shun: bool,
    pub lookahead: f64,
    pub regions: OrdMap<String, Region<M>>,
    /// `byIdx` (the JS `bots` Map holds the same bots in the same order: bots are never removed)
    pub bots: Vec<Bot>,
    by_id: HashMap<String, usize>,
    pub stuck: Vec<Stuck>,
    /// regions with at least one live lease (reap scans only these)
    pub leased: OrdMap<String, ()>,
    /// bounded event ring for reports
    pub log: VecDeque<Json>,
    pub in_way: OrdMap<String, InWay>,
    clock: Clock,
}

impl<M: Clone> Ledger<M> {
    pub fn new(o: Opts) -> Self {
        Self::with_clock(o, wall_clock())
    }
    pub fn with_clock(o: Opts, clock: Clock) -> Self {
        Ledger {
            lease_ms: o.lease_ms,
            max_attempts: o.max_attempts,
            crowd: o.crowd,
            max_lead: o.max_lead,
            lanes: o.lanes,
            same_limit: o.same_limit,
            hold_ms: o.hold_ms,
            gate: o.gate,
            no_shun: o.no_shun,
            lookahead: o.lookahead,
            regions: OrdMap::new(),
            bots: Vec::new(),
            by_id: HashMap::new(),
            stuck: Vec::new(),
            leased: OrdMap::new(),
            log: VecDeque::new(),
            in_way: OrdMap::new(),
            clock,
        }
    }

    /// `addRegion`. Err: the JS throws (a region with that id exists, layers or rows below 1).
    pub fn add_region(&mut self, sp: RegionSpec<M>) -> Result<(), String> {
        if self.regions.has(&sp.id) {
            return Err(format!("region {} exists", sp.id));
        }
        if sp.layers < 1 || sp.rows < 1 {
            return Err(format!("region {}: layers/rows", sp.id));
        }
        let n = sp.layers * sp.rows;
        let r = Region {
            id: sp.id.clone(),
            anchor: sp.anchor,
            layers: sp.layers,
            rows: sp.rows,
            deps: sp.deps,
            meta: sp.meta,
            n,
            hooks: sp.hooks,
            state: vec![PENDING; n],
            attempts: vec![0; n],
            owner: vec![-1; n],
            until: vec![0.0; n],
            avoid: vec![-1; n],
            hold: vec![0.0; n],
            sig: vec![None; n],
            same: vec![0; n],
            settled: vec![0; sp.layers],
            checked: vec![0; sp.layers],
            checking: None,
            front: 0,
            done_n: 0,
            stuck_n: 0,
            leased_n: 0,
            lessees: OrdMap::new(),
            keeper: -1,
        };
        self.regions.set(sp.id, r);
        Ok(())
    }

    /// `ledger.bots.get(id)`.
    pub fn get_bot(&self, id: &str) -> Option<&Bot> {
        self.by_id.get(id).map(|&i| &self.bots[i])
    }
    /// `bot(id)`: the bot, created when new; alive again either way. Returns its idx.
    pub fn bot(&mut self, id: &str) -> usize {
        let i = match self.by_id.get(id) {
            Some(&i) => i,
            None => {
                let i = self.bots.len();
                self.bots.push(Bot {
                    id: id.into(),
                    idx: i as i32,
                    last: None,
                    home: None,
                    leases: OrdMap::new(),
                    done: 0.0,
                    failed: 0.0,
                    faults: 0.0,
                    alive: true,
                    left_at: 0.0,
                    skip: None,
                });
                self.by_id.insert(id.into(), i);
                i
            }
        };
        self.bots[i].alive = true;
        i
    }
    pub fn join(&mut self, id: &str) {
        self.bot(id);
    }

    fn present(&self, idx: i32, now: f64) -> bool {
        idx >= 0
            && self
                .bots
                .get(idx as usize)
                .is_some_and(|b| b.alive || now - b.left_at < KEEP_MS)
    }

    /// The bot gives its post up: the range is free for the next bot, this one is not offered it again for `ms` (JS default 600000).
    /// False when it had no post.
    pub fn forfeit(&mut self, bot_id: &str, now: f64, ms: f64) -> bool {
        let Some(&bi) = self.by_id.get(bot_id) else {
            return false;
        };
        let Some(home) = self.bots[bi].home.clone() else {
            return false;
        };
        let mut ev = vec![
            ("t", Json::Num(now)),
            ("ev", s("forfeit")),
            ("bot", s(bot_id)),
        ];
        if let Some(r) = self.regions.get_mut(&home) {
            if r.keeper == bi as i32 {
                r.keeper = -1;
            }
            ev.push(("region", s(&r.id)));
        }
        let b = &mut self.bots[bi];
        b.skip = Some(Skip {
            region: home,
            until: now + ms,
        });
        b.home = None;
        b.last = None;
        self.ev(obj(ev));
        true
    }

    /// `homes()`: { bot: region } for every bot that has a post, in JS object key order.
    pub fn homes(&self) -> Vec<(String, String)> {
        let list: Vec<(String, String)> = self
            .bots
            .iter()
            .filter_map(|b| {
                b.home
                    .as_ref()
                    .filter(|h| self.regions.has(h))
                    .map(|h| (b.id.clone(), h.clone()))
            })
            .collect();
        js_entries(&list)
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    /// `adopt(map, now = Date.now())`: give the bots back their posts after a restart. `map` is the object's key/value assignments in
    /// order (they are walked as `Object.entries` does). Returns how many.
    pub fn adopt(&mut self, map: &[(String, String)], now: Option<f64>) -> usize {
        let now = now.unwrap_or_else(|| (self.clock)());
        let entries: Vec<(String, String)> = js_entries(map)
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let mut n = 0;
        for (id, rid) in entries {
            match self.regions.get(&rid) {
                Some(r) if !r.complete() => {}
                _ => continue,
            }
            let bi = self.bot(&id) as i32;
            let keeper = self.regions.get(&rid).map_or(-1, |r| r.keeper);
            if keeper >= 0 && keeper != bi && self.present(keeper, now) {
                continue;
            }
            self.bots[bi as usize].home = Some(rid.clone());
            if let Some(r) = self.regions.get_mut(&rid) {
                r.keeper = bi;
            }
            n += 1;
        }
        n
    }

    /// `ready(r)`: every dependency is complete (or unknown).
    pub fn ready(&self, r: &Region<M>) -> bool {
        r.deps
            .iter()
            .all(|d| self.regions.get(d).is_none_or(|x| x.complete()))
    }
    pub fn finished(&self) -> bool {
        self.regions.values().all(|r| r.complete())
    }

    /// The done units per region, as ranges `[first, last]` (what the host keeps in state.json across a restart; unit a3c).
    pub fn done_ranges(&self) -> Vec<(String, Vec<[usize; 2]>)> {
        let mut out = Vec::new();
        for r in self.regions.values() {
            let mut rs: Vec<[usize; 2]> = Vec::new();
            for (u, &s) in r.state.iter().enumerate() {
                if s != DONE {
                    continue;
                }
                match rs.last_mut() {
                    Some(l) if l[1] + 1 == u => l[1] = u,
                    _ => rs.push([u, u]),
                }
            }
            if !rs.is_empty() {
                out.push((r.id.clone(), rs));
            }
        }
        out
    }

    /// Marks pending units of a region done again after a restart (no bot, no event): settled as [`Ledger::done`] settles them, so a
    /// gated layer is read again before the front moves past it (the world stays the truth). Returns how many were marked.
    pub fn restore_done(&mut self, rid: &str, units: &[usize]) -> usize {
        let mut n = 0;
        for &u in units {
            let Some(r) = self.regions.get_mut(&rid.to_string()) else {
                return n;
            };
            if u >= r.n || r.state[u] != PENDING {
                continue;
            }
            r.state[u] = DONE;
            r.done_n += 1;
            self.settle(rid, u);
            n += 1;
        }
        n
    }

    fn ev(&mut self, e: Json) {
        if self.log.len() > 500 {
            self.log.pop_front();
        }
        self.log.push_back(e);
    }

    /// `_release(r, u, now)`.
    fn release_unit(&mut self, rid: &str, u: usize, now: f64) {
        let Some(r) = self.regions.get_mut(&rid.to_string()) else {
            return;
        };
        if u >= r.n || r.state[u] != LEASED {
            return;
        }
        let k = r.owner[u];
        if k >= 0 {
            if let Some(b) = self.bots.get_mut(k as usize) {
                b.leases.delete(&(rid.to_string(), u));
            }
        }
        let none = r.drop_lessee(u);
        r.state[u] = PENDING;
        r.owner[u] = -1;
        if none {
            self.leased.delete(&rid.to_string());
        }
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("release")),
            ("region", s(rid)),
            ("unit", num(u)),
        ]));
    }

    /// `_settle(r, u)`.
    fn settle(&mut self, rid: &str, u: usize) {
        let gate = self.gate;
        if let Some(r) = self.regions.get_mut(&rid.to_string()) {
            let l = u / r.rows;
            r.settled[l] += 1;
            r.advance(gate);
        }
    }

    /// Gate: a region whose front layer is fully settled but not checked yet, for `bot_id` to read (None when there is none or another bot
    /// reads it; a reading that takes longer than two minutes goes to the next bot). The bot's own region first. Marks it as being read.
    pub fn need_check(&mut self, bot_id: &str, now: f64) -> Option<CheckReq<M>> {
        if !self.gate {
            return None;
        }
        let bi = self.bot(bot_id);
        let b = &self.bots[bi];
        let home_id = if b.home.is_some() {
            b.home.clone()
        } else {
            b.last.clone()
        };
        let open: Vec<String> = self
            .regions
            .values()
            .filter(|r| {
                r.front < r.layers
                    && r.settled[r.front] == r.rows as i32
                    && r.checked[r.front] == 0
                    && r.checking.as_ref().is_none_or(|c| c.until <= now)
                    && self.ready(r)
            })
            .map(|r| r.id.clone())
            .collect();
        let first = open.first()?;
        let id = open
            .iter()
            .find(|x| Some(x.as_str()) == home_id.as_deref())
            .unwrap_or(first)
            .clone();
        let r = self.regions.get_mut(&id)?;
        r.checking = Some(Checking {
            bot: bot_id.into(),
            layer: r.front,
            until: now + 120000.0,
        });
        let (layer, meta) = (r.front, r.meta.clone());
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("check")),
            ("bot", s(bot_id)),
            ("region", s(&id)),
            ("layer", num(layer)),
        ]));
        Some(CheckReq {
            region: id,
            layer,
            meta,
        })
    }

    /// Is a layer being read right now, or is a unit of a front layer only waiting for its hold to end?
    pub fn check_busy(&self, now: f64) -> bool {
        self.regions.values().any(|r| {
            r.checking.as_ref().is_some_and(|c| c.until > now)
                || (r.front < r.layers && {
                    let base = r.front * r.rows;
                    (0..r.rows).any(|i| r.state[base + i] == PENDING && r.hold[base + i] > now)
                })
        })
    }

    /// The reading is over. `clear`: nothing was left, the layer opens the next one. False when `bot_id` is not reading that layer.
    pub fn check_done(
        &mut self,
        bot_id: &str,
        region_id: &str,
        layer: usize,
        now: f64,
        clear: bool,
    ) -> bool {
        let gate = self.gate;
        let Some(r) = self.regions.get_mut(&region_id.to_string()) else {
            return false;
        };
        match &r.checking {
            Some(c) if c.bot == bot_id && c.layer == layer => {}
            _ => return false,
        }
        r.checking = None;
        if clear {
            if let Some(c) = r.checked.get_mut(layer) {
                *c = 1;
            }
            r.advance(gate);
        }
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("checked")),
            ("bot", s(bot_id)),
            ("region", s(region_id)),
            ("layer", num(layer)),
            ("clear", Json::Bool(clear)),
        ]));
        true
    }

    /// One unit back to pending for another try, whatever it was (done, or parked); `hold_ms`: not claimable for that long (JS default 0).
    /// False when it is pending or leased already.
    pub fn requeue_unit(&mut self, region_id: &str, u: usize, now: f64, hold_ms: f64) -> bool {
        let Some(r) = self.regions.get_mut(&region_id.to_string()) else {
            return false;
        };
        if u >= r.n {
            return false;
        }
        let (was, l) = (r.state[u], u / r.rows);
        if was == DONE {
            r.done_n -= 1;
        } else if was == STUCK {
            r.stuck_n -= 1;
            self.stuck
                .retain(|s| !(s.region == region_id && s.unit == u));
        } else {
            return false;
        }
        r.state[u] = PENDING;
        r.attempts[u] = 0;
        if was != STUCK {
            r.avoid[u] = -1;
        }
        r.owner[u] = -1;
        r.hold[u] = now + hold_ms;
        r.sig[u] = None;
        r.same[u] = 0;
        r.settled[l] -= 1;
        r.checked[l] = 0;
        if l < r.front {
            r.front = l;
        }
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("requeue_unit")),
            ("region", s(region_id)),
            ("unit", num(u)),
        ]));
        true
    }

    /// Expired leases go back to pending.
    pub fn reap(&mut self, now: f64) {
        let ids: Vec<String> = self.leased.keys().cloned().collect();
        for id in ids {
            let mut u = 0;
            while let Some(r) = self.regions.get(&id) {
                if u >= r.n || r.leased_n == 0 {
                    break;
                }
                if r.state[u] == LEASED && r.until[u] <= now {
                    let o = r.owner[u];
                    if o >= 0 {
                        if let Some(b) = self.bots.get_mut(o as usize) {
                            b.faults += 1.0;
                        }
                    }
                    self.release_unit(&id, u, now);
                }
                u += 1;
            }
        }
    }

    /// Keep the bot's leases alive.
    pub fn heartbeat(&mut self, bot_id: &str, now: f64) {
        let Some(&bi) = self.by_id.get(bot_id) else {
            return;
        };
        let lease_ms = self.lease_ms;
        for (rid, u) in self.bots[bi].leases.keys() {
            if let Some(r) = self.regions.get_mut(&rid.to_string()) {
                if r.state[*u] == LEASED && r.owner[*u] == bi as i32 {
                    r.until[*u] = now + lease_ms;
                }
            }
        }
    }

    /// Give `bot_id` (standing at `pos`) up to `batch` units (JS default 1), or None when nothing is claimable right now.
    pub fn claim(&mut self, bot_id: &str, pos: Pos, now: f64, batch: f64) -> Option<Claim<M>> {
        self.reap(now);
        let bi = self.bot(bot_id);
        let idx = bi as i32;
        let alive = self.bots.iter().filter(|x| x.alive).count();
        let (bhome, blast, bskip) = {
            let b = &self.bots[bi];
            (b.home.clone(), b.last.clone(), b.skip.clone())
        };
        let home_id = if bhome.is_some() { &bhome } else { &blast };
        let home_r = truthy_id(home_id).and_then(|h| self.regions.get(&h.to_string()));
        let stay_home = home_r.is_some_and(|r| !r.complete());
        let shared_home = stay_home && home_r.is_some_and(|r| r.others(idx) > 0);
        let home_rid = home_r.map(|r| r.id.clone());
        let shun = if !self.no_shun && alive > 1 && !(stay_home && self.lanes && !shared_home) {
            idx
        } else {
            -2
        };
        let mut min_front = f64::INFINITY;
        if self.max_lead != f64::INFINITY {
            for r in self.regions.values() {
                if r.front < r.layers && (r.front as f64) < min_front {
                    min_front = r.front as f64;
                }
            }
        }
        let post_done = home_r.is_some_and(|r| r.complete());
        let ids: Vec<String> = self.regions.keys().cloned().collect();
        // best: (region id, score, others, (layer, rows))
        let mut best: Option<Best> = None;
        for pass in [0, 1] {
            if best.is_some() {
                break;
            }
            for id in &ids {
                let Some(r) = self.regions.get(id) else {
                    continue;
                };
                if stay_home && home_rid.as_deref() != Some(id.as_str()) {
                    continue;
                }
                if r.front >= r.layers || !self.ready(r) {
                    continue;
                }
                if bskip
                    .as_ref()
                    .is_some_and(|sk| sk.region == r.id && sk.until > now)
                {
                    continue;
                }
                if pass == 0
                    && r.keeper >= 0
                    && r.keeper != idx
                    && self.present(r.keeper, now)
                    && !post_done
                {
                    continue;
                }
                if self.max_lead != f64::INFINITY && r.front as f64 - min_front > self.max_lead {
                    continue;
                }
                let lookahead = self.lookahead;
                let Some(r) = self.regions.get_mut(id) else {
                    continue;
                };
                let Some(open) =
                    r.open(lookahead, bot_id, pos, now, shun, (&self.bots, &self.by_id))
                else {
                    continue;
                };
                let pending = open.1.len() as f64;
                let others = r.others(idx);
                let d = hypot(r.anchor.x - pos.x, r.anchor.z - pos.z);
                let home = if bhome.as_deref() == Some(id.as_str())
                    || (bhome.is_none() && blast.as_deref() == Some(id.as_str()))
                {
                    -1e12
                } else {
                    0.0
                };
                let score = home + others as f64 * self.crowd + d - pending * 1e-6;
                if best.as_ref().is_none_or(|b| score < b.1) {
                    best = Some((id.clone(), score, others, open));
                }
            }
        }
        let (rid, _, others, (layer, rows)) = best?;
        let lease_ms = self.lease_ms;
        let r = self.regions.get_mut(&rid)?;
        let base = layer * r.rows;
        let helper = if r.keeper >= 0 {
            r.keeper != idx
        } else {
            others > 0 && !r.lessees.has(&idx)
        };
        let mut order = rows;
        if helper {
            order.reverse();
        }
        if let Some(h) = r.hooks.as_mut().filter(|h| h.has_pick()) {
            let lv = LedgerView {
                state: &r.state,
                attempts: &r.attempts,
                bots: &self.bots,
                by_id: &self.by_id,
            };
            order = h.pick_in(order, pos, bot_id, &lv);
        }
        let mut units = Vec::new();
        for i in order {
            if units.len() as f64 >= batch {
                break;
            }
            let u = base + i;
            if u >= r.n
                || r.state[u] != PENDING
                || r.avoid[u] == shun
                || r.hold[u] > now
                || (r.has_gate() && !r.gate(u, bot_id, pos, (&self.bots, &self.by_id)))
            {
                continue;
            }
            r.state[u] = LEASED;
            r.owner[u] = idx;
            r.until[u] = now + lease_ms;
            r.leased_n += 1;
            let c = r.lessees.get(&idx).copied().unwrap_or(0);
            r.lessees.set(idx, c + 1);
            self.bots[bi].leases.set((rid.clone(), u), ());
            units.push(ClaimUnit {
                unit: u,
                layer,
                row: i,
            });
        }
        let meta = r.meta.clone();
        if !helper && self.bots[bi].home.is_none() {
            r.keeper = idx;
        }
        self.leased.set(rid.clone(), ());
        let b = &mut self.bots[bi];
        b.last = Some(rid.clone());
        if b.home.is_none() && !helper {
            b.home = Some(rid.clone());
        }
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("claim")),
            ("bot", s(bot_id)),
            ("region", s(&rid)),
            (
                "units",
                Json::Arr(units.iter().map(|x| num(x.unit)).collect()),
            ),
            ("helper", Json::Bool(helper)),
        ]));
        Some(Claim {
            region: rid,
            meta,
            units,
            helper,
        })
    }

    /// The bot hands a unit back unfinished: pending again, no attempt counted, not claimable for `hold_ms` (JS default 0).
    pub fn release(
        &mut self,
        bot_id: &str,
        region_id: &str,
        u: usize,
        now: f64,
        hold_ms: f64,
    ) -> bool {
        let bi = self.bot(bot_id) as i32;
        match self.regions.get(&region_id.to_string()) {
            Some(r) if u < r.n && r.state[u] == LEASED && r.owner[u] == bi => {}
            _ => return false,
        }
        self.release_unit(region_id, u, now);
        if let Some(r) = self.regions.get_mut(&region_id.to_string()) {
            r.hold[u] = now + hold_ms;
        }
        true
    }

    /// The unit is done (accepted also after the lease expired or went to another bot: units are idempotent).
    pub fn done(&mut self, bot_id: &str, region_id: &str, u: usize, now: f64) {
        let bi = self.bot(bot_id);
        let Some(r) = self.regions.get_mut(&region_id.to_string()) else {
            return;
        };
        if u >= r.n {
            return;
        }
        let was = r.state[u];
        if was == DONE {
            return;
        }
        if was == LEASED {
            let o = r.owner[u];
            if o >= 0 {
                if let Some(ob) = self.bots.get_mut(o as usize) {
                    ob.leases.delete(&(region_id.to_string(), u));
                }
            }
            if r.drop_lessee(u) {
                self.leased.delete(&region_id.to_string());
            }
        }
        let Some(r) = self.regions.get_mut(&region_id.to_string()) else {
            return;
        };
        if was == STUCK {
            r.stuck_n -= 1;
        }
        r.state[u] = DONE;
        r.owner[u] = -1;
        r.done_n += 1;
        if was == STUCK {
            self.stuck
                .retain(|s| !(s.region == region_id && s.unit == u));
        } else {
            self.settle(region_id, u);
        }
        self.bots[bi].done += 1.0;
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("done")),
            ("bot", s(bot_id)),
            ("region", s(region_id)),
            ("unit", num(u)),
        ]));
    }

    /// The unit failed with `reason` (a runner reason). Bot-side reasons do not count against the unit. None: a bot-side failure or not
    /// the bot's unit to fail (the JS undefined).
    pub fn fail(
        &mut self,
        bot_id: &str,
        region_id: &str,
        u: usize,
        reason: &str,
        now: f64,
        detail: &Json,
    ) -> Option<FailRes> {
        let reason = if is_bot_side(reason, detail) {
            "cancelled"
        } else {
            reason
        };
        let bi = self.bot(bot_id);
        let idx = bi as i32;
        let on = player_on(detail);
        if let Some(Json::Str(p)) = on.map(|o| o.get("player")) {
            if !p.is_empty() && p != bot_id {
                let cell = on
                    .map(|o| o.get("cell"))
                    .filter(|c| truthy(c))
                    .cloned()
                    .unwrap_or(Json::Null);
                self.in_way.set(
                    p.clone(),
                    InWay {
                        at: now,
                        by: bot_id.into(),
                        cell,
                    },
                );
            }
        }
        let r = self.regions.get(&region_id.to_string())?;
        if u >= r.n {
            return None;
        }
        let st = r.state[u];
        if st == DONE || st == STUCK || (st == LEASED && r.owner[u] != idx) {
            return None;
        }
        if st == LEASED {
            self.release_unit(region_id, u, now);
        }
        let r = self.regions.get_mut(&region_id.to_string())?;
        if on.is_some() && r.state[u] == PENDING {
            let h = if r.hold[u] == 0.0 || r.hold[u].is_nan() {
                0.0
            } else {
                r.hold[u]
            };
            r.hold[u] = js_max(h, now + 5000.0);
        }
        if bot_fault(reason) {
            self.bots[bi].faults += 1.0;
            return None;
        }
        self.bots[bi].failed += 1.0;
        r.attempts[u] = r.attempts[u].wrapping_add(1);
        r.avoid[u] = idx;
        let sig = failure_sig16(reason, detail);
        r.same[u] = if sig.is_some() && sig == r.sig[u] {
            250.min(r.same[u] + 1)
        } else {
            1
        };
        r.sig[u] = sig;
        let same = r.same[u];
        if self.hold_ms != 0.0 && !self.hold_ms.is_nan() {
            r.hold[u] = now + self.hold_ms * 8f64.min(2f64.powi(same as i32 - 1));
        }
        let parked = r.attempts[u] as f64 >= self.max_attempts || same as f64 >= self.same_limit;
        let (rows, ev_same) = (r.rows, same);
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("fail")),
            ("bot", s(bot_id)),
            ("region", s(region_id)),
            ("unit", num(u)),
            ("reason", s(reason)),
            ("same", num(ev_same as usize)),
        ]));
        if parked {
            if let Some(r) = self.regions.get_mut(&region_id.to_string()) {
                r.state[u] = STUCK;
                r.stuck_n += 1;
            }
            self.settle(region_id, u);
            self.stuck.push(Stuck {
                region: region_id.into(),
                unit: u,
                layer: u / rows,
                row: u % rows,
                reason: reason.into(),
                detail: detail.clone(),
            });
            let why = if same as f64 >= self.same_limit {
                "same_failure"
            } else {
                "attempts"
            };
            return Some(FailRes {
                parked: true,
                same,
                why: Some(why),
                held: None,
            });
        }
        Some(FailRes {
            parked: false,
            same,
            why: None,
            held: Some(self.hold_ms > 0.0),
        })
    }

    /// Was bot `bot_id` in another bot's way in the last minute? Returns that note once, else None.
    pub fn take_in_way(&mut self, bot_id: &str, now: f64) -> Option<InWay> {
        let w = self.in_way.delete(&bot_id.to_string())?;
        (now - w.at <= 60000.0).then_some(w)
    }

    /// The bot is gone (disconnect, death handled elsewhere): its units are free at once, nothing is counted against them.
    pub fn leave(&mut self, bot_id: &str, now: f64) {
        let Some(&bi) = self.by_id.get(bot_id) else {
            return;
        };
        let keys: Vec<(String, usize)> = self.bots[bi].leases.keys().cloned().collect();
        for (rid, u) in keys {
            self.release_unit(&rid, u, now);
        }
        for (_, r) in self.regions.iter_mut() {
            if r.checking.as_ref().is_some_and(|c| c.bot == bot_id) {
                r.checking = None;
            }
        }
        let b = &mut self.bots[bi];
        b.alive = false;
        b.last = None;
        b.left_at = now;
    }

    /// Give every stuck unit another round of attempts; `retriable` leaves out the ones a retry cannot help. Returns how many.
    pub fn requeue_stuck(&mut self, now: f64, retriable: &mut dyn FnMut(&Stuck) -> bool) -> usize {
        let mut n = 0;
        let mut keep = Vec::new();
        for st in std::mem::take(&mut self.stuck) {
            if !retriable(&st) {
                keep.push(st);
                continue;
            }
            if let Some(r) = self.regions.get_mut(&st.region) {
                let u = st.unit;
                r.state[u] = PENDING;
                r.attempts[u] = 0;
                r.avoid[u] = -1;
                r.hold[u] = 0.0;
                r.sig[u] = None;
                r.same[u] = 0;
                r.stuck_n -= 1;
                r.settled[st.layer] -= 1;
                r.checked[st.layer] = 0;
                if st.layer < r.front {
                    r.front = st.layer;
                }
            }
            n += 1;
        }
        self.stuck.extend(keep);
        if n > 0 {
            self.ev(obj(vec![
                ("t", Json::Num(now)),
                ("ev", s("requeue")),
                ("n", num(n)),
            ]));
        }
        n
    }

    /// A finished unit turns out not to be in its intended state: back to pending. False for a unit that is not done.
    pub fn reopen(&mut self, region_id: &str, u: usize, now: f64) -> bool {
        let Some(r) = self.regions.get_mut(&region_id.to_string()) else {
            return false;
        };
        if u >= r.n || r.state[u] != DONE {
            return false;
        }
        r.state[u] = PENDING;
        r.attempts[u] = 0;
        r.avoid[u] = -1;
        r.owner[u] = -1;
        r.hold[u] = 0.0;
        r.sig[u] = None;
        r.same[u] = 0;
        r.done_n -= 1;
        let l = u / r.rows;
        r.settled[l] -= 1;
        r.checked[l] = 0;
        if l < r.front {
            r.front = l;
        }
        self.ev(obj(vec![
            ("t", Json::Num(now)),
            ("ev", s("reopen")),
            ("region", s(region_id)),
            ("unit", num(u)),
        ]));
        true
    }

    pub fn progress(&self) -> Progress {
        let (mut total, mut done, mut stuck, mut leased, mut rd) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for r in self.regions.values() {
            total += r.n as f64;
            done += r.done_n as f64;
            stuck += r.stuck_n as f64;
            leased += r.leased_n as f64;
            if r.complete() {
                rd += 1.0;
            }
        }
        Progress {
            total,
            done,
            stuck,
            leased,
            pending: total - done - stuck - leased,
            regions: self.regions.len() as f64,
            regions_done: rd,
            finished: self.finished(),
        }
    }

    pub fn report(&self) -> Report {
        let list: Vec<(String, BotReport)> = self
            .bots
            .iter()
            .map(|b| {
                (
                    b.id.clone(),
                    BotReport {
                        done: b.done,
                        failed: b.failed,
                        faults: b.faults,
                        alive: b.alive,
                    },
                )
            })
            .collect();
        Report {
            progress: self.progress(),
            stuck: self.stuck.clone(),
            bots: js_entries(&list)
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }
}

/// The worker's view of the ledger (work/bot/worker.rs `Ledger`, the calls worker.js makes). Region ids travel as JSON strings, positions
/// as `[x, z]`; a unit's `data` is the JS unit object `{unit, layer, row}`; `fail`'s undefined (bot-side, or not this bot's unit) is the
/// default `FailInfo` (nothing parked, nothing held), as worker.js reads `fi && fi.parked` / `fi && fi.held`.
impl<M: Clone + Send + crate::work::bot::worker::MetaJson> crate::work::bot::worker::Ledger
    for Ledger<M>
{
    fn join(&mut self, id: &str) {
        Ledger::join(self, id)
    }
    fn leave(&mut self, id: &str, now: f64) {
        Ledger::leave(self, id, now)
    }
    fn heartbeat(&mut self, id: &str, now: f64) {
        Ledger::heartbeat(self, id, now)
    }
    fn lease_ms(&self) -> f64 {
        self.lease_ms
    }
    fn claim(
        &mut self,
        id: &str,
        pos: [f64; 2],
        now: f64,
        batch: f64,
    ) -> Option<crate::work::bot::worker::Claim> {
        let c = Ledger::claim(
            self,
            id,
            Pos {
                x: pos[0],
                z: pos[1],
            },
            now,
            batch,
        )?;
        Some(crate::work::bot::worker::Claim {
            region: Json::Str(c.region.clone()),
            meta: c.meta.meta_json(),
            role: s(c.role()),
            units: c
                .units
                .iter()
                .map(|u| crate::work::bot::worker::Unit {
                    unit: u.unit as i64,
                    data: obj(vec![
                        ("unit", num(u.unit)),
                        ("layer", num(u.layer)),
                        ("row", num(u.row)),
                    ]),
                })
                .collect(),
        })
    }
    fn gate(&self) -> bool {
        self.gate
    }
    fn need_check(&mut self, id: &str, now: f64) -> Option<crate::work::bot::worker::Check> {
        let c = Ledger::need_check(self, id, now)?;
        Some(crate::work::bot::worker::Check {
            region: Json::Str(c.region),
            layer: c.layer as i64,
            meta: c.meta.meta_json(),
        })
    }
    fn check_done(&mut self, id: &str, region: &Json, layer: i64, now: f64, ok: bool) {
        if let (Some(r), Ok(l)) = (region.str(), usize::try_from(layer)) {
            Ledger::check_done(self, id, r, l, now, ok);
        }
    }
    fn finished(&self) -> bool {
        Ledger::finished(self)
    }
    fn leased(&self) -> usize {
        self.progress().leased as usize
    }
    fn check_busy(&self, now: f64) -> bool {
        Ledger::check_busy(self, now)
    }
    fn take_in_way(&mut self, id: &str, now: f64) -> Option<Json> {
        let w = Ledger::take_in_way(self, id, now)?;
        Some(obj(vec![
            ("at", Json::Num(w.at)),
            ("by", s(&w.by)),
            ("cell", w.cell),
        ]))
    }
    fn release(&mut self, id: &str, region: &Json, unit: i64, now: f64, hold_ms: f64) {
        if let (Some(r), Ok(u)) = (region.str(), usize::try_from(unit)) {
            Ledger::release(self, id, r, u, now, hold_ms);
        }
    }
    fn done(&mut self, id: &str, region: &Json, unit: i64, now: f64) {
        if let (Some(r), Ok(u)) = (region.str(), usize::try_from(unit)) {
            Ledger::done(self, id, r, u, now);
        }
    }
    fn fail(
        &mut self,
        id: &str,
        region: &Json,
        unit: i64,
        reason: &str,
        now: f64,
        detail: &Json,
    ) -> crate::work::bot::worker::FailInfo {
        let (Some(r), Ok(u)) = (region.str(), usize::try_from(unit)) else {
            return Default::default();
        };
        match Ledger::fail(self, id, r, u, reason, now, detail) {
            None => Default::default(),
            Some(f) => crate::work::bot::worker::FailInfo {
                parked: f.parked,
                held: f.held == Some(true),
                why: f.why.map_or(Json::Null, s),
            },
        }
    }
    fn forfeit(&mut self, id: &str, now: f64) -> bool {
        Ledger::forfeit(self, id, now, 600000.0)
    }
}

/// The pit's reads of the ledger (jobs/pit.rs `PitLedger`: `ledger.regions.get(id)`'s rows / n / doneN and `state[u]`, `requeueUnit`, `reopen`).
impl<M: Clone> crate::work::jobs::pit::PitLedger for Ledger<M> {
    fn region(&self, id: &str) -> Option<(i64, i64, i64)> {
        let r = self.regions.get(&id.to_string())?;
        Some((r.rows as i64, r.n as i64, r.done_n))
    }
    fn state(&self, id: &str, u: i64) -> u8 {
        self.regions
            .get(&id.to_string())
            .and_then(|r| {
                usize::try_from(u)
                    .ok()
                    .and_then(|u| r.state.get(u).copied())
            })
            .unwrap_or(PENDING)
    }
    fn requeue_unit(&mut self, id: &str, u: i64, now: f64, hold_ms: f64) -> bool {
        usize::try_from(u).is_ok_and(|u| Ledger::requeue_unit(self, id, u, now, hold_ms))
    }
    fn reopen(&mut self, id: &str, u: i64, now: f64) -> bool {
        usize::try_from(u).is_ok_and(|u| Ledger::reopen(self, id, u, now))
    }
}

#[cfg(test)]
mod tests {
    //! The Ledger cases of tests/test_work_pure.js, test_work_gate_pure.js, test_work_posts_pure.js and the ledger part of
    //! tests/test_pit_trees_pure.js (the job's end after a death: a 1x1 region, claim, done, finished).
    use super::*;

    const P: Pos = Pos { x: 0.0, z: 0.0 };
    fn at(x: f64) -> Pos {
        Pos { x, z: 0.0 }
    }
    fn mk(o: Opts) -> Ledger<Json> {
        Ledger::new(o)
    }
    fn add(l: &mut Ledger<Json>, id: &str, x: f64, layers: usize, rows: usize) {
        l.add_region(RegionSpec::new(id, at(x), layers, rows))
            .unwrap();
    }
    fn rows(c: &Claim<Json>) -> Vec<usize> {
        c.units.iter().map(|u| u.row).collect()
    }
    fn st<'a>(l: &'a Ledger<Json>, id: &str) -> &'a Region<Json> {
        l.regions.get(&id.to_string()).unwrap()
    }
    const NO: &Json = &Json::Null;

    #[test]
    fn layers_wait_helpers_take_the_tail_late_results_are_accepted() {
        let mut l = mk(Opts {
            lease_ms: 1000.0,
            ..Opts::default()
        });
        add(&mut l, "a", 0.0, 2, 4);
        let a = l.claim("b1", P, 0.0, 2.0).unwrap();
        assert_eq!(rows(&a), vec![0, 1]);
        assert_eq!(a.role(), "owner");
        let h = l.claim("b2", P, 1.0, 1.0).unwrap();
        assert_eq!(h.role(), "helper");
        assert_eq!(rows(&h), vec![3], "the helper starts at the far end");
        let last = l.claim("b3", P, 2.0, 1.0).unwrap();
        assert_eq!(rows(&last), vec![2]);
        assert!(l.claim("b4", P, 3.0, 1.0).is_none(), "layer 1 waits");
        for (b, c) in [("b1", &a), ("b2", &h), ("b3", &last)] {
            for u in &c.units {
                l.done(b, "a", u.unit, 4.0);
            }
        }
        assert_eq!(l.claim("b4", P, 5.0, 1.0).unwrap().units[0].layer, 1);
        let u = l.claim("b1", P, 6.0, 1.0).unwrap().units[0].unit;
        let taken = l.claim("b2", P, 6.0 + 5000.0, 1.0);
        l.done("b1", "a", u, 6.0 + 5001.0);
        l.done("b2", "a", u, 6.0 + 5002.0);
        assert_eq!(st(&l, "a").state[u], DONE);
        assert_eq!(st(&l, "a").done_n, 5);
        assert!(taken.is_some());
    }

    #[test]
    fn a_failing_unit_goes_to_another_bot_and_gets_stuck() {
        let mut l = mk(Opts::default());
        add(&mut l, "r", 0.0, 2, 1);
        for b in ["A", "B", "C"] {
            l.join(b);
        }
        let c1 = l.claim("A", P, 0.0, 1.0).unwrap();
        l.fail("A", "r", c1.units[0].unit, "unreachable", 1.0, NO);
        assert!(
            l.claim("A", P, 2.0, 1.0).is_none(),
            "not offered again while others live"
        );
        let c2 = l.claim("B", P, 3.0, 1.0).unwrap();
        l.fail("B", "r", c2.units[0].unit, "not_visible", 4.0, NO);
        let c3 = l.claim("C", P, 5.0, 1.0).unwrap();
        let cell = Json::parse(r#"{"cell":[1,2,3]}"#).unwrap();
        l.fail("C", "r", c3.units[0].unit, "stuck", 6.0, &cell);
        assert_eq!(l.stuck.len(), 1);
        assert_eq!(l.stuck[0].reason, "stuck");
        let below = l.claim("A", P, 7.0, 1.0).unwrap();
        assert_eq!(below.units[0].layer, 1, "stuck counts as settled");
        let bu = below.units[0].unit;
        l.fail("A", "r", bu, "cancelled", 7.1, NO);
        let far = l.claim("B", P, 7.5, 1.0).unwrap().units[0].unit;
        let why = Json::parse(r#"{"why":"target chunk not loaded"}"#).unwrap();
        l.fail("B", "r", far, "unreachable", 7.6, &why);
        assert_eq!(st(&l, "r").attempts[far], 0);
        let worn = l.claim("B", P, 7.7, 1.0).unwrap().units[0].unit;
        let blk = Json::parse(r#"{"block":"stone"}"#).unwrap();
        l.fail("B", "r", worn, "missing_tool", 7.8, &blk);
        assert_eq!(st(&l, "r").attempts[worn], 0);
        l.fail("A", "r", bu, "died", 8.0, NO);
        assert_eq!(st(&l, "r").attempts[bu], 0);
        assert!(
            l.claim("B", P, 9.0, 1.0).is_some(),
            "back in the pool at once"
        );
        l.leave("B", 10.0);
        let again = l.claim("C", P, 11.0, 1.0).unwrap();
        l.done("C", "r", again.units[0].unit, 12.0);
        assert!(l.finished());
    }

    #[test]
    fn max_lead_the_fast_lane_waits() {
        let mut l = mk(Opts {
            lease_ms: 1e9,
            max_lead: 1.0,
            ..Opts::default()
        });
        add(&mut l, "a", 0.0, 6, 1);
        add(&mut l, "b", 50.0, 6, 1);
        let take = |l: &mut Ledger<Json>, bot: &str, p: Pos| {
            l.claim(bot, p, 0.0, 1.0)
                .map(|c| (c.region.clone(), c.units[0].layer, c.units[0].unit))
        };
        let c = take(&mut l, "A", P).unwrap();
        assert_eq!((c.0.as_str(), c.1), ("a", 0));
        l.done("A", "a", c.2, 0.0);
        let c = take(&mut l, "A", P).unwrap();
        assert_eq!((c.0.as_str(), c.1), ("a", 1));
        l.done("A", "a", c.2, 0.0);
        assert!(take(&mut l, "A", P).is_none(), "A waits at home");
        let c = take(&mut l, "B", at(50.0)).unwrap();
        assert_eq!((c.0.as_str(), c.1), ("b", 0));
        l.done("B", "b", c.2, 0.0);
        let c = take(&mut l, "A", P).unwrap();
        assert_eq!((c.0.as_str(), c.1), ("a", 2));
    }

    #[test]
    fn only_a_bot_whose_range_is_finished_helps() {
        let mut l = mk(Opts {
            lease_ms: 1e9,
            max_lead: 1.0,
            ..Opts::default()
        });
        for (id, x) in [("h", 0.0), ("n1", 20.0), ("n2", 40.0)] {
            add(&mut l, id, x, 3, 2);
        }
        let a = l.claim("A", P, 0.0, 1.0).unwrap();
        let b = l.claim("B", at(20.0), 0.0, 1.0).unwrap();
        let c = l.claim("C", at(40.0), 0.0, 1.0).unwrap();
        assert_eq!([&a.region, &b.region, &c.region], ["h", "n1", "n2"]);
        l.done("A", "h", a.units[0].unit, 1.0);
        let m = l.claim("A", P, 0.0, 1.0).unwrap();
        assert_eq!(m.region, "h");
        l.done("A", "h", m.units[0].unit, 2.0);
        for _ in 0..2 {
            let m = l.claim("A", P, 0.0, 1.0).unwrap();
            assert_eq!((m.region.as_str(), m.role()), ("h", "owner"));
            l.done("A", "h", m.units[0].unit, 3.0);
        }
        assert!(l.claim("A", P, 0.0, 1.0).is_none(), "no helping yet");
        l.done("B", "n1", b.units[0].unit, 4.0);
        let m = l.claim("B", at(20.0), 0.0, 1.0).unwrap();
        l.done("B", "n1", m.units[0].unit, 5.0);
        l.done("C", "n2", c.units[0].unit, 6.0);
        let m = l.claim("C", at(40.0), 0.0, 1.0).unwrap();
        l.done("C", "n2", m.units[0].unit, 7.0);
        for _ in 0..2 {
            let m = l.claim("A", P, 0.0, 1.0).unwrap();
            assert_eq!((m.region.as_str(), m.role()), ("h", "owner"));
            l.done("A", "h", m.units[0].unit, 8.0);
        }
        let help = l.claim("A", P, 0.0, 1.0).unwrap();
        assert!(help.region == "n1" || help.region == "n2");
    }

    #[test]
    fn gate_the_layer_below_waits_for_the_check() {
        let mut l = mk(Opts {
            gate: true,
            ..Opts::default()
        });
        add(&mut l, "r", 0.0, 2, 2);
        l.join("A");
        l.join("B");
        let a = l.claim("A", P, 0.0, 2.0).unwrap();
        assert_eq!(a.units.len(), 2);
        for u in &a.units {
            l.done("A", "r", u.unit, 1.0);
        }
        assert!(l.claim("B", P, 2.0, 1.0).is_none(), "settled but not read");
        let ck = l.need_check("B", 3.0).unwrap();
        assert_eq!((ck.region.as_str(), ck.layer), ("r", 0));
        assert!(l.need_check("A", 4.0).is_none(), "one reader at a time");
        assert!(l.check_busy(5.0));
        assert!(
            !l.check_done("A", "r", 0, 6.0, true),
            "only the reader may close it"
        );
        assert!(l.check_done("B", "r", 0, 6.0, true));
        let b = l.claim("B", P, 7.0, 2.0).unwrap();
        assert_eq!(b.units[0].layer, 1);
        for u in &b.units {
            l.done("B", "r", u.unit, 8.0);
        }
        assert!(!l.finished(), "the last layer is read too");
        let c2 = l.need_check("A", 9.0).unwrap();
        assert_eq!(c2.layer, 1);
        l.check_done("A", "r", 1, 10.0, true);
        assert!(l.finished());
        assert!(l.need_check("A", 11.0).is_none());
    }

    #[test]
    fn gate_a_unit_sent_back_closes_the_layer_again() {
        let mut l = mk(Opts {
            gate: true,
            max_attempts: 1.0,
            ..Opts::default()
        });
        add(&mut l, "r", 0.0, 2, 2);
        l.join("A");
        let c = l.claim("A", P, 0.0, 2.0).unwrap();
        let (u0, u1) = (c.units[0].unit, c.units[1].unit);
        l.done("A", "r", u0, 1.0);
        let d = Json::parse(r#"{"stage":"mine","cell":{"x":1,"y":1,"z":1}}"#).unwrap();
        l.fail("A", "r", u1, "timeout", 1.0, &d);
        assert_eq!(l.stuck.len(), 1);
        assert!(l.claim("A", P, 2.0, 1.0).is_none());
        assert!(l.need_check("A", 3.0).is_some());
        assert!(l.requeue_unit("r", u1, 4.0, 1000.0));
        assert!(l.requeue_unit("r", u0, 4.0, 0.0));
        assert_eq!(l.stuck.len(), 0);
        l.check_done("A", "r", 0, 4.0, false);
        assert_eq!(l.claim("A", P, 5.0, 1.0).unwrap().units.len(), 1);
        assert!(
            !l.requeue_unit("r", u0, 6.0, 0.0),
            "a leased unit is not sent back"
        );
        l.leave("A", 6.0);
        l.join("A");
        assert!(l.need_check("A", 7.0).is_none());
        let mut n = mk(Opts::default());
        add(&mut n, "r", 0.0, 2, 1);
        n.join("A");
        let c = n.claim("A", P, 0.0, 1.0).unwrap();
        n.done("A", "r", c.units[0].unit, 1.0);
        assert_eq!(n.claim("A", P, 2.0, 1.0).unwrap().units[0].layer, 1);
        assert!(n.need_check("A", 3.0).is_none());
        let mut g = mk(Opts {
            gate: true,
            ..Opts::default()
        });
        add(&mut g, "r", 0.0, 1, 1);
        g.join("A");
        g.join("B");
        let c = g.claim("A", P, 0.0, 1.0).unwrap();
        g.done("A", "r", c.units[0].unit, 1.0);
        assert!(g.need_check("A", 2.0).is_some());
        assert!(g.need_check("B", 3.0).is_none());
        g.leave("A", 4.0);
        assert!(g.need_check("B", 5.0).is_some(), "the next bot reads it");
    }

    #[test]
    fn lookahead_takes_units_below_a_slow_one_never_under_or_beside_it() {
        let mk2 = |look: f64| {
            let mut l = mk(Opts {
                gate: true,
                lookahead: look,
                ..Opts::default()
            });
            add(&mut l, "r", 0.0, 4, 6);
            l
        };
        let mut l = mk2(2.0);
        let a = l.claim("A", P, 0.0, 6.0).unwrap();
        assert_eq!(a.units.len(), 6);
        for u in a.units.iter().filter(|u| u.row != 2) {
            l.done("A", "r", u.unit, 1.0);
        }
        let b = l.claim("B", P, 2.0, 6.0).unwrap();
        assert!(b.units.iter().all(|u| u.layer == 1));
        let mut br = rows(&b);
        br.sort();
        assert_eq!(br, vec![0, 4, 5]);
        for u in &b.units {
            l.done("B", "r", u.unit, 3.0);
        }
        let c = l.claim("B", P, 4.0, 6.0).unwrap();
        let lr: Vec<(usize, usize)> = c.units.iter().map(|u| (u.layer, u.row)).collect();
        assert_eq!(lr, vec![(2, 5)]);
        for u in &c.units {
            l.done("B", "r", u.unit, 5.0);
        }
        assert!(
            l.claim("B", P, 6.0, 6.0).is_none(),
            "never a third layer below"
        );
        l.done("A", "r", 2, 7.0);
        assert!(
            l.claim("B", P, 8.0, 6.0).is_none(),
            "no unit before the check"
        );
        let ck = l.need_check("B", 9.0).unwrap();
        assert_eq!(ck.layer, 0);
        l.check_done("B", "r", 0, 10.0, true);
        let d = l.claim("B", P, 11.0, 6.0).unwrap();
        assert!(d.units.iter().all(|u| u.layer == 1));
        // negative control
        let mut n = mk2(0.0);
        let na = n.claim("A", P, 0.0, 6.0).unwrap();
        for u in na.units.iter().filter(|u| u.row != 2) {
            n.done("A", "r", u.unit, 1.0);
        }
        assert!(
            n.claim("B", P, 2.0, 6.0).is_none(),
            "without lookahead the second bot idles"
        );
    }

    fn posts() -> Ledger<Json> {
        let mut l = mk(Opts {
            lanes: true,
            ..Opts::default()
        });
        for i in 0..6 {
            add(&mut l, &format!("r{i}"), i as f64 * 100.0, 3, 2);
        }
        l
    }
    fn hv(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn posts_the_nearest_free_range() {
        let mut l = posts();
        assert_eq!(l.claim("A", at(480.0), 0.0, 1.0).unwrap().region, "r5");
        assert_eq!(l.claim("B", at(10.0), 0.0, 1.0).unwrap().region, "r0");
        assert_eq!(l.claim("C", at(300.0), 0.0, 1.0).unwrap().region, "r3");
        assert_eq!(l.homes(), hv(&[("A", "r5"), ("B", "r0"), ("C", "r3")]));
    }

    #[test]
    fn posts_a_kept_range_is_not_taken_until_three_minutes_after_its_bot_left() {
        let mut l = posts();
        let a = l.claim("A", P, 0.0, 1.0).unwrap();
        assert_eq!(a.region, "r0");
        for u in &a.units {
            l.done("A", "r0", u.unit, 1.0);
        }
        assert_eq!(l.claim("B", at(5.0), 2.0, 1.0).unwrap().region, "r1");
        l.leave("A", 10.0);
        assert_eq!(l.claim("C", P, 20000.0, 1.0).unwrap().region, "r2");
        assert_eq!(l.claim("D", P, 10.0 + 200000.0, 1.0).unwrap().region, "r0");
        let back = l.claim("A", P, 10.0 + 200001.0, 1.0);
        assert!(back.is_none_or(|b| b.region == "r0"));
    }

    #[test]
    fn posts_a_finished_bot_helps_a_bot_without_a_post_helps_last() {
        let mut l = mk(Opts {
            lanes: true,
            ..Opts::default()
        });
        add(&mut l, "x", 0.0, 1, 1);
        add(&mut l, "y", 500.0, 1, 2);
        let a = l.claim("A", P, 0.0, 1.0).unwrap();
        let b = l.claim("B", at(500.0), 0.0, 1.0).unwrap();
        assert_eq!((a.region.as_str(), b.region.as_str()), ("x", "y"));
        l.done("A", "x", a.units[0].unit, 1.0);
        let help = l.claim("A", P, 2.0, 1.0).unwrap();
        assert_eq!((help.region.as_str(), help.role()), ("y", "helper"));
        assert!(l.claim("Z", P, 3.0, 1.0).is_none());
        let mut l2 = mk(Opts {
            lanes: true,
            ..Opts::default()
        });
        add(&mut l2, "only", 0.0, 1, 3);
        l2.claim("P", P, 0.0, 1.0);
        assert_eq!(l2.claim("Q", P, 1.0, 1.0).unwrap().role(), "helper");
    }

    #[test]
    fn posts_homes_survive_a_restart() {
        let mut l = posts();
        l.claim("A", P, 0.0, 1.0);
        l.claim("B", at(100.0), 0.0, 1.0);
        let mut saved = l.homes();
        saved.push(("X".into(), "nope".into()));
        saved.push(("Y".into(), "r0".into()));
        let mut r = posts();
        assert_eq!(r.adopt(&saved, Some(5.0)), 2);
        assert_eq!(r.homes(), hv(&[("A", "r0"), ("B", "r1")]));
        assert_eq!(r.claim("C", P, 6.0, 1.0).unwrap().region, "r2");
        assert_eq!(r.claim("A", at(400.0), 6.0, 1.0).unwrap().region, "r0");
    }

    #[test]
    fn pit_trees_a_one_unit_job_ends() {
        let mut l = mk(Opts::default());
        add(&mut l, "r", 0.0, 1, 1);
        let c = l.claim("b", P, 0.0, 1.0).unwrap();
        l.done("b", "r", c.units[0].unit, 1.0);
        assert!(l.finished());
        assert!(l.claim("b", P, 2.0, 1.0).is_none());
        let p = l.progress();
        assert_eq!(
            (p.total, p.done, p.pending, p.regions_done),
            (1.0, 1.0, 0.0, 1.0)
        );
    }

    #[test]
    fn attempts_wrap_like_a_uint8array() {
        let mut l = mk(Opts {
            max_attempts: 300.0,
            ..Opts::default()
        });
        add(&mut l, "r", 0.0, 1, 1);
        for i in 0..256 {
            l.fail("A", "r", 0, "stuck", i as f64, NO);
        }
        assert_eq!(st(&l, "r").attempts[0], 0);
        assert!(l.stuck.is_empty());
    }

    #[test]
    fn failure_signatures() {
        let j = |s: &str| Json::parse(s).unwrap();
        assert_eq!(failure_sig("stuck", NO), None);
        assert_eq!(failure_sig("stuck", &j(r#"{"goal":"g"}"#)), None);
        assert_eq!(
            failure_sig("t", &j(r#"{"cell":{"x":1,"y":2},"why":"w"}"#)).as_deref(),
            Some("t||1,2,undefined|w")
        );
        assert_eq!(
            failure_sig("t", &j(r#"{"target":[1,[2,3],null],"stage":5}"#)).as_deref(),
            Some("t|5|1,2,3,|")
        );
        assert_eq!(
            failure_sig("t", &j(r#"{"cell":{"x":1.5},"why":{"a":1}}"#)).as_deref(),
            Some("t|||[object Object]")
        );
        // a cut emoji: the same high surrogate compares equal
        let a = format!("{}\u{1F600}", "a".repeat(59));
        let b = format!("{}\u{1F601}", "a".repeat(59));
        let da = obj(vec![("why", s(&a))]);
        let db = obj(vec![("why", s(&b))]);
        assert_eq!(failure_sig16("x", &da), failure_sig16("x", &db));
        assert!(is_bot_side("unreachable", &j(r#"{"botSide":true}"#)));
        assert!(!is_bot_side("unreachable", &j(r#"{"botSide":1}"#)));
        assert!(is_bot_side(
            "stuck",
            &j(r#"{"unmet":[null,{"need":"no_player_on_it"}]}"#)
        ));
    }

    #[test]
    fn the_worker_trait_drives_the_same_ledger() {
        use crate::work::bot::worker::Ledger as W;
        let mut l = mk(Opts {
            gate: true,
            hold_ms: 2000.0,
            ..Opts::default()
        });
        add(&mut l, "r", 3.0, 2, 1);
        let w: &mut dyn W = &mut l;
        let c = w.claim("A", [0.0, 4.0], 0.0, 1.0).unwrap();
        assert_eq!((c.region.str(), c.role.str()), (Some("r"), Some("owner")));
        assert_eq!(c.units[0].data.get("layer").num(), Some(0.0));
        assert_eq!(w.leased(), 1);
        let f = w.fail("A", &c.region, 0, "stuck", 1.0, NO);
        assert!(!f.parked && f.held);
        let f = w.fail("A", &c.region, 0, "died", 1.0, NO);
        assert_eq!(f, Default::default(), "the JS undefined");
        let c = w.claim("A", [0.0, 4.0], 3000.0, 1.0).unwrap();
        w.done("A", &c.region, c.units[0].unit, 3001.0);
        let ck = w.need_check("B", 3002.0).unwrap();
        assert_eq!(ck.layer, 0);
        w.check_done("B", &ck.region, ck.layer, 3003.0, true);
        let c = w.claim("A", [0.0, 4.0], 3004.0, 1.0).unwrap();
        assert_eq!(c.units[0].unit, 1);
        assert!(w.forfeit("A", 3005.0));
        assert!(!w.finished());
    }
}
