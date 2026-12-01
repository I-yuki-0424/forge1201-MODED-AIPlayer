//! Dig time as prismarine-block's `Block.digTime(heldItemType, creative, inWater, notOnGround, enchantments, effects)` computes it, in doubles and in the
//! same order of operations (the JS bot's `src/build/move.js` digTicksOf calls it). Milliseconds, `f64::INFINITY` for a block that never breaks, 0 for an
//! instant break.
//!
//! The game-accurate variant with f32 rounding, the 1.21 attributes and the Rust core's table is `aipcore::dig` (src/native/dig.js in JS): this module
//! feeds it with [`super::table::DigIndex`], it does not replace it. The two answer different questions and give different numbers by design.

use super::defs::BlockDef;
use super::registry::Registry;

/// The player side of a dig-time question.
#[derive(Clone, Debug, Default)]
pub struct DigQuery<'a> {
    /// The held item id (`None` or 0: bare hand).
    pub held: Option<u32>,
    pub creative: bool,
    /// "inWater": submerged, so without aqua affinity the speed is divided by 5.
    pub in_water: bool,
    pub not_on_ground: bool,
    /// (enchantment name, level): the name matches by `includes`, as prismarine does ("minecraft:efficiency" is efficiency).
    pub enchantments: &'a [(&'a str, i32)],
    /// (effect id, amplifier): the level is amplifier + 1.
    pub effects: &'a [(u32, i32)],
}

fn enchantment_level(reg: &Registry, name: &str, list: &[(&str, i32)]) -> f64 {
    if reg.enchantment_by_name(name).is_none() {
        return 0.0;
    }
    for &(n, lvl) in list {
        if n.contains(name) {
            return f64::from(lvl);
        }
    }
    0.0
}

fn effect_level(reg: &Registry, name: &str, list: &[(u32, i32)]) -> f64 {
    let Some(d) = reg.effect_by_name(name) else {
        return 0.0;
    };
    list.iter()
        .find(|&&(id, _)| id == d.id)
        .map_or(0.0, |&(_, amp)| f64::from(amp) + 1.0)
}

fn fatigue_multiplier(level: f64) -> f64 {
    if level == 0.0 {
        1.0
    } else if level == 1.0 {
        0.3
    } else if level == 2.0 {
        0.09
    } else if level == 3.0 {
        0.0027
    } else {
        8.1e-4
    }
}

/// Milliseconds to dig `block` (see the module docs).
pub fn dig_time(reg: &Registry, block: &BlockDef, q: &DigQuery) -> f64 {
    if q.creative {
        return 0.0;
    }
    let held = q.held.filter(|&h| h != 0);
    let mut speed = 1.0;
    if let Some(m) = held
        .and_then(|h| reg.tool_multiplier(&block.material, h))
        .filter(|&m| m != 0.0 && !m.is_nan())
    {
        speed = m;
    }
    let eff = enchantment_level(reg, "efficiency", q.enchantments);
    if eff > 0.0 && speed > 1.0 {
        speed += eff * eff + 1.0;
    }
    let haste =
        effect_level(reg, "Haste", q.effects).max(effect_level(reg, "ConduitPower", q.effects));
    if haste > 0.0 {
        speed *= 1.0 + 0.2 * haste;
    }
    let fatigue = effect_level(reg, "MiningFatigue", q.effects);
    if fatigue > 0.0 {
        speed *= fatigue_multiplier(fatigue);
    }
    if q.in_water && enchantment_level(reg, "aqua_affinity", q.enchantments) == 0.0 {
        speed /= 5.0;
    }
    if q.not_on_ground {
        speed /= 5.0;
    }
    let hardness = block.hardness;
    let matching = if reg.can_harvest(block, held) {
        30.0
    } else {
        100.0
    };
    let mut delta = speed / hardness / matching;
    if hardness == -1.0 {
        delta = 0.0;
    }
    if delta == 0.0 {
        return f64::INFINITY;
    }
    if delta >= 1.0 {
        return 0.0;
    }
    (1.0 / delta).ceil() * 50.0
}
