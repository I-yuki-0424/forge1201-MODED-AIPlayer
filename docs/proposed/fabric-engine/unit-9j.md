# Unit 9j: loot tables, biome zoom, structure spawn lists, entities from region files (TASK-20261203-089)

Unit 9j of the Rust server (`tools/sim`) replaces the approximate drops with vanilla 1.21.1's data-driven loot tables on their own random
sequences, reads biomes through BiomeManager's zoom, gives the spawner the structures' spawn lists, and loads the entities saved in a world.

## What now matches vanilla

- **Random sources** (`src/rsupport.rs`): RandomSupport (mixStafford13, upgradeSeedTo128bit(Unmixed), seedFromHashOf with MD5),
  Xoroshiro128PlusPlus / XoroshiroRandomSource (nextInt with its bounded draw, nextFloat, nextDouble, fork), RandomSequence, BiomeManager.obfuscateSeed
  (SHA-256 of the seed, Guava's little-endian asLong), LinearCongruentialGenerator; MD5, SHA-256 and the gzip reader of NbtIo.readCompressed, std only.
- **Loot engine** (`src/serve/loot.rs`): every block and entity table from the server jar (`tools/sim/gen_loot.py` -> `data/loot-1.21.1.json`, with
  the tags the tables name and Blocks' `dropsLike`). LootTable.getRandomItems on the table's RandomSequence (RandomSequences: world seed, salt,
  the two include flags, the MD5 of the id; streams loaded from `data/random_sequences.dat`), createStackSplitter; LootPool (conditions, rolls + bonus
  rolls x luck, weights with quality, one entry = no draw, else nextInt(total)); entries item, loot_table, alternatives, sequence, group, tag (with and
  without expand), empty, dynamic; the functions set_count, apply_bonus (ore_drops, binomial_with_bonus_count, uniform_bonus_count),
  explosion_decay, limit_count, enchanted_count_increase, furnace_smelt, set_damage, copy_components / copy_name (custom name, container),
  copy_state, set_potion, each with its own conditions in the decorate order (entry, pool, table); the conditions survives_explosion, match_tool
  (items, tags, count, the enchantments sub-predicate), table_bonus, random_chance, random_chance_with_enchanted_bonus, killed_by_player,
  block_state_property, inverted, any_of, all_of, entity_properties (type and tags, on fire, main hand), damage_source_properties, location_check.
- **Where the tables are used**: a player's block breaking (ServerPlayerGameMode.destroyBlock: container contents, then what broke with the block,
  then the table with the tool as before mining; the harvest rule still gates it; creative unchanged), explosions (onExplosionHit: empty tool, block
  entity, direct source, the radius under DESTROY_WITH_DECAY, addOrAppendStack up to 16; a shulker box keeps its contents), `loot ... mine`
  (LootCommand: no harvest check), mob deaths (dropFromLootTable: a sheep's coloured table with the nested entities/sheep, attacker / direct
  attacker / LAST_DAMAGE_PLAYER / damage type). Mob.dropCustomDeathLoot gets Looting's equipment_drops (+0.01 per level for a player).
- **BiomeManager.getBiome** (`src/serve/structs.rs`): once the world seed is known (level.dat's WorldGenSettings.seed, or the `spawn` request's
  numeric seed), every Biomes.at read (spawning, villager types) is the seed-fuzzed corner choice, then ChunkAccess.getNoiseBiome with the quart
  y clamped.
- **Structure spawn lists**: the chunks' `structures.starts` (pieces' BB, the start box inflated by 12 for terrain-adapting structures) and
  `References` are read with the chunks; NaturalSpawner.mobsAt (isInNetherFortressBounds, ChunkGenerator.getMobsAt with the spawn_overrides of
  swamp hut, monument, fortress, outpost, ancient city, trial chambers, by piece or whole box) and canSpawnMobAt for every try of a pack. The lists
  name all types; only types with a `Kind` spawn, so witches, guardians, blazes, pillagers ... appear once their unit adds the kind.
- **Entities from region files** (`src/serve/saved.rs`): `entities/r.X.Z.mca` of the loaded area, for the modelled types: Pos, Motion (over 10
  zeroed), Rotation, FallDistance, Fire, Air, OnGround, UUID, Health, HurtTime, DeathTime, CanPickUpLoot, PersistenceRequired, Hand/ArmorItems and
  drop chances, LeftHanded, Age; sheep colour / sheared, zombie baby / doors / water time, creeper powered / ignited, chicken egg time, golem
  player-created / anger, villager data, xp, food, gossips, offers, inventory, restock fields.

## Differences that remain

- enchant_randomly, enchant_with_levels, set_components: no block or entity table uses them; the enchanting tables are not ported.
- Blocks broken as a consequence of a mined block (supports, vines) still drop the simulator's single item, not their table.
- Luck is 0 (players' luck attribute); type_specific entity predicates (slime size, raider captain) are false; mobs keep no custom name;
  saved attributes, effects, brain memories, leashes and passengers (unit 9k) are not read; the saved Mob loot table seed is not read.
- Structure starts in chunks outside the loaded area are unknown; several structures referenced in one chunk are tried in NBT order, not
  HashMap order. Random sequences are not saved back.

## Tests (filter `loot9j`, 20 tests)

`rsupport::tests` (MD5 / SHA-256 vectors, Xoroshiro128++ and the seed mix, RandomSequence), `serve::loot::tests` (stone and silk touch,
ore_drops with Fortune III draw by draw, leaves with shears and chances, survives_explosion draw, entity tables incl. looting and killed_by_player,
creeper disc by a skeleton, sequences and the shulker copy), `serve::loot::scenario` (mining 20 gravel on the world's sequence, harvest gating,
a red sheep's death, mobsAt through the server, a saved world's files, Looting's equipment chance), `serve::structs::tests` (swamp hut, fortress,
outpost box; biome zoom), `serve::saved::tests` (sheep and villager from NBT, the world seed). Gate: `scripts/pc/gate.sh loot9j 8`.
