# Unit b2mbwater: mine_b's dirty layers and coast timeouts: deep leftover columns at the pit's end, and where the end floods a finished box (B2, mine_b)

REMAINING-WORK item B2, test mine_b. Task TASK-20261211-095, branch `b2mbwater`, staging ref `stage-b2mbwater`.
Measured only on the Rust server, in sweeps on the owner's PC (`@pc`). The baseline is `sweep-t095-b2ex` (main de4eb725, exact, plan
b2plan-1210b.txt): mine_b 17/30. Failures this unit had to look at:
- `dirty layers`: real-mnb-q4, mine_b-s002, s011, s015;
- `state timeout`: real-mnb-r6, t4, mine_b-s010.

## Diagnostics added (inert, kept for the next unit)

- `scripts/t26/mine_b.js` `BOX_DIFF=1` (harness, needed by this unit; diagnostics only).
  - Every 2 game minutes it logs the box cells that hold a block or fluid and were air at the previous look, with the time.
  - It reads the bot's chunks through the work service, as the existing `dirtyCells` read does.
- `rust/aipbot` `PIT_TRACE=1`.
  - Each block the end's passes break (the temps clean, the seal cluster, the lake blocks) goes to stderr with the kinds of its six
    neighbours.
  - Each end's report goes there too: the harness keeps only the last end's report, and an end that floods the box runs again after
    the range check.
- Both are inert. On four lines in `SIM_FAST=1`, `[det]` with them equals `sweep-t095-b2fast` (s002, s010, s011, s015).

## Causes found (evidence from the line logs)

1. **q4 (and s016): a cell left high on the wall is out of every column's reach at the end.**
   - The end's leftover pass (`leftover_at`, the tree pass machinery) looks for standing ground at most 64 cells under the target.
   - q4's cells 10,17,12 and 0,43,14 are 76 and 102 blocks over the finished floor (y -60).
   - So no column was ever tried (`"why":"no standing column"`), and the pillar stages stopped at 40 x 2 levels.
2. **s002, s011, s015 (exact) and s015 (fast): the end floods a finished box.**
   - The box is clean when the ledger finishes. `BOX_DIFF`: s002 had 3 cells left at 113-123 min, s015 4-5 at 146-160 min.
   - The end's seal pass then breaks seal/rescue/lake blocks; water appears at the box floor one or two minutes later.
     - s002: at 125 min along z -17, down the wall column 78,*,-17.
     - s011: down 511,*,-95 from the y 58 seals.
   - The range check sends 24-48 units back (`done` 66 -> 30). The bot then works in the flood (rescue, falls) until the time limit,
     or finishes with water in the bottom layers.
   - `PIT_TRACE` names the breaks. s011: six rescue/seal blocks at y 58 inside the box (508-511, -95..-92), all six neighbours air at
     the time. s002: 40 ring blocks (x 80, z -16, z -33, y 6-42) and the in-box seal 78,13,-17.
     - Each passed `holds_nothing_back` (no fluid beside or over it) when it was broken.
     - Which cell let the water in is not identified. Water ran into cells the bot's view showed as air beside nothing wet.
   - The existing `reseal` sees the leak (`leaks 1`) but fills nothing (`filled 0`).
3. **s010: flooded during the last units at the bottom, not at the end.** At 119 min a deep aquifer under the box floor came in
   (`BOX_DIFF`, water and lava at y -59..-50). This is the unit-level lake fill, out of this unit's diff.
4. **r6, t4: ocean/coast boxes.** The box top is the sea surface (63/64). In 240 min no unit is done: u0 times out, u1..u3 park at
   `fill_above`, and the water rescue repeats. The real server fails them the same way (B2-FITNESS). Not attempted.

## The change

- `work/jobs/pit_trees.rs`:
  - `ground_within` / `columns_within` take the depth: 64 for the tree pass, unchanged.
  - `TreeOpts` gets `depth` (64) and `stages` (40); the defaults are the old constants.
- `work/jobs/pit_job.rs` `leftover_at(.., deep)`: the job's end calls it with `deep = true`.
  - Columns may stand on the floor of the whole box: depth = box height + 2, stages to match, time 300 s (`LEFTOVER_DEEP_MS`).
  - The layer gate's pass (`deep = false`) is unchanged.
- Tried and reverted (negative results, same sweeps):
  - **The end's seal pass breaking only seals inside the box** (ring seals kept as terrain). No line changed outcome:
    `b2mbwater-1`, s002/s011/s015 still failed, and the flood still came from in-box seals.
  - **`reseal` filling only the leak's level, then waiting up to 60 s for the box to drain.** `b2mbwater-2`: `filled 0, left 1` on
    s002 and s011, as before.
  - **A water guard in the deep pass.** First fill the fluid beside a target, then leave a target that still has fluid beside or over it.
    - Three variants: every cell and any fluid with the lake component (`b2mbwater-g`), far cells only with an exact ring fill (`-h`),
      and every cell with fluid outside the box (`-i`).
    - None beat the plain deep pass on the 15 lines; s015 still floods.
    - `-g` broke q6: the component fill grew into the box's own fluid (537 cells, `capped`) and 222 cells were held.

## A/B on equal seeds (Rust server, exact, plan `/mnt/data/forgeaip-play/t095/b2mbwater/final.txt`)

| line | before `sweep-t095-b2ex` (de4eb725) | after `sweep-b2mbwater-f` (5c6ecfd6) | `[det]` | game s before / after |
|---|---|---|---|---|
| real-mnb-q4 | dirty layers | **ok** | differs | 5674 / 5734 |
| mine_b-s016 | dirty: temp blocks left | **ok** | differs | 9646 / 8434 |
| mine_b-s002 | dirty layers | dirty layers | differs | 9804 / 10956 |
| mine_b-s011 | dirty layers | dirty layers | equal | 8200 / 8200 |
| mine_b-s015 | dirty layers | died: hit the ground too hard | differs | 9804 / 14418 |
| mine_b-s010 | state timeout | state timeout | equal | 14418 / 14418 |
| mine_b-s007 | dirty: temp blocks left | dirty: temp blocks left | equal | 5382 / 5382 |
| real-mnb-q5, q6, r5, t5 | ok | ok | equal | |
| mine_b-s000, s004, s012, s019 | ok | ok | equal | |

Rate on these 15 lines: before **8/15**, after **10/15**. On the full plan that is 17/30 -> 19/30 (63 %), assuming the 15 lines not run
are unchanged; the deep pass only runs at the end with cells left.

- **q4 and s016 are fixed by the deep pass.**
  - In the `PIT_TRACE` runs of the same pass, q4's end pillared 170 levels and mined its 2 cells (`boxLeft 0`).
  - s016's end pillared 118 levels and mined 2 cells, then 1.
  - No pillar block was left: `[temps] 0` on both.
- **`[det]` is equal on 11 of the 15 lines.** These are the lines whose end had nothing out of reach, so their packets are unchanged.
- **s015: the failure class changed from dirty layers to a fall death; the line fails either way.**
  1. The end's seal pass broke nine seals at y 31 inside the box.
  2. The deep pass then reached and mined a cell at y 31 that the old pass could not reach (pillar 86 levels).
  3. The box flooded, and the range check sent 45 units back.
  4. The bot fell 40 blocks at 14.8,29.8,55.4 while reworking a unit at y 30.
  - The flood is class 2 above, not the pillar: the death is in unit work, which is unit b2mbfall's area.
  - With the guard (`-g`) the same cell was held and the line ended `dirty layers` with one cell, as before.
- No other new failure class.
- r6 and t4 were not rerun. They time out, and a timed-out pit ends through the wrap path (`end` with `wrapping()`), which never calls
  `leftover_at`.
- `SIM_FAST=1` was used only for the diagnostic runs (`b2mbwater-d0`, `-d1`). Every A/B above is exact.

## Open points

1. **The end's flood (s002, s011, s015) is the largest class left in mine_b's dirty layers.** It also turned s015 into a fall death
   once the deep pass reached one more cell.
   - The local test of the break (`holds_nothing_back`) passes on every block whose break preceded the water.
   - Next step: right after each break of the seal pass, dump the highest fluid cells in box +-2 (water only runs down or sideways, so
     the top one is the inlet). Then refill that inlet and not the broken cell.
2. **s010: a deep aquifer under the floor** floods the last units (unit-level lake fill).
3. **r6, t4: ocean boxes** never finish a unit. A coffer-dam of the whole ring before the first layer would be needed. Both fail on
   the real server too.
4. `SIM_FAST=1` is not equivalent on these lines (q4 passes and s011 fails differently than in exact): judge mine_b in exact.
