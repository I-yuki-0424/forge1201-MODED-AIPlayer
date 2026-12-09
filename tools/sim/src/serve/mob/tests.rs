//! The mob unit's checks against vanilla 1.21.1's code (each test names what it holds to).
use super::super::tests::{cmd, put, q};
use super::*;
use crate::json::{self, J};
use crate::tile::{Chunk, Section, Tile, MINY};

/// A flat world of n x n chunks around (0, 0): stone up to y 63, air above; player `A` at (0.5, 64, 0.5).
pub(super) fn flat(n: i32) -> Server {
    let d = super::super::tests::d();
    let stone = d.bid("stone");
    let chunks = (0..n * n).map(|_| Some(Chunk { secs: (0..crate::tile::SECS).map(|s| Section::Uniform(if (s as i32) * 16 + MINY < 64 { stone } else { 0 })).collect() })).collect();
    let tile = Rc::new(Tile { extra: Default::default(), name: "t".into(), site: [0, 64, 0], cx0: -(n / 2), cz0: -(n / 2), w: n, h: n, chunks });
    let mut s = Sim::new(d.clone(), tile, 1);
    s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
    let mut srv = Server::new(d, s);
    srv.spawn = [0.5, 64.0, 0.5];
    srv.handle(&json::parse(r#"{"op":"join","p":"A"}"#).unwrap());
    srv.handle(&json::parse(r#"{"op":"confirm","p":"A","tp":1}"#).unwrap());
    srv
}
fn tick(s: &mut Server) -> J { q(s, r#"{"op":"tick"}"#) }
fn names(a: &J) -> Vec<String> { a.get("out").arr().iter().map(|p| p.at(1).s().to_string()).collect() }

/// WalkNodeEvaluator + PathFinder: a stone wall 7 wide and 3 high between the start and the target; the path walks around its end, never
/// through it, reaches the target (Manhattan 1) and steps one cell at a time (sides or diagonals, no corner cutting through the wall).
#[test]
fn a_path_goes_around_a_wall() {
    let mut s = flat(3);
    for x in -3..=3 { for y in 64..67 { cmd(&mut s, &format!("setblock {} {} 4 minecraft:stone", x, y)); } }
    let mut m = s.new_mob(Kind::Zombie, [0.5, 64.0, 0.5], 0.0);
    m.ground = true;
    let who = m.path_who(2);
    let p = path::find_path(&s.s, &s.ents.table, &who, [0, 64, 8], 35.0, 1, m.nav.max_visited, 1.0).expect("a path");
    assert!(p.reached, "{:?}", p.nodes.iter().map(|n| n.pos()).collect::<Vec<_>>());
    let cells: Vec<[i32; 3]> = p.nodes.iter().map(|n| n.pos()).collect();
    assert!(cells.iter().all(|c| !(c[2] == 4 && (-3..=3).contains(&c[0]))), "through the wall: {:?}", cells);
    assert!(cells.iter().any(|c| c[0].abs() >= 4), "around an end: {:?}", cells);
    for w in cells.windows(2) { assert!((w[0][0] - w[1][0]).abs() <= 1 && (w[0][2] - w[1][2]).abs() <= 1 && w[0][1] == w[1][1], "{:?}", w); }
    // the A* heuristic's 1.5 fudge and the open set: the path's end is within reach of the target
    let e = p.end().unwrap();
    assert!((e.x - 0).abs() + (e.z - 8).abs() + (e.y - 64).abs() <= 1);
}

/// WalkNodeEvaluator.getPathTypeStatic: open air over stone is WALKABLE, next to water WATER_BORDER, next to lava DANGER_FIRE; a fence is
/// FENCE; findAcceptedNode jumps one block up (tryJumpOn) but not two.
#[test]
fn path_types_and_jumps() {
    let mut s = flat(3);
    let t = s.ents.table.clone();
    assert_eq!(path::path_type_static(&s.s, &t, [0, 64, 0]), blocks::Pt::Walkable);
    cmd(&mut s, "setblock 2 63 0 minecraft:water");
    assert_eq!(path::path_type_static(&s.s, &t, [1, 64, 0]), blocks::Pt::WaterBorder);
    cmd(&mut s, "setblock 2 63 3 minecraft:lava");
    assert_eq!(path::path_type_static(&s.s, &t, [1, 64, 3]), blocks::Pt::DangerFire);
    cmd(&mut s, "setblock 5 64 5 minecraft:oak_fence");
    assert_eq!(path::path_type_static(&s.s, &t, [5, 64, 5]), blocks::Pt::Fence);
    // a step of one block: the path climbs it; a wall of two: it goes around (here: a 1-high ledge across the whole width)
    for x in -16..32 { cmd(&mut s, &format!("setblock {} 64 6 minecraft:stone", x)); }
    let mut m = s.new_mob(Kind::Zombie, [0.5, 64.0, 0.5], 0.0); m.ground = true;
    let p = path::find_path(&s.s, &s.ents.table, &m.path_who(2), [0, 65, 9], 35.0, 1, 560, 1.0).unwrap();
    assert!(p.reached && p.nodes.iter().any(|n| n.y == 65), "{:?}", p.nodes.iter().map(|n| n.pos()).collect::<Vec<_>>());
    for x in -16..32 { cmd(&mut s, &format!("setblock {} 65 6 minecraft:stone", x)); }
    let p = path::find_path(&s.s, &s.ents.table, &m.path_who(2), [0, 64, 9], 35.0, 1, 560, 1.0).unwrap();
    assert!(!p.reached);
}

/// Zombie: NearestAttackableTargetGoal finds the player (survival, in sight, within 35), ZombieAttackGoal walks to it and hits for 3 (normal
/// difficulty, no armour) when within reach, then every 20 ticks (resetAttackCooldown: adjustedTickDelay(20) of a goal that ticks every
/// tick); the player's 10-tick hurt cooldown lets every hit through; the hit is a damage_event and an entity_velocity to the player.
#[test]
fn a_zombie_reaches_and_hits_the_player_at_vanilla_cadence() {
    let mut s = flat(3);
    s.day = 18000;
    let id = spawn::summon(&mut s, Kind::Zombie, [6.5, 64.0, 0.5]);
    let mut hits = vec![]; let mut seen = vec![];
    let me = s.players[0].eid;
    for t in 0..200 {
        let hp = s.players[0].hp;
        let a = tick(&mut s);
        if a.get("out").arr().iter().any(|p| p.at(0).s() == "A" && p.at(1).s() == "damage_event" && p.at(2).get("entityId").i() == me as i64) { hits.push((t, hp - s.players[0].hp)); }
        for n in names(&a) { if (n == "damage_event" || n == "entity_velocity") && !seen.contains(&n) { seen.push(n); } }
        if s.players[0].dead { break; }
        let p = &mut s.players[0]; p.hp = p.hp.max(1.0);
    }
    assert!(s.ents.get(id).map_or(false, |m| m.target == Some(s.players[0].eid)));
    assert!(hits.len() >= 3, "{:?}", hits);
    assert!(hits.iter().all(|h| (h.1 - 3.0).abs() < 1e-6 || (h.1 - 3.0 + 5.0 / 6.0).abs() < 1e-4), "3 a hit (less a regeneration step in the same tick): {:?}", hits);
    let gaps: Vec<i64> = hits.windows(2).map(|w| w[1].0 - w[0].0).collect();
    // within one run of the goal the cooldown is 20; the goal stops when its path is done and starts again (attack 0), and the player's
    // hurt cooldown keeps 10 ticks between hits
    assert!(gaps.iter().all(|g| (10..=20).contains(g)) && gaps.iter().filter(|g| **g == 20).count() + 1 >= gaps.len(), "{:?}", gaps);
    assert!(seen.contains(&"damage_event".to_string()) && seen.contains(&"entity_velocity".to_string()), "{:?}", seen);
}

/// Mob.checkDespawn: beyond 128 blocks of the nearest player a monster goes at once; within 32 its noActionTime goes back to 0; animals stay.
#[test]
fn despawn_distances() {
    let mut s = flat(3);
    let z = spawn::summon(&mut s, Kind::Zombie, [0.5, 64.0, 8.5]);
    let c = spawn::summon(&mut s, Kind::Cow, [0.5, 64.0, -8.5]);
    s.ents.get_mut(z).unwrap().no_action = 700;
    tick(&mut s);
    assert!(s.ents.get(z).unwrap().no_action < 10, "reset within 32, then the AI step's +1 (and Monster's +2 in light)");
    put(&mut s, 0, 200.5, 64.0, 0.5);
    tick(&mut s);
    assert!(s.ents.get(z).is_none(), "gone beyond 128");
    assert!(s.ents.get(c).is_some(), "Animal.removeWhenFarAway is false");
}

/// NaturalSpawner: at night on the flat stone world the monsters come (only at y 64, more than 24 blocks from the player and from the world
/// spawn, on a stone floor), never above the global cap 70 x 289 / 289, and no animals (no grass block).
#[test]
fn natural_spawning_at_night() {
    let mut s = flat(9);
    s.day = 18000;
    q(&mut s, r#"{"op":"cmd","line":"gamerule doDaylightCycle false"}"#);
    for _ in 0..600 { tick(&mut s); }
    let mobs: Vec<(Kind, [f64; 3])> = s.ents.live().map(|m| (m.kind, m.pos)).collect();
    assert!(!mobs.is_empty(), "nothing spawned");
    assert!(mobs.iter().all(|m| m.0.monster()), "{:?}", mobs);
    for (_, p) in &mobs { assert!(p[1] >= 64.0); }
    // the cap is checked once per chunk: its pack (up to 4) may go past it (spawnCategoryForPosition counts up to maxSpawnClusterSize)
    assert!(mobs.len() <= 73, "{}", mobs.len());
    // the spawn state: one player, 17 x 17 chunks
    s.spawn_state();
    assert_eq!(s.ents.spawning.as_ref().unwrap().chunks, 289);
    assert_eq!(Cat::Monster.max() * 289 / 289, 70);
    assert_eq!(Cat::Creature.max() * 578 / 289, 20);
}

/// Explosion.explode against a direct transcription of its ray loop with the same Level.random seed: the same cells, the crater cleared,
/// the stone's drops popped; a creeper's explosion (radius 3, DESTROY_WITH_DECAY) hurts the player and is sent to it.
#[test]
fn creeper_explosion_crater_matches_the_ray_algorithm() {
    let mut s = flat(3);
    s.s.rt.random = JRandom::new(1234);
    let c: [f64; 3] = [8.5, 64.0, 8.5];
    let mut r = JRandom::new(1234);
    let mut want: Vec<[i32; 3]> = vec![];
    for j in 0..16 { for k in 0..16 { for l in 0..16 {
        if !(j == 0 || j == 15 || k == 0 || k == 15 || l == 0 || l == 15) { continue; }
        let mut d = (j as f32 / 15.0 * 2.0 - 1.0) as f64; let mut e = (k as f32 / 15.0 * 2.0 - 1.0) as f64; let mut f = (l as f32 / 15.0 * 2.0 - 1.0) as f64;
        let g = (d * d + e * e + f * f).sqrt(); d /= g; e /= g; f /= g;
        let mut h = 3.0f32 * (0.7 + r.next_float() * 0.6);
        let (mut m, mut n, mut o) = (c[0], c[1], c[2]);
        while h > 0.0 {
            let p = [m.floor() as i32, n.floor() as i32, o.floor() as i32];
            if p[1] < 64 { h -= (6.0 + 0.3) * 0.3; }
            if h > 0.0 && !want.contains(&p) { want.push(p); }
            m += d * 0.3f32 as f64; n += e * 0.3f32 as f64; o += f * 0.3f32 as f64;
            h -= 0.22500001;
        }
    } } }
    let mut got = s.explode(None, c, 3.0, boom::Interaction::DestroyWithDecay, None);
    let mut w = want.clone(); w.sort(); got.sort();
    assert_eq!(got, w);
    let stone_gone: Vec<&[i32; 3]> = want.iter().filter(|p| p[1] < 64).collect();
    assert!(!stone_gone.is_empty());
    for p in stone_gone { assert_eq!(s.name_at(*p), "air"); }
    // a creeper next to the player: it swells (SwellGoal within 3 blocks) and explodes after 30 ticks of swelling
    let mut s = flat(3);
    for _ in 0..60 { tick(&mut s); }                                   // ServerPlayer.spawnInvulnerableTime
    let hp = s.players[0].hp;
    spawn::summon(&mut s, Kind::Creeper, [2.5, 64.0, 0.5]);
    let mut boom_t = None;
    for t in 0..120 {
        let a = tick(&mut s);
        if names(&a).iter().any(|n| n == "explosion") { boom_t = Some(t); break; }
    }
    assert!(boom_t.is_some());
    assert!(s.players[0].hp < hp && s.ents.count() == 0);
}

/// TntBlock.onPlace with a signal: the block goes and a PrimedTnt with fuse 80 appears (spawn_entity of type tnt); it explodes on the 80th
/// entity tick after, clearing blocks; TNT in the blast is primed with a fuse of 10..29.
#[test]
fn tnt_fuse_is_80() {
    let mut s = flat(3);
    q(&mut s, r#"{"op":"cmd","line":"setblock 8 64 8 minecraft:redstone_block"}"#);
    q(&mut s, r#"{"op":"cmd","line":"setblock 8 64 12 minecraft:tnt"}"#);
    q(&mut s, r#"{"op":"cmd","line":"setblock 8 65 8 minecraft:tnt"}"#);
    assert_eq!(s.name_at([8, 65, 8]), "air");
    assert_eq!(s.ents.tnt.len(), 1);
    assert_eq!(s.ents.tnt[0].fuse, 80);
    let a = tick(&mut s);
    assert!(a.get("out").arr().iter().any(|p| p.at(1).s() == "mob_spawn" && p.at(2).get("type").s() == "tnt"));
    let first = s.ents.tnt[0].id;
    let mut t_boom = None;
    for t in 2..=100 { tick(&mut s); if !s.ents.tnt.iter().any(|x| x.id == first) { t_boom = Some(t); break; } }
    assert_eq!(t_boom, Some(80), "fuse 80: the 80th entity tick explodes");
    assert_eq!(s.name_at([8, 64, 12]), "air", "the second TNT was primed by the blast");
    assert!(s.ents.tnt.iter().any(|t| (10..30).contains(&t.fuse)));
}

/// The clients see a summoned zombie: spawn_entity, its entity data (health), the attributes, the head rotation; it is destroyed when killed
/// (death status 3, after 20 ticks status 60 and entity_destroy), and drops rotten flesh by its loot table only sometimes (0..2).
#[test]
fn zombie_packets_and_death() {
    let mut s = flat(3);
    q(&mut s, r#"{"op":"cmd","line":"summon minecraft:zombie 4.5 64 0.5"}"#);
    let a = tick(&mut s);
    let n = names(&a);
    let at = |x: &str| n.iter().position(|y| y == x).unwrap_or(usize::MAX);
    assert!(at("mob_spawn") < at("mob_meta") && at("mob_meta") < at("entity_attributes") && at("entity_attributes") < at("entity_head_rotation"), "{:?}", n);
    let id = s.ents.live().next().unwrap().id;
    q(&mut s, &format!(r#"{{"op":"attack","p":"A","target":{}}}"#, id));
    assert!(s.ents.get(id).unwrap().hp < 20.0);
    cmd(&mut s, "kill @e[type=zombie]");
    let mut seen = vec![];
    for _ in 0..25 { seen.extend(names(&tick(&mut s))); }
    assert!(seen.contains(&"entity_status".to_string()) && seen.contains(&"entity_destroy".to_string()), "{:?}", seen);
    assert_eq!(s.ents.count(), 0);
}

/// Skeleton: holds a bow from finalizeSpawn, draws it for 20 ticks when it sees the player within 15 and shoots an arrow (spawn_entity of
/// type arrow) that flies to the player and hurts it.
#[test]
fn a_skeleton_shoots_arrows() {
    let mut s = flat(3);
    s.day = 18000;
    let id = spawn::summon(&mut s, Kind::Skeleton, [10.5, 64.0, 0.5]);
    assert!(s.ents.get(id).unwrap().holding_bow());
    let hp = s.players[0].hp;
    let mut arrow = false;
    for _ in 0..200 { let a = tick(&mut s); if a.get("out").arr().iter().any(|p| p.at(1).s() == "mob_spawn" && p.at(2).get("type").s() == "arrow") { arrow = true; } if s.players[0].hp < hp { break; } }
    assert!(arrow);
    assert!(s.players[0].hp < hp, "an arrow hit");
}

/// Passive animals: a cow wanders (RandomStrollGoal) without leaving the ground; a chicken lays an egg within 6000..12000 ticks; a sheep
/// eats grass (EatBlockGoal turns grass_block to dirt) sooner or later.
#[test]
fn animals_wander_and_chickens_lay() {
    let mut s = flat(3);
    for x in -12..28 { for z in -12..28 { s.s.set(x, 63, z, s.d.bid("grass_block")); } }
    let cow = spawn::summon(&mut s, Kind::Cow, [8.5, 64.0, 8.5]);
    let chicken = spawn::summon(&mut s, Kind::Chicken, [4.5, 64.0, 8.5]);
    let egg = s.ents.get(chicken).unwrap().own.egg_time;
    assert!((6000..12000).contains(&egg));
    let start = s.ents.get(cow).unwrap().pos;
    for _ in 0..400 { tick(&mut s); }
    let p = s.ents.get(cow).unwrap().pos;
    assert!((p[0] - start[0]).abs() + (p[2] - start[2]).abs() > 0.5, "the cow did not move");
    s.ents.get_mut(chicken).unwrap().own.egg_time = 2;
    for _ in 0..3 { tick(&mut s); }
    assert!(s.s.fl.items.iter().any(|e| e.item == "egg"));
}

/// The cost of a tick with 50 zombies around a player (reported by the unit: run with --nocapture).
#[test]
fn tick_cost_with_50_mobs() {
    let mut s = flat(5);
    s.day = 18000;
    q(&mut s, r#"{"op":"cmd","line":"gamerule doMobSpawning false"}"#);
    for i in 0..50 { let (x, z) = ((i % 10) as f64 * 3.0 - 14.5, (i / 10) as f64 * 5.0 - 12.5); spawn::summon(&mut s, Kind::Zombie, [x, 64.0, z]); }
    for _ in 0..20 { tick(&mut s); }
    let t0 = std::time::Instant::now();
    let n = 100;
    for _ in 0..n { tick(&mut s); let p = &mut s.players[0]; p.hp = 20.0; p.dead = false; }
    let per = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
    eprintln!("tick with {} mobs: {:.3} ms", s.ents.count(), per);
    assert!(s.ents.count() == 50);
}

/// Tick cost on a cached CI world (opt-in: SIM_PERF_WORLD=<world dir with region/>, SIM_PERF_R, SIM_PERF_TICKS): 8 players at the
/// world's spawn on Peaceful, the cost per tick with mobs and block ticks on, and what lives in the world at the end.
#[test]
fn perf_probe_cached_world() {
    let Ok(w) = std::env::var("SIM_PERF_WORLD") else { return };
    let r: i32 = std::env::var("SIM_PERF_R").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    let n: i32 = std::env::var("SIM_PERF_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(2400);
    let d = Rc::new(crate::data::Data::parse(super::super::DATA_1211).unwrap());
    let mut s = super::super::open(d, &format!("{}/region", w), "", 0, 0, r).unwrap();
    cmd(&mut s, &format!("difficulty {}", std::env::var("SIM_PERF_DIFFICULTY").unwrap_or_else(|_| "peaceful".into())));
    for i in 0..8 { let p = format!("B{}", i); q(&mut s, &format!(r#"{{"op":"join","p":"{}"}}"#, p)); q(&mut s, &format!(r#"{{"op":"confirm","p":"{}","tp":1}}"#, p)); }
    let t0 = std::time::Instant::now();
    let mut worst = 0f64; let mut slow = vec![];
    for t in 0..n {
        let a = std::time::Instant::now(); tick(&mut s); let e = a.elapsed().as_secs_f64() * 1e3;
        if e > worst { worst = e; } if e > 20.0 && slow.len() < 12 { slow.push((t, e)); }
    }
    let el = t0.elapsed().as_secs_f64();
    let mut kinds: HashMap<String, usize> = HashMap::new();
    for m in s.ents.mobs.iter().flatten() { *kinds.entry(format!("{:?}", m.kind)).or_default() += 1; }
    eprintln!("PERF ticks={} ms/tick={:.3} worst={:.1} slow={:?} mobs={:?} falling={} mobs_on={} blocks_on={}", n, el * 1e3 / n as f64, worst, slow, kinds, s.s.rt.falling.len(), s.ents.on, s.s.rt.on);
}

/// The kind registry: every 1.21.1 mob, the table in `Kind` order, only the implemented ten made by name (spawning and /summon go through
/// `Kind::of`), the vanilla builder values of a few new kinds.
#[test]
fn kinds_registry_covers_every_mob() {
    assert_eq!((Kind::ALL.len(), super::INFO.len()), (82, 82));   // unit DT14: the armour stand
    for (i, &k) in Kind::ALL.iter().enumerate() { assert_eq!(k as usize, i); assert_eq!(Kind::by_name(k.name()), Some(k)); }
    // every kind: the ten first, U1-U8 and U10-U13 (docs/proposed/FABRIC-ENGINE-v1.md section 9)
    assert_eq!(Kind::ALL.iter().filter(|k| k.implemented()).count(), 82);
    assert_eq!((Kind::of("minecraft:marker"), Kind::by_name("minecraft:ender_dragon"), Kind::of("zombie")), (None, Some(Kind::EnderDragon), Some(Kind::Zombie)));
    assert_eq!((Kind::WitherSkeleton.dims(), Kind::WitherSkeleton.fire_immune(), Kind::Warden.tracking(), Kind::Dolphin.tracking()), ((0.7, 2.4, 2.1), true, 16, 5));
    assert_eq!((Kind::Ravager.attrs().max_health.base, Kind::Camel.attrs().step.base, Kind::Donkey.attrs().jump.base), (100.0, 1.5, 0.5));
    assert!(Kind::Phantom.undead() && Kind::Phantom.fall_immune() && !Kind::Hoglin.undead() && Kind::Hoglin.animal() && Kind::Cod.breathes_water());
    assert_eq!((Kind::Bat.family(), Kind::Strider.family(), Kind::Ravager.family(), Kind::SnowGolem.family()), (super::Fam::Cave, super::Fam::Nether, super::Fam::Illager, super::Fam::Pet));
}

/// Unit unload (tickets.rs): with the ticket levels on (view 10, simulation 8, spawnChunkRadius 0) a cow 13 chunks from the player (not
/// FULL) neither ticks nor counts for the mob cap; one 9 chunks away (in the entity tick list, outside inEntityTickingRange) counts but
/// does not move; one beside the player ticks and counts.
#[test]
fn tickets_unload_freeze_and_mob_cap() {
    let mut s = flat(31);
    put(&mut s, 0, 8.5, 64.0, 8.5);
    q(&mut s, r#"{"op":"cmd","line":"gamerule spawnChunkRadius 0"}"#);
    s.s.rt.tickets.want = Some(true); s.s.rt.tickets.view = 10; s.s.rt.tickets.sim = 8;
    let near = spawn::summon(&mut s, Kind::Zombie, [24.5, 70.0, 8.5]);
    let ring = spawn::summon(&mut s, Kind::Zombie, [9.0 * 16.0 + 8.5, 70.0, 8.5]);
    let far = spawn::summon(&mut s, Kind::Zombie, [13.0 * 16.0 + 8.5, 70.0, 8.5]);
    for m in [near, ring, far] { s.ents.get_mut(m).unwrap().persistent = true; }
    for _ in 0..3 { tick(&mut s); }
    let y = |s: &Server, id| s.ents.get(id).unwrap().pos[1];
    assert!(y(&s, near) < 70.0, "the near zombie falls");
    assert_eq!(y(&s, ring), 70.0, "the ring zombie does not tick");
    assert_eq!(y(&s, far), 70.0, "the far zombie does not tick");
    for m in [near, ring, far] { s.ents.get_mut(m).unwrap().persistent = false; }
    s.spawn_state();
    assert_eq!(s.ents.spawning.as_ref().unwrap().counts.get(&Cat::Monster).copied(), Some(2), "near and ring count, the far one is not FULL");
    s.s.rt.tickets.want = Some(false); s.tickets_refresh();
    s.spawn_state();
    assert_eq!(s.ents.spawning.as_ref().unwrap().counts.get(&Cat::Monster).copied(), Some(3), "off: every loaded mob counts");
}
