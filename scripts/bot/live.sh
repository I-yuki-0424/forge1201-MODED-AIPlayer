#!/usr/bin/env bash
# scripts/bot/live.sh SLOT live [SECONDS]                       the assembled Rust bot (rust/aipbot, `aipbot live`) on a NEW test world SLOT: the scripted
#                                                                scenario, every effect checked from the server over RCON (docs/proposed/bot-rust/bot.md)
# scripts/bot/live.sh SLOT swarm N SECONDS walk|idle [WORKERS]  N bots in one process (`aipbot swarm`): RSS, CPU, the server's tick times
# The world comes up with max-players 60 (a compose override), the bot runs in a debian:bookworm-slim container `aipbot-live-SLOT` on the world's
# network (rust/aipbot/bin/aipbot from scripts/bot/build.sh), the RCON password reaches it as an environment variable (never printed); the world
# is purged afterwards. Output: stdout (redirect it to a file).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; MODE=${2:?live|swarm}; shift 2
tw_names "$SLOT"
BIN=$HERE/rust/aipbot/bin/aipbot; [ -x "$BIN" ] || { echo "no $BIN: run scripts/bot/build.sh" >&2; exit 2; }
"$HERE/scripts/t26/up.sh" "$SLOT" --new || exit 1
. "$TW_HOME/.env"; export RCON_PASSWORD SEED=
ov=$(mktemp -d); trap 'rm -rf "$ov"' EXIT
printf 'services:\n  mc:\n    environment:\n      MAX_PLAYERS: "60"\n' > "$ov/max60.yaml"
TW_REPLAY_JARS=$(python3 -I -c 'import json,sys; print(",".join("/replay-mods/" + m["file"] for m in json.load(open(sys.argv[1])).get("replayMods", [])))' "$TW_LOCK"); export TW_REPLAY_JARS
docker compose -f "$TW_REPO/docker/tw/compose.yaml" -f "$ov/max60.yaml" --project-directory "$TW_REPO/docker/tw" up -d mc >/dev/null 2>&1
for _ in $(seq 1 150); do [ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] && break; sleep 4; done
echo "world $SLOT: $(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER"), $(docker exec "$TW_SERVER" grep max-players /data/server.properties)"
case "$MODE" in
  live) ARGS=(live mc:25565 RustBot "${1:-600}" mc:25575);;
  swarm) ARGS=(swarm mc:25565 Rb "${1:?n}" "${2:?seconds}" "${3:-walk}" "${4:-1}" mc:25575);;
  *) echo "mode live|swarm" >&2; exit 2;;
esac
docker run --rm --name "aipbot-live-$SLOT" --network "$TW_NET" -e AIPBOT_RCON_PASSWORD="$RCON_PASSWORD" -v "$BIN":/aipbot:ro debian:bookworm-slim /aipbot "${ARGS[@]}"; rc=$?
echo "server log (bot lines):"; docker logs "$TW_SERVER" 2>&1 | grep -E "RustBot|Rb[0-9]+ (joined|left|lost)|moved too quickly|moved wrongly|Can't keep up" | tail -40
"$HERE/scripts/t26/down.sh" "$SLOT" --purge >/dev/null 2>&1
exit $rc
