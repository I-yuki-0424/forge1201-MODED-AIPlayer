//! The bot's body: mineflayer's physics plugin (lib/plugins/physics.js of mineflayer 4.39: the tick, the position / look / position_look /
//! flying packets, the one-second forced update, the server teleport and its confirm, explosion knockback, the controls and their
//! entity_action packets, `look`), the bot's own `entity_velocity`, the health plugin's alive / death / respawn request and the held-slot
//! echo, with the native physics (src/native/physics, through aipcore) and its sprint notice (src/native/index.js `wirePhysics`) and the fall
//! guard (src/build/fallguard.js) in the tick, in that wrapping order.
//!
//! Time: mineflayer reads two clocks. `Clock::now` is `performance.now()` as src/transport/time_scale.js scales it (milliseconds of game time;
//! the forced update compares it), `Clock::wall` is `Date.now()` (the respawn delay). The host passes both; the corpus replay reconstructs them.

use super::conv::{
    clamp, delta_yaw, from_notch_velocity, from_notchian_pitch, from_notchian_yaw,
    to_notchian_pitch, to_notchian_yaw,
};
use super::facts::{Facts, GameMode};
use super::fallguard::{FallGuard, Move};
use super::physics::{Controls, Entity, Key, Physics};
use crate::data::Registry;
use crate::proto::v767::{play_c, play_s};
use aipcore::table::Table;
use aipcore::world::World;

pub use play_s::Packet as Out;

/// The two clocks of one moment (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub now: f64,
    pub wall: f64,
}

const PHYSICS_INTERVAL_MS: f64 = 50.0;
const PHYSICS_TIMESTEP: f64 = PHYSICS_INTERVAL_MS / 1000.0;
/// prismarine-physics' yawSpeed and pitchSpeed (the native physics keeps mineflayer's Physics object and replaces only simulatePlayer)
const YAW_SPEED: f64 = 3.0;
const PITCH_SPEED: f64 = 3.0;

/// physics.js `lastSent` (the packet object mineflayer reuses; `time` is the `now` of the last position update).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LastSent {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub time: f64,
}

/// A position_look the teleport handler holds back after a death (physics.js: 1500 ms setTimeout).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Delayed {
    at: f64,
    pos: [f64; 3],
    yaw: f64,
    pitch: f64,
    on_ground: bool,
}

/// What one call of [`Body::tick`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticked {
    /// the physics stepped (mineflayer emits `physicsTick`: the action layer's clock)
    pub stepped: bool,
    /// the fall guard held the body back in this step
    pub guarded: bool,
    /// the position update is due (the second half of the tick, [`Body::tick_update`])
    pub update: bool,
}

/// One bot's body. Created at the play `login` ([`Body::login`]); fed the packets it owns ([`Body::packet`]); ticked at the server's rate.
#[derive(Clone, Debug)]
pub struct Body {
    pub entity_id: i32,
    /// `bot.entity` (position, velocity, look, ground and collision flags) and `bot.jumpTicks` / `bot.jumpQueued`
    pub entity: Entity,
    /// mineflayer's `controlState`
    pub controls: Controls,
    pub physics: Physics,
    /// the fall guard (installed at spawn for work bots; `None` = not installed)
    pub guard: Option<FallGuard>,
    /// `bot.quickBarSlot` (`None` = uninitialised, as mineflayer's null)
    pub quick_bar_slot: Option<i32>,
    /// the health plugin's `bot.isAlive`
    pub alive: bool,
    /// `bot.usingHeldItem`
    pub using_held_item: bool,
    /// the client is in the play state (`bot._client.state === 'play'`)
    pub playing: bool,
    /// mineflayer's createBot option `respawn` (default true): ask to respawn on death
    pub auto_respawn: bool,
    /// `bot.entity.eyeHeight`: 1.62, 1.27 while the server's metadata says the bot crouches (entities.js entityCrouch / entityUncrouch);
    /// `bot.lookAt` (and so `bot.dig`) aims from it
    pub eye_height: f64,
    /// `bot.entity.crouching` (the last shared-flags metadata of the bot's own entity)
    pub crouching: bool,
    should_use_physics: bool,
    last_sent: LastSent,
    last_sent_yaw: Option<f64>,
    last_sent_pitch: Option<f64>,
    dead_ticks: u32,
    respawn_timer: f64,
    delayed: Option<Delayed>,
    /// src/native/index.js `told`: what the server was last told about sprinting
    told_sprint: bool,
    /// mineflayer's inventory plugin `sequence` (use_item)
    pub(crate) use_sequence: i32,
}

impl Body {
    /// A body for a registry (the version's physics). Not playing until [`Body::login`].
    pub fn new(reg: &Registry) -> Body {
        Body {
            entity_id: 0,
            entity: Entity::default(),
            controls: Controls::default(),
            physics: Physics::v1_21_1(reg),
            guard: None,
            quick_bar_slot: None,
            alive: true,
            using_held_item: false,
            playing: false,
            auto_respawn: true,
            eye_height: 1.62,
            crouching: false,
            should_use_physics: false,
            last_sent: LastSent::default(),
            last_sent_yaw: None,
            last_sent_pitch: None,
            dead_ticks: 21,
            respawn_timer: 0.0,
            delayed: None,
            told_sprint: false,
            use_sequence: 0,
        }
    }

    pub fn last_sent(&self) -> &LastSent {
        &self.last_sent
    }
    pub fn uses_physics(&self) -> bool {
        self.should_use_physics
    }
    pub fn last_sent_look(&self) -> (Option<f64>, Option<f64>) {
        (self.last_sent_yaw, self.last_sent_pitch)
    }

    // ---- events

    /// The play `login`: mineflayer makes a fresh entity (entities plugin) and stops the physics until the first teleport (physics plugin).
    pub fn login(&mut self, entity_id: i32) {
        self.entity_id = entity_id;
        self.entity = Entity::default();
        self.eye_height = 1.62;
        self.crouching = false;
        self.playing = true;
        self.should_use_physics = false;
    }
    /// `start_configuration` (a proxy moving the client): no movement packets until the next teleport.
    pub fn start_configuration(&mut self) {
        self.playing = false;
        self.should_use_physics = false;
    }
    /// mineflayer's `mount` event (the bot became a passenger).
    pub fn mount(&mut self) {
        self.should_use_physics = false;
    }
    /// The inventory plugin's resets of `usingHeldItem` (held item changed in type or count, a cooldown on the held item).
    pub fn item_use_stopped(&mut self) {
        self.using_held_item = false;
    }

    /// A play packet the body owns (others are ignored): position (teleport), entity_velocity of the bot, explosion, update_health, respawn,
    /// held_item_slot, entity_status, start_configuration. `facts` gives the game mode (explosion) and whether the physics is enabled.
    pub fn packet(&mut self, p: &play_c::Packet, clock: &Clock, facts: &Facts, out: &mut Vec<Out>) {
        use play_c::Packet as P;
        match p {
            P::Login(l) => self.login(l.entity_id),
            P::Position(t) => self.teleport(t, clock, out),
            P::EntityVelocity(v) if v.entity_id == self.entity_id => {
                self.entity.vel = [
                    from_notch_velocity(v.velocity.x as f64),
                    from_notch_velocity(v.velocity.y as f64),
                    from_notch_velocity(v.velocity.z as f64),
                ];
            }
            P::Explosion(x) => {
                if facts.physics_enabled && facts.game_mode != GameMode::Creative {
                    self.entity.vel[0] += x.player_motion_x as f64;
                    self.entity.vel[1] += x.player_motion_y as f64;
                    self.entity.vel[2] += x.player_motion_z as f64;
                }
            }
            P::UpdateHealth(h) => self.health(h.health as f64, clock, out),
            P::Respawn(_) => {
                self.alive = false;
                self.should_use_physics = false;
            }
            P::HeldItemSlot(h) => self.set_quick_bar_slot(h.slot as i32, out),
            P::EntityStatus(_) => self.using_held_item = false,
            P::EntityMetadata(m) if m.entity_id == self.entity_id => {
                use crate::proto::v767::types::EntityMetadataEntryValue as V;
                // shared flags (key 0): bit 2 = crouching; an uncrouch only after a crouch (entities.js)
                if let Some(e) = m.metadata.iter().find(|e| e.key == 0) {
                    if let V::Byte(f) = e.value {
                        if f & 2 != 0 {
                            self.crouching = true;
                            self.eye_height = 1.27;
                        } else if self.crouching {
                            self.crouching = false;
                            self.eye_height = 1.62;
                        }
                    }
                }
            }
            P::StartConfiguration(_) => self.start_configuration(),
            _ => {}
        }
    }

    /// The health plugin's update_health: death (physics off, the respawn delay armed) and the respawn request; alive again on health > 0.
    pub fn health(&mut self, health: f64, clock: &Clock, out: &mut Vec<Out>) {
        if health <= 0.0 {
            if self.alive {
                self.alive = false;
                self.should_use_physics = false;
                self.respawn_timer = clock.wall;
            }
            if !self.auto_respawn {
                return;
            }
            self.respawn(out);
        } else if !self.alive {
            self.alive = true;
        }
    }

    /// `bot.respawn()`: the client_command, when dead.
    pub fn respawn(&mut self, out: &mut Vec<Out>) {
        if self.alive {
            return;
        }
        out.push(Out::ClientCommand(play_s::ClientCommand {
            action_id: play_s::ClientCommandActionId::PERFORM_RESPAWN,
        }));
    }

    /// The server teleport (physics.js `position` handler, the 1.20.5+ bit-flags path).
    fn teleport(&mut self, t: &play_c::Position, clock: &Clock, out: &mut Vec<Out>) {
        let f = t.flags.0;
        let e = &mut self.entity;
        e.vel = [
            if f & 1 != 0 { e.vel[0] } else { 0.0 },
            if f & 2 != 0 { e.vel[1] } else { 0.0 },
            if f & 4 != 0 { e.vel[2] } else { 0.0 },
        ];
        e.pos = [
            if f & 1 != 0 { e.pos[0] + t.x } else { t.x },
            if f & 2 != 0 { e.pos[1] + t.y } else { t.y },
            if f & 4 != 0 { e.pos[2] + t.z } else { t.z },
        ];
        let new_yaw = (if f & 8 != 0 {
            to_notchian_yaw(e.yaw)
        } else {
            0.0
        }) + t.yaw as f64;
        let new_pitch = (if f & 16 != 0 {
            to_notchian_pitch(e.pitch)
        } else {
            0.0
        }) + t.pitch as f64;
        e.yaw = from_notchian_yaw(new_yaw);
        e.pitch = from_notchian_pitch(new_pitch);
        e.on_ground = false;
        out.push(Out::TeleportConfirm(play_s::TeleportConfirm {
            teleport_id: t.teleport_id,
        }));
        if self.respawn_timer > 0.0 && clock.wall - self.respawn_timer < 2000.0 {
            self.respawn_timer = 0.0;
            self.delayed = Some(Delayed {
                at: clock.wall + 1500.0,
                pos: self.entity.pos,
                yaw: new_yaw,
                pitch: new_pitch,
                on_ground: self.entity.on_ground,
            });
            return;
        }
        let pos = self.entity.pos;
        let og = self.entity.on_ground;
        self.send_position_look(pos, new_yaw, new_pitch, og, out);
        self.should_use_physics = true;
        self.entity.jump_ticks = 0.0;
        self.last_sent_yaw = Some(self.entity.yaw);
        self.last_sent_pitch = Some(self.entity.pitch);
    }

    /// Fires the position_look held back after a death once its time has come (the setTimeout of physics.js).
    pub fn poll(&mut self, clock: &Clock, out: &mut Vec<Out>) {
        if let Some(d) = self.delayed {
            if clock.wall >= d.at {
                self.delayed = None;
                self.send_position_look(d.pos, d.yaw, d.pitch, d.on_ground, out);
                self.should_use_physics = true;
                self.entity.jump_ticks = 0.0;
                self.last_sent_yaw = Some(self.entity.yaw);
                self.last_sent_pitch = Some(self.entity.pitch);
            }
        }
    }
    /// When the held-back position_look is due (wall clock), if one is.
    pub fn due(&self) -> Option<f64> {
        self.delayed.map(|d| d.at)
    }

    // ---- inputs

    /// `bot.setControlState(key, v)` (with the native physics' sprint bookkeeping): jump queues a jump, sprint and sneak tell the server.
    pub fn set_control(&mut self, k: Key, v: bool, out: &mut Vec<Out>) {
        if self.controls.get(k) == v {
            return;
        }
        if k == Key::Sprint {
            self.told_sprint = v;
        }
        self.controls.set(k, v);
        match k {
            Key::Jump if v => self.entity.jump_queued = true,
            Key::Sprint => out.push(self.entity_action(if v { 3 } else { 4 })),
            Key::Sneak => out.push(self.entity_action(if v { 0 } else { 1 })),
            _ => {}
        }
    }

    fn entity_action(&self, id: i32) -> Out {
        Out::EntityAction(play_s::EntityAction {
            entity_id: self.entity_id,
            action_id: play_s::EntityActionActionId(id),
            jump_boost: 0,
        })
    }

    /// `bot.look(yaw, pitch, force)`: the change is rounded to the mouse sensitivity's steps; with `force` the next packet carries the look at
    /// once, otherwise it turns at most 0.15 rad per tick (updatePosition). Returns whether anything changed (mineflayer returns early).
    pub fn look(&mut self, yaw: f64, pitch: f64, force: bool) -> bool {
        let sensitivity = from_notchian_pitch(0.15);
        let yaw_change =
            aipcore::jsmath::round((yaw - self.entity.yaw) / sensitivity) * sensitivity;
        let pitch_change =
            aipcore::jsmath::round((pitch - self.entity.pitch) / sensitivity) * sensitivity;
        if yaw_change == 0.0 && pitch_change == 0.0 {
            return false;
        }
        self.entity.yaw += yaw_change;
        self.entity.pitch += pitch_change;
        if force {
            self.last_sent_yaw = Some(yaw);
            self.last_sent_pitch = Some(pitch);
        }
        true
    }

    /// The outcome of a `look` whose resulting angles are already known (a replay of a recording, which holds the entity's angles after the
    /// look, not its target): the entity takes them exactly; with `force` the next packet carries them. Same packets as [`Body::look`] with the
    /// original target whenever target and result are within a factor of two of each other (their difference is then exact).
    pub fn set_look(&mut self, yaw: f64, pitch: f64, force: bool) {
        self.entity.yaw = yaw;
        self.entity.pitch = pitch;
        if force {
            self.last_sent_yaw = Some(yaw);
            self.last_sent_pitch = Some(pitch);
        }
    }

    /// `bot.setQuickBarSlot(slot)` (0..8): the held_item_slot packet when it changes. The held item itself is the inventory's.
    pub fn set_quick_bar_slot(&mut self, slot: i32, out: &mut Vec<Out>) {
        if !(0..9).contains(&slot) || self.quick_bar_slot == Some(slot) {
            return;
        }
        self.quick_bar_slot = Some(slot);
        out.push(Out::HeldItemSlot(play_s::HeldItemSlot {
            slot_id: slot as i16,
        }));
    }

    // ---- the tick

    /// One physics tick (physics.js `tickPhysics`): the step (native physics, its sprint notice, the fall guard) when the physics is on, then
    /// the position update. `world` is what the bot's own mineflayer world holds (a `Snapshot::snapshot_for(bot)` taken for this tick).
    pub fn tick<W: World>(
        &mut self,
        clock: &Clock,
        reg: &Registry,
        table: &Table,
        world: &mut W,
        facts: &Facts,
        out: &mut Vec<Out>,
    ) -> Ticked {
        let r = self.tick_step(reg, table, world, facts, out);
        if r.update {
            self.tick_update(clock, out);
        }
        r
    }

    /// The first half of [`Body::tick`]: the step. mineflayer emits `physicsTick` here, and its synchronous listeners (reflexes, the
    /// recorder) run before the second half, [`Body::tick_update`], which the caller runs when `update` is set.
    pub fn tick_step<W: World>(
        &mut self,
        reg: &Registry,
        table: &Table,
        world: &mut W,
        facts: &Facts,
        out: &mut Vec<Out>,
    ) -> Ticked {
        let mut r = Ticked::default();
        if !self.playing || !self.entity.pos[0].is_finite() {
            return r;
        }
        let p = self.entity.pos;
        if world
            .state(
                p[0].floor() as i32,
                p[1].floor() as i32,
                p[2].floor() as i32,
            )
            .is_none()
        {
            return r;
        }
        if facts.physics_enabled && self.should_use_physics {
            r.guarded = self.step(reg, table, world, facts, out);
            r.stepped = true;
        }
        r.update = self.should_use_physics;
        r
    }

    /// The second half of [`Body::tick`]: physics.js `updatePosition` (after the `physicsTick` listeners).
    pub fn tick_update(&mut self, clock: &Clock, out: &mut Vec<Out>) {
        if self.should_use_physics {
            self.update_position(clock.now, out);
        }
    }

    /// simulatePlayer as wrapped on a work bot: the fall guard around the sprint notice around the native step.
    fn step<W: World>(
        &mut self,
        reg: &Registry,
        table: &Table,
        world: &mut W,
        facts: &Facts,
        out: &mut Vec<Out>,
    ) -> bool {
        let from = self.entity.pos;
        let st = self.physics.simulate(
            table,
            &mut *world,
            &mut self.entity,
            &self.controls,
            facts,
            self.using_held_item,
        );
        if st.sprinting != self.told_sprint {
            self.told_sprint = st.sprinting;
            out.push(self.entity_action(if st.sprinting { 3 } else { 4 }));
        }
        let flying_mode = matches!(facts.game_mode, GameMode::Creative | GameMode::Spectator);
        match &mut self.guard {
            Some(g) => {
                let e = &mut self.entity;
                g.check(
                    reg,
                    world,
                    Move {
                        from,
                        in_water: e.in_water,
                        in_lava: e.in_lava,
                        elytra_flying: e.elytra_flying,
                        flying_mode,
                        pos: &mut e.pos,
                        vel: &mut e.vel,
                    },
                )
            }
            None => false,
        }
    }

    /// physics.js `isEntityRemoved`: no packets from 20 ticks after death on.
    fn entity_removed(&mut self) -> bool {
        if self.alive {
            self.dead_ticks = 0;
        }
        if !self.alive && self.dead_ticks <= 20 {
            self.dead_ticks += 1;
        }
        self.dead_ticks >= 20
    }

    /// physics.js `updatePosition`.
    fn update_position(&mut self, now: f64, out: &mut Vec<Out>) {
        if self.entity_removed() {
            return;
        }
        if !self.entity.pos[0].is_finite() {
            return;
        }
        let d_yaw = delta_yaw(self.entity.yaw, self.last_sent_yaw.unwrap_or(0.0));
        let d_pitch = self.entity.pitch - self.last_sent_pitch.unwrap_or(0.0);
        let max_yaw = PHYSICS_TIMESTEP * YAW_SPEED;
        let max_pitch = PHYSICS_TIMESTEP * PITCH_SPEED;
        let ly = self.last_sent_yaw.unwrap_or(0.0) + clamp(-max_yaw, d_yaw, max_yaw);
        let lp = self.last_sent_pitch.unwrap_or(0.0) + clamp(-max_pitch, d_pitch, max_pitch);
        self.last_sent_yaw = Some(ly);
        self.last_sent_pitch = Some(lp);
        let yaw = to_notchian_yaw(ly) as f32 as f64;
        let pitch = to_notchian_pitch(lp) as f32 as f64;
        let pos = self.entity.pos;
        let og = self.entity.on_ground;
        let l = self.last_sent;
        let pos_updated = l.x != pos[0]
            || l.y != pos[1]
            || l.z != pos[2]
            || aipcore::jsmath::round((now - l.time) / PHYSICS_INTERVAL_MS) * PHYSICS_INTERVAL_MS
                >= 1000.0;
        let look_updated = l.yaw != yaw || l.pitch != pitch;
        if pos_updated && look_updated {
            self.send_position_look(pos, yaw, pitch, og, out);
            self.last_sent.time = now;
        } else if pos_updated {
            self.send_position(pos, og, out);
            self.last_sent.time = now;
        } else if look_updated {
            self.send_look(yaw, pitch, og, out);
        } else if og != l.on_ground {
            out.push(Out::Flying(play_s::Flying { on_ground: og }));
        }
        self.last_sent.on_ground = og;
    }

    fn finite(p: &[f64; 3]) -> bool {
        p.iter().all(|v| v.is_finite())
    }

    fn send_position(&mut self, pos: [f64; 3], og: bool, out: &mut Vec<Out>) {
        if !Self::finite(&pos) {
            return;
        }
        self.last_sent.x = pos[0];
        self.last_sent.y = pos[1];
        self.last_sent.z = pos[2];
        self.last_sent.on_ground = og;
        out.push(Out::Position(play_s::Position {
            x: pos[0],
            y: pos[1],
            z: pos[2],
            on_ground: og,
        }));
    }

    fn send_look(&mut self, yaw: f64, pitch: f64, og: bool, out: &mut Vec<Out>) {
        self.last_sent.yaw = yaw;
        self.last_sent.pitch = pitch;
        self.last_sent.on_ground = og;
        out.push(Out::Look(play_s::Look {
            yaw: yaw as f32,
            pitch: pitch as f32,
            on_ground: og,
        }));
    }

    fn send_position_look(
        &mut self,
        pos: [f64; 3],
        yaw: f64,
        pitch: f64,
        og: bool,
        out: &mut Vec<Out>,
    ) {
        if !Self::finite(&pos) {
            return;
        }
        self.last_sent.x = pos[0];
        self.last_sent.y = pos[1];
        self.last_sent.z = pos[2];
        self.last_sent.yaw = yaw;
        self.last_sent.pitch = pitch;
        self.last_sent.on_ground = og;
        out.push(Out::PositionLook(play_s::PositionLook {
            x: pos[0],
            y: pos[1],
            z: pos[2],
            yaw: yaw as f32,
            pitch: pitch as f32,
            on_ground: og,
        }));
    }
}
