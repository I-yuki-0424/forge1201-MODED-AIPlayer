//! The villager's own sensors (world/entity/ai/sensing): VillagerHostilesSensor, SecondaryPoiSensor, GolemSensor, VillagerBabiesSensor.
//! NearestBedSensor with its POI query is the generic one of brain/sensor.rs.
use crate::serve::mob::brain::sensor::{visible_find_all, visible_find_closest, SensorImpl};
use crate::serve::mob::brain::{Brain, GPos, Mem, MemVal};
use crate::serve::mob::{Kind, Liv, Mob, Server};

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }

/// VillagerHostilesSensor.ACCEPTABLE_DISTANCE_FROM_HOSTILES by type name (only the zombie is modelled among them).
pub fn hostile_distance(name: &str) -> Option<f32> {
    Some(match name {
        "drowned" | "husk" | "vex" | "zombie" | "zombie_villager" => 8.0,
        "evoker" | "illusioner" | "ravager" => 12.0,
        "pillager" => 15.0,
        "vindicator" | "zoglin" => 10.0,
        _ => return None,
    })
}
/// VillagerHostilesSensor.isMatchingEntity: a hostile type within its acceptable distance (distanceToSqr <= f * f, f a float).
pub fn is_close_hostile(m: &Mob, l: &Liv) -> bool {
    let Some(k) = l.kind else { return false };
    match hostile_distance(k.name()) { Some(f) => dist2(l.pos, m.pos) <= (f * f) as f64, None => false }
}

/// VillagerHostilesSensor (NearestVisibleLivingEntitySensor, rate 20): the nearest visible matching entity becomes NEAREST_HOSTILE.
#[derive(Clone, Debug)]
pub struct VillagerHostiles;
impl SensorImpl for VillagerHostiles {
    fn name(&self) -> &'static str { "villager_hostiles" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestHostile] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let r = if br.has(Mem::NearestVisibleLivingEntities) { visible_find_closest(srv, m, br, &mut |_, m, l| is_close_hostile(m, l)) } else { None };
        br.set(Mem::NearestHostile, r.map(MemVal::Entity));
    }
}

/// SecondaryPoiSensor (rate 40): the cells within 4 / 2 / 4 of the villager whose block is its profession's secondary POI (x, then y,
/// then z ascending), as SECONDARY_JOB_SITE, or erased.
#[derive(Clone, Debug)]
pub struct SecondaryPoi;
impl SensorImpl for SecondaryPoi {
    fn name(&self) -> &'static str { "secondary_pois" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::SecondaryJobSite] }
    fn scan_rate(&self) -> i32 { 40 }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let Some(prof) = m.vil.as_ref().map(|v| v.prof) else { return };
        let c = m.cell();
        let mut list = vec![];
        for j in -4..=4 { for k in -2..=2 { for l in -4..=4 {
            let p = [c[0] + j, c[1] + k, c[2] + l];
            if prof.secondary_poi(srv.s.name(p[0], p[1], p[2])) { list.push(GPos { dim: 0, pos: p }); }
        } } }
        if list.is_empty() { br.erase(Mem::SecondaryJobSite); } else { br.put(Mem::SecondaryJobSite, MemVal::Globals(list)); }
    }
}

/// GolemSensor.golemDetected: GOLEM_DETECTED_RECENTLY for 599 ticks.
pub fn golem_detected(br: &mut Brain) { br.put_expiry(Mem::GolemDetectedRecently, MemVal::Bool(true), 599); }
/// GolemSensor (rate 200): an iron golem among NEAREST_LIVING_ENTITIES -> golemDetected.
#[derive(Clone, Debug)]
pub struct Golem;
impl SensorImpl for Golem {
    fn name(&self) -> &'static str { "golem_detected" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestLivingEntities] }
    fn scan_rate(&self) -> i32 { 200 }
    fn do_tick(&mut self, srv: &mut Server, _m: &mut Mob, br: &mut Brain) {
        let Some(MemVal::Entities(v)) = br.get(Mem::NearestLivingEntities) else { return };
        if v.iter().any(|&id| srv.ents.get(id).map_or(false, |o| o.kind == Kind::IronGolem)) { golem_detected(br); }
    }
}

/// VillagerBabiesSensor (rate 20): the visible villager babies (an empty list erases the memory).
#[derive(Clone, Debug)]
pub struct VillagerBabies;
impl SensorImpl for VillagerBabies {
    fn name(&self) -> &'static str { "villager_babies" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::VisibleVillagerBabies] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let v = visible_find_all(srv, m, br, &mut |_, _, l| l.kind == Some(Kind::Villager) && l.baby);
        br.put(Mem::VisibleVillagerBabies, MemVal::Entities(v));
    }
}
