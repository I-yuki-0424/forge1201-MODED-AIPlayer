//! Players: position and look as the client reports them and the server accepts them (moving.rs: ServerGamePacketListenerImpl.handleMovePlayer's
//! checks, with the connection's counters in `Conn`), health and food, the inventory menu's 46 slots (0 craft result, 1-4 grid, 5-8 armour head..feet, 9-35 main, 36-44 hotbar,
//! 45 offhand), the carried stack, the selected hotbar slot, the open menu with its state id and the client's copy of it (the remote slots of
//! AbstractContainerMenu), the respawn point and the game mode.
use super::containers::{Kind, Menu};
use super::items::{Item, Slot};
use crate::data::Data;

/// A menu the player has open (ServerPlayer.containerMenu when it is not the inventory menu).
pub struct Open { pub id: u8, pub kind: Kind, pub cells: Vec<[i32; 3]>, pub grid: Vec<Slot>, pub state: i32, pub remote: Vec<Slot>, pub rcarried: Slot, pub carried: Slot, pub qc: (u8, u8, Vec<usize>), pub merchant: Option<super::containers::MState> }

/// The connection's state of ServerGamePacketListenerImpl that movement validation keeps (moving.rs): its tickCount, the move packets received
/// and the count at the last tick, firstGood / lastGood (the position at the start of the tick and after the last accepted move), the teleport
/// awaited (awaitingPositionFromClient with awaitingTeleportTime), clientIsFloating with aboveGroundTickCount, and verticalCollisionBelow of the
/// last Player.move.
#[derive(Default, Clone)]
pub struct Conn {
    pub tick: i32, pub moves: i32, pub known: i32, pub first_good: [f64; 3], pub last_good: [f64; 3],
    pub awaiting: [f64; 3], pub tp_time: i32, pub floating: bool, pub air_ticks: i32, pub vcb: bool,
    /// LivingEntity.yHeadRot of the player: Player.serverAiStep copies yRot into it once per doTick (`conn_tick`), so a look packet handled
    /// later in the same tick does not move it (Direction.orderedByNearest reads it through getViewYRot; unit h-place). None: not ticked yet (the yaw).
    pub head: Option<f64>,
}

pub struct Player {
    pub name: String, pub eid: i32,
    pub pos: [f64; 3], pub yaw: f64, pub pitch: f64, pub ground: bool, pub sneak: bool,
    /// Entity.fallDistance, from the client's moves (Entity.checkFallDamage).
    pub fall: f64,
    pub hp: f64, pub food: i32, pub sat: f64, pub dead: bool, pub sent_health: (f64, i32, f64),
    /// FoodData.exhaustionLevel and tickTimer; sprinting (ServerboundPlayerCommandPacket); the item being used: slot and ticks left.
    pub exh: f64, pub food_timer: i32, pub sprint: bool, pub using: Option<(usize, i64)>,
    /// Tracking (tracking.rs): the players' entity ids this client has spawned; what was last sent of this player (position as the clients
    /// have it, yaw, pitch, head yaw as angle bytes) and its ServerEntity tick count.
    pub tracking: crate::wg::fx::FxSet<i32>, pub sent: Option<([f64; 3], f64, f64, f64)>, pub track_ticks: i64,
    pub inv: Vec<Slot>, pub carried: Slot, pub held: usize,
    /// The inventory menu's state id and the client's copy of its slots.
    pub inv_state: i32, pub inv_remote: Vec<Slot>, pub inv_rcarried: Slot, pub inv_qc: (u8, u8, Vec<usize>),
    pub open: Option<Open>, pub counter: u8,
    /// ServerPlayer.respawnPosition: cell, angle, forced (set by the spawnpoint command: no bed needed).
    pub spawn: Option<([i32; 3], f64, bool)>,
    pub gm: u8,
    /// awaitingPositionFromClient: moves are ignored until the client confirms this teleport.
    pub tp_wait: Option<i32>, pub next_tp: i32,
    /// ServerPlayerGameMode: the block being dug and the tick it started; a delayed destroy (stopped before 70 %) and its start.
    pub dig: Option<([i32; 3], i64)>, pub delayed: Option<([i32; 3], i64)>,
    /// ServerPlayerGameMode.destroyPos / destroyProgressStart: they outlive the dig (a stop after an abort still counts); BlockPos.ZERO at first.
    pub dig_last: ([i32; 3], i64),
    /// LivingEntity.invulnerableTime / lastHurt and ServerPlayer.spawnInvulnerableTime (see `take_damage`).
    pub invulnerable_time: i32, pub last_hurt: f32, pub spawn_invulnerable: i32,
    /// This tick's ServerPlayer.tick timers already counted down at the player's place in the entity list (Ent::Player, unit deaths).
    pub timers_ticked: bool,
    /// ServerGamePacketListenerImpl.dropSpamTickCount as (value, tick it was set): it falls by one every tick.
    pub drop_spam: (i32, i64),
    /// Entity.tickCount of the player (the Peaceful regeneration counts on it), and the server tick it joined or respawned on.
    pub tick_count: i64,
    /// ServerEntity (tracking.rs): teleportDelay, wasOnGround, and the entity data changed since the last sendChanges (a shift press or release).
    pub track_delay: i32, pub track_ground: bool, pub meta_dirty: bool,
    /// ServerGamePacketListenerImpl.ackBlockChangesUpTo: the highest block-change sequence handled since the last connection tick (-1: none).
    pub ack: i64,
    /// The connection (moving.rs) and the swimming pose (Entity.updateSwimming: sprinting in water).
    pub conn: Conn, pub swim: bool,
    /// Player.attackStrengthTicker (reset by an attack and a new item in the main hand).
    pub attack_ticker: i32,
    /// LivingEntity.activeEffects with the absorption amount (effect.rs), and the attributes the effects modify (Player.createAttributes).
    pub fx: super::effect::Effects, pub attrs: super::mob::attr::Attrs,
    /// PlayerEnderChestContainer's 27 slots and Player.enchantmentSeed (XpSeed), saved with the player (save_more.rs).
    pub ender: Vec<Slot>, pub xp_seed: i32,
    /// Entity.remainingFireTicks and the shared on-fire flag last set (burn.rs).
    pub fire: i32, pub fire_flag: bool,
    /// unit DT11 (pmove.rs): the server's own motion, air supply, hurt time, last horizontal collision, stuck multiplier, position at the last
    /// level tick (xOld), touching water and the eyes in water (baseTick)
    pub vel: [f64; 3], pub air: i32, pub hurt_time: i32, pub hcoll: bool, pub stuck: [f64; 3], pub old_pos: [f64; 3], pub in_water: bool, pub eye_water: bool,
    /// the air supply the client was last sent (SynchedEntityData DATA_AIR_SUPPLY_ID; unit DT13)
    pub air_sent: i32,
    /// the eye height of the pose Player.updatePlayerPose chose at the end of the last tick (pmove.rs pose_eye; only isInWall reads it)
    pub pose_eye: f64,
}

pub const EYE: f64 = 1.62; pub const EYE_SNEAK: f64 = 1.27;
/// UUIDUtil.createOfflinePlayerUUID: UUID.nameUUIDFromBytes("OfflinePlayer:" + name) (MD5, version 3, IETF variant) as a big-endian u128.
pub fn offline_uuid(name: &str) -> u128 {
    let mut h = crate::rsupport::md5(format!("OfflinePlayer:{name}").as_bytes());
    h[6] = (h[6] & 0x0f) | 0x30; h[8] = (h[8] & 0x3f) | 0x80;
    u128::from_be_bytes(h)
}

impl Player {
    pub fn new(name: &str, eid: i32) -> Player {
        Player { name: name.into(), eid, pos: [0.5, 100.0, 0.5], yaw: 0.0, pitch: 0.0, ground: false, sneak: false, fall: 0.0, hp: 20.0, food: 20, sat: 5.0, dead: false, sent_health: (-1.0, -1, -1.0), exh: 0.0, food_timer: 0, sprint: false, using: None, tracking: Default::default(), sent: None, track_ticks: 0,
            inv: vec![None; 46], carried: None, held: 0, inv_state: 0, inv_remote: vec![None; 46], inv_rcarried: None, inv_qc: (0, 0, vec![]), open: None, counter: 0, spawn: None, gm: 0,
            tp_wait: None, next_tp: 1, dig: None, delayed: None, dig_last: ([0; 3], 0), invulnerable_time: 0, last_hurt: 0.0, spawn_invulnerable: 60, timers_ticked: false, drop_spam: (0, 0), tick_count: 0,
            track_delay: 0, track_ground: false, meta_dirty: false, ack: -1, conn: Conn::default(), swim: false, attack_ticker: 0,
            fx: Default::default(), attrs: super::mob::attr::Attrs::player(), fire: -super::burn::FIRE_IMMUNE, fire_flag: false, ender: vec![None; 27], xp_seed: 0,
            vel: [0.0; 3], air: 300, hurt_time: 0, hcoll: false, stuck: [0.0; 3], old_pos: [0.5, 100.0, 0.5], in_water: false, eye_water: false, pose_eye: 1.62, air_sent: 300 }
    }
    /// LivingEntity.getMaxHealth (20 and health boost).
    pub fn max_hp(&self) -> f64 { self.attrs.max_health.value() as f32 as f64 }
    /// LivingEntity.heal: setHealth(health + f) clamped to the max, only while alive.
    pub fn heal(&mut self, f: f32) { if self.hp > 0.0 { self.hp = ((self.hp as f32 + f) as f64).clamp(0.0, self.max_hp()); } }
    /// refreshDirtyAttributes -> onAttributeUpdated: the health and the absorption down to their new maxima.
    pub fn refresh_attrs(&mut self) {
        let m = self.max_hp(); if self.hp > m { self.hp = m; }
        let ma = self.attrs.max_absorption.value() as f32; if self.fx.absorption > ma { self.fx.absorption = ma.max(0.0); }
    }
    /// Player.getDimensions by pose: standing 1.8, crouching 1.5, swimming 0.6 (the width is 0.6).
    pub fn height(&self) -> f64 { if self.swim { 0.6 } else if self.sneak { 1.5 } else { 1.8 } }
    pub fn eye(&self) -> [f64; 3] { [self.pos[0], self.pos[1] + if self.sneak { EYE_SNEAK } else { EYE }, self.pos[2]] }
    pub fn held_item(&self) -> &Slot { &self.inv[36 + self.held.min(8)] }
    pub fn creative(&self) -> bool { self.gm == 1 }
    /// Player.blockInteractionRange: the attribute's 4.5, plus the "creative_mode_block_range" modifier (+0.5) in creative
    /// (ServerPlayer.updatePlayerAttributes; spectators keep the base).
    pub fn block_range(&self) -> f64 { if self.creative() { 5.0 } else { 4.5 } }
    /// Player.canInteractWithBlock(pos, extra): the eye within the interaction range + extra of the block's box.
    pub fn can_reach(&self, c: [i32; 3], extra: f64) -> bool {
        let e = self.eye();
        let range = self.block_range();
        let d: f64 = (0..3).map(|k| { let lo = c[k] as f64; let v = if e[k] < lo { lo - e[k] } else if e[k] > lo + 1.0 { e[k] - lo - 1.0 } else { 0.0 }; v * v }).sum();
        d < (range + extra) * (range + extra)
    }
    /// ServerPlayer.hurt -> Player.hurt -> LivingEntity.hurt up to `actuallyHurt`: what is left of `amount` to subtract, or None when the hit is
    /// refused. `cause` is the damage type's name. Creative and spectator players (Abilities.invulnerable) take only what bypasses_invulnerability
    /// (out_of_world, generic_kill); the 60 ticks after joining (spawnInvulnerableTime) refuse everything but that, except falls on a dedicated
    /// server with PvP (the `IS_FALL` clause); inside the 10 ticks of the last hit (invulnerableTime > 10) only the excess over `last_hurt` counts,
    /// unless the type bypasses the cooldown (mace_smash).
    pub fn take_damage(&mut self, amount: f32, cause: &str) -> Option<f32> {
        let bypass_invulnerability = matches!(cause, "out_of_world" | "outOfWorld" | "generic_kill");
        let bypass_cooldown = cause == "mace_smash";
        if self.dead { return None; }
        if (self.gm == 1 || self.gm == 3) && !bypass_invulnerability { return None; }
        let is_fall = matches!(cause, "fall" | "stalagmite");
        if !is_fall && self.spawn_invulnerable > 0 && !bypass_invulnerability { return None; }
        if amount <= 0.0 { return None; }
        if self.invulnerable_time as f32 > 10.0 && !bypass_cooldown {
            if amount <= self.last_hurt { return None; }
            let rest = amount - self.last_hurt;
            self.last_hurt = amount;
            Some(rest)
        } else {
            self.last_hurt = amount;
            self.invulnerable_time = 20;
            self.hurt_time = 10;                                                // hurtDuration (unit DT11)
            Some(amount)
        }
    }
    /// ServerPlayer.tick: invulnerableTime and spawnInvulnerableTime count down.
    pub fn tick_damage_timers(&mut self) {
        if self.invulnerable_time > 0 { self.invulnerable_time -= 1; }
        if self.spawn_invulnerable > 0 { self.spawn_invulnerable -= 1; }
    }
    /// DamageType.exhaustion of the types the server deals itself (Player.actuallyHurt -> causeFoodExhaustion): 0 for falls, starvation and the void.
    pub fn damage_exhaustion(cause: &str) -> f64 { super::mob::deaths::exhaustion(cause) }   // DamageType.exhaustion (mob/deaths.rs, unit deaths)
    /// The player's box (0.6 x 1.8, 1.5 when sneaking) overlaps the box `b` of cell `c` (AABB.intersects: strict).
    pub fn overlaps(&self, c: [i32; 3], b: &[f64; 6]) -> bool {
        let h = if self.sneak { 1.5 } else { 1.8 };
        let me = [self.pos[0] - 0.3, self.pos[1], self.pos[2] - 0.3, self.pos[0] + 0.3, self.pos[1] + h, self.pos[2] + 0.3];
        let o = [c[0] as f64 + b[0], c[1] as f64 + b[1], c[2] as f64 + b[2], c[0] as f64 + b[3], c[1] as f64 + b[4], c[2] as f64 + b[5]];
        (0..3).all(|k| me[k] < o[k + 3] && me[k + 3] > o[k])
    }
    /// The inventory menu as a click sees it.
    pub fn inv_menu<'a>(&mut self, d: &'a Data) -> Menu<'a> {
        Menu { kind: Kind::Inventory, items: std::mem::take(&mut self.inv), carried: self.carried.take(), offhand: None, selected: self.held, creative: self.creative(), drops: vec![], qc: std::mem::take(&mut self.inv_qc), d, trade: None }
    }
    pub fn put_inv_menu(&mut self, m: Menu) -> Vec<Item> { self.inv = m.items; self.carried = m.carried; self.inv_qc = m.qc; m.drops }
    /// Inventory.add (give, pickups): returns what did not fit.
    pub fn add(&mut self, it: Item, d: &Data) -> Slot {
        let mut m = self.inv_menu(d);
        let left = m.inv_add(it);
        self.put_inv_menu(m);
        left
    }
    /// Inventory.clearOrCountMatchingItems over the 46 slots and the carried stacks: count (max 0) or remove up to `max` (-1: all).
    pub fn clear(&mut self, pred: &dyn Fn(&Item) -> bool, max: i64) -> u32 {
        let mut n = 0u32;
        let mut take = |s: &mut Slot| {
            if let Some(it) = s { if pred(it) {
                let k = if max < 0 { it.n } else if max == 0 { n += it.n; return } else { (it.n as i64).min(max - n as i64).max(0) as u32 };
                it.n -= k; n += k; if it.n == 0 { *s = None; }
            } }
        };
        for s in self.inv.iter_mut().skip(1) { take(s); }                       // slot 0: the 2x2 grid's result, no item
        take(&mut self.carried);
        if let Some(o) = self.open.as_mut() { take(&mut o.carried); }
        n
    }
    /// The player's slot of a command's slot name (SlotArgument): container.N (Inventory index), hotbar.N, inventory.N, armor.*, weapon.*.
    pub fn slot_of(&self, name: &str) -> Option<usize> {
        let (k, i) = name.split_once('.').unwrap_or((name, ""));
        let n: Option<usize> = i.parse().ok();
        match k {
            "container" => n.and_then(|n| if n < 9 { Some(36 + n) } else if n < 36 { Some(n) } else { None }),
            "hotbar" => n.filter(|&n| n < 9).map(|n| 36 + n),
            "inventory" => n.filter(|&n| n < 27).map(|n| 9 + n),
            "armor" => match i { "head" => Some(5), "chest" => Some(6), "legs" => Some(7), "feet" => Some(8), _ => None },
            "weapon" => match i { "" | "mainhand" => Some(36 + self.held), "offhand" => Some(45), _ => None },
            _ => None,
        }
    }
    /// The Inventory index of a slot of the 46 (the `Slot` of `data get entity ... Inventory`: 100-103 armour feet..head, -106 offhand).
    pub fn nbt_slot(i: usize) -> i32 { match i { 36..=44 => i as i32 - 36, 9..=35 => i as i32, 5..=8 => 108 - i as i32, 45 => -106, _ => -1 } }
}

// ---- falls and respawns (the server's side of the player: Entity.checkFallDamage, Block.fallOn, BedBlock.findStandUpPosition, PlayerList.respawn) ----
use super::place::{cw, DIRS};
use super::Server;
use crate::json::J;

/// Strict box overlap (AABB.intersects): `a` and `b` as [minx, miny, minz, maxx, maxy, maxz].
fn overlap(a: &[f64; 6], b: &[f64; 6]) -> bool { (0..3).all(|k| a[k] < b[k + 3] && a[k + 3] > b[k]) }
fn step_of(d: &str) -> [i32; 3] { DIRS.iter().find(|x| x.0 == d).map(|x| x.1).unwrap_or([0; 3]) }

impl Server {
    /// Entity.mainSupportingBlockPos (Level.findSupportingBlock over the thin box just under the feet, set by checkSupportingBlock when the client
    /// is on the ground): of the blocks whose collision shapes (for the player's collision context) touch that box, the one whose centre is nearest the player's position, a tie going to
    /// the larger position (y, then z, then x).
    pub fn supporting_block(&self, pi: usize) -> Option<[i32; 3]> {
        let p = &self.players[pi];
        let (x, y, z) = (p.pos[0], p.pos[1], p.pos[2]);
        let bx = [x - 0.3, y - 1.0e-6, z - 0.3, x + 0.3, y, z + 0.3];
        let ctx = self.player_ctx(pi);
        let mut best: Option<([i32; 3], f64)> = None;
        for cy in (bx[1] - 1e-7).floor() as i32..=(bx[4] + 1e-7).floor() as i32 {
            for cz in (bx[2] - 1e-7).floor() as i32..=(bx[5] + 1e-7).floor() as i32 {
                for cx in (bx[0] - 1e-7).floor() as i32..=(bx[3] + 1e-7).floor() as i32 {
                    let c = [cx, cy, cz];
                    let hit = self.boxes_for(c, &ctx).iter().any(|b| overlap(&[cx as f64 + b[0], cy as f64 + b[1], cz as f64 + b[2], cx as f64 + b[3], cy as f64 + b[4], cz as f64 + b[5]], &bx));
                    if !hit { continue; }
                    let d = (cx as f64 + 0.5 - x).powi(2) + (cy as f64 + 0.5 - y).powi(2) + (cz as f64 + 0.5 - z).powi(2);
                    let take = match &best { None => true, Some((o, od)) => d < *od || (d == *od && (o[1], o[2], o[0]) < (cy, cz, cx)) };
                    if take { best = Some((c, d)); }
                }
            }
        }
        best.map(|b| b.0)
    }
    /// Entity.getOnPosLegacy (getOnPos(0.2)): the supporting block's column at the cell of feet - 0.2 (a fence, wall or fence gate itself), else
    /// the cell 0.2 below the feet.
    pub fn on_pos_legacy(&self, pi: usize) -> [i32; 3] {
        let p = &self.players[pi];
        let y = (p.pos[1] - 0.2f32 as f64).floor() as i32;
        match self.supporting_block(pi) {
            Some(c) => { let n = self.name_at(c); if n.ends_with("_fence") || n.ends_with("_wall") || n.ends_with("_fence_gate") { c } else { [c[0], y, c[2]] } }
            None => [p.pos[0].floor() as i32, y, p.pos[2].floor() as i32],
        }
    }
    /// Entity.checkFallDamage on landing after `fall` blocks: Block.fallOn of the block under the feet (getOnPosLegacy) gives the damage through
    /// LivingEntity.causeFallDamage(f, multiplier): ceil((f - 3) * multiplier) in f32. Hay and honey 0.2, a slime block 0 unless sneaking
    /// (isSuppressingBounce), a bed f * 0.5, powder snow none (PowderSnowBlock.fallOn only plays a sound), a pointed dripstone tip pointing up
    /// (f + 2) * 2 as "stalagmite"; farmland turns to dirt with chance f - 0.5 (FarmBlock.fallOn), a turtle egg loses one egg with chance 1/3
    /// (TurtleEggBlock.fallOn). Returns (damage, damage type); 0 when there is none.
    pub fn land(&mut self, pi: usize, fall: f64) -> (f64, &'static str) {
        let cell = self.on_pos_legacy(pi);
        let name = self.name_at(cell);
        let sneak = self.players[pi].sneak;
        let f = fall as f32;
        let (f, mult, cause): (f32, f32, &'static str) = match name.as_str() {
            "hay_block" | "honey_block" => (f, 0.2, "fall"),
            "slime_block" if !sneak => (f, 0.0, "fall"),
            n if n.ends_with("_bed") => (f * 0.5, 1.0, "fall"),
            "powder_snow" => (f, 0.0, "fall"),
            "pointed_dripstone" if self.prop(cell, "vertical_direction") == "up" && self.prop(cell, "thickness") == "tip" => (f + 2.0, 2.0, "stalagmite"),
            "farmland" => {
                if ((self.rand() >> 40) as f32 / 16777216.0) < f - 0.5 { let dirt = self.d.bid("dirt"); self.s.set(cell[0], cell[1], cell[2], dirt); }
                (f, 1.0, "fall")
            }
            // TurtleEggBlock.fallOn: destroyEgg 1 in 3 on the level's random (mob/u15.rs)
            "turtle_egg" => { self.turtle_egg_fall_on(super::mob::u15::Who::Player { sneak }, cell); (f, 1.0, "fall") }
            _ => (f, 1.0, "fall"),
        };
        ((((f - 3.0) * mult) as f64).ceil().max(0.0), cause)
    }

    /// EntityType.isBlockDangerous for a player: burning blocks (fire, lava, magma, a lit campfire, a lava cauldron), wither rose, sweet berry bush,
    /// cactus, powder snow.
    fn dangerous(&self, c: [i32; 3]) -> bool {
        let n = self.name_at(c);
        matches!(n.as_str(), "fire" | "soul_fire" | "lava" | "magma_block" | "lava_cauldron" | "wither_rose" | "sweet_berry_bush" | "cactus" | "powder_snow")
            || (matches!(n.as_str(), "campfire" | "soul_campfire") && self.prop(c, "lit") == "true")
    }
    /// DismountHelper.nonClimbableShape: the collision boxes, none for a climbable block or an open trapdoor.
    fn non_climbable(&self, c: [i32; 3]) -> Vec<[f64; 6]> {
        let n = self.name_at(c);
        let climb = matches!(n.as_str(), "ladder" | "scaffolding" | "vine" | "weeping_vines" | "weeping_vines_plant" | "twisting_vines" | "twisting_vines_plant" | "cave_vines" | "cave_vines_plant")
            || (n.ends_with("_trapdoor") && self.prop(c, "open") == "true");
        if climb { vec![] } else { self.boxes_at(c) }
    }
    /// DismountHelper.findSafeDismountLocation for a player: the floor height of the cell (the top of its collision shape, or the cell below's
    /// minus one), no dangerous block on the first pass, the standing box free of collisions.
    pub fn safe_dismount(&self, c: [i32; 3], careful: bool) -> Option<[f64; 3]> {
        if careful && self.dangerous(c) { return None; }
        let top = |b: &[[f64; 6]]| b.iter().map(|x| x[4]).fold(f64::NEG_INFINITY, f64::max);
        let here = self.non_climbable(c);
        let d = if !here.is_empty() { top(&here) } else { let t = top(&self.non_climbable([c[0], c[1] - 1, c[2]])); if t >= 1.0 { t - 1.0 } else { f64::NEG_INFINITY } };
        if d.is_infinite() || d >= 1.0 { return None; }
        if careful && d <= 0.0 && self.dangerous([c[0], c[1] - 1, c[2]]) { return None; }
        let v = [c[0] as f64 + 0.5, c[1] as f64 + d, c[2] as f64 + 0.5];
        let bx = [v[0] - 0.3, v[1], v[2] - 0.3, v[0] + 0.3, v[1] + 1.8, v[2] + 0.3];
        for cy in (bx[1]).floor() as i32..=(bx[4]).floor() as i32 {
            for cz in (bx[2]).floor() as i32..=(bx[5]).floor() as i32 {
                for cx in (bx[0]).floor() as i32..=(bx[3]).floor() as i32 {
                    if self.boxes_at([cx, cy, cz]).iter().any(|b| overlap(&[cx as f64 + b[0], cy as f64 + b[1], cz as f64 + b[2], cx as f64 + b[3], cy as f64 + b[4], cz as f64 + b[5]], &bx)) { return None; }
                }
            }
        }
        if matches!(self.name_at(c).as_str(), "end_portal" | "end_gateway") || matches!(self.name_at([c[0], c[1] + 1, c[2]]).as_str(), "end_portal" | "end_gateway") { return None; }
        Some(v)
    }
    /// BedBlock.findStandUpPosition: the head cell `c` of a bed facing `facing`, the respawn angle `angle`: the ten cells around the bed starting beside
    /// it on the clockwise side (the other side when the angle faces that way), then the bed's own cell and the one behind it; all of them
    /// carefully first, then without the danger test. A bunk bed (a bed below) also looks around and above the lower bed.
    pub fn bed_stand_up(&self, c: [i32; 3], facing: &str, angle: f64) -> Option<[f64; 3]> {
        let d = step_of(facing);
        let d2n = cw(facing);
        let d2 = step_of(d2n);
        // Direction.isFacingAngle: stepX * -sin(angle) + stepZ * cos(angle) > 0
        let a = angle as f32 * 0.017453292f32;
        let facing_angle = d2[0] as f32 * -super::place::mth_sin(a) + d2[2] as f32 * super::place::mth_cos(a) > 0.0;
        let d3 = if facing_angle { [-d2[0], -d2[2]] } else { [d2[0], d2[2]] };
        let sur: [[i32; 2]; 10] = [
            [d3[0], d3[1]], [d3[0] - d[0], d3[1] - d[2]], [d3[0] - d[0] * 2, d3[1] - d[2] * 2], [-d[0] * 2, -d[2] * 2], [-d3[0] - d[0] * 2, -d3[1] - d[2] * 2],
            [-d3[0] - d[0], -d3[1] - d[2]], [-d3[0], -d3[1]], [-d3[0] + d[0], -d3[1] + d[2]], [d[0], d[2]], [d3[0] + d[0], d3[1] + d[2]],
        ];
        let above: [[i32; 2]; 2] = [[0, 0], [-d[0], -d[2]]];
        let at = |base: [i32; 3], offs: &[[i32; 2]], careful: bool| offs.iter().find_map(|o| self.safe_dismount([base[0] + o[0], base[1], base[2] + o[1]], careful));
        let below = [c[0], c[1] - 1, c[2]];
        if self.name_at(below).ends_with("_bed") {
            return at(c, &sur, true).or_else(|| at(below, &sur, true)).or_else(|| at(c, &above, true)).or_else(|| at(c, &sur, false)).or_else(|| at(below, &sur, false)).or_else(|| at(c, &above, false));
        }
        let all: Vec<[i32; 2]> = sur.iter().chain(above.iter()).copied().collect();
        at(c, &all, true).or_else(|| at(c, &all, false))
    }
    /// ServerPlayer.findRespawnPositionAndUseSpawnBlock for the overworld (respawn anchors only work in the Nether): a bed at the respawn point
    /// gives its stand-up cell, a forced point (the spawnpoint command) its cell + 0.1 when the cell and the one above can be respawned in (not
    /// solid, not liquid); the yaw turns toward the bed (RespawnPosAngle.of). None when the block is gone or blocked.
    pub fn respawn_point(&self, pi: usize) -> Option<([f64; 3], f64)> {
        let (c, angle, forced) = self.players[pi].spawn?;
        let n = self.name_at(c);
        if n.ends_with("_bed") {
            let b = self.s.blk(c[0], c[1], c[2])?;
            let facing = self.d.prop_any(b, "facing").unwrap_or_else(|| "north".to_string());
            let v = self.bed_stand_up(c, &facing, angle)?;
            // ServerPlayer.RespawnPosAngle.calculateLookAtYaw: toward the bed's bottom centre (normalised), Mth.atan2, wrapped, a float
            let d = [c[0] as f64 + 0.5 - v[0], c[1] as f64 - v[1], c[2] as f64 + 0.5 - v[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let (dx, dz) = if l < 1.0E-4 { (0.0, 0.0) } else { (d[0] / l, d[2] / l) };
            let yaw = crate::deg::wrap_degrees(crate::deg::to_deg_d(super::mob::atan2(dz, dx)) - 90.0) as f32 as f64;
            return Some((v, yaw));
        }
        if !forced { return None; }
        let free = |c: [i32; 3]| { let n = self.name_at(c); let solid = self.s.blk(c[0], c[1], c[2]).map_or(true, |b| self.d.block(b).kind == crate::data::Kind::Solid); !solid && n != "water" && n != "lava" };
        if free(c) && free([c[0], c[1] + 1, c[2]]) { Some(([c[0] as f64 + 0.5, c[1] as f64 + 0.1, c[2] as f64 + 0.5], angle)) } else { None }
    }
    /// handleClientCommand(PERFORM_RESPAWN) -> PlayerList.respawn: the respawn point as above (a missing bed clears the point and sends game event 0
    /// NO_RESPAWN_BLOCK_AVAILABLE), then in the game's order: respawn, the teleport, the default spawn, difficulty, experience, the active effects (none:
    /// a respawn keeps none), PlayerList.sendLevelInfo (time, default spawn, weather, LEVEL_CHUNKS_LOAD_START: the vanilla client's terrain screen waits
    /// for it, else 30 s; unit h-respawn), and the new inventory menu (health follows on the connection's tick). The new player has 60 ticks of spawn
    /// protection and no hurt cooldown.
    pub fn respawn_player(&mut self, pi: usize) {
        if !self.players[pi].dead { return; }
        self.mobs_forget_respawned(pi);                                       // the old ServerPlayer is gone (mob/deaths.rs)
        self.player_to_entity_list(pi);                                       // the new one goes to the end of the entity list (mob/deaths.rs)
        { let p = &mut self.players[pi];
        // the new ServerPlayer's Entity fields (unit DT13): the air supply full (its entity data's default, also what the new client entity holds), no motion,
        // no hurt time, out of the water, standing
        p.air = 300; p.air_sent = 300; p.vel = [0.0; 3]; p.hurt_time = 0; p.in_water = false; p.eye_water = false; p.swim = false; p.pose_eye = 1.62;
        }
        // the respawn dimension and the End's credits (dims.rs)
        if !self.dims.parked.is_empty() || !self.dims.won.is_empty() { if self.dims_respawn(pi) { return; } }
        // the new ServerPlayer's remainingFireTicks (burn.rs)
        self.players[pi].fire = -super::burn::FIRE_IMMUNE; self.players[pi].fire_flag = false;
        let had = self.players[pi].spawn.is_some();
        let plan = self.respawn_point(pi);
        let missing = had && plan.is_none();
        if missing { self.players[pi].spawn = None; }
        let ([x, y, z], yaw) = match plan { Some((v, yaw)) => (v, Some(yaw)), None => (self.adjusted_spawn(pi), None) };
        let p = &mut self.players[pi];
        p.dead = false; p.hp = 20.0; p.food = 20; p.sat = 5.0; p.exh = 0.0; p.food_timer = 0; p.sprint = false; p.fall = 0.0; p.sneak = false; p.sent_health = (-1.0, -1, -1.0);
        p.inv_state = 0; p.inv_remote = vec![None; 46]; p.inv_rcarried = None; p.counter = 0;
        p.invulnerable_time = 0; p.last_hurt = 0.0; p.spawn_invulnerable = 60; p.sent = None; p.meta_dirty = false; p.tick_count = 0;
        p.fx = Default::default(); p.attrs = super::mob::attr::Attrs::player();
        let gm = p.gm;
        if missing { self.send(pi, "game_state_change", J::o(vec![("reason", J::st("no_respawn_block_available")), ("gameMode", J::n(0))])); }
        let r = self.respawn_packet(pi, gm, self.dims.dim, 0);
        self.send(pi, "respawn", r);
        self.teleport(pi, x, y, z, yaw, if yaw.is_some() { Some(0.0) } else { None });
        let sp = self.world_spawn();
        self.send(pi, "spawn_position", J::o(vec![("location", J::o(vec![("x", J::n(sp[0].floor())), ("y", J::n(sp[1].floor())), ("z", J::n(sp[2].floor()))])), ("angle", J::n(0))]));
        let diff = self.difficulty as f64;
        self.send(pi, "difficulty", J::o(vec![("difficulty", J::n(diff)), ("difficultyLocked", J::Bool(false))]));
        self.send(pi, "experience", J::o(vec![("experienceBar", J::n(0)), ("level", J::n(0)), ("totalExperience", J::n(0))]));
        // PlayerList.respawn: sendActivePlayerEffects, sendLevelInfo (dims.rs; sendPlayerPermissionLevel is not modelled)
        self.send_effects(pi);
        self.level_info(pi);
        self.health(pi);
        self.full_state(pi);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use super::*;
    /// LivingEntity.hurt: the first hit sets the 20-tick cooldown, inside its first 10 ticks only the excess over the last hit counts, after that a
    /// full hit again; creative and spectator players take only the void; the 60 spawn ticks refuse everything but falls and the void.
    #[test]
    fn hurt_cooldown_and_spawn_protection() {
        let mut p = Player::new("x", 1);
        p.spawn_invulnerable = 0;
        assert_eq!(p.take_damage(6.0, "cactus"), Some(6.0));
        assert_eq!(p.take_damage(5.0, "cactus"), None);
        assert_eq!(p.take_damage(8.0, "cactus"), Some(2.0));
        assert_eq!(p.last_hurt, 8.0);
        for _ in 0..10 { p.tick_damage_timers(); }
        assert_eq!(p.invulnerable_time, 10);
        assert_eq!(p.take_damage(1.0, "cactus"), Some(1.0), "no longer above 10: a full hit");
        let mut p = Player::new("y", 2);
        assert_eq!(p.take_damage(3.0, "starve"), None);
        assert_eq!(p.take_damage(3.0, "fall"), Some(3.0));
        p.invulnerable_time = 0;
        assert_eq!(p.take_damage(4.0, "out_of_world"), Some(4.0));
        p.gm = 1; p.invulnerable_time = 0;
        assert_eq!(p.take_damage(4.0, "fall"), None);
        assert_eq!(p.take_damage(4.0, "out_of_world"), Some(4.0));
        assert_eq!((Player::damage_exhaustion("fall"), Player::damage_exhaustion("cactus")), (0.0, 0.1));
        for _ in 0..60 { p.tick_damage_timers(); }
        assert_eq!(p.spawn_invulnerable, 0);
    }
    fn land_at(s: &mut Server, x: f64, below: &str, fall: f64) -> (f64, &'static str) {
        cmd(s, &format!("setblock {} 63 0 minecraft:{}", x.floor() as i32, below));
        s.players[0].pos = [x, 64.0, 0.5];
        s.land(0, fall)
    }
    /// Block.fallOn per block: the landing damage for a 10-block fall (ceil((10 - 3) * m)): stone 7, hay 2, slime 0 (sneaking: 7), a bed ceil(10 * 0.5 - 3)
    /// = 2 (not the 4 of (10 - 3) * 0.5), powder snow 0, a pointed dripstone tip pointing up ceil((12 - 3) * 2) = 18 as "stalagmite" but a stalactite
    /// (pointing down) takes the plain 7.
    #[test]
    fn landing_damage_per_block() {
        let mut s = world();
        assert_eq!(land_at(&mut s, 3.5, "stone", 10.0), (7.0, "fall"));
        assert_eq!(land_at(&mut s, 3.5, "hay_block", 10.0), (2.0, "fall"));
        assert_eq!(land_at(&mut s, 3.5, "slime_block", 10.0), (0.0, "fall"));
        s.players[0].sneak = true;
        assert_eq!(land_at(&mut s, 3.5, "slime_block", 10.0), (7.0, "fall"));
        s.players[0].sneak = false;
        assert_eq!(land_at(&mut s, 3.5, "red_bed[facing=south,part=foot]", 10.0), (2.0, "fall"));
        assert_eq!(land_at(&mut s, 3.5, "powder_snow", 10.0), (0.0, "fall"));
        assert_eq!(land_at(&mut s, 3.5, "pointed_dripstone[vertical_direction=up,thickness=tip]", 10.0), (18.0, "stalagmite"));
        assert_eq!(land_at(&mut s, 3.5, "pointed_dripstone[vertical_direction=down,thickness=tip]", 10.0), (7.0, "fall"));
        // a frustum needs a dripstone on its tip side (BlockInput.place runs updateFromNeighbourShapes: alone it would be a tip again)
        cmd(&mut s, "setblock 3 64 0 minecraft:pointed_dripstone[vertical_direction=up,thickness=tip]");
        assert_eq!(land_at(&mut s, 3.5, "pointed_dripstone[vertical_direction=up,thickness=frustum]", 10.0), (7.0, "fall"));
        assert_eq!(s.prop([3, 63, 0], "thickness"), "frustum");
        cmd(&mut s, "setblock 3 64 0 minecraft:air");
        assert_eq!(land_at(&mut s, 3.5, "stone", 3.0), (0.0, "fall"));
    }
    /// Entity.mainSupportingBlockPos: standing half over a ledge, the block the player stands on is the one whose centre is nearest, not the cell
    /// under the player's x: here the hay block, though the cell at floor(x) is air.
    #[test]
    fn the_supporting_block_is_not_the_column_under_the_centre() {
        let mut s = world();
        cmd(&mut s, "setblock 0 63 0 minecraft:air");
        cmd(&mut s, "setblock 1 63 0 minecraft:hay_block");
        s.players[0].pos = [0.8, 64.0, 0.5];
        assert_eq!(s.supporting_block(0), Some([1, 63, 0]));
        assert_eq!(s.on_pos_legacy(0), [1, 63, 0]);
        assert_eq!(s.land(0, 10.0), (2.0, "fall"));
        // over air with nothing under the box: the cell 0.2 below the feet
        s.players[0].pos = [30.5, 90.0, 0.5];
        assert_eq!(s.supporting_block(0), None);
        assert_eq!(s.on_pos_legacy(0), [30, 89, 0]);
    }
    /// FarmBlock.fallOn: farmland turns to dirt with chance (fall - 0.5), always from 1.5 blocks; a short fall may leave it.
    #[test]
    fn farmland_is_trampled() {
        let mut s = world();
        assert_eq!(land_at(&mut s, 3.5, "farmland", 10.0), (7.0, "fall"));
        assert_eq!(s.name_at([3, 63, 0]), "dirt");
        let mut kept = 0;
        for _ in 0..40 { cmd(&mut s, "setblock 3 63 0 minecraft:farmland"); s.land(0, 0.2); if s.name_at([3, 63, 0]) == "farmland" { kept += 1; } }
        assert_eq!(kept, 40, "0.2 - 0.5 < 0: never");
    }
    /// BedBlock.findStandUpPosition: the head cell, facing south, angle 0: the first cell is the one beside the head on the clockwise side's
    /// opposite (west), its floor 0 below; a blocked first cell moves on to the next offset (beside the foot); the yaw turns toward the bed.
    #[test]
    fn bed_respawn_cells_follow_the_offset_list() {
        let mut s = world();
        cmd(&mut s, "setblock 0 64 2 minecraft:red_bed[facing=south,part=foot]");
        cmd(&mut s, "setblock 0 64 3 minecraft:red_bed[facing=south,part=head]");
        s.players[0].spawn = Some(([0, 64, 3], 0.0, false));
        let (v, yaw) = s.respawn_point(0).unwrap();
        assert_eq!(v, [-0.5, 64.0, 3.5]);
        assert!((yaw + 90.0).abs() < 1e-9, "{}", yaw);
        cmd(&mut s, "setblock -1 64 3 minecraft:stone");
        let (v, _) = s.respawn_point(0).unwrap();
        assert_eq!(v, [-0.5, 64.0, 2.5], "beside the foot");
        // lava under the first free cell is skipped in the careful pass
        cmd(&mut s, "setblock -1 64 3 minecraft:air");
        cmd(&mut s, "setblock -1 63 3 minecraft:lava");
        let (v, _) = s.respawn_point(0).unwrap();
        assert_eq!(v, [-0.5, 64.0, 2.5]);
        // angle 180 faces the other way: the other side's cell first
        s.players[0].spawn = Some(([0, 64, 3], 180.0, false));
        cmd(&mut s, "setblock -1 63 3 minecraft:stone");
        let (v, _) = s.respawn_point(0).unwrap();
        assert_eq!(v, [1.5, 64.0, 3.5]);
        // a forced point is its cell + 0.1
        s.players[0].spawn = Some(([5, 64, 5], 45.0, true));
        let (v, yaw) = s.respawn_point(0).unwrap();
        assert_eq!((v, yaw), ([5.5, 64.1, 5.5], 45.0));
        // a point without its bed: none
        s.players[0].spawn = Some(([7, 64, 7], 0.0, false));
        assert!(s.respawn_point(0).is_none());
    }
    /// PlayerList.respawn with a missing bed: game event 0 (NO_RESPAWN_BLOCK_AVAILABLE, not a chat line) first, then respawn, the teleport, the
    /// default spawn, difficulty and experience; the point is cleared; the new player has 60 ticks of spawn protection.
    #[test]
    fn respawn_without_a_bed_sends_game_event_zero() {
        let mut s = world();
        s.players[0].spawn = Some(([7, 64, 7], 0.0, false));
        s.die(0);
        s.players[0].spawn_invulnerable = 0;
        s.out.clear();
        s.respawn_player(0);
        let names: Vec<String> = s.out.iter().map(|p| p.at(1).s().to_string()).collect();
        assert_eq!(&names[..6], ["game_state_change", "respawn", "position", "spawn_position", "difficulty", "experience"], "{:?}", names);
        assert_eq!(s.out[0].at(2).get("reason").s(), "no_respawn_block_available");
        assert!(s.players[0].spawn.is_none() && !s.players[0].dead && s.players[0].spawn_invulnerable == 60);
        assert!(!names.contains(&"system_chat".to_string()));
        let _ = q(&mut s, r#"{"op":"tick"}"#);
    }
    /// Unit h-respawn: PlayerList.respawn in the game's order through sendLevelInfo: respawn, the teleport, the default spawn, difficulty,
    /// experience, (no effects), then update_time, the default spawn again and LEVEL_CHUNKS_LOAD_START (game event 13), which the vanilla
    /// client's ReceivingLevelScreen waits for (else it closes only after 30 s); the weather in between while it rains.
    #[test]
    fn respawnh_respawn_sends_level_info_with_event_13() {
        for rain in [false, true] {
            let mut s = world();
            // the rain level climbs 0.01 a tick: raining (above 0.2) after 21 ticks
            if rain { cmd(&mut s, "weather rain 100000"); for _ in 0..25 { let _ = q(&mut s, r#"{"op":"tick"}"#); } assert!(s.s.rt.wx.is_raining()); }
            s.die(0);
            s.out.clear();
            s.respawn_player(0);
            let names: Vec<String> = s.out.iter().map(|p| p.at(1).s().to_string()).collect();
            let mut want = vec!["respawn", "position", "spawn_position", "difficulty", "experience", "update_time", "spawn_position"];
            if rain { want.extend(["game_state_change"; 3]); }
            want.push("game_state_change");
            assert_eq!(&names[..want.len()], &want[..], "{:?}", names);
            let g = &s.out[want.len() - 1];
            assert_eq!((g.at(2).get("reason").s(), g.at(2).get("gameMode").f()), ("level_chunks_load_start", 0.0));
            if rain { assert_eq!(s.out[7].at(2).get("reason").s(), "start_raining"); }
            assert_eq!(names.iter().filter(|n| n.as_str() == "game_state_change").count(), if rain { 4 } else { 1 });
        }
    }
    /// Unit h-respawn: PlayerList.placeNewPlayer's sendLevelInfo ends with LEVEL_CHUNKS_LOAD_START, sent once to the joining player (every
    /// client, not only a person's: the vanilla server does not tell them apart).
    #[test]
    fn respawnh_join_sends_event_13_once() {
        let mut s = world();
        s.out.clear();
        let a = q(&mut s, r#"{"op":"join","p":"B"}"#);
        let ev: Vec<&J> = a.get("out").arr().iter().filter(|p| p.at(0).s() == "B" && p.at(1).s() == "game_state_change" && p.at(2).get("reason").s() == "level_chunks_load_start").collect();
        assert_eq!(ev.len(), 1, "{:?}", a.get("out"));
    }
}
