'use strict';
// The world mirror (CORE-RUST-v1 section 5, rust/aipcore/src/mirror.rs): the bot's loaded chunk columns kept in Rust in prismarine-chunk's own 1.18+ format, so
// a planner reads a cell without a host call. attach(bot) pushes every loaded column, then follows the bot's world events (first in line: prependListener):
//   chunkColumnLoad    the whole column again (a new column, or prismarine's load() replaced its sections, e.g. map_chunk after update_light)
//   chunkColumnUnload  dropped (also every column on a dimension change)
//   blockUpdate        the cell's state as bot.world now holds it, applied in Rust with prismarine's own palette algorithm (single -> indirect ->
//                      wider bits -> direct), so the sections keep the same layout as in JS
// Those three events are the only paths by which mineflayer changes a column (blocks.js: setColumn, unloadColumn, setBlockStateId).
// A failure (a section format the mirror does not know, a trap, an error from Rust) detaches the mirror and counts it; ids already handed out keep working
// through host_state (core.hosts maps them to the bot's chunk store), and worldOf(bot) gives the host world from then on.
const core = require('./index');
const FB = require('../build/fastblock');

const BIT = 0x80000000;
const stats = { attached: 0, loads: 0, unloads: 0, sets: 0, failures: 0, lastError: null };
const M = new WeakMap();               // bot -> { h, wid, off } | { dead: true }

/** Encoded length of a column (Column::decode in mirror.rs), or -1 when a section is not in the 1.18+ palette format. */
function size(col) {
    if (!Array.isArray(col.sections) || typeof col.minY !== 'number') return -1;
    let n = 2;
    for (const s of col.sections) {
        if (!s) { n += 1; continue; }
        const d = s.data;
        if (!d) return -1;
        if (d.palette && d.data) n += 7 + d.palette.length + d.data.data.length;
        else if (d.data) n += 4 + d.data.data.length;
        else if ('value' in d) n += 6;
        else return -1;
    }
    return n;
}

/** Write a column into o (a Uint32Array of size(col)). */
function encode(col, o) {
    let i = 0;
    o[i++] = col.sections.length; o[i++] = col.minY >>> 0;
    for (const s of col.sections) {
        if (!s) { o[i++] = 0; continue; }
        const d = s.data;
        if (d.palette && d.data) {
            const b = d.data;
            o[i++] = 2; o[i++] = b.bitsPerValue; o[i++] = b.capacity; o[i++] = d.maxBits ?? 8; o[i++] = d.maxBitsPerBlock ?? 8;
            o[i++] = d.palette.length; for (const v of d.palette) o[i++] = v;
            o[i++] = b.data.length; o.set(b.data, i); i += b.data.length;
        } else if (d.data) {
            const b = d.data;
            o[i++] = 3; o[i++] = b.bitsPerValue; o[i++] = b.capacity; o[i++] = b.data.length; o.set(b.data, i); i += b.data.length;
        } else {
            o[i++] = 1; o[i++] = d.value ?? 0; o[i++] = d.bitsPerValue ?? 4; o[i++] = d.capacity ?? 4096; o[i++] = d.maxBits ?? 8; o[i++] = d.maxBitsPerBlock ?? 8;
        }
    }
    return i;
}

/** Push one column into mirror h (the encoding is written straight into wasm memory). */
function push(h, cx, cz, col) {
    const n = size(col);
    if (n < 0) throw new Error(`mirror: column ${cx},${cz} is not in the 1.18+ palette format`);
    const w = core.wasm(), bytes = n * 4, p = w.alloc(bytes);
    try {
        encode(col, new Uint32Array(w.memory.buffer, p, n));
        core.call('mirror_load', h, cx, cz, p, n);
    } finally { w.dealloc(p, bytes); }
    stats.loads++;
}

function fail(bot, m, e) {
    stats.failures++; stats.lastError = e && e.message;
    m.off();
    try { core.wasm().mirror_drop(m.h); } catch (_) { /* the mirror is unusable either way */ }
    M.set(bot, { dead: true, wid: m.wid });
}

/** The world id of bot's mirror (attached on first call), or 0 when it cannot be kept. */
function attach(bot) {
    const had = M.get(bot);
    if (had) return had.dead ? 0 : had.wid;
    if (!core.wasm()) return 0;
    // only a bot whose chunk store the mirror can follow: a prismarine-world (its columns) under an emitter of mineflayer's world events; a test bot with a
    // hand-made getColumnAt would mirror nothing and every read would say 'not loaded' (CORE_RUST=1 broke the physics and nav tests that way)
    if (!bot || typeof bot.prependListener !== 'function' || !bot.world || !bot.world.async || !bot.world.async.columns) return 0;
    const h = core.call('mirror_new'), wid = (h | BIT) >>> 0;
    core.hosts.set(wid, (x, y, z) => { const s = FB.stateId(bot, x, y, z); return s === undefined ? null : s; });
    const m = { h, wid };
    const guard = (f) => (...a) => { if (M.get(bot) !== m) return; try { f(...a); } catch (e) { fail(bot, m, e); } };
    const on = {
        chunkColumnLoad: guard((c) => {
            const cx = c.x >> 4, cz = c.z >> 4, col = bot.world.getColumn(cx, cz);
            if (col) push(h, cx, cz, col); else { core.call('mirror_unload', h, cx, cz); stats.unloads++; }
        }),
        chunkColumnUnload: guard((c) => { core.call('mirror_unload', h, c.x >> 4, c.z >> 4); stats.unloads++; }),
        blockUpdate: guard((old, neu) => {
            const p = neu && neu.position; if (!p) return;
            const s = FB.stateId(bot, p.x, p.y, p.z);
            if (typeof s === 'number') { core.call('mirror_set', h, p.x, p.y, p.z, s); stats.sets++; }
        }),
        end: () => detach(bot),
    };
    for (const [ev, f] of Object.entries(on)) bot.prependListener(ev, f);
    m.off = () => { for (const [ev, f] of Object.entries(on)) bot.removeListener(ev, f); };
    M.set(bot, m);
    stats.attached++;
    try {
        if (bot.world && bot.world.async) for (const [k, col] of Object.entries(bot.world.async.columns)) { const [cx, cz] = k.split(',').map(Number); push(h, cx, cz, col); }
    } catch (e) { fail(bot, m, e); return 0; }
    return wid;
}

/** Stop following the bot and free the mirror (on the bot's end). */
function detach(bot) {
    const m = M.get(bot); if (!m) return;
    M.delete(bot); core.hosts.delete(m.wid);
    if (m.dead) return;
    m.off();
    try { core.wasm().mirror_drop(m.h); } catch (_) { /* nothing left to free */ }
}

/** [columns, bytes] held by the bot's mirror, or null. */
function info(bot) {
    const m = M.get(bot); if (!m || m.dead) return null;
    core.call('mirror_info', m.h); const o = core.out(); return { columns: o[0], bytes: o[1] };
}

module.exports = { BIT, stats, attach, detach, info, size, encode, _handle: (bot) => { const m = M.get(bot); return m && !m.dead ? m.h : 0; } };
