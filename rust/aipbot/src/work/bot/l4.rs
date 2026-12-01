//! The work layer's moves as the L4 replay's actor (rec::follow; docs/proposed/bot-rust/work-bot.md): each recorded `run` of a work move
//! (pillar, bridge, descend, takeMany, depositMany, takeUsable ...) runs as [`super::moves::run_move`] on a fork of the recorded bot, with
//! its frames, clicks and logic packets of its own, compared packet for packet and in its result (as skills::l4 does for the action layer).
//!
//! Inputs from outside the move the recording holds: the temporary-block registry at its start and its changes (`temps`; the move's own
//! changes apply at once in Rust and again, idempotently, when their line comes), the work layer's per-bot rules at its start (`bot`: avoid
//! floor, no vines, max drop, mine box), the caller's cancel (a recorded `cancelled` at its tick), and the process' `TEMP_BLOCK` (the T26
//! harness sets `pumpkin`; `AIPBOT_TEMP_BLOCK` overrides it).

use super::moves::{move_of_fn, run_move, MoveOpts};
use super::Pack;
use crate::bot::{At, Bot};
use crate::nav::env::TempRec;
use crate::nav::l4::{clean_near, BotRules, Replica};
use crate::proto::json::Json;
use crate::rec::corpus::{Cmd, Event, Res};
use crate::rec::follow::{Actor, Use};
use crate::skills::options::{Site, Temp};
use crate::skills::runner::{Cancel, Outcome};
use crate::skills::{Rules, Task};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What the replay knows of one recorded work move before it starts.
#[derive(Clone, Debug, Default)]
pub struct MoveKnown {
    pub body: Option<i64>,
    pub result: Option<Json>,
    pub rules: BotRules,
    pub temps: Replica,
}

/// A prescan of one file: per work move (by command id) what it starts with.
#[derive(Clone, Debug, Default)]
pub struct MovePrescan {
    pub moves: HashMap<u64, MoveKnown>,
    pub format: i64,
}

/// Is this recorded command a work move (a `run` of one of moves.js / bridge.js MOVES)?
pub fn is_move(c: &Cmd) -> bool {
    c.layer == "run" && move_of_fn(&c.name).is_some()
}

pub fn prescan(path: &std::path::Path) -> Result<MovePrescan, String> {
    let rd = crate::rec::corpus::Reader::open(path)?;
    let mut out = MovePrescan::default();
    let mut rules = BotRules::default();
    let mut temps = Replica::default();
    for ev in rd {
        match ev? {
            Event::Hello(h) => out.format = h.format,
            Event::Cmd(c) if is_move(&c) => {
                out.moves.insert(
                    c.id,
                    MoveKnown {
                        body: None,
                        result: None,
                        rules: rules.clone(),
                        temps: temps.clone(),
                    },
                );
            }
            Event::Res(r) => {
                if let Some(k) = out.moves.get_mut(&r.id) {
                    k.result = r.result.clone();
                }
            }
            Event::Other { kind, obj } => match kind.as_str() {
                "bot" => rules.apply(obj.get("n").str().unwrap_or(""), obj.get("v")),
                "temps" => temps.apply(&obj),
                "frame" => {
                    if let Some(c) = obj.get("c").int() {
                        if let Some(k) = out.moves.get_mut(&(c as u64)) {
                            if k.body.is_none() {
                                k.body = obj.get("b").int();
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

/// The registry as the recording shows it, as the action layer's [`Site`] (the avoid-floor rule of bots.js from it).
pub struct ReplayTemps {
    pub reg: Mutex<Replica>,
    pub avoid: bool,
}

impl ReplayTemps {
    fn lock(&self) -> std::sync::MutexGuard<'_, Replica> {
        self.reg.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn apply(&self, e: &Json) {
        self.lock().apply(e);
    }
}

impl Site for ReplayTemps {
    fn temp(&self, dim: &str, cell: [i32; 3]) -> Option<Temp> {
        self.lock().get(dim, cell).map(|r| Temp {
            dim: r.dim,
            cell: r.cell,
            item: r.item.unwrap_or_default(),
            kind: r.kind,
            by: r.by.unwrap_or_default(),
        })
    }
    fn add_temp(&self, t: Temp) {
        self.lock().put(TempRec {
            dim: t.dim,
            cell: t.cell,
            item: Some(t.item),
            kind: t.kind,
            by: Some(t.by),
            at: 0.0,
        });
    }
    fn remove_temp(&self, dim: &str, cell: [i32; 3]) {
        self.lock().del(dim, cell);
    }
    fn avoid_floor(&self, me: &str, dim: &str, cell: [i32; 3]) -> bool {
        self.avoid
            && self.lock().get(dim, cell).is_some_and(|t| {
                t.by.as_deref().is_some_and(|b| !b.is_empty() && b != me) && clean_near(&t.kind)
            })
    }
}

/// The per-bot rules of the action layer for a recorded work bot (`base`: the per-run settings the corpus does not hold, planNodes).
pub fn rules_of(base: &Rules, r: &BotRules, site: Arc<dyn Site>) -> Rules {
    let mut rules = base.clone();
    rules.avoid_floor = r.avoid;
    rules.no_vines = r.no_vines;
    rules.max_drop = r.max_drop;
    rules.mine_box = r.mine_box;
    rules.temps = true;
    rules.site = site;
    rules
}

/// The recorded run's `TEMP_BLOCK` (module doc).
pub fn corpus_pack() -> Pack {
    let v = std::env::var("AIPBOT_TEMP_BLOCK").unwrap_or_else(|_| "pumpkin".into());
    Pack::with_env(Some(&v))
}

pub struct MoveActor {
    base: Rules,
    known: MoveKnown,
    site: Option<Arc<ReplayTemps>>,
    task: Option<Task<Outcome>>,
    pub outcome: Option<Outcome>,
}

impl MoveActor {
    pub fn new(base: Rules, known: MoveKnown) -> MoveActor {
        MoveActor {
            base,
            known,
            site: None,
            task: None,
            outcome: None,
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
}

/// The recorded result without its `$cut` wrapper.
pub fn kept(r: &Json) -> Json {
    if r.has("$cut") {
        r.get("kept").clone()
    } else {
        r.clone()
    }
}

/// The caller's cancel at its recorded tick (a `cancelled` result: the cancel or a reflex's preempt, seen at the tick the JS move threw).
pub fn cancel_at_of(result: Option<&Json>) -> Option<u64> {
    result
        .map(kept)
        .filter(|r| r.get("reason").str() == Some("cancelled"))
        .and_then(|r| r.get("ticks").int())
        .map(|t| t as u64)
}

impl Actor for MoveActor {
    fn start(&mut self, cmd: &Cmd, bot: &mut Bot) {
        let site = Arc::new(ReplayTemps {
            reg: Mutex::new(self.known.temps.clone()),
            avoid: self.known.rules.avoid,
        });
        self.site = Some(site.clone());
        let rules = Arc::new(rules_of(&self.base, &self.known.rules, site));
        let name = move_of_fn(&cmd.name).unwrap_or("").to_string();
        let args = cmd.args.clone();
        let o = MoveOpts {
            cancel: Cancel::default(),
            max_ticks: cmd
                .opts
                .get("maxTicks")
                .int()
                .filter(|v| *v > 0)
                .map(|v| v as u64),
            body: self.known.body,
            cancel_at: cancel_at_of(self.known.result.as_ref()),
        };
        let mut pk = corpus_pack();
        pk.reserve = self.known.rules.reserve.clone();
        let mut t: Task<Outcome> = Task::new(bot, move |io| {
            Box::pin(async move { run_move(io, rules, &pk, &name, &args, o).await })
        });
        if t.resume(bot) {
            self.outcome = t.take();
        } else {
            self.task = Some(t);
        }
    }
    fn input(&mut self, kind: &str, _ev: &Json) -> Use {
        match kind {
            "timer" => Use::Recorded,
            _ => Use::Own,
        }
    }
    fn input_at(&mut self, kind: &str, _ev: &Json, bot: &mut Bot, _at: At) -> Use {
        if kind == "timer" {
            return Use::Recorded;
        }
        self.resume(bot);
        Use::Own
    }
    fn event(&mut self, ev: &Event, _bot: &mut Bot, _at: At) {
        if let Event::Other { kind, obj } = ev {
            if kind == "temps" {
                if let Some(s) = &self.site {
                    s.apply(obj);
                }
            }
        }
    }
    fn tick(&mut self, bot: &mut Bot, _at: At) {
        if let Some(t) = self.task.as_mut() {
            t.physics_tick(bot);
        }
    }
    fn end(&mut self, res: &Res, bot: &mut Bot) -> Option<String> {
        self.resume(bot);
        let Some(mine) = self.outcome.as_ref() else {
            return Some("rust: the move is still running at the recorded result".into());
        };
        match &res.result {
            Some(r) => crate::skills::l4::compare(r, mine),
            None => Some(format!("recorded: threw {:?}", res.throw)),
        }
    }
}
