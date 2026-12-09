//! `forgeaip-sim dt FILE...`: the Rust side of the differential test against the real Fabric 1.21.1 server (docs/proposed/fabric-engine/dt.md,
//! scripts/dt/run.sh, the real side tools/dt-mod). One fresh world per scenario: chunks -2..2, stone y -64..-1 (the real side's flat world,
//! whose area x/z -16..31 it refills before each scenario), the real side's game rules, game time and day time 6000; then the scenario's seeds:
//! Level.random.setSeed(seed), Level.randValue = seed, the mob counter (Ents.seed) seed + 1000 and the falling-block counter
//! (rt.entity_seed) seed + 2000, the item / orb counter (rt.item_seed) seed + 3000, the ShufflingLists' (Ents.shuffle_seed) seed + 4000, Sensor.RANDOM seed + 5000, the entity ids from 1000, the loot random sequences from world seed 1, a phantom player at the box's centre for the random-tick chunk loop (rt.phantom; the real side's
//! mixin.ChunkTickOrder). Then the setup commands, a dump, and every step with a dump after it; one JSON line per scenario on stdout.
//! Steps: {"run": [commands]}, {"ticks": N}, {"use_on"|"use"|"break": {item, count, pos, face, hit, player, yaw, pitch, sneak}}: a player
//! `dt` joins for the action only (the real side's FakePlayer is never in the level, so no mob sees it and it picks nothing up).
use super::items::Item;
use super::Server;
use crate::data::Data;
use crate::jrand::JRandom;
use crate::json::{self, J};
use crate::nbt::N;
use crate::sim::Sim;
use crate::tile::{Chunk, Section, Tile, MINY};
use std::rc::Rc;

pub const DIRS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

/// The real side's flat world: 5 x 5 chunks around (0, 0), stone below y 0.
pub fn world(d: Rc<Data>) -> Server { world_r(d, 2) }
/// The scenario world of chunks -r..r (unit unload: `wide` scenarios load the real side's FULL ring around the forced -2..2 too).
pub fn world_r(d: Rc<Data>, r: i32) -> Server {
    let stone = d.bid("stone");
    let n = (2 * r + 1) as usize;
    let chunks = (0..n * n).map(|_| Some(Chunk { secs: (0..crate::tile::SECS).map(|s| Section::Uniform(if (s as i32) * 16 + MINY < 0 { stone } else { 0 })).collect() })).collect();
    let tile = Rc::new(Tile { extra: Default::default(), name: "dt".into(), site: [0, 0, 0], cx0: -r, cz0: -r, w: n as i32, h: n as i32, chunks });
    let mut s = Sim::new(d.clone(), tile, 1);
    s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
    let mut srv = Server::new(d, s);
    srv.spawn = [8.5, 0.0, 8.5]; srv.s.rt.pop_drops = true;
    srv.set_world_seed(1);                                                      // the real side's level-seed: the loot tables' random sequences
    srv.keys.fake = Some("dt".into());                                       // the action player has the FakePlayer's UUID (unit DT10)
    srv.allow_flight = false;                                                   // the real side's server.properties (unit DT11: the floating kick)
    srv
}

pub(super) fn nj(t: &N) -> J {
    match t {
        N::Byte(x) => J::n(*x), N::Short(x) => J::n(*x), N::Int(x) => J::n(*x), N::Long(x) => J::Num(*x as f64),
        // a float as Java prints it (Float.toString's shortest digits), read back as a double: what the real side's JSON holds
        N::Float(x) => J::Num(format!("{}", x).parse().unwrap_or(*x as f64)), N::Double(x) => J::Num(*x),
        N::Bytes(v) => J::Arr(v.iter().map(|&x| J::n(x)).collect()), N::Ints(v) => J::Arr(v.iter().map(|&x| J::n(x)).collect()),
        N::Longs(v) => J::Arr(v.iter().map(|&x| J::Num(x as f64)).collect()), N::Str(s) => J::st(s),
        N::List(v) => J::Arr(v.iter().map(nj).collect()),
        N::Comp(v) => { let mut v: Vec<(String, J)> = v.iter().map(|(k, x)| (k.clone(), nj(x))).collect(); v.sort_by(|a, b| a.0.cmp(&b.0)); J::Obj(v) }
    }
}

fn bx(sc: &J) -> [i32; 6] { let b = sc.get("box").arr(); let g = |i: usize| b.get(i).map_or(0, |x| x.i() as i32); [g(0), g(1), g(2), g(3), g(4), g(5)] }
fn inside(b: &[i32; 6], x: i32, y: i32, z: i32) -> bool { x >= b[0] && x <= b[3] && y >= b[1] && y <= b[4] && z >= b[2] && z <= b[5] }

/// The state as BlockStateParser.serialize writes it: minecraft:name[k=v,...].
pub fn state_str(d: &Data, id: u16) -> String {
    let p = d.props_of_state(id);
    let n = format!("minecraft:{}", d.block(id).name);
    if p.is_empty() { n } else { format!("{}[{}]", n, p.iter().map(|(k, v)| format!("{}={}", k, v)).collect::<Vec<_>>().join(",")) }
}

/// One dump of the box: blocks (not air), block entities, scheduled block and fluid ticks (the chunk's saved form), entities with their NBT.
pub fn dump(srv: &mut Server, b: &[i32; 6], what: &str) -> J {
    srv.presave();                                                              // the save's own effects (save_keys.rs, unit SV2)
    let mut blocks = vec![];
    for y in b[1]..=b[4] { for z in b[2]..=b[5] { for x in b[0]..=b[3] {
        let Some(id) = srv.s.blk(x, y, z) else { continue };
        if srv.d.block(id).name.ends_with("air") { continue; }
        blocks.push((format!("{},{},{}", x, y, z), J::st(&state_str(&srv.d, id))));
    } } }
    let (mut bes, mut ticks, mut fticks) = (vec![], vec![], vec![]);
    for cz in (b[2] >> 4)..=(b[5] >> 4) { for cx in (b[0] >> 4)..=(b[3] >> 4) {
        if srv.s.blk(cx * 16, 0, cz * 16).is_none() { continue; }
        let t = srv.chunk_tag(cx, cz, super::dims::OVERWORLD, None);
        let at = |e: &N| (e.get("x").map_or(0, |v| v.int()) as i32, e.get("y").map_or(0, |v| v.int()) as i32, e.get("z").map_or(0, |v| v.int()) as i32);
        for e in t.get("block_entities").map_or(&[][..], |l| l.list()) { let (x, y, z) = at(e); if inside(b, x, y, z) { bes.push((format!("{},{},{}", x, y, z), nj(e))); } }
        for e in t.get("block_ticks").map_or(&[][..], |l| l.list()) { let (x, y, z) = at(e); if inside(b, x, y, z) { ticks.push(nj(e)); } }
        for e in t.get("fluid_ticks").map_or(&[][..], |l| l.list()) { let (x, y, z) = at(e); if inside(b, x, y, z) { fticks.push(nj(e)); } }
    } }
    // a block entity the Rust server keeps no state for (an empty container, a bell, a sign ...): its id, as the real side always saves one
    for y in b[1]..=b[4] { for z in b[2]..=b[5] { for x in b[0]..=b[3] {
        let Some(id) = srv.s.blk(x, y, z) else { continue };
        let k = format!("{},{},{}", x, y, z);
        if !srv.d.fact(id).be || bes.iter().any(|e: &(String, J)| e.0 == k) { continue; }
        bes.push((k, J::o(vec![("id", J::st(&format!("minecraft:{}", srv.d.block(id).name))), ("x", J::n(x)), ("y", J::n(y)), ("z", J::n(z))])));
    } } }
    let mut tags: Vec<N> = srv.more_entity_tags().into_iter().map(|(_, t)| t).collect();
    for e in srv.s.fl.items.iter().filter(|e| e.n > 0) { tags.push(srv.item_ent_tag(e)); }
    // the end crystals (written by save.rs beside the other entities; unit DT8)
    for c in srv.ents.boss.dragon.crystals.iter().filter(|c| !c.removed) { if let Some(t) = srv.save_crystal(c.id) { tags.push(t); } }
    let mut ents = vec![];
    for (k, t) in tags.iter().enumerate() {
        let p: Vec<f64> = t.get("Pos").map_or(vec![], |l| l.list().iter().map(|v| if let N::Double(x) = v { *x } else { 0.0 }).collect());
        if p.len() != 3 || p[0] < b[0] as f64 || p[0] >= b[3] as f64 + 1.0 || p[1] < b[1] as f64 || p[1] >= b[4] as f64 + 1.0 || p[2] < b[2] as f64 || p[2] >= b[5] as f64 + 1.0 { continue; }
        let ty = t.get("id").map_or("", |v| v.str()).to_string();
        let mut nbt = nj(t);
        if let J::Obj(v) = &mut nbt { v.retain(|(k, _)| k != "id"); }
        ents.push(J::o(vec![("type", J::st(&ty)), ("k", J::n(k as f64)), ("nbt", nbt)]));
    }
    if let Some(p) = super::dt11::entity(srv) { ents.push(p); }                // unit DT11: the moving player
    J::o(vec![("what", J::st(what)), ("time", J::Num(srv.s.tick as f64)), ("blocks", J::Obj(blocks)), ("bes", J::Obj(bes)), ("ticks", J::Arr(ticks)),
        ("fluid_ticks", J::Arr(fticks)), ("entities", J::Arr(ents))])
}

/// A command as a request (`cmd`), so what it sets off (drops, dispensers, comparator readings) is flushed before the next one, as each
/// vanilla command's effects happen inside it.
fn cmd(srv: &mut Server, line: &str) { crate::jrand::trace_line(format!("C {}", line.trim_start_matches('/'))); let r = J::o(vec![("op", J::st("cmd")), ("line", J::st(line.trim_start_matches('/')))]).dump(); q(srv, r); }
pub(super) fn q(srv: &mut Server, line: String) -> J { let a = match json::parse(&line) { Ok(j) => srv.handle(&j), Err(e) => J::o(vec![("error", J::st(&e))]) }; super::dt11::seen(&a); a }

/// A player action as the real side's FakePlayer does it: the item in the main hand, the player at `player` looking (yaw, pitch).
fn act(srv: &mut Server, kind: &str, a: &J) {
    // the FakePlayer was made before any scenario: its id (below the scenario's first) is not drawn from the counter, while the ids of
    // what the action makes (drops, placed entities) are: only the join's draw is given back
    let (eid, nid) = (srv.next_eid, srv.s.next_id);
    srv.next_eid = 999; srv.s.next_id = 999;
    q(srv, r#"{"op":"join","p":"dt"}"#.into());
    srv.next_eid = eid; srv.s.next_id = nid;
    act_as(srv, kind, a);
    q(srv, r#"{"op":"leave","p":"dt"}"#.into());
}
fn act_as(srv: &mut Server, kind: &str, a: &J) {
    let Some(pi) = srv.pidx("dt") else { return };
    let tp = srv.players[pi].next_tp - 1;
    q(srv, format!(r#"{{"op":"confirm","p":"dt","tp":{}}}"#, tp));
    let v3 = |k: &str, d: [f64; 3]| { let x = a.get(k).arr(); if x.len() == 3 { [x[0].f(), x[1].f(), x[2].f()] } else { d } };
    let p = v3("player", [0.5, 0.0, 0.5]);
    let (yaw, pitch) = (a.get("yaw").f(), a.get("pitch").f());
    srv.teleport(pi, p[0], p[1], p[2], Some(yaw), Some(pitch));
    let tp = srv.players[pi].next_tp - 1;
    q(srv, format!(r#"{{"op":"confirm","p":"dt","tp":{}}}"#, tp));
    { let pl = &mut srv.players[pi]; pl.gm = 0; pl.yaw = yaw; pl.pitch = pitch; pl.sneak = a.get("sneak") == &J::Bool(true);
      for s in pl.inv.iter_mut() { *s = None; } pl.held = 0;
      // an attack at full strength, as the real side's FakePlayer is given (tools/dt-mod LivingAccess; unit DT10)
      if kind == "attack" { pl.attack_ticker = 100; }
      if !a.get("item").s().is_empty() { pl.inv[36] = Some(Item::new(a.get("item").s(), if a.get("count").is_null() { 1 } else { a.get("count").i().max(1) as u32 })); } }
    let c = v3("pos", [0.0; 3]); let c = [c[0].floor() as i32, c[1].floor() as i32, c[2].floor() as i32];
    match kind {
        "use_on" => {
            let face = if a.get("face").s().is_empty() { "up" } else { a.get("face").s() };
            let fi = DIRS.iter().position(|&f| f == face).unwrap_or(1);
            let dh = [[0.5, 0.0, 0.5], [0.5, 1.0, 0.5], [0.5, 0.5, 0.0], [0.5, 0.5, 1.0], [0.0, 0.5, 0.5], [1.0, 0.5, 0.5]][fi];
            let h = v3("hit", dh);
            q(srv, format!(r#"{{"op":"use_on","p":"dt","hand":0,"x":{},"y":{},"z":{},"face":{},"cx":{},"cy":{},"cz":{},"seq":1}}"#, c[0], c[1], c[2], fi, h[0], h[1], h[2]));
        }
        "use" => { q(srv, r#"{"op":"use","p":"dt","hand":0,"seq":1}"#.into()); }
        // unit DT8: Player.interactOn / Player.attack on the entity of type `target` nearest to the player (the first in spawn order on a tie)
        "interact" | "attack" => if let Some(t) = nearest(srv, a.get("target").s(), p) {
            // unit DT14: `at` (relative to the entity) makes the interaction an INTERACT_AT first (ArmorStand.interactAt)
            let at = a.get("at").arr();
            if kind == "interact" && at.len() == 3 { q(srv, format!(r#"{{"op":"interact","p":"dt","target":{},"hand":0,"at":[{},{},{}]}}"#, t, at[0].f(), at[1].f(), at[2].f())); }
            else { q(srv, format!(r#"{{"op":"{}","p":"dt","target":{},"hand":0}}"#, kind, t)); }
        },
        _ => { srv.destroy(pi, c); }
    }
}

/// unit DT8: the network id of the mob or vehicle of this type nearest to `p` (the lowest id on a tie: spawn order).
fn nearest(srv: &Server, ty: &str, p: [f64; 3]) -> Option<i32> {
    let ty = ty.trim_start_matches("minecraft:");
    let d2 = |q: [f64; 3]| (0..3).map(|k| (q[k] - p[k]).powi(2)).sum::<f64>();
    let mobs = srv.ents.live().filter(|m| m.kind.name() == ty).map(|m| (d2(m.pos), m.id));
    let carts = srv.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed && v.kind.name() == ty).map(|v| (d2(v.pos), v.id));
    let crystals = srv.ents.boss.dragon.crystals.iter().filter(|c| !c.removed && ty == "end_crystal").map(|c| (d2(c.pos), c.id));
    let hangs = srv.hang_near(ty, p).into_iter();                                // unit DT14: item frames, paintings
    mobs.chain(carts).chain(crystals).chain(hangs).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))).map(|x| x.1)
}

/// One scenario: the dumps after the setup and after every step.
pub fn run_one(d: Rc<Data>, sc: &J) -> J {
    // unit unload: `wide` N = chunks -N..N loaded and the ticket levels on, as the real side holds them (forceload -2..2: FULL to 4,
    // block ticking to 3, entity ticking -2..2; the chunk list cut to -2..2 by dt-mod ChunkTickOrder)
    let wide = if sc.get("wide").is_null() { 0 } else { sc.get("wide").i() as i32 };
    let mut srv = if wide > 2 { world_r(d, wide) } else { world(d) };
    if wide > 2 {
        for x in -2..=2 { for z in -2..=2 { srv.forced.insert((x, z)); } }
        srv.s.rt.tickets.want = Some(true); srv.s.rt.tickets.area = Some([-2, -2, 2, 2]);
    }
    let b = bx(sc);
    super::dt11::reset();
    for c in ["gamerule doMobSpawning false", "gamerule doWeatherCycle false", "gamerule doDaylightCycle false", "gamerule doTraderSpawning false",
        "gamerule doPatrolSpawning false", "gamerule doInsomnia false", "gamerule randomTickSpeed 3", "difficulty normal", "weather clear", "time set 6000"] { cmd(&mut srv, c); }
    let seed = if sc.get("seed").is_null() { 1 } else { sc.get("seed").i() };
    srv.s.tick = 6000; srv.day = 6000; srv.s.rs.time = 6000;
    srv.s.rt.random = JRandom::new(seed); srv.s.rt.rand_value = seed as i32;
    // DT_TRACE=id,id|all: every Level.random draw of these scenarios with its caller, on stderr (the real side's -Ddt.trace, dt.md)
    let traced = std::env::var("DT_TRACE").is_ok_and(|v| v.split(',').any(|x| x == "all" || x == sc.get("id").s()));
    // DT_TRACE_MOB=1: the first entity random of the mob counter instead (unit DT10; the real side's -Ddt.tracemob=true)
    let mob = std::env::var("DT_TRACE_MOB").is_ok_and(|v| v == "1");
    if traced { if mob { crate::jrand::trace_next(true); } else { srv.s.rt.random.set_trace(true); } crate::jrand::trace_take(true); }
    srv.ents.seed = seed + 1000; srv.s.rt.entity_seed = seed + 2000;
    // unit DT6: the item / orb counter, the ShufflingLists' counter and Sensor.RANDOM (dt-mod EntitySeed, ShufflingSeed, SensorAccess)
    srv.s.rt.item_seed = seed + 3000; srv.ents.shuffle_seed = seed + 4000; srv.ents.sensor_rng = JRandom::new(seed + 5000);
    srv.s.next_id = 1000; srv.next_eid = 1000;                                   // the real side's Entity.ENTITY_COUNTER (dt-mod EntityCounter)
    srv.s.rt.phantom = Some([(b[0] + b[3]) as f64 / 2.0 + 0.5, b[1] as f64, (b[2] + b[5]) as f64 / 2.0 + 0.5]);
    for (k, v) in sc.get("rules").obj() { let v = match v { J::Str(s) => s.clone(), J::Bool(x) => x.to_string(), x => x.i().to_string() }; cmd(&mut srv, &format!("gamerule {} {}", k, v)); }
    for c in sc.get("setup").arr() { cmd(&mut srv, c.s()); }
    let mut dumps = vec![dump(&mut srv, &b, "setup")];
    for st in sc.get("steps").arr() {
        if !st.get("ticks").is_null() {
            for _ in 0..st.get("ticks").i() { crate::jrand::trace_line(format!("T {}", srv.s.tick)); q(&mut srv, r#"{"op":"tick"}"#.into()); }
            dumps.push(dump(&mut srv, &b, "ticks"));
        } else if !st.get("run").is_null() {
            for c in st.get("run").arr() { cmd(&mut srv, c.s()); }
            dumps.push(dump(&mut srv, &b, "run"));
        // unit DT11: the moving player (dt11.rs): join, a `move` step's entries with a tick after each, leave
        } else if !st.get("join").is_null() { super::dt11::join(&mut srv, st.get("join")); dumps.push(dump(&mut srv, &b, "join"));
        } else if !st.get("leave").is_null() { super::dt11::leave(&mut srv); dumps.push(dump(&mut srv, &b, "leave"));
        } else if !st.get("move").is_null() {
            for e in st.get("move").arr() { super::dt11::entry(&mut srv, e); crate::jrand::trace_line(format!("T {}", srv.s.tick)); q(&mut srv, r#"{"op":"tick"}"#.into()); }
            dumps.push(dump(&mut srv, &b, "move"));
        } else if let Some(kind) = ["use_on", "use", "break", "interact", "attack"].into_iter().find(|k| !st.get(k).is_null()) {
            act(&mut srv, kind, st.get(kind));
            dumps.push(dump(&mut srv, &b, kind));
        } else { dumps.push(J::o(vec![("error", J::st("unknown step"))])); break; }
    }
    if traced { crate::jrand::trace_next(false); for l in crate::jrand::trace_take(false) { eprintln!("{}", l); } }
    J::o(vec![("id", sc.get("id").clone()), ("steps", J::Arr(dumps))])
}

/// `forgeaip-sim dt FILE...`: one JSON line per scenario on stdout.
pub fn run(args: &[String]) -> Result<(), String> {
    let mut path = format!("{}/data/data-1.21.1.json", env!("CARGO_MANIFEST_DIR"));
    if !std::path::Path::new(&path).exists() { path = "tools/sim/data/data-1.21.1.json".into(); }
    let d = Rc::new(Data::from_file(&path)?);
    for f in args {
        let sc = json::parse(&std::fs::read_to_string(f).map_err(|e| format!("{}: {}", f, e))?)?;
        println!("{}", run_one(d.clone(), &sc).dump());
    }
    Ok(())
}

#[cfg(test)]
#[path = "dt6_tests.rs"]
mod dt6_tests;
#[cfg(test)]
mod tests {
    use super::*;
    fn d() -> Rc<Data> { super::super::tests::d() }
    #[test]
    fn dt_state_strings_follow_block_state_parser() {
        let d = d();
        assert_eq!(state_str(&d, d.bid("stone")), "minecraft:stone");
        let s = state_str(&d, d.bid("repeater"));
        assert!(s.starts_with("minecraft:repeater[") && s.contains("delay=") && s.contains("facing="), "{}", s);
    }
    #[test]
    fn dt_scenario_runs_and_dumps_each_step() {
        let sc = json::parse(r#"{"id":"t","box":[0,-1,0,4,1,1],"setup":["setblock 1 0 0 minecraft:redstone_wire"],"steps":[{"run":["setblock 0 0 0 minecraft:redstone_block"]},{"ticks":2}]}"#).unwrap();
        let r = run_one(d(), &sc);
        let st = r.get("steps").arr();
        assert_eq!(st.len(), 3);
        assert_eq!(st[0].get("time").i(), 6000);
        assert_eq!(st[2].get("time").i(), 6002);
        assert!(st[1].get("blocks").get("1,0,0").s().contains("power=15"), "{}", st[1].get("blocks").dump());
        assert_eq!(st[0].get("blocks").get("0,-1,0").s(), "minecraft:stone");
    }
    fn run(sc: &str) -> Vec<J> { run_one(d(), &json::parse(sc).unwrap()).get("steps").arr().to_vec() }
    fn blk(st: &J, k: &str) -> String { st.get("blocks").get(k).s().to_string() }
    #[test]
    fn dt_slime_drags_the_floor_so_the_piston_refuses() {
        // PistonStructureResolver.addBranchingBlocks: the slime sticks to the stone floor below, whose row is longer than 12 (the real server: no move)
        let st = run(r#"{"id":"t","box":[0,-1,0,6,2,3],"setup":["setblock 1 0 1 minecraft:sticky_piston[facing=east]","setblock 2 0 1 minecraft:slime_block"],
            "steps":[{"run":["setblock 0 0 1 minecraft:redstone_block"]},{"ticks":3}]}"#);
        assert!(blk(&st[2], "1,0,1").contains("extended=false"), "{}", blk(&st[2], "1,0,1"));
        assert_eq!(blk(&st[2], "2,0,1"), "minecraft:slime_block");
        // up in the air the slime carries the block on top of it
        let st = run(r#"{"id":"t","box":[0,-1,0,6,4,3],"setup":["setblock 1 2 1 minecraft:sticky_piston[facing=east]","setblock 2 2 1 minecraft:slime_block","setblock 2 3 1 minecraft:oak_planks"],
            "steps":[{"run":["setblock 0 2 1 minecraft:redstone_block"]},{"ticks":3}]}"#);
        assert_eq!(blk(&st[2], "3,2,1"), "minecraft:slime_block");
        assert_eq!(blk(&st[2], "3,3,1"), "minecraft:oak_planks");
        assert_eq!(blk(&st[2], "2,3,1"), "");
    }
    #[test]
    fn dt_tripwire_hook_faces_away_from_its_block() {
        let st = run(r#"{"id":"t","box":[0,-1,0,6,2,3],"setup":["setblock 1 0 1 minecraft:stone"],
            "steps":[{"use_on":{"item":"minecraft:tripwire_hook","pos":[1,0,1],"face":"east","player":[3.5,0,1.5],"yaw":90}}]}"#);
        assert_eq!(blk(&st[1], "2,0,1"), "minecraft:tripwire_hook[attached=false,facing=east,powered=false]");
    }
    #[test]
    fn dt_snow_layers_melt_in_block_light() {
        let st = run(r#"{"id":"t","box":[0,-1,0,8,2,8],"rules":{"randomTickSpeed":200},"setup":["setblock 4 0 4 minecraft:glowstone","setblock 3 0 4 minecraft:snow[layers=3]","setblock 7 0 7 minecraft:snow"],
            "steps":[{"ticks":40}]}"#);
        assert_eq!(blk(&st[1], "3,0,4"), "");
        assert_eq!(blk(&st[1], "7,0,7"), "minecraft:snow[layers=1]");
    }
    #[test]
    fn dt_drops_pop_from_level_random_as_the_real_server() {
        // the real Fabric 1.21.1 server, seed 1 (scripts/dt it_drop_merge): Block.popResource's first item
        let st = run(r#"{"id":"t","box":[0,-1,0,6,6,6],"setup":["setblock 2 3 2 minecraft:cobblestone"],"steps":[{"run":["setblock 2 3 2 minecraft:air destroy"]}]}"#);
        let e = &st[1].get("entities").arr()[0];
        let p: Vec<f64> = e.get("nbt").get("Pos").arr().iter().map(|v| v.f()).collect();
        assert_eq!(p, vec![2.6154390953516455, 3.330040405746101, 2.3538574206548586]);
        assert_eq!(e.get("nbt").get("Motion").arr()[0].f(), -0.033456588808097765);
    }
    #[test]
    fn dt_item_command_leaves_comparators_unaware() {
        // ItemCommands.setBlockItem: Container.setItem without setChanged, so the comparator keeps reading 0 (the real server)
        let st = run(r#"{"id":"t","box":[0,-1,0,3,1,4],"setup":["setblock 1 0 1 minecraft:hopper","setblock 1 0 2 minecraft:comparator[facing=north]"],
            "steps":[{"run":["item replace block 1 0 1 container.0 with minecraft:cobblestone 64"]},{"ticks":3}]}"#);
        assert!(blk(&st[2], "1,0,2").contains("powered=false"), "{}", blk(&st[2], "1,0,2"));
    }
    #[test]
    fn dt_dispenser_picks_a_slot_as_get_random_slot() {
        // the real server, seed 1 (ds_dispense_item): the first item out is the cobblestone of slot 0
        let st = run(r#"{"id":"t","box":[0,-1,0,15,4,4],"setup":["setblock 1 0 2 minecraft:dispenser[facing=east]","item replace block 1 0 2 container.0 with minecraft:cobblestone 3","item replace block 1 0 2 container.4 with minecraft:oak_planks 2"],
            "steps":[{"run":["setblock 0 0 2 minecraft:redstone_block"]},{"ticks":4}]}"#);
        let e = &st[2].get("entities").arr()[0];
        assert_eq!(e.get("nbt").get("Item").get("id").s(), "minecraft:cobblestone");
    }
    #[test]
    fn dt_bubble_columns_form_over_soul_sand_and_magma() {
        let st = run(r#"{"id":"t","box":[0,-1,0,6,4,3],"setup":["fill 1 0 1 1 3 1 minecraft:water","fill 4 0 1 4 3 1 minecraft:water","setblock 1 -1 1 minecraft:soul_sand","setblock 4 -1 1 minecraft:magma_block"],
            "steps":[{"ticks":19},{"ticks":2},{"run":["setblock 1 -1 1 minecraft:stone"]},{"ticks":10}]}"#);
        assert_eq!(st[0].get("ticks").arr().iter().filter(|t| t.get("i").s() == "minecraft:soul_sand" && t.get("t").i() == 20).count(), 1);
        assert_eq!(blk(&st[1], "1,3,1"), "minecraft:water[level=0]");
        assert_eq!(blk(&st[2], "1,3,1"), "minecraft:bubble_column[drag=false]");
        assert_eq!(blk(&st[2], "4,0,1"), "minecraft:bubble_column[drag=true]");
        assert_eq!(blk(&st[4], "1,3,1"), "minecraft:water[level=0]");
    }
    #[test]
    fn dt_dispenser_primes_tnt_and_lights_fire() {
        let st = run(r#"{"id":"t","box":[0,-1,0,6,3,6],"setup":["setblock 1 0 1 minecraft:dispenser[facing=east]","item replace block 1 0 1 container.0 with minecraft:tnt 1",
            "setblock 1 0 4 minecraft:dispenser[facing=east]","setblock 2 -1 4 minecraft:netherrack","item replace block 1 0 4 container.0 with minecraft:flint_and_steel 1"],
            "steps":[{"run":["setblock 0 0 1 minecraft:redstone_block","setblock 0 0 4 minecraft:redstone_block"]},{"ticks":4}]}"#);
        assert!(st[2].get("entities").arr().iter().any(|e| e.get("type").s() == "minecraft:tnt"));
        assert!(blk(&st[2], "2,0,4").starts_with("minecraft:fire"), "{}", blk(&st[2], "2,0,4"));
    }
    #[test]
    fn dt_shears_disarm_a_tripwire_which_its_hooks_write_back() {
        // TripWireBlock.playerWillDestroy + TripWireHookBlock.calculateState: the hooks detach and rewrite the disarmed string (the real server)
        let st = run(r#"{"id":"t","box":[0,-1,0,8,3,4],"setup":["setblock 1 0 1 minecraft:stone","setblock 6 0 1 minecraft:stone"],
            "steps":[{"use_on":{"item":"minecraft:tripwire_hook","pos":[1,0,1],"face":"east","player":[3.5,0,1.5],"yaw":90}},
              {"use_on":{"item":"minecraft:tripwire_hook","pos":[6,0,1],"face":"west","player":[3.5,0,1.5],"yaw":-90}},
              {"use_on":{"item":"minecraft:string","pos":[2,-1,1],"face":"up","player":[2.5,0,3.5],"yaw":180}},{"use_on":{"item":"minecraft:string","pos":[3,-1,1],"face":"up","player":[3.5,0,3.5],"yaw":180}},
              {"use_on":{"item":"minecraft:string","pos":[4,-1,1],"face":"up","player":[4.5,0,3.5],"yaw":180}},{"use_on":{"item":"minecraft:string","pos":[5,-1,1],"face":"up","player":[5.5,0,3.5],"yaw":180}},{"ticks":2},
              {"break":{"item":"minecraft:shears","pos":[3,0,1],"player":[3.5,0,3.5]}}]}"#);
        let last = st.last().unwrap();
        assert!(blk(last, "3,0,1").contains("disarmed=true"), "{}", blk(last, "3,0,1"));
        assert_eq!(blk(last, "2,0,1"), "minecraft:tripwire_hook[attached=false,facing=east,powered=false]");
    }
    #[test]
    fn dt_float_tags_print_as_java_floats() { assert_eq!(nj(&N::Float(0.98)).f(), 0.98); }
}
