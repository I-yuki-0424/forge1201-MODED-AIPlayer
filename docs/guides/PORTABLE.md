# Running, building and developing in one simple container

This guide shows how to go from a clean clone to a passing simulated test with nothing but Docker, and what still needs the VPS (owner request 2026-12-12).

## Three commands

```bash
git clone https://github.com/I-yuki-0424/forge1201-MODED-AIPlayer.git && cd forge1201-MODED-AIPlayer
scripts/dev.sh build          # builds the image on first use (about 420 MB), `npm ci`, then aipbot + tools/sim in release mode
scripts/dev.sh sim move_a     # one test of scripts/ci/plan.txt on the Rust server, all inside the container
```

Only Docker is needed on the host (Linux, WSL2 Ubuntu 22.04+, this VPS; rootless or not). Nothing else is mounted: the checkout goes to `/w`, the data
root is `./.aip-data` (git-ignored: generated worlds, the world-generation cache, results in `.aip-data/t26/out/dev-<test>/`, build directories),
and two named volumes (`aip-dev-cargo`, `aip-dev-npm`) hold the cargo and npm caches. Inside the container the same script runs directly.
On WSL2 clone into the Linux file system (`~/`), not `/mnt/c`: the builds are about ten times slower on the Windows mount.

| command | what it does |
| --- | --- |
| `scripts/dev.sh build` | `npm ci` when `node_modules` is missing, `scripts/bot/ensure.sh` (rust/aipbot/bin/aipbot, rebuilt only when its sources changed), `tools/sim/build.sh` |
| `scripts/dev.sh test` | `scripts/bot/test.sh --lib` (rustfmt check, clippy `-D warnings`, the unit tests of rust/aipbot) and `npm test`. Suites that need a real-server corpus or cached world skip themselves |
| `scripts/dev.sh sim TEST [NAME=value ...]` | one test of `scripts/ci/plan.txt` (`move_a`, `move_n`, `tags`, `place_a`, ...) with the plan's seed and arguments, extra `NAME=value` arguments appended |
| `scripts/dev.sh shell` | a shell in the container |

`AIP_JOBS` (default 6) sets the compile jobs; everything runs at `nice -n 10`. `AIP_DEV_IMAGE` names another image.

### What `sim` is, and what it is not

`sim` does not use `scripts/sim/ci.sh` (that one clones from GitHub, starts one docker container per test and reads the pristine region files a real server made
for each seed, 84 MB per seed, under `$AIP_DATA/sim/worlds/`). It runs the way a line of `scripts/sim/sweep.sh` does: a world with the plan's seed and no
region files, which the Rust server generates (the world-generation oracle holds it identical to the real generator), the host `aipbot sim serve` with the
simulator linked in, and the harness test through `scripts/sim/seed_probe.js` (`PROBE_TEST=move_a.js`). Differences from the CI's number: the spawn is the vanilla
spawn of the seed (not the cached world's `0,57,0`), so rates are the sweep's kind of evidence, not a CI-regression verdict. The login capture is compiled into aipbot.

The exit code is the test's: 0 = every trial passed, 1 = the run worked and a trial failed (the bots' verdict; the simulator is deterministic, so the same
commit gives the same answer), 2 or more = the run itself broke. `move_a` on its plan seed ends with 3 of 4 trials (one bot dies on the north line): exit 1.
`scripts/dev-selftest.sh` accepts 0 and 1, because it proves the environment, not the bots.

Measured on this VPS (12 cores, nice 10, 6 jobs): image build 1 min; `build` from a clean clone 8 min 20 s (npm ci, aipbot and forgeaip-sim); `sim move_a` 9 min 1 s
(game time 348 s at 20x, world generation included); `test` 14 min (clippy, the Rust unit tests, 125 JS test files) on the same, loaded, box.

## Proof

`scripts/dev-selftest.sh` clones HEAD into a temporary directory, with no other mount, runs `scripts/dev.sh build` and `scripts/dev.sh sim move_a`, and prints
`SELFTEST OK`. Run it after every change to the files on this path.

## VS Code / code-server

"Reopen in Container" with `.devcontainer/devcontainer.json`: it builds `docker/dev.Dockerfile`, mounts the checkout at `/w`, runs as user `dev` (uid 1000, adjusted to
yours on Linux and WSL2), uses the same two cache volumes and `AIP_DATA=/w/.aip-data`. Run the four commands in its terminal. On rootless docker the container user
must be root (= you): use `scripts/dev.sh shell` there instead of the devcontainer.

## The runtime image

`docker/run.Dockerfile` (multi-stage: build aipbot release with the pinned toolchain, then Debian slim with only the binary and `models/experts`; 168 MB, 10 min to build on the loaded VPS; the dev image is 419 MB):

```bash
docker build -f docker/run.Dockerfile -t aip-run .
docker run --rm aip-run aipbot --help
docker run --rm -v "$PWD/world":/world:ro -e RCON_PASSWORD=sim -e REGIONS=/world/region -e SIM_SEED=1 -e SIM_SPAWN=auto -v "$PWD/run":/run/aip aip-run \
    aipbot sim serve --socket /run/aip/host.sock --data /run/aip/data --rcon 127.0.0.1:25575 --max-bots 64
```

No world, blueprint, vault or token is in the image or its build context (`docker/run.Dockerfile.dockerignore`).

## Files that follow this guide, and those that do not

On the path of the four commands everything follows `AIP_DATA` (scripts/env.sh) and runs natively inside the container (`AIP_NATIVE=1`):
`scripts/bot/{ensure,build,stamp,test,sim_run}.sh`, `tools/sim/build.sh`, `scripts/t26/profile.sh` (only sourced), `scripts/sim/seed_probe.js` (`PROBE_ROOT`),
`scripts/t26/lib.js` (`T26_OUT`). Not touched, and still VPS-bound:

- `scripts/sim/ci.sh`, `sweep.sh`, `sweep_line.sh`, `seed_run.sh`, `regions.sh`: one docker container per test, the cached pristine worlds, the PC shard of sweeps.
- `scripts/pc/rust.sh`, `gate.sh`, `validate.sh`: builds and the merge gate on the VPS or the owner's PC (`RUST_ON`), fixtures in `$AIP_DATA` (corpus, wg oracle, dt).
- `scripts/t26/*` (up, run, suite, console, creative, survival): real Fabric test worlds in docker compose on the rootless docker of the VPS.
- `scripts/ops/gate.sh`, `deploy.sh`, the consoles and the hub (`scripts/t26/console.sh`): the standing servers, Cloudflare Access, the tailnet, systemd timers.
- `scripts/dt/*`, `scripts/wg/*`: the differential test and the generation oracle need a real server in docker (tools/dt-mod, tools/wg-oracle-mod).

## What still needs the VPS, and why

- **Real Fabric 1.21.1 test worlds** (`scripts/t26/suite.sh`, the owner's acceptance rates): a real server with Docker Compose and mods pinned by hash; the single real run per large task.
- **The consoles and deploy** (`scripts/ops/*`, `scripts/t26/console.sh`): tailnet and Cloudflare Access, systemd user timers and the standing worlds' data.
- **The merge gate** (`scripts/pc/validate.sh`: about an hour, the whole differential catalogue and the generation oracle against chunks dumped by real servers) and
  **the cached CI worlds and corpus** under `/mnt/data/forgeaip-play`: made by real servers, too large for the repository.
- **Wide sweeps** (`scripts/sim/sweep.sh`): spread over the VPS cores and the owner's PC.
