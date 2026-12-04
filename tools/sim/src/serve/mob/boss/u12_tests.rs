//! Unit U12's checks (FILTER u12fam): the calibrated sensor, the shrieker and the WardenSpawnTracker, the warden, the allay.
use super::super::super::effect::Eff;
use super::super::super::tests::{cmd, q};
use super::super::brain::{Act, Mem, MemVal};
use super::super::tests::flat;
use super::super::{Kind, Mob, Server, Src};
use super::shrieker::Tracker;
use super::vibration::{Ge, Lk};
use super::{allay, sv, warden};

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn prop(s: &Server, c: [i32; 3], k: &str) -> String { crate::redstone::pr(&s.d, s.s.blk(c[0], c[1], c[2]).unwrap_or(0), k).to_string() }
fn brain_has(s: &Server, id: i32, m: Mem) -> bool { s.ents.get(id).and_then(|w| w.brain.as_ref()).map_or(false, |b| b.has(m)) }

/// VIBRATION_FREQUENCY_FOR_EVENT for the new events, the listeners' tags and radii.
#[test]
fn u12fam_frequencies_tags_and_radii() {
    assert_eq!((Ge::EntityDamage.frequency(), Ge::Eat.frequency(), Ge::ContainerOpen.frequency(), Ge::NoteBlockPlay.frequency(), Ge::LightningStrike.frequency(), Ge::Resonate(7).frequency()), (7, 8, 10, 10, 14, 7));
    assert_eq!((Ge::Shriek.frequency(), Ge::TendrilsClicking.frequency(), Ge::Shriek.notification_radius(), Ge::JukeboxPlay.notification_radius()), (0, 0, 32, 10));
    assert!(Lk::Sensor.listens(Ge::Flap) && !Lk::Warden.listens(Ge::Flap) && Lk::Warden.listens(Ge::Shriek) && Lk::Warden.listens(Ge::TendrilsClicking) && !Lk::Sensor.listens(Ge::Shriek));
    assert!(Lk::Shrieker.listens(Ge::TendrilsClicking) && !Lk::Shrieker.listens(Ge::Step) && Lk::Allay.listens(Ge::NoteBlockPlay) && !Lk::Allay.listens(Ge::Step));
    assert_eq!([Lk::Sensor, Lk::Calibrated, Lk::Shrieker, Lk::Warden, Lk::Allay].map(|k| k.radius()), [8, 16, 8, 16, 16]);
    assert!(Ge::Swim.ignored_sneaking() && Ge::ItemInteractFinish.ignored_sneaking() && !Ge::Eat.ignored_sneaking());
}

/// CalibratedSculkSensorBlockEntity: a signal of 15 from behind (south of a north-facing sensor) lets only frequency 15 through; it hears
/// 12 blocks away (radius 16) where a plain sensor does not, and stays ACTIVE 10 ticks.
#[test]
fn u12fam_calibrated_sensor_back_signal_and_radius() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 minecraft:calibrated_sculk_sensor[facing=north]");
    cmd(&mut s, "setblock 0 64 1 minecraft:redstone_block");
    let c = [0, 64, 0];
    assert_eq!(crate::redstone::calibrated_back_signal(&s.s, c), 15);
    s.game_event(Ge::BlockPlace, [3.5, 64.5, 0.5], None, None);
    assert!(s.ents.boss.vib.sensors.get(&c).map_or(true, |d| d.candidate.is_none()));
    s.game_event(Ge::Explode, [12.5, 64.5, 0.5], None, None);
    assert!(s.ents.boss.vib.sensors.get(&c).map_or(false, |d| d.candidate.is_some()));
    let mut on = None;
    for t in 0..20 { tick(&mut s); if prop(&s, c, "sculk_sensor_phase") == "active" { on = Some(t); break; } }
    assert!(on.is_some());
    assert_eq!(s.s.rs.sculk_freq.get(&c).copied(), Some(15));
    let mut off = None;
    for t in 0..20 { tick(&mut s); if prop(&s, c, "sculk_sensor_phase") == "cooldown" { off = Some(t); break; } }
    assert!(off.map_or(false, |t| (8..=11).contains(&t)), "{:?}", off);
    // a plain sensor 12 away hears nothing
    cmd(&mut s, "setblock 30 64 0 minecraft:sculk_sensor");
    s.game_event(Ge::Explode, [42.5, 64.5, 0.5], None, None);
    assert!(s.ents.boss.vib.sensors.get(&[30, 64, 0]).is_none());
}

/// WardenSpawnTracker: the cooldown counts down, the level drops after 12000 ticks without warning, clamped to 0..4.
#[test]
fn u12fam_warden_spawn_tracker() {
    let mut t = Tracker { since: 11999, level: 2, cooldown: 3 };
    t.tick(); assert_eq!(t, Tracker { since: 12000, level: 2, cooldown: 2 });
    t.tick(); assert_eq!(t, Tracker { since: 0, level: 1, cooldown: 1 });
    t.set_level(9); assert_eq!(t.level, 4);
    t.reset(); assert_eq!(t, Tracker::default());
}

/// tryShriek -> tryWarn: the player's level goes to 1 with the 200 cooldown, SHRIEKING for 90 ticks, then tryRespond gives the survival
/// player darkness (260 ticks, amplifier 0); on cooldown a second shriek does not warn.
#[test]
fn u12fam_shrieker_warns_and_responds_with_darkness() {
    let mut s = world();
    cmd(&mut s, "setblock 2 64 0 minecraft:sculk_shrieker[can_summon=true]");
    let c = [2, 64, 0];
    s.try_shriek(c, Some(0));
    assert_eq!(prop(&s, c, "shrieking"), "true");
    let e = s.players[0].eid;
    assert_eq!(s.warden_tracker(e).level, 1);
    assert_eq!(s.warden_tracker(e).cooldown, 200);
    for _ in 0..91 { tick(&mut s); }
    assert_eq!(prop(&s, c, "shrieking"), "false");
    let d = s.players[0].fx.get(Eff::Darkness).map(|i| (i.amp, i.dur));
    assert!(d.map_or(false, |(a, t)| a == 0 && t > 200 && t <= 260), "{:?}", d);
    assert!(s.try_warn(c, 0).is_none());
}

/// A shrieker that cannot summon shrieks without warning anyone (no tracker raised, no darkness after).
#[test]
fn u12fam_shrieker_without_can_summon() {
    let mut s = world();
    cmd(&mut s, "setblock 2 64 0 minecraft:sculk_shrieker");
    s.try_shriek([2, 64, 0], Some(0));
    assert_eq!(prop(&s, [2, 64, 0], "shrieking"), "true");
    assert_eq!(s.warden_tracker(s.players[0].eid).level, 0);
    for _ in 0..91 { tick(&mut s); }
    assert!(s.players[0].fx.get(Eff::Darkness).is_none());
}

/// A sensor that hears a player's block placing clicks (SCULK_SENSOR_TENDRILS_CLICKING with the player): the shrieker 3 away shrieks.
#[test]
fn u12fam_sensor_click_sets_off_the_shrieker() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 minecraft:sculk_sensor");
    cmd(&mut s, "setblock 3 64 0 minecraft:sculk_shrieker");
    let p = s.player_liv(0);
    let st = s.d.bid("stone");
    s.game_event(Ge::BlockPlace, [0.5, 64.5, 4.5], Some(&p), Some(st));
    let mut on = None;
    for t in 0..20 { tick(&mut s); if prop(&s, [3, 64, 0], "shrieking") == "true" { on = Some(t); break; } }
    assert!(on.is_some());
    assert_eq!(prop(&s, [0, 64, 0], "sculk_sensor_phase"), "active");
}

/// At warning level 4 tryRespond summons a warden (SpawnUtil.trySpawnMob ON_TOP_OF_COLLIDER, TRIGGERED): it emerges (pose 13, IS_EMERGING,
/// DIG_COOLDOWN).
#[test]
fn u12fam_shrieker_summons_an_emerging_warden() {
    let mut s = world();
    cmd(&mut s, "setblock 2 64 0 minecraft:sculk_shrieker[can_summon=true]");
    let e = s.players[0].eid;
    s.ents.boss.vib.trackers.insert(e, Tracker { since: 0, level: 3, cooldown: 0 });
    s.try_shriek([2, 64, 0], Some(0));
    assert_eq!(s.warden_tracker(e).level, 4);
    for _ in 0..91 { tick(&mut s); }
    let w = s.ents.live().find(|m| m.kind == Kind::Warden).map(|m| m.id);
    let Some(w) = w else { panic!("no warden") };
    let m = s.ents.get(w).unwrap();
    assert_eq!(warden::pose(m), warden::EMERGING);
    assert!(brain_has(&s, w, Mem::IsEmerging) && brain_has(&s, w, Mem::DigCooldown));
    assert!(m.brain.as_ref().unwrap().is_active(Act::Emerge));
    // while emerging it takes no damage
    let mut m = s.ents.get(w).unwrap().clone();
    assert!(!s.mob_hurt(&mut m, 5.0, Src::env("generic")));
}

/// The warden's attributes, maluses, brain and entity data.
#[test]
fn u12fam_warden_kind_and_brain() {
    let mut s = world();
    assert!(Kind::Warden.implemented() && Kind::Allay.implemented());
    let m = s.new_mob(Kind::Warden, [0.5, 64.0, 0.5], 0.0);
    assert_eq!((m.max_hp(), m.a.damage.value(), m.a.kb_res.value()), (500.0, 30.0, 1.0));
    assert_eq!((m.malus[super::super::blocks::Pt::Lava as usize], m.malus[super::super::blocks::Pt::DamageFire as usize]), (Some(8.0), Some(0.0)));
    let br = m.brain.as_ref().unwrap();
    assert!(br.is_active(Act::Idle) && br.is_active(Act::Core));
    assert_eq!(super::xp_reward(Kind::Warden), Some(5));
    assert!(super::never_despawn(&m));
    assert_eq!((warden::EMERGE_DURATION, warden::ROAR_DURATION, warden::SNIFFING_DURATION, warden::DIGGING_DURATION), (134, 84, 84, 100));
}

/// A player's step 5 blocks from a warden: after the travel time the warden's VIBRATION_COOLDOWN, the player's anger 35 and the
/// disturbance location at the step.
#[test]
fn u12fam_warden_hears_a_step() {
    let mut s = world();
    let m = s.new_mob(Kind::Warden, [0.5, 64.0, 0.5], 0.0);
    let w = s.add_mob(m);
    s.players[0].pos = [5.5, 64.0, 0.5];
    let p = s.player_liv(0);
    s.game_event(Ge::Step, p.pos, Some(&p), None);
    assert!(s.ents.boss.vib.ents.get(&w).map_or(false, |d| d.candidate.is_some()));
    for _ in 0..8 { tick(&mut s); }
    assert!(brain_has(&s, w, Mem::VibrationCooldown));
    let e = s.players[0].eid;
    let a = sv(s.ents.get(w).unwrap()).anger.active_anger(Some(e));
    assert!((33..=35).contains(&a), "{}", a);
}

/// Warden.hurt by a player: anger + 100 (ANGRY), the attack target set (direct damage); while digging the hit is refused.
#[test]
fn u12fam_warden_hurt_angers_and_targets() {
    let mut s = world();
    let mut m: Mob = s.new_mob(Kind::Warden, [0.5, 64.0, 0.5], 0.0);
    let e = s.players[0].eid;
    let src = Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: Some(s.players[0].pos), direct_vel: None };
    assert!(s.mob_hurt(&mut m, 4.0, src));
    assert_eq!(sv(&m).anger.active_anger(Some(e)), 100);
    let br = m.brain.as_ref().unwrap();
    assert_eq!(br.get_entity(Mem::AttackTarget), Some(e));
    assert!(br.has(Mem::SonicBoomCooldown));
    warden::set_pose(&mut m, warden::DIGGING);
    assert_eq!(m.h, 1.0);
    assert!(!s.mob_hurt(&mut m, 4.0, src));
}

/// SonicBoom: 10 sonic_boom damage through armour and the push along the line from the chest.
#[test]
fn u12fam_sonic_boom_hits_through_armour() {
    let mut s = world();
    s.players[0].inv[6] = Some(crate::serve::items::Item::new("diamond_chestplate", 1));
    s.players[0].pos = [0.5, 64.0, 8.5];
    let m = s.new_mob(Kind::Warden, [0.5, 64.0, 0.5], 0.0);
    let l = s.player_liv(0);
    let hp = s.players[0].hp;
    s.ents.ev.clear();
    s.sonic_boom(&m, &l);
    assert!((hp - s.players[0].hp - 10.0).abs() < 1e-4, "{}", hp - s.players[0].hp);
    assert!(s.ents.ev.iter().any(|e| matches!(e, super::super::track::Ev::Velocity(id, v) if *id == l.id && v[2] > 2.0)));
}

/// Without DIG_COOLDOWN, no target and no walk target, a warden on the ground digs (pose 14) and is gone 100 ticks later.
#[test]
fn u12fam_warden_digs_down() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 60.5];
    let mut m = s.new_mob(Kind::Warden, [0.5, 64.0, 0.5], 0.0);
    m.ground = true;
    let w = s.add_mob(m);
    let mut dug = None;
    for t in 0..40 { tick(&mut s); if s.ents.get(w).map_or(false, |m| warden::pose(m) == warden::DIGGING) { dug = Some(t); break; } }
    assert!(dug.is_some());
    let mut gone = None;
    for t in 0..110 { tick(&mut s); if s.ents.get(w).is_none() { gone = Some(t); break; } }
    assert!(gone.map_or(false, |t| (95..=105).contains(&t)), "{:?}", gone);
}

/// Warden.applyDarknessAround: survival players within the radius; not creative ones, not beyond it, not one whose darkness lasts.
#[test]
fn u12fam_darkness_pulse() {
    let mut s = world();
    s.players[0].pos = [10.5, 64.0, 0.5];
    assert_eq!(s.apply_darkness_around([0.5, 64.0, 0.5], None, 20.0), vec![0]);
    assert!(s.apply_darkness_around([0.5, 64.0, 0.5], None, 20.0).is_empty());
    s.players[0].pos = [30.5, 64.0, 0.5];
    s.players[0].fx = Default::default();
    assert!(s.apply_darkness_around([0.5, 64.0, 0.5], None, 20.0).is_empty());
    s.players[0].pos = [1.5, 64.0, 0.5]; s.players[0].gm = 1;
    assert!(s.apply_darkness_around([0.5, 64.0, 0.5], None, 20.0).is_empty());
}

/// Allay.mobInteract: an empty allay takes one of the held item and likes the player; it wants that item only; the empty hand takes it back.
#[test]
fn u12fam_allay_takes_item_and_likes_player() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Allay, [0.5, 65.0, 1.5], 0.0);
    s.players[0].inv[36] = Some(crate::serve::items::Item::new("diamond", 5));
    assert!(s.allay_interact(0, &mut m, 36));
    assert_eq!(m.equip[0].as_ref().map(|i| (i.id.as_str(), i.n)), Some(("diamond", 1)));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(4));
    let e = s.players[0].eid;
    assert!(matches!(m.brain.as_ref().unwrap().get(Mem::LikedPlayer), Some(MemVal::Uuid(u)) if *u == e as u128));
    assert!(allay::wants_to_pick_up(&s, &m, &crate::serve::items::Item::new("diamond", 1)));
    assert!(!allay::wants_to_pick_up(&s, &m, &crate::serve::items::Item::new("dirt", 1)));
    // the liked player cannot hurt it
    let src = Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: None, direct_vel: None };
    assert!(!s.mob_hurt(&mut m, 2.0, src));
    s.players[0].inv[36] = None;
    assert!(s.allay_interact(0, &mut m, 36));
    assert!(m.equip[0].is_none() && m.brain.as_ref().unwrap().get(Mem::LikedPlayer).is_none());
}

/// AllayAi.hearNoteblock and the allay's vibration user: the first note block is liked for 600 ticks; then only it is heard.
#[test]
fn u12fam_allay_note_block_memory() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Allay, [0.5, 65.0, 0.5], 0.0);
    assert!(allay::can_receive(&m, [3, 64, 0]));
    allay::hear_noteblock(m.brain.as_deref_mut().unwrap(), [3, 64, 0]);
    allay::hear_noteblock(m.brain.as_deref_mut().unwrap(), [5, 64, 0]);
    let br = m.brain.as_ref().unwrap();
    assert!(matches!(br.get(Mem::LikedNoteblockPosition), Some(MemVal::Global(g)) if g.pos == [3, 64, 0]));
    assert!(matches!(br.get(Mem::LikedNoteblockCooldownTicks), Some(MemVal::Int(600))));
    assert!(allay::can_receive(&m, [3, 64, 0]) && !allay::can_receive(&m, [5, 64, 0]));
    // a note block played next to an allay in the level reaches it
    cmd(&mut s, "setblock 4 64 0 minecraft:note_block");
    let m2 = s.new_mob(Kind::Allay, [0.5, 65.0, 0.5], 0.0);
    let id = s.add_mob(m2);
    s.game_event(Ge::NoteBlockPlay, [4.5, 64.5, 0.5], None, None);
    for _ in 0..8 { tick(&mut s); }
    assert!(s.ents.get(id).and_then(|a| a.brain.as_ref()).map_or(false, |b| b.has(Mem::LikedNoteblockPosition)));
}

/// Dancing to a jukebox, duplication with an amethyst shard (both on the 6000-tick cooldown, the copy persistent), the dance ends when the
/// jukebox goes.
#[test]
fn u12fam_allay_dances_and_duplicates() {
    let mut s = world();
    cmd(&mut s, "setblock 2 64 0 minecraft:jukebox");
    let m = s.new_mob(Kind::Allay, [0.5, 65.0, 0.5], 0.0);
    let id = s.add_mob(m);
    s.allay_jukebox([2, 64, 0], true);
    assert!(allay::dancing(s.ents.get(id).unwrap()));
    s.players[0].inv[36] = Some(crate::serve::items::Item::new("amethyst_shard", 2));
    let mut m = s.ents.get(id).unwrap().clone();
    assert!(s.allay_interact(0, &mut m, 36));
    assert!(!allay::can_duplicate(&m) && sv(&m).dup_cooldown == allay::DUPLICATION_COOLDOWN);
    assert_eq!(s.ents.live().filter(|a| a.kind == Kind::Allay).count(), 2);
    assert!(s.ents.live().any(|a| a.kind == Kind::Allay && a.persistent && !allay::can_duplicate(a)));
    assert!(!s.allay_interact(0, &mut m, 36) || m.equip[0].is_some());
    cmd(&mut s, "setblock 2 64 0 minecraft:air");
    for _ in 0..21 { tick(&mut s); }
    assert!(!allay::dancing(s.ents.get(id).unwrap()));
}

/// A scripted fight: a player the warden is angry at (100) becomes the roar target, the warden roars (pose 11) for 84 ticks, then the
/// player is the attack target (FIGHT) and the sonic boom hurts the player within 15.
#[test]
fn u12fam_warden_roars_then_fights() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 6.5];
    let mut m = s.new_mob(Kind::Warden, [0.5, 64.0, 0.5], 0.0);
    let e = s.players[0].eid;
    // finalizeSpawn's DIG_COOLDOWN (else DIG comes before FIGHT once the roar target is gone)
    m.brain.as_deref_mut().unwrap().put_expiry(Mem::DigCooldown, MemVal::Unit, 1200);
    s.warden_anger(&mut m, e, 100);
    let w = s.add_mob(m);
    let mut roared = None;
    for t in 0..10 { tick(&mut s); if s.ents.get(w).map_or(false, |m| warden::pose(m) == warden::ROARING) { roared = Some(t); break; } }
    assert!(roared.is_some());
    let mut fight = None;
    for t in 0..100 { tick(&mut s); if s.ents.get(w).and_then(|m| m.brain.as_ref()).map_or(false, |b| b.get_entity(Mem::AttackTarget) == Some(e) && b.is_active(Act::Fight)) { fight = Some(t); break; } }
    assert!(fight.map_or(false, |t| (80..=86).contains(&t)), "{:?}", fight);
    assert_eq!(warden::pose(s.ents.get(w).unwrap()), warden::STANDING);
    let hp = s.players[0].hp;
    for _ in 0..300 { tick(&mut s); s.players[0].pos = [0.5, 64.0, 6.5]; if s.players[0].hp < hp { break; } }
    assert!(s.players[0].hp < hp);
}
