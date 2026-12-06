#!/usr/bin/env bash
# waitany.sh ID... : block (max ~590 s) until any jobd job has "ended" set; print the ended ids
for i in $(seq 1 118); do
  done_ids=""
  for id in "$@"; do grep -q '"ended": [0-9]' /home/coder/.local/state/jobd/jobs/$id/meta.json 2>/dev/null && done_ids="$done_ids $id"; done
  [ -n "$done_ids" ] && { echo "ENDED:$done_ids"; exit 0; }
  sleep 5
done
echo "still running"
