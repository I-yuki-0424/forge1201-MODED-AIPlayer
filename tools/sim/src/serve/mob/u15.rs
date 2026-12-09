//! Unit U15's smaller leftovers of the mob families (docs/proposed/fabric-engine/unit-U15.md), on the level's random (Sim.rt.random):
//!   TurtleEggBlock.stepOn (not while stepping carefully: 1 in 100) and fallOn (not a Zombie: 1 in 3) -> destroyEgg (canDestroyEgg: a
//!     living entity but a turtle or a bat; a mob only with mobGriefing) -> decreaseEggs (the break sound's pitch draw; the last egg:
//!     Level.destroyBlock with levelEvent 2001 and BLOCK_DESTROY; else EGGS - 1 with flags 2, BLOCK_DESTROY and levelEvent 2001);
//!   ShulkerBoxBlockEntity.startOpen / stopOpen: openCount, CONTAINER_OPEN at the first opener and CONTAINER_CLOSE whenever it drops to 0
//!     or below, each with the sound's pitch draw (not for spectators);
//!   AbstractArrow.doKnockback with punch on a player: Entity.push(d x 0.6 x (1 - knockback resistance) along the arrow's horizontal motion,
//!     0.1 up) joins the hurt's velocity packet (hurtMarked);
//!   Projectile.tick's PROJECTILE_SHOOT (hasBeenShot) of arrows, tridents and thrown potions;
//!   LeashFenceKnotEntity's ClientboundAddEntityPacket (the block position, data 0) to the players within its tracking range (10 chunks)
//!     and its removal.
//! Not modelled: the block event 1 of the shulker box (the lid's animation), the sounds themselves.
use super::track::Ev;
use super::{Kind, Server};
use crate::redstone::{self as rs, Effect};
use std::collections::{HashMap, HashSet};

type P = [i32; 3];

/// The shulker boxes' open counts and the knots the clients were sent.
#[derive(Default)]
pub struct Store { pub shulker_opens: HashMap<P, i32>, pub knots_sent: HashSet<i32>, pub shot: HashSet<i32> }

/// Who steps or falls on a block: a player (sneaking or not) or a mob of a kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who { Player { sneak: bool }, Mob(Kind) }

impl Server {
    /// TurtleEggBlock.stepOn.
    pub fn turtle_egg_step_on(&mut self, who: Who, c: P) {
        if matches!(who, Who::Player { sneak: true }) { return; }
        self.destroy_egg(who, c, 100);
    }
    /// TurtleEggBlock.fallOn's destroyEgg (before Block.fallOn's damage).
    pub fn turtle_egg_fall_on(&mut self, who: Who, c: P) {
        if let Who::Mob(k) = who { if super::undead::zombie_like(k) { return; } }
        self.destroy_egg(who, c, 3);
    }
    /// TurtleEggBlock.destroyEgg / canDestroyEgg / decreaseEggs.
    fn destroy_egg(&mut self, who: Who, c: P, chance: i32) {
        let can = match who { Who::Mob(Kind::Turtle | Kind::Bat) => false, Who::Mob(_) => self.rule("mobGriefing"), Who::Player { .. } => true };
        if !can { return; }
        if self.s.rt.random.next_int_b(chance) != 0 { return; }
        let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
        if self.d.block(st).name != "turtle_egg" { return; }
        let _pitch = self.s.rt.random.next_float();
        let i: i32 = rs::pr(&self.d, st, "eggs").parse().unwrap_or(1);
        let centre = super::boss::vibration::center(c);
        if i <= 1 {
            // Level.destroyBlock(pos, false): levelEvent 2001, the cell's fluid as a block, BLOCK_DESTROY
            self.s.rs.out.push(Effect::LevelEvent(2001, c, st));
            let f = crate::fluid::legacy_block(&mut self.s, c);
            if rs::level_set(&mut self.s, c, f, 3) { self.game_event(super::boss::vibration::Ge::BlockDestroy, centre, None, Some(st)); }
        } else {
            let ns = rs::with(&self.d, st, "eggs", &(i - 1).to_string());
            rs::level_set(&mut self.s, c, ns, 2);
            self.game_event(super::boss::vibration::Ge::BlockDestroy, centre, None, Some(st));
            self.s.rs.out.push(Effect::LevelEvent(2001, c, st));
        }
    }

    /// Projectile.tick, first of all: PROJECTILE_SHOOT at the projectile with its owner as the source, once (hasBeenShot).
    pub fn projectile_shot(&mut self, id: i32, pos: [f64; 3], owner: Option<i32>) {
        if self.ents.u15.shot.len() > 4096 {
            let live: HashSet<i32> = self.ents.arrows.iter().map(|a| a.id).chain(self.ents.thrown.potions.iter().map(|p| p.id))
                .chain(self.ents.neth.balls.iter().map(|b| b.id)).chain(self.ents.boss.shots.iter().map(|b| b.id)).chain(self.ents.ill.snowballs.iter().map(|b| b.id))
                .chain(self.ents.spits.iter().map(|b| b.id)).chain(self.ents.end.bullets.iter().map(|b| b.id)).collect();
            self.ents.u15.shot.retain(|i| live.contains(i) || *i == id);
        }
        if !self.ents.u15.shot.insert(id) { return; }
        self.game_event_by(super::boss::vibration::Ge::ProjectileShoot, pos, owner);
    }

    /// ShulkerBoxBlockEntity.startOpen (`open`) / stopOpen by a player who is not a spectator.
    pub fn shulker_open_close(&mut self, pi: usize, c: P, open: bool) {
        if self.players[pi].gm == 3 || !self.name_at(c).ends_with("shulker_box") { return; }
        let n = self.ents.u15.shulker_opens.entry(c).or_insert(0);
        if open { if *n < 0 { *n = 0; } *n += 1; } else { *n -= 1; }
        let n = *n;
        let ev = if open && n == 1 { super::boss::vibration::Ge::ContainerOpen } else if !open && n <= 0 { super::boss::vibration::Ge::ContainerClose } else { return };
        let eid = self.players[pi].eid;
        self.game_event_by(ev, super::boss::vibration::center(c), Some(eid));
        // level.playSound(null, worldPosition, SHULKER_BOX_OPEN / CLOSE, BLOCKS, 0.5, nextFloat * 0.1 + 0.9) at the block's centre (unit h-sound)
        let pitch = self.s.rt.random.next_float() * 0.1f32 + 0.9f32;
        self.play_sound(None, [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5], if open { "block.shulker_box.open" } else { "block.shulker_box.close" }, super::super::sound::BLOCKS, 0.5, pitch);
    }

    /// AbstractArrow.doKnockback with punch from the owner's bow, for a player hit: Entity.push adds to the velocity the hurt sends.
    pub fn arrow_punch_player(&mut self, owner: Option<i32>, vel: [f64; 3], pi: usize) {
        let bow = owner.and_then(|o| self.ents.get(o)).and_then(|m| if m.equip[0].as_ref().map_or(false, |i| i.id == "bow") { m.equip[0].clone() } else { m.equip[1].clone() });
        let d = bow.as_ref().map_or(0, |b| b.level("punch")) as f64;
        if d <= 0.0 { return; }
        let e = (1.0 - self.players[pi].inv[5..9].iter().flatten().map(|i| super::armor_of(&i.id).2).sum::<f64>()).max(0.0);
        let l = (vel[0] * vel[0] + vel[2] * vel[2]).sqrt();
        let n = if l < 1.0E-4 { [0.0, 0.0] } else { [vel[0] / l, vel[2] / l] };
        let v = [n[0] * d * 0.6 * e, n[1] * d * 0.6 * e];
        if v[0] * v[0] + v[1] * v[1] <= 0.0 { return; }
        let eid = self.players[pi].eid;
        let from = self.ents.ev.iter().rposition(|x| matches!(x, Ev::Damage(id, ..) if *id == eid)).unwrap_or(0);
        let hit = self.ents.ev.iter_mut().skip(from).rev().find_map(|x| match x { Ev::Velocity(id, w) if *id == eid => Some(w), _ => None });
        match hit { Some(w) => { w[0] += v[0]; w[1] += 0.1; w[2] += v[1]; } None => self.ents.ev.push(Ev::Velocity(eid, [v[0], 0.1, v[1]])) }
    }

    /// The knots' pairing: LeashFenceKnotEntity.getAddEntityPacket (the fence's block position, data 0) within 10 chunks; a removed or
    /// swept knot leaves the clients.
    pub fn track_knots(&mut self) {
        let knots: Vec<(i32, P, bool)> = self.ents.leash.knots.iter().map(|k| (k.id, k.pos, k.removed)).collect();
        for v in 0..self.players.len() {
            for &(id, p, removed) in &knots {
                let w = !removed && self.watches(v, [p[0] as f64 + 0.5, p[1] as f64 + 0.375, p[2] as f64 + 0.5], 10);
                let has = self.players[v].tracking.contains(&id);
                if w && !has { self.spawn_object_to(v, id, "leash_knot", [p[0] as f64, p[1] as f64, p[2] as f64], [0.0; 3], 0.0, 0.0, 0); self.ents.u15.knots_sent.insert(id); }
                else if !w && has { self.destroy_for(v, id); }
            }
        }
        let gone: Vec<i32> = self.ents.u15.knots_sent.iter().copied().filter(|id| !knots.iter().any(|k| k.0 == *id)).collect();
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } self.ents.u15.knots_sent.remove(&id); }
    }
}

#[cfg(test)]
#[path = "u15_tests.rs"]
mod tests;
