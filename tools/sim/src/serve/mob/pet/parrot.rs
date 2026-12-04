//! Parrot (vanilla 1.21.1): registerGoals, the variant (Util.getRandom of the five from the level's random), taming with seeds (1 in 10),
//! the cookie (Poison 900 and a player attack of Float.MAX_VALUE), sitting, LandOnOwnersShoulderGoal (ShoulderRidingEntity.rideCooldownCounter
//! over 100, Player.setEntityOnShoulder: left then right, on the ground and out of water; the parrot leaves the level and lives in the
//! player's shoulder data, Store.shoulders), Player.removeEntitiesOnShoulder (hurt, falling more than 0.5, in water: respawnEntityOnShoulder
//! 0.7 above once 20 ticks passed), FollowMobGoal(1, 3, 7), aiStep's jukebox and imitateNearbyMobs draws (1 in 400, then 1 in 2, a mob of
//! the sound map within 20, the pitch), calculateFlapping (the fall slowed to 0.6), FlyingMoveControl(10, false) with Entity.noGravity.
//! Differences: FlyingPathNavigation / FlyNodeEvaluator and the wander goal's HoverRandomPos / tree search are not modelled: the parrot
//! paths with the ground navigation and picks its wander position like WaterAvoidingRandomStrollGoal; the shoulder data is not sent to the
//! clients (// UNIT tracking); the jukebox's setRecordPlayingNearby has no caller (// UNIT jukebox: pet_record_playing).
use super::super::goals::{set_look_at, G};
use super::super::{Kind, Mob, Server};
use super::{follow, is_tame, look, owner, panic, pv, set_ordered_to_sit, st, GP};

pub const VARIANTS: [&str; 5] = ["red_blue", "blue", "green", "yellow_blue", "gray"];
/// ItemTags.PARROT_FOOD.
pub fn is_seed(id: &str) -> bool { matches!(id, "wheat_seeds" | "melon_seeds" | "pumpkin_seeds" | "beetroot_seeds" | "torchflower_seeds" | "pitcher_pod") }
/// Parrot.MOB_SOUND_MAP's keys (the mobs a parrot imitates).
pub fn imitated(k: Kind) -> bool {
    matches!(k, Kind::Blaze | Kind::Bogged | Kind::Breeze | Kind::CaveSpider | Kind::Creeper | Kind::Drowned | Kind::ElderGuardian | Kind::EnderDragon | Kind::Endermite
        | Kind::Evoker | Kind::Ghast | Kind::Guardian | Kind::Hoglin | Kind::Husk | Kind::Illusioner | Kind::MagmaCube | Kind::Phantom | Kind::Piglin | Kind::PiglinBrute
        | Kind::Pillager | Kind::Ravager | Kind::Shulker | Kind::Silverfish | Kind::Skeleton | Kind::Slime | Kind::Spider | Kind::Stray | Kind::Vex | Kind::Vindicator
        | Kind::Warden | Kind::Witch | Kind::Wither | Kind::WitherSkeleton | Kind::Zoglin | Kind::Zombie | Kind::ZombieVillager)
}

/// Parrot.registerGoals and the constructor's maluses (FlyingMoveControl, DANGER_FIRE, DAMAGE_FIRE, COCOA -1).
pub fn register(_srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    let g = &mut m.goals;
    g.add(0, G::Pet(panic(1.25, false)));
    g.add(0, G::Float);
    g.add(1, look(8.0));
    g.add(2, G::Pet(GP::Sit));
    g.add(2, G::Pet(follow(1.0, 5.0, 1.0)));
    g.add(2, G::Pet(GP::ParrotWander { speed: 1.0, want: [0.0; 3] }));
    g.add(3, G::Pet(GP::Shoulder { riding: false }));
    g.add(3, G::Pet(GP::FollowMob { following: None, recalc: 0 }));
    for t in [Pt::DangerFire, Pt::DamageFire, Pt::Cocoa] { m.malus[t as usize] = Some(-1.0); }
}
/// Parrot.calculateFlapping (the server's part: the fall slowed while in the air).
pub fn calculate_flapping(m: &mut Mob) {
    let g = m.ground;
    let p = st(m);
    p.flap_speed += if !g { 4.0 } else { -1.0 } * 0.3;
    p.flap_speed = p.flap_speed.clamp(0.0, 1.0);
    if !g && p.flapping < 1.0 { p.flapping = 1.0; }
    p.flapping *= 0.9;
    p.flap += p.flapping * 2.0;
    if !g && m.vel[1] < 0.0 { m.vel[1] *= 0.6; }
}
/// FlyingMoveControl(10, false).tick: towards the wanted position with noGravity on, the flying speed in the air, the pitch and yya.
pub fn fly_move_control(m: &mut Mob) {
    if m.mv.op == 1 {
        m.mv.op = 0;
        st(m).no_gravity = true;
        let (d, e, f) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
        let g = d * d + e * e + f * f;
        if g < 2.5000003E-7f32 as f64 { m.yya = 0.0; m.zza = 0.0; return; }
        let h = (super::super::atan2(f, d) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0;
        m.yaw = rotlerp(m.yaw, h, 90.0);
        let i = if m.ground { (m.mv.speed * m.a.speed.value()) as f32 } else { (m.mv.speed * m.a.fly.value()) as f32 };
        m.speed = i; m.zza = i;
        let j = (d * d + f * f).sqrt();
        if e.abs() > 1.0E-5 || j.abs() > 1.0E-5 {
            let k = -((super::super::atan2(e, j) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32);
            m.pitch = rotlerp(m.pitch, k, 10.0);
            m.yya = if e > 0.0 { i } else { -i };
        }
    } else {
        st(m).no_gravity = false;
        m.yya = 0.0; m.zza = 0.0;
    }
}
/// MoveControl.rotlerp.
fn rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = super::super::wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }
/// RandomStrollGoal.canUse of the wander goal (interval 120; LandRandomPos in water, else the stroll's position: see the module notes).
pub fn wander_can_use(srv: &mut Server, m: &mut Mob, want: &mut [f64; 3]) -> bool {
    if m.no_action >= 100 || m.rng.next_int_b(super::super::goals::reduced(120)) != 0 { return false; }
    let p = if m.in_water { super::super::goals::land_random_pos(srv, m, 15, 15) } else { None };
    let p = p.or_else(|| { let _ = m.rng.next_float(); super::super::goals::land_random_pos(srv, m, 10, 7) });
    match p { Some(p) => { *want = p; true } None => false }
}
/// LandOnOwnersShoulderGoal.canUse.
pub fn shoulder_can_use(srv: &mut Server, m: &mut Mob) -> bool {
    let Some(o) = srv.pet_owner(m) else { return false };
    let Some(pi) = o.player else { return false };
    let p = &srv.players[pi];
    let ok = !o.spectator && /* abilities.flying: not modelled */ srv.bf([p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32]).fluid != 1;
    !super::ordered_to_sit(m) && ok && pv(m).ride_cooldown > 100
}
/// LandOnOwnersShoulderGoal.tick: touching the owner's box, Parrot.setEntityOnShoulder.
pub fn shoulder_tick(srv: &mut Server, m: &mut Mob, riding: &mut bool) {
    if *riding || super::sitting_pose(m) { return; }
    let Some(o) = srv.pet_owner(m) else { return };
    if !super::super::meets(&m.bb(), &super::liv_bb(&o)) { return; }
    let Some(pi) = o.player else { return };
    *riding = srv.set_entity_on_shoulder(pi, m);
}
/// FollowMobGoal.canUse: the first visible mob of another class within 7.
pub fn follow_mob_can_use(srv: &mut Server, m: &mut Mob, following: &mut Option<i32>) -> bool {
    let b = m.bb();
    for l in srv.entities_in([b[0] - 7.0, b[1] - 7.0, b[2] - 7.0, b[3] + 7.0, b[4] + 7.0, b[5] + 7.0], Some(m.id)) {
        if l.player.is_some() || l.kind == Some(Kind::Parrot) || !l.alive { continue; }
        if srv.ents.get(l.id).map_or(false, |o| o.fx.has(crate::serve::effect::Eff::Invisibility)) { continue; }
        *following = Some(l.id); return true;
    }
    false
}
/// FollowMobGoal.tick: look, every adjustedTickDelay(10) a path to it or, within 3, away along its offset.
pub fn follow_mob_tick(srv: &mut Server, m: &mut Mob, following: &mut Option<i32>, recalc: &mut i32) {
    let Some(l) = following.and_then(|f| srv.liv(f)) else { return };
    set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, 40.0);
    *recalc -= 1;
    if *recalc > 0 { return; }
    *recalc = super::super::goals::reduced(10);
    let g = super::super::dist2(m.pos, l.pos);
    if !(g <= 9.0) { srv.move_to_entity(m, &l, 1.0); }
    else {
        m.nav.stop();
        let (h, i) = (l.pos[0] - m.pos[0], l.pos[2] - m.pos[2]);
        let w = [m.pos[0] - h, m.pos[1], m.pos[2] - i];
        srv.move_to_pos(m, w, 1.0);
    }
}

impl Server {
    /// Parrot.aiStep before super.aiStep: the jukebox leaves (3.46 from its centre or gone), imitateNearbyMobs 1 in 400 (level random).
    pub fn parrot_ai_step_pre(&mut self, m: &mut Mob) {
        let p = pv(m);
        let near = p.jukebox.map_or(false, |j| super::super::dist2([j[0] as f64 + 0.5, j[1] as f64 + 0.5, j[2] as f64 + 0.5], m.pos) < 3.46 * 3.46 && self.s.name(j[0], j[1], j[2]) == "jukebox");
        if !near { let p = st(m); p.party = false; p.jukebox = None; }
        if self.s.rt.random.next_int_b(400) == 0 { self.imitate_nearby_mobs(m); }
        st(m).ride_cooldown += 1;
    }
    /// Parrot.imitateNearbyMobs: 1 in 2, then a random mob of the sound map within 20 (the sound's pitch: two draws).
    fn imitate_nearby_mobs(&mut self, m: &mut Mob) -> bool {
        if !m.alive() || self.s.rt.random.next_int_b(2) != 0 { return false; }
        let b = m.bb();
        let list: Vec<i32> = self.entities_in([b[0] - 20.0, b[1] - 20.0, b[2] - 20.0, b[3] + 20.0, b[4] + 20.0, b[5] + 20.0], Some(m.id)).into_iter()
            .filter(|l| l.player.is_none() && l.kind.map_or(false, imitated)).map(|l| l.id).collect();
        if list.is_empty() { return false; }
        let _ = list[self.s.rt.random.next_int_b(list.len() as i32) as usize];
        let _ = self.s.rt.random.next_float(); let _ = self.s.rt.random.next_float();
        true
    }
    /// LivingEntity.setRecordPlayingNearby for parrots (JukeboxSongPlayer: // UNIT jukebox).
    pub fn pet_record_playing(&mut self, id: i32, pos: [i32; 3], on: bool) { if let Some(m) = self.ents.get_mut(id) { if m.kind == Kind::Parrot { let p = st(m); p.jukebox = Some(pos); p.party = on; } } }
    /// Parrot.mobInteract.
    pub fn parrot_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        let eid = self.players[pi].eid;
        if !is_tame(m) && is_seed(held) {
            self.consume_hand(pi, slot, 1);
            let _ = m.rng.next_float(); let _ = m.rng.next_float();
            if m.rng.next_int_b(10) == 0 { super::tame(m, eid); self.ents.ev.push(super::super::track::Ev::Status(m.id, 7)); }
            else { self.ents.ev.push(super::super::track::Ev::Status(m.id, 6)); }
            return true;
        }
        if held != "cookie" {
            if m.ground && is_tame(m) && owner(m) == Some(eid) { let s = super::ordered_to_sit(m); set_ordered_to_sit(m, !s); return true; }
            return self.animal_mob_interact(pi, m, slot, held);
        }
        self.consume_hand(pi, slot, 1);
        self.mob_add_effect(m, crate::serve::effect::Inst::new(crate::serve::effect::Eff::Poison, 900, 0));
        let src = super::super::Src { ty: "player_attack", attacker: Some(eid), direct: Some(eid), pos: Some(self.players[pi].pos), direct_vel: None };
        self.mob_hurt(m, f32::MAX, src);
        true
    }
    /// ShoulderRidingEntity.setEntityOnShoulder -> Player.setEntityOnShoulder: on the ground, out of water, the left shoulder first.
    pub fn set_entity_on_shoulder(&mut self, pi: usize, m: &mut Mob) -> bool {
        let p = &self.players[pi];
        if !p.ground || self.bf([p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32]).fluid == 1 { return false; }
        let eid = p.eid;
        let now = self.game_time();
        let sh = self.ents.pet.shoulders.entry(eid).or_default();
        let i = if sh.0[0].is_none() { 0 } else if sh.0[1].is_none() { 1 } else { return false };
        let mut c = m.clone(); c.nav.stop(); c.target = None;
        sh.0[i] = Some(Box::new(c)); sh.1 = now;
        // Entity.discard: the parrot leaves the level (the copy comes back with respawnEntityOnShoulder)
        m.removed = true;
        true
    }
    /// Player.aiStep's removeEntitiesOnShoulder (falling more than 0.5, in water) and Player.hurt's (`hurt`).
    pub fn pet_player_tick(&mut self, pi: usize, hurt: bool) {
        let eid = self.players[pi].eid;
        if !self.ents.pet.shoulders.contains_key(&eid) { return; }
        let p = &self.players[pi];
        let water = self.bf([p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32]).fluid == 1;
        if !(hurt || p.fall > 0.5 || water || p.dead) { return; }
        let now = self.game_time();
        let Some(sh) = self.ents.pet.shoulders.get_mut(&eid) else { return };
        // respawnEntityOnShoulder only once 20 ticks passed since it sat down; the data is cleared either way
        let ok = sh.1 + 20 < now;
        let back: Vec<Box<Mob>> = sh.0.iter_mut().filter_map(|s| s.take()).collect();
        self.ents.pet.shoulders.remove(&eid);
        if !ok { return; }
        let (pos, yaw) = (self.players[pi].pos, self.players[pi].yaw as f32);
        for b in back {
            let mut n = self.new_mob(Kind::Parrot, [pos[0], pos[1] + 0.7f32 as f64, pos[2]], yaw);
            let id = n.id;
            n.pet = b.pet.clone(); n.hp = b.hp; n.a.max_health = b.a.max_health.clone(); n.persistent = b.persistent; n.fx = b.fx.clone();
            st(&mut n).ride_cooldown = 0;
            let _ = id;
            self.add_mob(n);
        }
    }
}
