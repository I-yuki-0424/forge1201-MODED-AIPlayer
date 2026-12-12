//! Unit B2FIGHT (docs/proposed/bot-rust/unit-b2fight.md): a bot walks 62 blocks across a walled flat stone floor on the in-process simulator
//! (Normal, day, a roof against the sun so the skeleton does not burn, no natural spawns, three wall pieces as cover) past a skeleton 9
//! blocks to the side of its way (12 from the start, where the bot stands for ten seconds first) and a drowned holding a trident in a water
//! channel 4 blocks beside it. The walk is the operator's `move_to` over the work env (travel: nav/go, which gives way to the reflex and
//! replans after it), the reflex watcher the host's own. The bot must arrive alive. Measured on real worlds before the unit: the fight reflex
//! chased archers across open ground ("was shot by Skeleton"). `B2_TRACE=1` prints the bot's health and position every 10 ticks.
//! Skipped without AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE (scripts/pc/rust.sh and scripts/bot/test.sh set them when present).

use aipbot::bot::{Bot, Kit, Link, Options};
use aipbot::client::Shared;
use aipbot::data::Registry;
use aipbot::host::service::brain::{Ctl, Kind, Order, SvcBrain, WorkCtx};
use aipbot::host::sim::{Lockstep, WorldOpts};
use aipbot::proto::json::Json;
use aipbot::skills::options::Rules;
use aipbot::skills::runner::{j, Cancel};
use aipbot::work::bot::env::{PerBot, Work};
use aipbot::work::shared::WorkShared;
use aipbot::work::sites::Sites;
use aipbot::work::tempblocks::TempBlocks;
use aipbot::work::temps::Temps;
use std::sync::atomic::AtomicBool;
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

#[test]
fn b2fight_walk_past_an_archer_and_a_trident_on_the_simulator() {
    let Some((region, spawn, cap)) = env() else {
        eprintln!("b2fight_sim: no AIPBOT_SIM_WORLD / AIPBOT_SIM_CAPTURE: skipped");
        return;
    };
    let a: Vec<String> = vec![
        "--regions".into(),
        region,
        "--spawn".into(),
        format!("{},{},{}", spawn[0], spawn[1], spawn[2]),
        "--capture".into(),
        cap,
        "--addr".into(),
        "b2fight-sim:25565".into(),
    ];
    let (wo, _) = WorldOpts::parse(&a).expect("world options");
    let reg = Arc::new(Registry::try_vanilla().expect("registry"));
    let kit = Arc::new(Kit::new(reg.clone()).expect("kit"));
    let shared = Arc::new(Shared::with_vanilla(reg.clone()));
    let front = wo.open(reg).expect("sim world");
    let mut ls = Lockstep::new(front);
    let name = "Fb0";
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
    let ws = WorkShared::new(Temps::new(clock), Sites::new(&[]), TempBlocks::default());
    let work = Work {
        ws: Some(ws.clone()),
        ..Work::default()
    };
    let wctx = WorkCtx {
        work: Arc::new(Mutex::new(work)),
        ws,
        per_bot: PerBot::default(),
        rcon: None,
        moved: None,
    };
    let rules = Arc::new(Mutex::new(Arc::new(Rules::default())));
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
    // the arena: a floor in the air 25 over the spawn (x bx-3..bx+66, z bz-17..bz+17), walled, a roof six over it
    let (bx, bz) = (spawn[0].floor() as i32, spawn[2].floor() as i32);
    let y = spawn[1].floor() as i32 + 25;
    let (x0, x1, z0, z1) = (bx - 3, bx + 66, bz - 17, bz + 17);
    let r = |ls: &mut Lockstep, c: String| ls.front.rcon(&c);
    for c in [
        "gamerule doMobSpawning false".to_string(),
        "difficulty normal".into(),
        "time set 1000".into(),
        format!("fill {x0} {} {z0} {x1} {} {z1} minecraft:air", y, y + 5),
        format!(
            "fill {x0} {} {z0} {x1} {} {z1} minecraft:stone",
            y - 1,
            y - 1
        ),
        format!(
            "fill {x0} {} {z0} {x1} {} {z1} minecraft:stone",
            y + 6,
            y + 6
        ),
        // a wall round the floor, up to the roof (the ground is 25 below)
        format!("fill {x0} {y} {z0} {x1} {} {z0} minecraft:stone", y + 5),
        format!("fill {x0} {y} {z1} {x1} {} {z1} minecraft:stone", y + 5),
        format!("fill {x0} {y} {z0} {x0} {} {z1} minecraft:stone", y + 5),
        format!("fill {x1} {y} {z0} {x1} {} {z1} minecraft:stone", y + 5),
        // cover: three wall pieces, two high, three blocks off the way on the side away from the archers
        format!(
            "fill {} {y} {} {} {} {} minecraft:stone",
            bx + 10,
            bz - 3,
            bx + 12,
            y + 1,
            bz - 3
        ),
        format!(
            "fill {} {y} {} {} {} {} minecraft:stone",
            bx + 30,
            bz - 3,
            bx + 32,
            y + 1,
            bz - 3
        ),
        format!(
            "fill {} {y} {} {} {} {} minecraft:stone",
            bx + 46,
            bz - 3,
            bx + 48,
            y + 1,
            bz - 3
        ),
        // the channel: water three deep, x bx+15..bx+25, z bz-5..bz-4, in a stone box
        format!(
            "fill {} {} {} {} {} {} minecraft:stone",
            bx + 14,
            y - 4,
            bz - 6,
            bx + 26,
            y - 1,
            bz - 3
        ),
        format!(
            "fill {} {} {} {} {} {} minecraft:water",
            bx + 15,
            y - 3,
            bz - 5,
            bx + 25,
            y - 1,
            bz - 4
        ),
        format!("gamemode survival {name}"),
        format!("tp {name} {}.5 {y} {}.5", bx, bz),
        format!("give {name} minecraft:iron_sword 1"),
        format!("give {name} minecraft:bread 16"),
        format!("summon minecraft:skeleton {}.5 {y} {}.5", bx + 8, bz + 9),
        format!(
            "summon minecraft:drowned {}.5 {} {}.5",
            bx + 20,
            y - 2,
            bz - 4
        ),
    ] {
        r(&mut ls, c);
    }
    // the drowned's main hand: a trident (summon takes no tag here; the skeleton's bow as the stack, renamed)
    {
        let mobs = &mut ls.front.srv.ents.mobs;
        let bow = mobs
            .iter()
            .flatten()
            .find(|m| m.kind.name() == "skeleton")
            .and_then(|m| m.equip[0].clone())
            .expect("the skeleton's bow");
        let mut tr = bow;
        tr.id = "trident".into();
        tr.c = Default::default();
        let d = mobs
            .iter_mut()
            .flatten()
            .find(|m| m.kind.name() == "drowned")
            .expect("the drowned");
        d.equip[0] = Some(tr);
    }
    for _ in 0..200 {
        ls.step();
    }
    let to = [bx + 62, y, bz];
    ctl.order(Order {
        id: 1,
        name: "move_to".into(),
        args: j::cell(to),
        routed: true,
        cancel: Cancel(Arc::new(AtomicBool::new(false))),
        kind: Kind::Op,
    });
    let mut done = None;
    let mut low = 20.0f64;
    let mut t = 0;
    while done.is_none() && t < 3600 {
        ls.step();
        t += 1;
        let sn = ctl.snap();
        if let Some(h) = sn.health {
            low = low.min(h);
        }
        if std::env::var("B2_TRACE").is_ok() && t % 10 == 0 {
            eprintln!("b2fight_sim: t {t} hp {:?} at {:?}", sn.health, sn.pos);
        }
        if let Some((_, o)) = ctl.take_done().into_iter().next() {
            done = Some(o);
        }
    }
    let s = ctl.snap();
    let at = r(&mut ls, format!("data get entity {name} Pos"));
    for m in ls.front.srv.ents.mobs.iter().flatten() {
        eprintln!(
            "b2fight_sim: {} at {:?} hp {} target {:?} hand {:?}",
            m.kind.name(),
            m.pos,
            m.hp,
            m.target,
            m.equip[0].as_ref().map(|i| i.id.clone())
        );
    }
    eprintln!(
        "b2fight_sim: {t} ticks, outcome {:?}, lowest health {low}, deaths {}, at {at}",
        done.as_ref()
            .map(|o| (o.ok, o.reason, o.detail.to_string())),
        s.deaths
    );
    assert_eq!(s.deaths, 0, "the bot died");
    assert!(
        done.as_ref().is_some_and(|o| o.ok),
        "the walk arrived: {:?}",
        done.map(|o| o.detail.to_string())
    );
    assert!(
        low < 20.0,
        "the archer shot at the bot (the scenario is live)"
    );
}
