# Differential test: the Rust server (tools/sim) against the real Fabric 1.21.1 server (unit DT1)

> **State 2026-12-06 (main c5c007d6):** 361 scenarios (62 of the first catalogue + 2 saving, 117 blocks `n1_`, 93 entities and player actions `n2_`, 59 player movement `n3_`, 28 hanging entities `n4_`); 359 identical in STRICT mode. The two in `tools/sim/dt/KNOWN_DIFF.txt` (n3_dt13_mvs0, n3_dt13_swim) differ only in the food exhaustion of the first move packet after a join with the eyes under water. The per-unit sections below were written as the work went: where an earlier section names a scenario as differing, the later units (DT9, DT10, DT12, DT14: see their pages) closed it. What the catalogue cannot express yet (item components in a step, a held `use`) and everything else still open is in `docs/proposed/REMAINING-WORK-20261206.md`.

The differential test runs one scenario file on the real Fabric 1.21.1 server and on the Rust server (tools/sim), dumps the same box after
every step on both, and lists every difference; this page says how to run it, what it found, what was fixed and what is left.

## How to run it

```bash
scripts/dt/run.sh --all                     # every scenario in tools/sim/dt/*.json (62); about 2 min real side + a PC build
scripts/dt/run.sh rs_dust_line pl_tripwire  # some (NAME = tools/sim/dt/NAME.json, or a path)
REAL_DIR=/mnt/data/forgeaip-play/dt/real-<time> scripts/dt/run.sh --all   # reuse a real run, rerun only the Rust side
RUST_FILE=/mnt/data/forgeaip-play/dt/rust-<time>.jsonl scripts/dt/run.sh X  # reuse a Rust run
python3 scripts/dt/catalogue.py tools/sim/dt  # rewrite the catalogue from its source (edit the scenarios there)
DT_TRACE=id,id|all scripts/dt/run.sh X            # both sides write every Level.random draw with its callers (real: <id>.trace next to the dumps; Rust: stderr); unit-DT4.md
DT_JAVA_OPTS=-Ddt.navtrace=true scripts/dt/run.sh X  # the real side logs mobs' paths ("dt-nav") and MoveControl inputs ("dt-move") in server.log
STRICT=1 scripts/dt/check.sh $(cd tools/sim/dt && ls *.json | sed 's/\.json$//')  # strict: NBT keys one side alone writes count too (unit SV2)
```

- Real side: `tools/dt-mod` (Fabric mod, built by `tools/dt-mod/build.sh` in a JDK 21 container, Gradle cache in the volume
  `forgeaip-gradle`) on a throwaway docker server with no network (flat world: stone y -64..-1, plains, seed 1), only Fabric API and the
  mod. `-Ddt.request=FILE` makes it run the scenarios one after another at END_SERVER_TICK and stop the server.
- Rust side: `forgeaip-sim dt FILE...` (tools/sim/src/serve/dt.rs), built and run on the owner's PC through `scripts/pc/rust.sh`.
- Output: `/mnt/data/forgeaip-play/dt/real-<time>/<id>.json`, `rust-<time>.jsonl`, `report-<time>.json` (every difference: scenario,
  step, kind block|be|be_missing|tick|fluid_tick|entity|entity_missing|nbt_only_*, position or `type#rank`, NBT path, real value, Rust value),
  and a summary table on stdout (`scripts/dt/compare.py`).

### Scenario format

`{"id", "doc", "box": [x0,y0,z0,x1,y1,z1], "seed" (default 1), "rules": {gamerule: value}, "setup": [commands], "steps": [...]}`; a step
is `{"run": [commands]}`, `{"ticks": N}`, or a player action `{"use_on"|"use"|"break": {item, count, pos, face, hit, player, yaw, pitch,
sneak}}` (a Fabric FakePlayer on the real side, a player `dt` that joins for the action on the Rust side; neither is in the level
otherwise). Each command runs as its own request on the Rust side, so its drops and comparator readings happen before the next one.

### What one dump holds

Inside the box: every non-air block state (properties sorted), every block entity's saved NBT (ChunkSerializer.write on the real side,
the Rust chunk tag; a block entity the Rust server keeps no state for is dumped with its id), the scheduled block and fluid ticks
(LevelChunkTicks.save: delay and priority), and every non-player entity with its full saved NBT, matched by type and rank in spawn order.
Redstone power is in the block states (`power`, `powered`, `lit`) and the comparators' `OutputSignal`. NBT keys only one side writes are
listed apart (`nbt_only_*`) and not counted unless `STRICT=1` is set (unit SV2: then they count, and every scenario is identical in
strict mode too). Not compared: UUIDs (the item
entities' `Rotation` was left out until unit DT6 seeded their random; it is compared now).

### Seeding (what the runner fixes on both sides)

Each scenario starts with game time and day time 6000, clear weather, the runner's game rules (no mob spawning, weather or daylight
cycle, no traders, patrols, insomnia; randomTickSpeed 3) and then:

| vanilla source | real side (tools/dt-mod) | Rust side (serve/dt.rs) |
|---|---|---|
| Level.random | `setSeed(seed)` | `rt.random = JRandom(seed)` |
| Level.randValue (getBlockRandomPos) | set to `seed` (LevelAccess) | `rt.rand_value = seed` |
| Entity.random of mobs, TNT and other entities | reseeded at the end of Entity.<init> from an LCG counter `seed + 1000` (EntitySeed) | `Ents.seed = seed + 1000` |
| a mob's UUID (Mth.createInsecureUUID of the unseeded random, before the reseed; unit DT10) | set to the Rust one: most bits 0x4000 \| id, least Long.MIN_VALUE (DtMod.onEntity) | `Mob::new` |
| the action player (unit DT10) | FakePlayer's equipment update and full attack strength before an `attack`, removed after each action (a player who left) | `attack_ticker` 100, `leave`; FakePlayer UUID 41C82C87-7AFB-4024-BA57-13D2C99CAE77 (`keys.fake`) |
| LivingEntity.<init>'s yRot (`Math.random() * 2 PI`, unseeded; kept by Slime.SlimeMoveControl's first direction; unit DT12) | 0 for every non-player living entity while a scenario runs (LivingYaw) | 0 (`Mob::new`) |
| Entity.random of falling blocks | LCG counter `seed + 2000` | `rt.entity_seed = seed + 2000` |
| Entity.random of items and experience orbs (unit DT6) | LCG counter `seed + 3000` (EntitySeed) | `rt.item_seed = seed + 3000` (Rt::item_rng, fluid::spawn, add_orb) |
| ShufflingList.random (every RunOne / SHUFFLED GateBehavior / TriggerGate of a Brain; unit DT6) | each new list reseeded at the end of its constructor from LCG counter `seed + 4000` (ShufflingSeed) | `Ents.shuffle_seed = seed + 4000` (Ents::shuffle_rng in Shuffling::new) |
| Sensor.RANDOM (static: every new sensor's first scan offset; unit DT6) | `setSeed(seed + 5000)` (SensorAccess) | `Ents.sensor_rng = JRandom(seed + 5000)` |
| the chunk loop's chunk list (ChunkMap's load order) | cut to chunks -2..2, sorted by (z, x), then vanilla's shuffle (ChunkTickOrder) | the tile's order |
| "a player near the chunk" | every chunk in -2..2 (ChunkTickOrder) | a phantom player at the box centre |
| Entity.ENTITY_COUNTER (ids; ItemEntity moves a resting item when (tickCount + id) % 4 == 0) | set so the first entity is id 1000 (EntityCounter); the FakePlayer is made before any scenario | `next_id = next_eid = 1000` |
| the loot tables' random sequences (block drops, survives_explosion) | `RandomSequences.clear()`: fresh from world seed 1 | `set_world_seed(1)` on a fresh world |
| auto-pickup | none (vanilla) | `rt.pop_drops`: a dig pops its drops (the test worlds' auto-pickup mod is off) |

## Results per scenario

| scenario | steps | before | after |
|---|---|---|---|
| cr_crafter | 11 | 23 from step 0 | same (unit DT2) |
| dr_dropper_chain | 9 | 20 from step 0 | same (DT6) |
| ds_dispense_arrow | 11 | 28 from step 2 | same (DT3) |
| ds_dispense_bonemeal | 15 | 24 from step 4 | same (unit DT2) |
| ds_dispense_buckets | 17 | 618 from step 2 | same (DT6) |
| ds_dispense_item | 9 | 88 from step 2 | same |
| ds_dispense_shulker_armor | 7 | 25 from step 2 | same (DT3) |
| ds_dispense_tnt_fire | 6 | 55 from step 2 | 20 from step 5; same after unit DT4 |
| fl_bubble_column | 8 | 58 from step 0 | same |
| fl_cobble_obsidian | 6 | 16 from step 0 | same |
| fl_infinite | 7 | 30 from step 0 | same |
| fl_lava_spread | 5 | 18 from step 0 | same |
| fl_waterlog | 7 | 22 from step 0 | same |
| fl_water_spread | 6 | 46 from step 0 | same |
| gr_anvil_dragon_egg | 5 | 10 from step 0 | same |
| gr_concrete | 6 | 3 from step 0 | same |
| gr_gravel_column | 9 | 1 from step 0 | same |
| gr_sand_fall | 7 | 33 from step 0 | same |
| hp_hopper_chain | 8 | 6 from step 0 | same |
| hp_hopper_furnace | 5 | 5 from step 0 | same |
| hp_hopper_locked | 8 | 7 from step 0 | same |
| hp_hopper_minecart_item | 6 | 33 from step 0 | same |
| it_drop_merge | 7 | 84 from step 1 | same |
| it_item_water | 6 | 39 from step 0 | same |
| mob_iron_golem | 6 | 12 from step 1 | same (DT3) |
| mob_villager | 6 | 11 from step 1 | same (DT6) |
| mob_zombie | 6 | 27 from step 1 | same |
| mob_zombie_villager | 6 | 46 from step 1 | same (DT6) |
| pl_break_drops | 7 | 11 from step 1 | same |
| pl_buckets | 7 | same | same |
| pl_item_use | 9 | 163 from step 1 | same (unit DT2) |
| pl_place_states | 9 | 2 from step 6 | same |
| pl_scaffolding | 17 | 5 from step 12 | same (DT3) |
| pl_tripwire | 15 | 61 from step 1 | same (DT3) |
| rs_button_lever | 11 | same | same |
| rs_comparator_clock | 8 | 8 from step 0 | same |
| rs_comparator_container | 9 | 40 from step 0 | same |
| rs_comparator_subtract | 8 | 9 from step 0 | 11 from step 0; same after unit DT4 |
| rs_dust_branch | 7 | same | same |
| rs_dust_line | 7 | same | same |
| rs_observer_clock | 8 | 22 from step 0 | same |
| rs_observer_detect | 10 | 13 from step 0 | same |
| rs_piston_limit | 5 | 13 from step 2 | same |
| rs_piston_push | 9 | 16 from step 2 | same |
| rs_piston_qc | 10 | 2 from step 4 | same |
| rs_piston_slime | 7 | 11 from step 2 | same |
| rs_piston_zero_tick | 6 | 11 from step 3 | same |
| rs_rails_powered | 9 | 1 from step 5 | same (DT3) |
| rs_repeater_delay | 12 | same | same |
| rs_repeater_lock | 10 | same | same |
| rs_sticky_drop | 12 | same | same |
| rs_sticky_pull | 7 | 4 from step 2 | same |
| rs_torch_burnout | 9 | same | same |
| rs_torch_invert | 10 | same | same |
| rt_cane_cactus | 6 | 11 from step 0 | 10 from step 1; same after unit DT4 |
| rt_fire | 6 | 86 from step 2 | 86 from step 2; same after unit DT4 |
| rt_grass_spread | 4 | same | same |
| rt_ice_snow | 4 | 1 from step 1 | same |
| rt_sapling | 4 | 122 from step 2 | same (unit DT2) |
| rt_wheat | 5 | 68 from step 0 | 18 from step 1; same after unit DT4 |
| sv_tipped_arrow | 11 | new (unit SV2): item components, 600-tick conversion | same, strict (SV2) |
| sv_villager_poi | 8 | new (unit SV2): Offers made by the save, MerchantOffer defaults | same, strict (SV2) |
| tnt_chain | 7 | 196 from step 1 | 186 from step 2; same after unit DT4 |
| tnt_redstone | 8 | 90 from step 1 | 58 from step 5; same after unit DT4 |

"before" is the first full run with the catalogue (10 of 62 the same, report-20261205-145946.json); "after" is the run after the fixes
below (41 of 62 the same, report-20261205-162045.json). A count is the number of differing values (blocks, ticks, NBT values), from the
first differing step on: one cause early in a scenario shows up as many values later.

## Catalogue 2: entities and player actions (unit DT8)

93 scenarios with ids `n2_` (scripts/dt/catalogue.py, section "catalogue 2"): one mob kind per closed glass room for 200 ticks (cow ...
ravager, water rooms for the aquatic ones), breeding, shearing, dyeing, saddling and a creeper lit by a player, a player's hits, fall,
fire, lava, magma, cactus, berry bush, drowning, suffocation and /kill deaths, thrown snowballs / eggs / experience bottles, dispensed
arrows, fire charges and fireworks, boats on water and ice, minecarts on slopes, powered rails and in collision, hopper and TNT
minecarts, falling blocks on torches and slabs, and the tool conversions and placements of a player (strip, path, till, wax, scrape,
cauldrons, doors, beds, signs, banners, skulls, portals, vehicles, hanging entities, end crystals, infested blocks, bone meal, pumpkins,
flower pots). Two new step kinds: `{"interact"|"attack": {item, target: entity type, player, yaw, pitch}}` (Player.interactOn /
Player.attack on the entity of that type nearest to the player; tools/dt-mod and serve/dt.rs). Every scenario's real dumps change
between steps (checked on real-20261206-070009). 70 of 93 identical (report-20261206-074838.json, real-20261206-074838); the first run had 14
(report-20261206-064454.json, mobs then ran 80 ticks). Causes fixed and the rest: unit-DT8.md.
Unit DT10 (unit-DT10.md): in strict mode 77 of 93 identical (report-20261206-114029.json and the n2_ runs before it); the 16 left are
in KNOWN_DIFF.txt with the causes in the last column.

| scenario | steps | first run (diffs, first step) | now |
|---|---|---|---|
| n2_allay | 6 | 14 from step 1 | same, strict too (unit DT10) |
| n2_armadillo | 6 | 18 from step 1 | identical, strict too (unit DT12: CountDownCooldownTicks never times out) |
| n2_arrow_zombie | 7 | same | same |
| n2_axolotl | 6 | 37 from step 1 | identical, strict too (unit DT12: RandomStroll.getTargetSwimPos, CountDownCooldownTicks) |
| n2_bat | 6 | 38 from step 1 | same |
| n2_bee_hive | 6 | 28 from step 1 | identical, strict too (unit DT12: Bee has no ambient sound, so no pitch draw) |
| n2_berry_bush | 6 | same | same |
| n2_blaze | 6 | 12 from step 1 | same |
| n2_boat_ice | 5 | 8 from step 1 | same |
| n2_boat_water | 6 | 10 from step 1 | same |
| n2_bonemeal_sapling | 6 | same | same |
| n2_cactus | 6 | same | same |
| n2_camel | 6 | 27 from step 1 | identical, strict too (unit DT12: CountDownCooldownTicks never times out) |
| n2_cart_collide | 6 | 4 from step 2 | same |
| n2_cart_powered | 7 | 2 from step 3 | same |
| n2_cart_slope | 7 | 4 from step 3 | same |
| n2_cat | 6 | 12 from step 1 | same |
| n2_cauldron | 6 | 8 from step 1 | same |
| n2_cave_spider | 6 | 12 from step 1 | same |
| n2_chicken | 6 | 12 from step 1 | same |
| n2_cod | 6 | 27 from step 1 | identical, strict too (unit DT12: FishMoveControl sets zza with the speed, Mob.setSpeed) |
| n2_copper_wax_scrape | 6 | 12 from step 1 | same |
| n2_cow | 6 | 12 from step 1 | same |
| n2_cow_attack | 7 | 22 from step 1 | identical, strict too (unit DT12: getLastDamageSource forgotten after 40 ticks ends the panic) |
| n2_cow_breed | 7 | 31 from step 1 | identical, strict too (unit DT12: the breeding orb; the dump had listed orbs twice since the DT10/DT11 merge) |
| n2_creeper_ignite | 8 | 203 from step 1 | same, strict too (unit DT10) |
| n2_dolphin | 6 | 35 from step 1 | same, strict too (unit DT10) |
| n2_drown | 6 | same | same |
| n2_drowned | 6 | 12 from step 1 | same |
| n2_end_crystal | 5 | 1 from step 1 | same, strict too (unit DT10) |
| n2_enderman | 6 | 12 from step 1 | same |
| n2_endermite | 6 | 12 from step 1 | same |
| n2_fall_damage | 7 | 12 from step 1 | same |
| n2_falling_torch | 6 | same | same |
| n2_fire_block | 6 | 16 from step 2 | identical, strict too (unit DT12: Animal's DANGER_FIRE 16 / DAMAGE_FIRE -1 for every animal) |
| n2_fire_charge | 6 | 8 from step 3 | same, strict too (unit DT10) |
| n2_firework | 6 | 5 from step 3 | same, strict too (unit DT10) |
| n2_fox | 6 | 25 from step 1 | identical, strict too (unit DT12: hasShelter by sky light, SeekShelterGoal, FoxSearchForItemsGoal, PerchAndSearchGoal, DefendTrustedTargetGoal) |
| n2_frog | 6 | 12 from step 1 | identical, strict too (unit DT12: the LONG_JUMP activity, amphib/frog_jump.rs) |
| n2_ghast | 6 | 15 from step 1 | same |
| n2_goat | 6 | 14 from step 1 | identical, strict too (unit DT12: CountDownCooldownTicks never times out) |
| n2_guardian | 6 | 12 from step 1 | same |
| n2_hoe_till | 6 | 6 from step 3 | same |
| n2_hoglin | 6 | 15 from step 1 | same, strict too (unit DT10) |
| n2_hopper_cart_chest | 6 | same | same |
| n2_horse | 6 | 13 from step 1 | same |
| n2_husk | 6 | 12 from step 1 | same |
| n2_kill_drops | 8 | 17 from step 1 | same |
| n2_lava | 6 | same | same |
| n2_llama | 6 | 13 from step 1 | same, strict too (unit DT10) |
| n2_magma_cube | 6 | 18 from step 1 | identical, strict too (unit DT12: MagmaCube.jumpFromGround + size x 0.1; the constructor yaw 0 on both sides) |
| n2_magma_floor | 6 | same | same |
| n2_panda | 6 | 20 from step 1 | same |
| n2_parrot | 6 | 28 from step 1 | same, strict too (unit DT10) |
| n2_phantom | 6 | 40 from step 1 | same |
| n2_pig | 6 | 12 from step 1 | same |
| n2_pig_saddle | 6 | 10 from step 1 | same |
| n2_piglin | 6 | 15 from step 1 | same, strict too (unit DT10) |
| n2_pillager | 6 | 18 from step 1 | same, strict too (unit DT10) |
| n2_place_door_bed | 5 | same | same |
| n2_place_hanging | 6 | 12 from step 1 | identical in strict mode (unit DT14: item frames, paintings, armor stands; unit-DT14.md) |
| n2_place_sign_banner_head | 7 | 3 from step 4 | same, strict too (unit DT10) |
| n2_place_vehicles | 7 | same | same |
| n2_portal_ignite | 4 | 3 from step 1 | same |
| n2_pumpkin_carve | 5 | 11 from step 1 | same |
| n2_rabbit | 6 | 25 from step 1 | identical, strict too (unit DT12: the constructor's wanted position (0, 0, 0), RabbitMoveControl.setWantedPosition for the navigation) |
| n2_ravager | 6 | 12 from step 1 | same |
| n2_sheep_dye | 6 | 10 from step 1 | same |
| n2_sheep_grass | 6 | 10 from step 1 | same |
| n2_sheep_shear | 6 | 24 from step 1 | same |
| n2_shovel_path | 6 | 12 from step 1 | same, strict too (unit DT10) |
| n2_shulker | 6 | 17 from step 1 | same, strict too (unit DT10) |
| n2_silverfish_block | 5 | same | same |
| n2_skeleton_golem | 6 | same | same, strict too (unit DT10) |
| n2_slime | 7 | 14 from step 1 | identical, strict too (unit DT12: Slime.jumpFromGround, LivingEntity.<init>'s random yaw fixed to 0 by tools/dt-mod LivingYaw) |
| n2_sniffer | 6 | 16 from step 1 | same |
| n2_snow_golem | 6 | 42 from step 1 | same, strict too (unit DT10) |
| n2_spider | 6 | 12 from step 1 | same |
| n2_squid | 6 | 12 from step 1 | same |
| n2_strip_log | 6 | 12 from step 1 | same |
| n2_suffocate | 7 | same | same |
| n2_throw_egg | 7 | 5 from step 1 | same, strict too (unit DT10) |
| n2_throw_snowball | 5 | 3 from step 1 | same, strict too (unit DT10) |
| n2_throw_xp_bottle | 6 | 9 from step 1 | same, strict too (unit DT10) |
| n2_tnt_cart | 6 | 34 from step 4 | identical, strict too (unit DT12: a primed MinecartTNT spares rails and the blocks under them) |
| n2_turtle | 6 | 12 from step 1 | same |
| n2_vex | 6 | 23 from step 1 | same, strict too (unit DT10) |
| n2_vindicator | 6 | 12 from step 1 | same, strict too (unit DT10) |
| n2_witch | 6 | 12 from step 1 | same |
| n2_wither_skeleton | 6 | 22 from step 1 | same, strict too (unit DT10) |
| n2_wolf | 6 | 12 from step 1 | same |
| n2_zoglin | 6 | 19 from step 1 | same, strict too (unit DT10) |
| n2_zombie_sword | 7 | 27 from step 1 | same, strict too (unit DT10) |

## Catalogue 3: player movement (unit DT11)

51 scenarios with ids `n3_` (scripts/dt/catalogue_n3.py), 59 since unit DT13 (water from real client streams, `n3_dt13_*`): a real player that moves. Three new step kinds: `{"join": {pos, yaw, pitch}}` (a
player `dtp` logs in with entity id 999 and is teleported to `pos`), `{"move": [entry, ...]}` (one entry = the serverbound packets of one
client tick, then one server tick: the pending teleport confirmed unless `noconfirm`, the player commands `cmd`, one
ServerboundMovePlayerPacket.PosRot unless `still`; an entry is `[x, y, z, ground]` or `{pos, ground, yaw, pitch, cmd, noconfirm, still}`) and
`{"leave": {}}`. Real side: tools/dt-mod DtPlayer.java, a ServerPlayer placed by PlayerList.placeNewPlayer on a Connection whose channel is a
netty EmbeddedChannel, added to the server's connection list so vanilla ticks it; Rust side: serve/dt11.rs. The player is dumped as the entity
`minecraft:player` with 24 saved keys (Pos, Motion, Rotation, FallDistance, Fire, Air, OnGround, Health, HurtTime, DeathTime,
AbsorptionAmount, active_effects, Inventory, SelectedItemSlot, XpP, XpLevel, XpTotal, Score, food fields, abilities, playerGameType) and
`dt:events`, the teleports and kicks the server sent it since the last dump. First run 1 of 50 identical (report-20261206-113508); now 50 of
51 in strict mode (report-20261206-123533, real-20261206-123229). Causes fixed and the tests: unit-DT11.md.

| scenario | steps | result |
|---|---|---|
| n3_berry_bush | 4 | identical |
| n3_cactus | 4 | identical |
| n3_campfire | 4 | identical |
| n3_cobweb_walk | 3 | identical |
| n3_creative_fall | 4 | identical |
| n3_dripleaf | 3 | identical |
| n3_drown | 6 | identical |
| n3_fall_10 | 3 | identical |
| n3_fall_4 | 3 | identical |
| n3_fall_bed | 3 | identical |
| n3_fall_cobweb | 3 | identical |
| n3_fall_hay | 3 | identical |
| n3_fall_honey | 3 | identical |
| n3_fall_ladder | 3 | identical |
| n3_fall_powder_snow | 3 | identical (unit DT12: PowderSnowBlock.entityInside, stuck and the fall reset) |
| n3_fall_scaffold | 3 | identical |
| n3_fall_slime | 3 | identical |
| n3_fall_twisting | 3 | identical |
| n3_fall_vines | 3 | identical |
| n3_fall_water | 3 | identical |
| n3_farmland | 5 | identical |
| n3_fire | 4 | identical |
| n3_float_kick | 3 | identical |
| n3_hunger | 5 | identical |
| n3_jump | 4 | identical |
| n3_lava | 5 | identical |
| n3_magma | 4 | identical |
| n3_magma_sneak | 4 | identical |
| n3_noconfirm | 3 | identical |
| n3_pickup_delay | 3 | identical |
| n3_pickup | 3 | identical |
| n3_plate | 4 | identical |
| n3_redstone_ore | 4 | identical |
| n3_regen | 4 | identical |
| n3_slab_step | 3 | identical |
| n3_sneak_edge | 3 | identical |
| n3_sneak_walk | 4 | identical |
| n3_soul_sand | 3 | identical |
| n3_sprint_food | 3 | identical |
| n3_sprint | 4 | identical |
| n3_sprint_jump | 4 | identical |
| n3_sprint_jump_ticks | 29 | identical |
| n3_stand | 3 | identical |
| n3_suffocate | 5 | identical |
| n3_too_fast | 3 | identical |
| n3_tripwire | 3 | identical |
| n3_turtle_egg | 3 | identical |
| n3_void | 3 | identical |
| n3_walk | 4 | identical |
| n3_wall | 3 | identical |
| n3_xp_orb | 3 | identical |
| n3_dt13_mvs0 | 6 | unit DT13: bot MvS0's real packets up to its drowning; Air and Health identical at every step; foodExhaustionLevel 0.0002 apart from step 2 (the first packet after the join, eyes under water) |
| n3_dt13_sink | 6 | identical (unit DT13; FallDistance fixed) |
| n3_dt13_tread | 5 | identical (unit DT13) |
| n3_dt13_swim | 5 | foodExhaustionLevel 0.002 apart from step 2 (the first packet after the join, eyes under water; unit DT13) |
| n3_dt13_dive | 6 | identical (unit DT13) |
| n3_dt13_shallow | 3 | identical (unit DT13) |
| n3_dt13_ladder_head | 5 | identical (unit DT13) |
| n3_dt13_pillar | 9 | identical (unit DT13) |

## What the test found and this unit fixed (each with a `dt_*` test in serve/dt.rs, or a vanilla-derived test updated)

- Pistons ignored slime and honey: PistonStructureResolver.addBlockLine / addBranchingBlocks / reorderListAtCollision ported (redstone.rs
  `Resolver`). A sticky piston pushing a slime block on the ground now refuses, as the slime sticks to the floor row (> 12 blocks).
- Block entities missing from the save: moving pistons (blockState, facing, progress, extending, source) and comparators (OutputSignal)
  are written to the chunk's block_entities (save.rs).
- The item command told comparators: `item replace block` is Container.setItem without setChanged (ItemCommands.setBlockItem); the
  readings are now updated silently (`container_silent`). Two older tests that relied on it now poke the comparator with a block.
- Drops and dispensers drew from the simulator's own RNG: Block.popResource, the ItemEntity constructor's motion,
  Containers.dropItemStack (with the constructor's two draws), DispenserBlockEntity.getRandomSlot (reservoir draw, not a uniform pick) and
  DefaultDispenseItemBehavior.spawnItem now draw from Level.random in vanilla order.
- Snow layers never melted: SnowLayerBlock.randomTick (block light > 11) added.
- Tripwire hooks were placed facing north: TripWireHookBlock.getStateForPlacement (first horizontal looking direction with a sturdy face).
- Shears did not disarm a tripwire: TripWireBlock.playerWillDestroy; the hooks now detach and write the disarmed string back.
- Bubble columns did not exist: BubbleColumnBlock.updateColumn / updateShape / tick, SoulSandBlock and MagmaBlock onPlace / updateShape /
  tick (components.rs).
- Dispensers threw TNT, flint and steel and shears: they now prime TNT, light fire (or prime a TNT block) and keep shears that find
  nothing to shear.
- Item entities: fallDistance kept (Entity.checkFallDamage, reset in water, halved in lava) and saved; an item made during the entity phase
  (by a mob, TNT or a falling block) waits a tick (EntityTickList iterates the list the phase began with).
- Summoned mobs save Fire 0 until they move (Entity.load of the command's tag); zombies save InWaterTime -1 out of water.
- The TNT explosion's centre uses the float height 0.98F.
- Harness fixes on the Rust side: the redstone clock set to the start time (setup ticks were due at once), commands as requests (their
  drops appeared only after the step), the auto-pickup switch.

## Remaining differences and their causes

| scenario | cause |
|---|---|
| n3_dt13_mvs0, n3_dt13_swim | unit DT13: the real server counts the food exhaustion (WALK_UNDER_WATER / SWIM) of the first move packet after the join when the eyes start under water; the Rust server has no base-tick flags before the player's first tick; not traced further (air, health, motion identical); unit-DT13.md |
| (none) | every scenario of the catalogue is identical once unit DT6 is merged (the seeding table above); with unit SV2 also in strict mode (64 of 64, report-20261206-070002) |

Fixed since the first run: units DT2 (crafter, bone meal, tree growth: unit-DT2.md), DT3 (dispenser projectiles and shulker boxes, lazy
attributes, summoned vehicles, tripwire, scaffolding items: unit-DT3.md) and DT4 (random ticks, TNT, comparators, container spills, found
by Level.random traces on both sides: unit-DT4.md). Two causes were the runner's own: the first scenarios of a real run ticked 13 of the
25 chunks (the forced chunks were still loading; tools/dt-mod now waits until every chunk -2..2 ticks) and a scenario's game rules stayed
set for the next one (the runner resets them). A third was the Rust runner's: a player action gave back every entity id drawn during it, not only the joining player's, so later drops reused ids (pl_break_drops, pl_scaffolding). dr_dropper_chain is identical since the chunk wait.
A fourth (on `next`, the merge of main and the player-physics line): rt_ice_snow and rt_sapling differed only when run after the
n3_dt13_* scenarios in the same real server. Their pools reach y -11, below the reset's stone (then y -8..-1); LevelChunkSection.setBlockState
counts any non-empty fluid into tickingFluidCount, so the water left at y -11..-9 kept section -16..-1 of chunk 0,0 randomly ticking and
shifted every later random-tick position by 16 (the real trace's `P` lines; the Rust side, a fresh world per scenario, was right). The
reset now refills stone y -16..-1; the Rust tests `nextfix_*` keep every scenario box inside the reset volume and show the leak on the Rust
side's own counters.

## Vanilla non-determinism that the runner does not seed

Compared over five real runs of the catalogue (real-20261205-145946 ... -162045, the same mod for the last four): every scenario gave
identical dumps run after run except mob_villager, mob_zombie_villager, dr_dropper_chain, ds_dispense_buckets, ds_dispense_tnt_fire (only
between the first mod and the later ones), hp_hopper_minecart_item and tnt_redstone (idem). The sources found in the Java:

- `Entity.random` is `RandomSource.create()` (Entity.java:194), seeded from RandomSupport.generateUniqueSeed (the clock). The runner
  reseeds it for mobs, TNT and falling blocks but not for item entities and experience orbs (tools/dt-mod EntitySeed: the Rust items have
  no random of their own). An item's random draws its yRot in the ItemEntity constructor (so `Rotation` is not compared) and
  `Entity.moveTowardsClosestSpace`'s push (`random.nextFloat() * 0.2F + 0.1F`) when an item is inside a block, e.g. a dispensed item or a
  drop next to a placed fluid: ds_dispense_buckets differs between identical real runs exactly at its items.
- `ShufflingList.random` is `RandomSource.create()` (world/entity/ai/behavior/ShufflingList.java:18): every GateBehavior with
  OrderPolicy SHUFFLED / RunningOrder TRY_ALL in a Brain (villagers' idle, meet and work packages) shuffles its behaviours with a random
  no entity seed reaches. mob_villager and mob_zombie_villager differ between identical real runs.
- The first scenario after the real server's start (unit DT3): forceload brings chunks -2..2 to entity ticking only over the first few hundred
  ticks, and ServerChunkCache.tickChunks calls tickChunk (three Level.random draws each, "iceandsnow") only for entity-ticking chunks, so
  the draws per tick grew from 27 to 75 during the scenario. The mod now waits until all 25 chunks tick blocks and entities.
- `Entity.ENTITY_COUNTER` (Entity.java:136) counts every entity the JVM made; the runner now sets it per scenario. ItemEntity.tick
  uses `(tickCount + getId()) % 4`, so before that the item scenarios depended on the earlier scenarios.
- dr_dropper_chain: the dropped item's motion (all Level.random draws) differs between identical real runs while every other Level.random
  scenario is stable; the source was not found (the item never enters a block).

Unit DT6 seeded the first two (and Sensor.RANDOM, the static random every new sensor draws its first scan offset from) on both sides
(table above). With them and DT3's wait, three real runs of the four scenarios gave identical dumps (real-20261206-041717, -041747,
-044238): dr_dropper_chain had already become repeatable with DT3's wait (the "source not found" above was the chunk ticking start).
Still unseeded and not reached by any scenario: InsideBrownianWalk's `Collections.shuffle(list)` (java.util.Collections' static Random; the
Rust villager uses a fixed stand-in), Explosion.random, Raid.random, FishingHook's synchronised random, EnchantmentMenu.random.

## Tests

`cargo test dt_` in tools/sim (12): the runner's dumps, state strings, Java float printing, the slime piston, tripwire hook placement, the
shears and the hooks, snow melting, drops from Level.random (values from the real server), the item command and comparators, the
dispenser's random slot (real server), bubble columns, dispensed TNT and fire. host_sim (rust/aipbot) passes.

## Catalogue 2: blocks (unit DT7)

117 block-behaviour scenarios, ids `n1_*`, written by `scripts/dt/catalogue_n1.py` (called from catalogue.py): one behaviour each, every
one with dumps that change between steps on the real server. First run: 54 of 117 the same (report-20261206-064015); after unit DT7's
fixes 100 of 117 (report-20261206-074203, a fresh real run). What was fixed, the tests and the causes in detail: unit-DT7.md.
Unit DT9 (unit-DT9.md) made 23 of the 25 left identical in strict mode (block entities: brewing stands, campfires, jukeboxes, lecterns,
composter containers and the saved keys of beehives, signs and sculk sensors; pistons pushing items; falling and growing dripstone; water
drops through the loot tables; kelp's water ticks; a dropper's setItem limit): 117 of 117 since units DT10 and DT12 (at the time of unit DT9: 115 of 117, n1_disp_boat and n1_disp_fire_charge left).

| scenario | result (first differing step: cause) |
|---|---|
| n1_basalt | identical |
| n1_bell_signal | identical |
| n1_blast_furnace | identical |
| n1_brewing | identical (unit DT9) |
| n1_campfire_cook | identical (unit DT9) |
| n1_comp_anchor | identical |
| n1_comp_barrel | identical |
| n1_comp_beehive | identical |
| n1_comp_brewing | identical (unit DT9) |
| n1_comp_cake | identical |
| n1_comp_cauldron | identical |
| n1_comp_composter | identical |
| n1_comp_dispenser | identical |
| n1_comp_end_frame | identical |
| n1_comp_furnace | identical |
| n1_comp_jukebox | identical (unit DT9) |
| n1_comp_lectern | identical (unit DT9) |
| n1_comp_shulker | identical |
| n1_comp_through_block | identical |
| n1_composter_hopper | identical (unit DT9) |
| n1_copper_bulb | identical |
| n1_daylight | identical |
| n1_daylight_inverted | identical |
| n1_disp_bm_berry | identical |
| n1_disp_bm_carrot | identical |
| n1_disp_bm_stem | identical |
| n1_disp_boat | identical (unit DT12: vehicles collide with boats and the other entities Boat.canVehicleCollide lets through) |
| n1_disp_bottle_hive | identical |
| n1_disp_bottle_water | identical |
| n1_disp_fire_charge | step 3 (left by unit DT9: entity-side, out of its budget): entities (unit DT8): the dispenser's SmallFireball (the fire charge behaviour) is not modelled; the item is thrown |
| n1_disp_flint_campfire | identical |
| n1_disp_flint_candle | identical |
| n1_disp_golem | identical |
| n1_disp_honeycomb | identical |
| n1_disp_minecart | identical |
| n1_disp_powder_snow | identical |
| n1_disp_shears_hive | identical |
| n1_door_signal | identical |
| n1_dripstone_fall | identical (unit DT9) |
| n1_dropper_brewing | identical (unit DT9) |
| n1_dropper_composter | identical (unit DT9) |
| n1_dropper_furnace | identical |
| n1_dropper_hopper | identical |
| n1_dropper_jukebox | identical (unit DT9) |
| n1_dropper_shulker | identical (unit DT9) |
| n1_dust_glowstone | identical |
| n1_dust_hopper | identical |
| n1_dust_slab_stairs | identical |
| n1_furnace_smelt | identical |
| n1_gate_signal | identical |
| n1_lamp_off_delay | identical |
| n1_lava_fire | identical |
| n1_leaves_decay | identical |
| n1_noteblock_instrument | identical |
| n1_noteblock_power | identical |
| n1_observer_chain_x | identical |
| n1_observer_chain_z | identical |
| n1_observer_down | identical |
| n1_observer_up | identical |
| n1_piston_chest | identical |
| n1_piston_destroy | identical (unit DT9) |
| n1_piston_glazed | identical |
| n1_piston_head_break | identical |
| n1_piston_into_water | identical |
| n1_piston_slime_honey | identical |
| n1_plate_weighted | identical |
| n1_plate_wood_item | identical |
| n1_pop_bamboo | identical |
| n1_pop_banner_sign | identical |
| n1_pop_bed | identical |
| n1_pop_cane | identical |
| n1_pop_carpet_plate | identical |
| n1_pop_chorus | identical |
| n1_pop_door | identical |
| n1_pop_hanging_sign | identical |
| n1_pop_ladder_vine | identical |
| n1_pop_snow | identical |
| n1_pop_torch_rail | identical |
| n1_rail_slope_powered | identical |
| n1_repeater_chain_pulse | identical |
| n1_repeater_pulse | identical |
| n1_rt_amethyst | identical |
| n1_rt_bamboo | identical |
| n1_rt_beetroot | identical |
| n1_rt_berry | identical |
| n1_rt_carrot_potato | identical |
| n1_rt_cave_vines | identical |
| n1_rt_chorus_flower | identical |
| n1_rt_cocoa | identical |
| n1_rt_copper | identical |
| n1_rt_dripstone | identical (unit DT9) |
| n1_rt_farmland_dry | identical |
| n1_rt_grass_death | identical |
| n1_rt_kelp | identical (unit DT9) |
| n1_rt_melon_stem | identical |
| n1_rt_mushroom | identical |
| n1_rt_mycelium | identical |
| n1_rt_nether_wart | identical |
| n1_rt_pitcher | identical |
| n1_rt_pumpkin_stem | identical |
| n1_rt_torchflower | identical |
| n1_rt_turtle_egg | identical |
| n1_rt_vines | identical |
| n1_rt_weeping_twisting | identical |
| n1_scaffold_distance | identical |
| n1_sculk_calibrated | identical |
| n1_sculk_noteblock | identical |
| n1_smoker | identical |
| n1_source_edge | identical |
| n1_sponge | identical |
| n1_sponge_kelp | identical |
| n1_target_arrow | identical |
| n1_trapdoor_signal | identical |
| n1_tripwire_item | identical |
| n1_water_breaks_plants | identical (unit DT9) |
| n1_water_breaks_redstone | identical |
| n1_waterlog_stairs | identical |

## Catalogue n4: item frames, paintings, armor stands (unit DT14)

scripts/dt/catalogue_n4.py, 28 scenarios; the `interact` step takes `at` (relative to the entity) for ArmorStand.interactAt (the real side calls
interactAt, then interactOn when it did not consume; the Rust runner sends INTERACT with `at`). All 28 and n2_place_hanging identical in strict mode
(report-20261206-172313 and -172533; the whole catalogue, 353 scenarios, identical in strict mode: report-20261206-172920 and -173217). Details: unit-DT14.md.

| scenario | result |
|---|---|
| n4_frame_break | identical |
| n4_frame_comparator | identical |
| n4_frame_drop_chance | identical |
| n4_frame_faces | identical |
| n4_frame_fixed | identical |
| n4_frame_invisible | identical |
| n4_frame_put_item | identical |
| n4_frame_rotate | identical |
| n4_frame_space_filled | identical |
| n4_frame_support_gone | identical |
| n4_frame_take_out | identical |
| n4_frame_two_hits | identical |
| n4_glow_frame_place | identical |
| n4_painting_break | identical |
| n4_painting_floor | identical |
| n4_painting_large | identical |
| n4_painting_small | identical |
| n4_painting_summon | identical |
| n4_painting_support_gone | identical |
| n4_stand_blocked | identical |
| n4_stand_disabled | identical |
| n4_stand_dispense | identical |
| n4_stand_equip | identical |
| n4_stand_fall | identical |
| n4_stand_flags | identical |
| n4_stand_hits | identical |
| n4_stand_rotation | identical |
| n4_stand_take | identical |

## Unit fid (TASK-20261208-094): spreadplayers and entity selectors

| scenario | steps | before | after |
|---|---|---|---|
| fid_spread_coast | 4 | new | same (spread.rs: one dry cell in range) |
| fid_spread_sea | 4 | new | same (could not spread: nothing moves) |
| fid_spread_under_roof | 4 | new | same (`under 10`, getSpawnY) |
| fid_select_mobs | 11 | new | same (selector.rs: kill / execute at / if entity over mobs) |

SpreadPlayersCommand draws from `RandomSource.create()` (wall-clock seed, unseedable on the real side): the scenarios are built so that the
outcome does not depend on the draws. docs/proposed/sim-real/unit-fid.md.
