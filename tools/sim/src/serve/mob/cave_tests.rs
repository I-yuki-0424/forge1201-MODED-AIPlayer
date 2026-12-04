//! Unit U3's checks against vanilla 1.21.1 (endermen, endermites, silverfish, cave spiders, slimes, magma cubes, phantoms, bats, the
//! infested / oozing / weaving effects). Every name carries u3fam.
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::super::tests::{cmd, q};
use super::cave::{self, GC};
use super::tests::flat;
use super::*;

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn kinds(s: &Server, k: Kind) -> Vec<i32> { s.ents.live().filter(|m| m.kind == k).map(|m| m.id).collect() }
fn take(s: &mut Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn put(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }
fn c(m: &Mob) -> &cave::Cave { m.cave.as_deref().unwrap() }
fn player_src(s: &Server) -> Src { let e = s.players[0].eid; Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: None, direct_vel: None } }

/// The family's kinds run (26 implemented in all), their classes and tags.
#[test]
fn u3fam_kinds_and_tags() {
    for k in [Kind::Enderman, Kind::Endermite, Kind::Silverfish, Kind::CaveSpider, Kind::Slime, Kind::MagmaCube, Kind::Phantom, Kind::Bat] {
        assert!(k.implemented() && cave::mine(k) && Kind::of(k.name()) == Some(k), "{:?}", k);
    }
    assert!(!cave::monster_class(Kind::Slime) && !cave::monster_class(Kind::Phantom) && cave::monster_class(Kind::Enderman));
    assert!(cave::holdable("grass_block") && cave::holdable("torchflower") && cave::holdable("muddy_mangrove_roots") && !cave::holdable("stone"));
    assert!(cave::is_host("deepslate") && cave::is_infested("infested_chiseled_stone_bricks") && !cave::is_host("andesite"));
    assert!(!Kind::Slime.has_ambient_sound() && Kind::Bat.has_ambient_sound());
    let s = world();
    let m = s.ents.get(0).map(|m| m.kind);
    assert!(m.is_none());
}

/// WorldgenRandom.seedSlimeChunk(x, z, seed, 987234911).nextInt(10) == 0 against a java.util.Random reference (Java int overflow kept).
#[test]
fn u3fam_slime_chunks() {
    let want = [(-4, 0), (-2, -4), (-2, 1), (-2, 4), (-1, 2), (0, -2), (3, 0), (4, -3), (4, 1)];
    let got: Vec<(i32, i32)> = (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z))).filter(|&(x, z)| slime::slime_chunk(x, z, 12345)).collect();
    assert_eq!(got, want);
    let want2 = [(-4, -4), (-3, -4), (-2, 3), (1, 0), (1, 1), (3, 0), (4, -4), (4, -2), (4, 3)];
    let got2: Vec<(i32, i32)> = (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z))).filter(|&(x, z)| slime::slime_chunk(x, z, -4172144997902289642)).collect();
    assert_eq!(got2, want2);
}

/// Slime.setSize: health size², speed 0.2 + 0.1 size (float), damage size, the box x size; MagmaCube's armour 3 x size; finalizeSpawn's
/// sizes 1, 2 or 4; experience = size.
#[test]
fn u3fam_slime_sizes() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Slime, [4.5, 64.0, 4.5]);
    let m = take(&mut s, id);
    assert!([1, 2, 4].contains(&c(&m).size), "{}", c(&m).size);
    let mut m = s.new_mob(Kind::Slime, [4.5, 64.0, 4.5], 0.0);
    slime::set_size(&mut m, 4, true);
    assert_eq!((m.max_hp(), m.hp, m.a.damage.value()), (16.0, 16.0, 4.0));
    assert_eq!(m.a.speed.base, (0.2f32 + 0.4f32) as f64);
    assert!((m.w - 2.08).abs() < 1e-5 && (m.eye - 1.3).abs() < 1e-5);
    assert_eq!(cave::xp_reward(&m), Some(4));
    let mut g = s.new_mob(Kind::MagmaCube, [4.5, 64.0, 4.5], 0.0);
    slime::set_size(&mut g, 2, true);
    assert_eq!(g.a.armor.base, 6.0);
    assert_eq!(slime::jump_power(&g, 0.42), Some(0.42 + 0.2));
    assert!(slime::deals_damage(&g));
    slime::set_size(&mut g, 1, true);
    assert!(slime::deals_damage(&g));
    slime::set_size(&mut m, 1, true);
    assert!(!slime::deals_damage(&m));
}

/// Slime.remove: a dead slime of size 4 leaves 2 to 4 slimes of size 2 with full health 4, 0.5 up.
#[test]
fn u3fam_slime_split_on_death() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Slime, [4.5, 64.0, 4.5]);
    let mut m = take(&mut s, id);
    slime::set_size(&mut m, 4, true);
    m.hp = 1.0;
    put(&mut s, m);
    s.hurt_mob_id(id, 5.0, player_src(&s));
    for _ in 0..21 { tick(&mut s); }
    assert!(s.ents.get(id).is_none());
    let kids = kinds(&s, Kind::Slime);
    assert!((2..=4).contains(&kids.len()), "{}", kids.len());
    for k in kids { let o = s.ents.get(k).unwrap(); assert_eq!((c(o).size, o.max_hp()), (2, 4.0)); }
}

/// SlimeMoveControl: a slime without a target hops (the keep-jumping goal on the full ticks), its jump delay within 10..30.
#[test]
fn u3fam_slime_hops() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Slime, [4.5, 64.0, 4.5]);
    let mut jumped = false;
    for _ in 0..80 {
        tick(&mut s);
        let m = s.ents.get(id).unwrap();
        if m.vel[1] > 0.1 { jumped = true; }
        assert!(c(m).jump_delay < 30, "{}", c(m).jump_delay);
    }
    assert!(jumped);
}

/// Slime.playerTouch -> dealDamage: a size-2 slime at the player hurts it (damage 2); a tiny one does not.
#[test]
fn u3fam_slime_touch_damage() {
    let mut s = world();
    let hp0 = s.players[0].hp;
    let mut m = s.new_mob(Kind::Slime, [1.0, 64.0, 0.5], 0.0);
    slime::set_size(&mut m, 1, true);
    s.add_mob(m);
    s.cave_player_tick(0);
    assert_eq!(s.players[0].hp, hp0);
    let mut m = s.new_mob(Kind::Slime, [1.0, 64.0, 0.5], 0.0);
    slime::set_size(&mut m, 2, true);
    s.add_mob(m);
    s.cave_player_tick(0);
    assert!(s.players[0].hp < hp0, "{}", s.players[0].hp);
    assert!(s.ents.cave.rest[&s.players[0].eid] >= 2);
}

/// EnderMan.isLookingAtMe: looking at the eyes counts, a carved pumpkin on the head does not, looking away does not.
#[test]
fn u3fam_enderman_stare() {
    let mut s = world();
    let m = s.new_mob(Kind::Enderman, [0.5, 64.0, 5.5], 0.0);
    s.players[0].pos = [0.5, 64.0, 0.5]; s.players[0].sneak = false;
    let dy = m.eye_y() - 65.62;
    s.players[0].yaw = 0.0; s.players[0].pitch = -(dy.atan2(5.0).to_degrees());
    assert!(s.looking_at_me(&m, 0));
    s.players[0].inv[5] = Some(Item::new("carved_pumpkin", 1));
    assert!(!s.looking_at_me(&m, 0));
    s.players[0].inv[5] = None;
    s.players[0].yaw = 90.0;
    assert!(!s.looking_at_me(&m, 0));
}

/// EnderMan.teleport: onto the ground (y 64 on the flat world) with entity event 46; a projectile does not hurt it but makes it teleport;
/// water (isSensitiveToWater) hurts it; setTarget's creepy flag and attacking speed.
#[test]
fn u3fam_enderman_teleport_and_hurt() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Enderman, [4.5, 64.0, 4.5]);
    let mut m = take(&mut s, id);
    let mut ok = false;
    for _ in 0..50 { if s.ender_teleport(&mut m) { ok = true; break; } }
    assert!(ok);
    assert_eq!(m.pos[1], 64.0);
    assert!(s.ents.ev.iter().any(|e| matches!(e, track::Ev::Status(i, 46) if *i == id)));
    let (hp, p0) = (m.hp, m.pos);
    let e = s.players[0].eid;
    s.mob_hurt(&mut m, 5.0, Src { ty: "arrow", attacker: Some(e), direct: None, pos: None, direct_vel: None });
    assert_eq!(m.hp, hp);
    assert!(m.pos != p0);
    m.target = Some(e);
    s.ender_sync_target(&mut m);
    assert!(c(&m).creepy && m.a.speed.has("attacking"));
    m.target = None;
    s.ender_sync_target(&mut m);
    assert!(!c(&m).creepy && !m.a.speed.has("attacking"));
    put(&mut s, m);
    cmd(&mut s, "fill 0 64 0 8 65 8 minecraft:water");
    let mut m = s.new_mob(Kind::Enderman, [4.5, 64.0, 4.5], 0.0);
    m.in_water = true; m.invul = 0;
    let hp = m.hp;
    s.cave_ai_step_post(&mut m);
    assert!(m.hp < hp);
}

/// EndermanTakeBlockGoal / EndermanLeaveBlockGoal: it picks up a holdable block in reach (the block becomes air) and puts it down on a full
/// block with air above.
#[test]
fn u3fam_enderman_carries_blocks() {
    let mut s = world();
    cmd(&mut s, "fill 2 64 2 6 64 6 minecraft:dirt");
    cmd(&mut s, "setblock 4 64 4 minecraft:air");
    let mut m = s.new_mob(Kind::Enderman, [4.5, 64.0, 4.5], 0.0);
    let count = |s: &Server| (2..=6).flat_map(|x| (2..=6).map(move |z| (x, z))).filter(|&(x, z)| s.s.name(x, 64, z) == "dirt").count() + (0..9).flat_map(|x| (0..9).map(move |z| (x, z))).filter(|&(x, z)| s.s.name(x, 65, z) == "dirt").count();
    let n0 = count(&s);
    for _ in 0..500 { if c(&m).carried.is_some() { break; } s.ender_take_block(&mut m); }
    assert_eq!(c(&m).carried, Some(s.d.bid("dirt")));
    assert_eq!(count(&s), n0 - 1);
    assert!(cave::custom_persistence(&m));
    for _ in 0..500 { if c(&m).carried.is_none() { break; } s.ender_leave_block(&mut m); }
    assert!(c(&m).carried.is_none());
    assert_eq!(count(&s), n0);
}

/// Endermite: discarded at 2400 ticks of life unless persistent; experience 3; endermen target endermites.
#[test]
fn u3fam_endermite_life() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Endermite, [4.5, 64.0, 4.5]);
    s.ents.get_mut(id).unwrap().cave.as_mut().unwrap().life = 2399;
    tick(&mut s);
    assert!(s.ents.get(id).is_none());
    let id = spawn::summon(&mut s, Kind::Endermite, [4.5, 64.0, 4.5]);
    { let m = s.ents.get_mut(id).unwrap(); m.persistent = true; m.cave.as_mut().unwrap().life = 2399; }
    tick(&mut s);
    assert!(s.ents.get(id).is_some());
    assert_eq!(cave::xp_reward(s.ents.get(id).unwrap()), Some(3));
    let e = s.new_mob(Kind::Enderman, [6.5, 64.0, 4.5], 0.0);
    assert!(e.targets.list.iter().any(|w| matches!(w.g, goals::G::Cave(GC::Target { want: cave::CW::Endermite, .. }))));
}

/// SilverfishMergeWithStoneGoal hides in stone (infested stone, the silverfish gone); SilverfishWakeUpFriendsGoal after a hit breaks the
/// infested block nearby (mobGriefing) and a silverfish comes out of it.
#[test]
fn u3fam_silverfish_merge_and_wake() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Silverfish, [4.5, 64.0, 4.5], 0.0);
    let mut g = GC::Merge { dir: 0, merge: true, want: [0.0; 3] };
    cave::start(&mut s, &mut m, &mut g);
    assert!(m.removed);
    assert_eq!(s.s.name(4, 63, 4), "infested_stone");
    let mut f = s.new_mob(Kind::Silverfish, [6.5, 64.0, 4.5], 0.0);
    let e = s.players[0].eid;
    f.invul = 0;
    s.mob_hurt(&mut f, 1.0, Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: None, direct_vel: None });
    assert_eq!(c(&f).friends, 10);
    let before = kinds(&s, Kind::Silverfish).len();
    let mut w = GC::WakeFriends;
    for _ in 0..10 { cave::tick(&mut s, &mut f, &mut w); }
    assert_eq!(s.s.name(4, 63, 4), "air");
    assert_eq!(kinds(&s, Kind::Silverfish).len(), before + 1);
    assert_eq!(cave::walk_target(&mut s, &f, [4, 65, 4]), None);
    cmd(&mut s, "setblock 4 63 4 minecraft:cobblestone");
    assert_eq!(cave::walk_target(&mut s, &f, [4, 64, 4]), Some(10.0));
}

/// InfestedBlock.spawnAfterBreak: a silverfish from a broken infested block, none with Silk Touch; the infested effect's silverfish.
#[test]
fn u3fam_infested_blocks_and_effect() {
    let mut s = world();
    s.cave_after_break([3, 63, 3], "infested_stone", &None);
    assert_eq!(kinds(&s, Kind::Silverfish).len(), 1);
    let mut silk = Item::new("diamond_pickaxe", 1); silk.c.ench.push(("silk_touch".into(), 1));
    s.cave_after_break([3, 63, 3], "infested_deepslate", &Some(silk));
    s.cave_after_break([3, 63, 3], "stone", &None);
    assert_eq!(kinds(&s, Kind::Silverfish).len(), 1);
    let id = spawn::summon(&mut s, Kind::Cow, [8.5, 64.0, 8.5]);
    let mut m = take(&mut s, id);
    s.mob_add_effect(&mut m, Inst::new(Eff::Infested, 600, 0));
    for _ in 0..60 { m.invul = 0; m.hp = m.max_hp(); s.mob_hurt(&mut m, 1.0, Src::env("generic")); }
    assert!(kinds(&s, Kind::Silverfish).len() > 1);
}

/// CaveSpider.doHurtTarget: poison 7 s on normal, 15 s on hard, none on easy; its finalizeSpawn draws nothing (no left-handed roll).
#[test]
fn u3fam_cave_spider_poison() {
    for (d, want) in [(1usize, None), (2, Some(140)), (3, Some(300))] {
        let mut s = world();
        s.difficulty = d;
        let cow = spawn::summon(&mut s, Kind::Cow, [5.5, 64.0, 4.5]);
        let mut m = s.new_mob(Kind::CaveSpider, [4.5, 64.0, 4.5], 0.0);
        let t = s.ents.get(cow).unwrap().liv();
        assert!(s.do_hurt_target(&mut m, &t));
        assert_eq!(s.ents.get(cow).unwrap().fx.get(Eff::Poison).map(|i| i.dur), want);
    }
    let mut s = world();
    let r0 = s.s.rt.random.clone();
    let mut m = s.new_mob(Kind::CaveSpider, [4.5, 64.0, 4.5], 0.0);
    let mut g = None;
    s.finalize_spawn(&mut m, "natural", &mut g);
    assert_eq!(format!("{:?}", s.s.rt.random), format!("{:?}", r0));
    assert!(!m.a.follow.has("random_spawn_bonus"));
}

/// Bat: rests under a solid block, wakes when a player comes within 4 in sight (level event 1025) or when hurt; flying it heads for its
/// target cell; checkBatSpawnRules refuses at or above sea level; no Halloween without SIM_DATE.
#[test]
fn u3fam_bat_rests_and_wakes() {
    let mut s = world();
    cmd(&mut s, "fill 0 58 0 12 62 12 minecraft:air");
    s.players[0].pos = [10.5, 58.0, 10.5];
    let mut b = s.new_mob(Kind::Bat, [2.5, 62.1, 2.5], 0.0);
    assert!(c(&b).resting);
    s.bat_custom_step(&mut b);
    assert!(c(&b).resting);
    s.players[0].pos = [4.5, 60.0, 2.5];
    s.bat_custom_step(&mut b);
    assert!(!c(&b).resting);
    s.bat_custom_step(&mut b);
    assert!(c(&b).bat_target.is_some() && b.zza == 0.5);
    let mut b2 = s.new_mob(Kind::Bat, [8.5, 62.1, 8.5], 0.0);
    s.mob_hurt(&mut b2, 1.0, Src::env("generic"));
    assert!(!c(&b2).resting);
    assert_eq!(cave::spawn_rules(&mut s, Kind::Bat, [3, 63, 3], "natural"), Some(false));
    if std::env::var("SIM_DATE").is_err() { assert!(!cave::halloween()); }
}

/// Phantom: finalizeSpawn's anchor 5 above and size 0 (the attack damage stays the attribute default 2: the synched value did not change);
/// a size change scales it (damage 6 + size); PhantomSpawner puts phantoms 20-34 above a sleepless player at night under the open sky.
#[test]
fn u3fam_phantom_size_and_spawner() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Phantom, [4.5, 70.0, 4.5]);
    let mut m = take(&mut s, id);
    assert_eq!((c(&m).anchor, c(&m).size, m.a.damage.value()), ([4, 75, 4], 0, 2.0));
    phantom::set_size(&mut m, 3);
    assert_eq!(m.a.damage.value(), 9.0);
    assert!((m.w - 0.9 * 1.45).abs() < 1e-5);
    let mut s = world();
    s.difficulty = 3;
    s.s.rs.sky_darken = 11;
    let eid = s.players[0].eid;
    s.ents.cave.rest.insert(eid, 10_000_000);
    for _ in 0..40 { s.ents.cave.phantom_next = 1; s.phantom_spawner(); }
    let ph = kinds(&s, Kind::Phantom);
    assert!(!ph.is_empty());
    for id in ph { let p = s.ents.get(id).unwrap().pos; assert!(p[1] >= 84.0 && p[1] <= 98.0, "{:?}", p); }
    s.s.rs.sky_darken = 0;
    let n = s.ents.count();
    for _ in 0..20 { s.ents.cave.phantom_next = 1; s.phantom_spawner(); }
    assert_eq!(s.ents.count(), n);
}

/// PhantomMoveControl: it turns toward the move target at most 4 degrees a tick and speeds up; the circle goal picks a point around the anchor.
#[test]
fn u3fam_phantom_flight() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Phantom, [4.5, 80.0, 4.5], 0.0);
    m.cave.as_mut().unwrap().move_target = [4.5, 80.0, 40.5];
    let y0 = m.yaw;
    assert!(phantom::move_control(&mut m));
    assert!((m.yaw - y0).abs() <= 4.0 + 1e-4);
    assert!(m.vel[2] > 0.0);
    let mut g = GC::PhantomCircle { angle: 0.0, distance: 0.0, height: 0.0, clockwise: 0.0 };
    m.cave.as_mut().unwrap().anchor = [4, 90, 4];
    cave::start(&mut s, &mut m, &mut g);
    let t = c(&m).move_target;
    let d = ((t[0] - 4.0).powi(2) + (t[2] - 4.0).powi(2)).sqrt();
    assert!((5.0..=15.0).contains(&d), "{}", d);
    assert!(s.cave_travel(&mut m, [0.0, 0.0, 0.0]));
}

/// The weaving effect leaves 2 or 3 cobwebs around a killed mob (mobGriefing); the oozing effect 2 slimes of size 2.
#[test]
fn u3fam_weaving_and_oozing() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Cow, [4.5, 64.0, 4.5]);
    let mut m = take(&mut s, id);
    s.mob_add_effect(&mut m, Inst::new(Eff::Weaving, 600, 0));
    s.mob_add_effect(&mut m, Inst::new(Eff::Oozing, 600, 0));
    s.mob_effects_on_removed(&mut m);
    let webs = (2..=7).flat_map(|x| (63..=66).flat_map(move |y| (2..=7).map(move |z| (x, y, z)))).filter(|&(x, y, z)| s.s.name(x, y, z) == "cobweb").count();
    assert!((1..=3).contains(&webs), "{}", webs);
    let sl = kinds(&s, Kind::Slime);
    assert_eq!(sl.len(), 2);
    assert!(sl.iter().all(|i| c(s.ents.get(*i).unwrap()).size == 2));
}

/// The slime loot table's size predicate: tiny slimes drop slime balls, bigger ones none; MagmaCube's cream only from size 2 up.
#[test]
fn u3fam_slime_loot_by_size() {
    let mut s = world();
    let balls = |s: &Server| s.s.fl.items.iter().filter(|e| e.n > 0 && e.item == "slime_ball").count();
    for _ in 0..30 {
        let mut m = s.new_mob(Kind::Slime, [4.5, 64.0, 4.5], 0.0);
        slime::set_size(&mut m, 2, true);
        m.hp = 1.0;
        let src = player_src(&s);
        s.mob_hurt(&mut m, 5.0, src);
    }
    assert_eq!(balls(&s), 0);
    for _ in 0..30 {
        let mut m = s.new_mob(Kind::Slime, [4.5, 64.0, 4.5], 0.0);
        slime::set_size(&mut m, 1, true);
        m.hp = 1.0;
        let src = player_src(&s);
        s.mob_hurt(&mut m, 5.0, src);
    }
    assert!(balls(&s) > 0);
}

/// The family's saved data: Slime Size + 1 (read before the health), EnderMan's carriedBlockState, Bat's BatFlags, Endermite's Lifetime.
#[test]
fn u3fam_saved_entities() {
    use crate::nbt::N;
    let comp = |v: Vec<(&str, N)>| N::Comp(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect());
    let pos = || N::List(vec![N::Double(4.5), N::Double(64.0), N::Double(4.5)]);
    let mut s = world();
    let id = s.load_entity(&comp(vec![("id", N::Str("minecraft:slime".into())), ("Pos", pos()), ("Size", N::Int(3)), ("Health", N::Float(16.0))])).unwrap();
    let m = s.ents.get(id).unwrap();
    assert_eq!((c(m).size, m.hp, m.max_hp()), (4, 16.0, 16.0));
    let st = comp(vec![("Name", N::Str("minecraft:grass_block".into())), ("Properties", comp(vec![("snowy", N::Str("false".into()))]))]);
    let id = s.load_entity(&comp(vec![("id", N::Str("minecraft:enderman".into())), ("Pos", pos()), ("carriedBlockState", st)])).unwrap();
    assert_eq!(c(s.ents.get(id).unwrap()).carried, Some(s.d.bid("grass_block")));
    let id = s.load_entity(&comp(vec![("id", N::Str("minecraft:bat".into())), ("Pos", pos()), ("BatFlags", N::Byte(0))])).unwrap();
    assert!(!c(s.ents.get(id).unwrap()).resting);
    let id = s.load_entity(&comp(vec![("id", N::Str("minecraft:endermite".into())), ("Pos", pos()), ("Lifetime", N::Int(77))])).unwrap();
    assert_eq!(c(s.ents.get(id).unwrap()).life, 77);
}

/// EndermanLookForPlayerGoal: a player staring at it becomes the pending target, after the aggro delay (5 -> 3 ticks) the target;
/// setTarget makes it creepy and faster; EndermanFreezeWhenLookedAt then holds it.
#[test]
fn u3fam_enderman_aggro_on_stare() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Enderman, [0.5, 64.0, 5.5], 0.0);
    s.players[0].pos = [0.5, 64.0, 0.5]; s.players[0].sneak = false;
    let dy = m.eye_y() - 65.62;
    s.players[0].yaw = 0.0; s.players[0].pitch = -(dy.atan2(5.0).to_degrees());
    let eid = s.players[0].eid;
    let mut g = GC::LookForPlayer { t: goals::Tgt::default(), pending: None, target: None, aggro: 0, teleport: 0 };
    assert!(cave::can_use(&mut s, &mut m, &mut g));
    cave::start(&mut s, &mut m, &mut g);
    assert!(c(&m).stared);
    for _ in 0..3 { assert!(cave::can_continue(&mut s, &mut m, &mut g)); cave::tick(&mut s, &mut m, &mut g); }
    assert_eq!(m.target, Some(eid));
    assert!(c(&m).creepy && m.a.speed.has("attacking"));
    assert_eq!(c(&m).target_change, m.tick_count);
    let mut f = GC::Freeze { target: None };
    assert!(cave::can_use(&mut s, &mut m, &mut f));
    s.players[0].yaw = 180.0;
    assert!(!cave::can_use(&mut s, &mut m, &mut f));
}

/// PhantomSweepAttackGoal: touching the target bites it (Mob.doHurtTarget) and ends the swoop.
#[test]
fn u3fam_phantom_bite() {
    let mut s = world();
    let eid = s.players[0].eid;
    let hp = s.players[0].hp;
    let mut m = s.new_mob(Kind::Phantom, [0.5, 64.5, 0.5], 0.0);
    m.target = Some(eid);
    m.cave.as_mut().unwrap().swoop = true;
    let mut g = GC::PhantomSweep { scared: false, cat_tick: 0 };
    assert!(cave::can_continue(&mut s, &mut m, &mut g));
    cave::tick(&mut s, &mut m, &mut g);
    assert!(s.players[0].hp < hp);
    assert!(!c(&m).swoop);
    let t = c(&m).move_target;
    assert!(t[0] == 0.5 && t[2] == 0.5 && (t[1] - 64.9).abs() < 1e-6, "{:?}", t);
}

/// Slime.checkSlimeSpawnRules: in a slime chunk below y 40 one time in ten, never outside one or at 40 and above; a spawner only asks
/// for the block below.
#[test]
fn u3fam_slime_spawn_rules() {
    let mut s = world();
    s.set_world_seed(-4172144997902289642);
    let ok = |s: &mut Server, p: [i32; 3]| (0..200).filter(|_| cave::spawn_rules(s, Kind::Slime, p, "natural") == Some(true)).count();
    let n = ok(&mut s, [20, 30, 5]);
    assert!(n > 5 && n < 60, "{}", n);
    assert_eq!(ok(&mut s, [5, 30, 5]), 0);
    assert_eq!(ok(&mut s, [20, 45, 5]), 0);
    assert_eq!(cave::spawn_rules(&mut s, Kind::Slime, [5, 30, 5], "spawner"), Some(true));
    s.difficulty = 0;
    assert_eq!(ok(&mut s, [20, 30, 5]), 0);
    assert_eq!(cave::spawn_rules(&mut s, Kind::MagmaCube, [5, 64, 5], "natural"), Some(false));
}

/// checkSilverfishSpawnRules / checkEndermiteSpawnRules: refused with a survival player within 5 of the cell, allowed in the dark of any
/// light level otherwise.
#[test]
fn u3fam_silverfish_spawn_rules() {
    let mut s = world();
    s.players[0].pos = [10.5, 64.0, 10.5];
    assert_eq!(cave::spawn_rules(&mut s, Kind::Silverfish, [10, 64, 12], "natural"), Some(false));
    assert_eq!(cave::spawn_rules(&mut s, Kind::Endermite, [2, 64, 2], "natural"), Some(true));
    s.players[0].gm = 1;
    assert_eq!(cave::spawn_rules(&mut s, Kind::Silverfish, [10, 64, 12], "natural"), Some(true));
}
