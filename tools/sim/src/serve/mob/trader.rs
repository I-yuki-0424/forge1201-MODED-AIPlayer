//! The wandering trader (unit U9) as vanilla 1.21.1 runs it:
//!   WanderingTraderSpawner (a custom spawner after the patrols): its own random, tickDelay 1200, spawnDelay 24000 counted down by 1200,
//!     spawnChance 25 -> 75 in steps of 25 (back to 25 after a spawn), doTraderSpawning and doMobSpawning, nextInt(100) > chance refuses;
//!     spawn: a random alive player (the level's random), 1 in 10, the closest MEETING POI within 48 or the player's cell, findSpawnPositionNear
//!     (10 tries at WORLD_SURFACE within 48, ON_GROUND placement), hasEnoughSpace (2 x 3 x 2 empty collision), not in
//!     #without_wandering_trader_spawns (the_void), EntityType.spawn(EVENT) (the cell's bottom centre, a random yaw from the level's random,
//!     finalizeSpawn), two trader llamas within 4 (EntityType.spawn too), despawnDelay 48000, the wander target and restrictTo(16); the
//!     spawner's state saved in level.dat (WanderingTraderSpawnDelay / WanderingTraderSpawnChance).
//!   WanderingTrader: registerGoals' FloatGoal, PanicGoal 0.5, WanderToPositionGoal (stop 2, speed 0.35; a 10-block step towards a far
//!     target), WaterAvoidingRandomStrollGoal 0.35, InteractGoal (players, 3), LookAtPlayerGoal (8); aiStep's maybeDespawn (despawnDelay
//!     counted while not trading; 0 discards); removeWhenFarAway false; updateTrades (5 of WANDERING_TRADER_TRADES level 1 by
//!     addOffersFromItemListings, then 1 of level 2), made when first asked for (getOffers).
//! Not modelled: the trading screen for the trader (TradeWithPlayerGoal, LookAtTradingPlayerGoal, mobInteract: villager/trades.rs serves
//! villagers only: // UNIT trader-trading), UseItemGoal (the invisibility potion at night, milk by day), the seven AvoidEntityGoals (no
//! AvoidEntityGoal in goals.rs yet), MoveTowardsRestrictionGoal, the trader llamas spawn on leads (mob/leash.rs), the
//! trade rebalance experiment, LookAtPlayerGoal's other mobs (it looks at players only), the saved trader's own fields.
use super::goals::{self, G};
use super::villager::trades::{self, Offer, L};
use super::{Kind, Mob, Server};
use crate::jrand::JRandom;
use std::collections::HashMap;

pub type P = [i32; 3];

/// WanderingTrader's own state.
#[derive(Clone, Debug, Default)]
pub struct Trader { pub despawn: i32, pub wander: Option<P>, pub restrict: Option<(P, i32)>, pub offers: Option<Vec<Offer>> }
/// WanderingTraderSpawner.
#[derive(Clone, Debug)]
pub struct Spawner { pub rng: JRandom, pub tick_delay: i32, pub spawn_delay: i32, pub chance: i32, pub last: Option<i32> }
impl Default for Spawner {
    /// The constructor with a fresh level (saved delay and chance 0: 24000 and 25).
    fn default() -> Spawner { Spawner { rng: JRandom::new(0x7A3D_E11A), tick_delay: 1200, spawn_delay: 24000, chance: 25, last: None } }
}
impl Spawner {
    /// The constructor with the saved values: both 0 means a new level (24000, 25).
    pub fn load(&mut self, delay: i32, chance: i32) { if delay == 0 && chance == 0 { self.spawn_delay = 24000; self.chance = 25; } else { self.spawn_delay = delay; self.chance = chance; } }
}
/// The level's traders (by entity id) and the spawner.
#[derive(Clone, Debug, Default)]
pub struct Store { pub traders: HashMap<i32, Trader>, pub spawner: Spawner }

/// WanderingTrader's goals of this unit (WanderToPositionGoal).
#[derive(Clone, Debug)]
pub enum GT { WanderTo { stop: f64, speed: f64 } }
impl GT {
    pub fn flags(&self) -> u8 { goals::MOVE }
}

/// VillagerTrades.WANDERING_TRADER_TRADES: (item, emeraldCost, count, maxUses) of the ItemsForEmeralds listings (xp 1, multiplier 0.05).
pub const TRADES_1: [(&str, u32, u32, i32); 64] = [
    ("sea_pickle", 2, 1, 5), ("slime_ball", 4, 1, 5), ("glowstone", 2, 1, 5), ("nautilus_shell", 5, 1, 5), ("fern", 1, 1, 12), ("sugar_cane", 1, 1, 8),
    ("pumpkin", 1, 1, 4), ("kelp", 3, 1, 12), ("cactus", 3, 1, 8), ("dandelion", 1, 1, 12), ("poppy", 1, 1, 12), ("blue_orchid", 1, 1, 8), ("allium", 1, 1, 12),
    ("azure_bluet", 1, 1, 12), ("red_tulip", 1, 1, 12), ("orange_tulip", 1, 1, 12), ("white_tulip", 1, 1, 12), ("pink_tulip", 1, 1, 12), ("oxeye_daisy", 1, 1, 12),
    ("cornflower", 1, 1, 12), ("lily_of_the_valley", 1, 1, 7), ("wheat_seeds", 1, 1, 12), ("beetroot_seeds", 1, 1, 12), ("pumpkin_seeds", 1, 1, 12),
    ("melon_seeds", 1, 1, 12), ("acacia_sapling", 5, 1, 8), ("birch_sapling", 5, 1, 8), ("dark_oak_sapling", 5, 1, 8), ("jungle_sapling", 5, 1, 8),
    ("oak_sapling", 5, 1, 8), ("spruce_sapling", 5, 1, 8), ("cherry_sapling", 5, 1, 8), ("mangrove_propagule", 5, 1, 8), ("red_dye", 1, 3, 12),
    ("white_dye", 1, 3, 12), ("blue_dye", 1, 3, 12), ("pink_dye", 1, 3, 12), ("black_dye", 1, 3, 12), ("green_dye", 1, 3, 12), ("light_gray_dye", 1, 3, 12),
    ("magenta_dye", 1, 3, 12), ("yellow_dye", 1, 3, 12), ("gray_dye", 1, 3, 12), ("purple_dye", 1, 3, 12), ("light_blue_dye", 1, 3, 12), ("lime_dye", 1, 3, 12),
    ("orange_dye", 1, 3, 12), ("brown_dye", 1, 3, 12), ("cyan_dye", 1, 3, 12), ("brain_coral_block", 3, 1, 8), ("bubble_coral_block", 3, 1, 8),
    ("fire_coral_block", 3, 1, 8), ("horn_coral_block", 3, 1, 8), ("tube_coral_block", 3, 1, 8), ("vine", 1, 1, 12), ("brown_mushroom", 1, 1, 12),
    ("red_mushroom", 1, 1, 12), ("lily_pad", 1, 2, 5), ("small_dripleaf", 1, 2, 5), ("sand", 1, 8, 8), ("red_sand", 1, 4, 6), ("pointed_dripstone", 1, 2, 5),
    ("rooted_dirt", 1, 2, 5), ("moss_block", 1, 2, 5),
];
pub const TRADES_2: [(&str, u32, u32, i32); 6] = [("tropical_fish_bucket", 5, 1, 4), ("pufferfish_bucket", 5, 1, 4), ("packed_ice", 3, 1, 6), ("blue_ice", 6, 1, 6), ("gunpowder", 1, 1, 8), ("podzol", 3, 3, 6)];
fn listings(t: &[(&'static str, u32, u32, i32)]) -> Vec<L> { t.iter().map(|&(item, cost, n, max_uses)| L::ItemsForEmeralds { item, cost, n, max_uses, xp: 1, pm: 0.05 }).collect() }

/// WanderingTrader.updateTrades with the trader's random.
pub fn update_trades(r: &mut JRandom) -> Vec<Offer> {
    let mut offers = vec![];
    let ty = super::villager::VType::Plains;
    trades::add_offers_from_item_listings(&mut offers, &listings(&TRADES_1), 5, ty, r);
    let l2 = listings(&TRADES_2);
    let i = r.next_int_b(l2.len() as i32) as usize;
    if let Some(o) = l2[i].get_offer(ty, r) { offers.push(o); }
    offers
}

impl Server {
    /// The trader's goals (WanderingTrader.registerGoals, the modelled ones).
    pub fn trader_goals(m: &mut Mob) {
        let g = &mut m.goals;
        m.persistent = true;                                                     // removeWhenFarAway: false
        g.add(0, G::Float);
        g.add(1, G::Panic { speed: 0.5, pos: [0.0; 3] });
        g.add(2, G::Wt(GT::WanderTo { stop: 2.0, speed: 0.35 }));
        g.add(8, G::Stroll { speed: 0.35, interval: 120, prob: 0.001, want: [0.0; 3], force: false });
        g.add(9, G::LookAt { dist: 3.0, prob: 1.0, at: None, time: 0 });
        g.add(10, G::LookAt { dist: 8.0, prob: 0.02, at: None, time: 0 });
    }
    /// WanderingTrader.aiStep after LivingEntity's: maybeDespawn.
    pub fn trader_ai_step(&mut self, m: &mut Mob) {
        let Some(t) = self.ents.traders.traders.get_mut(&m.id) else { return };
        if t.despawn > 0 { t.despawn -= 1; if t.despawn == 0 { m.removed = true; } }
    }
    /// WanderingTrader.getOffers: updateTrades the first time (the trader's random).
    pub fn trader_offers(&mut self, m: &mut Mob) -> Vec<Offer> {
        let t = self.ents.traders.traders.entry(m.id).or_default();
        if t.offers.is_none() { t.offers = Some(update_trades(&mut m.rng)); }
        t.offers.clone().unwrap_or_default()
    }
    /// WanderToPositionGoal: the target is too far (not closer to its centre than `stop`).
    fn trader_too_far(m: &Mob, t: P, d: f64) -> bool { let c = [t[0] as f64 + 0.5, t[1] as f64 + 0.5, t[2] as f64 + 0.5]; super::dist2(c, m.pos) >= d * d }
    pub fn trader_goal_can_use(&mut self, m: &mut Mob, g: &GT) -> bool {
        let GT::WanderTo { stop, .. } = g;
        self.ents.traders.traders.get(&m.id).and_then(|t| t.wander).map_or(false, |t| Server::trader_too_far(m, t, *stop))
    }
    pub fn trader_goal_stop(&mut self, m: &mut Mob, _g: &GT) {
        if let Some(t) = self.ents.traders.traders.get_mut(&m.id) { t.wander = None; }
        m.nav.stop();
    }
    pub fn trader_goal_tick(&mut self, m: &mut Mob, g: &GT) {
        let GT::WanderTo { speed, .. } = g;
        let Some(t) = self.ents.traders.traders.get(&m.id).and_then(|t| t.wander) else { return };
        if !m.nav.is_done() { return; }
        if Server::trader_too_far(m, t, 10.0) {
            let c = [t[0] as f64 + 0.5, t[1] as f64, t[2] as f64 + 0.5];
            let v = [c[0] - m.pos[0], c[1] - m.pos[1], c[2] - m.pos[2]];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let n = if l < 1.0E-4 { [0.0; 3] } else { [v[0] / l, v[1] / l, v[2] / l] };
            let w = [n[0] * 10.0 + m.pos[0], n[1] * 10.0 + m.pos[1], n[2] * 10.0 + m.pos[2]];
            self.move_to_pos(m, w, *speed);
        } else { self.move_to_pos(m, [t[0] as f64, t[1] as f64, t[2] as f64], *speed); }
    }

    // ---- the spawner ----
    /// WanderingTraderSpawner.tick.
    pub fn trader_spawner_tick(&mut self) {
        if !self.rule("doTraderSpawning") { return; }
        let sp = &mut self.ents.traders.spawner;
        sp.tick_delay -= 1;
        if sp.tick_delay > 0 { return; }
        sp.tick_delay = 1200;
        sp.spawn_delay -= 1200;
        if sp.spawn_delay > 0 { return; }
        sp.spawn_delay = 24000;
        if !self.rule("doMobSpawning") { return; }
        let sp = &mut self.ents.traders.spawner;
        let i = sp.chance;
        sp.chance = (sp.chance + 25).clamp(25, 75);
        if sp.rng.next_int_b(100) > i { return; }
        if self.trader_spawn() { self.ents.traders.spawner.chance = 25; }
    }
    /// WanderingTraderSpawner.spawn.
    pub(super) fn trader_spawn(&mut self) -> bool {
        // ServerLevel.getRandomPlayer: the alive players, one by the level's random
        let alive: Vec<usize> = (0..self.players.len()).filter(|&pi| !self.players[pi].dead && self.players[pi].hp > 0.0).collect();
        if alive.is_empty() { return true; }
        let pi = alive[self.s.rt.random.next_int_b(alive.len() as i32) as usize];
        if self.ents.traders.spawner.rng.next_int_b(10) != 0 { return false; }
        let pp = self.players[pi].pos;
        let bp = [pp[0].floor() as i32, pp[1].floor() as i32, pp[2].floor() as i32];
        let meet = self.s.rt.poi.find(&|t| t == crate::poi::PoiType::Meeting, |_| true, bp, 48, crate::poi::Occupancy::Any);
        let p2 = meet.unwrap_or(bp);
        let Some(p3) = self.trader_spawn_pos(p2, 48) else { return false };
        if !self.trader_space(p3) { return false; }
        if self.ents.biomes.at(p3) == "the_void" { return false; }
        let id = self.trader_entity_spawn(Kind::WanderingTrader, p3);
        let tpos = self.ents.get(id).map_or(p3, |m| m.cell());
        for _ in 0..2 {
            // tryToSpawnLlamaFor(trader, 4): setLeashedTo(trader, true) (mob/leash.rs)
            if let Some(q) = self.trader_spawn_pos(tpos, 4) { let l = self.trader_entity_spawn(Kind::TraderLlama, q); self.set_leashed_to_id(l, id, true); }
        }
        self.ents.traders.spawner.last = Some(id);
        let t = self.ents.traders.traders.entry(id).or_default();
        t.despawn = 48000; t.wander = Some(p2); t.restrict = Some((p2, 16));
        true
    }
    /// EntityType.spawn(level, pos, EVENT): create, moveTo the cell's bottom centre with a random yaw (the level's random), finalizeSpawn,
    /// addFreshEntityWithPassengers.
    pub fn trader_entity_spawn(&mut self, k: Kind, p: P) -> i32 {
        let yaw = super::wrap(self.s.rt.random.next_float() * 360.0);
        let mut m = self.new_mob(k, [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], yaw);
        m.head = yaw; m.body = yaw;
        let mut g = None;
        self.finalize_spawn(&mut m, "event", &mut g);
        if k == Kind::WanderingTrader { m.persistent = true; self.ents.traders.traders.entry(m.id).or_default(); }   // removeWhenFarAway: false
        self.add_mob(m)
    }
    /// WanderingTraderSpawner.findSpawnPositionNear: 10 tries at the WORLD_SURFACE height within +-r (the spawner's random), ON_GROUND.
    fn trader_spawn_pos(&mut self, c: P, r: i32) -> Option<P> {
        for _ in 0..10 {
            let rng = &mut self.ents.traders.spawner.rng;
            let k = c[0] + rng.next_int_b(r * 2) - r;
            let l = c[2] + rng.next_int_b(r * 2) - r;
            let m = crate::weather::world_surface(&self.s, k, l);
            let p = [k, m, l];
            if self.s.blk(k, 0, l).is_some() && super::spawn::placement_ok(self, Kind::WanderingTrader, p) { return Some(p); }
        }
        None
    }
    /// WanderingTraderSpawner.hasEnoughSpace: the 2 x 3 x 2 box from p has no collision shapes.
    fn trader_space(&self, p: P) -> bool {
        for x in 0..=1 { for y in 0..=2 { for z in 0..=1 {
            let id = self.s.blk(p[0] + x, p[1] + y, p[2] + z).unwrap_or(self.d.air);
            if !crate::fluid::coll(&self.d, id).is_empty() { return false; }
        } } }
        true
    }
    /// PrimaryLevelData's WanderingTraderSpawnDelay / WanderingTraderSpawnChance.
    pub fn load_trader_spawner(&mut self, data: &crate::nbt::N) {
        let int = |k: &str| data.get(k).map_or(0, |v| v.int() as i32);
        self.ents.traders.spawner.load(int("WanderingTraderSpawnDelay"), int("WanderingTraderSpawnChance"));
    }
}
