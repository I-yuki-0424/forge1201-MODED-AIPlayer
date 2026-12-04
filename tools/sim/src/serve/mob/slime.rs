//! Slime and MagmaCube of vanilla 1.21.1 (unit U3): setSize (ID_SIZE, the dimensions scaled by the size, max health size², speed
//! 0.2 + 0.1 x size, attack damage size, xpReward size; MagmaCube's armour 3 x size), finalizeSpawn's size roll (1, 2 or 4 on the level's
//! random, one step up with the special multiplier), the goals (SlimeFloatGoal, SlimeAttackGoal with growTiredTimer, SlimeRandomDirectionGoal,
//! SlimeKeepOnJumpingGoal; the targets: players within 4 up or down, iron golems), SlimeMoveControl (the hop: jumpDelay of nextInt(20) + 10,
//! x 4 for magma cubes, a third while attacking), jumpFromGround (MagmaCube + size x 0.1) and MagmaCube's jump in lava, tick's landing (the
//! particle draws and the squish sound), dealDamage on a player's touch and an iron golem's push (isWithinMeleeAttackRange, the line of
//! sight; MagmaCube + 2 and at every size), remove's split into 2-4 halves, checkSlimeSpawnRules (the swamp rule with the moon brightness,
//! the slime chunk from WorldgenRandom.seedSlimeChunk with the world seed and 987234911 below y 40), and the oozing effect's slimes.
//! Slime is not a Monster: no Monster.aiStep, no ambient sound (Mob.getAmbientSound is null), Mob.checkSpawnRules is true.
use super::cave::slime_like;
use super::{Kind, Liv, Mob, Server, Src};
use crate::jrand::JRandom;

/// Slime.setSize(i, resetHealth).
pub fn set_size(m: &mut Mob, i: i32, reset: bool) {
    let j = i.clamp(1, 127);
    m.cave.get_or_insert_with(Box::default).size = j;
    m.dirty.own = true;
    // refreshDimensions keeping the position: EntityDimensions.scale(size)
    let (w, h, eye) = m.kind.dims();
    m.w = w * j as f32; m.h = h * j as f32; m.eye = eye * j as f32;
    m.a.max_health.base = (j * j) as f64;
    m.a.speed.base = (0.2f32 + 0.1f32 * j as f32) as f64;
    m.a.damage.base = j as f64;
    if m.kind == Kind::MagmaCube { m.a.armor.base = (j * 3) as f64; }
    if reset { let v = m.max_hp(); m.set_hp(v); }
    if m.hp > m.max_hp() { let v = m.max_hp(); m.set_hp(v); }
}
pub fn size(m: &Mob) -> i32 { m.cave.as_ref().map_or(1, |c| c.size) }
/// Slime.isDealsDamage (!isTiny) / MagmaCube's (always).
pub fn deals_damage(m: &Mob) -> bool { m.kind == Kind::MagmaCube || size(m) > 1 }
/// Slime.getJumpDelay (MagmaCube x 4).
fn jump_delay(m: &mut Mob) -> i32 { let d = m.rng.next_int_b(20) + 10; if m.kind == Kind::MagmaCube { d * 4 } else { d } }
/// Slime.getSoundPitch's two draws.
fn sound_pitch(m: &mut Mob) { let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
/// Slime.tick after super.tick: the landing (particles' two floats each, the squish sound's two), wasOnGround, decreaseSquish.
pub fn tick_post(m: &mut Mob) {
    let ground = m.ground;
    let was = m.cave.as_ref().map_or(false, |c| c.was_ground);
    if ground && !was {
        let f = m.w * 2.0;
        let mut i = 0;
        while (i as f32) < f * 16.0 { let _ = m.rng.next_float(); let _ = m.rng.next_float(); i += 1; }
        sound_pitch(m);
        m.cave.get_or_insert_with(Box::default).target_squish = -0.5;
    } else if !ground && was { m.cave.get_or_insert_with(Box::default).target_squish = 1.0; }
    let c = m.cave.get_or_insert_with(Box::default);
    c.was_ground = ground;
    c.target_squish *= if m.kind == Kind::MagmaCube { 0.9 } else { 0.6 };
}
/// SlimeMoveControl.tick. True: it is a slime.
pub fn move_control(m: &mut Mob) -> bool {
    if !slime_like(m.kind) { return false; }
    let yr = m.cave.as_ref().map_or(0.0, |c| c.mv_yrot);
    m.yaw = super::cave::rotlerp(m.yaw, yr, 90.0);
    m.head = m.yaw; m.body = m.yaw;
    if m.mv.op != 1 { m.zza = 0.0; return true; }
    m.mv.op = 0;
    // Mob.setSpeed also sets zza
    let sp = (m.mv.speed * m.a.speed.value()) as f32;
    if m.ground {
        m.speed = sp; m.zza = sp;
        let d = m.cave.as_ref().map_or(0, |c| c.jump_delay);
        if let Some(c) = m.cave.as_mut() { c.jump_delay = d - 1; }
        if d <= 0 {
            let mut nd = jump_delay(m);
            if m.cave.as_ref().map_or(false, |c| c.mv_aggr) { nd /= 3; }
            if let Some(c) = m.cave.as_mut() { c.jump_delay = nd; }
            m.jump_ctl = true;
            // doPlayJumpSound: size > 0; the volume draws nothing, getSoundPitch two
            sound_pitch(m);
        } else { m.xxa = 0.0; m.zza = 0.0; m.speed = 0.0; }
    } else { m.speed = sp; m.zza = sp; }
    true
}
/// The slimes' jumpFromGround: the jump power (MagmaCube + size x 0.1), no threshold. None for other kinds.
pub fn jump_power(m: &Mob, base: f32) -> Option<f32> {
    match m.kind { Kind::Slime => Some(base), Kind::MagmaCube => Some(base + size(m) as f32 * 0.1), _ => None }
}
/// WorldgenRandom.seedSlimeChunk(x, z, seed, 987234911).nextInt(10) == 0.
pub fn slime_chunk(x: i32, z: i32, seed: i64) -> bool {
    let a = x.wrapping_mul(x).wrapping_mul(4987142) as i64;
    let b = x.wrapping_mul(5947611) as i64;
    let c = (z.wrapping_mul(z) as i64).wrapping_mul(4392871);
    let d = z.wrapping_mul(389711) as i64;
    let s = seed.wrapping_add(a).wrapping_add(b).wrapping_add(c).wrapping_add(d) ^ 987234911i64;
    JRandom::new(s).next_int_b(10) == 0
}
/// Slime.checkSlimeSpawnRules.
pub fn spawn_rules(srv: &mut Server, p: [i32; 3], reason: &str) -> bool {
    let below = super::cave::valid_spawn_below(srv, Kind::Slime, p);
    if matches!(reason, "spawner" | "trial_spawner") { return below; }
    if srv.difficulty == 0 { return false; }
    let biome = srv.ents.biomes.at(p).to_string();
    if (biome == "swamp" || biome == "mangrove_swamp") && p[1] > 50 && p[1] < 70 {
        const MOON: [f32; 8] = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];
        let moon = MOON[(srv.day / 24000).rem_euclid(8) as usize];
        if srv.s.rt.random.next_float() < 0.5 && srv.s.rt.random.next_float() < moon {
            srv.s.rt.day = srv.day;
            let l = crate::ticking::local_brightness(&mut srv.s, p);
            if l <= srv.s.rt.random.next_int_b(8) { return below; }
        }
    }
    let seed = srv.saved.seqs.world_seed;
    let bl = slime_chunk(p[0] >> 4, p[2] >> 4, seed);
    if srv.s.rt.random.next_int_b(10) == 0 && bl && p[1] < 40 { return below; }
    false
}

impl Server {
    /// Slime.dealDamage: alive, within melee range and in line of sight (LivingEntity.hasLineOfSight), the attack damage (MagmaCube + 2) as
    /// mob_attack; on a hit the attack sound's pitch (two draws).
    pub fn slime_deal_damage(&mut self, s: &mut Mob, t: &Liv) {
        if !s.alive() || !s.in_melee_range(t) { return; }
        let a = [s.pos[0], s.eye_y(), s.pos[2]]; let b = [t.pos[0], t.eye_y(), t.pos[2]];
        if super::dist2(a, b).sqrt() > 128.0 || super::clip(&self.s, a, b).is_some() { return; }
        let f = s.a.damage.value() as f32 + if s.kind == Kind::MagmaCube { 2.0 } else { 0.0 };
        let src = Src { ty: "mob_attack", attacker: Some(s.id), direct: Some(s.id), pos: Some(s.pos), direct_vel: None };
        let hit = match t.player { Some(pi) => self.player_hurt(pi, f, src), None => self.hurt_mob_id(t.id, f, src) };
        if hit { let _ = s.rng.next_float(); let _ = s.rng.next_float(); }
    }
    /// Slime.remove for a dead slime above size 1: 2-4 slimes of half the size at the quarter corners, 0.5 up, with a random yaw.
    pub fn slime_split(&mut self, m: &mut Mob) {
        let i = size(m);
        if i <= 1 || m.hp > 0.0 { return; }
        let g = m.w / 2.0;
        let j = i / 2;
        let k = 2 + m.rng.next_int_b(3);
        for l in 0..k {
            let h = ((l % 2) as f32 - 0.5) * g;
            let n = ((l / 2) as f32 - 0.5) * g;
            let mut c = self.new_mob(m.kind, m.pos, 0.0);
            if m.persistent { c.persistent = true; }
            set_size(&mut c, j, true);
            let yaw = m.rng.next_float() * 360.0;
            c.pos = [m.pos[0] + h as f64, m.pos[1] + 0.5, m.pos[2] + n as f64]; c.old = c.pos;
            c.yaw = yaw; c.yaw_o = yaw; c.head = yaw; c.head_o = yaw; c.body = yaw; c.body_o = yaw;
            self.add_mob(c);
        }
    }
    /// OozingMobEffect.onMobRemoved (KILLED): 2 slimes of size 2 at the body (0.5 up), fewer when maxEntityCramming slimes are already within
    /// 2 of its box; each with the level's random yaw.
    pub fn oozing_slimes(&mut self, m: &mut Mob) {
        let j = 2;
        let k: i32 = self.rules.get("maxEntityCramming").and_then(|v| v.parse().ok()).unwrap_or(24);
        let l = if k < 1 { j } else {
            let b = m.bb();
            let near = self.entities_in([b[0] - 2.0, b[1] - 2.0, b[2] - 2.0, b[3] + 2.0, b[4] + 2.0, b[5] + 2.0], Some(m.id)).iter().filter(|e| e.kind == Some(Kind::Slime)).count().min(k as usize) as i32;
            (k - near).max(0).min(j)
        };
        for _ in 0..l {
            let mut c = self.new_mob(Kind::Slime, [m.pos[0], m.pos[1] + 0.5, m.pos[2]], 0.0);
            set_size(&mut c, 2, true);
            let yaw = self.s.rt.random.next_float() * 360.0;
            c.yaw = yaw; c.yaw_o = yaw; c.head = yaw; c.head_o = yaw; c.body = yaw; c.body_o = yaw;
            self.add_mob(c);
        }
    }
    /// MagmaCube.jumpInLiquid(LAVA): 0.22 + size x 0.05 up. True when it handled the jump.
    pub fn cave_jump_in_lava(&mut self, m: &mut Mob) -> bool {
        if m.kind != Kind::MagmaCube { return false; }
        m.vel[1] = (0.22f32 + size(m) as f32 * 0.05f32) as f64;
        m.impulse = true;
        true
    }
}
