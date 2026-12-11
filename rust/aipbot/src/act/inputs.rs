//! One input frame per tick: src/skills/body.js `Body` (here [`Inputs`]: one per command, as the JS makes one per command or per reflex call),
//! with the mineflayer helpers it calls (`swingArm`, `attack`, `useOn`, `activateItem`, `deactivateItem`) and the view geometry it aims with
//! (src/skills/geometry.js `viewDir`, `rayBox`, `raycast`, `entityBox`; the ray's boxes from src/skills/world.js `shapesOf`). The native dig
//! time (src/native/dig.js `botDigTime`, `destroyJs`) runs through `aipcore::dig::destroy` and the native table (bit-equal, data.md).
//!
//! A frame: movement keys (held = true), attack / use (held = true; edges matter), yaw / pitch (absolute, mineflayer radians; omitted =
//! unchanged), hotbar (0..8), drop (Q: one or the stack), swap (F), and `cell` (the work layer's blind dig / placement against a named face).

use super::body::{Body, Out};
use super::conv::{to_notchian_pitch, to_notchian_yaw};
use super::facts::{attr_value, Facts, GameMode};
use super::physics::{Key, KEYS};
use crate::data::{DigIndex, PropValue, Registry};
use crate::proto::v767::{play_s, types};
use aipcore::table::Table;
use aipcore::world::World;
use std::f64::consts::PI;

/// Standing eye height and the sneaking one the body uses (body.js: 1.62 from geometry.js, SNEAK_EYE 1.27).
pub const EYE: f64 = 1.62;
pub const SNEAK_EYE: f64 = 1.27;
pub const BLOCK_REACH: f64 = 4.5;
pub const ENTITY_REACH: f64 = 3.0;
/// After a finish-dig packet the client waits this many ticks (x the clock's rate) for the server's verdict.
pub const DIG_CONFIRM_TICKS: f64 = 20.0;
/// The protocol's faces: 0 down, 1 up, 2 north (-z), 3 south (+z), 4 west (-x), 5 east (+x).
pub const FACES: [[f64; 3]; 6] = [
    [0.0, -1.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, -1.0],
    [0.0, 0.0, 1.0],
    [-1.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
];
/// Entities the crosshair passes through (body.js UNHITTABLE).
const UNHITTABLE: [&str; 16] = [
    "item",
    "experience_orb",
    "arrow",
    "spectral_arrow",
    "trident",
    "snowball",
    "egg",
    "ender_pearl",
    "fishing_bobber",
    "area_effect_cloud",
    "marker",
    "falling_block",
    "item_display",
    "block_display",
    "text_display",
    "interaction",
];
/// world.js INTERACTIVE: (^|_)(name)$
const INTERACTIVE: [&str; 36] = [
    "chest",
    "barrel",
    "crafting_table",
    "furnace",
    "smoker",
    "door",
    "trapdoor",
    "fence_gate",
    "lever",
    "button",
    "bed",
    "anvil",
    "shulker_box",
    "hopper",
    "dispenser",
    "dropper",
    "brewing_stand",
    "enchanting_table",
    "loom",
    "grindstone",
    "stonecutter",
    "cartography_table",
    "smithing_table",
    "note_block",
    "redstone_wire",
    "repeater",
    "comparator",
    "daylight_detector",
    "bell",
    "lectern",
    "composter",
    "cake",
    "beacon",
    "sign",
    "hanging_sign",
    "button",
];

/// `(^|_)(word)$` for one word.
fn ends_word(name: &str, w: &str) -> bool {
    name == w || name.strip_suffix(w).is_some_and(|p| p.ends_with('_'))
}
/// world.js `isInteractive(name)`.
pub fn is_interactive(name: &str) -> bool {
    INTERACTIVE.iter().any(|w| ends_word(name, w))
}

/// A blind target (body.js `frame.cell`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `face ?? 1`
    pub face: Option<i32>,
    /// 0..1 inside the block; `None` = the middle of the face
    pub cursor: Option<[f64; 3]>,
}

/// Q: the held item, one or the whole stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    One,
    Stack,
}

/// One frame (keys not named are released; look and hotbar omitted = unchanged).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sprint: bool,
    pub sneak: bool,
    pub attack: bool,
    pub use_: bool,
    pub yaw: Option<f64>,
    pub pitch: Option<f64>,
    pub hotbar: Option<i32>,
    pub drop: Option<Drop>,
    pub swap: bool,
    pub cell: Option<Cell>,
}

impl Frame {
    fn key(&self, k: Key) -> bool {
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
}

/// Another entity as the crosshair sees it (mineflayer's `bot.entities`; pass them in ascending id order, the order `Object.values` gives).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target<'a> {
    pub id: i32,
    pub name: &'a str,
    pub pos: [f64; 3],
    /// 0 = unknown (the body takes 0.6)
    pub width: f64,
    /// 0 = unknown (the body takes 1.8)
    pub height: f64,
}

/// The held item as the body and the dig time read it (`bot.heldItem`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub item: u32,
    /// the efficiency enchantment level (src/native/dig.js `enchantLevel(held, 'efficiency')`)
    pub efficiency: f64,
}

/// What the body reads besides the bot's [`Body`].
pub struct Ctx<'a, W: World> {
    pub reg: &'a Registry,
    pub table: &'a Table,
    pub dig: &'a DigIndex,
    /// the bot's own view of the world (a snapshot for this frame)
    pub world: &'a mut W,
    pub entities: &'a [Target<'a>],
    /// the hotbar (`inventory.slots[36..45]`): the held item is the selected slot's (`bot.heldItem`), read when the body uses it, so a
    /// hotbar key, Q or F earlier in the same frame counts
    pub hotbar: [Option<Held>; 9],
    /// the hotbar stacks' counts (Q of one item empties a stack of one)
    pub counts: [u32; 9],
    /// the off-hand item (`inventory.slots[45]`): F puts it in the hand
    pub offhand: Option<Held>,
    /// the helmet (`inventory.slots[5]`) has aqua affinity
    pub helmet_aqua_affinity: bool,
    pub facts: &'a Facts<'a>,
    /// the clock's rate (time_scale.js `scale`)
    pub scale: f64,
}

impl<W: World> Ctx<'_, W> {
    /// `bot.heldItem`
    pub fn held(&self, body: &Body) -> Option<Held> {
        self.hotbar[body.quick_bar_slot.unwrap_or(0).clamp(0, 8) as usize]
    }
}

/// Changes of the inventory the client makes itself after Q and F (the server sends no slot update back; body.js updates its copy).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvChange {
    /// Q on window slot `slot`: the whole stack (`stack`) or one item (the stack is emptied when it holds one)
    DropHeld { slot: usize, stack: bool },
    /// F: window slots `main` and `off` (45) exchanged
    SwapHands { main: usize, off: usize },
}

/// What the crosshair hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Block {
        cell: [i32; 3],
        state: Option<u32>,
        face: i32,
        point: [f64; 3],
        dist: f64,
    },
    Entity {
        id: i32,
        dist: f64,
    },
}

/// The dig in progress (body.js `this.dig`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dig {
    pub pos: [i32; 3],
    pub face: i32,
    pub left: f64,
    /// the tick number of the finish packet, 0 = not finished
    pub finished: u64,
}

/// body.js `Body`: the frame applier of one command.
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub prev: Frame,
    pub dig: Option<Dig>,
    /// an item is in use (eating, drawing a bow)
    pub using: bool,
    pub tick_no: u64,
    /// what the crosshair hit in the last frame, one entry per look through it (attack, then use)
    pub hits: Vec<Option<Hit>>,
}

/// geometry.js `viewDir`.
pub fn view_dir(yaw: f64, pitch: f64) -> [f64; 3] {
    use super::jsmath::{cos, sin};
    let c = cos(pitch);
    [-sin(yaw) * c, sin(pitch), -cos(yaw) * c]
}

/// geometry.js `rayBox`: entry (t, face) of the ray `o` + t `d` into box `b`.
pub fn ray_box(o: [f64; 3], d: [f64; 3], b: [f64; 6]) -> Option<(f64, i32)> {
    let mut tmin = f64::NEG_INFINITY;
    let mut tmax = f64::INFINITY;
    let mut face = -1;
    for (i, neg, pos) in [(0usize, 4, 5), (1, 0, 1), (2, 2, 3)] {
        let (lo, hi) = (b[i], b[i + 3]);
        if d[i].abs() < 1e-12 {
            if o[i] < lo || o[i] > hi {
                return None;
            }
            continue;
        }
        let mut t1 = (lo - o[i]) / d[i];
        let mut t2 = (hi - o[i]) / d[i];
        let f = if d[i] > 0.0 { neg } else { pos };
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        if t1 > tmin {
            tmin = t1;
            face = f;
        }
        if t2 < tmax {
            tmax = t2;
        }
        if tmin > tmax {
            return None;
        }
    }
    if tmax < 0.0 {
        return None;
    }
    Some((aipcore::jsmath::max(tmin, 0.0), face))
}

fn js_sign(v: f64) -> f64 {
    aipcore::physics::mth::jsign(v)
}

/// geometry.js `raycast`: the first block shape the ray hits within `max`: (cell, face, t, point).
pub fn raycast(
    o: [f64; 3],
    d: [f64; 3],
    max: f64,
    shapes_at: &mut dyn FnMut(i32, i32, i32) -> Vec<[f64; 6]>,
) -> Option<([i32; 3], i32, f64, [f64; 3])> {
    let mut c = [
        o[0].floor() as i32,
        o[1].floor() as i32,
        o[2].floor() as i32,
    ];
    let step = [js_sign(d[0]), js_sign(d[1]), js_sign(d[2])];
    let next = |c: i32, k: usize| {
        let dk = if d[k] == 0.0 || d[k].is_nan() {
            1e-12
        } else {
            d[k]
        };
        (if step[k] > 0.0 {
            c as f64 + 1.0 - o[k]
        } else {
            o[k] - c as f64
        }) / dk.abs()
    };
    let truthy = |v: f64| v != 0.0 && !v.is_nan();
    let mut t_max = [0.0f64; 3];
    let mut t_delta = [0.0f64; 3];
    for k in 0..3 {
        t_max[k] = if truthy(d[k]) {
            next(c[k], k)
        } else {
            f64::INFINITY
        };
        t_delta[k] = if truthy(d[k]) {
            1.0 / d[k].abs()
        } else {
            f64::INFINITY
        };
    }
    for _ in 0..64 {
        let mut best: Option<(f64, i32)> = None;
        for s in shapes_at(c[0], c[1], c[2]) {
            let (x, y, z) = (c[0] as f64, c[1] as f64, c[2] as f64);
            let b = [x + s[0], y + s[1], z + s[2], x + s[3], y + s[4], z + s[5]];
            if let Some(h) = ray_box(o, d, b) {
                if best.is_none_or(|bb| h.0 < bb.0) {
                    best = Some(h);
                }
            }
        }
        if let Some((t, face)) = best {
            if t <= max {
                return Some((
                    c,
                    face,
                    t,
                    [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t],
                ));
            }
        }
        let k = if t_max[0] < t_max[1] {
            if t_max[0] < t_max[2] {
                0
            } else {
                2
            }
        } else if t_max[1] < t_max[2] {
            1
        } else {
            2
        };
        if t_max[k] > max {
            return None;
        }
        c[k] += step[k] as i32;
        t_max[k] += t_delta[k];
    }
    None
}

/// world.js `shapesOf(block)`: collision boxes, else the outline boxes the crosshair takes for levers, buttons, torches, fence gates, cobwebs.
pub fn shapes_of(reg: &Registry, state: u32) -> Vec<[f64; 6]> {
    if let Some(sh) = reg.shapes(state) {
        if !sh.is_empty() {
            return sh.to_vec();
        }
    }
    let n = reg.state_name(state);
    if ends_word(n, "lever") || ends_word(n, "button") {
        let prop = |k: &str| match reg.state_property(state, k) {
            Some(PropValue::Str(s)) => Some(s.to_string()),
            _ => None,
        };
        let face = prop("face");
        if face.as_deref() == Some("ceiling") {
            return vec![[0.25, 0.6, 0.25, 0.75, 1.0, 0.75]];
        }
        if face.as_deref() == Some("wall") {
            return vec![match prop("facing").as_deref() {
                Some("north") => [0.25, 0.2, 0.6, 0.75, 0.8, 1.0],
                Some("south") => [0.25, 0.2, 0.0, 0.75, 0.8, 0.4],
                Some("west") => [0.6, 0.2, 0.25, 1.0, 0.8, 0.75],
                Some("east") => [0.0, 0.2, 0.25, 0.4, 0.8, 0.75],
                _ => [0.25, 0.2, 0.25, 0.75, 0.8, 0.75],
            }];
        }
        return vec![[0.25, 0.0, 0.25, 0.75, 0.4, 0.75]];
    }
    if n.ends_with("torch") {
        return vec![[0.375, 0.0, 0.375, 0.625, 0.625, 0.625]];
    }
    if n.ends_with("fence_gate") {
        return vec![
            [0.0, 0.0, 0.375, 1.0, 1.0, 0.625],
            [0.375, 0.0, 0.0, 0.625, 1.0, 1.0],
        ];
    }
    if n == "cobweb" {
        return vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    }
    Vec::new()
}

fn pos(c: [i32; 3]) -> types::Position {
    types::Position {
        x: c[0],
        y: c[1],
        z: c[2],
    }
}

fn block_dig(status: i32, c: [i32; 3], face: i32) -> Out {
    if crate::bot::fall_trace() {
        eprintln!("[fall-trace] input dig status {status} at {c:?} face {face}");
    }
    Out::BlockDig(play_s::BlockDig {
        status,
        location: pos(c),
        face: face as i8,
        sequence: 0,
    })
}

/// mineflayer `swingArm()`
pub fn swing_arm() -> Out {
    Out::ArmAnimation(play_s::ArmAnimation { hand: 0 })
}

/// mineflayer `useEntity(target, leftClick)` without a point: use_entity with the sneak state (minecraft-protocol writes the absent hand of
/// an interact as 0).
pub fn use_entity(body: &Body, target: i32, mouse: i32) -> Out {
    Out::UseEntity(play_s::UseEntity {
        target,
        mouse,
        x: None,
        y: None,
        z: None,
        hand: if mouse == 0 || mouse == 2 {
            Some(0)
        } else {
            None
        },
        sneaking: body.controls.sneak,
    })
}

/// mineflayer `activateItem()`: the next sequence number, the look in the game's degrees.
pub fn activate_item(body: &mut Body, out: &mut Vec<Out>) {
    body.using_held_item = true;
    body.use_sequence += 1;
    out.push(Out::UseItem(play_s::UseItem {
        hand: 0,
        sequence: body.use_sequence,
        rotation: types::Vec2f {
            x: to_notchian_yaw(body.entity.yaw) as f32,
            y: to_notchian_pitch(body.entity.pitch) as f32,
        },
    }));
}

/// mineflayer `deactivateItem()`.
pub fn deactivate_item(body: &mut Body, out: &mut Vec<Out>) {
    out.push(block_dig(5, [0, 0, 0], 0));
    body.using_held_item = false;
}

/// src/native/dig.js `botDigTime(block)` in milliseconds (Infinity: never breaks).
pub fn dig_time<W: World>(body: &Body, ctx: &mut Ctx<W>, state: u32) -> f64 {
    let e = &body.entity;
    let eye = ctx.world.state(
        e.pos[0].floor() as i32,
        (e.pos[1] + 1.62).floor() as i32,
        e.pos[2].floor() as i32,
    );
    let eye_in_water = eye.is_some_and(|s| {
        let n = ctx.reg.state_name(s);
        n == "water"
            || n == "bubble_column"
            || matches!(
                ctx.reg.state_property(s, "waterlogged"),
                Some(PropValue::Bool(true))
            )
    });
    if ctx.facts.game_mode == GameMode::Creative {
        return 0.0;
    }
    let held = ctx.held(body);
    let (speed, harvest) = ctx.dig.tool(ctx.reg, held.map(|h| h.item));
    let level = |n: &str| {
        ctx.facts
            .effect_level(ctx.reg.effect_by_name(n).map(|e| e.id))
    };
    let attr = |res: &str| ctx.facts.attr(res).map(|a| attr_value(Some(a), 0.0));
    let p = aipcore::dig::Params {
        harvest,
        efficiency: held.map_or(0.0, |h| h.efficiency),
        haste: aipcore::jsmath::max(level("Haste"), level("ConduitPower")),
        fatigue: level("MiningFatigue"),
        scale: attr("minecraft:player.block_break_speed"),
        submerged: attr("minecraft:player.submerged_mining_speed"),
        eye_in_water,
        aqua_affinity: ctx.helmet_aqua_affinity,
        on_ground: e.on_ground,
        speed: &speed,
    };
    match aipcore::dig::destroy(ctx.table, state, &p) {
        Ok(r) if r.ticks.is_finite() => r.ticks * 50.0,
        _ => f64::INFINITY,
    }
}

impl Inputs {
    pub fn new() -> Inputs {
        Inputs::default()
    }

    /// body.js `eye()`: the eye as the server computes it.
    pub fn eye(body: &Body) -> [f64; 3] {
        let p = body.entity.pos;
        [
            p[0],
            p[1] + if body.controls.sneak { SNEAK_EYE } else { EYE },
            p[2],
        ]
    }

    /// body.js `crosshair()`.
    pub fn crosshair<W: World>(body: &Body, ctx: &mut Ctx<W>) -> Option<Hit> {
        let eye = Self::eye(body);
        let d = view_dir(body.entity.yaw, body.entity.pitch);
        let (reg, world) = (ctx.reg, &mut *ctx.world);
        let mut shapes = |x: i32, y: i32, z: i32| match world.state(x, y, z) {
            Some(s) => shapes_of(reg, s),
            None => Vec::new(),
        };
        let hit = raycast(eye, d, BLOCK_REACH, &mut shapes);
        let reach = aipcore::jsmath::min(ENTITY_REACH, hit.map_or(ENTITY_REACH, |h| h.2));
        if let Some(ent) = Self::entity_on_ray(body, ctx.entities, eye, d, reach) {
            return Some(ent);
        }
        let (cell, face, t, point) = hit?;
        Some(Hit::Block {
            cell,
            state: ctx.world.state(cell[0], cell[1], cell[2]),
            face,
            point,
            dist: t,
        })
    }

    /// body.js `entityOnRay`.
    fn entity_on_ray(
        body: &Body,
        entities: &[Target],
        eye: [f64; 3],
        d: [f64; 3],
        max: f64,
    ) -> Option<Hit> {
        let mut best: Option<(i32, f64)> = None;
        for ent in entities {
            if ent.id == body.entity_id || UNHITTABLE.contains(&ent.name) {
                continue;
            }
            let w = if ent.width != 0.0 && !ent.width.is_nan() {
                ent.width
            } else {
                0.6
            };
            let h = if ent.height != 0.0 && !ent.height.is_nan() {
                ent.height
            } else {
                1.8
            };
            let b = [
                ent.pos[0] - w / 2.0,
                ent.pos[1],
                ent.pos[2] - w / 2.0,
                ent.pos[0] + w / 2.0,
                ent.pos[1] + h,
                ent.pos[2] + w / 2.0,
            ];
            if let Some((t, _)) = ray_box(eye, d, b) {
                if t <= max && best.is_none_or(|bb| t < bb.1) {
                    best = Some((ent.id, t));
                }
            }
        }
        best.map(|(id, dist)| Hit::Entity { id, dist })
    }

    /// body.js `apply(frame)`: the frame governs the next physics tick. Packets go to `out`, the client's own inventory changes to `inv`.
    pub fn apply<W: World>(
        &mut self,
        frame: &Frame,
        body: &mut Body,
        ctx: &mut Ctx<W>,
        out: &mut Vec<Out>,
        inv: &mut Vec<InvChange>,
    ) {
        self.tick_no += 1;
        self.hits.clear();
        if let Some(h) = frame.hotbar {
            if Some(h) != body.quick_bar_slot {
                body.set_quick_bar_slot(h, out);
            }
        }
        if frame.yaw.is_some() || frame.pitch.is_some() {
            let yaw = frame.yaw.unwrap_or(body.entity.yaw);
            let pitch = aipcore::jsmath::max(
                -PI / 2.0,
                aipcore::jsmath::min(PI / 2.0, frame.pitch.unwrap_or(body.entity.pitch)),
            );
            if yaw != body.entity.yaw || pitch != body.entity.pitch {
                body.look(yaw, pitch, true);
            }
        }
        for k in KEYS {
            body.set_control(k, frame.key(k), out);
        }
        // Q and F change the client's inventory at once (body.js updates its copy): what the use key reads next is the new held item
        if let Some(d) = frame.drop {
            self.drop_held(body, d == Drop::Stack, out, inv);
            let i = body.quick_bar_slot.unwrap_or(0).clamp(0, 8) as usize;
            if ctx.hotbar[i].is_some() && (d == Drop::Stack || ctx.counts[i] <= 1) {
                ctx.hotbar[i] = None;
                ctx.counts[i] = 0;
            } else if ctx.hotbar[i].is_some() {
                ctx.counts[i] -= 1;
            }
        }
        if frame.swap {
            self.swap_hands(body, out, inv);
            let i = body.quick_bar_slot.unwrap_or(0).clamp(0, 8) as usize;
            std::mem::swap(&mut ctx.hotbar[i], &mut ctx.offhand);
        }
        self.attack(frame.attack, !self.prev.attack, frame.cell, body, ctx, out);
        self.use_(frame.use_, !self.prev.use_, frame.cell, body, ctx, out);
        self.prev = *frame;
    }

    /// body.js `release()`: all keys up, digging and item use stopped.
    pub fn release<W: World>(
        &mut self,
        body: &mut Body,
        ctx: &mut Ctx<W>,
        out: &mut Vec<Out>,
        inv: &mut Vec<InvChange>,
    ) {
        self.apply(&Frame::default(), body, ctx, out, inv);
        self.cancel_dig(out);
    }

    fn hotbar_slot(body: &Body) -> usize {
        36 + body.quick_bar_slot.unwrap_or(0).max(0) as usize
    }

    fn drop_held(
        &mut self,
        body: &Body,
        stack: bool,
        out: &mut Vec<Out>,
        inv: &mut Vec<InvChange>,
    ) {
        out.push(block_dig(if stack { 3 } else { 4 }, [0, 0, 0], 0));
        inv.push(InvChange::DropHeld {
            slot: Self::hotbar_slot(body),
            stack,
        });
    }

    fn swap_hands(&mut self, body: &Body, out: &mut Vec<Out>, inv: &mut Vec<InvChange>) {
        out.push(block_dig(6, [0, 0, 0], 0));
        inv.push(InvChange::SwapHands {
            main: Self::hotbar_slot(body),
            off: 45,
        });
    }

    fn cancel_dig(&mut self, out: &mut Vec<Out>) {
        if let Some(d) = self.dig.take() {
            if d.finished == 0 {
                out.push(block_dig(1, d.pos, 0));
            }
        }
    }

    fn finish_dig(&mut self, out: &mut Vec<Out>) {
        if let Some(d) = &mut self.dig {
            out.push(block_dig(2, d.pos, d.face));
            d.finished = self.tick_no;
        }
    }

    fn attack<W: World>(
        &mut self,
        down: bool,
        edge: bool,
        cell: Option<Cell>,
        body: &mut Body,
        ctx: &mut Ctx<W>,
        out: &mut Vec<Out>,
    ) {
        if !down {
            return self.cancel_dig(out);
        }
        // the target: a named cell (blockAt may be null: not loaded) or the crosshair
        let target = match cell {
            Some(c) => Some(Hit::Block {
                cell: [c.x, c.y, c.z],
                state: ctx.world.state(c.x, c.y, c.z),
                face: c.face.unwrap_or(1),
                point: [0.0; 3],
                dist: 0.0,
            }),
            None => {
                let h = Self::crosshair(body, ctx);
                self.hits.push(h);
                h
            }
        };
        if let Some(Hit::Entity { id, .. }) = target {
            self.cancel_dig(out);
            if edge {
                out.push(use_entity(body, id, 1));
                out.push(swing_arm());
            }
            return;
        }
        // the block (null when its cell is not loaded) and the face
        let block = match target {
            Some(Hit::Block {
                cell,
                state: Some(s),
                face,
                ..
            }) => Some((cell, s, face)),
            _ => None,
        };
        let same = matches!((&self.dig, block), (Some(d), Some((c, _, _))) if d.pos == c);
        if self.dig.is_some() && !same {
            self.cancel_dig(out);
        }
        if let Some(d) = self.dig {
            if d.finished != 0 {
                // waiting for the server: its block update clears the cell; none within the window means it refused the break
                if (self.tick_no - d.finished) as f64 > DIG_CONFIRM_TICKS * ctx.scale {
                    self.dig = None;
                }
                return;
            }
            out.push(swing_arm());
            let left = d.left - 1.0;
            self.dig = Some(Dig { left, ..d });
            if left <= 0.0 {
                self.finish_dig(out);
            }
            return;
        }
        let Some((c, s, face)) = block else { return };
        if !ctx.reg.block_of_state(s).is_some_and(|b| b.diggable) {
            return;
        }
        let ms = dig_time(body, ctx, s);
        if !ms.is_finite() {
            return;
        }
        out.push(block_dig(0, c, face));
        out.push(swing_arm());
        self.dig = Some(Dig {
            pos: c,
            face,
            left: (ms / 50.0).ceil() + 1.0,
            finished: 0,
        });
        if ms == 0.0 {
            self.finish_dig(out);
        }
    }

    fn use_<W: World>(
        &mut self,
        down: bool,
        edge: bool,
        cell: Option<Cell>,
        body: &mut Body,
        ctx: &mut Ctx<W>,
        out: &mut Vec<Out>,
    ) {
        if !down {
            if self.using {
                deactivate_item(body, out);
                self.using = false;
            }
            return;
        }
        if !edge {
            return;
        }
        // a given cell: place against that block's face (the centre of the face, or the cursor), whether or not it is in view
        let cell_block = cell.and_then(|c| ctx.world.state(c.x, c.y, c.z).map(|s| (c, s)));
        let target = match cell_block {
            Some((c, s)) => {
                let face = c.face.unwrap_or(1);
                let f = FACES.get(face as usize).copied().unwrap_or([f64::NAN; 3]);
                let (x, y, z) = (c.x as f64, c.y as f64, c.z as f64);
                let point = match c.cursor {
                    Some(k) => [x + k[0], y + k[1], z + k[2]],
                    None => [
                        x + 0.5 + f[0] * 0.5,
                        y + 0.5 + f[1] * 0.5,
                        z + 0.5 + f[2] * 0.5,
                    ],
                };
                Some(Hit::Block {
                    cell: [c.x, c.y, c.z],
                    state: Some(s),
                    face,
                    point,
                    dist: 0.0,
                })
            }
            None => {
                let h = Self::crosshair(body, ctx);
                self.hits.push(h);
                h
            }
        };
        let held = ctx.held(body);
        match target {
            Some(Hit::Block {
                cell: p,
                state,
                face,
                point: h,
                ..
            }) => {
                out.push(Out::BlockPlace(play_s::BlockPlace {
                    hand: 0,
                    location: pos(p),
                    direction: face,
                    cursor_x: (h[0] - p[0] as f64) as f32,
                    cursor_y: (h[1] - p[1] as f64) as f32,
                    cursor_z: (h[2] - p[2] as f64) as f32,
                    inside_block: false,
                    sequence: 0,
                }));
                out.push(swing_arm());
                // vanilla also uses the item when the block did not take the click: food, potions, bows
                let placeable = held.is_some_and(|h| {
                    ctx.reg
                        .item(h.item)
                        .is_some_and(|i| ctx.reg.block_by_name(&i.name).is_some())
                });
                let name = state.map_or("", |s| ctx.reg.state_name(s));
                if held.is_some() && !placeable && !(is_interactive(name) && !body.controls.sneak) {
                    activate_item(body, out);
                    self.using = true;
                }
            }
            Some(Hit::Entity { id, .. }) => out.push(use_entity(body, id, 0)),
            None => {
                if held.is_some() {
                    activate_item(body, out);
                    self.using = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_names() {
        for n in [
            "chest",
            "trapped_chest",
            "oak_door",
            "iron_trapdoor",
            "lever",
            "stone_button",
            "red_bed",
            "oak_hanging_sign",
        ] {
            assert!(is_interactive(n), "{n}");
        }
        for n in ["chestnut", "stone", "doors", "button_x", "redstone_block"] {
            assert!(!is_interactive(n), "{n}");
        }
    }
}
