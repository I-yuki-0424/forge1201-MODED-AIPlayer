# Unit fast-act: an entity activation range for the mob tick, the first fast-mode feature of the Rust server (TASK-20261211-095)

The mob tick (`tick_mobs`) was the largest part of the server tick in a full T26 run (move_a: `[prof]` mobs = 268,882 ms of srvTick
665,748 ms, 40 %; unit-speed.md). This unit adds a Paper-style entity activation range behind a switch: idle mobs far from every player
get a cheap inactive tick instead of `Mob.tick`. Off by default; with the switch off the code path and every output is main's.

## Switch

- `SIM_FAST=1`: every fast-mode feature (the umbrella, `tools/sim/src/fast.rs`: `fast::on()`, `fast::feature("SIM_X")`; other fast
  units hook into the same two functions).
- `SIM_ACT=0|1`: this feature alone, wins over `SIM_FAST`. `SIM_ACT_RANGE` (blocks, default 48), `SIM_ACT_WAKE=K` (a full tick every
  K ticks per mob, phase `tick_count + id`; default 0 = never; choose K odd, `serverAiStep` alternates on that parity).
- Read once per server in `Ents::new` into `ents.act` (`serve/mob/fastact.rs`, `Act`); tests set `ents.act.on` directly.

## Design (`serve/mob/fastact.rs`, one hook line in `tick_mobs`)

The hook sits inside the existing branch that runs `Mob.tick` (after `checkDespawn`, in a loaded chunk, in entity-ticking range), so a
mob outside entity-ticking range is untouched as before, and `old`/`yaw_o`/`pitch_o` and `tick_count` move as in a normal tick.

A mob gets the inactive tick when it is more than R blocks (horizontal) from every non-spectator player AND it is idle: on the ground,
past its first tick, alive and not dying, not burning, not hurt (`hurt_time`, `invul`, `hurt_by`), no target, not aggressive, not
using an item, not in water or lava, no path, horizontal velocity below 0.003 (vanilla's zeroing threshold), not a priming creeper, not
a boss (`boss::mine`), not leashed, not in a raid, not a vehicle or passenger or chicken jockey, and (brain mobs) no AttackTarget,
AngryAt, HurtBy, HurtByEntity or RoarTarget memory. Projectiles, tnt, thrown items, vehicles, fireballs etc. are not mobs: they tick fully.
Flying mobs (bats, phantoms, ghasts) and water mobs are never on the ground or are in water: they stay active.

The inactive tick does:

1. `Monster.aiStep`'s `updateNoActionTime` (+2 in light > 0.5, raiders and vexes always) and `Mob.serverAiStep`'s (+1): the idle
   clock grows exactly as vanilla's for a far mob (nothing resets it beyond 32 blocks), so `checkDespawn`'s 1 in 800 draw after 600
   idle ticks removes far mobs at vanilla's rate; > 128 blocks is removed at once as before.
2. The undead's sun: `isSunBurnTick` drawn exactly as `Zombie`/`AbstractSkeleton.aiStep` draw it (day, light, rain, water, sky light
   15), the helmet damage or `fire = 160`. A burning mob is active from the next tick on, so burning, death, drops and removal are
   vanilla's own ticks. This is not an approximation of the onset, only of its draw order (it draws from the mob's own random, not
   after the rest of `aiStep`'s draws).
3. No movement. Vanilla's far idle mobs stand too: `RandomStrollGoal.canUse` (and its swimming and flying subclasses) refuses
   once `noActionTime >= 100`, and only a player within 32 blocks resets it; R = 48 > 32. Measured below: the number of mobs beyond 48
   blocks and per category is the same with and without fast mode.

What is skipped for an inactive mob (does not reach bots, who are by definition more than 48 blocks away): look/head rotation, the
first < 100 ticks of strolling of a fresh far mob (it can go inactive once it stands), animal ageing and breeding, chicken eggs,
villager schedules / gossip / work, item pickup, zombie-to-drowned conversion (needs water: such a mob is active), the brain's memory
timers, ambient sounds. An inactive mob also does not run `Entity.baseTick` / `travel`, so it does not react to its surroundings changing until it is active
again: its supporting block removed (it floats; `ground` stays true), water or lava flowing onto it, repeated contact or suffocation
damage (the first hit makes it active through `hurt_time`/`invul`; once those lapse it is idle again), potion effects (`fx`) do not
count down, the enderman's daylight teleport (customServerAiStep) does not happen. Such changes happen >48 blocks from every bot (a bot
that digs or pours there is within range of it). `SIM_ACT_WAKE=K` bounds all of them to K ticks (test `fastact_wake_every_k`); it was
not measured for speed.

When the mob comes back into range (a bot within 48 blocks), it resumes `Mob.tick` at once with its position,
old position, tick count and idle time in step (test `fastact_range`).

## Measurements (`fastact_bench`, `#[ignore]`; `SIM_PROF=1 FA_R=16 FA_TICKS=22800`)

World: the move_a seed -3948922381433624433 (cached region files), 16 chunks loaded around the spawn, Normal, 4 creative players
standing at (+-112, +-112) (four mob-cap groups as move_a's walkers), from dusk (13000) through a night and a morning to 11800, VPS at
nice 10 while other jobs ran. `mob ms` = the server tick's `mobs` part (tprof), per game second.

| mode | wall ms / game s | mob-tick ms / game s | inactive mob ticks / game tick |
| --- | --- | --- | --- |
| exact (switch off) | 129.7 | 70.1 | 0 |
| fast (SIM_ACT=1, R 48) | 56.1 | 18.8 (-73 %) | about 255 of about 430 mobs |

A second run of the same bench (the fastact tests built and run beside it, more load): exact 160.9 wall / 87.7 mob ms per game s, fast
100.7 / 34.6 (-61 %). The shorter night-only run (12000 ticks) gave 67.9 -> 23.5 mob ms (-65 %), wall 124.6 -> 70.8; with the four players at the spawn
(one cap group, 2400 ticks) 13.7 -> 6.5.

Mob counts per category over time (every 1200 ticks; three samples shown, the rest alike):

| tick (day time) | exact: Monster / Creature / Ambient / WaterAmbient / mobs beyond 48 | fast: same |
| --- | --- | --- |
| 2400 (15400, night) | 232 / 33 / 50 / 63 / 354 | 232 / 33 / 49 / 66 / 339 |
| 13200 (2200, morning) | 233 / 33 / 49 / 70 / 334 | 233 / 33 / 50 / 60 / 325 |
| 22800 (11800, day) | 232 / 33 / 48 / 71 / 313 | 234 / 33 / 51 / 65 / 316 |

Turnover and what bots meet (second run, 19 samples of 1200 ticks, the first excluded for turnover): mobs added per 1200 ticks
271.3 exact vs 270.8 fast, removed alike (the cap slots free and refill at the same rate); mobs within 48 blocks of a player (what
the bots meet, vanilla-ticked in both) 99.1 vs 102.6 on average (range 73-120 vs 90-120).

The monster cap is full in both (232-235 of the groups' cap) through night and day (surface undead burn, the caves refill the cap),
creatures and ambient equal, the water ambient within its own noise. The cap occupancy that decides natural spawning near bots is
unchanged. What remains in fast mode's mob time: the mobs within 48 blocks (vanilla), bats and water mobs (always active).

## Determinism and identity

- Switch off: `fastact_off_is_untouched` runs a 600-tick scenario (22 summoned mobs plus natural spawning, night then morning) and
  checks a hash of every mob's kind, position, velocity, yaw, health, fire, idle time, tick count, removal and next random draw and the
  level's random, recorded on main eb4fcebe before this unit (`0e324433fb22d26b`, 73 mobs). The whole tools/sim suite passes unchanged
  (`scripts/pc/gate.sh fastact 4`).
- Switch on: `fastact_deterministic` (same run twice = same hash, and it differs from off). No wall clock is read; the only random
  used is each mob's own, as before.

## Tests (`serve/mob/fastact.rs`, filter `fastact`)

`fastact_off_is_untouched`, `fastact_deterministic`, `fastact_range` (30 blocks active, 60 inactive, a spectator does not count, a
target wakes, horizontal distance only, resume in step), `fastact_inactive_far_mob_despawns` (beyond 128 at once; at 60 by the idle
draw after > 600 idle ticks, mostly inactive), `fastact_far_undead_burn_by_day` (on and off: set on fire and burnt to death), `fastact_wake_every_k` (K = 21: 20 full ticks
in 420),
`fastact_bench` (ignored).

## Open points

- Simulated CI, move_a (CI seed, 6138 ticks), staging ref `stage-fast-act` (decc20a5): switch off `[det] 1ab0a6c86238ab9d`, the
  same as main's last CI run of move_a (fc666178, `simci-1210-0445-fc666178-unl-ci`); `SIM_FAST=1` twice `[det] 431e4d6fc0b5c6e1`
  (facton1, facton2: repeatable, different from off); verdict 4/4 in 306 game s in all three. The CI test is too short to show the
  gain in wall time (61-73 s on vs 66 s off, load noise; its off `[prof]` at wall 60 s: srvTick 44.5 s, mobs 19.5 s). Open: a full
  move_a (`scripts/sim/seed_run.sh ... DIST=2000`, about 700 s wall) with `SIM_PROF=1`, off vs on, for the `[prof]` mobs share.
- Water mobs and bats stay fully active (about 120 of 430 mobs here); a swimming/flying idle variant could cut more.
- `SIM_ACT_WAKE` defaults to 0: the counts and turnover above show no need for wake-ups; its cost is not measured.
- A mob in the 32-48 block ring strolls as vanilla; a fresh far mob may go inactive before its first stroll (vanilla: < 1 stroll
  on average before its idle time reaches 100).
