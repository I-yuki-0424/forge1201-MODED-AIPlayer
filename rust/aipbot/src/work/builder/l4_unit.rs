//! The builder's unit-level L4 (FORMAT 8, docs/proposed/bot-rust/corpus.md section 2.7): a recorded unit (`work` command `builder_unit`, its
//! opts the job's state at the unit's start) runs as the Rust unit runner ([`super::run::run_unit`]) over a [`BotEnv`] on the fork of the
//! recorded bot (rec::follow). Its own action-layer commands and work moves are the Rust ones (their packets are the fork's and compared); the
//! walks it asks for (nav, checked by nav L4 on its own) are applied as recorded and their recorded result handed back; the other bots' places
//! it reads are the recorded answers (`builder_others`, in order). Every child the Rust unit issues is compared in order with the recorded
//! children (name and arguments; a different one is a `miss`), and the unit's result with the recorded one (ok, reason, partial, holdMs, the
//! counters and the words of the detail; a cell as x, y, z, block).

use super::gate::{Crew, Strand};
use super::job::{Core, Shared};
use super::l4::plan_of_spec;
use super::plan::Plan;
use super::P3;
use crate::bot::{At, Bot};
use crate::nav::env::Spot;
use crate::nav::go::{GoOpts, Target};
use crate::nav::l4::{BotRules, Inner, Replica};
use crate::proto::json::Json;
use crate::rec::corpus::{Cmd, Event, Res};
use crate::rec::follow::{Actor, Use};
use crate::skills::exec::{Io, Task, Turn};
use crate::skills::runner::{j, Cancel};
use crate::skills::Rules;
use crate::work::bot::env::{BotEnv, Feed, Misses, PerBot, Work};
use crate::work::bot::l4::{cancel_at_of, corpus_pack, kept, rules_of, ReplayTemps};
use crate::work::jobs::crew;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

/// Is this recorded command a station builder's unit?
pub fn is_unit(c: &Cmd) -> bool {
    c.layer == "work" && c.name == "builder_unit"
}

/// What the replay knows of one recorded unit before it starts.
#[derive(Clone, Debug, Default)]
pub struct UnitKnown {
    pub rules: BotRules,
    pub temps: Replica,
    /// its direct children, in order
    pub children: Vec<Inner>,
    /// the `builder_others` answers, in order
    pub others: Vec<Vec<[f64; 3]>>,
    pub result: Option<Json>,
}

/// The units of one file and the plans they belong to (by the recording's plan id).
#[derive(Clone, Debug, Default)]
pub struct UnitPrescan {
    pub units: HashMap<u64, UnitKnown>,
    pub plans: HashMap<i64, Json>,
    pub format: i64,
}

pub fn prescan(path: &std::path::Path) -> Result<UnitPrescan, String> {
    let rd = crate::rec::corpus::Reader::open(path)?;
    let mut out = UnitPrescan::default();
    let mut rules = BotRules::default();
    let mut temps = Replica::default();
    // open commands: (id, layer, the unit it is in)
    let mut open: Vec<(u64, String, Option<u64>)> = Vec::new();
    let mut where_: HashMap<u64, (u64, usize)> = HashMap::new();
    for ev in rd {
        match ev? {
            Event::Hello(h) => out.format = h.format,
            Event::Cmd(c) => {
                let parent = open.last().cloned();
                if parent.is_none() && is_unit(&c) {
                    out.units.insert(
                        c.id,
                        UnitKnown {
                            rules: rules.clone(),
                            temps: temps.clone(),
                            ..UnitKnown::default()
                        },
                    );
                    open.push((c.id, c.layer.clone(), Some(c.id)));
                    continue;
                }
                let top = parent.as_ref().and_then(|p| p.2);
                if let (Some(top), Some(p)) = (top, parent.as_ref()) {
                    // a direct child of the unit (the unit's own command, not one a walk or a move runs inside it)
                    if p.0 == top {
                        if let Some(k) = out.units.get_mut(&top) {
                            where_.insert(c.id, (top, k.children.len()));
                            k.children.push(Inner {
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
                if let Some(k) = out.units.get_mut(&r.id) {
                    k.result = r.result.clone();
                }
                if let Some((top, i)) = where_.get(&r.id) {
                    if let Some(x) = out.units.get_mut(top).and_then(|k| k.children.get_mut(*i)) {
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
                "bplan" => {
                    if let Some(id) = obj.get("id").int() {
                        out.plans.insert(id, obj.get("spec").clone());
                    }
                }
                "builder_others" => {
                    if let Some(top) = open.first().and_then(|o| o.2) {
                        if let Some(k) = out.units.get_mut(&top) {
                            k.others.push(
                                obj.get("v")
                                    .items()
                                    .iter()
                                    .map(|p| {
                                        [
                                            p.at(0).num().unwrap_or(0.0),
                                            p.at(1).num().unwrap_or(0.0),
                                            p.at(2).num().unwrap_or(0.0),
                                        ]
                                    })
                                    .collect(),
                            );
                        }
                    }
                }
                "frame" => {
                    if let Some(c) = obj.get("c").int() {
                        if let Some((top, i)) = where_.get(&(c as u64)) {
                            if let Some(x) =
                                out.units.get_mut(top).and_then(|k| k.children.get_mut(*i))
                            {
                                if x.body.is_none() {
                                    x.body = obj.get("b").int();
                                }
                            }
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(out)
}

#[derive(Default)]
struct FeedSh {
    execs: VecDeque<Inner>,
    runs: VecDeque<Inner>,
    navs: VecDeque<Inner>,
    nav_results: HashMap<u64, Json>,
    others: VecDeque<Vec<[f64; 3]>>,
    misses: Vec<String>,
}
type Sh = Arc<Mutex<FeedSh>>;
fn lock(s: &Sh) -> MutexGuard<'_, FeedSh> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}
fn same(rec: &Json, mine: &Json) -> bool {
    crate::skills::l4::diff(rec, mine, "args").is_none()
}

/// The replay's feed (work_bot's ReplayFeed for the unit's children).
struct ReplayFeed {
    sh: Sh,
}
impl Feed for ReplayFeed {
    fn exec(&mut self, name: &str, args: &Json) -> (Option<i64>, Option<u64>) {
        let mut g = lock(&self.sh);
        let rec = g.execs.pop_front();
        match &rec {
            Some(r) if r.name == name && same(&r.args, args) => {}
            other => {
                let m = format!(
                    "exec {name} {args}: recorded {:?}",
                    other.as_ref().map(|r| format!("{} {}", r.name, r.args))
                );
                g.misses.push(m);
            }
        }
        rec.map_or((None, None), |r| (r.body, cancel_at_of(r.result.as_ref())))
    }
    fn run(&mut self, name: &str, args: &Json) -> (Option<i64>, Option<u64>) {
        let mut g = lock(&self.sh);
        let rec = g.runs.pop_front();
        let want = crate::work::bot::moves::fn_name(name);
        match &rec {
            Some(r) if (r.name == name || r.name == want) && same(&r.args, args) => {}
            other => {
                let m = format!(
                    "run {name} {args}: recorded {:?}",
                    other.as_ref().map(|r| format!("{} {}", r.name, r.args))
                );
                g.misses.push(m);
            }
        }
        rec.map_or((None, None), |r| (r.body, cancel_at_of(r.result.as_ref())))
    }
    fn walk(
        &mut self,
        io: &Arc<Io>,
        t: &Target,
        o: &GoOpts,
    ) -> Option<Pin<Box<dyn Future<Output = Json> + Send>>> {
        let rec = {
            let mut g = lock(&self.sh);
            let rec = g.navs.pop_front();
            let mine = t.to_json();
            match &rec {
                Some(r)
                    if same(&r.args, &mine)
                        && r.opts.get("near").num() == o.near
                        && r.opts.get("nearY").num() == o.near_y => {}
                other => {
                    let m = format!(
                        "walk {mine} near {:?} {:?}: recorded {:?}",
                        o.near,
                        o.near_y,
                        other
                            .as_ref()
                            .map(|r| format!("{} {} {}", r.name, r.args, r.opts))
                    );
                    g.misses.push(m);
                }
            }
            rec
        };
        let (sh, io) = (self.sh.clone(), io.clone());
        Some(Box::pin(async move {
            let Some(rec) = rec else {
                return crate::work::bot::env::res_json(false, Some("internal"), Json::Null);
            };
            loop {
                if let Some(r) = lock(&sh).nav_results.get(&rec.id) {
                    return kept(r);
                }
                let after = io.sig().turns;
                Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        }))
    }
}

fn num_or(v: &Json, d: f64) -> f64 {
    v.num().unwrap_or(d)
}
fn key3(s: &str) -> Option<P3> {
    let mut it = s.split(',').map(|x| x.trim().parse::<i32>().ok());
    Some([it.next()??, it.next()??, it.next()??])
}

/// The job as the recorded unit found it (`opts`, record.js `unitState`): the plan, the crew's fields, the supply memory, the ledger's states.
pub fn shared_of(
    plan: Plan,
    unit: usize,
    st: &Json,
    lease_ms: f64,
    others: Option<super::job::Others>,
) -> Shared {
    let me = st.get("me").str().unwrap_or("").to_string();
    let mut crew = Crew {
        late_ok: st.get("lateOk").bool(),
        last_progress: num_or(st.get("lastProgress"), 0.0),
        first: st
            .get("first")
            .items()
            .iter()
            .map(|v| v.num().map(|n| n as usize))
            .collect(),
        ..Crew::default()
    };
    let n = |k: &str| num_or(st.get(k), 0.0) as u32;
    if n("waits") > 0 {
        crew.waits.insert(unit, n("waits"));
    }
    if n("noStation") > 0 {
        crew.no_station.insert(unit, n("noStation"));
    }
    if n("budget") > 0 {
        crew.budget.insert(unit, n("budget"));
    }
    let s = st.get("strand");
    if !s.is_null() {
        crew.strand.insert(
            me.clone(),
            Strand {
                at: [
                    num_or(s.get("x"), 0.0) as i32,
                    num_or(s.get("y"), 0.0) as i32,
                    num_or(s.get("z"), 0.0) as i32,
                ],
                n: num_or(s.get("n"), 0.0) as u32,
            },
        );
    }
    let hist: Vec<f64> = st
        .get("strandHist")
        .items()
        .iter()
        .filter_map(Json::num)
        .collect();
    if !hist.is_empty() {
        crew.strand_hist.insert(me.clone(), hist);
    }
    if let Json::Obj(o) = st.get("digWalk") {
        for (k, v) in o {
            if let Some(p) = key3(k) {
                crew.dig_walk.insert(p, num_or(v, 0.0) as u32);
            }
        }
    }
    crew.world_of = Some(me.clone());
    let mut sup = super::job::SupplyMem::default();
    if let Json::Obj(o) = st.get("wanted") {
        sup.wanted = o.iter().map(|(k, v)| (k.clone(), num_or(v, 0.0))).collect();
    }
    for e in st.get("supplyMem").items().iter() {
        let it = e.at(0).str().unwrap_or("").to_string();
        let set: HashSet<P3> = e
            .at(1)
            .items()
            .iter()
            .filter_map(|k| k.str().and_then(key3))
            .collect();
        sup.mem.insert(it, set);
    }
    let rows = plan.units.len();
    let mut l = crew::Ledger::<Json>::new(super::job::ledger_opts(lease_ms, None));
    if rows > 0 {
        let _ = l.add_region(crew::RegionSpec::<Json>::new(
            "b0",
            crew::Pos::default(),
            1,
            rows,
        ));
        if let Some(r) = l.regions.get_mut(&"b0".to_string()) {
            for (i, v) in st.get("state").items().iter().enumerate() {
                if let (Some(s), Some(x)) = (v.num(), r.state.get_mut(i)) {
                    *x = s as u8;
                }
            }
        }
    }
    let mut tt = HashMap::new();
    let t = num_or(st.get("tempTry"), 0.0);
    if t != 0.0 {
        tt.insert(me.clone(), t);
    }
    let mut beds = HashSet::new();
    if st.get("bedsOwn").bool() == Some(true) {
        beds.insert(me);
    }
    let core = Core::replay(plan, crew, sup, tt, beds, others);
    Shared {
        core: Arc::new(core),
        ledger: Arc::new(Mutex::new(l)),
    }
}

/// The recorded unit as the L4 actor.
pub struct UnitActor {
    base: Rules,
    known: UnitKnown,
    plan: Option<Plan>,
    sh: Sh,
    site: Option<Arc<ReplayTemps>>,
    task: Option<Task<Json>>,
    pub outcome: Option<Json>,
    open: Vec<(u64, String, bool)>,
    recorded: HashSet<u64>,
}

impl UnitActor {
    /// `plan`: the recorded plan of this unit (planned again from its `bplan`).
    pub fn new(base: Rules, known: UnitKnown, plan: Option<Plan>) -> UnitActor {
        UnitActor {
            base,
            known,
            plan,
            sh: Arc::new(Mutex::new(FeedSh::default())),
            site: None,
            task: None,
            outcome: None,
            open: Vec::new(),
            recorded: HashSet::new(),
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

impl Actor for UnitActor {
    fn start(&mut self, cmd: &Cmd, bot: &mut Bot) {
        let site = Arc::new(ReplayTemps {
            reg: Mutex::new(self.known.temps.clone()),
            avoid: self.known.rules.avoid,
        });
        self.site = Some(site.clone());
        {
            let mut g = lock(&self.sh);
            for c in &self.known.children {
                match c.layer.as_str() {
                    "execute" => g.execs.push_back(c.clone()),
                    "run" => g.runs.push_back(c.clone()),
                    "nav" => g.navs.push_back(c.clone()),
                    _ => {}
                }
            }
            g.others = self.known.others.iter().cloned().collect();
        }
        let Some(plan) = self.plan.take() else {
            self.outcome = Some(j::o(vec![("noPlan", j::b(true))]));
            return;
        };
        let unit = cmd.args.get("unit").num().unwrap_or(0.0) as usize;
        // the unit's own `env.others()` calls answer in the recorded order; the env's other readers (a step aside, a walk's spots) read the
        // last answer given (JS reads its service's live list there, unrecorded)
        let osh = self.sh.clone();
        let last: Arc<Mutex<Vec<[f64; 3]>>> = Arc::new(Mutex::new(Vec::new()));
        let l2 = last.clone();
        let unit_others: super::job::Others = Arc::new(move || {
            let mut g = lock(&osh);
            match g.others.pop_front() {
                Some(v) => {
                    *l2.lock().unwrap_or_else(|e| e.into_inner()) = v.clone();
                    v
                }
                None => {
                    g.misses.push("others: no recorded answer left".into());
                    Vec::new()
                }
            }
        });
        let shared = Arc::new(shared_of(plan, unit, &cmd.opts, 45000.0, Some(unit_others)));
        let rules = Arc::new(rules_of(&self.base, &self.known.rules, site));
        let mut pack = corpus_pack();
        pack.reserve = self.known.rules.reserve.clone();
        let (opts, sh) = (cmd.opts.clone(), self.sh.clone());
        let mut t: Task<Json> = Task::new(bot, move |io| {
            Box::pin(async move {
                let others: crate::work::bot::env::OthersFn = Arc::new(move |_me: &str| {
                    last.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .map(|p| Spot {
                            name: String::new(),
                            pos: *p,
                        })
                        .collect()
                });
                let work = Work {
                    stock_miss: Some(Misses::new(120000.0)),
                    others: Some(others),
                    worker: true,
                    ..Work::default()
                };
                let mut env =
                    BotEnv::new(io, rules, pack, Cancel::default(), work, PerBot::default());
                env.feed = Box::new(ReplayFeed { sh });
                env.sites = crate::work::bot::l4_work::sites_of(opts.get("sites"));
                super::run::run_unit(&shared, unit, &mut env).await
            })
        });
        if t.resume(bot) {
            self.outcome = t.take();
        } else {
            self.task = Some(t);
        }
    }

    fn input_of(&mut self, kind: &str, _ev: &Json, c: Option<u64>, bot: &mut Bot, _at: At) -> Use {
        if c.is_some_and(|c| self.recorded.contains(&c)) || kind == "timer" {
            return Use::Recorded;
        }
        self.resume(bot);
        Use::Own
    }

    fn event(&mut self, ev: &Event, bot: &mut Bot, _at: At) {
        match ev {
            Event::Cmd(c) => {
                let parent = self.open.last().cloned();
                let rec = c.layer == "nav" || parent.as_ref().is_some_and(|p| p.2);
                if rec {
                    self.recorded.insert(c.id);
                }
                self.open.push((c.id, c.layer.clone(), rec));
                self.resume(bot);
            }
            Event::Res(r) => {
                if let Some(i) = self.open.iter().position(|x| x.0 == r.id) {
                    if self.open[i].1 == "nav" && (i == 0 || !self.open[i - 1].2) {
                        lock(&self.sh)
                            .nav_results
                            .insert(r.id, r.result.clone().unwrap_or(Json::Null));
                    }
                    self.open.truncate(i);
                    self.resume(bot);
                }
            }
            Event::Other { kind, obj } if kind == "temps" => {
                if let Some(s) = &self.site {
                    s.apply(obj);
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self, bot: &mut Bot, _at: At) {
        if let Some(t) = self.task.as_mut() {
            t.physics_tick(bot);
        }
    }

    fn end(&mut self, res: &Res, bot: &mut Bot) -> Option<String> {
        self.resume(bot);
        let misses = self.misses();
        let Some(mine) = self.outcome.as_ref() else {
            return Some(format!(
                "rust: the unit is still running at the recorded result; misses {misses:?}"
            ));
        };
        let Some(rec) = res.result.as_ref() else {
            return Some(format!("recorded: threw {:?}", res.throw));
        };
        let (a, b) = (unit_shape(&kept(rec)), unit_shape(mine));
        let d = crate::skills::l4::diff(&a, &b, "r");
        match (d, misses.is_empty()) {
            (None, true) => None,
            (d, _) => Some(format!(
                "{}; rust {b}; recorded {a}; misses {misses:?}",
                d.unwrap_or_else(|| "result equal".into())
            )),
        }
    }
}

/// What the L4 compares of a unit's result (JS puts whole cell objects into the detail; a cell is compared as x, y, z, block).
pub fn unit_shape(r: &Json) -> Json {
    fn cell(v: &Json) -> Json {
        if v.is_null() {
            return Json::Null;
        }
        j::o(vec![
            ("x", v.get("x").clone()),
            ("y", v.get("y").clone()),
            ("z", v.get("z").clone()),
            ("block", v.get("block").clone()),
        ])
    }
    let d = r.get("detail");
    let mut kept_d = Vec::new();
    for k in [
        "placed",
        "skipped",
        "fixed",
        "poured",
        "stations",
        "trips",
        "late",
        "useFailed",
        "noMove",
        "waiting",
        "why",
        "stage",
        "item",
        "reason",
    ] {
        if !d.get(k).is_null() {
            kept_d.push((k, d.get(k).clone()));
        }
    }
    if !d.get("cell").is_null() {
        kept_d.push(("cell", cell(d.get("cell"))));
    }
    let mut v = vec![
        ("ok", r.get("ok").clone()),
        ("reason", r.get("reason").clone()),
        ("partial", r.get("partial").clone()),
        ("holdMs", r.get("holdMs").clone()),
        ("detail", j::o(kept_d)),
    ];
    v.retain(|e| !e.1.is_null());
    j::o(v)
}

/// A plan from its recorded `bplan` spec.
pub fn plan_of(spec: &Json) -> Option<Plan> {
    plan_of_spec(spec).ok()
}
