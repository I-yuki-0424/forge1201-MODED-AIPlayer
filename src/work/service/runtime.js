'use strict';
// Which bot runtime serves the work service (docs/implemented/BOT-RUST-v1.md, the switch): ONE place decides, as src/core ACCEPTED and src/native ACCEPTED.
//   BOT_RUNTIME=rust | js     explicit, wins (the JS runtime stays the reference: the oracle of the parity tests and the way back)
//   BOT_RUNTIME unset/empty   rust where `<platform> <version>` is listed in runtime.json "rust" (Fabric 1.21.1: compared on the same seeds and found nearly the same
//                             or better), js everywhere else (Forge 1.20.1, 26.x)
//   any other value           js (skills / legacy are the LLM path's values: src/agent_manager.js)
// The shell side (scripts/bot/runtime.sh: the harness, the CI, the consoles) reads the same runtime.json, so every caller decides alike.
const path = require('path');

const RUST = new Set(require(path.join(__dirname, 'runtime.json')).rust);

/** 'rust' | 'js' for an environment (MC_PLATFORM / MC_VERSION read as src/transport/platform.js reads them). */
function runtime(env = process.env) {
    const v = String(env.BOT_RUNTIME || '').trim().toLowerCase();
    if (v === 'rust' || v === 'js') return v;
    if (v) return 'js';
    let plat = String(env.MC_PLATFORM || '').toLowerCase();
    if (plat !== 'forge' && plat !== 'fabric') plat = plat ? '' : env.MC_FORGE === '0' ? 'fabric' : (env.MC_VERSION || '1.20.1') === '1.20.1' ? 'forge' : 'fabric';
    const ver = plat === 'forge' ? '1.20.1' : env.MC_VERSION || '';
    return RUST.has(`${plat} ${ver}`) ? 'rust' : 'js';
}

module.exports = { runtime, RUST };
