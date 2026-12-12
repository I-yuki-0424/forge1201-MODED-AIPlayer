#!/usr/bin/env bash
# scripts/dev.sh build | test | sim TEST [NAME=value ...] | shell    the portable entry (docs/guides/PORTABLE.md): the same four commands on a plain Linux box, WSL2 and the VPS.
#   build       aipbot (rust/aipbot/bin/aipbot) + tools/sim release, after `npm ci` when node_modules is missing
#   test        the fast Rust checks (fmt --check, clippy -D warnings, cargo test --lib of rust/aipbot = scripts/bot/test.sh) and npm test (the full Rust suites: scripts/pc/validate.sh)
#   sim TEST    one test of scripts/ci/plan.txt (move_a, tags, place_a ...) on the Rust server, on a world the server generates from the plan's seed (no cached
#               real world), results under $AIP_DATA/t26/out/dev-TEST/; exit code = the test's (0 = every trial passed, 1 = a trial failed: the bot's verdict, the run itself worked, 2+ = the run broke)
#   shell       a shell in the container
# On the host this starts the dev image (docker/dev.Dockerfile, built on first use) with the checkout at /w, the cargo and npm caches in named volumes, the
# user id of the caller (rootless docker: container root = the caller) and no other mount; inside it (AIP_IN_DEV=1) it runs directly. AIP_DATA=./.aip-data.
# Settings: AIP_JOBS (compile jobs, default 6; everything runs at nice 10), AIP_DEV_IMAGE (another image).
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cmd=${1:-}; [ $# -gt 0 ] && shift
case $cmd in build|test|sim|shell) ;; *) sed -n 2,11p "$0"; exit 2 ;; esac

if [ -z "${AIP_IN_DEV:-}" ]; then
  # ---- on the host: start the container (docker only) ----
  command -v docker >/dev/null || { echo "dev.sh: docker is needed on the host (or run it inside the dev container)" >&2; exit 2; }
  img=${AIP_DEV_IMAGE:-aip-dev:$(cat "$here/rust-toolchain.toml" "$here/docker/dev.Dockerfile" | sha256sum | cut -c1-12)}
  docker image inspect "$img" >/dev/null 2>&1 || nice -n 10 docker build -q -f "$here/docker/dev.Dockerfile" -t "$img" "$here" >/dev/null
  # rootless docker maps the caller to container root: --user 0:0 (= the caller), else the image user could not write the checkout
  user=(--user "$(id -u):$(id -g)"); docker info --format '{{.SecurityOptions}}' 2>/dev/null | grep -q rootless && user=(--user 0:0)
  tty=(); [ -t 0 ] && [ -t 1 ] && tty=(-it)
  exec docker run --rm --init "${tty[@]}" "${user[@]}" --add-host sim:127.0.0.1 -e "AIP_JOBS=${AIP_JOBS:-6}" \
    -v "$here":/w -w /w -v aip-dev-cargo:/cache/cargo -v aip-dev-npm:/cache/npm "$img" scripts/dev.sh "$cmd" "$@"
fi

# ---- inside the container ----
cd "$here"
export CARGO_BUILD_JOBS=${AIP_JOBS:-6} KEEP_TARGET=1
. scripts/env.sh                                  # AIP_DATA (set by the image: /w/.aip-data), AIP_NATIVE=1
mkdir -p "$AIP_DATA"
npm_ci() { [ -d node_modules/mineflayer ] || nice -n 10 npm ci --no-audit --no-fund; }

case $cmd in
  shell) exec bash ;;
  build) npm_ci; nice -n 10 scripts/bot/ensure.sh; nice -n 10 tools/sim/build.sh ;;
  test)  npm_ci
         nice -n 10 scripts/bot/test.sh --lib             # clippy -D warnings + the unit tests of rust/aipbot (the suites that need a corpus or a real world skip)
         nice -n 10 npm test ;;
  sim)   test=${1:?sim TEST (a name in scripts/ci/plan.txt)}; shift
         npm_ci; nice -n 10 scripts/bot/ensure.sh
         read -r n sc seed cap args < <(awk -v t="$test" '$1 == t' scripts/ci/plan.txt) || true
         [ -n "${n:-}" ] || { echo "sim: no test $test in scripts/ci/plan.txt: $(grep -v '^\s*#' scripts/ci/plan.txt | awk '{printf "%s ", $1}')" >&2; exit 2; }
         . scripts/t26/profile.sh                    # TW_PROFILE, TW_BOT (the game version of the bots)
         w=$AIP_DATA/sim/gen/$seed; out=$AIP_DATA/t26/out; mkdir -p "$w/region" "$out"
         # a world of the plan's seed: level.dat with the seed and an empty region folder; the server generates what the bots reach (as scripts/sim/sweep_line.sh)
         python3 -I - "$w" "$seed" <<'PY'
import gzip, struct, sys
w, seed = sys.argv[1], int(sys.argv[2])
def tag(t, name, payload): return bytes([t]) + struct.pack('>H', len(name)) + name.encode() + payload
comp = lambda *kids: b''.join(kids) + b'\0'
settings = comp(tag(4, 'seed', struct.pack('>q', seed)), tag(1, 'generate_features', b'\x01'))
open(f'{w}/level.dat', 'wb').write(gzip.compress(tag(10, '', comp(tag(10, 'Data', comp(tag(10, 'WorldGenSettings', settings))))), mtime=0))
PY
         extra=(); for a in $args "$@"; do extra+=("${a//\/app\//$here/}"); done
         echo "sim $test: seed $seed, cap $cap min, world $w, results $out/dev-$test/"
         env MC_PLATFORM=fabric "MC_VERSION=$TW_BOT" BOT_REGISTRY=vanilla TEMP_BLOCK=pumpkin T26_WORLD=0 "TW_PROFILE=$TW_PROFILE" RCON_PASSWORD=sim \
             "REGIONS=$w/region" SIM_SPAWN=auto "SIM_SEED=$seed" SIM_SPEED=20 SIM_R=16 SIM_BIN_UNUSED=1 "RUN=dev-$test" REPLAY=0 "RUN_SHA=$(git rev-parse HEAD 2>/dev/null || echo dev)" \
             SIM_VIEW=10 SIM_TICKETS=1 SIM_SIM_DIST=8 "AIPBOT_BIN=$here/rust/aipbot/bin/aipbot" RCON_PORT=25575 SIM_PACE=follow SIM_GAME_PORT=127.0.0.1:25565 \
             "SIM_GEN_CACHE=$AIP_DATA/sim/gencache" "T26_OUT=$out" "PROBE_ROOT=$here" "PROBE_TEST=$sc" "${extra[@]}" \
             timeout --kill-after=30 "$((cap * 60))" nice -n 10 bash scripts/bot/sim_run.sh scripts/sim/seed_probe.js && rc=0 || rc=$?
         # the test's own exit codes: 0 = every trial passed, 1 = it ran and a trial failed (the bot's verdict: the sim is deterministic, the same seed gives the same one), 2+ / 124 = the run broke
         echo "sim $test: exit $rc ($(ls "$out/dev-$test" 2>/dev/null | tr '\n' ' '))"; exit $rc ;;
esac
