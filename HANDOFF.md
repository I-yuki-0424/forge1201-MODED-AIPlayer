# HANDOFF: current session state (TASK-20261208-094, updated 2026-12-08 22:00 JST)

Goal (owner 2026-12-08): make the Rust server the place where bot behaviour is debugged at realistic conditions, so real-server testing drops to
at most one run per large task; then resume B2 (docs/proposed/REMAINING-WORK-20261206.md). Schedule task `sch_pMx1I1BGT9ovpIPd`, VPS hold `sch_helof5h2leXMzDew`.

Why the simulated CI could not be trusted (evidence): sim move_a 4/4 vs real 1/12 (B1, chunk borders under load); A4 727 vs 774-781 wrong;
chunks are served all at once (no PlayerChunkSender); wall-clock timers on the sim path (host back-off/debounce, client batch estimate,
TOTAL_MIN/WRAP_MIN); one fixed seed per CI test; night/mob deaths (all remaining real move_a failures) not shown by the sim (unverified).

Done: a1208-2147-6c6e7b6a `t094-base` landed on main 904d963d (docs/proposed/sim-real/unit-base.md: D1 chunks never sent if not ready, D2 spreadplayers into sea, D3 day 6000, D4 selectors miss mobs, D6 CI never at night, D7 deaths 1 vs 7).
Landed on local main, pushed only to stage-t094-main until validate.sh passes after chunks+fid: t094-clock (0ba350b9), t094-chunks (b3d23c6d; sim move_b now red: the round view finds a deeper cave where the bot gets stuck = a bot fault for B2), t094-fid (d30e5833: spreadplayers, day 0, selectors, SIM_VIEW=10, plan line move_n; open D8 join scatter), t094-b4tool (2bff9ec4: scripts/ci/b4.js), t094-spawn (join scatter, lint exception gone), t094-lat (7b823ee5: latency + think cost in SimProfile; no effect on move_a; place_c [det] not repeatable on main).
State 2026-12-09 05:35: every unit landed (base, clock, chunks, fid, b4tool, lat, spawn, pcdet, deaths); main 4d240534 validated (validate.sh deaths094 6: VERDICT OK; npm test 124/124) and pushed.
Running (jobd): j1209-0532-c037abbc simulated CI of main (LABEL t094-sim); j1209-0532-a44fa303 THE single real run of this task: live CI full plan
(scripts/ci/regress.sh, world 9, RANDOM_TEST=none, LABEL t094-real, starts 06:02 because regress.sh refuses 03:00-06:00).
Next: `node scripts/ci/b4.js /mnt/data/forgeaip-play/t26/out/ci-<real id> /mnt/data/forgeaip-play/t26/out/simci-<sim id>` (via node:20-slim docker), write
docs/proposed/sim-real/B4-RESULT.md, close B4/D1 in REMAINING-WORK, record in the knowledge-DB, close schedule task sch_pMx1I1BGT9ovpIPd and hold sch_helof5h2leXMzDew; then B2.
Open (unit pages): move_b fragile at view 10 (bot), D8 done, deaths gap 6/8 9 vs real 5/8 7 measured before the last fixes, loaded profile harsh (move_a 0/8).
