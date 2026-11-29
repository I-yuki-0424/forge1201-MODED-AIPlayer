#!/usr/bin/env bash
# scripts/t26/mods.sh   make /mnt/data/forgeaip-play/tw/<tag>/mods exactly the jars of the current profile (docker/tw/<profile>.json "mods"): download what is missing, check sha512, remove the rest.
# The profile's "replayMods" (ServerReplay and its Kotlin runtime, TASK-20261130-086) go the same way to tw/<tag>/replay-mods: a directory of their own, so the creative/survival servers
# and a world started from a checkout without them (whose mods.sh would remove unknown jars) never share or lose them.
# The jars are untrusted downloads: they live in their own directory and are only ever loaded by the server containers.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
mkdir -p "$TW_MODS" "$TW_REPLAY_MODS"
for KEY in mods replayMods; do DIR=$TW_MODS; [ $KEY = mods ] || DIR=$TW_REPLAY_MODS
python3 -I - "$TW_LOCK" "$DIR" "$KEY" <<'PY'
import json, sys, os, hashlib, urllib.request
lock, d, key = json.load(open(sys.argv[1])), sys.argv[2], sys.argv[3]
want = {m["file"]: m for m in lock.get(key, [])}
for f in os.listdir(d):
    if f not in want: os.remove(os.path.join(d, f)); print("removed", f)
for f, m in want.items():
    if "/" in f or f.startswith("."): sys.exit(f"bad file name {f}")
    if not m["url"].startswith("https://cdn.modrinth.com/data/"): sys.exit(f"not a Modrinth CDN url: {f}")
    p = os.path.join(d, f)
    if os.path.exists(p) and hashlib.sha512(open(p, "rb").read()).hexdigest() == m["sha512"]: continue
    data = urllib.request.urlopen(urllib.request.Request(m["url"], headers={"User-Agent": "forgeaip-test-setup"})).read()
    if hashlib.sha512(data).hexdigest() != m["sha512"]: sys.exit(f"sha512 mismatch: {f}")
    open(p, "wb").write(data); print("downloaded", f)
print(len(want), key, "ok for", lock["name"])
PY
done
