#!/usr/bin/env bash
# scripts/fabric/up.sh N [--new] [--flat] [--seed S] [--tps T] [--mod JAR]...   test-world slot N served by the WRAPPED Fabric jar (normal mode, docs/proposed/FABRIC-ENGINE-v1.md
# section 2): the real Fabric 1.21.1 server with the profile's mods, started by rust/aipserver. It takes the slot's names (container, network alias `mc`, port), so the harness
# (scripts/t26/run.sh N test.js, Rust or JS bots) and the owner's Fabric client (100.77.246.23:portBase+N, tailnet) use it as they use a test world. --tps T (>= 20) is vanilla's
# /tick rate at start; /tick or Carpet change it afterwards. Server dir: /mnt/data/forgeaip-play/fabric/1.21.1/wN (--new: a fresh copy of base). Stop: scripts/fabric/down.sh N.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../t26/profile.sh"
N=${1:?slot 1..9}; shift; tw_names "$N"
NEW=0; PROPS=(); TPS=(); MODS=()
while [ $# -gt 0 ]; do case $1 in
  --new) NEW=1;; --flat) PROPS+=(--prop level-type=minecraft:flat --prop generate-structures=false);;
  --seed) [[ ${2:-} =~ ^-?[0-9]+$ ]] || { echo "--seed: a number" >&2; exit 2; }; PROPS+=(--prop "level-seed=$2"); shift;;
  --tps) TPS=(--tps "${2:?}" --control-mod /aip/aipserver-1.0.0.jar); shift;;
  --mod) m=$(realpath "${2:?}"); [ -f "$m" ] || { echo "no mod $2" >&2; exit 2; }; MODS+=(-v "$m:/extra/$(basename "$m"):ro"); shift;;
  *) echo "unknown $1" >&2; exit 2;; esac; shift; done
[ "$TW_PROFILE" = fabric-1.21.1 ] || { echo "the wrapped server is built for fabric-1.21.1, not $TW_PROFILE" >&2; exit 2; }
docker ps -a --format '{{.Names}}' | grep -qx "$TW_SERVER" && { echo "slot $N is taken ($TW_SERVER): scripts/t26/down.sh $N or scripts/fabric/down.sh $N first" >&2; exit 1; }
BASE=/mnt/data/forgeaip-play/fabric/1.21.1/base; DIR=/mnt/data/forgeaip-play/fabric/1.21.1/w$N
[ -f "$BASE/fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar" ] || { echo "no server bundle in $BASE (FABRIC-ENGINE-v1 section 2)" >&2; exit 1; }
BIN=$TW_REPO/rust/aipserver/bin/aipserver; [ -x "$BIN" ] || { echo "build rust/aipserver first: scripts/fabric/build.sh" >&2; exit 1; }
CM=$("$TW_REPO/tools/aipserver-mod/build.sh")
"$TW_REPO/scripts/t26/mods.sh" >/dev/null
if [ $NEW = 1 ] || [ ! -d "$DIR" ]; then rm -rf "$DIR"; cp -a "$BASE" "$DIR"; fi
# the operator: the owner by the offline-mode UUID of the name, as scripts/t26/up.sh writes it
[ -f "$DIR/ops.json" ] || printf '[{"uuid":"734c8e10-06c7-37ad-9971-6f79965693a1","name":"Seia_Y","level":4,"bypassesPlayerLimit":false}]\n' > "$DIR/ops.json"
[ -f "$TW_HOME/.env" ] || { umask 077; echo "RCON_PASSWORD=$(head -c 32 /dev/urandom | base64 | tr -dc A-Za-z0-9 | head -c 24)" > "$TW_HOME/.env"; }
. "$TW_HOME/.env"; export RCON_PASSWORD
docker network inspect "$TW_NET" >/dev/null 2>&1 || docker network create "$TW_NET" >/dev/null
# the itzg image of the profile for its Java 21, rcon-cli and mc-health (the harness and rcon.sh use them); its own start script is replaced by the launcher
docker run -d --name "$TW_SERVER" --network "$TW_NET" --network-alias mc --memory "${MEM_LIMIT:-4g}" --cpus "${CPUS:-2}" \
  --label ai.forgeaip.world="test$N" --label ai.forgeaip.role=server --label ai.forgeaip.kind=wrapped --label ai.forgeaip.slot="$N" --label ai.forgeaip.game-port="$TW_PORT" \
  -e RCON_PASSWORD -p "100.77.246.23:$TW_PORT:25565" \
  -v "$DIR":/data -v "$TW_MODS":/mods:ro -v "$BIN":/aip/aipserver:ro -v "$CM":/aip/aipserver-1.0.0.jar:ro "${MODS[@]}" \
  --health-cmd mc-health --health-interval 10s --health-retries 90 --health-start-period 300s \
  --entrypoint /aip/aipserver "$TW_IMAGE" run --jar /data/fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar --dir /data --mods /mods \
  $([ ${#MODS[@]} = 0 ] || echo --mods /extra) "${TPS[@]}" --heap "${HEAP:-3000M}" \
  --prop server-ip=0.0.0.0 --prop "max-players=${MAX_PLAYERS:-30}" --prop "motd=forgeaip wrapped Fabric slot $N" "${PROPS[@]}" >/dev/null
for _ in $(seq 1 150); do [ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] && break; sleep 4; done
[ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] || { docker logs --tail 40 "$TW_SERVER" >&2; echo "slot $N not healthy" >&2; exit 1; }
for g in keepInventory sendCommandFeedback logAdminCommands; do docker exec "$TW_SERVER" rcon-cli gamerule "$g" false >/dev/null; done
echo "wrapped Fabric slot $N up: harness scripts/t26/run.sh $N <test>.js | client 100.77.246.23:$TW_PORT (tailnet) | rcon scripts/t26/rcon.sh $N ... | stop scripts/fabric/down.sh $N"
