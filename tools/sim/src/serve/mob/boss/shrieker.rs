//! The sculk shrieker and the players' WardenSpawnTracker of vanilla 1.21.1 (unit U12):
//!   WardenSpawnTracker (ServerPlayer.tick: ticksSinceLastWarning up to 12000, then the warning level drops by one; the 200-tick cooldown),
//!     tryWarn (no warden within the 48-block cube; the players within 16 of the shrieker's centre, alive and not spectators, plus the one
//!     that set it off; none on cooldown; the highest tracker raised (when not on cooldown: cooldown 200, since 0, level + 1, at most 4) and
//!     copied to all of them).
//!   SculkShriekerBlockEntity: tryShriek (not SHRIEKING: warningLevel 0, then when it cannot respond or the warning succeeds: shriek),
//!     shriek (SHRIEKING with flags 2, the 90-tick block tick, level event 3007, GameEvent.SHRIEK with the player), canRespond (CAN_SUMMON,
//!     not peaceful, doWardenSpawning), tryRespond after the tick (a warning level > 0: trySummonWarden at level 4 by SpawnUtil.trySpawnMob(
//!     WARDEN, TRIGGERED, 20 tries, 5 sideways, 6 up and down, ON_TOP_OF_COLLIDER), else the reply sound's three draws; then
//!     Warden.applyDarknessAround(centre, null, 40)); tryGetPlayer (the player itself, a projectile's owner); the vibration user (vibration.rs).
//!   Warden.applyDarknessAround = MobEffectUtil.addEffectToPlayersAround(DARKNESS 260 ticks, amplifier 0, not ambient, no particles; display
//!     limit 200): survival and adventure players closer than the radius without darkness, with a lower amplifier, or ending within 199.
//! Not modelled: the shrieker's stepOn (players move on the client) and onRemove while shrieking, the warning sounds, an item entity's owner.
use super::super::golem::Strategy;
use super::super::{Kind, Server};
use crate::serve::effect::{Eff, Inst};

/// WardenSpawnTracker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tracker { pub since: i32, pub level: i32, pub cooldown: i32 }
impl Tracker {
    /// WardenSpawnTracker.tick.
    pub fn tick(&mut self) {
        if self.since >= 12000 { self.set_level(self.level - 1); self.since = 0; } else { self.since += 1; }
        if self.cooldown > 0 { self.cooldown -= 1; }
    }
    pub fn on_cooldown(&self) -> bool { self.cooldown > 0 }
    /// increaseWarningLevel.
    fn increase(&mut self) { if !self.on_cooldown() { self.since = 0; self.cooldown = 200; self.set_level(self.level + 1); } }
    pub fn set_level(&mut self, i: i32) { self.level = i.clamp(0, 4); }
    /// reset.
    pub fn reset(&mut self) { *self = Tracker::default(); }
}

impl Server {
    /// ServerPlayer.tick's wardenSpawnTracker.tick.
    pub fn warden_tracker_tick(&mut self, pi: usize) { let e = self.players[pi].eid; self.ents.boss.vib.trackers.entry(e).or_default().tick(); }
    pub fn warden_tracker(&self, eid: i32) -> Tracker { self.ents.boss.vib.trackers.get(&eid).copied().unwrap_or_default() }
    /// WardenSpawnTracker.tryWarn: the new warning level.
    pub fn try_warn(&mut self, c: [i32; 3], pi: usize) -> Option<i32> {
        let v = super::vibration::center(c);
        let b = [v[0] - 24.0, v[1] - 24.0, v[2] - 24.0, v[0] + 24.0, v[1] + 24.0, v[2] + 24.0];
        if self.ents.live().any(|m| m.kind == Kind::Warden && super::super::meets(&m.bb(), &b)) { return None; }
        let mut list: Vec<usize> = (0..self.players.len()).filter(|&i| { let p = &self.players[i]; super::super::dist2(p.pos, v) < 256.0 && !p.dead && p.hp > 0.0 && p.gm != 3 }).collect();
        if !list.contains(&pi) { list.push(pi); }
        let ids: Vec<i32> = list.iter().map(|&i| self.players[i].eid).collect();
        if ids.iter().any(|e| self.warden_tracker(*e).on_cooldown()) { return None; }
        // Stream.max(comparingInt): the last of the highest
        let mut best = self.warden_tracker(ids[0]);
        for e in &ids[1..] { let t = self.warden_tracker(*e); if t.level >= best.level { best = t; } }
        best.increase();
        for e in &ids { self.ents.boss.vib.trackers.insert(*e, best); }
        Some(best.level)
    }
    pub fn shrieking(&self, c: [i32; 3]) -> bool { let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air); crate::redstone::pr(&self.d, st, "shrieking") == "true" }
    /// SculkShriekerBlockEntity.tryGetPlayer of the event's entity (or the projectile's owner): the player index.
    pub fn shrieker_player(&self, source: Option<i32>, owner: Option<i32>) -> Option<usize> {
        let p = |id: i32| self.players.iter().position(|p| p.eid == id);
        source.and_then(p).or_else(|| owner.and_then(p))
    }
    /// SculkShriekerBlockEntity.canRespond.
    fn can_respond(&self, c: [i32; 3]) -> bool {
        let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        crate::redstone::pr(&self.d, st, "can_summon") == "true" && self.difficulty != 0 && self.rule("doWardenSpawning")
    }
    /// SculkShriekerBlockEntity.tryShriek.
    pub fn try_shriek(&mut self, c: [i32; 3], pi: Option<usize>) {
        let Some(pi) = pi else { return };
        if self.s.name(c[0], c[1], c[2]) != "sculk_shrieker" || self.shrieking(c) { return; }
        self.ents.boss.vib.warning.insert(c, 0);
        if !self.can_respond(c) || self.try_to_warn(c, pi) { let e = self.players[pi].eid; self.shriek(c, Some(e)); }
    }
    fn try_to_warn(&mut self, c: [i32; 3], pi: usize) -> bool { match self.try_warn(c, pi) { Some(i) => { self.ents.boss.vib.warning.insert(c, i); true } None => false } }
    /// SculkShriekerBlockEntity.shriek.
    fn shriek(&mut self, c: [i32; 3], source: Option<i32>) {
        let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        let u = crate::redstone::with(&self.d, st, "shrieking", "true");
        crate::redstone::level_set(&mut self.s, c, u, 2);
        crate::redstone::schedule_block(&mut self.s, c, u, 90);
        self.level_event(3007, c, 0);
        self.game_event_by(super::vibration::Ge::Shriek, super::vibration::center(c), source);
    }
    /// SculkShriekerBlock.tick's tryRespond.
    pub fn shrieker_respond(&mut self, c: [i32; 3]) {
        let w = self.ents.boss.vib.warning.get(&c).copied().unwrap_or(0);
        if !self.can_respond(c) || w <= 0 { return; }
        let summoned = w >= 4 && self.try_spawn_mob(Kind::Warden, "triggered", c, 20, 5, 6, Strategy::OnTopOfCollider).is_some();
        if !summoned && (1..=4).contains(&w) {
            // playWardenReplySound: three Mth.randomBetweenInclusive(level.random, -10, 10)
            for _ in 0..3 { let _ = self.s.rt.random.next_int_between_inclusive(-10, 10); }
        }
        self.apply_darkness_around(super::vibration::center(c), None, 40.0);
    }
    /// Warden.applyDarknessAround -> MobEffectUtil.addEffectToPlayersAround(DARKNESS 260, 0, display limit 200): the players it gave it to.
    pub fn apply_darkness_around(&mut self, v: [f64; 3], _source: Option<i32>, r: f64) -> Vec<usize> {
        let list: Vec<usize> = (0..self.players.len()).filter(|&i| {
            let p = &self.players[i];
            (p.gm == 0 || p.gm == 2) && super::super::dist2(p.pos, v) < r * r
                && p.fx.get(Eff::Darkness).map_or(true, |x| x.amp < 0 || x.dur != -1 && x.dur <= 199)
        }).collect();
        for &i in &list { self.player_add_effect(i, Inst::full(Eff::Darkness, 260, 0, false, false, true)); }
        list
    }
}
