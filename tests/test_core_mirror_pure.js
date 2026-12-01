'use strict';
// The world mirror (TASK-20261201-086, CORE-RUST-v1 section 5, src/core/mirror.js + rust/aipcore/src/mirror.rs): real prismarine-chunk 1.21.1 columns (single,
// small and large indirect and direct sections, built in memory and through the wire format) in a real prismarine-world with mineflayer's event forwarding;
// after loads, replacements, block updates that grow palettes up to direct, and unloads, every cell read through the mirror equals fastblock.stateId (the
// bot's chunk store), unloaded cells included. Then the fallback after a failure, and the cost: reads/s through host_state vs the mirror, a column load, bytes per column.
const assert = require('assert');
const { EventEmitter } = require('events');
const { Vec3 } = require('vec3');
const core = require('../src/core');
const mirror = require('../src/core/mirror');
const FB = require('../src/build/fastblock');

const VERSION = '1.21.1';
const reg = require('prismarine-registry')(VERSION);
const Chunk = require('prismarine-chunk')(reg);
const World = require('prismarine-world')(VERSION);
const MAXS = reg.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId), 0);
const MIN_Y = -64, HEIGHT = 384;

let n = 0;
const t = (name, f) => { f(); n++; console.log(`ok - ${name}`); };

let seed = 12345;
const rnd = () => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) / 4294967296; };
const ri = (k) => Math.floor(rnd() * k);

/** A bot as mineflayer builds it: bot.world = prismarine-world's sync view, its three events forwarded to the bot (blocks.js startListenerProxy). */
function makeBot() {
    const bot = new EventEmitter();
    bot.version = VERSION; bot.registry = reg;
    bot.world = new World(null).sync;
    for (const ev of ['blockUpdate', 'chunkColumnLoad', 'chunkColumnUnload']) bot.world.on(ev, (...a) => bot.emit(ev, ...a));
    return bot;
}

/** A random column: every section one of empty air, single non-air, small indirect (4 bits), large indirect (5-8 bits), direct; wire: through dump/load (the wire's containers), 'holes': one section missing. */
function column(wire) {
    const col = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
    for (let s = 0; s < col.numSections; s++) {
        const kind = ri(5), y0 = MIN_Y + s * 16;
        if (kind === 0) continue;
        if (kind === 1) { col.sections[s] = new Chunk.section({ singleValue: 1 + ri(MAXS), maxBitsPerBlock: col.maxBitsPerBlock }); continue; }
        const distinct = kind === 2 ? 2 + ri(12) : kind === 3 ? 20 + ri(200) : 300 + ri(200);
        const states = Array.from({ length: distinct }, () => ri(MAXS + 1));
        const cells = kind === 4 ? 4096 : 300 + ri(3000);
        for (let i = 0; i < cells; i++) col.setBlockStateId(new Vec3(ri(16), y0 + ri(16), ri(16)), states[ri(distinct)]);
    }
    if (wire === 'holes') { col.sections[ri(col.numSections)] = null; return col; }   // a missing section reads 0 (no wire form)
    if (!wire) return col;
    const c2 = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
    c2.load(col.dump());
    return c2;
}

/** Every cell of column (cx, cz) and one row beyond its height range, mirror vs the bot's store; returns cells compared. */
function compareColumn(bot, wid, cx, cz) {
    const x0 = cx * 16, z0 = cz * 16, y0 = MIN_Y - 2, y1 = MIN_Y + HEIGHT + 1;
    core.call('mirror_dump', wid, x0, y0, z0, x0 + 15, y1, z0 + 15);
    const o = core.out();
    let i = 0;
    for (let y = y0; y <= y1; y++) for (let z = z0; z <= z0 + 15; z++) for (let x = x0; x <= x0 + 15; x++, i++) {
        const s = FB.stateId(bot, x, y, z), want = s === null || s === undefined ? -1 : s;
        if (o[i] !== want) assert.fail(`cell ${x} ${y} ${z}: mirror ${o[i]}, bot.world ${want}`);
    }
    return i;
}
const R = 3;   // columns -R..R
function compareAll(bot, wid) { let c = 0; for (let cx = -R - 1; cx <= R + 1; cx++) for (let cz = -R - 1; cz <= R + 1; cz++) c += compareColumn(bot, wid, cx, cz); return c; }

const save = { ...process.env };
process.env.CORE_RUST_MIRROR = '1';

const bot = makeBot();
let wid = 0;

t('worldOf gives the mirror when the part is on, the host world when it is off', () => {
    assert.ok(core.wasm(), core.stats.loadError);
    wid = core.worldOf(bot);
    assert.ok(wid >= mirror.BIT, `mirror id ${wid}`);
    assert.strictEqual(core.mirrorOf(bot), wid);
    process.env.CORE_RUST_MIRROR = '0';
    assert.ok(core.worldOf(bot) > 0 && core.worldOf(bot) < mirror.BIT);
    process.env.CORE_RUST_MIRROR = '1';
});

t('loads, replacements, palette-growing block updates and unloads: every cell equals bot.world', () => {
    let cells = 0, updates = 0, kinds = new Set();
    for (let round = 0; round < 6; round++) {
        for (let k = 0; k < 12; k++) {
            const cx = ri(2 * R + 1) - R, cz = ri(2 * R + 1) - R;
            if (ri(5) === 0) {     // update_light before map_chunk: an empty column, then the same object loaded and set again
                const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
                bot.world.setColumn(cx, cz, c);
                c.load(column(false).dump());
                bot.world.setColumn(cx, cz, c);
            } else bot.world.setColumn(cx, cz, column([false, true, 'holes'][ri(3)]));
        }
        for (const { column: c } of bot.world.getColumns()) for (const s of c.sections) kinds.add(!s ? 'none' : s.data.palette ? (s.data.data.bitsPerValue <= 4 ? 'indirect4' : 'indirectWide') : s.data.data ? 'direct' : 'single');
        // block updates: mostly a section's own states, some new ones (palette growth 4 -> 5..8 bits -> direct), some outside the height range or in unloaded columns
        const cols = bot.world.getColumns();
        for (let u = 0; u < 4000; u++) {
            const { chunkX, chunkZ } = cols[ri(cols.length)];
            const x = Number(chunkX) * 16 + ri(16), z = Number(chunkZ) * 16 + ri(16), y = MIN_Y + ri(HEIGHT);
            const p = new Vec3(x, y, z), v = ri(3) === 0 ? ri(MAXS + 1) : bot.world.getBlockStateId(new Vec3(x, MIN_Y + ri(HEIGHT), z));
            bot.world.setBlockStateId(p, v); updates++;
        }
        const s0 = bot.world.getColumns()[0];
        for (let i = 0; i < 300; i++) bot.world.setBlockStateId(new Vec3(Number(s0.chunkX) * 16 + ri(16), MIN_Y + ri(16), Number(s0.chunkZ) * 16 + ri(16)), 1 + i);  // 300 new states in one section: direct
        bot.world.setBlockStateId(new Vec3(1000, 64, 1000), 1);   // unloaded: ignored by both
        cells += compareAll(bot, wid);
        for (let k = 0; k < 6; k++) bot.world.unloadColumn(ri(2 * R + 1) - R, ri(2 * R + 1) - R);
        cells += compareAll(bot, wid);
    }
    for (const k of ['none', 'single', 'indirect4', 'indirectWide', 'direct']) assert.ok(kinds.has(k), `no ${k} section generated`);
    assert.ok(mirror.stats.sets >= updates - 50 && mirror.stats.failures === 0, JSON.stringify(mirror.stats));
    console.log(`  ${cells} cells compared, ${updates} updates, mirror ${JSON.stringify(mirror.stats)}`);
});

t('attach after columns are loaded; a dimension change (all unloaded) empties it', () => {
    const b2 = makeBot();
    for (let cx = -1; cx <= 1; cx++) for (let cz = -1; cz <= 1; cz++) b2.world.setColumn(cx, cz, column(true));
    const w2 = core.mirrorOf(b2);
    assert.ok(w2 >= mirror.BIT && w2 !== wid);
    for (let cx = -2; cx <= 2; cx++) for (let cz = -2; cz <= 2; cz++) compareColumn(b2, w2, cx, cz);
    assert.strictEqual(mirror.info(b2).columns, 9);
    for (const { chunkX, chunkZ } of b2.world.getColumns()) b2.world.unloadColumn(Number(chunkX), Number(chunkZ));
    assert.strictEqual(mirror.info(b2).columns, 0);
    b2.emit('end');
    assert.strictEqual(mirror.info(b2), null);
});

t('a column the mirror cannot hold: counted, detached, old ids answer through host_state, worldOf falls back', () => {
    const b3 = makeBot();
    b3.world.setColumn(0, 0, column(false));
    const w3 = core.worldOf(b3);
    assert.ok(w3 >= mirror.BIT);
    const before = mirror.stats.failures;
    const odd = column(false); odd.sections[3] = { data: { weird: true }, get: () => 0 };
    b3.world.setColumn(1, 0, odd);
    assert.strictEqual(mirror.stats.failures, before + 1);
    assert.ok(/palette format/.test(mirror.stats.lastError));
    b3.world.setBlockStateId(new Vec3(3, 70, 3), 1);
    compareColumn(b3, w3, 0, 0);                 // through host_state now
    const h = core.worldOf(b3);
    assert.ok(h > 0 && h < mirror.BIT);
    b3.emit('end');
});

t('cost: reads/s through host_state vs the mirror, a column load, bytes per column', () => {
    const b = makeBot();
    // terrain-like columns: below y 64 indirect sections of about ten states (4 bits), one 5-bit section, air above (single)
    const terrain = () => {
        const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
        const st = Array.from({ length: 10 }, () => 1 + ri(MAXS));
        for (let y = MIN_Y; y < 64; y++) for (let z = 0; z < 16; z++) for (let x = 0; x < 16; x++) c.setBlockStateId(new Vec3(x, y, z), st[ri(st.length)]);
        for (let i = 0; i < 25; i++) c.setBlockStateId(new Vec3(ri(16), 64 + ri(16), ri(16)), 1 + ri(MAXS));
        const c2 = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT }); c2.load(c.dump()); return c2;
    };
    const proto = terrain();
    for (let cx = -2; cx <= 2; cx++) for (let cz = -2; cz <= 2; cz++) { const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT }); c.load(proto.dump()); b.world.setColumn(cx, cz, c); }
    const host = core.hostWorldOf(b), mw = core.mirrorOf(b);
    const box = [-24, -64, -24, 23, 127, 23];   // 48 x 192 x 48 cells over 9 columns
    const rate = (w, reps, direct) => { core.call('mirror_scan', w, ...box, 1, direct); const t0 = process.hrtime.bigint(); core.call('mirror_scan', w, ...box, reps, direct); const s = Number(process.hrtime.bigint() - t0) / 1e9; const o = core.out(); return { perSec: o[0] / s, sum: o[1] }; };
    const hr = rate(host, 3, 1), mr = rate(mw, 20, 1), fr = rate(mw, 20, 0);
    assert.strictEqual(mr.sum / 20, hr.sum / 3); assert.strictEqual(fr.sum, mr.sum);
    let js = 0; const t0 = process.hrtime.bigint();
    for (let y = box[1]; y <= box[4]; y++) for (let z = box[2]; z <= box[5]; z++) for (let x = box[0]; x <= box[3]; x++) js += FB.stateId(b, x, y, z);
    const jsRate = (48 * 192 * 48) / (Number(process.hrtime.bigint() - t0) / 1e9);
    assert.strictEqual(js, hr.sum / 3);
    // a column load: setColumn with the mirror attached minus without (same columns)
    const cols = Array.from({ length: 40 }, () => column(true)), cols2 = cols.map((c) => { const d = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT }); d.load(c.dump()); return d; });
    const plain = makeBot();
    const time = (bb, cs) => { const t1 = process.hrtime.bigint(); cs.forEach((c, i) => bb.world.setColumn(100 + i, 0, c)); return Number(process.hrtime.bigint() - t1) / 1e6 / cs.length; };
    time(plain, cols.slice(0, 5)); const tPlain = time(plain, cols2), tMirror = time(b, cols);
    const tLoad = []; for (let i = 0; i < 40; i++) { const t1 = process.hrtime.bigint(); b.world.setColumn(-5, -5, proto); tLoad.push(Number(process.hrtime.bigint() - t1) / 1e6); }
    tLoad.sort((a, c) => a - c);
    // bytes: Rust's mirror vs the arrays the JS sections hold (words x 4 + palette entries x 8)
    const jsBytes = (c) => c.sections.reduce((a, s) => a + (!s ? 0 : (s.data.data ? s.data.data.data.length * 4 : 0) + (s.data.palette ? s.data.palette.length * 8 : 0)), 0);
    b.world.unloadColumn(-5, -5);
    for (let i = 0; i < 40; i++) b.world.unloadColumn(100 + i, 0);
    const terr = mirror.info(b);
    console.log(`  reads/s over 9 terrain columns (442k cells): host_state ${(hr.perSec / 1e6).toFixed(1)} M, mirror (with_world) ${(mr.perSec / 1e6).toFixed(1)} M (x${(mr.perSec / hr.perSec).toFixed(1)}), mirror via HostWorld id ${(fr.perSec / 1e6).toFixed(1)} M; JS fastblock.stateId loop ${(jsRate / 1e6).toFixed(1)} M`);
    console.log(`  column load: setColumn ${tPlain.toFixed(3)} ms without the mirror, ${tMirror.toFixed(3)} ms with (random mixed columns); terrain column median ${tLoad[20].toFixed(3)} ms`);
    console.log(`  bytes per terrain column: mirror ${(terr.bytes / terr.columns).toFixed(0)}, JS section arrays ${jsBytes(proto)}`);
    for (let i = 0; i < 40; i++) b.world.setColumn(100 + i, 0, cols[i]);
    const mixed = mirror.info(b), mixedJs = cols.reduce((a, c) => a + jsBytes(c), 0) / 40;
    console.log(`  bytes per random mixed column: mirror ${((mixed.bytes - terr.bytes) / 40).toFixed(0)}, JS section arrays ${mixedJs.toFixed(0)}`);
    assert.ok(mr.perSec > hr.perSec);
    b.emit('end');
});

process.env = save;
bot.emit('end');
console.log(`\n${n} core mirror tests passed`);
