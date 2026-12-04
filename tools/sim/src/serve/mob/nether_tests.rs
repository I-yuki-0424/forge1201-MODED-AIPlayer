//! Unit U5's checks against vanilla 1.21.1 (blazes, ghasts, the fireballs, piglins, piglin brutes, hoglins, zoglins, striders). Every
//! name carries u5fam.
use super::super::effect::Eff;
use super::super::items::Item;
use super::super::tests::{cmd, q};
use super::brain::{Mem, MemVal};
use super::nether::{self, GN};
use super::tests::flat;
use super::*;

fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn kinds(s: &Server, k: Kind) -> Vec<i32> { s.ents.live().filter(|m| m.kind == k).map(|m| m.id).collect() }
fn n(m: &Mob) -> &nether::Neth { m.neth.as_deref().unwrap() }
fn player_src(s: &Server) -> Src { let e = s.players[0].eid; Src { ty: "player_attack", attacker: Some(e), direct: Some(e), pos: None, direct_vel: None } }
fn at_player(s: &mut Server, p: [f64; 3]) { s.players[0].pos = p; }

/// The seven kinds run, their families, attributes, classes and spawn placements.
#[test]
fn u5fam_kinds_and_attributes() {
    for k in [Kind::Blaze, Kind::Ghast, Kind::Piglin, Kind::PiglinBrute, Kind::Hoglin, Kind::Zoglin, Kind::Strider] {
        assert!(k.implemented() && nether::mine(k) && Kind::of(k.name()) == Some(k), "{:?}", k);
    }
    assert_eq!((Kind::Blaze.attrs().damage.base, Kind::Blaze.attrs().follow.base, Kind::Ghast.attrs().max_health.base, Kind::Ghast.attrs().follow.base), (6.0, 48.0, 10.0, 100.0));
    assert_eq!((Kind::PiglinBrute.attrs().max_health.base, Kind::Hoglin.attrs().attack_kb.base, Kind::Strider.attrs().speed.base), (50.0, 1.0, 0.175f32 as f64));
    assert!(Kind::Hoglin.animal() && Kind::Hoglin.monster() && Kind::Strider.animal() && !Kind::Piglin.animal() && Kind::Zoglin.undead());
    assert_eq!((nether::max_cluster(Kind::Ghast), nether::max_cluster(Kind::Blaze)), (Some(1), None));
    assert_eq!(nether::ball_dims(true), (0.3125, 0.3125));
    assert!(piglin::loved("gold_ingot") && piglin::loved("golden_axe") && piglin::loved("nether_gold_ore") && !piglin::loved("gold_nugget"));
    assert!(piglin::food("porkchop") && piglin::repellent_item("soul_lantern") && piglin::guarded("chest") && piglin::guarded("red_shulker_box") && !piglin::guarded("stone"));
    assert!(hoglin::repellent("warped_fungus") && hoglin::repellent("respawn_anchor") && !hoglin::repellent("crimson_fungus"));
    assert!(breed::is_food(Kind::Hoglin, "crimson_fungus") && breed::is_food(Kind::Strider, "warped_fungus") && !breed::is_food(Kind::Strider, "crimson_fungus"));
}

/// BlazeAttackGoal: charged at the first step (60 ticks), then three small fireballs 6 ticks apart, then 100 ticks of rest uncharged.
#[test]
fn u5fam_blaze_volley() {
    let mut s = world();
    at_player(&mut s, [4.5, 64.0, 12.5]);
    let mut b = s.new_mob(Kind::Blaze, [4.5, 64.0, 4.5], 0.0);
    b.target = Some(s.players[0].eid);
    let mut g = GN::BlazeAttack { step: 0, time: 0, last_seen: 0 };
    assert!(nether::can_use(&mut s, &mut b, &mut g));
    nether::start(&mut s, &mut b, &mut g);
    nether::tick(&mut s, &mut b, &mut g);
    assert!(n(&b).charged && matches!(g, GN::BlazeAttack { step: 1, time: 60, .. }));
    let mut shots = vec![];
    for t in 1..=90 { b.seen.clear(); nether::tick(&mut s, &mut b, &mut g); let c = s.ball_count(); if shots.last().map_or(c > 0, |l: &(i32, usize)| c > l.1) { shots.push((t, c)); } }
    assert_eq!(shots.iter().map(|x| x.0).collect::<Vec<_>>(), vec![60, 66, 72]);
    assert!(s.ents.neth.balls.iter().all(|x| x.small && x.owner == Some(b.id) && (x.vel[0].powi(2) + x.vel[1].powi(2) + x.vel[2].powi(2) - 0.01).abs() < 1e-9));
    assert!(!n(&b).charged && matches!(g, GN::BlazeAttack { step: 0, .. }));
    nether::stop(&mut s, &mut b, &mut g);
    assert!(!n(&b).charged);
}

/// SmallFireball: 5 fireball damage and 5 s of fire on a zombie; a fire-immune blaze is not hurt; a ball into the ground lights the cell
/// above.
#[test]
fn u5fam_small_fireball_hits() {
    let mut s = world();
    let blaze = { let b = s.new_mob(Kind::Blaze, [4.5, 70.0, 0.5], 0.0); s.add_mob(b) };
    let z = { let b = s.new_mob(Kind::Zombie, [4.5, 64.0, 6.5], 0.0); s.add_mob(b) };
    let shooter = s.ents.get(blaze).unwrap().clone();
    let hp = s.ents.get(z).unwrap().hp;
    s.shoot_ball(&shooter, [0.0, 0.0, 1.0], [4.5, 65.0, 4.0], true, 1);
    for _ in 0..8 { s.tick_balls(); }
    let zm = s.ents.get(z).unwrap();
    assert!(hp - zm.hp > 4.5 && hp - zm.hp <= 5.0 && zm.fire >= 90, "{} {}", zm.hp, zm.fire);
    assert_eq!(s.ball_count(), 0);
    s.shoot_ball(&shooter, [0.0, -1.0, 0.0], [10.5, 66.0, 10.5], true, 1);
    for _ in 0..10 { s.tick_balls(); }
    assert_eq!(s.s.name(10, 64, 10), "fire");
    let b2 = spawn::summon(&mut s, Kind::Blaze, [12.5, 64.0, 2.5]);
    let bh = s.ents.get(b2).unwrap().hp;
    s.shoot_ball(&shooter, [1.0, 0.0, 0.0], [10.5, 65.0, 2.5], true, 1);
    for _ in 0..8 { s.tick_balls(); }
    assert_eq!(s.ents.get(b2).unwrap().hp, bh);
}

/// GhastShootFireballGoal: charging past 10 ticks, the large fireball at 20 (chargeTime -40); a player redirects it (AIM_DEFLECT) and owns
/// it; a reflected fireball's hit kills the ghast (1000), a plain fire hit does nothing to it.
#[test]
fn u5fam_ghast_shoot_and_reflect() {
    let mut s = world();
    at_player(&mut s, [4.5, 64.0, 24.5]);
    let mut gh = s.new_mob(Kind::Ghast, [4.5, 70.0, 4.5], 0.0);
    gh.target = Some(s.players[0].eid);
    let mut g = GN::GhastShoot { charge: 0 };
    for i in 1..=19 { gh.seen.clear(); nether::tick(&mut s, &mut gh, &mut g); assert_eq!(n(&gh).charging, i > 10); }
    assert_eq!(s.ball_count(), 0);
    gh.seen.clear(); nether::tick(&mut s, &mut gh, &mut g);
    assert!(matches!(g, GN::GhastShoot { charge: -40 }) && !n(&gh).charging);
    let ball = s.ents.neth.balls[0].clone();
    assert!(!ball.small && ball.power == 1 && ball.owner == Some(gh.id));
    assert!((ball.pos[1] - (70.0 + 2.0 + 0.5)).abs() < 1e-9);
    s.players[0].yaw = 180.0; s.players[0].pitch = 0.0;
    assert!(s.deflect_ball(0, ball.id));
    let b = &s.ents.neth.balls[0];
    assert!(b.owner == Some(s.players[0].eid) && b.accel == 0.1 && (b.vel[2] + 1.0).abs() < 1e-6);
    let id = s.add_mob(gh);
    let mut m = s.ents.get(id).unwrap().clone();
    let e = s.players[0].eid;
    assert!(!s.mob_hurt(&mut m, 6.0, Src { ty: "fireball", attacker: Some(id), direct: Some(ball.id), pos: None, direct_vel: None }));
    assert!(s.mob_hurt(&mut m, 6.0, Src { ty: "fireball", attacker: Some(e), direct: Some(ball.id), pos: None, direct_vel: None }));
    assert!(m.hp <= 0.0);
}

/// GhastMoveControl: every floatDuration (2-6) ticks a 0.1 push towards the wanted point while the box can travel there; blocked: WAIT.
/// RandomFloatAroundGoal picks a point within 16 and runs one tick.
#[test]
fn u5fam_ghast_moves() {
    let mut s = world();
    let mut gh = s.new_mob(Kind::Ghast, [4.5, 80.0, 4.5], 0.0);
    let mut g = GN::GhastFloat;
    assert!(nether::can_use(&mut s, &mut gh, &mut g));
    nether::start(&mut s, &mut gh, &mut g);
    let w = gh.mv.wanted;
    assert!(gh.mv.op == 1 && (0..3).all(|k| (w[k] - gh.pos[k]).abs() <= 16.0));
    assert!(!nether::can_continue(&mut s, &mut gh, &mut g));
    gh.mv.wanted = [4.5, 80.0, 14.5]; gh.vel = [0.0; 3];
    assert!(nether::move_control(&mut s, &mut gh));
    assert!((gh.vel[2] - 0.1).abs() < 1e-9 && (2..=6).contains(&(n(&gh).float_dur + 1)));
    gh.mv.wanted = [4.5, 40.0, 4.5]; nether::st(&mut gh).float_dur = 0;
    nether::move_control(&mut s, &mut gh);
    assert_eq!(gh.mv.op, 0);
}

/// Piglin.finalizeSpawn: babies (1 in 5) without weapons and with the baby speed and eyes, adults with a crossbow or golden sword, the
/// hunting memory set; the brute's golden axe and HOME.
#[test]
fn u5fam_piglin_spawn() {
    let mut s = world();
    let (mut babies, mut xbow, mut sword) = (0, 0, 0);
    for i in 0..60 {
        let id = spawn::summon(&mut s, Kind::Piglin, [(i % 8) as f64 * 3.0 + 0.5, 64.0, (i / 8) as f64 * 3.0 + 0.5]);
        let m = s.ents.get(id).unwrap();
        assert!(m.brain.as_ref().unwrap().has(Mem::HuntedRecently) && m.can_pick_up);
        if m.baby { babies += 1; assert!(m.equip[0].is_none() && m.eye == 0.97 && m.a.speed.has("baby")); }
        else { match m.equip[0].as_ref().map(|i| i.id.as_str()) { Some("crossbow") => xbow += 1, Some("golden_sword") => sword += 1, x => panic!("{:?}", x) } }
    }
    assert!(babies > 3 && babies < 25 && xbow > 5 && sword > 5, "{} {} {}", babies, xbow, sword);
    let b = spawn::summon(&mut s, Kind::PiglinBrute, [30.5, 64.0, 30.5]);
    let m = s.ents.get(b).unwrap();
    assert_eq!(m.equip[0].as_ref().map(|i| i.id.as_str()), Some("golden_axe"));
    assert!(matches!(m.brain.as_ref().unwrap().get(Mem::Home), Some(MemVal::Global(g)) if g.pos == [30, 64, 30]));
    assert_eq!(nether::xp_reward(m), Some(20));
}

/// PiglinAi.mobInteract and the bartering: an adult takes one gold ingot to admire it; when admiring ends it throws the
/// piglin_bartering table's items.
#[test]
fn u5fam_piglin_barter() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Piglin, [4.5, 64.0, 6.5]);
    let mut m = s.ents.get(id).unwrap().clone();
    if m.baby { s.set_baby(&mut m, false); piglin::piglin_set_baby(&mut m, false); }
    *s.ents.get_mut(id).unwrap() = m;
    at_player(&mut s, [4.5, 64.0, 5.5]);
    s.players[0].inv[36] = Some(Item::new("gold_ingot", 3));
    s.interact_entity(0, id, 0);
    let m = s.ents.get(id).unwrap();
    assert_eq!(m.equip[1].as_ref().map(|i| (i.id.as_str(), i.n)), Some(("gold_ingot", 1)));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(2));
    assert!(m.brain.as_ref().unwrap().has(Mem::AdmiringItem));
    let table: Vec<&str> = vec!["book", "iron_boots", "potion", "splash_potion", "iron_nugget", "ender_pearl", "string", "quartz", "obsidian", "crying_obsidian",
        "fire_charge", "leather", "soul_sand", "nether_brick", "spectral_arrow", "gravel", "blackstone"];
    let pm = s.ents.get(id).unwrap().clone();
    for _ in 0..40 { let v = piglin::barter_items(&mut s, &pm); assert!(!v.is_empty() && v.iter().all(|i| table.contains(&i.id.as_str())), "{:?}", v); }
    let before = s.s.fl.items.len();
    let mut m = s.ents.get(id).unwrap().clone();
    let mut br = m.brain.take().unwrap();
    br.erase(Mem::AdmiringItem);
    piglin::stop_holding_offhand(&mut s, &mut m, &mut br, true);
    assert!(m.equip[1].is_none() && s.s.fl.items.len() > before);
}

/// PiglinAi.wantsToPickup: gold while not admiring, no repellents, babies ignore leather, food only when not eaten recently.
#[test]
fn u5fam_piglin_wants() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Piglin, [4.5, 64.0, 4.5], 0.0);
    let mut f = None;
    s.finalize_spawn(&mut m, "structure", &mut f);
    let br = m.brain.take().unwrap();
    assert!(piglin::wants(&s, &m, &br, "gold_ingot") && piglin::wants(&s, &m, &br, "gold_nugget") && piglin::wants(&s, &m, &br, "porkchop"));
    assert!(!piglin::wants(&s, &m, &br, "soul_torch"));
    let mut br2 = br.clone();
    br2.put_expiry(Mem::AteRecently, MemVal::Bool(true), 200);
    assert!(!piglin::wants(&s, &m, &br2, "porkchop"));
    m.equip[1] = Some(Item::new("gold_ingot", 1));
    assert!(!piglin::wants(&s, &m, &br, "gold_ingot") && !piglin::wants(&s, &m, &br, "golden_carrot"));
    m.baby = true;
    assert!(!piglin::wants(&s, &m, &br, "leather"));
    cmd(&mut s, "gamerule mobGriefing false");
    m.equip[1] = None;
    assert!(!piglin::wants(&s, &m, &br, "gold_ingot"));
}

/// AbstractPiglin / Hoglin outside the nether: over 300 ticks the conversion (zombified piglin, zoglin) with Nausea; immune ones stay.
#[test]
fn u5fam_zombification() {
    let mut s = world();
    let p = spawn::summon(&mut s, Kind::Piglin, [4.5, 64.0, 4.5]);
    let h = spawn::summon(&mut s, Kind::Hoglin, [10.5, 64.0, 4.5]);
    let i = spawn::summon(&mut s, Kind::Piglin, [4.5, 64.0, 10.5]);
    s.ents.get_mut(i).unwrap().neth.as_mut().unwrap().immune = true;
    for id in [p, h] { s.ents.get_mut(id).unwrap().neth.as_mut().unwrap().overworld = 299; }
    s.ents.get_mut(i).unwrap().neth.as_mut().unwrap().overworld = 299;
    for _ in 0..3 { tick(&mut s); }
    assert!(s.ents.get(p).is_none() && s.ents.get(h).is_none() && s.ents.get(i).is_some());
    let z = kinds(&s, Kind::ZombifiedPiglin);
    let zo = kinds(&s, Kind::Zoglin);
    assert_eq!((z.len(), zo.len()), (1, 1));
    assert!(s.ents.get(z[0]).unwrap().fx.has(Eff::Nausea) && s.ents.get(zo[0]).unwrap().fx.has(Eff::Nausea));
    assert_eq!(n(s.ents.get(i).unwrap()).overworld, 0);
    s.s.fl.nether = true;
    let q2 = spawn::summon(&mut s, Kind::Piglin, [14.5, 64.0, 14.5]);
    for _ in 0..3 { tick(&mut s); }
    assert_eq!(n(s.ents.get(q2).unwrap()).overworld, 0);
}

/// HoglinBase.hurtAndThrowTarget: an adult hits for 3 + nextInt(6) and throws (knockback 1 - resistance), a baby hits for 0.5 and does not
/// throw; Hoglin.finalizeSpawn's babies; ageBoundaryReached.
#[test]
fn u5fam_hoglin_attack() {
    let mut s = world();
    let h = spawn::summon(&mut s, Kind::Hoglin, [4.5, 64.0, 4.5]);
    let z = { let b = s.new_mob(Kind::Zombie, [5.5, 64.0, 4.5], 0.0); s.add_mob(b) };
    let mut hm = s.ents.get(h).unwrap().clone();
    if hm.baby { hm.own.age = 0; s.set_baby(&mut hm, false); }
    assert_eq!(hm.a.damage.base, 6.0);
    let t = s.ents.get(z).unwrap().liv();
    let hp = s.ents.get(z).unwrap().hp;
    assert!(s.neth_hurt_target(&mut hm, &t) == Some(true));
    let zm = s.ents.get(z).unwrap();
    let dealt = hp - zm.hp;
    assert!(dealt > 2.5 && dealt < 9.0, "{}", dealt);
    assert!(zm.vel[0] > 0.0 || zm.vel[1] > 0.0);
    assert_eq!(n(&hm).attack_anim, 10);
    let mut baby = s.new_mob(Kind::Hoglin, [8.5, 64.0, 4.5], 0.0);
    s.set_baby_age(&mut baby);
    assert!(baby.baby && baby.a.damage.base == 0.5 && nether::xp_reward(&baby) == Some(3));
    let mut seen_baby = 0;
    for i in 0..40 { let id = spawn::summon(&mut s, Kind::Hoglin, [(i % 8) as f64 * 3.0 + 0.5, 64.0, 20.5 + (i / 8) as f64 * 3.0]); if s.ents.get(id).unwrap().baby { seen_baby += 1; } }
    assert!(seen_baby > 1 && seen_baby < 20, "{}", seen_baby);
}

/// HoglinAi.wasHurtBy: the attacker becomes the attack target for 200 ticks (pacified and breeding erased); the zoglin's retaliation.
#[test]
fn u5fam_hoglin_and_piglin_hurt() {
    let mut s = world();
    at_player(&mut s, [6.5, 64.0, 4.5]);
    let h = spawn::summon(&mut s, Kind::Hoglin, [4.5, 64.0, 4.5]);
    let mut m = s.ents.get(h).unwrap().clone();
    if m.baby { m.own.age = 0; s.set_baby(&mut m, false); }
    m.brain.as_mut().unwrap().put(Mem::Pacified, MemVal::Bool(true));
    let src = player_src(&s);
    assert!(s.mob_hurt(&mut m, 1.0, src));
    let br = m.brain.as_ref().unwrap();
    assert!(br.is_entity(Mem::AttackTarget, s.players[0].eid) && br.ttl(Mem::AttackTarget) == 200 && !br.has(Mem::Pacified));
    let p = spawn::summon(&mut s, Kind::Piglin, [4.5, 64.0, 8.5]);
    let mut pm = s.ents.get(p).unwrap().clone();
    if pm.baby { s.set_baby(&mut pm, false); piglin::piglin_set_baby(&mut pm, false); }
    pm.invul = 0;
    assert!(s.mob_hurt(&mut pm, 1.0, src));
    let br = pm.brain.as_ref().unwrap();
    assert!(br.is_entity(Mem::AngryAt, s.players[0].eid) && br.has(Mem::AdmiringDisabled));
    let zg = s.new_mob(Kind::Zoglin, [2.5, 64.0, 4.5], 0.0);
    let zid = s.add_mob(zg);
    let mut zm = s.ents.get(zid).unwrap().clone();
    assert!(s.mob_hurt(&mut zm, 1.0, src));
    assert!(zm.brain.as_ref().unwrap().is_entity(Mem::AttackTarget, s.players[0].eid));
}

/// Strider: cold out of lava (suffocating, the speed modifier), warm in lava; the walk target values, the IN_LAVA placement and the spawn
/// rule (lava up to air); it stands on a lava source (the stable half shape) instead of sinking.
#[test]
fn u5fam_strider_lava() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Strider, [4.5, 64.0, 4.5]);
    for _ in 0..3 { tick(&mut s); }
    let m = s.ents.get(id).unwrap();
    assert!(n(m).suffocating && m.a.speed.has("suffocating"));
    for x in 8..13 { for z in 8..13 { cmd(&mut s, &format!("setblock {} 63 {} minecraft:lava", x, z)); } }
    assert_eq!(nether::placement(&s, Kind::Strider, [10, 63, 10]), Some(true));
    assert_eq!(nether::placement(&s, Kind::Strider, [10, 64, 10]), Some(false));
    assert_eq!(nether::spawn_rules(&mut s, Kind::Strider, [10, 63, 10], "natural"), Some(true));
    let m = s.ents.get(id).unwrap().clone();
    assert_eq!(nether::walk_target(&mut s, &m, [10, 63, 10]), Some(10.0));
    assert_eq!(nether::walk_target(&mut s, &m, [4, 64, 4]), Some(0.0));
    let w = spawn::summon(&mut s, Kind::Strider, [10.5, 63.5, 10.5]);
    for _ in 0..20 { tick(&mut s); }
    let m = s.ents.get(w).unwrap();
    assert!(!n(m).suffocating && !m.a.speed.has("suffocating"));
    assert!(m.pos[1] >= 63.4, "{}", m.pos[1]);
}

/// Spawn rules: piglins and hoglins never on nether wart blocks; the ghast 1 in 20 and not in peaceful; the blaze any light.
#[test]
fn u5fam_spawn_rules() {
    let mut s = world();
    cmd(&mut s, "setblock 3 63 3 minecraft:nether_wart_block");
    assert_eq!(nether::spawn_rules(&mut s, Kind::Piglin, [3, 64, 3], "natural"), Some(false));
    assert_eq!(nether::spawn_rules(&mut s, Kind::Hoglin, [5, 64, 5], "natural"), Some(true));
    assert_eq!(nether::spawn_rules(&mut s, Kind::Blaze, [5, 64, 5], "natural"), Some(true));
    let ok = (0..400).filter(|_| nether::spawn_rules(&mut s, Kind::Ghast, [5, 64, 5], "natural") == Some(true)).count();
    assert!(ok > 5 && ok < 45, "{}", ok);
    s.difficulty = 0;
    assert_eq!(nether::spawn_rules(&mut s, Kind::Blaze, [5, 64, 5], "natural"), Some(false));
    assert_eq!(nether::spawn_rules(&mut s, Kind::Zombie, [5, 64, 5], "natural"), None);
}

/// The entity data of the family: Blaze's flags, Ghast's charging, Piglin's immunity / baby / crossbow / dancing, Strider's boost /
/// suffocating / saddle; read back from saved data.
#[test]
fn u5fam_entity_data_and_save() {
    let mut s = world();
    let mut b = s.new_mob(Kind::Blaze, [4.5, 64.0, 4.5], 0.0);
    nether::set_charged(&mut b, true);
    let j = s.neth_meta(&b, true);
    assert_eq!(j.len(), 1);
    let mut st = s.new_mob(Kind::Strider, [4.5, 64.0, 4.5], 0.0);
    assert!(s.neth_meta(&st, true).is_empty());
    assert_eq!(s.neth_meta(&st, false).len(), 4);
    use crate::nbt::N;
    let t = N::Comp(vec![("Saddle".into(), N::Byte(1))]);
    s.neth_read(&mut st, &t);
    assert!(st.own.saddle);
    let mut p = s.new_mob(Kind::Piglin, [4.5, 64.0, 4.5], 0.0);
    let t = N::Comp(vec![("IsBaby".into(), N::Byte(1)), ("IsImmuneToZombification".into(), N::Byte(1)), ("TimeInOverworld".into(), N::Int(42)), ("CannotHunt".into(), N::Byte(1))]);
    s.neth_read(&mut p, &t);
    assert!(p.baby && n(&p).immune && n(&p).overworld == 42 && n(&p).cannot_hunt && p.eye == 0.97);
    assert_eq!(s.neth_meta(&p, true).len(), 2);
}

/// Strider riding: a saddled strider takes a player, who steers it with a warped fungus on a stick and boosts it (140-980 ticks).
#[test]
fn u5fam_strider_ride_and_boost() {
    let mut s = world();
    at_player(&mut s, [4.5, 64.0, 5.5]);
    let id = spawn::summon(&mut s, Kind::Strider, [4.5, 64.0, 4.5]);
    s.eject_passengers(id);
    { let m = s.ents.get_mut(id).unwrap(); if m.baby { m.own.age = 0; m.baby = false; } m.own.saddle = false; }
    s.players[0].inv[36] = Some(Item::new("saddle", 1));
    s.interact_entity(0, id, 0);
    assert!(s.ents.get(id).unwrap().own.saddle && s.players[0].inv[36].is_none());
    s.players[0].inv[36] = Some(Item::new("warped_fungus_on_a_stick", 1));
    s.interact_entity(0, id, 0);
    let e = s.players[0].eid;
    assert_eq!(s.vehicle_id(e), Some(id));
    assert_eq!(s.controlling_passenger(id), Some(e));
    assert!(s.strider_boost(0, 36));
    let m = s.ents.get(id).unwrap();
    assert!(m.own.boosting && (140..=980).contains(&m.own.boost_total));
    assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.c.damage), Some(1));
}

/// Mob.aiStep's pickup: a piglin takes a gold ingot from the ground into its off hand and admires it (ADMIRING_ITEM 119); breaking a gold
/// block next to it (GUARDED_BY_PIGLINS, Block.playerWillDestroy) makes it angry at the player.
#[test]
fn u5fam_piglin_pickup_and_guarded_blocks() {
    let mut s = world();
    at_player(&mut s, [8.5, 64.0, 4.5]);
    let mut m = s.new_mob(Kind::Piglin, [4.5, 64.0, 4.5], 0.0);
    let mut f = None;
    s.finalize_spawn(&mut m, "structure", &mut f);
    let id = s.add_mob(m);
    crate::fluid::spawn(&mut s.s, "gold_ingot", 1, [4.5, 64.0, 5.0], [0.0; 3], 0);
    for _ in 0..3 { tick(&mut s); }
    let m = s.ents.get(id).unwrap();
    assert_eq!(m.equip[1].as_ref().map(|i| i.id.as_str()), Some("gold_ingot"));
    assert!(m.brain.as_ref().unwrap().has(Mem::AdmiringItem) && m.persistent == false);
    // an admiring piglin is not idle: only the idle one turns on the player
    let mut m2 = s.new_mob(Kind::Piglin, [8.5, 64.0, 7.5], 0.0);
    let mut f = None;
    s.finalize_spawn(&mut m2, "structure", &mut f);
    let id2 = s.add_mob(m2);
    cmd(&mut s, "setblock 7 64 4 minecraft:gold_block");
    s.players[0].inv[36] = Some(Item::new("iron_pickaxe", 1));
    assert!(s.destroy(0, [7, 64, 4]));
    let e = s.players[0].eid;
    assert!(s.ents.get(id2).unwrap().brain.as_ref().unwrap().is_entity(Mem::AngryAt, e));
    assert!(!s.ents.get(id).unwrap().brain.as_ref().unwrap().has(Mem::AngryAt));
}
