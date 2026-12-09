#!/usr/bin/env bash
# scripts/sim/human.sh up [--seed S] [--port P] [--op NAME]... | down | status | rcon COMMAND...   the Rust server (tools/sim through `aipbot sim serve`) at normal speed (--speed 1 =
# 20 ticks/s, no harness, no bots) for a person's own Minecraft 1.21.1 client on the tailnet (docs/proposed/sim-real/unit-human.md, TASK-20261208-094).
# One named container (aipsim-human, restart unless-stopped): the host with SIM_GAME_PORT=127.0.0.1:25565 inside it, a node relay 0.0.0.0:25600 -> that port
# inside the same container, published only as 100.77.246.23:P (default 25632, docker/tw/ports.json). The world is a cached seed's pristine regions
# (scripts/sim/regions.sh, mounted read-only; chunks beyond the cache are generated on demand); SIM_HUMAN=1 turns on the client-only path of the front end
# (keep_alive, plains biome, lenient errors). RCON stays on the container's loopback, password in $HOME_DIR/.env (0600, never printed): `human.sh rcon ...`.
# Operators (unit h-op): `up --op NAME` (repeatable) makes NAME an op at start (SIM_OPS); the list lives in $HOME_DIR/ops/ops.json (vanilla's ops.json format),
# so it survives a container restart and a later `up` without --op; `human.sh rcon "op NAME"` / `deop NAME` change it at any time (permission level 4).
# The host binary is copied to $HOME_DIR at `up`, so a rebuild of the checkout (ensure.sh) never changes what runs. Stop: human.sh down (by name only).
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
NAME=aipsim-human; HOME_DIR=/mnt/data/forgeaip-play/sim/human; WORLDS=/mnt/data/forgeaip-play/sim/worlds; BIND=100.77.246.23
CAP=/mnt/data/forgeaip-play/t26/out/simrec/capture-1.21.1.jsonl
cmd=${1:-status}; shift || true
SEED=-3948922381433624433; PORT=25632; OPS=""
while [ $# -gt 0 ] && [ "$cmd" = up ]; do case $1 in
  --seed) SEED=${2:?}; shift;; --port) PORT=${2:?}; shift;;
  --op) [[ ${2:-} =~ ^[A-Za-z0-9_]{1,16}$ ]] || { echo "--op: a player name (1-16 letters, digits, _)" >&2; exit 2; }; OPS=${OPS:+$OPS,}$2; shift;; *) echo "unknown $1" >&2; exit 2;; esac; shift; done
[[ $SEED =~ ^-?[0-9]{1,20}$ ]] || { echo "--seed: a number" >&2; exit 2; }
[[ $PORT =~ ^256(2[0-9]|3[0-9])$ ]] || { echo "--port: 25620-25639 (docker/tw/ports.json)" >&2; exit 2; }

ping() {   # ping PORT: a server-list ping over the tailnet address (the vanilla client's first contact); prints the status JSON, exit 1 when none
  python3 -I - "$BIND" "$1" <<'PY'
import socket, struct, sys
def vi(n):
    o = b""
    while True:
        b = n & 0x7f; n >>= 7
        o += bytes([b | (0x80 if n else 0)])
        if not n: return o
def rvi(s):
    n = k = 0
    while True:
        c = s.recv(1)
        if not c: raise EOFError
        n |= (c[0] & 0x7f) << (7 * k); k += 1
        if c[0] < 0x80: return n
def frame(b): return vi(len(b)) + b
host, port = sys.argv[1], int(sys.argv[2])
try:
    s = socket.create_connection((host, port), 5); s.settimeout(5)
    s.sendall(frame(b"\x00" + vi(767) + vi(len(host)) + host.encode() + struct.pack(">H", port) + vi(1)) + frame(b"\x00"))
    n = rvi(s); d = b""
    while len(d) < n: d += s.recv(n - len(d))
    i = 1; ln = 0; k = 0
    while True:
        c = d[i]; i += 1; ln |= (c & 0x7f) << (7 * k); k += 1
        if c < 0x80: break
    print(d[i:i + ln].decode())
except Exception as e:
    print(f"no status answer on {host}:{port}: {e}"); sys.exit(1)
PY
}

case $cmd in
up)
  w=$WORLDS/$SEED; [ -f "$w/meta.json" ] || { echo "no cached world $w (scripts/sim/regions.sh)" >&2; exit 1; }
  docker ps -a --format '{{.Names}}' | grep -qx "$NAME" && { echo "$NAME exists: $0 down first" >&2; exit 1; }
  ss -ltnH | awk '{print $4}' | grep -q ":$PORT\$" && { echo "port $PORT is taken" >&2; exit 1; }
  "$HERE/scripts/bot/ensure.sh" >/dev/null
  mkdir -p "$HOME_DIR" "$HOME_DIR/ops"; install -m 755 "$HERE/rust/aipbot/bin/aipbot" "$HOME_DIR/aipbot"
  rm -rf "$HOME_DIR/models"; cp -a "$HERE/models/experts" "$HOME_DIR/models"
  [ -f "$HOME_DIR/.env" ] || { (umask 077; echo "RCON_PASSWORD=$(head -c 32 /dev/urandom | base64 | tr -dc A-Za-z0-9 | head -c 24)" > "$HOME_DIR/.env"); }
  spawn=$(python3 -c 'import json,sys; print(",".join(str(v) for v in json.load(open(sys.argv[1]))["spawn"]))' "$w/meta.json")
  rad=$(python3 -c 'import json,sys; print(int(json.load(open(sys.argv[1])).get("r", 16)))' "$w/meta.json")
  # the relay: the published side of the container's loopback game port (Nagle off both ways, a half-close ends both)
  relay='const n=require("net");n.createServer(c=>{c.setNoDelay(true);const s=n.connect(25565,"127.0.0.1");s.setNoDelay(true);c.pipe(s);s.pipe(c);const e=()=>{c.destroy();s.destroy()};c.on("error",e);s.on("error",e);c.on("close",e);s.on("close",e)}).listen(25600,"0.0.0.0")'
  docker run -d --name "$NAME" --init --restart unless-stopped --memory "${MEM:-3g}" --cpus "${CPUS:-2}" \
    --label ai.forgeaip.role=sim-human --label ai.forgeaip.game-port="$PORT" --label ai.forgeaip.seed="$SEED" \
    -p "$BIND:$PORT:25600" --env-file "$HOME_DIR/.env" \
    -e SIM_HUMAN=1 -e SIM_GAME_PORT=127.0.0.1:25565 -e SIM_VIEW=10 -e SIM_PACE=speed -e "SIM_SEED=$SEED" -e "SIM_SPAWN=$spawn" -e "SIM_R=$rad" \
    -e "SIM_OPS=$OPS" -e SIM_OPS_FILE=/ops/ops.json -e REGIONS=/world/region -e CAPTURE=/cap/capture.jsonl -e AIPBOT_MODELS=/h/models \
    -v "$w":/world:ro -v "$CAP":/cap/capture.jsonl:ro -v "$HOME_DIR":/h:ro -v "$HOME_DIR/ops":/ops -w /tmp \
    --entrypoint bash "$NODE_IMG" -c "node -e '$relay' & exec /h/aipbot sim serve --socket /tmp/host.sock --data /tmp/data --rcon 127.0.0.1:25575 --max-bots 4 --speed 1 --pace speed" >/dev/null
  for _ in $(seq 1 120); do ping "$PORT" >/dev/null 2>&1 && break; docker ps --format '{{.Names}}' | grep -qx "$NAME" || { docker logs --tail 30 "$NAME" >&2; exit 1; }; sleep 1; done
  "$0" rcon gamerule doDaylightCycle false >/dev/null; "$0" rcon time set 6000 >/dev/null
  echo "Rust server up: client $BIND:$PORT (tailnet), seed $SEED, spawn $spawn | status $0 status | console $0 rcon <command> | stop $0 down"
  ;;
down) docker rm -f "$NAME" >/dev/null 2>&1 && echo "$NAME removed" || echo "$NAME was not running";;
status)
  docker ps --format '{{.Names}}' | grep -qx "$NAME" || { echo "$NAME: not running"; exit 1; }
  p=$(docker inspect -f '{{index .Config.Labels "ai.forgeaip.game-port"}}' "$NAME")
  echo "$NAME: $(docker inspect -f '{{.State.Status}} since {{.State.StartedAt}}, restarts {{.RestartCount}}' "$NAME"), seed $(docker inspect -f '{{index .Config.Labels "ai.forgeaip.seed"}}' "$NAME"), client $BIND:$p"
  docker stats --no-stream --format '{{.Name}}: cpu {{.CPUPerc}}, mem {{.MemUsage}}' "$NAME"
  ping "$p";;
rcon)
  [ $# -gt 0 ] || { echo "rcon COMMAND..." >&2; exit 2; }
  docker exec -i "$NAME" node -e '
const n=require("net"),pw=process.env.RCON_PASSWORD,line=process.argv[1];
const pk=(id,t,b)=>{const p=Buffer.from(b,"utf8"),o=Buffer.alloc(14+p.length);o.writeInt32LE(10+p.length,0);o.writeInt32LE(id,4);o.writeInt32LE(t,8);p.copy(o,12);return o};
const s=n.connect(25575,"127.0.0.1",()=>s.write(pk(1,3,pw)));let buf=Buffer.alloc(0),authed=false;
s.on("data",d=>{buf=Buffer.concat([buf,d]);while(buf.length>=4&&buf.length>=4+buf.readInt32LE(0)){const L=buf.readInt32LE(0),id=buf.readInt32LE(4),body=buf.slice(12,4+L-2).toString();buf=buf.slice(4+L);
 if(!authed){if(id===-1){console.error("rcon: auth refused");process.exit(1)}authed=true;s.write(pk(2,2,line))}else{console.log(body);s.end()}}});
s.on("error",e=>{console.error("rcon:",e.message);process.exit(1)});' "$*";;
*) echo "usage: $0 up [--seed S] [--port P] [--op NAME]... | down | status | rcon COMMAND..." >&2; exit 2;;
esac
