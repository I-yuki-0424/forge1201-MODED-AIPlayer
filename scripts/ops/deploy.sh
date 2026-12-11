#!/usr/bin/env bash
# scripts/ops/deploy.sh [--dry-run|--selftest|--prepare]   the standing services follow main by themselves (owner 2026-12-11, docs/implemented/OPS-GATE-DEPLOY-v1.md).
# A user timer (deploy/systemd/aip-deploy.timer, every 5 min) runs this. Blue/green: every main commit becomes a release
# /mnt/data/forgeaip-play/deploy/releases/<sha> (a detached worktree of the deploy clone, its own node_modules: hard links of the previous release's when
# package-lock.json is the same, else npm ci in docker; rust/aipbot/bin/aipbot by scripts/bot/ensure.sh; tests/test_modules_load_pure.js must pass), then the
# symlink deploy/current -> the release. The containers mount the release's real path (never the symlink).
# Per standing world (creative, survival): its bot host + console move to the newest release (`AIP_REPO=<release> <release>/scripts/t26/<world>.sh
# restart-console`) only when no job of that world runs (console-data/<world>/state.json: no entry of .jobs with .state == "running", and the hub's
# /api/worlds `running` is 0), or the world has waited DEPLOY_MAX_WAIT (6 h) since it first fell behind. Then the hub (scripts/t26/console.sh hub).
# A world whose containers are not running is left alone (the owner stopped it). Checks after each restart: the /app mount is the release; the hub
# answers /api/worlds 200 on the tailnet and lists the world up; a request with a proxy header and no Access assertion to 127.0.0.1:3020 gets 403 (and
# the same request without the header 200); `ss -ltn` shows no new listener outside loopback and the tailnet. A failed check rolls that service back to
# the /app source it had before (a release, or the developer checkout at the first cut-over) and the sha is not tried again for it.
# The newest DEPLOY_KEEP (3) releases are kept, and every release a container still mounts or a rollback needs.
# State and reports: /mnt/data/forgeaip-play/ops/deploy (state.json, last.json, runs/<time>.log).   --prepare: make the release and `current`, restart nothing.
set -uo pipefail
URL=https://github.com/I-yuki-0424/forge1201-MODED-AIPlayer.git
DROOT=${DEPLOY_ROOT:-/mnt/data/forgeaip-play/deploy}
OPS=${DEPLOY_OPS:-/mnt/data/forgeaip-play/ops/deploy}
DEV=/home/coder/projects/forge1201-MODED-AIPlayer
MAX_WAIT=${DEPLOY_MAX_WAIT:-21600}
KEEP=${DEPLOY_KEEP:-3}
TAILNET=100.77.246.23
NPM_IMG=node:20-slim
export GIT_LFS_SKIP_SMUDGE=1 XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/1000} DOCKER_HOST=${DOCKER_HOST:-unix:///run/user/1000/docker.sock}

say() { echo "[deploy $(date '+%F %T')] $*"; }
die() { echo "deploy: $*" >&2; exit 2; }
valid_root() { [[ $1 =~ ^/[A-Za-z0-9._/-]+$ && $1 != *..* ]]; }
is_sha() { [[ $1 =~ ^[0-9a-f]{40}$ ]]; }

# the containers of each service (the console's /app mount says which code runs)
console_of() { case $1 in creative) echo fabric121-console-creative;; survival) echo fabric121-console-survival-hard;; hub) echo fabric121-console;; esac; }
bothost_of() { case $1 in creative) echo fabric121-aipbot-creative;; survival) echo fabric121-aipbot-survival;; esac; }
datadir_of() { case $1 in creative) echo /mnt/data/forgeaip-play/creative121/console-data/creative;; survival) echo /mnt/data/forgeaip-play/survival121/console-data/survival;; esac; }

# ---- decision logic (pure: used by the run and by --selftest) -------------------------------------------------------------------------------
# jobs_running STATE_JSON: the number of jobs with state "running"; nothing (exit 1) when the file cannot be read (counts as busy)
jobs_running() { jq -er '[.jobs[]? | select(.state == "running")] | length' "$1" 2>/dev/null; }
# decision BUSY(0|1) PENDING_SINCE NOW MAX_WAIT -> deploy | wait | deploy-forced
decision() {
  [ "$1" = 0 ] && { echo deploy; return; }
  [ $(( $3 - $2 )) -ge "$4" ] && { echo deploy-forced; return; }
  echo wait
}
# pending_since OLD_PENDING NOW: the time the service first fell behind (kept while it stays behind, so newer releases do not restart the clock)
pending_since() { [[ ${1:-} =~ ^[0-9]+$ ]] && [ "$1" -gt 0 ] && echo "$1" || echo "$2"; }
# rollback_target PREVIOUS_APP_SOURCE: where a failed service goes back to (the developer checkout when it had none)
rollback_target() { [ -n "${1:-}" ] && [ -d "$1" ] && echo "$1" || echo "$DEV"; }
# prune_list RELEASES_DIR KEEP IN_USE...: the release dirs to delete (newest KEEP by .ready time kept, and every one in IN_USE)
prune_list() {
  local dir=$1 keep=$2; shift 2
  local -A use=(); local u; for u in "$@"; do [ -n "$u" ] && use[${u%/}]=1; done
  local i=0 r
  while read -r r; do
    [ -n "$r" ] || continue; r=${r%/}; i=$((i + 1))
    [ "$i" -le "$keep" ] && continue
    [ -n "${use[$r]:-}" ] && continue
    echo "$r"
  done < <(for r in "$dir"/*/; do r=${r%/}; is_sha "${r##*/}" || continue; printf '%s %s\n' "$(stat -c %Y "$r/.ready" 2>/dev/null || echo 0)" "$r"; done | sort -rn | cut -d' ' -f2-)
}
# outside_listeners: the listening addresses of `ss -ltnH` that are neither loopback nor the tailnet (one per line, sorted)
outside_listeners() {
  awk '{print $4}' | while read -r a; do
    local h=${a%:*}; h=${h#[}; h=${h%]}; h=${h%%%*}
    case $h in 127.*|::1|"$TAILNET"|fd7a:115c:a1e0:*) ;; *) echo "$a";; esac
  done | LC_ALL=C sort -u
}
# new_listeners BEFORE_FILE AFTER_FILE: listeners outside loopback/tailnet that appeared
new_listeners() { LC_ALL=C comm -13 <(outside_listeners < "$1") <(outside_listeners < "$2"); }

# ---- state ----------------------------------------------------------------------------------------------------------------------------------
st_init() { [ -f "$STATE" ] || echo '{"services":{},"releases":{}}' > "$STATE"; }
st_jq() { local t; t=$(mktemp "$OPS/.state.XXXXXX") && jq "$@" "$STATE" > "$t" && mv -f "$t" "$STATE" || { rm -f "$t"; say "state.json not updated"; return 1; }; }
st_get() { jq -r --arg w "$1" ".services[\$w].$2 // empty" "$STATE"; }
st_set() { st_jq --arg w "$1" --arg k "$2" --arg v "$3" '.services[$w][$k] = $v'; }
app_source() { docker inspect -f '{{range .Mounts}}{{if eq .Destination "/app"}}{{.Source}}{{end}}{{end}}' "$1" 2>/dev/null; }
running() { [ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" = true ]; }

# ---- the release ----------------------------------------------------------------------------------------------------------------------------
make_release() {   # make_release SHA -> the release dir (ready) or exit 1
  local sha=$1 rel=$DROOT/releases/$1 prev lh plh
  [ -f "$rel/.ready" ] && { echo "$rel"; return 0; }
  [ "$DRY" = 1 ] && { say "dry-run: would build release ${sha:0:8} in $rel" >&2; echo "$rel"; return 0; }
  git -C "$REPO" worktree prune
  if [ -e "$rel" ]; then git -C "$REPO" worktree remove --force "$rel" 2>/dev/null; rm -rf "$rel"; fi
  git -C "$REPO" worktree add -q -f --detach "$rel" "$sha" >&2 || return 1
  lh=$(sha256sum < "$rel/package-lock.json" | cut -c1-16)
  prev=$(readlink -f "$DROOT/current" 2>/dev/null || true)
  plh=$([ -n "$prev" ] && [ -f "$prev/package-lock.json" ] && sha256sum < "$prev/package-lock.json" | cut -c1-16)
  if [ -n "$prev" ] && [ "$plh" = "$lh" ] && [ -d "$prev/node_modules" ]; then
    say "node_modules: hard links of ${prev##*/} (same package-lock.json)" >&2
    cp -al "$prev/node_modules" "$rel/node_modules" || return 1
  else
    say "node_modules: npm ci" >&2
    nice -n 10 timeout 20m docker run --rm --name "aip-deploy-npmci-$$" -v "$rel":/w -w /w "$NPM_IMG" npm ci --no-audit --no-fund >&2 || { docker kill "aip-deploy-npmci-$$" >/dev/null 2>&1; return 1; }
  fi
  nice -n 10 "$rel/scripts/bot/ensure.sh" >&2 || return 1
  local img; img=$(sed -n 's/^NODE_IMG=//p' "$rel/scripts/t26/profile.sh" | head -1)      # the consoles' node image (pinned by digest)
  [[ $img =~ ^node@sha256:[0-9a-f]{64}$ ]] || img=$NPM_IMG
  docker run --rm --network none -v "$rel":/w:ro -w /w "$img" node tests/test_modules_load_pure.js >&2 || { say "release ${sha:0:8}: modules do not load" >&2; return 1; }
  date +%s > "$rel/.ready"
  st_jq --arg s "$sha" --argjson t "$(date +%s)" '.releases[$s] = {appeared: $t}'
  echo "$rel"
}
set_current() { local l=$DROOT/.current.$$; ln -sfn "$1" "$l" && mv -T "$l" "$DROOT/current"; }

# ---- restart + checks -----------------------------------------------------------------------------------------------------------------------
restart() {   # restart SERVICE APP_DIR
  local w=$1 app=$2
  case $w in
    creative|survival) (export AIP_REPO=$app; nice -n 10 "$app/scripts/t26/$w.sh" restart-console);;
    hub) (export AIP_REPO=$app; nice -n 10 "$app/scripts/t26/console.sh" hub);;
  esac
}
hub_worlds() { curl -s --max-time 8 "http://$TAILNET:3034/api/worlds"; }
code() { curl -s -o /dev/null -w '%{http_code}' --max-time 8 "$@"; }
checks() {    # checks SERVICE APP_DIR LISTEN_BEFORE -> 0 ok, else prints the failed check
  local w=$1 app=$2 before=$3 c src i
  c=$(console_of "$w"); src=$(app_source "$c")
  [ "$src" = "$app" ] || { echo "$c mounts ${src:-nothing}, not $app"; return 1; }
  running "$c" || { echo "$c is not running"; return 1; }
  if [ -n "$(bothost_of "$w")" ] && running "$(bothost_of "$w")"; then src=$(app_source "$(bothost_of "$w")"); [ "$src" = "$app" ] || { echo "$(bothost_of "$w") mounts $src"; return 1; }; fi
  for i in $(seq 1 30); do [ "$(code "http://$TAILNET:3034/api/worlds")" = 200 ] && break; sleep 3; done
  [ "$(code "http://$TAILNET:3034/api/worlds")" = 200 ] || { echo "hub /api/worlds does not answer 200 on $TAILNET:3034"; return 1; }
  if [ "$w" != hub ]; then
    for i in $(seq 1 30); do [ "$(hub_worlds | jq -r --arg w "$w" '.worlds[]? | select(.id == $w) | .up')" = true ] && break; sleep 3; done
    [ "$(hub_worlds | jq -r --arg w "$w" '.worlds[]? | select(.id == $w) | .up')" = true ] || { echo "the hub lists world $w as not up"; return 1; }
  fi
  [ "$(code http://127.0.0.1:3020/api/worlds)" = 200 ] || { echo "127.0.0.1:3020 /api/worlds without proxy headers is not 200"; return 1; }
  [ "$(code -H 'X-Forwarded-For: 203.0.113.7' http://127.0.0.1:3020/api/worlds)" = 403 ] || { echo "a proxy header without an Access assertion is not refused (403)"; return 1; }
  [ "$(code -H 'Cf-Connecting-Ip: 203.0.113.7' -H 'Cf-Access-Jwt-Assertion: x.y.z' http://127.0.0.1:3020/api/worlds)" = 403 ] || { echo "a bad Access assertion is not refused (403)"; return 1; }
  ss -ltnH > "$OPS/.listen.after"
  local nl; nl=$(new_listeners "$before" "$OPS/.listen.after" | xargs)
  [ -z "$nl" ] || { echo "new listener outside loopback/tailnet: $nl"; return 1; }
  return 0
}

update() {    # update SERVICE SHA REL
  local w=$1 sha=$2 rel=$3 c prev now ps busy n d why
  c=$(console_of "$w"); now=$(date +%s)
  running "$c" || { say "$w: $c is not running: left alone"; st_set "$w" note "not running"; return 0; }
  prev=$(app_source "$c")
  if [ "$prev" = "$rel" ]; then
    [ "$DRY" = 1 ] && { say "$w: already on ${sha:0:8}"; return 0; }
    [ -n "$(st_get "$w" pending_since)" ] && st_jq --arg w "$w" 'del(.services[$w].pending_since)'
    st_set "$w" sha "$sha"; st_set "$w" path "$rel"; return 0
  fi
  [ "$(st_get "$w" failed)" = "$sha" ] && { say "$w: ${sha:0:8} failed its checks before: stays on ${prev##*/}"; return 0; }
  ps=$(pending_since "$(st_get "$w" pending_since)" "$now"); [ "$DRY" = 1 ] || st_set "$w" pending_since "$ps"
  busy=0
  if [ "$w" != hub ]; then
    n=$(jobs_running "$(datadir_of "$w")/state.json") || n=unreadable
    [ "$n" = 0 ] || busy=1
    local hr; hr=$(hub_worlds | jq -r --arg w "$w" '.worlds[]? | select(.id == $w) | .running // 0' 2>/dev/null)
    [[ ${hr:-0} =~ ^[0-9]+$ ]] && [ "${hr:-0}" -gt 0 ] && busy=1
    why="running jobs: state.json $n, hub ${hr:-?}"
  fi
  d=$(decision "$busy" "$ps" "$now" "$MAX_WAIT")
  say "$w: on ${prev##*/}, newest ${sha:0:8}, behind since $(date -d "@$ps" '+%F %T') ${why:+($why)}: $d"
  [ "$d" = wait ] && return 0
  [ "$DRY" = 1 ] && { say "dry-run: would restart $w on $rel"; return 0; }
  ss -ltnH > "$OPS/.listen.before"
  restart "$w" "$rel"
  local bad; bad=$(checks "$w" "$rel" "$OPS/.listen.before")
  if [ -z "$bad" ]; then
    say "$w: on ${sha:0:8}, checks ok"
    st_jq --arg w "$w" --arg s "$sha" --arg p "$rel" --arg prev "$prev" --argjson t "$(date +%s)" --arg d "$d" \
      '.services[$w] = ((.services[$w] // {}) | del(.pending_since) | .sha = $s | .path = $p | .previous = $prev | .deployed = $t | .how = $d)'
    return 0
  fi
  local back; back=$(rollback_target "$prev")
  say "$w: CHECK FAILED ($bad): rolling back to $back"
  restart "$w" "$back"
  local bad2; bad2=$(checks "$w" "$back" "$OPS/.listen.before")
  st_jq --arg w "$w" --arg s "$sha" --arg b "$back" --arg why "$bad" --arg after "${bad2:-ok}" --argjson t "$(date +%s)" \
    '.services[$w].failed = $s | .services[$w].rollback = {at: $t, to: $b, why: $why, after: $after} | .services[$w].path = $b'
  RESULT=rollback
}

main() {
  valid_root "$DROOT" && valid_root "$OPS" || die "bad DEPLOY_ROOT / DEPLOY_OPS"
  [[ $MAX_WAIT =~ ^[0-9]{1,7}$ && $KEEP =~ ^[1-9]$ ]] || die "bad DEPLOY_MAX_WAIT / DEPLOY_KEEP"
  mkdir -p "$DROOT/releases" "$OPS/runs" || die "cannot make $DROOT / $OPS"
  REPO=$DROOT/repo; STATE=$OPS/state.json; RESULT=ok
  exec 9>"$OPS/lock"; flock -n 9 || { say "another deploy run holds the lock: next time"; exit 0; }
  st_init; find "$OPS/runs" -type f -mtime +30 -delete 2>/dev/null
  [ -d "$REPO/.git" ] || git clone -q --no-checkout "$URL" "$REPO" || die "clone failed"
  git -C "$REPO" fetch -q --prune origin '+refs/heads/main:refs/remotes/origin/main' || { say "fetch failed: next time"; exit 0; }
  local sha; sha=$(git -C "$REPO" rev-parse -q --verify 'origin/main^{commit}'); is_sha "$sha" || die "no origin/main"
  local cur; cur=$(readlink -f "$DROOT/current" 2>/dev/null || true)
  # quiet when everything already runs the newest release
  if [ "$DRY" = 0 ] && [ "$cur" = "$DROOT/releases/$sha" ] && [ -f "$cur/.ready" ] && [ "$MODE" = run ]; then
    local w all=1; for w in creative survival hub; do
      running "$(console_of "$w")" || continue
      [ "$(app_source "$(console_of "$w")")" = "$cur" ] || [ "$(st_get "$w" failed)" = "$sha" ] || all=0
    done; [ "$all" = 1 ] && exit 0
  fi
  [ "$DRY" = 1 ] || { LOG=$OPS/runs/$(date +%Y%m%d-%H%M%S)-${sha:0:8}.log; exec >>"$LOG" 2>&1; }
  [ "$(jq -r --arg s "$sha" '.releases[$s].bad // empty' "$STATE")" = true ] && { say "release ${sha:0:8} is bad (did not build): waiting for the next main"; exit 0; }
  # a release that fails to build three times is bad (a docker or registry blip is retried on the next ticks)
  local rel; rel=$(make_release "$sha") || { st_jq --arg s "$sha" '.releases[$s].fails = ((.releases[$s].fails // 0) + 1) | if .releases[$s].fails >= 3 then .releases[$s].bad = true else . end'
    say "release ${sha:0:8} not made (attempt $(jq -r --arg s "$sha" '.releases[$s].fails' "$STATE") of 3)"; RESULT=release-failed; report "$sha"; exit 1; }
  [ "$DRY" = 1 ] || set_current "$rel"
  if [ "$MODE" = run ]; then for w in creative survival hub; do update "$w" "$sha" "$rel"; done; fi
  # keep the newest KEEP releases, every one a container mounts and every rollback target
  local use=("$rel") c; for c in fabric121-console-creative fabric121-console-survival-hard fabric121-console fabric121-aipbot-creative fabric121-aipbot-survival; do use+=("$(app_source "$c")"); done
  for w in creative survival hub; do use+=("$(st_get "$w" previous)" "$(st_get "$w" path)"); done
  local r; while read -r r; do
    [ -n "$r" ] && [[ $r == "$DROOT"/releases/* ]] || continue
    if [ "$DRY" = 1 ]; then say "dry-run: would remove release ${r##*/}"; continue; fi
    say "removing release ${r##*/}"; git -C "$REPO" worktree remove --force "$r" 2>/dev/null; rm -rf "$r"
  done < <(prune_list "$DROOT/releases" "$KEEP" "${use[@]}")
  [ "$DRY" = 1 ] || { git -C "$REPO" worktree prune; report "$sha"; }
}
report() { jq --arg s "$1" --arg r "$RESULT" --argjson t "$(date +%s)" --arg log "${LOG:-}" '{at: $t, main: $s, result: $r, log: $log, services: .services}' "$STATE" > "$OPS/last.json"; }

# ---- selftest: the decision logic on fixtures in a temp dir, offline ------------------------------------------------------------------------
selftest() {
  local tmp ok=0 bad=0; tmp=$(mktemp -d) || exit 1; trap "rm -rf '$tmp'" EXIT
  t() { if eval "$2"; then ok=$((ok + 1)); else bad=$((bad + 1)); echo "FAIL: $1" >&2; fi; }
  echo '{"jobs":[{"id":"j1","state":"paused"},{"id":"j2","state":"running"}]}' > "$tmp/busy.json"
  echo '{"jobs":[{"id":"j1","state":"cancelled"},{"id":"j2","state":"paused"},{"id":"j3","state":"finished"}]}' > "$tmp/idle.json"
  echo '{"jobs":[]}' > "$tmp/none.json"; echo '{"jobs":' > "$tmp/broken.json"
  t "a running job is seen"            '[ "$(jobs_running "$tmp/busy.json")" = 1 ]'
  t "paused/finished jobs are idle"    '[ "$(jobs_running "$tmp/idle.json")" = 0 ] && [ "$(jobs_running "$tmp/none.json")" = 0 ]'
  t "unreadable state counts as busy"  '! jobs_running "$tmp/broken.json" >/dev/null && ! jobs_running "$tmp/missing.json" >/dev/null'
  t "idle world deploys"               '[ "$(decision 0 1000 1001 21600)" = deploy ]'
  t "busy world waits"                 '[ "$(decision 1 1000 $((1000 + 21599)) 21600)" = wait ]'
  t "busy world deploys after 6 h"     '[ "$(decision 1 1000 $((1000 + 21600)) 21600)" = deploy-forced ]'
  t "pending kept while behind"        '[ "$(pending_since 1000 5000)" = 1000 ]'
  t "pending starts now"               '[ "$(pending_since "" 5000)" = 5000 ] && [ "$(pending_since 0 5000)" = 5000 ]'
  mkdir -p "$tmp/rel" "$tmp/prevrel"
  t "rollback to the previous mount"   '[ "$(rollback_target "$tmp/prevrel")" = "$tmp/prevrel" ]'
  t "rollback to the checkout at first" '[ "$(rollback_target "")" = "$DEV" ] && [ "$(rollback_target "$tmp/gone")" = "$DEV" ]'
  local i s; for i in 1 2 3 4 5 6; do s=$(printf '%039d%d' 0 "$i"); mkdir -p "$tmp/rel/$s"; echo "$i" > "$tmp/rel/$s/.ready"; touch -d "@$((1000000 + i * 100))" "$tmp/rel/$s/.ready"; done
  mkdir -p "$tmp/rel/notasha"
  local old1 old2; old1=$tmp/rel/$(printf '%039d%d' 0 1); old2=$tmp/rel/$(printf '%039d%d' 0 2)
  t "prune keeps the newest 3"         '[ "$(prune_list "$tmp/rel" 3 | xargs)" = "$tmp/rel/$(printf "%039d%d" 0 3) $old2 $old1" ]'
  t "prune keeps what is mounted"      '[ "$(prune_list "$tmp/rel" 3 "$old2/" "$tmp/x" | xargs)" = "$tmp/rel/$(printf "%039d%d" 0 3) $old1" ]'
  t "prune never names other dirs"     '! prune_list "$tmp/rel" 1 | grep -q notasha'
  printf '%s\n' 'LISTEN 0 4096 127.0.0.1:3020 0.0.0.0:*' 'LISTEN 0 4096 100.77.246.23:3034 0.0.0.0:*' 'LISTEN 0 4096 127.0.0.53%lo:53 0.0.0.0:*' \
    'LISTEN 0 4096 [::1]:22022 [::]:*' 'LISTEN 0 4096 100.77.246.23%tailscale0:22022 0.0.0.0:*' 'LISTEN 0 4096 [fd7a:115c:a1e0::a74a:f619]%tailscale0:25565 [::]:*' 'LISTEN 0 128 0.0.0.0:22 0.0.0.0:*' > "$tmp/l1"
  cp "$tmp/l1" "$tmp/l2"; printf '%s\n' 'LISTEN 0 4096 127.0.0.1:4000 0.0.0.0:*' 'LISTEN 0 4096 100.77.246.23:3035 0.0.0.0:*' >> "$tmp/l2"
  cp "$tmp/l2" "$tmp/l3"; printf '%s\n' 'LISTEN 0 4096 0.0.0.0:3020 0.0.0.0:*' 'LISTEN 0 4096 [::]:3034 [::]:*' 'LISTEN 0 4096 *:9000 *:*' >> "$tmp/l3"
  t "old public listener is not new"   '[ -z "$(new_listeners "$tmp/l1" "$tmp/l1")" ]'
  t "loopback/tailnet are allowed"     '[ -z "$(new_listeners "$tmp/l1" "$tmp/l2")" ]'
  t "new public listeners are found"   '[ "$(new_listeners "$tmp/l1" "$tmp/l3" | wc -l)" = 3 ] && new_listeners "$tmp/l1" "$tmp/l3" | grep -qx "\[::\]:3034"'
  t "root paths validated"             'valid_root /mnt/data/x && ! valid_root "rel/x" && ! valid_root "/a/../b"'
  echo "deploy selftest: $ok ok, $bad failed"; [ "$bad" = 0 ]
}

DRY=0; MODE=run
case ${1:-} in
  --selftest) selftest; exit;;
  --dry-run) DRY=1; main;;
  --prepare) MODE=prepare; main;;
  "") main;;
  *) sed -n 2,16p "$0"; exit 2;;
esac
