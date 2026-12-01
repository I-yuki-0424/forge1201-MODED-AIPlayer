//! How long a block takes to break: src/native/dig.js `destroy` (BlockState.getDestroyProgress, Player.getDestroySpeed of 1.20-1.21).
//!
//! The per-block facts come from the table (hardness: `N_HARDNESS`; the block's material and harvest-tool set as small indices in flag
//! bits 56..59 and 60..63, assigned in JS by `src/core/dig.js`). The player side (enchantment, effect and attribute levels, which JS reads
//! from its own object shapes) arrives as numbers, with the held tool's multiplier per material and the harvest sets it satisfies. The
//! float arithmetic is the game's: every step is rounded to f32 where the JS rounds with `Math.fround`, in the same order.

use crate::flags::{DIG_HAR_SHIFT, DIG_MAT_SHIFT, N_HARDNESS};
use crate::table::Table;

/// The most materials / harvest sets one registry can index (index 15 marks "did not fit": JS then computes the call itself).
pub const MAX_INDEX: usize = 15;
const FATIGUE: [f64; 5] = [1.0, 0.3, 0.09, 0.0027, 8.1e-4];
/// A tick count's safety bound (as in JS).
const TICK_LIMIT: u32 = 1_000_000;

#[inline]
fn f(x: f64) -> f64 {
    x as f32 as f64
}

/// The player and the held tool, as numbers.
#[derive(Clone, Debug)]
pub struct Params<'a> {
    /// Bit k set: harvest set k accepts the held tool (or has no tool restriction).
    pub harvest: u32,
    pub efficiency: f64,
    /// max(Haste, Conduit power) level.
    pub haste: f64,
    pub fatigue: f64,
    /// The block_break_speed attribute, when the server sent one.
    pub scale: Option<f64>,
    /// The submerged_mining_speed attribute, when sent (only read with eyes in water).
    pub submerged: Option<f64>,
    pub eye_in_water: bool,
    pub aqua_affinity: bool,
    pub on_ground: bool,
    /// The held tool's speed per material index (1 where it has none).
    pub speed: &'a [f64],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    pub progress: f64,
    pub ticks: f64,
    pub correct_tool: bool,
    pub speed: f64,
}

/// Per-tick progress and ticks to break the block of state `s`.
pub fn destroy(t: &Table, s: u32, p: &Params) -> Result<Out, &'static str> {
    let hardness = t.num(s, N_HARDNESS);
    if hardness.is_nan() {
        return Err("dig: state outside the table");
    }
    if hardness == -1.0 {
        return Ok(Out {
            progress: 0.0,
            ticks: f64::INFINITY,
            correct_tool: false,
            speed: 0.0,
        });
    }
    let fl = t.flags(s);
    let mat = ((fl >> DIG_MAT_SHIFT) & 15) as usize;
    let har = ((fl >> DIG_HAR_SHIFT) & 15) as usize;
    if mat >= MAX_INDEX || har >= MAX_INDEX || mat >= p.speed.len() {
        return Err("dig: material or harvest set not indexed");
    }
    let mut v = f(p.speed[mat]);
    if v > 1.0 && p.efficiency > 0.0 {
        v = f(v + f(p.efficiency * p.efficiency + 1.0));
    }
    if p.haste > 0.0 {
        v = f(v * f(1.0 + f(p.haste * f(0.2))));
    }
    if p.fatigue > 0.0 {
        v = f(v * f(FATIGUE[(p.fatigue as usize).min(4)]));
    }
    if let Some(k) = p.scale {
        v = f(v * f(k));
    }
    if p.eye_in_water {
        if let Some(k) = p.submerged {
            v = f(v * f(k));
        } else if !p.aqua_affinity {
            v = f(v / 5.0);
        }
    }
    if !p.on_ground {
        v = f(v / 5.0);
    }
    let harvest = (p.harvest >> har) & 1 == 1;
    let progress = f(f(v / f(hardness)) / if harvest { 30.0 } else { 100.0 });
    let out = |ticks| Out {
        progress,
        ticks,
        correct_tool: harvest,
        speed: v,
    };
    if progress.is_nan() || progress <= 0.0 {
        return Ok(out(f64::INFINITY));
    }
    if progress >= 1.0 {
        return Ok(out(0.0));
    }
    let (mut acc, mut ticks) = (0.0f64, 0u32);
    while acc < 1.0 && ticks < TICK_LIMIT {
        acc = f(acc + progress);
        ticks += 1;
    }
    Ok(out(ticks as f64))
}

/// The wire form: `a` = [harvest mask, efficiency, haste, fatigue, has scale, scale, has submerged, submerged, eye in water, aqua affinity,
/// on ground, speed per material...]; result [progress, ticks, correct tool, speed].
pub fn run(t: &Table, s: u32, a: &[f64]) -> Result<[f64; 4], &'static str> {
    if a.len() < 12 {
        return Err("dig: input too short");
    }
    let opt = |has: f64, v: f64| if has != 0.0 { Some(v) } else { None };
    let p = Params {
        harvest: a[0] as u32,
        efficiency: a[1],
        haste: a[2],
        fatigue: a[3],
        scale: opt(a[4], a[5]),
        submerged: opt(a[6], a[7]),
        eye_in_water: a[8] != 0.0,
        aqua_affinity: a[9] != 0.0,
        on_ground: a[10] != 0.0,
        speed: &a[11..],
    };
    let o = destroy(t, s, &p)?;
    Ok([o.progress, o.ticks, o.correct_tool as u8 as f64, o.speed])
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use crate::abi;

    /// Destroy progress of state `s` in the table `h` (see `run`): 0 on success, the result in the out buffer.
    ///
    /// # Safety
    /// `p` from `alloc`, holding `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn dig_destroy(h: u32, s: u32, p: *const f64, n: usize) -> i32 {
        let Some(t) = abi::table(h) else {
            return abi::fail(-1, "dig: no such table");
        };
        match super::run(&t, s, abi::slice(p, n)) {
            Ok(v) => {
                abi::put_out(&v);
                0
            }
            Err(e) => abi::fail(-2, e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // state 0: stone-like (hardness 1.5, material 0, harvest set 1), state 1: bedrock (-1), state 2: dirt (0.5, material 1, any tool = set 0)
    fn table() -> Table {
        let fl = |m: u64, h: u64| m << DIG_MAT_SHIFT | h << DIG_HAR_SHIFT;
        Table::from_rows(&[
            (fl(0, 1), vec![(N_HARDNESS, 1.5)], vec![]),
            (0, vec![(N_HARDNESS, -1.0)], vec![]),
            (fl(1, 0), vec![(N_HARDNESS, 0.5)], vec![]),
        ])
    }
    fn p(speed: &[f64]) -> Params<'_> {
        Params {
            harvest: 0b11,
            efficiency: 0.0,
            haste: 0.0,
            fatigue: 0.0,
            scale: None,
            submerged: None,
            eye_in_water: false,
            aqua_affinity: false,
            on_ground: true,
            speed,
        }
    }

    #[test]
    fn diamond_pickaxe_on_stone_is_six_ticks() {
        // 8 / 1.5 / 30 = 0.1778 per tick
        let sp = [8.0, 1.0];
        assert_eq!(destroy(&table(), 0, &p(&sp)).unwrap().ticks, 6.0);
        let mut q = p(&sp);
        q.efficiency = 5.0;
        assert_eq!(destroy(&table(), 0, &q).unwrap().ticks, 2.0);
        let mut q = p(&sp);
        q.haste = 2.0;
        assert_eq!(destroy(&table(), 0, &q).unwrap().ticks, 5.0);
        let mut q = p(&sp);
        q.fatigue = 1.0;
        assert_eq!(destroy(&table(), 0, &q).unwrap().ticks, 19.0);
        let mut q = p(&sp);
        q.eye_in_water = true;
        assert_eq!(destroy(&table(), 0, &q).unwrap().ticks, 29.0);
        q.on_ground = false;
        q.eye_in_water = false;
        assert_eq!(destroy(&table(), 0, &q).unwrap().ticks, 29.0);
    }

    #[test]
    fn unbreakable_instant_and_wrong_tool() {
        let sp = [8.0, 1.0];
        let t = table();
        let b = destroy(&t, 1, &p(&sp)).unwrap();
        assert_eq!(
            (b.ticks, b.progress, b.correct_tool),
            (f64::INFINITY, 0.0, false)
        );
        // dirt by hand: 1 / 0.5 / 30 = 0.0667 -> 15 ticks (float sum)
        assert_eq!(destroy(&t, 2, &p(&sp)).unwrap().ticks, 15.0);
        // stone without a harvesting tool: /100
        let mut q = p(&sp);
        q.harvest = 0b01;
        let w = destroy(&t, 0, &q).unwrap();
        assert!(!w.correct_tool && w.ticks > 15.0);
        // hardness 0 is instant
        let z = Table::from_rows(&[(0, vec![(N_HARDNESS, 0.0)], vec![])]);
        assert_eq!(destroy(&z, 0, &p(&sp)).unwrap().ticks, 0.0);
        assert!(destroy(&t, 9, &p(&sp)).is_err());
    }

    #[test]
    fn attributes_and_aqua_affinity() {
        let sp = [8.0, 1.0];
        let t = table();
        let mut q = p(&sp);
        q.eye_in_water = true;
        q.aqua_affinity = true;
        assert_eq!(destroy(&t, 0, &q).unwrap().ticks, 6.0);
        q.submerged = Some(0.2);
        assert_eq!(destroy(&t, 0, &q).unwrap().ticks, 29.0);
        q.scale = Some(2.0);
        q.submerged = None;
        assert_eq!(destroy(&t, 0, &q).unwrap().ticks, 3.0);
    }

    #[test]
    fn wire_form() {
        let a = [
            3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 8.0, 1.0,
        ];
        let o = run(&table(), 0, &a).unwrap();
        assert_eq!((o[1], o[2]), (6.0, 1.0));
        assert!(run(&table(), 0, &a[..5]).is_err());
    }
}
