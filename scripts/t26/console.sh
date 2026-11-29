#!/usr/bin/env bash
# scripts/t26/console.sh up|down|status|deploy|test N|test-down   the ONE work console (owner 2026-11-29): fabric121-console on 100.77.246.23:3034 (docker/tw/console.yaml, src/work/hub), a thin hub in front of
# the world consoles (creative, survival; both stay separate processes on their compose networks and publish nothing). The page has a world picker; CI and Snapshots are the shared folders.
#   up          start the hub (the world consoles must be up: scripts/t26/creative.sh up, scripts/t26/survival.sh up)
#   deploy      the committed code live: every module loads (rootless docker, no network), then the world consoles and the hub restart (check their state.json for a running job first), then the hub answers
#   test N      a console for test world N (1..9; its server must be up: scripts/t26/up.sh N) as the "Test world" of the picker: container fabric121-console-test (nice to the host: 2 GB, 2 CPUs), data in
#               /mnt/data/forgeaip-play/test121/console-data/N, the game speed and the pumpkin temporary block of the test worlds; the hub joins the world's network
#   test-down   stop that console and let the hub leave the test networks (the world stays)
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
C=(docker compose -f "$TW_REPO/docker/tw/console.yaml" --project-directory "$TW_REPO/docker/tw")
check() { for _ in $(seq 1 30); do [ "$(curl -s -o /dev/null -w '%{http_code}' --max-time 3 http://100.77.246.23:3034/api/worlds)" = 200 ] && { curl -s --max-time 5 http://100.77.246.23:3034/api/worlds; echo; return 0; }; sleep 2; done; echo "the hub does not answer on 3034" >&2; return 1; }
case ${1:-status} in
up) NODE_IMG=$NODE_IMG "${C[@]}" up -d; check;;
down) "${C[@]}" stop;;
status) "${C[@]}" ps; check;;
deploy)
  docker run --rm --network none -v "$TW_REPO":/w -w /w "$NODE_IMG" node tests/test_modules_load_pure.js
  for c in fabric121-console-creative fabric121-console-survival-hard; do docker restart "$c" >/dev/null; done
  NODE_IMG=$NODE_IMG "${C[@]}" up -d --force-recreate; sleep 15; check;;
test)
  N=${2:?world number 1..9}; tw_names "$N"
  [ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] || { echo "test world $N is not up: scripts/t26/up.sh $N" >&2; exit 1; }
  . "$TW_HOME/.env"
  D=/mnt/data/forgeaip-play/test121/console-data/$N; mkdir -p "$D"; [ -f "$D/none.json" ] || echo '{"blocks":[]}' > "$D/none.json"
  docker rm -f fabric121-console-test >/dev/null 2>&1 || true
  docker run -d --name fabric121-console-test --restart no --network "$TW_NET" --memory 2g --cpus 2 --entrypoint node -w /app \
    -v "$TW_REPO":/app:ro -v "$D":/work -v "$TW_VOL":/world:ro -v /mnt/data/forgeaip/mc-assets:/mc-assets:ro \
    -e MC_HOST=mc -e MC_PORT=25565 -e "MC_VERSION=$TW_BOT" -e BOT_REGISTRY=vanilla -e BOT_MOD_TABLE=/work/none.json -e RCON_HOST=mc -e RCON_PORT=25575 -e "RCON_PASSWORD=$RCON_PASSWORD" \
    -e NODE_OPTIONS=--max-old-space-size=1536 -e WORK_DATA=/work -e WORK_BIND=0.0.0.0 -e WORK_PORT=3020 -e WORK_MAX_BOTS=24 -e WORK_WORLD=/world/world -e WORK_ASSETS=/mc-assets -e "WORK_MC_VERSION=$TW_MC" \
    -e TEMP_BLOCK=pumpkin -e "GAME_SPEED=$("$TW_REPO/scripts/t26/speed.sh" "$N")" "$NODE_IMG" src/work/console.js >/dev/null
  docker network connect "$TW_NET" fabric121-console 2>/dev/null || true       # the hub reaches the test console by its name on the test world's network
  echo "test console for world $N up; pick \"Test world\" in the page"; sleep 8; check;;
test-down)
  docker rm -f fabric121-console-test >/dev/null 2>&1 || true
  for n in $(docker network ls --format '{{.Name}}' | grep -E "^forgeaip-${TW_TAG}-[1-9]_net$" || true); do docker network disconnect "$n" fabric121-console 2>/dev/null || true; done     # else the world's network cannot be removed
  echo "test console stopped";;
*) echo "up|down|status|deploy|test N|test-down" >&2; exit 2;;
esac
