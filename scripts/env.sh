# scripts/env.sh   sourced; the ONE place that names the roots (owner 2026-12-12: the Rust server, the simulated tests and the bots run from any
# checkout on a plain Linux / WSL box with cargo; nothing may assume this VPS). Sets and exports:
#   AIP_CHECKOUT  the checkout this file is in (AIP_REPO keeps its own meaning: the checkout or release the standing consoles mount)
#   AIP_DATA      the data root: sim/worlds/<seed>/ (cached worlds), corpus/, wg/oracle/, t26/out/ (results), simci/ (the CI's clone), tmp/ (build dirs);
#                 default ${XDG_DATA_HOME:-~/.local/share}/aip (tools/sim/src/paths.rs resolves the same root for the Rust tests)
#   AIP_NATIVE    1 = cargo of this host instead of the rust:1-bookworm container (default: 1 when cargo is on PATH; the VPS sets 0 in its env file:
#                 its binaries must run in the bookworm node image)
# Host settings come first from ${XDG_CONFIG_HOME:-~/.config}/aip/env when it exists (read by timers and jobs without a login shell too);
# the VPS has `: "${AIP_DATA:=/mnt/data/forgeaip-play}"` and `: "${AIP_NATIVE:=0}"` there.
AIP_CHECKOUT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
_aip_conf=${XDG_CONFIG_HOME:-$HOME/.config}/aip/env
# shellcheck disable=SC1090
[ -f "$_aip_conf" ] && . "$_aip_conf"
unset _aip_conf
AIP_DATA=${AIP_DATA:-${XDG_DATA_HOME:-$HOME/.local/share}/aip}
if [ -z "${AIP_NATIVE:-}" ]; then if command -v cargo >/dev/null 2>&1; then AIP_NATIVE=1; else AIP_NATIVE=0; fi; fi
export AIP_CHECKOUT AIP_DATA AIP_NATIVE
