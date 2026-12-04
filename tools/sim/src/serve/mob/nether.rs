//! The nether family of vanilla 1.21.1 (unit U5, docs/proposed/fabric-engine/unit-U5.md):
//!   Blaze:        registerGoals (BlazeAttackGoal with the volley of three SmallFireballs, MoveTowardsRestrictionGoal (no restriction: never),
//!                 WaterAvoidingRandomStrollGoal 1.0 / 0.0, LookAtPlayerGoal 8, RandomLookAroundGoal; HurtByTargetGoal with alertOthers,
//!                 NearestAttackableTargetGoal<Player>), the path maluses, aiStep's slow fall (y x 0.6), customServerAiStep's hover
//!                 (allowedHeightOffset = triangle(0.5, 6.891) every 100 ticks; up (0.3 - vy) x 0.3 under a target above it), the charged
//!                 flag (DATA_FLAGS_ID bit 0, isOnFire), isSensitiveToWater, xpReward 10, checkAnyLightMonsterSpawnRules.
//!   Ghast:        FlyingMob.travel, GhastMoveControl (floatDuration 2-6, canReach along the box), RandomFloatAroundGoal (+-16 on each axis),
//!                 GhastLookGoal, GhastShootFireballGoal (chargeTime 10 / 20 / -40, DATA_IS_CHARGING, the LargeFireball 4 ahead),
//!                 NearestAttackableTargetGoal<Player> within 4 in y, hurt's reflected fireball (1000), ExplosionPower, checkGhastSpawnRules
//!                 (1 in 20), cluster size 1.
//!   Piglin, PiglinBrute (piglin.rs), Hoglin and Zoglin (hoglin.rs), SmallFireball / LargeFireball (fireball.rs).
//!   AbstractPiglin / Hoglin:  the overworld clock (isConverting: not piglinSafe, not immune; over 300 ticks the conversion to a zombified
//!                 piglin / zoglin with Nausea 10 s), IsImmuneToZombification and TimeInOverworld.
//!   Strider:      registerGoals (PanicGoal 1.65, BreedGoal 1.0, TemptGoal 1.4 with STRIDER_TEMPT_ITEMS, StriderGoToLavaGoal (MoveToBlockGoal
//!                 8 / 2), FollowParentGoal 1.0, RandomStrollGoal 1.0 / 60, the look goals), tick's warm / cold state (STRIDER_WARM_BLOCKS or
//!                 in lava, else suffocating: speed -0.34 ADD_MULTIPLIED_BASE), floatStrider, canStandOnFluid (LiquidBlock.STABLE_SHAPE of a
//!                 lava source under no lava), LivingEntity.travel on the lava as on the ground, checkFallDamage in lava, the saddle and
//!                 ItemBasedSteering with a warped fungus on a stick, the jockeys of finalizeSpawn (a zombified piglin 1 in 30, a baby
//!                 strider 1 in 10), getWalkTargetValue, checkStriderSpawnRules and the IN_LAVA placement, breeding with warped fungus.
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::attr::Op;
use super::blocks::Pt;
use super::goals::{self, reduced, Cond, Tgt, Want, G};
use super::{bb_of, dist2, Kind, Mob, Server, Src};
use crate::json::J;

/// The family state a nether mob carries.
#[derive(Clone, Debug, Default)]
pub struct Neth {
    /// Blaze: allowedHeightOffset, nextHeightOffsetChangeTick, DATA_FLAGS_ID bit 0.
    pub height_offset: f32, pub next_height: i32, pub charged: bool,
    /// Ghast: DATA_IS_CHARGING, explosionPower, GhastMoveControl.floatDuration.
    pub charging: bool, pub power: i32, pub float_dur: i32,
    /// AbstractPiglin / Hoglin: DATA_IMMUNE_TO_ZOMBIFICATION, timeInOverworld; Piglin.cannotHunt, Hoglin.cannotBeHunted.
    pub immune: bool, pub overworld: i32, pub cannot_hunt: bool, pub cannot_be_hunted: bool,
    /// Piglin: DATA_IS_DANCING, DATA_IS_CHARGING_CROSSBOW, the inventory (SimpleContainer(8)), the crossbow's charge (ChargedProjectiles).
    pub dancing: bool, pub charging_xbow: bool, pub inv: Vec<Item>, pub xbow_charged: bool,
    /// CrossbowAttack: crossbowState (0 UNCHARGED, 1 CHARGING, 2 CHARGED, 3 READY_TO_ATTACK), attackDelay.
    pub xbow_state: u8, pub xbow_delay: i32,
    /// Hoglin / Zoglin: attackAnimationRemainingTicks.
    pub attack_anim: i32,
    /// Strider: DATA_SUFFOCATING.
    pub suffocating: bool,
    /// Inside the wrapped hurt (Piglin, PiglinBrute, Hoglin, Zoglin, Ghast).
    pub in_hurt: bool,
    /// Hoglin: the target of this tick's doHurtTarget, for HoglinAi.onHitTarget after the brain's tick.
    pub pending_hit: Option<i32>,
}

/// The level's state of the family: the fireballs in flight.
#[derive(Clone, Debug, Default)]
pub struct Store { pub balls: Vec<super::fireball::Ball> }

/// The family's goals (goals.rs `G::Neth`).
#[derive(Clone, Debug)]
pub enum GN {
    /// Blaze.BlazeAttackGoal: attackStep, attackTime, lastSeen.
    BlazeAttack { step: i32, time: i32, last_seen: i32 },
    GhastFloat, GhastLook,
    /// Ghast.GhastShootFireballGoal.chargeTime.
    GhastShoot { charge: i32 },
    /// Strider.StriderGoToLavaGoal (MoveToBlockGoal): speed, nextStartTick, tryTicks, maxStayTicks, blockPos.
    GoToLava { speed: f64, next_start: i32, try_ticks: i32, max_stay: i32, pos: [i32; 3] },
    /// RandomStrollGoal (speed, interval 60): DefaultRandomPos 10 / 7, no water avoidance.
    Stroll { speed: f64, interval: i32, want: [f64; 3] },
}
impl GN {
    pub fn flags(&self) -> u8 {
        use goals::{JUMP, LOOK, MOVE};
        match self { GN::BlazeAttack { .. } => MOVE | LOOK, GN::GhastFloat | GN::Stroll { .. } => MOVE, GN::GhastLook => LOOK, GN::GhastShoot { .. } => 0, GN::GoToLava { .. } => MOVE | JUMP }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GN::BlazeAttack { .. } | GN::GhastLook | GN::GhastShoot { .. } | GN::GoToLava { .. }) }
}

/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { k.family() == super::Fam::Nether }
pub fn piglin_like(k: Kind) -> bool { matches!(k, Kind::Piglin | Kind::PiglinBrute) }
pub fn hoglin_like(k: Kind) -> bool { matches!(k, Kind::Hoglin | Kind::Zoglin) }
/// The kinds driven by a Brain (PiglinAi, PiglinBruteAi, HoglinAi, Zoglin).
pub fn brain_kind(k: Kind) -> bool { piglin_like(k) || hoglin_like(k) }
pub(super) fn st(m: &mut Mob) -> &mut Neth { m.neth.get_or_insert_with(Box::default) }
pub(super) fn nv(m: &Mob) -> Neth { m.neth.as_deref().cloned().unwrap_or_default() }
/// Whether a flag of the family is set (a cheap read of the state).
pub fn get<T>(m: &Mob, f: impl Fn(&Neth) -> T, dflt: T) -> T { m.neth.as_deref().map_or(dflt, f) }
/// BlockTags.STRIDER_WARM_BLOCKS (lava only).
pub fn warm_block(n: &str) -> bool { n == "lava" }
/// ItemTags.STRIDER_TEMPT_ITEMS (#strider_food = warped_fungus, and the warped fungus on a stick).
pub const STRIDER_TEMPT: &[&str] = &["warped_fungus", "warped_fungus_on_a_stick"];

/// Mob.registerGoals of the family (and the constructors' state); the brain kinds build their brains (piglin.rs, hoglin.rs).
pub fn register(srv: &mut Server, m: &mut Mob) {
    m.neth = Some(Box::default());
    let fol = m.a.follow.value();
    let tg = |see: bool| Tgt { must_see: see, unseen_memory: 60, ..Tgt::default() };
    let look = |d: f32| G::LookAt { dist: d, prob: 0.02, at: None, time: 0 };
    let rl = || G::RandomLook { rx: 0.0, rz: 0.0, time: 0 };
    match m.kind {
        Kind::Blaze => {
            {
                let (g, t) = (&mut m.goals, &mut m.targets);
                g.add(4, G::Neth(GN::BlazeAttack { step: 0, time: 0, last_seen: 0 }));
                // MoveTowardsRestrictionGoal at 5: no restriction is ever set, it never starts
                g.add(7, G::Stroll { speed: 1.0, interval: 120, prob: 0.0, want: [0.0; 3], force: false }); g.add(8, look(8.0)); g.add(8, rl());
                t.add(1, G::HurtBy { t: tg(true), ts: 0, alert: true });
                t.add(2, G::Nearest { t: tg(true), want: Want::Player, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false });
            }
            m.malus[Pt::Water as usize] = Some(-1.0); m.malus[Pt::Lava as usize] = Some(8.0);
            m.malus[Pt::DangerFire as usize] = Some(0.0); m.malus[Pt::DamageFire as usize] = Some(0.0);
            let n = st(m); n.height_offset = 0.5;
        }
        Kind::Ghast => {
            m.goals.add(5, G::Neth(GN::GhastFloat)); m.goals.add(7, G::Neth(GN::GhastLook)); m.goals.add(7, G::Neth(GN::GhastShoot { charge: 0 }));
            // NearestAttackableTargetGoal(this, Player.class, 10, true, false, |y - this.y| <= 4)
            m.targets.add(1, G::Nearest { t: tg(true), want: Want::GhastPlayer, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false });
            st(m).power = 1;
        }
        Kind::Strider => {
            {
                let g = &mut m.goals;
                g.add(1, G::Panic { speed: 1.65, pos: [0.0; 3] }); g.add(2, G::Breed { speed: 1.0, partner: None, love: 0 });
                g.add(3, G::Tempt { speed: 1.4, items: STRIDER_TEMPT, player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] });
                g.add(4, G::Neth(GN::GoToLava { speed: 1.0, next_start: 0, try_ticks: 0, max_stay: 0, pos: [0; 3] }));
                g.add(5, G::FollowParent { speed: 1.0, parent: None, recalc: 0 });
                g.add(7, G::Neth(GN::Stroll { speed: 1.0, interval: 60, want: [0.0; 3] })); g.add(8, look(8.0)); g.add(8, rl());
                // LookAtPlayerGoal(this, Strider.class, 8): looks at striders the way the player goal looks at players
                g.add(9, G::LookAt { dist: 8.0, prob: 0.02, at: None, time: 0 });
            }
            m.malus[Pt::Water as usize] = Some(-1.0); m.malus[Pt::Lava as usize] = Some(0.0);
            m.malus[Pt::DangerFire as usize] = Some(0.0); m.malus[Pt::DamageFire as usize] = Some(0.0);
        }
        Kind::Piglin | Kind::PiglinBrute => super::piglin::init(srv, m),
        Kind::Hoglin | Kind::Zoglin => super::hoglin::init(srv, m),
        _ => {}
    }
}

// ---- the family's goals (goals.rs dispatches G::Neth here) ----
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GN) -> bool {
    match g {
        GN::BlazeAttack { .. } => m.target.and_then(|t| srv.liv(t)).map_or(false, |l| l.alive && srv.can_attack_liv(&l)),
        GN::GhastFloat => {
            if m.mv.op != 1 { return true; }
            let w = m.mv.wanted;
            let g = dist2(w, m.pos);
            g < 1.0 || g > 3600.0
        }
        GN::GhastLook => true,
        GN::GhastShoot { .. } => m.target.is_some(),
        GN::GoToLava { next_start, pos, .. } => {
            if m.in_lava() { return false; }
            if *next_start > 0 { *next_start -= 1; return false; }
            *next_start = reduced(200 + m.rng.next_int_b(200));
            match find_lava(srv, m, 8, 2) { Some(p) => { *pos = p; true } None => false }
        }
        GN::Stroll { interval, want, .. } => {
            if m.no_action >= 100 { return false; }
            if m.rng.next_int_b(reduced(*interval)) != 0 { return false; }
            match goals::default_random_pos(srv, m, 10, 7) { Some(p) => { *want = p; true } None => false }
        }
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GN) -> bool {
    match g {
        GN::GhastFloat => false,
        GN::GoToLava { try_ticks, max_stay, pos, .. } => !m.in_lava() && *try_ticks >= -*max_stay && *try_ticks <= 1200 && lava_target(srv, *pos),
        GN::Stroll { .. } => !m.nav.is_done() && srv.passengers_of(m.id).is_empty(),
        _ => can_use(srv, m, g),
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GN) {
    match g {
        GN::BlazeAttack { step, .. } => *step = 0,
        GN::GhastFloat => {
            let r = &mut m.rng;
            let d = m.pos[0] + ((r.next_float() * 2.0 - 1.0) * 16.0) as f64;
            let e = m.pos[1] + ((r.next_float() * 2.0 - 1.0) * 16.0) as f64;
            let f = m.pos[2] + ((r.next_float() * 2.0 - 1.0) * 16.0) as f64;
            m.mv.wanted = [d, e, f]; m.mv.speed = 1.0; m.mv.op = 1;
        }
        GN::GhastShoot { charge } => *charge = 0,
        GN::GoToLava { speed, try_ticks, max_stay, pos, .. } => {
            // moveMobToBlock: the cell above the lava's centre
            let (p, sp) = (*pos, *speed);
            srv.move_to_pos(m, [p[0] as f64 + 0.5, (p[1] + 1) as f64, p[2] as f64 + 0.5], sp);
            *try_ticks = 0;
            let a = m.rng.next_int_b(1200) + 1200;
            *max_stay = m.rng.next_int_b(a) + 1200;
        }
        GN::Stroll { want, speed, .. } => { let (w, s) = (*want, *speed); srv.move_to_pos(m, w, s); }
        GN::GhastLook => {}
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GN) {
    match g {
        GN::BlazeAttack { last_seen, .. } => { set_charged(m, false); *last_seen = 0; }
        GN::GhastShoot { .. } => set_ghast_charging(m, false),
        GN::Stroll { .. } => m.nav.stop(),
        GN::GoToLava { .. } => {}
        _ => {}
    }
    let _ = srv;
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GN) {
    match g {
        GN::BlazeAttack { step, time, last_seen } => srv.blaze_attack_tick(m, step, time, last_seen),
        GN::GhastLook => {
            match m.target.and_then(|t| srv.liv(t)) {
                None => { let v = m.vel; m.yaw = -((super::atan2(v[0], v[2]) as f32) * (180.0f32 / std::f32::consts::PI)); m.body = m.yaw; }
                Some(l) => if dist2(l.pos, m.pos) < 4096.0 {
                    let (e, f) = (l.pos[0] - m.pos[0], l.pos[2] - m.pos[2]);
                    m.yaw = -((super::atan2(e, f) as f32) * (180.0f32 / std::f32::consts::PI)); m.body = m.yaw;
                },
            }
        }
        GN::GhastShoot { charge } => srv.ghast_shoot_tick(m, charge),
        GN::GoToLava { speed, try_ticks, pos, .. } => {
            // getMoveToTarget is the lava cell itself (StriderGoToLavaGoal); acceptedDistance 1.0; recalculated every 20 ticks
            let p = *pos;
            let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
            if !(dist2(c, m.pos) < 1.0) {
                *try_ticks += 1;
                if *try_ticks % 20 == 0 { let sp = *speed; srv.move_to_pos(m, [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], sp); }
            } else { *try_ticks -= 1; }
        }
        GN::GhastFloat | GN::Stroll { .. } => {}
    }
}
/// StriderGoToLavaGoal.isValidTarget: lava with a pathfindable cell above.
fn lava_target(srv: &Server, p: [i32; 3]) -> bool { srv.s.name(p[0], p[1], p[2]) == "lava" && !srv.bf([p[0], p[1] + 1, p[2]]).full }
/// MoveToBlockGoal.findNearestBlock (verticalSearchStart 0): rings outwards, the first valid cell.
pub fn find_lava(srv: &Server, m: &Mob, i: i32, j: i32) -> Option<[i32; 3]> {
    let b = m.cell();
    let mut k = 0;
    while k <= j {
        for l in 0..i {
            let mut mm = 0;
            while mm <= l {
                let mut n = if mm < l && mm > -l { l } else { 0 };
                while n <= l {
                    let p = [b[0] + mm, b[1] + k - 1, b[2] + n];
                    if lava_target(srv, p) { return Some(p); }
                    n = if n > 0 { -n } else { 1 - n };
                }
                mm = if mm > 0 { -mm } else { 1 - mm };
            }
        }
        k = if k > 0 { -k } else { 1 - k };
    }
    None
}
pub fn set_charged(m: &mut Mob, v: bool) { if get(m, |n| n.charged, false) != v { st(m).charged = v; m.dirty.own = true; } }
pub fn set_ghast_charging(m: &mut Mob, v: bool) { if get(m, |n| n.charging, false) != v { st(m).charging = v; m.dirty.own = true; } }
/// Strider.setSuffocating: the flag and the speed modifier (addOrUpdateTransientModifier / removeModifier).
pub fn set_suffocating(m: &mut Mob, v: bool) {
    if get(m, |n| n.suffocating, false) != v { st(m).suffocating = v; m.dirty.own = true; }
    if v { m.a.speed.set("suffocating", Op::MulBase, -0.34f32 as f64); } else { m.a.speed.remove("suffocating"); }
}
/// GhastMoveControl.tick: every floatDuration ticks a push of 0.1 towards the wanted point while the way is free.
pub fn move_control(srv: &mut Server, m: &mut Mob) -> bool {
    if m.kind != Kind::Ghast { return false; }
    if m.mv.op != 1 { return true; }
    let fd = get(m, |n| n.float_dur, 0);
    st(m).float_dur = fd - 1;
    if fd <= 0 {
        let add = m.rng.next_int_b(5) + 2;
        st(m).float_dur = fd - 1 + add;
        let w = m.mv.wanted;
        let v = [w[0] - m.pos[0], w[1] - m.pos[1], w[2] - m.pos[2]];
        let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let v = super::cave::normalize(v);
        if ghast_can_reach(srv, m, v, d.ceil() as i32) { m.vel = [m.vel[0] + v[0] * 0.1, m.vel[1] + v[1] * 0.1, m.vel[2] + v[2] * 0.1]; }
        else { m.mv.op = 0; }
    }
    true
}
/// GhastMoveControl.canReach: the box moved step by step (1 .. i - 1) meets no block.
fn ghast_can_reach(srv: &Server, m: &Mob, v: [f64; 3], i: i32) -> bool {
    let mut b = m.bb();
    for _ in 1..i { for k in 0..3 { b[k] += v[k]; b[k + 3] += v[k]; } if super::collides(&srv.s, &b) { return false; } }
    true
}

impl Server {
    // ---- the hooks of mob/mod.rs ----
    /// The types' finalizeSpawn before Mob's: Piglin (baby 1 in 5, else the crossbow or golden sword, initMemories, the golden armour,
    /// the enchantment rolls), PiglinBrute (HOME, the golden axe), Hoglin (baby 1 in 5, AgeableMob's group), Strider (the jockeys).
    pub fn neth_finalize_pre(&mut self, m: &mut Mob, reason: &str, group: &mut Option<super::spawn::Group>) {
        match m.kind {
            Kind::Piglin => self.piglin_finalize(m, reason),
            Kind::PiglinBrute => self.brute_finalize(m),
            Kind::Hoglin => {
                if self.s.rt.random.next_float() < 0.2 { self.set_baby_age(m); }
                self.ageable_spawn(m, group);
            }
            Kind::Strider => self.strider_finalize(m, reason, group),
            _ => {}
        }
    }
    /// AgeableMob.setBaby(true) for the animals of the family (setAge(-24000)).
    pub(super) fn set_baby_age(&mut self, m: &mut Mob) { m.own.age = -24000; self.set_baby(m, true); }
    /// Strider.finalizeSpawn: an adult may carry a zombified piglin with a warped fungus on a stick and a saddle (1 in 30) or a baby strider
    /// (1 in 10); else AgeableMobGroupData(0.5).
    fn strider_finalize(&mut self, m: &mut Mob, reason: &str, group: &mut Option<super::spawn::Group>) {
        if !m.baby {
            if self.s.rt.random.next_int_b(30) == 0 {
                let mut z = self.new_mob(Kind::ZombifiedPiglin, m.pos, m.yaw);
                let baby = self.s.rt.random.next_float() < 0.05;
                let mut g = Some(super::spawn::Group::Zombie { baby, jockey: false });
                self.finalize_spawn(&mut z, "jockey", &mut g);
                z.equip[0] = Some(Item::new("warped_fungus_on_a_stick", 1)); z.dirty.equip = true;
                m.own.saddle = true; m.dirty.own = true;
                self.start_riding(z.id, m.id, true);
                self.ents.ride.pending.push(z);
                *group = Some(super::spawn::Group::Ageable { count: 0, baby_chance: 0.0, should_spawn_baby: true });
            } else if self.s.rt.random.next_int_b(10) == 0 {
                let mut b = self.new_mob(Kind::Strider, m.pos, m.yaw);
                self.set_baby_age(&mut b);
                let mut g = None;
                self.finalize_spawn(&mut b, "jockey", &mut g);
                self.start_riding(b.id, m.id, true);
                self.ents.ride.pending.push(b);
                *group = Some(super::spawn::Group::Ageable { count: 0, baby_chance: 0.0, should_spawn_baby: true });
            } else {
                *group = Some(super::spawn::Group::Ageable { count: 0, baby_chance: 0.5, should_spawn_baby: true });
            }
        }
        let _ = reason;
        self.ageable_spawn(m, group);
    }
    /// The types' tick before Mob.tick: Strider.tick's warm state (from the cell and the block under the legs, or lava around it; a strider
    /// riding a suffocating strider suffocates).
    pub fn neth_tick_pre(&mut self, m: &mut Mob) {
        if m.kind == Kind::Strider {
            let c = m.cell();
            let below = [c[0], (m.pos[1] - 0.5000001f32 as f64).floor() as i32, c[2]];
            let warm = warm_block(self.s.name(c[0], c[1], c[2])) || warm_block(self.s.name(below[0], below[1], below[2])) || m.fh_lava > 0.0;
            let on_cold = self.vehicle_id(m.id).and_then(|v| self.ents.get(v)).map_or(false, |v| v.kind == Kind::Strider && get(v, |n| n.suffocating, false));
            set_suffocating(m, !warm || on_cold);
        }
    }
    /// The types' tick after Mob.tick: Strider.floatStrider (on a lava source under no lava it stands, else it rises).
    pub fn neth_tick_post(&mut self, m: &mut Mob) {
        if m.removed || m.kind != Kind::Strider || !m.in_lava() { return; }
        let c = m.cell();
        let src = self.s.name(c[0], c[1], c[2]) == "lava" && self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop_any(b, "level")).as_deref() == Some("0");
        let above_lava = self.s.name(c[0], c[1] + 1, c[2]) == "lava";
        if src && m.pos[1] > c[1] as f64 + 0.5 - 1.0e-5f32 as f64 && !above_lava { m.ground = true; }
        else { m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.5 + 0.05, m.vel[2] * 0.5]; }
    }
    /// The types' aiStep before LivingEntity's: Blaze's slow fall, the hoglins' attack animation.
    pub fn neth_ai_step_pre(&mut self, m: &mut Mob) {
        match m.kind {
            Kind::Blaze => { if !m.ground && m.vel[1] < 0.0 { m.vel[1] *= 0.6; } }
            Kind::Hoglin | Kind::Zoglin => { let a = get(m, |n| n.attack_anim, 0); if a > 0 { st(m).attack_anim = a - 1; } }
            _ => {}
        }
    }
    /// After LivingEntity.aiStep: isSensitiveToWater's drown damage (Blaze, Strider; in water or a bubble column, no rain here).
    pub fn neth_ai_step_post(&mut self, m: &mut Mob) {
        if matches!(m.kind, Kind::Blaze | Kind::Strider) && (m.in_water || self.bf(m.cell()).bubble || self.in_rain(m)) { self.mob_hurt(m, 1.0, Src::env("drown")); }
    }
    /// customServerAiStep: Blaze's hover, the brains (Piglin, PiglinBrute, Hoglin, Zoglin: tick, then the activity update), the overworld
    /// clocks of AbstractPiglin and Hoglin. The brain itself ticks in brain::custom_server_ai_step; this runs after it.
    pub fn neth_custom_step(&mut self, m: &mut Mob) {
        match m.kind {
            Kind::Blaze => {
                let n = st(m); n.next_height -= 1;
                if n.next_height <= 0 { n.next_height = 100; let v = m.rng.triangle(0.5, 6.891) as f32; st(m).height_offset = v; }
                let off = get(m, |n| n.height_offset, 0.5) as f64;
                if let Some(l) = m.target.and_then(|t| self.liv(t)) {
                    if l.eye_y() > m.eye_y() + off && self.can_attack_liv(&l) {
                        let vy = m.vel[1];
                        m.vel[1] += ((0.3f32 as f64 - vy) * 0.3f32 as f64) as f64;
                        m.impulse = true;
                    }
                }
            }
            Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin => {
                // AbstractPiglin.customServerAiStep / Hoglin.customServerAiStep: the overworld clock (Hoglin's counts only above 300 once)
                if self.neth_converting(m) {
                    let t = get(m, |n| n.overworld, 0) + 1; st(m).overworld = t;
                    if t > 300 { self.neth_convert(m); }
                } else { st(m).overworld = 0; }
            }
            _ => {}
        }
    }
    /// AbstractPiglin.isConverting / Hoglin.isConverting: not piglinSafe (here: not the nether), not immune.
    pub fn neth_converting(&self, m: &Mob) -> bool { !self.s.fl.nether && !get(m, |n| n.immune, false) }
    /// finishConversion: Piglin (cancelAdmiring, the inventory dropped) -> zombified piglin, PiglinBrute -> zombified piglin, Hoglin ->
    /// zoglin; Nausea 10 s on the new mob.
    fn neth_convert(&mut self, m: &mut Mob) {
        if m.kind == Kind::Piglin {
            if let Some(mut br) = m.brain.take() { super::piglin::cancel_admiring(self, m, &mut br); m.brain = Some(br); }
            for it in std::mem::take(&mut st(m).inv) { self.spawn_at_item(m, it, 0.0); }
        }
        let to = if m.kind == Kind::Hoglin { Kind::Zoglin } else { Kind::ZombifiedPiglin };
        let id = self.convert_to(m, to, true);
        if let Some(&i) = self.ents.ix.get(&id) {
            if let Some(mut z) = self.ents.mobs[i].take() {
                if to == Kind::Zoglin && z.baby { super::hoglin::zoglin_set_baby(&mut z, true); }
                self.mob_add_effect(&mut z, Inst::new(Eff::Nausea, 200, 0));
                self.ents.mobs[i] = Some(z);
            }
        }
    }
    /// LivingEntity.travel's fluid test with canStandOnFluid: a strider on lava travels as on the ground; FlyingMob.travel for the ghast.
    /// True when it handled the travel.
    pub fn neth_travel(&mut self, m: &mut Mob, input: [f64; 3]) -> bool {
        match m.kind {
            Kind::Strider if m.fh_lava > 0.0 && self.s.name(m.cell()[0], m.cell()[1], m.cell()[2]) == "lava" && !m.in_water => {
                let h = m.fh_lava;
                m.fh_lava = 0.0;
                self.travel(m, input);
                m.fh_lava = h;
                true
            }
            Kind::Ghast => {
                if m.in_water {
                    self.move_relative(m, 0.02, input); let v = m.vel; self.do_move(m, v);
                    let s = 0.8f32 as f64; m.vel = [m.vel[0] * s, m.vel[1] * s, m.vel[2] * s];
                } else if m.in_lava() {
                    self.move_relative(m, 0.02, input); let v = m.vel; self.do_move(m, v);
                    m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.5, m.vel[2] * 0.5];
                } else {
                    let fr = |srv: &Server, m: &Mob| if m.ground { srv.bf(srv.on_pos(m, 0.500001)).friction * 0.91 } else { 0.91f32 };
                    let f = fr(self, m);
                    let g = 0.16277137f32 / (f * f * f);
                    let f = fr(self, m);
                    self.move_relative(m, if m.ground { 0.1 * g } else { 0.02 }, input);
                    let v = m.vel; self.do_move(m, v);
                    m.vel = [m.vel[0] * f as f64, m.vel[1] * f as f64, m.vel[2] * f as f64];
                }
                true
            }
            _ => false,
        }
    }
    /// The extra collision of a strider: LiquidBlock.getCollisionShape's STABLE_SHAPE (the lower half) for a lava source the strider is above
    /// (its bottom over the half, 1e-5 slack) under a cell that is not lava (EntityCollisionContext.canStandOnFluid).
    pub fn neth_lava_shapes(&self, m: &Mob, q: &[f64; 6]) -> Vec<[f64; 6]> {
        if m.kind != Kind::Strider { return vec![]; }
        let mut out = vec![];
        for x in q[0].floor() as i32..=q[3].floor() as i32 { for y in q[1].floor() as i32..=q[4].floor() as i32 { for z in q[2].floor() as i32..=q[5].floor() as i32 {
            if self.s.name(x, y, z) != "lava" || self.s.name(x, y + 1, z) == "lava" { continue; }
            if self.s.blk(x, y, z).and_then(|b| self.d.prop_any(b, "level")).as_deref() != Some("0") { continue; }
            if !(m.pos[1] > y as f64 + 0.5 - 1.0e-5f32 as f64) { continue; }
            out.push([x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 0.5, z as f64 + 1.0]);
        } } }
        out
    }
    /// Strider.checkFallDamage: in lava the fall is reset.
    pub fn neth_fall_reset(&self, m: &mut Mob) -> bool { if m.kind == Kind::Strider && m.in_lava() { m.fall = 0.0; return true; } false }
    /// LivingEntity.hurt wrapped by the types: Ghast (a reflected fireball: 1000), the piglins and hoglins (their AI's wasHurtBy after a
    /// counted hit by a living attacker), Zoglin (its attack target). Some(result) when the type decided it.
    pub fn neth_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        if get(m, |n| n.in_hurt, false) { return None; }
        let base = |srv: &mut Server, m: &mut Mob, f: f32| { st(m).in_hurt = true; let r = srv.mob_hurt(m, f, src); st(m).in_hurt = false; r };
        match m.kind {
            Kind::Ghast => {
                let reflected = src.direct.map_or(false, |d| self.ents.neth.balls.iter().any(|b| b.id == d && !b.small)) && src.attacker.map_or(false, |a| self.players.iter().any(|p| p.eid == a));
                if reflected { base(self, m, 1000.0); return Some(true); }
                None
            }
            k if brain_kind(k) => {
                let r = base(self, m, f);
                if r { if let Some(a) = src.attacker.and_then(|a| self.liv(a)) { self.neth_was_hurt_by(m, &a); } }
                Some(r)
            }
            _ => None,
        }
    }
    /// Whether the hurt in progress ignores fire immunity (Ghast.isInvulnerableTo: a reflected fireball).
    pub fn neth_bypass_fire(&self, m: &Mob) -> bool { m.kind == Kind::Ghast && get(m, |n| n.in_hurt, false) }
    fn neth_was_hurt_by(&mut self, m: &mut Mob, a: &super::Liv) {
        let Some(mut br) = m.brain.take() else { return };
        match m.kind {
            Kind::Piglin => super::piglin::was_hurt_by(self, m, &mut br, a),
            Kind::PiglinBrute => { if !a.kind.map_or(false, piglin_like) { super::piglin::maybe_retaliate(self, m, &mut br, a); } }
            Kind::Hoglin => super::hoglin::was_hurt_by(self, m, &mut br, a),
            Kind::Zoglin => super::hoglin::zoglin_hurt_by(self, m, &mut br, a),
            _ => {}
        }
        m.brain = Some(br);
    }
    /// Mob.doHurtTarget of the hoglins (HoglinBase.hurtAndThrowTarget). Some(result) when the type has its own.
    pub fn neth_hurt_target(&mut self, m: &mut Mob, t: &super::Liv) -> Option<bool> {
        if !hoglin_like(m.kind) { return None; }
        Some(super::hoglin::do_hurt_target(self, m, t))
    }
    /// Mob.dropCustomDeathLoot / dropEquipment of the types: Piglin's inventory, Strider's saddle.
    pub fn neth_death_loot(&mut self, m: &mut Mob) {
        if m.kind == Kind::Piglin { for it in std::mem::take(&mut st(m).inv) { self.spawn_at_item(m, it, 0.0); } }
        if m.kind == Kind::Strider && m.own.saddle { self.spawn_at(m, "saddle", 1, 0.0); }
    }
    /// The family's entity data (pairing: what is not at its default; afterwards the dirty values).
    pub fn neth_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let n = nv(m);
        let b = |out: &mut Vec<J>, k: i64, v: bool| if v || !all { out.push(e(k, "boolean", J::Bool(v))); };
        match m.kind {
            // Blaze.DATA_FLAGS_ID 16
            Kind::Blaze => { if n.charged || !all { out.push(e(16, "byte", J::n(n.charged as i64 as f64))); } }
            // Ghast.DATA_IS_CHARGING 16
            Kind::Ghast => b(&mut out, 16, n.charging),
            // AbstractPiglin.DATA_IMMUNE_TO_ZOMBIFICATION 16; Piglin DATA_BABY_ID 17, DATA_IS_CHARGING_CROSSBOW 18, DATA_IS_DANCING 19
            Kind::Piglin => { b(&mut out, 16, n.immune); b(&mut out, 17, m.baby); b(&mut out, 18, n.charging_xbow); b(&mut out, 19, n.dancing); }
            Kind::PiglinBrute => b(&mut out, 16, n.immune),
            // AgeableMob.DATA_BABY_ID 16; Hoglin DATA_IMMUNE_TO_ZOMBIFICATION 17
            Kind::Hoglin => { b(&mut out, 16, m.baby); b(&mut out, 17, n.immune); }
            // Zoglin.DATA_BABY_ID 16
            Kind::Zoglin => b(&mut out, 16, m.baby),
            // AgeableMob 16; Strider DATA_BOOST_TIME 17, DATA_SUFFOCATING 18, DATA_SADDLE_ID 19
            Kind::Strider => {
                b(&mut out, 16, m.baby);
                if m.own.boost_total != 0 || !all { out.push(e(17, "int", J::n(m.own.boost_total as f64))); }
                b(&mut out, 18, n.suffocating); b(&mut out, 19, m.own.saddle);
            }
            _ => {}
        }
        out
    }
    /// The family's readAdditionalSaveData: Ghast's ExplosionPower, the piglins' and hoglin's IsImmuneToZombification / TimeInOverworld,
    /// Piglin's IsBaby / CannotHunt / Inventory, Hoglin's CannotBeHunted, Strider's Saddle.
    pub fn neth_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let int = |k: &str| t.get(k).map(|v| v.int() as i32);
        if let Some(p) = int("ExplosionPower") { if m.kind == Kind::Ghast { st(m).power = p; } }
        if piglin_like(m.kind) || m.kind == Kind::Hoglin {
            st(m).immune = int("IsImmuneToZombification").unwrap_or(0) != 0;
            st(m).overworld = int("TimeInOverworld").unwrap_or(0);
        }
        match m.kind {
            Kind::Piglin => {
                let b = int("IsBaby").unwrap_or(0) != 0;
                if b != m.baby { self.set_baby(m, b); super::piglin::piglin_set_baby(m, b); }
                st(m).cannot_hunt = int("CannotHunt").unwrap_or(0) != 0;
                if let Some(crate::nbt::N::List(v)) = t.get("Inventory") {
                    let items: Vec<Item> = v.iter().filter_map(|x| {
                        let id = x.get("id").map_or("", |n| n.str()).trim_start_matches("minecraft:").to_string();
                        if id.is_empty() { return None; }
                        Some(Item::new(&id, x.get("count").map_or(1, |c| c.int() as u32)))
                    }).collect();
                    st(m).inv = items;
                }
            }
            Kind::Hoglin => st(m).cannot_be_hunted = int("CannotBeHunted").unwrap_or(0) != 0,
            Kind::Zoglin => { if int("IsBaby").unwrap_or(0) != 0 { super::hoglin::zoglin_set_baby(m, true); } }
            Kind::Strider => { m.own.saddle = int("Saddle").unwrap_or(0) != 0; }
            _ => {}
        }
    }
}

impl Server {
    /// Player.interactOn for the family's mobs that are not animals: Piglin.mobInteract (a gold ingot). True when it took the action.
    pub fn neth_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(&i) = self.ents.ix.get(&target) else { return false };
        if self.ents.mobs[i].as_ref().map_or(true, |m| m.kind != Kind::Piglin || !m.alive()) { return false; }
        let Some(mut m) = self.ents.mobs[i].take() else { return false };
        let r = self.piglin_interact(pi, &mut m, slot);
        self.ents.mobs[i] = Some(m);
        if r { self.sync(pi); }
        r
    }
    /// Strider.mobInteract: an unfed, saddled, empty strider takes the player (not sneaking); else Animal's (warped fungus), else the saddle.
    pub(super) fn strider_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        let food = super::breed::is_food(m.kind, held);
        let eid = self.players[pi].eid;
        if !food && m.own.saddle && self.passengers_of(m.id).is_empty() && !self.players[pi].sneak { self.start_riding(eid, m.id, false); return true; }
        if self.animal_mob_interact(pi, m, slot, held) { return true; }
        if held == "saddle" && m.alive() && !m.own.saddle && !m.baby { m.own.saddle = true; m.dirty.own = true; self.consume_hand(pi, slot, 1); return true; }
        false
    }
    /// FoodOnAStickItem.use for the warped fungus on a stick (ItemBasedSteering.boost of the strider ridden and controlled: 140 + nextInt(841)
    /// ticks; 1 damage, a fishing rod when it breaks). True when used.
    pub fn strider_boost(&mut self, pi: usize, slot: usize) -> bool {
        let eid = self.players[pi].eid;
        let Some(v) = self.vehicle_id(eid) else { return false };
        if self.controlling_passenger(v) != Some(eid) { return false; }
        let Some(m) = self.ents.get_mut(v) else { return false };
        if m.kind != Kind::Strider || m.own.boosting { return false; }
        m.own.boosting = true; m.own.boost_time = 0; m.own.boost_total = m.rng.next_int_b(841) + 140; m.dirty.own = true;
        let p = &mut self.players[pi];
        if p.gm != 1 { if let Some(it) = p.inv[slot].as_mut() { it.c.damage += 1; if it.c.damage >= 100 { p.inv[slot] = Some(Item::new("fishing_rod", 1)); } } }
        true
    }
}

/// Mob.getWalkTargetValue of the types (Hoglin: -1 near the repellent, 10 on crimson nylium, else 0; Strider: 10 for lava, -inf for
/// anything else while in lava; Ghast: Mob's 0). None: not ours.
pub fn walk_target(srv: &mut Server, m: &Mob, p: [i32; 3]) -> Option<f32> {
    match m.kind {
        Kind::Hoglin => {
            let near = m.brain.as_ref().and_then(|b| match b.get(super::brain::Mem::NearestRepellent) { Some(super::brain::MemVal::Pos(r)) => Some(*r), _ => None })
                .map_or(false, |r| { let d = [(r[0] - p[0]) as f64, (r[1] - p[1]) as f64, (r[2] - p[2]) as f64]; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 64.0 });
            Some(if near { -1.0 } else if srv.s.name(p[0], p[1] - 1, p[2]) == "crimson_nylium" { 10.0 } else { 0.0 })
        }
        Kind::Strider => Some(if srv.s.name(p[0], p[1], p[2]) == "lava" { 10.0 } else if m.in_lava() { f32::NEG_INFINITY } else { 0.0 }),
        Kind::Ghast => Some(0.0),
        _ => None,
    }
}
/// SpawnPlacementTypes.IN_LAVA for the strider (None: ON_GROUND, spawn.rs).
pub fn placement(srv: &Server, kind: Kind, p: [i32; 3]) -> Option<bool> {
    if kind != Kind::Strider { return None; }
    Some(srv.s.name(p[0], p[1], p[2]) == "lava")
}
/// BlockState.isValidSpawn of the block under `p` for the type (spawn.rs's rule), for Mob.checkMobSpawnRules.
fn valid_spawn_below(srv: &Server, kind: Kind, p: [i32; 3]) -> bool {
    use super::blocks::SpawnRule::*;
    let b = srv.bf([p[0], p[1] - 1, p[2]]);
    match b.spawn { Never | OcelotParrot | PolarBear => false, Always => true, FireImmune => kind.fire_immune(), Default => b.sturdy_up && b.light < 14 }
}
/// The spawn rules of the family's kinds: Blaze (checkAnyLightMonsterSpawnRules), Ghast (1 in 20 on the level's random), Piglin and
/// Hoglin (not on nether wart blocks), Strider (lava up to air), PiglinBrute and Zoglin (no registered rule). None: not ours.
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], reason: &str) -> Option<bool> {
    let spawner = matches!(reason, "spawner" | "trial_spawner");
    match kind {
        Kind::Blaze => Some(srv.difficulty != 0 && (spawner || valid_spawn_below(srv, kind, p))),
        Kind::Ghast => Some(srv.difficulty != 0 && srv.s.rt.random.next_int_b(20) == 0 && (spawner || valid_spawn_below(srv, kind, p))),
        Kind::Piglin | Kind::Hoglin => Some(srv.s.name(p[0], p[1] - 1, p[2]) != "nether_wart_block"),
        Kind::Strider => {
            let mut y = p[1];
            loop { y += 1; if srv.s.name(p[0], y, p[2]) != "lava" { break; } if y > p[1] + 512 { break; } }
            Some(srv.bf([p[0], y, p[2]]).air)
        }
        Kind::PiglinBrute | Kind::Zoglin => Some(true),
        _ => None,
    }
}
/// Mob.xpReward of the types (Blaze 10, PiglinBrute 20, a baby hoglin 3). None: the default.
pub fn xp_reward(m: &Mob) -> Option<i32> {
    match m.kind { Kind::Blaze => Some(10), Kind::PiglinBrute => Some(20), Kind::Hoglin if m.baby => Some(3), _ => None }
}
/// Mob.removeWhenFarAway of the types: Piglin and Hoglin despawn unless persistent (the Animal rule does not hold for the hoglin).
pub fn remove_when_far(m: &Mob) -> Option<bool> { match m.kind { Kind::Piglin | Kind::Hoglin => Some(!m.persistent), _ => None } }
/// Mob.getMaxSpawnClusterSize of the types (Ghast 1).
pub fn max_cluster(k: Kind) -> Option<i32> { if k == Kind::Ghast { Some(1) } else { None } }
/// Entity.isOnFire of the types: Blaze while charged, Strider never.
pub fn on_fire_flag(m: &Mob) -> Option<bool> { match m.kind { Kind::Blaze => Some(get(m, |n| n.charged, false)), Kind::Strider => Some(false), _ => None } }
/// The kinds' fireImmune that the box of a fireball needs (not a mob): the dimensions of the fireballs.
pub fn ball_dims(small: bool) -> (f32, f32) { if small { (0.3125, 0.3125) } else { (1.0, 1.0) } }
pub fn ball_bb(pos: [f64; 3], small: bool) -> [f64; 6] { let (w, h) = ball_dims(small); bb_of(pos, w, h) }
