//! The work layer's commands (FORMAT 6 layer `work`: a `script`, the upkeep `maintain`; FORMAT 7: the operator's `journey`) as the L4 replay's actor (rec::follow;
//! docs/proposed/bot-rust/work-bot.md section 2.4): the command runs as the Rust script runner / upkeep over a [`BotEnv`] on the fork of the
//! recorded bot. Its own action-layer commands and work moves (withdraw, takeUsable, depositMany ...) are the Rust ones (their packets are
//! the fork's own and compared); the walks it asks for (nav `go`, which nav L4 checks on its own) are applied as recorded and their
//! recorded result handed back. Every child the Rust command issues is compared in order with the recorded children (name and arguments):
//! a different child is a `miss`, reported with the result.

use super::env::{BotEnv, Feed, Misses, PerBot, Work};
use super::l4::{cancel_at_of, corpus_pack, kept, rules_of, ReplayTemps};
use crate::bot::{At, Bot};
use crate::nav::go::{GoOpts, Target};
use crate::nav::l4::{BotRules, Inner, Replica};
use crate::proto::json::Json;
use crate::rec::corpus::{Cmd, Event, Res};
use crate::rec::follow::{Actor, Use};
use crate::skills::exec::{Io, Task, Turn};
use crate::skills::runner::Cancel;
use crate::skills::Rules;
use crate::work::sites::{SiteSpec, Sites};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

/// Is this recorded command a work-layer command the replay runs?
pub fn is_work(c: &Cmd) -> bool {
    c.layer == "work" && matches!(c.name.as_str(), "script" | "maintain" | "journey")
}

/// What the replay knows of one recorded work command before it starts.
#[derive(Clone, Debug, Default)]
pub struct WorkKnown {
    pub rules: BotRules,
    pub temps: Replica,
    /// its children (direct children of it or of a work command nested in it), in order
    pub children: Vec<Inner>,
    pub result: Option<Json>,
}

#[derive(Clone, Debug, Default)]
pub struct WorkPrescan {
    pub cmds: HashMap<u64, WorkKnown>,
    pub format: i64,
}

pub fn prescan(path: &std::path::Path) -> Result<WorkPrescan, String> {
    let rd = crate::rec::corpus::Reader::open(path)?;
    let mut out = WorkPrescan::default();
    let mut rules = BotRules::default();
    let mut temps = Replica::default();
    // open commands: (id, layer, the top work command)
    let mut open: Vec<(u64, String, Option<u64>)> = Vec::new();
    let mut where_: HashMap<u64, (u64, usize)> = HashMap::new();
    for ev in rd {
        match ev? {
            Event::Hello(h) => out.format = h.format,
            Event::Cmd(c) => {
                let parent = open.last().cloned();
                if parent.is_none() && is_work(&c) {
                    out.cmds.insert(
                        c.id,
                        WorkKnown {
                            rules: rules.clone(),
                            temps: temps.clone(),
                            ..WorkKnown::default()
                        },
                    );
                    open.push((c.id, c.layer.clone(), Some(c.id)));
                    continue;
                }
                let top = parent.as_ref().and_then(|p| p.2);
                if let (Some(top), Some(p)) = (top, parent.as_ref()) {
                    if p.1 == "work" && c.layer != "work" {
                        if let Some(k) = out.cmds.get_mut(&top) {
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
                if let Some(k) = out.cmds.get_mut(&r.id) {
                    k.result = r.result.clone();
                }
                if let Some((top, i)) = where_.get(&r.id) {
                    if let Some(x) = out.cmds.get_mut(top).and_then(|k| k.children.get_mut(*i)) {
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
                "frame" => {
                    if let Some(c) = obj.get("c").int() {
                        if let Some((top, i)) = where_.get(&(c as u64)) {
                            if let Some(x) =
                                out.cmds.get_mut(top).and_then(|k| k.children.get_mut(*i))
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
}

type Sh = Arc<Mutex<FeedSh>>;

fn lock(s: &Sh) -> MutexGuard<'_, FeedSh> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// The replay's feed (module doc).
struct ReplayFeed {
    sh: Sh,
}

fn same(rec: &Json, mine: &Json) -> bool {
    crate::skills::l4::diff(rec, mine, "args").is_none()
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
        let want = super::moves::fn_name(name);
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
                return super::env::res_json(false, Some("internal"), Json::Null);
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

/// The recorded `sites` option (`{reach, list}`) as the script's `env.sites`.
pub fn sites_of(v: &Json) -> Option<Sites> {
    if v.absent() || v.is_null() {
        return None;
    }
    let specs: Vec<SiteSpec> = v.get("list").items().iter().map(site_spec).collect();
    let mut s = Sites::new(&specs);
    if let Some(r) = v.get("reach").num() {
        s.reach = r;
    }
    Some(s)
}

/// A site's JSON (`{name, x, y, z, purpose, tags, ...}`) as the registry's spec.
pub fn site_spec(v: &Json) -> SiteSpec {
    let st = |k: &str| match v.get(k) {
        Json::Str(s) => Some(s.clone()),
        Json::Num(n) => Some(crate::nav::go::num_text(*n)),
        _ => None,
    };
    SiteSpec {
        name: st("name"),
        x: v.get("x").num(),
        y: v.get("y").num(),
        z: v.get("z").num(),
        purpose: st("purpose"),
        tags: v.has("tags").then(|| {
            v.get("tags")
                .items()
                .iter()
                .filter_map(|t| t.str().map(str::to_string))
                .collect()
        }),
        ..SiteSpec::default()
    }
}

/// The work command as the L4 actor.
pub struct WorkActor {
    base: Rules,
    known: WorkKnown,
    sh: Sh,
    site: Option<Arc<ReplayTemps>>,
    task: Option<Task<Json>>,
    pub outcome: Option<Json>,
    /// open nested commands: (id, layer, recorded: a walk or inside one)
    open: Vec<(u64, String, bool)>,
    recorded: HashSet<u64>,
}

impl WorkActor {
    pub fn new(base: Rules, known: WorkKnown) -> WorkActor {
        WorkActor {
            base,
            known,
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

impl Actor for WorkActor {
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
        }
        let rules = Arc::new(rules_of(&self.base, &self.known.rules, site));
        let mut pack = corpus_pack();
        pack.reserve = self.known.rules.reserve.clone();
        let (name, args, opts, sh) = (
            cmd.name.clone(),
            cmd.args.clone(),
            cmd.opts.clone(),
            self.sh.clone(),
        );
        let mut t: Task<Json> = Task::new(bot, move |io| {
            Box::pin(async move {
                let work = Work {
                    stock_miss: Some(Misses::new(120000.0)),
                    ..Work::default()
                };
                let mut env =
                    BotEnv::new(io, rules, pack, Cancel::default(), work, PerBot::default());
                env.feed = Box::new(ReplayFeed { sh });
                env.sites = sites_of(opts.get("sites"));
                if name == "journey" {
                    let sites = env
                        .sites
                        .take()
                        .unwrap_or_else(|| crate::work::sites::Sites::new(&[]));
                    return super::journey::journey(&mut env, &sites, &args).await;
                }
                if name == "maintain" {
                    let p = super::upkeep::policy_of(&args);
                    return super::upkeep::maintain(&mut env, &p).await;
                }
                if opts.has("policy") && !opts.get("policy").is_null() {
                    env.policy = Some(super::upkeep::policy_of(opts.get("policy")));
                }
                match super::script::validate(&args) {
                    Ok(sc) => super::script::run_script(&sc, &mut env, None)
                        .await
                        .to_json(),
                    Err(e) => super::env::res_json(
                        false,
                        Some("invalid_args"),
                        crate::skills::runner::j::s(&e),
                    ),
                }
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
                "rust: the work command is still running at the recorded result; misses {misses:?}"
            ));
        };
        let Some(rec) = res.result.as_ref() else {
            return Some(format!("recorded: threw {:?}", res.throw));
        };
        let d = crate::skills::l4::diff(&kept(rec), mine, "r");
        match (d, misses.is_empty()) {
            (None, true) => None,
            (d, _) => Some(format!(
                "{}; rust {mine}; misses {misses:?}",
                d.unwrap_or_else(|| "result equal".into())
            )),
        }
    }
}
