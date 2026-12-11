#!/usr/bin/env bash
# scripts/ops/gate.sh [--dry-run|--selftest]   the merge gate of main (owner 2026-12-11, docs/implemented/OPS-GATE-DEPLOY-v1.md): every change reaches main
# through the branch main-stage. A user timer (deploy/systemd/aip-gate.timer, every 5 min) runs this; one run judges the NEWEST main-stage commit S
# against main M and, only when every check passes, sets the GitHub commit status `aip-gate` = success on S and fast-forwards main to S (never a force push).
#   nothing to do   main-stage missing, S == M, S already in main, or S already judged (state.json)
#   FAIL at once    M is not an ancestor of S ("not based on main")
#   checks          in a detached worktree at S, stopping at the first failure: (a) npm test (node:20-slim, no network); (b) npm audit --omit=dev
#                   (high/critical = FAIL); (c) scripts/bot/test.sh; (d) NAME=gate scripts/pc/validate.sh fast 14 (last line `VERDICT: OK`);
#                   (e) the simulated CI (REF=<sha> scripts/sim/ci.sh): a test that PASSES on main's last gated commit and does not pass on S = FAIL.
# Three outcomes: PASS, FAIL (status failure, <= 140 characters naming the check; S is never judged again) and ERROR (something outside the commit
# failed: npm ci, the audit service, the CI lock, GitHub): not judged, the next run tries again. A PASS whose status or push failed is kept as
# "unpublished" and only published again. Refuses to start while another run holds the lock or / has < GATE_MIN_FREE_GB (60) GB free.
# State, reports: $GATE_ROOT (/mnt/data/forgeaip-play/ops/gate): state.json, last.json, runs/<time>-<sha8>.{log,json}, repo/ (own clone), wt/ (the worktree),
# nm/<lock hash>/ (node_modules per package-lock.json), simci/ (the gate's own simulated-CI history), simci-repo/ (ci.sh's clone).
set -uo pipefail
URL=https://github.com/I-yuki-0424/forge1201-MODED-AIPlayer.git
GH_REPO=I-yuki-0424/forge1201-MODED-AIPlayer
CONTEXT=aip-gate
NPM_IMG=node:20-slim
ROOT=${GATE_ROOT:-/mnt/data/forgeaip-play/ops/gate}
MIN_FREE_GB=${GATE_MIN_FREE_GB:-60}
export GIT_LFS_SKIP_SMUDGE=1 XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/1000} DOCKER_HOST=${DOCKER_HOST:-unix:///run/user/1000/docker.sock}

say() { echo "[gate $(date '+%F %T')] $*"; }
die() { echo "gate: $*" >&2; exit 2; }
valid_root() { [[ $1 =~ ^/[A-Za-z0-9._/-]+$ && $1 != *..* ]]; }
is_sha() { [[ $1 =~ ^[0-9a-f]{40}$ ]]; }

# ---- decision logic (pure: used by the run and by --selftest) -------------------------------------------------------------------------------
free_gb() { df -BG --output=avail "$1" 2>/dev/null | tail -1 | tr -dc 0-9; }
disk_ok() { [[ ${1:-} =~ ^[0-9]+$ ]] && [ "$1" -ge "$2" ]; }                       # disk_ok FREE_GB MIN_GB
judged() { [ -f "$1" ] && jq -e --arg s "$2" '.judged[$s] // empty' "$1" >/dev/null 2>&1; }   # judged STATE SHA
# decide REPO S M STATE -> one word: judge | notbased | publish | none:<why>
decide() {
  local repo=$1 s=$2 m=$3 st=$4
  [ -n "$s" ] || { echo none:no-main-stage; return; }
  [ -n "$m" ] || { echo none:no-main; return; }
  [ "$s" = "$m" ] && { echo none:equal; return; }
  if judged "$st" "$s"; then
    [ "$(jq -r --arg s "$s" '.judged[$s].published' "$st")" = false ] && { echo publish; return; }
    echo none:judged; return
  fi
  git -C "$repo" merge-base --is-ancestor "$s" "$m" 2>/dev/null && { echo none:in-main; return; }
  git -C "$repo" merge-base --is-ancestor "$m" "$s" 2>/dev/null || { echo notbased; return; }
  echo judge
}
# regressions BASE_JSON CUR_JSON: the tests ("name/kind") that pass in BASE and do not pass in CUR, space separated (empty = none)
regressions() { jq -rn --argjson b "$1" --argjson c "$2" '[$b | to_entries[] | select(.value == "pass") | .key | select(($c[.] // "missing") != "pass")] | join(" ")'; }
# verdicts_of HISTORY_JSONL SHA: {"name/kind": verdict} of the newest simulated-CI run of SHA in that history, or nothing
verdicts_of() { [ -f "$1" ] || return 1; jq -c --arg s "$2" 'select(.sha == $s) | [.tests[] | {key: "\(.name)/\(.kind)", value: .verdict}] | from_entries' "$1" 2>/dev/null | tail -1; }
# validate_ok LOG: the last non-empty line is exactly `VERDICT: OK`
validate_ok() { [ "$(grep -v '^[[:space:]]*$' "$1" 2>/dev/null | tail -1)" = "VERDICT: OK" ]; }
# audit_count JSON_FILE: high + critical advisories of `npm audit --json`, or nothing when the file is not an audit report (ERROR)
audit_count() { jq -er '.metadata.vulnerabilities | ((.high // 0) + (.critical // 0))' "$1" 2>/dev/null; }
short() { local x=${1//$'\n'/ }; printf '%s' "${x:0:140}"; }

# ---- state ----------------------------------------------------------------------------------------------------------------------------------
st_init() { [ -f "$STATE" ] || echo '{"judged":{},"baseline":null}' > "$STATE"; }
st_jq() { local t; t=$(mktemp "$ROOT/.state.XXXXXX") && jq "$@" "$STATE" > "$t" && mv -f "$t" "$STATE" || { rm -f "$t"; say "state.json not updated"; return 1; }; }
st_judge() {   # st_judge SHA VERDICT DESC PUBLISHED REPORT
  st_jq --arg s "$1" --arg v "$2" --arg d "$3" --argjson p "$4" --arg r "$5" --argjson t "$(date +%s)" \
    '.judged[$s] = {verdict: $v, desc: $d, published: $p, report: $r, at: $t} | .judged |= (to_entries | sort_by(.value.at) | .[-300:] | from_entries)'
}

gh_status() {  # gh_status SHA STATE DESC
  [ "$DRY" = 1 ] && { say "dry-run: would set status $2 on ${1:0:8}: $3"; return 0; }
  gh api -X POST "repos/$GH_REPO/statuses/$1" -f state="$2" -f context="$CONTEXT" -f description="$(short "$3")" >/dev/null
}
gitc() { git -C "$REPO" -c credential.helper= -c "credential.helper=!gh auth git-credential" "$@"; }

# node_modules for a commit's package-lock.json: $ROOT/nm/<hash>/node_modules (npm ci in docker, once per lock); prints the dir holding node_modules
ensure_nm() {
  local sha=$1 h d
  h=$(git -C "$REPO" show "$sha:package-lock.json" 2>/dev/null | sha256sum | cut -c1-16) || return 1
  d=$ROOT/nm/$h
  if [ ! -f "$d/.ok" ]; then
    rm -rf "$d" "$d.tmp"; mkdir -p "$d.tmp" || return 1
    git -C "$REPO" show "$sha:package.json" > "$d.tmp/package.json" && git -C "$REPO" show "$sha:package-lock.json" > "$d.tmp/package-lock.json" || return 1
    nice -n 10 timeout 20m docker run --rm --name "aip-gate-npmci-$$" -v "$d.tmp":/w -w /w "$NPM_IMG" npm ci --no-audit --no-fund >&2 || { docker kill "aip-gate-npmci-$$" >/dev/null 2>&1; return 1; }
    touch "$d.tmp/.ok" && mv "$d.tmp" "$d" || return 1
    # keep the four newest
    ls -1dt "$ROOT"/nm/*/ 2>/dev/null | tail -n +5 | while read -r o; do [[ $o == "$ROOT"/nm/* ]] && rm -rf "$o"; done
  fi
  echo "$d"
}

# the simulated CI of one sha, into the gate's own history: prints its verdict map, returns 75 when the CI lock is held, 1 when there is no result
sim_ci() {   # sim_ci SHA NM_DIR WHAT
  local rc v n0 h=$ROOT/simci/history.jsonl
  n0=$(wc -l < "$h" 2>/dev/null || echo 0)
  (cd "$WT" && REF=$1 LABEL=gate WHY=commit NAME="gate $3 ${1:0:8}" CI_HOME="$ROOT/simci" CI_SRC="$ROOT/simci-repo" NODE_MODULES="$2/node_modules" \
     nice -n 10 timeout 4h scripts/sim/ci.sh) >&2; rc=$?
  [ "$rc" = 75 ] && return 75
  tail -n +$((n0 + 1)) "$h" > "$h.new" 2>/dev/null                       # only a record this run appended
  v=$(verdicts_of "$h.new" "$1") && [ -n "$v" ] && [ "$v" != "{}" ] || { say "simulated CI of ${1:0:8} gave no result (exit $rc)" >&2; return 1; }
  echo "$v"
}

# ---- one run --------------------------------------------------------------------------------------------------------------------------------
CHECKS='[]'
check_done() { CHECKS=$(jq -c --arg n "$1" --arg r "$2" --argjson s "$3" --arg d "${4:-}" '. + [{name: $n, result: $r, sec: $s, detail: $d}]' <<< "$CHECKS"); }

finish() {    # finish VERDICT DESC  (PASS | FAIL | ERROR)
  local v=$1 d=$2 pub=false
  local rep="$ROOT/runs/$TAG.json"
  jq -n --arg sha "$S" --arg main "$M" --arg v "$v" --arg d "$d" --argjson c "$CHECKS" --argjson t0 "$T0" --argjson t1 "$(date +%s)" --arg log "$LOG" \
    '{sha: $sha, main: $main, verdict: $v, description: $d, checks: $c, started: $t0, ended: $t1, seconds: ($t1 - $t0), log: $log}' > "$rep"
  cp -f "$rep" "$ROOT/last.json"
  say "VERDICT $v ${S:0:8}: $d"
  case $v in
    ERROR) return 0;;
    FAIL) gh_status "$S" failure "aip-gate: $d" && pub=true; st_judge "$S" FAIL "$d" "$pub" "$rep";;
    PASS) st_judge "$S" PASS "$d" false "$rep"; st_jq --arg s "$S" --argjson v "${CUR_V:-null}" '.judged[$s].verdicts = $v'; publish_pass;;
  esac
}

publish_pass() {   # status success on S, then main fast-forwards to S
  gh_status "$S" success "aip-gate: all checks passed" || { say "status not set: publishing again next run"; return 0; }
  gitc fetch -q origin '+refs/heads/main:refs/remotes/origin/main' || { say "fetch failed: publishing again next run"; return 0; }
  local m; m=$(git -C "$REPO" rev-parse -q --verify 'origin/main^{commit}')
  if [ "$m" != "$S" ] && ! git -C "$REPO" merge-base --is-ancestor "$m" "$S"; then
    say "main moved to ${m:0:8} during the run: S is no longer a fast-forward; not pushed (rebase main-stage on main)"
    st_jq --arg s "$S" '.judged[$s].published = true | .judged[$s].note = "passed, but main moved: not pushed"'; return 0
  fi
  if [ "$m" != "$S" ]; then
    gitc push -q origin "$S:refs/heads/main" || { say "push failed: publishing again next run"; return 0; }
    say "main -> ${S:0:8}"
  fi
  st_jq --arg s "$S" '.judged[$s].published = true | if .judged[$s].verdicts != null then .baseline = {sha: $s, verdicts: .judged[$s].verdicts} else . end'
}

run_checks() {
  local t nmd rc out base bv cur reg n
  # the worktree at S (one fixed path, reset every run)
  git -C "$REPO" worktree prune
  if [ -e "$WT/.git" ]; then git -C "$WT" checkout -q --detach --force "$S" && git -C "$WT" clean -qfdx || { finish ERROR "worktree at S not made"; return; }
  else rm -rf "$WT"; git -C "$REPO" worktree add -q -f --detach "$WT" "$S" || { finish ERROR "worktree at S not made"; return; }; fi
  nmd=$(ensure_nm "$S") || { finish ERROR "npm ci failed"; return; }

  # (a) npm test
  t=$(date +%s); say "(a) npm test"
  nice -n 10 timeout 45m docker run --rm --name "aip-gate-npmtest-$$" --network none -v "$WT":/w -v "$nmd/node_modules":/w/node_modules:ro -w /w "$NPM_IMG" npm test > "$ROOT/runs/$TAG.npmtest.log" 2>&1; rc=$?
  docker kill "aip-gate-npmtest-$$" >/dev/null 2>&1; tail -5 "$ROOT/runs/$TAG.npmtest.log"
  [ "$rc" = 0 ] || { check_done npm-test fail $(( $(date +%s) - t )) "exit $rc"; finish FAIL "npm test failed (exit $rc)"; return; }
  check_done npm-test ok $(( $(date +%s) - t ))

  # (b) npm audit
  t=$(date +%s); say "(b) npm audit --omit=dev"
  timeout 10m docker run --rm --name "aip-gate-audit-$$" -v "$nmd":/w:ro -w /w "$NPM_IMG" npm audit --omit=dev --audit-level=high --json > "$ROOT/runs/$TAG.audit.json" 2>/dev/null
  docker kill "aip-gate-audit-$$" >/dev/null 2>&1
  n=$(audit_count "$ROOT/runs/$TAG.audit.json") || { check_done npm-audit error $(( $(date +%s) - t )) "no report"; finish ERROR "npm audit gave no report"; return; }
  jq -c '.metadata.vulnerabilities' "$ROOT/runs/$TAG.audit.json"
  [ "$n" = 0 ] || { check_done npm-audit fail $(( $(date +%s) - t )) "$n high/critical"; finish FAIL "npm audit: $n high/critical advisories"; return; }
  check_done npm-audit ok $(( $(date +%s) - t )) "$(jq -c '.metadata.vulnerabilities' "$ROOT/runs/$TAG.audit.json")"

  # (c) the bot host's checks
  t=$(date +%s); say "(c) scripts/bot/test.sh"
  (cd "$WT" && nice -n 10 timeout 3h scripts/bot/test.sh) > "$ROOT/runs/$TAG.bottest.log" 2>&1; rc=$?
  tail -8 "$ROOT/runs/$TAG.bottest.log"
  [ "$rc" = 0 ] || { check_done bot-test fail $(( $(date +%s) - t )) "exit $rc"; finish FAIL "scripts/bot/test.sh failed (exit $rc)"; return; }
  check_done bot-test ok $(( $(date +%s) - t ))

  # (d) the merge gate of the Rust server
  t=$(date +%s); say "(d) NAME=gate scripts/pc/validate.sh fast 14"
  (cd "$WT" && NAME=gate nice -n 10 timeout 5h scripts/pc/validate.sh fast 14) > "$ROOT/runs/$TAG.validate.log" 2>&1
  tail -12 "$ROOT/runs/$TAG.validate.log"
  out=$(grep -v '^[[:space:]]*$' "$ROOT/runs/$TAG.validate.log" | tail -1)
  validate_ok "$ROOT/runs/$TAG.validate.log" || { check_done validate fail $(( $(date +%s) - t )) "$out"; finish FAIL "validate.sh: ${out:-no verdict (timeout?)}"; return; }
  check_done validate ok $(( $(date +%s) - t ))

  # (e) the simulated CI against main's last gated commit
  t=$(date +%s)
  base=$(jq -c '.baseline // empty' "$STATE")
  if [ -z "$base" ] || [ "$(jq -r .sha <<< "$base")" != "$M" ]; then
    say "(e) baseline: the simulated CI on main ${M:0:8}"
    local nmm; nmm=$(ensure_nm "$M") || { finish ERROR "npm ci failed (main)"; return; }
    bv=$(sim_ci "$M" "$nmm" baseline); rc=$?
    [ "$rc" = 0 ] || { check_done sim-ci error $(( $(date +%s) - t )) "baseline rc $rc"; finish ERROR "simulated CI baseline of main not made (rc $rc)"; return; }
    st_jq --arg s "$M" --argjson v "$bv" '.baseline = {sha: $s, verdicts: $v}'
    base=$(jq -c '.baseline' "$STATE")
  fi
  say "(e) REF=${S:0:8} scripts/sim/ci.sh"
  cur=$(sim_ci "$S" "$nmd" stage); rc=$?
  [ "$rc" = 75 ] && { check_done sim-ci error $(( $(date +%s) - t )) "lock held"; finish ERROR "simulated CI lock held"; return; }
  [ "$rc" = 0 ] || { check_done sim-ci fail $(( $(date +%s) - t )) "no result"; finish FAIL "simulated CI gave no result (build failed?)"; return; }
  CUR_V=$cur
  reg=$(regressions "$(jq -c .verdicts <<< "$base")" "$cur")
  say "main ${M:0:8}: $(jq -c .verdicts <<< "$base")"; say "S    ${S:0:8}: $cur"
  [ -z "$reg" ] || { check_done sim-ci fail $(( $(date +%s) - t )) "regressed: $reg"; finish FAIL "simulated CI regression (pass on main, not on S): $reg"; return; }
  check_done sim-ci ok $(( $(date +%s) - t )) "$cur"
  finish PASS "all checks passed"
}

main() {
  valid_root "$ROOT" || die "bad GATE_ROOT"
  [[ $MIN_FREE_GB =~ ^[0-9]{1,4}$ ]] || die "bad GATE_MIN_FREE_GB"
  mkdir -p "$ROOT/runs" || die "cannot make $ROOT"
  REPO=$ROOT/repo; WT=$ROOT/wt; STATE=$ROOT/state.json
  exec 9>"$ROOT/lock"; flock -n 9 || { say "another gate run holds the lock: next time"; exit 0; }
  local free; free=$(free_gb /)
  disk_ok "$free" "$MIN_FREE_GB" || { say "only ${free:-?} GB free on / (< $MIN_FREE_GB): next time"; echo "$(date +%s) disk ${free:-?}" > "$ROOT/last-poll"; exit 0; }
  st_init; find "$ROOT/runs" -type f -mtime +90 -delete 2>/dev/null
  [ -d "$REPO/.git" ] || git clone -q --no-checkout "$URL" "$REPO" || die "clone failed"
  gitc fetch -q --prune origin '+refs/heads/*:refs/remotes/origin/*' || { say "fetch failed: next time"; exit 0; }
  S=$(git -C "$REPO" rev-parse -q --verify 'origin/main-stage^{commit}' || true)
  M=$(git -C "$REPO" rev-parse -q --verify 'origin/main^{commit}' || true)
  local d; d=$(decide "$REPO" "$S" "$M" "$STATE")
  [ "$DRY" = 1 ] || echo "$(date +%s) $d ${S:0:8} ${M:0:8}" > "$ROOT/last-poll"
  if [ "$DRY" = 1 ]; then
    say "main-stage ${S:-none} main ${M:-none}: $d"
    case $d in
      judge) say "would run in $WT at ${S:0:8}: npm test, npm audit, scripts/bot/test.sh, validate.sh fast 14, simulated CI$([ "$(jq -r '.baseline.sha // ""' "$STATE")" = "$M" ] || echo " (after a baseline run on main ${M:0:8})"); on PASS: status success + push ${S:0:8} to main";;
      notbased) say "would set status failure on ${S:0:8}: not based on main";;
      publish) say "would publish the earlier PASS of ${S:0:8} (status + push)";;
    esac
    exit 0
  fi
  case $d in none:*) exit 0;; esac
  is_sha "$S" && is_sha "$M" || die "bad refs"
  T0=$(date +%s); TAG=$(date +%Y%m%d-%H%M%S)-${S:0:8}; LOG=$ROOT/runs/$TAG.log
  exec >>"$LOG" 2>&1
  say "main-stage ${S:0:8} main ${M:0:8}: $d (free / ${free} GB)"
  case $d in
    publish) if [ "$(jq -r --arg s "$S" '.judged[$s].verdict' "$STATE")" = PASS ]; then publish_pass
             else gh_status "$S" failure "aip-gate: $(jq -r --arg s "$S" '.judged[$s].desc' "$STATE")" && st_jq --arg s "$S" '.judged[$s].published = true'; fi;;
    notbased) check_done ancestor fail 0 "main ${M:0:8} is not an ancestor"; finish FAIL "not based on main (rebase main-stage on main ${M:0:8})";;
    judge) gh_status "$S" pending "aip-gate: checks running" || say "pending status not set"
           run_checks;;
  esac
}

# ---- selftest: the decision logic on fixtures in a temp dir, offline ------------------------------------------------------------------------
selftest() {
  local tmp ok=0 bad=0; tmp=$(mktemp -d) || exit 1; trap "rm -rf '$tmp'" EXIT
  t() { if eval "$2"; then ok=$((ok + 1)); else bad=$((bad + 1)); echo "FAIL: $1" >&2; fi; }
  local g="git -C $tmp/r -c user.name=t -c user.email=t@t -c commit.gpgsign=false"
  git init -q "$tmp/r" && $g commit -q --allow-empty -m A && local A; A=$($g rev-parse HEAD)
  $g commit -q --allow-empty -m B; local B; B=$($g rev-parse HEAD)
  $g checkout -q --detach "$A"; $g commit -q --allow-empty -m C; local C; C=$($g rev-parse HEAD)
  local st=$tmp/state.json; echo '{"judged":{},"baseline":null}' > "$st"
  t "stage ahead of main = judge"      '[ "$(decide "$tmp/r" "$B" "$A" "$st")" = judge ]'
  t "stage == main = none"             '[ "$(decide "$tmp/r" "$A" "$A" "$st")" = none:equal ]'
  t "stage behind main = none"         '[ "$(decide "$tmp/r" "$A" "$B" "$st")" = none:in-main ]'
  t "diverged = notbased"              '[ "$(decide "$tmp/r" "$C" "$B" "$st")" = notbased ]'
  t "no main-stage = none"             '[ "$(decide "$tmp/r" "" "$A" "$st")" = none:no-main-stage ]'
  jq --arg s "$B" '.judged[$s] = {verdict: "FAIL", published: true}' "$st" > "$st.1" && mv "$st.1" "$st"
  t "already judged = none"            '[ "$(decide "$tmp/r" "$B" "$A" "$st")" = none:judged ]'
  jq --arg s "$B" '.judged[$s] = {verdict: "PASS", published: false}' "$st" > "$st.1" && mv "$st.1" "$st"
  t "unpublished pass = publish"       '[ "$(decide "$tmp/r" "$B" "$A" "$st")" = publish ]'
  jq --arg s "$B" '.judged[$s] = {verdict: "FAIL", published: false}' "$st" > "$st.1" && mv "$st.1" "$st"
  t "unposted fail = publish"          '[ "$(decide "$tmp/r" "$B" "$A" "$st")" = publish ]'
  local b='{"move_a/fixed":"pass","mine_b/fixed":"fail","tags/fixed":"pass","place_c/fixed":"pass"}'
  t "regression found"                 '[ "$(regressions "$b" "{\"move_a/fixed\":\"pass\",\"mine_b/fixed\":\"pass\",\"tags/fixed\":\"fail\",\"place_c/fixed\":\"pass\"}")" = tags/fixed ]'
  t "missing test is a regression"     '[ "$(regressions "$b" "{\"move_a/fixed\":\"pass\",\"tags/fixed\":\"pass\"}")" = place_c/fixed ]'
  t "fail -> no_result is no regression" '[ -z "$(regressions "$b" "{\"move_a/fixed\":\"pass\",\"mine_b/fixed\":\"no_result\",\"tags/fixed\":\"pass\",\"place_c/fixed\":\"pass\"}")" ]'
  t "disk below floor"                 '! disk_ok 59 60'
  t "disk at floor"                    'disk_ok 60 60'
  t "disk unreadable"                  '! disk_ok "" 60'
  t "free_gb gives a number"           '[[ $(free_gb "$tmp") =~ ^[0-9]+$ ]]'
  printf 'x\nVERDICT: OK\n\n' > "$tmp/v1"; printf 'VERDICT: OK\nVERDICT: FAIL gate\n' > "$tmp/v2"; printf 'VERDICT: OK extra\n' > "$tmp/v3"
  t "validate OK"                      'validate_ok "$tmp/v1"'
  t "validate FAIL"                    '! validate_ok "$tmp/v2" && ! validate_ok "$tmp/v3" && ! validate_ok "$tmp/none"'
  echo '{"metadata":{"vulnerabilities":{"low":2,"moderate":1,"high":1,"critical":0}}}' > "$tmp/a1"; echo '{"metadata":{"vulnerabilities":{"low":3}}}' > "$tmp/a2"; echo 'npm ERR! network' > "$tmp/a3"
  t "audit high counted"               '[ "$(audit_count "$tmp/a1")" = 1 ]'
  t "audit clean"                      '[ "$(audit_count "$tmp/a2")" = 0 ]'
  t "audit no report = error"          '! audit_count "$tmp/a3" >/dev/null'
  printf '%s\n' "{\"sha\":\"$A\",\"tests\":[{\"name\":\"move_a\",\"kind\":\"fixed\",\"verdict\":\"fail\"}]}" "{\"sha\":\"$B\",\"tests\":[{\"name\":\"move_a\",\"kind\":\"fixed\",\"verdict\":\"pass\"}]}" \
    "{\"sha\":\"$A\",\"tests\":[{\"name\":\"move_a\",\"kind\":\"fixed\",\"verdict\":\"pass\"},{\"name\":\"tags\",\"kind\":\"fixed\",\"verdict\":\"no_result\"}]}" > "$tmp/h.jsonl"
  t "verdicts of the newest run"       '[ "$(verdicts_of "$tmp/h.jsonl" "$A")" = "{\"move_a/fixed\":\"pass\",\"tags/fixed\":\"no_result\"}" ]'
  t "no run of a sha"                  '[ -z "$(verdicts_of "$tmp/h.jsonl" "$C")" ]'
  t "description cut to 140"           '[ "$(short "$(printf "%0200d" 0)" | wc -c)" = 140 ]'
  t "root paths validated"             'valid_root /mnt/data/x && ! valid_root "rel/x" && ! valid_root "/a/../b" && ! valid_root "/a b"'
  echo "gate selftest: $ok ok, $bad failed"; [ "$bad" = 0 ]
}

DRY=0
case ${1:-} in
  --selftest) selftest; exit;;
  --dry-run) DRY=1; main;;
  "") main;;
  *) sed -n 2,14p "$0"; exit 2;;
esac
