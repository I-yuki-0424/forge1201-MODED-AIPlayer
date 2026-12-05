#!/usr/bin/env bash
# scripts/circuits/label.sh up <label> | down | list | extract <label> [out.jsonl] | match <label> <blueprint.litematic>
# The label server for teacher samples (docs/proposed/CIRCUIT-CLASSES-v1.md section 3): one void superflat world per label, one sample per chunk, built by the owner in
# creative at 100.77.246.23:25631 (tailnet; the owner Seia_Y is operator). `up` opens (or makes) the label's world, saving and closing another one first; `extract` saves
# the world and writes its samples (default /mnt/data/forgeaip-play/labels/<label>.jsonl); `match` finds the label's samples in a blueprint.
# Labels: lower-case letters, digits, '.', '-', '_' (e.g. sorter.select).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../t26/profile.sh"
OUT=/mnt/data/forgeaip-play/labels; mkdir -p "$OUT"
C=(docker compose -f "$TW_REPO/docker/tw/labels.yaml" --project-directory "$TW_REPO/docker/tw")
NAME=forgeaip-labels; VOL=forgeaip-labels_data
running() { docker ps --format '{{.Names}}' | grep -qx "$NAME"; }
current() { docker inspect -f '{{range .Config.Env}}{{println .}}{{end}}' "$NAME" 2>/dev/null | sed -n 's/^LEVEL=//p'; }
rcon() { docker exec "$NAME" rcon-cli "$@"; }
check_label() { [[ ${1:-} =~ ^[a-z0-9._-]+$ ]] || { echo "label: lower-case letters, digits, '.', '-', '_'" >&2; exit 2; }; }
aipbot() {
  local bin=${AIPBOT:-$TW_REPO/rust/aipbot/bin/aipbot}
  [ -n "${AIPBOT:-}" ] || "$TW_REPO/scripts/bot/ensure.sh" >&2
  docker run --rm --network none -v "$VOL":/data:ro -v "$bin":/aipbot:ro -v "$OUT":/out -v "$TW_REPO":/repo:ro -w /repo debian:bookworm-slim /aipbot "$@"
}
case ${1:-} in
  up)
    L=${2:-}; check_label "$L"
    [ -f "$TW_HOME/.env" ] || { echo "no $TW_HOME/.env (run scripts/t26/up.sh once)" >&2; exit 1; }
    . "$TW_HOME/.env"; export RCON_PASSWORD TW_IMAGE TW_MC TW_MODS LABEL=$L
    if running; then
      [ "$(current)" = "$L" ] && { echo "label server: $L is open"; exit 0; }
      rcon save-all flush >/dev/null || true; "${C[@]}" down >/dev/null
    fi
    "$TW_REPO/scripts/t26/mods.sh" >/dev/null
    if ! docker volume inspect "$VOL" >/dev/null 2>&1; then
      docker volume create "$VOL" >/dev/null
      printf '[{"uuid":"734c8e10-06c7-37ad-9971-6f79965693a1","name":"Seia_Y","level":4,"bypassesPlayerLimit":false}]\n' |
        docker run --rm -i -v "$VOL":/data --entrypoint sh "$TW_IMAGE" -c 'cat > /data/ops.json && chown 1000:1000 /data/ops.json'
    fi
    "${C[@]}" up -d mc >/dev/null
    for _ in $(seq 1 100); do [ "$(docker inspect -f '{{.State.Health.Status}}' "$NAME" 2>/dev/null)" = healthy ] && break; sleep 3; done
    [ "$(docker inspect -f '{{.State.Health.Status}}' "$NAME")" = healthy ] || { docker logs --tail 30 "$NAME" >&2; exit 1; }
    for g in "doDaylightCycle false" "doWeatherCycle false" "doMobSpawning false" "doFireTick false" "randomTickSpeed 0" "doTileDrops false" "keepInventory true"; do rcon gamerule $g >/dev/null; done
    rcon time set noon >/dev/null
    # a void world has nothing to stand on: a barrier platform at the spawn (extract ignores barriers), spawn chunk 0,0 holds no sample
    rcon setworldspawn 8 64 8 >/dev/null; rcon forceload add 0 0 >/dev/null; rcon fill 5 63 5 11 63 11 minecraft:barrier keep >/dev/null; rcon forceload remove 0 0 >/dev/null
    echo "label server: $L open at 100.77.246.23:25631 (creative; one sample per chunk, not chunk 0,0 (the spawn); F3+G shows chunk borders)" ;;
  down)
    running && { rcon save-all flush >/dev/null || true; "${C[@]}" down >/dev/null; }; echo "label server stopped (worlds kept in $VOL)" ;;
  list)
    docker run --rm -v "$VOL":/data:ro debian:bookworm-slim sh -c 'for d in /data/*/; do [ -d "$d/region" ] && basename "$d"; done; true' ;;
  extract)
    L=${2:-}; check_label "$L"; out=${3:-$OUT/$L.jsonl}
    { running && [ "$(current)" = "$L" ]; } && rcon save-all flush >/dev/null
    aipbot circuits extract "/data/$L" --label "$L" > "$out"; echo "$out: $(wc -l < "$out") samples" ;;
  match)
    L=${2:-}; check_label "$L"; bp=${3:?blueprint}; src=$OUT/$L.jsonl; [ -f "$src" ] || "$0" extract "$L" >/dev/null
    d=$(cd "$(dirname "$bp")" && pwd); docker run --rm --network none -v "$src":/s.jsonl:ro -v "$d":/bp:ro -v "${AIPBOT:-$TW_REPO/rust/aipbot/bin/aipbot}":/aipbot:ro debian:bookworm-slim /aipbot circuits match /s.jsonl "/bp/$(basename "$bp")" ;;
  *) sed -n 2,6p "$0"; exit 2 ;;
esac
