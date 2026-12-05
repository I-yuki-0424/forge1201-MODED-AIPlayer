//! Shulker and ShulkerBullet of vanilla 1.21.1 (unit U8, docs/proposed/fabric-engine/unit-U8.md):
//!   Shulker: registerGoals (LookAtPlayerGoal 8, ShulkerAttackGoal (open 100, a bullet every 20 + nextInt(10) x 10 ticks within 20, the
//!     target dropped beyond), ShulkerPeekGoal (1 in reducedTickDelay(40), open 30 for adjustedTickDelay(20 x (1 + nextInt(3)))),
//!     RandomLookAroundGoal; HurtByTargetGoal with alertOthers, ShulkerNearestAttackGoal (players, the search box only 4 deep along the
//!     attach axis), the DATA_ATTACH_FACE_ID / DATA_PEEK_ID / DATA_COLOR_ID data, setRawPeekAmount's covered armour (+20 when closed),
//!     tick's findNewAttachment (findAttachableSurface in Direction order, else teleportSomewhere), updatePeekAmount (0.05 a tick),
//!     teleportSomewhere (5 tries within 8 on the shulker's random, an empty cell without collision and a face to stand on), the zero
//!     motion (getDeltaMovement / setDeltaMovement), hurt (closed: arrows bounce; under half health 1 in 4 it teleports, else a shulker
//!     bullet's hit teleports it and duplicates it unless nextFloat < (shulkers within 8 - 1) / 5), finalizeSpawn's rotation, the save data,
//!     the box as a block for the other mobs' movement (canBeCollidedWith).
//!   ShulkerBullet: the constructor (the owner's box centre, UP, selectNextMoveDirection on the attach axis), selectNextMoveDirection (the
//!     free sides towards the target's middle, else Direction.getRandom up to 5 times, flightSteps 10 + nextInt(5) x 10, the 0.15 speed),
//!     tick (gravity 0.04 without a target, else the steering x 1.025 and the 0.2 approach; the hit on the move vector; setPos; the turn
//!     when the next cell can be stood on or the target's line is reached), onHitEntity (4 mob_projectile damage and Levitation 200),
//!     destroyed on any hit, discarded on peaceful; the packets (tracking range 8, update interval 2).
//! Not here: the peek's push of the entities in the opening box (onPeekAmountChange), the box's growth with the peek (makeBoundingBox) and the
//! players' collision with it, ShulkerLookControl's yaw clamp, ShulkerDefenseAttackGoal (needs a team), a player's hit on a bullet.
use super::goals::{self, reduced, Cond, Tgt, G};
use super::{dist2, meets, Kind, Mob, Server, Src};
use crate::jrand::JRandom;
use crate::json::J;
use crate::serve::effect::{Eff, Inst};

/// Direction in 3D data value order (DOWN, UP, NORTH, SOUTH, WEST, EAST): the step of each.
pub const DIRS: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
pub fn opposite(d: u8) -> u8 { d ^ 1 }
pub fn axis(d: u8) -> u8 { match d { 0 | 1 => 1, 2 | 3 => 2, _ => 0 } }

/// The shulker's own state.
#[derive(Clone, Debug)]
pub struct Shul { pub face: u8, pub peek: i32, pub cur: f32, pub old: f32, pub color: u8, pub in_hurt: bool }
impl Default for Shul { fn default() -> Self { Shul { face: 0, peek: 0, cur: 0.0, old: 0.0, color: 16, in_hurt: false } } }
/// A ShulkerBullet in flight.
#[derive(Clone, Debug)]
pub struct Bullet {
    pub id: i32, pub owner: Option<i32>, pub target: Option<i32>, pub pos: [f64; 3], pub vel: [f64; 3], pub dir: Option<u8>, pub steps: i32, pub td: [f64; 3],
    pub left_owner: bool, pub removed: bool, pub rng: JRandom,
}
/// The level's bullets.
#[derive(Clone, Debug, Default)]
pub struct Store { pub bullets: Vec<Bullet> }

/// The family's goals (goals.rs `G::End`).
#[derive(Clone, Debug)]
pub enum GE { Attack { time: i32 }, Peek { time: i32 }, Nearest { t: Tgt, target: Option<i32> } }
impl GE {
    pub fn flags(&self) -> u8 { match self { GE::Attack { .. } => goals::MOVE | goals::LOOK, GE::Peek { .. } => 0, GE::Nearest { .. } => goals::TARGET } }
    pub fn every_tick(&self) -> bool { matches!(self, GE::Attack { .. }) }
}
pub fn mine(k: Kind) -> bool { k == Kind::Shulker }
pub fn sv(m: &Mob) -> Shul { m.end.as_deref().cloned().unwrap_or_default() }
fn st(m: &mut Mob) -> &mut Shul { m.end.get_or_insert_with(Box::default) }
fn closed(m: &Mob) -> bool { sv(m).peek == 0 }
/// The unit box grown by `g` towards direction `d` (getProgressAabb(1, d, g)) at the cell.
pub fn progress_box(c: [i32; 3], d: u8, g: f64) -> [f64; 6] {
    let s = DIRS[d as usize];
    let mut b = [c[0] as f64, c[1] as f64, c[2] as f64, c[0] as f64 + 1.0, c[1] as f64 + 1.0, c[2] as f64 + 1.0];
    for k in 0..3 { let v = s[k] as f64 * g; if v < 0.0 { b[k] += v; } else { b[k + 3] += v; } }
    b
}

/// Shulker.registerGoals.
pub fn register(_srv: &mut Server, m: &mut Mob) {
    m.end = Some(Box::default());
    let fol = m.a.follow.value();
    let tg = Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() };
    m.goals.add(1, G::LookAt { dist: 8.0, prob: 0.02, at: None, time: 0 });
    m.goals.add(4, G::End(GE::Attack { time: 0 }));
    m.goals.add(7, G::End(GE::Peek { time: 0 }));
    m.goals.add(8, G::RandomLook { rx: 0.0, rz: 0.0, time: 0 });
    m.targets.add(1, G::HurtBy { t: tg.clone(), ts: 0, alert: true });
    m.targets.add(2, G::End(GE::Nearest { t: tg, target: None }));
    let _ = fol;
}
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GE) -> bool {
    match g {
        GE::Attack { .. } => m.target.and_then(|t| srv.liv(t)).map_or(false, |l| l.alive) && srv.difficulty != 0,
        GE::Peek { .. } => m.target.is_none() && m.rng.next_int_b(reduced(40)) == 0 && srv.shulker_can_stay(m, m.cell(), sv(m).face),
        GE::Nearest { target, .. } => {
            if srv.difficulty == 0 { return false; }
            // NearestAttackableTargetGoal<Player>(randomInterval 10): 1 in reducedTickDelay(10), then the nearest player in the search box
            if m.rng.next_int_b(reduced(10)) != 0 { return false; }
            let d = m.a.follow.value();
            let b = m.bb();
            let ax = axis(sv(m).face);
            let r = |k: u8| if k == ax { 4.0 } else { d };
            let q = [b[0] - r(0), b[1] - r(1), b[2] - r(2), b[3] + r(0), b[4] + r(1), b[5] + r(2)];
            let c = Cond::combat(d);
            let mut best: Option<(f64, i32)> = None;
            for pi in 0..srv.players.len() {
                let l = srv.player_liv(pi);
                if !meets(&l.bb(), &q) || !srv.cond_test(m, &c, &l) { continue; }
                let e = dist2(l.pos, m.pos);
                if best.map_or(true, |b| e < b.0) { best = Some((e, l.id)); }
            }
            *target = best.map(|b| b.1);
            target.is_some()
        }
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GE) -> bool {
    match g {
        GE::Peek { time } => m.target.is_none() && *time > 0,
        GE::Nearest { t, .. } => goals::target_continue(srv, m, t),
        _ => can_use(srv, m, g),
    }
}
pub fn start(_srv: &mut Server, m: &mut Mob, g: &mut GE) {
    match g {
        GE::Attack { time } => { *time = 20; set_peek(m, 100); }
        GE::Peek { time } => { *time = reduced(20 * (1 + m.rng.next_int_b(3))); set_peek(m, 30); }
        GE::Nearest { t, target } => { m.target = *target; t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
    }
}
pub fn stop(_srv: &mut Server, m: &mut Mob, g: &mut GE) {
    match g {
        GE::Attack { .. } => set_peek(m, 0),
        GE::Peek { .. } => if m.target.is_none() { set_peek(m, 0); },
        GE::Nearest { t, .. } => { m.target = None; t.target_mob = None; }
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GE) {
    match g {
        GE::Attack { time } => {
            if srv.difficulty == 0 { return; }
            *time -= 1;
            let Some(l) = m.target.and_then(|t| srv.liv(t)) else { return };
            goals::set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 180.0, 180.0);
            if dist2(m.pos, l.pos) < 400.0 {
                if *time <= 0 { *time = 20 + m.rng.next_int_b(10) * 20 / 2; srv.shoot_bullet(m, l.id); }
            } else { m.target = None; }
        }
        GE::Peek { time } => *time -= 1,
        GE::Nearest { .. } => {}
    }
}
/// Shulker.setRawPeekAmount: the covered armour modifier (+20) only while closed.
pub fn set_peek(m: &mut Mob, i: i32) {
    m.a.armor.remove("covered");
    if i == 0 { m.a.armor.set("covered", super::attr::Op::Add, 20.0); }
    if sv(m).peek != i { st(m).peek = i; m.dirty.own = true; }
}

impl Server {
    /// Shulker.canStayAt: the cell is air (or the moving piston in its own cell), the block on that side has a sturdy face towards it, and
    /// the fully opened box there meets no block.
    pub fn shulker_can_stay(&self, m: &Mob, p: [i32; 3], d: u8) -> bool {
        if !self.bf(p).air { return false; }
        let s = DIRS[d as usize];
        let q = [p[0] + s[0], p[1] + s[1], p[2] + s[2]];
        let Some(id) = self.s.blk(q[0], q[1], q[2]) else { return false };
        if !self.d.sturdy(id, opposite(d) as usize) { return false; }
        let b = progress_box(p, opposite(d), 1.0);
        let b = [b[0] + 1e-6, b[1] + 1e-6, b[2] + 1e-6, b[3] - 1e-6, b[4] - 1e-6, b[5] - 1e-6];
        let _ = m;
        !super::collides(&self.s, &b)
    }
    fn shulker_find_surface(&self, m: &Mob, p: [i32; 3]) -> Option<u8> { (0..6u8).find(|&d| self.shulker_can_stay(m, p, d)) }
    /// Shulker.teleportSomewhere: five tries of a cell within 8 (randomBetweenInclusive on the shulker's random) that is empty, free and has a
    /// face to stand on; the face, the cell's bottom centre, closed, no target.
    pub fn shulker_teleport(&mut self, m: &mut Mob) -> bool {
        if !m.alive() { return false; }
        let c = m.cell();
        for _ in 0..5 {
            let r = &mut m.rng;
            let p = [c[0] + r.next_int_between_inclusive(-8, 8), c[1] + r.next_int_between_inclusive(-8, 8), c[2] + r.next_int_between_inclusive(-8, 8)];
            if p[1] > crate::tile::MINY && self.bf(p).air && !super::collides(&self.s, &[p[0] as f64 + 1e-6, p[1] as f64 + 1e-6, p[2] as f64 + 1e-6, p[0] as f64 + 1.0 - 1e-6, p[1] as f64 + 1.0 - 1e-6, p[2] as f64 + 1.0 - 1e-6]) {
                if let Some(d) = self.shulker_find_surface(m, p) {
                    if sv(m).face != d { st(m).face = d; }
                    m.pos = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5]; m.old = m.pos; m.impulse = true;
                    // GameEvent.TELEPORT at the old cell (mech.rs)
                    self.mech_teleported(m, super::boss::vibration::center(c));
                    st(m).peek = 0; m.dirty.own = true;
                    m.target = None;
                    return true;
                }
            }
        }
        false
    }
    /// Shulker.tick after Mob.tick: a new attachment when it cannot stay (else teleportSomewhere), updatePeekAmount.
    pub fn shulker_tick_post(&mut self, m: &mut Mob) {
        if m.removed { return; }
        let s = sv(m);
        if self.vehicle_id(m.id).is_none() && !self.shulker_can_stay(m, m.cell(), s.face) {
            match self.shulker_find_surface(m, m.cell()) { Some(d) => { st(m).face = d; m.dirty.own = true; } None => { self.shulker_teleport(m); } }
        }
        let s = sv(m);
        let f = s.peek as f32 * 0.01;
        st(m).old = s.cur;
        if s.cur != f { st(m).cur = if s.cur > f { (s.cur - 0.05).clamp(f, 1.0) } else { (s.cur + 0.05).clamp(0.0, f) }; }
        m.vel = [0.0; 3];
    }
    /// Shulker.hurt around LivingEntity.hurt. Some(result) when it decided.
    pub fn shulker_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        if m.kind != Kind::Shulker || sv(m).in_hurt { return None; }
        if closed(m) && src.direct.map_or(false, |d| self.ents.arrows.iter().any(|a| a.id == d)) { return Some(false); }
        st(m).in_hurt = true;
        let r = self.mob_hurt(m, f, src);
        st(m).in_hurt = false;
        if !r { return Some(false); }
        if (m.hp as f64) < m.max_hp() as f64 * 0.5 && m.rng.next_int_b(4) == 0 { self.shulker_teleport(m); }
        else if src.direct.map_or(false, |d| self.ents.end.bullets.iter().any(|b| b.id == d)) {
            let (pos, bb) = (m.pos, m.bb());
            if !closed(m) && self.shulker_teleport(m) {
                let q = [bb[0] - 8.0, bb[1] - 8.0, bb[2] - 8.0, bb[3] + 8.0, bb[4] + 8.0, bb[5] + 8.0];
                let i = self.ents.live().filter(|o| o.kind == Kind::Shulker && o.alive() && meets(&o.bb(), &q)).count() as i32 + 1;
                let ff = (i - 1) as f32 / 5.0;
                if !(self.s.rt.random.next_float() < ff) {
                    let mut n = self.new_mob(Kind::Shulker, pos, 0.0);
                    st(&mut n).color = sv(m).color;
                    self.add_mob(n);
                }
            }
        }
        Some(true)
    }
    /// new ShulkerBullet(level, shulker, target, axis) joined to the level.
    pub fn shoot_bullet(&mut self, m: &Mob, target: i32) {
        let id = self.next_eid; self.next_eid += 1;
        let b = m.bb();
        let pos = [(b[0] + b[3]) / 2.0, (b[1] + b[4]) / 2.0, (b[2] + b[5]) / 2.0];
        let mut bl = Bullet { id, owner: Some(m.id), target: Some(target), pos, vel: [0.0; 3], dir: Some(1), steps: 0, td: [0.0; 3], left_owner: false, removed: false, rng: self.ents.rng() };
        self.bullet_select(&mut bl, Some(axis(sv(m).face)));
        self.ents.end.bullets.push(bl);
    }
    /// ShulkerBullet.selectNextMoveDirection(axis).
    fn bullet_select(&mut self, b: &mut Bullet, ax: Option<u8>) {
        let mut d = 0.5;
        let t = b.target.and_then(|t| self.liv(t));
        let here = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
        let tp = match &t { None => [here[0], here[1] - 1, here[2]], Some(l) => { d = l.h as f64 * 0.5; [l.pos[0].floor() as i32, (l.pos[1] + d).floor() as i32, l.pos[2].floor() as i32] } };
        let (mut e, mut f, mut g) = (tp[0] as f64 + 0.5, tp[1] as f64 + d, tp[2] as f64 + 0.5);
        let mut dir = None;
        if !super::amphib::closer_to_center(tp, b.pos, 2.0) {
            let empty = |s: &Server, q: [i32; 3]| s.bf(q).air;
            let mut list = vec![];
            if ax != Some(0) { if here[0] < tp[0] && empty(self, [here[0] + 1, here[1], here[2]]) { list.push(5u8); } else if here[0] > tp[0] && empty(self, [here[0] - 1, here[1], here[2]]) { list.push(4); } }
            if ax != Some(1) { if here[1] < tp[1] && empty(self, [here[0], here[1] + 1, here[2]]) { list.push(1); } else if here[1] > tp[1] && empty(self, [here[0], here[1] - 1, here[2]]) { list.push(0); } }
            if ax != Some(2) { if here[2] < tp[2] && empty(self, [here[0], here[1], here[2] + 1]) { list.push(3); } else if here[2] > tp[2] && empty(self, [here[0], here[1], here[2] - 1]) { list.push(2); } }
            let mut dd = b.rng.next_int_b(6) as u8;
            if list.is_empty() {
                let mut i = 5;
                while i > 0 { let s = DIRS[dd as usize]; if empty(self, [here[0] + s[0], here[1] + s[1], here[2] + s[2]]) { break; } dd = b.rng.next_int_b(6) as u8; i -= 1; }
            } else { dd = list[b.rng.next_int_b(list.len() as i32) as usize]; }
            let s = DIRS[dd as usize];
            e = b.pos[0] + s[0] as f64; f = b.pos[1] + s[1] as f64; g = b.pos[2] + s[2] as f64;
            dir = Some(dd);
        }
        b.dir = dir;
        let (h, j, k) = (e - b.pos[0], f - b.pos[1], g - b.pos[2]);
        let l = (h * h + j * j + k * k).sqrt();
        b.td = if l == 0.0 { [0.0; 3] } else { [h / l * 0.15, j / l * 0.15, k / l * 0.15] };
        b.steps = 10 + b.rng.next_int_b(5) * 10;
    }
    /// The bullets' ticks (after the entity list), the gone ones leave.
    pub fn tick_bullets(&mut self) {
        let mut list = std::mem::take(&mut self.ents.end.bullets);
        for b in list.iter_mut() { if !b.removed { self.bullet_tick(b); } }
        let gone: Vec<i32> = list.iter().filter(|b| b.removed).map(|b| b.id).collect();
        list.retain(|b| !b.removed);
        list.extend(std::mem::take(&mut self.ents.end.bullets));
        self.ents.end.bullets = list;
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } }
    }
    /// ShulkerBullet.tick.
    fn bullet_tick(&mut self, b: &mut Bullet) {
        if self.difficulty == 0 { b.removed = true; return; }
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs)
        self.projectile_shot(b.id, b.pos, b.owner);
        let t = b.target.and_then(|t| self.liv(t));
        if !b.left_owner {
            let bb = bullet_bb(b.pos);
            let q = [bb[0].min(bb[0] + b.vel[0]) - 1.0, bb[1].min(bb[1] + b.vel[1]) - 1.0, bb[2].min(bb[2] + b.vel[2]) - 1.0, bb[3].max(bb[3] + b.vel[0]) + 1.0, bb[4].max(bb[4] + b.vel[1]) + 1.0, bb[5].max(bb[5] + b.vel[2]) + 1.0];
            b.left_owner = !b.owner.and_then(|o| self.liv(o)).map_or(false, |o| meets(&o.bb(), &q));
        }
        match &t {
            Some(l) if l.alive && !l.spectator => {
                for k in 0..3 { b.td[k] = (b.td[k] * 1.025).clamp(-1.0, 1.0); }
                let v = b.vel;
                b.vel = [v[0] + (b.td[0] - v[0]) * 0.2, v[1] + (b.td[1] - v[1]) * 0.2, v[2] + (b.td[2] - v[2]) * 0.2];
            }
            _ => { b.vel[1] -= 0.04; }
        }
        // ProjectileUtil.getHitResultOnMoveVector
        let from = b.pos;
        let mut to = [from[0] + b.vel[0], from[1] + b.vel[1], from[2] + b.vel[2]];
        let block = super::clip(&self.s, from, to);
        if let Some((p, _)) = block { to = p; }
        let bb = bullet_bb(from);
        let q = [bb[0].min(bb[0] + b.vel[0]) - 1.0, bb[1].min(bb[1] + b.vel[1]) - 1.0, bb[2].min(bb[2] + b.vel[2]) - 1.0, bb[3].max(bb[3] + b.vel[0]) + 1.0, bb[4].max(bb[4] + b.vel[1]) + 1.0, bb[5].max(bb[5] + b.vel[2]) + 1.0];
        let mut hit: Option<(f64, i32)> = None;
        for l in self.entities_in(q, None) {
            if !l.alive || l.spectator || (Some(l.id) == b.owner && !b.left_owner) { continue; }
            let e = l.bb(); let e = [e[0] - 0.3, e[1] - 0.3, e[2] - 0.3, e[3] + 0.3, e[4] + 0.3, e[5] + 0.3];
            if let Some(t) = super::arrow::segment_enters(&e, from, to) { let d = t * t; if hit.map_or(true, |h| d < h.0) { hit = Some((d, l.id)); } }
        }
        if let Some((_, id)) = hit {
            let src = Src { ty: "mob_projectile", attacker: b.owner, direct: Some(b.id), pos: Some(b.pos), direct_vel: Some(b.vel) };
            let ok = match self.players.iter().position(|p| p.eid == id) { Some(pi) => self.player_hurt(pi, 4.0, src), None => self.hurt_mob_id(id, 4.0, src) };
            if ok { self.liv_effect(id, Inst::new(Eff::Levitation, 200, 0)); }
            b.removed = true;
        } else if block.is_some() { b.removed = true; }
        if b.removed { return; }
        b.pos = [b.pos[0] + b.vel[0], b.pos[1] + b.vel[1], b.pos[2] + b.vel[2]];
        let Some(l) = t else { return };
        if b.steps > 0 { b.steps -= 1; if b.steps == 0 { let a = b.dir.map(axis); self.bullet_select(b, a); } }
        if let Some(d) = b.dir {
            let here = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
            let s = DIRS[d as usize];
            let n = [here[0] + s[0], here[1] + s[1], here[2] + s[2]];
            let a = axis(d);
            let tc = [l.pos[0].floor() as i32, l.pos[1].floor() as i32, l.pos[2].floor() as i32];
            if self.bf(n).sturdy_up { self.bullet_select(b, Some(a)); }
            else if a == 0 && here[0] == tc[0] || a == 2 && here[2] == tc[2] || a == 1 && here[1] == tc[1] { self.bullet_select(b, Some(a)); }
        }
    }
    /// The bullets' packets: AddEntity (data: the owner's id) within 8 chunks, the motion every 2 ticks.
    pub fn track_bullets(&mut self) {
        let list: Vec<(i32, [f64; 3], [f64; 3], Option<i32>)> = self.ents.end.bullets.iter().filter(|b| !b.removed).map(|b| (b.id, b.pos, b.vel, b.owner)).collect();
        for v in 0..self.players.len() {
            for &(id, pos, vel, owner) in &list {
                let (w, has) = (self.watches(v, pos, 8), self.players[v].tracking.contains(&id));
                if w && !has { self.spawn_object_to(v, id, "shulker_bullet", pos, vel, 0.0, 0.0, owner.map_or(0, |o| o as i64)); }
                else if !w && has { self.destroy_for(v, id); }
            }
        }
        for (id, pos, vel, _) in list { self.send_object_changes(id, pos, vel, 2, false); }
    }
    /// The closed or opening shulkers' boxes as blocks for another mob's movement (Shulker.canBeCollidedWith while alive).
    pub fn shulker_shapes(&self, m: &Mob, q: &[f64; 6]) -> Vec<[f64; 6]> {
        self.ents.live().filter(|o| o.kind == Kind::Shulker && o.id != m.id && o.alive() && meets(&o.bb(), q)).map(|o| o.bb()).collect()
    }
    /// The shulker's entity data.
    pub fn shulker_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let s = sv(m);
        let mut out = vec![];
        if s.face != 0 || !all { out.push(e(16, "direction", J::n(s.face as f64))); }
        if s.peek != 0 || !all { out.push(e(17, "byte", J::n(s.peek as f64))); }
        if s.color != 16 || !all { out.push(e(18, "byte", J::n(s.color as f64))); }
        out
    }
    /// Shulker.readAdditionalSaveData.
    pub fn shulker_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let face = t.get("AttachFace").map_or(0, |v| v.int()).clamp(0, 5) as u8;
        let peek = t.get("Peek").map_or(0, |v| v.int() as i8 as i32);
        st(m).face = face; st(m).peek = peek;
        if let Some(c) = t.get("Color") { st(m).color = c.int() as u8; }
        m.dirty.own = true;
    }
    pub fn bullet_count(&self) -> usize { self.ents.end.bullets.iter().filter(|b| !b.removed).count() }
}
/// The bullet's box (0.3125 cube).
pub fn bullet_bb(p: [f64; 3]) -> [f64; 6] { let r = 0.15625; [p[0] - r, p[1], p[2] - r, p[0] + r, p[1] + 0.3125, p[2] + r] }
/// Shulker.finalizeSpawn before Mob's: the rotation reset.
pub fn finalize(m: &mut Mob) { m.yaw = 0.0; m.head = 0.0; m.yaw_o = 0.0; }

#[cfg(test)]
mod tests {
    //! Unit U8's shulker checks (FILTER u8fam).
    use super::super::tests::flat;
    use super::*;
    fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s.players[0].spawn_invulnerable = 0; s }
    /// Stone layers at y 66, 69, 72 over x, z in -12..=12: cells at 64, 67, 70 sit on stone, 65, 68, 71 hang under it.
    fn layers(s: &mut Server) { let st = s.d.bid("stone"); for x in -12..=12 { for z in -12..=12 { for y in [66, 69, 72] { s.s.set(x, y, z, st); } } } }

    /// getProgressAabb grows the unit box towards the face; canStayAt needs a sturdy face and room to open; the save data and entity data.
    #[test]
    fn u8fam_shulker_attach_rules() {
        let mut s = world();
        assert_eq!(progress_box([0, 64, 0], 1, 1.0), [0.0, 64.0, 0.0, 1.0, 66.0, 1.0]);
        assert_eq!(progress_box([0, 64, 0], 4, 0.5), [-0.5, 64.0, 0.0, 1.0, 65.0, 1.0]);
        assert_eq!((opposite(0), opposite(5), axis(3), axis(1)), (1, 4, 2, 1));
        let m = s.new_mob(Kind::Shulker, [0.5, 64.0, 0.5], 0.0);
        assert!(s.shulker_can_stay(&m, [0, 64, 0], 0) && !s.shulker_can_stay(&m, [0, 64, 0], 1) && !s.shulker_can_stay(&m, [0, 70, 0], 0));
        assert!(!s.shulker_can_stay(&m, [0, 63, 0], 0));
        assert_eq!(m.goals.list.iter().map(|w| w.prio).collect::<Vec<_>>(), vec![1, 4, 7, 8]);
        let meta = s.shulker_meta(&m, false);
        assert_eq!(meta.len(), 3);
        assert!(s.shulker_meta(&m, true).is_empty());
    }

    /// setRawPeekAmount: +20 armour only while closed; updatePeekAmount moves 0.05 a tick toward peek / 100.
    #[test]
    fn u8fam_shulker_peek_and_armor() {
        let mut s = world();
        let mut m = s.new_mob(Kind::Shulker, [0.5, 64.0, 0.5], 0.0);
        assert_eq!(m.armor_value(), 0.0);
        set_peek(&mut m, 0);
        assert_eq!(m.armor_value(), 20.0);
        set_peek(&mut m, 30);
        assert_eq!(m.armor_value(), 0.0);
        let mut seen = vec![];
        for _ in 0..8 { s.shulker_tick_post(&mut m); seen.push((sv(&m).cur * 100.0).round() as i32); }
        assert_eq!(seen, vec![5, 10, 15, 20, 25, 30, 30, 30]);
        assert_eq!(sv(&m).face, 0);
    }

    /// A shulker hanging in the air finds no face and teleports within 8 onto a cell it can stay at.
    #[test]
    fn u8fam_shulker_teleports() {
        let mut s = world(); layers(&mut s);
        let mut ok = false;
        for i in 0..10 {
            let mut m = s.new_mob(Kind::Shulker, [0.5 + i as f64, 74.0, 0.5], 0.0);
            st(&mut m).face = 0;
            s.shulker_tick_post(&mut m);
            let c = m.cell();
            if c != [i, 74, 0] { assert!(s.shulker_can_stay(&m, c, sv(&m).face) && (c[0] - i).abs() <= 8 && m.target.is_none()); ok = true; break; }
        }
        assert!(ok);
    }

    /// A ShulkerBullet homes on the player and leaves 4 damage and Levitation 200.
    #[test]
    fn u8fam_shulker_bullet_levitates() {
        let mut s = world();
        s.players[0].pos = [0.5, 64.0, 6.5];
        let m = s.new_mob(Kind::Shulker, [0.5, 64.0, 0.5], 0.0);
        let id = s.add_mob(m);
        let m = s.ents.get(id).unwrap().clone();
        let eid = s.players[0].eid;
        s.shoot_bullet(&m, eid);
        assert_eq!(s.bullet_count(), 1);
        let b = &s.ents.end.bullets[0];
        assert!(b.pos == [0.5, 64.5, 0.5] && (10..=50).contains(&b.steps) && b.steps % 10 == 0);
        let hp = s.players[0].hp;
        let mut n = 0;
        while s.bullet_count() > 0 && n < 300 { s.tick_bullets(); n += 1; }
        assert!(n < 300);
        assert_eq!(s.players[0].fx.get(Eff::Levitation).map(|i| i.dur), Some(200));
        assert!(s.players[0].hp < hp);
    }

    /// Shulker.hurt by a bullet while open: it teleports and duplicates (the only shulker around: nextFloat < 0 never holds); closed, an
    /// arrow does not hurt it.
    #[test]
    fn u8fam_shulker_duplicates() {
        let mut s = world(); layers(&mut s);
        let mut dup = false;
        for i in 0..10 {
            let mut m = s.new_mob(Kind::Shulker, [-8.5 + i as f64, 67.0, 0.5], 0.0);
            set_peek(&mut m, 30);
            let bid = 90000 + i;
            s.ents.end.bullets.push(Bullet { id: bid, owner: None, target: None, pos: m.pos, vel: [0.0; 3], dir: None, steps: 0, td: [0.0; 3], left_owner: true, removed: false, rng: JRandom::new(1) });
            let before = s.ents.live().filter(|o| o.kind == Kind::Shulker).count();
            m.invul = 0;
            let src = Src { ty: "mob_projectile", attacker: None, direct: Some(bid), pos: None, direct_vel: None };
            assert!(s.mob_hurt(&mut m, 1.0, src));
            if s.ents.live().filter(|o| o.kind == Kind::Shulker).count() == before + 1 { dup = true; break; }
        }
        assert!(dup);
        let mut c = s.new_mob(Kind::Shulker, [0.5, 64.0, 0.5], 0.0);
        s.ents.arrows.clear();
        let hp = c.hp;
        let src = Src { ty: "arrow", attacker: None, direct: None, pos: None, direct_vel: None };
        assert!(s.mob_hurt(&mut c, 2.0, src) && c.hp < hp);
    }
}
