# HANDOFF: current session state (TASK-20261211-095 on top of TASK-20261208-094, updated 2026-12-11 18:00 JST)

Goal (owner 2026-12-08): make the Rust server the place where bot behaviour is debugged at realistic conditions, so real-server testing drops to
at most one run per large task; then resume B2 (docs/proposed/REMAINING-WORK-20261206.md). Schedule task `sch_pMx1I1BGT9ovpIPd`, VPS hold `sch_helof5h2leXMzDew`.

Why the simulated CI could not be trusted (evidence): sim move_a 4/4 vs real 1/12 (B1, chunk borders under load); A4 727 vs 774-781 wrong;
chunks are served all at once (no PlayerChunkSender); wall-clock timers on the sim path (host back-off/debounce, client batch estimate,
TOTAL_MIN/WRAP_MIN); one fixed seed per CI test; night/mob deaths (all remaining real move_a failures) not shown by the sim (unverified).

Done: a1208-2147-6c6e7b6a `t094-base` landed on main 904d963d (docs/proposed/sim-real/unit-base.md: D1 chunks never sent if not ready, D2 spreadplayers into sea, D3 day 6000, D4 selectors miss mobs, D6 CI never at night, D7 deaths 1 vs 7).
Landed on local main, pushed only to stage-t094-main until validate.sh passes after chunks+fid: t094-clock (0ba350b9), t094-chunks (b3d23c6d; sim move_b now red: the round view finds a deeper cave where the bot gets stuck = a bot fault for B2), t094-fid (d30e5833: spreadplayers, day 0, selectors, SIM_VIEW=10, plan line move_n; open D8 join scatter), t094-b4tool (2bff9ec4: scripts/ci/b4.js), t094-spawn (join scatter, lint exception gone), t094-lat (7b823ee5: latency + think cost in SimProfile; no effect on move_a; place_c [det] not repeatable on main).
State 2026-12-09 05:35: every unit landed (base, clock, chunks, fid, b4tool, lat, spawn, pcdet, deaths); main 4d240534 validated (validate.sh deaths094 6: VERDICT OK; npm test 124/124) and pushed.
TASK-094 DONE 2026-12-09 09:25 (main 34407193+, validate.sh VERDICT OK, npm 125/125). Single real run ci-1209-0602-691f51d5-t094-real vs simci-1209-0538-4d240534-t094-sim:
B4 6/11 same verdict; docs/proposed/sim-real/B4-RESULT.md. Fixed after it: ServerReplay start dropped bots (tags/place_b/container_b NO_RESULT, harness),
sim dropped window -1 set_slot. The simulated CI now stands in for move_a, move_n, mine_b, build_t; tags/place_b/container_b once the next real run confirms.
NEXT (B2, per REMAINING-WORK): iterate on the Rust server only (scripts/sim/ci.sh, scripts/sim/seed_run.sh, SIM_PROFILE=quiet|loaded); the next real run is
B2's single confirmation. Open sim gaps: place_c 2 stuck units then `stalled` in the sim (123 vs 688 right cells), move_b/place_a starts differ (pin starts;
check the real view distance 4 vs 10 claim), host does not log a bot's close reason, deaths per night need more seeds.
Open (unit pages): move_b fragile at view 10 (bot), D8 done, deaths gap 6/8 9 vs real 5/8 7 measured before the last fixes, loaded profile harsh (move_a 0/8).

## 2026-12-09 16:10 JST: Rust server for the owner's own client (unit human)
Running: container `aipsim-human` (`scripts/sim/human.sh up|down|status|rcon`), `aipbot sim serve --speed 1` = 20 ticks/s, tailnet 100.77.246.23:25632, seed -3948922381433624433,
schedule hold sch_OwP-z3Il4VtSw2FT (ends 2026-12-10 15:58). Verified by protocol checker + mineflayer only; owner's GUI check pending. Gaps: no light data, one heightmap
for all chunks, no block entities, no command tree/recipes/abilities/world border at join, chat text not shown (docs/proposed/sim-real/unit-human.md).
Branch: cf6c64be..4c953869 on local main, pushed only to refs/heads/stage-human; push to main after `scripts/pc/validate.sh` VERDICT OK (deferred: it would load the
VPS while the owner plays). SIM_HUMAN=1 gates every change except the status ping; sim CI [det] equality not yet run.

## 2026-12-09 20:40 JST: owner's first play test, 7 fixes landed (units h-*)
Owner (Seia_Y, OP level 4 now, ops in /mnt/data/forgeaip-play/sim/human/ops/ops.json) reported 7 problems; all fixed on local main f624d55b+ (gate.sh h: ok 791 tests,
scripts/bot/test.sh ok), redeployed to aipsim-human 2026-12-09 20:36, strict checker OK. Pages docs/proposed/sim-real/unit-h-{op,biome,sound,ore,respawn,proj,place}.md.
Bot packet streams CHANGED (biomes, sounds, event 13 at join/respawn + view resend, bundles + motion at pairing, head-yaw placement, needs-tool mining speed):
[det] hashes differ; run `scripts/pc/validate.sh` + `scripts/sim/ci.sh` before pushing main (deferred while the owner plays; pushed only to stage-human).
B2 lead from h-ore: the bots read minecraft-data's wrong material `incorrect_for_wooden_tool` for 101 blocks (iron/copper/gold/diamond ores, obsidian...): they dig them
up to 4x slower than a real client (90 vs 23 ticks) and build/mover.rs tool_for picks no pickaxe. Fix in the bot registry load (map to mineable/pickaxe).
Unreproduced: Tweakeroo diagonal placement (owner to retry with Carpet accurate-placement protocol off).

## 2026-12-10 00:50 JST: is the Rust server usable for B2? (owner question; sweep + speed units running)
Owner: B2 debugging made no progress; the Rust server must give wide, fast answers (many seeds on all cores: VPS 12 + PC 16 threads), not one slow test.
Found: a JOBS=3 fitness check (killed agent a1209-2329) took >1 h: full T26 tests run at ~2.7x real time on one core (mine_a), and seed_run.sh overwrote
every line's result (`<test>-w0.json`). Simulated CI on 6cfdbb9d (1209-2336-6cfdbb9d-b2fit): 73 s wall, verdicts as on 4d240534.
Running (jobd): a1210-0047-7f3f3024 branch sim-sweep (scripts/sim/sweep.sh: unique results, all VPS cores + PC shard, aggregate table, unit-sweep.md);
a1210-0047-2a6ee6cf branch sim-speed (profile + speed up one full test, outputs identical, unit-speed.md). Then: land both, run the B2 sweep
(move_a/move_b/mine_a/mine_b/place_a/place_b, dozens of seeds, real B2 seeds from simci-seed-b2fit-*/plan.txt) and compare to the real B2 runs in /mnt/data/forgeaip-play/b2.
2026-12-10 03:10: landed sim-sweep (scripts/sim/sweep.sh, VPS+PC, cross-host [det] equal) and sim-speed (SIM_PROF, per-seed gen cache; mine_a 2.8x, move_a 2.0x warm).
B2 sweep sweep-b2a (152 lines, 81 min, PC 101 / VPS 38): sim vs real rates mine_a 78 % vs 76 % (both unreachable), move_a 52 % vs 51 % (both deaths:
skeleton/creeper/drowned; 13 lines OOM at 2 GB), move_b 63 % vs 58 %, place_a 100 vs 100, place_b 50 % vs 100 % (sim-only timeouts: investigate),
mine_b 37 % vs 23 % (sim timeout vs real dirty_layer). Real table: /mnt/data/forgeaip-play/t26/out/real-b2.tsv.
Running: a1210-0307-83635883 sim-unload (vanilla chunk unloading/entity-ticking/spawn range; speed + likely mob-cap fidelity),
a1210-0308-27c75e0c sweep-mem (LINE_MEM, CAP override, gen cache in sweeps), a1210-0308-25f77d98 placeb/mine_b gap investigation.
2026-12-10 06:30: all four server units landed (sweep, speed, worldspawn, unload, r5fluid; main 28a6c062+). B2 fitness measured:
docs/proposed/sim-real/B2-FITNESS.md (sweep-b2b: failure classes match real on all six B2 tests; rates need one same-commit real run; move_a 1.2x/line).
validate.sh sim 39 running (jobd j1210-0625-6de93d35, log /mnt/data/forgeaip-play/t26/out/validate-1210.log): push main only on VERDICT OK.
NEXT: B2 bot work on the Rust server with sweeps (journey deaths, mine_a unreachable, mine_b water pits/rescue loop, builder tidy pass extras_of).

## 2026-12-10 13:00 JST: git tidy, owner starts editing code (read CONTRIBUTING.md)
Owner edits code by hand from now on: `fix/*` and `owner/*` branches are theirs (CLAUDE.md "The owner edits code too"). Git state: one branch (main) locally and on
GitHub; 78 remote branches deleted (all merged or patch-equal); unmerged history kept as tags archive/{b2water,t090-a-ground,t090-r-rails,
claude-fix-end-movement-bug-ViRg6,jules-ai-commands-mod-blocks}; all jobd/.claude worktrees removed. t094-pcdet (place_c repeatable, never landed
despite the 12-09 note) merged now; GitHub CI's SIGABRT (test_core_crew_pure heap) fixed in the test. rust-toolchain.toml pins 1.99.1.
validate.sh sim 39 on the merged main: jobd j1210-1245-694dc358 (log /mnt/data/forgeaip-play/t26/out/validate-1210b.log); push main after VERDICT OK.
The repo is PUBLIC (the VPS-wide CLAUDE.md wrongly lists it as private).

## 2026-12-11 03:30 JST: TASK-20261211-095 Rust-server fast mode, speed measurement, B2 resumed (schedule sch_XVzVjPq18Gc-rG5D, VPS hold sch_9w-8-0KPZG1sXmnt)
Owner approved (chat 12-11): (1) Paper-style activation range for far idle mobs, (2) spawn cache + trimmed categories, (3) gen worker pool on spare cores;
then measure the gain, then B2. The owner's branch fix/rust-server-slow (main checkout, uncommitted .vscode/settings.json) is theirs: untouched.
Landed on main fa36159f (validate.sh fast 14: VERDICT OK, dt 372/374, wg 100 %, host_sim ok; log /mnt/data/forgeaip-play/t26/out/validate-1211.log), pushed:
- fast-act (docs/proposed/sim-real/unit-fast-act.md): SIM_FAST=1 / SIM_ACT, idle mobs > 48 blocks from every player get an inactive tick; mob tick -61..-73 % in the bench, mob counts/turnover equal; off = main's hash.
- fast-spawn (unit-fast-spawn.md): EXACT fixes always on (per-chunk column-height invalidation, air-section skip): spawn cost -60 % in moving runs, outputs identical. Its fast mode (bats off, water gate) gave no gain.
- fast-gen (unit-fast-gen.md): pool + gen cache proven identical (10,456 checked hits, [det] equal 1/2/4 cpus); 2 cpus per line = 1.07x only, LINE_CPUS stays 1.
Running: jobd j1211-0324-97fb5080 = /mnt/data/forgeaip-play/t095/measure.sh: three sweeps, gen cache off, VPS JOBS=6: t095-base (eb4fcebe = stage-t095-base, 12 move_a/mine_a real seeds @vps),
t095-exact and t095-fast (full B2 plan on main, the same 12 lines @vps + SIM_PROF=1). Outputs /mnt/data/forgeaip-play/t26/out/sweep-t095-{base,exact,fast}/summary.txt.
Speed = game/wall of the @vps lines across the three; fidelity of SIM_FAST = rates and failure classes exact vs fast on the same seeds.
B2 units running (brief /mnt/data/forgeaip-play/t095/B2-COMMON.txt; sweeps @pc; branches b2night a1211-0325-4cf234a6 (move_a deaths), b2tidy a1211-0325-d3b1983b
(builder tidy pass digs terrain), b2mineb a1211-0325-a06d18f8 (water pits, rescue loop), b2minea a1211-0325-3413bd25 (unreachable, ore tool material)).
NEXT: read the three summaries, write docs/proposed/sim-real/unit-fast-measure.md; land B2 units that show A/B gains; validate; push; one full B2 sweep.

## 2026-12-11 18:00 JST: TASK-095 done (fast mode measured, B2 second pass landed); main 629c0dbe+ pushed
- **Speed:** docs/proposed/sim-real/unit-fast-measure.md. The same 12 move_a/mine_a lines: old eb4fcebe 2.36x game/wall; new exact 2.72x (+15 %, `[det]` identical); `SIM_FAST=1` 2.97x (move_a +38 %, mine_a +29 %). Full B2 sweep 6197 s exact vs 3831 s fast.
- **SIM_FAST fidelity**, same commit and 152 lines: equal rates and classes on move_a, mine_a, mine_b, place_*; move_b 83 % vs 70 % (6 vs 1 mob deaths, p≈0.1): keep move_b exact.
- **B2 second pass:** b2night, b2tidy, b2mineb, b2minea, plus b2-regfix (JS-oracle rows retired for the ore-material change). Equal seeds, before -> after:
  move_a 78 -> 82, move_b 83 -> 83, mine_a 89 -> 90, mine_b 47 -> 57, place_a 100 -> 100, place_b 88 -> 100.
  Checks: validate.sh VERDICT OK on de4eb725; npm 125/125; scripts/bot/test.sh ok on 629c0dbe.
- **Hazards:**
  - Parallel `scripts/bot/test.sh` runs take 32 GB of disk each, and stale `aip/target/<unit>` dirs filled the root fs: check `df -h /` before parallel Rust units.
  - Cancelling sweep.sh leaves PC containers: kill `sweep-<label>-*` by name.
  - Drawn sweep seeds differ between old sweeps: compare only sweeps of one plan expansion.
- **NEXT (B2 third pass, REMAINING-WORK B2 "Second pass ... Left"):**
  - move_a: drowned and tridents by day near water.
  - mine_b: cave-bridge falls, coast water-rescue loop, s007.
  - mine_a: shaft refusals "not standing on ground".
  - Iterate with `CI_ENV`/line `SIM_FAST=1` (not move_b).
  - Then the single real B2 run on one commit and seed set.
