//! Unit U11's checks (FILTER u11fam): the wither and its skulls.
use super::super::super::effect::{Eff, Inst};
use super::super::super::tests::q;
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
