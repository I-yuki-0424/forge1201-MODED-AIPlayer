//! Phantom and PhantomSpawner of vanilla 1.21.1 (unit U3): the size (ID_SIZE 0-64: the dimensions x (1 + 0.15 size) and attack damage
//! 6 + size, applied only when the synched value changes, so a fresh size-0 phantom keeps the attribute's default 2 as in vanilla),
//! finalizeSpawn (the anchor 5 above, size 0), the goals (PhantomAttackStrategyGoal's CIRCLE / SWOOP phases with the anchor 20-39 above the
//! target, PhantomSweepAttackGoal with the bite (level event 1039) and the cat check, PhantomCircleAroundAnchorGoal, the target goal's
//! 60-tick scan of the players under it, highest first), PhantomMoveControl (the turning speed 0.2-1.8), the empty PhantomLookControl,
//! PhantomBodyRotationControl, FlyingMob.travel, the sun (Mob.isSunBurnTick: 8 s of fire; mod.rs's undead burning), and PhantomSpawner (the
//! custom spawner after the chunks: every 60-119 s at night, per player at or above sea level under the open sky, the local difficulty
//! roll, Stats.TIME_SINCE_REST over 72000 by a nextInt draw, 1 + nextInt(difficulty + 1) phantoms 20-34 above).
use super::cave::Cave;
use super::goals::reduced;
use super::{atan2, wrap, Kind, Mob, Server, DEG};
use crate::jrand::{mth_cos, mth_sin};

fn st(m: &mut Mob) -> &mut Cave { m.cave.get_or_insert_with(Box::default) }
fn cv(m: &Mob) -> Cave { m.cave.as_deref().cloned().unwrap_or_default() }

/// Phantom.setPhantomSize: clamped to 0-64; updatePhantomSizeInfo runs only when the synched value changes.
pub fn set_size(m: &mut Mob, i: i32) {
    let j = i.clamp(0, 64);
    if cv(m).size == j { return; }
    st(m).size = j; m.dirty.own = true;
    let (w, h, eye) = m.kind.dims();
    let f = 1.0f32 + 0.15f32 * j as f32;
    m.w = w * f; m.h = h * f; m.eye = eye * f;
    m.a.damage.base = (6 + j) as f64;
}
/// PhantomCircleAroundAnchorGoal.selectNext.
pub fn circle_select_next(m: &mut Mob, angle: &mut f32, distance: f32, height: f32, clockwise: f32) {
    if cv(m).anchor == [0, 0, 0] { let c = m.cell(); st(m).anchor = c; }
    *angle += clockwise * 15.0 * 0.017453292f32;
    let a = cv(m).anchor;
    st(m).move_target = [a[0] as f64 + (distance * mth_cos(*angle)) as f64, a[1] as f64 + (-4.0f32 + height) as f64, a[2] as f64 + (distance * mth_sin(*angle)) as f64];
}
/// Mth.approach / approachDegrees / degreesDifference.
fn approach(f: f32, g: f32, h: f32) -> f32 { let i = h.abs(); if f < g { (f + i).clamp(f, g) } else { (f - i).clamp(g, f) } }
fn deg_diff(f: f32, g: f32) -> f32 { wrap(g - f) }
fn approach_deg(f: f32, g: f32, h: f32) -> f32 { let i = deg_diff(f, g); approach(f, f + i, h) }

/// PhantomMoveControl.tick. True: it is a phantom.
pub fn move_control(m: &mut Mob) -> bool {
    if m.kind != Kind::Phantom { return false; }
    if m.hcoll { m.yaw += 180.0; st(m).ph_speed = 0.1; }
    let mt = cv(m).move_target;
    let (mut d, e, mut f) = (mt[0] - m.pos[0], mt[1] - m.pos[1], mt[2] - m.pos[2]);
    let mut g = (d * d + f * f).sqrt();
    if g.abs() > 1.0E-5f32 as f64 {
        let h = 1.0 - (e * 0.7f32 as f64).abs() / g;
        d *= h; f *= h;
        g = (d * d + f * f).sqrt();
        let i = (d * d + f * f + e * e).sqrt();
        let j = m.yaw;
        let k = atan2(f, d) as f32;
        let l = wrap(m.yaw + 90.0);
        let mm = wrap(k * (180.0f32 / std::f32::consts::PI));
        m.yaw = approach_deg(l, mm, 4.0) - 90.0;
        m.body = m.yaw;
        let sp = cv(m).ph_speed;
        let sp = if deg_diff(j, m.yaw).abs() < 3.0 { approach(sp, 1.8, 0.005 * (1.8 / sp)) } else { approach(sp, 0.2, 0.025) };
        st(m).ph_speed = sp;
        let n = (-(atan2(-e, g) * 180.0f32 as f64 / std::f32::consts::PI as f64)) as f32;
        m.pitch = n;
        let o = m.yaw + 90.0;
        let p = (sp * mth_cos(o * DEG)) as f64 * (d / i).abs();
        let q = (sp * mth_sin(o * DEG)) as f64 * (f / i).abs();
        let r = (sp * mth_sin(n * DEG)) as f64 * (e / i).abs();
        let v = m.vel;
        m.vel = [v[0] + (p - v[0]) * 0.2, v[1] + (r - v[1]) * 0.2, v[2] + (q - v[2]) * 0.2];
    }
    true
}
/// PhantomBodyRotationControl.clientTick. True: it is a phantom.
pub fn body_rotation(m: &mut Mob) -> bool { if m.kind != Kind::Phantom { return false; } m.head = m.body; m.body = m.yaw; true }

impl Server {
    /// FlyingMob.travel (Phantom). True when it handled the travel.
    pub fn cave_travel(&mut self, m: &mut Mob, input: [f64; 3]) -> bool {
        if m.kind != Kind::Phantom { return false; }
        if m.in_water {
            self.move_relative(m, 0.02, input); let v = m.vel; self.do_move(m, v);
            let s = 0.8f32 as f64; m.vel = [m.vel[0] * s, m.vel[1] * s, m.vel[2] * s];
        } else if m.in_lava() {
            self.move_relative(m, 0.02, input); let v = m.vel; self.do_move(m, v);
            m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.5, m.vel[2] * 0.5];
        } else {
            let fr = |srv: &Server, m: &Mob| if m.ground { srv.bf(srv.on_pos(m, 0.500001)).friction * 0.91 } else { 0.91f32 };
            let f = fr(self, m);
            let g = 0.16277137f32 / (f * f * f);
            let f = fr(self, m);
            self.move_relative(m, if m.ground { 0.1 * g } else { 0.02 }, input);
            let v = m.vel; self.do_move(m, v);
            let s = f as f64; m.vel = [m.vel[0] * s, m.vel[1] * s, m.vel[2] * s];
        }
        true
    }
    /// Mob.canAttack(target, TargetingConditions.DEFAULT) for the phantom's target.
    pub fn phantom_can_attack_target(&mut self, m: &mut Mob) -> bool {
        let Some(l) = m.target.and_then(|t| self.liv(t)) else { return false };
        let c = super::goals::Cond::combat(-1.0);
        self.cond_test(m, &c, &l)
    }
    /// PhantomAttackPlayerTargetGoal.canUse: every 60 ticks the players within (16, 64, 16) of its box (range 64), highest first, the first it
    /// can attack becomes the target.
    pub fn phantom_scan(&mut self, m: &mut Mob, next: &mut i32) -> bool {
        if *next > 0 { *next -= 1; return false; }
        *next = reduced(60);
        let b = m.bb();
        let b = [b[0] - 16.0, b[1] - 64.0, b[2] - 16.0, b[3] + 16.0, b[4] + 64.0, b[5] + 16.0];
        let c = super::goals::Cond::combat(64.0);
        let mut list = vec![];
        for pi in 0..self.players.len() {
            let l = self.player_liv(pi);
            if !(l.pos[0] >= b[0] && l.pos[0] < b[3] && l.pos[1] >= b[1] && l.pos[1] < b[4] && l.pos[2] >= b[2] && l.pos[2] < b[5]) { continue; }
            if self.cond_test(m, &c, &l) { list.push(l); }
        }
        list.sort_by(|a, b| b.pos[1].partial_cmp(&a.pos[1]).unwrap_or(std::cmp::Ordering::Equal));
        let d = super::goals::Cond::combat(-1.0);
        for l in list { if self.cond_test(m, &d, &l) { m.target = Some(l.id); return true; } }
        false
    }
    /// PhantomAttackStrategyGoal.setAnchorAboveTarget.
    pub fn phantom_anchor_above_target(&mut self, m: &mut Mob) {
        let Some(l) = m.target.and_then(|t| self.liv(t)) else { return };
        let c = [l.pos[0].floor() as i32, l.pos[1].floor() as i32, l.pos[2].floor() as i32];
        let mut a = [c[0], c[1] + 20 + m.rng.next_int_b(20), c[2]];
        if a[1] < super::undead::SEA { a[1] = super::undead::SEA + 1; }
        st(m).anchor = a;
    }
    /// PhantomAttackStrategyGoal.stop: the anchor 10-29 over the MOTION_BLOCKING height at its column.
    pub fn phantom_strategy_stop(&mut self, m: &mut Mob) {
        let a = cv(m).anchor;
        let mut y = crate::tile::MINY + crate::tile::HEIGHT - 1;
        while y >= crate::tile::MINY { let b = self.bf([a[0], y, a[2]]); let n = self.s.name(a[0], y, a[2]); if (b.solid && n != "cobweb" && n != "bamboo_sapling") || b.fluid != 0 { break; } y -= 1; }
        let h = y + 1;
        st(m).anchor = [a[0], h + 10 + m.rng.next_int_b(20), a[2]];
    }
    /// PhantomAttackStrategyGoal.tick.
    pub fn phantom_strategy_tick(&mut self, m: &mut Mob, next: &mut i32) {
        if cv(m).swoop { return; }
        *next -= 1;
        if *next <= 0 {
            st(m).swoop = true;
            self.phantom_anchor_above_target(m);
            *next = reduced((8 + m.rng.next_int_b(4)) * 20);
            let _ = m.rng.next_float();
        }
    }
    /// PhantomSweepAttackGoal.canContinueToUse (cats: every 20 ticks within 16; they hiss).
    pub fn phantom_sweep_continue(&mut self, m: &mut Mob, scared: &mut bool, cat_tick: &mut i32) -> bool {
        let Some(l) = m.target.and_then(|t| self.liv(t)) else { return false };
        if !l.alive || (l.player.is_some() && (l.spectator || l.creative)) { return false; }
        if !(m.target.is_some() && cv(m).swoop) { return false; }
        if m.tick_count > *cat_tick {
            *cat_tick = m.tick_count + 20;
            let b = m.bb();
            *scared = self.entities_in([b[0] - 16.0, b[1] - 16.0, b[2] - 16.0, b[3] + 16.0, b[4] + 16.0, b[5] + 16.0], Some(m.id)).iter().any(|e| e.alive && e.kind == Some(Kind::Cat));
        }
        !*scared
    }
    /// PhantomSweepAttackGoal.tick: dive at the target's middle; a touch bites (doHurtTarget, level event 1039) and ends the swoop, so does a
    /// wall or being hurt.
    pub fn phantom_sweep_tick(&mut self, m: &mut Mob) {
        let Some(l) = m.target.and_then(|t| self.liv(t)) else { return };
        st(m).move_target = [l.pos[0], l.pos[1] + l.h as f64 * 0.5, l.pos[2]];
        let b = m.bb(); let r = 0.2f32 as f64;
        if super::meets(&[b[0] - r, b[1] - r, b[2] - r, b[3] + r, b[4] + r, b[5] + r], &l.bb()) {
            self.do_hurt_target(m, &l);
            st(m).swoop = false;
            self.level_event(1039, m.cell(), 0);
        } else if m.hcoll || m.hurt_time > 0 { st(m).swoop = false; }
    }
    /// PhantomCircleAroundAnchorGoal.tick.
    pub fn phantom_circle_tick(&mut self, m: &mut Mob, angle: &mut f32, distance: &mut f32, height: &mut f32, clockwise: &mut f32) {
        if m.rng.next_int_b(reduced(350)) == 0 { *height = -4.0 + m.rng.next_float() * 9.0; }
        if m.rng.next_int_b(reduced(250)) == 0 { *distance += 1.0; if *distance > 15.0 { *distance = 5.0; *clockwise = -*clockwise; } }
        if m.rng.next_int_b(reduced(450)) == 0 { *angle = m.rng.next_float() * 2.0 * std::f32::consts::PI; circle_select_next(m, angle, *distance, *height, *clockwise); }
        if super::dist2(cv(m).move_target, m.pos) < 4.0 { circle_select_next(m, angle, *distance, *height, *clockwise); }
        let c = m.cell();
        let mt = cv(m).move_target;
        if mt[1] < m.pos[1] && !self.bf([c[0], c[1] - 1, c[2]]).air { *height = height.max(1.0); circle_select_next(m, angle, *distance, *height, *clockwise); }
        let mt2 = cv(m).move_target;
        let _ = mt;
        if mt2[1] > m.pos[1] && !self.bf([c[0], c[1] + 1, c[2]]).air { *height = height.min(-1.0); circle_select_next(m, angle, *distance, *height, *clockwise); }
    }

    // ---- the custom spawners ----
    /// ServerChunkCache.tickChunks' customSpawners step (doMobSpawning): PhantomSpawner (the other custom spawners belong to other units).
    pub fn custom_spawners(&mut self) {
        if !self.rule("doMobSpawning") { return; }
        self.phantom_spawner();
    }
    /// PhantomSpawner.tick(level, spawnEnemies, spawnFriendlies).
    pub fn phantom_spawner(&mut self) {
        if self.difficulty == 0 || !self.rule("doInsomnia") || !Kind::Phantom.implemented() { return; }
        self.ents.cave.phantom_next -= 1;
        if self.ents.cave.phantom_next > 0 { return; }
        let add = (60 + self.s.rt.random.next_int_b(60)) * 20;
        self.ents.cave.phantom_next += add;
        if (self.s.rs.sky_darken as i32) < 5 { return; }
        for pi in 0..self.players.len() {
            if self.players[pi].gm == 3 { continue; }
            let pp = self.players[pi].pos;
            let bp = [pp[0].floor() as i32, pp[1].floor() as i32, pp[2].floor() as i32];
            if !(bp[1] >= super::undead::SEA && crate::ticking::sky_light(&mut self.s, bp) >= 15) { continue; }
            let (eff, _) = self.local_difficulty();
            if !(eff > self.s.rt.random.next_float() * 3.0) { continue; }
            let eid = self.players[pi].eid;
            let j = self.ents.cave.rest.get(&eid).copied().unwrap_or(0).max(1);
            if self.s.rt.random.next_int_b(j) < 72000 { continue; }
            let up = 20 + self.s.rt.random.next_int_b(15);
            let ex = -10 + self.s.rt.random.next_int_b(21);
            let so = -10 + self.s.rt.random.next_int_b(21);
            let p = [bp[0] + ex, bp[1] + up, bp[2] + so];
            let b = self.bf(p);
            let empty = !b.full && !b.signal && b.fluid == 0 && !b.no_spawn_inside && !(b.danger || b.burning);
            if !empty { continue; }
            let l = 1 + self.s.rt.random.next_int_b(self.difficulty as i32 + 1);
            let mut group = None;
            for _ in 0..l {
                let mut ph = self.new_mob(Kind::Phantom, [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], 0.0);
                self.finalize_spawn(&mut ph, "natural", &mut group);
                self.add_mob(ph);
            }
        }
    }
}
