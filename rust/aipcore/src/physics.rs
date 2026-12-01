//! Player physics: src/native/physics/player.js (one client tick of the vanilla player movement), ported line by line so that it agrees with the JS to
//! the bit (and through it with the server's traces, tests/golden_native). Same order of calls, the same float roundings (`f` where the JS frounds),
//! the same cell order in every loop. Block facts come from the table (physics/view.rs), cells through [`World`].
//!
//! The state travels as f64s in the layout of [`State::read`] / [`State::write`] (mirrored in src/native/physics/core.js).

// `!(a < b)` is kept where the JS writes it: it differs from `a >= b` for NaN, and parity is the point.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod mth;
pub mod shapes;
pub mod view;

use crate::flags::*;
use crate::table::Table;
use crate::world::World;
use mth::{clamp, cos, f, fl, jmax, jmin, jsign, sin, DEG};
use shapes::{collide_with_shapes, deflate, expand_towards, intersects, large, mv, range, Bx};
use view::{
    own_height, Facts, Fluid, View, Who, K_BED, K_BERRY, K_BUBBLE, K_COBWEB, K_HONEY, K_LADDER,
    K_POWDER, K_SCAFFOLD, K_SLIME, K_TRAPDOOR,
};

// the game's float constants, as doubles
const C098: f64 = 0.98f32 as f64;
const C091: f64 = 0.91f32 as f64;
const C08: f64 = 0.8f32 as f64;
const C09: f64 = 0.9f32 as f64;
const C002: f64 = 0.02f32 as f64;
const C0546: f64 = 0.54600006f32 as f64;
const C0216: f64 = 0.21600002f32 as f64;
const C0026: f64 = 0.025999999f32 as f64;
const C015: f64 = 0.15f32 as f64;
const C06: f64 = 0.6f32 as f64;
const C03: f64 = 0.3f32 as f64;
const C004: f64 = 0.04f32 as f64;
const C0005: f64 = 0.05f32 as f64;
const C02: f64 = 0.2f32 as f64;
const C01: f64 = 0.1f32 as f64;
const C066: f64 = 0.66f32 as f64;
const C1EM5: f64 = 1e-5f32 as f64;
const C0500001: f64 = 0.500001f32 as f64;
const WIDTH: f64 = 0.6;
const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)]; // north, east, south, west

/// Version features (src/native/physics/versions.js), as bits.
#[derive(Clone, Copy, Default)]
pub struct Feat {
    pub edge_probe: bool,
    pub jump_keeps: bool,
    pub step_candidates: bool,
    pub mth_double: bool,
    pub normalised_input: bool,
}
impl Feat {
    pub fn from_bits(b: u32) -> Feat {
        Feat {
            edge_probe: b & 1 != 0,
            jump_keeps: b & 2 != 0,
            step_candidates: b & 4 != 0,
            mth_double: b & 8 != 0,
            normalised_input: b & 16 != 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Pose {
    #[default]
    Standing,
    Crouching,
    Swimming,
}
impl Pose {
    fn height(self) -> f64 {
        match self {
            Pose::Standing => 1.8,
            Pose::Crouching => 1.5,
            Pose::Swimming => 0.6,
        }
    }
    fn eye(self) -> f64 {
        match self {
            Pose::Standing => 1.62f32 as f64,
            Pose::Crouching => 1.27f32 as f64,
            Pose::Swimming => 0.4f32 as f64,
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Keys {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sprint: bool,
    pub sneak: bool,
}

/// player.js `fresh()`: every field the tick reads or writes.
#[derive(Clone, Debug)]
pub struct State {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub horizontal_collision: bool,
    pub minor_horizontal_collision: bool,
    pub vertical_collision: bool,
    pub fall_distance: f64,
    pub pose: Pose,
    pub sprinting: bool,
    pub swimming: bool,
    pub was_touching_water: bool,
    pub eye_fluid: u8, // 0 none, 1 water, 2 lava
    pub was_eye_in_water: bool,
    pub fh_water: f64,
    pub fh_lava: f64,
    pub no_jump_delay: f64,
    pub stuck: Option<[f64; 3]>,
    pub supporting: Option<[i32; 3]>,
    pub on_ground_no_blocks: bool,
    pub first_tick: bool,
    pub in_powder_snow: bool,
    pub keys: Keys,
    pub using_item: bool,
    pub food: f64,
    // attributes: movementSpeed jumpStrength gravity stepHeight sneakingSpeed waterMovementEfficiency movementEfficiency
    pub attr: [f64; 7],
    /// The server's movement speed modifiers without its sprint modifier: (amount, operation).
    pub mods: Vec<(f64, f64)>,
    // effects: jumpBoost slowFalling levitation dolphinsGrace
    pub effects: [f64; 4],
    pub walks_on_powder_snow: bool,
    pub ultra_warm: bool,
    pub min_y: f64,
    /// Impulses set directly (zza, xxa, sprinting, sneak, jumping).
    pub imp: Option<(f64, f64, bool, bool, bool)>,
}

impl Default for State {
    fn default() -> Self {
        State {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
            horizontal_collision: false,
            minor_horizontal_collision: false,
            vertical_collision: false,
            fall_distance: 0.0,
            pose: Pose::Standing,
            sprinting: false,
            swimming: false,
            was_touching_water: false,
            eye_fluid: 0,
            was_eye_in_water: false,
            fh_water: 0.0,
            fh_lava: 0.0,
            no_jump_delay: 0.0,
            stuck: None,
            supporting: None,
            on_ground_no_blocks: false,
            first_tick: false,
            in_powder_snow: false,
            keys: Keys::default(),
            using_item: false,
            food: 20.0,
            attr: [0.1, 0.42, 0.08, 0.6, 0.3, 0.0, 0.0],
            mods: Vec::new(),
            effects: [0.0; 4],
            walks_on_powder_snow: false,
            ultra_warm: false,
            min_y: -64.0,
            imp: None,
        }
    }
}

/// The number of f64 slots before the modifier pairs.
pub const SLOTS: usize = 63;

impl State {
    /// From the f64 layout: 0..8 x y z vx vy vz yaw pitch, 8 onGround, 9 horizontalCollision, 10 minorHorizontalCollision, 11 verticalCollision,
    /// 12 fallDistance, 13 pose (0 standing, 1 crouching, 2 swimming), 14 sprinting, 15 swimming, 16 wasTouchingWater, 17 eyeFluid (0, 1 water, 2 lava),
    /// 18 wasEyeInWater, 19 fluidHeight.water, 20 fluidHeight.lava, 21 noJumpDelay, 22 has stuck, 23..26 stuck, 26 has supporting, 27..30 supporting,
    /// 30 onGroundNoBlocks, 31 firstTick, 32 inPowderSnow, 33..40 keys F B L R J S N, 40 usingItem, 41 food, 42..49 attributes, 49..53 effects,
    /// 53 walksOnPowderSnow, 54 ultraWarm, 55 minY, 56 has imp, 57 zza, 58 xxa, 59 sprinting, 60 sneak, 61 jumping, 62 modifier count, then pairs.
    pub fn read(a: &[f64]) -> Option<State> {
        if a.len() < SLOTS {
            return None;
        }
        let b = |i: usize| a[i] != 0.0;
        let n = a[62] as usize;
        if a.len() < SLOTS + 2 * n {
            return None;
        }
        Some(State {
            x: a[0],
            y: a[1],
            z: a[2],
            vx: a[3],
            vy: a[4],
            vz: a[5],
            yaw: a[6],
            pitch: a[7],
            on_ground: b(8),
            horizontal_collision: b(9),
            minor_horizontal_collision: b(10),
            vertical_collision: b(11),
            fall_distance: a[12],
            pose: match a[13] as u32 {
                1 => Pose::Crouching,
                2 => Pose::Swimming,
                _ => Pose::Standing,
            },
            sprinting: b(14),
            swimming: b(15),
            was_touching_water: b(16),
            eye_fluid: a[17] as u8,
            was_eye_in_water: b(18),
            fh_water: a[19],
            fh_lava: a[20],
            no_jump_delay: a[21],
            stuck: b(22).then(|| [a[23], a[24], a[25]]),
            supporting: b(26).then(|| [a[27] as i32, a[28] as i32, a[29] as i32]),
            on_ground_no_blocks: b(30),
            first_tick: b(31),
            in_powder_snow: b(32),
            keys: Keys {
                forward: b(33),
                back: b(34),
                left: b(35),
                right: b(36),
                jump: b(37),
                sprint: b(38),
                sneak: b(39),
            },
            using_item: b(40),
            food: a[41],
            attr: a[42..49].try_into().ok()?,
            effects: a[49..53].try_into().ok()?,
            walks_on_powder_snow: b(53),
            ultra_warm: b(54),
            min_y: a[55],
            imp: b(56).then(|| (a[57], a[58], b(59), b(60), b(61))),
            mods: a[SLOTS..SLOTS + 2 * n]
                .chunks(2)
                .map(|p| (p[0], p[1]))
                .collect(),
        })
    }

    /// Into the same layout (the first [`SLOTS`] slots, no modifiers).
    pub fn write(&self, o: &mut Vec<f64>) {
        let b = |v: bool| if v { 1.0 } else { 0.0 };
        let st = self.stuck.unwrap_or([0.0; 3]);
        let sp = self.supporting.unwrap_or([0; 3]);
        let k = self.keys;
        let imp = self.imp.unwrap_or((0.0, 0.0, false, false, false));
        o.extend_from_slice(&[
            self.x,
            self.y,
            self.z,
            self.vx,
            self.vy,
            self.vz,
            self.yaw,
            self.pitch,
            b(self.on_ground),
            b(self.horizontal_collision),
            b(self.minor_horizontal_collision),
            b(self.vertical_collision),
            self.fall_distance,
            self.pose as u32 as f64,
            b(self.sprinting),
            b(self.swimming),
            b(self.was_touching_water),
            self.eye_fluid as f64,
            b(self.was_eye_in_water),
            self.fh_water,
            self.fh_lava,
            self.no_jump_delay,
            b(self.stuck.is_some()),
            st[0],
            st[1],
            st[2],
            b(self.supporting.is_some()),
            sp[0] as f64,
            sp[1] as f64,
            sp[2] as f64,
            b(self.on_ground_no_blocks),
            b(self.first_tick),
            b(self.in_powder_snow),
            b(k.forward),
            b(k.back),
            b(k.left),
            b(k.right),
            b(k.jump),
            b(k.sprint),
            b(k.sneak),
            b(self.using_item),
            self.food,
        ]);
        o.extend_from_slice(&self.attr);
        o.extend_from_slice(&self.effects);
        o.extend_from_slice(&[
            b(self.walks_on_powder_snow),
            b(self.ultra_warm),
            self.min_y,
            b(self.imp.is_some()),
            imp.0,
            imp.1,
            b(imp.2),
            b(imp.3),
            b(imp.4),
            self.mods.len() as f64,
        ]);
    }
}

fn box_of(s: &State, pose: Pose) -> Bx {
    let h = pose.height();
    [
        s.x - WIDTH / 2.0,
        s.y,
        s.z - WIDTH / 2.0,
        s.x + WIDTH / 2.0,
        s.y + h,
        s.z + WIDTH / 2.0,
    ]
}

/// AttributeInstance.calculateValue over the server's modifiers plus the sprint modifier, clamped to 0..1024, as a float.
fn speed_value(s: &State) -> f64 {
    let sprint = [(0.3, 2.0)];
    let mods = || {
        s.mods
            .iter()
            .chain(if s.sprinting { &sprint[..] } else { &[] })
    };
    let mut add = 0.0;
    for m in mods() {
        if m.1 == 0.0 {
            add += m.0;
        }
    }
    let d = s.attr[0] + add;
    let mut e = d;
    let mut mul_base = 0.0;
    for m in mods() {
        if m.1 == 1.0 {
            mul_base += m.0;
        }
    }
    e += d * mul_base;
    let mut mul_total = 1.0;
    for m in mods() {
        if m.1 == 2.0 {
            mul_total *= 1.0 + m.0;
        }
    }
    e *= mul_total;
    f(jmax(0.0, jmin(1024.0, e)))
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if d < 1e-4 {
        [0.0; 3]
    } else {
        [v[0] / d, v[1] / d, v[2] / d]
    }
}

#[inline]
fn hd(a: [f64; 3]) -> f64 {
    a[0] * a[0] + a[2] * a[2]
}

/// One tick (player.js Tick) over a world and a table.
pub struct Tick<'t, W: World> {
    feat: Feat,
    view: View<'t, W>,
    xxa: f64,
    zza: f64,
    buf: Vec<Bx>,
}

/// One client tick of `s` (mutated) in `world`.
pub fn step<W: World>(feat: Feat, table: &Table, world: W, s: &mut State) {
    let mut t = Tick {
        feat,
        view: View::new(world, table, (fl(s.x), fl(s.y), fl(s.z))),
        xxa: 0.0,
        zza: 0.0,
        buf: Vec::new(),
    };
    t.step(s);
}

impl<W: World> Tick<'_, W> {
    // ---- world queries
    fn who(s: &State) -> Who {
        Who {
            y: s.y,
            descending: s.keys.sneak,
            fall_distance: s.fall_distance,
            walks_on_powder_snow: s.walks_on_powder_snow,
        }
    }

    /// S.blockBoxes with the shapes as `s` sees them, into `out`.
    fn boxes_into(&mut self, s: &State, q: &Bx, out: &mut Vec<Bx>) {
        out.clear();
        let who = Self::who(s);
        let (x0, x1) = range(q[0], q[3]);
        let (y0, y1) = range(q[1], q[4]);
        let (z0, z1) = range(q[2], q[5]);
        for x in x0..=x1 {
            for z in z0..=z1 {
                for y in y0..=y1 {
                    let edge = (x == x0 || x == x1) as u32
                        + (y == y0 || y == y1) as u32
                        + (z == z0 || z == z1) as u32;
                    if edge >= 2 {
                        continue;
                    }
                    let sh = match self.view.shapes(x, y, z, &who) {
                        Some(sh) if !sh.is_empty() => sh,
                        _ => continue,
                    };
                    if edge == 1 && !large(sh) {
                        continue;
                    }
                    let (xf, yf, zf) = (x as f64, y as f64, z as f64);
                    for t in sh {
                        let w = [
                            t[0] + xf,
                            t[1] + yf,
                            t[2] + zf,
                            t[3] + xf,
                            t[4] + yf,
                            t[5] + zf,
                        ];
                        if intersects(&w, q) {
                            out.push(w);
                        }
                    }
                }
            }
        }
    }

    fn no_collision(&mut self, s: &State, q: &Bx) -> bool {
        let mut b = std::mem::take(&mut self.buf);
        self.boxes_into(s, q, &mut b);
        let r = b.is_empty();
        self.buf = b;
        r
    }

    fn contains_any_liquid(&mut self, q: &Bx) -> bool {
        for x in fl(q[0])..q[3].ceil() as i32 {
            for y in fl(q[1])..q[4].ceil() as i32 {
                for z in fl(q[2])..q[5].ceil() as i32 {
                    if self.view.fluid(x, y, z).is_some() {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn is_free(&mut self, s: &State, dx: f64, dy: f64, dz: f64) -> bool {
        let q = mv(&box_of(s, s.pose), dx, dy, dz);
        self.no_collision(s, &q) && !self.contains_any_liquid(&q)
    }

    fn in_block(&mut self, s: &State) -> Option<Facts> {
        self.view.at(fl(s.x), fl(s.y), fl(s.z))
    }

    /// Entity.getOnPos(f).
    fn on_pos(&mut self, s: &State, fd: f64) -> [i32; 3] {
        if let Some(p) = s.supporting {
            if !(fd > 1e-5) {
                return p;
            }
            let d = self.view.at(p[0], p[1], p[2]);
            return if fd <= 0.5 && d.is_some_and(|d| d.has(PH_FENCE_LIKE)) {
                p
            } else {
                [p[0], fl(s.y - fd), p[2]]
            };
        }
        [fl(s.x), fl(s.y - fd), fl(s.z)]
    }

    fn below_affecting(&mut self, s: &State) -> [i32; 3] {
        self.on_pos(s, C0500001)
    }

    /// FluidState.getHeight.
    fn fluid_height_at(&mut self, x: i32, y: i32, z: i32, fl: Fluid) -> f64 {
        match self.view.fluid(x, y + 1, z) {
            Some(up) if up.lava == fl.lava => 1.0,
            _ => f(fl.amount / 9.0),
        }
    }

    /// FlowingFluid.getFlow, normalised.
    fn flow(&mut self, x: i32, y: i32, z: i32, fl: Fluid) -> [f64; 3] {
        let own = own_height(Some(fl));
        let (mut dx, mut dz) = (0.0, 0.0);
        for (sx, sz) in DIRS {
            let n = self.view.fluid(x + sx, y, z + sz);
            if n.is_some_and(|n| n.lava != fl.lava) {
                continue;
            }
            let mut h = own_height(n);
            let mut g = 0.0;
            if h == 0.0 {
                let nb = self.view.at(x + sx, y, z + sz);
                if !nb.is_some_and(|d| d.has(PH_BLOCKS_MOTION)) {
                    let b = self.view.fluid(x + sx, y - 1, z + sz);
                    if b.is_none_or(|b| b.lava == fl.lava) {
                        h = own_height(b);
                        if h > 0.0 {
                            g = f(own - f(h - f(0.8888889)));
                        }
                    }
                }
            } else if h > 0.0 {
                g = f(own - h);
            }
            if g != 0.0 {
                dx += sx as f64 * g;
                dz += sz as f64 * g;
            }
        }
        let mut v = [dx, 0.0, dz];
        if fl.falling {
            for (sx, sz) in DIRS {
                if self.solid_face(x + sx, y, z + sz, fl)
                    || self.solid_face(x + sx, y + 1, z + sz, fl)
                {
                    v = norm(v);
                    v[1] -= 6.0;
                    break;
                }
            }
        }
        norm(v)
    }

    fn solid_face(&mut self, x: i32, y: i32, z: i32, fl: Fluid) -> bool {
        if self.view.fluid(x, y, z).is_some_and(|n| n.lava == fl.lava) {
            return false;
        }
        self.view
            .at(x, y, z)
            .is_some_and(|d| d.has(FULL_CUBE) && !d.has(PH_ICE))
    }

    // ---- Entity.baseTick parts
    fn fluid_push(&mut self, s: &mut State, lava: bool, scale: f64) -> bool {
        let bb = deflate(&box_of(s, s.pose), 0.001);
        let (i, j, k, l, m, n) = (
            fl(bb[0]),
            bb[3].ceil() as i32,
            fl(bb[1]),
            bb[4].ceil() as i32,
            fl(bb[2]),
            bb[5].ceil() as i32,
        );
        let (mut e, mut touching, mut vx, mut vy, mut vz, mut o) =
            (0.0, false, 0.0, 0.0, 0.0, 0u32);
        for x in i..j {
            for y in k..l {
                for z in m..n {
                    let fl = match self.view.fluid(x, y, z) {
                        Some(fl) if fl.lava == lava => fl,
                        _ => continue,
                    };
                    let h = y as f64 + self.fluid_height_at(x, y, z, fl);
                    if h < bb[1] {
                        continue;
                    }
                    touching = true;
                    e = jmax(h - bb[1], e);
                    let mut w = self.flow(x, y, z, fl);
                    if e < 0.4 {
                        w = [w[0] * e, w[1] * e, w[2] * e];
                    }
                    vx += w[0];
                    vy += w[1];
                    vz += w[2];
                    o += 1;
                }
            }
        }
        let len = (vx * vx + vy * vy + vz * vz).sqrt();
        if len > 0.0 {
            if o > 0 {
                let of = o as f64;
                vx /= of;
                vy /= of;
                vz /= of;
            }
            vx *= scale;
            vy *= scale;
            vz *= scale;
            let len = (vx * vx + vy * vy + vz * vz).sqrt();
            if s.vx.abs() < 0.003 && s.vz.abs() < 0.003 && len < 0.0045000000000000005 {
                let k2 = 0.0045000000000000005 / len;
                vx *= k2;
                vy *= k2;
                vz *= k2;
            }
            s.vx += vx;
            s.vy += vy;
            s.vz += vz;
        }
        if lava {
            s.fh_lava = e;
        } else {
            s.fh_water = e;
        }
        touching
    }

    fn water_state(&mut self, s: &mut State) {
        if self.fluid_push(s, false, 0.014) {
            s.fall_distance = 0.0;
            s.was_touching_water = true;
        } else {
            s.was_touching_water = false;
        }
    }

    fn fluids_and_eyes(&mut self, s: &mut State) {
        s.fh_water = 0.0;
        s.fh_lava = 0.0;
        self.water_state(s);
        self.fluid_push(
            s,
            true,
            if s.ultra_warm {
                0.007
            } else {
                0.0023333333333333335
            },
        );
        s.was_eye_in_water = s.eye_fluid == 1;
        let ey = s.y + s.pose.eye() - f(0.11111111);
        let (bx, by, bz) = (fl(s.x), fl(ey), fl(s.z));
        s.eye_fluid = match self.view.fluid(bx, by, bz) {
            Some(fl) if by as f64 + self.fluid_height_at(bx, by, bz, fl) > ey => 1 + fl.lava as u8,
            _ => 0,
        };
        let feet = self.view.fluid(fl(s.x), fl(s.y), fl(s.z));
        s.swimming = if s.swimming {
            s.sprinting && s.was_touching_water
        } else {
            s.sprinting && s.was_eye_in_water && feet.is_some_and(|f| !f.lava)
        };
    }

    fn is_in_lava(s: &State) -> bool {
        !s.first_tick && s.fh_lava > 0.0
    }

    fn on_climbable(&mut self, s: &State) -> bool {
        let (x, y, z) = (fl(s.x), fl(s.y), fl(s.z));
        let d = match self.view.at(x, y, z) {
            Some(d) => d,
            None => return false,
        };
        if d.has(PH_CLIMBABLE) {
            return true;
        }
        if d.kind == K_TRAPDOOR && d.open() {
            return self
                .view
                .at(x, y - 1, z)
                .is_some_and(|b| b.kind == K_LADDER && b.facing() == d.facing());
        }
        false
    }

    // ---- LocalPlayer.aiStep: input and sprint
    fn input(&mut self, s: &mut State) -> (f64, f64) {
        let k = s.keys;
        let mut fwd: f64 = if k.forward == k.back {
            0.0
        } else if k.forward {
            1.0
        } else {
            -1.0
        };
        let mut left: f64 = if k.left == k.right {
            0.0
        } else if k.left {
            1.0
        } else {
            -1.0
        };
        let crouching =
            self.can_fit(s, Pose::Crouching) && (k.sneak || !self.can_fit(s, Pose::Standing));
        let slowly = crouching || (s.pose == Pose::Swimming && !s.was_touching_water);
        if self.feat.normalised_input && (fwd != 0.0 || left != 0.0) {
            let l = (fwd * fwd + left * left).sqrt();
            fwd = f(fwd / l);
            left = f(left / l);
        }
        if slowly {
            let m = f(s.attr[4]);
            fwd = f(fwd * m);
            left = f(left * m);
        }
        if s.using_item {
            fwd = f(fwd * C02);
            left = f(left * C02);
        }
        let (under_water, in_water) = (s.was_eye_in_water, s.was_touching_water);
        let impulse = if under_water { fwd > 1e-5 } else { fwd >= 0.8 };
        let food = s.food > 6.0;
        if !s.sprinting
            && k.sprint
            && impulse
            && food
            && !s.using_item
            && (!in_water || under_water)
        {
            s.sprinting = true;
        }
        if s.sprinting {
            let no_impulse = !(fwd > 1e-5) || !food;
            let stop = no_impulse
                || (s.horizontal_collision && !s.minor_horizontal_collision)
                || (in_water && !under_water);
            if s.swimming {
                if (!s.on_ground && !k.sneak && no_impulse) || !in_water {
                    s.sprinting = false;
                }
            } else if stop {
                s.sprinting = false;
            }
            if !k.sprint {
                s.sprinting = false;
            }
        }
        (fwd, left)
    }

    // ---- LivingEntity.travel and its parts
    fn move_relative(&self, s: &mut State, speed: f64, xxa: f64, zza: f64) {
        let lsq = xxa * xxa + zza * zza;
        if lsq < 1e-7 {
            return;
        }
        let (mut ix, mut iz) = (xxa, zza);
        if lsq > 1.0 {
            let l = lsq.sqrt();
            ix /= l;
            iz /= l;
        }
        ix *= speed;
        iz *= speed;
        let r = f(s.yaw * DEG);
        let (sn, cs) = (sin(r, self.feat.mth_double), cos(r, self.feat.mth_double));
        s.vx += ix * cs - iz * sn;
        s.vz += iz * cs + ix * sn;
    }

    fn friction_speed(s: &State, p: f64) -> f64 {
        if s.on_ground {
            let sp = speed_value(s);
            return f(sp * f(C0216 / f(f(p * p) * p)));
        }
        if s.sprinting {
            C0026
        } else {
            C002
        }
    }

    fn climb(&mut self, s: &mut State) {
        if !self.on_climbable(s) {
            return;
        }
        s.fall_distance = 0.0;
        s.vx = clamp(s.vx, -C015, C015);
        s.vz = clamp(s.vz, -C015, C015);
        let mut g = jmax(s.vy, -C015);
        let inb = self.in_block(s);
        if g < 0.0 && !inb.is_some_and(|d| d.kind == K_SCAFFOLD) && s.keys.sneak {
            g = 0.0;
        }
        s.vy = g;
    }

    fn fluid_falling(s: &mut State, d: f64, falling: bool) {
        if d != 0.0 && !s.sprinting {
            s.vy = if falling && (s.vy - 0.005).abs() >= 0.003 && (s.vy - d / 16.0).abs() < 0.003 {
                -0.003
            } else {
                s.vy - d / 16.0
            };
        }
    }

    fn travel(&mut self, s: &mut State, xxa: f64, zza: f64, jumping: bool) {
        let mut d = s.attr[2];
        let falling = s.vy <= 0.0;
        if falling && s.effects[1] > 0.0 {
            d = jmin(d, 0.01);
        }
        if s.swimming {
            let xr = f(s.pitch * DEG);
            let look = -sin(xr, self.feat.mth_double);
            let e = if look < -0.2 { 0.085 } else { 0.06 };
            let above = self.view.fluid(fl(s.x), fl(s.y + 1.0 - 0.1), fl(s.z));
            if look <= 0.0 || jumping || above.is_some() {
                s.vy += (look - s.vy) * e;
            }
        }
        if s.was_touching_water {
            let y0 = s.y;
            let mut fr = if s.sprinting { C09 } else { C08 };
            let mut g = C002;
            let mut h = f(s.attr[5]);
            if !s.on_ground {
                h = f(h * 0.5);
            }
            if h > 0.0 {
                fr = f(fr + f(f(C0546 - fr) * h));
                g = f(g + f(f(speed_value(s) - g) * h));
            }
            if s.effects[3] > 0.0 {
                fr = f(0.96);
            }
            self.move_relative(s, g, xxa, zza);
            self.do_move(s);
            if s.horizontal_collision && self.on_climbable(s) {
                s.vy = 0.2;
            }
            s.vx *= fr;
            s.vy *= C08;
            s.vz *= fr;
            Self::fluid_falling(s, d, falling);
            if s.horizontal_collision && self.is_free(s, s.vx, s.vy + C06 - s.y + y0, s.vz) {
                s.vy = C03;
            }
        } else if Self::is_in_lava(s) {
            let y0 = s.y;
            self.move_relative(s, C002, xxa, zza);
            self.do_move(s);
            if s.fh_lava <= 0.4 {
                s.vx *= 0.5;
                s.vy *= C08;
                s.vz *= 0.5;
                Self::fluid_falling(s, d, falling);
            } else {
                s.vx *= 0.5;
                s.vy *= 0.5;
                s.vz *= 0.5;
            }
            if d != 0.0 {
                s.vy += -d / 4.0;
            }
            if s.horizontal_collision && self.is_free(s, s.vx, s.vy + C06 - s.y + y0, s.vz) {
                s.vy = C03;
            }
        } else {
            let bp = self.below_affecting(s);
            let bd = self.view.at(bp[0], bp[1], bp[2]);
            let p = f(bd.map_or(0.6, |d| d.friction()));
            let fr = if s.on_ground { f(p * C091) } else { C091 };
            let sp = Self::friction_speed(s, p);
            self.move_relative(s, sp, xxa, zza);
            self.climb(s);
            self.do_move(s);
            if s.horizontal_collision || jumping {
                let inb = self.in_block(s);
                if self.on_climbable(s)
                    || (inb.is_some_and(|d| d.kind == K_POWDER) && s.walks_on_powder_snow)
                {
                    s.vy = 0.2;
                }
            }
            let mut q = s.vy;
            if s.effects[2] > 0.0 {
                q += (0.05 * s.effects[2] - s.vy) * 0.2;
            } else if bd.is_some() {
                q -= d;
            } else {
                q = if s.y > s.min_y { -0.1 } else { 0.0 };
            }
            s.vx *= fr;
            s.vy = q * C098;
            s.vz *= fr;
        }
    }

    // ---- Entity.move
    fn can_fall_at_least(&mut self, s: &State, dx: f64, dz: f64, h: f64) -> bool {
        let b = box_of(s, s.pose);
        let q = if self.feat.edge_probe {
            [
                b[0] + dx,
                b[1] - h - C1EM5,
                b[2] + dz,
                b[3] + dx,
                b[1],
                b[5] + dz,
            ]
        } else {
            mv(&b, dx, -h, dz)
        };
        self.no_collision(s, &q)
    }

    fn above_ground(&mut self, s: &State, step: f64) -> bool {
        if s.on_ground {
            return true;
        }
        if !(s.fall_distance < step) {
            return false;
        }
        if self.feat.edge_probe {
            return !self.can_fall_at_least(s, 0.0, 0.0, step - s.fall_distance);
        }
        let q = mv(&box_of(s, s.pose), 0.0, s.fall_distance - step, 0.0);
        !self.no_collision(s, &q)
    }

    fn back_off_from_edge(&mut self, s: &State, v: [f64; 3]) -> [f64; 3] {
        let step = f(s.attr[3]);
        if v[1] > 0.0 || !s.keys.sneak || !self.above_ground(s, step) {
            return v;
        }
        let (mut d, mut e) = (v[0], v[2]);
        if self.feat.edge_probe {
            let (h, i) = (jsign(d) * 0.05, jsign(e) * 0.05);
            while d != 0.0 && self.can_fall_at_least(s, d, 0.0, step) {
                if d.abs() <= 0.05 {
                    d = 0.0;
                    break;
                }
                d -= h;
            }
            while e != 0.0 && self.can_fall_at_least(s, 0.0, e, step) {
                if e.abs() <= 0.05 {
                    e = 0.0;
                    break;
                }
                e -= i;
            }
            while d != 0.0 && e != 0.0 && self.can_fall_at_least(s, d, e, step) {
                d = if d.abs() <= 0.05 { 0.0 } else { d - h };
                e = if e.abs() <= 0.05 { 0.0 } else { e - i };
            }
        } else {
            let step_off = |a: f64| {
                if (-0.05..0.05).contains(&a) {
                    0.0
                } else if a > 0.0 {
                    a - 0.05
                } else {
                    a + 0.05
                }
            };
            while d != 0.0 && self.can_fall_at_least(s, d, 0.0, step) {
                d = step_off(d);
            }
            while e != 0.0 && self.can_fall_at_least(s, 0.0, e, step) {
                e = step_off(e);
            }
            while d != 0.0 && e != 0.0 && self.can_fall_at_least(s, d, e, step) {
                d = step_off(d);
                e = step_off(e);
            }
        }
        [d, v[1], e]
    }

    fn collide_box(&mut self, s: &State, v: [f64; 3], b: Bx) -> [f64; 3] {
        let mut list = std::mem::take(&mut self.buf);
        self.boxes_into(s, &expand_towards(&b, v[0], v[1], v[2]), &mut list);
        let r = collide_with_shapes(v, b, &list);
        self.buf = list;
        r
    }

    fn collide(&mut self, s: &State, v: [f64; 3]) -> [f64; 3] {
        let bb = box_of(s, s.pose);
        let w = if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] == 0.0 {
            v
        } else {
            self.collide_box(s, v, bb)
        };
        let (cx, cy, cz) = (v[0] != w[0], v[1] != w[1], v[2] != w[2]);
        let step = f(s.attr[3]);
        if !(step > 0.0 && (s.on_ground || (cy && v[1] < 0.0)) && (cx || cz)) {
            return w;
        }
        if self.feat.step_candidates {
            let bb2 = if cy { mv(&bb, 0.0, w[1], 0.0) } else { bb };
            let mut q = expand_towards(&bb2, v[0], step, v[2]);
            if !cy {
                q = expand_towards(&q, 0.0, -C1EM5, 0.0);
            }
            let mut list = Vec::new();
            self.boxes_into(s, &q, &mut list);
            let skip = f(w[1]);
            let mut hs: Vec<f64> = Vec::new();
            for sh in &list {
                for yy in [sh[1], sh[4]] {
                    let h = f(yy - bb2[1]);
                    if !(h < 0.0) && h != skip && h <= step && !hs.contains(&h) {
                        hs.push(h);
                    }
                }
            }
            hs.sort_by(|a, b| a.total_cmp(b));
            for h in hs {
                let y = collide_with_shapes([v[0], h, v[2]], bb2, &list);
                if hd(y) > hd(w) {
                    return [y[0], y[1] - (bb[1] - bb2[1]), y[2]];
                }
            }
            return w;
        }
        let mut x = self.collide_box(s, [v[0], step, v[2]], bb);
        let y = self.collide_box(s, [0.0, step, 0.0], expand_towards(&bb, v[0], 0.0, v[2]));
        if y[1] < step {
            let z = self.collide_box(s, [v[0], 0.0, v[2]], mv(&bb, 0.0, y[1], 0.0));
            let zz = [z[0] + y[0], z[1] + y[1], z[2] + y[2]];
            if hd(zz) > hd(x) {
                x = zz;
            }
        }
        if hd(x) > hd(w) {
            let down = self.collide_box(s, [0.0, -x[1] + v[1], 0.0], mv(&bb, x[0], x[1], x[2]));
            return [x[0] + down[0], x[1] + down[1], x[2] + down[2]];
        }
        w
    }

    fn minor_collision(&self, s: &State, w: [f64; 3], xxa: f64, zza: f64) -> bool {
        let r = f(s.yaw * DEG);
        let (d, e) = (sin(r, self.feat.mth_double), cos(r, self.feat.mth_double));
        let g = xxa * e - zza * d;
        let h = zza * e + xxa * d;
        let i = g * g + h * h;
        let j = w[0] * w[0] + w[2] * w[2];
        if i < 1e-5 || j < 1e-5 {
            return false;
        }
        let k = g * w[0] + h * w[2];
        (k / (i * j).sqrt()).acos() < f(0.13962634)
    }

    fn find_support(&mut self, s: &State, q: &Bx) -> Option<[i32; 3]> {
        let mut best: Option<[i32; 3]> = None;
        let mut bd = f64::INFINITY;
        let who = Self::who(s);
        for x in fl(q[0] - 1e-7) - 1..=fl(q[3] + 1e-7) + 1 {
            for y in fl(q[1] - 1e-7) - 1..=fl(q[4] + 1e-7) + 1 {
                for z in fl(q[2] - 1e-7) - 1..=fl(q[5] + 1e-7) + 1 {
                    let (xf, yf, zf) = (x as f64, y as f64, z as f64);
                    let hit = match self.view.shapes(x, y, z, &who) {
                        Some(sh) => sh.iter().any(|t| {
                            intersects(
                                &[
                                    t[0] + xf,
                                    t[1] + yf,
                                    t[2] + zf,
                                    t[3] + xf,
                                    t[4] + yf,
                                    t[5] + zf,
                                ],
                                q,
                            )
                        }),
                        None => false,
                    };
                    if !hit {
                        continue;
                    }
                    let (a, b, c) = (xf + 0.5 - s.x, yf + 0.5 - s.y, zf + 0.5 - s.z);
                    let dd = a * a + b * b + c * c;
                    // BlockPos.compareTo: y, then z, then x
                    let later = best.is_some_and(|p| {
                        if y != p[1] {
                            y > p[1]
                        } else if z != p[2] {
                            z > p[2]
                        } else {
                            x > p[0]
                        }
                    });
                    if dd < bd || (dd == bd && (best.is_none() || later)) {
                        best = Some([x, y, z]);
                        bd = dd;
                    }
                }
            }
        }
        best
    }

    fn supporting_block(&mut self, s: &mut State, w: [f64; 3]) {
        if !s.on_ground {
            s.on_ground_no_blocks = false;
            s.supporting = None;
            return;
        }
        let b = box_of(s, s.pose);
        let below = [b[0], b[1] - 1e-6, b[2], b[3], b[1], b[5]];
        let mut p = self.find_support(s, &below);
        if p.is_none() && !s.on_ground_no_blocks {
            p = self.find_support(s, &mv(&below, -w[0], 0.0, -w[2]));
        }
        s.supporting = p;
        s.on_ground_no_blocks = p.is_none();
    }

    fn inside_blocks(&mut self, s: &mut State) {
        let b = box_of(s, s.pose);
        let e = C1EM5;
        let (x0, y0, z0, x1, y1, z1) = (
            fl(b[0] + e),
            fl(b[1] + e),
            fl(b[2] + e),
            fl(b[3] - e),
            fl(b[4] - e),
            fl(b[5] - e),
        );
        let feet = self.in_block(s);
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let d = match self.view.at(x, y, z) {
                        Some(d) => d,
                        None => continue,
                    };
                    match d.kind {
                        K_COBWEB => {
                            s.fall_distance = 0.0;
                            s.stuck = Some([0.25, C0005, 0.25]);
                        }
                        K_BERRY => {
                            s.fall_distance = 0.0;
                            s.stuck = Some([C08, 0.75, C08]);
                        }
                        K_POWDER => {
                            if feet.is_some_and(|f| f.kind == K_POWDER) {
                                s.fall_distance = 0.0;
                                s.stuck = Some([C09, 1.5, C09]);
                            }
                            s.in_powder_snow = true;
                        }
                        K_HONEY => {
                            let half = 0.4375 + WIDTH / 2.0;
                            let (xf, yf, zf) = (x as f64, y as f64, z as f64);
                            if !s.on_ground
                                && !(s.y > yf + 0.9375 - 1e-7)
                                && !(s.vy >= -0.08)
                                && ((xf + 0.5 - s.x).abs() + 1e-7 > half
                                    || (zf + 0.5 - s.z).abs() + 1e-7 > half)
                            {
                                if s.vy < -0.13 {
                                    let k = -0.05 / s.vy;
                                    s.vx *= k;
                                    s.vz *= k;
                                }
                                s.vy = -0.05;
                                s.fall_distance = 0.0;
                            }
                        }
                        K_BUBBLE => {
                            let down = d.drag();
                            if self.view.at(x, y + 1, z).is_some_and(|u| u.has(AIR)) {
                                s.vy = if down {
                                    jmax(-0.9, s.vy - 0.03)
                                } else {
                                    jmin(1.8, s.vy + 0.1)
                                };
                            } else {
                                s.vy = if down {
                                    jmax(-0.3, s.vy - 0.03)
                                } else {
                                    jmin(0.7, s.vy + 0.06)
                                };
                                s.fall_distance = 0.0;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Entity.getBlockSpeedFactor, lerped toward 1 by movement efficiency.
    fn speed_factor(&mut self, s: &State) -> f64 {
        let feet = self.in_block(s);
        let mut sf = feet.map_or(1.0, |d| d.speed());
        if !feet.is_some_and(|d| d.has(PH_SPEED_WATER)) && sf == 1.0 {
            let bp = self.below_affecting(s);
            sf = self.view.at(bp[0], bp[1], bp[2]).map_or(1.0, |d| d.speed());
        }
        let me = f(if s.attr[6].is_nan() { 0.0 } else { s.attr[6] });
        if me != 0.0 {
            f(sf + me * (1.0 - sf))
        } else {
            f(sf)
        }
    }

    fn do_move(&mut self, s: &mut State) {
        let mut v = [s.vx, s.vy, s.vz];
        if let Some(st) = s.stuck {
            if st[0] * st[0] + st[1] * st[1] + st[2] * st[2] > 1e-7 {
                v = [v[0] * st[0], v[1] * st[1], v[2] * st[2]];
                s.stuck = None;
                s.vx = 0.0;
                s.vy = 0.0;
                s.vz = 0.0;
            }
        }
        v = self.back_off_from_edge(s, v);
        let w = self.collide(s, v);
        if w[0] * w[0] + w[1] * w[1] + w[2] * w[2] > 1e-7 {
            s.x += w[0];
            s.y += w[1];
            s.z += w[2];
        }
        let bx = !((w[0] - v[0]).abs() < C1EM5);
        let bz = !((w[2] - v[2]).abs() < C1EM5);
        s.horizontal_collision = bx || bz;
        s.vertical_collision = v[1] != w[1];
        let below = s.vertical_collision && v[1] < 0.0;
        s.minor_horizontal_collision =
            s.horizontal_collision && self.minor_collision(s, w, self.xxa, self.zza);
        s.on_ground = below;
        self.supporting_block(s, w);
        let bp = self.on_pos(s, f(0.2));
        let bs = self.view.at(bp[0], bp[1], bp[2]);
        if !s.was_touching_water {
            self.water_state(s);
        }
        if s.on_ground {
            s.fall_distance = 0.0;
        } else if w[1] < 0.0 {
            s.fall_distance = f(s.fall_distance - f(w[1]));
        }
        if s.horizontal_collision {
            if bx {
                s.vx = 0.0;
            }
            if bz {
                s.vz = 0.0;
            }
        }
        let kind = bs.map_or(0, |d| d.kind);
        if v[1] != w[1] {
            if kind == K_SLIME && !s.keys.sneak {
                if s.vy < 0.0 {
                    s.vy = -s.vy;
                }
            } else if kind == K_BED && !s.keys.sneak {
                if s.vy < 0.0 {
                    s.vy = -s.vy * C066;
                }
            } else {
                s.vy = 0.0;
            }
        }
        if s.on_ground && kind == K_SLIME {
            let dd = s.vy.abs();
            if dd < 0.1 && !s.keys.sneak {
                let e = 0.4 + dd * 0.2;
                s.vx *= e;
                s.vz *= e;
            }
        }
        self.inside_blocks(s);
        let sf = self.speed_factor(s);
        s.vx *= sf;
        s.vz *= sf;
    }

    // ---- Player.updatePlayerPose
    fn can_fit(&mut self, s: &State, pose: Pose) -> bool {
        let q = deflate(&box_of(s, pose), 1e-7);
        self.no_collision(s, &q)
    }

    fn pose(&mut self, s: &mut State) {
        if !self.can_fit(s, Pose::Swimming) {
            return;
        }
        let want = if s.swimming {
            Pose::Swimming
        } else if s.keys.sneak {
            Pose::Crouching
        } else {
            Pose::Standing
        };
        s.pose = if self.can_fit(s, want) {
            want
        } else if self.can_fit(s, Pose::Crouching) {
            Pose::Crouching
        } else {
            Pose::Swimming
        };
    }

    pub fn step(&mut self, s: &mut State) {
        s.in_powder_snow = false;
        self.fluids_and_eyes(s);
        let (fwd, left) = match s.imp {
            Some((zza, xxa, sprinting, sneak, jumping)) => {
                s.sprinting = sprinting;
                s.keys.sneak = sneak;
                s.keys.jump = jumping;
                let z0 = |v: f64| if v.is_nan() { 0.0 } else { v };
                (f(z0(zza)), f(z0(xxa)))
            }
            None => self.input(s),
        };
        let jumping = s.keys.jump;
        if s.no_jump_delay > 0.0 {
            s.no_jump_delay -= 1.0;
        }
        if s.vx.abs() < 0.003 {
            s.vx = 0.0;
        }
        if s.vy.abs() < 0.003 {
            s.vy = 0.0;
        }
        if s.vz.abs() < 0.003 {
            s.vz = 0.0;
        }
        if jumping {
            let lava = Self::is_in_lava(s);
            let k = if lava { s.fh_lava } else { s.fh_water };
            let water = s.was_touching_water && k > 0.0;
            let l = 0.4;
            if !water || (s.on_ground && !(k > l)) {
                if !lava || (s.on_ground && !(k > l)) {
                    if (s.on_ground || (water && k <= l)) && s.no_jump_delay == 0.0 {
                        self.jump_from_ground(s);
                        s.no_jump_delay = 10.0;
                    }
                } else {
                    s.vy += C004;
                }
            } else {
                s.vy += C004;
            }
        } else {
            s.no_jump_delay = 0.0;
        }
        let xxa = f(left * C098);
        let zza = f(fwd * C098);
        self.xxa = xxa;
        self.zza = zza;
        self.travel(s, xxa, zza, jumping);
        self.pose(s);
        s.first_tick = false;
    }

    fn jump_from_ground(&mut self, s: &mut State) {
        let here = self.in_block(s);
        let bp = self.below_affecting(s);
        let below = self.view.at(bp[0], bp[1], bp[2]);
        let jf = match here {
            Some(h) if h.jump() != 1.0 => h.jump(),
            _ => below.map_or(1.0, |b| b.jump()),
        };
        let boost = if s.effects[0] > 0.0 {
            f(C01 * s.effects[0])
        } else {
            0.0
        };
        let p = f(f(f(s.attr[1]) * f(jf)) + boost);
        if p <= C1EM5 {
            return;
        }
        s.vy = if self.feat.jump_keeps {
            jmax(p, s.vy)
        } else {
            p
        };
        if s.sprinting {
            let r = f(s.yaw * DEG);
            s.vx += -sin(r, self.feat.mth_double) * 0.2;
            s.vz += cos(r, self.feat.mth_double) * 0.2;
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{fail, slice, table, with_out, HostWorld};

    /// One tick: `inp` holds the state in [`State::read`]'s layout; the state after the tick goes to the out buffer ([`State::write`]).
    ///
    /// # Safety
    /// `inp` from `alloc`, holding `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn physics_step(
        tab: u32,
        wid: u32,
        feat: u32,
        inp: *const f64,
        n: usize,
    ) -> i32 {
        let t = match table(tab) {
            Some(t) => t,
            None => return fail(-1, "physics: no such table"),
        };
        let mut s = match State::read(slice(inp, n)) {
            Some(s) => s,
            None => return fail(-2, "physics: state layout"),
        };
        // no out-buffer borrow is held across host calls (a JS exception in host_state unwinds through here)
        step(Feat::from_bits(feat), &t, HostWorld(wid), &mut s);
        with_out(|o| s.write(o));
        0
    }

    /// The sine table (the agreement test with mth.js).
    #[no_mangle]
    pub extern "C" fn physics_sin_table() -> i32 {
        with_out(|o| o.extend(mth::sin_table().iter().map(|&v| v as f64)));
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Grid;

    const AIR_S: u32 = 0;
    const STONE: u32 = 1;
    const ICE: u32 = 2;
    const WATER_S: u32 = 3;

    fn table() -> Table {
        let full = vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        let p0 = |fr: f64| fr * 1000.0 + 1000.0 * 1024.0 + 1000.0 * 1048576.0;
        Table::from_rows(&[
            (AIR | EMPTY_BOX, vec![(N_PHYS0, p0(0.6))], vec![]),
            (
                BLOCK_BOX | FULL_CUBE | PH_BLOCKS_MOTION,
                vec![(N_PHYS0, p0(0.6))],
                full.clone(),
            ),
            (
                BLOCK_BOX | FULL_CUBE | PH_BLOCKS_MOTION | PH_ICE,
                vec![(N_PHYS0, p0(0.98))],
                full,
            ),
            (
                WATER | PH_FLUID | PH_SPEED_WATER,
                vec![(N_PHYS0, p0(0.6)), (N_PHYS1, (8 << 4) as f64)],
                vec![],
            ),
        ])
    }

    fn floor(fill: u32) -> Grid {
        let mut g = Grid {
            fill: AIR_S,
            ..Grid::default()
        };
        for x in -40..=40 {
            for z in -40..=40 {
                g.set(x, 0, z, fill);
            }
        }
        g
    }

    fn feat() -> Feat {
        Feat::from_bits(1 | 2)
    }

    fn run(g: &mut Grid, s: &mut State, n: usize) -> Vec<[f64; 3]> {
        let t = table();
        (0..n)
            .map(|_| {
                step(feat(), &t, &mut *g, s);
                [s.x, s.y, s.z]
            })
            .collect()
    }

    #[test]
    fn walk_sprint_speeds() {
        for (sprint, want) in [(false, 4.317), (true, 5.612)] {
            let mut g = floor(STONE);
            let mut s = State {
                x: 0.5,
                y: 1.0,
                z: 0.5,
                yaw: 180.0,
                on_ground: true,
                ..State::default()
            };
            s.keys.forward = true;
            s.keys.sprint = sprint;
            let r = run(&mut g, &mut s, 80);
            let v = (r[79][2] - r[78][2]).abs() * 20.0;
            assert!((v - want).abs() < 0.002, "{v} vs {want}");
        }
    }

    #[test]
    fn jump_peak_and_fall() {
        let mut g = floor(STONE);
        let mut s = State {
            x: 0.5,
            y: 1.0,
            z: 0.5,
            on_ground: true,
            ..State::default()
        };
        s.keys.jump = true;
        let t = table();
        let mut peak: f64 = 0.0;
        for i in 0..12 {
            step(feat(), &t, &mut g, &mut s);
            if i == 0 {
                s.keys.jump = false;
            }
            peak = peak.max(s.y);
        }
        assert!((peak - 1.0 - 1.2522).abs() < 1e-4, "peak {peak}");
        assert!(s.on_ground && s.y == 1.0);
        let mut s = State {
            x: 0.5,
            y: 31.0,
            z: 0.5,
            ..State::default()
        };
        run(&mut g, &mut s, 60);
        assert!(s.on_ground && s.y == 1.0);
    }

    #[test]
    fn ice_slides_and_water_floats() {
        let mut g = floor(ICE);
        let mut s = State {
            x: 0.5,
            y: 1.0,
            z: 0.5,
            yaw: 180.0,
            on_ground: true,
            ..State::default()
        };
        s.keys.forward = true;
        run(&mut g, &mut s, 60);
        s.keys.forward = false;
        let z = s.z;
        run(&mut g, &mut s, 30);
        assert!(z - s.z > 1.5, "slid {}", z - s.z);
        let mut g = floor(STONE);
        for x in -4..=4 {
            for y in 1..=12 {
                for z in -4..=4 {
                    g.set(x, y, z, WATER_S);
                }
            }
        }
        let mut s = State {
            x: 0.5,
            y: 3.0,
            z: 0.5,
            ..State::default()
        };
        s.keys.jump = true;
        run(&mut g, &mut s, 20);
        assert!(s.was_touching_water && s.y > 4.0);
    }

    #[test]
    fn layout_round_trip() {
        let mut s = State {
            x: 1.5,
            stuck: Some([0.25, 0.05, 0.25]),
            supporting: Some([1, -2, 3]),
            pose: Pose::Crouching,
            ..State::default()
        };
        s.mods.push((0.2, 2.0));
        let mut o = Vec::new();
        s.write(&mut o);
        assert_eq!(o.len(), SLOTS);
        o[62] = 1.0;
        o.extend_from_slice(&[0.2, 2.0]);
        let r = State::read(&o).unwrap();
        assert_eq!(r.x, 1.5);
        assert_eq!(r.supporting, Some([1, -2, 3]));
        assert_eq!(r.pose, Pose::Crouching);
        assert_eq!(r.mods, vec![(0.2, 2.0)]);
        assert!(State::read(&o[..10]).is_none());
    }
}
