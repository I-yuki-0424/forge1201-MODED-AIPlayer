//! One served bot on the scheduler (docs/proposed/bot-rust/service.md section 4): the [`Ctl`] the service threads and the bot's worker
//! share (orders in, a snapshot and finished commands out), the [`SvcBrain`] that runs the bot's command as a [`Task`] at the JS moments
//! (a physicsTick after the step, the resume after the position update), the router's dependencies on this host ([`HostDeps`]) and the
//! work layer's facts for the action layer ([`HostSite`]).
//!
//! Where the work bot plugs in later: the worker loop of src/work/bot/worker.js becomes a second kind of order (a job's unit) run by the
//! same brain; `HostDeps::travel` becomes NAV + the experts (rust/aipbot/src/nav, experts) instead of the plain `move_to` it is now.

use crate::bot::{At, Bot};
use crate::host::sched::Brain;
use crate::proto::json::Json;
use crate::skills::exec::{Io, Task};
use crate::skills::options::{dim_of, Site, Temp};
use crate::skills::runner::{j, Cancel, Outcome, Reason};
use crate::skills::{self, ExecOpts, Rules};
use crate::stack::router::{self, Deps, Step, Travel};
use crate::work::shared::{read, write, WorkShared};
use crate::work::temps::{clean_near, AddSpec};
use crate::world::World;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// How often a bot's snapshot is refreshed (real ms): the first part of the mirror's staleness bound.
pub const SNAP_MS: f64 = 50.0;

/// A command for the bot's brain.
pub struct Order {
    pub id: u64,
    pub name: String,
    pub args: Json,
    /// through the router (src/stack, router.js ROUTED) or straight to the instruction
    pub routed: bool,
    pub cancel: Cancel,
}

/// What a bot looks like from outside, refreshed every [`SNAP_MS`] by its brain.
#[derive(Clone, Debug, Default)]
pub struct Snap {
    pub online: bool,
    pub alive: bool,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub health: Option<f64>,
    pub food: Option<f64>,
    pub saturation: Option<f64>,
    pub dim: Option<String>,
    pub game_mode: Option<String>,
    pub min_y: Option<i32>,
    pub height: Option<i32>,
    pub age: Option<f64>,
    pub time_of_day: Option<f64>,
    pub quick_bar: Option<u8>,
    /// (slot, name, count, damage, max durability)
    pub items: Vec<(i64, String, i64, i64, Option<u32>)>,
    pub ticks: u64,
    pub deaths: u64,
    /// the host's real clock when it was taken
    pub at: f64,
}

/// Shared by the service and the bot's worker.
pub struct Ctl {
    pub name: String,
    orders: Mutex<Vec<Order>>,
    snap: Mutex<Snap>,
    done: Mutex<Vec<(u64, Outcome)>>,
    /// the brain left the worker (connection closed, removed)
    pub gone: AtomicBool,
    /// the service asks the brain to close the bot
    pub quit: AtomicBool,
    /// the world the bot is in (the shared store), for the service's block reads
    world: Mutex<Option<Arc<World>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ctl {
    pub fn new(name: &str) -> Arc<Ctl> {
        Arc::new(Ctl {
            name: name.to_string(),
            orders: Mutex::new(Vec::new()),
            snap: Mutex::new(Snap::default()),
            done: Mutex::new(Vec::new()),
            gone: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            world: Mutex::new(None),
        })
    }
    pub fn order(&self, o: Order) {
        lock(&self.orders).push(o);
    }
    pub fn snap(&self) -> Snap {
        lock(&self.snap).clone()
    }
    pub fn world(&self) -> Option<Arc<World>> {
        lock(&self.world).clone()
    }
    /// Finished commands since the last call.
    pub fn take_done(&self) -> Vec<(u64, Outcome)> {
        std::mem::take(&mut *lock(&self.done))
    }
}

/// The router's dependencies on this host (router.js `deps` as env.js builds them).
pub struct HostDeps {
    pub io: Arc<Io>,
    pub rules: Arc<Rules>,
    pub cancel: Cancel,
}

impl Deps for HostDeps {
    fn io(&self) -> &Arc<Io> {
        &self.io
    }
    fn rules(&self) -> &Arc<Rules> {
        &self.rules
    }
    fn exec<'a>(&'a mut self, name: &'a str, args: Json, atomic: bool) -> Step<'a, Outcome> {
        let (io, rules, cancel) = (self.io.clone(), self.rules.clone(), self.cancel.clone());
        Box::pin(async move {
            skills::execute(
                io,
                rules,
                name,
                &args,
                ExecOpts {
                    atomic,
                    cancel,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    /// env.travel: NAV legs and the movement expert in JS. Until rust/aipbot/src/nav and experts are ported, a target with y is walked
    /// to with the action layer's `move_to` (one plan); one without y cannot be walked to here.
    fn travel<'a>(&'a mut self, to: Travel) -> Step<'a, Outcome> {
        let (io, rules, cancel) = (self.io.clone(), self.rules.clone(), self.cancel.clone());
        Box::pin(async move {
            let Some(y) = to.y.or(to.level) else {
                return Outcome::failed(
                    Reason::Unreachable,
                    j::o(vec![(
                        "why",
                        j::s("travel without y needs NAV (rust/aipbot/src/nav: not ported yet)"),
                    )]),
                );
            };
            let args = j::cell([to.x, y, to.z]);
            skills::execute(
                io,
                rules,
                "move_to",
                &args,
                ExecOpts {
                    cancel,
                    ..ExecOpts::default()
                },
            )
            .await
        })
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_set()
    }
}

/// The work layer's facts for the action layer, over the host's registries (bots.js: `__placed`, `__temps`, `__avoidFloor`,
/// library.js `isFixture`).
pub struct HostSite {
    pub ws: Arc<WorkShared>,
    pub placed: Arc<Mutex<HashSet<[i32; 3]>>>,
}

impl Site for HostSite {
    fn fixture(&self, name: &str, c: [i32; 3]) -> bool {
        if lock(&self.placed).contains(&c) {
            return false;
        }
        crate::skills::options::is_box(name)
            || crate::skills::options::is_bed(name)
            || read(&self.ws.sites).at(c[0], c[1], c[2]).is_some()
    }
    fn temp(&self, dim: &str, c: [i32; 3]) -> Option<Temp> {
        read(&self.ws.temps)
            .get(dim, (c[0], c[1], c[2]))
            .map(|r| Temp {
                dim: r.dim.to_string(),
                cell: [r.x, r.y, r.z],
                item: r.item.as_deref().unwrap_or("").to_string(),
                kind: r.kind.to_string(),
                by: r.by.as_deref().unwrap_or("").to_string(),
            })
    }
    fn add_temp(&self, t: Temp) {
        write(&self.ws.temps).add(&AddSpec {
            dim: Some(t.dim),
            x: f64::from(t.cell[0]),
            y: f64::from(t.cell[1]),
            z: f64::from(t.cell[2]),
            item: (!t.item.is_empty()).then_some(t.item),
            kind: (!t.kind.is_empty()).then_some(t.kind),
            by: (!t.by.is_empty()).then_some(t.by),
            job: None,
            at: None,
        });
    }
    fn remove_temp(&self, dim: &str, c: [i32; 3]) {
        write(&self.ws.temps).remove(dim, (c[0], c[1], c[2]));
    }
    fn avoid_floor(&self, me: &str, dim: &str, c: [i32; 3]) -> bool {
        read(&self.ws.temps)
            .get(dim, (c[0], c[1], c[2]))
            .is_some_and(|t| t.by.as_deref().is_some_and(|b| b != me) && clean_near(&t.kind))
    }
}

/// The brain of a served bot.
pub struct SvcBrain {
    pub ctl: Arc<Ctl>,
    pub rules: Arc<Mutex<Arc<Rules>>>,
    task: Option<(u64, Task<Outcome>)>,
    seen_steps: u64,
    last_snap: f64,
    deaths: u64,
    was_alive: bool,
}

impl SvcBrain {
    pub fn new(ctl: Arc<Ctl>, rules: Arc<Mutex<Arc<Rules>>>) -> SvcBrain {
        SvcBrain {
            ctl,
            rules,
            task: None,
            seen_steps: 0,
            last_snap: f64::NEG_INFINITY,
            deaths: 0,
            was_alive: false,
        }
    }

    fn start(&mut self, bot: &mut Bot, o: Order) {
        if let Some((id, _)) = self.task.take() {
            // the service refuses a second command while one runs; an order that comes anyway ends the old one as JS's `stop` would
            lock(&self.ctl.done).push((
                id,
                Outcome::failed(Reason::Cancelled, j::o(vec![("why", j::s("replaced"))])),
            ));
        }
        let rules = lock(&self.rules).clone();
        let task = if o.routed {
            let (name, args, cancel) = (o.name, o.args, o.cancel);
            Task::new(bot, move |io| {
                Box::pin(async move {
                    let mut d = HostDeps { io, rules, cancel };
                    router::run(&mut d, &name, &args).await
                })
            })
        } else {
            skills::start(
                bot,
                rules,
                &o.name,
                &o.args,
                ExecOpts {
                    cancel: o.cancel,
                    ..ExecOpts::default()
                },
            )
        };
        self.task = Some((o.id, task));
    }

    fn finish_if_done(&mut self) {
        if let Some((id, t)) = self.task.as_mut() {
            if let Some(o) = t.take() {
                lock(&self.ctl.done).push((*id, o));
                self.task = None;
            }
        }
    }

    fn snapshot(&mut self, bot: &Bot, at: At) {
        if at.real - self.last_snap < SNAP_MS {
            return;
        }
        self.last_snap = at.real;
        let st = &bot.session.state;
        let e = &bot.act.body.entity;
        let alive = bot.alive();
        if self.was_alive && !alive {
            self.deaths += 1;
        }
        self.was_alive = alive;
        let items = bot
            .inv
            .inventory
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.as_ref().map(|it| {
                    let max = bot
                        .kit
                        .reg
                        .item_by_name(&it.name)
                        .and_then(|d| d.max_durability);
                    (
                        i as i64,
                        it.name.to_string(),
                        i64::from(it.count),
                        crate::skills::options::damage_of(it),
                        max,
                    )
                })
            })
            .collect();
        let s = Snap {
            online: bot.act.body.uses_physics() && !bot.is_closed(),
            alive,
            pos: e.pos,
            vel: e.vel,
            yaw: e.yaw,
            pitch: e.pitch,
            on_ground: e.on_ground,
            health: st.health.map(f64::from),
            food: st.food.map(f64::from),
            saturation: st.food_saturation.map(f64::from),
            dim: st.game.dimension.clone(),
            game_mode: st.game.game_mode.clone(),
            min_y: st.game.min_y,
            height: st.game.height,
            age: st.time.map(|t| t.big_age as f64),
            time_of_day: st.time.map(|t| t.time_of_day()),
            quick_bar: bot.inv.quick_bar,
            items,
            ticks: bot.stats.stepped,
            deaths: self.deaths,
            at: at.real,
        };
        *lock(&self.ctl.snap) = s;
        let w = bot.session.world().cloned();
        let mut cur = lock(&self.ctl.world);
        if cur.as_ref().map(Arc::as_ptr) != w.as_ref().map(Arc::as_ptr) {
            *cur = w;
        }
    }

    /// The bot leaves the worker: a running command ends `disconnected` (runner.js: the 'end' event).
    fn leave(&mut self) {
        if let Some((id, _)) = self.task.take() {
            lock(&self.ctl.done).push((id, Outcome::failed(Reason::Disconnected, j::o(vec![]))));
        }
        let mut s = lock(&self.ctl.snap);
        s.online = false;
        drop(s);
        self.ctl.gone.store(true, Ordering::SeqCst);
    }
}

impl Brain for SvcBrain {
    fn tick(&mut self, bot: &mut Bot, _at: At, _ticked: bool) -> bool {
        if self.ctl.quit.load(Ordering::SeqCst) || bot.is_closed() {
            self.leave();
            return true;
        }
        // mineflayer's physicsTick: the step ran the physics (the action layer's clock)
        if bot.stats.stepped > self.seen_steps {
            self.seen_steps = bot.stats.stepped;
            if let Some((_, t)) = self.task.as_mut() {
                t.physics_tick(bot);
            }
        }
        false
    }

    fn after(&mut self, bot: &mut Bot, at: At, _ticked: bool) {
        let orders = std::mem::take(&mut *lock(&self.ctl.orders));
        for o in orders {
            self.start(bot, o);
        }
        // the JS resumes a command after the tick's position update and after each batch of packets: one resume per pass, with the
        // event-loop turns it asks for
        if let Some((_, t)) = self.task.as_mut() {
            t.run_turns(bot, 64);
        }
        self.finish_if_done();
        self.snapshot(bot, at);
    }
}

/// The mirror's form of a snapshot (docs/proposed/bot-rust/service.md section 5: what remote.js's bot object reads).
pub fn snap_json(name: &str, state: &str, s: &Snap) -> Json {
    let n = |v: Option<f64>| v.map_or(Json::Null, j::n);
    let p3 = |p: [f64; 3]| j::a(vec![j::n(p[0]), j::n(p[1]), j::n(p[2])]);
    j::o(vec![
        ("name", j::s(name)),
        ("state", j::s(state)),
        ("alive", j::b(s.alive)),
        ("pos", p3(s.pos)),
        ("vel", p3(s.vel)),
        ("yaw", j::n(s.yaw)),
        ("pitch", j::n(s.pitch)),
        ("onGround", j::b(s.on_ground)),
        ("health", n(s.health)),
        ("food", n(s.food)),
        ("foodSaturation", n(s.saturation)),
        ("dim", s.dim.as_deref().map_or(Json::Null, j::s)),
        ("dimension", j::s(&dim_of(s.dim.as_deref()))),
        ("gameMode", s.game_mode.as_deref().map_or(Json::Null, j::s)),
        ("minY", s.min_y.map_or(Json::Null, |v| j::i(v.into()))),
        ("height", s.height.map_or(Json::Null, |v| j::i(v.into()))),
        ("age", n(s.age)),
        ("timeOfDay", n(s.time_of_day)),
        (
            "quickBar",
            s.quick_bar.map_or(Json::Null, |v| j::i(v.into())),
        ),
        (
            "items",
            j::a(
                s.items
                    .iter()
                    .map(|(slot, name, count, dmg, max)| {
                        j::a(vec![
                            j::i(*slot),
                            j::s(name),
                            j::i(*count),
                            j::i(*dmg),
                            max.map_or(Json::Null, |m| j::i(m.into())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("ticks", j::i(s.ticks as i64)),
        ("deaths", j::i(s.deaths as i64)),
    ])
}
