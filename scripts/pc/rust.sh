#!/usr/bin/env bash
# Rust builds and tests, on this VPS by default (owner 2026-12-07: the PC is needed for the owner's own work; the VPS has 12 cores / 62 GB
# now; runs in a rust:1-bookworm container (the host has no C linker) at nice 10 with RUST_JOBS (default 6) compile jobs and test threads) or, with RUST_ON=pc, on the owner's PC (16 threads, WSL2
# Ubuntu-24.04, root, rustup with 1.99.1 = the gate's clippy and stable). On the VPS the tree goes to /mnt/data/forgeaip-play/aip/src/<name>,
# the target to /mnt/data/forgeaip-play/aip/target/<name>, the fixtures are read in place (no `fixtures` / `wgfx` copy needed). The committed HEAD of this checkout (rust/, tools/sim, tests/golden_native, scripts/) goes to
# /root/aip/src/<name> in WSL; the target dir /root/aip/target/<name> stays between runs. Fixtures (corpus, cached CI world, 1.21.1 capture)
# are copied once with `fixtures` and read from /root/aip/fx.
#   scripts/pc/rust.sh fixtures                    copy /mnt/data/forgeaip-play/{corpus,sim/worlds/<CI seed>,t26/out/simrec/capture-1.21.1.jsonl}
#   scripts/pc/rust.sh wgfx                        copy the world generation oracle /mnt/data/forgeaip-play/wg/oracle (again after adding data)
#   scripts/pc/rust.sh test [cargo test args]      fmt, clippy -D warnings (1.99.1), cargo test of rust/aipbot (= scripts/bot/test.sh), then tools/sim
#   scripts/pc/rust.sh run 'bash commands'         anything, in /root/aip/src/<name>, cargo on PATH
# By default only the committed HEAD is sent; DIRTY=1 sends the working tree (tracked + untracked, not ignored). NAME (default: the branch)
# keeps parallel sessions apart.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"   # AIP_DATA (the VPS: /mnt/data/forgeaip-play)
HOST=${FORGEAIP_PC:-sigure@100.120.92.113}; KEY=${FORGEAIP_PC_KEY:-$HOME/.ssh/vps-to-pc}
ON=${RUST_ON:-vps}; [[ $ON =~ ^(vps|pc)$ ]] || { echo "RUST_ON=vps|pc" >&2; exit 2; }
J=${RUST_JOBS:-6}; [[ $J =~ ^[0-9]{1,2}$ ]] || { echo "bad RUST_JOBS" >&2; exit 2; }
if [ "$ON" = vps ]; then A=$AIP_DATA/aip; FXD=$AIP_DATA; else A=/root/aip; FXD=/root/aip/fx; fi
# vps: in the rust:1-bookworm image (the host has no C linker), the host's rustup toolchains mounted, no network, RUST_JOBS cpus, 24 GB
vps() { local c=aip-rust-$name-$$; trap "docker kill $c >/dev/null 2>&1; exit 143" INT TERM HUP
  docker run --rm -i --init --name "$c" --network none --cpus "$J" --memory 24g -e HOME=/root -e RUSTUP_HOME=/root/.rustup -e CARGO_HOME=/root/.cargo -v "$HOME/.cargo":/root/.cargo -v "$HOME/.rustup":/root/.rustup \
    -v "$AIP_DATA":"$AIP_DATA" rust:1-bookworm nice -n 10 bash -s; }
pc() { [ "$ON" = vps ] && { vps; return; }; ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -o ConnectTimeout=15 -i "$KEY" "$HOST" 'wsl.exe -d Ubuntu-24.04 -- bash -s' | tr -d '\r'; }
root=$(git rev-parse --show-toplevel); name=${NAME:-$(git -C "$root" rev-parse --abbrev-ref HEAD | tr -c 'A-Za-z0-9._\n-' _)}
FX=$AIP_DATA; SEED=1082013240725284109
env_lines() {
  printf '%s\n' '. ~/.cargo/env; set -eo pipefail' "export CARGO_TARGET_DIR=$A/target/$name AIP_DATA=$FXD AIPBOT_CORPUS=$FXD/corpus" \
    "export AIPBOT_SIM_WORLD=$FXD/sim/worlds/$SEED AIPBOT_SIM_CAPTURE=$FXD/t26/out/simrec/capture-1.21.1.jsonl" \
    "export SIM_WG_ORACLE=$FXD/wg/oracle" \
    "$([ "$ON" = vps ] && echo "export CARGO_BUILD_JOBS=$J RUST_TEST_THREADS=$J")" \
    "mkdir -p $A/target/$name && touch $A/target/$name/.used" \
    "for d in $A/target/*/; do d=\${d%/}; case \${d##*/} in main-*|tmp) continue;; esac; f=\$d/.used; [ -e \$f ] || f=\$d; [ -n \"\$(find \$f -maxdepth 0 -mmin +2880)\" ] && rm -rf \$d; done; true" \
    "cd $A/src/$name"
}
sync() {
  # stdin of wsl.exe carries the tar (binary-safe over the Windows OpenSSH), then the script runs in a second call
  if [ "${DIRTY:-0}" = 1 ]; then (cd "$root" && git ls-files -z -co --exclude-standard -- rust tools/sim tests/golden_native scripts | tar --null -T - -cf -)
  else git -C "$root" archive --format=tar HEAD rust tools/sim tests/golden_native scripts; fi |
    if [ "$ON" = vps ]; then bash -c "rm -rf $A/src/$name && mkdir -p $A/src/$name && tar xf - -C $A/src/$name"; else ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -i "$KEY" "$HOST" "wsl.exe -d Ubuntu-24.04 -- bash -c \"rm -rf /root/aip/src/$name && mkdir -p /root/aip/src/$name && tar xf - -C /root/aip/src/$name\""; fi
}
case ${1:-} in
  fixtures) [ "$ON" = vps ] && exit 0; (cd "$FX" && tar cf - corpus "sim/worlds/$SEED" t26/out/simrec/capture-1.21.1.jsonl) |
              ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -i "$KEY" "$HOST" 'wsl.exe -d Ubuntu-24.04 -- bash -c "mkdir -p /root/aip/fx && tar xf - -C /root/aip/fx"' ;;
  wgfx) [ "$ON" = vps ] && exit 0; (cd "$FX" && tar cf - wg/oracle) |
          ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -i "$KEY" "$HOST" 'wsl.exe -d Ubuntu-24.04 -- bash -c "rm -rf /root/aip/fx/wg/oracle && mkdir -p /root/aip/fx && tar xf - -C /root/aip/fx"' ;;
  test) shift; sync; { env_lines; printf '%s\n' 'cd rust/aipbot && cargo +1.99.1 fmt --check && cargo +1.99.1 clippy -q --all-targets -- -D warnings' \
          "cargo +1.99.1 test -q $*" 'cd ../../tools/sim && cargo +1.99.1 test --release -q'; } | pc ;;
  run) shift; sync; { env_lines; printf '%s\n' "$*"; } | pc ;;
  *) sed -n 2,10p "$0"; exit 2 ;;
esac
