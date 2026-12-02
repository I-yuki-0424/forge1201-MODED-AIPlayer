//! L4 of the pit's units (docs/proposed/bot-rust/pit-jobs.md section 5; corpus FORMAT 8): every recorded `pit_unit` (pit.js createPitJob's
//! `runUnit`: the unit, then `unitTidy`) runs as the Rust unit ([`run_unit`] then [`PitJob::unit_tidy`]) on a fork of the recorded bot, from
//! the plan of its `pit_plan` and the plan's shared state at the unit's start (`opts.st`). Its own action-layer commands and work moves are
//! the Rust ones (their packets are the fork's and compared); the walks it asks for (nav's `go`, which nav L4 checks on its own) are applied
//! as recorded and their recorded result handed back. Every child the Rust unit issues is compared in order with the recorded children
//! (layer, name and arguments): a different child is a `miss`. The temporary-block registry is what the recording shows (`temps` events).

use super::pit::{Method, PitBox, PitState, TreeMark, C3};
use super::pit_job::{create_pit_job, pit_ledger, CrewPit, PitOpts};
use crate::bot::{At, Bot};
use crate::nav::go::{GoOpts, Target};
use crate::nav::l4::{BotRules, Inner, Replica};
use crate::proto::json::Json;
use crate::rec::corpus::{Cmd, Event, Res};
use crate::rec::follow::{Actor, Use};
use crate::skills::exec::{Io, Task, Turn};
use crate::skills::runner::Cancel;
use crate::skills::Rules;
use crate::work::bot::env::{BotEnv, Feed, Misses, PerBot, Work};
use crate::work::bot::l4::{cancel_at_of, corpus_pack, kept, rules_of, ReplayTemps};
use crate::work::shared::{write, WorkShared};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

/// Is this recorded command a pit unit?
pub fn is_pit_unit(c: &Cmd) -> bool {
    c.layer == "work" && c.name == "pit_unit"
}

/// A recorded pit job (`pit_plan`): the box and createPitJob's options.
#[derive(Clone, Debug)]
pub struct PlanSpec {
    pub box_: PitBox,
    pub lanes: usize,
    pub method: String,
    pub tile: i32,
    pub road: bool,
    pub plants: bool,
}

/// What the replay knows of one recorded unit before it starts.
#[derive(Clone, Debug, Default)]
pub struct UnitKnown {
    pub rules: BotRules,
    /// the server's difficulty as the service last polled it (`fact` difficulty: the walkers' night rule)
    pub difficulty: Option<String>,
    pub temps: Replica,
    pub plan: Option<PlanSpec>,
    /// its children (direct, or inside a work command nested in it), in order
    pub children: Vec<Inner>,
    pub result: Option<Json>,
}

#[derive(Clone, Debug, Default)]
pub struct UnitPrescan {
    pub units: HashMap<u64, UnitKnown>,
    pub format: i64,
}

fn plan_spec(e: &Json) -> Option<PlanSpec> {
    let b = e.get("box");
    let i = |v: &Json| v.int().map(|x| x as i32);
    let o = e.get("opts");
    Some(PlanSpec {
        box_: PitBox {
            x0: i(b.get("x0"))?,
            z0: i(b.get("z0"))?,
            x1: i(b.get("x1"))?,
            z1: i(b.get("z1"))?,
            top: i(b.get("top"))?,
            bottom: i(b.get("bottom"))?,
        },
        lanes: o.get("lanes").int().unwrap_or(0).max(0) as usize,
        method: o.get("method").str().unwrap_or("rows").to_string(),
        tile: o.get("tile").int().unwrap_or(5) as i32,
        road: o.get("road").bool() != Some(false),
        plants: o.get("plants").bool() == Some(true),
    })
}

/// One pass over a file: the units, the rules and registry at each one's start, their children and results.
pub fn prescan(path: &std::path::Path) -> Result<UnitPrescan, String> {
    let rd = crate::rec::corpus::Reader::open(path)?;
    let mut out = UnitPrescan::default();
    let mut rules = BotRules::default();
    let mut temps = Replica::default();
    let mut plans: HashMap<i64, PlanSpec> = HashMap::new();
    let mut difficulty: Option<String> = None;
    // open commands: (id, layer, the unit they are in)
    let mut open: Vec<(u64, String, Option<u64>)> = Vec::new();
    let mut where_: HashMap<u64, (u64, usize)> = HashMap::new();
    for ev in rd {
        match ev? {
            Event::Hello(h) => out.format = h.format,
            Event::Cmd(c) => {
                let parent = open.last().cloned();
                if parent.is_none() && is_pit_unit(&c) {
                    let plan = c
                        .args
                        .get("plan")
                        .int()
                        .and_then(|i| plans.get(&i).cloned());
                    out.units.insert(
                        c.id,
                        UnitKnown {
                            rules: rules.clone(),
                            difficulty: difficulty.clone(),
                            temps: temps.clone(),
                            plan,
                            ..UnitKnown::default()
                        },
                    );
                    open.push((c.id, c.layer.clone(), Some(c.id)));
                    continue;
                }
                let top = parent.as_ref().and_then(|p| p.2);
                if let (Some(top), Some(p)) = (top, parent.as_ref()) {
                    if p.1 == "work" && c.layer != "work" && c.layer != "expert" {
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
                "fact" if obj.get("k").str() == Some("difficulty") => {
                    difficulty = obj.get("v").str().map(str::to_string);
                }
                "pit_plan" => {
                    if let (Some(i), Some(s)) = (obj.get("id").int(), plan_spec(&obj)) {
                        plans.insert(i, s);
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
    misses: Vec<String>,
    /// children by layer as the Rust unit issued them (execute, run, nav)
    issued: HashMap<String, u64>,
}

type Sh = Arc<Mutex<FeedSh>>;

fn lock(s: &Sh) -> MutexGuard<'_, FeedSh> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn same(rec: &Json, mine: &Json) -> bool {
    crate::skills::l4::diff(rec, mine, "args").is_none()
}

/// The replay's feed: the unit's own children compared in order with the recorded ones; its walks applied as recorded.
struct ReplayFeed {
    sh: Sh,
}

impl Feed for ReplayFeed {
    fn exec(&mut self, name: &str, args: &Json) -> (Option<i64>, Option<u64>) {
        let mut g = lock(&self.sh);
        *g.issued.entry("execute".into()).or_default() += 1;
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
        *g.issued.entry("run".into()).or_default() += 1;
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
            *g.issued.entry("nav".into()).or_default() += 1;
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

fn c3(v: &Json) -> Option<C3> {
    Some([
        v.at(0).int()? as i32,
        v.at(1).int()? as i32,
        v.at(2).int()? as i32,
    ])
}
fn cells(v: &Json) -> Vec<C3> {
    v.items().iter().filter_map(c3).collect()
}

/// The plan's shared state as the recorder wrote it (`opts.st`).
pub fn state_of(st: &Json) -> PitState {
    let mut s = PitState {
        clear_plants: st.get("clearPlants").bool() == Some(true),
        wrapping: st.get("wrapping").bool() == Some(true),
        ..PitState::default()
    };
    s.accepted = cells(st.get("accepted")).into_iter().collect();
    for t in st.get("trees").items() {
        let (Some(id), m) = (t.at(0).str(), t.at(1)) else {
            continue;
        };
        s.trees.insert(
            id.to_string(),
            TreeMark {
                busy: m.get("busy").bool() == Some(true),
                by: m.get("by").str().map(str::to_string),
                done: m.get("done").bool() == Some(true),
                again: m.get("again").bool() == Some(true),
                n: m.get("n").int().unwrap_or(0).max(0) as u32,
                error: m.get("error").str().map(str::to_string),
            },
        );
    }
    s.tree_failed = cells(st.get("treeFailed")).into_iter().collect();
    s.lake_filled = cells(st.get("lakeFilled"));
    let fp = st.get("floorPending");
    s.floor_pending_on = !fp.is_null() && !fp.absent();
    s.floor_pending = cells(fp);
    s
}

/// The temps registry of the work env from the recording's replica.
fn fill_temps(ws: &WorkShared, r: &Replica) {
    let mut t = write(&ws.temps);
    *t = crate::work::temps::Temps::new(Arc::new(|| 0.0));
    for q in r.list() {
        t.add(&crate::work::temps::AddSpec {
            dim: Some(q.dim.clone()),
            x: f64::from(q.cell[0]),
            y: f64::from(q.cell[1]),
            z: f64::from(q.cell[2]),
            item: q.item.clone(),
            kind: Some(q.kind.clone()),
            by: q.by.clone(),
            job: None,
            at: Some(q.at),
        });
    }
}

/// The pit unit as the L4 actor.
pub struct UnitActor {
    base: Rules,
    known: UnitKnown,
    sh: Sh,
    site: Option<Arc<ReplayTemps>>,
    ws: Option<Arc<WorkShared>>,
    replica: Replica,
    task: Option<Task<Json>>,
    pub outcome: Option<Json>,
    /// open nested commands: (id, layer, recorded: a walk or inside one)
    open: Vec<(u64, String, bool)>,
    recorded: HashSet<u64>,
}

impl UnitActor {
    pub fn new(base: Rules, known: UnitKnown) -> UnitActor {
        UnitActor {
            base,
            replica: known.temps.clone(),
            known,
            sh: Arc::new(Mutex::new(FeedSh::default())),
            site: None,
            ws: None,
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
    /// The children the Rust unit issued, by layer.
    pub fn issued(&self) -> HashMap<String, u64> {
        lock(&self.sh).issued.clone()
    }
}

/// The recorded unit's job: its plan (`pit_plan`) over a crew ledger, the shared state of `st`.
pub fn job_of(spec: &PlanSpec, st: &Json) -> Result<CrewPit, String> {
    let m = Method::parse(&spec.method).ok_or_else(|| format!("method {}", spec.method))?;
    let job = create_pit_job(
        &spec.box_,
        &PitOpts {
            lanes: spec.lanes,
            method: m,
            tile: spec.tile,
            road: spec.road,
            plants: spec.plants,
        },
        |p| pit_ledger(p, Arc::new(|| 0.0)),
    )?;
    *super::pit_unit::lk(&job.st) = state_of(st);
    Ok(job)
}

impl Actor for UnitActor {
    fn start(&mut self, cmd: &Cmd, bot: &mut Bot) {
        // the night rule reads the server's difficulty (process-wide, as shelter.js's module state): the one the service last polled
        crate::nav::shelter::set_difficulty(self.known.difficulty.as_deref());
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
        }
        let ws = WorkShared::new(
            crate::work::temps::Temps::new(Arc::new(|| 0.0)),
            crate::work::sites::Sites::new(&[]),
            crate::work::tempblocks::TempBlocks::default(),
        );
        fill_temps(&ws, &self.known.temps);
        self.ws = Some(ws.clone());
        let rules = Arc::new(rules_of(&self.base, &self.known.rules, site));
        let mut pack = corpus_pack();
        pack.reserve = self.known.rules.reserve.clone();
        let job = self
            .known
            .plan
            .as_ref()
            .ok_or_else(|| "no pit_plan before the unit".to_string())
            .and_then(|s| job_of(s, cmd.opts.get("st")));
        let (args, opts, sh) = (cmd.args.clone(), cmd.opts.clone(), self.sh.clone());
        let mut t: Task<Json> = Task::new(bot, move |io| {
            Box::pin(async move {
                let job = match job {
                    Ok(j) => j,
                    Err(e) => {
                        return crate::work::bot::env::res_json(
                            false,
                            Some("internal"),
                            crate::skills::runner::j::s(&e),
                        )
                    }
                };
                let work = Work {
                    ws: Some(ws),
                    stock_miss: Some(Misses::new(120000.0)),
                    worker: true,
                    ..Work::default()
                };
                let mut env =
                    BotEnv::new(io, rules, pack, Cancel::default(), work, PerBot::default());
                env.feed = Box::new(ReplayFeed { sh });
                let w = opts.get("within");
                if !w.is_null() && !w.absent() {
                    env.within = Some(w.clone());
                }
                let rid = args.get("region").str().unwrap_or("").to_string();
                let u = args.get("unit").get("unit").int().unwrap_or(0);
                let Some(reg) = job.plan.regions.iter().find(|r| r.id == rid).cloned() else {
                    return crate::work::bot::env::res_json(
                        false,
                        Some("internal"),
                        crate::skills::runner::j::s(&format!("no region {rid} in the plan")),
                    );
                };
                let plan = job.plan.clone();
                let res = super::pit_unit::run_unit(&plan, &job.st, &reg, u, &mut env).await;
                job.unit_tidy(&mut env).await;
                res
            })
        });
        // the walk planner's slices (the router's preconditions, the action layer's walks): one at each recorded `turn` marker, as the JS
        // sliced search went on there (FORMAT 6/8 marks them in the unit's own context too)
        t.io().set_slices(crate::skills::exec::Slices::Marked);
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
            if ev.get("kind").str() == Some("turn") {
                if let Some(t) = self.task.as_mut() {
                    if t.run_slice(bot, 64) {
                        self.outcome = t.take();
                        self.task = None;
                    }
                }
            }
            return Use::Recorded;
        }
        self.resume(bot);
        Use::Own
    }

    fn inbound(&mut self, bot: &mut Bot) {
        if let Some(t) = self.task.as_mut() {
            t.observe(bot);
        }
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
            Event::Other { kind, obj }
                if kind == "fact" && obj.get("k").str() == Some("difficulty") =>
            {
                crate::nav::shelter::set_difficulty(obj.get("v").str());
            }
            Event::Other { kind, obj } if kind == "temps" => {
                if let Some(s) = &self.site {
                    s.apply(obj);
                }
                self.replica.apply(obj);
                if let Some(ws) = &self.ws {
                    fill_temps(ws, &self.replica);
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
            let wait = self.task.as_ref().map(|t| format!("{:?}", t.waiting()));
            let issued = self.issued();
            return Some(format!(
                "rust: the unit is still running at the recorded result (waiting {wait:?}, children issued {issued:?}); misses {:?}",
                misses.iter().take(6).collect::<Vec<_>>()
            ));
        };
        let Some(rec) = res.result.as_ref() else {
            return Some(format!("recorded: threw {:?}", res.throw));
        };
        let left = {
            let g = lock(&self.sh);
            g.execs.len() + g.runs.len() + g.navs.len()
        };
        let d = crate::skills::l4::diff(&kept(rec), &kept(mine), "r");
        // the wall-clock measurements of the unit (Date.now differences inside synchronous JS code: the replay's clock is the recorded
        // one, which stands still there) apart: `timing only` when nothing else differs
        let dt = crate::skills::l4::diff(&untimed(&kept(rec)), &untimed(&kept(mine)), "r");
        match (d, misses.is_empty() && left == 0) {
            (None, true) => None,
            (Some(d), true) if dt.is_none() => Some(format!("{TIMING_ONLY}: {d}")),
            (d, _) => Some(format!(
                "{}; rust {}; misses {:?}; recorded children not issued {left}",
                d.unwrap_or_else(|| "result equal".into()),
                mine.to_string().chars().take(600).collect::<String>(),
                misses.iter().take(6).collect::<Vec<_>>()
            )),
        }
    }
}

/// The start of an [`Actor::end`] answer whose only difference is in wall-clock measurements.
pub const TIMING_ONLY: &str = "timing only";

/// A unit's result without its wall-clock measurements (`ms` and `...Ms` keys, `slowCell`: the slowest cell by its time).
pub fn untimed(v: &Json) -> Json {
    match v {
        Json::Obj(o) => Json::Obj(
            o.iter()
                .filter(|(k, _)| !(k == "ms" || k.ends_with("Ms") || k == "slowCell"))
                .map(|(k, x)| (k.clone(), untimed(x)))
                .collect(),
        ),
        Json::Arr(a) => Json::Arr(a.iter().map(untimed).collect()),
        other => other.clone(),
    }
}
