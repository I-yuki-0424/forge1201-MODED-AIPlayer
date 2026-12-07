//! drive.js's event handlers as explicit feeds from the bot's client, run before every poll of the drive ([`Pumped`]): mineflayer's
//! `blockUpdate` (read from the shared world store's section versions, once per crew: [`BlockWatch`]) -> the ledger, the unregistered
//! temporary-block log, the item watch, the machines' pistons (machine.js `attach`); `death` -> the report and the orphaning, the dropped
//! pack; `entitySpawn` / `entityGone` / `playerCollect` -> the item watch and the pool's taps; `message` / `actionBar` -> the bed's "spawn
//! set"; the 1 s sampler and the 15 s stall watch on the bot's clock; the pauses' tick and packet feeds; the cancel tokens' flags.
//!
//! Kept differences (in the doc of the port): a block that changes twice between two passes is one update (old -> last); the death report's
//! "last moves" and the mover's `mine.clear()` happen when the drive next runs its own code (the mover is the drive's); `spawnReset` is not
//! an event of the Rust client (the drive never sees it); the fall guard keeps no `lastStop` (its report lines are left out, as in JS when
//! it is null).

use super::bot as B;
use super::{lk, Crew, DropRec, Dx};
use crate::bot::Bot;
use crate::build::ledger::Cell;
use crate::build::state as S;
use crate::client::state::Event;
use crate::work::js;
use crate::work::ordmap::Counts;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

/// The crew's one reading of block updates: per section of the region around the box, its version and its states.
#[derive(Default)]
pub struct BlockWatch {
    secs: HashMap<(i32, i32, i32), (u64, Vec<u32>)>,
    log: VecDeque<(u64, Cell, u32, u32)>,
    seq: u64,
    last: f64,
}

/// What the pump keeps of one bot between passes.
#[derive(Default)]
pub struct FeedState {
    /// "spawn point set" messages heard (bedSpawn counts the new ones)
    pub spawn_said: u64,
    /// deaths not yet reported by the drive: (feet, the three cells there, stage)
    pub deaths: Vec<(Option<Cell>, String, String)>,
    /// a death since the drive last cleared its mover's `mine`
    pub mine_clear: bool,
    pub last_pack: Counts,
    pub sampler_at: f64,
    pub loose_log: f64,
    pub stall_check: f64,
    pub stall_at: f64,
    pub block_seq: u64,
    pub stepped: u64,
    /// the mover's trace (its `trace_sink`)
    pub trace: Arc<Mutex<VecDeque<String>>>,
}

impl BlockWatch {
    /// The changes since the last poll (a section seen for the first time gives none).
    fn poll(
        &mut self,
        world: &crate::world::World,
        bx: [i32; 3],
        size: [i32; 3],
        min_y: i32,
        height: i32,
        now: f64,
    ) {
        if now - self.last < 25.0 && self.last != 0.0 {
            return;
        }
        self.last = now;
        let m = 24;
        let (x0, x1) = ((bx[0] - m) >> 4, (bx[0] + size[0] + m) >> 4);
        let (z0, z1) = ((bx[2] - m) >> 4, (bx[2] + size[2] + m) >> 4);
        let ylo = (bx[1] - m).max(min_y);
        let yhi = (bx[1] + size[1] + m).min(min_y + height - 1);
        if yhi < ylo {
            return;
        }
        let (s0, s1) = ((ylo - min_y) >> 4, (yhi - min_y) >> 4);
        let mut snap = world.snapshot();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                for sy in s0..=s1 {
                    let k = (cx, sy, cz);
                    let Some(v) = world.version(cx, sy as usize, cz) else {
                        self.secs.remove(&k);
                        continue;
                    };
                    if self.secs.get(&k).is_some_and(|e| e.0 == v) {
                        continue;
                    }
                    snap.refresh();
                    let mut states = Vec::with_capacity(4096);
                    let by = min_y + sy * 16;
                    for y in 0..16 {
                        for z in 0..16 {
                            for x in 0..16 {
                                states.push(
                                    snap.state(cx * 16 + x, by + y, cz * 16 + z).unwrap_or(0),
                                );
                            }
                        }
                    }
                    if let Some((_, old)) = self.secs.get(&k) {
                        for (i, (a, b)) in old.iter().zip(states.iter()).enumerate() {
                            if a != b {
                                let (x, y, z) =
                                    (i as i32 % 16, i as i32 / 256, (i as i32 / 16) % 16);
                                self.seq += 1;
                                self.log.push_back((
                                    self.seq,
                                    (cx * 16 + x, by + y, cz * 16 + z),
                                    *a,
                                    *b,
                                ));
                            }
                        }
                    }
                    self.secs.insert(k, (v, states));
                }
            }
        }
        while self.log.len() > 8192 {
            self.log.pop_front();
        }
    }
    fn since(&self, seq: u64) -> Vec<(u64, Cell, u32, u32)> {
        self.log.iter().filter(|e| e.0 > seq).copied().collect()
    }
}

/// The pump of one bot (the drive's handlers).
pub struct Pump {
    pub dx: Dx,
}

impl Pump {
    /// Before a poll of the drive: the events, the block updates, the clock checks; then the tokens' flags (without the bot's lock).
    pub fn before(&mut self) {
        let dx = &self.dx;
        let now;
        {
            let mut bot = dx.io.bot();
            now = bot.act.at.wall;
            let events = bot.session.state.take_events();
            for e in events {
                self.event(&bot, &e, now);
            }
            self.blocks(&bot, now);
            self.items_seen(&bot);
            self.clock(&bot, now);
            let stepped = bot.stats.stepped;
            let pos = B::pos(&bot);
            let mut fs = lk(&dx.fs);
            if stepped > fs.stepped {
                fs.stepped = stepped;
                drop(fs);
                if let Some(p) = &dx.crew.pauses {
                    lk(p).tick(&dx.name, Some(pos));
                }
            }
            lk(&dx.crew.snaps).set(dx.name.clone(), super::hooks::snap_of(&bot));
            let _ = &mut bot;
        }
        let toks: Vec<super::Tok> = lk(&dx.toks).clone();
        let mut done = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            if t.is(now) {
                done.push(i);
            }
        }
        if !done.is_empty() {
            let mut l = lk(&dx.toks);
            l.retain(|t| !t.c.is_set());
        }
    }

    /// After a poll: the action packets the drive sent in it (pauses.js's packet hook).
    pub fn after(&mut self, n0: usize) {
        let Some(p) = &self.dx.crew.pauses else {
            return;
        };
        let names: Vec<(&'static str, Option<f64>)> = {
            let bot = self.dx.io.bot();
            bot.out
                .iter()
                .skip(n0)
                .map(|p| {
                    let st = match p {
                        crate::proto::v767::play_s::Packet::BlockDig(d) => {
                            Some(f64::from(d.status))
                        }
                        _ => None,
                    };
                    (p.name(), st)
                })
                .collect()
        };
        let mut pz = lk(p);
        for (n, st) in names {
            pz.packet(&self.dx.name, n, st);
        }
    }

    fn event(&self, bot: &Bot, e: &Event, now: f64) {
        let dx = &self.dx;
        let reg = &bot.kit.reg;
        match e {
            Event::Death => self.died(bot, now),
            Event::EntitySpawn(id) => {
                let Some(ent) = bot.session.state.entity(*id) else {
                    return;
                };
                if ent.name(reg) != Some("item") {
                    return;
                }
                let item = ent.dropped_item(reg).and_then(|s| {
                    let a = s.anon1.as_ref()?;
                    let d = reg.item(u32::try_from(a.item_id).ok()?)?;
                    Some((d.name.clone(), f64::from(s.item_count)))
                });
                let drops: Vec<crate::build::items::Death> = dx
                    .crew
                    .ds()
                    .drops
                    .iter()
                    .map(|d| crate::build::items::Death {
                        x: f64::from(d.x),
                        y: f64::from(d.y),
                        z: f64::from(d.z),
                        at: d.at,
                        by: d.by.clone(),
                    })
                    .collect();
                lk(&dx.crew.watch).spawn(&dx.name, i64::from(*id), ent.position, item, &drops);
                if let Some(t) = &dx.hands.taps {
                    lk(t).spawned(i64::from(*id), now);
                }
            }
            Event::EntityGone(id) => lk(&dx.crew.watch).lost(&dx.name, i64::from(*id)),
            Event::PlayerCollect {
                collector,
                collected,
            } => {
                let st = &bot.session.state;
                let who = st.entity(*collector).and_then(|c| {
                    c.username
                        .clone()
                        .or_else(|| c.name(reg).map(str::to_string))
                });
                let job = dx.crew.job();
                let crew = |n: &str| job.bots.has(&n.to_string());
                lk(&dx.crew.watch).collected(i64::from(*collected), who.as_deref(), &crew);
                drop(job);
                if let Some(t) = &dx.hands.taps {
                    let pos = st.entity(*collected).map_or([0.0; 3], |c| c.position);
                    lk(t).collected(crate::build::supply::Collect {
                        collected: i64::from(*collected),
                        by: who.unwrap_or_else(|| "?".into()),
                        pos,
                        at: now,
                    });
                }
            }
            Event::Message(m) => {
                let t = m.translate.clone().unwrap_or_default().to_lowercase();
                if t.contains("set_spawn")
                    || t.contains("respawn point set")
                    || t.contains("spawn point set")
                {
                    lk(&dx.fs).spawn_said += 1;
                }
            }
            _ => {}
        }
    }

    /// `onDeath` (the report, finished by the drive) and `onDied` (the orphaning, the dropped pack).
    fn died(&self, bot: &Bot, now: f64) {
        let dx = &self.dx;
        let f = B::has_entity(bot).then(|| B::feet(bot));
        let around = match f {
            Some(f) => [-1, 0, 1]
                .iter()
                .map(|dy| {
                    B::seen(bot, (f.0, f.1 + dy, f.2)).map_or("undefined".to_string(), |s| s.name)
                })
                .collect::<Vec<_>>()
                .join("/"),
            None => "?".into(),
        };
        let stage = {
            let mut job = dx.crew.job();
            super::stat_add(&mut job, "deaths", 1.0);
            job.stage.name().to_string()
        };
        {
            let mut fs = lk(&dx.fs);
            fs.deaths.push((f, around, stage));
            fs.mine_clear = true;
        }
        dx.crew.job().orphan_of(&dx.name, "died");
        if B::has_entity(bot) {
            let p = B::pos(bot);
            let last = lk(&dx.fs).last_pack.clone();
            let n: f64 = last.iter().map(|e| e.1).sum();
            {
                let mut ds = dx.crew.ds();
                ds.drops.push(DropRec {
                    x: p[0].floor() as i32,
                    y: p[1].floor() as i32,
                    z: p[2].floor() as i32,
                    at: now,
                    by: dx.name.clone(),
                    items: last,
                    n,
                    claimed: None,
                    done: false,
                });
            }
            let mut job = dx.crew.job();
            super::stat_bump(&mut job, "drops", "packs", 1.0);
            super::stat_bump(&mut job, "drops", "dropped", n);
        }
    }

    /// The block updates since this bot's last look.
    fn blocks(&self, bot: &Bot, now: f64) {
        let dx = &self.dx;
        let Some(world) = bot.session.world() else {
            return;
        };
        let (bx, size) = {
            let job = dx.crew.job();
            (job.t.bx, job.t.size)
        };
        let g = &bot.session.state.game;
        let (min_y, height) = (g.min_y.unwrap_or(-64), g.height.unwrap_or(384));
        let changes = {
            let mut w = lk(&dx.crew.blocks);
            w.poll(world, bx, size, min_y, height, now);
            let seq = lk(&dx.fs).block_seq;
            let ch = w.since(seq);
            if let Some(l) = ch.last() {
                lk(&dx.fs).block_seq = l.0;
            }
            ch
        };
        let reg = &bot.kit.reg;
        for (_, c, o, n) in changes {
            let on = reg.state_name(o).to_string();
            let nn = reg.state_name(n).to_string();
            self.block(bot, c, &on, &nn, (o, n), now);
        }
    }

    /// `onBlock` of the drive, items.js and machine.js for one update.
    fn block(&self, bot: &Bot, c: Cell, old: &str, new: &str, ids: (u32, u32), now: f64) {
        let dx = &self.dx;
        let (inside, pit) = {
            let mut job = dx.crew.job();
            if job.f.ledger.size() > 0 {
                job.f.ledger.observe(c, new);
            }
            (
                job.t.inside(c.0, c.1, c.2),
                job.pit_phase.as_ref().is_some_and(|p| !p.done),
            )
        };
        // (TASK-092, A2) a placed cell the world emptied is a place task again at once
        if inside && !pit && dx.crew.ds().in_pit.is_empty() {
            dx.crew.job().repair(c, old, new);
        }
        if inside {
            lk(&dx.crew.watch).block(
                [i64::from(c.0), i64::from(c.1), i64::from(c.2)],
                Some(old),
                Some(new),
            );
            self.machine(bot, c, old, new, ids, now);
        }
        // the unregistered temporary block
        if !dx.crew.temp_kinds().iter().any(|k| k == new)
            || old == new
            || dx.crew.job().f.ledger.get(c).is_some()
        {
            return;
        }
        if pit || !dx.crew.ds().in_pit.is_empty() {
            return;
        }
        let p = B::pos(bot);
        let near = js::hypot3(
            p[0] - f64::from(c.0) - 0.5,
            p[1] - f64::from(c.1),
            p[2] - f64::from(c.2) - 0.5,
        ) <= 5.0;
        // (TASK-092, A2) a temporary kind the blueprint does not want, put there by this bot outside the ledger (a reflex, a fall): the
        // ledger takes it as a released block of the bot, so the crew takes it away (before A2 it stood to the end: "a: no entry")
        {
            let mut job = dx.crew.job();
            let wanted = job.t.inside(c.0, c.1, c.2)
                && S::bare(&job.t.state_of(job.t.idx(c.0, c.1, c.2)).name) == S::bare(new);
            // (or one the ledger had taken away that the world shows again, near or far: a dig the server undid, a chunk sent anew)
            if !wanted && (near || job.f.ledger.hist.has(&c)) {
                job.f.ledger.intend(c, new, "stray", &dx.name);
                job.f.ledger.observe(c, new);
                let why = std::sync::Arc::<str>::from("stray: placed outside the ledger");
                let at = job.ms();
                if let Some(e) = job.f.ledger.map.get_mut(&c) {
                    e.released = Some(crate::build::ledger::Mark { at, why });
                }
                job.offer_temps(at, true);
            }
        }
        if !near {
            return;
        }
        let k = super::key(c.0, c.1, c.2);
        let n = {
            let mut ds = dx.crew.ds();
            if ds.unreg.has(&k) {
                return;
            }
            ds.unreg.set(k.clone(), now);
            ds.unreg.len()
        };
        if n <= 40 {
            let tr: Vec<String> = {
                let fs = lk(&dx.fs);
                let t = lk(&fs.trace);
                t.iter().rev().take(4).rev().cloned().collect()
            };
            dx.say(&format!(
                "[temps] unregistered {new} at {k} beside {} (was {old}; held {}); last moves {}",
                dx.name,
                bot.inv
                    .held()
                    .map_or("nothing".to_string(), |h| h.name.to_string()),
                tr.join(" | ")
            ));
        }
    }

    /// machine.js `attach`'s handler: a piston of the build that fires, a cell that turns into moving_piston.
    fn machine(&self, bot: &Bot, c: Cell, old: &str, new: &str, ids: (u32, u32), now: f64) {
        let dx = &self.dx;
        let what = if new == "moving_piston" && old != "moving_piston" {
            "moved"
        } else if new.ends_with("piston") && old == new {
            let reg = &bot.kit.reg;
            let (a, b) = (
                crate::build::facts::seen_of(reg, ids.0),
                crate::build::facts::seen_of(reg, ids.1),
            );
            match (a.prop("extended"), b.prop("extended")) {
                (Some(x), Some(y)) if x != y => {
                    if y == "true" {
                        "extended"
                    } else {
                        "retracted"
                    }
                }
                _ => return,
            }
        } else {
            return;
        };
        let k = super::key(c.0, c.1, c.2);
        let sk = format!("{k} {what}");
        {
            let mut ds = dx.crew.ds();
            if now - ds.machine_seen.get(&sk).copied().unwrap_or(0.0) < 1000.0 {
                return;
            }
            ds.machine_seen.set(sk, now);
            if ds.machine_seen.len() > 5000 {
                ds.machine_seen.clear();
            }
        }
        let t = dx.crew.job().t.clone();
        let m = crate::build::machine::machines(&t);
        let powered = m.gate.keys().any(|i| {
            let cc = t.cell(*i);
            B::seen(bot, (cc[0], cc[1], cc[2]))
                .is_some_and(|q| S::bare(&q.name) == S::bare(&t.state_of(*i).name))
        });
        let mut job = dx.crew.job();
        if job.stats.get(&"machine".to_string()).is_none() {
            for k in ["moved", "fires", "movedPowered", "firesPowered"] {
                super::stat_bump(&mut job, "machine", k, 0.0);
            }
        }
        let key = match (what == "moved", powered) {
            (true, true) => "movedPowered",
            (true, false) => "moved",
            (false, true) => "firesPowered",
            (false, false) => "fires",
        };
        super::stat_bump(&mut job, "machine", key, 1.0);
        let mv = match job.stats.get(&"machine".to_string()) {
            Some(crate::proto::json::Json::Obj(o)) => o
                .iter()
                .find(|e| e.0 == "moved")
                .and_then(|e| e.1.num())
                .unwrap_or(0.0),
            _ => 0.0,
        };
        super::stat_set(&mut job, "machineMoved", crate::proto::json::Json::Num(mv));
        drop(job);
        let n = {
            let mut ds = dx.crew.ds();
            ds.machine_log += 1.0;
            ds.machine_log
        };
        if n > 40.0 {
            return;
        }
        let mut near = Vec::new();
        for ddx in -2..=2 {
            for ddy in -2..=2 {
                for ddz in -2..=2 {
                    let Some(q) = B::seen(bot, (c.0 + ddx, c.1 + ddy, c.2 + ddz)) else {
                        continue;
                    };
                    if !crate::build::machine::is_part(&q.name) || q.name.contains("piston") {
                        continue;
                    }
                    let live = if crate::build::machine::is_source_name(&q.name) {
                        q.prop("lit") != Some("false")
                    } else {
                        q.prop("powered") == Some("true")
                            || js::number_or(q.prop("power"), 0.0) > 0.0
                            || q.prop("lit") == Some("true")
                    };
                    if live {
                        near.push(format!(
                            "{}{} {ddx},{ddy},{ddz}",
                            q.name,
                            q.prop("power").map_or(String::new(), |p| format!("({p})"))
                        ));
                    }
                }
            }
        }
        near.truncate(8);
        dx.say(&format!(
            "[machine] {what} at {k} (was {}; {}); powered near it: {}",
            if old.is_empty() { "?" } else { old },
            if powered {
                "a power source of the build stands"
            } else {
                "mid-build: no power source of the build placed yet"
            },
            if near.is_empty() {
                "nothing seen".to_string()
            } else {
                near.join(", ")
            }
        ));
    }

    /// The item watch's records whose entity is this bot's (`r.ent`, read live in JS).
    fn items_seen(&self, bot: &Bot) {
        let dx = &self.dx;
        let reg = &bot.kit.reg;
        let ids: Vec<i64> = lk(&dx.crew.watch)
            .recs
            .values()
            .filter(|r| r.fate.is_none() && r.ent.as_ref().is_some_and(|e| e.of == dx.name))
            .filter_map(|r| r.id.parse().ok())
            .collect();
        for id in ids {
            let Ok(i) = i32::try_from(id) else { continue };
            let Some(ent) = bot.session.state.entity(i) else {
                continue;
            };
            let item = ent.dropped_item(reg).and_then(|s| {
                let a = s.anon1.as_ref()?;
                let d = reg.item(u32::try_from(a.item_id).ok()?)?;
                Some((d.name.clone(), f64::from(s.item_count)))
            });
            lk(&dx.crew.watch).seen(&dx.name, id, ent.position, item);
        }
    }

    /// The 1 s sampler and the 15 s stall watch.
    fn clock(&self, bot: &Bot, now: f64) {
        let dx = &self.dx;
        let due = {
            let mut fs = lk(&dx.fs);
            if now - fs.sampler_at >= 1000.0 {
                fs.sampler_at = now;
                true
            } else {
                false
            }
        };
        if due {
            let refresh = {
                let mut ds = dx.crew.ds();
                if now - ds.w_ref_at >= 900.0 {
                    ds.w_ref_at = now;
                    true
                } else {
                    false
                }
            };
            if refresh {
                lk(&dx.crew.watch).refresh();
            }
            let pack = crate::build::supply::carried(&crate::build::supply::pack(bot));
            lk(&dx.fs).last_pack = pack.clone();
            dx.crew.ds().packs.set(dx.name.clone(), pack);
            if B::has_entity(bot) {
                let f = B::feet(bot);
                let (n, last) = {
                    let mut job = dx.crew.job();
                    if job.f.ledger.size() > 0 {
                        let n = job.f.ledger.sample(&dx.name, Some(f));
                        (n, job.f.ledger.last_loose.join("; "))
                    } else {
                        (0, String::new())
                    }
                };
                let log = {
                    let mut fs = lk(&dx.fs);
                    if n > 2 && now - fs.loose_log > 60000.0 {
                        fs.loose_log = now;
                        true
                    } else {
                        false
                    }
                };
                if log {
                    let tr: Vec<String> = {
                        let fs = lk(&dx.fs);
                        let t = lk(&fs.trace);
                        t.iter().rev().take(3).rev().cloned().collect()
                    };
                    dx.say(&format!(
                        "[temps] {} at {},{},{} holds {n} beyond its column: {last}; last moves {}",
                        dx.name,
                        f.0,
                        f.1,
                        f.2,
                        tr.join(" | ")
                    ));
                }
            }
        }
        let stall = {
            let mut fs = lk(&dx.fs);
            if now - fs.stall_check >= 15000.0 {
                fs.stall_check = now;
                true
            } else {
                false
            }
        };
        if stall {
            let o = dx
                .crew
                .pauses
                .as_ref()
                .and_then(|p| lk(p).open(&dx.name, None));
            let Some(o) = o.filter(|o| o.ms >= 60000.0) else {
                lk(&dx.fs).stall_at = 0.0;
                return;
            };
            {
                let mut fs = lk(&dx.fs);
                if fs.stall_at != 0.0 {
                    return;
                }
                fs.stall_at = now;
            }
            super::stat_add(&mut dx.crew.job(), "stalls", 1.0);
            let p = B::pos(bot);
            let c = &bot.act.body.controls;
            let ctl: Vec<&str> = [
                ("forward", c.forward),
                ("back", c.back),
                ("left", c.left),
                ("right", c.right),
                ("jump", c.jump),
                ("sneak", c.sneak),
            ]
            .iter()
            .filter(|x| x.1)
            .map(|x| x.0)
            .collect();
            let tr: Vec<String> = {
                let fs = lk(&dx.fs);
                let t = lk(&fs.trace);
                t.iter().rev().take(4).rev().cloned().collect()
            };
            let guard = bot
                .act
                .body
                .guard
                .as_ref()
                .map_or(String::new(), |g| format!("; guard held {}", g.stops));
            dx.say(&format!(
                "[stall] {} no action for {} s at {},{},{} in {}{}{}; controls {}{guard}; {}",
                dx.name,
                js::num_str(aipcore::jsmath::round(o.ms / 1000.0)),
                super::pure::fx2(p[0]),
                super::pure::fx2(p[1]),
                super::pure::fx2(p[2]),
                if o.stack.is_empty() {
                    "-".to_string()
                } else {
                    o.stack.join(" > ")
                },
                o.sub.map_or(String::new(), |s| format!(" ({s})")),
                o.fail.map_or(String::new(), |f| format!(", after {f}")),
                if ctl.is_empty() {
                    "none".to_string()
                } else {
                    ctl.join("+")
                },
                tr.join(" | ")
            ));
        }
    }
}

/// The drive's future with its pump: the handlers run before every poll.
pub struct Pumped<F: Future + Send> {
    pub inner: Pin<Box<F>>,
    pub pump: Pump,
}
impl<F: Future + Send> Future for Pumped<F> {
    type Output = F::Output;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let me = self.get_mut();
        me.pump.before();
        let n0 = me.pump.dx.io.bot().out.len();
        let r = me.inner.as_mut().poll(cx);
        me.pump.after(n0);
        r
    }
}

/// The crew's members' snapshot of a bot (also used where no pump ran yet).
pub fn publish(crew: &Crew, name: &str, bot: &Bot) {
    lk(&crew.snaps).set(name.to_string(), super::hooks::snap_of(bot));
}
