# Unit b2pittwo: a pit job ends only with its box clean, and seals outside the box are not temporary blocks (B2, mine_b)

REMAINING-WORK item B2, test mine_b (one Rust bot clears a 16 x 16 box to y -59, every block, fluids included; required 100 %). Follows unit
b2pit (`unit-b2pit.md`). Branch `b2pit2`, task TASK-20261206-093. Measured before the unit (2026-12-07 23:00, run `mine_b-b2v-1207-2152`):
0/3. w4 and w5 finished (43 and 34 min) with 4 and 3 dirty layers; w6 timed out at 80 min with 92 pumpkins left around the box.

## Causes found (with evidence)

1. **The layer note's y was wrong, and the "given up on" units are dirty layers.** On the expert method a unit is a band of two layers
   (`unit_cells`: top - band * layer), but `check_layer_at` printed `top - layer`. Converting: w4's "layer 51 (y 42)" is the band y -9/-10
   (dirty y -10); w5's layers 12 and 14 are y 40/39 and 36/35 (dirty y 39 and 35). So every given-up unit left its blocks for the grader.
   The gate gave up after its rounds and nothing tried those cells another way.
2. **Cells left on purpose were never checked again.** `cell_state` (the layer gate, the audit, the final sweep) skips `accepted` cells:
   floaters (`stands_on_floater`), a block the bot stood on (`supports_body`), and an expert band's "floating supports". Those are blocks
   the grader counts. No check reported w4's y 11, 29, 43 or w5's y -40, which fits cells that no check could see. This cause is inferred:
   the log has no record of those layers.
3. **Seals outside the box took pumpkins first.** `seal_item` falls back to the operator's temporary block as soon as the pack has no dug
   block, and only tries a harvest when even that is missing. In w6 the lava lake at y -54..-56 took about 300 pumpkins (`temps` 6 -> 312
   between minutes 40 and 48). Because the job never finished, `to_terrain`, which swaps them for rubble at the end, never ran.
4. **"not_confirmed at seal"** (w6 u34 and u35, target `5,4,-1` in the ring, `tried 3` after the router moved the bot for line of sight):
   three aimed clicks were not confirmed. The log does not say why. The blind click (the support's cell and face named, no crosshair,
   no entity on the ray) was only tried for `unreachable`/`not_visible`/`stuck`/`precondition_failed`.

## The change

- `pit::unit_left` / `cell_left`: the grader's rule per unit (any loaded, breakable block that is not air, `accepted` and fluids
  included). `pit::leftover_targets`: the checks' cells plus the accepted ones still standing, without fluid.
- `pit_job::Leftover` + `leftover_at`: a leftover pass that uses the tree pass's machinery. A cell low over its ground is mined directly.
  Otherwise the bot pillars up a column beside it. The cell under the bot's feet is never mined. Bounds: 90 s and 64 cells per pass.
- Layer gate (`check_layer_at`): a DONE unit that is out of rounds, or has only accepted cells left, gets the leftover pass once
  (key `region:u:left`) before it is given up. At that moment the floor under the band is still there. Mined cells leave `accepted`.
  The note now gives the band's real y, the first unit's cells, and how many blocks the leftover pass mined.
- Final sweep (`look`): the same pass once more (key `:end`) for a unit with accepted cells, or one about to be given up.
- Job end (`end`): `box_left` scans the whole box by the grader's rule (256 cells max). Whatever it finds goes to the leftover pass before
  `to_terrain`. `endReport.boxLeft` is the count left after that pass.
- Seal material by position (`pit_lake::seal_choice` / `seal_item_at` / `in_pit_box`):
  - Inside the box, the choice is unchanged: a dug block, else the temporary block. The layer's dig mines it later with the rest.
  - Outside the box, a dug block first. Then one harvest. The temporary block only after that harvest has been tried. A failed harvest is
    not repeated in the same fill or seal.
  - This applies to the unit's seal and to the lake fill. `to_terrain` still swaps any temporary block left in the ring at the end.
- `pit_unit::place_at`: a seal not confirmed after three aimed clicks gets the blind click.

## Tests

- `pit::tests::b2pittwo_a_unit_is_finished_only_when_every_cell_is_air`: a stone the unit left on purpose and a water cell count, air
  does not, and unloaded and unbreakable cells are not counted. The leftover targets are the stone and the support, not the water.
- `pit_job::tests::b2pittwo_box_scan_finds_every_block_left`: the end scan finds a stone, a pumpkin and water in the box, and nothing
  outside it.
- `pit_lake::tests::b2pittwo_seal_material_by_position`: the box and the ring, a dug block anywhere, the temporary block inside, a harvest
  before it outside.
- `tests/pit_runs.rs` (JS parity of runUnit): a run is cut where the JS sealed a ring cell with a pumpkin and the Rust harvests first
  (retired, deliberate); at least 600 units are still compared exactly. pit_l3 and pit_l4 pass unchanged.
- Not done: a Rust-server scenario (a box with a lava pocket at the bottom). The pass reuses `clear_trees` and the place command
  unchanged. The acceptance's simulated CI covers mine_b (top 8 layers) and move_b.

## What to look for in the next T26 mine_b run

- `layer N (y Y) ... given up on ..., M mined by the leftover pass, cells [...]`. The y is now the band's top, and the cells show what
  the unit left. Check those cells against `firstDirty`.
- `endReport.boxLeft` in the job view (0 expected). If it is above 0 while layers are dirty, the cells are out of reach of the pass:
  either high over an empty pit or held back by fluid (`holds`). That would point to mining from the band below, which this unit does
  not do.
- Fewer pumpkins in the ring (`[temps] ... left`). Lake fills there should use cobbled deepslate when a harvest finds some.
- w6-like boxes: the 40-minute stall at the bottom lava lake (unit leased, `pending 2`, 2 stuck) is NOT explained by this unit. The log
  has no unit lines for it. Run with the unit trace to find it.
