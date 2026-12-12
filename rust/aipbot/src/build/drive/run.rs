//! drive.js `drive` / `drive0`: the loop of one bot until the build is done, the bot is gone or cancelled. The pit phase (`clearByPit`)
//! runs through [`PitWork`] (the work layer's pit job and worker loop); without one the drive behaves as the JS drive with `pitWork` null
//! (the build digs its own clear tasks).

use super::bot as B;
use super::feed::{FeedState, Pump, Pumped};
use super::hooks::{CrewBots, CrewJob, DriveHooks, HeldBots, JobView};
use super::out::{escape, evacuate, tell, untell};
use super::pure::{self, get_count};
use super::spawn::{anchor, bed_spawn, charges, low_anchor};
use super::temps::{leaving, release};
use super::trips::{bench, crew_now, goto_near, needs_for, quarry, supply_trip};
use super::work::{dbot, pool_names, why_s, work, PoolCx};
use super::{key, lk, stat_add, stat_set, time_add, Crew, Dx, Tok, EVACUATE_MS, SPAWN_BED};
use crate::build::job::{Claim, Done, Flood, Prev};
use crate::build::ledger::Cell;
use crate::build::mover::plan::GoalCx;
use crate::build::mover::{GotoOpts, Mover};
use crate::build::supply::{self, Reach, Site, Walked};
use crate::build::task::{Kind, Stage};
use crate::nav::env::Step;
use crate::proto::json::Json;
use crate::skills::exec::Io;
use crate::skills::options::Rules;
use crate::skills::runner::Cancel;
use crate::work::js;
use crate::work::ordmap::Counts;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

/// (TASK-092, A2) The longest sweep of the crew's temporary blocks by a bot with nothing to claim in the wrap-up (ms).
const SWEEP_MS: f64 = 20000.0;

/// The pit phase's work (construct.js `pitWork`: the bot's work environment and the worker loop over the pit job).
pub trait PitWork: Send + Sync {
    /// `runWorker(P.impl, name, env, opts)` until the pit is finished or the worker ends: its `ended` (None: no work environment).
    fn run<'a>(&'a self, dx: &'a Dx, cancel: Tok) -> Step<'a, Option<String>>;
    /// The work layer's blocks of this bot around the pit's box (`bot.__temps.list`): (cell, kind), each taken out of the list.
    fn take_temps(&self, name: &str, margin: i32) -> Vec<(Cell, String)>;
}

/// `drive(job, name, bot, opts)`'s options.
#[derive(Clone, Default)]
pub struct DriveOpts {
    pub cancel: Cancel,
    pub supply_sites: Vec<Site>,
    pub pit_work: Option<Arc<dyn PitWork>>,
}

/// `drive(job, name, bot, opts)`: the drive's future with its pump (run it as the bot's task). Its output is `ended`.
pub fn drive(
    crew: Arc<Crew>,
    name: &str,
    io: Arc<Io>,
    rules: Arc<Rules>,
    o: DriveOpts,
) -> Pumped<impl Future<Output = String> + Send> {
    let hands = super::hooks::hands_of(&crew, name, &io, rules.clone());
    let toks: super::Toks = Arc::new(Mutex::new(Vec::new()));
    crew.ds().toks.set(name.to_string(), toks.clone());
    let fs = Arc::new(Mutex::new(FeedState::default()));
    let dx = Dx {
        name: name.to_string(),
        io,
        crew,
        rules,
        hands,
        cancel: Tok::of(&o.cancel),
        toks,
        fs,
    };
    let pump = Pump { dx: dx.clone() };
    Pumped {
        inner: Box::pin(async move {
            if let Some(p) = &dx.crew.pauses {
                lk(p).attach(&dx.name);
            }
            let r = drive0(&dx, o).await;
            if let Some(p) = &dx.crew.pauses {
                lk(p).detach(&dx.name);
            }
            dx.crew.ds().toks.delete(&dx.name);
            r
        }),
        pump,
    }
}

struct ReachMv<'a> {
    mv: &'a mut Mover<DriveHooks>,
    cancel: Tok,
}
impl Reach for ReachMv<'_> {
    fn reach<'a>(&'a mut self, c: [i32; 3]) -> Step<'a, Walked> {
        Box::pin(async move {
            let r = goto_near(self.mv, (c[0], c[1], c[2]), &self.cancel).await;
            Walked {
                ok: r.ok,
                why: r.why,
            }
        })
    }
}

fn progress(dx: &Dx) {
    let now = dx.now();
    dx.crew.ds().progress_at.set(dx.name.clone(), now);
}

async fn settle(dx: &Dx, mv: &mut Mover<DriveHooks>, next: Option<Cell>, label: &str) {
    let w = dx.pz_begin("release");
    release(dx, mv, &dx.cancel, next, label).await;
    dx.pz_end(w);
}

/// The deaths the pump saw: the report with the mover's last moves, and the mover's own blocks forgotten.
fn deaths(dx: &Dx, mv: &mut Mover<DriveHooks>) {
    let (ds, clear) = {
        let mut fs = lk(&dx.fs);
        let d = std::mem::take(&mut fs.deaths);
        let c = std::mem::replace(&mut fs.mine_clear, false);
        (d, c)
    };
    for (f, around, stage) in ds {
        let tr: Vec<String> = mv.trace.iter().cloned().collect();
        dx.say(&format!(
            "{} died at {} ({around}), stage {stage}; last: {}",
            dx.name,
            f.map_or("?".to_string(), |f| format!("{},{},{}", f.0, f.1, f.2)),
            tr.join(" | ")
        ));
    }
    if clear {
        mv.set_mine(HashMap::new());
    }
}

async fn drive0(dx: &Dx, o: DriveOpts) -> String {
    let name = dx.name.clone();
    {
        let bot = dx.io.bot();
        let gm = B::game_mode(&bot);
        if B::has_entity(&bot) && !gm.is_empty() && gm != "survival" && gm != "creative" {
            return "wrong_mode".into();
        }
    }
    {
        let mut ds = dx.crew.ds();
        ds.sites = o.supply_sites.clone();
    }
    {
        let f = B::feet(&dx.io.bot());
        let mut job = dx.crew.job();
        job.f.sites = o.supply_sites.iter().map(|s| (s.x, s.y, s.z)).collect();
        job.own_block = true;
        if !job.bots.has(&name) {
            job.bot_set(
                &name,
                crate::build::job::BotRec {
                    station: None,
                    pos: Some(f),
                },
            );
        }
        job.mover_rules.insert(name.clone());
    }
    let hooks = DriveHooks {
        crew: dx.crew.clone(),
        name: name.clone(),
        hands: dx.hands.clone(),
    };
    let mut mv = Mover::new(dx.io.clone(), hooks);
    mv.trace_sink = Some(lk(&dx.fs).trace.clone());
    if let Some(p) = &dx.crew.pool {
        lk(p).join(&name);
    }
    super::feed::publish(&dx.crew, &name, &dx.io.bot());
    let r = drive_loop(dx, &mut mv, &o).await;
    let r = match r {
        Some(r) => r,
        None => {
            leaving(dx, &mut mv).await;
            "cancelled".into()
        }
    };
    // the finally
    dx.crew.job().orphan_of(&name, "left the crew");
    dx.crew.job().leave(&name);
    if let Some(p) = &dx.crew.pool {
        let cj = CrewJob {
            crew: dx.crew.clone(),
        };
        lk(p).leave(&name, &cj);
    }
    {
        let mut bot = dx.io.bot();
        for k in crate::act::physics::KEYS {
            bot.set_control(k, false);
        }
    }
    r
}

/// The loop: Some(ended) for a return inside it, None when cancelled (the caller releases).
async fn drive_loop(dx: &Dx, mv: &mut Mover<DriveHooks>, o: &DriveOpts) -> Option<String> {
    let name = dx.name.clone();
    let mut idle: u64 = 0;
    let mut chain: Option<Prev> = None;
    progress(dx);
    while !dx.is(&dx.cancel) {
        deaths(dx, mv);
        let now = dx.now();
        let (done, stage, ntasks) = {
            let job = dx.crew.job();
            (job.done, job.stage, job.tasks.len())
        };
        let pa = dx.crew.ds().progress_at.get(&name).copied().unwrap_or(0.0);
        if !done
            && stage != Stage::Settle
            && stage != Stage::Survey
            && ntasks > 0
            && now - pa > EVACUATE_MS
        {
            settle(dx, mv, None, "evacuate").await;
            let why = format!(
                "nothing done for {} min",
                js::num_str(aipcore::jsmath::round((dx.now() - pa) / 60000.0))
            );
            evacuate(dx, mv, &dx.cancel, &why).await;
            progress(dx);
            continue;
        }
        if done {
            settle(dx, mv, None, "done").await;
            let go = {
                let mut ds = dx.crew.ds();
                let ok = !lk(&dx.crew.depot).is_empty()
                    && ds.repacking.is_none()
                    && !ds.sites.is_empty();
                if ok {
                    ds.repacking = Some(name.clone());
                }
                ok
            };
            if go {
                let s0 = dx.crew.ds().sites[0].clone();
                goto_near(mv, (s0.x, s0.y, s0.z), &dx.cancel).await;
                let mut s = s0.clone();
                let log = dx.crew.log.clone();
                let build = dx.crew.items.clone();
                let r = supply::repack(&dx.hands, &mut s, &dx.crew.depot, mv, &*log, Some(&build))
                    .await;
                match r {
                    Ok(lost) => dx.say(&format!(
                        "{name}: depot boxes put back into the chest{}",
                        if lost > 0.0 {
                            format!(", {} not picked up", js::num_str(lost))
                        } else {
                            String::new()
                        }
                    )),
                    Err(e) => dx.say(&format!("{name}: repacking failed: {e}")),
                }
            }
            return Some("finished".into());
        }
        {
            let bot = dx.io.bot();
            if !B::has_entity(&bot) || B::ended(&bot) {
                return Some("disconnected".into());
            }
        }
        {
            let (ox, iw) = {
                let bot = dx.io.bot();
                (B::oxygen(&bot), B::in_water(&bot))
            };
            let sa = dx.crew.ds().surf_at.get(&name).copied().unwrap_or(0.0);
            if let Some(ox) = ox.filter(|o| *o < 12.0) {
                if iw && now - sa > 3000.0 {
                    dx.crew.ds().surf_at.set(name.clone(), now);
                    dx.say(&format!("{name}: air {}: to the surface", js::num_str(ox)));
                    mv.surface(&dx.cancel.c).await;
                    dx.sleep(300.0, "other: drive sleep").await;
                    continue;
                }
            }
        }
        {
            let dim = B::dimension(&dx.io.bot());
            let d0 = dx.crew.ds().dims.get(&name).cloned();
            match d0 {
                None => dx.crew.ds().dims.set(name.clone(), dim),
                Some(d0) if d0 != dim => {
                    dx.say(&format!("{name} is in {dim} now, not {d0} (respawned after a death): it leaves the crew"));
                    return Some("wrong_dimension".into());
                }
                _ => {}
            }
        }
        if dx.crew.job().available.is_none() {
            let (reading, tried_me, untried) = {
                let job = dx.crew.job();
                let ds = dx.crew.ds();
                let tried_me = ds.supply_tried.contains(&name);
                let untried = job.bots.keys().any(|n| !ds.supply_tried.contains(n));
                (ds.supply_reading.clone(), tried_me, untried)
            };
            if reading.is_none() && tried_me && untried {
                dx.sleep(500.0, "wait: another bot reads the supply").await;
                continue;
            }
            if reading.is_none() {
                settle(dx, mv, None, "supply read").await;
                {
                    let mut ds = dx.crew.ds();
                    if !ds.supply_tried.contains(&name) {
                        ds.supply_tried.push(name.clone());
                    }
                    ds.supply_reading = Some(name.clone());
                }
                let sites: Vec<[i32; 3]> = o.supply_sites.iter().map(|s| [s.x, s.y, s.z]).collect();
                let log = dx.crew.log.clone();
                let s = {
                    let mut rm = ReachMv {
                        mv,
                        cancel: dx.cancel.clone(),
                    };
                    supply::read_supply(&dx.hands, &sites, &mut rm, &*log).await
                };
                if s.read.is_empty() {
                    let failed: Vec<Json> = s
                        .failed
                        .iter()
                        .map(|f| {
                            Json::Obj(vec![
                                ("at".into(), crate::skills::runner::j::cell(f.at)),
                                ("why".into(), f.why.clone().map_or(Json::Null, Json::Str)),
                            ])
                        })
                        .collect();
                    dx.say(&format!(
                        "supply: {name} could not read any container ({})",
                        super::work::head(&Json::Arr(failed).to_string(), 300)
                    ));
                    let job = dx.crew.job();
                    let mut ds = dx.crew.ds();
                    if job.bots.keys().all(|n| ds.supply_tried.contains(n)) {
                        ds.supply_tried.clear();
                    }
                    ds.supply_reading = None;
                } else {
                    // the stock index: what each chest holds, kept up to date by every trip's read after it took or put
                    {
                        let now = dx.now();
                        let mut ds = dx.crew.ds();
                        for (c, h) in &s.holds {
                            if let Some(x) = ds.sites.iter_mut().find(|x| x.cell() == *c) {
                                x.holds_all = Some(h.clone());
                                x.holds_at = now;
                            }
                        }
                    }
                    let mut job = dx.crew.job();
                    let mut totals = crate::work::ordmap::OrdMap::new();
                    for (k, v) in &s.totals {
                        totals.set(k.clone(), *v);
                    }
                    let mut av = crate::work::ordmap::OrdMap::new();
                    for (k, v) in &s.totals {
                        if *v > 0.0 {
                            av.set(k.clone(), ());
                        }
                    }
                    job.available = Some(av);
                    let used: HashSet<String> = dx.crew.items.clone();
                    job.temp_item = supply::temp_from(&dx.crew.temp_only, &s.totals, &used);
                    job.supply = Some(crate::build::job::SupplyTotals { totals });
                    let line = format!(
                        "supply read by {name}: {} item types; temporary block {}",
                        s.totals.len(),
                        job.temp_item
                            .clone()
                            .unwrap_or_else(|| "NONE (pillars and bridges impossible)".into())
                    );
                    job.say(&line);
                    drop(job);
                    dx.crew.ds().supply_reading = None;
                }
            }
            dx.sleep(200.0, "wait: the supply read").await;
            continue;
        }
        let (nether, has_bed, has_anchor) = {
            let job = dx.crew.job();
            let a = job.available.as_ref();
            (
                B::in_nether(&dx.io.bot()),
                a.is_some_and(|a| a.has(&SPAWN_BED.to_string())),
                a.is_some_and(|a| a.has(&"respawn_anchor".to_string())),
            )
        };
        let spawn_set = dx.crew.ds().spawn_set.contains(&name);
        let busy = dx.crew.ds().anchor_busy.is_some();
        let tried = dx.crew.ds().anchor_try.get(&name).copied().unwrap_or(0.0);
        if !nether && has_bed && !spawn_set && !busy && now - tried > 120000.0 {
            dx.crew.ds().anchor_try.set(name.clone(), now);
            settle(dx, mv, None, "bed").await;
            bed_spawn(dx, mv, &dx.cancel).await;
        }
        {
            let (bx, sz) = {
                let job = dx.crew.job();
                (job.t.bx, job.t.size)
            };
            let p = B::pos(&dx.io.bot());
            let d = js::hypot2(
                p[0] - (f64::from(bx[0]) + f64::from(sz[0]) / 2.0),
                p[2] - (f64::from(bx[2]) + f64::from(sz[2]) / 2.0),
            );
            // 200 blocks beyond the site's half diagonal: a 369 x 369 site (the owner's main storage) puts its own chest 264 blocks from the centre
            if d > 200.0 + js::hypot2(f64::from(sz[0]), f64::from(sz[2])) / 2.0 {
                dx.say(&format!(
                    "{name} is {} blocks from the site (respawned far away): it leaves the crew",
                    js::num_str(aipcore::jsmath::round(d))
                ));
                return Some("too_far".into());
            }
        }
        {
            let anchor_at = dx.crew.job().f.anchor_at;
            let busy = dx.crew.ds().anchor_busy.is_some();
            let ra = dx.crew.ds().recharge_at;
            let now = dx.now();
            if let Some(a) = anchor_at {
                let p = B::pos(&dx.io.bot());
                let dist = js::hypot3(
                    p[0] - f64::from(a.0),
                    p[1] - f64::from(a.1),
                    p[2] - f64::from(a.2),
                );
                if nether
                    && has_anchor
                    && low_anchor(dx)
                    && !busy
                    && now - ra > 60000.0
                    && dist < 32.0
                {
                    dx.crew.ds().recharge_at = now;
                    dx.say(&format!(
                        "{name}: the respawn anchor holds {} charges: charged again",
                        js::num_str(charges(dx, a))
                    ));
                    settle(dx, mv, None, "anchor").await;
                    anchor(dx, mv, &dx.cancel).await;
                }
            }
        }
        {
            let spawn_set = dx.crew.ds().spawn_set.contains(&name);
            let busy = dx.crew.ds().anchor_busy.is_some();
            let tried = dx.crew.ds().anchor_try.get(&name).copied().unwrap_or(0.0);
            let now = dx.now();
            if nether && has_anchor && !spawn_set && !busy && now - tried > 120000.0 {
                dx.crew.ds().anchor_try.set(name.clone(), now);
                settle(dx, mv, None, "anchor").await;
                anchor(dx, mv, &dx.cancel).await;
            }
        }
        if dx.crew.ds().drops.iter().any(|d| !d.done) {
            super::ground::recover_drops(dx, mv, &dx.cancel).await;
        }
        {
            let now = dx.now();
            let ga = dx.crew.ds().ground_at.get(&name).copied().unwrap_or(0.0);
            if dx.crew.job().stage != Stage::Survey && now - ga > 10000.0 {
                dx.crew.ds().ground_at.set(name.clone(), now);
                if super::ground::recover_ground(dx, mv, &dx.cancel).await {
                    continue;
                }
            }
        }
        if dx.crew.job().exhausted() {
            // one survey per job every 5 s while it waits in Survey: every bot sees the stage exhausted, and a big site's survey is long
            let recent = {
                let job = dx.crew.job();
                job.stage == Stage::Survey
                    && job.survey_at > 0.0
                    && job.ms() - job.survey_at < 5000.0
            };
            if recent {
                dx.sleep(1000.0, "wait: cells not loaded").await;
                continue;
            }
            let w = dx.pz_begin("cpu: survey");
            resurvey(dx, mv);
            dx.pz_end(w);
            // still in Survey (cells not loaded, no known work): yield to the host before the next survey. Without an await here one bot
            // resurveyed in a tight loop and starved every bot of the host: no packets applied, positions and chunks frozen (owner's
            // 369 x 369 main storage on world 9, 2026-12-12)
            if dx.crew.job().stage == Stage::Survey {
                dx.sleep(1000.0, "wait: cells not loaded").await;
            }
            continue;
        }
        if let Some(pw) = &o.pit_work {
            let go = {
                let mut job = dx.crew.job();
                job.stage != Stage::Survey
                    && !job.wrapping
                    && job.plan_pit().is_some_and(|p| !p.done)
            };
            if go {
                let kit = needs_for(dx, &Counts::new());
                if kit.is_empty() {
                    settle(dx, mv, None, "pit").await;
                    let w = dx.pz_begin("pit");
                    let r = clear_by_pit(dx, &**pw).await;
                    dx.pz_end(w);
                    if r.as_deref()
                        .is_some_and(|e| e == "died" || e == "disconnected")
                    {
                        return r;
                    }
                    progress(dx);
                    continue;
                }
                let lt = dx.crew.ds().last_trip.get(&name).copied();
                if lt.is_some_and(|t| dx.now() - t < 60000.0) {
                    dx.sleep(3000.0, "wait: tools and blocks for the pit").await;
                    continue;
                }
            }
        }
        {
            let stops = dx.io.bot().act.body.guard.as_ref().map(|g| g.stops as f64);
            if let Some(stops) = stops {
                let now = dx.now();
                let total = {
                    let mut ds = dx.crew.ds();
                    ds.guard_stops.set(name.clone(), stops);
                    let t: f64 = ds.guard_stops.values().sum();
                    match ds.guard_min.get(&name).copied() {
                        None => ds.guard_min.set(name.clone(), (now, stops)),
                        Some(g0) if now - g0.0 > 60000.0 => {
                            ds.guard_min.set(name.clone(), (now, stops))
                        }
                        _ => {}
                    }
                    t
                };
                stat_set(&mut dx.crew.job(), "guard", Json::Num(total));
            }
        }
        {
            let now = dx.now();
            let due = dx.crew.job().stage != Stage::Survey && now - dx.crew.ds().mat_at > 300000.0;
            if due {
                dx.crew.ds().mat_at = now;
                let m = super::ground::materials(dx);
                let un: Vec<(String, Json)> = m
                    .iter()
                    .filter(|r| r.unaccounted > 0.0)
                    .take(8)
                    .map(|r| (r.it.clone(), Json::Num(r.unaccounted)))
                    .collect();
                stat_set(&mut dx.crew.job(), "unaccounted", Json::Obj(un));
                let parts: Vec<String> = m
                    .iter()
                    .take(10)
                    .map(|r| {
                        format!(
                            "{} {} = {} + {} + {} + {} ({}/{}/{}/{}; {}) (to place {})",
                            r.it,
                            js::num_str(r.supplied),
                            js::num_str(r.placed),
                            js::num_str(r.packs),
                            js::num_str(r.store),
                            js::num_str(r.unaccounted),
                            js::num_str(r.ground),
                            js::num_str(r.despawned),
                            js::num_str(r.dug_lost),
                            js::num_str(r.other),
                            pure::counts_str(&r.spawned),
                            js::num_str(r.need_left)
                        )
                    })
                    .collect();
                dx.say(&format!(
                    "[materials] supplied = placed + packs + store + unaccounted (ground / despawned / dug and not got back / other; dropped by cause): {}",
                    parts.join("; ")
                ));
            }
        }
        {
            let now = dx.now();
            let due = dx.crew.job().stage != Stage::Survey && now - dx.crew.ds().stock_at > 30000.0;
            if due {
                dx.crew.ds().stock_at = now;
                let out = super::ground::out_of_stock(dx);
                let mut oos = crate::work::ordmap::OrdMap::new();
                for it in &out {
                    oos.set(it.clone(), ());
                }
                let r = dx.crew.job().stock(&oos);
                if r.0 > 0 || r.1 > 0 {
                    dx.say(&format!(
                        "stock: {} cells parked out of stock ({}), {} back",
                        r.0,
                        if out.is_empty() {
                            "none".to_string()
                        } else {
                            out.join(", ")
                        },
                        r.1
                    ));
                }
                let mut job = dx.crew.job();
                if out.is_empty() {
                    job.stats.delete(&"outOfStock".to_string());
                } else {
                    stat_set(&mut job, "outOfStock", Json::Str(out.join(",")));
                }
            }
        }
        {
            let p = crate::build::mover::plans_now();
            stat_set(
                &mut dx.crew.job(),
                "plans",
                Json::Str(format!(
                    "{} {}s failed {} flood-routes {} sinks {}/{}",
                    p.n,
                    js::num_str(aipcore::jsmath::round(p.ms / 1000.0)),
                    p.failed,
                    p.flood,
                    p.sinks,
                    p.sinks + p.sink_failed
                )),
            );
        }
        if let Some(pool) = dx.crew.pool.clone() {
            let w = dx.pz_begin("wait: hand-over (giver)");
            let pcx = PoolCx::new(dx);
            let cf = dx.cancel_fn(&dx.cancel);
            let _ = crate::build::pool::hold(
                &pool,
                &name,
                &dx.hands,
                Some(&mut *mv),
                &pcx.crew(dx),
                &cf,
                15000.0,
            )
            .await;
            dx.pz_end(w);
            let (st, _) = lk(&pool).status();
            stat_set(
                &mut dx.crew.job(),
                "pool",
                Json::Str(format!(
                    "{}/{} {}it",
                    js::num_str(st.served),
                    js::num_str(st.asked),
                    js::num_str(st.items)
                )),
            );
        }
        let base = needs_for(dx, &Counts::new());
        {
            let now = dx.now();
            let (stage, wrapping) = {
                let job = dx.crew.job();
                (job.stage, job.wrapping)
            };
            let lt = dx.crew.ds().last_trip.get(&name).copied();
            if !base.is_empty()
                && stage != Stage::Settle
                && !wrapping
                && !lt.is_some_and(|t| now - t < 60000.0)
            {
                dx.crew.ds().last_trip.set(name.clone(), now);
                settle(dx, mv, None, "trip").await;
                let tt = dx.now();
                let w = dx.pz_begin("trip");
                let t = dx.within(&dx.cancel, 180000.0);
                supply_trip(dx, mv, &Counts::new(), &t).await;
                dx.pz_end(w);
                let t2 = dx.now();
                time_add(&mut dx.crew.job(), "trip", t2 - tt);
                continue;
            }
        }
        if dx.crew.pool.is_none() && hand_back(dx, mv).await {
            continue;
        }
        if dx.crew.job().pit_phase.as_ref().is_some_and(|p| !p.done) {
            dx.sleep(2000.0, "wait: the pit clears the site").await;
            continue;
        }
        let have = dx.hands.carried();
        {
            let f0 = B::feet(&dx.io.bot());
            let fk = key(f0.0, f0.1, f0.2);
            let now = dx.now();
            let stale = {
                let job = dx.crew.job();
                job.floods
                    .get(&name)
                    .is_none_or(|f| f.from != fk || now - f.at > 30000.0)
            };
            if stale {
                let tf = dx.now();
                let w = dx.pz_begin("cpu: flood");
                let fl = mv.flood(4000.0, 250.0).await;
                dx.pz_end(w);
                let t2 = dx.now();
                let mut job = dx.crew.job();
                job.floods.set(
                    name.clone(),
                    Flood {
                        from: key(fl.from[0], fl.from[1], fl.from[2]),
                        at: fl.at,
                        cost: fl
                            .cost
                            .iter()
                            .map(|(c, v)| ((c[0], c[1], c[2]), *v))
                            .collect(),
                        placed: fl
                            .placed
                            .iter()
                            .map(|(c, v)| ((c[0], c[1], c[2]), *v))
                            .collect(),
                        complete: fl.complete,
                    },
                );
                time_add(&mut job, "claim", t2 - tf);
            }
        }
        {
            let t = {
                let bot = dx.io.bot();
                let job = dx.crew.job();
                mv.hooks.temp_of(&bot, &job)
            };
            let v = t.map_or(0.0, |t| get_count(&have, &t));
            dx.crew.job().temps_of.set(name.clone(), v);
        }
        // a scaffolding column of the target raised from its foot (TASK-090), before the claims reach it
        if dx.crew.job().stage == Stage::Place && !dx.crew.job().wrapping {
            if let Some(col) = super::column::due(dx) {
                settle(dx, mv, None, "column").await;
                let w = dx.pz_begin("work");
                let n = super::column::raise(dx, mv, col, &dx.cancel).await;
                dx.pz_end(w);
                if n > 0 {
                    progress(dx);
                }
                continue;
            }
        }
        let my_skip = dx.crew.ds().no_item.get(&name).cloned().unwrap_or_default();
        let tc = dx.now();
        let cl = claim_now(dx, mv, &have, &my_skip, chain.as_ref());
        let dc = dx.now() - tc;
        time_add(&mut dx.crew.job(), "claim", dc);
        if dc > 400.0 {
            let info = dx.crew.job().last_claim_info.clone().unwrap_or_default();
            dx.say(&format!(
                "{name}: claim took {} ms ({info})",
                js::num_str(dc)
            ));
        }
        claim_stats(dx, &cl);
        let (next, label) = match &cl {
            Some(Claim::Work { station, .. }) => (Some(*station), "claim"),
            Some(Claim::Need(_)) => (None, "supply"),
            _ => (None, "other"),
        };
        settle(dx, mv, next, label).await;
        if let Some(Claim::MoveOff) = &cl {
            let f = B::feet(&dx.io.bot());
            let digs: HashSet<Cell> = {
                let job = dx.crew.job();
                job.f
                    .tasks
                    .iter()
                    .filter(|(_, k)| *k == "clear" || *k == "untemp")
                    .map(|(c, _)| *c)
                    .collect()
            };
            let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
                js::hypot2(f64::from(x - f.0), f64::from(z - f.2)) >= 2.0
                    && !digs.contains(&(x, y - 1, z))
            });
            let r = mv
                .goto(
                    [f.0, f.1, f.2],
                    GotoOpts {
                        goal: Some(&mut *g),
                        cancel: dx.cancel.c.clone(),
                        max_nodes: 4000.0,
                        ..GotoOpts::default()
                    },
                )
                .await;
            if !r.ok {
                let now = dx.now();
                dx.crew
                    .job()
                    .cool
                    .set(key(f.0, f.1 - 1, f.2), now + 20000.0);
                dx.pz_failed("no way off the cell");
                dx.sleep(500.0, "retry: no way off the cell").await;
            }
            continue;
        }
        {
            let ti = dx.crew.job().temp_item.clone();
            if let Some(ti) = ti {
                let c = dx.hands.carried();
                let others: f64 = supply::TEMPS
                    .iter()
                    .filter(|t| **t != ti && !dx.crew.builds_with(t))
                    .map(|t| get_count(&c, t))
                    .sum();
                let now = dx.now();
                let out = dx.crew.ds().out_of.get(&ti).copied().unwrap_or(0.0) > now;
                let qa = dx.crew.ds().quarry_at.get(&name).copied().unwrap_or(0.0);
                if dx.crew.temp_only.is_empty()
                    && get_count(&c, &ti) + others < 32.0
                    && out
                    && now - qa > 60000.0
                {
                    dx.crew.ds().quarry_at.set(name.clone(), now);
                    let tq = dx.now();
                    let w = dx.pz_begin("quarry");
                    quarry(dx, mv, &dx.cancel).await;
                    dx.pz_end(w);
                    let t2 = dx.now();
                    time_add(&mut dx.crew.job(), "dig", t2 - tq);
                    progress(dx);
                    continue;
                }
            }
        }
        if let Some(Claim::Need(need)) = &cl {
            if let Some(pool) = dx.crew.pool.clone() {
                let now = dx.now();
                let out = need
                    .iter()
                    .any(|(it, _)| dx.crew.ds().out_of.get(it).copied().unwrap_or(0.0) > now);
                let site = dx.crew.ds().sites.first().map(|s| (s.x, s.y, s.z));
                let p = B::pos(&dx.io.bot());
                let d_chest = site.map_or(f64::INFINITY, |s| {
                    js::hypot2(f64::from(s.0) - p[0], f64::from(s.2) - p[2])
                        + (f64::from(s.1) - p[1]).abs() * 2.0
                });
                // BUILD_POOL=0: no hand-overs between bots (TASK-090: tossed items fell from height and were lost: 20 composters, 14 chests)
                let pool_on = std::env::var("BUILD_POOL").map_or(true, |v| v != "0");
                let best = if !pool_on {
                    None
                } else {
                    let cj = CrewJob {
                        crew: dx.crew.clone(),
                    };
                    let cb = CrewBots {
                        crew: dx.crew.clone(),
                        me: name.clone(),
                        io: Some(dx.io.clone()),
                    };
                    lk(&pool).offers(&name, need, &cj, &cb).into_iter().next()
                };
                if let Some(best) = best {
                    if out || best.dist < d_chest * 0.6 {
                        let tp = dx.now();
                        let w = dx.pz_begin("wait: hand-over (asker)");
                        let t = dx.within(&dx.cancel, 130000.0);
                        let cf = dx.cancel_fn(&t);
                        let pcx = PoolCx::new(dx);
                        let log = dx.crew.log.clone();
                        let r = crate::build::pool::ask(
                            &pool,
                            &name,
                            &dx.hands,
                            mv,
                            need,
                            &cf,
                            &pcx.crew(dx),
                            &*log,
                        )
                        .await;
                        dx.pz_end(w);
                        let t2 = dx.now();
                        time_add(&mut dx.crew.job(), "peer", t2 - tp);
                        if r.is_ok_and(|r| !r.got.is_empty()) {
                            progress(dx);
                            continue;
                        }
                    }
                }
            }
            let tt = dx.now();
            let w = dx.pz_begin("trip");
            let t = dx.within(&dx.cancel, 180000.0);
            let got = supply_trip(dx, mv, need, &t).await;
            dx.pz_end(w);
            let t2 = dx.now();
            time_add(&mut dx.crew.job(), "trip", t2 - tt);
            if !got {
                let until = dx.now() + 60000.0;
                let mut ds = dx.crew.ds();
                let mut m = ds.no_item.get(&name).cloned().unwrap_or_default();
                for (it, _) in need {
                    m.set(it.clone(), until);
                }
                ds.no_item.set(name.clone(), m);
            } else {
                progress(dx);
            }
            continue;
        }
        if cl.is_none() {
            let pocket = {
                let f = B::feet(&dx.io.bot());
                let fk = key(f.0, f.1, f.2);
                let now = dx.now();
                let mut job = dx.crew.job();
                let was = job.pocketed.delete(&name).is_some();
                let pb = dx.crew.ds().pocket_back.get(&name).copied().unwrap_or(0.0);
                if was && job.reach_of.get(&name).is_some_and(|r| r.from == fk) && !(pb > now) {
                    job.reach_of.delete(&name).map(|r| r.cells)
                } else {
                    None
                }
            };
            if let Some(cells) = pocket {
                dx.say(&format!(
                    "{name}: nothing to do in the {} cells it can reach: out of the pocket",
                    cells.len()
                ));
                if !escape(dx, mv, &dx.cancel, Some(cells.clone())).await {
                    let now = dx.now();
                    dx.crew.ds().pocket_back.set(name.clone(), now + 120000.0);
                    let e = super::out::edge_of(mv, &cells);
                    dx.say(&format!("{name}: the pocket's edge: {e}"));
                }
                continue;
            }
            let probes = {
                let mut job = dx.crew.job();
                match job.probes.get(&name) {
                    Some(l) if !l.is_empty() => job.probes.delete(&name),
                    _ => None,
                }
            };
            if let Some(l) = probes {
                let tq = dx.now();
                let mut ok = 0;
                for f in l.iter().take(3) {
                    let w = dx.pz_begin("cpu: probe");
                    let c = mv.can_reach([f.0, f.1, f.2], 20000.0, 1500.0).await;
                    dx.pz_end(w);
                    dx.crew.job().set_reach(&name, *f, c.map(|n| n as f64));
                    if c.is_some() {
                        ok += 1;
                    }
                }
                let t2 = dx.now();
                let mut job = dx.crew.job();
                time_add(&mut job, "claim", t2 - tq);
                stat_add(&mut job, "probes", l.len() as f64);
                stat_add(&mut job, "probesOk", f64::from(ok));
                continue;
            }
            idle += 1;
            let ti = dx.now();
            let (stage, wrapping, endgame) = {
                let job = dx.crew.job();
                (job.stage, job.wrapping, job.endgame)
            };
            if idle > 25 && stage != Stage::Settle {
                let why = {
                    let job = dx.crew.job();
                    job.nothing_why
                        .clone()
                        .filter(|s| !s.is_empty())
                        .or_else(|| job.last_claim_info.clone().filter(|s| !s.is_empty()))
                        .unwrap_or_else(|| "no task found".into())
                };
                tell(dx, "idle", &why, false);
                progress(dx);
            }
            // (TASK-092, A1) a bot waiting for its tour area stays at its height
            let now_w = dx.now();
            let tour_wait = dx
                .crew
                .job()
                .tour
                .waiting
                .get(&name)
                .is_some_and(|t| now_w - t < 2000.0);
            if idle == 6 && stage != Stage::Settle && !wrapping && !tour_wait {
                let w = dx.pz_begin("wait: bench");
                bench(dx, mv, &dx.cancel).await;
                dx.pz_end(w);
                dx.crew.job().floods.delete(&name);
            } else if idle % 5 == 1 && !wrapping {
                let w = dx.pz_begin("wait: step aside");
                let c = crew_now(dx);
                mv.spread(&c).await;
                dx.pz_end(w);
            } else if (wrapping || endgame)
                && idle % 5 == 1
                && super::temps::sweep(dx, mv, &dx.cancel, SWEEP_MS, wrapping).await > 0
            {
                // (TASK-092, A2) nothing to claim while the build wraps up: the crew's blocks near it go (the column under it first)
            } else if (wrapping || endgame) && idle % 5 == 1 {
                let f = B::feet(&dx.io.bot());
                let cells: HashSet<Cell> = dx.crew.job().f.ledger.map.keys().copied().collect();
                if cells.contains(&(f.0, f.1 - 1, f.2)) {
                    let mut g = Box::new(move |_: &mut GoalCx<'_>, x: i32, y: i32, z: i32| {
                        !cells.contains(&(x, y - 1, z))
                            && js::hypot2(f64::from(x - f.0), f64::from(z - f.2)) <= 6.0
                    });
                    mv.goto(
                        [f.0, f.1, f.2],
                        GotoOpts {
                            goal: Some(&mut *g),
                            cancel: dx.cancel.c.clone(),
                            max_nodes: 2000.0,
                            tries: 1,
                            ..GotoOpts::default()
                        },
                    )
                    .await;
                }
            }
            let label = if stage == Stage::Settle {
                "other: settle".to_string()
            } else {
                let nw = dx.crew.job().nothing_why.clone().unwrap_or_default();
                format!(
                    "wait: nothing to claim ({})",
                    super::work::head(&hash_digits(&nw), 40)
                )
            };
            dx.sleep(
                if stage == Stage::Settle {
                    1000.0
                } else {
                    400.0
                },
                &label,
            )
            .await;
            let t2 = dx.now();
            {
                // (TASK-092, A1 diagnostics) idle seconds by the claim's last reason (`idleBy:<reason>`, the stats line)
                let mut job = dx.crew.job();
                time_add(&mut job, "idle", t2 - ti);
                let why = if stage == Stage::Settle {
                    "settle".to_string()
                } else {
                    let nw = job.nothing_why.clone().unwrap_or_default();
                    super::work::head(&hash_digits(&nw), 32)
                };
                stat_add(&mut job, &format!("idleBy:{why}"), (t2 - ti) / 1000.0);
            }
            continue;
        }
        idle = 0;
        let Some(Claim::Work {
            station,
            tasks,
            run,
        }) = cl
        else {
            continue;
        };
        {
            let now = dx.now();
            let ta = dx.crew.ds().toss_at.get(&name).copied().unwrap_or(0.0);
            if dx.hands.free_slots() < 6.0 && now - ta > 30000.0 {
                dx.crew.ds().toss_at.set(name.clone(), now);
                {
                    let mut bot = dx.io.bot();
                    let p = B::pos(&bot);
                    let (ddx, ddz) = (
                        f64::from(station.0) + 0.5 - p[0],
                        f64::from(station.2) + 0.5 - p[2],
                    );
                    bot.look(crate::act::jsmath::atan2(ddx, ddz), 0.3, true);
                }
                let mut kr = super::trips::keep_rubble(dx);
                supply::drop_rubble(&dx.hands, &mut |n, c| kr.keep(n, c), 6.0).await;
            }
        }
        chain = None;
        let w = dx.pz_begin("work");
        let t = dx.within(&dx.cancel, 180000.0);
        let res: Vec<Done> = work(dx, mv, station, &tasks, &t).await;
        dx.pz_end(w);
        {
            let placed: Vec<Cell> = res
                .iter()
                .filter(|r| r.ok && r.tk.kind == Kind::Place)
                .map(|r| (r.tk.x, r.tk.y, r.tk.z))
                .collect();
            if !placed.is_empty() && super::runs_on() {
                chain = Some(Prev {
                    station,
                    placed,
                    dir: run,
                });
            }
        }
        if let Some(bad) = res.iter().find(|r| !r.ok) {
            if !res.iter().any(|r| r.ok) {
                dx.pz_failed(&format!("{}: {}", bad.tk.kind.name(), why_s(&bad.why)));
            }
        }
        if res.iter().any(|r| r.ok) {
            progress(dx);
            untell(dx);
        }
        if super::trace_on() {
            let mut by: Counts = Counts::new();
            for r in &res {
                let k = format!(
                    "{}:{}",
                    r.tk.kind.name(),
                    if r.ok {
                        "ok".to_string()
                    } else {
                        super::work::head(&hash_digits(&why_s(&r.why)), 50)
                    }
                );
                crate::work::ordmap::bump(&mut by, &k, 1.0);
            }
            dx.say(&format!(
                "[trace] {name} at {},{},{} ({} tasks): {}",
                station.0,
                station.1,
                station.2,
                tasks.len(),
                pure::counts_str(&by)
            ));
        }
        let mut job = dx.crew.job();
        let now = job.ms();
        job.report(&name, &res, now);
    }
    None
}

/// `String(s).replace(/-?\d+/g, '#')`
fn hash_digits(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() || (b[i] == '-' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            out.push('#');
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// `job.resurvey(bot, why)` with this bot's view.
fn resurvey(dx: &Dx, mv: &Mover<DriveHooks>) {
    let pn = pool_names(dx);
    let mine: HashSet<Cell> = mv.mine.keys().copied().collect();
    let bot = dx.io.bot();
    let mut job = dx.crew.job();
    let why = format!("{}: stage {} done", dx.name, job.stage.name());
    let jr: &mut crate::build::job::BuildJob = &mut job;
    let errs = {
        let mut b = dbot(dx, &bot, jr, pn, &mv.facts, &mine);
        jr.resurvey(&mut b, &why);
        b.errors
    };
    drop(job);
    for e in errs {
        dx.say(&format!("{}: survey failed: {e}", dx.name));
    }
}

/// The claim (claimNext along the last run first): the peers that can spare an item asked before the job is borrowed.
fn claim_now(
    dx: &Dx,
    mv: &Mover<DriveHooks>,
    have: &Counts,
    my_skip: &crate::work::ordmap::OrdMap<String, f64>,
    chain: Option<&Prev>,
) -> Option<Claim<crate::build::place::Way, crate::build::place::Clickable>> {
    let name = dx.name.clone();
    let pn = pool_names(dx);
    let mine: HashSet<Cell> = mv.mine.keys().copied().collect();
    let bot = dx.io.bot();
    let now_d = bot.act.at.wall;
    let out_of = dx.crew.ds().out_of.clone();
    let gate = dx.crew.ds().gate.inside.clone();
    let pool_guard = dx.crew.pool.as_ref().map(|p| lk(p));
    let mut job = dx.crew.job();
    // peerHas(it) for the items the skip asks it of (out at the chest, none carried)
    let mut peer: HashMap<String, bool> = HashMap::new();
    if let Some(mut pg) = pool_guard {
        let asks: Vec<String> = out_of
            .iter()
            .filter(|(it, t)| **t > now_d && !(get_count(have, it) > 0.0))
            .map(|(it, _)| it.clone())
            .collect();
        if !asks.is_empty() {
            let jv = JobView {
                job: RefCell::new(&mut job),
                gate,
                crew: &dx.crew,
            };
            let hb = HeldBots {
                crew: &dx.crew,
                me: &name,
                bot: &bot,
            };
            for it in asks {
                let v = pg.can_spare(&name, &it, &jv, &hb);
                peer.insert(it, v);
            }
        }
    }
    let now = job.ms();
    let jr: &mut crate::build::job::BuildJob = &mut job;
    let mut b = dbot(dx, &bot, jr, pn, &mv.facts, &mine);
    let has = |it: &str| get_count(have, it);
    let mut out = None;
    if let Some(prev) = chain {
        out = dx.pz_sync("claim next", || {
            jr.claim_next(&mut b, &name, prev, &has, now)
        });
    }
    if out.is_none() {
        let skip = |it: &str| {
            (out_of.get(&it.to_string()).copied().unwrap_or(0.0) > now_d
                && !(get_count(have, it) > 0.0)
                && !peer.get(it).copied().unwrap_or(false))
                || my_skip.get(&it.to_string()).copied().unwrap_or(0.0) > now_d
        };
        out = dx.pz_sync("claim", || jr.claim(&mut b, &name, now, &has, &skip));
    }
    out
}

/// The claims' minute line (`claimWhy`, tasks per claim, the place claims' averages).
fn claim_stats(
    dx: &Dx,
    cl: &Option<Claim<crate::build::place::Way, crate::build::place::Clickable>>,
) {
    let w = match cl {
        None => "nothing".to_string(),
        Some(Claim::Need(n)) => format!(
            "need {}",
            n.iter()
                .take(3)
                .map(|e| e.0.clone())
                .collect::<Vec<_>>()
                .join("+")
        ),
        Some(Claim::MoveOff) => "move off".into(),
        Some(Claim::Work { .. }) => "work".into(),
    };
    let now = dx.now();
    let line = {
        let mut ds = dx.crew.ds();
        crate::work::ordmap::bump(&mut ds.claim_why, &w, 1.0);
        if let Some(Claim::Work { tasks, .. }) = cl {
            ds.claim_tasks += tasks.len() as f64;
            ds.claim_tasks_n += 1.0;
        }
        if now - ds.claim_why_at > 60000.0 {
            ds.claim_why_at = now;
            let o = pure::counts_str(&ds.claim_why);
            let per = if ds.claim_tasks_n != 0.0 {
                pure::fx1(ds.claim_tasks / ds.claim_tasks_n)
            } else {
                "0".into()
            };
            ds.claim_why = Counts::new();
            ds.claim_tasks = 0.0;
            ds.claim_tasks_n = 0.0;
            Some((o, per))
        } else {
            None
        }
    };
    let Some((o, per)) = line else { return };
    let ps = {
        let mut job = dx.crew.job();
        job.pstat.take()
    };
    let pl = match ps {
        Some(ps) if ps.n != 0.0 => format!(
            "; place claims {}: ready {}, doable {}, batch {}, doable in reach of the stance {}, of them no click from it {}",
            js::num_str(ps.n),
            crate::build::mover::to_fixed(ps.ready / ps.n, 0),
            crate::build::mover::to_fixed(ps.doable / ps.n, 0),
            pure::fx1(ps.batch / ps.n),
            pure::fx1(ps.reach / ps.n),
            pure::fx1(ps.no_way / ps.n)
        ),
        _ => String::new(),
    };
    dx.say(&format!(
        "claims in the last minute: {o}; {per} tasks per claim{pl}"
    ));
}

/// The hand-back without the pool: items the chest is out of that this bot carries and has not placed for two minutes go back into the
/// chest. True when it went (the loop continues).
async fn hand_back(dx: &Dx, mv: &mut Mover<DriveHooks>) -> bool {
    let name = dx.name.clone();
    let now = dx.now();
    {
        let ds = dx.crew.ds();
        if !ds.out_of_ever
            || ds.sites.is_empty()
            || now - ds.hand_at.get(&name).copied().unwrap_or(0.0) <= 120000.0
        {
            return false;
        }
    }
    dx.crew.ds().hand_at.set(name.clone(), now);
    let mine = dx.crew.job().used.get(&name).cloned().unwrap_or_default();
    let inv = dx.hands.carried();
    let mut sn = dx.crew.job().sector_needs(&name);
    {
        let job = dx.crew.job();
        let left = job
            .tasks
            .values()
            .filter(|t| t.get().kind == Kind::Place)
            .count();
        if left < 2000 {
            let me = B::feet(&dx.io.bot());
            sn = Counts::new();
            for t in job.tasks.values() {
                let t = t.get();
                if t.kind != Kind::Place
                    || (t.x - me.0).abs() > 12
                    || (t.z - me.2).abs() > 12
                    || (t.y - me.1).abs() > 8
                {
                    continue;
                }
                if let Some(it) = job.item_of(&t) {
                    crate::work::ordmap::bump(&mut sn, &it, 1.0);
                }
            }
        }
    }
    let give: Vec<String> = {
        let ds = dx.crew.ds();
        let bot = dx.io.bot();
        ds.out_of
            .iter()
            .filter(|(it, t)| {
                **t > now
                    && get_count(&inv, it) >= (8.0f64).min(supply::stack_of_bot(&bot, it))
                    && !(get_count(&sn, it) > 0.0)
                    && now - mine.get(*it).copied().unwrap_or(0.0) > 120000.0
            })
            .map(|(it, _)| it.clone())
            .collect()
    };
    let Some(s0) = dx.crew.ds().sites.first().cloned() else {
        return false;
    };
    let room = (dx.crew.ds().gate.inside_at((s0.x, s0.y, s0.z)).len() as f64) < super::supply_par();
    if give.is_empty() || !room {
        return false;
    }
    settle(dx, mv, None, "hand-back").await;
    {
        let mut ds = dx.crew.ds();
        ds.gate.at.insert(name.clone(), (s0.x, s0.y, s0.z));
        ds.gate.add(&name);
    }
    let th = dx.now();
    let t = dx.within(&dx.cancel, 120000.0);
    let r = goto_near(mv, (s0.x, s0.y, s0.z), &t).await;
    if r.ok {
        let mut s = s0.clone();
        match supply::deposit(&dx.hands, &mut s, &give).await {
            Ok(back) => {
                if let Some(x) = dx.crew.ds().sites.first_mut() {
                    x.holds_all = s.holds_all.clone();
                    x.holds_at = s.holds_at;
                }
                {
                    let mut ds = dx.crew.ds();
                    for (it, _) in &back {
                        ds.out_of.delete(it);
                    }
                }
                dx.say(&format!(
                    "{name}: handed back {} for the others",
                    pure::counts_str(&back)
                ));
            }
            Err(e) => dx.say(&format!("{name}: hand-back failed: {e}")),
        }
    }
    dx.crew.ds().gate.delete(&name);
    let t2 = dx.now();
    time_add(&mut dx.crew.job(), "trip", t2 - th);
    true
}

/// `clearByPit(job, name, bot, mv, cancel, work)`: this bot works the pit job's units through the work layer until the pit is finished.
async fn clear_by_pit(dx: &Dx, pw: &dyn PitWork) -> Option<String> {
    let name = dx.name.clone();
    {
        let mut ds = dx.crew.ds();
        if !ds.in_pit.contains(&name) {
            ds.in_pit.push(name.clone());
        }
    }
    let round = dx.crew.job().pit_rounds;
    {
        let now = dx.now();
        let mut ds = dx.crew.ds();
        if !ds.pit.on || ds.pit.round != round {
            ds.pit = super::PitWatch {
                on: true,
                seen_done: -1.0,
                seen_at: now,
                ends: 0.0,
                round,
            };
        }
    }
    let res = pw.run(dx, dx.cancel.clone()).await;
    dx.crew.ds().in_pit.retain(|n| *n != name);
    let Some(ended) = res else {
        dx.crew.job().pit_done("no work environment for the bots");
        return None;
    };
    let temps = pw.take_temps(&name, 24);
    super::temps::adopt_work_temps(dx, temps, &mut |_| {});
    {
        let mut kr = super::trips::keep_rubble(dx);
        supply::drop_rubble(&dx.hands, &mut |n, c| kr.keep(n, c), 40.0).await;
    }
    let same = dx.crew.job().pit_rounds == round;
    if same && ended == "finished" {
        dx.crew.job().pit_done(&format!("{name}: {ended}"));
    } else if !["died", "disconnected", "cancelled", "wrong_dimension"].contains(&ended.as_str()) {
        let (n, bots) = {
            let mut ds = dx.crew.ds();
            ds.pit.ends += 1.0;
            (ds.pit.ends, dx.crew.job().bots.len().max(1))
        };
        dx.say(&format!("{name}: pit worker ended {ended}"));
        if n > 6.0 * bots as f64 {
            dx.crew.job().pit_done(&format!(
                "{} worker ends without the pit finishing",
                js::num_str(n)
            ));
        }
        dx.sleep(3000.0, "retry: pit worker ended").await;
    }
    Some(ended)
}

/// A pit-stall check: a pit that has finished no unit for PIT_STALL_MS is wrapped up (the JS's 10 s interval, run from the loop).
pub fn pit_watch(crew: &Crew, now: f64, done: f64, finished: bool) -> bool {
    let mut ds = crew.ds();
    if !ds.pit.on {
        return false;
    }
    if done != ds.pit.seen_done || finished {
        ds.pit.seen_done = done;
        ds.pit.seen_at = now;
        return false;
    }
    if now - ds.pit.seen_at > super::pit_stall_ms() {
        ds.pit.on = false;
        return true;
    }
    false
}

#[allow(dead_code)]
fn _send_check(crew: Arc<Crew>, io: Arc<Io>, rules: Arc<Rules>) {
    fn send<T: Send>(_: &T) {}
    let f = drive(crew, "a", io, rules, DriveOpts::default());
    send(&f);
}

#[allow(dead_code)]
type Unused = (Arc<Mutex<FeedState>>, Option<Vec<Done>>);
