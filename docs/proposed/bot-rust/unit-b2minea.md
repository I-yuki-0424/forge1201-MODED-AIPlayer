# Unit b2minea: mine_a `step wood/raw_gold/raw_iron: unreachable` on the Rust server (B2, mine_a)

REMAINING-WORK item B2, test mine_a (`scripts/t26/mine_a.js`: four Rust bots each obtain wood, cobblestone, coal, raw iron and raw gold,
8 each; required 90 %). Branch `b2minea`, task TASK-20261211-095. Measured only on the Rust server with seed sweeps on the owner's PC
(`scripts/sim/sweep.sh`, all lines `@pc`, `CAP=45`); no real server.

## Causes found (with evidence)

1. **Ore blocks were dug with the wrong tool class.** minecraft-data 1.21.1 files the 101 blocks of `#needs_stone_tool`,
   `#needs_iron_tool` and `#needs_diamond_tool` (iron, copper, gold, diamond ores, obsidian ...) under the material
   `incorrect_for_wooden_tool`; vanilla has them in `#mineable/pickaxe`. The bot therefore dug iron ore with a stone pickaxe in 90 ticks
   instead of 23 and `tool_for` picked no pickaxe for them (found by the owner's client test, docs/proposed/sim-real/unit-h-ore.md).
   Long digs at the ore level ended in `target_lost` / `unreachable`: baseline mine_a-s013 lost three bots on raw iron / raw gold
   (`Mn1w0, Mn3w0 raw_iron: unreachable`, `Mn2w0 raw_gold: cancelled`), mine_a-s015 one.
2. **Two bots left at one spawn blocked each other for ever.** When spreadplayers leaves two bots in one place they make the same choice on
   the same tick: the router sent both to the same stance in front of the same log or ore, each instruction refused it with
   `line_of_sight` (the other bot's body is in the aim, `motion.rs clear_of_entities`), and the router sent them back to the same cell
   until `stuck`. Evidence: baseline `base3` mine_a-s009 logs for both `Mn1w0` and `Mn4w0`
   `gather birch_log: unreachable (0/8) - 3 picks in a row could not be reached from here (last: stuck) ["the same unmet precondition at
   the same place ..."]` and both end `step wood: unreachable`; mine_a-s020 does the same with `Mn3w0` and `Mn4w0`. Later both pairs repeat
   `gather coal: invalid_target ... prospect on coal: found (0 tunnel)` for many rounds (`base2`).
3. **A failed way back ended the step.** `obtain` broke out of the prospect loop on any failed "back to the surface" (`stuck`) while ore
   was still missing, although the bot was at the ore level and could prospect from where it stood.

## The change (5 commits on `main` 2b2e9f6d)

- `538ef931` `data/registry.rs vanilla_material`: `incorrect_for_wooden_tool` -> `mineable/pickaxe` in the bot registry load (dig time
  by the pickaxe tier, `tool_for` picks the pickaxe); test `tests/data_dig.rs`. JS-oracle dig rows of those blocks retired (owner rule:
  a Rust change that breaks a JS-oracle test retires the row), `41d273b8` the same for `build_mover_l3` toolFor/digTicksOf.
- `8b51e3b6` `stack/router.rs view_blocked`: the router skips a stance whose every aim point at the target is behind another entity
  (`motion::entities_of` gives the router the bot's entity view).
- `61a2f4d3` `router::yields_to`: tie-break for co-located bots: a bot gives up a stance within a body of a player with a lower entity id;
  that player keeps it.
- `f9d6f362` `stack/obtain.rs`: a failed way back ends the step only for `cancelled`, `died`, `disconnected`; otherwise the next round
  prospects from where the bot is. The router falls back to the plain stances when entities take all of them (a passing mob) instead of
  answering `unreachable`.

## A/B on equal seeds (14 mine_a lines, 4 bots each = 56 trials, failures per line)

The 14 lines are the mine_a seeds of `sweep-b2b` that failed there plus four that passed (s000, s008, s010, real-mna-a3 / s012 failed in
b2b only). Sweeps under `/mnt/data/forgeaip-play/t26/out/sweep-b2minea-*`; main = `base2` + `base3`, 538ef931 = `reg2` + `reg3`,
HEAD f9d6f362 = `los4`. The `base2` / `reg2` lines with rc 137 were killed by the 45-minute wall cap while 14 lines shared the PC (not by
memory: rss 1.1 GB of 4 GB); `base3` / `reg3` reran those four lines alone and finished, so every cell below has a result.

| line | main 2b2e9f6d | 538ef931 (registry) | HEAD f9d6f362 (all) |
|---|---|---|---|
| mine_a-s000 | 0 | 0 | 0 |
| mine_a-s006 | 1 wood | 1 wood | 1 wood |
| mine_a-s008 | 0 | 0 | 0 |
| mine_a-s009 | 2 wood | 2 wood | 1 raw_iron |
| mine_a-s010 | 0 | 0 | 0 |
| mine_a-s012 | 0 | 0 | 0 |
| mine_a-s013 | 3 raw_iron x2, raw_gold cancelled | 0 | 0 |
| mine_a-s015 | 1 raw_gold | 0 | 0 |
| mine_a-s018 | 1 raw_gold | 1 raw_gold cancelled | 1 raw_gold cancelled |
| mine_a-s020 | 2 wood | 3 wood x2, raw_gold | 0 |
| mine_a-s022 | 1 raw_gold | 1 raw_gold | 1 raw_gold |
| real-mna-a1 | 2 cobblestone | 2 cobblestone | 3 raw_iron x2, raw_gold |
| real-mna-a3 | 0 | 0 | 1 raw_gold |
| real-mna-a6 | 1 wood | 2 wood | 2 wood |
| **failed trials** | **14 / 56 (75 % pass)** | **12 / 56 (79 %)** | **10 / 56 (82 %)** |

Failure classes (all `unreachable` unless named): main wood 6, raw_iron 2, raw_gold 3, raw_gold cancelled 1, cobblestone 2;
538ef931 wood 7, raw_gold 2, raw_gold cancelled 1, cobblestone 2; HEAD wood 3, raw_iron 3, raw_gold 3, raw_gold cancelled 1.
No new class at HEAD: every class it has was in the baseline (also in `sweep-b2b` on 952a5d08, the same seeds). Wood failures halve
(6 -> 3; s009 and s020, the two co-located pairs, now pass wood); cobblestone is gone; real-mna-a1's bots now get past cobblestone and
fail later on the ores. The registry change alone removes the s013/s015 ore losses. All five commits are kept.

Intermediate sweeps (`los2` at 41d273b8, `los3` at 61a2f4d3) also lost lines to the wall cap under PC load and are not used for the
per-commit split; `real-mna-a6` and `mine_a-s006` give the same `[det]` hash at 538ef931 and HEAD (the router changes do not touch them).

Other tests: `scripts/bot/test.sh` (fmt, clippy, all aipbot tests incl. host_sim and the corpus levels) passes. The ore dig speed also
reaches mine_b and the builder's `tool_for`; no other B2 test was swept in this unit.

## Open points

- **Prospect loop on "not standing on ground"**: 4 of HEAD's 7 ore failures (s009 Mn1, s022 Mn4, real-mna-a1 Mn1, real-mna-a3 Mn2) repeat
  `another site for the shaft (round N)` -> `prospect: the tunnel ended (0 stairs, 0 tunnel, 8 refusals: not standing on ground)` ->
  `gather: invalid_target (none within 64 blocks)` for 12 rounds until the step limit. The bot stands somewhere the stair/tunnel
  instruction refuses (in water or on a non-full block at the shaft site) and the router has no remedy for that refusal. The same loop is
  in the baseline (mine_a-s008, real-mna-a1), but it now ends more trials. Next fix: a router rule for `not standing on ground` before a
  prospect (step onto solid ground or pick another site) rather than a new shaft round.
- **Wood not found in time**: s006 Mn3 and real-mna-a6 Mn1/Mn2 end `explore for log: cancelled` at the 60-minute step limit (a6 Mn2 had
  gathered 2/8 jungle logs first); not investigated.
- **raw_gold cancelled** (s018 Mn4: `missing_tool | target_lost` in the tunnel).
- 56 trials per arm: the Wilson intervals overlap (75 % vs 82 %); mine_a is still below the required 90 % on these (failure-enriched) seeds.
