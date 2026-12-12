//! Port of src/build/drive.js (docs/proposed/bot-rust/build-crews.md): one SURVIVAL bot of the crew. It fetches what it needs from the
//! materials containers (shulker boxes unpacked by hand), claims a stance and the tasks it can do from there, walks (or pillars, bridges,
//! digs) to it, does them with a vanilla client's inputs, reads every cell back and reports. Nothing is made from nothing.
//!
//! Layout (each file keeps the JS functions of one part, statement by statement):
//! - this file: the constants, the crew's shared state ([`Crew`]: the job, the drive's own job fields [`DriveShared`], the pool, the item
//!   watch, the pauses, the depot), one bot's context ([`Dx`]) and its cancel tokens ([`Tok`]: JS `within(cancel, ms)`);
//! - `pure`: the functions that read only what they are given (holds' rules, closesIn / shutsInAt, underBody, needsFor, materials,
//!   outOfStock, keepRubble, pickBoxSpot's order, touchesShape ...), the L3 fixtures run them against the JS;
//! - `bot`: the bot as the drive reads it (world.js `seen`, `bot.blockAt`, `bot.players`, the pack, chat);
//! - `hooks`: `rules(job, bot)` as the mover's [`crate::build::mover::MoverHooks`], and the mover as supply's / pool's `Walker`;
//! - `jobbot`: the job's view of the bot ([`crate::build::job::JobBot`]);
//! - `work`, `temps`, `out`, `spawn`, `trips`, `ground`: the JS functions of those parts; `run`: `drive` / `drive0`, the loop;
//! - `feed`: the JS event handlers as explicit feeds from the bot's client, run before every poll of the drive (the [`feed::Pumped`]
//!   future): block updates, deaths, item entities, the 1 s sampler, the 15 s stall watch, the cancel tokens.
//!
//! Ownership: the crew shares one `Arc<Mutex<BuildJob>>` and one [`Crew`]; no lock of the crew is held across an await. Lock order, where
//! two are held at once: job, then `ds`, then the others. Other bots are read through their published snapshots ([`Snap`], refreshed by
//! their pumps), never through their `Io` (a task holds its bot only while it is polled).

#![allow(
    // `!(x > 0)` is the JS test (undefined and NaN read as false): kept as written
    clippy::neg_cmp_op_on_partial_ord,
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::collapsible_if,
    clippy::manual_range_contains,
    clippy::unnecessary_sort_by,
    clippy::misnamed_getters
)]

pub mod bot;
pub mod column;
pub mod feed;
pub mod ground;
pub mod hooks;
pub mod jobbot;
pub mod out;
pub mod pure;
pub mod run;
pub mod spawn;
pub mod temps;
pub mod trips;
pub mod work;

use crate::build::items::{ItemWatch, SiteBox};
use crate::build::job::BuildJob;
use crate::build::ledger::Cell;
use crate::build::pauses::Pauses;
use crate::build::pool::{self, Pool};
use crate::build::recover::Recover;
use crate::build::supply::{self, Site, Stack};
use crate::client::inv::Item;
use crate::proto::json::Json;
use crate::skills::exec::Io;
use crate::skills::options::Rules;
use crate::skills::runner::Cancel;
use crate::work::js;
use crate::work::ordmap::{Counts, OrdMap};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

/// `COST_LAVA`: escapes and evacuations may pass beside lava (never into it) at this cost per cell.
pub const COST_LAVA: f64 = 60.0;
/// `EVACUATE_MS`
pub const EVACUATE_MS: f64 = 240000.0;
/// `LEAVE_MS`: the release when a bot leaves the crew alive.
pub const LEAVE_MS: f64 = 30000.0;
/// `CLOSE_CELLS`
pub const CLOSE_CELLS: usize = 3000;
/// `SPAWN_BED`
pub const SPAWN_BED: &str = "red_bed";
/// `RUBBLE`: the box's own rubble a water countermeasure becomes at the job's end.
pub const RUBBLE: [&str; 14] = [
    "cobblestone",
    "cobbled_deepslate",
    "dirt",
    "netherrack",
    "stone",
    "andesite",
    "diorite",
    "granite",
    "tuff",
    "deepslate",
    "blackstone",
    "basalt",
    "end_stone",
    "sandstone",
];

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok()
}
/// `PIT_STALL_MS = Number(process.env.BUILD_PIT_STALL_MIN || 15) * 60000`
pub fn pit_stall_ms() -> f64 {
    js::number_or(env("BUILD_PIT_STALL_MIN").as_deref(), 15.0) * 60000.0
}
/// `SUPPLY_PAR = Math.max(1, Number(process.env.BUILD_SUPPLY_PAR || 2))` (NaN stays NaN, as Math.max)
pub fn supply_par() -> f64 {
    aipcore::jsmath::max(1.0, js::number_or(env("BUILD_SUPPLY_PAR").as_deref(), 2.0))
}
/// `PEER = process.env.BUILD_PEER !== '0'`
pub fn peer() -> bool {
    env("BUILD_PEER").as_deref() != Some("0")
}
/// `process.env.BUILD_CHAT === '0'` switches the chat off.
pub fn chat_off() -> bool {
    env("BUILD_CHAT").as_deref() == Some("0")
}
/// `process.env.BUILD_RUNS !== '0'`
pub fn runs_on() -> bool {
    env("BUILD_RUNS").as_deref() != Some("0")
}
/// `process.env.BUILD_TRACE` (truthy)
pub fn trace_on() -> bool {
    env("BUILD_TRACE").is_some_and(|v| !v.is_empty())
}

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// A crew member as the others read it (`bot.entity`, its pack): published by its pump.
#[derive(Clone, Debug, Default)]
pub struct Snap {
    /// `!!bot.entity`
    pub entity: bool,
    pub pos: [f64; 3],
    pub in_water: bool,
    pub feet: [i32; 3],
    pub pack: Vec<Stack>,
    /// `bot.inventory.items()` (for recover.js getBack: the tools and their enchantments)
    pub items: Vec<Item>,
}

/// `job.gate`: the bots at the supply and those waiting for a turn (name -> since). The turn is per chest (`at`: the chest each bot
/// waits for or is in), so a crew spread over a row of chests is not held to `BUILD_SUPPLY_PAR` bots in all.
#[derive(Clone, Debug, Default)]
pub struct Gate {
    /// a JS Set: insertion order
    pub inside: Vec<String>,
    pub wait: OrdMap<String, f64>,
    pub at: std::collections::HashMap<String, Cell>,
}
impl Gate {
    pub fn add(&mut self, n: &str) {
        if !self.inside.iter().any(|x| x == n) {
            self.inside.push(n.to_string());
        }
    }
    pub fn delete(&mut self, n: &str) {
        self.inside.retain(|x| x != n);
        self.at.remove(n);
    }
    /// The bots inside at chest `c`.
    pub fn inside_at(&self, c: Cell) -> Vec<String> {
        self.inside
            .iter()
            .filter(|n| self.at.get(*n) == Some(&c))
            .cloned()
            .collect()
    }
}

/// One of `job.drops`: a dead crew member's pack where it fell.
#[derive(Clone, Debug, PartialEq)]
pub struct DropRec {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub at: f64,
    pub by: String,
    pub items: Counts,
    pub n: f64,
    pub claimed: Option<String>,
    pub done: bool,
}

/// The pit phase's watch (`P.watch`, `P.seen`, `P.ends`): the drive's fields of the job's pit phase.
#[derive(Clone, Debug, Default)]
pub struct PitWatch {
    pub on: bool,
    pub seen_done: f64,
    pub seen_at: f64,
    pub ends: f64,
    /// the round the watch belongs to (`job.pitRounds` when it started)
    pub round: u32,
}

/// The JS job's fields that only drive.js adds and reads (the `BuildJob` port keeps the job's own; `routes`, `columns`, `depot`, `sites`,
/// `anchorAt` live in the job's facts, where the planner's rules read them).
#[derive(Default)]
pub struct DriveShared {
    /// `job.sites` with their last read (`holdsAll`)
    pub sites: Vec<Site>,
    pub gate: Gate,
    pub out_of: OrdMap<String, f64>,
    pub pocket_back: OrdMap<String, f64>,
    /// `job.outOf` exists (set once by the first trip that marked an item out)
    pub out_of_ever: bool,
    pub progress_at: OrdMap<String, f64>,
    pub no_path: OrdMap<String, f64>,
    pub drops: Vec<DropRec>,
    pub told: OrdMap<String, (String, f64)>,
    pub bed_at: Option<Cell>,
    pub anchor_busy: Option<String>,
    pub anchor_fails: f64,
    pub bed_fails: f64,
    pub spawn_set: Vec<String>,
    pub anchor_try: OrdMap<String, f64>,
    pub recharge_at: f64,
    pub surf_at: OrdMap<String, f64>,
    pub dims: OrdMap<String, String>,
    /// `job.supplyTried` (a Set: insertion order)
    pub supply_tried: Vec<String>,
    /// `job.supplyReading`: a bot reads the supply now
    pub supply_reading: Option<String>,
    pub no_fetch_at: f64,
    pub edge_at: f64,
    pub full_log: f64,
    pub last_trip: OrdMap<String, f64>,
    pub quarry_at: OrdMap<String, f64>,
    pub ground_at: OrdMap<String, f64>,
    pub hand_at: OrdMap<String, f64>,
    pub toss_at: OrdMap<String, f64>,
    pub mat_at: f64,
    pub stock_at: f64,
    pub no_item: OrdMap<String, OrdMap<String, f64>>,
    pub packs: OrdMap<String, Counts>,
    pub guard_stops: OrdMap<String, f64>,
    pub guard_min: OrdMap<String, (f64, f64)>,
    pub claim_why: Counts,
    pub claim_why_at: f64,
    pub claim_tasks: f64,
    pub claim_tasks_n: f64,
    pub unreg: OrdMap<String, f64>,
    /// (TASK-092, A2) the temporary block each sweeping bot is going for: no two bots go for the same one
    pub sweeping: OrdMap<String, Cell>,
    pub spot_res: OrdMap<String, (String, f64)>,
    pub repacking: Option<String>,
    pub in_pit: Vec<String>,
    pub pit: PitWatch,
    /// `W.claims` / `r.tries` of the item watch (recoverGround)
    pub ground_claims: OrdMap<String, (String, f64)>,
    pub ground_tries: OrdMap<String, f64>,
    /// `W.refAt`
    pub w_ref_at: f64,
    /// the log counters (`job.clearLog`, `bedLog`, `contentsLog`, `leftLog`, `groundLog`, `_machineLog`)
    pub clear_log: f64,
    pub bed_log: f64,
    pub contents_log: f64,
    pub left_log: f64,
    pub ground_log: f64,
    pub machine_log: f64,
    /// `job._machineSeen`
    pub machine_seen: OrdMap<String, f64>,
    /// `job.ledger.n.shapes`, `n.shapesLate`, `n.converted` (the ledger's totals hold the job's own counts; these three are the drive's)
    pub ledger_shapes: Counts,
    pub ledger_shapes_late: Counts,
    pub ledger_converted: f64,
    /// each running drive's cancel tokens (the mover's walks for supply and pool register theirs here)
    pub toks: OrdMap<String, Toks>,
    /// the target's scaffolding columns (TASK-090, [`column`]), the bot raising one now, and columns that failed until a time
    pub columns: Option<Vec<column::Column>>,
    pub column_by: Option<String>,
    pub column_fail: OrdMap<String, f64>,
}

/// The bot made progress now (drive.js `job.progressAt[name] = Date.now()`).
pub fn progress_now(dx: &Dx) {
    let now = dx.now();
    dx.crew.ds().progress_at.set(dx.name.clone(), now);
}

/// The crew of one build: everything its bots share.
pub struct Crew {
    pub job: Arc<Mutex<BuildJob>>,
    pub ds: Mutex<DriveShared>,
    /// `job.pool` (BUILD_PEER=0: none)
    pub pool: Option<pool::Shared>,
    /// `job.itemWatch`
    pub watch: Mutex<ItemWatch>,
    pub pauses: Option<Arc<Mutex<Pauses>>>,
    /// `job.depot`
    pub depot: supply::Depot,
    /// `job.boxLocks`
    pub box_locks: supply::Locks,
    /// the members' last snapshots (name -> snapshot)
    pub snaps: Mutex<OrdMap<String, Snap>>,
    /// the crew's one reading of block updates (feed.rs)
    pub blocks: Mutex<feed::BlockWatch>,
    pub recover: Arc<Recover>,
    /// `job.t.items` (the names)
    pub items: HashSet<String>,
    /// `TB.only()`: the operator's only temporary blocks (test worlds), else empty
    pub temp_only: Vec<String>,
    pub log: Log,
}

pub(crate) fn lk<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Crew {
    /// A crew over a job: the pool when BUILD_PEER is not 0, the item watch over the job's box and items.
    pub fn new(
        job: BuildJob,
        pauses: Option<Arc<Mutex<Pauses>>>,
        recover: Arc<Recover>,
    ) -> Arc<Crew> {
        let log = job.log.clone();
        let now = job.now.clone();
        let items: HashSet<String> = job.t.items.iter().map(|(k, _)| k.clone()).collect();
        let b = &job.t;
        let sb = SiteBox {
            x: f64::from(b.bx[0]),
            y: f64::from(b.bx[1]),
            z: f64::from(b.bx[2]),
            sx: f64::from(b.size[0]),
            sy: f64::from(b.size[1]),
            sz: f64::from(b.size[2]),
        };
        let watch = ItemWatch::new(Some(sb), items.clone(), now.clone(), log.clone());
        let temp_only = job.temp_only.clone();
        Arc::new(Crew {
            pool: peer().then(|| Arc::new(Mutex::new(Pool::new(now)))),
            job: Arc::new(Mutex::new(job)),
            ds: Mutex::new(DriveShared::default()),
            watch: Mutex::new(watch),
            pauses,
            depot: Arc::new(Mutex::new(Vec::new())),
            box_locks: Arc::new(Mutex::new(Default::default())),
            snaps: Mutex::new(OrdMap::new()),
            blocks: Mutex::new(feed::BlockWatch::default()),
            recover,
            items,
            temp_only,
            log,
        })
    }
    pub fn job(&self) -> MutexGuard<'_, BuildJob> {
        lk(&self.job)
    }
    pub fn ds(&self) -> MutexGuard<'_, DriveShared> {
        lk(&self.ds)
    }
    pub fn say(&self, m: &str) {
        (self.log)(m)
    }
    /// `job.t.items.has(n)`
    pub fn builds_with(&self, n: &str) -> bool {
        self.items.contains(n)
    }
    /// `tempKinds()`: the operator's only temporary blocks (test worlds), else the supply's list.
    pub fn temp_kinds(&self) -> Vec<String> {
        if self.temp_only.is_empty() {
            supply::TEMPS.iter().map(|s| s.to_string()).collect()
        } else {
            self.temp_only.clone()
        }
    }
    /// `job.depot` as the planner's rules read it.
    pub fn depot_facts(&self) -> Vec<crate::build::facts::Depot> {
        lk(&self.depot)
            .iter()
            .map(|b| {
                let b = lk(b);
                crate::build::facts::Depot {
                    x: b.x,
                    y: b.y,
                    z: b.z,
                    fx: b.fx.unwrap_or(0),
                    fy: b.fy.unwrap_or(1),
                    fz: b.fz.unwrap_or(0),
                }
            })
            .collect()
    }
}

/// `(stats[top] || (stats[top] = {}))[k] += n` on a job stat object.
pub fn stat_bump(job: &mut BuildJob, top: &str, k: &str, n: f64) {
    let mut o = match job.stats.get(&top.to_string()) {
        Some(Json::Obj(v)) => v.clone(),
        _ => Vec::new(),
    };
    match o.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = Json::Num(e.1.num().unwrap_or(0.0) + n),
        None => o.push((k.to_string(), Json::Num(n))),
    }
    job.stats.set(top.to_string(), Json::Obj(o));
}
/// `job.stats[k] = v`
pub fn stat_set(job: &mut BuildJob, k: &str, v: Json) {
    job.stats.set(k.to_string(), v);
}
/// `job.stats[k] = (job.stats[k] || 0) + n`
pub fn stat_add(job: &mut BuildJob, k: &str, n: f64) {
    let v = job.stat(k);
    job.stats.set(k.to_string(), Json::Num(v + n));
}
/// `job.time[k] += ms`
pub fn time_add(job: &mut BuildJob, k: &str, ms: f64) {
    let v = job.time.get(&k.to_string()).copied().unwrap_or(0.0);
    job.time.set(k.to_string(), v + ms);
}

/// A cancel token: JS `{ get cancelled() { return cancel.cancelled || Date.now() > end } }` (or any other check). `c` is set by the
/// drive's pump before every poll when the check holds (the mover reads `c`); [`Tok::is`] asks the check itself.
#[derive(Clone)]
pub struct Tok {
    pub c: Cancel,
    f: Arc<dyn Fn(f64) -> bool + Send + Sync>,
}
impl Tok {
    /// The check now (`now`: the bot's Date.now); sets the flag when it holds.
    pub fn is(&self, now: f64) -> bool {
        if self.c.is_set() {
            return true;
        }
        if (self.f)(now) {
            self.c.cancel();
            return true;
        }
        false
    }
    /// A token that is the drive's own cancel.
    pub fn of(c: &Cancel) -> Tok {
        let c2 = c.clone();
        Tok {
            c: c.clone(),
            f: Arc::new(move |_| c2.is_set()),
        }
    }
}

/// The open tokens of one bot (the pump sets their flags).
pub type Toks = Arc<Mutex<Vec<Tok>>>;

/// One bot of the crew as its drive runs it.
#[derive(Clone)]
pub struct Dx {
    pub name: String,
    pub io: Arc<Io>,
    pub crew: Arc<Crew>,
    pub rules: Arc<Rules>,
    pub hands: supply::Hands,
    /// the drive's `cancel`
    pub cancel: Tok,
    pub toks: Toks,
    pub fs: Arc<Mutex<feed::FeedState>>,
}

impl Dx {
    /// `Date.now()`: the bot's wall clock.
    pub fn now(&self) -> f64 {
        self.io.bot().act.at.wall
    }
    pub fn say(&self, m: &str) {
        self.crew.say(m)
    }
    /// `within(cancel, ms)`: a token cancelled with `parent` or `ms` from now.
    pub fn within(&self, parent: &Tok, ms: f64) -> Tok {
        let end = self.now() + ms;
        let p = parent.clone();
        let t = Tok {
            c: Cancel::default(),
            f: Arc::new(move |now| p.is(now) || now > end),
        };
        lk(&self.toks).push(t.clone());
        t
    }
    /// A token over any check (supply's and pool's cancel closures).
    pub fn tok_fn(&self, f: Arc<dyn Fn() -> bool + Send + Sync>) -> Tok {
        let t = Tok {
            c: Cancel::default(),
            f: Arc::new(move |_| f()),
        };
        lk(&self.toks).push(t.clone());
        t
    }
    /// A token as supply's `CancelFn`.
    pub fn cancel_fn(&self, t: &Tok) -> supply::CancelFn {
        let (t, io) = (t.clone(), self.io.clone());
        Arc::new(move || {
            let now = io.bot().act.at.wall;
            t.is(now)
        })
    }
    /// `cancel.cancelled` of a token now.
    pub fn is(&self, t: &Tok) -> bool {
        let now = self.now();
        t.is(now)
    }
    /// pauses.js `sleep(ms, label)` on the bot's clock.
    pub async fn sleep(&self, ms: f64, label: &str) {
        self.hands.sleep(ms, label).await;
    }
    /// `PZ.within(label, ...)`'s begin (end with [`Dx::within_end`]).
    pub fn pz_begin(&self, label: &str) -> Option<crate::build::pauses::Within> {
        self.hands.within_begin(label)
    }
    pub fn pz_end(&self, w: Option<crate::build::pauses::Within>) {
        self.hands.within_end(w)
    }
    /// `PZ.sync(label, fn)`'s begin / end.
    pub fn pz_sync<T>(&self, label: &str, f: impl FnOnce() -> T) -> T {
        let tok = self
            .crew
            .pauses
            .as_ref()
            .map(|p| lk(p).sync_begin(Some(&self.name), label));
        let r = f();
        if let (Some(p), Some(t)) = (self.crew.pauses.as_ref(), tok) {
            lk(p).sync_end(t);
        }
        r
    }
    /// `PZ.failed(why)`
    pub fn pz_failed(&self, why: &str) {
        if let Some(p) = &self.crew.pauses {
            lk(p).failed(Some(&self.name), Some(why));
        }
    }
    /// `PZ.setSub(label)`
    pub fn pz_sub(&self, label: Option<&str>) {
        if let Some(p) = &self.crew.pauses {
            lk(p).set_sub(Some(&self.name), label);
        }
    }
}

/// `key(x, y, z)`
pub fn key(x: i32, y: i32, z: i32) -> String {
    format!("{x},{y},{z}")
}
