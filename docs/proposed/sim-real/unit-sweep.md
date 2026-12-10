# Unit sweep: seed sweeps on the Rust server over every VPS and PC core, one table (TASK-20261208-094, 2026-12-10)

`scripts/sim/sweep.sh LABEL PLAN` runs many T26 test lines on the Rust server (`aipbot sim serve`) at once, on the VPS and the owner's PC, and writes one
aggregated table, so a B2 question ("what fails on move_a over 40 seeds, and how?") is answered without reading logs.

## Usage

```bash
scripts/sim/sweep.sh LABEL PLAN          # REF=origin/main JOBS=$(nproc)-3 PC_JOBS=14 SWEEP_PC=1 MEM_FLOOR_GB=12 SWEEP_SEED=1 SWEEP_XZ=auto CAP=9
cat /mnt/data/forgeaip-play/t26/out/sweep-LABEL/summary.txt
```

Plan lines (`#` comments; example: `scripts/sim/sweep-selftest.txt`):

- `name test seed x,z [NAME=value ...] [@vps|@pc]`: one line on that seed, `x,z` = the world spawn (the format of `scripts/sim/seed_run.sh`).
- `test xN [NAME=value ...] [@vps|@pc]`: N lines on seeds drawn from `SWEEP_SEED` (sha256 of `SWEEP_SEED:test:i`, so the same `SWEEP_SEED` always gives the same seeds; two `xN` lines of one test draw different seeds), spawn `SWEEP_XZ`. The lines are named `<test>-s000`, `-s001`, ...
- `test`: `scripts/t26/<test>.js`, a name from `scripts/ci/plan.txt` (`tags` -> `../ci/tags.js`), or a path ending in `.js` relative to `scripts/t26/`.
- `CAP=<wall minutes>`: the line's wall cap. The default is the CI plan's cap for that test, else `CAP`, else 9; an explicit `CAP` environment variable beats the plan's cap, a `CAP=n` on the line beats both.
- `@vps` / `@pc`: pin the line to a host. It runs on the VPS when the PC is down.

So "move_a over 40 seeds" is a one-line plan: `move_a x40 DIST=500 LIMIT_MIN=20`.

## What it does

1. **Commit.** `REF` is fetched and built in the simulated CI's clone (`/mnt/data/forgeaip-play/simci/repo`) under the CI lock, using `ci.sh`'s steps: `tools/sim/build.sh` and `scripts/bot/ensure.sh`. The tree is then copied with its prebuilt `aipbot` and `forgeaip-sim` (bookworm builds) to `/mnt/data/forgeaip-play/simci/sweep/<sha>/`, without `.git`. The lock is held only for this step, so a CI run can start while the sweep runs. Before it is marked done, the copy is checked: the clone's HEAD must still be the sha and `ensure.sh --check` must pass. `seed_run.sh`'s `ci.sh` runs lock their own `CI_HOME`, not this one. A copy is reused for the same sha and removed after 3 days.
2. **Line.** Each line runs `scripts/sim/sweep_line.sh` in its own container, named `sweep-<label>-<name>`, with `--cpus <LINE_CPUS> --cpu-shares 256 --memory <LINE_MEM> --network none` (`LINE_CPUS` default 1; `JOBS`/`PC_JOBS` count cores, so a host runs `JOBS / LINE_CPUS` lines; 1 is the fastest per core, unit-fast-gen.md) (`LINE_MEM` default 2g, 4g for `move_a` and `mine_a`, which reached 1.6-2 GB and died with exit 137 at 2g; an explicit `LINE_MEM` applies to every line). The per-seed world-generation cache is mounted as `/gencache` (`SIM_GEN_CACHE_DIR`, default `/mnt/data/forgeaip-play/sim/gencache`; the PC: `/root/aip-sweep/gencache` in WSL) as `scripts/sim/ci.sh` does. The image is the profile's node image and the command is `scripts/bot/sim_run.sh scripts/sim/seed_probe.js` with `PROBE_TEST=<script>`, as in `seed_run.sh`.
   - **World:** the line gets its own generated world, a level.dat with the seed and an empty region folder.
   - **Output:** the line gets its own `/out`. The harness writes `/out/$RUN/<test>-w0.json`, and with `/out` being the line's own folder no two lines can share a result file. That was defect 1 of `seed_run.sh`, where 6 `mine_a` seeds left 1 result. No harness change was needed.
   - **Environment:** the fixed container environment (`env.list`) is the same on every host.
3. **Hosts.** One queue feeds both hosts: each slot takes the next line it may run.
   - **VPS:** `JOBS` slots. A VPS line starts only while `MemAvailable` minus its own memory stays above `MEM_FLOOR_GB` (12), which leaves room for `aipsim-human` and the consoles. Because every container may grow to its limit, the slot count is first cut to (MemAvailable − floor) / the mean line memory, and the summary notes the cut. The sweep only touches its own containers, killed by their exact names, so sweep `b2` never ends sweep `b2-night`. A TERM or INT stops claiming lines (`OUT/stop`) and kills the running containers on both hosts.
   - **PC:** `PC_JOBS` slots. Once per commit, the tree, `env.list` and `sweep_line.sh` are shipped to `/root/aip/sweep/<sha>` in WSL. `node_modules` is shipped once per package-lock hash and the capture once. The shipped `aipbot` is checked by sha256, and nothing is ever built on the PC (owner rule). Each PC line is one ssh session. Its line folder comes back as a base64 tar, because `wsl.exe` stdout is not binary-safe. A line the PC does not answer is run on the VPS, one such line at a time, after the same memory check.
   - **PC down:** when the PC cannot be reached, everything runs on the VPS and the summary says so.
4. **Report.** `scripts/sim/sweep.py report` builds `summary.txt`.
   - **Per test:** passed/trials with the Wilson 95 % interval, lines without a result (counted as one failed trial each: `NO_RESULT: wall cap` when the wall reached the cap, `exit 137 (killed: out of memory?)` before it, `exit N`, `did not run`), and the median and max game seconds. Game seconds come from the final `[det] … (ticks N` line, or from the result's `sec`. Also wall seconds, the game/wall speed and hosts.
   - **Failure classes:** one main class per failed trial, with counts and up to 4 examples, plus `also` counts for the secondary classes.
     - **Deaths:** `died: <cause>` joins the host log's `[sim] death … <bot> was shot by Skeleton at …` lines by bot name.
     - **Other classes** are read from the trial's `said` reason and its why/phase, the first failed `steps` entry, `state`, `timeout`, temp blocks or dirty layers left, `gaps`, wrong cells, no sky, a fall, `jobEnd.problems` and `err`.
   - **Per line:** host, seed, args, exit, passed, game s, wall s, game/wall and the `[det]` hash.
   - **Determinism:** every group of identical lines (script, seed, spawn, args) is reported `SAME`/`DIFF` across runs and hosts.
   - **Last line:** `SWEEP-OK results=<lines with a result> vps=<n> pc=<n> wall_s=<n>`, or `SWEEP-INCOMPLETE … missing=<n>` when a line did not run at all.

The defects of the old path that this replaces: the shared result file (1), the `JOBS<=6` cap of `ci.sh` with the grader marking probe lines NO_RESULT (2), no PC use (3), and no aggregate by failure class (4). The sweep does not call `ci.sh`, `seed_run.sh` or `history.js`.

## Measured (main 9afb577e, 2026-12-10)

`scripts/sim/sweep.sh selftest scripts/sim/sweep-selftest.txt` ran 18 lines: tags, place_a, place_b and move_b on their CI seeds, once pinned to the VPS and once to the PC, plus 10 repeats on drawn seeds. All 18 gave a result in **115 s wall**, 12 on the VPS (9 slots) and 6 on the PC; the tree was already copied for that sha.

- **Determinism across hosts:** the same `[det]` hash on the VPS and the PC for all 4 pinned pairs: tags `379dd3079f8e6cb2`, place_a `bdca8bf2ad47daa7`, place_b `5570db622f101308`, move_b `97dd506c5615a6ce`. A smoke run before it also matched for tags. A second selftest with the final code (`--cpu-shares 256`, sweep_line.sh sent on every sweep) gave the same 18 hashes and the same failures: 102 s wall, 11 lines on the VPS, 7 on the PC.
- **Results:**

  | Test | Passed (Wilson 95 %) | Failures |
  |---|---|---|
  | place_a | 20/20 | none |
  | tags | 8/8 | none |
  | move_b | 4/5 (38-96 %) | `not_confirmed: the same step failed four times here: pillar (not_confirmed)` on drawn seed 3290227074119032835, also no sky |
  | place_b | 3/4 | `state timeout` on drawn seed -2908614714112530506 (1816 game s) |
- **Throughput:** per line, the PC ran 2-9x game/wall (e.g. move_b 232 game s in 29 wall s) and the VPS 1-4x with 9 lines in parallel (move_b 232 game s in 58 s). Short tests are dominated by the harness's start (about 30 s on the VPS, 17 s on the PC).
- **PC setup:** the first contact with a new commit took about 60 s (tree about 180 MB plus `node_modules` 625 MB and the capture, gzip over the tailnet). Later sweeps on that commit add about 25 s of checks.
- **First commit on the VPS:** the first sweep of a commit whose `aipbot` is stale rebuilds it in the CI clone (about 7 min, `ensure.sh`).

A second sweep checked the classes the selftest did not show (`classtest`: the CI's night line `move_n` plus 4 night `move_a` lines on drawn seeds, and place_b with `CAP=1`). It ran in 221 s.

- **Deaths:** move_a 15/16 (Wilson 72-99 %), with the one failure classed `died: was shot by Skeleton` and its secondary class `died: step walk`. move_n was 4/4.
- **Wall cap:** the capped place_b line was killed (exit 137) after writing its result, so it counts as `state timeout`.
- **No result:** the paths for `NO_RESULT: wall cap`, `exit 137 (killed: out of memory?)` and `did not run` (the last line then reads `SWEEP-INCOMPLETE … missing=1`) were checked on a copy of that sweep with result files removed.

A third selftest with the final code gave the same 18 hashes in 105 s, 14 lines on the VPS and 4 on the PC. The PC gets fewer lines in short sweeps because the VPS slots start during its 25 s of checks.

## Limits

- `xN` lines start at the seed's vanilla initial world spawn since unit worldspawn (`SWEEP_XZ` default `auto` = `SIM_SPAWN=auto`, [unit-worldspawn.md](unit-worldspawn.md)); before it they all used 0,0, often open sea (D2 of unit-base). `SWEEP_XZ=x,z` still forces one spawn for every drawn seed.
- The container's `/out` holds only the line's own files and the login capture. A test argument naming another `/out` file (container_b's `LITEMATIC=/out/bp-076/…`) does not resolve. Such lines still need `ci.sh`.
- The PC is the owner's machine: `PC_JOBS` 14 of its 16 threads, capped to (WSL MemTotal − 3 GB) / the mean line memory, and a line waits (up to 20 min) until WSL's MemAvailable holds its memory plus 3 GB. Every sweep container has `--cpu-shares 256` (a quarter of the default weight) on both hosts, so other work there wins the CPU, but use `SWEEP_PC=0` while the owner needs the PC.
