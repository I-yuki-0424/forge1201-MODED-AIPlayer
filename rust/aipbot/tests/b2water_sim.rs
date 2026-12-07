//! Unit B2WATER (docs/proposed/bot-rust/unit-b2water.md): journeys across open water on the in-process simulator. A lake 44 blocks wide
//! (three deep, walled so that the way round is long) lies between two stone shores in the air 25 over the spawn; the bot has the T26 kit
//! (tools, 64 pumpkins as its only temporary block, bread). `journey` to the far shore must arrive with the bot out of the water nearly all
//! the way (it bridges at the surface, each block taken away behind it), and leave no pumpkin in the lake. The second run starts at the
//! bottom of the lake two blocks from the shore (T26 MvW3: a pillar planned under water, never confirmed, nine segments at one cell).
//! `B2_TRACE=1` prints the bot's position every 20 ticks. Skipped without AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE.

use aipbot::bot::{Bot, Kit, Link, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::host::service::brain::{Ctl, HostSite, Kind, Order, SvcBrain, WorkCtx};
use aipbot::host::sim::{Lockstep, WorldOpts};
use aipbot::proto::json::Json;
use aipbot::skills::options::Rules;
use aipbot::skills::runner::{j, Cancel};
use aipbot::work::bot::env::{PerBot, Work};
use aipbot::work::shared::{read, WorkShared};
use aipbot::work::sites::Sites;
use aipbot::work::tempblocks::TempBlocks;
use aipbot::work::temps::Temps;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn env() -> Option<(String, [f64; 3], String)> {
    let w = std::env::var("AIPBOT_SIM_WORLD").ok()?;
    let c = std::env::var("AIPBOT_SIM_CAPTURE").ok()?;
    let meta = std::fs::read_to_string(format!("{w}/meta.json")).ok()?;
    let m = Json::parse(&meta).ok()?;
    let s = m.get("spawn");
    let spawn = [s.at(0).num()?, s.at(1).num()?, s.at(2).num()?];
    if !std::path::Path::new(&c).exists() {
        return None;
    }
    Some((format!("{w}/region"), spawn, c))
}

/// What a crossing came to.
struct Crossing {
    ok: bool,
    detail: String,
    ticks: u32,
    /// ticks with the bot's feet under the shore's walking level (in the lake)
    wet: u32,
    /// the farthest the bot went from the straight way (z)
    off: f64,
    deaths: u64,
    /// pumpkins left in the lake and the temporary blocks still registered
    left: String,
    temps: usize,
}

/// One journey across the lake; `wet_start`: from the lake's bottom two blocks off the near shore.
fn cross(wet_start: bool, addr: &str) -> Option<Crossing> {
    let (region, spawn, cap) = env()?;
    let a: Vec<String> = vec![
        "--regions".into(),
        region,
        "--spawn".into(),
        format!("{},{},{}", spawn[0], spawn[1], spawn[2]),
        "--capture".into(),
        cap,
        "--addr".into(),
        addr.into(),
    ];
    let (wo, _) = WorldOpts::parse(&a).expect("world options");
    let reg = Arc::new(Registry::try_vanilla().expect("registry"));
    let kit = Arc::new(Kit::new(reg.clone()).expect("kit"));
    let shared = Arc::new(Shared::with_vanilla(reg.clone()));
    let front = wo.open(reg).expect("sim world");
    let mut ls = Lockstep::new(front);
    let name = "Wb0";
    let bot = Bot::connect(
        shared,
        kit,
        1,
        Link::offline(&wo.addr, name),
        Options::default(),
        ls.clocks.real(),
    )
    .expect("connect");
    let ctl = Ctl::new(name);
    let clock: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(|| 0.0);
    let ws = WorkShared::new(
        Temps::new(clock),
        Sites::new(&[]),
        TempBlocks::from_env(Some("pumpkin")),
    );
    let work = Work {
        ws: Some(ws.clone()),
        ..Work::default()
    };
    let wctx = WorkCtx {
        work: Arc::new(Mutex::new(work)),
        ws: ws.clone(),
        per_bot: PerBot::default(),
        rcon: None,
        moved: None,
    };
    // the host's rules of a work bot: temporary blocks registered in the shared registry (the end check reads it)
    let site = Arc::new(HostSite {
        ws: ws.clone(),
        placed: Arc::default(),
    });
    let rules = Arc::new(Mutex::new(Arc::new(Rules::work(site))));
    ls.add(
        bot,
        Box::new(SvcBrain::new(ctl.clone(), rules).with_work(wctx)),
    );
    let mut settle = 0;
    while ls.front.players() < 1 && settle < 400 {
        ls.step();
        settle += 1;
    }
    assert_eq!(ls.front.players(), 1, "the bot joined");
    // the arena: walking level y; stone floor at y - 4, near shore x bx-4..bx+4, lake x bx+5..bx+48 (water y-3..y-1), far shore
    // x bx+49..bx+64; walls five high round it all (the way round the lake: a climb, 30 blocks out and 30 back)
    let (bx, bz) = (spawn[0].floor() as i32, spawn[2].floor() as i32);
    let y = spawn[1].floor() as i32 + 25;
    let (x0, x1, z0, z1) = (bx - 4, bx + 64, bz - 30, bz + 30);
    let r = |ls: &mut Lockstep, c: String| ls.front.rcon(&c);
    let mut cmds = vec![
        "gamerule doMobSpawning false".to_string(),
        "difficulty peaceful".into(),
        "time set 1000".into(),
        format!("fill {x0} {} {z0} {x1} {} {z1} minecraft:air", y - 5, y - 1),
        format!("fill {x0} {y} {z0} {x1} {} {z1} minecraft:air", y + 4),
        format!(
            "fill {x0} {} {z0} {x1} {} {z1} minecraft:stone",
            y - 4,
            y - 4
        ),
        format!(
            "fill {x0} {} {z0} {} {} {z1} minecraft:stone",
            y - 3,
            bx + 4,
            y - 1
        ),
        format!(
            "fill {} {} {z0} {x1} {} {z1} minecraft:stone",
            bx + 49,
            y - 3,
            y - 1
        ),
        format!(
            "fill {x0} {} {z0} {x1} {} {z0} minecraft:stone",
            y - 3,
            y + 3
        ),
        format!(
            "fill {x0} {} {z1} {x1} {} {z1} minecraft:stone",
            y - 3,
            y + 3
        ),
        format!(
            "fill {x0} {} {z0} {x0} {} {z1} minecraft:stone",
            y - 3,
            y + 3
        ),
        format!(
            "fill {x1} {} {z0} {x1} {} {z1} minecraft:stone",
            y - 3,
            y + 3
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:water",
            bx + 5,
            y - 3,
            z0 + 1,
            bx + 48,
            y - 1,
            z1 - 1
        ),
        format!("gamemode survival {name}"),
    ];
    if wet_start {
        cmds.push(format!("tp {name} {}.5 {} {}.5", bx + 7, y - 3, bz));
    } else {
        cmds.push(format!("tp {name} {}.5 {y} {}.5", bx, bz));
    }
    for it in [
        "iron_pickaxe 1",
        "iron_axe 1",
        "iron_shovel 1",
        "bread 16",
        "pumpkin 64",
    ] {
        cmds.push(format!("give {name} minecraft:{it}"));
    }
    for c in cmds {
        r(&mut ls, c);
    }
    for _ in 0..100 {
        ls.step();
    }
    ctl.order(Order {
        id: 1,
        name: "journey".into(),
        args: j::o(vec![("x", j::i((bx + 58).into())), ("z", j::i(bz.into()))]),
        routed: true,
        cancel: Cancel(Arc::new(AtomicBool::new(false))),
        kind: Kind::Op,
    });
    let mut done = None;
    let (mut t, mut wet, mut off) = (0u32, 0u32, 0.0f64);
    while done.is_none() && t < 12000 {
        ls.step();
        t += 1;
        let sn = ctl.snap();
        if sn.pos[1] < f64::from(y) - 0.4 {
            wet += 1;
        }
        off = off.max((sn.pos[2] - (f64::from(bz) + 0.5)).abs());
        if std::env::var("B2_TRACE").is_ok() && t % 20 == 0 {
            eprintln!("b2water_sim: t {t} at {:?}", sn.pos);
        }
        if let Some((_, o)) = ctl.take_done().into_iter().next() {
            done = Some(o);
        }
    }
    let s = ctl.snap();
    let left = r(
        &mut ls,
        format!(
            "fill {} {} {} {} {} {} minecraft:water replace minecraft:pumpkin",
            bx + 5,
            y - 3,
            z0 + 1,
            bx + 48,
            y - 1,
            z1 - 1
        ),
    );
    let temps = read(&ws.temps).list(|_| true).len();
    let c = Crossing {
        ok: done.as_ref().is_some_and(|o| o.ok),
        detail: done.map_or("no answer".into(), |o| {
            format!("{:?} {}", o.reason, o.detail)
        }),
        ticks: t,
        wet,
        off,
        deaths: s.deaths,
        left,
        temps,
    };
    eprintln!(
        "b2water_sim (wet start {wet_start}): ok {} in {} ticks, {} ticks in the lake, {:.1} off the way, deaths {}, pumpkins left: {}, temps {}, at {:?}: {}",
        c.ok, c.ticks, c.wet, c.off, c.deaths, c.left, c.temps, s.pos, c.detail
    );
    Some(c)
}

#[test]
fn b2water_journey_bridges_a_lake_on_the_simulator() {
    let Some(c) = cross(false, "b2water-sim:25565") else {
        eprintln!("b2water_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    };
    assert!(c.ok, "the journey arrived: {}", c.detail);
    assert_eq!(c.deaths, 0);
    // a swimmer spends 5 or more ticks a block in the water (44 blocks: 200 and more)
    assert!(c.wet <= 20, "the bot swam: {} ticks in the lake", c.wet);
    assert!(
        c.off <= 3.0,
        "the bot went round the lake: {:.1} off",
        c.off
    );
    assert!(
        !c.left.contains("Successfully"),
        "pumpkins left in the lake: {}",
        c.left
    );
    assert_eq!(c.temps, 0, "temporary blocks still registered");
}

#[test]
fn b2water_journey_from_the_bottom_of_a_lake_on_the_simulator() {
    let Some(c) = cross(true, "b2water-sim:25566") else {
        eprintln!("b2water_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    };
    assert!(c.ok, "the journey arrived: {}", c.detail);
    assert_eq!(c.deaths, 0);
    // up from the bottom and two blocks back to the shore, then over the bridge (with the option off it swam across: 195 ticks)
    assert!(c.wet <= 80, "the bot swam: {} ticks in the lake", c.wet);
    assert!(
        !c.left.contains("Successfully"),
        "pumpkins left in the lake: {}",
        c.left
    );
    assert_eq!(c.temps, 0, "temporary blocks still registered");
}
