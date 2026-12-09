//! Thrown potions, lingering clouds and the entity store of unit U1 (vanilla 1.21.1): ThrownPotion (ThrowableItemProjectile at the owner's
//! eyes - 0.1, Projectile.shoot / shootFromRotation, ThrowableProjectile.tick: the move's COLLIDER clip and entity hit, drag 0.99 or 0.8 in
//! water, gravity 0.05; onHitBlock's dowseFire of a water potion; onHit: applyWater (water-sensitive mobs hurt, fires put out),
//! applySplash (every living entity within 4 of the box inflated (4, 2, 4): the instant effects scaled by 1 - distance / 4, 1 for the one hit,
//! the others' durations scaled and dropped when they end within 20 ticks) or makeAreaOfEffectCloud), AreaEffectCloud (radius 3, -0.5 per
//! use, wait 10, the radius shrinking to nothing over its 600 ticks, every 5 ticks the victims inside the radius get a quarter-duration copy
//! of the effects and the instant ones at half strength, again after the reapplication delay of 20), the player drinking a potion
//! (PotionItem: 32 ticks, the effects, a glass bottle back) and throwing splash and lingering potions (SplashPotionItem /
//! LingeringPotionItem / ThrowablePotionItem.use), and the tracking of these entities and the experience orbs (xp.rs).
use super::potion::{self, Potion};
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::xp::{Orb, PXp};
use super::{bb_of, clip, Ent, Liv, Server, Src, DEG};
use crate::jrand::{mth_cos, mth_sin, JRandom};
use crate::json::J;
use std::collections::HashMap;

/// A thrown splash or lingering potion (0.25 x 0.25).
#[derive(Clone, Debug)]
pub struct Thrown {
    pub id: i32, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32, pub owner: Option<i32>, pub left_owner: bool,
    pub potion: &'static str, pub lingering: bool, pub rng: JRandom, pub removed: bool, pub in_water: bool,
}
/// An AreaEffectCloud.
#[derive(Clone, Debug)]
pub struct Cloud {
    pub id: i32, pub pos: [f64; 3], pub owner: Option<i32>, pub potion: &'static str, pub radius: f32, pub radius_on_use: f32, pub radius_per_tick: f32,
    pub wait: i32, pub duration: i32, pub duration_on_use: i32, pub reapply: i32, pub tick_count: i32, pub waiting: bool,
    pub victims: Vec<(i32, i32)>, pub removed: bool, pub sent_radius: f32,
    /// PotionContents' custom effects (the dragon's breath: mob/boss/dragon.rs).
    pub fx: Vec<(Eff, i32, i32)>,
}
/// The entities of unit U1 and the players' experience.
#[derive(Clone, Debug)]
pub struct Store {
    pub potions: Vec<Thrown>, pub clouds: Vec<Cloud>, pub orbs: Vec<Orb>, pub xp: HashMap<i32, PXp>,
    /// Player.random for the orb touch and Mending's choice (the players' entity random is not modelled elsewhere).
    pub player_rng: JRandom,
}
impl Default for Store { fn default() -> Store { Store { potions: vec![], clouds: vec![], orbs: vec![], xp: HashMap::new(), player_rng: JRandom::new(0x0E_0B) } } }
impl Store {
    pub fn alive(&self, id: i32) -> bool {
        self.potions.iter().any(|p| p.id == id) || self.clouds.iter().any(|c| c.id == id) || self.orbs.iter().any(|o| o.id == id)
    }
}

/// Projectile.getMovementToShoot + shoot's rotation: the direction normalised, the triangle spread, scaled; yaw and pitch of the result.
pub fn shoot(rng: &mut JRandom, d: [f64; 3], v: f32, inacc: f32) -> ([f64; 3], f32, f32) {
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let n = if l < 1.0E-4 { [0.0; 3] } else { [d[0] / l, d[1] / l, d[2] / l] };
    let s = 0.0172275 * inacc as f64;
    let w = [n[0] + rng.triangle(0.0, s), n[1] + rng.triangle(0.0, s), n[2] + rng.triangle(0.0, s)];
    let w = [w[0] * v as f64, w[1] * v as f64, w[2] * v as f64];
    let h = (w[0] * w[0] + w[2] * w[2]).sqrt();
    let yaw = crate::deg::to_deg(super::atan2(w[0], w[2]));
    let pitch = crate::deg::to_deg(super::atan2(w[1], h));
    (w, yaw, pitch)
}

impl Server {
    /// The tick of a U1 entity in the entity phase (Ent::Thrown).
    pub fn thrown_tick(&mut self, id: i32) {
        if self.ents.thrown.potions.iter().any(|p| p.id == id) { self.potion_tick(id); }
        else if self.ents.thrown.clouds.iter().any(|c| c.id == id) { self.cloud_tick(id); }
        else if self.ents.thrown.orbs.iter().any(|o| o.id == id) { self.orb_tick(id); }
    }
    /// Entity.setRemoved for the U1 entities: out of the store, entity_destroy to the clients. Whether any went.
    pub fn thrown_sweep(&mut self) -> bool {
        let t = &mut self.ents.thrown;
        let gone: Vec<i32> = t.potions.iter().filter(|p| p.removed).map(|p| p.id).chain(t.clouds.iter().filter(|c| c.removed).map(|c| c.id)).chain(t.orbs.iter().filter(|o| o.removed).map(|o| o.id)).collect();
        if gone.is_empty() { return false; }
        t.potions.retain(|p| !p.removed); t.clouds.retain(|c| !c.removed); t.orbs.retain(|o| !o.removed);
        for id in gone { self.ents.ev.push(super::track::Ev::Gone(id)); }
        true
    }
    /// new ThrownPotion(level, owner) with its item: at the owner's (x, eye y - 0.1, z).
    pub fn new_thrown(&mut self, owner: Option<i32>, at: [f64; 3], potion: &'static str, lingering: bool) -> Thrown {
        let id = self.alloc_eid();
        let rng = self.ents.rng();
        Thrown { id, pos: at, vel: [0.0; 3], yaw: 0.0, pitch: 0.0, owner, left_owner: false, potion, lingering, rng, removed: false, in_water: false }
    }
    /// Level.addFreshEntity of a thrown potion.
    pub fn add_thrown(&mut self, t: Thrown) -> i32 {
        let id = t.id;
        self.ents.thrown.potions.push(t);
        self.ents.order.push(Ent::Thrown(id));
        id
    }
    /// ThrowableProjectile.tick for a potion.
    fn potion_tick(&mut self, id: i32) {
        let Some(i) = self.ents.thrown.potions.iter().position(|p| p.id == id) else { return };
        let mut t = self.ents.thrown.potions[i].clone();
        if t.removed { return; }
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs), checkLeftOwner; Entity.baseTick: the fluids
        self.projectile_shot(t.id, t.pos, t.owner);
        if !t.left_owner { t.left_owner = self.thrown_left_owner(&t); }
        let b = bb_of(t.pos, 0.25, 0.25);
        let (w, _) = crate::fluid::entity_push(&mut self.s, b, &mut t.vel, false, 0.014);
        t.in_water = w;
        crate::fluid::entity_push(&mut self.s, b, &mut t.vel, true, 0.0023333333333333335);
        // ProjectileUtil.getHitResultOnMoveVector: the block clip, then the nearest entity along the clipped move (boxes + 0.3)
        let v = t.vel;
        let from = t.pos;
        let mut to = [from[0] + v[0], from[1] + v[1], from[2] + v[2]];
        let block_hit = clip(&self.s, from, to);
        if let Some((hp, _)) = block_hit { to = hp; }
        let sweep = [b[0] + v[0].min(0.0) - 1.0, b[1] + v[1].min(0.0) - 1.0, b[2] + v[2].min(0.0) - 1.0, b[3] + v[0].max(0.0) + 1.0, b[4] + v[1].max(0.0) + 1.0, b[5] + v[2].max(0.0) + 1.0];
        let mut hit: Option<(f64, Liv)> = None;
        for l in self.entities_in(sweep, None) {
            if !l.alive || l.spectator { continue; }
            if Some(l.id) == t.owner && !t.left_owner { continue; }
            let bb = l.bb(); let bb = [bb[0] - 0.3, bb[1] - 0.3, bb[2] - 0.3, bb[3] + 0.3, bb[4] + 0.3, bb[5] + 0.3];
            if let Some(k) = super::arrow::segment_enters(&bb, from, to) {
                let e = k * k * ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2) + (to[2] - from[2]).powi(2));
                if hit.as_ref().map_or(true, |h| e < h.0) { hit = Some((e, l)); }
            }
        }
        if let Some((_, l)) = hit { self.potion_hit(&mut t, Some(l.id), None); }
        else if let Some((hp, c)) = block_hit { self.potion_hit(&mut t, None, Some((hp, c))); }
        if t.removed { self.ents.thrown.potions[i] = t; return; }
        let v = t.vel;
        let np = [t.pos[0] + v[0], t.pos[1] + v[1], t.pos[2] + v[2]];
        // Projectile.updateRotation: lerp 0.2 towards the motion's angles
        let h = (v[0] * v[0] + v[2] * v[2]).sqrt();
        let lr = |o: f32, n: f32| { let mut o = o; while n - o < -180.0 { o -= 360.0; } while n - o >= 180.0 { o += 360.0; } o + 0.2 * (n - o) };
        t.pitch = lr(t.pitch, crate::deg::to_deg(super::atan2(v[1], h)));
        t.yaw = lr(t.yaw, crate::deg::to_deg(super::atan2(v[0], v[2])));
        let k = if t.in_water { 0.8f32 } else { 0.99 } as f64;
        t.vel = [v[0] * k, v[1] * k - 0.05, v[2] * k];
        t.pos = np;
        self.ents.thrown.potions[i] = t;
    }
    /// Projectile.checkLeftOwner.
    fn thrown_left_owner(&mut self, t: &Thrown) -> bool {
        let Some(o) = t.owner else { return true };
        let q = bb_of(t.pos, 0.25, 0.25); let v = t.vel;
        let b = [q[0] + v[0].min(0.0) - 1.0, q[1] + v[1].min(0.0) - 1.0, q[2] + v[2].min(0.0) - 1.0, q[3] + v[0].max(0.0) + 1.0, q[4] + v[1].max(0.0) + 1.0, q[5] + v[2].max(0.0) + 1.0];
        !self.entities_in(b, None).iter().any(|l| l.id == o && !l.spectator)
    }
    /// ThrownPotion.onHit (with Projectile.onHit's onHitBlock first: a water potion's dowseFire around the face hit).
    fn potion_hit(&mut self, t: &mut Thrown, ent: Option<i32>, block: Option<([f64; 3], [i32; 3])>) {
        let p = Potion::by_name(t.potion);
        if let (Some((hp, c)), true) = (block, t.potion == "water") {
            let f = face_of(hp, c);
            let c2 = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
            self.dowse_fire(c2);
            self.dowse_fire([c2[0] - f[0], c2[1] - f[1], c2[2] - f[2]]);
            for d in [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]] { self.dowse_fire([c2[0] + d[0], c2[1] + d[1], c2[2] + d[2]]); }
        }
        if t.potion == "water" { self.apply_water(t); }
        else if let Some(p) = p.filter(|p| !p.effects.is_empty()) {
            if t.lingering { self.make_cloud(t, p); } else { self.apply_splash(t, p, ent); }
        }
        // the level event 2002 / 2007 (the splash particles) is client-side only
        t.removed = true;
    }
    /// ThrownPotion.dowseFire: fire goes, lit candles and campfires go out.
    fn dowse_fire(&mut self, c: [i32; 3]) {
        let n = self.s.name(c[0], c[1], c[2]).to_string();
        if n == "fire" || n == "soul_fire" { crate::redstone::level_destroy(&mut self.s, c, false); }
        else if (n.ends_with("candle") || n.ends_with("campfire")) && self.prop(c, "lit") == "true" { self.set_props(c, &[("lit", "false".to_string())]); }
    }
    /// ThrownPotion.applyWater.
    fn apply_water(&mut self, t: &Thrown) {
        let b = bb_of(t.pos, 0.25, 0.25); let b = [b[0] - 4.0, b[1] - 2.0, b[2] - 4.0, b[3] + 4.0, b[4] + 2.0, b[5] + 4.0];
        for l in self.entities_in(b, None) {
            let (sensitive, fire) = match l.player { Some(_) => (false, false), None => self.ents.get(l.id).map_or((false, false), |m| (potion::sensitive_to_water(m.kind), m.on_fire())) };
            if !(sensitive || fire) { continue; }
            if super::dist2(t.pos, l.pos) >= 16.0 { continue; }
            if sensitive { self.hurt_mob_id(l.id, 1.0, Src { ty: "indirect_magic", attacker: t.owner, direct: Some(t.id), pos: None, direct_vel: None }); }
            if let Some(m) = self.ents.get_mut(l.id) { if m.on_fire() && m.alive() { m.fire = 0; m.dirty.flags = true; } }
        }
    }
    /// ThrownPotion.applySplash.
    fn apply_splash(&mut self, t: &Thrown, p: &Potion, hit: Option<i32>) {
        let b = bb_of(t.pos, 0.25, 0.25); let b = [b[0] - 4.0, b[1] - 2.0, b[2] - 4.0, b[3] + 4.0, b[4] + 2.0, b[5] + 4.0];
        for l in self.entities_in(b, None) {
            if !l.alive { continue; }
            let d = super::dist2(t.pos, l.pos);
            if d >= 16.0 { continue; }
            let e = if Some(l.id) == hit { 1.0 } else { 1.0 - d.sqrt() / 4.0 };
            for &(eff, dur, amp) in p.effects {
                if eff.instantaneous() { self.liv_instant(l.id, eff, amp, e, Some(t.id), t.owner); }
                else {
                    let i = potion::map_duration(dur, |x| (e * x as f64 + 0.5) as i32);
                    let inst = Inst::full(eff, i, amp, false, true, true);
                    if !inst.ends_within(20) { self.liv_effect(l.id, inst); }
                }
            }
        }
    }
    /// ThrownPotion.makeAreaOfEffectCloud.
    fn make_cloud(&mut self, t: &Thrown, p: &'static Potion) {
        let id = self.alloc_eid();
        let c = Cloud { id, pos: t.pos, owner: t.owner, potion: p.name, radius: 3.0, radius_on_use: -0.5, radius_per_tick: -3.0 / 600.0, wait: 10, duration: 600,
            duration_on_use: 0, reapply: 20, tick_count: 0, waiting: false, victims: vec![], removed: false, sent_radius: 3.0, fx: vec![] };
        self.ents.thrown.clouds.push(c);
        self.ents.order.push(Ent::Thrown(id));
    }
    /// AreaEffectCloud.tick (the server's side).
    fn cloud_tick(&mut self, id: i32) {
        let Some(i) = self.ents.thrown.clouds.iter().position(|c| c.id == id) else { return };
        let mut c = self.ents.thrown.clouds[i].clone();
        if c.removed { return; }
        c.tick_count += 1;
        self.cloud_step(&mut c);
        if let Some(i) = self.ents.thrown.clouds.iter().position(|x| x.id == id) { self.ents.thrown.clouds[i] = c; }
    }
    fn cloud_step(&mut self, c: &mut Cloud) {
        let mut f = c.radius;
        if c.tick_count >= c.wait + c.duration { c.removed = true; return; }
        let bl2 = c.tick_count < c.wait;
        if c.waiting != bl2 { c.waiting = bl2; }
        if bl2 { return; }
        if c.radius_per_tick != 0.0 {
            f += c.radius_per_tick;
            if f < 0.5 { c.removed = true; return; }
            c.radius = f.clamp(0.0, 32.0);
        }
        if c.tick_count % 5 != 0 { return; }
        let tc = c.tick_count;
        c.victims.retain(|v| tc < v.1);
        let mut list: Vec<(Eff, i32, i32)> = Potion::by_name(c.potion).map_or(vec![], |p| p.effects.iter().map(|&(e, d, a)| (e, potion::map_duration(d, |x| x / 4), a)).collect());
        list.extend(c.fx.iter().map(|&(e, d, a)| (e, potion::map_duration(d, |x| x / 4), a)));
        if list.is_empty() { c.victims.clear(); return; }
        let r = c.radius as f64;
        let b = [c.pos[0] - r, c.pos[1], c.pos[2] - r, c.pos[0] + r, c.pos[1] + 0.5, c.pos[2] + r];
        for l in self.entities_in(b, None) {
            if !l.alive || c.victims.iter().any(|v| v.0 == l.id) { continue; }
            if !list.iter().any(|e| self.liv_can_be_affected(l.id, e.0)) { continue; }
            let (m, n) = (l.pos[0] - c.pos[0], l.pos[2] - c.pos[2]);
            if m * m + n * n > (f * f) as f64 { continue; }
            c.victims.push((l.id, c.tick_count + c.reapply));
            for &(e, d, a) in &list {
                if e.instantaneous() { self.liv_instant(l.id, e, a, 0.5, Some(c.id), c.owner); } else { self.liv_effect(l.id, Inst::new(e, d, a)); }
            }
            if c.radius_on_use != 0.0 {
                f += c.radius_on_use;
                if f < 0.5 { c.removed = true; return; }
                c.radius = f.clamp(0.0, 32.0);
            }
            if c.duration_on_use != 0 { c.duration += c.duration_on_use; if c.duration <= 0 { c.removed = true; return; } }
        }
    }

    // ---- the player's potions ----
    /// Item.use of a potion: PotionItem starts drinking (32 ticks, ItemUtils.startUsingInstantly); SplashPotionItem and LingeringPotionItem
    /// throw (the sound's pitch on the level's random, ThrowablePotionItem: shootFromRotation(-20, 0.5, 1.0), one used unless creative).
    /// True when the item was a potion.
    pub fn use_potion(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        match it.id.as_str() {
            "potion" => { self.players[pi].using = Some((slot, 32)); true }
            "splash_potion" | "lingering_potion" => {
                let _ = self.s.rt.random.next_float();
                let p = &self.players[pi];
                let (eye, yaw, pitch, eid, creative) = (p.eye(), p.yaw as f32, p.pitch as f32, p.eid, p.creative());
                let name = potion::of_item(it).map_or("water", |p| p.name);
                let mut t = self.new_thrown(Some(eid), [eye[0], eye[1] - 0.1f32 as f64, eye[2]], name, it.id == "lingering_potion");
                // Projectile.shootFromRotation(player, xRot, yRot, -20, 0.5, 1.0); the player's own motion is taken as still
                let f = -mth_sin(yaw * DEG) * mth_cos(pitch * DEG);
                let g = -mth_sin((pitch + -20.0) * DEG);
                let h = mth_cos(yaw * DEG) * mth_cos(pitch * DEG);
                let (v, y, x) = shoot(&mut t.rng, [f as f64, g as f64, h as f64], 0.5, 1.0);
                t.vel = v; t.yaw = y; t.pitch = x;
                self.add_thrown(t);
                if !creative { if let Some(s) = self.players[pi].inv[slot].as_mut() { s.n -= 1; if s.n == 0 { self.players[pi].inv[slot] = None; } } }
                true
            }
            _ => false,
        }
    }
    /// PotionItem.finishUsingItem: each effect applied (instant ones at full strength), the bottle used and a glass bottle given (creative
    /// keeps the potion). True when the item in use was a potion.
    pub fn finish_potion(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        if it.id != "potion" { return false; }
        let eid = self.players[pi].eid;
        self.send(pi, "entity_status", J::o(vec![("entityId", J::n(eid)), ("entityStatus", J::n(9))]));
        if let Some(p) = potion::of_item(it) {
            for &(e, d, a) in p.effects { if e.instantaneous() { self.player_instant(pi, e, a, 1.0, None, None); } else { self.player_add_effect(pi, Inst::new(e, d, a)); } }
        }
        if self.players[pi].creative() { return true; }
        let rest = it.n - 1;
        if rest == 0 { self.players[pi].inv[slot] = Some(Item::new("glass_bottle", 1)); }
        else {
            self.players[pi].inv[slot] = Some(it.with(rest));
            let d = self.d.clone();
            if let Some(x) = self.players[pi].add(Item::new("glass_bottle", 1), &d) { self.throw(pi, x); }
        }
        true
    }

    // ---- tracking ----
    /// ThrownPotion's saved form (Entity.saveWithoutId, Projectile.addAdditionalSaveData, ThrowableItemProjectile's `Item`: a splash or
    /// lingering potion with its contents; unit deaths, dd_witch_player). Not loaded back (a saved world drops a potion in flight).
    pub fn potion_tag(&self, t: &Thrown) -> crate::nbt::N {
        use crate::nbt::N;
        let mut g = crate::nbt::comp(vec![("id", N::Str("minecraft:potion".into())), ("Pos", super::super::save_ents::dl(&t.pos)), ("Motion", super::super::save_ents::dl(&t.vel)),
            ("Rotation", super::super::save_ents::fl(&[t.yaw, t.pitch])), ("FallDistance", N::Float(0.0)), ("Fire", N::Short(-1)), ("Air", N::Short(300)), ("OnGround", N::Byte(0)),
            ("Invulnerable", N::Byte(0)), ("PortalCooldown", N::Int(0)), ("UUID", crate::nbt::uuid(((t.id as u128) << 64) | 0x4000_8000_0000_0000_0000u128 | 0x5))]);
        if let Some(u) = t.owner.and_then(|o| self.uuid_of(o)) { g.put("Owner", crate::nbt::uuid(u)); }
        if t.left_owner { g.put("LeftOwner", N::Byte(1)); }
        g.put("HasBeenShot", N::Byte(self.ents.u15.shot.contains(&t.id) as i8));
        g.put("Item", super::super::save_ents::item_tag(&potion::stack(if t.lingering { "lingering_potion" } else { "splash_potion" }, t.potion)));
        g
    }
    /// The position of a thrown potion or a cloud by id: DamageSource.getSourcePosition falls back to the direct entity's position, and
    /// ThrownPotion.calculateHorizontalHurtKnockbackDirection is the victim's position minus the potion's (unit deaths, dd_witch_player).
    pub fn thrown_pos(&self, id: i32) -> Option<[f64; 3]> {
        let t = &self.ents.thrown;
        t.potions.iter().find(|p| p.id == id).map(|p| p.pos).or_else(|| t.clouds.iter().find(|c| c.id == id).map(|c| c.pos))
    }
    /// ServerEntity pairing and sendChanges of the U1 entities: thrown potions (interval 10), clouds (interval MAX: their radius as data), orbs
    /// (ClientboundAddExperienceOrbPacket, interval 20); the orbs trading left first.
    pub fn track_thrown(&mut self) {
        self.trade_orbs();
        let pots: Vec<(i32, [f64; 3], [f64; 3], f32, f32, Option<i32>, &'static str, bool)> = self.ents.thrown.potions.iter().filter(|p| !p.removed).map(|p| (p.id, p.pos, p.vel, p.yaw, p.pitch, p.owner, p.potion, p.lingering)).collect();
        let clouds: Vec<(i32, [f64; 3], f32, bool)> = self.ents.thrown.clouds.iter().filter(|c| !c.removed).map(|c| (c.id, c.pos, c.radius, c.radius != c.sent_radius)).collect();
        let orbs: Vec<(i32, [f64; 3], [f64; 3], i32)> = self.ents.thrown.orbs.iter().filter(|o| !o.removed).map(|o| (o.id, o.pos, o.vel, o.value)).collect();
        for v in 0..self.players.len() {
            for &(id, pos, vel, yaw, pitch, owner, potion, lingering) in &pots {
                let (w, has) = (self.watches(v, pos, 4), self.players[v].tracking.contains(&id));
                // ThrowableItemProjectile.DATA_ITEM_STACK (setItem in ThrowablePotionItem.use): the potion stack the player threw, one of it
                if w && !has { let it = potion::stack(if lingering { "lingering_potion" } else { "splash_potion" }, potion); self.spawn_object_with(v, id, "potion", pos, vel, yaw, pitch, owner.map_or(0, |o| o as i64), Some(("entity_metadata", J::o(vec![("entityId", J::n(id)), ("item", it.json())])))); } else if !w && has { self.destroy_for(v, id); }
            }
            for &(id, pos, r, _) in &clouds {
                let (w, has) = (self.watches(v, pos, 10), self.players[v].tracking.contains(&id));
                if w && !has {
                    self.spawn_object_with(v, id, "area_effect_cloud", pos, [0.0; 3], 0.0, 0.0, 0, Some(("mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(vec![J::Arr(vec![J::n(8.0), J::st("float"), J::n(r as f64)])]))]))));
                } else if !w && has { self.destroy_for(v, id); }
            }
            for &(id, pos, _, value) in &orbs {
                let (w, has) = (self.watches(v, pos, 6), self.players[v].tracking.contains(&id));
                if w && !has {
                    self.send(v, "spawn_entity_experience_orb", J::o(vec![("entityId", J::n(id)), ("x", J::n(pos[0])), ("y", J::n(pos[1])), ("z", J::n(pos[2])), ("count", J::n(value))]));
                    self.players[v].tracking.insert(id);
                } else if !w && has { self.destroy_for(v, id); }
            }
        }
        for (id, pos, vel, ..) in pots { self.send_object_changes(id, pos, vel, 10, false); }
        for (id, _, r, changed) in clouds {
            if !changed { continue; }
            self.to_watchers_pub(id, "mob_meta", J::o(vec![("entityId", J::n(id)), ("metadata", J::Arr(vec![J::Arr(vec![J::n(8.0), J::st("float"), J::n(r as f64)])]))]));
            if let Some(c) = self.ents.thrown.clouds.iter_mut().find(|c| c.id == id) { c.sent_radius = r; }
        }
        for (id, pos, vel, _) in orbs { self.send_object_changes(id, pos, vel, 20, false); }
    }
    fn to_watchers_pub(&mut self, id: i32, name: &str, j: J) {
        for v in 0..self.players.len() { if self.players[v].tracking.contains(&id) { self.send(v, name, j.clone()); } }
    }
}
/// The face of the cell a clip point lies on (BlockHitResult.getDirection), as the step out of the cell.
pub fn face_of(hp: [f64; 3], c: [i32; 3]) -> [i32; 3] {
    let mut best = ([0, 1, 0], f64::MAX);
    for ax in 0..3 {
        let lo = (hp[ax] - c[ax] as f64).abs(); let hi = (hp[ax] - (c[ax] + 1) as f64).abs();
        let mut d = [0; 3];
        if lo < best.1 { d[ax] = -1; best = (d, lo); }
        let mut d = [0; 3];
        if hi < best.1 { d[ax] = 1; best = (d, hi); }
    }
    best.0
}
