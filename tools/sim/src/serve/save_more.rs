//! What unit SV left unsaved, saved and read back as vanilla 1.21.1 (unit M, docs/proposed/fabric-engine/unit-M.md):
//!   AttributeMap.save / load of every attribute the server models, each with its base and permanent modifiers (id, amount, operation),
//!     for every mob and the players (the transient ones, effects', equipment's, sprinting's, are not saved, as vanilla);
//!   the entities EntityStorage holds besides mobs, crystals and items: arrows and tridents (AbstractArrow / Projectile / ThrownTrident),
//!     primed TNT (fuse, block_state), falling blocks (BlockState, Time, DropItem, HurtEntities, FallHurtAmount, FallHurtMax, CancelDrop),
//!     leash knots (BlockAttachedEntity's TileX / Y / Z), boats and chest boats (Type, leash, Items), the minecarts (furnace PushX / PushZ /
//!     Fuel, TNT TNTFuse, hopper Enabled, Items); vehicle and riders as Entity.saveWithoutId's Passengers list (a vehicle with exactly one
//!     player passenger goes with the player: ServerPlayer's RootVehicle {Attach, Entity}), EntityType.loadEntityRecursive (startRiding
//!     forced) on the way back;
//!   the player's experience (XpP, XpLevel, XpTotal, XpSeed, Score) and EnderItems;
//!   the POI records' free tickets of poi/*.mca.
use super::items::{Item, Slot};
use super::mob::attr::{Attr, Attrs, Op};
use super::mob::ride::{VKind, WOODS};
use super::save_ents::{dl, fl, item_tag, items_list};
use super::Server;
use crate::nbt::{comp, uuid as nuuid, N};

/// The attributes the server models (Attrs' fields) by registry id.
pub const ATTR_IDS: [&str; 20] = ["minecraft:generic.max_health", "minecraft:generic.movement_speed", "minecraft:generic.follow_range", "minecraft:generic.attack_damage",
    "minecraft:generic.armor", "minecraft:generic.armor_toughness", "minecraft:generic.knockback_resistance", "minecraft:generic.attack_knockback", "minecraft:generic.step_height",
    "minecraft:generic.gravity", "minecraft:generic.jump_strength", "minecraft:generic.safe_fall_distance", "minecraft:generic.fall_damage_multiplier",
    "minecraft:zombie.spawn_reinforcements", "minecraft:generic.explosion_knockback_resistance", "minecraft:generic.attack_speed", "minecraft:generic.luck",
    "minecraft:generic.max_absorption", "minecraft:generic.flying_speed", "minecraft:generic.oxygen_bonus"];
pub fn attr_at(a: &Attrs, i: usize) -> &Attr {
    match i { 0 => &a.max_health, 1 => &a.speed, 2 => &a.follow, 3 => &a.damage, 4 => &a.armor, 5 => &a.toughness, 6 => &a.kb_res, 7 => &a.attack_kb, 8 => &a.step,
        9 => &a.gravity, 10 => &a.jump, 11 => &a.safe_fall, 12 => &a.fall_mult, 13 => &a.reinforce, 14 => &a.explosion_kb_res, 15 => &a.attack_speed, 16 => &a.luck, 17 => &a.max_absorption, 18 => &a.fly, _ => &a.oxygen }
}
pub fn attr_at_mut(a: &mut Attrs, i: usize) -> &mut Attr {
    match i { 0 => &mut a.max_health, 1 => &mut a.speed, 2 => &mut a.follow, 3 => &mut a.damage, 4 => &mut a.armor, 5 => &mut a.toughness, 6 => &mut a.kb_res, 7 => &mut a.attack_kb, 8 => &mut a.step,
        9 => &mut a.gravity, 10 => &mut a.jump, 11 => &mut a.safe_fall, 12 => &mut a.fall_mult, 13 => &mut a.reinforce, 14 => &mut a.explosion_kb_res, 15 => &mut a.attack_speed, 16 => &mut a.luck, 17 => &mut a.max_absorption, 18 => &mut a.fly, _ => &mut a.oxygen }
}
/// The modifiers the server adds with addPermanentModifier (Mob's and Zombie's spawn bonuses, the zombie leader and reinforcement charges,
/// the shulker's cover); every other one is transient.
pub const PERMANENT: [&str; 6] = ["random_spawn_bonus", "zombie_random_spawn_bonus", "leader_zombie_bonus", "reinforcement_caller_charge", "reinforcement_callee_charge", "covered"];
fn op_name(o: Op) -> &'static str { match o { Op::Add => "add_value", Op::MulBase => "add_multiplied_base", Op::MulTotal => "add_multiplied_total" } }
fn op_of(s: &str) -> Option<Op> { match s { "add_value" => Some(Op::Add), "add_multiplied_base" => Some(Op::MulBase), "add_multiplied_total" => Some(Op::MulTotal), _ => None } }
fn num(n: Option<&N>) -> Option<f64> { match n? { N::Float(x) => Some(*x as f64), N::Double(x) => Some(*x), x => Some(x.int() as f64) } }
fn b(x: bool) -> N { N::Byte(x as i8) }
fn s(x: &str) -> N { N::Str(x.to_string()) }

/// AttributeMap.save: the instances the entity has created (AttributeMap.getInstance, lazily: `made`); an instance whose base differs from
/// `def` or that carries any modifier was necessarily created (setBaseValue and the modifiers go through getInstance); `always` lists
/// the ones written regardless (the player's, a horse's: not ported lazily).
pub fn attrs_tag(a: &Attrs, def: &Attrs, always: &[usize]) -> N {
    let mut out = vec![];
    for i in 0..ATTR_IDS.len() {
        let (x, d) = (attr_at(a, i), attr_at(def, i));
        let mods: Vec<N> = x.mods.iter().filter(|m| PERMANENT.contains(&m.0)).map(|m| comp(vec![("id", s(&crate::anvil_save::ns(m.0))), ("amount", N::Double(m.2)), ("operation", s(op_name(m.1)))])).collect();
        if !always.contains(&i) && !x.made && x.base == d.base && x.mods.is_empty() { continue; }
        let mut v = vec![("id", s(ATTR_IDS[i])), ("base", N::Double(x.base))];
        if !mods.is_empty() { v.push(("modifiers", N::List(mods))); }
        out.push(comp(v));
    }
    N::List(out)
}
/// AttributeMap.load: each known attribute's base and its modifiers (AttributeInstance.load; unknown attributes and modifier ids the
/// server never makes are skipped).
pub fn attrs_read(a: &mut Attrs, t: &N) {
    for e in t.list() {
        let id = e.get("id").map_or("", |x| x.str());
        let Some(i) = ATTR_IDS.iter().position(|x| *x == id || x.trim_start_matches("minecraft:") == id) else { continue };
        let x = attr_at_mut(a, i);
        x.made = true;
        if let Some(v) = num(e.get("base")) { x.base = v; }
        for m in e.get("modifiers").map_or(&[][..], |l| l.list()) {
            let mid = m.get("id").map_or("", |v| v.str()).trim_start_matches("minecraft:");
            let (Some(k), Some(op), Some(v)) = (PERMANENT.iter().find(|p| **p == mid), op_of(m.get("operation").map_or("", |v| v.str())), num(m.get("amount"))) else { continue };
            x.set(k, op, v);
        }
    }
}
/// The entity types saved here.
pub fn modelled(id: &str) -> bool {
    matches!(id.trim_start_matches("minecraft:"), "arrow" | "trident" | "tnt" | "falling_block" | "leash_knot") || VKind::of(id).is_some()
}
/// A UUID for the entities that have none of their own (as the mobs': from the id).
fn uuid_of_id(id: i64, tag: u128) -> u128 { ((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128 | tag }
/// Entity.saveWithoutId's common part.
#[allow(clippy::too_many_arguments)]
fn base(id: &str, pos: [f64; 3], vel: [f64; 3], rot: [f32; 2], fall: f32, fire: i32, ground: bool, uuid: u128) -> N {
    comp(vec![("id", s(id)), ("Pos", dl(&pos)), ("Motion", dl(&vel)), ("Rotation", fl(&rot)), ("FallDistance", N::Float(fall)), ("Fire", N::Short(fire.clamp(-32768, 32767) as i16)),
        ("Air", N::Short(300)), ("OnGround", b(ground)), ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(uuid))])
}
fn list3(n: Option<&N>) -> Option<[f64; 3]> { let l = n?.list(); if l.len() == 3 { Some([num(l.first())?, num(l.get(1))?, num(l.get(2))?]) } else { None } }
fn uuid_read(n: Option<&N>) -> Option<u128> { match n? { N::Ints(v) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None } }

impl Server {
    /// NbtUtils.readBlockState.
    fn state_read(&self, c: &N) -> u16 {
        let name = c.get("Name").map_or("", |n| n.str()).trim_start_matches("minecraft:").to_string();
        let props: Vec<(String, String)> = match c.get("Properties") { Some(N::Comp(v)) => v.iter().map(|(k, x)| (k.clone(), x.str().to_string())).collect(), _ => vec![] };
        self.d.state_of(&name, &props).unwrap_or_else(|| self.d.bid(&name))
    }
    /// A mob's attributes: the instances it has created (a horse's max health, speed and jump always: AbstractHorse.randomizeAttributes
    /// and setOffspringAttributes are not tracked lazily).
    pub fn mob_attrs_tag(&self, m: &super::mob::Mob) -> N {
        // the horses' instances are made where vanilla calls getAttribute (randomizeAttributes, setOffspringAttribute: mob/horse; unit W9)
        attrs_tag(&m.a, &m.kind.attrs(), &[])
    }

    // ---- the entities ----
    /// Entity.saveAsPassenger of any entity the server saves by id (a mob or a vehicle), with its Passengers (players left out).
    pub fn ent_tree_tag(&self, id: i32, depth: u32) -> Option<N> {
        let mut t = if let Some(m) = self.ents.get(id) { self.mob_tag(m) } else if let Some(v) = self.vehicle(id) { self.vehicle_tag(v) } else { return None };
        if depth < 16 {
            let ps: Vec<N> = self.passengers_of(id).into_iter().filter_map(|p| self.ent_tree_tag(p, depth + 1)).collect();
            if !ps.is_empty() { t.put("Passengers", N::List(ps)); }
        }
        Some(t)
    }
    /// Boat / ChestBoat / the minecarts' addAdditionalSaveData.
    pub fn vehicle_tag(&self, v: &super::mob::ride::Vehicle) -> N {
        let mut t = base(&crate::anvil_save::ns(v.kind.name()), v.pos, v.vel, [v.yaw, v.pitch], v.fall, v.fire, v.ground, v.uuid);
        if v.kind.boat() {
            if let Some(h) = v.leash.as_ref().and_then(|d| d.holder.or(None)) {
                let e = if let Some(k) = self.ents.leash.knots.iter().find(|k| k.id == h) { Some(N::Ints(k.pos.to_vec())) } else { self.uuid_of(h).map(|u| comp(vec![("UUID", nuuid(u))])) };
                if let Some(e) = e { t.put("leash", e); }
            } else if let Some(d) = v.leash.as_ref().and_then(|d| d.delayed) {
                t.put("leash", match d { super::mob::leash::Delayed::Uuid(u) => comp(vec![("UUID", nuuid(u))]), super::mob::leash::Delayed::Pos(p) => N::Ints(p.to_vec()) });
            }
            t.put("Type", s(WOODS.get(v.wood as usize).copied().unwrap_or("oak")));
        }
        match v.kind {
            VKind::FurnaceMinecart => { t.put("PushX", N::Double(v.push[0])); t.put("PushZ", N::Double(v.push[1])); t.put("Fuel", N::Short(v.fuel.clamp(0, 32767) as i16)); }
            VKind::TntMinecart => t.put("TNTFuse", N::Int(v.fuse)),
            VKind::HopperMinecart => t.put("Enabled", b(v.enabled)),
            _ => {}
        }
        if v.kind.size() > 0 { let items: Vec<Slot> = self.bes.get(&super::mob::ride::vcell(v.id)).cloned().unwrap_or_default(); t.put("Items", items_list(&items)); }
        self.w9_cart_tag(v.id, &mut t);
        t
    }
    /// AbstractArrow / ThrownTrident with Projectile's Owner, LeftOwner, HasBeenShot.
    pub fn arrow_tag(&self, a: &super::mob::arrow::Arrow) -> N {
        let mut t = base(if a.trident { "minecraft:trident" } else { "minecraft:arrow" }, a.pos, a.vel, [a.yaw, a.pitch], 0.0, a.fire, false, uuid_of_id(a.id as i64, 0xA));
        if let Some(u) = a.owner.and_then(|o| self.uuid_of(o)).or_else(|| self.keys.owners.get(&a.id).copied()) { t.put("Owner", nuuid(u)); }
        if a.left_owner { t.put("LeftOwner", b(true)); }
        t.put("HasBeenShot", b(self.ents.u15.shot.contains(&a.id)));
        t.put("life", N::Short(a.life as i16));
        if let Some(st) = a.last_state { t.put("inBlockState", crate::anvil_save::state_tag(&self.d, st)); }
        t.put("shake", N::Byte(a.shake as i8)); t.put("inGround", b(a.in_ground));
        // a mob's projectile: Pickup.DISALLOWED
        t.put("pickup", N::Byte(0)); t.put("damage", N::Double(a.damage)); t.put("crit", b(false)); t.put("PierceLevel", N::Byte(0));
        self.arrow_pickup_tag(a.id, &mut t);
        t.put("SoundEvent", s(if a.trident { "minecraft:item.trident.hit_ground" } else { "minecraft:entity.arrow.hit" }));
        t.put("item", item_tag(&self.arrow_item(a)));                            // getPickupItemStackOrigin (save_keys.rs)
        if let Some(w) = self.keys.weapons.get(&a.id) { t.put("weapon", item_tag(w)); }
        if a.trident { t.put("DealtDamage", b(a.dealt)); }
        t
    }
    /// PrimedTnt.addAdditionalSaveData.
    pub fn tnt_tag(&self, x: &super::mob::boom::Tnt) -> N {
        let mut t = base("minecraft:tnt", x.pos, x.vel, [0.0, 0.0], x.fall, -1, x.ground, uuid_of_id(x.id as i64, 0xB));
        t.put("fuse", N::Short(x.fuse as i16));
        t.put("block_state", crate::anvil_save::state_tag(&self.d, self.d.bid("tnt")));
        t
    }
    /// FallingBlockEntity.addAdditionalSaveData.
    pub fn falling_tag(&self, e: &crate::gravity::FallingEnt) -> N {
        let mut t = base("minecraft:falling_block", e.pos, e.vel, [0.0, 0.0], e.fall, -1, e.ground, uuid_of_id(e.id as i64, 0xC));
        let (hurts, (amount, max)) = match e.hurt() { Some(h) => (true, h), None => (false, (0.0, 40)) };
        t.put("BlockState", crate::anvil_save::state_tag(&self.d, e.state)); t.put("Time", N::Int(e.time)); t.put("DropItem", b(e.drop)); t.put("HurtEntities", b(hurts));
        t.put("FallHurtAmount", N::Float(amount)); t.put("FallHurtMax", N::Int(max)); t.put("CancelDrop", b(e.cancel));
        t
    }
    /// LeashFenceKnotEntity (BlockAttachedEntity.addAdditionalSaveData).
    pub fn knot_tag(&self, k: &super::mob::leash::Knot) -> N {
        let mut t = base("minecraft:leash_knot", k.at(), [0.0; 3], [0.0, 0.0], 0.0, -1, false, uuid_of_id(k.id as i64, 0xD));
        t.put("TileX", N::Int(k.pos[0])); t.put("TileY", N::Int(k.pos[1])); t.put("TileZ", N::Int(k.pos[2]));
        t
    }
    /// The entities a level writes besides the crystals and items, by chunk: the mobs and vehicles that ride nothing (Entity.shouldBeSaved:
    /// not a passenger, not a vehicle with exactly one player passenger) with their riders, the arrows, primed TNT, falling blocks, knots.
    pub fn more_entity_tags(&self) -> Vec<((i32, i32), N)> {
        let ch = |p: [f64; 3]| ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4);
        let mut out = vec![];
        let roots: Vec<(i32, [f64; 3])> = self.ents.live().map(|m| (m.id, m.pos)).chain(self.ents.ride.vehicles.iter().flatten().filter(|v| !v.removed).map(|v| (v.id, v.pos))).collect();
        for (id, pos) in roots {
            if self.vehicle_id(id).is_some() { continue; }
            let ps = self.passengers_of(id);
            if ps.len() == 1 && self.players.iter().any(|p| p.eid == ps[0]) { continue; }
            if let Some(t) = self.ent_tree_tag(id, 0) { out.push((ch(pos), t)); }
        }
        for a in self.ents.arrows.iter().filter(|a| !a.removed) { out.push((ch(a.pos), self.arrow_tag(a))); }
        for x in self.ents.tnt.iter().filter(|t| !t.removed) { out.push((ch(x.pos), self.tnt_tag(x))); }
        for e in self.s.rt.falling.iter().filter(|e| !e.gone) { out.push((ch(e.pos), self.falling_tag(e))); }
        for k in self.ents.leash.knots.iter().filter(|k| !k.removed) { out.push((ch(k.at()), self.knot_tag(k))); }
        for x in self.ents.ill.snowballs.iter().filter(|x| !x.removed) { out.push((ch(x.pos), self.snowball_tag(x))); }   // serve/dispense.rs
        for b in self.ents.neth.balls.iter().filter(|b| !b.removed) { out.push((ch(b.pos), self.ball_tag(b))); }          // serve/dt10.rs
        for o in self.ents.thrown.orbs.iter().filter(|o| !o.removed) { out.push((ch(o.pos), self.orb_tag(o))); }          // serve/dt10.rs
        for p in self.ents.thrown.potions.iter().filter(|p| !p.removed) { out.push((ch(p.pos), self.potion_tag(p))); }  // mob/thrown.rs (unit deaths)
        out.extend(self.hang_tags());                                                                                  // serve/hanging.rs
        out
    }
    /// ServerPlayer's RootVehicle: the vehicle tree the player rides (Attach: its direct vehicle), None when it rides nothing.
    pub fn root_vehicle_tag(&self, eid: i32) -> Option<N> {
        let v = self.vehicle_id(eid)?;
        let root = self.root_vehicle(eid);
        let ent = self.ent_tree_tag(root, 0)?;
        Some(comp(vec![("Attach", nuuid(self.uuid_of(v)?)), ("Entity", ent)]))
    }

    /// EntityType.loadEntityRecursive for the types of this file: Some(the new id or None when skipped), None for other types.
    pub fn load_more_entity(&mut self, t: &N) -> Option<Option<i32>> {
        let idn = t.get("id")?.str().to_string();
        if super::hanging::HK::of(&idn).is_some() { return Some(self.hang_load(t, None)); }   // unit DT14
        if !modelled(&idn) { return None; }
        let Some(pos) = list3(t.get("Pos")).filter(|p| p.iter().all(|v| v.is_finite())) else { return Some(None) };
        let vel = list3(t.get("Motion")).map_or([0.0; 3], |v| v.map(|x| if x.abs() > 10.0 { 0.0 } else { x }));
        let rot = t.get("Rotation").map_or(&[][..], |l| l.list());
        let (yaw, pitch) = (num(rot.first()).unwrap_or(0.0) as f32, num(rot.get(1)).unwrap_or(0.0) as f32);
        let int = |k: &str, d: i64| t.get(k).map_or(d, |v| v.int());
        let ground = int("OnGround", 0) != 0;
        let fall = num(t.get("FallDistance")).unwrap_or(0.0) as f32;
        let fire = int("Fire", -1) as i32;
        let name = idn.trim_start_matches("minecraft:").to_string();
        let id = match name.as_str() {
            "arrow" | "trident" => {
                let id = self.alloc_eid();
                let rng = self.ents.rng();
                let owner = uuid_read(t.get("Owner")).and_then(|u| self.entity_by_uuid(u));
                let last_state = t.get("inBlockState").map(|c| self.state_read(c));
                let a = super::mob::arrow::Arrow { id, pos, vel, yaw, pitch, yaw_o: yaw, pitch_o: pitch, owner, left_owner: int("LeftOwner", 0) != 0,
                    damage: num(t.get("damage")).unwrap_or(2.0), in_ground: int("inGround", 0) != 0, last_state, life: int("life", 0) as i32, shake: int("shake", 0) as i32,
                    removed: false, rng, in_water: false, first: false, fire, hit_ground_sent: false, fx: vec![], trident: name == "trident", dealt: int("DealtDamage", 0) != 0 };
                if int("HasBeenShot", 0) != 0 { self.ents.u15.shot.insert(id); }
                self.ents.arrows.push(a);
                self.ents.order.push(super::mob::Ent::Arrow(id));
                self.ents.ev.push(super::mob::track::Ev::SpawnArrow(id));
                self.arrow_loaded(id, t);                                      // pickup, item, effects, a later owner (save_keys.rs)
                id
            }
            "tnt" => {
                let id = self.alloc_eid();
                let rng = self.ents.rng();
                self.ents.tnt.push(super::mob::boom::Tnt { id, pos, vel, fuse: int("fuse", 80) as i32, ground, removed: false, owner: None, rng, first: false, in_water: false, sent: false, fall: 0.0 });
                self.ents.order.push(super::mob::Ent::Tnt(id));
                self.ents.ev.push(super::mob::track::Ev::SpawnTnt(id));
                id
            }
            "falling_block" => {
                let st = t.get("BlockState").map_or(self.d.bid("sand"), |c| self.state_read(c));
                if self.d.block(st).name == "air" { return Some(None); }
                let hurt = if int("HurtEntities", 0) != 0 { Some((num(t.get("FallHurtAmount")).unwrap_or(0.0) as f32, int("FallHurtMax", 40) as i32)) } else { None };
                crate::gravity::FallingEnt::saved(&mut self.s, st, pos, vel, ground, int("Time", 0) as i32, fall, int("DropItem", 1) != 0, int("CancelDrop", 0) != 0, hurt);
                return Some(None);
            }
            "leash_knot" => {
                let c = [int("TileX", pos[0].floor() as i64) as i32, int("TileY", pos[1].floor() as i64) as i32, int("TileZ", pos[2].floor() as i64) as i32];
                self.knot_at(c)
            }
            _ => {
                let Some(k) = VKind::of(&name) else { return Some(None) };
                let wood = t.get("Type").and_then(|w| WOODS.iter().position(|x| *x == w.str())).unwrap_or(0) as u8;
                let id = self.add_vehicle(k, wood, pos, yaw);
                let d = self.d.clone();
                if let Some(v) = self.vehicle_mut(id) {
                    v.vel = vel; v.pitch = pitch; v.ground = ground; v.fall = fall; v.fire = fire;
                    if let Some(u) = uuid_read(t.get("UUID")) { v.uuid = u; }
                    if k.boat() { v.leash = super::mob::leash::read(t).map(Box::new); }
                    match k {
                        VKind::FurnaceMinecart => { v.push = [num(t.get("PushX")).unwrap_or(0.0), num(t.get("PushZ")).unwrap_or(0.0)]; v.fuel = int("Fuel", 0) as i32; }
                        VKind::TntMinecart => v.fuse = int("TNTFuse", -1) as i32,
                        VKind::HopperMinecart => v.enabled = int("Enabled", 1) != 0,
                        _ => {}
                    }
                }
                if k.size() > 0 {
                    let mut slots: Vec<Slot> = vec![None; k.size()];
                    for e in t.get("Items").map_or(&[][..], |l| l.list()) {
                        let sl = e.get("Slot").map_or(-1, |v| v.int() & 255) as usize;
                        if sl < slots.len() { slots[sl] = Item::from_nbt(&super::saved::to_item_nbt(e), &d); }
                    }
                    self.bes.insert(super::mob::ride::vcell(id), slots);
                }
                id
            }
        };
        self.load_passengers(id, t);
        Some(Some(id))
    }
    /// loadEntityRecursive's Passengers: each loaded and riding the vehicle (startRiding forced).
    pub fn load_passengers(&mut self, id: i32, t: &N) {
        for p in t.get("Passengers").map_or(&[][..], |l| l.list()).to_vec() {
            if let Some(r) = self.load_entity(&p) { self.start_riding(r, id, true); }
        }
    }
    /// PlayerList.placeNewPlayer's RootVehicle: the vehicle tree loaded and the player riding the one named by Attach.
    pub fn load_root_vehicle(&mut self, pi: usize, t: &N) {
        let (Some(e), Some(att)) = (t.get("Entity"), uuid_read(t.get("Attach"))) else { return };
        if self.load_entity(e).is_none() { return; }
        let eid = self.players[pi].eid;
        if let Some(v) = self.entity_by_uuid(att) { self.start_riding(eid, v, true); }
    }

    // ---- the player ----
    /// The player's experience, ender chest and attributes, added to its saved tag.
    pub fn player_more(&self, p: &super::players::Player, t: &mut N) {
        let x = self.ents.thrown.xp.get(&p.eid).cloned().unwrap_or_default();
        t.put("XpP", N::Float(x.progress)); t.put("XpLevel", N::Int(x.level)); t.put("XpTotal", N::Int(x.total)); t.put("XpSeed", N::Int(p.xp_seed)); t.put("Score", N::Int(x.score));
        t.put("EnderItems", items_list(&p.ender));
        t.put("attributes", attrs_tag(&p.attrs, &Attrs::player(), &[0]));
        if let Some(r) = self.root_vehicle_tag(p.eid) { t.put("RootVehicle", r); }
    }
    /// The inverse of `player_more` (before the health is read).
    pub fn load_player_more(&mut self, pi: usize, t: &N) {
        let d = self.d.clone();
        let eid = self.players[pi].eid;
        let x = self.ents.thrown.xp.entry(eid).or_default();
        if let Some(v) = num(t.get("XpP")) { x.progress = v as f32; }
        if let Some(v) = t.get("XpLevel") { x.level = v.int() as i32; }
        if let Some(v) = t.get("XpTotal") { x.total = v.int() as i32; }
        if let Some(v) = t.get("Score") { x.score = v.int() as i32; }
        let p = &mut self.players[pi];
        if let Some(v) = t.get("XpSeed") { p.xp_seed = v.int() as i32; }
        p.ender = vec![None; 27];
        for e in t.get("EnderItems").map_or(&[][..], |l| l.list()) {
            let sl = e.get("Slot").map_or(-1, |v| v.int() & 255) as usize;
            if sl < 27 { p.ender[sl] = Item::from_nbt(&super::saved::to_item_nbt(e), &d); }
        }
        if let Some(a) = t.get("attributes") { attrs_read(&mut p.attrs, a); }
    }

    // ---- POI ----
    /// SectionStorage's read of poi/*.mca for the loaded chunks of the level in `dir`: each stored record's free tickets.
    pub fn load_poi_tickets(&mut self, dir: &str) { let l = self.s.tile.loaded(); self.load_poi_tickets_of(dir, &l); }
    /// The free tickets of the chunks `list` (unit W10: also a chunk that came into the level later).
    pub fn load_poi_tickets_of(&mut self, dir: &str, list: &[(i32, i32)]) {
        let mut regs: std::collections::HashMap<(i32, i32), Option<crate::anvil::Region>> = std::collections::HashMap::new();
        for &(cx, cz) in list {
            let reg = regs.entry((cx.div_euclid(32), cz.div_euclid(32))).or_insert_with(|| crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, cx.div_euclid(32), cz.div_euclid(32))).ok());
            let Some(reg) = reg.as_mut() else { continue };
            let Ok(Some(root)) = reg.chunk_nbt(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize) else { continue };
            let Some(N::Comp(secs)) = root.get("Sections") else { continue };
            for (_, sec) in secs {
                for r in sec.get("Records").map_or(&[][..], |l| l.list()) {
                    let (Some(N::Ints(p)), Some(ty), Some(n)) = (r.get("pos"), r.get("type"), r.get("free_tickets")) else { continue };
                    if p.len() != 3 { continue; }
                    self.s.rt.poi.set_free_tickets([p[0], p[1], p[2]], ty.str(), n.int() as i32);
                }
            }
        }
    }
}
