//! Leads as vanilla 1.21.1 runs them (unit U14, docs/proposed/fabric-engine/unit-U14.md):
//!   Leashable:     LeashData (the holder, or the saved UUID / fence position until restoreLeashFromSave finds it: a lead dropped after
//!                  100 ticks), tickLeash at the end of Entity.baseTick (holder or leashed dead: dropped with a lead; past 10 blocks
//!                  leashTooFarBehaviour, past 6 the legacy elastic pull with checkSlowFallDistance, else closeRangeLeashBehaviour),
//!                  setLeashedTo (ClientboundSetEntityLinkPacket, a passenger dismounts), dropLeash (the lead item, the link packet),
//!                  writeLeashData / readLeashData ("leash": {UUID} or the fence's int array).
//!   Mob:           canBeLeashed (not an Enemy; the kinds' overrides), dropLeash's clearRestriction, leashTooFarBehaviour's MOVE flag off
//!                  (on again at the next updateControlFlags, tickCount % 5), startRiding drops the lead.
//!   PathfinderMob: handleLeashAtDistance's restrictTo(holder, 5), closeRangeLeashBehaviour (MOVE on, the path to 2 short of the holder at
//!                  followLeashSpeed: Llama 2), Allay's shouldStayCloseToLeashHolder false; TamableAnimal (sitting: only the 10-block
//!                  drop), AbstractHorse (stops eating past 6), Camel (stands up past 6).
//!   Entity.interact: the holder's click takes the lead off (no item in creative), a lead in hand leashes (consumed unless creative).
//!   LeadItem:      useOn and FenceBlock.useWithoutItem -> bindPlayerMobs (the player's leashed mobs within 7 to a knot), leashableInArea.
//!   LeashFenceKnotEntity: getOrCreateKnot, interact (the player's mobs move to the knot, else the knot goes and, in creative, its mobs are
//!                  let go), survives (a fence) checked every 100 ticks (BlockAttachedEntity.tick), hurt -> kill.
//! Not modelled: the knot's add-entity packet (the knot is server-side only), boats on a lead (Boat's own elastic pull), the sounds.
use super::boss::vibration::Ge;
use super::goals::MOVE;
use super::{Kind, Mob, Server};
use crate::json::J;

/// Leashable.LeashData: the holder (an entity id) or what restoreLeashFromSave looks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data { pub holder: Option<i32>, pub delayed: Option<Delayed> }
/// LeashData.delayedLeashInfo: Either<UUID, BlockPos>.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delayed { Uuid(u128), Pos([i32; 3]) }
/// A LeashFenceKnotEntity.
#[derive(Clone, Debug)]
pub struct Knot { pub id: i32, pub pos: [i32; 3], pub check: i32, pub removed: bool }
impl Knot {
    /// recalculateBoundingBox: the block's centre, 0.375 up.
    pub fn at(&self) -> [f64; 3] { [self.pos[0] as f64 + 0.5, self.pos[1] as f64 + 0.375, self.pos[2] as f64 + 0.5] }
}
/// The level's knots.
#[derive(Clone, Debug, Default)]
pub struct Store { pub knots: Vec<Knot> }

/// Leashable.LEASH_TOO_FAR_DIST, LEASH_ELASTIC_DIST.
pub const TOO_FAR: f64 = 10.0;
pub const ELASTIC: f64 = 6.0;

/// Leashable.isLeashed.
pub fn leashed(m: &Mob) -> bool { m.leash.as_ref().map_or(false, |d| d.holder.is_some()) }
/// Leashable.mayBeLeashed (TamableAnimal.unableToMoveToOwner reads it).
pub fn may_be_leashed(m: &Mob) -> bool { m.leash.is_some() }
pub fn holder(m: &Mob) -> Option<i32> { m.leash.as_ref().and_then(|d| d.holder) }
/// Entity.distanceTo: the differences as floats.
pub fn distance_to(a: [f64; 3], b: [f64; 3]) -> f32 { let (f, g, h) = ((a[0] - b[0]) as f32, (a[1] - b[1]) as f32, (a[2] - b[2]) as f32); (f * f + g * g + h * h).sqrt() }
/// Mob.canBeLeashed (not an Enemy) with the kinds' overrides: TamableAnimal, Zoglin, Hoglin, Squid, Dolphin, Axolotl yes; AbstractVillager,
/// Panda, WaterAnimal, Turtle, AmbientCreature no; Wolf only when not angry.
pub fn can_be_leashed(m: &Mob) -> bool {
    match m.kind {
        Kind::Wolf => m.own.anger_time <= 0,
        Kind::Cat | Kind::Parrot | Kind::Zoglin | Kind::Hoglin | Kind::Squid | Kind::GlowSquid | Kind::Dolphin | Kind::Axolotl => true,
        Kind::Villager | Kind::WanderingTrader | Kind::Panda | Kind::Turtle | Kind::Bat | Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish | Kind::Tadpole => false,
        k => !k.monster(),
    }
}
/// Leashable.canHaveALeashAttachedToIt.
pub fn can_attach(m: &Mob) -> bool { can_be_leashed(m) && !leashed(m) }
/// Leashable.writeLeashData: the knot's position, the holder's UUID, or the still delayed info.
pub fn write(srv: &Server, m: &Mob) -> Option<crate::nbt::N> {
    use crate::nbt::N;
    let d = m.leash.as_ref()?;
    let mut e = d.delayed;
    if let Some(h) = d.holder {
        if let Some(k) = srv.ents.leash.knots.iter().find(|k| k.id == h) { e = Some(Delayed::Pos(k.pos)); }
        else if let Some(u) = srv.uuid_of(h) { e = Some(Delayed::Uuid(u)); }
    }
    Some(match e? {
        Delayed::Uuid(u) => N::Comp(vec![("UUID".to_string(), N::Ints((0..4).map(|i| (u >> (96 - 32 * i)) as u32 as i32).collect()))]),
        Delayed::Pos(p) => N::Ints(p.to_vec()),
    })
}
/// Leashable.readLeashData: a compound with a UUID, or an int array (NbtUtils.readBlockPos).
pub fn read(t: &crate::nbt::N) -> Option<Data> {
    use crate::nbt::N;
    match t.get("leash")? {
        N::Comp(_) => match t.get("leash")?.get("UUID")? { N::Ints(v) if v.len() == 4 => Some(Data { holder: None, delayed: Some(Delayed::Uuid(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128))) }), _ => None },
        N::Ints(v) if v.len() == 3 => Some(Data { holder: None, delayed: Some(Delayed::Pos([v[0], v[1], v[2]])) }),
        _ => None,
    }
}

impl Server {
    /// An entity's UUID (a mob's, a player's offline UUID).
    pub fn uuid_of(&self, id: i32) -> Option<u128> {
        if let Some(p) = self.players.iter().find(|p| p.eid == id) { return Some(crate::serve::players::offline_uuid(&p.name)); }
        if let Some(v) = self.vehicle(id) { return Some(v.uuid); }
        self.ents.get(id).map(|m| m.uuid)
    }
    /// ServerLevel.getEntity(UUID) for players and mobs.
    pub fn entity_by_uuid(&self, u: u128) -> Option<i32> {
        if let Some(p) = self.players.iter().find(|p| crate::serve::players::offline_uuid(&p.name) == u) { return Some(p.eid); }
        if let Some(v) = self.ents.ride.vehicles.iter().flatten().find(|v| v.uuid == u && !v.removed) { return Some(v.id); }
        self.ents.live().find(|m| m.uuid == u).map(|m| m.id)
    }
    /// A holder's position and Entity.isAlive (a player, a mob, a knot); None when it is gone from the level.
    pub fn leash_holder_at(&self, h: i32) -> Option<([f64; 3], bool)> {
        if let Some(p) = self.players.iter().find(|p| p.eid == h) { return Some((p.pos, !p.dead && p.hp > 0.0)); }
        if let Some(k) = self.ents.leash.knots.iter().find(|k| k.id == h) { return Some((k.at(), !k.removed)); }
        // a boat holding a lead (mob/mech.rs)
        if let Some(v) = self.vehicle(h) { return Some((v.pos, !v.removed)); }
        self.ents.get(h).map(|m| (m.pos, m.alive()))
    }
    pub fn is_knot(&self, h: i32) -> bool { self.ents.leash.knots.iter().any(|k| k.id == h) }
    /// ClientboundSetEntityLinkPacket to the entity's watchers (0 = no holder).
    fn send_link(&mut self, id: i32, holder: Option<i32>) {
        self.to_watchers(id, "attach_entity", J::o(vec![("entityId", J::n(id as f64)), ("vehicleId", J::n(holder.unwrap_or(0) as f64))]));
    }
    /// Leashable.setLeashedTo: the holder set (the delayed info cleared), the link sent, a passenger dismounted.
    pub fn set_leashed_to(&mut self, m: &mut Mob, h: i32, send: bool) {
        let d = m.leash.get_or_insert_with(Box::default);
        d.holder = Some(h); d.delayed = None;
        if send { self.send_link(m.id, Some(h)); }
        if self.vehicle_id(m.id).is_some() { self.stop_riding(m.id); }
    }
    /// set_leashed_to for a mob in the level by id.
    pub fn set_leashed_to_id(&mut self, id: i32, h: i32, send: bool) {
        let Some(&i) = self.ents.ix.get(&id) else { return };
        let Some(mut m) = self.ents.mobs[i].take() else { return };
        self.set_leashed_to(&mut m, h, send);
        self.ents.mobs[i] = Some(m);
    }
    /// Mob.dropLeash -> Leashable.dropLeash (the data cleared, a lead spawned, the link sent), then clearRestriction.
    pub fn drop_leash(&mut self, m: &mut Mob, send: bool, item: bool) {
        if !leashed(m) { return; }
        m.leash = None;
        if item { self.spawn_at(m, "lead", 1, 0.0); }
        if send { self.send_link(m.id, None); }
        clear_restriction(m);
    }
    pub fn drop_leash_id(&mut self, id: i32, send: bool, item: bool) {
        let Some(&i) = self.ents.ix.get(&id) else { return };
        let Some(mut m) = self.ents.mobs[i].take() else { return };
        self.drop_leash(&mut m, send, item);
        self.ents.mobs[i] = Some(m);
    }
    /// Leashable.restoreLeashFromSave.
    fn restore_leash(&mut self, m: &mut Mob) {
        let Some(e) = m.leash.as_ref().and_then(|d| d.delayed) else { return };
        match e {
            Delayed::Uuid(u) => if let Some(h) = self.entity_by_uuid(u) { self.set_leashed_to(m, h, true); return; },
            Delayed::Pos(p) => { let k = self.knot_at(p); self.set_leashed_to(m, k, true); return; }
        }
        if m.tick_count > 100 { self.spawn_at(m, "lead", 1, 0.0); m.leash = None; }
    }
    /// Leashable.tickLeash (the end of Entity.baseTick).
    pub fn tick_leash(&mut self, m: &mut Mob) {
        if m.leash.is_none() { return; }
        if m.leash.as_ref().map_or(false, |d| d.delayed.is_some()) { self.restore_leash(m); }
        let Some(h) = holder(m) else { return };
        if !m.alive() || !self.leash_holder_at(h).map_or(false, |x| x.1) { self.drop_leash(m, true, true); }
        let Some(h) = holder(m) else { return };
        let Some((hp, _)) = self.leash_holder_at(h) else { return };
        let f = distance_to(m.pos, hp);
        if !self.handle_leash_at_distance(m, hp, f) { return; }
        if f as f64 > TOO_FAR {
            // Mob.leashTooFarBehaviour
            self.drop_leash(m, true, true);
            m.goals.off |= MOVE;
        } else if f as f64 > ELASTIC {
            // legacyElasticRangeLeashBehaviour, checkSlowFallDistance
            let ff = f as f64;
            let (d, e, g) = ((hp[0] - m.pos[0]) / ff, (hp[1] - m.pos[1]) / ff, (hp[2] - m.pos[2]) / ff);
            m.vel = [m.vel[0] + (d * d * 0.4).copysign(d), m.vel[1] + (e * e * 0.4).copysign(e), m.vel[2] + (g * g * 0.4).copysign(g)];
            if m.vel[1] > -0.5 && m.fall > 1.0 { m.fall = 1.0; }
        } else {
            self.close_range_leash(m, hp);
        }
    }
    /// The kinds' handleLeashAtDistance: TamableAnimal, AbstractHorse, Camel, PathfinderMob.
    fn handle_leash_at_distance(&mut self, m: &mut Mob, hp: [f64; 3], f: f32) -> bool {
        if super::pet::tamable(m.kind) && super::pet::sitting_pose(m) {
            if f > 10.0 { self.drop_leash(m, true, true); }
            return false;
        }
        if m.kind == Kind::Camel {
            if f > 6.0 && super::horse::camel::sitting(m) && !self.camel_in_transition(m) && super::horse::camel::can_change_pose(self, m) { self.camel_stand_up(m); }
            return true;
        }
        if m.hb.is_some() {
            if f > 6.0 && super::horse::flag(m, super::horse::EATING) { super::horse::set_flag(m, super::horse::EATING, false); }
            return true;
        }
        restrict_to(m, [hp[0].floor() as i32, hp[1].floor() as i32, hp[2].floor() as i32], 5);
        true
    }
    /// PathfinderMob.closeRangeLeashBehaviour.
    fn close_range_leash(&mut self, m: &mut Mob, hp: [f64; 3]) {
        if m.kind == Kind::Allay || self.is_panicking(m) { return; }
        m.goals.off &= !MOVE;
        let g = distance_to(m.pos, hp);
        let v = [hp[0] - m.pos[0], hp[1] - m.pos[1], hp[2] - m.pos[2]];
        let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let s = (g - 2.0).max(0.0) as f64;
        let n = if d < 1.0E-4 { [0.0; 3] } else { [v[0] / d * s, v[1] / d * s, v[2] / d * s] };
        let speed = if super::horse::llama(m.kind) { 2.0 } else { 1.0 };
        self.move_to_pos(m, [m.pos[0] + n[0], m.pos[1] + n[1], m.pos[2] + n[2]], speed);
    }
    /// Mob.tick's updateControlFlags (every 5 ticks): no mob controls a passenger here, so every flag is on again.
    pub fn leash_control_flags(&mut self, m: &mut Mob) { if m.tick_count % 5 == 0 { m.goals.off = 0; } }
    /// Entity.interact's lead part (after Mob.checkAndHandleImportantInteractions, before mobInteract), and LeashFenceKnotEntity.interact.
    pub fn leash_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        if self.ents.leash.knots.iter().any(|k| k.id == target && !k.removed) { self.knot_interact(pi, target); return true; }
        let Some(m) = self.ents.get(target) else { return false };
        if !m.alive() { return false; }
        let (eid, pos, can) = (self.players[pi].eid, m.pos, can_attach(m));
        if holder(m) == Some(eid) {
            let creative = self.players[pi].creative();
            self.drop_leash_id(target, true, !creative);
            self.game_event_by(Ge::EntityInteract, pos, Some(eid));
            return true;
        }
        if self.players[pi].inv[slot].as_ref().map_or(false, |i| i.id == "lead") && can {
            self.set_leashed_to_id(target, eid, true);
            self.consume_hand(pi, slot, 1);
            return true;
        }
        false
    }
    /// LeadItem.leashableInArea: the leashed mobs whose box meets the cell's cube of 7.
    pub fn leashable_in_area(&mut self, c: [i32; 3], pred: &dyn Fn(Option<i32>) -> bool) -> Vec<i32> {
        let (x, y, z) = (c[0] as f64, c[1] as f64, c[2] as f64);
        let list = self.entities_in([x - 7.0, y - 7.0, z - 7.0, x + 7.0, y + 7.0, z + 7.0], None);
        list.into_iter().filter(|l| l.player.is_none()).filter(|l| self.ents.get(l.id).map_or(false, |m| pred(holder(m)))).map(|l| l.id).collect()
    }
    /// LeashFenceKnotEntity.getOrCreateKnot.
    pub fn knot_at(&mut self, c: [i32; 3]) -> i32 {
        if let Some(k) = self.ents.leash.knots.iter().find(|k| k.pos == c && !k.removed) { return k.id; }
        let id = self.next_eid; self.next_eid += 1;
        self.ents.leash.knots.push(Knot { id, pos: c, check: 0, removed: false });
        id
    }
    /// LeadItem.bindPlayerMobs (FenceBlock.useWithoutItem, LeadItem.useOn): true when a mob was tied.
    pub fn bind_player_mobs(&mut self, pi: usize, c: [i32; 3]) -> bool {
        let eid = self.players[pi].eid;
        let list = self.leashable_in_area(c, &|h| h == Some(eid));
        let mut knot = None;
        for id in &list {
            let k = *knot.get_or_insert_with(|| self.knot_at(c));
            self.set_leashed_to_id(*id, k, true);
        }
        if !list.is_empty() { let at = [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5]; self.game_event_by(Ge::BlockAttach, at, Some(eid)); }
        !list.is_empty()
    }
    /// LeashFenceKnotEntity.interact.
    fn knot_interact(&mut self, pi: usize, kid: i32) {
        let Some(k) = self.ents.leash.knots.iter().find(|k| k.id == kid).cloned() else { return };
        let eid = self.players[pi].eid;
        let list = self.leashable_in_area(k.pos, &|h| h == Some(eid) || h == Some(kid));
        let mut bl = false;
        for id in &list { if self.ents.get(*id).and_then(holder) == Some(eid) { self.set_leashed_to_id(*id, kid, true); bl = true; } }
        let mut bl2 = false;
        if !bl {
            self.discard_knot(kid);
            if self.players[pi].creative() {
                for id in &list { if self.ents.get(*id).and_then(holder) == Some(kid) { self.drop_leash_id(*id, true, false); bl2 = true; } }
            }
        }
        if bl || bl2 { self.game_event_by(Ge::BlockAttach, k.at(), Some(eid)); }
    }
    fn discard_knot(&mut self, kid: i32) { if let Some(k) = self.ents.leash.knots.iter_mut().find(|k| k.id == kid) { k.removed = true; } }
    /// BlockAttachedEntity.hurt by a player's attack: kill (its mobs drop their leads on their next tick).
    pub fn knot_attacked(&mut self, kid: i32) -> bool { if self.ents.leash.knots.iter().any(|k| k.id == kid && !k.removed) { self.discard_knot(kid); true } else { false } }
    /// BlockAttachedEntity.tick for the knots: survives (a fence) checked when checkInterval++ reaches 100; removed knots leave.
    pub fn tick_knots(&mut self) {
        let n = self.ents.leash.knots.len();
        for i in 0..n {
            let k = &mut self.ents.leash.knots[i];
            if k.removed { continue; }
            let due = k.check == 100; k.check += 1;
            if due {
                k.check = 0;
                let p = k.pos;
                if !self.name_at(p).ends_with("_fence") { self.ents.leash.knots[i].removed = true; }
            }
        }
    }
    /// Removed knots leave the store once no mob holds them (their mobs see them dead first).
    pub fn sweep_knots(&mut self) {
        let held: Vec<i32> = self.ents.live().filter_map(holder).collect();
        self.ents.leash.knots.retain(|k| !k.removed || held.contains(&k.id));
    }
    /// Mob.startRiding: a leashed mob that mounts drops its lead.
    pub fn leash_on_mount(&mut self, rider: i32) { if self.ents.get(rider).map_or(false, leashed) { self.drop_leash_id(rider, true, true); } }
    /// TraderLlama's lead to its wandering trader.
    pub fn leashed_to_trader(&self, m: &Mob) -> Option<i32> { holder(m).filter(|h| self.ents.get(*h).map_or(false, |t| t.kind == Kind::WanderingTrader)) }
}
/// Mob.restrictTo (the water family keeps the restriction it reads; others have no reader yet).
pub fn restrict_to(m: &mut Mob, c: [i32; 3], r: i32) {
    if let Some(w) = m.wat.as_mut() { w.restrict = Some((c, r)); }
}
/// Mob.clearRestriction.
pub fn clear_restriction(m: &mut Mob) {
    if let Some(w) = m.wat.as_mut() { w.restrict = None; }
}
