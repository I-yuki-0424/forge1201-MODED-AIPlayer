'use strict';
// How the T26 tests read the world (docs/proposed/bot-rust/test-reads.md; TASK-20261201-087, BOT-RUST-v1 section 8). Test code.
// A test never reads the world through the bot object (`bot.blockAt`, `bot.on('blockUpdate')`): under BOT_RUNTIME=rust the bots live in a Rust host and the proxy mirrors positions, health and
// the pack, not the world. Three kinds of read, three ways:
//   GRADING (does the result stand?)     -> the SERVER, over RCON (`execute if block`, `execute if blocks`, `data get`): the T26 standard, unchanged. Nothing here.
//   CHOOSING / SETUP (where to start, is the chunk there yet) -> `await svc.blockAt(x, y, z)`, `await svc.blocks(box)` / `region()` / `reader()` below: the work service answers
//                                         from its bots' loaded chunks on both runtimes (src/work/service/region.js), null when no bot has the chunk.
//   DIAGNOSTICS (the temporary-block scans, what a wrong cell holds) -> the same service reads; they are reported in the trial's detail and never decide the verdict, except mine_b's
//                                         "unloaded" count of its scan area (a scan that could not see its area is no clean scan): that is the service's count, as it was the bot's.
const { readRegion } = require('../../src/work/service/region');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Is this service the Rust proxy (BOT_RUNTIME=rust)? */
const isRust = (svc) => svc && svc.runtime === 'rust';

/** A box of the world as a Region (`at(x, y, z)` -> a block with name, boundingBox, getProperties() | null when no bot has the chunk). `o.dim`: only bots of that dimension. */
const region = (svc, box, o = {}) => readRegion(svc, box, o);

/**
 * tempblocks.scanBox over a Region: the cells of `box` holding one of `names` (default: the operator's temporary blocks), without those in the Set `before` ('x,y,z');
 * `unloaded` counts the cells no bot had. Same cell order and the same answer as scanBox read through a bot.
 */
function scanTemps(reg, box, names = null, before = null) {
    const want = new Set(names || require('../../src/work/bot/tempblocks').only()), cells = []; let unloaded = 0;
    if (!want.size) return { cells, unloaded };
    for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.y0; y <= box.y1; y++) {
        const b = reg.at(x, y, z);
        if (!b) { unloaded++; continue; }
        if (want.has(b.name) && !(before && before.has(`${x},${y},${z}`))) cells.push({ x, y, z, name: b.name });
    }
    return { cells, unloaded };
}

/**
 * Cell by cell reads for a search that cannot know its cells in advance (a site draw, a cave flood): `at(x, y, z)` -> name | null, async, answered from whole columns
 * (y0..y1) that are read once and kept until `fresh()` (call it after anything that lets chunks load: a sleep, a teleport). One service call per column, not per cell.
 */
function reader(svc, { dim = null, bot = null, y0 = -64, y1 = 319 } = {}) {
    const cols = new Map();
    const col = (x, z) => { const k = `${x},${z}`; let p = cols.get(k); if (!p) { p = readRegion(svc, { x0: x, x1: x, y0, y1, z0: z, z1: z }, { dim, bot }); cols.set(k, p); } return p; };
    return {
        async block(x, y, z) { if (y < y0 || y > y1) return null; return (await col(x, z)).at(x, y, z); },
        async at(x, y, z) { const b = await this.block(x, y, z); return b ? b.name : null; },
        fresh() { cols.clear(); },
        get columns() { return cols.size; },
    };
}

/**
 * Where the bots PLACED a block of one of `kinds`, found by polling (replaces `bot.on('blockUpdate')`, which a Rust bot does not have): every `every` ms the cells around each bot
 * (+-r across, `down` below to `up` above its feet) are read; a cell seen as another block before and as a kind now was placed. A cell first seen as a kind is wild (natural pumpkins).
 * Memory per bot: one 4 KiB section per 16^3 cells ever read, kept as 0 unseen / 1 other / 2 kind. Latency: a placement is found within `every` ms + one read; call `await w.flush()`
 * before reading `placed`. Placed and taken away between two polls is not seen (it is gone: the end scan would not count it either). `o.listener`: JS runtime only, also
 * records the bot's own block updates in `legacy`, so a run can show both agree (`compare()`).
 */
function watchTemps(svc, names, kinds, { every = 600, r = 9, down = 3, up = 4, listener = false } = {}) {
    const placed = new Set(), legacy = new Set(), seen = new Map(), stats = { polls: 0, errors: 0, cells: 0, ms: 0 };
    let stopped = false;
    const mark = (x, y, z, isKind) => {
        const k = `${x >> 4},${y >> 4},${z >> 4}`; let s = seen.get(k); if (!s) { s = new Uint8Array(4096); seen.set(k, s); }
        const i = ((x & 15) << 8) | ((y & 15) << 4) | (z & 15), prev = s[i];
        if (prev === 1 && isKind) placed.add(`${x},${y},${z}`);
        s[i] = isKind ? 2 : 1;
    };
    // (a cell placed, taken away and placed again is a placement each time; the set only grows, as the listener's did)
    async function poll(n) {
        const rec = svc.bots.get(n), e = rec && rec.bot && rec.bot.entity;
        if (!e || !e.position) return;
        const t0 = Date.now(), p = e.position, fx = Math.floor(p.x), fy = Math.floor(p.y), fz = Math.floor(p.z);
        const box = { x0: fx - r, x1: fx + r, y0: fy - down, y1: fy + up, z0: fz - r, z1: fz + r };
        const reg = await readRegion(svc, box, { bot: n });
        for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.y0; y <= box.y1; y++) {
            const b = reg.at(x, y, z); if (!b) continue;
            mark(x, y, z, kinds.has(b.name)); stats.cells++;
        }
        stats.polls++; stats.ms += Date.now() - t0;
    }
    if (listener && !isRust(svc)) {
        for (const n of names) { const b = svc.bots.get(n) && svc.bots.get(n).bot; if (b && b.on) b.on('blockUpdate', (o, nb) => { if (nb && nb.position && kinds.has(nb.name) && (!o || o.name !== nb.name)) legacy.add(`${nb.position.x},${nb.position.y},${nb.position.z}`); }); }
    }
    let running = null;
    const loop = (async () => {
        while (!stopped) {
            const t0 = Date.now();
            running = Promise.all(names.map((n) => poll(n).catch(() => { stats.errors++; })));
            await running; running = null;
            await sleep(Math.max(0, every - (Date.now() - t0)));
        }
    })();
    return {
        placed, legacy, stats,
        /** One more poll of every bot now (after the run, before the placed set is read). */
        async flush() { if (running) await running; await Promise.all(names.map((n) => poll(n).catch(() => { stats.errors++; }))); },
        async stop() { stopped = true; await loop; },
        /** The two sets side by side (listener runs only): what each found that the other did not (the listener sees cells of chunks the poll never read, far from the bot). */
        compare(within) {
            const inside = (k) => !within || within(k), a = [...placed].filter(inside), b = [...legacy].filter(inside);
            return { polled: a.length, listener: b.length, onlyPolled: a.filter((k) => !legacy.has(k)), onlyListener: b.filter((k) => !placed.has(k)) };
        },
    };
}

/** The world spawn the bot's client was told (spawn_position; the owner's definition of "the world spawn's chunk"). Not mirrored by the Rust proxy yet: loud, never a silent other box. */
function spawnPoint(svc, name) {
    const b = svc.bots.get(name) && svc.bots.get(name).bot, sp = b && b.spawnPoint;
    if (sp) return { x: sp.x, y: sp.y, z: sp.z };
    if (isRust(svc)) throw new Error('bot.spawnPoint is not mirrored by the Rust proxy yet (docs/proposed/bot-rust/test-reads.md, open issue 1): the test would pick another chunk than the JS runs of the same seed');
    return null;
}


/**
 * READS_CROSSCHECK=1, JS runtime only: every cell of `box` through the work service (a Region of that bot's world) against the bot's own `blockAt`, the code the tests used before: name,
 * waterlogged flag and boundingBox must agree, a cell one has and the other has not is a difference. Read at a quiet moment (the world changes between the two reads otherwise).
 * Returns null when it cannot run (Rust proxy, no bot), else {cells, differ, unloaded, first: [up to 5 differences]}.
 */
async function crossCheckBox(svc, botName, box, label = 'box') {
    const rec = svc.bots.get(botName), bot = rec && rec.bot;
    if (isRust(svc) || !bot || typeof bot.blockAt !== 'function') return null;
    const { Vec3 } = require('vec3'), v = new Vec3(0, 0, 0), reg = await readRegion(svc, box, { bot: botName });
    const out = { label, cells: 0, differ: 0, unloaded: 0, first: [] };
    for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.y0; y <= box.y1; y++) {
        v.x = x; v.y = y; v.z = z; const b = bot.blockAt(v, false), r = reg.at(x, y, z);
        out.cells++; if (!b && !r) { out.unloaded++; continue; }
        const same = !!b && !!r && b.name === r.name && (!!(b.getProperties && b.getProperties().waterlogged === true)) === (r.getProperties().waterlogged === true) && b.boundingBox === r.boundingBox;
        if (!same) { out.differ++; if (out.first.length < 5) out.first.push({ at: [x, y, z], bot: b && b.name, service: r && r.name }); }
    }
    console.log(`[reads] cross-check ${label}: ${out.cells} cells, ${out.differ} differ, ${out.unloaded} unloaded in both${out.differ ? ' ' + JSON.stringify(out.first) : ''}`);
    return out;
}

module.exports = { crossCheckBox, isRust, region, scanTemps, reader, watchTemps, spawnPoint, readRegion };
