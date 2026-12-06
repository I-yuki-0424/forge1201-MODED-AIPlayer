//! The wind charges of vanilla 1.21.1 (unit U11):
//!   AbstractWindCharge: accelerationPower 0 and inertia 1 (a straight flight at the shot's speed), the box 0.15 below the position, never
//!     hurt, other wind charges not hit; onHitEntity (1 wind_charge damage from the owner, then the burst at its position), onHitBlock (the
//!     burst a quarter block out of the hit face), discarded on any hit; above the build height + 30 it bursts.
//!   The burst: Level.explode(this, null, SimpleExplosionDamageCalculator(explodes blocks, no entity damage, the knockback multiplier,
//!     BLOCKS_WIND_CHARGE_EXPLOSIONS immune), power 1.2 (WindCharge, knockback 1.22) or 3 (BreezeWindCharge, knockback 1), no fire,
//!     ExplosionInteraction.TRIGGER): the rays, the knockback, then each cell's onExplosionHit under TRIGGER_BLOCK (redstone.rs `wind_hit`:
//!     levers, buttons, doors, trapdoors, fence gates, candles) when Explosion.canTriggerBlocks (a breeze's charge: mobGriefing).
//!   WindChargeItem.use: a WindCharge at the player's (x, eye y, z), shootFromRotation(xRot, yRot, 0, 1.5, 1.0), the throw sound's pitch on
//!     the level's random, a 10-tick cooldown, one used unless creative.
//!   WindChargedMobEffect.onMobRemoved (KILLED): a burst of 3 + nextFloat x 2 at the body's middle with the AbstractWindCharge calculator.
//! Not modelled: the player's own fall-damage exemption after a wind charge's impulse (ServerPlayer.onExplosionHit), a player's hit
//! deflecting a WindCharge (noDeflectTicks is kept), the dispenser's wind charge, the cooldown packet, the bell's ring (unit U9).
use super::super::boom::Interaction;
use super::super::{Server, Src};
use super::{Calc, Shot, ShotKind};
use crate::jrand::{mth_cos, mth_sin};
use crate::serve::items::Item;

/// SimpleExplosionDamageCalculator of the burst: no entity damage, the knockback multiplier, the immune blocks.
pub fn calc(kb: Option<f32>, breeze: bool) -> Calc { Calc { damages: false, kb, dangerous_skull: false, wind: true, breeze, primed_cart: false } }

impl Server {
    /// AbstractWindCharge.explode of a charge in flight at `at` (WindCharge: 1.2 with knockback 1.22; BreezeWindCharge: 3).
    pub(super) fn wind_explode(&mut self, b: &Shot, at: [f64; 3]) {
        let breeze = matches!(b.kind, ShotKind::Wind { breeze: true, .. });
        let (r, c) = if breeze { (3.0, calc(None, true)) } else { (1.2, calc(Some(1.22), false)) };
        self.explode_with(Some(b.id), at, r, Interaction::Trigger, None, &c);
    }
    /// AbstractWindCharge.onHitEntity / onHitBlock.
    pub(super) fn wind_hit(&mut self, b: &mut Shot, ent: Option<i32>, block: Option<([f64; 3], [i32; 3])>) {
        if let Some(id) = ent {
            let owner = b.owner.filter(|o| self.liv(*o).is_some());
            let src = Src { ty: "wind_charge", attacker: owner, direct: Some(b.id), pos: Some(b.pos), direct_vel: Some(b.vel) };
            self.hurt_any(id, 1.0, src);
            let p = b.pos;
            self.wind_explode(b, p);
        } else if let Some((p, c)) = block {
            let f = super::super::thrown::face_of(p, c);
            let at = [p[0] + f[0] as f64 * 0.25, p[1] + f[1] as f64 * 0.25, p[2] + f[2] as f64 * 0.25];
            self.wind_explode(b, at);
        }
    }
    /// Block.onExplosionHit of each blown cell under TRIGGER_BLOCK (boom.rs calls it after the shuffle).
    pub fn wind_explosion_hit(&mut self, p: [i32; 3], trigger: bool) { if trigger { crate::redstone::wind_hit(&mut self.s, p); } }
    /// WindChargeItem.use. True when the item was a wind charge.
    pub fn use_wind_charge(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        if it.id != "wind_charge" { return false; }
        let now = self.game_time();
        let p = &self.players[pi];
        let (eid, pos, eye, yaw, pitch, creative) = (p.eid, p.pos, p.eye(), p.yaw as f32, p.pitch as f32, p.creative());
        if self.ents.boss.wind_cooldown.get(&eid).map_or(false, |&t| now < t) { return true; }
        let id = self.shoot_shot(ShotKind::Wind { breeze: false, no_deflect: 5 }, Some(eid), [pos[0], eye[1], pos[2]], [0.0; 3], yaw, pitch, 0.0);
        // Projectile.shootFromRotation(player, xRot, yRot, 0, 1.5, 1.0) with the projectile's random; the player's own motion taken as still
        let f = -mth_sin(yaw * super::super::DEG) * mth_cos(pitch * super::super::DEG);
        let g = -mth_sin(pitch * super::super::DEG);
        let h = mth_cos(yaw * super::super::DEG) * mth_cos(pitch * super::super::DEG);
        if let Some(b) = self.ents.boss.shots.iter_mut().find(|b| b.id == id) {
            let (v, y, x) = super::super::thrown::shoot(&mut b.rng, [f as f64, g as f64, h as f64], 1.5, 1.0);
            b.vel = v; b.yaw = y; b.pitch = x;
        }
        // the throw sound's pitch
        let _ = self.s.rt.random.next_float();
        self.ents.boss.wind_cooldown.insert(eid, now + 10);
        if !creative { if let Some(s) = self.players[pi].inv[slot].as_mut() { s.n -= 1; if s.n == 0 { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// WindChargedMobEffect.onMobRemoved of a killed mob: the burst of 3 + nextFloat x 2 at the middle of its body.
    pub fn wind_charged_burst(&mut self, m: &mut super::super::Mob) {
        let at = [m.pos[0], m.pos[1] + (m.h / 2.0) as f64, m.pos[2]];
        let g = 3.0 + m.rng.next_float() * 2.0;
        self.explode_with(Some(m.id), at, g, Interaction::Trigger, None, &calc(None, false));
    }
}
