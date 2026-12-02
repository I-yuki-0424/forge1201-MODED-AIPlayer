//! How a command runs over time without threads: every command (and the router above it) is an `async fn`, written line for line like its
//! JS original; its awaits are the JS awaits. A [`Task`] owns one such future and is resumed by its driver (the host's `Brain`, the L4
//! actor, a test) at the moments the JS event loop would resume it:
//!
//! - [`NextTick`]: `ctx.tick(frame)` waits for the next `physicsTick` (the driver calls [`Task::physics_tick`] after the step, and resumes
//!   the task after the tick's position update: the JS runner resumes in a microtask after mineflayer's tick callback);
//! - [`Turn`]: a wait that is not a tick (the planner's `setImmediate` slices, a promise that settles on a packet): the driver calls
//!   [`Task::turn`] (live: on its next pass; the L4 replay: when the recording shows the JS command continue) and resumes.
//!
//! While a task runs it holds the bot: [`Task::resume`] swaps the driver's `Bot` into the task's [`Io`] for the poll and back (no unsafe, no
//! lock held across an await: the futures are `Send`, so a Brain on a worker thread can hold them).

use crate::bot::{Bot, Kit, Options};
use crate::client::Shared;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

/// What the driver tells a task about the world between resumes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sig {
    /// physicsTicks seen
    pub ticks: u64,
    /// event-loop turns given (resolves [`Turn`])
    pub turns: u64,
    /// event-loop turns given that a sliced search's next slice may take (resolves [`Slice`]; every turn is one)
    pub slices: u64,
    /// deaths seen (mineflayer's 'death': alive -> dead)
    pub deaths: u64,
    /// the connection ended ('end')
    pub ends: u64,
    /// what the future waits for since its last poll
    pub wait: Wait,
    alive: Option<bool>,
    open: Option<bool>,
}

/// What a pending task waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wait {
    #[default]
    Nothing,
    Tick,
    Turn,
    /// a sliced search between two slices ([`Slice`])
    Slice,
}

/// How a task's sliced searches (nav's `searchAsync`, the walk's `planAsync`: `await setImmediate` every few hundred expansions) meet
/// the world between their slices (docs/proposed/bot-rust/nav-experts.md, "Sliced searches").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slices {
    /// Every slice of a search on one reading of the world, the search's turns awaited after it: the replay of a recording without the
    /// slice boundaries (FORMAT < 6, or a walk inside an `execute` command), where the boundaries are not known. The default, so a driver
    /// that does not choose keeps the behaviour it was checked with.
    #[default]
    Whole,
    /// One slice per event-loop turn, each on the world as it is then (the search parks between slices): the JS behaviour. A driver gives
    /// one [`Slice`] per pass ([`Task::run_turns`] stops at a slice wait), so the packets of the pass in between are what the next slice
    /// reads. The live host; the nav replay with FORMAT 6's `turn` markers waits for each marker instead (its `Env::plan_turns`).
    Live,
    /// One slice per [`Task::slice`] only (a replay that gives each slice at its recorded `turn` marker, after the packets before it): the
    /// driver's turns do not resolve a slice wait.
    Marked,
}

/// A promise chain that runs beside the command (mineflayer's `activateBlock` continuation, `bot.craft`'s clicks): resumed after the
/// command at every resume, with the bot; true when it is done.
pub type Job = Box<dyn FnMut(&mut Bot) -> bool + Send>;

/// The bot slot and the signals shared by a task's future and its driver.
pub struct Io {
    bot: Mutex<Bot>,
    sig: Mutex<Sig>,
    jobs: Mutex<Vec<Job>>,
    slices: Mutex<Slices>,
}

impl Io {
    /// How this task's sliced searches meet the world between slices.
    pub fn slices(&self) -> Slices {
        *self.slices.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_slices(&self, s: Slices) {
        *self.slices.lock().unwrap_or_else(|e| e.into_inner()) = s;
    }
    /// The bot (only while the task is resumed; never hold it across an await).
    pub fn bot(&self) -> MutexGuard<'_, Bot> {
        self.bot.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn sig(&self) -> Sig {
        *self.sig.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn sig_mut(&self) -> MutexGuard<'_, Sig> {
        self.sig.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Starts a job beside the command (its first part ran already, in the command).
    pub fn spawn(&self, j: Job) {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).push(j);
    }
    fn run_jobs(&self) {
        let mut jobs = std::mem::take(&mut *self.jobs.lock().unwrap_or_else(|e| e.into_inner()));
        {
            let mut b = self.bot();
            jobs.retain_mut(|j| !j(&mut b));
        }
        let mut l = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let new = std::mem::take(&mut *l);
        *l = jobs;
        l.extend(new);
    }
}

/// `await ctx.tick(...)`'s wait: ready once a physicsTick after `after` has come.
pub struct NextTick {
    pub io: Arc<Io>,
    pub after: u64,
}
impl Future for NextTick {
    type Output = ();
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        let mut s = self.io.sig_mut();
        if s.ticks > self.after {
            Poll::Ready(())
        } else {
            s.wait = Wait::Tick;
            Poll::Pending
        }
    }
}

/// One turn of the event loop given back (JS `setImmediate`, or a promise settling between ticks).
pub struct Turn {
    pub io: Arc<Io>,
    pub after: u64,
}
impl Future for Turn {
    type Output = ();
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        let mut s = self.io.sig_mut();
        if s.turns > self.after {
            Poll::Ready(())
        } else {
            s.wait = Wait::Turn;
            Poll::Pending
        }
    }
}

/// A sliced search's wait between two slices: ready once a turn after `after` has come. Unlike [`Turn`], [`Task::run_turns`] gives at most
/// one per call, so the driver's next pass (its packets applied) comes between two slices, as Node's I/O phase between two `setImmediate`s.
pub struct Slice {
    pub io: Arc<Io>,
    pub after: u64,
}
impl Slice {
    /// The next slice's wait.
    pub fn next(io: &Arc<Io>) -> Slice {
        Slice {
            io: io.clone(),
            after: io.sig().slices,
        }
    }
}
impl Future for Slice {
    type Output = ();
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        let mut s = self.io.sig_mut();
        if s.slices > self.after {
            Poll::Ready(())
        } else {
            s.wait = Wait::Slice;
            Poll::Pending
        }
    }
}

pub type Fut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A running command (or router run): its future, its Io, its result once done.
pub struct Task<T> {
    io: Arc<Io>,
    fut: Option<Fut<T>>,
    out: Option<T>,
}

/// An offline bot to stand in the task's slot while the driver holds the real one.
fn placeholder(kit: &Arc<Kit>) -> Bot {
    let shared = Arc::new(Shared::with_vanilla(kit.reg.clone()));
    Bot::offline(shared, kit.clone(), 0, "", Options::default(), 0.0)
}

impl<T> Task<T> {
    /// A task over `bot` from `make` (given the task's Io); not polled yet ([`Task::resume`] runs its first synchronous part).
    pub fn new(bot: &Bot, make: impl FnOnce(Arc<Io>) -> Fut<T>) -> Task<T> {
        let io = Arc::new(Io {
            bot: Mutex::new(placeholder(&bot.kit)),
            sig: Mutex::new(Sig::default()),
            jobs: Mutex::new(Vec::new()),
            slices: Mutex::new(Slices::default()),
        });
        let fut = make(io.clone());
        let mut t = Task {
            io,
            fut: Some(fut),
            out: None,
        };
        t.observe(bot);
        t
    }
    pub fn io(&self) -> &Arc<Io> {
        &self.io
    }
    pub fn is_done(&self) -> bool {
        self.fut.is_none()
    }
    /// The result, once (None while running).
    pub fn take(&mut self) -> Option<T> {
        self.out.take()
    }
    pub fn result(&self) -> Option<&T> {
        self.out.as_ref()
    }

    /// Deaths and the end of the connection, as mineflayer's 'death' / 'end' events reach the runner.
    pub fn observe(&mut self, bot: &Bot) {
        let mut s = self.io.sig_mut();
        let alive = bot.alive();
        if s.alive == Some(true) && !alive {
            s.deaths += 1;
        }
        s.alive = Some(alive);
        let open = bot.session.world().is_some() && !bot.is_closed();
        if s.open == Some(true) && !open {
            s.ends += 1;
        }
        s.open = Some(open);
    }

    /// A physicsTick of the bot happened (call after the step; resume after the tick's position update).
    pub fn physics_tick(&mut self, bot: &Bot) {
        self.observe(bot);
        self.io.sig_mut().ticks += 1;
    }
    /// One event-loop turn (resolves a pending [`Turn`] or [`Slice`]).
    pub fn turn(&mut self) {
        let marked = self.io.slices() == Slices::Marked;
        let mut s = self.io.sig_mut();
        s.turns += 1;
        if !marked {
            s.slices += 1;
        }
    }
    /// One slice of a sliced search given ([`Slices::Marked`]: the replay at a `turn` marker).
    pub fn slice(&mut self) {
        self.io.sig_mut().slices += 1;
    }
    /// A recorded slice boundary ([`Slices::Marked`]): the task first runs up to its slice wait (JS ran the slice before the marker there),
    /// then takes one slice. True when it finished.
    pub fn run_slice(&mut self, bot: &mut Bot, max: usize) -> bool {
        if self.run_turns(bot, max) {
            return true;
        }
        if self.waiting() == Wait::Slice {
            self.slice();
            return self.run_turns(bot, max);
        }
        false
    }

    /// Polls the future once with `bot` in its slot: it runs until its next wait that is not met yet. True when it finished.
    pub fn resume(&mut self, bot: &mut Bot) -> bool {
        if self.fut.is_none() {
            return true;
        }
        self.observe(bot);
        let Some(fut) = self.fut.as_mut() else {
            return true;
        };
        self.io.sig_mut().wait = Wait::Nothing;
        std::mem::swap(bot, &mut *self.io.bot());
        let r = fut.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        self.io.run_jobs();
        std::mem::swap(bot, &mut *self.io.bot());
        match r {
            Poll::Ready(v) => {
                self.out = Some(v);
                self.fut = None;
                true
            }
            Poll::Pending => false,
        }
    }

    /// What the pending task waits for (after its last resume).
    pub fn waiting(&self) -> Wait {
        if self.is_done() {
            Wait::Nothing
        } else {
            self.io.sig().wait
        }
    }

    /// Resume with one turn given, and more while the task waits for one (at most `max`); stops at a tick wait, a sliced search's
    /// [`Slice`] wait (one slice per call: the driver's next pass comes between two slices) or the end.
    pub fn run_turns(&mut self, bot: &mut Bot, max: usize) -> bool {
        for _ in 0..max {
            self.turn();
            if self.resume(bot) {
                return true;
            }
            if self.waiting() != Wait::Turn {
                break;
            }
        }
        false
    }
}
