#!/usr/bin/env bash
# The REAL Fabric 1.21.1 server's initial world spawn per seed (docs/proposed/sim-real/unit-worldspawn.md): for each seed a fresh throwaway server
# (docker, no network, plain Fabric loader without any mod, a temp dir removed afterwards) creates the world, is stopped once "Done", and level.dat's
# Data.SpawnX/SpawnY/SpawnZ are printed as `seed x y z`.
#   scripts/wg/spawn_oracle.sh SEED...          PAR (parallel servers, default 3), MEM_LIMIT (3g), CPUS (2)
# Output lines on stdout, in the order the seeds finish; a seed whose server gave no level.dat prints `seed FAIL`.
set -uo pipefail
BASE=/mnt/data/forgeaip-play/fabric/1.21.1/base
LAUNCHER=fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar
JDK=eclipse-temurin:21-jdk
TMP_ROOT=/mnt/data/forgeaip-play/wg/tmp
[ $# -ge 1 ] || { sed -n '2,6p' "${BASH_SOURCE[0]}" >&2; exit 2; }
for s in "$@"; do [[ $s =~ ^-?[0-9]{1,20}$ ]] || { echo "bad seed $s" >&2; exit 2; }; done
mkdir -p "$TMP_ROOT"

one() {
  local seed=$1 tmp name
  tmp=$(mktemp -d "$TMP_ROOT/spawn.XXXXXX")
  name=wgspawn-$$-$(basename "$tmp" | tr -dc 'A-Za-z0-9' | tr 'A-Z' 'a-z')
  cp -a "$BASE/." "$tmp/"
  echo eula=true > "$tmp/eula.txt"
  printf 'level-seed=%s\nonline-mode=false\nenable-rcon=false\nenable-query=false\nserver-ip=127.0.0.1\nsync-chunk-writes=false\nmax-tick-time=-1\n' "$seed" > "$tmp/server.properties"
  # the server reads "stop" from a FIFO once its log says Done (inside the throwaway container)
  timeout 900 docker run --rm --name "$name" --network none --memory "${MEM_LIMIT:-3g}" --cpus "${CPUS:-2}" -u 0 -v "$tmp":/srv -w /srv "$JDK" \
    bash -c 'mkfifo /tmp/in; java -Xmx2G -jar '"$LAUNCHER"' nogui < /tmp/in > console.log 2>&1 & exec 3>/tmp/in
             for i in $(seq 600); do grep -q "Done (" console.log && break; kill -0 $! 2>/dev/null || break; sleep 1; done
             echo stop >&3; wait' > /dev/null 2>&1
  docker rm -f "$name" >/dev/null 2>&1
  python3 -I - "$tmp/world/level.dat" "$seed" <<'PY' || echo "$seed FAIL"
import gzip, struct, sys
b = gzip.open(sys.argv[1]).read(); p = 0
def rd(n):
    global p; v = b[p:p + n]; p += n; return v
def name(): return rd(struct.unpack('>H', rd(2))[0]).decode('utf-8', 'replace')
def payload(t):
    if t == 1: return rd(1)[0]
    if t == 2: return struct.unpack('>h', rd(2))[0]
    if t == 3: return struct.unpack('>i', rd(4))[0]
    if t == 4: return struct.unpack('>q', rd(8))[0]
    if t == 5: return struct.unpack('>f', rd(4))[0]
    if t == 6: return struct.unpack('>d', rd(8))[0]
    if t == 7: return rd(struct.unpack('>i', rd(4))[0])
    if t == 8: return name()
    if t == 9:
        et, n = rd(1)[0], struct.unpack('>i', rd(4))[0]; return [payload(et) for _ in range(n)]
    if t == 10:
        d = {}
        while True:
            tt = rd(1)[0]
            if tt == 0: return d
            k = name(); d[k] = payload(tt)
    if t == 11: return [struct.unpack('>i', rd(4))[0] for _ in range(struct.unpack('>i', rd(4))[0])]
    if t == 12: return [struct.unpack('>q', rd(8))[0] for _ in range(struct.unpack('>i', rd(4))[0])]
    raise ValueError(t)
t = rd(1)[0]; name(); d = payload(t)['Data']
print(sys.argv[2], d['SpawnX'], d['SpawnY'], d['SpawnZ'], flush=True)
PY
  rm -rf "$tmp"
}

PAR=${PAR:-3}; [[ $PAR =~ ^[0-9]{1,2}$ && $PAR -ge 1 ]] || { echo "bad PAR" >&2; exit 2; }
for s in "$@"; do
  while [ "$(jobs -rp | wc -l)" -ge "$PAR" ]; do wait -n; done
  one "$s" &
done
wait
