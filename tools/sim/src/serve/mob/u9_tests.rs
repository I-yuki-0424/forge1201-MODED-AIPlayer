//! Unit U9's checks against vanilla 1.21.1 (weather, lightning, the skeleton trap, enchantments on mobs and loot). Every name carries u9fam.
use super::super::items::Item;
use super::super::tests::{cmd, q};
use super::tests::flat;
use super::*;
use crate::json::J;
use crate::weather;

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
fn tick(s: &mut Server) -> J { q(s, r#"{"op":"tick"}"#) }
fn kinds(s: &Server, k: Kind) -> Vec<i32> { s.ents.live().filter(|m| m.kind == k).map(|m| m.id).collect() }
fn put(s: &mut Server, p: [i32; 3], st: &str) { let id = crate::redstone::state(&s.d.clone(), st, &[]); crate::redstone::level_set(&mut s.s, p, id, 3); }
fn put_state(s: &mut Server, p: [i32; 3], name: &str, kv: &[(&str, &str)]) { let id = crate::redstone::state(&s.d.clone(), name, kv); crate::redstone::level_set(&mut s.s, p, id, 3); }
fn spawn(s: &mut Server, k: Kind, p: [f64; 3]) -> i32 { let m = s.new_mob(k, p, 0.0); s.add_mob(m) }
fn rain(s: &mut Server) { s.s.rt.wx.load(0, 100000, true, 100000, false); }
fn reasons(out: &J) -> Vec<(String, f64)> {
    out.get("out").arr().iter().filter(|p| p.at(1).s() == "game_state_change").map(|p| (p.at(2).get("reason").s().to_string(), p.at(2).get("gameMode").f())).collect()
}

/// WeatherCommand: the given durations set rain and thunder time together, the defaults are drawn from the level's random
/// (UniformInt 12000..180000 for clear), the answers are vanilla's.
#[test]
fn u9fam_weather_command_parameters() {
    let mut s = world();
    assert_eq!(cmd(&mut s, "weather rain 100"), "Set the weather to rain");
    let w = &s.s.rt.wx;
    assert_eq!((w.clear_time, w.rain_time, w.thunder_time, w.raining, w.thundering), (0, 100, 100, true, false));
    assert_eq!(cmd(&mut s, "weather thunder 1d"), "Set the weather to rain & thunder");
    assert_eq!((s.s.rt.wx.rain_time, s.s.rt.wx.thundering), (24000, true));
    let mut r = s.s.rt.random.clone();
    assert_eq!(cmd(&mut s, "weather clear"), "Set the weather to clear");
    assert_eq!(s.s.rt.wx.clear_time, weather::sample(&mut r, weather::RAIN_DELAY));
    assert!(!s.s.rt.wx.raining && s.s.rt.wx.rain_time == 0);
    assert_eq!(super::lightning::time_arg("3s"), Some(60));
}
/// The rain level climbs 0.01 a tick with a rain_level_change each tick; the 21st step crosses 0.2 and sends start_raining with both
/// levels; a joining player is told while it rains.
#[test]
fn u9fam_rain_events_to_players() {
    let mut s = world();
    cmd(&mut s, "weather rain 100000");
    let mut seen = vec![];
    for _ in 0..25 { let o = tick(&mut s); seen.extend(reasons(&o)); }
    assert!(seen.iter().any(|r| r.0 == "rain_level_change"));
    let k = seen.iter().position(|r| r.0 == "start_raining").expect("start_raining");
    assert_eq!(seen[k + 1].0, "rain_level_change");
    assert_eq!(seen[k + 2].0, "thunder_level_change");
    assert!(s.s.rt.wx.is_raining());
    let o = q(&mut s, r#"{"op":"join","p":"B"}"#);
    let r = reasons(&o);
    assert_eq!(r.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["start_raining", "rain_level_change", "thunder_level_change", "level_chunks_load_start"]);
}
/// Level.isRainingAt: open sky over the ground rains (plains), a roof stops it, and the sky darkens with rain (skyDarken 3 at noon).
#[test]
fn u9fam_raining_at_and_roof() {
    let mut s = world();
    assert!(!weather::raining_at(&mut s.s, [3, 64, 3]));
    rain(&mut s);
    assert!(weather::raining_at(&mut s.s, [3, 64, 3]));
    put(&mut s, [3, 70, 3], "stone");
    crate::light::run(&mut s.s);
    assert!(!weather::raining_at(&mut s.s, [3, 64, 3]));
    assert_eq!(weather::sky_darken(6000, &s.s.rt.wx), 3);
    assert!(s.is_day());
}
/// findLightningTargetAround: a lightning rod that tops its column wins (the cell above it); else a living entity under the open sky in
/// the column box; else the MOTION_BLOCKING height.
#[test]
fn u9fam_lightning_target() {
    let mut s = world();
    s.players[0].pos = [40.0, 64.0, 40.0];
    assert_eq!(s.lightning_target([5, 0, 5]), [5, 64, 5]);
    let pig = spawn(&mut s, Kind::Pig, [6.5, 64.0, 5.5]);
    assert_eq!(s.lightning_target([5, 0, 5]), [6, 64, 5], "the pig is in the inflated column box");
    s.ents.get_mut(pig).map(|m| m.removed = true);
    s.sweep_ents();
    put(&mut s, [10, 64, 10], "lightning_rod");
    assert_eq!(s.lightning_target([5, 0, 5]), [10, 65, 10]);
}
/// LightningBolt: a pig becomes a zombified piglin with a golden sword (persistent, not finalized), a villager a witch, a creeper is
/// powered and burns; the bolt sets fire on normal difficulty; an item entity in the box is gone.
#[test]
fn u9fam_bolt_thunder_hits() {
    let mut s = world();
    s.players[0].pos = [40.0, 64.0, 40.0];
    let pig = spawn(&mut s, Kind::Pig, [3.5, 64.0, 3.5]);
    let vil = spawn(&mut s, Kind::Villager, [4.5, 64.0, 3.5]);
    let cr = spawn(&mut s, Kind::Creeper, [2.5, 64.0, 3.5]);
    let it = crate::fluid::spawn(&mut s.s, "stone", 1, [3.5, 64.0, 4.5], [0.0; 3], 10);
    s.add_bolt([3.5, 64.0, 3.5], false, None);
    s.tick_bolts();
    s.sweep_ents();
    assert!(s.ents.get(pig).is_none() && s.ents.get(vil).is_none());
    let zp = kinds(&s, Kind::ZombifiedPiglin);
    assert_eq!(zp.len(), 1);
    let z = s.ents.get(zp[0]).expect("zp");
    assert!(z.persistent && z.equip[0].as_ref().map_or(false, |i| i.id == "golden_sword"));
    assert_eq!(kinds(&s, Kind::Witch).len(), 1);
    let c = s.ents.get(cr).expect("creeper");
    assert!(c.own.powered && c.fire > 0 && c.hp < c.max_hp());
    assert_eq!(s.name_at([3, 64, 3]), "fire");
    assert!(s.s.fl.items.iter().all(|e| e.id != it || e.n == 0));
}
/// Peaceful: Pig.thunderHit falls back to Entity's (5 damage, fire) and no conversion happens.
#[test]
fn u9fam_peaceful_no_conversion() {
    let mut s = world();
    s.difficulty = 0;
    s.players[0].pos = [40.0, 64.0, 40.0];
    let pig = spawn(&mut s, Kind::Pig, [3.5, 64.0, 3.5]);
    s.add_bolt([3.5, 64.0, 3.5], false, None);
    s.tick_bolts();
    let p = s.ents.get(pig).expect("pig");
    assert!(!p.removed && p.hp == 5.0 && p.fire > 0);
    assert_eq!(s.name_at([3, 64, 3]), "air", "no fire on peaceful");
}
/// The bolt's life: struck on its first two ticks, then the flashes (life < -nextInt(10)), gone with no flashes left; a visual bolt
/// hurts nothing.
#[test]
fn u9fam_bolt_life_and_visual() {
    let mut s = world();
    s.players[0].pos = [40.0, 64.0, 40.0];
    let pig = spawn(&mut s, Kind::Pig, [3.5, 64.0, 3.5]);
    s.difficulty = 0;
    let id = s.add_bolt([3.5, 64.0, 3.5], true, None);
    let mut n = 0;
    while s.ents.sky.bolts.iter().any(|b| b.id == id) && n < 200 { s.tick_bolts(); n += 1; }
    assert!(n >= 3 && n < 200, "{}", n);
    assert_eq!(s.ents.get(pig).map(|m| m.hp), Some(10.0));
    let b = s.add_bolt([3.5, 64.0, 3.5], false, None);
    let fl = s.ents.sky.bolts.iter().find(|x| x.id == b).map(|x| x.flashes).unwrap_or(0);
    assert!((1..=3).contains(&fl));
}
/// The strike on a lightning rod powers it (15 for 8 ticks) and scrapes the copper under it back to unaffected; the random walks
/// scrape oxidized neighbours by one age.
#[test]
fn u9fam_rod_and_copper() {
    let mut s = world();
    s.players[0].pos = [40.0, 64.0, 40.0];
    put(&mut s, [5, 64, 5], "oxidized_copper");
    put_state(&mut s, [5, 65, 5], "lightning_rod", &[("facing", "up")]);
    for x in 4..=6 { for z in 4..=6 { if (x, z) != (5, 5) { put(&mut s, [x, 64, z], "oxidized_cut_copper"); } } }
    s.add_bolt([5.5, 66.0, 5.5], false, None);
    s.tick_bolts();
    assert_eq!(s.name_at([5, 64, 5]), "copper_block");
    let rod = crate::redstone::get(&s.s, [5, 65, 5]);
    assert_eq!(crate::redstone::pr(&s.d, rod, "powered"), "true");
    let scraped = (4..=6).flat_map(|x| (4..=6).map(move |z| [x, 64, z])).filter(|p| *p != [5, 64, 5] && s.name_at(*p) != "oxidized_cut_copper").count();
    assert!(scraped >= 1);
}
/// SkeletonHorse's trap: with a player within 10 the trap goal fires: the trap horse is tamed with a skeleton rider, three more skeleton
/// horsemen join, every skeleton wears a helmet and is persistent.
#[test]
fn u9fam_skeleton_trap_horsemen() {
    let mut s = world();
    let mut h = s.new_mob(Kind::SkeletonHorse, [3.5, 64.0, 3.5], 0.0);
    lightning::set_trap(&mut h, true);
    let hid = s.add_mob(h);
    s.players[0].pos = [6.5, 64.0, 3.5];
    for _ in 0..4 { tick(&mut s); }
    assert_eq!(kinds(&s, Kind::SkeletonHorse).len(), 4);
    let sk = kinds(&s, Kind::Skeleton);
    assert_eq!(sk.len(), 4);
    assert!(sk.iter().all(|id| s.ents.get(*id).map_or(false, |m| m.persistent && m.equip[5].is_some())));
    assert!(sk.iter().all(|id| s.vehicle_id(*id).is_some()));
    let t = s.ents.get(hid).expect("trap horse");
    assert!(!horse::hb_trap(t) && horse::tamed(t));
    assert_eq!(s.passengers_of(hid).len(), 1);
}
/// tickPrecipitation in a snowy biome: snow on the ground while it rains (one layer: snowAccumulationHeight 1), ice on open still water
/// (shouldFreeze needs no rain); an empty cauldron fills with powder snow at 1 in 10.
#[test]
fn u9fam_snow_ice_and_cauldron() {
    let mut s = world();
    let mut b = spawn::Biomes::default();
    b.names = vec!["snowy_plains".into()];
    for cx in -1..=1 { for cz in -1..=1 { b.map.insert((cx, cz), vec![[0u16; 64]; crate::tile::SECS]); } }
    s.s.rt.wx.biomes = b; s.s.rt.wx.snow_height = 1;
    put_state(&mut s, [8, 63, 8], "water", &[("level", "0")]);
    crate::light::run(&mut s.s);
    weather::tick_precipitation(&mut s.s, [8, 0, 8]);
    assert_eq!(s.name_at([8, 63, 8]), "ice");
    weather::tick_precipitation(&mut s.s, [2, 0, 2]);
    assert_eq!(s.name_at([2, 64, 2]), "air", "no snow without rain");
    rain(&mut s);
    weather::tick_precipitation(&mut s.s, [2, 0, 2]);
    assert_eq!(s.name_at([2, 64, 2]), "snow");
    weather::tick_precipitation(&mut s.s, [2, 0, 2]);
    assert_eq!(crate::redstone::pr(&s.d, crate::redstone::get(&s.s, [2, 64, 2]), "layers"), "1", "the height rule caps it");
    put(&mut s, [5, 64, 5], "cauldron");
    let mut n = 0;
    while s.name_at([5, 64, 5]) == "cauldron" && n < 500 { weather::handle_precipitation(&mut s.s, [5, 64, 5], weather::Precip::Snow); n += 1; }
    assert_eq!(s.name_at([5, 64, 5]), "powder_snow_cauldron");
}
/// The rain: a burning zombie under the open sky is put out; fire next to the rain goes out in its tick.
#[test]
fn u9fam_rain_puts_out_fire() {
    let mut s = world();
    s.players[0].pos = [40.0, 64.0, 40.0];
    rain(&mut s);
    let z = spawn(&mut s, Kind::Zombie, [3.5, 64.0, 3.5]);
    if let Some(m) = s.ents.get_mut(z) { m.fire = 100; m.persistent = true; }
    tick(&mut s);
    assert!(s.ents.get(z).map_or(false, |m| m.fire <= 0));
    let mut out = 0;
    for k in 0..40 {
        put(&mut s, [10, 64, 10 + (k % 3)], "fire");
        let st = crate::redstone::get(&s.s, [10, 64, 10 + (k % 3)]);
        crate::fire::tick(&mut s.s, [10, 64, 10 + (k % 3)], st);
        if s.name_at([10, 64, 10 + (k % 3)]) != "fire" { out += 1; }
    }
    assert!(out > 0);
}
/// Mob.enchantSpawnedEquipment: a passed roll enchants the item from MOB_SPAWN_EQUIPMENT with what the item supports; the raid buffs give
/// the vindicator's axe sharpness.
#[test]
fn u9fam_mob_equipment_enchanted() {
    let mut s = world();
    let mut m = s.new_mob(Kind::Zombie, [0.5, 64.0, 0.5], 0.0);
    m.equip[0] = Some(Item::new("iron_sword", 1));
    m.equip[5] = Some(Item::new("iron_helmet", 1));
    s.enchant_spawned(&mut m, 0, 1.0, 1.0);
    s.enchant_spawned(&mut m, 5, 1.0, 1.0);
    let sw = m.equip[0].clone().expect("sword");
    assert!(!sw.c.ench.is_empty());
    assert!(sw.c.ench.iter().all(|e| enchant::can_enchant(enchant::def(&e.0).expect("def"), "iron_sword")));
    assert!(m.equip[5].as_ref().map_or(false, |h| !h.c.ench.is_empty()));
    // special 0: the roll fails, no draw of the provider
    let mut m2 = s.new_mob(Kind::Zombie, [0.5, 64.0, 0.5], 0.0);
    m2.equip[0] = Some(Item::new("iron_sword", 1));
    s.enchant_spawned(&mut m2, 0, 0.25, 0.0);
    assert!(m2.equip[0].as_ref().map_or(false, |i| i.c.ench.is_empty()));
}
/// A sword with sharpness V hits a zombie for 3 more than a plain one at full strength; protection IV on a player cuts a mob's hit.
#[test]
fn u9fam_sharpness_and_protection_in_combat() {
    let mut s = world();
    s.players[0].pos = [0.5, 64.0, 0.5];
    let a = spawn(&mut s, Kind::Zombie, [1.5, 64.0, 0.5]);
    let b = spawn(&mut s, Kind::Zombie, [1.5, 64.0, 2.5]);
    let held = 36 + s.players[0].held.min(8);
    s.players[0].inv[held] = Some(Item::new("iron_sword", 1));
    s.players[0].attack_ticker = 100;
    s.player_attack(0, a);
    let mut sh = Item::new("iron_sword", 1); sh.c.ench = vec![("sharpness".into(), 5)];
    s.players[0].inv[held] = Some(sh);
    s.players[0].attack_ticker = 100;
    s.player_attack(0, b);
    let (ha, hb) = (s.ents.get(a).map_or(0.0, |m| m.hp), s.ents.get(b).map_or(0.0, |m| m.hp));
    assert!(ha - hb > 2.5 && ha - hb <= 3.0, "{} {}", ha, hb);   // 3 before the zombie\'s armour
    let src = || Src { ty: "mob_attack", attacker: Some(a), direct: Some(a), pos: None, direct_vel: None };
    let hp0 = s.players[0].hp;
    s.player_hurt(0, 10.0, src());
    let plain = hp0 - s.players[0].hp;
    s.players[0].hp = 20.0; s.players[0].invulnerable_time = 0;
    let mut c = Item::new("leather_boots", 1); c.c.ench = vec![("protection".into(), 4)];
    s.players[0].inv[8] = Some(c);
    s.player_hurt(0, 10.0, src());
    let prot = 20.0 - s.players[0].hp;
    assert!(prot < plain, "{} {}", prot, plain);
}
/// enchant_with_levels on a book from a loot function: an enchanted book with stored enchantments from the options.
#[test]
fn u9fam_loot_enchant_functions() {
    let mut r = crate::jrand::JRandom::new(11);
    let mut b = Item::new("book", 1);
    let pool = enchant::options_of(&crate::json::J::st("#minecraft:on_random_loot"));
    assert!(pool.len() > 30 && pool.contains(&"mending"));
    enchant::enchant_item(&mut r, &mut b, 30, &pool);
    assert_eq!(b.id, "enchanted_book");
    assert!(!b.c.stored.is_empty());
}
/// WanderingTrader.updateTrades: five distinct level-1 listings drawn without replacement, then one of the six level-2 ones, as
/// ItemsForEmeralds (emerald cost, count, uses, xp 1, multiplier 0.05).
#[test]
fn u9fam_trader_trades() {
    let o = trader::update_trades(&mut crate::jrand::JRandom::new(5));
    assert_eq!(o.len(), 6);
    for x in &o[..5] { assert!(trader::TRADES_1.iter().any(|t| t.0 == x.result.id && t.1 == x.a.n && t.2 == x.result.n && t.3 == x.max_uses)); assert_eq!((x.xp, x.pm, x.a.item.as_str()), (1, 0.05, "emerald")); }
    assert!(trader::TRADES_2.iter().any(|t| t.0 == o[5].result.id));
    let mut ids: Vec<&str> = o[..5].iter().map(|x| x.result.id.as_str()).collect(); ids.sort(); ids.dedup();
    assert_eq!(ids.len(), 5);
    // the first pick by hand: nextInt(64) into the listing
    let mut r = crate::jrand::JRandom::new(5);
    assert_eq!(o[0].result.id, trader::TRADES_1[r.next_int_b(64) as usize].0);
}
/// WanderingTraderSpawner.tick: 1200-tick steps of the spawn delay; at 0 the delay restarts at 24000 and the chance climbs by 25 (to 75)
/// unless the trader spawned; doTraderSpawning off stops it all.
#[test]
fn u9fam_trader_spawner_cycle() {
    let mut s = flat(7);
    s.ents.traders.spawner.spawn_delay = 2400;
    for _ in 0..1199 { s.trader_spawner_tick(); }
    assert_eq!((s.ents.traders.spawner.spawn_delay, s.ents.traders.spawner.tick_delay), (2400, 1));
    s.trader_spawner_tick();
    assert_eq!((s.ents.traders.spawner.spawn_delay, s.ents.traders.spawner.tick_delay), (1200, 1200));
    for _ in 0..1200 { s.trader_spawner_tick(); }
    assert_eq!(s.ents.traders.spawner.spawn_delay, 24000);
    let c = s.ents.traders.spawner.chance;
    assert!(c == 50 || c == 25, "{}", c);
    cmd(&mut s, "gamerule doTraderSpawning false");
    let t = s.ents.traders.spawner.tick_delay;
    s.trader_spawner_tick();
    assert_eq!(s.ents.traders.spawner.tick_delay, t);
    let mut sp = trader::Spawner::default(); sp.load(0, 0);
    assert_eq!((sp.spawn_delay, sp.chance), (24000, 25));
}
/// WanderingTraderSpawner.spawn: the trader on the surface near the player with despawnDelay 48000 and its wander target, persistent;
/// the trader llamas next to it; maybeDespawn discards it when the delay runs out.
#[test]
fn u9fam_trader_spawn_and_despawn() {
    let mut s = flat(7);
    let mut ok = false;
    for _ in 0..300 { if s.trader_spawn() && !kinds(&s, Kind::WanderingTrader).is_empty() { ok = true; break; } }
    assert!(ok);
    let id = kinds(&s, Kind::WanderingTrader)[0];
    let m = s.ents.get(id).expect("trader");
    assert!(m.persistent && m.pos[1] == 64.0 && (m.pos[0] - m.pos[0].floor() - 0.5).abs() < 1e-9);
    let t = s.ents.traders.traders.get(&id).expect("state");
    assert_eq!((t.despawn, t.wander.is_some(), t.restrict.map(|r| r.1)), (48000, true, Some(16)));
    assert!(kinds(&s, Kind::TraderLlama).len() <= 2);
    if let Some(t) = s.ents.traders.traders.get_mut(&id) { t.despawn = 2; }
    s.players[0].pos = [0.5, 64.0, 0.5];
    for _ in 0..4 { tick(&mut s); }
    assert!(s.ents.get(id).is_none());
}
/// A bell rung by a redstone rising edge: villagers within 32 hear it (HEARD_BELL_TIME = the game time), a raider within 48 makes it
/// resonate from tick 5 and glows (60 ticks) 40 ticks later.
#[test]
fn u9fam_bell_rings_villagers_and_raiders() {
    let mut s = world();
    s.players[0].pos = [40.0, 64.0, 40.0];
    put_state(&mut s, [3, 64, 3], "bell", &[("attachment", "floor"), ("facing", "north")]);
    let v = spawn(&mut s, Kind::Villager, [6.5, 64.0, 3.5]);
    let pl = spawn(&mut s, Kind::Pillager, [10.5, 64.0, 3.5]);
    put(&mut s, [4, 64, 3], "redstone_block");
    assert_eq!(s.s.rt.bells, vec![[3, 64, 3]]);
    s.bells_rung();
    let now = s.game_time();
    let heard = s.ents.get(v).and_then(|m| m.brain.as_ref()).and_then(|b| match b.get(brain::Mem::HeardBellTime) { Some(brain::MemVal::Long(t)) => Some(*t), _ => None });
    assert_eq!(heard, Some(now));
    for _ in 0..44 { s.tick_bells(); }
    assert!(!s.ents.get(pl).map_or(false, |m| m.fx.has(crate::serve::effect::Eff::Glowing)));
    s.tick_bells();
    assert!(s.ents.get(pl).map_or(false, |m| m.fx.has(crate::serve::effect::Eff::Glowing)));
}
