//! What the server reads from a saved world besides the chunks' blocks (MinecraftServer.loadLevel / ServerLevel's constructor):
//!   level.dat (Data.WorldGenSettings.seed: the world seed for RandomSequences and BiomeManager.obfuscateSeed), data/random_sequences.dat
//!   (RandomSequences.load), the structure starts (structs.rs, read with the chunks), and the entities of the 1.17+ entity storage
//!   (entities/r.X.Z.mca: per chunk {Position, Entities}; EntityStorage.loadEntities -> EntityType.loadEntitiesRecursive) for the types the
//!   server models: Entity.load (Pos, Motion (a component over 10 is zeroed), Rotation, FallDistance, Fire, Air, OnGround, UUID, CustomName),
//!   LivingEntity.readAdditionalSaveData (Health, HurtTime, DeathTime), Mob.readAdditionalSaveData (CanPickUpLoot, PersistenceRequired,
//!   HandItems, ArmorItems, their drop chances, LeftHanded), AgeableMob (Age), and the types' own (Sheep Color / Sheared, Zombie IsBaby /
//!   CanBreakDoors / InWaterTime, Creeper powered / ignited, Chicken EggLayTime, IronGolem PlayerCreated / AngerTime, Villager VillagerData /
//!   Xp / FoodLevel / Gossips / Offers / Inventory / LastRestock / RestocksToday / AssignProfessionWhenSpawned).
//! Not modelled: passengers (UNIT 9k: riding), attributes and effects saved with the mob, brains' saved memories, other types.
use super::items::{Item, Nbt};
use super::mob::{Kind, Mob};
use super::{loot::Seqs, structs::Structs, Server};
use crate::anvil::Region;
use crate::nbt::N;

/// The saved world's data the server keeps: the random sequences and the structures.
#[derive(Default, Clone, Debug)]
pub struct Saved { pub seqs: Seqs, pub structs: Structs }

/// crate::nbt::N as the item code's Nbt (numbers and arrays as numbers).
pub fn to_item_nbt(n: &N) -> Nbt {
    match n {
        N::Comp(v) => Nbt::Comp(v.iter().map(|(k, x)| (k.clone(), to_item_nbt(x))).collect()),
        N::List(v) => Nbt::List(v.iter().map(to_item_nbt).collect()),
        N::Str(s) => Nbt::Str(s.clone()),
        N::Float(f) => Nbt::Num(*f as f64), N::Double(f) => Nbt::Num(*f),
        N::Bytes(v) => Nbt::List(v.iter().map(|&x| Nbt::Num(x as f64)).collect()),
        N::Ints(v) => Nbt::List(v.iter().map(|&x| Nbt::Num(x as f64)).collect()),
        N::Longs(v) => Nbt::List(v.iter().map(|&x| Nbt::Num(x as f64)).collect()),
        x => Nbt::Num(x.int() as f64),
    }
}
fn f(n: Option<&N>) -> Option<f64> { match n? { N::Float(x) => Some(*x as f64), N::Double(x) => Some(*x), x => Some(x.int() as f64) } }
fn list3(n: Option<&N>) -> Option<[f64; 3]> { let l = n?.list(); if l.len() == 3 { Some([f(l.get(0))?, f(l.get(1))?, f(l.get(2))?]) } else { None } }
/// UUIDUtil.uuidFromIntArray.
fn uuid(n: Option<&N>) -> Option<u128> { match n? { N::Ints(v) if v.len() == 4 => Some(v.iter().fold(0u128, |a, &x| (a << 32) | x as u32 as u128)), _ => None } }
/// Component.Serializer of a plain name: the text of {"text": ...} or a bare JSON string.
fn name_text(s: &str) -> String {
    match crate::json::parse(s) { Ok(j) => match &j { crate::json::J::Str(t) => t.clone(), _ => j.get("text").s().to_string() }, Err(_) => s.to_string() }
}

impl Server {
    /// The world seed: RandomSequences' and BiomeManager's (BiomeManager.obfuscateSeed).
    pub fn set_world_seed(&mut self, seed: i64) {
        self.seed = seed.to_string();
        if self.saved.seqs.world_seed != seed || self.saved.seqs.map.is_empty() { let (salt, a, b) = (self.saved.seqs.salt, self.saved.seqs.no_world_seed, self.saved.seqs.no_sequence_id); self.saved.seqs = Seqs { salt, no_world_seed: a, no_sequence_id: b, ..Seqs::new(seed) }; }
        self.ents.biomes.zoom = Some(crate::rsupport::obfuscate_seed(seed));
    }
    /// The saved world next to the region folder `regions` (its parent): the seed, the random sequences, the entities of the chunks within
    /// `r` of (cx, cz).
    pub fn open_saved(&mut self, regions: &str, cx: i32, cz: i32, r: i32) {
        let dir = std::path::Path::new(regions).parent().map(|p| p.display().to_string()).unwrap_or_default();
        if dir.is_empty() { return; }
        // level.dat sits in the world's root; an End or Nether level's regions are under DIM1 / DIM-1. Data.DragonFight is in every
        // level.dat but only the End makes an EndDragonFight from it (ServerLevel's constructor: dimension() == Level.END and the END
        // dimension type), so the overworld never has one.
        let end = dir.ends_with("DIM1");
        let root = if end || dir.ends_with("DIM-1") { std::path::Path::new(&dir).parent().map(|p| p.display().to_string()).unwrap_or_default() } else { dir.clone() };
        if let Some(l) = crate::rsupport::read_gz_nbt(&format!("{}/level.dat", root)) {
            if let Some(s) = l.get("Data").and_then(|d| d.get("WorldGenSettings")).and_then(|w| w.get("seed")) { self.set_world_seed(s.int()); }
            if let Some(d) = l.get("Data") { self.load_weather(d); self.load_trader_spawner(d); if end { self.load_dragon_fight(d); } }
        }
        if let Some(t) = crate::rsupport::read_gz_nbt(&format!("{}/data/random_sequences.dat", dir)) { self.saved.seqs = Seqs::load(self.saved.seqs.world_seed, &t); }
        // Raids (data/raids.dat) before the raiders that name them (mob/illager/raid.rs)
        if let Some(t) = crate::rsupport::read_gz_nbt(&format!("{}/data/{}", dir, if end { "raids_end.dat" } else { "raids.dat" })) { self.load_raids(&t); }
        self.load_entities(&format!("{}/entities", dir), cx, cz, r);
    }
    /// EntityStorage.loadEntities of every chunk within `r` of (cx, cz), in chunk order, each chunk's list in order.
    pub fn load_entities(&mut self, dir: &str, cx: i32, cz: i32, r: i32) -> usize {
        let mut regs: std::collections::HashMap<(i32, i32), Option<Region>> = std::collections::HashMap::new();
        let mut n = 0;
        for z in cz - r..=cz + r { for x in cx - r..=cx + r {
            let reg = regs.entry((x.div_euclid(32), z.div_euclid(32))).or_insert_with(|| Region::open(&format!("{}/r.{}.{}.mca", dir, x.div_euclid(32), z.div_euclid(32))).ok());
            let Some(reg) = reg.as_mut() else { continue };
            let (lx, lz) = (x.rem_euclid(32) as usize, z.rem_euclid(32) as usize);
            if !reg.has(lx, lz) { continue; }
            let Ok(Some(root)) = reg.chunk_nbt(lx, lz) else { continue };
            for e in root.get("Entities").map_or(&[][..], |l| l.list()) { if self.load_entity(e).is_some() { n += 1; } }
        } }
        n
    }
    /// EntityType.loadEntityRecursive for a modelled type (no passengers): create, load, add. The new entity id, None when skipped.
    pub fn load_entity(&mut self, t: &N) -> Option<i32> {
        if t.get("id")?.str() == "minecraft:end_crystal" { return self.load_crystal(t); }
        // arrows, primed TNT, falling blocks, knots, vehicles with their passengers (save_more.rs)
        if let Some(r) = self.load_more_entity(t) { return r; }
        let kind = Kind::of(t.get("id")?.str())?;
        let pos = list3(t.get("Pos"))?;
        if pos.iter().any(|v| !v.is_finite()) { return None; }
        let rot = t.get("Rotation").map_or(&[][..], |l| l.list());
        let yaw = f(rot.get(0)).unwrap_or(0.0) as f32;
        let mut m = self.new_mob(kind, pos, yaw);
        self.read_entity(&mut m, t);
        if kind == Kind::ArmorStand { m.persistent = true; self.stand_read(&mut m, t); }   // unit DT14 (mob/armor_stand.rs)
        let id = self.add_mob(m);
        // loadEntityRecursive's Passengers (save_more.rs)
        self.load_passengers(id, t);
        Some(id)
    }
    /// Entity.load and the readAdditionalSaveData chain of the modelled types.
    pub fn read_entity(&mut self, m: &mut Mob, t: &N) {
        let d = self.d.clone();
        // Entity.load
        if let Some(v) = list3(t.get("Motion")) { m.vel = v.map(|x| if x.abs() > 10.0 { 0.0 } else { x }); }
        let rot = t.get("Rotation").map_or(&[][..], |l| l.list());
        let (yaw, pitch) = (f(rot.get(0)).unwrap_or(0.0) as f32, f(rot.get(1)).unwrap_or(0.0) as f32);
        m.yaw = yaw; m.yaw_o = yaw; m.head = yaw; m.head_o = yaw; m.body = yaw; m.body_o = yaw; m.body_ctl.1 = yaw;
        m.pitch = (pitch.clamp(-90.0, 90.0)) % 360.0; m.pitch_o = m.pitch;
        m.fall = f(t.get("FallDistance")).unwrap_or(0.0) as f32;
        m.fire = t.get("Fire").map_or(0, |v| v.int() as i32);   // CompoundTag.getShort: 0 when absent (a structure template's entity; unit W9)
        if let Some(a) = t.get("Air") { m.air = a.int() as i32; }
        m.ground = t.get("OnGround").map_or(false, |v| v.int() != 0);
        if let Some(u) = uuid(t.get("UUID")) { m.uuid = u; }
        // the cave family's readAdditionalSaveData (Slime's size before the health: mob/cave.rs)
        if super::mob::cave::mine(m.kind) { self.cave_read(m, t); }
        if super::mob::water::mine(m.kind) { self.water_read(m, t); }
        if super::mob::nether::mine(m.kind) { self.neth_read(m, t); }
        if super::mob::pet::mine(m.kind) { self.pet_read(m, t); }
        if super::mob::amphib::mine(m.kind) { self.amph_read(m, t); }
        if m.kind == super::mob::Kind::Shulker { self.shulker_read(m, t); }
        if super::mob::boss::mine(m.kind) { self.boss_read(m, t); }
        // LivingEntity: AttributeMap.load before the health (save_more.rs)
        if let Some(a) = t.get("attributes") { super::save_more::attrs_read(&mut m.a, a); }
        if let Some(h) = f(t.get("Health")) { m.hp = (h as f32).clamp(0.0, m.max_hp()); }
        m.hurt_time = t.get("HurtTime").map_or(0, |v| v.int() as i32);
        m.death_time = t.get("DeathTime").map_or(0, |v| v.int() as i32);
        // Mob
        if let Some(v) = t.get("CanPickUpLoot") { m.can_pick_up = v.int() != 0; }
        m.persistent = t.get("PersistenceRequired").map_or(false, |v| v.int() != 0);
        let item = |e: &N| Item::from_nbt(&to_item_nbt(e), &d);
        let hands = t.get("HandItems").map_or(&[][..], |l| l.list());
        let armor = t.get("ArmorItems").map_or(&[][..], |l| l.list());
        for (k, e) in hands.iter().enumerate().take(2) { m.equip[k] = item(e); }
        for (k, e) in armor.iter().enumerate().take(4) { m.equip[2 + k] = item(e); }
        for (k, e) in t.get("HandDropChances").map_or(&[][..], |l| l.list()).iter().enumerate().take(2) { if let Some(v) = f(Some(e)) { m.drop_chance[k] = v as f32; } }
        for (k, e) in t.get("ArmorDropChances").map_or(&[][..], |l| l.list()).iter().enumerate().take(4) { if let Some(v) = f(Some(e)) { m.drop_chance[2 + k] = v as f32; } }
        m.left_handed = t.get("LeftHanded").map_or(false, |v| v.int() != 0);
        // Mob.readLeashData (mob/leash.rs)
        m.leash = super::mob::leash::read(t).map(Box::new);
        // AgeableMob.readAdditionalSaveData: setAge (a baby below 0)
        if let Some(a) = t.get("Age") { m.own.age = a.int() as i32; let baby = m.own.age < 0; if baby != m.baby { self.set_baby(m, baby); } }
        match kind_name(m) {
            "sheep" => { m.own.color = t.get("Color").map_or(0, |v| v.int() as u8) & 15; m.own.sheared = t.get("Sheared").map_or(false, |v| v.int() != 0); }
            "zombie" => {
                if t.get("IsBaby").map_or(false, |v| v.int() != 0) { self.set_baby(m, true); }
                m.own.break_doors = t.get("CanBreakDoors").map_or(false, |v| v.int() != 0);
                m.own.in_water_time = t.get("InWaterTime").map_or(0, |v| v.int() as i32);
            }
            "creeper" => { m.own.powered = t.get("powered").map_or(false, |v| v.int() != 0); m.own.ignited = t.get("ignited").map_or(false, |v| v.int() != 0); }
            "chicken" => if let Some(v) = t.get("EggLayTime") { m.own.egg_time = v.int() as i32; },
            "iron_golem" => { m.own.player_created = t.get("PlayerCreated").map_or(false, |v| v.int() != 0); m.own.anger_time = t.get("AngerTime").map_or(0, |v| v.int() as i32); }
            "villager" => self.read_villager(m, t),
            _ => {}
        }
        // LivingEntity.readAdditionalSaveData: makeBrain from the saved Brain (save_brain.rs)
        if let (Some(br), Some(bt)) = (m.brain.as_deref_mut(), t.get("Brain")) { super::save_brain::brain_read(br, bt); }
        // Animal's InLove, AgeableMob's ForcedAge, Pig's Saddle, AbstractHorse and its kinds (mob/breed.rs, mob/horse/)
        if m.kind.animal() { self.read_family(m, t); }
        // the raiders and the vex (mob/illager/raid.rs)
        if m.ill.is_some() { self.read_illager(m, t); }
        // CustomName: the mobs keep no name here (UNIT names): name_text reads it for when they do
        let _ = t.get("CustomName").map(|n| name_text(n.str()));
    }
    /// Villager.readAdditionalSaveData (and AbstractVillager's Offers and Inventory).
    fn read_villager(&mut self, m: &mut Mob, t: &N) {
        use super::mob::villager::{gossip::GossipType, trades::{Cost, Offer}, Prof, VType};
        let d = self.d.clone();
        let Some(v) = m.vil.as_mut() else { return };
        if let Some(vd) = t.get("VillagerData") {
            if let Some(ty) = vd.get("type") { if let Some(x) = [VType::Desert, VType::Jungle, VType::Plains, VType::Savanna, VType::Snow, VType::Swamp, VType::Taiga].iter().find(|x| x.name() == ty.str().trim_start_matches("minecraft:")) { v.ty = *x; } }
            if let Some(p) = vd.get("profession") { if let Some(x) = Prof::ALL.iter().find(|x| x.name() == p.str().trim_start_matches("minecraft:")) { v.prof = *x; } }
            if let Some(l) = vd.get("level") { v.level = (l.int() as i32).max(1); }
        }
        if let Some(x) = t.get("Xp") { v.xp = x.int() as i32; }
        v.food = t.get("FoodLevel").map_or(0, |x| x.int() as i32);
        v.last_restock = t.get("LastRestock").map_or(0, |x| x.int());
        v.last_gossip_decay = t.get("LastGossipDecay").map_or(0, |x| x.int());
        v.restocks_today = t.get("RestocksToday").map_or(0, |x| x.int() as i32);
        v.assign_when_spawned = t.get("AssignProfessionWhenSpawned").map_or(false, |x| x.int() != 0);
        for g in t.get("Gossips").map_or(&[][..], |l| l.list()) {
            let names = ["major_negative", "minor_negative", "minor_positive", "major_positive", "trading"];
            let (Some(ty), Some(u)) = (g.get("Type").and_then(|x| names.iter().position(|n| *n == x.str())), uuid(g.get("Target"))) else { continue };
            let val = g.get("Value").map_or(0, |x| x.int() as i32);
            v.gossips.add(u, GossipType::ALL[ty], val);
        }
        let item = |e: Option<&N>| e.and_then(|e| Item::from_nbt(&to_item_nbt(e), &d));
        if let Some(o) = t.get("Offers") {
            let mut offers = vec![];
            for r in o.get("Recipes").map_or(&[][..], |l| l.list()) {
                let (Some(a), Some(res)) = (item(r.get("buy")), item(r.get("sell"))) else { continue };
                let b = item(r.get("buyB"));
                let mut of = Offer::new(Cost::new(&a.id, a.n), b.map(|b| Cost::new(&b.id, b.n)), res, r.get("maxUses").map_or(4, |x| x.int() as i32), r.get("xp").map_or(1, |x| x.int() as i32), f(r.get("priceMultiplier")).unwrap_or(0.0) as f32);
                of.uses = r.get("uses").map_or(0, |x| x.int() as i32);
                of.reward_exp = r.get("rewardExp").map_or(true, |x| x.int() != 0);
                of.special = r.get("specialPrice").map_or(0, |x| x.int() as i32);
                of.demand = r.get("demand").map_or(0, |x| x.int() as i32);
                offers.push(of);
            }
            v.offers = Some(offers);
        }
        for (k, e) in t.get("Inventory").map_or(&[][..], |l| l.list()).iter().enumerate().take(8) { v.inv[k] = item(Some(e)); }
    }
}
fn kind_name(m: &Mob) -> &'static str { m.kind.name() }

#[cfg(test)]
mod tests {
    use super::*;
    fn comp(v: Vec<(&str, N)>) -> N { N::Comp(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect()) }
    fn dl(v: [f64; 3]) -> N { N::List(v.iter().map(|&x| N::Double(x)).collect()) }
    fn srv() -> Server { super::super::tests::world() }
    /// A saved sheep and villager come back with their position, rotation, health, colour, name, profession, gossip and offers; an
    /// unknown type is skipped; a motion over 10 is zeroed.
    #[test]
    fn entities_from_storage_loot9j() {
        let mut s = srv();
        let sheep = comp(vec![("id", N::Str("minecraft:sheep".into())), ("Pos", dl([3.5, 64.0, 4.5])), ("Motion", dl([0.0, -20.0, 0.1])), ("Rotation", N::List(vec![N::Float(90.0), N::Float(10.0)])),
            ("Health", N::Float(5.0)), ("Color", N::Byte(14)), ("Sheared", N::Byte(1)), ("Age", N::Int(-100)), ("PersistenceRequired", N::Byte(1)), ("CustomName", N::Str("{\"text\":\"Dolly\"}".into())),
            ("UUID", N::Ints(vec![1, 2, 3, 4]))]);
        let id = s.load_entity(&sheep).expect("sheep");
        let m = s.ents.get(id).expect("mob");
        assert_eq!(m.pos, [3.5, 64.0, 4.5]); assert_eq!(m.vel, [0.0, 0.0, 0.1]); assert_eq!(m.yaw, 90.0); assert_eq!(m.pitch, 10.0);
        assert_eq!(m.hp, 5.0); assert_eq!(m.own.color, 14); assert!(m.own.sheared); assert!(m.baby); assert!(m.persistent);
        assert_eq!(m.uuid, (1u128 << 96) | (2u128 << 64) | (3u128 << 32) | 4);
        assert!(s.load_entity(&comp(vec![("id", N::Str("minecraft:marker".into())), ("Pos", dl([0.0, 64.0, 0.0]))])).is_none());
        let offer = comp(vec![("buy", comp(vec![("id", N::Str("minecraft:wheat".into())), ("count", N::Int(20))])), ("sell", comp(vec![("id", N::Str("minecraft:emerald".into())), ("count", N::Int(1))])),
            ("maxUses", N::Int(16)), ("uses", N::Int(3)), ("xp", N::Int(2)), ("priceMultiplier", N::Float(0.05))]);
        let vil = comp(vec![("id", N::Str("minecraft:villager".into())), ("Pos", dl([6.5, 64.0, 6.5])),
            ("VillagerData", comp(vec![("type", N::Str("minecraft:desert".into())), ("profession", N::Str("minecraft:farmer".into())), ("level", N::Int(2))])),
            ("Xp", N::Int(15)), ("Gossips", N::List(vec![comp(vec![("Type", N::Str("minor_positive".into())), ("Target", N::Ints(vec![0, 0, 0, 9])), ("Value", N::Int(20))])])),
            ("Offers", comp(vec![("Recipes", N::List(vec![offer]))]))]);
        let id = s.load_entity(&vil).expect("villager");
        let v = s.ents.get(id).and_then(|m| m.vil.as_ref()).expect("vil");
        assert_eq!(v.ty.name(), "desert"); assert_eq!(v.prof.name(), "farmer"); assert_eq!(v.level, 2); assert_eq!(v.xp, 15);
        assert_eq!(v.gossips.value(9, super::super::mob::villager::gossip::GossipType::MinorPositive), 20);
        let o = v.offers.as_ref().expect("offers");
        assert_eq!(o.len(), 1); assert_eq!(o[0].a.item, "wheat"); assert_eq!(o[0].a.n, 20); assert_eq!(o[0].result.id, "emerald"); assert_eq!(o[0].uses, 3); assert_eq!(o[0].max_uses, 16);
    }
    /// The world seed sets the zoom and the sequences.
    #[test]
    fn world_seed_loot9j() {
        let mut s = srv();
        s.set_world_seed(-42);
        assert_eq!(s.seed, "-42");
        assert_eq!(s.ents.biomes.zoom, Some(crate::rsupport::obfuscate_seed(-42)));
        assert_eq!(*s.saved.seqs.get("minecraft:blocks/stone"), crate::rsupport::sequence(-42, Some("minecraft:blocks/stone")));
    }
}
