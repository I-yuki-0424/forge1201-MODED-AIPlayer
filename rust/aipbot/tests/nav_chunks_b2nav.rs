//! B2 unit b2nav: the walker at the edge of its loaded chunks (docs/proposed/bot-rust/unit-b2nav.md). A slow server sends its chunks late;
//! a plan that gets nowhere because the chunks toward the goal are missing waits for them (and plans again) instead of ending as
//! `unreachable`, while a way closed inside loaded chunks still ends at once.

use aipbot::bot::{Bot, Kit, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::nav::env::{Env, Step};
use aipbot::nav::go::{chunk_edge_ahead, wait_chunks, ChunkWait, CHUNK_WAIT_MS};
use aipbot::skills::exec::{Io, Task};
use aipbot::skills::runner::Cancel;
use aipbot::skills::Rules;
use std::sync::{Arc, Mutex};

fn bot() -> Bot {
    let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let shared = Arc::new(Shared::with_vanilla(kit.reg.clone()));
    Bot::offline(shared, kit, 0, "T", Options::default(), 0.0)
}

/// A world whose chunks at x >= `edge` arrive after `arrive` sleeps (never: None); the bot stands still.
struct ChunkEnv {
    io: Arc<Io>,
    rules: Arc<Rules>,
    cancel: Cancel,
    here: [i32; 3],
    edge: i32,
    arrive: Option<usize>,
    sleeps: Arc<Mutex<usize>>,
}

impl Env for ChunkEnv {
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
        self.here
    }
    fn now(&self) -> f64 {
        0.0
    }
    fn sleep<'a>(&'a mut self, _ms: f64) -> Step<'a, ()> {
        *self.sleeps.lock().expect("sleeps") += 1;
        Box::pin(async {})
    }
    fn loaded_at(&self, c: [i32; 3]) -> bool {
        let n = *self.sleeps.lock().expect("sleeps");
        c[0] < self.edge || self.arrive.is_some_and(|a| n >= a)
    }
}

/// Runs `wait_chunks` toward `t` from `here` in a world with that edge; (result, sleeps).
fn wait(here: [i32; 3], t: [i32; 2], edge: i32, arrive: Option<usize>) -> (ChunkWait, usize) {
    let mut b = bot();
    let sleeps = Arc::new(Mutex::new(0usize));
    let s2 = sleeps.clone();
    let mut task: Task<ChunkWait> = Task::new(&b, move |io| {
        Box::pin(async move {
            let mut env = ChunkEnv {
                io,
                rules: Arc::new(Rules::default()),
                cancel: Cancel::default(),
                here,
                edge,
                arrive,
                sleeps: s2,
            };
            wait_chunks(&mut env, t, CHUNK_WAIT_MS, None).await
        })
    });
    for _ in 0..1000 {
        if task.run_turns(&mut b, 64) {
            break;
        }
        task.physics_tick(&b);
    }
    let r = task.take().expect("done");
    let n = *sleeps.lock().expect("sleeps");
    (r, n)
}

#[test]
fn b2nav_the_edge_counts_only_on_the_goal_side() {
    // chunks at x >= 320 missing; the bot on the chunk border x 319 (the measured failures stood exactly on such borders)
    let mut loaded = |c: [i32; 3]| c[0] < 320;
    assert!(chunk_edge_ahead(&mut loaded, [319, 64, 0], [2000, 0]));
    assert!(chunk_edge_ahead(&mut loaded, [316, 64, 0], [2000, 40]));
    // the missing chunks behind the bot, or more than CHUNK_EDGE blocks ahead, or the bot at its goal: no edge
    assert!(!chunk_edge_ahead(&mut loaded, [319, 64, 0], [-2000, 0]));
    assert!(!chunk_edge_ahead(&mut loaded, [300, 64, 0], [2000, 0]));
    assert!(!chunk_edge_ahead(&mut loaded, [319, 64, 0], [319, 0]));
}

#[test]
fn b2nav_the_walk_waits_for_chunks_that_arrive_and_goes_on() {
    // the chunks beyond x 320 come after three polls: the walker plans again (Arrived) after 1.5 s instead of `unreachable`
    let (r, n) = wait([319, 64, 0], [2000, 0], 320, Some(3));
    assert_eq!(r, ChunkWait::Arrived(1500.0));
    assert_eq!(n, 3);
}

#[test]
fn b2nav_a_way_closed_inside_loaded_chunks_ends_at_once() {
    // every column ahead loaded: no wait at all, the walker ends as unreachable as quickly as before
    let (r, n) = wait([100, 64, 0], [2000, 0], 320, None);
    assert_eq!((r, n), (ChunkWait::NoEdge, 0));
    // missing chunks only behind the bot: the same
    let (r, n) = wait([316, 64, 0], [-2000, 0], 320, None);
    assert_eq!((r, n), (ChunkWait::NoEdge, 0));
}

#[test]
fn b2nav_chunks_that_never_come_end_the_wait_after_its_budget() {
    let (r, n) = wait([319, 64, 0], [2000, 0], 320, None);
    assert_eq!(r, ChunkWait::GaveUp(CHUNK_WAIT_MS));
    assert_eq!(n, (CHUNK_WAIT_MS / 500.0) as usize);
}
