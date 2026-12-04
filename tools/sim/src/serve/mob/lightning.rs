//! Lightning and the server's side of the weather (unit U9) as vanilla 1.21.1 runs them (the level side is weather.rs):
//!   ServerLevel.tick's advanceWeatherCycle with its game events to every player, PlayerList.sendLevelInfo's rain events on join, the
//!     weather command (WeatherCommand: clear / rain / thunder with TimeArgument durations or the UniformInt defaults from Level.random),
//!     the saved weather (level.dat: clearWeatherTime, rainTime, raining, thunderTime, thundering).
//!   ServerLevel.tickChunk's strike: findLightningTargetAround (MOTION_BLOCKING; findLightningRod: the closest lightning rod POI within 128
//!     whose top is the WORLD_SURFACE; else a living entity that sees the sky in the column box inflated by 3, picked by nextInt; the
//!     bottom of the world + 2), isRainingAt, the skeleton trap roll (doMobSpawning, nextDouble < effective difficulty x 0.01, not over a
//!     lightning rod), the bolt (visual only with a trap).
//!   LightningBolt: life 2, the seed and 1-3 flashes from its own random; at life 2 the fire (4 extra tries on normal and hard: offsets
//!     nextInt(3) - 1 each axis), powerLightningRod, clearCopperOnLightningStrike (the struck copper to its first age, then 3-5 random walks
//!     of 1-8 steps scraping one age off: BlockPos.randomInCube(10 tries, radius 1)); the flashes (life < -nextInt(10): another flash, a
//!     fire at the bolt); while life >= 0 and not visual every alive entity in the box (x +- 3, y - 3 .. y + 9, z +- 3) is struck
//!     (thunderHit) every tick.
//!   thunderHit: Entity's (remainingFireTicks + 1, ignite 8 s when that made 0, 5 lightning_bolt damage), Pig (a zombified piglin with a
//!     golden sword, baby kept, persistent; not on peaceful), Villager (a witch with finalizeSpawn CONVERSION, persistent, the villager's
//!     POIs released), Creeper (powered), Turtle (Float.MAX_VALUE damage), item entities (5 damage: gone).
//!   Entity.isInRain (isRainingAt at the feet or at the top of the box) for the mobs' isInWaterRainOrBubble.
//!   SkeletonHorse's trap: the SkeletonTrapGoal (a player alive within 10; tick: the trap off, tamed, age 0, a visual bolt, a skeleton
//!     rider and three more skeleton horsemen with finalizeSpawn TRIGGERED, iron helmets, invulnerableTime 60, persistent, the weapon and
//!     helmet enchanted by MOB_SPAWN_EQUIPMENT (enchant.rs), pushed by triangle(0, 1.1485)).
//! Not modelled: the players' fire ticks (players do not burn here), MushroomCow's colour swap (no mooshrooms yet: // UNIT pets), the
//! criteria triggers, the level event of the copper scrape (particles), the bolt's game event, other non-living entities in the box
//! (arrows, experience orbs: their hurt), the order between items and mobs in one strike (items after the living entities).
use super::horse::{self, HG};
use super::{Kind, Liv, Mob, Server, Src};
use crate::jrand::JRandom;
use crate::json::J;
use crate::weather::{self, Ev};

pub type P = [i32; 3];

/// A LightningBolt.
#[derive(Clone, Debug)]
pub struct Bolt {
    pub id: i32, pub pos: [f64; 3], pub life: i32, pub flashes: i32, pub seed: i64, pub visual: bool, pub cause: Option<i32>, pub rng: JRandom,
    pub removed: bool, pub fires: i32, pub hit: Vec<i32>,
}
/// The bolts of the level.
#[derive(Default, Clone)]
pub struct Store { pub bolts: Vec<Bolt> }

/// TimeArgument: ticks, `t`, `s` (x 20) or `d` (x 24000); None when malformed.
pub fn time_arg(s: &str) -> Option<i32> {
    let (num, k) = if let Some(n) = s.strip_suffix('d') { (n, 24000.0) } else if let Some(n) = s.strip_suffix('s') { (n, 20.0) } else if let Some(n) = s.strip_suffix('t') { (n, 1.0) } else { (s, 1.0) };
    let f: f32 = num.parse().ok()?;
    Some((f * k as f32).round() as i32)
}

impl Server {
    // ---- the cycle ----
    /// ServerLevel.tick's weather step: the rules and the biomes in step, advanceWeatherCycle, its events to every player.
    pub fn weather_tick(&mut self) {
        self.s.rt.wx.no_cycle = !self.rule("doWeatherCycle");
        self.s.rt.wx.snow_height = self.rules.get("snowAccumulationHeight").and_then(|v| v.parse().ok()).unwrap_or(1);
        self.s.rt.wx.no_sky = self.s.fl.nether;
        if self.s.rt.wx.biomes.zoom != self.ents.biomes.zoom || self.s.rt.wx.biomes.map.len() != self.ents.biomes.map.len() { self.s.rt.wx.biomes = self.ents.biomes.clone(); }
        let ev = weather::advance(&mut self.s.rt.wx, &mut self.s.rt.random);
        for e in ev { self.weather_event(None, e); }
    }
    fn weather_event(&mut self, to: Option<usize>, e: Ev) {
        let (reason, v) = match e { Ev::RainLevel(f) => ("rain_level_change", f), Ev::ThunderLevel(f) => ("thunder_level_change", f), Ev::Start => ("start_raining", 0.0), Ev::Stop => ("stop_raining", 0.0) };
        let p = J::o(vec![("reason", J::st(reason)), ("gameMode", J::n(v as f64))]);
        match to { Some(pi) => self.send(pi, "game_state_change", p), None => for pi in 0..self.players.len() { self.send(pi, "game_state_change", p.clone()); } }
    }
    /// PlayerList.sendLevelInfo's weather: while it rains START_RAINING, then the rain and thunder levels.
    pub fn weather_join(&mut self, pi: usize) {
        if self.s.rt.wx.is_raining() {
            let (r, t) = (self.s.rt.wx.rain_level(), self.s.rt.wx.thunder_level());
            self.weather_event(Some(pi), Ev::Start); self.weather_event(Some(pi), Ev::RainLevel(r)); self.weather_event(Some(pi), Ev::ThunderLevel(t));
        }
    }
    /// WeatherCommand: clear / rain / thunder [duration]; the default durations are drawn from the level's random.
    pub fn weather_command(&mut self, what: &str, dur: &str) -> String {
        let d = if dur.is_empty() { -1 } else { match time_arg(dur) { Some(v) if v >= 1 => v, _ => return "Incorrect argument for command".into() } };
        let pick = |u: (i32, i32), srv: &mut Server| if d == -1 { weather::sample(&mut srv.s.rt.random, u) } else { d };
        match what {
            "clear" => { let t = pick(weather::RAIN_DELAY, self); self.s.rt.wx.set_parameters(t, 0, false, false); "Set the weather to clear".into() }
            "rain" => { let t = pick(weather::RAIN_DURATION, self); self.s.rt.wx.set_parameters(0, t, true, false); "Set the weather to rain".into() }
            "thunder" => { let t = pick(weather::THUNDER_DURATION, self); self.s.rt.wx.set_parameters(0, t, true, true); "Set the weather to rain & thunder".into() }
            _ => "Unknown or incomplete command, see below for error".into(),
        }
    }
    /// PrimaryLevelData's weather fields of level.dat's Data compound, then the level's starting levels.
    pub fn load_weather(&mut self, data: &crate::nbt::N) {
        let int = |k: &str| data.get(k).map_or(0, |v| v.int() as i32);
        let (c, r, rr, t, tt) = (int("clearWeatherTime"), int("rainTime"), int("raining") != 0, int("thunderTime"), int("thundering") != 0);
        self.s.rt.wx.load(c, r, rr, t, tt);
    }
    /// Entity.isInRain: isRainingAt the block position or at the top of the box in that column.
    pub fn in_rain(&mut self, m: &Mob) -> bool {
        if !self.s.rt.wx.is_raining() { return false; }
        let c = m.cell();
        weather::raining_at(&mut self.s, c) || weather::raining_at(&mut self.s, [c[0], m.bb()[4].floor() as i32, c[2]])
    }

    // ---- the strike ----
    /// ServerLevel.findLightningTargetAround.
    pub fn lightning_target(&mut self, p: P) -> P {
        let p2 = weather::heightmap_pos(&self.s, p);
        // findLightningRod: the closest rod POI within 128 that is the column's top block (WORLD_SURFACE - 1), the cell above it
        let rod = {
            let s = &self.s;
            s.rt.poi.find_closest_where(&|t| t == crate::poi::PoiType::LightningRod, |q| q[1] == weather::world_surface(s, q[0], q[2]) - 1, p2, 128, crate::poi::Occupancy::Any)
        };
        if let Some(r) = rod { return [r[0], r[1] + 1, r[2]]; }
        let top = (crate::tile::MINY + crate::tile::HEIGHT) as f64;
        let b = [p2[0] as f64 - 3.0, p2[1] as f64 - 3.0, p2[2] as f64 - 3.0, p2[0] as f64 + 4.0, top + 4.0, p2[2] as f64 + 4.0];
        let mut list = vec![];
        for l in self.entities_in(b, None) {
            if !l.alive { continue; }
            let c = [l.pos[0].floor() as i32, l.pos[1].floor() as i32, l.pos[2].floor() as i32];
            if weather::can_see_sky(&mut self.s, c) { list.push(c); }
        }
        if !list.is_empty() { let i = self.s.rt.random.next_int_b(list.len() as i32) as usize; return list[i]; }
        if p2[1] == crate::tile::MINY - 1 { return [p2[0], p2[1] + 2, p2[2]]; }
        p2
    }
    /// ServerLevel.tickChunk's thunder after the nextInt(100000) hit at `p` (level.rs Step::Thunder).
    pub fn thunder_strike(&mut self, p: P) {
        let bp = self.lightning_target(p);
        if !weather::raining_at(&mut self.s, bp) { return; }
        let (eff, _) = self.local_difficulty();
        let trap = self.rule("doMobSpawning") && self.s.rt.random.next_double() < eff as f64 * 0.01 && self.name_at([bp[0], bp[1] - 1, bp[2]]) != "lightning_rod";
        if trap {
            let mut h = self.new_mob(Kind::SkeletonHorse, [bp[0] as f64, bp[1] as f64, bp[2] as f64], 0.0);
            set_trap(&mut h, true);
            self.ageable_set_age(&mut h, 0);
            self.add_mob(h);
        }
        self.add_bolt([bp[0] as f64 + 0.5, bp[1] as f64, bp[2] as f64 + 0.5], trap, None);
    }
    /// EntityType.LIGHTNING_BOLT.create, moveTo, setVisualOnly, addFreshEntity: the constructor's seed and flashes from its own random.
    pub fn add_bolt(&mut self, pos: [f64; 3], visual: bool, cause: Option<i32>) -> i32 {
        let id = self.next_eid; self.next_eid += 1;
        let mut rng = self.ents.rng();
        let seed = rng.next_long();
        let flashes = rng.next_int_b(3) + 1;
        self.ents.sky.bolts.push(Bolt { id, pos, life: 2, flashes, seed, visual, cause, rng, removed: false, fires: 0, hit: vec![] });
        id
    }
    /// The bolts' ticks (after the entity list, as the fireballs), then the gone ones leave.
    pub fn tick_bolts(&mut self) {
        let mut list = std::mem::take(&mut self.ents.sky.bolts);
        for b in list.iter_mut() { if !b.removed { self.bolt_tick(b); } }
        let gone: Vec<i32> = list.iter().filter(|b| b.removed).map(|b| b.id).collect();
        list.retain(|b| !b.removed);
        list.extend(std::mem::take(&mut self.ents.sky.bolts));
        self.ents.sky.bolts = list;
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } }
    }
    /// LightningBolt.tick.
    fn bolt_tick(&mut self, b: &mut Bolt) {
        if b.life == 2 {
            if self.difficulty >= 2 { self.bolt_fire(b, 4); }
            let sp = [b.pos[0].floor() as i32, (b.pos[1] - 1.0E-6).floor() as i32, b.pos[2].floor() as i32];
            // powerLightningRod
            if self.name_at(sp) == "lightning_rod" { crate::redstone::lightning_strike(&mut self.s, sp); }
            self.clear_copper(sp);
            // GameEvent.LIGHTNING_STRIKE (mob/boss/vibration.rs)
            self.game_event(super::boss::vibration::Ge::LightningStrike, b.pos, None, None);
        }
        b.life -= 1;
        if b.life < 0 {
            if b.flashes == 0 { b.removed = true; }
            else if b.life < -b.rng.next_int_b(10) { b.flashes -= 1; b.life = 1; b.seed = b.rng.next_long(); self.bolt_fire(b, 0); }
        }
        if b.life >= 0 && !b.visual && !b.removed {
            let q = [b.pos[0] - 3.0, b.pos[1] - 3.0, b.pos[2] - 3.0, b.pos[0] + 3.0, b.pos[1] + 6.0 + 3.0, b.pos[2] + 3.0];
            let list: Vec<Liv> = self.entities_in(q, None).into_iter().filter(|l| l.alive).collect();
            for l in &list { self.thunder_hit(l, b.id); if !b.hit.contains(&l.id) { b.hit.push(l.id); } }
            // the item entities in the box: 5 damage destroys any of them (ItemEntity.hurt, health 5)
            for e in self.s.fl.items.iter_mut() {
                if e.n == 0 { continue; }
                let ib = [e.pos[0] - 0.125, e.pos[1], e.pos[2] - 0.125, e.pos[0] + 0.125, e.pos[1] + 0.25, e.pos[2] + 0.125];
                if super::meets(&ib, &q) { e.n = 0; }
            }
        }
    }
    /// LightningBolt.spawnFire(i).
    fn bolt_fire(&mut self, b: &mut Bolt, i: i32) {
        if b.visual || !self.rule("doFireTick") { return; }
        let bp = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
        let try_at = |srv: &mut Server, p: P, b: &mut Bolt| {
            let st = crate::fire::fire_state(&srv.s, p);
            if matches!(srv.name_at(p).as_str(), "air" | "cave_air" | "void_air") && crate::fire::can_survive(&srv.s, p, st) { crate::redstone::level_set(&mut srv.s, p, st, 3); b.fires += 1; }
        };
        try_at(self, bp, b);
        for _ in 0..i {
            let (x, y, z) = (b.rng.next_int_b(3) - 1, b.rng.next_int_b(3) - 1, b.rng.next_int_b(3) - 1);
            try_at(self, [bp[0] + x, bp[1] + y, bp[2] + z], b);
        }
    }
    /// LightningBolt.clearCopperOnLightningStrike: the struck copper (or the block the struck rod is fixed to) back to its first age, then
    /// nextInt(3) + 3 walks of nextInt(8) + 1 steps from it with the level's random.
    fn clear_copper(&mut self, p: P) {
        let st = crate::redstone::get(&self.s, p);
        let q = if self.s.d.block(st).name == "lightning_rod" {
            let f = crate::redstone::pr(&self.s.d, st, "facing");
            let o = match f { "up" => [0, -1, 0], "down" => [0, 1, 0], "north" => [0, 0, 1], "south" => [0, 0, -1], "west" => [1, 0, 0], _ => [-1, 0, 0] };
            [p[0] + o[0], p[1] + o[1], p[2] + o[2]]
        } else { p };
        let st2 = crate::redstone::get(&self.s, q);
        if weather::copper_age(&self.s.d.block(st2).name).is_none() { return; }
        if let Some(first) = weather::copper_with_age(&self.s, st2, 0) { crate::redstone::level_set(&mut self.s, q, first, 3); }
        let i = self.s.rt.random.next_int_b(3) + 3;
        for _ in 0..i {
            let k = self.s.rt.random.next_int_b(8) + 1;
            // randomWalkCleaningCopper from the copper cell (mutableBlockPos starts at the strike position, then set to it)
            let mut at = q;
            for _ in 0..k { match self.copper_step(at) { Some(n) => at = n, None => break } }
        }
    }
    /// LightningBolt.randomStepCleaningCopper: BlockPos.randomInCube(random, 10, pos, 1), the first copper block scraped one age.
    fn copper_step(&mut self, p: P) -> Option<P> {
        for _ in 0..10 {
            let r = &mut self.s.rt.random;
            let c = [p[0] - 1 + r.next_int_b(3), p[1] - 1 + r.next_int_b(3), p[2] - 1 + r.next_int_b(3)];
            let st = crate::redstone::get(&self.s, c);
            if let Some((_, a)) = weather::copper_age(&self.s.d.block(st).name) {
                if a > 0 { if let Some(prev) = weather::copper_with_age(&self.s, st, a - 1) { crate::redstone::level_set(&mut self.s, c, prev, 3); } }
                return Some(c);
            }
        }
        None
    }
    /// Entity.thunderHit and the kinds' own.
    fn thunder_hit(&mut self, l: &Liv, _bolt: i32) {
        let src = Src::env("lightning_bolt");
        if let Some(pi) = l.player { self.hurt(pi, 5.0, "lightning_bolt"); return; }   // the player's fire ticks: not modelled
        let Some(&i) = self.ents.ix.get(&l.id) else { return };
        let Some(mut m) = self.ents.mobs[i].take() else { return };
        match m.kind {
            Kind::Pig if self.difficulty != 0 => {
                let mut z = self.new_mob(Kind::ZombifiedPiglin, m.pos, m.yaw);
                z.pitch = m.pitch; z.pitch_o = m.pitch;
                z.equip[0] = Some(crate::serve::items::Item::new("golden_sword", 1)); z.dirty.equip = true;
                self.set_baby(&mut z, m.baby);
                z.persistent = true;
                self.add_mob(z);
                m.removed = true;
            }
            Kind::Villager if self.difficulty != 0 => {
                let mut w = self.new_mob(Kind::Witch, m.pos, m.yaw);
                w.pitch = m.pitch; w.pitch_o = m.pitch;
                let mut g = None;
                self.finalize_spawn(&mut w, "conversion", &mut g);
                w.persistent = true;
                self.add_mob(w);
                // Villager.releaseAllPois
                if let Some(mut br) = m.brain.take() {
                    for mm in [super::brain::Mem::Home, super::brain::Mem::JobSite, super::brain::Mem::PotentialJobSite, super::brain::Mem::MeetingPoint] { self.release_poi(&m, &mut br, mm); }
                    m.brain = Some(br);
                }
                m.removed = true;
            }
            // MushroomCow.thunderHit (the colour swap once per bolt): // UNIT pets (no mooshrooms yet)
            Kind::Mooshroom => {}
            // Turtle.thunderHit: Float.MAX_VALUE damage (its bowl is Turtle's death loot: // UNIT end-amphibians)
            Kind::Turtle => { self.mob_hurt(&mut m, f32::MAX, src); }
            k => {
                entity_thunder_fire(&mut m);
                self.mob_hurt(&mut m, 5.0, src);
                if k == Kind::Creeper { m.own.powered = true; m.dirty.own = true; }
            }
        }
        self.ents.mobs[i] = Some(m);
    }
    /// The bolts to the players that watch them (spawn_entity at the strike, entity_destroy when gone).
    pub fn track_bolts(&mut self) {
        let list: Vec<(i32, [f64; 3])> = self.ents.sky.bolts.iter().filter(|b| !b.removed).map(|b| (b.id, b.pos)).collect();
        for v in 0..self.players.len() {
            for &(id, pos) in &list {
                let (w, has) = (self.watches(v, pos, 16), self.players[v].tracking.contains(&id));
                if w && !has { self.spawn_object_to(v, id, "lightning_bolt", pos, [0.0; 3], 0.0, 0.0, 0); }
                else if !w && has { self.destroy_for(v, id); }
            }
        }
    }

    // ---- the skeleton trap ----
    /// SkeletonTrapGoal.canUse: Level.hasNearbyAlivePlayer(x, y, z, 10).
    pub fn skeleton_trap_can_use(&self, m: &Mob) -> bool {
        horse::hb_trap(m) && self.players.iter().any(|p| p.gm != 3 && !p.dead && p.hp > 0.0 && super::dist2(p.pos, m.pos) < 100.0)
    }
    /// SkeletonTrapGoal.tick.
    pub fn skeleton_trap_tick(&mut self, m: &mut Mob) {
        set_trap(m, false);
        horse::set_flag(m, horse::TAME, true);
        self.ageable_set_age(m, 0);
        self.add_bolt(m.pos, true, None);
        let sk = self.trap_skeleton(m.pos);
        let sid = sk.id;
        self.start_riding(sid, m.id, false);
        self.add_mob(sk);
        for _ in 0..3 {
            let mut h = self.new_mob(Kind::SkeletonHorse, m.pos, 0.0);
            let mut g = None;
            self.finalize_spawn(&mut h, "triggered", &mut g);
            h.pos = m.pos; h.old = m.pos;
            h.invul = 60; h.persistent = true;
            horse::set_flag(&mut h, horse::TAME, true);
            self.ageable_set_age(&mut h, 0);
            let sk2 = self.trap_skeleton(h.pos);
            self.start_riding(sk2.id, h.id, false);
            let (dx, dz) = (m.rng.triangle(0.0, 1.1485), m.rng.triangle(0.0, 1.1485));
            h.vel[0] += dx; h.vel[2] += dz; h.impulse = true;
            self.ents.ride.pending.push(sk2);
            self.add_mob(h);
        }
    }
    /// SkeletonTrapGoal.createSkeleton.
    fn trap_skeleton(&mut self, at: [f64; 3]) -> Mob {
        let mut sk = self.new_mob(Kind::Skeleton, at, 0.0);
        let mut g = None;
        self.finalize_spawn(&mut sk, "triggered", &mut g);
        sk.pos = at; sk.old = at;
        sk.invul = 60; sk.persistent = true;
        if sk.equip[5].is_none() { sk.equip[5] = Some(crate::serve::items::Item::new("iron_helmet", 1)); sk.dirty.equip = true; }
        for slot in [0usize, 5] {
            if let Some(mut it) = sk.equip[slot].take() {
                it.c.ench.clear();
                let (_, special) = self.local_difficulty();
                super::enchant::enchant_from_provider(&mut it, "mob_spawn_equipment", special, &mut sk.rng);
                sk.equip[slot] = Some(it); sk.dirty.equip = true;
            }
        }
        sk
    }
}

/// Entity.thunderHit's fire: remainingFireTicks + 1, and igniteForSeconds(8) when that made it 0.
pub fn entity_thunder_fire(m: &mut Mob) {
    m.fire += 1;
    if m.fire == 0 { m.fire = 160; }                                           // igniteForTicks(160): only when below
    m.dirty.flags = true;
}
/// SkeletonHorse.setTrap: the SkeletonTrapGoal (priority 1) comes and goes with the flag.
pub fn set_trap(m: &mut Mob, on: bool) {
    let was = horse::hb_trap(m);
    if let Some(h) = m.hb.as_mut() { h.trap = on; }
    if on && !was && !m.goals.list.iter().any(|w| matches!(w.g, super::goals::G::Horse(HG::SkeletonTrap))) { m.goals.add(1, super::goals::G::Horse(HG::SkeletonTrap)); }
}
