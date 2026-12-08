//! Live checks of the assembled bot on a real server (docs/proposed/bot-rust/bot.md section 5): `aipbot live` (one bot through a scripted
//! scenario, every effect verified from the SERVER over RCON) and `aipbot swarm` (N bots in one process walking in place or idle: RSS and
//! CPU of the process, the server's tick times). The bots run on `host::sched` exactly as a host runs them; the scenario talks to its bot's
//! brain through a shared queue of steps and reads back what the bot did.
//!
//! wall-file: a live server's commands only (`aipbot live` / `swarm`): their waits and reports are wall time; never on the simulated path.

use super::rcon::{numbers, Rcon};
use super::sched::{Brain, Host};
use crate::act::conv::to_notchian_yaw;
use crate::act::inputs::{Cell, Frame};
use crate::bot::{At, Bot, Kit, Options};
use crate::client::Shared;
use crate::data::Registry;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One step of a scripted bot.
#[derive(Clone, Debug)]
pub enum Step {
    /// one frame per physics tick (body.js `apply`), then `release()`
    Frames(Vec<Frame>),
    /// hold attack on `cell` (face up) each tick until the server's update makes it air in the bot's world, at most `max` ticks
    DigToAir([i32; 3], u32),
    /// `bot.setQuickBarSlot`
    Select(i64),
    /// window clicks on the player inventory (slot, button, mode), then `closeWindow`
    Clicks(Vec<(i16, i8, i32)>),
}

/// What the scenario and the brain share.
#[derive(Default)]
pub struct Script {
    pub queue: VecDeque<Step>,
    pub busy: bool,
    pub spawned: bool,
    pub pos: [f64; 3],
    pub yaw: f64,
    pub ticks: u64,
    pub max_y: f64,
    pub dig_ticks: Option<u32>,
    pub closed: Option<String>,
    pub errors: Vec<String>,
}

pub struct Scripted {
    pub s: Arc<Mutex<Script>>,
    cur: Option<(Step, usize)>,
}

fn lock(s: &Mutex<Script>) -> std::sync::MutexGuard<'_, Script> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

impl Brain for Scripted {
    fn tick(&mut self, bot: &mut Bot, _at: At, ticked: bool) -> bool {
        let mut s = lock(&self.s);
        if bot.is_closed() {
            s.closed = Some("connection closed".into());
            return true;
        }
        s.spawned = bot.alive() && bot.act.body.uses_physics();
        s.pos = bot.act.body.entity.pos;
        s.yaw = bot.act.body.entity.yaw;
        if !ticked {
            return false;
        }
        s.ticks += 1;
        s.max_y = s.max_y.max(s.pos[1]);
        if self.cur.is_none() {
            self.cur = s.queue.pop_front().map(|x| (x, 0));
        }
        s.busy = self.cur.is_some();
        let Some((step, i)) = self.cur.as_mut() else {
            return false;
        };
        let done = match step {
            Step::Frames(fs) => {
                if *i < fs.len() {
                    bot.frame(1, &fs[*i]);
                    false
                } else {
                    bot.release(1);
                    true
                }
            }
            Step::DigToAir(c, max) => {
                let air = bot.session.world().and_then(|w| w.state(c[0], c[1], c[2])) == Some(0);
                if air || *i as u32 >= *max {
                    bot.release(1);
                    s.dig_ticks = Some(*i as u32);
                    if !air {
                        s.errors
                            .push(format!("dig {c:?}: not air after {max} ticks"));
                    }
                    true
                } else {
                    let f = Frame {
                        attack: true,
                        cell: Some(Cell {
                            x: c[0],
                            y: c[1],
                            z: c[2],
                            face: Some(1),
                            cursor: None,
                        }),
                        ..Frame::default()
                    };
                    bot.frame(1, &f);
                    false
                }
            }
            Step::Select(k) => {
                bot.select(*k);
                true
            }
            Step::Clicks(cs) => {
                for &(slot, b, m) in cs.iter() {
                    if let Err(e) = bot.click(slot, b, m) {
                        s.errors.push(format!("click {slot}: {e:?}"));
                    }
                }
                let c = bot.inv.close();
                bot.out
                    .push(crate::proto::v767::play_s::Packet::CloseWindow(c));
                true
            }
        };
        *i += 1;
        if done {
            self.cur = None;
            s.busy = !s.queue.is_empty();
        }
        false
    }
}

/// Walks in place (forward 10 ticks, back 10) or stands idle, from its spawn on.
pub struct Pace {
    pub walk: bool,
    n: u64,
}
impl Brain for Pace {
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

/// (RSS kB, CPU seconds user+system) of this process.
pub fn usage() -> (u64, f64) {
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0);
    let cpu = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| {
            let rest = s.rsplit_once(')')?.1;
            let f: Vec<&str> = rest.split_whitespace().collect();
            Some((f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?) / 100.0)
        })
        .unwrap_or(0.0);
    (rss, cpu)
}

fn connect(
    host: &Host,
    shared: &Arc<Shared>,
    kit: &Arc<Kit>,
    id: u32,
    addr: &str,
    name: &str,
) -> std::io::Result<Bot> {
    Bot::connect(
        shared.clone(),
        kit.clone(),
        id,
        crate::bot::Link::offline(addr, name),
        Options::default(),
        host.clocks.real(),
    )
}

struct Check {
    rows: Vec<(String, bool, String)>,
}
impl Check {
    fn add(&mut self, what: &str, ok: bool, detail: String) {
        println!(
            "live: {} {what}: {detail}",
            if ok { "PASS" } else { "FAIL" }
        );
        self.rows.push((what.to_string(), ok, detail));
    }
}

fn wait_idle(s: &Arc<Mutex<Script>>, limit: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < limit {
        {
            let g = lock(s);
            if !g.busy && g.queue.is_empty() {
                return true;
            }
            if g.closed.is_some() {
                return false;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn push(s: &Arc<Mutex<Script>>, st: Step) {
    let mut g = lock(s);
    g.queue.push_back(st);
    g.busy = true;
}

fn rc(r: &mut Rcon, c: &str) -> String {
    r.cmd(c).unwrap_or_else(|e| format!("rcon error: {e}"))
}

fn server_pos(r: &mut Rcon, name: &str) -> Vec<f64> {
    numbers(&rc(r, &format!("data get entity {name} Pos")))
}

/// `aipbot live`: one bot, the scripted scenario, verified from the server. Returns the process exit code.
pub fn live(addr: &str, name: &str, secs: u64, rcon_addr: &str, password: &str) -> i32 {
    let mut r = match Rcon::connect(rcon_addr, password) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("live: rcon {rcon_addr}: {e}");
            return 2;
        }
    };
    let reg = Arc::new(Registry::vanilla());
    let kit = match Kit::new(reg.clone()) {
        Ok(k) => Arc::new(k),
        Err(e) => {
            eprintln!("live: {e}");
            return 2;
        }
    };
    let shared = Arc::new(Shared::with_vanilla(reg));
    let mut host = Host::new(1);
    let t0 = Instant::now();
    let bot = match connect(&host, &shared, &kit, 1, addr, name) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("live: connect: {e}");
            return 1;
        }
    };
    let s = Arc::new(Mutex::new(Script::default()));
    host.add(
        bot,
        Box::new(Scripted {
            s: s.clone(),
            cur: None,
        }),
    );
    let mut ck = Check { rows: Vec::new() };
    // 1. login: in play, alive, physics on (the first teleport confirmed by the body)
    let t = Instant::now();
    while !lock(&s).spawned && t.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let list = rc(&mut r, "list");
    ck.add(
        "login",
        lock(&s).spawned && list.contains(name),
        format!(
            "spawned after {:.1} s; server: {list}",
            t0.elapsed().as_secs_f64()
        ),
    );
    // the stage: a two-layer stone platform high in the air, the bot teleported onto it, a pickaxe and cobblestone given
    let p0 = server_pos(&mut r, name);
    let (x, z) = (
        p0.first().map_or(0.0, |v| v.floor()) as i32,
        p0.get(2).map_or(0.0, |v| v.floor()) as i32,
    );
    let y = 200;
    // the stage's chunks loaded on the server before the fills (a fresh world may still be generating around the bot)
    let fl = rc(
        &mut r,
        &format!("forceload add {} {} {} {}", x - 16, z - 16, x + 16, z + 16),
    );
    println!("live: rcon forceload -> {fl}");
    let mut staged = false;
    for _ in 0..60 {
        let a = rc(
            &mut r,
            &format!(
                "fill {} {} {} {} {} {} minecraft:stone",
                x - 16,
                y - 2,
                z - 16,
                x + 16,
                y - 1,
                z + 16
            ),
        );
        if a.contains("filled") || a.contains("No blocks were filled") {
            println!("live: rcon fill platform -> {a}");
            staged = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    ck.add(
        "stage",
        staged,
        format!(
            "stone platform {}..{} x {}..{} at y {}..{}",
            x - 16,
            x + 16,
            z - 16,
            z + 16,
            y - 2,
            y - 1
        ),
    );
    for c in [
        format!("gamemode survival {name}"),
        format!(
            "fill {} {} {} {} {} {} minecraft:air",
            x - 16,
            y,
            z - 16,
            x + 16,
            y + 4,
            z + 16
        ),
        format!("clear {name}"),
        format!("give {name} minecraft:diamond_pickaxe 1"),
        format!("give {name} minecraft:cobblestone 16"),
        format!("effect clear {name}"),
        format!("tp {name} {} {y} {} 0 0", x as f64 + 0.5, z as f64 + 0.5),
    ] {
        let a = rc(&mut r, &c);
        println!("live: rcon {c} -> {a}");
    }
    std::thread::sleep(Duration::from_secs(3));
    // 2. the server's teleport, followed: the server's position and the bot's agree, on the platform
    let sp = server_pos(&mut r, name);
    let bp = lock(&s).pos;
    let follow = sp.len() == 3
        && (sp[0] - (x as f64 + 0.5)).abs() < 1e-6
        && (sp[1] - y as f64).abs() < 1e-6
        && (sp[2] - (z as f64 + 0.5)).abs() < 1e-6
        && (0..3).all(|i| (sp[i] - bp[i]).abs() < 1e-9);
    ck.add(
        "teleport followed",
        follow,
        format!("server {sp:?}, bot {bp:?}"),
    );
    // 3. walk: forward 40 ticks, a jump while walking, then a turn to yaw pi/2 (mineflayer radians)
    let mut fs: Vec<Frame> = (0..40)
        .map(|_| Frame {
            forward: true,
            yaw: Some(0.0),
            pitch: Some(0.0),
            ..Frame::default()
        })
        .collect();
    fs.push(Frame {
        forward: true,
        jump: true,
        ..Frame::default()
    });
    fs.extend((0..12).map(|_| Frame {
        forward: true,
        ..Frame::default()
    }));
    fs.extend((0..5).map(|_| Frame {
        yaw: Some(std::f64::consts::FRAC_PI_2),
        ..Frame::default()
    }));
    let before = server_pos(&mut r, name);
    lock(&s).max_y = 0.0;
    push(&s, Step::Frames(fs));
    // the jump, from the server: sample its y while the frames run
    let mut max_server_y = f64::MIN;
    let t = Instant::now();
    while (lock(&s).busy) && t.elapsed() < Duration::from_secs(20) {
        if let Some(yy) = server_pos(&mut r, name).get(1) {
            max_server_y = max_server_y.max(*yy);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    std::thread::sleep(Duration::from_millis(500));
    let after = server_pos(&mut r, name);
    let rot = numbers(&rc(&mut r, &format!("data get entity {name} Rotation")));
    let moved = if before.len() == 3 && after.len() == 3 {
        ((after[0] - before[0]).powi(2) + (after[2] - before[2]).powi(2)).sqrt()
    } else {
        0.0
    };
    // mineflayer's yaw 0 faces north (-z): the walk must have gone that way
    let north = after.len() == 3
        && before.len() == 3
        && after[2] < before[2] - 5.0
        && (after[0] - before[0]).abs() < 0.5;
    ck.add(
        "walk",
        north && moved > 5.0,
        format!("server moved {moved:.2} blocks from {before:?} to {after:?} (north)"),
    );
    ck.add(
        "jump",
        max_server_y > y as f64 + 0.5,
        format!(
            "highest y the server saw {max_server_y:.3} (platform {y}), the bot's own {:.3}",
            lock(&s).max_y
        ),
    );
    let want_yaw = to_notchian_yaw(std::f64::consts::FRAC_PI_2) as f32 as f64;
    let wrapped = |a: f64| ((a % 360.0) + 360.0) % 360.0;
    ck.add(
        "turn",
        rot.first()
            .is_some_and(|v| (wrapped(*v) - wrapped(want_yaw)).abs() < 0.01),
        format!("server rotation {rot:?}, expected yaw {want_yaw}"),
    );
    // 4. dig the block under the bot with the right tool (the pickaxe, hotbar slot 0)
    let pos = server_pos(&mut r, name);
    let cell = [
        pos.first().map_or(0.0, |v| v.floor()) as i32,
        y - 1,
        pos.get(2).map_or(0.0, |v| v.floor()) as i32,
    ];
    let stone = rc(
        &mut r,
        &format!(
            "execute if block {} {} {} minecraft:stone",
            cell[0], cell[1], cell[2]
        ),
    );
    push(&s, Step::Select(0));
    push(&s, Step::DigToAir(cell, 200));
    wait_idle(&s, Duration::from_secs(20));
    std::thread::sleep(Duration::from_millis(500));
    let air = rc(
        &mut r,
        &format!(
            "execute if block {} {} {} minecraft:air",
            cell[0], cell[1], cell[2]
        ),
    );
    let dt = lock(&s).dig_ticks;
    let held = rc(&mut r, &format!("data get entity {name} SelectedItem.id"));
    ck.add(
        "dig with the right tool",
        stone.contains("passed")
            && air.contains("passed")
            && dt.is_some_and(|d| d > 0 && d < 40)
            && held.contains("diamond_pickaxe"),
        format!("{cell:?}: stone before '{stone}', air after '{air}', {dt:?} ticks (stone by hand takes 150), held: {held}"),
    );
    std::thread::sleep(Duration::from_secs(1));
    let pos = server_pos(&mut r, name);
    // 5. place cobblestone (hotbar slot 1) on top of the platform two blocks away: the bot stands in the dug cell (y - 1)
    let (bx, bz) = (
        pos.first().map_or(0.0, |v| v.floor()) as i32,
        pos.get(2).map_or(0.0, |v| v.floor()) as i32,
    );
    let target = [bx + 2, y, bz];
    let count_of = |r: &mut Rcon| {
        let a = rc(
            r,
            &format!("data get entity {name} Inventory[{{Slot:1b}}].count"),
        );
        a.rsplit(' ')
            .next()
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    let before = count_of(&mut r);
    let mode = rc(&mut r, &format!("data get entity {name} playerGameType"));
    push(&s, Step::Select(1));
    push(
        &s,
        Step::Frames(vec![Frame {
            use_: true,
            cell: Some(Cell {
                x: target[0],
                y: y - 1,
                z: target[2],
                face: Some(1),
                cursor: Some([0.5, 1.0, 0.5]),
            }),
            ..Frame::default()
        }]),
    );
    wait_idle(&s, Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(500));
    let placed = rc(
        &mut r,
        &format!(
            "execute if block {} {} {} minecraft:cobblestone",
            target[0], target[1], target[2]
        ),
    );
    let after = count_of(&mut r);
    ck.add(
        "place from the hotbar",
        placed.contains("passed") && before.is_some_and(|b| after == Some(b - 1)),
        format!("{target:?}: server '{placed}' (bot at {pos:?}); hotbar slot 1 count {before:?} -> {after:?}; game mode: {mode}"),
    );
    // 6. the inventory: the cobblestone stack from hotbar slot 1 (window slot 37) to inventory slot 9, then closeWindow
    push(&s, Step::Clicks(vec![(37, 0, 0), (9, 0, 0)]));
    wait_idle(&s, Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(500));
    let inv = rc(&mut r, &format!("data get entity {name} Inventory"));
    let moved_ok = inv.contains("Slot: 9b") && !inv.contains("Slot: 1b");
    ck.add(
        "inventory click and close",
        moved_ok,
        format!(
            "server inventory: {}",
            inv.chars().take(400).collect::<String>()
        ),
    );
    // 7. /tp by RCON while walking-ready: the bot follows and stays online
    let tp = [x as f64 + 5.5, y as f64, z as f64 + 5.5];
    rc(&mut r, &format!("tp {name} {} {} {}", tp[0], tp[1], tp[2]));
    std::thread::sleep(Duration::from_secs(3));
    let sp = server_pos(&mut r, name);
    let bp = lock(&s).pos;
    let og = rc(&mut r, &format!("data get entity {name} OnGround"));
    ck.add(
        "survive /tp",
        sp.len() == 3
            && (0..3).all(|i| (sp[i] - tp[i]).abs() < 1e-6)
            && (0..3).all(|i| (sp[i] - bp[i]).abs() < 1e-9)
            && og.contains("1b"),
        format!("server {sp:?} {og}, bot {bp:?}"),
    );
    // 8. stay online for the rest of `secs`
    let end = t0 + Duration::from_secs(secs);
    let mut next = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end {
        if lock(&s).closed.is_some() {
            break;
        }
        if Instant::now() >= next {
            let (rss, cpu) = usage();
            println!(
                "live: t={:.0}s rss={rss} kB cpu={cpu:.2} s ticks={}",
                t0.elapsed().as_secs_f64(),
                lock(&s).ticks
            );
            next += Duration::from_secs(60);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let list = rc(&mut r, "list");
    let g = lock(&s);
    ck.add(
        "online for the whole run",
        g.closed.is_none() && list.contains(name),
        format!(
            "{:.0} s, {} physics ticks; server: {list}; bot errors {:?}",
            t0.elapsed().as_secs_f64(),
            g.ticks,
            g.errors
        ),
    );
    drop(g);
    let m = &host.metrics;
    println!(
        "live: host passes {} ticks {} items {} late {}",
        m.passes.load(std::sync::atomic::Ordering::Relaxed),
        m.ticks.load(std::sync::atomic::Ordering::Relaxed),
        m.items.load(std::sync::atomic::Ordering::Relaxed),
        m.late.load(std::sync::atomic::Ordering::Relaxed)
    );
    for mut b in host.stop() {
        println!(
            "live: bot {} stats {:?}, alive drift {}, session {:?}",
            b.session.state.username,
            b.stats,
            b.alive_drift(),
            b.session.counts
        );
        b.close();
    }
    let failed = ck.rows.iter().filter(|r| !r.1).count();
    println!(
        "live: {} of {} checks passed",
        ck.rows.len() - failed,
        ck.rows.len()
    );
    i32::from(failed > 0)
}

/// `aipbot swarm`: `n` bots in this process for `secs`, walking in place (`walk`) or idle; prints RSS, CPU and the server's tick times.
pub fn swarm(
    addr: &str,
    prefix: &str,
    n: usize,
    secs: u64,
    walk: bool,
    workers: usize,
    rcon: Option<(&str, &str)>,
) -> i32 {
    let mut r = rcon.and_then(|(a, p)| Rcon::connect(a, p).ok());
    let reg = Arc::new(Registry::vanilla());
    let Ok(kit) = Kit::new(reg.clone()).map(Arc::new) else {
        return 2;
    };
    let shared = Arc::new(Shared::with_vanilla(reg));
    let (rss0, cpu0) = usage();
    let mut host = Host::new(workers);
    let t0 = Instant::now();
    for i in 0..n {
        let name = format!("{prefix}{i}");
        match connect(&host, &shared, &kit, i as u32 + 1, addr, &name) {
            Ok(b) => host.add(b, Box::new(Pace { walk, n: 0 })),
            Err(e) => eprintln!("swarm: {name}: {e}"),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!(
        "swarm: {n} connected in {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    if let Some(r) = r.as_mut() {
        let _ = r.cmd("gamerule doMobSpawning true");
    }
    let end = t0 + Duration::from_secs(secs);
    let mut next = Instant::now() + Duration::from_secs(30);
    let (mut cpu_steady, mut t_steady) = (None, None);
    let mut tq = Vec::new();
    while Instant::now() < end {
        if Instant::now() >= next {
            let (rss, cpu) = usage();
            let online = host.metrics.bots.load(std::sync::atomic::Ordering::Relaxed);
            let tick = r
                .as_mut()
                .map(|r| r.cmd("tick query").unwrap_or_default())
                .unwrap_or_default();
            let list = r
                .as_mut()
                .map(|r| r.cmd("list").unwrap_or_default())
                .unwrap_or_default();
            println!(
                "swarm: t={:.0}s online(host)={online} rss={rss} kB cpu={cpu:.2} s ticks={} late={} | server: {} | {}",
                t0.elapsed().as_secs_f64(),
                host.metrics.ticks.load(std::sync::atomic::Ordering::Relaxed),
                host.metrics.late.load(std::sync::atomic::Ordering::Relaxed),
                tick.replace('\n', " "),
                list.chars().take(60).collect::<String>()
            );
            tq.push(tick);
            if cpu_steady.is_none() && t0.elapsed() > Duration::from_secs(60) {
                cpu_steady = Some(cpu);
                t_steady = Some(Instant::now());
            }
            next += Duration::from_secs(30);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let (rss1, cpu1) = usage();
    let online = host.metrics.bots.load(std::sync::atomic::Ordering::Relaxed);
    let steady = match (cpu_steady, t_steady) {
        (Some(c), Some(t)) => format!(
            "{:.3} cpu-s/s from 60 s on",
            (cpu1 - c) / t.elapsed().as_secs_f64().max(1e-9)
        ),
        _ => "-".into(),
    };
    let bots = host.stop();
    let drift: u64 = bots.iter().map(|b| b.alive_drift()).sum();
    let send_err: u64 = bots.iter().map(|b| b.stats.send_errors).sum();
    // memory the process can name: the shared world (each distinct world the bots are in, once) and the sessions' own heap
    let mut worlds: Vec<Arc<crate::world::World>> = Vec::new();
    for w in bots.iter().filter_map(|b| b.session.world()) {
        if !worlds.iter().any(|x| Arc::ptr_eq(x, w)) {
            worlds.push(w.clone());
        }
    }
    let world: usize = worlds.iter().map(|w| w.bytes()).sum();
    let sessions: usize = bots.iter().map(|b| b.session.heap_bytes()).sum();
    println!(
        "swarm: world store {} kB ({} worlds), sessions' own heap {} kB ({:.0} kB/bot)",
        world / 1024,
        worlds.len(),
        sessions / 1024,
        sessions as f64 / 1024.0 / bots.len().max(1) as f64
    );
    println!(
        "swarm: done after {:.0} s: {online}/{n} online at the end, rss {rss0} -> {rss1} kB ({:.0} kB/bot), cpu {:.2} s total, steady {steady}; alive drift {drift}, send errors {send_err}",
        t0.elapsed().as_secs_f64(),
        (rss1 as f64 - rss0 as f64) / n.max(1) as f64,
        cpu1 - cpu0
    );
    for mut b in bots {
        b.close();
    }
    i32::from(online as usize != n)
}
