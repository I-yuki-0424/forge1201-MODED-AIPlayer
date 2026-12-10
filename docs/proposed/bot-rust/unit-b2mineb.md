# Unit b2mineb: mine_b's finished-but-dirty pits, a fall through a gravity column, and water let back in at the end (B2, mine_b)

REMAINING-WORK item B2, test mine_b (one Rust bot clears a 16 x 16 box to y -59, peaceful, LIMIT_MIN 240 game minutes; required 100 %).
Task TASK-20261211-095, branch `b2mineb`, staging ref `stage-b2mineb`. Measured only on the Rust server (sweeps on the owner's PC, `@pc`).

## Lines and seeds

Fifteen mine_b lines, plan `/mnt/data/forgeaip-play/t095/b2mineb/plan.txt`. These are the nine lines that failed in `sweep-b2b`
(r6, t4, s013, s014, t6, s010, q5, s002, s018), plus six guards: r5 (the old rescue-loop seed), q6 and s017 (heavy fluid), and q4, r4, t5
(dry). Each line runs the full test (240 game minutes, CAP=60 wall minutes). The baseline is `sweep-b2mineb-0`: main fa36159f plus a
diagnostics-only harness commit.

## Causes found (evidence from the line logs)

1. **The grader under `BOT_RUNTIME=rust` counted natural chests as dirt (harness).**
   - Owner ruling of 2026-11-28 (`scripts/t26/fixtures_kept.js`): a box or bed that `mine` refuses is a fixture, not dirt.
   - `mine_b.js` asked the JS `refusal()` with the proxy bot object. Under Rust that object has no skill options, so the answer was
     always "not refused".
   - q5's only dirty cell was `[28,-40,6,"chest"]`. s018 had two chests at y 0 (new `dirtyCells` diagnostics).
   - The Rust bot itself does refuse them (`HostSite::fixture`). Its leftover pass then pillared 92 blocks trying to reach them
     (`leftover.risen 92`, "no progress from the columns") and left a pumpkin at the bottom (s018 `temps 1`).
2. **The leftover pass's movement blocks stayed in the box.**
   - The end-of-job leftover pass (unit b2pittwo) pillars and bridges after the movement-temps clean has already run.
   - q4 left a cobblestone at `0,-16,15` and a pumpkin beside it. s018 left a pillar pumpkin at `-102,-58,-400`.
3. **A ring seal broken at the end let water back into a finished box.**
   - `endReport.seals.heldBroken` (new) names the cells: q6 broke `16,6,0`. Water then ran down the box wall from y 2 to -9 *after*
     the box scan (`boxLeft` 0, `firstDirty` -9..2).
   - s002 broke `18,16,-1` and five seals at y 12 inside the box. The bottom 12 layers were water at the grade.
   - The holds-back test (`holds_nothing_back`: no fluid next to the block) was made before the NAV trip to the block, and for a
     cluster before any block of the cluster was broken.
4. **Falls (t6, s010, s014; s017 in the baseline).** NAV trace of t6 (`sweep-b2mineb-tr1/lines/t6-trace`):
   - The bot crossed the band at y -1 on bridge blocks over a cave.
   - It fell 34 blocks at `-206.78,-3.11,142.11`.
   - The trace shows no failing step and no planned drop. The cell that went from under it is not identified: the new "last dug"
     note stayed empty (open point 1).
   - s017's fall is gone after change 1 (below). Which part fixed it, the gravity column or the fixture cells, is not separated.

## The change

- `work/jobs/pit_live.rs` `supports_body_at` / `step_off_support_at`:
  - The "is the body held without this cell" test now also removes the gravity blocks stacked on the cell (`falling_column`: sand,
    gravel ... up to the feet).
  - A bot on gravel over a cave is held by the gravel only while the cell under it stands.
- `work/jobs/pit.rs` `cell_left`:
  - A box or bed is not a cell left (`options::is_box` / `is_bed`, the same rule as `HostSite::fixture`). The pit never places one.
  - No pass goes after a natural chest any more.
- `scripts/t26/mine_b.js` (harness, needed by this unit): the fixture test asks the Rust work service's `isFixture` under
  `BOT_RUNTIME=rust`. The JS path is unchanged.
  - Diagnostics only: the job's `endReport` is now taken from the job detail (it was always null under Rust).
  - Also diagnostics: the first dirty cells (bot view, at most 3 layers x 12 cells) go to the result JSON (`dirtyCells`) and the log.
- `work/jobs/pit_job.rs` `end`:
  - After the leftover pass, its movement blocks are cleaned once more (`afterLeftover`).
  - After the seal pass, `reseal` waits 6 game seconds and checks the seals broken in that pass (`heldBroken`). Those that now hold
    fluid are filled again with the lake fill's material rule. It then waits 6 s for the flow in the box to drain (`resealed`).
  - Tried and removed (negative result): `clean_temps` asking again whether a seal holds fluid back after the NAV trip and before each
    block of a cluster (c1710097). It changed no outcome: b2mineb-1 -> -2 equal, and the ablation 400e136f (b2mineb-4, 14 lines) gives
    the same outcome as b2mineb-3 on every line, `[det]` equal on 13 of 14 (s014 differs mid-run and dies in both). Only its
    `heldBroken` bookkeeping is kept, because the reseal uses it.
- Diagnostics: the fall reflex note gets `(last dug x,y,z)` from `act::Digger::last_dug`. No packet changes.

## A/B on equal seeds (Rust server, same 15 lines)

| line | `sweep-b2b` (952a5d08, older main) | before `b2mineb-0` (4a7d74c8 = main + diagnostics) | after support/fixture/leftover `b2mineb-1`/`-2` | after reseal `b2mineb-3` | final: re-ask removed `b2mineb-4` (400e136f) |
|---|---|---|---|---|---|
| real-mnb-q4 | **ok** | finished, dirty -16,17,43, 1 temps | finished, dirty 17,43 / finished, dirty 17,43 | finished, dirty 17,43 | dirty 17,43 |
| real-mnb-q5 | dirty layers | finished, dirty -40 | **ok** (77 min) / **ok** (77 min) | **ok** (77 min) | **ok** |
| real-mnb-q6 | **ok** | finished, dirty -6,-5,-4... | finished, dirty -9,-8,-7... / finished, dirty -9,-8,-7... | **ok** (128 min) | **ok** |
| real-mnb-r4 | **ok** | **ok** (105 min) | **ok** (104 min) / **ok** (104 min) | **ok** (105 min) | **ok** |
| real-mnb-r5 | **ok** | **ok** (132 min) | **ok** (132 min) / **ok** (132 min) | **ok** (132 min) | **ok** |
| real-mnb-r6 | timeout | timeout, dirty -59,-58,-57..., 108 temps | timeout, dirty -59,-58,-57..., 108 temps / timeout, dirty -59,-58,-57..., 108 temps | timeout, dirty -59,-58,-57..., 108 temps | timeout |
| real-mnb-t4 | timeout | timeout, dirty -59,-58,-57..., 128 temps | timeout, dirty -59,-58,-57..., 128 temps / timeout, dirty -59,-58,-57..., 128 temps | timeout, dirty -59,-58,-57..., 128 temps | timeout |
| real-mnb-t5 | **ok** | **ok** (80 min) | **ok** (80 min) / **ok** (80 min) | **ok** (80 min) | (not run) |
| real-mnb-t6 | died (fall) | died, dirty -59,-58,-57... | died, dirty -59,-58,-57... / died, dirty -59,-58,-57... | died, dirty -59,-58,-57... | died |
| mine_b-s002 | dirty layers | timeout, dirty -59,-58,-57... | finished, dirty -59,-58,-57... / finished, dirty -59,-58,-57... | finished, dirty -59,-58,-57... | dirty -59.. |
| mine_b-s010 | died (fall) | died, dirty -59,-58,-57... | died, dirty -59,-58,-57... / died, dirty -59,-58,-57... | died, dirty -59,-58,-57... | died |
| mine_b-s013 | timeout | died, dirty -59,-58,-57..., 128 temps | died, dirty -59,-58,-57..., 128 temps / died, dirty -59,-58,-57..., 128 temps | died, dirty -59,-58,-57..., 128 temps | died (drowned) |
| mine_b-s014 | timeout | died, dirty -59,-58,-57..., 31 temps | died, dirty -59,-58,-57..., 31 temps / died, dirty -59,-58,-57..., 31 temps | died, dirty -59,-58,-57..., 31 temps | died |
| mine_b-s017 | **ok** | died, dirty -46,-42, 3 temps | **ok** (149 min) / **ok** (149 min) | **ok** (149 min) | **ok** |
| mine_b-s018 | temps left | finished, dirty -58,0, 1 temps | **ok** (97 min) / **ok** (97 min) | **ok** (98 min) | **ok** |

Rate: before **3/15** (20 %, Wilson 7-45 %), after b2mineb-1 6/15, b2mineb-2 6/15, after the reseal (b2mineb-3, commit 544c825b) **7/15** (47 %, Wilson 25-70 %). Failure classes before: died (fall) 4, state timeout 3, dirty layers 2, temp blocks left 2, drowned 1; after: died (fall) 3, dirty layers 2, state timeout 2, drowned 1, temp blocks left 0. No new class. Fixed lines: q5 and s018 (chest = fixture; s018 also the leftover pass's pillar), s017 (its fall is gone), q6 (the ring seal 16,6,0 refilled: no water in the box at the grade). `[det]` in b2mineb-2 and -3:
- Equal on nine lines: q4, q5, r5, r6, t4, t5, t6, s013, s017.
- Different on six: s002, q6, r4 and s018 (a seal was broken at their end: the 6 s wait); s010 and s014.
- s010 and s014 differ from t=120000 and t=271200, i.e. mid-run. Inferred, not checked: their ledger reported finished once, the end
  ran, and a range check reopened units (in sweep-b2b s010's `done` fell from 61 to 17). Both died in both sweeps. s002 found its leak (`resealed.leaks 1`) but the fill placed nothing (`left 272`): the leak is a lake held by seals inside the box (open point 4).

**The A/B of the final code tree** (400e136f; only this page is committed after it) is `sweep-b2mineb-4` against `sweep-b2mineb-0`
on the same 14 lines (t5, a dry guard that passes in every sweep with the same `[det]`, left out): before 2/14, after **6/14**.
Failure classes after: died (fall) 3 (t6, s010, s014), dirty layers 2 (q4, s002), state timeout 2 (r6, t4), drowned 1 (s013).

**Against the older baseline `sweep-b2b`** (952a5d08, the same seeds) the gain is smaller: 6/15 there, 7/15 here counting t5.
- q4 passed in sweep-b2b and fails here (dirty layers 17, 43). s013 timed out there and drowns here: "died: drowned" is not a
  class in sweep-b2b.
- Both already fail the same way in b2mineb-0, before any change of this unit. Inferred: drift on main between 952a5d08 and fa36159f,
  not this unit. Unconfirmed: `sweep-t095-exact/` (main fa36159f, exact mode) did not exist when this page was written, and
  4a7d74c8 also changes `mine_b.js` (diagnostics only).
- q5 and s018 went green partly through the grader: natural chests now count as fixtures under `BOT_RUNTIME=rust` (owner's ruling of
  2026-11-28), not only through bot behaviour. s018's leftover pillar is the bot part.

Other tests:
- `mine_a-s003` gives the same `[det]` (bd76e3b146a95d21) on main 2b2e9f6d and on this branch (sweeps `b2mineb-ma0`, `b2mineb-2`).
  The changes outside the pit are a JSON field of the fall reflex event and a field of the digger; neither sends a packet.
- mine_a, move_b and place_b do not run the pit code.

## Open points (what is left of mine_b)

1. **Falls (t6, s010, s014): the largest class left.**
   - The bot walks the band on bridge blocks over caves and drops 34-40 blocks.
   - The "last dug" note was empty in both falls, so the cell that went was not dug by this bot's digger. Inferred: a bridge or
     pillar block taken away (the walker's `unlay` or a temps clean), or a band cell mined by a path that is not `act::Digger`.
   - Next step: log the cells under the body at the fall reflex, as a tick-delayed snapshot.
   - Neither the fall guard nor the pit's support test models "my bridge block is removed by my own clean".
2. **Coast and ocean boxes (r6, s013, t4): `state timeout`.**
   - Zero or few units done; the water rescue repeats for the whole run ("to the shore, 0 filled", hundreds of `reflex breath`).
   - u1..u3 park at `fill_above: the fill block over the cell is still there`.
   - A rescue that gives up would end these earlier, but would not turn them green. Not attempted here.
3. **q4 (layers 17, 43): the leftover pass cannot reach** wall cells high over the dug pit ("no standing column"). These cells
   escaped the layer gate. Mining them from the band below while the floor is still near (the b2pittwo open point) is not done.
4. **s002: seals inside the box at y 12** hold a lake back. A box seal can only be cleared if the ring holds the water, and the ring
   here does not.
5. **Not separated:** the three changes of ddd43978 (gravity column in the support test, natural boxes as fixtures, the leftover
   pass's temps cleaned) were swept as one bundle (3 -> 6 of 15). Which one fixed s017's fall is not known.
6. **Drift on main** (q4, s013 between 952a5d08 and fa36159f): compare `sweep-t095-exact` with b2mineb-0 once it exists.
