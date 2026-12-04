//! The hatching blocks (unit U14, docs/proposed/fabric-engine/unit-U14.md), on the level's random (Sim.rt.random):
//!   TurtleEggBlock.randomTick: shouldUpdateHatchLevel (the time of day between 0.65 and 0.69, else 1 in 500) and on #sand: HATCH + 1
//!     (the crack sound's pitch draw), at HATCH 2 the eggs hatch (the hatch sound's draw, removeBlock, per egg levelEvent 2001 and a
//!     Turtle at x + 0.3 + 0.2 j, z + 0.3: age -24000, its home the egg's cell); onPlace on sand: levelEvent 2012.
//!   FrogspawnBlock: onPlace schedules the hatch nextInt(3600, 12000) ticks later; tick: without water source below and no fluid above it
//!     is destroyed, else destroyed and nextInt(2, 6) tadpoles at clamp(nextDouble, 0.2, 0.8) offsets, y - 0.5, yaw nextInt(1, 361),
//!     persistent; updateShape: air when it cannot survive.
//!   SnifferEggBlock: onPlace (every state change) schedules 24000 / 3 (12000 / 3 on #sniffer_egg_hatch_boost: moss, levelEvent 3009) +
//!     nextInt(300); tick: HATCH + 1 with the crack sound's draw, at HATCH 2 the hatch sound's draw, destroyBlock and a baby Sniffer at
//!     the cell's centre with yaw wrapDegrees(nextFloat x 360).
//! The mobs come out as Effect::Hatch for the server (entities.rs). Trampling (stepOn / fallOn's destroyEgg) is in u15.rs. Not modelled:
//! the game events of the blocks (BLOCK_CHANGE, BLOCK_DESTROY, BLOCK_PLACE).
use super::{Kind, Server};
use crate::redstone::{self as rs, Effect};
use crate::sim::Sim;

type P = [i32; 3];
pub const TURTLE: u8 = 0;
pub const TADPOLE: u8 = 1;
pub const SNIFFER: u8 = 2;

fn nm(s: &Sim, st: u16) -> String { s.d.block(st).name.clone() }
fn int(s: &Sim, st: u16, k: &str) -> i32 { rs::pr(&s.d, st, k).parse().unwrap_or(0) }
fn at(s: &Sim, p: P) -> u16 { s.blk(p[0], p[1], p[2]).unwrap_or(s.d.air) }
/// DimensionType.timeOfDay(dayTime).
pub fn time_of_day(day: i64) -> f32 {
    let x = day as f64 / 24000.0 - 0.25;
    let d = x - x.floor();
    let e = 0.5 - (d * std::f64::consts::PI).cos() / 2.0;
    (d * 2.0 + e) as f32 / 3.0f32
}
/// BlockTags.SAND.
fn sand(n: &str) -> bool { matches!(n, "sand" | "red_sand" | "suspicious_sand") }
/// RandomSource.nextInt(a, b): a + nextInt(b - a).
fn next_between(r: &mut crate::jrand::JRandom, a: i32, b: i32) -> i32 { a + r.next_int_b(b - a) }
/// The fluid of a cell is the water source (water level 0, bubble columns, the water plants, waterlogged blocks).
fn water_source(s: &Sim, p: P) -> bool {
    let st = at(s, p);
    let n = nm(s, st);
    (n == "water" && rs::pr(&s.d, st, "level") == "0") || matches!(n.as_str(), "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") || rs::pr(&s.d, st, "waterlogged") == "true"
}
fn no_fluid(s: &Sim, p: P) -> bool {
    let st = at(s, p);
    let n = nm(s, st);
    !matches!(n.as_str(), "water" | "lava" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") && rs::pr(&s.d, st, "waterlogged") != "true"
}
/// FrogspawnBlock.canSurvive (mayPlaceOn the cell below).
pub fn frogspawn_survives(s: &Sim, p: P) -> bool { water_source(s, [p[0], p[1] - 1, p[2]]) && no_fluid(s, p) }

/// TurtleEggBlock.randomTick.
pub fn turtle_egg_random_tick(s: &mut Sim, p: P, st: u16) {
    let f = time_of_day(s.rs.day);
    let upd = if (f as f64) < 0.69 && (f as f64) > 0.65 { true } else { s.rt.random.next_int_b(500) == 0 };
    if !upd || !sand(&nm(s, at(s, [p[0], p[1] - 1, p[2]]))) { return; }
    let i = int(s, st, "hatch");
    let _pitch = s.rt.random.next_float();
    if i < 2 {
        let u = rs::with(&s.d, st, "hatch", &(i + 1).to_string());
        rs::level_set(s, p, u, 2);
    } else {
        let air = s.d.air;
        rs::level_set(s, p, air, 3);
        for j in 0..int(s, st, "eggs") {
            s.rs.out.push(Effect::LevelEvent(2001, p, st));
            s.rs.out.push(Effect::Hatch { kind: TURTLE, pos: [p[0] as f64 + 0.3 + j as f64 * 0.2, p[1] as f64, p[2] as f64 + 0.3], yaw: 0.0, home: p });
        }
    }
}
/// TurtleEggBlock.onPlace: levelEvent 2012 on sand.
pub fn turtle_egg_on_place(s: &mut Sim, p: P, st: u16) { if sand(&nm(s, at(s, [p[0], p[1] - 1, p[2]]))) { s.rs.out.push(Effect::LevelEvent(2012, p, 15)); let _ = st; } }
/// FrogspawnBlock.onPlace.
pub fn frogspawn_on_place(s: &mut Sim, p: P, st: u16) { let d = next_between(&mut s.rt.random, 3600, 12000); rs::schedule_block(s, p, st, d as i64); }
/// Level.destroyBlock(pos, false): levelEvent 2001 and air.
fn destroy(s: &mut Sim, p: P, st: u16) { s.rs.out.push(Effect::LevelEvent(2001, p, st)); let air = s.d.air; rs::level_set(s, p, air, 3); }
/// FrogspawnBlock.tick.
pub fn frogspawn_tick(s: &mut Sim, p: P, st: u16) {
    if !frogspawn_survives(s, p) { destroy(s, p, st); return; }
    destroy(s, p, st);
    let i = next_between(&mut s.rt.random, 2, 6);
    let off = |r: &mut crate::jrand::JRandom| r.next_double().clamp(0.2f32 as f64, 0.7999999970197678);
    for _ in 1..=i {
        let d = p[0] as f64 + off(&mut s.rt.random);
        let e = p[2] as f64 + off(&mut s.rt.random);
        let k = next_between(&mut s.rt.random, 1, 361);
        s.rs.out.push(Effect::Hatch { kind: TADPOLE, pos: [d, p[1] as f64 - 0.5, e], yaw: k as f32, home: p });
    }
}
/// SnifferEggBlock.onPlace.
pub fn sniffer_egg_on_place(s: &mut Sim, p: P, st: u16) {
    let boost = nm(s, at(s, [p[0], p[1] - 1, p[2]])) == "moss_block";
    if boost { s.rs.out.push(Effect::LevelEvent(3009, p, 0)); }
    let j = if boost { 12000 } else { 24000 } / 3;
    let d = j + s.rt.random.next_int_b(300);
    let id = s.d.bid("sniffer_egg");
    let _ = st;
    rs::schedule_block(s, p, id, d as i64);
}
/// SnifferEggBlock.tick.
pub fn sniffer_egg_tick(s: &mut Sim, p: P, st: u16) {
    let h = int(s, st, "hatch");
    let _pitch = s.rt.random.next_float();
    if h != 2 {
        let u = rs::with(&s.d, st, "hatch", &(h + 1).to_string());
        rs::level_set(s, p, u, 2);
    } else {
        destroy(s, p, st);
        let yaw = super::wrap(s.rt.random.next_float() * 360.0);
        s.rs.out.push(Effect::Hatch { kind: SNIFFER, pos: [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5], yaw, home: p });
    }
}

impl Server {
    /// The mob of an Effect::Hatch: a baby turtle with its home, a persistent tadpole, a baby sniffer.
    pub fn hatch_spawn(&mut self, kind: u8, pos: [f64; 3], yaw: f32, home: P) {
        let k = match kind { TURTLE => Kind::Turtle, TADPOLE => Kind::Tadpole, _ => Kind::Sniffer };
        let mut m = self.new_mob(k, pos, yaw);
        m.head = yaw; m.body = yaw;
        match kind {
            TURTLE => { m.own.age = -24000; self.set_baby(&mut m, true); if let Some(a) = m.amph.as_mut() { a.home = home; } else { let mut a = Box::<super::amphib::Amph>::default(); a.home = home; m.amph = Some(a); } }
            TADPOLE => m.persistent = true,
            _ => { m.own.age = -24000; self.set_baby(&mut m, true); }
        }
        self.add_mob(m);
    }
}
