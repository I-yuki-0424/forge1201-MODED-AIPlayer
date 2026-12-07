//! Unit B2FIGHT: the fight reflex's answer to a mob that shoots (docs/proposed/bot-rust/unit-b2fight.md). Measured on the T26 worlds
//! (move_a, Normal): the reflex chased archers across open ground and the bot died to them ("was shot by Skeleton"), and a bot that swam past
//! a drowned holding a trident was impaled. A shooter is fought only within a short dash; farther away the walk goes on, or, when the bot is
//! low and still being hit (or in the water next to a trident), the reflex takes it away out of the shooter's sight. Melee mobs are not
//! judged here (the watcher's own rules).
//!
//! The shooters as vanilla 1.21.1 has them (attack radius, cooldown in ticks on Normal):
//! - skeleton, stray: AbstractSkeleton `RangedBowAttackGoal(this, 1.0, 20, 15.0F)`, `getAttackInterval()` 40 (20 on Hard); the goal backs
//!   off and strafes inside 0.75 of its radius, so a chase across open ground never closes;
//! - bogged: the same goal, intervals 70 (50 on Hard);
//! - pillager: `RangedCrossbowAttackGoal(this, 1.0, 8.0F)` (a charge, then 20 to 40 ticks);
//! - drowned with a trident in its main hand: `DrownedTridentAttackGoal(this, 1.0, 40, 10.0F)` (a RangedAttackGoal: 40 ticks, 8 damage); its
//!   target goal takes a player by day only when the player is in water (`Drowned.okTarget`: `!isDay() || target.isInWater()`).

use crate::skills::world::K;

/// A mob that attacks from afar: its attack radius (blocks) and the ticks between shots on Normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shooter {
    pub range: f64,
    pub interval: u32,
    /// a drowned's trident (its target rule: a player in water by day)
    pub trident: bool,
}

/// How close a shooter must be to be fought: about a second of sprinting (5.6 blocks/s) less what it backs off.
pub const DASH: f64 = 4.0;
/// At or below this health a bot that is being shot leaves the shooter's sight instead of walking on (vanilla regenerates only on a nearly
/// full food bar, slower than a skeleton's two hits in four seconds).
pub const LOW_HP: f64 = 12.0;
/// After a flee from a shooter the bot stays out of its sight until its health is above this (or the fight's time is up).
pub const HOLD_HP: f64 = 16.0;
/// A shooter farther than its range plus this is no concern of the reflex.
pub const MARGIN: f64 = 2.0;

/// The mob `name` (holding `held` in its main hand) as a shooter; None for a melee mob (a drowned without a trident is one).
pub fn shooter(name: &str, held: Option<&str>) -> Option<Shooter> {
    let s = |range: f64, interval: u32| {
        Some(Shooter {
            range,
            interval,
            trident: false,
        })
    };
    match name {
        "skeleton" | "stray" => s(15.0, 40),
        "bogged" => s(15.0, 70),
        "pillager" => s(8.0, 40),
        "drowned" if held == Some("trident") => Some(Shooter {
            range: 10.0,
            interval: 40,
            trident: true,
        }),
        _ => None,
    }
}

/// What the reflex does about a mob it sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// the watcher's own rules (a melee mob, or a shooter within a dash: the sword)
    Fight,
    /// out of the shooter's sight (out of the water, from a trident)
    Away,
    /// not the reflex's: the walk goes on
    Walk,
}

/// What the bot knows of one mob and of itself at the moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// distance to the mob
    pub d: f64,
    /// the mob in sight (a line of free cells from the eye)
    pub sight: bool,
    /// hurt a moment ago
    pub hurt: bool,
    pub hp: f64,
    /// the bot in water
    pub in_water: bool,
}

/// The answer to `s` (None: a melee mob) seen as `l`.
pub fn answer(s: Option<Shooter>, l: Look) -> Answer {
    let Some(s) = s else {
        return Answer::Fight;
    };
    if !l.sight || l.d > s.range + MARGIN {
        return Answer::Walk;
    }
    if l.d <= DASH {
        return Answer::Fight;
    }
    // a trident hits for 8; in the water the bot is slow and the drowned's target (by day the only one it takes)
    if s.trident && l.in_water {
        return Answer::Away;
    }
    if l.hurt && l.hp <= LOW_HP {
        return Answer::Away;
    }
    Answer::Walk
}

/// No solid or partial cell on the line from `a` to `b` (three samples per block, as the reflex's `seeLine`).
pub fn clear(kind: &mut dyn FnMut(i32, i32, i32) -> K, a: [f64; 3], b: [f64; 3]) -> bool {
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    let n = (d * 3.0).ceil() as i64;
    for i in 1..n {
        let t = i as f64 / n as f64;
        let k = kind(
            (a[0] + (b[0] - a[0]) * t).floor() as i32,
            (a[1] + (b[1] - a[1]) * t).floor() as i32,
            (a[2] + (b[2] - a[2]) * t).floor() as i32,
        );
        if k == K::Solid || k == K::Partial {
            return false;
        }
    }
    true
}

/// A bot standing in cell `c` is hidden from a shooter whose eye is at `eye`: its body and its head both behind a block.
pub fn hidden(kind: &mut dyn FnMut(i32, i32, i32) -> K, c: [i32; 3], eye: [f64; 3]) -> bool {
    let (x, y, z) = (
        f64::from(c[0]) + 0.5,
        f64::from(c[1]),
        f64::from(c[2]) + 0.5,
    );
    !clear(kind, eye, [x, y + 0.6, z]) && !clear(kind, eye, [x, y + 1.5, z])
}

/// Cover from a shooter: the nearest standable cell (air, air, a solid floor; one up to two down) within `r` of the feet cell `f` that the
/// shooter at `eye` cannot see ([`hidden`]), at most 3 blocks closer to it and never within a dash of it; the first of equal distance in loop order. None on
/// open ground: then the walk goes on (a flee in the open only keeps the bot in range longer).
pub fn cover_cell(
    kind: &mut dyn FnMut(i32, i32, i32) -> K,
    f: [i32; 3],
    eye: [f64; 3],
    r: i32,
) -> Option<[i32; 3]> {
    let here = (f64::from(f[0]) + 0.5 - eye[0]).hypot(f64::from(f[2]) + 0.5 - eye[2]);
    let mut best: Option<([i32; 3], f64)> = None;
    for dx in -r..=r {
        for dz in -r..=r {
            let flat = f64::from(dx).hypot(f64::from(dz));
            if flat > f64::from(r) {
                continue;
            }
            for dy in [0, -1, 1, -2] {
                let c = [f[0] + dx, f[1] + dy, f[2] + dz];
                let d = flat + f64::from(dy.abs());
                if best.is_some_and(|b| d >= b.1) {
                    continue;
                }
                if kind(c[0], c[1], c[2]) != K::Air
                    || kind(c[0], c[1] + 1, c[2]) != K::Air
                    || kind(c[0], c[1] - 1, c[2]) != K::Solid
                {
                    continue;
                }
                let there = (f64::from(c[0]) + 0.5 - eye[0]).hypot(f64::from(c[2]) + 0.5 - eye[2]);
                if there + 3.0 < here || there <= DASH + 1.0 || !hidden(kind, c, eye) {
                    continue;
                }
                best = Some((c, d));
            }
        }
    }
    best.map(|b| b.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(d: f64) -> Look {
        Look {
            d,
            sight: true,
            hurt: true,
            hp: 20.0,
            in_water: false,
        }
    }

    #[test]
    fn b2fight_shooters_from_the_vanilla_goals() {
        assert_eq!(shooter("skeleton", None).map(|s| s.range), Some(15.0));
        assert_eq!(shooter("stray", Some("bow")).map(|s| s.interval), Some(40));
        assert_eq!(shooter("bogged", None).map(|s| s.interval), Some(70));
        assert_eq!(shooter("pillager", None).map(|s| s.range), Some(8.0));
        let t = shooter("drowned", Some("trident")).expect("a trident drowned");
        assert!(t.trident && t.range == 10.0 && t.interval == 40);
        // a drowned with empty hands (or a fishing rod, a nautilus shell) bites: melee
        assert_eq!(shooter("drowned", None), None);
        assert_eq!(shooter("drowned", Some("fishing_rod")), None);
        assert_eq!(shooter("zombie", None), None);
        assert_eq!(shooter("creeper", None), None);
    }

    #[test]
    fn b2fight_melee_keeps_the_fight_shooters_only_within_a_dash() {
        // melee: always the watcher's own rules, whatever the distance
        assert_eq!(answer(None, look(10.0)), Answer::Fight);
        assert_eq!(answer(shooter("zombie", None), look(2.0)), Answer::Fight);
        let sk = shooter("skeleton", None);
        assert_eq!(answer(sk, look(3.0)), Answer::Fight);
        assert_eq!(answer(sk, look(DASH)), Answer::Fight);
        // hit at 6, 9, 12 blocks on open ground at full health: no chase, the walk goes on
        for d in [6.0, 9.0, 12.0] {
            assert_eq!(answer(sk, look(d)), Answer::Walk, "{d}");
        }
        // out of its range: never the reflex's
        assert_eq!(
            answer(
                sk,
                Look {
                    hp: 4.0,
                    ..look(17.5)
                }
            ),
            Answer::Walk
        );
        // the pillager's radius is 8
        assert_eq!(
            answer(
                shooter("pillager", None),
                Look {
                    hp: 4.0,
                    ..look(11.0)
                }
            ),
            Answer::Walk
        );
    }

    #[test]
    fn b2fight_low_and_shot_leaves_the_line_of_sight() {
        let sk = shooter("skeleton", None);
        let low = Look {
            hp: 8.0,
            ..look(12.0)
        };
        assert_eq!(answer(sk, low), Answer::Away);
        // not hurt a moment ago: nothing to run from
        assert_eq!(answer(sk, Look { hurt: false, ..low }), Answer::Walk);
        // behind a block it cannot shoot: the walk goes on
        assert_eq!(
            answer(
                sk,
                Look {
                    sight: false,
                    ..low
                }
            ),
            Answer::Walk
        );
        // within a dash even low: the sword (running would take every arrow in the back)
        assert_eq!(answer(sk, Look { d: 3.0, ..low }), Answer::Fight);
    }

    #[test]
    fn b2fight_cover_behind_a_block_or_a_step_down() {
        let eye = [12.5, 2.5, 0.5];
        // open ground: none
        let mut open = |_x: i32, y: i32, _z: i32| if y <= 0 { K::Solid } else { K::Air };
        assert_eq!(cover_cell(&mut open, [0, 1, 0], eye, 8), None);
        // a wall piece at x 3, z 3..5, two high: the cell behind it
        let mut wall = |x: i32, y: i32, z: i32| {
            if y <= 0 || (x == 3 && (3..=5).contains(&z) && y <= 2) {
                K::Solid
            } else {
                K::Air
            }
        };
        let c = cover_cell(&mut wall, [0, 1, 0], eye, 8).expect("behind the wall");
        assert!(
            hidden(&mut wall, c, eye) && c[0] <= 2 && (3..=5).contains(&c[2]),
            "{c:?}"
        );
        assert!(!hidden(&mut wall, [0, 1, 0], eye));
        // a ditch two deep beside the bot (x -3..-1): a step down behind the terrain
        let mut ditch = |x: i32, y: i32, _z: i32| {
            if y <= -2 || (y <= 0 && !(-3..=-1).contains(&x)) {
                K::Solid
            } else {
                K::Air
            }
        };
        let c = cover_cell(&mut ditch, [0, 1, 0], eye, 8).expect("in the ditch");
        assert_eq!(c[1], -1, "{c:?}");
        // never towards the shooter: cover only past it is none
        let mut far = |x: i32, y: i32, z: i32| {
            if y <= 0 || (x == 14 && z == 0 && y <= 3) {
                K::Solid
            } else {
                K::Air
            }
        };
        assert_eq!(cover_cell(&mut far, [0, 1, 0], eye, 8), None);
    }

    #[test]
    fn b2fight_out_of_the_water_next_to_a_trident() {
        let tr = shooter("drowned", Some("trident"));
        let swim = Look {
            hurt: false,
            in_water: true,
            ..look(8.0)
        };
        // in the water within its range: out, even unhurt (one trident is 8 of 20)
        assert_eq!(answer(tr, swim), Answer::Away);
        // on land at full health: the walk goes on (by day it does not take a player on land)
        assert_eq!(
            answer(
                tr,
                Look {
                    in_water: false,
                    ..swim
                }
            ),
            Answer::Walk
        );
        // beyond its range plus the margin: the swim goes on
        assert_eq!(answer(tr, Look { d: 12.5, ..swim }), Answer::Walk);
        // a bare-handed drowned close by: the sword as before
        assert_eq!(answer(shooter("drowned", None), swim), Answer::Fight);
    }
}
