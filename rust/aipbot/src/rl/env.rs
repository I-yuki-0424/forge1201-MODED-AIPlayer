//! src/rl/env.js: the control-level RL environment over a live server: `reset(goal)` / `step(action)` with the observation of
//! observation.rs. One step is exactly `ticks_per_step` client physics ticks: physics runs only inside a step (`bot.act.opts.physics`, the
//! port of `bot.physicsEnabled`), the bot's tick loop runs on its own clock (drive.rs) and the policy may think as long as it likes; the
//! server keeps running in real time. Episodes are reset by the harness over RCON; the bot never gets operator rights.

use super::controls::Controls;
use super::drive::{Drive, Ev};
use super::events::{now_ms, EventLog};
use super::goal::{assess, Goal, Snap};
use super::js::{self, Json, Mulberry32};
use super::observation::{inventory_counts, observe, EpView};
use super::rcon::Rcon;
use super::spec::Spec;
use crate::bot::Bot;
use crate::client::state::Event;
use crate::skills::options::Rules;
use crate::skills::world::{state_name, Wv};

pub const ARENA_R: i32 = 12;
pub const COLLECT_MAX: i64 = 8;

/// Why the environment stopped: a reset that could not sync (env.js `ResetError`), the connection lost (kicked / ended: the process exits
/// 4 / 5), or another failure.
#[derive(Clone, Debug, PartialEq)]
pub enum EnvError {
    Reset(String),
    Kicked(String),
    Ended(String),
    Other(String),
}

impl std::fmt::Display for EnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnvError::Reset(m) | EnvError::Other(m) => f.write_str(m),
            EnvError::Kicked(r) => write!(f, "kicked: {r}"),
            EnvError::Ended(r) => write!(f, "connection ended: {r}"),
        }
    }
}

/// The episode (env.js `ep`).
#[derive(Clone, Debug)]
pub struct Episode {
    pub goal: Goal,
    pub origin: [f64; 3],
    pub step: i64,
    pub episode: i64,
    pub heading: f64,
    pub prev: Option<Snap>,
    pub ret: f64,
}

/// The listeners' state: env.js's death / spawn flag, the controls (block updates settle a place), a lost connection.
pub struct Hooks {
    pub dead: bool,
    pub controls: Controls,
    pub lost: Option<EnvError>,
}

impl Hooks {
    pub fn on(&mut self, bot: &mut Bot, ev: &Ev) {
        match ev {
            Ev::State(Event::Death) => self.dead = true,
            Ev::State(Event::Spawn) => self.dead = false,
            Ev::State(Event::Kicked(r)) => {
                if self.lost.is_none() {
                    self.lost = Some(EnvError::Kicked(r.clone()))
                }
            }
            Ev::State(Event::End(r)) => {
                if self.lost.is_none() {
                    self.lost = Some(EnvError::Ended(r.clone()))
                }
            }
            Ev::Packet(p) => {
                for c in Controls::updated_cells(p) {
                    self.controls.block_update(bot, c);
                }
            }
            _ => {}
        }
    }
}

/// One message body (`{obs, reward, reward_terms, terminated, truncated}`).
pub fn body(
    obs: Json,
    reward: f64,
    task: f64,
    shaping: f64,
    terminated: bool,
    truncated: bool,
) -> Vec<(String, Json)> {
    vec![
        ("obs".into(), obs),
        ("reward".into(), js::num(reward)),
        (
            "reward_terms".into(),
            js::obj(vec![("task", js::num(task)), ("shaping", js::num(shaping))]),
        ),
        ("terminated".into(), js::b(terminated)),
        ("truncated".into(), js::b(truncated)),
    ]
}

pub struct McEnv {
    pub drive: Drive,
    pub hooks: Hooks,
    pub rcon: Rcon,
    pub spec: Spec,
    pub ground_y: f64,
    pub settle_ms: f64,
    pub origin_x: f64,
    pub origin_z: f64,
    pub ep: Option<Episode>,
}

impl McEnv {
    pub fn new(
        drive: Drive,
        rcon: Rcon,
        spec: Spec,
        ground_y: f64,
        settle_ms: f64,
        origin_x: f64,
        origin_z: f64,
    ) -> McEnv {
        McEnv {
            drive,
            hooks: Hooks {
                dead: false,
                controls: Controls::new(spec.clone()),
                lost: None,
            },
            rcon,
            spec,
            ground_y,
            settle_ms,
            origin_x,
            origin_z,
            ep: None,
        }
    }

    fn lost(&mut self) -> Result<(), EnvError> {
        match self.hooks.lost.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// One pass of the bot without physics listeners, then the place in flight.
    fn pass(&mut self) -> Result<(), EnvError> {
        let McEnv { drive, hooks, .. } = self;
        drive.pass(&mut |b, e| hooks.on(b, e), &mut |_, _, _| {});
        hooks.controls.poll(&mut drive.bot);
        drive.bot.flush();
        self.lost()
    }

    /// Passes for `ms` of wall time (JS `sleep(ms)`: the event loop goes on).
    pub fn sleep(&mut self, ms: f64) -> Result<(), EnvError> {
        let t0 = now_ms();
        loop {
            self.pass()?;
            if now_ms() - t0 >= ms {
                return Ok(());
            }
            self.drive.wait();
        }
    }

    /// env.js `cmd(c)`: an RCON command; a refusal of the server is a ResetError.
    pub fn cmd(&mut self, c: &str) -> Result<String, EnvError> {
        let out = self.rcon.command(c).map_err(EnvError::Other)?;
        // the JS event loop handled the bot's packets while the command was out: so does a pass here
        self.pass()?;
        let lower = out.to_ascii_lowercase();
        if [
            "unknown",
            "incorrect",
            "expected",
            "no entity",
            "could not",
            "that position",
        ]
        .iter()
        .any(|p| lower.starts_with(p))
        {
            return Err(EnvError::Reset(format!("rcon \"{c}\": {out}")));
        }
        Ok(out)
    }

    /// env.js `waitFor(what, cond, timeoutMs)`.
    pub fn wait_for(
        &mut self,
        what: &str,
        cond: &mut dyn FnMut(&McEnv) -> bool,
        timeout_ms: f64,
    ) -> Result<(), EnvError> {
        let t0 = now_ms();
        while !cond(self) {
            if now_ms() - t0 > timeout_ms {
                return Err(EnvError::Reset(format!("reset sync timeout: {what}")));
            }
            self.sleep(10.0)?;
        }
        Ok(())
    }

    /// env.js `runTicks(n, before)`: physics on for exactly n physics ticks, `controls.tick(t)` before each tick t >= 1 when `step` is
    /// set; false when the bot died meanwhile.
    pub fn run_ticks(&mut self, n: usize, step: bool) -> Result<bool, EnvError> {
        let t0 = now_ms();
        let limit = 10000.0 + n as f64 * 100.0;
        self.drive.bot.act.opts.physics = true;
        use std::cell::{Cell, RefCell};
        let (done, fin, alive) = (Cell::new(0usize), Cell::new(false), Cell::new(true));
        loop {
            let McEnv { drive, hooks, .. } = self;
            {
                let hooks = RefCell::new(&mut *hooks);
                drive.pass(
                    &mut |b, e| {
                        hooks.borrow_mut().on(b, e);
                        if !fin.get() && matches!(e, Ev::State(Event::Death)) {
                            fin.set(true);
                            alive.set(false);
                            b.act.opts.physics = false;
                        }
                    },
                    &mut |b, _, stepped| {
                        if fin.get() || !stepped {
                            return;
                        }
                        done.set(done.get() + 1);
                        if done.get() >= n {
                            fin.set(true);
                            b.act.opts.physics = false;
                        } else if step {
                            hooks.borrow_mut().controls.tick(b, done.get());
                        }
                    },
                );
            }
            hooks.controls.poll(&mut drive.bot);
            drive.bot.flush();
            self.lost()?;
            if fin.get() {
                return Ok(alive.get());
            }
            if now_ms() - t0 > limit {
                self.drive.bot.act.opts.physics = false;
                return Err(EnvError::Other(format!(
                    "physics stalled after {}/{n} ticks",
                    done.get()
                )));
            }
            self.drive.wait();
        }
    }

    fn name(&self) -> String {
        self.drive.bot.session.state.username.clone()
    }

    fn block_name(&self, c: [i32; 3]) -> Option<String> {
        let rules = Rules::default();
        let mut w = Wv::of(&self.drive.bot, &rules);
        w.sid(c[0], c[1], c[2])
            .map(|s| state_name(&self.drive.bot.kit.reg, s).to_string())
    }

    fn items(&self) -> Vec<String> {
        self.drive
            .bot
            .inv
            .inventory
            .items()
            .into_iter()
            .map(|(_, i)| i.name.to_string())
            .collect()
    }

    /// env.js `preflight()`: a dirt item must be named `dirt` on the client (LESSONS L4); leaves the inventory empty.
    pub fn preflight(&mut self, events: &mut EventLog) -> Result<(), EnvError> {
        let name = self.name();
        self.cmd(&format!("clear {name}"))?;
        self.cmd(&format!("give {name} minecraft:dirt 1"))?;
        let mut seen = Vec::new();
        self.wait_for(
            "dirt item to arrive",
            &mut |e| {
                seen = e.items();
                !seen.is_empty()
            },
            5000.0,
        )?;
        self.cmd(&format!("clear {name}"))?;
        if seen.len() != 1 || seen[0] != "dirt" {
            return Err(EnvError::Reset(format!(
                "registry check failed: gave dirt, client sees {}",
                js::stringify_lossy(&js::strs(&seen))
            )));
        }
        events.emit(
            "preflight",
            js::obj(vec![
                ("check", js::s("dirt_stays_dirt")),
                ("ok", js::b(true)),
            ]),
            "info",
        );
        Ok(())
    }

    /// env.js `snapshot()`.
    pub fn snapshot(&self) -> Snap {
        let b = &self.drive.bot;
        Snap {
            pos: b.act.body.entity.pos,
            origin: self.ep.as_ref().map_or([0.0; 3], |e| e.origin),
            inv: inventory_counts(b),
            dead: self.hooks.dead || !b.session.state.health.is_some_and(|h| h > 0.0),
        }
    }

    fn observation(&self) -> Json {
        match &self.ep {
            Some(ep) => observe(
                &self.drive.bot,
                &EpView {
                    goal: &ep.goal,
                    origin: ep.origin,
                    step: ep.step,
                },
            ),
            None => Json::Null,
        }
    }

    /// env.js `reset(goal, rng, episode)`: the step-0 message body.
    pub fn reset(
        &mut self,
        goal_in: &Json,
        rng: &mut Mulberry32,
        episode: i64,
        events: &mut EventLog,
    ) -> Result<Vec<(String, Json)>, EnvError> {
        let goal = Goal::validate(goal_in).map_err(|e| EnvError::Other(e.0))?;
        if let Goal::Collect { count, .. } = &goal {
            if *count > COLLECT_MAX {
                return Err(EnvError::Reset(format!(
                    "collect count {count} > scenario limit {COLLECT_MAX}"
                )));
            }
        }
        let t0 = now_ms();
        let name = self.name();
        let gy = self.ground_y;
        {
            let (c, b) = (&mut self.hooks.controls, &mut self.drive.bot);
            c.release(b);
            b.act.opts.physics = false;
            b.flush();
        }
        let origin = [self.origin_x, gy + 1.0, self.origin_z];
        let (cx, cz) = (origin[0].floor() as i64, origin[2].floor() as i64);
        let heading = (rng.next_f64() * 8.0).floor() * 45.0;
        let a = i64::from(ARENA_R);
        let n = js::number;
        let gyi = gy;
        self.cmd(&format!("gamemode survival {name}"))?;
        self.cmd(&format!("clear {name}"))?;
        self.cmd(&format!("effect clear {name}"))?;
        self.cmd(&format!(
            "tp {name} {} {} {} {} 0",
            n(origin[0]),
            n(origin[1]),
            n(origin[2]),
            n(heading)
        ))?;
        self.cmd(&format!(
            "fill {} {} {} {} {} {} air",
            cx - a,
            n(gyi + 1.0),
            cz - a,
            cx + a,
            n(gyi + 6.0),
            cz + a
        ))?;
        self.cmd(&format!(
            "fill {} {} {} {} {} {} dirt",
            cx - a,
            n(gyi - 1.0),
            cz - a,
            cx + a,
            n(gyi - 1.0),
            cz + a
        ))?;
        self.cmd(&format!(
            "fill {} {} {} {} {} {} grass_block",
            cx - a,
            n(gyi),
            cz - a,
            cx + a,
            n(gyi),
            cz + a
        ))?;
        // "no entity" when none: not an error here
        let _ = self.cmd(&format!(
            "kill @e[type=item,x={},y={},z={},distance=..{}]",
            n(origin[0]),
            n(origin[1]),
            n(origin[2]),
            a + 6
        ));
        self.lost()?;
        self.cmd(&format!(
            "effect give {name} minecraft:instant_health 1 10 true"
        ))?;
        self.cmd(&format!(
            "effect give {name} minecraft:saturation 1 10 true"
        ))?;
        let mut logs: Vec<[i32; 3]> = Vec::new();
        if let Goal::Collect { count, .. } = &goal {
            // a row of logs, 3 blocks ahead of the initial heading, one per requested item
            let rad = (heading * std::f64::consts::PI) / 180.0;
            use crate::act::jsmath::{cos, sin};
            let fwd = [-sin(rad), cos(rad)];
            let side = [fwd[1], -fwd[0]];
            for i in 0..*count {
                let off = i as f64 - (*count - 1) as f64 / 2.0;
                let x = (origin[0] + 3.0 * fwd[0] + off * side[0]).floor();
                let z = (origin[2] + 3.0 * fwd[1] + off * side[1]).floor();
                self.cmd(&format!(
                    "setblock {} {} {} minecraft:oak_log",
                    n(x),
                    n(gyi + 1.0),
                    n(z)
                ))?;
                logs.push([x as i32, (gyi + 1.0) as i32, z as i32]);
            }
        }
        // sync barrier: the client must have seen every change before the first observation
        self.wait_for(
            "respawn",
            &mut |e| !e.hooks.dead && e.drive.bot.session.state.health.is_some_and(|h| h > 0.0),
            8000.0,
        )?;
        self.wait_for(
            "teleport",
            &mut |e| {
                let p = e.drive.bot.act.body.entity.pos;
                aipcore::jsmath::hypot2(p[0] - origin[0], p[2] - origin[2]) < 0.3
                    && (p[1] - origin[1]).abs() < 0.6
            },
            8000.0,
        )?;
        self.wait_for(
            "inventory cleared",
            &mut |e| e.drive.bot.inv.inventory.items().is_empty(),
            8000.0,
        )?;
        self.wait_for(
            "health",
            &mut |e| {
                e.drive
                    .bot
                    .session
                    .state
                    .health
                    .is_some_and(|h| f64::from(h) >= 19.9)
            },
            8000.0,
        )?;
        self.wait_for(
            "arena",
            &mut |e| {
                logs.iter()
                    .all(|&c| e.block_name(c).as_deref() == Some("oak_log"))
            },
            8000.0,
        )?;
        let ground = self.block_name([cx as i32, gy as i32, cz as i32]);
        if ground.as_deref() != Some("grass_block") {
            return Err(EnvError::Reset(format!(
                "ground at y={} is {}; set RL_GROUND_Y",
                n(gy),
                ground.as_deref().unwrap_or("null")
            )));
        }
        self.ep = Some(Episode {
            goal: goal.clone(),
            origin,
            step: 0,
            episode,
            heading,
            prev: None,
            ret: 0.0,
        });
        self.run_ticks(3, false)?;
        self.sleep(self.settle_ms)?;
        let snap = self.snapshot();
        if let Some(ep) = self.ep.as_mut() {
            ep.prev = Some(snap);
        }
        events.emit(
            "reset",
            js::obj(vec![
                ("episode", js::int(episode)),
                ("goal", goal.to_json()),
                ("heading", js::num(heading)),
                ("reset_ms", js::num(now_ms() - t0)),
            ]),
            "info",
        );
        Ok(body(self.observation(), 0.0, 0.0, 0.0, false, false))
    }

    /// env.js `step(action)`: one validated action for `ticks_per_step` ticks; the next message body.
    pub fn step(
        &mut self,
        action: &Json,
        events: &mut EventLog,
    ) -> Result<Vec<(String, Json)>, EnvError> {
        let t0 = now_ms();
        {
            let (c, b) = (&mut self.hooks.controls, &mut self.drive.bot);
            c.begin(b, action).map_err(EnvError::Other)?;
            b.flush();
        }
        let alive = self.run_ticks(self.spec.ticks_per_step.max(0) as usize, true)?;
        self.sleep(self.settle_ms)?;
        let mut snap = self.snapshot();
        if !alive {
            snap.dead = true;
        }
        let Some(ep) = self.ep.as_mut() else {
            return Err(EnvError::Other("step before reset".into()));
        };
        ep.step += 1;
        let r = assess(&ep.goal, &snap, ep.prev.as_ref());
        ep.prev = Some(snap);
        let truncated = !r.terminated && ep.step >= ep.goal.max_steps();
        let reward = r.task + r.shaping;
        ep.ret += reward;
        let terminal = r.terminated || truncated;
        let (episode, step, ret) = (ep.episode, ep.step, ep.ret);
        if terminal {
            let (c, b) = (&mut self.hooks.controls, &mut self.drive.bot);
            c.release(b);
            b.flush();
        }
        let outcome = if truncated { "timeout" } else { r.outcome };
        events.emit(
            "step",
            js::obj(vec![
                ("episode", js::int(episode)),
                ("step", js::int(step)),
                ("reward", js::num(reward)),
                ("task", js::num(r.task)),
                ("shaping", js::num(r.shaping)),
                ("outcome", js::s(outcome)),
                ("step_ms", js::num(now_ms() - t0)),
            ]),
            "info",
        );
        if terminal {
            events.emit(
                "episode_end",
                js::obj(vec![
                    ("episode", js::int(episode)),
                    ("steps", js::int(step)),
                    ("outcome", js::s(outcome)),
                    ("return", js::num(ret)),
                ]),
                "info",
            );
        }
        Ok(body(
            self.observation(),
            reward,
            r.task,
            r.shaping,
            r.terminated,
            truncated,
        ))
    }
}
