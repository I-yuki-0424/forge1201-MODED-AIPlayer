//! One bot driven on its own thread with explicit time, for the environment processes: host::sched's worker pass for a single bot, with the
//! hooks the RL code needs. Each inbound item is fed to the bot, then the environment sees it (the packets the JS env listens to on
//! `bot._client`: statistics, advancements, damage_event, death_combat_event) and the mineflayer events it raised (death, spawn, time, health,
//! sleep, wake ...), in order. Physics runs at the server's tick rate (an accumulator of game time, at most one tick per pass); between a
//! tick's step and its position update the caller's `tick` hook runs (mineflayer's `physicsTick` listeners). `bot.physicsEnabled` is
//! `bot.act.opts.physics`: with it off the loop still runs, only the step does nothing (env.js pauses physics that way between steps).

use crate::bot::{At, Bot, Kit, Link, Options};
use crate::client::state::Event;
use crate::client::Shared;
use crate::host::sched::{Clocks, PASS_MS};
use crate::net::Incoming;
use crate::proto::v767::{play_c, Packet};
use std::sync::Arc;
use std::time::Duration;

/// What the environment sees of one inbound item.
#[derive(Clone, Debug)]
pub enum Ev {
    /// a packet the environment listens to on the client (after the bot handled it)
    Packet(Box<play_c::Packet>),
    /// a mineflayer event
    State(Event),
}

/// The packets the env hooks read (everything else only through the bot's state).
fn kept(p: &play_c::Packet) -> bool {
    matches!(
        p,
        play_c::Packet::Statistics(_)
            | play_c::Packet::Advancements(_)
            | play_c::Packet::DamageEvent(_)
            | play_c::Packet::DeathCombatEvent(_)
            | play_c::Packet::BlockChange(_)
            | play_c::Packet::MultiBlockChange(_)
            | play_c::Packet::Login(_)
    )
}

/// What a pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// a physics tick stepped (mineflayer emitted `physicsTick`)
    pub stepped: bool,
    /// the loop's tick ran (stepped or not)
    pub ticked: bool,
    pub items: usize,
}

pub struct Drive {
    pub bot: Bot,
    pub clocks: Clocks,
    acc: f64,
    last_now: Option<f64>,
    /// physicsTick events so far
    pub physics_ticks: u64,
}

impl Drive {
    /// Connects one bot (offline mode) to `addr` as `name`; `view` sets the client's view distance (mineflayer's `viewDistance`).
    pub fn connect(
        kit: Arc<Kit>,
        addr: &str,
        name: &str,
        view: Option<i8>,
        physics: bool,
    ) -> std::io::Result<Drive> {
        let shared = Arc::new(Shared::with_vanilla(kit.reg.clone()));
        let clocks = Clocks::new();
        let mut link = Link::offline(addr, name);
        if let Some(v) = view {
            link.cfg.info_config.view_distance = v;
            if let Some(p) = link.cfg.info_play.as_mut() {
                p.view_distance = v;
            }
        }
        // the RL bots are plain mineflayer bots: no fall guard (that is src/work's), physics as the caller says
        let opts = Options {
            fall_guard: false,
            physics,
            ..Options::default()
        };
        let bot = Bot::connect(shared, kit, 1, link, opts, clocks.real())?;
        Ok(Drive {
            bot,
            clocks,
            acc: 0.0,
            last_now: None,
            physics_ticks: 0,
        })
    }

    /// A driver over a bot that already exists (offline tests).
    pub fn over(bot: Bot) -> Drive {
        Drive {
            bot,
            clocks: Clocks::new(),
            acc: 0.0,
            last_now: None,
            physics_ticks: 0,
        }
    }

    pub fn at(&self) -> At {
        self.clocks.at(&self.bot)
    }

    /// One pass (see the module doc). `on` sees every kept packet and every event; `tick` runs between a tick's step and its update.
    pub fn pass(
        &mut self,
        on: &mut dyn FnMut(&mut Bot, &Ev),
        tick: &mut dyn FnMut(&mut Bot, At, bool),
    ) -> Pass {
        self.pass_with(on, &mut |_| {}, tick)
    }

    /// [`Drive::pass`] with `between`, run after the packets and timers and before the tick (a command resumes there after a batch of
    /// packets, as the JS event loop resumes it after the handlers).
    pub fn pass_with(
        &mut self,
        on: &mut dyn FnMut(&mut Bot, &Ev),
        between: &mut dyn FnMut(&mut Bot),
        tick: &mut dyn FnMut(&mut Bot, At, bool),
    ) -> Pass {
        let at = self.at();
        let mut out = Pass::default();
        while let Some(i) = self.bot.session.recv() {
            out.items += 1;
            let keep = match &i {
                Incoming::Packet(Packet::PlayC(p)) if kept(p) => Some(Box::new(p.clone())),
                _ => None,
            };
            self.bot.feed(i, at);
            if let Some(p) = keep {
                on(&mut self.bot, &Ev::Packet(p));
            }
            for e in self.bot.session.state.take_events() {
                on(&mut self.bot, &Ev::State(e));
            }
        }
        self.bot.timers(at);
        between(&mut self.bot);
        let dt = self.last_now.map_or(0.0, |l| at.now - l);
        self.last_now = Some(at.now);
        self.acc += dt;
        if self.acc >= 50.0 {
            self.acc -= 50.0;
            let t = self.bot.step(at);
            out.ticked = true;
            out.stepped = t.stepped;
            if t.stepped {
                self.physics_ticks += 1;
            }
            tick(&mut self.bot, at, t.stepped);
            if t.update {
                self.bot.update(at);
            }
            for e in self.bot.session.state.take_events() {
                on(&mut self.bot, &Ev::State(e));
            }
        }
        self.bot.flush();
        out
    }

    /// Sleeps until the next tick or timer of the bot, at most `PASS_MS`.
    pub fn wait(&self) {
        let at = self.at();
        let k = self.bot.act.clock.scale();
        let mut sleep = PASS_MS.min((50.0 - self.acc).max(0.0) / k);
        if let Some(w) = self.bot.next_timer() {
            sleep = sleep.min((w - at.wall).max(0.0));
        }
        // wall: the live RL driver's pass pacing on a real server (never under `aipbot sim serve`)
        std::thread::sleep(Duration::from_secs_f64(sleep.max(0.5) / 1000.0));
    }

    /// Passes until `cond` holds or `ms` of wall time went by (true: it held).
    pub fn until(
        &mut self,
        ms: f64,
        on: &mut dyn FnMut(&mut Bot, &Ev),
        cond: &mut dyn FnMut(&Bot) -> bool,
    ) -> bool {
        let t0 = self.at().wall;
        loop {
            self.pass(on, &mut |_, _, _| {});
            if cond(&self.bot) {
                return true;
            }
            if self.at().wall - t0 > ms || self.bot.is_closed() {
                return false;
            }
            self.wait();
        }
    }
}
