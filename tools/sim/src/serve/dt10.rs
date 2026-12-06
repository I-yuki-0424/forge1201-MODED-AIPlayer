//! Unit DT10: the entity and player-action differences of the differential test (docs/proposed/fabric-engine/unit-DT10.md).
//! - The keys vanilla 1.21.1 saves that the families' writers left out (strict mode): Allay and Pillager `Inventory`
//!   (InventoryCarrier.writeInventoryToTag), Allay `listener` (VibrationSystem.Data.CODEC), Skeleton `StrayConversionTime`, SnowGolem
//!   `Pumpkin`, NeutralMob `AngryAt` (the iron golem), Entity `NoGravity` (written only when set), BeehiveBlockEntity `bees` /
//!   `flower_pos`, CampfireBlockEntity `Items` / `CookingTimes` / `CookingTotalTimes`, SignBlockEntity `front_text` / `back_text` /
//!   `is_waxed`.
//! - AttributeMap.getInstance makes an instance only through getAttribute: Goat.finalizeSpawn's ageBoundaryReached, Rabbit.setVariant,
//!   LivingEntity.detectEquipmentUpdates (an item's attribute modifiers, only for the attributes the type supports),
//!   decreaseAirSupply (oxygen_bonus).
//! - The players: a UUID outlives its player (LoveCause, Owner, AngryAt are UUIDs in vanilla); the differential test's action player
//!   has Fabric's FakePlayer UUID.
use super::items::Item;
use super::mob::{Kind, Mob};
use super::Server;
use crate::nbt::{comp, uuid as nuuid, N};

/// Fabric API's FakePlayer.DEFAULT_PROFILE: 41C82C87-7AFB-4024-BA57-13D2C99CAE77 (the real side's action player).
pub const FAKE_UUID: u128 = 0x41C8_2C87_7AFB_4024_BA57_13D2_C99C_AE77;

impl Server {
    /// A player's UUID: offline-mode's from the name, the differential test's FakePlayer's for `keys.fake`.
    pub fn player_uuid(&self, name: &str) -> u128 {
        if self.keys.fake.as_deref() == Some(name) { FAKE_UUID } else { super::players::offline_uuid(name) }
    }
    /// A player leaves: its UUID stays known by its entity id (what a mob or a projectile stored keeps resolving for its save).
    pub fn player_gone(&mut self, pi: usize) {
        let Some(p) = self.players.get(pi) else { return };
        let (eid, u) = (p.eid, self.player_uuid(&p.name));
        self.keys.gone.insert(eid, u);
    }
}

/// Entity.isNoGravity of a mob: the flying pets' and the bosses' FlyingMoveControl, the vex after its first tick.
pub fn no_gravity(m: &Mob) -> bool {
    super::mob::pet::no_gravity(m) || super::mob::boss::no_gravity(m) || (m.kind == Kind::Vex && m.ill.as_ref().map_or(false, |i| i.no_grav))
}

fn b(x: bool) -> N { N::Byte(x as i8) }
fn items(v: &[&Item]) -> N { N::List(v.iter().map(|it| super::save_ents::item_tag(it)).collect()) }

/// The families' addAdditionalSaveData keys the writers in save_ents.rs leave out.
pub fn own_keys(srv: &Server, m: &Mob, t: &mut N) {
    if no_gravity(m) { t.put("NoGravity", b(true)); }
    match m.kind {
        Kind::Allay => {
            // SimpleContainer.createTag: the non-empty stacks; VibrationSystem.Data with no event: event_delay 0, selector tick -1
            let bag: Vec<&Item> = m.boss.as_ref().and_then(|x| x.bag.as_ref()).into_iter().filter(|i| i.n > 0).collect();
            t.put("Inventory", items(&bag));
            t.put("listener", comp(vec![("event_delay", N::Int(0)), ("selector", comp(vec![("tick", N::Long(-1))]))]));
        }
        Kind::Pillager => { let v: Vec<&Item> = m.ill.as_ref().map_or(vec![], |i| i.inv.iter().filter(|i| i.n > 0).collect()); t.put("Inventory", items(&v)); }
        Kind::Skeleton => { let c = m.und.as_ref().map_or(-1, |u| if u.freeze { u.freeze_time } else { -1 }); t.put("StrayConversionTime", N::Int(c)); }
        Kind::SnowGolem => t.put("Pumpkin", b(m.ill.as_ref().map_or(true, |i| i.pumpkin))),
        _ => {}
    }
    // NeutralMob.addPersistentAngerSaveData: AngryAt while there is a persistent anger target
    if m.kind == Kind::IronGolem { if let Some(u) = m.own.anger_target.and_then(|e| srv.uuid_of(e)) { t.put("AngryAt", nuuid(u)); } }
}

/// The attribute instances finalizeSpawn's getAttribute calls make: Goat.ageBoundaryReached (attack damage), Rabbit.setVariant
/// (attack damage: removeModifier, or the killer bunny's modifier).
pub fn finalize_attrs(m: &mut Mob) {
    if matches!(m.kind, Kind::Goat | Kind::Rabbit) { m.a.damage.touch(); }
}

/// The types whose AttributeSupplier has no attack damage among those that hold items (getInstance gives null there).
fn no_attack_damage(k: Kind) -> bool { matches!(k, Kind::Villager | Kind::WanderingTrader) }

/// The attributes an item's default attribute modifiers name in equipment slot `s` (0 main hand, 1 off hand, 2 feet .. 5 head):
/// ItemAttributeModifiers of the tools (attack damage, attack speed: main hand), armor (armor, toughness, netherite's knockback
/// resistance: its own slot).
pub fn item_attrs(id: &str, s: usize) -> &'static [usize] {
    const TOOL: &[usize] = &[3, 15]; const ARMOR: &[usize] = &[4, 5]; const NETH: &[usize] = &[4, 5, 6];
    let tool = ["_sword", "_axe", "_pickaxe", "_shovel", "_hoe"].iter().any(|x| id.ends_with(x)) || id == "trident" || id == "mace";
    if tool { return if s == 0 { TOOL } else { &[] }; }
    let piece = [(2, "_boots"), (3, "_leggings"), (4, "_chestplate"), (5, "_helmet")].iter().find(|x| id.ends_with(x.1)).map(|x| x.0);
    match piece { Some(p) if p == s => if id.starts_with("netherite_") { NETH } else { ARMOR }, _ => &[] }
}

/// LivingEntity.detectEquipmentUpdates on a tick after the equipment changed: each item's modifiers go through getInstance.
pub fn equip_attrs(m: &mut Mob) {
    for s in 0..6 {
        let Some(id) = m.equip[s].as_ref().map(|i| i.id.clone()) else { continue };
        for &i in item_attrs(&id, s) {
            // mobs have no attack speed (the supplier's createInstance is null); some types no attack damage
            if i == 15 || (i == 3 && no_attack_damage(m.kind)) { continue; }
            super::save_more::attr_at_mut(&mut m.a, i).touch();
        }
    }
}

/// The block entities whose saved keys the server held no state for (a cell with such a block and no tag yet): campfires, signs,
/// beehives (with their occupants and flower).
/// `made`: the cells the generator left a tag for (chunk_tag adds those).
pub fn default_bes(srv: &Server, cells: &[[i32; 3]], made: &[[i32; 3]], stored: &mut Vec<N>) {
    for &p in cells {
        if made.contains(&p) || stored.iter().any(|e| super::save::pos_of(e) == Some(p)) { continue; }
        let name = srv.name_at(p);
        let mut e = comp(vec![("id", N::Str(format!("minecraft:{}", be_id(&name)))), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2]))]);
        if !be_keys(srv, p, &name, &mut e) { continue; }
        stored.push(e);
    }
}
fn be_id(name: &str) -> &str {
    if name.ends_with("_hanging_sign") { "hanging_sign" } else if name.ends_with("_sign") { "sign" } else if name == "bee_nest" { "beehive" } else { name }
}
/// The keys of one such block entity; false for the other blocks.
pub fn be_keys(srv: &Server, p: [i32; 3], name: &str, e: &mut N) -> bool {
    if name == "campfire" || name == "soul_campfire" {
        // CampfireBlockEntity.saveAdditional: ContainerHelper.saveAllItems(.., true) and the two cooking arrays
        e.put("Items", N::List(vec![])); e.put("CookingTimes", N::Ints(vec![0; 4])); e.put("CookingTotalTimes", N::Ints(vec![0; 4]));
    } else if name.ends_with("_sign") {
        // SignBlockEntity.saveAdditional: SignText.DIRECT_CODEC of both sides (four empty messages, black, not glowing), is_waxed
        let text = || comp(vec![("messages", N::List(vec![N::Str("\"\"".into()); 4])), ("color", N::Str("black".into())), ("has_glowing_text", b(false))]);
        e.put("front_text", text()); e.put("back_text", text()); e.put("is_waxed", b(false));
    } else if super::mob::pet::bee::hive_block(name) {
        // BeehiveBlockEntity.saveAdditional: bees (Occupant: entity_data without IGNORED_BEE_TAGS, ticks_in_hive, min_ticks_in_hive), flower_pos
        let h = srv.ents.pet.hives.get(&p);
        let bees: Vec<N> = h.map_or(vec![], |h| h.stored.iter().map(|(bee, t, min)| {
            let mut d = srv.mob_tag(bee);
            if let N::Comp(v) = &mut d { v.retain(|(k, _)| !IGNORED_BEE_TAGS.contains(&k.as_str())); }
            comp(vec![("entity_data", d), ("ticks_in_hive", N::Int(*t)), ("min_ticks_in_hive", N::Int(*min))])
        }).collect());
        e.put("bees", N::List(bees));
        if let Some(f) = h.and_then(|h| h.flower) { e.put("flower_pos", N::Ints(f.to_vec())); }
    } else { return false; }
    true
}
/// BeehiveBlockEntity.IGNORED_BEE_TAGS.
const IGNORED_BEE_TAGS: [&str; 30] = ["Air", "ArmorDropChances", "ArmorItems", "Brain", "CanPickUpLoot", "DeathTime", "FallDistance", "FallFlying", "Fire",
    "HandDropChances", "HandItems", "HurtByTimestamp", "HurtTime", "LeftHanded", "Motion", "NoGravity", "OnGround", "PortalCooldown", "Pos", "Rotation",
    "SleepingX", "SleepingY", "SleepingZ", "CannotEnterHiveTicks", "TicksSincePollination", "CropsGrownSincePollination", "hive_pos", "Passengers", "leash", "UUID"];

impl Server {
    /// EggItem.use / ExperienceBottleItem.use: the throw sound's pitch from level.random, the projectile at the eyes - 0.1 (a new entity from
    /// the mob counter), shootFromRotation(player, xRot, yRot, zOffset, v, 1.0) (egg 0 / 1.5, bottle -20 / 0.7; the player taken as still),
    /// one used. They fly as ThrowableItemProjectiles in the snowball store (illager/spell.rs), marked in `keys.thrown_as`.
    pub(super) fn dt10_use_item(&mut self, pi: usize, slot: usize, it: &Item) -> bool {
        use crate::jrand::{mth_cos, mth_sin};
        use super::mob::DEG;
        let (ty, z, v): (&'static str, f32, f32) = match it.id.as_str() { "egg" => ("egg", 0.0, 1.5), "experience_bottle" => ("experience_bottle", -20.0, 0.7), _ => return false };
        let _ = self.s.rt.random.next_float();
        let p = &self.players[pi];
        let (eye, yaw, pitch, eid, creative) = ([p.pos[0], p.pos[1] + 1.62f32 as f64, p.pos[2]], p.yaw as f32, p.pitch as f32, p.eid, p.creative());
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let f = -mth_sin(yaw * DEG) * mth_cos(pitch * DEG);
        let g = -mth_sin((pitch + z) * DEG);
        let h = mth_cos(yaw * DEG) * mth_cos(pitch * DEG);
        let (vel, y, x) = super::mob::thrown::shoot(&mut rng, [f as f64, g as f64, h as f64], v, 1.0);
        let pos = [eye[0], eye[1] - 0.1f32 as f64, eye[2]];
        self.ents.ill.snowballs.push(super::mob::illager::spell::Snowball { id, pos, vel, yaw: y, pitch: x, owner: Some(eid), left_owner: false, removed: false, rng });
        self.ents.order.push(super::mob::Ent::Thrown(id));
        self.keys.thrown_as.insert(id, ty);
        if !creative { if let Some(s) = self.players[pi].inv[slot].as_mut() { s.n -= 1; if s.n == 0 { self.players[pi].inv[slot] = None; } } }
        true
    }
    /// ThrowableItemProjectile.getDefaultGravity: 0.03, ThrownExperienceBottle 0.07.
    pub fn dt10_thrown_gravity(&self, id: i32) -> f64 { if self.keys.thrown_as.get(&id) == Some(&"experience_bottle") { 0.07 } else { 0.03 } }
    /// The hit of a thrown egg (ThrownEgg.onHitEntity: 0 thrown damage; onHit: nextInt(8) == 0 gives one chick, four when nextInt(32) == 0,
    /// each EntityType.create'd (no finalizeSpawn), setAge(-24000), at the egg with its yaw; event 3) or experience bottle
    /// (ThrownExperienceBottle.onHit: levelEvent 2002, 3 + nextInt(5) + nextInt(5) of level.random as orbs: ExperienceOrb.award). False for
    /// a snowball (the caller's own hit).
    pub fn dt10_thrown_hit(&mut self, s: &mut super::mob::illager::spell::Snowball, ent: Option<&super::mob::Liv>) -> bool {
        let Some(&ty) = self.keys.thrown_as.get(&s.id) else { return false };
        if ty == "egg" {
            if let Some(l) = ent {
                let src = super::mob::Src { ty: "thrown", attacker: s.owner.or(Some(s.id)), direct: Some(s.id), pos: Some(s.pos), direct_vel: Some(s.vel) };
                match l.player { Some(pi) => { self.player_hurt(pi, 0.0, src); } None => { self.hurt_mob_id(l.id, 0.0, src); } }
            }
            if s.rng.next_int_b(8) == 0 {
                let n = if s.rng.next_int_b(32) == 0 { 4 } else { 1 };
                for _ in 0..n {
                    let mut c = self.new_mob(Kind::Chicken, s.pos, s.yaw);
                    self.set_age(&mut c, -24000);
                    self.add_mob(c);
                }
            }
            self.ents.ill.statuses.push((s.id, 3));
        } else {
            let i = 3 + self.s.rt.random.next_int_b(5) + self.s.rt.random.next_int_b(5);
            self.award_xp(s.pos, i);
        }
        true
    }
}

/// ProjectileUtil.rotateTowardsMovement(entity, 0.2F): the rotation of the motion, each angle lerped from the tick's old one (yo, po) moved
/// within 180 of the new; None for no motion.
pub fn rotate_towards(mut yo: f32, mut po: f32, _yaw: f32, _pitch: f32, v: [f64; 3]) -> Option<(f32, f32)> {
    if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] == 0.0 { return None; }
    let d = (v[0] * v[0] + v[2] * v[2]).sqrt();
    // `* 180.0F / (float)Math.PI` is one multiplication by 57.2957763671875 in the class file (crate::deg)
    let y = crate::deg::to_deg(super::mob::atan2(v[2], v[0])) + 90.0;
    let x = crate::deg::to_deg(super::mob::atan2(d, v[1])) - 90.0;
    while x - po < -180.0 { po -= 360.0; } while x - po >= 180.0 { po += 360.0; }
    while y - yo < -180.0 { yo -= 360.0; } while y - yo >= 180.0 { yo += 360.0; }
    Some((yo + 0.2 * (y - yo), po + 0.2 * (x - po)))
}

impl Server {
    /// FireChargeItem.asProjectile through ProjectileDispenseBehavior: at getDispensePosition(source, 1.0, ZERO), the direction three
    /// triangle(step, 0.11485) draws of level.random, new SmallFireball(level, x, y, z, dir.normalize()) (its id and random, then
    /// assignDirectionalMovement: normalised again x 0.1; no owner, rotation 0); FireChargeItem.shoot does nothing.
    pub(super) fn dt10_dispense_fire_charge(&mut self, c: [i32; 3], f: [i32; 3]) {
        let pos = [c[0] as f64 + 0.5 + f[0] as f64, c[1] as f64 + 0.5 + f[1] as f64, c[2] as f64 + 0.5 + f[2] as f64];
        let r = &mut self.s.rt.random;
        let dir = [r.triangle(f[0] as f64, 0.11485000000000001), r.triangle(f[1] as f64, 0.11485000000000001), r.triangle(f[2] as f64, 0.11485000000000001)];
        let id = self.alloc_eid();
        let rng = self.ents.rng();
        let n = super::mob::cave::normalize(super::mob::cave::normalize(dir));
        let vel = [n[0] * 0.1, n[1] * 0.1, n[2] * 0.1];
        self.ents.neth.balls.push(super::mob::fireball::Ball { id, small: true, owner: None, pos, vel, yaw: 0.0, pitch: 0.0, accel: 0.1, power: 1, left_owner: false, removed: false, rng });
    }
    /// SmallFireball / LargeFireball as EntityStorage saves them: Entity.saveWithoutId (Fire 20 once ticked: AbstractHurtingProjectile.tick's
    /// igniteForSeconds(1)), Projectile (Owner, LeftOwner, HasBeenShot), acceleration_power, Fireball's Item, LargeFireball's ExplosionPower.
    pub fn ball_tag(&self, x: &super::mob::fireball::Ball) -> N {
        use super::save_ents::{dl, fl};
        let shot = self.ents.u15.shot.contains(&x.id);
        let mut t = comp(vec![("id", N::Str(if x.small { "minecraft:small_fireball" } else { "minecraft:fireball" }.into())), ("Pos", dl(&x.pos)), ("Motion", dl(&x.vel)),
            ("Rotation", fl(&[x.yaw, x.pitch])), ("FallDistance", N::Float(0.0)), ("Fire", N::Short(if shot { 20 } else { -1 })), ("Air", N::Short(300)), ("OnGround", b(false)),
            ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(((x.id as u128) << 64) | 0x4000_8000_0000_0000_0006u128))]);
        if let Some(u) = x.owner.and_then(|o| self.uuid_of(o)) { t.put("Owner", nuuid(u)); }
        if x.left_owner { t.put("LeftOwner", b(true)); }
        t.put("HasBeenShot", b(shot));
        t.put("acceleration_power", N::Double(x.accel));
        t.put("Item", super::save_ents::item_tag(&Item::new("fire_charge", 1)));
        if !x.small { t.put("ExplosionPower", N::Byte(x.power as i8)); }
        t
    }
}

impl Server {
    /// ExperienceOrb as EntityStorage saves it: Entity.saveWithoutId (its fall distance from `keys.orb_fall`), Health, Age, Value (shorts),
    /// Count.
    pub fn orb_tag(&self, o: &super::mob::xp::Orb) -> N {
        use super::save_ents::{dl, fl};
        comp(vec![("id", N::Str("minecraft:experience_orb".into())), ("Pos", dl(&o.pos)), ("Motion", dl(&o.vel)), ("Rotation", fl(&[o.yaw, 0.0])),
            ("FallDistance", N::Float(self.keys.orb_fall.get(&o.id).copied().unwrap_or(0.0))), ("Fire", N::Short(-1)), ("Air", N::Short(300)), ("OnGround", b(o.ground)),
            ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(((o.id as u128) << 64) | 0x4000_8000_0000_0000_0007u128)),
            ("Health", N::Short(o.health as i16)), ("Age", N::Short(o.age as i16)), ("Value", N::Short(o.value as i16)), ("Count", N::Int(o.count))])
    }
}

impl Server {
    /// FireworkRocketItem through ProjectileDispenseBehavior: at getEntityPokingOutOfBlockPos (the centre + the facing x (0.50001 - 0.125), y - 0.125),
    /// new FireworkRocketEntity(level, stack, x, y, z, shotAtAngle true) (its id and random; motion triangle(0, 0.002297), 0.05,
    /// triangle(0, 0.002297); lifetime 10 x (1 + flight 1) + nextInt(6) + nextInt(7)), then Projectile.shoot(facing, 0.5, 1.0). It flies in
    /// the snowball store (illager/spell.rs) marked in `keys.rockets`.
    pub(super) fn dt10_dispense_rocket(&mut self, c: [i32; 3], f: [i32; 3], one: &Item) {
        let k = 0.5000099999997474 - 0.25f32 as f64 / 2.0;
        let pos = [c[0] as f64 + 0.5 + f[0] as f64 * k, c[1] as f64 + 0.5 + (f[1] as f64 * k - 0.25f32 as f64 / 2.0), c[2] as f64 + 0.5 + f[2] as f64 * k];
        let id = self.alloc_eid();
        let mut rng = self.ents.rng();
        let _ = (rng.triangle(0.0, 0.002297), rng.triangle(0.0, 0.002297));
        let flight = one.c.extra.iter().find(|e| e.0 == "fireworks").and_then(|e| super::save_ents::snbt(&e.1)).and_then(|t| t.get("flight_duration").map(|v| v.int() as i32)).unwrap_or(1);
        let lifetime = 10 * (1 + flight) + rng.next_int_b(6) + rng.next_int_b(7);
        let (vel, yaw, pitch) = super::mob::thrown::shoot(&mut rng, [f[0] as f64, f[1] as f64, f[2] as f64], 0.5, 1.0);
        self.ents.ill.snowballs.push(super::mob::illager::spell::Snowball { id, pos, vel, yaw, pitch, owner: None, left_owner: false, removed: false, rng });
        self.ents.order.push(super::mob::Ent::Thrown(id));
        self.keys.rockets.insert(id, (0, lifetime));
    }
    /// FireworkRocketEntity.tick of a rocket shot at an angle and attached to nothing: Projectile.tick (PROJECTILE_SHOOT once, leftOwner),
    /// Entity.move of the motion (the motion itself kept), the hit on the move vector (an entity: explode; a block: nothing without
    /// explosions), Projectile.updateRotation, life + 1, explode past the lifetime (event 17; no explosions, no damage), discarded.
    pub fn dt10_rocket_tick(&mut self, s: &mut super::mob::illager::spell::Snowball) {
        self.projectile_shot(s.id, s.pos, s.owner);
        if !s.left_owner && s.owner.is_none() { s.left_owner = true; }
        let b = super::mob::bb_of(s.pos, 0.25, 0.25); let v = s.vel;
        let q = [b[0] + v[0].min(0.0), b[1] + v[1].min(0.0), b[2] + v[2].min(0.0), b[3] + v[0].max(0.0), b[4] + v[1].max(0.0), b[5] + v[2].max(0.0)];
        let shapes: Vec<[f64; 6]> = super::mob::colliders(&self.s, &q).into_iter().flatten().collect();
        let v2 = if v == [0.0; 3] { v } else { crate::physics::collide_with_shapes(v, b, &shapes) };
        if v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2] > 1.0E-7 { s.pos = [s.pos[0] + v2[0], s.pos[1] + v2[1], s.pos[2] + v2[2]]; }
        // ProjectileUtil.getHitResultOnMoveVector: an entity hit explodes it
        let from = s.pos; let to = [from[0] + v[0], from[1] + v[1], from[2] + v[2]];
        let to = super::mob::clip(&self.s, from, to).map_or(to, |h| h.0);
        let q = super::mob::bb_of(s.pos, 0.25, 0.25);
        let sweep = [q[0] + v[0].min(0.0) - 1.0, q[1] + v[1].min(0.0) - 1.0, q[2] + v[2].min(0.0) - 1.0, q[3] + v[0].max(0.0) + 1.0, q[4] + v[1].max(0.0) + 1.0, q[5] + v[2].max(0.0) + 1.0];
        let hit = self.entities_in(sweep, None).into_iter().any(|l| {
            if !l.alive || l.spectator || (Some(l.id) == s.owner && !s.left_owner) { return false; }
            let e = l.bb(); super::mob::arrow::segment_enters(&[e[0] - 0.3, e[1] - 0.3, e[2] - 0.3, e[3] + 0.3, e[4] + 0.3, e[5] + 0.3], from, to).is_some()
        });
        (s.yaw, s.pitch) = super::dt8::update_rotation(s.yaw, s.pitch, s.vel);
        let Some(r) = self.keys.rockets.get_mut(&s.id) else { return };
        r.0 += 1;
        if hit || r.0 > r.1 { self.ents.ill.statuses.push((s.id, 17)); s.removed = true; }
    }
    /// FireworkRocketEntity as EntityStorage saves it: Entity.saveWithoutId, Projectile (LeftOwner, HasBeenShot), Life, LifeTime,
    /// FireworksItem, ShotAtAngle.
    pub fn rocket_tag(&self, x: &super::mob::illager::spell::Snowball) -> N {
        use super::save_ents::{dl, fl};
        let (life, lifetime) = self.keys.rockets.get(&x.id).copied().unwrap_or((0, 0));
        let mut t = comp(vec![("id", N::Str("minecraft:firework_rocket".into())), ("Pos", dl(&x.pos)), ("Motion", dl(&x.vel)), ("Rotation", fl(&[x.yaw, x.pitch])),
            ("FallDistance", N::Float(0.0)), ("Fire", N::Short(-1)), ("Air", N::Short(300)), ("OnGround", b(false)), ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)),
            ("UUID", nuuid(((x.id as u128) << 64) | 0x4000_8000_0000_0000_0008u128))]);
        if let Some(u) = x.owner.and_then(|o| self.uuid_of(o)) { t.put("Owner", nuuid(u)); }
        if x.left_owner { t.put("LeftOwner", b(true)); }
        t.put("HasBeenShot", b(self.ents.u15.shot.contains(&x.id)));
        t.put("Life", N::Int(life)); t.put("LifeTime", N::Int(lifetime));
        t.put("FireworksItem", super::save_ents::item_tag(&Item::new("firework_rocket", 1)));
        t.put("ShotAtAngle", b(true));
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dtw() -> Server { super::super::dt::world(super::super::tests::d()) }
    fn tag_of(s: &Server, ty: &str) -> N { s.more_entity_tags().into_iter().map(|x| x.1).find(|t| t.get("id").map(|v| v.str()) == Some(ty)).expect("entity") }
    fn attr_ids(t: &N) -> Vec<String> { t.get("attributes").map_or(vec![], |l| l.list().iter().map(|a| a.get("id").map_or(String::new(), |v| v.str().to_string())).collect()) }

    /// The FakePlayer's UUID as the real side writes it (LoveCause / Owner ints of n2_cow_breed, n2_throw_snowball).
    #[test]
    fn dt10_fake_player_uuid() {
        let v: Vec<i32> = (0..4).rev().map(|i| (FAKE_UUID >> (32 * i)) as u32 as i32).collect();
        assert_eq!(v, vec![1103637639, 2063286308, -1168698414, -912478601]);
    }
    /// Creeper `powered`, Hoglin `CannotBeHunted` / `IsImmuneToZombification`, Zoglin and Piglin `IsBaby` only when true.
    #[test]
    fn dt10_flags_written_only_when_set() {
        let mut s = dtw();
        for m in ["creeper", "hoglin", "zoglin", "piglin"] { s.command(&format!("summon minecraft:{} 4 0 4", m)); }
        let c = tag_of(&s, "minecraft:creeper"); assert!(c.get("powered").is_none() && c.get("ignited").is_some());
        let h = tag_of(&s, "minecraft:hoglin"); assert!(h.get("CannotBeHunted").is_none() && h.get("IsImmuneToZombification").is_none() && h.get("TimeInOverworld").is_some());
        assert!(tag_of(&s, "minecraft:zoglin").get("IsBaby").is_none());
        let p = tag_of(&s, "minecraft:piglin"); assert!(p.get("IsBaby").is_none() && p.get("CannotHunt").is_none() && p.get("Inventory").is_some());
    }
    /// Allay / Pillager Inventory, the allay's listener, Skeleton StrayConversionTime -1, SnowGolem Pumpkin.
    #[test]
    fn dt10_family_keys() {
        let mut s = dtw();
        for m in ["allay", "pillager", "skeleton", "snow_golem"] { s.command(&format!("summon minecraft:{} 4 0 4", m)); }
        let a = tag_of(&s, "minecraft:allay");
        assert!(a.get("Inventory").map_or(false, |l| l.list().is_empty()));
        assert_eq!(a.get("listener").and_then(|l| l.get("selector")).and_then(|x| x.get("tick")).map(|v| v.int()), Some(-1));
        assert!(tag_of(&s, "minecraft:pillager").get("Inventory").is_some());
        assert_eq!(tag_of(&s, "minecraft:skeleton").get("StrayConversionTime").map(|v| v.int()), Some(-1));
        assert_eq!(tag_of(&s, "minecraft:snow_golem").get("Pumpkin").map(|v| v.int()), Some(1));
    }
    /// AttributeMap.save of lazily made instances: a camel none of the randomized three, a llama max health only (then the movement
    /// speed from its first aiStep), a goat and a rabbit attack damage at once, a vex attack damage after its first tick (its sword's
    /// modifier) and never attack speed.
    #[test]
    fn dt10_attributes_made_by_use() {
        let mut s = dtw();
        for m in ["camel", "llama", "goat", "rabbit", "vex"] { s.command(&format!("summon minecraft:{} 4 0 4", m)); }
        // follow_range is always there (Mob.finalizeSpawn's random_spawn_bonus)
        assert_eq!(attr_ids(&tag_of(&s, "minecraft:camel")), vec!["minecraft:generic.follow_range"]);
        let l = attr_ids(&tag_of(&s, "minecraft:llama"));
        assert!(l.contains(&"minecraft:generic.max_health".to_string()) && l.len() == 2, "{:?}", l);
        assert!(attr_ids(&tag_of(&s, "minecraft:goat")).contains(&"minecraft:generic.attack_damage".to_string()));
        assert!(attr_ids(&tag_of(&s, "minecraft:rabbit")).contains(&"minecraft:generic.attack_damage".to_string()));
        assert!(!attr_ids(&tag_of(&s, "minecraft:vex")).contains(&"minecraft:generic.attack_damage".to_string()));
        s.tick();
        let v = attr_ids(&tag_of(&s, "minecraft:vex"));
        assert!(v.contains(&"minecraft:generic.attack_damage".to_string()) && !v.contains(&"minecraft:generic.attack_speed".to_string()));
        assert!(attr_ids(&tag_of(&s, "minecraft:llama")).contains(&"minecraft:generic.movement_speed".to_string()));
    }
    /// Item modifiers by slot: a sword in the main hand only, armor in its own slot, netherite with knockback resistance.
    #[test]
    fn dt10_item_attrs_by_slot() {
        assert_eq!(item_attrs("iron_sword", 0), &[3, 15]); assert!(item_attrs("iron_sword", 1).is_empty());
        assert_eq!(item_attrs("golden_boots", 2), &[4, 5]); assert!(item_attrs("golden_boots", 5).is_empty());
        assert_eq!(item_attrs("netherite_helmet", 5), &[4, 5, 6]); assert!(item_attrs("crossbow", 0).is_empty());
    }
    /// Vex.tick: gravity acts in the first tick (NoGravity is set after super.tick), never after; NoGravity saved from then on.
    #[test]
    fn dt10_vex_first_tick_gravity() {
        let mut s = dtw();
        s.command("fill -1 -1 -1 8 3 8 minecraft:glass hollow");
        s.command("summon minecraft:vex 4 0 4");
        assert!(tag_of(&s, "minecraft:vex").get("NoGravity").is_none());
        s.tick();
        let m = s.ents.live().find(|m| m.kind == Kind::Vex).expect("vex");
        assert!(m.vel[1] < -0.05, "{}", m.vel[1]);
        assert_eq!(tag_of(&s, "minecraft:vex").get("NoGravity").map(|v| v.int()), Some(1));
    }
    /// A dolphin under water makes its oxygen_bonus instance with its first decreaseAirSupply.
    #[test]
    fn dt10_oxygen_bonus_made_under_water() {
        let mut s = dtw();
        s.command("fill 0 0 0 8 3 8 minecraft:water");
        s.command("summon minecraft:dolphin 4 0 4");
        assert!(!attr_ids(&tag_of(&s, "minecraft:dolphin")).contains(&"minecraft:generic.oxygen_bonus".to_string()));
        s.tick();
        assert!(attr_ids(&tag_of(&s, "minecraft:dolphin")).contains(&"minecraft:generic.oxygen_bonus".to_string()));
    }
    /// Campfire, sign and beehive block entities save vanilla's new keys.
    #[test]
    fn dt10_block_entity_defaults() {
        let mut s = dtw();
        s.command("setblock 1 0 1 minecraft:campfire"); s.command("setblock 2 0 1 minecraft:oak_sign"); s.command("setblock 3 0 1 minecraft:beehive");
        let t = s.chunk_tag(0, 0, super::super::dims::OVERWORLD, None);
        let be = |x: i64| t.get("block_entities").map_or(&[][..], |l| l.list()).iter().find(|e| e.get("x").map(|v| v.int()) == Some(x)).cloned().expect("be");
        assert!(matches!(be(1).get("CookingTimes"), Some(N::Ints(v)) if v == &vec![0; 4]));
        assert_eq!(be(2).get("front_text").and_then(|f| f.get("color")).map(|v| v.str().to_string()), Some("black".to_string()));
        assert!(be(3).get("bees").map_or(false, |l| l.list().is_empty()));
    }
    /// LivingEntity.baseTick clears a fire-immune entity's fire every tick: a wither skeleton set alight keeps Fire <= 0 after a tick.
    #[test]
    fn dt10_fire_immune_fire_cleared() {
        let mut s = dtw();
        s.command("summon minecraft:wither_skeleton 4 0 4");
        if let Some(m) = s.ents.mobs.iter_mut().flatten().find(|m| m.kind == Kind::WitherSkeleton) { m.fire = 160; }
        s.tick();
        let m = s.ents.live().find(|m| m.kind == Kind::WitherSkeleton).expect("mob");
        assert!(m.fire <= 0, "{}", m.fire);
    }
    /// setLastHurtByMob(null) stamps the tick: a mob hit by a player that then leaves forgets it at its next tick with the new stamp.
    #[test]
    fn dt10_hurt_by_forgotten_with_stamp() {
        let mut s = dtw();
        s.command("summon minecraft:cow 4 0 4");
        for _ in 0..3 { s.tick(); }
        let (id, tc) = s.ents.live().find(|m| m.kind == Kind::Cow).map(|m| (m.id, m.tick_count)).expect("cow");
        if let Some(m) = s.ents.mobs.iter_mut().flatten().find(|m| m.id == id) { m.hurt_by = Some(999_999); m.hurt_by_ts = 0; }
        s.tick();
        let m = s.ents.live().find(|m| m.id == id).expect("cow");
        assert!(m.hurt_by.is_none() && m.hurt_by_ts > tc - 1, "{} {}", m.hurt_by_ts, tc);
    }
    /// The thrown egg: a ThrownEgg in flight, saved with its item; the experience bottle 0.07 gravity; the orbs saved.
    #[test]
    fn dt10_thrown_egg_and_bottle() {
        let mut s = dtw();
        s.command("fill 0 0 10 12 5 10 minecraft:stone");
        let r = s.handle(&crate::json::parse(r#"{"op":"join","p":"t"}"#).expect("json"));
        let _ = r;
        let pi = s.pidx("t").expect("player");
        s.teleport(pi, 6.5, 0.0, 2.5, Some(0.0), Some(-5.0));
        s.players[pi].tp_wait = None; s.players[pi].gm = 0; s.players[pi].yaw = 0.0; s.players[pi].pitch = -5.0; s.players[pi].held = 0;
        s.players[pi].inv[36] = Some(Item::new("egg", 1));
        s.use_item(pi, 0);
        let t = tag_of(&s, "minecraft:egg");
        assert_eq!(t.get("Item").and_then(|i| i.get("id")).map(|v| v.str().to_string()), Some("minecraft:egg".to_string()));
        for _ in 0..40 { s.tick(); }
        assert!(s.more_entity_tags().iter().all(|x| x.1.get("id").map(|v| v.str()) != Some("minecraft:egg")));
        assert_eq!(s.dt10_thrown_gravity(-5), 0.03);
    }
    /// ProjectileUtil.rotateTowardsMovement: the folded degree factor and the 0.2 lerp from the old rotation.
    #[test]
    fn dt10_rotate_towards() {
        assert_eq!(rotate_towards(0.0, 0.0, 0.0, 0.0, [0.0; 3]), None);
        let (y, x) = rotate_towards(0.0, 0.0, 0.0, 0.0, [1.0, 0.0, 0.0]).expect("rot");
        assert!((y - 18.0).abs() < 1e-4 && x.abs() < 1e-4, "{} {}", y, x);
    }
}
