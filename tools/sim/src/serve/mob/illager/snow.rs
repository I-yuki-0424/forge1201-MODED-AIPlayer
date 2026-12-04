//! SnowGolem of vanilla 1.21.1 (an AbstractGolem the illager unit took on): registerGoals (mod.rs register), aiStep's snow trail (four
//! cells around the feet, mobGriefing, SnowLayerBlock.canSurvive), isSensitiveToWater (1 drown damage in water), performRangedAttack
//! (spell.rs snow_golem_throw), shearing (the pumpkin off, a carved pumpkin dropped at the eyes, the shears 1 damage), and the pumpkin
//! pattern (CarvedPumpkinBlock.getOrCreateSnowGolemFull, checked before the iron golem's: golem.rs try_spawn_golem).
//! Not modelled: BiomeTags.SNOW_GOLEM_MELTS (the hot biomes' fire damage), rain.
use super::super::{Kind, Mob, Server, Src};

impl Server {
    /// SnowGolem.aiStep after LivingEntity.aiStep (with isSensitiveToWater's hurt there).
    pub fn snow_golem_ai_step(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        if !self.rule("mobGriefing") { return; }
        let Some(snow) = self.d.state_of("snow", &[]) else { return };
        for i in 0..4 {
            let j = (m.pos[0] + ((i % 2 * 2 - 1) as f32 * 0.25f32) as f64).floor() as i32;
            let k = m.pos[1].floor() as i32;
            let l = (m.pos[2] + ((i / 2 % 2 * 2 - 1) as f32 * 0.25f32) as f64).floor() as i32;
            let p = [j, k, l];
            if self.bf(p).air && self.snow_survives(p) { crate::redstone::level_set(&mut self.s, p, snow, 3); }
        }
    }
    /// SnowLayerBlock.canSurvive at `p`: not on ice, packed ice or barrier; always on honey, soul sand, mud; else on a full top face or a
    /// full snow layer stack.
    fn snow_survives(&self, p: [i32; 3]) -> bool {
        let b = [p[0], p[1] - 1, p[2]];
        let n = self.s.name(b[0], b[1], b[2]);
        if matches!(n, "ice" | "packed_ice" | "barrier") { return false; }
        if matches!(n, "honey_block" | "soul_sand" | "mud") { return true; }
        if self.bf(b).sturdy_up { return true; }
        n == "snow" && self.s.blk(b[0], b[1], b[2]).and_then(|st| self.d.prop(st, "layers")).map_or(false, |v| v == "8")
    }
    /// LivingEntity.aiStep's isSensitiveToWater: 1 drown damage while in water.
    pub fn snow_golem_water(&mut self, m: &mut Mob) { if m.in_water { self.mob_hurt(m, 1.0, Src::env("drown")); } }
    /// SnowGolem.shear: the pumpkin off (DATA_PUMPKIN_ID), a carved pumpkin at the eyes.
    pub fn snow_golem_shear(&mut self, m: &mut Mob) {
        if let Some(i) = m.ill.as_mut() { i.pumpkin = false; }
        m.dirty.own = true;
        let e = m.eye as f64;
        self.spawn_at(m, "carved_pumpkin", 1, e);
    }
    /// CarvedPumpkinBlock.spawnGolemInWorld for the snow golem: at the bottom snow block's cell + (0.5, 0.05, 0.5), yaw 0.
    pub fn spawn_snow_golem(&mut self, c: [i32; 3]) -> i32 {
        let m = self.new_mob(Kind::SnowGolem, [c[0] as f64 + 0.5, c[1] as f64 + 0.05, c[2] as f64 + 0.5], 0.0);
        self.add_mob(m)
    }
}
/// SnowGolem.readyForShearing.
pub fn ready_for_shearing(m: &Mob) -> bool { m.alive() && m.ill.as_ref().map_or(false, |i| i.pumpkin) }
