# Unit b2pit: a pit box with surface water, an aquifer or lava is cleared (B2, mine_b)

REMAINING-WORK item B2, test mine_b (one Rust bot clears a 16 x 16 box to y -59, fluids included; required 100 %; B1 0/3, quiet rerun
2026-12-07 1/3). Branch `b2pit`, task TASK-20261206-093.

## Causes found (with evidence)

1. **The seal never used the temporary blocks on the test worlds.** `pit_lake::seal_item` (a port of pit.js `sealItem`) returned None
   in `only` mode: the test worlds set `TEMP_BLOCK=pumpkin`, which turns `only` on, so a bot with 128 pumpkins and no cobblestone or dirt
   yet (the first layers, or after the janitor tossed dirt, a junk item) had nothing to seal with. Every water rescue ended
   `0 filled (missing_item)` (`mine_b-b2q-1207-1629/mine_b-w5.log`: 18 times). `temp_item` in `only` mode already offers only the
   operator's block, so the early return was the whole fault.
2. **A fluid cell with no solid face was parked.** `pit::order_fill` leaves a fluid cell none of whose six neighbours is solid (water
   over deeper water: any pond more than one deep next to the dug cell) as `unsupported`, and the seal failed it with `invalid_target`
   "fluid with nothing to seal it against" (w5: 11 parked units, one per layer, each tried again by the layer gate). Vanilla places a
   block against a neighbour's face and a fluid cell is replaceable, so such a cell is reachable by filling from the nearest solid face.
3. **The layer gate held a layer behind a parked unit three rounds.** `check_layer_at` sent a STUCK unit back `LAYER_ROUNDS` (3) times
   with a growing hold, each round costing the unit's two failures: in w5 about 15 minutes per layer, 80 minutes for five layers, before
   "given up on" let the next layer open. The repair pass (`pit_maybe_finish` -> `requeue_stuck`, 6 quick passes then the auto repair)
   already retries STUCK units once the rest of the range is done.

## The change

- `pit::SEAL_MORE` (mossy cobblestone, coarse/rooted dirt, mud, calcite, dripstone block, basalt, blackstone, sandstone, terracotta,
  end stone ...) is tried after `SEAL_ITEMS` (kept as is: it is the harvest's argument in the JS parity logs); `seal_pick` is the pure
  choice; `seal_item` then asks `temp_item` in both modes.
- `pit::seal_bridge(w, f, avoid, max)`: the shortest chain of fluid cells (down first, then sides, then up) from `f` to a fluid cell that
  touches a solid block, in placing order; `seal_list` adds the chains of every unsupported cell after the plan's fill. Used by the unit's
  seal (`pit_unit::seal`, never into the dug cell or the bot's own cells; `bridged` counted in the unit's result) and by the water
  rescue's fill (`water::fill`). Bound `SEAL_BRIDGE` = 6 cells; only a cell no chain reaches is still `invalid_target`.
- The water rescue's fill harvests a block (as the seal does) before it gives up with `missing_item`.
- `pit::layer_rounds(state)`: the layer gate sends a STUCK unit back once (`LAYER_ROUNDS_STUCK`), a DONE unit with blocks left three
  times as before; a parked unit then waits for the repair pass, so a layer that cannot progress ends in bounded time with the unit's
  stuck reason recorded (ledger `stuck`), and the unit is retried after its neighbours are done.

## Tests

- `pit::tests::b2pit_bridge_builds_out_from_the_nearest_solid_face` (a 4-deep pond beside the dug cell: the chain rests on the wall under
  the dug cell, each cell has a face when placed), `b2pit_bridge_reaches_down_through_deep_water_and_stops_at_its_bound`,
  `b2pit_layer_gate_leaves_a_parked_unit_to_the_repair_pass`, `pit_lake::tests::b2pit_seal_pick_takes_what_the_dig_brought_first`.
- `tests/pit_runs.rs` (JS parity of runUnit): the units where the JS parked a fluid cell with no face (or whose Rust unit built a chain)
  are retired, the run is cut there (46 runs); 688 of 689 compared units exact, the one left over is the retired unit counted.
- pit_l3, pit_l4 unchanged and passing.
- Simulated CI (acceptance `b2test.sh b2pit b2pit 3 "mine_b move_b"`): see the summary of the unit for the run.

## What to look for in the next T26 mine_b run

- No `water rescue: ... 0 filled (missing_item)` while pumpkins are in the pack; pumpkins may now show up as seals around the box (they
  are registered `seal` temps; the end's seal clean and `toTerrain` handle them) and in `[temps] ... left` lines.
- No `invalid_target at seal: fluid with nothing to seal it against` except for a fluid cell more than 6 cells from any solid face.
- `layer N ... checked`: a parked unit is sent back once, not three times; then `job j1: K stuck units, repair pass i of 6` at the end.
- Not addressed here: `unreachable at expert_station: could not stand at the station` and `timeout at expert: 74 cells left` on the
  w5 surface layers (the expert's station choice over water), the dripstone and the aquifer of w4 (3 007 water cells) beyond the
  coffer-dam's size cap, and the dirty layers y 31/33 of B1 w5, which no check reported (the log has no record of them: the sweep found
  the units clean), so their cause is still unknown.
