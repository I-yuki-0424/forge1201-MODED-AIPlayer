//! The worker loop (src/work/bot/worker.js, rust/aipbot/src/work/bot/worker.rs) over a scripted ledger and job, as the JS tests drive
//! runWorker (test_work_dimension_guard_pure.js, test_stack_yield_pure.js, test_work_flow_pure.js): units done, the end pass, the wrong
//! dimension, a missing tool without a script, a bad streak, a cancel. The bot is offline (no world): the loop's own decisions are tested.

use aipbot::bot::{Bot, Kit, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::nav::env::Step;
use aipbot::proto::json::Json;
use aipbot::skills::exec::Task;
use aipbot::skills::runner::{j, Cancel};
use aipbot::skills::Rules;
use aipbot::work::bot::env::{BotEnv, PerBot, Work};
use aipbot::work::bot::worker::{
    run_worker, Check, Claim, Ended, FailInfo, Job, Ledger, Opts, Unit,
};
use aipbot::work::bot::Pack;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct L {
    pending: Vec<i64>,
    leased: Vec<i64>,
    log: Vec<String>,
}
impl Ledger for L {
    fn join(&mut self, id: &str) {
        self.log.push(format!("join {id}"));
    }
    fn leave(&mut self, id: &str, _now: f64) {
        self.log.push(format!("leave {id}"));
    }
    fn heartbeat(&mut self, _id: &str, _now: f64) {}
    fn lease_ms(&self) -> f64 {
        30000.0
    }
    fn claim(&mut self, _id: &str, _pos: [f64; 2], _now: f64, _batch: f64) -> Option<Claim> {
        if self.pending.is_empty() {
            return None;
        }
        let u = self.pending.remove(0);
        self.leased.push(u);
        Some(Claim {
            region: j::s("r0"),
            meta: Json::Null,
            role: Json::Null,
            units: vec![Unit {
                unit: u,
                data: Json::Null,
            }],
        })
    }
    fn finished(&self) -> bool {
        self.pending.is_empty() && self.leased.is_empty()
    }
    fn leased(&self) -> usize {
        self.leased.len()
    }
    fn release(&mut self, _id: &str, _r: &Json, unit: i64, _now: f64, _h: f64) {
        self.leased.retain(|u| *u != unit);
        self.pending.push(unit);
    }
    fn done(&mut self, _id: &str, _r: &Json, unit: i64, _now: f64) {
        self.leased.retain(|u| *u != unit);
        self.log.push(format!("done {unit}"));
    }
    fn fail(
        &mut self,
        _id: &str,
        _r: &Json,
        unit: i64,
        reason: &str,
        _now: f64,
        _d: &Json,
    ) -> FailInfo {
        self.leased.retain(|u| *u != unit);
        self.pending.push(unit);
        self.log.push(format!("fail {unit} {reason}"));
        FailInfo::default()
    }
}

struct J {
    l: Arc<Mutex<L>>,
    answers: Arc<Mutex<Vec<Json>>>,
    cleanups: Arc<Mutex<u32>>,
}
impl Job for J {
    fn ledger(&self) -> Arc<Mutex<dyn Ledger>> {
        self.l.clone()
    }
    fn run_unit<'a>(
        &'a mut self,
        _region: &'a Json,
        _u: &'a Unit,
        _env: &'a mut BotEnv,
    ) -> Step<'a, Json> {
        let a = self.answers.clone();
        Box::pin(async move {
            let mut q = a.lock().unwrap_or_else(|e| e.into_inner());
            if q.is_empty() {
                j::o(vec![("ok", j::b(true))])
            } else {
                q.remove(0)
            }
        })
    }
    fn cleanup<'a>(&'a mut self, _env: &'a mut BotEnv) -> Option<Step<'a, ()>> {
        let c = self.cleanups.clone();
        Some(Box::pin(async move {
            *c.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        }))
    }
    fn check_layer<'a>(
        &'a mut self,
        _env: &'a mut BotEnv,
        _ck: &'a Check,
        _now: f64,
    ) -> Step<'a, Json> {
        Box::pin(async { j::o(vec![]) })
    }
}

fn kit() -> Arc<Kit> {
    Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"))
}

/// Runs the worker over `units` with the job's `answers`; `dim`: the bot's dimension and the job's.
fn run(
    units: Vec<i64>,
    answers: Vec<Json>,
    dims: Option<(&str, &str)>,
    cancel_at: Option<u32>,
) -> (Ended, Vec<String>, u32) {
    let k = kit();
    let mut bot = Bot::offline(
        Arc::new(Shared::with_vanilla(k.reg.clone())),
        k.clone(),
        1,
        "W",
        Options::default(),
        0.0,
    );
    if let Some((have, _)) = dims {
        bot.session.state.game.dimension = Some(format!("minecraft:{have}"));
    }
    bot.act.at.wall = 1_000_000.0;
    let l = Arc::new(Mutex::new(L {
        pending: units,
        ..L::default()
    }));
    let cleanups = Arc::new(Mutex::new(0u32));
    let mut job = J {
        l: l.clone(),
        answers: Arc::new(Mutex::new(answers)),
        cleanups: cleanups.clone(),
    };
    let cancel = Cancel::default();
    let c2 = cancel.clone();
    let job_dim = dims.map(|d| d.1.to_string());
    let mut t: Task<Ended> = Task::new(&bot, move |io| {
        Box::pin(async move {
            let work = Work {
                settings: aipbot::work::bot::env::Settings {
                    nav: false,
                    ..Default::default()
                },
                ..Work::default()
            };
            let mut env = BotEnv::new(
                io,
                Arc::new(Rules::default()),
                Pack::default(),
                c2,
                work,
                PerBot::default(),
            );
            env.job_dim = job_dim;
            let mut o = Opts {
                poll_ms: 10.0,
                backoff: |_| 1.0,
                ..Opts::default()
            };
            let w = AtomicBool::new(false);
            run_worker(&mut job, "W", &mut env, &mut o, &w).await
        })
    });
    let mut out = None;
    for i in 0..20000u32 {
        if cancel_at == Some(i) {
            cancel.cancel();
        }
        bot.act.at.wall += 50.0;
        t.physics_tick(&bot);
        if t.run_turns(&mut bot, 64) {
            out = t.take();
            break;
        }
    }
    let log = l.lock().map(|g| g.log.clone()).unwrap_or_default();
    let n = *cleanups.lock().unwrap_or_else(|e| e.into_inner());
    (out.expect("the worker ended"), log, n)
}

#[test]
fn every_unit_done_then_the_end_pass() {
    let (e, log, cleanups) = run(vec![1, 2, 3], vec![], None, None);
    assert_eq!(
        (e.ended.as_str(), e.units, e.failed),
        ("finished", 3, 0),
        "{log:?}"
    );
    assert_eq!(log, ["join W", "done 1", "done 2", "done 3"]);
    assert_eq!(
        cleanups, 1,
        "the job's end ran once (no fresh movement blocks, no death)"
    );
}

#[test]
fn a_failed_unit_is_tried_again_after_the_fix() {
    let fail = j::o(vec![("ok", j::b(false)), ("reason", j::s("stuck"))]);
    let (e, log, _) = run(vec![1], vec![fail], None, None);
    assert_eq!(
        (e.ended.as_str(), e.units, e.failed),
        ("finished", 1, 1),
        "{log:?}"
    );
    assert_eq!(log, ["join W", "fail 1 stuck", "done 1"]);
}

#[test]
fn the_wrong_dimension_ends_the_worker_without_a_claim() {
    let (e, log, _) = run(vec![1, 2], vec![], Some(("overworld", "nether")), None);
    assert_eq!(e.ended, "wrong_dimension");
    assert_eq!(
        log,
        ["join W", "leave W"],
        "nothing claimed, walked or failed"
    );
}

#[test]
fn a_missing_tool_without_a_script_waits_for_the_operator() {
    let miss = j::o(vec![("ok", j::b(false)), ("reason", j::s("missing_tool"))]);
    let (e, log, _) = run(vec![1, 2], vec![miss], None, None);
    assert_eq!(
        (e.ended.as_str(), e.last.as_deref()),
        ("unhealthy", Some("missing_tool"))
    );
    assert_eq!(log, ["join W", "fail 1 missing_tool", "leave W"]);
}

#[test]
fn twelve_failures_in_a_row_rest_the_bot() {
    let fail = j::o(vec![("ok", j::b(false)), ("reason", j::s("timeout"))]);
    let (e, log, _) = run(vec![1], vec![fail; 20], None, None);
    assert_eq!(
        (e.ended.as_str(), e.failed, e.last.as_deref()),
        ("unhealthy", 12, Some("timeout"))
    );
    assert_eq!(log.iter().filter(|l| l.starts_with("fail")).count(), 12);
}

#[test]
fn a_cancel_ends_the_worker_with_the_job_cleaned_up() {
    // every unit is partial: handed back, so the job never finishes; the operator's cancel ends it
    let partial = j::o(vec![
        ("ok", j::b(true)),
        ("partial", j::b(true)),
        ("holdMs", j::n(1.0)),
    ]);
    let (e, log, cleanups) = run(vec![1], vec![partial; 400], None, Some(60));
    assert_eq!(e.ended, "cancelled", "{log:?}");
    assert_eq!(log.last().map(String::as_str), Some("leave W"));
    assert_eq!(cleanups, 1);
}
