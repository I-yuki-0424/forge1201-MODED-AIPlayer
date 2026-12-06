# Unit B1: move_b passes on the simulated CI (the bot keeps its food bar up, a walk finishes on the edge of its goal node, the fight never walks off a ledge)

`TASK-20261206-093` (behavioural inefficiency of the bot). After unit SIMDET, move_b (scripts/t26/move_b.js, seed 7909747904445256419: Cave0
climbs out of a cave 133 blocks deep, full of zombies, skeletons and a creeper, survival, no cheats) failed the same way on every run: on
28ddf8f8 it died at tick 2184 (fingerprint f360418f39cb79ee). Now it passes, with the same run every time (950097fb8d3b1b1c, 8096 ticks,
391 s game time, no death, no server move).

## 1. What the trace showed

Tools added for this (they stay, both are diagnosis only and change no packet):
- `SIM_TRACE=1` also prints the mobs' moves (`rel_entity_move`, `entity_move_look`, `entity_teleport`, `entity_destroy`) with their fields
  (`host/sim_front.rs`), so a script can follow every mob next to the bot's own position packets. Note: in `damage_event`,
  `sourceCauseId` is the attacker's entity id + 1 (protocol), and the type ids are the 1.21.1 damage_type order (`serve/mob/track.rs`:
  0 arrow, 27 mob_attack, 33 player_attack).
- `NAV_TRACE=1` (`CI_ENV="NAV_TRACE=1"`): the walker (`nav/go.rs`) prints each plan (steps with cells, partial or not) and each failed
  step with the blocks around the bot.

The death on 28ddf8f8 (tick 1900-2184): the bot pillars from y -16 up to y -11 into a room with five zombies and a skeleton. Health 20 but
**food 17 since tick 1199**: vanilla heals only from 18 food up, and the walk's `feed` ate at full health only below 15. Two arrows
(4 each), then three zombie hits (3 each) while the fight reflex fought the zombies in turn: 20 -> 0 with no healing at all.

After the food fix (section 2, first change) the bot survived that room but got stuck at y -5 for 95 s: the pillar step was cut by the
fight reflex (`interrupted`), which pressed forward towards a zombie 8 blocks below and walked the bot onto the edge of its last block (a
pumpkin, the bot's feet cell over air). The walker then planned "walk onto -8,-5,-18 (the pumpkin's top), pillar" again and again;
`move_to` planned from the support cell, got the one-node path whose node is the goal, found its feet cell not on the node and replanned
until `stuck` ("end of partial path"), four times in a row: the walk gave up `stuck` at tick 4116.

## 2. The decisions changed

| Where | Before | Now |
| :-- | :-- | :-- |
| `nav/go.rs` `feed` (`wants_meal`) | eat between steps when food <= 14, or hurt and below 18, or below 12 health and below 20 | eat when food < 18 (hurt or not), or below 12 health and below 20: a player keeps the bar topped up in a cave so it heals in the next fight |
| `skills/motion.rs` (`move_to`'s walk), `onto_goal_node` | on the last node of the path with the feet cell elsewhere: replan, same path, give up stuck | when the last node is the goal and the bot stands on the ground at its level within 1 block of its centre (on the edge of its floor): sneak onto the centre (at most 20 ticks) |
| `work/bot/watch.rs` Fight, `ledge_ahead` | chase any foe within 12 blocks, forward key on whatever lies ahead | no forward key when the cell 0.7 blocks ahead towards the foe is a drop of 3 or more: the bot waits on its pillar for the foe to come (it still hits within reach) |

Rules of the command stack kept: `move_to` finishes its own path (no remedy hidden; the node is its goal), the reflex only declines a move.
Unit tests: `b1_feed_keeps_the_food_bar_at_18_even_at_full_health` (nav/go.rs), `b1_the_edge_of_a_pillar_top_counts_as_the_node_to_step_onto`
(skills/motion.rs), `b1_the_chase_stops_at_a_ledge` (work/bot/watch.rs).

## 3. Results per CI test (simulated CI, `REF=origin/b1-move-b`, two runs each, fingerprints identical between the two runs)

| Test | Before (28ddf8f8) | After (b5576e51) |
| :-- | :-- | :-- |
| move_b | FAIL, death at tick 2184 (f360418f39cb79ee, 3176 ticks) | PASS x2 (950097fb8d3b1b1c, 8096 ticks) |
| move_a | PASS 4/4 (0658fa8874d61454) | PASS 4/4 x2 (same fingerprint) |
| mine_b | PASS (5bc6e0083fee4811) | PASS x2 (same) |
| tags | PASS 2/2 (b63c41a4f807d5a3, 628 ticks) | PASS 2/2 x2 (9996da3e6fd7b2d8, 628 ticks: a meal more) |
| place_a | PASS 4/4 (1d04d745f8a72944) | PASS 4/4 x2 (same) |
| place_b | PASS (7c9fba404d62ad35) | PASS x2 (same) |
| container_b | PASS (5d658062ba532b25) | PASS x2 (same) |
| build_t | PASS (70a0cfa1b293ac39) | PASS x2 (same) |

place_c and build_ci were not run (another session's). Gate on the PC: fmt, clippy -D warnings, the lib/bin tests, host_sim,
host_service, work_reflex_l4, nav_experts_unit, work_bot_l4.

## 4. What is left

- move_b leaves one temporary block (pumpkin at -8,-6,-18, `tempScanLeft 1`, `sweptLeft 1`): the top of the pillar the fight cut. The
  test does not count it; TASK-075's rule (none may be left) does. The walk's sweep at the goal is 48 blocks but the block is about 80
  below the surface: removing it needs the walker to break its own pillar top before it leaves that cell (the next plan starts from it).
- The fight reflex still chases archers within 12 blocks on level ground; the bot survived here by healing (food >= 18) rather than by cover.
  Cover (digging into the wall, a block behind, the night shelter's dig-in reused when the damage rate outpaces healing) is the next step if
  another cave kills it; nothing in this run needed it.
- One seed: on real worlds (T26 suite) the rate is unmeasured.
