# Audit 5: world mechanics of vanilla 1.21.1 that tools/sim (Rust) lacks

Method: Block subclasses of `net/minecraft/world/level/block` were classified by which server hooks they override (a script over the decompiled source: 161 of the
~297 files override at least one of tick / randomTick / neighborChanged / entityInside / stepOn / fallOn / onProjectileHit / use* / triggerEvent / getTicker /
onPlace / onRemove / analog signal); block entities with tickers, the `world/entity` tree and the level systems were read from the same source, and each item was
checked against `tools/sim/src/{sim,fluid,redstone,mobs}.rs` and `serve/*.rs` by grep and by reading the dispatch code (`redstone::tick_block`, `neighbor_changed`,
`update_shape`, `on_place`, `on_remove`; `Server::tick`; `Sim::advance`). Rust status "exact" for redstone and fluids is the claim of the file headers, not re-verified here.

What `serve` runs each tick today: `Sim::advance` (redstone scheduled ticks and block events, falling-block lists, fluids + item entities, then the RL mob step, which is
switched off in serve: `hostile_scale = 0`, `spawn_animals` is never called), the day counter, furnaces, item tracking/pickup, player food/health/fall damage.
Nothing else ticks. There is no random-tick code at all (`randomTickSpeed` is only a stored game rule), no light, no biomes, no weather state, no loot tables (a broken
block yields its first table drop), no entity other than the item entity and the players, no other dimension. The RNG is xorshift, not `java.util.Random`.

Port sizes are rough Rust lines for the logic alone (dense style, about 0.35-0.5 x the vanilla Java lines), counted once: shared infrastructure is in family A and is
NOT repeated in the rows that need it. Relevance: how much a technical contraption (farms, flying machines, item sorters, mob farms) depends on it.

Status legend: exact / approximate (where) / missing. Lines "0" = already present.

## A. Shared infrastructure (prerequisites of most other families)

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Random-tick engine: per loaded chunk section 3 random positions x `randomTickSpeed`, calls Block.randomTick / FluidState.randomTick; ticking-chunk set | ServerLevel.tickChunk, LevelChunk, LevelChunkSection | missing (only a gamerule string, serve/mod.rs:109) | high | 250 |
| Entity framework: Entity base, `move()` with block + entity collision, pushing, EntitySelector/getEntities queries, entity sections, tracking packets for non-item types, hooks entityInside / stepOn / fallOn / onGround | Entity, EntityType, ServerEntity, PersistentEntitySectionManager, BlockCollisions | approximate (item entities only, fluid.rs + serve/entities.rs; players are packet-driven) | high | 1400 |
| Light engine: block light and sky light propagation, light at a position for spawning, growth, melting, daylight detector | LevelLightEngine, BlockLightEngine, SkyLightEngine (2298 Java lines) | missing (`sees_sky` column scan in serve/world.rs, `sky_blocked` in sim.rs only) | high | 700 |
| Heightmaps (MOTION_BLOCKING, WORLD_SURFACE, OCEAN_FLOOR) | Heightmap | approximate (column scans) | medium | 120 |
| Biomes from the region files: temperature, downfall, precipitation type, spawn lists, spawn costs | Biome, BiomeSource, MobSpawnSettings | missing (anvil.rs reads blocks only) | high | 350 |
| Loot tables: block drops by state/tool/fortune/silk touch, crop and leaf drops, mob drops with looting, fishing, chest loot | LootTable, LootPool, LootItemCondition/Function (data gen too) | approximate (`drops.first()` of the per-block table in data.rs, no chances) | high | 900 |
| Java-compatible RNG (`java.util.Random`, LegacyRandomSource, positional randoms; slime chunks need it) | RandomSource, WorldgenRandom | missing (xorshift) | low | 120 |
| Chunk loading semantics: loaded / ticking / entity-ticking chunks, simulation distance, spawn chunks, forceload; farms run only while loaded | ChunkMap, DistanceManager, ChunkLevel | approximate (the tile holds a fixed radius of chunks, all active) | high | 200 |
| Game events and vibrations (sculk sensors, warden, allay, observer-free detection) | GameEventDispatcher, VibrationSystem | missing | medium | 350 |
| Scheduled block ticks, block events, neighbour updater, update order | LevelTicks, BlockEventData, CollectingNeighborUpdater | exact (redstone.rs, used for redstone only) | high | 0 |
| ServerLevel.tick phase order (weather, time, chunk ticks, block ticks, fluid ticks, raids, block events, entities, block entities) | ServerLevel.tick | approximate (redstone::run then fluid::run, own order) | medium | 80 |
| Game rules wired to behaviour (doMobSpawning, mobGriefing, doFireTick, randomTickSpeed, doTileDrops ...) | GameRules | approximate (stored and echoed; few rules read) | medium | 40 |
| Local difficulty, inhabited time | DifficultyInstance | approximate (global difficulty only) | low | 80 |
| Non-Items block-entity state (hopper cooldown, spawner delay, beehive occupants, brewing time) saved and shown by `data get` | BlockEntity.saveAdditional | approximate (Items only) | low | 150 |

## B. Redstone and logic blocks

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Wire, torch, wall torch, repeater, comparator (container reading), observer, redstone block, lamp, lever, buttons, note block state | RedStoneWireBlock, RedstoneTorchBlock, DiodeBlock, ObserverBlock, ButtonBlock, LeverBlock, NoteBlock ... | exact (redstone.rs header) | high | 0 |
| Piston, sticky piston, moving piston, head, pushing/destroying | PistonBaseBlock, PistonStructureResolver, PistonMovingBlockEntity | exact except two gaps below (redstone.rs) | high | 0 |
| Slime and honey block sticking in the piston structure | PistonStructureResolver (sticky branch), SlimeBlock, HoneyBlock | missing ("no slime or honey", redstone.rs:591) | high | 120 |
| Entities moved by pistons (items, mobs, players; slime launches) | PistonMovingBlockEntity.moveCollidedEntities/moveStuckEntities | missing (needs entity framework) | high | 220 |
| Comparator readings beyond containers: item frame, cake, composter, jukebox, lectern, cauldron, command block, beehive, respawn anchor, end portal frame, chiseled bookshelf, crafter, decorated pot, scaffold-free blocks | each block's getAnalogOutputSignal | approximate (`analog()` lists containers only, redstone.rs:145) | high | 160 |
| Dispenser behaviours (about 40: armor, boats, TNT, fire charge, shears, bone meal, spawn eggs, arrows, potions, flint, glass bottle, minecart, honeycomb ...) | DispenseItemBehavior | approximate (drop, bucket fill/empty only, serve/entities.rs `dispense`) | high | 450 |
| Pressure plates (stone/wood/weighted/light) | BasePressurePlateBlock, PressurePlateBlock, WeightedPressurePlateBlock | missing | high | 120 |
| Tripwire and hook | TripWireBlock, TripWireHookBlock | missing | medium | 200 |
| Doors, trapdoors, fence gates opened by redstone / neighbour updates (right-click toggle exists) | DoorBlock, TrapDoorBlock, FenceGateBlock | approximate (player toggle in serve/place.rs only) | high | 220 |
| Rails: shapes, powered, activator, detector rail | BaseRailBlock, RailState, PoweredRailBlock, DetectorRailBlock | missing (blocks exist as passive states) | medium | 450 |
| Target block, lightning rod | TargetBlock, LightningRodBlock | missing | medium | 110 |
| Daylight detector (needs light, time, weather) | DaylightDetectorBlock + BE | missing | medium | 80 |
| Crafter | CrafterBlock, CrafterBlockEntity | missing | medium | 220 |
| Copper bulb, weathering copper bulb | CopperBulbBlock | missing | low | 50 |
| Command blocks (commands.rs exists) | CommandBlock, BaseCommandBlock | missing (no block tick/chain) | low | 250 |
| Bell, lectern, jukebox, respawn anchor, note block instrument/trigger events | BellBlock, LecternBlock, JukeboxBlock, RespawnAnchorBlock, NoteBlock.triggerEvent | missing (note block powered state only) | low | 330 |
| Hopper locking by power (`enabled`) | HopperBlock.checkPoweredState | exact | high | 0 |

## C. Containers and block entities with server logic

(Vanilla block entities with a server ticker: Conduit, BrewingStand, Crafter, SculkCatalyst, AbstractFurnace, Beacon, Beehive, Bell, Sign, Spawner, Jukebox,
ShulkerBox, plus Hopper, Campfire, Chest/EnderChest openers, DaylightDetector, SculkSensor, Vault, TrialSpawner via their blocks.)

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Hopper transfer: suck from the container above and from item entities above, eject into the container in front, 8-tick cooldown, sided slots, double chests, minecart hopper | HopperBlockEntity (suckInItems, ejectItems, tryMoveItems, addItem, entityInside), WorldlyContainer sides of furnace/brewing stand/shulker/composter | missing (block state, lock, menu, comparator signal exist; no ticker) | high | 340 |
| Furnace, blast furnace, smoker: burn, cook, fuel remainders, XP, recipes | AbstractFurnaceBlockEntity, recipe registry | approximate (tick_furnaces in serve/craft.rs; 20 hand-listed recipes in `smelt_result`, no XP, no hopper side rules) | high | 200 |
| Chest, trapped chest, barrel, shulker box: menu, double chest, lid/open counter (trapped chest signal), shulker open animation, shulker-in-shulker rule | ChestBlockEntity, ContainerOpenersCounter, ShulkerBoxBlockEntity | approximate (menus and double chest yes; opener counter / trapped chest power missing) | medium | 90 |
| Dropper, dispenser block entity | DispenserBlockEntity | approximate (see B) | high | 0 |
| Brewing stand: brew time, potion recipes, fuel | BrewingStandBlockEntity, PotionBrewing | missing | low | 300 |
| Composter: fill chances, bone meal output, comparator | ComposterBlock | missing | medium | 240 |
| Beehive / bee nest: occupants, honey level, harvest, comparator | BeehiveBlock, BeehiveBlockEntity (bee AI in J) | missing | medium | 350 |
| Mob spawner: delay, player range, light, local count, spawn data | BaseSpawner, SpawnerBlockEntity | missing (needs mobs) | high | 150 |
| Trial spawner, vault | TrialSpawnerBlockEntity, VaultBlockEntity | missing | low | 700 |
| Beacon: pyramid scan, effects | BeaconBlockEntity | missing | low | 160 |
| Conduit | ConduitBlockEntity | missing | low | 120 |
| Jukebox, lectern, chiseled bookshelf, decorated pot, brushable blocks, sign editing/wax, banner, skull | respective BEs | missing | low | 400 |
| Campfire (cooking, smoke, fire damage) | CampfireBlock, CampfireBlockEntity | missing (lighting by flint and steel only) | low | 150 |
| Cauldrons: fill from rain/dripstone, bottle/dye/wash interactions, powder snow, lava | AbstractCauldronBlock, LayeredCauldronBlock, CauldronInteraction | missing | medium | 200 |
| Menus without a ticker: enchanting table, anvil (repair/rename, damage), grindstone, stonecutter, loom, cartography, smithing | AbstractContainerMenu subclasses | missing (containers.rs has chest/hopper/furnace/dispenser/shulker/inventory) | low | 600 |
| End gateway, command block entity, structure/jigsaw blocks | respective | missing | low | 330 |

## D. Gravity, fire, explosions

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Falling blocks as entities: sand, gravel, concrete powder (turns to concrete in water), anvils (damage), dragon egg, scaffolding, pointed dripstone; trigger by neighbour change, piston, water, TNT; landing, drops, breaking on non-solid, `FallingBlockEntity.tick` | FallingBlock, FallingBlockEntity, ConcretePowderBlock, AnvilBlock | approximate (sim.rs `lifting`/`falling` lists, only when a player digs the cell below; no entity, no piston/water/redstone trigger) | high | 260 |
| Fire: spread, burn-out, age, flammability table, soul fire, rain extinguishing, lava ignition (`doFireTick`) | FireBlock, BaseFireBlock, SoulFireBlock | approximate (placement with flint and steel and portal ignition, serve/place.rs; the fire block never ticks) | high | 330 |
| Lava random fire spread; lava and fire | LavaFluid.randomTick | missing (fluid.rs header says so) | low | 40 |
| TNT block and primed TNT (fuse, gravity, push, chain, water) | TntBlock, PrimedTnt | missing | high | 130 |
| Explosions: ray casting, block resistance, drops with loot, entity damage by exposure, knockback, fire, `wasExploded` | ServerExplosion, Explosion, ExplosionDamageCalculator | missing in serve (mobs.rs has only a creeper falloff for the RL body) | high | 380 |
| Sponge and wet sponge | SpongeBlock, WetSpongeBlock | missing | low | 80 |
| Bubble columns (soul sand / magma, items and entities carried), magma damage | BubbleColumnBlock, SoulSandBlock, MagmaBlock | missing (fluid.rs treats a bubble column as a water source) | medium | 150 |
| Frosted ice (Frost Walker), snow layer placement rules | FrostedIceBlock, SnowLayerBlock | missing | low | 90 |

## E. Growth and random-tick blocks (all need the random-tick engine, light, biomes)

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Crops: wheat, carrots, potatoes, beetroot, nether wart, pitcher, torchflower, sweet berry bush, cocoa; growth speed by farmland and neighbours, light, bone meal | CropBlock, BeetrootBlock, NetherWartBlock, PitcherCropBlock, TorchflowerCropBlock, SweetBerryBushBlock, CocoaBlock | missing | high | 380 |
| Stems and fruits: pumpkin, melon, attached stems | StemBlock, AttachedStemBlock | missing | high | 110 |
| Farmland: moisture from water within 4 blocks / rain, drying, trampling by fall, turns to dirt | FarmBlock | missing | high | 90 |
| Tree growth (all species, huge, mangrove, cherry, azalea, huge mushrooms, chorus) with placers and block updates | SaplingBlock, TreeGrower, TreeFeature, trunk/foliage placers, HugeMushroomFeature | missing | high | 1600 |
| Leaves: distance, persistent, decay with random drops | LeavesBlock (+ loot) | missing | high | 90 |
| Sugar cane, cactus (entity damage, breaks on adjacent), bamboo and sapling, kelp, twisting/weeping vines, cave vines | SugarCaneBlock, CactusBlock, BambooStalkBlock, KelpBlock, GrowingPlantHeadBlock ... | missing (only support popping in sim.rs) | high | 350 |
| Vines, glow lichen, multiface spread | VineBlock, MultifaceBlock, GlowLichenBlock | approximate (sim.rs vine support only; no spread) | low | 200 |
| Chorus plant and flower | ChorusFlowerBlock, ChorusPlantBlock | missing | low | 150 |
| Big dripleaf, small dripleaf, lily pad break | BigDripleafBlock, WaterlilyBlock | missing | low | 100 |
| Spread: grass, mycelium, nylium, snowy dirt, mushrooms, mushroom spread | SpreadingSnowyDirtBlock, NyliumBlock, MushroomBlock | missing | medium | 220 |
| Snow, ice, weather freezing, snow layers melting by light | SnowLayerBlock, IceBlock, ServerLevel.tickPrecipitation | missing | medium | 220 |
| Bone meal (crops, saplings, grass, moss, azalea, kelp, sea pickles, nether fungi, mushrooms) | BonemealableBlock | missing | medium | 200 |
| Pointed dripstone: growth, drip, falling stalactite, cauldron fill, damage | PointedDripstoneBlock | missing | medium | 280 |
| Sculk: spreader, catalyst, vein, shrieker, sensor | SculkSpreader, SculkBlock, SculkVeinBlock, SculkCatalystBlock, SculkSensorBlock | missing | low | 500 |
| Budding amethyst, weathering copper chain, redstone ore lit, dragon egg teleport | BuddingAmethystBlock, WeatheringCopper, RedStoneOreBlock, DragonEggBlock | missing | low | 180 |
| Turtle egg, frogspawn, sniffer egg | TurtleEggBlock, FrogspawnBlock, SnifferEggBlock | missing | low | 150 |
| Nether portal random tick (zombified piglin spawn), portal frame break | NetherPortalBlock | missing | low | 60 |

## F. Entity-contact block behaviour

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Fall damage multipliers (hay 0.2, bed 0.5, slime), powder snow / web / water / ladder / scaffold reset | Block.fallOn, HayBlock, BedBlock | exact for the player (serve/mod.rs:243-260) | medium | 0 |
| Slime bounce, honey slow and slide, soul sand slow (entities, not the client player) | SlimeBlock, HoneyBlock, SoulSandBlock | missing | medium | 80 |
| Cactus, sweet berry, wither rose, campfire, magma, fire, powder snow freezing, web contact damage/slow on entities | respective entityInside / stepOn | missing | medium | 120 |
| Entities carried by bubble columns, pushed by flowing water, conveyor by item/entity pushing | BubbleColumnBlock, FlowingFluid.getFlow, Entity.updateFluidHeightAndDoFluidPushing | missing (item entities are not pushed by water: fluid.rs header) | high | 120 |
| Projectile hits on blocks (target, bell, candle, chorus, amethyst, dripleaf, tnt ignite) | Block.onProjectileHit | missing (needs projectiles) | medium | 60 |
| Trampling: farmland, turtle egg, frogspawn, sculk sensor / shrieker | fallOn / stepOn | missing | medium | 60 |
| Scaffolding distance and decay | ScaffoldingBlock | approximate (sim.rs movement only) | low | 100 |

## G. Portals and dimensions

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Nether portal ignition and frame check | BaseFireBlock.onPlace, PortalShape | exact (serve/place.rs portal_shape) | medium | 0 |
| Portal travel: entityInside, cooldown, coordinate scaling, PortalForcer, POI portal search, break on frame loss | NetherPortalBlock, PortalProcessor, PortalForcer | missing | medium | 450 |
| Other dimensions (Nether, End world loading, dimension-specific ticks, ceiling, ambient) | ServerLevel per dimension | missing (single overworld tile) | medium | 300 |
| End portal, end gateway, end crystals, dragon fight | EndPortalBlock, TheEndGatewayBlockEntity, EndCrystal, EnderDragon + 14 phases | missing | low | 2200 |

## H. Non-mob entities

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Item entity: physics, merge, despawn, pickup, lava, buoyancy | ItemEntity | exact-ish (fluid.rs, serve/entities.rs) | high | 0 |
| Item entity gaps: pushed by flowing water, pushed out of blocks, explosion/cactus/fire damage, minecart and hopper pickup, portal travel, dropped by dispenser in streams | ItemEntity, Entity.updateFluidHeightAndDoFluidPushing | missing (header: "not pushed by flowing water nor out of blocks") | high | 140 |
| Experience orbs: spawn, merge, follow, value tables, mending | ExperienceOrb | missing | medium | 200 |
| Projectile framework: hit detection, deflection, owner, gravity/drag; arrows, tridents | Projectile, AbstractArrow, ProjectileUtil | missing | high | 500 |
| Ender pearl (stasis chambers, teleport damage) | ThrownEnderpearl | missing | medium | 100 |
| Wind charge (blocks interaction, knockback) | WindCharge, BreezeWindCharge | missing | medium | 120 |
| Snowball, egg, potion, XP bottle, fireballs, wither skull, firework rocket, fishing hook, shulker bullet, llama spit, evoker fangs, eye of ender | ThrowableProjectile subclasses, AbstractHurtingProjectile, FireworkRocketEntity, FishingHook | missing | low | 900 |
| Boats and chest boats (water elevators, item transport) | Boat, ChestBoat | missing | medium | 450 |
| Minecarts: rail physics, chest/hopper/furnace/TNT/spawner/command minecarts | AbstractMinecart, Minecart*, rails (B) | missing | medium | 1000 |
| Item frames and glow frames (sorter filters, rotation signal, comparator), armor stands, paintings, leash knots | ItemFrame, ArmorStand, Painting, LeashFenceKnotEntity | missing | high | 450 |
| Lightning bolt (fire, charging, rod, conversions, copper) | LightningBolt | missing | low | 120 |
| Area effect cloud, marker, interaction, displays | AreaEffectCloud, Marker, Interaction, Display | missing | low | 150 |
| Primed TNT, falling block entity | see D | missing | high | counted in D |

## I. Living-entity systems (apply to players and mobs)

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Damage pipeline: sources, invulnerability frames, armor and enchantment reduction, knockback, death, drops | LivingEntity.hurt/actuallyHurt, DamageSources, CombatRules | approximate (player fall damage only; `Server::hurt`; mobs.rs numbers are RL's) | high | 500 |
| Environmental damage: lava, fire, drowning, suffocation, cactus, void, freezing, magma, lightning | Entity.baseTick, LivingEntity.baseTick | approximate (RL body only; serve: fall) | medium | 250 |
| Status effects and attributes | MobEffect(s), AttributeMap (1305 Java lines) | missing in serve (`eff` in sim.rs is the RL body's) | medium | 450 |
| Equipment, enchantment effects on combat, durability | EnchantmentHelper | approximate (inventory exists; no effects) | low | 300 |
| Player attack and kill credit (cooldown, crit, sweep, looting) | Player.attack | missing | medium | 200 |

## J. Mobs, grouped by AI family

Prerequisite for every row: the mob framework (first row). `mobs.rs` is an RL approximation (4 hostile kinds with fitted spawn rates, not vanilla); in serve it is off.

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Mob framework: LivingEntity/Mob/PathfinderMob, attributes, goal selector, move/look/jump/flying controls, ground/water/climb/flying navigation and A* pathfinder, sensing, targeting, sight/hearing | Mob, PathfinderMob, ai/goal (5130 Java lines), ai/navigation, ai/control, ai/sensing, ai/targeting, pathfinder | missing | high | 4000 |
| Brain framework (memories, sensors, activities, schedules, behaviours) used by villager, piglin, allay, frog, camel, goat, sniffer, warden, hoglin, axolotl, armadillo, breeze | Brain, ai/behavior (7589), memory, sensing | missing | high | 2000 |
| Natural spawning: spawn cycle, mob caps per category and per player, clusters, SpawnPlacements, biome spawn lists, light and surface checks, structure-bound spawns (fortress, monument, hut, outpost), slime chunks; despawn (distance 32/128, persistence) | NaturalSpawner, LocalMobCapCalculator, SpawnPlacements, MobSpawnSettings, StructureManager spawn overrides | approximate (mobs.rs: fitted rates, fixed cap 10, no light, no biomes; off in serve) | high | 800 |
| Zombie family: zombie, husk, drowned, zombie villager (cure), zombified piglin, giant, zombie horse; babies, reinforcements, door breaking, burn in sun, conversions | Zombie and 6 subclasses | approximate (a chase-and-melee zombie in mobs.rs) | high | 900 |
| Skeleton family: skeleton, stray, wither skeleton, bogged, trap skeleton horse; bow AI | AbstractSkeleton and subclasses | approximate (a bow skeleton in mobs.rs, no arrows entity) | high | 500 |
| Creeper (fuse, charged, cat fear) | Creeper | approximate (mobs.rs fuse and falloff) | high | 200 |
| Spider, cave spider, jockeys | Spider, CaveSpider | approximate (mobs.rs spider) | medium | 250 |
| Enderman and endermite (teleport, pick up blocks, gaze anger, farms) | EnderMan, Endermite | missing | high | 500 |
| Slime and magma cube (split, size, slime chunks) | Slime, MagmaCube | missing | high | 300 |
| Nether mobs: blaze, ghast, piglin (barter, admiring), brute, hoglin, zoglin, strider, wither skeleton | Blaze, Ghast, Piglin, PiglinAi, Hoglin, Strider ... | missing | high | 1750 |
| Illagers and raids: pillager, vindicator, evoker, illusioner, ravager, vex, witch, patrols, raid logic, bad omen | AbstractIllager subclasses, Raid, Raids, PatrollingMonster | missing | medium | 1700 |
| Aquatic hostiles: guardian, elder guardian (monument farms), drowned | Guardian, ElderGuardian | missing | medium | 300 |
| Phantom (insomnia spawner), silverfish (infest blocks), shulker (duplication), breeze, warden (anger, vibration, sonic boom), wither boss, ender dragon | Phantom, Silverfish, Shulker, Breeze, Warden, WitherBoss, EnderDragon | missing | medium | 5400 |
| Livestock: cow, mooshroom, pig, sheep (wool, regrow, dye), chicken (eggs), rabbit; breeding (love, breed, baby growth), lead, saddles | Animal, AgeableMob, Cow, Pig, Sheep, Chicken, Rabbit, BreedGoal | approximate (4 passive names with hp only in sim.rs, RL only) | high | 1200 |
| Other land animals: horse family, llama, camel, goat (ram), fox, wolf, cat, ocelot, panda, polar bear, parrot, turtle, sniffer, armadillo, frog and tadpole, axolotl, bee, allay, bat | respective classes + Ai | missing | low | 5000 |
| Water animals: squid, glow squid, dolphin, cod, salmon, pufferfish, tropical fish | WaterAnimal, AbstractFish, Squid | missing | medium | 700 |
| Villagers and traders: brain, schedule, POI jobsites and beds, trades and restock, gossip, breeding, curing, golem spawn (iron farms), wandering trader spawner | Villager, VillagerAi (Brain), PoiManager, PoiTypes, VillagerTrades, GossipContainer, WanderingTraderSpawner, CatSpawner | missing | high | 2800 |
| Iron golem, snow golem | IronGolem, SnowGolem | missing | high | 400 |

## K. Level systems

| mechanic | vanilla classes | Rust status | relevance | lines |
|---|---|---|---|---|
| Weather: rain / thunder timers, precipitation state, thunder lightning strikes, `/weather`, sleeping resets | ServerLevel.advanceWeatherCycle, tickChunk lightning | missing (command prints a message only, serve/commands.rs:115) | medium | 150 |
| Day cycle and skip-night sleep (all players sleeping) | ServerLevel.tick sleeping | approximate (day counter, bed use; no skip-night rule verified) | medium | 60 |
| Villages and POI index (jobsites, beds, bells, portals; village detection) | PoiManager, PoiSection | missing | high | 300 |
| Raids | Raids, Raid | counted in J | medium | 0 |
| Structure data: structure starts and bounding boxes (spawn overrides, villages, fortresses) | StructureStart, StructureManager | missing | medium | 200 |
| World border | WorldBorder | missing | low | 80 |

## Totals per family (Rust lines to port; rows: exact / approximate / missing; lines in high-relevance rows)

| family | rows | exact | approximate | missing | lines total | of which high relevance |
|---|---|---|---|---|---|---|
| A Shared infrastructure (prerequisites of most other families) | 14 | 1 | 8 | 5 | 4740 | 3800 |
| B Redstone and logic blocks | 17 | 3 | 3 | 11 | 2980 | 1290 |
| C Containers and block entities with server logic | 16 | 0 | 3 | 13 | 4330 | 690 |
| D Gravity, fire, explosions | 8 | 0 | 2 | 6 | 1460 | 1100 |
| E Growth and random-tick blocks (all need the random-tick engine, light, biomes) | 17 | 0 | 1 | 16 | 4880 | 2620 |
| F Entity-contact block behaviour | 7 | 1 | 1 | 5 | 540 | 120 |
| G Portals and dimensions | 4 | 1 | 0 | 3 | 2950 | 0 |
| H Non-mob entities | 13 | 1 | 0 | 12 | 4130 | 1090 |
| I Living-entity systems (apply to players and mobs) | 5 | 0 | 3 | 2 | 1700 | 500 |
| J Mobs, grouped by AI family | 18 | 0 | 6 | 12 | 28700 | 15350 |
| K Level systems | 6 | 1 | 1 | 4 | 790 | 300 |
| **all** | 125 | 8 | 28 | 89 | **57200** | **26860** |

Notes on the totals: family A is shared and must come first (random ticks, entity framework, light, biomes, loot, chunk loading: about 4,500 lines). J (mobs) is
about 60 % of the sum and is a long tail: the high-relevance core for farms is the mob framework, natural spawning, zombie/skeleton/creeper/spider/enderman/slime,
livestock with breeding, villagers and golems. Counts are order-of-magnitude (+-40 %); "exact" rows were taken from the Rust file headers and not re-verified.

Suggested order for technical contraptions: A (random ticks, entity framework, light, loot) -> C hopper -> D falling blocks, fire, TNT + explosions -> H item-water push, item
frames, projectiles -> B pressure plates, doors, sticky pistons with entities, rails -> E crops, farmland, trees, cane, cactus, kelp, leaves -> J spawning and the mob families.
