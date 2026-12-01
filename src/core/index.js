'use strict';
// The bot's Rust core in this process (TASK-20261201-086, docs/proposed/CORE-RUST-v1.md): rust/aipcore built to wasm32 (scripts/core/build.sh),
// loaded once, synchronously, on first use. No IPC, no per-platform binary, no build step on the consoles (the .wasm is in git with its source stamp).
//
//   enabled(part, bot)   is the Rust version of a part on? CORE_RUST_<PART>=1/0, else CORE_RUST=1/0, else ACCEPTED (none yet), and only when the wasm loaded
//   wasm()               the instance's exports, or null (missing file, ABI mismatch, a trap at load: the JS implementation is used)
//   table(registry)      the per-state table handle of a registry (src/core/table.js)
//   world(stateAt)       a world id for host_state: stateAt(x, y, z) -> state id | null; worldOf(bot) for a mineflayer bot: its mirror in Rust when
//                        enabled('mirror', bot) (mirrorOf, src/core/mirror.js: no host call per cell), else its chunk store (hostWorldOf, fastblock.js)
//   rules(fns)           a callback context for host_rule: fns[kind](x, y, z) -> number (booleans as 0/1); release(ctx) when the search is done
//   f64in / u32in / i32in(array) -> [ptr, n]; free(ptr, bytes); out() -> Float64Array copy of the out buffer; call(name, ...args) -> status (throws on < 0)
//
// A trap inside Rust (a bug: panic = abort) throws a JS RuntimeError; callers catch it, count it (stats.traps) and fall back to JS for that call.
const fs = require('fs');
const path = require('path');

const ABI = 1;
const FILE = path.join(__dirname, 'aipcore.wasm');
const PARTS = ['crew', 'walk', 'nav', 'route', 'stack', 'physics', 'menu', 'dig', 'mirror'];
// `<platform> <version>` where a part was compared with its JS original live and found not worse (CORE-RUST-v1 section 6, 2026-12-01: simulated CI
// 9 tests same verdicts, 8-bot iron farm same work at 3.6x less wall time). menu and dig are left out: exact, but slower than JS (marshalling per call).
const FABRIC = new Set(['fabric 1.21.1']);
const ACCEPTED = { crew: FABRIC, walk: FABRIC, nav: FABRIC, route: FABRIC, stack: FABRIC, physics: FABRIC, mirror: FABRIC };

const stats = { loaded: false, loadError: null, traps: 0, calls: 0, hostReads: 0, rules: 0 };
let inst = null, tried = false;
const worlds = [null], ctxs = [null];
const hosts = new Map();           // mirror world id (high bit) -> the bot's stateAt: host_state's answer when the mirror is gone (src/core/mirror.js)

function load() {
    tried = true;
    try {
        const mod = new WebAssembly.Module(fs.readFileSync(FILE));
        const env = {
            host_state: (wid, x, y, z) => { stats.hostReads++; const f = wid < 0 ? hosts.get(wid >>> 0) : worlds[wid]; const s = f ? f(x, y, z) : null; return s === null || s === undefined ? -1 : s; },
            host_rule: (ctx, kind, x, y, z) => { stats.rules++; const c = ctxs[ctx]; const f = c && c[kind]; if (!f) return 0; const v = f(x, y, z); return typeof v === 'boolean' ? (v ? 1 : 0) : (v === undefined || v === null ? 0 : v); },
            host_now: () => Date.now(),
        };
        const i = new WebAssembly.Instance(mod, { env });
        if (i.exports.abi_version() !== ABI) throw new Error(`aipcore ABI ${i.exports.abi_version()}, loader ${ABI}`);
        inst = i; stats.loaded = true;
    } catch (e) { inst = null; stats.loadError = e.message; }
    return inst;
}

// CORE_REPORT=1: one line at exit, so an A/B run shows that Rust ran (a missing wasm falls back to JS silently)
if (process.env.CORE_REPORT === '1') process.on('exit', () => console.log(`[core] ${JSON.stringify(stats)} parts ${PARTS.filter((p) => { try { return enabled(p, null); } catch (_) { return false; } }).join(',') || 'none'}`));

function wasm() { if (!inst && !tried) load(); return inst ? inst.exports : null; }

function platformVersion(bot) {
    try { return `${require('../transport/platform').platform()} ${bot && bot.version}`; } catch (_) { return `? ${bot && bot.version}`; }
}

/** Is the Rust version of `part` on (for this bot)? */
function enabled(part, bot) {
    if (!PARTS.includes(part)) throw new Error(`core: unknown part ${part}`);
    const one = process.env[`CORE_RUST_${part.toUpperCase()}`], all = process.env.CORE_RUST;
    const want = one === '1' ? true : one === '0' ? false : all === '1' ? true : all === '0' ? false : !!(ACCEPTED[part] && ACCEPTED[part].has(platformVersion(bot)));
    return want && !!wasm();
}

// (every helper loads the wasm first: a caller may start with table() or f64in(); NATIVE physics did and crashed on a null instance)
function mem() { if (!wasm()) throw new Error(`core: wasm not loaded (${stats.loadError})`); return inst.exports.memory.buffer; }
function put(Type, arr) {
    mem();
    const n = arr.length, bytes = n * Type.BYTES_PER_ELEMENT, p = inst.exports.alloc(bytes);
    new Type(mem(), p, n).set(arr);
    return [p, n, bytes];
}
const f64in = (a) => put(Float64Array, a), u32in = (a) => put(Uint32Array, a), i32in = (a) => put(Int32Array, a);
function free(p, bytes) { inst.exports.dealloc(p, bytes); }
function out() { const e = inst.exports; return new Float64Array(mem(), e.out_ptr(), e.out_len()).slice(); }
function errText() { const e = inst.exports; return Buffer.from(new Uint8Array(mem(), e.err_ptr(), e.err_len())).toString('utf8'); }

/** Call an export; a status < 0 throws with Rust's error text. */
function call(name, ...args) {
    const w = wasm(); if (!w) throw new Error('core: wasm not loaded');
    stats.calls++;
    let r;
    try { r = w[name](...args); } catch (e) { stats.traps++; throw e; }
    if (typeof r === 'number' && r < 0) throw new Error(`core ${name}: ${errText()} (${r})`);
    return r;
}

function slot(list, v) { const i = list.indexOf(null, 1); if (i > 0) { list[i] = v; return i; } list.push(v); return list.length - 1; }

/** A world id over stateAt(x, y, z) -> id | null. Release with dropWorld. */
function world(stateAt) { return slot(worlds, stateAt); }
function dropWorld(wid) { if (wid > 0) worlds[wid] = null; }
/** The world id of a mineflayer bot's chunk store (kept for the bot's life). */
const BOTW = new WeakMap();
function worldOf(bot) {
    if (enabled('mirror', bot)) { const m = mirrorOf(bot); if (m) return m; }
    return hostWorldOf(bot);
}
function hostWorldOf(bot) {
    let w = BOTW.get(bot);
    if (!w) { const FB = require('../build/fastblock'); w = world((x, y, z) => { const s = FB.stateId(bot, x, y, z); return s === undefined ? null : s; }); BOTW.set(bot, w); }
    return w;
}

/** The world id of the bot's mirror in Rust (src/core/mirror.js, attached on first use), or 0 when it cannot be kept (then use hostWorldOf). */
function mirrorOf(bot) { return require('./mirror').attach(bot); }

/** A callback context: fns indexed by the module's rule kinds. */
function rules(fns) { return slot(ctxs, fns); }
function release(ctx) { if (ctx > 0) ctxs[ctx] = null; }

let T = null;          // src/core/table.js, required once (it requires this module)
function table(registry) { if (!wasm()) throw new Error(`core: wasm not loaded (${stats.loadError})`); return (T || (T = require('./table'))).handle(registry); }

module.exports = { ABI, PARTS, ACCEPTED, stats, enabled, wasm, call, f64in, u32in, i32in, free, out, world, dropWorld, worldOf, hostWorldOf, mirrorOf, hosts, rules, release, table, _reset: () => { inst = null; tried = false; } };
