#!/usr/bin/env bash
# scripts/fabric/down.sh N [--purge]   stop the wrapped Fabric server of slot N (scripts/fabric/up.sh); the JVM saves the world on SIGTERM. --purge deletes its server dir.
# Only a container this script family started (label ai.forgeaip.kind=wrapped) is touched.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../t26/profile.sh"
tw_names "${1:?slot 1..9}"
if [ "$(docker inspect -f '{{index .Config.Labels "ai.forgeaip.kind"}}' "$TW_SERVER" 2>/dev/null)" = wrapped ]; then
  docker stop -t 60 "$TW_SERVER" >/dev/null && docker rm "$TW_SERVER" >/dev/null
  docker network rm "$TW_NET" >/dev/null 2>&1 || true
fi
[ "${2:-}" = --purge ] && rm -rf "/mnt/data/forgeaip-play/fabric/1.21.1/w$TW_N"
echo "wrapped slot $TW_N down"
