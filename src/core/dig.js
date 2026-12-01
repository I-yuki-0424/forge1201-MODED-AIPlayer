'use strict';
// Dig time in the Rust core (rust/aipcore/src/dig.rs). The per-state facts are the block's material and harvest-tool set as small indices (flag bits DIG_MAT0-3 and
// DIG_HAR0-3, 56..63; 15 = did not fit, then JS computes the call): assigned per registry by the contributor below, from the same prismarine Blocks the JS reads. The held
// tool becomes a row (its speed for every material index) and a mask (the harvest sets it satisfies), cached per tool.
const core = require('./index');
const T = require('./table');
const { BIT } = require('./flags');

const MAX = 15;
const stats = { calls: 0, fallbacks: 0 };
let buf = null;                                  // the input buffer in wasm memory, kept between calls: { p, cap (f64s) }
const regs = new WeakMap();
const of = (registry) => { let x = regs.get(registry); if (!x) { x = { mats: new Map(), sets: new Map(), tools: new Map() }; regs.set(registry, x); } return x; };
const bits = (v, base, set) => { for (let k = 0; k < 4; k++) if ((v >> k) & 1) set(base + k); };

function contributor(b, set, num, registry) {
    if (!registry) return;
    const x = of(registry), m = String(b.material);
    let mi = x.mats.get(m);
    if (mi === undefined) { mi = x.mats.size < MAX ? x.mats.size : MAX; if (mi < MAX) x.mats.set(m, mi); }
    const ht = b.harvestTools;
    const ids = ht ? Object.keys(ht).filter((k) => ht[k]).sort((p, q) => p - q) : null;
    const key = ids ? ids.join(',') : '*';
    let hs = x.sets.get(key);
    if (hs === undefined) { hs = x.sets.size < MAX ? { idx: x.sets.size, any: !ids, ids: new Set(ids || []) } : { idx: MAX }; if (hs.idx < MAX) x.sets.set(key, hs); }
    bits(mi, BIT.DIG_MAT0, set); bits(hs.idx, BIT.DIG_HAR0, set);
}
T.contribute(contributor);

/** The held tool's row and mask for a registry: speed per material index (the multiplier of the block's material for this tool, else 1) and the harvest-set mask. */
function tool(registry, id) {
    const x = of(registry), v = x.mats.size * 64 + x.sets.size, key = id === null ? -1 : id;
    let e = x.tools.get(key);
    if (e && e.v === v) return e;
    const speed = new Array(x.mats.size).fill(1);
    for (const [name, i] of x.mats) { const mult = registry.materials ? registry.materials[name] : null; if (id !== null && mult && mult[id]) speed[i] = mult[id]; }
    let mask = 0;
    for (const hs of x.sets.values()) if (hs.any || (id !== null && hs.ids.has(String(id)))) mask |= 1 << hs.idx;
    e = { v, speed, mask };
    x.tools.set(key, e);
    return e;
}

/**
 * destroy() of src/native/dig.js for a block of a known state id, with the player's numbers already read from their JS shapes:
 * q = { tool (item id | null), efficiency, haste, fatigue, scale (number | undefined), submerged (number | undefined), eyeInWater, aqua, onGround }.
 * Throws when Rust cannot answer (the caller runs the JS version).
 */
function destroy(registry, block, q) {
    const w = core.wasm();
    if (!w) throw new Error('dig: no wasm');
    const h = T.handle(registry), t = tool(registry, q.tool), sp = t.speed, n = 11 + sp.length;
    if (!buf || buf.cap < n) { if (buf) core.free(buf.p, buf.cap * 8); const cap = Math.max(64, n); buf = { p: w.alloc(cap * 8), cap }; }
    const a = new Float64Array(w.memory.buffer, buf.p, n);
    a[0] = t.mask; a[1] = q.efficiency; a[2] = q.haste; a[3] = q.fatigue;
    a[4] = q.scale === undefined ? 0 : 1; a[5] = q.scale === undefined ? 0 : q.scale;
    a[6] = q.submerged === undefined ? 0 : 1; a[7] = q.submerged === undefined ? 0 : q.submerged;
    a[8] = q.eyeInWater ? 1 : 0; a[9] = q.aqua ? 1 : 0; a[10] = q.onGround ? 1 : 0;
    for (let i = 0; i < sp.length; i++) a[11 + i] = sp[i];
    stats.calls++;
    core.call('dig_destroy', h, block.stateId, buf.p, n);
    const o = new Float64Array(w.memory.buffer, w.out_ptr(), 4);
    return { progress: o[0], ticks: o[1], correctTool: o[2] === 1, speed: o[3] };
}

module.exports = { destroy, stats, contributor };
