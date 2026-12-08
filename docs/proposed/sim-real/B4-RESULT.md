# B4 result: the task's single real CI run compared with the simulated CI (TASK-20261208-094, unit b4diag, 2026-12-09)

The one real run of TASK-094 (live CI `ci-1209-0602-691f51d5-t094-real`, world 9, Rust bots, commit 691f51d5 = main 4d240534 + docs)
compared with the simulated CI of the same code (`simci-1209-0538-4d240534-t094-sim`), test by test with `scripts/ci/b4.js`; each
disagreement traced in the logs; harness and server fixes on branch t094-b4diag; simulated CI rerun on the stage commit 76cda1d4.
No real server was started for this unit. The harness fix is verified by a pure test and by the simulated CI, not on a real server.

## The table (b4.js, real vs the simulated CI of 4d240534)

```
test               seed   real      sim       agree  numbers real|sim (*_s = game seconds)
move_a             equal  pass      pass      yes    passed 4/4|4/4  deaths 0|0  temps_left 0|0  done_s 226..822|173..288  test_s 875|306
move_n             equal  fail      fail      yes    passed 3/4|3/4  fails diedx1|diedx1  deaths 1|1  temps_left 0|0  done_s 525..589|572..633  test_s 688|658
move_b             equal  fail      pass      NO     passed 0/1|1/1  fails diedx1|-  deaths 1|0  temps_left 0|0  done_s -|238  test_s 162|251
mine_b             equal  pass      pass      yes    passed 1/1|1/1  deaths 0|0  temps_left 0|0  dirty_layers 0|0  done_s 315|309  test_s 471|323
tags               equal  no_result pass      NO     passed -|2/2  deaths -|0  test_s -|31
place_a            equal  fail      pass      NO     passed 3/4|4/4  fails stuckx1|-  deaths 0|0  done_s 36|31  test_s 284|44
place_b            equal  no_result pass      NO     passed -|1/1  deaths -|0  test_s -|69
place_c            equal  fail      fail      yes    passed 0/1|0/1  fails timeoutx1|timeoutx1  wrong 596|1156  test_s 1007|960
build_t            equal  pass      pass      yes    passed 1/1|1/1  wrong 0|0  contents_wrong 0of2|0of2  temps_left 0|0  temps_placed 0|0  placed 14|14  done_s 168|156  test_s 239|187
container_b        equal  no_result pass      NO     passed -|1/1  done_s -|210  test_s -|226
build_ci           equal  fail      fail      yes    passed 0/1|0/1  fails timeoutx1|timeoutx1  deaths 2|2  wrong 794|752  contents_wrong 23of23|23of23  temps_left 19|65  temps_placed 3688|3544  placed 1431|1198  test_s 1135|1110
B4: 6/11 tests same verdict
```

Rerun on the stage commit 76cda1d4 (`simci-1209-0801-76cda1d4-b4diag`, build_ci alone in `1209-0804-76cda1d4-b4diag-ci`): every verdict and
number as above. Every `[det]` fingerprint is unchanged except place_c's (cecbfb8b6fe61262 -> 269f3ae5500c804e) and build_ci's
(b791ee543d78fc00 -> 96f49a7fdc902a34). Those two now include the set_slot packets (fix 2 below); build_ci still has 752 wrong cells.
Rust checks run for the fix: the 281 lib tests of rust/aipbot, host_sim (2/2), fmt, clippy -D warnings. Not run: scripts/pc/validate.sh
(the oracles and the dt catalogue; tools/sim is unchanged) and scripts/bot/test.sh's corpus parity levels.
The sim side of tags, place_b and container_b cannot change: the simulated CI runs with `REPLAY=0`, so fix 1 does not run there.

## Each disagreement

### tags, place_b, container_b: NO_RESULT on the real server. Cause: a harness bug. Status: fixed (harness), not yet confirmed on a real server.

- **What the logs show:** all three crashed `TypeError: Cannot read properties of null (reading 'x')` at the test's first `T.posOf` right after
  `T.open()` (tags.js:34, place_b.js:30, container_b.js:60), each about 2 min into the run. Just before the crash the host logged
  `bot X online`, then `bot X disconnected`, and the bot did not come back before the crash.
- **What the cause is not:** this task's harness changes. No game-time limit (`LIMIT_MIN`, `TOTAL_MIN`, `budget`, `clock.timeout`) had
  started yet, and tags and container_b ran at x1.0. `START_TIME`/`REPORT` (unit fid) are not on these plan lines, and the join scatter
  (unit spawn) runs only on the Rust server.
- **The cause:** `open()` starts the server-side replay (`scripts/t26/replay.js`, ServerReplay `replay start players <bot>`) without
  awaiting it. The reading of the evidence below (inferred, not observed on the server thread; the server logs are gone): on a NEW
  world that first start holds the server for 30-40 s or more. The recorder takes chunks at the server's view distance (10), while the bots
  asked for 4. Evidence:
  - The 2026-12-07 B1 run of place_b w4 got `[replay] start ...: error rcon: timeout after 60000 ms`.
  - Here, move_a's first start took about 30 s: recording dates 1796764271621 for the first bot, then 1796764301143, 304900 and 305110
    for the other three, which were quick.
  - mine_b's first recording holds 453 chunk packets (play id 0x27 of protocol 767). That is a 21 x 21 square (441), the view distance 10,
    where a bot of view 4 gets 81.
  - mine_b's first recording lasted 35.4 s and ended with the drop; its "recorded again" file began 1.3 s later.
  - In every log the "[replay] start" answer comes after the disconnect.

  During the stall the server sends nothing. The Rust client's 30 s read timeout (`rust/aipbot/src/net/mod.rs` `read_timeout`) ends the
  connection, and the host reconnects after its back-off. The test's first `posOf` goes over the same RCON link, which runs one command at
  a time, so it waited behind the replay start, ran after the drop and read null.
- **Same drop in every other test:** move_n, move_b, mine_b, place_a (all four bots), place_c and build_t also lost every bot once right
  after the join and reconnected. They survived because their first read came later. Earlier Rust-bot runs show the same drop now and
  then (move_b-b2d-1207-2319 w4/w5, place_b-b1-1207-0239 w4). It is older than this task. With JS bots it was the "first login on a new
  world times out about 37 s in" of TASK-20261201-086, which is likely the same stall (inferred: ServerReplay came with that task). The
  JS CI passes of 11-28 came before ServerReplay (11-30) and before the Rust runtime.
  - Real Rust-bot logs since 12-02: of 31 runs whose replay start answered in the first 30 lines, 20 dropped early. 7 more dropped and
    crashed before the start had answered: the B1 runs of 12-07, among them place_a w1-w3, which crashed 'reading x of null' at
    place_a.js:14, the same bug.
  - No run that is known to have run with the replay off dropped early. But no such real run exists to serve as a control: the replay
    cause is the best-supported reading, not a proof.
- **Fix:** `scripts/t26/lib.js` `replaySettled` waits for the first `replay start` to answer (replay.js now exposes `ready`), then waits
  until the server has every bot again (`serverHas`, 6 s settle). The stall and the reconnect now happen before the test starts, in every
  test. The cost is up to about 40 s of wall time per real test on a new world.
- **Test:** `tests/test_t26_replay_settle_pure.js` (in tests/suite.txt) models the failed path: one serial RCON link, a first
  `replay start` that stalls, and a bot that drops inside the stall and returns.
  - The old order (start not awaited, then `posOf`) reads null: the crash.
  - The new `open()` order reads the position.
  - No replay (REPLAY=0, the simulated CI) waits for nothing.
- **Still open:** the host's `bot X disconnected` note does not give the close reason (`Event::End` / `Incoming::Closed`). The server logs of
  these tests were purged with the world. Printing the reason in the host note would show it directly on the next real run. That needs a Rust
  change and is listed, not done. The test's verdict will only be known after the next real run.

### place_a: real 3/4 (BrW9 `stuck`), sim 4/4. Cause: undecided (most likely terrain at a different start); no server gap shown.

- The platform is built 40 blocks above the FIRST bot's join cell. On a real server the join is scattered by vanilla's unseeded random,
  and on the Rust server by a seed from the world seed and the name (unit spawn). So the two runs build in different places:
  - real: platform at (-10, 111, 5), surface 71;
  - sim: platform at (-2, 122, -1).
- BrW9 placed 24 of 30 cells westwards and then stood still in the `bridge_edge` phase for 160 ticks (`waited_ticks 160`, sneak-walking to
  the edge did not move it) at x -34, y 112. The other three directions passed. A block at feet height at x -35..-36, y 112-113 (a hill or a
  tree 41 blocks above the start's surface) would give exactly this. The world is gone and the sim never built at this place, so this is a
  reading, not a proof. The bot code is the same on both sides. The real run was at x4.0 (tests.txt). The 160 waited ticks against
  until_r's 40 in bridge.rs may be that factor (client ticks at the profile speed). Either way the bot did not move for the whole wait.
- **Needed to decide it:** the same start on both sides, which the logs could not give:
  - the harness pins the platform to the world spawn instead of the scattered join cell, for both backends;
  - or `scripts/sim/seed_run.sh` takes the real run's join cell from the result JSON (place_a writes no `spawn` yet: add it).

### move_b: real 0/1 (Cave9 died), sim 1/1. Cause: a different start (systematic, see below), then a mob; no server gap shown.

- The cave is searched around the bot's spawn by a scan of the LOADED chunks (move_b.js). The two sides differ in two ways:
  - the spawns differ (join scatter);
  - the simulated CI runs at SIM_VIEW=10 while a real bot loads view 4. The sim scan sees more chunks, and unit chunks already saw it
    find a deeper cave.

  So the start differs systematically, not only by chance:
  - real: spawn (7, 9), cave (0, -46, -23), depth 122;
  - sim: spawn (-3, 0), cave (-48, -47, -68), depth 144.
- The `[host] reflex fall` lines before the test (falling from y 97.9 at 7.5, 9.5) come from the harness's `tp ... 100 ...` while it
  searches for the cave. The same happens on both sides.
- On the real server the `surface` command ended after 5 s, with `fights 1`, `deaths 1` and the bot at the world spawn (9, 78, 9). A
  hostile mob killed it at the dark cave start right away (Normal difficulty, as designed) and the respawn put it on the surface.
- A death in the first seconds at a cave the sim never used is mob chance at that place. The deaths unit (unit-deaths.md) fixed the fight
  differences its dd_ scenarios found. A gap in mob mechanics is not excluded, but nothing in this run points to one.
- **Needed:** the same start, as for place_a (pin the cave search to the world spawn). Then a sim run on the real cave tells whether the
  start is survivable there.

### place_c: both fail (timeout), wrong cells real 596 vs sim 1156. Cause: open, not located (the sim side builds far less). Status: one encoding gap fixed; the main gap is open.

- **Fixed:** `[sim] set_slot: does not encode: expected u8, got -1` in place_c and build_ci. The server sends the carried item as set_slot
  window -1, and vanilla writes it as one byte (0xff). The host's front end (`rust/aipbot/src/host/sim_front.rs` `shape`) passed -1 to
  the codec, whose window id is u8. The codec refused it and the packet was dropped, so the simulated client kept an old state id. A real
  client gets 255 and takes the state id. The front end now sends 0xff (test `b4_set_slot_carried_window_minus_one_encodes`).
  The verdict and the numbers did not change (the rerun gives place_c 1156 again).
- **Open, the real gap:**
  - Real progress per 2 min: 93, 245, 370, 503, 590, 634, 688 cells right, 0 units stuck.
  - Sim progress: 69, 79, 98, 115, 120, 121, 123, with 2 units `stuck` by game minute 4-6.
  - After that, the bots end `stalled` again and again (worker.rs: no unit can be claimed for 20 polls, so the stuck units gate the rest).
  - The sites differ only in x/z (origin 23 vs 19, both at y 200 in the air), so the terrain does not explain it.
  - **Needed:** the stuck units' failure reasons on the sim side (the ledger's fail events through the host's job detail; the harness's
    `[units left]` dump reads the JS job only and fails on the Rust runtime with "reading 'ledger'"), then a dt scenario of that placement.

### build_ci: both fail (timeout), wrong cells 794 vs 752, temporaries left 19 vs 65. Cause: open (same family as place_c).

The verdicts agree. The real server got more blocks placed (1431 vs 1198) and fewer temporaries left. The carried-item fix did not change
the sim's numbers (752). This is the same throughput gap as place_c and needs the same trace.

## What the simulated CI can stand in for now

- **Same verdict and close numbers:** move_a, move_n (the same night death), mine_b and build_t. For these four tests a simulated run can
  replace the live CI run when developing.
- **Harness-only failures, now fixed:** tags, place_b and container_b. The sim side already passed. The sim can stand in once the next real
  run confirms that the fix removed the NO_RESULT.
- **Comparable only with the same start:** place_a and move_b. Pin the start (above) before they count.
- **Not yet:** place_c and build_ci. Same verdict (both fail), but the sim builds 2-5 times fewer cells right in place_c. A build regression
  could hide in that gap.
