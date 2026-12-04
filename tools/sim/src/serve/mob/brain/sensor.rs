//! Sensor and the generic sensors (world/entity/ai/sensing): NearestLivingEntitySensor (+ NearestVisibleLivingEntities and the target
//! conditions of Sensor), PlayerSensor, HurtBySensor, NearestItemSensor, NearestBedSensor, DummySensor, AdultSensor, IsInWaterSensor.
//!
//! The initial offset of every sensor (Sensor's constructor: timeToTick = RANDOM.nextInt(scanRate)) comes from one static thread-safe
//! RandomSource shared by all sensors of the JVM (seeded from the clock); here it is one level-wide JRandom, `Ents::sensor_rng`.
use super::{Brain, Mem, MemVal, Mob, Server};
use crate::serve::mob::goals::Cond;
use crate::serve::mob::{bb_of, clip, meets, Liv};
use std::fmt::Debug;

/// What a sensor does (Sensor's abstract methods; SensorType is the name).
pub trait SensorImpl: Debug + SensorClone {
    /// The SensorType's registry name.
    fn name(&self) -> &'static str;
    /// Sensor.requires.
    fn requires(&self) -> Vec<Mem>;
    /// Sensor.doTick.
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain);
    /// The scan rate given to Sensor's constructor (default 20).
    fn scan_rate(&self) -> i32 { 20 }
}
pub trait SensorClone { fn clone_box(&self) -> Box<dyn SensorImpl>; }
impl<T: SensorImpl + Clone + 'static> SensorClone for T { fn clone_box(&self) -> Box<dyn SensorImpl> { Box::new(self.clone()) } }
impl Clone for Box<dyn SensorImpl> { fn clone(&self) -> Self { self.clone_box() } }

/// Sensor: the scan rate and the countdown.
#[derive(Clone, Debug)]
pub struct Sensor { pub scan: i32, pub time_to_tick: i64, pub imp: Box<dyn SensorImpl> }
impl Sensor {
    /// Sensor(scanRate): timeToTick = RANDOM.nextInt(scanRate) from the sensors' shared random.
    pub fn new(srv: &mut Server, imp: Box<dyn SensorImpl>) -> Sensor { let scan = imp.scan_rate(); let t = srv.ents.sensor_rng.next_int_b(scan) as i64; Sensor { scan, time_to_tick: t, imp } }
    pub fn placeholder() -> Sensor { Sensor { scan: 20, time_to_tick: 0, imp: Box::new(Dummy) } }
    /// Sensor.tick: --timeToTick <= 0 runs doTick and starts the next countdown at the scan rate.
    pub fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        self.time_to_tick -= 1;
        if self.time_to_tick <= 0 { self.time_to_tick = self.scan as i64; self.imp.do_tick(srv, m, br); }
    }
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
/// Sensor's conditions: forNonCombat / forCombat, range 16, with or without invisibility testing and line of sight.
pub fn conds(combat: bool, invisible: bool, los: bool) -> Cond { Cond { combat, range: 16.0, los, test_invisible: invisible, not_riding_only: false } }
/// Sensor.isEntityTargetable: TARGET_CONDITIONS, without invisibility testing for the current attack target.
pub fn is_entity_targetable(srv: &Server, m: &mut Mob, br: &Brain, t: &Liv) -> bool { let at = br.is_entity(Mem::AttackTarget, t.id); srv.cond_test(m, &conds(false, !at, true), t) }
/// Sensor.isEntityAttackable: ATTACK_TARGET_CONDITIONS, without invisibility testing for the current attack target.
pub fn is_entity_attackable(srv: &Server, m: &mut Mob, br: &Brain, t: &Liv) -> bool { let at = br.is_entity(Mem::AttackTarget, t.id); srv.cond_test(m, &conds(true, !at, true), t) }
/// Sensor.isEntityAttackableIgnoringLineOfSight.
pub fn is_entity_attackable_ignoring_los(srv: &Server, m: &mut Mob, br: &Brain, t: &Liv) -> bool { let at = br.is_entity(Mem::AttackTarget, t.id); srv.cond_test(m, &conds(true, !at, false), t) }

/// NearestVisibleLivingEntities: the entities of the last scan nearest first, and the lazily filled line-of-sight test
/// (Object2BooleanOpenHashMap.computeIfAbsent of Sensor.isEntityTargetable: computed at the first question, kept for the scan).
#[derive(Clone, Debug, Default)]
pub struct NearestVisible { pub ids: Vec<i32>, pub los: Vec<Option<bool>> }
impl NearestVisible {
    pub fn new(ids: Vec<i32>) -> NearestVisible { let n = ids.len(); NearestVisible { ids, los: vec![None; n] } }
}
/// The line-of-sight test of entry `i` of the brain's NEAREST_VISIBLE_LIVING_ENTITIES.
fn visible_test(srv: &Server, m: &mut Mob, br: &mut Brain, i: usize, l: &Liv) -> bool {
    if let Some(MemVal::Visible(v)) = br.get(Mem::NearestVisibleLivingEntities) { if let Some(Some(b)) = v.los.get(i) { return *b; } }
    let r = is_entity_targetable(srv, m, br, l);
    if let Some(MemVal::Visible(v)) = br.get_mut(Mem::NearestVisibleLivingEntities) { if let Some(x) = v.los.get_mut(i) { *x = Some(r); } }
    r
}
fn visible_ids(br: &Brain) -> Vec<i32> { match br.get(Mem::NearestVisibleLivingEntities) { Some(MemVal::Visible(v)) => v.ids.clone(), _ => vec![] } }
/// NearestVisibleLivingEntities.findClosest(predicate): the first entity, nearest first, that passes the predicate and then the sight test
/// (an entity that is gone from the world is skipped).
pub fn visible_find_closest(srv: &Server, m: &mut Mob, br: &mut Brain, pred: &mut dyn FnMut(&Server, &Mob, &Liv) -> bool) -> Option<i32> {
    for (i, id) in visible_ids(br).into_iter().enumerate() {
        let Some(l) = srv.liv(id) else { continue };
        if pred(srv, m, &l) && visible_test(srv, m, br, i, &l) { return Some(id); }
    }
    None
}
/// NearestVisibleLivingEntities.findAll / find.
pub fn visible_find_all(srv: &Server, m: &mut Mob, br: &mut Brain, pred: &mut dyn FnMut(&Server, &Mob, &Liv) -> bool) -> Vec<i32> {
    let mut out = vec![];
    for (i, id) in visible_ids(br).into_iter().enumerate() { let Some(l) = srv.liv(id) else { continue }; if pred(srv, m, &l) && visible_test(srv, m, br, i, &l) { out.push(id); } }
    out
}
/// NearestVisibleLivingEntities.contains(entity) (no memory: the EMPTY instance, false).
pub fn visible_contains(srv: &Server, m: &mut Mob, br: &mut Brain, id: i32) -> bool {
    let Some(i) = visible_ids(br).iter().position(|&x| x == id) else { return false };
    let Some(l) = srv.liv(id) else { return false };
    visible_test(srv, m, br, i, &l)
}

/// DummySensor.
#[derive(Clone, Debug)]
pub struct Dummy;
impl SensorImpl for Dummy {
    fn name(&self) -> &'static str { "dummy" }
    fn requires(&self) -> Vec<Mem> { vec![] }
    fn do_tick(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain) {}
}

/// NearestLivingEntitySensor (radius 16 x 16; subclasses change the radii).
#[derive(Clone, Debug)]
pub struct NearestLiving { pub xz: i32, pub y: i32 }
impl Default for NearestLiving { fn default() -> Self { NearestLiving { xz: 16, y: 16 } } }
/// The living entities in the box around the mob, alive, nearest first (getEntitiesOfClass in section order, then the stable sort by distanceToSqr).
pub fn nearest_living(srv: &mut Server, m: &Mob, xz: f64, y: f64) -> Vec<Liv> {
    let b = m.bb();
    let q = [b[0] - xz, b[1] - y, b[2] - xz, b[3] + xz, b[4] + y, b[5] + xz];
    let mut v: Vec<Liv> = srv.entities_in(q, Some(m.id)).into_iter().filter(|l| l.alive).collect();
    v.sort_by(|a, c| dist2(a.pos, m.pos).total_cmp(&dist2(c.pos, m.pos)));
    v
}
impl SensorImpl for NearestLiving {
    fn name(&self) -> &'static str { "nearest_living_entities" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let ids: Vec<i32> = nearest_living(srv, m, self.xz as f64, self.y as f64).iter().map(|l| l.id).collect();
        br.put(Mem::NearestLivingEntities, MemVal::Entities(ids.clone()));
        br.put(Mem::NearestVisibleLivingEntities, MemVal::Visible(NearestVisible::new(ids)));
    }
}

/// PlayerSensor.
#[derive(Clone, Debug)]
pub struct Players;
impl SensorImpl for Players {
    fn name(&self) -> &'static str { "nearest_players" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestPlayers, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        // the level's players in list order, not spectators, closer than 16, sorted by distance (stable)
        let mut list: Vec<Liv> = (0..srv.players.len()).map(|pi| srv.player_liv(pi)).filter(|l| !l.spectator && dist2(l.pos, m.pos) < 256.0).collect();
        list.sort_by(|a, c| dist2(a.pos, m.pos).total_cmp(&dist2(c.pos, m.pos)));
        br.put(Mem::NearestPlayers, MemVal::Entities(list.iter().map(|l| l.id).collect()));
        let list2: Vec<Liv> = list.into_iter().filter(|l| is_entity_targetable(srv, m, br, l)).collect();
        br.set(Mem::NearestVisiblePlayer, list2.first().map(|l| MemVal::Entity(l.id)));
        let att = list2.iter().find(|l| is_entity_attackable(srv, m, br, l)).map(|l| MemVal::Entity(l.id));
        br.set(Mem::NearestVisibleAttackablePlayer, att);
    }
}

/// HurtBySensor: the last damage source (LivingEntity.getLastDamageSource: forgotten 40 ticks after it) and its living causing entity;
/// HURT_BY_ENTITY goes when that entity is dead or gone.
#[derive(Clone, Debug)]
pub struct HurtBy;
impl SensorImpl for HurtBy {
    fn name(&self) -> &'static str { "hurt_by" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::HurtBy, Mem::HurtByEntity] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        if srv.game_time() - m.last_damage_stamp > 40 { m.last_damage = None; }
        if let Some(ty) = m.last_damage {
            br.put(Mem::HurtBy, MemVal::Damage { ty, by: m.last_damage_by });
            if let Some(e) = m.last_damage_by { if srv.liv(e).is_some() { br.put(Mem::HurtByEntity, MemVal::Entity(e)); } }
        } else { br.erase(Mem::HurtBy); }
        if let Some(e) = br.get_entity(Mem::HurtByEntity) { if !srv.liv(e).map_or(false, |l| l.alive) { br.erase(Mem::HurtByEntity); } }
    }
}

/// NearestItemSensor: the item entities in the box 32 x 16 x 32, nearest first, the first the mob wants (Mob.wantsToPickUp, the brain's
/// `wants_item`), closer than 32 and in sight (LivingEntity.hasLineOfSight: eye to the item's eye 0.2125, under 128, COLLIDER).
#[derive(Clone, Debug)]
pub struct NearestItems;
impl SensorImpl for NearestItems {
    fn name(&self) -> &'static str { "nearest_items" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestVisibleWantedItem] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let b = m.bb();
        let q = [b[0] - 32.0, b[1] - 16.0, b[2] - 32.0, b[3] + 32.0, b[4] + 16.0, b[5] + 32.0];
        let mut v: Vec<(u32, String, [f64; 3])> = srv.s.fl.items.iter().filter(|e| e.n > 0 && meets(&bb_of(e.pos, 0.25, 0.25), &q)).map(|e| (e.id, e.item.clone(), e.pos)).collect();
        v.sort_by(|a, c| dist2(a.2, m.pos).total_cmp(&dist2(c.2, m.pos)));
        let wants = br.wants_item;
        let eye = [m.pos[0], m.eye_y(), m.pos[2]];
        let found = v.into_iter().find(|(_, it, p)| {
            wants.map_or(true, |f| f(srv, m, it)) && dist2(*p, m.pos) < 32.0 * 32.0 && {
                let e = [p[0], p[1] + 0.2125f32 as f64, p[2]];
                dist2(e, eye).sqrt() <= 128.0 && clip(&srv.s, eye, e).is_none()
            }
        });
        br.set(Mem::NearestVisibleWantedItem, found.map(|f| MemVal::Item(f.0)));
    }
}

/// NearestBedSensor (rate 20): babies only. Each scan stamps lastUpdate (game time + Level.random.nextInt(20)), walks the HOME POIs within
/// 48 (PoiManager.findAllWithType, ANY occupancy) through the batch filter (a position in the cache is skipped, at most 4 new ones a scan,
/// each cached until lastUpdate + 40), paths to them together (AcquirePoi.findPathToPois) and remembers the bed the path reaches; when
/// none is reached and the batch was not full, the cache entries older than lastUpdate go.
#[derive(Clone, Debug, Default)]
pub struct NearestBed { pub cache: Vec<([i32; 3], i64)>, pub tried: i32, pub last_update: i64 }
impl SensorImpl for NearestBed {
    fn name(&self) -> &'static str { "nearest_bed" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestBed] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        if !m.baby { return; }
        self.tried = 0;
        self.last_update = srv.game_time() + srv.s.rt.random.next_int_b(20) as i64;
        let lu = self.last_update;
        let (cache, tried) = (&mut self.cache, &mut self.tried);
        let home = |t: crate::poi::PoiType| t == crate::poi::PoiType::Home;
        let set: Vec<(crate::poi::PoiType, [i32; 3])> = srv.s.rt.poi.find_all_with_type(&home, |p| {
            if cache.iter().any(|e| e.0 == p) { return false; }
            *tried += 1;
            if *tried >= 5 { return false; }
            cache.push((p, lu + 40));
            true
        }, m.cell(), 48, crate::poi::Occupancy::Any).collect();
        let r = set.iter().map(|e| e.0.valid_range()).fold(1, i32::max);
        let ps: Vec<[i32; 3]> = set.iter().map(|e| e.1).collect();
        let path = srv.create_path_set(m, &ps, r);
        match path {
            Some(p) if p.reached => { if srv.s.rt.poi.get_type(p.target).is_some() { br.put(Mem::NearestBed, MemVal::Pos(p.target)); } }
            _ => if self.tried < 5 { self.cache.retain(|e| e.1 >= lu); },
        }
    }
}

/// AdultSensor: the nearest visible adult of the mob's own type.
#[derive(Clone, Debug)]
pub struct Adult;
impl SensorImpl for Adult {
    fn name(&self) -> &'static str { "nearest_adult" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestVisibleAdult, Mem::NearestVisibleLivingEntities] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        if !br.has(Mem::NearestVisibleLivingEntities) { return; }
        let kind = m.kind;
        let r = visible_find_closest(srv, m, br, &mut |_, _, l| l.kind == Some(kind) && !l.baby);
        br.set(Mem::NearestVisibleAdult, r.map(MemVal::Entity));
    }
}

/// IsInWaterSensor.
#[derive(Clone, Debug)]
pub struct InWater;
impl SensorImpl for InWater {
    fn name(&self) -> &'static str { "is_in_water" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::IsInWater] }
    fn do_tick(&mut self, _srv: &mut Server, m: &mut Mob, br: &mut Brain) { if m.in_water { br.put(Mem::IsInWater, MemVal::Unit); } else { br.erase(Mem::IsInWater); } }
}
