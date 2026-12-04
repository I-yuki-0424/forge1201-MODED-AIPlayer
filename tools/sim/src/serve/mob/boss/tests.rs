//! Unit U11's checks (FILTER u11fam): the wither and its skulls, the wind charges, the breeze.
use super::super::super::effect::{Eff, Inst};
use super::super::super::tests::{cmd, q};
use super::super::tests::flat;
use super::super::{Kind, Mob, Server, Src};
use super::wither::{self, can_destroy};
use super::{st, sv, Calc, ShotKind};

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn set(s: &mut Server, p: [i32; 3], n: &str) { let id = s.d.bid(n); s.s.set(p[0], p[1], p[2], id); }
/// The T of soul sand along x at z, its bottom at (x, 64, z), and the three skulls on top (the middle one last when `all`).
fn build_t(s: &mut Server, x: i32, z: i32, base: &str, all: bool) {
    s.s.rt.on = false;
    set(s, [x, 64, z], base);
    for dx in -1..=1 { set(s, [x + dx, 65, z], base); }
    for dx in [-1, 1] { set(s, [x + dx, 66, z], "wither_skeleton_skull"); }
    if all { set(s, [x, 66, z], "wither_skeleton_skull"); }
}
/// A wither past its charge-up at `p` (not in the level).
fn ready(s: &mut Server, p: [f64; 3]) -> Mob { let mut m = s.new_mob(Kind::Wither, p, 0.0); wither::set_inv(&mut m, 0); m.invul = 0; m }

/// The kind's builder and attribute values (EntityType.WITHER, WitherBoss.createAttributes), xp 50, the goals' priorities.
#[test]
fn u11fam_wither_kind_and_attributes() {
    let mut s = world();
    assert!(Kind::Wither.implemented() && Kind::Wither.fire_immune() && Kind::Wither.undead() && Kind::Wither.monster());
    assert_eq!(Kind::Wither.dims(), (0.9, 3.5, 3.5 * 0.85));
    let m = s.new_mob(Kind::Wither, [0.5, 64.0, 0.5], 0.0);
    assert_eq!((m.max_hp(), m.a.armor.value(), m.a.follow.value()), (300.0, 4.0, 40.0));
    assert_eq!((m.a.speed.value() as f32, m.a.fly.value() as f32), (0.6, 0.6));
    assert_eq!(super::xp_reward(Kind::Wither), Some(50));
    assert_eq!(m.goals.list.iter().map(|w| w.prio).collect::<Vec<_>>(), vec![0, 2, 5, 6, 7]);
    assert_eq!(m.targets.list.iter().map(|w| w.prio).collect::<Vec<_>>(), vec![1, 2]);
}

/// WitherSkullBlock.checkSpawn: the full T with the third skull makes a wither at the bottom block + (0.5, 0.55, 0.5), the nine cells
/// cleared, 220 ticks invulnerable with a third of its health; facing 90 for a T along x (forwards on the z axis), 0 along z.
#[test]
fn u11fam_wither_summoned_by_the_pattern() {
    let mut s = world();
    build_t(&mut s, 4, 0, "soul_sand", true);
    s.s.rt.on = true;
    let id = s.wither_check_spawn([4, 66, 0]).expect("a wither");
    for x in 3..=5 { for y in 64..=66 { assert_eq!(s.s.name(x, y, 0), "air", "{} {}", x, y); } }
    let m = s.ents.get(id).unwrap();
    assert_eq!((m.kind, m.pos, m.yaw, m.body), (Kind::Wither, [4.5, 64.55, 0.5], 90.0, 90.0));
    assert_eq!((sv(m).inv, m.hp), (220, 100.0));
    // soul soil along z: the forwards axis is x, yaw 0
    s.s.rt.on = false;
    set(&mut s, [-4, 64, 0], "soul_soil");
    for dz in -1..=1 { set(&mut s, [-4, 65, dz], "soul_soil"); set(&mut s, [-4, 66, dz], "wither_skeleton_skull"); }
    s.s.rt.on = true;
    let id = s.wither_check_spawn([-4, 66, 1]).expect("a second wither");
    let m = s.ents.get(id).unwrap();
    assert_eq!((m.pos, m.yaw), ([-3.5, 64.55, 0.5], 0.0));
}

/// No wither on peaceful, from an incomplete T, with a block in a lower corner, or from a plain skeleton skull.
#[test]
fn u11fam_wither_not_summoned() {
    let mut s = world();
    build_t(&mut s, 4, 0, "soul_sand", false);
    s.s.rt.on = true;
    assert_eq!(s.wither_check_spawn([3, 66, 0]), None);
    s.s.rt.on = false; set(&mut s, [4, 66, 0], "skeleton_skull"); s.s.rt.on = true;
    assert_eq!(s.wither_check_spawn([4, 66, 0]), None);
    s.s.rt.on = false; set(&mut s, [4, 66, 0], "wither_skeleton_skull"); set(&mut s, [3, 64, 0], "stone"); s.s.rt.on = true;
    assert_eq!(s.wither_check_spawn([4, 66, 0]), None);
    s.s.rt.on = false; set(&mut s, [3, 64, 0], "air"); s.s.rt.on = true;
    s.difficulty = 0;
    assert_eq!(s.wither_check_spawn([4, 66, 0]), None);
    s.difficulty = 1;
    assert!(s.wither_check_spawn([4, 66, 0]).is_some());
    assert_eq!(s.ents.count(), 1);
}

/// WitherBoss.hurt: nothing but BYPASSES_INVULNERABILITY while charging; drowning, a wither's and an undead attacker's hits refused; arrows
/// bounce off once powered (health at most half); a hit arms destroyBlocksTick 20 and adds 3 to the idle head counters.
#[test]
fn u11fam_wither_hurt_rules() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Wither, [0.5, 64.0, 0.5], 0.0);
    wither::make_invulnerable(&mut m);
    assert!(!s.mob_hurt(&mut m, 5.0, Src::env("generic")));
    let mut m = ready(&mut s, [0.5, 64.0, 0.5]);
    assert!(!s.mob_hurt(&mut m, 5.0, Src::env("drown")));
    let sk = s.new_mob(Kind::WitherSkeleton, [3.5, 64.0, 0.5], 0.0);
    let sk = s.add_mob(sk);
    assert!(!s.mob_hurt(&mut m, 5.0, Src { ty: "mob_attack", attacker: Some(sk), direct: Some(sk), pos: None, direct_vel: None }));
    assert!(s.mob_hurt(&mut m, 5.0, Src::env("generic")));
    assert_eq!((sv(&m).destroy_tick, sv(&m).idle_head), (20, [3, 3]));
    // powered: an arrow does nothing, anything else does
    m.set_hp(150.0); m.invul = 0;
    assert!(wither::powered(&m));
    let eid = s.players[0].eid;
    s.ents.arrows.clear();
    let shot = 77777;
    s.ents.arrows.push(super::super::arrow::Arrow { id: shot, pos: [0.5, 66.0, 0.5], vel: [0.0; 3], yaw: 0.0, pitch: 0.0, yaw_o: 0.0, pitch_o: 0.0, owner: Some(eid), left_owner: true,
        damage: 2.0, in_ground: false, last_state: None, life: 0, shake: 0, removed: false, rng: crate::jrand::JRandom::new(1), in_water: false, first: false, fire: 0,
        hit_ground_sent: false, fx: vec![], trident: false, dealt: false });
    assert!(!s.mob_hurt(&mut m, 5.0, Src { ty: "arrow", attacker: Some(eid), direct: Some(shot), pos: None, direct_vel: None }));
    assert!(s.mob_hurt(&mut m, 5.0, Src { ty: "player_attack", attacker: Some(eid), direct: Some(eid), pos: None, direct_vel: None }));
}

/// WitherBoss.addEffect refuses every effect (canBeAffected: wither).
#[test]
fn u11fam_wither_refuses_effects() {
    let mut s = world();
    let mut m = ready(&mut s, [0.5, 64.0, 0.5]);
    for e in [Eff::Wither, Eff::Slowness, Eff::Regeneration, Eff::Levitation] { assert!(!s.mob_add_effect(&mut m, Inst::new(e, 100, 0)), "{:?}", e); }
    assert!(m.fx.list.is_empty());
}

/// The charge-up through the server's ticks: the boss bar added, the invulnerable countdown with 10 healing every 10 ticks, then the
/// explosion of power 7 and global level event 1023.
#[test]
fn u11fam_wither_charge_up_ends_in_explosion() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 30.5];
    let mut m = s.new_mob(Kind::Wither, [0.5, 70.0, 0.5], 0.0);
    wither::make_invulnerable(&mut m);
    let id = s.add_mob(m);
    let mut bar = false; let mut boom = None; let mut ev = false;
    for t in 0..230 {
        let a = q(&mut s, r#"{"op":"tick"}"#);
        for p in a.get("out").arr() {
            match p.at(1).s() {
                "boss_bar" if p.at(2).get("action").i() == 0 => bar = true,
                "explosion" => { if boom.is_none() { boom = Some((t, p.at(2).get("radius").f())); } }
                "world_event" if p.at(2).get("effectId").i() == 1023 => ev = true,
                _ => {}
            }
        }
        if t == 100 { let m = s.ents.get(id).unwrap(); assert!(sv(m).inv > 0 && sv(m).inv < 220); }
    }
    let m = s.ents.get(id).unwrap();
    assert!(bar && ev);
    assert_eq!(boom.map(|b| b.1), Some(7.0));
    assert!(boom.map_or(false, |b| (215..=222).contains(&b.0)), "{:?}", boom);
    assert_eq!(sv(m).inv, 0);
    assert!(m.hp > 250.0, "{}", m.hp);
}

/// A skull shot at a player on normal: 8 wither_skull damage from the wither and Wither II for 10 seconds; the skull goes.
#[test]
fn u11fam_wither_skull_hits_and_withers() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 6.5];
    let m = ready(&mut s, [0.5, 64.0, 0.5]);
    let id = s.add_mob(m);
    let mut m = s.ents.get(id).unwrap().clone();
    let hp = s.players[0].hp;
    s.wither_shoot(&mut m, 0, [0.5, 65.0, 6.5], false);
    assert_eq!(s.shot_count(), 1);
    let b = s.ents.boss.shots[0].clone();
    assert_eq!((b.pos, b.kind, b.accel), ([0.5, 67.0, 0.5], ShotKind::Skull { dangerous: false }, 0.1));
    let mut n = 0;
    while s.shot_count() > 0 && n < 200 { s.tick_shots(); n += 1; }
    assert!(n < 200);
    assert!(s.players[0].hp < hp);
    assert_eq!(s.players[0].fx.get(Eff::Wither).map(|i| (i.dur, i.amp)), Some((200, 1)));
}

/// AbstractHurtingProjectile's motion: (v + normalize(v) x 0.1) x 0.95, a dangerous skull's inertia 0.73.
#[test]
fn u11fam_wither_skull_motion() {
    let mut s = world();
    for (dangerous, h) in [(false, 0.95f32 as f64), (true, 0.73f32 as f64)] {
        s.ents.boss.shots.clear();
        s.shoot_shot(ShotKind::Skull { dangerous }, None, [0.5, 100.0, 0.5], [0.1, 0.0, 0.0], 0.0, 0.0, 0.1);
        s.tick_shots();
        let b = &s.ents.boss.shots[0];
        assert_eq!(b.pos, [0.6, 100.0, 0.5]);
        assert_eq!(b.vel, [(0.1 + 0.1) * h, 0.0, 0.0]);
    }
}

/// The dangerous skull's EntityBasedExplosionDamageCalculator: at most 0.8 for every block but air and WITHER_IMMUNE.
#[test]
fn u11fam_wither_immune_and_dangerous_resistance() {
    assert!(can_destroy("obsidian") && can_destroy("stone") && !can_destroy("bedrock") && !can_destroy("air") && !can_destroy("end_portal_frame") && !can_destroy("reinforced_deepslate"));
    let c = Calc { dangerous_skull: true, ..Calc::default() };
    assert_eq!((c.resistance("obsidian", 1200.0), c.resistance("dirt", 0.5), c.resistance("bedrock", 3600000.0)), (0.8, 0.5, 3600000.0));
    assert_eq!(Calc::default().resistance("obsidian", 1200.0), 1200.0);
}

/// destroyBlocksTick: 20 ticks after a hit every block but WITHER_IMMUNE in x/z +-1, y 0..3 around the wither is destroyed (mobGriefing).
#[test]
fn u11fam_wither_breaks_blocks_when_hurt() {
    let mut s = world();
    s.s.rt.on = false;
    for x in -1..=1 { for z in -1..=1 { for y in 64..=67 { set(&mut s, [x, y, z], if x == 1 && z == 1 { "bedrock" } else { "obsidian" }); } } }
    s.s.rt.on = true;
    let mut m = ready(&mut s, [0.5, 64.0, 0.5]);
    assert!(s.mob_hurt(&mut m, 1.0, Src::env("generic")));
    for i in 0..20 {
        m.tick_count += 1; st(&mut m).next_head = [i32::MAX; 2];
        s.wither_custom_step(&mut m);
        if i < 19 { assert_eq!(s.s.name(0, 65, 0), "obsidian"); }
    }
    for y in 64..=67 { assert_eq!((s.s.name(0, y, 0), s.s.name(-1, y, 1), s.s.name(1, y, 1)), ("air", "air", "bedrock")); }
}

/// The side heads: with no head target the wither picks a random living non-undead within the box inflated 20, 8, 20 and shoots it
/// (40 + nextInt(20) ticks between shots); the main head's target follows the mob's.
#[test]
fn u11fam_wither_side_heads_target_and_shoot() {
    let mut s = world();
    let cow = s.new_mob(Kind::Cow, [6.5, 64.0, 0.5], 0.0);
    let cow = s.add_mob(cow);
    let zom = s.new_mob(Kind::Zombie, [-6.5, 64.0, 0.5], 0.0);
    s.add_mob(zom);
    s.players[0].pos = [0.5, 64.0, 60.5];
    let mut m = ready(&mut s, [0.5, 64.0, 0.5]);
    m.tick_count = 1;
    s.wither_custom_step(&mut m);
    assert_eq!(&sv(&m).alt[1..], &[cow, cow]);
    assert_eq!(s.shot_count(), 0);
    let mut shots = 0;
    for _ in 0..25 { m.tick_count += 1; s.wither_custom_step(&mut m); shots = s.shot_count(); if shots > 0 { break; } }
    assert!(shots > 0);
    m.target = Some(cow);
    s.wither_custom_step(&mut m);
    assert_eq!(sv(&m).alt[0], cow);
    let meta = wither::meta(&m, false);
    assert_eq!(meta.len(), 4);
}

/// The save data: Invul read back; the entity data 19 carries it.
#[test]
fn u11fam_wither_save_data() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Wither, [0.5, 64.0, 0.5], 0.0);
    let t = crate::nbt::N::Comp(vec![("Invul".into(), crate::nbt::N::Int(57))]);
    s.boss_read(&mut m, &t);
    assert_eq!(sv(&m).inv, 57);
    assert!(wither::meta(&m, true).iter().any(|e| e.at(0).i() == 19 && e.at(2).i() == 57));
}

// ---- wind charges ----

/// WindChargeItem.use: a WindCharge at the eyes flying at 1.5, one item used, then 10 ticks of cooldown.
#[test]
fn u11fam_wind_charge_item_throws() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 0.5]; s.players[0].pitch = 0.0; s.players[0].yaw = 0.0;
    let slot = 36 + s.players[0].held;
    s.players[0].inv[slot] = Some(crate::serve::items::Item::new("wind_charge", 3));
    let it = s.players[0].inv[slot].clone().unwrap();
    assert!(s.use_wind_charge(0, slot, &it));
    assert_eq!(s.shot_count(), 1);
    let b = s.ents.boss.shots[0].clone();
    assert_eq!((b.kind, b.pos[1], b.accel), (ShotKind::Wind { breeze: false, no_deflect: 5 }, s.players[0].eye()[1], 0.0));
    let v = (b.vel[0] * b.vel[0] + b.vel[1] * b.vel[1] + b.vel[2] * b.vel[2]).sqrt();
    assert!((v - 1.5).abs() < 0.1 && b.vel[2] > 1.4, "{:?}", b.vel);
    assert_eq!(s.players[0].inv[slot].as_ref().map(|i| i.n), Some(2));
    let it = s.players[0].inv[slot].clone().unwrap();
    assert!(s.use_wind_charge(0, slot, &it));
    assert_eq!((s.shot_count(), s.players[0].inv[slot].as_ref().map(|i| i.n)), (1, Some(2)));
}

/// AbstractWindCharge: no acceleration, inertia 1: the motion stays as shot; noDeflectTicks counts down.
#[test]
fn u11fam_wind_charge_flies_straight() {
    let mut s = world();
    s.shoot_shot(ShotKind::Wind { breeze: false, no_deflect: 5 }, None, [0.5, 100.0, 0.5], [0.5, 0.0, 0.0], 0.0, 0.0, 0.0);
    for _ in 0..3 { s.tick_shots(); }
    let b = &s.ents.boss.shots[0];
    assert_eq!((b.pos, b.vel, b.kind), ([2.0, 100.0, 0.5], [0.5, 0.0, 0.0], ShotKind::Wind { breeze: false, no_deflect: 2 }));
    assert_eq!(b.bb()[1], 100.0 - 0.15f32 as f64);
}

/// The burst's TRIGGER_BLOCK: a lever pulled, a button pressed, a wooden trapdoor and a fence gate opened, a candle put out; an iron
/// trapdoor stays; the blocks themselves stay.
#[test]
fn u11fam_wind_burst_triggers_blocks() {
    let mut s = world();
    for c in ["setblock 1 64 0 minecraft:lever[face=floor,facing=north]", "setblock -1 64 0 minecraft:oak_trapdoor[half=bottom,facing=north]",
        "setblock 0 64 1 minecraft:oak_fence_gate[facing=north]", "setblock 0 64 -1 minecraft:candle[lit=true]", "setblock 0 65 0 minecraft:iron_trapdoor[half=bottom,facing=north]",
        "setblock 1 64 1 minecraft:stone_button[face=floor,facing=north]"] { cmd(&mut s, c); }
    let c = Calc { breeze: true, ..super::wind::calc(None, true) };
    s.explode_with(None, [0.5, 64.5, 0.5], 3.0, super::super::boom::Interaction::Trigger, None, &c);
    let p = |s: &Server, x: i32, y: i32, z: i32, k: &str| crate::redstone::pr(&s.d, s.s.blk(x, y, z).unwrap_or(0), k).to_string();
    assert_eq!(p(&s, 1, 64, 0, "powered"), "true");
    assert_eq!(p(&s, -1, 64, 0, "open"), "true");
    assert_eq!(p(&s, 0, 64, 1, "open"), "true");
    assert_eq!(p(&s, 0, 64, -1, "lit"), "false");
    assert_eq!(p(&s, 0, 65, 0, "open"), "false");
    assert_eq!(p(&s, 1, 64, 1, "powered"), "true");
    // a breeze's burst with mobGriefing off triggers nothing
    cmd(&mut s, "gamerule mobGriefing false");
    s.explode_with(None, [0.5, 64.5, 0.5], 3.0, super::super::boom::Interaction::Trigger, None, &c);
    assert_eq!(p(&s, -1, 64, 0, "open"), "true");
    assert_eq!(p(&s, 1, 64, 0, "powered"), "true");
}

/// The burst pushes but does not hurt; bedrock and barriers are immune at 3600000.
#[test]
fn u11fam_wind_burst_knockback_only() {
    let mut s = world();
    let z = s.new_mob(Kind::Zombie, [2.0, 64.0, 0.5], 0.0);
    let id = s.add_mob(z);
    s.shoot_shot(ShotKind::Wind { breeze: false, no_deflect: 5 }, None, [0.5, 64.5, 0.5], [0.0; 3], 0.0, 0.0, 0.0);
    let b = s.ents.boss.shots[0].clone();
    s.wind_explode(&b, [0.5, 64.5, 0.5]);
    let z = s.ents.get(id).unwrap();
    assert_eq!(z.hp, z.max_hp());
    assert!(z.vel[0] > 0.1, "{:?}", z.vel);
    let c = super::wind::calc(Some(1.22), false);
    assert_eq!((c.resistance("bedrock", 3600000.0), c.resistance("barrier", 3600000.8), c.resistance("stone", 6.0), c.damages), (3600000.0, 3600000.0, 6.0, false));
}

/// WindChargedMobEffect.onMobRemoved: a killed mob with wind_charged bursts (power 3..5).
#[test]
fn u11fam_wind_charged_burst_on_death() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 10.5];
    let mut z = s.new_mob(Kind::Zombie, [0.5, 64.0, 0.5], 0.0);
    assert!(s.mob_add_effect(&mut z, Inst::new(Eff::WindCharged, 1000, 0)));
    let id = s.add_mob(z);
    assert!(s.hurt_mob_id(id, 1000.0, Src::env("generic_kill")));
    let mut r = None;
    for _ in 0..30 {
        let a = q(&mut s, r#"{"op":"tick"}"#);
        for p in a.get("out").arr() { if p.at(1).s() == "explosion" { r = Some(p.at(2).get("radius").f()); } }
    }
    let r = r.expect("a burst");
    assert!((3.0..=5.0).contains(&r), "{}", r);
}

// ---- the breeze ----

/// The breeze's attributes, xp, brain (default FIGHT), maluses and canAttackType (players and iron golems only).
#[test]
fn u11fam_breeze_kind_and_brain() {
    let mut s = world();
    assert!(Kind::Breeze.implemented());
    let m = s.new_mob(Kind::Breeze, [0.5, 64.0, 0.5], 0.0);
    assert_eq!((m.max_hp(), m.a.follow.value(), m.a.speed.value() as f32, m.a.damage.value()), (30.0, 24.0, 0.63, 3.0));
    assert_eq!(super::xp_reward(Kind::Breeze), Some(10));
    let br = m.brain.as_ref().expect("a brain");
    assert!(br.is_active(super::super::brain::Act::Fight) && br.is_active(super::super::brain::Act::Core));
    assert_eq!(m.malus[super::super::blocks::Pt::DangerTrapdoor as usize], Some(-1.0));
    let golem = s.new_mob(Kind::IronGolem, [3.5, 64.0, 0.5], 0.0);
    let cow = s.new_mob(Kind::Cow, [3.5, 64.0, 0.5], 0.0);
    assert!(super::can_attack_type(&m, &s.player_liv(0)) && super::can_attack_type(&m, &golem.liv()) && !super::can_attack_type(&m, &cow.liv()));
    assert_eq!(m.fluid_jump_threshold(), m.eye as f64);
}

/// Breeze.isInvulnerableTo: another breeze's damage does nothing.
#[test]
fn u11fam_breeze_immune_to_breezes() {
    let mut s = world();
    let o = s.new_mob(Kind::Breeze, [5.5, 64.0, 0.5], 0.0);
    let o = s.add_mob(o);
    let mut m = s.new_mob(Kind::Breeze, [0.5, 64.0, 0.5], 0.0);
    assert!(!s.mob_hurt(&mut m, 4.0, Src { ty: "wind_charge", attacker: Some(o), direct: None, pos: None, direct_vel: None }));
    assert!(s.mob_hurt(&mut m, 4.0, Src::env("generic")));
}

/// LongJumpUtil.calculateJumpVectorForAngle: a reachable point gives a vector under 1.4 x 0.95; 30 blocks away is beyond 1.4 at every angle.
#[test]
fn u11fam_breeze_jump_vector() {
    let mut s = world();
    let m = s.new_mob(Kind::Breeze, [0.5, 64.0, 0.5], 0.0);
    let v = super::breeze::jump_vector(&m, [6.5, 64.0, 0.5], 1.4, 40).expect("a jump");
    let sp = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    assert!(v[0] > 0.0 && v[1] > 0.0 && v[2].abs() < 1e-9 && sp <= 1.4 * 0.95 + 1e-9, "{:?}", v);
    // the pitch of the vector is the angle
    assert!(((v[1] / v[0]).atan().to_degrees() - 40.0).abs() < 0.01);
    for a in [40, 55, 60, 75, 80] { assert!(super::breeze::jump_vector(&m, [30.5, 64.0, 0.5], 1.4, a).is_none()); }
}

/// Shoot.isFacingTarget and Entity.lookAt(EYES): looking at a point turns the breeze to it.
#[test]
fn u11fam_breeze_look_and_facing() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Breeze, [0.5, 64.0, 0.5], 0.0);
    let p = s.player_liv(0);
    let mut p = p; p.pos = [0.5, 64.0, 8.5];
    super::breeze::look_at(&mut m, [-7.5, 64.0, 0.5]);
    assert!(!super::breeze::facing(&m, &p));
    super::breeze::look_at(&mut m, p.pos);
    assert!(super::breeze::facing(&m, &p));
    assert!((m.yaw - 0.0).abs() < 0.01 && m.head == m.yaw);
}

/// The breeze in a fight: it takes the survival player as its target, slides or jumps, and shoots breeze wind charges at it.
#[test]
fn u11fam_breeze_fights_and_shoots() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 8.5];
    let m = s.new_mob(Kind::Breeze, [0.5, 64.0, 0.5], 0.0);
    let id = s.add_mob(m);
    let eid = s.players[0].eid;
    let (mut targeted, mut shot, mut poses) = (false, false, std::collections::BTreeSet::new());
    for _ in 0..400 {
        q(&mut s, r#"{"op":"tick"}"#);
        s.players[0].pos = [0.5, 64.0, 8.5]; s.players[0].hp = 20.0;
        let Some(m) = s.ents.get(id) else { break };
        if m.target == Some(eid) { targeted = true; }
        poses.insert(sv(m).pose);
        if s.ents.boss.shots.iter().any(|b| b.kind == ShotKind::Wind { breeze: true, no_deflect: 0 } && b.owner == Some(id)) { shot = true; }
        if targeted && shot { break; }
    }
    assert!(targeted && shot, "{} {} {:?}", targeted, shot, poses);
}

/// WitherBoss.hurt: a player's WindCharge bounces off a powered wither, a BreezeWindCharge does not.
#[test]
fn u11fam_wither_powered_wind_charges() {
    let mut s = world();
    let mut m = ready(&mut s, [0.5, 64.0, 0.5]);
    m.set_hp(100.0);
    let w = s.shoot_shot(ShotKind::Wind { breeze: false, no_deflect: 5 }, None, [0.5, 66.0, 0.5], [0.0; 3], 0.0, 0.0, 0.0);
    let b = s.shoot_shot(ShotKind::Wind { breeze: true, no_deflect: 0 }, None, [0.5, 66.0, 0.5], [0.0; 3], 0.0, 0.0, 0.0);
    assert!(!s.mob_hurt(&mut m, 1.0, Src { ty: "wind_charge", attacker: None, direct: Some(w), pos: None, direct_vel: None }));
    assert!(s.mob_hurt(&mut m, 1.0, Src { ty: "wind_charge", attacker: None, direct: Some(b), pos: None, direct_vel: None }));
}

// ---- game events, vibrations, the sculk sensor ----
use super::vibration::{strength_for_distance, Ge};
fn phase(s: &Server, c: [i32; 3]) -> String { crate::redstone::pr(&s.d, s.s.blk(c[0], c[1], c[2]).unwrap_or(0), "sculk_sensor_phase").to_string() }
fn power(s: &Server, c: [i32; 3]) -> String { crate::redstone::pr(&s.d, s.s.blk(c[0], c[1], c[2]).unwrap_or(0), "power").to_string() }

/// VIBRATION_FREQUENCY_FOR_EVENT and getRedstoneStrengthForDistance (listener range 8).
#[test]
fn u11fam_vibration_frequency_and_strength() {
    assert_eq!((Ge::Step.frequency(), Ge::ProjectileLand.frequency(), Ge::BlockDestroy.frequency(), Ge::BlockPlace.frequency(), Ge::Explode.frequency()), (1, 2, 12, 13, 15));
    assert_eq!((strength_for_distance(0.0, 8), strength_for_distance(1.0, 8), strength_for_distance(4.0, 8), strength_for_distance(8.0, 8)), (15, 14, 8, 1));
}

/// VibrationSystem.Listener.isOccluded: a wool block on the line occludes, stone does not.
#[test]
fn u11fam_vibration_wool_occludes() {
    let mut s = world();
    let (a, b) = ([5.5, 64.5, 0.5], [0.5, 64.5, 0.5]);
    assert!(!s.vibration_occluded(a, b));
    cmd(&mut s, "setblock 3 64 0 minecraft:stone");
    assert!(!s.vibration_occluded(a, b));
    cmd(&mut s, "setblock 3 64 0 minecraft:white_wool");
    assert!(s.vibration_occluded(a, b));
    let mut cells = vec![];
    super::vibration::traverse([0.5, 0.5, 0.5], [3.5, 1.5, 0.5], &mut |c| { cells.push(c); false });
    assert_eq!(cells.first(), Some(&[0, 0, 0])); assert_eq!(cells.last(), Some(&[3, 1, 0]));
}

/// A block placed 4 away: the sensor goes ACTIVE with power 8 after the travel time, the comparator frequency 13; 30 ticks later COOLDOWN
/// with power 0, 10 ticks later INACTIVE.
#[test]
fn u11fam_sculk_sensor_hears_a_block_place() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 minecraft:sculk_sensor");
    let c = [0, 64, 0];
    assert_eq!(phase(&s, c), "inactive");
    let st = s.d.bid("stone");
    s.game_event(Ge::BlockPlace, [4.5, 64.5, 0.5], None, Some(st));
    let mut on = None;
    for t in 0..12 { q(&mut s, r#"{"op":"tick"}"#); if phase(&s, c) == "active" { on = Some(t); break; } }
    assert!(on.map_or(false, |t| (3..=6).contains(&t)), "{:?}", on);
    assert_eq!((power(&s, c), s.s.rs.sculk_freq.get(&c).copied()), ("8".to_string(), Some(13)));
    let mut cool = None;
    for t in 0..40 { q(&mut s, r#"{"op":"tick"}"#); if phase(&s, c) == "cooldown" { cool = Some(t); break; } }
    assert!(cool.map_or(false, |t| (28..=31).contains(&t)), "{:?}", cool);
    assert_eq!(power(&s, c), "0");
    for _ in 0..11 { q(&mut s, r#"{"op":"tick"}"#); }
    assert_eq!(phase(&s, c), "inactive");
}

/// isValidVibration: wool as the affected state, a sneaking player's step and a spectator's events are not heard; beyond 8 nothing is.
#[test]
fn u11fam_vibration_filters() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 minecraft:sculk_sensor");
    let wool = s.d.bid("white_wool");
    s.game_event(Ge::BlockPlace, [3.5, 64.5, 0.5], None, Some(wool));
    let mut p = s.player_liv(0); p.sneak = true;
    s.game_event(Ge::Step, [2.5, 64.0, 0.5], Some(&p), None);
    let mut sp = s.player_liv(0); sp.spectator = true;
    s.game_event(Ge::BlockDestroy, [2.5, 64.5, 0.5], Some(&sp), None);
    s.game_event(Ge::Step, [9.5, 64.0, 0.5], None, None);
    assert!(s.ents.boss.vib.sensors.is_empty());
    // a sneaking player still places blocks audibly
    s.game_event(Ge::BlockPlace, [3.5, 64.5, 0.5], Some(&p), None);
    assert_eq!(s.ents.boss.vib.sensors.len(), 1);
}

/// VibrationSelector: of one tick's candidates the nearest wins, on equal distance the higher frequency.
#[test]
fn u11fam_vibration_selector() {
    let mut s = world();
    cmd(&mut s, "setblock 0 64 0 minecraft:sculk_sensor");
    s.game_event(Ge::Step, [6.5, 64.5, 0.5], None, None);
    s.game_event(Ge::ProjectileLand, [3.5, 64.5, 0.5], None, None);
    s.game_event(Ge::Step, [5.5, 64.5, 0.5], None, None);
    let d = &s.ents.boss.vib.sensors[&[0, 64, 0]];
    assert_eq!(d.candidate.map(|c| c.0.ev), Some(Ge::ProjectileLand));
    s.game_event(Ge::BlockDestroy, [0.5, 64.5, 3.5], None, None);
    let d = &s.ents.boss.vib.sensors[&[0, 64, 0]];
    assert_eq!(d.candidate.map(|c| c.0.ev), Some(Ge::BlockDestroy));
}

// ---- the warden's AngerManagement ----
use super::anger::{Anger, Level, Suspect};

/// AngerLevel thresholds; increaseAnger caps at 150; the sort puts angry suspects first, then players, then by anger; highestAnger.
#[test]
fn u11fam_anger_management_sort_and_cap() {
    assert_eq!((Level::by_anger(39), Level::by_anger(40), Level::by_anger(79), Level::by_anger(80)), (Level::Calm, Level::Agitated, Level::Agitated, Level::Angry));
    let (a, b, p) = (Suspect { id: 1, uuid: 11, player: false }, Suspect { id: 2, uuid: 12, player: false }, Suspect { id: 3, uuid: 13, player: true });
    let mut g = Anger::new(2, vec![]);
    assert_eq!(g.increase(a, 100), 100);
    assert_eq!(g.active_anger(None), 100);
    g.increase(b, 30); g.increase(p, 20);
    assert_eq!(g.suspects.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 3, 2]);
    assert_eq!(g.increase(b, 200), 150);
    assert_eq!(g.suspects.iter().map(|s| s.id).collect::<Vec<_>>(), vec![2, 1, 3]);
    assert_eq!((g.active_anger(None), g.active_entity(&|s| s.player)), (150, Some(3)));
    g.clear(2);
    assert_eq!((g.active_anger(Some(2)), g.suspects.len()), (0, 2));
}

/// tick: anger decays by one, a suspect at 1 (or no longer targetable) leaves; an unloaded one keeps its anger by UUID and comes back.
#[test]
fn u11fam_anger_management_tick() {
    let (a, b) = (Suspect { id: 1, uuid: 11, player: false }, Suspect { id: 2, uuid: 12, player: false });
    let mut g = Anger::new(2, vec![]);
    g.increase(a, 2); g.increase(b, 50);
    g.tick(&|_| None, &|_| true, &|_| None);
    assert_eq!((g.active_anger(Some(1)), g.active_anger(Some(2))), (1, 49));
    g.tick(&|_| None, &|_| true, &|s| if s.id == 2 { Some(true) } else { None });
    assert_eq!((g.suspects.len(), g.by_uuid.clone()), (0, vec![(12, 48)]));
    // the conversion runs every second tick: first the kept anger decays, then the entity is found again
    let find = |u: u128| if u == 12 { Some(b) } else { None };
    g.tick(&find, &|_| true, &|_| None);
    assert_eq!((g.suspects.len(), g.by_uuid.clone()), (0, vec![(12, 47)]));
    g.tick(&find, &|_| true, &|_| None);
    assert_eq!((g.active_anger(Some(2)), g.by_uuid.len()), (46, 0));
}
