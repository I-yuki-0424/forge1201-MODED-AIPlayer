//! Unit U16's tests: the levels, the travel, the portals (dims.rs, portal.rs).
use super::dims::{self, END, NETHER, OVERWORLD};
use super::portal;
use super::tests::{cmd, put, q, world};
use super::Server;
use crate::json::J;

fn out<'a>(a: &'a J, who: &str, name: &str) -> Vec<&'a J> { a.get("out").arr().iter().filter(|p| p.at(0).s() == who && p.at(1).s() == name).map(|p| p.at(2)).collect() }
fn names(a: &J, who: &str) -> Vec<String> { a.get("out").arr().iter().filter(|p| p.at(0).s() == who).map(|p| p.at(1).s().to_string()).collect() }
fn blk(s: &Server, d: u8, c: [i32; 3]) -> String { s.level(d).map(|l| l.name_at(c)).unwrap_or_default() }
fn tick(s: &mut Server) -> J { q(s, r#"{"op":"tick"}"#) }
/// The player confirms the server's last teleport (wherever it is).
fn confirm(s: &mut Server, name: &str) {
    let id = s.dims.parked.iter().map(|l| l.as_ref()).chain(std::iter::once(&*s)).flat_map(|l| l.players.iter()).find(|p| p.name == name).map(|p| p.next_tp - 1).unwrap_or(0);
    q(s, &format!(r#"{{"op":"confirm","p":"{}","tp":{}}}"#, name, id));
}
fn mv(s: &mut Server, name: &str, p: [f64; 3]) -> J { q(s, &format!(r#"{{"op":"move","p":"{}","x":{},"y":{},"z":{},"yaw":0,"pitch":0,"ground":true}}"#, name, p[0], p[1], p[2])) }
fn level_of(s: &Server, name: &str) -> Option<u8> {
    if s.pidx(name).is_some() { return Some(s.dims.dim); }
    s.dims.parked.iter().find(|l| l.pidx(name).is_some()).map(|l| l.dims.dim)
}

/// DimensionType values and the scales the portals use.
#[test]
fn u16fam_dimension_types_and_scales() {
    assert_eq!(dims::teleportation_scale(OVERWORLD, NETHER), 0.125);
    assert_eq!(dims::teleportation_scale(NETHER, OVERWORLD), 8.0);
    assert_eq!(dims::teleportation_scale(OVERWORLD, END), 1.0);
    assert_eq!((dims::portal_top(OVERWORLD), dims::portal_top(NETHER), dims::portal_top(END)), (319, 127, 255));
    let n = dims::dim_type(NETHER);
    assert!(n.ultrawarm && n.ceiling && !n.sky && n.fixed_time == Some(18000));
    assert_eq!(dims::dim_type(END).fixed_time, Some(6000));
    assert_eq!(dims::parse("minecraft:the_end"), Some(END));
    assert_eq!(dims::parse("the_nether"), Some(NETHER));
    assert_eq!(dims::parse("minecraft:moon"), None);
}

/// A world with one level parks nothing: no `dims` in the answers, the respawn packet as before, `execute in` the overworld makes nothing.
#[test]
fn u16fam_one_level_world_is_unchanged() {
    let mut s = world();
    assert!(s.dims.parked.is_empty());
    let a = tick(&mut s);
    assert!(a.get("dims").is_null());
    assert_eq!(cmd(&mut s, "execute in minecraft:overworld run setblock 1 64 1 minecraft:dirt"), "Changed the block at 1, 64, 1");
    assert!(s.dims.parked.is_empty());
    assert_eq!(cmd(&mut s, "execute if dimension minecraft:overworld"), "Test passed");
    s.die(0);
    let a = q(&mut s, r#"{"op":"respawn","p":"A"}"#);
    let r = out(&a, "A", "respawn");
    assert_eq!(r.len(), 1);
    assert!(r[0].get("dimension").is_null() && r[0].get("copyMetadata").is_null(), "{:?}", r[0]);
}

/// `execute in` makes the level, its blocks are its own, and each level's changes come back under its dimension.
#[test]
fn u16fam_execute_in_makes_a_level_with_its_own_blocks() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    assert_eq!(cmd(&mut s, "execute in minecraft:the_nether run setblock 0 70 0 minecraft:netherrack"), "Changed the block at 0, 70, 0");
    assert!(s.has_level(NETHER));
    assert_eq!(s.dims.dim, OVERWORLD);
    assert_eq!(blk(&s, NETHER, [0, 70, 0]), "netherrack");
    assert_eq!(s.name_at([0, 70, 0]), "air");
    let a = tick(&mut s);
    let d = a.get("dims").arr();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].at(0).i(), NETHER as i64);
    assert!(d[0].at(1).arr().iter().any(|c| c.at(0).i() == 0 && c.at(1).i() == 70 && c.at(2).i() == 0), "{:?}", d[0]);
    assert!(a.get("changes").arr().iter().all(|c| !(c.at(0).i() == 0 && c.at(1).i() == 70 && c.at(2).i() == 0)));
    assert_eq!(cmd(&mut s, "execute in minecraft:the_nether if dimension minecraft:the_nether"), "Test passed");
    assert_eq!(cmd(&mut s, "execute in minecraft:the_nether if block 0 70 0 minecraft:netherrack"), "Test passed");
    assert_eq!(cmd(&mut s, "execute if block 0 70 0 minecraft:netherrack"), "Test failed");
}

/// The nether and the end levels: ultraWarm water and lava rules, no sky light, the End's dragon fight; the game time is shared and only the
/// overworld moves the day.
#[test]
fn u16fam_level_rules_and_shared_clock() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    assert!(s.ensure_level(NETHER) && s.ensure_level(END));
    assert_eq!(s.level_dims(), vec![OVERWORLD, NETHER, END]);
    let n = s.level(NETHER).unwrap();
    assert!(n.s.fl.nether && n.s.rt.light.no_sky);
    let e = s.level(END).unwrap();
    assert!(!e.s.fl.nether && e.s.rt.light.no_sky && e.ents.boss.dragon.fight.is_some());
    assert!(s.ents.boss.dragon.fight.is_none(), "the overworld has no fight");
    assert_eq!(s.with_level(NETHER, |l| crate::ticking::sky_light(&mut l.s, [0, 100, 0])), Some(0));
    let (t0, d0) = (s.s.tick, s.day);
    for _ in 0..5 { tick(&mut s); }
    assert_eq!((s.s.tick, s.day), (t0 + 5, d0 + 5));
    assert_eq!(s.level(NETHER).unwrap().s.tick, t0 + 5);
    assert_eq!(s.level(END).unwrap().s.tick, t0 + 5);
    assert_eq!(s.day, d0 + 5, "the other levels do not move the day");
}

/// /tp across dimensions (execute in): ServerPlayer.changeDimension's packets in order, the player in the new level, its requests routed
/// there, its packets apart from the other level's players; back again.
#[test]
fn u16fam_tp_across_dimensions() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    q(&mut s, r#"{"op":"join","p":"B"}"#);
    confirm(&mut s, "B");
    let o = cmd(&mut s, "execute in minecraft:the_nether run tp A 0.5 80 0.5");
    assert!(o.starts_with("Teleported A"), "{}", o);
    assert_eq!(level_of(&s, "A"), Some(NETHER));
    assert_eq!(level_of(&s, "B"), Some(OVERWORLD));
    let a = s.handle(&crate::json::J::o(vec![("op", J::st("tick"))]));
    let _ = a;
    // the packets the command sent (in the answer of the next request: the command's own `out` is the answer of `cmd`)
    let mut s2 = world();
    s2.dims.center = (0, 0, 1);
    let a = q(&mut s2, r#"{"op":"cmd","line":"execute in minecraft:the_nether run tp A 0.5 80 0.5"}"#);
    let n = names(&a, "A");
    let i = n.iter().position(|x| x == "respawn").unwrap();
    assert_eq!(&n[i..i + 4], ["respawn", "difficulty", "position", "abilities"], "{:?}", n);
    assert!(n.contains(&"held_item_slot".to_string()) && n.contains(&"window_items".to_string()));
    let r = out(&a, "A", "respawn")[0];
    assert_eq!((r.get("dimension").s(), r.get("copyMetadata").i(), r.get("dimensionType").i()), ("minecraft:the_nether", 3, 3));
    // a request of A runs in the nether
    confirm(&mut s, "A");
    let a = q(&mut s, r#"{"op":"held","p":"A","slot":3}"#);
    assert!(a.get("error").is_null());
    assert_eq!(s.level(NETHER).unwrap().players[0].held, 3);
    // B's packets stay in the overworld: A sees nothing of B's moves
    for k in 0..3 { mv(&mut s, "B", [0.5 + k as f64 * 0.2, 64.0, 0.5]); let a = tick(&mut s); assert!(names(&a, "A").iter().all(|x| x != "rel_entity_move" && x != "entity_teleport")); }
    assert_eq!(cmd(&mut s, "execute in minecraft:overworld run tp A 2.5 64 2.5"), "Teleported A to 2.500000, 64.000000, 2.500000");
    assert_eq!(level_of(&s, "A"), Some(OVERWORLD));
    assert_eq!(cmd(&mut s, "data get entity B Dimension"), "B has the following entity data: \"minecraft:overworld\"");
}

/// A dead player in the nether respawns in the overworld (PlayerList.respawn: the respawn dimension).
#[test]
fn u16fam_respawn_from_the_nether() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    cmd(&mut s, "execute in minecraft:the_nether run tp A 0.5 80 0.5");
    confirm(&mut s, "A");
    s.with_level(NETHER, |l| l.die(0));
    let a = q(&mut s, r#"{"op":"respawn","p":"A"}"#);
    assert_eq!(level_of(&s, "A"), Some(OVERWORLD));
    let r = out(&a, "A", "respawn");
    assert_eq!((r[0].get("dimension").s(), r[0].get("copyMetadata").i()), ("minecraft:overworld", 0));
}

/// BlockUtil.getMaxRectangleLocation and getLargestRectangleAround, BlockPos.spiralAround's order.
#[test]
fn u16fam_rectangles_and_spiral() {
    assert_eq!(portal::max_rectangle_location(&[1, 3, 3, 1]), ((1, 2), 3));
    assert_eq!(portal::max_rectangle_location(&[2, 2, 2]), ((0, 2), 2));
    // a 2 x 3 rectangle at x 4..5, y 10..12
    let inside = |c: [i32; 3]| (4..=5).contains(&c[0]) && (10..=12).contains(&c[1]) && c[2] == 0;
    assert_eq!(portal::largest_rectangle([5, 11, 0], 0, 21, 21, &inside), ([4, 10, 0], 2, 3));
    let sp = portal::spiral_around([0, 0, 0], 1, [1, 0, 0], [0, 0, 1]);
    assert_eq!(&sp[..5], &[(0, 0), (1, 0), (1, 1), (0, 1), (-1, 1)]);
    assert_eq!(sp.len(), 9);
    let rel = portal::relative_position(([11, 65, 3], 2, 3), 0, [11.5, 65.0, 3.5], 0.6f32 as f64, 1.8f32 as f64);
    assert!((rel[0] - 0.2 / 1.4).abs() < 1e-6 && rel[1] == 0.0 && rel[2] == 0.0, "{:?}", rel);
}

/// PortalForcer.createPortal on flat ground: the frame on the ground, the portal blocks axis x.
#[test]
fn u16fam_create_portal_on_the_ground() {
    let mut s = world();
    let r = s.create_portal([4, 64, 4], 0);
    assert_eq!(r, Some(([4, 64, 4], 2, 3)));
    assert_eq!(cmd(&mut s, "execute if block 4 64 4 minecraft:nether_portal[axis=x]"), "Test passed");
    assert_eq!(cmd(&mut s, "execute if block 5 66 4 minecraft:nether_portal[axis=x]"), "Test passed");
    for c in [[3, 64, 4], [6, 66, 4], [4, 63, 4], [5, 67, 4]] { assert_eq!(s.name_at(c), "obsidian", "{:?}", c); }
    // in the void the platform: 70 .. top - 9
    s.dims.center = (0, 0, 1);
    assert!(s.ensure_level(NETHER));
    let r = s.with_level(NETHER, |l| l.create_portal([1, 65, 0], 0)).flatten();
    assert_eq!(r, Some(([0, 70, 0], 2, 3)));
    assert_eq!(blk(&s, NETHER, [0, 69, 1]), "obsidian");
    assert_eq!(blk(&s, NETHER, [1, 72, 0]), "nether_portal");
}

/// Lighting a frame, standing in it: 80 ticks for a survival player (playersNetherPortalDefaultDelay), then the nether with a new portal at
/// the scaled position and the same place in it; back through it to the portal left.
#[test]
fn u16fam_nether_portal_round_trip() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    cmd(&mut s, "fill 10 64 3 13 68 3 minecraft:obsidian");
    cmd(&mut s, "fill 11 65 3 12 67 3 minecraft:air");
    cmd(&mut s, "give A minecraft:flint_and_steel");
    put(&mut s, 0, 11.5, 64.0, 1.5);
    mv(&mut s, "A", [11.5, 64.0, 1.5]);
    q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":11,"y":64,"z":3,"face":1,"cx":0.5,"cy":1,"cz":0.5}"#);
    assert_eq!(s.name_at([12, 67, 3]), "nether_portal");
    put(&mut s, 0, 11.5, 65.0, 3.5);
    for k in 0..80 { mv(&mut s, "A", [11.5, 65.0, 3.5]); tick(&mut s); if level_of(&s, "A") != Some(OVERWORLD) { panic!("travelled at {} {:?} {:?}", k, s.dims.portal, s.rules.get("playersNetherPortalDefaultDelay")); } }
    assert_eq!(level_of(&s, "A"), Some(OVERWORLD));
    mv(&mut s, "A", [11.5, 65.0, 3.5]);
    let a = tick(&mut s);
    assert_eq!(level_of(&s, "A"), Some(NETHER));
    assert!(out(&a, "A", "world_event").iter().any(|e| e.get("effectId").i() == 1032), "the portal sound");
    let p = s.level(NETHER).unwrap().players[0].pos;
    assert!((p[0] - 0.5).abs() < 1e-6 && p[1] == 70.0 && (p[2] - 0.5).abs() < 1e-6, "{:?}", p);
    assert_eq!(blk(&s, NETHER, [0, 70, 0]), "nether_portal");
    // the portal's blocks reach the nether players as the nether's changes
    assert!(a.get("dims").arr().iter().any(|d| d.at(0).i() == NETHER as i64 && !d.at(1).arr().is_empty()));
    // standing in the exit keeps the cooldown; out of it for a while, then in again: back to the first portal
    confirm(&mut s, "A");
    for _ in 0..40 { mv(&mut s, "A", [0.5, 70.0, 0.5]); tick(&mut s); }
    assert_eq!(level_of(&s, "A"), Some(NETHER));
    for _ in 0..30 { mv(&mut s, "A", [0.5, 70.0, 1.5]); tick(&mut s); }
    for _ in 0..81 { mv(&mut s, "A", [0.5, 70.0, 0.5]); tick(&mut s); }
    assert_eq!(level_of(&s, "A"), Some(OVERWORLD));
    let p = s.players[0].pos;
    assert!((p[0] - 11.5).abs() < 1e-6 && p[1] == 65.0 && (p[2] - 3.5).abs() < 1e-6, "{:?}", p);
}

/// Eyes of ender in a ring of twelve frames facing in fill its inside with end portal; the end portal takes the player onto the End's
/// obsidian platform; the End's end portal shows the credits, and the respawn after them lands in the overworld with everything kept.
#[test]
fn u16fam_end_portal_platform_and_credits() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    for x in -1..=1 { cmd(&mut s, &format!("setblock {} 64 -2 minecraft:end_portal_frame[facing=south,eye=true]", x)); cmd(&mut s, &format!("setblock {} 64 2 minecraft:end_portal_frame[facing=north,eye=true]", x)); }
    for z in -1..=1 { cmd(&mut s, &format!("setblock -2 64 {} minecraft:end_portal_frame[facing=east,eye=true]", z)); cmd(&mut s, &format!("setblock 2 64 {} minecraft:end_portal_frame[facing=west,eye=true]", z)); }
    cmd(&mut s, "setblock 0 64 -2 minecraft:end_portal_frame[facing=south,eye=false]");
    cmd(&mut s, "give A minecraft:ender_eye 2");
    put(&mut s, 0, 0.5, 64.0, -3.5);
    mv(&mut s, "A", [0.5, 64.0, -3.5]);
    q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":0,"y":64,"z":-2,"face":1,"cx":0.5,"cy":1,"cz":0.5}"#);
    assert_eq!(s.prop([0, 64, -2], "eye"), "true");
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1));
    for x in -1..=1 { for z in -1..=1 { assert_eq!(s.name_at([x, 64, z]), "end_portal", "{} {}", x, z); } }
    put(&mut s, 0, 0.5, 64.4, 0.5);
    mv(&mut s, "A", [0.5, 64.4, 0.5]);
    let a = tick(&mut s);
    assert_eq!(level_of(&s, "A"), Some(END));
    let r = out(&a, "A", "respawn");
    assert_eq!(r[0].get("dimension").s(), "minecraft:the_end");
    let e = s.level(END).unwrap();
    assert_eq!(e.players[0].pos, [100.5, 49.0, 0.5]);
    assert_eq!(e.players[0].yaw, 90.0);
    for (x, z) in [(98, -2), (102, 2), (100, 0)] { assert_eq!(blk(&s, END, [x, 48, z]), "obsidian"); assert_eq!(blk(&s, END, [x, 49, z]), "air"); }
    // the End's own end portal: the credits, then the respawn in the overworld keeping the eye left
    confirm(&mut s, "A");
    cmd(&mut s, "execute in minecraft:the_end run setblock 100 49 1 minecraft:end_portal");
    let a = mv(&mut s, "A", [100.5, 49.4, 1.5]);
    assert!(out(&a, "A", "game_state_change").iter().any(|g| g.get("reason").s() == "win_game"), "{:?}", names(&a, "A"));
    let a = q(&mut s, r#"{"op":"respawn","p":"A"}"#);
    assert_eq!(level_of(&s, "A"), Some(OVERWORLD));
    let r = out(&a, "A", "respawn");
    assert_eq!((r[0].get("dimension").s(), r[0].get("copyMetadata").i()), ("minecraft:overworld", 1));
    assert_eq!(s.players[s.pidx("A").unwrap()].inv[36].as_ref().map(|i| i.n), Some(1));
}

/// An end gateway without an exit in the End: 1024 out along its direction past the empty chunks an island of end stone, a gateway 10
/// above its top leading back, and the player on the island; the gateway cools down 40 ticks; EndIslandFeature's draws for the position.
#[test]
fn u16fam_end_gateway_makes_its_exit() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    assert_eq!(portal::as_long([1, 2, 3]), (1i64 << 38) | (3i64 << 12) | 2);
    assert_eq!(portal::as_long([-1, 0, 0]), 0x3FF_FFFFi64 << 38);
    cmd(&mut s, "execute in minecraft:the_end run setblock 96 75 0 minecraft:end_gateway");
    cmd(&mut s, "execute in minecraft:the_end run tp A 96.5 74.5 0.5");
    confirm(&mut s, "A");
    mv(&mut s, "A", [96.5, 74.6, 0.5]);
    assert_eq!(s.dims.gateways.get(&(END, [96, 75, 0])).map(|g| g.cooldown), Some(40));
    tick(&mut s);
    let e = s.level(END).unwrap();
    let p = e.players[0].pos;
    assert!(p[0] > 1260.0 && p[0] < 1300.0 && p[2].abs() < 20.0 && p[1] > 70.0 && p[1] < 80.0, "{:?}", p);
    let g = s.dims.gateways.get(&(END, [96, 75, 0])).cloned().unwrap_or_default();
    let x = g.exit.expect("an exit");
    // the exit gateway's cells lie outside the loaded window (Level.setBlock refuses them there); the island's are written
    assert_eq!(x[1], 85, "{:?}", x);
    assert_eq!(s.dims.gateways.get(&(END, x)).and_then(|g| g.exit), Some([96, 75, 0]));
    assert_eq!(blk(&s, END, [1280, 75, 0]), "end_stone");
}

/// NetherPortalBlock.updateShape: breaking a frame block takes the whole portal out; a complete portal stays when a block beside it changes.
#[test]
fn u16fam_portal_breaks_with_its_frame() {
    let mut s = world();
    cmd(&mut s, "fill 10 64 3 13 68 3 minecraft:obsidian");
    cmd(&mut s, "fill 11 65 3 12 67 3 minecraft:nether_portal[axis=x]");
    assert_eq!(portal::portal_shape_at(&s.s, [11, 65, 3], 0), (true, 6, 2, 3));
    cmd(&mut s, "setblock 11 66 4 minecraft:stone");
    assert_eq!(s.name_at([11, 66, 3]), "nether_portal");
    cmd(&mut s, "setblock 13 66 3 minecraft:air");
    for c in [[11, 65, 3], [12, 67, 3], [11, 67, 3]] { assert_eq!(s.name_at(c), "air", "{:?}", c); }
}

/// A mob in a nether portal goes at once (transition time 0 for anything but a player): gone from the overworld, a new entity in the
/// nether at the portal made there, with the 300-tick cooldown.
#[test]
fn u16fam_mob_goes_through_a_portal() {
    let mut s = world();
    s.dims.center = (0, 0, 1);
    cmd(&mut s, "fill 10 64 3 13 68 3 minecraft:obsidian");
    cmd(&mut s, "fill 11 65 3 12 67 3 minecraft:nether_portal[axis=x]");
    let m = s.new_mob(super::mob::Kind::Pig, [11.5, 65.0, 3.5], 0.0);
    let id = s.add_mob(m);
    for _ in 0..3 { tick(&mut s); }
    assert!(s.ents.get(id).map_or(true, |m| m.removed || !m.alive()), "the pig left the overworld");
    let n = s.level(NETHER).expect("the nether");
    let pig = n.ents.live().find(|m| m.kind == super::mob::Kind::Pig).map(|m| (m.id, m.pos));
    let (nid, pos) = pig.expect("a pig in the nether");
    assert_ne!(nid, id);
    assert!(pos[0] > -1.0 && pos[0] < 3.0 && pos[2] > -1.0 && pos[2] < 2.0, "{:?}", pos);
    assert!(s.dims.portal.get(&nid).map_or(false, |p| p.cooldown > 250));
}
