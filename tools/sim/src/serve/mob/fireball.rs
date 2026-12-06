//! The fireballs of the nether family (unit U5) as vanilla 1.21.1 runs them:
//!   AbstractHurtingProjectile: the constructor (moveTo at the shooter, assignDirectionalMovement: the direction normalised x
//!     accelerationPower 0.1), tick (the owner gone or the chunk unloaded: discarded; Projectile.checkLeftOwner; the hit on the move vector:
//!     ProjectileUtil.getHitResultOnMoveVector with COLLIDER blocks and the entities in the box expanded by the motion and inflated by 1,
//!     each box inflated by 0.3; hitTargetOrDeflectSelf; the motion (v + normalize(v) x accelerationPower) x inertia 0.95, 0.8 in water;
//!     setPos), onDeflection (accelerationPower 0.1 when a player redirects it), hurt.
//!   SmallFireball: onHitEntity (igniteForSeconds(5), 5 fireball damage, the fire ticks restored when the hit does not count), onHitBlock (a
//!     fire on the face's cell when it is empty, unless a mob's ball and mobGriefing off), discarded on any hit.
//!   LargeFireball: onHitEntity (6 fireball damage), onHit (Level.explode with explosionPower, ExplosionInteraction.MOB), discarded.
//!   Player.attack of a REDIRECTABLE_PROJECTILE (the large fireball): Projectile.deflect(AIM_DEFLECT): the player's look as the motion, the
//!     player its owner. The ShootFireball goals of the blaze and the ghast (BlazeAttackGoal.tick, GhastShootFireballGoal.tick) live here.
//! Not modelled: the fire a large fireball's explosion lights (Explosion with fire: the server's explosion has none), the particles.
use super::boom::Interaction;
use super::nether::{ball_bb, get, set_charged, set_ghast_charging};
use super::{dist2, meets, Liv, Mob, Server, Src};
use crate::jrand::JRandom;

/// A SmallFireball or LargeFireball in flight.
#[derive(Clone, Debug)]
pub struct Ball {
    pub id: i32, pub small: bool, pub owner: Option<i32>, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32,
    /// accelerationPower, LargeFireball.explosionPower, Projectile.leftOwner.
    pub accel: f64, pub power: i32, pub left_owner: bool, pub removed: bool, pub rng: JRandom,
}

impl Server {
    /// new SmallFireball / LargeFireball(level, owner, direction[, power]): at the owner's feet with its rotation, the direction normalised
    /// x 0.1, then setPos to `at`. Joins the level (addFreshEntity): ticked after the entity list, as the llamas' spit.
    pub fn shoot_ball(&mut self, m: &Mob, dir: [f64; 3], at: [f64; 3], small: bool, power: i32) -> i32 {
        let id = self.alloc_eid();
        let rng = self.ents.rng();
        let n = super::cave::normalize(dir);
        let vel = [n[0] * 0.1, n[1] * 0.1, n[2] * 0.1];
        self.ents.neth.balls.push(Ball { id, small, owner: Some(m.id), pos: at, vel, yaw: m.yaw, pitch: m.pitch, accel: 0.1, power, left_owner: false, removed: false, rng });
        id
    }
    /// The fireballs' ticks (after the entity list), then the gone ones leave.
    pub fn tick_balls(&mut self) {
        let mut list = std::mem::take(&mut self.ents.neth.balls);
        for b in list.iter_mut() { if !b.removed { self.ball_tick(b); } }
        let gone: Vec<i32> = list.iter().filter(|b| b.removed).map(|b| b.id).collect();
        list.retain(|b| !b.removed);
        list.extend(std::mem::take(&mut self.ents.neth.balls));
        self.ents.neth.balls = list;
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } }
    }
    /// AbstractHurtingProjectile.tick.
    fn ball_tick(&mut self, b: &mut Ball) {
        let owner_gone = b.owner.map_or(false, |o| self.liv(o).map_or(true, |l| !l.alive) && !self.players.iter().any(|p| p.eid == o));
        if owner_gone || self.s.blk(b.pos[0].floor() as i32, 0, b.pos[2].floor() as i32).is_none() { b.removed = true; return; }
        let (yo, po) = (b.yaw, b.pitch);                                         // Entity.baseTick's yRotO, xRotO
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs)
        self.projectile_shot(b.id, b.pos, b.owner);
        // Projectile.checkLeftOwner
        if !b.left_owner {
            let bb = ball_bb(b.pos, b.small);
            let q = expand_inflate(&bb, b.vel, 1.0);
            b.left_owner = !b.owner.and_then(|o| self.liv(o)).map_or(false, |o| meets(&o.bb(), &q));
        }
        // ProjectileUtil.getHitResultOnMoveVector(this, canHitEntity, COLLIDER)
        let from = b.pos;
        let mut to = [from[0] + b.vel[0], from[1] + b.vel[1], from[2] + b.vel[2]];
        let block = super::clip(&self.s, from, to);
        if let Some((p, _)) = block { to = p; }
        let q = expand_inflate(&ball_bb(from, b.small), b.vel, 1.0);
        let mut hit: Option<(f64, i32)> = None;
        for l in self.entities_in(q, None) {
            if !l.alive || l.spectator || (Some(l.id) == b.owner && !b.left_owner) { continue; }
            let e = l.bb(); let e = [e[0] - 0.3, e[1] - 0.3, e[2] - 0.3, e[3] + 0.3, e[4] + 0.3, e[5] + 0.3];
            let t = super::arrow::segment_enters(&e, from, to);
            if let Some(t) = t { let d = t * t; if hit.map_or(true, |h| d < h.0) { hit = Some((d, l.id)); } }
        }
        if let Some((_, id)) = hit { self.ball_hit(b, Some(id), None); }
        else if let Some((p, c)) = block { self.ball_hit(b, None, Some((p, c))); }
        // ProjectileUtil.rotateTowardsMovement(this, 0.2F) (serve/dt10.rs, unit DT10)
        if let Some((y, x)) = super::super::dt10::rotate_towards(yo, po, b.yaw, b.pitch, b.vel) { b.yaw = y; b.pitch = x; }
        // the motion: inertia 0.95 (0.8 in water), the acceleration along the motion
        let c = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
        let h = if self.bf(c).fluid == 1 { 0.8f32 } else { 0.95f32 } as f64;
        let v = b.vel; let n = super::cave::normalize(v);
        let next = [b.pos[0] + v[0], b.pos[1] + v[1], b.pos[2] + v[2]];
        b.vel = [(v[0] + n[0] * b.accel) * h, (v[1] + n[1] * b.accel) * h, (v[2] + n[2] * b.accel) * h];
        b.pos = next;
    }
    /// Projectile.onHit of the two fireballs.
    fn ball_hit(&mut self, b: &mut Ball, ent: Option<i32>, block: Option<([f64; 3], [i32; 3])>) {
        let ty = if b.owner.is_some() { "fireball" } else { "unattributed_fireball" };
        let src = Src { ty, attacker: b.owner, direct: Some(b.id), pos: Some(b.pos), direct_vel: Some(b.vel) };
        if let Some(id) = ent {
            if b.small {
                // SmallFireball.onHitEntity: igniteForSeconds(5), the hit; a refused hit restores the fire ticks
                match self.players.iter().position(|p| p.eid == id) {
                    Some(pi) => { let old = self.players[pi].fire; self.ignite_player(pi, 100); if !self.player_hurt(pi, 5.0, src) { self.set_player_fire(pi, old); } }
                    None => {
                        let old = self.ents.get(id).map_or(0, |o| o.fire);
                        if let Some(o) = self.ents.get_mut(id) { if !o.kind.fire_immune() && o.fire < 100 { o.fire = 100; o.dirty.flags = true; } }
                        if !self.hurt_mob_id(id, 5.0, src) { if let Some(o) = self.ents.get_mut(id) { if o.fire != old { o.fire = old; o.dirty.flags = true; } } }
                    }
                }
            } else {
                match self.players.iter().position(|p| p.eid == id) { Some(pi) => { self.player_hurt(pi, 6.0, src); } None => { self.hurt_mob_id(id, 6.0, src); } }
            }
        } else if let Some((hp, c)) = block {
            if b.small {
                // SmallFireball.onHitBlock: fire on the face's cell (a mob's ball needs mobGriefing)
                let mob_owner = b.owner.map_or(false, |o| self.ents.get(o).is_some());
                if !mob_owner || self.rule("mobGriefing") {
                    let f = super::thrown::face_of(hp, c);
                    let p = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
                    if self.bf(p).air { self.place_fire(p); }
                }
            }
        }
        if !b.small {
            // LargeFireball.onHit: Level.explode(this, x, y, z, power, mobGriefing, MOB)
            let inter = if self.rule("mobGriefing") { Interaction::DestroyWithDecay } else { Interaction::Keep };
            self.explode(Some(b.id), b.pos, b.power as f32, inter, b.owner);
        }
        b.removed = true;
    }
    /// BaseFireBlock.getState: soul fire on the soul fire base blocks, else fire (with its age 0), set with updates.
    fn place_fire(&mut self, p: [i32; 3]) {
        let below = self.s.name(p[0], p[1] - 1, p[2]).to_string();
        let name = if matches!(below.as_str(), "soul_sand" | "soul_soil") { "soul_fire" } else { "fire" };
        let id = self.d.bid(name);
        crate::redstone::level_set(&mut self.s, p, id, 3);
    }
    /// Player.attack of a large fireball (REDIRECTABLE_PROJECTILE): Projectile.deflect(AIM_DEFLECT, player, player, true): the player's look
    /// as the motion, the player its owner, accelerationPower 0.1. True when the target was a fireball.
    pub fn deflect_ball(&mut self, pi: usize, target: i32) -> bool {
        let Some(i) = self.ents.neth.balls.iter().position(|b| b.id == target && !b.removed) else { return false };
        if self.ents.neth.balls[i].small { return true; }
        let p = &self.players[pi];
        let v = super::cave::normalize(super::cave::view_vector(p.pitch as f32, p.yaw as f32));
        let eid = p.eid;
        let b = &mut self.ents.neth.balls[i];
        b.vel = v; b.owner = Some(eid); b.accel = 0.1;
        true
    }
    /// The fireballs' packets: AddEntity (data: the owner's id) to the players within 4 chunks, the motion every 10 ticks (ServerEntity of
    /// EntityType.FIREBALL / SMALL_FIREBALL: tracking range 4, update interval 10).
    pub fn track_balls(&mut self) {
        let list: Vec<(i32, bool, [f64; 3], [f64; 3], f32, f32, Option<i32>)> = self.ents.neth.balls.iter().filter(|b| !b.removed).map(|b| (b.id, b.small, b.pos, b.vel, b.yaw, b.pitch, b.owner)).collect();
        for v in 0..self.players.len() {
            for &(id, small, pos, vel, yaw, pitch, owner) in &list {
                let (w, has) = (self.watches(v, pos, 4), self.players[v].tracking.contains(&id));
                if w && !has { self.spawn_object_to(v, id, if small { "small_fireball" } else { "fireball" }, pos, vel, yaw, pitch, owner.map_or(0, |o| o as i64)); }
                else if !w && has { self.destroy_for(v, id); }
            }
        }
        for (id, _, pos, vel, ..) in list { self.send_object_changes(id, pos, vel, 10, false); }
    }

    // ---- the shooting goals ----
    /// Blaze.BlazeAttackGoal.tick.
    pub fn blaze_attack_tick(&mut self, m: &mut Mob, step: &mut i32, time: &mut i32, last_seen: &mut i32) {
        *time -= 1;
        let Some(l) = m.target.and_then(|t| self.liv(t)) else { return };
        let bl = self.sees(m, &l);
        if bl { *last_seen = 0; } else { *last_seen += 1; }
        let d = dist2(m.pos, l.pos);
        if d < 4.0 {
            if !bl { return; }
            if *time <= 0 { *time = 20; self.do_hurt_target(m, &l); }
            m.mv.wanted = l.pos; m.mv.speed = 1.0; m.mv.op = 1;
        } else if d < m.a.follow.value() * m.a.follow.value() && bl {
            let e = l.pos[0] - m.pos[0];
            let f = (l.pos[1] + l.h as f64 * 0.5) - (m.pos[1] + m.h as f64 * 0.5);
            let g = l.pos[2] - m.pos[2];
            if *time <= 0 {
                *step += 1;
                if *step == 1 { *time = 60; set_charged(m, true); }
                else if *step <= 4 { *time = 6; }
                else { *time = 100; *step = 0; set_charged(m, false); }
                if *step > 1 {
                    let h = d.sqrt().sqrt() * 0.5;
                    // the shoot sound's level event 1018 has no draw
                    let x = m.rng.triangle(e, 2.297 * h);
                    let z = m.rng.triangle(g, 2.297 * h);
                    let at = [m.pos[0], m.pos[1] + m.h as f64 * 0.5 + 0.5, m.pos[2]];
                    self.shoot_ball(m, [x, f, z], at, true, 1);
                }
            }
            super::goals::set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, 10.0);
        } else if *last_seen < 5 {
            m.mv.wanted = l.pos; m.mv.speed = 1.0; m.mv.op = 1;
        }
    }
    /// Ghast.GhastShootFireballGoal.tick.
    pub fn ghast_shoot_tick(&mut self, m: &mut Mob, charge: &mut i32) {
        let Some(l) = m.target.and_then(|t| self.liv(t)) else { return };
        if dist2(l.pos, m.pos) < 4096.0 && self.sees(m, &l) {
            *charge += 1;
            if *charge == 20 {
                let v = super::cave::view_vector(m.pitch, m.yaw);
                let f = l.pos[0] - (m.pos[0] + v[0] * 4.0);
                let g = (l.pos[1] + l.h as f64 * 0.5) - (0.5 + m.pos[1] + m.h as f64 * 0.5);
                let h = l.pos[2] - (m.pos[2] + v[2] * 4.0);
                let at = [m.pos[0] + v[0] * 4.0, m.pos[1] + m.h as f64 * 0.5 + 0.5, m.pos[2] + v[2] * 4.0];
                let power = get(m, |n| n.power, 1);
                self.shoot_ball(m, [f, g, h], at, false, power);
                *charge = -40;
            }
        } else if *charge > 0 { *charge -= 1; }
        set_ghast_charging(m, *charge > 10);
    }
    /// Whether a living target is in the list (for the tests).
    pub fn ball_count(&self) -> usize { self.ents.neth.balls.iter().filter(|b| !b.removed).count() }
}
/// AABB.expandTowards(v).inflate(d).
fn expand_inflate(b: &[f64; 6], v: [f64; 3], d: f64) -> [f64; 6] {
    [b[0].min(b[0] + v[0]) - d, b[1].min(b[1] + v[1]) - d, b[2].min(b[2] + v[2]) - d, b[3].max(b[3] + v[0]) + d, b[4].max(b[4] + v[1]) + d, b[5].max(b[5] + v[2]) + d]
}
pub fn _liv(_: &Liv) {}
