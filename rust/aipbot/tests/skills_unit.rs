//! Behaviour of the action layer and the router that the JS unit tests describe (tests/test_skills_pure.js, tests/test_stack_pure.js) and
//! that L3 / L4 do not reach: the argument schema, the tick budgets, the closed reasons, the router's control loop (the same unmet
//! condition at the same place, the caller's deadline and cancel, a missing tool from the goal layer, the equip chain).

use aipbot::bot::{Bot, Kit, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::proto::json::Json;
use aipbot::skills::exec::{Io, Task};
use aipbot::skills::runner::{j, js_round, key_bits, r3, Outcome, Reason, REASONS};
use aipbot::skills::{validate_args, walk_ticks, Rules};
use aipbot::stack::router::{run, Deps, Step, Travel};
use std::sync::{Arc, Mutex};

fn args(s: &str) -> Json {
    Json::parse(s).expect("json")
}

#[test]
fn the_schema_is_closed() {
    let ok = |n: &str, a: &str| validate_args(n, &args(a)).is_ok();
    let why = |n: &str, a: &str| {
        validate_args(n, &args(a))
            .err()
            .map(|f| f.detail.get("why").str().unwrap_or("").to_string())
    };
    assert!(ok("mine", r#"{"x":1,"y":2,"z":3}"#));
    assert!(ok(
        "mine",
        r#"{"x":1,"y":2,"z":3,"collect":false,"blind":true}"#
    ));
    assert_eq!(
        why("mine", r#"{"x":1,"y":2}"#).as_deref(),
        Some("missing z")
    );
    assert_eq!(
        why("mine", r#"{"x":1,"y":2,"z":3,"hand":true}"#).as_deref(),
        Some("unknown argument hand"),
        "work-layer only"
    );
    assert_eq!(
        why("mine", r#"{"x":1.5,"y":2,"z":3}"#).as_deref(),
        Some("x=1.5 is not a valid int")
    );
    assert_eq!(why("dance", "{}").as_deref(), Some("unknown command dance"));
    assert_eq!(why("mine", "[]").as_deref(), Some("args must be an object"));
    assert!(ok("look_at", r#"{"entity":4}"#) && ok("look_at", r#"{"x":1,"y":2,"z":3}"#));
    assert_eq!(
        why("look_at", r#"{"entity":4,"x":1,"y":2,"z":3}"#).as_deref(),
        Some("give exactly one of x+y+z | entity")
    );
    assert_eq!(
        why("look_at", r#"{"x":1,"y":2}"#).as_deref(),
        Some("give exactly one of x+y+z | entity")
    );
    assert_eq!(
        why("craft", r#"{"item":"stick","x":1}"#).as_deref(),
        Some("give all or none of x,y,z")
    );
    assert!(
        ok("place", r#"{"x":1,"y":2,"z":3,"item":"create:wrench"}"#),
        "namespaced ids"
    );
    assert!(!ok("place", r#"{"x":1,"y":2,"z":3,"item":"Stone"}"#));
    assert!(ok(
        "place",
        r#"{"x":1,"y":2,"z":3,"item":"stone","recipe":{"support":"down","face":1,"yRot":90,"pitch":"level"}}"#
    ));
    assert!(!ok(
        "place",
        r#"{"x":1,"y":2,"z":3,"item":"stone","recipe":{"support":"down","face":6,"yRot":90,"pitch":"level"}}"#
    ));
    assert!(ok(
        "set_contents",
        r#"{"x":1,"y":2,"z":3,"contents":[{"slot":0,"item":"stone","count":5}]}"#
    ));
    assert!(
        !ok(
            "set_contents",
            r#"{"x":1,"y":2,"z":3,"contents":[{"slot":0,"item":"stone","count":5},{"slot":0,"item":"dirt","count":1}]}"#
        ),
        "each slot once"
    );
    assert_eq!(
        why("set_contents", r#"{"x":1,"y":2,"z":3,"signal":3}"#).as_deref(),
        Some("give exactly one of contents | signal+item")
    );
    assert!(ok("tunnel", r#"{"dir":"east","dy":-1}"#) && !ok("tunnel", r#"{"dir":"up","dy":0}"#));
    assert!(
        !ok("toss", r#"{"item":"stone","count":0}"#)
            && ok("toss", r#"{"item":"stone","count":2304}"#)
    );
}

#[test]
fn reasons_keys_and_rounding() {
    assert_eq!(REASONS.len(), 18);
    for (r, name, _) in REASONS {
        assert_eq!(Reason::parse(name), Some(r));
        assert_eq!(r.as_str(), name);
    }
    assert_eq!(
        Reason::parse("bogus"),
        None,
        "a reason outside the closed list cannot be made"
    );
    let f = aipbot::act::inputs::Frame {
        forward: true,
        sneak: true,
        attack: true,
        swap: true,
        ..Default::default()
    };
    assert_eq!(key_bits(&f), "F.....NA.X");
    // Math.round: halves up, and the signed zero of (-0.5, 0)
    assert_eq!(js_round(-2.5), -2.0);
    assert!(js_round(-0.3).is_sign_negative() && js_round(-0.3) == 0.0);
    assert!(r3(-0.0001).is_sign_negative());
    assert!(!r3(0.0001).is_sign_negative());
}

fn kit() -> Arc<Kit> {
    Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"))
}
fn bot(kit: &Arc<Kit>) -> Bot {
    Bot::offline(
        Arc::new(Shared::with_vanilla(kit.reg.clone())),
        kit.clone(),
        1,
        "T",
        Options::default(),
        0.0,
    )
}

#[test]
fn walk_budget_grows_with_the_distance() {
    let kit = kit();
    let mut b = bot(&kit);
    b.act.body.entity.pos = [0.5, 1.0, 0.5];
    assert_eq!(
        walk_ticks(1200.0, &args(r#"{"x":3,"y":1,"z":0}"#), &b),
        1200
    );
    assert_eq!(
        walk_ticks(1200.0, &args(r#"{"x":105,"y":1,"z":0}"#), &b),
        1200 + 14 * 100
    );
    assert_eq!(
        walk_ticks(1200.0, &args(r#"{"x":400,"y":1,"z":0}"#), &b),
        6000
    );
    assert_eq!(
        walk_ticks(1200.0, &args(r#"{"entity":3}"#), &b),
        1200,
        "no cell: the base"
    );
}

/// A scripted environment for the router: the instruction's answers in order, the steps it is asked for.
struct Fake {
    io: Arc<Io>,
    rules: Arc<Rules>,
    answers: Arc<Mutex<Vec<Outcome>>>,
    calls: Arc<Mutex<Vec<String>>>,
    unmet: Option<Vec<Json>>,
    deadline: Option<f64>,
    cancelled: bool,
    obtain: Option<Outcome>,
}

impl Deps for Fake {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    fn here(&self) -> [i32; 3] {
        [0, 1, 0]
    }
    fn exec<'a>(&'a mut self, name: &'a str, a: Json, atomic: bool) -> Step<'a, Outcome> {
        let (answers, calls) = (self.answers.clone(), self.calls.clone());
        Box::pin(async move {
            if let Ok(mut c) = calls.lock() {
                c.push(format!("{name} {a} {}", if atomic { "atomic" } else { "" }));
            }
            let mut q = answers.lock().unwrap_or_else(|e| e.into_inner());
            if q.is_empty() || name == "equip" {
                Outcome {
                    ok: true,
                    reason: None,
                    detail: j::o(vec![]),
                    ticks: 1,
                    ms: 0.0,
                    phases: vec![],
                    trace: vec![],
                }
            } else {
                q.remove(0)
            }
        })
    }
    fn travel<'a>(&'a mut self, t: Travel) -> Step<'a, Outcome> {
        let calls = self.calls.clone();
        Box::pin(async move {
            if let Ok(mut c) = calls.lock() {
                c.push(format!("travel {},{}", t.x, t.z));
            }
            Outcome::failed(Reason::Unreachable, j::o(vec![]))
        })
    }
    fn obtain<'a>(&'a mut self, item: &'a str, count: i64) -> Option<Step<'a, Outcome>> {
        let r = self.obtain.clone()?;
        let calls = self.calls.clone();
        Some(Box::pin(async move {
            if let Ok(mut c) = calls.lock() {
                c.push(format!("obtain {item} {count}"));
            }
            r
        }))
    }
    fn cancelled(&self) -> bool {
        self.cancelled
    }
    fn deadline(&self) -> Option<f64> {
        self.deadline
    }
    fn unmet(&mut self, _name: &str, _args: &Json) -> Option<Vec<Json>> {
        self.unmet.clone()
    }
}

fn unmet_answer(u: &str) -> Outcome {
    Outcome::failed(
        Reason::PreconditionFailed,
        j::o(vec![("unmet", Json::parse(u).expect("json"))]),
    )
}

fn route(
    answers: Vec<Outcome>,
    setup: impl FnOnce(&mut Fake) + Send + 'static,
) -> (Outcome, Vec<String>) {
    let kit = kit();
    let mut b = bot(&kit);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let c2 = calls.clone();
    let answers = Arc::new(Mutex::new(answers));
    let mut t = Task::new(&b, move |io| {
        Box::pin(async move {
            let mut f = Fake {
                io,
                rules: Arc::new(Rules::default()),
                answers,
                calls: c2,
                unmet: Some(Vec::new()),
                deadline: None,
                cancelled: false,
                obtain: None,
            };
            setup(&mut f);
            run(&mut f, "mine", &args(r#"{"x":1,"y":1,"z":0}"#)).await
        })
    });
    assert!(
        t.run_turns(&mut b, 64),
        "the router finishes without the clock (every step answers at once)"
    );
    let calls = calls.lock().map(|c| c.clone()).unwrap_or_default();
    (t.take().expect("result"), calls)
}

fn chain(r: &Outcome) -> Vec<String> {
    r.detail
        .get("router")
        .items()
        .iter()
        .map(|s| s.get("do").str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn router_equips_then_runs_the_instruction_again() {
    let (r, calls) = route(
        vec![unmet_answer(
            r#"[{"need":"tool_held","item":"stone_pickaxe"}]"#,
        )],
        |_| {},
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(chain(&r), ["equip"]);
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert!(
        calls[1].starts_with("equip {\"item\":\"stone_pickaxe\"} atomic"),
        "{calls:?}"
    );
    assert!(
        calls.iter().all(|c| c.ends_with("atomic")),
        "every instruction is atomic: {calls:?}"
    );
}

#[test]
fn router_gives_up_on_the_same_unmet_condition_at_the_same_place() {
    let tool = || unmet_answer(r#"[{"need":"tool_held","item":"stone_pickaxe"}]"#);
    let (r, calls) = route(vec![tool(), tool(), tool(), tool()], |_| {});
    assert_eq!(r.reason, Some(Reason::Stuck), "{r:?}");
    assert_eq!(
        r.detail.get("why").str(),
        Some("the same unmet precondition at the same place after two attempts to fix it")
    );
    assert_eq!(
        chain(&r),
        ["equip", "equip"],
        "two attempts to fix it, then the answer: {calls:?}"
    );
}

#[test]
fn router_has_no_rule_for_an_unknown_need() {
    let (r, _) = route(vec![unmet_answer(r#"[{"need":"moon_phase"}]"#)], |_| {});
    assert_eq!(r.reason, Some(Reason::InvalidArgs));
    assert_eq!(r.detail.get("why").str(), Some("no rule for moon_phase"));
}

#[test]
fn router_obtains_first_and_a_missing_tool_ends_it() {
    let (r, calls) = route(
        vec![unmet_answer(
            r#"[{"need":"item_in_pack","item":"torch","count":3},{"need":"item_held","item":"torch"}]"#,
        )],
        |f| {
            f.obtain = Some(Outcome {
                ok: true,
                reason: None,
                detail: j::o(vec![("steps", j::a(vec![j::s("craft torch: ok")]))]),
                ticks: 0,
                ms: 0.0,
                phases: vec![],
                trace: vec![],
            });
        },
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(
        chain(&r),
        ["obtain", "equip"],
        "the item first, then the hand: {calls:?}"
    );
    assert_eq!(
        r.detail.get("router").at(0).get("steps").at(0).str(),
        Some("craft torch: ok")
    );
    let (r2, _) = route(
        vec![unmet_answer(
            r#"[{"need":"item_in_pack","item":"iron_ingot"}]"#,
        )],
        |f| {
            f.obtain = Some(Outcome::failed(Reason::MissingTool, j::o(vec![])));
        },
    );
    assert_eq!(
        r2.reason,
        Some(Reason::MissingTool),
        "a need for the job's tool supply, not a reason to look again"
    );
    let iron = || unmet_answer(r#"[{"need":"item_in_pack","item":"iron_ingot"}]"#);
    let (r3, _) = route(vec![iron(), iron(), iron()], |_| {});
    assert_eq!(
        r3.reason,
        Some(Reason::MissingItem),
        "no goal layer here: {r3:?}"
    );
}

#[test]
fn router_cancel_and_deadline() {
    let (r, calls) = route(vec![], |f| f.cancelled = true);
    assert_eq!(r.reason, Some(Reason::Cancelled));
    assert!(calls.is_empty());
    let tool = || unmet_answer(r#"[{"need":"tool_held","item":"stone_pickaxe"}]"#);
    let (r2, calls2) = route(vec![tool(), tool()], |f| f.deadline = Some(-1.0));
    assert_eq!(r2.reason, Some(Reason::Timeout), "{r2:?} {calls2:?}");
    assert_eq!(calls2.len(), 1, "no step after the deadline: {calls2:?}");
}

#[test]
fn router_far_targets_travel_once_then_unreachable() {
    let far = || unmet_answer(r#"[{"need":"chunk_loaded","cell":{"x":1,"y":1,"z":0}}]"#);
    let (r, calls) = route(vec![far(), far()], |_| {});
    assert_eq!(r.reason, Some(Reason::Unreachable), "{r:?}");
    assert!(calls.iter().any(|c| c.starts_with("travel")), "{calls:?}");
    assert_eq!(chain(&r), ["travel"]);
}
