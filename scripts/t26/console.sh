#!/usr/bin/env bash
# scripts/t26/console.sh up|down|status|deploy|hub|test N [--quiet]|test-down [N]   the ONE work console (owner 2026-11-29): fabric121-console on 100.77.246.23:3034 and, for the public name bots.i-yuki.com
# (Cloudflare Access), on 127.0.0.1:3020 (docker/tw/console.yaml, src/work/hub). A thin hub in front of the world consoles (creative, survival, up to nine test worlds; each its own process on its compose
# network, none publishes a port). The page has a world picker; CI and Snapshots are the shared folders; /api/worlds and /metrics are the discovery and load figures (WORLDS-REGISTRY-v1).
#   up          register the standing worlds, start the hub (the world consoles must be up: scripts/t26/creative.sh up, scripts/t26/survival.sh up)
#   deploy      the committed code live: every module loads (rootless docker, no network), the bot host binary is current (scripts/bot/ensure.sh builds it when its sources changed;
#               BOT_RUNTIME rust, the default on Fabric 1.21.1), then the standing worlds' bot hosts and consoles (creative.sh / survival.sh restart-console) and the hub restart
#               (check their state.json for a running job first), then the hub answers
#   hub         only the hub part of deploy: re-register the standing worlds and recreate the hub (scripts/ops/deploy.sh calls it with AIP_REPO=<release>; the worlds are left alone)
#   test N      a console for test world N (1..9; its server must be up: scripts/t26/up.sh N starts this itself): container fabric121-console-test-N (1 GB, 1 CPU; state in a tmpfs with the JS bots,
#               with the Rust bots (BOT_RUNTIME rust, the default) in /mnt/data/forgeaip-play/aipbot/testN (mode 700, emptied at every start and at test-down) shared with the host container
#               fabric121-aipbot-test-N (1 GB, 1 CPU, no port, the socket aipbot.sock there): both go with the world),
#               the game speed and the pumpkin temporary block of the test worlds; registers world "testN" and lets the hub join the world's network
#   test-down [N]   stop that console and its bot host (all test consoles without N), unregister the world, let the hub leave the network (else it cannot be removed); the world stays
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
SELF=${AIP_REPO:-/home/coder/projects/forge1201-MODED-AIPlayer}     # the checkout the compose files mount (a release of scripts/ops/deploy.sh: AIP_REPO=<release>)
C=(docker compose -f "$TW_REPO/docker/tw/console.yaml" --project-directory "$TW_REPO/docker/tw")
HUBENV=/mnt/data/forgeaip-play/console/hub.env
check() { for _ in $(seq 1 30); do [ "$(curl -s -o /dev/null -w '%{http_code}' --max-time 3 http://100.77.246.23:3034/api/worlds)" = 200 ] && { curl -s --max-time 8 http://100.77.246.23:3034/api/worlds | python3 -c "import json,sys; d=json.load(sys.stdin); print(' '.join(f\"{w['id']}={'up' if w['up'] else 'down'}\" for w in d['worlds']))"; return 0; }; sleep 2; done; echo "the hub does not answer on 3034" >&2; return 1; }
# the Access settings of the public name (not secrets, but not for the repo): made once from the old play console's file, then edited by hand if the Access application changes
hubenv() {
  [ -f "$HUBENV" ] && return 0
  mkdir -p "$(dirname "$HUBENV")"; umask 077
  grep -E '^(WORK_PUBLIC_HOST|CF_ACCESS_TEAM|CF_ACCESS_AUD|WORK_ALLOWED_EMAILS)=' /mnt/data/forgeaip-play/.env > "$HUBENV" 2>/dev/null || { echo "no $HUBENV and no old settings to make it from: the hub starts without the public name" >&2; : > "$HUBENV"; }
}
reconnect() { for c in $(docker ps --format '{{.Names}}' | grep -E '^fabric121-console-test-[1-9]$' || true); do n=${c##*-}; tw_names "$n"; docker network connect "$TW_NET" fabric121-console 2>/dev/null || true; done; }
case ${1:-status} in
up) "$TW_REPO/scripts/t26/worlds.sh" standing; hubenv; NODE_IMG=$NODE_IMG "${C[@]}" up -d; reconnect; check;;
down) "${C[@]}" stop;;
status) "${C[@]}" ps; check;;
deploy)
  docker run --rm --network none -v "$TW_REPO":/w -w /w "$NODE_IMG" node tests/test_modules_load_pure.js
  # the standing worlds: the bot host (rust) is made current and restarted first, then the console (creative.sh / survival.sh restart-console)
  "$TW_REPO/scripts/t26/creative.sh" restart-console; "$TW_REPO/scripts/t26/survival.sh" restart-console
  "$TW_REPO/scripts/t26/worlds.sh" standing; hubenv
  NODE_IMG=$NODE_IMG "${C[@]}" up -d --force-recreate; reconnect; sleep 15; check;;
hub) "$TW_REPO/scripts/t26/worlds.sh" standing; hubenv; NODE_IMG=$NODE_IMG "${C[@]}" up -d --force-recreate; reconnect; sleep 15; check;;
test)
  N=${2:?world number 1..9}; tw_names "$N"; CN=fabric121-console-test-$N
  [ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] || { echo "test world $N is not up: scripts/t26/up.sh $N" >&2; exit 1; }
  . "$TW_HOME/.env"
  NM=(); [ "$TW_REPO" = "$SELF" ] || NM=(-v "$SELF/node_modules":/app/node_modules:ro)            # a clone of the commit under test has no modules of its own (as scripts/t26/run.sh)
  docker rm -f "$CN" "fabric121-aipbot-test-$N" >/dev/null 2>&1 || true
  HD="$TW_HOME/out/brain/w$N"; mkdir -p "$HD"             # the harness's bots on this world (src/debug/harness_feed.js: scripts/t26/run.sh writes /out/brain/wN), read-only here
  # the bot runtime (scripts/bot/runtime.sh): rust = a host container next to the console, both on one fresh data dir (state.json, jobs/, the socket); js = the tmpfs as before
  RT=$(BOT_RUNTIME=${BOT_RUNTIME:-} "$TW_REPO/scripts/bot/runtime.sh" fabric "$TW_BOT"); BD=/mnt/data/forgeaip-play/aipbot/test$N
  WORKV=(--tmpfs /work:rw,size=128m); RTE=(-e BOT_RUNTIME=js)
  if [ "$RT" = rust ]; then
    "$TW_REPO/scripts/bot/ensure.sh" >&2
    rm -rf "$BD"; mkdir -p "$BD"; chmod 700 "$BD"
    docker run -d --name "fabric121-aipbot-test-$N" --restart no --network "$TW_NET" --memory 1g --cpus 1 -w /work -v "$TW_REPO":/app:ro -v "$BD":/work \
      --label ai.forgeaip.world="test$N" --label ai.forgeaip.role=bothost --label ai.forgeaip.kind=test --label ai.forgeaip.slot="$N" \
      -e "AIPBOT_RCON_PASSWORD=$RCON_PASSWORD" -e AIPBOT_MODELS=/app/models/experts --entrypoint /app/rust/aipbot/bin/aipbot "$NODE_IMG" \
      serve --socket /work/aipbot.sock --data /work --server mc:25565 --rcon mc:25575 --max-bots 24 >/dev/null
    WORKV=(-v "$BD":/work); RTE=(-e BOT_RUNTIME=rust -e AIPBOT_SOCKET=/work/aipbot.sock -e AIPBOT_SHARED=1)
  fi
  docker run -d --name "$CN" --restart no --network "$TW_NET" --memory 1g --cpus 1 --entrypoint node -w /app "${WORKV[@]}" "${RTE[@]}" \
    --label ai.forgeaip.world="test$N" --label ai.forgeaip.role=console --label ai.forgeaip.kind=test --label ai.forgeaip.slot="$N" --label ai.forgeaip.game-port="$TW_PORT" \
    -v "$TW_REPO":/app:ro "${NM[@]}" -v "$TW_VOL":/world:ro -v /mnt/data/forgeaip/mc-assets:/mc-assets:ro -v "$HD":/harness:ro \
    -e MC_HOST=mc -e MC_PORT=25565 -e "MC_VERSION=$TW_BOT" -e BOT_REGISTRY=vanilla -e BOT_MOD_TABLE=/work/none.json -e RCON_HOST=mc -e RCON_PORT=25575 -e "RCON_PASSWORD=$RCON_PASSWORD" \
    -e NODE_OPTIONS=--max-old-space-size=768 -e WORK_DATA=/work -e WORK_BIND=0.0.0.0 -e WORK_PORT=3020 -e WORK_MAX_BOTS=24 -e WORK_WORLD=/world/world -e WORK_ASSETS=/mc-assets -e "WORK_MC_VERSION=$TW_MC" -e WORK_HARNESS_DIR=/harness \
    -e TEMP_BLOCK=pumpkin -e "GAME_SPEED=$("$TW_REPO/scripts/t26/speed.sh" "$N" 2>/dev/null || echo 1)" "$NODE_IMG" src/work/console.js >/dev/null
  docker network connect "$TW_NET" fabric121-console 2>/dev/null || true       # the hub reaches the console by its name on the test world's network
  SEED=$("$TW_REPO/scripts/t26/rcon.sh" "$N" seed 2>/dev/null | grep -o -- '-\?[0-9]\{4,\}' | head -1 || true)
  "$TW_REPO/scripts/t26/worlds.sh" register "test$N" test "$N" "Test world $N" "$TW_PORT" "$TW_SERVER" "$CN" ${SEED:+"$SEED"}
  if [ "${3:-}" = --quiet ]; then echo "console for test world $N registered ($RT bots)"; else echo "console for test world $N up ($RT bots); pick \"Test world $N\" in the page"; sleep 6; check; fi;;
test-down)
  list=${2:-}; [ -n "$list" ] || list=$(docker ps -a --format '{{.Names}}' | sed -n 's/^fabric121-console-test-\([1-9]\)$/\1/p')
  for n in $list; do tw_names "$n"
    docker rm -f "fabric121-console-test-$n" "fabric121-aipbot-test-$n" >/dev/null 2>&1 || true; rm -rf "/mnt/data/forgeaip-play/aipbot/test$n"
    docker network disconnect "$TW_NET" fabric121-console >/dev/null 2>&1 || true               # else the world's network cannot be removed
    "$TW_REPO/scripts/t26/worlds.sh" unregister "test$n"
  done; echo "test console(s) stopped: ${list:-none}";;
*) echo "up|down|status|deploy|hub|test N|test-down [N]" >&2; exit 2;;
esac
