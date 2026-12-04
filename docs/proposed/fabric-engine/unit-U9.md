# Unit U9 of the Fabric engine: weather, lightning, enchantments, the wandering trader and bells

Unit U9 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) ports vanilla 1.21.1's weather and lightning, the data-driven
enchantments as mobs, loot and combat use them, the wandering trader and bell ringing to the Rust server (`tools/sim`). Files:
`src/weather.rs` (level side), `src/serve/mob/lightning.rs`, `enchant.rs` + `enchant_data.rs` (generated from the 1.21.1 server data),
`trader.rs`, `bell.rs`; tests in `src/serve/mob/u9_tests.rs`, `weather.rs` and `enchant.rs` (filter `u9fam`, 29 tests).

## What now matches vanilla 1.21.1

- **Weather cycle**: ServerLevelData's clear / rain / thunder times and flags, `advanceWeatherCycle` with the UniformInt delays and durations
  from Level.random (thunder first), doWeatherCycle, the 0.01 level steps, `isRaining` (> 0.2) and `isThundering` (thunder x rain > 0.9, sky
  dimensions only), the game events (`rain_level_change`, `thunder_level_change`, `start_raining` / `stop_raining`) to every player and on
  join (sendLevelInfo), the weather command (TimeArgument durations, the defaults drawn from the level's random), level.dat's weather.
- **Sky darkening** with rain and thunder (Level.updateSkyBrightness): daylight detectors, `isDay`, spawn light; Monster.isDarkEnoughToSpawn
  reads the brightness with darken 10 while thundering.
- **Climate**: per biome has_precipitation and base temperature (data/mobs-1.21.1.json), the FROZEN modifier of the frozen oceans and the
  height adjustment above y 80 with vanilla's PerlinSimplexNoise (seeds 1234 / 3456 / 2345), warmEnoughToRain, getPrecipitationAt,
  isRainingAt (canSeeSky, MOTION_BLOCKING).
- **tickChunk**: the thunder roll (nextInt(100000) while raining and thundering) hands the strike to the server (`level::Step::Thunder`)
  before the chunk's precipitation and random ticks; tickPrecipitation: ice on cold still water, snow layers up to snowAccumulationHeight,
  cauldrons filling (water 1 in 20, powder snow 1 in 10).
- **Lightning**: findLightningTargetAround (lightning rod POI on the surface within 128, else a living entity seeing the sky in the
  column box, else the surface), the skeleton trap roll (doMobSpawning, effective difficulty x 0.01, not over a rod), LightningBolt (life,
  flashes and seeds from its random, fire on normal / hard, powerLightningRod, clearCopperOnLightningStrike with the random walks, the
  strike box every tick), thunderHit (Entity's fire and 5 damage; pig -> zombified piglin with a golden sword; villager -> witch with
  finalizeSpawn CONVERSION and its POIs released; creeper powered; turtle Float.MAX_VALUE; item entities destroyed), bolts sent to
  watching players. SkeletonTrapGoal: four skeleton horsemen with helmets, persistent, invulnerable 60 ticks, equipment enchanted by
  MOB_SPAWN_EQUIPMENT, the trap horse tamed.
- **Rain effects**: fire goes out in rain (FireBlock.tick's 0.2 + age x 0.03), burning blocks are not relit and the spread skips rained-on
  cells, farmland stays moist, burning mobs are put out, undead do not catch fire in the sun while rained on, blazes / striders / endermen take water damage in rain.
- **Enchantments**: the 42 enchantments and the enchantment / item tags from the server data; selectEnchantment (cost bonus, triangle,
  available levels over primary items, weighted picks, compatible extra picks), enchantItem (books -> enchanted books with
  stored_enchantments), the providers (mob_spawn_equipment by cost with difficulty, pillager_spawn_crossbow, the raid ones, enderman loot);
  Mob.enchantSpawnedWeapon / Armor in finalizeSpawn (the families' rolls now enchant), Pillager's 1 in 300 piercing crossbow, the raid
  buffs (quick charge, sharpness); loot functions enchant_randomly and enchant_with_levels.
- **Enchantment effects**: sharpness / smite / bane / impaling damage (mob and player attacks, sweeps), power and flame on skeleton arrows,
  knockback, sweeping edge's ratio, fire aspect, the protection family and feather falling (CombatRules.getDamageAfterMagicAbsorb) for mobs
  and players (falls and environment damage too).
- **Wandering trader**: WanderingTraderSpawner (own random, 1200-tick steps, 24000 delay, chance 25 -> 75, the meeting POI, spawn position
  and space checks, the_void excluded, two trader llamas, saved delay and chance), the trader's despawn delay (48000), wander target and
  restriction, updateTrades from WANDERING_TRADER_TRADES, its modelled goals (Float, Panic 0.5, WanderToPosition, Stroll 0.35, the looks).
- **Bells**: a redstone rising edge rings (BellBlockEntity.onHit): villagers within 32 get HEARD_BELL_TIME (their ReactToBell -> HIDE),
  raiders within 48 make it resonate from tick 5 and glow 40 ticks later (GLOWING 60).

## Differences that remain

- Players do not burn (no fire ticks): lightning, fire aspect and rain do not light or put out players; MushroomCow's colour swap
  (// UNIT pets), the turtle's bowl (its death loot, // UNIT end-amphibians); arrows / experience orbs in a strike box are not hurt; in one
  strike items are hit after the living entities.
- Snow layers do not push entities up; the precipitation and lightning game events (sculk) are not emitted; copper scrape particles.
- Enchantments: thorns, respiration (helper only), depth strider, soul speed, swift sneak, unbreaking / mending rolls, punch (the arrow
  does not keep its weapon), bane's slowness, infinity, the enchanting table, anvils, grindstones. Trident channeling: tridents are not
  thrown by players here (// UNIT later).
- Wandering trader: no trading screen (TradeWithPlayerGoal, mobInteract), no UseItemGoal (invisibility / milk), no AvoidEntityGoals, no
  MoveTowardsRestrictionGoal, trader llamas spawn unleashed (// UNIT leads), LookAtPlayerGoal looks at players only; persistence is set
  instead of removeWhenFarAway.
- Bells: player clicks and projectiles do not ring; bells tick after the entity phase, not at their block entity's place.
- Not reached: villagers' raid activity (SetRaidStatus / pre-raid / raid packages stay inert) and GiveGiftToHero.

## Tests

`scripts/pc/gate.sh u9fam 12`: weather cycle draws and flips, rain start events and thunder threshold, sky darkening, biome
precipitation and height, simplex noise, copper chains, the weather command, rain events to players and on join, isRainingAt under a
roof, lightning targets (rod, entity, surface), thunderHit conversions and fire, peaceful, bolt life, rod power and copper scraping, the
skeleton trap horsemen, snow / ice / cauldrons, rain putting out fire, the enchantment table, available levels, selectEnchantment's draws
and compatibility, providers and loot functions, damage and protection effects, mob equipment enchanting, sharpness and protection in
combat, loot enchanting, trader trades, the trader spawner cycle, trader spawn and despawn, bells with villagers and raiders.
