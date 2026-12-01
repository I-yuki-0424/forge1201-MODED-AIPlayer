//! src/skills/world.js: what a cell is for walking and what a block looks like to a ray, read-only, over the bot's own view of the shared
//! world store (`snapshot_for(bot)` with the bot's predictions in front: exactly what its mineflayer world held). The walking kind of a state
//! is the table's W_* bits, which data::table computes with world.js's own `kindOf` (data::rules::kind_of), so the name rules exist once.

use super::options::{dim_of, Rules, Site};
use crate::bot::Bot;
use crate::data::Registry;
use aipcore::flags::{EMPTY_BOX, N_WALK0, W_CLIMB, W_DANGER, W_LIQUID, W_SOLID, W_WATER};
use aipcore::table::{Box6, Table};
pub use aipcore::walk::K;

/// world.js `shapesAt.outline`: the outline a block without a collision box is aimed at by.
pub const OUTLINE: Box6 = [0.125, 0.0, 0.125, 0.875, 0.8125, 0.875];

/// The world interface of world.js `fromBot` (`kindAt`, `shapesAt`, `nameAt`, `sid`, `avoidFloor`, `maxDrop`) for one synchronous piece of a
/// command: built from the bot, read, dropped (never across an await).
pub struct Wv<'a> {
    w: Option<Box<dyn aipcore::world::World + 'a>>,
    /// makes another reader of the same world (aipcore's searches own theirs)
    mk: Option<std::rc::Rc<dyn Fn() -> Box<dyn aipcore::world::World + 'a> + 'a>>,
    pub reg: &'a Registry,
    pub table: &'a Table,
    pub no_vines: bool,
    avoid: bool,
    site: &'a dyn Site,
    me: &'a str,
    pub dim: String,
    pub max_drop: f64,
    /// the dimension's lowest y and height (`bot.game.minY`, sections)
    pub min_y: i32,
    pub height: i32,
}

impl<'a> Wv<'a> {
    pub fn of(bot: &'a Bot, rules: &'a Rules) -> Wv<'a> {
        let st = &bot.session.state;
        let mk = bot.session.world().map(|w| {
            let (o, id) = (&bot.act.overlay, bot.session.bot);
            std::rc::Rc::new(move || {
                Box::new(o.over(w.snapshot_for(id))) as Box<dyn aipcore::world::World + 'a>
            }) as std::rc::Rc<dyn Fn() -> Box<dyn aipcore::world::World + 'a> + 'a>
        });
        Wv {
            w: mk.as_ref().map(|m| m()),
            mk,
            reg: &bot.kit.reg,
            table: &bot.kit.table,
            no_vines: rules.no_vines,
            avoid: rules.avoid_floor,
            site: &*rules.site,
            me: &st.username,
            dim: dim_of(st.game.dimension.as_deref()),
            max_drop: rules.max_drop,
            min_y: st.game.min_y.unwrap_or(-64),
            height: st.game.height.unwrap_or(384),
        }
    }

    /// world.js `sid`: the state id of a cell, None when its chunk is not loaded.
    #[inline]
    pub fn sid(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.w.as_mut()?.state(x, y, z)
    }

    /// world.js `kindAt` (`kindOf` of the cell's state; vines are air for a bot with `__noVines`).
    pub fn kind_at(&mut self, x: i32, y: i32, z: i32) -> K {
        match self.sid(x, y, z) {
            None => K::Unknown,
            Some(s) => kind_of_state(self.table, s, self.no_vines),
        }
    }

    /// world.js `shapesAt`: what a ray can hit in the cell.
    pub fn shapes_at(&mut self, x: i32, y: i32, z: i32) -> Vec<Box6> {
        match self.sid(x, y, z) {
            None => Vec::new(),
            Some(s) => crate::act::inputs::shapes_of(self.reg, s),
        }
    }

    /// world.js `shapesAt.outline`: the outline of a block with no collision box; none for air and fluids (and for an unloaded cell).
    pub fn outline(&mut self, x: i32, y: i32, z: i32) -> Vec<Box6> {
        match self.name_at(x, y, z) {
            None => Vec::new(),
            Some("air" | "cave_air" | "void_air" | "water" | "lava" | "bubble_column") => {
                Vec::new()
            }
            Some(_) => vec![OUTLINE],
        }
    }

    /// world.js `nameAt` (None: not loaded).
    pub fn name_at(&mut self, x: i32, y: i32, z: i32) -> Option<&'a str> {
        let s = self.sid(x, y, z)?;
        Some(state_name(self.reg, s))
    }

    /// world.js `avoidFloor`: another bot's scaffolding is no floor (`bot.__avoidFloor`).
    pub fn avoid_floor(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.avoid && self.site.avoid_floor(self.me, &self.dim, [x, y, z])
    }

    /// Whether the planner gets an avoid-floor rule (`w.avoidFloor && w.bot.__avoidFloor`).
    pub fn has_avoid(&self) -> bool {
        self.avoid
    }

    /// A world for aipcore's searches: the same view, read on its own (a second snapshot of the same store).
    pub fn view(&self) -> Option<Box<dyn aipcore::world::World + 'a>> {
        self.mk.as_ref().map(|m| m())
    }

    /// A view over any world (tests, the L3 fixtures): `mk` makes a reader; the bot's facts as given.
    #[allow(clippy::too_many_arguments)]
    pub fn over(
        mk: std::rc::Rc<dyn Fn() -> Box<dyn aipcore::world::World + 'a> + 'a>,
        reg: &'a Registry,
        table: &'a Table,
        rules: &'a Rules,
        me: &'a str,
        dim: &str,
        min_y: i32,
        height: i32,
    ) -> Wv<'a> {
        Wv {
            w: Some(mk()),
            mk: Some(mk),
            reg,
            table,
            no_vines: rules.no_vines,
            avoid: rules.avoid_floor,
            site: &*rules.site,
            me,
            dim: dim.to_string(),
            max_drop: rules.max_drop,
            min_y,
            height,
        }
    }
}

/// The name of a state as `Block.fromStateId(s).name` gives it ('unknown' for a state no block owns: world.js's info for such a state).
pub fn state_name(reg: &Registry, s: u32) -> &str {
    match reg.block_of_state(s) {
        Some(b) => b.name.as_str(),
        None => "unknown",
    }
}

/// world.js `kindOf` through the table (as aipcore::walk reads it).
pub fn kind_of_state(t: &Table, s: u32, no_vines: bool) -> K {
    let f = t.flags(s);
    if f & W_DANGER != 0 {
        K::Danger
    } else if f & W_WATER != 0 {
        K::Water
    } else if f & W_CLIMB != 0 {
        if no_vines && t.num(s, N_WALK0) == 1.0 {
            K::Air
        } else {
            K::Climb
        }
    } else if f & W_LIQUID != 0 {
        K::Liquid
    } else if f & W_SOLID != 0 {
        K::Solid
    } else if f & EMPTY_BOX != 0 {
        K::Air
    } else {
        K::Partial
    }
}

/// world.js kind names (for details and messages).
pub fn kind_name(k: K) -> &'static str {
    match k {
        K::Unknown => "unknown",
        K::Air => "air",
        K::Solid => "solid",
        K::Water => "water",
        K::Climb => "climb",
        K::Liquid => "liquid",
        K::Danger => "danger",
        K::Partial => "partial",
    }
}

/// world.js `passable`: a body passes through (feet or head).
pub fn passable(k: K) -> bool {
    k == K::Air || k == K::Climb
}

/// world.js `standable`.
pub fn standable(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    passable(w.kind_at(x, y, z))
        && passable(w.kind_at(x, y + 1, z))
        && w.kind_at(x, y - 1, z) == K::Solid
        && !w.avoid_floor(x, y - 1, z)
}

/// world.js `swimmable`.
pub fn swimmable(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    if w.kind_at(x, y, z) != K::Water {
        return false;
    }
    let h = w.kind_at(x, y + 1, z);
    h == K::Air || (h == K::Water && w.kind_at(x, y + 2, z) == K::Air)
}

/// world.js `climbable`.
pub fn climbable(w: &mut Wv, x: i32, y: i32, z: i32) -> bool {
    w.kind_at(x, y, z) == K::Climb && passable(w.kind_at(x, y + 1, z))
}

/// world.js `isInteractive`.
pub fn is_interactive(name: &str) -> bool {
    crate::data::rules::is_interactive(name)
}

/// One match of [`find_states`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub d2: f64,
    pub sid: u32,
}

/// world.js `findStates`: cells within `r` of `c` whose state satisfies `pred`, nearest first (ties in scan order), at most `count`; `dy` limits
/// the vertical range. Cells outside the dimension's sections are not read (prismarine has no section there). The JS skips sections whose
/// palette holds no match; that changes no result, only the time, so every cell is read here.
pub fn find_states(
    w: &mut Wv,
    c: [f64; 3],
    r: i32,
    pred: &mut dyn FnMut(&Registry, u32) -> bool,
    count: usize,
    dy: i32,
) -> Vec<Found> {
    let (cx, cy, cz) = (
        c[0].floor() as i32,
        c[1].floor() as i32,
        c[2].floor() as i32,
    );
    let min_y = w.min_y;
    let n_secs = w.height / 16;
    let reg = w.reg;
    let mut memo: std::collections::HashMap<u32, bool> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for xx in (cx - r) >> 4..=(cx + r) >> 4 {
        for zz in (cz - r) >> 4..=(cz + r) >> 4 {
            if w.sid(xx * 16, min_y, zz * 16).is_none() {
                continue;
            }
            for s in (cy - dy - min_y) >> 4..=(cy + dy - min_y) >> 4 {
                if s < 0 || s >= n_secs {
                    continue;
                }
                let y0 = (min_y + 16 * s).max(cy - dy);
                let y1 = (min_y + 16 * s + 15).min(cy + dy);
                for x in (16 * xx).max(cx - r)..=(16 * xx + 15).min(cx + r) {
                    for z in (16 * zz).max(cz - r)..=(16 * zz + 15).min(cz + r) {
                        for y in y0..=y1 {
                            let d2 = f64::from((x - cx).pow(2) + (y - cy).pow(2) + (z - cz).pow(2));
                            if d2 > f64::from(r * r) {
                                continue;
                            }
                            let Some(sid) = w.sid(x, y, z) else { continue };
                            let ok = *memo.entry(sid).or_insert_with(|| pred(reg, sid));
                            if ok {
                                out.push(Found { x, y, z, d2, sid });
                            }
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.d2.partial_cmp(&b.d2).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(count);
    out
}
