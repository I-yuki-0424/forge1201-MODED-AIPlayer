#!/usr/bin/env bash
# scripts/sim/regions.sh N SEED [R_CHUNKS=16]   cache the PRISTINE region files of a seed for the simulator (TASK-20261130-085, docs/implemented/SIM-PARITY-v1.md).
# Starts test world N (use 8 or 9) on a NEW world of SEED, reads the world spawn, pregenerates every chunk within R_CHUNKS of the spawn chunk with no player
# (vanilla `forceload add` in blocks of at most 16 x 16 = 256 chunks, each waited for with `execute if loaded`, then `forceload remove all`), `save-off` + `save-all flush`,
# and copies world/region/ and level.dat out of the world volume to $SIM_WORLDS/<SEED>/ with a meta.json {seed, spawn, r, version, made}. Then the world is purged
# (KEEP=1 leaves it up; FLAT=1: a superflat world, for the plan's FLAT=1 lines). Overworld only. Never run it in 03:00-06:00 JST, never on a slot another session uses.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../t26/profile.sh"
N=${1:?world slot}; SEED=${2:?seed}; R=${3:-16}
[[ $SEED =~ ^-?[0-9]{1,20}$ && $R =~ ^[0-9]{1,3}$ ]] || { echo "bad SEED or R_CHUNKS" >&2; exit 2; }
tw_names "$N"
. "$TW_REPO/scripts/env.sh"; OUT=${SIM_WORLDS:-$AIP_DATA/sim/worlds}/$SEED
rc() { "$TW_REPO/scripts/t26/rcon.sh" "$N" "$@"; }

TW_CONSOLE=0 REPLAY=0 "$TW_REPO/scripts/t26/up.sh" "$N" --new --seed "$SEED" $([ "${FLAT:-0}" = 1 ] && echo --flat) >/dev/null     # no console, no replay mod: only the server
rc seed | grep -- "$SEED" >/dev/null || { echo "world $N did not get seed $SEED" >&2; exit 1; }
# the world spawn: Carpet's system_info (the dev script is loaded by up.sh); the output is " = [x, y, z] (5ms)"
read -r SX SY SZ < <(rc script run "system_info('world_spawn_point')" | grep -o -- '-\?[0-9]\+' | head -3 | paste -sd' ')
[ -n "${SZ:-}" ] || { echo "no world spawn from the server" >&2; exit 1; }
CX0=$(( (SX >> 4) - R )); CX1=$(( (SX >> 4) + R )); CZ0=$(( (SZ >> 4) - R )); CZ1=$(( (SZ >> 4) + R ))
echo "seed $SEED spawn $SX $SY $SZ: chunks x $CX0..$CX1, z $CZ0..$CZ1 ($(( (2*R+1)*(2*R+1) )) chunks)"

# blocks of 16 x 16 chunks: add, wait until the centre of every chunk of the block is loaded (checked inside the container: one rcon call per chunk), remove
for (( bx = CX0; bx <= CX1; bx += 16 )); do for (( bz = CZ0; bz <= CZ1; bz += 16 )); do
  ex=$(( bx + 15 < CX1 ? bx + 15 : CX1 )); ez=$(( bz + 15 < CZ1 ? bz + 15 : CZ1 ))
  rc forceload add $(( bx * 16 )) $(( bz * 16 )) $(( ex * 16 + 15 )) $(( ez * 16 + 15 )) | grep -i 'mark\|forced' >/dev/null || { echo "forceload refused for $bx $bz" >&2; exit 1; }
  for _ in $(seq 1 200); do      # up to ~15 min a block
    docker exec "$TW_SERVER" sh -c "for x in \$(seq $bx $ex); do for z in \$(seq $bz $ez); do rcon-cli -- execute if loaded \$((x*16+8)) 64 \$((z*16+8)) | grep -q 'Test passed' || exit 1; done; done" && break
    sleep 3
  done || true
  rc forceload remove all >/dev/null
done; done
rc forceload remove all >/dev/null
rc save-off >/dev/null; rc save-all flush >/dev/null; sleep 5

# copy the pristine files out of the volume (read-only mount; the files belong to the container's uid, the stream is re-extracted as ours)
mkdir -p "$OUT.tmp" && rm -rf "$OUT.tmp"/*
docker run --rm -v "$TW_VOL":/data:ro busybox tar -C /data/world -cf - region level.dat | tar -C "$OUT.tmp" -xf -
rm -rf "$OUT"/region "$OUT"/level.dat "$OUT"/meta.json; mkdir -p "$OUT"; mv "$OUT.tmp"/* "$OUT"/; rmdir "$OUT.tmp"
printf '{"seed": %s, "spawn": [%s, %s, %s], "r": %s, "version": "%s", "made": "%s"}\n' "$SEED" "$SX" "$SY" "$SZ" "$R" "$TW_MC" "$(date -u +%FT%TZ)" > "$OUT/meta.json"
[ "${KEEP:-0}" = 1 ] || "$TW_REPO/scripts/t26/down.sh" "$N" --purge >/dev/null
echo "cached $OUT: $(ls "$OUT/region" | wc -l) region files, $(du -sh "$OUT" | cut -f1)"
