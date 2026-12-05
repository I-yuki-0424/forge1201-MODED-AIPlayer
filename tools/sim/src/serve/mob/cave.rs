//! The cave family of vanilla 1.21.1 (unit U3, docs/proposed/fabric-engine/unit-U3.md):
//!   EnderMan: registerGoals (FloatGoal, EndermanFreezeWhenLookedAt, MeleeAttackGoal, WaterAvoidingRandomStrollGoal 1.0 / 0.0, the look goals,
//!     EndermanLeaveBlockGoal, EndermanTakeBlockGoal with BlockTags.ENDERMAN_HOLDABLE and the mobGriefing rule; the targets
//!     EndermanLookForPlayerGoal (isLookingAtMe with the carved-pumpkin exception, the aggro delay, the teleports near and far),
//!     HurtByTargetGoal, NearestAttackableTargetGoal<Endermite>, ResetUniversalAngerTargetGoal), setTarget (the attacking speed 0.15, DATA_CREEPY,
//!     DATA_STARED_AT, targetChangeTime), NeutralMob anger (updatePersistentAnger in aiStep, PERSISTENT_ANGER_TIME 20-39 s), the water
//!     malus -1, isSensitiveToWater (LivingEntity.aiStep: drown damage 1 in water or a bubble column; no rain is modelled), customServerAiStep's
//!     daylight teleport, teleport() / teleportTowards / teleport(x, y, z) with LivingEntity.randomTeleport (entity event 46), hurt (projectiles
//!     and thrown potions: 64 teleport tries, clean water hurts; other damage without a living attacker: a teleport 9 times in 10),
//!     dropCustomDeathLoot (the carried block's drops with a silk-touch diamond axe), requiresCustomPersistence while carrying.
//!   Endermite: goals, lifetime (2400 ticks unless persistent), xpReward 3, yBodyRot = yRot, checkEndermiteSpawnRules.
//!   Silverfish: goals (SilverfishWakeUpFriendsGoal, SilverfishMergeWithStoneGoal with InfestedBlock.isCompatibleHostBlock /
//!     infestedStateByHost), hurt's notifyHurt (an attacker or ALWAYS_TRIGGERS_SILVERFISH), getWalkTargetValue 10 over a host block,
//!     checkSilverfishSpawnRules; InfestedBlock.spawnAfterBreak (a silverfish unless Silk Touch, doTileDrops), the infested effect's silverfish.
//!   CaveSpider: Spider's goals and climbing, poison on hit (7 s normal, 15 s hard), the empty finalizeSpawn.
//!   Bat: resting upside down (DATA_ID_FLAGS bit 0), customServerAiStep's flight and waking, tick's resting position, hurt wakes it, no
//!     pushing, getAmbientSound's resting draw, checkBatSpawnRules with the Halloween rule (vanilla reads the system clock: here SIM_DATE=MM-DD,
//!     default no Halloween).
//!   The weaving effect's cobwebs (WeavingMobEffect.onMobRemoved). Slimes and magma cubes: slime.rs; phantoms and PhantomSpawner: phantom.rs.
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::attr::Op;
use super::blocks::Pt;
use super::goals::{self, reduced, Cond, Tgt, Want, G};
use super::{clip, Kind, Liv, Mob, Server, Src};
use crate::jrand::{mth_cos, mth_sin};
use crate::json::J;
use std::collections::HashMap;

/// The family state a cave mob carries.
#[derive(Clone, Debug, Default)]
pub struct Cave {
    /// EnderMan: DATA_CARRY_STATE (a state id), DATA_CREEPY, DATA_STARED_AT, targetChangeTime; the target setTarget last saw (`synced`);
    /// inside the wrapped hurt.
    pub carried: Option<u16>, pub creepy: bool, pub stared: bool, pub target_change: i32, pub synced: Option<i32>, pub in_hurt: bool,
    /// Endermite: life.
    pub life: i32,
    /// Silverfish: SilverfishWakeUpFriendsGoal.lookForFriends (notifyHurt sets it from hurt).
    pub friends: i32,
    /// Slime: ID_SIZE, wasOnGround, squish, targetSquish; SlimeMoveControl's yRot, jumpDelay, isAggressive.
    pub size: i32, pub was_ground: bool, pub squish: f32, pub target_squish: f32, pub mv_yrot: f32, pub jump_delay: i32, pub mv_aggr: bool,
    /// Phantom: anchorPoint, moveTargetPoint, attackPhase (SWOOP), PhantomMoveControl.speed.
    pub anchor: [i32; 3], pub move_target: [f64; 3], pub swoop: bool, pub ph_speed: f32,
    /// Bat: DATA_ID_FLAGS bit 0 (resting), targetPosition.
    pub resting: bool, pub bat_target: Option<[i32; 3]>,
    /// Entity.isInPowderSnow of the last tick (wasInPowderSnow), for ClimbOnTopOfPowderSnowGoal.
    pub was_powder: bool,
}

/// The level's state of the family: PhantomSpawner.nextTick; Stats.TIME_SINCE_REST per player (by entity id) and who was dead last tick.
#[derive(Clone, Debug, Default)]
pub struct Store { pub phantom_next: i32, pub rest: HashMap<i32, i32>, pub dead: HashMap<i32, bool> }

/// What a family target goal looks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CW { Endermite, SlimePlayer, Golem }

/// The family's goals (goals.rs `G::Cave`).
#[derive(Clone, Debug)]
pub enum GC {
    /// EndermanFreezeWhenLookedAt (its target).
    Freeze { target: Option<i32> },
    LeaveBlock, TakeBlock,
    /// EndermanLookForPlayerGoal: TargetGoal's state, pendingTarget, the found target, aggroTime, teleportTime.
    LookForPlayer { t: Tgt, pending: Option<i32>, target: Option<i32>, aggro: i32, teleport: i32 },
    /// NearestAttackableTargetGoal of another class or with a selector (randomInterval).
    Target { t: Tgt, want: CW, interval: i32, target: Option<i32> },
    ClimbPowder,
    WakeFriends,
    /// SilverfishMergeWithStoneGoal (RandomStrollGoal 1.0 / 10): selectedDirection, doMerge, the wanted position.
    Merge { dir: usize, merge: bool, want: [f64; 3] },
    SlimeFloat, SlimeAttack { tired: i32 }, SlimeDirection { deg: f32, next: i32 }, SlimeKeepJumping,
    PhantomStrategy { next_sweep: i32 }, PhantomSweep { scared: bool, cat_tick: i32 }, PhantomCircle { angle: f32, distance: f32, height: f32, clockwise: f32 },
    PhantomTarget { next_scan: i32 },
}
impl GC {
    pub fn flags(&self) -> u8 {
        use goals::{JUMP, LOOK, MOVE, TARGET};
        match self {
            GC::Freeze { .. } => JUMP | MOVE, GC::LeaveBlock | GC::TakeBlock | GC::WakeFriends => 0,
            GC::LookForPlayer { .. } | GC::Target { .. } => TARGET, GC::ClimbPowder => JUMP, GC::Merge { .. } => MOVE,
            GC::SlimeFloat | GC::SlimeKeepJumping => JUMP | MOVE, GC::SlimeAttack { .. } | GC::SlimeDirection { .. } => LOOK,
            GC::PhantomStrategy { .. } | GC::PhantomTarget { .. } => 0, GC::PhantomSweep { .. } | GC::PhantomCircle { .. } => MOVE,
        }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GC::ClimbPowder | GC::SlimeFloat | GC::SlimeAttack { .. }) }
}

/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { k.family() == super::Fam::Cave }
pub fn slime_like(k: Kind) -> bool { matches!(k, Kind::Slime | Kind::MagmaCube) }
/// The type's class extends Monster (Slime, MagmaCube and Phantom do not: no Monster.aiStep, no isDarkEnoughToSpawn).
pub fn monster_class(k: Kind) -> bool { !matches!(k, Kind::Slime | Kind::MagmaCube | Kind::Phantom) }
/// InfestedBlock.isCompatibleHostBlock: the host blocks and their infested blocks.
pub const INFESTED: [(&str, &str); 7] = [("stone", "infested_stone"), ("cobblestone", "infested_cobblestone"), ("stone_bricks", "infested_stone_bricks"),
    ("cracked_stone_bricks", "infested_cracked_stone_bricks"), ("mossy_stone_bricks", "infested_mossy_stone_bricks"), ("chiseled_stone_bricks", "infested_chiseled_stone_bricks"),
    ("deepslate", "infested_deepslate")];
pub fn is_host(n: &str) -> bool { INFESTED.iter().any(|e| e.0 == n) }
pub fn is_infested(n: &str) -> bool { INFESTED.iter().any(|e| e.1 == n) }
/// BlockTags.ENDERMAN_HOLDABLE (#small_flowers, #dirt and the listed blocks).
pub fn holdable(n: &str) -> bool {
    matches!(n, "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy" | "cornflower"
        | "lily_of_the_valley" | "wither_rose" | "torchflower" | "dirt" | "grass_block" | "podzol" | "coarse_dirt" | "mycelium" | "rooted_dirt" | "moss_block" | "mud"
        | "muddy_mangrove_roots" | "sand" | "red_sand" | "gravel" | "brown_mushroom" | "red_mushroom" | "tnt" | "cactus" | "clay" | "pumpkin" | "carved_pumpkin" | "melon"
        | "crimson_fungus" | "crimson_nylium" | "crimson_roots" | "warped_fungus" | "warped_nylium" | "warped_roots")
}
/// BlockBehaviour.Properties.replaceable (BlockStateBase.canBeReplaced()).
pub fn replaceable(n: &str) -> bool {
    matches!(n, "air" | "cave_air" | "void_air" | "water" | "lava" | "short_grass" | "tall_grass" | "fern" | "large_fern" | "dead_bush" | "seagrass" | "tall_seagrass"
        | "fire" | "soul_fire" | "snow" | "vine" | "glow_lichen" | "light" | "structure_void" | "bubble_column" | "crimson_roots" | "warped_roots" | "nether_sprouts"
        | "hanging_roots")
}
/// Bat.isHalloween: vanilla reads LocalDate.now(); the server takes SIM_DATE (MM-DD) so a run does not depend on the clock: no date, no Halloween.
pub fn halloween() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(halloween_env)
}
fn halloween_env() -> bool {
    let Ok(v) = std::env::var("SIM_DATE") else { return false };
    let mut it = v.split('-').filter_map(|x| x.trim().parse::<i32>().ok());
    let (Some(j), Some(i)) = (it.next(), it.next()) else { return false };
    j == 10 && i >= 20 || j == 11 && i <= 3
}
/// Entity.calculateViewVector(xRot, yRot).
pub fn view_vector(pitch: f32, yaw: f32) -> [f64; 3] {
    let f = pitch * super::DEG; let g = -yaw * super::DEG;
    let (h, i, j, k) = (mth_cos(g), mth_sin(g), mth_cos(f), mth_sin(f));
    [(i * j) as f64, (-k) as f64, (h * j) as f64]
}
/// Vec3.normalize.
pub fn normalize(v: [f64; 3]) -> [f64; 3] { let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); if d < 1.0E-5 { [0.0; 3] } else { [v[0] / d, v[1] / d, v[2] / d] } }
/// MoveControl.rotlerp.
pub fn rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = super::wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }
/// Mob.lookAt(entity, yMax, xMax).
pub fn mob_look_at(m: &mut Mob, t: &Liv, f: f32, g: f32) {
    let d = t.pos[0] - m.pos[0]; let e = t.pos[2] - m.pos[2];
    let h = t.eye_y() - m.eye_y();
    let i = (d * d + e * e).sqrt();
    let j = crate::deg::to_deg(super::atan2(e, d)) - 90.0;
    let k = -(crate::deg::to_deg(super::atan2(h, i)));
    let rl = |a: f32, b: f32, h: f32| a + super::wrap(b - a).clamp(-h, h);
    m.pitch = rl(m.pitch, k, g); m.yaw = rl(m.yaw, j, f);
}
fn st(m: &mut Mob) -> &mut Cave { m.cave.get_or_insert_with(Box::default) }
fn cv(m: &Mob) -> Cave { m.cave.as_deref().cloned().unwrap_or_default() }

/// Mob.registerGoals of the family (and the constructors' state).
pub fn register(srv: &mut Server, m: &mut Mob) {
    m.cave = Some(Box::default());
    let fol = m.a.follow.value();
    let tg = |see: bool| Tgt { must_see: see, unseen_memory: 60, ..Tgt::default() };
    let near = |see: bool| G::Nearest { t: tg(see), want: Want::Player, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false };
    let hurt = |alert: bool| G::HurtBy { t: tg(true), ts: 0, alert };
    let look = |d: f32| G::LookAt { dist: d, prob: 0.02, at: None, time: 0 };
    let rl = || G::RandomLook { rx: 0.0, rz: 0.0, time: 0 };
    let melee = |speed: f64| G::Melee { speed, unseen: false, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false };
    let stroll = |s: f64, prob: f32| G::Stroll { speed: s, interval: 120, prob, want: [0.0; 3], force: false };
    let (g, t) = (&mut m.goals, &mut m.targets);
    match m.kind {
        Kind::Enderman => {
            g.add(0, G::Float); g.add(1, G::Cave(GC::Freeze { target: None })); g.add(2, melee(1.0)); g.add(7, stroll(1.0, 0.0)); g.add(8, look(8.0)); g.add(8, rl());
            g.add(10, G::Cave(GC::LeaveBlock)); g.add(11, G::Cave(GC::TakeBlock));
            t.add(1, G::Cave(GC::LookForPlayer { t: tg(false), pending: None, target: None, aggro: 0, teleport: 0 }));
            t.add(2, hurt(false));
            t.add(3, G::Cave(GC::Target { t: tg(true), want: CW::Endermite, interval: reduced(10), target: None }));
            t.add(4, G::ResetAnger { ts: 0 });
            m.malus[Pt::Water as usize] = Some(-1.0);
        }
        Kind::Endermite => {
            g.add(1, G::Float); g.add(1, G::Cave(GC::ClimbPowder)); g.add(2, melee(1.0)); g.add(3, stroll(1.0, 0.001)); g.add(7, look(8.0)); g.add(8, rl());
            t.add(1, hurt(true)); t.add(2, near(true));
        }
        Kind::Silverfish => {
            g.add(1, G::Float); g.add(1, G::Cave(GC::ClimbPowder)); g.add(3, G::Cave(GC::WakeFriends)); g.add(4, melee(1.0)); g.add(5, G::Cave(GC::Merge { dir: 0, merge: false, want: [0.0; 3] }));
            t.add(1, hurt(true)); t.add(2, near(true));
        }
        // Spider.registerGoals (goals.rs) serves the cave spider: never here
        Kind::Slime | Kind::MagmaCube => {
            g.add(1, G::Cave(GC::SlimeFloat)); g.add(2, G::Cave(GC::SlimeAttack { tired: 0 })); g.add(3, G::Cave(GC::SlimeDirection { deg: 0.0, next: 0 })); g.add(5, G::Cave(GC::SlimeKeepJumping));
            t.add(1, G::Cave(GC::Target { t: tg(true), want: CW::SlimePlayer, interval: reduced(10), target: None }));
            t.add(3, G::Cave(GC::Target { t: tg(true), want: CW::Golem, interval: reduced(10), target: None }));
            // the constructor: size 1 (ID_SIZE's default), fixupDimensions
            st(m).size = 1;
        }
        Kind::Phantom => {
            g.add(1, G::Cave(GC::PhantomStrategy { next_sweep: 0 })); g.add(2, G::Cave(GC::PhantomSweep { scared: false, cat_tick: 0 }));
            g.add(3, G::Cave(GC::PhantomCircle { angle: 0.0, distance: 0.0, height: 0.0, clockwise: 0.0 }));
            t.add(1, G::Cave(GC::PhantomTarget { next_scan: reduced(20) }));
            st(m).ph_speed = 0.1;
        }
        // Bat: no goals; the constructor rests it
        Kind::Bat => { st(m).resting = true; }
        _ => {}
    }
    let _ = srv;
}

// ---- the family's goals (goals.rs dispatches G::Cave here) ----
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GC) -> bool {
    match g {
        GC::Freeze { target } => {
            *target = m.target;
            let Some(pi) = target.and_then(|t| srv.players.iter().position(|p| p.eid == t)) else { return false };
            let l = srv.player_liv(pi);
            if super::dist2(l.pos, m.pos) > 256.0 { return false; }
            srv.looking_at_me(m, pi)
        }
        GC::LeaveBlock => cv(m).carried.is_some() && srv.rule("mobGriefing") && m.rng.next_int_b(reduced(2000)) == 0,
        GC::TakeBlock => cv(m).carried.is_none() && srv.rule("mobGriefing") && m.rng.next_int_b(reduced(20)) == 0,
        GC::LookForPlayer { pending, .. } => {
            let c = Cond::combat(m.a.follow.value());
            let at = m.pos;
            *pending = srv.nearest_player_where(m, &c, at, &|s: &Server, mm: &Mob, l: &Liv| s.anger_inducing(mm, l));
            pending.is_some()
        }
        GC::Target { want, interval, target, .. } => {
            if *interval > 0 && m.rng.next_int_b(*interval) != 0 { return false; }
            let c = Cond::combat(m.a.follow.value());
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            *target = match want {
                CW::Endermite => srv.nearest_mob(m, &c, eye, &|k| k == Kind::Endermite),
                CW::Golem => srv.nearest_mob(m, &c, eye, &|k| k == Kind::IronGolem),
                CW::SlimePlayer => { let y = m.pos[1]; srv.nearest_player_where(m, &c, eye, &|_s: &Server, _m: &Mob, l: &Liv| (l.pos[1] - y).abs() <= 4.0) }
            };
            target.is_some()
        }
        GC::ClimbPowder => {
            let c = cv(m);
            if !(c.was_powder || srv.cave_in_powder(m)) || !matches!(m.kind, Kind::Endermite | Kind::Silverfish) { return false; }
            let a = [m.cell()[0], m.cell()[1] + 1, m.cell()[2]];
            let id = srv.s.blk(a[0], a[1], a[2]).unwrap_or(srv.d.air);
            srv.s.name(a[0], a[1], a[2]) == "powder_snow" || crate::fluid::coll(&srv.d, id).is_empty()
        }
        GC::WakeFriends => cv(m).friends > 0,
        GC::Merge { dir, merge, want } => {
            if m.target.is_some() || !m.nav.is_done() { return false; }
            if srv.rule("mobGriefing") && m.rng.next_int_b(reduced(10)) == 0 {
                *dir = m.rng.next_int_b(6) as usize;
                let p = merge_cell(m, *dir);
                if is_host(srv.s.name(p[0], p[1], p[2])) { *merge = true; return true; }
            }
            *merge = false;
            // RandomStrollGoal.canUse (interval 10, checkNoActionTime)
            if m.no_action >= 100 || m.rng.next_int_b(reduced(10)) != 0 { return false; }
            match goals::default_random_pos(srv, m, 10, 7) { Some(p) => { *want = p; true } None => false }
        }
        GC::SlimeFloat => m.in_water || m.in_lava(),
        GC::SlimeAttack { .. } => m.target.and_then(|t| srv.liv(t)).map_or(false, |l| srv.can_attack_liv(&l)),
        GC::SlimeDirection { .. } => m.target.is_none() && (m.ground || m.in_water || m.in_lava() || m.fx.has(Eff::Levitation)),
        GC::SlimeKeepJumping => srv.vehicle_id(m.id).is_none(),
        GC::PhantomStrategy { .. } => srv.phantom_can_attack_target(m),
        GC::PhantomSweep { .. } => m.target.is_some() && cv(m).swoop,
        GC::PhantomCircle { .. } => m.target.is_none() || !cv(m).swoop,
        GC::PhantomTarget { next_scan } => srv.phantom_scan(m, next_scan),
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GC) -> bool {
    match g {
        GC::LookForPlayer { t, pending, target, .. } => {
            if let Some(p) = *pending {
                let Some(l) = srv.liv(p) else { return false };
                if !srv.anger_inducing(m, &l) { return false; }
                mob_look_at(m, &l, 10.0, 10.0);
                return true;
            }
            if let Some(tid) = *target {
                if let Some(l) = srv.liv(tid) {
                    let c = Cond { los: false, ..Cond::combat(-1.0) };
                    if srv.cond_test(m, &c, &l) { return true; }
                }
            }
            goals::target_continue(srv, m, t)
        }
        GC::Target { t, .. } => goals::target_continue(srv, m, t),
        GC::Merge { merge, .. } => !*merge && !m.nav.is_done(),
        GC::SlimeAttack { tired } => {
            let Some(l) = m.target.and_then(|t| srv.liv(t)) else { return false };
            if !srv.can_attack_liv(&l) { return false; }
            *tired -= 1; *tired > 0
        }
        GC::PhantomStrategy { .. } | GC::PhantomTarget { .. } => srv.phantom_can_attack_target(m),
        GC::PhantomSweep { scared, cat_tick } => srv.phantom_sweep_continue(m, scared, cat_tick),
        _ => can_use(srv, m, g),
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GC) {
    match g {
        GC::Freeze { .. } => m.nav.stop(),
        GC::LookForPlayer { aggro, teleport, .. } => { *aggro = reduced(5); *teleport = 0; if !cv(m).stared { st(m).stared = true; m.dirty.own = true; } }
        GC::Target { t, target, .. } => { m.target = *target; srv.ender_sync_target(m); t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        GC::Merge { dir, merge, want } => {
            if !*merge { let w = *want; srv.move_to_pos(m, w, 1.0); return; }
            let p = merge_cell(m, *dir);
            let n = srv.s.name(p[0], p[1], p[2]).to_string();
            if let Some(e) = INFESTED.iter().find(|e| e.0 == n) {
                let inf = srv.infested_state(p, e.1);
                crate::redstone::level_set(&mut srv.s, p, inf, 3);
                srv.ents.ev.push(super::track::Ev::Status(m.id, 20));
                m.removed = true;
            }
        }
        GC::SlimeAttack { tired } => *tired = reduced(300),
        GC::PhantomStrategy { next_sweep } => { *next_sweep = reduced(10); st(m).swoop = false; srv.phantom_anchor_above_target(m); }
        GC::PhantomCircle { angle, distance, height, clockwise } => {
            *distance = 5.0 + m.rng.next_float() * 10.0;
            *height = -4.0 + m.rng.next_float() * 9.0;
            *clockwise = if m.rng.next_bool() { 1.0 } else { -1.0 };
            super::phantom::circle_select_next(m, angle, *distance, *height, *clockwise);
        }
        _ => {}
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GC) {
    match g {
        GC::LookForPlayer { t, pending, .. } => { *pending = None; m.target = None; srv.ender_sync_target(m); t.target_mob = None; }
        GC::Target { t, .. } => { m.target = None; srv.ender_sync_target(m); t.target_mob = None; }
        GC::Merge { .. } => m.nav.stop(),
        GC::PhantomStrategy { .. } => srv.phantom_strategy_stop(m),
        GC::PhantomSweep { .. } => { m.target = None; st(m).swoop = false; }
        _ => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GC) {
    match g {
        GC::Freeze { target } => { if let Some(l) = target.and_then(|t| srv.liv(t)) { goals::set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, 40.0); } }
        GC::LeaveBlock => srv.ender_leave_block(m),
        GC::TakeBlock => srv.ender_take_block(m),
        GC::LookForPlayer { t, pending, target, aggro, teleport } => {
            if m.target.is_none() { *target = None; }
            if pending.is_some() {
                *aggro -= 1;
                if *aggro <= 0 {
                    *target = pending.take();
                    // NearestAttackableTargetGoal.start: setTarget, then TargetGoal.start
                    m.target = *target; srv.ender_sync_target(m);
                    t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0;
                }
            } else if let Some(tid) = *target {
                if srv.vehicle_id(m.id).is_none() {
                    if let Some(pi) = srv.players.iter().position(|p| p.eid == tid) {
                        let d = super::dist2(srv.players[pi].pos, m.pos);
                        if srv.looking_at_me(m, pi) {
                            if d < 16.0 { srv.ender_teleport(m); }
                            *teleport = 0;
                        } else if d > 256.0 {
                            let go = *teleport >= reduced(30);
                            *teleport += 1;
                            if go { let l = srv.player_liv(pi); if srv.ender_teleport_towards(m, &l) { *teleport = 0; } }
                        }
                    }
                }
            }
        }
        GC::ClimbPowder => m.jump_ctl = true,
        GC::WakeFriends => srv.silverfish_wake_friends(m),
        GC::SlimeFloat => { if m.rng.next_float() < 0.8 { m.jump_ctl = true; } slime_wanted(m, 1.2); }
        GC::SlimeKeepJumping => slime_wanted(m, 1.0),
        GC::SlimeAttack { .. } => {
            if let Some(l) = m.target.and_then(|t| srv.liv(t)) { mob_look_at(m, &l, 10.0, 10.0); }
            let deals = super::slime::deals_damage(m);
            let y = m.yaw; let c = st(m); c.mv_yrot = y; c.mv_aggr = deals;
        }
        GC::SlimeDirection { deg, next } => {
            *next -= 1;
            if *next <= 0 { *next = reduced(40 + m.rng.next_int_b(60)); *deg = m.rng.next_int_b(360) as f32; }
            let d = *deg; let c = st(m); c.mv_yrot = d; c.mv_aggr = false;
        }
        GC::PhantomStrategy { next_sweep } => srv.phantom_strategy_tick(m, next_sweep),
        GC::PhantomSweep { .. } => srv.phantom_sweep_tick(m),
        GC::PhantomCircle { angle, distance, height, clockwise } => srv.phantom_circle_tick(m, angle, distance, height, clockwise),
        _ => {}
    }
}
/// SlimeMoveControl.setWantedMovement.
fn slime_wanted(m: &mut Mob, d: f64) { m.mv.speed = d; m.mv.op = 1; }
/// SilverfishMergeWithStoneGoal's cell: BlockPos.containing(x, y + 0.5, z).relative(direction) (Direction.values order: down, up, north,
/// south, west, east).
fn merge_cell(m: &Mob, dir: usize) -> [i32; 3] {
    const D: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
    let d = D[dir.min(5)];
    [m.pos[0].floor() as i32 + d[0], (m.pos[1] + 0.5).floor() as i32 + d[1], m.pos[2].floor() as i32 + d[2]]
}

impl Server {
    // ---- the hooks of mob/mod.rs ----
    /// Mob.finalizeSpawn's overrides that run before the common part (Slime's size, Phantom's anchor and size); true when the type's
    /// finalizeSpawn does not call Mob's at all (CaveSpider: it returns the group untouched, no draws).
    pub fn cave_finalize_pre(&mut self, m: &mut Mob, _reason: &str) -> bool {
        match m.kind {
            Kind::CaveSpider => true,
            Kind::Slime | Kind::MagmaCube => {
                let (_, special) = self.local_difficulty();
                let r = &mut self.s.rt.random;
                let mut i = r.next_int_b(3);
                if i < 2 && r.next_float() < 0.5 * special { i += 1; }
                super::slime::set_size(m, 1 << i, true);
                false
            }
            Kind::Phantom => { let c = m.cell(); st(m).anchor = [c[0], c[1] + 5, c[2]]; super::phantom::set_size(m, 0); false }
            _ => false,
        }
    }
    /// The types' tick before Mob.tick: Slime's squish, Silverfish / Endermite's yBodyRot = yRot.
    pub fn cave_tick_pre(&mut self, m: &mut Mob) {
        match m.kind {
            Kind::Silverfish | Kind::Endermite => m.body = m.yaw,
            Kind::Slime | Kind::MagmaCube => { let c = st(m); c.squish += (c.target_squish - c.squish) * 0.5; }
            _ => {}
        }
    }
    /// The types' tick after Mob.tick: Slime's landing (the particle loop's draws, the squish sound's pitch), Bat's resting position, the
    /// powder snow seen this tick (wasInPowderSnow).
    pub fn cave_tick_post(&mut self, m: &mut Mob) {
        if m.removed { return; }
        match m.kind {
            Kind::Slime | Kind::MagmaCube => super::slime::tick_post(m),
            Kind::Bat => {
                if cv(m).resting { m.vel = [0.0; 3]; m.pos[1] = m.pos[1].floor() + 1.0 - m.h as f64; } else { m.vel[1] *= 0.6; }
            }
            Kind::Endermite | Kind::Silverfish => { let p = self.cave_in_powder(m); st(m).was_powder = p; }
            _ => {}
        }
    }
    /// The types' aiStep before LivingEntity's: EnderMan (jumping off, updatePersistentAnger), Phantom's sun is the undead burning of mod.rs.
    pub fn cave_ai_step_pre(&mut self, m: &mut Mob) {
        if m.kind == Kind::Enderman {
            self.ender_sync_target(m);
            m.jumping = false;
            self.update_persistent_anger(m, true);
            self.ender_sync_target(m);
        }
    }
    /// After LivingEntity.aiStep: isSensitiveToWater's drown damage (EnderMan; in water or a bubble column, no rain here), Endermite's life.
    pub fn cave_ai_step_post(&mut self, m: &mut Mob) {
        if m.kind == Kind::Enderman && (m.in_water || self.bf(m.cell()).bubble || self.in_rain(m)) { self.mob_hurt(m, 1.0, Src::env("drown")); }
        if m.kind == Kind::Endermite {
            if !m.persistent { st(m).life += 1; }
            if cv(m).life >= 2400 { m.removed = true; }
        }
    }
    /// customServerAiStep: EnderMan's daylight teleport, Bat's flight.
    pub fn cave_custom_step(&mut self, m: &mut Mob) {
        match m.kind {
            Kind::Enderman => {
                self.ender_sync_target(m);
                if self.is_day() && m.tick_count >= cv(m).target_change + 600 {
                    let f = self.light_magic(m);
                    if f > 0.5 && crate::ticking::sky_light(&mut self.s, m.cell()) >= 15 && m.rng.next_float() * 30.0 < (f - 0.4) * 2.0 {
                        m.target = None; self.ender_sync_target(m);
                        self.ender_teleport(m);
                    }
                }
            }
            Kind::Bat => self.bat_custom_step(m),
            _ => {}
        }
    }
    /// LivingEntity.hurt wrapped by the types (EnderMan, Silverfish, Bat): Some(result) when the type decided it.
    pub fn cave_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        match m.kind {
            Kind::Enderman if !cv(m).in_hurt => {
                let potion = src.direct.and_then(|d| self.ents.thrown.potions.iter().find(|p| p.id == d).map(|p| p.potion));
                let base = |srv: &mut Server, m: &mut Mob| { st(m).in_hurt = true; let r = srv.mob_hurt(m, f, src); st(m).in_hurt = false; r };
                if !src.is_projectile() && potion.is_none() {
                    let r = base(self, m);
                    let living = src.attacker.map_or(false, |a| self.liv(a).is_some());
                    if !living && m.rng.next_int_b(10) != 0 { self.ender_teleport(m); }
                    return Some(r);
                }
                let r = potion == Some("water") && base(self, m);
                for _ in 0..64 { if self.ender_teleport(m) { return Some(true); } }
                Some(r)
            }
            Kind::Silverfish => {
                // ALWAYS_TRIGGERS_SILVERFISH: magic
                if (src.attacker.is_some() || src.ty == "magic") && cv(m).friends == 0 { st(m).friends = reduced(20); }
                None
            }
            Kind::Bat => { if cv(m).resting { st(m).resting = false; m.dirty.own = true; } None }
            _ => None,
        }
    }
    /// LivingEntity.remove(KILLED) of the types before the effects' onMobRemoved: Slime's split.
    pub fn cave_on_removed(&mut self, m: &mut Mob) { if slime_like(m.kind) { self.slime_split(m); } }
    /// Mob.dropCustomDeathLoot of the types: EnderMan's carried block (its drops with a silk-touch diamond axe; the enchantment provider
    /// ENDERMAN_LOOT_DROP is a constant level, no draw).
    pub fn cave_death_loot(&mut self, m: &mut Mob) {
        if m.kind != Kind::Enderman { return; }
        let Some(stid) = cv(m).carried else { return };
        let mut axe = Item::new("diamond_axe", 1); axe.c.ench.push(("silk_touch".into(), 1));
        let this = Some(super::super::loot::EntInfo { ty: m.kind.name().into(), on_fire: m.on_fire(), mainhand: m.equip[0].clone() });
        let stacks = self.block_loot(m.cell(), stid, Some(axe), this, None, None);
        for it in stacks { self.spawn_at_item(m, it, 0.0); }
    }
    /// After Mob.doHurtTarget's hit: CaveSpider's poison (7 s normal, 15 s hard).
    pub fn cave_hurt_target(&mut self, m: &mut Mob, t: &Liv) {
        if m.kind != Kind::CaveSpider { return; }
        let i = match self.difficulty { 2 => 7, 3 => 15, _ => 0 };
        if i > 0 { self.liv_effect(t.id, Inst::new(Eff::Poison, i * 20, 0)); }
    }
    /// Player.aiStep's touch: the slimes (Slime.playerTouch -> dealDamage) among the entities in the player's box inflated (1, 0.5, 1); and
    /// Player.tick's Stats.TIME_SINCE_REST (reset by a death; players never sleep here).
    pub fn cave_player_tick(&mut self, pi: usize) {
        let (eid, dead) = (self.players[pi].eid, self.players[pi].dead);
        let was = self.ents.cave.dead.insert(eid, dead).unwrap_or(false);
        let r = self.ents.cave.rest.entry(eid).or_insert(0);
        if dead && !was { *r = 0; }
        *r = r.saturating_add(1);
        if dead || self.players[pi].gm == 3 || self.players[pi].hp <= 0.0 { return; }
        let p = &self.players[pi];
        let b = super::bb_of(p.pos, 0.6, p.height() as f32);
        let b = [b[0] - 1.0, b[1] - 0.5, b[2] - 1.0, b[3] + 1.0, b[4] + 0.5, b[5] + 1.0];
        for l in self.entities_in(b, Some(eid)) {
            if !l.kind.map_or(false, slime_like) { continue; }
            let Some(&i) = self.ents.ix.get(&l.id) else { continue };
            let Some(mut s) = self.ents.mobs[i].take() else { continue };
            if !s.removed && super::slime::deals_damage(&s) { let t = self.player_liv(pi); self.slime_deal_damage(&mut s, &t); }
            self.ents.mobs[i] = Some(s);
        }
    }
    /// Entity.push of a mob pushed by `m` during m's pushEntities: Slime.push deals damage to a pushing iron golem.
    pub fn cave_pushed(&mut self, m: &Mob, l: &Liv) {
        if m.kind != Kind::IronGolem || !l.kind.map_or(false, slime_like) { return; }
        let Some(&i) = self.ents.ix.get(&l.id) else { return };
        let Some(mut s) = self.ents.mobs[i].take() else { return };
        if super::slime::deals_damage(&s) { let t = m.liv(); self.slime_deal_damage(&mut s, &t); }
        self.ents.mobs[i] = Some(s);
    }
    /// The family's entity data (pairing: what is not at its default; afterwards the dirty values).
    pub fn cave_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let mut out = vec![];
        let c = cv(m);
        match m.kind {
            // EnderMan.DATA_CARRY_STATE 16, DATA_CREEPY 17, DATA_STARED_AT 18
            Kind::Enderman => {
                if c.carried.is_some() || !all { out.push(e(16, "optional_block_state", J::n(c.carried.map_or(0, |s| s as i64) as f64))); }
                if c.creepy || !all { out.push(e(17, "boolean", J::Bool(c.creepy))); }
                if c.stared || !all { out.push(e(18, "boolean", J::Bool(c.stared))); }
            }
            // Slime.ID_SIZE 16 (default 1), Phantom.ID_SIZE 16 (default 0)
            Kind::Slime | Kind::MagmaCube => { if c.size != 1 || !all { out.push(e(16, "int", J::n(c.size as f64))); } }
            Kind::Phantom => { if c.size != 0 || !all { out.push(e(16, "int", J::n(c.size as f64))); } }
            // Bat.DATA_ID_FLAGS 16 (bit 0 resting)
            Kind::Bat => { if c.resting || !all { out.push(e(16, "byte", J::n(c.resting as i64 as f64))); } }
            _ => {}
        }
        out
    }

    /// The family's readAdditionalSaveData: EnderMan's carriedBlockState (NbtUtils.readBlockState; air is none) and anger time, Endermite's
    /// Lifetime, Slime's Size (+ 1, the health kept) and wasOnGround, Phantom's AX / AY / AZ and Size, Bat's BatFlags.
    pub fn cave_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let int = |k: &str| t.get(k).map(|v| v.int() as i32);
        match m.kind {
            Kind::Enderman => {
                if let Some(c) = t.get("carriedBlockState") {
                    let name = c.get("Name").map_or("", |n| n.str()).trim_start_matches("minecraft:").to_string();
                    let props: Vec<(String, String)> = match c.get("Properties") { Some(crate::nbt::N::Comp(v)) => v.iter().map(|(k, x)| (k.clone(), x.str().to_string())).collect(), _ => vec![] };
                    let id = self.d.state_of(&name, &props).unwrap_or_else(|| self.d.bid(&name));
                    st(m).carried = if self.bf_id(id).air || id == self.d.unknown { None } else { Some(id) };
                }
                if let Some(a) = int("AngerTime") { m.own.anger_time = a; }
            }
            Kind::Endermite => st(m).life = int("Lifetime").unwrap_or(0),
            Kind::Slime | Kind::MagmaCube => { super::slime::set_size(m, int("Size").unwrap_or(0) + 1, false); st(m).was_ground = int("wasOnGround").unwrap_or(0) != 0; }
            Kind::Phantom => {
                if let (Some(x), Some(y), Some(z)) = (int("AX"), int("AY"), int("AZ")) { st(m).anchor = [x, y, z]; }
                super::phantom::set_size(m, int("Size").unwrap_or(0));
            }
            Kind::Bat => st(m).resting = int("BatFlags").unwrap_or(0) & 1 != 0,
            _ => {}
        }
    }
    fn bf_id(&self, id: u16) -> super::blocks::Bf { *self.ents.table.get(id) }

    // ---- EnderMan ----
    /// EnderMan.setTarget's side as the target changes: targetChangeTime, DATA_CREEPY / DATA_STARED_AT, the attacking speed modifier.
    pub fn ender_sync_target(&mut self, m: &mut Mob) {
        if m.kind != Kind::Enderman || cv(m).synced == m.target { return; }
        let tc = m.tick_count;
        let t = m.target;
        let c = st(m);
        c.synced = t;
        if t.is_none() {
            c.target_change = 0;
            if c.creepy || c.stared { c.creepy = false; c.stared = false; m.dirty.own = true; }
            m.a.speed.remove("attacking");
        } else {
            c.target_change = tc;
            if !c.creepy { c.creepy = true; m.dirty.own = true; }
            if !m.a.speed.has("attacking") { m.a.speed.set("attacking", Op::Add, 0.15f32 as f64); }
        }
    }
    /// EnderMan.isLookingAtMe: no carved pumpkin on the head; the view vector within 0.025 / distance of the eyes and the player's line of
    /// sight (LivingEntity.hasLineOfSight: eye to eye, under 128, COLLIDER).
    pub fn looking_at_me(&self, m: &Mob, pi: usize) -> bool {
        let p = &self.players[pi];
        if p.inv.get(5).and_then(|s| s.as_ref()).map_or(false, |i| i.id == "carved_pumpkin") { return false; }
        let eye = p.pos[1] + if p.sneak { super::super::players::EYE_SNEAK } else { super::super::players::EYE };
        let v = normalize(view_vector(p.pitch as f32, p.yaw as f32));
        let w = [m.pos[0] - p.pos[0], m.eye_y() - eye, m.pos[2] - p.pos[2]];
        let d = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
        let w = normalize(w);
        let e = v[0] * w[0] + v[1] * w[1] + v[2] * w[2];
        if !(e > 1.0 - 0.025 / d) { return false; }
        let a = [p.pos[0], eye, p.pos[2]]; let b = [m.pos[0], m.eye_y(), m.pos[2]];
        super::dist2(a, b).sqrt() <= 128.0 && clip(&self.s, a, b).is_none()
    }
    /// EndermanLookForPlayerGoal.isAngerInducing: looking at it or the anger target (passengers are not modelled).
    pub fn anger_inducing(&self, m: &Mob, l: &Liv) -> bool {
        let Some(pi) = l.player else { return false };
        self.looking_at_me(m, pi) || super::golem::is_angry_at(self, m, l)
    }
    /// BlockStateBase.blocksMotion: solid, not a cobweb or bamboo sapling.
    fn blocks_motion(&self, p: [i32; 3]) -> bool { let n = self.s.name(p[0], p[1], p[2]); n != "cobweb" && n != "bamboo_sapling" && self.bf(p).solid }
    /// EnderMan.teleport(): a random spot within 32 sideways and 32 up or down.
    pub fn ender_teleport(&mut self, m: &mut Mob) -> bool {
        if !m.alive() { return false; }
        let d = m.pos[0] + (m.rng.next_double() - 0.5) * 64.0;
        let e = m.pos[1] + (m.rng.next_int_b(64) - 32) as f64;
        let f = m.pos[2] + (m.rng.next_double() - 0.5) * 64.0;
        self.ender_teleport_to(m, d, e, f)
    }
    /// EnderMan.teleportTowards.
    pub fn ender_teleport_towards(&mut self, m: &mut Mob, t: &Liv) -> bool {
        let v = normalize([m.pos[0] - t.pos[0], m.pos[1] + m.h as f64 * 0.5 - t.eye_y(), m.pos[2] - t.pos[2]]);
        let e = m.pos[0] + (m.rng.next_double() - 0.5) * 8.0 - v[0] * 16.0;
        let f = m.pos[1] + (m.rng.next_int_b(16) - 8) as f64 - v[1] * 16.0;
        let g = m.pos[2] + (m.rng.next_double() - 0.5) * 8.0 - v[2] * 16.0;
        self.ender_teleport_to(m, e, f, g)
    }
    /// EnderMan.teleport(x, y, z): down to a block that blocks motion, not water, then randomTeleport.
    fn ender_teleport_to(&mut self, m: &mut Mob, d: f64, e: f64, f: f64) -> bool {
        let mut p = [d.floor() as i32, e.floor() as i32, f.floor() as i32];
        while p[1] > crate::tile::MINY && !self.blocks_motion(p) { p[1] -= 1; }
        if !self.blocks_motion(p) || self.bf(p).fluid == 1 { return false; }
        let from = m.pos;
        let ok = self.random_teleport(m, d, e, f, true);
        // GameEvent.TELEPORT from the old position (mech.rs)
        if ok { self.mech_teleported(m, from); }
        ok
    }
    /// LivingEntity.randomTeleport: down to the first cell above a motion-blocking block, there when the box is free of blocks and
    /// liquids (entity event 46, the navigation stopped), else back.
    pub fn random_teleport(&mut self, m: &mut Mob, d: f64, e: f64, f: f64, event: bool) -> bool {
        let start = m.pos;
        let mut j = e;
        let mut p = [d.floor() as i32, e.floor() as i32, f.floor() as i32];
        let mut ok = false;
        if self.s.blk(p[0], 0, p[2]).is_some() {
            let mut found = false;
            while !found && p[1] > crate::tile::MINY {
                let below = [p[0], p[1] - 1, p[2]];
                if self.blocks_motion(below) { found = true; } else { j -= 1.0; p = below; }
            }
            if found {
                m.pos = [d, j, f]; m.old = m.pos;
                ok = !super::collides_for(&self.s, &m.bb(), &m.coll_ctx()) && !self.box_liquid(&m.bb());
            }
        }
        if !ok { m.pos = start; m.old = start; return false; }
        if event { self.ents.ev.push(super::track::Ev::Status(m.id, 46)); }
        m.nav.stop();
        true
    }
    /// EndermanLeaveBlockGoal.tick.
    pub fn ender_leave_block(&mut self, m: &mut Mob) {
        let i = (m.pos[0] - 1.0 + m.rng.next_double() * 2.0).floor() as i32;
        let j = (m.pos[1] + m.rng.next_double() * 2.0).floor() as i32;
        let k = (m.pos[2] - 1.0 + m.rng.next_double() * 2.0).floor() as i32;
        let p = [i, j, k]; let below = [i, j - 1, k];
        let Some(carried) = cv(m).carried else { return };
        let st3 = crate::redstone::shaped(&mut self.s, carried, p);
        let here = self.bf(p); let bl = self.bf(below);
        let bn = self.s.name(below[0], below[1], below[2]).to_string();
        let name = self.d.block(st3).name.clone();
        let props = self.d.props_of_state(st3);
        let ok = here.air && !bl.air && bn != "bedrock" && bl.full && self.can_survive(&name, &props, p)
            && self.entities_in([i as f64, j as f64, k as f64, i as f64 + 1.0, j as f64 + 1.0, k as f64 + 1.0], Some(m.id)).is_empty();
        if ok { crate::redstone::level_set(&mut self.s, p, st3, 3); st(m).carried = None; m.dirty.own = true; }
    }
    /// EndermanTakeBlockGoal.tick: a holdable block in reach whose OUTLINE clip from the enderman's column hits it.
    pub fn ender_take_block(&mut self, m: &mut Mob) {
        let i = (m.pos[0] - 2.0 + m.rng.next_double() * 4.0).floor() as i32;
        let j = (m.pos[1] + m.rng.next_double() * 3.0).floor() as i32;
        let k = (m.pos[2] - 2.0 + m.rng.next_double() * 4.0).floor() as i32;
        let p = [i, j, k];
        let n = self.s.name(i, j, k).to_string();
        let from = [m.pos[0].floor() + 0.5, j as f64 + 0.5, m.pos[2].floor() + 0.5];
        let to = [i as f64 + 0.5, j as f64 + 0.5, k as f64 + 0.5];
        // a miss reports the cell of the end point
        let hit = clip_outline(self, from, to).unwrap_or(p);
        if holdable(&n) && hit == p {
            crate::redstone::level_set(&mut self.s, p, self.d.air, 3);
            st(m).carried = Some(self.d.bid(&n)); m.dirty.own = true;
        }
    }

    // ---- Silverfish and infested blocks ----
    /// InfestedBlock.infestedStateByHost / hostStateByInfested: the other block with the properties both have (deepslate's axis).
    pub fn infested_state(&self, p: [i32; 3], to: &str) -> u16 {
        let id = self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air);
        let props: Vec<(String, String)> = self.d.props_of_state(id).into_iter().filter(|(k, _)| self.d.prop(self.d.bid(to), k).is_some()).collect();
        self.d.state_of(to, &props).unwrap_or_else(|| self.d.bid(to))
    }
    /// SilverfishWakeUpFriendsGoal.tick: the infested blocks within 10 sideways and 5 up or down (nearest rings first) break (mobGriefing) or
    /// turn back into their host; after each, a coin flip may end the search.
    fn silverfish_wake_friends(&mut self, m: &mut Mob) {
        st(m).friends -= 1;
        if cv(m).friends > 0 { return; }
        let c = m.cell();
        let ring = |n: i32| { let mut v = vec![]; let mut i = 0; while i <= n && i >= -n { v.push(i); i = (if i <= 0 { 1 } else { 0 }) - i; } v };
        let (ys, xs) = (ring(5), ring(10));
        for &i in &ys { for &j in &xs { for &k in &xs {
            let p = [c[0] + j, c[1] + i, c[2] + k];
            let n = self.s.name(p[0], p[1], p[2]).to_string();
            let Some(e) = INFESTED.iter().find(|e| e.1 == n) else { continue };
            if self.rule("mobGriefing") { self.infested_destroy(p, m.id); }
            else { let h = self.infested_state(p, e.0); crate::redstone::level_set(&mut self.s, p, h, 3); }
            if m.rng.next_bool() { return; }
        } } }
    }
    /// Level.destroyBlock(pos, true, entity) of an infested block: level event 2001, dropResources with the empty tool (its table drops nothing
    /// without Silk Touch; spawnAfterBreak's silverfish), then air.
    fn infested_destroy(&mut self, p: [i32; 3], by: i32) {
        let id = self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air);
        self.level_event(2001, p, id as i32);
        let this = self.ents.get(by).map(|o| super::super::loot::EntInfo { ty: o.kind.name().into(), on_fire: o.on_fire(), mainhand: o.equip[0].clone() });
        let drops = self.block_loot(p, id, Some(Item::new("air", 0)), this, None, None);
        for it in drops { self.pop(p, it); }
        let n = self.d.block(id).name.clone();
        self.cave_after_break(p, &n, &None);
        crate::redstone::level_set(&mut self.s, p, self.d.air, 3);
    }
    /// Block.spawnAfterBreak of the family's blocks: InfestedBlock's silverfish (doTileDrops, no Silk Touch: PREVENTS_INFESTED_SPAWNS).
    pub fn cave_after_break(&mut self, c: [i32; 3], name: &str, tool: &Option<Item>) {
        if !is_infested(name) || !self.rule("doTileDrops") || tool.as_ref().map_or(false, |t| t.level("silk_touch") > 0) { return; }
        if !Kind::Silverfish.implemented() { return; }
        let s = self.new_mob(Kind::Silverfish, [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5], 0.0);
        let id = self.add_mob(s);
        self.ents.ev.push(super::track::Ev::Status(id, 20));
    }
    /// InfestedMobEffect.spawnSilverfish (the throw angle `h` and the yaw already drawn by effect.rs): at mid height, the look vector x 0.3
    /// (y x 1.5) turned by h around y as its motion.
    pub fn infested_silverfish(&mut self, m: &Mob, h: f32, yaw: f32) {
        let v = view_vector(m.pitch, m.yaw);
        let (x, y, z) = ((v[0] as f32) * 0.3, (v[1] as f32) * 0.3 * 1.5, (v[2] as f32) * 0.3);
        // Vector3f.rotateY (JOML: x' = cos x + sin z, z' = -sin x + cos z)
        let (s, c) = (h.sin(), h.cos());
        let vel = [(c * x + s * z) as f64, y as f64, (-s * x + c * z) as f64];
        let mut f = self.new_mob(Kind::Silverfish, [m.pos[0], m.pos[1] + m.h as f64 / 2.0, m.pos[2]], yaw);
        f.yaw_o = yaw; f.vel = vel;
        self.add_mob(f);
    }
    /// Entity.isInPowderSnow: a powder snow cell inside the box.
    pub fn cave_in_powder(&self, m: &Mob) -> bool {
        let b = m.bb();
        for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
            if self.s.name(x, y, z) == "powder_snow" { return true; }
        } } }
        false
    }
    /// LivingEntity.canAttack(target) for a target as the slimes see it.
    pub fn can_attack_liv(&self, l: &Liv) -> bool { !(l.player.is_some() && self.difficulty == 0) && l.enemy_ok() }

    // ---- Bat ----
    /// Bat.customServerAiStep.
    pub fn bat_custom_step(&mut self, m: &mut Mob) {
        let c = m.cell(); let above = [c[0], c[1] + 1, c[2]];
        if cv(m).resting {
            if self.bf(above).conductor {
                if m.rng.next_int_b(200) == 0 { m.head = m.rng.next_int_b(360) as f32; }
                let cond = Cond { not_riding_only: false, ..Cond::non_combat(4.0) };
                let at = m.pos;
                if self.nearest_player(m, &cond, at).is_some() { st(m).resting = false; m.dirty.own = true; self.level_event(1025, c, 0); }
            } else { st(m).resting = false; m.dirty.own = true; self.level_event(1025, c, 0); }
            return;
        }
        let mut tp = cv(m).bat_target;
        if let Some(t) = tp { if !self.bf(t).air || t[1] <= crate::tile::MINY { tp = None; } }
        let close = |t: [i32; 3], p: [f64; 3]| { let d = [t[0] as f64 + 0.5 - p[0], t[1] as f64 + 0.5 - p[1], t[2] as f64 + 0.5 - p[2]]; d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 4.0 };
        if tp.is_none() || m.rng.next_int_b(30) == 0 || tp.map_or(false, |t| close(t, m.pos)) {
            let x = m.pos[0] + m.rng.next_int_b(7) as f64 - m.rng.next_int_b(7) as f64;
            let y = m.pos[1] + m.rng.next_int_b(6) as f64 - 2.0;
            let z = m.pos[2] + m.rng.next_int_b(7) as f64 - m.rng.next_int_b(7) as f64;
            tp = Some([x.floor() as i32, y.floor() as i32, z.floor() as i32]);
        }
        st(m).bat_target = tp;
        let Some(t) = tp else { return };
        let d = t[0] as f64 + 0.5 - m.pos[0];
        let e = t[1] as f64 + 0.1 - m.pos[1];
        let f = t[2] as f64 + 0.5 - m.pos[2];
        let v = m.vel;
        let sg = |x: f64| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 };
        let w = [v[0] + (sg(d) * 0.5 - v[0]) * 0.1f32 as f64, v[1] + (sg(e) * 0.7f32 as f64 - v[1]) * 0.1f32 as f64, v[2] + (sg(f) * 0.5 - v[2]) * 0.1f32 as f64];
        m.vel = w;
        let g = crate::deg::to_deg(super::atan2(w[2], w[0])) - 90.0;
        let h = super::wrap(g - m.yaw);
        m.zza = 0.5;
        m.yaw += h;
        if m.rng.next_int_b(100) == 0 && self.bf(above).conductor { st(m).resting = true; m.dirty.own = true; }
    }

    // ---- the weaving effect ----
    /// WeavingMobEffect.onMobRemoved (KILLED; a mob needs mobGriefing): 2 or 3 cobwebs among 15 random cells of the cube around getOnPos,
    /// replaceable over a sturdy top, placed in the HashSet's order with level event 3018.
    pub fn weaving_cobwebs(&mut self, m: &mut Mob) {
        if !self.rule("mobGriefing") { return; }
        let at = self.on_pos(m, 0.2);
        let i = m.rng.next_int_b(2) + 2;
        let mut set: Vec<[i32; 3]> = vec![];
        for _ in 0..15 {
            let p = [at[0] - 1 + m.rng.next_int_b(3), at[1] - 1 + m.rng.next_int_b(3), at[2] - 1 + m.rng.next_int_b(3)];
            let below = [p[0], p[1] - 1, p[2]];
            if !set.contains(&p) && replaceable(self.s.name(p[0], p[1], p[2])) && self.bf(below).sturdy_up {
                set.push(p);
                if set.len() as i32 >= i { break; }
            }
        }
        // HashSet<BlockPos> iteration: by bucket of the spread Vec3i.hashCode in a 16-slot table, insertion order within a bucket
        let bucket = |p: &[i32; 3]| { let h = (p[1].wrapping_add(p[2].wrapping_mul(31))).wrapping_mul(31).wrapping_add(p[0]); ((h ^ ((h as u32) >> 16) as i32) & 15) as usize };
        let mut order: Vec<(usize, usize, [i32; 3])> = set.iter().enumerate().map(|(k, p)| (bucket(p), k, *p)).collect();
        order.sort();
        let web = self.d.bid("cobweb");
        for (_, _, p) in order { crate::redstone::level_set(&mut self.s, p, web, 3); self.level_event(3018, p, 0); }
    }
}

/// BlockGetter.clip with ClipContext.Block.OUTLINE and Fluid.NONE: the cell hit (the blocks' outline shapes).
pub fn clip_outline(srv: &Server, from: [f64; 3], to: [f64; 3]) -> Option<[i32; 3]> {
    if from == to { return None; }
    let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
    let (d, e, f) = (lerp(-1e-7, to[0], from[0]), lerp(-1e-7, to[1], from[1]), lerp(-1e-7, to[2], from[2]));
    let (g, h, i) = (lerp(-1e-7, from[0], to[0]), lerp(-1e-7, from[1], to[1]), lerp(-1e-7, from[2], to[2]));
    let (mut j, mut k, mut l) = (g.floor() as i32, h.floor() as i32, i.floor() as i32);
    let dv = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let hit = |c: [i32; 3]| -> bool {
        let id = srv.s.blk(c[0], c[1], c[2]).unwrap_or(srv.d.air);
        srv.d.aim_boxes(id).iter().any(|b| {
            let bb = [b[0] + c[0] as f64, b[1] + c[1] as f64, b[2] + c[2] as f64, b[3] + c[0] as f64, b[4] + c[1] as f64, b[5] + c[2] as f64];
            (0..3).all(|q| from[q] >= bb[q] && from[q] <= bb[q + 3]) || crate::sim::ray_box(from, dv, &bb).map_or(false, |t| t <= 1.0)
        })
    };
    if hit([j, k, l]) { return Some([j, k, l]); }
    let (m, n, o) = (d - g, e - h, f - i);
    let sg = |v: f64| if v == 0.0 { 0 } else if v > 0.0 { 1 } else { -1 };
    let (p, q, r) = (sg(m), sg(n), sg(o));
    let stp = |s: i32, v: f64| if s == 0 { f64::MAX } else { s as f64 / v };
    let (sx, ty, uz) = (stp(p, m), stp(q, n), stp(r, o));
    let fr = |v: f64| v - v.floor();
    let mut v = sx * if p > 0 { 1.0 - fr(g) } else { fr(g) };
    let mut w = ty * if q > 0 { 1.0 - fr(h) } else { fr(h) };
    let mut x = uz * if r > 0 { 1.0 - fr(i) } else { fr(i) };
    while v <= 1.0 || w <= 1.0 || x <= 1.0 {
        if v < w { if v < x { j += p; v += sx; } else { l += r; x += uz; } }
        else if w < x { k += q; w += ty; } else { l += r; x += uz; }
        if hit([j, k, l]) { return Some([j, k, l]); }
    }
    None
}

/// The spawn rules of the family's kinds (SpawnPlacements): None for the others.
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], reason: &str) -> Option<bool> {
    let spawner = matches!(reason, "spawner" | "trial_spawner");
    match kind {
        // Endermite / Silverfish: checkAnyLightMonsterSpawnRules, then no player (not creative or spectator) within 5 of the cell's centre
        Kind::Endermite | Kind::Silverfish => {
            if srv.difficulty == 0 || !(spawner || valid_spawn_below(srv, kind, p)) { return Some(false); }
            let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
            Some(!srv.players.iter().any(|q| !q.dead && q.gm != 1 && q.gm != 3 && super::dist2(q.pos, c) < 25.0))
        }
        Kind::Slime => Some(super::slime::spawn_rules(srv, p, reason)),
        // MagmaCube.checkMagmaCubeSpawnRules
        Kind::MagmaCube => Some(srv.difficulty != 0),
        // Mob.checkMobSpawnRules
        Kind::Phantom => Some(spawner || valid_spawn_below(srv, kind, p)),
        Kind::Bat => {
            if p[1] >= super::undead::SEA { return Some(false); }
            srv.s.rt.day = srv.day;
            let i = crate::ticking::local_brightness(&mut srv.s, p);
            let mut j = 4;
            if halloween() { j = 7; } else if srv.s.rt.random.next_bool() { return Some(false); }
            if i > srv.s.rt.random.next_int_b(j) { return Some(false); }
            Some(spawner || valid_spawn_below(srv, kind, p))
        }
        _ => None,
    }
}
/// BlockState.isValidSpawn of the block below for the type.
pub fn valid_spawn_below(srv: &Server, kind: Kind, p: [i32; 3]) -> bool {
    use super::blocks::SpawnRule::*;
    let b = srv.bf([p[0], p[1] - 1, p[2]]);
    match b.spawn { Never | OcelotParrot | PolarBear => false, Always => true, FireImmune => kind.fire_immune(), Default => b.sturdy_up && b.light < 14 }
}
/// PathfinderMob.getWalkTargetValue of the family (Silverfish: 10 over a host block); Mob.checkSpawnRules is true for the mobs that are not
/// PathfinderMobs (Slime, MagmaCube, Phantom, Bat): 0.
pub fn walk_target(srv: &mut Server, m: &Mob, p: [i32; 3]) -> Option<f32> {
    match m.kind {
        Kind::Silverfish if is_host(srv.s.name(p[0], p[1] - 1, p[2])) => Some(10.0),
        Kind::Slime | Kind::MagmaCube | Kind::Phantom | Kind::Bat => Some(0.0),
        _ => None,
    }
}
/// Mob.getAmbientSound is not null: a resting bat draws nextInt(4) and is silent unless 0.
pub fn ambient_sound(m: &mut Mob) -> bool { if m.kind == Kind::Bat && cv(m).resting { m.rng.next_int_b(4) == 0 } else { true } }
/// Mob.requiresCustomPersistence: an enderman carrying a block.
pub fn custom_persistence(m: &Mob) -> bool { m.kind == Kind::Enderman && m.cave.as_ref().map_or(false, |c| c.carried.is_some()) }
/// Mob.xpReward of the family: Endermite 3, Slime its size, Bat none (AmbientCreature); None: the default.
pub fn xp_reward(m: &Mob) -> Option<i32> {
    match m.kind { Kind::Endermite => Some(3), Kind::Slime | Kind::MagmaCube => Some(m.cave.as_ref().map_or(1, |c| c.size)), Kind::Bat => Some(0), _ => None }
}
/// Entity.getMovementEmission is EVENTS (no step or swim sounds): Silverfish, Endermite, Bat.
pub fn events_only(k: Kind) -> bool { matches!(k, Kind::Silverfish | Kind::Endermite | Kind::Bat) }
/// The slime size the loot tables' type_specific predicate reads.
pub fn slime_size(m: &Mob) -> Option<i32> { if slime_like(m.kind) { m.cave.as_ref().map(|c| c.size) } else { None } }
