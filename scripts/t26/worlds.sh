#!/usr/bin/env bash
# scripts/t26/worlds.sh register ID KIND SLOT LABEL GAME_PORT SERVER_CONTAINER CONSOLE_CONTAINER [SEED] | unregister ID | list | standing
# The worlds registry (docs/implemented/WORLDS-REGISTRY-v1.md): /mnt/data/forgeaip-play/worlds/<id>.json, one small JSON per world that exists (no secrets: names, ports, containers). Written when a world and its
# console start, removed when they stop; the hub (src/work/hub) reads it for the world picker, /api/worlds and /metrics, and anything else on the host (the VPS dashboard) may read the same files.
#   standing   (re)write the entries of the creative and survival worlds (they are always there)
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
REG=${WORLDS_REGISTRY:-/mnt/data/forgeaip-play/worlds}; mkdir -p "$REG"; chmod 755 "$REG"
reg() {   # reg ID KIND SLOT LABEL PORT SERVER CONSOLE [SEED]
  python3 -I - "$REG" "$TW_PROFILE" "$TW_MC" "$@" <<'PY'
import json, os, re, sys, time
reg, profile, mc, id_, kind, slot, label, port, server, console = sys.argv[1:11]
seed = sys.argv[11] if len(sys.argv) > 11 else None
assert re.fullmatch(r"[a-z0-9_-]{1,24}", id_) and kind in ("creative", "survival", "test", "other") and re.fullmatch(r"\d{1,2}", slot) and re.fullmatch(r"\d{4,5}", port)
assert re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,63}", server) and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,63}", console)
doc = {"v": 1, "id": id_, "label": label[:40], "kind": kind, "slot": int(slot), "mc": mc, "profile": profile, "game": {"host": "100.77.246.23", "port": int(port)},
       "containers": {"server": server, "console": console}, "console": {"url": f"http://{console}:3020"}, "started": int(time.time())}
if seed: doc["seed"] = seed
tmp = os.path.join(reg, f".{id_}.tmp")
with open(tmp, "w") as f: json.dump(doc, f)
os.chmod(tmp, 0o644); os.replace(tmp, os.path.join(reg, f"{id_}.json"))
PY
}
case ${1:-list} in
register) shift; reg "$@";;
unregister) [[ ${2:?id} =~ ^[a-z0-9_-]{1,24}$ ]] && rm -f "$REG/$2.json";;
standing)
  reg creative creative 0 "Creative" 25620 fabric121-creative fabric121-console-creative
  reg survival survival 10 "Survival (Hard)" 25630 fabric121-survival-hard fabric121-console-survival-hard;;
list) for f in "$REG"/*.json; do [ -e "$f" ] && python3 -I -c "import json,sys; d=json.load(open(sys.argv[1])); print(d['id'], d['kind'], d['slot'], d['game']['port'], d['containers']['server'], d['console']['url'])" "$f"; done || true;;
*) echo "register|unregister|list|standing" >&2; exit 2;;
esac
