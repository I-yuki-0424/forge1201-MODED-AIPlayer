//! Players on fire (unit U14, docs/proposed/fabric-engine/unit-U14.md): Entity.remainingFireTicks of a player (-getFireImmuneTicks = -20 at
//! the start and after a respawn; Player.setRemainingFireTicks keeps at most 1 for invulnerable abilities: creative, spectator),
//! igniteForTicks, Entity.baseTick's burning (1 on_fire damage every 20 ticks outside lava, one tick off; touching water clears it:
//! updateInWaterStateAndDoFluidPushing), lavaHurt (igniteForSeconds(15), 4 lava damage, fallDistance halved), the shared flag (bit 0 of
//! the entity flags: `onFire` in player_meta), and Entity.move's part after checkInsideBlocks: BaseFireBlock.entityInside (+1 tick, 8 s
//! when that made it 0, in_fire 1 or 2 for soul fire), CampfireBlock.entityInside (campfire damage while lit), no fire or lava in the
//! box -> a non-positive count back to -20, burning in water, rain, a bubble column or powder snow -> -20. Fire resistance refuses the
//! fire damage (Server.hurt). The callers: fire aspect and a burning zombie's bare hand (goals.rs), flame arrows (arrow.rs), small
//! fireballs (fireball.rs), lightning (lightning.rs).
//! Not modelled: the lava's fluid height (a lava cell in the box counts), the extinguish sound's player-random draws.
use super::Server;

/// Player.getFireImmuneTicks.
pub const FIRE_IMMUNE: i32 = 20;

impl Server {
    /// Player.setRemainingFireTicks.
    pub fn set_player_fire(&mut self, pi: usize, i: i32) { let p = &mut self.players[pi]; p.fire = if p.gm == 1 || p.gm == 3 { i.min(1) } else { i }; }
    /// Entity.igniteForTicks: only upwards.
    pub fn ignite_player(&mut self, pi: usize, ticks: i32) { if self.players[pi].fire < ticks { self.set_player_fire(pi, ticks); } }
    /// Entity.isOnFire for a player.
    pub fn player_on_fire(&self, pi: usize) -> bool { self.players[pi].fire > 0 }
    /// The cells meeting the player's box deflated by `e`.
    fn player_cells(&self, pi: usize, e: f64) -> Vec<[i32; 3]> {
        let (p, h) = (self.players[pi].pos, self.players[pi].height());
        let b = [p[0] - 0.3, p[1], p[2] - 0.3, p[0] + 0.3, p[1] + h, p[2] + 0.3];
        let mut v = vec![];
        for x in (b[0] + e).floor() as i32..=(b[3] - e).floor() as i32 { for y in (b[1] + e).floor() as i32..=(b[4] - e).floor() as i32 { for z in (b[2] + e).floor() as i32..=(b[5] - e).floor() as i32 { v.push([x, y, z]); } } }
        v
    }
    /// Entity.isInWater for a player (a water cell in the box deflated by 0.001).
    pub fn player_in_water(&self, pi: usize) -> bool { self.player_cells(pi, 0.001).into_iter().any(|c| self.water_at(c)) }
    /// Entity.isInLava for a player.
    pub fn player_in_lava(&self, pi: usize) -> bool { self.player_cells(pi, 0.001).into_iter().any(|c| self.name_at(c) == "lava") }
    /// Entity.isInWaterRainOrBubble (and isInPowderSnow) for a player.
    fn player_wet(&mut self, pi: usize) -> bool {
        if self.player_in_water(pi) { return true; }
        let cells = self.player_cells(pi, 0.001);
        if cells.iter().any(|c| matches!(self.name_at(*c).as_str(), "bubble_column" | "powder_snow")) { return true; }
        if !self.s.rt.wx.is_raining() { return false; }
        let p = self.players[pi].pos;
        let c = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
        let top = (p[1] + self.players[pi].height()).floor() as i32;
        crate::weather::raining_at(&mut self.s, c) || crate::weather::raining_at(&mut self.s, [c[0], top, c[2]])
    }
    /// Entity.baseTick's fire part for a player (after updateSwimming, before checkBelowWorld), with the shared flag.
    pub fn player_fire_tick(&mut self, pi: usize) {
        // updateInWaterStateAndDoFluidPushing -> clearFire
        if self.player_in_water(pi) { self.set_player_fire(pi, 0); }
        let f = self.players[pi].fire;
        if f > 0 {
            if f % 20 == 0 && !self.player_in_lava(pi) { self.hurt(pi, 1.0, "onFire"); }
            let f = self.players[pi].fire;
            self.set_player_fire(pi, f - 1);
        }
        // lavaHurt
        if self.player_in_lava(pi) && !self.players[pi].dead {
            self.ignite_player(pi, 300);
            self.hurt(pi, 4.0, "lava");
            self.players[pi].fall *= 0.5;
        }
        let lit = self.players[pi].fire > 0;
        if lit != self.players[pi].fire_flag { self.players[pi].fire_flag = lit; self.players[pi].meta_dirty = true; }
    }
    /// Entity.move after checkInsideBlocks for a player's move: fire and campfire entityInside, then the fire count's reset outside fire and
    /// lava, and the extinguishing in water, rain, bubbles or powder snow.
    pub fn player_move_fire(&mut self, pi: usize) {
        for c in self.player_cells(pi, 1e-7) {
            if self.players[pi].dead { return; }
            let n = self.name_at(c);
            match n.as_str() {
                "fire" | "soul_fire" => {
                    let f = self.players[pi].fire + 1;
                    self.set_player_fire(pi, f);
                    if self.players[pi].fire == 0 { self.ignite_player(pi, 160); }
                    self.hurt(pi, if n == "fire" { 1.0 } else { 2.0 }, "inFire");
                }
                "campfire" | "soul_campfire" if self.prop(c, "lit") == "true" => self.hurt(pi, if n == "campfire" { 1.0 } else { 2.0 }, "campfire"),
                _ => {}
            }
        }
        let hot = self.player_cells(pi, 1e-6).into_iter().any(|c| matches!(self.name_at(c).as_str(), "fire" | "soul_fire" | "lava"));
        if !hot && self.players[pi].fire <= 0 { self.set_player_fire(pi, -FIRE_IMMUNE); }
        if self.player_on_fire(pi) && self.player_wet(pi) { self.set_player_fire(pi, -FIRE_IMMUNE); }
    }
    /// Entity.thunderHit for a player: remainingFireTicks + 1 (8 s when that made it 0), then 5 lightning damage.
    pub fn player_thunder_hit(&mut self, pi: usize) {
        let f = self.players[pi].fire + 1;
        self.set_player_fire(pi, f);
        if self.players[pi].fire == 0 { self.ignite_player(pi, 160); }
        self.hurt(pi, 5.0, "lightning_bolt");
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{q, world};
    use super::*;

    fn ready() -> Server {
        let mut s = world();
        s.difficulty = 2;
        let p = &mut s.players[0];
        p.spawn_invulnerable = 0; p.invulnerable_time = 0; p.food = 17;
        s
    }
    /// Entity.baseTick: 1 on_fire damage when remainingFireTicks % 20 == 0, one tick off each tick; the shared flag follows; on_fire costs
    /// no exhaustion.
    #[test]
    fn a_burning_player_takes_one_every_second_u14fam() {
        let mut s = ready();
        s.players[0].fire = 40;
        let exh = s.players[0].exh;
        for _ in 0..41 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.players[0].hp, 18.0);
        // the first tick after joining runs no connection tick for the player: 40 burning ticks; at 0 the server's own move (Entity.move outside
        // fire: remainingFireTicks <= 0 -> -getFireImmuneTicks()) makes it -20, as the real server saves it (unit DT11, scripts/dt n3_stand)
        assert_eq!(s.players[0].fire, -20);
        assert!(!s.players[0].fire_flag);
        assert_eq!(s.players[0].exh, exh);
    }
    /// Player.setRemainingFireTicks: creative and spectator players keep at most 1; igniteForTicks only raises.
    #[test]
    fn invulnerable_players_barely_burn_u14fam() {
        let mut s = ready();
        s.ignite_player(0, 100);
        assert_eq!(s.players[0].fire, 100);
        s.ignite_player(0, 60);
        assert_eq!(s.players[0].fire, 100);
        s.players[0].gm = 1;
        s.set_player_fire(0, 100);
        assert_eq!(s.players[0].fire, 1);
    }
    /// BaseFireBlock.entityInside: +1 tick, igniteForSeconds(8) when that made it 0, in_fire 1; leaving the fire with a count <= 0 puts it
    /// back to -20; water clears a burning player (updateInWaterStateAndDoFluidPushing), lava sets 15 s and 4 damage.
    #[test]
    fn fire_blocks_water_and_lava_u14fam() {
        let mut s = ready();
        let fire = s.d.bid("fire");
        s.s.set(0, 64, 0, fire);
        s.players[0].fire = -1;
        s.player_move_fire(0);
        assert_eq!(s.players[0].fire, 160);
        assert_eq!(s.players[0].hp, 19.0);
        s.s.set(0, 64, 0, 0);
        s.players[0].fire = 0;
        s.player_move_fire(0);
        assert_eq!(s.players[0].fire, -FIRE_IMMUNE);
        let water = s.d.bid("water");
        s.s.set(0, 64, 0, water);
        s.players[0].fire = 50;
        s.player_fire_tick(0);
        assert_eq!(s.players[0].fire, 0);
        let lava = s.d.bid("lava");
        s.s.set(0, 64, 0, lava);
        s.players[0].invulnerable_time = 0; s.players[0].hp = 20.0;
        s.player_fire_tick(0);
        assert_eq!(s.players[0].fire, 300);
        assert_eq!(s.players[0].hp, 16.0);
    }
    /// Entity.thunderHit on a player: +1 fire tick (8 s when that made it 0) and 5 lightning damage; fire resistance refuses fire damage.
    #[test]
    fn lightning_and_fire_resistance_u14fam() {
        let mut s = ready();
        s.players[0].fire = -1;
        s.player_thunder_hit(0);
        assert_eq!(s.players[0].fire, 160);
        assert_eq!(s.players[0].hp, 15.0);
        let mut s = ready();
        s.player_add_effect(0, crate::serve::effect::Inst::new(crate::serve::effect::Eff::FireResistance, 200, 0));
        s.players[0].fire = 20;
        s.player_fire_tick(0);
        assert_eq!(s.players[0].hp, 20.0);
    }
}
