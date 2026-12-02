//! The station builder's rules in the work env (rust/aipbot/src/work/bot/env.rs: `keep`, `digStructure` per walk, `noCollect`) and the
//! build job's crew ledger (rust/aipbot/src/work/builder/job.rs: the gate and the pick see the ledger's states and bots through the region
//! hooks). Offline bot, no world: the job's gate answers from the units' dependencies (as the JS gate before any bot looked at the world).

use aipbot::bot::{Bot, Kit, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::nav::env::Env;
use aipbot::skills::exec::Task;
use aipbot::skills::runner::Cancel;
use aipbot::skills::Rules;
use aipbot::work::bot::env::{BotEnv, PerBot, Work};
use aipbot::work::bot::Pack;
use aipbot::work::builder::cells::{house, Abs};
use aipbot::work::builder::job::{create_build_job, ledger_opts};
use aipbot::work::builder::plan;
use std::sync::{Arc, Mutex};

fn bot() -> Bot {
    let k = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let mut b = Bot::offline(
        Arc::new(Shared::with_vanilla(k.reg.clone())),
        k,
        1,
        "B1",
        Options::default(),
        0.0,
    );
    b.act.at.wall = 1_000_000.0;
    b
}

/// Runs `f` over a work env of an offline bot (in a task, as the host does).
fn with_env(f: impl FnOnce(&mut BotEnv) -> Vec<String> + Send + 'static) -> Vec<String> {
    let mut bot = bot();
    let out = Arc::new(Mutex::new(Vec::new()));
    let o2 = out.clone();
    let mut t: Task<()> = Task::new(&bot, move |io| {
        Box::pin(async move {
            let mut env = BotEnv::new(
                io,
                Arc::new(Rules::default()),
                Pack::default(),
                Cancel::default(),
                Work::default(),
                PerBot::default(),
            );
            let v = f(&mut env);
            *o2.lock().unwrap() = v;
        })
    });
    for _ in 0..10 {
        if t.run_turns(&mut bot, 8) {
            break;
        }
    }
    let v = out.lock().unwrap().clone();
    v
}

#[test]
fn keep_dig_structure_and_no_collect() {
    let got = with_env(|env| {
        let mut v = Vec::new();
        v.push(format!("{:?} {}", env.keep([0, 0, 0]), env.no_collect()));
        env.keep = Some(Arc::new(|c: [i32; 3]| c == [1, 2, 3]));
        env.no_collect = true;
        v.push(format!(
            "{:?} {:?} {}",
            env.keep([1, 2, 3]),
            env.keep([0, 0, 0]),
            env.no_collect()
        ));
        // a walk with digStructure: no rule while it runs, the rule back afterwards
        env.set_dig_structure(true);
        v.push(format!("{:?}", env.keep([1, 2, 3])));
        env.set_dig_structure(false);
        v.push(format!("{:?}", env.keep([1, 2, 3])));
        // a walk without it leaves the rule alone
        env.set_dig_structure(false);
        v.push(format!("{:?}", env.keep([1, 2, 3])));
        v
    });
    assert_eq!(
        got,
        vec![
            "None false",
            "Some(true) Some(false) true",
            "None",
            "Some(true)",
            "Some(true)"
        ]
    );
}

#[test]
fn build_ledger_claims_through_the_gate_and_the_posts() {
    // a 5 x 4 x 5 house: units planned bottom-up; two bots, two areas
    let cells: Vec<Abs> = house(
        5,
        5,
        4,
        "cobblestone",
        "oak_planks",
        Some("oak_planks"),
        "glass",
        "oak_door",
    );
    let po = plan::Opts {
        zones: 2.0,
        ..plan::Opts::default()
    };
    let clock: aipbot::work::builder::job::Clock = Arc::new(|| 1_000_000.0);
    let sh = create_build_job(
        &cells,
        [100, 64, 100],
        ledger_opts(45000.0, None),
        &po,
        clock,
    )
    .expect("job");
    let n = sh.core.plan.units.len();
    assert!(n > 2, "units {n}");
    let mut b = bot();
    let io_holder = Arc::new(Mutex::new(None));
    let h2 = io_holder.clone();
    let mut t: Task<()> = Task::new(&b, move |io| {
        *h2.lock().unwrap() = Some(io);
        Box::pin(async {})
    });
    t.run_turns(&mut b, 1);
    let io = io_holder.lock().unwrap().clone().expect("io");
    let w1 = sh.worker(io.clone(), Arc::new(Rules::default()));
    let w2 = sh.worker(io, Arc::new(Rules::default()));
    use aipbot::work::bot::worker::Job;
    let (l1, l2) = (w1.ledger(), w2.ledger());
    l1.lock().unwrap().join("A");
    l2.lock().unwrap().join("B");
    let now = 1_000_000.0;
    let c1 = l1.lock().unwrap().claim("A", [100.0, 100.0], now, 1.0);
    let c2 = l2.lock().unwrap().claim("B", [104.0, 104.0], now, 1.0);
    let u1 = c1.expect("A claims").units[0].unit;
    // the first unit has no dependency; B is held to its own area (posts) and the gate's window: whatever it gets is not A's unit
    let u2 = c2.map(|c| c.units[0].unit);
    assert_eq!(u1, 0, "A takes the first unit of its area");
    assert_ne!(u2, Some(u1));
    // the posts were decided through the pick: A keeps an area
    let crew = sh.core.crew.lock().unwrap();
    assert!(crew.posts.of.contains_key("A"));
    // a unit done: the next claim of A moves on
    drop(crew);
    l1.lock()
        .unwrap()
        .done("A", &aipbot::proto::json::Json::Str("b0".into()), u1, now);
    let c3 = l1
        .lock()
        .unwrap()
        .claim("A", [100.0, 100.0], now + 10.0, 1.0);
    if let Some(c3) = c3 {
        assert_ne!(c3.units[0].unit, u1);
    }
}
