//! ArmorStand of vanilla 1.21.1 (unit DT14, docs/proposed/fabric-engine/unit-DT14.md): a LivingEntity without AI that rides on the mob
//! machinery as `Kind::ArmorStand` (LivingEntity.tick, baseTick, aiStep and travel are the mobs'; this file holds what ArmorStand changes):
//!   ArmorStandItem.useOn (BlockPlaceContext's clicked cell, the 0.5 x 1.975 box free of blocks and entities, EntityType.create's
//!     getYOffset and its yaw draw from the level's random, then the yaw snapped to 45 degrees from the player's);
//!   ArmorStand.hurt (out_of_world / generic_kill kill it, explosions break it, fire tags burn it, a player's attack wobbles it (entity
//!     event 32) and a second one within 5 ticks breaks it: brokenByPlayer pops the item, brokenByAnything the hands then the armour);
//!   interactAt (getClickedSlot by the clicked height, disabledSlots' put and take bits, swapItem), tickHeadTurn (body = yaw), isPushable
//!     false, travel only with physics (not a marker, gravity on);
//!   ArmorItem.dispenseArmor for armour stands and mobs (canTakeItem);
//!   the saved keys (ArmorItems, HandItems, Invisible, Small, ShowArms, DisabledSlots, NoBasePlate, Marker, Pose and LivingEntity's; no
//!     Mob keys), the summon tag, the entity data 15 (client flags) and 16-21 (poses).
//! Not modelled: pushEntities' rideable minecarts, the custom name, ArmorItem dispensing onto players.
use super::{Kind, Mob, Server, Src};
use crate::nbt::{comp, uuid as nuuid, N};
use crate::serve::items::{Item, Slot};
use crate::serve::save_ents::{dl, effect_tag, fl, slot_tag};

/// The poses' defaults (head, body, left arm, right arm, left leg, right leg) and their keys.
pub const DEFAULT_POSE: [[f32; 3]; 6] = [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [-10.0, 0.0, -10.0], [-15.0, 0.0, 10.0], [-1.0, 0.0, -1.0], [1.0, 0.0, 1.0]];
pub const POSE_KEYS: [&str; 6] = ["Head", "Body", "LeftArm", "RightArm", "LeftLeg", "RightLeg"];
/// DATA_CLIENT_FLAGS bits.
pub const SMALL: u8 = 1; pub const SHOW_ARMS: u8 = 4; pub const NO_BASE_PLATE: u8 = 8; pub const MARKER: u8 = 16;
/// EquipmentSlot.getFilterFlag by the mobs' equipment index (0 main hand, 1 off hand, 2 feet, 3 legs, 4 chest, 5 head).
const FILTER: [i32; 6] = [0, 5, 1, 2, 3, 4];

/// An armour stand's own state (the mob's fields hold the rest).
#[derive(Clone, Debug)]
pub struct Stand { pub flags: u8, pub invisible: bool, pub disabled: i32, pub pose: [[f32; 3]; 6], pub last_hit: i64, pub no_gravity: bool, pub dirty: bool }
impl Default for Stand { fn default() -> Stand { Stand { flags: 0, invisible: false, disabled: 0, pose: DEFAULT_POSE, last_hit: 0, no_gravity: false, dirty: false } } }
impl Stand {
    pub fn small(&self) -> bool { self.flags & SMALL != 0 }
    pub fn marker(&self) -> bool { self.flags & MARKER != 0 }
    pub fn arms(&self) -> bool { self.flags & SHOW_ARMS != 0 }
    /// ArmorStand.hasPhysics.
    pub fn physics(&self) -> bool { !self.marker() && !self.no_gravity }
    /// ArmorStand.isDisabled.
    fn slot_disabled(&self, k: usize) -> bool { self.disabled & (1 << FILTER[k]) != 0 || k < 2 && !self.arms() }
}

/// LivingEntity.getEquipmentSlotForItem (Equipable.get: armour, elytra, pumpkins and heads, the shield) as the mobs' equipment index.
pub fn slot_for(id: &str) -> usize {
    if id.ends_with("_helmet") || id == "carved_pumpkin" || id.ends_with("_head") || id.ends_with("_skull") { 5 }
    else if id.ends_with("_chestplate") || id == "elytra" { 4 } else if id.ends_with("_leggings") { 3 } else if id.ends_with("_boots") { 2 }
    else if id == "shield" { 1 } else { 0 }
}
/// The items ArmorItem.DISPENSE_ITEM_BEHAVIOR is registered for (ArmorItem, not the animal armour).
pub fn armor_item(id: &str) -> bool { id.ends_with("_helmet") || id.ends_with("_chestplate") || id.ends_with("_leggings") || id.ends_with("_boots") }
/// The box of an armour stand at `p` (EntityType.ARMOR_STAND 0.5 x 1.975; small: scaled 0.5; marker: 0 x 0).
pub fn dims(st: &Stand) -> (f32, f32, f32) { if st.marker() { (0.0, 0.0, 0.0) } else if st.small() { (0.25, 0.9875, 0.9875) } else { (0.5, 1.975, 1.7775) } }

impl Server {
    pub fn stand(&self, id: i32) -> Option<&Stand> { self.ents.hang.stands.get(&id) }
    /// A new armour stand (EntityType.create: the constructor's id and random; LivingEntity's yaw is the runner's 0 (dt.md)).
    fn new_stand(&mut self, pos: [f64; 3], yaw: f32) -> Mob {
        let mut m = self.new_mob(Kind::ArmorStand, pos, yaw);
        m.persistent = true;                                                    // LivingEntity.checkDespawn does nothing
        m.can_pick_up = false;
        m
    }
    fn add_stand(&mut self, m: Mob, st: Stand) -> i32 { let id = m.id; self.ents.hang.stands.insert(id, st); self.add_mob(m) }

    /// ArmorStandItem.useOn. True when the item was an armour stand (handled whatever the outcome).
    pub fn stand_use_on(&mut self, pi: usize, slot: usize, c: [i32; 3], face: usize, it: &Item) -> bool {
        if it.id != "armor_stand" { return false; }
        if face == 0 { return true; }                                           // Direction.DOWN: FAIL
        // BlockPlaceContext.getClickedPos: the clicked cell when it can be replaced, else the one in front of the face
        let n = crate::serve::place::DIRS[face].1;
        let rep = self.s.blk(c[0], c[1], c[2]).map_or(false, |b| self.d.fact(b).replaceable);
        let p = if rep { c } else { [c[0] + n[0], c[1] + n[1], c[2] + n[2]] };
        let (x, y, z) = (p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5);
        let bb = [x - 0.25, y, z - 0.25, x + 0.25, y + 1.975f32 as f64, z + 0.25];
        // level.noCollision(null, box) && level.getEntities(null, box).isEmpty()
        if super::collides(&self.s, &bb) || self.any_entity_in(bb) { return true; }
        // EntityType.create(level, consumer, pos, SPAWN_EGG, true, true): setPos at the cell's top, getYOffset, moveTo with a yaw from the
        // level's random (the item sets its own after)
        let yoff = self.y_offset(p, [x - 0.25, p[1] as f64 + 1.0, z - 0.25, x + 0.25, p[1] as f64 + 1.0 + 1.975f32 as f64, z + 0.25]);
        let mut m = self.new_stand([x, p[1] as f64 + yoff, z], 0.0);
        let _ = self.s.rt.random.next_float();
        let yaw = self.players[pi].yaw as f32;
        let f = ((super::wrap(yaw - 180.0) + 22.5) / 45.0).floor() * 45.0;
        m.yaw = f; m.yaw_o = f; m.pitch = 0.0; m.pitch_o = 0.0;
        let pos = m.pos;
        self.add_stand(m, Stand::default());
        let eid = self.players[pi].eid;
        self.game_event_by(super::boss::vibration::Ge::EntityPlace, pos, Some(eid));
        if !self.players[pi].creative() { if let Some(x) = self.players[pi].inv[slot].as_mut() { x.n -= 1; if x.n == 0 { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// EntityType.getYOffset(level, pos, true, box): 1 + Shapes.collide(Y, box, the collisions of the cell and the one below, -2).
    fn y_offset(&self, p: [i32; 3], bb: [f64; 6]) -> f64 {
        let q = [p[0] as f64, p[1] as f64 - 1.0, p[2] as f64, p[0] as f64 + 1.0, p[1] as f64 + 1.0, p[2] as f64 + 1.0];
        let mut d = -2.0f64;
        for cell in super::colliders(&self.s, &q) { for b in cell {
            if b[3] - 1.0E-7 <= bb[0] || b[0] + 1.0E-7 >= bb[3] || b[5] - 1.0E-7 <= bb[2] || b[2] + 1.0E-7 >= bb[5] { continue; }
            if bb[1] >= b[4] - 1.0E-7 { d = d.max(b[4] - bb[1]); }
        } }
        1.0 + d
    }
    /// Level.getEntities(null, box) is not empty: players, mobs, items, hanging entities, vehicles, crystals.
    pub fn any_entity_in(&mut self, bb: [f64; 6]) -> bool {
        if !self.entities_in(bb, None).is_empty() { return true; }
        if self.s.fl.items.iter().any(|e| e.n > 0 && super::meets(&[e.pos[0] - 0.125, e.pos[1], e.pos[2] - 0.125, e.pos[0] + 0.125, e.pos[1] + 0.25, e.pos[2] + 0.125], &bb)) { return true; }
        if self.ents.hang.list.iter().any(|h| !h.removed && super::meets(&h.bb(), &bb)) { return true; }
        self.ents.ride.vehicles.iter().flatten().any(|v| !v.removed && super::meets(&v.bb(), &bb))
    }

    /// ArmorStand.hurt (mob_hurt's first step for armour stands). Whether it counted.
    pub fn stand_hurt(&mut self, m: &mut Mob, _f: f32, src: Src) -> bool {
        if m.removed { return false; }
        let Some(st) = self.ents.hang.stands.get(&m.id).cloned() else { return false };
        if src.bypasses_invulnerability() { self.stand_kill(m); return false; }
        if st.invisible || st.marker() { return false; }
        if src.is_explosion() { self.stand_broken_by_anything(m); self.stand_kill(m); return false; }
        if matches!(src.ty, "in_fire" | "campfire") {
            // IGNITES_ARMOR_STANDS: burning already, 0.15 damage, else igniteForSeconds(5)
            if m.fire > 0 { self.stand_cause_damage(m, 0.15); } else if m.fire < 100 { m.fire = 100; m.dirty.flags = true; }
            return false;
        }
        if src.ty == "on_fire" && m.hp > 0.5 { self.stand_cause_damage(m, 4.0); return false; }
        let can = matches!(src.ty, "player_attack" | "player_explosion");
        let always = matches!(src.ty, "arrow" | "trident" | "fireball" | "wither_skull" | "wind_charge");
        if !can && !always { return false; }
        let pl = src.attacker.and_then(|a| self.players.iter().position(|p| p.eid == a));
        if let Some(pi) = pl { if self.players[pi].gm == 2 { return false; } }  // !mayBuild
        if pl.map_or(false, |pi| self.players[pi].creative()) { self.stand_kill(m); return true; }   // isCreativePlayer
        let l = self.game_time();
        if l - st.last_hit > 5 && !always {
            self.ents.ev.push(super::track::Ev::Status(m.id, 32));
            let liv = src.attacker.and_then(|a| self.liv(a));
            self.game_event(super::boss::vibration::Ge::EntityDamage, m.pos, liv.as_ref(), None);
            if let Some(s) = self.ents.hang.stands.get_mut(&m.id) { s.last_hit = l; }
        } else {
            // brokenByPlayer: the item at the block position, then brokenByAnything
            let c = m.cell();
            self.pop(c, Item::new("armor_stand", 1));
            self.stand_broken_by_anything(m);
            self.stand_kill(m);
        }
        true
    }
    /// ArmorStand.causeDamage.
    fn stand_cause_damage(&mut self, m: &mut Mob, f: f32) {
        let g = m.hp - f;
        if g <= 0.5 { self.stand_broken_by_anything(m); self.stand_kill(m); } else { m.set_hp(g); self.game_event(super::boss::vibration::Ge::EntityDamage, m.pos, None, None); }
    }
    /// ArmorStand.brokenByAnything: the (empty) loot table, then the hands and the armour popped at the block above.
    fn stand_broken_by_anything(&mut self, m: &mut Mob) {
        let c = m.cell(); let up = [c[0], c[1] + 1, c[2]];
        for k in 0..6 { if let Some(it) = m.equip[k].take() { m.dirty.equip = true; self.pop(up, it); } }
    }
    /// ArmorStand.kill: remove(KILLED), ENTITY_DIE.
    fn stand_kill(&mut self, m: &mut Mob) {
        m.removed = true;
        let l = m.liv(); self.game_event(super::boss::vibration::Ge::EntityDie, m.pos, Some(&l), None);
    }

    /// ArmorStand.interactAt (ServerboundInteractPacket INTERACT_AT at `at`, relative to the stand). Whether it consumed the action.
    pub fn stand_interact_at(&mut self, pi: usize, target: i32, hand: usize, at: [f64; 3]) -> bool {
        let Some(st) = self.ents.hang.stands.get(&target).cloned() else { return false };
        let Some(m) = self.ents.get(target) else { return false };
        if m.removed { return false; }
        let p = &self.players[pi];
        let slot = if hand == 1 { 45 } else { 36 + p.held.min(8) };
        let held = p.inv[slot].clone();
        if st.marker() || held.as_ref().map_or(false, |i| i.id == "name_tag") { return false; }
        if p.gm == 3 { return true; }
        let has = |k: usize| m.equip[k].is_some();
        let es = held.as_ref().map_or(0, |i| slot_for(&i.id));
        let k = match &held {
            None => {
                // getClickedSlot: y / (scale x age scale)
                let small = st.small();
                let d = at[1] / if small { 0.5 } else { 1.0 };
                let s2 = if d >= 0.1 && d < 0.1 + if small { 0.8 } else { 0.45 } && has(2) { 2 }
                    else if d >= 0.9 + if small { 0.3 } else { 0.0 } && d < 0.9 + if small { 1.0 } else { 0.7 } && has(4) { 4 }
                    else if d >= 0.4 && d < 0.4 + if small { 1.0 } else { 0.8 } && has(3) { 3 }
                    else if d >= 1.6 && has(5) { 5 } else if !has(0) && has(1) { 1 } else { 0 };
                let s3 = if st.slot_disabled(s2) { es } else { s2 };
                if !has(s3) { return false; }
                s3
            }
            Some(_) => { if st.slot_disabled(es) || es < 2 && !st.arms() { return false; } es }
        };
        self.stand_swap(pi, target, k, slot, &st)
    }
    /// ArmorStand.swapItem.
    fn stand_swap(&mut self, pi: usize, target: i32, k: usize, slot: usize, st: &Stand) -> bool {
        let creative = self.players[pi].creative();
        let held = self.players[pi].inv[slot].clone();
        let Some(m) = self.ents.get_mut(target) else { return false };
        let cur = m.equip[k].clone();
        let f = FILTER[k];
        if cur.is_some() && st.disabled & (1 << (f + 8)) != 0 { return false; }
        if cur.is_none() && st.disabled & (1 << (f + 16)) != 0 { return false; }
        if creative && cur.is_none() && held.is_some() { m.equip[k] = held.map(|i| i.with(1)); m.dirty.equip = true; return true; }
        match held {
            None => { m.equip[k] = None; m.dirty.equip = true; self.players[pi].inv[slot] = cur; }
            Some(h) if h.n <= 1 => { m.equip[k] = Some(h); m.dirty.equip = true; self.players[pi].inv[slot] = cur; }
            Some(mut h) => {
                if cur.is_some() { return false; }
                m.equip[k] = Some(h.split(1)); m.dirty.equip = true;
                self.players[pi].inv[slot] = Some(h);
            }
        }
        self.sync(pi);
        true
    }

    /// ArmorItem.dispenseArmor from the dispenser at `c` facing `f`: the first living entity in the cell in front that canTakeItem (an
    /// armour stand: the slot empty and not disabled; a mob: the slot empty and canPickUpLoot) wears one. False: none (the default drop).
    pub fn dispense_armor(&mut self, c: [i32; 3], f: [i32; 3], k: usize, one: &Item) -> bool {
        if !armor_item(&one.id) { return false; }
        let t = [c[0] + f[0], c[1] + f[1], c[2] + f[2]];
        let bb = [t[0] as f64, t[1] as f64, t[2] as f64, t[0] as f64 + 1.0, t[1] as f64 + 1.0, t[2] as f64 + 1.0];
        let es = slot_for(&one.id);
        let list = self.entities_in(bb, None);
        let pick = list.iter().filter(|l| l.alive && l.player.is_none() && !l.spectator).find(|l| {
            let Some(m) = self.ents.get(l.id) else { return false };
            if m.equip[es].is_some() { return false; }
            match self.ents.hang.stands.get(&l.id) { Some(st) => !st.slot_disabled(es), None => m.can_pick_up }
        }).map(|l| l.id);
        let Some(id) = pick else { return false };
        let stand = self.ents.hang.stands.contains_key(&id);
        if let Some(m) = self.ents.get_mut(id) {
            m.equip[es] = Some(one.with(1)); m.dirty.equip = true;
            if !stand { m.drop_chance[es] = 2.0; m.persistent = true; }
        }
        if let Some(v) = self.be(c) { if let Some(x) = v.get_mut(k).and_then(|s| s.as_mut()) { x.n -= 1; if x.n == 0 { v[k] = None; } } }
        true
    }

    /// The armour stand's saved form: Entity.saveWithoutId, LivingEntity.addAdditionalSaveData, ArmorStand's keys (no Mob keys).
    pub fn stand_tag(&self, m: &Mob) -> N {
        let st = self.ents.hang.stands.get(&m.id).cloned().unwrap_or_default();
        let b = |x: bool| N::Byte(x as i8);
        let mut v: Vec<(&str, N)> = vec![("id", N::Str("minecraft:armor_stand".into())), ("Pos", dl(&m.pos)), ("Motion", dl(&m.vel)), ("Rotation", fl(&[m.yaw, m.pitch])),
            ("FallDistance", N::Float(m.fall)), ("Fire", N::Short(m.fire.clamp(i16::MIN as i32, i16::MAX as i32) as i16)), ("Air", N::Short(m.air as i16)),
            ("OnGround", b(m.ground)), ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(m.uuid))];
        if st.no_gravity { v.push(("NoGravity", b(true))); }
        v.extend([("Health", N::Float(m.hp)), ("HurtTime", N::Short(m.hurt_time as i16)), ("HurtByTimestamp", N::Int(m.hurt_by_ts)), ("DeathTime", N::Short(m.death_time as i16)),
            ("AbsorptionAmount", N::Float(m.fx.absorption)), ("attributes", living_only(self.mob_attrs_tag(m)))]);
        if !m.fx.list.is_empty() { v.push(("active_effects", N::List(m.fx.list.iter().map(effect_tag).collect()))); }
        v.push(("FallFlying", b(false)));
        v.push(("Brain", crate::serve::save_brain::brain_tag(None)));
        v.push(("ArmorItems", N::List(m.equip[2..6].iter().map(slot_tag).collect())));
        v.push(("HandItems", N::List(m.equip[0..2].iter().map(slot_tag).collect())));
        v.extend([("Invisible", b(st.invisible)), ("Small", b(st.small())), ("ShowArms", b(st.arms())), ("DisabledSlots", N::Int(st.disabled)), ("NoBasePlate", b(st.flags & NO_BASE_PLATE != 0))]);
        if st.marker() { v.push(("Marker", b(true))); }
        let pose: Vec<(&str, N)> = (0..6).filter(|&i| st.pose[i] != DEFAULT_POSE[i]).map(|i| (POSE_KEYS[i], fl(&st.pose[i]))).collect();
        v.push(("Pose", comp(pose)));
        comp(v)
    }
    /// ArmorStand.readAdditionalSaveData (and Entity.load's NoGravity) of a tag; the box follows the flags.
    pub fn stand_read(&mut self, m: &mut Mob, t: &N) {
        let d = self.d.clone();
        let item = |e: &N| -> Slot { Item::from_nbt(&crate::serve::saved::to_item_nbt(e), &d) };
        let mut st = Stand::default();
        if let Some(l) = t.get("ArmorItems") { for (k, e) in l.list().iter().enumerate().take(4) { m.equip[2 + k] = item(e); } }
        if let Some(l) = t.get("HandItems") { for (k, e) in l.list().iter().enumerate().take(2) { m.equip[k] = item(e); } }
        let flag = |k: &str| t.get(k).map_or(false, |v| v.int() != 0);
        st.invisible = flag("Invisible");
        st.flags = if flag("Small") { SMALL } else { 0 } | if flag("ShowArms") { SHOW_ARMS } else { 0 } | if flag("NoBasePlate") { NO_BASE_PLATE } else { 0 } | if flag("Marker") { MARKER } else { 0 };
        st.disabled = t.get("DisabledSlots").map_or(0, |v| v.int() as i32);
        st.no_gravity = flag("NoGravity");
        if let Some(p) = t.get("Pose") {
            for (i, k) in POSE_KEYS.iter().enumerate() {
                let l = p.get(k).map_or(&[][..], |x| x.list());
                let g = |j: usize| l.get(j).map_or(0.0, |x| match x { N::Float(v) => *v, N::Double(v) => *v as f32, v => v.int() as f32 });
                if !l.is_empty() { st.pose[i] = [g(0), g(1), g(2)]; }
            }
        }
        let (w, h, e) = dims(&st);
        m.w = w; m.h = h; m.eye = e;
        if !m.equip.iter().all(|x| x.is_none()) { m.dirty.equip = true; }
        self.ents.hang.stands.insert(m.id, st);
    }
    /// SummonCommand for an armour stand: loadEntityRecursive (no Pos, Air, Fire in the tag: 0) and moveTo; no finalizeSpawn.
    pub fn summon_stand(&mut self, pos: [f64; 3], tag: &str) -> String {
        let t = if tag.trim().is_empty() { N::Comp(vec![]) } else { match crate::serve::save_ents::snbt(tag) { Some(t) => t, None => return "Unable to summon entity".into() } };
        let rot = t.get("Rotation").map_or(&[][..], |l| l.list());
        let yaw = rot.first().map_or(0.0, |v| match v { N::Float(x) => *x, _ => 0.0 });
        let mut m = self.new_stand(pos, yaw);
        m.fire = t.get("Fire").map_or(0, |v| v.int() as i32); m.air = t.get("Air").map_or(300, |v| v.int() as i32);
        self.stand_read(&mut m, &t);
        let st = self.ents.hang.stands.remove(&m.id).unwrap_or_default();
        self.add_stand(m, st);
        "Summoned new Armor Stand".into()
    }
    /// The entity data of an armour stand (DATA_CLIENT_FLAGS 15, the six poses 16-21) as (index, type, value): what differs from the
    /// defaults at pairing, all of it when it changed.
    pub fn stand_meta(&self, m: &Mob, all: bool) -> Vec<crate::json::J> {
        use crate::json::J;
        let Some(st) = self.ents.hang.stands.get(&m.id) else { return vec![] };
        let mut out = vec![];
        if !all && !st.dirty { return out; }
        if !all || st.flags != 0 { out.push(J::Arr(vec![J::n(15.0), J::st("byte"), J::n(st.flags as f64)])); }
        for i in 0..6 {
            if all && st.pose[i] == DEFAULT_POSE[i] { continue; }
            let p = st.pose[i];
            out.push(J::Arr(vec![J::n((16 + i) as f64), J::st("rotations"), J::o(vec![("pitch", J::n(p[0] as f64)), ("yaw", J::n(p[1] as f64)), ("roll", J::n(p[2] as f64))])]));
        }
        out
    }
    /// The DATA_SHARED_FLAGS invisible bit (5) of an invisible armour stand.
    pub fn stand_shared_flags(&self, id: i32) -> i32 { self.ents.hang.stands.get(&id).map_or(0, |s| if s.invisible { 0x20 } else { 0 }) }
}

/// LivingEntity.createLivingAttributes' attributes only: an item's modifier for another (a sword's attack damage) makes no instance.
fn living_only(t: N) -> N {
    const NOT: [&str; 6] = ["minecraft:generic.attack_damage", "minecraft:generic.attack_speed", "minecraft:generic.follow_range", "minecraft:generic.luck", "minecraft:generic.flying_speed", "minecraft:zombie.spawn_reinforcements"];
    match t { N::List(v) => N::List(v.into_iter().filter(|a| !NOT.contains(&a.get("id").map_or("", |x| x.str()))).collect()), x => x }
}
/// ArmorStand.tickHeadTurn: the body follows the yaw.
pub fn head_turn(m: &mut Mob) { m.body = m.yaw; m.head = m.yaw; }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dt14_stand_slots_and_filter_flags() {
        assert_eq!((slot_for("iron_helmet"), slot_for("diamond_chestplate"), slot_for("elytra"), slot_for("golden_leggings"), slot_for("leather_boots"), slot_for("shield"), slot_for("stick")), (5, 4, 4, 3, 2, 1, 0));
        assert!(armor_item("turtle_helmet") && !armor_item("elytra") && !armor_item("iron_horse_armor"));
        let mut st = Stand::default();
        assert!(st.slot_disabled(0) && st.slot_disabled(1) && !st.slot_disabled(5), "hands need ShowArms");
        st.flags = SHOW_ARMS; st.disabled = 1 << 4;
        assert!(!st.slot_disabled(0) && st.slot_disabled(5));
        assert_eq!(dims(&Stand { flags: SMALL, ..Stand::default() }), (0.25, 0.9875, 0.9875));
    }
}
