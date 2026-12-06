//! Raids of vanilla 1.21.1: Raids (the level's SavedData: nextAvailableID, tick, the raids by id; createOrExtendRaid from a raid omen at
//! the village POIs' average, getNearbyRaid within 96), Raid (the waves by difficulty and the bonus wave of raid omen level > 1, the
//! 300-tick pre-raid countdown with the spawn position search findRandomSpawnPos, spawnGroup with Raid.RaiderType's table and
//! getPotentialBonusSpawns on the raid's own random, the leader with the ominous banner, the ravagers' riders, joinRaid / addWaveMob /
//! removeFromRaid, updateRaiders, moveRaidCenterToNearbyVillageSection, victory (HERO_OF_THE_VILLAGE for 48000 ticks at omen level - 1),
//! loss, 600 celebration ticks, the 48000-tick timeout, the boss bar (ServerBossEvent: progress, name, players)), BadOmenMobEffect and
//! RaidOmenMobEffect (ServerPlayer.raidOmenPosition), the ominous bottle.
use super::super::super::effect::{Eff, Inst};
use super::super::{Kind, Mob, Server};
use crate::jrand::JRandom;
use crate::json::J;
use crate::poi::{Occupancy, PoiType};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum St { Ongoing, Victory, Loss, Stopped }
/// Raid.RaiderType: the kind and spawnsPerWaveBeforeBonus.
pub const RAIDER_TYPES: [(Kind, [i32; 8]); 5] = [
    (Kind::Vindicator, [0, 0, 2, 0, 1, 4, 2, 5]), (Kind::Evoker, [0, 0, 0, 0, 0, 1, 1, 2]), (Kind::Pillager, [0, 4, 3, 3, 4, 4, 4, 2]),
    (Kind::Witch, [0, 0, 0, 0, 3, 0, 0, 1]), (Kind::Ravager, [0, 0, 0, 1, 0, 1, 0, 2]),
];
/// Raid.getNumGroups.
pub fn num_groups(difficulty: usize) -> i32 { match difficulty { 1 => 3, 2 => 5, 3 => 7, _ => 0 } }
/// Mth.clamp(float) (a NaN stays NaN).
fn clampf(f: f32, a: f32, b: f32) -> f32 { if f < a { a } else { f.min(b).max(if f.is_nan() { f } else { f32::MIN }) } }

/// ServerBossEvent of a raid (red, NOTCHED_10).
#[derive(Clone, Debug, Default)]
pub struct Bar { pub progress: f32, pub name: String, pub players: Vec<i32>, pub visible: bool }
#[derive(Clone, Debug)]
pub struct Raid {
    pub id: i32, pub center: [i32; 3], pub started: bool, pub active: bool, pub ticks_active: i64, pub omen: i32, pub groups_spawned: i32,
    pub total_health: f32, pub cooldown: i32, pub post: i32, pub num_groups: i32, pub status: St, pub celebration: i32, pub wave_pos: Option<[i32; 3]>,
    /// groupRaiderMap (wave -> raiders, in joining order) and groupToLeaderMap; heroesOfTheVillage (players' entity ids).
    pub groups: BTreeMap<i32, Vec<i32>>, pub leaders: HashMap<i32, i32>, pub heroes: Vec<i32>,
    pub rng: JRandom, pub bar: Bar,
}
impl Raid {
    pub fn new(id: i32, center: [i32; 3], difficulty: usize, rng: JRandom) -> Raid {
        Raid { id, center, started: false, active: true, ticks_active: 0, omen: 0, groups_spawned: 0, total_health: 0.0, cooldown: 300, post: 0, num_groups: num_groups(difficulty),
            status: St::Ongoing, celebration: 0, wave_pos: None, groups: BTreeMap::new(), leaders: HashMap::new(), heroes: vec![], rng, bar: Bar { name: "event.minecraft.raid".into(), visible: true, ..Bar::default() } }
    }
    pub fn is_over(&self) -> bool { matches!(self.status, St::Victory | St::Loss) }
    pub fn alive(&self) -> i32 { self.groups.values().map(|v| v.len() as i32).sum() }
    pub fn is_between_waves(&self) -> bool { self.groups_spawned > 0 && self.alive() == 0 && self.cooldown > 0 }
    fn has_bonus_wave(&self) -> bool { self.omen > 1 }
    fn is_final_wave(&self) -> bool { self.groups_spawned == self.num_groups }
    pub fn has_more_waves(&self) -> bool { if self.has_bonus_wave() { !(self.groups_spawned > self.num_groups) } else { !self.is_final_wave() } }
    fn should_spawn_bonus_group(&self) -> bool { self.is_final_wave() && self.alive() == 0 && self.has_bonus_wave() }
    fn should_spawn_group(&self) -> bool { self.cooldown == 0 && (self.groups_spawned < self.num_groups || self.should_spawn_bonus_group()) && self.alive() == 0 }
    /// Raid.getEnchantOdds.
    pub fn enchant_odds(&self) -> f32 { match self.omen { 2 => 0.1, 3 => 0.25, 4 => 0.5, 5 => 0.75, _ => 0.0 } }
    fn uuid(&self) -> String { format!("{:032x}", 0x5A1D_0000_0000_0000_0000_0000_0000_0000u128 | self.id as u128) }
}
/// BlockPos.containing of a position.
fn pcell(p: [f64; 3]) -> [i32; 3] { [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32] }
/// Raid.getPotentialBonusSpawns on the raid's random.
fn bonus_spawns(k: Kind, r: &mut JRandom, i: i32, difficulty: usize, bonus: bool) -> i32 {
    let (easy, normal) = (difficulty == 1, difficulty == 2);
    let j = match k {
        Kind::Vindicator | Kind::Pillager => if easy { r.next_int_b(2) } else if normal { 1 } else { 2 },
        Kind::Witch => { if easy || i <= 2 || i == 4 { return 0; } 1 }
        Kind::Ravager => if !easy && bonus { 1 } else { 0 },
        _ => return 0,
    };
    if j > 0 { r.next_int_b(j + 1) } else { 0 }
}

impl Server {
    fn rule_off(&self, k: &str) -> bool { self.rules.get(k).map_or(false, |v| v == "true") }
    /// ServerLevel.getRaidAt: Raids.getNearbyRaid(pos, 9216): the active raid whose centre is nearest under that squared distance.
    pub fn raid_at(&self, p: [i32; 3]) -> Option<i32> {
        let mut best = None; let mut d = 9216.0;
        for r in self.ents.ill.raids.values() { let e = crate::poi::dist_sqr(r.center, p); if r.active && e < d { best = Some(r.id); d = e; } }
        best
    }
    /// Raids.canJoinRaid.
    pub fn can_join_raid(&self, m: &Mob, _rid: i32) -> bool { m.alive() && m.ill.as_ref().map_or(false, |i| i.can_join) && m.no_action <= 2400 }
    /// Raids.tick once per game tick (at the first of the level steps that reach it).
    pub fn raids_tick_once(&mut self) { if self.ents.ill.ticked == self.now { return; } self.ents.ill.ticked = self.now; self.raids_tick(); }
    /// Raids.tick (in ServerLevel.tick before the chunk source): disableRaids stops every raid, stopped ones leave, the rest tick.
    pub fn raids_tick(&mut self) {
        self.ents.ill.tick += 1;
        let ids: Vec<i32> = self.ents.ill.raids.keys().copied().collect();
        for id in ids {
            let Some(mut r) = self.ents.ill.raids.remove(&id) else { continue };
            if self.rule_off("disableRaids") { self.raid_stop(&mut r); }
            if r.status == St::Stopped { continue; }
            self.raid_tick(&mut r);
            self.ents.ill.raids.insert(id, r);
        }
    }
    fn raid_stop(&mut self, r: &mut Raid) { r.active = false; for p in std::mem::take(&mut r.bar.players) { self.bar_packet(r, p, 1); } r.status = St::Stopped; }
    /// Raid.tick.
    fn raid_tick(&mut self, r: &mut Raid) {
        if r.status == St::Stopped { return; }
        if r.status == St::Ongoing {
            let was = r.active;
            r.active = self.s.blk(r.center[0], r.center[1], r.center[2]).is_some();
            if self.difficulty == 0 { self.raid_stop(r); return; }
            if was != r.active { self.bar_visible(r, r.active); }
            if !r.active { return; }
            if !self.s.rt.poi.is_village(r.center) { self.move_center_to_village(r); }
            if !self.s.rt.poi.is_village(r.center) { if r.groups_spawned > 0 { r.status = St::Loss; } else { self.raid_stop(r); } }
            r.ticks_active += 1;
            if r.ticks_active >= 48000 { self.raid_stop(r); return; }
            let i = r.alive();
            if i == 0 && r.has_more_waves() {
                if r.cooldown <= 0 {
                    if r.cooldown == 0 && r.groups_spawned > 0 { r.cooldown = 300; self.bar_name(r, "event.minecraft.raid".into()); return; }
                } else {
                    let bl2 = r.wave_pos.is_some();
                    let bl3 = !bl2 && r.cooldown % 5 == 0;
                    if bl3 {
                        let j = if r.cooldown < 100 { 1 } else { 0 };
                        r.wave_pos = (0..3).find_map(|_| self.find_random_spawn_pos(r, j, 1));
                    }
                    if r.cooldown == 300 || r.cooldown % 20 == 0 { self.raid_update_players(r); }
                    r.cooldown -= 1;
                    let p = clampf((300 - r.cooldown) as f32 / 300.0, 0.0, 1.0);
                    self.bar_progress(r, p);
                }
            }
            if r.ticks_active % 20 == 0 {
                self.raid_update_players(r);
                self.update_raiders(r);
                let n = if i > 0 && i <= 2 { format!("event.minecraft.raid - {}", i) } else { "event.minecraft.raid".into() };
                self.bar_name(r, n);
            }
            let mut horn = false; let mut k = 0;
            while r.should_spawn_group() {
                let p = match r.wave_pos { Some(p) => Some(p), None => self.find_random_spawn_pos(r, k, 20) };
                match p {
                    Some(p) => { r.started = true; self.spawn_group(r, p); if !horn { self.raid_horn(r, p); horn = true; } }
                    None => k += 1,
                }
                if k > 3 { self.raid_stop(r); break; }
            }
            if r.started && !r.has_more_waves() && i == 0 {
                if r.post < 40 { r.post += 1; } else {
                    r.status = St::Victory;
                    for h in r.heroes.clone() {
                        let Some(pi) = self.players.iter().position(|p| p.eid == h) else { continue };
                        if self.players[pi].gm == 3 || self.players[pi].dead { continue; }
                        self.player_add_effect(pi, Inst::full(Eff::HeroOfTheVillage, 48000, r.omen - 1, false, false, true));
                    }
                }
            }
        } else if r.is_over() {
            r.celebration += 1;
            if r.celebration >= 600 { self.raid_stop(r); return; }
            if r.celebration % 20 == 0 {
                self.raid_update_players(r);
                self.bar_visible(r, true);
                if r.status == St::Victory { self.bar_progress(r, 0.0); self.bar_name(r, "event.minecraft.raid.victory.full".into()); } else { self.bar_name(r, "event.minecraft.raid.defeat.full".into()); }
            }
        }
    }
    /// Raid.moveRaidCenterToNearbyVillageSection: the village section of the 5 x 5 x 5 around the centre's nearest to it (the first of equals).
    fn move_center_to_village(&mut self, r: &mut Raid) {
        let s = crate::poi::section_of(r.center);
        let mut best: Option<(f64, [i32; 3])> = None;
        for dz in -2..=2 { for dy in -2..=2 { for dx in -2..=2 {
            let q = (s.0 + dx, s.1 + dy, s.2 + dz);
            if !self.s.rt.poi.is_village_section(q) { continue; }
            let c = [q.0 * 16 + 8, q.1 * 16 + 8, q.2 * 16 + 8];
            let d = crate::poi::dist_sqr(c, r.center);
            if best.map_or(true, |b| d < b.0) { best = Some((d, c)); }
        } } }
        if let Some((_, c)) = best { r.center = c; }
    }
    /// Raid.findRandomSpawnPos(i, j): j tries on the level's random at 32 x k from the centre (k = 2, or 2 - i), on the WORLD_SURFACE
    /// height, outside the village unless i >= 2, the chunks around loaded, a ravager's ON_GROUND placement or snow below and air.
    pub fn find_random_spawn_pos(&mut self, r: &Raid, i: i32, j: i32) -> Option<[i32; 3]> {
        let k = if i == 0 { 2 } else { 2 - i };
        for _ in 0..j {
            let f = self.s.rt.random.next_float() * (std::f32::consts::PI * 2.0);
            let m = r.center[0] + (crate::jrand::mth_cos(f) * 32.0 * k as f32).floor() as i32 + self.s.rt.random.next_int_b(5);
            let n = r.center[2] + (crate::jrand::mth_sin(f) * 32.0 * k as f32).floor() as i32 + self.s.rt.random.next_int_b(5);
            if self.s.blk(m, 0, n).is_none() { continue; }
            let o = self.surface(m, n) + 1;
            let p = [m, o, n];
            if self.s.rt.poi.is_village(p) && i < 2 { continue; }
            let loaded = [(-10, -10), (10, -10), (-10, 10), (10, 10)].iter().all(|(a, b)| self.s.blk(m + a, 0, n + b).is_some());
            if loaded && (super::super::spawn::placement_ok(self, Kind::Ravager, p) || (self.s.name(m, o - 1, n) == "snow" && self.bf(p).air)) { return Some(p); }
        }
        None
    }
    /// Raid.spawnGroup.
    fn spawn_group(&mut self, r: &mut Raid, p: [i32; 3]) {
        let mut bl = false;
        let i = r.groups_spawned + 1;
        r.total_health = 0.0;
        let bonus = r.should_spawn_bonus_group();
        for (kind, table) in RAIDER_TYPES {
            let j = (if bonus { table[r.num_groups.clamp(0, 7) as usize] } else { table[i.clamp(0, 7) as usize] }) + bonus_spawns(kind, &mut r.rng, i, self.difficulty, bonus);
            let mut k = 0;
            for _ in 0..j {
                let mut m = self.new_mob(kind, [0.0; 3], 0.0);
                if !bl && super::can_be_leader(kind) {
                    if let Some(x) = m.ill.as_mut() { x.patrol_leader = true; x.patrolling = true; }
                    Self::set_leader(r, i, &mut m);
                    bl = true;
                }
                let vid = self.join_raid_in(r, i, m, p);
                if kind == Kind::Ravager {
                    let rider = if i == num_groups(2) { Some(Kind::Pillager) } else if i >= num_groups(3) { Some(if k == 0 { Kind::Evoker } else { Kind::Vindicator }) } else { None };
                    k += 1;
                    if let Some(rk) = rider {
                        let m2 = self.new_mob(rk, [0.0; 3], 0.0);
                        let rid = self.join_raid_in(r, i, m2, p);
                        if let Some(o) = self.ents.get_mut(rid) { o.pos = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5]; o.old = o.pos; o.yaw = 0.0; o.pitch = 0.0; }
                        if self.start_riding(rid, vid, false) { self.position_rider(vid, rid); }
                    }
                }
            }
        }
        r.wave_pos = None;
        r.groups_spawned += 1;
        self.raid_update_bossbar(r, None);
    }
    /// Raid.setLeader: groupToLeaderMap, the banner on the head with drop chance 2.
    fn set_leader(r: &mut Raid, wave: i32, m: &mut Mob) { r.leaders.insert(wave, m.id); m.equip[5] = Some(super::ominous_banner()); m.drop_chance[5] = 2.0; m.dirty.equip = true; }
    /// Raid.joinRaid of a new raider at the wave's spawn: (x + 0.5, y + 1, z + 0.5), finalizeSpawn(EVENT), applyRaidBuffs, on the ground,
    /// into the level. Its id.
    fn join_raid_in(&mut self, r: &mut Raid, wave: i32, mut m: Mob, p: [i32; 3]) -> i32 {
        Self::add_wave_mob(r, wave, m.id, m.hp);
        if let Some(x) = m.ill.as_mut() { x.raid = Some(r.id); x.wave = wave; x.can_join = true; x.outside = 0; }
        m.pos = [p[0] as f64 + 0.5, p[1] as f64 + 1.0, p[2] as f64 + 0.5]; m.old = m.pos;
        let mut g = None;
        self.finalize_spawn(&mut m, "event", &mut g);
        self.apply_raid_buffs(r, &mut m, wave);
        m.ground = true;
        let id = self.add_mob(m);
        self.raid_update_bossbar(r, None);
        id
    }
    /// Raid.joinRaid for a raider already in the level (Raider.aiStep, PathfindToRaidGoal's recruits).
    pub fn join_raid(&mut self, rid: i32, wave: i32, m: &mut Mob, _p: Option<[i32; 3]>, _existing: bool) {
        let Some(mut r) = self.ents.ill.raids.remove(&rid) else { return };
        Self::add_wave_mob(&mut r, wave, m.id, m.hp);
        if let Some(x) = m.ill.as_mut() { x.raid = Some(rid); x.wave = wave; x.can_join = true; x.outside = 0; }
        self.raid_update_bossbar(&mut r, Some((m.id, m.hp)));
        self.ents.ill.raids.insert(rid, r);
    }
    /// Raid.addWaveMob(i, raider, true): into the wave's set, its health to the total.
    fn add_wave_mob(r: &mut Raid, wave: i32, id: i32, hp: f32) {
        let v = r.groups.entry(wave).or_default();
        if !v.contains(&id) { v.push(id); }
        r.total_health += hp;
    }
    /// Raider.applyRaidBuffs: Pillager's enchanted crossbow after wave 3 (quick charge I, II after wave 5), Vindicator's iron axe (sharpness I, II after wave 5) on the enchant odds roll.
    fn apply_raid_buffs(&mut self, r: &Raid, m: &mut Mob, wave: i32) {
        match m.kind {
            Kind::Pillager => if m.rng.next_float() <= r.enchant_odds() {
                let key = if wave > num_groups(2) { Some("raid/pillager_post_wave_5") } else if wave > num_groups(1) { Some("raid/pillager_post_wave_3") } else { None };
                if let Some(k) = key { let mut it = super::Item::new("crossbow", 1); super::super::enchant::enchant_from_provider(&mut it, k, 0.0, &mut m.rng); m.equip[0] = Some(it); m.dirty.equip = true; }
            },
            Kind::Vindicator => {
                let mut it = super::Item::new("iron_axe", 1);
                if m.rng.next_float() <= r.enchant_odds() { let k = if wave > num_groups(2) { "raid/vindicator_post_wave_5" } else { "raid/vindicator" }; super::super::enchant::enchant_from_provider(&mut it, k, 0.0, &mut m.rng); }
                m.equip[0] = Some(it); m.dirty.equip = true;
            }
            _ => {}
        }
    }
    /// Raid.removeFromRaid(raider, bl).
    pub fn remove_from_raid(&mut self, rid: i32, m: &mut Mob, bl: bool) {
        let wave = m.ill.as_ref().map_or(0, |i| i.wave);
        let Some(mut r) = self.ents.ill.raids.remove(&rid) else { if let Some(i) = m.ill.as_mut() { i.raid = None; } return };
        let removed = r.groups.get_mut(&wave).map_or(false, |v| { let n = v.len(); v.retain(|x| *x != m.id); v.len() != n });
        if removed {
            if bl { r.total_health -= m.hp; }
            if let Some(i) = m.ill.as_mut() { i.raid = None; }
            self.raid_update_bossbar(&mut r, Some((m.id, 0.0)));
        }
        self.ents.ill.raids.insert(rid, r);
    }
    /// Raid.updateRaiders: raiders gone, far (12544) or idle outside the village for 30 checks leave the raid.
    fn update_raiders(&mut self, r: &mut Raid) {
        let mut out = vec![];
        for v in r.groups.values() { for &id in v {
            let Some(o) = self.ents.get(id) else { out.push(id); continue };
            if o.removed || crate::poi::dist_sqr(r.center, o.cell()) >= 12544.0 { out.push(id); continue; }
            if o.tick_count > 600 {
                let (c, idle) = (o.cell(), o.no_action > 2400);
                if !self.s.rt.poi.is_village(c) && idle { if let Some(x) = self.ents.get_mut(id).and_then(|o| o.ill.as_mut()) { x.outside += 1; } }
                if self.ents.get(id).and_then(|o| o.ill.as_ref()).map_or(0, |x| x.outside) >= 30 { out.push(id); }
            }
        } }
        for id in out {
            let mut found = false;
            for v in r.groups.values_mut() { let n = v.len(); v.retain(|x| *x != id); found |= v.len() != n; }
            if !found { continue; }
            let hp = self.ents.get(id).map_or(0.0, |o| o.hp);
            r.total_health -= hp;
            if let Some(x) = self.ents.get_mut(id).and_then(|o| o.ill.as_mut()) { x.raid = None; }
            self.raid_update_bossbar(r, None);
        }
    }
    /// Raid.updateBossbar: the living raiders' health over the total (`over`: the raider being ticked, out of the list, and its health).
    fn raid_update_bossbar(&mut self, r: &mut Raid, over: Option<(i32, f32)>) {
        let mut f = 0.0f32;
        for v in r.groups.values() { for &id in v { f += match over { Some((o, hp)) if o == id => hp, _ => self.ents.get(id).map_or(0.0, |m| m.hp) }; } }
        let p = clampf(f / r.total_health, 0.0, 1.0);
        self.bar_progress(r, p);
    }
    pub fn raid_bossbar_health(&mut self, rid: i32, over: Option<(i32, f32)>) {
        let Some(mut r) = self.ents.ill.raids.remove(&rid) else { return };
        self.raid_update_bossbar(&mut r, over);
        self.ents.ill.raids.insert(rid, r);
    }
    /// Raid.updatePlayers: the living players whose raid is this one see the bar.
    fn raid_update_players(&mut self, r: &mut Raid) {
        let now: Vec<i32> = (0..self.players.len()).filter(|&pi| !self.players[pi].dead && self.raid_at(pcell(self.players[pi].pos)) == Some(r.id)).map(|pi| self.players[pi].eid).collect();
        for p in &now { if !r.bar.players.contains(p) { r.bar.players.push(*p); if r.bar.visible { self.bar_packet(r, *p, 0); } } }
        for p in r.bar.players.clone() { if !now.contains(&p) { r.bar.players.retain(|x| *x != p); if r.bar.visible { self.bar_packet(r, p, 1); } } }
    }
    fn bar_progress(&mut self, r: &mut Raid, p: f32) { if p.to_bits() != r.bar.progress.to_bits() { r.bar.progress = p; if r.bar.visible { for e in r.bar.players.clone() { self.bar_packet(r, e, 2); } } } }
    fn bar_name(&mut self, r: &mut Raid, n: String) { if n != r.bar.name { r.bar.name = n; if r.bar.visible { for e in r.bar.players.clone() { self.bar_packet(r, e, 3); } } } }
    fn bar_visible(&mut self, r: &mut Raid, v: bool) { if v != r.bar.visible { r.bar.visible = v; for e in r.bar.players.clone() { self.bar_packet(r, e, if v { 0 } else { 1 }); } } }
    /// ClientboundBossEventPacket (0 add, 1 remove, 2 progress, 3 name) to one player.
    fn bar_packet(&mut self, r: &Raid, eid: i32, action: i32) {
        let Some(pi) = self.players.iter().position(|p| p.eid == eid) else { return };
        let title = match r.bar.name.split_once(" - ") {
            Some((a, n)) => J::o(vec![("translate", J::st(a)), ("extra", J::Arr(vec![J::o(vec![("text", J::st(" - "))]), J::o(vec![("translate", J::st("event.minecraft.raid.raiders_remaining")), ("with", J::Arr(vec![J::st(n)]))])]))]),
            None => J::o(vec![("translate", J::st(&r.bar.name))]),
        };
        let mut f = vec![("entityUUID", J::st(&r.uuid())), ("action", J::n(action))];
        match action { 0 => { f.push(("title", title)); f.push(("health", J::n(r.bar.progress as f64))); f.push(("color", J::n(2.0))); f.push(("dividers", J::n(2.0))); f.push(("flags", J::n(0.0))); }
            2 => f.push(("health", J::n(r.bar.progress as f64))), 3 => f.push(("title", title)), _ => {} }
        self.send(pi, "boss_bar", J::o(f));
    }
    /// Raid.playSound: the raid horn (its seed from the raid's random) 13 blocks towards the spawn to players within 64 or on the bar.
    fn raid_horn(&mut self, r: &mut Raid, p: [i32; 3]) {
        let seed = r.rng.next_long();
        let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
        for pi in 0..self.players.len() {
            let v = self.players[pi].pos;
            let d = ((c[0] - v[0]).powi(2) + (c[2] - v[2]).powi(2)).sqrt();
            let (e, g) = (v[0] + 13.0 / d * (c[0] - v[0]), v[2] + 13.0 / d * (c[2] - v[2]));
            if d <= 64.0 || r.bar.players.contains(&self.players[pi].eid) {
                self.send(pi, "sound_effect", J::o(vec![("sound", J::st("event.raid.horn")), ("soundCategory", J::n(6.0)), ("x", J::n(e)), ("y", J::n(v[1])), ("z", J::n(g)), ("volume", J::n(64.0)), ("pitch", J::n(1.0)), ("seed", J::n(seed as f64))]));
            }
        }
    }
    /// PathfindToRaidGoal.recruitNearby: the raiders within 16 not in an active raid that may join it.
    pub fn recruit_nearby(&mut self, m: &Mob, rid: i32) {
        if !self.ents.ill.raids.get(&rid).map_or(false, |r| r.active) { return; }
        let b = m.bb();
        let near = self.entities_in([b[0] - 16.0, b[1] - 16.0, b[2] - 16.0, b[3] + 16.0, b[4] + 16.0, b[5] + 16.0], Some(m.id));
        let wave = self.ents.ill.raids.get(&rid).map_or(0, |r| r.groups_spawned);
        for l in near {
            if !l.kind.map_or(false, super::raider) { continue; }
            let Some(&i) = self.ents.ix.get(&l.id) else { continue };
            let Some(mut o) = self.ents.mobs[i].take() else { continue };
            let in_active = o.ill.as_ref().and_then(|x| x.raid).map_or(false, |r| self.ents.ill.raids.get(&r).map_or(false, |r| r.active));
            if !in_active && self.can_join_raid(&o, rid) { self.join_raid(rid, wave, &mut o, None, true); }
            self.ents.mobs[i] = Some(o);
        }
    }
    /// The ominous banners lying in a box (Raider.ALLOWED_ITEMS: no pickup delay, alive): (item entity, position) in list order.
    pub fn banner_items(&self, b: [f64; 6]) -> Vec<(u32, [f64; 3])> {
        let banner = super::ominous_banner();
        self.s.fl.items.iter().filter(|e| e.n > 0 && e.delay == 0 && e.pos[0] >= b[0] && e.pos[0] <= b[3] && e.pos[1] >= b[1] && e.pos[1] <= b[4] && e.pos[2] >= b[2] && e.pos[2] <= b[5])
            .filter(|e| self.ent_items.get(&e.id).map_or(false, |i| i.same(&banner))).map(|e| (e.id, e.pos)).collect()
    }
    /// Raider.pickUpItem of the ominous banner in an active raid without a leader for the wave: the old head item may drop, the banner
    /// goes on the head, the item entity goes (take_entity), the raider leads the wave.
    pub fn raider_pick_up_banner(&mut self, m: &mut Mob, item: u32) {
        let Some(rid) = m.ill.as_ref().and_then(|i| i.raid).filter(|r| self.ents.ill.raids.get(r).map_or(false, |r| r.active)) else { return };
        let wave = m.ill.as_ref().map_or(0, |i| i.wave);
        if self.ents.ill.raids.get(&rid).map_or(true, |r| r.leaders.contains_key(&wave)) { return; }
        if let Some(h) = m.equip[5].clone() { if (m.rng.next_float() - 0.1).max(0.0) < m.drop_chance[5] { self.spawn_at_item(m, h, 0.0); } }
        let Some(e) = self.s.fl.items.iter_mut().find(|e| e.id == item) else { return };
        let n = e.n; e.n = 0;
        self.ents.ill.takes.push((item, m.id, n as i32));
        m.equip[5] = Some(super::ominous_banner()); m.dirty.equip = true;
        if let Some(r) = self.ents.ill.raids.get_mut(&rid) { Self::set_leader(r, wave, m); }
        if let Some(i) = m.ill.as_mut() { i.patrol_leader = true; i.patrolling = true; }
    }
    /// Raids.createOrExtendRaid: the occupied village POIs within 64 give the centre (their average), the raid there or a new one, the
    /// player's raid omen absorbed while the raid has not started or is under level 5.
    pub fn create_or_extend_raid(&mut self, pi: usize, pos: [i32; 3]) -> Option<i32> {
        if self.players[pi].gm == 3 || self.rule_off("disableRaids") { return None; }
        let list: Vec<[i32; 3]> = self.s.rt.poi.get_in_range(&PoiType::is_village, pos, 64, Occupancy::IsOccupied).map(|r| r.pos()).collect();
        let c = if list.is_empty() { pos } else {
            let n = list.len() as f64;
            let s = list.iter().fold([0.0f64; 3], |a, p| [a[0] + p[0] as f64, a[1] + p[1] as f64, a[2] + p[2] as f64]);
            [(s[0] * (1.0 / n)).floor() as i32, (s[1] * (1.0 / n)).floor() as i32, (s[2] * (1.0 / n)).floor() as i32]
        };
        let rid = match self.raid_at(c) { Some(r) => r, None => {
            self.ents.ill.next_id += 1;
            let id = self.ents.ill.next_id;
            let rng = self.ents.rng();
            self.ents.ill.raids.insert(id, Raid::new(id, c, self.difficulty, rng));
            id
        } };
        let amp = self.players[pi].fx.get(Eff::RaidOmen).map(|i| i.amp);
        if let Some(r) = self.ents.ill.raids.get_mut(&rid) {
            if !r.started || r.omen < 5 { if let Some(a) = amp { r.omen = (r.omen + a + 1).clamp(0, 5); } }
        }
        Some(rid)
    }
    /// BadOmenMobEffect.applyEffectTick on a player: in a village (not Peaceful) without a raid at its top level, raid omen for 600 ticks
    /// at the same amplifier and the raid omen position; the bad omen ends (false).
    pub fn bad_omen_tick(&mut self, pi: usize, amp: i32) -> bool {
        if self.players[pi].gm == 3 || self.difficulty == 0 { return true; }
        let c = pcell(self.players[pi].pos);
        if !self.s.rt.poi.is_village(c) { return true; }
        if self.raid_at(c).and_then(|r| self.ents.ill.raids.get(&r)).map_or(true, |r| r.omen < 5) {
            self.player_add_effect(pi, Inst::new(Eff::RaidOmen, 600, amp));
            let eid = self.players[pi].eid;
            self.ents.ill.omen_pos.insert(eid, c);
            return false;
        }
        true
    }
    /// RaidOmenMobEffect.applyEffectTick (its last tick): the raid at the raid omen position, the position cleared; the effect ends.
    pub fn raid_omen_tick(&mut self, pi: usize) -> bool {
        if self.players[pi].gm == 3 { return true; }
        let eid = self.players[pi].eid;
        let Some(p) = self.ents.ill.omen_pos.get(&eid).copied() else { return true };
        self.create_or_extend_raid(pi, p);
        self.ents.ill.omen_pos.remove(&eid);
        false
    }
    /// OminousBottleItem.use: drunk like a potion (32 ticks).
    pub fn use_ominous(&mut self, pi: usize, slot: usize, it: &super::Item) -> bool {
        if it.id != "ominous_bottle" { return false; }
        self.players[pi].using = Some((slot, 32));
        true
    }
    /// OminousBottleItem.finishUsingItem: bad omen for 120000 ticks at the bottle's amplifier (hidden particles), one bottle used.
    pub fn finish_ominous(&mut self, pi: usize, slot: usize, it: &super::Item) -> bool {
        if it.id != "ominous_bottle" { return false; }
        let eid = self.players[pi].eid;
        self.send(pi, "entity_status", J::o(vec![("entityId", J::n(eid)), ("entityStatus", J::n(9))]));
        let amp = it.c.extra.iter().find(|e| e.0 == "ominous_bottle_amplifier").and_then(|e| e.1.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<i32>().ok()).unwrap_or(0);
        self.player_add_effect(pi, Inst::full(Eff::BadOmen, 120000, amp, false, false, true));
        if !self.players[pi].creative() { self.players[pi].inv[slot] = if it.n > 1 { Some(it.with(it.n - 1)) } else { None }; }
        true
    }
}

impl Server {
    /// Raids.load (data/raids.dat's `data`): NextAvailableID, Tick and each Raid(level, tag): Id, Started, Active, TicksActive, BadOmenLevel
    /// (the raid omen level), GroupsSpawned, PreRaidTicks, PostRaidTicks, TotalHealth, NumGroups, Status, the centre CX / CY / CZ. The heroes
    /// (player UUIDs) are left out: the server's players have no saved UUIDs.
    pub fn load_raids(&mut self, root: &crate::nbt::N) {
        let t = root.get("data").unwrap_or(root);
        let i = |t: &crate::nbt::N, k: &str| t.get(k).map_or(0, |v| v.int());
        self.ents.ill.next_id = i(t, "NextAvailableID") as i32;
        self.ents.ill.tick = i(t, "Tick");
        for c in t.get("Raids").map_or(&[][..], |l| l.list()) {
            let id = i(c, "Id") as i32;
            let mut r = Raid::new(id, [i(c, "CX") as i32, i(c, "CY") as i32, i(c, "CZ") as i32], self.difficulty, self.ents.rng());
            r.started = i(c, "Started") != 0; r.active = i(c, "Active") != 0; r.ticks_active = i(c, "TicksActive");
            r.omen = i(c, "BadOmenLevel") as i32; r.groups_spawned = i(c, "GroupsSpawned") as i32; r.cooldown = i(c, "PreRaidTicks") as i32;
            r.post = i(c, "PostRaidTicks") as i32; r.num_groups = i(c, "NumGroups") as i32;
            r.total_health = match c.get("TotalHealth") { Some(crate::nbt::N::Float(f)) => *f, Some(crate::nbt::N::Double(f)) => *f as f32, _ => 0.0 };
            r.status = match c.get("Status").map_or("", |s| s.str()) { "victory" => St::Victory, "loss" => St::Loss, "stopped" => St::Stopped, _ => St::Ongoing };
            self.ents.ill.raids.insert(id, r);
        }
    }
    /// The family's readAdditionalSaveData: PatrollingMonster (patrol_target, PatrolLeader, Patrolling), Raider (Wave, CanJoinRaid, RaidId:
    /// back into its raid's wave, the leader again), Vindicator (Johnny), Vex (BoundX / Y / Z, LifeTicks), Ravager (AttackTick, StunTick,
    /// RoarTick).
    pub fn read_illager(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let i = |k: &str| t.get(k).map(|v| v.int());
        let b = |k: &str| i(k).map_or(false, |v| v != 0);
        let kind = m.kind;
        let Some(x) = m.ill.as_mut() else { return };
        if super::raider(kind) {
            if let Some(crate::nbt::N::Ints(v)) = t.get("patrol_target") { if v.len() == 3 { x.patrol_target = Some([v[0], v[1], v[2]]); } }
            x.patrol_leader = b("PatrolLeader"); x.patrolling = b("Patrolling");
            x.wave = i("Wave").unwrap_or(0) as i32; x.can_join = b("CanJoinRaid");
        }
        match kind {
            Kind::Vindicator => if let Some(v) = i("Johnny") { x.johnny = v != 0; },
            Kind::Vex => {
                if let (Some(a), Some(c), Some(d)) = (i("BoundX"), i("BoundY"), i("BoundZ")) { x.bound = Some([a as i32, c as i32, d as i32]); }
                if let Some(l) = i("LifeTicks") { x.life = Some(l as i32); }
                x.no_grav = b("NoGravity");
            }
            Kind::Ravager => { x.attack_tick = i("AttackTick").unwrap_or(0) as i32; x.stun = i("StunTick").unwrap_or(0) as i32; x.roar = i("RoarTick").unwrap_or(0) as i32; }
            _ => {}
        }
        let (wave, leader) = (x.wave, x.patrol_leader);
        if !super::raider(kind) { return; }
        let Some(rid) = i("RaidId").map(|v| v as i32) else { return };
        let Some(r) = self.ents.ill.raids.get_mut(&rid) else { return };
        // Raid.addWaveMob(wave, raider, false): no health added
        let v = r.groups.entry(wave).or_default(); if !v.contains(&m.id) { v.push(m.id); }
        if leader { r.leaders.insert(wave, m.id); m.equip[5] = Some(super::ominous_banner()); m.drop_chance[5] = 2.0; }
        if let Some(x) = m.ill.as_mut() { x.raid = Some(rid); }
    }
}
