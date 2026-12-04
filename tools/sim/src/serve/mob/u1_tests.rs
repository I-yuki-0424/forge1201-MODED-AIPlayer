//! Unit U1's checks against vanilla 1.21.1 (zombie and skeleton variants, witch, thrown potions, experience). Every name carries u1fam.
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::super::tests::{cmd, q};
use super::potion::{self, Potion};
use super::tests::flat;
use super::undead::{self, G1};
use super::xp::{orb_value, PXp};
use super::*;

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn orbs_total(s: &Server) -> i32 { s.ents.thrown.orbs.iter().filter(|o| !o.removed).map(|o| o.value * o.count).sum() }
fn kinds(s: &Server, k: Kind) -> Vec<i32> { s.ents.live().filter(|m| m.kind == k).map(|m| m.id).collect() }

/// Potions: the 46 of BuiltInRegistries.POTION in order (healing is id 24), strong turtle master's two effects, PotionContents.getColor
/// (harming's colour made opaque; none: -13083194), a stack's potion_contents read back.
#[test]
fn u1fam_potion_registry_and_colours() {
    assert_eq!(potion::POTIONS.len(), 46);
    assert_eq!(Potion::by_name("healing").unwrap().id(), 24);
    assert_eq!(Potion::by_name("minecraft:infested").unwrap().id(), 45);
    assert_eq!(Potion::by_name("strong_turtle_master").unwrap().effects, &[(Eff::Slowness, 400, 5), (Eff::Resistance, 400, 3)]);
    assert!(Potion::by_name("strong_harming").unwrap().has_instant() && !Potion::by_name("poison").unwrap().has_instant());
    assert_eq!(potion::color(&[Inst::new(Eff::InstantDamage, 1, 0)]), (0xFF << 24) | 11101546);
    assert_eq!(potion::color(&[]), -13083194);
    let it = potion::stack("splash_potion", "long_poison");
    assert_eq!(potion::of_item(&it).map(|p| p.name), Some("long_poison"));
    let mut t = Item::new("tipped_arrow", 1); t.c.extra.push(("potion_contents".into(), "{potion: \"minecraft:slowness\"}".into()));
    assert_eq!(potion::of_item(&t).map(|p| p.name), Some("slowness"));
    assert_eq!(potion::map_duration(-1, |x| x / 4), -1);
}

/// ExperienceOrb.getExperienceValue's sizes, Player.getXpNeededForNextLevel and giveExperiencePoints (1007 points: level 26 and 10 of 92).
#[test]
fn u1fam_orb_values_and_player_levels() {
    assert_eq!([1, 2, 3, 6, 7, 16, 17, 36, 37, 72, 73, 148, 149, 306, 307, 616, 617, 1236, 1237, 2476, 2477, 9999].map(orb_value),
        [1, 1, 3, 3, 7, 7, 17, 17, 37, 37, 73, 73, 149, 149, 307, 307, 617, 617, 1237, 1237, 2477, 2477]);
    let mut x = PXp::default();
    assert_eq!(x.needed(), 7);
    x.give_points(7);
    assert_eq!((x.level, x.progress, x.total), (1, 0.0, 7));
    let mut y = PXp::default();
    y.give_points(1007);
    assert_eq!(y.level, 26);
    assert!((y.progress - 10.0 / 92.0).abs() < 1e-3, "{}", y.progress);
    y.level = 30; assert_eq!(y.needed(), 112); y.level = 15; assert_eq!(y.needed(), 37);
}

/// ExperienceOrb.award splits 50 into 37, 7, 3, 3 (merging into an orb of the same value only when the ids line up): the value is all there.
#[test]
fn u1fam_award_splits_into_orbs() {
    let mut s = world();
    s.award_xp([5.5, 64.0, 5.5], 50);
    assert_eq!(orbs_total(&s), 50);
    let mut v: Vec<i32> = s.ents.thrown.orbs.iter().map(|o| o.value).collect(); v.sort();
    assert!(v == vec![3, 3, 7, 37] || v == vec![3, 7, 37], "{:?}", v);
    // the orbs fall, land and stay
    for _ in 0..40 { tick(&mut s); }
    assert!(s.ents.thrown.orbs.iter().all(|o| o.pos[1] >= 64.0 && o.pos[1] < 64.5), "{:?}", s.ents.thrown.orbs.iter().map(|o| o.pos).collect::<Vec<_>>());
}

/// A zombie killed by a player drops Monster's 5 experience (no equipment); a baby zombie 12 (x 2.5); a cow 1 to 3; a kill no player
/// had a part in drops nothing.
#[test]
fn u1fam_death_experience() {
    let mut s = world();
    let pid = s.players[0].eid;
    for (k, baby, lo, hi) in [(Kind::Zombie, false, 5, 5), (Kind::Zombie, true, 12, 12), (Kind::Cow, false, 1, 3)] {
        s.ents.thrown.orbs.clear();
        let id = spawn::summon(&mut s, k, [8.5, 64.0, 8.5]);
        let mut m = s.ents.get(id).unwrap().clone();
        m.equip = Default::default();
        s.set_baby(&mut m, baby);
        let src = Src { ty: "player_attack", attacker: Some(pid), direct: Some(pid), pos: None, direct_vel: None };
        m.hp = 1.0;
        assert!(s.mob_hurt(&mut m, 5.0, src));
        let t = orbs_total(&s);
        assert!((lo..=hi).contains(&t), "{:?} {} {}", k, baby, t);
    }
    s.ents.thrown.orbs.clear();
    let id = spawn::summon(&mut s, Kind::Zombie, [8.5, 64.0, 8.5]);
    let mut m = s.ents.get(id).unwrap().clone();
    s.mob_hurt(&mut m, 100.0, Src::env("generic"));
    assert_eq!(orbs_total(&s), 0);
}

/// ExperienceOrb.playerTouch: an orb at the player is taken (2-tick delay between orbs), the points given, set_experience sent.
#[test]
fn u1fam_player_picks_up_orbs() {
    let mut s = world();
    let p = s.players[0].pos;
    s.add_orb(p, 7);
    s.add_orb(p, 3);
    let mut sent = false;
    for _ in 0..6 { let r = q(&mut s, r#"{"op":"tick"}"#); sent |= r.get("out").arr().iter().any(|x| x.at(1).s() == "experience" && x.at(2).get("totalExperience").i() > 0); }
    let x = *s.pxp(0);
    assert_eq!(x.total, 10);
    assert_eq!(x.level, 1);
    assert!(s.ents.thrown.orbs.is_empty());
    assert!(sent);
}

/// Mending: an orb repairs a damaged Mending item in hand 2 durability per point before any points are given.
#[test]
fn u1fam_mending_repairs_first() {
    let mut s = world();
    let mut it = Item::new("iron_pickaxe", 1); it.c.damage = 10; it.c.ench.push(("mending".into(), 1));
    s.players[0].inv[36] = Some(it);
    let p = s.players[0].pos;
    s.add_orb(p, 7);
    for _ in 0..3 { tick(&mut s); }
    assert_eq!(s.players[0].inv[36].as_ref().unwrap().c.damage, 0);
    // 7 points: 10 damage repaired by 5 points (j = 14, k = 10, l = 7 - 10 x 7 / 14 = 2), the 2 left as experience
    assert_eq!(s.pxp(0).total, 2);
}

/// Zombie.tick's conversion: a husk at the end of its 300 ticks becomes a zombie with its equipment (level event 1041); a skeleton in powder
/// snow for 140 ticks starts its stray conversion and becomes a stray 300 ticks later (Skeleton.tick).
#[test]
fn u1fam_husk_and_skeleton_conversions() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Husk, [4.5, 64.0, 4.5]);
    if let Some(m) = s.ents.get_mut(id) { m.own.converting = true; m.own.conversion = 0; m.equip[5] = Some(Item::new("iron_helmet", 1)); }
    tick(&mut s);
    assert!(s.ents.get(id).is_none());
    let z = kinds(&s, Kind::Zombie);
    assert_eq!(z.len(), 1);
    assert_eq!(s.ents.get(z[0]).unwrap().equip[5].as_ref().map(|i| i.id.as_str()), Some("iron_helmet"));
    assert!(s.ents.get(z[0]).unwrap().a.kb_res.has("random_spawn_bonus"));

    let mut s = world();
    cmd(&mut s, "setblock 2 64 2 minecraft:powder_snow");
    let mut m = s.new_mob(Kind::Skeleton, [2.5, 64.0, 2.5], 0.0);
    for _ in 0..140 { assert!(!s.u1_tick(&mut m)); }
    assert!(m.und.as_ref().unwrap().freeze);
    let mut converted = false;
    for _ in 0..302 { if s.u1_tick(&mut m) { converted = true; break; } }
    assert!(converted && m.removed);
    assert_eq!(kinds(&s, Kind::Stray).len(), 1);
}

/// Zombie.killedEntity on hard: the villager a zombie's hit kills becomes a zombie villager with its profession, level, xp and offers;
/// ZombieVillager's cure: a golden apple under weakness starts it (strength, the apple used), and at its end a villager with the same data
/// and nausea takes its place.
#[test]
fn u1fam_zombie_villager_both_ways() {
    let mut s = world();
    s.difficulty = 3;
    let vid = spawn::summon(&mut s, Kind::Villager, [2.5, 64.0, 2.5]);
    if let Some(v) = s.ents.get_mut(vid) { v.hp = 1.0; if let Some(d) = v.vil.as_mut() { d.prof = villager::Prof::Librarian; d.level = 2; d.xp = 15; } }
    let mut z = s.new_mob(Kind::Zombie, [1.5, 64.0, 2.5], 0.0);
    let l = s.liv(vid).unwrap();
    assert!(s.do_hurt_target(&mut z, &l));
    assert!(s.ents.get(vid).map_or(true, |v| v.removed));
    let zv = kinds(&s, Kind::ZombieVillager);
    assert_eq!(zv.len(), 1);
    let d = undead::zv_data(s.ents.get(zv[0]).unwrap()).unwrap();
    assert_eq!((d.prof, d.level, d.xp), (villager::Prof::Librarian, 2, 15));
    // not far-despawnable once it has traded
    assert!(!undead::remove_when_far(s.ents.get(zv[0]).unwrap()));

    // the cure
    let zid = zv[0];
    { let i = s.ents.ix[&zid]; let mut m = s.ents.mobs[i].take().unwrap(); s.mob_add_effect(&mut m, Inst::new(Eff::Weakness, 600, 0)); s.ents.mobs[i] = Some(m); }
    s.players[0].inv[36] = Some(Item::new("golden_apple", 2));
    s.interact_entity(0, zid, 0);
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1));
    let m = s.ents.get(zid).unwrap();
    assert!(m.und.as_ref().unwrap().zv_converting && (3600..=6000).contains(&m.und.as_ref().unwrap().zv_time));
    assert!(m.fx.has(Eff::Strength) && !m.fx.has(Eff::Weakness));
    if let Some(m) = s.ents.get_mut(zid) { if let Some(u) = m.und.as_mut() { u.zv_time = 1; } }
    tick(&mut s);
    assert!(s.ents.get(zid).is_none());
    let v = kinds(&s, Kind::Villager);
    assert_eq!(v.len(), 1);
    let vm = s.ents.get(v[0]).unwrap();
    assert_eq!(vm.vil.as_ref().map(|d| (d.prof, d.level, d.xp)), Some((villager::Prof::Librarian, 2, 15)));
    assert!(vm.fx.has(Eff::Nausea));
}

/// On normal difficulty the zombie's random decides (nextBoolean: half the kills); on easy a killed villager stays dead.
#[test]
fn u1fam_easy_kills_stay_villagers() {
    let mut s = world();
    s.difficulty = 1;
    let vid = spawn::summon(&mut s, Kind::Villager, [3.5, 64.0, 3.5]);
    if let Some(v) = s.ents.get_mut(vid) { v.hp = 1.0; }
    let mut z = s.new_mob(Kind::Husk, [2.5, 64.0, 3.5], 0.0);
    let l = s.liv(vid).unwrap();
    s.do_hurt_target(&mut z, &l);
    assert!(kinds(&s, Kind::ZombieVillager).is_empty());
    // the husk's bare-handed hit: hunger for 140 x the effective difficulty
    let mut s = world();
    let mut h = s.new_mob(Kind::Husk, [0.5, 64.0, 1.5], 0.0);
    let p = s.player_liv(0);
    assert!(s.do_hurt_target(&mut h, &p));
    let (eff, _) = s.local_difficulty();
    assert_eq!(s.players[0].fx.get(Eff::Hunger).map(|i| i.dur), Some(140 * eff as i32));
}

/// The skeleton variants: a wither skeleton spawns with a stone sword, attack damage 4 and the melee goal, and its hit withers; a stray's
/// arrow carries slowness 600, a bogged's poison 100 (its bow goal at interval 70 on normal), a wither skeleton's arrow burns.
#[test]
fn u1fam_skeleton_variants() {
    let mut s = world();
    let w = spawn::summon(&mut s, Kind::WitherSkeleton, [4.5, 64.0, 4.5]);
    let m = s.ents.get(w).unwrap();
    assert_eq!(m.equip[0].as_ref().map(|i| i.id.as_str()), Some("stone_sword"));
    assert_eq!(m.a.damage.base, 4.0);
    assert!(m.goals.list.iter().any(|g| matches!(g.g, goals::G::Melee { skeleton: true, .. })) && !m.goals.list.iter().any(|g| matches!(g.g, goals::G::Bow { .. })));
    let mut wm = m.clone();
    let p = s.player_liv(0);
    assert!(s.do_hurt_target(&mut wm, &p));
    assert_eq!(s.players[0].fx.get(Eff::Wither).map(|i| i.dur), Some(200));
    for (k, want) in [(Kind::Stray, Some((Eff::Slowness, 600))), (Kind::Bogged, Some((Eff::Poison, 100))), (Kind::WitherSkeleton, None)] {
        let mut m = s.new_mob(k, [6.5, 64.0, 6.5], 0.0);
        s.perform_ranged_attack(&mut m, &p, 1.0);
        let a = s.ents.arrows.last().unwrap();
        assert_eq!(a.fx.first().map(|i| (i.eff, i.dur)), want);
        assert_eq!(a.fire > 0, k == Kind::WitherSkeleton);
    }
    let b = spawn::summon(&mut s, Kind::Bogged, [2.5, 64.0, 6.5]);
    let bm = s.ents.get(b).unwrap();
    assert!(bm.goals.list.iter().any(|g| matches!(g.g, goals::G::Bow { interval: 70, .. })));
    assert_eq!((undead::bow_interval(Kind::Bogged, 3), undead::bow_interval(Kind::Stray, 3), undead::bow_interval(Kind::Skeleton, 2)), (50, 20, 40));
}

/// Drowned.finalizeSpawn: only a trident or a fishing rod in hand (no armour roll), the nautilus shell a guaranteed drop, never door
/// breaking; Drowned's targets keep okTarget; ZombifiedPiglin gets its golden sword and no reinforcement chance.
#[test]
fn u1fam_drowned_and_piglin_spawn() {
    let mut s = world();
    let (mut tri, mut rod) = (0, 0);
    for i in 0..200 {
        let id = spawn::summon(&mut s, Kind::Drowned, [(i % 10) as f64 + 0.5, 64.0, (i / 10) as f64 + 0.5]);
        let m = s.ents.get(id).unwrap();
        assert!(m.equip[2..6].iter().all(|e| e.is_none()));
        match m.equip[0].as_ref().map(|i| i.id.as_str()) { Some("trident") => tri += 1, Some("fishing_rod") => rod += 1, None => {}, x => panic!("{:?}", x) }
        if let Some(sh) = &m.equip[1] { assert_eq!(sh.id, "nautilus_shell"); assert!(m.drop_chance[1] > 1.0); }
        assert!(!m.own.break_doors);
        assert_eq!(m.malus[blocks::Pt::Water as usize], Some(0.0));
    }
    assert!(tri + rod > 5 && tri + rod < 50, "{} {}", tri, rod);
    let id = spawn::summon(&mut s, Kind::ZombifiedPiglin, [0.5, 64.0, 0.5]);
    let m = s.ents.get(id).unwrap();
    assert_eq!(m.equip[0].as_ref().map(|i| i.id.as_str()), Some("golden_sword"));
    assert_eq!(m.a.reinforce.base, 0.0);
    assert!(m.kind.fire_immune() && !undead::sun_sensitive(m.kind));
}

/// The witch: drinking fire resistance when burning (32 ticks with -0.25 speed, the effect at the end), the 0.15 of magic damage and nothing
/// of its own, the potion it throws by the target's state (slowness from 8 away, poison against a healthy target near).
#[test]
fn u1fam_witch_drinks_and_throws() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Witch, [4.5, 64.0, 4.5], 0.0);
    m.fire = 200;
    let mut n = 0;
    while !m.und.as_ref().unwrap().drinking { s.witch_ai_step(&mut m); n += 1; assert!(n < 10000); }
    assert_eq!(m.equip[0].as_ref().and_then(potion::of_item).map(|p| p.name), Some("fire_resistance"));
    assert!(m.a.speed.has("drinking"));
    for _ in 0..33 { s.witch_ai_step(&mut m); }
    assert!(m.fx.has(Eff::FireResistance) && m.equip[0].is_none() && !m.a.speed.has("drinking"));
    assert_eq!(witch::magic_absorb(&m, &Src::env("magic"), 10.0), 10.0 * 0.15);
    let own = Src { ty: "indirect_magic", attacker: Some(m.id), direct: None, pos: None, direct_vel: None };
    assert_eq!(witch::magic_absorb(&m, &own, 10.0), 0.0);
    assert_eq!(witch::magic_absorb(&m, &Src::env("generic"), 10.0), 10.0);
    // throwing: the player 10 away gets slowness, 3 away poison
    let p = s.players[0].pos;
    for (dx, want) in [(10.0, "slowness"), (3.0, "poison")] {
        let mut w = s.new_mob(Kind::Witch, [p[0] + dx, 64.0, p[2]], 0.0);
        let l = s.player_liv(0);
        s.witch_throw(&mut w, &l, 1.0);
        assert_eq!(s.ents.thrown.potions.last().unwrap().potion, want);
    }
}

/// ThrownPotion.applySplash: a harming potion that hits the player directly hurts 6 (6 << 0, factor 1); a healing one at an undead
/// harms it; a splash of poison scales the duration by the distance (1 - d / 4).
#[test]
fn u1fam_splash_potions() {
    let mut s = world();
    let p = s.players[0].pos;
    let mut t = s.new_thrown(None, [p[0], p[1] + 2.5, p[2]], "harming", false);
    t.vel = [0.0, -0.5, 0.0];
    s.add_thrown(t);
    for _ in 0..10 { tick(&mut s); if s.ents.thrown.potions.is_empty() { break; } }
    assert!(s.ents.thrown.potions.is_empty());
    assert_eq!(s.players[0].hp, 14.0);
    // a husk (undead, no sun burning) about 2.2 away from a healing splash: int((1 - d / 4) x 6 + 0.5) = 3 of harm
    let zid = spawn::summon(&mut s, Kind::Husk, [p[0] + 2.0, 64.0, p[2]]);
    let hp0 = s.ents.get(zid).unwrap().hp;
    let mut t = s.new_thrown(None, [p[0], 64.2, p[2] + 1.0], "healing", false);
    t.vel = [0.0, -0.5, 0.0];
    s.players[0].pos[2] += 30.0;
    s.add_thrown(t);
    for _ in 0..3 { tick(&mut s); }
    let hp1 = s.ents.get(zid).map_or(0.0, |m| m.hp);
    assert!((2.0..=4.0).contains(&(hp0 - hp1)), "{} {}", hp0, hp1);
}

/// AreaEffectCloud from a lingering potion: radius 3 waiting 10 ticks, then every 5 ticks the player inside gets a quarter of the duration
/// (regeneration 900 / 4) and the radius loses 0.5 per use; the radius shrinks by 3 / 600 a tick.
#[test]
fn u1fam_lingering_cloud() {
    let mut s = world();
    let p = s.players[0].pos;
    let mut t = s.new_thrown(None, [p[0], p[1] + 1.0, p[2] + 0.4], "regeneration", true);
    t.vel = [0.0, -0.5, 0.0];
    s.add_thrown(t);
    let mut got = None;
    for _ in 0..40 {
        tick(&mut s);
        if got.is_none() { if let Some(i) = s.players[0].fx.get(Eff::Regeneration) { got = Some(i.dur); } }
    }
    assert_eq!(s.ents.thrown.clouds.len(), 1);
    let c = &s.ents.thrown.clouds[0];
    assert!(got.map_or(false, |d| d <= 225 && d > 200), "{:?}", got);
    // 3 - 0.5 for each of the two uses (cloud ticks 10 and 30: the reapplication delay of 20) - 30 ticks of 3 / 600
    assert!(c.radius < 1.95 && c.radius > 1.75, "{}", c.radius);
}

/// The player's potions: drinking swiftness takes 32 ticks and leaves a glass bottle; a thrown splash potion leaves the hand.
#[test]
fn u1fam_player_drinks_and_throws() {
    let mut s = world();
    s.players[0].inv[36] = Some(potion::stack("potion", "swiftness"));
    s.use_item(0, 0);
    for _ in 0..31 { tick(&mut s); assert!(!s.players[0].fx.has(Eff::Speed)); }
    for _ in 0..2 { tick(&mut s); }
    assert_eq!(s.players[0].fx.get(Eff::Speed).map(|i| i.amp), Some(0));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.id.as_str()), Some("glass_bottle"));
    s.players[0].inv[36] = Some(potion::stack("splash_potion", "weakness"));
    s.use_item(0, 0);
    assert!(s.players[0].inv[36].is_none());
    assert_eq!(s.ents.thrown.potions.len(), 1);
    assert_eq!(s.ents.thrown.potions[0].potion, "weakness");
}

/// Mining diamond ore drops 3-7 experience (UniformInt on the level's random); stone none.
#[test]
fn u1fam_ore_experience() {
    let mut s = world();
    s.block_experience([3, 63, 3], "diamond_ore", &None);
    let t = orbs_total(&s);
    assert!((3..=7).contains(&t), "{}", t);
    s.ents.thrown.orbs.clear();
    s.block_experience([3, 63, 3], "stone", &None);
    let mut silk = Item::new("diamond_pickaxe", 1); silk.c.ench.push(("silk_touch".into(), 1));
    s.block_experience([3, 63, 3], "deepslate_emerald_ore", &Some(silk));
    assert_eq!(orbs_total(&s), 0);
}

/// The family's class rules: a zombie alerts husks, drowned and zombie villagers but not zombified piglins; a drowned ignores a drowned's
/// damage and a witch a raider's; the burning and despawn rules; the drowned's IN_WATER placement and its goals.
#[test]
fn u1fam_class_rules_and_goals() {
    assert!(undead::alert_class(Kind::Zombie, Some(Kind::Husk)) && undead::alert_class(Kind::Zombie, Some(Kind::Drowned)) && !undead::alert_class(Kind::Zombie, Some(Kind::ZombifiedPiglin)));
    assert!(!undead::alert_class(Kind::Husk, Some(Kind::Zombie)) && undead::alert_class(Kind::ZombifiedPiglin, Some(Kind::ZombifiedPiglin)));
    assert!(undead::ignores_damage_from(Kind::Drowned, Some(Kind::Drowned)) && undead::ignores_damage_from(Kind::Witch, Some(Kind::Pillager)) && !undead::ignores_damage_from(Kind::Zombie, Some(Kind::Zombie)));
    assert!(!undead::sun_sensitive(Kind::Husk) && undead::sun_sensitive(Kind::Drowned) && undead::sun_sensitive(Kind::Stray));
    let mut s = world();
    cmd(&mut s, "fill 0 60 0 3 63 3 minecraft:water");
    assert_eq!(undead::placement(&s, Kind::Drowned, [1, 62, 1]), Some(true));
    assert_eq!(undead::placement(&s, Kind::Drowned, [1, 64, 1]), Some(false));
    assert_eq!(undead::placement(&s, Kind::Husk, [1, 64, 1]), None);
    let m = s.new_mob(Kind::Drowned, [1.5, 61.0, 1.5], 0.0);
    assert!(m.goals.list.iter().any(|g| matches!(g.g, goals::G::U1(G1::Ranged { trident: true, min: 40, .. }))));
    assert!(m.targets.list.iter().any(|g| matches!(g.g, goals::G::U1(G1::DrownedTarget { .. }))));
    let w = s.new_mob(Kind::Witch, [1.5, 64.0, 1.5], 0.0);
    assert!(w.goals.list.iter().any(|g| matches!(g.g, goals::G::U1(G1::Ranged { trident: false, min: 60, max: 60, .. })) && g.prio == 2));
    for k in [Kind::Husk, Kind::Drowned, Kind::ZombieVillager, Kind::ZombifiedPiglin, Kind::Stray, Kind::WitherSkeleton, Kind::Bogged, Kind::Witch] { assert!(k.implemented() && Kind::of(k.name()).is_some()); }
}

/// ZombifiedPiglin: hurt by a player it turns on it, gets angry (400-780 ticks) and the attacking speed bonus, and alerts another zombified
/// piglin nearby that has no target.
#[test]
fn u1fam_zombified_piglin_anger() {
    let mut s = world();
    let pid = s.players[0].eid;
    let a = spawn::summon(&mut s, Kind::ZombifiedPiglin, [3.5, 64.0, 0.5]);
    let b = spawn::summon(&mut s, Kind::ZombifiedPiglin, [6.5, 64.0, 0.5]);
    let src = Src { ty: "player_attack", attacker: Some(pid), direct: Some(pid), pos: Some(s.players[0].pos), direct_vel: None };
    // HurtByTargetGoal's timestamp starts at 0: a hit at tick count 0 goes unanswered (as vanilla), so let them live a few ticks first
    for _ in 0..5 { tick(&mut s); }
    s.hurt_mob_id(a, 1.0, src);
    for _ in 0..200 {
        s.players[0].hp = 20.0;
        tick(&mut s);
        if s.ents.get(b).map_or(false, |m| m.target == Some(pid)) && s.ents.get(a).map_or(false, |m| m.target == Some(pid) && m.own.anger_time > 0) { break; }
    }
    // customServerAiStep adds the speed bonus before updatePersistentAnger: it shows the tick after the anger starts
    s.players[0].hp = 20.0;
    tick(&mut s);
    let ma = s.ents.get(a).unwrap();
    assert_eq!(ma.target, Some(pid));
    assert!(ma.own.anger_time > 0 && ma.own.anger_time <= 780);
    assert!(ma.a.speed.has("attacking"));
    assert_eq!(s.ents.get(b).unwrap().target, Some(pid));
}
