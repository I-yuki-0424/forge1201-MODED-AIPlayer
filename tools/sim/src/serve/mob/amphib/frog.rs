//! Frog, FrogAi, ShootTongue, Croak, Tadpole and TadpoleAi of vanilla 1.21.1 (unit U8):
//!   Frog CORE: AnimalPanic(2.0), LookAtTargetSink(45, 90), MoveToTargetSink, CountDownCooldownTicks(TEMPTATION, LONG_JUMP);
//!   IDLE (not mid-jump, not in water): SetEntityLookTargetSometimes, AnimalMakeLove(FROG), FollowTemptation(1.25), StartAttacking,
//!         TryFindLand(6, 1.0), RunOne(stroll 1.0, SetWalkTargetFromLookTarget(1.0, 3), Croak, triggerIf(onGround));
//!   SWIM (IS_IN_WATER): ... TryFindLand(8, 1.5), Gate(swim 0.75, stroll 1.0, from look, triggerIf(in water));
//!   LAY_SPAWN (IS_PREGNANT): ... TryFindLandNearWater(8, 1.0), TryLaySpawnOnWaterNearLand(frogspawn), RunOne(...);
//!   TONGUE (ATTACK_TARGET): StopAttackingIfTargetInvalid, ShootTongue (the path within 1.75 or the target goes to
//!         UNREACHABLE_TONGUE_TARGETS for 100 ticks; MOVE_TO_TARGET, CATCH_ANIMATION 6, EAT_ANIMATION 10: doHurtTarget, an eaten magma cube
//!         leaves the froglight of the frog's variant); updateActivity's order TONGUE, LAY_SPAWN, LONG_JUMP, SWIM, IDLE.
//!   Frog: the variant by biome (SPAWNS_COLD / WARM_VARIANT_FROGS), initMemories (LONG_JUMP_COOLDOWN_TICKS 100-140), canEat (slimes and magma
//!   cubes of size 1), spawnChildFromBreeding (IS_PREGNANT instead of a child), the WATER malus 4 and TRAPDOOR -1, the save data.
//!   Tadpole: AbstractFish (mob/water/) with its brain (AnimalPanic, FollowTemptation 1.25 with slime balls, swim 0.5), the age (24000
//!   ticks to a frog: Frog with CONVERSION, persistent), feeding with slime balls (AgeableMob.getSpeedUpSecondsWhenFeeding), the bucket.
//!   Frog.calculateFallDamage (5 less: mob/mod.rs).
//! The LONG_JUMP activity (LongJumpMidJump, LongJumpToPreferredBlock): frog_jump.rs (unit DT12). Not here: FrogspawnBlock's hatching.
use super::axolotl::{countdown, panic_ctl, wet, Attackables, FollowTemptation, If, MakeLove, Swim, Tempting};
use super::super::brain::behavior::{Ctl, Order, Running, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MoveToTargetSink, RandomStroll, SetEntityLookTargetSometimes, Speed, StartAttacking, StopAttackingIfTargetInvalid, WalkFromLook};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::super::{dist2, Kind, Liv, Mob, Server};
use super::{get, st};
use MemSt::{Absent, Present, Registered};

const FROG_MEMS: [Mem; 19] = [Mem::LookTarget, Mem::NearestVisibleLivingEntities, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::BreedTarget, Mem::LongJumpCooldownTicks,
    Mem::LongJumpMidJump, Mem::AttackTarget, Mem::TemptingPlayer, Mem::TemptationCooldownTicks, Mem::IsTempted, Mem::HurtBy, Mem::HurtByEntity, Mem::NearestAttackable, Mem::IsInWater,
    Mem::IsPregnant, Mem::IsPanicking, Mem::UnreachableTongueTargets];
const TADPOLE_MEMS: [Mem; 11] = [Mem::LookTarget, Mem::NearestVisibleLivingEntities, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::NearestVisibleAdult,
    Mem::TemptationCooldownTicks, Mem::IsTempted, Mem::TemptingPlayer, Mem::BreedTarget, Mem::IsPanicking];
/// Pose ids (Entity.DATA_POSE).
pub const STANDING: u8 = 0;
pub const CROAKING: u8 = 8;
pub const USING_TONGUE: u8 = 9;

/// Frog.canEat: EntityTypeTags.FROG_FOOD, a slime only at size 1.
pub fn can_eat(srv: &Server, l: &Liv) -> bool {
    match l.kind {
        Some(Kind::Slime) | Some(Kind::MagmaCube) => srv.ents.get(l.id).map_or(false, |m| super::super::cave::slime_size(m) == Some(1)),
        _ => false,
    }
}
fn set_pose(m: &mut Mob, p: u8) { if get(m, |a| a.pose, 0) != p { st(m).pose = p; m.dirty.own = true; } }
fn set_tongue(m: &mut Mob, t: Option<i32>) { if get(m, |a| a.tongue, None) != t { st(m).tongue = t; m.dirty.own = true; } }
fn not_breeding(_: &Server, _: &Mob) -> bool { true }
fn find_attackable(_: &mut Server, _: &mut Mob, br: &mut Brain) -> Option<i32> { if br.has(Mem::BreedTarget) { None } else { br.get_entity(Mem::NearestAttackable) } }
fn look_sometimes() -> Ctl { SetEntityLookTargetSometimes::new(|l: &Liv| l.player.is_some(), 6.0, 30, 60) }
fn start_attacking() -> Ctl { Ctl::shot(StartAttacking { pred: not_breeding, find: find_attackable }) }

/// Frog's constructor (FrogLookControl, the maluses, SmoothSwimmingMoveControl) and FrogAi.makeBrain.
pub fn frog_init(srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    m.malus[Pt::Water as usize] = Some(4.0); m.malus[Pt::Trapdoor as usize] = Some(-1.0);
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::HurtBy), Box::new(Attackables { frog: true }),
        Box::new(Tempting { item: "slime_ball", name: "frog_temptations" }), Box::new(sensor::InWater)];
    let mut br = Brain::new(srv, &FROG_MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![panic_ctl(2.0), LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), countdown(Mem::TemptationCooldownTicks), countdown(Mem::LongJumpCooldownTicks)]);
    let tempt = || FollowTemptation::ctl(Speed::Const(1.25), 2.5);
    let idle_run = Ctl::run_one(srv, vec![(Mem::WalkTarget, Absent)], vec![(RandomStroll::new(1.0, true), 1), (WalkFromLook::new(1.0, 3), 1), (croak(), 3), (Ctl::shot(If(|_, m| m.ground)), 2)]);
    br.add_activity_with_conditions(Act::Idle, vec![(0, look_sometimes()), (0, MakeLove::ctl(Kind::Frog, 1.0, 2)), (1, tempt()), (2, start_attacking()),
        (3, Ctl::shot(TryFindLand { range: 6, speed: 1.0, until: 0 })), (4, idle_run)], vec![(Mem::LongJumpMidJump, Absent), (Mem::IsInWater, Absent)]);
    let gate = Ctl::gate(srv, vec![(Mem::WalkTarget, Absent)], vec![], Order::Ordered, Running::TryAll, vec![(Ctl::shot(Swim { speed: 0.75 }), 1), (RandomStroll::new(1.0, true), 1),
        (WalkFromLook::new(1.0, 3), 1), (Ctl::shot(If(|s, m| wet(s, m))), 5)]);
    br.add_activity_with_conditions(Act::Swim, vec![(0, look_sometimes()), (1, tempt()), (2, start_attacking()), (3, Ctl::shot(TryFindLand { range: 8, speed: 1.5, until: 0 })), (5, gate)],
        vec![(Mem::LongJumpMidJump, Absent), (Mem::IsInWater, Present)]);
    let lay_run = Ctl::run_one(srv, vec![], vec![(RandomStroll::new(1.0, true), 2), (WalkFromLook::new(1.0, 3), 1), (croak(), 2), (Ctl::shot(If(|_, m| m.ground)), 1)]);
    br.add_activity_with_conditions(Act::LaySpawn, vec![(0, look_sometimes()), (1, start_attacking()), (2, Ctl::shot(TryFindLandNearWater { range: 8, speed: 1.0, until: 0 })),
        (3, Ctl::shot(TryLaySpawn)), (4, lay_run)], vec![(Mem::LongJumpMidJump, Absent), (Mem::IsPregnant, Present)]);
    super::frog_jump::add_activity(&mut br);                                   // the LONG_JUMP activity (unit DT12)
    br.add_activity_and_remove_memory_when_stopped(Act::Tongue, 0, vec![StopAttackingIfTargetInvalid::new(),
        Ctl::beh(vec![(Mem::WalkTarget, Absent), (Mem::LookTarget, Registered), (Mem::AttackTarget, Present), (Mem::IsPanicking, Absent)], 100, 100, ShootTongue::default())], Mem::AttackTarget);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|_, _, br| br.set_active_activity_to_first_valid(&[Act::Tongue, Act::LaySpawn, Act::LongJump, Act::Swim, Act::Idle]));
    m.brain = Some(Box::new(br));
}
/// Tadpole's brain (TadpoleAi.makeBrain); its AbstractFish goals come from mob/water/.
pub fn tadpole_init(srv: &mut Server, m: &mut Mob) {
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players), Box::new(sensor::HurtBy),
        Box::new(Tempting { item: "slime_ball", name: "frog_temptations" })];
    let mut br = Brain::new(srv, &TADPOLE_MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![panic_ctl(2.0), LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), countdown(Mem::TemptationCooldownTicks)]);
    let gate = Ctl::gate(srv, vec![(Mem::WalkTarget, Absent)], vec![], Order::Ordered, Running::TryAll, vec![(Ctl::shot(Swim { speed: 0.5 }), 2), (WalkFromLook::new(0.5, 3), 3),
        (Ctl::shot(If(|s, m| wet(s, m))), 5)]);
    br.add_activity_pairs(Act::Idle, vec![(0, look_sometimes()), (1, FollowTemptation::ctl(Speed::Const(1.25), 2.5)), (2, gate)]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|_, _, br| br.set_active_activity_to_first_valid(&[Act::Idle]));
    m.brain = Some(Box::new(br));
    m.amph = Some(Box::default());
}

fn croak() -> Ctl { Ctl::beh(vec![(Mem::WalkTarget, Absent)], 100, 100, Croak { counter: 0 }) }
/// Croak: on land the CROAKING pose for 60 ticks.
#[derive(Clone, Debug)]
struct Croak { counter: i32 }
impl Task for Croak {
    fn name(&self) -> &'static str { "Croak" }
    fn extra(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { get(m, |a| a.pose, 0) == STANDING }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { self.counter < 60 }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { if !(m.in_water || m.in_lava()) { set_pose(m, CROAKING); self.counter = 0; } }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { set_pose(m, STANDING); }
    fn tick(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) { self.counter += 1; }
}
/// TryFindLand.create(range, speed): in water, the first dry cell (withinManhattan, not the own column) with a sturdy top below; 60 ticks
/// between searches.
#[derive(Clone, Debug)]
struct TryFindLand { range: i32, speed: f32, until: i64 }
impl Trigger for TryFindLand {
    fn name(&self) -> &'static str { "TryFindLand" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Absent), (Mem::WalkTarget, Absent), (Mem::LookTarget, Registered)]) { return false; }
        let c = m.cell();
        if srv.bf(c).fluid != 1 { return false; }
        if t < self.until { self.until = t + 60; return true; }
        for p in super::within_manhattan(c, self.range, self.range, self.range) {
            if p[0] == c[0] && p[2] == c[2] { continue; }
            let b = srv.bf(p);
            if srv.s.name(p[0], p[1], p[2]) != "water" && b.fluid == 0 && b.empty && srv.bf([p[0], p[1] - 1, p[2]]).sturdy_up {
                br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p)));
                br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: Tracker::block(p), speed: self.speed, close: 1 }));
                break;
            }
        }
        self.until = t + 60;
        true
    }
}
/// TryFindLandNearWater.create(range, speed): out of water, a free cell over a block with a side cell of air over water; 40 ticks between.
#[derive(Clone, Debug)]
struct TryFindLandNearWater { range: i32, speed: f32, until: i64 }
impl Trigger for TryFindLandNearWater {
    fn name(&self) -> &'static str { "TryFindLandNearWater" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Absent), (Mem::WalkTarget, Absent), (Mem::LookTarget, Registered)]) { return false; }
        let c = m.cell();
        if srv.bf(c).fluid == 1 { return false; }
        if t < self.until { self.until = t + 40; return true; }
        'outer: for p in super::within_manhattan(c, self.range, self.range, self.range) {
            if p[0] == c[0] && p[2] == c[2] { continue; }
            if !srv.bf(p).empty || srv.bf([p[0], p[1] - 1, p[2]]).empty { continue; }
            for d in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
                let q = [p[0] + d[0], p[1], p[2] + d[1]];
                if srv.bf(q).air && srv.s.name(q[0], q[1] - 1, q[2]) == "water" {
                    br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p)));
                    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: Tracker::block(p), speed: self.speed, close: 0 }));
                    break 'outer;
                }
            }
        }
        self.until = t + 40;
        true
    }
}
/// TryLaySpawnOnWaterNearLand.create(FROGSPAWN): on the ground out of water, frogspawn over a side water source (no top face) under air.
#[derive(Clone, Debug)]
struct TryLaySpawn;
impl Trigger for TryLaySpawn {
    fn name(&self) -> &'static str { "TryLaySpawnOnWaterNearLand" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Absent), (Mem::WalkTarget, Present), (Mem::IsPregnant, Present)]) { return false; }
        if m.in_water || !m.ground { return false; }
        let c = m.cell();
        let below = [c[0], c[1] - 1, c[2]];
        for d in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
            let q = [below[0] + d[0], below[1], below[2] + d[1]];
            let b = srv.bf(q);
            if !b.sturdy_up && b.fluid == 1 && b.source {
                let up = [q[0], q[1] + 1, q[2]];
                if srv.bf(up).air {
                    let s = srv.d.bid("frogspawn");
                    crate::redstone::level_set(&mut srv.s, up, s, 3);
                    br.erase(Mem::IsPregnant);
                    return true;
                }
            }
        }
        true
    }
}
/// ShootTongue: MOVE_TO_TARGET (a walk target at 2.0 renewed every 10 ticks, the tongue within 1.75), CATCH_ANIMATION (6 ticks, the target
/// pulled at 0.75), EAT_ANIMATION (doHurtTarget, the eaten one removed), DONE.
#[derive(Clone, Debug, Default)]
struct ShootTongue { state: u8, timer: i32, counter: i32, at: [f64; 3] }
const MOVE: u8 = 0;
const CATCH: u8 = 1;
const EAT: u8 = 2;
const DONE: u8 = 3;
impl ShootTongue {
    fn unreachable(br: &mut Brain, id: i32) {
        let mut list = match br.get(Mem::UnreachableTongueTargets) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        let fresh = !list.contains(&id);
        if list.len() == 5 && fresh { list.remove(0); }
        if fresh { list.push(id); }
        br.put_expiry(Mem::UnreachableTongueTargets, MemVal::Entities(list), 100);
    }
}
impl Task for ShootTongue {
    fn name(&self) -> &'static str { "ShootTongue" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
        let ok = srv.create_path_entity(m, &l, 0).map_or(false, |p| p.dist_to_target < 1.75);
        if !ok { br.erase(Mem::AttackTarget); ShootTongue::unreachable(br, l.id); }
        ok && get(m, |a| a.pose, 0) != CROAKING && can_eat(srv, &l)
    }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { br.has(Mem::AttackTarget) && self.state != DONE && !br.has(Mem::IsPanicking) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return };
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: l.id, eye: true }));
        set_tongue(m, Some(l.id));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(l.pos, 2.0, 0)));
        self.counter = 10; self.state = MOVE;
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::AttackTarget); set_tongue(m, None); set_pose(m, STANDING); }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return };
        set_tongue(m, Some(l.id));
        match self.state {
            MOVE => {
                if dist2(l.pos, m.pos).sqrt() < 1.75 {
                    set_pose(m, USING_TONGUE);
                    let v = [m.pos[0] - l.pos[0], m.pos[1] - l.pos[1], m.pos[2] - l.pos[2]];
                    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    let v = if n < 1.0E-4 { [0.0; 3] } else { [v[0] / n * 0.75, v[1] / n * 0.75, v[2] / n * 0.75] };
                    if let Some(t) = srv.ents.get_mut(l.id) { t.vel = v; t.hurt_marked = true; }
                    self.at = l.pos; self.timer = 0; self.state = CATCH;
                } else if self.counter <= 0 {
                    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(l.pos, 2.0, 0)));
                    self.counter = 10;
                } else { self.counter -= 1; }
            }
            CATCH => { let t = self.timer; self.timer += 1; if t >= 6 { self.state = EAT; srv.frog_eat(m); } }
            EAT => { if self.timer >= 10 { self.state = DONE; } else { self.timer += 1; } }
            _ => {}
        }
    }
}

impl Server {
    /// ShootTongue.eatEntity: doHurtTarget on the tongue's target; a target it killed is removed at once (a magma cube leaves the froglight
    /// of the frog's variant, the magma_cube loot table's frog pools).
    fn frog_eat(&mut self, m: &mut Mob) {
        let Some(t) = get(m, |a| a.tongue, None) else { return };
        let Some(l) = self.liv(t) else { return };
        if !l.alive { return; }
        self.do_hurt_target(m, &l);
        let Some(tm) = self.ents.get_mut(t) else { return };
        if tm.alive() { return; }
        tm.removed = true;
        if l.kind == Some(Kind::MagmaCube) && self.rule("doMobLoot") {
            let id = ["ochre_froglight", "pearlescent_froglight", "verdant_froglight"][get(m, |a| a.frog_variant, 0).clamp(0, 2) as usize];
            if let Some(tm) = self.ents.get(t).cloned() { self.spawn_at_item(&tm, crate::serve::items::Item::new(id, 1), 0.0); }
        }
    }
    /// Frog.finalizeSpawn before AgeableMob's: the variant by biome (BiomeTags.SPAWNS_COLD / WARM_VARIANT_FROGS), FrogAi.initMemories
    /// (LONG_JUMP_COOLDOWN_TICKS UniformInt(100, 140) on the level's random).
    pub fn frog_finalize(&mut self, m: &mut Mob) {
        let b = self.ents.biomes.at(m.cell()).to_string();
        let v = if cold_biome(&b) { 2 } else if warm_biome(&b) { 1 } else { 0 };
        st(m).frog_variant = v; m.dirty.own = true;
        let j = self.s.rt.random.next_int_between_inclusive(100, 140);
        if let Some(br) = m.brain.as_mut() { br.put(Mem::LongJumpCooldownTicks, MemVal::Int(j)); }
    }
    /// Tadpole.setAge: at 24000 ticks the tadpole becomes a frog (finalizeSpawn CONVERSION, persistent) and is discarded.
    pub fn tadpole_set_age(&mut self, m: &mut Mob, i: i32) {
        st(m).age = i;
        if i < 24000 || m.removed { return; }
        let mut f = self.new_mob(Kind::Frog, m.pos, m.yaw);
        f.pitch = m.pitch; f.head = m.yaw; f.body = m.yaw;
        let mut g = None;
        self.finalize_spawn(&mut f, "conversion", &mut g);
        f.persistent = true;
        self.add_mob(f);
        m.removed = true;
    }
}
/// BiomeTags.SPAWNS_COLD_VARIANT_FROGS.
pub fn cold_biome(b: &str) -> bool {
    matches!(b, "snowy_plains" | "ice_spikes" | "frozen_peaks" | "jagged_peaks" | "snowy_slopes" | "frozen_ocean" | "deep_frozen_ocean" | "grove" | "deep_dark" | "frozen_river"
        | "snowy_taiga" | "snowy_beach" | "the_end" | "end_highlands" | "end_midlands" | "small_end_islands" | "end_barrens")
}
/// BiomeTags.SPAWNS_WARM_VARIANT_FROGS.
pub fn warm_biome(b: &str) -> bool {
    matches!(b, "desert" | "warm_ocean" | "jungle" | "sparse_jungle" | "bamboo_jungle" | "savanna" | "savanna_plateau" | "windswept_savanna" | "nether_wastes" | "warped_forest"
        | "crimson_forest" | "soul_sand_valley" | "basalt_deltas" | "badlands" | "eroded_badlands" | "wooded_badlands" | "mangrove_swamp")
}
