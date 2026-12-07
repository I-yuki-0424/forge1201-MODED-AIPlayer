# Unit B2FIGHT: the fight reflex against shooters (skeleton, stray, bogged, pillager, drowned with a trident)

The Rust bots' fight reflex no longer chases mobs that shoot: it fights one only within a short dash, takes the bot to cover when it is low and being shot (or swimming near a trident), and otherwise leaves the bot to its walk.

## Cause (evidence)

- T26 move_a on Normal (REMAINING-WORK B1/B2, quiet rerun 2026-12-07): MvN2 "was shot by Skeleton", MvN3 "was impaled by Drowned" (a thrown
  trident, 239 s in, y 91 near spawn). REMAINING-WORK B2: "the fight reflex still chases archers on level ground".
- The decision is the reflex watcher's `foe()` (`rust/aipbot/src/work/bot/watch.rs`; the walk in `nav/go.rs` gives way to it through
  `Rules::preempt` and replans after). Before the unit, a bot hurt in the last 2.5 s took the nearest hostile in sight within 12 blocks as its foe,
  whatever kind it was, and state 3 of the fight sprinted at it. Vanilla 1.21.1 (`/mnt/data/forgeaip-play/vanilla/1.21.1/src`):
  - skeleton/stray: `RangedBowAttackGoal(this, 1.0, 20, 15.0F)`, `getAttackInterval()` 40 ticks on Normal; the goal strafes and backs off
    inside 0.75 of its radius, so the chase across open ground never closes;
  - bogged: same goal, 70 ticks; pillager: `RangedCrossbowAttackGoal(this, 1.0, 8.0F)`;
  - drowned: `DrownedTridentAttackGoal(this, 1.0, 40, 10.0F)` only with a trident in the main hand (8 damage a throw); by day its target goal
    takes a player only when the player is in water (`Drowned.okTarget`).
  A drowned with a trident was not a foe at all beyond 12 blocks or above 6 blocks, and a swimming bot near one had no answer.

## The change

- `rust/aipbot/src/work/bot/ranged.rs` (new, pure): `shooter(name, held)` with the vanilla radii and cooldowns; `answer(shooter, look)` →
  `Fight` (melee mobs: the watcher's old rules unchanged; a shooter within `DASH` = 4 blocks), `Away` (in sight within range + 2 and either
  hurt with health <= `LOW_HP` = 12, or a trident drowned while the bot is in water), else `Walk` (not a foe: the walk goes on);
  `cover_cell` (the nearest standable cell within 8 whose body and head points the shooter's eye cannot see: a block between or a step down
  behind terrain; at most 3 blocks closer to the shooter, never within a dash of it); `hidden`, `clear`.
- `watch.rs`: `foe()` judges each mob through `answer` (the entity's main-hand item read from its equipment); `Foe.away`. In the fight an
  `away` foe is not chased: the bot runs to the cover cell (recomputed when it is seen there), stands still on it, and once out of sight and
  still at or below `HOLD_HP` = 16 it stays and eats (at most three meals) until healed or 20 s; no meal in a shooter's sight. In water by a
  trident it swims straight away with jump held. No cover near: the reflex lets go and shooters are left to the walk for 3 s (`QUIET_MS`),
  because a flee across open ground only kept the bot in range longer (seen on the simulator, below). Creeper and melee code paths unchanged.
- Deterministic: no clock or random beyond what the reflex already read.

## Tests

- Unit (`--lib`, names contain `b2fight`): `ranged.rs` shooters from the vanilla goals, melee vs shooter by distance, low and shot, line of
  sight, trident in water, cover behind a wall piece / in a ditch / none on open ground; `watch.rs` the watcher with spawned entities
  (equipment packet for the trident): no chase of an archer at 12 blocks while a zombie at 8 is still fought and an archer at 3 is,
  low and shot → runs to the cover cell, open ground → no reflex, a wall between → no reflex, swimming 8 blocks from a trident drowned →
  away with jump held, bare-handed drowned → nothing, trident drowned with the bot on land → nothing.
- Simulator (`tests/b2fight_sim.rs`, `b2fight_walk_past_an_archer_and_a_trident_on_the_simulator`): operator `move_to` 62 blocks (travel)
  on a walled floor past a skeleton 9 blocks beside the way and a trident drowned in a channel 4 blocks beside it: arrives in 277 ticks,
  lowest health 16, no death. The main-branch watcher on the same scenario (one skeleton, no walls) also arrived, in 451 ticks (it chased and
  killed the skeleton, lowest 14.8): the single-archer scenario shows the time lost, not a death.
- `work_reflex_l4` (reflexes on the JS corpus) still passes; clippy clean.

## Limits and what to look for in the next T26 run

- Three skeletons roaming an enclosed 70 x 35 floor still killed the bot on the simulator (each one's cover is another's open side; the
  walls also pinned it). Natural terrain gives more cover; a temporary block placed as cover is not done (the brief's last option).
- The guard of the jobs (`guard.rs`, mining) is unchanged: it still defends against a shooter within 20 blocks with the `fight` command.
- In move_a/move_b logs: `reflex` events with `kind fight` against `skeleton`/`drowned` should be rare and short; deaths "shot by Skeleton"
  / "impaled by Drowned" should not recur; look for long holds (a bot standing behind cover up to 20 s while low) and for "segments without
  progress" right after a fight (a walk that returns into the same archer).

## Harness

- `scripts/sim/ci.sh` writes the history to `CI_HOME` (the same line as unit b2nav), so the acceptance script finds `simci-b2fight/history.jsonl`.
  The first acceptance run (de3f6f47) appended its line to the main simulated CI history (`t26/out/simci/history.jsonl`, line
  `1207-2001-de3f6f47-b2fight-de3f6f47`), as b2nav's and b2pit's first runs did; left there.
- Acceptance `b2test.sh b2fight b2fight 3 "move_a move_b"` on 7f9a199d: fmt, clippy, lib 264/264, 9 tests named b2fight pass; simulated CI
  move_a 4/4, move_b 1/1 (was 0/1 in the history it was compared with).
