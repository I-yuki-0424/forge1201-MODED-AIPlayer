//! Port of src/build/pool.js: the crew's shared pool of materials, the chest and every bot's pack together. What a bot carries beyond what
//! the cells near it need is the crew's: a bot whose ready work waits for an item asks the colleague that can spare it and is nearest, walks
//! up to it, and the colleague throws the items over (a vanilla toss; the pickup is the server's). Owner 2026-11-24 instruction 1.
//!
//! One request at a time per bot and per giver. A request: `{ id, from, to, items, at, state: coming | tossed | done | failed, why, got }`,
//! shared by reference between the asker's `ask` and the giver's `hold` / `serve` ([`ReqRef`]).
//!
//! Pure bookkeeping (exact, L3): [`Pool`] (join, leave, keeps, spare, can_spare, busy, offers, open, close, for_giver, status), [`room`],
//! [`near`]. What the JS read from the bots (`this.bots`: positions, packs, water) and from the job (tasks, claims, parked, records, the
//! gate) comes through [`PoolBots`] and [`PoolJob`]; the movers through [`Walker`]. The driving parts ([`serve`], [`hold`], [`ask`],
//! [`throw_out`]) are async fns over the bot's [`Hands`], kept statement by statement; the pool is shared as `Arc<Mutex<Pool>>`, never
//! locked across an await.

use crate::build::items::ItemWatch;
use crate::build::ledger::Clock;
use crate::build::supply::{
    carried, free_slots, get, stack_of, CancelFn, Goal, GotoOpts, Hands, Stack, View, Walker,
};
use crate::build::task::{Kind, Task};
use crate::proto::json::Json;
use crate::work::js::{hypot, num_str};
use crate::work::ordmap::{bump, Counts, OrdMap};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The cells whose items a bot keeps for itself.
pub const NEAR_XZ: i32 = 12;
pub const NEAR_Y: i32 = 8;
/// The giver throws when the asker stands this far from it (horizontally, about level).
pub const REACH: [f64; 2] = [1.8, 3.3];
/// A request not served in this time is dropped (the asker goes to the chest).
pub const TTL: f64 = 120000.0;
/// No colleague further than this is asked.
pub const MAX_DIST: f64 = 48.0;

fn lk<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn js_round(x: f64) -> f64 {
    crate::skills::runner::js_round(x)
}

/// `JSON.stringify` of a counts object.
pub fn counts_json(c: &Counts) -> Json {
    Json::Obj(c.iter().map(|(k, v)| (k.clone(), Json::Num(*v))).collect())
}

/// One bot as the pool reads it (`bot.entity` and its pack).
#[derive(Clone, Debug, PartialEq)]
pub struct BotSnap {
    pub pos: [f64; 3],
    pub in_water: bool,
    /// move.js `feet(bot)`
    pub feet: [i32; 3],
    pub pack: Vec<Stack>,
}

/// The crew's bots as the pool reads them: None when the bot has no entity (`!bot.entity`). Only joined names are asked.
pub trait PoolBots {
    fn snap(&self, name: &str) -> Option<BotSnap>;
}

/// The job as the pool reads it (src/build/job.js).
pub trait PoolJob {
    /// `for (const tk of job.tasks.values())`
    fn each_task(&self, f: &mut dyn FnMut(&Task));
    /// `job.parked.has(k)`
    fn parked(&self, k: &str) -> bool;
    /// `job.noStance.get(k)`
    fn no_stance(&self, k: &str) -> Option<f64>;
    /// `job.claims.get(k) === name`
    fn claimed_by(&self, k: &str, name: &str) -> bool;
    /// `job._addNeeds(need, tk)`
    fn add_needs(&self, need: &mut Counts, tk: &Task);
    /// `job.record(name)`: the last of its `ok` times (None: none)
    fn last_ok(&self, name: &str) -> Option<f64>;
    /// `job.t.items.has(it)`
    fn builds_with(&self, it: &str) -> bool;
    /// `job.gate && job.gate.inside.has(n)`
    fn in_gate(&self, name: &str) -> bool;
    /// `job.log(m)`
    fn log(&self, m: &str);
}

/// A request's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReqState {
    Coming,
    Tossed,
    Done,
    Failed,
}
impl ReqState {
    pub fn name(self) -> &'static str {
        match self {
            ReqState::Coming => "coming",
            ReqState::Tossed => "tossed",
            ReqState::Done => "done",
            ReqState::Failed => "failed",
        }
    }
}

/// A request (the JS object's fields; those the JS adds later are None / 0 until set).
#[derive(Clone, Debug, PartialEq)]
pub struct Req {
    pub id: u64,
    pub from: String,
    pub to: String,
    pub items: Counts,
    pub at: f64,
    pub state: ReqState,
    pub why: Option<String>,
    pub got: Counts,
    pub end: Option<f64>,
    /// why the giver held back: reason -> times
    pub declined: Option<Counts>,
    pub no_floor: f64,
    pub ready_at: Option<f64>,
    pub blocked: bool,
    pub fetching: bool,
    pub sent: Option<Counts>,
    pub toss_at: Option<f64>,
    pub toss_from: Option<[f64; 3]>,
}
pub type ReqRef = Arc<Mutex<Req>>;

/// `this.stats`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub asked: f64,
    pub served: f64,
    pub items: f64,
    pub failed: f64,
    pub ms: f64,
    pub declined: Option<Counts>,
    pub taken_back: Option<f64>,
}

/// An offer: `{ to, items, amount, dist, score }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub to: String,
    pub items: Counts,
    pub amount: f64,
    pub dist: f64,
    pub score: f64,
}

pub struct Pool {
    now: Clock,
    /// the joined bots, in join order (`this.bots`)
    pub bots: OrdMap<String, ()>,
    pub reqs: OrdMap<u64, ReqRef>,
    pub seq: u64,
    /// name -> (at, need)
    pub cache: HashMap<String, (f64, Counts)>,
    pub stats: Stats,
}

impl Pool {
    pub fn new(now: Clock) -> Pool {
        Pool {
            now,
            bots: OrdMap::new(),
            reqs: OrdMap::new(),
            seq: 0,
            cache: HashMap::new(),
            stats: Stats::default(),
        }
    }
    fn t(&self) -> f64 {
        (self.now)()
    }
    /// `join(name, bot, mv)` (the mover is the bot's own; serve and hold get it from their caller).
    pub fn join(&mut self, name: &str) {
        self.bots.set(name.to_string(), ());
    }
    pub fn leave(&mut self, name: &str, job: &dyn PoolJob) {
        self.bots.delete(&name.to_string());
        let rs: Vec<ReqRef> = self.reqs.values().cloned().collect();
        for r in rs {
            let hit = {
                let q = lk(&r);
                q.from == name || q.to == name
            };
            if hit {
                self.close(&r, ReqState::Failed, &format!("{name} left"), job);
            }
        }
    }

    /// What `name` keeps for itself: the items of the place tasks near it and of the tasks it has claimed, at most every 5 s.
    pub fn keeps(&mut self, name: &str, job: &dyn PoolJob, bots: &dyn PoolBots) -> Counts {
        let now = self.t();
        if let Some((at, need)) = self.cache.get(name) {
            if now - at < 5000.0 {
                return need.clone();
            }
        }
        let mut need = Counts::new();
        let snap = if self.bots.has(&name.to_string()) {
            bots.snap(name)
        } else {
            None
        };
        if let Some(b) = snap {
            let me = b.feet;
            // the cells near it only while it is placing (a success in the last minute) (b081ai2)
            let active = job.last_ok(name).unwrap_or(0.0) > now - 60000.0;
            job.each_task(&mut |tk: &Task| {
                // (not for parked cells or cells that found no stance, ha28 w1)
                if tk.kind != Kind::Place
                    || job.parked(&tk.k)
                    || now - job.no_stance(&tk.k).unwrap_or(now) > 15000.0
                {
                    return;
                }
                let mine = job.claimed_by(&tk.k, name);
                if !mine
                    && (!active
                        || (tk.x - me[0]).abs() > NEAR_XZ
                        || (tk.z - me[2]).abs() > NEAR_XZ
                        || (tk.y - me[1]).abs() > NEAR_Y)
                {
                    return;
                }
                job.add_needs(&mut need, tk);
            });
        }
        self.cache.insert(name.to_string(), (now, need.clone()));
        need
    }
    /// What `name` can give of item `it` now: carried beyond what it keeps. Never tools, shulker boxes or the crew's temporary blocks.
    pub fn spare(&mut self, name: &str, it: &str, job: &dyn PoolJob, bots: &dyn PoolBots) -> f64 {
        let snap = if self.bots.has(&name.to_string()) {
            bots.snap(name)
        } else {
            None
        };
        let Some(b) = snap else {
            return 0.0;
        };
        if crate::build::supply::is_tool(it)
            || crate::build::supply::is_shulker(it)
            || (crate::build::supply::TEMPS.contains(&it) && !job.builds_with(it))
        {
            return 0.0;
        }
        let have = get(&carried(&b.pack), it);
        let keep = get(&self.keeps(name, job, bots), it);
        (have - keep).max(0.0)
    }
    /// Can any colleague of `name` spare item `it`?
    pub fn can_spare(
        &mut self,
        name: &str,
        it: &str,
        job: &dyn PoolJob,
        bots: &dyn PoolBots,
    ) -> bool {
        let names: Vec<String> = self.bots.keys().cloned().collect();
        for n in names {
            if n != name && self.spare(&n, it, job, bots) > 0.0 {
                return true;
            }
        }
        false
    }
    /// The open request `name` is in (as giver or asker), or None.
    pub fn busy(&self, name: &str) -> Option<ReqRef> {
        self.reqs
            .values()
            .find(|r| {
                let q = lk(r);
                (q.to == name || q.from == name)
                    && matches!(q.state, ReqState::Coming | ReqState::Tossed)
            })
            .cloned()
    }

    /// The colleagues to ask for `need`: the most of it spared, nearest (a climb counts double), within MAX_DIST, not busy, on its feet
    /// and out of water. Best first.
    pub fn offers(
        &mut self,
        name: &str,
        need: &Counts,
        job: &dyn PoolJob,
        bots: &dyn PoolBots,
    ) -> Vec<Offer> {
        let me = if self.bots.has(&name.to_string()) {
            bots.snap(name)
        } else {
            None
        };
        let Some(me) = me else {
            return Vec::new();
        };
        let p = me.pos;
        let mut out: Vec<Offer> = Vec::new();
        let names: Vec<String> = self.bots.keys().cloned().collect();
        for n in names {
            if n == name {
                continue;
            }
            let Some(b) = bots.snap(&n) else {
                continue;
            };
            if self.busy(&n).is_some() || b.in_water || job.in_gate(&n) {
                continue;
            }
            let q = b.pos;
            let dist = hypot(q[0] - p[0], q[2] - p[2]) + (q[1] - p[1]).abs() * 2.0;
            if dist > MAX_DIST {
                continue;
            }
            let mut items = Counts::new();
            let mut amount = 0.0;
            for (it, want) in need {
                let s = want.min(self.spare(&n, it, job, bots));
                if s > 0.0 {
                    bump(&mut items, it, s);
                    amount += s;
                }
            }
            if amount > 0.0 {
                out.push(Offer {
                    to: n.clone(),
                    items,
                    amount,
                    dist,
                    score: amount / (1.0 + dist / 12.0),
                });
            }
        }
        out.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    pub fn open(&mut self, from: &str, to: &str, items: Counts) -> ReqRef {
        self.seq += 1;
        let r = Arc::new(Mutex::new(Req {
            id: self.seq,
            from: from.to_string(),
            to: to.to_string(),
            items,
            at: self.t(),
            state: ReqState::Coming,
            why: None,
            got: Counts::new(),
            end: None,
            declined: None,
            no_floor: 0.0,
            ready_at: None,
            blocked: false,
            fetching: false,
            sent: None,
            toss_at: None,
            toss_from: None,
        }));
        self.reqs.set(self.seq, r.clone());
        self.stats.asked += 1.0;
        r
    }
    pub fn close(&mut self, r: &ReqRef, state: ReqState, why: &str, job: &dyn PoolJob) {
        let now = self.t();
        let mut q = lk(r);
        if matches!(q.state, ReqState::Done | ReqState::Failed) {
            return;
        }
        q.state = state;
        q.why = Some(why.to_string());
        q.end = Some(now);
        if state == ReqState::Done {
            self.stats.served += 1.0;
            self.stats.items += q.got.iter().fold(0.0, |a, (_, n)| a + n);
        } else {
            self.stats.failed += 1.0;
        }
        self.stats.ms += now - q.at;
        self.reqs.delete(&q.id);
        // (why the giver did not throw while the asker was there: b081y4)
        let mut why = why.to_string();
        if state == ReqState::Failed {
            if let Some(d) = &q.declined {
                why.push_str(&format!("; the giver held back: {}", counts_json(d)));
                let sd = self.stats.declined.get_or_insert_with(Counts::new);
                for (k, n) in d {
                    bump(sd, k, *n);
                }
            }
        }
        let w = if why.is_empty() {
            String::new()
        } else {
            format!(" ({why})")
        };
        let got = if q.got.is_empty() {
            String::new()
        } else {
            format!(", got {}", counts_json(&q.got))
        };
        job.log(&format!(
            "pool: {} <- {} {}: {}{w}{got} in {} s",
            q.from,
            q.to,
            counts_json(&q.items),
            state.name(),
            num_str(js_round((now - q.at) / 1000.0))
        ));
    }
    /// The request addressed to `name` that waits for its toss, or None (expired ones are dropped).
    pub fn for_giver(&mut self, name: &str, job: &dyn PoolJob) -> Option<ReqRef> {
        let rs: Vec<ReqRef> = self.reqs.values().cloned().collect();
        for r in rs {
            let (at, to, st) = {
                let q = lk(&r);
                (q.at, q.to.clone(), q.state)
            };
            if self.t() - at > TTL {
                self.close(&r, ReqState::Failed, "expired", job);
                continue;
            }
            if to == name && st == ReqState::Coming {
                return Some(r);
            }
        }
        None
    }
    /// `status()`: the stats and the open requests.
    pub fn status(&self) -> (Stats, usize) {
        (self.stats.clone(), self.reqs.len())
    }
}

/// How many of each item fit into a pack now, in the order given: its partial stacks topped up, then free slots (one kept free for what it
/// digs). `stack(name)`: the registry's stackSize.
pub fn room(pack: &[Stack], items: &Counts, stack: &dyn Fn(&str) -> Option<u32>) -> Counts {
    let mut free = (free_slots(pack) - 1.0).max(0.0);
    let mut out = Counts::new();
    for (it, n) in items {
        let st = stack_of(stack(it));
        let mut k = 0.0;
        for s in pack {
            if s.name == *it && s.count < st {
                k += st - s.count;
            }
        }
        k = n.min(k);
        while k < *n && free > 0.0 {
            k = n.min(k + st);
            free -= 1.0;
        }
        if k > 0.0 {
            out.push((it.clone(), k));
        }
    }
    out
}

/// A cell for the asker: two to three cells from the giver (horizontally), at about its height, nothing between them at the height the toss
/// flies, and a floor under it and under the cell beyond it (`floors`; the giver's own rule before it throws). Without a view: the distance
/// rule only.
pub fn near(gf: [i32; 3], view: Option<View>, floors: bool) -> Goal {
    Arc::new(move |x: i32, y: i32, z: i32| {
        let (dx, dz) = (f64::from(x - gf[0]), f64::from(z - gf[2]));
        let d = hypot(dx, dz);
        if !(2.0..=3.1).contains(&d) || (y - gf[1]).abs() > 1 {
            return false;
        }
        let Some(v) = &view else {
            return true;
        };
        let mx = js_round(f64::from(x + gf[0]) / 2.0) as i32;
        let mz = js_round(f64::from(z + gf[2]) / 2.0) as i32;
        if !v.free(mx, gf[1], mz) || !v.free(mx, gf[1] + 1, mz) {
            return false;
        }
        !floors
            || (v.stands(x, y - 1, z)
                && v.stands(
                    (f64::from(x) + 0.5 + dx / d).floor() as i32,
                    y - 1,
                    (f64::from(z) + 0.5 + dz / d).floor() as i32,
                ))
    })
}

// ---- the hand-over ---------------------------------------------------------------------------------------------------------------------

/// The crew's pool, shared by the drives.
pub type Shared = Arc<Mutex<Pool>>;

/// The job and the bots of the crew as the driving parts read them (both thread-safe).
pub struct Crew<'a> {
    pub job: &'a (dyn PoolJob + Sync),
    pub bots: &'a (dyn PoolBots + Sync),
    /// `job.itemWatch` (serve's take-back reads the stacks it put down to the giver's toss)
    pub watch: Option<&'a Mutex<ItemWatch>>,
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}
fn floor3(p: [f64; 3], up: f64) -> [i32; 3] {
    [
        p[0].floor() as i32,
        (p[1] + up).floor() as i32,
        p[2].floor() as i32,
    ]
}
fn declined(r: &ReqRef, why: &str) -> bool {
    let mut q = lk(r);
    bump(q.declined.get_or_insert_with(Counts::new), why, 1.0);
    false
}

/// The giver's side, called between its moves and tasks: when the asker stands within reach, it looks at the asker's feet and throws the
/// items (what it can still spare). Returns true when it threw something. `mv`: the giver's own mover (`this.movers.get(name)`).
pub async fn serve<W: Walker + ?Sized>(
    pool: &Shared,
    name: &str,
    h: &Hands,
    mv: Option<&mut W>,
    crew: &Crew<'_>,
) -> bool {
    let (job, bots) = (crew.job, crew.bots);
    let r = lk(pool).for_giver(name, job);
    let Some(r) = r else {
        return false;
    };
    let from = lk(&r).from.clone();
    let (me, asker) = {
        let p = lk(pool);
        let me = if p.bots.has(&name.to_string()) {
            bots.snap(name)
        } else {
            None
        };
        let asker = if p.bots.has(&from) {
            bots.snap(&from)
        } else {
            None
        };
        (me, asker)
    };
    let Some(me) = me else {
        lk(pool).close(&r, ReqState::Failed, "giver gone", job);
        return false;
    };
    let Some(asker) = asker else {
        lk(pool).close(&r, ReqState::Failed, "asker gone", job);
        return false;
    };
    // (`p` is the giver's position object of this moment: physics replaces bot.entity.position each tick)
    let (p, q) = (me.pos, asker.pos);
    {
        let d = hypot(q[0] - p[0], q[2] - p[2]);
        if d < REACH[0] {
            return declined(&r, "close");
        }
        if d > REACH[1] {
            return if d < 6.0 { declined(&r, "far") } else { false };
        }
        if (q[1] - p[1]).abs() > 1.2 {
            return declined(&r, "height");
        }
        // the toss lands at the asker's feet or a cell beyond: both floors solid, or it falls (b081w4)
        let solid = |x: f64, z: f64| {
            h.block_at([x.floor() as i32, q[1].floor() as i32 - 1, z.floor() as i32])
                .is_some_and(|b| b.1)
        };
        if !solid(q[0], q[2]) || !solid(q[0] + (q[0] - p[0]) / d, q[2] + (q[2] - p[2]) / d) {
            lk(&r).no_floor += 1.0;
            return declined(&r, "no floor");
        }
    }
    // a third bot beside the asker picks the toss up as soon as the asker (hb3): the giver waits a few seconds for it to pass
    let now = h.date_now();
    let ready = {
        let mut x = lk(&r);
        if x.ready_at.is_none_or(|t| t == 0.0) {
            x.ready_at = Some(now);
        }
        x.ready_at.unwrap_or(now)
    };
    if h.date_now() - ready < 8000.0 {
        let names: Vec<String> = lk(pool).bots.keys().cloned().collect();
        for n in names {
            if n == name || n == from {
                continue;
            }
            let Some(o) = bots.snap(&n) else {
                continue;
            };
            let w = o.pos;
            if hypot(w[0] - q[0], w[2] - q[2]) < 1.8 && (w[1] - q[1]).abs() < 2.0 {
                return declined(&r, "a third bot");
            }
        }
    }
    {
        let mut b = h.io.bot();
        for k in [
            crate::act::physics::Key::Forward,
            crate::act::physics::Key::Back,
            crate::act::physics::Key::Left,
            crate::act::physics::Key::Right,
            crate::act::physics::Key::Jump,
            crate::act::physics::Key::Sprint,
        ] {
            b.set_control(k, false);
        }
    }
    let eye = h.io.bot().act.body.eye_height;
    let e = [p[0], p[1] + if eye != 0.0 { eye } else { 1.62 }, p[2]];
    let t = [q[0], q[1] + 1.1, q[2]];
    {
        let yaw = crate::act::jsmath::atan2(-(t[0] - e[0]), -(t[2] - e[2]));
        let pitch = crate::act::jsmath::atan2(t[1] - e[1], hypot(t[0] - e[0], t[2] - e[2]));
        h.io.bot().look(yaw, pitch, true);
        h.sleep(120.0, "wait: hand-over").await;
    }
    // the toss's own item entities (they spawn as it is thrown): for taking it back when the asker does not get it
    let tap = h.listen();
    let c0 = h.carried();
    let a0 = carried(&asker.pack);
    // no more than the asker's pack takes now (b081u4)
    let fits = {
        let b = h.io.bot();
        let items = lk(&r).items.clone();
        room(&asker.pack, &items, &|n| {
            b.kit.reg.item_by_name(n).map(|d| d.stack_size)
        })
    };
    let mut sent = Counts::new();
    let items = lk(&r).items.clone();
    for (it, n0) in &items {
        let sp = {
            let mut p = lk(pool);
            p.spare(name, it, job, bots)
        };
        let n = n0.min(sp).min(get(&fits, it));
        if n <= 0.0 {
            continue;
        }
        match throw_out(h, it, n, sp).await {
            Ok(k) => {
                if k > 0.0 {
                    bump(&mut sent, it, k);
                }
            }
            Err(err) => job.log(&format!(
                "pool: {name} could not throw {} {it}: {err}",
                num_str(n)
            )),
        }
    }
    if sent.is_empty() {
        h.unlisten(tap);
        lk(pool).close(&r, ReqState::Failed, "nothing left to spare", job);
        return false;
    }
    h.sleep(150.0, "wait: hand-over").await;
    {
        let c1 = h.carried();
        let off: Vec<&str> = sent
            .iter()
            .filter(|(it, _)| get(&c0, it) - get(&c1, it) <= 0.0)
            .map(|(it, _)| it.as_str())
            .collect();
        if !off.is_empty() {
            job.log(&format!(
                "pool: {name}'s toss of {} left its pack unchanged",
                off.join(", ")
            ));
        }
    }
    let toss_at = h.date_now();
    {
        let mut x = lk(&r);
        x.state = ReqState::Tossed;
        x.sent = Some(sent.clone());
        x.toss_at = Some(toss_at);
        x.toss_from = Some(p);
    }
    // standing still until the asker has it: the server gives a thrown stack to whoever touches it after two seconds (hb7)
    let first = sent[0].0.clone();
    let asker_has = |bots: &dyn PoolBots| {
        bots.snap(&from)
            .map_or(0.0, |a| get(&carried(&a.pack), &first))
    };
    let a0f = get(&a0, &first);
    for _ in 0..18 {
        if asker_has(bots) > a0f {
            break;
        }
        h.sleep(200.0, "wait: hand-over").await;
    }
    h.sleep(400.0, "wait: hand-over").await;
    // the asker did not get it within a few seconds: the giver takes its throw back (walks onto each stack of it that still lies about)
    if asker_has(bots) <= a0f {
        let mine = |h: &Hands| -> Vec<(i64, [f64; 3])> {
            let mut out: Vec<(i64, [f64; 3])> = Vec::new();
            let spawned = h.tapped(tap);
            let ents = h.item_entities();
            let here = h.pos();
            for (id, pos) in &ents {
                if spawned.iter().any(|(i, _)| i == id) && dist3(*pos, p) < 7.0 {
                    out.push((*id, *pos));
                }
            }
            if let Some(w) = crew.watch {
                let w = lk(w);
                for q in w.recs.values() {
                    if q.fate.is_none()
                        && q.cause.cause == "toss"
                        && q.cause.by.as_deref() == Some(name)
                        && q.at >= toss_at - 6000.0
                    {
                        let id: i64 = q.id.parse().unwrap_or(i64::MIN);
                        let pos = ents
                            .iter()
                            .find(|e| e.0 == id)
                            .map(|e| e.1)
                            .or_else(|| q.ent.as_ref().map(|e| e.pos));
                        if let Some(pos) = pos {
                            if dist3(pos, here) < 10.0 {
                                match out.iter_mut().find(|e| e.0 == id) {
                                    Some(e) => e.1 = pos,
                                    None => out.push((id, pos)),
                                }
                            }
                        }
                    }
                }
            }
            out
        };
        let c2 = h.carried();
        if let Some(mv) = mv {
            for _ in 0..6 {
                let m = mine(h);
                if m.is_empty() {
                    break;
                }
                let here = h.pos();
                let mut m = m;
                m.sort_by(|a, b| {
                    dist3(a.1, here)
                        .partial_cmp(&dist3(b.1, here))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let c = floor3(m[0].1, 0.2);
                let goal: Goal =
                    Arc::new(move |x, y, z| x == c[0] && z == c[2] && (y - c[1]).abs() <= 1);
                let r = mv
                    .goto(
                        c,
                        GotoOpts {
                            goal: Some(goal),
                            max_nodes: Some(3000),
                            tries: Some(1),
                            ..GotoOpts::default()
                        },
                    )
                    .await;
                if r.is_err() {
                    break;
                }
                h.sleep(600.0, "wait: hand-over").await;
            }
        }
        let c3 = h.carried();
        let back = sent
            .iter()
            .fold(0.0, |a, (it, _)| a + (get(&c3, it) - get(&c2, it)).max(0.0));
        {
            let mut p = lk(pool);
            p.stats.taken_back = Some(p.stats.taken_back.unwrap_or(0.0) + back);
        }
        let left = mine(h).len();
        let lying = if left > 0 {
            format!(", {left} stacks still lying")
        } else {
            String::new()
        };
        job.log(&format!(
            "pool: {from} did not get {name}'s toss: {name} took {} back{lying}",
            num_str(back)
        ));
    }
    h.unlisten(tap);
    true
}

/// A giver asked for, waiting for its asker who is on the way and near (it does not walk off its cell meanwhile). At most `ms`.
pub async fn hold<W: Walker + ?Sized>(
    pool: &Shared,
    name: &str,
    h: &Hands,
    mut mv: Option<&mut W>,
    crew: &Crew<'_>,
    cancel: &CancelFn,
    ms: f64,
) -> Result<(), String> {
    let (job, bots) = (crew.job, crew.bots);
    let mut end = h.date_now() + ms;
    loop {
        let r = lk(pool).for_giver(name, job);
        let Some(r) = r else {
            return Ok(());
        };
        if cancel() || h.date_now() > end {
            return Ok(());
        }
        let from = lk(&r).from.clone();
        let (me, asker) = {
            let p = lk(pool);
            (
                if p.bots.has(&name.to_string()) {
                    bots.snap(name)
                } else {
                    None
                },
                if p.bots.has(&from) {
                    bots.snap(&from)
                } else {
                    None
                },
            )
        };
        let (Some(me), Some(asker)) = (me, asker) else {
            return Ok(());
        };
        // the asker found no way up to the giver (hb7): the giver goes to the asker, who waits where it stands
        let (blocked, fetching) = {
            let q = lk(&r);
            (q.blocked, q.fetching)
        };
        if blocked && !fetching {
            if let Some(m) = mv.as_deref_mut() {
                lk(&r).fetching = true;
                let af = floor3(asker.pos, 0.16);
                job.log(&format!(
                    "pool: {name} goes to {from}, who cannot get up to it"
                ));
                let (c2, r2) = (cancel.clone(), r.clone());
                let cancel2: CancelFn = Arc::new(move || c2() || lk(&r2).state != ReqState::Coming);
                let goal = near(af, Some(m.view()), false); // (the giver's cell: the floor rule is the asker's)
                let res = m
                    .goto(
                        af,
                        GotoOpts {
                            goal: Some(goal),
                            cancel: Some(cancel2),
                            max_nodes: Some(20000),
                            tries: Some(3),
                        },
                    )
                    .await;
                let res = res?; // (the JS lets a throw out of hold)
                if !res.ok {
                    let why: String = res
                        .why
                        .unwrap_or_else(|| "undefined".into())
                        .chars()
                        .take(80)
                        .collect();
                    lk(pool).close(
                        &r,
                        ReqState::Failed,
                        &format!("neither could get to the other ({why})"),
                        job,
                    );
                    return Ok(());
                }
                end = h.date_now() + 10000.0; // there: a moment to throw (a third bot beside the asker passes)
                continue;
            }
        }
        if !blocked && dist3(me.pos, asker.pos) > 14.0 {
            return Ok(()); // still far: the giver works on, the asker catches up with it
        }
        if serve(pool, name, h, mv.as_deref_mut(), crew).await {
            return Ok(());
        }
        h.sleep(250.0, "wait: hand-over").await;
    }
}

/// ask's result: `{ got, tried }` (tried false: nobody could spare any of it or nobody could be reached; the caller goes to the chest).
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub got: Counts,
    pub tried: bool,
}

/// The asker's side: ask the best colleague for `need`, walk up to it and pick the items up. `mv`: the asker's mover.
#[allow(clippy::too_many_arguments)]
pub async fn ask(
    pool: &Shared,
    name: &str,
    h: &Hands,
    mv: &mut dyn Walker,
    need: &Counts,
    cancel: &CancelFn,
    crew: &Crew<'_>,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<Asked, String> {
    let (job, bots) = (crew.job, crew.bots);
    let none = Asked {
        got: Counts::new(),
        tried: false,
    };
    {
        let p = lk(pool);
        if !p.bots.has(&name.to_string()) || bots.snap(name).is_none() || p.busy(name).is_some() {
            return Ok(none);
        }
    }
    let offers: Vec<Offer> = lk(pool)
        .offers(name, need, job, bots)
        .into_iter()
        .take(3)
        .collect();
    let mut pick: Option<Offer> = None;
    for o in offers {
        // (an offered colleague whose entity went meanwhile: the JS reads `.entity.position` of null and throws out of ask)
        let Some(g) = bots.snap(&o.to) else {
            return Err("TypeError: Cannot read properties of null (reading 'position')".into());
        };
        let gf = floor3(g.pos, 0.16);
        let v = mv.view();
        let f = mv.feet();
        if near(gf, Some(v.clone()), true)(f[0], f[1], f[2]) {
            pick = Some(o);
            break;
        }
        if mv
            .can_reach_goal(near(gf, Some(v), true), gf, 6000, 600.0)
            .await
            .is_some()
        {
            pick = Some(o);
            break;
        }
    }
    let Some(pick) = pick else {
        return Ok(none);
    };
    let r = lk(pool).open(name, &pick.to, pick.items.clone());
    let before = h.carried();
    let t0 = h.date_now();
    // the toss: item entities that appear when it is thrown, beside the giver (hb4); who picks it up is logged
    let tap = h.listen();
    log(&format!(
        "pool: {name} asks {} for {} ({} away)",
        pick.to,
        counts_json(&pick.items),
        num_str(js_round(pick.dist))
    ));
    let state = |r: &ReqRef| lk(r).state;
    let got = |h: &Hands| -> Counts {
        let now = h.carried();
        let mut o = Counts::new();
        for (it, _) in &lk(&r).items {
            let d = get(&now, it) - get(&before, it);
            if d > 0.0 {
                o.push((it.clone(), d));
            }
        }
        o
    };
    let full = |h: &Hands| -> bool {
        let g = got(h);
        let q = lk(&r);
        q.items.iter().all(|(it, n)| {
            let s = q
                .sent
                .as_ref()
                .and_then(|s| s.iter().find(|e| e.0 == *it).map(|e| e.1))
                .unwrap_or(*n);
            get(&g, it) >= n.min(s)
        })
    };
    let is_toss = |h: &Hands, id: i64, pos: [f64; 3]| -> bool {
        let Some(t) = h.tapped(tap).iter().find(|e| e.0 == id).map(|e| e.1) else {
            return false;
        };
        let q = lk(&r);
        let Some(ta) = q.toss_at.filter(|t| *t != 0.0) else {
            return false;
        };
        t >= ta - 1500.0 && t <= ta + 3000.0 && q.toss_from.is_none_or(|f| dist3(pos, f) < 6.0)
    };
    let body: Result<Asked, String> = async {
        // up to the giver (it may move between its stances: followed until the request's time is up, hb4)
        for _ in 0..10 {
            if !(state(&r) == ReqState::Coming && !cancel() && h.date_now() - t0 < TTL - 10000.0) {
                break;
            }
            let to = lk(&r).to.clone();
            let giver = if lk(pool).bots.has(&to) {
                bots.snap(&to)
            } else {
                None
            };
            let Some(giver) = giver else {
                lk(pool).close(&r, ReqState::Failed, "giver gone", job);
                break;
            };
            let gf = floor3(giver.pos, 0.16);
            let f = mv.feet();
            let v = mv.view();
            if near(gf, Some(v.clone()), true)(f[0], f[1], f[2]) {
                for _ in 0..40 {
                    if !(state(&r) == ReqState::Coming && !cancel()) {
                        break;
                    }
                    h.sleep(250.0, "wait: hand-over").await;
                }
                continue;
            }
            let (c2, r2) = (cancel.clone(), r.clone());
            let cancel2: CancelFn = Arc::new(move || c2() || lk(&r2).state != ReqState::Coming);
            let res = mv
                .goto(
                    gf,
                    GotoOpts {
                        goal: Some(near(gf, Some(v), true)),
                        cancel: Some(cancel2),
                        max_nodes: Some(15000),
                        tries: Some(2),
                    },
                )
                .await?;
            if !res.ok && state(&r) == ReqState::Coming {
                let why: String = res
                    .why
                    .clone()
                    .unwrap_or_else(|| "undefined".into())
                    .chars()
                    .take(100)
                    .collect();
                log(&format!(
                    "pool: {name} on the way to {to}: {why}; it waits for {to} to come"
                ));
                // no way up to the giver: it comes to the asker (hold), the asker stays where it is until the toss or the request's time
                lk(&r).blocked = true;
                while state(&r) == ReqState::Coming && !cancel() && h.date_now() - t0 < TTL {
                    h.sleep(250.0, "wait: hand-over").await;
                }
                break;
            }
        }
        if state(&r) == ReqState::Coming {
            lk(pool).close(
                &r,
                ReqState::Failed,
                if cancel() {
                    "cancelled"
                } else {
                    "did not meet"
                },
                job,
            );
            return Ok(Asked {
                got: Counts::new(),
                tried: true,
            });
        }
        if state(&r) != ReqState::Tossed {
            return Ok(Asked {
                got: got(h),
                tried: true,
            });
        }
        // the pickup: the server gives the items after two seconds to the nearest body; the asker stands on them by then
        for _ in 0..3 {
            if full(h) {
                break;
            }
            h.sleep(250.0, "wait: hand-over").await;
        }
        for _ in 0..4 {
            if full(h) || cancel() {
                break;
            }
            let here = h.pos();
            let mut lying: Vec<(i64, [f64; 3])> = h
                .item_entities()
                .into_iter()
                .filter(|(id, pos)| is_toss(h, *id, *pos) && dist3(*pos, here) < 6.0)
                .collect();
            lying.sort_by(|a, b| {
                dist3(a.1, here)
                    .partial_cmp(&dist3(b.1, here))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let Some(l) = lying.first() else {
                break;
            };
            let c = floor3(l.1, 0.2);
            let f = mv.feet();
            if f[0] == c[0] && f[2] == c[2] {
                for _ in 0..12 {
                    if full(h) {
                        break;
                    }
                    h.sleep(200.0, "wait: hand-over").await;
                }
                continue;
            }
            let goal: Goal =
                Arc::new(move |x, y, z| x == c[0] && z == c[2] && (y - c[1]).abs() <= 1);
            mv.goto(
                c,
                GotoOpts {
                    goal: Some(goal),
                    cancel: Some(cancel.clone()),
                    max_nodes: Some(3000),
                    tries: Some(1),
                },
            )
            .await?;
            for _ in 0..6 {
                if full(h) {
                    break;
                }
                h.sleep(200.0, "wait: hand-over").await;
            }
        }
        // the pack's count can come a moment after the pickup (hc1): looked at again for three seconds
        for _ in 0..15 {
            if !got(h).is_empty() {
                break;
            }
            h.sleep(200.0, "wait: hand-over").await;
        }
        let g = got(h);
        lk(&r).got = g.clone();
        // (who took the toss, judged as at each collect: the toss's time known by then)
        let mut takers = Counts::new();
        for c in h.collects(tap) {
            let thrown = lk(&r).toss_at.is_some_and(|t| t != 0.0 && t <= c.at);
            if thrown && is_toss(h, c.collected, c.pos) {
                bump(&mut takers, &c.by, 1.0);
            }
        }
        let who = if takers.is_empty() {
            String::new()
        } else {
            format!("; picked up by {}", counts_json(&takers))
        };
        let here = h.pos();
        let left = h
            .item_entities()
            .into_iter()
            .filter(|(id, pos)| is_toss(h, *id, *pos) && dist3(*pos, here) < 8.0)
            .count();
        let (st, why) = if g.is_empty() {
            let l = if left > 0 {
                format!(", {left} item entities lying near")
            } else {
                String::new()
            };
            (ReqState::Failed, format!("nothing picked up{who}{l}"))
        } else {
            (ReqState::Done, String::new())
        };
        lk(pool).close(&r, st, &why, job);
        Ok(Asked {
            got: g,
            tried: true,
        })
    }
    .await;
    h.unlisten(tap);
    if matches!(state(&r), ReqState::Coming | ReqState::Tossed) {
        lk(pool).close(&r, ReqState::Failed, "ended", job);
    }
    body
}

/// Throw `n` of item `it` (at most `spare`): whole stacks, each one item entity that lands at the asker's feet; a part of a stack goes item
/// by item, so only for up to 16 and only when no whole stack fits. Returns the count.
pub async fn throw_out(h: &Hands, it: &str, n: f64, spare: f64) -> Result<f64, String> {
    let mut sent = 0.0;
    let mut stacks: Vec<Stack> = h.pack().into_iter().filter(|i| i.name == it).collect();
    stacks.sort_by(|a, b| {
        b.count
            .partial_cmp(&a.count)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for st in &stacks {
        if sent >= n {
            break;
        }
        if st.count > spare - sent {
            continue;
        }
        h.toss_stack(st.slot)?;
        sent += st.count;
        h.sleep(100.0, "wait: hand-over").await;
    }
    if sent < n.min(16.0) {
        let k = (n - sent).min(16.0);
        let id = h.io.bot().kit.reg.item_by_name(it).map(|d| d.id as i32);
        if let Some(id) = id {
            if k > 0.0 {
                h.toss(id, k)?;
                sent += k;
            }
        }
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::supply::{self, Depot, FetchOpts, Locks, Site, SpotFinder};

    fn send<T: Send>(_: &T) {}

    /// The driving futures can run on the host's worker threads (never called: a type check).
    #[allow(dead_code, clippy::too_many_arguments)]
    fn futures_are_send(
        pool: &Shared,
        h: &Hands,
        mv: &mut dyn Walker,
        spot: &mut dyn SpotFinder,
        crew: &Crew<'_>,
        cancel: &CancelFn,
        site: &mut Site,
        o: &FetchOpts<'_>,
    ) {
        let need = Counts::new();
        send(&serve(pool, "a", h, Some(&mut *mv), crew));
        send(&hold(pool, "a", h, Some(&mut *mv), crew, cancel, 15000.0));
        send(&ask(pool, "a", h, &mut *mv, &need, cancel, crew, &|_| {}));
        send(&throw_out(h, "glass", 3.0, 3.0));
        send(&supply::fetch(h, site, &need, &mut *mv, spot, o));
        let depot: Depot = Arc::new(Mutex::new(Vec::new()));
        send(&supply::repack(h, site, &depot, &mut *mv, &|_| {}, None));
        let _: Option<Locks> = None;
    }

    struct NoJob;
    impl PoolJob for NoJob {
        fn each_task(&self, _: &mut dyn FnMut(&Task)) {}
        fn parked(&self, _: &str) -> bool {
            false
        }
        fn no_stance(&self, _: &str) -> Option<f64> {
            None
        }
        fn claimed_by(&self, _: &str, _: &str) -> bool {
            false
        }
        fn add_needs(&self, _: &mut Counts, _: &Task) {}
        fn last_ok(&self, _: &str) -> Option<f64> {
            None
        }
        fn builds_with(&self, _: &str) -> bool {
            false
        }
        fn in_gate(&self, _: &str) -> bool {
            false
        }
        fn log(&self, _: &str) {}
    }
    struct Two;
    impl PoolBots for Two {
        fn snap(&self, name: &str) -> Option<BotSnap> {
            let st = |n: &str, c: f64| Stack {
                slot: 9,
                name: n.into(),
                count: c,
                type_: 1,
                holds: Counts::new(),
            };
            match name {
                "A" => Some(BotSnap {
                    pos: [0.5, 64.0, 0.5],
                    in_water: false,
                    feet: [0, 64, 0],
                    pack: vec![],
                }),
                "B" => Some(BotSnap {
                    pos: [3.5, 64.0, 0.5],
                    in_water: false,
                    feet: [3, 64, 0],
                    pack: vec![
                        st("glass", 30.0),
                        st("diamond_pickaxe", 1.0),
                        st("dirt", 9.0),
                    ],
                }),
                _ => None,
            }
        }
    }

    #[test]
    fn spare_offers_and_requests() {
        let mut p = Pool::new(Arc::new(|| 1000.0));
        p.join("A");
        p.join("B");
        assert_eq!(p.spare("B", "glass", &NoJob, &Two), 30.0);
        assert_eq!(
            p.spare("B", "diamond_pickaxe", &NoJob, &Two),
            0.0,
            "never tools"
        );
        assert_eq!(
            p.spare("B", "dirt", &NoJob, &Two),
            0.0,
            "never the crew's temporary blocks"
        );
        assert!(p.can_spare("A", "glass", &NoJob, &Two));
        let need: Counts = vec![("glass".into(), 50.0), ("dirt".into(), 4.0)];
        let o = p.offers("A", &need, &NoJob, &Two);
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].items, vec![("glass".to_string(), 30.0)]);
        let r = p.open("A", "B", o[0].items.clone());
        assert!(p.busy("B").is_some() && p.offers("A", &need, &NoJob, &Two).is_empty());
        assert!(p
            .for_giver("B", &NoJob)
            .is_some_and(|q| Arc::ptr_eq(&q, &r)));
        p.close(&r, ReqState::Done, "", &NoJob);
        assert!(p.busy("B").is_none());
        assert_eq!(p.status().0.served, 1.0);
    }
}
