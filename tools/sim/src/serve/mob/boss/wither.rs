//! WitherBoss and WitherSkull of vanilla 1.21.1 (unit U11):
//!   summoning: WitherSkullBlock.checkSpawn on a placed wither skeleton (wall) skull (not on peaceful, y >= the min build height):
//!     getOrCreateWitherFull ("^^^", "###", "~#~": skulls, WITHER_SUMMON_BASE_BLOCKS soul sand / soul soil, air) through golem.rs's
//!     BlockPattern; clearPatternBlocks (air with flags 2, level event 2001), the wither at getBlock(1, 2, 0) + (0.5, 0.55, 0.5) facing
//!     0 / 90 by the forwards axis, makeInvulnerable (220 ticks, a third of the health), addFreshEntity, updatePatternBlocks.
//!   registerGoals: WitherDoNothingGoal (while invulnerable), RangedAttackGoal(1.0, 40, 20), WaterAvoidingRandomFlyingGoal(1.0) (HoverRandomPos
//!     8, 7 then AirAndWaterRandomPos 8, 4, -2 along the view), LookAtPlayerGoal 8, RandomLookAroundGoal; HurtByTargetGoal,
//!     NearestAttackableTargetGoal<LivingEntity>(0, false, false: not undead (WITHER_FRIENDS), attackable).
//!   aiStep: the motion x (1, 0.6, 1), up towards the head target (+0.3 - y x 0.6, and to its y + 5 until powered), sideways towards it
//!     beyond 3 blocks, the yaw from the motion; after LivingEntity.aiStep the side heads' rotlerp towards their targets (40 / 10 degrees) or
//!     the body; the particle draws (3 gaussians per head, a powered head's level nextInt(4) and 3 more, the invulnerable 3 x (gaussian,
//!     float, gaussian)).
//!   customServerAiStep: invulnerable: the countdown (the boss bar's 1 - i / 220), the explosion of power 7 at the eyes (MOB interaction)
//!     with global level event 1023 when it ends, heal 10 every 10 ticks; else the side heads (nextHeadUpdate 10 + nextInt(10); on normal
//!     and hard an idle shot at a random point within 10 / 5 / 10 after 15 idle updates, dangerous; the target shot every 40 + nextInt(20)
//!     within 30 and in sight, else a new target: a random one of getNearbyEntities in the box inflated 20, 8, 20 with forCombat().range(20)
//!     and the selector), DATA_TARGET_A from the goal target, destroyBlocksTick (20 after a hit: every block but air and WITHER_IMMUNE in
//!     the box x +-1, y 0..3 destroyed with drops when mobGriefing, level event 1022), heal 1 every 20 ticks, the bar's health.
//!   performRangedAttack: level event 1024, a WitherSkull from the head (getHeadX/Y/Z: 1.3 to the side, 3.0 / 2.2 up) towards the point,
//!     the main head's dangerous 1 in 1000 (nextFloat < 0.001).
//!   hurt: drowning (WITHER_IMMUNE_TO) and a wither's own hits refused, nothing but BYPASSES_INVULNERABILITY while invulnerable, arrows and
//!     wind charges bounce off while powered (health <= half), WITHER_FRIENDS (undead) attackers refused, destroyBlocksTick 20, idle heads
//!     + 3. addEffect refuses every effect; checkDespawn never (peaceful: discarded); the nether star (dropCustomDeathLoot); xp 50; the
//!     boss event (purple, progress, darken screen) to the players that track it; the save data (Invul); entity data 16-19.
//!   WitherSkull: AbstractHurtingProjectile (acceleration 0.1, inertia 0.95, dangerous 0.73, 0.8 in water), onHitEntity (8 wither_skull
//!     damage from the owner, a kill heals the owner 5; no owner: 5 magic; Wither II for 10 s on normal, 40 s on hard), onHit (explosion of
//!     power 1, no fire, MOB interaction; a dangerous skull's blocks resist at most 0.8 unless WITHER_IMMUNE), never hurt, never burning.
//! Differences: FlyingPathNavigation is a straight line to the wanted node (`Boss.fly_to`: done within 1 block or after 200 ticks), the
//! skull's item entity's extended lifetime of the nether star is not kept, a player's hit on a skull is not modelled.
use super::super::goals::{self, reduced, Cond, Tgt, G};
use super::super::{dist2, Kind, Liv, Mob, Server, Src};
use super::{st, sv, GB, ShotKind};
use crate::json::J;
use crate::serve::effect::{Eff, Inst};

/// WitherBoss.canDestroy: not air and not BlockTags.WITHER_IMMUNE.
pub fn can_destroy(name: &str) -> bool {
    !matches!(name, "air" | "cave_air" | "void_air" | "barrier" | "bedrock" | "end_portal" | "end_portal_frame" | "end_gateway" | "command_block" | "repeating_command_block"
        | "chain_command_block" | "structure_block" | "jigsaw" | "moving_piston" | "light" | "reinforced_deepslate")
}
/// BlockTags.WITHER_SUMMON_BASE_BLOCKS.
fn summon_base(s: &crate::sim::Sim, b: Option<u16>) -> bool { b.map_or(false, |b| matches!(s.d.block(b).name.as_str(), "soul_sand" | "soul_soil")) }
fn skull(s: &crate::sim::Sim, b: Option<u16>) -> bool { b.map_or(false, |b| matches!(s.d.block(b).name.as_str(), "wither_skeleton_skull" | "wither_skeleton_wall_skull")) }
/// WitherSkullBlock.getOrCreateWitherFull.
pub fn wither_full() -> super::super::golem::BlockPattern {
    super::super::golem::Builder::start().aisle(&["^^^", "###", "~#~"]).where_('#', summon_base).where_('^', skull).where_('~', super::super::golem::is_air).build()
}
/// WitherSkullBlock.getOrCreateWitherBase (canSpawnMob: a dispenser's skull).
pub fn wither_base() -> super::super::golem::BlockPattern {
    super::super::golem::Builder::start().aisle(&["   ", "###", "~#~"]).where_('#', summon_base).where_('~', super::super::golem::is_air).build()
}

/// WitherBoss.registerGoals.
pub fn register(_srv: &mut Server, m: &mut Mob) {
    m.goals.add(0, G::Boss(GB::DoNothing));
    m.goals.add(2, G::Boss(GB::Ranged { target: None, see: 0, attack: -1 }));
    m.goals.add(5, G::Boss(GB::FlyStroll { want: [0.0; 3] }));
    m.goals.add(6, G::LookAt { dist: 8.0, prob: 0.02, at: None, time: 0 });
    m.goals.add(7, G::RandomLook { rx: 0.0, rz: 0.0, time: 0 });
    m.targets.add(1, G::HurtBy { t: Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() }, ts: 0, alert: false });
    m.targets.add(2, G::Boss(GB::Nearest { t: Tgt { must_see: false, unseen_memory: 60, ..Tgt::default() }, target: None }));
    // the constructor's setHealth(getMaxHealth()): already full
}
pub fn set_inv(m: &mut Mob, i: i32) { if sv(m).inv != i { st(m).inv = i; m.dirty.own = true; } }
fn set_alt(m: &mut Mob, i: usize, id: i32) { if sv(m).alt[i] != id { st(m).alt[i] = id; m.dirty.own = true; } }
/// WitherBoss.isPowered: health at most half.
pub fn powered(m: &Mob) -> bool { m.hp <= m.max_hp() / 2.0 }
/// LIVING_ENTITY_SELECTOR: not WITHER_FRIENDS (undead) and attackable (players and mobs here).
fn selector(l: &Liv) -> bool { !l.kind.map_or(false, |k| k.undead()) }
/// WitherBoss.makeInvulnerable.
pub fn make_invulnerable(m: &mut Mob) { set_inv(m, 220); st(m).bar_progress = 0.0; let h = m.max_hp() / 3.0; m.set_hp(h); }
fn head_x(m: &Mob, i: usize) -> f64 { if i == 0 { m.pos[0] } else { let f = (m.body + (180 * (i as i32 - 1)) as f32) * super::super::DEG; m.pos[0] + crate::jrand::mth_cos(f) as f64 * 1.3 } }
fn head_y(m: &Mob, i: usize) -> f64 { m.pos[1] + if i == 0 { 3.0f32 } else { 2.2f32 } as f64 }
fn head_z(m: &Mob, i: usize) -> f64 { if i == 0 { m.pos[2] } else { let f = (m.body + (180 * (i as i32 - 1)) as f32) * super::super::DEG; m.pos[2] + crate::jrand::mth_sin(f) as f64 * 1.3 } }
/// WitherBoss.rotlerp.
fn rotlerp(f: f32, g: f32, h: f32) -> f32 { f + super::super::wrap(g - f).clamp(-h, h) }
/// Mth.nextDouble(random, a, b).
fn next_double(r: &mut crate::jrand::JRandom, a: f64, b: f64) -> f64 { if a >= b { a } else { r.next_double() * (b - a) + a } }

pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool {
    match g {
        GB::DoNothing => sv(m).inv > 0,
        GB::Ranged { target, .. } => { *target = m.target.filter(|t| srv.liv(*t).map_or(false, |l| l.alive)); target.is_some() }
        GB::FlyStroll { want } => {
            // RandomStrollGoal.canUse (interval 120, the no-action check)
            if m.no_action >= 100 || m.rng.next_int_b(reduced(120)) != 0 { return false; }
            match fly_position(srv, m) { Some(p) => { *want = p; true } None => false }
        }
        GB::Nearest { target, .. } => {
            // randomInterval 0: no draw; getTargetSearchArea inflate(d, 4, d); forCombat().range(d) (with the line of sight: mustSee only
            // matters to canContinueToUse)
            let d = m.a.follow.value();
            let b = m.bb();
            let q = [b[0] - d, b[1] - 4.0, b[2] - d, b[3] + d, b[4] + 4.0, b[5] + d];
            let c = Cond::combat(d);
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            let mut best: Option<(f64, i32)> = None;
            for l in srv.entities_in(q, Some(m.id)) {
                if !selector(&l) || !srv.cond_test(m, &c, &l) { continue; }
                let e = dist2(l.pos, eye);
                if best.map_or(true, |b| e < b.0) { best = Some((e, l.id)); }
            }
            *target = best.map(|b| b.1);
            target.is_some()
        }
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool {
    match g {
        GB::DoNothing => sv(m).inv > 0,
        GB::Ranged { target, .. } => {
            let t = *target;
            *target = m.target.filter(|x| srv.liv(*x).map_or(false, |l| l.alive));
            target.is_some() || (t.and_then(|t| srv.liv(t)).map_or(false, |l| l.alive) && sv(m).fly_to.is_some())
        }
        GB::FlyStroll { .. } => sv(m).fly_to.is_some(),
        GB::Nearest { t, .. } => goals::target_continue(srv, m, t),
    }
}
pub fn start(_srv: &mut Server, m: &mut Mob, g: &mut GB) {
    match g {
        GB::FlyStroll { want } => fly_to(m, *want, 1.0),
        GB::Nearest { t, target } => { m.target = *target; t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        _ => {}
    }
}
pub fn stop(_srv: &mut Server, m: &mut Mob, g: &mut GB) {
    match g {
        GB::Ranged { target, see, attack } => { *target = None; *see = 0; *attack = -1; }
        GB::FlyStroll { .. } => { st(m).fly_to = None; }
        GB::Nearest { t, .. } => { m.target = None; t.target_mob = None; }
        GB::DoNothing => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GB) {
    // RangedAttackGoal.tick (attackIntervalMin = max = 40, radius 20)
    let GB::Ranged { target, see, attack } = g else { return };
    let Some(t) = target.and_then(|t| srv.liv(t)) else { return };
    let (min, max, radius) = (40, 40, 20.0f32);
    let d = dist2(m.pos, t.pos);
    let bl = srv.sees(m, &t);
    if bl { *see += 1; } else { *see = 0; }
    if !(d > (radius * radius) as f64) && *see >= 5 { st(m).fly_to = None; } else { fly_to(m, [t.pos[0].floor() + 0.5, t.pos[1].floor(), t.pos[2].floor() + 0.5], 1.0); }
    goals::set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 30.0, 30.0);
    *attack -= 1;
    if *attack == 0 {
        if !bl { return; }
        let f = d.sqrt() as f32 / radius;
        srv.wither_shoot_at(m, 0, &t);
        *attack = (f * (max - min) as f32 + min as f32).floor() as i32;
    } else if *attack < 0 {
        let r = d.sqrt() / radius as f64;
        *attack = (min as f64 + r * (max - min) as f64).floor() as i32;
    }
}
/// The navigation's moveTo with FlyingPathNavigation as a straight line (module notes).
pub fn fly_to(m: &mut Mob, p: [f64; 3], speed: f64) { let b = st(m); if b.fly_to.map_or(true, |f| f.0 != p) { b.fly_ticks = 0; } b.fly_to = Some((p, speed)); }
/// PathNavigation.tick of the straight-line stand-in: done within a block of the node (FlyingPathNavigation's followThePath reach) or
/// after 200 ticks; else the move control wants the node.
pub fn fly_nav_tick(m: &mut Mob) {
    let Some((p, speed)) = sv(m).fly_to else { return };
    let d = dist2(m.pos, p);
    if d < 1.0 || sv(m).fly_ticks >= 200 { st(m).fly_to = None; return; }
    st(m).fly_ticks += 1;
    m.mv.wanted = p; m.mv.speed = speed; m.mv.op = 1;
}
/// WaterAvoidingRandomFlyingGoal.getPosition: HoverRandomPos.getPos(8, 7, view, PI/2, 3, 1), else AirAndWaterRandomPos.getPos(8, 4, -2, view, PI/2).
fn fly_position(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    let v = super::super::cave::view_vector(m.pitch, m.yaw);
    let half_pi = std::f32::consts::FRAC_PI_2 as f64;
    let solid = |srv: &Server, p: [i32; 3]| srv.bf(p).solid;
    let hover = goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let d = super::super::golem::random_direction_within_radians(&mut m.rng, 8, 7, 0, v[0], v[2], half_pi)?;
        let p = goals::toward(m, d);
        // LandRandomPos.generateRandomPosTowardDirection: inside the limits, FlyingPathNavigation.isStableDestination (entityCanStandOn)
        if goals::outside(p) || !srv.bf(p).sturdy_up { return None; }
        let k = m.rng.next_int_b(3) + 1;
        let top = crate::tile::MINY + crate::tile::HEIGHT;
        // RandomPos.moveUpToAboveSolid
        let mut q = p;
        if solid(srv, q) {
            let mut b = [q[0], q[1] + 1, q[2]];
            while b[1] < top && solid(srv, b) { b[1] += 1; }
            let mut c = b;
            while c[1] < top && c[1] - b[1] < k { let d = [c[0], c[1] + 1, c[2]]; if solid(srv, d) { break; } c = d; }
            q = c;
        }
        if srv.bf(q).fluid == 1 || goals::has_malus(srv, m, q) { None } else { Some(q) }
    });
    if hover.is_some() { return hover; }
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let d = super::super::golem::random_direction_within_radians(&mut m.rng, 8, 4, -2, v[0], v[2], half_pi)?;
        let mut p = goals::toward(m, d);
        if goals::outside(p) { return None; }
        // RandomPos.moveUpOutOfSolid
        let top = crate::tile::MINY + crate::tile::HEIGHT;
        while p[1] < top && solid(srv, p) { p[1] += 1; }
        if goals::has_malus(srv, m, p) { None } else { Some(p) }
    })
}
/// FlyingMoveControl(10, false).tick: towards the wanted position with noGravity on, the flying speed in the air; idle: gravity back.
pub fn fly_move_control(m: &mut Mob) {
    if m.mv.op == 1 {
        m.mv.op = 0;
        st(m).no_gravity = true;
        let (d, e, f) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
        let g = d * d + e * e + f * f;
        if g < 2.5000003E-7f32 as f64 { m.yya = 0.0; m.zza = 0.0; return; }
        let h = (super::super::atan2(f, d) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0;
        m.yaw = mc_rotlerp(m.yaw, h, 90.0);
        let i = if m.ground { (m.mv.speed * m.a.speed.value()) as f32 } else { (m.mv.speed * m.a.fly.value()) as f32 };
        m.speed = i; m.zza = i;
        let j = (d * d + f * f).sqrt();
        if e.abs() > 1.0E-5 || j.abs() > 1.0E-5 {
            let k = -((super::super::atan2(e, j) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32);
            m.pitch = mc_rotlerp(m.pitch, k, 10.0);
            m.yya = if e > 0.0 { i } else { -i };
        }
    } else {
        st(m).no_gravity = false;
        m.yya = 0.0; m.zza = 0.0;
    }
}
/// MoveControl.rotlerp.
fn mc_rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = super::super::wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }
/// The wither's entity data: DATA_TARGET_A/B/C 16-18, DATA_ID_INV 19.
pub fn meta(m: &Mob, all: bool) -> Vec<J> {
    let e = |k: i64, v: i32| J::Arr(vec![J::n(k as f64), J::st("int"), J::n(v as f64)]);
    let s = sv(m);
    let mut out = vec![];
    for i in 0..3 { if !all || s.alt[i] != 0 { out.push(e(16 + i as i64, s.alt[i])); } }
    if !all || s.inv != 0 { out.push(e(19, s.inv)); }
    out
}

impl Server {
    /// WitherSkullBlock.checkSpawn after a wither skeleton skull is placed at `p`. The wither's id when one was made.
    pub fn wither_check_spawn(&mut self, p: [i32; 3]) -> Option<i32> {
        let n = self.s.name(p[0], p[1], p[2]).to_string();
        if !(n == "wither_skeleton_skull" || n == "wither_skeleton_wall_skull") || p[1] < crate::tile::MINY || self.difficulty == 0 || !Kind::Wither.implemented() { return None; }
        let mt = wither_full().find(&self.s, p)?;
        let air = self.d.air;
        // CarvedPumpkinBlock.clearPatternBlocks
        for i in 0..mt.width { for j in 0..mt.height {
            let (q, stt) = (mt.pos(i, j, 0), mt.state(&self.s, i, j, 0).unwrap_or(air));
            crate::redstone::level_set(&mut self.s, q, air, 2);
            self.level_event(2001, q, stt as i32);
        } }
        let c = mt.pos(1, 2, 0);
        let yaw = if mt.forwards[0] != 0 { 0.0 } else { 90.0 };
        let mut m = self.new_mob(Kind::Wither, [c[0] as f64 + 0.5, c[1] as f64 + 0.55, c[2] as f64 + 0.5], yaw);
        m.body = yaw; m.body_o = yaw;
        make_invulnerable(&mut m);
        let id = self.add_mob(m);
        for i in 0..mt.width { for j in 0..mt.height { crate::redstone::update_neighbors(&mut self.s, mt.pos(i, j, 0)); } }
        Some(id)
    }
    /// WitherBoss.aiStep before super.aiStep: the motion towards the head target and the yaw.
    pub fn wither_ai_step_pre(&mut self, m: &mut Mob) {
        let mut v = [m.vel[0], m.vel[1] * 0.6, m.vel[2]];
        let a = sv(m).alt[0];
        if a > 0 {
            if let Some(pos) = self.any_entity_pos(a) {
                let mut d = v[1];
                if m.pos[1] < pos[1] || !powered(m) && m.pos[1] < pos[1] + 5.0 { d = d.max(0.0); d += 0.3 - d * 0.6f32 as f64; }
                v[1] = d;
                let w = [pos[0] - m.pos[0], pos[2] - m.pos[2]];
                if w[0] * w[0] + w[1] * w[1] > 9.0 {
                    let l = (w[0] * w[0] + w[1] * w[1]).sqrt();
                    let n = if l < 1.0E-5 { [0.0, 0.0] } else { [w[0] / l, w[1] / l] };
                    v = [v[0] + (n[0] * 0.3 - v[0] * 0.6), v[1], v[2] + (n[1] * 0.3 - v[2] * 0.6)];
                }
            }
        }
        m.vel = v;
        if v[0] * v[0] + v[2] * v[2] > 0.05 { m.yaw = (super::super::atan2(v[2], v[0]) as f32) * (180.0f32 / std::f32::consts::PI) - 90.0; }
    }
    /// WitherBoss.aiStep after super.aiStep: the side heads and the particles' draws.
    pub fn wither_ai_step_post(&mut self, m: &mut Mob) {
        { let b = st(m); b.y_heads_o = b.y_heads; b.x_heads_o = b.x_heads; }
        for i in 0..2 {
            let j = sv(m).alt[i + 1];
            let t = if j > 0 { self.any_entity_pos_eye(j) } else { None };
            if let Some((tp, eye)) = t {
                let (e, f, g) = (head_x(m, i + 1), head_y(m, i + 1), head_z(m, i + 1));
                let (h, k, l) = (tp[0] - e, eye - f, tp[2] - g);
                let mm = (h * h + l * l).sqrt();
                let n = (super::super::atan2(l, h) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0;
                let o = -((super::super::atan2(k, mm) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32);
                let b = st(m);
                b.x_heads[i] = rotlerp(b.x_heads[i], o, 40.0);
                b.y_heads[i] = rotlerp(b.y_heads[i], n, 10.0);
            } else { let body = m.body; let b = st(m); b.y_heads[i] = rotlerp(b.y_heads[i], body, 10.0); }
        }
        let bl = powered(m);
        for _ in 0..3 {
            for _ in 0..3 { m.rng.next_gaussian(); }
            if bl && self.s.rt.random.next_int_b(4) == 0 { for _ in 0..3 { m.rng.next_gaussian(); } }
        }
        if sv(m).inv > 0 { for _ in 0..3 { m.rng.next_gaussian(); m.rng.next_float(); m.rng.next_gaussian(); } }
    }
    /// WitherBoss.customServerAiStep.
    pub fn wither_custom_step(&mut self, m: &mut Mob) {
        if sv(m).inv > 0 {
            let i = sv(m).inv - 1;
            st(m).bar_progress = 1.0 - i as f32 / 220.0;
            if i <= 0 {
                let inter = if self.rule("mobGriefing") { super::super::boom::Interaction::DestroyWithDecay } else { super::super::boom::Interaction::Keep };
                self.explode(Some(m.id), [m.pos[0], m.eye_y(), m.pos[2]], 7.0, inter, Some(m.id));
                // globalLevelEvent 1023 (the spawn sound)
                self.level_event(1023, m.cell(), 0);
            }
            set_inv(m, i);
            if m.tick_count % 10 == 0 { heal(m, 10.0); }
            return;
        }
        for ix in 1..3usize {
            if m.tick_count >= sv(m).next_head[ix - 1] {
                let nh = m.tick_count + 10 + m.rng.next_int_b(10);
                st(m).next_head[ix - 1] = nh;
                if self.difficulty >= 2 {
                    let idle = sv(m).idle_head[ix - 1];
                    st(m).idle_head[ix - 1] = idle + 1;
                    if idle > 15 {
                        let d = next_double(&mut m.rng, m.pos[0] - 10.0, m.pos[0] + 10.0);
                        let e = next_double(&mut m.rng, m.pos[1] - 5.0, m.pos[1] + 5.0);
                        let h = next_double(&mut m.rng, m.pos[2] - 10.0, m.pos[2] + 10.0);
                        self.wither_shoot(m, ix + 1, [d, e, h], true);
                        st(m).idle_head[ix - 1] = 0;
                    }
                }
                let j = sv(m).alt[ix];
                if j > 0 {
                    let l = self.liv(j);
                    match l {
                        Some(l) if l.alive && l.enemy_ok() && !(dist2(m.pos, l.pos) > 900.0) && self.sees(m, &l) => {
                            self.wither_shoot_at(m, ix + 1, &l);
                            st(m).next_head[ix - 1] = m.tick_count + 40 + m.rng.next_int_b(20);
                            st(m).idle_head[ix - 1] = 0;
                        }
                        _ => set_alt(m, ix, 0),
                    }
                } else {
                    // getNearbyEntities(LivingEntity, TARGETING_CONDITIONS, this, box inflated 20, 8, 20)
                    let b = m.bb();
                    let q = [b[0] - 20.0, b[1] - 8.0, b[2] - 20.0, b[3] + 20.0, b[4] + 8.0, b[5] + 20.0];
                    let c = Cond::combat(20.0);
                    let mut list = vec![];
                    for l in self.entities_in(q, Some(m.id)) { if selector(&l) && self.cond_test(m, &c, &l) { list.push(l.id); } }
                    if !list.is_empty() { let k = m.rng.next_int_b(list.len() as i32) as usize; set_alt(m, ix, list[k]); }
                }
            }
        }
        let t = m.target.unwrap_or(0);
        set_alt(m, 0, t);
        if sv(m).destroy_tick > 0 {
            st(m).destroy_tick -= 1;
            if sv(m).destroy_tick == 0 && self.rule("mobGriefing") {
                let mut bl = false;
                let j = (m.w / 2.0 + 1.0).floor() as i32;
                let k = m.h.floor() as i32;
                let c = m.cell();
                for z in c[2] - j..=c[2] + j { for y in c[1]..=c[1] + k { for x in c[0] - j..=c[0] + j {
                    let n = self.s.name(x, y, z).to_string();
                    if can_destroy(&n) { bl = self.mob_destroy_block([x, y, z], m.id) || bl; }
                } } }
                if bl { self.level_event(1022, c, 0); }
            }
        }
        if m.tick_count % 20 == 0 { heal(m, 1.0); }
        st(m).bar_progress = m.hp / m.max_hp();
    }
    /// Level.destroyBlock(pos, true, entity): level event 2001, the block's loot with the empty tool, air. Whether a block went.
    pub fn mob_destroy_block(&mut self, p: [i32; 3], by: i32) -> bool {
        let id = self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air);
        if self.ents.table.get(id).air && self.bf(p).fluid == 0 { return false; }
        self.level_event(2001, p, id as i32);
        let this = self.ents.get(by).map(|o| crate::serve::loot::EntInfo { ty: o.kind.name().into(), on_fire: o.on_fire(), mainhand: o.equip[0].clone() });
        let mut items = self.drop_be(p);
        let drops = self.block_loot(p, id, Some(crate::serve::items::Item::new("air", 0)), this, None, None);
        if self.rule("doTileDrops") { for it in drops { self.pop(p, it); } }
        crate::redstone::level_set(&mut self.s, p, self.d.air, 3);
        for it in items.drain(..).flatten() { self.pop(p, it); }
        true
    }
    /// WitherBoss.performRangedAttack(i, LivingEntity): at the eyes' half height, the main head's 1 in 1000 dangerous skull.
    pub fn wither_shoot_at(&mut self, m: &mut Mob, i: usize, l: &Liv) {
        let dangerous = i == 0 && m.rng.next_float() < 0.001;
        self.wither_shoot(m, i, [l.pos[0], l.pos[1] + l.eye * 0.5, l.pos[2]], dangerous);
    }
    /// WitherBoss.performRangedAttack(i, x, y, z, dangerous).
    pub fn wither_shoot(&mut self, m: &mut Mob, i: usize, at: [f64; 3], dangerous: bool) {
        self.level_event(1024, m.cell(), 0);
        let h = [head_x(m, i), head_y(m, i), head_z(m, i)];
        let n = super::super::cave::normalize(super::super::cave::normalize([at[0] - h[0], at[1] - h[1], at[2] - h[2]]));
        self.shoot_shot(ShotKind::Skull { dangerous }, Some(m.id), h, [n[0] * 0.1, n[1] * 0.1, n[2] * 0.1], m.yaw, m.pitch, 0.1);
    }
    /// WitherBoss.hurt.
    pub fn wither_hurt(&mut self, m: &mut Mob, _f: f32, src: Src) -> Option<bool> {
        let attacker_kind = src.attacker.and_then(|a| self.ents.get(a).map(|o| o.kind));
        if src.ty == "drown" || attacker_kind == Some(Kind::Wither) { return Some(false); }
        if sv(m).inv > 0 && !src.bypasses_invulnerability() { return Some(false); }
        if powered(m) {
            let d = src.direct;
            // AbstractArrow or WindCharge (not a BreezeWindCharge)
            if d.map_or(false, |d| self.ents.arrows.iter().any(|a| a.id == d) || self.ents.boss.shots.iter().any(|s| s.id == d && matches!(s.kind, ShotKind::Wind { breeze: false, .. }))) { return Some(false); }
        }
        if attacker_kind.map_or(false, |k| k.undead()) { return Some(false); }
        if sv(m).destroy_tick <= 0 { st(m).destroy_tick = 20; }
        for i in 0..2 { st(m).idle_head[i] += 3; }
        None
    }
    /// WitherSkull.onHitEntity and onHit.
    pub(super) fn skull_hit(&mut self, b: &mut super::Shot, ent: Option<i32>) {
        if let Some(id) = ent {
            let owner = b.owner.filter(|o| self.liv(*o).is_some());
            let (ok, alive) = match owner {
                Some(o) => {
                    let src = Src { ty: "wither_skull", attacker: Some(o), direct: Some(b.id), pos: Some(b.pos), direct_vel: Some(b.vel) };
                    let ok = self.hurt_any(id, 8.0, src);
                    let alive = self.liv(id).map_or(false, |l| l.alive);
                    if ok && !alive { if let Some(w) = self.ents.get_mut(o) { heal(w, 5.0); } }
                    (ok, alive)
                }
                None => { let ok = self.hurt_any(id, 5.0, Src::env("magic")); (ok, self.liv(id).map_or(false, |l| l.alive)) }
            };
            let _ = alive;
            if ok {
                let i = match self.difficulty { 2 => 10, 3 => 40, _ => 0 };
                if i > 0 { self.liv_effect(id, Inst::new(Eff::Wither, 20 * i, 1)); }
            }
        }
        let dangerous = matches!(b.kind, ShotKind::Skull { dangerous: true });
        let inter = if self.rule("mobGriefing") { super::super::boom::Interaction::DestroyWithDecay } else { super::super::boom::Interaction::Keep };
        let calc = super::Calc { dangerous_skull: dangerous, ..super::Calc::default() };
        self.explode_with(Some(b.id), b.pos, 1.0, inter, b.owner, &calc);
    }
    /// Entity.hurt of a player or a mob by id.
    pub fn hurt_any(&mut self, id: i32, f: f32, src: Src) -> bool {
        match self.players.iter().position(|p| p.eid == id) { Some(pi) => self.player_hurt(pi, f, src), None => self.hurt_mob_id(id, f, src) }
    }
    /// Level.getEntity(id).position() of a mob or a player.
    pub fn any_entity_pos(&self, id: i32) -> Option<[f64; 3]> { self.liv(id).map(|l| l.pos) }
    fn any_entity_pos_eye(&self, id: i32) -> Option<([f64; 3], f64)> { self.liv(id).map(|l| (l.pos, l.eye_y())) }
    /// The bosses' ServerBossEvent: the players that track the wither see its bar (startSeenByPlayer / stopSeenByPlayer), the progress.
    pub fn wither_bars(&mut self) {
        let list: Vec<(i32, f32, Vec<i32>)> = self.ents.live().filter(|m| m.kind == Kind::Wither).map(|m| (m.id, sv(m).bar_progress, sv(m).bar.clone())).collect();
        for (id, prog, had) in list {
            let now: Vec<i32> = self.players.iter().filter(|p| p.tracking.contains(&id)).map(|p| p.eid).collect();
            for &e in &now { if !had.contains(&e) { self.boss_bar(id, e, 0, prog); } else { self.boss_bar(id, e, 2, prog); } }
            for &e in &had { if !now.contains(&e) { self.boss_bar(id, e, 1, prog); } }
            if let Some(m) = self.ents.get_mut(id) { st(m).bar = now; }
        }
    }
    /// ClientboundBossEventPacket (0 add, 1 remove, 2 progress) of a wither's bar (purple, PROGRESS, darken screen) to one player; the
    /// progress update only when it changed (ServerBossEvent.setProgress).
    fn boss_bar(&mut self, id: i32, eid: i32, action: i32, prog: f32) {
        let Some(pi) = self.players.iter().position(|p| p.eid == eid) else { return };
        let key = (id, eid);
        if action == 2 && self.ents.boss.bars.get(&key).map_or(false, |p| p.to_bits() == prog.to_bits()) { return; }
        if action == 1 { self.ents.boss.bars.remove(&key); } else { self.ents.boss.bars.insert(key, prog); }
        let uuid = format!("{:032x}", ((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128 | 0xB055);
        let mut f = vec![("entityUUID", J::st(&uuid)), ("action", J::n(action))];
        if action == 0 { f.push(("title", J::o(vec![("translate", J::st("entity.minecraft.wither"))]))); f.push(("health", J::n(prog as f64))); f.push(("color", J::n(5.0))); f.push(("dividers", J::n(0.0))); f.push(("flags", J::n(1.0))); }
        if action == 2 { f.push(("health", J::n(prog as f64))); }
        self.send(pi, "boss_bar", J::o(f));
    }
}
/// LivingEntity.heal.
pub fn heal(m: &mut Mob, f: f32) { if m.hp > 0.0 { let h = m.hp + f; m.set_hp(h); } }
