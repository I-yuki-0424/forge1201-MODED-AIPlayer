# HANDOFF: current session state (TASK-20261208-094, updated 2026-12-08 22:00 JST)

Goal (owner 2026-12-08): make the Rust server the place where bot behaviour is debugged at realistic conditions, so real-server testing drops to
at most one run per large task; then resume B2 (docs/proposed/REMAINING-WORK-20261206.md). Schedule task `sch_pMx1I1BGT9ovpIPd`, VPS hold `sch_helof5h2leXMzDew`.

Why the simulated CI could not be trusted (evidence): sim move_a 4/4 vs real 1/12 (B1, chunk borders under load); A4 727 vs 774-781 wrong;
chunks are served all at once (no PlayerChunkSender); wall-clock timers on the sim path (host back-off/debounce, client batch estimate,
TOTAL_MIN/WRAP_MIN); one fixed seed per CI test; night/mob deaths (all remaining real move_a failures) not shown by the sim (unverified).

Running jobd agents (worktrees under jobd; branches):
- a1208-2147-6c6e7b6a `t094-base`: sim on the seeds of existing real results (ab-move_a-1208-0412, ab-mine_a-1208-0502, b1-1207-0358, A4); doc docs/proposed/sim-real/unit-base.md.
- a1208-2148-47dd40a3 `t094-clock`: wall clock off the sim path, scripts/sim/wallclock_lint.sh, harness limits on game time, place_c JOBS=3 repeatability.
- a1208-2148-8cb18f18 `t094-chunks`: vanilla PlayerChunkSender + SIM_PROFILE=quiet|loaded (generation latency in ticks), client batch estimate on the game clock.
Wait with `scripts/pc/waitany.sh ID...` or jobd wait. Land order: clock, then chunks (both may touch host/sim.rs), then base.

Next: depending on base's findings, unit `load` (server stalls, bot think time in ticks) and/or night/mob fidelity; unit `b4` (compare tool sim vs real
per CI test); then ONE real run (live CI on world 9 + T26 seeds of base) as the task's single real confirmation; update REMAINING-WORK B4/D1; resume B2.
