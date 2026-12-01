//! The native physics under the body: src/native/physics/index.js `Physics` (toNative / fromNative and the state it carries between ticks) over
//! `aipcore::physics::step` (the exact port of player.js), plus mineflayer's `PlayerState` (prismarine-physics) that the loop builds each tick.

use super::facts::{attr_value, Attr, Facts};
use crate::data::Registry;
use aipcore::physics::{self as ph, Feat, Keys, State};
use aipcore::table::Table;
use aipcore::world::World;

/// The movement keys (mineflayer's `controlState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sprint: bool,
    pub sneak: bool,
}

/// The keys in mineflayer's order (src/skills/body.js MOVE, mineflayer's controlState).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Sprint,
    Sneak,
}
pub const KEYS: [Key; 7] = [
    Key::Forward,
    Key::Back,
    Key::Left,
    Key::Right,
    Key::Jump,
    Key::Sprint,
    Key::Sneak,
];

impl Controls {
    pub fn get(&self, k: Key) -> bool {
        match k {
            Key::Forward => self.forward,
            Key::Back => self.back,
            Key::Left => self.left,
            Key::Right => self.right,
            Key::Jump => self.jump,
            Key::Sprint => self.sprint,
            Key::Sneak => self.sneak,
        }
    }
    pub fn set(&mut self, k: Key, v: bool) {
        match k {
            Key::Forward => self.forward = v,
            Key::Back => self.back = v,
            Key::Left => self.left = v,
            Key::Right => self.right = v,
            Key::Jump => self.jump = v,
            Key::Sprint => self.sprint = v,
            Key::Sneak => self.sneak = v,
        }
    }
}

/// mineflayer's `bot.entity` fields the physics reads and writes (prismarine-physics PlayerState in / apply out), plus `bot.jumpTicks` /
/// `bot.jumpQueued`. Fresh at login as prismarine-entity makes it: everything 0, onGround true, the flags undefined (= false).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entity {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    /// mineflayer radians
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub in_water: bool,
    pub in_lava: bool,
    pub in_web: bool,
    pub collided_h: bool,
    pub collided_v: bool,
    pub elytra_flying: bool,
    pub jump_ticks: f64,
    pub jump_queued: bool,
}

impl Default for Entity {
    fn default() -> Self {
        Entity {
            pos: [0.0; 3],
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            in_water: false,
            in_lava: false,
            in_web: false,
            collided_h: false,
            collided_v: false,
            elytra_flying: false,
            jump_ticks: 0.0,
            jump_queued: false,
        }
    }
}

/// The resources of the attributes the native physics reads (src/native/physics/index.js `keys`: `attributesByName[name].resource`; the name
/// `sneakingSpeed` has no entry in minecraft-data 1.21.1, so that one is never read).
const RES_MOVEMENT_SPEED: &str = "minecraft:generic.movement_speed";
/// ATTRS order of index.js, with the slot of `State::attr` each fills.
const ATTRS: [(Option<&str>, usize); 6] = [
    (Some("minecraft:generic.jump_strength"), 1),
    (Some("minecraft:generic.gravity"), 2),
    (Some("minecraft:generic.step_height"), 3),
    (None, 4),
    (Some("minecraft:generic.water_movement_efficiency"), 5),
    (Some("minecraft:generic.movement_efficiency"), 6),
];
/// SPRINT_IDS of core.js: the server's sprint modifier, which the tick applies from `sprinting` itself.
const SPRINT_IDS: [&str; 3] = [
    "662a6b8d-da3e-4c1c-8813-96ea6097278d",
    "minecraft:sprinting",
    "sprinting",
];

/// The effect ids prismarine-physics reads (by minecraft-data's names), resolved once per registry.
#[derive(Clone, Copy, Debug, Default)]
pub struct EffectIds {
    pub jump_boost: Option<u32>,
    pub slow_falling: Option<u32>,
    pub levitation: Option<u32>,
    pub dolphins_grace: Option<u32>,
}
impl EffectIds {
    pub fn of(reg: &Registry) -> EffectIds {
        let id = |n: &str| reg.effect_by_name(n).map(|e| e.id);
        EffectIds {
            jump_boost: id("JumpBoost"),
            slow_falling: id("SlowFalling"),
            levitation: id("Levitation"),
            dolphins_grace: id("DolphinsGrace"),
        }
    }
}

/// The physics of one bot: the version's features and what the game keeps between ticks that PlayerState does not carry (index.js `carry`).
#[derive(Clone, Debug)]
pub struct Physics {
    /// the version's features as aipcore's bits (`Feat::from_bits`)
    pub feat: u32,
    pub effects: EffectIds,
    /// fallDistance, pose, sprinting, swimming, eyeFluid, wasEyeInWater, fluidHeight, stuck, supporting, onGroundNoBlocks,
    /// minorHorizontalCollision, inPowderSnow (index.js CARRY) as the last tick left them.
    carry: State,
}

/// The result of one physics tick beyond the entity (fromNative's extra PlayerState fields).
#[derive(Clone, Copy, Debug, Default)]
pub struct Stepped {
    pub sprinting: bool,
}

impl Physics {
    /// For Minecraft 1.21.1 (data version 3955: edgeProbeBelowFeet and jumpKeepsUpwardSpeed, src/native/physics/versions.js).
    pub fn v1_21_1(reg: &Registry) -> Physics {
        Physics {
            feat: 1 | 2,
            effects: EffectIds::of(reg),
            carry: State::default(),
        }
    }

    pub fn carry(&self) -> &State {
        &self.carry
    }
    /// `reset()`: forget what was carried.
    pub fn reset(&mut self) {
        self.carry = State::default();
    }

    /// toNative(PlayerState(bot, controls)): the native state of this tick.
    pub fn to_native(&self, e: &Entity, c: &Controls, f: &Facts, using_item: bool) -> State {
        let mut s = State::default();
        let k = &self.carry;
        s.fall_distance = k.fall_distance;
        s.pose = k.pose;
        s.sprinting = k.sprinting;
        s.swimming = k.swimming;
        s.eye_fluid = k.eye_fluid;
        s.was_eye_in_water = k.was_eye_in_water;
        s.fh_water = k.fh_water;
        s.fh_lava = k.fh_lava;
        s.stuck = k.stuck;
        s.supporting = k.supporting;
        s.on_ground_no_blocks = k.on_ground_no_blocks;
        s.minor_horizontal_collision = k.minor_horizontal_collision;
        s.in_powder_snow = k.in_powder_snow;
        s.x = e.pos[0];
        s.y = e.pos[1];
        s.z = e.pos[2];
        s.vx = e.vel[0];
        s.vy = e.vel[1];
        s.vz = e.vel[2];
        const RAD: f64 = 180.0 / std::f64::consts::PI;
        s.yaw = ((std::f64::consts::PI - e.yaw) * RAD) as f32 as f64;
        s.pitch = (-e.pitch * RAD) as f32 as f64;
        s.on_ground = e.on_ground;
        s.was_touching_water = e.in_water;
        s.horizontal_collision = e.collided_h;
        s.no_jump_delay = e.jump_ticks;
        s.keys = Keys {
            forward: c.forward,
            back: c.back,
            left: c.left,
            right: c.right,
            jump: c.jump || e.jump_queued,
            sprint: c.sprint,
            sneak: c.sneak,
        };
        if let Some(ms) = f.attr(RES_MOVEMENT_SPEED) {
            s.attr[0] = ms.value;
            s.mods = mods_of(ms);
        }
        for (res, slot) in ATTRS {
            if let Some(r) = res {
                s.attr[slot] = attr_value(f.attr(r), s.attr[slot]);
            }
        }
        if f.depth_strider > 0.0 {
            s.attr[5] =
                aipcore::jsmath::max(s.attr[5], aipcore::jsmath::min(3.0, f.depth_strider) / 3.0);
        }
        s.effects = [
            f.effect_level(self.effects.jump_boost),
            f.effect_level(self.effects.slow_falling),
            f.effect_level(self.effects.levitation),
            f.effect_level(self.effects.dolphins_grace),
        ];
        s.food = f.food.unwrap_or(20.0);
        s.using_item = using_item;
        s.walks_on_powder_snow = f.feet_leather_boots;
        s.ultra_warm = f.ultra_warm;
        s.min_y = f.min_y;
        s
    }

    /// fromNative: the tick's result into the entity, and the carry kept.
    pub fn from_native(&mut self, s: &State, e: &mut Entity) -> Stepped {
        self.carry = s.clone();
        e.pos = [s.x, s.y, s.z];
        e.vel = [s.vx, s.vy, s.vz];
        e.on_ground = s.on_ground;
        e.in_water = s.was_touching_water;
        e.in_lava = !s.first_tick && s.fh_lava > 0.0;
        e.in_web = false;
        e.collided_h = s.horizontal_collision;
        e.collided_v = s.vertical_collision;
        e.jump_ticks = s.no_jump_delay;
        e.jump_queued = false;
        e.elytra_flying = false;
        Stepped {
            sprinting: s.sprinting,
        }
    }

    /// `simulatePlayer(new PlayerState(bot, controls), world)` with the native physics, written back into `e` (PlayerState.apply).
    pub fn simulate<W: World>(
        &mut self,
        table: &Table,
        world: W,
        e: &mut Entity,
        c: &Controls,
        f: &Facts,
        using_item: bool,
    ) -> Stepped {
        let mut s = self.to_native(e, c, f, using_item);
        ph::step(Feat::from_bits(self.feat), table, world, &mut s);
        self.from_native(&s, e)
    }
}

/// core.js `modsOf`: the server's movement speed modifiers without its sprint modifier.
fn mods_of(a: &Attr) -> Vec<(f64, f64)> {
    a.modifiers
        .iter()
        .filter(|m| !SPRINT_IDS.contains(&m.id.as_str()))
        .map(|m| (m.amount, m.operation as f64))
        .collect()
}
