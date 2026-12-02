//! Sliced searches between their slices (docs/proposed/bot-rust/nav-experts.md, "Sliced searches"): a task's `Slice` waits get one turn per
//! driver pass (`Task::run_turns` stops at them), a `Turn` wait keeps the burst; the parked searches are `Send`.

use aipbot::bot::{Bot, Kit, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::skills::exec::{Slice, Slices, Task, Turn, Wait};
use std::sync::{Arc, Mutex};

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
fn a_slice_wait_takes_one_turn_per_pass_and_a_turn_wait_runs_on() {
    let kit = kit();
    let mut b = bot(&kit);
    let log = Arc::new(Mutex::new(Vec::new()));
    let l2 = log.clone();
    let mut t: Task<()> = Task::new(&b, move |io| {
        Box::pin(async move {
            for i in 0..3 {
                l2.lock().unwrap().push(format!("slice {i}"));
                Slice::next(&io).await;
            }
            for i in 0..3 {
                l2.lock().unwrap().push(format!("turn {i}"));
                let after = io.sig().turns;
                Turn {
                    io: io.clone(),
                    after,
                }
                .await;
            }
        })
    });
    assert_eq!(
        t.io().slices(),
        Slices::Whole,
        "a driver that does not choose keeps every slice on one reading"
    );
    assert!(!t.resume(&mut b));
    assert_eq!(t.waiting(), Wait::Slice);
    // one pass, one slice
    assert!(!t.run_turns(&mut b, 64));
    assert_eq!(log.lock().unwrap().len(), 2);
    assert!(!t.run_turns(&mut b, 64));
    assert_eq!(log.lock().unwrap().len(), 3);
    // the third slice's wait, then the turns run in one burst
    assert!(t.run_turns(&mut b, 64));
    assert_eq!(
        *log.lock().unwrap(),
        vec!["slice 0", "slice 1", "slice 2", "turn 0", "turn 1", "turn 2"]
    );
}

#[test]
fn parked_searches_are_send() {
    fn send<T: Send + 'static>() {}
    send::<aipcore::nav::Parked>();
    send::<aipcore::walk::ParkedPlan>();
    send::<aipcore::walk::ParkedReach>();
    send::<aipcore::crew::Parked>();
    send::<aipbot::nav::plan::NavRun>();
    send::<aipbot::skills::planner::PlanRun>();
}
