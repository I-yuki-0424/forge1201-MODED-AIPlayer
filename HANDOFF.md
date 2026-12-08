# HANDOFF: current session state (TASK-20261208-094, updated 2026-12-08 22:00 JST)

Goal (owner 2026-12-08): make the Rust server the place where bot behaviour is debugged at realistic conditions, so real-server testing drops to
at most one run per large task; then resume B2 (docs/proposed/REMAINING-WORK-20261206.md). Schedule task `sch_pMx1I1BGT9ovpIPd`, VPS hold `sch_helof5h2leXMzDew`.

Why the simulated CI could not be trusted (evidence): sim move_a 4/4 vs real 1/12 (B1, chunk borders under load); A4 727 vs 774-781 wrong;
chunks are served all at once (no PlayerChunkSender); wall-clock timers on the sim path (host back-off/debounce, client batch estimate,
TOTAL_MIN/WRAP_MIN); one fixed seed per CI test; night/mob deaths (all remaining real move_a failures) not shown by the sim (unverified).

Done: a1208-2147-6c6e7b6a `t094-base` landed on main 904d963d (docs/proposed/sim-real/unit-base.md: D1 chunks never sent if not ready, D2 spreadplayers into sea, D3 day 6000, D4 selectors miss mobs, D6 CI never at night, D7 deaths 1 vs 7).
Landed on local main, pushed only to stage-t094-main until validate.sh passes after chunks+fid: t094-clock (0ba350b9), t094-chunks (b3d23c6d; sim move_b now red: the round view finds a deeper cave where the bot gets stuck = a bot fault for B2), t094-fid (d30e5833: spreadplayers, day 0, selectors, SIM_VIEW=10, plan line move_n; open D8 join scatter), t094-b4tool (2bff9ec4: scripts/ci/b4.js), t094-spawn (join scatter, lint exception gone), t094-lat (7b823ee5: latency + think cost in SimProfile; no effect on move_a; place_c [det] not repeatable on main).
Running jobd agents (worktrees under jobd; branches):

- t094-pcdet LANDED (place_c repeatable, harness clock races). STOPPED 2026-12-09 04:15 on the owner's usage limit: `t094-deaths` (a1209-0218-9ffa161f) ran out of budget, NOT landed; commits on branch t094-deaths, worktree /home/coder/.local/state/jobd/jobs/a1209-0218-9ffa161f/wt: continue with an agent whose cwd is that worktree. Its goal: move_a deaths sim 2 vs real 7: re-measure, DT mob-vs-player damage, fix server.
After these: scripts/pc/validate.sh on main (merge gate), push main, then the ONE real run (live CI full plan incl. move_n + b4.js vs sim of the same commit).
Wait with `scripts/pc/waitany.sh ID...` or jobd wait. Land order: clock, then chunks (both may touch host/sim.rs), then base.

Next: depending on base's findings, unit `load` (server stalls, bot think time in ticks) and/or night/mob fidelity; unit `b4` (compare tool sim vs real
per CI test); then ONE real run (live CI on world 9 + T26 seeds of base) as the task's single real confirmation; update REMAINING-WORK B4/D1; resume B2.

Open before pushing main: `cargo fmt` diff in rust/aipbot/src/net/mem.rs (batch_model, from unit chunks); then scripts/pc/validate.sh on main (VERDICT: OK), push main (local main is ahead of origin/main; everything is on origin/stage-t094-main).
