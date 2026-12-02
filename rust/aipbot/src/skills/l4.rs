//! The action layer as the L4 replay's actor (rec::follow, docs/proposed/bot-rust/bot.md section 5; skills.md): each recorded top-level
//! `execute` is run by [`crate::skills::execute`] on the fork of the recorded bot, with frames, looks, clicks and logic packets of its own.
//!
//! When the command runs is the JS event loop's business, and the recording shows it: the task is resumed at the command's start (its first
//! synchronous part, as JS runs it inside `execute`) and at every recorded event of the command (FORMAT 4 `c`: a frame, a look, a call, a
//! packet it wrote), i.e. when the JS command continued; each physicsTick of the fork is given to the task (`Task::physics_tick`), so a
//! command that waits for a tick still waits for one. The recording gives no frames, no looks, no clicks to the fork: what the command does
//! there is its own, computed from the fork's state, and compared packet for packet and in its result.
//!
//! Inputs from outside the command that the recording holds: the caller's cancel (a `cancelled` result: the token is set when the recorded
//! command releases its body, i.e. at the tick where JS threw), and the per-bot settings of the work layer the corpus does not record (the
//! caller's [`Rules`]).

use crate::bot::{At, Bot};
use crate::proto::json::Json;
use crate::rec::corpus::{Cmd, Res};
use crate::rec::follow::{Actor, Use};
use crate::skills::runner::{Cancel, Outcome, Reason};
use crate::skills::{start, ExecOpts, Rules, Task};
use std::sync::Arc;

/// What the replay knows about one recorded command before it starts (a pre-scan of the file).
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// the skills body's number (the first frame of the command)
    pub body: Option<i64>,
    /// the recorded result
    pub result: Option<Json>,
    /// the file records the slice boundaries of the walk planner (`timer` kind `turn` of an action-layer command): each slice of a walk plan
    /// runs at its marker ([`Slices::Marked`](crate::skills::exec::Slices::Marked)); otherwise every slice on one reading
    pub marks: bool,
}

pub struct SkillActor {
    rules: Arc<Rules>,
    known: Known,
    task: Option<Task<Outcome>>,
    cancel: Cancel,
    debug: bool,
    /// the Rust result
    pub outcome: Option<Outcome>,
}

impl SkillActor {
    pub fn new(rules: Arc<Rules>, known: Known) -> SkillActor {
        SkillActor {
            rules,
            known,
            task: None,
            cancel: Cancel::default(),
            debug: false,
            outcome: None,
        }
    }

    /// A recorded event of the command: the JS command ran up to here, so every event-loop turn it waited for has come (all of a
    /// sliced search's turns run before the event that follows them); a tick wait still needs its tick.
    fn resume(&mut self, bot: &mut Bot) {
        if let Some(t) = self.task.as_mut() {
            if t.run_turns(bot, 64) {
                self.outcome = t.take();
                self.task = None;
            }
        }
    }
}

/// A recorded value with the corpus' number tags (`{"$f": "-0"}` ...) read as numbers.
fn norm(j: &Json) -> Json {
    if let Some(f) = j.float() {
        return Json::Num(f);
    }
    match j {
        Json::Arr(a) => Json::Arr(a.iter().map(norm).collect()),
        Json::Obj(kv) => Json::Obj(kv.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        other => other.clone(),
    }
}

/// The first difference of two values (numbers bit for bit, -0 is not 0; object keys in any order, absent == null), or None.
pub fn diff(rec: &Json, mine: &Json, path: &str) -> Option<String> {
    let (a, b) = (norm(rec), norm(mine));
    diff_n(&a, &b, path)
}

fn diff_n(a: &Json, b: &Json, path: &str) -> Option<String> {
    match (a, b) {
        (Json::Num(x), Json::Num(y)) => {
            if x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()) {
                None
            } else {
                Some(format!("{path}: {x:?} != {y:?}"))
            }
        }
        (Json::Arr(x), Json::Arr(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path}: length {} != {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (p, q))| diff_n(p, q, &format!("{path}[{i}]")))
        }
        (Json::Obj(x), Json::Obj(y)) => {
            for (k, v) in x {
                if let Some(d) = diff_n(v, b.get(k), &format!("{path}.{k}")) {
                    return Some(d);
                }
            }
            for (k, v) in y {
                if !v.absent() && a.get(k).absent() {
                    return Some(format!(
                        "{path}.{k}: missing in the recording, rust has {v}"
                    ));
                }
            }
            None
        }
        _ if a.absent() && b.absent() => None,
        _ => {
            if a == b {
                None
            } else {
                Some(format!("{path}: {a} != {b}"))
            }
        }
    }
}

/// The result fields L4 compares: ok, reason, ticks, then the detail and the phases (reported, the first difference).
pub fn compare(rec: &Json, mine: &Outcome) -> Option<String> {
    let r = if rec.has("$cut") {
        rec.get("kept")
    } else {
        rec
    };
    let rok = r.get("ok").bool();
    let rreason = r.get("reason").str();
    let rticks = r.get("ticks").int();
    let mreason = mine.reason.map(Reason::as_str);
    if rok != Some(mine.ok) || rreason != mreason || rticks != Some(mine.ticks as i64) {
        return Some(format!(
            "result: recorded ok {rok:?} reason {rreason:?} ticks {rticks:?} | rust ok {} reason {mreason:?} ticks {}; rust detail {}",
            mine.ok, mine.ticks, mine.detail
        ));
    }
    if !rec.has("$cut") {
        if let Some(d) = diff(r.get("detail"), &mine.detail, "detail") {
            return Some(format!("detail differs: {d} (rust {})", mine.detail));
        }
        if let Some(d) = diff(r.get("phases"), &Json::Arr(mine.phases.clone()), "phases") {
            return Some(format!("phases differ: {d}"));
        }
        if let Some(d) = diff(r.get("trace"), &Json::Arr(mine.trace.clone()), "trace") {
            return Some(format!("trace differs: {d}"));
        }
    }
    None
}

impl Actor for SkillActor {
    fn start(&mut self, cmd: &Cmd, bot: &mut Bot) {
        let atomic = cmd.opts.get("atomic").bool().unwrap_or(false);
        let max_ticks = cmd
            .opts
            .get("maxTicks")
            .int()
            .filter(|&v| v > 0)
            .map(|v| v as u64);
        let rec = self.known.result.as_ref().map(|r| {
            if r.has("$cut") {
                r.get("kept").clone()
            } else {
                r.clone()
            }
        });
        let cancel_at = rec
            .as_ref()
            .filter(|r| r.get("reason").str() == Some("cancelled"))
            .and_then(|r| r.get("ticks").int())
            .map(|t| t as u64);
        let opts = ExecOpts {
            atomic,
            max_ticks,
            cancel: self.cancel.clone(),
            body: self.known.body.unwrap_or(crate::skills::SKILL_BODY),
            cancel_at,
        };
        self.debug = std::env::var("AIPBOT_L4_DEBUG")
            .ok()
            .filter(|v| v == &format!("{}", cmd.id))
            .is_some();
        let mut t = start(bot, self.rules.clone(), &cmd.name, &cmd.args, opts);
        if self.known.marks {
            t.io().set_slices(crate::skills::exec::Slices::Marked);
        }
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

    fn input_at(&mut self, kind: &str, ev: &Json, bot: &mut Bot, _at: At) -> Use {
        if kind == "timer" {
            // a slice boundary of the command's walk plan: its next slice runs here, on the world the packets before it left
            if self.known.marks && ev.get("kind").str() == Some("turn") {
                if let Some(t) = self.task.as_mut() {
                    if t.run_slice(bot, 64) {
                        self.outcome = t.take();
                        self.task = None;
                    }
                }
            }
            return Use::Recorded;
        }
        if self.debug {
            eprintln!(
                "L4 debug: resume at {kind} {}",
                ev.to_string().chars().take(200).collect::<String>()
            );
        }
        self.resume(bot);
        Use::Own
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
        self.resume(bot);
        if self.debug {
            if let Some(o) = &self.outcome {
                eprintln!("L4 debug: rust {}", o.to_json());
            }
            eprintln!(
                "L4 debug: recorded {}",
                res.result.as_ref().map_or(String::new(), |r| r.to_string())
            );
        }
        let Some(mine) = self.outcome.as_ref() else {
            return Some("rust: the command is still running at the recorded result".into());
        };
        match &res.result {
            Some(r) => compare(r, mine),
            None => Some(format!("recorded: threw {:?}", res.throw)),
        }
    }
}
