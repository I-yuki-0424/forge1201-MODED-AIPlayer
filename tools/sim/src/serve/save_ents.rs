//! The entities as EntityStorage writes them (unit SV): Entity.saveAsPassenger ("id", then saveWithoutId) for every type the server models,
//! field by field the inverse of saved.rs's `read_entity` and the families' `*_read` (cave, water, nether, pet, amphib, shulker, boss,
//! breed / horse, illager, villager); the item entities (ItemEntity.addAdditionalSaveData) and the end crystals; the stacks
//! (ItemStack.save: id, count, components) and the effects (MobEffectInstance's codec) the players and mobs carry.
//! Fields the server does not keep are written with the value a new entity has (HurtByTimestamp 0, Invulnerable false, PortalCooldown 0,
//! FallFlying false, an empty Brain), so vanilla reads every file back.
use super::items::{Item, Slot};
use super::mob::{Kind, Mob};
use super::Server;
use crate::nbt::{comp, uuid as nuuid, N};

/// A float list (Entity.newFloatList) and a double list (newDoubleList).
pub fn fl(v: &[f32]) -> N { N::List(v.iter().map(|&x| N::Float(x)).collect()) }
pub fn dl(v: &[f64]) -> N { N::List(v.iter().map(|&x| N::Double(x)).collect()) }
fn b(x: bool) -> N { N::Byte(x as i8) }
fn s(x: &str) -> N { N::Str(x.to_string()) }
fn ns(x: &str) -> N { N::Str(crate::anvil_save::ns(x)) }
fn ints3(p: [i32; 3]) -> N { N::Ints(p.to_vec()) }

/// ItemStack.save: id, count and the components that differ from the item's defaults (the ones Comps holds).
pub fn item_tag(it: &Item) -> N {
    let mut v = vec![("id", ns(&it.id)), ("count", N::Int(it.n as i32))];
    let c = &it.c;
    let mut cs: Vec<(String, N)> = vec![];
    let levels = |l: &[(String, i32)]| comp(vec![("levels", N::Comp(l.iter().map(|(k, x)| (crate::anvil_save::ns(k), N::Int(*x))).collect()))]);
    if !c.container.is_empty() { cs.push(("minecraft:container".into(), N::List(c.container.iter().map(|(sl, i)| comp(vec![("slot", N::Int(*sl as i32)), ("item", item_tag(i))])).collect()))); }
    if c.damage > 0 { cs.push(("minecraft:damage".into(), N::Int(c.damage as i32))); }
    if !c.ench.is_empty() { cs.push(("minecraft:enchantments".into(), levels(&c.ench))); }
    if c.unbreakable { cs.push(("minecraft:unbreakable".into(), N::Comp(vec![]))); }
    if let Some(n) = &c.name { cs.push(("minecraft:custom_name".into(), N::Str(crate::json::J::Str(n.clone()).dump()))); }
    if !c.stored.is_empty() { cs.push(("minecraft:stored_enchantments".into(), levels(&c.stored))); }
    for (k, x) in &c.extra { if let Some(t) = snbt(x) { cs.push((crate::anvil_save::ns(k), t)); } }
    if !cs.is_empty() { v.push(("components", N::Comp(cs))); }
    comp(v)
}
/// ItemStack.saveOptional: the empty stack as an empty compound.
pub fn slot_tag(it: &Slot) -> N { it.as_ref().map_or(N::Comp(vec![]), item_tag) }
/// ContainerHelper.saveAllItems' list: each stack with its Slot byte first, the empty slots left out.
pub fn items_list(v: &[Slot]) -> N {
    N::List(v.iter().enumerate().filter_map(|(i, it)| it.as_ref().map(|it| { let mut t = item_tag(it); if let N::Comp(c) = &mut t { c.insert(0, ("Slot".into(), N::Byte(i as i8))); } t })).collect())
}

/// TagParser of SNBT into typed tags (numbers by their suffix b, s, l, f, d; a bare integer is an int, a bare decimal a double; true /
/// false as bytes; typed arrays [B; ...] [I; ...] [L; ...]; a quoted or bare word a string).
pub fn snbt(src: &str) -> Option<N> { let mut p = P { b: src.trim().as_bytes(), i: 0 }; let v = p.value()?; p.ws(); if p.i == p.b.len() { Some(v) } else { None } }
struct P<'a> { b: &'a [u8], i: usize }
impl P<'_> {
    fn ws(&mut self) { while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() { self.i += 1; } }
    fn peek(&mut self) -> Option<u8> { self.ws(); self.b.get(self.i).copied() }
    fn word(&mut self) -> String { let st = self.i; while self.i < self.b.len() && (self.b[self.i].is_ascii_alphanumeric() || b"_-.+".contains(&self.b[self.i])) { self.i += 1; } String::from_utf8_lossy(&self.b[st..self.i]).into_owned() }
    fn quoted(&mut self) -> Option<String> {
        let q = self.b[self.i]; self.i += 1;
        let mut o = vec![];
        while self.i < self.b.len() { let c = self.b[self.i]; self.i += 1; if c == b'\\' { o.push(*self.b.get(self.i)?); self.i += 1; } else if c == q { return Some(String::from_utf8_lossy(&o).into_owned()); } else { o.push(c); } }
        None
    }
    fn key(&mut self) -> Option<String> { if matches!(self.peek()?, b'"' | b'\'') { self.quoted() } else { let w = self.word(); if w.is_empty() { None } else { Some(w) } } }
    fn value(&mut self) -> Option<N> {
        match self.peek()? {
            b'{' => {
                self.i += 1; let mut v = vec![];
                if self.peek()? == b'}' { self.i += 1; return Some(N::Comp(v)); }
                loop { let k = self.key()?; if self.peek()? != b':' { return None; } self.i += 1; v.push((k, self.value()?)); match self.peek()? { b',' => self.i += 1, b'}' => { self.i += 1; return Some(N::Comp(v)); } _ => return None } }
            }
            b'[' => {
                self.i += 1;
                let arr = if self.b.get(self.i + 1) == Some(&b';') { let t = self.b[self.i]; self.i += 2; Some(t) } else { None };
                let mut v = vec![];
                if self.peek()? == b']' { self.i += 1; } else { loop { v.push(self.value()?); match self.peek()? { b',' => self.i += 1, b']' => { self.i += 1; break; } _ => return None } } }
                Some(match arr { Some(b'B') => N::Bytes(v.iter().map(|x| x.int() as i8).collect()), Some(b'I') => N::Ints(v.iter().map(|x| x.int() as i32).collect()), Some(b'L') => N::Longs(v.iter().map(|x| x.int()).collect()), _ => N::List(v) })
            }
            b'"' | b'\'' => self.quoted().map(N::Str),
            _ => {
                let w = self.word();
                if w.is_empty() { return None; }
                if w == "true" { return Some(N::Byte(1)); } if w == "false" { return Some(N::Byte(0)); }
                let (body, suf) = w.split_at(w.len() - 1);
                let num = |t: &str| t.parse::<f64>().ok();
                Some(match suf.to_ascii_lowercase().as_str() {
                    "b" if num(body).is_some() => N::Byte(body.parse::<i64>().ok()? as i8),
                    "s" if num(body).is_some() => N::Short(body.parse::<i64>().ok()? as i16),
                    "l" if num(body).is_some() => N::Long(body.parse().ok()?),
                    "f" if num(body).is_some() => N::Float(body.parse().ok()?),
                    "d" if num(body).is_some() => N::Double(body.parse().ok()?),
                    _ => if let Ok(i) = w.parse::<i32>() { N::Int(i) } else if !w.contains(|c: char| c.is_ascii_alphabetic()) && num(&w).is_some() { N::Double(num(&w)?) } else { N::Str(w) },
                })
            }
        }
    }
}

/// MobEffectInstance's codec: id, amplifier, duration, ambient, show_particles, show_icon, the hidden instance.
pub fn effect_tag(i: &super::effect::Inst) -> N {
    // MobEffectInstance.Details' codec: optional fields with defaults are left out at their default (amplifier 0, duration 0, ambient false,
    // show_particles true); show_icon is always written (the real server's saves, unit DT11)
    let mut v = vec![("id", ns(i.eff.name()))];
    if i.amp != 0 { v.push(("amplifier", N::Byte(i.amp as i8))); }
    if i.dur != 0 { v.push(("duration", N::Int(i.dur))); }
    if i.ambient { v.push(("ambient", b(true))); }
    if !i.visible { v.push(("show_particles", b(false))); }
    v.push(("show_icon", b(i.icon)));
    if let Some(h) = &i.hidden { v.push(("hidden_effect", effect_tag(h))); }
    comp(v)
}
/// The inverse of `effect_tag`.
pub fn effect_read(t: &N) -> Option<super::effect::Inst> {
    let e = super::effect::Eff::of(t.get("id")?.str())?;
    let g = |k: &str, d: i64| t.get(k).map_or(d, |v| v.int());
    let mut i = super::effect::Inst::full(e, g("duration", 0) as i32, g("amplifier", 0) as u8 as i32, g("ambient", 0) != 0, g("show_particles", 1) != 0, g("show_icon", g("show_particles", 1)) != 0);
    if let Some(h) = t.get("hidden_effect").and_then(effect_read) { i.hidden = Some(Box::new(h)); }
    Some(i)
}

impl Server {
    /// Entity.saveAsPassenger of a modelled mob (no passengers: UNIT 9k).
    pub fn mob_tag(&self, m: &Mob) -> N {
        if m.kind == super::mob::Kind::ArmorStand { return self.stand_tag(m); }   // not a Mob (mob/armor_stand.rs, unit DT14)
        let mut v: Vec<(String, N)> = vec![];
        let mut put = |k: &str, x: N| v.push((k.to_string(), x));
        // Entity.saveWithoutId
        put("id", ns(m.kind.name()));
        put("Pos", dl(&m.pos)); put("Motion", dl(&m.vel)); put("Rotation", fl(&[m.yaw, m.pitch]));
        put("FallDistance", N::Float(m.fall)); put("Fire", N::Short(m.fire.clamp(i16::MIN as i32, i16::MAX as i32) as i16)); put("Air", N::Short(m.air as i16));
        put("OnGround", b(m.ground)); put("Invulnerable", b(false)); put("PortalCooldown", N::Int(0)); put("UUID", nuuid(m.uuid));
        // LivingEntity
        put("Health", N::Float(m.hp)); put("HurtTime", N::Short(m.hurt_time as i16)); put("HurtByTimestamp", N::Int(m.hurt_by_ts)); put("DeathTime", N::Short(m.death_time as i16));
        put("AbsorptionAmount", N::Float(m.fx.absorption));
        // AttributeMap.save (save_more.rs)
        put("attributes", self.mob_attrs_tag(m));
        if !m.fx.list.is_empty() { put("active_effects", N::List(m.fx.list.iter().map(effect_tag).collect())); }
        put("FallFlying", b(false));
        put("Brain", super::save_brain::brain_tag(m.brain.as_deref()));    // Brain.serializeStart (save_brain.rs)
        // Mob
        put("CanPickUpLoot", b(m.can_pick_up)); put("PersistenceRequired", b(m.persistent));
        put("ArmorItems", N::List(m.equip[2..6].iter().map(slot_tag).collect())); put("HandItems", N::List(m.equip[0..2].iter().map(slot_tag).collect()));
        put("ArmorDropChances", fl(&m.drop_chance[2..6])); put("HandDropChances", fl(&m.drop_chance[0..2]));
        if let Some(l) = super::mob::leash::write(self, m) { put("leash", l); }
        put("LeftHanded", b(m.left_handed));
        // AgeableMob, Animal
        if m.kind.animal() || m.vil.is_some() { put("Age", N::Int(m.own.age)); put("ForcedAge", N::Int(m.own.forced_age)); }
        if m.kind.animal() { put("InLove", N::Int(m.own.in_love)); if let Some(u) = m.own.love_cause.and_then(|e| self.uuid_of(e)) { put("LoveCause", nuuid(u)); } }
        let mut out = N::Comp(v);
        self.mob_own_tags(m, &mut out);
        out
    }
    /// The types' own addAdditionalSaveData: the inverse of each family's `*_read`.
    fn mob_own_tags(&self, m: &Mob, t: &mut N) {
        let o = &m.own;
        match m.kind.name() {
            "sheep" => { t.put("Color", N::Byte(o.color as i8)); t.put("Sheared", b(o.sheared)); }
            "zombie" | "husk" | "drowned" | "zombie_villager" => { t.put("IsBaby", b(m.baby)); t.put("CanBreakDoors", b(o.break_doors)); t.put("InWaterTime", N::Int(if m.in_water { o.in_water_time } else { -1 })); t.put("DrownedConversionTime", N::Int(if o.converting { o.conversion } else { -1 })); }
            "creeper" => { if o.powered { t.put("powered", b(true)); } t.put("ignited", b(o.ignited)); t.put("Fuse", N::Short(30)); t.put("ExplosionRadius", N::Byte(3)); }
            "chicken" => { t.put("EggLayTime", N::Int(o.egg_time)); t.put("IsChickenJockey", b(false)); }
            "iron_golem" => { t.put("PlayerCreated", b(o.player_created)); }
            "pig" | "strider" => t.put("Saddle", b(o.saddle)),
            _ => {}
        }
        if matches!(m.kind, Kind::IronGolem | Kind::Enderman | Kind::Wolf | Kind::PolarBear | Kind::Bee) { t.put("AngerTime", N::Int(o.anger_time)); }
        if let Some(c) = &m.cave {
            match m.kind {
                Kind::Enderman => if let Some(id) = c.carried { t.put("carriedBlockState", crate::anvil_save::state_tag(&self.d, id)); },
                Kind::Endermite => t.put("Lifetime", N::Int(c.life)),
                Kind::Slime | Kind::MagmaCube => { t.put("Size", N::Int(c.size - 1)); t.put("wasOnGround", b(c.was_ground)); }
                Kind::Phantom => { t.put("AX", N::Int(c.anchor[0])); t.put("AY", N::Int(c.anchor[1])); t.put("AZ", N::Int(c.anchor[2])); t.put("Size", N::Int(c.size)); }
                Kind::Bat => t.put("BatFlags", N::Byte(c.resting as i8)),
                _ => {}
            }
        }
        if let Some(w) = &m.wat {
            if matches!(m.kind, Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish) { t.put("FromBucket", b(w.from_bucket)); }
            match m.kind {
                Kind::Pufferfish => t.put("PuffState", N::Int(w.puff)),
                Kind::TropicalFish => t.put("Variant", N::Int(w.variant)),
                Kind::GlowSquid => t.put("DarkTicksRemaining", N::Int(w.dark)),
                Kind::Dolphin => { t.put("TreasurePosX", N::Int(w.treasure[0])); t.put("TreasurePosY", N::Int(w.treasure[1])); t.put("TreasurePosZ", N::Int(w.treasure[2])); t.put("GotFish", b(w.got_fish)); t.put("Moistness", N::Int(w.moist)); }
                _ => {}
            }
        }
        if let Some(n) = &m.neth {
            if m.kind == Kind::Ghast { t.put("ExplosionPower", N::Byte(n.power as i8)); }
            // AbstractPiglin / Hoglin.addAdditionalSaveData: IsImmuneToZombification, IsBaby, CannotHunt, CannotBeHunted only when true (unit DT10)
            if matches!(m.kind, Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin) { if n.immune { t.put("IsImmuneToZombification", b(true)); } t.put("TimeInOverworld", N::Int(n.overworld)); }
            match m.kind {
                Kind::Piglin => { if m.baby { t.put("IsBaby", b(true)); } if n.cannot_hunt { t.put("CannotHunt", b(true)); } t.put("Inventory", N::List(n.inv.iter().map(item_tag).collect())); }
                Kind::Hoglin => if n.cannot_be_hunted { t.put("CannotBeHunted", b(true)); },
                _ => {}
            }
        }
        if m.kind == Kind::Zoglin && m.baby { t.put("IsBaby", b(true)); }
        if let Some(p) = &m.pet {
            let tamable = matches!(m.kind, Kind::Wolf | Kind::Cat | Kind::Parrot);
            if tamable {
                if let Some(u) = p.owner.and_then(|e| self.uuid_of(e)).or(p.owner_uuid) { t.put("Owner", nuuid(u)); }
                t.put("Sitting", b(p.sit));
            }
            if matches!(m.kind, Kind::Wolf | Kind::Cat) { t.put("CollarColor", N::Byte(p.collar as i8)); }
            let vname = |l: &[&str]| ns(l.get(p.variant as usize).copied().unwrap_or(l[0]));
            match m.kind {
                Kind::Wolf => t.put("variant", vname(&super::mob::pet::wolf::VARIANTS)),
                Kind::Cat => t.put("variant", vname(&super::mob::pet::cat::VARIANTS)),
                Kind::Parrot => t.put("Variant", N::Int(p.variant)),
                Kind::Ocelot => t.put("Trusting", b(p.trusting)),
                Kind::Rabbit => { t.put("RabbitType", N::Int(p.variant)); t.put("MoreCarrotTicks", N::Int(p.more_carrot)); }
                Kind::Fox => {
                    // Fox: flags SITTING 1, CROUCHING 4, SLEEPING 32 (fox.rs)
                    t.put("Type", s(if p.variant == 1 { "snow" } else { "red" })); t.put("Sleeping", b(p.fox_flags & 32 != 0)); t.put("Sitting", b(p.fox_flags & 1 != 0)); t.put("Crouching", b(p.fox_flags & 4 != 0));
                    t.put("Trusted", N::List(p.trusted.iter().flatten().filter_map(|&e| self.uuid_of(e)).map(nuuid).collect()));
                }
                Kind::Mooshroom => t.put("Type", s(if p.variant == 1 { "brown" } else { "red" })),
                Kind::Bee => {
                    let bee = &p.bee;
                    if let Some(h) = bee.hive { t.put("hive_pos", ints3(h)); } if let Some(f) = bee.flower { t.put("flower_pos", ints3(f)); }
                    t.put("HasNectar", b(bee.flags & 8 != 0)); t.put("HasStung", b(bee.flags & 4 != 0));
                    t.put("TicksSincePollination", N::Int(bee.no_nectar)); t.put("CannotEnterHiveTicks", N::Int(bee.stay_out)); t.put("CropsGrownSincePollination", N::Int(bee.crops));
                }
                Kind::Goat => { t.put("IsScreamingGoat", b(p.goat.screaming)); t.put("HasLeftHorn", b(!p.goat.no_left)); t.put("HasRightHorn", b(!p.goat.no_right)); }
                Kind::Armadillo => { t.put("state", s(super::mob::pet::armadillo::STATES.get(p.arm.state as usize).map_or("idle", |x| x.0))); t.put("scute_time", N::Int(p.arm.scute_time)); }
                Kind::Panda => { let g = |i: u8| s(super::mob::pet::panda::GENES.get(i as usize).map_or("normal", |x| x.0)); t.put("MainGene", g(p.panda.main)); t.put("HiddenGene", g(p.panda.hidden)); }
                _ => {}
            }
        }
        if let Some(a) = &m.amph {
            match m.kind {
                Kind::Turtle => { for (k, x) in ["HomePosX", "HomePosY", "HomePosZ"].iter().zip(a.home) { t.put(k, N::Int(x)); } t.put("HasEgg", b(a.has_egg)); for (k, x) in ["TravelPosX", "TravelPosY", "TravelPosZ"].iter().zip(a.travel) { t.put(k, N::Int(x)); } }
                Kind::Axolotl => { t.put("Variant", N::Int(a.variant)); t.put("FromBucket", b(a.from_bucket)); }
                Kind::Frog => t.put("variant", s(["minecraft:temperate", "minecraft:warm", "minecraft:cold"].get(a.frog_variant as usize).copied().unwrap_or("minecraft:temperate"))),
                Kind::Tadpole => t.put("Age", N::Int(a.age)),
                _ => {}
            }
        }
        if let Some(e) = &m.end { t.put("AttachFace", N::Byte(e.face as i8)); t.put("Peek", N::Byte(e.peek as i8)); t.put("Color", N::Byte(e.color as i8)); }
        if let Some(x) = &m.boss {
            if m.kind == Kind::Wither { t.put("Invul", N::Int(x.inv)); }
            if m.kind == Kind::Allay { t.put("DuplicationCooldown", N::Long(x.dup_cooldown)); t.put("CanDuplicate", b(x.can_dup)); }
            if let Some(d) = &x.drg { if let Some(ph) = d.phase { t.put("DragonPhase", N::Int(ph as i32)); } t.put("DragonDeathTime", N::Int(d.death_time)); }
        }
        if let Some(h) = &m.hb {
            // AbstractHorse (and its kinds: mob/horse/)
            t.put("EatingHaystack", b(h.flags & 16 != 0)); t.put("Bred", b(h.flags & 8 != 0)); t.put("Temper", N::Int(h.temper)); t.put("Tame", b(h.flags & 2 != 0 || m.kind == Kind::Camel));     // Camel.isTamed: always (unit DT8)
            if let Some(u) = h.owner.and_then(|e| self.uuid_of(e)) { t.put("Owner", nuuid(u)); }
            if let Some(sd) = h.inv.first().cloned().flatten() { t.put("SaddleItem", item_tag(&sd)); }
            if super::mob::horse::chested(m.kind) { t.put("ChestedHorse", b(h.chest)); }
            if h.inv.len() > 1 { t.put("Items", N::List(h.inv[1..].iter().enumerate().filter_map(|(i, it)| it.as_ref().map(|it| { let mut x = item_tag(it); x.put("Slot", N::Byte((i + 1) as i8)); x })).collect())); }
            if matches!(m.kind, Kind::Horse | Kind::Llama | Kind::TraderLlama) { t.put("Variant", N::Int(h.variant)); }
            if matches!(m.kind, Kind::Llama | Kind::TraderLlama) { t.put("Strength", N::Int(h.strength)); }
            if m.kind == Kind::TraderLlama { t.put("DespawnDelay", N::Int(h.despawn_delay)); }
            if m.kind == Kind::SkeletonHorse { t.put("SkeletonTrap", b(h.trap)); t.put("SkeletonTrapTime", N::Int(h.trap_time)); }
            if m.kind == Kind::Camel { t.put("LastPoseTick", N::Long(h.last_pose)); }
        }
        if let Some(x) = &m.ill {
            if super::mob::illager::raider(m.kind) {
                if let Some(p) = x.patrol_target { t.put("patrol_target", ints3(p)); }
                t.put("PatrolLeader", b(x.patrol_leader)); t.put("Patrolling", b(x.patrolling));
                t.put("Wave", N::Int(x.wave)); t.put("CanJoinRaid", b(x.can_join));
                if let Some(r) = x.raid { t.put("RaidId", N::Int(r)); }
            }
            match m.kind {
                Kind::Vindicator => if x.johnny { t.put("Johnny", b(true)); },
                Kind::Vex => { if let Some(p) = x.bound { t.put("BoundX", N::Int(p[0])); t.put("BoundY", N::Int(p[1])); t.put("BoundZ", N::Int(p[2])); } if let Some(l) = x.life { t.put("LifeTicks", N::Int(l)); } }
                Kind::Ravager => { t.put("AttackTick", N::Int(x.attack_tick)); t.put("StunTick", N::Int(x.stun)); t.put("RoarTick", N::Int(x.roar)); }
                _ => {}
            }
        }
        if let Some(v) = &m.vil { self.villager_tags(v, t); }
        super::dt10::own_keys(self, m, t);                                      // unit DT10: the keys the families above left out
    }
    /// Villager.addAdditionalSaveData (AbstractVillager's Offers and Inventory).
    fn villager_tags(&self, v: &super::mob::villager::Vil, t: &mut N) {
        t.put("VillagerData", comp(vec![("level", N::Int(v.level)), ("profession", ns(v.prof.name())), ("type", ns(v.ty.name()))]));
        // AbstractVillager.addAdditionalSaveData: only a non-empty list (getOffers made them before the save: Server::presave, save_keys.rs);
        // MerchantOffer.CODEC's lenientOptionalFieldOf leaves out a field at its default (uses 0, maxUses 4, rewardExp true, specialPrice 0,
        // demand 0, priceMultiplier 0, xp 1)
        if let Some(offers) = v.offers.as_ref().filter(|o| !o.is_empty()) {
            let r = offers.iter().map(|o| {
                let mut x = vec![("buy", item_tag(&Item::new(&o.a.item, o.a.n)))];
                if let Some(bb) = &o.b { x.push(("buyB", item_tag(&Item::new(&bb.item, bb.n)))); }
                x.push(("sell", item_tag(&o.result)));
                if o.uses != 0 { x.push(("uses", N::Int(o.uses))); }
                if o.max_uses != 4 { x.push(("maxUses", N::Int(o.max_uses))); }
                if !o.reward_exp { x.push(("rewardExp", b(false))); }
                if o.special != 0 { x.push(("specialPrice", N::Int(o.special))); }
                if o.demand != 0 { x.push(("demand", N::Int(o.demand))); }
                if o.pm != 0.0 { x.push(("priceMultiplier", N::Float(o.pm))); }
                if o.xp != 1 { x.push(("xp", N::Int(o.xp))); }
                comp(x)
            }).collect();
            t.put("Offers", comp(vec![("Recipes", N::List(r))]));
        }
        t.put("Inventory", N::List(v.inv.iter().flatten().map(item_tag).collect()));
        t.put("FoodLevel", N::Byte(v.food as i8));
        let names = ["major_negative", "minor_negative", "minor_positive", "major_positive", "trading"];
        let g: Vec<N> = v.gossips.map.iter().flat_map(|(u, l)| l.iter().map(move |(ty, val)| comp(vec![("Target", nuuid(*u)), ("Type", s(names[super::mob::villager::gossip::GossipType::ALL.iter().position(|x| x == ty).unwrap_or(0)])), ("Value", N::Int(*val))]))).collect();
        t.put("Gossips", N::List(g));
        t.put("Xp", N::Int(v.xp)); t.put("LastRestock", N::Long(v.last_restock)); t.put("LastGossipDecay", N::Long(v.last_gossip_decay)); t.put("RestocksToday", N::Int(v.restocks_today));
        if v.assign_when_spawned { t.put("AssignProfessionWhenSpawned", b(true)); }   // Villager.addAdditionalSaveData: written only when set
    }
    /// ItemEntity.addAdditionalSaveData of an item entity of fluid.rs (with Entity's fields): Health, Age, PickupDelay, Item.
    pub fn item_ent_tag(&self, e: &crate::fluid::ItemEnt) -> N {
        let it = self.ent_items.get(&e.id).cloned().unwrap_or_else(|| Item::new(&e.item, e.n));
        let it = Item { n: e.n, ..it };
        comp(vec![("id", s("minecraft:item")), ("Pos", dl(&e.pos)), ("Motion", dl(&e.vel)), ("Rotation", fl(&[e.yrot, 0.0])), ("FallDistance", N::Float(e.fall)), ("Fire", N::Short(e.fire.clamp(-32768, 32767) as i16)), ("Air", N::Short(300)),
            ("OnGround", b(e.ground)), ("Invulnerable", b(false)), ("PortalCooldown", N::Int(0)), ("UUID", nuuid(e.key as u128 | (e.id as u128) << 64)),
            ("Health", N::Short(e.health())), ("Age", N::Short(e.age as i16)), ("PickupDelay", N::Short(e.delay as i16)), ("Item", item_tag(&it))])
    }
}
