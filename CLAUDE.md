# CLAUDE.md

@HANDOFF.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.
Parent rules (all repos on this VPS): `/home/coder/projects/CLAUDE.md`. Precedence: **`docs/core/MASTER_GUIDANCE.xml` (v12) wins over
this file**, this file wins over the parent file. MASTER_GUIDANCE holds the behaviour rules (autonomy, safeguards, MCP use, engineering,
git, task tracking, response format); this file holds the commands and the map of the code, so it does not repeat the rules. Read the XML
when a task touches tokens, scheduling, tracking or git hygiene.

## JavaScript is frozen (owner 2026-12-03, binding)

Rust is the main language. No fixes and no features in the JS bot body (`src/build/`, `src/work/` bot logic, `src/skills/`, `src/nav/`, `src/experts/`, `src/stack/`), and no
JS runs as comparison experiments. A change to Rust behaviour may break a test that uses JS as the oracle: retire that test, do not port the change back. Still JS and still
maintained only as far as Rust needs it: the web console and the test harness. Build behaviour is checked first on the Rust server (`scripts/sim/ci.sh`) and on a real world
only for what it cannot model; a run is stopped as soon as the fault under study is visible (minutes, not hours).

## The owner edits code too (owner 2026-12-10, binding)

The owner now works on the code by hand; `CONTRIBUTING.md` is their guide. Branches `fix/*` and `owner/*` are theirs: Claude only reads them
(no push, rebase, reset, delete or landing) unless the owner asks for that branch. Before editing the main checkout, check `git status`: uncommitted
files Claude did not write belong to the owner, so leave them alone and work in a worktree. Unmerged history is kept as `archive/*` tags, not branches.
When cleaning worktrees, never remove one that a running jobd job uses (land jobs use detached worktrees under ~/.local/state/jobd/jobs/l*/wt).

## Acceptance, main and deploys (owner 2026-12-11, binding)

- **Acceptance is "mostly works, runs end to end", not 100 % per part.** B2 (and work like it) is accepted when every T26 test runs to a verdict without
  harness crashes or hangs and reaches >= 80 % on an equal-seed Rust-server sweep (one plan expansion for both arms), and the one real run per task
  agrees. Remaining failures become known issues in REMAINING-WORK; do not keep iterating one part toward 100 %.
- **main is always in its best state.** Nobody pushes to main directly, the owner included: push to `main-stage` (or merge into it); the VPS gate tests
  it and advances main only when every check passes (GitHub branch protection requires the gate's status). Unit branches land on a local branch,
  then go to `main-stage`, never straight to main.
- **Operational environments follow main automatically.** The hub console (bots.i-yuki.com, tailnet 3034) and the creative and survival world
  consoles with their bot hosts run from a release of main (not from a developer checkout), updated by the deploy timer; a world with a running
  job is updated when the job ends (at most 6 h later).

## Where the work stands and what is open

`docs/proposed/REMAINING-WORK-20261206.md` is the ordered list of everything still to do (overview, scope, priority, failures caused, dependencies per item).
Read it before picking work; update it when an item closes.

## The Rust server (`tools/sim`) and its three checks (2026-12-06)

`tools/sim` is the server: a Rust port of vanilla 1.21.1 that must behave exactly like the real Fabric server, bugs, order and random draws included
(`docs/proposed/FABRIC-ENGINE-v1.md`; one page per ported unit in `docs/proposed/fabric-engine/unit-*.md`). It is checked against the REAL server three ways,
and a change is merged only when all three hold:

```bash
# Rust builds and tests go through scripts/pc/rust.sh: on THIS VPS by default since 2026-12-07 (owner: the PC is for the owner's own work; nice 10,
# RUST_JOBS=6), RUST_ON=pc only with the owner's permission (docs/guides/briefs/BRIEF-COMMON.md):
scripts/pc/gate.sh FILTER MIN                 # the working tree: tools/sim builds without warnings, every test passes, >= MIN test names contain FILTER
DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && cargo +1.99.1 test --release -q NAME'    # one test; `scripts/pc/rust.sh test` = the full suite (about 1 h)
# 1. differential test (docs/proposed/fabric-engine/dt.md): the same scenario on a throwaway real server (docker, tools/dt-mod) and on the Rust server
STRICT=1 scripts/dt/check.sh NAME...          # exit 0 = identical at every step, every saved NBT key counted; scenarios: tools/sim/dt/*.json
python3 scripts/dt/catalogue.py tools/sim/dt  # regenerate the scenarios from their source (catalogue*.py); known differences: tools/sim/dt/KNOWN_DIFF.txt
DT_TRACE=id scripts/dt/run.sh id              # every Level.random draw with its caller on both sides: how causes are found
# 2. world generation oracle (docs/proposed/fabric-engine/wg-oracle.md): chunks dumped by the real server (tools/wg-oracle-mod, scripts/wg/oracle.sh)
#    `cargo test --release wg7_oracle` prints `ORACLE wg-all total N/N`, `wg6_oracle` the chunks the server itself generates, `wg9_oracle` loot and structure mobs
# 3. host_sim (rust/aipbot/tests/host_sim.rs): the bot host on the server, byte-identical run to run
scripts/pc/validate.sh FILTER MIN             # THE MERGE GATE: all of the above; read its last line `VERDICT: OK` (never chain a push on a grep of the log)
```

The simulated CI (`scripts/sim/ci.sh`) is repeatable since 2026-12-06: the same commit gives the same `[det] <hash>` line in every `<test>-fixed.log`. It takes
`REF`, `TESTS`, `LABEL`, `JOBS`, `CI_ENV` as ENVIRONMENT variables and tests a commit fetched from GitHub: push work to a staging ref
(`git push origin HEAD:refs/heads/stage-<topic>`, `REF=origin/stage-<topic> scripts/sim/ci.sh`; NOT `main-stage`: that branch is the gate's input and goes to `main` when it passes) and run it before anything the bots can feel goes to `main`.
Exit 75 = another run holds the lock.

Work is done as units: one `jobd_agent` per unit in its own worktree with a test command, briefs in `docs/guides/briefs/` (COMMON, DT, WG, EFF), a unit page per
unit. A blocking `jobd_exec` / `jobd_wait` call is killed after about a minute at the MCP layer: start with `wait: false` and block on
`scripts/pc/waitany.sh ID...` (590 s). An agent cut off by a usage limit ends as `error` with its commits on its branch: continue it with an agent whose `cwd`
is that worktree. Efficiency work (`docs/proposed/efficiency/unit-*.md`) must keep outputs identical: the server bench digests (`E3_DIGEST`), the oracles, host_sim.

## Real servers: at most one run per large task (owner 2026-12-08, binding)

Bot behaviour is debugged on the Rust server; a real Fabric server is used at most ONCE per large task, as the final confirmation (owner: "the Rust
server is pointless unless we keep real-server testing to at most one run per large task"). Owner, same day: "it's strange to keep using a
wall-clock-based JVM once it's no longer one": nothing on the simulated path reads wall time; what a real server does in real time (chunk sending,
generation latency, stalls) is modelled in game ticks (TASK-20261208-094, docs/proposed/sim-real/). The T26 rates below remain the owner's acceptance
scale; they are measured in that one run, not used for iteration.

## Verification standard (owner 2026-11-14, binding, MASTER_GUIDANCE `<verification>` "T26 STANDARD")

Tests run on the test worlds of the current profile (Fabric 1.21.1 since 2026-11-25, `docker/tw/PROFILE`; 26.1.2 frozen; docs/implemented/TEST-WORLDS-T26.md): `scripts/t26/suite.sh <test> 3` (three NEW random-seed worlds in parallel, server-graded, the owner's
scale: <= 80 % failure, 90 % WIP, 100 % success). The six tests and their required rates are in that doc; `/dev run <test>` starts one from inside the game. The Forge real-world copy below is
history for now (MOD support is set aside).

## Verification standard, earlier (owner 2026-11-11, superseded by the T26 standard above)

Movement, escape and mining rates count only when measured on the REAL-WORLD TEST COPY of the play world (`scripts/real/`, docs/implemented/REAL-WORLD-VERIFICATION-v1.md):
random starts and targets in natural terrain (and the End pit), graded from the server, with a negative control. Targets: movement >= 80 %, escape >= 90 %, stuck-type pit failures <= 10 %.
The simulator (`rl3/`), `scripts/work/*_live.js` arenas and anything built with `/fill` are smoke tests, never evidence: the "28/28 live worlds" of MOVE-v3 were the simulator's own generators
and the running pit failed more than half of its units. State the world with every number.
`scripts/real/up|down|refresh` live in `/mnt/data/forgeaip-play/real/` (container `forgeaip-real`, 127.0.0.1:25572); `scripts/real/run.sh real_move.js|real_escape.js|real_pit.js`.
The real-world copy's volumes (`forgeaip-real_pristine`, `forgeaip-real_data`) were deleted with the play world on 2026-11-27 (owner): these scripts are history.

## Boot Protocol

1. Search the knowledge-DB (`search_knowledge` with `path_prefix` `repos/forge1201-MODED-AIPlayer/` and again `LLM-records/`) and run
   `schedule_check`. **Runtime state (tasks, hazards, `smoke_status`, change history) lives there, not in the repo.** Quote values, never
   invent them, report missing ones as missing. The schedule holds the AIPlayer task entries (006-014); a task's memory record is found by
   searching its id.
2. Do **not** read `docs/core/` in full. Read `GOAL.md` (purpose, the RL-policy/LLM split, the DPOD link) or `docs/ARCHITECTURE.md` only
   when the task touches goals or structure, and only the sections it needs (grep or ranged Read).
3. If the schedule has no active task, pick from `docs/proposed/`. Documentation map: `docs/README.md`.

`docs/core/STATE.yaml` is a frozen v10 snapshot (last entry `TASK-20261109-043`, which holds the most recent detailed results and limits
of the work console). Use it as history; do **not** update it. Keep the two single records `hazards` and `smoke_status` in the
knowledge-DB (`update_memory` in place, never duplicated); neither existed when searched on 2026-11-09, so create each once.

## Commands

There is **no Node.js on the VPS**. Run Node through the rootless docker (as `coder`, plain `docker`):

```bash
# All tests (the files listed in tests/suite.txt, one per line; must pass before smoke_status is recorded green). Node 20 or 22.11; NOT 22.23.4 (docs/LESSONS.md L2).
# (MASTER_GUIDANCE still says "7 files": tests/suite.txt is the truth; a new test file goes on its own line there.)
docker run --rm --network none -v "$PWD":/w -w /w node:20-slim npm test
# One file
docker run --rm --network none -v "$PWD":/w -w /w node:20-slim node tests/test_fml3_handshake_logic_pure.js
# Restore dependencies (node_modules is not tracked) / audit
docker run --rm -v "$PWD":/w -w /w node:20-slim npm ci
docker run --rm -v "$PWD":/w -w /w node:20-slim npm audit --omit=dev
```

RL environment on the VPS (docs/implemented/RL-INTERFACE-v1.md): `scripts/rl/up.sh` starts a Forge 1.20.1 server
(rootless docker, 127.0.0.1 only, tmpfs world), `python3 scripts/rl/verify_game_side.py` runs 20 game-side checks against it
(needs the DPOD checkout next to this repo), `scripts/rl/down.sh` removes it. The server is a long-running job: register it
on the schedule first (MASTER_GUIDANCE `<schedule>`).

Action layer benchmark (docs/implemented/SKILLS-v1.md), against the same server:

```bash
(cd docker/rl-server && docker compose --profile env run --rm -T --entrypoint node rl-env scripts/skills/bench.js --run-id b1 --seed 1 --reps 10 [--clutter 1] [--control noop] [--trials 12,40])
python3 scripts/skills/report.py exchange/b1 [exchange/b2 ...]    # per-command rates with Wilson 95 % intervals, failures
python3 scripts/skills/report.py exchange/b1 --trace 12            # one trial's timeline: phases, keys, position
```

Build world (docs/implemented/WORLD-v1.md): persistent modded server the owner joins over the tailnet (`100.77.246.23:25565`
-> `127.0.0.1:25567`), snapshots in `/mnt/data/forgeaip/snapshots`. Mods: vanilla + Create + optimisation only, pinned in
`modpack/forgeaip-create.lock.json` (docs/implemented/MODPACK-v1.md); `up.sh` syncs them to `/mnt/data/forgeaip/mods`:

```bash
scripts/world/up.sh | down.sh | restart.sh            # build world (restart after copying mods)
scripts/world/snapshot.sh <label> | --list             # also hourly (user timer) and before stop/restart/restore
scripts/world/test-up.sh <label|latest> ; test-down.sh # disposable tmpfs copy on 127.0.0.1:25568 for bots/benchmarks
scripts/world/restore.sh <label|latest>                # roll the build world back
scripts/world/reset.sh [--seed N] [--type normal|flat] # new world (default random natural seed), old one snapshotted
scripts/world/bot-up.sh | bot-down.sh                  # the LLM bot (vault record ollama/forgeaip), WebUI 127.0.0.1:3020
scripts/world/registry-dump.sh                         # after any lock change: rebuild + commit modpack/forgeaip-create.registry.json
(cd docker/world-server && docker compose --profile check run --rm intent-check)   # live LLM-path check on a test copy
(cd docker/world-server && docker compose --profile bench run --rm -T --entrypoint node bench scripts/skills/bench_lv2.js --run-id l1 --seed 1101 --bots 10 --follow <player>)   # LV2: natural terrain (after --pregen 1)
```

Learned walk and pit expert (docs/implemented/MOVE-v3.md, docs/implemented/PIT-EXPERT-v1.md; `rl3/`, Python/JAX, trained on the owner's PC GPU, polite: nice 10, GPU cap 35 %, pause file `C:\forgeaip\rl3\PAUSE`):

```bash
scripts/rl3-py.sh -m unittest rl3.tests.test_sim                  # simulator rules on the VPS CPU (moe-py image, no network)
scripts/rl3/pc.sh install ; scripts/rl3/pc.sh run NAME train --out /out/NAME --envs 1024 --updates 500 [--noise 2.0 --init /out/OLD/best.npz]   # movement policy
scripts/rl3/pc.sh run NAME pit-train --out /out/NAME --envs 1024 --updates 500 ; scripts/rl3/pc.sh status | tail NAME | pull NAME | stop NAME
scripts/rl3-py.sh -m rl3.cli export --params /out/NAME/best.npz --out /out/NAME/move3.json   # then copy to models/experts/move3.json (pit: pit-export -> models/experts/pit.json)
scripts/rl3-py.sh -m rl3.cli golden | pit-golden | scenarios --out /out/scn_a.json           # contract files of the JS ports (tests/golden_*.json) and the live worlds
scripts/work/live-demo.sh move3_live.js MODE=move3|legacy N=4 [PERTURB=1 TEMP=0.4] LIVE_OUT=/out/x.json   # live harness on the demo server, ONE client at a time (parallel runs overload it)
scripts/work/live-demo.sh pit_live.js --run-id pe1 --method expert|sweep --bots 2 --w 32 --d 16 --depth 4 --root /out --base-x 4000 --base-z 4000
```

Never stop test containers by image or ancestor filter (the production console shares the node image): name them (`live-demo.sh` does) and `docker kill <name>`.

Experts and router (docs/proposed/MOE-v1.md and MOE-v2.md, diagram docs/diagrams/moe-v2-architecture.svg; `moe/`, Python, runs in the `moe-py:1` image with the `moe-venv` volume, no network; v1 files in `/mnt/data/forgeaip/moe`, v2 in `/mnt/data/forgeaip/moe2` (`MOE_ROOT`)):

```bash
scripts/moe/test.sh                          # 16 unit tests
scripts/moe/train-all.sh [--par 3]           # train + evaluate the 12 experts on simulator shards (held-out worlds vps-s3/s4), controls: baseline.sh
scripts/moe/router.sh ; scripts/moe/chain.sh chain-placed xgb net 60   # XGBoost/LightGBM router; router + experts as one policy
```

MoE v2 on the owner's PC (only with the owner's permission, schedule hold; WSL2, no docker, runs at nice 10; docs/proposed/MOE-v2.md):

```bash
scripts/moe/pc.sh probe | install | status | peek TAG | report TAG | pull TAG | stop [NAME]   # install = simulator binary + moe package + scenarios -> ~/moe in WSL
scripts/moe/pc.sh run NAME train --tag TAG [--experts a,b] [--par 8] [--only-scenario S]     # train + held-out eval + controls per expert (scripts/moe/pc/jobs.py)
scripts/moe/pc.sh run NAME assemble --into TAG --sources p1,p2 ; run NAME router --tag TAG ; run NAME chain --tag TAG --scenario chain-placed --router rules|xgb --experts net|solver [--greedy-stall]
```

Pure bots (docs/proposed/WORKERS-v1.md; `src/work/`, map in src/work/README.md, not part of the RL action space): live pit check on a disposable server. The owner's Forge play world
(`forgeaip-play`, its console on 3020/3021, its restic backups and the systemd unit) was **deleted on 2026-11-27** (owner, schedule `sch_ZBtRD9GIw9NsH6X4`); the scripts below stay in
`/mnt/data/forgeaip-play/` as history. The standing servers now are Fabric 1.21.1 only: creative `scripts/t26/creative.sh` (25620) and survival Hard locked
`scripts/t26/survival.sh` (25630), both behind the one console on 3034 (`scripts/t26/console.sh`), docs/implemented/MIGRATION-1.21.1.md:

```bash
scripts/world/test-up.sh latest ; (cd docker/world-server && docker compose --profile bench run --rm -T -e MC_HOST=world-test -e RCON_HOST=world-test --entrypoint node bench scripts/work/pit_live.js --run-id p1 --bots 4 --kill 1) ; scripts/world/test-down.sh
/mnt/data/forgeaip-play/up.sh | down.sh [--purge] | check-mods.py   # second Forge server on 127.0.0.1:25569 (tailnet 25566)
/mnt/data/forgeaip-play/registry.sh                                 # after any change of its mods/: exact block table for the bots (registry.json)
/mnt/data/forgeaip-play/console-up.sh | console-down.sh             # the work console (web UI for pure bots: bots, pits, structure editor, builds), 127.0.0.1:3020, tailnet 3021
```

The work console (`src/work/web/`, `src/work/service/`, `public/work/`, docs/implemented/WORK-CONSOLE-v1.md; file map `src/work/README.md`) is ONE page for every world since 2026-11-29: `scripts/t26/console.sh up|deploy|test N` (hub `src/work/hub`, tailnet `100.77.246.23:3034` and, behind Cloudflare Access, `https://bots.i-yuki.com` (loopback 3020); a world picker over the worlds registry: creative, survival, test worlds 1-9, docs/implemented/WORLDS-REGISTRY-v1.md; ports 25620-25639 and 3030-3039 reserved, `scripts/t26/ports.sh check`; Brain page = router choices, expert results, inference load; the creative and survival consoles publish no port, the test world's console is `console.sh test N`). It has no token and no login (owner 2026-11-29; the network, i.e. loopback and the tailnet, or Cloudflare Access decides; a request with proxy headers and no valid Access assertion is refused),
reaches RCON, and is NOT the old WebUI: keep the hub's `X-Work` header and Origin check, the world consoles' session/CSRF (only the hub holds them), Host checks, the proxy-header refusal and closed validation when changing it. Bots there use the
play world's own table (`BOT_MOD_TABLE`). `aux_console/` (mod `aipconsole`: F12 web view of the console, Tag Tool item; build command in its README) is
installed on the owner's PC (the play server it was on is gone); `aux_mod/` is an older, unused project.

On the owner's PC (Windows/WSL2): `npm ci`, `npm test`, `npm run test:e2e`, `node index.js` (or `run.bat` / `./run.sh`).
Running the bot needs a Forge 1.20.1 server and an Ollama-compatible endpoint, which exist only on the owner's PC.

Rust bot host (docs/implemented/BOT-RUST-v1.md; `rust/aipbot`, std only, links `rust/aipcore` and `tools/sim`). **The default bot runtime on Fabric 1.21.1 since
2026-12-03**: `src/work/service/runtime.json` decides (BOT_RUNTIME=rust|js wins; Forge 1.20.1 and 26.x stay js). The JS bots stay the reference (parity oracle, corpus
recorder) and the way back (`BOT_RUNTIME=js`) until the owner's freeze of 2026-12-03 (above): they are no longer developed:

```bash
scripts/bot/test.sh [cargo test args]     # fmt, clippy -D warnings, every Rust test incl. the corpus parity levels (CORPUS=/mnt/data/forgeaip-play/corpus)
scripts/bot/build.sh | ensure.sh [--check]   # rust/aipbot/bin/aipbot (gitignored) + its source stamp; ensure.sh rebuilds only when stale (run.sh, ci.sh, the consoles call it)
scripts/t26/run.sh N test.js [BOT_RUNTIME=js]            # the harness: the host is started next to the test by src/work/service/remote.js
scripts/sim/ci.sh [CI_ENV="BOT_RUNTIME=js"]               # the simulated CI: rust = `aipbot sim serve` (bots + simulator in lockstep), js = scripts/sim/front.js
MAX_PLAYERS=60 scripts/t26/up.sh N --new ; scripts/t26/run.sh N swarm.js BOTS=50 WALK_MIN=10 PIT_MIN=5   # N bots in one host on a real world (RSS, CPU, server tick)
BOT_RUNTIME=js scripts/t26/creative.sh restart-console   # a standing console back on the JS bots (same data; removes its host container)
```

### Gate and auto-deploy (owner 2026-12-11, docs/implemented/OPS-GATE-DEPLOY-v1.md)

Nothing is pushed to `main` by hand, Claude included: push to `main-stage` (based on the current `main`). `scripts/ops/gate.sh` (user timer `aip-gate`, every 5 min)
judges the newest `main-stage` commit: npm test, npm audit (high/critical), `scripts/bot/test.sh`, `NAME=gate scripts/pc/validate.sh fast 14`, the simulated CI
(no test that passes on main may stop passing); PASS = GitHub status `aip-gate` success + fast-forward of `main`. Why a commit was refused:
`/mnt/data/forgeaip-play/ops/gate/last.json` and `runs/`. `scripts/ops/deploy.sh` (timer `aip-deploy`) builds a release per `main` commit in
`/mnt/data/forgeaip-play/deploy/releases/<sha>` and moves the creative and survival consoles + bot hosts (only when no job is `running` in their state.json, at most
6 h late) and the hub onto it, checks the hub, the proxy-header refusal and the listeners, and rolls back on a failed check; state in `/mnt/data/forgeaip-play/ops/deploy/`.
Both have `--dry-run` and `--selftest`. A manual `console.sh deploy` from the checkout mounts the checkout until the next tick (stop `aip-deploy.timer` first).

## Environment

LLM credentials: the vault record `ollama/forgeaip` first (value = key, fields `url`, `model`; read with the git-ignored
`config/vault-llm.conf`, see docs/implemented/WORLD-v1.md), `.env` as the fallback.

Copy `.env` values (file is git-ignored; never print or commit it):
- `OLLAMA_URL` full endpoint (e.g. `http://172.24.96.1:11434/api/generate`). In WSL2 `localhost` is the Linux VM, use the Windows gateway IP.
- `OLLAMA_MODEL` default `gpt-oss:20b-cloud`; `OLLAMA_API_KEY` bearer token; `OLLAMA_AUTH_SCHEME` default `Bearer` (empty = send key bare).
- Others: `docs/references/variable_map.md`.

## Repository layout

```
index.js            entry: AgentManager + WebUI (the debug WebSocket :3001 is started by each legacy bot_actuator child)
rl3/                RL-MOVE-v3 and pit expert trainer (JAX): simulator, PPO, export; runs on the PC GPU (docs/implemented/MOVE-v3.md, PIT-EXPERT-v1.md)
moe/                experts (one small PPO policy per item), rule planner, XGBoost/LightGBM router, chain; tools/sim is its environment (docs/proposed/MOE-v1.md)
rust/aipbot/        the bot host in Rust (proto, net, data, world, client, act, skills, stack, nav, build, experts, work, rl, host, rec): many bots per process, one world
                    store per world, the work service over a unix socket (host/service), the simulated CI (host/sim); design and parity levels: docs/implemented/BOT-RUST-v1.md
rust/aipcore/       planners and physics shared by aipbot (native) and the JS bots (src/core/aipcore.wasm, CORE-RUST-v1)
src/work/           pure bots, ~13 role folders (jobs, bot, service, web, operator, world, display): map and "where do I change X" in src/work/README.md; calls execute() only
src/skills/         the action layer: 14 commands built only from player inputs (body, planner, runner, commands/*), intents.js + llm_prompt.js for the LLM
src/build/           the structure builder for creative crews (docs/implemented/BUILD-v2.md): flight, placement into the air by vanilla's rules, survey/stages/repair; job kind `construct`
src/stack/           the router of the command stack (docs/implemented/COMMAND-STACK-v1.md): precondition failures + state -> the chain (unstick, move, equip ...); the only place that knows a remedy
src/experts/move3/ + src/experts/pit/   the learned cell-level walk (env.travel, setting move3) and the pit's station scoring network (pit method expert, setting pitExpert); models in models/experts/
src/skills_bot.js   the bot child process on the action layer (default; BOT_RUNTIME=legacy forks bot_actuator.js); src/vault_client.js reads LLM credentials
src/rl/             RL environment (env, controls, observation, goal, DPOD file-API runner); src/transport/ = login/FML3 factory shared with the actuator, mod_registry.js = exact mod blocks/items
modpack/            the mod set: lock (sha512), pack.py (server sync, .mrpack), install-client.ps1, the bot's block/item table
tools/registry-dump/  server-only Forge mod (Java) that writes that table on a disposable server
src/                runtime (agent_manager, bot_actuator + actuator/*, forge_handshake_state_machine, dynamic_registry_injector, middleware, llm_client, web_ui_server)
tests/              the files run by `npm test` (list: tests/suite.txt) (+ mocks, run_tests.js, smoke.js)
public/             WebUI (static)
aux_console/        Forge 1.20.1 mod `aipconsole` (Java/Gradle): F12 web view of the work console, Tag Tool; aux_mod/ = older unused companion mod
tools/sim/          THE RUST SERVER (forgeaip-sim; std only): src/serve (players, containers, entities, saving, commands, the dt runner), src/serve/mob (all mob
                    kinds, brains, goals, paths), src/wg (world generation: noise, surface, carvers, features, structures), redstone / fluid / ticking / light,
                    dt/ (differential scenarios + KNOWN_DIFF.txt); FABRIC-ENGINE-v1 and docs/proposed/fabric-engine/
tools/              dt-mod and wg-oracle-mod (Fabric mods for the real-server side of the differential test and the generation oracle), aipserver-mod,
                    registry-dump (Java), tblog (training log -> TensorBoard), site-finder, tickrate, train-dash, route
rust/aipserver/     wraps a server jar for normal mode (Fabric 1.21.1 + mods at 20 ticks/s or more); the Rust engine is the full-test mode
docker/             compose for a CUDA dev box, the full stack (forge-server), the RL server (rl-server) and the build world (world-server)
data/               system_presets.json + junk_list.json (tracked); data/sample/configs (mod dictionary); everything else here is runtime state and ignored
scripts/            tooling; scripts/adhoc = old probes, not tests
docs/               core/ (MASTER_GUIDANCE rules, GOAL; STATE.yaml frozen), ARCHITECTURE, LESSONS, guides, references, proposed, implemented, archive
```

## Architecture

The system connects a Mineflayer bot to a Minecraft 1.20.1 Forge server, bridging the incompatible FML3 protocol, and drives the bot using an LLM via a parent-process orchestrator. Full spec: `docs/ARCHITECTURE.md` (the code wins on conflict).

### Process Model

`index.js` → `AgentManager` (parent) → `skills_bot.js` (child via `fork()`; `bot_actuator.js` when `BOT_RUNTIME=legacy`), same IPC either way:
- Parent→Child: `EXECUTE_ACTION` (array of action objects)
- Child→Parent: `USER_CHAT`, `ERROR`, `STATUS`

The pure bots in `src/work/` are a separate process (`src/work/console.js`), not forked by `AgentManager`. Their runtime (`src/work/service/index.js`, decided by
`runtime.js`): **rust** (Fabric 1.21.1 default) = `RemoteWorkService` (remote.js), the same members over one `aipbot serve` host (JSON lines over a unix socket,
protocol v1, closed method list): in a test the host is a child of the harness; on a console it is a sibling container (`fabric121-aipbot-<world>`, compose
profile `rust`, the console's data dir shared, socket `aipbot.sock` 0600, no port, `AIPBOT_SHARED=1`: it outlives a console restart); **js** = the JS `WorkService`.
Direction (GOAL.md, MASTER_GUIDANCE `<constraints>`): the LLM is being confined to instruction-to-goal translation and the RL policy picks actions;
do not add LLM calls to a per-tick path. Today's `AgentManager` still plans with the LLM; that is the thing to move, not to extend.

`AgentManager` queues chat, enforces a 5 s LLM cooldown, and tracks in-flight LLM calls per bot (`activeLlmRequests`, keyed by botId). On a new `EXECUTE_ACTION` the legacy actuator sets `currentCancelToken.cancelled = true`, drains the queue, then awaits `isExecuting` before assigning a new token (prevents races).

### Forge mode and Fabric mode (2026-11-17, docs/implemented/SYNCMATICA-v1.md)

`src/transport/platform.js` (`MC_PLATFORM=forge|fabric`) picks `forge_bot.js` (FML3 host marker, handshake proxy, bypasses, chat hardening, mod registry) or `fabric_bot.js` (the vanilla protocol, nothing patched; the
26.1 item-component fix; the Syncmatica client `bot.syncmatica`); callers use `src/transport/index.js` (`createBot`, `attachHandshake`). Litematica blueprints: `src/transport/syncmatica.js` (placement list, download, share),
`src/work/jobs/litematic.js` (file -> Blueprint, placement with rotation / mirror), `src/work/jobs/orient.js` (block states as a search over clicked face, click height and look), the Build job `src/work/jobs/build.js`
(bottom-up, fluids last, temporary chains, state check), command `pour` for buckets. Test: `scripts/t26/run.sh N place_c.js` (an iron golem trap in the sky, five-trial standard 50 %).

### Forge Protocol Bridge (`src/forge_handshake_state_machine.js`)

Intercepts `login_plugin_request` and acts as a transparent proxy; `fml:loginwrapper` wraps `fml:handshake`. Disc 1 → mod list reply; 3 → buffer registry sync; 4 → Ack; 6 → complete. Emits `handshake_complete` with the buffered registry payload. The trigger is the host suffix `\0FML3\0` (breaks on Node 22.23.4, BUGFIX-20261030-002).

### Modded Block Registry (`src/transport/mod_registry.js`; old: `src/dynamic_registry_injector.js`)

Since TASK-20261031-020 the action layer and the RL env install mod blocks and items exactly: block/item ids decoded from the
handshake's registry sync, state counts, properties and collision boxes from `modpack/forgeaip-create.registry.json`
(`attachForgeHandshake(bot, {registry: 'auto'})`; vanilla Forge servers are left alone). Vanilla state ids are unchanged on
Forge; mod states follow in block-id order. The old heuristic below is kept only for the legacy actuator: it loads `data/sample/configs/mod_blocks_dictionary.json`, parses `namespace:blockname` from handshake buffers, deep-copies vanilla templates for mod blocks, and installs a Proxy on `registry.blocksByStateId` that resolves unknown IDs by binary search to the parent block (no pathfinder crashes).

### Action layer (`src/skills/`, TASK-20261031-016)

Every command is a sequence of per-tick input frames (movement keys, look, hotbar, attack/use, Q/F) applied by one `Body`;
`runner.js` runs it on the live clock with a tick budget and a per-tick trace and ends it with `ok` or a reason from a closed
taxonomy (`REASONS`). Success is the change the server sends back, never the bot's own prediction. `execute(bot, name, args)` in
`src/skills/index.js` is the entry point. Spec, command reference and measured success rates: `docs/implemented/SKILLS-v1.md`.

### Command stack (owner's architecture, 2026-11-12, `docs/implemented/COMMAND-STACK-v1.md`, binding)

operator / Pit / Build -> **router** (`src/stack/router.js`, rule-based) -> experts -> **atomic instructions** (`execute(..., {atomic: true})`, `src/skills/preconditions.js`) -> body -> mineflayer.
An instruction checks its own preconditions (each decidable from the state alone: `mine` = in reach and the right tool in hand), halts with `precondition_failed` and the measured value, and never walks,
equips or names a remedy; an expert refuses only for its own preconditions; only the router knows the remedy and decides from the whole state (far + stuck -> unstick, move, equip, mine). Rules for changes:
the top (console commands, `gather`, and jobs once `stackJobs` is on) goes through `env.command`, not `execute`; a new instruction gets its preconditions in `preconditions.js` and a rule in `router.decide`;
no robustness inside an instruction (no hidden approach, retry or tool swap): that is how the 2026-11-12 failures came about. `rawCommands` is for debugging only.

### Bot Actuator (`src/bot_actuator.js`, ~6.7k lines, plus `src/actuator/{ctx,environment,flight,tools,utils}.js`)

The old LLM-driven action path, kept as the rollback (`BOT_RUNTIME=legacy`). Since TASK-20261031-017 AgentManager forks
`src/skills_bot.js` instead: same IPC contract, intents from `src/skills/intents.js`, no background loops.

Initialises Mineflayer with pathfinder, collectblock, DynamicRegistryInjector and middleware.
- **Chat dedup**: 3 s window (`_chatDedup`) against Forge's double `player_chat` + `system_chat`.
- **`ensureToolFor(block)`**: skips fluid/air; crafts tools only for diggable solids.
- **`withTimeout(ms, promise)`** wraps every async action; per-block collect cap `Math.min(timeoutMs, 20000)`.
- **Pathfinder limits**: `thinkTimeout = 5000`, `tickTimeout = 5` (prevents heap exhaustion on mod terrain).
- **Actions**: come, goto, collect, give, place, craft, equip, eat, smelt, kill, sleep, brew, enchant, explore, navigate_portal, activate_end_portal, place_pattern, status, stop. The mapping from these to the 14 action-layer commands is in `docs/implemented/SKILLS-v1.md` (the old README action table is gone).

### LLM client, middleware

`src/llm_client.js`: Ollama / OpenAI-chat / OpenAI-completions via `extractText()`; returns `null` on any error (caller must check); API key stripped of BOM/control characters. Middleware: `event_debouncer.js` (500 ms VeinMiner debounce), `inventory_nbt_patch.js` (stackSize → INT_MAX, true count from `StorageCount`), `create_contraption_hazard.js` (Create contraption AABBs non-walkable).

## Task and docs workflow

- Task state: the knowledge-DB (schedule for status, one memory record per task; see MASTER_GUIDANCE `<task_tracking>`); specs in `docs/proposed/` → `docs/implemented/`; history in `docs/archive/` (before 2026-10-30, and the superseded notes archived on 2026-12-06). Exception: `docs/proposed/fabric-engine/`, `bot-rust/`, `efficiency/` and the specs they belong to (FABRIC-ENGINE-v1, SIM-SERVER-v1, CORE-RUST-v1) describe implemented work but stay where they are, because several hundred source comments cite those paths.
- After a code change: run the task's `validation_commands`, record each completed change as a memory entry tagged with its task id, and update `smoke_status` with the real last `npm test` date and result. Not `STATE.yaml`.
- A job that runs more than a few minutes (server, training, soak test, build) is registered on the schedule first (`schedule_add`), restart-safe (MASTER_GUIDANCE `<mcp>`).
- Docs are indexed into the knowledge-DB after each push: keep them accurate, give each doc a specific first heading and a one-sentence opening (`docs/README.md`).
- Commit format `TASK:<task-id> <type>: <description>`. Commit in coherent units; they reach `main` only through `main-stage` and the gate (OPS-GATE-DEPLOY-v1); local `main` equals `origin/main` when finished.
- Docs-only tasks do not modify `src/` or `tests/`.
- Before changing a symbol run scip-neo4j `analyze_change_impact` / `get_symbol_dependencies` / `check_symbol_constraints` with `repo=https://github.com/I-yuki-0424/forge1201-MODED-AIPlayer`; use `get_index_status` to confirm the index is active, else read the code.
- Do not track `node_modules`, build output, logs, runtime `data/*.json`, JDKs. Git LFS: archives only (`docs/LESSONS.md` L1).
- Security: WebUI/debug WS are unauthenticated and must stay on loopback (L3). Dependency advisories: `TASK-20261030-004`.
