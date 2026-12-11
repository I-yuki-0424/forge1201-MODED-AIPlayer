//! Fast mode (unit fast-act, TASK-20261211-095, docs/proposed/sim-real/unit-fast-act.md): a Paper-style entity activation range for the mob
//! tick. Off by default (`SIM_FAST=1` or `SIM_ACT=1`; `SIM_ACT_RANGE` blocks, default 48; `SIM_ACT_WAKE` K > 0: a full tick every K ticks).
//!
//! A mob farther than the range (horizontally) from every non-spectator player that is idle (on the ground, standing, not navigating, no
//! target, not hurt, burning, dying, riding, carried, leashed, raiding or a boss) gets the inactive tick instead of Mob.tick. It keeps what
//! decides the far population vanilla's way: Mob.checkDespawn runs as before (the caller's), the idle clock grows as Mob.serverAiStep
//! (+1) and Monster.aiStep (+2 in light, raiders always) grow it, so the 1 in 800 despawn beyond 32 blocks works; the undead's
//! isSunBurnTick is drawn exactly as their aiStep draws it, and a mob set on fire is active (it burns, dies and drops in vanilla's own
//! ticks). It does not move: vanilla's far idle mobs stand too (RandomStrollGoal.canUse refuses once noActionTime >= 100, which only a
//! player within 32 blocks resets). The mob's position, old position and tick count stay consistent, so it resumes Mob.tick on the next
//! tick it is active.
use super::*;

/// The activation range's state, per server (read from the environment once, at Ents::new; tests set `on`).
#[derive(Clone, Debug)]
pub struct Act {
    pub on: bool,
    /// The horizontal range in blocks, and K of the full tick every K ticks (0 = never).
    pub range: f64, pub wake: i32,
    /// Counters: inactive ticks given, active ticks of mobs the range alone would have made inactive (wake-ups).
    pub inactive: u64, pub woken: u64,
}
impl Act {
    pub fn from_env() -> Act {
        let range = std::env::var("SIM_ACT_RANGE").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(48.0);
        let wake = std::env::var("SIM_ACT_WAKE").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0).max(0);
        Act { on: crate::fast::feature("SIM_ACT"), range, wake, inactive: 0, woken: 0 }
    }
}

impl Server {
    /// The mob is outside the activation range of every non-spectator player and idle: it gets `act_tick` this tick.
    pub(super) fn act_inactive(&mut self, m: &Mob) -> bool {
        let r2 = self.ents.act.range * self.ents.act.range;
        if self.players.iter().any(|p| p.gm != 3 && { let (dx, dz) = (p.pos[0] - m.pos[0], p.pos[2] - m.pos[2]); dx * dx + dz * dz <= r2 }) { return false; }
        if m.first_tick || !m.ground || m.dead || m.death_time > 0 || m.hp <= 0.0 || m.fire > 0 || m.hurt_time > 0 || m.invul > 0 { return false; }
        if m.target.is_some() || m.aggressive || m.using.is_some() || m.in_water || m.fh_lava > 0.0 || !m.nav.is_done() { return false; }
        if m.vel[0].abs() >= 0.003 || m.vel[2].abs() >= 0.003 { return false; }
        if m.hurt_by.is_some() || (m.kind == Kind::Creeper && (m.own.swell > 0 || m.own.ignited || m.own.swell_dir > 0)) { return false; }
        if boss::mine(m.kind) || leash::leashed(m) || m.ill.as_ref().map_or(false, |i| i.raid.is_some()) { return false; }
        if self.vehicle_id(m.id).is_some() || self.ents.ride.passengers.get(&m.id).map_or(false, |v| !v.is_empty()) || self.chicken_jockey(m.id) { return false; }
        if let Some(b) = m.brain.as_ref() { if [brain::Mem::AttackTarget, brain::Mem::AngryAt, brain::Mem::HurtBy, brain::Mem::HurtByEntity, brain::Mem::RoarTarget].iter().any(|&k| b.get(k).is_some()) { return false; } }
        let w = self.ents.act.wake;
        if w > 0 && (m.tick_count + m.id).rem_euclid(w) == 0 { self.ents.act.woken += 1; return false; }
        true
    }
    /// The inactive tick (the caller has moved the old position and counted the tick).
    pub(super) fn act_tick(&mut self, m: &mut Mob) {
        self.ents.act.inactive += 1;
        if m.kind.monster() && cave::monster_class(m.kind) {
            // Monster.aiStep's updateNoActionTime
            if illager::idles_fast(m.kind) { m.no_action += 2; } else if self.light_magic(m) > 0.5 { m.no_action += 2; }
        }
        // the undead's aiStep: isSunBurnTick, the helmet's damage or the fire (the mob is active from the next tick on)
        if m.kind.undead() && undead::sun_sensitive(m.kind) && m.alive() && self.sun_burn_tick(m) {
            if let Some(h) = m.equip[5].as_mut() {
                let max = self.d.max_damage(&h.id);
                if max > 0 { let add = m.rng.next_int_b(2); h.c.damage += add as u32; if h.c.damage >= max { m.equip[5] = None; m.dirty.equip = true; } }
            } else if m.fire < 160 { m.fire = 160; m.dirty.flags = true; }
        }
        // Mob.serverAiStep's updateNoActionTime
        m.no_action += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::flat;
    use super::super::*;
    use crate::serve::tests::{cmd, put, q};

    fn tick(s: &mut Server) { q(s, r#"{"op":"tick"}"#); }
    /// FNV-1a over every mob's kind, position, velocity, yaw, health, fire, idle time, tick count, removal and next random draw, and the level's.
    fn mob_hash(s: &Server) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut eat = |v: u64| { for b in v.to_le_bytes() { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); } };
        for m in s.ents.mobs.iter().flatten() {
            eat(m.id as u64); eat(m.kind as u64); for c in m.pos { eat(c.to_bits()); } eat(m.hp.to_bits() as u64);
            eat(m.fire as u64); eat(m.no_action as u64); eat(m.tick_count as u64); eat(m.removed as u64);
            for c in m.vel { eat(c.to_bits()); } eat(m.yaw.to_bits() as u64); eat(m.rng.clone().next_long() as u64);
        }
        eat(s.s.rt.random.clone().next_long() as u64);
        h
    }
    /// A short mob scenario on a flat world: zombies, skeletons, a creeper and cows from 10 to 75 blocks from the player, 300 ticks of
    /// night, then 300 of morning (the undead burn); the player in creative (no fights).
    fn scenario(act: Option<bool>) -> (u64, usize) {
        let mut s = flat(11);
        if let Some(a) = act { s.ents.act.on = a; }
        cmd(&mut s, "difficulty normal");
        cmd(&mut s, "gamemode creative A");
        cmd(&mut s, "time set 13000");
        let spots: [(Kind, f64, f64); 10] = [(Kind::Zombie, 10.5, 0.5), (Kind::Zombie, 0.5, -40.5), (Kind::Zombie, 60.5, 0.5), (Kind::Zombie, -75.5, 3.5),
            (Kind::Skeleton, 0.5, 60.5), (Kind::Skeleton, -50.5, -50.5), (Kind::Creeper, 65.5, 20.5), (Kind::Cow, 55.5, -10.5), (Kind::Cow, -20.5, 20.5), (Kind::Spider, 30.5, 62.5)];
        for (k, x, z) in spots { spawn::summon(&mut s, k, [x, 64.0, z]); }
        for i in 0..12 { let a = i as f64 * 0.52; spawn::summon(&mut s, if i % 3 == 0 { Kind::Cow } else { Kind::Zombie }, [a.cos() * 58.0, 64.0, a.sin() * 58.0]); }
        for _ in 0..300 { tick(&mut s); }
        cmd(&mut s, "time set 1000");
        for _ in 0..300 { tick(&mut s); }
        (mob_hash(&s), s.ents.count())
    }

    /// Switch off: the mob tick is main's, bit for bit (the hash and count were recorded on main eb4fcebe before this unit).
    #[test]
    fn fastact_off_is_untouched() {
        let (h, n) = scenario(Some(false));
        assert_eq!((format!("{:016x}", h), n), ("0e324433fb22d26b".to_string(), 73));
    }

    /// Fast mode is deterministic (the same run twice gives the same mobs and draws) and it does change the far mobs' ticks.
    #[test]
    fn fastact_deterministic() {
        let a = scenario(Some(true));
        let b = scenario(Some(true));
        eprintln!("FASTACT on hash {:016x} mobs {}", a.0, a.1);
        assert_eq!(a, b);
        assert_ne!(a.0, scenario(Some(false)).0);
    }

    /// The range: horizontal distance to the nearest non-spectator player; idle far mobs only; a target wakes one; back in range the mob
    /// resumes Mob.tick with its tick count and old position in step.
    #[test]
    fn fastact_range() {
        let mut s = flat(11);
        s.ents.act.on = true;
        cmd(&mut s, "gamemode creative A");
        cmd(&mut s, "time set 13000");
        let near = spawn::summon(&mut s, Kind::Zombie, [30.5, 64.0, 0.5]);
        let far = spawn::summon(&mut s, Kind::Zombie, [-60.5, 64.0, 0.5]);
        for id in [near, far] { s.ents.get_mut(id).unwrap().persistent = true; }
        for _ in 0..40 { tick(&mut s); }
        let check = |s: &mut Server, id: i32| { let m = s.ents.get(id).unwrap().clone(); s.act_inactive(&m) };
        assert!(!check(&mut s, near), "30 blocks: active");
        assert!(check(&mut s, far), "60 blocks, idle: inactive");
        assert!(s.ents.act.inactive > 0);
        // a spectator next to it does not count
        q(&mut s, r#"{"op":"join","p":"B"}"#); q(&mut s, r#"{"op":"confirm","p":"B","tp":1}"#);
        cmd(&mut s, "gamemode spectator B");
        put(&mut s, 1, -58.5, 64.0, 0.5);
        assert!(check(&mut s, far), "a spectator is no player for the range");
        // a target makes it active
        s.ents.get_mut(far).unwrap().target = Some(near);
        assert!(!check(&mut s, far), "a mob with a target ticks");
        s.ents.get_mut(far).unwrap().target = None;
        // the range is horizontal: a player 60 blocks above is in range
        put(&mut s, 0, -60.5, 124.0, 0.5);
        assert!(!check(&mut s, far), "horizontal range");
        put(&mut s, 0, 0.5, 64.0, 0.5);
        // back in range: it ticks as vanilla, its clocks in step
        let t0 = s.ents.get(far).unwrap().tick_count;
        for _ in 0..10 { tick(&mut s); }
        assert_eq!(s.ents.get(far).unwrap().tick_count, t0 + 10, "inactive ticks count");
        // a player 20 blocks away: active again, vanilla's own tick (checkDespawn's reset within 32, then the AI step's idle count)
        put(&mut s, 0, -40.5, 64.0, 0.5);
        assert!(!check(&mut s, far), "in range again");
        tick(&mut s);
        let m = s.ents.get(far).unwrap();
        assert_eq!(m.tick_count, t0 + 11, "resumed in step");
        assert!(m.no_action <= 3, "ticked as vanilla: {}", m.no_action);
    }

    /// SIM_ACT_WAKE: with K = 21 a far idle mob gets a full tick once every 21 ticks (phase tick count + id) and the inactive tick otherwise.
    #[test]
    fn fastact_wake_every_k() {
        let mut s = flat(11);
        s.ents.act.on = true; s.ents.act.wake = 21;
        cmd(&mut s, "gamemode creative A");
        cmd(&mut s, "time set 13000");
        cmd(&mut s, "gamerule doMobSpawning false");
        let z = spawn::summon(&mut s, Kind::Zombie, [-60.5, 64.0, 0.5]);
        s.ents.get_mut(z).unwrap().persistent = true;
        for _ in 0..40 { tick(&mut s); }
        let (i0, w0) = (s.ents.act.inactive, s.ents.act.woken);
        for _ in 0..420 { tick(&mut s); }
        assert_eq!((s.ents.act.inactive - i0, s.ents.act.woken - w0), (400, 20), "20 full ticks in 420");
    }

    /// An inactive far mob despawns as vanilla's: past 128 blocks at once, between 32 and 128 by the 1 in 800 draw once its idle time is
    /// over 600 (which the inactive tick keeps counting).
    #[test]
    fn fastact_inactive_far_mob_despawns() {
        let mut s = flat(19);
        s.ents.act.on = true;
        cmd(&mut s, "gamemode creative A");
        cmd(&mut s, "time set 13000");
        cmd(&mut s, "gamerule doDaylightCycle false");
        let z = spawn::summon(&mut s, Kind::Zombie, [60.5, 64.0, 0.5]);
        let gone = spawn::summon(&mut s, Kind::Zombie, [140.5, 64.0, 0.5]);
        tick(&mut s);
        assert!(s.ents.get(gone).is_none(), "beyond 128: removed at once");
        let mut t = 0; let mut idle = 0;
        while s.ents.get(z).is_some() && t < 20000 { idle = s.ents.get(z).unwrap().no_action; tick(&mut s); t += 1; }
        assert!(s.ents.get(z).is_none(), "the far zombie despawned ({} ticks)", t);
        assert!(idle > 600 && t > 200, "by the idle draw: idle {} after {} ticks", idle, t);
        assert!(s.ents.act.inactive as i64 >= (t as i64) / 2, "mostly inactive: {} of {}", s.ents.act.inactive, t);
    }

    /// The far undead burn by day: the inactive tick draws isSunBurnTick, the fire makes the zombie active, it burns to death in vanilla's
    /// ticks (as it does with the switch off).
    #[test]
    fn fastact_far_undead_burn_by_day() {
        for on in [false, true] {
            let mut s = flat(11);
            s.ents.act.on = on;
            cmd(&mut s, "gamemode creative A");
            cmd(&mut s, "time set 1000");
            cmd(&mut s, "gamerule doDaylightCycle false");
            let z = spawn::summon(&mut s, Kind::Zombie, [-60.5, 64.0, 0.5]);
            s.ents.get_mut(z).unwrap().persistent = true;
            let mut burnt = false;
            for _ in 0..1200 { tick(&mut s); if s.ents.get(z).map_or(true, |m| m.fire > 0) { burnt = true; } if s.ents.get(z).is_none() { break; } }
            assert!(burnt, "on={}: set on fire", on);
            assert!(s.ents.get(z).map_or(true, |m| m.hp <= 0.0), "on={}: burnt to death", on);
        }
    }

    fn prof_mobs() -> f64 { crate::tprof::report().split(' ').find_map(|kv| kv.strip_prefix("mobs=")).and_then(|v| v.parse().ok()).unwrap_or(f64::NAN) }
    /// The bench (opt-in, run with SIM_PROF=1 for the mob-tick time): a cached CI world (FA_WORLD, default the move_a seed), FA_R chunks
    /// loaded, 4 creative players standing at the corners (+-FA_SPREAD, +-FA_SPREAD) (default 112: four mob-cap groups as move_a's walkers), Normal, from dusk (13000) for FA_TICKS ticks (default 12000: a night and a morning), exact and fast.
    /// Prints `BENCH fastact` lines: wall and mob-tick ms per game second, and every 1200 ticks the mob counts per category, within and
    /// beyond 48 blocks of the players, and the mobs added and removed since the last line (the turnover that frees cap slots).
    #[test]
    #[ignore]
    fn fastact_bench() {
        let w = crate::paths::fixture("FA_WORLD", "sim/worlds/-3948922381433624433");
        if !std::path::Path::new(&format!("{}/region", w)).exists() { println!("SKIP fastact bench: no world at {w} (FA_WORLD or AIP_DATA)"); return; }
        let r: i32 = std::env::var("FA_R").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        let n: i32 = std::env::var("FA_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(12000);
        let sp: i32 = std::env::var("FA_SPREAD").ok().and_then(|v| v.parse().ok()).unwrap_or(112);
        for on in [false, true] {
            let d = std::rc::Rc::new(crate::data::Data::parse(crate::serve::DATA_1211).unwrap());
            let mut s = crate::serve::open(d, &format!("{}/region", w), "", 0, 0, r).unwrap();
            s.ents.act.on = on;
            cmd(&mut s, "difficulty normal");
            for i in 0..4 { let p = format!("B{}", i); q(&mut s, &format!(r#"{{"op":"join","p":"{}"}}"#, p)); q(&mut s, &format!(r#"{{"op":"confirm","p":"{}","tp":1}}"#, p)); cmd(&mut s, &format!("gamemode creative {}", p)); }
            for (i, (x, z)) in [(sp, sp), (-sp, sp), (sp, -sp), (-sp, -sp)].into_iter().enumerate() { let y = crate::weather::motion_blocking(&s.s, x, z); put(&mut s, i, x as f64 + 0.5, y as f64, z as f64 + 0.5); }
            cmd(&mut s, "time set 13000");
            let (m0, t0) = (prof_mobs(), std::time::Instant::now());
            let mode = if on { "fast" } else { "exact" };
            let mut seen: std::collections::HashSet<i32> = s.ents.live().map(|m| m.id).collect();
            for t in 1..=n {
                tick(&mut s);
                if t % 1200 == 0 {
                    let mut c: std::collections::BTreeMap<String, usize> = Default::default();
                    let mut far = 0;
                    for m in s.ents.live() { *c.entry(format!("{:?}", m.kind.cat())).or_default() += 1; if s.players.iter().all(|p| { let (dx, dz) = (p.pos[0] - m.pos[0], p.pos[2] - m.pos[2]); dx * dx + dz * dz > 48.0 * 48.0 }) { far += 1; } }
                    let now: std::collections::HashSet<i32> = s.ents.live().map(|m| m.id).collect();
                    let (added, removed) = (now.difference(&seen).count(), seen.difference(&now).count());
                    seen = now;
                    eprintln!("BENCH fastact {} t={} day={} mobs={} near48={} far48={} added={} removed={} cats={:?} inactive={} woken={}", mode, t, s.day.rem_euclid(24000), s.ents.count(), s.ents.count() - far, far, added, removed, c, s.ents.act.inactive, s.ents.act.woken);
                }
            }
            let (wall, mobs) = (t0.elapsed().as_secs_f64() * 1e3, prof_mobs() - m0);
            let gs = n as f64 / 20.0;
            eprintln!("BENCH fastact {} ticks={} wall_ms_per_game_s={:.1} mob_ms_per_game_s={:.1} inactive={} woken={}", mode, n, wall / gs, mobs / gs, s.ents.act.inactive, s.ents.act.woken);
        }
    }
}
