//! Experience as vanilla 1.21.1 runs it (unit U1): ExperienceOrb (the constructor's random yaw and motion, tick: water drift or gravity
//! 0.03, the lava hop, moveTowardsClosestSpace out of a block, the scan every 20 ticks for the nearest player within 8 and the orbs it merges
//! with (ids 40 apart, same value: the count field), the pull towards the player, Entity.move, friction and the -0.9 bounce, despawn at
//! age 6000, hurt's 5 health), ExperienceOrb.award (getExperienceValue's split, tryMergeToExisting's level draw, a fresh orb otherwise),
//! playerTouch (the 2-tick takeXpDelay, the collect animation, Mending's repair of 2 durability per point through
//! EnchantmentHelper.getRandomItemWith, the rest as points), Player.giveExperiencePoints / giveExperienceLevels / getXpNeededForNextLevel,
//! ServerPlayer's set_experience packet when the total changed, LivingEntity.dropExperience with Mob.getBaseExperienceReward (xpReward 5
//! for monsters, a baby zombie's x 2.5, 1 to 3 more per equipped item that may drop, Animal's 1 + level nextInt(3)), and the ores'
//! DropExperienceBlock / RedStoneOreBlock experience when mined (Block.popExperience).
use super::{bb_of, colliders, Mob, Server, Src};
use crate::jrand::JRandom;
use crate::json::J;

/// An experience orb (0.5 x 0.5).
#[derive(Clone, Debug)]
pub struct Orb {
    pub id: i32, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub value: i32, pub count: i32, pub age: i32, pub health: i32,
    pub following: Option<i32>, pub rng: JRandom, pub tick_count: i32, pub ground: bool, pub removed: bool, pub first: bool,
}
/// A player's experience (Player.experienceLevel, experienceProgress, totalExperience, takeXpDelay, the score; ServerPlayer.lastSentExp).
#[derive(Clone, Copy, Debug)]
pub struct PXp { pub level: i32, pub progress: f32, pub total: i32, pub take_delay: i32, pub score: i32, pub last_sent: i32 }
impl Default for PXp { fn default() -> PXp { PXp { level: 0, progress: 0.0, total: 0, take_delay: 0, score: 0, last_sent: -99999999 } } }
impl PXp {
    /// Player.getXpNeededForNextLevel.
    pub fn needed(&self) -> i32 { if self.level >= 30 { 112 + (self.level - 30) * 9 } else if self.level >= 15 { 37 + (self.level - 15) * 5 } else { 7 + self.level * 2 } }
    /// Player.giveExperienceLevels: the level (0 at the floor; progress and total reset there).
    pub fn give_levels(&mut self, i: i32) {
        self.level += i;
        if self.level < 0 { self.level = 0; self.progress = 0.0; self.total = 0; }
        self.last_sent = -1;
    }
    /// Player.giveExperiencePoints.
    pub fn give_points(&mut self, i: i32) {
        self.score += i;
        self.progress += i as f32 / self.needed() as f32;
        self.total = (self.total as i64 + i as i64).clamp(0, i32::MAX as i64) as i32;
        while self.progress < 0.0 {
            let f = self.progress * self.needed() as f32;
            if self.level > 0 { self.give_levels(-1); self.progress = 1.0 + f / self.needed() as f32; } else { self.give_levels(-1); self.progress = 0.0; }
        }
        while self.progress >= 1.0 {
            self.progress = (self.progress - 1.0) * self.needed() as f32;
            self.give_levels(1);
            self.progress /= self.needed() as f32;
        }
    }
}
/// ExperienceOrb.getExperienceValue: the largest orb size not above `i`.
pub fn orb_value(i: i32) -> i32 {
    for v in [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3] { if i >= v { return v; } }
    1
}
/// ExperienceOrb.getIcon (the client's size, from the value).
pub fn orb_icon(v: i32) -> i32 {
    let t = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3];
    t.iter().position(|&x| v >= x).map_or(0, |k| 10 - k as i32)
}
/// The experience a mined block drops (DropExperienceBlock's IntProvider, RedStoneOreBlock's UniformInt(1, 5), the sculk blocks'): (min, max).
pub fn block_xp(name: &str) -> Option<(i32, i32)> {
    let n = name.trim_start_matches("deepslate_");
    Some(match n {
        "coal_ore" => (0, 2), "diamond_ore" | "emerald_ore" => (3, 7), "lapis_ore" | "nether_quartz_ore" => (2, 5), "redstone_ore" => (1, 5),
        "nether_gold_ore" => (0, 1), "sculk" => (1, 1), "sculk_catalyst" | "sculk_sensor" | "calibrated_sculk_sensor" | "sculk_shrieker" => (5, 5),
        _ => return None,
    })
}

impl Server {
    pub fn pxp(&mut self, pi: usize) -> &mut PXp { let eid = self.players[pi].eid; self.ents.thrown.xp.entry(eid).or_default() }
    /// ExperienceOrb.award(level, pos, amount).
    pub fn award_xp(&mut self, pos: [f64; 3], mut i: i32) {
        while i > 0 {
            let j = orb_value(i);
            i -= j;
            if !self.merge_to_existing(pos, j) { self.add_orb(pos, j); }
        }
    }
    /// ExperienceOrb.tryMergeToExisting: the level's nextInt(40), then the first orb in the 1-wide box around the position whose id is that
    /// many apart (mod 40) with the same value takes one more count and its age goes back to 0.
    fn merge_to_existing(&mut self, pos: [f64; 3], v: i32) -> bool {
        let b = [pos[0] - 0.5, pos[1] - 0.5, pos[2] - 0.5, pos[0] + 0.5, pos[1] + 0.5, pos[2] + 0.5];
        let j = self.s.rt.random.next_int_b(40);
        let o = self.ents.thrown.orbs.iter_mut().find(|o| !o.removed && super::meets(&bb_of(o.pos, 0.5, 0.5), &b) && (o.id - j) % 40 == 0 && o.value == v);
        match o { Some(o) => { o.count += 1; o.age = 0; true } None => false }
    }
    /// new ExperienceOrb(level, x, y, z, value) + addFreshEntity.
    pub fn add_orb(&mut self, pos: [f64; 3], value: i32) -> i32 {
        let id = self.alloc_eid();
        let mut rng = self.s.rt.item_rng();                                    // orbs share the items' counter (the DT mod's third)
        let yaw = (rng.next_double() * 360.0) as f32;
        let vel = [(rng.next_double() * 0.2f32 as f64 - 0.1f32 as f64) * 2.0, rng.next_double() * 0.2 * 2.0, (rng.next_double() * 0.2f32 as f64 - 0.1f32 as f64) * 2.0];
        self.ents.thrown.orbs.push(Orb { id, pos, vel, yaw, value, count: 1, age: 0, health: 5, following: None, rng, tick_count: 0, ground: false, removed: false, first: true });
        self.ents.order.push(super::Ent::Thrown(id));
        id
    }
    /// ExperienceOrb.tick (Entity.tick first: the fluids of baseTick).
    pub fn orb_tick(&mut self, id: i32) {
        let Some(i) = self.ents.thrown.orbs.iter().position(|o| o.id == id) else { return };
        let mut o = self.ents.thrown.orbs[i].clone();
        if o.removed { return; }
        o.tick_count += 1;
        let b = bb_of(o.pos, 0.5, 0.5);
        let (w, _) = crate::fluid::entity_push(&mut self.s, b, &mut o.vel, false, 0.014);
        if w { o.first = false; }
        crate::fluid::entity_push(&mut self.s, b, &mut o.vel, true, 0.0023333333333333335);
        o.first = false;
        // isEyeInFluid(WATER): the eye at 0.425 of its height
        let ey = o.pos[1] + 0.425f32 as f64 - 0.11111111f32 as f64;
        let ec = [o.pos[0].floor() as i32, ey.floor() as i32, o.pos[2].floor() as i32];
        let h = crate::fluid::fluid_height(&mut self.s, ec, false);
        if h > 0.0 && ec[1] as f64 + h > ey { o.vel = [o.vel[0] * 0.99f32 as f64, (o.vel[1] + 5.0E-4f32 as f64).min(0.06f32 as f64), o.vel[2] * 0.99f32 as f64]; }
        else { o.vel[1] -= 0.03; }
        let c = [o.pos[0].floor() as i32, o.pos[1].floor() as i32, o.pos[2].floor() as i32];
        if self.s.name(c[0], c[1], c[2]) == "lava" {
            let (a, b2, c2, d) = (o.rng.next_float(), o.rng.next_float(), o.rng.next_float(), o.rng.next_float());
            o.vel = [((a - b2) * 0.2) as f64, 0.2f32 as f64, ((c2 - d) * 0.2) as f64];
        }
        if super::collides(&self.s, &bb_of(o.pos, 0.5, 0.5)) { self.closest_space(&mut o); }
        if o.tick_count % 20 == 1 { self.orb_scan(&mut o); }
        if let Some(f) = o.following { if !self.players.iter().any(|p| p.eid == f && p.gm != 3 && !p.dead && p.hp > 0.0) { o.following = None; } }
        if let Some(pi) = o.following.and_then(|f| self.players.iter().position(|p| p.eid == f)) {
            let p = &self.players[pi];
            let eye = if p.sneak { super::super::players::EYE_SNEAK } else { super::super::players::EYE };
            let v = [p.pos[0] - o.pos[0], p.pos[1] + eye / 2.0 - o.pos[1], p.pos[2] - o.pos[2]];
            let d = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            if d < 64.0 {
                let e = 1.0 - d.sqrt() / 8.0;
                let l = d.sqrt();
                let n = if l < 1.0E-4 { [0.0; 3] } else { [v[0] / l, v[1] / l, v[2] / l] };
                for k in 0..3 { o.vel[k] += n[k] * (e * e * 0.1); }
            }
        }
        let mv = o.vel;
        self.orb_move(&mut o, mv);
        let mut f = 0.98f32;
        if o.ground { let below = [o.pos[0].floor() as i32, (o.pos[1] - 0.999999f32 as f64).floor() as i32, o.pos[2].floor() as i32]; f = self.bf(below).friction * 0.98; }
        o.vel = [o.vel[0] * f as f64, o.vel[1] * 0.98, o.vel[2] * f as f64];
        if o.ground { o.vel[1] *= -0.9; }
        o.age += 1;
        if o.age >= 6000 { o.removed = true; }
        if let Some(i) = self.ents.thrown.orbs.iter().position(|x| x.id == id) { self.ents.thrown.orbs[i] = o; }
    }
    /// Entity.moveTowardsClosestSpace: the nearest open side (north, south, west, east, up; up by default), pushed out at 0.1 - 0.3.
    fn closest_space(&mut self, o: &mut Orb) {
        let (d, e, f) = (o.pos[0], (o.pos[1] + o.pos[1] + 0.5) / 2.0, o.pos[2]);
        let bp = [d.floor() as i32, e.floor() as i32, f.floor() as i32];
        let v = [d - bp[0] as f64, e - bp[1] as f64, f - bp[2] as f64];
        // (axis, step)
        let mut dir = (1usize, 1.0f64);
        let mut g = f64::MAX;
        for (ax, st, off) in [(2usize, -1.0, [0, 0, -1]), (2, 1.0, [0, 0, 1]), (0, -1.0, [-1, 0, 0]), (0, 1.0, [1, 0, 0]), (1, 1.0, [0, 1, 0])] {
            if self.bf([bp[0] + off[0], bp[1] + off[1], bp[2] + off[2]]).full { continue; }
            let h = v[ax];
            let i = if st > 0.0 { 1.0 - h } else { h };
            if i < g { g = i; dir = (ax, st); }
        }
        let j = o.rng.next_float() * 0.2 + 0.1;
        let w = [o.vel[0] * 0.75, o.vel[1] * 0.75, o.vel[2] * 0.75];
        let mut nv = w; nv[dir.0] = dir.1 * j as f64;
        o.vel = nv;
    }
    /// ExperienceOrb.scanForEntities: the nearest non-spectator player within 8 (kept while within 8), then merging the orbs in the box + 0.5.
    fn orb_scan(&mut self, o: &mut Orb) {
        let far = o.following.and_then(|f| self.players.iter().find(|p| p.eid == f)).map_or(true, |p| super::dist2(p.pos, o.pos) > 64.0);
        if far {
            let mut best: Option<(f64, i32)> = None;
            for p in &self.players { if p.gm == 3 { continue; } let d = super::dist2(p.pos, o.pos); if d < 64.0 && best.map_or(true, |b| d < b.0) { best = Some((d, p.eid)); } }
            o.following = best.map(|b| b.1);
        }
        let b = bb_of(o.pos, 0.5, 0.5); let b = [b[0] - 0.5, b[1] - 0.5, b[2] - 0.5, b[3] + 0.5, b[4] + 0.5, b[5] + 0.5];
        for x in self.ents.thrown.orbs.iter_mut() {
            if x.id == o.id || x.removed || !super::meets(&bb_of(x.pos, 0.5, 0.5), &b) || (x.id - o.id) % 40 != 0 || x.value != o.value { continue; }
            o.count += x.count; o.age = o.age.min(x.age); x.removed = true;
        }
    }
    /// Entity.move for an orb: the block collisions, the ground, the stopped axes (no step-up, no sound).
    fn orb_move(&mut self, o: &mut Orb, v: [f64; 3]) {
        let b = bb_of(o.pos, 0.5, 0.5);
        let q = [b[0] + v[0].min(0.0), b[1] + v[1].min(0.0), b[2] + v[2].min(0.0), b[3] + v[0].max(0.0), b[4] + v[1].max(0.0), b[5] + v[2].max(0.0)];
        let shapes: Vec<[f64; 6]> = colliders(&self.s, &q).into_iter().flatten().collect();
        let v2 = if v == [0.0; 3] { v } else { crate::physics::collide_with_shapes(v, b, &shapes) };
        if v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2] > 1.0E-7 { o.pos = [o.pos[0] + v2[0], o.pos[1] + v2[1], o.pos[2] + v2[2]]; }
        let eq = |a: f64, b: f64| (b - a).abs() < 1.0E-5f32 as f64;
        let (hx, hz) = (!eq(v[0], v2[0]), !eq(v[2], v2[2]));
        o.ground = v[1] != v2[1] && v[1] < 0.0;
        // Entity.checkFallDamage: the fall distance (saved: serve/dt10.rs)
        { let f = self.keys.orb_fall.entry(o.id).or_insert(0.0); if o.ground { *f = 0.0; } else if v2[1] < 0.0 { *f -= v2[1] as f32; } }
        if hx { o.vel[0] = 0.0; } if hz { o.vel[2] = 0.0; }
        if v[1] != v2[1] {
            let c = [o.pos[0].floor() as i32, (o.pos[1] - 0.2f32 as f64).floor() as i32, o.pos[2].floor() as i32];
            if self.s.name(c[0], c[1], c[2]) == "slime_block" && o.vel[1] < 0.0 { o.vel[1] = -o.vel[1] * 0.8; } else { o.vel[1] = 0.0; }
        }
    }
    /// ExperienceOrb.hurt: health down by the damage, gone at 0 (fire and explosions are what reach an orb).
    pub fn orb_hurt(&mut self, id: i32, f: f32) {
        if let Some(o) = self.ents.thrown.orbs.iter_mut().find(|o| o.id == id && !o.removed) { o.health = (o.health as f32 - f) as i32; if o.health <= 0 { o.removed = true; } }
    }

    // ---- players ----
    /// Player.tick's takeXpDelay, Player.aiStep's touch of one random orb in the box inflated (1, 0.5, 1) (the player's random: a random of
    /// the store here), ServerPlayer.doTick's set_experience when the total changed. A dead player's experience is gone (no keepInventory).
    pub fn xp_player_tick(&mut self, pi: usize) {
        if self.players[pi].dead { let x = self.pxp(pi); let s = x.last_sent; *x = PXp { last_sent: s, ..PXp::default() }; return; }
        { let x = self.pxp(pi); if x.take_delay > 0 { x.take_delay -= 1; } }
        if self.players[pi].gm != 3 && self.players[pi].hp > 0.0 {
            let p = &self.players[pi];
            let b = bb_of(p.pos, 0.6, p.height() as f32);
            let b = [b[0] - 1.0, b[1] - 0.5, b[2] - 1.0, b[3] + 1.0, b[4] + 0.5, b[5] + 1.0];
            let near: Vec<i32> = self.ents.thrown.orbs.iter().filter(|o| !o.removed && super::meets(&bb_of(o.pos, 0.5, 0.5), &b)).map(|o| o.id).collect();
            if !near.is_empty() { let k = self.ents.thrown.player_rng.next_int_b(near.len() as i32) as usize; self.orb_touch(pi, near[k]); }
        }
        let x = *self.pxp(pi);
        if x.total != x.last_sent {
            self.pxp(pi).last_sent = x.total;
            self.send(pi, "experience", J::o(vec![("experienceBar", J::n(x.progress as f64)), ("level", J::n(x.level)), ("totalExperience", J::n(x.total))]));
        }
    }
    /// ExperienceOrb.playerTouch.
    fn orb_touch(&mut self, pi: usize, id: i32) {
        if self.pxp(pi).take_delay != 0 { return; }
        self.pxp(pi).take_delay = 2;
        let eid = self.players[pi].eid;
        for v in 0..self.players.len() { if self.players[v].eid == eid || self.players[v].tracking.contains(&id) { self.send(v, "collect", J::o(vec![("collectedEntityId", J::n(id)), ("collectorEntityId", J::n(eid)), ("pickupItemCount", J::n(1))])); } }
        let Some(value) = self.ents.thrown.orbs.iter().find(|o| o.id == id).map(|o| o.value) else { return };
        let i = self.repair_with_xp(pi, value);
        if i > 0 { self.pxp(pi).give_points(i); }
        if let Some(o) = self.ents.thrown.orbs.iter_mut().find(|o| o.id == id) { o.count -= 1; if o.count == 0 { o.removed = true; } }
    }
    /// ExperienceOrb.repairPlayerItems: a random damaged Mending item among the equipment (main hand, off hand, feet, legs, chest, head)
    /// repairs 2 durability per point; what is left over goes on to the next item.
    fn repair_with_xp(&mut self, pi: usize, i: i32) -> i32 {
        let held = 36 + self.players[pi].held.min(8);
        let slots = [held, 45, 8, 7, 6, 5];
        let cand: Vec<usize> = slots.iter().copied().filter(|&s| self.players[pi].inv[s].as_ref().map_or(false, |it| it.level("mending") > 0 && it.c.damage > 0)).collect();
        if cand.is_empty() { return i; }
        let s = cand[self.ents.thrown.player_rng.next_int_b(cand.len() as i32) as usize];
        let Some(it) = self.players[pi].inv[s].as_mut() else { return i };
        let j = i * 2;
        let k = j.min(it.c.damage as i32);
        it.c.damage -= k as u32;
        if k > 0 { let l = i - k * i / j; if l > 0 { return self.repair_with_xp(pi, l); } }
        0
    }

    // ---- where experience comes from ----
    /// LivingEntity.dropExperience: when a player hurt it within 100 ticks, it drops experience (monsters always, others not as babies) and
    /// doMobLoot is on: ExperienceOrb.award at its position with getExperienceReward.
    pub fn drop_experience(&mut self, m: &mut Mob, _src: &Src) {
        // wasExperienceConsumed: a sculk catalyst took it (mob/sculk.rs)
        if self.experience_consumed(m.id) { return; }
        // Tadpole.shouldDropExperience: never (mob/amphib/)
        let drops = (m.kind.monster() || !m.baby) && m.kind != super::Kind::Tadpole;
        if !(m.hurt_by_player_time > 0 && drops && self.rule("doMobLoot")) { return; }
        let n = self.mob_xp_reward(m);
        self.award_xp(m.pos, n);
    }
    /// Mob.getBaseExperienceReward with the types' own (Zombie's baby x 2.5, Animal's 1 + nextInt(3) on the level's random).
    pub fn mob_xp_reward(&mut self, m: &mut Mob) -> i32 {
        if m.kind.animal() && !m.kind.monster() { return 1 + self.s.rt.random.next_int_b(3); }
        // WaterAnimal.getBaseExperienceReward (mob/water/)
        if super::water::water_animal(m.kind) { return 1 + self.s.rt.random.next_int_b(3); }
        let mut x = super::illager::xp_reward(m.kind).unwrap_or(if m.kind.monster() { 5 } else { 0 });
        if let Some(v) = super::cave::xp_reward(m) { x = v; }
        if let Some(v) = super::nether::xp_reward(m) { x = v; }
        if let Some(v) = super::boss::xp_reward(m.kind) { x = v; }
        if super::water::guardian(m.kind) { x = 10; }
        if super::undead::zombie_like(m.kind) && m.baby { x = (x as f64 * 2.5) as i32; }
        if x <= 0 { return x; }
        let mut i = x;
        for s in [2usize, 3, 4, 5, 0, 1] { if m.equip[s].is_some() && m.drop_chance[s] <= 1.0 { i += 1 + m.rng.next_int_b(3); } }
        i
    }
    /// DropExperienceBlock.spawnAfterBreak (and RedStoneOreBlock's): the IntProvider sampled on the level's random, then Block.popExperience
    /// at the cell's centre when doTileDrops is on. Silk Touch zeroes the amount (EnchantmentHelper.processBlockExperience) after the draw.
    pub fn block_experience(&mut self, c: [i32; 3], name: &str, tool: &Option<super::super::items::Item>) {
        let Some((a, b)) = block_xp(name) else { return };
        let mut i = if a == b { a } else { self.s.rt.random.next_int_b(b - a + 1) + a };
        if tool.as_ref().map_or(false, |t| t.level("silk_touch") > 0) { i = 0; }
        if i > 0 && self.rule("doTileDrops") { self.award_xp([c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5], i); }
    }
    /// The orbs that trading left on villagers (Villager.rewardTradeXp: a new orb at the villager, 0.5 up).
    pub fn trade_orbs(&mut self) {
        let mut out = vec![];
        for m in self.ents.mobs.iter_mut().flatten() { if let Some(v) = m.vil.as_mut() { for n in v.orbs.drain(..) { out.push(([m.pos[0], m.pos[1] + 0.5, m.pos[2]], n)); } } }
        for (p, n) in out { self.add_orb(p, n); }
    }
}
