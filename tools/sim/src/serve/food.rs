//! Hunger and eating as vanilla 1.21.1 runs them: FoodData (exhaustion, saturation, food level, natural regeneration, starvation), the
//! exhaustion a player causes (Player.causeFoodExhaustion with the FoodConstants values) and eating (Item.use of an item with a food component
//! -> LivingEntity.startUsingItem, completeUsingItem after the eat duration -> FoodData.eat). Nothing for players who cannot get hungry
//! (Abilities.invulnerable: creative and spectator).
use super::items::Item;
use super::Server;
use crate::json::J;
use crate::tile::MINY;

// FoodConstants
pub const EXH_JUMP: f64 = 0.05; pub const EXH_SPRINT_JUMP: f64 = 0.2; pub const EXH_MINE: f64 = 0.005;
pub const EXH_SPRINT: f64 = 0.1; pub const EXH_SWIM: f64 = 0.01; pub const EXH_HEAL: f64 = 6.0;

/// FoodProperties.eatDurationTicks (1.6 s, dried kelp 0.8 s; a honey bottle is drunk in 40 ticks) and canAlwaysEat.
fn eat_ticks(id: &str) -> i64 { match id { "dried_kelp" => 16, "honey_bottle" => 40, _ => 32 } }
fn always(id: &str) -> bool { matches!(id, "golden_apple" | "enchanted_golden_apple" | "chorus_fruit" | "suspicious_stew") }
/// FoodProperties.usingConvertsTo: what is left in the hand.
fn leaves(id: &str) -> Option<&'static str> { match id { "mushroom_stew" | "rabbit_stew" | "beetroot_soup" | "suspicious_stew" => Some("bowl"), "honey_bottle" => Some("glass_bottle"), _ => None } }

impl Server {
    /// Player.causeFoodExhaustion: FoodData.addExhaustion (capped at 40), not for creative or spectator players.
    pub fn exhaust(&mut self, pi: usize, x: f64) {
        let p = &mut self.players[pi];
        if p.gm == 1 || p.gm == 3 { return; }
        p.exh = (p.exh as f32 + x as f32).min(40.0) as f64;          // FoodData.addExhaustion in floats (unit DT11)
    }
    /// `exhaust` of a float amount.
    pub fn exhaust_f(&mut self, pi: usize, x: f32) { let p = &mut self.players[pi]; if p.gm == 1 || p.gm == 3 { return; } p.exh = (p.exh as f32 + x).min(40.0) as f64; }
    /// Player.checkMovementStatistics for one move (distances in whole centimetres, as the stats count them): swimming or under water 0.01
    /// per metre of the 3D move, in water 0.01 per metre horizontally, sprinting on the ground 0.1 per metre; walking and sneaking cost nothing.
    /// (The jump's 0.05, 0.2 sprinting, is Player.jumpFromGround, which handleMovePlayer calls before the move: `jump_exhaustion`.)
    pub fn move_exhaustion(&mut self, pi: usize, from: [f64; 3]) {
        // ServerPlayer.checkMovementStatistics (unit DT11: the flags of the last base tick, the distances and the exhaustion in floats)
        let climbing = self.player_climbing(pi);
        let p = &self.players[pi];
        let to = p.pos;
        let (d, e, f) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
        if d * d + e * e + f * f < 1.0e-5 * 1.0e-5 { return; }  // didNotMove
        let cm = |x: f64| ((x.sqrt() as f32) * 100.0f32 + 0.5).floor() as i32;
        let (i, k) = if p.swim || p.eye_water { (cm(d * d + e * e + f * f), EXH_SWIM as f32) } else if p.in_water { (cm(d * d + f * f), EXH_SWIM as f32) }
            else if climbing { return } else if p.ground { (cm(d * d + f * f), if p.sprint { EXH_SPRINT as f32 } else { 0.0 }) } else { return };
        if i > 0 && k > 0.0 { self.exhaust_f(pi, k * i as f32 * 0.01f32); }
    }
    /// Player.jumpFromGround: causeFoodExhaustion 0.05, 0.2 sprinting.
    pub fn jump_exhaustion(&mut self, pi: usize) { let sprint = self.players[pi].sprint; self.exhaust(pi, if sprint { EXH_SPRINT_JUMP } else { EXH_JUMP }); }
    /// FoodData.tick: 4 exhaustion take a saturation point, else a food point (not on Peaceful); with naturalRegeneration a hurt player heals
    /// min(saturation, 6) / 6 every 10 ticks while food is 20 and saturation lasts (that much exhaustion), else 1 every 80 ticks at food >= 18
    /// (6 exhaustion); at food 0 starvation hurts 1 every 80 ticks down to 10 health (Easy), 1 (Normal) or 0 (Hard).
    pub fn food_tick(&mut self, pi: usize) {
        let regen = self.rules.get("naturalRegeneration").map_or(true, |v| v == "true");
        let diff = self.difficulty;
        let p = &mut self.players[pi];
        if p.exh > 4.0 {
            p.exh = (p.exh as f32 - 4.0) as f64;
            if p.sat > 0.0 { p.sat = (p.sat as f32 - 1.0).max(0.0) as f64; } else if diff != 0 { p.food = (p.food - 1).max(0); }
        }
        let max = p.max_hp();
        let hurt = p.hp > 0.0 && p.hp < max;
        if regen && p.sat > 0.0 && hurt && p.food >= 20 {
            p.food_timer += 1;
            if p.food_timer >= 10 { let f = (p.sat as f32).min(6.0); p.heal(f / 6.0); p.food_timer = 0; self.exhaust_f(pi, f); }
        } else if regen && p.food >= 18 && hurt {
            p.food_timer += 1;
            if p.food_timer >= 80 { p.heal(1.0); p.food_timer = 0; self.exhaust(pi, EXH_HEAL); }
        } else if p.food <= 0 {
            p.food_timer += 1;
            if p.food_timer >= 80 {
                p.food_timer = 0;
                if p.hp > 10.0 || diff == 3 || (p.hp > 1.0 && diff == 2) { self.hurt(pi, 1.0, "starve"); }
            }
        } else { p.food_timer = 0; }
    }
    /// The connection's part of a player's tick, ServerGamePacketListenerImpl.tick -> ServerPlayer.doTick, which follows the level tick's
    /// `containerMenu.broadcastChanges()` and the block-change acknowledgement: the player's own `tickCount` goes up (Entity.baseTick), then
    /// LivingEntity.tick -> updatingUsingItem (eating), Player.aiStep (Peaceful regeneration: a heart every 20 ticks, saturation + 1 every 20 up to
    /// 20, a food point every 10, on the player's tickCount, not the server's), Player.tick -> FoodData.tick, and last the health packet.
    pub fn food_phase(&mut self, pi: usize) {
        self.players[pi].tick_count += 1;
        // ServerPlayer.tick's wardenSpawnTracker.tick (mob/boss/shrieker.rs)
        self.warden_tracker_tick(pi);
        // Entity.baseTick (LivingEntity.tick -> super.tick()): updateSwimming, then checkBelowWorld -> onBelowWorld: 4 damage every tick below the
        // world in every game mode (out_of_world bypasses the creative player's invulnerability)
        // LivingEntity.baseTick's start: EnchantmentHelper.tickEffects (mob/mech.rs)
        if !self.players[pi].dead { self.mech_player_tick_effects(pi); }
        if !self.players[pi].dead {
            self.player_fluids(pi);                                              // unit DT11 (pmove.rs)
            self.update_swimming(pi);
            // the fire ticks and lavaHurt (burn.rs)
            self.player_fire_tick(pi);
            if !self.players[pi].dead && self.players[pi].pos[1] < (MINY - 64) as f64 { self.hurt(pi, 4.0, "outOfWorld"); }
            // LivingEntity.baseTick: in a wall, the air supply (pmove.rs, unit DT11)
            if !self.players[pi].dead { self.player_base_tick(pi); }
        }
        // the armour's onEquipItem and the lastPos check: onChangedBlock (mob/mech.rs)
        self.mech_player_tick(pi);
        // LivingEntity.baseTick: the hurt time (unit DT11), then at its end tickEffects (effect.rs)
        self.player_hurt_time(pi);
        if !self.players[pi].dead { self.player_tick_effects(pi); }
        // a dead player's connection still ticks: the health packet with 0 health is what tells the client
        if self.players[pi].dead { self.send_health(pi); return; }
        self.eat_tick(pi);
        let regen = self.difficulty == 0 && self.rules.get("naturalRegeneration").map_or(true, |v| v == "true");
        let p = &mut self.players[pi];
        if regen && !p.dead {
            let max = p.max_hp();
            if p.hp < max && p.tick_count % 20 == 0 { p.hp = (p.hp + 1.0).min(max); }
            if p.sat < 20.0 && p.tick_count % 20 == 0 { p.sat += 1.0; }
            if p.food < 20 && p.tick_count % 10 == 0 { p.food += 1; }
        }
        // LivingEntity.aiStep's travel: the server's own motion (pmove.rs, unit DT11)
        self.player_travel(pi);
        // LivingEntity.aiStep's pushEntities after travel (mob/mod.rs, unit deaths)
        if !self.players[pi].dead { self.player_push_entities(pi); }
        // Player.aiStep's end: playShoulderEntityAmbientSound of both (empty) shoulder tags draws Level.random twice (pmove.rs, unit DT11)
        self.player_shoulder_draws(pi);
        self.food_tick(pi);
        // Player.tick's end: updatePlayerPose (pmove.rs, unit DT11)
        self.player_pose(pi);
        self.send_health(pi);
        if air_trace() { self.air_trace_line(pi, "tick"); }
    }
    /// SIM_AIR_TRACE=1 (diagnosis, unit DT13): a player's position, flags, motion, air and health at the end of its tick while it touches water,
    /// lacks air or was hurt; one line to stderr.
    pub(super) fn air_trace_line(&self, pi: usize, what: &str) {
        let p = &self.players[pi];
        if what == "tick" && !p.in_water && p.air >= 300 && p.hurt_time == 0 { return; }
        eprintln!("AIRT {} t{} {} pos {:.5} {:.5} {:.5} g{} spr{} swim{} snk{} pose{} vel {:.5} {:.5} {:.5} inw{} eyew{} air{} hp{:.2} ht{}", what, self.now, p.name, p.pos[0], p.pos[1], p.pos[2],
            p.ground as u8, p.sprint as u8, p.swim as u8, p.sneak as u8, p.pose_eye, p.vel[0], p.vel[1], p.vel[2], p.in_water as u8, p.eye_water as u8, p.air, p.hp, p.hurt_time);
    }
    /// ServerPlayer.doTick's packet: update_health when the health or the food level changed, or when the saturation became or stopped being exactly 0
    /// (not on every change of its value).
    pub fn send_health(&mut self, pi: usize) {
        let p = &mut self.players[pi];
        let now = (p.hp, p.food, p.sat);
        let was = p.sent_health;
        if now.0 == was.0 && now.1 == was.1 && (now.2 == 0.0) == (was.2 == 0.0) { return; }
        p.sent_health = now;
        self.send(pi, "update_health", J::o(vec![("health", J::n(now.0)), ("food", J::n(now.1)), ("foodSaturation", J::n(now.2))]));
    }
    /// Item.use of a food item (in survival only when food < 20, unless canAlwaysEat): LivingEntity.startUsingItem. True when eating began.
    pub fn start_eating(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        if !self.d.foods.contains_key(it.id.as_str()) { return false; }
        let p = &mut self.players[pi];
        if !(p.creative() || p.food < 20 || always(&it.id)) { return false; }
        p.using = Some((slot, eat_ticks(&it.id)));
        true
    }
    /// LivingEntity.updatingUsingItem: the use ends after its duration (the hand's item unchanged) with ServerPlayer.completeUsingItem: entity
    /// event 9 to the player, FoodData.eat (food + nutrition up to 20, saturation + its value up to the food level), one item used (creative
    /// keeps it), a bowl or bottle left.
    pub fn eat_tick(&mut self, pi: usize) {
        let Some((slot, left)) = self.players[pi].using else { return };
        let Some(it) = self.players[pi].inv[slot].clone() else { self.players[pi].using = None; return };
        if left > 1 { self.players[pi].using = Some((slot, left - 1)); return; }
        self.players[pi].using = None;
        // PotionItem.finishUsingItem (mob/thrown.rs)
        // then stopUsingItem's ITEM_INTERACT_FINISH (mob/mech.rs), after the potion's DRINK
        if self.finish_potion(pi, slot, &it) { self.mech_use_finish(pi, true); return; }
        // OminousBottleItem.finishUsingItem (mob/illager/raid.rs)
        if self.finish_ominous(pi, slot, &it) { self.mech_use_finish(pi, false); return; }
        let eid = self.players[pi].eid;
        // MilkBucketItem.finishUsingItem (mob/breed.rs)
        if it.id == "milk_bucket" { self.milk_done(pi, slot, it); self.mech_use_finish(pi, false); return; }
        self.send(pi, "entity_status", J::o(vec![("entityId", J::n(eid)), ("entityStatus", J::n(9))]));
        let (n, sat) = self.d.foods.get(it.id.as_str()).copied().unwrap_or((0.0, 0.0));
        // LivingEntity.eat: GameEvent.EAT (mob/boss/vibration.rs)
        { let l = self.player_liv(pi); self.game_event(super::mob::boss::vibration::Ge::Eat, l.pos, Some(&l), None); }
        self.mech_use_finish(pi, false);
        let p = &mut self.players[pi];
        p.food = (p.food + n as i32).clamp(0, 20);
        p.sat = (p.sat + sat).clamp(0.0, p.food as f64);
        if p.creative() { return; }
        let rest = it.n - 1;
        p.inv[slot] = if rest > 0 { Some(it.with(rest)) } else { leaves(&it.id).map(|l| Item::new(l, 1)) };
        if rest > 0 { if let Some(l) = leaves(&it.id) { let d = self.d.clone(); if let Some(x) = self.players[pi].add(Item::new(l, 1), &d) { self.throw(pi, x); } } }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    /// Bread eaten in 32 ticks: event 9, food 14 -> 19, saturation + 6 (up to the food level), one loaf used; full players cannot start.
    #[test]
    fn eating_bread_takes_32_ticks_and_feeds() {
        let mut s = world();
        cmd(&mut s, "give A minecraft:bread 2");
        q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":1}"#);
        assert!(s.players[0].using.is_none(), "food 20: no eating");
        s.players[0].food = 14; s.players[0].sat = 0.0;
        q(&mut s, r#"{"op":"use","p":"A","hand":0,"seq":2}"#);
        let mut at = None;
        for t in 1..=40 { let a = q(&mut s, r#"{"op":"tick"}"#); if a.get("out").arr().iter().any(|p| p.at(1).s() == "entity_status") { at = Some(t); break; } }
        assert_eq!(at, Some(32));
        assert_eq!((s.players[0].food, s.players[0].sat), (19, 6.0));
        assert_eq!(s.players[0].inv[36].as_ref().map(|i| i.n), Some(1));
    }
    /// 4.0 exhaustion takes saturation first, then food; at food 18 a hurt player heals 1 every 80 ticks; sprinting costs 0.1 a metre, a jump 0.05.
    #[test]
    fn exhaustion_saturation_food_and_regeneration() {
        let mut s = world();
        s.players[0].sat = 1.0; s.players[0].exh = 4.5;
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!((s.players[0].sat, s.players[0].food), (0.0, 20));
        s.players[0].exh = 4.5;
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.players[0].food, 19);
        s.players[0].hp = 15.0; s.players[0].food = 18; s.players[0].exh = 0.0; s.players[0].food_timer = 0;
        for _ in 0..80 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.players[0].hp, 16.0);
        assert!((s.players[0].exh - 6.0).abs() < 1e-9);
        s.players[0].exh = 0.0;
        q(&mut s, r#"{"op":"action","p":"A","a":3}"#);
        q(&mut s, r#"{"op":"move","p":"A","x":10.5,"y":64,"z":0.5,"ground":true}"#);
        assert!((s.players[0].exh - 1.0).abs() < 1e-9, "{}", s.players[0].exh);
        q(&mut s, r#"{"op":"action","p":"A","a":4}"#);
        q(&mut s, r#"{"op":"move","p":"A","x":10.5,"y":64.42,"z":0.5,"ground":false}"#);
        assert!((s.players[0].exh - 1.05).abs() < 1e-6, "{}", s.players[0].exh);   // FoodData keeps floats (unit DT11)
    }
    /// Player.aiStep on Peaceful counts on the player's own tickCount (not the server's): a heart every 20 ticks, saturation + 1 every 20 up to 20, a
    /// food point every 10. ServerPlayer.doTick's update_health goes out when health or food changed, or when the saturation became or stopped being
    /// exactly 0, not for every change of its value.
    #[test]
    fn peaceful_regeneration_and_the_health_packet_condition() {
        let mut s = world();
        s.difficulty = 0;
        let (mut hp_at, mut sat_at) = (vec![], vec![]);
        s.players[0].hp = 10.0; s.players[0].food = 10; s.players[0].sat = 0.0; s.players[0].tick_count = 5;
        for t in 6..=45 {
            let (h, sa) = (s.players[0].hp, s.players[0].sat);
            s.food_phase(0);
            if s.players[0].hp != h { hp_at.push(t); }
            if s.players[0].sat != sa { sat_at.push(t); }
        }
        assert_eq!(hp_at, vec![20, 40]);
        assert_eq!(sat_at, vec![20, 40]);
        assert_eq!((s.players[0].hp, s.players[0].food, s.players[0].sat), (12.0, 14, 2.0));
        // the packet: one for the first sight, then only on a health or food change or the saturation flag
        let count = |s: &mut super::super::Server| { let n = s.out.iter().filter(|p| p.at(1).s() == "update_health").count(); s.out.clear(); n };
        s.out.clear();
        s.players[0].sent_health = (-1.0, -1, -1.0);
        s.food_phase(0);
        assert_eq!(count(&mut s), 1);
        s.players[0].sat = 3.0; s.food_phase(0);
        assert_eq!(count(&mut s), 0, "a saturation value change alone sends nothing");
        s.players[0].sat = 0.0; s.food_phase(0);
        assert_eq!(count(&mut s), 1, "the saturation reached 0");
        s.players[0].sat = 4.0; s.food_phase(0);
        assert_eq!(count(&mut s), 1, "and left it");
        s.players[0].hp = 1.0; s.food_phase(0);
        assert_eq!(count(&mut s), 1);
    }
}

/// SIM_AIR_TRACE=1 (unit DT13): the air trace's switch, read once.
pub(super) fn air_trace() -> bool { static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *T.get_or_init(|| std::env::var("SIM_AIR_TRACE").is_ok_and(|v| v == "1")) }
