//! Allay and AllayAi of vanilla 1.21.1 (unit U12; the allay is a Fam::Pet kind but rides on this family's hooks as the other vibration
//! listener):
//!   FlyingMoveControl(20, true) with FlyingPathNavigation (pet/fly.rs), Allay.travel (0.02 and x 0.8 in water, x 0.5 in lava, else the
//!     speed and x 0.91, no gravity of its own), never despawned by distance, hurt refused from the liked player, aiStep (heal 1 every 10
//!     ticks, dancing stops every 20 ticks once the jukebox is gone or further than 10, the duplication cooldown), Allay.tick (the vibration
//!     ticker after Entity.tick, dancing stops when panicking), entity data 16 DATA_DANCING and 17 DATA_CAN_DUPLICATE.
//!   The item: mobInteract (an amethyst shard while dancing and able: duplicateAllay (the copy persistent, both cooldowns 6000), entity
//!     event 18; an empty hand takes one of the player's item and the player becomes LIKED_PLAYER; an empty player hand takes it back with the
//!     inventory thrown and LIKED_PLAYER erased), wantsToPickUp (the held item, mobGriefing, room in the one-slot inventory, the same item and
//!     potion contents), canPickUpLoot (no ITEM_PICKUP_COOLDOWN_TICKS, an item held), the pickup reach (1, 1, 1), InventoryCarrier.pickUpItem,
//!     dropEquipment (the inventory and the held item).
//!   AllayAi: sensors NEAREST_LIVING_ENTITIES, NEAREST_PLAYERS, HURT_BY, NEAREST_ITEMS; CORE: Swim(0.8), AnimalPanic(2.5), LookAtTargetSink(45,
//!     90), MoveToTargetSink, CountDownCooldownTicks of LIKED_NOTEBLOCK_COOLDOWN_TICKS and ITEM_PICKUP_COOLDOWN_TICKS; IDLE: GoToWantedItem(
//!     1.75, override, 32), GoAndGiveItemsToTarget(the deposit position, 2.25, 20) (within 3 of the eyes one item thrown at the target + 1 up
//!     with (0.2, 0.3, 0.2) from the eyes - 0.2, the throw sound's draws, ITEM_PICKUP_COOLDOWN_TICKS 60), StayCloseToTarget(the deposit
//!     position, no wanted item, 4, 16, 2.25), SetEntityLookTargetSometimes(6, 30..60), RunOne(RandomStroll.fly(1) x 2,
//!     SetWalkTargetFromLookTarget(1, 3) x 2, DoNothing(30, 60)); getItemDepositPosition (the liked note block's cell above while its 600-tick
//!     memory lasts and it is a note block, else the liked player's eyes: survival, adventure or creative, within 64); hearNoteblock.
//!   The vibration user (radius 16 at the eyes, ALLAY_CAN_LISTEN: NOTE_BLOCK_PLAY; only the liked note block once there is one) and the
//!     JukeboxListener (JUKEBOX_PLAY / JUKEBOX_STOP_PLAY within 10).
//! Not modelled: the jukebox does not post its events in serve yet (`allay_jukebox` takes them), the allay spawning in pillager outposts and
//! woodland mansions (// UNIT structures), the saved inventory and listener, the sounds but their draws, the advancement triggers.
use super::super::brain::behavior::{Ctl, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MoveToTargetSink, SetEntityLookTargetSometimes, Swim, WalkFromLook};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, GPos, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::super::track::Ev;
use super::super::{bb_of, dist2, meets, Kind, Mob, Server, Src};
use super::{st, sv};
use crate::json::J;
use crate::serve::items::Item;
use MemSt::{Absent, Present, Registered};

const MEMS: [Mem; 12] = [Mem::Path, Mem::LookTarget, Mem::NearestVisibleLivingEntities, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::HurtBy, Mem::NearestVisibleWantedItem,
    Mem::LikedPlayer, Mem::LikedNoteblockPosition, Mem::LikedNoteblockCooldownTicks, Mem::ItemPickupCooldownTicks, Mem::IsPanicking];
pub const DUPLICATION_COOLDOWN: i64 = 6000;

pub fn dancing(m: &Mob) -> bool { sv(m).dancing }
pub fn can_duplicate(m: &Mob) -> bool { sv(m).can_dup }
/// The allay's entity data: DATA_DANCING 16, DATA_CAN_DUPLICATE 17.
pub fn meta(m: &Mob, all: bool) -> Vec<J> {
    let mut v = vec![];
    if !all || dancing(m) { v.push(J::Arr(vec![J::n(16.0), J::st("boolean"), J::Bool(dancing(m))])); }
    if !all || !can_duplicate(m) { v.push(J::Arr(vec![J::n(17.0), J::st("boolean"), J::Bool(can_duplicate(m))])); }
    v
}
/// Allay.setDancing: only off while panicking.
pub fn set_dancing(m: &mut Mob, b: bool) {
    let panicking = m.brain.as_ref().map_or(false, |br| br.has(Mem::IsPanicking));
    if (!b || !panicking) && sv(m).dancing != b { st(m).dancing = b; m.dirty.own = true; }
}
/// Allay.VibrationUser.canReceiveVibration: any position until it likes a note block, then only that one.
pub fn can_receive(m: &Mob, ec: [i32; 3]) -> bool {
    match m.brain.as_ref().and_then(|b| b.get(Mem::LikedNoteblockPosition)) { Some(MemVal::Global(g)) => g.pos == ec, _ => true }
}
/// AllayAi.hearNoteblock.
pub fn hear_noteblock(br: &mut Brain, p: [i32; 3]) {
    let g = GPos { dim: 0, pos: p };
    match br.get(Mem::LikedNoteblockPosition) {
        None => { br.put(Mem::LikedNoteblockPosition, MemVal::Global(g)); br.put(Mem::LikedNoteblockCooldownTicks, MemVal::Int(600)); }
        Some(MemVal::Global(o)) if *o == g => br.put(Mem::LikedNoteblockCooldownTicks, MemVal::Int(600)),
        _ => {}
    }
}
/// AllayAi.getLikedPlayer: the player behind LIKED_PLAYER, survival, adventure or creative, within 64.
pub fn liked_player(srv: &Server, m: &Mob, br: &Brain) -> Option<i32> {
    let Some(MemVal::Uuid(u)) = br.get(Mem::LikedPlayer) else { return None };
    srv.players.iter().find(|p| p.eid as u128 == *u && p.gm != 3 && dist2(p.pos, m.pos) < 64.0 * 64.0).map(|p| p.eid)
}
/// AllayAi.getItemDepositPosition (erases a liked note block that no longer holds).
fn deposit(srv: &Server, m: &Mob, br: &mut Brain) -> Option<Tracker> {
    if let Some(MemVal::Global(g)) = br.get(Mem::LikedNoteblockPosition).cloned() {
        let p = g.pos;
        if srv.s.name(p[0], p[1], p[2]) == "note_block" && br.has(Mem::LikedNoteblockCooldownTicks) { return Some(Tracker::block([p[0], p[1] + 1, p[2]])); }
        br.erase(Mem::LikedNoteblockPosition);
    }
    liked_player(srv, m, br).map(|id| Tracker::Entity { id, eye: true })
}
/// Allay.allayConsidersItemEqual: the same item and the same potion contents.
fn considers_equal(a: &Item, b: &Item) -> bool { a.id == b.id && potion(a) == potion(b) }
fn potion(i: &Item) -> Option<&String> { i.c.extra.iter().find(|e| e.0 == "potion_contents").map(|e| &e.1) }
/// SimpleContainer(1).canAddItem.
fn can_add(srv: &Server, m: &Mob, it: &Item) -> bool { match &sv(m).bag { None => true, Some(b) => b.same(it) && b.n < b.max(&srv.d) } }
/// Allay.wantsToPickUp.
pub fn wants_to_pick_up(srv: &Server, m: &Mob, it: &Item) -> bool {
    let Some(h) = &m.equip[0] else { return false };
    srv.rule("mobGriefing") && can_add(srv, m, it) && considers_equal(h, it)
}

/// The constructor and AllayAi.makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    st(m).can_dup = true;
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players), Box::new(sensor::HurtBy), Box::new(sensor::NearestItems)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    use super::super::amphib::axolotl::{countdown, panic_ctl};
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), panic_ctl(2.5), LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250),
        countdown(Mem::LikedNoteblockCooldownTicks), countdown(Mem::ItemPickupCooldownTicks)]);
    let run = Ctl::run_one(srv, vec![], vec![(Ctl::shot(FlyStroll), 2), (WalkFromLook::new(1.0, 3), 2), (Ctl::nothing(30, 60), 1)]);
    br.add_activity_with_conditions(Act::Idle, vec![(0, Ctl::shot(GoToWantedItem)),
        (1, Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::ItemPickupCooldownTicks, Registered)], 20, 20, GoAndGive)),
        (2, Ctl::shot(StayClose)), (3, SetEntityLookTargetSometimes::new(|_| true, 6.0, 30, 60)), (4, run)], vec![]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|_, _, br| br.set_active_activity_to_first_valid(&[Act::Idle]));
    br.wants_item = Some(|srv, m, id| wants_to_pick_up(srv, m, &Item::new(id, 1)));
    m.brain = Some(Box::new(br));
}

// ---- behaviours ----
/// RandomStroll.fly(1.0): AirAndWaterRandomPos.getPos(10, 7, -2) along the view (getViewVector(0): the old rotations), within PI / 2.
#[derive(Clone, Debug)]
struct FlyStroll;
impl Trigger for FlyStroll {
    fn name(&self) -> &'static str { "RandomStroll" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent)]) { return false; }
        let v = super::super::pet::fly::view_vector(m.pitch_o, m.head_o);
        let p = super::super::pet::fly::air_and_water_pos(srv, m, 10, 7, -2, v[0], v[2], (std::f64::consts::PI / 2.0) as f32 as f64);
        br.set(Mem::WalkTarget, p.map(|v| MemVal::Walk(WalkTarget::vec(v, 1.0, 0))));
        true
    }
}
/// GoToWantedItem.create(allay -> true, 1.75, true, 32).
#[derive(Clone, Debug)]
struct GoToWantedItem;
impl Trigger for GoToWantedItem {
    fn name(&self) -> &'static str { "GoToWantedItem" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::NearestVisibleWantedItem, Present), (Mem::ItemPickupCooldownTicks, Registered)]) { return false; }
        let Some(MemVal::Item(id)) = br.get(Mem::NearestVisibleWantedItem).cloned() else { return false };
        let Some(e) = srv.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { return false };
        if br.has(Mem::ItemPickupCooldownTicks) || !(dist2(e.pos, m.pos) < 32.0 * 32.0) { return false; }
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Item { id, eye: true }));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: Tracker::Item { id, eye: false }, speed: 1.75, close: 0 }));
        true
    }
}
/// GoAndGiveItemsToTarget(AllayAi::getItemDepositPosition, 2.25, 20).
#[derive(Clone, Debug)]
struct GoAndGive;
impl GoAndGive { fn can_throw(srv: &Server, m: &Mob, br: &mut Brain) -> bool { sv(m).bag.is_some() && deposit(srv, m, br).is_some() } }
impl Task for GoAndGive {
    fn name(&self) -> &'static str { "GoAndGiveItemsToTarget" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { Self::can_throw(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { Self::can_throw(srv, m, br) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if let Some(t) = deposit(srv, m, br) { br.put(Mem::LookTarget, MemVal::Look(t)); br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: t, speed: 2.25, close: 3 })); }
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(t) = deposit(srv, m, br) else { return };
        let Some(p) = t.position(srv) else { return };
        if !(dist2(p, [m.pos[0], m.eye_y(), m.pos[2]]).sqrt() < 3.0) { return; }
        // SimpleContainer.removeItem(0, 1)
        let Some(mut b) = st(m).bag.take() else { return };
        let one = Item { n: 1, ..b.clone() };
        b.n -= 1;
        if b.n > 0 { st(m).bag = Some(b); }
        srv.villager_throw(m, one, [p[0], p[1] + 1.0, p[2]], [0.2f32 as f64, 0.3f32 as f64, 0.2f32 as f64], 0.2);
        // the throw sound: on a game time divisible by 7, nextDouble < 0.9 picks one of the 16 pitches
        if srv.game_time() % 7 == 0 && srv.s.rt.random.next_double() < 0.9 { let _ = srv.s.rt.random.next_int_b(16); }
        br.put(Mem::ItemPickupCooldownTicks, MemVal::Int(60));
    }
}
/// StayCloseToTarget.create(getItemDepositPosition, not hasWantedItem, 4, 16, 2.25).
#[derive(Clone, Debug)]
struct StayClose;
impl Trigger for StayClose {
    fn name(&self) -> &'static str { "StayCloseToTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered)]) { return false; }
        let Some(t) = deposit(srv, m, br) else { return false };
        if br.has(Mem::NearestVisibleWantedItem) { return false; }
        let Some(p) = t.position(srv) else { return false };
        if dist2(m.pos, p) < 16.0 * 16.0 { return false; }
        br.put(Mem::LookTarget, MemVal::Look(t));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: t, speed: 2.25, close: 4 }));
        true
    }
}

impl Server {
    /// Allay.mobInteract. True when it handled the interaction.
    pub fn allay_interact(&mut self, pi: usize, m: &mut Mob, slot: usize) -> bool {
        let held = self.players[pi].inv[slot].clone();
        let creative = self.players[pi].creative();
        if dancing(m) && held.as_ref().map_or(false, |i| i.id == "amethyst_shard") && can_duplicate(m) {
            self.duplicate_allay(m);
            self.ents.ev.push(Ev::Status(m.id, 18));
            if !creative { self.consume_held(pi, slot); }
            return true;
        }
        if m.equip[0].is_none() && held.is_some() {
            let Some(h) = held else { return false };
            m.equip[0] = Some(Item { n: 1, ..h }); m.dirty.equip = true;
            if !creative { self.consume_held(pi, slot); }
            let e = self.players[pi].eid;
            if let Some(br) = m.brain.as_deref_mut() { br.put(Mem::LikedPlayer, MemVal::Uuid(e as u128)); }
            return true;
        }
        if m.equip[0].is_some() && slot != 45 && held.is_none() {
            let Some(it) = m.equip[0].take() else { return false };
            m.dirty.equip = true;
            super::super::goals::swing(self, m);
            if let Some(b) = st(m).bag.take() { let p = m.pos; self.villager_throw(m, b, p, [0.3f32 as f64; 3], 0.3); }
            if let Some(br) = m.brain.as_deref_mut() { br.erase(Mem::LikedPlayer); }
            let d = self.d.clone(); let _ = self.players[pi].add(it, &d);
            return true;
        }
        false
    }
    fn consume_held(&mut self, pi: usize, slot: usize) {
        if let Some(it) = self.players[pi].inv[slot].as_mut() { it.n -= 1; if it.n == 0 { self.players[pi].inv[slot] = None; } }
    }
    /// Allay.duplicateAllay.
    fn duplicate_allay(&mut self, m: &mut Mob) {
        let mut a = self.new_mob(Kind::Allay, m.pos, 0.0);
        a.persistent = true;
        st(&mut a).dup_cooldown = DUPLICATION_COOLDOWN; st(&mut a).can_dup = false;
        st(m).dup_cooldown = DUPLICATION_COOLDOWN; st(m).can_dup = false; m.dirty.own = true;
        self.add_mob(a);
    }
    /// Allay.aiStep after LivingEntity's: the heal, the dancing check, updateDuplicationCooldown, then Mob.aiStep's pickup.
    pub fn allay_ai_step_post(&mut self, m: &mut Mob) {
        if m.alive() && m.tick_count % 10 == 0 { super::wither::heal(m, 1.0); }
        if dancing(m) && self.should_stop_dancing(m) && m.tick_count % 20 == 0 { set_dancing(m, false); st(m).jukebox = None; }
        if sv(m).dup_cooldown > 0 { st(m).dup_cooldown -= 1; }
        if sv(m).dup_cooldown == 0 && !can_duplicate(m) { st(m).can_dup = true; m.dirty.own = true; }
        self.allay_pickup(m);
    }
    fn should_stop_dancing(&self, m: &Mob) -> bool {
        match sv(m).jukebox { None => true, Some(p) => !(dist2(super::vibration::center(p), m.pos) < 100.0) || self.s.name(p[0], p[1], p[2]) != "jukebox" }
    }
    /// Mob.aiStep's pickup with Allay.canPickUpLoot, the reach (1, 1, 1) and InventoryCarrier.pickUpItem.
    fn allay_pickup(&mut self, m: &mut Mob) {
        let cooldown = m.brain.as_ref().map_or(false, |b| b.has(Mem::ItemPickupCooldownTicks));
        if cooldown || m.equip[0].is_none() || !m.alive() || m.dead || !self.rule("mobGriefing") { return; }
        let b = m.bb();
        let q = [b[0] - 1.0, b[1] - 1.0, b[2] - 1.0, b[3] + 1.0, b[4] + 1.0, b[5] + 1.0];
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && e.delay == 0 && meets(&bb_of(e.pos, 0.25, 0.25), &q)).map(|e| e.id).collect();
        for id in ids {
            let Some(e) = self.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { continue };
            let it = self.ent_items.get(&id).map_or_else(|| Item::new(&e.item, e.n), |t| t.with(e.n));
            if !wants_to_pick_up(self, m, &it) { continue; }
            let max = it.max(&self.d);
            let n = it.n;
            let have = sv(m).bag.as_ref().map_or(0, |b| b.n);
            let k = n.min(max - have);
            match st(m).bag.as_mut() { Some(b) => b.n += k, None => st(m).bag = Some(Item { n: k, ..it }) }
            self.ents.ev.push(Ev::Swing(m.id));
            self.take_item_entity(id, k);
        }
    }
    /// Allay.travel.
    pub fn allay_travel(&mut self, m: &mut Mob, input: [f64; 3]) {
        let (f, s) = if m.in_water { (0.8f32 as f64, 0.02f32) } else if m.in_lava() { (0.5, 0.02f32) } else { (0.91f32 as f64, m.speed) };
        self.move_relative(m, s, input);
        let v = m.vel; self.do_move(m, v);
        m.vel = [m.vel[0] * f, m.vel[1] * f, m.vel[2] * f];
    }
    /// Allay.hurt: nothing from the liked player.
    pub fn allay_hurt(&mut self, m: &Mob, src: &Src) -> Option<bool> {
        let liked = match m.brain.as_ref().and_then(|b| b.get(Mem::LikedPlayer)) { Some(MemVal::Uuid(u)) => Some(*u), _ => None };
        let by = src.attacker.filter(|a| self.players.iter().any(|p| p.eid == *a));
        if by.is_some() && by.map(|a| a as u128) == liked { Some(false) } else { None }
    }
    /// Allay.dropEquipment: the inventory and the held item.
    pub fn allay_drop(&mut self, m: &mut Mob) {
        if let Some(b) = st(m).bag.take() { self.spawn_at_item(m, b, 0.0); }
        if let Some(h) = m.equip[0].take() { m.dirty.equip = true; self.spawn_at_item(m, h, 0.0); }
    }
    /// Allay.JukeboxListener: JUKEBOX_PLAY / JUKEBOX_STOP_PLAY at `p` for the allays within its radius 10. // UNIT jukebox: serve's jukebox posts no events yet
    pub fn allay_jukebox(&mut self, p: [i32; 3], playing: bool) {
        let ids: Vec<i32> = self.ents.live().filter(|m| m.kind == Kind::Allay && super::vibration::dist_sqr(super::vibration::cell([m.pos[0], m.eye_y(), m.pos[2]]), p) <= 100.0).map(|m| m.id).collect();
        for id in ids {
            let Some(m) = self.ents.get_mut(id) else { continue };
            if playing { if !dancing(m) { st(m).jukebox = Some(p); set_dancing(m, true); } }
            else if sv(m).jukebox.map_or(true, |j| j == p) { st(m).jukebox = None; set_dancing(m, false); }
        }
    }
}
