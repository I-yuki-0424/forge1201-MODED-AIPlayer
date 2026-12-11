# OPS-GATE-DEPLOY-v1: the main-stage gate and the automatic deploy of the standing consoles

Every change reaches `main` only through the branch `main-stage` and a gate on the VPS that runs all checks; the standing consoles and their Rust bot hosts follow `main` on their own, a world only when its bots have no running job (owner decisions of 2026-12-11, TASK-20261211-096).

## 1. The flow

```
owner / Claude  --push-->  main-stage  --gate (scripts/ops/gate.sh, every 5 min)-->  main  --deploy (scripts/ops/deploy.sh, every 5 min)-->  creative, survival, hub
```

- People push to `main-stage` (or merge into it), never to `main`. GitHub branch protection on `main` requires the commit status `aip-gate`.
- The gate always judges the **newest** `main-stage` commit S against `main` M. A commit replaced on `main-stage` during a run is never judged on its own.
- On PASS the gate sets the status `aip-gate` = success on S and pushes S to `main` as a fast-forward (`git push origin S:refs/heads/main`, never forced).
- The deploy turns each new `main` commit into a release and moves the services onto it: each world when it is idle, or 6 h after it fell behind at the latest. The hub moves right away.

## 2. The gate (`scripts/ops/gate.sh`)

Nothing to do when: `main-stage` does not exist, S == M, S is already in `main` (an old scratch use of `main-stage`), or S is already judged (`state.json`).

The gate does not start when another gate run holds the lock, or when `/` has less than 60 GB free (`GATE_MIN_FREE_GB`). It tries again on the next tick.

FAIL at once when M is not an ancestor of S: "not based on main". Rebase `main-stage` on `main` and push again.

The checks run in a detached worktree at S (`/mnt/data/forgeaip-play/ops/gate/wt`, reset each run) and stop at the first failure:

| | check | FAIL when |
| --- | --- | --- |
| a | `npm test` (node:20-slim, `--network none`, node_modules of S's `package-lock.json` mounted read-only) | exit != 0 |
| b | `npm audit --omit=dev --audit-level=high --json` | any high or critical advisory (the counts are kept in the report) |
| c | `scripts/bot/test.sh` (fmt, clippy -D warnings, every aipbot test) | exit != 0 |
| d | `NAME=gate scripts/pc/validate.sh fast 14` (the merge gate: tools/sim gate, oracles, host_sim, differential catalogue) | the last line is not exactly `VERDICT: OK` |
| e | the simulated CI, `REF=<S's sha> scripts/sim/ci.sh` (the gate's own history `ops/gate/simci`, own clone `ops/gate/simci-repo`) | a test that passes on main's last gated commit does not pass on S (a regression) |

For (e) the verdicts are read from the run's record in `ops/gate/simci/history.jsonl` (`scripts/ci/history.js`), keyed by `name/kind`.

- The baseline is the verdict set of main's last gated commit, kept in `state.json` (`baseline`).
- When there is none, or `main` moved without the gate, the gate first runs the simulated CI on M to record one.
- Every other change (fail to pass, a time) is reported in the run log, not judged.

There are three outcomes:

- **PASS**: the status is success and `main` moves to S. If posting the status or the push fails, the PASS is kept as unpublished, and only the publishing is retried on the next tick.
- **FAIL**: the status is `failure`, with a description of at most 140 characters naming the check (a status that could not be posted is posted on the next tick). S is not judged again: push a new commit.
- **ERROR**: the cause is outside the commit (`npm ci`, the audit service unreachable, the simulated-CI lock held by a manual run, the worktree). Nothing is posted, and S is judged again on the next tick.

Every check has a time limit (npm test 45 min, bot tests 3 h, validate 5 h, simulated CI 4 h); a check that times out counts as FAIL.

`--dry-run` fetches and prints the decision. `--selftest` checks the decision logic offline: ancestor, already judged, regressions, disk floor, the parsers.

### Where to see why a commit was refused

- On GitHub: the commit's status `aip-gate` (its description names the check).
- `/mnt/data/forgeaip-play/ops/gate/last.json`: sha, main, verdict, description, each check with result, seconds and detail.
- `ops/gate/runs/<time>-<sha8>.log` (kept 90 days; deploy logs 30 days): the whole run, plus `.npmtest.log`, `.audit.json`, `.bottest.log` and `.validate.log` next to it. The simulated CI's own folder is `/mnt/data/forgeaip-play/t26/out/simci-<id>-gate`.
- `ops/gate/state.json`: `judged` (sha -> verdict, description, report, published) and `baseline`.
- `ops/gate/last-poll`: the last tick's decision.

To judge the same commit again after an ERROR, do nothing. After a FAIL whose cause was outside the commit, delete its entry: `jq 'del(.judged["<sha>"])'` on `state.json`.

## 3. The deploy (`scripts/ops/deploy.sh`)

Releases are blue/green: `/mnt/data/forgeaip-play/deploy/releases/<sha>` is a detached worktree of the deploy clone (`deploy/repo`) at `origin/main`. Each release gets:

- `node_modules`: hard links of the previous release's when `package-lock.json` is unchanged, else `npm ci` in docker;
- `rust/aipbot/bin/aipbot` from `scripts/bot/ensure.sh`;
- a passing `tests/test_modules_load_pure.js`.

Then `.ready` is written and `deploy/current` points to the release. A release that fails to build three times is marked `bad` and skipped until the next `main`.

`current` means "the newest release that built"; the timers run the ops scripts from it. Which release a service runs is its containers' `/app` mount, recorded in `state.json` (`services.<w>.path`). A rollback therefore moves the service, not `current`.

The containers mount the release's real path, never `current`. `AIP_REPO=<release> <release>/scripts/t26/<world>.sh restart-console` recreates the world's bot host and its console, and `console.sh hub` recreates the hub. All compose files take `AIP_REPO`.

Per standing world (creative, survival):

- **Running job**: the world's `console-data/<world>/state.json` has an entry in `.jobs` with `.state == "running"` (written by the Rust host, `rust/aipbot/src/host/service/state.rs`, and by the JS service). The hub's `/api/worlds` `running` count must also be 0. An unreadable `state.json` counts as busy.
- **When it moves**: at once when idle. When busy, it waits until 6 h (`DEPLOY_MAX_WAIT`) after the world first fell behind, then it is deployed anyway (`deploy-forced`). Newer releases do not restart that 6 h clock.
- **Stopped worlds**: a world whose console is not running is left alone.
- **The hub**: it has no jobs and moves on the first tick, after the worlds.

### Checks after each restart (security included)

1. The console's (and the bot host's) `/app` mount is the release (`docker inspect`).
2. The hub answers `http://100.77.246.23:3034/api/worlds` with 200, and lists the world as `up`.
3. `127.0.0.1:3020/api/worlds` gives 200 without proxy headers (the control). With `X-Forwarded-For` and no Access assertion it gives **403** (`src/work/hub/server.js`: proxy headers without a valid `Cf-Access-Jwt-Assertion` are refused). With `Cf-Connecting-Ip` and a bad assertion it also gives **403**.
4. `ss -ltn` shows no new listener outside loopback (127.0.0.0/8, ::1) and the tailnet (100.77.246.23, fd7a:115c:a1e0::/48).

On a failed check the service is restarted on the `/app` source it had before: the previous release, or the developer checkout at the first cut-over. This is recorded in `state.json` (`services.<w>.rollback`: when, where to, why, and the checks after the rollback), and that sha is not tried again for that service (`services.<w>.failed`).

Pruning keeps the newest 3 releases (`DEPLOY_KEEP`), plus every release that a container mounts or that a rollback needs.

State and reports live in `/mnt/data/forgeaip-play/ops/deploy/`:

- `state.json`: `services.<creative|survival|hub>` (sha, path, previous, deployed, how, pending_since, failed, rollback) and `releases`;
- `last.json`;
- `runs/<time>-<sha8>.log`. A tick with nothing to do writes nothing.

The other modes: `--dry-run` prints the plan, `--prepare` makes the release and `current` but restarts nothing, and `--selftest` checks the decision logic offline (busy detection, the 6 h rule, pending clock, pruning, rollback choice, listener diff).

### Rolling back by hand

```bash
ls -t /mnt/data/forgeaip-play/deploy/releases/                 # the kept releases (newest first by .ready)
R=/mnt/data/forgeaip-play/deploy/releases/<sha>                # or /home/coder/projects/forge1201-MODED-AIPlayer
AIP_REPO=$R $R/scripts/t26/creative.sh restart-console         # same for survival.sh; the hub: AIP_REPO=$R $R/scripts/t26/console.sh hub
systemctl --user stop aip-deploy.timer                          # else the next tick moves it forward again; start it when main is fixed
```

A bad commit on `main` is fixed by a new commit through `main-stage` (a revert), not by resetting `main`.

**A manual `scripts/t26/console.sh deploy` (or `creative.sh restart-console`) from the developer checkout now remounts the developer checkout.** The next deploy tick moves the service back to the release. Stop `aip-deploy.timer` first when you want the checkout to stay.

## 4. What the owner does

- Work on `fix/*` or `owner/*` as before (CONTRIBUTING.md), then `git push origin HEAD:main-stage` (or merge into `main-stage` and push). Never push to `main`.
- `main-stage` must be based on the current `main`: `git fetch && git rebase origin/main` first. Otherwise the gate refuses with "not based on main".
- Watch the commit's `aip-gate` status on GitHub. When it is green, `main` has the commit, and the consoles follow within minutes (a busy world within 6 h).

## 5. Units and cut-over

`deploy/systemd/aip-gate.{service,timer}` and `aip-deploy.{service,timer}` are user units (oneshot, Nice=10, every 5 min after boot and after the last run). They run the scripts of the deployed release (`/mnt/data/forgeaip-play/deploy/current/scripts/ops/`), so a change to the gate takes effect only after it passed the gate itself.

Install them by hand once:

1. Land this branch on `main`, and make sure the developer checkout is on a commit that has it: it is the first rollback target, and its `console.sh` needs `hub` and the bot-host recreate.
   Check that the gate can push: `git -C <a clone> -c credential.helper= -c 'credential.helper=!gh auth git-credential' push --dry-run origin origin/main:refs/heads/main`.
   `npm audit --omit=dev --audit-level=high` on main's package-lock.json (2026-12-11) reports 3 high advisories (ws 8.0-8.22.2, engine.io <= 6.6.12, socket.io-adapter
   2.5.2-2.5.8; fixes available): the gate would refuse every commit until a lock update (`npm audit fix`) lands. Make that the first commit through `main-stage`.
2. Run `scripts/ops/deploy.sh --prepare` (it makes the first release and `current`; nothing restarts).
3. Run `scripts/ops/gate.sh --dry-run`, then `cp deploy/systemd/aip-*.{service,timer} ~/.config/systemd/user/ && systemctl --user daemon-reload`.
4. Run `systemctl --user enable --now aip-gate.timer aip-deploy.timer`.
5. On GitHub, require the status check `aip-gate` on `main` (and do not require pull requests). The gate's direct push passes the protection because S already carries the success status.
