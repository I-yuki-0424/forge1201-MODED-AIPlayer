//! nav's walker as the L4 replay's actor (rec::follow, FORMAT 5; docs/proposed/bot-rust/nav-experts.md): each recorded top-level `go`
//! (`sweep`, `shelter`) runs as the Rust walker on the fork of the recorded bot. Its action-layer commands are the Rust commands
//! (skills::execute with the recorded command's body and caller's cancel), so their packets are the Rust bot's own and compared; so are the
//! work layer's moves it calls (pillar, bridge, descend: work::bot::moves, with the recorded body and caller's cancel;
//! AIPBOT_NAV_MOVES=recorded applies them as recorded and hands their recorded result back, as before the work port).
//!
//! What the replay feeds the walker from the recording ([`ReplayEnv`]): the temporary-block registry (its every change, `temps`; the
//! walker's and its commands' own changes apply at once too), the per-bot rules (`bot`: avoid floor, the structure's cells, no collect,
//! max drop, preempt), the facts it asked the work layer in JS (`fact`: other bots' positions, the dimension check, the pack's temporary
//! blocks, a block to seal with, the difficulty, the caller's cancel), and when its waits fired (`timer` kind sleep). The clock is the
//! recorded moment (t0 + t, the wall clock the replay gives the bot).

use super::env::{Env, ExecO, Spot, Step, TempList, TempRec};
use super::go::{go, sweep, GoOpts, Target};
use crate::bot::{At, Bot};
use crate::proto::json::Json;
use crate::rec::corpus::{Cmd, Event, Res};
use crate::rec::follow::{Actor, Use};
use crate::skills::exec::{Io, Task};
use crate::skills::options::{MineBox, Site, Temp};
use crate::skills::runner::{Cancel, Outcome, Reason};
use crate::skills::{ExecOpts, Rules, SKILL_BODY};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// A command the recorded walker ran (a direct child of a nav command).
#[derive(Clone, Debug, PartialEq)]
pub struct Inner {
    pub id: u64,
    pub layer: String,
    pub name: String,
    pub args: Json,
    pub opts: Json,
    /// the skills body's number (its first frame)
    pub body: Option<i64>,
    pub result: Option<Json>,
}

/// The work layer's per-bot rules at a moment (the `bot` events).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BotRules {
    pub avoid: bool,
    pub keep: Option<u64>,
    pub no_collect: bool,
    pub max_drop: f64,
    pub no_vines: bool,
    pub mine_box: Option<MineBox>,
    /// FORMAT 6 `__reserve`: what a build job holds back from temporary use (item -> count)
    pub reserve: Vec<(String, f64)>,
}

impl BotRules {
    pub fn apply(&mut self, name: &str, v: &Json) {
        let set = !v.is_null() && !v.absent() && v.bool() != Some(false);
        match name {
            "__avoidFloor" => self.avoid = set,
            "__keep" => self.keep = v.get("fn").int().map(|i| i as u64),
            "__noCollect" => self.no_collect = set,
            "__maxDrop" => self.max_drop = v.num().unwrap_or(0.0),
            "__noVines" => self.no_vines = set,
            "__reserve" => {
                self.reserve = v
                    .obj()
                    .iter()
                    .map(|(k, n)| (k.clone(), n.num().unwrap_or(0.0)))
                    .collect()
            }
            "__mineBox" => {
                self.mine_box = if v.has("x0") {
                    let n = |k: &str| v.get(k).num().unwrap_or(0.0) as i32;
                    Some(MineBox {
                        x0: n("x0"),
                        x1: n("x1"),
                        z0: n("z0"),
                        z1: n("z1"),
                        top: n("top"),
                        bottom: n("bottom"),
                    })
                } else {
                    None
                }
            }
            _ => {}
        }
    }
}

/// What the replay knows of one recorded nav command before it starts.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub inner: Vec<Inner>,
    pub rules: BotRules,
    pub result: Option<Json>,
    /// the registry and the difficulty at its start (the events before it are not the fork's)
    pub temps: Replica,
    pub difficulty: Option<String>,
    /// the facts the walk (and the walks nested in it) asked, in order: the Rust walk reads them as it asks (they follow the `cmd` line)
    pub facts: Vec<(String, Json)>,
    /// the file records the slice boundaries of the walkers' searches (FORMAT 6 `timer` kind `turn`): the replay gives each slice the world
    /// as the recording shows it at its marker (otherwise every slice of a plan reads the world at the plan's start)
    pub turns: bool,
    /// the file records the walk planner's slice boundaries too (a `turn` marker of an action-layer command): the walk plans of the
    /// walker's commands take each slice at its marker ([`Slices::Marked`](crate::skills::exec::Slices::Marked))
    pub walk_marks: bool,
}

/// The facts preloaded from the prescan (the others are timed: the caller's cancel, the difficulty).
const PRELOADED: [&str; 6] = [
    "spots",
    "wrongDim",
    "packBlocks",
    "packCount",
    "tempItem",
    "profile",
];

/// A prescan of one file: per top-level nav command, its inner commands and the rules at its start; the structure's answers.
#[derive(Clone, Debug, Default)]
pub struct Prescan {
    pub navs: HashMap<u64, Known>,
    /// (keep function, cell) -> answer
    pub keep: Arc<HashMap<(u64, [i32; 3]), bool>>,
    pub format: i64,
}

fn c3(j: &Json) -> Option<[i32; 3]> {
    Some([
        j.at(0).num()? as i32,
        j.at(1).num()? as i32,
        j.at(2).num()? as i32,
    ])
}

pub fn prescan(path: &std::path::Path) -> Result<Prescan, String> {
    let rd = crate::rec::corpus::Reader::open(path)?;
    let mut out = Prescan::default();
    let mut keep: HashMap<(u64, [i32; 3]), bool> = HashMap::new();
    // open commands: (id, layer, the top nav it belongs to)
    let mut open: Vec<(u64, String, Option<u64>)> = Vec::new();
    let mut rules = BotRules::default();
    let mut temps = Replica::default();
    let mut difficulty: Option<String> = None;
    // inner command id -> (top nav, index in its list)
    let mut where_: HashMap<u64, (u64, usize)> = HashMap::new();
    // FORMAT 6 `timer` kind `turn`: the file holds the slice boundaries of the walkers' searches (recorders before 2026-12-02 06:40 do not)
    let mut has_turns = false;
    // a `turn` marker of an action-layer command: the walk planner's slice boundaries are recorded too (recorder of 2026-12-02 10:00 on)
    let mut walk_marks = false;
    let mut layers: HashMap<u64, String> = HashMap::new();
    for ev in rd {
        match ev? {
            Event::Hello(h) => out.format = h.format,
            Event::Cmd(c) => {
                layers.insert(c.id, c.layer.clone());
                let parent = open.last().cloned();
                let top = parent.as_ref().and_then(|p| p.2);
                // (FORMAT 6: a walk inside a work script is a top-level walk: the script is not the walker's caller in the replay)
                if c.layer == "nav" && open.iter().all(|o| o.1 == "work") {
                    out.navs.insert(
                        c.id,
                        Known {
                            rules: rules.clone(),
                            temps: temps.clone(),
                            difficulty: difficulty.clone(),
                            facts: Vec::new(),
                            ..Known::default()
                        },
                    );
                    open.push((c.id, c.layer.clone(), Some(c.id)));
                    continue;
                }
                if let (Some(top), Some(p)) = (top, parent.as_ref()) {
                    if p.1 == "nav" {
                        if let Some(k) = out.navs.get_mut(&top) {
                            where_.insert(c.id, (top, k.inner.len()));
                            k.inner.push(Inner {
                                id: c.id,
                                layer: c.layer.clone(),
                                name: c.name.clone(),
                                args: c.args.clone(),
                                opts: c.opts.clone(),
                                body: None,
                                result: None,
                            });
                        }
                    }
                }
                open.push((c.id, c.layer.clone(), top));
            }
            Event::Res(r) => {
                if let Some(k) = out.navs.get_mut(&r.id) {
                    k.result = r.result.clone();
                }
                if let Some((top, i)) = where_.get(&r.id) {
                    if let Some(x) = out.navs.get_mut(top).and_then(|k| k.inner.get_mut(*i)) {
                        x.result = r.result.clone();
                    }
                }
                if let Some(i) = open.iter().position(|x| x.0 == r.id) {
                    open.truncate(i);
                }
            }
            Event::Other { kind, obj } => match kind.as_str() {
                "bot" => rules.apply(obj.get("n").str().unwrap_or(""), obj.get("v")),
                "temps" => temps.apply(&obj),
                "fact" if obj.get("k").str() == Some("difficulty") => {
                    difficulty = obj.get("v").str().map(str::to_string)
                }
                "fact" if obj.get("k").str() == Some("keep") => {
                    if let (Some(f), Some(c)) = (obj.get("f").int(), c3(obj.get("c"))) {
                        keep.insert((f as u64, c), obj.get("v").bool() == Some(true));
                    }
                }
                "fact" if PRELOADED.contains(&obj.get("k").str().unwrap_or("")) => {
                    let top = obj.get("c").int().and_then(|c| {
                        let c = c as u64;
                        if out.navs.contains_key(&c) {
                            Some(c)
                        } else {
                            where_.get(&c).map(|w| w.0)
                        }
                    });
                    if let Some(k) = top.and_then(|t| out.navs.get_mut(&t)) {
                        k.facts.push((
                            obj.get("k").str().unwrap_or("").to_string(),
                            obj.get("v").clone(),
                        ));
                    }
                }
                "frame" => {
                    if let Some(c) = obj.get("c").int() {
                        if let Some((top, i)) = where_.get(&(c as u64)) {
                            if let Some(x) = out.navs.get_mut(top).and_then(|k| k.inner.get_mut(*i))
                            {
                                if x.body.is_none() {
                                    x.body = obj.get("b").int();
                                }
                            }
                        }
                    }
                }
                "timer" if obj.get("kind").str() == Some("turn") => {
                    match obj.get("c").int().and_then(|c| layers.get(&(c as u64))) {
                        Some(l) if l != "nav" => walk_marks = true,
                        _ => has_turns = true,
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    out.keep = Arc::new(keep);
    for k in out.navs.values_mut() {
        k.turns = has_turns;
        k.walk_marks = walk_marks;
    }
    Ok(out)
}

// ---- the registry as the recording shows it

/// temps.js CLEAN_NEAR
pub fn clean_near(k: &str) -> bool {
    matches!(k, "pillar" | "scaffold" | "reflex" | "bridge")
}
const MAX: usize = 4000;

/// The temporary-block registry replayed from the `temps` events (one per registry instance; reads use the last one changed).
#[derive(Clone, Debug, Default)]
pub struct Replica {
    regs: HashMap<i64, Vec<TempRec>>,
    current: i64,
}

fn rec_of(r: &Json) -> Option<TempRec> {
    Some(TempRec {
        dim: r.get("dim").str().unwrap_or("overworld").to_string(),
        cell: [
            r.get("x").num()? as i32,
            r.get("y").num()? as i32,
            r.get("z").num()? as i32,
        ],
        item: r.get("item").str().map(str::to_string),
        kind: r.get("kind").str().unwrap_or("pillar").to_string(),
        by: r.get("by").str().map(str::to_string),
        at: r.get("at").num().unwrap_or(0.0),
    })
}

impl Replica {
    pub fn list(&self) -> &[TempRec] {
        self.regs.get(&self.current).map_or(&[], |v| v.as_slice())
    }
    fn reg(&mut self) -> &mut Vec<TempRec> {
        self.regs.entry(self.current).or_default()
    }
    pub fn apply(&mut self, e: &Json) {
        let i = e.get("i").int().unwrap_or(1);
        self.current = i;
        match e.get("op").str() {
            Some("all") => {
                *self.reg() = e.get("list").items().iter().filter_map(rec_of).collect();
            }
            Some("add") => {
                if let Some(r) = rec_of(e.get("r")) {
                    self.put(r);
                }
            }
            Some("del") => {
                if let Some(c) = c3(e.get("c")) {
                    let dim = e.get("dim").str().unwrap_or("").to_string();
                    self.del(&dim, c);
                }
            }
            _ => {}
        }
    }
    pub fn put(&mut self, r: TempRec) {
        let v = self.reg();
        v.retain(|x| !(x.dim == r.dim && x.cell == r.cell));
        v.push(r);
        while v.len() > MAX {
            v.remove(0);
        }
    }
    pub fn del(&mut self, dim: &str, c: [i32; 3]) {
        self.reg().retain(|x| !(x.dim == dim && x.cell == c));
    }
    pub fn get(&self, dim: &str, c: [i32; 3]) -> Option<TempRec> {
        self.list()
            .iter()
            .find(|x| x.dim == dim && x.cell == c)
            .cloned()
    }
}

/// What the actor (the driver) and the walker's env (inside the task) share.
#[derive(Default)]
pub struct Shared {
    pub temps: Replica,
    pub facts: HashMap<String, VecDeque<Json>>,
    pub keep_fn: Option<u64>,
    pub sleeps_fired: u64,
    pub sleeps_asked: u64,
    pub run_results: HashMap<u64, Json>,
    pub difficulty: Option<String>,
    /// the commands of the walk itself (execute, run) the recording started: more than `issued` shows the JS walk went on past its
    /// event-loop turns
    pub started: u64,
    /// the commands of the walk the Rust walk started (exec, run)
    pub issued: u64,
    /// the recorded walk ended
    pub ended: bool,
    /// FORMAT 6 `turn` markers of the walk seen so far, and the slices the Rust walk has taken (one marker each)
    pub turns_seen: u64,
    pub turns_used: u64,
    /// facts the walker asked that the recording did not have, exec mismatches: the first few
    pub misses: Vec<String>,
}

type Sh = Arc<Mutex<Shared>>;
fn lock(s: &Sh) -> std::sync::MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}
fn miss(s: &Sh, m: String) {
    let mut g = lock(s);
    if g.misses.len() < 8 {
        g.misses.push(m);
    }
}

/// The registry and the avoid-floor rule as the skills' [`Site`] and the walker's [`TempList`].
pub struct ReplaySite {
    sh: Sh,
    me: String,
    avoid: bool,
}

impl Site for ReplaySite {
    fn temp(&self, dim: &str, cell: [i32; 3]) -> Option<Temp> {
        lock(&self.sh).temps.get(dim, cell).map(|r| Temp {
            dim: r.dim,
            cell: r.cell,
            item: r.item.unwrap_or_default(),
            kind: r.kind,
            by: r.by.unwrap_or_default(),
        })
    }
    fn add_temp(&self, t: Temp) {
        lock(&self.sh).temps.put(TempRec {
            dim: t.dim,
            cell: t.cell,
            item: Some(t.item),
            kind: t.kind,
            by: Some(t.by),
            at: 0.0,
        });
    }
    fn remove_temp(&self, dim: &str, cell: [i32; 3]) {
        lock(&self.sh).temps.del(dim, cell);
    }
    fn avoid_floor(&self, me: &str, dim: &str, cell: [i32; 3]) -> bool {
        self.avoid
            && lock(&self.sh).temps.get(dim, cell).is_some_and(|t| {
                t.by.as_deref().is_some_and(|b| !b.is_empty() && b != me) && clean_near(&t.kind)
            })
    }
}

impl TempList for ReplaySite {
    fn list(&self) -> Vec<TempRec> {
        lock(&self.sh).temps.list().to_vec()
    }
    fn size(&self) -> usize {
        lock(&self.sh).temps.list().len()
    }
    fn get(&self, dim: &str, cell: [i32; 3]) -> Option<TempRec> {
        lock(&self.sh).temps.get(dim, cell)
    }
    fn add(&self, dim: &str, cell: [i32; 3], item: Option<&str>, kind: &str, by: &str) {
        let _ = &self.me;
        lock(&self.sh).temps.put(TempRec {
            dim: dim.to_string(),
            cell,
            item: item.map(str::to_string),
            kind: kind.to_string(),
            by: Some(by.to_string()),
            at: 0.0,
        });
    }
    fn remove(&self, dim: &str, cell: [i32; 3]) {
        lock(&self.sh).temps.del(dim, cell);
    }
}

/// The walker's env in the replay (module doc).
pub struct ReplayEnv {
    io: Arc<Io>,
    rules: Arc<Rules>,
    site: Arc<ReplaySite>,
    sh: Sh,
    keep: Arc<HashMap<(u64, [i32; 3]), bool>>,
    no_collect: bool,
    /// the recorded action-layer commands of the walker, in order
    execs: VecDeque<Inner>,
    /// the recorded work-layer moves of the walker, in order
    moves: VecDeque<Inner>,
    cancel: Cancel,
    dig_structure: Option<Option<u64>>,
    /// the work layer's moves run as the Rust moves (work::bot::moves); false (AIPBOT_NAV_MOVES=recorded): as recorded
    rust_moves: bool,
    pack: crate::work::bot::Pack,
    /// the file records the slice boundaries ([`Known::turns`])
    turns: bool,
}

fn fact(sh: &Sh, k: &str) -> Option<Json> {
    lock(sh).facts.get_mut(k).and_then(|q| q.pop_front())
}

fn outcome_of(j: &Json) -> Outcome {
    let r = if j.has("$cut") { j.get("kept") } else { j };
    Outcome {
        ok: r.get("ok").bool() == Some(true),
        reason: r
            .get("reason")
            .str()
            .map(|s| Reason::parse(s).unwrap_or(Reason::Internal)),
        detail: r.get("detail").clone(),
        ticks: r.get("ticks").num().unwrap_or(0.0) as u64,
        ms: r.get("ms").num().unwrap_or(0.0),
        phases: Vec::new(),
        trace: Vec::new(),
    }
}

impl Env for ReplayEnv {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    fn cancel(&self) -> &Cancel {
        &self.cancel
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, o: ExecO) -> Step<'a, Outcome> {
        lock(&self.sh).issued += 1;
        let rec = self.execs.pop_front();
        match rec.as_ref() {
            Some(r)
                if r.name == name && crate::skills::l4::diff(&r.args, &args, "args").is_none() => {}
            other => miss(
                &self.sh,
                format!(
                    "exec {name} {args}: recorded {:?}",
                    other.map(|r| format!("{} {}", r.name, r.args))
                ),
            ),
        }
        let cancel_at = rec
            .as_ref()
            .and_then(|r| r.result.as_ref())
            .map(|r| if r.has("$cut") { r.get("kept") } else { r })
            .filter(|r| r.get("reason").str() == Some("cancelled"))
            .and_then(|r| r.get("ticks").num())
            .map(|t| t as u64);
        let opts = ExecOpts {
            max_ticks: o.max_ticks,
            cancel: o.cancel.unwrap_or_else(|| self.cancel.clone()),
            body: rec.as_ref().and_then(|r| r.body).unwrap_or(SKILL_BODY),
            cancel_at,
            ..ExecOpts::default()
        };
        let (io, rules) = (self.io.clone(), self.rules.clone());
        Box::pin(async move { crate::skills::execute(io, rules, name, &args, opts).await })
    }
    fn run<'a>(&'a mut self, name: &'a str, args: Json) -> Option<Step<'a, Outcome>> {
        lock(&self.sh).issued += 1;
        let rec = self.moves.pop_front();
        let Some(rec) = rec else {
            miss(&self.sh, format!("run {name} {args}: none recorded"));
            return Some(Box::pin(async {
                Outcome::failed(Reason::Internal, Json::Null)
            }));
        };
        let want = crate::work::bot::moves::fn_name(name);
        if rec.name != name && rec.name != want {
            miss(&self.sh, format!("run {name}: recorded {}", rec.name));
        }
        if self.rust_moves {
            // the work move itself (src/work/bot/moves.js runMove through botEnv's `run`: a pillar or a harvest gets the pit's box,
            // `env.within`, which the replay knows only from the recorded arguments)
            let mut a = args;
            if (name == "pillar" || name == "harvest")
                && a.get("within").absent()
                && !rec.args.get("within").absent()
            {
                a = crate::skills::runner::j::merge(
                    a,
                    crate::skills::runner::j::o(vec![("within", rec.args.get("within").clone())]),
                );
            }
            if let Some(d) = crate::skills::l4::diff(&rec.args, &a, "args") {
                miss(&self.sh, format!("run {name}: {d}"));
            }
            let o = crate::work::bot::moves::MoveOpts {
                cancel: self.cancel.clone(),
                max_ticks: None,
                body: rec.body,
                cancel_at: crate::work::bot::l4::cancel_at_of(rec.result.as_ref()),
            };
            let (io, rules, pk) = (self.io.clone(), self.rules.clone(), self.pack.clone());
            return Some(Box::pin(async move {
                crate::work::bot::moves::run_move(io, rules, &pk, name, &a, o).await
            }));
        }
        let (io, sh, id) = (self.io.clone(), self.sh.clone(), rec.id);
        Some(Box::pin(async move {
            loop {
                if let Some(r) = lock(&sh).run_results.get(&id) {
                    return outcome_of(r);
                }
                let after = io.sig().turns;
                crate::skills::exec::Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        }))
    }
    fn spots(&self) -> Vec<Spot> {
        match fact(&self.sh, "spots") {
            Some(v) => v
                .items()
                .iter()
                .map(|s| Spot {
                    name: s.get("name").str().unwrap_or("").to_string(),
                    pos: [
                        s.get("x").float().unwrap_or(f64::NAN),
                        s.get("y").float().unwrap_or(f64::NAN),
                        s.get("z").float().unwrap_or(f64::NAN),
                    ],
                })
                .collect(),
            None => {
                miss(&self.sh, "spots: none recorded".into());
                Vec::new()
            }
        }
    }
    fn wrong_dim(&self) -> bool {
        fact(&self.sh, "wrongDim").is_some_and(|v| v.bool() == Some(true))
    }
    fn keep(&self, c: [i32; 3]) -> Option<bool> {
        let f = match self.dig_structure {
            Some(_) => None,
            None => lock(&self.sh).keep_fn,
        }?;
        Some(self.keep.get(&(f, c)).copied().unwrap_or_else(|| {
            miss(&self.sh, format!("keep {c:?}: not asked in JS"));
            false
        }))
    }
    fn set_dig_structure(&mut self, on: bool) {
        if on {
            self.dig_structure = Some(lock(&self.sh).keep_fn);
        } else {
            self.dig_structure = None;
        }
    }
    fn no_collect(&self) -> bool {
        self.no_collect
    }
    fn temps(&self) -> Option<Arc<dyn TempList>> {
        Some(self.site.clone())
    }
    fn temp_item(&mut self, _min: u32) -> Option<String> {
        fact(&self.sh, "tempItem").and_then(|v| v.str().map(str::to_string))
    }
    fn pack_blocks(&self) -> f64 {
        match fact(&self.sh, "packBlocks") {
            Some(v) => v.float().unwrap_or(f64::INFINITY),
            None => {
                miss(&self.sh, "packBlocks: none recorded".into());
                f64::INFINITY
            }
        }
    }
    fn pack_count(&self) -> f64 {
        fact(&self.sh, "packCount")
            .and_then(|v| v.float())
            .unwrap_or(0.0)
    }
    fn min_y(&self) -> i32 {
        fact(&self.sh, "profile")
            .and_then(|v| v.get("minY").num())
            .map_or(-64, |v| v as i32)
    }
    fn sleep<'a>(&'a mut self, _ms: f64) -> Step<'a, ()> {
        let n = {
            let mut g = lock(&self.sh);
            g.sleeps_asked += 1;
            g.sleeps_asked
        };
        let (io, sh) = (self.io.clone(), self.sh.clone());
        Box::pin(async move {
            while lock(&sh).sleeps_fired < n {
                // the walk goes on at the timer's line (the actor gives a turn there), not at the next tick: a dead bot has none
                let after = io.sig().turns;
                crate::skills::exec::Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        })
    }
    /// With the slice boundaries recorded, each slice of a plan runs at its marker on the world the recording shows there.
    fn sliced(&self) -> bool {
        self.turns
    }
    /// The next slice runs at the walk's next `turn` marker (the packets before it applied).
    fn next_slice<'a>(&'a mut self) -> Step<'a, ()> {
        let (io, sh) = (self.io.clone(), self.sh.clone());
        Box::pin(async move {
            loop {
                {
                    let mut g = lock(&sh);
                    if g.turns_seen > g.turns_used {
                        g.turns_used += 1;
                        return;
                    }
                    if g.ended {
                        drop(g);
                        miss(
                            &sh,
                            "turn: the plan wants a slice the recording does not have".into(),
                        );
                        return;
                    }
                }
                let after = io.sig().turns;
                crate::skills::exec::Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        })
    }
    /// The turns of a sliced search: the JS walk went on when the recording shows its next event (a nested command, a fired wait).
    fn plan_turns<'a>(&'a mut self, _n: usize) -> Step<'a, ()> {
        let (io, sh) = (self.io.clone(), self.sh.clone());
        Box::pin(async move {
            while {
                let g = lock(&sh);
                g.started <= g.issued && !g.ended
            } {
                let after = io.sig().turns;
                crate::skills::exec::Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        })
    }
    fn difficulty(&self) -> Option<String> {
        lock(&self.sh).difficulty.clone()
    }
}

/// The result fields a walk's L4 compares: everything but the wall-clock measurements (planMs, planCpuMs, moveMs, sweepMs).
pub fn strip_times(j: &Json) -> Json {
    match j {
        Json::Obj(kv) => Json::Obj(
            kv.iter()
                .filter(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "planMs" | "planCpuMs" | "moveMs" | "sweepMs" | "ms"
                    )
                })
                .map(|(k, v)| (k.clone(), strip_times(v)))
                .collect(),
        ),
        Json::Arr(a) => Json::Arr(a.iter().map(strip_times).collect()),
        other => other.clone(),
    }
}

/// The walker as the L4 actor.
pub struct NavActor {
    known: Known,
    keep: Arc<HashMap<(u64, [i32; 3]), bool>>,
    base: Rules,
    sh: Sh,
    cancel: Cancel,
    task: Option<Task<Json>>,
    pub outcome: Option<Json>,
    /// open nested commands: (id, layer, recorded: a work move or inside one)
    open: Vec<(u64, String, bool)>,
    recorded: HashSet<u64>,
    /// the walk's own command id
    top: Option<u64>,
    preempt: Arc<std::sync::atomic::AtomicBool>,
    /// the walker's work moves run as Rust moves (default); AIPBOT_NAV_MOVES=recorded applies them as recorded
    rust_moves: bool,
}

impl NavActor {
    /// `base`: the per-run settings the corpus does not hold (planNodes); the rest comes from the recording.
    pub fn new(known: Known, keep: Arc<HashMap<(u64, [i32; 3]), bool>>, base: Rules) -> NavActor {
        NavActor {
            known,
            keep,
            preempt: base.preempt.clone(),
            base,
            sh: Arc::new(Mutex::new(Shared::default())),
            cancel: Cancel::default(),
            task: None,
            outcome: None,
            open: Vec::new(),
            recorded: HashSet::new(),
            top: None,
            rust_moves: std::env::var("AIPBOT_NAV_MOVES").map_or(true, |v| v != "recorded"),
        }
    }
    /// A nested command ended: the JS walk goes on synchronously up to its next event-loop turn (a sliced search yields there), and no
    /// further: the turns are given at the next event that shows it continued.
    fn poll(&mut self, bot: &mut Bot) {
        if let Some(t) = self.task.as_mut() {
            if t.resume(bot) {
                self.outcome = t.take();
                self.task = None;
            }
        }
    }
    fn resume(&mut self, bot: &mut Bot) {
        if let Some(t) = self.task.as_mut() {
            if t.run_turns(bot, 64) {
                self.outcome = t.take();
                self.task = None;
            }
        }
    }
    pub fn misses(&self) -> Vec<String> {
        lock(&self.sh).misses.clone()
    }
}

fn target_of(a: &Json) -> Target {
    let i = |k: &str| {
        a.get(k)
            .num()
            .filter(|v| v.fract() == 0.0)
            .map(|v| v as i32)
    };
    Target {
        x: i("x").unwrap_or(0),
        z: i("z").unwrap_or(0),
        y: i("y"),
        level: i("level"),
        surface: a.get("surface").bool() == Some(true),
    }
}
fn opts_of(o: &Json) -> GoOpts {
    let n = |k: &str| o.get(k).num();
    let b = |k: &str| o.get(k).bool() == Some(true);
    GoOpts {
        near: n("near"),
        near_y: n("nearY"),
        no_place: b("noPlace"),
        no_dig: b("noDig"),
        max_segments: n("maxSegments").map(|v| v as u32),
        max_nodes: n("maxNodes"),
        foot_nodes: n("footNodes"),
        no_shelter: b("noShelter"),
        no_sweep: b("noSweep"),
        deadline: n("deadline"),
        stuck_after: n("stuckAfter").map(|v| v as u32),
        dig_structure: b("digStructure"),
    }
}

impl Actor for NavActor {
    fn start(&mut self, cmd: &Cmd, bot: &mut Bot) {
        let r = &self.known.rules;
        let me = bot.session.state.username.clone();
        let site = Arc::new(ReplaySite {
            sh: self.sh.clone(),
            me,
            avoid: r.avoid,
        });
        {
            let mut g = lock(&self.sh);
            g.keep_fn = r.keep;
            g.temps = self.known.temps.clone();
            g.difficulty = self.known.difficulty.clone();
            for (k, v) in &self.known.facts {
                g.facts.entry(k.clone()).or_default().push_back(v.clone());
            }
        }
        let mut rules = self.base.clone();
        rules.avoid_floor = r.avoid;
        rules.no_vines = r.no_vines;
        rules.max_drop = r.max_drop;
        rules.mine_box = r.mine_box;
        rules.temps = true;
        rules.site = site.clone();
        let rules = Arc::new(rules);
        let execs: VecDeque<Inner> = self
            .known
            .inner
            .iter()
            .filter(|x| x.layer == "execute")
            .cloned()
            .collect();
        let moves: VecDeque<Inner> = self
            .known
            .inner
            .iter()
            .filter(|x| x.layer == "run")
            .cloned()
            .collect();
        let (sh, keep, no_collect, cancel) = (
            self.sh.clone(),
            self.keep.clone(),
            r.no_collect,
            self.cancel.clone(),
        );
        let (name, args, opts) = (cmd.name.clone(), cmd.args.clone(), cmd.opts.clone());
        let rust_moves = self.rust_moves;
        // (AIPBOT_NAV_SLICES=whole: every slice on the world of the plan's start, the negative control of the markers)
        let turns =
            self.known.turns && std::env::var("AIPBOT_NAV_SLICES").map_or(true, |v| v != "whole");
        let mut pack = crate::work::bot::l4::corpus_pack();
        pack.reserve = r.reserve.clone();
        let t: Task<Json> = Task::new(bot, move |io| {
            Box::pin(async move {
                let mut env = ReplayEnv {
                    io,
                    rules,
                    site,
                    sh,
                    keep,
                    no_collect,
                    execs,
                    moves,
                    cancel,
                    dig_structure: None,
                    rust_moves,
                    pack,
                    turns,
                };
                match name.as_str() {
                    "go" => go(&mut env, target_of(&args), opts_of(&opts)).await,
                    "sweep" => {
                        let max = args.get("max").num().unwrap_or(60.0) as u32;
                        let radius = args.get("radius").num().unwrap_or(f64::INFINITY);
                        let s = sweep(&mut env, max, radius).await;
                        crate::skills::runner::j::o(vec![
                            ("removed", crate::skills::runner::j::n(f64::from(s.removed))),
                            ("left", crate::skills::runner::j::n(f64::from(s.left))),
                            ("cells", Json::Arr(s.cells)),
                        ])
                    }
                    other => crate::skills::runner::j::o(vec![(
                        "unported",
                        crate::skills::runner::j::s(other),
                    )]),
                }
            })
        });
        // its first synchronous part runs now, as JS runs it inside the call (the facts it reads are preloaded); it waits at its first turn
        let mut t = t;
        if self.known.walk_marks {
            t.io().set_slices(crate::skills::exec::Slices::Marked);
        }
        self.top = Some(cmd.id);
        if t.resume(bot) {
            self.outcome = t.take();
        } else {
            self.task = Some(t);
        }
    }

    fn input_of(&mut self, kind: &str, ev: &Json, c: Option<u64>, bot: &mut Bot, _at: At) -> Use {
        if c.is_some_and(|c| self.recorded.contains(&c)) {
            return Use::Recorded;
        }
        if kind == "timer" {
            // FORMAT 6 `turn`: a slice boundary of the walk's sliced search; the packets before it are what the next slice read
            if ev.get("kind").str() == Some("turn") {
                let nav = c.is_none_or(|c| {
                    self.top == Some(c) || self.open.iter().any(|o| o.0 == c && o.1 == "nav")
                });
                if nav {
                    lock(&self.sh).turns_seen += 1;
                } else if self.known.walk_marks {
                    // a slice boundary of the walk plan of one of the walker's commands
                    if let Some(t) = self.task.as_mut() {
                        if t.run_slice(bot, 64) {
                            self.outcome = t.take();
                            self.task = None;
                        }
                    }
                    return Use::Recorded;
                }
                self.resume(bot);
                return Use::Recorded;
            }
            if ev.get("kind").str() == Some("sleep") {
                {
                    let mut g = lock(&self.sh);
                    g.sleeps_fired += 1;
                }
                self.resume(bot);
            }
            return Use::Recorded;
        }
        self.resume(bot);
        Use::Own
    }

    fn event(&mut self, ev: &Event, bot: &mut Bot, _at: At) {
        match ev {
            Event::Cmd(c) => {
                let parent = self.open.last().cloned();
                if c.layer != "nav" && parent.as_ref().is_none_or(|p| p.1 == "nav") {
                    lock(&self.sh).started += 1;
                }
                let rec = parent.as_ref().is_some_and(|p| p.2)
                    || (!self.rust_moves
                        && c.layer == "run"
                        && parent.as_ref().is_none_or(|p| p.1 == "nav"));
                if rec {
                    self.recorded.insert(c.id);
                }
                let of_walk = parent.as_ref().is_none_or(|p| p.1 == "nav");
                self.open.push((c.id, c.layer.clone(), rec));
                // the walk's own commands (its moves too: the Rust walk calls them here) and what runs inside its Rust commands
                if of_walk || !rec {
                    self.resume(bot);
                }
            }
            Event::Res(r) => {
                if let Some(i) = self.open.iter().position(|x| x.0 == r.id) {
                    let direct_move = self.open[i].2
                        && self.open[i].1 == "run"
                        && (i == 0 || self.open[i - 1].1 == "nav");
                    if direct_move {
                        lock(&self.sh)
                            .run_results
                            .insert(r.id, r.result.clone().unwrap_or(Json::Null));
                    }
                    self.open.truncate(i);
                    self.poll(bot);
                }
            }
            Event::Other { kind, obj } => {
                match kind.as_str() {
                    "temps" => lock(&self.sh).temps.apply(obj),
                    "bot" => match obj.get("n").str() {
                        Some("__preempt") => {
                            let v = obj.get("v");
                            self.preempt.store(
                                !v.is_null() && !v.absent() && v.bool() != Some(false),
                                std::sync::atomic::Ordering::SeqCst,
                            );
                        }
                        Some("__keep") if !obj.has("c") => {
                            lock(&self.sh).keep_fn = obj.get("v").get("fn").int().map(|v| v as u64);
                        }
                        _ => {}
                    },
                    "fact" => match obj.get("k").str() {
                        Some("keep") | None => {}
                        Some("difficulty") => {
                            lock(&self.sh).difficulty = obj.get("v").str().map(str::to_string)
                        }
                        Some("cancel") => self.cancel.cancel(),
                        Some(k) if PRELOADED.contains(&k) => {}
                        Some(k) => lock(&self.sh)
                            .facts
                            .entry(k.to_string())
                            .or_default()
                            .push_back(obj.get("v").clone()),
                    },
                    _ => {}
                }
                // facts, rules and registry changes are read by the walk when it next runs (they come within its synchronous run)
            }
            _ => {}
        }
    }

    fn tick(&mut self, bot: &mut Bot, _at: At) {
        if let Some(t) = self.task.as_mut() {
            t.physics_tick(bot);
        }
    }

    fn inbound(&mut self, bot: &mut Bot) {
        if let Some(t) = self.task.as_mut() {
            t.observe(bot);
        }
    }

    fn end(&mut self, res: &Res, bot: &mut Bot) -> Option<String> {
        lock(&self.sh).ended = true;
        self.resume(bot);
        let Some(mine) = self.outcome.as_ref() else {
            return Some(format!(
                "rust: the walk is still running at the recorded result; misses {:?}",
                lock(&self.sh).misses
            ));
        };
        let Some(rec) = res.result.as_ref() else {
            return Some(format!("recorded: threw {:?}", res.throw));
        };
        if rec.has("$cut") {
            let k = rec.get("kept");
            return (k.get("ok").bool() != mine.get("ok").bool()
                || k.get("reason").str() != mine.get("reason").str())
            .then(|| format!("result: recorded {k} | rust {mine}"));
        }
        crate::skills::l4::diff(&strip_times(rec), &strip_times(mine), "r").map(|d| {
            format!(
                "{d}; rust {}; misses {:?}",
                strip_times(mine),
                lock(&self.sh).misses
            )
        })
    }
}
