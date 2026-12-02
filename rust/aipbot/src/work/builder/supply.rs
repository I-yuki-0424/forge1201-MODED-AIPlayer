//! src/work/builder/supply.js: what a builder carries for the cells it is about to place (the pure part: `remaining`, `wishes`, `slotsOf`,
//! `surplus`, `batch`, `emptySlots`); the trips (`restock`, `giveBack`) are in [`super::run`]. The pack comes in as its 36 slots
//! (inventoryStart..inventoryEnd) and the registry's stack size.

use super::cells::{self, cadd, cget, chas, cset, Counts};
use super::plan::{needs_of, Plan};
use super::View;

pub const STACK_FALLBACK: f64 = 64.0;

/// The pack: slots 9..45 of the player window (mineflayer `inventory.items()` and the slot loops), each (name, count).
pub struct Pack<'a> {
    pub slots: Vec<Option<(&'a str, f64)>>,
    /// `bot.registry.itemsByName[item].stackSize || 64`
    pub stack: &'a dyn Fn(&str) -> f64,
}

impl Pack<'_> {
    pub fn stack_of(&self, it: &str) -> f64 {
        let s = (self.stack)(it);
        if s == 0.0 || s.is_nan() {
            STACK_FALLBACK
        } else {
            s
        }
    }
    /// `emptySlots(bot)`.
    pub fn empty_slots(&self) -> usize {
        self.slots.iter().filter(|s| s.is_none()).count()
    }
    /// the count of an item in the pack (`items().reduce`)
    pub fn have(&self, it: &str) -> f64 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.0 == it)
            .fold(0.0, |n, s| n + s.1)
    }
}

/// `remaining(plan, w)`: items still to place over the whole plan.
pub fn remaining(plan: &Plan, w: &mut dyn View) -> Counts {
    let mut m = Counts::new();
    for u in &plan.units {
        for &i in u {
            let c = &plan.cells[i];
            if !c.waterlog && w.name(c.p[0], c.p[1], c.p[2]) == c.block {
                continue;
            }
            let it = if c.waterlog {
                "water_bucket".to_string()
            } else {
                cells::item_for(&c.block)
            };
            if c.ignite {
                cset(&mut m, &it, 1.0);
                continue;
            }
            let n = if c.block.ends_with("_slab") && c.prop("type") == Some("double") {
                2.0
            } else {
                1.0
            };
            cadd(&mut m, &it, n);
        }
    }
    m
}

/// The options of `wishes` (`reserve`, `maxStacks`, `share`, `topup`).
#[derive(Clone, Copy, Debug)]
pub struct WishOpts {
    pub reserve: f64,
    pub max_stacks: f64,
    pub share: f64,
    pub topup: bool,
}
impl Default for WishOpts {
    fn default() -> Self {
        WishOpts {
            reserve: 10.0,
            max_stacks: 2.0,
            share: 3.0,
            topup: true,
        }
    }
}

/// `wishes(bot, need, left, opts)`: what to take: every shortage, then the free slots filled with what the plan needs most.
pub fn wishes(pack: &Pack, need: &Counts, left: &Counts, o: WishOpts) -> Vec<(String, f64)> {
    let mut out: Counts = Counts::new();
    let mut slots = (pack.empty_slots() as f64 - o.reserve).max(0.0);
    let slots_for = |it: &str, n: f64| (n / pack.stack_of(it)).ceil();
    for (it, n) in need {
        let lack = n - pack.have(it);
        if lack <= 0.0 {
            continue;
        }
        cset(&mut out, it, lack);
        slots -= slots_for(it, lack);
    }
    let mut more: Vec<(String, f64)> = if o.topup {
        left.iter()
            .filter(|(it, _)| pack.stack_of(it) > 1.0)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    more.sort_by(|a, b| {
        (b.1 - a.1)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for (it, n) in &more {
        if slots <= 0.0 {
            break;
        }
        if *n < 48.0 {
            continue;
        }
        let want = (n / o.share).ceil().min(o.max_stacks * pack.stack_of(it))
            - pack.have(it)
            - cget(&out, it);
        if want <= 0.0 {
            continue;
        }
        let ss = slots.min(slots_for(it, want));
        let add = want.min(ss * pack.stack_of(it));
        let prev = cget(&out, it);
        cset(&mut out, it, prev + add);
        slots -= slots_for(it, add);
    }
    out.into_iter()
        .map(|(it, c)| (it, c.clamp(1.0, 2304.0)))
        .collect()
}

/// `slotsOf(bot, need)`.
pub fn slots_of(pack: &Pack, need: &Counts) -> f64 {
    need.iter()
        .fold(0.0, |n, (it, c)| n + (c / pack.stack_of(it)).ceil())
}

/// `surplus(bot, plan, need)`: what the pack holds of the plan's materials beyond `need`, the most first (40 at most).
pub fn surplus(pack: &Pack, plan: &Plan, need: &Counts) -> Vec<(String, f64)> {
    let mut have = Counts::new();
    for (name, n) in pack.slots.iter().flatten() {
        if chas(&plan.materials, name) {
            cadd(&mut have, name, *n);
        }
    }
    let mut v: Vec<(String, f64)> = have
        .into_iter()
        .map(|(it, n)| {
            let c = n - cget(need, &it);
            (it, c)
        })
        .filter(|o| o.1 > 0.0)
        .collect();
    v.sort_by(|a, b| {
        (b.1 - a.1)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    v.truncate(40);
    v.into_iter().map(|(it, c)| (it, c.min(2304.0))).collect()
}

/// `batch(bot, plan, u, w, unitNeed)`: the items of unit u and of the units that follow it in its area, as many whole units as fit the pack,
/// each item capped at 1.3 x its fair share of what is left. `pack` None: `unitNeed`.
pub fn batch(
    pack: Option<&Pack>,
    plan: &Plan,
    u: usize,
    w: &mut dyn View,
    unit_need: &Counts,
) -> Counts {
    let Some(pack) = pack else {
        return unit_need.clone();
    };
    let z = plan.zone_of_unit[u];
    let [a, b] = plan.zone_units[z];
    let total = pack.slots.len() as f64;
    let others = pack
        .slots
        .iter()
        .flatten()
        .filter(|s| !chas(&plan.materials, s.0))
        .count() as f64;
    let cap = (total - others - 3.0).max(1.0);
    let mut need = unit_need.clone();
    for i in a..b {
        if i == u {
            continue;
        }
        let add = needs_of(plan.unit_cells(i), Some(&mut *w));
        let mut next = need.clone();
        for (it, n) in &add {
            cadd(&mut next, it, *n);
        }
        if !add.is_empty() && slots_of(pack, &next) > cap {
            break;
        }
        // Object.assign(need, next): next holds need's keys in need's order, then the new ones
        need = next;
    }
    let left = remaining(plan, w);
    let n = (plan.zones_n as f64).max(1.0);
    for e in need.iter_mut() {
        let c = cget(unit_need, &e.0).max((((cget(&left, &e.0)) / n) * 1.3).ceil());
        if e.1 > c {
            e.1 = c;
        }
    }
    need
}
