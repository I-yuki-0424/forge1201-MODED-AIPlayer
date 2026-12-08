//! Arrows shot by skeletons as vanilla 1.21.1 flies them: AbstractSkeleton.performRangedAttack (ProjectileUtil.getMobArrow with
//! setBaseDamageFromMob's triangle, Projectile.shoot with the inaccuracy 14 - 4 x difficulty, the aim 0.2 x the horizontal distance above
//! a third of the target's height), AbstractArrow.tick (Entity.baseTick's fluids, the COLLIDER clip of the move, the entity hit along it
//! (ProjectileUtil.getEntityHitResult, boxes inflated by 0.3, owner excluded until it has left), onHitEntity (ceil(speed x base damage), the
//! arrow damage with the projectile's knockback direction, the arrow count), onHitBlock (stuck 0.05 short of the hit, inGround), the 0.99 /
//! 0.6 (water) drag, gravity 0.05, the rotation lerp, falling when its block goes, despawn after 1200 ticks in the ground).
use super::{bb_of, clip, Ent, Liv, Mob, Server, Src};
use crate::jrand::JRandom;

#[derive(Clone, Debug)]
pub struct Arrow {
    pub id: i32, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32, pub yaw_o: f32, pub pitch_o: f32, pub owner: Option<i32>, pub left_owner: bool,
    pub damage: f64, pub in_ground: bool, pub last_state: Option<u16>, pub life: i32, pub shake: i32, pub removed: bool, pub rng: JRandom, pub in_water: bool,
    pub first: bool, pub fire: i32, pub hit_ground_sent: bool,
    /// Arrow's custom effects (a stray's slowness, a bogged's poison: undead.rs), ThrownTrident (damage 8, water inertia 0.99) and its dealtDamage.
    pub fx: Vec<crate::serve::effect::Inst>, pub trident: bool, pub dealt: bool,
}

/// AABB.clip: where the segment enters the box (None when it starts inside or misses).
fn aabb_clip(b: &[f64; 6], from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let mut best: Option<f64> = None;
    for ax in 0..3 {
        for (plane, sign) in [(b[ax], 1.0), (b[ax + 3], -1.0)] {
            if d[ax] * sign <= 1.0E-7 { continue; }
            let t = (plane - from[ax]) / d[ax];
            if !(0.0..1.0).contains(&t) || best.map_or(false, |x| t >= x) { continue; }
            let (o1, o2) = ((ax + 1) % 3, (ax + 2) % 3);
            let (p1, p2) = (from[o1] + t * d[o1], from[o2] + t * d[o2]);
            if p1 >= b[o1] - 1.0E-7 && p1 <= b[o1 + 3] + 1.0E-7 && p2 >= b[o2] - 1.0E-7 && p2 <= b[o2 + 3] + 1.0E-7 { best = Some(t); }
        }
    }
    best
}
/// AABB.clip's entry fraction for the other projectiles (thrown.rs).
pub fn segment_enters(b: &[f64; 6], from: [f64; 3], to: [f64; 3]) -> Option<f64> { aabb_clip(b, from, to) }
fn lerp_rot(mut f: f32, g: f32) -> f32 { while g - f < -180.0 { f -= 360.0; } while g - f >= 180.0 { f += 360.0; } f + 0.2 * (g - f) }
fn rot_of(v: [f64; 3]) -> (f32, f32) {
    let h = (v[0] * v[0] + v[2] * v[2]).sqrt();
    (crate::deg::to_deg(super::atan2(v[0], v[2])), crate::deg::to_deg(super::atan2(v[1], h)))
}

impl Server {
    /// AbstractSkeleton.performRangedAttack(target, power).
    pub fn perform_ranged_attack(&mut self, m: &mut Mob, t: &Liv, power: f32) {
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let pos = [m.pos[0], m.eye_y() - 0.1f32 as f64, m.pos[2]];
        let damage = (power * 2.0) as f64 + rng.triangle(self.difficulty as f64 * 0.11, 0.57425);
        let d = t.pos[0] - pos[0] + (m.pos[0] - m.pos[0]);
        let e = t.pos[1] + t.h as f64 * 0.3333333333333333 - pos[1];
        let g = t.pos[2] - pos[2];
        let h = (d * d + g * g).sqrt();
        // Projectile.shoot(d, e + h * 0.2, g, 1.6, 14 - difficulty x 4)
        let (x, y, z) = (d, e + h * 0.2f32 as f64, g);
        let l = (x * x + y * y + z * z).sqrt();
        let n = if l < 1.0E-4 { [0.0; 3] } else { [x / l, y / l, z / l] };
        let inacc = (14 - self.difficulty as i32 * 4) as f32 as f64;
        let s = 0.0172275 * inacc;
        let v = [n[0] + rng.triangle(0.0, s), n[1] + rng.triangle(0.0, s), n[2] + rng.triangle(0.0, s)];
        let v = [v[0] * 1.6f32 as f64, v[1] * 1.6f32 as f64, v[2] * 1.6f32 as f64];
        let (yaw, pitch) = rot_of(v);
        let _ = m.rng.next_float();
        let mut a = Arrow { id, pos, vel: v, yaw, pitch, yaw_o: yaw, pitch_o: pitch, owner: Some(m.id), left_owner: false, damage, in_ground: false, last_state: None, life: 0, shake: 0, removed: false, rng, in_water: false, first: true, fire: -1, hit_ground_sent: false, fx: vec![], trident: false, dealt: false };
        self.u1_arrow(m, &mut a);
        // the bow's enchantments (mob/enchant.rs): power's damage effect (target-independent: added to the base damage the hit reads),
        // flame's projectile_spawned ignite (100 ticks); punch at the hit (enchant_more.rs)
        let bow = if m.equip[0].as_ref().map_or(false, |i| i.id == "bow") { m.equip[0].as_ref() } else { m.equip[1].as_ref() };
        a.damage += super::enchant::damage_bonus(bow, None, true) as f64;
        // AbstractArrow.firedFromWeapon (saved as `weapon`); Entity.remainingFireTicks starts at -getFireImmuneTicks() = -1 (unit deaths)
        if let Some(b) = bow { self.keys.weapons.insert(id, b.clone()); }
        if bow.map_or(0, |b| b.level("flame")) > 0 && a.fire < 100 { a.fire = 100; }
        // the owner's position as the arrow's start (x and z of the skeleton): pos already
        let _ = (m.pos[0] - pos[0], bb_of);
        self.ents.arrows.push(a);
        self.ents.order.push(Ent::Arrow(id));
        self.ents.ev.push(super::track::Ev::SpawnArrow(id));
    }
    /// AbstractArrow.tick.
    pub fn arrow_tick(&mut self, id: i32) {
        let Some(i) = self.ents.arrows.iter().position(|a| a.id == id) else { return };
        if self.ents.arrows[i].removed { return; }
        if !self.keys.owners.is_empty() { self.arrow_owner_resolve(i); }          // Projectile.getOwner by UUID (save_keys.rs)
        let mut a = self.ents.arrows[i].clone();
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs), checkLeftOwner, then Entity.baseTick (the fluids)
        self.projectile_shot(a.id, a.pos, a.owner);
        if !a.left_owner { a.left_owner = self.left_owner(&a); }
        let b = bb_of(a.pos, 0.5, 0.5);
        let (w, _) = crate::fluid::entity_push(&mut self.s, b, &mut a.vel, false, 0.014);
        a.in_water = w;
        crate::fluid::entity_push(&mut self.s, b, &mut a.vel, true, 0.0023333333333333335);
        a.first = false;
        let mut v = a.vel;
        if a.pitch_o == 0.0 && a.yaw_o == 0.0 { let (y, p) = rot_of(v); a.yaw = y; a.pitch = p; a.yaw_o = y; a.pitch_o = p; }
        let cell = [a.pos[0].floor() as i32, a.pos[1].floor() as i32, a.pos[2].floor() as i32];
        let st = self.s.blk(cell[0], cell[1], cell[2]).unwrap_or(self.d.air);
        if !self.ents.table.get(st).air {
            for s in crate::fluid::coll(&self.d, st) {
                let p = [a.pos[0] - cell[0] as f64, a.pos[1] - cell[1] as f64, a.pos[2] - cell[2] as f64];
                if (0..3).all(|k| p[k] >= s[k] && p[k] < s[k + 3]) { a.in_ground = true; break; }
            }
        }
        if a.shake > 0 { a.shake -= 1; }
        // ThrownTrident.tick: inGroundTime over 4 counts as dealt
        if a.trident && a.in_ground && a.life > 4 { a.dealt = true; }
        if a.in_ground {
            let free = !super::collides(&self.s, &[a.pos[0] - 0.06, a.pos[1] - 0.06, a.pos[2] - 0.06, a.pos[0] + 0.06, a.pos[1] + 0.06, a.pos[2] + 0.06]);
            if a.last_state != Some(st) && free {
                a.in_ground = false;
                let (x, y, z) = (a.rng.next_float() * 0.2, a.rng.next_float() * 0.2, a.rng.next_float() * 0.2);
                a.vel = [a.vel[0] * x as f64, a.vel[1] * y as f64, a.vel[2] * z as f64]; a.life = 0;
            } else { a.life += 1; if a.life >= 1200 { a.removed = true; } }
            self.ents.arrows[i] = a;
            self.arrow_in_ground(i);                                            // Arrow.tick (save_keys.rs)
            return;
        }
        let from = a.pos;
        let mut to = [from[0] + v[0], from[1] + v[1], from[2] + v[2]];
        let block_hit = clip(&self.s, from, to);
        if let Some((hp, _)) = block_hit { to = hp; }
        // findHitEntity: the nearest entity whose box (+0.3) the segment enters
        let q = bb_of(a.pos, 0.5, 0.5);
        let sweep = [q[0] + v[0].min(0.0) - 1.0, q[1] + v[1].min(0.0) - 1.0, q[2] + v[2].min(0.0) - 1.0, q[3] + v[0].max(0.0) + 1.0, q[4] + v[1].max(0.0) + 1.0, q[5] + v[2].max(0.0) + 1.0];
        let mut hit: Option<(f64, Liv)> = None;
        for l in self.entities_in(sweep, None) {
            if !l.alive || l.spectator { continue; }
            if Some(l.id) == a.owner && !a.left_owner { continue; }
            if a.dealt { continue; }
            let bb = l.bb(); let bb = [bb[0] - 0.3, bb[1] - 0.3, bb[2] - 0.3, bb[3] + 0.3, bb[4] + 0.3, bb[5] + 0.3];
            if let Some(t) = aabb_clip(&bb, from, to) {
                let p = [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t, from[2] + (to[2] - from[2]) * t];
                let e = (p[0] - from[0]).powi(2) + (p[1] - from[1]).powi(2) + (p[2] - from[2]).powi(2);
                if hit.as_ref().map_or(true, |h| e < h.0) { hit = Some((e, l)); }
            }
        }
        // an end crystal nearer than the entity (mob/boss/crystal.rs)
        if self.crystal_arrow_hit(&mut a, from, to, sweep, hit.as_ref().map(|h| h.0)) { self.ents.arrows[i] = a; return; }
        if let Some((_, l)) = hit {
            self.arrow_hit_entity(&mut a, &l);
        } else if let Some((hp, c)) = block_hit {
            a.last_state = self.s.blk(c[0], c[1], c[2]);
            // Projectile.onHitBlock: BlockState.onProjectileHit (TargetBlock: unit DT7, the face from the hit point)
            if self.name_at(c) == "target" { crate::redstone::target_hit(&mut self.s, c, hp, super::super::dt7::hit_face(hp, c), true); }
            let d = [hp[0] - a.pos[0], hp[1] - a.pos[1], hp[2] - a.pos[2]];
            a.vel = d;
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let k = if l < 1.0E-4 { [0.0; 3] } else { [d[0] / l * 0.05f32 as f64, d[1] / l * 0.05f32 as f64, d[2] / l * 0.05f32 as f64] };
            a.pos = [a.pos[0] - k[0], a.pos[1] - k[1], a.pos[2] - k[2]];
            let _ = a.rng.next_float();
            a.in_ground = true; a.shake = 7;
            // Projectile.onHit: GameEvent.PROJECTILE_LAND at the block hit (mob/boss/vibration.rs)
            let st = self.s.blk(c[0], c[1], c[2]);
            self.game_event(super::boss::vibration::Ge::ProjectileLand, [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5], None, st);
        }
        if a.removed { self.ents.arrows[i] = a; return; }
        v = a.vel;
        let np = [a.pos[0] + v[0], a.pos[1] + v[1], a.pos[2] + v[2]];
        let (y, p) = rot_of(v);
        a.pitch = lerp_rot(a.pitch_o, p); a.yaw = lerp_rot(a.yaw_o, y);
        a.yaw_o = a.yaw; a.pitch_o = a.pitch;
        let m = if a.in_water { if a.trident { 0.99f32 } else { 0.6f32 } } else { 0.99 };
        a.vel = [v[0] * m as f64, v[1] * m as f64, v[2] * m as f64];
        a.vel[1] -= 0.05;
        a.pos = np;
        self.ents.arrows[i] = a;
    }
    /// Projectile.checkLeftOwner: no entity of the owner's in the box swept by the motion and grown by 1.
    fn left_owner(&mut self, a: &Arrow) -> bool {
        let Some(o) = a.owner else { return true };
        let q = bb_of(a.pos, 0.5, 0.5); let v = a.vel;
        let b = [q[0] + v[0].min(0.0) - 1.0, q[1] + v[1].min(0.0) - 1.0, q[2] + v[2].min(0.0) - 1.0, q[3] + v[0].max(0.0) + 1.0, q[4] + v[1].max(0.0) + 1.0, q[5] + v[2].max(0.0) + 1.0];
        !self.entities_in(b, None).iter().any(|l| l.id == o && !l.spectator)
    }
    /// AbstractArrow.onHitEntity.
    fn arrow_hit_entity(&mut self, a: &mut Arrow, l: &Liv) {
        if a.trident { self.trident_hit_entity(a, l); return; }
        // a burning arrow sets the target on fire for 5 s (the fire stays if the hit does not count: setRemainingFireTicks back)
        let fire0 = match l.player { Some(pi) => Some(self.players[pi].fire), None => self.ents.get(l.id).map(|o| o.fire) };
        // an enderman is not set on fire, and a hit that counted (it teleported away) lets the arrow fly on (mob/cave.rs)
        let ender = l.kind == Some(super::Kind::Enderman);
        if a.fire > 0 && !ender { if let Some(pi) = l.player { self.ignite_player(pi, 100); } else if let Some(o) = self.ents.get_mut(l.id) { if o.fire < 100 { o.fire = 100; o.dirty.flags = true; } } }
        let f = (a.vel[0] * a.vel[0] + a.vel[1] * a.vel[1] + a.vel[2] * a.vel[2]).sqrt() as f32;
        let i = ((f as f64) * a.damage).clamp(0.0, 2.147483647E9).ceil() as i32;
        if let Some(o) = a.owner { if let Some(m) = self.ents.get_mut(o) { m.last_hurt_mob = Some(l.id); } }
        let src = Src { ty: "arrow", attacker: a.owner.or(Some(a.id)), direct: Some(a.id), pos: Some(a.pos), direct_vel: Some(a.vel) };
        let ok = match l.player { Some(pi) => self.player_hurt(pi, i as f32, src), None => self.hurt_mob_id(l.id, i as f32, src) };
        if ok && ender { return; }
        if ok {
            // doKnockback: punch (enchant_more.rs)
            match l.player { None => self.arrow_punch(a.owner, a.vel, l.id), Some(pi) => self.arrow_punch_player(a.owner, a.vel, pi) }
            // Arrow.doPostHurtEffects: the custom effects in full
            for e in a.fx.clone() { self.liv_effect(l.id, e); }
            let _ = a.rng.next_float();
            a.removed = true;
        } else {
            if let (Some(f0), true) = (fire0, a.fire > 0) { if let Some(pi) = l.player { self.set_player_fire(pi, f0); } else if let Some(o) = self.ents.get_mut(l.id) { o.fire = f0; } }
            // ProjectileDeflection.REVERSE then x 0.2: the arrow bounces back
            a.vel = [a.vel[0] * -0.5 * 0.2, a.vel[1] * -0.5 * 0.2, a.vel[2] * -0.5 * 0.2];
            a.yaw += 180.0; a.yaw_o += 180.0;
            if a.vel[0] * a.vel[0] + a.vel[1] * a.vel[1] + a.vel[2] * a.vel[2] < 1.0E-7 { a.removed = true; }
        }
    }
    /// ThrownTrident.onHitEntity: 8 damage of type trident (the owner as the cause), dealtDamage, Zombie.killedEntity for its owner, and
    /// the bounce back (x -0.01, -0.1, -0.01).
    fn trident_hit_entity(&mut self, a: &mut Arrow, l: &Liv) {
        let src = Src { ty: "trident", attacker: a.owner.or(Some(a.id)), direct: Some(a.id), pos: Some(a.pos), direct_vel: Some(a.vel) };
        a.dealt = true;
        let ok = match l.player { Some(pi) => self.player_hurt(pi, 8.0, src), None => self.hurt_mob_id(l.id, 8.0, src) };
        if ok {
            if let Some(o) = a.owner.and_then(|o| self.ents.ix.get(&o).copied()) {
                if let Some(mut m) = self.ents.mobs[o].take() { self.u1_killed(&mut m, l); self.ents.mobs[o] = Some(m); }
            }
        }
        a.vel = [a.vel[0] * -0.01, a.vel[1] * -0.1, a.vel[2] * -0.01];
    }
}
