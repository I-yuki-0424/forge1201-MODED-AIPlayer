#!/usr/bin/env bash
# Rust builds and tests on the owner's PC (owner 2026-12-04: the VPS CPU is the bottleneck; 16 threads, WSL2 Ubuntu-24.04, root, rustup with
# 1.99.1 = the VPS gate's clippy and stable). The committed HEAD of this checkout (rust/, tools/sim, tests/golden_native, scripts/) goes to
# /root/aip/src/<name> in WSL; the target dir /root/aip/target/<name> stays between runs. Fixtures (corpus, cached CI world, 1.21.1 capture)
# are copied once with `fixtures` and read from /root/aip/fx.
#   scripts/pc/rust.sh fixtures                    copy /mnt/data/forgeaip-play/{corpus,sim/worlds/<CI seed>,t26/out/simrec/capture-1.21.1.jsonl}
#   scripts/pc/rust.sh wgfx                        copy the world generation oracle /mnt/data/forgeaip-play/wg/oracle (again after adding data)
#   scripts/pc/rust.sh test [cargo test args]      fmt, clippy -D warnings (1.99.1), cargo test of rust/aipbot (= scripts/bot/test.sh), then tools/sim
#   scripts/pc/rust.sh run 'bash commands'         anything, in /root/aip/src/<name>, cargo on PATH
# By default only the committed HEAD is sent; DIRTY=1 sends the working tree (tracked + untracked, not ignored). NAME (default: the branch)
# keeps parallel sessions apart.
set -euo pipefail
HOST=${FORGEAIP_PC:-sigure@100.120.92.113}; KEY=${FORGEAIP_PC_KEY:-$HOME/.ssh/vps-to-pc}
pc() { ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -o ConnectTimeout=15 -i "$KEY" "$HOST" 'wsl.exe -d Ubuntu-24.04 -- bash -s' | tr -d '\r'; }
root=$(git rev-parse --show-toplevel); name=${NAME:-$(git -C "$root" rev-parse --abbrev-ref HEAD | tr -c 'A-Za-z0-9._\n-' _)}
FX=/mnt/data/forgeaip-play; SEED=1082013240725284109
env_lines() {
  printf '%s\n' '. ~/.cargo/env; set -eo pipefail' "export CARGO_TARGET_DIR=/root/aip/target/$name AIPBOT_CORPUS=/root/aip/fx/corpus" \
    "export AIPBOT_SIM_WORLD=/root/aip/fx/sim/worlds/$SEED AIPBOT_SIM_CAPTURE=/root/aip/fx/t26/out/simrec/capture-1.21.1.jsonl" \
    "export SIM_WG_ORACLE=/root/aip/fx/wg/oracle" \
    "mkdir -p /root/aip/target/$name && touch /root/aip/target/$name/.used" \
    "for d in /root/aip/target/*/; do d=\${d%/}; case \${d##*/} in main-*|tmp) continue;; esac; f=\$d/.used; [ -e \$f ] || f=\$d; [ -n \"\$(find \$f -maxdepth 0 -mmin +2880)\" ] && rm -rf \$d; done; true" \
    "cd /root/aip/src/$name"
}
sync() {
  # stdin of wsl.exe carries the tar (binary-safe over the Windows OpenSSH), then the script runs in a second call
  if [ "${DIRTY:-0}" = 1 ]; then (cd "$root" && git ls-files -z -co --exclude-standard -- rust tools/sim tests/golden_native scripts | tar --null -T - -cf -)
  else git -C "$root" archive --format=tar HEAD rust tools/sim tests/golden_native scripts; fi |
    ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -i "$KEY" "$HOST" "wsl.exe -d Ubuntu-24.04 -- bash -c \"rm -rf /root/aip/src/$name && mkdir -p /root/aip/src/$name && tar xf - -C /root/aip/src/$name\""
}
case ${1:-} in
  fixtures) (cd "$FX" && tar cf - corpus "sim/worlds/$SEED" t26/out/simrec/capture-1.21.1.jsonl) |
              ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -i "$KEY" "$HOST" 'wsl.exe -d Ubuntu-24.04 -- bash -c "mkdir -p /root/aip/fx && tar xf - -C /root/aip/fx"' ;;
  wgfx) (cd "$FX" && tar cf - wg/oracle) |
          ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -i "$KEY" "$HOST" 'wsl.exe -d Ubuntu-24.04 -- bash -c "rm -rf /root/aip/fx/wg/oracle && mkdir -p /root/aip/fx && tar xf - -C /root/aip/fx"' ;;
  test) shift; sync; { env_lines; printf '%s\n' 'cd rust/aipbot && cargo +1.99.1 fmt --check && cargo +1.99.1 clippy -q --all-targets -- -D warnings' \
          "cargo +1.99.1 test -q $*" 'cd ../../tools/sim && cargo +1.99.1 test --release -q'; } | pc ;;
  run) shift; sync; { env_lines; printf '%s\n' "$*"; } | pc ;;
  *) sed -n 2,10p "$0"; exit 2 ;;
esac
