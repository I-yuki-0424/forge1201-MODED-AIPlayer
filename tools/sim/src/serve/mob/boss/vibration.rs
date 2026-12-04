//! The GameEvent dispatch and the VibrationSystem of vanilla 1.21.1 (unit U11, completed by unit U12):
//!   the events the server posts where it acts (Ge: STEP, PROJECTILE_LAND, BLOCK_PLACE / DESTROY, ENTITY_DAMAGE / DIE, EXPLODE, EAT, the
//!     containers, the note block, lightning, the shrieker's SHRIEK and the sensors' SCULK_SENSOR_TENDRILS_CLICKING, RESONATE_1..15), each at
//!     its position with the source entity, the projectile's owner and the affected state (GameEvent.Context);
//!   GameEventDispatcher.post -> the listeners in the sections within the event's notificationRadius (16, SHRIEK 32, the jukebox 10), each
//!     handling it when its own cell is within its listener radius of the event's cell (BlockPos.distSqr; DeliveryMode UNSPECIFIED): sculk
//!     sensors (8), calibrated sculk sensors (16), sculk shriekers (8) and the wardens (16) and allays (16) at their eyes (EntityPositionSource);
//!   VibrationSystem.Listener.handleGameEvent: no vibration in travel, isValidVibration (the listener's tag: VIBRATIONS, WARDEN_CAN_LISTEN,
//!     SHRIEKER_CAN_LISTEN, ALLAY_CAN_LISTEN; not from a spectator; IGNORE_VIBRATIONS_SNEAKING of a sneaking entity; an entity that
//!     dampensVibrations (the warden); an affected state in DAMPENS_VIBRATIONS), the user's canReceiveVibration (the sensor INACTIVE and not
//!     its own placing or breaking; the calibrated sensor's back signal filter; the shrieker not shrieking and a player behind the event; the
//!     warden's; the allay's liked note block), isOccluded (traverseBlocks through wool), VibrationSelector.addCandidate;
//!   VibrationSystem.Ticker.tick (the block entities after the entities; the warden before its own tick, the allay after it): the candidate
//!     of an earlier tick travels floor(distance) ticks, then the user's onReceiveVibration: SculkSensorBlock.activate (redstone.rs
//!     `sculk_activate`, the calibrated sensor 10 active ticks), tryResonateVibration on amethyst blocks and the TENDRILS_CLICKING event;
//!     SculkShriekerBlockEntity.tryShriek (shrieker.rs); Warden's and Allay's VibrationUser (warden.rs, allay.rs).
//!   SculkSensorBlock.stepOn (a mob but the warden on an INACTIVE sensor: forceScheduleVibration of STEP).
//! Not modelled: the listeners' exact section iteration order (cells sorted by y, z, x, then the entities in list order), the vibration
//! particles, the avoid_vibration advancement, entities riding (getControllingPassenger) and item entities' owners for tryGetPlayer.
use super::super::{Kind, Liv, Mob, Server};
use std::collections::HashMap;

/// The GameEvents the server posts (the vanilla name, VibrationSystem.VIBRATION_FREQUENCY_FOR_EVENT).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ge { Step, Swim, Flap, ProjectileLand, HitGround, Splash, ItemInteractFinish, ProjectileShoot, InstrumentPlay, EntityAction, Unequip, Equip, EntityDismount,
    EntityInteract, Shear, EntityMount, EntityDamage, Drink, Eat, ContainerClose, BlockClose, BlockDeactivate, ContainerOpen, BlockOpen, BlockActivate, PrimeFuse,
    NoteBlockPlay, BlockChange, BlockDestroy, FluidPickup, BlockPlace, FluidPlace, EntityPlace, LightningStrike, Teleport, EntityDie, Explode, BlockAttach, BlockDetach,
    /// RESONATE_1 .. RESONATE_15.
    Resonate(u8), Shriek, TendrilsClicking, JukeboxPlay, JukeboxStopPlay }
impl Ge {
    pub fn frequency(self) -> i32 {
        use Ge::*;
        match self {
            Step | Swim | Flap => 1, ProjectileLand | HitGround | Splash => 2, ItemInteractFinish | ProjectileShoot | InstrumentPlay => 3, EntityAction | Unequip => 4,
            EntityDismount | Equip => 5, EntityInteract | Shear | EntityMount => 6, EntityDamage => 7, Drink | Eat => 8, ContainerClose | BlockClose | BlockDeactivate | BlockDetach => 9,
            ContainerOpen | BlockOpen | BlockActivate | PrimeFuse | NoteBlockPlay | BlockAttach => 10, BlockChange => 11, BlockDestroy | FluidPickup => 12, BlockPlace | FluidPlace => 13,
            EntityPlace | LightningStrike | Teleport => 14, EntityDie | Explode => 15, Resonate(i) => i as i32, Shriek | TendrilsClicking | JukeboxPlay | JukeboxStopPlay => 0,
        }
    }
    /// GameEventTags.IGNORE_VIBRATIONS_SNEAKING.
    pub fn ignored_sneaking(self) -> bool { matches!(self, Ge::Step | Ge::HitGround | Ge::ProjectileShoot | Ge::Swim | Ge::ItemInteractFinish) }
    /// GameEventTags.VIBRATIONS: every event with a frequency.
    pub fn vibration(self) -> bool { self.frequency() > 0 }
    /// GameEvent.notificationRadius.
    pub fn notification_radius(self) -> i32 { match self { Ge::Shriek => 32, Ge::JukeboxPlay | Ge::JukeboxStopPlay => 10, _ => 16 } }
}
/// The kinds of vibration listeners (VibrationSystem.User).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lk { Sensor, Calibrated, Shrieker, Warden, Allay }
impl Lk {
    /// User.getListenerRadius.
    pub fn radius(self) -> i32 { match self { Lk::Sensor | Lk::Shrieker => 8, _ => 16 } }
    /// User.getListenableEvents: VIBRATIONS, SHRIEKER_CAN_LISTEN, WARDEN_CAN_LISTEN (VIBRATIONS but FLAP, SHRIEK, TENDRILS_CLICKING), ALLAY_CAN_LISTEN.
    pub fn listens(self, ev: Ge) -> bool {
        match self {
            Lk::Sensor | Lk::Calibrated => ev.vibration(),
            Lk::Shrieker => ev == Ge::TendrilsClicking,
            Lk::Warden => ev.vibration() && ev != Ge::Flap || matches!(ev, Ge::Shriek | Ge::TendrilsClicking),
            Lk::Allay => ev == Ge::NoteBlockPlay,
        }
    }
}
/// The block listeners by block name.
pub fn block_kind(n: &str) -> Option<Lk> { match n { "sculk_sensor" => Some(Lk::Sensor), "calibrated_sculk_sensor" => Some(Lk::Calibrated), "sculk_shrieker" => Some(Lk::Shrieker), _ => None } }
/// The entity listeners by kind.
pub fn ent_kind(k: Kind) -> Option<Lk> { match k { Kind::Warden => Some(Lk::Warden), Kind::Allay => Some(Lk::Allay), _ => None } }
/// A listener: a block's cell or an entity's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key { Cell([i32; 3]), Ent(i32) }
/// VibrationInfo: the event, the distance, the position, the source entity and the projectile's owner.
#[derive(Clone, Copy, Debug)]
pub struct Info { pub ev: Ge, pub distance: f32, pub pos: [f64; 3], pub source: Option<i32>, pub owner: Option<i32> }
/// A listener's VibrationSystem.Data: the selector's candidate (with its tick), the vibration in travel, the travel time.
#[derive(Clone, Debug, Default)]
pub struct Data { pub candidate: Option<(Info, i64)>, pub current: Option<Info>, pub travel: i32 }
impl Data {
    /// VibrationSelector.addCandidate: the nearer one of the same tick, on a tie the higher frequency.
    pub fn add_candidate(&mut self, info: Info, now: i64) {
        let replace = match &self.candidate {
            None => true,
            Some((o, t)) => *t == now && (info.distance < o.distance || !(info.distance > o.distance) && info.ev.frequency() > o.ev.frequency()), 
        };
        if replace { self.candidate = Some((info, now)); }
    }
    /// VibrationSelector.chosenCandidate + Ticker.trySelectAndScheduleVibration, then decrementTravelTime: the vibration that arrives now.
    pub fn tick(&mut self, now: i64) -> Option<Info> {
        if self.current.is_none() {
            if let Some((info, t)) = self.candidate { if t < now { self.current = Some(info); self.travel = info.distance.floor() as i32; self.candidate = None; } }
        }
        let info = self.current?;
        self.travel = (self.travel - 1).max(0);
        if self.travel <= 0 { self.current = None; Some(info) } else { None }
    }
}
/// The listeners' data: by cell (sensors, shriekers) and by entity (wardens, allays); the shriekers' warning levels; the players'
/// WardenSpawnTrackers (shrieker.rs).
#[derive(Clone, Debug, Default)]
pub struct Store { pub sensors: HashMap<[i32; 3], Data>,
    /// The block listeners of the loaded tile per section (the tile never changes; `Sim.sculk` holds the ones set since).
    pub tile_secs: HashMap<[i32; 3], Vec<[i32; 3]>>,
    pub ents: HashMap<i32, Data>,
    /// SculkShriekerBlockEntity.warningLevel by cell.
    pub warning: HashMap<[i32; 3], i32>,
    /// ServerPlayer.wardenSpawnTracker by entity id.
    pub trackers: HashMap<i32, super::shrieker::Tracker> }

/// BlockTags.OCCLUDES_VIBRATION_SIGNALS (#wool).
fn occludes(n: &str) -> bool { n.ends_with("_wool") }
/// BlockTags.DAMPENS_VIBRATIONS (#wool, #wool_carpets).
fn dampens(n: &str) -> bool { n.ends_with("_wool") || n.ends_with("_carpet") && n != "moss_carpet" }
pub fn center(c: [i32; 3]) -> [f64; 3] { [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5] }
pub fn cell(v: [f64; 3]) -> [i32; 3] { [v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32] }
pub fn dist_sqr(a: [i32; 3], b: [i32; 3]) -> f64 { let d = [(a[0] - b[0]) as f64, (a[1] - b[1]) as f64, (a[2] - b[2]) as f64]; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] }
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
    /// Level.gameEvent(event, pos, Context(source, affected state)).
    pub fn game_event(&mut self, ev: Ge, pos: [f64; 3], source: Option<&Liv>, affected: Option<u16>) { self.game_event_ctx(ev, pos, source, None, affected); }
    /// Level.gameEvent(entity, event, pos) for an entity by id (a player or a mob; None when it is gone).
    pub fn game_event_by(&mut self, ev: Ge, pos: [f64; 3], source: Option<i32>) { let l = source.and_then(|i| self.liv(i)); self.game_event_ctx(ev, pos, l.as_ref(), None, None); }
    /// GameEventDispatcher.post with the projectile's owner (`owner`) known.
    pub fn game_event_ctx(&mut self, ev: Ge, pos: [f64; 3], source: Option<&Liv>, owner: Option<i32>, affected: Option<u16>) {
        let ec = cell(pos);
        let nr = ev.notification_radius();
        let now = self.game_time();
        let mut list: Vec<(Lk, Key, [f64; 3])> = vec![];
        for c in self.sensors_near(ec, nr.max(16)) { if let Some(k) = block_kind(self.s.name(c[0], c[1], c[2])) { list.push((k, Key::Cell(c), center(c))); } }
        for m in self.ents.live() { if let Some(k) = ent_kind(m.kind) { list.push((k, Key::Ent(m.id), [m.pos[0], m.eye_y(), m.pos[2]])); } }
        let sec = |v: i32| v.div_euclid(16);
        for (k, key, lp) in list {
            let lc = cell(lp);
            if (0..3).any(|i| sec(lc[i]) < sec(ec[i] - nr) || sec(lc[i]) > sec(ec[i] + nr)) { continue; }
            let r = k.radius();
            if dist_sqr(lc, ec) > (r * r) as f64 { continue; }
            self.handle_vibration(k, key, lp, ev, pos, source, owner, affected, now);
        }
    }
    /// VibrationSystem.Listener.handleGameEvent of one listener.
    #[allow(clippy::too_many_arguments)]
    fn handle_vibration(&mut self, k: Lk, key: Key, lp: [f64; 3], ev: Ge, pos: [f64; 3], source: Option<&Liv>, owner: Option<i32>, affected: Option<u16>, now: i64) -> bool {
        if self.vib_data(key).map_or(false, |d| d.current.is_some()) { return false; }
        // isValidVibration
        if !k.listens(ev) { return false; }
        if let Some(l) = source { if l.spectator || l.sneak && ev.ignored_sneaking() || l.kind == Some(Kind::Warden) { return false; } }
        if affected.map_or(false, |st| dampens(&self.d.block(st).name)) { return false; }
        if !self.can_receive(k, key, cell(pos), ev, source, owner) { return false; }
        if self.vibration_occluded(pos, lp) { return false; }
        let info = Info { ev, distance: super::super::dist2(pos, lp).sqrt() as f32, pos, source: source.map(|l| l.id), owner };
        let d = match key { Key::Cell(c) => self.ents.boss.vib.sensors.entry(c).or_default(), Key::Ent(id) => self.ents.boss.vib.ents.entry(id).or_default() };
        d.add_candidate(info, now);
        true
    }
    fn vib_data(&self, key: Key) -> Option<&Data> { match key { Key::Cell(c) => self.ents.boss.vib.sensors.get(&c), Key::Ent(id) => self.ents.boss.vib.ents.get(&id) } }
    /// VibrationSystem.User.canReceiveVibration of each listener.
    fn can_receive(&self, k: Lk, key: Key, ec: [i32; 3], ev: Ge, source: Option<&Liv>, owner: Option<i32>) -> bool {
        match (k, key) {
            (Lk::Sensor | Lk::Calibrated, Key::Cell(c)) => {
                let st = self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air);
                // CalibratedSculkSensorBlockEntity.VibrationUser: the signal from behind (FACING's opposite) filters the frequency
                if k == Lk::Calibrated { let i = crate::redstone::calibrated_back_signal(&self.s, c); if i != 0 && ev.frequency() != i { return false; } }
                !(c == ec && matches!(ev, Ge::BlockDestroy | Ge::BlockPlace)) && crate::redstone::pr(&self.d, st, "sculk_sensor_phase") == "inactive"
            }
            (Lk::Shrieker, Key::Cell(c)) => !self.shrieking(c) && self.shrieker_player(source.map(|l| l.id), owner).is_some(),
            (Lk::Warden, Key::Ent(id)) => self.ents.get(id).map_or(false, |m| super::warden::can_receive(self, m, source)),
            (Lk::Allay, Key::Ent(id)) => self.ents.get(id).map_or(false, |m| super::allay::can_receive(m, ec)),
            _ => false,
        }
    }
    /// The block listener cells that may lie within `r` of `ec` (the tile's, by section and cached, and `Sim.sculk`), in cell order.
    fn sensors_near(&mut self, ec: [i32; 3], r: i32) -> Vec<[i32; 3]> {
        let mut out: Vec<[i32; 3]> = vec![];
        let sec = |v: i32| v.div_euclid(16);
        for sy in sec(ec[1] - r)..=sec(ec[1] + r) { for sz in sec(ec[2] - r)..=sec(ec[2] + r) { for sx in sec(ec[0] - r)..=sec(ec[0] + r) {
            let k = [sx, sy, sz];
            if !self.ents.boss.vib.tile_secs.contains_key(&k) {
                let mut v = vec![];
                for y in 0..16 { for z in 0..16 { for x in 0..16 {
                    let c = [sx * 16 + x, sy * 16 + y, sz * 16 + z];
                    if let Some(b) = self.s.tile.get(c[0], c[1], c[2]) { if block_kind(&self.d.block(b).name).is_some() { v.push(c); } }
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
    /// VibrationSystem.Ticker.tick of every block listener that has data (the block entities' ticks, in cell order).
    pub fn tick_vibrations(&mut self) {
        if self.ents.boss.vib.sensors.is_empty() { return; }
        let now = self.game_time();
        let mut cells: Vec<[i32; 3]> = self.ents.boss.vib.sensors.keys().copied().collect();
        cells.sort();
        for c in cells {
            let Some(k) = block_kind(self.s.name(c[0], c[1], c[2])) else { self.ents.boss.vib.sensors.remove(&c); continue };
            let Some(mut d) = self.ents.boss.vib.sensors.remove(&c) else { continue };
            let got = d.tick(now);
            if d.current.is_some() || d.candidate.is_some() { self.ents.boss.vib.sensors.insert(c, d); }
            if let Some(info) = got { self.receive_block_vibration(k, c, info); }
        }
    }
    /// Ticker.receiveVibration -> the block users' onReceiveVibration.
    fn receive_block_vibration(&mut self, k: Lk, c: [i32; 3], info: Info) {
        let bp = cell(info.pos);
        let f = dist_sqr(bp, c).sqrt() as f32;
        match k {
            Lk::Sensor | Lk::Calibrated => {
                // SculkSensorBlockEntity.VibrationUser.onReceiveVibration -> SculkSensorBlock.activate
                let freq = info.ev.frequency();
                if !crate::redstone::sculk_activate(&mut self.s, c, strength_for_distance(f, k.radius()), freq) { return; }
                let src = info.source.and_then(|i| self.liv(i));
                // tryResonateVibration: every amethyst block beside it (Direction.values order) posts RESONATE_<frequency>
                for dv in [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]] {
                    let q = [c[0] + dv[0], c[1] + dv[1], c[2] + dv[2]];
                    let st = self.s.blk(q[0], q[1], q[2]).unwrap_or(self.d.air);
                    if self.d.block(st).name == "amethyst_block" && (1..=15).contains(&freq) { self.game_event_ctx(Ge::Resonate(freq as u8), center(q), src.as_ref(), None, Some(st)); }
                }
                self.game_event_ctx(Ge::TendrilsClicking, center(c), src.as_ref(), None, None);
            }
            Lk::Shrieker => { let p = self.shrieker_player(info.owner.or(info.source), None); self.try_shriek(c, p); }
            _ => {}
        }
    }
    /// VibrationSystem.Ticker.tick of an entity listener (Warden.tick before its own tick, Allay.tick after it).
    pub fn tick_entity_vibration(&mut self, m: &mut Mob) {
        let Some(mut d) = self.ents.boss.vib.ents.remove(&m.id) else { return };
        let got = d.tick(self.game_time());
        if d.current.is_some() || d.candidate.is_some() { self.ents.boss.vib.ents.insert(m.id, d); }
        let Some(info) = got else { return };
        let bp = cell(info.pos);
        match m.kind {
            Kind::Warden => self.warden_receive(m, bp, info),
            Kind::Allay => { if info.ev == Ge::NoteBlockPlay { if let Some(br) = m.brain.as_deref_mut() { super::allay::hear_noteblock(br, bp); } } }
            _ => {}
        }
    }
    /// SculkSensorBlock.stepOn: a mob (not a warden) on an INACTIVE sensor that can receive the STEP forces the vibration (no validity or
    /// occlusion checks) from its position.
    pub fn vibration_step_on(&mut self, m: &Mob, bp: [i32; 3]) {
        let n = self.s.name(bp[0], bp[1], bp[2]);
        let Some(k) = block_kind(n) else { return };
        if k == Lk::Shrieker || m.kind == Kind::Warden { return; }
        let st = self.s.blk(bp[0], bp[1], bp[2]).unwrap_or(self.d.air);
        if !self.can_receive(k, Key::Cell(bp), bp, Ge::Step, None, None) || crate::redstone::pr(&self.d, st, "sculk_sensor_phase") != "inactive" { return; }
        let now = self.game_time();
        let info = Info { ev: Ge::Step, distance: super::super::dist2(m.pos, center(bp)).sqrt() as f32, pos: m.pos, source: Some(m.id), owner: None };
        self.ents.boss.vib.sensors.entry(bp).or_default().add_candidate(info, now);
    }
}
