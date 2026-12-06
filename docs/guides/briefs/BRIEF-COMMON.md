# Common rules for every engine-porting unit (TASK-20261203-089, Rust server = tools/sim)

Goal of the project: tools/sim (Rust) is a server that must behave exactly like vanilla Minecraft Java 1.21.1 (Fabric), bugs, order of
operations and random draws included. You port vanilla Java code to Rust.

- Vanilla 1.21.1 decompiled source: /mnt/data/forgeaip-play/vanilla/1.21.1/src (net/minecraft/...). Read the Java you port; port it
  faithfully (same order of calls, same random draws from the same random source, same constants, float vs double as in Java).
- Code map: tools/sim/src/serve/ is the server (players, items, containers, entities); tools/sim/src/serve/mob/ holds mobs (mod.rs = Kind,
  Mob, LivingEntity/Mob tick; goals.rs = goal selector; path.rs; spawn.rs = natural spawning; track.rs = entity packets; loot.rs; brain/ =
  Brain framework; golem.rs and villager/ are recent complete examples of a family port: read them to copy the style and the hook pattern).
  Status and parity notes: docs/proposed/FABRIC-ENGINE-v1.md sections 9 and 8a-8f (read only what you need).
- Style: as the surrounding code (dense lines, comments naming the vanilla Class.method a piece ports). No `unwrap`/`expect` on external
  data, no `unsafe`. Put your family in its own new file(s); keep edits to shared files (mob/mod.rs, goals.rs, track.rs, spawn.rs,
  serve/mod.rs, commands.rs) small: a hook line or a match arm, so parallel units merge cleanly. Do not reformat or reorder existing code.
- Other units are being written in parallel on other branches. Do not port what belongs to another unit (your brief lists your scope);
  where you need it, leave a one-line `// UNIT <x>:` comment at the call site and move on.
- Builds and tests run ONLY through scripts/pc/rust.sh (on the VPS at nice 10 since 2026-12-07; never RUST_ON=pc, the owner's PC is for the
  owner's own work; never plain cargo outside the script): `scripts/pc/gate.sh FILTER MIN` (sends your
  working tree; build without warnings, all tools/sim tests pass, >= MIN test names contain FILTER, rust/aipbot builds) and for anything
  else `DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && cargo +1.99.1 test --release -q NAME'`. A run takes several minutes: do not test
  every small piece; write a reasonably large batch of code, then build and test. Run them in the FOREGROUND with the Bash timeout 600000;
  never use run_in_background, Monitor or sleep loops, and never end your turn before your final report.
- Tests: write unit tests in your own test module whose names contain your FILTER word (your brief gives it). Test vanilla behaviour that
  can be checked from the Java: constants, state machines, a scripted scenario on a small world, draws for a fixed seed where practical.
- Commit on your branch (you are already in your own git worktree), in a few coherent commits, message format
  `TASK:20261203-089 feat: <what> (unit <id>): <details>` ending with the line `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
  Do not push, do not merge, do not touch main or other branches. Commit before you finish: uncommitted work is lost.
- Write docs/proposed/fabric-engine/unit-<id>.md (one page): what now matches vanilla, the differences that remain, the tests. Commit it.
- No progress messages. Return once, at the end, with: commits, lines added (git diff --stat main...HEAD | tail -1), tests, what is left.
