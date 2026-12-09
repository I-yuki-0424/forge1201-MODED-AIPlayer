//! Spells, the family's projectiles and bodies: SpellcasterUseSpellGoal's canUse / start for each spell and their performSpellCasting
//! (Evoker: EvokerSummonSpellGoal, EvokerAttackSpellGoal with createSpellEntity, EvokerWololoSpellGoal; Illusioner: the mirror and blindness
//! spells), EvokerFangs (warmup, the bite at -8 of 6 indirect magic, event 4, 22 ticks of life), the pillager's crossbow shot
//! (CrossbowAttackMob.performCrossbowAttack -> CrossbowItem.performShooting / shootProjectile at 1.6 with inaccuracy 14 - 4 x difficulty),
//! Vex (VexMoveControl, the noPhysics travel without gravity), Ravager.aiStep (speed, leaves, roar, stun), Snowball (the snow golem's).
use super::super::super::effect::{Eff, Inst};
use super::super::arrow::{segment_enters, Arrow};
use super::super::{bb_of, clip, dist2, Ent, Kind, Liv, Mob, Server, Src};
use crate::jrand::{mth_cos, mth_sin, JRandom};
use crate::json::J;

/// An EvokerFangs (0.5 x 0.8).
#[derive(Clone, Debug)]
pub struct Fangs { pub id: i32, pub pos: [f64; 3], pub yaw: f32, pub warmup: i32, pub life: i32, pub sent: bool, pub owner: Option<i32>, pub removed: bool }
/// A Snowball (0.25 x 0.25).
#[derive(Clone, Debug)]
pub struct Snowball { pub id: i32, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32, pub owner: Option<i32>, pub left_owner: bool, pub removed: bool, pub rng: JRandom }

/// SpellcasterUseSpellGoal.canUse and the spells' own (`kind`: 1 vex, 2 fangs, 3 wololo, 4 mirror, 5 blindness).
pub fn spell_can_use(srv: &mut Server, m: &mut Mob, kind: u8, next: i32, last_target: &mut Option<i32>) -> bool {
    let casting = m.ill.as_ref().map_or(false, |i| i.spell_ticks > 0);
    if kind == 3 {
        if m.target.is_some() || casting || m.tick_count < next || !srv.rule("mobGriefing") { return false; }
        let b = m.bb();
        let c = super::super::goals::Cond::non_combat(16.0);
        let list: Vec<i32> = srv.entities_in([b[0] - 16.0, b[1] - 4.0, b[2] - 16.0, b[3] + 16.0, b[4] + 4.0, b[5] + 16.0], Some(m.id)).into_iter()
            .filter(|l| l.kind == Some(Kind::Sheep) && srv.ents.get(l.id).map_or(false, |s| s.own.color == 11)).filter(|l| srv.cond_test(m, &c, l)).map(|l| l.id).collect();
        if list.is_empty() { return false; }
        let k = m.rng.next_int_b(list.len() as i32) as usize;
        if let Some(i) = m.ill.as_mut() { i.wololo = Some(list[k]); }
        return true;
    }
    let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return false };
    if !t.alive || casting || m.tick_count < next { return false; }
    match kind {
        1 => {
            let b = m.bb();
            let n = srv.entities_in([b[0] - 16.0, b[1] - 16.0, b[2] - 16.0, b[3] + 16.0, b[4] + 16.0, b[5] + 16.0], Some(m.id)).iter().filter(|l| l.kind == Some(Kind::Vex) && l.alive && dist2(l.pos, m.pos) <= 256.0).count() as i32;
            m.rng.next_int_b(8) + 1 > n
        }
        4 => !m.fx.has(Eff::Invisibility),
        5 => { if *last_target == Some(t.id) { return false; } srv.local_difficulty().0 > 2.0 }
        _ => true,
    }
}
/// The spells' cast warmup, casting time, casting interval.
fn timing(kind: u8) -> (i32, i32, i32) { match kind { 1 => (20, 100, 340), 2 => (20, 40, 100), 3 => (40, 60, 140), 4 => (20, 20, 340), _ => (20, 20, 180) } }
/// SpellcasterUseSpellGoal.start (IllusionerBlindnessSpellGoal keeps the target's id).
pub fn spell_start(_srv: &mut Server, m: &mut Mob, kind: u8, warmup: &mut i32, next: &mut i32, last_target: &mut Option<i32>) {
    let (w, c, i) = timing(kind);
    *warmup = super::super::goals::reduced(w);
    if let Some(x) = m.ill.as_mut() { x.spell_ticks = c; }
    *next = m.tick_count + i;
    super::goals::set_spell(m, kind);
    if kind == 5 { *last_target = m.target; }
}
/// performSpellCasting.
pub fn perform(srv: &mut Server, m: &mut Mob, kind: u8) {
    match kind {
        1 => {
            let c = m.cell();
            for _ in 0..3 {
                let p = [c[0] - 2 + m.rng.next_int_b(5), c[1] + 1, c[2] - 2 + m.rng.next_int_b(5)];
                let mut v = srv.new_mob(Kind::Vex, [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], 0.0);
                let mut g = None;
                srv.finalize_spawn(&mut v, "mob_summoned", &mut g);
                let life = 20 * (30 + m.rng.next_int_b(90));
                if let Some(i) = v.ill.as_mut() { i.owner = Some(m.id); i.bound = Some(p); i.life = Some(life); }
                srv.add_mob(v);
            }
        }
        2 => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return };
            let d = t.pos[1].min(m.pos[1]);
            let e = t.pos[1].max(m.pos[1]) + 1.0;
            let f = super::super::atan2(t.pos[2] - m.pos[2], t.pos[0] - m.pos[0]) as f32;
            if dist2(m.pos, t.pos) < 9.0 {
                for i in 0..5 { let g = f + i as f32 * std::f32::consts::PI * 0.4; srv.fang_at(m, m.pos[0] + mth_cos(g) as f64 * 1.5, m.pos[2] + mth_sin(g) as f64 * 1.5, d, e, g, 0); }
                for i in 0..8 { let g = f + i as f32 * std::f32::consts::PI * 2.0 / 8.0 + (std::f64::consts::PI * 2.0 / 5.0) as f32; srv.fang_at(m, m.pos[0] + mth_cos(g) as f64 * 2.5, m.pos[2] + mth_sin(g) as f64 * 2.5, d, e, g, 3); }
            } else {
                for i in 0..16 { let h = 1.25 * (i + 1) as f64; srv.fang_at(m, m.pos[0] + mth_cos(f) as f64 * h, m.pos[2] + mth_sin(f) as f64 * h, d, e, f, i); }
            }
        }
        3 => if let Some(s) = m.ill.as_ref().and_then(|i| i.wololo) { if let Some(o) = srv.ents.get_mut(s) { if o.alive() && o.own.color != 14 { o.own.color = 14; o.dirty.own = true; } } },
        4 => { srv.mob_add_effect(m, Inst::new(Eff::Invisibility, 1200, 0)); }
        5 => if let Some(t) = m.target { srv.liv_effect(t, Inst::new(Eff::Blindness, 400, 0)); },
        _ => {}
    }
}
/// AbstractArrow / Projectile.shoot's direction for the crossbow: the float-normalised (d, y, e) (CrossbowItem.getProjectileShotVector
/// with angle 0 leaves the normalised vector).
fn shot_vector(v: [f64; 3]) -> [f64; 3] {
    let (x, y, z) = (v[0] as f32, v[1] as f32, v[2] as f32);
    let zz = z * z;
    let s = ((x as f64).mul_add(x as f64, (y as f64).mul_add(y as f64, zz as f64)) as f32) as f64;
    let inv = 1.0f32 / (s.sqrt() as f32);
    [(x * inv) as f64, (y * inv) as f64, (z * inv) as f64]
}

impl Server {
    /// EvokerAttackSpellGoal.createSpellEntity: down from the top until a face-sturdy floor, on its collision top; a fang there.
    fn fang_at(&mut self, m: &Mob, d: f64, e: f64, f: f64, g: f64, h: f32, i: i32) {
        let mut p = [d.floor() as i32, g.floor() as i32, e.floor() as i32];
        let mut j = 0.0; let mut found = false;
        loop {
            let below = [p[0], p[1] - 1, p[2]];
            if self.bf(below).sturdy_up {
                if !self.bf(p).air { j = self.bf(p).top; }
                found = true; break;
            }
            p = below;
            if p[1] < f.floor() as i32 - 1 { break; }
        }
        if !found { return; }
        let id = self.alloc_eid();
        self.ents.ill.fangs.push(Fangs { id, pos: [d, p[1] as f64 + j, e], yaw: h * (180.0 / std::f32::consts::PI), warmup: i, life: 22, sent: false, owner: Some(m.id), removed: false });
        self.ents.order.push(Ent::Thrown(id));
    }
    /// The family's entities in the entity phase (Ent::Thrown ids the thrown store does not hold).
    pub fn ill_entity_tick(&mut self, id: i32) {
        if let Some(i) = self.ents.ill.fangs.iter().position(|f| f.id == id) { self.fang_tick(i); }
        else if let Some(i) = self.ents.ill.snowballs.iter().position(|f| f.id == id) { self.snowball_tick(i); }
    }
    /// EvokerFangs.tick on the server.
    fn fang_tick(&mut self, i: usize) {
        let mut f = self.ents.ill.fangs[i].clone();
        if f.removed { return; }
        f.warmup -= 1;
        if f.warmup < 0 {
            if f.warmup == -8 {
                let b = bb_of(f.pos, 0.5, 0.8);
                for l in self.entities_in([b[0] - 0.2, b[1], b[2] - 0.2, b[3] + 0.2, b[4], b[5] + 0.2], None) { self.fang_bite(&f, &l); }
            }
            if !f.sent { self.ents.ill.statuses.push((f.id, 4)); f.sent = true; }
            f.life -= 1;
            if f.life < 0 { f.removed = true; }
        }
        if let Some(x) = self.ents.ill.fangs.get_mut(i) { *x = f; }
    }
    /// EvokerFangs.dealDamageTo: 6 magic, or indirect magic from the owner unless it is allied to the target (illagers, its vexes).
    fn fang_bite(&mut self, f: &Fangs, l: &Liv) {
        if !l.alive || Some(l.id) == f.owner { return; }
        let owner = f.owner.and_then(|o| self.liv(o)).filter(|o| o.alive);
        let src = match owner {
            None => Src::env("magic"),
            Some(o) => {
                let allied = |k: Option<Kind>| k.map_or(false, |k| k.illager());
                if l.kind.map_or(false, |k| k.illager()) && allied(o.kind) { return; }
                if l.kind == Some(Kind::Vex) && self.ents.get(l.id).and_then(|v| v.ill.as_ref()).and_then(|i| i.owner).map_or(false, |vo| vo == o.id || self.ents.get(vo).map_or(false, |x| x.kind.illager())) { return; }
                Src { ty: "indirect_magic", attacker: Some(o.id), direct: Some(f.id), pos: Some(f.pos), direct_vel: None }
            }
        };
        match l.player { Some(pi) => { self.player_hurt(pi, 6.0, src); } None => { self.hurt_mob_id(l.id, 6.0, src); } }
    }
    /// CrossbowAttackMob.performCrossbowAttack(1.6): the charged arrow (base damage 2) from the eyes - 0.1 towards a third of the target's
    /// height + 0.2 x the distance, the crossbow 1 durability, the charge emptied, noActionTime 0.
    pub fn crossbow_attack(&mut self, m: &mut Mob, t: &Liv) {
        let charged = m.equip[0].as_ref().map_or(false, |i| i.id == "crossbow" && i.c.extra.iter().any(|e| e.0 == "charged_projectiles"));
        if charged {
            let id = self.alloc_eid();
            let mut rng = self.ents.rng();
            let pos = [m.pos[0], m.eye_y() - 0.1f32 as f64, m.pos[2]];
            let (d, e) = (t.pos[0] - m.pos[0], t.pos[2] - m.pos[2]);
            let f2 = (d * d + e * e).sqrt();
            let g2 = t.pos[1] + t.h as f64 * 0.3333333333333333 - pos[1] + f2 * 0.2f32 as f64;
            let n = shot_vector([d, g2, e]);
            let (v, yaw, pitch) = super::super::thrown::shoot(&mut rng, n, 1.6, (14 - self.difficulty as i32 * 4) as f32);
            let a = Arrow { id, pos, vel: v, yaw, pitch, yaw_o: yaw, pitch_o: pitch, owner: Some(m.id), left_owner: false, damage: 2.0, in_ground: false, last_state: None, life: 0, shake: 0, removed: false, rng, in_water: false, first: true, fire: 0, hit_ground_sent: false, fx: vec![], trident: false, dealt: false };
            self.ents.arrows.push(a);
            self.ents.order.push(Ent::Arrow(id));
            self.ents.ev.push(super::super::track::Ev::SpawnArrow(id));
            if let Some(it) = m.equip[0].as_mut() {
                it.c.damage += 1;
                it.c.extra.retain(|e| e.0 != "charged_projectiles");
                if it.c.damage >= self.d.max_damage("crossbow") { m.equip[0] = None; }
            }
            m.dirty.equip = true;
        }
        m.no_action = 0;
    }
    /// VexMoveControl.tick: towards the wanted position at speed x 0.05 / distance, the body turned to the motion or the target; waiting
    /// (the motion halved) once within the box's size.
    pub fn vex_move_control(&mut self, m: &mut Mob) {
        if m.mv.op != 1 { return; }
        let v = [m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]];
        let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let b = m.bb();
        let size = ((b[3] - b[0]) + (b[4] - b[1]) + (b[5] - b[2])) / 3.0;
        if d < size { m.mv.op = 0; m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.5, m.vel[2] * 0.5]; return; }
        let k = m.mv.speed * 0.05 / d;
        m.vel = [m.vel[0] + v[0] * k, m.vel[1] + v[1] * k, m.vel[2] + v[2] * k];
        let yaw = match m.target.and_then(|t| self.liv(t)) {
            None => -(super::super::atan2(m.vel[0], m.vel[2]) as f32) * (180.0 / std::f32::consts::PI),
            Some(t) => -(super::super::atan2(t.pos[0] - m.pos[0], t.pos[2] - m.pos[2]) as f32) * (180.0 / std::f32::consts::PI),
        };
        m.yaw = yaw; m.body = yaw;
    }
    /// LivingEntity.travel of a vex: never on the ground, flying speed 0.02, Entity.move with noPhysics (no collision), no gravity, the
    /// 0.91 / 0.98 drag.
    pub fn vex_travel(&mut self, m: &mut Mob, input: [f64; 3]) {
        let l = input[0] * input[0] + input[1] * input[1] + input[2] * input[2];
        if l >= 1.0E-7 {
            let n = if l > 1.0 { let s = l.sqrt(); [input[0] / s, input[1] / s, input[2] / s] } else { input };
            let k = 0.02f64;
            let (s, c) = (mth_sin(m.yaw * super::super::DEG) as f64, mth_cos(m.yaw * super::super::DEG) as f64);
            m.vel = [m.vel[0] + (n[0] * k) * c - (n[2] * k) * s, m.vel[1] + n[1] * k, m.vel[2] + (n[2] * k) * c + (n[0] * k) * s];
        }
        m.ground = false;
        m.pos = [m.pos[0] + m.vel[0], m.pos[1] + m.vel[1], m.pos[2] + m.vel[2]];
        // LivingEntity.travel's gravity: none once Vex.tick has set NoGravity (from the end of its first tick; unit DT10)
        let g = if m.ill.as_ref().map_or(false, |i| i.no_grav) { 0.0 } else { m.a.gravity.value() };
        m.vel = [m.vel[0] * 0.91f32 as f64, (m.vel[1] - g) * 0.98f32 as f64, m.vel[2] * 0.91f32 as f64];
    }
    /// Ravager.aiStep after super.aiStep.
    pub fn ravager_ai_step(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        if super::immobile(m) { m.a.speed.base = 0.0; } else { let d = if m.target.is_some() { 0.35 } else { 0.3 }; let e = m.a.speed.base; m.a.speed.base = e + 0.1 * (d - e); }
        if m.hcoll && self.rule("mobGriefing") {
            let mut bl = false;
            let b = m.bb();
            let (x0, y0, z0, x1, y1, z1) = ((b[0] - 0.2).floor() as i32, (b[1] - 0.2).floor() as i32, (b[2] - 0.2).floor() as i32, (b[3] + 0.2).floor() as i32, (b[4] + 0.2).floor() as i32, (b[5] + 0.2).floor() as i32);
            for z in z0..=z1 { for y in y0..=y1 { for x in x0..=x1 {
                if self.s.name(x, y, z).ends_with("_leaves") { bl = crate::redstone::level_destroy(&mut self.s, [x, y, z], true) || bl; }
            } } }
            if !bl && m.ground { let f = m.a.jump.value() as f32; if f > 1.0E-5 { m.vel[1] = f as f64; m.impulse = true; } }
        }
        let roar = match m.ill.as_mut() { Some(i) if i.roar > 0 => { i.roar -= 1; i.roar == 10 } _ => false };
        if roar { self.ravager_roar(m); }
        let Some(i) = m.ill.as_mut() else { return };
        if i.attack_tick > 0 { i.attack_tick -= 1; }
        if i.stun > 0 {
            i.stun -= 1;
            let end = i.stun == 0;
            // stunEffect: 1 in 6 a particle at two random offsets
            if m.rng.next_int_b(6) == 0 { let _ = m.rng.next_double(); let _ = m.rng.next_double(); }
            if end { if let Some(i) = m.ill.as_mut() { i.roar = 20; } }
        }
    }
    /// Ravager.roar: 6 mob damage to every living non-ravager within 4 (illagers spared), strongKnockback to all of them; the 40 poofs'
    /// gaussians.
    fn ravager_roar(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        let b = m.bb();
        for l in self.entities_in([b[0] - 4.0, b[1] - 4.0, b[2] - 4.0, b[3] + 4.0, b[4] + 4.0, b[5] + 4.0], Some(m.id)) {
            if !l.alive || l.kind == Some(Kind::Ravager) { continue; }
            let src = Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
            if !l.kind.map_or(false, |k| k.illager()) { match l.player { Some(pi) => { self.player_hurt(pi, 6.0, src); } None => { self.hurt_mob_id(l.id, 6.0, src); } } }
            let (d, e) = (l.pos[0] - m.pos[0], l.pos[2] - m.pos[2]);
            let f = (d * d + e * e).max(0.001);
            // Entity.push (a player's own motion is the client's: // UNIT players' push)
            if let Some(o) = self.ents.get_mut(l.id) { o.vel = [o.vel[0] + d / f * 4.0, o.vel[1] + 0.2, o.vel[2] + e / f * 4.0]; o.impulse = true; }
        }
        for _ in 0..40 { m.rng.next_gaussian(); m.rng.next_gaussian(); m.rng.next_gaussian(); }
    }
    /// SnowGolem.performRangedAttack: a snowball from the eyes - 0.1 at the target's eyes - 1.1 with 0.2 x the distance up, at 1.6 with
    /// inaccuracy 12; the throw sound's pitch.
    pub fn snow_golem_throw(&mut self, m: &mut Mob, t: &Liv) {
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let pos = [m.pos[0], m.eye_y() - 0.1f32 as f64, m.pos[2]];
        let d = t.eye_y() - 1.1f32 as f64;
        let (e, h) = (t.pos[0] - m.pos[0], t.pos[2] - m.pos[2]);
        let g = d - pos[1];
        let i = (e * e + h * h).sqrt() * 0.2f32 as f64;
        let (v, yaw, pitch) = super::super::thrown::shoot(&mut rng, [e, g + i, h], 1.6, 12.0);
        let _ = m.rng.next_float();
        self.ents.ill.snowballs.push(Snowball { id, pos, vel: v, yaw, pitch, owner: Some(m.id), left_owner: false, removed: false, rng });
        self.ents.order.push(Ent::Thrown(id));
    }
    /// ThrowableProjectile.tick of a snowball: the move's block clip and entity hit (boxes + 0.3), onHit (0 thrown damage, 3 to blazes;
    /// event 3), drag 0.99 (0.8 in water), gravity 0.03.
    fn snowball_tick(&mut self, i: usize) {
        let mut s = self.ents.ill.snowballs[i].clone();
        if s.removed { return; }
        // a firework rocket (serve/dt10.rs, unit DT10)
        if self.keys.rockets.contains_key(&s.id) { self.dt10_rocket_tick(&mut s); if let Some(x) = self.ents.ill.snowballs.get_mut(i) { *x = s; } return; }
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs)
        self.projectile_shot(s.id, s.pos, s.owner);
        if !s.left_owner {
            s.left_owner = match s.owner { None => true, Some(o) => {
                let q = bb_of(s.pos, 0.25, 0.25); let v = s.vel;
                let b = [q[0] + v[0].min(0.0) - 1.0, q[1] + v[1].min(0.0) - 1.0, q[2] + v[2].min(0.0) - 1.0, q[3] + v[0].max(0.0) + 1.0, q[4] + v[1].max(0.0) + 1.0, q[5] + v[2].max(0.0) + 1.0];
                !self.entities_in(b, None).iter().any(|l| l.id == o)
            } };
        }
        let from = s.pos; let v = s.vel;
        let mut to = [from[0] + v[0], from[1] + v[1], from[2] + v[2]];
        let block = clip(&self.s, from, to);
        if let Some((hp, _)) = block { to = hp; }
        let q = bb_of(s.pos, 0.25, 0.25);
        let sweep = [q[0] + v[0].min(0.0) - 1.0, q[1] + v[1].min(0.0) - 1.0, q[2] + v[2].min(0.0) - 1.0, q[3] + v[0].max(0.0) + 1.0, q[4] + v[1].max(0.0) + 1.0, q[5] + v[2].max(0.0) + 1.0];
        let mut hit: Option<(f64, Liv)> = None;
        for l in self.entities_in(sweep, None) {
            if !l.alive || l.spectator || (Some(l.id) == s.owner && !s.left_owner) { continue; }
            let bb = l.bb(); let bb = [bb[0] - 0.3, bb[1] - 0.3, bb[2] - 0.3, bb[3] + 0.3, bb[4] + 0.3, bb[5] + 0.3];
            if let Some(t) = segment_enters(&bb, from, to) { let e = t * t; if hit.as_ref().map_or(true, |h| e < h.0) { hit = Some((e, l)); } }
        }
        // a thrown egg or experience bottle (serve/dt10.rs, unit DT10)
        if (hit.is_some() || block.is_some()) && self.dt10_thrown_hit(&mut s, hit.as_ref().map(|h| &h.1)) { s.removed = true; }
        else if let Some((_, l)) = hit {
            let f = if l.kind == Some(Kind::Blaze) { 3.0 } else { 0.0 };
            let src = Src { ty: "thrown", attacker: s.owner.or(Some(s.id)), direct: Some(s.id), pos: Some(s.pos), direct_vel: Some(s.vel) };
            match l.player { Some(pi) => { self.player_hurt(pi, f, src); } None => { self.hurt_mob_id(l.id, f, src); } }
            self.ents.ill.statuses.push((s.id, 3)); s.removed = true;
        } else if block.is_some() { self.ents.ill.statuses.push((s.id, 3)); s.removed = true; }
        if !s.removed {
            // Projectile.updateRotation (serve/dt8.rs, unit DT8)
            (s.yaw, s.pitch) = super::super::super::dt8::update_rotation(s.yaw, s.pitch, s.vel);
            let w = crate::fluid::entity_push(&mut self.s, bb_of(s.pos, 0.25, 0.25), &mut [0.0; 3], false, 0.0).0;
            let k = if w { 0.8 } else { 0.99f32 as f64 };
            s.pos = [s.pos[0] + s.vel[0], s.pos[1] + s.vel[1], s.pos[2] + s.vel[2]];
            s.vel = [s.vel[0] * k, s.vel[1] * k - self.dt10_thrown_gravity(s.id), s.vel[2] * k];
        }
        if let Some(x) = self.ents.ill.snowballs.get_mut(i) { *x = s; }
    }
    /// Entity removal of the family's entities: out of the store, entity_destroy. Whether any went.
    pub fn ill_sweep(&mut self) -> bool {
        let st = &mut self.ents.ill;
        let gone: Vec<i32> = st.fangs.iter().filter(|f| f.removed).map(|f| f.id).chain(st.snowballs.iter().filter(|s| s.removed).map(|s| s.id)).collect();
        if gone.is_empty() { return false; }
        st.fangs.retain(|f| !f.removed); st.snowballs.retain(|s| !s.removed);
        for id in gone { self.ents.ev.push(super::super::track::Ev::Gone(id)); }
        true
    }
    /// Tracking of the fangs (range 6, interval 2) and snowballs (range 4, interval 10), their entity events, the block-breaking progress
    /// of the vindicators (ClientboundBlockDestructionPacket) and the banners taken (ClientboundTakeItemEntityPacket).
    pub fn track_ill(&mut self) {
        for (item, by, n) in std::mem::take(&mut self.ents.ill.takes) {
            for v in 0..self.players.len() { self.send(v, "collect", J::o(vec![("collectedEntityId", J::n(item as f64)), ("collectorEntityId", J::n(by)), ("pickupItemCount", J::n(n as f64))])); }
        }
        for (id, p, s) in std::mem::take(&mut self.ents.ill.break_progress) {
            for v in 0..self.players.len() {
                let q = self.players[v].pos;
                if (p[0] as f64 - q[0]).powi(2) + (p[1] as f64 - q[1]).powi(2) + (p[2] as f64 - q[2]).powi(2) < 1024.0 {
                    self.send(v, "block_break_animation", J::o(vec![("entityId", J::n(id)), ("location", J::o(vec![("x", J::n(p[0])), ("y", J::n(p[1])), ("z", J::n(p[2]))])), ("destroyStage", J::n(s))]));
                }
            }
        }
        let fangs: Vec<(i32, [f64; 3], f32, Option<i32>)> = self.ents.ill.fangs.iter().filter(|f| !f.removed).map(|f| (f.id, f.pos, f.yaw, f.owner)).collect();
        let balls: Vec<(i32, [f64; 3], [f64; 3], f32, f32, Option<i32>)> = self.ents.ill.snowballs.iter().filter(|s| !s.removed).map(|s| (s.id, s.pos, s.vel, s.yaw, s.pitch, s.owner)).collect();
        for v in 0..self.players.len() {
            for &(id, pos, yaw, _) in &fangs {
                let (w, has) = (self.watches(v, pos, 6), self.players[v].tracking.contains(&id));
                if w && !has { self.spawn_object_to(v, id, "evoker_fangs", pos, [0.0; 3], 0.0, yaw, 0); } else if !w && has { self.destroy_for(v, id); }
            }
            for &(id, pos, vel, yaw, pitch, owner) in &balls {
                let (w, has) = (self.watches(v, pos, 4), self.players[v].tracking.contains(&id));
                // ThrowableItemProjectile.DATA_ITEM_STACK (setItem(itemStack) of SnowballItem / EggItem / ExperienceBottleItem: one of the stack);
                // an egg or an experience bottle is the entity type of its own (dt10.rs keeps them in this store)
                if w && !has {
                    let ty = self.keys.thrown_as.get(&id).copied().unwrap_or("snowball");
                    let meta = if self.keys.rockets.contains_key(&id) { None } else { Some(("entity_metadata", J::o(vec![("entityId", J::n(id)), ("item", super::super::super::items::Item::new(ty, 1).json())]))) };   // UNIT h-proj: a firework rocket stays a snowball here, as before
                    self.spawn_object_with(v, id, ty, pos, vel, yaw, pitch, owner.map_or(0, |o| o as i64), meta);
                } else if !w && has { self.destroy_for(v, id); }
            }
        }
        for (id, s) in std::mem::take(&mut self.ents.ill.statuses) { self.to_watchers(id, "entity_status", J::o(vec![("entityId", J::n(id)), ("entityStatus", J::n(s as f64))])); }
        for (id, pos, vel, ..) in balls { self.send_object_changes(id, pos, vel, 10, false); }
    }
}
