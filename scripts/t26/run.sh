#!/usr/bin/env bash
# scripts/t26/run.sh N script.js [NAME=value ...] [--flag ...]   run a harness script of scripts/t26/ against test world N of the current profile (the bots speak the profile's
# protocol; container live-<tag>-N-<pid>). NAME=value words become environment variables (NODE_ARGS=--cpu-prof... goes to node itself), --flags go to the script.
# REPO=/path runs another checkout (a worktree). Results: /mnt/data/forgeaip-play/t26/out (= /out in the container); server replays of the run: /mnt/data/forgeaip-play/t26/replays (= /replays, scripts/t26/replay.js; REPLAY=0 none).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
tw_names "${1:?world number}"; shift; SCRIPT=${1:?script}; shift
mkdir -p "$TW_HOME/out" "$TW_REPLAYS"
. "$TW_HOME/.env"; tw_bot_env
SELF=/home/coder/projects/forge1201-MODED-AIPlayer
ASSETS=(); [ -d /mnt/data/forgeaip/mc-assets ] && ASSETS=(-v /mnt/data/forgeaip/mc-assets:/mc-assets:ro)          # block textures for the stuck snapshots (src/debug/, TASK-20261127-084)
GIT_ENV=(); if g=$(git -C "${REPO:-$SELF}" log -1 --format='%H%n%s' 2>/dev/null); then GIT_ENV=(-e "RUN_SHA=$(sed -n 1p <<< "$g")" -e "RUN_SUBJECT=$(sed -n 2p <<< "$g" | cut -c1-200)"); fi          # the console names a run after the script and this commit (src/debug/names.js)
EXTRA=(); ARGS=(); for a in "$@"; do case "$a" in --*) ARGS+=("$a");; *=*) EXTRA+=(-e "$a");; *) ARGS+=("$a");; esac; done
# The bot runtime (docs/implemented/BOT-RUST-v1.md): BOT_RUNTIME=rust|js (environment or argument) wins, else scripts/bot/runtime.sh decides for the profile's version
# (rust on Fabric 1.21.1). rust: the bots run in the Rust host (rust/aipbot/bin/aipbot of the mounted checkout, built or rebuilt here when its sources changed:
# scripts/bot/ensure.sh), started by src/work/service/remote.js next to the test script in this container (unix socket in the service's data dir). The container
# always gets the decided value, so the script and remote.js agree.
RT=${BOT_RUNTIME:-}; for a in "$@"; do case "$a" in BOT_RUNTIME=*) RT=${a#BOT_RUNTIME=};; esac; done
RT=$(BOT_RUNTIME=$RT "$TW_REPO/scripts/bot/runtime.sh" fabric "$TW_BOT")
if [ "$RT" = rust ]; then
  if [ -x "${REPO:-$SELF}/scripts/bot/ensure.sh" ]; then "${REPO:-$SELF}/scripts/bot/ensure.sh" >&2 || { echo "BOT_RUNTIME=rust: rust/aipbot/bin/aipbot of ${REPO:-$SELF} did not build" >&2; exit 2; }
  else [ -x "${REPO:-$SELF}/rust/aipbot/bin/aipbot" ] || { echo "BOT_RUNTIME=rust: no ${REPO:-$SELF}/rust/aipbot/bin/aipbot (run scripts/bot/build.sh)" >&2; exit 2; }; fi
  EXTRA+=(-e BOT_RUNTIME=rust -e AIPBOT_BIN=/app/rust/aipbot/bin/aipbot)
else EXTRA+=(-e BOT_RUNTIME=js); fi
exec docker run --rm --name "live-$TW_TAG-$TW_N-$$" --network "$TW_NET" --memory "${MEM:-3g}" -v "${REPO:-$SELF}":/app:ro -v "$SELF/node_modules":/app/node_modules:ro -v "$TW_HOME/out":/out -v "$TW_REPLAYS":/replays "${ASSETS[@]}" -w /app \
  "${TW_ENV[@]}" "${GIT_ENV[@]}" "${EXTRA[@]}" \
  "$NODE_IMG" sh -c 'exec node $NODE_ARGS "$0" "$@"' "scripts/t26/$SCRIPT" "${ARGS[@]}"
