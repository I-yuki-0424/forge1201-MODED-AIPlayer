#!/usr/bin/env bash
# World generation oracle (docs/proposed/fabric-engine/wg-oracle.md): what the REAL Fabric 1.21.1 server generates, stage by stage.
#   scripts/wg/oracle.sh SEED DIM CHUNK...      DIM overworld|nether|end; CHUNK = CX,CZ or a range X0..X1,Z0..Z1 (inclusive)
#                                               density samples: every chunk corner (x = 16 cx, z = 16 cz), y every 8 from the bottom to the top
#                                               features: the chunks and their ring decorated row by row, sorted by (cz, cx)
#   scripts/wg/oracle.sh --request FILE         {"seed": S, "dimension": "minecraft:...", "chunks": [[cx,cz]...], "featuresOrder": [[cx,cz]...],
#                                                "samples": [[x,y,z]...], "quarts": [[qx,qy,qz]...]}   (featuresOrder, samples, quarts optional)
#                                               optional "levelType": "minecraft:flat" with "generatorSettings": {...} (server.properties
#                                               generator-settings, FlatLevelGeneratorSettings' JSON; unit W9's flat sets)
#   scripts/wg/oracle.sh --fixed                the fixed set for the port's units (seeds 1082013240725284109 and 42, see the doc)
# Output: /mnt/data/forgeaip-play/wg/oracle/<seed>[-<dim>]/ (overworld without the suffix; OUT_ROOT overrides the root).
# Each run is a fresh throwaway server (docker, no network at all, a temp dir removed afterwards) with only Fabric API and tools/wg-oracle-mod.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/data/forgeaip-play/wg/oracle}
BASE=/mnt/data/forgeaip-play/fabric/1.21.1/base
LAUNCHER=fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar
API=/mnt/data/forgeaip-play/tw/w121/mods/fabric-api-0.116.18+1.21.1.jar
JDK=eclipse-temurin:21-jdk
TMP_ROOT=/mnt/data/forgeaip-play/wg/tmp

usage() { sed -n '2,11p' "${BASH_SOURCE[0]}" >&2; exit 2; }

# request from SEED DIM CHUNK... (stdout: the JSON)
make_request() {
  python3 - "$@" <<'PY'
import json, re, sys
seed, dim, specs = sys.argv[1], sys.argv[2], sys.argv[3:]
dims = {"overworld": ("minecraft:overworld", -64, 384), "nether": ("minecraft:the_nether", 0, 256), "end": ("minecraft:the_end", 0, 256)}
if dim not in dims: sys.exit(f"DIM: overworld|nether|end, not {dim}")
if not re.fullmatch(r"-?[0-9]+", seed): sys.exit("SEED: a number")
key, lo, h = dims[dim]
chunks = []
for s in specs:
    m = re.fullmatch(r"(-?\d+)(?:\.\.(-?\d+))?,(-?\d+)(?:\.\.(-?\d+))?", s)
    if not m: sys.exit(f"CHUNK: CX,CZ or X0..X1,Z0..Z1, not {s}")
    x0, x1 = int(m[1]), int(m[2] if m[2] is not None else m[1])
    z0, z1 = int(m[3]), int(m[4] if m[4] is not None else m[3])
    for cz in range(z0, z1 + 1):
        for cx in range(x0, x1 + 1):
            if [cx, cz] not in chunks: chunks.append([cx, cz])
samples = [[cx * 16, y, cz * 16] for cx, cz in chunks for y in range(lo, lo + h + 1, 8)]
print(json.dumps({"seed": int(seed), "dimension": key, "chunks": chunks, "samples": samples}))
PY
}

# run one request file: a fresh server with that seed, outputs to OUT_ROOT/<seed>[-<dim>]
run_request() {
  local req=$1 seed dim suffix out tmp name jar
  seed=$(python3 -c 'import json,sys; print(int(json.load(open(sys.argv[1]))["seed"]))' "$req")
  dim=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("dimension","minecraft:overworld"))' "$req")
  case $dim in minecraft:overworld) suffix=;; minecraft:the_nether) suffix=-nether;; minecraft:the_end) suffix=-end;; *) suffix=-${dim##*:};; esac
  local ltype gset
  ltype=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("levelType","minecraft:normal").replace(":", "\\:"))' "$req")
  gset=$(python3 -c 'import json,sys; g=json.load(open(sys.argv[1])).get("generatorSettings"); print("generator-settings=" + json.dumps(g, separators=(",", ":")).replace(":", "\\:") if g else "")' "$req")
  out=$OUT_ROOT/$seed$suffix
  [ -f "$BASE/$LAUNCHER" ] || { echo "no Fabric server bundle in $BASE" >&2; exit 1; }
  [ -f "$API" ] || { echo "no Fabric API jar at $API" >&2; exit 1; }
  jar=$("$REPO/tools/wg-oracle-mod/build.sh")
  mkdir -p "$TMP_ROOT"
  tmp=$(mktemp -d "$TMP_ROOT/run.XXXXXX")
  name=wgoracle-$$-$(basename "$tmp" | tr -dc 'A-Za-z0-9' | tr 'A-Z' 'a-z')
  trap "docker kill $name >/dev/null 2>&1 || true; docker rm -f $name >/dev/null 2>&1 || true; rm -rf '$tmp'" EXIT
  cp -a "$BASE/." "$tmp/"
  mkdir -p "$tmp/mods"; cp "$API" "$jar" "$tmp/mods/"
  echo eula=true > "$tmp/eula.txt"
  cat > "$tmp/server.properties" <<EOF
level-seed=$seed
level-type=$ltype
$gset
generate-structures=true
online-mode=false
enable-rcon=false
enable-query=false
server-ip=127.0.0.1
spawn-protection=0
allow-nether=true
sync-chunk-writes=false
max-tick-time=-1
EOF
  python3 -c 'import json,sys; r=json.load(open(sys.argv[1])); r["out"]="/out"; json.dump(r, open(sys.argv[2],"w"))' "$req" "$tmp/request.json"
  rm -rf "$out"; mkdir -p "$out"
  echo "oracle: seed $seed $dim -> $out" >&2
  docker run --rm --name "$name" --network none --memory "${MEM_LIMIT:-4g}" --cpus "${CPUS:-2}" -u 0 \
    -v "$tmp":/srv -v "$out":/out -w /srv "$JDK" \
    java -Xmx"${HEAP:-3G}" -Dwgoracle.request=/srv/request.json ${TRACE:+-Dwgoracle.trace=$TRACE} -jar "$LAUNCHER" nogui > "$tmp/console.log" 2>&1 || true
  cp "$tmp/console.log" "$out/server.log"
  [ -f "$out/done.json" ] || { grep -E "wgoracle|ERROR|Exception" "$out/server.log" | tail -30 >&2; echo "oracle: no done.json (see $out/server.log)" >&2; exit 1; }
  cp "$req" "$out/request.json"
  echo "oracle: $(cat "$out/done.json" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["chunks"], "chunks,", d["samples"], "samples,", round(d["seconds"]), "s")')" >&2
  docker rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$tmp"; trap - EXIT
}

[ $# -ge 1 ] || usage
case $1 in
  --request) [ $# = 2 ] && [ -f "$2" ] || usage; run_request "$(realpath "$2")";;
  --fixed)
    d=$(mktemp -d)
    make_request 1082013240725284109 overworld -2..2,-2..2 999..1001,999..1001 > "$d/a.json"; ( run_request "$d/a.json" )
    make_request 42 overworld -2..2,-2..2 999..1001,999..1001 > "$d/b.json"; ( run_request "$d/b.json" )
    make_request 42 nether -1..1,-1..1 > "$d/c.json"; ( run_request "$d/c.json" )
    make_request 42 end -1..1,-1..1 99..101,-1..1 > "$d/e.json"; ( run_request "$d/e.json" )
    rm -rf "$d";;
  -*) usage;;
  *) [ $# -ge 3 ] || usage; d=$(mktemp -d); make_request "$@" > "$d/r.json"; ( run_request "$d/r.json" ); rm -rf "$d";;
esac
