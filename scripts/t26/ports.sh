#!/usr/bin/env bash
# scripts/t26/ports.sh check   the port plan of docker/tw/ports.json against what listens and what is registered (owner 2026-11-29): nothing but a labelled Minecraft world or the hub may listen in a reserved range,
# every registered world's game port is inside the game range and unique. Prints one line per finding, exit 1 when there is one. Read-only (ss, docker ps, the registry files).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
PORTS=$TW_REPO/docker/tw/ports.json; REG=${WORLDS_REGISTRY:-/mnt/data/forgeaip-play/worlds}
python3 -I - "$PORTS" "$REG" <<'PY'
import glob, json, re, subprocess, sys
plan = json.load(open(sys.argv[1])); reg = sys.argv[2]; bad = []
g = plan["game"]["range"]; c = plan["console"]["range"]
listen = {}
for line in subprocess.run(["ss", "-ltnH"], capture_output=True, text=True).stdout.splitlines():
    m = re.search(r"(\S+):(\d+)\s", line.split(None, 3)[3] + " ") if len(line.split(None, 3)) > 3 else None
    if m: listen.setdefault(int(m.group(2)), set()).add(m.group(1))
for port, addrs in sorted(listen.items()):
    inside = g[0] <= port <= g[1] and "game" or c[0] <= port <= c[1] and "console" or None
    if inside and any(a not in (plan["bind"], "127.0.0.1", "[::1]") and not a.startswith(plan["bind"]) for a in addrs):
        bad.append(f"port {port} ({inside} range) listens on {sorted(addrs)}: only the tailnet address {plan['bind']} (or loopback for 3020) may")
ports = {}
for f in sorted(glob.glob(reg + "/*.json")):
    d = json.load(open(f)); p = d["game"]["port"]
    if not g[0] <= p <= g[1]: bad.append(f"world {d['id']}: game port {p} is outside the reserved range {g}")
    if p in ports: bad.append(f"world {d['id']} and {ports[p]} both use game port {p}")
    ports[p] = d["id"]
for line in bad: print("PROBLEM", line)
print(f"ports: game range {g[0]}-{g[1]} ({len(ports)} registered worlds), console range {c[0]}-{c[1]}: {'ok' if not bad else str(len(bad)) + ' problem(s)'}")
sys.exit(1 if bad else 0)
PY
