//! Unit U4's checks of the illagers and raids against vanilla 1.21.1 (Raider, Pillager, Vindicator, Evoker, Illusioner, Vex, Ravager, Raid).
use super::super::super::effect::{Eff, Inst};
use super::super::super::tests::{cmd, q};
use super::super::tests::flat;
use super::super::*;
use super::raid::{num_groups, Raid, RAIDER_TYPES};
use super::*;

fn tick(s: &mut Server, n: usize) { for _ in 0..n { q(s, r#"{"op":"tick"}"#); } }
fn add(s: &mut Server, k: Kind, x: f64, z: f64) -> i32 { let mut m = s.new_mob(k, [x, 64.0, z], 0.0); m.ground = true; s.add_mob(m) }
fn prios(sel: &super::super::goals::Sel) -> Vec<i32> { sel.list.iter().map(|w| w.prio).collect() }
/// A bed with its only ticket taken: an occupied village POI (golem.rs tests' village_bed).
fn village_bed(s: &mut Server, head: [i32; 3]) {
    for (q, part) in [(head, "head"), ([head[0], head[1], head[2] + 1], "foot")] {
        let pr: Vec<(String, String)> = [("facing", "north"), ("part", part), ("occupied", "false")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let st = s.d.state_of("red_bed", &pr).expect("bed");
        s.s.set(q[0], q[1], q[2], st);
    }
    if !s.s.rt.poi.exists(head, &|_| true) { s.s.rt.poi.add(head, crate::poi::PoiType::Home); }
    assert_eq!(s.s.rt.poi.take(&|_| true, |_, p| p == head, head, 1), Some(head));
}

/// Raid.getNumGroups, Raid.RaiderType's table, getEnchantOdds and the new raid's state (300-tick countdown, active, ongoing).
#[test]
fn raid_tables_match_vanilla_u4fam() {
    assert_eq!((num_groups(0), num_groups(1), num_groups(2), num_groups(3)), (0, 3, 5, 7));
    assert_eq!(RAIDER_TYPES.map(|r| r.0), [Kind::Vindicator, Kind::Evoker, Kind::Pillager, Kind::Witch, Kind::Ravager]);
    assert_eq!(RAIDER_TYPES[2].1, [0, 4, 3, 3, 4, 4, 4, 2]);
    assert_eq!(RAIDER_TYPES[4].1, [0, 0, 0, 1, 0, 1, 0, 2]);
    let mut r = Raid::new(1, [0, 64, 0], 2, crate::jrand::JRandom::new(1));
    assert_eq!((r.cooldown, r.active, r.num_groups, r.status, r.started), (300, true, 5, raid::St::Ongoing, false));
    let odds: Vec<f32> = (1..=5).map(|o| { r.omen = o; r.enchant_odds() }).collect();
    assert_eq!(odds, vec![0.0, 0.1, 0.25, 0.5, 0.75]);
    // the bonus wave of raid omen level > 1: one wave more
    r.omen = 1; r.groups_spawned = 5; assert!(!r.has_more_waves());
    r.omen = 2; assert!(r.has_more_waves());
    r.groups_spawned = 6; assert!(!r.has_more_waves());
}
/// Raid.getLeaderBannerInstance: a white banner with eight pattern layers, the captain is a patrol leader wearing it.
#[test]
fn the_ominous_banner_marks_a_captain_u4fam() {
    let b = ominous_banner();
    assert_eq!(b.id, "white_banner");
    assert!(b.c.extra.iter().any(|e| e.0 == "banner_patterns" && e.1.matches("pattern:").count() == 8));
    assert!(is_ominous_banner(&Some(b.clone())) && !is_ominous_banner(&Some(Item::new("white_banner", 1))) && !is_ominous_banner(&None));
    assert!(can_be_leader(Kind::Pillager) && can_be_leader(Kind::Evoker) && !can_be_leader(Kind::Ravager) && !can_be_leader(Kind::Witch));
    let mut s = flat(3);
    let mut m = s.new_mob(Kind::Vindicator, [0.5, 64.0, 0.5], 0.0);
    assert!(!is_captain(&m));
    m.ill.as_mut().unwrap().patrol_leader = true; m.equip[5] = Some(b);
    assert!(is_captain(&m));
}
/// Pillager / Vindicator / Illusioner / Vex finalizeSpawn: the crossbow, the iron axe (not in a raid), the bow, the iron sword that never
/// drops; createAttributes.
#[test]
fn summoned_illagers_hold_their_weapons_u4fam() {
    let mut s = flat(3);
    let id = |s: &mut Server, k: Kind| spawn::summon(s, k, [2.5, 64.0, 2.5]);
    let p = id(&mut s, Kind::Pillager); let v = id(&mut s, Kind::Vindicator); let i = id(&mut s, Kind::Illusioner); let x = id(&mut s, Kind::Vex); let e = id(&mut s, Kind::Evoker);
    let held = |s: &Server, id: i32| s.ents.get(id).unwrap().equip[0].as_ref().map(|i| i.id.clone());
    assert_eq!((held(&s, p), held(&s, v), held(&s, i), held(&s, x), held(&s, e)), (Some("crossbow".into()), Some("iron_axe".into()), Some("bow".into()), Some("iron_sword".into()), None));
    assert_eq!(s.ents.get(x).unwrap().drop_chance[0], 0.0);
    let m = s.ents.get(p).unwrap();
    assert_eq!((m.max_hp(), m.a.speed.base, m.a.follow.base, m.a.damage.base), (24.0, 0.35f32 as f64, 32.0, 5.0));
    let r = s.new_mob(Kind::Ravager, [0.0; 3], 0.0);
    assert_eq!((r.max_hp(), r.a.kb_res.base, r.a.attack_kb.base, r.a.damage.base), (100.0, 0.75, 1.5, 12.0));
    // Raider.finalizeSpawn: canJoinRaid except a naturally spawned witch
    assert!(s.ents.get(p).unwrap().ill.as_ref().unwrap().can_join);
    let mut w = s.new_mob(Kind::Witch, [0.0; 3], 0.0); let mut g = None; s.finalize_spawn(&mut w, "natural", &mut g);
    assert!(!w.ill.as_ref().unwrap().can_join);
}
/// registerGoals: PatrollingMonster's LongDistancePatrolGoal (4) and Raider's four goals (1, 3, 4, 5) come first, then the kind's own.
#[test]
fn goal_lists_follow_register_goals_u4fam() {
    let mut s = flat(3);
    let p = s.new_mob(Kind::Pillager, [0.0; 3], 0.0);
    assert_eq!((prios(&p.goals), prios(&p.targets)), (vec![4, 1, 3, 4, 5, 0, 2, 3, 8, 9, 10], vec![1, 2, 3, 3]));
    let v = s.new_mob(Kind::Vindicator, [0.0; 3], 0.0);
    assert_eq!((prios(&v.goals), prios(&v.targets)), (vec![4, 1, 3, 4, 5, 0, 1, 3, 4, 8, 9, 10], vec![1, 2, 3, 3, 4]));
    let e = s.new_mob(Kind::Evoker, [0.0; 3], 0.0);
    assert_eq!(prios(&e.goals), vec![4, 1, 3, 4, 5, 0, 1, 2, 4, 5, 6, 8, 9, 10]);
    let r = s.new_mob(Kind::Ravager, [0.0; 3], 0.0);
    assert_eq!((prios(&r.goals), prios(&r.targets)), (vec![4, 1, 3, 4, 5, 0, 4, 5, 6, 10], vec![2, 3, 4, 4]));
    let x = s.new_mob(Kind::Vex, [0.0; 3], 0.0);
    assert_eq!((prios(&x.goals), prios(&x.targets)), (vec![0, 4, 8, 9, 10], vec![1, 2, 3]));
    // the witch is a Raider too: its targets are HurtBy, NearestHealableRaider, NearestAttackableWitch
    let w = s.new_mob(Kind::Witch, [0.0; 3], 0.0);
    assert_eq!((prios(&w.goals)[..5].to_vec(), prios(&w.targets)), (vec![4, 1, 3, 4, 5], vec![1, 2, 3]));
}
/// xpReward (Evoker 10, Vex 3, Ravager 20), HurtByTargetGoal(Raider.class), AbstractIllager.canAttack (no baby villagers).
#[test]
fn rewards_and_target_rules_u4fam() {
    assert_eq!((xp_reward(Kind::Evoker), xp_reward(Kind::Vex), xp_reward(Kind::Ravager), xp_reward(Kind::Pillager)), (Some(10), Some(3), Some(20), None));
    let mut s = flat(3);
    let mut e = s.new_mob(Kind::Evoker, [0.0; 3], 0.0);
    assert_eq!(s.mob_xp_reward(&mut e), 10);
    assert!(ignores_damage_from(Kind::Pillager, Some(Kind::Vindicator)) && ignores_damage_from(Kind::Ravager, Some(Kind::Witch)) && ignores_damage_from(Kind::Vex, Some(Kind::Evoker)));
    assert!(!ignores_damage_from(Kind::Pillager, Some(Kind::Zombie)) && !ignores_damage_from(Kind::Pillager, None));
    let mut baby = s.new_mob(Kind::Villager, [0.0; 3], 0.0); baby.baby = true;
    let adult = s.new_mob(Kind::Villager, [0.0; 3], 0.0);
    assert!(!can_attack(&e, &baby.liv()) && can_attack(&e, &adult.liv()));
    assert!(raider(Kind::Witch) && raider(Kind::Ravager) && !raider(Kind::Vex) && idles_fast(Kind::Vex));
}
/// RangedCrossbowAttackGoal: the pillager charges (IS_CHARGING_CROSSBOW, 25 ticks), waits, shoots an arrow it owns; the crossbow takes 1
/// damage and is empty again.
#[test]
fn a_pillager_charges_and_shoots_its_crossbow_u4fam() {
    let mut s = flat(3);
    let p = spawn::summon(&mut s, Kind::Pillager, [6.5, 64.0, 0.5]);
    let mut charged = false; let mut shot = false;
    for _ in 0..200 {
        tick(&mut s, 1);
        let m = s.ents.get(p).unwrap();
        charged |= m.ill.as_ref().unwrap().charging;
        if s.ents.arrows.iter().any(|a| a.owner == Some(p)) { shot = true; break; }
    }
    assert!(charged && shot, "charged {} shot {}", charged, shot);
    let m = s.ents.get(p).unwrap();
    let it = m.equip[0].as_ref().unwrap();
    assert_eq!((it.id.as_str(), it.c.damage), ("crossbow", 1));
    assert!(!it.c.extra.iter().any(|e| e.0 == "charged_projectiles"));
}
/// Ravager.aiStep: the stun ends in a 20-tick roar; at 10 left the roar hurts every non-ravager within 4 for 6 (mob attack).
#[test]
fn a_stunned_ravager_roars_u4fam() {
    let mut s = flat(3);
    cmd(&mut s, "gamemode creative A");
    let r = add(&mut s, Kind::Ravager, 5.5, 5.5);
    let c = add(&mut s, Kind::Cow, 7.5, 5.5);
    s.ents.get_mut(r).unwrap().ill.as_mut().unwrap().stun = 1;
    tick(&mut s, 1);
    assert_eq!(s.ents.get(r).unwrap().ill.as_ref().unwrap().roar, 20);
    assert!(immobile(s.ents.get(r).unwrap()));
    tick(&mut s, 10);
    assert_eq!(s.ents.get(c).unwrap().hp, 4.0);
    assert_eq!(s.ents.get(r).unwrap().ill.as_ref().unwrap().roar, 10);
}
/// EvokerAttackSpellGoal close up: a circle of 5 and one of 8 fangs; each bites at warmup -8 for 6 magic; they go 22 ticks later.
#[test]
fn evoker_fangs_bite_once_u4fam() {
    let mut s = flat(3);
    cmd(&mut s, "gamemode creative A");
    let z = add(&mut s, Kind::Cow, 5.5, 3.5);
    let mut e = s.new_mob(Kind::Evoker, [5.5, 64.0, 5.5], 0.0);
    e.target = Some(z);
    spell::perform(&mut s, &mut e, 2);
    assert_eq!(s.ents.ill.fangs.len(), 13);
    tick(&mut s, 12);
    assert_eq!(s.ents.get(z).unwrap().hp, 4.0);
    tick(&mut s, 30);
    assert!(s.ents.ill.fangs.is_empty());
}
/// Vex.tick: a vex whose limited life runs out takes 1 starve damage every 20 ticks.
#[test]
fn a_vex_starves_when_its_life_ends_u4fam() {
    let mut s = flat(3);
    cmd(&mut s, "gamemode creative A");
    let x = add(&mut s, Kind::Vex, 3.5, 3.5);
    s.ents.get_mut(x).unwrap().ill.as_mut().unwrap().life = Some(2);
    tick(&mut s, 3);
    assert_eq!(s.ents.get(x).unwrap().hp, 13.0);
    assert_eq!(s.ents.get(x).unwrap().ill.as_ref().unwrap().life, Some(19));
}
/// BadOmenMobEffect: in a village a player's bad omen turns into raid omen (600 ticks, same level) at its position.
#[test]
fn bad_omen_becomes_raid_omen_in_a_village_u4fam() {
    let mut s = flat(3);
    village_bed(&mut s, [3, 64, 3]);
    s.player_add_effect(0, Inst::new(Eff::BadOmen, 1000, 1));
    tick(&mut s, 2);
    assert!(!s.players[0].fx.has(Eff::BadOmen));
    assert_eq!(s.players[0].fx.get(Eff::RaidOmen).map(|i| i.amp), Some(1));
    let eid = s.players[0].eid;
    assert_eq!(s.ents.ill.omen_pos.get(&eid), Some(&[0, 64, 0]));
    // outside a village nothing happens
    let mut t = flat(3);
    t.player_add_effect(0, Inst::new(Eff::BadOmen, 1000, 0));
    tick(&mut t, 2);
    assert!(t.players[0].fx.has(Eff::BadOmen) && !t.players[0].fx.has(Eff::RaidOmen));
}
/// RaidOmenMobEffect's last tick starts a raid at the village POIs' centre; after the 300-tick countdown the first wave spawns around it
/// (normal: 4 pillagers and the bonus rolls), led by a captain with the ominous banner, every raider in the raid.
#[test]
fn a_raid_starts_and_spawns_its_first_wave_u4fam() {
    let mut s = flat(12);
    cmd(&mut s, "gamemode creative A");
    village_bed(&mut s, [3, 64, 3]);
    let eid = s.players[0].eid;
    s.player_add_effect(0, Inst::new(Eff::RaidOmen, 3, 0));
    s.ents.ill.omen_pos.insert(eid, [0, 64, 0]);
    tick(&mut s, 4);
    assert_eq!(s.ents.ill.raids.len(), 1);
    let (&rid, r) = s.ents.ill.raids.iter().next().unwrap();
    assert_eq!((r.center, r.omen, r.groups_spawned), ([3, 64, 3], 1, 0));
    tick(&mut s, 300);
    let r = &s.ents.ill.raids[&rid];
    assert_eq!(r.groups_spawned, 1);
    let ids: Vec<i32> = r.groups[&1].clone();
    assert!(ids.len() >= 4, "{:?}", ids);
    let kinds: Vec<Kind> = ids.iter().map(|i| s.ents.get(*i).unwrap().kind).collect();
    assert_eq!(kinds.iter().filter(|k| **k == Kind::Pillager).count() >= 4, true, "{:?}", kinds);
    assert!(kinds.iter().all(|k| matches!(k, Kind::Pillager | Kind::Vindicator)), "{:?}", kinds);
    for i in &ids { assert_eq!(s.ents.get(*i).unwrap().ill.as_ref().unwrap().raid, Some(rid)); }
    let leader = r.leaders[&1];
    assert!(is_captain(s.ents.get(leader).unwrap()));
    // the raiders spawned 64 or more blocks from the centre
    let m = s.ents.get(ids[0]).unwrap();
    assert!(crate::poi::dist_sqr(m.cell(), [3, 64, 3]) > 50.0 * 50.0);
}
/// PatrolSpawner: from day 5 in daylight a patrol appears 24 to 47 blocks from the player on each axis: a leader with the ominous banner
/// and a patrol target, the others patrolling with it.
#[test]
fn a_patrol_spawns_away_from_villages_u4fam() {
    let mut s = flat(8);
    s.day = 5 * 24000 + 1000;
    let mut n = 0;
    for _ in 0..200 { s.ents.ill.patrol_next = 1; n = s.patrol_tick(); if n > 0 { break; } }
    assert!(n > 0);
    let ps: Vec<&Mob> = s.ents.live().filter(|m| m.kind == Kind::Pillager).collect();
    assert!(!ps.is_empty() && ps.len() as i32 <= n);
    assert!(ps.iter().all(|m| m.ill.as_ref().unwrap().patrolling));
    let lead = ps[0];
    assert!(is_captain(lead) && lead.ill.as_ref().unwrap().patrol_target.is_some());
    let (dx, dz) = (lead.pos[0].abs(), lead.pos[2].abs());
    assert!((24.0..=48.0).contains(&dx) && (24.0..=48.0).contains(&dz), "{:?}", lead.pos);
    // never before day 5
    let mut t = flat(8);
    for _ in 0..50 { t.ents.ill.patrol_next = 1; assert_eq!(t.patrol_tick(), 0); }
}
/// Raider.aiStep: a raider in a village with a raid joins it on a game time multiple of 20; Raider.die by a player makes the player a hero
/// of the village and takes the raider out of the raid.
#[test]
fn a_raider_joins_the_raid_and_its_killer_becomes_a_hero_u4fam() {
    let mut s = flat(3);
    cmd(&mut s, "gamemode creative A");
    village_bed(&mut s, [3, 64, 3]);
    let rid = s.create_or_extend_raid(0, [0, 64, 0]).unwrap();
    let p = spawn::summon(&mut s, Kind::Pillager, [4.5, 64.0, 6.5]);
    tick(&mut s, 21);
    assert_eq!(s.ents.get(p).unwrap().ill.as_ref().unwrap().raid, Some(rid));
    assert!(s.ents.ill.raids[&rid].groups.values().any(|v| v.contains(&p)));
    let eid = s.players[0].eid;
    let src = Src { ty: "player_attack", attacker: Some(eid), direct: Some(eid), pos: None, direct_vel: None };
    s.hurt_mob_id(p, 100.0, src);
    let r = &s.ents.ill.raids[&rid];
    assert!(r.heroes.contains(&eid) && r.alive() == 0);
}
/// Raids.load and Raider.readAdditionalSaveData: a saved raid comes back with its state; a saved raider with RaidId rejoins its wave and,
/// as a patrol leader, leads it again.
#[test]
fn saved_raids_and_raiders_load_u4fam() {
    use crate::nbt::N;
    let c = |v: Vec<(&str, N)>| N::Comp(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect());
    let mut s = flat(3);
    let raid = c(vec![("Id", N::Int(7)), ("Started", N::Byte(1)), ("Active", N::Byte(1)), ("TicksActive", N::Long(900)), ("BadOmenLevel", N::Int(2)), ("GroupsSpawned", N::Int(1)),
        ("PreRaidTicks", N::Int(300)), ("PostRaidTicks", N::Int(0)), ("TotalHealth", N::Float(96.0)), ("NumGroups", N::Int(5)), ("Status", N::Str("ongoing".into())),
        ("CX", N::Int(3)), ("CY", N::Int(64)), ("CZ", N::Int(3))]);
    s.load_raids(&c(vec![("data", c(vec![("NextAvailableID", N::Int(7)), ("Tick", N::Int(1234)), ("Raids", N::List(vec![raid]))]))]));
    let r = &s.ents.ill.raids[&7];
    assert_eq!((r.center, r.omen, r.groups_spawned, r.total_health, r.ticks_active, s.ents.ill.next_id), ([3, 64, 3], 2, 1, 96.0, 900, 7));
    let p = c(vec![("id", N::Str("minecraft:pillager".into())), ("Pos", N::List(vec![N::Double(4.5), N::Double(64.0), N::Double(4.5)])), ("Wave", N::Int(1)), ("CanJoinRaid", N::Byte(1)),
        ("PatrolLeader", N::Byte(1)), ("Patrolling", N::Byte(0)), ("RaidId", N::Int(7)), ("patrol_target", N::Ints(vec![10, 64, 10]))]);
    let id = s.load_entity(&p).unwrap();
    let m = s.ents.get(id).unwrap();
    let i = m.ill.as_ref().unwrap();
    assert_eq!((i.raid, i.wave, i.can_join, i.patrol_target), (Some(7), 1, true, Some([10, 64, 10])));
    assert!(is_captain(m));
    let r = &s.ents.ill.raids[&7];
    assert_eq!((r.groups[&1].clone(), r.leaders[&1], r.total_health), (vec![id], id, 96.0));
    let v = c(vec![("id", N::Str("minecraft:vex".into())), ("Pos", N::List(vec![N::Double(1.5), N::Double(65.0), N::Double(1.5)])), ("LifeTicks", N::Int(55)), ("BoundX", N::Int(1)), ("BoundY", N::Int(65)), ("BoundZ", N::Int(2))]);
    let vid = s.load_entity(&v).unwrap();
    let vi = s.ents.get(vid).unwrap().ill.as_ref().unwrap();
    assert_eq!((vi.life, vi.bound), (Some(55), Some([1, 65, 2])));
}
/// OminousBottleItem.finishUsingItem: bad omen for 120000 ticks at the bottle's amplifier, no particles, the bottle used in survival.
#[test]
fn an_ominous_bottle_gives_bad_omen_u4fam() {
    let mut s = flat(3);
    let mut it = Item::new("ominous_bottle", 1);
    it.c.extra.push(("ominous_bottle_amplifier".into(), "2".into()));
    s.players[0].inv[36] = Some(it.clone());
    assert!(s.use_ominous(0, 36, &it) && s.finish_ominous(0, 36, &it));
    let b = s.players[0].fx.get(Eff::BadOmen).unwrap();
    assert_eq!((b.dur, b.amp, b.visible), (120000, 2, false));
    assert!(s.players[0].inv[36].is_none());
    assert!(!s.finish_ominous(0, 36, &Item::new("potion", 1)));
}
/// CarvedPumpkinBlock: a carved pumpkin on two snow blocks makes a snow golem at the bottom block (the blocks become air); SnowGolem.aiStep
/// leaves snow layers where it stands; shears take its pumpkin (a carved pumpkin item drops); its goals and its target (any Enemy).
#[test]
fn a_snow_golem_is_built_leaves_snow_and_is_sheared_u4fam() {
    let mut s = flat(3);
    cmd(&mut s, "setblock 4 64 4 minecraft:snow_block");
    cmd(&mut s, "setblock 4 65 4 minecraft:snow_block");
    cmd(&mut s, "setblock 4 66 4 minecraft:carved_pumpkin");
    tick(&mut s, 1);
    let g = s.ents.live().find(|m| m.kind == Kind::SnowGolem).map(|m| (m.id, m.pos)).expect("a snow golem");
    assert_eq!(g.1, [4.5, 64.05, 4.5]);
    assert_eq!((s.s.name(4, 65, 4), s.s.name(4, 66, 4)), ("air", "air"));
    tick(&mut s, 5);
    let p = s.ents.get(g.0).unwrap().cell();
    assert_eq!(s.s.name(p[0], p[1], p[2]), "snow");
    let m = s.ents.get(g.0).unwrap();
    assert!(snow::ready_for_shearing(m));
    assert_eq!((prios(&m.goals), prios(&m.targets), m.max_hp()), (vec![1, 2, 3, 4], vec![1], 4.0));
    let mut m = s.ents.get(g.0).unwrap().clone();
    s.snow_golem_shear(&mut m);
    assert!(!snow::ready_for_shearing(&m));
    assert!(s.ill_meta(&m, false).iter().any(|e| e.at(0).f() == 16.0 && e.at(2).f() == 0.0));
}
