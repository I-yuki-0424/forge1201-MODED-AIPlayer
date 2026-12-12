//! The build mover's driving methods on the in-process simulator (docs/proposed/bot-rust/sim.md): one Rust bot, a `Mover` with test hooks
//! (canDig everywhere, the temporary blocks in a small ledger of its own, cobblestone as the temporary block), on an arena built by RCON in
//! the air over the cached CI world: a walk, a bridge over a one-block gap with a deadly fall, a walk through a two-high wall (dug), a
//! pillar up onto a shelf four high, the way back. Each walk must end on its target, and the server is asked (RCON `execute if block`,
//! `data get entity`) what it holds: the wall's cell on the way dug, every temporary block (bridge, pillars) taken back behind the bot, the
//! bot where its client says it is.
//! Skipped without AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE (scripts/bot/test.sh mounts them when present).

use aipbot::bot::{Bot, Kit, Link, Options};
use aipbot::build::ledger::Cell;
use aipbot::build::mover::{self as mv, GotoOpts, Mover, MoverHooks, MoverRef, PathNode};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::host::sched::Brain;
use aipbot::host::sim::{Lockstep, WorldOpts};
use aipbot::proto::json::Json;
use aipbot::skills::exec::Task;
use aipcore::crew::rule;
use aipcore::world::Rules;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn env() -> Option<(String, [f64; 3], String)> {
    // the cached CI world: AIPBOT_SIM_WORLD, else under the data root (AIP_DATA); the capture: AIPBOT_SIM_CAPTURE, else the built-in one
    let w = forgeaip_sim::paths::fixture("AIPBOT_SIM_WORLD", "sim/worlds/1082013240725284109");
    let c = std::env::var("AIPBOT_SIM_CAPTURE").unwrap_or_else(|_| "builtin".into());
    let meta = std::fs::read_to_string(format!("{w}/meta.json")).ok()?;
    let m = Json::parse(&meta).ok()?;
    let s = m.get("spawn");
    let spawn = [s.at(0).num()?, s.at(1).num()?, s.at(2).num()?];
    if !(c == "builtin" || std::path::Path::new(&c).exists()) {
        return None;
    }
    Some((format!("{w}/region"), spawn, c))
}

/// The test's job: canDig everywhere, its own temporary blocks (cell -> how), cobblestone as the temporary block.
#[derive(Default)]
struct Hooks {
    temps: HashMap<Cell, String>,
    log: Arc<Mutex<Vec<String>>>,
}
struct R<'a>(&'a HashMap<Cell, String>);
impl Rules for R<'_> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        match k {
            rule::CAN_DIG => 1.0,
            rule::OWN_TEMP => f64::from(u8::from(self.0.contains_key(&(x, y, z)))),
            _ => 0.0,
        }
    }
}
impl MoverHooks for Hooks {
    fn rules(&self, _bot: &Bot, _me: &MoverRef<'_>, f: &mut dyn FnMut(&mut dyn Rules)) {
        f(&mut R(&self.temps));
    }
    fn mask(&self) -> u32 {
        1 << rule::OWN_TEMP
    }
    fn temp(&self, bot: &Bot) -> Option<String> {
        (mv::count_of(bot, "cobblestone") > 0.0).then(|| "cobblestone".into())
    }
    fn own_temp(&self, _bot: &Bot, c: Cell) -> Option<bool> {
        Some(self.temps.contains_key(&c))
    }
    fn own_pillar(&self, _bot: &Bot, c: Cell) -> Option<bool> {
        Some(self.temps.get(&c).is_some_and(|h| h == "pillar"))
    }
    fn is_temp(&self, _bot: &Bot, c: Cell) -> Option<bool> {
        Some(self.temps.contains_key(&c))
    }
    fn may_dig(&self, _bot: &Bot, _c: Cell) -> Option<bool> {
        Some(true)
    }
    fn build_block(&self, _bot: &Bot, _c: Cell) -> Option<String> {
        None
    }
    fn on_temp(&mut self, _bot: &Bot, c: Cell, how: &str, _item: &str) {
        self.temps.insert(c, how.to_string());
    }
    fn on_untemp(&mut self, _bot: &Bot, c: Cell) {
        self.temps.remove(&c);
    }
    fn on_dug(&mut self, _bot: &Bot, _c: Cell, _name: &str) {}
    fn on_temp_fail(&mut self, _bot: &Bot, c: Cell, why: &str) {
        self.log
            .lock()
            .unwrap()
            .push(format!("temp fail {c:?}: {why}"));
    }
    fn on_route(&mut self, _bot: &Bot, _route: &[PathNode]) {}
    fn on_route_done(&mut self, _bot: &Bot) {}
    fn on_pillar(&mut self, _bot: &Bot, _s: &PathNode) {}
    fn log(&mut self, line: &str) {
        self.log.lock().unwrap().push(line.to_string());
    }
}

type Out = Arc<Mutex<Vec<(String, mv::GotoResult, [i32; 3], [f64; 3], Vec<String>)>>>;

/// Runs the walks in one task (one Mover for all, as a crew bot keeps its mover).
struct MoverBrain {
    go: Arc<AtomicBool>,
    walks: Vec<(String, [i32; 3])>,
    task: Option<Task<()>>,
    seen: u64,
    out: Out,
    done: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<String>>>,
}
impl Brain for MoverBrain {
    fn tick(&mut self, bot: &mut Bot, _at: aipbot::bot::At, _ticked: bool) -> bool {
        if bot.stats.stepped > self.seen {
            self.seen = bot.stats.stepped;
            if let Some(t) = self.task.as_mut() {
                t.physics_tick(bot);
            }
        }
        false
    }
    fn after(&mut self, bot: &mut Bot, _at: aipbot::bot::At, _ticked: bool) {
        if self.task.is_none() && self.go.load(Ordering::SeqCst) {
            let walks = std::mem::take(&mut self.walks);
            let (out, done, log) = (self.out.clone(), self.done.clone(), self.log.clone());
            self.task = Some(Task::new(bot, move |io| {
                Box::pin(async move {
                    let mut m = Mover::new(
                        io.clone(),
                        Hooks {
                            log,
                            ..Hooks::default()
                        },
                    );
                    for (name, to) in walks {
                        // "flood ...": the claim's way: a flood first, then the walk takes its route out of it (no search of its own)
                        if name.starts_with("flood") {
                            let mut extra = Vec::new();
                            let p0 = mv::plans_now();
                            let fl = m.flood(4000.0, 250.0).await;
                            let p1 = mv::plans_now();
                            extra.push(format!(
                                "flood {} cells, complete {}, the target in it {}, searches {}",
                                fl.cost.len(),
                                fl.complete,
                                fl.cost.iter().any(|c| c.0 == to),
                                p1.n - p0.n
                            ));
                            let r = m.goto(to, GotoOpts::default()).await;
                            let p2 = mv::plans_now();
                            extra.push(format!(
                                "walk ok {}: routes out of the flood {}, searches {}",
                                r.ok,
                                p2.flood - p1.flood,
                                p2.n - p1.n
                            ));
                            let (f, p) = {
                                let b = io.bot();
                                (mv::feet(&b), b.act.body.entity.pos)
                            };
                            out.lock().unwrap().push((name, r, f, p, extra));
                            continue;
                        }
                        let r = m
                            .goto(
                                to,
                                GotoOpts {
                                    tries: 4,
                                    ..GotoOpts::default()
                                },
                            )
                            .await;
                        let (f, p) = {
                            let b = io.bot();
                            (mv::feet(&b), b.act.body.entity.pos)
                        };
                        let trace = m.trace.iter().cloned().collect();
                        out.lock().unwrap().push((name, r, f, p, trace));
                    }
                    done.store(true, Ordering::SeqCst);
                })
            }));
        }
        if let Some(t) = self.task.as_mut() {
            t.run_turns(bot, 64);
        }
    }
}

#[test]
fn walk_bridge_dig_pillar_on_the_simulator() {
    let Some((region, spawn, cap)) = env() else {
        eprintln!("build_mover_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    };
    let a: Vec<String> = [
        "--regions".to_string(),
        region,
        "--spawn".into(),
        format!("{},{},{}", spawn[0], spawn[1], spawn[2]),
        "--capture".into(),
        cap,
        "--addr".into(),
        "mover-sim:25565".into(),
    ]
    .to_vec();
    let (wo, _) = WorldOpts::parse(&a).expect("world options");
    let reg = Arc::new(Registry::try_vanilla().expect("registry"));
    let kit = Arc::new(Kit::new(reg.clone()).expect("kit"));
    let shared = Arc::new(Shared::with_vanilla(reg.clone()));
    let front = wo.open(reg).expect("sim world");
    let mut ls = Lockstep::new(front);
    let name = "Mv0";
    let bot = Bot::connect(
        shared,
        kit,
        1,
        Link::offline(&wo.addr, name),
        Options::default(),
        ls.clocks.real(),
    )
    .expect("connect");
    // the arena: in the air over the spawn, the ground about 25 below (a fall from it is deadly: no drop route)
    let (bx, bz) = (spawn[0].floor() as i32 - 6, spawn[2].floor() as i32);
    let y = spawn[1].floor() as i32 + 25;
    let walks = vec![
        ("walk".to_string(), [bx + 4, y, bz]),
        ("bridge".to_string(), [bx + 7, y, bz]),
        ("dig through".to_string(), [bx + 11, y, bz]),
        ("pillar onto the shelf".to_string(), [bx + 12, y + 4, bz]),
        ("back".to_string(), [bx + 8, y, bz]),
        (
            "flood, then a walk on its route".to_string(),
            [bx + 12, y, bz],
        ),
    ];
    let go = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let out: Out = Arc::default();
    let log = Arc::new(Mutex::new(Vec::new()));
    ls.add(
        bot,
        Box::new(MoverBrain {
            go: go.clone(),
            walks: walks.clone(),
            task: None,
            seen: 0,
            out: out.clone(),
            done: done.clone(),
            log: log.clone(),
        }),
    );
    let mut settle = 0;
    while ls.front.players() < 1 && settle < 400 {
        ls.step();
        settle += 1;
    }
    assert_eq!(ls.front.players(), 1, "the bot joined");
    let r = |ls: &mut Lockstep, c: String| ls.front.rcon(&c);
    for c in [
        format!(
            "fill {} {} {} {} {} {} minecraft:air",
            bx - 2,
            y - 1,
            bz - 4,
            bx + 16,
            y + 8,
            bz + 4
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            bx,
            y - 1,
            bz - 2,
            bx + 4,
            y - 1,
            bz + 2
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            bx + 6,
            y - 1,
            bz - 2,
            bx + 13,
            y - 1,
            bz + 2
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            bx + 9,
            y,
            bz - 2,
            bx + 9,
            y + 1,
            bz + 2
        ),
        format!("setblock {} {} {} minecraft:stone", bx + 12, y + 3, bz),
        format!("gamemode survival {name}"),
        format!("give {name} minecraft:cobblestone 64"),
        format!("give {name} minecraft:iron_pickaxe 1"),
        format!(
            "tp {name} {} {y} {}",
            f64::from(bx) + 0.5,
            f64::from(bz) + 0.5
        ),
    ] {
        let a = r(&mut ls, c.clone());
        eprintln!("rcon {c}: {a}");
    }
    for _ in 0..80 {
        ls.step();
    }
    go.store(true, Ordering::SeqCst);
    let mut t = 0;
    while !done.load(Ordering::SeqCst) && t < 12000 {
        ls.step();
        t += 1;
    }
    let res = out.lock().unwrap().clone();
    for l in log.lock().unwrap().iter() {
        eprintln!("log: {l}");
    }
    for (n, g, f, p, trace) in &res {
        eprintln!(
            "{n}: ok {} steps {} why {:?} feet {f:?} pos {p:?}",
            g.ok, g.steps, g.why
        );
        for l in trace {
            eprintln!("    {l}");
        }
    }
    assert!(
        done.load(Ordering::SeqCst),
        "the walks ended within {t} ticks"
    );
    for ((n, to), (_, g, f, _, _)) in walks.iter().zip(&res) {
        assert!(g.ok, "{n}: {:?}", g.why);
        assert_eq!(f, to, "{n}: ends on its target");
    }
    for _ in 0..40 {
        ls.step();
    }
    let air = |ls: &mut Lockstep, c: [i32; 3]| {
        ls.front
            .rcon(&format!(
                "execute if block {} {} {} minecraft:air",
                c[0], c[1], c[2]
            ))
            .starts_with("Test passed")
    };
    // the wall's upper cell on the line of the walk dug (the plan steps up onto the wall through it, cheaper than two digs), the base stands
    assert!(
        air(&mut ls, [bx + 9, y + 1, bz]) && !air(&mut ls, [bx + 9, y, bz]),
        "the wall dug where the walk went through"
    );
    let pos = ls.front.rcon(&format!("data get entity {name} Pos"));
    eprintln!("server: {pos}");
    // (the client now, after the settling ticks: the body still slid a little after the last walk)
    let last = ls.bot(0).map_or([0.0; 3], |b| b.act.body.entity.pos);
    let nums: Vec<f64> = pos
        .split(['[', ']', ','])
        .filter_map(|s| s.trim().trim_end_matches('d').parse().ok())
        .collect();
    assert_eq!(nums.len(), 3, "server position: {pos}");
    for k in 0..3 {
        assert!(
            (nums[k] - last[k]).abs() < 0.01,
            "server {nums:?} vs client {last:?}"
        );
    }
    let mut left = Vec::new();
    for x in bx - 2..=bx + 16 {
        for yy in y - 1..=y + 8 {
            for z in bz - 4..=bz + 4 {
                if ls
                    .front
                    .rcon(&format!(
                        "execute if block {x} {yy} {z} minecraft:cobblestone"
                    ))
                    .starts_with("Test passed")
                {
                    left.push([x, yy, z]);
                }
            }
        }
    }
    eprintln!("temporary blocks left in the arena: {left:?}");
    // (TASK-097 M4 retires "every temporary block taken back": a walk no longer digs the bot's own access before it plans; the access
    // stays while the bot works in the area and the sweep takes it with the area. What stands is what the walks placed: a bridge block and
    // the pillar of four, within the cap)
    assert!(
        left.len() <= 6,
        "no more temporary blocks than the walks placed: {left:?}"
    );

    let fl = &res[5].4;
    assert!(
        fl.len() == 2 && fl[1].contains("routes out of the flood 1, searches 0"),
        "the walk after the flood took the flood's route: {fl:?}"
    );
    ls.close_all();
}
