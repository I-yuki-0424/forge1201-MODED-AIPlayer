//! src/rl/observation.js: the control-level policy's observation (only what a player's client legitimately knows), its declared spec, and
//! mineflayer's crosshair (`bot.blockAtCursor`: prismarine-world's raycast; `bot.entityAtCursor`) as observation.js and controls.js read it.

use super::goal::{Goal, GOAL_DIM, ITEMS};
use super::js::{self, r4, Json};
use crate::bot::Bot;
use crate::data::{BoundingBox, Registry};
use crate::skills::options::Rules;
use crate::skills::world::Wv;

pub const GRID_R: i32 = 4;
pub const GRID_Y0: i32 = -1;
pub const GRID_Y1: i32 = 2;
pub const GRID_N: usize = ((2 * GRID_R + 1) * (2 * GRID_R + 1) * (GRID_Y1 - GRID_Y0 + 1)) as usize;
pub const CURSOR_REACH: f64 = 5.0;
pub const ENT_N: usize = 4;
pub const ENT_R: f64 = 8.0;

/// The closed block categories (observation.js CATEGORIES); anything unnamed falls back on its collision box, so modded blocks are covered.
pub const CATEGORIES: [&str; 11] = [
    "air",
    "soil",
    "stone",
    "log",
    "leaves",
    "planks",
    "liquid",
    "ore",
    "sand",
    "other_solid",
    "unloaded",
];
pub const CAT_AIR: i64 = 0;
pub const CAT_UNLOADED: i64 = 10;
const SOIL: [&str; 9] = [
    "grass_block",
    "dirt",
    "coarse_dirt",
    "podzol",
    "farmland",
    "mud",
    "dirt_path",
    "rooted_dirt",
    "mycelium",
];
const STONE: [&str; 9] = [
    "stone",
    "cobblestone",
    "deepslate",
    "andesite",
    "diorite",
    "granite",
    "bedrock",
    "tuff",
    "cobbled_deepslate",
];

/// observation.js `categoryOf(block)` from the block's name and prismarine's `boundingBox`.
pub fn category_of_name(n: &str, bbox: BoundingBox) -> i64 {
    if n == "air" || n == "cave_air" || n == "void_air" {
        return 0;
    }
    if SOIL.contains(&n) {
        return 1;
    }
    if STONE.contains(&n) {
        return 2;
    }
    if n.ends_with("_log") || n.ends_with("_wood") {
        // /_(log|wood)$/ needs the underscore: "log" alone is not a log
        return 3;
    }
    if n.ends_with("_leaves") {
        return 4;
    }
    if n.ends_with("_planks") {
        return 5;
    }
    if n == "water" || n == "lava" {
        return 6;
    }
    if n.ends_with("_ore") {
        return 7;
    }
    if n == "sand" || n == "red_sand" || n == "gravel" {
        return 8;
    }
    if bbox == BoundingBox::Block {
        9
    } else {
        0
    }
}

/// `categoryOf` of a cell's state (`None`: not loaded; a state no block owns is `Block.fromStateId`'s null, i.e. unloaded too).
pub fn category_of(reg: &Registry, state: Option<u32>) -> i64 {
    match state.and_then(|s| reg.block_of_state(s)) {
        None => CAT_UNLOADED,
        Some(b) => category_of_name(&b.name, b.bounding_box),
    }
}

fn field(name: &str, shape: &[usize], dtype: &str) -> Json {
    js::obj(vec![
        ("name", js::s(name)),
        (
            "shape",
            Json::Arr(shape.iter().map(|&n| js::int(n as i64)).collect()),
        ),
        ("dtype", js::s(dtype)),
    ])
}

/// observation.js `obsSpec()`.
pub fn obs_spec() -> Json {
    js::obj(vec![(
        "fields",
        Json::Arr(vec![
            field("pos", &[3], "float"),
            field("vel", &[3], "float"),
            field("look", &[4], "float"),
            field("on_ground", &[], "bool"),
            field("health", &[], "float"),
            field("food", &[], "float"),
            field("held_slot", &[], "int"),
            field("inventory", &[ITEMS.len()], "int"),
            field("grid", &[GRID_N], "int"),
            field("cursor_block", &[], "int"),
            field("cursor_dist", &[], "float"),
            field("entities", &[ENT_N * 4], "float"),
            field("goal", &[GOAL_DIM], "float"),
            field("step_frac", &[], "float"),
        ]),
    )])
}

/// observation.js `inventoryCounts(bot)`: counts by item name over `bot.inventory.items()` (first-seen order).
pub fn inventory_counts(bot: &Bot) -> Vec<(String, i64)> {
    let mut inv: Vec<(String, i64)> = Vec::new();
    for (_, it) in bot.inv.inventory.items() {
        match inv.iter_mut().find(|(n, _)| **n == *it.name) {
            Some(e) => e.1 += i64::from(it.count),
            None => inv.push((it.name.to_string(), i64::from(it.count))),
        }
    }
    inv
}

// ---- mineflayer's crosshair

/// prismarine-world's `RaycastIterator` (iterators.js): steps one block at a time along a ray and intersects shapes.
#[derive(Clone, Debug)]
pub struct RaycastIter {
    pub block: [i32; 3],
    pos: [f64; 3],
    dir: [f64; 3],
    inv: [f64; 3],
    step: [f64; 3],
    t_delta: [f64; 3],
    t_max: [f64; 3],
    max: f64,
}

fn js_sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

impl RaycastIter {
    pub fn new(pos: [f64; 3], dir: [f64; 3], max: f64) -> RaycastIter {
        let block = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let mut it = RaycastIter {
            block,
            pos,
            dir,
            inv: [0.0; 3],
            step: [0.0; 3],
            t_delta: [0.0; 3],
            t_max: [0.0; 3],
            max,
        };
        for k in 0..3 {
            let d = dir[k];
            it.inv[k] = if d == 0.0 { f64::MAX } else { 1.0 / d };
            it.step[k] = js_sign(d);
            it.t_delta[k] = if d == 0.0 { f64::MAX } else { (1.0 / d).abs() };
            it.t_max[k] = if d == 0.0 {
                f64::MAX
            } else {
                ((f64::from(block[k]) + if d > 0.0 { 1.0 } else { 0.0 } - pos[k]) / d).abs()
            };
        }
        it
    }

    /// `intersect(shapes, offset)`: the nearest entry point (position, face) into the shapes translated by `offset`.
    pub fn intersect(&self, shapes: &[[f64; 6]], offset: [f64; 3]) -> Option<([f64; 3], i32)> {
        let mut t = f64::MAX;
        let mut f = -999;
        let p = [
            self.pos[0] - offset[0],
            self.pos[1] - offset[1],
            self.pos[2] - offset[2],
        ];
        let (ix, iy, iz) = (self.inv[0], self.inv[1], self.inv[2]);
        for s in shapes {
            let mut tmin = (s[if ix > 0.0 { 0 } else { 3 }] - p[0]) * ix;
            let mut tmax = (s[if ix > 0.0 { 3 } else { 0 }] - p[0]) * ix;
            let tymin = (s[if iy > 0.0 { 1 } else { 4 }] - p[1]) * iy;
            let tymax = (s[if iy > 0.0 { 4 } else { 1 }] - p[1]) * iy;
            let mut face = if self.step[0] > 0.0 { 4 } else { 5 };
            if tmin > tymax || tymin > tmax {
                continue;
            }
            if tymin > tmin {
                tmin = tymin;
                face = if self.step[1] > 0.0 { 0 } else { 1 };
            }
            if tymax < tmax {
                tmax = tymax;
            }
            let tzmin = (s[if iz > 0.0 { 2 } else { 5 }] - p[2]) * iz;
            let tzmax = (s[if iz > 0.0 { 5 } else { 2 }] - p[2]) * iz;
            if tmin > tzmax || tzmin > tmax {
                continue;
            }
            if tzmin > tmin {
                tmin = tzmin;
                face = if self.step[2] > 0.0 { 2 } else { 3 };
            }
            if tmin < t {
                t = tmin;
                f = face;
            }
        }
        if t == f64::MAX {
            return None;
        }
        Some((
            [
                self.pos[0] + self.dir[0] * t,
                self.pos[1] + self.dir[1] * t,
                self.pos[2] + self.dir[2] * t,
            ],
            f,
        ))
    }

    /// `next()`: the next block along the ray, None past `maxDistance`.
    pub fn next_block(&mut self) -> Option<[i32; 3]> {
        let m = aipcore::jsmath::min(
            aipcore::jsmath::min(self.t_max[0], self.t_max[1]),
            self.t_max[2],
        );
        if m > self.max {
            return None;
        }
        let k = if self.t_max[0] < self.t_max[1] {
            if self.t_max[0] < self.t_max[2] {
                0
            } else {
                2
            }
        } else if self.t_max[1] < self.t_max[2] {
            1
        } else {
            2
        };
        self.block[k] += self.step[k] as i32;
        self.t_max[k] += self.t_delta[k];
        Some(self.block)
    }
}

/// What `bot.blockAtCursor` returned: the block's cell, state, face and intersection point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorBlock {
    pub cell: [i32; 3],
    pub state: u32,
    pub face: i32,
    pub intersect: [f64; 3],
}

/// prismarine-world's `raycast(from, dir, range)` (worldsync.js, no matcher): the first block whose collision shapes the ray enters. The
/// first test translates the shapes by `from` itself, not by its cell (the JS passes the unfloored start); later ones by the cell.
pub fn world_raycast(w: &mut Wv, from: [f64; 3], dir: [f64; 3], range: f64) -> Option<CursorBlock> {
    let mut it = RaycastIter::new(from, dir, range);
    let mut pos = from;
    loop {
        let cell = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        if let Some(state) = w.sid(cell[0], cell[1], cell[2]) {
            let shapes = w.reg.shapes(state).unwrap_or(&[]);
            if let Some((p, face)) = it.intersect(shapes, pos) {
                return Some(CursorBlock {
                    cell,
                    state,
                    face,
                    intersect: p,
                });
            }
        }
        let b = it.next_block()?;
        pos = [f64::from(b[0]), f64::from(b[1]), f64::from(b[2])];
    }
}

/// The body's facts the crosshair reads: position, look, `height` (1.8; 1.5 crouching) and `eyeHeight`.
pub fn view_of(bot: &Bot) -> ([f64; 3], f64, f64, f64, f64) {
    let b = &bot.act.body;
    let height = if b.crouching { 1.5 } else { 1.8 };
    (
        b.entity.pos,
        b.entity.yaw,
        b.entity.pitch,
        height,
        b.eye_height,
    )
}

/// mineflayer's `bot.blockAtCursor(maxDistance)` (ray_trace.js `blockAtEntityCursor`): from position + `height` (not the eye height), and no
/// block at all while the yaw or the pitch is exactly 0 (`!entity.pitch || !entity.yaw`).
pub fn block_at_cursor(bot: &Bot, w: &mut Wv, max: f64) -> Option<CursorBlock> {
    let (pos, yaw, pitch, height, _) = view_of(bot);
    if pitch == 0.0 || yaw == 0.0 || pitch.is_nan() || yaw.is_nan() {
        return None;
    }
    use crate::act::jsmath::{cos, sin};
    let (cp, sp, cy, sy) = (cos(pitch), sin(pitch), cos(yaw), sin(yaw));
    let dir = [-sy * cp, sp, -cy * cp];
    world_raycast(w, [pos[0], pos[1] + height, pos[2]], dir, max)
}

/// `a.distanceTo(b)` (vec3).
pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// mineflayer's `bot.entityAtCursor(maxDistance)`: the nearest entity whose box the view ray enters within the range (shortened to the
/// block under the crosshair), never one behind the bot.
pub fn entity_at_cursor(bot: &Bot, w: &mut Wv, max: f64) -> Option<i32> {
    use crate::act::jsmath::{cos, sin};
    let block = block_at_cursor(bot, w, max);
    let (pos, yaw, pitch, _, eye) = view_of(bot);
    let max = block.map_or(max, |b| dist(b.intersect, pos));
    let reg = &bot.kit.reg;
    let st = &bot.session.state;
    let me = &st.username;
    let dir = [-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch)];
    let norm = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let nd = if norm != 0.0 {
        [dir[0] / norm, dir[1] / norm, dir[2] / norm]
    } else {
        dir
    };
    let it = RaycastIter::new([pos[0], pos[1] + eye, pos[2]], nd, max);
    let mut target = None;
    let mut best = max;
    for e in st.entities() {
        if e.type_name(reg) == Some("object") || e.username.as_deref() == Some(me.as_str()) {
            continue;
        }
        if dist(e.position, pos) > max {
            continue;
        }
        let hw = e.width / 2.0;
        let shapes = [[-hw, 0.0, -hw, hw, e.height, hw]];
        if let Some((ip, _)) = it.intersect(&shapes, e.position) {
            let ed = [
                e.position[0] - pos[0],
                e.position[1] - pos[1],
                e.position[2] - pos[2],
            ];
            let dot = ed[0] * dir[0] + ed[1] * dir[1] + ed[2] * dir[2];
            if js_sign(dot) != -1.0 {
                let d = dist(pos, ip);
                if d < best {
                    target = Some(e.id);
                    best = d;
                }
            }
        }
    }
    target
}

// ---- the observation

/// observation.js `entityKind`: 1 dropped item, 2 mob, 3 player, 4 other.
fn entity_kind(name: Option<&str>, ty: Option<&str>) -> f64 {
    if name == Some("item") {
        1.0
    } else if ty == Some("player") {
        3.0
    } else {
        let t = ty.unwrap_or("");
        if t.contains("mob")
            || t.contains("hostile")
            || t.contains("animal")
            || t.contains("passive")
        {
            2.0
        } else {
            4.0
        }
    }
}

/// The current episode as observation.js reads it (`ep.goal`, `ep.origin`, `ep.step`).
#[derive(Clone, Debug, PartialEq)]
pub struct EpView<'a> {
    pub goal: &'a Goal,
    pub origin: [f64; 3],
    pub step: i64,
}

/// observation.js `observe(bot, ep)`.
pub fn observe(bot: &Bot, ep: &EpView<'_>) -> Json {
    let rules = Rules::default();
    let mut w = Wv::of(bot, &rules);
    observe_in(bot, &mut w, ep)
}

/// [`observe`] over a given world view.
pub fn observe_in(bot: &Bot, w: &mut Wv, ep: &EpView<'_>) -> Json {
    let reg = &bot.kit.reg;
    let e = &bot.act.body.entity;
    let p = e.pos;
    let (fx, fy, fz) = (
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    );
    let mut grid = Vec::with_capacity(GRID_N);
    for dy in GRID_Y0..=GRID_Y1 {
        for dz in -GRID_R..=GRID_R {
            for dx in -GRID_R..=GRID_R {
                let s = w.sid(fx + dx, fy + dy, fz + dz);
                grid.push(js::int(category_of(reg, s)));
            }
        }
    }
    let inv = inventory_counts(bot);
    let cur = block_at_cursor(bot, w, CURSOR_REACH);
    let st = &bot.session.state;
    let eye = bot.act.body.eye_height;
    let r = r4;
    use crate::act::jsmath::{cos, sin};
    let held = match bot.inv.quick_bar {
        Some(s) => js::int(i64::from(s)),
        None => Json::Null,
    };
    js::obj(vec![
        ("pos", js::nums(&[r(p[0]), r(p[1]), r(p[2])])),
        ("vel", js::nums(&[r(e.vel[0]), r(e.vel[1]), r(e.vel[2])])),
        (
            "look",
            js::nums(&[
                r(sin(e.yaw)),
                r(cos(e.yaw)),
                r(sin(e.pitch)),
                r(cos(e.pitch)),
            ]),
        ),
        ("on_ground", js::b(e.on_ground)),
        ("health", js::num(r(st.health.map_or(0.0, f64::from)))),
        ("food", js::num(r(st.food.map_or(0.0, f64::from)))),
        ("held_slot", held),
        (
            "inventory",
            Json::Arr(
                ITEMS
                    .iter()
                    .map(|n| js::int(inv.iter().find(|(m, _)| m == n).map_or(0, |(_, c)| *c)))
                    .collect(),
            ),
        ),
        ("grid", Json::Arr(grid)),
        (
            "cursor_block",
            js::int(cur.map_or(CAT_AIR, |c| category_of(reg, Some(c.state)))),
        ),
        (
            "cursor_dist",
            js::num(cur.map_or(-1.0, |c| r(dist(c.intersect, [p[0], p[1] + eye, p[2]])))),
        ),
        ("entities", js::nums(&nearby_entities(bot))),
        ("goal", js::nums(&ep.goal.encode(p, ep.origin).map(r))),
        (
            "step_frac",
            js::num(r(ep.step as f64 / ep.goal.max_steps() as f64)),
        ),
    ])
}

/// observation.js `nearbyEntities`: the ENT_N nearest within ENT_R as [kind, dx, dy, dz] (zeros for empty slots).
fn nearby_entities(bot: &Bot) -> Vec<f64> {
    let reg = &bot.kit.reg;
    let st = &bot.session.state;
    let p = bot.act.body.entity.pos;
    let mut near: Vec<(f64, &crate::client::state::Entity)> = st
        .entities()
        .into_iter()
        .filter(|en| Some(en.id) != st.me)
        .map(|en| (dist(en.position, p), en))
        .filter(|(d, _)| *d <= ENT_R)
        .collect();
    near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = Vec::with_capacity(ENT_N * 4);
    for i in 0..ENT_N {
        match near.get(i) {
            Some((_, en)) => out.extend([
                entity_kind(en.name(reg), en.type_name(reg)),
                r4(en.position[0] - p[0]),
                r4(en.position[1] - p[1]),
                r4(en.position[2] - p[2]),
            ]),
            None => out.extend([0.0; 4]),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/test_rl_env_pure.js 'block categories: names, shapes, unknowns'
    #[test]
    fn categories() {
        use BoundingBox::*;
        assert_eq!(category_of(&Registry::empty("1.21.1"), None), CAT_UNLOADED);
        assert_eq!(category_of_name("air", Empty), 0);
        assert_eq!(category_of_name("grass_block", Block), 1);
        assert_eq!(category_of_name("cobblestone", Block), 2);
        assert_eq!(category_of_name("oak_log", Block), 3);
        assert_eq!(category_of_name("stripped_birch_wood", Block), 3);
        assert_eq!(category_of_name("water", Empty), 6);
        assert_eq!(category_of_name("iron_ore", Block), 7);
        assert_eq!(category_of_name("create:cogwheel", Block), 9);
        assert_eq!(category_of_name("short_grass", Empty), 0);
        assert_eq!(GRID_N, 324);
    }
}
