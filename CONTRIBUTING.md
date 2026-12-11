# Working on forge1201-MODED-AIPlayer by hand: branches, builds, gates and what not to break

This page is for people who edit the code themselves, next to the Claude Code sessions that also work here (owner 2026-12-10).
`CLAUDE.md` holds the full map of the code and every command; this page lists only what a human change has to respect.

## 1. The repository is PUBLIC

GitHub shows this repo as public. (The VPS-wide `/home/coder/projects/CLAUDE.md` says otherwise, and it is wrong about this repo.)

- Never commit `.env`, `config/vault-*.conf`, tokens, real hostnames or keys, the owner's schematics
  (`/mnt/data/forgeaip-play/schematics/` stays out), world saves or logs.
- `.gitignore` covers the usual ones. Run `git status` before every commit anyway.

## 2. Branches

- `main` is the only long-lived branch. Everything runs from it: consoles, the simulated CI, sweeps.
- **Nobody pushes to `main`** (owner 2026-12-11). Push to `main-stage` instead: `git fetch && git rebase origin/main && git push origin HEAD:main-stage`
  (or merge your branch into an up-to-date `main-stage` and push that). The gate on the VPS (`scripts/ops/gate.sh`, every 5 min) runs every
  check of section 5 on the newest `main-stage` commit and fast-forwards `main` to it only when all pass; GitHub requires its status `aip-gate`.
  Why a commit was refused: its `aip-gate` status on GitHub, then `/mnt/data/forgeaip-play/ops/gate/last.json` and `runs/` (docs/implemented/OPS-GATE-DEPLOY-v1.md).
- Work on a short-lived branch from an up-to-date `main`. Name it `fix/<topic>` or `owner/<topic>`.
  - Claude sessions do not push to, rebase or delete branches with these prefixes.
  - Claude's own unit branches are made by jobd and are deleted once landed.
- Keep a branch small and rebase it on `main` before you push it to `main-stage`. Scratch runs of `ci.sh` use another ref (`stage-<topic>`, `fix/<topic>`): whatever is on `main-stage` goes to `main` when it passes. Claude lands units into `main` several times a day, so an old branch
  conflicts quickly.
- Unmerged history is kept as tags, not branches: `git tag -l 'archive/*'`. These are b2water (tried and rejected; its unit page is
  on the tag), t090-a-ground and t090-r-rails (TASK-090 work superseded by the A0 merge), and two
  old March branches.
- Do not edit inside the main checkout on the VPS (`/home/coder/projects/forge1201-MODED-AIPlayer`) while a Claude session is working in
  it. Use your own clone (PC) or your own worktree:
  `git worktree add ../aip-<topic> -b fix/<topic> main`.

## 3. Commits

- Message: `TASK:<task-id> <type>: <what and why>`, for example `TASK:20261208-094 fix: ...`. The types are fix, feat, perf, test, docs and chore.
  Use the task id of the work (the schedule / `docs/proposed/REMAINING-WORK-20261206.md`), or `TASK:owner` if there is none.
- One coherent change per commit.
- A behaviour change and its unit page under `docs/proposed/...` go in together.

## 4. Toolchain and builds

- Rust `1.99.1` (`rust-toolchain.toml`, with rustfmt and clippy). Every crate is std only: **add no crates.**
- Crates:
  - `tools/sim`: the Rust server;
  - `rust/aipbot`: the bot host;
  - `rust/aipcore`: shared planners and physics, also built to `src/core/aipcore.wasm`;
  - `rust/aipserver`: wraps the real server jar.
- On your PC: `cd tools/sim && cargo test --release` and `cd rust/aipbot && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.
- On the VPS, builds go through `scripts/pc/rust.sh`: a container at nice 10, so the shared box stays usable. Claude never builds on your
  PC.
- After changing `rust/aipcore`, rebuild the wasm with `scripts/core/build.sh` and commit `src/core/aipcore.wasm` with the change. The JS
  tests load it.
- Node 20 for the JS tests: `docker run --rm --network none -v "$PWD":/w -w /w node:20-slim npm test`. The list of test files is
  `tests/suite.txt`; a new test file goes on its own line there.

## 5. The gates (what "done" means)

| check | command | when |
| --- | --- | --- |
| GitHub CI | runs by itself on push to main and on pull requests: `npm test` + `tools/sim` tests | every push |
| unit gate | `scripts/pc/gate.sh FILTER MIN`: tools/sim builds without warnings, all tests pass, at least MIN test names contain FILTER | every Rust change |
| merge gate | `scripts/pc/validate.sh FILTER MIN`: gate, world-generation oracles, host_sim, the whole differential catalogue (strict). Read its LAST line, `VERDICT: OK` | before anything goes to `main` that touches `tools/sim` or `rust/` (about 1 h on the VPS) |
| bot behaviour | `scripts/sim/sweep.sh LABEL PLAN` (many seeds over VPS + PC, one table) or `REF=origin/<branch> scripts/sim/ci.sh` | every change the bots can feel |
| **the main gate** | automatic on push to `main-stage` (`scripts/ops/gate.sh`): npm test, npm audit (high/critical), `scripts/bot/test.sh`, `validate.sh fast 14`, the simulated CI without regressions against main | every change to `main`; nothing else reaches `main` |

- `ci.sh` and `sweep.sh` test a pushed ref, not your working tree. Push your branch first, then pass `REF=origin/fix/<topic>`.
- A real Minecraft server is used at most once per large task, as the final confirmation (owner rule of 2026-12-08). Iterate on the Rust server.

## 6. Rules for the Rust server (`tools/sim`)

It must behave exactly like vanilla Fabric 1.21.1: block for block, packet for packet, random draw for random draw.

- No wall clock on the simulated path. `scripts/sim/wallclock_lint.sh` must stay ok. Model real-time effects in game ticks.
- No iteration over `HashMap`/`HashSet` where the order matters, no threads that change the order of results, no `unsafe`.
- Any `tools/sim` change can change the `[det]` hashes, the world-generation oracle (`ORACLE wg-all total N/N` must stay 100 %) and the
  differential catalogue. A scenario that differs must be listed in `tools/sim/dt/KNOWN_DIFF.txt` with a reason, or be fixed.
- A ported mechanic is proved against the real server with a differential scenario (`docs/proposed/fabric-engine/dt.md`,
  `STRICT=1 scripts/dt/check.sh NAME`), not by reasoning.
- The per-seed generation cache (`/mnt/data/forgeaip-play/sim/gencache`) is keyed by a hash of all `tools/sim` sources, so it never
  serves stale chunks. Delete it only to free disk.

## 7. Rules for the bots

- The JavaScript bot body is frozen (owner 2026-12-03): `src/build/`, `src/work/` bot logic, `src/skills/`, `src/nav/`, `src/experts/`, `src/stack/`.
  Change the Rust bot (`rust/aipbot`) instead.
  - When a Rust change breaks a test that uses the JS as its oracle, retire that test. Do not port the change back to JS.
- The command-stack layering is binding (`docs/implemented/COMMAND-STACK-v1.md`): instructions check only their own preconditions, and
  only the router knows remedies.
- Bots play survival without cheats (no creative flight, items or placing into the air).

## 8. Shared machine

- The VPS runs live services from fixed places:
  - the consoles (`bots.i-yuki.com`, ports 3020/3034);
  - the creative and survival servers;
  - `aipsim-human` (your Rust-server world on 25632).
  They follow `main` by themselves (`scripts/ops/deploy.sh`, every 5 min, from releases in `/mnt/data/forgeaip-play/deploy/releases/`;
  a world only when its bots have no running job, at most 6 h late). A manual `scripts/t26/console.sh deploy` from your checkout mounts
  your checkout until the next deploy tick: stop `aip-deploy.timer` first if you need that (`scripts/sim/human.sh` is not managed).
- Stop containers by name, never by image (`docker kill <name>`): the production console shares the node image.
- Disk fills up with cargo `target/` folders. Reuse an existing target dir, and remove a worktree when its branch has landed.

## 9. Handing a branch to Claude

Push the branch and tell the session which branch it is and what it is for. Claude then runs the gates and the sweep, reports, and pushes
it to `main-stage`; the gate moves it to `main` when every check passes.

- To have Claude continue your work, say so. Otherwise it treats `fix/*` and `owner/*` as yours and only reads them.
- `HANDOFF.md` holds the current state, what is running and what is next. It is imported by `CLAUDE.md`, so every new session reads it first.
