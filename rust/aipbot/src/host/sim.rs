//! Rust bots against the Rust simulator in one process (docs/proposed/bot-rust/sim.md, BOT-RUST-v1 stage 4): `forgeaip-sim serve`
//! (tools/sim, a library) behind the packet front end [`super::sim_front`], the bots on the in-memory transport (`net::mem`), all of it
//! driven by one thread in lockstep on a virtual clock.
//!
//! The lockstep ([`Lockstep::step`], one game tick of 50 ms virtual time):
//!   1. every bot's pass as `host::sched` runs it (drain what net delivered, timers, the physics step when 50 game ms are due, the brain
//!      as a `physicsTick` listener, the position update, the brain's `after`, flush), at the tick's time;
//!   2. serve handles what the clients sent (client by client, in order; front.js posts each packet to serve as it is written) and the
//!      answers are delivered; the bots that got packets handle them in another pass at the same time (a client reacts to a packet before
//!      the server's next tick); repeated while packets flow, at most [`ROUNDS`] times;
//!   3. serve's tick (front.js: after the clients acted on the step); its packets reach the bots before their next pass.
//!
//! Every timer and wait of the bots (mineflayer's dig timers, the delayed position_look, the action layer's tick budgets, Date.now) reads the
//! virtual clock, so a run is the same at any speed: [`Pace::Max`] steps as fast as the CPU allows (a scenario, the 50-bot run, the
//! determinism check), [`Pace::Speed`] holds the game clock at k times wall time (front.js SIM_SPEED: a JS harness drives the host and its
//! own waits are wall time, so the game must not race ahead of it).
//!
//! `aipbot sim serve ...` is the host service (`aipbot serve`, protocol v1) over this loop, with RCON answered by serve on a loopback port
//! (the JS harness's `src/rl/rcon.js`); `aipbot sim run ...` runs a scripted scenario of N bots without the service.

use super::live::usage;
use super::sched::{Brain, Clocks, Host};
use super::service::brain::{Ctl, Order, SvcBrain};
use super::service::{self, Service};
use super::sim_front::{Capture, Front};
use super::sim_lat::Think;
use super::sim_rcon::SimReq;
use crate::act::inputs::Frame;
use crate::bot::{At, Bot, Kit, Link, Options};
use crate::client::Shared;
use crate::data::Registry;
use crate::net::mem;
use crate::proto::json::Json;
use crate::skills::options::Rules;
use crate::skills::runner::{j, Cancel};
use forgeaip_sim::data::Data;
use forgeaip_sim::serve;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Most reaction passes inside one tick (step 2 of the module doc).
pub const ROUNDS: usize = 4;

/// The simulated world (front.js's environment: REGIONS, SIM_SPAWN, SIM_SEED, SIM_R, CAPTURE).
#[derive(Clone, Debug)]
pub struct WorldOpts {
    pub regions: String,
    /// x, y (NaN: the top block), z; None or all NaN (SIM_SPAWN unset or `auto`) = the world's vanilla spawn (unit worldspawn)
    pub spawn: Option<[f64; 3]>,
    pub seed: String,
    pub r: i32,
    pub capture: String,
    /// the address the bots connect to (in memory)
    pub addr: String,
}

impl WorldOpts {
    /// From the environment of scripts/sim/ci.sh (the same names front.js reads); `--regions`, `--spawn`, `--seed`, `--r`, `--capture`
    /// and `--addr` in `a` override them. Returns the options and the arguments it did not take.
    pub fn parse(a: &[String]) -> Result<(WorldOpts, Vec<String>), String> {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let mut o = WorldOpts {
            regions: env("REGIONS").unwrap_or_default(),
            spawn: None,
            seed: env("SIM_SEED").unwrap_or_else(|| "0".into()),
            r: env("SIM_R").and_then(|v| v.parse().ok()).unwrap_or(16),
            // `builtin` = the slim copy compiled in (rust/aipbot/data/capture-1.21.1.jsonl): no capture file needed
            capture: env("CAPTURE").unwrap_or_else(|| "builtin".into()),
            addr: "sim:25565".into(),
        };
        let mut spawn = env("SIM_SPAWN");
        let mut rest = Vec::new();
        let mut i = 0;
        while i < a.len() {
            let v = a.get(i + 1).cloned();
            let take = |v: Option<String>| v.ok_or_else(|| format!("{} needs a value", a[i]));
            match a[i].as_str() {
                "--regions" => o.regions = take(v)?,
                "--spawn" => spawn = Some(take(v)?),
                "--seed" => o.seed = take(v)?,
                "--r" => o.r = take(v)?.parse().map_err(|_| "--r: a number")?,
                "--capture" => o.capture = take(v)?,
                "--addr" => o.addr = take(v)?,
                _ => {
                    rest.push(a[i].clone());
                    i += 1;
                    continue;
                }
            }
            i += 2;
        }
        if spawn.as_deref().map(str::trim) == Some("auto") {
            // the vanilla initial world spawn of the seed, computed in `open` (unit worldspawn)
            o.spawn = Some([f64::NAN; 3]);
        } else if let Some(s) = spawn {
            let v: Vec<f64> = s
                .split(',')
                .map(|x| x.trim().parse::<f64>().unwrap_or(f64::NAN))
                .collect();
            o.spawn = match v.as_slice() {
                [x, y, z] if x.is_finite() && z.is_finite() => Some([*x, *y, *z]),
                [x, z] if x.is_finite() && z.is_finite() => Some([*x, f64::NAN, *z]),
                _ => return Err(format!("bad spawn {s}")),
            };
        }
        if o.regions.is_empty() {
            return Err("no world: --regions DIR (or REGIONS)".into());
        }
        if !(1..=64).contains(&o.r) {
            return Err("--r: 1..64".into());
        }
        Ok((o, rest))
    }

    /// serve's world and the front end listening on the address.
    pub fn open(&self, reg: Arc<Registry>) -> Result<Front, String> {
        let d = Rc::new(Data::parse(serve::DATA_1211)?);
        let spawn = self.vanilla_spawn()?;
        let (cx, cz) = spawn.map_or((0, 0), |s| {
            ((s[0].floor() as i32) >> 4, (s[2].floor() as i32) >> 4)
        });
        // SIM_PROFILE (unit chunks): a bad value stops the run here
        forgeaip_sim::serve::chunk_send::SimProfile::global()?;
        let srv = serve::open(d, &self.regions, "", cx, cz, self.r)?;
        let cap = Capture::load(&self.capture)?;
        let l = mem::listen(&self.addr).map_err(|e| format!("listen {}: {e}", self.addr))?;
        Ok(Front::new(srv, cap, l, reg, spawn, &self.seed))
    }

    /// The spawn to use: the given one, else (SIM_SPAWN unset or `auto`) the world's as vanilla has it: level.dat's SpawnX/Y/Z, or for a
    /// new world MinecraftServer.setInitialSpawn of its seed and generator (forgeaip_sim::serve::world_spawn; flat and debug: the default).
    fn vanilla_spawn(&self) -> Result<Option<[f64; 3]>, String> {
        if self.spawn.is_some_and(|s| !s[0].is_nan()) {
            return Ok(self.spawn);
        }
        let root = std::path::Path::new(&self.regions)
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let seed = self.seed.trim().parse::<i64>().unwrap_or(0);
        let p = serve::world_spawn::vanilla_spawn(&root, seed)?;
        if let Some(p) = p {
            eprintln!("[sim] vanilla world spawn {},{},{}", p[0], p[1], p[2]);
        }
        Ok(p.map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]))
    }
}

/// How fast the game clock runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    /// as fast as the CPU allows
    Max,
    /// the game clock at k times wall time (at most; slower when the CPU cannot keep up, as front.js)
    Speed(f64),
}

struct Slot {
    bot: Bot,
    brain: Box<dyn Brain>,
    acc: f64,
    last_now: Option<f64>,
    /// unit lat: the bot's thinking time (sim_lat.rs)
    think: Think,
}

/// Counters of a lockstep run.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub ticks: u64,
    pub passes: u64,
    pub rounds: u64,
    /// ticks whose reaction rounds hit [`ROUNDS`] with packets still flowing
    pub capped: u64,
    pub bot_steps: u64,
    /// unit lat: search nodes the bots' passes expanded (aipcore::work)
    pub nodes: u64,
    /// unit lat: passes that thought for a tick or more, and the ticks the bots spent thinking (no pass)
    pub thinks: u64,
    pub think_ticks: u64,
}

/// Wall time per phase of a lockstep run (ns), kept only when [`Lockstep::prof`] is set (`aipbot sim run --prof`; the BENCH of
/// tests/host_bench.rs): the normal path reads no clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Prof {
    /// bots: drain the delivered packets and the timers
    pub poll: u64,
    /// bots: the physics step
    pub step: u64,
    /// bots: the brain (router, stack, skills)
    pub brain: u64,
    /// bots: the position update, the brain's `after`, the flush
    pub rest: u64,
    /// the server handling what the clients sent, and the delivery of its answers
    pub exchange: u64,
    /// the server's tick (serve alone)
    pub srv_tick: u64,
    /// the front end: serve's tick answer -> packets encoded and written to the clients
    pub deliver: u64,
    /// bots' connections: decode what the server sent, housekeeping answers (`Front::pump`)
    pub pump: u64,
}

impl Prof {
    fn add(slot: &mut u64, t: &mut Instant) {
        // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
        let n = Instant::now();
        *slot += n.duration_since(*t).as_nanos() as u64;
        *t = n;
    }
    /// The phases as JSON (ms).
    pub fn json(&self) -> Json {
        let ms = |v: u64| j::n(v as f64 / 1e6);
        j::o(vec![
            ("pollMs", ms(self.poll)),
            ("stepMs", ms(self.step)),
            ("brainMs", ms(self.brain)),
            ("restMs", ms(self.rest)),
            ("exchangeMs", ms(self.exchange)),
            ("srvTickMs", ms(self.srv_tick)),
            ("pumpMs", ms(self.pump)),
            ("deliverMs", ms(self.deliver)),
        ])
    }
}

/// Bots and the simulated server, stepped together (module doc).
pub struct Lockstep {
    pub front: Front,
    cell: &'static AtomicU64,
    pub clocks: Clocks,
    slots: Vec<Slot>,
    inbox: Option<Receiver<super::sched::Handoff>>,
    pub counts: Counts,
    /// phase timers (None: off, no clock read)
    pub prof: Option<Prof>,
}

impl Lockstep {
    /// A lockstep over `front`, its virtual clock at 0.
    pub fn new(front: Front) -> Lockstep {
        // one cell per run, read by the host's Clocks (they are Copy): leaked on purpose, 8 bytes per process
        let cell: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0f64.to_bits())));
        Lockstep {
            front,
            cell,
            clocks: Clocks::virtual_in(cell),
            slots: Vec::new(),
            inbox: None,
            counts: Counts::default(),
            prof: None,
        }
    }
    /// A scheduler for the service whose bots this loop drives (`Host::add` hands them over; they join at the next tick).
    pub fn host(&mut self) -> Host {
        let (h, rx) = Host::external(self.clocks);
        self.inbox = Some(rx);
        h
    }
    pub fn add(&mut self, bot: Bot, brain: Box<dyn Brain>) {
        self.slots.push(Slot {
            bot,
            brain,
            acc: 0.0,
            last_now: None,
            think: Think::default(),
        });
    }
    pub fn bots(&self) -> usize {
        self.slots.len()
    }
    pub fn bot(&self, i: usize) -> Option<&Bot> {
        self.slots.get(i).map(|s| &s.bot)
    }
    /// The virtual time (ms).
    pub fn now(&self) -> f64 {
        self.clocks.real()
    }

    /// One bot's pass (host::sched's per-bot body); true when the bot leaves.
    fn pass(s: &mut Slot, clocks: &Clocks, c: &mut Counts, prof: Option<&mut Prof>) -> bool {
        if let Some(p) = prof {
            return Lockstep::pass_timed(s, clocks, c, p);
        }
        c.passes += 1;
        let at = clocks.at(&s.bot);
        s.bot.poll(at);
        let dt = s.last_now.map_or(0.0, |l| at.now - l);
        s.last_now = Some(at.now);
        s.acc += dt;
        let (mut ticked, mut update) = (false, false);
        if s.acc >= 50.0 {
            update = s.bot.step(at).update;
            s.acc -= 50.0;
            ticked = true;
            c.bot_steps += 1;
        }
        let done = s.brain.tick(&mut s.bot, at, ticked);
        if update {
            s.bot.update(at);
        }
        s.brain.after(&mut s.bot, at, ticked);
        s.bot.flush();
        done || s.bot.is_closed()
    }

    /// [`Lockstep::pass`] with its phases timed (the same calls in the same order).
    fn pass_timed(s: &mut Slot, clocks: &Clocks, c: &mut Counts, p: &mut Prof) -> bool {
        // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
        let mut t = Instant::now();
        c.passes += 1;
        let at = clocks.at(&s.bot);
        s.bot.poll(at);
        Prof::add(&mut p.poll, &mut t);
        let dt = s.last_now.map_or(0.0, |l| at.now - l);
        s.last_now = Some(at.now);
        s.acc += dt;
        let (mut ticked, mut update) = (false, false);
        if s.acc >= 50.0 {
            update = s.bot.step(at).update;
            s.acc -= 50.0;
            ticked = true;
            c.bot_steps += 1;
        }
        Prof::add(&mut p.step, &mut t);
        let done = s.brain.tick(&mut s.bot, at, ticked);
        Prof::add(&mut p.brain, &mut t);
        if update {
            s.bot.update(at);
        }
        s.brain.after(&mut s.bot, at, ticked);
        s.bot.flush();
        Prof::add(&mut p.rest, &mut t);
        done || s.bot.is_closed()
    }

    fn passes(&mut self) {
        let lat = self.front.lat_on();
        let (now, node_ns) = (self.counts.ticks, self.front.prof.node_ns);
        let mut i = 0;
        while i < self.slots.len() {
            let s = &mut self.slots[i];
            let done = if !lat {
                Lockstep::pass(s, &self.clocks, &mut self.counts, self.prof.as_mut())
            } else if !s.think.ready(now) {
                // thinking (unit lat): no pass, nothing read, nothing sent
                self.counts.think_ticks += 1;
                i += 1;
                continue;
            } else {
                // a bot back from thinking runs its missed physics ticks in quick passes, as the live host's loop does (sched.rs: one
                // tick per pass while 50 game ms are due)
                let resumed = std::mem::take(&mut s.think.resumed);
                let mut k = 0;
                loop {
                    let n0 = aipcore::work::nodes();
                    let done =
                        Lockstep::pass(s, &self.clocks, &mut self.counts, self.prof.as_mut());
                    let n = aipcore::work::nodes().wrapping_sub(n0);
                    self.counts.nodes += n;
                    let d = s.think.after_pass(now, n, node_ns);
                    if d > 0 {
                        self.counts.thinks += 1;
                        let name = s.bot.session.state.username.clone();
                        self.front.hold(&name, d);
                        break done;
                    }
                    k += 1;
                    if done || !resumed || s.acc < 50.0 || k >= CATCH_UP {
                        break done;
                    }
                }
            };
            if done {
                let mut s = self.slots.remove(i);
                s.bot.close();
                continue;
            }
            i += 1;
        }
    }

    /// One game tick (module doc), then the clock moves 50 ms.
    pub fn step(&mut self) {
        if let Some(rx) = &self.inbox {
            while let Ok((bot, brain)) = rx.try_recv() {
                self.slots.push(Slot {
                    bot,
                    brain,
                    acc: 0.0,
                    last_now: None,
                    think: Think::default(),
                });
            }
        }
        self.front.now = self.counts.ticks;
        self.front.stamp = self.counts.ticks;
        // unit lat: what the latency held until this tick reaches the clients before their passes
        self.front.release_due();
        self.passes();
        let mut round = 0;
        loop {
            // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
            let mut t = self.prof.map(|_| Instant::now());
            let n = self.front.exchange();
            if let (Some(p), Some(t)) = (self.prof.as_mut(), t.as_mut()) {
                Prof::add(&mut p.exchange, t);
            }
            self.front.pump();
            if let (Some(p), Some(t)) = (self.prof.as_mut(), t.as_mut()) {
                Prof::add(&mut p.pump, t);
            }
            if n == 0 {
                break;
            }
            if round == ROUNDS {
                self.counts.capped += 1;
                break;
            }
            round += 1;
            self.counts.rounds += 1;
            self.passes();
        }
        // serve's tick: its packets are read at the next tick (unit lat's stamp)
        self.front.stamp = self.counts.ticks + 1;
        // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
        let mut t = self.prof.map(|_| Instant::now());
        if let (Some(p), Some(t)) = (self.prof.as_mut(), t.as_mut()) {
            let a = self.front.tick_answer();
            Prof::add(&mut p.srv_tick, t);
            self.front.deliver(&a);
            self.front.end_tick();
            Prof::add(&mut p.deliver, t);
        } else {
            self.front.tick();
        }
        self.front.pump();
        if let (Some(p), Some(t)) = (self.prof.as_mut(), t.as_mut()) {
            Prof::add(&mut p.pump, t);
        }
        self.counts.ticks += 1;
        let t = self.now() + 50.0;
        self.cell.store(t.to_bits(), Ordering::SeqCst);
    }

    /// Closes every bot and lets the server see them leave.
    pub fn close_all(&mut self) {
        for s in &mut self.slots {
            s.bot.close();
        }
        self.slots.clear();
        self.front.exchange();
    }
}

/// unit lat: at most this many quick passes for a bot back from thinking (its missed physics ticks)
const CATCH_UP: u32 = 200;

/// Ticks between two `[det]` lines of `aipbot sim serve` (2 game minutes): where two runs part, the first line that differs says when.
const DET_EVERY: u64 = 2400;

/// Holds the game clock to `pace` (wall time since `t0` for `ticks` ticks).
fn hold(pace: Pace, t0: Instant, ticks: u64) {
    if let Pace::Speed(k) = pace {
        let due = Duration::from_secs_f64(ticks as f64 * 0.05 / k);
        let el = t0.elapsed();
        if due > el {
            // wall: pacing only: holds the game clock to k x wall (Pace::Speed); what a tick does never reads it
            std::thread::sleep(due - el);
        }
    }
}

/// [`hold`] for `aipbot sim serve`: while the game waits for its pace, the harness's RCON commands are answered at once (between ticks, without
/// stepping), so a command costs its round trip, not a paced tick; a grant of game time (`SimReq::Wake`) ends the wait early
/// (docs/proposed/bot-rust/harness-clock.md section 5, BOT-RUST-v1 section 8).
fn serve_pacing(
    pace: Pace,
    t0: Instant,
    ticks: u64,
    rx: &Receiver<SimReq>,
    svc: &Service,
    ls: &mut Lockstep,
) {
    let Pace::Speed(k) = pace else { return };
    let due = t0 + Duration::from_secs_f64(ticks as f64 * 0.05 / k);
    loop {
        // wall: pacing only: holds the game clock to k x wall (Pace::Speed); what a tick does never reads it
        let now = Instant::now();
        if now >= due {
            return;
        }
        match rx.recv_timeout(due - now) {
            Ok(SimReq::Rcon(line, answer)) => {
                svc.gate.withdraw();
                let _ = answer.send(ls.front.rcon(&line));
            }
            Ok(SimReq::Wake) => {
                if svc.gate.until().is_some_and(|u| u > ls.now()) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => return,
            Err(RecvTimeoutError::Disconnected) => {
                // wall: pacing only: holds the game clock to k x wall (Pace::Speed); what a tick does never reads it
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                return;
            }
        }
    }
}

// ---- `aipbot sim run`: a scripted scenario without the service ---------------------------------------------------------------------------

/// What each bot of a scenario does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// physics and position updates only
    Idle,
    /// forward 10 ticks, back 10 (host::live's swarm)
    Walk,
    /// a move_to 8 blocks out, then a mine of the floor two further, through the router (scripts/bot/service_e2e.js's trials)
    Cmds,
}

struct Pace20 {
    walk: bool,
    n: u64,
}
impl Brain for Pace20 {
    fn tick(&mut self, bot: &mut Bot, _at: At, ticked: bool) -> bool {
        if !ticked || !self.walk || !bot.act.body.uses_physics() {
            return bot.is_closed();
        }
        self.n += 1;
        let fwd = (self.n / 10).is_multiple_of(2);
        bot.frame(
            1,
            &Frame {
                forward: fwd,
                back: !fwd,
                ..Frame::default()
            },
        );
        bot.is_closed()
    }
}

/// `aipbot sim run [world options] --bots N --ticks T --mode idle|walk|cmds [--speed K] [--hash] [--cmd LINE]...`: N bots join one per tick, then the
/// scenario runs for T ticks; prints one JSON line of measurements (wall, CPU, RSS, ticks, per-bot outbound hashes with `--hash`).
pub fn run(a: &[String]) -> i32 {
    match run_scenario(a) {
        Ok(j) => {
            println!("{j}");
            0
        }
        Err(e) => {
            eprintln!("aipbot sim run: {e}\nusage: aipbot sim run --regions DIR [--spawn x,y,z] [--seed S] [--r R] [--capture F] --bots N --ticks T --mode idle|walk|cmds [--speed K] [--hash] [--prof] [--cmd LINE]...");
            2
        }
    }
}

/// The scenario of [`run`] from its arguments: the measurements as one JSON object (tests/host_sim.rs runs it twice for the determinism check).
pub fn run_scenario(a: &[String]) -> Result<Json, String> {
    let (wo, rest) = WorldOpts::parse(a)?;
    let (mut n, mut ticks, mut mode, mut pace, mut hash) =
        (1usize, 1200u64, Mode::Idle, Pace::Max, false);
    let mut lines: Vec<String> = Vec::new();
    let mut prof = false;
    let mut i = 0;
    while i < rest.len() {
        let v = rest.get(i + 1).map(String::as_str).unwrap_or("");
        match rest[i].as_str() {
            "--bots" => {
                n = v
                    .parse()
                    .ok()
                    .filter(|n| (1..=200).contains(n))
                    .ok_or("--bots 1..200")?
            }
            "--ticks" => ticks = v.parse().map_err(|_| "--ticks: a number")?,
            "--cmd" => lines.push(v.to_string()),
            "--mode" => {
                mode = match v {
                    "idle" => Mode::Idle,
                    "walk" => Mode::Walk,
                    "cmds" => Mode::Cmds,
                    _ => return Err("--mode idle|walk|cmds".into()),
                }
            }
            "--speed" => {
                pace = Pace::Speed(
                    v.parse()
                        .ok()
                        .filter(|k: &f64| *k > 0.0)
                        .ok_or("--speed > 0")?,
                )
            }
            "--hash" => {
                hash = true;
                i += 1;
                continue;
            }
            "--prof" => {
                prof = true;
                i += 1;
                continue;
            }
            o => return Err(format!("unknown option {o}")),
        }
        i += 2;
    }
    let (rss0, cpu0) = usage();
    // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
    let t_load = Instant::now();
    let reg = Arc::new(Registry::try_vanilla()?);
    let kit = Arc::new(Kit::new(reg.clone())?);
    let shared = Arc::new(Shared::with_vanilla(reg.clone()));
    let front = wo.open(reg)?;
    let mut ls = Lockstep::new(front);
    shared.worlds.set_clocks(ls.clocks);
    ls.front.hash = hash;
    ls.prof = prof.then(Prof::default);
    let load_s = t_load.elapsed().as_secs_f64();
    let (rss_loaded, cpu_loaded) = usage();
    // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
    let t0 = Instant::now();
    let names: Vec<String> = (0..n).map(|k| format!("Sim{k}")).collect();
    let mut ctls: Vec<Arc<Ctl>> = Vec::new();
    // join: one bot per tick
    for (k, name) in names.iter().enumerate() {
        let bot = Bot::connect(
            shared.clone(),
            kit.clone(),
            k as u32 + 1,
            Link::offline(&wo.addr, name),
            Options::default(),
            ls.clocks.real(),
        )
        .map_err(|e| format!("{name}: {e}"))?;
        let brain: Box<dyn Brain> = match mode {
            Mode::Cmds => {
                let ctl = Ctl::new(name);
                ctls.push(ctl.clone());
                Box::new(SvcBrain::new(
                    ctl,
                    Arc::new(Mutex::new(Arc::new(Rules::default()))),
                ))
            }
            m => Box::new(Pace20 {
                walk: m == Mode::Walk,
                n: 0,
            }),
        };
        ls.add(bot, brain);
        ls.step();
        hold(pace, t0, ls.counts.ticks);
    }
    // settle: everyone in play
    let mut settle = 0;
    while ls.front.players() < n && settle < 400 {
        ls.step();
        hold(pace, t0, ls.counts.ticks);
        settle += 1;
    }
    let joined = ls.front.players();
    // --cmd: console commands once everyone is in play (as RCON)
    for l in &lines {
        ls.front.rcon(l);
    }
    let mut trials = Vec::new();
    if mode == Mode::Cmds {
        trials = cmds(&mut ls, &names, &ctls, ticks, pace, t0)?;
    } else {
        for _ in 0..ticks {
            ls.step();
            hold(pace, t0, ls.counts.ticks);
        }
    }
    let wall = t0.elapsed().as_secs_f64();
    let (rss1, cpu1) = usage();
    let game_s = ls.counts.ticks as f64 * 0.05;
    let hashes: Vec<Json> = ls
        .front
        .hashes()
        .into_iter()
        .map(|(name, count, h)| {
            j::o(vec![
                ("bot", j::s(&name)),
                ("packets", j::i(count as i64)),
                ("hash", j::s(&format!("{h:016x}"))),
            ])
        })
        .collect();
    let all = ls
        .front
        .hashes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |acc, (_, _, h)| {
            fnv(acc, &h.to_le_bytes())
        });
    let st = ls.front.stats;
    let sent = ls.front.sent.clone();
    ls.close_all();
    Ok(j::o(vec![
        ("mode", j::s(&format!("{mode:?}").to_lowercase())),
        ("bots", j::i(n as i64)),
        ("joined", j::i(joined as i64)),
        ("pace", j::s(&format!("{pace:?}"))),
        ("world", j::s(&wo.regions)),
        ("loadS", j::n(load_s)),
        ("ticks", j::i(ls.counts.ticks as i64)),
        ("gameS", j::n(game_s)),
        ("wallS", j::n(wall)),
        ("gameSpeed", j::n(game_s / wall.max(1e-9))),
        ("cpuS", j::n(cpu1 - cpu_loaded)),
        ("cpuLoadS", j::n(cpu_loaded - cpu0)),
        ("rssKb0", j::i(rss0 as i64)),
        ("rssKbLoaded", j::i(rss_loaded as i64)),
        ("rssKb", j::i(rss1 as i64)),
        (
            "rssKbPerBot",
            j::n((rss1 as f64 - rss_loaded as f64) / n as f64),
        ),
        ("passes", j::i(ls.counts.passes as i64)),
        ("rounds", j::i(ls.counts.rounds as i64)),
        ("capped", j::i(ls.counts.capped as i64)),
        ("botSteps", j::i(ls.counts.bot_steps as i64)),
        ("nodes", j::i(ls.counts.nodes as i64)),
        ("thinks", j::i(ls.counts.thinks as i64)),
        ("thinkTicks", j::i(ls.counts.think_ticks as i64)),
        ("latHeld", j::i(ls.front.lat_held as i64)),
        ("packetsIn", j::i(st.packets_in as i64)),
        ("packetsOut", j::i(st.packets_out as i64)),
        ("chunks", j::i(st.chunks as i64)),
        ("bad", j::i(st.bad as i64)),
        (
            "sent",
            Json::Obj(
                sent.iter()
                    .map(|(k, v)| (k.to_string(), j::i(*v as i64)))
                    .collect(),
            ),
        ),
        ("trials", j::a(trials)),
        ("hashAll", j::s(&format!("{all:016x}"))),
        ("prof", ls.prof.map_or(Json::Null, |p| p.json())),
        ("hashes", j::a(hashes)),
    ]))
}

/// FNV-1a 64 over `b`, continuing from `h`.
pub fn fnv(mut h: u64, b: &[u8]) -> u64 {
    for x in b {
        h ^= u64::from(*x);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The service_e2e trials on the simulator, graded from serve (its RCON answers): a stone pad, each bot a move_to 8 blocks out and a mine
/// of the floor two further through the router; within `ticks` ticks per command. Bot k walks in direction k % 4 from its own start, three
/// blocks to the side per ring of four (at most 16 bots: four rings on one pad).
fn cmds(
    ls: &mut Lockstep,
    names: &[String],
    ctls: &[Arc<Ctl>],
    ticks: u64,
    pace: Pace,
    t0: Instant,
) -> Result<Vec<Json>, String> {
    const DIRS: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
    if ctls.len() > 16 {
        return Err("--mode cmds: at most 16 bots".into());
    }
    let pos0 = ctls.first().map(|c| c.snap().pos).ok_or("no bots")?;
    let (cx, cz) = (pos0[0].floor() as i32, pos0[2].floor() as i32);
    let y = pos0[1].floor() as i32;
    let h = 12 + 3 * (ctls.len() as i32 - 1) / 4;
    let r = |ls: &mut Lockstep, c: String| ls.front.rcon(&c);
    let (x0, x1, z0, z1) = (cx - h, cx + h, cz - h, cz + h);
    r(
        ls,
        format!(
            "fill {x0} {} {z0} {x1} {} {z1} minecraft:stone",
            y - 3,
            y - 1
        ),
    );
    r(
        ls,
        format!("fill {x0} {y} {z0} {x1} {} {z1} minecraft:air", y + 6),
    );
    // bot k: direction k % 4, three blocks to the side per ring of four
    let start = |k: usize| {
        let (d, m) = (DIRS[k % 4], (k / 4) as i32);
        [cx - d[1] * 3 * m, y, cz + d[0] * 3 * m]
    };
    for (k, n) in names.iter().enumerate() {
        let s = start(k);
        r(ls, format!("tp {n} {}.5 {y} {}.5", s[0], s[2]));
        r(ls, format!("give {n} minecraft:diamond_pickaxe 1"));
    }
    for _ in 0..60 {
        ls.step();
        hold(pace, t0, ls.counts.ticks);
    }
    let mut out = Vec::new();
    let mut next_id = 1;
    let mut run = |ls: &mut Lockstep, cmd: &str, args: Vec<Json>| -> Vec<Option<(bool, String)>> {
        for (k, c) in ctls.iter().enumerate() {
            c.order(Order {
                id: next_id + k as u64,
                name: cmd.into(),
                args: args[k].clone(),
                routed: true,
                cancel: Cancel(Arc::new(AtomicBool::new(false))),
                kind: crate::host::service::brain::Kind::Instr,
            });
        }
        let mut res: Vec<Option<(bool, String)>> = vec![None; ctls.len()];
        let mut t = 0;
        while res.iter().any(Option::is_none) && t < ticks {
            ls.step();
            hold(pace, t0, ls.counts.ticks);
            t += 1;
            for (k, c) in ctls.iter().enumerate() {
                for (_, o) in c.take_done() {
                    res[k] = Some((o.ok, o.reason.map_or(String::new(), |r| format!("{r:?}"))));
                }
            }
        }
        next_id += ctls.len() as u64;
        res
    };
    let to: Vec<[i32; 3]> = (0..ctls.len())
        .map(|k| {
            [
                start(k)[0] + DIRS[k % 4][0] * 8,
                y,
                start(k)[2] + DIRS[k % 4][1] * 8,
            ]
        })
        .collect();
    let mv = run(ls, "move_to", to.iter().map(|c| j::cell(*c)).collect());
    let cell: Vec<[i32; 3]> = (0..ctls.len())
        .map(|k| {
            [
                to[k][0] + DIRS[k % 4][0] * 2,
                y - 1,
                to[k][2] + DIRS[k % 4][1] * 2,
            ]
        })
        .collect();
    let mn = run(ls, "mine", cell.iter().map(|c| j::cell(*c)).collect());
    for (k, n) in names.iter().enumerate() {
        let at = r(ls, format!("data get entity {n} Pos"));
        let air = r(
            ls,
            format!(
                "execute if block {} {} {} minecraft:air",
                cell[k][0], cell[k][1], cell[k][2]
            ),
        );
        out.push(j::o(vec![
            ("bot", j::s(n)),
            ("moveOk", j::b(mv[k].as_ref().is_some_and(|r| r.0))),
            ("move", j::s(&format!("{:?}", mv[k]))),
            ("pos", j::s(&at)),
            ("target", j::cell(to[k])),
            ("mineOk", j::b(mn[k].as_ref().is_some_and(|r| r.0))),
            ("mine", j::s(&format!("{:?}", mn[k]))),
            ("air", j::b(air.starts_with("Test passed"))),
        ]));
    }
    Ok(out)
}

// ---- `aipbot sim serve`: the host service over the lockstep ------------------------------------------------------------------------------

/// `aipbot sim serve [world options] --socket P --data D [--server sim:25565] [--max-bots N] [--reconnect-ms N] [--view-ms N]
/// [--speed K] [--rcon 127.0.0.1:PORT]`: the service of `aipbot serve` (protocol v1) whose bots play on the in-process simulated server;
/// RCON (password: RCON_PASSWORD, required) answered by serve on the loopback port. Runs until a `stop` request.
pub fn serve_sim(a: &[String]) -> i32 {
    match serve_inner(a) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("aipbot sim serve: {e}");
            2
        }
    }
}

fn serve_inner(a: &[String]) -> Result<(), String> {
    let (mut wo, rest) = WorldOpts::parse(a)?;
    let env_speed = std::env::var("SIM_SPEED")
        .ok()
        .and_then(|v| v.parse::<f64>().ok());
    let (mut pace, mut rcon) = (Pace::Speed(env_speed.unwrap_or(20.0)), None::<String>);
    // --pace follow (or SIM_PACE=follow): the harness's clock is this one, and the game runs unpaced up to what the harness grants
    // (service::clock); --pace speed: the game clock at SIM_SPEED x wall only (the harness keeps its own clock, scripts/bot/sim_clock.js)
    let mut follow = match std::env::var("SIM_PACE").ok().as_deref() {
        None | Some("") | Some("speed") => false,
        Some("follow") => true,
        Some(_) => return Err("SIM_PACE: follow | speed".into()),
    };
    let mut svc_args = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let v = rest.get(i + 1).cloned().unwrap_or_default();
        match rest[i].as_str() {
            "--pace" => {
                follow = match v.as_str() {
                    "follow" => true,
                    "speed" => false,
                    _ => return Err("--pace follow | speed".into()),
                }
            }
            "--speed" => {
                pace = match v.as_str() {
                    "max" => Pace::Max,
                    k => Pace::Speed(
                        k.parse()
                            .ok()
                            .filter(|k: &f64| *k > 0.0)
                            .ok_or("--speed > 0 | max")?,
                    ),
                }
            }
            "--rcon" => rcon = Some(v),
            o => {
                svc_args.push(o.to_string());
                svc_args.push(v);
            }
        }
        i += 2;
    }
    if !svc_args.iter().any(|s| s == "--server") {
        svc_args.extend(["--server".to_string(), wo.addr.clone()]);
    }
    let mut cfg = service::Config::from_args(&svc_args)?;
    // the host's own RCON client (the work env's server moves and clears) talks to the simulated server's RCON, as the JS service does
    if let Some((h, p)) = rcon.as_deref().and_then(|a| a.rsplit_once(':')) {
        if let Ok(p) = p.parse::<u16>() {
            cfg.rcon = Some((h.to_string(), p));
        }
    }
    wo.addr = cfg.server.clone();
    let reg = Arc::new(Registry::try_vanilla()?);
    let mut ls = Lockstep::new(wo.open(reg)?);
    // the determinism check (unit SIMDET): every client's packet streams, both directions, hashed; `[det]` lines on the game clock and at stop
    ls.front.hash = true;
    // SIM_PROF=1 (unit speed): the phase timers and the generation's own counters in the minute report (wall: profiling only)
    let sim_prof = std::env::var("SIM_PROF").is_ok_and(|v| v == "1");
    if sim_prof {
        ls.prof = Some(Prof::default());
    }
    let (mut step_ns, mut pass_ns) = (0u64, 0u64);
    // SIM_DET_EVERY=N (unit SIMDET2): a `[det] t=` line every N ticks instead of DET_EVERY, to bisect the first tick two runs part at
    let det_every = std::env::var("SIM_DET_EVERY")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(DET_EVERY);
    // SIM_DET_CLIENTS=1 (unit pcdet): each `[det] t=` line also gives every client's own count and hash, both ways
    let det_clients = std::env::var("SIM_DET_CLIENTS").is_ok_and(|v| v == "1");
    // SIM_EPOCH_MS (scripts/bot/sim_run.sh): the host's dates count from a fixed epoch (the harness's clock uses the same), and the service's
    // own `wall()` reads the game clock, so no date, time limit or random seed of the host depends on when or how fast the run went
    if let Some(ep) = std::env::var("SIM_EPOCH_MS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| *v > 0.0)
    {
        ls.clocks = ls.clocks.with_epoch(ep);
    }
    service::wall_on(ls.clocks);
    // the host's own RCON commands (the work env's server moves) are answered on this thread before the next tick, not over TCP
    let (host_rcon_tx, host_rcon_rx) =
        channel::<(String, std::sync::mpsc::Sender<service::rcon_link::Reply>)>();
    let svc = Service::with_host(
        cfg,
        ls.host(),
        Some(service::rcon_link::RconLink::direct(host_rcon_tx)),
    )?;
    // RCON commands and grant wake-ups reach the simulation thread on one channel, also inside its pacing wait (serve_pacing)
    let (rcon_tx, rcon_rx) = channel::<SimReq>();
    {
        let wake = Mutex::new(rcon_tx.clone());
        svc.gate.set_waker(Box::new(move || {
            if let Ok(w) = wake.lock() {
                let _ = w.send(SimReq::Wake);
            }
        }));
    }
    if let Some(addr) = &rcon {
        let pw = std::env::var("RCON_PASSWORD").unwrap_or_default();
        super::sim_rcon::start(addr, &pw, rcon_tx)?;
    }
    // a TCP game port for clients outside the host (place_c's own sharing bot): loopback only, inside the test container
    if let Some(gp) = std::env::var("SIM_GAME_PORT")
        .ok()
        .filter(|v| !v.is_empty())
    {
        super::sim_tcp::start(&gp, &wo.addr)?;
        println!("[host] simulated: game port {gp} for outside clients");
    }
    let listener = service::socket::bind(&svc.cfg.socket)
        .map_err(|e| format!("socket {}: {e}", svc.cfg.socket.display()))?;
    println!(
        "[host] simulated: serving {} (world {}), bots on {}, rcon {}, pace {pace:?}, pid {}",
        svc.cfg.socket.display(),
        wo.regions,
        wo.addr,
        rcon.as_deref().unwrap_or("off"),
        std::process::id()
    );
    {
        let svc = svc.clone();
        std::thread::Builder::new()
            .name("accept".into())
            .spawn(move || service::socket::accept(listener, svc))
            .map_err(|e| e.to_string())?;
    }
    if follow && pace == Pace::Max {
        return Err(
            "--pace follow needs a speed for the harness's busy time (--speed K, not max)".into(),
        );
    }
    // the service's pass (states, views, finished commands, saves): without follow on its own thread every view_ms of wall time, as
    // `aipbot serve`; with follow on this thread every view_ms x SIM_SPEED of GAME time (the same game-time cadence as the thread at
    // SIM_SPEED) and when a grant is reached, so the views the harness reads at a granted time are of that time
    let pass = if follow {
        svc.gate.enable();
        None
    } else {
        let svc = svc.clone();
        Some(
            std::thread::Builder::new()
                .name("pass".into())
                .spawn(move || {
                    let period = Duration::from_millis(svc.cfg.view_ms);
                    while !svc.stopping.load(Ordering::SeqCst) {
                        svc.pass();
                        // wall: SIM_PACE=speed (A/B only): the service pass on wall cadence; the default follow calls it on game time
                        std::thread::sleep(period);
                    }
                    for _ in 0..10 {
                        svc.pass();
                        // wall: the game stands still or stops; wall only spaces the polls (never what a tick does)
                        std::thread::sleep(Duration::from_millis(50));
                    }
                })
                .map_err(|e| e.to_string())?,
        )
    };
    let pass_ticks = match pace {
        Pace::Speed(k) => ((svc.cfg.view_ms as f64 * k / 50.0).round() as u64).max(1),
        Pace::Max => 1,
    };
    // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
    let t0 = Instant::now();
    // the pace's base: wall time and tick it is measured from (moved forward when the loop fell behind or ran a grant)
    // wall: pacing only: the base the pace (k x wall) is measured from; what a tick does never reads it
    let (mut base, mut tick0, mut behind_s) = (Instant::now(), 0u64, 0.0f64);
    let (mut raced, mut racing, mut grants) = (0u64, false, 0u64);
    // the game time of the last clock event (follow)
    let mut clock_sent = -1.0f64;
    // the outside clients' traffic in the last clock event (net::mem::external_counts; unit SIMDET2)
    let mut ext_sent = [0u64; 4];
    // an outside client's bytes that reached the server while a grant ran (unit pcdet): the harness grants only once every byte its
    // clients wrote is in (follow.js extReady), so such bytes were written after the grant began and land at a wall-time tick. Counted
    // and logged: the run is then not repeatable (place_c's sharing bot, t676 in one run and t677 in the next before the fix)
    let (mut ext_late, mut ext_late_seen) = (0u64, 0u64);
    // wall: profiling only (the minute report line)
    let mut last_report = Instant::now();
    loop {
        match &pass {
            Some(p) if p.is_finished() => break,
            None if svc.stopping.load(Ordering::SeqCst) => {
                // the thread's last passes, on the game clock's pace
                for _ in 0..10 {
                    ls.step();
                    svc.pass();
                    // wall: the game stands still or stops; wall only spaces the polls (never what a tick does)
                    std::thread::sleep(Duration::from_millis(50));
                }
                break;
            }
            _ => {}
        }
        while let Ok(r) = rcon_rx.try_recv() {
            if let SimReq::Rcon(line, answer) = r {
                // an RCON command is the harness acting: back to the pace
                if svc.gate.until().is_some_and(|u| u > ls.now()) {
                    svc.gate.late(&format!("rcon {line}"), ls.now());
                }
                svc.gate.withdraw();
                let _ = answer.send(ls.front.rcon(&line));
            }
        }
        // the bots' own commands of the last tick, answered before this one (the bot reads the reply at its next tick, in every run)
        while let Ok((line, answer)) = host_rcon_rx.try_recv() {
            let _ = answer.send(Ok(ls.front.rcon(&line)));
        }
        let grant = svc.gate.until();
        if let Some(u) = grant.filter(|u| *u <= ls.now()) {
            svc.gate.reached(u);
        }
        let grant = grant.filter(|u| *u > ls.now());
        if follow && grant.is_none() {
            // follow: the game does not move while the harness acts (unit SIMDET). Before, it ran on at SIM_SPEED x wall until the harness
            // granted again, so how many ticks a request, an event's handling or the harness's own CPU time cost depended on wall time and
            // the same commit and seed gave different runs. Now a request takes effect at the tick the game stopped at, and the game moves
            // only to the times the harness grants (its next timer, when nothing is in flight): every tick is a function of the game state.
            // and whenever an outside client's traffic moved (place_c's sharing bot over SIM_GAME_PORT): the harness that runs it grants
            // again only once its own counts agree with these (follow.js `extReady`), so the client's packets reach the server at the
            // tick the game stands still at (unit SIMDET2: they came in at wall-time ticks, t665 in one run, t670 in the next)
            let ext = crate::net::mem::external_counts();
            if clock_sent != ls.now() || ext != ext_sent {
                (clock_sent, ext_sent) = (ls.now(), ext);
                svc.broadcast(&service::clock::event_ext(clock_sent, ext));
            }
            // an outside connection open: look again soon (its bytes come on the game port's thread, not on this channel)
            let wait = if ext[0] > ext[1] { 5 } else { 50 };
            match rcon_rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(SimReq::Rcon(line, answer)) => {
                    svc.gate.withdraw();
                    let _ = answer.send(ls.front.rcon(&line));
                }
                Ok(SimReq::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    // wall: the game stands still or stops; wall only spaces the polls (never what a tick does)
                    std::thread::sleep(Duration::from_millis(50))
                }
            }
            continue;
        }
        // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
        let t_step = sim_prof.then(Instant::now);
        ls.step();
        if let Some(t) = t_step {
            step_ns += t.elapsed().as_nanos() as u64;
        }
        if ls.counts.ticks.is_multiple_of(det_every) {
            println!("[det] t={} {:016x}", ls.counts.ticks, ls.front.det());
            if det_clients {
                println!(
                    "[det] t={} clients {}",
                    ls.counts.ticks,
                    ls.front.det_clients()
                );
            }
        }
        if last_report.elapsed() >= Duration::from_secs(60) {
            // wall: profiling only (the minute report line)
            last_report = Instant::now();
            let (rss, cpu) = usage();
            println!(
                "[host] sim t={:.0}s game={:.0}s behind={behind_s:.1}s bots={} rss={rss} kB cpu={cpu:.1} s passes={} rounds={} capped={} raced={raced} grants={grants}",
                t0.elapsed().as_secs_f64(),
                ls.counts.ticks as f64 * 0.05,
                ls.bots(),
                ls.counts.passes,
                ls.counts.rounds,
                ls.counts.capped
            );
            if let Some(p) = ls.prof {
                let g = ls.front.srv.wgen.as_ref();
                println!(
                    "[prof] t={:.1}s stepMs={:.0} svcPassMs={:.0} {} wgen chunks={} ms={:?} cache={:?} pool={:?} tick: {}",
                    t0.elapsed().as_secs_f64(),
                    step_ns as f64 / 1e6,
                    pass_ns as f64 / 1e6,
                    p.json(),
                    g.map_or(0, |g| g.chunks),
                    g.map_or([0.0; 4], |g| g.ms).map(|v| v.round()),
                    g.map_or((0, 0), |g| g.cache_stats()),
                    g.and_then(|g| g.pool_stats()),
                    forgeaip_sim::tprof::report()
                );
            }
        }
        if follow && ls.counts.ticks.is_multiple_of(pass_ticks) {
            // wall: profiling only (SIM_PROF phase timers, the run's load and wall time, the minute report)
            let t_pass = sim_prof.then(Instant::now);
            svc.pass();
            if let Some(t) = t_pass {
                pass_ns += t.elapsed().as_nanos() as u64;
            }
        }
        if let Some(u) = grant {
            raced += 1;
            racing = true;
            let ext = crate::net::mem::external_counts();
            // the server sent an outside client something (or one came or went) in this tick: the grant ends here, as an event the
            // harness acts on would end it, so the client answers at the next tick in every run (unit SIMDET2)
            let cut = follow && (ext[0], ext[1], ext[3]) != (ext_sent[0], ext_sent[1], ext_sent[3]);
            if follow && ext[2] > ext_sent[2].max(ext_late_seen) {
                ext_late += 1;
                if ext_late <= 5 {
                    println!(
                        "[det-late] an outside client's bytes came during a grant at t{} ({} -> {} bytes in): not repeatable",
                        ls.counts.ticks,
                        ext_sent[2].max(ext_late_seen),
                        ext[2]
                    );
                }
            }
            ext_late_seen = ext_late_seen.max(ext[2]);
            if cut {
                svc.gate.withdraw();
            }
            if ls.now() >= u || cut {
                svc.gate.reached(u);
                grants += 1;
                svc.pass();
                (clock_sent, ext_sent) = (ls.now(), ext);
                svc.broadcast(&service::clock::event_ext(clock_sent, ext));
            }
            continue;
        }
        if racing {
            // back from a grant: the pace counts from here (the game ran ahead of it)
            racing = false;
            // wall: pacing only: holds the game clock to k x wall (Pace::Speed); what a tick does never reads it
            (base, tick0) = (Instant::now(), ls.counts.ticks);
        }
        if follow {
            ext_sent = crate::net::mem::external_counts();
            svc.broadcast(&service::clock::event_ext(ls.now(), ext_sent));
        }
        if let Pace::Speed(k) = pace {
            // a pace that fell behind (CPU) does not catch up in a burst (front.js: a late poll slows the game)
            let behind = base.elapsed().as_secs_f64() - (ls.counts.ticks - tick0) as f64 * 0.05 / k;
            if behind > 0.25 {
                behind_s += behind;
                // wall: pacing only: holds the game clock to k x wall (Pace::Speed); what a tick does never reads it
                (base, tick0) = (Instant::now(), ls.counts.ticks);
            }
            serve_pacing(pace, base, ls.counts.ticks - tick0, &rcon_rx, &svc, &mut ls);
        }
    }
    if let Some(p) = pass {
        let _ = p.join();
    }
    println!(
        "[det] {:016x} (ticks {}, the hash of every client's packets both ways)",
        ls.front.det(),
        ls.counts.ticks
    );
    if ext_late > 0 {
        println!("[det-late] outside client bytes came during a grant {ext_late} times: this run's hash is not repeatable");
    }
    println!("[chunks] {}", ls.front.chunk_report());
    println!(
        "[lat] profile {}: {} search nodes, {} passes thought a tick or more, {} bot ticks thinking, {} frames held",
        ls.front.prof.name,
        ls.counts.nodes,
        ls.counts.thinks,
        ls.counts.think_ticks,
        ls.front.lat_held
    );
    ls.close_all();
    svc.shutdown();
    let _ = svc.save();
    let _ = std::fs::remove_file(&svc.cfg.socket);
    let (rss, cpu) = usage();
    let st = ls.front.stats;
    println!(
        "[host] simulated: stopped after {:.0} s wall, {:.0} s game ({} ticks), behind its pace {behind_s:.1} s, ticks run on a grant {raced} ({grants} grants reached), rss {rss} kB, cpu {cpu:.1} s, packets in {} out {}, rcon {}, bad {}",
        t0.elapsed().as_secs_f64(),
        ls.counts.ticks as f64 * 0.05,
        ls.counts.ticks,
        st.packets_in,
        st.packets_out,
        st.rcon,
        st.bad
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_options_from_arguments() {
        let a: Vec<String> = [
            "--regions",
            "/w/region",
            "--spawn",
            "0,71,0",
            "--seed",
            "42",
            "--bots",
            "3",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (o, rest) = WorldOpts::parse(&a).unwrap();
        assert_eq!(o.regions, "/w/region");
        assert_eq!(o.spawn, Some([0.0, 71.0, 0.0]));
        assert_eq!(o.seed, "42");
        assert_eq!(rest, ["--bots", "3"]);
        let a: Vec<String> = ["--regions", "x", "--spawn", "1,nope"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(WorldOpts::parse(&a).is_err());
    }

    #[test]
    fn fnv_is_fnv1a() {
        assert_eq!(fnv(0xcbf2_9ce4_8422_2325, b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
