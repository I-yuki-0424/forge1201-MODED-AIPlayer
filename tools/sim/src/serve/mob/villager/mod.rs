//! The villager (unit 8d, docs/proposed/FABRIC-ENGINE-v1.md section 9 "8d. Villager"): `Kind::Villager` (`minecraft:villager`, CREATURE)
//! as a brain mob. Each function names the vanilla 1.21.1 class:method it follows:
//!   Villager / AbstractVillager / AgeableMob (this file): the VillagerData (type by biome, profession, level), the food inventory
//!                   (SimpleContainer(8): addItem, canAddItem, countItem, removeItemType), wantsToPickUp and InventoryCarrier.pickUpItem,
//!                   eatAndDigestFood, canBreed, hasExcessFood, wantsMoreFood, hasFarmSeeds, customServerAiStep, tick (the unhappy
//!                   counter, maybeDecayGossip), mobInteract without offers (setUnhappy), setLastHurtByMob and die (the reputation
//!                   events, tellWitnessesThatIWasMurdered, releaseAllPois), onReputationEventFrom, gossip, spawnGolemIfNeeded /
//!                   wantsToSpawnGolem / golemSpawnConditionsMet, startSleeping / stopSleeping (LivingEntity's with the bed's OCCUPIED,
//!                   BedBlock.findStandUpPosition), finalizeSpawn, getBreedOffspring, registerBrainGoals / refreshBrain, AgeableMob's age.
//!   gossip.rs:      GossipType, GossipContainer.
//!   behaviors.rs:   VillagerGoalPackages and the behaviours its packages use.
//!   sensors.rs:     VillagerHostilesSensor, SecondaryPoiSensor, GolemSensor, VillagerBabiesSensor, NearestBedSensor with POI queries.
//!   trades.rs:      trading (unit 8f): VillagerTrades, MerchantOffer(s), the offers, xp and levels, restocking, mobInteract's startTrading.
//! Raids, witches (lightning) and zombie villagers (the zombie conversion) are not modelled.
pub mod behaviors;
pub mod gossip;
pub mod sensors;
pub mod trades;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod trading_tests;

use super::brain::{self, Brain, GPos, Mem, MemVal};
use crate::serve::items::{Item, Slot};
use super::track::Ev;
use super::{bb_of, collides, meets, section_of, Kind, Mob, Server, Src};
use crate::poi::PoiType;
use gossip::{GossipType, Gossips};

/// VillagerProfession in registry order.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Prof { None, Armorer, Butcher, Cartographer, Cleric, Farmer, Fisherman, Fletcher, Leatherworker, Librarian, Mason, Nitwit, Shepherd, Toolsmith, Weaponsmith }
impl Prof {
    pub const ALL: [Prof; 15] = [Prof::None, Prof::Armorer, Prof::Butcher, Prof::Cartographer, Prof::Cleric, Prof::Farmer, Prof::Fisherman, Prof::Fletcher, Prof::Leatherworker, Prof::Librarian,
        Prof::Mason, Prof::Nitwit, Prof::Shepherd, Prof::Toolsmith, Prof::Weaponsmith];
    pub fn name(self) -> &'static str {
        ["none", "armorer", "butcher", "cartographer", "cleric", "farmer", "fisherman", "fletcher", "leatherworker", "librarian", "mason", "nitwit", "shepherd", "toolsmith", "weaponsmith"][self as usize]
    }
    /// The PoiType of the job site (PoiType.NONE for none and nitwit).
    pub fn poi(self) -> Option<PoiType> {
        Some(match self {
            Prof::Armorer => PoiType::Armorer, Prof::Butcher => PoiType::Butcher, Prof::Cartographer => PoiType::Cartographer, Prof::Cleric => PoiType::Cleric, Prof::Farmer => PoiType::Farmer,
            Prof::Fisherman => PoiType::Fisherman, Prof::Fletcher => PoiType::Fletcher, Prof::Leatherworker => PoiType::Leatherworker, Prof::Librarian => PoiType::Librarian,
            Prof::Mason => PoiType::Mason, Prof::Shepherd => PoiType::Shepherd, Prof::Toolsmith => PoiType::Toolsmith, Prof::Weaponsmith => PoiType::Weaponsmith,
            Prof::None | Prof::Nitwit => return None,
        })
    }
    /// VillagerProfession.heldJobSite.
    pub fn held(self, t: PoiType) -> bool { self.poi() == Some(t) }
    /// VillagerProfession.acquirableJobSite (none: ALL_ACQUIRABLE_JOBS).
    pub fn acquirable(self, t: PoiType) -> bool { if self == Prof::None { t.is_acquirable_job_site() } else { self.held(t) } }
    /// VillagerProfession.requestedItems.
    pub fn requested(self) -> &'static [&'static str] { if self == Prof::Farmer { &["wheat", "wheat_seeds", "beetroot_seeds", "bone_meal"] } else { &[] } }
    /// VillagerProfession.secondaryPoi.
    pub fn secondary_poi(self, block: &str) -> bool { self == Prof::Farmer && block == "farmland" }
    /// AssignProfessionFromJobSite: the first profession in registry order whose held job site is the type.
    pub fn of_poi(t: PoiType) -> Option<Prof> { Prof::ALL.iter().copied().find(|p| p.held(t)) }
}
/// VillagerType in registry order.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum VType { Desert, Jungle, Plains, Savanna, Snow, Swamp, Taiga }
impl VType {
    pub fn name(self) -> &'static str { ["desert", "jungle", "plains", "savanna", "snow", "swamp", "taiga"][self as usize] }
    /// VillagerType.byBiome (BY_BIOME, else plains).
    pub fn by_biome(b: &str) -> VType {
        match b.trim_start_matches("minecraft:") {
            "badlands" | "desert" | "eroded_badlands" | "wooded_badlands" => VType::Desert,
            "bamboo_jungle" | "jungle" | "sparse_jungle" => VType::Jungle,
            "savanna_plateau" | "savanna" | "windswept_savanna" => VType::Savanna,
            "deep_frozen_ocean" | "frozen_ocean" | "frozen_river" | "ice_spikes" | "snowy_beach" | "snowy_taiga" | "snowy_plains" | "grove" | "snowy_slopes" | "frozen_peaks" | "jagged_peaks" => VType::Snow,
            "swamp" | "mangrove_swamp" => VType::Swamp,
            "old_growth_spruce_taiga" | "old_growth_pine_taiga" | "windswept_gravelly_hills" | "windswept_hills" | "taiga" | "windswept_forest" => VType::Taiga,
            _ => VType::Plains,
        }
    }
}
/// ReputationEventType.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rep { ZombieVillagerCured, GolemKilled, VillagerHurt, VillagerKilled, Trade }

/// Villager.FOOD_POINTS.
pub fn food_points(item: &str) -> i32 { match item { "bread" => 4, "potato" | "carrot" | "beetroot" => 1, _ => 0 } }
/// The FOOD_POINTS keys in ImmutableMap order.
pub const FOODS: [&str; 4] = ["bread", "potato", "carrot", "beetroot"];
/// Villager.WANTED_ITEMS.
pub const WANTED: [&str; 9] = ["bread", "potato", "carrot", "wheat", "wheat_seeds", "beetroot", "beetroot_seeds", "torchflower_seeds", "pitcher_pod"];
/// ItemTags.VILLAGER_PLANTABLE_SEEDS with the crop each plants.
pub fn plantable(item: &str) -> Option<&'static str> {
    match item { "wheat_seeds" => Some("wheat"), "potato" => Some("potatoes"), "carrot" => Some("carrots"), "beetroot_seeds" => Some("beetroots"), "torchflower_seeds" => Some("torchflower_crop"), "pitcher_pod" => Some("pitcher_crop"), _ => None }
}

/// The villager's own state (Villager + AbstractVillager fields).
#[derive(Clone, Debug)]
pub struct Vil {
    pub ty: VType, pub prof: Prof, pub level: i32, pub xp: i32,
    pub food: i32, pub inv: [Slot; 8],
    pub gossips: Gossips, pub last_gossip: i64, pub last_gossip_decay: i64,
    /// AbstractVillager.DATA_UNHAPPY_COUNTER.
    pub unhappy: i32,
    /// LivingEntity.DATA_SLEEPING_POS_ID (the pose is SLEEPING while it is set).
    pub sleeping: Option<[i32; 3]>,
    pub assign_when_spawned: bool,
    /// AbstractVillager.tradingPlayer (the player's entity id).
    pub trading: Option<i32>,
    /// AbstractVillager.offers (None until getOffers makes them).
    pub offers: Option<Vec<trades::Offer>>,
    /// Villager.updateMerchantTimer, increaseProfessionLevelOnUpdate, lastTradedPlayer.
    pub merchant_timer: i32, pub level_up: bool, pub last_traded: Option<i32>,
    /// Villager.lastRestockGameTime, numberOfRestocksToday, lastRestockCheckDayTime.
    pub last_restock: i64, pub restocks_today: i32, pub last_restock_check_day: i64,
    /// refreshBrain asked from inside the brain's tick: the memories copied then (Brain.copyWithoutBehaviors), applied after the tick.
    pub refresh: Option<Vec<Option<Option<brain::Exp>>>>,
    pub chasing: bool,
    /// Villager.rewardTradeXp's orbs not yet in the level (the merchant menu has no level: mob/xp.rs adds them).
    pub orbs: Vec<i32>,
}
impl Vil {
    pub fn new(ty: VType) -> Vil {
        Vil { ty, prof: Prof::None, level: 1, xp: 0, food: 0, inv: Default::default(), gossips: Gossips::default(), last_gossip: 0, last_gossip_decay: 0,
            unhappy: 0, sleeping: None, assign_when_spawned: false, trading: None, offers: None, merchant_timer: 0, level_up: false, last_traded: None,
            last_restock: 0, restocks_today: 0, last_restock_check_day: 0, refresh: None, chasing: false, orbs: vec![] }
    }
    /// Villager.setVillagerData's profession part: a new profession drops the offers.
    pub fn set_prof(&mut self, p: Prof) { if p != self.prof { self.offers = None; } self.prof = p; }
    // ---- SimpleContainer ----
    /// SimpleContainer.countItem.
    pub fn count(&self, item: &str) -> u32 { self.inv.iter().flatten().filter(|i| i.id == item).map(|i| i.n).sum() }
    /// SimpleContainer.canAddItem: an empty slot, or the same item below its max stack size.
    pub fn can_add(&self, it: &Item, max: u32) -> bool { self.inv.iter().any(|s| match s { None => true, Some(i) => i.id == it.id && i.c == it.c && i.n < max }) }
    /// SimpleContainer.addItem: first the slots holding the same item (moveItemToOccupiedSlotsWithSameType), then the first empty slot; the rest.
    pub fn add(&mut self, mut it: Item, max: u32) -> Option<Item> {
        if it.n == 0 { return None; }
        for s in self.inv.iter_mut().flatten() {
            if s.id == it.id && s.c == it.c { let j = it.n.min(max.min(99).saturating_sub(s.n)); if j > 0 { s.n += j; it.n -= j; } if it.n == 0 { return None; } }
        }
        for s in self.inv.iter_mut() { if s.is_none() { *s = Some(it); return None; } }
        Some(it)
    }
    /// SimpleContainer.removeItemType(item, n): from the last slot backwards.
    pub fn remove_type(&mut self, item: &str, n: u32) -> u32 {
        let mut got = 0;
        for j in (0..8).rev() {
            if let Some(s) = self.inv[j].as_mut() { if s.id == item { let k = (n - got).min(s.n); s.n -= k; got += k; if s.n == 0 { self.inv[j] = None; } if got == n { break; } } }
        }
        got
    }
    /// SimpleContainer.removeItem(slot, n).
    pub fn remove_at(&mut self, slot: usize, n: u32) -> Option<Item> {
        let s = self.inv.get_mut(slot)?.as_mut()?;
        let k = n.min(s.n);
        let out = s.with(k);
        s.n -= k;
        if s.n == 0 { self.inv[slot] = None; }
        if k == 0 { None } else { Some(out) }
    }
    pub fn is_empty(&self) -> bool { self.inv.iter().all(|s| s.is_none()) }
    /// Villager.countFoodPointsInInventory.
    pub fn food_in_inventory(&self) -> i32 { FOODS.iter().map(|f| self.count(f) as i32 * food_points(f)).sum() }
    /// Villager.hungry.
    pub fn hungry(&self) -> bool { self.food < 12 }
    /// Villager.eatUntilFull: slot by slot, one item at a time, until not hungry.
    pub fn eat_until_full(&mut self) {
        if !self.hungry() || self.food_in_inventory() == 0 { return; }
        for i in 0..8 {
            let Some((id, n)) = self.inv[i].as_ref().map(|s| (s.id.clone(), s.n)) else { continue };
            let p = food_points(&id);
            if p == 0 { continue; }
            for _ in 0..n { self.food += p; self.remove_at(i, 1); if !self.hungry() { return; } }
        }
    }
    /// Villager.eatAndDigestFood.
    pub fn eat_and_digest(&mut self) { self.eat_until_full(); self.food -= 12; }
    /// Villager.hasExcessFood.
    pub fn has_excess_food(&self) -> bool { self.food_in_inventory() >= 24 }
    /// Villager.wantsMoreFood.
    pub fn wants_more_food(&self) -> bool { self.food_in_inventory() < 12 }
    /// Villager.hasFarmSeeds.
    pub fn has_farm_seeds(&self) -> bool { self.inv.iter().flatten().any(|i| plantable(&i.id).is_some()) }
}

/// Villager.canBreed: food (eaten plus held) at least 12, not asleep, age 0.
pub fn can_breed(m: &Mob) -> bool { m.vil.as_ref().map_or(false, |v| v.food + v.food_in_inventory() >= 12 && v.sleeping.is_none()) && m.own.age == 0 }
/// Villager.wantsToPickUp: a wanted or requested item that fits.
pub fn wants_to_pick_up(srv: &Server, m: &Mob, item: &str) -> bool {
    let Some(v) = m.vil.as_ref() else { return false };
    (WANTED.contains(&item) || v.prof.requested().contains(&item)) && v.can_add(&Item::new(item, 1), srv.d.stack_size(item))
}
/// The UUID of an entity id (players and mobs alike: the server's id-derived UUIDs).
pub fn uuid_of(srv: &Server, id: i32) -> u128 { if let Some(u) = srv.players.iter().find(|p| p.eid == id).map(|p| crate::serve::players::offline_uuid(&p.name)) { return u; } srv.ents.get(id).map_or(((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128, |m| m.uuid) }
fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
/// Vec3i.closerToCenterThan: the cell's centre within `d` of the point.
pub fn closer_to_center(p: [i32; 3], v: [f64; 3], d: f64) -> bool { dist2([p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5], v) < d * d }
/// The GlobalPos value of a memory (the overworld only).
pub fn gpos(br: &Brain, m: Mem) -> Option<[i32; 3]> { if let Some(MemVal::Global(g)) = br.get(m) { Some(g.pos) } else { None } }
pub fn gval(p: [i32; 3]) -> MemVal { MemVal::Global(GPos { dim: 0, pos: p }) }

/// Villager.MEMORY_TYPES.
pub const MEMORY_TYPES: [Mem; 30] = [Mem::Home, Mem::JobSite, Mem::PotentialJobSite, Mem::MeetingPoint, Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::VisibleVillagerBabies,
    Mem::NearestPlayers, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer, Mem::NearestVisibleWantedItem, Mem::ItemPickupCooldownTicks, Mem::WalkTarget, Mem::LookTarget,
    Mem::InteractionTarget, Mem::BreedTarget, Mem::Path, Mem::DoorsToClose, Mem::NearestBed, Mem::HurtBy, Mem::HurtByEntity, Mem::NearestHostile, Mem::SecondaryJobSite, Mem::HidingPlace,
    Mem::HeardBellTime, Mem::CantReachWalkTargetSince, Mem::LastSlept, Mem::LastWoken, Mem::LastWorkedAtPoi, Mem::GolemDetectedRecently];
/// Villager.SENSOR_TYPES in order.
fn sensor_types() -> Vec<Box<dyn brain::sensor::SensorImpl>> {
    use brain::sensor::{HurtBy, NearestItems, NearestLiving, Players};
    vec![Box::new(NearestLiving::default()), Box::new(Players), Box::new(NearestItems), Box::new(brain::sensor::NearestBed::default()), Box::new(HurtBy),
        Box::new(sensors::VillagerHostiles), Box::new(sensors::VillagerBabies), Box::new(sensors::SecondaryPoi), Box::new(sensors::Golem)]
}

impl Server {
    /// The Villager constructor (AbstractVillager's pathfinding malus, canOpenDoors, canFloat, canPickUpLoot, VillagerType PLAINS,
    /// profession NONE) and LivingEntity's makeBrain (Villager.makeBrain -> registerBrainGoals). Called from goals::register.
    pub fn villager_init(&mut self, m: &mut Mob) {
        use super::blocks::Pt;
        m.malus[Pt::DangerFire as usize] = Some(16.0);
        m.malus[Pt::DamageFire as usize] = Some(-1.0);
        m.can_pick_up = true;
        m.vil = Some(Box::new(Vil::new(VType::Plains)));
        let br = self.villager_brain(m, None);
        m.brain = Some(Box::new(br));
    }
    /// Brain.provider(MEMORY_TYPES, SENSOR_TYPES).makeBrain (or Brain.copyWithoutBehaviors with the memories given) + registerBrainGoals.
    fn villager_brain(&mut self, m: &mut Mob, mems: Option<Vec<Option<Option<brain::Exp>>>>) -> Brain {
        let mut br = Brain::new(self, &MEMORY_TYPES, sensor_types());
        if let Some(v) = mems { for (i, e) in v.into_iter().enumerate() { if br.mem[i].is_some() || e.is_some() { br.mem[i] = e; } } }
        br.after_tick = Some(villager_after_tick);
        br.wants_item = Some(wants_to_pick_up);
        behaviors::register_brain_goals(self, m, &mut br);
        br
    }
    /// Villager.refreshBrain: stopAll, a copy of the memories without behaviours, registerBrainGoals.
    pub fn villager_refresh_brain(&mut self, m: &mut Mob, br: &mut Brain) {
        brain::stop_all(self, m, br);
        let mems = br.mem.clone();
        *br = self.villager_brain(m, Some(mems));
    }
    /// AgeableMob.aiStep's age (and setAge's ageBoundaryReached: the baby flag and Villager.ageBoundaryReached -> refreshBrain).
    pub(super) fn villager_age_step(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        let j = m.own.age;
        let i = if j < 0 { j + 1 } else if j > 0 { j - 1 } else { return };
        self.ageable_set_age(m, i);
    }
    /// AgeableMob.setAge.
    pub fn ageable_set_age(&mut self, m: &mut Mob, i: i32) {
        let j = m.own.age;
        m.own.age = i;
        if (j < 0 && i >= 0) || (j >= 0 && i < 0) {
            self.set_baby(m, i < 0);
            if m.kind == Kind::Villager {
                if let Some(mut br) = m.brain.take() { self.villager_refresh_brain(m, &mut br); m.brain = Some(br); }
            }
        }
    }
    /// Villager.tick after LivingEntity.tick: the unhappy counter, maybeDecayGossip (every 24000 ticks of game time); LivingEntity.tick's
    /// bed check (a sleeper whose bed is gone wakes).
    pub(super) fn villager_tick_end(&mut self, m: &mut Mob) {
        let t = self.game_time();
        let gone = m.vil.as_ref().and_then(|v| v.sleeping).map_or(false, |p| !self.s.name(p[0], p[1], p[2]).ends_with("_bed"));
        if gone { if let Some(mut br) = m.brain.take() { self.stop_sleeping(m, &mut br); m.brain = Some(br); } }
        let Some(v) = m.vil.as_mut() else { return };
        if v.unhappy > 0 { v.unhappy -= 1; m.dirty.own = true; }
        if v.last_gossip_decay == 0 { v.last_gossip_decay = t; } else if t >= v.last_gossip_decay + 24000 { v.gossips.decay(); v.last_gossip_decay = t; }
    }
    /// Villager.setUnhappy: the counter 40 and the VILLAGER_NO sound (its pitch's two draws).
    fn set_unhappy(&mut self, m: &mut Mob) { if let Some(v) = m.vil.as_mut() { v.unhappy = 40; } m.dirty.own = true; m.voice(); }
    /// ServerLevel.onReputationEvent(type, entity, handler) -> Villager.onReputationEventFrom.
    pub fn reputation_event(&mut self, ty: Rep, from: i32, m: &mut Mob) {
        let u = uuid_of(self, from);
        let Some(v) = m.vil.as_mut() else { return };
        match ty {
            Rep::ZombieVillagerCured => { v.gossips.add(u, GossipType::MajorPositive, 20); v.gossips.add(u, GossipType::MinorPositive, 25); }
            Rep::Trade => v.gossips.add(u, GossipType::Trading, 2),
            Rep::VillagerHurt => v.gossips.add(u, GossipType::MinorNegative, 25),
            Rep::VillagerKilled => v.gossips.add(u, GossipType::MajorNegative, 25),
            Rep::GolemKilled => {}
        }
    }
    /// Villager.setLastHurtByMob: the VILLAGER_HURT reputation event, the angry particles (entity event 13) when a player did it and alive.
    pub(super) fn villager_hurt_by(&mut self, m: &mut Mob, attacker: i32, player: bool) {
        self.reputation_event(Rep::VillagerHurt, attacker, m);
        if m.alive() && player { self.ents.ev.push(Ev::Status(m.id, 13)); }
    }
    /// Villager.die before LivingEntity.die: tellWitnessesThatIWasMurdered (every visible villager gets VILLAGER_KILLED from the killer),
    /// releaseAllPois; AbstractVillager.die stops trading.
    pub(super) fn villager_die(&mut self, m: &mut Mob, src: &Src) {
        let Some(mut br) = m.brain.take() else { return };
        if let Some(k) = src.attacker {
            if br.has(Mem::NearestVisibleLivingEntities) {
                let w = brain::sensor::visible_find_all(self, m, &mut br, &mut |_, _, l| l.kind == Some(Kind::Villager));
                for id in w { if let Some(i) = self.ents.ix.get(&id).copied() { if let Some(mut o) = self.ents.mobs[i].take() { self.reputation_event(Rep::VillagerKilled, k, &mut o); self.ents.mobs[i] = Some(o); } } }
            }
        }
        for mm in [Mem::Home, Mem::JobSite, Mem::PotentialJobSite, Mem::MeetingPoint] { self.release_poi(m, &mut br, mm); }
        m.brain = Some(br);
        trades::stop_trading(m);
    }
    /// Villager.releasePoi: the memory's position released when the POI there still fits the memory (POI_MEMORIES).
    pub fn release_poi(&mut self, m: &Mob, br: &mut Brain, mm: Mem) {
        let Some(p) = gpos(br, mm) else { return };
        let Some(t) = self.s.rt.poi.get_type(p) else { return };
        let prof = m.vil.as_ref().map_or(Prof::None, |v| v.prof);
        let ok = match mm { Mem::Home => t == PoiType::Home, Mem::JobSite => prof.held(t), Mem::PotentialJobSite => t.is_acquirable_job_site(), Mem::MeetingPoint => t == PoiType::Meeting, _ => false };
        if ok { self.s.rt.poi.release(p); }
    }
    /// Villager.golemSpawnConditionsMet: slept within the last 24000 ticks.
    fn golem_conditions(&self, br: &Brain) -> bool { matches!(br.get(Mem::LastSlept), Some(MemVal::Long(s)) if self.game_time() - s < 24000) }
    /// Villager.wantsToSpawnGolem.
    pub fn wants_to_spawn_golem(&self, br: &Brain) -> bool { self.golem_conditions(br) && !br.has(Mem::GolemDetectedRecently) }
    /// Villager.spawnGolemIfNeeded(level, time, i): the villagers in the box inflated 10 (self included, section order), the first five
    /// that want a golem; at least `i` of them: SpawnUtil.trySpawnMob(IRON_GOLEM, MOB_SUMMONED, the villager's cell, 10, 8, 6,
    /// LEGACY_IRON_GOLEM), and on success every villager of the box gets GOLEM_DETECTED_RECENTLY (GolemSensor.golemDetected, 599 ticks).
    pub fn spawn_golem_if_needed(&mut self, m: &mut Mob, br: &mut Brain, i: usize) {
        if !self.wants_to_spawn_golem(br) { return; }
        let b = m.bb();
        let list = self.villagers_in_with(m, [b[0] - 10.0, b[1] - 10.0, b[2] - 10.0, b[3] + 10.0, b[4] + 10.0, b[5] + 10.0]);
        let mut n = 0;
        for &id in &list {
            if n >= 5 { break; }
            let w = if id == m.id { self.wants_to_spawn_golem(br) } else { self.ents.get(id).and_then(|o| o.brain.as_ref()).map_or(false, |ob| self.wants_to_spawn_golem(ob)) };
            if w { n += 1; }
        }
        if n < i { return; }
        if self.try_spawn_mob(Kind::IronGolem, "mob_summoned", m.cell(), 10, 8, 6, super::golem::Strategy::LegacyIronGolem).is_some() {
            for id in list {
                if id == m.id { sensors::golem_detected(br); } else if let Some(ob) = self.ents.get_mut(id).and_then(|o| o.brain.as_mut()) { sensors::golem_detected(ob); }
            }
        }
    }
    /// Villager.gossip(level, other, time): both off their 1200-tick cooldown: transferFrom(other's gossips, own random, 10), both stamped,
    /// then spawnGolemIfNeeded(.., 5).
    pub fn villager_gossip(&mut self, m: &mut Mob, br: &mut Brain, other: i32, l: i64) {
        let Some(o) = self.ents.get(other) else { return };
        let (Some(ov), Some(v)) = (o.vil.as_ref(), m.vil.as_ref()) else { return };
        let free = |g: i64| l < g || l >= g + 1200;
        if !(free(v.last_gossip) && free(ov.last_gossip)) { return; }
        let og = ov.gossips.clone();
        if let Some(v) = m.vil.as_mut() { v.gossips.transfer_from(&og, &mut m.rng, 10); v.last_gossip = l; }
        if let Some(ov) = self.ents.get_mut(other).and_then(|o| o.vil.as_mut()) { ov.last_gossip = l; }
        self.spawn_golem_if_needed(m, br, 5);
    }
    /// Villager.startSleeping -> LivingEntity.startSleeping: the bed OCCUPIED (setBlock flags 3; the foot follows as BedBlock.updateShape
    /// makes it), pose SLEEPING (0.2 x 0.2), at the bed's cell + (0.5, 0.6875, 0.5), still; LAST_SLEPT, WALK_TARGET and
    /// CANT_REACH_WALK_TARGET_SINCE.
    pub fn start_sleeping(&mut self, m: &mut Mob, br: &mut Brain, p: [i32; 3]) {
        self.set_bed_occupied(p, true);
        if let Some(v) = m.vil.as_mut() { v.sleeping = Some(p); }
        m.w = 0.2; m.h = 0.2; m.eye = 0.2;
        m.pos = [p[0] as f64 + 0.5, p[1] as f64 + 0.6875, p[2] as f64 + 0.5];
        m.vel = [0.0; 3]; m.impulse = true; m.dirty.own = true;
        br.put(Mem::LastSlept, MemVal::Long(self.game_time()));
        br.erase(Mem::WalkTarget);
        br.erase(Mem::CantReachWalkTargetSince);
    }
    /// Villager.stopSleeping -> LivingEntity.stopSleeping: the bed freed, the villager at BedBlock.findStandUpPosition (or above the bed)
    /// facing the bed, pose STANDING; LAST_WOKEN.
    pub fn stop_sleeping(&mut self, m: &mut Mob, br: &mut Brain) {
        if let Some(p) = m.vil.as_ref().and_then(|v| v.sleeping) {
            if self.s.name(p[0], p[1], p[2]).ends_with("_bed") {
                let facing = self.s.blk(p[0], p[1], p[2]).and_then(|b| self.d.prop_any(b, "facing")).unwrap_or_default();
                self.set_bed_occupied(p, false);
                let v = self.find_stand_up(m, p, &facing).unwrap_or([p[0] as f64 + 0.5, p[1] as f64 + 1.1, p[2] as f64 + 0.5]);
                let d = [p[0] as f64 + 0.5 - v[0], p[1] as f64 - v[1], p[2] as f64 + 0.5 - v[2]];
                let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let (dx, dz) = if l < 1.0E-4 { (0.0, 0.0) } else { (d[0] / l, d[2] / l) };
                m.pos = v;
                m.yaw = super::wrap((super::atan2(dz, dx) * 180.0 / std::f32::consts::PI as f64 - 90.0) as f32);
                m.pitch = 0.0;
            }
        }
        let (w, h, eye) = self.villager_dims(m.baby);
        m.w = w; m.h = h; m.eye = eye;
        if let Some(v) = m.vil.as_mut() { v.sleeping = None; }
        m.dirty.own = true;
        br.put(Mem::LastWoken, MemVal::Long(self.game_time()));
    }
    /// The standing dimensions (AgeableMob's age scale 0.5 for a baby).
    pub fn villager_dims(&self, baby: bool) -> (f32, f32, f32) { let (w, h, e) = Kind::Villager.dims(); if baby { (w * 0.5, h * 0.5, e * 0.5) } else { (w, h, e) } }
    fn set_bed_occupied(&mut self, head: [i32; 3], occ: bool) {
        let Some(b) = self.s.blk(head[0], head[1], head[2]) else { return };
        let facing = self.d.prop_any(b, "facing").unwrap_or_default();
        let f = match facing.as_str() { "north" => [0, -1], "south" => [0, 1], "west" => [-1, 0], _ => [1, 0] };
        let foot = if self.d.prop_any(b, "part").as_deref() == Some("head") { [head[0] - f[0], head[1], head[2] - f[1]] } else { [head[0] + f[0], head[1], head[2] + f[1]] };
        for c in [head, foot] {
            let Some(id) = self.s.blk(c[0], c[1], c[2]) else { continue };
            if !self.d.block(id).name.ends_with("_bed") { continue; }
            let name = self.d.block(id).name.clone();
            let mut p = self.d.props_of_state(id);
            for e in p.iter_mut() { if e.0 == "occupied" { e.1 = occ.to_string(); } }
            if let Some(st) = self.d.state_of(&name, &p) { if st != id { crate::redstone::level_set(&mut self.s, c, st, 3); } }
        }
    }
    /// BedBlock.findStandUpPosition (not a bunk bed): the ten cells around the bed then the two above it, first with dangerous blocks
    /// refused, then without; DismountHelper.findSafeDismountLocation by the villager's standing box.
    fn find_stand_up(&mut self, m: &Mob, p: [i32; 3], facing: &str) -> Option<[f64; 3]> {
        let dir = |s: &str| match s { "north" => [0, -1], "south" => [0, 1], "west" => [-1, 0], _ => [1, 0] };
        let d = dir(facing);
        let cw = [-d[1], d[0]];
        // Direction.isFacingAngle(yaw)
        let g = m.yaw * super::DEG;
        let facing_angle = (cw[0] as f32) * -crate::jrand::mth_sin(g) + (cw[1] as f32) * crate::jrand::mth_cos(g) > 0.0;
        let e = if facing_angle { [-cw[0], -cw[1]] } else { cw };
        let offs = [[e[0], e[1]], [e[0] - d[0], e[1] - d[1]], [e[0] - d[0] * 2, e[1] - d[1] * 2], [-d[0] * 2, -d[1] * 2], [-e[0] - d[0] * 2, -e[1] - d[1] * 2],
            [-e[0] - d[0], -e[1] - d[1]], [-e[0], -e[1]], [-e[0] + d[0], -e[1] + d[1]], [d[0], d[1]], [e[0] + d[0], e[1] + d[1]], [0, 0], [-d[0], -d[1]]];
        let (w, h, _) = self.villager_dims(m.baby);
        for strict in [true, false] {
            for o in offs {
                let c = [p[0] + o[0], p[1], p[2] + o[1]];
                if strict && self.bf(c).danger { continue; }
                // CollisionGetter.getBlockFloorHeight: the cell's own top, else the top of the one below less 1 (under 1: none)
                let (here, below) = (self.bf(c), self.bf([c[0], c[1] - 1, c[2]]));
                let floor = if !here.empty { here.top } else if !below.empty && below.top >= 1.0 { below.top - 1.0 } else { f64::NEG_INFINITY };
                if !(floor.is_finite() && floor < 1.0) { continue; }
                if strict && floor <= 0.0 && self.bf([c[0], c[1] - 1, c[2]]).danger { continue; }
                let v = [c[0] as f64 + 0.5, c[1] as f64 + floor, c[2] as f64 + 0.5];
                if !collides(&self.s, &bb_of(v, w, h)) { return Some(v); }
            }
        }
        None
    }
    /// Mob.aiStep's pickup for the villager (canPickUpLoot, mobGriefing): the item entities meeting the box inflated (1, 0, 1), not picked up
    /// before their delay, that it wants: InventoryCarrier.pickUpItem (what fits goes into the inventory, the rest stays on the ground).
    pub(super) fn villager_pickup(&mut self, m: &mut Mob) {
        if !m.can_pick_up || !m.alive() || m.dead || !self.rule("mobGriefing") { return; }
        let b = m.bb();
        let q = [b[0] - 1.0, b[1], b[2] - 1.0, b[3] + 1.0, b[4], b[5] + 1.0];
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && e.delay == 0 && meets(&bb_of(e.pos, 0.25, 0.25), &q)).map(|e| e.id).collect();
        for id in ids {
            let Some(e) = self.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { continue };
            let it = self.ent_items.get(&id).map_or_else(|| Item::new(&e.item, e.n), |t| t.with(e.n));
            if !wants_to_pick_up(self, m, &it.id) { continue; }
            let max = self.d.stack_size(&it.id);
            let n = it.n;
            let Some(v) = m.vil.as_mut() else { return };
            if !v.can_add(&it, max) { continue; }
            let rest = v.add(it, max).map_or(0, |r| r.n);
            self.take_item_entity(id, n - rest);
        }
    }
    /// The count `k` taken from an item entity (gone when nothing is left).
    pub fn take_item_entity(&mut self, id: u32, k: u32) {
        let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == id) else { return };
        e.n = e.n.saturating_sub(k);
        if e.n == 0 { self.s.fl.items.retain(|e| e.id != id); self.s.fl.ev.push(crate::fluid::ItemEv::Gone(id)); }
        else { let n = e.n; self.s.fl.ev.push(crate::fluid::ItemEv::Count(id, n)); }
    }
    /// BehaviorUtils.throwItem(entity, stack, at, speed, f): an ItemEntity at the eyes - f (ItemEntity's constructor draws its random
    /// motion from Level.random, then it is replaced), the motion towards `at` normalised and scaled, the default pickup delay (10).
    pub fn villager_throw(&mut self, m: &Mob, it: Item, at: [f64; 3], speed: [f64; 3], f: f32) {
        if it.n == 0 { return; }
        let d = m.eye_y() - f as f64;
        let r = &mut self.s.rt.random;
        let _ = r.next_double(); let _ = r.next_double();
        let v = [at[0] - m.pos[0], at[1] - m.pos[1], at[2] - m.pos[2]];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let n = if l < 1.0E-4 { [0.0; 3] } else { [v[0] / l, v[1] / l, v[2] / l] };
        let vel = [n[0] * speed[0], n[1] * speed[1], n[2] * speed[2]];
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, [m.pos[0], d, m.pos[2]], vel, 10);
        self.ent_items.insert(id, it);
    }
    /// Villager.getBreedOffspring + finalizeSpawn(BREEDING): the type from the biome (d < 0.5), this parent (< 0.75) or the other, the
    /// profession NONE.
    pub fn villager_offspring(&mut self, m: &mut Mob, other: VType) -> Mob {
        let d = m.rng.next_double();
        let ty = if d < 0.5 { VType::by_biome(self.ents.biomes.at(m.cell())) } else if d < 0.75 { m.vil.as_ref().map_or(VType::Plains, |v| v.ty) } else { other };
        let mut c = self.new_mob(Kind::Villager, m.pos, 0.0);
        if let Some(v) = c.vil.as_mut() { v.ty = ty; v.set_prof(Prof::None); }
        let mut g = None;
        self.finalize_spawn(&mut c, "breeding", &mut g);
        c
    }
    /// Villager.finalizeSpawn before AbstractVillager's / AgeableMob's / Mob's: the type by biome for commands, spawn eggs, spawners and
    /// dispensers; the profession reset for breeding; assignProfessionWhenSpawned for structures.
    pub(super) fn villager_finalize(&mut self, m: &mut Mob, reason: &str) {
        let biome = self.ents.biomes.at(m.cell()).to_string();
        let Some(v) = m.vil.as_mut() else { return };
        if reason == "breeding" { v.set_prof(Prof::None); }
        if matches!(reason, "command" | "spawn_egg" | "spawner" | "trial_spawner" | "dispenser") { v.ty = VType::by_biome(&biome); }
        if reason == "structure" { v.assign_when_spawned = true; }
        m.dirty.own = true;
    }

    // ---- the API of the follow-up units (golem village goals, trading) ----
    /// Level.getEntitiesOfClass(Villager.class, box) in section order, alive or not (the caller filters), the mob being ticked included.
    pub fn villagers_in_with(&mut self, me: &Mob, b: [f64; 6]) -> Vec<i32> {
        let (x0, x1) = (((b[0] - 2.0).floor() as i32) >> 4, ((b[3] + 2.0).floor() as i32) >> 4);
        let (y0, y1) = (((b[1] - 4.0).floor() as i32) >> 4, ((b[4] + 0.0).floor() as i32) >> 4);
        let (z0, z1) = (((b[2] - 2.0).floor() as i32) >> 4, ((b[5] + 2.0).floor() as i32) >> 4);
        let mut secs: Vec<(i32, i32, i32)> = self.ents.sections.keys().copied().filter(|s| (x0..=x1).contains(&s.0) && (y0..=y1).contains(&s.1) && (z0..=z1).contains(&s.2)).collect();
        secs.sort_by_key(|s| (s.0, (s.2 as i64) & 0x3FFFFF, (s.1 as i64) & 0xFFFFF));
        let mut out = vec![];
        for s in secs {
            let mut v = self.ents.sections[&s].clone();
            v.sort_by_key(|e| e.0);
            for (_, id) in v {
                let hit = if id == me.id { me.kind == Kind::Villager && meets(&me.bb(), &b) } else { self.ents.get(id).map_or(false, |o| o.kind == Kind::Villager && !o.removed && meets(&o.bb(), &b)) };
                if hit { out.push(id); }
            }
        }
        let _ = section_of;
        out
    }
    /// The villagers whose box meets `b`, in section order (Level.getEntitiesOfClass(Villager.class, b)).
    pub fn villagers_in(&mut self, b: [f64; 6]) -> Vec<i32> {
        let mut out = vec![];
        for l in self.entities_in(b, None) { if l.kind == Some(Kind::Villager) { out.push(l.id); } }
        out
    }
    /// Villager.getPlayerReputation(player): every gossip type of the player's UUID.
    pub fn villager_reputation(&self, villager: i32, player: i32) -> i32 {
        let u = uuid_of(self, player);
        self.ents.get(villager).and_then(|m| m.vil.as_ref()).map_or(0, |v| v.gossips.reputation(u, &|_| true))
    }
    /// The villager's profession and level (VillagerData).
    pub fn villager_profession(&self, villager: i32) -> Option<(Prof, i32)> { self.ents.get(villager).and_then(|m| m.vil.as_ref()).map(|v| (v.prof, v.level)) }
    /// Villager.wantsToSpawnGolem of a villager in the level (GolemRandomStrollInVillageGoal.doesVillagerWantGolem).
    pub fn villager_wants_golem(&self, villager: i32) -> bool { self.ents.get(villager).and_then(|m| m.brain.as_ref()).map_or(false, |b| self.wants_to_spawn_golem(b)) }
}

/// Villager.customServerAiStep after Brain.tick: assignProfessionWhenSpawned cleared, the merchant timer and the trade's reputation event
/// (trades::merchant_step), the raid particle roll (random.nextInt(100), no raids), trading stopped without a profession; a refresh asked
/// during the tick replaces the brain now.
fn villager_after_tick(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    if let Some(v) = m.vil.as_mut() { v.assign_when_spawned = false; }
    trades::merchant_step(srv, m);
    let _ = m.rng.next_int_b(100) == 0;   // getRaidAt is always null: no entity event 42
    if m.vil.as_ref().map_or(false, |v| v.prof == Prof::None && v.trading.is_some()) { trades::stop_trading(m); }
    if let Some(mems) = m.vil.as_mut().and_then(|v| v.refresh.take()) { *br = srv.villager_brain(m, Some(mems)); }
}
/// Villager.refreshBrain asked from a behaviour running inside the brain's tick: stopAll now and the memories copied now; the new brain
/// replaces the one ticking when the tick is over (vanilla swaps the field at once; the rest of the tick runs on the old one either way).
pub fn request_refresh(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    brain::stop_all(srv, m, br);
    let mems = br.mem.clone();
    if let Some(v) = m.vil.as_mut() { v.refresh = Some(mems); }
}
