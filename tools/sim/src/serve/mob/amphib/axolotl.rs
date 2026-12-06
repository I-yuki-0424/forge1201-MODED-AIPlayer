//! Axolotl and AxolotlAi (unit U8), and the behaviours the amphibians' brains share:
//!   CORE: LookAtTargetSink(45, 90), MoveToTargetSink, ValidatePlayDead, CountDownCooldownTicks(TEMPTATION_COOLDOWN_TICKS);
//!   IDLE: SetEntityLookTargetSometimes(player, 6, 30-60), AnimalMakeLove(AXOLOTL, 0.2, 2), RunOne(FollowTemptation 0.5 / 0.15,
//!         BabyFollowAdult 5-16 at 0.6 / 0.15), StartAttacking(NEAREST_ATTACKABLE unless breeding), TryFindWater(6, 0.15),
//!         Gate(WALK_TARGET absent, ORDERED, TRY_ALL: RandomStroll.swim(0.5), RandomStroll.stroll(0.15, false),
//!         SetWalkTargetFromLookTarget(water at the look target == in water, 0.5 / 0.15, 3), triggerIf(in water), triggerIf(on ground));
//!   FIGHT (ATTACK_TARGET): StopAttackingIfTargetInvalid(onStopAttacking: Regeneration to the player who killed it within 20),
//!         SetWalkTargetFromAttackTargetIfTargetOutOfReach(0.6 / 0.15), MeleeAttack(20), EraseMemoryIf(breeding, ATTACK_TARGET);
//!   PLAY_DEAD (PLAY_DEAD_TICKS): PlayDead (Regeneration 200 at the start), EraseMemoryIf(breeding, PLAY_DEAD_TICKS);
//!   updateActivity (HAS_HUNTING_COOLDOWN 2400 when a fight ends), the sensors (AxolotlAttackablesSensor: within 8, in water, a hunt target
//!   without cooldown or an always-hostile; TemptingSensor with AXOLOTL_FOOD), hurt's play-dead roll, the variants (common 4, rare blue 1 in
//!   1200 when bred), AxolotlGroupData (a baby when the group has 2), the bucket (Variant, Age, HuntingCooldown), breeding with a tropical
//!   fish bucket that leaves a water bucket, the air supply of 6000 drying out on land.
use super::super::brain::behavior::{Ctl, Order, Running, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MeleeAttack, MoveToTargetSink, SetEntityLookTargetSometimes, Speed, StartAttacking, StopAttackingIfTargetInvalid, WalkToAttackTarget};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker, WalkTarget};
use crate::serve::effect::{Eff, Inst};
use super::super::{dist2, Kind, Liv, Mob, Server};
use super::{get, st};
use MemSt::{Absent, Present, Registered};

const MEMS: [Mem; 20] = [Mem::BreedTarget, Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer,
    Mem::LookTarget, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::AttackTarget, Mem::AttackCoolingDown, Mem::NearestVisibleAdult, Mem::HurtByEntity,
    Mem::PlayDeadTicks, Mem::NearestAttackable, Mem::TemptingPlayer, Mem::TemptationCooldownTicks, Mem::IsTempted, Mem::HasHuntingCooldown, Mem::IsPanicking];

/// Entity.isInWaterOrBubble of a living entity (a player: water at its feet).
pub fn liv_in_water(srv: &Server, l: &Liv) -> bool {
    if let Some(m) = srv.ents.get(l.id) { return m.in_water || srv.bf(m.cell()).bubble; }
    let c = [l.pos[0].floor() as i32, l.pos[1].floor() as i32, l.pos[2].floor() as i32];
    srv.bf(c).fluid == 1 || srv.bf(c).bubble
}
pub fn wet(srv: &Server, m: &Mob) -> bool { m.in_water || srv.bf(m.cell()).bubble }
/// EntityTypeTags.AXOLOTL_HUNT_TARGETS and AXOLOTL_ALWAYS_HOSTILES.
pub fn hunt_target(k: Kind) -> bool { matches!(k, Kind::TropicalFish | Kind::Pufferfish | Kind::Salmon | Kind::Cod | Kind::Squid | Kind::GlowSquid | Kind::Tadpole) }
pub fn always_hostile(k: Kind) -> bool { matches!(k, Kind::Drowned | Kind::Guardian | Kind::ElderGuardian) }
/// BehaviorUtils.isBreeding.
fn breeding(br: &Brain) -> bool { br.has(Mem::BreedTarget) }
fn speed_mod(m: &Mob) -> f32 { if m.in_water { 0.5 } else { 0.15 } }
fn speed_chasing(m: &Mob) -> f32 { if m.in_water { 0.6 } else { 0.15 } }

/// Axolotl's constructor (WATER malus 0, the controls, air 6000) and AxolotlAi.makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    m.malus[super::super::blocks::Pt::Water as usize] = Some(0.0);
    m.air = 6000;
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Adult), Box::new(sensor::HurtBy), Box::new(Attackables { frog: false }),
        Box::new(Tempting { item: "tropical_fish_bucket", name: "axolotl_temptations" })];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), Ctl::shot(ValidatePlayDead), countdown(Mem::TemptationCooldownTicks)]);
    let follow = FollowTemptation::ctl(Speed::Of(speed_mod), 2.5);
    let baby = Ctl::shot(BabyFollowAdult { speed: Speed::Of(speed_chasing) });
    let run = Ctl::run_one(srv, vec![], vec![(follow, 1), (baby, 1)]);
    let gate = Ctl::gate(srv, vec![(Mem::WalkTarget, Absent)], vec![], Order::Ordered, Running::TryAll, vec![
        (Ctl::shot(Swim { speed: 0.5 }), 2), (super::super::brain::behaviors::RandomStroll::new(0.15, false), 2),
        (Ctl::shot(WalkFromLookWet), 3), (Ctl::shot(If(|s, m| wet(s, m))), 5), (Ctl::shot(If(|_, m| m.ground)), 5)]);
    br.add_activity_pairs(Act::Idle, vec![(0, SetEntityLookTargetSometimes::new(|l: &Liv| l.player.is_some(), 6.0, 30, 60)), (1, MakeLove::ctl(Kind::Axolotl, 0.2, 2)), (2, run),
        (3, Ctl::shot(StartAttacking { pred: |_, _| true, find: |_, m, br| { let _ = m; if breeding(br) { None } else { br.get_entity(Mem::NearestAttackable) } } })),
        (3, Ctl::shot(TryFindWater { range: 6, speed: 0.15, until: 0 })), (4, gate)]);
    let stop = Ctl::shot(StopAttackingIfTargetInvalid { invalid: |_, _, _| false, on_stop: on_stop_attacking, tired: true });
    br.add_activity_and_remove_memory_when_stopped(Act::Fight, 0, vec![stop, Ctl::shot(WalkToAttackTarget { speed: Speed::Of(speed_chasing) }), Ctl::shot(MeleeAttack { cooldown: 20 }),
        Ctl::shot(EraseIfBreeding(Mem::AttackTarget))], Mem::AttackTarget);
    br.add_activity_full(Act::PlayDead, vec![(0, Ctl::beh(vec![(Mem::PlayDeadTicks, Present), (Mem::HurtByEntity, Present)], 200, 200, PlayDead)), (1, Ctl::shot(EraseIfBreeding(Mem::PlayDeadTicks)))],
        vec![(Mem::PlayDeadTicks, Present)], vec![Mem::PlayDeadTicks]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(after_tick);
    m.brain = Some(Box::new(br));
}
/// Axolotl.customServerAiStep after the brain: AxolotlAi.updateActivity, then setPlayingDead from PLAY_DEAD_TICKS.
fn after_tick(_srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    let a = br.active_non_core();
    if a != Some(Act::PlayDead) {
        br.set_active_activity_to_first_valid(&[Act::PlayDead, Act::Fight, Act::Idle]);
        if a == Some(Act::Fight) && br.active_non_core() != Some(Act::Fight) { br.put_expiry(Mem::HasHuntingCooldown, MemVal::Bool(true), 2400); }
    }
    let pd = matches!(br.get(Mem::PlayDeadTicks), Some(MemVal::Int(i)) if *i > 0);
    if get(m, |x| x.playing_dead, false) != pd { st(m).playing_dead = pd; m.dirty.own = true; }
}
/// Axolotl.onStopAttacking: a dead target killed by a player within 20 of the axolotl gives that player the supporting effects.
fn on_stop_attacking(srv: &mut Server, m: &mut Mob, _br: &mut Brain, target: i32) {
    let Some(t) = srv.ents.get(target) else { return };
    if t.alive() { return; }
    let Some(by) = t.last_damage_by else { return };
    let Some(pi) = srv.players.iter().position(|p| p.eid == by) else { return };
    let b = m.bb();
    let pb = srv.player_liv(pi).bb();
    let r = 20.0;
    if pb[0] < b[3] + r && pb[3] > b[0] - r && pb[1] < b[4] + r && pb[4] > b[1] - r && pb[2] < b[5] + r && pb[5] > b[2] - r { apply_supporting_effects(srv, pi); }
}
/// Axolotl.applySupportingEffects: Regeneration 100 + the time left (at most 2400) unless it lasts longer than 2399, Mining Fatigue removed.
pub fn apply_supporting_effects(srv: &mut Server, pi: usize) {
    let cur = srv.players[pi].fx.get(Eff::Regeneration).cloned();
    if cur.as_ref().map_or(true, |i| i.ends_within(2399)) {
        let i = cur.map_or(0, |i| i.dur);
        srv.player_add_effect(pi, Inst::new(Eff::Regeneration, (100 + i).min(2400), 0));
    }
    srv.player_remove_effect(pi, Eff::MiningFatigue);
}

// ---- shared behaviours ----
pub(crate) fn countdown(mem: Mem) -> Ctl { Ctl::beh(vec![(mem, Present)], 60, 60, CountDown { mem }) }
/// CountDownCooldownTicks.
#[derive(Clone, Debug)]
pub(crate) struct CountDown { pub mem: Mem }
impl Task for CountDown {
    fn name(&self) -> &'static str { "CountDownCooldownTicks" }
    // unit DT12: CountDownCooldownTicks.timedOut is false (the behaviour runs until the memory reaches 0, not 60 ticks)
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { matches!(br.get(self.mem), Some(MemVal::Int(i)) if *i > 0) }
    fn tick(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { if let Some(MemVal::Int(i)) = br.get(self.mem).cloned() { br.put(self.mem, MemVal::Int(i - 1)); } }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(self.mem); }
}
/// BehaviorBuilder.triggerIf(predicate).
#[derive(Clone, Debug)]
pub(super) struct If(pub fn(&Server, &Mob) -> bool);
impl Trigger for If {
    fn name(&self) -> &'static str { "TriggerIf" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool { (self.0)(srv, m) }
}
/// EraseMemoryIf.create(BehaviorUtils::isBreeding, memory).
#[derive(Clone, Debug)]
pub(super) struct EraseIfBreeding(pub Mem);
impl Trigger for EraseIfBreeding {
    fn name(&self) -> &'static str { "EraseMemoryIf" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { if !br.has(self.0) || !breeding(br) { return false; } br.erase(self.0); true }
}
/// RandomStroll.swim(speed): BehaviorUtils.getRandomSwimmablePos(10, 7) while in water or a bubble column.
#[derive(Clone, Debug)]
pub(super) struct Swim { pub speed: f32 }
impl Trigger for Swim {
    fn name(&self) -> &'static str { "RandomStroll" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent)]) || !wet(srv, m) { return false; }
        let p = target_swim_pos(srv, m);
        br.set(Mem::WalkTarget, p.map(|v| MemVal::Walk(WalkTarget::vec(v, self.speed, 0))));
        true
    }
}
/// RandomStroll.getTargetSwimPos (unit DT12): getRandomSwimmablePos(1, 1) first, then the same direction stretched along the tiers
/// (3, 3), (5, 5), (6, 5), (7, 7), (10, 7) (no draws) while the point stays in a fluid; the last point in a fluid.
fn target_swim_pos(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    const TIERS: [[i32; 2]; 6] = [[1, 1], [3, 3], [5, 5], [6, 5], [7, 7], [10, 7]];
    let (mut v, mut v2): (Option<[f64; 3]>, Option<[f64; 3]>) = (None, None);
    for t in TIERS {
        v2 = match v {
            None => swimmable_pos(srv, m, t[0], t[1]),
            Some(p) => {
                // position().add(position().vectorTo(p).normalize().multiply(t0, t1, t0))
                let d = [p[0] - m.pos[0], p[1] - m.pos[1], p[2] - m.pos[2]];
                let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let n = if l < 1.0E-5f32 as f64 { [0.0; 3] } else { [d[0] / l, d[1] / l, d[2] / l] };
                Some([m.pos[0] + n[0] * t[0] as f64, m.pos[1] + n[1] * t[1] as f64, m.pos[2] + n[2] * t[0] as f64])
            }
        };
        let Some(q) = v2 else { return v };
        if srv.bf([q[0].floor() as i32, q[1].floor() as i32, q[2].floor() as i32]).fluid == 0 { return v; }
        v = v2;
    }
    v2
}
/// BehaviorUtils.getRandomSwimmablePos: DefaultRandomPos.getPos again (up to 10 more times) while the cell is not pathfindable in water.
fn swimmable_pos(srv: &mut Server, m: &mut Mob, i: i32, j: i32) -> Option<[f64; 3]> {
    let mut v = super::super::goals::default_random_pos(srv, m, i, j);
    let mut k = 0;
    while let Some(p) = v {
        let c = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
        if super::super::water::swim::pathfindable_water(srv.bf(c)) { break; }
        let go = k < 10; k += 1;
        if !go { break; }
        v = super::super::goals::default_random_pos(srv, m, i, j);
    }
    v
}
/// SetWalkTargetFromLookTarget with AxolotlAi.canSetWalkTargetFromLookTarget (water at the look target's cell == in water) and its speed.
#[derive(Clone, Debug)]
struct WalkFromLookWet;
impl Trigger for WalkFromLookWet {
    fn name(&self) -> &'static str { "SetWalkTargetFromLookTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent), (Mem::LookTarget, Present)]) { return false; }
        let Some(MemVal::Look(lt)) = br.get(Mem::LookTarget).cloned() else { return false };
        let Some(p) = lt.block_pos(srv) else { return false };
        if (srv.bf(p).fluid == 1) != wet(srv, m) { return false; }
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: lt, speed: speed_mod(m), close: 3 }));
        true
    }
}
/// TryFindWater.create(range, speed): out of water, the nearest water cell (withinManhattan) under air, else water not within 1.5; a 40-tick
/// wait between searches (22 when it is called again earlier).
#[derive(Clone, Debug)]
pub(super) struct TryFindWater { pub range: i32, pub speed: f32, pub until: i64 }
impl Trigger for TryFindWater {
    fn name(&self) -> &'static str { "TryFindWater" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Absent), (Mem::WalkTarget, Absent), (Mem::LookTarget, Registered)]) { return false; }
        let c = m.cell();
        if srv.bf(c).fluid == 1 { return false; }
        if t < self.until { self.until = t + 20 + 2; return true; }
        let (mut a, mut b) = (None, None);
        for p in super::within_manhattan(c, self.range, self.range, self.range) {
            if p[0] == c[0] && p[2] == c[2] { continue; }
            if srv.s.name(p[0], p[1], p[2]) != "water" { continue; }
            if srv.bf([p[0], p[1] + 1, p[2]]).air { a = Some(p); break; }
            if b.is_none() && !super::closer_to_center(p, m.pos, 1.5) { b = Some(p); }
        }
        if let Some(p) = a.or(b) {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p)));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: Tracker::block(p), speed: self.speed, close: 0 }));
        }
        self.until = t + 40;
        true
    }
}
/// AnimalPanic(speed): the panic damage or IS_PANICKING; a LandRandomPos (5, 4) walk target whenever the navigation is done (water first
/// when burning).
#[derive(Clone, Debug)]
pub(crate) struct Panic { pub speed: f32 }
impl Task for Panic {
    fn name(&self) -> &'static str { "AnimalPanic" }
    fn extra(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) -> bool {
        matches!(br.get(Mem::HurtBy), Some(MemVal::Damage { ty, .. }) if super::super::Src::env(ty).panic()) || br.has(Mem::IsPanicking)
    }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.put(Mem::IsPanicking, MemVal::Bool(true)); br.erase(Mem::WalkTarget); }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::IsPanicking); }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if !m.nav.is_done() { return; }
        let mut p = None;
        if m.on_fire() && srv.bf(m.cell()).empty {
            let two = (m.w as f64).ceil() as i32 == 2;
            let w = |q: [i32; 3]| srv.bf(q).fluid == 1;
            p = super::find_closest(m.cell(), 5, 1, |q| if two { w(q) && w([q[0] + 1, q[1], q[2]]) && w([q[0], q[1], q[2] + 1]) && w([q[0] + 1, q[1], q[2] + 1]) } else { w(q) })
                .map(|q| [q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5]);
        }
        let p = p.or_else(|| super::super::goals::land_random_pos(srv, m, 5, 4));
        if let Some(v) = p { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, self.speed, 0))); }
    }
}
pub(crate) fn panic_ctl(speed: f32) -> Ctl { Ctl::beh(vec![(Mem::IsPanicking, Registered), (Mem::HurtBy, Registered)], 100, 120, Panic { speed }) }
/// FollowTemptation(speed, closeEnough): walk to the tempting player, stop within closeEnough (2.5 for every kind here).
#[derive(Clone, Debug)]
pub(crate) struct FollowTemptation { pub speed: Speed, pub close: f64 }
impl FollowTemptation {
    pub fn ctl(speed: Speed, close: f64) -> Ctl {
        Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::TemptationCooldownTicks, Absent), (Mem::IsTempted, Registered),
            (Mem::TemptingPlayer, Present), (Mem::BreedTarget, Absent), (Mem::IsPanicking, Absent)], 60, 60, FollowTemptation { speed, close })
    }
}
impl Task for FollowTemptation {
    fn name(&self) -> &'static str { "FollowTemptation" }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { br.has(Mem::TemptingPlayer) && !br.has(Mem::BreedTarget) && !br.has(Mem::IsPanicking) }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.put(Mem::IsTempted, MemVal::Bool(true)); }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) {
        br.put(Mem::TemptationCooldownTicks, MemVal::Int(100)); br.put(Mem::IsTempted, MemVal::Bool(false)); br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget);
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(p) = br.get_entity(Mem::TemptingPlayer).and_then(|p| srv.liv(p)) else { return };
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: p.id, eye: true }));
        if dist2(m.pos, p.pos) < self.close * self.close { br.erase(Mem::WalkTarget); }
        else { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(p.id, self.speed.at(m), 2))); }
    }
}
/// BabyFollowAdult.create(UniformInt(5, 16), speed).
#[derive(Clone, Debug)]
pub(crate) struct BabyFollowAdult { pub speed: Speed }
impl Trigger for BabyFollowAdult {
    fn name(&self) -> &'static str { "BabyFollowAdult" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleAdult, Present), (Mem::LookTarget, Registered), (Mem::WalkTarget, Absent)]) || !m.baby { return false; }
        let Some(a) = br.get_entity(Mem::NearestVisibleAdult).and_then(|a| srv.liv(a)) else { return false };
        let d = dist2(m.pos, a.pos);
        if d < 17.0 * 17.0 && !(d < 25.0) {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: a.id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(a.id, self.speed.at(m), 4)));
            return true;
        }
        false
    }
}
/// AnimalMakeLove(type, speed, closeEnough): a calf (or the egg / spawn) 60 + nextInt(50) ticks after the start.
#[derive(Clone, Debug)]
pub(crate) struct MakeLove { pub kind: Kind, pub speed: f32, pub close: i32, pub at: i64 }
impl MakeLove {
    pub fn ctl(kind: Kind, speed: f32, close: i32) -> Ctl {
        Ctl::beh(vec![(Mem::NearestVisibleLivingEntities, Present), (Mem::BreedTarget, Absent), (Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::IsPanicking, Registered)], 350, 350,
            MakeLove { kind, speed, close, at: 0 })
    }
    fn partner(&self, srv: &Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
        let k = self.kind;
        sensor::visible_find_closest(srv, m, br, &mut |s, me, l| l.kind == Some(k) && s.ents.get(l.id).map_or(false, |o| s.can_mate(me, o) && !s.is_panicking(o)))
    }
    fn lock(&self, srv: &mut Server, br: &mut Brain, me: i32, other: i32) {
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: other, eye: true }));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(other, self.speed, self.close)));
        if let Some(ob) = srv.ents.get_mut(other).and_then(|o| o.brain.as_mut()) {
            ob.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: me, eye: true }));
            ob.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(me, self.speed, self.close)));
        }
    }
}
impl Task for MakeLove {
    fn name(&self) -> &'static str { "AnimalMakeLove" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { m.own.in_love > 0 && self.partner(srv, m, br).is_some() }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some(o) = self.partner(srv, m, br) else { return };
        br.put(Mem::BreedTarget, MemVal::Entity(o));
        let me = m.id;
        if let Some(ob) = srv.ents.get_mut(o).and_then(|x| x.brain.as_mut()) { ob.put(Mem::BreedTarget, MemVal::Entity(me)); }
        self.lock(srv, br, me, o);
        self.at = t + (60 + m.rng.next_int_b(50)) as i64;
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return false };
        let Some(om) = srv.ents.get(o) else { return false };
        if om.kind != self.kind || !om.alive() || !srv.can_mate(m, om) || srv.is_panicking(om) || srv.is_panicking(m) { return false; }
        sensor::visible_contains(srv, m, br, o) && t <= self.at
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return };
        self.lock(srv, br, m.id, o);
        let Some(p) = srv.ent_pos(o) else { return };
        if dist2(m.pos, p) < 9.0 && t >= self.at {
            br.erase(Mem::BreedTarget);
            if let Some(ob) = srv.ents.get_mut(o).and_then(|x| x.brain.as_mut()) { ob.erase(Mem::BreedTarget); }
            // Frog.spawnChildFromBreeding puts IS_PREGNANT into this brain: the brain is out of the mob while it ticks
            let frog = m.kind == Kind::Frog;
            srv.spawn_child_from_breeding(m, o);
            if frog { br.put(Mem::IsPregnant, MemVal::Unit); }
        }
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::BreedTarget); br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget); self.at = 0; }
}
/// TemptingSensor(item): the nearest player within 10 (non-combat, sight ignored) holding the item in either hand, not riding the mob.
#[derive(Clone, Debug)]
pub(crate) struct Tempting { pub item: &'static str, pub name: &'static str }
impl SensorImpl for Tempting {
    fn name(&self) -> &'static str { self.name }
    fn requires(&self) -> Vec<Mem> { vec![Mem::TemptingPlayer] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let c = super::super::goals::Cond { los: false, ..super::super::goals::Cond::non_combat(10.0) };
        let riders = srv.passengers_of(m.id);
        let item = self.item;
        let mut list: Vec<Liv> = (0..srv.players.len()).map(|pi| srv.player_liv(pi)).filter(|l| !l.spectator).collect();
        list.retain(|l| {
            let p = &srv.players[l.player.unwrap_or(0)];
            let has = |s: &crate::serve::items::Slot| s.as_ref().map_or(false, |i| i.id == item);
            srv.cond_test(m, &c, l) && dist2(l.pos, m.pos) < 100.0 && (has(p.held_item()) || has(&p.inv[45])) && !riders.contains(&l.id)
        });
        list.sort_by(|a, b| dist2(a.pos, m.pos).total_cmp(&dist2(b.pos, m.pos)));
        br.set(Mem::TemptingPlayer, list.first().map(|l| MemVal::Entity(l.id)));
    }
}
/// AxolotlAttackablesSensor / FrogAttackablesSensor (NearestVisibleLivingEntitySensor into NEAREST_ATTACKABLE).
#[derive(Clone, Debug)]
pub(super) struct Attackables { pub frog: bool }
impl SensorImpl for Attackables {
    fn name(&self) -> &'static str { if self.frog { "frog_attackables" } else { "axolotl_attackables" } }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestAttackable] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        if !br.has(Mem::NearestVisibleLivingEntities) { br.erase(Mem::NearestAttackable); return; }
        let cooldown = br.has(Mem::HasHuntingCooldown);
        let unreach: Vec<i32> = match br.get(Mem::UnreachableTongueTargets) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        let at = br.get_entity(Mem::AttackTarget);
        let frog = self.frog;
        // Sensor.isEntityAttackable for the visible ones (the sight test needs the mob mutable)
        let ids: Vec<i32> = match br.get(Mem::NearestVisibleLivingEntities) { Some(MemVal::Visible(v)) => v.ids.clone(), _ => vec![] };
        let mut ok = vec![];
        for id in ids { if let Some(l) = srv.liv(id) { if srv.cond_test(m, &sensor::conds(true, at != Some(id), true), &l) { ok.push(id); } } }
        let r = sensor::visible_find_closest(srv, m, br, &mut |s, me, l| {
            let Some(k) = l.kind else { return false };
            let attackable = ok.contains(&l.id);
            if frog { !cooldown && attackable && super::frog::can_eat(s, l) && !unreach.contains(&l.id) && dist2(l.pos, me.pos) < 100.0 }
            else { dist2(l.pos, me.pos) <= 64.0 && liv_in_water(s, l) && (always_hostile(k) || !cooldown && hunt_target(k)) && attackable }
        });
        br.set(Mem::NearestAttackable, r.map(MemVal::Entity));
    }
}
/// ValidatePlayDead: PLAY_DEAD_TICKS counts down; at 0 it and HURT_BY_ENTITY go and the default activity returns.
#[derive(Clone, Debug)]
struct ValidatePlayDead;
impl Trigger for ValidatePlayDead {
    fn name(&self) -> &'static str { "ValidatePlayDead" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let Some(MemVal::Int(i)) = br.get(Mem::PlayDeadTicks).cloned() else { return false };
        if i <= 0 { br.erase(Mem::PlayDeadTicks); br.erase(Mem::HurtByEntity); br.use_default_activity(); } else { br.put(Mem::PlayDeadTicks, MemVal::Int(i - 1)); }
        true
    }
}
/// PlayDead: in water; WALK_TARGET and LOOK_TARGET erased and Regeneration 200 at the start.
#[derive(Clone, Debug)]
struct PlayDead;
impl Task for PlayDead {
    fn name(&self) -> &'static str { "PlayDead" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { wet(srv, m) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { wet(srv, m) && br.has(Mem::PlayDeadTicks) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget);
        srv.mob_add_effect(m, Inst::new(Eff::Regeneration, 200, 0));
    }
}

impl Server {
    /// Axolotl.hurt before LivingEntity.hurt: 1 in 3 (level random), with nextInt(3) < damage or under half health, a survivable hit in
    /// water from an entity starts playing dead (PLAY_DEAD_TICKS 200).
    pub fn axolotl_hurt_pre(&mut self, m: &mut Mob, f: f32, src: &super::super::Src) {
        let g = m.hp;
        let r = &mut self.s.rt.random;
        if r.next_int_b(3) == 0 && ((r.next_int_b(3) as f32) < f || g / m.max_hp() < 0.5) && f < g && m.in_water && (src.attacker.is_some() || src.direct.is_some()) && !get(m, |a| a.playing_dead, false) {
            if let Some(br) = m.brain.as_mut() { br.put(Mem::PlayDeadTicks, MemVal::Int(200)); }
        }
    }
    /// Axolotl.finalizeSpawn: nothing from a bucket; else AxolotlGroupData of two common variants (a baby from the group's second on), then
    /// AgeableMob's. True: Mob.finalizeSpawn is skipped (BUCKET).
    pub fn axolotl_finalize(&mut self, m: &mut Mob, reason: &str, group: &mut Option<super::super::spawn::Group>) -> bool {
        if reason == "bucket" { return true; }
        let common = |r: &mut crate::jrand::JRandom| r.next_int_b(4);
        let (vars, count) = match *group {
            Some(super::super::spawn::Group::Axolotl { vars, count }) => (vars, count),
            _ => { let r = &mut self.s.rt.random; let a = common(r); let b = common(r); ([a, b], 0) }
        };
        let v = vars[self.s.rt.random.next_int_b(2) as usize];
        st(m).variant = v; m.dirty.own = true;
        if count >= 2 { self.set_age(m, -24000); }
        // AgeableMobGroupData(false): counted, never a baby roll
        *group = Some(super::super::spawn::Group::Axolotl { vars, count: count + 1 });
        false
    }
    /// Axolotl.getBreedOffspring: the rare variant 1 in 1200, else a parent's (nextBoolean), persistent.
    pub fn axolotl_offspring(&mut self, m: &mut Mob, o: &Mob) -> Mob {
        let mut c = self.new_mob(Kind::Axolotl, m.pos, 0.0);
        let v = if m.rng.next_int_b(1200) == 0 { 4 } else if m.rng.next_bool() { get(m, |a| a.variant, 0) } else { get(o, |a| a.variant, 0) };
        st(&mut c).variant = v; c.persistent = true;
        c
    }
}
