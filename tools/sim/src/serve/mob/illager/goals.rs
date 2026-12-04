//! The family's goals (goals.rs `G::Ill`): PatrollingMonster.LongDistancePatrolGoal, Raider.ObtainRaidLeaderBannerGoal, PathfindToRaidGoal,
//! Raider.RaiderMoveThroughVillageGoal, Raider.RaiderCelebration, Raider.HoldGroundAttackGoal, RangedCrossbowAttackGoal, RandomStrollGoal,
//! Vindicator.VindicatorBreakDoorGoal (BreakDoorGoal / DoorInteractGoal), Vindicator.VindicatorJohnnyAttackGoal, the spellcasters'
//! SpellcasterCastingSpellGoal and SpellcasterUseSpellGoal (spell.rs performs them), AvoidEntityGoal (the evoker from players), the vex's
//! VexChargeAttackGoal, VexRandomMoveGoal and VexCopyOwnerTargetGoal, the witch's NearestHealableRaiderTargetGoal and
//! NearestAttackableWitchTargetGoal, MoveThroughVillageGoal (zombies), the wandering trader's WanderToPositionGoal and
//! MoveTowardsRestrictionGoal (village.rs).
use super::super::goals::{self, reduced, set_look_at, Cond, Tgt, Want, G, LOOK, MOVE, TARGET};
use super::super::golem::default_random_pos_towards;
use super::super::path::Path;
use super::super::{dist2, Kind, Liv, Mob, Server};
use crate::poi::{Occupancy, PoiType};

#[derive(Clone, Debug)]
pub enum IG {
    /// LongDistancePatrolGoal(0.7, 0.595): cooldownUntil.
    LongPatrol { cooldown: i64 },
    ObtainBanner,
    /// PathfindToRaidGoal: recruitmentTick.
    ToRaid { recruit: i32 },
    /// RaiderMoveThroughVillageGoal(1.05, 1): poiPos, visited, stuck.
    RaidVillage { poi: [i32; 3], visited: Vec<[i32; 3]>, stuck: bool },
    Celebrate,
    /// HoldGroundAttackGoal(10): hostileRadiusSqr.
    HoldGround { r2: f32 },
    /// RangedCrossbowAttackGoal(speed, radius): crossbowState (0 UNCHARGED, 1 CHARGING, 2 CHARGED, 3 READY_TO_ATTACK), seeTime, attackDelay, updatePathDelay.
    Crossbow { speed: f64, r2: f32, state: u8, see: i32, delay: i32, path_delay: i32 },
    /// RandomStrollGoal(speed) (interval 120, DefaultRandomPos 10 / 7).
    Stroll { speed: f64, want: [f64; 3] },
    /// VindicatorBreakDoorGoal: doorPos, doorOpenDirX / Z, passed, breakTime, lastBreakProgress.
    BreakDoor { door: [i32; 3], dir: [f64; 2], passed: bool, time: i32, last: i32 },
    /// VindicatorJohnnyAttackGoal: a NearestAttackableTargetGoal<LivingEntity> (interval 0) while the vindicator is Johnny.
    Johnny(Box<G>),
    /// SpellcasterCastingSpellGoal.
    Casting,
    /// SpellcasterUseSpellGoal of the spell `kind` (1 SUMMON_VEX, 2 FANGS, 3 WOLOLO, 4 DISAPPEAR, 5 BLINDNESS): attackWarmupDelay,
    /// nextAttackTickCount; IllusionerBlindnessSpellGoal.lastTargetId.
    Spell { kind: u8, warmup: i32, next: i32, last_target: Option<i32> },
    /// AvoidEntityGoal<Player>(distance, walk, sprint): toAvoid and the chosen position.
    Avoid { dist: f32, walk: f64, sprint: f64, from: Option<i32>, want: [f64; 3] },
    VexCharge, VexRandom,
    /// VexCopyOwnerTargetGoal (a TargetGoal without must-see).
    CopyOwnerTarget { t: Tgt },
    /// NearestHealableRaiderTargetGoal (interval 500, must see) and NearestAttackableWitchTargetGoal<Player> (interval 10) around their
    /// NearestAttackableTargetGoal.
    HealRaider(Box<G>), WitchAttack(Box<G>),
    /// MoveThroughVillageGoal(speed, onlyAtNight, distanceToPoi, canDealWithDoors): path, poiPos, visited.
    Village { speed: f64, night: bool, dist: i32, path: Option<Path>, poi: [i32; 3], visited: Vec<[i32; 3]> },
    /// WanderingTrader.WanderToPositionGoal(stopDistance 2, speed 0.35) and MoveTowardsRestrictionGoal(0.35).
    TraderWander, Restrict { want: [f64; 3] },
}
impl IG {
    pub fn flags(&self) -> u8 {
        match self {
            IG::LongPatrol { .. } | IG::ObtainBanner | IG::ToRaid { .. } | IG::RaidVillage { .. } | IG::Celebrate | IG::Stroll { .. } | IG::BreakDoor { .. } | IG::Avoid { .. }
                | IG::VexCharge | IG::VexRandom | IG::Village { .. } | IG::TraderWander | IG::Restrict { .. } => MOVE,
            IG::HoldGround { .. } | IG::Crossbow { .. } | IG::Casting => MOVE | LOOK,
            IG::Johnny(_) | IG::CopyOwnerTarget { .. } | IG::HealRaider(_) | IG::WitchAttack(_) => TARGET,
            IG::Spell { .. } => 0,
        }
    }
    pub fn every_tick(&self) -> bool { matches!(self, IG::HoldGround { .. } | IG::Crossbow { .. } | IG::VexCharge) }
}
fn ill(m: &Mob) -> &super::Ill { static D: std::sync::OnceLock<super::Ill> = std::sync::OnceLock::new(); m.ill.as_deref().unwrap_or_else(|| D.get_or_init(super::Ill::default)) }
fn has_active_raid(srv: &Server, m: &Mob) -> bool { ill(m).raid.and_then(|r| srv.ents.ill.raids.get(&r)).map_or(false, |r| r.active) }
fn raid_over(srv: &Server, m: &Mob) -> bool { ill(m).raid.and_then(|r| srv.ents.ill.raids.get(&r)).map_or(true, |r| r.is_over()) }
fn controlled(srv: &Server, m: &Mob) -> bool { srv.controlling_passenger(m.id).is_some() }
fn set_aggressive(m: &mut Mob, b: bool) { if m.aggressive != b { m.aggressive = b; m.dirty.mob_flags = true; } }
fn villages(t: PoiType) -> bool { t.is_village() }

pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut IG) -> bool {
    match g {
        IG::LongPatrol { cooldown } => { let bl = srv.game_time() < *cooldown; let i = ill(m); i.patrolling && m.target.is_none() && !controlled(srv, m) && i.patrol_target.is_some() && !bl }
        IG::ObtainBanner => {
            if !(has_active_raid(srv, m) && !raid_over(srv, m) && super::can_be_leader(m.kind) && !super::is_ominous_banner(&m.equip[5])) { return false; }
            let (rid, wave) = (ill(m).raid.unwrap_or(0), ill(m).wave);
            let leader = srv.ents.ill.raids.get(&rid).and_then(|r| r.leaders.get(&wave).copied());
            if leader.map_or(false, |l| srv.liv(l).map_or(false, |l| l.alive)) { return false; }
            let b = m.bb();
            match srv.banner_items([b[0] - 16.0, b[1] - 8.0, b[2] - 16.0, b[3] + 16.0, b[4] + 8.0, b[5] + 16.0]).first() {
                Some(&(_, p)) => srv.move_to_pos(m, p, 1.15),
                None => false,
            }
        }
        IG::ToRaid { .. } => m.target.is_none() && !controlled(srv, m) && has_active_raid(srv, m) && !raid_over(srv, m) && !srv.s.rt.poi.is_village(m.cell()),
        IG::RaidVillage { poi, visited, .. } => {
            if visited.len() > 2 { visited.remove(0); }
            if !(has_active_raid(srv, m) && !raid_over(srv, m)) { return false; }
            let seen = visited.clone();
            let c = m.cell();
            let p = srv.s.rt.poi.get_random(&|t| t == PoiType::Home, |q| !seen.contains(&q), Occupancy::Any, c, 48, &mut m.rng);
            match p { Some(p) => { *poi = p; m.target.is_none() } None => false }
        }
        IG::Celebrate => m.alive() && m.target.is_none() && ill(m).raid.and_then(|r| srv.ents.ill.raids.get(&r)).map_or(false, |r| r.status == super::raid::St::Loss),
        IG::HoldGround { .. } => {
            let hurt_by_player = m.hurt_by.and_then(|h| srv.liv(h)).map_or(false, |l| l.player.is_some());
            ill(m).raid.is_none() && ill(m).patrolling && m.target.is_some() && !m.aggressive && !hurt_by_player
        }
        IG::Crossbow { .. } => m.target.and_then(|t| srv.liv(t)).map_or(false, |t| t.alive) && holding_crossbow(m),
        IG::Stroll { want, .. } => {
            if controlled(srv, m) || m.no_action >= 100 || m.rng.next_int_b(reduced(120)) != 0 { return false; }
            match goals::default_random_pos(srv, m, 10, 7) { Some(p) => { *want = p; true } None => false }
        }
        IG::BreakDoor { door, dir, .. } => {
            if !has_active_raid(srv, m) || m.rng.next_int_b(reduced(10)) != 0 { return false; }
            let Some(d) = door_on_path(srv, m) else { return false };
            if !srv.rule("mobGriefing") || srv.difficulty < 2 || door_open(srv, d) { return false; }
            *door = d; *dir = [d[0] as f64 + 0.5 - m.pos[0], d[2] as f64 + 0.5 - m.pos[2]];
            true
        }
        IG::Johnny(inner) => ill(m).johnny && johnny_find(srv, m, inner),
        IG::Casting => ill(m).spell_ticks > 0,
        IG::Spell { kind, next, last_target, .. } => super::spell::spell_can_use(srv, m, *kind, *next, last_target),
        IG::Avoid { dist, from, want, .. } => {
            let b = m.bb(); let d = *dist as f64;
            let bx = [b[0] - d, b[1] - 3.0, b[2] - d, b[3] + d, b[4] + 3.0, b[5] + d];
            let c = Cond { los: true, ..Cond::combat(d) };
            let mut best: Option<(f64, Liv)> = None;
            for pi in 0..srv.players.len() {
                let l = srv.player_liv(pi);
                if !super::super::meets(&l.bb(), &bx) || l.creative || l.spectator || !srv.cond_test(m, &c, &l) { continue; }
                let e = dist2(l.pos, m.pos);
                if best.as_ref().map_or(true, |x| e < x.0) { best = Some((e, l)); }
            }
            let Some((_, l)) = best else { return false };
            let away = [2.0 * m.pos[0] - l.pos[0], 2.0 * m.pos[1] - l.pos[1], 2.0 * m.pos[2] - l.pos[2]];
            let Some(v) = default_random_pos_towards(srv, m, 16, 7, away, std::f32::consts::FRAC_PI_2 as f64) else { return false };
            if dist2(l.pos, v) < dist2(l.pos, m.pos) { return false; }
            *from = Some(l.id); *want = v;
            srv.create_path(m, [v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32], 0).is_some()
        }
        IG::VexCharge => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return false };
            t.alive && m.mv.op != 1 && m.rng.next_int_b(reduced(7)) == 0 && dist2(m.pos, t.pos) > 4.0
        }
        IG::VexRandom => m.mv.op != 1 && m.rng.next_int_b(reduced(7)) == 0,
        IG::CopyOwnerTarget { .. } => {
            let Some(o) = ill(m).owner.and_then(|o| srv.ents.get(o)).and_then(|o| o.target) else { return false };
            let Some(l) = srv.liv(o) else { return false };
            let c = Cond { los: false, test_invisible: false, ..Cond::non_combat(-1.0) };
            srv.cond_test(m, &c, &l)
        }
        IG::HealRaider(inner) => {
            if ill(m).heal_cd > 0 || m.rng.next_int_b(2) == 0 { return false; }
            if !has_active_raid(srv, m) { return false; }
            witch_heal_find(srv, m, inner)
        }
        IG::WitchAttack(inner) => ill(m).can_attack && goals::goal_can_use(srv, m, inner),
        IG::Village { .. } => village_can_use(srv, m, g),
        IG::TraderWander | IG::Restrict { .. } => super::village::trader_goal_can_use(srv, m, g),
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut IG) -> bool {
    match g {
        IG::LongPatrol { .. } => can_use(srv, m, g),
        IG::ObtainBanner => can_use(srv, m, g),
        IG::ToRaid { .. } => has_active_raid(srv, m) && !raid_over(srv, m) && !srv.s.rt.poi.is_village(m.cell()),
        IG::RaidVillage { poi, stuck, .. } => {
            if m.nav.is_done() { return false; }
            let c = [poi[0] as f64 + 0.5, poi[1] as f64 + 0.5, poi[2] as f64 + 0.5];
            m.target.is_none() && !(dist2(c, m.pos) < ((m.w + 1.0) as f64).powi(2)) && !*stuck
        }
        IG::Celebrate | IG::HoldGround { .. } => can_use(srv, m, g),
        IG::Crossbow { .. } => m.target.and_then(|t| srv.liv(t)).map_or(false, |t| t.alive) && (holding_crossbow(m) || !m.nav.is_done()) && holding_crossbow(m),
        IG::Stroll { .. } => !m.nav.is_done() && !controlled(srv, m),
        IG::BreakDoor { door, time, .. } => {
            let c = [door[0] as f64 + 0.5, door[1] as f64 + 0.5, door[2] as f64 + 0.5];
            has_active_raid(srv, m) && *time <= 240 && !door_open(srv, *door) && dist2(c, m.pos) < 4.0 && srv.difficulty >= 2
        }
        IG::Johnny(inner) | IG::HealRaider(inner) | IG::WitchAttack(inner) => goals::goal_continue(srv, m, inner),
        IG::Casting => can_use(srv, m, g),
        IG::Spell { kind, warmup, .. } => {
            if *kind == 3 { return ill(m).wololo.is_some() && *warmup > 0; }
            m.target.and_then(|t| srv.liv(t)).map_or(false, |t| t.alive) && *warmup > 0
        }
        IG::Avoid { .. } => !m.nav.is_done(),
        IG::VexCharge => m.mv.op == 1 && ill(m).vex_charging && m.target.and_then(|t| srv.liv(t)).map_or(false, |t| t.alive),
        IG::VexRandom => false,
        IG::CopyOwnerTarget { t } => {
            // TargetGoal.canContinueToUse (must see false: only the range and the unseen memory are not checked)
            let Some(l) = m.target.and_then(|x| srv.liv(x)) else { return false };
            let _ = t;
            let c = Cond { los: false, test_invisible: false, ..Cond::combat(-1.0) };
            l.alive && srv.cond_test(m, &c, &l) && dist2(m.pos, l.pos) <= m.a.follow.value().powi(2)
        }
        IG::Village { poi, dist, .. } => {
            if m.nav.is_done() { return false; }
            let c = [poi[0] as f64 + 0.5, poi[1] as f64 + 0.5, poi[2] as f64 + 0.5];
            !(dist2(c, m.pos) < ((m.w + *dist as f32) as f64).powi(2))
        }
        IG::TraderWander | IG::Restrict { .. } => !m.nav.is_done(),
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut IG) {
    match g {
        IG::RaidVillage { poi, stuck, .. } => { m.no_action = 0; let p = [poi[0] as f64, poi[1] as f64, poi[2] as f64]; srv.move_to_pos(m, p, 1.05); *stuck = false; }
        IG::Celebrate => set_celebrating(m, true),
        IG::HoldGround { .. } => {
            m.nav.stop();
            let t = m.target;
            for id in nearby_raiders(srv, m) { if let Some(o) = srv.ents.get_mut(id) { o.target = t; } }
        }
        IG::Stroll { speed, want } => { let (w, s) = (*want, *speed); srv.move_to_pos(m, w, s); }
        IG::BreakDoor { passed, time, last, .. } => { *passed = false; *time = 0; *last = -1; m.no_action = 0; }
        IG::Johnny(_) | IG::HealRaider(_) | IG::WitchAttack(_) => {
            if matches!(g, IG::HealRaider(_)) { if let Some(i) = m.ill.as_mut() { i.heal_cd = reduced(200); } }
            if matches!(g, IG::Johnny(_)) { m.no_action = 0; }
            if let IG::Johnny(inner) | IG::HealRaider(inner) | IG::WitchAttack(inner) = g { goals::goal_start(srv, m, inner); }
        }
        IG::Casting => m.nav.stop(),
        IG::Spell { kind, warmup, next, last_target } => super::spell::spell_start(srv, m, *kind, warmup, next, last_target),
        IG::Avoid { walk, want, .. } => { let (w, s) = (*want, *walk); let p = srv.create_path(m, [w[0].floor() as i32, w[1].floor() as i32, w[2].floor() as i32], 0); srv.move_to_path(m, p, s); }
        IG::VexCharge => {
            if let Some(t) = m.target.and_then(|t| srv.liv(t)) { goals::set_wanted(m, [t.pos[0], t.eye_y(), t.pos[2]], 1.0); }
            set_vex_charging(m, true);
        }
        IG::CopyOwnerTarget { t } => { m.target = ill(m).owner.and_then(|o| srv.ents.get(o)).and_then(|o| o.target); t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        IG::Village { speed, path, .. } => { let (p, s) = (path.take(), *speed); srv.move_to_path(m, p, s); }
        IG::TraderWander | IG::Restrict { .. } => super::village::trader_goal_start(srv, m, g),
        _ => {}
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut IG) {
    match g {
        IG::RaidVillage { poi, visited, .. } => {
            let c = [poi[0] as f64 + 0.5, poi[1] as f64 + 0.5, poi[2] as f64 + 0.5];
            if dist2(c, m.pos) < 1.0 { visited.push(*poi); }
        }
        IG::Celebrate => set_celebrating(m, false),
        IG::HoldGround { .. } => if let Some(t) = m.target {
            for id in nearby_raiders(srv, m) { if let Some(o) = srv.ents.get_mut(id) { o.target = Some(t); if !o.aggressive { o.aggressive = true; o.dirty.mob_flags = true; } } }
            set_aggressive(m, true);
        },
        IG::Crossbow { see, .. } => {
            set_aggressive(m, false); m.target = None; *see = 0;
            if m.using.is_some() { m.using = None; m.using_ticks = 0; m.dirty.living_flags = true; set_charging(m, false); if let Some(it) = m.equip[0].as_mut() { it.c.extra.retain(|e| e.0 != "charged_projectiles"); } }
        }
        IG::Stroll { .. } | IG::TraderWander | IG::Restrict { .. } => m.nav.stop(),
        IG::BreakDoor { door, .. } => srv.ents.ill.break_progress.push((m.id, *door, -1)),
        IG::Johnny(inner) | IG::HealRaider(inner) | IG::WitchAttack(inner) => goals::goal_stop(srv, m, inner),
        IG::Casting => set_spell(m, 0),
        IG::Spell { kind, .. } => if *kind == 3 { if let Some(i) = m.ill.as_mut() { i.wololo = None; } },
        IG::Avoid { from, .. } => *from = None,
        IG::VexCharge => set_vex_charging(m, false),
        IG::CopyOwnerTarget { .. } => m.target = None,
        IG::Village { poi, dist, visited, .. } => {
            let c = [poi[0] as f64 + 0.5, poi[1] as f64 + 0.5, poi[2] as f64 + 0.5];
            if m.nav.is_done() || dist2(c, m.pos) < (*dist as f64).powi(2) { visited.push(*poi); }
        }
        _ => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut IG) {
    match g {
        IG::LongPatrol { cooldown } => long_patrol_tick(srv, m, cooldown),
        IG::ObtainBanner => {
            let near = m.nav.target_pos.map_or(false, |t| dist2([t[0] as f64 + 0.5, t[1] as f64 + 0.5, t[2] as f64 + 0.5], m.pos) < 1.414 * 1.414);
            if near {
                let b = m.bb();
                if let Some(&(id, _)) = srv.banner_items([b[0] - 4.0, b[1] - 4.0, b[2] - 4.0, b[3] + 4.0, b[4] + 4.0, b[5] + 4.0]).first() { srv.raider_pick_up_banner(m, id); }
            }
        }
        IG::ToRaid { recruit } => {
            let Some(rid) = ill(m).raid.filter(|_| has_active_raid(srv, m)) else { return };
            if m.tick_count > *recruit { *recruit = m.tick_count + 20; srv.recruit_nearby(m, rid); }
            if m.nav.is_done() {
                let Some(c) = srv.ents.ill.raids.get(&rid).map(|r| r.center) else { return };
                if let Some(v) = default_random_pos_towards(srv, m, 15, 4, [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5], std::f32::consts::FRAC_PI_2 as f64) { srv.move_to_pos(m, v, 1.0); }
            }
        }
        IG::RaidVillage { poi, stuck, .. } => if m.nav.is_done() {
            let c = [poi[0] as f64 + 0.5, poi[1] as f64, poi[2] as f64 + 0.5];
            let v = default_random_pos_towards(srv, m, 16, 7, c, std::f32::consts::PI as f64 / 10.0).or_else(|| default_random_pos_towards(srv, m, 8, 7, c, std::f32::consts::FRAC_PI_2 as f64));
            match v { None => *stuck = true, Some(v) => { srv.move_to_pos(m, v, 1.05); } }
        },
        IG::Celebrate => {
            // the celebrate sound (not silent: the draw), then a jump 1 in adjustedTickDelay(50) when not riding
            if m.rng.next_int_b(reduced(100)) == 0 { m.voice(); }
            if srv.vehicle_id(m.id).is_none() && m.rng.next_int_b(reduced(50)) == 0 { m.jump_ctl = true; }
        }
        IG::HoldGround { r2 } => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return };
            if dist2(m.pos, t.pos) > *r2 as f64 { set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 30.0, 30.0); if m.rng.next_int_b(50) == 0 { m.ambient = -80; m.voice(); } }
            else { set_aggressive(m, true); }
        }
        IG::Crossbow { speed, r2, state, see, delay, path_delay } => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return };
            let bl = srv.sees(m, &t);
            if bl != (*see > 0) { *see = 0; }
            if bl { *see += 1; } else { *see -= 1; }
            let d = dist2(m.pos, t.pos);
            let bl3 = (d > *r2 as f64 || *see < 5) && *delay == 0;
            if bl3 {
                *path_delay -= 1;
                if *path_delay <= 0 { let s = if *state == 0 { *speed } else { *speed * 0.5 }; srv.move_to_entity(m, &t, s); *path_delay = 20 + m.rng.next_int_b(21); }
            } else { *path_delay = 0; m.nav.stop(); }
            set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 30.0, 30.0);
            match *state {
                0 => if !bl3 { m.using = Some(28); m.using_ticks = 0; m.dirty.living_flags = true; *state = 1; set_charging(m, true); },
                1 => {
                    if m.using.is_none() { *state = 0; }
                    // CrossbowItem.getChargeDuration: 25 ticks (Quick Charge: // UNIT enchanting)
                    if m.using_ticks >= 25 {
                        m.using = None; m.using_ticks = 0; m.dirty.living_flags = true;
                        // CrossbowItem.releaseUsing: the loading-end sound's pitch on the level's random
                        let _ = srv.s.rt.random.next_float();
                        if let Some(it) = m.equip[0].as_mut() { it.c.extra.retain(|e| e.0 != "charged_projectiles"); it.c.extra.push(("charged_projectiles".into(), "[{count:1,id:\"minecraft:arrow\"}]".into())); it.c.extra.sort(); }
                        m.dirty.equip = true;
                        *state = 2; *delay = 20 + m.rng.next_int_b(20); set_charging(m, false);
                    }
                }
                2 => { *delay -= 1; if *delay == 0 { *state = 3; } }
                _ => if bl { srv.crossbow_attack(m, &t); *state = 0; },
            }
        }
        IG::BreakDoor { door, dir, passed, time, last } => {
            let f = (door[0] as f64 + 0.5 - m.pos[0]) as f32; let h = (door[2] as f64 + 0.5 - m.pos[2]) as f32;
            if dir[0] as f32 * f + dir[1] as f32 * h < 0.0 { *passed = true; }
            if m.rng.next_int_b(20) == 0 { srv.level_event(1019, *door, 0); if !m.swinging { goals::swing(srv, m); } }
            *time += 1;
            let i = (*time as f32 / 240.0 * 10.0) as i32;
            if i != *last { srv.ents.ill.break_progress.push((m.id, *door, i)); *last = i; }
            if *time == 240 && srv.difficulty >= 2 {
                let st = srv.s.blk(door[0], door[1], door[2]).unwrap_or(srv.d.air);
                crate::redstone::level_set(&mut srv.s, *door, srv.d.air, 3);
                srv.level_event(1021, *door, 0); srv.level_event(2001, *door, st as i32);
            }
        }
        IG::Johnny(inner) | IG::HealRaider(inner) | IG::WitchAttack(inner) => goals::goal_tick(srv, m, inner),
        IG::Casting => {
            let at = m.target.and_then(|t| srv.liv(t)).or_else(|| ill(m).wololo.and_then(|w| srv.liv(w)));
            if let Some(t) = at { set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 10.0, 40.0); }
        }
        IG::Spell { kind, warmup, .. } => { *warmup -= 1; if *warmup == 0 { super::spell::perform(srv, m, *kind); } }
        IG::Avoid { from, sprint, walk, .. } => {
            let near = from.and_then(|f| srv.liv(f)).map_or(false, |l| dist2(m.pos, l.pos) < 49.0);
            m.nav.speed = if near { *sprint } else { *walk };
        }
        IG::VexCharge => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return };
            if super::super::meets(&m.bb(), &t.bb()) { srv.do_hurt_target(m, &t); set_vex_charging(m, false); }
            else if dist2(m.pos, t.pos) < 9.0 { goals::set_wanted(m, [t.pos[0], t.eye_y(), t.pos[2]], 1.0); }
        }
        IG::VexRandom => {
            let b = ill(m).bound.unwrap_or(m.cell());
            for _ in 0..3 {
                let q = [b[0] + m.rng.next_int_b(15) - 7, b[1] + m.rng.next_int_b(11) - 5, b[2] + m.rng.next_int_b(15) - 7];
                if srv.bf(q).air {
                    let w = [q[0] as f64 + 0.5, q[1] as f64 + 0.5, q[2] as f64 + 0.5];
                    goals::set_wanted(m, w, 0.25);
                    if m.target.is_none() { set_look_at(m, w, 180.0, 20.0); }
                    break;
                }
            }
        }
        _ => {}
    }
}

fn holding_crossbow(m: &Mob) -> bool { m.equip[0].as_ref().map_or(false, |i| i.id == "crossbow") || m.equip[1].as_ref().map_or(false, |i| i.id == "crossbow") }
fn set_charging(m: &mut Mob, b: bool) { if let Some(i) = m.ill.as_mut() { if i.charging != b { i.charging = b; m.dirty.own = true; } } }
fn set_celebrating(m: &mut Mob, b: bool) { if let Some(i) = m.ill.as_mut() { if i.celebrating != b { i.celebrating = b; m.dirty.own = true; } } }
fn set_vex_charging(m: &mut Mob, b: bool) { if let Some(i) = m.ill.as_mut() { if i.vex_charging != b { i.vex_charging = b; m.dirty.own = true; } } }
/// SpellcasterIllager.setIsCastingSpell.
pub fn set_spell(m: &mut Mob, s: u8) { if let Some(i) = m.ill.as_mut() { if i.spell != s { i.spell = s; m.dirty.own = true; } } }
/// HoldGroundAttackGoal.shoutTargeting: the raiders within 8 (non-combat, line of sight and invisibility ignored) of the box grown by 8.
fn nearby_raiders(srv: &mut Server, m: &Mob) -> Vec<i32> {
    let b = m.bb();
    srv.entities_in([b[0] - 8.0, b[1] - 8.0, b[2] - 8.0, b[3] + 8.0, b[4] + 8.0, b[5] + 8.0], Some(m.id)).into_iter()
        .filter(|l| l.alive && l.kind.map_or(false, super::raider) && dist2(l.pos, m.pos) <= 64.0).map(|l| l.id).collect()
}
/// LongDistancePatrolGoal.tick.
fn long_patrol_tick(srv: &mut Server, m: &mut Mob, cooldown: &mut i64) {
    let bl = ill(m).patrol_leader;
    if !m.nav.is_done() { return; }
    // findPatrolCompanions: PatrollingMonsters within 16 that can join a patrol (a raider in an active raid cannot)
    let b = m.bb();
    let list: Vec<i32> = srv.entities_in([b[0] - 16.0, b[1] - 16.0, b[2] - 16.0, b[3] + 16.0, b[4] + 16.0, b[5] + 16.0], Some(m.id)).into_iter()
        .filter(|l| l.kind.map_or(false, super::raider)).map(|l| l.id)
        .filter(|id| srv.ents.get(*id).map_or(false, |o| !o.ill.as_ref().and_then(|i| i.raid).map_or(false, |r| srv.ents.ill.raids.get(&r).map_or(false, |r| r.active)))).collect();
    let Some(pt) = ill(m).patrol_target else { return };
    if ill(m).patrolling && list.is_empty() { if let Some(i) = m.ill.as_mut() { i.patrolling = false; } return; }
    let c = [pt[0] as f64 + 0.5, pt[1] as f64 + 0.5, pt[2] as f64 + 0.5];
    if bl && dist2(c, m.pos) < 100.0 { super::find_patrol_target(m); return; }
    let v3 = [pt[0] as f64 + 0.5, pt[1] as f64, pt[2] as f64 + 0.5];
    let d = [m.pos[0] - v3[0], m.pos[1] - v3[1], m.pos[2] - v3[2]];
    // Vec3.yRot(90): cos 90 / sin 90 in float
    let (f, g) = (crate::jrand::mth_cos(std::f32::consts::FRAC_PI_2) as f64, crate::jrand::mth_sin(std::f32::consts::FRAC_PI_2) as f64);
    let r = [d[0] * f + d[2] * g, d[1], d[2] * f - d[0] * g];
    let v = [r[0] * 0.4 + v3[0], r[1] * 0.4 + v3[1], r[2] * 0.4 + v3[2]];
    let w = [v[0] - m.pos[0], v[1] - m.pos[1], v[2] - m.pos[2]];
    let l = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    let n = if l < 1.0E-4 { [0.0; 3] } else { [w[0] / l, w[1] / l, w[2] / l] };
    let p4 = [n[0] * 10.0 + m.pos[0], n[1] * 10.0 + m.pos[1], n[2] * 10.0 + m.pos[2]];
    let (x, z) = (p4[0].floor() as i32, p4[2].floor() as i32);
    let y = super::motion_blocking_no_leaves(srv, x, z);
    let speed = if bl { 0.595 } else { 0.7 };
    if !srv.move_to_pos(m, [x as f64, y as f64, z as f64], speed) {
        let c = m.cell();
        let (dx, dz) = (-8 + m.rng.next_int_b(16), -8 + m.rng.next_int_b(16));
        let yy = super::motion_blocking_no_leaves(srv, c[0] + dx, c[2] + dz);
        srv.move_to_pos(m, [(c[0] + dx) as f64, yy as f64, (c[2] + dz) as f64], 0.7);
        *cooldown = srv.game_time() + 200;
    } else if bl {
        for id in list { if let Some(o) = srv.ents.get_mut(id) { if let Some(i) = o.ill.as_mut() { i.patrol_target = Some([x, y, z]); i.patrolling = true; } } }
    }
}
/// DoorInteractGoal.canUse: blocked sideways, a wooden door on the next nodes of the path within 1.5, or above the feet.
fn door_on_path(srv: &Server, m: &Mob) -> Option<[i32; 3]> {
    if !m.hcoll { return None; }
    let p = m.nav.path.as_ref().filter(|p| !p.is_done())?;
    for i in 0..(p.next + 2).min(p.nodes.len()) {
        let n = &p.nodes[i];
        let d = [n.x, n.y + 1, n.z];
        let (dx, dz) = (d[0] as f64 - m.pos[0], d[2] as f64 - m.pos[2]);
        if dx * dx + dz * dz <= 2.25 { if wooden_door(srv, d) { return Some(d); } }
    }
    let c = m.cell(); let d = [c[0], c[1] + 1, c[2]];
    if wooden_door(srv, d) { Some(d) } else { None }
}
fn wooden_door(srv: &Server, p: [i32; 3]) -> bool { let n = srv.s.name(p[0], p[1], p[2]); n.ends_with("_door") && n != "iron_door" }
fn door_open(srv: &Server, p: [i32; 3]) -> bool { srv.s.blk(p[0], p[1], p[2]).and_then(|b| srv.d.prop(b, "open")).map_or(false, |v| v == "true") }
/// VindicatorJohnnyAttackGoal's NearestAttackableTargetGoal<LivingEntity> (interval 0): every living entity in the follow box, the nearest
/// passing the conditions.
fn johnny_find(srv: &mut Server, m: &mut Mob, inner: &mut G) -> bool {
    let G::Nearest { cond, target, .. } = inner else { return false };
    let f = m.a.follow.value(); let b = m.bb();
    let eye = [m.pos[0], m.eye_y(), m.pos[2]];
    let mut best: Option<(f64, i32)> = None;
    for l in srv.entities_in([b[0] - f, b[1] - 4.0, b[2] - f, b[3] + f, b[4] + 4.0, b[5] + f], Some(m.id)) {
        if !l.alive || !srv.cond_test(m, cond, &l) { continue; }
        let d = dist2(l.pos, eye);
        if best.map_or(true, |x| d < x.0) { best = Some((d, l.id)); }
    }
    *target = best.map(|x| x.1);
    target.is_some()
}
/// NearestHealableRaiderTargetGoal.findTarget: raiders (no witches) in the follow box seen and in an active raid, the nearest.
fn witch_heal_find(srv: &mut Server, m: &mut Mob, inner: &mut G) -> bool {
    let G::Nearest { cond, target, .. } = inner else { return false };
    let f = m.a.follow.value(); let b = m.bb();
    let eye = [m.pos[0], m.eye_y(), m.pos[2]];
    let mut best: Option<(f64, i32)> = None;
    for l in srv.entities_in([b[0] - f, b[1] - 4.0, b[2] - f, b[3] + f, b[4] + 4.0, b[5] + f], Some(m.id)) {
        if !l.alive || l.player.is_some() || !l.kind.map_or(false, |k| super::raider(k) && k != Kind::Witch) { continue; }
        if !srv.cond_test(m, cond, &l) { continue; }
        let d = dist2(l.pos, eye);
        if best.map_or(true, |x| d < x.0) { best = Some((d, l.id)); }
    }
    *target = best.map(|x| x.1);
    target.is_some()
}
/// The witch's targets: NearestHealableRaiderTargetGoal (interval 500 -> reduced 250, must see, non-combat conditions are combat ones
/// here) and NearestAttackableWitchTargetGoal<Player> (interval 10, must see).
pub fn witch_targets(t: &mut super::super::goals::Sel, fol: f64) {
    let tg = Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() };
    t.add(2, G::Ill(IG::HealRaider(Box::new(G::Nearest { t: tg.clone(), want: Want::Kinds(&[]), interval: reduced(500), cond: Cond::combat(fol), target: None, spider: false }))));
    t.add(3, G::Ill(IG::WitchAttack(Box::new(G::Nearest { t: tg, want: Want::Player, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false }))));
}
/// MoveThroughVillageGoal for the zombies (Zombie.addBehaviourGoals: speed 1, only at night, 4, canBreakDoors).
pub fn zombie_village_goal() -> G { G::Ill(IG::Village { speed: 1.0, night: true, dist: 4, path: None, poi: [0; 3], visited: vec![] }) }
/// MoveThroughVillageGoal.canUse.
fn village_can_use(srv: &mut Server, m: &mut Mob, g: &mut IG) -> bool {
    let IG::Village { night, path, poi, visited, .. } = g else { return false };
    if visited.len() > 15 { visited.remove(0); }
    if *night && srv.is_day() { return false; }
    let c = m.cell();
    if !srv.s.rt.poi.is_close_to_village(c, 6) { return false; }
    let seen = visited.clone();
    // LandRandomPos.getPos(mob, 15, 7, score): the cell's score is -(distance to the nearest unvisited occupied village POI within 10)
    let mut best: Option<(f64, [i32; 3])> = None;
    for _ in 0..10 {
        let d = goals::gen_dir(m, 15, 7); let p = goals::toward(m, d);
        if goals::outside(p) || !goals::stable(srv, p) { continue; }
        let Some(p) = goals::move_up_out_of_solid(srv, m, p) else { continue };
        let e = if !srv.s.rt.poi.is_village(p) { f64::NEG_INFINITY } else {
            srv.s.rt.poi.find(&villages, |q| !seen.contains(&q), p, 10, Occupancy::IsOccupied).map_or(f64::NEG_INFINITY, |q| -crate::poi::dist_sqr(q, c))
        };
        if best.map_or(true, |b| e > b.0) { best = Some((e, p)); }
    }
    let Some((_, v)) = best else { return false };
    let Some(q) = srv.s.rt.poi.find(&villages, |q| !seen.contains(&q), v, 10, Occupancy::IsOccupied) else { return false };
    *poi = q;
    // canDealWithDoors (Zombie.canBreakDoors) only changes which doors the path may pass: closed doors block every path here
    let mut p = srv.create_path(m, q, 0);
    if p.is_none() {
        let t = [q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5];
        let Some(w) = default_random_pos_towards(srv, m, 10, 7, t, std::f32::consts::FRAC_PI_2 as f64) else { return false };
        p = srv.create_path(m, [w[0].floor() as i32, w[1].floor() as i32, w[2].floor() as i32], 0);
        if p.is_none() { return false; }
    }
    if let Some(pp) = p.clone() {
        for n in pp.nodes.iter() {
            if wooden_door(srv, [n.x, n.y + 1, n.z]) { p = srv.create_path(m, [n.x, n.y, n.z], 0); break; }
        }
    }
    *path = p;
    path.is_some()
}
