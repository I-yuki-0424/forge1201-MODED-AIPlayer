//! Climbing scaffolding with the build mover on the in-process simulator (TASK-20261204-090; aipcore crew `Params.climb`, `Mover::climb_to`):
//! one Rust bot with no temporary blocks (so no pillar), on an arena built by RCON in the air over the cached CI world: a stone floor, a
//! scaffolding column 13 high beside it, a stone shelf one cell off the column at height. The bot climbs to the column's top, comes down to
//! the shelf (out of the column at height) and back to the floor; each walk must end on its target, the server must agree on the position
//! and the column must stand whole.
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

/// The test's job: nothing may be dug (the column is structure), its own temporary blocks (cell -> how), cobblestone as the temporary block (none given).
#[derive(Default)]
struct Hooks {
    temps: HashMap<Cell, String>,
    log: Arc<Mutex<Vec<String>>>,
}
struct R<'a>(&'a HashMap<Cell, String>);
impl Rules for R<'_> {
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        match k {
            rule::CAN_DIG => 0.0,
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
        Some(false)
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
                        let mut trace: Vec<String> = m.trace.iter().cloned().collect();
                        if !r.ok {
                            let b = io.bot();
                            let e = &b.act.body.entity;
                            trace.push(format!(
                                "body pos {:?} vel {:?} og {}",
                                e.pos, e.vel, e.on_ground
                            ));
                            let fe = mv::feet(&b);
                            for (dx, dy) in
                                [(0, -1), (0, 0), (0, 1), (1, -1), (1, 0), (1, 1), (2, 0)]
                            {
                                let c = (fe[0] + dx, fe[1] + dy, fe[2]);
                                let blk = mv::block_at(&b, c.0, c.1, c.2);
                                trace.push(format!(
                                    "cell {c:?}: {:?}",
                                    blk.map(|k| (
                                        k.state,
                                        k.name,
                                        k.shapes,
                                        b.kit.table.num(k.state, aipcore::flags::N_PHYS1)
                                    ))
                                ));
                            }
                        }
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
fn climb_a_scaffolding_column_on_the_simulator() {
    let Some((region, spawn, cap)) = env() else {
        eprintln!("build_climb_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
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
        "climb-sim:25565".into(),
    ]
    .to_vec();
    let (wo, _) = WorldOpts::parse(&a).expect("world options");
    let reg = Arc::new(Registry::try_vanilla().expect("registry"));
    let kit = Arc::new(Kit::new(reg.clone()).expect("kit"));
    let shared = Arc::new(Shared::with_vanilla(reg.clone()));
    let front = wo.open(reg).expect("sim world");
    let mut ls = Lockstep::new(front);
    let name = "Cl0";
    let bot = Bot::connect(
        shared,
        kit,
        1,
        Link::offline(&wo.addr, name),
        Options::default(),
        ls.clocks.real(),
    )
    .expect("connect");
    let (bx, bz) = (spawn[0].floor() as i32 - 3, spawn[2].floor() as i32);
    let y = spawn[1].floor() as i32 + 25;
    let (cx, cz) = (bx + 3, bz);
    let walks = vec![
        ("up the column onto its top".to_string(), [cx, y + 13, cz]),
        (
            "down to the shelf beside it".to_string(),
            [cx + 1, y + 9, cz],
        ),
        ("back to the floor".to_string(), [bx + 1, y, bz]),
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
            bx + 8,
            y + 16,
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
            "fill {cx} {y} {cz} {cx} {} {cz} minecraft:scaffolding",
            y + 12
        ),
        format!("setblock {} {} {cz} minecraft:stone", cx + 1, y + 8),
        format!("gamemode survival {name}"),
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
    let pos = ls.front.rcon(&format!("data get entity {name} Pos"));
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
    for yy in y..=y + 12 {
        assert!(
            ls.front
                .rcon(&format!(
                    "execute if block {cx} {yy} {cz} minecraft:scaffolding"
                ))
                .starts_with("Test passed"),
            "the column stands at {yy}"
        );
    }
    ls.close_all();
}
