//! Rabbit (vanilla 1.21.1): registerGoals (RabbitPanicGoal 2.2, TemptGoal with carrots, golden carrots and dandelions, RabbitAvoidEntityGoal
//! for players 8, wolves 10 and monsters 4 at 2.2, RaidGardenGoal, the stroll at 0.6), the variants (getRandomRabbitVariant: the level's
//! nextInt(100), white or white splotched in SPAWNS_WHITE_RABBITS biomes, gold in deserts, else brown 50 / salt 40 / black 10; RabbitGroupData
//! with babies at chance 1), the killer bunny (EVIL 99: armour 8, EvilRabbitAttackGoal, HurtByTargetGoal with alertOthers, players and wolves
//! as targets, doHurtTarget 8 instead of 3), RabbitMoveControl (the speed from the jump), RabbitJumpControl, customServerAiStep (the jump
//! delay, the landing, moreCarrotTicks), aiStep's jump clock, getJumpPower (0.3, 0.5 up a step, 0.2 slow), jumpFromGround (a push forward
//! when still, event 1), getBreedOffspring's variant (1 in 20 the biome's, else a parent's).
use super::super::goals::{self, set_look_at, set_wanted, G};
use super::super::{Kind, Liv, Mob, Server};
use super::{look, pv, st, stroll, tg, GP, Mtb, PW};
pub use super::cat::mtb_start;

pub const EVIL: i32 = 99;
const FOOD: &[&str] = &["carrot", "golden_carrot", "dandelion"];
pub fn variant(m: &Mob) -> i32 { pv(m).variant }
pub fn variant_name(v: i32) -> &'static str { match v { 0 => "brown", 1 => "white", 2 => "black", 3 => "white_splotched", 4 => "gold", 5 => "salt", 99 => "evil", _ => "brown" } }
/// BiomeTags.SPAWNS_WHITE_RABBITS / SPAWNS_GOLD_RABBITS.
pub fn white_biome(b: &str) -> bool { matches!(b, "snowy_plains" | "ice_spikes" | "frozen_ocean" | "snowy_taiga" | "frozen_river" | "snowy_beach" | "frozen_peaks" | "jagged_peaks" | "snowy_slopes" | "grove") }
/// Rabbit.getRandomRabbitVariant.
pub fn random_variant(srv: &mut Server, p: [i32; 3]) -> i32 {
    let b = srv.ents.biomes.at(p).to_string();
    let i = srv.s.rt.random.next_int_b(100);
    if white_biome(&b) { if i < 80 { 1 } else { 3 } } else if b == "desert" { 4 } else if i < 50 { 0 } else if i < 90 { 5 } else { 2 }
}
/// Rabbit.getBreedOffspring's variant.
pub fn offspring_variant(srv: &mut Server, m: &mut Mob, o: &Mob) -> i32 {
    let mut v = random_variant(srv, m.cell());
    if m.rng.next_int_b(20) != 0 { v = if m.rng.next_bool() { variant(o) } else { variant(m) }; }
    v
}
/// Rabbit.setVariant: the killer bunny's armour, goals and targets.
pub fn set_variant(m: &mut Mob, v: i32) {
    if v == EVIL && variant(m) != EVIL {
        m.a.armor.base = 8.0;
        m.goals.add(4, G::Melee { speed: 1.4, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false });
        m.targets.add(1, G::HurtBy { t: tg(true), ts: 0, alert: true });
        m.targets.add(2, G::Pet(super::target(PW::Player, true, 10, false)));
        m.targets.add(2, G::Pet(super::target(PW::Wolf, true, 10, false)));
    }
    st(m).variant = v; m.dirty.own = true;
}

/// Rabbit's constructor (RabbitJumpControl, RabbitMoveControl, setSpeedModifier(0)) and registerGoals.
pub fn register(_srv: &mut Server, m: &mut Mob) {
    let g = &mut m.goals;
    g.add(1, G::Float);
    // ClimbOnTopOfPowderSnowGoal: powder snow is not modelled as climbable here (// UNIT powder snow)
    g.add(1, G::Pet(GP::Panic { env: false, rabbit: true, g: Box::new(G::Panic { speed: 2.2, pos: [0.0; 3] }) }));
    g.add(2, G::Breed { speed: 0.8, partner: None, love: 0 });
    g.add(3, G::Tempt { speed: 1.0, items: FOOD, player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] });
    g.add(4, G::Pet(super::avoid(PW::Player, 8.0, 2.2, 2.2)));
    g.add(4, G::Pet(super::avoid(PW::Wolf, 10.0, 2.2, 2.2)));
    g.add(4, G::Pet(super::avoid(PW::Monster, 4.0, 2.2, 2.2)));
    g.add(5, G::Pet(GP::RaidGarden { mtb: Mtb::new(0.7, 16, 1), wants: false, can: false }));
    g.add(6, stroll(0.6, 0.001));
    g.add(11, look(10.0));
    // setSpeedModifier(0) in the constructor: the MoveControl's wanted position is still (0, 0, 0), MOVE_TO (unit DT12: the summoned rabbit
    // turns towards the origin)
    set_wanted(m, [0.0; 3], 0.0);
    m.mv.op = 1;
}
/// Rabbit.aiStep after super.aiStep: the jump clock.
pub fn ai_step(m: &mut Mob) {
    let p = st(m);
    if p.jump_ticks != p.jump_duration { p.jump_ticks += 1; } else if p.jump_duration != 0 { p.jump_ticks = 0; p.jump_duration = 0; m.jumping = false; }
}
/// RaidGardenGoal.isValidTarget: farmland under a grown carrot while it wants to raid and has not found one.
fn raid_valid(srv: &mut Server, p: [i32; 3], wants: bool, can: &mut bool) -> bool {
    if srv.s.name(p[0], p[1], p[2]) != "farmland" || !wants || *can { return false; }
    let id = srv.s.blk(p[0], p[1] + 1, p[2]).unwrap_or(srv.d.air);
    if srv.d.block(id).name == "carrots" && srv.d.prop_any(id, "age").as_deref() == Some("7") { *can = true; return true; }
    false
}
pub fn raid_can_use(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb, wants: &mut bool, can: &mut bool) -> bool {
    if mtb.next_start <= 0 {
        if !srv.rule("mobGriefing") { return false; }
        *can = false;
        *wants = pv(m).more_carrot <= 0;
    }
    let w = *wants;
    // MoveToBlockGoal.canUse: nextStartTick(mob) draws only once the wait is over (unit DT10)
    if mtb.next_start > 0 { mtb.next_start -= 1; return false; }
    mtb.next_start = goals::reduced(200 + m.rng.next_int_b(200));
    let mut c = *can;
    let r = match super::cat::find_nearest_block(srv, m, mtb.range, mtb.vrange, &mut |s: &mut Server, p| raid_valid(s, p, w, &mut c)) { Some(p) => { mtb.pos = p; true } None => false };
    *can = c;
    r
}
pub fn raid_continue(srv: &mut Server, _m: &mut Mob, mtb: &mut Mtb) -> bool {
    let mut c = false;
    mtb.try_ticks >= -mtb.max_stay && mtb.try_ticks <= 1200 && raid_valid(srv, mtb.pos, true, &mut c)
}
/// RaidGardenGoal.tick: MoveToBlockGoal.tick, the look, and on arrival a bite of the carrot (age down, or eaten at 0), moreCarrotTicks 40.
pub fn raid_tick(srv: &mut Server, m: &mut Mob, mtb: &mut Mtb, can: &mut bool) {
    super::cat::mtb_tick(srv, m, mtb);
    let p = mtb.pos;
    set_look_at(m, [p[0] as f64 + 0.5, (p[1] + 1) as f64, p[2] as f64 + 0.5], 10.0, 40.0);
    if !mtb.reached { return; }
    let up = [p[0], p[1] + 1, p[2]];
    let id = srv.s.blk(up[0], up[1], up[2]).unwrap_or(srv.d.air);
    if *can && srv.d.block(id).name == "carrots" {
        let age: i32 = srv.d.prop_any(id, "age").and_then(|a| a.parse().ok()).unwrap_or(0);
        if age == 0 {
            let air = srv.d.air;
            crate::redstone::level_set(&mut srv.s, up, air, 2);
            crate::redstone::level_destroy(&mut srv.s, up, true);
        } else if let Some(st2) = srv.d.state_of("carrots", &[("age".to_string(), (age - 1).to_string())]) {
            crate::redstone::level_set(&mut srv.s, up, st2, 2);
        }
        st(m).more_carrot = 40;
    }
    *can = false;
    mtb.next_start = 10;
}

impl Server {
    /// Rabbit.setSpeedModifier: the navigation's speed and RabbitMoveControl.setWantedPosition at the current wanted position.
    pub fn rabbit_set_speed(&mut self, m: &mut Mob, d: f64) {
        m.nav.speed = d;
        let w = m.mv.wanted;
        rabbit_wanted(m, w, d);
    }
    /// Rabbit.customServerAiStep.
    pub fn rabbit_custom_step(&mut self, m: &mut Mob) {
        let p = st(m);
        if p.jump_delay > 0 { p.jump_delay -= 1; }
        if p.more_carrot > 0 { let d = m.rng.next_int_b(3); let p = st(m); p.more_carrot -= d; if p.more_carrot < 0 { p.more_carrot = 0; } }
        if m.ground {
            if !pv(m).was_ground {
                self.rabbit_set_jumping(m, false);
                // checkLandingDelay: setLandingDelay, disableJumpControl
                let d = if m.mv.speed < 2.2 { 10 } else { 1 };
                let p = st(m); p.jump_delay = d; p.can_jump = false;
            }
            if variant(m) == EVIL && pv(m).jump_delay == 0 {
                if let Some(t) = m.target.and_then(|t| self.liv(t)) {
                    if super::super::dist2(m.pos, t.pos) < 16.0 {
                        face_point(m, t.pos[0], t.pos[2]);
                        let s = m.mv.speed; rabbit_wanted(m, t.pos, s);
                        self.rabbit_start_jumping(m);
                        st(m).was_ground = true;
                    }
                }
            }
            if !pv(m).rjump {
                if m.mv.op == 1 && pv(m).jump_delay == 0 {
                    let mut v = m.mv.wanted;
                    if let Some(n) = m.nav.path.as_ref().filter(|p| !p.is_done()).and_then(|p| p.nodes.get(p.next)) { v = [n.x as f64 + ((m.w + 1.0) as i32) as f64 * 0.5, n.y as f64, n.z as f64 + ((m.w + 1.0) as i32) as f64 * 0.5]; }
                    face_point(m, v[0], v[2]);
                    self.rabbit_start_jumping(m);
                }
            } else if !pv(m).can_jump { st(m).can_jump = true; }
        }
        st(m).was_ground = m.ground;
    }
    /// Rabbit.setJumping: the jump sound's pitch when it starts.
    fn rabbit_set_jumping(&mut self, m: &mut Mob, b: bool) { m.jumping = b; if b { let _ = m.rng.next_float(); let _ = m.rng.next_float(); } }
    /// Rabbit.startJumping.
    pub fn rabbit_start_jumping(&mut self, m: &mut Mob) { self.rabbit_set_jumping(m, true); let p = st(m); p.jump_duration = 10; p.jump_ticks = 0; }
    /// RabbitMoveControl.tick before MoveControl.tick: no speed while sitting on the ground, else the next jump's speed.
    pub fn rabbit_move_control_pre(&mut self, m: &mut Mob) {
        if m.ground && !m.jumping && !pv(m).rjump { self.rabbit_set_speed(m, 0.0); }
        else if m.mv.op == 1 || m.mv.op == 3 { let s = pv(m).next_jump_speed; self.rabbit_set_speed(m, s); }
    }
    /// RabbitJumpControl.tick: a wanted jump starts one (the base JumpControl's setJumping is replaced).
    pub fn rabbit_jump_control(&mut self, m: &mut Mob) { if pv(m).rjump { self.rabbit_start_jumping(m); st(m).rjump = false; } }
    /// Rabbit.getJumpPower and jumpFromGround.
    pub fn rabbit_jump(&mut self, m: &mut Mob) {
        let mut f = 0.3f32;
        if m.hcoll || m.mv.op == 1 && m.mv.wanted[1] > m.pos[1] + 0.5 { f = 0.5; }
        if let Some(n) = m.nav.path.as_ref().filter(|p| !p.is_done()).and_then(|p| p.nodes.get(p.next)) { if n.y as f64 > m.pos[1] + 0.5 { f = 0.5; } }
        if m.mv.speed <= 0.6 { f = 0.2; }
        let p = m.a.jump.value() as f32 * (f / 0.42f32) * self.jump_factor(m) + m.fx.jump_boost();
        if p > 1.0E-5 { m.vel[1] = p as f64; m.impulse = true; }
        let d = m.mv.speed;
        if d > 0.0 && m.vel[0] * m.vel[0] + m.vel[2] * m.vel[2] < 0.01 { self.move_relative(m, 0.1, [0.0, 0.0, 1.0]); }
        self.ents.ev.push(super::super::track::Ev::Status(m.id, 1));
    }
    /// Rabbit.doHurtTarget: 8 for the killer bunny (with its sound), else 3; mob_attack, nothing else.
    pub fn rabbit_hurt_target(&mut self, m: &mut Mob, t: &Liv) -> bool {
        let f = if variant(m) == EVIL { let _ = m.rng.next_float(); let _ = m.rng.next_float(); 8.0 } else { 3.0 };
        let src = super::super::Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
        match t.player { Some(pi) => self.player_hurt(pi, f, src), None => self.hurt_mob_id(t.id, f, src) }
    }
}
/// RabbitMoveControl.setWantedPosition: 1.5 in water; a positive speed is the next jump's.
/// Every caller of MoveControl.setWantedPosition (the navigation too) goes through it (goals::set_wanted, unit DT12).
fn rabbit_wanted(m: &mut Mob, w: [f64; 3], d: f64) { set_wanted(m, w, d); }
/// RabbitMoveControl.setWantedPosition's speed: 1.5 in water; a positive one is the next jump's.
pub fn wanted_speed(m: &mut Mob, mut d: f64) -> f64 { if m.in_water { d = 1.5; } if d > 0.0 { st(m).next_jump_speed = d; } d }
/// Rabbit.facePoint.
fn face_point(m: &mut Mob, x: f64, z: f64) { m.yaw = crate::deg::to_deg(super::super::atan2(z - m.pos[2], x - m.pos[0])) - 90.0; }
/// RabbitJumpControl.jump (the base MoveControl's jump request).
pub fn want_jump(m: &mut Mob) { st(m).rjump = true; }
pub fn _k(_: Kind) {}
