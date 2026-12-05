//! Llama and TraderLlama (unit U2): LlamaFollowCaravanGoal (leads: mob/leash.rs, unit U14), RangedAttackGoal (40 / 40 ticks, radius 20) with Llama.spit and LlamaSpit (the spit's place beside the head, Projectile.shoot
//! 1.5 with inaccuracy 10, the move clip, the entity hit (boxes inflated by 0.3, the owner left out), 1 spit damage, discarded in water,
//! in a block or on a block hit, drag 0.99 and gravity 0.06), LlamaHurtByTargetGoal's stop after a spit, TraderLlama.maybeDespawn.
//! The spits are not sent to the clients (no spawn packet for them yet).
use super::super::goals::set_look_at;
use super::super::{bb_of, clip, meets, Mob, Server, Src};
use super::{hb, llama};
use crate::jrand::JRandom;

/// A LlamaSpit in flight.
#[derive(Clone, Debug)]
pub struct Spit { pub id: i32, pub owner: i32, pub pos: [f64; 3], pub vel: [f64; 3], pub left_owner: bool, pub removed: bool, pub rng: JRandom }

/// Llama.leaveCaravan.
pub fn leave_caravan(srv: &mut Server, m: &mut Mob) {
    let head = m.hb.as_mut().and_then(|h| h.caravan_head.take());
    if let Some(o) = head.and_then(|h| srv.ents.get_mut(h)).and_then(|o| o.hb.as_mut()) { o.caravan_tail = None; }
}
/// Mob.isLeashed (mob/leash.rs).
fn leashed(m: &Mob) -> bool { super::super::leash::leashed(m) }
/// LlamaFollowCaravanGoal.canUse: the nearest caravan end (a llama in a caravan with no tail), else the nearest leashed llama without a
/// tail, within 9 / 4 / 9; joined when 2 or more away and its caravan is led by a leashed llama.
pub fn caravan_can_use(srv: &mut Server, m: &mut Mob) -> bool {
    if leashed(m) || hb(m).caravan_head.is_some() { return false; }
    let b = m.bb();
    let q = [b[0] - 9.0, b[1] - 4.0, b[2] - 9.0, b[3] + 9.0, b[4] + 4.0, b[5] + 9.0];
    let list: Vec<i32> = srv.entities_in(q, Some(m.id)).into_iter().filter(|l| l.kind.map_or(false, llama)).map(|l| l.id).collect();
    let mut best: Option<(f64, i32)> = None;
    for pass in 0..2 {
        for &id in &list {
            let Some(o) = srv.ents.get(id) else { continue };
            let ok = if pass == 0 { hb(o).caravan_head.is_some() && hb(o).caravan_tail.is_none() } else { leashed(o) && hb(o).caravan_tail.is_none() };
            if !ok { continue; }
            let e = super::super::dist2(m.pos, o.pos);
            if !(best.map_or(false, |b| e > b.0)) { best = Some((e, id)); }
        }
        if best.is_some() { break; }
    }
    let Some((d, head)) = best else { return false };
    if d < 4.0 { return false; }
    if !srv.ents.get(head).map_or(false, |o| leashed(o) || first_is_leashed(srv, o, 1)) { return false; }
    if let Some(h) = m.hb.as_mut() { h.caravan_head = Some(head); }
    let me = m.id;
    if let Some(o) = srv.ents.get_mut(head).and_then(|o| o.hb.as_mut()) { o.caravan_tail = Some(me); }
    true
}
/// LlamaFollowCaravanGoal.firstIsLeashed.
fn first_is_leashed(srv: &Server, m: &Mob, i: i32) -> bool {
    if i > 8 { return false; }
    match hb(m).caravan_head.and_then(|h| srv.ents.get(h)) { Some(h) => leashed(h) || first_is_leashed(srv, h, i + 1), None => false }
}
/// LlamaFollowCaravanGoal.canContinueToUse: the head alive and led; past 26 blocks the speed rises (x 1.2 up to 3) for 40 more ticks.
pub fn caravan_continue(srv: &mut Server, m: &mut Mob, speed: &mut f64, dist_check: &mut i32) -> bool {
    let Some(head) = hb(m).caravan_head.and_then(|h| srv.ents.get(h)) else { return false };
    if !head.alive() || !first_is_leashed(srv, m, 0) { return false; }
    let d = super::super::dist2(m.pos, head.pos);
    if d > 676.0 {
        if *speed <= 3.0 { *speed *= 1.2; *dist_check = super::super::goals::reduced(40); return true; }
        if *dist_check == 0 { return false; }
    }
    if *dist_check > 0 { *dist_check -= 1; }
    true
}
/// LlamaFollowCaravanGoal.tick: to 2 blocks short of the head.
pub fn caravan_tick(srv: &mut Server, m: &mut Mob, speed: f64) {
    // not while tied to a fence (LeashFenceKnotEntity)
    if super::super::leash::holder(m).map_or(false, |h| srv.is_knot(h)) { return; }
    let Some(p) = hb(m).caravan_head.and_then(|h| srv.ents.get(h)).map(|h| h.pos) else { return };
    let v = [p[0] - m.pos[0], p[1] - m.pos[1], p[2] - m.pos[2]];
    let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let s = (d - 2.0).max(0.0);
    let n = if d < 1.0E-4 { [0.0; 3] } else { [v[0] / d * s, v[1] / d * s, v[2] / d * s] };
    srv.move_to_pos(m, [m.pos[0] + n[0], m.pos[1] + n[1], m.pos[2] + n[2]], speed);
}
/// RangedAttackGoal.tick.
#[allow(clippy::too_many_arguments)]
pub fn ranged_tick(srv: &mut Server, m: &mut Mob, speed: f64, min: i32, max: i32, radius: f32, target: Option<i32>, see: &mut i32, attack: &mut i32) {
    let Some(t) = target.and_then(|t| srv.liv(t)) else { return };
    let d = super::super::dist2(m.pos, t.pos);
    let bl = srv.sees(m, &t);
    if bl { *see += 1; } else { *see = 0; }
    if !(d > (radius * radius) as f64) && *see >= 5 { m.nav.stop(); } else { srv.move_to_entity(m, &t, speed); }
    set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], 30.0, 30.0);
    *attack -= 1;
    if *attack == 0 {
        if !bl { return; }
        let f = d.sqrt() as f32 / radius;
        let g = f.clamp(0.1, 1.0);
        srv.llama_spit(m, &t, g);
        *attack = (f * (max - min) as f32 + min as f32).floor() as i32;
    } else if *attack < 0 {
        let r = d.sqrt() / radius as f64;
        *attack = (min as f64 + r * (max - min) as f64).floor() as i32;
    }
}
impl Server {
    /// Llama.spit (performRangedAttack): a LlamaSpit beside the head shot at a third of the target's height, the sound's pitch draws, didSpit.
    pub fn llama_spit(&mut self, m: &mut Mob, t: &super::super::Liv, _power: f32) {
        let id = self.next_eid; self.next_eid += 1;
        let mut rng = self.ents.rng();
        let r = (m.w + 1.0) as f64 * 0.5;
        let pos = [m.pos[0] - r * crate::jrand::mth_sin(m.body * super::super::DEG) as f64, m.eye_y() - 0.1f32 as f64, m.pos[2] + r * crate::jrand::mth_cos(m.body * super::super::DEG) as f64];
        let d = t.pos[0] - m.pos[0];
        let e = t.pos[1] + t.h as f64 * 0.3333333333333333 - pos[1];
        let f = t.pos[2] - m.pos[2];
        let g = (d * d + f * f).sqrt() * 0.2f32 as f64;
        // Projectile.shoot(d, e + g, f, 1.5, 10): the normal, the spit's triangle draws, the speed
        let (x, y, z) = (d, e + g, f);
        let l = (x * x + y * y + z * z).sqrt();
        let n = if l < 1.0E-4 { [0.0; 3] } else { [x / l, y / l, z / l] };
        let s = 0.0172275 * 10.0f32 as f64;
        let v = [n[0] + rng.triangle(0.0, s), n[1] + rng.triangle(0.0, s), n[2] + rng.triangle(0.0, s)];
        let vel = [v[0] * 1.5f32 as f64, v[1] * 1.5f32 as f64, v[2] * 1.5f32 as f64];
        let _ = m.rng.next_float(); let _ = m.rng.next_float();
        self.ents.spits.push(Spit { id, owner: m.id, pos, vel, left_owner: false, removed: false, rng });
        if let Some(h) = m.hb.as_mut() { h.did_spit = true; }
    }
    /// LlamaSpit.tick for every spit (after the entity list: they are not in its order).
    pub fn tick_spits(&mut self) {
        let mut list = std::mem::take(&mut self.ents.spits);
        for sp in list.iter_mut() { self.spit_tick(sp); }
        list.retain(|s| !s.removed);
        list.extend(std::mem::take(&mut self.ents.spits));
        self.ents.spits = list;
    }
    fn spit_tick(&mut self, sp: &mut Spit) {
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs)
        self.projectile_shot(sp.id, sp.pos, Some(sp.owner));
        let bb = |p: [f64; 3]| bb_of(p, 0.25, 0.25);
        // Projectile.checkLeftOwner: no entity box (inflated by 1) along the motion meets the owner's
        if !sp.left_owner {
            let b = bb(sp.pos);
            let q = [b[0].min(b[0] + sp.vel[0]) - 1.0, b[1].min(b[1] + sp.vel[1]) - 1.0, b[2].min(b[2] + sp.vel[2]) - 1.0, b[3].max(b[3] + sp.vel[0]) + 1.0, b[4].max(b[4] + sp.vel[1]) + 1.0, b[5].max(b[5] + sp.vel[2]) + 1.0];
            sp.left_owner = !self.liv(sp.owner).map_or(false, |o| meets(&o.bb(), &q));
        }
        let from = sp.pos;
        let mut to = [from[0] + sp.vel[0], from[1] + sp.vel[1], from[2] + sp.vel[2]];
        let block = clip(&self.s, from, to);
        if let Some((p, _)) = block { to = p; }
        // ProjectileUtil.getEntityHitResult: the nearest box (inflated by 0.3) the segment enters
        let b = bb(from);
        let q = [b[0].min(b[0] + sp.vel[0]) - 1.0, b[1].min(b[1] + sp.vel[1]) - 1.0, b[2].min(b[2] + sp.vel[2]) - 1.0, b[3].max(b[3] + sp.vel[0]) + 1.0, b[4].max(b[4] + sp.vel[1]) + 1.0, b[5].max(b[5] + sp.vel[2]) + 1.0];
        let mut hit: Option<(f64, i32)> = None;
        for l in self.entities_in(q, None) {
            if !l.alive || l.spectator || (l.id == sp.owner && !sp.left_owner) { continue; }
            let e = l.bb(); let e = [e[0] - 0.3, e[1] - 0.3, e[2] - 0.3, e[3] + 0.3, e[4] + 0.3, e[5] + 0.3];
            let t = if (0..3).all(|k| from[k] >= e[k] && from[k] <= e[k + 3]) { Some(0.0) } else { seg_box(&e, from, to) };
            if let Some(t) = t { if hit.map_or(true, |h| t < h.0) { hit = Some((t, l.id)); } }
        }
        if let Some((_, id)) = hit {
            let src = Src { ty: "spit", attacker: Some(sp.owner), direct: Some(sp.id), pos: Some(sp.pos), direct_vel: Some(sp.vel) };
            match self.players.iter().position(|p| p.eid == id) { Some(pi) => { self.player_hurt(pi, 1.0, src); } None => { self.hurt_mob_id(id, 1.0, src); } }
        } else if block.is_some() { sp.removed = true; }
        let p = [sp.pos[0] + sp.vel[0], sp.pos[1] + sp.vel[1], sp.pos[2] + sp.vel[2]];
        let bx = bb(sp.pos);
        let mut all_solid = true;
        for x in bx[0].floor() as i32..=bx[3].floor() as i32 { for y in bx[1].floor() as i32..=bx[4].floor() as i32 { for z in bx[2].floor() as i32..=bx[5].floor() as i32 { if self.bf([x, y, z]).air { all_solid = false; } } } }
        let c = [sp.pos[0].floor() as i32, sp.pos[1].floor() as i32, sp.pos[2].floor() as i32];
        if all_solid || self.bf(c).fluid == 1 { sp.removed = true; return; }
        sp.vel = [sp.vel[0] * 0.99f32 as f64, sp.vel[1] * 0.99f32 as f64 - 0.06, sp.vel[2] * 0.99f32 as f64];
        sp.pos = p;
    }
    /// TraderLlama.maybeDespawn: untamed, not led by another, not ridden by exactly one player: the delay counts down, then it goes.
    pub fn trader_llama_despawn(&mut self, m: &mut Mob) {
        let ps = self.passengers_of(m.id);
        let one_player = ps.len() == 1 && self.players.iter().any(|p| p.eid == ps[0]);
        let to_trader = self.leashed_to_trader(m);
        if super::tamed(m) || (leashed(m) && to_trader.is_none()) || one_player { return; }
        let d = match to_trader { Some(t) => self.ents.traders.traders.get(&t).map_or(0, |x| x.despawn) - 1, None => hb(m).despawn_delay - 1 };
        if let Some(h) = m.hb.as_mut() { h.despawn_delay = d; }
        if d <= 0 { self.drop_leash(m, true, false); m.removed = true; }
    }
}
/// AABB.clip: the fraction where the segment enters the box.
fn seg_box(b: &[f64; 6], from: [f64; 3], to: [f64; 3]) -> Option<f64> {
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
