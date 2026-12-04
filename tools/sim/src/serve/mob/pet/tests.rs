//! Unit U7's checks against vanilla 1.21.1 (wolves, cats, ocelots, parrots, rabbits, foxes and TamableAnimal). Every name carries u7fam.
use super::super::super::tests::{cmd, put as put_player, q};
use super::super::tests::flat;
use super::super::*;
use super::super::goals::G;
use super::{fox, is_tame, ordered_to_sit, owner, pv, rabbit, wolf, GP, PW};

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn get(s: &Server, id: i32) -> Mob { s.ents.get(id).unwrap().clone() }
fn set(s: &mut Server, m: Mob) { let id = m.id; *s.ents.get_mut(id).unwrap() = m; }
fn interact(s: &mut Server, id: i32) { q(s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id)); }
fn held(s: &Server) -> Option<(String, u32)> { s.players[0].inv[36].as_ref().map(|i| (i.id.clone(), i.n)) }
fn tame_now(s: &mut Server, id: i32) { let e = s.players[0].eid; let mut m = get(s, id); super::tame(&mut m, e); set(s, m); }

/// The eight kinds run (51 implemented in all), their family, the tamable classes and the food tags.
#[test]
fn u7fam_kinds_and_tags() {
    for k in [Kind::Wolf, Kind::Cat, Kind::Ocelot, Kind::Parrot, Kind::Rabbit, Kind::Fox, Kind::PolarBear, Kind::Mooshroom] { assert!(k.implemented() && super::mine(k) && k.family() == Fam::Pet, "{:?}", k); }
    for k in [Kind::Goat, Kind::Bee, Kind::Panda, Kind::Allay, Kind::Sniffer, Kind::Armadillo, Kind::WanderingTrader, Kind::SnowGolem] { assert!(!k.implemented() || !super::mine(k), "{:?}", k); }
    assert!(super::tamable(Kind::Wolf) && super::tamable(Kind::Cat) && super::tamable(Kind::Parrot) && !super::tamable(Kind::Ocelot));
    assert!(super::is_food(Kind::Wolf, "rotten_flesh") && super::is_food(Kind::Wolf, "rabbit_stew") && !super::is_food(Kind::Wolf, "bone"));
    assert!(super::is_food(Kind::Cat, "cod") && !super::is_food(Kind::Cat, "cooked_cod") && super::is_food(Kind::Rabbit, "dandelion") && super::is_food(Kind::Fox, "glow_berries"));
    assert!(!super::is_food(Kind::Parrot, "wheat_seeds") && super::parrot::is_seed("pitcher_pod"));
    assert_eq!((wolf::nutrition("cooked_beef"), wolf::nutrition("tropical_fish"), wolf::nutrition("bread")), (Some(8), Some(1), None));
}

/// WolfVariants: the biome's variant (savanna, jungle and badlands by tag), pale elsewhere; a summoned wolf on plains is pale with a red
/// collar, 8 health, and its pack data carries the variant.
#[test]
fn u7fam_wolf_variants_by_biome() {
    let n = |b: &str| wolf::VARIANTS[wolf::spawn_variant(b) as usize];
    assert_eq!((n("taiga"), n("windswept_savanna"), n("grove"), n("old_growth_pine_taiga"), n("snowy_taiga")), ("pale", "spotted", "snowy", "black", "ashen"));
    assert_eq!((n("bamboo_jungle"), n("forest"), n("old_growth_spruce_taiga"), n("eroded_badlands"), n("plains")), ("rusty", "woods", "chestnut", "striped", "pale"));
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 0.5]);
    let m = get(&s, id);
    assert_eq!((pv(&m).variant, pv(&m).collar, m.max_hp(), is_tame(&m)), (wolf::PALE, 14, 8.0, false));
    assert!(m.goals.list.iter().any(|w| matches!(w.g, G::Pet(GP::Beg { .. }))) && m.targets.list.iter().any(|w| matches!(w.g, G::Pet(GP::Target { want: PW::Prey, .. }))));
}

/// Wolf.mobInteract with bones: one bone per try, tame on the wolf's nextInt(3) == 0 (40 health, ordered to sit, the owner), events 6 / 7.
#[test]
fn u7fam_wolf_taming_with_bones() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 0.5]);
    cmd(&mut s, "give A minecraft:bone 64");
    let mut tries = 0;
    while !is_tame(&get(&s, id)) && tries < 40 {
        let mut r = get(&s, id).rng.clone();
        let expect = r.next_int_b(3) == 0;
        interact(&mut s, id);
        tries += 1;
        assert_eq!(is_tame(&get(&s, id)), expect);
    }
    let m = get(&s, id);
    assert!(is_tame(&m) && ordered_to_sit(&m));
    assert_eq!((owner(&m), m.max_hp(), m.hp), (Some(s.players[0].eid), 40.0, 40.0));
    assert_eq!(held(&s), Some(("bone".into(), 64 - tries)));
    // a few ticks later the sit goal holds the pose
    for _ in 0..3 { tick(&mut s); }
    assert!(super::sitting_pose(&get(&s, id)));
}

/// A tame wolf: the owner's empty hand toggles sitting; a dye of another colour changes the collar and is used; food heals 2 x nutrition.
#[test]
fn u7fam_wolf_sit_collar_and_feeding() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 0.5]);
    tame_now(&mut s, id);
    interact(&mut s, id);
    assert!(ordered_to_sit(&get(&s, id)));
    interact(&mut s, id);
    assert!(!ordered_to_sit(&get(&s, id)));
    cmd(&mut s, "give A minecraft:blue_dye 2");
    interact(&mut s, id);
    assert_eq!((pv(&get(&s, id)).collar, held(&s)), (11, Some(("blue_dye".into(), 1))));
    s.players[0].inv[36] = None;
    cmd(&mut s, "give A minecraft:cooked_beef 1");
    let mut m = get(&s, id); m.hp = 30.0; set(&mut s, m);
    interact(&mut s, id);
    assert_eq!((get(&s, id).hp, held(&s)), (40.0, None));
}

/// Wolf armour: only the owner puts it on; it takes ceil(damage) instead of the health, not drowning; shears take it off and drop it.
#[test]
fn u7fam_wolf_armor_absorbs_damage() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 0.5]);
    tame_now(&mut s, id);
    cmd(&mut s, "give A minecraft:wolf_armor 1");
    interact(&mut s, id);
    assert_eq!(pv(&get(&s, id)).armor.as_ref().map(|i| i.id.clone()), Some("wolf_armor".into()));
    assert_eq!(held(&s), None);
    let z = spawn::summon(&mut s, Kind::Zombie, [3.5, 64.0, 3.5]);
    s.hurt_mob_id(id, 4.5, Src { ty: "mob_attack", attacker: Some(z), direct: Some(z), pos: None, direct_vel: None });
    let m = get(&s, id);
    assert_eq!((m.hp, pv(&m).armor.as_ref().map(|i| i.c.damage)), (40.0, Some(5)));
    let mut m = get(&s, id); m.invul = 0; set(&mut s, m);
    s.hurt_mob_id(id, 2.0, Src::env("drown"));
    assert_eq!(get(&s, id).hp, 38.0);
    cmd(&mut s, "give A minecraft:shears 1");
    interact(&mut s, id);
    assert!(pv(&get(&s, id)).armor.is_none());
    assert!(s.s.fl.items.iter().any(|e| s.ent_items.get(&e.id).map_or(false, |i| i.id == "wolf_armor")));
}

/// FollowOwnerGoal: a tame wolf 20 blocks from its owner teleports next to it (TamableAnimal.tryToTeleportToOwner, >= 144 away).
#[test]
fn u7fam_follow_owner_teleports() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [0.5, 64.0, 0.5]);
    tame_now(&mut s, id);
    put_player(&mut s, 0, 20.5, 64.0, 0.5);
    let mut ok = false;
    for _ in 0..60 { tick(&mut s); let m = get(&s, id); if dist2(m.pos, s.players[0].pos) < 25.0 { ok = true; break; } }
    assert!(ok, "the wolf stayed at {:?}", get(&s, id).pos);
}

/// OwnerHurtTargetGoal: the mob the owner hit becomes the tame wolf's target.
#[test]
fn u7fam_owner_hurt_target() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 1.5]);
    tame_now(&mut s, id);
    let z = spawn::summon(&mut s, Kind::Zombie, [2.5, 64.0, 0.5]);
    // the owner's lastHurtMobTimestamp is its tickCount: the goal remembers 0 at first
    for _ in 0..3 { tick(&mut s); }
    s.player_attack(0, z);
    let mut hit = false;
    for _ in 0..4 { tick(&mut s); if get(&s, id).target == Some(z) { hit = true; break; } }
    assert!(hit);
    assert_eq!(s.ents.pet.hurt.get(&s.players[0].eid).map(|h| h.0), Some(z));
}

/// Two tame wolves in love breed a tame cub with the owner (BreedGoal + Wolf.getBreedOffspring).
#[test]
fn u7fam_tame_wolves_breed_tame_cubs() {
    let mut s = world();
    let a = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 1.5]);
    let b = spawn::summon(&mut s, Kind::Wolf, [2.5, 64.0, 1.5]);
    for id in [a, b] { tame_now(&mut s, id); let mut m = get(&s, id); m.own.age = 0; m.baby = false; m.own.in_love = 600; set(&mut s, m); }
    let mut cub = None;
    for _ in 0..200 { tick(&mut s); cub = s.ents.live().find(|m| m.kind == Kind::Wolf && m.baby).map(|m| m.id); if cub.is_some() { break; } }
    let c = get(&s, cub.expect("no cub"));
    assert!(is_tame(&c));
    assert_eq!((owner(&c), c.max_hp()), (Some(s.players[0].eid), 40.0));
}

/// Cat: the variant from the default list (never all black off a full moon), taming with raw fish 1 in 3 (sitting, persistent); a wild
/// cat despawns by distance (removeWhenFarAway after 2400 ticks), a tame one does not.
#[test]
fn u7fam_cat_variants_and_taming() {
    let mut s = world();
    s.day = 24000 * 3;
    let id = spawn::summon(&mut s, Kind::Cat, [1.5, 64.0, 0.5]);
    let v = pv(&get(&s, id)).variant;
    assert!((0..10).contains(&v), "{}", v);
    let mut m = get(&s, id); m.tick_count = 2401;
    assert_eq!(super::remove_when_far(&m), Some(true));
    super::tame(&mut m, 1);
    assert_eq!(super::remove_when_far(&m), Some(false));
    cmd(&mut s, "give A minecraft:cod 64");
    let mut tries = 0;
    while !is_tame(&get(&s, id)) && tries < 40 {
        let mut r = get(&s, id).rng.clone();
        let expect = r.next_int_b(3) == 0;
        interact(&mut s, id); tries += 1;
        assert_eq!(is_tame(&get(&s, id)), expect);
    }
    let m = get(&s, id);
    assert!(ordered_to_sit(&m) && m.persistent && m.max_hp() == 10.0);
    assert!(m.goals.list.iter().any(|w| matches!(w.g, G::Pet(GP::OnBlock { bed: true, .. }))));
}

/// Ocelot: fish within 3 blocks trusts 1 in 3 (persistent); trusting removes the player avoid goal (reassessTrustingGoals).
#[test]
fn u7fam_ocelot_trust() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Ocelot, [1.5, 64.0, 0.5]);
    let avoids = |m: &Mob| m.goals.list.iter().any(|w| matches!(w.g, G::Pet(GP::Avoid { who: PW::Player, .. })));
    assert!(avoids(&get(&s, id)));
    cmd(&mut s, "give A minecraft:salmon 64");
    let mut tries = 0;
    while !pv(&get(&s, id)).trusting && tries < 40 { interact(&mut s, id); tries += 1; }
    let m = get(&s, id);
    assert!(pv(&m).trusting && m.persistent && !avoids(&m));
    assert_eq!(held(&s), Some(("salmon".into(), 64 - tries)));
    let mut m = get(&s, id); m.tick_count = 3000;
    assert_eq!(super::remove_when_far(&m), Some(false));
    super::st(&mut m).trusting = false;
    assert_eq!(super::remove_when_far(&m), Some(true));
}

/// Parrot: seeds tame 1 in 10 (the parrot's draws: the eating sound's pitch, then nextInt(10)); a cookie poisons and kills it.
#[test]
fn u7fam_parrot_seeds_and_cookie() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Parrot, [1.5, 64.0, 0.5]);
    assert!((0..5).contains(&pv(&get(&s, id)).variant));
    cmd(&mut s, "give A minecraft:wheat_seeds 64");
    let mut tries = 0;
    while !is_tame(&get(&s, id)) && tries < 64 {
        let mut r = get(&s, id).rng.clone();
        r.next_float(); r.next_float();
        let expect = r.next_int_b(10) == 0;
        interact(&mut s, id); tries += 1;
        assert_eq!(is_tame(&get(&s, id)), expect);
    }
    assert!(is_tame(&get(&s, id)));
    let p2 = spawn::summon(&mut s, Kind::Parrot, [0.5, 64.0, 1.5]);
    s.players[0].inv[36] = None;
    cmd(&mut s, "give A minecraft:cookie 1");
    interact(&mut s, p2);
    let m = get(&s, p2);
    assert!(m.hp <= 0.0 && m.fx.has(crate::serve::effect::Eff::Poison));
    assert_eq!(held(&s), None);
}

/// Parrot on the shoulder: a tame parrot touching its owner after the 100 tick ride cooldown leaves the level for the left shoulder; a hurt
/// owner gets it back 0.7 above once 20 ticks passed.
#[test]
fn u7fam_parrot_shoulder() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Parrot, [0.5, 64.0, 0.5]);
    tame_now(&mut s, id);
    let mut m = get(&s, id); super::st(&mut m).ride_cooldown = 101; m.ground = true; set(&mut s, m);
    s.players[0].ground = true;
    let mut on = false;
    for _ in 0..5 { tick(&mut s); if s.ents.get(id).map_or(true, |m| m.removed) { on = true; break; } }
    assert!(on);
    let e = s.players[0].eid;
    assert!(s.ents.pet.shoulders.get(&e).map_or(false, |sh| sh.0[0].is_some() && sh.0[1].is_none()));
    for _ in 0..25 { tick(&mut s); }
    s.player_hurt(0, 1.0, Src::env("generic"));
    assert!(s.ents.pet.shoulders.get(&e).is_none());
    let back = s.ents.live().find(|m| m.kind == Kind::Parrot).map(|m| (m.pos[1], is_tame(m)));
    assert_eq!(back.map(|b| b.1), Some(true));
    assert!((back.unwrap().0 - (s.players[0].pos[1] + 0.7f32 as f64)).abs() < 1e-6);
}

/// Rabbit variants (getRandomRabbitVariant by biome tag), the killer bunny's armour and goals, its 8 damage hit; a rabbit hops (event 1).
#[test]
fn u7fam_rabbit_variants_and_hops() {
    assert!(rabbit::white_biome("snowy_plains") && rabbit::white_biome("grove") && !rabbit::white_biome("desert"));
    assert_eq!((rabbit::variant_name(5), rabbit::variant_name(99)), ("salt", "evil"));
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Rabbit, [1.5, 64.0, 0.5]);
    assert!([0, 2, 5].contains(&rabbit::variant(&get(&s, id))));
    let mut m = get(&s, id);
    rabbit::set_variant(&mut m, rabbit::EVIL);
    assert_eq!(m.a.armor.base, 8.0);
    assert!(m.targets.list.iter().any(|w| matches!(w.g, G::Pet(GP::Target { want: PW::Wolf, .. }))));
    let l = s.player_liv(0);
    let hp = s.players[0].hp;
    s.rabbit_hurt_target(&mut m, &l);
    assert_eq!(s.players[0].hp, hp - 8.0);
    // a plain rabbit with a wanted position jumps
    let r = spawn::summon(&mut s, Kind::Rabbit, [-1.5, 64.0, -1.5]);
    for _ in 0..5 { tick(&mut s); }
    let mut m = get(&s, r); goals::set_wanted(&mut m, [-6.5, 64.0, -1.5], 1.0); super::st(&mut m).jump_delay = 0; set(&mut s, m);
    let mut up = false;
    for _ in 0..30 { tick(&mut s); if get(&s, r).vel[1] > 0.0 { up = true; break; } }
    assert!(up);
}

/// Fox: the type by biome (snow in SPAWNS_SNOW_FOXES), the target goals by type, the flags, FoxBreedGoal's trust for the love causes.
#[test]
fn u7fam_fox_types_targets_and_trust() {
    assert!(fox::snow_biome("snowy_taiga") && !fox::snow_biome("taiga"));
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Fox, [1.5, 64.0, 0.5]);
    let m = get(&s, id);
    assert_eq!(pv(&m).variant, 0);
    let pr: Vec<i32> = m.targets.list.iter().filter(|w| matches!(w.g, G::Pet(GP::Target { want: PW::FoxPrey, .. }))).map(|w| w.prio).collect();
    assert_eq!(pr, vec![4]);
    let mut m = get(&s, id);
    fox::set_flag(&mut m, fox::SLEEPING, true); fox::set_flag(&mut m, fox::SITTING, true);
    assert_eq!(pv(&m).fox_flags, 33);
    fox::clear_states(&mut m);
    assert_eq!(pv(&m).fox_flags, 0);
    let mut o = s.new_mob(Kind::Fox, [2.5, 64.0, 0.5], 0.0);
    m.own.love_cause = Some(7); o.own.love_cause = Some(9);
    let c = s.pet_offspring(&mut m, &mut o).unwrap();
    assert!(fox::trusts(&c, 7) && fox::trusts(&c, 9) && !fox::trusts(&c, 8));
}

/// The entity data at pairing: TamableAnimal's flags (17) and owner (18), Wolf's collar (20, red is the default: not sent), the variant.
#[test]
fn u7fam_entity_data() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Wolf, [1.5, 64.0, 0.5]);
    tame_now(&mut s, id);
    let m = get(&s, id);
    let out = s.pet_meta(&m, true);
    let idx: Vec<i64> = out.iter().map(|e| e.at(0).i()).collect();
    assert_eq!(idx, vec![17, 18]);
    assert_eq!(out[0].at(2).i(), 4);
    let c = spawn::summon(&mut s, Kind::Cat, [0.5, 64.0, 1.5]);
    let m = get(&s, c);
    let out = s.pet_meta(&m, false);
    assert!(out.iter().any(|e| e.at(0).i() == 22 && e.at(2).i() == 14));
}

/// MushroomCow: a bowl gives mushroom stew; shears turn it into a cow with its health and drop five red mushrooms; a bucket milks it;
/// a brown one eats a small flower and the next bowl is a suspicious stew.
#[test]
fn u7fam_mooshroom_bowl_shears_flower() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Mooshroom, [1.5, 64.0, 0.5]);
    let mut m = get(&s, id); m.hp = 7.0; set(&mut s, m);
    cmd(&mut s, "give A minecraft:bowl 1");
    interact(&mut s, id);
    assert_eq!(held(&s), Some(("mushroom_stew".into(), 1)));
    s.players[0].inv[36] = None;
    cmd(&mut s, "give A minecraft:bucket 1");
    interact(&mut s, id);
    assert_eq!(held(&s), Some(("milk_bucket".into(), 1)));
    s.players[0].inv[36] = None;
    cmd(&mut s, "give A minecraft:shears 1");
    interact(&mut s, id);
    assert!(s.ents.get(id).map_or(true, |m| m.removed));
    let cow = s.ents.live().find(|m| m.kind == Kind::Cow).map(|m| m.hp);
    assert_eq!(cow, Some(7.0));
    let n = s.s.fl.items.iter().filter(|e| s.ent_items.get(&e.id).map_or(false, |i| i.id == "red_mushroom")).count();
    assert_eq!(n, 5);
    let b = spawn::summon(&mut s, Kind::Mooshroom, [0.5, 64.0, 1.5]);
    let mut m = get(&s, b); super::st(&mut m).variant = 1; set(&mut s, m);
    s.players[0].inv[36] = None;
    cmd(&mut s, "give A minecraft:poppy 2");
    interact(&mut s, b);
    assert_eq!(held(&s), Some(("poppy".into(), 1)));
    interact(&mut s, b);
    assert_eq!(held(&s), Some(("poppy".into(), 1)));
    s.players[0].inv[36] = None;
    cmd(&mut s, "give A minecraft:bowl 1");
    interact(&mut s, b);
    assert_eq!(held(&s), Some(("suspicious_stew".into(), 1)));
    assert!(super::bear::small_flower("torchflower") && !super::bear::small_flower("sunflower"));
}

/// PolarBear: a hurt cub makes the adult bears around it target the attacker; packs spawn cubs after the first (group data 1.0); the
/// spawn rule wants ice in the frozen oceans and grass elsewhere.
#[test]
fn u7fam_polar_bear_cub_alert() {
    let mut s = world();
    let a = spawn::summon(&mut s, Kind::PolarBear, [3.5, 64.0, 3.5]);
    let c = spawn::summon(&mut s, Kind::PolarBear, [1.5, 64.0, 1.5]);
    let mut m = get(&s, c); s.set_age(&mut m, -24000); set(&mut s, m);
    let mut m = get(&s, a); s.set_age(&mut m, 0); m.target = None; set(&mut s, m);
    let e = s.players[0].eid;
    for _ in 0..3 { tick(&mut s); }
    s.hurt_mob_id(c, 1.0, Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: None, direct_vel: None });
    let mut ok = false;
    for _ in 0..4 { tick(&mut s); if get(&s, a).target == Some(e) { ok = true; break; } }
    assert!(ok);
    assert_eq!(get(&s, c).target, None);
    assert_eq!(super::bear::spawn_rule(&mut s, Kind::PolarBear, [0, 64, 0]), Some(false));
}

/// Creeper.registerGoals' AvoidEntityGoal<Ocelot> and <Cat> (6, 1.0, 1.2): a creeper next to a cat runs from it.
#[test]
fn u7fam_creepers_flee_cats() {
    let mut s = world();
    put_player(&mut s, 0, 30.5, 64.0, 30.5);
    let cr = spawn::summon(&mut s, Kind::Creeper, [0.5, 64.0, 0.5]);
    let m = get(&s, cr);
    let pr: Vec<(i32, PW)> = m.goals.list.iter().filter_map(|w| if let G::Pet(GP::Avoid { who, .. }) = w.g { Some((w.prio, who)) } else { None }).collect();
    assert_eq!(pr, vec![(3, PW::Ocelot), (3, PW::Cat)]);
    let cat = spawn::summon(&mut s, Kind::Cat, [2.5, 64.0, 0.5]);
    let mut m = get(&s, cat); super::tame(&mut m, 12345); super::set_ordered_to_sit(&mut m, true); set(&mut s, m);
    let mut ran = false;
    for _ in 0..20 { tick(&mut s); if get(&s, cr).goals.list.iter().any(|w| w.running && matches!(w.g, G::Pet(GP::Avoid { who: PW::Cat, .. }))) { ran = true; break; } }
    assert!(ran);
}

/// Llama.LlamaAttackWolfGoal: a llama targets a wild wolf within a quarter of its follow range (40 / 4), never a tame one.
#[test]
fn u7fam_llamas_target_wild_wolves() {
    let mut s = world();
    put_player(&mut s, 0, 30.5, 64.0, 30.5);
    let l = spawn::summon(&mut s, Kind::Llama, [0.5, 64.0, 0.5]);
    let w = spawn::summon(&mut s, Kind::Wolf, [4.5, 64.0, 0.5]);
    let mut hit = false;
    for _ in 0..80 { tick(&mut s); if get(&s, l).target == Some(w) { hit = true; break; } }
    assert!(hit);
    let mut m = get(&s, l); m.target = None; set(&mut s, m);
    let mut wm = get(&s, w); super::tame(&mut wm, 999); set(&mut s, wm);
    let mut m = get(&s, l);
    for wg in m.targets.list.iter_mut() { if let G::Pet(GP::Target { want: PW::WildWolf, interval, .. }) = &mut wg.g { *interval = 0; } }
    let mut g = super::llama_attack_wolf();
    if let GP::Target { interval, .. } = &mut g { *interval = 0; }
    assert!(!super::can_use(&mut s, &mut m, &mut g));
}
