#!/usr/bin/env bash
# scripts/t26/up.sh N [--new] [--seed S] [--flat]   [SPEED=k: game speed for this start, default the profile's `speed`]   start test world N of the current profile (docs/implemented/TEST-WORLDS-T26.md; the version comes from docker/tw/PROFILE or TW_PROFILE).
# --new throws the old world away: a NEW random seed (or --seed S). Game port 100.77.246.23:(portBase+N) (tailnet only; harness containers join the world's network).
# Data: docker volume <project>_data. Secrets: /mnt/data/forgeaip-play/t26/.env (RCON password, mode 600).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
N=${1:?number 1..9}; shift; tw_names "$N"
NEW=0; SEED=""; FLAT=0; while [ $# -gt 0 ]; do case $1 in --new) NEW=1;; --flat) FLAT=1;; --seed) SEED=$2; shift;; *) echo "unknown $1" >&2; exit 2;; esac; shift; done
export SEED
# --flat: a superflat world without structures (flat-ground tests, FLAT=1 of build_t.js); the level type is fixed when the world is made
[ $FLAT = 0 ] || { [ $NEW = 1 ] || { echo "--flat needs --new" >&2; exit 2; }; export LEVEL_TYPE=minecraft:flat STRUCTURES=false; }
# the port plan (docker/tw/ports.json): a test world's game port must lie in the reserved Minecraft range
[ "$TW_PORT" -ge 25620 ] && [ "$TW_PORT" -le 25639 ] || { [ "${PORT_PLAN:-1}" = 0 ] && echo "warning: world $N game port $TW_PORT is outside the reserved range 25620-25639 (docker/tw/ports.json)" >&2 || { echo "world $N: game port $TW_PORT is outside the reserved range 25620-25639 (docker/tw/ports.json; the frozen 26.x profile: PORT_PLAN=0)" >&2; exit 2; }; }
# up to nine worlds run at once (owner 2026-11-29: eight is usual): a server takes up to 4 GB, a console 1 GB; refuse to start one the host has no room for rather than let the kernel pick a victim
if ! docker ps --format '{{.Names}}' | grep -qx "$TW_SERVER"; then
  need=$(( 4096 + 1536 )); avail=$(awk '/MemAvailable/ {print int($2/1024)}' /proc/meminfo)
  [ "$avail" -ge "$need" ] || { echo "world $N: not enough memory: ${avail} MB available, ${need} MB needed (a 4 GB server and its console); stop a test world first (scripts/t26/down.sh N --purge)" >&2; exit 1; }
fi
"$TW_REPO/scripts/t26/mods.sh" >/dev/null
# server-side replays (TASK-20261130-086): the profile's replayMods are copied in by the image's MODS list (REPLAY=0: a world without them); the server writes into raw/wN (mode 777:
# the server's uid is not coder's), the harness (scripts/t26/replay.js) names, keeps or deletes the files
mkdir -p "$TW_REPLAY_RAW" && chmod 777 "$TW_REPLAY_RAW"
TW_REPLAY_JARS=""; [ "${REPLAY:-1}" = 0 ] || TW_REPLAY_JARS=$(python3 -I -c 'import json,sys; print(",".join("/replay-mods/" + m["file"] for m in json.load(open(sys.argv[1])).get("replayMods", [])))' "$TW_LOCK")
export TW_REPLAY_JARS
[ -f "$TW_HOME/.env" ] || { umask 077; echo "RCON_PASSWORD=$(head -c 32 /dev/urandom | base64 | tr -dc A-Za-z0-9 | head -c 24)" > "$TW_HOME/.env"; }
. "$TW_HOME/.env"; export RCON_PASSWORD
C=(docker compose -f "$TW_REPO/docker/tw/compose.yaml" --project-directory "$TW_REPO/docker/tw")
if [ $NEW = 1 ]; then
  if docker ps --format '{{.Names}}' | grep -q "^live-$TW_TAG-$N-"; then echo "world $N: a test is running on it (live-$TW_TAG-$N-*): not thrown away" >&2; exit 1; fi
  [ -x "$TW_REPO/scripts/t26/console.sh" ] && "$TW_REPO/scripts/t26/console.sh" test-down "$N" >/dev/null 2>&1 || true      # its console and the hub's place on the world's network go first (else the network stays)
  "$TW_REPO/scripts/t26/dev.sh" "$N" stop >/dev/null 2>&1 || true          # the watcher mounts the world volume: while it runs the volume cannot be removed (the "new" world kept its seed)
  "${C[@]}" down -v >/dev/null 2>&1 || true
  docker volume rm "$TW_VOL" >/dev/null 2>&1 || true
  if docker volume inspect "$TW_VOL" >/dev/null 2>&1; then echo "world $N: the old volume is still there (in use?): not a new world" >&2; exit 1; fi
fi
# the operator from the first start: the owner Seia_Y by the offline-mode UUID of the name (no Mojang lookup; the image's OPS resolved names at Mojang and opped another account)
OWNER=Seia_Y; OWNER_UUID=734c8e10-06c7-37ad-9971-6f79965693a1          # UUID.nameUUIDFromBytes("OfflinePlayer:Seia_Y")
if ! docker ps --format '{{.Names}}' | grep -q "^$TW_SERVER\$"; then
  docker volume create "$TW_VOL" >/dev/null
  printf '[{"uuid":"%s","name":"%s","level":4,"bypassesPlayerLimit":false}]\n' "$OWNER_UUID" "$OWNER" | docker run --rm -i -v "$TW_VOL":/data --entrypoint sh "$TW_IMAGE" -c 'cat > /data/ops.json && chown 1000:1000 /data/ops.json'
fi
"${C[@]}" up -d mc >/dev/null
for _ in $(seq 1 150); do [ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] && break; sleep 4; done
[ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER")" = healthy ] || { docker logs --tail 40 "$TW_SERVER" >&2; echo "test world $N not healthy" >&2; exit 1; }
R() { "$TW_REPO/scripts/t26/rcon.sh" "$N" "$@"; }
# game rule names differ between versions (keep_inventory on 26.x, keepInventory on 1.21.x): rule.sh asks the server which spelling it knows
for g in keep_inventory send_command_feedback log_admin_commands; do "$TW_REPO/scripts/t26/rule.sh" "$N" "$g" false >/dev/null; done      # the console echoed every display command
docker exec "$TW_SERVER" sh -c 'mkdir -p /data/world/scripts && cp /dev-app/dev.sc /data/world/scripts/dev.sc'
R script load dev global >/dev/null
# ServerReplay's settings (docker/tw/server-replay.json over the mod's own defaults, which it writes on its first start), then reloaded (read whole first: a pipe into the same file truncates it)
RCFG=/data/config/ServerReplay/config.json
if [ -n "$TW_REPLAY_JARS" ] && cur=$(docker exec "$TW_SERVER" cat "$RCFG" 2>/dev/null) && new=$(python3 -I -c 'import json,sys; c=json.loads(sys.argv[2]); c.update({k: v for k, v in json.load(open(sys.argv[1])).items() if not k.startswith("_")}); print(json.dumps(c, indent=2))' "$TW_REPO/docker/tw/server-replay.json" "$cur"); then
  printf '%s\n' "$new" | docker exec -i "$TW_SERVER" sh -c "cat > $RCFG" && R replay reload >/dev/null || echo "(world $N: the ServerReplay settings were not applied)" >&2
elif [ -n "$TW_REPLAY_JARS" ]; then echo "(world $N: no ServerReplay config to set: replays off)" >&2; fi
"$TW_REPO/scripts/t26/speed.sh" "$N" "${SPEED:-$TW_SPEED}" >/dev/null     # the game speed (docs/implemented/SPEED-v1.md): the profile's `speed`, SPEED=k for one start; the bots follow the server
"$TW_REPO/scripts/t26/dev.sh" "$N" start >/dev/null
# the world's own console (a process of 1 GB, idle most of the time) and its place in the registry: the one console lists it, the dashboard finds it (TW_CONSOLE=0: none)
if [ "${TW_CONSOLE:-1}" = 1 ] && [ -x "$TW_REPO/scripts/t26/console.sh" ]; then "$TW_REPO/scripts/t26/console.sh" test "$N" --quiet >/dev/null 2>&1 || echo "(the console of world $N did not start: scripts/t26/console.sh test $N)" >&2; fi
# a NEW world times out the first login made to it (about 37 s, the bot idle, the server "Timed out"): the bot reconnects, and a test that read its position at once
# crashed ('reading x of null') or started bots the server had dropped (stuck at start; TASK-20261201-086 place_a runs). One throwaway login takes that hit here; it is
# waited for by its own process exit (60 s limit inside login_probe.js), retried once, and only reported when both fail.
if [ "$NEW" = 1 ] && [ "${WARM_LOGIN:-1}" = 1 ]; then
  "$TW_REPO/scripts/t26/run.sh" "$N" login_probe.js PROBE_NAME="Warm$N" >/dev/null 2>&1 || "$TW_REPO/scripts/t26/run.sh" "$N" login_probe.js PROBE_NAME="Warm$N" >/dev/null 2>&1 || echo "(world $N: the warm-up login failed twice)" >&2
fi
echo "test world $N up ($TW_PROFILE, speed x$("$TW_REPO/scripts/t26/speed.sh" "$N")): $(R seed) | join 100.77.246.23:$TW_PORT (tailnet) | container $TW_SERVER"
