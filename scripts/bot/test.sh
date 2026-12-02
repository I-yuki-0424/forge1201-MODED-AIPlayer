#!/usr/bin/env bash
# Checks of rust/aipbot (docs/implemented/BOT-RUST-v1.md): fmt and clippy on the host, then cargo test in the rust container (the host has no C linker for
# native binaries). Target dirs are temporary on /mnt/data and deleted (the SSD); KEEP_TARGET=1 keeps /mnt/data/forgeaip-play/tmp/aipbot-target. Args go to cargo test.
# Mounts: rust/ and tools/sim (the simulator, a path dependency of host::sim) read-only at /w, the target dir; CORPUS (default /mnt/data/forgeaip-play/corpus) read-only at /corpus for the parity tests.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd); d=$root/rust/aipbot
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
(cd "$d" && cargo fmt --check && CARGO_TARGET_DIR="$t/host" cargo clippy --quiet --all-targets -- -D warnings)
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}; CV=(); [ -d "$C" ] && CV=(-v "$C":/corpus:ro)
# tests/host_sim.rs: a cached CI world and the captured 1.21.1 login (docs/proposed/bot-rust/sim.md), read-only, when present
SW=${SIM_WORLD:-/mnt/data/forgeaip-play/sim/worlds/1082013240725284109}; SC=${SIM_CAPTURE:-/mnt/data/forgeaip-play/t26/out/simrec/capture-1.21.1.jsonl}
[ -f "$SW/meta.json" ] && [ -f "$SC" ] && CV+=(-v "$SW":/simworld:ro -v "$SC":/simcap.jsonl:ro -e AIPBOT_SIM_WORLD=/simworld -e AIPBOT_SIM_CAPTURE=/simcap.jsonl)
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t "${CV[@]}" -w /w/rust/aipbot rust:1-bookworm cargo test --offline -q "$@"
