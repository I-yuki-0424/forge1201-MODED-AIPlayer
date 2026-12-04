//! Unit U8's checks against vanilla 1.21.1 (the amphibious navigation, turtles, axolotls, frogs, tadpoles). Every name carries u8fam.
use super::super::super::effect::Eff;
use super::super::super::items::Item;
use super::super::brain::{Act, Mem, MemVal};
use super::super::tests::flat;
use super::super::Src;
use super::*;

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
/// A pool of water from y 58 to 63 over x, z in -6..=6 (the stone dug out).
fn pool(s: &mut Server) { let w = s.d.bid("water"); for x in -6..=6 { for z in -6..=6 { for y in 58..=63 { s.s.set(x, y, z, w); } } } }
fn a(m: &Mob) -> Amph { av(m) }

/// The four kinds run, their tags, foods and class facts.
#[test]
fn u8fam_kinds_and_tags() {
    for k in [Kind::Axolotl, Kind::Turtle, Kind::Frog, Kind::Tadpole] { assert!(k.implemented() && mine(k) && Kind::of(k.name()) == Some(k)); }
    assert_eq!((amph_nav(Kind::Turtle), amph_nav(Kind::Axolotl), amph_nav(Kind::Frog), amph_nav(Kind::Tadpole)), (1, 1, 2, 0));
    assert!(super::super::breed::is_food(Kind::Turtle, "seagrass") && super::super::breed::is_food(Kind::Axolotl, "tropical_fish_bucket") && super::super::breed::is_food(Kind::Frog, "slime_ball"));
    assert!(!super::super::breed::is_food(Kind::Frog, "seagrass") && is_sand("red_sand") && !is_sand("gravel") && prefer_jump_to("lily_pad"));
    assert_eq!((ambient_interval(Kind::Turtle), ambient_interval(Kind::Axolotl), ambient_interval(Kind::Cow)), (Some(200), Some(120), None));
    assert!(!super::super::water::pushed_by_fluid(Kind::Turtle) && !super::super::water::pushed_by_fluid(Kind::Tadpole) && super::super::water::pushed_by_fluid(Kind::Cow));
    assert!(axolotl::hunt_target(Kind::Tadpole) && axolotl::always_hostile(Kind::Drowned) && !axolotl::hunt_target(Kind::Drowned));
    assert!(frog::cold_biome("snowy_plains") && frog::warm_biome("mangrove_swamp") && !frog::warm_biome("plains"));
}

/// BlockPos.withinManhattan: depth first, then x, then y ascending, z positive before its mirror.
#[test]
fn u8fam_within_manhattan_order() {
    let v = within_manhattan([0, 0, 0], 1, 1, 1);
    assert_eq!(&v[..7], &[[0, 0, 0], [-1, 0, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0], [1, 0, 0]]);
    assert_eq!(v.len(), 1 + 6 + 12 + 8);
    let w = within_manhattan([5, 5, 5], 2, 0, 2);
    assert!(w.iter().all(|p| p[1] == 5) && w.len() == 25);
    assert_eq!(find_closest([0, 0, 0], 3, 1, |p| p[0] == 2), Some([2, 0, 0]));
}

/// AmphibiousNodeEvaluator.getPathType: water by a solid block is WATER_BORDER, open water WATER; the frog's OPEN over a lily pad.
#[test]
fn u8fam_amphibious_path_types() {
    let mut s = world(); pool(&mut s);
    assert_eq!(path_type(&s.s, &s.ents.table, [0, 60, 0], 1), Pt::Water);
    assert_eq!(path_type(&s.s, &s.ents.table, [6, 60, 0], 1), Pt::WaterBorder);
    assert_eq!(path_type(&s.s, &s.ents.table, [0, 58, 0], 1), Pt::WaterBorder);
    let lily = s.d.bid("lily_pad"); s.s.set(10, 64, 10, lily);
    assert_eq!(path_type(&s.s, &s.ents.table, [10, 65, 10], 2), Pt::Open);
    let m = s.new_mob(Kind::Axolotl, [0.5, 60.0, 0.5], 0.0);
    let w = m.path_who(2);
    assert_eq!((w.amph, w.malus(Pt::Water), w.malus(Pt::Walkable), w.malus(Pt::WaterBorder)), (1, 0.0, 6.0, 4.0));
    assert_eq!(m.malus[Pt::Walkable as usize], None);
}

/// An axolotl in the pool paths down through the water (vertical neighbours) and out onto the land.
#[test]
fn u8fam_amphibious_path_through_water() {
    let mut s = world(); pool(&mut s);
    let mut m = s.new_mob(Kind::Axolotl, [0.5, 62.0, 0.5], 0.0);
    m.in_water = true;
    // the bottom layer (stone below) is WATER_BORDER: only WATER is a vertical neighbour, so the path stops one above it as in vanilla
    let b = s.amph_create_path(&mut m, [2, 58, 2], 0).unwrap().unwrap();
    assert!(!b.reached && b.end().map(|n| n.pos()) == Some([2, 59, 2]));
    m.nav = super::super::path::Nav::new(m.a.follow.value());
    let p = s.amph_create_path(&mut m, [2, 59, 2], 0).unwrap().unwrap();
    assert!(p.reached && p.nodes.iter().all(|n| s.bf(n.pos()).fluid == 1), "{:?}", p.nodes.iter().map(|n| n.pos()).collect::<Vec<_>>());
    assert!(p.nodes.windows(2).any(|w| w[0].x == w[1].x && w[0].z == w[1].z && w[0].y != w[1].y));
    m.nav = super::super::path::Nav::new(m.a.follow.value());
    let q = s.amph_create_path(&mut m, [9, 64, 0], 0).unwrap().unwrap();
    // out of the water onto the bank (WATER_BORDER by the water, WALKABLE costs 6): the 256-node budget runs out on land
    let e = q.end().map(|n| (n.pos(), n.ty));
    assert_eq!(e, Some(([7, 64, 0], Pt::WaterBorder)));
    assert!(q.nodes.iter().any(|n| n.y == 63 && n.ty == Pt::Water));
    // a turtle out of water and not travelling: a stable destination has a block under it
    let t = s.new_mob(Kind::Turtle, [9.5, 64.0, 0.5], 0.0);
    assert_eq!((stable(&s, &t, [9, 64, 0]), stable(&s, &t, [9, 66, 0]), stable(&s, &m, [0, 60, 0])), (Some(true), Some(false), Some(true)));
    let cow = s.new_mob(Kind::Cow, [9.5, 64.0, 0.5], 0.0);
    assert_eq!(stable(&s, &cow, [9, 64, 0]), None);
}

/// A summoned turtle remembers its home (the spawn cell) and syncs it; its goals are the vanilla list.
#[test]
fn u8fam_turtle_home_and_goals() {
    let mut s = world();
    let mut t = s.new_mob(Kind::Turtle, [3.5, 64.0, 3.5], 0.0);
    let mut g = None;
    s.finalize_spawn(&mut t, "command", &mut g);
    assert_eq!((a(&t).home, a(&t).travel), ([3, 64, 3], [0, 0, 0]));
    let prios: Vec<i32> = t.goals.list.iter().map(|w| w.prio).collect();
    assert_eq!(prios, vec![0, 1, 1, 2, 3, 4, 7, 8, 9]);
    let meta = s.amph_meta(&t, true);
    assert!(format!("{:?}", meta).contains("block_pos"));
    s.set_age(&mut t, -24000);
    assert!(t.baby && (t.w - 1.2 * 0.3).abs() < 1e-6);
    let before = s.ent_items.len();
    s.set_age(&mut t, 0);
    assert!(!t.baby && s.ent_items.values().any(|i| i.id == "turtle_scute") && s.ent_items.len() == before + 1);
}

/// TurtleLayEggGoal: a turtle with an egg at home on sand lays 1-4 eggs into a turtle_egg block over 200 ticks, then loves for 600.
#[test]
fn u8fam_turtle_lays_eggs() {
    let mut s = world();
    let sand = s.d.bid("sand");
    for x in -3..=3 { for z in -3..=3 { s.s.set(x, 63, z, sand); } }
    let mut t = s.new_mob(Kind::Turtle, [0.5, 64.0, 0.5], 0.0);
    t.ground = true;
    st(&mut t).home = [0, 64, 0]; st(&mut t).has_egg = true;
    let mut g = GA::LayEgg { b: MoveTo { speed: 1.0, range: 16, vert: 1, vstart: 0, ..MoveTo::default() } };
    assert!(can_use(&mut s, &mut t, &mut g));
    if let GA::LayEgg { b } = &g { assert_eq!(b.pos, [0, 63, 0]); }
    start(&mut s, &mut t, &mut g);
    let mut n = 0;
    while a(&t).has_egg && n < 400 { tick(&mut s, &mut t, &mut g); n += 1; }
    assert_eq!(n, 201);
    assert!(s.s.name(0, 64, 0) == "turtle_egg" && !a(&t).laying && t.own.in_love == 600);
    assert!(!can_fall_in_love(&t) == a(&t).has_egg);
}

/// TurtleBreedGoal.breed: the turtle carries an egg, both parents age 6000 and leave love; canFallInLove refuses while it has the egg.
#[test]
fn u8fam_turtle_breed_gives_egg() {
    let mut s = world();
    let mut t = s.new_mob(Kind::Turtle, [0.5, 64.0, 0.5], 0.0);
    let mut o = s.new_mob(Kind::Turtle, [1.5, 64.0, 0.5], 0.0);
    t.own.in_love = 300; o.own.in_love = 300;
    assert!(s.amph_breed(&mut t, &mut o));
    assert!(a(&t).has_egg && !a(&o).has_egg && t.own.age == 6000 && o.own.age == 6000 && t.own.in_love == 0);
    assert!(!can_fall_in_love(&t) && can_fall_in_love(&o));
}

/// TurtleMoveControl: in water away from home the speed halves (at least 0.08), a baby's thirds (0.06); on land halves (0.06).
#[test]
fn u8fam_turtle_move_control_speed() {
    let mut s = world(); pool(&mut s);
    let mut t = s.new_mob(Kind::Turtle, [0.5, 60.0, 0.5], 0.0);
    st(&mut t).home = [100, 60, 100];
    t.in_water = true; t.speed = 0.5; t.vel = [0.0; 3];
    s.turtle_move_control(&mut t);
    assert_eq!(t.speed, 0.0);
    assert!((t.vel[1] - 0.005).abs() < 1e-12);
    t.speed = 0.1; t.in_water = false; t.ground = true; t.mv.op = 0;
    s.amph_move_control(&mut t);
    assert_eq!(t.speed, 0.0);
}

/// Axolotl.finalizeSpawn: the group's two common variants; the third of a group is a baby (AxolotlGroupData size >= 2); a bucket spawn rolls
/// nothing.
#[test]
fn u8fam_axolotl_group_variants() {
    let mut s = world(); pool(&mut s);
    let mut g = None;
    let mut babies = vec![];
    for i in 0..4 {
        let mut m = s.new_mob(Kind::Axolotl, [i as f64, 60.0, 0.5], 0.0);
        s.finalize_spawn(&mut m, "natural", &mut g);
        assert!((0..4).contains(&a(&m).variant));
        babies.push(m.baby);
    }
    assert_eq!(babies, vec![false, false, true, true]);
    assert!(matches!(g, Some(super::super::spawn::Group::Axolotl { count: 4, .. })));
    let mut b = s.new_mob(Kind::Axolotl, [0.5, 60.0, 0.5], 0.0);
    let mut g2 = None;
    s.finalize_spawn(&mut b, "bucket", &mut g2);
    assert!(g2.is_none() && a(&b).variant == 0);
}

/// Axolotl.hurt: only in water and from an entity, sometimes it plays dead (PLAY_DEAD_TICKS 200); the brain then picks PLAY_DEAD and the
/// synced flag follows.
#[test]
fn u8fam_axolotl_plays_dead() {
    let mut s = world(); pool(&mut s);
    let mut m = s.new_mob(Kind::Axolotl, [0.5, 60.0, 0.5], 0.0);
    let src = Src { ty: "mob_attack", attacker: Some(9999), direct: Some(9999), pos: None, direct_vel: None };
    m.in_water = false;
    for _ in 0..60 { s.axolotl_hurt_pre(&mut m, 3.0, &src); }
    assert!(!m.brain.as_ref().unwrap().has(Mem::PlayDeadTicks));
    m.in_water = true;
    for _ in 0..60 { s.axolotl_hurt_pre(&mut m, 3.0, &Src::env("drown")); }
    assert!(!m.brain.as_ref().unwrap().has(Mem::PlayDeadTicks));
    let mut n = 0;
    while !m.brain.as_ref().unwrap().has(Mem::PlayDeadTicks) && n < 200 { s.axolotl_hurt_pre(&mut m, 3.0, &src); n += 1; }
    assert!(n < 200);
    let br = m.brain.as_mut().unwrap();
    br.put(Mem::HurtByEntity, MemVal::Entity(9999));
    assert!(br.requirements_met(Act::PlayDead));
    let mut br = m.brain.take().unwrap();
    if let Some(f) = br.after_tick { f(&mut s, &mut m, &mut br); }
    assert!(br.is_active(Act::PlayDead) && a(&m).playing_dead);
}

/// Axolotl.handleAirSupply: out of water the air falls by one per tick, at -20 it is 0 and the axolotl takes 2 dry-out damage; in water 6000.
#[test]
fn u8fam_axolotl_dries_out() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Axolotl, [0.5, 64.0, 0.5], 0.0);
    assert_eq!(m.air, 6000);
    st(&mut m).air0 = 100; m.in_water = false;
    s.amph_base_tick_post(&mut m);
    assert_eq!(m.air, 99);
    let hp = m.hp;
    st(&mut m).air0 = -19;
    s.amph_base_tick_post(&mut m);
    assert_eq!((m.air, m.hp), (0, hp - 2.0));
    m.in_water = true; st(&mut m).air0 = 5;
    s.amph_base_tick_post(&mut m);
    assert_eq!(m.air, 6000);
}

/// Axolotl.applySupportingEffects: Regeneration 100 + the time left (2400 at most), Mining Fatigue removed.
#[test]
fn u8fam_axolotl_supporting_effects() {
    let mut s = world();
    s.player_add_effect(0, Inst::new(Eff::MiningFatigue, 600, 0));
    axolotl::apply_supporting_effects(&mut s, 0);
    assert_eq!(s.players[0].fx.get(Eff::Regeneration).map(|i| i.dur), Some(100));
    assert!(s.players[0].fx.get(Eff::MiningFatigue).is_none());
    axolotl::apply_supporting_effects(&mut s, 0);
    assert_eq!(s.players[0].fx.get(Eff::Regeneration).map(|i| i.dur), Some(200));
}
use super::super::super::effect::Inst;

/// Bucketable for the axolotl: a water bucket takes it (axolotl_bucket with Variant, Age and Health) and the bucket releases it from the bucket.
#[test]
fn u8fam_axolotl_bucket() {
    let mut s = world(); pool(&mut s);
    let mut m = s.new_mob(Kind::Axolotl, [0.5, 60.0, 0.5], 0.0);
    st(&mut m).variant = 3;
    let id = s.add_mob(m);
    s.players[0].pos = [0.5, 64.0, 2.5];
    s.players[0].inv[36] = Some(Item::new("water_bucket", 1));
    assert!(s.amph_interact(0, id, 36));
    let it = s.players[0].inv[36].clone().unwrap();
    assert_eq!(it.id, "axolotl_bucket");
    let data = it.c.extra.iter().find(|e| e.0 == "bucket_entity_data").map(|e| e.1.clone()).unwrap();
    assert!(data.contains("Variant:3") && data.contains("Age:0") && data.contains("Health:14.0f"), "{}", data);
    assert!(s.ents.get(id).map_or(true, |m| m.removed));
}

/// Tadpole: feeding a slime ball ages it by getSpeedUpSecondsWhenFeeding (10 % of the time left); at 24000 it becomes a persistent frog.
#[test]
fn u8fam_tadpole_grows_into_frog() {
    let mut s = world(); pool(&mut s);
    let m = s.new_mob(Kind::Tadpole, [0.5, 60.0, 0.5], 0.0);
    assert!(m.brain.is_some() && m.goals.list.len() == 3 && super::super::water::fish(Kind::Tadpole));
    let id = s.add_mob(m);
    s.players[0].pos = [0.5, 64.0, 2.5];
    s.players[0].inv[36] = Some(Item::new("slime_ball", 2));
    assert!(s.amph_interact(0, id, 36));
    assert_eq!(s.ents.get(id).map(|m| get(m, |a| a.age, 0)), Some(2400));
    let mut t = s.ents.get(id).unwrap().clone();
    s.tadpole_set_age(&mut t, 23999);
    assert!(!t.removed);
    s.tadpole_set_age(&mut t, 24000);
    assert!(t.removed);
    let f = s.ents.live().find(|m| m.kind == Kind::Frog).unwrap();
    assert!(f.persistent && f.brain.is_some());
}

/// Frog: the variant by biome, the long-jump cooldown memory, canEat (slime and magma cube of size 1 only), the unreachable tongue list.
#[test]
fn u8fam_frog_variant_and_food() {
    let mut s = world();
    let mut f = s.new_mob(Kind::Frog, [0.5, 64.0, 0.5], 0.0);
    let mut g = None;
    s.finalize_spawn(&mut f, "natural", &mut g);
    assert!((0..3).contains(&a(&f).frog_variant));
    assert!(matches!(f.brain.as_ref().unwrap().get(Mem::LongJumpCooldownTicks), Some(MemVal::Int(i)) if (100..=140).contains(i)));
    assert_eq!((f.malus[Pt::Water as usize], f.malus[Pt::Trapdoor as usize]), (Some(4.0), Some(-1.0)));
    let mut big = s.new_mob(Kind::MagmaCube, [3.5, 64.0, 0.5], 0.0);
    super::super::slime::set_size(&mut big, 2, true);
    let mut small = s.new_mob(Kind::MagmaCube, [4.5, 64.0, 0.5], 0.0);
    super::super::slime::set_size(&mut small, 1, true);
    let (bi, si) = (s.add_mob(big), s.add_mob(small));
    assert!(!frog::can_eat(&s, &s.liv(bi).unwrap()) && frog::can_eat(&s, &s.liv(si).unwrap()));
    let z = s.new_mob(Kind::Zombie, [5.5, 64.0, 0.5], 0.0);
    let zi = s.add_mob(z);
    assert!(!frog::can_eat(&s, &s.liv(zi).unwrap()));
}
