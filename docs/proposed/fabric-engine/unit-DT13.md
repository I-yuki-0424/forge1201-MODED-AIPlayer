# Unit DT13: why bots died on the simulated CI after DT11, and which side was wrong

Unit DT11 gave the Rust server vanilla's own handling of a moving player (drowning, contact damage, the server's travel step); afterwards
move_a fell from 4/4 to 2/4 (MvW0 and MvS0 drowned) and move_b failed again. This unit found each cause, let the real server judge the same
packets, and fixed the side that was wrong. Result: move_a 4/4 and move_b 1/1 on the simulated CI, the other bot tests green, 56/56 player
scenarios identical in strict mode outside KNOWN_DIFF.txt.

## move_a: the bots drowned, and the real server drowns them the same way (bot fixed)

Trace (SIM_AIR_TRACE, NAV_TRACE; simci-1206-1503-ca3c3ec0-d13r3, -d13nav): MvS0's plan walked into a lake (`walk[-4,62,477]`, x 0 z 477,
water to y 52); with no key held the client sinks at its own terminal speed, v = v * 0.8 - 0.005 = -0.025 a tick. After 160 ticks with the
head wet the breath reflex fired and set the jump; the walk it interrupted ended `cancelled` at its next tick and the skill runner's end
released the body (runner.rs `finish` -> `release`: an empty frame, every key up), so the jump was gone the tick after it was set. The nav
then waited up to 15 s for the reflex (go.rs, 150 x 100 ms) while the bot sank on: air 0 at y 56, drowning damage 2 every 20 ticks, until
the nav's own surfacing (go.rs: in water and not on a node -> jump) started after the wait. MvW0 the same at x -375 (resting on the lake
floor at y 57). Before DT11 the server had no drowning, so the same sinking cost nothing.

The real server's verdict: `n3_dt13_mvs0` replays MvS0's own position packets (scripts/dt/streams/dt13_mvs0.txt, 360 ticks from its fall
into the lake to its first drowning damage, the lake rebuilt as a 3 x 3 shaft 11 deep); Air and Health are identical at every step on the
real Fabric 1.21.1 server (report-20261206-160828): it drowns the bot on the same tick. So the bot was wrong. Fix (rust/aipbot
work/bot/watch.rs `Breath`): the reflex holds the jump again at every pass of its 100 ms loop; test `dt13_breath_holds_the_jump_after_the_stopped_command_lets_go`.
Also on the server side (kept from the previous agent, vanilla): a player is told its own air supply (ServerEntity.broadcastAndSend also
sends a ServerPlayer its own entity data: mineflayer's oxygenLevel), and a respawned player starts with air 300, no motion, no hurt time
(PlayerList.respawn makes a new ServerPlayer); tests `dt13_own_air_supply_is_sent_to_the_player`, `dt13_respawn_restores_the_air_supply`.

## move_b: creepers, a vanilla mechanic the bot handled badly (bot fixed)

Trace (SIM_TRACE; simci-...-d13b1): no drowning, no fall, no suffocation. The bot reached the upper tunnels and died to creeper explosions
(damage_event type 8 `explosion`, 9.3 and then 10.3 health), with zombie hits (type 27 `mob_attack`) before. The fight reflex runs straight
away from a creeper; in the cave that ran it into a corner (x 23.3 z -56.3, both clamped by walls) where it jumped against the wall until
two creepers blew up next to it. These are vanilla explosions; what changed with DT11 is the world's random sequence (the two shoulder
draws a tick per player), so different mobs met the bot than before. Fixes (watch.rs `Fight`, tests `dt13_flee_from_a_creeper_by_a_free_way`):
when straight away is blocked (a wall or a drop of three, `way_free`), the bot runs along a free way of 16 that still gains 0.3 blocks and
keeps farthest from the nearest of the creeper and the other hostiles within 10 (`flee_yaw`, `hostiles_near`); with no such way (cornered)
it meets the creeper with the sword. Intermediate versions that also fled at arm's length or attacked whenever no way was free were worse
(more zombie hits in a stair tunnel) and were replaced. Pillaring was checked too: `n3_dt13_pillar` (jump, block set under the feet at
the top, landing, twice) is identical on both servers.

## Scenarios from realistic client streams (scripts/dt/catalogue_n3.py, `n3_dt13_*`)

| scenario | what | result |
|---|---|---|
| n3_dt13_mvs0 | MvS0's real stream into deep water until it drowns | Air, Health identical; exhaustion differs (KNOWN_DIFF) |
| n3_dt13_sink | sinking from the surface at the client's own speed, 360 ticks | identical after the fix below |
| n3_dt13_tread | treading water: the eyes bob 0.12 around the water's 8/9 height | identical after the fix |
| n3_dt13_swim | sprint-swimming under water across a pool and back | exhaustion differs (KNOWN_DIFF) |
| n3_dt13_dive | dive 2.3, stay 40 ticks, resurface, regain air | identical after the fix |
| n3_dt13_shallow | standing in water one deep | identical |
| n3_dt13_ladder_head | standing in a column of waterlogged ladders (head in a waterlogged block) | identical |
| n3_dt13_pillar | the bot's pillar step | identical |

Fixed in tools/sim (pmove.rs `player_fluids`, test `dt13_water_resets_the_fall_in_the_base_tick`): Entity.updateInWaterStateAndDoWaterCurrentPushing
resets the fall distance of a player touching water in every base tick, and the server's own travel step adds nothing back
(ServerPlayer.checkFallDamage is empty). The Rust server kept the client packet's 0.025 (real: 0.0).

Still different (tools/sim/dt/KNOWN_DIFF.txt): n3_dt13_mvs0 and n3_dt13_swim, foodExhaustionLevel 0.0002 / 0.002 apart from the first
step on: the real server counts the WALK_UNDER_WATER / SWIM exhaustion of the first move packet after the join when the eyes start under
water, the Rust server does not (it has no base-tick flags before the player's first tick). Where the real server gets the flags that
early was not traced (neither placeNewPlayer nor the teleport calls updateFluidOnEyes); it touches only a joining player's first packet.

## Results

- Simulated CI on the pushed branch (cb67a804, run d13all): move_a 4/4, move_b 1/1, mine_b, tags, place_a, place_b, container_b, build_t
  all pass. The finish check repeats it twice on the final commit.
- Differential test: 56/56 n3_ scenarios identical in strict mode outside KNOWN_DIFF (report-20261206-162001).
- Gate `scripts/pc/gate.sh dt13 2`: ok (3 tools/sim tests named dt13); rust/aipbot: 2 new tests in work/bot/watch.rs.
- Harness note: scripts/sim/ci.sh mounts `$HERE/node_modules` of the checkout it runs from; a worktree needs a symlink to the main
  checkout's node_modules (a leftover empty directory makes every test fail with `Cannot find module 'prismarine-nbt'`).
