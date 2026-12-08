//! The live scheduler: a few worker threads, each driving a share of the host's bots (docs/proposed/bot-rust/bot.md section 2).
//!
//! Per bot, net keeps one reader thread (blocking reads: std has no poll/epoll without unsafe; it answers keep-alive, ping and chunk
//! batches itself, proto-net.md). Everything else of a bot runs on its worker, one pass every [`PASS_MS`] at most: drain what net delivered
//! (in order, through the Session to the parts), fire the timers due (the delayed position_look, mineflayer's dig timers), run the physics
//! tick when the bot's clock has a tick due (mineflayer's loop at the server's rate: an accumulator of game time, at most one tick per pass,
//! `maxCatchupTicks: 1`), call the bot's [`Brain`] between the tick's step and its position update (where mineflayer emits `physicsTick`
//! and its synchronous listeners run: the logic of stage 3 plugs in here),
//! and flush what all of that wrote, in order, to the bot's connection. The worker sleeps until its next due tick or timer, at most
//! `PASS_MS`, so a packet waits at most that long before the bot handles it.
//!
//! The same `Bot` methods are driven by the corpus replay with recorded time; the scheduler only decides when to call them.

use crate::bot::{At, Bot};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The longest a worker sleeps between passes (ms): the latency of a packet before its bot handles it.
pub const PASS_MS: f64 = 10.0;

/// What runs after each physics tick of a bot (the logic above the body). `done` true removes the bot from the host (closed).
pub trait Brain: Send {
    fn tick(&mut self, bot: &mut Bot, at: At, ticked: bool) -> bool;
    /// After the pass's position update, before the flush (where the JS runner resumes a command: in a microtask after mineflayer's
    /// tick callback, and after a batch of packets); `ticked` as in [`Brain::tick`]. Default: nothing.
    fn after(&mut self, _bot: &mut Bot, _at: At, _ticked: bool) {}
}

/// The host's clocks: `real` is monotonic ms since the host started, `wall` epoch ms. A virtual clock (the simulated run,
/// docs/proposed/bot-rust/sim.md) reads `real` from a cell its driver advances instead of the system clock.
#[derive(Clone, Copy, Debug)]
pub struct Clocks {
    start: Instant,
    wall0: f64,
    virt: Option<&'static AtomicU64>,
}

impl Clocks {
    pub fn new() -> Clocks {
        Clocks {
            start: Instant::now(),
            wall0: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64() * 1000.0),
            virt: None,
        }
    }
    /// Clocks whose `real` is the ms (f64 bits) in `cell`, set by a driver (host::sim); `wall` = the epoch at creation + `real`.
    pub fn virtual_in(cell: &'static AtomicU64) -> Clocks {
        Clocks {
            virt: Some(cell),
            ..Clocks::new()
        }
    }
    /// The same clocks with `wall` counted from `ms` (the simulated host's fixed epoch, SIM_EPOCH_MS: dates and the env's random seed
    /// are then the same in every run; unit SIMDET).
    pub fn with_epoch(self, ms: f64) -> Clocks {
        Clocks { wall0: ms, ..self }
    }
    pub fn real(&self) -> f64 {
        match self.virt {
            Some(c) => f64::from_bits(c.load(Ordering::SeqCst)),
            None => self.start.elapsed().as_secs_f64() * 1000.0,
        }
    }
    /// `At::wall` without a bot (the build job's clock: the same as its bots' `Date.now()`).
    pub fn wall(&self) -> f64 {
        self.wall0 + self.real()
    }
    pub fn at(&self, bot: &Bot) -> At {
        let real = self.real();
        At {
            real,
            wall: self.wall0 + real,
            now: bot.now(real),
        }
    }
}

/// The host's clocks for code that holds no [`Clocks`] (the world store's handover window, the service's dates, the temp ledger, the
/// Syncmatica fetch timeout, the RL env's event stamps): `aipbot sim serve` installs its virtual clocks ([`install`]), so every such
/// time is game time there (docs/proposed/sim-real/unit-clock.md); a live host installs nothing and reads the system clock, as before.
static HOST_CLOCKS: std::sync::RwLock<Option<Clocks>> = std::sync::RwLock::new(None);
static PROCESS_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// `aipbot sim serve`: [`now_real`] and [`now_wall`] read `c` from now on (process-wide: one simulated host per process).
pub fn install(c: Clocks) {
    if let Ok(mut g) = HOST_CLOCKS.write() {
        *g = Some(c);
    }
}

/// The installed clocks, if any.
pub fn installed() -> Option<Clocks> {
    HOST_CLOCKS.read().ok().and_then(|g| *g)
}

/// Monotonic ms: the installed clocks' `real` (game ms in a simulated run), else the wall ms since the process first asked.
pub fn now_real() -> f64 {
    match installed() {
        Some(c) => c.real(),
        None => {
            PROCESS_START
                .get_or_init(Instant::now)
                .elapsed()
                .as_secs_f64()
                * 1000.0
        }
    }
}

/// Epoch ms (`Date.now()`): the installed clocks' `wall` (the fixed epoch + game ms in a simulated run), else the system clock.
pub fn now_wall() -> f64 {
    match installed() {
        Some(c) => c.wall(),
        None => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0),
    }
}

impl Default for Clocks {
    fn default() -> Self {
        Clocks::new()
    }
}

/// One bot on a worker: the bot, its brain, its physics accumulator (game ms not yet ticked) and the game time of its last pass.
struct Slot {
    bot: Bot,
    brain: Box<dyn Brain>,
    acc: f64,
    last_now: Option<f64>,
}

/// Counters of the host (all workers).
#[derive(Default)]
pub struct Metrics {
    pub passes: AtomicU64,
    pub ticks: AtomicU64,
    pub items: AtomicU64,
    pub bots: AtomicU64,
    /// passes that started more than one tick period late (the worker could not keep up)
    pub late: AtomicU64,
}

/// A bot and its brain, handed to a worker.
pub type Handoff = (Bot, Box<dyn Brain>);

/// A worker: where bots are handed to it, and its thread (which returns the bots still running when stopped); no thread when an
/// outside driver takes the bots ([`Host::external`]).
type Worker = (Sender<Handoff>, Option<thread::JoinHandle<Vec<Bot>>>);

pub struct Host {
    pub clocks: Clocks,
    workers: Vec<Worker>,
    next: usize,
    stop: Arc<AtomicBool>,
    pub metrics: Arc<Metrics>,
}

impl Host {
    /// A host with `workers` threads (at least one).
    pub fn new(workers: usize) -> Host {
        let clocks = Clocks::new();
        let stop = Arc::new(AtomicBool::new(false));
        let metrics = Arc::new(Metrics::default());
        let workers = (0..workers.max(1))
            .map(|i| {
                let (tx, rx) = channel();
                let (stop, metrics) = (stop.clone(), metrics.clone());
                let h = thread::Builder::new()
                    .name(format!("host-{i}"))
                    .spawn(move || run(rx, clocks, stop, metrics))
                    .unwrap_or_else(|_| thread::spawn(Vec::new));
                (tx, Some(h))
            })
            .collect();
        Host {
            clocks,
            workers,
            next: 0,
            stop,
            metrics,
        }
    }

    /// A host without workers: every bot handed to it goes to the returned receiver, whose owner drives it (host::sim's lockstep loop,
    /// on the clocks given). `stop` returns no bots (the driver holds them).
    pub fn external(clocks: Clocks) -> (Host, Receiver<Handoff>) {
        let (tx, rx) = channel();
        (
            Host {
                clocks,
                workers: vec![(tx, None)],
                next: 0,
                stop: Arc::new(AtomicBool::new(false)),
                metrics: Arc::new(Metrics::default()),
            },
            rx,
        )
    }

    /// Hands a bot (connected) and its brain to the next worker.
    pub fn add(&mut self, bot: Bot, brain: Box<dyn Brain>) {
        let i = self.next % self.workers.len();
        self.next += 1;
        if self.workers[i].0.send((bot, brain)).is_ok() {
            self.metrics.bots.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Stops every worker; returns the bots still running (not closed).
    pub fn stop(self) -> Vec<Bot> {
        self.stop.store(true, Ordering::SeqCst);
        let mut out = Vec::new();
        for (tx, h) in self.workers {
            drop(tx);
            if let Some(Ok(v)) = h.map(|h| h.join()) {
                out.extend(v);
            }
        }
        out
    }
}

fn run(
    rx: Receiver<(Bot, Box<dyn Brain>)>,
    clocks: Clocks,
    stop: Arc<AtomicBool>,
    m: Arc<Metrics>,
) -> Vec<Bot> {
    let mut slots: Vec<Slot> = Vec::new();
    let mut open = true;
    while !stop.load(Ordering::SeqCst) {
        // no bot to run: wait for one (or the host's end: `stop` drops the sender) instead of a pass every PASS_MS
        if open && slots.is_empty() {
            match rx.recv() {
                Ok((bot, brain)) => slots.push(Slot {
                    bot,
                    brain,
                    acc: 0.0,
                    last_now: None,
                }),
                Err(_) => open = false,
            }
        }
        while open {
            match rx.try_recv() {
                Ok((bot, brain)) => slots.push(Slot {
                    bot,
                    brain,
                    acc: 0.0,
                    last_now: None,
                }),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => open = false,
            }
        }
        m.passes.fetch_add(1, Ordering::Relaxed);
        let mut sleep = PASS_MS;
        let mut i = 0;
        while i < slots.len() {
            let s = &mut slots[i];
            let at = clocks.at(&s.bot);
            let n = s.bot.poll(at);
            m.items.fetch_add(n as u64, Ordering::Relaxed);
            // mineflayer's physics loop: game time accumulates; one tick when 50 game ms are due (maxCatchupTicks 1)
            let dt = s.last_now.map_or(0.0, |l| at.now - l);
            s.last_now = Some(at.now);
            s.acc += dt;
            let (mut ticked, mut update) = (false, false);
            if s.acc >= 50.0 {
                if s.acc >= 100.0 {
                    m.late.fetch_add(1, Ordering::Relaxed);
                }
                update = s.bot.step(at).update;
                s.acc -= 50.0;
                ticked = true;
                m.ticks.fetch_add(1, Ordering::Relaxed);
            }
            // the brain as a `physicsTick` listener: after the step, before the position update (physics.js tickPhysics)
            let done = s.brain.tick(&mut s.bot, at, ticked);
            if update {
                s.bot.update(at);
            }
            s.brain.after(&mut s.bot, at, ticked);
            s.bot.flush();
            // the time until this bot's next tick (real ms) and its next timer
            let k = s.bot.act.clock.scale();
            sleep = sleep.min((50.0 - s.acc).max(0.0) / k);
            if let Some(w) = s.bot.next_timer() {
                sleep = sleep.min((w - at.wall).max(0.0));
            }
            if done || s.bot.is_closed() {
                let mut s = slots.swap_remove(i);
                s.bot.close();
                m.bots.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            i += 1;
        }
        if !open && slots.is_empty() {
            break;
        }
        // wall: the live scheduler's pass pacing (a simulated run drives its bots itself: Host::external)
        thread::sleep(Duration::from_secs_f64(sleep.max(0.5) / 1000.0));
    }
    slots.into_iter().map(|s| s.bot).collect()
}
