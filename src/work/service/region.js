'use strict';
// Reads of the world for callers that are not a bot (the T26 harness; docs/proposed/bot-rust/test-reads.md): `svc.blockAt(x, y, z)` and `svc.blocks(box)`, async on BOTH runtimes and answering
// in the same shape: the JS service reads the loaded chunks of its bots, the Rust host (`block_at`, `blocks`) those of its world store. A cell no bot has loaded is null, never air.
//
// `blocks` is the bulk form: a box as run-length coded palette indexes (x outer, z middle, y inner ascending; index -1 = not loaded), at most MAX_CELLS cells per call, so a long
// column or a chunk is one call. `readRegion(svc, box)` asks in as many calls as the box needs and gives a `Region` with a synchronous `at(x, y, z)` for the code that reads it.
// The palette holds block names; a waterlogged state is its own entry `name[waterlogged=true]` (the one property the tests read). Callers get block-like objects from `Region.at`.
const { Problem, COORD } = require('./common');

const MAX_CELLS = 131072, MAX_Y = 4096, DIMS = new Set(['overworld', 'nether', 'end']);
const WATERLOGGED = '[waterlogged=true]';

const bad = (m) => new Problem(m, 400);

/** The box {x0, x1, y0, y1, z0, z1} checked as the host checks it (integers in range, ordered, at most MAX_CELLS cells). */
function checkBox(b) {
    if (!b || typeof b !== 'object') throw bad('box: {x0, x1, y0, y1, z0, z1}');
    const out = {};
    for (const k of ['x0', 'x1', 'y0', 'y1', 'z0', 'z1']) {
        const lim = k[0] === 'y' ? MAX_Y : COORD;
        if (!Number.isInteger(b[k]) || Math.abs(b[k]) > lim) throw bad(`${k} must be an integer in -${lim}..${lim}`);
        out[k] = b[k];
    }
    if (out.x0 > out.x1 || out.y0 > out.y1 || out.z0 > out.z1) throw bad('the box: x0 <= x1, y0 <= y1, z0 <= z1');
    const n = (out.x1 - out.x0 + 1) * (out.y1 - out.y0 + 1) * (out.z1 - out.z0 + 1);
    if (n > MAX_CELLS) throw bad(`the box holds ${n} cells, at most ${MAX_CELLS} (ask in slabs: readRegion does)`);
    return out;
}
const checkDim = (d) => { if (d !== undefined && d !== null && !DIMS.has(d)) throw bad('dim: overworld, nether or end'); return d || null; };
/** Whose chunks answer: `{dim, bot}` -> `{dim, bot}` checked (bot: a bot name, only that bot's world; dim: only bots in that dimension; both absent: any bot). */
function checkScope(o = {}) {
    const bot = o.bot === undefined || o.bot === null ? null : o.bot;
    if (bot !== null && (typeof bot !== 'string' || !/^[A-Za-z0-9_]{3,16}$/.test(bot))) throw bad('bot: a bot name');
    return { dim: checkDim(o.dim), bot };
}
/** The wire form of a scope: only the keys that are set. */
const scopeArgs = (sc) => ({ ...(sc.dim ? { dim: sc.dim } : {}), ...(sc.bot ? { bot: sc.bot } : {}) });

/**
 * The `blocks` answer from `cellAt(x, y, z)` -> {key, name, ...} | null (the JS service: a bot's block; the object may be reused between calls). `key` (a state id) lets equal states share the work:
 * `wlOf(cell)` (default `!!cell.waterlogged`) is asked only the first time a state is met, so the costly property read is made once per state, not once per cell.
 */
function encodeBlocks(b, cellAt, wlOf = (c) => !!c.waterlogged) {
    const palette = [], byName = new Map(), byKey = new Map(), runs = [];
    let cur = null, len = 0;
    const flush = () => { if (len > 0) runs.push(cur, len); };
    for (let x = b.x0; x <= b.x1; x++) for (let z = b.z0; z <= b.z1; z++) for (let y = b.y0; y <= b.y1; y++) {
        const c = cellAt(x, y, z);
        let idx = -1;
        if (c) {
            const k = c.key;
            idx = k !== undefined ? byKey.get(k) : undefined;
            if (idx === undefined) {
                const text = wlOf(c) ? c.name + WATERLOGGED : c.name;
                idx = byName.get(text);
                if (idx === undefined) { idx = palette.length; palette.push(text); byName.set(text, idx); }
                if (k !== undefined) byKey.set(k, idx);
            }
        }
        if (idx === cur) len++; else { flush(); cur = idx; len = 1; }
    }
    flush();
    return { palette, runs };
}

/**
 * A fast reader of one JS bot's chunks (a column looked up once per run of cells, the state id read from it: 27 ns a cell where `bot.blockAt` builds a Block, 1.5 us): `sid(x, y, z)` -> the block
 * state id, -1 when the chunk is not loaded (`bot.blockAt` says null there, `world.getBlockStateId` says 0, so the column is asked). null when the bot has no usable world or registry:
 * the caller falls back to `blockAt`. The answers equal `blockAt`'s (tests/test_t26_reads_pure.js; the live cross-check, READS_CROSSCHECK=1).
 */
function fastWorld(bot) {
    const w = bot && bot.world, reg = bot && bot.registry;
    if (!w || typeof w.getColumnAt !== 'function' || !reg || !reg.blocksByStateId) return null;
    const { Vec3 } = require('vec3'), p = new Vec3(0, 0, 0), q = new Vec3(0, 0, 0);
    let cx = NaN, cz = NaN, col = null;
    return {
        reg,
        sid(x, y, z) {
            if ((x >> 4) !== cx || (z >> 4) !== cz) { cx = x >> 4; cz = z >> 4; p.x = x; p.y = y; p.z = z; col = w.getColumnAt(p) || null; }
            if (!col) return -1;
            q.x = x & 15; q.y = y; q.z = z & 15;
            return col.getBlockStateId(q);
        },
    };
}
const BLOCKS = new WeakMap();
/** Is the state waterlogged (prismarine-block's property read, by registry)? */
function waterloggedState(reg, sid) {
    let B = BLOCKS.get(reg); if (!B) { B = require('prismarine-block')(reg); BLOCKS.set(reg, B); }
    const b = B.fromStateId(sid, 0);
    return !!(b && b.getProperties && b.getProperties().waterlogged === true);
}

/** A block as the tests read it from a Region: name, boundingBox ('block' | 'empty', by name, as prismarine's registry says) and getProperties() (waterlogged only). */
class RegionBlock {
    constructor(text, boundingOf) {
        this.waterlogged = text.endsWith(WATERLOGGED);
        this.name = this.waterlogged ? text.slice(0, -WATERLOGGED.length) : text;
        this._bb = boundingOf;
    }
    get boundingBox() { return this._bb(this.name); }
    getProperties() { return this.waterlogged ? { waterlogged: true } : {}; }
}

let REG = null;
/** boundingBox by block name from prismarine-registry of MC_VERSION (built once; unknown names read as 'block'). */
function registryBounding() {
    return (name) => {
        if (!REG) REG = require('prismarine-registry')(process.env.MC_VERSION || '1.21.1');
        const b = REG.blocksByName[name];
        return b ? b.boundingBox : 'block';
    };
}

/** One answered slab: its box, the palette and the decoded cell indexes (Int16Array, same order as the runs). */
class Slab {
    constructor(box, reply, boundingOf) {
        this.box = box; this.ny = box.y1 - box.y0 + 1; this.nz = box.z1 - box.z0 + 1;
        const n = (box.x1 - box.x0 + 1) * this.nz * this.ny;
        this.palette = reply.palette.map((t) => new RegionBlock(String(t), boundingOf));
        this.cells = new Int16Array(n);
        let i = 0;
        const r = reply.runs;
        if (!Array.isArray(r) || r.length % 2) throw new Error('blocks: a bad run list');
        for (let k = 0; k < r.length; k += 2) {
            const idx = r[k], len = r[k + 1];
            if (!Number.isInteger(idx) || idx < -1 || idx >= this.palette.length || !Number.isInteger(len) || len < 1 || i + len > n) throw new Error('blocks: a bad run');
            this.cells.fill(idx, i, i + len); i += len;
        }
        if (i !== n) throw new Error(`blocks: ${i} cells for a box of ${n}`);
    }
    at(x, y, z) {
        const b = this.box, i = ((x - b.x0) * this.nz + (z - b.z0)) * this.ny + (y - b.y0), idx = this.cells[i];
        return idx < 0 ? null : this.palette[idx];
    }
}

/** A box read in slabs: `at(x, y, z)` -> a block or null (not loaded); outside the box it throws (a bug of the reader, not an unloaded cell). */
class Region {
    constructor(box, slabs, wx, wz) {
        this.box = box; this.slabs = slabs; this._wx = wx; this._wz = wz;
        this._nzs = Math.ceil((box.z1 - box.z0 + 1) / wz);
    }
    contains(x, y, z) { const b = this.box; return x >= b.x0 && x <= b.x1 && y >= b.y0 && y <= b.y1 && z >= b.z0 && z <= b.z1; }
    at(x, y, z) {
        if (!this.contains(x, y, z)) throw new RangeError(`(${x}, ${y}, ${z}) is outside the region read`);
        return this.slabs[Math.floor((x - this.box.x0) / this._wx) * this._nzs + Math.floor((z - this.box.z0) / this._wz)].at(x, y, z);
    }
    /** Is the cell loaded (some bot has the chunk)? */
    has(x, y, z) { return this.at(x, y, z) !== null; }
}

/** The widths of the slabs a box is asked in: whole columns, as many as fit MAX_CELLS. */
function slabWidths(b) {
    const ny = b.y1 - b.y0 + 1, nx = b.x1 - b.x0 + 1, nz = b.z1 - b.z0 + 1;
    const wz = Math.max(1, Math.min(nz, Math.floor(MAX_CELLS / ny))), wx = Math.max(1, Math.min(nx, Math.floor(MAX_CELLS / (ny * wz))));
    return { wx, wz };
}

/**
 * Read a box of the world through `svc.blocks` (any WorkService: JS or the Rust proxy) into a Region. `opts.dim`: only the worlds of bots in that dimension ('overworld' | 'nether' | 'end');
 * `opts.bot`: only that bot's own world (what its client holds, as `bot.blockAt` did); `opts.boundingOf(name)`: replaces the registry lookup of `boundingBox` (tests).
 */
async function readRegion(svc, box, opts = {}) {
    const b = {}; for (const k of ['x0', 'x1', 'y0', 'y1', 'z0', 'z1']) b[k] = box[k];
    if (b.x0 > b.x1 || b.y0 > b.y1 || b.z0 > b.z1) throw bad('the box: x0 <= x1, y0 <= y1, z0 <= z1');
    const sc = checkScope(opts), { wx, wz } = slabWidths(b), boundingOf = opts.boundingOf || registryBounding(), slabs = [];
    for (let x = b.x0; x <= b.x1; x += wx) for (let z = b.z0; z <= b.z1; z += wz) {
        const sb = { x0: x, x1: Math.min(b.x1, x + wx - 1), y0: b.y0, y1: b.y1, z0: z, z1: Math.min(b.z1, z + wz - 1) };
        slabs.push(new Slab(sb, await svc.blocks(sb, scopeArgs(sc)), boundingOf));
    }
    return new Region(b, slabs, wx, wz);
}

module.exports = { fastWorld, waterloggedState, MAX_CELLS, MAX_Y, DIMS, checkBox, checkDim, checkScope, scopeArgs, encodeBlocks, readRegion, Region, RegionBlock, Slab, slabWidths };
