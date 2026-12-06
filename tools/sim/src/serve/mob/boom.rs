//! Explosions and primed TNT as vanilla 1.21.1 (Explosion, not 1.21.2's ServerExplosion): Explosion.explode (the 16 x 16 x 16 shell of rays,
//! each with Level.random's 0.7..1.3 strength, stepping 0.3 and losing (resistance + 0.3) x 0.3 per cell and 0.22500001 per step; the entities
//! within 2r: damage (ExplosionDamageCalculator.getEntityDamageAmount with getSeenPercent's ray grid) and knockback), finalizeExplosion
//! (the cells shuffled with Level.random, each block's drops (survives_explosion: 1 / r under DESTROY_WITH_DECAY), the cell set to air
//! with flags 3, TNT primed by the blast with a random short fuse, the drops merged by 16 and popped), ServerLevel.explode (KEEP clears the
//! list; the explode packet to players within 64 blocks with their knockback), Level.explode's interaction (MOB: mobGriefing,
//! DESTROY_WITH_DECAY; TNT: DESTROY), Creeper.explodeCreeper, PrimedTnt (fuse 80, gravity 0.04, the move, 0.98 drag, the ground bounce
//! 0.7 / -0.5 / 0.7, the explosion at y + 0.0625 of height), TntBlock (lit by a redstone signal on placement or a neighbour change, by fire).
use super::{bb_of, clip, meets, Ent, Kind, Mob, Server, Src};
use crate::jrand::JRandom;

#[derive(Clone, Debug)]
pub struct Tnt { pub id: i32, pub pos: [f64; 3], pub vel: [f64; 3], pub fuse: i32, pub ground: bool, pub removed: bool, pub owner: Option<i32>, pub rng: JRandom, pub first: bool, pub in_water: bool, pub sent: bool,
    /// Entity.fallDistance (checkFallDamage: the downward moves summed, reset on the ground and in water; unit DT2).
    pub fall: f32 }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interaction { Keep, Destroy, DestroyWithDecay,
    /// Explosion.BlockInteraction.TRIGGER_BLOCK (the wind charges: mob/boss/wind.rs).
    Trigger }

impl Server {
    /// PrimedTnt(level, x, y, z, owner): Level.random's direction for the little hop, fuse 80.
    pub fn prime_tnt(&mut self, p: [i32; 3], owner: Option<i32>, fuse: Option<i32>) -> i32 {
        let id = self.alloc_eid();
        let g = self.s.rt.random.next_double() * (std::f32::consts::PI * 2.0) as f64;
        let vel = [-g.sin() * 0.02, 0.2f32 as f64, -g.cos() * 0.02];
        let mut t = Tnt { id, pos: [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], vel, fuse: 80, ground: false, removed: false, owner, rng: self.ents.rng(), first: true, in_water: false, sent: false, fall: 0.0 };
        if let Some(f) = fuse { t.fuse = f; }
        self.ents.tnt.push(t);
        self.ents.order.push(Ent::Tnt(id));
        self.ents.ev.push(super::track::Ev::SpawnTnt(id));
        id
    }
    /// TntBlock.explode: the block goes (removeBlock) and a primed TNT takes its place.
    pub fn tnt_lit(&mut self, p: [i32; 3]) { self.prime_tnt(p, None, None); self.mech_tnt_lit(p); }
    /// PrimedTnt.tick.
    pub fn tnt_tick(&mut self, id: i32) {
        let Some(i) = self.ents.tnt.iter().position(|t| t.id == id) else { return };
        if self.ents.tnt[i].removed { return; }
        let mut t = self.ents.tnt[i].clone();
        t.vel[1] -= 0.04;
        let (p, v, ground) = self.move_plain(t.pos, t.vel, 0.98, 0.98);
        // Entity.checkFallDamage: on the ground the distance is reset, else a downward move adds to it
        let dy = p[1] - t.pos[1];
        if ground { t.fall = 0.0; } else if dy < 0.0 { t.fall -= dy as f32; }
        t.pos = p; t.vel = v; t.ground = ground;
        t.vel = [t.vel[0] * 0.98, t.vel[1] * 0.98, t.vel[2] * 0.98];
        if t.ground { t.vel = [t.vel[0] * 0.7, t.vel[1] * -0.5, t.vel[2] * 0.7]; }
        t.fuse -= 1;
        if t.fuse <= 0 {
            t.removed = true;
            self.ents.tnt[i] = t.clone();
            // Level.explode(this, x, y(0.0625), z, 4, TNT)
            let c = [t.pos[0], t.pos[1] + 0.98f32 as f64 * 0.0625, t.pos[2]];       // getBbHeight() is the float 0.98F
            self.explode(Some(t.id), c, 4.0, Interaction::Destroy, t.owner);
            return;
        }
        let b = bb_of(t.pos, 0.98, 0.98);
        let (w, _) = crate::fluid::entity_push(&mut self.s, b, &mut t.vel, false, 0.014);
        t.in_water = w;
        if w { t.fall = 0.0; }                                                  // updateInWaterStateAndDoFluidPushing: resetFallDistance
        crate::fluid::entity_push(&mut self.s, b, &mut t.vel, true, 0.0023333333333333335);
        t.first = false;
        if let Some(x) = self.ents.tnt.iter_mut().find(|x| x.id == id) { *x = t; }
    }
    /// Entity.move without step-up for a box of the given size (PrimedTnt, arrows falling): the clipped move, the sideways motion zeroed on
    /// a collision, the vertical one on landing (Block.updateEntityAfterFallOn). Returns position, motion, ground.
    pub fn move_plain(&mut self, pos: [f64; 3], mut vel: [f64; 3], w: f32, h: f32) -> ([f64; 3], [f64; 3], bool) {
        let b = bb_of(pos, w, h);
        let q = [b[0] + vel[0].min(0.0), b[1] + vel[1].min(0.0), b[2] + vel[2].min(0.0), b[3] + vel[0].max(0.0), b[4] + vel[1].max(0.0), b[5] + vel[2].max(0.0)];
        let shapes: Vec<[f64; 6]> = super::colliders(&self.s, &q).into_iter().flatten().collect();
        let v2 = crate::physics::collide_with_shapes(vel, b, &shapes);
        let mut p = pos;
        if v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2] > 1.0E-7 { p = [pos[0] + v2[0], pos[1] + v2[1], pos[2] + v2[2]]; }
        let eq = |a: f64, b: f64| (b - a).abs() < 1.0E-5f32 as f64;
        if !eq(vel[0], v2[0]) { vel[0] = 0.0; }
        if !eq(vel[2], v2[2]) { vel[2] = 0.0; }
        let ground = vel[1] != v2[1] && vel[1] < 0.0;
        if vel[1] != v2[1] { vel[1] = 0.0; }
        (p, vel, ground)
    }
    /// Creeper.explodeCreeper: radius 3 (6 when powered), MOB interaction, then the creeper is gone.
    pub fn explode_creeper(&mut self, m: &mut Mob) {
        let f = if m.own.powered { 2.0 } else { 1.0 };
        m.dead = true;
        let inter = if self.rule("mobGriefing") { Interaction::DestroyWithDecay } else { Interaction::Keep };
        self.explode(Some(m.id), m.pos, 3.0 * f, inter, Some(m.id));
        m.removed = true;
    }
    /// Explosion.getSeenPercent: the share of a grid over the entity's box with a clear COLLIDER ray to the centre.
    pub(super) fn seen_percent(&self, c: [f64; 3], b: [f64; 6]) -> f32 {
        let d = 1.0 / ((b[3] - b[0]) * 2.0 + 1.0); let e = 1.0 / ((b[4] - b[1]) * 2.0 + 1.0); let f = 1.0 / ((b[5] - b[2]) * 2.0 + 1.0);
        let g = (1.0 - (1.0 / d).floor() * d) / 2.0; let h = (1.0 - (1.0 / f).floor() * f) / 2.0;
        if d < 0.0 || e < 0.0 || f < 0.0 { return 0.0; }
        let (mut i, mut j) = (0, 0);
        let mut k = 0.0; while k <= 1.0 { let mut l = 0.0; while l <= 1.0 { let mut m = 0.0; while m <= 1.0 {
            let n = b[0] + k * (b[3] - b[0]); let o = b[1] + l * (b[4] - b[1]); let p = b[2] + m * (b[5] - b[2]);
            if clip(&self.s, [n + g, o, p + h], c).is_none() { i += 1; }
            j += 1;
            m += f; } l += e; } k += d; }
        i as f32 / j as f32
    }
    /// Level.explode -> ServerLevel.explode: Explosion.explode, finalizeExplosion, the packets.
    /// BlockTags.RAILS at p.
    fn is_rail_at(&self, p: [i32; 3]) -> bool { self.s.blk(p[0], p[1], p[2]).map_or(false, |id| matches!(self.d.block(id).name.as_str(), "rail" | "powered_rail" | "detector_rail" | "activator_rail")) }
    pub fn explode(&mut self, source: Option<i32>, c: [f64; 3], radius: f32, inter: Interaction, owner: Option<i32>) -> Vec<[i32; 3]> {
        self.explode_with(source, c, radius, inter, owner, &super::boss::Calc::default())
    }
    /// Level.explode with an ExplosionDamageCalculator (the wither skull's resistance, the wind charges' SimpleExplosionDamageCalculator:
    /// mob/boss/mod.rs `Calc`).
    pub fn explode_with(&mut self, source: Option<i32>, c: [f64; 3], radius: f32, inter: Interaction, owner: Option<i32>, calc: &super::boss::Calc) -> Vec<[i32; 3]> {
        // Explosion.explode: GameEvent.EXPLODE from the source (mob/boss/vibration.rs)
        self.game_event_by(super::boss::vibration::Ge::Explode, c, source);
        if self.s.rt.random.traced() { crate::jrand::trace_line(format!("X {} {} {}", c[0], c[1], c[2])); }
        // explode(): the rays
        let mut set: std::collections::HashSet<[i32; 3]> = Default::default();
        let mut order: Vec<[i32; 3]> = vec![];
        for j in 0..16 { for k in 0..16 { for l in 0..16 {
            if !(j == 0 || j == 15 || k == 0 || k == 15 || l == 0 || l == 15) { continue; }
            let mut d = (j as f32 / 15.0 * 2.0 - 1.0) as f64; let mut e = (k as f32 / 15.0 * 2.0 - 1.0) as f64; let mut f = (l as f32 / 15.0 * 2.0 - 1.0) as f64;
            let g = (d * d + e * e + f * f).sqrt(); d /= g; e /= g; f /= g;
            let mut h = radius * (0.7 + self.s.rt.random.next_float() * 0.6);
            let (mut m, mut n, mut o) = (c[0], c[1], c[2]);
            while h > 0.0 {
                let p = [m.floor() as i32, n.floor() as i32, o.floor() as i32];
                if !(crate::tile::MINY..crate::tile::MINY + crate::tile::HEIGHT).contains(&p[1]) { break; }
                let id = self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air);
                let bf = *self.ents.table.get(id);
                // MinecartTNT (primed): a rail or a block under a rail resists 0 and does not explode (unit DT12)
                let rail = calc.primed_cart && (self.is_rail_at(p) || self.is_rail_at([p[0], p[1] + 1, p[2]]));
                if !(bf.air && bf.fluid == 0) {
                    let name = &self.d.block(id).name;
                    let r = self.ents.data.resist.get(name.as_str()).copied().unwrap_or(0.0);
                    let r = if bf.fluid != 0 { r.max(100.0) } else { r };
                    let r = if rail { 0.0 } else { calc.resistance(name, r) };
                    h -= (r + 0.3) * 0.3;
                }
                if h > 0.0 && !rail && set.insert(p) { order.push(p); }
                m += d * 0.3f32 as f64; n += e * 0.3f32 as f64; o += f * 0.3f32 as f64;
                h -= 0.22500001;
            }
        } } }
        // the entities within 2r
        let q = radius * 2.0;
        let bx = [(c[0] - q as f64 - 1.0).floor(), (c[1] - q as f64 - 1.0).floor(), (c[2] - q as f64 - 1.0).floor(), (c[0] + q as f64 + 1.0).floor(), (c[1] + q as f64 + 1.0).floor(), (c[2] + q as f64 + 1.0).floor()];
        let list = self.entities_in(bx, source);
        let tnt_list: Vec<(i32, [f64; 3])> = self.ents.tnt.iter().filter(|t| !t.removed && Some(t.id) != source && meets(&bb_of(t.pos, 0.98, 0.98), &bx)).map(|t| (t.id, t.pos)).collect();
        let indirect = owner.and_then(|o| self.liv(o));
        let ty = if indirect.map_or(false, |l| l.player.is_some()) { "player_explosion" } else { "explosion" };
        let src = Src { ty, attacker: owner, direct: source, pos: Some(c), direct_vel: None };
        let mut hits: Vec<(usize, [f64; 3])> = vec![];
        for l in list {
            let dist = ((l.pos[0] - c[0]).powi(2) + (l.pos[1] - c[1]).powi(2) + (l.pos[2] - c[2]).powi(2)).sqrt() / q as f64;
            if dist > 1.0 { continue; }
            let (mut w, mut x, mut y) = (l.pos[0] - c[0], l.eye_y() - c[1], l.pos[2] - c[2]);
            let z = (w * w + x * x + y * y).sqrt();
            if z == 0.0 { continue; }
            w /= z; x /= z; y /= z;
            let seen = self.seen_percent(c, l.bb()) as f64;
            let e = (1.0 - dist) * seen;
            let dmg = ((e * e + e) / 2.0 * 7.0 * q as f64 + 1.0) as f32;
            if calc.damages { match l.player { Some(pi) => { self.player_hurt(pi, dmg, src); } None => { self.hurt_mob_id(l.id, dmg, src); } } }
            let aa = (1.0 - dist) * self.seen_percent(c, l.bb()) as f64 * calc.knockback(self, &l) as f64;
            let kb = [w * aa, x * aa, y * aa];
            match l.player {
                Some(pi) => { let p = &self.players[pi]; if !(p.gm == 3 || p.gm == 1) { hits.push((pi, kb)); } }
                None => if let Some(o) = self.ents.get_mut(l.id) { let r = 1.0 - o.a.explosion_kb_res.value(); o.vel = [o.vel[0] + kb[0] * r, o.vel[1] + kb[1] * r, o.vel[2] + kb[2] * r]; o.impulse = true; },
            }
        }
        for (tid, tp) in tnt_list {
            let dist = ((tp[0] - c[0]).powi(2) + (tp[1] - c[1]).powi(2) + (tp[2] - c[2]).powi(2)).sqrt() / q as f64;
            if dist > 1.0 { continue; }
            let (mut w, mut x, mut y) = (tp[0] - c[0], tp[1] - c[1], tp[2] - c[2]);
            let z = (w * w + x * x + y * y).sqrt();
            if z == 0.0 { continue; }
            w /= z; x /= z; y /= z;
            let aa = (1.0 - dist) * self.seen_percent(c, bb_of(tp, 0.98, 0.98)) as f64;
            if let Some(t) = self.ents.tnt.iter_mut().find(|t| t.id == tid) { t.vel = [t.vel[0] + w * aa, t.vel[1] + x * aa, t.vel[2] + y * aa]; }
        }
        // item entities (getEntities takes them too): ItemEntity.hurt by getEntityDamageAmount, then the knockback (eye height 0.2125F)
        let items: Vec<(usize, [f64; 3])> = self.s.fl.items.iter().enumerate().filter(|(_, e)| e.n > 0 && meets(&crate::fluid::bbox(e.pos), &bx)).map(|(i, e)| (i, e.pos)).collect();
        for (i, ip) in items {
            let dist = ((ip[0] - c[0]).powi(2) + (ip[1] - c[1]).powi(2) + (ip[2] - c[2]).powi(2)).sqrt() / q as f64;
            if dist > 1.0 { continue; }
            let (mut w, mut x, mut y) = (ip[0] - c[0], ip[1] + 0.2125f32 as f64 - c[1], ip[2] - c[2]);
            let z = (w * w + x * x + y * y).sqrt();
            if z == 0.0 { continue; }
            w /= z; x /= z; y /= z;
            let b = crate::fluid::bbox(ip);
            let dmg = if calc.damages { let e = (1.0 - dist) * self.seen_percent(c, b) as f64; Some(((e * e + e) / 2.0 * 7.0 * q as f64 + 1.0) as f32) } else { None };
            let aa = (1.0 - dist) * self.seen_percent(c, b) as f64 * calc.kb.unwrap_or(1.0) as f64;
            crate::fluid::explosion_hit(&mut self.s, i, dmg, [w * aa, x * aa, y * aa]);
        }
        self.explode_vehicles(c, q, source, src, bx);
        if !self.ents.boss.dragon.crystals.is_empty() { self.explode_crystals(c, q, source, src, bx); }
        // toBlow.addAll(set): the HashSet<BlockPos>'s iteration order (Vec3i.hashCode spread by HashMap.hash into the final table size,
        // insertion order within a bucket), then finalizeExplosion(false)
        if self.s.rt.random.traced() { crate::jrand::trace_line(format!("B {}", order.len())); }
        let mut cap = 16usize; while order.len() > cap * 3 / 4 { cap *= 2; }
        let bucket = |p: &[i32; 3]| { let h = (p[1].wrapping_add(p[2].wrapping_mul(31))).wrapping_mul(31).wrapping_add(p[0]); ((h ^ ((h as u32) >> 16) as i32) as u32 as usize) & (cap - 1) };
        let mut idx: Vec<(usize, usize, [i32; 3])> = order.iter().enumerate().map(|(i, p)| (bucket(p), i, *p)).collect();
        idx.sort();
        let mut blow: Vec<[i32; 3]> = idx.into_iter().map(|e| e.2).collect();
        if inter == Interaction::Trigger {
            // finalizeExplosion: the cells shuffled, then each block's onExplosionHit under TRIGGER_BLOCK (mob/boss/wind.rs)
            crate::jrand::shuffle(&mut blow, &mut self.s.rt.random);
            let trig = calc.can_trigger(self);
            for &p in &blow { self.wind_explosion_hit(p, trig); }
        } else if inter != Interaction::Keep {
            crate::jrand::shuffle(&mut blow, &mut self.s.rt.random);
            let mut drops: Vec<(super::super::items::Item, [i32; 3])> = vec![];
            for &p in &blow {
                let id = self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air);
                let name = self.d.block(id).name.clone();
                if self.ents.table.get(id).air { continue; }
                if name == "tnt" {
                    crate::redstone::level_set(&mut self.s, p, self.d.air, 3);
                    // TntBlock.wasExploded: a primed TNT with a fuse of nextInt(20) + 10
                    let t = self.prime_tnt(p, owner, None);
                    let f = self.s.rt.random.next_int_b(80 / 4) + 80 / 8;
                    if let Some(x) = self.ents.tnt.iter_mut().find(|x| x.id == t) { x.fuse = f; }
                    continue;
                }
                // onExplosionHit: the block's loot table (serve/loot.rs) with the empty tool, the block entity, the direct source and, under
                // DESTROY_WITH_DECAY, the radius; addOrAppendStack merges up to 16 into an earlier stack of the same item
                let shulker = name.ends_with("shulker_box");
                let mut items = self.drop_be(p);
                let be = if shulker { Some((items.drain(..).enumerate().filter_map(|(k, s)| s.map(|it| (k as u8, it))).collect(), None)) } else { None };
                let this = source.and_then(|s| self.loot_ent(s));
                // spawnAfterBreak before the drops: an infested block's silverfish (cave.rs)
                self.cave_after_break(p, &name, &None);
                let got = self.block_loot(p, id, Some(super::super::items::Item::new("air", 0)), this, if inter == Interaction::DestroyWithDecay { Some(radius) } else { None }, be);
                if self.rule("doTileDrops") {
                    for it in got {
                        let mut n = it.n;
                        for e in drops.iter_mut() { if e.0.same(&it) && e.0.n < 16 { let t = (e.0.n + n).min(16); n -= t - e.0.n; e.0.n = t; if n == 0 { break; } } }
                        if n > 0 { drops.push((it.with(n), p)); }
                    }
                }
                crate::redstone::level_set(&mut self.s, p, self.d.air, 3);
                // setBlock -> onRemove: a container spills through Containers.dropContentsOnDestroy (dropItemStack)
                match super::super::containers::container_of(&name) { Some((_, n)) if !shulker => self.drop_contents(p, items, n), _ => for it in items.into_iter().flatten() { self.pop(p, it); } }
            }
            for (it, p) in drops { self.pop(p, it); }
        } else { blow.clear(); }
        // ServerLevel.explode: the packet to every player within 64 blocks, with its knockback
        for pi in 0..self.players.len() {
            let pp = self.players[pi].pos;
            if (pp[0] - c[0]).powi(2) + (pp[1] - c[1]).powi(2) + (pp[2] - c[2]).powi(2) < 4096.0 {
                let kb = hits.iter().find(|h| h.0 == pi).map(|h| h.1).unwrap_or([0.0; 3]);
                self.ents.ev.push(super::track::Ev::Explode(pi, c, radius, blow.clone(), kb, inter));
            }
        }
        let _ = Kind::Creeper;
        blow
    }
}
