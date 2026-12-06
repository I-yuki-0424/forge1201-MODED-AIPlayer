# Unit DT6: the randoms the real server seeds from the clock, seeded on both sides of the differential test

Unit DT6 made mob_villager, mob_zombie_villager, dr_dropper_chain and ds_dispense_buckets repeatable on the real Fabric 1.21.1 server
and identical on the Rust server (tools/sim), by seeding every vanilla random those scenarios reach that `RandomSource.create()` seeds
from the clock, and drawing the same values on the Rust side.

## Seeded (tools/dt-mod and serve/dt.rs; table "Seeding" of dt.md)

| vanilla source | real side | Rust side |
|---|---|---|
| ItemEntity / ExperienceOrb `Entity.random` | EntitySeed: a third LCG counter, seed + 3000 | `Rt.item_seed`, `Rt::item_rng` (fluid::spawn, xp.rs add_orb) |
| `ShufflingList.random` (RunOne, SHUFFLED GateBehavior, TriggerGate) | mixin ShufflingSeed: each new list reseeded at the end of its constructor from a fourth counter, seed + 4000 | `Ents.shuffle_seed`, `Ents::shuffle_rng` in every `Shuffling::new` |
| `Sensor.RANDOM` (static; each sensor's first scan offset) | SensorAccess: `setSeed(seed + 5000)` at the scenario's start | `Ents.sensor_rng = JRandom(seed + 5000)` |

Counters per list rather than per owning entity: a list has no owner at construction (VillagerGoalPackages builds them before the brain
holds them), so the order of `new ShufflingList` calls is what both sides mirror. Java evaluates arguments first, so an inner RunOne's
list comes before its outer gate's; the Rust packages build in the same order (mob/villager/behaviors.rs).

## Ported to match the seeded real server

- ItemEntity's own random: the constructor's two draws (bobOffs, then yRot, saved as `Rotation`), Entity.moveTowardsClosestSpace's push
  (it drew from the simulator's RNG before), Entity.doWaterSplashEffect on entering water (2 nextFloat + 6x3 + 6x2 nextDouble: the
  particles' arguments are drawn although ServerLevel.addParticle does nothing), Entity.lavaHurt's burn sound (one nextFloat when the hurt
  succeeds), the extinguish sound of Entity.move (two nextFloat).
- Item fire: `remainingFireTicks` starts at -1 (Entity.<init>), Entity.move (not noPhysics) sets it back to -1 when no fire or lava is in
  the box (deflated 1e-6), water clears it to 0; the item's `Fire` and `Health` are saved from the entity (were constants).
- Experience orbs draw from the item counter, not the mob counter (the real side never advanced the mob counter for them).
- The summon command's Entity.load -> Villager.readAdditionalSaveData -> refreshBrain: a summoned villager makes its sensors and its 17
  lists a second time (spawn.rs summon).
- The raid package's TriggerGate.triggerOneShuffled (MoveToSkySeeingSpot / VillageBoundRandomStroll) list is made (one counter value), so
  the later lists get vanilla's values.
- InsideBrownianWalk took a value of the mob counter; vanilla's `Collections.shuffle(list)` uses java.util.Collections' own static random
  (unseedable without a redirect; no scenario reaches it): a fixed stand-in now, so the zombie summoned after a villager gets vanilla's
  Entity.random.
- Villagers save `AssignProfessionWhenSpawned` only when set (Villager.addAdditionalSaveData).
- scripts/dt/compare.py compares the items' `Rotation` now (ITEM_UNSEEDED is empty).

## Results

Three fresh real runs of the four scenarios: identical dumps (real-20261206-041717, -041747, -044238). dr_dropper_chain was already
repeatable after DT3's wait for entity-ticking chunks: its "unknown source" was that. `scripts/dt/check.sh` of the four plus the controls
mob_zombie, mob_iron_golem, it_drop_merge, ds_dispense_item, pl_scaffolding: 9/9 the same (report-20261206-044238). The whole catalogue:
51/62 the same (report-20261206-044335); with Rotation now compared, only tnt_chain shows item Rotation differences, which follow from
its explosion difference at step 2 (another unit's).

## Tests (`cargo test dtu`, serve/dt6_tests.rs, 5)

The item's yRot as the second draw of its counter value and the real dropper item's Rotation; orbs on the item counter; a summoned
villager advances the shuffle counter by 34 lists and the mob counter by one; mob_villager's position and look after 161 ticks equal the
real server's; ds_dispense_buckets' item pushed out of a block and splashing: position, Fire and Rotation equal the real server's.
host_sim (rust/aipbot) passes unchanged.

## Left

Unseeded vanilla randoms no scenario reaches: InsideBrownianWalk's Collections.shuffle, Explosion.random (TNT scenarios: unit of the
explosions), Raid.random, FishingHook's synchronised random, EnchantmentMenu.random. Rain (Entity.isInRain) is not modelled for items'
fire (the runner keeps the weather clear).
