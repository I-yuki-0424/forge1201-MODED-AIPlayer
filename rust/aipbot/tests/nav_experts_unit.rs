//! Unit tests of the walkers' loops with a scripted environment (counterparts of tests/test_experts_pure.js's runner cases and of
//! test_nav_shelter_pure.js / test_pit_expert_pure.js's pure helpers that need no world; the world-reading parts are L3, nav_l3.rs and
//! experts_l3.rs).

use aipbot::bot::{Bot, Kit, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::experts::features::Obs;
use aipbot::experts::jsx::Draws;
use aipbot::experts::policy::Model;
use aipbot::experts::runner::{run, RunO, RunSpace, PATIENCE};
use aipbot::experts::space::Cand;
use aipbot::nav::env::{Env, ExecO, Step};
use aipbot::proto::json::Json;
use aipbot::skills::exec::{Io, Task};
use aipbot::skills::runner::{j, Cancel, Outcome, Reason};
use aipbot::skills::Rules;
use std::sync::{Arc, Mutex};

fn bot() -> Bot {
    let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let shared = Arc::new(Shared::with_vanilla(kit.reg.clone()));
    Bot::offline(shared, kit, 0, "T", Options::default(), 0.0)
}

/// runner.js's fake world: a position that moves 5 east per successful move, toward (30, 64, 0).
struct FakeEnv {
    io: Arc<Io>,
    rules: Arc<Rules>,
    cancel: Cancel,
    pos: Arc<Mutex<[i32; 3]>>,
    log: Arc<Mutex<Vec<String>>>,
    ok: Box<dyn Fn(usize) -> Option<Reason> + Send>,
}

impl Env for FakeEnv {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    fn cancel(&self) -> &Cancel {
        &self.cancel
    }
    fn here(&self) -> [i32; 3] {
        *self.pos.lock().expect("pos")
    }
    fn now(&self) -> f64 {
        0.0
    }
    fn sleep<'a>(&'a mut self, _ms: f64) -> Step<'a, ()> {
        Box::pin(async {})
    }
    fn exec<'a>(&'a mut self, name: &'a str, _args: Json, _o: ExecO) -> Step<'a, Outcome> {
        let n = {
            let mut l = self.log.lock().expect("log");
            l.push(name.to_string());
            l.len()
        };
        let fail = (self.ok)(n);
        let pos = self.pos.clone();
        Box::pin(async move {
            match fail {
                Some(r) => Outcome {
                    ticks: 1,
                    ..Outcome::failed(r, j::o(vec![]))
                },
                None => {
                    let mut p = pos.lock().expect("pos");
                    p[0] = (p[0] + 5).min(30);
                    Outcome {
                        ok: true,
                        reason: None,
                        detail: j::o(vec![]),
                        ticks: 5,
                        ms: 0.0,
                        phases: vec![],
                        trace: vec![],
                    }
                }
            }
        })
    }
}

struct FakeSpace;
impl RunSpace for FakeSpace {
    fn set_target(&mut self, _t: [i32; 3]) {}
    fn remember(&mut self, _c: [i32; 3]) {}
    fn observe(&mut self, _r: &str, _t: f64, _s: f64) -> Obs {
        Obs::default()
    }
    fn cand(&self, k: usize) -> Option<Cand> {
        let c = |cmd: &str, args: Json| Cand {
            cmd: cmd.into(),
            args,
            item: 0,
            ent: 0,
            feat: vec![],
        };
        match k {
            0 => Some(c(
                "move_to",
                j::o(vec![("x", j::i(1)), ("y", j::i(64)), ("z", j::i(0))]),
            )),
            1 => Some(c("wait", j::o(vec![("ticks", j::i(1))]))),
            _ => None,
        }
    }
}

fn model(max_steps: f64) -> Model {
    // a minimal network document (the runner's tests use a stand-in for the decision): reach 3, max_steps, rel [3], anon
    let layer = |i: usize, o: usize| {
        let w: Vec<Json> = (0..i)
            .map(|_| j::a((0..o).map(|_| j::n(0.0)).collect()))
            .collect();
        j::o(vec![
            ("w", j::a(w)),
            ("b", j::a((0..o).map(|_| j::n(0.0)).collect())),
        ])
    };
    let doc = j::o(vec![
        ("hidden", j::n(2.0)),
        ("ctx_dim", j::n(1.0)),
        ("cand_dim", j::n(1.0)),
        ("reach", j::n(3.0)),
        ("max_steps", j::n(max_steps)),
        ("rel", j::a(vec![j::n(3.0)])),
        ("anon", j::b(true)),
        (
            "params",
            j::o(vec![
                ("c1", layer(1, 2)),
                ("c2", layer(2, 2)),
                ("k1", layer(1, 2)),
                ("k2", layer(2, 2)),
                ("s1", layer(4, 2)),
                ("s2", layer(2, 1)),
                ("v1", layer(2, 2)),
                ("v2", layer(2, 1)),
            ]),
        ),
    ]);
    aipbot::experts::policy::load(&doc).expect("model")
}

/// Runs the runner over a fake env; `max_steps` of the call (0: the model's 60); returns (result, sampled decisions seen).
fn fake_run(
    ok: Box<dyn Fn(usize) -> Option<Reason> + Send>,
    cancelled: bool,
    max_steps: f64,
) -> (Json, usize) {
    let mut b = bot();
    let drawn = Arc::new(Mutex::new(0usize));
    let d2 = drawn.clone();
    let mut t: Task<Json> = Task::new(&b, move |io| {
        Box::pin(async move {
            let cancel = Cancel::default();
            if cancelled {
                cancel.cancel();
            }
            let mut env = FakeEnv {
                io,
                rules: Arc::new(Rules::default()),
                cancel,
                pos: Arc::new(Mutex::new([0, 64, 0])),
                log: Arc::new(Mutex::new(vec![])),
                ok,
            };
            let m = model(60.0);
            let layout = aipbot::experts::features::Layout {
                core: vec![],
                groups: vec![],
                cmds: vec![],
                m: 0,
                t: 0,
                k: 2,
                n_cmd: 0,
                n_cat: 1,
                n_reason: 1,
                grid_layers: 1,
                ctx_dim: 1,
                cand_dim: 1,
            };
            let mut decide = move |_o: &Obs, s: bool| {
                if s {
                    *d2.lock().expect("d") += 1;
                }
                0
            };
            let mut d = Draws(Default::default());
            run(
                &mut env,
                &m,
                &mut FakeSpace,
                [30, 64, 0],
                RunO {
                    names: &[],
                    layout: &layout,
                    max_steps: if max_steps > 0.0 {
                        Some(max_steps)
                    } else {
                        None
                    },
                    max_ms: None,
                    decide: Some(&mut decide),
                },
                &mut d,
            )
            .await
        })
    });
    for _ in 0..1000 {
        if t.run_turns(&mut b, 64) {
            break;
        }
        t.physics_tick(&b);
    }
    let r = t.take().expect("done");
    let n = *drawn.lock().expect("d");
    (r, n)
}

/// "the runner walks until the target is within reach"
#[test]
fn runner_walks_until_within_reach() {
    let (r, _) = fake_run(Box::new(|_| None), false, 0.0);
    assert!(
        r.get("ok").bool() == Some(true)
            && r.get("dist").num().is_some_and(|d| d <= 3.0)
            && r.get("steps").num() == Some(6.0),
        "{r}"
    );
}

/// "a bot that makes no progress is sampled once, then given up as stuck"
#[test]
fn runner_samples_then_gives_up() {
    let (r, drawn) = fake_run(Box::new(|_| Some(Reason::Unreachable)), false, 0.0);
    assert!(
        r.get("ok").bool() == Some(false)
            && r.get("reason").str() == Some("stuck")
            && r.get("sampled").num() == Some(f64::from(PATIENCE))
            && drawn == PATIENCE as usize,
        "{r} drawn {drawn}"
    );
}

/// "cancel, a fatal reason and the step budget end the run with their reason"
#[test]
fn runner_cancel_fatal_budget() {
    let (r, _) = fake_run(Box::new(|_| None), true, 0.0);
    assert_eq!(r.get("reason").str(), Some("cancelled"));
    let (r, _) = fake_run(Box::new(|_| Some(Reason::Died)), false, 0.0);
    assert_eq!(r.get("reason").str(), Some("died"));
    let (r, _) = fake_run(Box::new(|_| None), false, 3.0);
    assert!(
        r.get("ok").bool() == Some(false)
            && r.get("reason").str() == Some("timeout")
            && r.get("steps").num() == Some(3.0),
        "{r}"
    );
}

/// go.js `steps` and `progressDist` on hand-made paths (test_nav_plan_pure.js: a climb of five levels is ONE pillar step; the first walk
/// after a pillar is a step of its own; progress counts the level when the goal has one)
#[test]
fn walker_steps_and_progress() {
    use aipbot::nav::go::{progress_dist, steps};
    use aipbot::nav::plan::{PathNode, M};
    use aipcore::nav::NK;
    let n = |x: i32, y: i32, z: i32, mv: M| PathNode {
        x,
        y,
        z,
        kind: NK::Stand,
        mv,
        placed: matches!(mv, M::Pillar),
        g: 0.0,
        dig: vec![],
        place: None,
    };
    let mut path = vec![n(0, 64, 0, M::Start)];
    for y in 65..=69 {
        path.push(n(0, y, 0, M::Pillar));
    }
    path.push(n(1, 69, 0, M::Walk));
    path.push(n(2, 69, 0, M::Walk));
    let s = steps(&path);
    assert_eq!(s.len(), 3, "{s:?}");
    assert!(s[0].kind == "pillar" && s[0].cells.len() == 5);
    assert!(s[1].kind == "walk" && s[1].after_place && s[1].cells.len() == 1);
    assert!(s[2].kind == "walk" && !s[2].after_place);
    let plain = steps(&[
        n(0, 64, 0, M::Start),
        n(1, 64, 0, M::Walk),
        n(2, 64, 0, M::Walk),
    ]);
    assert_eq!(plain.len(), 1, "a plain walk stays one run");
    assert_eq!(progress_dist([0, 50, 0], [0, 0], Some(64)), 14.0);
    assert_eq!(progress_dist([0, 50, 0], [0, 0], None), 0.0);
}
