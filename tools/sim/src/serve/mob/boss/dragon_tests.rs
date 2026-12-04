//! Unit U13's checks (FILTER u13fam): the ender dragon, the end crystals and the dragon fight.
use super::super::super::items::Item;
use super::super::super::tests::q;
use super::super::tests::flat;
use super::super::{Kind, Mob, Server, Src};
use super::dragon::{self, dg, dv, phase, ADJACENCY, BODY, DYING, HEAD, HOLDING_PATTERN, HOVERING, LANDING, SITTING_FLAMING, SITTING_SCANNING, TAKEOFF};
use super::fight::{self, Fight, Stage};
use super::ShotKind;

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn set(s: &mut Server, p: [i32; 3], n: &str) { let id = s.d.bid(n); s.s.set(p[0], p[1], p[2], id); }
fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
/// A dragon (not in the level) in `p`hase at `at`.
fn dragon_at(s: &mut Server, at: [f64; 3], p: u8) -> Mob { let mut m = s.new_mob(Kind::EnderDragon, at, 0.0); s.dragon_set_phase(&mut m, p); m }
fn player_src(s: &Server) -> Src { let e = s.players[0].eid; Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: Some(s.players[0].pos), direct_vel: None } }

/// EntityType.ENDER_DRAGON (16 x 8, fire immune, tracking 10), 200 health, the constructor's HOVERING, the eight part ids after the dragon's,
/// xp 0, effects refused, never despawning.
#[test]
fn u13fam_dragon_kind_and_constructor() {
    let mut s = world();
    assert!(Kind::EnderDragon.implemented() && Kind::EnderDragon.fire_immune() && Kind::of("ender_dragon") == Some(Kind::EnderDragon));
    assert_eq!((Kind::EnderDragon.dims().0, Kind::EnderDragon.dims().1, Kind::EnderDragon.tracking()), (16.0, 8.0, 10));
    let m = s.new_mob(Kind::EnderDragon, [0.5, 100.0, 0.5], 0.0);
    assert_eq!((m.max_hp(), phase(&m), s.next_eid), (200.0, HOVERING, m.id + 9));
    assert!(dragon::sitting(HOVERING) && !dragon::sitting(HOLDING_PATTERN) && dragon::sitting(SITTING_FLAMING));
    assert_eq!((super::xp_reward(Kind::EnderDragon), super::refuses_effects(Kind::EnderDragon), super::never_despawn(&m)), (Some(0), true, true));
    assert_eq!(dragon::meta(&m, true).len(), 0);
    assert_eq!((dragon::fly_speed(LANDING), dragon::fly_speed(dragon::CHARGING_PLAYER), dragon::fly_speed(HOVERING), dragon::fly_speed(HOLDING_PATTERN)), (1.5, 3.0, 1.0, 0.6));
    assert_eq!((dragon::phase_by_id(4), dragon::phase_by_id(11), dragon::phase_by_id(-1)), (TAKEOFF, HOLDING_PATTERN, HOLDING_PATTERN));
}

/// The 24-node graph: the adjacency is symmetric (outer ring 3 links, inner rings 4 or 6), node positions on the three rings, findPath
/// along the links, the closest node, the extra final node, the inner rings only without crystals.
#[test]
fn u13fam_dragon_node_graph_and_paths() {
    for i in 0..24 { for j in 0..24 { assert_eq!((ADJACENCY[i] >> j) & 1, (ADJACENCY[j] >> i) & 1); } }
    assert_eq!(dragon::node_xz(0), (60, 0, 5));
    let (x, z, j) = dragon::node_xz(12); assert_eq!((x, z, j), (40, 0, 15));
    let (x, z, j) = dragon::node_xz(20); assert_eq!((x, z, j), (20, 0, 5));
    let nodes: Vec<[i32; 3]> = (0..24).map(|i| { let (x, z, j) = dragon::node_xz(i); [x, 73 + j - 5, z] }).collect();
    for (i, n) in nodes.iter().enumerate() {
        let r = ((n[0] * n[0] + n[2] * n[2]) as f64).sqrt();
        let want = if i < 12 { 60.0 } else if i < 20 { 40.0 } else { 20.0 };
        assert!((r - want).abs() < 1.5, "{} {:?}", i, n);
    }
    let p = dragon::find_path(&nodes, 0, 6, None, 0).expect("a path");
    assert_eq!((p.nodes.first(), p.nodes.last(), p.next), (Some(&nodes[0]), Some(&nodes[6]), 0));
    for w in p.nodes.windows(2) {
        let (a, b) = (nodes.iter().position(|n| *n == w[0]).unwrap(), nodes.iter().position(|n| *n == w[1]).unwrap());
        assert!(ADJACENCY[a] & (1 << b) != 0, "{} -> {}", a, b);
    }
    let p2 = dragon::find_path(&nodes, 12, 18, Some([0, 64, 0]), 12).expect("an inner path");
    assert_eq!(p2.nodes.last(), Some(&[0, 64, 0]));
    assert!(p2.nodes[..p2.nodes.len() - 1].iter().all(|n| nodes.iter().position(|m| m == n).unwrap() >= 12));
    assert_eq!(dragon::closest_node(&nodes, [59.0, 70.0, 1.0], 0), 0);
    assert_eq!(dragon::closest_node(&nodes, [59.0, 70.0, 1.0], 12), 12);
    // the start and the goal the same node: the path is the node alone
    assert_eq!(dragon::find_path(&nodes, 3, 3, None, 0).map(|p| p.nodes.len()), Some(1));
}

/// hurt(part): the head takes the full damage, any other part f / 4 + min(f, 1); only a player's or an explosion's damage counts; nothing
/// while DYING.
#[test]
fn u13fam_dragon_hurt_by_part() {
    let mut s = world();
    let mut m = dragon_at(&mut s, [0.5, 100.0, 0.5], HOLDING_PATTERN);
    let src = player_src(&s);
    assert!(s.dragon_hurt_part(&mut m, HEAD, 8.0, src));
    assert_eq!(m.hp, 192.0);
    m.invul = 0;
    assert!(s.dragon_hurt_part(&mut m, BODY, 8.0, src));
    assert_eq!(m.hp, 189.0);
    m.invul = 0;
    // a mob's or the environment's damage: accepted, no health lost
    assert!(s.dragon_hurt_part(&mut m, HEAD, 8.0, Src::env("magic")));
    assert_eq!(m.hp, 189.0);
    assert!(s.dragon_hurt_part(&mut m, HEAD, 4.0, Src::env("explosion")));
    assert_eq!(m.hp, 185.0);
    m.invul = 0;
    // under 0.01 after the part's scaling: refused
    assert!(!s.dragon_hurt_part(&mut m, HEAD, 0.005, src));
    s.dragon_set_phase(&mut m, DYING);
    assert!(!s.dragon_hurt_part(&mut m, HEAD, 50.0, src));
    // the body by default through the mob's hurt, a part id through a player's attack
    let mut m2 = dragon_at(&mut s, [0.5, 100.0, 0.5], HOLDING_PATTERN);
    assert!(s.mob_hurt(&mut m2, 8.0, src));
    assert_eq!(m2.hp, 197.0);
    let id = s.add_mob(m2);
    assert_eq!(s.dragon_part_target(id + 1), id);
    assert_eq!(s.ents.boss.dragon.part, Some((id, HEAD)));
}

/// A lethal hit when not sitting: health 1 and DYING (the dying phase flies to the podium, health 0 there); sitting: 25 % of the max
/// health taken makes it take off.
#[test]
fn u13fam_dragon_dying_and_takeoff() {
    let mut s = world();
    let src = player_src(&s);
    let mut m = dragon_at(&mut s, [0.5, 100.0, 0.5], HOLDING_PATTERN);
    m.set_hp(5.0);
    assert!(s.dragon_hurt_part(&mut m, HEAD, 20.0, src));
    assert_eq!((m.hp, phase(&m)), (1.0, DYING));
    // DragonDeathPhase.doServerTick: within 10 of the podium the health goes to 0
    let mut m = dragon_at(&mut s, [0.5, 66.0, 0.5], DYING);
    m.set_hp(1.0);
    let id = s.add_mob(m);
    tick(&mut s);
    let m = s.ents.get(id).unwrap();
    assert_eq!((m.hp, dv(m).death_time), (0.0, 0));
    tick(&mut s);
    assert_eq!(dv(s.ents.get(id).unwrap()).death_time, 1);
    // sitting: 51 damage in total makes TAKEOFF
    let mut m = dragon_at(&mut s, [0.5, 100.0, 0.5], SITTING_SCANNING);
    assert!(s.dragon_hurt_part(&mut m, HEAD, 30.0, src));
    assert_eq!((phase(&m), dv(&m).sitting_dmg), (SITTING_SCANNING, 30.0));
    m.invul = 0;
    assert!(s.dragon_hurt_part(&mut m, HEAD, 21.0, src));
    assert_eq!((phase(&m), dv(&m).sitting_dmg), (TAKEOFF, 0.0));
}

/// The phase instances keep their fields: SittingFlaming's flameCount grows with each visit, Landing resets it, four flames end in TAKEOFF;
/// the flame cloud (radius 5, 200 ticks, HARM) appears at tick 10 and goes when the phase ends. DATA_PHASE follows.
#[test]
fn u13fam_dragon_phase_instances_and_flame() {
    let mut s = world();
    let mut m = dragon_at(&mut s, [0.5, 64.0, 0.5], SITTING_FLAMING);
    s.dragon_set_phase(&mut m, SITTING_SCANNING);
    s.dragon_set_phase(&mut m, SITTING_FLAMING);
    assert_eq!(dv(&m).ph.sf_count, 2);
    assert_eq!(dragon::meta(&m, false)[0].at(2).f(), 5.0);
    dg(&mut m).parts[HEAD] = [0.5, 66.0, 6.5];
    for _ in 0..10 { s.dragon_phase_tick(&mut m, SITTING_FLAMING); }
    let fl = dv(&m).ph.sf_flame.expect("a flame");
    let c = s.ents.thrown.clouds.iter().find(|c| c.id == fl).unwrap();
    assert_eq!((c.radius, c.duration, c.wait, c.owner, c.fx.len()), (5.0, 200, 20, Some(m.id), 1));
    assert_eq!((c.pos[0], c.pos[1], c.pos[2]), (0.5, 64.0, 9.0));
    s.dragon_set_phase(&mut m, SITTING_SCANNING);
    assert!(s.ents.thrown.clouds.iter().find(|c| c.id == fl).unwrap().removed);
    // the fourth flame's end is TAKEOFF
    dg(&mut m).ph.sf_count = 3;
    s.dragon_set_phase(&mut m, SITTING_FLAMING);
    for _ in 0..200 { if phase(&m) != SITTING_FLAMING { break; } s.dragon_phase_tick(&mut m, SITTING_FLAMING); }
    assert_eq!(phase(&m), TAKEOFF);
    // Landing at the podium: the flame count back to 0, SITTING_SCANNING
    let mut m = dragon_at(&mut s, [0.5, 64.0, 0.5], LANDING);
    dg(&mut m).ph.sf_count = 3;
    s.dragon_phase_tick(&mut m, LANDING);
    assert_eq!((phase(&m), dv(&m).ph.sf_count), (SITTING_SCANNING, 0));
}

/// checkWalls: blocks that are not DRAGON_IMMUNE go with mobGriefing (and the box reports no wall); obsidian stays and is a wall; without
/// mobGriefing nothing goes.
#[test]
fn u13fam_dragon_check_walls() {
    let mut s = world();
    let mut m = dragon_at(&mut s, [0.5, 70.0, 0.5], HOLDING_PATTERN);
    set(&mut s, [0, 70, 0], "stone"); set(&mut s, [1, 70, 0], "dirt"); set(&mut s, [0, 71, 0], "light");
    assert!(!s.dragon_check_walls(&mut m, [0.0, 70.0, 0.0, 1.9, 71.5, 0.9]));
    assert_eq!((s.s.name(0, 70, 0), s.s.name(1, 70, 0), s.s.name(0, 71, 0)), ("air", "air", "light"));
    set(&mut s, [0, 70, 0], "obsidian"); set(&mut s, [1, 70, 0], "end_stone");
    assert!(s.dragon_check_walls(&mut m, [0.0, 70.0, 0.0, 1.9, 71.5, 0.9]));
    assert_eq!((s.s.name(0, 70, 0), s.s.name(1, 70, 0)), ("obsidian", "end_stone"));
    s.rules.insert("mobGriefing".into(), "false".into());
    set(&mut s, [0, 72, 0], "stone");
    assert!(s.dragon_check_walls(&mut m, [0.0, 72.0, 0.0, 0.9, 72.5, 0.9]));
    assert_eq!(s.s.name(0, 72, 0), "stone");
    assert!(dragon::dragon_immune("iron_bars") && dragon::dragon_immune("crying_obsidian") && !dragon::dragon_immune("stone") && dragon::dragon_transparent("soul_fire"));
}

/// EndCrystalItem.useOn: only on obsidian or bedrock with room above, the bottom hidden, one item used; a player's hit destroys it with an
/// explosion of power 6 that takes the crystal next to it too; fire and the dragon's own damage do not.
#[test]
fn u13fam_crystal_item_attack_and_explosion() {
    let mut s = world();
    s.players[0].gm = 0;
    set(&mut s, [5, 63, 5], "obsidian"); set(&mut s, [8, 63, 5], "bedrock");
    let it = Item::new("end_crystal", 3);
    s.players[0].inv[36] = Some(it.clone());
    assert!(s.crystal_use_on(0, 36, [4, 63, 5], &it));
    assert!(s.ents.boss.dragon.crystals.is_empty());
    assert!(s.crystal_use_on(0, 36, [5, 63, 5], &it));
    assert!(s.crystal_use_on(0, 36, [8, 63, 5], &it));
    // the box above the obsidian holds a crystal now: refused
    assert!(s.crystal_use_on(0, 36, [5, 63, 5], &it));
    assert_eq!(s.ents.boss.dragon.crystals.len(), 2);
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1));
    let c = s.ents.boss.dragon.crystals[0].clone();
    assert_eq!((c.pos, c.show_bottom, c.beam, c.bb()), ([5.5, 64.0, 5.5], false, None, [4.5, 64.0, 4.5, 6.5, 66.0, 6.5]));
    assert!((0..100000).contains(&c.time));
    assert!(!s.crystal_hurt(c.id, Src::env("on_fire")));
    let d = s.new_mob(Kind::EnderDragon, [5.5, 90.0, 5.5], 0.0);
    let did = s.add_mob(d);
    assert!(!s.crystal_hurt(c.id, Src { ty: "mob_attack", attacker: Some(did), direct: Some(did), pos: None, direct_vel: None }));
    assert!(s.crystal_attacked(0, c.id));
    assert!(s.ents.boss.dragon.crystals.iter().all(|x| x.removed));
    tick(&mut s);
    assert!(s.ents.boss.dragon.crystals.is_empty());
    // the obsidian and the bedrock stay under the blast
    assert_eq!((s.s.name(5, 63, 5), s.s.name(8, 63, 5)), ("obsidian", "bedrock"));
}

/// checkCrystals: a crystal within 32 becomes the nearest (a 1 in 10 draw a tick) and heals the dragon 1 every 10 ticks; its destruction
/// costs the dragon 10 at the head when it was the nearest.
#[test]
fn u13fam_crystal_heals_the_dragon() {
    let mut s = world();
    let cid = s.add_crystal([0.5, 64.0, 8.5], 0.0);
    let mut m = dragon_at(&mut s, [0.5, 80.0, 0.5], HOVERING);
    m.set_hp(100.0);
    let id = s.add_mob(m);
    for _ in 0..100 { tick(&mut s); }
    let m = s.ents.get(id).unwrap();
    assert_eq!(dv(m).nearest_crystal, Some(cid));
    assert!(m.hp > 100.0 && m.hp <= 110.0, "{}", m.hp);
    let hp = m.hp;
    let mut m = s.ents.get(id).unwrap().clone();
    let src = player_src(&s);
    s.dragon_crystal_destroyed(&mut m, cid, [0, 64, 8], src);
    assert_eq!(m.hp, hp - 10.0);
}

/// The spikes of a seed: ten at radius 42 in vanilla's angle order, radius 2 + l / 3 and height 76 + 3 l over a shuffled 0-9, two guarded;
/// the gateways' positions and the shuffled list.
#[test]
fn u13fam_spikes_and_gateways() {
    let sp = fight::spikes(12345);
    assert_eq!(sp.len(), 10);
    let mut ls: Vec<i32> = sp.iter().map(|s| (s.height - 76) / 3).collect();
    for s in &sp { assert_eq!(s.radius, 2 + (s.height - 76) / 3 / 3); assert_eq!(s.guarded, s.height == 79 || s.height == 82); }
    ls.sort();
    assert_eq!(ls, (0..10).collect::<Vec<_>>());
    assert_eq!((sp[0].x, sp[0].z), (42, 0));
    assert_eq!((sp[5].x, sp[5].z), (-42, -1));
    assert_eq!(sp, fight::spikes(12345));
    assert_ne!(sp.iter().map(|s| s.height).collect::<Vec<_>>(), fight::spikes(54321).iter().map(|s| s.height).collect::<Vec<_>>());
    assert_eq!(sp[0].top_bb(), [(42 - sp[0].radius) as f64, -2032.0, -(sp[0].radius as f64), (42 + sp[0].radius) as f64, 2031.0, sp[0].radius as f64]);
    assert_eq!(fight::gateway_pos(0), [96, 75, 0]);
    assert_eq!(fight::gateway_pos(5), [-1, 75, 96]);
    assert_eq!(fight::gateway_pos(10), [-96, 75, -1]);
    let f = Fight::new(12345, [0; 3]);
    let mut g = f.gateways.clone(); g.sort();
    assert_eq!(g, (0..20).collect::<Vec<_>>());
    assert_eq!(f.gateways, Fight::new(12345, [0; 3]).gateways);
}

/// EndDragonFight.Data: written and read back (NeedsStateScanning, DragonKilled, PreviouslyKilled, Dragon, ExitPortalLocation, Gateways);
/// IsRespawning starts the animation at START; missing keys are the defaults. The dragon's DragonPhase / DragonDeathTime are read.
#[test]
fn u13fam_fight_saved_data() {
    let mut f = Fight::new(7, [0; 3]);
    f.needs_state_scanning = false; f.dragon_killed = true; f.previously_killed = true; f.dragon_uuid = Some(0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10); f.portal = Some([0, 63, 0]);
    f.gateways.truncate(17);
    let t = f.save();
    let g = Fight::load(7, &t);
    assert_eq!((g.needs_state_scanning, g.dragon_killed, g.previously_killed, g.dragon_uuid, g.portal, g.gateways.clone(), g.stage), (false, true, true, f.dragon_uuid, Some([0, 63, 0]), f.gateways.clone(), None));
    let e = Fight::load(7, &crate::nbt::N::Comp(vec![("IsRespawning".into(), crate::nbt::N::Byte(1))]));
    assert_eq!((e.needs_state_scanning, e.dragon_killed, e.stage, e.gateways.len()), (true, false, Some(Stage::Start), 20));
    let mut s = world();
    let mut m = s.new_mob(Kind::EnderDragon, [0.5, 90.0, 0.5], 0.0);
    let n = crate::nbt::N::Comp(vec![("DragonPhase".into(), crate::nbt::N::Int(6)), ("DragonDeathTime".into(), crate::nbt::N::Int(12))]);
    s.dragon_read(&mut m, &n);
    assert_eq!((phase(&m), dv(&m).death_time), (SITTING_SCANNING, 12));
    let saved = Server::dragon_save(&m);
    assert_eq!(saved.len(), 2);
    let id = s.add_crystal([1.5, 64.0, 1.5], 0.0);
    s.crystal_set_beam(id, Some([0, 128, 0]));
    let t = s.save_crystal(id).unwrap();
    let id2 = s.load_crystal(&t).unwrap();
    let (a, b) = (s.crystal(id).unwrap().clone(), s.crystal(id2).unwrap().clone());
    assert_eq!((b.pos, b.beam, b.show_bottom, b.invulnerable), (a.pos, a.beam, a.show_bottom, a.invulnerable));
}

/// A fresh fight: the player near (0, 128, 0) sees the pink bar; the state scan builds the inactive exit portal (bedrock, no end portal)
/// and, with no dragon in the level, the fight makes one at (0, 128, 0) in HOLDING_PATTERN that knows its fight.
#[test]
fn u13fam_fight_first_dragon() {
    let mut s = world();
    s.start_dragon_fight([0; 3]);
    if let Some(f) = s.ents.boss.dragon.fight.as_mut() { f.skip_arena_check = true; }
    let a = q(&mut s, r#"{"op":"tick"}"#);
    assert!(format!("{:?}", a).contains("entity.minecraft.ender_dragon"));
    let f = s.ents.boss.dragon.fight.clone().unwrap();
    assert_eq!((f.needs_state_scanning, f.previously_killed, f.dragon_killed, f.portal), (false, false, false, Some([0, 63, 0])));
    assert_eq!((s.s.name(0, 63, 0), s.s.name(0, 66, 0), s.s.name(2, 62, 0), s.s.name(0, 63, 2)), ("bedrock", "bedrock", "bedrock", "air"));
    assert_eq!(s.s.name(1, 65, 0), "wall_torch");
    let d = s.ents.live().find(|m| m.kind == Kind::EnderDragon).expect("a dragon");
    assert!((d.pos[1] - 128.0).abs() < 2.0 && d.pos[0].abs() < 2.0, "{:?}", d.pos);
    assert_eq!((dv(d).fight, f.dragon_uuid), (true, Some(d.uuid)));
    assert_eq!(phase(d), HOLDING_PATTERN);
    // the dragon flies: after some ticks it has moved and its parts follow it
    let id = d.id;
    for _ in 0..60 { tick(&mut s); }
    let d = s.ents.get(id).unwrap();
    assert!(d.pos != [0.0, 128.0, 0.0] && d.alive());
    let h = dv(d).parts[HEAD];
    let r = ((h[0] - d.pos[0]).powi(2) + (h[2] - d.pos[2]).powi(2)).sqrt();
    assert!(r > 3.0 && r < 7.0, "{}", r);
    assert!(dv(d).nodes.len() == 24 && dv(d).nodes.iter().all(|n| n[1] >= 73));
}

/// setDragonKilled: the active exit portal, the dragon egg on the first kill, a gateway used, the fight's flags; the bar hidden.
#[test]
fn u13fam_fight_dragon_killed() {
    let mut s = world();
    s.start_dragon_fight([0; 3]);
    if let Some(f) = s.ents.boss.dragon.fight.as_mut() { f.skip_arena_check = true; }
    tick(&mut s);
    let id = s.ents.live().find(|m| m.kind == Kind::EnderDragon).unwrap().id;
    let m = s.ents.get(id).unwrap().clone();
    let last = *s.ents.boss.dragon.fight.as_ref().unwrap().gateways.last().unwrap();
    s.fight_dragon_killed(&m);
    let f = s.ents.boss.dragon.fight.clone().unwrap();
    assert_eq!((f.dragon_killed, f.previously_killed, f.gateways.len(), f.bar_visible, f.bar_progress), (true, true, 19, false, 0.0));
    assert!(!f.gateways.contains(&last));
    assert_eq!((s.s.name(1, 63, 0), s.s.name(0, 64, 0)), ("end_portal", "bedrock"));
    assert_eq!(s.s.name(0, 67, 0), "dragon_egg");
    // a second kill: no second egg
    s.s.set(0, 67, 0, s.d.air);
    if let Some(f) = s.ents.boss.dragon.fight.as_mut() { f.dragon_killed = false; }
    s.fight_dragon_killed(&m);
    assert_eq!(s.s.name(0, 67, 0), "air");
    s.place_end_gateway([0, 80, 0]);
    assert_eq!((s.s.name(0, 80, 0), s.s.name(0, 78, 0), s.s.name(0, 81, 0), s.s.name(1, 81, 1), s.s.name(1, 80, 0)), ("end_gateway", "bedrock", "bedrock", "air", "air"));
}

/// The respawn: four crystals on the portal's sides start it (the old portal to end stone, a new inactive one), the beams, the pillars
/// rebuilt with invulnerable crystals, the dragon at the end with the four crystals exploded; a respawn crystal destroyed aborts it.
#[test]
fn u13fam_fight_respawn_sequence() {
    let mut s = world();
    s.start_dragon_fight([0; 3]);
    if let Some(f) = s.ents.boss.dragon.fight.as_mut() { f.skip_arena_check = true; }
    tick(&mut s);
    let id = s.ents.live().find(|m| m.kind == Kind::EnderDragon).unwrap().id;
    let m = s.ents.get(id).unwrap().clone();
    s.fight_dragon_killed(&m);
    if let Some(d) = s.ents.get_mut(id) { d.removed = true; }
    let mut four = vec![];
    for d in [[0, -2], [2, 0], [0, 2], [-2, 0]] {
        if d == [-2, 0] { s.fight_try_respawn(); assert!(s.ents.boss.dragon.fight.as_ref().unwrap().stage.is_none()); }
        four.push(s.add_crystal([d[0] as f64 + 0.5, 64.0, d[1] as f64 + 0.5], 0.0));
    }
    s.fight_try_respawn();
    let f = s.ents.boss.dragon.fight.clone().unwrap();
    assert_eq!((f.stage, f.respawn_crystals.clone()), (Some(Stage::Start), Some(four.clone())));
    assert_eq!(s.s.name(1, 63, 0), "air");
    s.fight_tick();
    assert_eq!(s.ents.boss.dragon.fight.as_ref().unwrap().stage, Some(Stage::PreparingToSummonPillars));
    assert!(four.iter().all(|c| s.crystal(*c).unwrap().beam == Some([0, 128, 0])));
    for _ in 0..101 { s.fight_tick(); }
    assert_eq!(s.ents.boss.dragon.fight.as_ref().unwrap().stage, Some(Stage::SummoningPillars));
    for _ in 0..400 { s.fight_tick(); }
    let sp = fight::spikes(s.seed.parse().unwrap_or(0));
    assert!(four.iter().all(|c| s.crystal(*c).map_or(false, |x| x.beam == Some([sp[9].x, sp[9].height + 1, sp[9].z]))));
    let pillars: Vec<_> = s.ents.boss.dragon.crystals.iter().filter(|c| !four.contains(&c.id)).cloned().collect();
    assert_eq!(pillars.len(), 10);
    assert!(pillars.iter().all(|c| c.invulnerable && c.beam == Some([0, 128, 0])));
    for _ in 0..3 { s.fight_tick(); }
    assert_eq!(s.ents.boss.dragon.fight.as_ref().unwrap().stage, Some(Stage::SummoningDragon));
    for _ in 0..101 { s.fight_tick(); }
    let f = s.ents.boss.dragon.fight.clone().unwrap();
    assert_eq!((f.stage, f.dragon_killed), (None, false));
    assert!(four.iter().all(|c| s.crystal(*c).is_none()));
    assert!(s.ents.boss.dragon.crystals.iter().filter(|c| !c.removed).all(|c| !c.invulnerable && c.beam.is_none()));
    assert!(s.ents.live().any(|m| m.kind == Kind::EnderDragon && m.uuid == f.dragon_uuid.unwrap_or(0)));
    // a second respawn aborted by a respawn crystal's destruction
    let mut s = world();
    s.start_dragon_fight([0; 3]);
    if let Some(f) = s.ents.boss.dragon.fight.as_mut() { f.skip_arena_check = true; f.dragon_killed = true; f.needs_state_scanning = false; f.dragon_uuid = Some(1); }
    s.fight_spawn_exit_portal(true);
    let four: Vec<i32> = [[0, -2], [2, 0], [0, 2], [-2, 0]].iter().map(|d| s.add_crystal([d[0] as f64 + 0.5, 64.0, d[1] as f64 + 0.5], 0.0)).collect();
    s.fight_try_respawn();
    assert!(s.ents.boss.dragon.fight.as_ref().unwrap().stage.is_some());
    assert!(s.crystal_hurt(four[0], Src::env("explosion")));
    assert!(s.ents.boss.dragon.fight.as_ref().unwrap().stage.is_none());
    assert_eq!(s.s.name(1, 63, 0), "end_portal");
}

/// DragonFireball: a 1 x 1 hurting projectile; on a block it leaves the dragon's breath cloud (radius 3 growing by 4 / 600 a tick, 600
/// ticks, HARM II) and is gone.
#[test]
fn u13fam_dragon_fireball_and_breath() {
    let mut s = world();
    let id = s.shoot_shot(ShotKind::Dragon, None, [8.5, 70.0, 8.5], [0.0, -0.5, 0.0], 0.0, 0.0, 0.1);
    let b = s.ents.boss.shots.iter().find(|b| b.id == id).unwrap();
    assert_eq!((b.name(), b.bb()), ("dragon_fireball", [8.0, 70.0, 8.0, 9.0, 71.0, 9.0]));
    for _ in 0..40 { tick(&mut s); if s.shot_count() == 0 { break; } }
    assert_eq!(s.shot_count(), 0);
    let c = s.ents.thrown.clouds.iter().find(|c| c.fx.len() == 1).expect("a cloud");
    assert_eq!((c.radius, c.duration, c.radius_per_tick, c.fx[0].0, c.fx[0].2), (3.0, 600, 4.0 / 600.0, crate::serve::effect::Eff::InstantDamage, 1));
    assert!(c.pos[1] >= 64.0 && c.pos[1] < 66.5, "{:?}", c.pos);
}

/// DragonStrafePlayerPhase: in sight within 64 and facing the target within 10 degrees, the fifth charged tick shoots a DragonFireball
/// from in front of the head (the head - the view vector, half the head's height + 0.5 up) towards the target's middle, then HOLDING_PATTERN.
#[test]
fn u13fam_strafe_shoots_a_fireball() {
    let mut s = world();
    let pe = s.players[0].eid;
    let mut m = dragon_at(&mut s, [0.5, 80.0, 20.5], dragon::STRAFE_PLAYER);
    dg(&mut m).ph.sp_attack = Some(pe);
    dg(&mut m).ph.sp_charge = 4;
    dg(&mut m).parts[HEAD] = [0.5, 80.0, 14.0];
    s.dragon_phase_tick(&mut m, dragon::STRAFE_PLAYER);
    assert_eq!((phase(&m), dv(&m).ph.sp_charge), (HOLDING_PATTERN, 0));
    let b = s.ents.boss.shots.iter().find(|b| b.kind == ShotKind::Dragon).expect("a fireball");
    assert_eq!((b.owner, b.pos, b.accel), (Some(m.id), [0.5, 81.0, 13.0], 0.1));
    let l = (b.vel[0] * b.vel[0] + b.vel[1] * b.vel[1] + b.vel[2] * b.vel[2]).sqrt();
    assert!((l - 0.1).abs() < 1e-9 && b.vel[1] < 0.0 && b.vel[2] < 0.0, "{:?}", b.vel);
    // out of sight range: the charge runs down
    let mut m = dragon_at(&mut s, [0.5, 80.0, 90.5], dragon::STRAFE_PLAYER);
    dg(&mut m).ph.sp_attack = Some(pe);
    dg(&mut m).ph.sp_charge = 3;
    s.dragon_phase_tick(&mut m, dragon::STRAFE_PLAYER);
    assert_eq!((phase(&m), dv(&m).ph.sp_charge), (dragon::STRAFE_PLAYER, 2));
    // no target: HOLDING_PATTERN
    let mut m = dragon_at(&mut s, [0.5, 80.0, 20.5], dragon::STRAFE_PLAYER);
    s.dragon_phase_tick(&mut m, dragon::STRAFE_PLAYER);
    assert_eq!(phase(&m), HOLDING_PATTERN);
}

/// SittingScanning: a player within 20 (and 10 in height) for more than 25 ticks -> SittingAttacking, 41 ticks of it -> SittingFlaming;
/// nobody near for 100 ticks: TAKEOFF, then CHARGING_PLAYER at the nearest player within 150.
#[test]
fn u13fam_scanning_attacking_and_charge() {
    let mut s = world();
    let mut m = dragon_at(&mut s, [0.5, 64.0, 10.5], SITTING_SCANNING);
    for _ in 0..25 { s.dragon_phase_tick(&mut m, SITTING_SCANNING); }
    assert_eq!(phase(&m), SITTING_SCANNING);
    s.dragon_phase_tick(&mut m, SITTING_SCANNING);
    assert_eq!(phase(&m), dragon::SITTING_ATTACKING);
    for _ in 0..40 { s.dragon_phase_tick(&mut m, dragon::SITTING_ATTACKING); }
    assert_eq!(phase(&m), dragon::SITTING_ATTACKING);
    s.dragon_phase_tick(&mut m, dragon::SITTING_ATTACKING);
    assert_eq!((phase(&m), dv(&m).ph.sf_count), (SITTING_FLAMING, 1));
    let mut m = dragon_at(&mut s, [0.5, 64.0, 30.5], SITTING_SCANNING);
    for _ in 0..99 { s.dragon_phase_tick(&mut m, SITTING_SCANNING); }
    assert_eq!(phase(&m), SITTING_SCANNING);
    s.dragon_phase_tick(&mut m, SITTING_SCANNING);
    assert_eq!((phase(&m), dv(&m).ph.cp_target), (dragon::CHARGING_PLAYER, Some(s.players[0].pos)));
    // ChargingPlayer: within 10 of the target the first tick starts the recovery; then timeSinceCharge counts twice a tick (the failed
    // `timeSinceCharge++ >= 10` and the distance branch), so the seventh tick ends it in HOLDING_PATTERN
    dg(&mut m).ph.cp_target = Some(m.pos);
    for _ in 0..6 { s.dragon_phase_tick(&mut m, dragon::CHARGING_PLAYER); }
    assert_eq!(phase(&m), dragon::CHARGING_PLAYER);
    s.dragon_phase_tick(&mut m, dragon::CHARGING_PLAYER);
    assert_eq!(phase(&m), HOLDING_PATTERN);
}
