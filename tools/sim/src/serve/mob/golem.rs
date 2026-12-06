//! The iron golem (units 8c and 8e, docs/proposed/FABRIC-ENGINE-v1.md section 9 "8c. Iron golem"). Each function names
//! the vanilla 1.21.1 class:method it follows:
//!   IronGolem:      createAttributes (mod.rs Kind tables), registerGoals (goals.rs), offerFlower, aiStep
//!                   (attackAnimationTick, offerFlowerTick, updatePersistentAnger), canSpawnSprintParticle, doHurtTarget (the 7.5 + nextInt(15)
//!                   roll, entity event 4, the 0.4 launch), getCrackiness (Crackiness.GOLEM), mobInteract (an iron ingot heals 25), canAttackType,
//!                   doPush (mod.rs push_entities), decreaseAirSupply, checkSpawnObstruction, isPlayerCreated (DATA_FLAGS_ID bit 0, track.rs).
//!   NeutralMob:     startPersistentAngerTimer (TimeUtil.rangeOfSeconds(20, 39)), updatePersistentAnger, isAngryAt, isAngryAtAllPlayers,
//!                   playerDied (ServerPlayer.tellNeutralMobsThatIDied), stopBeingAngry, forgetCurrentTargetAndRefreshUniversalAnger.
//!   Goals:          MoveTowardsTargetGoal with DefaultRandomPos.getPosTowards / RandomPos.generateRandomDirectionWithinRadians (goals.rs drives
//!                   it), ResetUniversalAngerTargetGoal; NearestAttackableTargetGoal's entity search (EntityGetter.getNearestEntity).
//!   Summoning:      CarvedPumpkinBlock.onPlace -> trySpawnGolem (the iron golem's BlockPattern, clearPatternBlocks with level event 2001,
//!                   spawnGolemInWorld, updatePatternBlocks), BlockPattern.find / matches / translateAndRotate, BlockPatternBuilder,
//!                   BlockInWorld (a cache of the states read).
//!   SpawnUtil:      trySpawnMob with Strategy LEGACY_IRON_GOLEM and ON_TOP_OF_COLLIDER (EntityType.create with finalizeSpawn, checkSpawnRules,
//!                   checkSpawnObstruction).
//!   Village goals:  MoveBackToVillageGoal (BehaviorUtils.findSectionClosestToVillage, DefaultRandomPos.getPosTowards),
//!                   GolemRandomStrollInVillageGoal (LandRandomPos.getPos / getPosTowards, PoiManager.getInRange, Villager.wantsToSpawnGolem),
//!                   OfferFlowerGoal, DefendVillageTargetGoal (their RandomStrollGoal / TargetGoal halves in goals.rs).
//! Left out: the snow golem's pattern (CarvedPumpkinBlock checks it first), leads and name tags in Mob.interact, the advancement trigger.
use super::goals::{self, Cond};
use super::track::Ev;
use super::{dist2, meets, Kind, Liv, Mob, Server, Src};
use crate::jrand::JRandom;
use crate::redstone::Effect;
use crate::sim::Sim;
use std::collections::HashMap;

type P = [i32; 3];

/// Crackiness.Level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Crack { None, Low, Medium, High }
/// Crackiness.GOLEM.byFraction(getHealth / getMaxHealth) (IronGolem.getCrackiness): under 0.25 high, under 0.5 medium, under 0.75 low.
pub fn crackiness(hp: f32, max: f32) -> Crack {
    let f = hp / max;
    if f < 0.25 { Crack::High } else if f < 0.5 { Crack::Medium } else if f < 0.75 { Crack::Low } else { Crack::None }
}
/// Mob.canAttackType with IronGolem's override: a player-made golem never attacks players, no golem attacks creepers (others: not ghasts).
pub fn can_attack_type(m: &Mob, t: &Liv) -> bool {
    if m.kind != Kind::IronGolem { return true; }
    if m.own.player_created && t.player.is_some() { return false; }
    t.kind != Some(Kind::Creeper)
}
/// NeutralMob.isAngryAt: LivingEntity.canAttack, then a player under universal anger (angry, no target of its own), else the anger target.
pub fn is_angry_at(srv: &Server, m: &Mob, l: &Liv) -> bool {
    if l.player.is_some() && srv.difficulty == 0 { return false; }
    if !l.enemy_ok() { return false; }
    if l.player.is_some() && srv.rule("universalAnger") && m.own.anger_time > 0 && m.own.anger_target.is_none() { return true; }
    m.own.anger_target == Some(l.id)
}

impl Mob {
    /// IronGolem.startPersistentAngerTimer: PERSISTENT_ANGER_TIME = TimeUtil.rangeOfSeconds(20, 39) = UniformInt.of(400, 780).sample(random).
    pub fn start_anger_timer(&mut self) { self.own.anger_time = self.rng.next_int_between_inclusive(400, 780); }
    /// NeutralMob.stopBeingAngry: setLastHurtByMob(null) (the timestamp becomes tickCount), no anger target, no target, no anger time.
    pub fn stop_being_angry(&mut self) { self.hurt_by = None; self.hurt_by_ts = self.tick_count; self.own.anger_target = None; self.target = None; self.own.anger_time = 0; }
    /// NeutralMob.forgetCurrentTargetAndRefreshUniversalAnger.
    pub fn forget_and_refresh_anger(&mut self) { self.stop_being_angry(); self.start_anger_timer(); }
}

impl Server {
    /// IronGolem.canSpawnSprintParticle (horizontal motion over 2.5000003E-7 and random.nextInt(5) == 0, before the fluids of Entity.baseTick)
    /// -> Entity.spawnSprintParticle: two nextDouble for the particle's x and z when the block at getOnPosLegacy renders (the server's level
    /// drops the particle, the draws stay).
    pub(super) fn golem_sprint_particle(&mut self, m: &mut Mob) {
        let v = m.vel;
        if !(v[0] * v[0] + v[2] * v[2] > 2.5000003E-7f32 as f64 && m.rng.next_int_b(5) == 0) { return; }
        let bp = self.on_pos(m, 0.2);
        // RenderShape.INVISIBLE: air, the fluids, barrier-like blocks and the block-entity blocks that keep BaseEntityBlock's default
        let n = self.s.name(bp[0], bp[1], bp[2]);
        let invisible = matches!(n, "air" | "cave_air" | "void_air" | "water" | "lava" | "bubble_column" | "barrier" | "light" | "structure_void" | "moving_piston" | "end_portal" | "end_gateway");
        if !invisible { let _ = m.rng.next_double(); let _ = m.rng.next_double(); }
    }
    /// IronGolem.aiStep after LivingEntity.aiStep: attackAnimationTick and offerFlowerTick count down, then updatePersistentAnger(level, true).
    pub(super) fn golem_ai_step(&mut self, m: &mut Mob) {
        if m.own.attack_anim > 0 { m.own.attack_anim -= 1; }
        if m.own.offer_flower > 0 { m.own.offer_flower -= 1; }
        self.update_persistent_anger(m, true);
    }
    /// NeutralMob.updatePersistentAnger: a dead or missing target while angry at a mob still in the level calms it; a new target becomes
    /// the anger target with a fresh timer; the timer runs down (not while the target is a player and `bl`) and calms it at 0.
    pub fn update_persistent_anger(&mut self, m: &mut Mob, bl: bool) {
        let target = m.target;
        let tl = target.and_then(|t| self.liv(t));
        let dead = tl.map_or(true, |l| !l.alive);
        let anger_mob = m.own.anger_target.map_or(false, |a| self.ents.get(a).map_or(false, |o| !o.removed));
        if (target.is_none() || dead) && anger_mob { m.stop_being_angry(); return; }
        if let Some(t) = target { if m.own.anger_target != Some(t) { m.own.anger_target = Some(t); m.start_anger_timer(); } }
        if m.own.anger_time > 0 && (target.is_none() || !tl.map_or(false, |l| l.player.is_some()) || !bl) {
            m.own.anger_time -= 1;
            if m.own.anger_time == 0 { m.stop_being_angry(); }
        }
    }
    /// IronGolem.doHurtTarget: attackAnimationTick 10 and entity event 4, the damage ATTACK_DAMAGE / 2 + nextInt((int) ATTACK_DAMAGE) as
    /// mob_attack, on a hit the target's motion + 0.4F x (1 - its knockback resistance) upwards (the sounds draw nothing: playSound with
    /// pitch 1). No attack knockback and no setLastHurtMob (Mob.doHurtTarget is not called).
    pub(super) fn golem_hurt_target(&mut self, m: &mut Mob, t: &Liv) -> bool {
        m.own.attack_anim = 10;
        self.ents.ev.push(Ev::Status(m.id, 4));
        let f = m.a.damage.value() as f32;
        let g = if f as i32 > 0 { f / 2.0 + m.rng.next_int_b(f as i32) as f32 } else { f };
        let src = Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
        let bl = match t.player { Some(pi) => self.player_hurt(pi, g, src), None => self.hurt_mob_id(t.id, g, src) };
        if bl {
            match t.player {
                Some(pi) => {
                    // the player's motion is the client's: the launch joins the hurt's velocity packet (ServerEntity's hurtMarked send)
                    let d = self.players[pi].inv[5..9].iter().flatten().map(|i| super::armor_of(&i.id).2).sum::<f64>().clamp(0.0, 1.0);
                    let add = 0.4f32 as f64 * (1.0 - d).max(0.0);
                    let eid = t.id;
                    let from = self.ents.ev.iter().rposition(|e| matches!(e, Ev::Damage(id, ..) if *id == eid)).unwrap_or(0);
                    let hit = self.ents.ev.iter_mut().skip(from).rev().find_map(|e| match e { Ev::Velocity(id, v) if *id == eid => Some(v), _ => None });
                    match hit { Some(v) => v[1] += add, None => self.ents.ev.push(Ev::Velocity(eid, [0.0, add, 0.0])) }
                    // ServerPlayer.die -> tellNeutralMobsThatIDied reaches this golem too (it is out of the list while it ticks)
                    if self.players[pi].dead && self.rule("forgiveDeadPlayers") && m.own.anger_target == Some(eid) { m.stop_being_angry(); }
                }
                None => if let Some(o) = self.ents.get_mut(t.id) { let e = (1.0 - o.a.kb_res.value()).max(0.0); o.vel[1] += 0.4f32 as f64 * e; },
            }
        }
        bl
    }
    /// ServerGamePacketListenerImpl.handleInteract (INTERACT): the entity within the interaction range (3, creative 5) + 1 of the eyes, then
    /// Player.interactOn -> Mob.interact -> IronGolem.mobInteract: an iron ingot heals 25 unless that changes nothing (PASS), the repair
    /// sound's pitch 1 + (nextFloat - nextFloat) x 0.2, ItemStack.consume(1) (not in creative). Leads, name tags and spawn eggs
    /// (checkAndHandleImportantInteractions) and the item's own interactLivingEntity are not modelled.
    pub fn interact_entity(&mut self, pi: usize, target: i32, hand: usize) {
        // ItemFrame.interact (serve/hanging.rs, unit DT14)
        if self.hang_interact(pi, target, if hand == 1 { 45 } else { 36 + self.players[pi].held.min(8) }) { return; }
        let p = &self.players[pi];
        if p.dead || p.gm == 3 { return; }
        if self.vehicle(target).is_some() { return self.interact_vehicle(pi, target, hand); }
        if self.is_knot(target) { self.leash_interact(pi, target, 0); return; }
        let Some(mb) = self.ents.get(target) else { return };
        let (b, e) = (mb.bb(), p.eye());
        let r = if p.creative() { 5.0 } else { 3.0 } + 1.0;
        let dd: f64 = (0..3).map(|k| (b[k] - e[k]).max(e[k] - b[k + 3]).max(0.0).powi(2)).sum();
        if !(dd < r * r) { return; }
        let slot = if hand == 1 { 45 } else { 36 + p.held.min(8) };
        let (mb_kind, mb_alive) = (mb.kind, mb.alive());
        // Entity.interact's leads and LeashFenceKnotEntity.interact (leash.rs)
        if self.leash_interact(pi, target, slot) { self.sync(pi); return; }
        // ZombieVillager's golden apple, Bogged's shears (undead.rs)
        if self.u1_interact(pi, target, slot) { return; }
        // Bucketable.bucketMobPickup, Dolphin.mobInteract (mob/water/)
        if self.amph_interact(pi, target, slot) || self.water_interact(pi, target, slot) { return; }
        // Piglin.mobInteract (mob/piglin.rs)
        if self.neth_interact(pi, target, slot) { return; }
        // Allay.mobInteract (mob/boss/allay.rs)
        if self.boss_interact(pi, target, slot) { return; }
        // Creeper.mobInteract (serve/dt8.rs)
        if self.dt8_mob_interact(pi, target, slot) { return; }
        let p = &self.players[pi];
        // Villager.mobInteract
        if mb_kind == Kind::Villager { let held = p.inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default(); self.villager_interact(pi, target, hand, &held); return; }
        // Animal.mobInteract and the kinds' (mob/breed.rs, mob/horse/)
        // the pet family's mobInteract (mob/pet/)
        if super::pet::mine(mb_kind) { self.pet_interact(pi, target, slot); return; }
        if mb_kind.animal() { self.animal_interact(pi, target, slot); return; }
        if !mb_alive || mb_kind != Kind::IronGolem { return; }
        if p.inv[slot].as_ref().map_or(true, |i| i.id != "iron_ingot") { return; }
        let creative = p.creative();
        let Some(m) = self.ents.get_mut(target) else { return };
        let f = m.hp;
        if f > 0.0 { m.set_hp(f + 25.0); }
        if m.hp == f { return; }
        let _ = m.rng.next_float(); let _ = m.rng.next_float();
        if !creative { if let Some(it) = self.players[pi].inv[slot].as_mut() { it.n -= 1; if it.n == 0 { self.players[pi].inv[slot] = None; } } }
        self.sync(pi);
    }
    /// ServerPlayer.tellNeutralMobsThatIDied (forgiveDeadPlayers): every iron golem meeting the player's cell inflated by 32, 10, 32 that is
    /// angry at the player stops (NeutralMob.playerDied).
    pub fn neutral_player_died(&mut self, pi: usize) {
        if !self.rule("forgiveDeadPlayers") { return; }
        let p = &self.players[pi];
        let c = [p.pos[0].floor(), p.pos[1].floor(), p.pos[2].floor()];
        let area = [c[0] - 32.0, c[1] - 10.0, c[2] - 32.0, c[0] + 33.0, c[1] + 11.0, c[2] + 33.0];
        let eid = p.eid;
        for m in self.ents.mobs.iter_mut().flatten() {
            if !m.removed && m.kind == Kind::IronGolem && meets(&m.bb(), &area) && m.own.anger_target == Some(eid) { m.stop_being_angry(); }
        }
    }
    /// Level.getNearestPlayer(conditions with a selector, mob, x, y, z): TargetingConditions.test runs the selector before the combat checks.
    pub fn nearest_player_where(&self, m: &mut Mob, cond: &Cond, at: [f64; 3], sel: &dyn Fn(&Server, &Mob, &Liv) -> bool) -> Option<i32> {
        let mut best: Option<(f64, i32)> = None;
        for pi in 0..self.players.len() {
            let l = self.player_liv(pi);
            if l.id == m.id || !l.alive || l.spectator || !sel(self, m, &l) { continue; }
            if !self.cond_test(m, cond, &l) { continue; }
            let d = dist2(l.pos, at);
            if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
        }
        best.map(|b| b.1)
    }
    /// NearestAttackableTargetGoal.findTarget for a mob class: Level.getEntitiesOfClass over the box inflated by (follow range, 4, follow
    /// range) in section order, then EntityGetter.getNearestEntity (the selector, the conditions, the smallest distance to the eyes' x, y,
    /// z wins, the first of equals).
    pub fn nearest_mob(&mut self, m: &mut Mob, cond: &Cond, at: [f64; 3], sel: &dyn Fn(Kind) -> bool) -> Option<i32> {
        let f = m.a.follow.value();
        let b = m.bb();
        let list = self.entities_in([b[0] - f, b[1] - 4.0, b[2] - f, b[3] + f, b[4] + 4.0, b[5] + f], Some(m.id));
        let mut best: Option<(f64, i32)> = None;
        for l in list {
            let Some(k) = l.kind else { continue };
            if l.player.is_some() || !l.alive || !sel(k) { continue; }
            if !self.cond_test(m, cond, &l) { continue; }
            let d = dist2(l.pos, at);
            if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
        }
        best.map(|b| b.1)
    }
    /// ServerLevel.levelEvent(null, type, pos, data): ClientboundLevelEventPacket to every player under 64 blocks of the cell's corner.
    pub fn level_event(&mut self, ty: i32, c: P, data: i32) {
        let j = crate::json::J::o(vec![("effectId", crate::json::J::n(ty as f64)), ("location", crate::json::J::o(vec![("x", crate::json::J::n(c[0])), ("y", crate::json::J::n(c[1])), ("z", crate::json::J::n(c[2]))])),
            ("data", crate::json::J::n(data as f64)), ("global", crate::json::J::Bool(false))]);
        for v in 0..self.players.len() {
            let p = self.players[v].pos;
            let (dx, dy, dz) = (c[0] as f64 - p[0], c[1] as f64 - p[1], c[2] as f64 - p[2]);
            if dx * dx + dy * dy + dz * dz < 64.0 * 64.0 { self.send(v, "world_event", j.clone()); }
        }
    }
    /// CarvedPumpkinBlock.spawnGolemInWorld after clearPatternBlocks: EntityType.IRON_GOLEM.create (no finalizeSpawn), setPlayerCreated(true),
    /// moveTo(x + 0.5, y + 0.05, z + 0.5, 0, 0), addFreshEntity.
    pub fn spawn_player_golem(&mut self, c: P) -> i32 {
        let mut m = self.new_mob(Kind::IronGolem, [c[0] as f64 + 0.5, c[1] as f64 + 0.05, c[2] as f64 + 0.5], 0.0);
        m.own.player_created = true; m.dirty.own = true;
        self.add_mob(m)
    }
    /// SpawnUtil.trySpawnMob: `tries` times a cell at +-range sideways and `k` up (Mth.randomBetweenInclusive on Level.random, x then z),
    /// moveToPossibleSpawnPosition down to -k by the strategy, EntityType.create (yaw Mth.wrapDegrees(nextFloat x 360), finalizeSpawn with
    /// the reason, playAmbientSound), then Mob.checkSpawnRules (the walk target value >= 0) and checkSpawnObstruction; the first that passes
    /// is added (the world border is taken as far away). The spawned mob's id.
    pub fn try_spawn_mob(&mut self, kind: Kind, reason: &str, at: P, tries: i32, range: i32, k: i32, strategy: Strategy) -> Option<i32> {
        for _ in 0..tries {
            let x = self.s.rt.random.next_int_between_inclusive(-range, range);
            let z = self.s.rt.random.next_int_between_inclusive(-range, range);
            let Some(c) = self.move_to_possible_spawn(k, [at[0] + x, at[1] + k, at[2] + z], strategy) else { continue };
            let yaw = super::wrap(self.s.rt.random.next_float() * 360.0);
            let mut m = self.new_mob(kind, [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5], yaw);
            let mut g = None;
            self.finalize_spawn(&mut m, reason, &mut g);
            if kind.has_ambient_sound() { m.voice(); }
            if goals::walk_target(self, &m, m.cell()) >= 0.0 && self.spawn_obstruction_ok(&m) { return Some(self.add_mob(m)); }
        }
        None
    }
    /// SpawnUtil.moveToPossibleSpawnPosition: from the cell down 2k + 1 times, the first cell whose block below the strategy accepts.
    fn move_to_possible_spawn(&self, k: i32, start: P, strategy: Strategy) -> Option<P> {
        let get = |q: P| self.s.blk(q[0], q[1], q[2]).unwrap_or(self.d.air);
        let mut pos = start;
        let mut above = get(pos);
        for _ in 0..(2 * k + 1).max(0) {
            pos[1] -= 1;
            let below = get(pos);
            if strategy.can_spawn_on(self, pos, below, above) { return Some([pos[0], pos[1] + 1, pos[2]]); }
            above = below;
        }
        None
    }
    /// Mob.checkSpawnObstruction (Level.isUnobstructed) with IronGolem's override: something to stand on (Block.isFaceFull of the collision
    /// shape's top), the two cells above valid empty spawn blocks with their fluids, the feet's cell without its fluid, unobstructed.
    pub fn spawn_obstruction_ok(&mut self, m: &Mob) -> bool {
        if m.kind == Kind::IronGolem {
            let c = m.cell();
            if !face_full_up(self, [c[0], c[1] - 1, c[2]]) { return false; }
            for i in 1..3 { if !self.valid_empty_spawn([c[0], c[1] + i, c[2]], m.kind, true) { return false; } }
            if !self.valid_empty_spawn(c, m.kind, false) { return false; }
        }
        let b = m.bb();
        !self.entities_in(b, None).iter().any(|l| l.alive && meets(&l.bb(), &b))
    }
    /// NaturalSpawner.isValidEmptySpawnBlock (the fluid checked only when `fluid`: the golem passes Fluids.EMPTY for its feet).
    fn valid_empty_spawn(&self, q: P, kind: Kind, fluid: bool) -> bool {
        let b = self.bf(q);
        !b.full && !b.signal && !(fluid && b.fluid != 0) && !b.no_spawn_inside && !(b.danger || b.burning && !kind.fire_immune())
    }
}
/// Block.isFaceFull(collision shape, UP), as one box covering the whole top (unions of several boxes that cover it are not recognised).
fn face_full_up(srv: &Server, q: P) -> bool {
    let id = srv.s.blk(q[0], q[1], q[2]).unwrap_or(srv.d.air);
    crate::fluid::coll(&srv.d, id).iter().any(|b| b[4] >= 1.0 && b[0] <= 0.0 && b[2] <= 0.0 && b[3] >= 1.0 && b[5] >= 1.0)
}

/// SpawnUtil.Strategy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strategy { LegacyIronGolem, OnTopOfCollider }
impl Strategy {
    /// Strategy.canSpawnOn(level, below pos, below state, above pos, above state).
    fn can_spawn_on(self, srv: &Server, below_pos: P, below: u16, above: u16) -> bool {
        let (bn, an) = (srv.d.block(below).name.as_str(), srv.d.block(above).name.as_str());
        match self {
            Strategy::LegacyIronGolem => {
                let refused = matches!(bn, "cobweb" | "cactus" | "glass_pane" | "conduit" | "ice" | "tnt" | "glowstone" | "beacon" | "sea_lantern" | "frosted_ice" | "tinted_glass" | "glass")
                    || bn.ends_with("_stained_glass_pane") || bn.ends_with("_stained_glass") || bn.ends_with("_leaves");
                !refused && (matches!(an, "air" | "cave_air" | "void_air") || matches!(an, "water" | "lava")) && (srv.ents.table.get(below).solid || bn == "powder_snow")
            }
            Strategy::OnTopOfCollider => crate::fluid::coll(&srv.d, above).is_empty() && face_full_up(srv, below_pos),
        }
    }
}

/// DefaultRandomPos.getPosTowards (no restriction: GoalUtils.mobRestricted is false): RandomPos.generateRandomPos over ten tries of
/// generateRandomDirectionWithinRadians toward the target, generateRandomPosTowardDirection, then the limits, a stable destination and no
/// malus; the best walk target value (the first of equals).
pub fn default_random_pos_towards(srv: &mut Server, m: &mut Mob, i: i32, j: i32, to: [f64; 3], d: f64) -> Option<[f64; 3]> {
    let v = [to[0] - m.pos[0], to[1] - m.pos[1], to[2] - m.pos[2]];
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let dir = random_direction_within_radians(&mut m.rng, i, j, 0, v[0], v[2], d)?;
        let p = goals::toward(m, dir);
        if !goals::outside(p) && goals::stable_for(srv, m, p) && !goals::has_malus(srv, m, p) { Some(p) } else { None }
    })
}
/// RandomPos.generateRandomDirectionWithinRadians: the angle Mth.atan2(z, x) - PI/2 (float) + (2 nextFloat - 1) x d, the distance
/// sqrt(nextDouble) x SQRT_OF_TWO (float) x i; outside +-i: none (no y draw); else y nextInt(2j + 1) - j + k, BlockPos.containing.
pub fn random_direction_within_radians(r: &mut JRandom, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> Option<P> {
    let g = super::atan2(e, d) - std::f32::consts::FRAC_PI_2 as f64;
    let h = g + (2.0f32 * r.next_float() - 1.0f32) as f64 * f;
    let l = r.next_double().sqrt() * (2.0f32.sqrt()) as f64 * i as f64;
    let m = -l * h.sin();
    let n = l * h.cos();
    if m.abs() > i as f64 || n.abs() > i as f64 { return None; }
    let o = r.next_int_b(2 * j + 1) - j + k;
    Some([m.floor() as i32, o, n.floor() as i32])
}

// ---- the village goals ----
/// BehaviorUtils.findSectionClosestToVillage: of SectionPos.cube(sec, r) (x fastest, then y, then z) the sections nearer to a village than
/// `sec`, the nearest (the first of equals); None where vanilla returns `sec` itself.
fn section_closest_to_village(srv: &mut Server, sec: (i32, i32, i32), r: i32) -> Option<(i32, i32, i32)> {
    let poi = &mut srv.s.rt.poi;
    let j = poi.sections_to_village(sec);
    let mut best: Option<(i32, (i32, i32, i32))> = None;
    for z in sec.2 - r..=sec.2 + r { for y in sec.1 - r..=sec.1 + r { for x in sec.0 - r..=sec.0 + r {
        let l = poi.sections_to_village((x, y, z));
        if l < j && best.map_or(true, |b| l < b.0) { best = Some((l, (x, y, z))); }
    } } }
    best.map(|b| b.1)
}
/// MoveBackToVillageGoal.getPosition: DefaultRandomPos.getPosTowards(10, 7, atBottomCenterOf(the section's centre), PI / 2).
pub fn move_back_position(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    let c = m.cell();
    let s = section_closest_to_village(srv, (c[0] >> 4, c[1] >> 4, c[2] >> 4), 2)?;
    let to = [(s.0 * 16 + 8) as f64 + 0.5, (s.1 * 16 + 8) as f64, (s.2 * 16 + 8) as f64 + 0.5];
    default_random_pos_towards(srv, m, 10, 7, to, std::f32::consts::FRAC_PI_2 as f64)
}
/// GolemRandomStrollInVillageGoal.getPosition: two floats of Level.random; under 0.3 (the second) anywhere, else a villager who wants a
/// golem and a POI, in the order the first float picks (under 0.7 the villager first), then anywhere.
pub fn village_stroll_position(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    let f = srv.s.rt.random.next_float();
    if srv.s.rt.random.next_float() < 0.3 { return goals::land_random_pos(srv, m, 10, 7); }
    let p = if f < 0.7 {
        towards_villager_who_wants_golem(srv, m).or_else(|| towards_poi(srv, m))
    } else {
        towards_poi(srv, m).or_else(|| towards_villager_who_wants_golem(srv, m))
    };
    p.or_else(|| goals::land_random_pos(srv, m, 10, 7))
}
/// GolemRandomStrollInVillageGoal.getPositionTowardsVillagerWhoWantsGolem: the villagers meeting the box inflated by 32 that want a golem,
/// one by Level.random.nextInt, LandRandomPos.getPosTowards its position.
fn towards_villager_who_wants_golem(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    let b = m.bb();
    let mut list = srv.villagers_in([b[0] - 32.0, b[1] - 32.0, b[2] - 32.0, b[3] + 32.0, b[4] + 32.0, b[5] + 32.0]);
    list.retain(|&v| srv.villager_wants_golem(v));
    if list.is_empty() { return None; }
    let i = srv.s.rt.random.next_int_b(list.len() as i32) as usize;
    let to = srv.liv(*list.get(i)?)?.pos;
    land_random_pos_towards(srv, m, 10, 7, to)
}
/// GolemRandomStrollInVillageGoal.getPositionTowardsPoi: getRandomVillageSection (of SectionPos.cube(the golem's, 2) those at distance 0,
/// one by Level.random.nextInt), getRandomPoiWithinSection (the occupied POIs within 8 of its centre, one by nextInt),
/// LandRandomPos.getPosTowards its bottom centre.
fn towards_poi(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    let c = m.cell();
    let (sx, sy, sz) = (c[0] >> 4, c[1] >> 4, c[2] >> 4);
    let mut secs = vec![];
    for z in sz - 2..=sz + 2 { for y in sy - 2..=sy + 2 { for x in sx - 2..=sx + 2 {
        if srv.s.rt.poi.sections_to_village((x, y, z)) == 0 { secs.push((x, y, z)); }
    } } }
    if secs.is_empty() { return None; }
    let i = srv.s.rt.random.next_int_b(secs.len() as i32) as usize;
    let s = *secs.get(i)?;
    let list: Vec<P> = srv.s.rt.poi.get_in_range(&|_| true, [s.0 * 16 + 8, s.1 * 16 + 8, s.2 * 16 + 8], 8, crate::poi::Occupancy::IsOccupied).map(|r| r.pos()).collect();
    if list.is_empty() { return None; }
    let k = srv.s.rt.random.next_int_b(list.len() as i32) as usize;
    let q = *list.get(k)?;
    land_random_pos_towards(srv, m, 10, 7, [q[0] as f64 + 0.5, q[1] as f64, q[2] as f64 + 0.5])
}
/// LandRandomPos.getPosTowards (no restriction): ten tries of generateRandomDirectionWithinRadians (spread PI / 2) toward the target,
/// generateRandomPosTowardDirection (the limits, a stable destination), movePosUpOutOfSolid; the best walk target value.
pub fn land_random_pos_towards(srv: &mut Server, m: &mut Mob, i: i32, j: i32, to: [f64; 3]) -> Option<[f64; 3]> {
    let v = [to[0] - m.pos[0], to[1] - m.pos[1], to[2] - m.pos[2]];
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let dir = random_direction_within_radians(&mut m.rng, i, j, 0, v[0], v[2], std::f32::consts::FRAC_PI_2 as f64)?;
        let p = goals::toward(m, dir);
        if goals::outside(p) || !goals::stable_for(srv, m, p) { return None; }
        goals::move_up_out_of_solid(srv, m, p)
    })
}
/// OfferFlowerGoal.canUse's search: Level.getNearestEntity(Villager.class, forNonCombat().range(6), golem, its position, its box inflated
/// by 6, 2, 6): the nearest that passes, the first of equals.
pub fn flower_villager(srv: &mut Server, m: &mut Mob) -> Option<i32> {
    let b = m.bb();
    let cond = Cond::non_combat(6.0);
    let mut best: Option<(f64, i32)> = None;
    for id in srv.villagers_in([b[0] - 6.0, b[1] - 2.0, b[2] - 6.0, b[3] + 6.0, b[4] + 2.0, b[5] + 6.0]) {
        let Some(l) = srv.liv(id) else { continue };
        if !srv.cond_test(m, &cond, &l) { continue; }
        let d = dist2(l.pos, m.pos);
        if best.map_or(true, |b| d < b.0) { best = Some((d, id)); }
    }
    best.map(|b| b.1)
}
/// IronGolem.offerFlower: offerFlowerTick 400 and entity event 11, or 0 and event 34.
pub fn offer_flower(srv: &mut Server, m: &mut Mob, on: bool) {
    m.own.offer_flower = if on { 400 } else { 0 };
    srv.ents.ev.push(Ev::Status(m.id, if on { 11 } else { 34 }));
}
/// DefendVillageTargetGoal.canUse's search: the villagers and players (their position inside) of the box inflated by 10, 8, 10 that pass
/// forCombat().range(64); the last player in the villagers x players loops whom a villager holds at -100 or less. None: no new one.
pub fn defend_village_scan(srv: &mut Server, m: &mut Mob) -> Option<i32> {
    let b = m.bb();
    let a = [b[0] - 10.0, b[1] - 8.0, b[2] - 10.0, b[3] + 10.0, b[4] + 8.0, b[5] + 10.0];
    let cond = Cond::combat(64.0);
    let mut villagers = srv.villagers_in(a);
    villagers.retain(|&id| srv.liv(id).map_or(false, |l| srv.cond_test(m, &cond, &l)));
    let mut players = vec![];
    for pi in 0..srv.players.len() {
        let l = srv.player_liv(pi);
        if (0..3).all(|k| l.pos[k] >= a[k] && l.pos[k] < a[k + 3]) && srv.cond_test(m, &cond, &l) { players.push(l.id); }
    }
    let mut found = None;
    for &v in &villagers { for &p in &players { if srv.villager_reputation(v, p) <= -100 { found = Some(p); } } }
    found
}

// ---- BlockPattern ----
/// A BlockInWorld predicate: the state read at the cell (None: the chunk is not loaded, BlockInWorld.getState's null).
pub type Pred = fn(&Sim, Option<u16>) -> bool;
fn any(_: &Sim, _: Option<u16>) -> bool { true }
fn never(_: &Sim, _: Option<u16>) -> bool { false }
fn named(s: &Sim, st: Option<u16>, f: fn(&str) -> bool) -> bool { st.map_or(false, |b| f(s.d.block(b).name.as_str())) }
/// CarvedPumpkinBlock.PUMPKINS_PREDICATE.
pub fn pumpkin(s: &Sim, st: Option<u16>) -> bool { named(s, st, |n| n == "carved_pumpkin" || n == "jack_o_lantern") }
/// BlockInWorld.hasState(BlockStatePredicate.forBlock(IRON_BLOCK)).
pub fn iron_block(s: &Sim, st: Option<u16>) -> bool { named(s, st, |n| n == "iron_block") }
/// blockInWorld.getState().isAir() (an unloaded cell's null is taken as not air).
pub fn is_air(s: &Sim, st: Option<u16>) -> bool { named(s, st, |n| matches!(n, "air" | "cave_air" | "void_air")) }

/// Direction.values() order (DOWN, UP, NORTH, SOUTH, WEST, EAST) as steps.
pub const DIRS: [P; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];

/// BlockPatternBuilder: aisles of rows of characters, ' ' matches anything, every other character its `where` predicate.
pub struct Builder { aisles: Vec<Vec<Vec<char>>>, lookup: Vec<(char, Pred)> }
impl Builder {
    pub fn start() -> Builder { Builder { aisles: vec![], lookup: vec![(' ', any as Pred)] } }
    pub fn aisle(mut self, rows: &[&str]) -> Builder { self.aisles.push(rows.iter().map(|r| r.chars().collect()).collect()); self }
    pub fn where_(mut self, c: char, p: Pred) -> Builder { self.lookup.retain(|e| e.0 != c); self.lookup.push((c, p)); self }
    /// BlockPatternBuilder.build: pattern[aisle][row][column] (a character without a predicate never matches; vanilla refuses to build).
    pub fn build(self) -> BlockPattern {
        let pat: Vec<Vec<Vec<Pred>>> = self.aisles.iter().map(|a| a.iter().map(|r| r.iter().map(|c| self.lookup.iter().find(|e| e.0 == *c).map_or(never as Pred, |e| e.1)).collect()).collect()).collect();
        let depth = pat.len() as i32;
        let height = pat.first().map_or(0, |a| a.len()) as i32;
        let width = pat.first().and_then(|a| a.first()).map_or(0, |r| r.len()) as i32;
        BlockPattern { pat, depth, height, width }
    }
}
/// BlockPattern.
pub struct BlockPattern { pat: Vec<Vec<Vec<Pred>>>, pub depth: i32, pub height: i32, pub width: i32 }
/// BlockPattern.BlockPatternMatch with its LoadingCache of BlockInWorld (the states as first read).
pub struct Match { pub front_top_left: P, pub forwards: P, pub up: P, pub width: i32, pub height: i32, pub depth: i32, cache: HashMap<P, Option<u16>> }
impl Match {
    /// BlockPatternMatch.getBlock(i, j, k).getPos().
    pub fn pos(&self, i: i32, j: i32, k: i32) -> P { translate_and_rotate(self.front_top_left, self.forwards, self.up, i, j, k) }
    /// The cached state at (i, j, k), else the level's now (BlockInWorld.getState).
    pub fn state(&self, s: &Sim, i: i32, j: i32, k: i32) -> Option<u16> { let q = self.pos(i, j, k); self.cache.get(&q).copied().unwrap_or_else(|| s.blk(q[0], q[1], q[2])) }
}
/// BlockPattern.translateAndRotate: up x -j + (forwards x up) x i + forwards x k (Vec3i.cross).
pub fn translate_and_rotate(p: P, f: P, u: P, i: i32, j: i32, k: i32) -> P {
    let c = [f[1] * u[2] - f[2] * u[1], f[2] * u[0] - f[0] * u[2], f[0] * u[1] - f[1] * u[0]];
    [p[0] + u[0] * -j + c[0] * i + f[0] * k, p[1] + u[1] * -j + c[1] * i + f[1] * k, p[2] + u[2] * -j + c[2] * i + f[2] * k]
}
impl BlockPattern {
    /// BlockPattern.matches(pos, forwards, up, cache): every column, row and aisle (i, then j, then k inside) passes its predicate.
    fn matches(&self, s: &Sim, p: P, f: P, u: P, cache: &mut HashMap<P, Option<u16>>) -> bool {
        for i in 0..self.width { for j in 0..self.height { for k in 0..self.depth {
            let q = translate_and_rotate(p, f, u, i, j, k);
            let st = *cache.entry(q).or_insert_with(|| s.blk(q[0], q[1], q[2]));
            if !(self.pat[k as usize][j as usize][i as usize])(s, st) { return false; }
        } } }
        true
    }
    /// BlockPattern.find: every cell of BlockPos.betweenClosed(pos, pos + (n - 1)) (x fastest, then y, then z; n the largest dimension),
    /// every forwards and up of Direction.values() that are not on one axis; the first match.
    pub fn find(&self, s: &Sim, p: P) -> Option<Match> {
        let mut cache = HashMap::new();
        let n = self.width.max(self.height).max(self.depth);
        for z in 0..n { for y in 0..n { for x in 0..n {
            let q = [p[0] + x, p[1] + y, p[2] + z];
            for f in DIRS { for u in DIRS {
                if u == f || u == [-f[0], -f[1], -f[2]] { continue; }
                if self.matches(s, q, f, u, &mut cache) { return Some(Match { front_top_left: q, forwards: f, up: u, width: self.width, height: self.height, depth: self.depth, cache }); }
            } }
        } } }
        None
    }
}
/// CarvedPumpkinBlock.getOrCreateSnowGolemFull.
pub fn snow_golem_full() -> BlockPattern { Builder::start().aisle(&["^", "#", "#"]).where_('^', pumpkin).where_('#', snow_block).build() }
pub fn snow_block(s: &Sim, st: Option<u16>) -> bool { named(s, st, |n| n == "snow_block") }
/// CarvedPumpkinBlock.getOrCreateIronGolemFull.
pub fn iron_golem_full() -> BlockPattern { Builder::start().aisle(&["~^~", "###", "~#~"]).where_('^', pumpkin).where_('#', iron_block).where_('~', is_air).build() }
/// CarvedPumpkinBlock.getOrCreateIronGolemBase (canSpawnGolem: dispensers placing a pumpkin).
pub fn iron_golem_base() -> BlockPattern { Builder::start().aisle(&["~ ~", "###", "~#~"]).where_('#', iron_block).where_('~', is_air).build() }

/// CarvedPumpkinBlock.onPlace -> trySpawnGolem for the iron golem (the snow golem's pattern, checked first in vanilla, is not modelled):
/// clearPatternBlocks (each column, each row: air with flags 2, level event 2001 with the state's id), the golem at getBlock(1, 2, 0) for
/// the server (Effect::Golem, after the level events), then updatePatternBlocks (Level.blockUpdated with AIR). The golem joins the level
/// once the block step returns (vanilla adds it between the two loops).
pub fn try_spawn_golem(s: &mut Sim, p: P) {
    // the snow golem's pattern first (unit U4): the golem at getBlock(0, 2, 0)
    let (mt, snow) = match snow_golem_full().find(s, p) { Some(mt) => (mt, true), None => match iron_golem_full().find(s, p) { Some(mt) => (mt, false), None => return } };
    let air = s.d.air;
    for i in 0..mt.width { for j in 0..mt.height {
        let (q, st) = (mt.pos(i, j, 0), mt.state(s, i, j, 0).unwrap_or(air));
        crate::redstone::level_set(s, q, air, 2);
        s.rs.out.push(Effect::LevelEvent(2001, q, st));
    } }
    s.rs.out.push(if snow { Effect::SnowGolem(mt.pos(0, 2, 0)) } else { Effect::Golem(mt.pos(1, 2, 0)) });
    for i in 0..mt.width { for j in 0..mt.height { crate::redstone::update_neighbors(s, mt.pos(i, j, 0)); } }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::{cmd, q};
    use super::super::tests::flat;
    use super::super::spawn;
    use super::*;
    use crate::json::J;

    fn golem(s: &mut Server, pos: [f64; 3]) -> Mob { let mut m = s.new_mob(Kind::IronGolem, pos, 0.0); m.ground = true; m }

    /// IronGolem.createAttributes (Mob.createMobAttributes + 100 health, 0.25 speed, knockback resistance 1, 15 damage, step 1), sized
    /// 1.4 x 2.7 with the default eye 0.85 x height, MISC (persistent: never despawns, not counted by the spawner), tracking range 10,
    /// FALL_DAMAGE_IMMUNE, keeps its air, no ambient sound.
    #[test]
    fn golem_attributes_and_dimensions() {
        let mut s = flat(3);
        let m = golem(&mut s, [0.5, 64.0, 0.5]);
        assert_eq!((m.hp, m.max_hp()), (100.0, 100.0));
        assert_eq!((m.a.speed.value(), m.a.kb_res.value(), m.a.damage.value(), m.a.step.value(), m.a.follow.value()), (0.25, 1.0, 15.0, 1.0, 16.0));
        assert_eq!((m.w, m.h, m.eye), (1.4f32, 2.7f32, 2.7f32 * 0.85f32));
        assert_eq!(m.eye, 2.295f32);
        assert_eq!((Kind::IronGolem.cat(), Kind::IronGolem.tracking(), Kind::of("minecraft:iron_golem")), (super::super::Cat::Misc, 10, Some(Kind::IronGolem)));
        assert!(Kind::IronGolem.fall_immune() && Kind::IronGolem.keeps_air() && !Kind::IronGolem.has_ambient_sound() && !Kind::IronGolem.monster());
        assert!(!s.remove_when_far(&m));
        // a fall of 20 blocks does nothing (causeFallDamage returns at the tag)
        let mut m = m;
        s.cause_fall_damage(&mut m, 20.0, 1.0);
        assert_eq!(m.hp, 100.0);
        // the goal lists in IronGolem.registerGoals' order
        let pr: Vec<i32> = m.goals.list.iter().map(|w| w.prio).collect();
        assert_eq!(pr, vec![1, 2, 2, 4, 5, 7, 8]);
        assert!(matches!(m.goals.list[1].g, goals::G::MoveTowards { .. }) && matches!(m.goals.list[2].g, goals::G::MoveBack { .. }));
        assert!(matches!(m.goals.list[3].g, goals::G::VillageStroll { .. }) && matches!(m.goals.list[4].g, goals::G::OfferFlower { .. }));
        assert!(matches!(m.targets.list[0].g, goals::G::DefendVillage { .. }));
        let tp: Vec<i32> = m.targets.list.iter().map(|w| w.prio).collect();
        assert_eq!(tp, vec![1, 2, 3, 3, 4]);
        assert!(matches!(m.targets.list[2].g, goals::G::Nearest { want: goals::Want::AngryPlayer, interval: 5, .. }));
        assert!(matches!(m.targets.list[3].g, goals::G::Nearest { want: goals::Want::Enemy, interval: 3, .. }));
    }

    /// IronGolem.doHurtTarget: 15 / 2 + nextInt(15) from the golem's own random, event 4 and attackAnimationTick 10, the zombie's armour 2
    /// (CombatRules), then its motion + 0.4F up (knockback resistance 0, off the ground so the hurt's knockback keeps y).
    #[test]
    fn golem_do_hurt_target_rolls_damage_and_launches() {
        let mut s = flat(3);
        s.day = 18000;
        let zid = spawn::summon(&mut s, Kind::Zombie, [2.5, 64.0, 0.5]);
        if let Some(z) = s.ents.get_mut(zid) { z.ground = false; z.vel = [0.0; 3]; z.a.kb_res.remove("random_spawn_bonus"); z.a.max_health.base = 200.0; z.hp = 200.0; }
        let mut g = golem(&mut s, [0.5, 64.0, 0.5]);
        g.rng = JRandom::new(12345);
        let roll = JRandom::new(12345).next_int_b(15);
        let t = s.liv(zid).unwrap();
        let hp0 = s.ents.get(zid).unwrap().hp;
        assert!(s.do_hurt_target(&mut g, &t));
        let z = s.ents.get(zid).unwrap();
        let want = super::super::damage_after_absorb(7.5 + roll as f32, 2.0, 0.0);
        assert!((hp0 - z.hp - want).abs() < 1e-4, "roll {} {} {}", roll, hp0 - z.hp, want);
        assert_eq!(z.vel[1], 0.4f32 as f64);
        assert_eq!(g.own.attack_anim, 10);
        assert!(s.ents.ev.iter().any(|e| matches!(*e, Ev::Status(id, 4) if id == g.id)));
        assert!(g.last_hurt_mob.is_none());
        // the animation counts down in aiStep
        s.golem_ai_step(&mut g);
        assert_eq!(g.own.attack_anim, 9);
        // a second roll from the next draws: the stream continues
        let mut r = JRandom::new(12345); r.next_int_b(15);
        assert_eq!(g.rng.state(), r.state());
    }

    /// Crackiness.GOLEM (0.75, 0.5, 0.25) by health / max health.
    #[test]
    fn golem_crackiness_thresholds() {
        assert_eq!(crackiness(100.0, 100.0), Crack::None);
        assert_eq!(crackiness(75.0, 100.0), Crack::None);
        assert_eq!(crackiness(74.9, 100.0), Crack::Low);
        assert_eq!(crackiness(50.0, 100.0), Crack::Low);
        assert_eq!(crackiness(49.9, 100.0), Crack::Medium);
        assert_eq!(crackiness(25.0, 100.0), Crack::Medium);
        assert_eq!(crackiness(24.9, 100.0), Crack::High);
        assert_eq!(crackiness(0.0, 100.0), Crack::High);
    }

    /// IronGolem.mobInteract through the interact packet: 25 health for an iron ingot, two pitch draws, one ingot used in survival; at full
    /// health nothing happens (PASS: no draw, no ingot); creative keeps the ingot; out of reach nothing.
    #[test]
    fn golem_iron_ingot_repair() {
        let mut s = flat(3);
        let g = golem(&mut s, [2.5, 64.0, 0.5]);
        let id = s.add_mob(g);
        let me = 0;
        let slot = 36 + s.players[me].held;
        s.players[me].inv[slot] = Some(super::super::super::items::Item::new("iron_ingot", 3));
        if let Some(m) = s.ents.get_mut(id) { m.hp = 50.0; m.rng = JRandom::new(7); }
        q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
        let mut r = JRandom::new(7); r.next_float(); r.next_float();
        assert_eq!(s.ents.get(id).unwrap().hp, 75.0);
        assert_eq!(s.ents.get(id).unwrap().rng.state(), r.state());
        assert_eq!(s.players[me].inv[slot].as_ref().map(|i| i.n), Some(2));
        q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
        assert_eq!(s.ents.get(id).unwrap().hp, 100.0);
        assert_eq!(s.players[me].inv[slot].as_ref().map(|i| i.n), Some(1));
        let st = s.ents.get(id).unwrap().rng.state();
        q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
        assert_eq!((s.ents.get(id).unwrap().rng.state(), s.players[me].inv[slot].as_ref().map(|i| i.n)), (st, Some(1)));
        s.players[me].gm = 1;
        if let Some(m) = s.ents.get_mut(id) { m.hp = 10.0; }
        q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
        assert_eq!((s.ents.get(id).unwrap().hp, s.players[me].inv[slot].as_ref().map(|i| i.n)), (35.0, Some(1)));
        s.players[me].gm = 0;
        if let Some(m) = s.ents.get_mut(id) { m.pos = [20.5, 64.0, 0.5]; }
        q(&mut s, &format!(r#"{{"op":"interact","p":"A","target":{},"hand":0}}"#, id));
        assert_eq!(s.ents.get(id).unwrap().hp, 35.0);
    }

    /// BlockPattern.find over the iron golem's T: upright with the arms along x or z, upside down, lying on its side, each found from the
    /// pumpkin's cell with the leg at getBlock(1, 2, 0); a missing arm or a block in a corner (~ must be air) is no match.
    #[test]
    fn golem_block_pattern_matches_each_orientation_and_not_a_broken_one() {
        let mut s = flat(3);
        s.s.rt.on = false;   // raw cells: the pumpkin's onPlace would take the golem away
        // (pumpkin, body centre direction from the pumpkin = -up, arm axis)
        let cases: [(P, P, P); 5] = [([0, 70, 0], [0, -1, 0], [1, 0, 0]), ([5, 70, 5], [0, -1, 0], [0, 0, 1]), ([-6, 66, 4], [0, 1, 0], [1, 0, 0]),
            ([-6, 70, -6], [1, 0, 0], [0, 0, 1]), ([6, 70, -6], [0, 0, -1], [0, 1, 0])];
        let set = |s: &mut Server, p: P, n: &str| { let id = s.d.bid(n); s.s.set(p[0], p[1], p[2], id); };
        for (head, down, arm) in cases {
            let body = [head[0] + down[0], head[1] + down[1], head[2] + down[2]];
            let leg = [body[0] + down[0], body[1] + down[1], body[2] + down[2]];
            set(&mut s, body, "iron_block"); set(&mut s, leg, "iron_block");
            set(&mut s, [body[0] + arm[0], body[1] + arm[1], body[2] + arm[2]], "iron_block");
            set(&mut s, [body[0] - arm[0], body[1] - arm[1], body[2] - arm[2]], "iron_block");
            set(&mut s, head, "carved_pumpkin");
            let m = iron_golem_full().find(&s.s, head).expect("a match");
            assert_eq!(m.pos(1, 0, 0), head, "{:?}", head);
            assert_eq!(m.pos(1, 2, 0), leg, "{:?}", head);
            assert_eq!(m.up, [-down[0], -down[1], -down[2]]);
            assert!(iron_golem_base().find(&s.s, head).is_some());
            // a corner next to the leg filled: no match; emptied again: a match; one arm gone: none
            let corner = [leg[0] + arm[0], leg[1] + arm[1], leg[2] + arm[2]];
            set(&mut s, corner, "stone");
            assert!(iron_golem_full().find(&s.s, head).is_none(), "{:?}", head);
            set(&mut s, corner, "air");
            assert!(iron_golem_full().find(&s.s, head).is_some());
            set(&mut s, [body[0] + arm[0], body[1] + arm[1], body[2] + arm[2]], "air");
            assert!(iron_golem_full().find(&s.s, head).is_none());
        }
        // translateAndRotate: forwards NORTH, up UP: NORTH x UP is EAST (x + 1 per column), rows go down
        assert_eq!(translate_and_rotate([0, 0, 0], [0, 0, -1], [0, 1, 0], 2, 1, 0), [2, -1, 0]);
    }

    /// Placing the pumpkin last: the five blocks and the four air cells become air (nine level events 2001 with the old states), the golem
    /// stands at the leg + (0.5, 0.05, 0.5), player-made (DATA_FLAGS_ID 1 in its entity data), and is sent as an iron_golem.
    #[test]
    fn golem_summoned_by_placing_the_pumpkin_last() {
        let mut s = flat(3);
        for c in ["setblock 4 64 0 minecraft:iron_block", "setblock 3 65 0 minecraft:iron_block", "setblock 4 65 0 minecraft:iron_block", "setblock 5 65 0 minecraft:iron_block"] { cmd(&mut s, c); }
        assert_eq!(s.ents.count(), 0);
        let a = q(&mut s, r#"{"op":"cmd","p":"A","line":"setblock 4 66 0 minecraft:carved_pumpkin"}"#);
        let ev: Vec<&J> = a.get("out").arr().iter().filter(|p| p.at(1).s() == "world_event").collect();
        assert_eq!(ev.len(), 9);
        assert!(ev.iter().all(|e| e.at(2).get("effectId").i() == 2001));
        let iron = s.d.bid("iron_block") as i64;
        assert_eq!(ev.iter().filter(|e| e.at(2).get("data").i() == iron).count(), 4);
        for x in 3..=5 { for y in 64..=66 { assert_eq!(s.s.name(x, y, 0), "air", "{} {}", x, y); } }
        let g = s.ents.live().next().expect("a golem");
        assert_eq!((g.kind, g.pos, g.own.player_created), (Kind::IronGolem, [4.5, 64.05, 0.5], true));
        let a = q(&mut s, r#"{"op":"tick"}"#);
        let sp = a.get("out").arr().iter().find(|p| p.at(1).s() == "mob_spawn").expect("spawned to A").at(2).clone();
        assert_eq!(sp.get("type").s(), "iron_golem");
        let meta = a.get("out").arr().iter().find(|p| p.at(1).s() == "mob_meta").expect("data").at(2).clone();
        assert!(meta.get("metadata").arr().iter().any(|e| e.at(0).i() == 16 && e.at(2).i() == 1));
        // the jack o'lantern does it too; a pumpkin on an incomplete T does nothing
        for c in ["setblock 4 64 6 minecraft:iron_block", "setblock 3 65 6 minecraft:iron_block", "setblock 4 65 6 minecraft:iron_block"] { cmd(&mut s, c); }
        cmd(&mut s, "setblock 4 66 6 minecraft:jack_o_lantern");
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.ents.count(), 1);
        cmd(&mut s, "setblock 4 66 6 minecraft:air");
        cmd(&mut s, "setblock 5 65 6 minecraft:iron_block");
        cmd(&mut s, "setblock 4 66 6 minecraft:jack_o_lantern");
        q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(s.ents.count(), 2);
    }

    /// NearestAttackableTargetGoal<Mob>(enemy and not a creeper): a zombie is found, a creeper never (the selector and canAttackType); a
    /// player-made golem does not take a player through the combat conditions; a zombie targets the golem (Want::Golem).
    #[test]
    fn golem_targets_a_zombie_but_not_a_creeper() {
        let mut s = flat(3);
        s.day = 18000;
        s.players[0].gm = 1;   // the zombie and the creeper leave the player alone
        let cr = spawn::summon(&mut s, Kind::Creeper, [4.5, 64.0, 0.5]);
        let mut g = golem(&mut s, [0.5, 64.0, 0.5]);
        let cond = Cond::combat(g.a.follow.value());
        let eye = [g.pos[0], g.eye_y(), g.pos[2]];
        let enemy = |k: Kind| k.monster() && k != Kind::Creeper;
        assert_eq!(s.nearest_mob(&mut g, &cond, eye, &enemy), None);
        assert_eq!(s.nearest_mob(&mut g, &cond, eye, &|_| true), None, "canAttackType refuses creepers");
        let z = spawn::summon(&mut s, Kind::Zombie, [-5.5, 64.0, 0.5]);
        g.seen.clear();
        assert_eq!(s.nearest_mob(&mut g, &cond, eye, &enemy), Some(z));
        let _ = cr;
        // the goal itself: within a few selections the target is the zombie
        let gid = s.add_mob(g);
        for _ in 0..40 { q(&mut s, r#"{"op":"tick"}"#); if s.ents.get(gid).map_or(false, |g| g.target.is_some()) { break; } }
        assert_eq!(s.ents.get(gid).and_then(|g| g.target), Some(z));
        // a zombie's NearestAttackableTargetGoal<IronGolem>
        let mut zm = s.new_mob(Kind::Zombie, [0.5, 64.0, 3.5], 0.0);
        let zc = Cond::combat(zm.a.follow.value());
        let ze = [zm.pos[0], zm.eye_y(), zm.pos[2]];
        assert_eq!(s.nearest_mob(&mut zm, &zc, ze, &|k| k == Kind::IronGolem), Some(gid));
        // canAttackType: a player-made golem and the player
        s.players[0].gm = 0;
        let mut pg = golem(&mut s, [0.5, 64.0, 2.5]);
        let pl = s.player_liv(0);
        assert!(s.cond_test(&mut pg, &Cond { los: false, ..Cond::combat(16.0) }, &pl));
        pg.own.player_created = true;
        assert!(!s.cond_test(&mut pg, &Cond { los: false, ..Cond::combat(16.0) }, &pl));
    }

    /// NeutralMob's anger: the timer is UniformInt(400, 780) from the golem's random; a new target starts it; it does not run while the
    /// target is a player; it runs down without a target and calms the golem at 0; the player's death forgives (forgiveDeadPlayers).
    #[test]
    fn golem_anger_timer_range_and_forgiveness() {
        let mut s = flat(3);
        let mut g = golem(&mut s, [0.5, 64.0, 0.5]);
        for seed in 0..200 {
            g.rng = JRandom::new(seed);
            g.start_anger_timer();
            assert_eq!(g.own.anger_time, JRandom::new(seed).next_int_b(381) + 400);
            assert!((400..=780).contains(&g.own.anger_time));
        }
        let pid = s.players[0].eid;
        g.rng = JRandom::new(99);
        g.target = Some(pid);
        s.update_persistent_anger(&mut g, true);
        let t0 = JRandom::new(99).next_int_b(381) + 400;
        assert_eq!((g.own.anger_target, g.own.anger_time), (Some(pid), t0));
        let l = s.player_liv(0);
        assert!(is_angry_at(&s, &g, &l));
        s.update_persistent_anger(&mut g, true);
        assert_eq!(g.own.anger_time, t0);
        g.target = None;
        s.update_persistent_anger(&mut g, true);
        assert_eq!(g.own.anger_time, t0 - 1);
        g.own.anger_time = 1;
        s.update_persistent_anger(&mut g, true);
        assert_eq!((g.own.anger_time, g.own.anger_target), (0, None));
        // forgiveness: an angry golem in the list calms down when the player dies
        g.target = Some(pid);
        s.update_persistent_anger(&mut g, true);
        let gid = s.add_mob(g);
        s.die(0);
        let g = s.ents.get(gid).unwrap();
        assert_eq!((g.own.anger_target, g.own.anger_time, g.target), (None, 0, None));
    }

    /// SpawnUtil.trySpawnMob(IRON_GOLEM, MOB_SUMMONED, pos, 10, 8, 6, LEGACY_IRON_GOLEM) over the flat stone floor: the first try's offsets
    /// are Level.random's two randomBetweenInclusive(-8, 8), the cell moves down from y + 6 to the first air over solid stone (y 64), the
    /// yaw is the next float; ON_TOP_OF_COLLIDER finds the same floor; a glass floor is refused by LEGACY_IRON_GOLEM.
    #[test]
    fn golem_spawn_util_legacy_finds_the_floor() {
        let mut s = flat(3);
        s.players[0].pos = [20.5, 64.0, 20.5];   // out of the way of the spawn boxes
        let mut r = s.s.rt.random.clone();
        let (dx, dz) = (r.next_int_b(17) - 8, r.next_int_b(17) - 8);
        let yaw = super::super::wrap(r.next_float() * 360.0);
        let id = s.try_spawn_mob(Kind::IronGolem, "mob_summoned", [0, 64, 0], 10, 8, 6, Strategy::LegacyIronGolem).expect("a golem");
        let g = s.ents.get(id).unwrap();
        assert_eq!((g.pos, g.yaw), ([dx as f64 + 0.5, 64.0, dz as f64 + 0.5], yaw));
        assert!(!g.own.player_created);
        let id2 = s.try_spawn_mob(Kind::IronGolem, "mob_summoned", [10, 64, 10], 10, 2, 6, Strategy::OnTopOfCollider).expect("a golem");
        assert_eq!(s.ents.get(id2).unwrap().pos[1], 64.0);
        for x in -12..=-8 { for z in -12..=-8 { cmd(&mut s, &format!("setblock {} 63 {} minecraft:glass", x, z)); } }
        assert_eq!(s.try_spawn_mob(Kind::IronGolem, "mob_summoned", [-10, 64, -10], 10, 2, 2, Strategy::LegacyIronGolem), None);
    }

    /// RandomPos.generateRandomDirectionWithinRadians: a target due east with spread 0 gives a direction east within the radius, the
    /// draws in order (float, double, then the int only when inside).
    #[test]
    fn golem_random_direction_toward_the_target() {
        let (mut inside, mut outside) = (0, 0);
        for seed in 0..64 {
            let mut r = JRandom::new(seed);
            let mut c = JRandom::new(seed);
            let p = random_direction_within_radians(&mut r, 16, 7, 0, 10.0, 0.0, 0.0);
            let _ = c.next_float();
            let l = c.next_double().sqrt() * (2.0f32.sqrt()) as f64 * 16.0;
            let h = super::super::atan2(0.0, 10.0) - std::f32::consts::FRAC_PI_2 as f64;
            let (m, n) = (-l * h.sin(), l * h.cos());
            if m.abs() > 16.0 || n.abs() > 16.0 { assert_eq!(p, None); outside += 1; }
            else {
                let y = c.next_int_b(15) - 7;
                assert_eq!(p, Some([m.floor() as i32, y, n.floor() as i32]));
                assert!(m >= 0.0 && n.abs() < 1e-6);
                inside += 1;
            }
            assert_eq!(r.state(), c.state());
        }
        assert!(inside > 0 && outside > 0);
    }

    /// A bed with its only ticket taken: an occupied POI, so its section is a village centre.
    fn village_bed(s: &mut Server, head: P) {
        for (q, part) in [(head, "head"), ([head[0], head[1], head[2] + 1], "foot")] {
            let pr: Vec<(String, String)> = [("facing", "north"), ("part", part), ("occupied", "false")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let st = s.d.state_of("red_bed", &pr).expect("bed");
            s.s.set(q[0], q[1], q[2], st);
        }
        if !s.s.rt.poi.exists(head, &|_| true) { s.s.rt.poi.add(head, crate::poi::PoiType::Home); }
        assert_eq!(s.s.rt.poi.take(&|_| true, |_, p| p == head, head, 1), Some(head));
    }
    /// The first seed whose first draw passes `f`.
    fn seed_where(f: impl Fn(&mut JRandom) -> bool) -> i64 { (0..2_000_000).find(|&n| f(&mut JRandom::new(n))).expect("a seed") }
    /// A villager that slept just now and saw no golem: Villager.wantsToSpawnGolem.
    fn willing(s: &mut Server, id: i32) {
        use crate::serve::mob::brain::{Mem, MemVal};
        let now = s.game_time();
        s.ents.get_mut(id).and_then(|m| m.brain.as_mut()).expect("brain").put(Mem::LastSlept, MemVal::Long(now));
    }

    /// MoveBackToVillageGoal: in a village no draw; outside, nextInt(5) from the golem, then DefaultRandomPos.getPosTowards(10, 7) the
    /// bottom centre of the nearest section by sectionsToVillage within 2; with no village anywhere nothing after the draw.
    #[test]
    fn golem_moves_back_to_a_village_when_outside_it() {
        let mut s = flat(5);
        let mut m = golem(&mut s, [-23.5, 64.0, 0.5]);
        let new = || goals::G::MoveBack { speed: 0.6, want: [0.0; 3] };
        let seed = seed_where(|r| r.next_int_b(5) == 0);
        m.rng = JRandom::new(seed);
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()), "no village: no section is nearer");
        let mut r = JRandom::new(seed); r.next_int_b(5);
        assert_eq!(m.rng.state(), r.state());
        village_bed(&mut s, [8, 64, 8]);   // section (0, 4, 0); the golem's is (-2, 4, 0)
        assert_eq!(s.s.rt.poi.sections_to_village((-2, 4, 0)), 2);
        let mut found = false;
        for seed in 0..400 {
            let mut c = m.clone();
            c.rng = JRandom::new(seed);
            if c.rng.next_int_b(5) != 0 { continue; }
            let want = default_random_pos_towards(&mut s, &mut c, 10, 7, [8.5, 72.0, 8.5], std::f32::consts::FRAC_PI_2 as f64);
            let mut g = new();
            m.rng = JRandom::new(seed);
            assert_eq!(goals::goal_can_use(&mut s, &mut m, &mut g), want.is_some());
            assert_eq!(m.rng.state(), c.rng.state());
            if let (goals::G::MoveBack { want: w, .. }, Some(p)) = (&g, want) {
                assert_eq!(*w, p);
                assert!(p[1] == 64.0 && (p[0] - m.pos[0]) * 32.0 + (p[2] - m.pos[2]) * 8.0 > -40.0, "{:?} is toward the village", p);
                found = true;
                break;
            }
        }
        assert!(found);
        m.pos = [8.5, 64.0, 2.5];
        let st = m.rng.state();
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
        assert_eq!(m.rng.state(), st);
    }

    /// GolemRandomStrollInVillageGoal.getPosition: Level.random's two floats pick anywhere (second < 0.3), the willing villager first
    /// (first < 0.7: one nextInt over the willing) or the POI first (nextInt over the village sections, nextInt over its occupied POIs);
    /// each falls back to the other.
    #[test]
    fn golem_strolls_toward_a_villager_a_poi_or_anywhere() {
        let mut s = flat(5);
        let v = spawn::summon(&mut s, Kind::Villager, [12.5, 64.0, 0.5]);
        willing(&mut s, v);
        village_bed(&mut s, [-15, 70, 8]);   // within 8 of its section's centre (-8, 72, 8), as getRandomPoiWithinSection asks
        let m0 = { let mut m = golem(&mut s, [0.5, 64.0, 0.5]); m.rng = JRandom::new(4); m };
        let level = |f: fn(f32, f32) -> bool| seed_where(move |r| { let a = r.next_float(); let b = r.next_float(); f(a, b) });
        let anywhere = level(|_, b| b < 0.3);
        let villager = level(|a, b| a < 0.7 && b >= 0.3);
        let poi = level(|a, b| a >= 0.7 && b >= 0.3);
        // (level seed, the expected position from the golem's draws, the level draws after the two floats)
        let run = |s: &mut Server, seed: i64| { s.s.rt.random = JRandom::new(seed); let mut m = m0.clone(); let p = village_stroll_position(s, &mut m); (p, m.rng.state(), s.s.rt.random.state()) };
        let after = |seed: i64, ints: &[i32]| { let mut r = JRandom::new(seed); r.next_float(); r.next_float(); for &n in ints { r.next_int_b(n); } r.state() };
        let want_any = { let mut m = m0.clone(); (goals::land_random_pos(&mut s, &mut m, 10, 7), m.rng.state()) };
        let want_vil = { let mut m = m0.clone(); (land_random_pos_towards(&mut s, &mut m, 10, 7, [12.5, 64.0, 0.5]), m.rng.state()) };
        let want_poi = { let mut m = m0.clone(); (land_random_pos_towards(&mut s, &mut m, 10, 7, [-14.5, 70.0, 8.5]), m.rng.state()) };
        // each within a quarter turn of its target (flooring aside)
        let toward = |p: Option<[f64; 3]>, x: f64, z: f64| p.map_or(false, |p| (p[0] - 0.5) * x + (p[2] - 0.5) * z > -2.0 * (x * x + z * z).sqrt());
        assert!(toward(want_vil.0, 12.0, 0.0) && toward(want_poi.0, -15.0, 8.0) && want_vil.0 != want_poi.0, "{:?} {:?}", want_vil.0, want_poi.0);
        let sections = { let mut n = 0; for z in -2..=2 { for y in 2..=6 { for x in -2..=2 { if s.s.rt.poi.sections_to_village((x, y, z)) == 0 { n += 1; } } } } n };
        assert_eq!(sections, 1);
        assert_eq!(run(&mut s, anywhere), (want_any.0, want_any.1, after(anywhere, &[])));
        assert_eq!(run(&mut s, villager), (want_vil.0, want_vil.1, after(villager, &[1])));
        assert_eq!(run(&mut s, poi), (want_poi.0, want_poi.1, after(poi, &[1, 1])));
        // nobody wants a golem: the villager branch falls back to the POI
        if let Some(b) = s.ents.get_mut(v).and_then(|m| m.brain.as_mut()) { b.erase(crate::serve::mob::brain::Mem::LastSlept); }
        assert_eq!(run(&mut s, villager), (want_poi.0, want_poi.1, after(villager, &[1, 1])));
        // the POI free again (no village): the POI branch falls back to the villager, then anywhere
        s.s.rt.poi.release([-15, 70, 8]);
        willing(&mut s, v);
        assert_eq!(run(&mut s, poi), (want_vil.0, want_vil.1, after(poi, &[1])));
        if let Some(b) = s.ents.get_mut(v).and_then(|m| m.brain.as_mut()) { b.erase(crate::serve::mob::brain::Mem::LastSlept); }
        assert_eq!(run(&mut s, poi), (want_any.0, want_any.1, after(poi, &[])));
        // the goal's own gate: nextInt(reducedTickDelay(240) = 120) from the golem
        let mut m = m0.clone();
        let no = seed_where(|r| r.next_int_b(120) != 0);
        m.rng = JRandom::new(no);
        let st = s.s.rt.random.state();
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut goals::G::VillageStroll { speed: 0.6, want: [0.0; 3] }));
        assert_eq!(s.s.rt.random.state(), st);
    }

    /// OfferFlowerGoal: by day, 1 in 8000 from the golem, a villager within 6; offerFlowerTick 400 and entity event 11, 400 game ticks
    /// (adjustedTickDelay 200, ticked every other tick), then event 34; at night no draw, a villager 7 away is none.
    #[test]
    fn golem_offers_a_flower_to_a_nearby_villager() {
        let mut s = flat(3);
        let v = spawn::summon(&mut s, Kind::Villager, [3.5, 64.0, 0.5]);
        let mut m = golem(&mut s, [0.5, 64.0, 0.5]);
        let seed = seed_where(|r| r.next_int_b(8000) == 0);
        let new = || goals::G::OfferFlower { villager: None, at: [0.0; 3], tick: 0 };
        s.day = 18000;
        m.rng = JRandom::new(seed);
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
        assert_eq!(m.rng.state(), JRandom::new(seed).state());
        s.day = 6000;
        let mut g = new();
        assert!(goals::goal_can_use(&mut s, &mut m, &mut g));
        assert!(matches!(g, goals::G::OfferFlower { villager: Some(id), .. } if id == v));
        s.ents.ev.clear();
        goals::goal_start(&mut s, &mut m, &mut g);
        assert_eq!(m.own.offer_flower, 400);
        assert!(s.ents.ev.iter().any(|e| matches!(*e, Ev::Status(id, 11) if id == m.id)));
        // GoalSelector as Mob.serverAiStep drives it, the goal alone
        m.goals = goals::Sel::default();
        m.goals.add(5, new());
        m.rng = JRandom::new(seed);
        s.ents.ev.clear();
        let mut stopped = None;
        for t in 0..500 {
            if t % 2 != 0 { goals::tick_running(&mut s, &mut m, false, false); } else { goals::select(&mut s, &mut m, false); }
            if t == 0 { assert!(m.goals.list[0].running); }
            if s.ents.ev.iter().any(|e| matches!(*e, Ev::Status(_, 34))) { stopped = Some(t); break; }
        }
        assert_eq!(stopped, Some(400));
        assert_eq!(m.own.offer_flower, 0);
        if let Some(o) = s.ents.get_mut(v) { o.pos = [7.8, 64.0, 0.5]; }
        m.rng = JRandom::new(seed);
        m.seen.clear();
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
    }

    /// Event 11 reaches the clients that track the golem as entity_status (the path of event 4).
    #[test]
    fn golem_flower_event_is_sent_to_watchers() {
        let mut s = flat(3);
        let g = golem(&mut s, [2.5, 64.0, 0.5]);
        let id = s.add_mob(g);
        q(&mut s, r#"{"op":"tick"}"#);
        s.ents.ev.push(Ev::Status(id, 11));
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert!(a.get("out").arr().iter().any(|p| p.at(1).s() == "entity_status" && p.at(2).get("entityId").i() == id as i64 && p.at(2).get("entityStatus").i() == 11));
    }

    /// DefendVillageTargetGoal: a player near whom a villager holds at -99 is left alone, at -100 targeted; never by a player-made golem
    /// or a creative player; potentialTarget is kept afterwards (also past the player's death, as the dead object).
    #[test]
    fn golem_defends_the_village_against_a_hated_player_only() {
        use super::super::villager::gossip::GossipType;
        let mut s = flat(3);
        s.difficulty = 2;
        s.players[0].pos = [0.5, 64.0, 6.5];
        let pe = s.players[0].eid;
        let v = spawn::summon(&mut s, Kind::Villager, [3.5, 64.0, 0.5]);
        let u = super::super::villager::uuid_of(&s, pe);
        let gossip = |s: &mut Server, t: GossipType, n: i32| { let x = s.ents.get_mut(v).and_then(|m| m.vil.as_mut()).expect("villager"); x.gossips = Default::default(); x.gossips.add(u, t, n); };
        let mut m = golem(&mut s, [0.5, 64.0, 0.5]);
        let new = || goals::G::DefendVillage { t: goals::Tgt { must_reach: true, unseen_memory: 60, ..Default::default() }, potential: None, gone: false };
        gossip(&mut s, GossipType::MinorNegative, 99);
        assert_eq!(s.villager_reputation(v, pe), -99);
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
        gossip(&mut s, GossipType::MajorNegative, 20);
        assert_eq!(s.villager_reputation(v, pe), -100);
        s.players[0].gm = 1;
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
        s.players[0].gm = 0;
        m.own.player_created = true;
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
        m.own.player_created = false;
        s.players[0].pos = [0.5, 64.0, 11.5];   // outside the box (z < 0.5 + 0.7 + 10)
        assert!(!goals::goal_can_use(&mut s, &mut m, &mut new()));
        s.players[0].pos = [0.5, 64.0, 6.5];
        let mut g = new();
        let st = m.rng.state();
        assert!(goals::goal_can_use(&mut s, &mut m, &mut g));
        assert_eq!(m.rng.state(), st, "no draws");
        goals::goal_start(&mut s, &mut m, &mut g);
        assert_eq!(m.target, Some(pe));
        assert!(goals::goal_continue(&mut s, &mut m, &mut g));
        gossip(&mut s, GossipType::MinorNegative, 2);
        assert!(goals::goal_can_use(&mut s, &mut m, &mut g), "potentialTarget stays");
        s.players[0].dead = true;
        assert!(!goals::goal_continue(&mut s, &mut m, &mut g));
        goals::goal_stop(&mut s, &mut m, &mut g);
        assert_eq!(m.target, None);
        s.players[0].dead = false;
        assert!(goals::goal_can_use(&mut s, &mut m, &mut g));
        goals::goal_start(&mut s, &mut m, &mut g);
        assert_eq!(m.target, None, "the respawned player is not the one remembered");
    }
}
