//! Mobs in the test server as vanilla 1.21.1 runs them (docs/proposed/FABRIC-ENGINE-v1.md section 9). The entity phase of a tick
//! (ServerLevel.tick: entityTickList.forEach -> checkDespawn, tickNonPassenger) runs every mob, arrow and primed TNT in spawn order. Each
//! function names the vanilla class:method it follows:
//!   Entity:        move (collide with step-up: collectCandidateStepUpHeights, collideWithShapes; Mth.equal sideways; setOnGroundWithMovement with
//!                  the supporting block; checkFallDamage; updateEntityAfterFallOn; stepOn; moveDist / nextStep; checkInsideBlocks; the speed factor;
//!                  fire), baseTick (fluids with updateFluidHeightAndDoFluidPushing, the eyes, fire ticks, lava, the void), push(Entity).
//!   LivingEntity:  baseTick (in wall, air supply, hurtTime, invulnerableTime, tickDeath, the hurt-by timers), tick (body rotation), aiStep (the
//!                  0.003 cut, serverAiStep, jumping, travel, pushEntities), travel (water, lava, ground with friction), jumpFromGround, hurt,
//!                  actuallyHurt with CombatRules.getDamageAfterAbsorb, knockback, die, dropAllDeathLoot, causeFallDamage / calculateFallDamage.
//!   Mob:           baseTick (ambient sounds' draws), serverAiStep (sensing, the goal selectors every other tick by tickCount + id parity,
//!                  navigation, the controls), checkDespawn, doHurtTarget, finalizeSpawn, populateDefaultEquipmentSlots, isSunBurnTick.
//! Every mob owns its own random (Entity.random, a LegacyRandomSource; vanilla seeds it from the clock, here from a seed sequence), and the
//! level's draws (spawn rolls, drops) use Level.random (`s.rt.random`).
pub mod attr;
pub mod deaths;
pub mod blocks;
pub mod goals;
pub mod path;
pub mod spawn;
pub mod boom;
pub mod arrow;
pub mod loot;
pub mod track;
pub mod brain;
pub mod golem;
pub mod villager;
pub mod ride;
pub mod potion;
pub mod thrown;
pub mod undead;
pub mod witch;
pub mod xp;
pub mod breed;
pub mod horse;
pub mod cave;
pub mod slime;
pub mod navtrace;
pub mod phantom;
pub mod water;
pub mod nether;
pub mod amphib;
pub mod shulker;
pub mod fireball;
pub mod piglin;
pub mod hoglin;
pub mod illager;
pub mod pet;
pub mod lightning;
pub mod enchant;
pub mod enchant_data;
pub mod trader;
pub mod bell;
pub mod boss;
pub mod leash;
pub mod enchant_more;
pub mod hatch;
pub mod sculk;
pub mod u15;
pub mod mech;
pub mod armor_stand;
pub mod fastact;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod u1_tests;
#[cfg(test)]
mod cave_tests;
#[cfg(test)]
mod dt12_tests;
#[cfg(test)]
mod nether_tests;
#[cfg(test)]
mod u9_tests;
#[cfg(test)]
mod u14_tests;
#[cfg(test)]
mod fastspawn_tests;

use super::items::{Item, Slot};
use super::Server;
use crate::jrand::{mth_cos, mth_sin, JRandom};
use crate::sim::Sim;
use attr::{Attrs, Op};
use blocks::Table;
use goals::Sel;
use path::Nav;
#[allow(unused_imports)] use std::collections::HashMap;          // unit E3: its maps went to wg::fx; kept for the tests and other units
use std::rc::Rc;

pub const DEG: f32 = 0.017453292f32;

/// The mob types (every 1.21.1 mob's EntityType). Only the `implemented` ones are ever created (natural spawning, /summon, reinforcements, any
/// other path goes through `Kind::of`, which knows only those); the rest are registered so each family's unit can flip its kinds on
/// (`family` is the ownership map). One kind per line: a unit adds its arms on its own lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Kind {
    Zombie,
    Skeleton,
    Creeper,
    Spider,
    Cow,
    Pig,
    Sheep,
    Chicken,
    IronGolem,
    Villager,
    Husk,
    Drowned,
    ZombieVillager,
    ZombifiedPiglin,
    Stray,
    WitherSkeleton,
    Bogged,
    Enderman,
    Endermite,
    Silverfish,
    CaveSpider,
    Slime,
    MagmaCube,
    Witch,
    Phantom,
    Blaze,
    Ghast,
    Piglin,
    PiglinBrute,
    Hoglin,
    Zoglin,
    Strider,
    Shulker,
    EnderDragon,
    Wither,
    Guardian,
    ElderGuardian,
    Pillager,
    Vindicator,
    Evoker,
    Illusioner,
    Ravager,
    Vex,
    Breeze,
    Warden,
    Horse,
    Donkey,
    Mule,
    SkeletonHorse,
    ZombieHorse,
    Llama,
    TraderLlama,
    Wolf,
    Cat,
    Ocelot,
    Fox,
    Rabbit,
    Goat,
    Bee,
    Frog,
    Tadpole,
    Armadillo,
    Parrot,
    Turtle,
    Panda,
    PolarBear,
    Mooshroom,
    Sniffer,
    Camel,
    Axolotl,
    Squid,
    GlowSquid,
    Cod,
    Salmon,
    Pufferfish,
    TropicalFish,
    Dolphin,
    Allay,
    Bat,
    WanderingTrader,
    SnowGolem,
    ArmorStand,
}
/// Which unit owns a kind's behaviour (docs/proposed/FABRIC-ENGINE-v1.md section 9): Base = the first mobs (done), Golem and Villager (done, 8a-8f),
/// the rest one unit each.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Fam { Base, Golem, Villager, Illager, Witch, Zombie, Skeleton, Cave, Nether, End, Water, Horse, Pet }
/// EntityType.Builder of a kind: name, MobCategory, sized (width, height), eyeHeight (default height x 0.85F), clientTrackingRange (default 5),
/// fireImmune.
pub struct Info { pub name: &'static str, pub cat: Cat, pub w: f32, pub h: f32, pub eye: f32, pub track: i32, pub fire: bool }
const fn inf(name: &'static str, cat: Cat, w: f32, h: f32, eye: f32, track: i32, fire: bool) -> Info { Info { name, cat, w, h, eye, track, fire } }
/// In `Kind` order (`Kind as usize`).
pub const INFO: &[Info] = &[
    inf("zombie", Cat::Monster, 0.6, 1.95, 1.74, 8, false),
    inf("skeleton", Cat::Monster, 0.6, 1.99, 1.74, 8, false),
    inf("creeper", Cat::Monster, 0.6, 1.7, 1.7 * 0.85, 8, false),
    inf("spider", Cat::Monster, 1.4, 0.9, 0.65, 8, false),
    inf("cow", Cat::Creature, 0.9, 1.4, 1.3, 10, false),
    inf("pig", Cat::Creature, 0.9, 0.9, 0.9 * 0.85, 10, false),
    inf("sheep", Cat::Creature, 0.9, 1.3, 1.235, 10, false),
    inf("chicken", Cat::Creature, 0.4, 0.7, 0.644, 10, false),
    inf("iron_golem", Cat::Misc, 1.4, 2.7, 2.7 * 0.85, 10, false),
    // vanilla's category is MISC; the server has always used CREATURE here (the villager tests pin it)
    inf("villager", Cat::Creature, 0.6, 1.95, 1.62, 10, false),
    inf("husk", Cat::Monster, 0.6, 1.95, 1.74, 8, false),
    inf("drowned", Cat::Monster, 0.6, 1.95, 1.74, 8, false),
    inf("zombie_villager", Cat::Monster, 0.6, 1.95, 1.74, 8, false),
    inf("zombified_piglin", Cat::Monster, 0.6, 1.95, 1.79, 8, true),
    inf("stray", Cat::Monster, 0.6, 1.99, 1.74, 8, false),
    inf("wither_skeleton", Cat::Monster, 0.7, 2.4, 2.1, 8, true),
    inf("bogged", Cat::Monster, 0.6, 1.99, 1.74, 8, false),
    inf("enderman", Cat::Monster, 0.6, 2.9, 2.55, 8, false),
    inf("endermite", Cat::Monster, 0.4, 0.3, 0.13, 8, false),
    inf("silverfish", Cat::Monster, 0.4, 0.3, 0.13, 8, false),
    inf("cave_spider", Cat::Monster, 0.7, 0.5, 0.45, 8, false),
    inf("slime", Cat::Monster, 0.52, 0.52, 0.325, 10, false),
    inf("magma_cube", Cat::Monster, 0.52, 0.52, 0.325, 8, true),
    inf("witch", Cat::Monster, 0.6, 1.95, 1.62, 8, false),
    inf("phantom", Cat::Monster, 0.9, 0.5, 0.175, 8, false),
    inf("blaze", Cat::Monster, 0.6, 1.8, 1.8 * 0.85, 8, true),
    inf("ghast", Cat::Monster, 4.0, 4.0, 2.6, 10, true),
    inf("piglin", Cat::Monster, 0.6, 1.95, 1.79, 8, false),
    inf("piglin_brute", Cat::Monster, 0.6, 1.95, 1.79, 8, false),
    inf("hoglin", Cat::Monster, 1.3964844, 1.4, 1.4 * 0.85, 8, false),
    inf("zoglin", Cat::Monster, 1.3964844, 1.4, 1.4 * 0.85, 8, true),
    inf("strider", Cat::Creature, 0.9, 1.7, 1.7 * 0.85, 10, true),
    inf("shulker", Cat::Monster, 1.0, 1.0, 0.5, 10, true),
    inf("ender_dragon", Cat::Monster, 16.0, 8.0, 8.0 * 0.85, 10, true),
    inf("wither", Cat::Monster, 0.9, 3.5, 3.5 * 0.85, 10, true),
    inf("guardian", Cat::Monster, 0.85, 0.85, 0.425, 8, false),
    inf("elder_guardian", Cat::Monster, 1.9975, 1.9975, 0.99875, 10, false),
    inf("pillager", Cat::Monster, 0.6, 1.95, 1.95 * 0.85, 8, false),
    inf("vindicator", Cat::Monster, 0.6, 1.95, 1.95 * 0.85, 8, false),
    inf("evoker", Cat::Monster, 0.6, 1.95, 1.95 * 0.85, 8, false),
    inf("illusioner", Cat::Monster, 0.6, 1.95, 1.95 * 0.85, 8, false),
    inf("ravager", Cat::Monster, 1.95, 2.2, 2.2 * 0.85, 10, false),
    inf("vex", Cat::Monster, 0.4, 0.8, 0.51875, 8, true),
    inf("breeze", Cat::Monster, 0.6, 1.77, 1.3452, 10, false),
    inf("warden", Cat::Monster, 0.9, 2.9, 2.9 * 0.85, 16, true),
    inf("horse", Cat::Creature, 1.3964844, 1.6, 1.52, 10, false),
    inf("donkey", Cat::Creature, 1.3964844, 1.5, 1.425, 10, false),
    inf("mule", Cat::Creature, 1.3964844, 1.6, 1.52, 8, false),
    inf("skeleton_horse", Cat::Creature, 1.3964844, 1.6, 1.52, 10, false),
    inf("zombie_horse", Cat::Creature, 1.3964844, 1.6, 1.52, 10, false),
    inf("llama", Cat::Creature, 0.9, 1.87, 1.7765, 10, false),
    inf("trader_llama", Cat::Creature, 0.9, 1.87, 1.7765, 10, false),
    inf("wolf", Cat::Creature, 0.6, 0.85, 0.68, 10, false),
    inf("cat", Cat::Creature, 0.6, 0.7, 0.35, 8, false),
    inf("ocelot", Cat::Creature, 0.6, 0.7, 0.7 * 0.85, 10, false),
    inf("fox", Cat::Creature, 0.6, 0.7, 0.4, 8, false),
    inf("rabbit", Cat::Creature, 0.4, 0.5, 0.5 * 0.85, 8, false),
    inf("goat", Cat::Creature, 0.9, 1.3, 1.3 * 0.85, 10, false),
    inf("bee", Cat::Creature, 0.7, 0.6, 0.3, 8, false),
    inf("frog", Cat::Creature, 0.5, 0.5, 0.5 * 0.85, 10, false),
    inf("tadpole", Cat::Creature, 0.4, 0.3, 0.19500001, 10, false),
    inf("armadillo", Cat::Creature, 0.7, 0.65, 0.26, 10, false),
    inf("parrot", Cat::Creature, 0.5, 0.9, 0.54, 8, false),
    inf("turtle", Cat::Creature, 1.2, 0.4, 0.4 * 0.85, 10, false),
    inf("panda", Cat::Creature, 1.3, 1.25, 1.25 * 0.85, 10, false),
    inf("polar_bear", Cat::Creature, 1.4, 1.4, 1.4 * 0.85, 10, false),
    inf("mooshroom", Cat::Creature, 0.9, 1.4, 1.3, 10, false),
    inf("sniffer", Cat::Creature, 1.9, 1.75, 1.05, 10, false),
    inf("camel", Cat::Creature, 1.7, 2.375, 2.275, 10, false),
    inf("axolotl", Cat::Axolotls, 0.75, 0.42, 0.2751, 10, false),
    inf("squid", Cat::WaterCreature, 0.8, 0.8, 0.4, 8, false),
    inf("glow_squid", Cat::UndergroundWater, 0.8, 0.8, 0.4, 10, false),
    inf("cod", Cat::WaterAmbient, 0.5, 0.3, 0.195, 4, false),
    inf("salmon", Cat::WaterAmbient, 0.7, 0.4, 0.26, 4, false),
    inf("pufferfish", Cat::WaterAmbient, 0.7, 0.7, 0.455, 4, false),
    inf("tropical_fish", Cat::WaterAmbient, 0.5, 0.4, 0.26, 4, false),
    inf("dolphin", Cat::WaterCreature, 0.9, 0.6, 0.3, 5, false),
    inf("allay", Cat::Creature, 0.35, 0.6, 0.36, 8, false),
    inf("bat", Cat::Ambient, 0.5, 0.9, 0.45, 5, false),
    inf("wandering_trader", Cat::Creature, 0.6, 1.95, 1.62, 10, false),
    inf("snow_golem", Cat::Misc, 0.7, 1.9, 1.7, 8, false),
    inf("armor_stand", Cat::Misc, 0.5, 1.975, 1.7775, 10, false),
];
/// MobCategory with its max instances per chunk, friendly and persistent flags, despawn distances.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Cat { Monster, Creature, Ambient, Axolotls, UndergroundWater, WaterCreature, WaterAmbient, Misc }
impl Cat {
    pub const SPAWNING: [Cat; 7] = [Cat::Monster, Cat::Creature, Cat::Ambient, Cat::Axolotls, Cat::UndergroundWater, Cat::WaterCreature, Cat::WaterAmbient];
    pub fn max(self) -> i32 { match self { Cat::Monster => 70, Cat::Creature => 10, Cat::Ambient => 15, Cat::Axolotls | Cat::UndergroundWater | Cat::WaterCreature => 5, Cat::WaterAmbient => 20, Cat::Misc => -1 } }
    pub fn friendly(self) -> bool { self != Cat::Monster }
    pub fn persistent(self) -> bool { matches!(self, Cat::Creature | Cat::Misc) }
    pub fn despawn(self) -> i32 { if self == Cat::WaterAmbient { 64 } else { 128 } }
    pub fn no_despawn(self) -> i32 { 32 }
    pub fn name(self) -> &'static str { match self { Cat::Monster => "monster", Cat::Creature => "creature", Cat::Ambient => "ambient", Cat::Axolotls => "axolotls", Cat::UndergroundWater => "underground_water_creature", Cat::WaterCreature => "water_creature", Cat::WaterAmbient => "water_ambient", Cat::Misc => "misc" } }
}
impl Kind {
    /// Every kind, in `Kind` order.
    pub const ALL: &'static [Kind] = &[
        Kind::Zombie, Kind::Skeleton, Kind::Creeper, Kind::Spider, Kind::Cow, Kind::Pig, Kind::Sheep, Kind::Chicken, Kind::IronGolem, Kind::Villager,
        Kind::Husk, Kind::Drowned, Kind::ZombieVillager, Kind::ZombifiedPiglin, Kind::Stray, Kind::WitherSkeleton, Kind::Bogged,
        Kind::Enderman, Kind::Endermite, Kind::Silverfish, Kind::CaveSpider, Kind::Slime, Kind::MagmaCube, Kind::Witch, Kind::Phantom,
        Kind::Blaze, Kind::Ghast, Kind::Piglin, Kind::PiglinBrute, Kind::Hoglin, Kind::Zoglin, Kind::Strider,
        Kind::Shulker, Kind::EnderDragon, Kind::Wither, Kind::Guardian, Kind::ElderGuardian,
        Kind::Pillager, Kind::Vindicator, Kind::Evoker, Kind::Illusioner, Kind::Ravager, Kind::Vex, Kind::Breeze, Kind::Warden,
        Kind::Horse, Kind::Donkey, Kind::Mule, Kind::SkeletonHorse, Kind::ZombieHorse, Kind::Llama, Kind::TraderLlama,
        Kind::Wolf, Kind::Cat, Kind::Ocelot, Kind::Fox, Kind::Rabbit, Kind::Goat, Kind::Bee, Kind::Frog, Kind::Tadpole, Kind::Armadillo, Kind::Parrot,
        Kind::Turtle, Kind::Panda, Kind::PolarBear, Kind::Mooshroom, Kind::Sniffer, Kind::Camel, Kind::Axolotl,
        Kind::Squid, Kind::GlowSquid, Kind::Cod, Kind::Salmon, Kind::Pufferfish, Kind::TropicalFish, Kind::Dolphin,
        Kind::Allay, Kind::Bat, Kind::WanderingTrader, Kind::SnowGolem, Kind::ArmorStand,
    ];
    pub fn info(self) -> &'static Info { &INFO[self as usize] }
    pub fn name(self) -> &'static str { self.info().name }
    /// The kinds whose behaviour the server runs: only these are ever made. A family's unit adds its kinds here when it lands.
    pub fn implemented(self) -> bool {
        match self {
            Kind::Zombie | Kind::Skeleton | Kind::Creeper | Kind::Spider | Kind::Cow | Kind::Pig | Kind::Sheep | Kind::Chicken | Kind::IronGolem | Kind::Villager => true,
            Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin | Kind::Stray | Kind::WitherSkeleton | Kind::Bogged | Kind::Witch => true,
            // unit U2 (mob/horse/)
            Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Llama | Kind::TraderLlama | Kind::Camel => true,
            Kind::Enderman | Kind::Endermite | Kind::Silverfish | Kind::CaveSpider | Kind::Slime | Kind::MagmaCube | Kind::Phantom | Kind::Bat => true,
            // unit U6 (mob/water/)
            Kind::Guardian | Kind::ElderGuardian | Kind::Squid | Kind::GlowSquid | Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish | Kind::Dolphin => true,
            // unit U5 (mob/nether.rs)
            Kind::Blaze | Kind::Ghast | Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin | Kind::Zoglin | Kind::Strider => true,
            // unit U9 (mob/trader.rs)
            Kind::WanderingTrader => true,
            // unit U4 (mob/illager/)
            Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Ravager | Kind::Vex | Kind::SnowGolem => true,
            // unit U7 (mob/pet/)
            Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Parrot | Kind::Rabbit | Kind::Fox | Kind::PolarBear | Kind::Mooshroom => true,
            // unit U8 (mob/amphib/, mob/shulker.rs)
            Kind::Axolotl | Kind::Turtle | Kind::Frog | Kind::Tadpole | Kind::Shulker => true,
            // unit U11 (mob/boss/)
            Kind::Wither | Kind::Breeze => true,
            // unit U13 (mob/boss/dragon.rs)
            Kind::EnderDragon => true,
            // unit U10 (mob/pet/: bee.rs, fly.rs)
            Kind::Bee | Kind::Goat | Kind::Armadillo | Kind::Panda | Kind::Sniffer => true,
            // unit U12 (mob/boss/: warden.rs, allay.rs)
            Kind::Warden | Kind::Allay => true,
            // unit DT14 (mob/armor_stand.rs)
            Kind::ArmorStand => true,
        }
    }
    /// An implemented kind by its id (with or without the namespace): what spawning, /summon and every other maker of mobs asks.
    pub fn of(n: &str) -> Option<Kind> { Kind::by_name(n).filter(|k| k.implemented()) }
    /// Any registered kind by its id.
    pub fn by_name(n: &str) -> Option<Kind> { let n = n.trim_start_matches("minecraft:"); Kind::ALL.iter().copied().find(|k| k.name() == n) }
    pub fn cat(self) -> Cat { self.info().cat }
    /// The unit that owns the kind.
    pub fn family(self) -> Fam {
        match self {
            Kind::Zombie | Kind::Skeleton | Kind::Creeper | Kind::Spider | Kind::Cow | Kind::Pig | Kind::Sheep | Kind::Chicken | Kind::ArmorStand => Fam::Base,
            Kind::IronGolem => Fam::Golem,
            Kind::Villager => Fam::Villager,
            Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Ravager | Kind::Vex => Fam::Illager,
            Kind::Witch => Fam::Witch,
            Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin => Fam::Zombie,
            Kind::Stray | Kind::WitherSkeleton | Kind::Bogged => Fam::Skeleton,
            Kind::Enderman | Kind::Endermite | Kind::Silverfish | Kind::CaveSpider | Kind::Slime | Kind::MagmaCube | Kind::Phantom | Kind::Bat => Fam::Cave,
            Kind::Blaze | Kind::Ghast | Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin | Kind::Zoglin | Kind::Strider => Fam::Nether,
            Kind::Shulker | Kind::EnderDragon | Kind::Wither | Kind::Warden | Kind::Breeze => Fam::End,
            Kind::Guardian | Kind::ElderGuardian | Kind::Squid | Kind::GlowSquid | Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish
                | Kind::Dolphin | Kind::Axolotl | Kind::Turtle | Kind::Frog | Kind::Tadpole => Fam::Water,
            Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Llama | Kind::TraderLlama | Kind::Camel => Fam::Horse,
            Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Parrot | Kind::Fox | Kind::Rabbit | Kind::Goat | Kind::Bee | Kind::Armadillo | Kind::Panda | Kind::PolarBear
                | Kind::Mooshroom | Kind::Sniffer | Kind::Allay | Kind::SnowGolem | Kind::WanderingTrader => Fam::Pet,
        }
    }
    /// EntityType.Builder.sized and eyeHeight (default height x 0.85).
    pub fn dims(self) -> (f32, f32, f32) { let i = self.info(); (i.w, i.h, i.eye) }
    /// EntityType.clientTrackingRange (chunks).
    pub fn tracking(self) -> i32 { self.info().track }
    pub fn monster(self) -> bool { self.cat() == Cat::Monster }
    /// EntityTypeTags.UNDEAD (#skeletons, #zombies, wither, phantom); also IGNORES_POISON_AND_REGEN and INVERTED_HEALING_AND_HARM.
    pub fn undead(self) -> bool {
        matches!(self, Kind::Zombie | Kind::Skeleton | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin | Kind::Stray | Kind::WitherSkeleton
            | Kind::Bogged | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Zoglin | Kind::Phantom | Kind::Wither)
    }
    /// EntityTypeTags.ARTHROPOD.
    pub fn arthropod(self) -> bool { matches!(self, Kind::Bee | Kind::Endermite | Kind::Silverfish | Kind::Spider | Kind::CaveSpider) }
    /// EntityTypeTags.ILLAGER.
    pub fn illager(self) -> bool { matches!(self, Kind::Evoker | Kind::Illusioner | Kind::Pillager | Kind::Vindicator) }
    /// The type's class extends Animal.
    pub fn animal(self) -> bool {
        matches!(self, Kind::Cow | Kind::Pig | Kind::Sheep | Kind::Chicken | Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Llama
            | Kind::TraderLlama | Kind::Camel | Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Fox | Kind::Rabbit | Kind::Goat | Kind::Bee | Kind::Frog | Kind::Armadillo
            | Kind::Parrot | Kind::Turtle | Kind::Panda | Kind::PolarBear | Kind::Mooshroom | Kind::Sniffer | Kind::Axolotl | Kind::Hoglin | Kind::Strider)
    }
    /// The type's createAttributes (DefaultAttributes).
    pub fn attrs(self) -> Attrs {
        let mut a = Attrs::living();
        a.follow.base = 16.0;
        let f = |x: f32| x as f64;
        // AbstractHorse.createBaseHorseAttributes, AbstractChestedHorse.createBaseChestedHorseAttributes
        let horse = |a: &mut Attrs| { a.jump.base = 0.7; a.max_health.base = 53.0; a.speed.base = f(0.225); a.step.base = 1.0; a.safe_fall.base = 6.0; a.fall_mult.base = 0.5; };
        let chested = |a: &mut Attrs| { horse(a); a.speed.base = f(0.175); a.jump.base = 0.5; };
        let zombie = |a: &mut Attrs| { a.follow.base = 35.0; a.speed.base = f(0.23); a.damage.base = 3.0; a.armor.base = 2.0; };
        match self {
            Kind::Zombie => { zombie(&mut a); }
            Kind::Skeleton | Kind::Creeper => { a.speed.base = 0.25; }
            Kind::Spider => { a.max_health.base = 16.0; a.speed.base = 0.3f32 as f64; }
            Kind::Cow => { a.max_health.base = 10.0; a.speed.base = 0.2f32 as f64; }
            Kind::Pig => { a.max_health.base = 10.0; a.speed.base = 0.25; }
            Kind::Sheep => { a.max_health.base = 8.0; a.speed.base = 0.23f32 as f64; }
            Kind::Chicken => { a.max_health.base = 4.0; a.speed.base = 0.25; }
            // IronGolem.createAttributes
            Kind::IronGolem => { a.max_health.base = 100.0; a.speed.base = 0.25; a.kb_res.base = 1.0; a.damage.base = 15.0; a.step.base = 1.0; }
            // Villager.createAttributes
            Kind::Villager => { a.speed.base = 0.5; a.follow.base = 48.0; }
            Kind::Husk => { zombie(&mut a); }
            Kind::Drowned => { zombie(&mut a); a.step.base = 1.0; }
            Kind::ZombieVillager => { zombie(&mut a); }
            Kind::ZombifiedPiglin => { zombie(&mut a); a.reinforce.base = 0.0; a.speed.base = f(0.23); a.damage.base = 5.0; }
            Kind::Stray => { a.speed.base = 0.25; }
            Kind::WitherSkeleton => { a.speed.base = 0.25; }
            Kind::Bogged => { a.speed.base = 0.25; a.max_health.base = 16.0; }
            Kind::Enderman => { a.max_health.base = 40.0; a.speed.base = f(0.3); a.damage.base = 7.0; a.follow.base = 64.0; a.step.base = 1.0; }
            Kind::Endermite => { a.max_health.base = 8.0; a.speed.base = 0.25; a.damage.base = 2.0; }
            Kind::Silverfish => { a.max_health.base = 8.0; a.speed.base = 0.25; a.damage.base = 1.0; }
            Kind::CaveSpider => { a.max_health.base = 12.0; a.speed.base = f(0.3); }
            Kind::Slime => {}
            Kind::MagmaCube => { a.speed.base = f(0.2); }
            Kind::Witch => { a.max_health.base = 26.0; a.speed.base = 0.25; }
            Kind::Phantom => {}
            Kind::Blaze => { a.damage.base = 6.0; a.speed.base = f(0.23); a.follow.base = 48.0; }
            Kind::Ghast => { a.max_health.base = 10.0; a.follow.base = 100.0; }
            Kind::Piglin => { a.max_health.base = 16.0; a.speed.base = f(0.35); a.damage.base = 5.0; }
            Kind::PiglinBrute => { a.max_health.base = 50.0; a.speed.base = f(0.35); a.damage.base = 7.0; }
            Kind::Hoglin => { a.max_health.base = 40.0; a.speed.base = f(0.3); a.kb_res.base = f(0.6); a.attack_kb.base = 1.0; a.damage.base = 6.0; }
            Kind::Zoglin => { a.max_health.base = 40.0; a.speed.base = f(0.3); a.kb_res.base = f(0.6); a.attack_kb.base = 1.0; a.damage.base = 6.0; }
            Kind::Strider => { a.speed.base = f(0.175); a.follow.base = 16.0; }
            Kind::Shulker => { a.max_health.base = 30.0; }
            Kind::EnderDragon => { a.max_health.base = 200.0; }
            Kind::Wither => { a.max_health.base = 300.0; a.speed.base = f(0.6); a.fly.base = f(0.6); a.follow.base = 40.0; a.armor.base = 4.0; }
            Kind::Guardian => { a.damage.base = 6.0; a.speed.base = 0.5; a.follow.base = 16.0; a.max_health.base = 30.0; }
            Kind::ElderGuardian => { a.damage.base = 8.0; a.speed.base = f(0.3); a.follow.base = 16.0; a.max_health.base = 80.0; }
            Kind::Pillager => { a.speed.base = f(0.35); a.max_health.base = 24.0; a.damage.base = 5.0; a.follow.base = 32.0; }
            Kind::Vindicator => { a.speed.base = f(0.35); a.follow.base = 12.0; a.max_health.base = 24.0; a.damage.base = 5.0; }
            Kind::Evoker => { a.speed.base = 0.5; a.follow.base = 12.0; a.max_health.base = 24.0; }
            Kind::Illusioner => { a.speed.base = 0.5; a.follow.base = 18.0; a.max_health.base = 32.0; }
            Kind::Ravager => { a.max_health.base = 100.0; a.speed.base = 0.3; a.kb_res.base = 0.75; a.damage.base = 12.0; a.attack_kb.base = 1.5; a.follow.base = 32.0; a.step.base = 1.0; }
            Kind::Vex => { a.max_health.base = 14.0; a.damage.base = 4.0; }
            Kind::Breeze => { a.speed.base = f(0.63); a.max_health.base = 30.0; a.follow.base = 24.0; a.damage.base = 3.0; }
            Kind::Warden => { a.max_health.base = 500.0; a.speed.base = f(0.3); a.kb_res.base = 1.0; a.attack_kb.base = 1.5; a.damage.base = 30.0; }
            Kind::Horse => { horse(&mut a); }
            Kind::Donkey => { chested(&mut a); }
            Kind::Mule => { chested(&mut a); }
            Kind::SkeletonHorse => { horse(&mut a); a.max_health.base = 15.0; a.speed.base = f(0.2); }
            Kind::ZombieHorse => { horse(&mut a); a.max_health.base = 15.0; a.speed.base = f(0.2); }
            Kind::Llama => { chested(&mut a); a.follow.base = 40.0; }
            Kind::TraderLlama => { chested(&mut a); a.follow.base = 40.0; }
            Kind::Wolf => { a.speed.base = f(0.3); a.max_health.base = 8.0; a.damage.base = 4.0; }
            Kind::Cat => { a.max_health.base = 10.0; a.speed.base = f(0.3); a.damage.base = 3.0; }
            Kind::Ocelot => { a.max_health.base = 10.0; a.speed.base = f(0.3); a.damage.base = 3.0; }
            Kind::Fox => { a.speed.base = f(0.3); a.max_health.base = 10.0; a.follow.base = 32.0; a.damage.base = 2.0; a.safe_fall.base = 5.0; }
            Kind::Rabbit => { a.max_health.base = 3.0; a.speed.base = f(0.3); a.damage.base = 3.0; }
            Kind::Goat => { a.max_health.base = 10.0; a.speed.base = f(0.2); a.damage.base = 2.0; }
            Kind::Bee => { a.max_health.base = 10.0; a.fly.base = f(0.6); a.speed.base = f(0.3); a.damage.base = 2.0; a.follow.base = 48.0; }
            Kind::Frog => { a.speed.base = 1.0; a.max_health.base = 10.0; a.damage.base = 10.0; a.step.base = 1.0; }
            Kind::Tadpole => { a.speed.base = 1.0; a.max_health.base = 6.0; }
            Kind::Armadillo => { a.max_health.base = 12.0; a.speed.base = 0.14; }
            Kind::Parrot => { a.max_health.base = 6.0; a.fly.base = f(0.4); a.speed.base = f(0.2); a.damage.base = 3.0; }
            Kind::Turtle => { a.max_health.base = 30.0; a.speed.base = 0.25; a.step.base = 1.0; }
            Kind::Panda => { a.speed.base = f(0.15); a.damage.base = 6.0; }
            Kind::PolarBear => { a.max_health.base = 30.0; a.follow.base = 20.0; a.speed.base = 0.25; a.damage.base = 6.0; }
            Kind::Mooshroom => { a.max_health.base = 10.0; a.speed.base = f(0.2); }
            Kind::Sniffer => { a.speed.base = f(0.1); a.max_health.base = 14.0; }
            Kind::Camel => { horse(&mut a); a.max_health.base = 32.0; a.speed.base = f(0.09); a.jump.base = f(0.42); a.step.base = 1.5; }
            Kind::Axolotl => { a.max_health.base = 14.0; a.speed.base = 1.0; a.damage.base = 2.0; a.step.base = 1.0; }
            Kind::Squid => { a.max_health.base = 10.0; }
            Kind::GlowSquid => { a.max_health.base = 10.0; }
            Kind::Cod => { a.max_health.base = 3.0; }
            Kind::Salmon => { a.max_health.base = 3.0; }
            Kind::Pufferfish => { a.max_health.base = 3.0; }
            Kind::TropicalFish => { a.max_health.base = 3.0; }
            Kind::Dolphin => { a.max_health.base = 10.0; a.speed.base = f(1.2); a.damage.base = 3.0; }
            Kind::Allay => { a.max_health.base = 20.0; a.fly.base = f(0.1); a.speed.base = f(0.1); a.damage.base = 2.0; a.follow.base = 48.0; }
            Kind::Bat => { a.max_health.base = 6.0; }
            Kind::WanderingTrader => {}
            Kind::SnowGolem => { a.max_health.base = 4.0; a.speed.base = f(0.2); }
            // ArmorStand.createAttributes: the living ones and STEP_HEIGHT 0
            Kind::ArmorStand => { a.step.base = 0.0; }
        }
        a
    }
    /// Mob.xpReward.
    pub fn xp(self) -> i32 { if self.monster() { 5 } else { 0 } }
    /// EntityTypeTags.CAN_BREATHE_UNDER_WATER (#undead and the water mobs).
    pub fn breathes_water(self) -> bool {
        self.undead() || matches!(self, Kind::Axolotl | Kind::Frog | Kind::Guardian | Kind::ElderGuardian | Kind::Turtle | Kind::GlowSquid | Kind::Cod | Kind::Pufferfish
            | Kind::Salmon | Kind::Squid | Kind::TropicalFish | Kind::Tadpole)
    }
    /// EntityTypeTags.FALL_DAMAGE_IMMUNE (EntityTypeTagsProvider).
    pub fn fall_immune(self) -> bool {
        matches!(self, Kind::IronGolem | Kind::SnowGolem | Kind::Shulker | Kind::Allay | Kind::Bat | Kind::Bee | Kind::Blaze | Kind::Cat | Kind::Chicken | Kind::Ghast
            | Kind::Phantom | Kind::MagmaCube | Kind::Ocelot | Kind::Parrot | Kind::Wither | Kind::Breeze)
    }
    /// LivingEntity.decreaseAirSupply overridden to keep the air (IronGolem).
    pub fn keeps_air(self) -> bool { self == Kind::IronGolem }
    /// Mob.getAmbientSound is not null (Creeper and AbstractGolem have none, Bee and Tadpole return null (unit DT12): Mob.playAmbientSound then draws no pitch).
    pub fn has_ambient_sound(self) -> bool { !matches!(self, Kind::Creeper | Kind::IronGolem | Kind::Slime | Kind::MagmaCube | Kind::Bee | Kind::Tadpole) }
    /// EntityType.Builder.fireImmune.
    pub fn fire_immune(self) -> bool { self.info().fire }
}

/// A mob's synched data that changed since ServerEntity.sendChanges last ran (DATA_SHARED_FLAGS_ID, DATA_HEALTH_ID, the type's own).
#[derive(Clone, Copy, Debug, Default)]
pub struct Dirty { pub flags: bool, pub health: bool, pub mob_flags: bool, pub own: bool, pub living_flags: bool, pub equip: bool }

/// The type's own state.
#[derive(Clone, Debug, Default)]
pub struct Own {
    // Zombie
    pub in_water_time: i32, pub conversion: i32, pub converting: bool, pub break_doors: bool,
    // Creeper
    pub swell: i32, pub old_swell: i32, pub swell_dir: i32, pub ignited: bool, pub powered: bool,
    // Chicken
    pub egg_time: i32,
    // Sheep
    pub color: u8, pub sheared: bool, pub eat_anim: i32,
    // AgeableMob
    pub age: i32, pub in_love: i32,
    // Spider: DATA_FLAGS_ID bit 0 (climbing)
    pub climbing: bool,
    /// The fire bit of DATA_SHARED_FLAGS_ID as last set.
    pub fire_flag: bool,
    // IronGolem: DATA_FLAGS_ID bit 0 (isPlayerCreated), attackAnimationTick, offerFlowerTick; NeutralMob: remainingPersistentAngerTime and
    // persistentAngerTarget (the entity id stands for the UUID)
    pub player_created: bool, pub attack_anim: i32, pub offer_flower: i32, pub anger_time: i32, pub anger_target: Option<i32>,
    // AgeableMob.forcedAge, Animal.loveCause (a player's entity id); Pig's ItemBasedSteering: DATA_SADDLE_ID, boosting, boostTime, DATA_BOOST_TIME (mob/breed.rs)
    pub forced_age: i32, pub love_cause: Option<i32>, pub saddle: bool, pub boosting: bool, pub boost_time: i32, pub boost_total: i32,
}

#[derive(Clone, Debug)]
pub struct Mob {
    pub id: i32, pub kind: Kind, pub uuid: u128,
    pub pos: [f64; 3], pub old: [f64; 3], pub vel: [f64; 3],
    pub yaw: f32, pub pitch: f32, pub yaw_o: f32, pub pitch_o: f32, pub head: f32, pub head_o: f32, pub body: f32, pub body_o: f32,
    pub ground: bool, pub hcoll: bool, pub vcoll: bool, pub fall: f32, pub fire: i32, pub first_tick: bool, pub support: Option<[i32; 3]>, pub ground_no_blocks: bool,
    pub tick_count: i32, pub rng: JRandom, pub w: f32, pub h: f32, pub eye: f32,
    pub hp: f32, pub a: Attrs, pub air: i32,
    pub invul: i32, pub last_hurt: f32, pub hurt_time: i32, pub death_time: i32, pub dead: bool, pub removed: bool,
    pub hurt_by: Option<i32>, pub hurt_by_ts: i32, pub hurt_by_player: Option<i32>, pub hurt_by_player_time: i32, pub last_hurt_mob: Option<i32>,
    pub last_damage: Option<&'static str>, pub last_damage_stamp: i64,
    pub xxa: f32, pub yya: f32, pub zza: f32, pub speed: f32, pub jumping: bool, pub no_jump_delay: i32, pub no_action: i32, pub ambient: i32,
    pub in_water: bool, pub fh_water: f64, pub fh_lava: f64, pub eye_water: bool, pub was_eye_water: bool, pub stuck: [f64; 3],
    pub move_dist: f32, pub next_step: f32, pub walk_dist: f32,
    pub persistent: bool, pub baby: bool, pub left_handed: bool, pub aggressive: bool, pub can_pick_up: bool,
    /// EquipmentSlot order: mainhand, offhand, feet, legs, chest, head.
    pub equip: [Slot; 6], pub drop_chance: [f32; 6],
    pub goals: Sel, pub targets: Sel, pub look: goals::Look, pub mv: goals::Move, pub jump_ctl: bool, pub body_ctl: (i32, f32), pub nav: Nav,
    pub seen: Vec<(i32, bool)>, pub target: Option<i32>, pub malus: [Option<f32>; blocks::PT_N],
    pub swinging: bool, pub swing_time: i32, pub using: Option<i32>, pub using_ticks: i32,
    pub own: Own, pub dirty: Dirty, pub last_pos_cell: [i32; 3],
    /// ServerEntity state for the clients: (position sent, yaw byte, pitch byte, head byte), tick count, ticks since the last teleport, ground.
    pub sent: Option<([f64; 3], i64, i64, i64)>, pub track_ticks: i64, pub track_delay: i32, pub track_ground: bool, pub sent_vel: [f64; 3], pub impulse: bool, pub hurt_marked: bool,
    /// The entity section it was filed under and the stamp of its entry (EntitySection order).
    pub section: (i32, i32, i32), pub stamp: u64,
    /// WallClimberNavigation.pathToPosition (spiders).
    pub nav_spider: Option<[i32; 3]>,
    /// LivingEntity.brain of the brain mobs (brain/mod.rs); None for the goal-selector mobs.
    pub brain: Option<Box<brain::Brain>>,
    /// The causing entity of lastDamageSource (DamageSource.getEntity, for HurtBySensor).
    pub last_damage_by: Option<i32>,
    /// The villager's own state (villager/mod.rs).
    pub vil: Option<Box<villager::Vil>>,
    /// LivingEntity.activeEffects and the absorption amount (serve/effect.rs).
    pub fx: crate::serve::effect::Effects,
    /// The zombie / skeleton / witch family's own state (undead.rs).
    pub und: Option<Box<undead::Und>>,
    /// AbstractHorse's own state (mob/horse/): horses, donkeys, mules, skeleton and zombie horses, llamas, camels.
    pub hb: Option<Box<horse::Hb>>,
    /// The cave family's own state (cave.rs).
    pub cave: Option<Box<cave::Cave>>,
    /// The water family's own state (water/).
    pub wat: Option<Box<water::Wat>>,
    /// The nether family's own state (nether.rs).
    pub neth: Option<Box<nether::Neth>>,
    /// The raiders' (illagers, ravager, witch) and the vex's own state (mob/illager/).
    pub ill: Option<Box<illager::Ill>>,
    /// The pet family's own state (pet/).
    pub pet: Option<Box<pet::Pet>>,
    /// The amphibians' own state (amphib/).
    pub amph: Option<Box<amphib::Amph>>,
    /// The shulker's own state (shulker.rs).
    pub end: Option<Box<shulker::Shul>>,
    /// The bosses' own state (boss/).
    pub boss: Option<Box<boss::Boss>>,
    /// Leashable.LeashData (leash.rs).
    pub leash: Option<Box<leash::Data>>,
}

/// What hurt something (DamageSource): the damage type, the causing and the direct entity, where it came from.
#[derive(Clone, Copy, Debug)]
pub struct Src { pub ty: &'static str, pub attacker: Option<i32>, pub direct: Option<i32>, pub pos: Option<[f64; 3]>, pub direct_vel: Option<[f64; 3]> }
impl Src {
    pub fn env(ty: &'static str) -> Src { Src { ty, attacker: None, direct: None, pos: None, direct_vel: None } }
    fn tagged(&self, list: &[&str]) -> bool { list.contains(&self.ty) }
    pub fn bypasses_armor(&self) -> bool { self.tagged(&["on_fire", "in_wall", "cramming", "drown", "fly_into_wall", "generic", "wither", "dragon_breath", "starve", "fall", "freeze", "stalagmite", "magic", "indirect_magic", "out_of_world", "generic_kill", "sonic_boom", "outside_border"]) }
    pub fn no_knockback(&self) -> bool { self.tagged(&["explosion", "player_explosion", "bad_respawn_point", "in_fire", "lightning_bolt", "on_fire", "lava", "hot_floor", "in_wall", "cramming", "drown", "starve", "cactus", "fall", "fly_into_wall", "out_of_world", "generic", "magic", "wither", "dragon_breath", "dry_out", "sweet_berry_bush", "freeze", "stalagmite", "outside_border", "generic_kill", "campfire"]) }
    pub fn is_fire(&self) -> bool { self.tagged(&["in_fire", "campfire", "on_fire", "lava", "hot_floor", "unattributed_fireball", "fireball"]) }
    pub fn is_projectile(&self) -> bool { self.tagged(&["arrow", "trident", "mob_projectile", "unattributed_fireball", "fireball", "wither_skull", "thrown", "wind_charge"]) }
    pub fn is_explosion(&self) -> bool { self.tagged(&["fireworks", "explosion", "player_explosion", "bad_respawn_point"]) }
    pub fn bypasses_invulnerability(&self) -> bool { self.tagged(&["out_of_world", "generic_kill"]) }
    pub fn no_impact(&self) -> bool { self.ty == "drown" }
    pub fn panic(&self) -> bool { self.tagged(&["arrow", "dragon_breath", "explosion", "fireball", "fireworks", "indirect_magic", "magic", "mob_attack", "mob_projectile", "player_attack", "player_explosion", "sonic_boom", "sting", "thrown", "trident", "unattributed_fireball", "wind_charge", "wither", "wither_skull", "cactus", "freeze", "hot_floor", "in_fire", "lava", "lightning_bolt", "on_fire"]) }
    /// DamageType.exhaustion.
    pub fn exhaustion(&self) -> f64 { deaths::exhaustion(self.ty) }
}

/// One entity in the phase list (EntityTickList, in spawn order).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ent { Mob(i32), Arrow(i32), Tnt(i32), Vehicle(i32), Thrown(i32), Player(i32) }

/// The level's entity world for mobs: the mobs, arrows and primed TNT, the block table, the section index, the spawner's tables.
pub struct Ents {
    pub mobs: Vec<Option<Box<Mob>>>, pub ix: crate::wg::fx::FxMap<i32, usize>, pub order: Vec<Ent>,
    pub arrows: Vec<arrow::Arrow>, pub tnt: Vec<boom::Tnt>,
    pub table: Rc<Table>, pub data: Rc<spawn::Tables>, pub biomes: spawn::Biomes,
    pub sections: crate::wg::fx::FxMap<(i32, i32, i32), Vec<(u64, i32)>>, pub stamp: u64,
    pub seed: i64, pub on: bool, pub spawning: Option<spawn::State>,
    /// Packets the phase made for the clients: (kind, payload) in order (track.rs turns them into packets).
    pub ev: Vec<track::Ev>,
    /// The players' damage record and deaths (deaths.rs, unit deaths).
    pub deaths: deaths::Log,
    /// Sensor.RANDOM: the one random all sensors draw their initial offset from (vanilla: a static thread-safe RandomSource).
    pub sensor_rng: JRandom,
    /// The counter each new ShufflingList's random is made from (vanilla: RandomSource.create(); the DT mod's fourth counter, seed + 4000).
    pub shuffle_seed: i64,
    /// Vehicles and who rides what (ride/).
    pub ride: ride::Rides,
    /// Thrown potions, clouds, experience orbs and the players' experience (thrown.rs, xp.rs).
    pub thrown: thrown::Store,
    /// The llamas' spit in flight (mob/horse/llama.rs).
    pub spits: Vec<horse::llama::Spit>,
    /// The cave family's level state: the phantom spawner, the players' time since rest (cave.rs).
    pub cave: cave::Store,
    /// The nether family's level state: the fireballs (nether.rs, fireball.rs).
    pub neth: nether::Store,
    /// Raids, the evoker fangs and the family's packets (mob/illager/).
    pub ill: illager::Store,
    pub pet: pet::Store,
    /// The shulker bullets (shulker.rs).
    pub end: shulker::Store,
    /// The lightning bolts (mob/lightning.rs).
    pub sky: lightning::Store,
    /// The wandering traders and their spawner (mob/trader.rs).
    pub traders: trader::Store,
    /// The bells that were rung (mob/bell.rs).
    pub bells: bell::Store,
    /// The wither skulls (boss/).
    pub boss: boss::Store,
    /// The leash knots (leash.rs).
    pub leash: leash::Store,
    /// The sculk catalysts' spreaders (sculk.rs).
    pub sculk: sculk::Store,
    /// Unit U15's leftovers: shulker box openers, the knots the clients have (u15.rs).
    pub u15: u15::Store,
    /// The arrows a dispenser shot (pickup, item: serve/dispense.rs).
    pub disp: crate::serve::dispense::Store,
    /// Unit M's per-entity state (mech.rs).
    pub mech: mech::Store,
    /// Item frames, paintings and the armour stands' own state (serve/hanging.rs, mob/armor_stand.rs; unit DT14).
    pub hang: crate::serve::hanging::Store,
    /// Fast mode's entity activation range (fastact.rs; off unless SIM_FAST / SIM_ACT).
    pub act: fastact::Act,
}
impl Ents {
    pub fn new(d: &crate::data::Data) -> Ents {
        Ents { mobs: vec![], ix: Default::default(), order: vec![], arrows: vec![], tnt: vec![], table: Rc::new(Table::build(d)), data: Rc::new(spawn::Tables::load()),
            biomes: spawn::Biomes::default(), sections: Default::default(), stamp: 0, seed: 0x2A, on: std::env::var("SIM_MOBS").map_or(true, |v| v != "0"), spawning: None, ev: vec![], deaths: Default::default(), sensor_rng: JRandom::new(0x5E45_0125), shuffle_seed: 0x5401_F11E, ride: ride::Rides::default(), thrown: Default::default(), spits: vec![], cave: Default::default(), neth: Default::default(), ill: Default::default(), pet: Default::default(), end: Default::default(), sky: Default::default(), traders: Default::default(), bells: Default::default(), boss: Default::default(), leash: Default::default(), sculk: Default::default(), u15: Default::default(), mech: Default::default(), disp: Default::default(), hang: Default::default(),
            act: fastact::Act::from_env() }
    }
    pub fn get(&self, id: i32) -> Option<&Mob> { self.ix.get(&id).and_then(|&i| self.mobs.get(i)).and_then(|m| m.as_deref()) }
    pub fn get_mut(&mut self, id: i32) -> Option<&mut Mob> { let i = *self.ix.get(&id)?; self.mobs.get_mut(i).and_then(|m| m.as_deref_mut()) }
    pub fn live(&self) -> impl Iterator<Item = &Mob> { self.mobs.iter().filter_map(|m| m.as_deref()).filter(|m| !m.removed) }
    pub fn count(&self) -> usize { self.live().count() }
    /// A new ShufflingList's random (brain/behavior.rs Shuffling::new): the next value of the shuffle counter.
    pub fn shuffle_rng(&mut self) -> JRandom { self.shuffle_seed = self.shuffle_seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); JRandom::new(self.shuffle_seed) }
    /// A fresh entity random (Entity.random = RandomSource.create(): vanilla seeds from the clock; here a fixed sequence).
    pub fn rng(&mut self) -> JRandom { self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); let mut r = JRandom::new(self.seed); if crate::jrand::trace_next_take() { r.set_trace(true); } r }
    fn file(&mut self, id: i32, sec: (i32, i32, i32)) -> u64 { self.stamp += 1; let st = self.stamp; self.sections.entry(sec).or_default().push((st, id)); st }
    fn unfile(&mut self, id: i32, sec: (i32, i32, i32)) { if let Some(v) = self.sections.get_mut(&sec) { v.retain(|e| e.1 != id); if v.is_empty() { self.sections.remove(&sec); } } }
}

pub fn section_of(p: [f64; 3]) -> (i32, i32, i32) { ((p[0].floor() as i32) >> 4, (p[1].floor() as i32) >> 4, (p[2].floor() as i32) >> 4) }
pub fn bb_of(p: [f64; 3], w: f32, h: f32) -> [f64; 6] { let r = w as f64 / 2.0; [p[0] - r, p[1], p[2] - r, p[0] + r, p[1] + h as f64, p[2] + r] }
pub fn meets(a: &[f64; 6], b: &[f64; 6]) -> bool { (0..3).all(|i| a[i] < b[i + 3] && a[i + 3] > b[i]) }
fn inflate(b: &[f64; 6], x: f64, y: f64, z: f64) -> [f64; 6] { [b[0] - x, b[1] - y, b[2] - z, b[3] + x, b[4] + y, b[5] + z] }
fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
/// Mth.wrapDegrees(float).
pub fn wrap(f: f32) -> f32 { let mut g = f % 360.0; if g >= 180.0 { g -= 360.0; } if g < -180.0 { g += 360.0; } g }
/// Mth.rotateIfNecessary.
pub fn rotate_if_necessary(f: f32, g: f32, h: f32) -> f32 { let i = wrap(g - f); let j = i.clamp(-h, h); g - j }
/// Mth.atan2 (the table approximation, exact to vanilla).
pub fn atan2(mut d: f64, mut e: f64) -> f64 {
    static T: std::sync::OnceLock<(Vec<f64>, Vec<f64>)> = std::sync::OnceLock::new();
    let (asin, cos) = T.get_or_init(|| (crate::serve::mth_tab::MTH_ASIN_COS.iter().map(|x| f64::from_bits(x.0)).collect(), crate::serve::mth_tab::MTH_ASIN_COS.iter().map(|x| f64::from_bits(x.1)).collect()));
    let f = e * e + d * d;
    if f.is_nan() { return f64::NAN; }
    let neg_d = d < 0.0; if neg_d { d = -d; }
    let neg_e = e < 0.0; if neg_e { e = -e; }
    let swap = d > e; if swap { std::mem::swap(&mut d, &mut e); }
    let g = { let x = 0.5 * f; let l = 6910469410427058090i64 - ((f.to_bits() as i64) >> 1); let y = f64::from_bits(l as u64); y * (1.5 - x * y * y) };
    e *= g; d *= g;
    let bias = f64::from_bits(4805340802404319232u64);
    let h = bias + d;
    let i = (h.to_bits() as i64) as i32 as usize;
    let (j, k) = (asin[i.min(256)], cos[i.min(256)]);
    let l = h - bias;
    let m = d * k - e * l;
    let n = (6.0 + m * m) * m * 0.16666666666666666;
    let mut o = j + n;
    if swap { o = std::f64::consts::FRAC_PI_2 - o; }
    if neg_e { o = std::f64::consts::PI - o; }
    if neg_d { o = -o; }
    o
}
/// The block collision boxes (world coordinates) of the cells around `q`, grouped by cell, those that meet `q` (CollisionContext.empty()).
pub(crate) fn colliders(s: &Sim, q: &[f64; 6]) -> Vec<Vec<[f64; 6]>> { colliders_for(s, q, None) }
/// `colliders` for an entity's collision context (scaffolding, powder snow: serve/ctx.rs); None = CollisionContext.empty(), the static shapes.
fn colliders_for(s: &Sim, q: &[f64; 6], ctx: Option<&crate::serve::ctx::Ctx>) -> Vec<Vec<[f64; 6]>> {
    let mut out = vec![];
    for x in (q[0] - 1e-7).floor() as i32 - 1..=(q[3] + 1e-7).floor() as i32 + 1 { for z in (q[2] - 1e-7).floor() as i32 - 1..=(q[5] + 1e-7).floor() as i32 + 1 { for y in (q[1] - 1e-7).floor() as i32 - 1..=(q[4] + 1e-7).floor() as i32 + 1 {
        let id = s.blk(x, y, z).unwrap_or(s.d.unknown);
        let st = std::borrow::Cow::Borrowed(crate::fluid::coll(&s.d, id));
        let sh = match ctx { Some(c) if crate::serve::ctx::Ctx::dynamic(&s.d, id) => c.shapes(&s.d, id, y, st), _ => st };
        let v: Vec<[f64; 6]> = sh.iter().map(|b| [b[0] + x as f64, b[1] + y as f64, b[2] + z as f64, b[3] + x as f64, b[4] + y as f64, b[5] + z as f64]).filter(|b| meets(b, q)).collect();
        if !v.is_empty() { out.push(v); }
    } } }
    out
}
/// !Level.noCollision for the blocks.
pub fn collides(s: &Sim, b: &[f64; 6]) -> bool { !colliders(s, b).is_empty() }
/// !Level.noCollision(entity, b) for the blocks, with the entity's collision context.
pub fn collides_for(s: &Sim, b: &[f64; 6], ctx: &crate::serve::ctx::Ctx) -> bool { !colliders_for(s, b, Some(ctx)).is_empty() }

/// AABB.getDirection with clipPoint for each axis the ray moves along (|d| > 1e-7): the entering face (min for a positive step, max for a
/// negative one) at 0 < t < ds with the hit point inside the face's bounds widened by 1e-7; true (and ds = t) when one is closer.
fn aabb_direction(b: &[f64; 6], from: [f64; 3], dv: [f64; 3], ds: &mut f64) -> bool {
    let mut hit = false;
    for a in 0..3 {
        let (u, w) = ((a + 1) % 3, (a + 2) % 3);
        let face = if dv[a] > 1.0E-7 { b[a] } else if dv[a] < -1.0E-7 { b[a + 3] } else { continue };
        let o = (face - from[a]) / dv[a];
        let p = from[u] + o * dv[u]; let q = from[w] + o * dv[w];
        if 0.0 < o && o < *ds && b[u] - 1.0E-7 < p && p < b[u + 3] + 1.0E-7 && b[w] - 1.0E-7 < q && q < b[w + 3] + 1.0E-7 { *ds = o; hit = true; }
    }
    hit
}
/// BlockGetter.clip with ClipContext.Block.COLLIDER and Fluid.NONE (traverseBlocks, VoxelShape.clip, AABB.clip): the hit point and cell.
pub fn clip(s: &Sim, from: [f64; 3], to: [f64; 3]) -> Option<([f64; 3], [i32; 3])> {
    if from == to { return None; }
    let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
    let (d, e, f) = (lerp(-1e-7, to[0], from[0]), lerp(-1e-7, to[1], from[1]), lerp(-1e-7, to[2], from[2]));
    let (g, h, i) = (lerp(-1e-7, from[0], to[0]), lerp(-1e-7, from[1], to[1]), lerp(-1e-7, from[2], to[2]));
    let (mut j, mut k, mut l) = (g.floor() as i32, h.floor() as i32, i.floor() as i32);
    let hit = |c: [i32; 3]| -> Option<([f64; 3], [i32; 3])> {
        let id = s.blk(c[0], c[1], c[2]).unwrap_or(s.d.air);
        let sh = crate::fluid::coll(&s.d, id);
        if sh.is_empty() { return None; }
        let dv = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        if dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2] < 1e-7 { return None; }
        let p = [from[0] + dv[0] * 0.001, from[1] + dv[1] * 0.001, from[2] + dv[2] * 0.001];
        let inside = sh.iter().any(|b| (0..3).all(|k| p[k] - (c[k] as f64) >= b[k] && p[k] - (c[k] as f64) < b[k + 3]));
        if inside { return Some((p, c)); }
        // AABB.clip(boxes, from, to, pos): only a face the ray enters, at 0 < t < the nearest so far (a start on or inside a box's face
        // does not hit it: a ray from the top of a block upwards misses it)
        let mut ds = 1.0f64; let mut found = false;
        for b in sh {
            let bb = [b[0] + c[0] as f64, b[1] + c[1] as f64, b[2] + c[2] as f64, b[3] + c[0] as f64, b[4] + c[1] as f64, b[5] + c[2] as f64];
            found |= aabb_direction(&bb, from, dv, &mut ds);
        }
        if found { Some(([from[0] + dv[0] * ds, from[1] + dv[1] * ds, from[2] + dv[2] * ds], c)) } else { None }
    };
    if let Some(r) = hit([j, k, l]) { return Some(r); }
    let (m, n, o) = (d - g, e - h, f - i);
    let sg = |v: f64| if v == 0.0 { 0 } else if v > 0.0 { 1 } else { -1 };
    let (p, q, r) = (sg(m), sg(n), sg(o));
    let st = |s: i32, v: f64| if s == 0 { f64::MAX } else { s as f64 / v };
    let (sx, ty, uz) = (st(p, m), st(q, n), st(r, o));
    let fr = |v: f64| v - v.floor();
    let mut v = sx * if p > 0 { 1.0 - fr(g) } else { fr(g) };
    let mut w = ty * if q > 0 { 1.0 - fr(h) } else { fr(h) };
    let mut x = uz * if r > 0 { 1.0 - fr(i) } else { fr(i) };
    while v <= 1.0 || w <= 1.0 || x <= 1.0 {
        if v < w { if v < x { j += p; v += sx; } else { l += r; x += uz; } }
        else if w < x { k += q; w += ty; } else { l += r; x += uz; }
        if let Some(r) = hit([j, k, l]) { return Some(r); }
    }
    None
}

/// What the AI reads of a living entity (a player or a mob).
#[derive(Clone, Copy, Debug)]
pub struct Liv { pub id: i32, pub pos: [f64; 3], pub eye: f64, pub w: f32, pub h: f32, pub alive: bool, pub player: Option<usize>, pub spectator: bool, pub creative: bool, pub sneak: bool, pub kind: Option<Kind>, pub baby: bool }
impl Liv {
    pub fn bb(&self) -> [f64; 6] { bb_of(self.pos, self.w, self.h) }
    pub fn eye_y(&self) -> f64 { self.pos[1] + self.eye }
    /// Entity.canBeSeenAsEnemy and canBeSeenByAnyone (players: not creative or spectator, alive).
    pub fn enemy_ok(&self) -> bool { self.alive && !self.spectator && !self.creative }
    /// LivingEntity.getVisibilityPercent: 0.8 while crouching.
    pub fn visibility(&self) -> f64 { if self.sneak { 0.8 } else { 1.0 } }
}

impl Mob {
    pub fn bb(&self) -> [f64; 6] { bb_of(self.pos, self.w, self.h) }
    pub fn eye_y(&self) -> f64 { self.pos[1] + self.eye as f64 }
    pub fn cell(&self) -> [i32; 3] { [self.pos[0].floor() as i32, self.pos[1].floor() as i32, self.pos[2].floor() as i32] }
    pub fn alive(&self) -> bool { !self.removed && self.hp > 0.0 }
    pub fn max_hp(&self) -> f32 { self.a.max_health.value() as f32 }
    pub fn on_fire(&self) -> bool { !self.kind.fire_immune() && self.fire > 0 }
    pub fn in_lava(&self) -> bool { !self.first_tick && self.fh_lava > 0.0 }
    pub fn liv(&self) -> Liv { Liv { id: self.id, pos: self.pos, eye: self.eye as f64, w: self.w, h: self.h, alive: self.alive(), player: None, spectator: false, creative: false, sneak: false, kind: Some(self.kind), baby: self.baby } }
    /// LivingEntity.setHealth (clamped to the max health).
    pub fn set_hp(&mut self, v: f32) { let n = v.clamp(0.0, self.max_hp()); if n != self.hp { self.dirty.health = true; } self.hp = n; }
    /// Mob.getMaxFallDistance (and Creeper's).
    pub fn max_fall(&self, difficulty: usize) -> i32 {
        if self.target.is_none() { return 3; }
        if self.kind == Kind::Creeper { return (self.hp - 1.0 + 3.0).floor() as i32; }
        let mut i = (self.hp - self.max_hp() * 0.33) as i32;
        i -= (3 - difficulty as i32) * 4;
        if i < 0 { i = 0; }
        (i as f32 + 3.0).floor() as i32
    }
    pub fn fluid_jump_threshold(&self) -> f64 { if self.kind == Kind::Breeze { return self.eye as f64; } if (self.eye as f64) < 0.4 { 0.0 } else { 0.4 } }
    /// LivingEntity.getVoicePitch: two draws.
    pub fn voice(&mut self) { let _ = self.rng.next_float(); let _ = self.rng.next_float(); }
    pub fn holding_bow(&self) -> bool { self.equip[0].as_ref().map_or(false, |i| i.id == "bow") || self.equip[1].as_ref().map_or(false, |i| i.id == "bow") }
    /// new EntityCollisionContext(mob): its y, never descending (a mob does not sneak), fallDistance, leather boots (no kind here is in
    /// POWDER_SNOW_WALKABLE_MOBS: rabbit, endermite, silverfish, fox).
    pub fn coll_ctx(&self) -> crate::serve::ctx::Ctx {
        crate::serve::ctx::Ctx { bottom: self.pos[1], descending: false, fall: self.fall, walks_on_powder: matches!(self.kind, Kind::Endermite | Kind::Silverfish) || self.equip[2].as_ref().map_or(false, |i| i.id == "leather_boots") }
    }
    pub fn path_who(&self, difficulty: usize) -> path::Who {
        let mut w = path::Who { pos: self.pos, w: self.w, h: self.h, ground: self.ground, in_water: self.in_water, step: self.a.step.value() as f32, max_fall: self.max_fall(difficulty),
            malus: self.malus, pass_doors: true, open_doors: self.own.break_doors || self.kind == Kind::Villager, float: self.nav_float() || self.kind == Kind::Villager || self.kind == Kind::Camel, over_fences: self.kind == Kind::Camel, amph: 0 };
        amphib::prepare(self.kind, &mut w);
        w
    }
    pub fn nav_float(&self) -> bool { self.goals.list.iter().any(|g| matches!(g.g, goals::G::Float | goals::G::Cave(cave::GC::SlimeFloat))) }
    /// Mob.isWithinMeleeAttackRange: the attack box (the box inflated by sqrt(2.04) - 0.6 sideways) meets the target's hitbox.
    pub fn in_melee_range(&self, t: &Liv) -> bool { let r = (2.04f32 as f64).sqrt() - 0.6f32 as f64; meets(&inflate(&self.bb(), r, 0.0, r), &t.bb()) }
    pub fn armor_value(&self) -> f64 { self.a.armor.value() + self.equip[2..6].iter().flatten().map(|i| armor_of(&i.id).0).sum::<f64>() }
}

/// ArmorItem defense, toughness and knockback resistance by item.
pub fn armor_of(id: &str) -> (f64, f64, f64) {
    let (mat, piece) = match id.rsplit_once('_') { Some(x) => x, None => return (0.0, 0.0, 0.0) };
    let slot = match piece { "boots" => 0, "leggings" => 1, "chestplate" => 2, "helmet" => 3, _ => return (0.0, 0.0, 0.0) };
    let (d, t, k): ([f64; 4], f64, f64) = match mat { "leather" => ([1.0, 2.0, 3.0, 1.0], 0.0, 0.0), "chainmail" => ([1.0, 4.0, 5.0, 2.0], 0.0, 0.0), "iron" => ([2.0, 5.0, 6.0, 2.0], 0.0, 0.0),
        "golden" => ([1.0, 3.0, 5.0, 2.0], 0.0, 0.0), "diamond" => ([3.0, 6.0, 8.0, 3.0], 2.0, 0.0), "netherite" => ([3.0, 6.0, 8.0, 3.0], 3.0, 0.1), "turtle" => ([0.0, 0.0, 0.0, 2.0], 0.0, 0.0), _ => return (0.0, 0.0, 0.0) };
    (d[slot], t, k)
}

impl Server {
    // ---- the world as the mobs see it ----
    pub fn mob_table(&self) -> Rc<Table> { self.ents.table.clone() }
    pub fn bf(&self, p: [i32; 3]) -> blocks::Bf { *self.ents.table.get(self.s.blk(p[0], p[1], p[2]).unwrap_or(self.d.air)) }
    /// Level.isDay: skyDarken < 4.
    pub fn is_day(&self) -> bool { crate::weather::sky_darken(self.day, &self.s.rt.wx) < 4 }
    pub fn game_time(&self) -> i64 { self.s.rs.time.max(self.s.tick) }
    pub fn rule(&self, k: &str) -> bool { self.rules.get(k).map_or(true, |v| v == "true") }
    /// A living entity by id: a player (by entity id) or a mob.
    pub fn liv(&self, id: i32) -> Option<Liv> {
        if let Some(pi) = self.players.iter().position(|p| p.eid == id) { return Some(self.player_liv(pi)); }
        self.ents.get(id).map(|m| m.liv())
    }
    /// The player as a living target; its eye height is EntityDimensions' float (1.62F: a mob's pitch at a player, unit deaths).
    pub fn player_liv(&self, pi: usize) -> Liv {
        let p = &self.players[pi];
        Liv { id: p.eid, pos: p.pos, eye: (if p.sneak { super::players::EYE_SNEAK } else { super::players::EYE }) as f32 as f64, w: 0.6, h: p.height() as f32, alive: !p.dead && p.hp > 0.0, player: Some(pi),
            spectator: p.gm == 3, creative: p.gm == 1, sneak: p.sneak, kind: None, baby: false }
    }
    /// The entities whose box meets `b` (Level.getEntities: sections from x - 2 to x + 2 in EntitySectionStorage order, each section in
    /// insertion order), the players among them by their section. `except` is left out.
    pub fn entities_in(&mut self, b: [f64; 6], except: Option<i32>) -> Vec<Liv> {
        // players are filed by their current section (their entry stamp: when they were first seen there)
        for pi in 0..self.players.len() {
            let (eid, pos) = (self.players[pi].eid, self.players[pi].pos);
            // unit E3: a player at the position of the last look stays in its section (the position kept with the entry)
            // (and its index in `players` for this call)
            if let Some(c) = self.player_sections.get_mut(&eid) { c.3 = pi; if c.2 == pos { continue; } c.2 = pos; }
            let sec = section_of(pos);
            let cur = self.player_sections.get(&eid).copied();
            if cur.map(|c| c.0) != Some(sec) {
                if let Some((old, _, _, _)) = cur { self.ents.unfile(eid, old); }
                let st = self.ents.file(eid, sec);
                self.player_sections.insert(eid, (sec, st, pos, pi));
            }
        }
        let (x0, x1) = (((b[0] - 2.0).floor() as i32) >> 4, ((b[3] + 2.0).floor() as i32) >> 4);
        let (y0, y1) = (((b[1] - 4.0).floor() as i32) >> 4, ((b[4] + 0.0).floor() as i32) >> 4);
        let (z0, z1) = (((b[2] - 2.0).floor() as i32) >> 4, ((b[5] + 2.0).floor() as i32) >> 4);
        // unit E3: a small box looks its sections up, a large one filters the filed sections (the same set, sorted below)
        let n = (x1 - x0 + 1) as i64 * (y1 - y0 + 1) as i64 * (z1 - z0 + 1) as i64;
        let mut secs: Vec<(i32, i32, i32)> = if n <= self.ents.sections.len() as i64 {
            let mut v = Vec::with_capacity(n.max(0) as usize);
            for x in x0..=x1 { for y in y0..=y1 { for z in z0..=z1 { if self.ents.sections.contains_key(&(x, y, z)) { v.push((x, y, z)); } } } }
            v
        } else { self.ents.sections.keys().copied().filter(|s| (x0..=x1).contains(&s.0) && (y0..=y1).contains(&s.1) && (z0..=z1).contains(&s.2)).collect() };
        // SectionPos.asLong order within a column of x: z (22 bits, unsigned), then y (20 bits, unsigned)
        secs.sort_by_key(|s| (s.0, (s.2 as i64) & 0x3FFFFF, (s.1 as i64) & 0xFFFFF));
        let mut out = vec![];
        for s in secs {
            // unit E3: a section's entries are filed with rising stamps, so already in order (copied and sorted only if not); every current
            // player was filed above with its index, so an id is looked up there instead of `liv`'s scan of the players
            let Some(v) = self.ents.sections.get(&s) else { continue };
            let sorted;
            let v = if v.is_sorted_by_key(|e| e.0) { v } else { let mut w = v.clone(); w.sort_by_key(|e| e.0); sorted = w; &sorted };
            for &(_, id) in v {
                if Some(id) == except { continue; }
                let l = match self.player_sections.get(&id) {
                    Some(c) if self.players.get(c.3).is_some_and(|p| p.eid == id) => Some(self.player_liv(c.3)),
                    Some(_) => self.liv(id),
                    None => self.ents.get(id).map(|m| m.liv()),
                };
                if let Some(l) = l { if meets(&l.bb(), &b) { out.push(l); } }
            }
        }
        out
    }
    /// Level.getNearestPlayer(conditions, mob, x, y, z) over the players in list order (the first of equal distance wins).
    pub fn nearest_player(&self, m: &mut Mob, cond: &goals::Cond, at: [f64; 3]) -> Option<i32> {
        let mut best: Option<(f64, i32)> = None;
        for pi in 0..self.players.len() {
            let l = self.player_liv(pi);
            if !self.cond_test(m, cond, &l) { continue; }
            let d = dist2(l.pos, at);
            if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
        }
        best.map(|b| b.1)
    }
    /// TargetingConditions.test(mob, target).
    pub fn cond_test(&self, m: &mut Mob, c: &goals::Cond, t: &Liv) -> bool {
        if t.id == m.id || !t.alive || t.spectator { return false; }
        if c.not_riding_only { /* EntitySelector.notRiding: nobody rides here */ }
        if c.combat {
            if !t.enemy_ok() || (t.player.is_some() && self.difficulty == 0) { return false; }
            if t.kind.map_or(false, |k| k == m.kind) && false { return false; }
            if !golem::can_attack_type(m, t) || !illager::can_attack(m, t) || !boss::can_attack_type(m, t) { return false; }
        }
        if c.range > 0.0 {
            let d = if c.test_invisible { t.visibility() } else { 1.0 };
            let e = (c.range * d).max(2.0);
            if dist2(m.pos, t.pos) > e * e { return false; }
        }
        if c.los && !self.sees(m, t) { return false; }
        true
    }
    /// Sensing.hasLineOfSight (cached until the mob's next sensing tick): LivingEntity.hasLineOfSight, eye to eye, under 128 blocks, COLLIDER.
    pub fn sees(&self, m: &mut Mob, t: &Liv) -> bool {
        if let Some(&(_, v)) = m.seen.iter().find(|e| e.0 == t.id) { return v; }
        let a = [m.pos[0], m.eye_y(), m.pos[2]];
        let b = [t.pos[0], t.eye_y(), t.pos[2]];
        let v = dist2(a, b).sqrt() <= 128.0 && clip(&self.s, a, b).is_none();
        m.seen.push((t.id, v));
        v
    }

    // ---- making mobs ----
    /// EntityType.create + the Mob constructor (registerGoals) at a position (Entity.moveTo with yaw and pitch).
    pub fn new_mob(&mut self, kind: Kind, pos: [f64; 3], yaw: f32) -> Mob {
        let id = self.alloc_eid();
        let (w, h, eye) = kind.dims();
        let rng = self.ents.rng();
        let a = kind.attrs();
        let follow = a.follow.value();
        let mut m = Mob {
            id, kind, uuid: ((id as u128) << 64) | 0x4000_8000_0000_0000_0000u128, pos, old: pos, vel: [0.0; 3], yaw, pitch: 0.0, yaw_o: yaw, pitch_o: 0.0, head: yaw, head_o: yaw, body: yaw, body_o: yaw,
            ground: false, hcoll: false, vcoll: false, fall: 0.0, fire: -1, first_tick: true, support: None, ground_no_blocks: false,
            tick_count: 0, rng, w, h, eye, hp: a.max_health.value() as f32, a, air: 300,
            invul: 0, last_hurt: 0.0, hurt_time: 0, death_time: 0, dead: false, removed: false,
            hurt_by: None, hurt_by_ts: 0, hurt_by_player: None, hurt_by_player_time: 0, last_hurt_mob: None, last_damage: None, last_damage_stamp: 0,
            xxa: 0.0, yya: 0.0, zza: 0.0, speed: 0.0, jumping: false, no_jump_delay: 0, no_action: 0, ambient: 0,
            in_water: false, fh_water: 0.0, fh_lava: 0.0, eye_water: false, was_eye_water: false, stuck: [0.0; 3], move_dist: 0.0, next_step: 1.0, walk_dist: 0.0,
            persistent: false, baby: false, left_handed: false, aggressive: false, can_pick_up: super::dt8::ctor_can_pick_up(kind),
            equip: Default::default(), drop_chance: [0.085; 6],
            goals: Sel::default(), targets: Sel::default(), look: goals::Look::default(), mv: goals::Move::default(), jump_ctl: false, body_ctl: (0, yaw), nav: Nav::new(follow),
            seen: vec![], target: None, malus: [None; blocks::PT_N], swinging: false, swing_time: 0, using: None, using_ticks: 0,
            own: Own { swell_dir: -1, ..Own::default() }, dirty: Dirty::default(), last_pos_cell: [i32::MIN; 3],
            sent: None, track_ticks: 0, track_delay: 0, track_ground: false, sent_vel: [0.0; 3], impulse: false, hurt_marked: false, section: (0, 0, 0), stamp: 0, nav_spider: None, brain: None, last_damage_by: None, vil: None,
            fx: Default::default(), und: None, hb: None, cave: None, wat: None, neth: None, ill: None, pet: None, amph: None, end: None, boss: None, leash: None,
        };
        // Animal's constructor: DANGER_FIRE 16, DAMAGE_FIRE -1 (unit DT12; subclasses such as Bee and Strider override them in goals::register)
        if kind.animal() { m.malus[blocks::Pt::DangerFire as usize] = Some(16.0); m.malus[blocks::Pt::DamageFire as usize] = Some(-1.0); }
        illager::init(&mut m);
        // the ambient sound timer starts at -getAmbientSoundInterval (Mob.resetAmbientSoundTime is not called at creation: 0)
        goals::register(self, &mut m);
        m
    }
    /// ServerLevel.addFreshEntity: into the entity list and its section.
    pub fn add_mob(&mut self, mut m: Mob) -> i32 {
        let id = m.id;
        m.section = section_of(m.pos);
        m.stamp = self.ents.file(id, m.section);
        self.ents.order.push(Ent::Mob(id));
        self.ents.mobs.push(Some(Box::new(m)));
        self.ents.ix.insert(id, self.ents.mobs.len() - 1);
        self.ents.ev.push(track::Ev::Spawn(id));
        self.add_pending_passengers(id);
        id
    }
    /// The mob's section follows its position (Entity.setPos -> EntityInLevelCallback.onMove): at the end of the new section.
    fn refile(&mut self, m: &mut Mob) {
        let s = section_of(m.pos);
        if s != m.section { self.ents.unfile(m.id, m.section); m.section = s; m.stamp = self.ents.file(m.id, s); }
    }
    /// DifficultyInstance for a position: (effective difficulty, special multiplier). The chunk's inhabited time is taken as 0.
    pub fn local_difficulty(&self) -> (f32, f32) {
        let d = self.difficulty as f32;
        if self.difficulty == 0 { return (0.0, 0.0); }
        let hard = self.difficulty == 3;
        let mut g = 0.75f32;
        let h = (((self.day as f32) + -72000.0) / 1440000.0).clamp(0.0, 1.0) * 0.25;
        g += h;
        let mut i = 0.0f32;
        i += (0.0f32 / 3600000.0).clamp(0.0, 1.0) * if hard { 1.0 } else { 0.75 };
        const MOON: [f32; 8] = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];
        let moon = MOON[((self.day / 24000).rem_euclid(8)) as usize];
        i += (moon * 0.25).clamp(0.0, h);
        if self.difficulty == 1 { i *= 0.5; }
        g += i;
        let eff = d * g;
        let special = if eff < 2.0 { 0.0 } else if eff > 4.0 { 1.0 } else { (eff - 2.0) / 2.0 };
        (eff, special)
    }
    /// Mob.finalizeSpawn and the type's own (Zombie, AbstractSkeleton, Sheep, Chicken, AgeableMob): the level's random draws in vanilla's
    /// order. `group` carries SpawnGroupData between the mobs of one pack (Zombie: baby; AgeableMob: the group count).
    pub fn finalize_spawn(&mut self, m: &mut Mob, reason: &str, group: &mut Option<spawn::Group>) {
        super::dt10::finalize_attrs(m);                                         // Goat.ageBoundaryReached, Rabbit.setVariant (unit DT10)
        // the cave family's own finalizeSpawn before Mob's (cave.rs); CaveSpider's skips it
        if cave::mine(m.kind) && self.cave_finalize_pre(m, reason) { return; }
        if water::mine(m.kind) { self.water_finalize_pre(m); }
        // the nether family's own finalizeSpawn before Mob's (nether.rs)
        if nether::mine(m.kind) { self.neth_finalize_pre(m, reason, group); }
        if amphib::mine(m.kind) && self.amph_finalize_pre(m, reason, group) { return; }
        if m.kind == Kind::Shulker { shulker::finalize(m); }
        // Warden.finalizeSpawn before Mob's (mob/boss/warden.rs)
        if boss::mine(m.kind) { self.boss_finalize_pre(m, reason); }
        let (_, special) = self.local_difficulty();
        // Sheep and AgeableMob roll before Mob.finalizeSpawn (they call super last)
        match m.kind {
            Kind::Sheep => {
                let i = self.s.rt.random.next_int_b(100);
                m.own.color = if i < 5 { 15 } else if i < 10 { 7 } else if i < 15 { 8 } else if i < 18 { 12 } else if self.s.rt.random.next_int_b(500) == 0 { 6 } else { 0 };
                self.ageable_spawn(m, group);
            }
            Kind::Cow | Kind::Pig | Kind::Chicken => self.ageable_spawn(m, group),
            // AbstractHorse and its kinds (mob/horse/)
            k if k.family() == Fam::Horse => self.horse_finalize(m, reason, group),
            // Villager.finalizeSpawn, then AbstractVillager's group data (AgeableMobGroupData(false): no baby roll), then AgeableMob's
            // the pet family's variants and group data (pet/)
            k if pet::mine(k) => self.pet_finalize_pre(m, reason, group),
            Kind::Villager => {
                self.villager_finalize(m, reason);
                if group.is_none() { *group = Some(spawn::Group::Ageable { count: 0, baby_chance: 0.05, should_spawn_baby: false }); }
                self.ageable_spawn(m, group);
            }
            _ => {}
        }
        // Pillager / Illusioner / Vex equipment, Raider.finalizeSpawn and PatrollingMonster.finalizeSpawn (mob/illager/)
        if m.ill.is_some() { self.ill_finalize_pre(m, reason); }
        let r = &mut self.s.rt.random;
        if !m.a.follow.has("random_spawn_bonus") { let v = r.triangle(0.0, 0.11485000000000001); m.a.follow.set("random_spawn_bonus", Op::MulBase, v); }
        m.left_handed = r.next_float() < 0.05;
        if m.left_handed { m.dirty.mob_flags = true; }
        match m.kind {
            Kind::Zombie => {
                m.can_pick_up = self.s.rt.random.next_float() < 0.55 * special;
                if group.is_none() { let b = self.s.rt.random.next_float() < 0.05; *group = Some(spawn::Group::Zombie { baby: b, jockey: true }); }
                if let Some(spawn::Group::Zombie { baby, jockey }) = *group {
                    if baby {
                        self.set_baby(m, true);
                        if jockey {
                            // chicken jockeys (ride/)
                            self.chicken_jockey_roll(m, reason);
                        }
                    }
                    let bd = self.s.rt.random.next_float() < special * 0.1;
                    m.own.break_doors = bd;
                    self.populate_equipment(m, special);
                    self.enchant_equipment(m, special);
                }
                // Halloween pumpkins are not modelled (the date is not read)
                self.zombie_attributes(m, special);
            }
            Kind::Skeleton => {
                self.populate_equipment(m, special);
                m.equip[0] = Some(Item::new("bow", 1)); m.dirty.equip = true;
                goals::reassess_weapon(self, m);
                self.enchant_equipment(m, special);
                goals::reassess_weapon(self, m);
                m.can_pick_up = self.s.rt.random.next_float() < 0.55 * special;
            }
            Kind::Spider => {
                // Spider.finalizeSpawn: a skeleton jockey 1 in 100 (the skeleton's own rolls are made; riding is not modelled), the hard effect roll
                if self.s.rt.random.next_int_b(100) == 0 { self.spider_jockey(m, reason); }
                if group.is_none() {
                    *group = Some(spawn::Group::Spider);
                    if self.difficulty == 3 && self.s.rt.random.next_float() < 0.1 * special { let _ = self.s.rt.random.next_int_b(5); }
                }
            }
            k if undead::mine(k) => self.u1_finalize(m, reason, group, special),
            k if water::mine(k) => self.water_finalize_post(m, group),
            // Vindicator.finalizeSpawn after super (mob/illager/)
            Kind::Vindicator => self.ill_finalize_post(m),
            k if pet::mine(k) => self.pet_finalize_post(m),
            _ => {}
        }
        let _ = reason;
    }
    /// AgeableMob.finalizeSpawn: the pack's group data, a baby when the group already has some and the 0.05 roll says so.
    pub(super) fn ageable_spawn(&mut self, m: &mut Mob, group: &mut Option<spawn::Group>) {
        if group.is_none() { *group = Some(spawn::Group::Ageable { count: 0, baby_chance: 0.05, should_spawn_baby: true }); }
        if let Some(spawn::Group::Ageable { count, baby_chance, should_spawn_baby }) = group {
            if *should_spawn_baby && *count > 0 && self.s.rt.random.next_float() <= *baby_chance { m.own.age = -24000; m.baby = true; m.dirty.own = true; }
            *count += 1;
        }
    }
    pub fn set_baby(&mut self, m: &mut Mob, b: bool) {
        m.baby = b; m.dirty.own = true;
        m.a.speed.remove("baby");
        if b && undead::zombie_like(m.kind) { m.a.speed.set("baby", Op::MulBase, 0.5); }
        let (w, h, eye) = m.kind.dims();
        if b && undead::zombie_like(m.kind) { m.w = w * 0.5; m.h = h * 0.5; m.eye = if m.kind == Kind::ZombifiedPiglin { 0.97 } else { 0.93 }; } else if b && m.kind == Kind::Villager { m.w = w * 0.5; m.h = h * 0.5; m.eye = eye * 0.5; } else { m.w = w; m.h = h; m.eye = eye; }
        // LivingEntity.getDimensions: an animal baby's dimensions scaled by getAgeScale (mob/breed.rs)
        if b && m.kind.animal() { breed::scale_baby(m); }
        // Hoglin.ageBoundaryReached (mob/hoglin.rs)
        if m.kind == Kind::Hoglin { hoglin::age_boundary(m); }
        // Goat.ageBoundaryReached (mob/pet/goat.rs)
        if m.kind == Kind::Goat { pet::goat::age_boundary(m); }
    }
    /// Zombie.handleAttributes.
    fn zombie_attributes(&mut self, m: &mut Mob, special: f32) {
        m.a.reinforce.base = m.rng.next_double() * 0.1f32 as f64; m.a.reinforce.touch();
        let v = m.rng.next_double() * 0.05f32 as f64;
        m.a.kb_res.set("random_spawn_bonus", Op::Add, v);
        let d = m.rng.next_double() * 1.5 * special as f64;
        if d > 1.0 { m.a.follow.set("zombie_random_spawn_bonus", Op::MulTotal, d); }
        if m.rng.next_float() < special * 0.05 {
            let v = m.rng.next_double() * 0.25 + 0.5; m.a.reinforce.set("leader_zombie_bonus", Op::Add, v);
            let v = m.rng.next_double() * 3.0 + 1.0; m.a.max_health.set("leader_zombie_bonus", Op::MulTotal, v);
            m.own.break_doors = true;
        }
    }
    /// Mob.populateDefaultEquipmentSlots (+ Zombie's weapon roll).
    fn populate_equipment(&mut self, m: &mut Mob, special: f32) {
        let r = &mut self.s.rt.random;
        if r.next_float() < 0.15 * special {
            let mut i = r.next_int_b(2);
            let f = if self.difficulty == 3 { 0.1 } else { 0.25 };
            for _ in 0..3 { if r.next_float() < 0.095 { i += 1; } }
            let mut first = true;
            // EquipmentSlot.values() order of the armour slots: feet, legs, chest, head
            for (slot, piece) in [(2usize, "boots"), (3, "leggings"), (4, "chestplate"), (5, "helmet")] {
                if !first && r.next_float() < f { break; }
                first = false;
                if m.equip[slot].is_none() {
                    let mat = ["leather", "golden", "chainmail", "iron", "diamond"].get(i as usize).copied();
                    if let Some(mat) = mat { m.equip[slot] = Some(Item::new(&format!("{}_{}", mat, piece), 1)); m.dirty.equip = true; }
                }
            }
        }
        if m.kind == Kind::Zombie && self.s.rt.random.next_float() < if self.difficulty == 3 { 0.05 } else { 0.01 } {
            let i = self.s.rt.random.next_int_b(3);
            m.equip[0] = Some(Item::new(if i == 0 { "iron_sword" } else { "iron_shovel" }, 1)); m.dirty.equip = true;
        }
    }
    /// Mob.populateDefaultEquipmentEnchantments: enchantSpawnedWeapon (0.25 x special), then each armour slot (0.5 x special), a passed roll
    /// enchanting the item from MOB_SPAWN_EQUIPMENT with the level's random (mob/enchant.rs).
    fn enchant_equipment(&mut self, m: &mut Mob, special: f32) {
        self.enchant_spawned(m, 0, 0.25, special);
        for slot in [2usize, 3, 4, 5] { self.enchant_spawned(m, slot, 0.5, special); }
    }
    /// Mob.enchantSpawnedEquipment(slot, chance).
    pub fn enchant_spawned(&mut self, m: &mut Mob, slot: usize, chance: f32, special: f32) {
        if m.equip[slot].is_none() { return; }
        let r = &mut self.s.rt.random;
        if r.next_float() < chance * special {
            if let Some(it) = m.equip[slot].as_mut() { enchant::enchant_from_provider(it, "mob_spawn_equipment", special, r); m.dirty.equip = true; }
        }
    }

    // ---- the entity phase ----
    /// ServerLevel.tick's entity loop for the mob world: every entity in spawn order: checkDespawn, then tickNonPassenger (setOldPosAndRot,
    /// tickCount + 1, tick). Then the gone ones leave the list.
    pub fn tick_mobs(&mut self) {
        // EndDragonFight.tick before the entities (mob/boss/fight.rs)
        if self.ents.boss.dragon.fight.is_some() { self.fight_tick(); }
        let order = self.ents.order.clone();
        self.ride_cooldowns();
        for e in order {
            if self.w10.follow && self.w11_skip(e) { continue; }               // unit W11: HIDDEN entity sections do not tick (serve/wgen_w11.rs)
            if self.s.rt.tickets.on && self.tickets_skip(e) { continue; }         // unit unload: not in the entityTickList (tickets.rs)
            match e {
                Ent::Mob(id) => {
                    // a passenger ticks inside its vehicle's tick (ride/)
                    if self.ride_skip(id) { continue; }
                    let Some(&i) = self.ents.ix.get(&id) else { continue };
                    let Some(mut m) = self.ents.mobs[i].take() else { continue };
                    let mut ticked = false;
                    if !m.removed {
                        if self.difficulty == 0 && m.kind.monster() && m.kind != Kind::EnderDragon { m.removed = true; }
                        else { self.check_despawn(&mut m); }
                        if !m.removed && self.chunk_loaded(m.pos) && self.s.rt.tickets.entity_range(crate::tickets::of(m.pos)) {
                            m.old = m.pos; m.yaw_o = m.yaw; m.pitch_o = m.pitch;
                            m.tick_count += 1;
                            self.ents.deaths.ticking = Some((id, m.kind.name()));   // the attacker's kind for the death line (deaths.rs)
                            if self.ents.act.on && self.act_inactive(&m) { self.act_tick(&mut m); } else { self.mob_tick(&mut m); }   // unit fast-act (fastact.rs)
                            self.ents.deaths.ticking = None;
                            ticked = true;
                        }
                    }
                    self.ents.mobs[i] = Some(m);
                    if ticked { self.tick_passengers(id); }
                }
                Ent::Arrow(id) => self.arrow_tick(id),
                Ent::Tnt(id) => self.tnt_tick(id),
                Ent::Vehicle(id) => self.vehicle_tick_root(id),
                Ent::Thrown(id) => if self.ents.thrown.alive(id) { self.thrown_tick(id) } else { self.ill_entity_tick(id) },
                // ServerPlayer.tick's invulnerableTime and spawnInvulnerableTime at the player's place (mob/deaths.rs; the rest of it stays in serve/mod.rs)
                Ent::Player(eid) => if let Some(p) = self.players.iter_mut().find(|p| p.eid == eid) { p.tick_damage_timers(); p.timers_ticked = true; },
            }
        }
        // LlamaSpit.tick (mob/horse/llama.rs)
        if !self.ents.spits.is_empty() { self.tick_spits(); }
        // the fireballs (mob/fireball.rs)
        if !self.ents.neth.balls.is_empty() { self.tick_balls(); }
        if !self.ents.end.bullets.is_empty() { self.tick_bullets(); }
        // the lightning bolts (mob/lightning.rs)
        if !self.ents.sky.bolts.is_empty() { self.tick_bolts(); }
        // BellBlockEntity.serverTick (mob/bell.rs)
        if !self.ents.bells.is_empty() { self.tick_bells(); }
        if !self.ents.boss.shots.is_empty() { self.tick_shots(); }
        if !self.ents.boss.dragon.crystals.is_empty() { self.tick_crystals(); }
        // BlockAttachedEntity.tick of the leash knots (leash.rs)
        if !self.ents.leash.knots.is_empty() { self.tick_knots(); self.sweep_knots(); }
        // BlockAttachedEntity.tick of the item frames and paintings (serve/hanging.rs)
        if !self.ents.hang.list.is_empty() || !self.ents.hang.stands.is_empty() { self.tick_hangs(); }
        self.sweep_ents();
        // the sculk sensors' VibrationSystem.Ticker (block entities tick after the entities: mob/boss/vibration.rs)
        self.tick_vibrations();
    }
    fn chunk_loaded(&self, p: [f64; 3]) -> bool { self.s.blk(p[0].floor() as i32, 0, p[2].floor() as i32).is_some() }
    /// Removed entities leave the list, the index and their section (Entity.setRemoved).
    pub fn sweep_ents(&mut self) {
        self.ride_sweep();
        let gone: Vec<i32> = self.ents.mobs.iter().flatten().filter(|m| m.removed).map(|m| m.id).collect();
        let thrown = self.thrown_sweep() | self.ill_sweep();
        if gone.is_empty() && !thrown && !self.ents.arrows.iter().any(|a| a.removed) && !self.ents.tnt.iter().any(|t| t.removed) { return; }
        for id in &gone { if let Some(m) = self.ents.get(*id) { let s = m.section; self.ents.unfile(*id, s); } self.ents.ev.push(track::Ev::Gone(*id)); }
        for a in self.ents.arrows.iter().filter(|a| a.removed) { self.ents.ev.push(track::Ev::Gone(a.id)); }
        for t in self.ents.tnt.iter().filter(|t| t.removed) { self.ents.ev.push(track::Ev::Gone(t.id)); }
        self.ents.mobs.retain(|m| m.as_ref().map_or(false, |m| !m.removed));
        self.ents.arrows.retain(|a| !a.removed);
        self.ents.tnt.retain(|t| !t.removed);
        self.ents.ix = self.ents.mobs.iter().enumerate().filter_map(|(i, m)| m.as_ref().map(|m| (m.id, i))).collect();
        let (ix, arrows, tnt, th, ill) = (&self.ents.ix, &self.ents.arrows, &self.ents.tnt, &self.ents.thrown, &self.ents.ill);
        self.ents.order.retain(|e| match e { Ent::Mob(id) => ix.contains_key(id), Ent::Arrow(id) => arrows.iter().any(|a| a.id == *id), Ent::Tnt(id) => tnt.iter().any(|t| t.id == *id), Ent::Vehicle(_) => true, Ent::Player(id) => self.players.iter().any(|p| p.eid == *id), Ent::Thrown(id) => th.alive(*id) || ill.fangs.iter().any(|f| f.id == *id) || ill.snowballs.iter().any(|f| f.id == *id) });
    }
    /// Mob.checkDespawn.
    fn check_despawn(&mut self, m: &mut Mob) {
        // Raider.requiresCustomPersistence: in a raid (mob/illager/)
        // WitherBoss.checkDespawn: never (peaceful is the caller's) (boss/)
        if boss::never_despawn(m) { m.no_action = 0; return; }
        if m.persistent || cave::custom_persistence(m) || water::custom_persistence(m) || illager::custom_persistence(m) || amphib::custom_persistence(m) { m.no_action = 0; return; }
        // Level.getNearestPlayer(entity, -1): the nearest non-spectator
        let mut best: Option<f64> = None;
        for p in &self.players { if p.gm == 3 { continue; } let d = dist2(p.pos, m.pos); if best.map_or(true, |b| d < b) { best = Some(d); } }
        let Some(d) = best else { return };
        let cat = m.kind.cat();
        let far = self.remove_when_far(m) && illager::remove_when_far(m, d);
        let j = (cat.despawn() * cat.despawn()) as f64;
        if d > j && far { m.removed = true; }
        let l = (cat.no_despawn() * cat.no_despawn()) as f64;
        // the 1 in 800 draw happens for every idle mob (removeWhenFarAway is asked after it)
        if m.no_action > 600 && m.rng.next_int_b(800) == 0 && d > l && far { m.removed = true; }
        else if d < l { m.no_action = 0; }
    }
    /// Mob.removeWhenFarAway: Animal never (Chicken only as a jockey), AbstractGolem never.
    fn remove_when_far(&self, m: &Mob) -> bool { if let Some(r) = nether::remove_when_far(m) { return r; } if let Some(v) = pet::remove_when_far(m) { return v; } (!m.kind.animal() || self.chicken_jockey(m.id)) && m.kind != Kind::IronGolem && m.kind != Kind::Shulker && m.kind != Kind::Villager && undead::remove_when_far(m) && water::remove_when_far(m) && amphib::remove_when_far(m) }

    /// Mob.tick -> LivingEntity.tick -> Entity.tick (with the types' own ticks wrapped around it: Zombie, Creeper).
    fn mob_tick(&mut self, m: &mut Mob) {
        // LivingEntity.onEquipItem's EQUIP / UNEQUIP (mech.rs)
        self.mech_mob_equip(m);
        // Zombie.tick's conversion clock, ZombieVillager.tick, Skeleton.tick (undead.rs): a converted mob is gone
        if matches!(m.kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::Skeleton) && self.u1_tick(m) { return; }
        // Creeper.tick
        if m.kind == Kind::Creeper && m.alive() {
            m.own.old_swell = m.own.swell;
            if m.own.ignited { self.set_swell_dir(m, 1); }
            let i = m.own.swell_dir;
            if i > 0 && m.own.swell == 0 { self.mech_creeper_prime(m); }
            m.own.swell += i;
            if m.own.swell < 0 { m.own.swell = 0; }
            if m.own.swell >= 30 { m.own.swell = 30; self.explode_creeper(m); }
        }
        if m.removed { return; }
        if cave::mine(m.kind) { self.cave_tick_pre(m); }
        if water::mine(m.kind) { self.water_tick_pre(m); }
        if nether::mine(m.kind) { self.neth_tick_pre(m); }
        if amphib::mine(m.kind) { self.amph_tick_pre(m); }
        if boss::mine(m.kind) { self.boss_tick_pre(m); }
        self.base_tick(m);
        if water::mine(m.kind) { self.water_base_tick_post(m); }
        if amphib::mine(m.kind) { self.amph_base_tick_post(m); }
        // LivingEntity.tick
        self.updating_using_item(m);
        if !m.removed { self.ai_step(m); }
        let (d, e) = (m.pos[0] - m.old[0], m.pos[2] - m.old[2]);
        let _f = (d * d + e * e) as f32;
        // tickHeadTurn: Mob's is BodyRotationControl.clientTick
        // Camel.CamelBodyRotationControl: none while it refuses to move
        if m.kind == Kind::ArmorStand { armor_stand::head_turn(m); }   // ArmorStand.tickHeadTurn
        else if !(m.kind == Kind::Camel && horse::camel::refuse_to_move(m)) { self.body_rotation(m); }
        m.yaw_o = norm_o(m.yaw, m.yaw_o); m.body_o = norm_o(m.body, m.body_o); m.pitch_o = norm_o(m.pitch, m.pitch_o); m.head_o = norm_o(m.head, m.head_o);
        // LivingEntity.tick's refreshDirtyAttributes: a health above a lowered max health is cut (unit DT8)
        if m.hp > m.max_hp() { let f = m.max_hp(); m.set_hp(f); }
        // LivingEntity.tick's detectEquipmentUpdates: a changed slot's item modifiers make their instances (unit DT10)
        if m.dirty.equip { super::dt10::equip_attrs(m); }
        // Mob.tick: updateControlFlags every 5 ticks (nobody rides: every flag stays on); Spider.tick: climbing while blocked sideways
        if matches!(m.kind, Kind::Spider | Kind::CaveSpider) && m.own.climbing != m.hcoll { m.own.climbing = m.hcoll; m.dirty.own = true; }
        // Villager.tick after super.tick
        if m.kind == Kind::Villager { self.villager_tick_end(m); }
        // AbstractHorse.tick and Camel.tick after super.tick (mob/horse/)
        if m.hb.is_some() { self.horse_tick_end(m); }
        if cave::mine(m.kind) { self.cave_tick_post(m); }
        if water::mine(m.kind) && !m.removed { self.water_tick_post(m); }
        if nether::mine(m.kind) { self.neth_tick_post(m); }
        // Vex.tick's limited life (mob/illager/)
        if m.kind == Kind::Vex { self.ill_tick_end(m); }
        if pet::mine(m.kind) && !m.removed { self.pet_tick_post(m); }
        if boss::mine(m.kind) && !m.removed { self.boss_tick_post(m); }
        if m.kind == Kind::Shulker { self.shulker_tick_post(m); }
        // Mob.tick's updateControlFlags (leash.rs: the MOVE flag a lead switched off)
        if m.goals.off != 0 { self.leash_control_flags(m); }
        self.refile(m);
    }
    /// Creeper.setSwellDir (DATA_SWELL_DIR).
    pub fn set_swell_dir(&mut self, m: &mut Mob, d: i32) { if m.own.swell_dir != d { m.own.swell_dir = d; m.dirty.own = true; } }
    /// BodyRotationControl.clientTick.
    fn body_rotation(&mut self, m: &mut Mob) {
        if phantom::body_rotation(m) || pet::body_frozen(m) { return; }
        let (d, e) = (m.pos[0] - m.old[0], m.pos[2] - m.old[2]);
        let max = pet::max_head_y_rot(m);
        if d * d + e * e > 2.5000003E-7f32 as f64 {
            m.body = m.yaw;
            m.head = rotate_if_necessary(m.head, m.body, max);
            m.body_ctl = (0, m.head);
        } else if (m.head - m.body_ctl.1).abs() > 15.0 {
            m.body_ctl = (0, m.head);
            m.body = rotate_if_necessary(m.body, m.head, max);
        } else {
            m.body_ctl.0 += 1;
            if m.body_ctl.0 > 10 {
                let i = m.body_ctl.0 - 10;
                let f = (i as f32 / 10.0).clamp(0.0, 1.0);
                let g = max * (1.0 - f);
                m.body = rotate_if_necessary(m.body, m.head, g);
            }
        }
    }
    /// LivingEntity.updatingUsingItem: a bow being drawn counts down useItemRemaining (72000).
    fn updating_using_item(&mut self, m: &mut Mob) {
        if let Some(r) = m.using.as_mut() { *r -= 1; m.using_ticks += 1; if *r == 0 { m.using = None; m.dirty.living_flags = true; } }
    }
    /// Entity.baseTick, LivingEntity.baseTick, Mob.baseTick.
    fn base_tick(&mut self, m: &mut Mob) {
        // LivingEntity.baseTick: EnchantmentHelper.tickEffects (mech.rs)
        if m.equip[2].is_some() { self.mech_mob_tick_effects(m); }
        // Entity.handlePortal (serve/portal.rs)
        if !self.dims.portal.is_empty() { self.mob_portal_tick(m); }
        // Entity.baseTick: IronGolem.canSpawnSprintParticle (moving sideways and 1 in 5) -> spawnSprintParticle's two draws
        if m.kind == Kind::IronGolem { self.golem_sprint_particle(m); }
        self.fluids(m);
        self.fluid_on_eyes(m);
        if m.fire > 0 {
            if m.kind.fire_immune() { m.fire -= 4; if m.fire < 0 { m.fire = 0; } }
            else { if m.fire % 20 == 0 && !m.in_lava() { self.mob_hurt(m, 1.0, Src::env("on_fire")); } m.fire -= 1; }
        }
        if m.in_lava() { self.lava_hurt(m); m.fall *= 0.5; }
        if m.pos[1] < (crate::tile::MINY - 64) as f64 { self.mob_hurt(m, 4.0, Src::env("out_of_world")); }
        let lit = m.fire > 0;
        if lit != m.dirty_fire_flag() { m.own.fire_flag = lit; m.dirty.flags = true; }
        m.first_tick = false;
        // Leashable.tickLeash (leash.rs)
        if m.leash.is_some() { self.tick_leash(m); }
        // LivingEntity.baseTick: a fire-immune entity's fire is cleared after super.baseTick (unit DT10)
        if m.kind.fire_immune() { m.fire = 0; }
        // LivingEntity.baseTick
        if m.alive() {
            // Entity.isInWall: never for noPhysics (the dragon)
            if m.kind != Kind::EnderDragon && self.in_wall(m) { self.mob_hurt(m, 1.0, Src::env("in_wall")); }
            let eye_cell = [m.pos[0].floor() as i32, m.eye_y().floor() as i32, m.pos[2].floor() as i32];
            if m.eye_water && !self.bf(eye_cell).bubble {
                if !m.kind.breathes_water() && !m.kind.keeps_air() {
                    // decreaseAirSupply with respiration's oxygen bonus (enchant_more.rs)
                    m.air = enchant_more::decrease_air(m.air, enchant_more::oxygen_bonus(m.equip[5].as_ref()), &mut m.rng); m.a.oxygen.touch();
                    if m.air == -20 {
                        m.air = 0;
                        for _ in 0..8 { for _ in 0..6 { m.rng.next_double(); } }
                        self.mob_hurt(m, 2.0, Src::env("drown"));
                    }
                }
            } else if m.air < 300 { m.air = (m.air + 4).min(300); }
            // the lastPos check: onChangedBlock (mech.rs)
            self.mech_mob_changed_block(m, false);
        }
        if m.alive() && m.fire > 0 && (m.in_water || self.bf(m.cell()).bubble || self.in_rain(m)) { self.extinguish(m); }   // isInWaterRainOrBubble
        if m.hurt_time > 0 { m.hurt_time -= 1; }
        if m.invul > 0 { m.invul -= 1; }
        // EnderDragon.tickDeath (mob/boss/dragon.rs)
        if m.hp <= 0.0 && !m.removed && m.kind == Kind::EnderDragon { self.dragon_tick_death(m); if m.removed { return; } }
        else if m.hp <= 0.0 && !m.removed {
            m.death_time += 1;
            if m.death_time >= 20 { self.ents.ev.push(track::Ev::Status(m.id, 60)); self.cave_on_removed(m); self.mob_effects_on_removed(m); m.removed = true; return; }
        }
        if m.hurt_by_player_time > 0 { m.hurt_by_player_time -= 1; } else { m.hurt_by_player = None; }
        if let Some(t) = m.last_hurt_mob { if !self.liv(t).map_or(false, |l| l.alive) { m.last_hurt_mob = None; } }
        // setLastHurtByMob(null) also stamps the tick (unit DT10)
        if let Some(t) = m.hurt_by { if !self.liv(t).map_or(false, |l| l.alive) || m.tick_count - m.hurt_by_ts > 100 { m.hurt_by = None; m.hurt_by_ts = m.tick_count; } }
        self.mob_tick_effects(m);
        m.body_o = m.body; m.head_o = m.head; m.yaw_o = m.yaw; m.pitch_o = m.pitch;
        // Mob.baseTick: the ambient sound clock (not a Mob: the armour stand)
        if m.alive() && m.kind != Kind::ArmorStand {
            let r = m.rng.next_int_b(1000);
            let t = m.ambient; m.ambient += 1;
            // Villager.getAmbientSound: none while asleep
            let asleep = m.vil.as_ref().map_or(false, |v| v.sleeping.is_some());
            if r < t { m.ambient = -self.ambient_interval(m); if m.kind.has_ambient_sound() && !asleep && cave::ambient_sound(m) { m.voice(); } }
        }
    }
    /// Mob.getAmbientSoundInterval (Animal and AbstractGolem 120).
    fn ambient_interval(&self, m: &Mob) -> i32 { if m.hb.is_some() { return horse::ambient_interval(m.kind); } if let Some(v) = water::ambient_interval(m.kind) { return v; } if let Some(v) = amphib::ambient_interval(m.kind) { return v; } if m.kind.animal() || m.kind == Kind::IronGolem { 120 } else { 80 } }
    fn extinguish(&mut self, m: &mut Mob) { if m.fire > 0 { let _ = m.rng.next_float(); let _ = m.rng.next_float(); } m.fire = 0; m.dirty.flags = true; }
    /// Entity.lavaHurt.
    fn lava_hurt(&mut self, m: &mut Mob) {
        if m.kind.fire_immune() { return; }
        if m.fire < 300 { m.fire = 300; m.dirty.flags = true; }
        if self.mob_hurt(m, 4.0, Src::env("lava")) { let _ = m.rng.next_float(); }
    }
    /// Entity.isInWall: a box of width x 0.8 around the eyes against suffocating blocks' collision shapes.
    fn in_wall(&self, m: &Mob) -> bool {
        let f = (m.w * 0.8) as f64 / 2.0;
        let e = [m.pos[0], m.eye_y(), m.pos[2]];
        let b = [e[0] - f, e[1] - 5e-7, e[2] - f, e[0] + f, e[1] + 5e-7, e[2] + f];
        for x in b[0].floor() as i32..=b[3].floor() as i32 { for y in b[1].floor() as i32..=b[4].floor() as i32 { for z in b[2].floor() as i32..=b[5].floor() as i32 {
            let id = self.s.blk(x, y, z).unwrap_or(self.d.air);
            let bf = self.ents.table.get(id);
            if bf.air || !bf.suffocating { continue; }
            if crate::fluid::coll(&self.d, id).iter().any(|s| meets(&[s[0] + x as f64, s[1] + y as f64, s[2] + z as f64, s[3] + x as f64, s[4] + y as f64, s[5] + z as f64], &b)) { return true; }
        } } }
        false
    }
    /// Entity.updateInWaterStateAndDoFluidPushing: water (0.014; entering it splashes, resets the fall, puts fire out), then lava (0.0023333).
    fn fluids(&mut self, m: &mut Mob) {
        let b = m.bb();
        let keep = m.vel;
        let (w, hw) = crate::fluid::entity_push(&mut self.s, b, &mut m.vel, false, 0.014);
        m.fh_water = hw;
        if w {
            if !m.in_water && !m.first_tick { self.splash(m); }
            m.fall = 0.0; m.in_water = true;
            if m.fire > 0 { m.fire = 0; m.dirty.flags = true; }
        } else { m.in_water = false; }
        let (_, hl) = crate::fluid::entity_push(&mut self.s, m.bb(), &mut m.vel, true, 0.0023333333333333335);
        // WaterAnimal.isPushedByFluid: false (water/)
        if !water::pushed_by_fluid(m.kind) { m.vel = keep; }
        m.fh_lava = hl;
    }
    /// Entity.doWaterSplashEffect's random draws (the sound's pitch, the bubbles and splashes it makes).
    fn splash(&mut self, m: &mut Mob) {
        let _ = m.rng.next_float(); let _ = m.rng.next_float();
        let n = (1.0 + m.w * 20.0) as i32;
        for _ in 0..n { for _ in 0..3 { m.rng.next_double(); } }
        for _ in 0..n { for _ in 0..2 { m.rng.next_double(); } }
        // doWaterSplashEffect's GameEvent.SPLASH (boss/vibration.rs)
        let l = m.liv(); self.game_event(boss::vibration::Ge::Splash, m.pos, Some(&l), None);
    }
    /// Entity.updateFluidOnEyes (water only matters to mobs here).
    fn fluid_on_eyes(&mut self, m: &mut Mob) {
        m.was_eye_water = m.eye_water;
        let d = m.eye_y() - 0.11111111f32 as f64;
        let c = [m.pos[0].floor() as i32, d.floor() as i32, m.pos[2].floor() as i32];
        let h = crate::fluid::fluid_height(&mut self.s, c, false);
        m.eye_water = h > 0.0 && c[1] as f64 + h > d;
    }

    /// LivingEntity.aiStep (with Monster.aiStep's swing and no-action updates, Zombie and AbstractSkeleton's sun burning, Mob.aiStep).
    fn ai_step(&mut self, m: &mut Mob) {
        // EnderDragon.aiStep replaces LivingEntity.aiStep (mob/boss/dragon.rs)
        if m.kind == Kind::EnderDragon { return self.dragon_ai_step(m); }
        // AbstractHorse.aiStep's tail draw comes before super.aiStep
        if m.hb.is_some() { self.horse_ai_step_pre(m); }
        if cave::mine(m.kind) { self.cave_ai_step_pre(m); }
        if water::mine(m.kind) { self.water_ai_step_pre(m); }
        if nether::mine(m.kind) { self.neth_ai_step_pre(m); }
        // Raider.aiStep before Monster.aiStep: joining the raid at its position (mob/illager/)
        if m.ill.is_some() { self.ill_ai_step_pre(m); }
        if pet::mine(m.kind) { self.pet_ai_step_pre(m); }
        if boss::mine(m.kind) { self.boss_ai_step_pre(m); }
        if m.kind.monster() && cave::monster_class(m.kind) {
            // Monster.aiStep: updateSwingTime, updateNoActionTime (Raider's: + 2 always; Vex's light value is 1)
            if m.swinging { m.swing_time += 1; if m.swing_time >= 6 { m.swing_time = 0; m.swinging = false; } } else { m.swing_time = 0; }
            if illager::idles_fast(m.kind) { m.no_action += 2; } else if self.light_magic(m) > 0.5 { m.no_action += 2; }
        }
        if m.kind.undead() && undead::sun_sensitive(m.kind) && m.alive() && self.sun_burn_tick(m) {
            if let Some(h) = m.equip[5].as_mut() {
                let max = self.d.max_damage(&h.id);
                if max > 0 { let add = m.rng.next_int_b(2); h.c.damage += add as u32; if h.c.damage >= max { m.equip[5] = None; m.dirty.equip = true; } }
            } else if m.fire < 160 { m.fire = 160; m.dirty.flags = true; }
        }
        if undead::mine(m.kind) { self.u1_ai_step(m); }
        // WanderingTrader.aiStep's maybeDespawn (mob/trader.rs)
        if m.kind == Kind::WanderingTrader { self.trader_ai_step(m); }
        if m.no_jump_delay > 0 { m.no_jump_delay -= 1; }
        for k in 0..3 { if m.vel[k].abs() < 0.003 { m.vel[k] = 0.0; } }
        if m.hp <= 0.0 || horse::immobile(m) || illager::immobile(m) { m.jumping = false; m.xxa = 0.0; m.zza = 0.0; }
        else if m.kind != Kind::ArmorStand { self.server_ai_step(m); }   // LivingEntity.serverAiStep: nothing
        if m.jumping {
            let g = if m.in_lava() { m.fh_lava } else { m.fh_water };
            let bl = m.in_water && g > 0.0;
            let h = m.fluid_jump_threshold();
            if !bl || m.ground && !(g > h) {
                if !m.in_lava() || m.ground && !(g > h) {
                    if (m.ground || bl && g <= h) && m.no_jump_delay == 0 { self.jump_from_ground(m); m.no_jump_delay = 10; }
                } else if !self.cave_jump_in_lava(m) { self.jump_in_liquid(m); }
            } else { self.jump_in_liquid(m); }
        } else { m.no_jump_delay = 0; }
        m.xxa *= 0.98; m.zza *= 0.98;
        let input = [m.xxa as f64, m.yya as f64, m.zza as f64];
        // LivingEntity.aiStep: travelRidden when a player controls it (mob/breed.rs)
        if !self.travel_ridden(m, input) { if !horse::refuse_travel(m) { self.travel(m, input); } else { m.vel = [0.0, m.vel[1], 0.0]; self.travel(m, [0.0, input[1], 0.0]); } }
        // LivingEntity.aiStep's removeFrost: getAttribute(MOVEMENT_SPEED) creates the instance (saved from then on)
        m.a.speed.touch();
        if m.kind != Kind::Bat && m.kind != Kind::ArmorStand { self.push_entities(m); }   // ArmorStand.pushEntities: rideable minecarts only (not modelled)
        if cave::mine(m.kind) { self.cave_ai_step_post(m); }
        if water::mine(m.kind) { self.water_ai_step_post(m); }
        if nether::mine(m.kind) { self.neth_ai_step_post(m); }
        if pet::mine(m.kind) { self.pet_ai_step_post(m); }
        if amphib::mine(m.kind) && !m.removed { self.amph_ai_step_post(m); }
        if boss::mine(m.kind) { self.boss_ai_step_post(m); }
        // Mob.aiStep's item pickup is not modelled (no mob picks up items on a fresh world: the special multiplier is 0)
        if m.kind.animal() { self.animal_step(m); }
        if m.hb.is_some() { self.horse_ai_step_post(m); }
        if matches!(m.kind, Kind::Ravager | Kind::SnowGolem) { self.ill_ai_step_post(m); }
        if m.kind == Kind::Chicken { self.chicken_step(m); }
        if m.kind == Kind::IronGolem { self.golem_ai_step(m); }
        // Mob.aiStep's pickup (the villager picks up what it wants), then AgeableMob.aiStep's age
        if m.kind == Kind::Villager { self.villager_pickup(m); self.villager_age_step(m); }
        if m.kind == Kind::Piglin { self.piglin_pickup(m); }
    }
    /// AgeableMob.aiStep: a baby's age counts up to 0 and it grows; Animal.aiStep: inLove counts down.
    fn animal_step(&mut self, m: &mut Mob) {
        if m.alive() { if m.own.age < 0 { m.own.age += 1; if m.own.age == 0 { self.set_baby(m, false); } } else if m.own.age > 0 { m.own.age -= 1; } }
        if m.own.age != 0 { m.own.in_love = 0; }
        if m.own.in_love > 0 { m.own.in_love -= 1; if m.own.in_love % 10 == 0 { for _ in 0..3 { m.rng.next_gaussian(); } for _ in 0..3 { m.rng.next_double(); } } }   // the heart's speeds, then getRandomX(1) / getRandomY / getRandomZ(1) (unit DT12)
    }
    /// Mob.jumpInLiquid: floating mobs +0.04, others +0.3.
    fn jump_in_liquid(&mut self, m: &mut Mob) { m.vel[1] += if m.kind == Kind::Bee { 0.01 } else if m.nav_float() { 0.04f32 as f64 } else { 0.3 }; }
    /// LivingEntity.jumpFromGround: the jump power (JUMP_STRENGTH x the block jump factor).
    pub(crate) fn jump_from_ground(&mut self, m: &mut Mob) {
        if m.kind == Kind::Rabbit { return self.rabbit_jump(m); }
        let f = m.a.jump.value() as f32 * self.jump_factor(m) + m.fx.jump_boost();
        // unit DT12: Slime / MagmaCube.jumpFromGround (no threshold; MagmaCube + size x 0.1)
        if let Some(p) = slime::jump_power(m, f) { m.vel[1] = p as f64; m.impulse = true; return; }
        if f <= 1.0E-5 { return; }
        m.vel[1] = f as f64;
        m.impulse = true;
    }
    fn jump_factor(&self, m: &Mob) -> f32 {
        let f = self.bf(m.cell()).jump;
        let g = self.bf(self.on_pos(m, 0.500001f32)).jump;
        if f == 1.0 { g } else { f }
    }
    /// Entity.getOnPos(f): the supporting block (fences and walls keep their own cell within 0.5), else the cell under the feet.
    pub fn on_pos(&self, m: &Mob, f: f32) -> [i32; 3] {
        if let Some(p) = m.support {
            if !(f > 1.0E-5) { return p; }
            let b = self.bf(p);
            return if (f as f64 <= 0.5 && b.fences) || b.walls || b.gate { p } else { [p[0], (m.pos[1] - f as f64).floor() as i32, p[2]] };
        }
        [m.pos[0].floor() as i32, (m.pos[1] - f as f64).floor() as i32, m.pos[2].floor() as i32]
    }
    /// Entity.getLightLevelDependentMagicValue at the eyes.
    pub fn light_magic(&mut self, m: &Mob) -> f32 {
        let p = [m.pos[0].floor() as i32, m.eye_y().floor() as i32, m.pos[2].floor() as i32];
        light_magic_at(self, p)
    }
    /// Mob.isSunBurnTick.
    fn sun_burn_tick(&mut self, m: &mut Mob) -> bool {
        if !self.is_day() { return false; }
        let f = self.light_magic(m);
        let p = [m.pos[0].floor() as i32, m.eye_y().floor() as i32, m.pos[2].floor() as i32];
        let wet = m.in_water || self.bf(m.cell()).bubble || self.in_rain(m);
        f > 0.5 && m.rng.next_float() * 30.0 < (f - 0.4) * 2.0 && !wet && crate::ticking::sky_light(&mut self.s, p) >= 15
    }
    /// Chicken.aiStep: the egg clock (a random 6000..12000 tick wait, an egg item, the next wait).
    fn chicken_step(&mut self, m: &mut Mob) {
        self.mech_chicken_flap(m);
        if !m.ground && m.vel[1] < 0.0 { m.vel[1] *= 0.6; }
        // flap: oFlap / wing animations are client-side; the egg:
        if m.alive() && !m.baby && !self.chicken_jockey(m.id) {
            m.own.egg_time -= 1;
            if m.own.egg_time <= 0 {
                let _ = m.rng.next_float(); let _ = m.rng.next_float();
                self.spawn_at(m, "egg", 1, 0.0);
                m.own.egg_time = m.rng.next_int_b(6000) + 6000;
            }
        }
    }
    /// Mob.serverAiStep.
    fn server_ai_step(&mut self, m: &mut Mob) {
        m.no_action += 1;
        m.seen.clear();
        let i = m.tick_count + m.id;
        if i % 2 != 0 && m.tick_count > 1 { goals::tick_running(self, m, true, false); goals::tick_running(self, m, false, false); }
        else { goals::select(self, m, true); goals::select(self, m, false); }
        self.nav_tick(m);
        navtrace::tick(self, m);
        // customServerAiStep: the brain mobs' Brain.tick (brain/mod.rs)
        if m.brain.is_some() { brain::custom_server_ai_step(self, m); }
        if m.kind == Kind::ZombifiedPiglin { self.u1_custom_step(m); }
        if illager::caster(m.kind) { self.ill_custom_step(m); }
        // CamelMoveControl stands up to walk; CamelLookControl does nothing while a rider controls it (mob/horse/camel.rs)
        if m.kind == Kind::Camel { self.camel_move_control_pre(m); }
        if cave::mine(m.kind) { self.cave_custom_step(m); }
        if water::mine(m.kind) { self.water_custom_step(m); }
        if nether::mine(m.kind) { self.neth_custom_step(m); }
        if pet::mine(m.kind) { self.pet_custom_step(m); }
        if boss::mine(m.kind) { self.boss_custom_step(m); }
        // Vex.VexMoveControl (mob/illager/spell.rs)
        navtrace::mv(self, m, "head");
        if m.kind == Kind::Vex { self.vex_move_control(m); } else { goals::move_control(self, m); }
        navtrace::mv(self, m, "ret");
        if !(m.kind == Kind::Camel && self.controller_of(m).is_some()) { goals::look_control(self, m); }
        // RabbitJumpControl.tick replaces JumpControl.tick (pet/rabbit.rs)
        if m.kind == Kind::Rabbit { if m.jump_ctl { pet::rabbit::want_jump(m); } self.rabbit_jump_control(m); } else { m.jumping = m.jump_ctl; }
        m.jump_ctl = false;
    }

    /// LivingEntity.travel for a mob (no elytra, no riding, no effects).
    fn travel(&mut self, m: &mut Mob, input: [f64; 3]) {
        // ArmorStand.travel: only with physics (not a marker, gravity on)
        if m.kind == Kind::ArmorStand && !self.ents.hang.stands.get(&m.id).map_or(true, |s| s.physics()) { return; }
        if self.u1_travel(m, input) { return; }
        if self.cave_travel(m, input) { return; }
        if self.water_travel(m, input) { return; }
        if self.neth_travel(m, input) { return; }
        // the vex: noPhysics, no gravity (mob/illager/spell.rs)
        if m.kind == Kind::Vex { self.vex_travel(m, input); return; }
        if self.amph_travel(m, input) { return; }
        // Allay.travel (mob/boss/allay.rs)
        if self.boss_travel(m, input) { return; }
        // Shulker: getDeltaMovement is always zero (shulker.rs)
        if m.kind == Kind::Shulker {
            m.vel = [0.0; 3];
            // Entity.move of the zero motion still ends with the fire check: no fire or lava inside, fire ticks <= 0 become -1 (unit DT8)
            let b = m.bb(); let c = [(b[0] + 1e-6).floor() as i32, (b[1] + 1e-6).floor() as i32, (b[2] + 1e-6).floor() as i32];
            if m.fire <= 0 && !matches!(self.s.name(c[0], c[1], c[2]), "fire" | "soul_fire" | "lava") { m.fire = -1; }
            return;
        }
        // Entity.isNoGravity: the flying parrot (pet/parrot.rs)
        let d = if pet::no_gravity(m) || boss::no_gravity(m) { 0.0 } else { m.a.gravity.value() };
        let bl = m.vel[1] <= 0.0;
        if m.in_water {
            let e = m.pos[1];
            // PolarBear.getWaterSlowDown 0.98 (pet/bear.rs)
            let f = if m.kind == Kind::PolarBear { 0.98f32 } else { 0.8f32 };
            let g = 0.02f32;
            // depth strider's water_movement_efficiency (enchant_more.rs)
            let (f, g) = enchant_more::water_travel(f, g, enchant_more::water_efficiency(m.equip[2].as_ref()), m.ground, m.speed);
            self.move_relative(m, g, input);
            let v = m.vel; self.do_move(m, v);
            let mut v = m.vel;
            if m.hcoll && self.on_climbable(m) { v[1] = 0.2; }
            m.vel = [v[0] * f as f64, v[1] * 0.8f32 as f64, v[2] * f as f64];
            m.vel = fluid_falling(d, bl, m.vel);
            if m.hcoll && self.is_free(m, [m.vel[0], m.vel[1] + 0.6f32 as f64 - m.pos[1] + e, m.vel[2]]) { m.vel[1] = 0.3f32 as f64; }
        } else if m.in_lava() {
            let e = m.pos[1];
            self.move_relative(m, 0.02, input);
            let v = m.vel; self.do_move(m, v);
            if m.fh_lava <= m.fluid_jump_threshold() { m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.8f32 as f64, m.vel[2] * 0.5]; m.vel = fluid_falling(d, bl, m.vel); }
            else { m.vel = [m.vel[0] * 0.5, m.vel[1] * 0.5, m.vel[2] * 0.5]; }
            if d != 0.0 { m.vel[1] += -d / 4.0; }
            if m.hcoll && self.is_free(m, [m.vel[0], m.vel[1] + 0.6f32 as f64 - m.pos[1] + e, m.vel[2]]) { m.vel[1] = 0.3f32 as f64; }
        } else {
            let bp = self.on_pos(m, 0.500001);
            let p = self.bf(bp).friction;
            let f = if m.ground { p * 0.91 } else { 0.91 };
            // handleRelativeFrictionAndCalculateMovement
            let sp = if m.ground { m.speed * (0.21600002f32 / (p * p * p)) } else { 0.02 };
            self.move_relative(m, sp, input);
            if self.on_climbable(m) {
                m.fall = 0.0;
                let c = 0.15f32 as f64;
                m.vel = [m.vel[0].clamp(-c, c), m.vel[1].max(-c), m.vel[2].clamp(-c, c)];
            }
            let v = m.vel; self.do_move(m, v);
            let mut v = m.vel;
            if (m.hcoll || m.jumping) && self.on_climbable(m) { v[1] = 0.2; }
            let q = v[1] - d;
            // LivingEntity.shouldDiscardFriction (the breeze's long jump: mob/boss/; pet::discard_friction)
            m.vel = if boss::discard_friction(m) || pet::discard_friction(m) || amphib::discard_friction(m) { [v[0], q, v[2]] } else { [v[0] * f as f64, if matches!(m.kind, Kind::Bee | Kind::Parrot) { q * f as f64 } else { q * 0.98f32 as f64 }, v[2] * f as f64] };   // FlyingAnimal: q * f (unit DT8)
        }
    }
    /// LivingEntity.onClimbable (ladders, vines ...; spiders climb walls through Spider.onClimbable).
    fn on_climbable(&self, m: &Mob) -> bool { self.bf(m.cell()).climbable || (matches!(m.kind, Kind::Spider | Kind::CaveSpider) && m.own.climbing) }
    /// Entity.moveRelative / getInputVector.
    fn move_relative(&self, m: &mut Mob, f: f32, v: [f64; 3]) {
        let d = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
        if d < 1.0E-7 { return; }
        let v = if d > 1.0 { let l = d.sqrt(); [v[0] / l, v[1] / l, v[2] / l] } else { v };
        let v = [v[0] * f as f64, v[1] * f as f64, v[2] * f as f64];
        let (h, i) = (mth_sin(m.yaw * DEG), mth_cos(m.yaw * DEG));
        m.vel = [m.vel[0] + v[0] * i as f64 - v[2] * h as f64, m.vel[1] + v[1], m.vel[2] + v[2] * i as f64 + v[0] * h as f64];
    }
    /// Entity.isFree: no block collision and no liquid in the box moved by `d`.
    fn is_free(&mut self, m: &Mob, d: [f64; 3]) -> bool {
        let b = m.bb();
        let q = [b[0] + d[0], b[1] + d[1], b[2] + d[2], b[3] + d[0], b[4] + d[1], b[5] + d[2]];
        if collides_for(&self.s, &q, &m.coll_ctx()) { return false; }
        for x in q[0].floor() as i32..q[3].ceil() as i32 { for y in q[1].floor() as i32..q[4].ceil() as i32 { for z in q[2].floor() as i32..q[5].ceil() as i32 { if self.bf([x, y, z]).fluid != 0 { return false; } } } }
        true
    }
    /// Entity.collide: block shapes, then the step-up candidates when the move was blocked sideways on (or onto) the ground.
    fn mob_collide(&self, m: &Mob, v: [f64; 3]) -> [f64; 3] {
        let b = m.bb();
        let q = [b[0] + v[0].min(0.0), b[1] + v[1].min(0.0), b[2] + v[2].min(0.0), b[3] + v[0].max(0.0), b[4] + v[1].max(0.0), b[5] + v[2].max(0.0)];
        let ctx = m.coll_ctx();
        let mut shapes: Vec<[f64; 6]> = colliders_for(&self.s, &q, Some(&ctx)).into_iter().flatten().collect();
        // a strider stands on lava (nether.rs)
        if m.kind == Kind::Strider { shapes.extend(self.neth_lava_shapes(m, &q)); }
        // a shulker's box is a block to the others (shulker.rs)
        shapes.extend(self.shulker_shapes(m, &q));
        let v2 = if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] == 0.0 { v } else { crate::physics::collide_with_shapes(v, b, &shapes) };
        let (bx, by, bz) = (v[0] != v2[0], v[1] != v2[1], v[2] != v2[2]);
        let bl4 = by && v[1] < 0.0;
        let step = m.a.step.value() as f32;
        if step > 0.0 && (bl4 || m.ground) && (bx || bz) {
            let b2 = if bl4 { [b[0], b[1] + v2[1], b[2], b[3], b[4] + v2[1], b[5]] } else { b };
            let mut b3 = [b2[0] + v[0].min(0.0), b2[1], b2[2] + v[2].min(0.0), b2[3] + v[0].max(0.0), b2[4] + step as f64, b2[5] + v[2].max(0.0)];
            if !bl4 { b3[1] -= 1.0E-5f32 as f64; }
            let cells = colliders_for(&self.s, &b3, Some(&ctx));
            let flat: Vec<[f64; 6]> = cells.iter().flatten().copied().collect();
            let fy = v2[1] as f32;
            let mut hs: Vec<f32> = vec![];
            for c in &cells {
                let mut ys: Vec<f64> = c.iter().flat_map(|s| [s[1], s[4]]).collect();
                ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)); ys.dedup();
                for d in ys { let h = (d - b2[1]) as f32; if h < 0.0 || h == fy { continue; } if h > step { break; } if !hs.contains(&h) { hs.push(h); } }
            }
            hs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for g in hs {
                let v3 = crate::physics::collide_with_shapes([v[0], g as f64, v[2]], b2, &flat);
                if v3[0] * v3[0] + v3[2] * v3[2] > v2[0] * v2[0] + v2[2] * v2[2] { let d = b[1] - b2[1]; return [v3[0], v3[1] - d, v3[2]]; }
            }
        }
        v2
    }
    /// Entity.move(SELF, v) for a mob.
    pub fn do_move(&mut self, m: &mut Mob, mut v: [f64; 3]) {
        let was_fire = m.on_fire();
        if m.stuck[0] * m.stuck[0] + m.stuck[1] * m.stuck[1] + m.stuck[2] * m.stuck[2] > 1.0E-7 {
            v = [v[0] * m.stuck[0], v[1] * m.stuck[1], v[2] * m.stuck[2]]; m.stuck = [0.0; 3]; m.vel = [0.0; 3];
        }
        let v2 = self.mob_collide(m, v);
        let d = v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2];
        if d > 1.0E-7 { m.pos = [m.pos[0] + v2[0], m.pos[1] + v2[1], m.pos[2] + v2[2]]; }
        let equal = |a: f64, b: f64| (b - a).abs() < 1.0E-5f32 as f64;
        let (hx, hz) = (!equal(v[0], v2[0]), !equal(v[2], v2[2]));
        m.hcoll = hx || hz;
        m.vcoll = v[1] != v2[1];
        let below = m.vcoll && v[1] < 0.0;
        // setOnGroundWithMovement -> checkSupportingBlock
        m.ground = below;
        if below {
            let b = m.bb();
            let q = [b[0], b[1] - 1.0E-6, b[2], b[3], b[1], b[5]];
            let mut sup = self.supporting(m, &q);
            if sup.is_none() && !m.ground_no_blocks { sup = self.supporting(m, &[q[0] - v2[0], q[1], q[2] - v2[2], q[3] - v2[0], q[4], q[5] - v2[2]]); m.support = sup; }
            else if sup.is_some() || m.ground_no_blocks { m.support = sup; }
            m.ground_no_blocks = sup.is_none();
        } else { m.ground_no_blocks = false; m.support = None; }
        let bp = self.on_pos(m, 0.2);
        let st = self.s.blk(bp[0], bp[1], bp[2]).unwrap_or(self.d.air);
        // LivingEntity.checkFallDamage: out of water the water push runs again
        // FlyingMob, Bat, Bee, Parrot, Allay: checkFallDamage does nothing (unit DT8)
        let nf = super::dt8::no_fall_check(m.kind);
        if !m.in_water && !nf {
            let (w, hw) = crate::fluid::entity_push(&mut self.s, m.bb(), &mut m.vel, false, 0.014);
            if w { if !m.in_water && !m.first_tick { self.splash(m); } m.fall = 0.0; m.in_water = true; m.fh_water = hw; if m.fire > 0 { m.fire = 0; m.dirty.flags = true; } } else { m.in_water = false; }
        }
        if nf {} else if m.ground {
            // Entity.checkFallDamage: fallOn, then GameEvent.HIT_GROUND with the supporting block (boss/vibration.rs)
            if m.fall > 0.0 { self.mech_mob_changed_block(m, true); self.fall_on(m, st, bp); let l = m.liv(); self.game_event(boss::vibration::Ge::HitGround, m.pos, Some(&l), Some(st)); }
            m.fall = 0.0;
        } else if v2[1] < 0.0 { m.fall -= v2[1] as f32; }
        if m.removed { return; }
        if m.hcoll { if hx { m.vel[0] = 0.0; } if hz { m.vel[2] = 0.0; } }
        if v[1] != v2[1] { self.after_fall_on(m, st); }
        if m.ground { self.step_on(m, st, bp); }
        // movement emission: the step clock (its swim sound draws two floats)
        let mv = v2;
        let op = self.on_pos(m, 1.0E-5);
        let ost = self.bf(op);
        m.walk_dist += ((mv[0] * mv[0] + mv[2] * mv[2]).sqrt() as f32) * 0.6;
        let climb = ost.climbable || ost.powder;
        let fy = if climb { mv[1] } else { 0.0 };
        m.move_dist += ((mv[0] * mv[0] + fy * fy + mv[2] * mv[2]).sqrt() as f32) * 0.6;
        if m.move_dist > m.next_step && !ost.air {
            let legacy = self.bf(bp);
            let stepped = (!legacy.air && (m.ground || legacy.climbable)) || (op != bp && !ost.air && (m.ground || climb));
            if stepped {
                m.next_step = (m.move_dist as i32 + 1) as f32;
                // Entity.move: GameEvent.STEP (mob/boss/vibration.rs; not on a block that occludes vibrations)
                if !self.s.name(op[0], op[1], op[2]).ends_with("_wool") { let l = m.liv(); self.game_event(boss::vibration::Ge::Step, m.pos, Some(&l), None); }
            }
            // MovementEmission.EVENTS (silverfish, endermites, bats: cave.rs) makes no swim sound
            else if m.in_water { m.next_step = (m.move_dist as i32 + 1) as f32; if !cave::events_only(m.kind) && !water::events_only(m.kind) { let _ = m.rng.next_float(); let _ = m.rng.next_float(); } let l = m.liv(); self.game_event(boss::vibration::Ge::Swim, m.pos, Some(&l), None); }
        }
        // Entity.move's flyDist and processFlappingMovement (mech.rs)
        self.mech_after_move(m, mv, ost.air);
        self.inside_blocks(m);
        // the speed factor (soul sand, honey; soul speed's movement efficiency: mech.rs)
        let h = self.mech_speed_factor(m.id, self.speed_factor(m)) as f64;
        m.vel = [m.vel[0] * h, m.vel[1], m.vel[2] * h];
        let b = m.bb();
        let q = [b[0] + 1e-6, b[1] + 1e-6, b[2] + 1e-6, b[3] - 1e-6, b[4] - 1e-6, b[5] - 1e-6];
        let mut burning = false;
        for x in q[0].floor() as i32..=q[3].floor() as i32 { for y in q[1].floor() as i32..=q[4].floor() as i32 { for z in q[2].floor() as i32..=q[5].floor() as i32 {
            let n = self.s.name(x, y, z); if matches!(n, "fire" | "soul_fire" | "lava") { burning = true; }
        } } }
        if !burning { if m.fire <= 0 { m.fire = -1; } if was_fire && m.in_water { let _ = m.rng.next_float(); let _ = m.rng.next_float(); } }
        if m.on_fire() && m.in_water { m.fire = -1; m.dirty.flags = true; }
    }
    /// Level.findSupportingBlock: of the cells whose collision meets the box, the closest to the entity (distToCenterSqr), first wins ties.
    fn supporting(&self, m: &Mob, q: &[f64; 6]) -> Option<[i32; 3]> {
        let mut best: Option<([i32; 3], f64)> = None;
        for x in (q[0] - 1e-7).floor() as i32 - 1..=(q[3] + 1e-7).floor() as i32 + 1 { for y in (q[1] - 1e-7).floor() as i32 - 1..=(q[4] + 1e-7).floor() as i32 + 1 { for z in (q[2] - 1e-7).floor() as i32 - 1..=(q[5] + 1e-7).floor() as i32 + 1 {
            let id = self.s.blk(x, y, z).unwrap_or(self.d.unknown);
            if !crate::fluid::coll(&self.d, id).iter().any(|s| meets(&[s[0] + x as f64, s[1] + y as f64, s[2] + z as f64, s[3] + x as f64, s[4] + y as f64, s[5] + z as f64], q)) { continue; }
            let d = dist2([x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5], m.pos);
            if best.map_or(true, |b| d < b.1 || d == b.1 && cmp_pos([x, y, z], b.0)) { best = Some(([x, y, z], d)); }
        } } }
        best.map(|b| b.0)
    }
    fn speed_factor(&self, m: &Mob) -> f32 {
        let here = self.bf(m.cell());
        let n = self.s.name(m.cell()[0], m.cell()[1], m.cell()[2]);
        if n == "water" || n == "bubble_column" { return here.speed; }
        if here.speed == 1.0 { self.bf(self.on_pos(m, 0.500001)).speed } else { here.speed }
    }
    /// Block.fallOn: the default fall damage (hay bales 0.2, beds 0.5, slime blocks none unless sneaking), farmland trampled.
    fn fall_on(&mut self, m: &mut Mob, st: u16, bp: [i32; 3]) {
        let n = self.d.block(st).name.clone();
        let f = m.fall;
        let mult = match n.as_str() { "hay_block" => 0.2, "slime_block" => 0.0, _ if n.ends_with("_bed") => 0.5, _ => 1.0 };
        // TurtleEggBlock.fallOn (u15.rs)
        if n == "turtle_egg" { self.turtle_egg_fall_on(u15::Who::Mob(m.kind), bp); }
        if n == "farmland" && self.rule("mobGriefing") && self.s.rt.random.next_float() < f - 0.5 && m.w * m.w * m.h > 0.512 {
            let dirt = self.d.bid("dirt");
            crate::redstone::level_set(&mut self.s, bp, dirt, 3);
        }
        if mult > 0.0 { self.cause_fall_damage(m, f, mult); }
    }
    /// LivingEntity.causeFallDamage (Creeper adds to its swell).
    fn cause_fall_damage(&mut self, m: &mut Mob, f: f32, g: f32) {
        if m.kind.fall_immune() { return; }
        if m.hb.is_some() { return self.horse_fall_damage(m, f, g); }
        let h = m.a.safe_fall.value() as f32;
        let i = (((f - h) * g) as f64 * m.a.fall_mult.value()).ceil() as i32;
        // Frog.calculateFallDamage: 5 less (mob/amphib/)
        let i = (if m.kind == Kind::Frog { i - 5 } else { i }) - pet::fall_reduction(m.kind);
        if i > 0 { self.mob_hurt(m, i as f32, Src::env("fall")); }
        if m.kind == Kind::Creeper { m.own.swell += (f * 1.5) as i32; if m.own.swell > 25 { m.own.swell = 25; } }
    }
    /// Block.updateEntityAfterFallOn: stop falling; slime bounces (living: -vy), beds bounce (x 0.66).
    fn after_fall_on(&mut self, m: &mut Mob, st: u16) {
        let n = self.d.block(st).name.as_str();
        if n == "slime_block" && m.vel[1] < 0.0 { m.vel[1] = -m.vel[1]; }
        else if n.ends_with("_bed") && m.vel[1] < 0.0 { m.vel[1] = -m.vel[1] * 0.66f32 as f64; }
        else { m.vel[1] = 0.0; }
    }
    /// Block.stepOn: magma burns (hot_floor), slime slows.
    fn step_on(&mut self, m: &mut Mob, st: u16, _bp: [i32; 3]) {
        match self.d.block(st).name.as_str() {
            "magma_block" => if !m.kind.fire_immune() { self.mob_hurt(m, 1.0, Src::env("hot_floor")); },
            "slime_block" => { let d = m.vel[1].abs(); if d < 0.1 { let e = 0.4 + d * 0.2; m.vel = [m.vel[0] * e, m.vel[1], m.vel[2] * e]; } }
            // SculkSensorBlock.stepOn (mob/boss/vibration.rs)
            "sculk_sensor" | "calibrated_sculk_sensor" => self.vibration_step_on(m, _bp),
            // TurtleEggBlock.stepOn (u15.rs)
            "turtle_egg" => self.turtle_egg_step_on(u15::Who::Mob(m.kind), _bp),
            _ => {}
        }
    }
    /// Entity.checkInsideBlocks: cobwebs, berry bushes, powder snow slow; cactus, fire and campfires hurt.
    fn inside_blocks(&mut self, m: &mut Mob) {
        let b = m.bb();
        let lo = [(b[0] + 1e-7).floor() as i32, (b[1] + 1e-7).floor() as i32, (b[2] + 1e-7).floor() as i32];
        let hi = [(b[3] - 1e-7).floor() as i32, (b[4] - 1e-7).floor() as i32, (b[5] - 1e-7).floor() as i32];
        for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { for z in lo[2]..=hi[2] {
            if !m.alive() { return; }
            let n = self.s.name(x, y, z).to_string();
            match n.as_str() {
                "cobweb" => if !matches!(m.kind, Kind::Spider | Kind::CaveSpider) { m.fall = 0.0; m.stuck = [0.25, 0.05f32 as f64, 0.25]; },
                "sweet_berry_bush" => { m.stuck = [0.8f32 as f64, 0.75, 0.8f32 as f64]; }
                "powder_snow" => { m.stuck = [0.9f32 as f64, 1.5, 0.9f32 as f64]; }
                "cactus" => { self.mob_hurt(m, 1.0, Src::env("cactus")); }
                // NetherPortalBlock / EndPortalBlock.entityInside (serve/portal.rs)
                "nether_portal" | "end_portal" => self.mob_portal_inside(m, [x, y, z], b),
                "fire" | "soul_fire" => { if !m.kind.fire_immune() { m.fire += 1; if m.fire == 0 { m.fire = 160; m.dirty.flags = true; } } self.mob_hurt(m, if n == "fire" { 1.0 } else { 2.0 }, Src::env("in_fire")); }
                _ => {}
            }
        } } }
    }
    /// LivingEntity.pushEntities: the pushable entities meeting the box (cramming after 24), each pushed and pushing.
    fn push_entities(&mut self, m: &mut Mob) {
        self.vehicles_pushed_by(m);
        let list: Vec<Liv> = self.entities_in(m.bb(), Some(m.id)).into_iter().filter(|l| l.alive && !l.spectator && l.kind != Some(Kind::Bat) && l.kind != Some(Kind::ArmorStand))
            // AbstractHorse.isPushable: not while it carries someone (mob/horse/)
            .filter(|l| !self.ents.get(l.id).map_or(false, |o| o.hb.is_some() && !self.passengers_of(o.id).is_empty())).collect();
        if list.is_empty() { return; }
        let i = 24;
        if list.len() > i - 1 && m.rng.next_int_b(4) == 0 && list.len() > i - 1 { self.mob_hurt(m, 6.0, Src::env("cramming")); }
        let root = self.root_vehicle(m.id);
        for l in list {
            // IronGolem.doPush: an Enemy that is not a creeper becomes the target 1 in 20
            if m.kind == Kind::IronGolem && l.kind.map_or(false, |k| k.monster() && k != Kind::Creeper) && m.rng.next_int_b(20) == 0 { m.target = Some(l.id); }
            // Warden.doPush (mob/boss/warden.rs)
            if m.kind == Kind::Warden { self.warden_do_push(m, &l); }
            // Entity.push: not between passengers of the same vehicle
            if self.root_vehicle(l.id) == root { continue; }
            // entity2.push(mob): both move apart by 0.05 x (1 / sqrt(absMax)) along the larger axis distance
            let (mut d, mut e) = (m.pos[0] - l.pos[0], m.pos[2] - l.pos[2]);
            let mut f = d.abs().max(e.abs());
            if f >= 0.01f32 as f64 {
                f = f.sqrt(); d /= f; e /= f;
                let g = (1.0 / f).min(1.0);
                d *= g; e *= g; d *= 0.05f32 as f64; e *= 0.05f32 as f64;
                if l.player.is_none() { let climb = self.ents.get(l.id).map_or(true, |o| self.bf_climb(o)); if let Some(o) = self.ents.get_mut(l.id) { if !climb { o.vel[0] -= d; o.vel[2] -= e; o.impulse = true; } } }
                // a player is pushed too (Player.isPushable: alive, not a spectator, not on a climbable; unit deaths, dd_zombie_player)
                else if let Some(pi) = l.player { if !self.players[pi].dead && !self.player_climbing(pi) { let p = &mut self.players[pi]; p.vel[0] -= d; p.vel[2] -= e; } }
                if !self.on_climbable(m) { m.vel[0] += d; m.vel[2] += e; m.impulse = true; }
                self.cave_pushed(m, &l);
            }
        }
    }
    /// LivingEntity.pushEntities of a server player (ServerPlayer.doTick -> LivingEntity.aiStep, after travel; unit deaths): every pushable
    /// entity meeting the player's box is pushed away from it (Entity.push: 0.05 x 1/sqrt(absMax) along the axes) and the player away from
    /// it. Before this the player only took part when a mob's own aiStep met it, so a zombie at a player's side was pushed back half as much
    /// and hit sooner (dd_zombie_player, dd_two_zombies). Not modelled: vehicles (Boat/AbstractMinecart.push) and cramming (24 entities).
    pub(crate) fn player_push_entities(&mut self, pi: usize) {
        let p = &self.players[pi];
        if p.dead || p.gm == 3 { return; }
        let (eid, bb) = (p.eid, self.player_liv(pi).bb());
        let list: Vec<Liv> = self.entities_in(bb, Some(eid)).into_iter().filter(|l| l.alive && !l.spectator && l.kind != Some(Kind::Bat) && l.kind != Some(Kind::ArmorStand))
            .filter(|l| l.player.is_some() || self.ents.get(l.id).is_some_and(|o| o.hb.is_none() || self.passengers_of(o.id).is_empty())).collect();
        let root = self.root_vehicle(eid);
        for l in list {
            if self.root_vehicle(l.id) == root { continue; }
            // l.push(player): l moves away from the player by (d, e), the player the other way
            let me = self.players[pi].pos;
            let (mut d, mut e) = (me[0] - l.pos[0], me[2] - l.pos[2]);
            let mut f = d.abs().max(e.abs());
            if f < 0.01f32 as f64 { continue; }
            f = f.sqrt(); d /= f; e /= f;
            let g = (1.0 / f).min(1.0);
            d *= g; e *= g; d *= 0.05f32 as f64; e *= 0.05f32 as f64;
            match l.player {
                None => {
                    let pushable = self.ents.get(l.id).is_some_and(|o| !self.on_climbable(o) && self.passengers_of(o.id).is_empty());
                    if pushable { if let Some(o) = self.ents.get_mut(l.id) { o.vel[0] -= d; o.vel[2] -= e; o.impulse = true; } }
                }
                Some(q) => { if !self.players[q].dead && !self.player_climbing(q) { let o = &mut self.players[q]; o.vel[0] -= d; o.vel[2] -= e; } }
            }
            if !self.player_climbing(pi) { let p = &mut self.players[pi]; p.vel[0] += d; p.vel[2] += e; }
        }
    }
    fn bf_climb(&self, o: &Mob) -> bool { self.ents.table.get(self.s.blk(o.cell()[0], o.cell()[1], o.cell()[2]).unwrap_or(self.d.air)).climbable }

    // ---- damage ----
    /// LivingEntity.hurt for a mob (with Mob.playHurtSound, Zombie's reinforcement roll on hard): whether it counted.
    pub fn mob_hurt(&mut self, m: &mut Mob, mut f: f32, src: Src) -> bool {
        if m.kind == Kind::ArmorStand { return self.stand_hurt(m, f, src); }   // ArmorStand.hurt (armor_stand.rs)
        if m.removed || m.hp <= 0.0 { return false; }
        // Raider.hurt: the raid's boss bar before the damage (mob/illager/)
        if m.ill.is_some() { self.ill_hurt(m); }
        if let Some(r) = self.cave_hurt(m, f, src) { return r; }
        if water::mine(m.kind) { self.water_hurt_pre(m, &src); }
        if pet::mine(m.kind) { self.pet_hurt_pre(m, &src); f = pet::hurt_amount(m, f); }
        if m.kind == Kind::Axolotl { self.axolotl_hurt_pre(m, f, &src); }
        if let Some(r) = self.neth_hurt(m, f, src) { return r; }
        if let Some(r) = self.shulker_hurt(m, f, src) { return r; }
        if let Some(r) = self.boss_hurt(m, f, src) { return r; }
        if src.is_fire() && m.kind.fire_immune() && !self.neth_bypass_fire(m) { return false; }
        if src.is_fire() && m.fx.has(crate::serve::effect::Eff::FireResistance) { return false; }
        // LivingEntity.hurt: a sleeper wakes
        if m.vil.as_ref().map_or(false, |v| v.sleeping.is_some()) { if let Some(mut br) = m.brain.take() { self.stop_sleeping(m, &mut br); m.brain = Some(br); } }
        m.no_action = 0;
        if src.is_fire() && false { return false; }
        if matches!(src.ty, "falling_block" | "falling_anvil" | "falling_stalactite") && m.equip[5].is_some() { f *= 0.75; }
        let first;
        if m.invul as f32 > 10.0 && src.ty != "mace_smash" {
            if f <= m.last_hurt { return false; }
            self.actually_hurt(m, &src, f - m.last_hurt);
            m.last_hurt = f; first = false;
        } else {
            m.last_hurt = f; m.invul = 20;
            self.actually_hurt(m, &src, f);
            m.hurt_time = 10; first = true;
        }
        if let Some(a) = src.attacker {
            if let Some(l) = self.liv(a) {
                // Villager.setLastHurtByMob: the reputation event first
                if m.kind == Kind::Villager { self.villager_hurt_by(m, a, l.player.is_some()); }
                m.hurt_by = Some(a); m.hurt_by_ts = m.tick_count;
                if l.player.is_some() { m.hurt_by_player_time = 100; m.hurt_by_player = Some(a); }
            }
        }
        if first {
            self.ents.ev.push(track::Ev::Damage(m.id, src.ty, src.attacker, src.direct, src.pos));
            if !src.no_impact() { m.hurt_marked = true; }
            if !src.no_knockback() {
                let (mut d, mut e) = (0.0, 0.0);
                if let (true, Some(v)) = (src.is_projectile(), src.direct_vel) { d = -v[0]; e = -v[2]; }
                else if let Some(p) = src.pos { d = p[0] - m.pos[0]; e = p[2] - m.pos[2]; }
                else if let Some(p) = src.direct.and_then(|x| self.thrown_pos(x)) { d = p[0] - m.pos[0]; e = p[2] - m.pos[2]; }   // a potion or cloud (unit deaths)
                knockback(m, 0.4f32 as f64, d, e);                         // LivingEntity.hurt: knockback(0.4F, ...) (unit DT8)
            }
        }
        if m.hp <= 0.0 {
            if first { m.voice(); }
            self.mob_die(m, src);
        } else if first { m.ambient = -self.ambient_interval(m); m.voice(); }
        m.last_damage = Some(src.ty); m.last_damage_by = src.attacker; m.last_damage_stamp = self.game_time();
        self.mob_effects_on_hurt(m);
        // Zombie.hurt: reinforcements on hard
        if undead::zombie_like(m.kind) && self.difficulty == 3 {
            let t = m.target.or(src.attacker);
            if t.is_some() && (m.rng.next_float() as f64) < m.a.reinforce.value() && self.rule("doMobSpawning") { self.zombie_reinforcements(m, t); }
        }
        // AbstractHorse.hurt: 1 in 3 it rears
        if m.hb.is_some() { self.horse_hurt(m); }
        // Squid.hurt's ink, GlowSquid's dark ticks (water/)
        if water::mine(m.kind) { self.water_hurt_post(m); }
        true
    }
    /// Zombie.hurt's reinforcement search: 50 tries at 7..40 blocks along each axis.
    fn zombie_reinforcements(&mut self, m: &mut Mob, target: Option<i32>) {
        let (i, j, k) = (m.pos[0].floor() as i32, m.pos[1].floor() as i32, m.pos[2].floor() as i32);
        let mut z = self.new_mob(Kind::Zombie, [0.0; 3], 0.0);
        for _ in 0..50 {
            let mut c = [0; 3];
            for (n, base) in [i, j, k].iter().enumerate() {
                let a = crate::jrand::mth_next_int(&mut m.rng, 7, 40); let b = crate::jrand::mth_next_int(&mut m.rng, -1, 1);
                c[n] = base + a * b;
            }
            if spawn::placement_ok(self, Kind::Zombie, c) && spawn::spawn_rules(self, Kind::Zombie, c, "reinforcement") {
                z.pos = [c[0] as f64, c[1] as f64, c[2] as f64];
                let near = self.players.iter().any(|p| p.gm != 3 && !p.dead && dist2(p.pos, z.pos) < 49.0);
                if !near && !collides(&self.s, &z.bb()) && !self.box_liquid(&z.bb()) {
                    z.target = target;
                    let mut g = None;
                    self.finalize_spawn(&mut z, "reinforcement", &mut g);
                    self.add_mob(z);
                    let d = m.a.reinforce.get("reinforcement_caller_charge").unwrap_or(0.0);
                    m.a.reinforce.set("reinforcement_caller_charge", Op::Add, d - 0.05);
                    if let Some(id) = self.ents.order.last().and_then(|e| if let Ent::Mob(i) = e { Some(*i) } else { None }) {
                        if let Some(n) = self.ents.get_mut(id) { n.a.reinforce.set("reinforcement_callee_charge", Op::Add, -0.05f32 as f64); }
                    }
                    break;
                }
            }
        }
    }
    pub fn box_liquid(&self, b: &[f64; 6]) -> bool {
        for x in b[0].floor() as i32..b[3].ceil() as i32 { for y in b[1].floor() as i32..b[4].ceil() as i32 { for z in b[2].floor() as i32..b[5].ceil() as i32 { if self.bf([x, y, z]).fluid != 0 { return true; } } } }
        false
    }
    /// LivingEntity.actuallyHurt: armour (CombatRules.getDamageAfterAbsorb; the armour items take damage), then the health.
    fn actually_hurt(&mut self, m: &mut Mob, src: &Src, mut f: f32) {
        // Animal.actuallyHurt (resetLove), Camel's standUpInstantly (mob/breed.rs)
        // Wolf.actuallyHurt: armour that absorbs the damage replaces the whole of it (pet/wolf.rs)
        if pet::mine(m.kind) && self.pet_actually_hurt(m, src, f) { return; }
        if m.kind.animal() { self.animal_actually_hurt(m); }
        if !src.bypasses_armor() {
            for s in 2..6 { if let Some(it) = m.equip[s].as_mut() { if armor_of(&it.id).0 > 0.0 { it.c.damage += (f / 4.0).max(1.0) as u32; } } }
            let armor = m.armor_value() as f32;
            let tough = (m.a.toughness.value() + m.equip[2..6].iter().flatten().map(|i| armor_of(&i.id).1).sum::<f64>()) as f32;
            f = damage_after_absorb(f, armor, tough);
        }
        // getDamageAfterMagicAbsorb (resistance), then the absorption amount (effect.rs)
        f = m.fx.after_resistance(src.ty, f);
        // the armour's damage_protection enchantments (mob/enchant.rs)
        f = enchant::after_magic_absorb(f, &m.equip[2..6], &enchant::DmgTags::of(src));
        if m.kind == Kind::Witch { f = witch::magic_absorb(m, src, f); }
        let ma = m.a.max_absorption.value() as f32;
        f = m.fx.absorb(f, ma);
        // the damage taken posts ENTITY_DAMAGE (mob/boss/vibration.rs)
        if f != 0.0 { let h = m.hp - f; m.set_hp(h); let l = m.liv(); self.game_event(boss::vibration::Ge::EntityDamage, m.pos, Some(&l), None); }
        // Armadillo.actuallyHurt after LivingEntity's (pet/armadillo.rs)
        if m.kind == Kind::Armadillo { self.armadillo_actually_hurt(m, src); }
    }
    /// LivingEntity.die: loot (when the last hit was a player's within 100 ticks: lastHurtByPlayerTime), equipment, experience; the death event.
    pub fn mob_die(&mut self, m: &mut Mob, src: Src) {
        if m.removed || m.dead { return; }
        // Villager.die: the witnesses and the POIs before LivingEntity.die
        if m.kind == Kind::Villager { self.villager_die(m, &src); }
        // Raider.die: the wave's leader, the hero, out of the raid (mob/illager/)
        if m.ill.is_some() { self.ill_die(m, &src); }
        m.dead = true;
        if pet::mine(m.kind) { self.pet_die(m); }
        // GameEvent.ENTITY_DIE before the loot (mob/boss/vibration.rs)
        { let l = m.liv(); self.game_event(boss::vibration::Ge::EntityDie, m.pos, Some(&l), None); }
        // the sculk catalysts' listeners (BY_DISTANCE, after the others): sculk.rs
        self.sculk_catalyst_death(m);
        // dropAllDeathLoot: the table, then Mob.dropCustomDeathLoot (the equipment), when loot is on (Monster: always; Animal: not a baby)
        if self.rule("doMobLoot") && (m.kind.monster() || !m.baby) { self.drop_loot(m, &src); self.drop_equipment(m, &src); self.cave_death_loot(m); self.neth_death_loot(m); self.boss_death_loot(m); }
        // LivingEntity.dropEquipment: Pig's saddle, AbstractHorse's inventory and chest (mob/breed.rs)
        self.fam_drop_equipment(m);
        self.drop_experience(m, &src);
        self.ents.ev.push(track::Ev::Status(m.id, 3));
    }
    /// Mob.dropCustomDeathLoot: each equipment slot with its drop chance (0.085 by default, Looting's equipment_drops: loot.rs).
    fn drop_equipment(&mut self, m: &mut Mob, src: &Src) {
        let player = m.hurt_by_player_time > 0;
        for s in [0usize, 1, 2, 3, 4, 5] {
            let Some(it) = m.equip[s].clone() else { continue };
            let f = m.drop_chance[s];
            let bl = f > 1.0;
            if f == 0.0 { continue; }
            let f = self.equipment_drop_chance(f, src);
            if (player || bl) && m.rng.next_float() < f {
                let mut it = it;
                if !bl && self.d.max_damage(&it.id) > 0 {
                    // setDamageValue(max - nextInt(1 + nextInt(max(max - 3, 1))))
                    let max = self.d.max_damage(&it.id) as i32;
                    let inner = m.rng.next_int_b((max - 3).max(1));
                    it.c.damage = (max - m.rng.next_int_b(1 + inner)) as u32;
                }
                self.spawn_at_item(m, it, 0.0);
                m.equip[s] = None;
            }
        }
    }
    /// LivingEntity.dropFromLootTable through the type's loot table (loot.rs).
    fn drop_loot(&mut self, m: &mut Mob, src: &Src) { self.drop_from_table(m, src); }
    /// Entity.spawnAtLocation: an item entity at the feet (+ y offset) with ItemEntity's level-random motion and the default pickup delay.
    pub fn spawn_at(&mut self, m: &Mob, item: &str, n: u32, dy: f64) { self.spawn_at_item(m, Item::new(item, n), dy); }
    pub fn spawn_at_item(&mut self, m: &Mob, it: Item, dy: f64) {
        if it.n == 0 { return; }
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let id = crate::fluid::spawn(&mut self.s, &it.id, it.n, [m.pos[0], m.pos[1] + dy, m.pos[2]], vel, 10);
        self.ent_items.insert(id, it);
    }

    // ---- players as targets ----
    /// ServerPlayer.hurt -> Player.hurt (difficulty scaling) -> LivingEntity.hurt (the cooldown in `take_damage`, armour, absorption,
    /// knockback with the velocity sent to the player, the hurt animation for everyone). Whether it counted.
    pub fn player_hurt(&mut self, pi: usize, mut f: f32, src: Src) -> bool {
        let p = &self.players[pi];
        if p.dead || p.gm == 3 || (p.gm == 1 && !src.bypasses_invulnerability()) { return false; }
        // DamageSource.scalesWithDifficulty: WHEN_CAUSED_BY_LIVING_NON_PLAYER (the attacker is a mob) or ALWAYS (explosions)
        let scales = src.is_explosion() || src.attacker.map_or(false, |a| self.ents.get(a).is_some());
        if scales { f = match self.difficulty { 0 => 0.0, 1 => (f / 2.0 + 1.0).min(f), 3 => f * 3.0 / 2.0, _ => f }; }
        if f == 0.0 { return false; }
        let before = self.players[pi].invulnerable_time;
        let Some(mut dmg) = self.players[pi].take_damage(f, src.ty) else { return false };
        let first = before as f32 <= 10.0;
        if !src.bypasses_armor() {
            let mut armor = 0.0; let mut tough = 0.0;
            for s in 5..9 {
                if let Some(it) = self.players[pi].inv[s].as_mut() {
                    let a = armor_of(&it.id);
                    armor += a.0; tough += a.1;
                    if a.0 > 0.0 { it.c.damage += (f / 4.0).max(1.0) as u32; }
                }
            }
            dmg = damage_after_absorb(dmg, armor as f32, tough as f32);
        }
        dmg = enchant::after_magic_absorb(dmg, &self.players[pi].inv[5..9], &enchant::DmgTags::of(&src));
        self.note_hurt(pi, src.ty, src.attacker, dmg);
        let p = &mut self.players[pi];
        p.hp = (p.hp as f32 - dmg).max(0.0) as f64;
        self.exhaust(pi, src.exhaustion());
        if first {
            let eid = self.players[pi].eid;
            self.ents.ev.push(track::Ev::Damage(eid, src.ty, src.attacker, src.direct, src.pos));
            if !src.no_knockback() {
                let (mut d, mut e) = (0.0, 0.0);
                if let (true, Some(v)) = (src.is_projectile(), src.direct_vel) { d = -v[0]; e = -v[2]; }
                else if let Some(q) = src.pos { d = q[0] - self.players[pi].pos[0]; e = q[2] - self.players[pi].pos[2]; }
                else if let Some(q) = src.direct.and_then(|x| self.thrown_pos(x)) { d = q[0] - self.players[pi].pos[0]; e = q[2] - self.players[pi].pos[2]; }   // a potion or cloud (unit deaths)
                self.player_knockback(pi, 0.4f32 as f64, d, e);
            }
        }
        // the owner goals' memory and Player.hurt's removeEntitiesOnShoulder (pet/)
        self.pet_note_player_hurt(pi, src.attacker); self.pet_player_tick(pi, true);
        if self.players[pi].hp <= 0.0 { self.die(pi); }
        true
    }
    /// LivingEntity.knockback on a player: the server's motion of the player and ServerEntity's hurtMarked velocity packet
    /// to the player and its watchers.
    pub fn player_knockback(&mut self, pi: usize, d: f64, x: f64, z: f64) {
        let d = d * (1.0 - self.players[pi].inv[5..9].iter().flatten().map(|i| armor_of(&i.id).2).sum::<f64>().min(1.0));
        if d <= 0.0 { return; }
        let (mut x, mut z) = (x, z);
        while x * x + z * z < 1.0E-5f32 as f64 { x = (rand_f() - rand_f()) * 0.01; z = (rand_f() - rand_f()) * 0.01; }
        let l = (x * x + z * z).sqrt();
        let (vx, vz) = (x / l * d, z / l * d);
        // the player's server motion: half of its own plus the knock (unit deaths: the travel then moves it, so its pushEntities in the same
        // tick no longer meets the attacker; dd_zombie_player)
        let (ground, w) = (self.players[pi].ground, self.players[pi].vel);
        self.players[pi].vel = [w[0] / 2.0 - vx, if ground { 0.4f64.min(w[1] / 2.0 + d) } else { w[1] }, w[2] / 2.0 - vz];
        // the packet as before, the knock of a still player (not vanilla: ServerEntity.sendChanges sends the motion in the next tick's
        // chunk phase, after the connection tick's travel; several units add to this event; open in docs/proposed/sim-real/unit-deaths.md)
        let v = [-vx, if ground { 0.4f64.min(d) } else { 0.0 }, -vz];
        let eid = self.players[pi].eid;
        self.ents.ev.push(track::Ev::Velocity(eid, v));
    }
}

/// Math.random for knockback's degenerate direction.
fn rand_f() -> f64 { use std::cell::Cell; thread_local!(static R: Cell<u64> = Cell::new(0x853C49E6748FEA9B)); R.with(|r| { let mut x = r.get(); x ^= x << 13; x ^= x >> 7; x ^= x << 17; r.set(x); (x >> 11) as f64 / (1u64 << 53) as f64 }) }
/// CombatRules.getDamageAfterAbsorb (no weapon armour-effectiveness enchantments).
pub fn damage_after_absorb(f: f32, armor: f32, tough: f32) -> f32 {
    let i = 2.0 + tough / 4.0;
    let j = (armor - f / i).clamp(armor * 0.2, 20.0);
    let k = j / 25.0;
    f * (1.0 - k)
}
/// LivingEntity.knockback on a mob.
pub fn knockback(m: &mut Mob, d: f64, mut e: f64, mut f: f64) {
    let d = d * (1.0 - m.a.kb_res.value());
    if d <= 0.0 { return; }
    m.impulse = true;
    while e * e + f * f < 1.0E-5f32 as f64 { e = (rand_f() - rand_f()) * 0.01; f = (rand_f() - rand_f()) * 0.01; }
    let l = (e * e + f * f).sqrt();
    let (x, z) = (e / l * d, f / l * d);
    let v = m.vel;
    m.vel = [v[0] / 2.0 - x, if m.ground { 0.4f64.min(v[1] / 2.0 + d) } else { v[1] }, v[2] / 2.0 - z];
}
/// LivingEntity.getFluidFallingAdjustedMovement for a non-sprinting mob.
fn fluid_falling(d: f64, bl: bool, v: [f64; 3]) -> [f64; 3] {
    if d == 0.0 { return v; }
    let e = if bl && (v[1] - 0.005).abs() >= 0.003 && (v[1] - d / 16.0).abs() < 0.003 { -0.003 } else { v[1] - d / 16.0 };
    [v[0], e, v[2]]
}
/// LivingEntity.tick's range checks: the old angle within 180 of the new.
fn norm_o(v: f32, mut o: f32) -> f32 { while v - o < -180.0 { o -= 360.0; } while v - o >= 180.0 { o += 360.0; } o }
/// Vec3i.compareTo order for supporting-block ties (y, then z, then x).
fn cmp_pos(a: [i32; 3], b: [i32; 3]) -> bool { (a[1], a[2], a[0]) < (b[1], b[2], b[0]) }
/// LevelReader.getLightLevelDependentMagicValue at a cell (ambient light 0 in the overworld).
pub fn light_magic_at(srv: &mut Server, p: [i32; 3]) -> f32 {
    if srv.s.blk(p[0], p[1], p[2]).is_none() { return 0.0; }
    srv.s.rt.day = srv.day;
    let f = crate::ticking::local_brightness(&mut srv.s, p) as f32 / 15.0;
    f / (4.0 - 3.0 * f)
}
impl Mob { fn dirty_fire_flag(&self) -> bool { self.own.fire_flag } }

/// Player.getAttackStrengthScale's delay: 20 / ATTACK_SPEED of the held item (base 4 plus the item's modifier).
fn attack_speed(id: &str) -> f64 {
    4.0 + match id {
        _ if id.ends_with("_sword") => -2.4,
        "wooden_axe" | "stone_axe" => -3.2, "iron_axe" => -3.1, "golden_axe" | "diamond_axe" | "netherite_axe" => -3.0,
        _ if id.ends_with("_pickaxe") => -2.8, _ if id.ends_with("_shovel") => -3.0,
        "wooden_hoe" | "golden_hoe" => -3.0, "stone_hoe" => -2.0, "iron_hoe" => -1.0, "diamond_hoe" | "netherite_hoe" => 0.0,
        "trident" => -2.9, "mace" => -3.4, _ => 0.0,
    }
}
impl Server {
    /// The TNT the level lit this step (fire, redstone): TntBlock.explode primes it.
    pub fn lit_tnt(&mut self) { for p in std::mem::take(&mut self.s.rt.tnt_lit) { self.tnt_lit(p); } }
    /// Player.attack on a mob (ServerGamePacketListenerImpl.handleInteract ATTACK): the attack strength scale, the sprint knockback, the
    /// critical hit, the sword sweep, the weapon's wear and the exhaustion; the enchantments' damage, knockback, sweeping and fire aspect
    /// (mob/enchant.rs).
    pub fn player_attack(&mut self, pi: usize, target: i32) {
        if self.vehicle(target).is_some() { return self.attack_vehicle(pi, target); }
        // an end crystal, a part of the ender dragon (mob/boss/crystal.rs, dragon.rs)
        if self.crystal_attacked(pi, target) { return; }
        // an item frame or a painting (serve/hanging.rs)
        if self.hang_attacked(pi, target) { return; }
        let target = self.dragon_part_target(target);
        // a fireball redirected (mob/fireball.rs)
        if self.deflect_ball(pi, target) { return; }
        let Some(t) = self.ents.get(target).map(|m| m.liv()) else { return };
        if !t.alive || self.players[pi].dead || self.players[pi].gm == 3 { return; }
        let held = self.players[pi].held_item().as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let mut f = (1.0 + goals::weapon_damage(&held)) as f32;
        let held_it = self.players[pi].held_item().clone();
        let tname = self.ents.get(target).map_or("", |m| m.kind.name());
        // getEnchantedDamage - f, scaled by the attack strength (mob/enchant.rs)
        let mut g = enchant::damage_bonus(held_it.as_ref(), Some(tname), false);
        let delay = (1.0 / attack_speed(&held) * 20.0) as f32;
        let h = ((self.players[pi].attack_ticker as f32 + 0.5) / delay).clamp(0.0, 1.0);
        f *= 0.2 + h * h * 0.8;
        g *= h;
        self.players[pi].attack_ticker = 0;
        let bl = h > 0.9;
        let p = &self.players[pi];
        let bl2 = p.sprint && bl;
        let crit = bl && p.fall > 0.0 && !p.ground && !p.sprint && self.bf([p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32]).fluid != 1;
        if crit { f *= 1.5; }
        let sweep = bl && !crit && !bl2 && p.ground && held.ends_with("_sword");
        let (yaw, ppos, eid) = (p.yaw as f32, p.pos, p.eid);
        let src = Src { ty: "player_attack", attacker: Some(eid), direct: Some(eid), pos: Some(ppos), direct_vel: None };
        if self.hurt_mob_id(target, f + g, src) {
            self.pet_note_player_attack(pi, target);
            let (s, c) = (mth_sin(yaw * DEG) as f64, -(mth_cos(yaw * DEG) as f64));
            // getKnockback (the knockback enchantment) + 1 when sprinting
            let k = enchant::knockback_bonus(held_it.as_ref(), false) + if bl2 { 1.0 } else { 0.0 };
            if k > 0.0 { if let Some(o) = self.ents.get_mut(target) { knockback(o, (k * 0.5) as f64, s, c); } self.players[pi].sprint = false; }
            if sweep {
                let b = t.bb();
                let q = [b[0] - 1.0, b[1] - 0.25, b[2] - 1.0, b[3] + 1.0, b[4] + 0.25, b[5] + 1.0];
                for l in self.entities_in(q, Some(target)) {
                    if l.player.is_some() || !l.alive { continue; }
                    if dist2(l.pos, ppos) >= 9.0 { continue; }
                    // 1 + sweeping ratio x f, then getEnchantedDamage x the strength
                    let lv = 1.0 + enchant::sweeping_ratio(held_it.as_ref()) * f;
                    let mm = (lv + enchant::damage_bonus(held_it.as_ref(), l.kind.map(|k| k.name()), false)) * h;
                    if let Some(o) = self.ents.get_mut(l.id) { knockback(o, 0.4f32 as f64, s, c); }
                    self.hurt_mob_id(l.id, mm, src);
                    let ft = enchant::fire_aspect_ticks(held_it.as_ref());
                    if ft > 0 { if let Some(o) = self.ents.get_mut(l.id) { if o.fire < ft { o.fire = ft; o.dirty.flags = true; } } }
                }
            }
            // Item.postHurtEnemy: swords and maces lose 1, digging tools 2
            let slot = 36 + self.players[pi].held.min(8);
            let max = self.players[pi].inv[slot].as_ref().map_or(0, |it| self.d.max_damage(&it.id));
            if let Some(it) = self.players[pi].inv[slot].as_mut() {
                if max > 0 {
                    let wear = if it.id.ends_with("_sword") || it.id == "trident" || it.id == "mace" { 1 } else if it.id.ends_with("_axe") || it.id.ends_with("_pickaxe") || it.id.ends_with("_shovel") || it.id.ends_with("_hoe") { 2 } else { 0 };
                    it.c.damage += wear;
                    if it.c.damage >= max { self.players[pi].inv[slot] = None; }
                }
            }
            // EnchantmentHelper.doPostAttackEffects: the victim's thorns (enchant_more.rs)
            self.thorns_vs_player(target, pi);
            self.exhaust(pi, 0.1);
        }
    }
}
