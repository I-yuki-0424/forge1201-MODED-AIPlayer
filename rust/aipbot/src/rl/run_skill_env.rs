//! src/rl/run_skill_env.js: the skill-level environment process (RL-TRAINING-v2, env v3.x): one group of bots in one world, one RL step =
//! one action-layer command chosen among K candidates (space.rs), reward v6 from server statistics (reward.rs, progress.rs), episodes of
//! `--days` in-game days with play after death, a new seed-derived start site per bot per episode (SiteBook). Serves the DPOD file API with
//! env_id = global bot index; a bot sends its observation when its previous command ended, so bots step at their own pace.
//!
//! `aipbot rl skills --base train7 --shard 0 --bots 2 --candidates /exchange/sites-20261101.json [--days 3]`
//! Environment: MC_HOST MC_PORT RCON_HOST RCON_PORT RCON_PASSWORD RCON_TIMEOUT_MS, RL_BOT_PREFIX (default Train), RL_VIEW_DISTANCE, GAME_SPEED.
//!
//! Fabric 1.21.1 (the Rust bot's version) instead of the JS's Forge 1.20.1: the vocabulary is the 1.21.1 registry's (the JS took
//! minecraft-data 1.20.1 plus the Create table), the server's tick rate is vanilla `/tick rate` (the JS needs tools/tickrate's `tickrate`);
//! the hello carries the sizes, so the learner adapts. Each bot runs on its own thread (the JS runs them on one event loop).

use super::board::{BodyView, LiveBoard};
use super::channel::{LineReader, LineWriter};
use super::damage::DamageLog;
use super::drive::{Drive, Ev};
use super::events::{iso, now_ms, EventLog};
use super::js::{self, Json};
use super::progress::{adv_table, ProgressTracker, Stats};
use super::rcon::Rcon;
use super::reward::{CrafterReward, PEvent, Table, TERMS};
use super::run_env::{envelope, js_number, Endpoints};
use super::space::{self, describe, Clock, Last, SkillSpace, Vocab};
use crate::bot::{Bot, Kit};
use crate::client::state::Event;
use crate::skills::options::Rules;
use crate::skills::world::{standable, Wv};
use crate::skills::{Cancel, ExecOpts, Outcome};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ENV_VERSION: &str = "2026-11-03-skills-v3.2";
pub const DAY: f64 = 24000.0;
/// owner: no start within 500 blocks of a used one or of another bot
pub const SITE_GAP: f64 = 500.0;
pub const GAMERULES: [&str; 9] = [
    "doDaylightCycle true",
    "doMobSpawning true",
    "doImmediateRespawn true",
    "keepInventory false",
    "playersSleepingPercentage 1",
    "announceAdvancements false",
    "sendCommandFeedback false",
    "logAdminCommands false",
    "spawnRadius 0",
];

/// run_skill_env.js `parseArgs`'s options.
#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    pub root: String,
    pub base: String,
    pub bots: f64,
    pub days: f64,
    pub seed: f64,
    pub act_timeout: f64,
    pub shard: f64,
    pub candidates: String,
    pub world: String,
    pub min_logs: f64,
}

fn word(s: &str, max: usize, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || extra.contains(&c))
}

/// run_skill_env.js `parseArgs(argv)` (its error texts).
pub fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut o = Args {
        root: "/exchange".into(),
        base: String::new(),
        bots: 2.0,
        days: 3.0,
        seed: 1.0,
        act_timeout: 600.0,
        shard: 0.0,
        candidates: String::new(),
        world: String::new(),
        min_logs: 12.0,
    };
    let mut i = 0;
    while i < argv.len() {
        let k = argv[i].as_str();
        let Some(v) = argv.get(i + 1) else {
            return Err(format!("bad argument {k}"));
        };
        match k {
            "--root" => o.root = v.clone(),
            "--base" => o.base = v.clone(),
            "--bots" => o.bots = js_number(v),
            "--days" => o.days = js_number(v),
            "--seed" => o.seed = js_number(v),
            "--act-timeout" => o.act_timeout = js_number(v),
            "--shard" => o.shard = js_number(v),
            "--candidates" => o.candidates = v.clone(),
            "--world" => o.world = v.clone(),
            "--min-logs" => o.min_logs = js_number(v),
            _ => return Err(format!("bad argument {k}")),
        }
        i += 2;
    }
    if !word(&o.base, 40, b"") {
        return Err("--base <name> is required ([a-z0-9_-])".into());
    }
    if !(o.bots >= 1.0 && o.bots <= 16.0) {
        return Err("--bots must be 1..16".into());
    }
    if !(o.shard.fract() == 0.0 && o.shard >= 0.0 && o.shard <= 31.0) {
        return Err("--shard must be 0..31".into());
    }
    if !(o.days > 0.0 && o.days <= 100.0) {
        return Err("--days must be in (0, 100]".into());
    }
    if o.candidates.is_empty() {
        return Err("--candidates <site-finder output> is required".into());
    }
    if o.world.is_empty() {
        o.world = format!("{}-s{}", o.base, js::number(o.shard));
    }
    if !word(&o.world, 60, b".") {
        return Err("--world: [a-z0-9_.-]".into());
    }
    Ok(o)
}

/// run_skill_env.js `ring(x, z, r)`: columns out to radius r, nearest first, ties in a fixed order.
pub fn ring(x: i32, z: i32, r: i32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32, i32)> = Vec::new();
    for dx in -r..=r {
        for dz in -r..=r {
            out.push((dx * dx + dz * dz, dx, dz));
        }
    }
    out.sort();
    out.into_iter()
        .map(|(_, dx, dz)| (x + dx, z + dz))
        .collect()
}

/// The start-site candidates of one world, consumed in order; every candidate taken is recorded with its outcome and the state is written
/// before the bot goes there, so a restart never reuses a site.
pub struct SiteBook {
    pub file: PathBuf,
    pub cands: Vec<[f64; 3]>,
    pub seed: Json,
    pub next: usize,
    pub used: Vec<Json>,
}

impl SiteBook {
    pub fn open(file: &Path, candidates: &Json) -> Result<SiteBook, String> {
        let cands = candidates
            .get("sites")
            .items()
            .iter()
            .map(|s| {
                [
                    s.at(0).num().unwrap_or(f64::NAN),
                    s.at(1).num().unwrap_or(f64::NAN),
                    s.at(2).num().unwrap_or(f64::NAN),
                ]
            })
            .collect();
        let seed = candidates.get("seed").clone();
        let st = std::fs::read_to_string(file)
            .ok()
            .and_then(|t| Json::parse(&t).ok());
        if let Some(st) = &st {
            if st.get("seed") != &seed {
                return Err(format!(
                    "{}: seed {}, candidates are for {}",
                    file.display(),
                    js::stringify_lossy(st.get("seed")),
                    js::stringify_lossy(&seed)
                ));
            }
        }
        Ok(SiteBook {
            file: file.to_path_buf(),
            cands,
            seed,
            next: st.as_ref().and_then(|s| s.get("next").num()).unwrap_or(0.0) as usize,
            used: st
                .map(|s| s.get("used").items().to_vec())
                .unwrap_or_default(),
        })
    }
    pub fn left(&self) -> i64 {
        self.cands.len() as i64 - self.next as i64
    }
    /// The next candidate at least SITE_GAP from every point of `avoid`; skipped ones are recorded as used.
    pub fn take(
        &mut self,
        avoid: &[[f64; 2]],
        who: &[(&str, Json)],
    ) -> Result<Option<(usize, f64, f64, f64)>, String> {
        while self.next < self.cands.len() {
            let i = self.next;
            self.next += 1;
            let [x, z, y] = self.cands[i];
            let near = avoid
                .iter()
                .any(|a| aipcore::jsmath::hypot2(a[0] - x, a[1] - z) < SITE_GAP);
            self.mark(
                i,
                if near {
                    "another bot within 500"
                } else {
                    "taken"
                },
                who,
            )?;
            if !near {
                return Ok(Some((i, x, y, z)));
            }
        }
        Ok(None)
    }
    pub fn mark(&mut self, i: usize, outcome: &str, who: &[(&str, Json)]) -> Result<(), String> {
        let found = self
            .used
            .iter_mut()
            .find(|r| r.get("i").num() == Some(i as f64));
        match found {
            Some(Json::Obj(u)) => {
                if let Some(e) = u.iter_mut().find(|(k, _)| k == "outcome") {
                    e.1 = js::s(outcome);
                } else {
                    u.push(("outcome".into(), js::s(outcome)));
                }
            }
            _ => {
                let mut kv = vec![
                    ("i".to_string(), js::int(i as i64)),
                    ("x".into(), js::num(self.cands[i][0])),
                    ("z".into(), js::num(self.cands[i][1])),
                    ("outcome".into(), js::s(outcome)),
                ];
                for (k, v) in who {
                    match kv.iter_mut().find(|(x, _)| x == k) {
                        Some(e) => e.1 = v.clone(),
                        None => kv.push((k.to_string(), v.clone())),
                    }
                }
                kv.push((
                    "t".into(),
                    js::num(aipcore::jsmath::round(now_ms() / 1000.0)),
                ));
                self.used.push(Json::Obj(kv));
            }
        }
        self.save()
    }
    pub fn save(&self) -> Result<(), String> {
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = PathBuf::from(format!("{}.tmp", self.file.display()));
        let st = js::obj(vec![
            ("seed", self.seed.clone()),
            ("next", js::int(self.next as i64)),
            ("used", Json::Arr(self.used.clone())),
        ]);
        std::fs::write(&tmp, js::stringify_lossy(&st) + "\n").map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.file).map_err(|e| e.to_string())
    }
}

/// run_skill_env.js `countLogs(w, x, y0, z, r)`: log blocks within a horizontal radius around (x, z), y0 - 6 ..= y0 + 24, loaded cells only.
pub fn count_logs(w: &mut Wv, x: i32, y0: i32, z: i32, r: i32) -> i64 {
    let mut n = 0;
    for dx in -r..=r {
        for dz in -r..=r {
            if dx * dx + dz * dz > r * r {
                continue;
            }
            for y in y0 - 6..=y0 + 24 {
                if w.name_at(x + dx, y, z + dz)
                    .is_some_and(|s| s.ends_with("_log"))
                {
                    n += 1;
                }
            }
        }
    }
    n
}

/// run_skill_env.js `groundCell(w, x, y0, z, r)`: a dry standable cell on the ground near (x, z), columns nearest first, each scanned from
/// y0 + 30 down to y0 - 20: the first standable cell whose floor is not leaves, a log or fluid (under a canopy the scan passes through).
pub fn ground_cell(w: &mut Wv, x: i32, y0: i32, z: i32, r: i32) -> Option<[i32; 3]> {
    let wet = |s: &str| s.contains("water") || s.contains("lava");
    let dry = |w: &mut Wv, cx: i32, cy: i32, cz: i32| {
        standable(w, cx, cy, cz) && !wet(w.name_at(cx, cy, cz).unwrap_or("")) && {
            let f = w.name_at(cx, cy - 1, cz).unwrap_or("");
            !(f.ends_with("_leaves")
                || f.ends_with("_log")
                || f.ends_with("_wood")
                || wet(f)
                || f.contains("ice"))
        }
    };
    for (cx, cz) in ring(x, z, r) {
        let mut cy = y0 + 30;
        while cy >= y0 - 20 {
            let Some(name) = w.name_at(cx, cy - 1, cz) else {
                break;
            };
            if dry(w, cx, cy, cz) {
                return Some([cx, cy, cz]);
            }
            if !name.is_empty()
                && name != "air"
                && !(name.ends_with("_leaves") || name.ends_with("_log") || name.contains("vine"))
            {
                break;
            }
            cy -= 1;
        }
    }
    None
}

/// run_skill_env.js `StuckDetector`: true once fewer than `min_ok` of the last `n` commands were successful non-`wait` commands and the bot
/// stayed within `radius` blocks (the environment then kills it: hiding cannot collect days).
pub struct StuckDetector {
    pub n: usize,
    pub min_ok: f64,
    pub radius: f64,
    ring: std::collections::VecDeque<(bool, Option<[f64; 3]>)>,
}

impl Default for StuckDetector {
    fn default() -> Self {
        StuckDetector {
            n: 200,
            min_ok: 0.1,
            radius: 2.0,
            ring: Default::default(),
        }
    }
}

impl StuckDetector {
    pub fn reset(&mut self) {
        self.ring.clear();
    }
    pub fn push(&mut self, ok: bool, pos: Option<[f64; 3]>, cmd: Option<&str>) -> bool {
        self.ring.push_back((ok && cmd != Some("wait"), pos));
        if self.ring.len() > self.n {
            self.ring.pop_front();
        }
        if self.ring.len() < self.n || self.ring.iter().any(|r| r.1.is_none()) {
            return false;
        }
        if self.ring.iter().filter(|r| r.0).count() as f64 / self.n as f64 >= self.min_ok {
            return false;
        }
        (0..3).all(|i| {
            let v = self.ring.iter().filter_map(|r| r.1.map(|p| p[i]));
            let (mx, mn) = v.fold((f64::NEG_INFINITY, f64::INFINITY), |(a, b), x| {
                (a.max(x), b.min(x))
            });
            mx - mn <= self.radius
        })
    }
}

/// run_skill_env.js `clip(d)`: a failure's detail as a short JSON-safe value (its JSON cut at 300 characters).
pub fn clip_detail(d: &Json) -> Json {
    let empty = Json::Obj(vec![]);
    let j = js::stringify_lossy(if d.is_null() { &empty } else { d });
    let units: Vec<u16> = j.encode_utf16().collect();
    if units.len() > 300 {
        Json::Str(String::from_utf16_lossy(&units[..300]) + "…")
    } else {
        Json::parse(&j).unwrap_or(Json::Null)
    }
}

// ---- the process

/// The bot waiting for its act, by env_id: (episode, step, where to hand the act).
type Waiters = HashMap<i64, (i64, i64, Sender<Json>)>;

/// What the bot threads share.
struct Shared {
    o: Args,
    run_id: String,
    off: i64,
    out: Mutex<(LineWriter, i64)>,
    events: Mutex<EventLog>,
    rcon: Mutex<Rcon>,
    board: Mutex<LiveBoard>,
    book: Mutex<SiteBook>,
    waiters: Mutex<Waiters>,
    acks: Mutex<HashMap<i64, Json>>,
    hello: Vec<(String, Json)>,
    voc: Vocab,
    table: Arc<Table>,
    adv: HashMap<String, Vec<Vec<String>>>,
    kit: Arc<Kit>,
    ended: std::sync::atomic::AtomicBool,
}

/// A fatal end of the run (the message; exit code 7 when the site list is used up).
#[derive(Debug)]
struct Fatal(String, i32);

impl Shared {
    fn send(&self, env_id: i64, ty: &str, fields: Vec<(String, Json)>) -> Result<(), Fatal> {
        let Ok(mut g) = self.out.lock() else {
            return Err(Fatal("writer lock".into(), 6));
        };
        let m = envelope(ty, &self.run_id, env_id, g.1, fields);
        g.1 += 1;
        g.0.send(&m).map_err(|e| Fatal(e, 6))
    }
    fn emit(&self, event: &str, payload: Json, level: &str) {
        if let Ok(mut e) = self.events.lock() {
            e.emit(event, payload, level);
        }
    }
    /// `queued(rcon)`: one command at a time; a command that times out is sent again (at most twice more).
    fn cmd(&self, c: &str) -> Result<String, Fatal> {
        let Ok(mut r) = self.rcon.lock() else {
            return Err(Fatal("rcon lock".into(), 6));
        };
        let mut i = 0;
        loop {
            match r.command(c) {
                Ok(s) => return Ok(s),
                Err(e) if i < 2 && e.contains("timeout") => i += 1,
                Err(e) => return Err(Fatal(e, 6)),
            }
        }
    }
}

/// One bot of the group on its thread.
struct BotRun {
    env_id: i64,
    name: String,
    drive: Drive,
    dmg: DamageLog,
    tracker: ProgressTracker,
    space: SkillSpace,
    reward: CrafterReward,
    cancel: Cancel,
    rules: Arc<Rules>,
    lost: Option<String>,
    site: Option<(usize, [i32; 3])>,
}

impl BotRun {
    /// One pass with the listeners (damage log, progress tracker, the death cancel, a lost connection); `between` / `tick` for a command.
    fn pass(
        &mut self,
        between: &mut dyn FnMut(&mut Bot),
        tick: &mut dyn FnMut(&mut Bot, bool),
    ) -> Result<(), Fatal> {
        let BotRun {
            drive,
            dmg,
            tracker,
            cancel,
            lost,
            name,
            ..
        } = self;
        let dmg = std::cell::RefCell::new(dmg);
        drive.pass_with(
            &mut |b, e| {
                let mut dmg = dmg.borrow_mut();
                match e {
                    Ev::Packet(p) => match &**p {
                        crate::proto::v767::play_c::Packet::DamageEvent(d) => dmg.on_damage(b, d),
                        crate::proto::v767::play_c::Packet::DeathCombatEvent(d) => {
                            dmg.on_death_combat(d)
                        }
                        crate::proto::v767::play_c::Packet::Login(_) => dmg.on_login(),
                        _ => {}
                    },
                    Ev::State(Event::Health) => dmg.on_health(b),
                    Ev::State(Event::Death) => cancel.cancel(),
                    Ev::State(Event::Kicked(r)) if lost.is_none() => {
                        *lost = Some(format!(
                            "{name} kicked: {}",
                            r.chars().take(200).collect::<String>()
                        ));
                    }
                    Ev::State(Event::End(r)) if lost.is_none() => {
                        *lost = Some(format!("{name} connection ended: {r}"));
                    }
                    _ => {}
                }
                tracker.on(b, e, now_ms());
            },
            between,
            &mut |b, _, stepped| {
                if stepped {
                    dmg.borrow_mut().on_tick();
                }
                tick(b, stepped);
            },
        );
        match self.lost.clone() {
            Some(l) => Err(Fatal(l, 6)),
            None => Ok(()),
        }
    }
    /// An RCON command from this bot's thread, then a pass (the JS event loop handled the bot's packets while the command was out).
    fn cmd(&mut self, sh: &Shared, c: &str) -> Result<String, Fatal> {
        let r = sh.cmd(c)?;
        self.pass(&mut |_| {}, &mut |_, _| {})?;
        Ok(r)
    }
    fn idle_pass(&mut self) -> Result<(), Fatal> {
        self.pass(&mut |_| {}, &mut |_, _| {})?;
        self.drive.wait();
        Ok(())
    }
    /// JS `sleep(ms)`: the bot keeps running.
    fn sleep(&mut self, ms: f64) -> Result<(), Fatal> {
        let t0 = now_ms();
        while now_ms() - t0 < ms {
            self.idle_pass()?;
        }
        Ok(())
    }
    fn pos(&self) -> [f64; 3] {
        self.drive.bot.act.body.entity.pos
    }
    fn health(&self) -> f64 {
        self.drive
            .bot
            .session
            .state
            .health
            .map_or(f64::NAN, f64::from)
    }
    fn loaded(&self, c: [i32; 3]) -> bool {
        let rules = Rules::default();
        let mut w = Wv::of(&self.drive.bot, &rules);
        w.sid(c[0], c[1], c[2]).is_some()
    }
    fn body_view(&self) -> Option<BodyView> {
        let b = &self.drive.bot;
        let st = &b.session.state;
        st.me?;
        Some(BodyView {
            pos: self.pos(),
            health: st.health.map_or(0.0, f64::from),
            food: st.food.map_or(Json::Null, |f| js::int(i64::from(f))),
            dim: st.game.dimension.as_deref().map_or(Json::Null, js::s),
            time: st.time.map_or(Json::Null, |t| js::num(t.time_of_day())),
            sleeping: st.is_sleeping,
        })
    }

    /// progress.js `stats()`: the request and up to 1500 ms (wall) for the reply.
    fn stats(&mut self) -> Result<Option<Stats>, Fatal> {
        self.tracker.request(&mut self.drive.bot);
        let t0 = now_ms();
        loop {
            self.idle_pass()?;
            if let Some(s) = self.tracker.reply(&self.drive.bot) {
                return Ok(Some(s));
            }
            if now_ms() - t0 >= 1500.0 {
                return Ok(None);
            }
        }
    }

    /// run_skill_env.js `idle(bot, ticks, cancel)`: `ticks` physics ticks doing nothing, or until cancelled (checked at each tick).
    fn idle(&mut self, n: u64, counted: &mut u64) -> Result<Outcome, Fatal> {
        let mut k = 0u64;
        let mut res = None;
        while res.is_none() {
            let cancel = self.cancel.clone();
            self.pass(&mut |_| {}, &mut |_, stepped| {
                if !stepped || res.is_some() {
                    return;
                }
                *counted += 1;
                k += 1;
                if k >= n || cancel.is_set() {
                    let c = cancel.is_set();
                    res = Some(Outcome {
                        ok: !c,
                        reason: c.then_some(crate::skills::Reason::Cancelled),
                        detail: Json::Null,
                        ticks: k,
                        ms: 0.0,
                        phases: Vec::new(),
                        trace: Vec::new(),
                    });
                }
            })?;
            if res.is_none() {
                self.drive.wait();
            }
        }
        Ok(res.unwrap_or_else(|| Outcome::failed(crate::skills::Reason::Internal, Json::Null)))
    }

    /// `execute(bot, cmd, args, {cancel})` driven to its end; `counted` gets the physics ticks it took.
    fn execute(&mut self, cmd: &str, args: &Json, counted: &mut u64) -> Result<Outcome, Fatal> {
        let opts = ExecOpts {
            cancel: self.cancel.clone(),
            ..ExecOpts::default()
        };
        let mut task = crate::skills::start(&self.drive.bot, self.rules.clone(), cmd, args, opts);
        task.run_turns(&mut self.drive.bot, 64);
        self.drive.bot.flush();
        loop {
            if let Some(o) = task.take() {
                return Ok(o);
            }
            let t = std::cell::RefCell::new(&mut task);
            self.pass(
                &mut |b| {
                    t.borrow_mut().run_turns(b, 64);
                },
                &mut |b, stepped| {
                    if stepped {
                        *counted += 1;
                        t.borrow_mut().physics_tick(b);
                    }
                },
            )?;
            task.run_turns(&mut self.drive.bot, 64);
            self.drive.bot.flush();
            if !task.is_done() {
                self.drive.wait();
            }
        }
    }
}

fn args_vec<'a>(a: &'a [(&'a str, Json)]) -> Vec<(String, Json)> {
    a.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// Teleport and wait until the bot is there and the cell's chunk has arrived (run_skill_env.js `tpTo`).
fn tp_to(sh: &Shared, b: &mut BotRun, x: i32, y: i32, z: i32) -> Result<(), Fatal> {
    let pos = b.pos();
    let target = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
    let far = super::observation::dist(target, pos) >= 1.0;
    b.cmd(
        sh,
        &format!(
            "tp {} {} {} {}",
            b.name,
            js::number(target[0]),
            y,
            js::number(target[2])
        ),
    )?;
    let mut t = 0;
    while far && t < 400 && super::observation::dist(pos, b.pos()) < 1.0 {
        b.sleep(50.0)?;
        t += 1;
    }
    let mut t = 0;
    while t < 400 && !b.loaded([x, y.min(300) - 1, z]) {
        b.sleep(50.0)?;
        t += 1;
    }
    b.sleep(300.0)
}

/// run_skill_env.js `place(b, episode, taken)`: respawned, emptied, then the next candidate site that passes the checks on arrival.
fn place(
    sh: &Shared,
    b: &mut BotRun,
    episode: i64,
    taken: &[[f64; 2]],
) -> Result<(usize, [i32; 3], f64, f64), Fatal> {
    if b.health() <= 0.0 {
        b.drive
            .bot
            .out
            .push(crate::proto::v767::play_s::Packet::ClientCommand(
                crate::proto::v767::play_s::ClientCommand {
                    action_id: crate::proto::v767::play_s::ClientCommandActionId(0),
                },
            ));
        b.sleep(1500.0)?;
    }
    let name = b.name.clone();
    for c in [
        format!("gamemode spectator {name}"),
        format!("clear {name}"),
        format!("effect clear {name}"),
        format!("xp set {name} 0 levels"),
        format!("xp set {name} 0 points"),
    ] {
        b.cmd(sh, &c)?;
    }
    loop {
        let who = [("bot", js::int(b.env_id)), ("episode", js::int(episode))];
        let s = sh
            .book
            .lock()
            .map_err(|_| Fatal("book lock".into(), 6))?
            .take(taken, &who)
            .map_err(|e| Fatal(e, 6))?;
        let Some((i, x, y, z)) = s else {
            let n = sh.book.lock().map(|b| b.cands.len()).unwrap_or(0);
            return Err(Fatal(
                format!("{}: the {n} site candidates are used up", sh.o.world),
                7,
            ));
        };
        let (xi, yi, zi) = (x as i32, y as i32, z as i32);
        tp_to(sh, b, xi, yi + 40, zi)?;
        let corners =
            [(16, 16), (16, -16), (-16, 16), (-16, -16)].map(|(dx, dz)| [xi + dx, yi, zi + dz]);
        let mut t = 0;
        while t < 200 && corners.iter().any(|&c| !b.loaded(c)) {
            b.sleep(50.0)?;
            t += 1;
        }
        let rules = Rules::default();
        let (logs, cell) = {
            let mut w = Wv::of(&b.drive.bot, &rules);
            (
                count_logs(&mut w, xi, yi, zi, 16),
                ground_cell(&mut w, xi, yi, zi, 8),
            )
        };
        let why = if (logs as f64) < sh.o.min_logs {
            Some(format!(
                "{logs} logs within 16 blocks (< {})",
                js::number(sh.o.min_logs)
            ))
        } else if cell.is_none() {
            Some("no dry ground cell within 8 blocks".to_string())
        } else {
            None
        };
        if let Some(why) = why {
            sh.book
                .lock()
                .map_err(|_| Fatal("book lock".into(), 6))?
                .mark(i, &format!("rejected: {why}"), &who)
                .map_err(|e| Fatal(e, 6))?;
            sh.emit(
                "site_rejected",
                js::obj(vec![
                    ("bot", js::s(&name)),
                    ("site", js::nums(&[x, z])),
                    ("why", js::s(&why)),
                ]),
                "info",
            );
            continue;
        }
        let Some(cell) = cell else { continue };
        tp_to(sh, b, cell[0], cell[1], cell[2])?;
        b.cmd(sh, &format!("gamemode survival {name}"))?;
        b.sleep(500.0)?;
        if b.drive.bot.act.body.entity.in_water {
            sh.book
                .lock()
                .map_err(|_| Fatal("book lock".into(), 6))?
                .mark(i, "rejected: in water on arrival", &who)
                .map_err(|e| Fatal(e, 6))?;
            continue;
        }
        b.cmd(
            sh,
            &format!("spawnpoint {name} {} {} {}", cell[0], cell[1], cell[2]),
        )?;
        let who2 = [
            ("bot", js::int(b.env_id)),
            ("episode", js::int(episode)),
            ("cell", js::ints(&cell)),
            ("logs", js::int(logs)),
        ];
        let left = {
            let mut bk = sh.book.lock().map_err(|_| Fatal("book lock".into(), 6))?;
            bk.mark(i, "used", &who2).map_err(|e| Fatal(e, 6))?;
            bk.left()
        };
        sh.emit(
            "site",
            js::obj(vec![
                ("bot", js::s(&name)),
                ("episode", js::int(episode)),
                ("i", js::int(i as i64)),
                ("cell", js::ints(&cell)),
                ("logs", js::int(logs)),
                ("left", js::int(left)),
            ]),
            "info",
        );
        if let Ok(mut bd) = sh.board.lock() {
            bd.site(
                b.env_id,
                js::obj(vec![
                    ("pair", js::num(sh.o.shard)),
                    ("shard", js::num(sh.o.shard)),
                    ("member", js::int(b.env_id - sh.off)),
                    ("world", js::s(&sh.o.world)),
                    ("site", js::int(i as i64)),
                    ("pos", js::ints(&cell)),
                ]),
            );
        }
        b.site = Some((i, cell));
        return Ok((i, cell, x, z));
    }
}

/// run_skill_env.js `play(b, episode)`: one episode of one bot, until the group's clock passes days x 24000 ticks.
fn play(sh: &Shared, b: &mut BotRun, episode: i64) -> Result<(), Fatal> {
    let limit = sh.o.days * DAY;
    let mut s0 = None;
    for _ in 0..3 {
        s0 = b.stats()?;
        if s0.is_some() {
            break;
        }
    }
    let Some(s0) = s0 else {
        return Err(Fatal(
            "statistics: no reply from the server (3 requests)".into(),
            6,
        ));
    };
    b.tracker.begin(&b.drive.bot, s0);
    b.reward.new_episode();
    b.cancel = Cancel::default();
    let mut msg: Vec<(String, Json)> = vec![
        ("reward".into(), js::num(0.0)),
        ("reward_terms".into(), super::reward::terms_json(&[0.0; 4])),
        ("terminated".into(), js::b(false)),
        ("truncated".into(), js::b(false)),
    ];
    let mut last = Last {
        reason: "ok".into(),
        ticks: 0.0,
    };
    let (mut ret, mut deaths, mut stuck_n) = (0.0f64, 0i64, 0i64);
    let mut cmds: Vec<(String, i64)> = Vec::new();
    let t_ep = now_ms();
    let mut stuck = StuckDetector::default();
    let mut step: i64 = 0;
    loop {
        let st = &b.drive.bot.session.state;
        let clock = Clock {
            frac: st.time.map_or(0.0, |t| t.time()) / limit,
            step: step as f64,
            tod: st.time.map_or(0.0, |t| t.time_of_day()) / DAY,
        };
        let progress = b.reward.progress();
        let kills = b.reward.kills.clone();
        let obs = b
            .space
            .observe(&b.drive.bot, &b.rules, &progress, &last, &kills, clock);
        // the waiter first: an act can never arrive before it
        let (tx, rx): (Sender<Json>, Receiver<Json>) = channel();
        if let Ok(mut w) = sh.waiters.lock() {
            w.insert(b.env_id, (episode, step, tx));
        }
        let mut fields = vec![
            ("episode".to_string(), js::int(episode)),
            ("step".to_string(), js::int(step)),
            ("obs".to_string(), obs),
        ];
        fields.extend(msg.clone());
        sh.send(b.env_id, "obs", fields)?;
        if msg
            .iter()
            .any(|(k, v)| k == "terminated" && v.bool() == Some(true))
        {
            if let Ok(mut w) = sh.waiters.lock() {
                w.remove(&b.env_id);
            }
            break;
        }
        let t_wait = now_ms();
        let act = loop {
            if let Ok(a) = rx.try_recv() {
                break Some(a);
            }
            if now_ms() - t_wait > sh.o.act_timeout * 1000.0 {
                if let Ok(mut w) = sh.waiters.lock() {
                    w.remove(&b.env_id);
                }
                break None;
            }
            b.idle_pass()?;
        };
        let Some(act) = act else {
            return Err(Fatal(
                format!(
                    "{}: no act for episode {episode} step {step} within {} s",
                    b.name,
                    js::number(sh.o.act_timeout)
                ),
                6,
            ));
        };
        let action = act.get("action");
        let c = space::select(&b.space.cands, action).cloned();
        let t0 = now_ms();
        let cand_value = if action.is_null() || matches!(action, Json::Bool(false)) {
            action.clone()
        } else {
            action.get("candidate").clone()
        };
        if let Ok(mut bd) = sh.board.lock() {
            bd.begin(
                b.env_id,
                episode,
                step,
                c.as_ref().map_or("invalid", |c| c.cmd),
                &c.as_ref()
                    .map_or(String::new(), |c| describe(&b.drive.bot, c)),
                cand_value.clone(),
                b.space.cands.iter().map(|x| x.cmd.to_string()).collect(),
            );
        }
        let mut ticks = 0u64;
        let mut res = match &c {
            None => {
                sh.emit(
                    "invalid_candidate",
                    js::obj(vec![
                        ("env_id", js::int(b.env_id)),
                        ("episode", js::int(episode)),
                        ("step", js::int(step)),
                        ("candidate", cand_value),
                    ]),
                    "warn",
                );
                let mut r = b.idle(20, &mut ticks)?;
                r.reason = Some(crate::skills::Reason::InvalidArgs);
                r
            }
            Some(c) if c.cmd == "wait" => {
                let n = c.args.get("ticks").num().unwrap_or(0.0) as u64;
                b.idle(n, &mut ticks)?
            }
            Some(c) => {
                let (cmd, args) = (c.cmd, c.args.clone());
                b.execute(cmd, &args, &mut ticks)?
            }
        };
        // a command refused before any input still costs one game tick (or 200 ms)
        if ticks == 0 {
            let t1 = now_ms();
            let mut got = false;
            while !got && now_ms() - t1 < 200.0 {
                b.pass(&mut |_| {}, &mut |_, stepped| got |= stepped)?;
                if !got {
                    b.drive.wait();
                }
            }
        }
        if b.tracker.dead || b.health() <= 0.0 {
            b.sleep(300.0)?;
        }
        let s = b.stats()?;
        let (mut evs, stats_ok) = b.tracker.collect(s);
        if !res.ok {
            evs.push(PEvent::Failed {
                reason: res
                    .reason
                    .map_or("undefined".into(), |r| r.as_str().to_string()),
            });
        }
        let sc = b.reward.score(&evs);
        let died = evs.iter().any(|e| matches!(e, PEvent::Death));
        if died {
            deaths += 1;
            let mut t = 0;
            while t < 600 && (b.health() <= 0.0 || b.drive.bot.session.state.me.is_none()) {
                b.sleep(50.0)?;
                t += 1;
            }
            b.sleep(500.0)?;
            b.tracker.revive();
            b.cancel = Cancel::default();
            stuck.reset();
        } else if stuck.push(
            res.ok,
            b.drive.bot.session.state.me.map(|_| b.pos()),
            c.as_ref().map(|c| c.cmd),
        ) {
            stuck_n += 1;
            stuck.reset();
            sh.emit(
                "stuck_kill",
                js::obj(vec![
                    ("env_id", js::int(b.env_id)),
                    ("episode", js::int(episode)),
                    ("step", js::int(step)),
                ]),
                "info",
            );
            b.cmd(sh, &format!("kill {}", b.name))?;
        }
        let time = b.drive.bot.session.state.time.map_or(0.0, |t| t.time());
        msg = vec![
            ("reward".into(), js::num(sc.total)),
            ("reward_terms".into(), sc.terms_json()),
            ("terminated".into(), js::b(time >= limit)),
            ("truncated".into(), js::b(false)),
        ];
        let reason = if res.ok {
            "ok".to_string()
        } else {
            res.reason
                .map_or("undefined".into(), |r| r.as_str().to_string())
        };
        last = Last {
            reason: reason.clone(),
            ticks: ticks.max(1) as f64,
        };
        ret += sc.total;
        let cname = c.as_ref().map_or("invalid", |c| c.cmd).to_string();
        match cmds.iter_mut().find(|(k, _)| *k == cname) {
            Some(e) => e.1 += 1,
            None => cmds.push((cname, 1)),
        }
        let (mut days, mut slept) = (0.0, 0.0);
        for e in &evs {
            if let PEvent::Dawn { slept: s } = e {
                days += 1.0;
                if *s {
                    slept += 1.0;
                }
            }
        }
        let ms = now_ms() - t0;
        if let Ok(mut bd) = sh.board.lock() {
            bd.body(b.env_id, b.body_view());
            bd.end(
                b.env_id,
                res.ok,
                &last.reason,
                ms,
                last.ticks,
                sc.total,
                days,
                slept,
            );
        }
        let st = &b.drive.bot.session.state;
        let mut kv: Vec<(&str, Json)> = vec![
            ("env_id", js::int(b.env_id)),
            ("episode", js::int(episode)),
            ("step", js::int(step + 1)),
            ("cmd", c.as_ref().map_or(Json::Null, |c| js::s(c.cmd))),
            ("args", c.as_ref().map_or(Json::Null, |c| c.args.clone())),
            ("ok", js::b(res.ok)),
            ("reason", js::s(&last.reason)),
            ("ticks", js::num(last.ticks)),
            ("ms", js::num(ms)),
            ("reward", js::num(sc.total)),
            ("terms", sc.terms_json()),
        ];
        if !evs.is_empty() {
            kv.push((
                "progress_events",
                Json::Arr(evs.iter().map(PEvent::to_json).collect()),
            ));
        }
        if stats_ok {
            kv.push(("stats_ok", js::b(true)));
        }
        kv.push((
            "health",
            st.health.map_or(Json::Null, |h| js::num(f64::from(h))),
        ));
        kv.push((
            "food",
            st.food.map_or(Json::Null, |f| js::int(i64::from(f))),
        ));
        if !res.ok {
            kv.push(("detail", clip_detail(&res.detail)));
            let n = res.phases.len();
            kv.push((
                "phases",
                Json::Arr(
                    res.phases[n.saturating_sub(5)..]
                        .iter()
                        .map(|p| p.get("phase").clone())
                        .collect(),
                ),
            ));
        }
        kv.push((
            "ph",
            Json::Arr(
                res.phases
                    .iter()
                    .take(12)
                    .map(|p| Json::Arr(vec![p.get("phase").clone(), p.get("t").clone()]))
                    .collect(),
            ),
        ));
        let dmg = b.dmg.take();
        if !dmg.is_empty() {
            kv.push((
                "dmg",
                Json::Arr(dmg.iter().map(super::damage::Row::to_json).collect()),
            ));
        }
        if st.me.is_some() {
            let p = b.pos();
            kv.push(("pos", js::nums(&p.map(|v| js::js_round(v * 10.0) / 10.0))));
        }
        sh.emit("step", js::obj(kv), "info");
        res.detail = Json::Null;
        step += 1;
    }
    let mut rec: Vec<(&str, Json)> = vec![
        ("env_id", js::int(b.env_id)),
        ("episode", js::int(episode)),
        ("return", js::num(js::js_round(ret * 1e4) / 1e4)),
        ("days", js::num(b.reward.days)),
        ("slept", js::num(b.reward.slept)),
        ("deaths", js::int(deaths)),
    ];
    if stuck_n > 0 {
        rec.push(("stuck_kills", js::int(stuck_n)));
    }
    rec.push(("progress", js::strs(&b.reward.done)));
    rec.push((
        "wall_s",
        js::num(aipcore::jsmath::round((now_ms() - t_ep) / 1000.0)),
    ));
    if let Some((i, _)) = b.site {
        rec.push(("site", js::int(i as i64)));
    }
    rec.push((
        "cmds",
        Json::Obj(cmds.into_iter().map(|(k, v)| (k, js::int(v))).collect()),
    ));
    let rec = js::obj(rec);
    sh.emit("episode_end", rec.clone(), "info");
    if let Ok(mut bd) = sh.board.lock() {
        bd.episode_end(b.env_id, rec);
    }
    Ok(())
}

/// run_skill_env.js `connect(envId, name)`.
fn connect(sh: &Shared, env_id: i64, name: &str, addr: &str, view: i8) -> Result<BotRun, Fatal> {
    let drive = Drive::connect(sh.kit.clone(), addr, name, Some(view), true)
        .map_err(|e| Fatal(e.to_string(), 6))?;
    let dmg = DamageLog::new(&drive.bot);
    let mut b = BotRun {
        env_id,
        name: name.to_string(),
        drive,
        dmg,
        tracker: ProgressTracker::new(sh.adv.clone()),
        space: SkillSpace::new(sh.voc.clone()),
        reward: CrafterReward::new(sh.table.clone()),
        cancel: Cancel::default(),
        rules: Arc::new(Rules::default()),
        lost: None,
        site: None,
    };
    if let Ok(mut bd) = sh.board.lock() {
        bd.attach(env_id, name);
    }
    let t0 = now_ms();
    let mut spawned = false;
    while !spawned {
        let BotRun { drive, .. } = &mut b;
        let mut evs = Vec::new();
        drive.pass(&mut |_, e| evs.push(e.clone()), &mut |_, _, _| {});
        for e in &evs {
            match e {
                Ev::State(Event::Spawn) => spawned = true,
                Ev::State(Event::Kicked(r)) => {
                    return Err(Fatal(
                        format!("{name} kicked: {}", r.chars().take(200).collect::<String>()),
                        6,
                    ))
                }
                Ev::State(Event::End(r)) => {
                    return Err(Fatal(format!("{name} connection ended: {r}"), 6))
                }
                Ev::State(Event::Death) => b.cancel.cancel(),
                _ => {}
            }
        }
        if now_ms() - t0 > 90000.0 {
            return Err(Fatal(format!("{name}: no spawn within 90 s"), 6));
        }
        b.drive.wait();
    }
    sh.emit(
        "connected",
        js::obj(vec![("env_id", js::int(env_id)), ("username", js::s(name))]),
        "info",
    );
    let start = js::obj(vec![
        ("pair", js::num(sh.o.shard)),
        ("shard", js::num(sh.o.shard)),
        ("member", js::int(env_id - sh.off)),
        ("world", js::s(&sh.o.world)),
    ]);
    if let Ok(mut bd) = sh.board.lock() {
        bd.site(env_id, start.clone());
    }
    let mut hello = sh.hello.clone();
    hello.push(("start".into(), start));
    sh.send(env_id, "hello", hello)?;
    let t0 = now_ms();
    loop {
        if let Some(a) = sh.acks.lock().ok().and_then(|m| m.get(&env_id).cloned()) {
            if !super::run_env::truthy(a.get("accepted")) {
                let r = a.get("reason");
                return Err(Fatal(
                    format!(
                        "hello refused: {}",
                        r.str()
                            .map_or_else(|| js::stringify_lossy(r), str::to_string)
                    ),
                    6,
                ));
            }
            break;
        }
        if now_ms() - t0 > 60000.0 {
            return Err(Fatal(format!("{name}: no hello_ack within 60 s"), 6));
        }
        b.idle_pass()?;
    }
    Ok(b)
}

/// A barrier over the bot threads that keeps every bot running while it waits.
struct Gate {
    n: usize,
    state: Mutex<(usize, u64)>,
}

impl Gate {
    fn wait(&self, b: &mut BotRun, sh: &Shared) -> Result<(), Fatal> {
        let gen = {
            let Ok(mut s) = self.state.lock() else {
                return Err(Fatal("gate".into(), 6));
            };
            s.0 += 1;
            if s.0 == self.n {
                s.0 = 0;
                s.1 += 1;
                return Ok(());
            }
            s.1
        };
        loop {
            if sh.ended.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(Fatal("ended".into(), 6));
            }
            if self.state.lock().map(|s| s.1 != gen).unwrap_or(true) {
                return Ok(());
            }
            b.idle_pass()?;
        }
    }
}

/// run_skill_env.js `main()`: the exit code (0 done, 1 fatal at start, 6 a bot lost or another failure, 7 the site list used up).
pub fn main(argv: &[String]) -> i32 {
    let o = match parse_args(argv) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("[skill-env] fatal: {e}");
            return 1;
        }
    };
    match start(o) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("[skill-env] fatal: {e}");
            1
        }
    }
}

fn start(o: Args) -> Result<i32, String> {
    let off = (o.shard * o.bots) as i64;
    let tag = format!("{}.s{}", o.base, js::number(o.shard));
    let stamp: String = iso(now_ms())
        .chars()
        .filter(|c| *c != '-' && *c != ':')
        .take(15)
        .collect();
    let run_id = format!("{}-s{}-{stamp}", o.base, js::number(o.shard));
    let root = PathBuf::from(&o.root);
    let dir = root.join(&run_id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(root.join(format!("{tag}.current")), format!("{run_id}\n"))
        .map_err(|e| e.to_string())?;
    let out = LineWriter::open(&dir.join("env_to_policy.jsonl")).map_err(|e| e.to_string())?;
    let mut inp = LineReader::new(
        &dir.join("policy_to_env.jsonl"),
        &run_id,
        &["hello_ack", "act"],
    );
    let events = EventLog::open(
        &dir.join("events.jsonl"),
        &run_id,
        js::s("all"),
        "skill_env",
    )
    .map_err(|e| e.to_string())?;
    let cands = std::fs::read_to_string(&o.candidates)
        .map_err(|e| e.to_string())
        .and_then(|t| Json::parse(&t).map_err(|e| e.0))?;
    let book = SiteBook::open(
        &root.join("sites").join(format!("{}.json", o.world)),
        &cands,
    )?;
    let ep = Endpoints::from_env();
    let ep_timeout = std::env::var("RCON_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10000);
    let rcon = Rcon::connect(&ep.rcon_host, ep.rcon_port, &ep.rcon_password, ep_timeout)?;
    let kit = Arc::new(Kit::new(Arc::new(crate::data::Registry::vanilla()))?);
    let voc = space::vocab(&kit.reg, None);
    let table = Arc::new(Table::load()?);
    let view: i8 = std::env::var("RL_VIEW_DISTANCE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v != 0)
        .unwrap_or(5);
    let speed = std::env::var("GAME_SPEED")
        .ok()
        .map_or(1.0, |v| js_number(&v));
    let speed = if speed.is_finite() && speed > 0.0 {
        speed
    } else {
        1.0
    };
    let hello = vec![
        ("env_version".to_string(), js::s(ENV_VERSION)),
        ("action_spec".into(), space::action_spec().to_json()),
        (
            "obs_spec".into(),
            space::obs_spec(voc.entities.len(), table.progress_dim())?,
        ),
        (
            "vocab_sizes".into(),
            js::obj(vec![
                ("item", js::int(voc.items.len() as i64)),
                ("entity", js::int(voc.entities.len() as i64)),
                ("cmd", js::int(space::CMDS.len() as i64)),
                ("reason", js::int(space::reason_list().len() as i64)),
                ("category", js::int(11)),
            ]),
        ),
        ("milestones".into(), js::strs(&table.milestones())),
        ("notable".into(), Json::Arr(vec![])),
        ("reward_terms".into(), js::strs(&TERMS)),
        ("stages".into(), table.stages_json.clone()),
        ("reward_table_version".into(), js::num(table.version)),
        (
            "vocab".into(),
            js::obj(vec![
                ("items", js::strs(&voc.items)),
                ("entities", js::strs(&voc.entities)),
            ]),
        ),
        (
            "view_shape".into(),
            js::ints(&[space::VIEW_H as i64, space::VIEW_W as i64]),
        ),
        ("days".into(), js::num(o.days)),
    ];
    let sh = Arc::new(Shared {
        o: o.clone(),
        run_id: run_id.clone(),
        off,
        out: Mutex::new((out, 0)),
        events: Mutex::new(events),
        rcon: Mutex::new(rcon),
        board: Mutex::new(LiveBoard::new(&run_id, &o.base)),
        book: Mutex::new(book),
        waiters: Mutex::new(HashMap::new()),
        acks: Mutex::new(HashMap::new()),
        hello,
        voc,
        table,
        adv: adv_table()?,
        kit,
        ended: std::sync::atomic::AtomicBool::new(false),
    });
    // the live board every 500 ms; the acts routed to the waiting bot by (env_id, episode, step), anything else logged and dropped
    {
        let sh = sh.clone();
        let live = root.join(format!("{tag}.live.json"));
        std::thread::spawn(move || {
            while !sh.ended.load(std::sync::atomic::Ordering::SeqCst) {
                if let Ok(b) = sh.board.lock() {
                    let _ = b.write(&live);
                }
                // wall: the live RL env: board file refresh, socket polling, staggered logins on a real server
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }
    {
        let sh = sh.clone();
        std::thread::spawn(move || {
            while !sh.ended.load(std::sync::atomic::Ordering::SeqCst) {
                for m in inp.poll() {
                    let env_id = m.get("env_id").num().unwrap_or(f64::NAN);
                    if m.get("type").str() == Some("hello_ack") {
                        if let Ok(mut a) = sh.acks.lock() {
                            a.insert(env_id as i64, m);
                        }
                        continue;
                    }
                    let delivered = sh.waiters.lock().ok().and_then(|mut w| {
                        let ok = w.get(&(env_id as i64)).is_some_and(|(e, s, _)| {
                            m.get("episode").num() == Some(*e as f64)
                                && m.get("step").num() == Some(*s as f64)
                        });
                        if ok {
                            w.remove(&(env_id as i64))
                        } else {
                            None
                        }
                    });
                    match delivered {
                        Some((_, _, tx)) => {
                            let _ = tx.send(m);
                        }
                        None => sh.emit(
                            "stale_act",
                            js::obj(vec![
                                ("env_id", m.get("env_id").clone()),
                                ("episode", m.get("episode").clone()),
                                ("step", m.get("step").clone()),
                            ]),
                            "warn",
                        ),
                    }
                }
                // wall: the live RL env: board file refresh, socket polling, staggered logins on a real server
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    }
    for g in GAMERULES {
        sh.cmd(&format!("gamerule {g}")).map_err(|f| f.0)?;
    }
    // one clock for server and bots: vanilla /tick rate (the bots follow set_ticking_state)
    let rate = sh
        .cmd(&format!("tick rate {}", js::number(20.0 * speed)))
        .map_err(|f| f.0)?;
    if !rate.starts_with("Set the target tick rate") {
        return Err(format!(
            "server has no tick rate control (/tick rate): {}",
            rate.chars().take(120).collect::<String>()
        ));
    }
    let left = sh.book.lock().map(|b| b.left()).unwrap_or(0);
    sh.emit(
        "run_start",
        js::obj(vec![
            ("env_version", js::s(ENV_VERSION)),
            ("bots", js::num(o.bots)),
            ("shard", js::num(o.shard)),
            ("env_id_offset", js::int(off)),
            ("days", js::num(o.days)),
            ("seed", js::num(o.seed)),
            ("K", js::int(space::K as i64)),
            ("speed", js::num(speed)),
            ("view_distance", js::int(i64::from(view))),
            ("world", js::s(&o.world)),
            ("sites_left", js::int(left)),
        ]),
        "info",
    );
    let n = o.bots as usize;
    let prefix = std::env::var("RL_BOT_PREFIX")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Train".into());
    let gate = Arc::new(Gate {
        n,
        state: Mutex::new((0, 0)),
    });
    let order = Arc::new(Mutex::new((0usize, Vec::<[f64; 2]>::new())));
    let fatal: Arc<Mutex<Option<Fatal>>> = Arc::new(Mutex::new(None));
    let mut handles = Vec::new();
    for k in 0..n {
        let (sh, gate, order, fatal, prefix, addr) = (
            sh.clone(),
            gate.clone(),
            order.clone(),
            fatal.clone(),
            prefix.clone(),
            ep.mc.clone(),
        );
        handles.push(std::thread::spawn(move || {
            let r = (|| -> Result<(), Fatal> {
                // wall: the live RL env: board file refresh, socket polling, staggered logins on a real server
                std::thread::sleep(Duration::from_millis(4000 * k as u64));
                let env_id = off + k as i64;
                let mut b = connect(&sh, env_id, &format!("{prefix}{env_id}"), &addr, view)?;
                gate.wait(&mut b, &sh)?;
                let mut episode = 0i64;
                while !sh.ended.load(std::sync::atomic::Ordering::SeqCst) {
                    // the sites, one bot after the other (each avoids the ones taken before it)
                    loop {
                        let turn = order.lock().map(|o| o.0).unwrap_or(usize::MAX);
                        if turn == k {
                            break;
                        }
                        if sh.ended.load(std::sync::atomic::Ordering::SeqCst) {
                            return Err(Fatal("ended".into(), 6));
                        }
                        b.idle_pass()?;
                    }
                    let taken = order.lock().map(|o| o.1.clone()).unwrap_or_default();
                    let (_, _, x, z) = place(&sh, &mut b, episode, &taken)?;
                    if let Ok(mut o) = order.lock() {
                        o.1.push([x, z]);
                        o.0 += 1;
                    }
                    gate.wait(&mut b, &sh)?;
                    if k == 0 {
                        b.cmd(&sh, "time set 0")?;
                        b.cmd(&sh, "weather clear")?;
                        if let Ok(mut o) = order.lock() {
                            *o = (0, Vec::new());
                        }
                    }
                    gate.wait(&mut b, &sh)?;
                    // the clock arrived (every bot, up to 100 x 50 ms)
                    let mut t = 0;
                    while t < 100
                        && !b
                            .drive
                            .bot
                            .session
                            .state
                            .time
                            .is_some_and(|x| x.time() < DAY / 2.0)
                    {
                        b.sleep(50.0)?;
                        t += 1;
                    }
                    gate.wait(&mut b, &sh)?;
                    play(&sh, &mut b, episode)?;
                    gate.wait(&mut b, &sh)?;
                    episode += 1;
                }
                Ok(())
            })();
            if let Err(f) = r {
                if f.0 != "ended" {
                    if let Ok(mut g) = fatal.lock() {
                        if g.is_none() {
                            *g = Some(f);
                        }
                    }
                }
                sh.ended.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let f = fatal.lock().ok().and_then(|mut g| g.take());
    let code = match &f {
        Some(Fatal(m, 7)) => {
            let used = sh.book.lock().map(|b| b.used.len()).unwrap_or(0);
            sh.emit(
                "sites_exhausted",
                js::obj(vec![
                    ("world", js::s(&o.world)),
                    ("used", js::int(used as i64)),
                ]),
                "error",
            );
            sh.emit("run_end", js::obj(vec![("reason", js::s(m))]), "error");
            7
        }
        Some(Fatal(m, _)) => {
            sh.emit(
                "bot_fatal",
                js::obj(vec![(
                    "message",
                    js::s(&m.chars().take(300).collect::<String>()),
                )]),
                "error",
            );
            sh.emit("run_end", js::obj(vec![("reason", js::s(m))]), "error");
            6
        }
        None => {
            sh.emit("run_end", js::obj(vec![("reason", js::s("done"))]), "info");
            0
        }
    };
    for i in 0..n as i64 {
        let _ = sh.send(off + i, "bye", args_vec(&[]));
    }
    sh.ended.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// tests/test_rl_v2_pure.js 'runner: args ...' and 'stuck detector' and 'sites'
    #[test]
    fn args_ring_stuck_sites() {
        assert!(parse_args(&a(&["--bots", "2"]))
            .unwrap_err()
            .contains("--base"));
        let o = parse_args(&a(&["--base", "t1", "--candidates", "c.json"])).expect("args");
        assert_eq!((o.world.as_str(), o.bots, o.days), ("t1-s0", 2.0, 3.0));
        assert!(parse_args(&a(&["--base", "t1", "--candidates", "c", "--bots", "17"])).is_err());
        assert!(parse_args(&a(&["--base", "t1", "--candidates", "c", "--shard", "1.5"])).is_err());
        assert_eq!(
            &ring(0, 0, 1)[..5],
            &[(0, 0), (-1, 0), (0, -1), (0, 1), (1, 0)]
        );
        let mut s = StuckDetector {
            n: 10,
            ..StuckDetector::default()
        };
        for _ in 0..9 {
            assert!(!s.push(false, Some([0.0, 64.0, 0.0]), Some("mine")));
        }
        assert!(s.push(false, Some([0.5, 64.0, 0.0]), Some("mine")));
        s.reset();
        for _ in 0..10 {
            assert!(!s.push(true, Some([0.0, 64.0, 0.0]), Some("mine")));
        }
        s.reset();
        for i in 0..10 {
            assert!(!s.push(false, Some([f64::from(i), 64.0, 0.0]), Some("wait")));
        }
        let dir = std::env::temp_dir().join(format!("sites-{}", std::process::id()));
        let file = dir.join("w.json");
        let cands =
            Json::parse(r#"{"seed":5,"sites":[[0,0,70],[100,0,70],[1000,0,70],[2000,0,70]]}"#)
                .expect("c");
        let mut b = SiteBook::open(&file, &cands).expect("book");
        assert_eq!(b.take(&[], &[]).expect("t").map(|s| s.0), Some(0));
        assert_eq!(b.take(&[[0.0, 0.0]], &[]).expect("t").map(|s| s.0), Some(2));
        let mut b2 = SiteBook::open(&file, &cands).expect("reopen");
        assert_eq!(b2.next, 3);
        assert_eq!(b2.take(&[], &[]).expect("t").map(|s| s.0), Some(3));
        assert_eq!(b2.take(&[], &[]).expect("t"), None);
        let other = Json::parse(r#"{"seed":6,"sites":[]}"#).expect("c");
        assert!(SiteBook::open(&file, &other).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(js::stringify_lossy(&clip_detail(&Json::Null)), "{}");
    }
}
