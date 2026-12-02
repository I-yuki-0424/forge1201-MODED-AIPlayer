#!/usr/bin/env bash
# scripts/bot/runtime.sh PLATFORM VERSION   prints the bot runtime (rust | js) a harness, CI or console process gets: BOT_RUNTIME=rust|js in the environment wins, any other
# non-empty value is js, unset means rust when "PLATFORM VERSION" is listed in src/work/service/runtime.json "rust" (the same rule as src/work/service/runtime.js).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
python3 -I - "$root/src/work/service/runtime.json" "${1:?platform}" "${2:?version}" "${BOT_RUNTIME:-}" <<'PY'
import json, sys
f, plat, ver, env = sys.argv[1:5]
v = env.strip().lower()
print(v if v in ("rust", "js") else "js" if v else "rust" if f"{plat} {ver}" in json.load(open(f))["rust"] else "js")
PY
