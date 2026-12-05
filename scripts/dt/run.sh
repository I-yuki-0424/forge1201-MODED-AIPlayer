#!/usr/bin/env bash
# Differential test: the REAL Fabric 1.21.1 server against the Rust server (tools/sim), scenario by scenario (docs/proposed/fabric-engine/dt.md).
#   scripts/dt/run.sh --all                 every scenario in tools/sim/dt/*.json
#   scripts/dt/run.sh NAME|FILE...          some (NAME = tools/sim/dt/NAME.json)
# Env: DT_OUT (default /mnt/data/forgeaip-play/dt), REAL_DIR=DIR reuses a real run's dumps, RUST_FILE=FILE reuses a Rust run's dumps,
#      DT_TRACE=id,id|all: the real side writes every Level.random draw of these scenarios to <id>.trace (the Rust side: DT_TRACE on forgeaip-sim dt),
#      DIRTY (default 1: the working tree goes to the PC for the Rust side).
# Real side: a throwaway server (docker, no network, a temp dir removed afterwards) with only Fabric API and tools/dt-mod, a flat world
# (stone y -64..-1, plains); Rust side: `forgeaip-sim dt` on the owner's PC (scripts/pc/rust.sh). Output: DT_OUT/real-<time>/,
# DT_OUT/rust-<time>.jsonl and DT_OUT/report-<time>.json (every difference: scenario, step, position or entity, real value, Rust value).
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
DT_OUT=${DT_OUT:-/mnt/data/forgeaip-play/dt}
BASE=/mnt/data/forgeaip-play/fabric/1.21.1/base
LAUNCHER=fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar
API=/mnt/data/forgeaip-play/tw/w121/mods/fabric-api-0.116.18+1.21.1.jar
JDK=eclipse-temurin:21-jdk
[ $# -ge 1 ] || { sed -n 2,9p "$0" >&2; exit 2; }
files=()
if [ "$1" = --all ]; then for f in "$REPO"/tools/sim/dt/*.json; do files+=("$f"); done
else for a in "$@"; do if [ -f "$a" ]; then files+=("$(realpath "$a")"); else files+=("$REPO/tools/sim/dt/$a.json"); fi; done; fi
for f in "${files[@]}"; do [ -f "$f" ] || { echo "no scenario $f" >&2; exit 2; }; done
stamp=$(date +%Y%m%d-%H%M%S); mkdir -p "$DT_OUT"

# ---- the real server ----
if [ -n "${REAL_DIR:-}" ]; then real=$REAL_DIR; else
  real=$DT_OUT/real-$stamp; mkdir -p "$real"
  jar=$("$REPO/tools/dt-mod/build.sh")
  tmp=$(mktemp -d "$DT_OUT/tmp.XXXXXX"); name=dtreal-$$
  trap "docker kill $name >/dev/null 2>&1 || true; docker rm -f $name >/dev/null 2>&1 || true; rm -rf '$tmp'" EXIT
  cp -a "$BASE/." "$tmp/"; mkdir -p "$tmp/mods"; cp "$API" "$jar" "$tmp/mods/"; echo eula=true > "$tmp/eula.txt"
  cat > "$tmp/server.properties" <<P
level-seed=1
level-type=minecraft\:flat
generator-settings={"layers"\:[{"block"\:"minecraft\:stone","height"\:64}],"biome"\:"minecraft\:plains","features"\:false,"lakes"\:false,"structure_overrides"\:[]}
generate-structures=false
difficulty=normal
spawn-monsters=true
spawn-animals=true
spawn-npcs=true
online-mode=false
enable-rcon=false
enable-query=false
server-ip=127.0.0.1
spawn-protection=0
sync-chunk-writes=false
max-tick-time=-1
P
  python3 - "$tmp/request.json" "${files[@]}" <<'PY'
import json, sys
json.dump({"out": "/out", "scenarios": [json.load(open(f)) for f in sys.argv[2:]]}, open(sys.argv[1], "w"))
PY
  echo "dt: real server, ${#files[@]} scenario(s) -> $real" >&2
  docker run --rm --name "$name" --network none --memory "${MEM_LIMIT:-4g}" --cpus "${CPUS:-2}" -u 0 -v "$tmp":/srv -v "$real":/out -w /srv "$JDK" \
    java -Xmx"${HEAP:-3G}" ${DT_JAVA_OPTS:-} -Ddt.request=/srv/request.json -Ddt.trace="${DT_TRACE:-}" -jar "$LAUNCHER" nogui > "$tmp/console.log" 2>&1 || true
  cp "$tmp/console.log" "$real/server.log"
  [ -f "$real/done.json" ] || { grep -E "dtmod|ERROR|Exception" "$real/server.log" | tail -30 >&2; echo "dt: no done.json (see $real/server.log)" >&2; exit 1; }
  docker rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$tmp"; trap - EXIT
fi

# ---- the Rust server (on the owner's PC) ----
if [ -n "${RUST_FILE:-}" ]; then rust=$RUST_FILE; else
  rust=$DT_OUT/rust-$stamp.jsonl
  rel=(); for f in "${files[@]}"; do rel+=("dt/$(basename "$f")"); done
  echo "dt: Rust server on the PC -> $rust" >&2
  DIRTY=${DIRTY:-1} "$REPO/scripts/pc/rust.sh" run "cd tools/sim && cargo +1.99.1 build --release -q >&2 && \$CARGO_TARGET_DIR/release/forgeaip-sim dt ${rel[*]}" > "$rust"
fi

python3 "$REPO/scripts/dt/compare.py" "$real" "$rust" "$DT_OUT/report-$stamp.json" "${files[@]}"
