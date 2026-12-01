'use strict';
// The per-state table of a registry for the Rust core (rust/aipcore/src/table.rs): every state id's flag bits, number columns and collision boxes, computed from
// the same prismarine Blocks the JS code reads (so a name rule lives once, in JS). Modules add their bits with contribute(fn): fn(block, set(bit), num(col, v), registry).
// A table is built once per registry and contributor set (about 27 000 states on 1.21.1) and uploaded; a later contributor rebuilds it.
const core = require('./index');
const { NUMS, common } = require('./flags');

const contributors = [common];
let version = 1;
const built = new WeakMap();          // registry -> { version, handle }

/** Add a module's flag computation (idempotent per function). */
function contribute(fn) { if (!contributors.includes(fn)) { contributors.push(fn); version++; } }

/** Rows of a registry: { ints: [lo, hi, box0, nbox] per state, nums, boxes } (exported for tests). */
function rows(registry, BlockCls) {
    const Block = BlockCls || require('prismarine-block')(registry);
    const n = registry.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId + 1), 0);
    const ints = new Uint32Array(n * 4), nums = new Float64Array(n * NUMS), boxes = [];
    for (let s = 0; s < n; s++) {
        let b; try { b = Block.fromStateId(s, 0); } catch (_) { b = null; }
        let lo = 0, hi = 0;
        const set = (bit) => { if (bit < 32) lo = (lo | (1 << bit)) >>> 0; else hi = (hi | (1 << (bit - 32))) >>> 0; };
        const num = (c, v) => { nums[s * NUMS + c] = v; };
        num(1, -1);
        if (b && b.name) {
            for (const f of contributors) f(b, set, num, registry);
            const sh = b.shapes || [];
            ints[s * 4 + 2] = boxes.length / 6; ints[s * 4 + 3] = sh.length;
            for (const q of sh) boxes.push(q[0], q[1], q[2], q[3], q[4], q[5]);
        }
        ints[s * 4] = lo; ints[s * 4 + 1] = hi;
    }
    return { ints, nums, boxes: Float64Array.from(boxes), n };
}

/** Upload rows; returns the table handle. */
function upload(r) {
    const a = core.u32in(r.ints), b = core.f64in(r.nums), c = core.f64in(r.boxes);
    try { return core.call('table_load', a[0], a[1], b[0], b[1], c[0], c[1]); } finally { core.free(a[0], a[2]); core.free(b[0], b[2]); core.free(c[0], c[2]); }
}

/** The handle of a registry's table (built and uploaded on first use, rebuilt when a contributor was added since). */
function handle(registry) {
    const t = built.get(registry);
    if (t && t.version === version) return t.handle;
    if (t) core.wasm().table_drop(t.handle);
    const h = upload(rows(registry));
    built.set(registry, { version, handle: h });
    return h;
}

module.exports = { contribute, rows, upload, handle };
