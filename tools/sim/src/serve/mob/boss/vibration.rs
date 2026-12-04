//! A minimal GameEvent dispatch and the VibrationSystem of vanilla 1.21.1 for the sculk sensor (unit U11):
//!   the events the server posts where it already acts (BLOCK_PLACE and BLOCK_DESTROY of a player, STEP of a mob, PROJECTILE_LAND of an
//!     arrow), each at its position with the source entity and the affected state (GameEvent.Context);
//!   GameEventDispatcher.post -> EuclideanGameEventListenerRegistry: every sculk sensor whose cell is within its listener radius 8 of the
//!     event's cell (BlockPos.distSqr) handles it at once (DeliveryMode UNSPECIFIED);
//!   VibrationSystem.Listener.handleGameEvent: no vibration in travel, isValidVibration (the VIBRATIONS tag = the events with a frequency;
//!     not from a spectator; a sneaking entity's IGNORE_VIBRATIONS_SNEAKING events ignored; an affected state in DAMPENS_VIBRATIONS (wool,
//!     carpets) ignored), canReceiveVibration (INACTIVE; not its own placing or breaking), isOccluded (the six start points nudged 1e-5 from
//!     the event cell's centre, each line to the sensor's centre crossing an OCCLUDES_VIBRATION_SIGNALS block (wool): BlockGetter's
//!     traverseBlocks), then VibrationSelector.addCandidate (the nearer one of the same tick, on a tie the higher frequency);
//!   VibrationSystem.Ticker.tick (the block entity's ticker, after the entities): the candidate of an earlier tick becomes the vibration with
//!     the travel time floor(distance); when it arrives SculkSensorBlockEntity.VibrationUser.onReceiveVibration keeps the frequency and
//!     activates the sensor with getRedstoneStrengthForDistance (redstone.rs `sculk_activate`; the comparator reads the frequency while
//!     ACTIVE).
//! Not modelled: the other events and listeners (calibrated sensors, shriekers, wardens, allays), resonance, the vibration particles.
use super::super::{Liv, Server};
use std::collections::HashMap;

/// The GameEvents the server posts (the vanilla name, VibrationSystem.VIBRATION_FREQUENCY_FOR_EVENT).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ge { Step, ProjectileLand, BlockDestroy, BlockPlace, HitGround, EntityDie, Explode }
impl Ge {
    pub fn frequency(self) -> i32 { match self { Ge::Step => 1, Ge::ProjectileLand | Ge::HitGround => 2, Ge::BlockDestroy => 12, Ge::BlockPlace => 13, Ge::EntityDie | Ge::Explode => 15 } }
    /// GameEventTags.IGNORE_VIBRATIONS_SNEAKING.
    pub fn ignored_sneaking(self) -> bool { matches!(self, Ge::Step | Ge::HitGround) }
}
/// VibrationInfo.
#[derive(Clone, Copy, Debug)]
pub struct Info { pub ev: Ge, pub distance: f32, pub pos: [f64; 3], pub source: Option<i32> }
/// A sculk sensor's VibrationSystem.Data: the selector's candidate (with its tick), the vibration in travel, the travel time.
#[derive(Clone, Debug, Default)]
pub struct Data { pub candidate: Option<(Info, i64)>, pub current: Option<Info>, pub travel: i32 }
/// The listeners' data by cell.
#[derive(Clone, Debug, Default)]
pub struct Store { pub sensors: HashMap<[i32; 3], Data>,
    /// The sculk sensors of the loaded tile per section (the tile never changes; `Sim.sculk` holds the ones set since).
    pub tile_secs: HashMap<[i32; 3], Vec<[i32; 3]>> }

/// BlockTags.OCCLUDES_VIBRATION_SIGNALS (#wool).
fn occludes(n: &str) -> bool { n.ends_with("_wool") }
/// BlockTags.DAMPENS_VIBRATIONS (#wool, #wool_carpets).
fn dampens(n: &str) -> bool { n.ends_with("_wool") || n.ends_with("_carpet") && n != "moss_carpet" }
fn center(c: [i32; 3]) -> [f64; 3] { [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5] }
fn cell(v: [f64; 3]) -> [i32; 3] { [v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32] }
fn dist_sqr(a: [i32; 3], b: [i32; 3]) -> f64 { let d = [(a[0] - b[0]) as f64, (a[1] - b[1]) as f64, (a[2] - b[2]) as f64]; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] }
/// VibrationSystem.getRedstoneStrengthForDistance.
pub fn strength_for_distance(f: f32, i: i32) -> i32 { let d = 15.0 / i as f64; 1.max(15 - (d * f as f64).floor() as i32) }

/// BlockGetter.traverseBlocks from `a` to `b`: the first cell for which `hit` holds.
pub fn traverse(a: [f64; 3], b: [f64; 3], hit: &mut dyn FnMut([i32; 3]) -> bool) -> bool {
    if a == b { return false; }
    let lerp = |t: f64, x: f64, y: f64| x + t * (y - x);
    let (d, e, f) = (lerp(-1.0E-7, b[0], a[0]), lerp(-1.0E-7, b[1], a[1]), lerp(-1.0E-7, b[2], a[2]));
    let (g, h, i) = (lerp(-1.0E-7, a[0], b[0]), lerp(-1.0E-7, a[1], b[1]), lerp(-1.0E-7, a[2], b[2]));
    let (mut j, mut k, mut l) = (g.floor() as i32, h.floor() as i32, i.floor() as i32);
    if hit([j, k, l]) { return true; }
    let (m, n, o) = (d - g, e - h, f - i);
    let sign = |x: f64| if x == 0.0 { 0 } else if x > 0.0 { 1 } else { -1 };
    let (p, q, r) = (sign(m), sign(n), sign(o));
    let s = if p == 0 { f64::MAX } else { p as f64 / m };
    let t = if q == 0 { f64::MAX } else { q as f64 / n };
    let u = if r == 0 { f64::MAX } else { r as f64 / o };
    let frac = |x: f64| x - x.floor();
    let mut v = s * if p > 0 { 1.0 - frac(g) } else { frac(g) };
    let mut w = t * if q > 0 { 1.0 - frac(h) } else { frac(h) };
    let mut x = u * if r > 0 { 1.0 - frac(i) } else { frac(i) };
    while v <= 1.0 || w <= 1.0 || x <= 1.0 {
        if v < w { if v < x { j += p; v += s; } else { l += r; x += u; } } else if w < x { k += q; w += t; } else { l += r; x += u; }
        if hit([j, k, l]) { return true; }
    }
    false
}

impl Server {
    /// VibrationSystem.Listener.isOccluded.
    pub fn vibration_occluded(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let a = center(cell(from)); let b = center(cell(to));
        let off = 1.0E-5f32 as f64;
        // Direction.values(): down, up, north, south, west, east
        let dirs: [[f64; 3]; 6] = [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        dirs.iter().all(|dv| {
            let st = [a[0] + dv[0] * off, a[1] + dv[1] * off, a[2] + dv[2] * off];
            traverse(st, b, &mut |c| occludes(self.s.name(c[0], c[1], c[2])))
        })
    }
    /// Level.gameEvent(event, pos, Context(source, affected state)) as far as the sculk sensors hear it.
    pub fn game_event(&mut self, ev: Ge, pos: [f64; 3], source: Option<&Liv>, affected: Option<u16>) {
        // isValidVibration's parts that do not depend on the listener
        if let Some(l) = source { if l.spectator || (l.sneak && ev.ignored_sneaking()) { return; } }
        if affected.map_or(false, |st| dampens(&self.d.block(st).name)) { return; }
        let ec = cell(pos);
        let now = self.game_time();
        let r = 8;
        for c in self.sensors_near(ec, r) {
            let [x, y, z] = c;
            if self.s.name(x, y, z) != "sculk_sensor" || dist_sqr(c, ec) > (r * r) as f64 { continue; }
            if self.ents.boss.vib.sensors.get(&c).map_or(false, |d| d.current.is_some()) { continue; }
            // canReceiveVibration: not its own placing or breaking, INACTIVE
            if c == ec && matches!(ev, Ge::BlockDestroy | Ge::BlockPlace) { continue; }
            let st = self.s.blk(x, y, z).unwrap_or(self.d.air);
            if crate::redstone::pr(&self.d, st, "sculk_sensor_phase") != "inactive" { continue; }
            let lc = center(c);
            if self.vibration_occluded(pos, lc) { continue; }
            let info = Info { ev, distance: crate::serve::mob::dist2(pos, lc).sqrt() as f32, pos, source: source.map(|l| l.id) };
            let data = self.ents.boss.vib.sensors.entry(c).or_default();
            // VibrationSelector.addCandidate
            let replace = match &data.candidate {
                None => true,
                Some((o, t)) => *t == now && (info.distance < o.distance || !(info.distance > o.distance) && ev.frequency() > o.ev.frequency()),
            };
            if replace { data.candidate = Some((info, now)); }
        }
    }
    /// The sculk sensor cells that may lie within `r` of `ec` (the tile's, by section and cached, and `Sim.sculk`), in cell order.
    fn sensors_near(&mut self, ec: [i32; 3], r: i32) -> Vec<[i32; 3]> {
        let mut out: Vec<[i32; 3]> = vec![];
        let sec = |v: i32| v.div_euclid(16);
        for sy in sec(ec[1] - r)..=sec(ec[1] + r) { for sz in sec(ec[2] - r)..=sec(ec[2] + r) { for sx in sec(ec[0] - r)..=sec(ec[0] + r) {
            let k = [sx, sy, sz];
            if !self.ents.boss.vib.tile_secs.contains_key(&k) {
                let mut v = vec![];
                for y in 0..16 { for z in 0..16 { for x in 0..16 {
                    let c = [sx * 16 + x, sy * 16 + y, sz * 16 + z];
                    if let Some(b) = self.s.tile.get(c[0], c[1], c[2]) { if self.d.block(b).name == "sculk_sensor" { v.push(c); } }
                } } }
                self.ents.boss.vib.tile_secs.insert(k, v);
            }
            if let Some(v) = self.ents.boss.vib.tile_secs.get(&k) { out.extend(v.iter().filter(|c| (c[0] - ec[0]).abs() <= r && (c[1] - ec[1]).abs() <= r && (c[2] - ec[2]).abs() <= r)); }
        } } }
        out.extend(self.s.sculk.iter().map(|&(x, y, z)| [x, y, z]).filter(|c| (c[0] - ec[0]).abs() <= r && (c[1] - ec[1]).abs() <= r && (c[2] - ec[2]).abs() <= r));
        out.sort_by_key(|c| (c[1], c[2], c[0]));
        out.dedup();
        out
    }
    /// VibrationSystem.Ticker.tick of every sculk sensor that has data (the block entities' ticks, in cell order).
    pub fn tick_vibrations(&mut self) {
        if self.ents.boss.vib.sensors.is_empty() { return; }
        let now = self.game_time();
        let mut cells: Vec<[i32; 3]> = self.ents.boss.vib.sensors.keys().copied().collect();
        cells.sort();
        for c in cells {
            if self.s.name(c[0], c[1], c[2]) != "sculk_sensor" { self.ents.boss.vib.sensors.remove(&c); continue; }
            let Some(mut d) = self.ents.boss.vib.sensors.remove(&c) else { continue };
            if d.current.is_none() {
                if let Some((info, t)) = d.candidate { if t < now { d.current = Some(info); d.travel = info.distance.floor() as i32; d.candidate = None; } }
            }
            if let Some(info) = d.current {
                d.travel -= 1;
                if d.travel <= 0 {
                    // receiveVibration -> SculkSensorBlockEntity.VibrationUser.onReceiveVibration
                    let f = dist_sqr(cell(info.pos), c).sqrt() as f32;
                    crate::redstone::sculk_activate(&mut self.s, c, strength_for_distance(f, 8), info.ev.frequency());
                    d.current = None;
                }
            }
            if d.current.is_some() || d.candidate.is_some() { self.ents.boss.vib.sensors.insert(c, d); }
        }
    }
}
