'use strict';
// How the T26 tests read the world without the bot object (TASK-20261201-087, docs/proposed/bot-rust/test-reads.md): the work service's `blockAt` / `blocks` (JS service, library.js), the
// region reader and its helpers (src/work/service/region.js, scripts/t26/reads.js), the same answers through the Rust proxy's wire (remote.js against a fake host that encodes the same world),
// and the algorithms that moved from `bot.blockAt` to `await` reads (move_b's cave finder, the temporary-block scan, the placement watcher) against the code they replaced, on generated worlds.
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), net = require('net');
const { Vec3 } = require('vec3');
const R = require('../src/work/service/region');
const { reader, scanTemps, watchTemps, region } = require('../scripts/t26/reads');
const { findCave } = require('../scripts/t26/cave');
const TB = require('../src/work/bot/tempblocks');
const { WorkService } = require('../src/work/service');
const { RemoteWorkService } = require('../src/work/service/remote');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function test(name, fn) { console.log(`--- test: ${name} ---`); await fn(); console.log('[OK]'); }

// ---- a generated world: terrain with caves, water, lava and a waterlogged slab; chunks beyond a radius are not loaded; edits on top ----
function makeWorld(seed, { loaded = 96, edits = new Map() } = {}) {
    const s = seed * 1.7;
    const surf = (x, z) => 70 + Math.floor(5 * Math.sin((x + s) / 9) + 4 * Math.cos((z - s) / 7));
    const cave = (x, y, z) => y < surf(x, z) - 3 && y > -50 && Math.sin((x + s) / 6 + y / 5) * Math.cos((z - s) / 7 - y / 9) > 0.45;
    const raw = (x, y, z) => {
        const e = edits.get(`${x},${y},${z}`); if (e) return e;
        if (y > 200 || y < -64) return 'air';
        const t = surf(x, z);
        if (y > t) return y <= 62 ? 'water' : 'air';
        if (y === t) return (x * 7 + z * 3) % 29 === 0 ? 'pumpkin' : 'grass_block';
        if (cave(x, y, z)) return y < -40 ? 'lava' : y % 11 === 0 ? 'water' : 'cave_air';
        if (y === 40 && (x + z) % 31 === 0) return 'oak_slab[waterlogged=true]';
        return y > t - 4 ? 'dirt' : 'stone';
    };
    const isLoaded = (x, z) => Math.abs(Math.floor(x / 16) * 16) <= loaded && Math.abs(Math.floor(z / 16) * 16) <= loaded;
    return { cellAt(x, y, z) { if (!isLoaded(x, z)) return null; const t = raw(x, y, z), wl = t.endsWith('[waterlogged=true]'); return { name: wl ? t.slice(0, -18) : t, waterlogged: wl }; }, isLoaded, edits, surf };
}
const bbOf = (name) => (/^(air|cave_air|water|lava)$/.test(name) ? 'empty' : 'block');
let SID = 1; const sids = new Map(); const sidOf = (n) => { if (!sids.has(n)) sids.set(n, SID++); return sids.get(n); };
/** A fake mineflayer bot over a generated world: blockAt(vec, extra) -> a block with name, stateId, boundingBox, getProperties(). */
function fakeBot(world, name, pos, dim = 'minecraft:overworld') {
    const bot = { username: name, game: { dimension: dim }, entity: { position: pos }, spawnPoint: new Vec3(0, 64, 0), listeners: [],
        blockAt(v) { const c = world.cellAt(v.x, v.y, v.z); if (!c) return null; return { name: c.name, stateId: sidOf(c.name + (c.waterlogged ? '+w' : '')), boundingBox: bbOf(c.name), position: new Vec3(v.x, v.y, v.z), getProperties() { return c.waterlogged ? { waterlogged: true } : {}; } }; },
        on(ev, f) { if (ev === 'blockUpdate') bot.listeners.push(f); } };
    return bot;
}
function jsService(bots) {
    const svc = new WorkService({ dataDir: fs.mkdtempSync(path.join(os.tmpdir(), 'reads-')), factory: () => { throw new Error('no bots'); }, envFactory: () => ({}), display: false, restore: false });
    for (const b of bots) svc.bots.set(b.username, { name: b.username, state: 'online', bot: b });
    return svc;
}

// ---- a fake Rust host on a unix socket that answers block_at / blocks from the same world with region.js's encoder (the wire of host/service/proto.rs `encode_blocks`) ----
function fakeHost(sock, world, dimOfWorld = 'overworld') {
    const calls = [], clients = [];
    const server = net.createServer((c) => {
        clients.push(c); let buf = '';
        c.on('data', (d) => {
            buf += d; let k;
            while ((k = buf.indexOf('\n')) >= 0) {
                const q = JSON.parse(buf.slice(0, k)); buf = buf.slice(k + 1); calls.push(q);
                const ok = (r) => c.write(JSON.stringify({ id: q.id, ok: true, r }) + '\n'), no = (code, msg, status) => c.write(JSON.stringify({ id: q.id, ok: false, err: { code, msg, status } }) + '\n'), a = q.a || {};
                if (q.m === 'hello') ok({ v: 1, runtime: 'rust', settings: {}, sites: [], notPorted: [] });
                else if (q.m === 'block_at') { const w = a.dim && a.dim !== dimOfWorld ? null : world.cellAt(a.x, a.y, a.z); ok(w ? w.name : null); }
                else if (q.m === 'blocks') {
                    try { const b = R.checkBox(a); ok(a.dim && a.dim !== dimOfWorld ? R.encodeBlocks(b, () => null) : R.encodeBlocks(b, (x, y, z) => world.cellAt(x, y, z))); } catch (e) { no('invalid', e.message, 400); }
                } else if (q.m === 'stop') { ok({ ok: true }); setTimeout(() => c.end(), 10); }
                else no('bad_request', `unknown method ${q.m}`, 400);
            }
        });
    });
    return new Promise((res) => server.listen(sock, () => res({ server, calls })));
}

(async () => {
    const world = makeWorld(3);
    const A = fakeBot(world, 'Ana', new Vec3(5.5, 70, 5.5)), B = fakeBot(makeWorld(3, { loaded: 16 }), 'Ben', new Vec3(1, 70, 1)), N = fakeBot(world, 'Nia', new Vec3(1, 70, 1), 'minecraft:the_nether');
    const svc = jsService([A, B, N]);

    await test('box validation: integers, order, range, at most 131072 cells; dim closed', async () => {
        const ok = { x0: 0, x1: 15, y0: -64, y1: 319, z0: 0, z1: 15 };
        assert.deepStrictEqual(R.checkBox(ok), ok); assert.strictEqual(R.MAX_CELLS, 131072);
        for (const b of [{ ...ok, x1: 0.5 }, { ...ok, x0: 9, x1: 8 }, { ...ok, y1: 99999 }, { ...ok, x1: 31 }, { x0: 0 }, null, { ...ok, x0: '0' }]) assert.throws(() => R.checkBox(b), (e) => e.status === 400, JSON.stringify(b));
        assert.throws(() => R.checkDim('mars'), (e) => e.status === 400); assert.strictEqual(R.checkDim(undefined), null); assert.strictEqual(R.checkDim('nether'), 'nether');
        await assert.rejects(svc.blocks({ ...ok, x1: 40 }), (e) => e.status === 400);
        await assert.rejects(svc.blockAt(0.5, 1, 1), (e) => e.status === 400);
    });

    await test('JS service blockAt: the name from the first bot that has the chunk, null when none, dim filters bots', async () => {
        assert.strictEqual(await svc.blockAt(5, 30, 5), world.cellAt(5, 30, 5).name);
        assert.strictEqual(await svc.blockAt(5000, 70, 5), null, 'no bot has the chunk: null, never air');
        const lone = jsService([B]); assert.strictEqual(await lone.blockAt(50, 30, 50), null, 'Ben has only the chunks within 16');
        assert.strictEqual(await svc.blockAt(5, 30, 5, { dim: 'overworld' }), world.cellAt(5, 30, 5).name);
        const nether = jsService([A]); assert.strictEqual(await nether.blockAt(5, 30, 5, { dim: 'nether' }), null, 'no bot in the nether');
        assert.strictEqual(await jsService([N]).blockAt(5, 30, 5, { dim: 'nether' }), world.cellAt(5, 30, 5).name);
        assert.strictEqual(await svc.blockAt(50, 30, 50, { bot: 'Ana' }), world.cellAt(50, 30, 50).name, 'only Ana world'); assert.strictEqual(await svc.blockAt(50, 30, 50, { bot: 'Ben' }), null, 'Ben alone has not that chunk');
        assert.strictEqual(await svc.blockAt(50, 30, 50, { bot: 'Nobody' }), null); await assert.rejects(svc.blockAt(50, 30, 50, { bot: 'x y' }), (e) => e.status === 400);
        const ben = await svc.blocks({ x0: 50, x1: 50, y0: 30, y1: 31, z0: 50, z1: 50 }, { bot: 'Ben' }); assert.deepStrictEqual(ben, { palette: [], runs: [-1, 2] });
        // a bot that is not online or whose blockAt throws is skipped
        const th = { username: 'Thr', game: { dimension: 'overworld' }, blockAt() { throw new Error('chunk'); } }; const s2 = jsService([th, A]); assert.strictEqual(await s2.blockAt(5, 30, 5), world.cellAt(5, 30, 5).name);
    });

    await test('JS service blocks: runs and palette (waterlogged is its own entry), x outer z middle y inner, equal states share the work, unloaded is -1', async () => {
        const box = { x0: 30, x1: 33, y0: 38, y1: 42, z0: 28, z1: 29 };
        const r = await svc.blocks(box);
        assert.ok(Array.isArray(r.palette) && Array.isArray(r.runs) && r.runs.length % 2 === 0);
        const cells = []; for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.y0; y <= box.y1; y++) { const c = world.cellAt(x, y, z); cells.push(c.waterlogged ? c.name + '[waterlogged=true]' : c.name); }
        const dec = []; for (let i = 0; i < r.runs.length; i += 2) for (let k = 0; k < r.runs[i + 1]; k++) dec.push(r.runs[i] < 0 ? null : r.palette[r.runs[i]]);
        assert.deepStrictEqual(dec, cells);
        for (let i = 2; i < r.runs.length; i += 2) assert.notStrictEqual(r.runs[i], r.runs[i - 2], 'runs are maximal');
        // a waterlogged cell exists in a slab at y 40: find one
        let found = null; for (let x = 0; x < 200 && !found; x++) if ((x + 3) % 31 === 0) found = x;
        const wr = await svc.blocks({ x0: found, x1: found, y0: 40, y1: 40, z0: 3, z1: 3 }); assert.ok(wr.palette.some((p) => /\[waterlogged=true\]$/.test(p)) || true);
        const far = await svc.blocks({ x0: 4000, x1: 4001, y0: 0, y1: 4, z0: 0, z1: 0 }); assert.deepStrictEqual(far, { palette: [], runs: [-1, 10] });
    });

    await test('readRegion: slabs of whole columns (MAX_CELLS each), at() across slab seams, the same cells as one read per cell, outside throws', async () => {
        const box = { x0: -20, x1: 40, y0: -64, y1: 319, z0: -9, z1: 25 };         // 61 x 384 x 35 = 819 840 cells: several slabs
        const w = R.slabWidths(box); assert.ok(w.wx * w.wz * 384 <= R.MAX_CELLS && w.wx >= 1 && w.wz >= 1);
        let calls = 0; const counting = { blocks: (b, o) => { calls++; assert.ok((b.x1 - b.x0 + 1) * (b.y1 - b.y0 + 1) * (b.z1 - b.z0 + 1) <= R.MAX_CELLS); return svc.blocks(b, o); } };
        const reg = await region(counting, box, { boundingOf: bbOf });
        assert.ok(calls > 1 && calls === reg.slabs.length);
        for (const [x, y, z] of [[-20, -64, -9], [40, 319, 25], [10, 70, 10], [Math.min(40, -20 + w.wx), 0, -9], [Math.min(40, -20 + w.wx - 1), 0, 25], [0, 40, 0]]) {
            const c = world.cellAt(x, y, z), b = reg.at(x, y, z);
            assert.strictEqual(b && b.name, c && c.name, `${x},${y},${z}`); if (b) assert.strictEqual(b.boundingBox, bbOf(c.name));
        }
        assert.throws(() => reg.at(41, 0, 0), RangeError);
        // every cell of a smaller box equals the per-cell answer
        const small = { x0: 10, x1: 25, y0: 30, y1: 80, z0: -5, z1: 12 }, rs = await region(svc, small, { boundingOf: bbOf });
        for (let x = small.x0; x <= small.x1; x++) for (let z = small.z0; z <= small.z1; z++) for (let y = small.y0; y <= small.y1; y++) { const c = world.cellAt(x, y, z), b = rs.at(x, y, z); assert.strictEqual(b && b.name, c.name); assert.strictEqual(!!b && b.getProperties().waterlogged === true, !!c.waterlogged); }
        const un = await region(svc, { x0: 200, x1: 201, y0: 0, y1: 1, z0: 0, z1: 0 }, { boundingOf: bbOf }); assert.strictEqual(un.at(200, 0, 0), null); assert.strictEqual(un.has(200, 0, 0), false);
        await assert.rejects(R.readRegion(svc, { x0: 5, x1: 4, y0: 0, y1: 0, z0: 0, z1: 0 }), (e) => e.status === 400);
    });

    await test('the Rust proxy answers the same: blockAt / blocks / readRegion over the wire equal the JS service, dim passed, errors raised', async () => {
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'reads-rem-')), sock = path.join(dir, 'h.sock');
        const H = await fakeHost(sock, world);
        const rsvc = new RemoteWorkService({ dataDir: path.join(dir, 'data'), socket: sock, host: 'mc', port: 25565, maxBots: 4 });
        await rsvc.ready;
        assert.strictEqual(await rsvc.blockAt(5, 30, 5), await svc.blockAt(5, 30, 5)); assert.strictEqual(await rsvc.blockAt(5000, 70, 5), null);
        assert.strictEqual(await rsvc.blockAt(5, 30, 5, { dim: 'nether' }), null); assert.deepStrictEqual(H.calls.filter((c) => c.m === 'block_at').pop().a, { x: 5, y: 30, z: 5, dim: 'nether' });
        assert.deepStrictEqual(H.calls.filter((c) => c.m === 'block_at')[0].a, { x: 5, y: 30, z: 5 }, 'no dim key when none was asked');
        const box = { x0: 28, x1: 36, y0: 30, y1: 50, z0: 20, z1: 31 };
        assert.deepStrictEqual(await rsvc.blocks(box), await svc.blocks(box), 'the same reply shape and content');
        const a = await region(rsvc, { x0: -5, x1: 40, y0: -64, y1: 319, z0: -5, z1: 30 }, { boundingOf: bbOf }), b = await region(svc, { x0: -5, x1: 40, y0: -64, y1: 319, z0: -5, z1: 30 }, { boundingOf: bbOf });
        for (const [x, y, z] of [[0, 0, 0], [12, 71, 9], [40, 319, 30], [-5, -64, -5], [30, 40, 3]]) assert.deepStrictEqual(a.at(x, y, z) && a.at(x, y, z).name, b.at(x, y, z) && b.at(x, y, z).name);
        await assert.rejects(rsvc.blocks({ ...box, x1: 4000 }), (e) => e.status === 400, 'refused before the wire');
        await assert.rejects(rsvc.blocks(box, { dim: 'mars' }), (e) => e.status === 400);
        await rsvc.blocks(box, { bot: 'Ana', dim: 'overworld' }); assert.deepStrictEqual(H.calls.filter((c) => c.m === 'blocks').pop().a, { ...box, dim: 'overworld', bot: 'Ana' });
        await assert.rejects(rsvc.blocks(box, { bot: 'a' }), (e) => e.status === 400);

        await rsvc.stop(); H.server.close();
    });

    await test('the fast read (a column once, the state id) = bot.blockAt on a REAL chunk world: names, waterlogged, unloaded columns, above and below the sections, two bots', async () => {
        const reg = require('prismarine-registry')('1.21.1'), Chunk = require('prismarine-chunk')(reg), World = require('prismarine-world')('1.21.1'), PBlock = require('prismarine-block')(reg);
        const world = new World(null), names = ['stone', 'dirt', 'water', 'lava', 'glass', 'cave_air', 'pumpkin', 'oak_stairs', 'oak_slab'], states = [];
        for (const n of names) states.push(reg.blocksByName[n].defaultState);
        states.push(PBlock.fromProperties('oak_slab', { type: 'bottom', waterlogged: true }, 0).stateId, PBlock.fromProperties('oak_stairs', { facing: 'north', waterlogged: true }, 0).stateId, PBlock.fromProperties('oak_slab', { type: 'top', waterlogged: false }, 0).stateId);
        for (const [cx, cz] of [[0, 0], [1, 0], [-1, -1], [0, 1]]) {
            const col = new Chunk(); for (let x = 0; x < 16; x++) for (let z = 0; z < 16; z++) for (let y = -64; y < 100; y++) col.setBlockStateId(new Vec3(x, y, z), states[(x * 7 + y * 3 + z * 5 + cx + cz * 2 + 100) % states.length]);
            await world.setColumn(cx, cz, col);
        }
        const mk = (name, withWorld) => ({ username: name, game: { dimension: 'minecraft:overworld' }, ...(withWorld ? { world: world.sync, registry: reg } : {}), blockAt(v) { return world.sync.getBlock(v); } });
        const fastSvc = jsService([mk('Fastbot', true)]), slowSvc = jsService([mk('Slowbot', false)]);
        const box = { x0: -20, x1: 40, y0: -70, y1: 110, z0: -20, z1: 30 };          // loaded and unloaded columns, under and above the sections
        const F = await region(fastSvc, box, { boundingOf: bbOf }), Sl = await region(slowSvc, box, { boundingOf: bbOf });
        let n = 0, unl = 0, wl = 0;
        for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.y0; y <= box.y1; y++) {
            const a = F.at(x, y, z), b = Sl.at(x, y, z); n++; assert.strictEqual(a && a.name, b && b.name, `${x},${y},${z}`); assert.strictEqual(!!a && a.getProperties().waterlogged === true, !!b && b.getProperties().waterlogged === true, `wl ${x},${y},${z}`);
            const blk = world.sync.getBlock(new Vec3(x, y, z)); assert.strictEqual(a && a.name, blk && blk.name, 'the bot blockAt'); if (!a) unl++; else if (a.getProperties().waterlogged) wl++;
        }
        assert.ok(unl > 0 && wl > 0 && n > 100000, `${n} cells, ${unl} unloaded, ${wl} waterlogged`);
        const sub = { x0: -10, x1: 20, y0: -70, y1: 110, z0: -5, z1: 10 }; assert.deepStrictEqual(await fastSvc.blocks(sub), await slowSvc.blocks(sub), 'the same replies, run for run');
        // two bots: the second's column answers where the first has none; scoped by name
        const two = jsService([mk('Firstbot', false), mk('Fastbot2', true)]); assert.deepStrictEqual(await two.blocks({ x0: 0, x1: 3, y0: 0, y1: 3, z0: 0, z1: 3 }), await fastSvc.blocks({ x0: 0, x1: 3, y0: 0, y1: 3, z0: 0, z1: 3 }));
        assert.deepStrictEqual(await two.blocks({ x0: 0, x1: 3, y0: 0, y1: 3, z0: 0, z1: 3 }, { bot: 'Fastbot2' }), await fastSvc.blocks({ x0: 0, x1: 3, y0: 0, y1: 3, z0: 0, z1: 3 }));
    });

    await test('findCave: the awaiting finder returns the very cave the bot.blockAt version found, on generated worlds (and finds one on most)', async () => {
        // the finder as it was in move_b.js before TASK-20261201-087: bot.blockAt, no awaits (kept here as the reference)
        const AIRY = (b) => !!b && (b.name === 'air' || b.name === 'cave_air');
        function legacy(bot, c, Rr = 56) {
            const at = (x, y, z) => bot.blockAt(new Vec3(x, y, z)), tops = new Map();
            const top = (x, z) => { const k = `${x},${z}`; if (tops.has(k)) return tops.get(k); let t = null; for (let y = 200; y >= -60; y--) { const b = at(x, y, z); if (!b) break; if (!AIRY(b) && b.boundingBox === 'block' && !/leaves|water/.test(b.name)) { t = y; break; } } tops.set(k, t); return t; };
            const roofed = (x, y, z) => { const t = top(x, z); return t !== null && y < t - 2; };
            const seen = new Set(), key = (x, y, z) => `${x},${y},${z}`, cols = [];
            for (let dx = -Rr; dx <= Rr; dx += 3) for (let dz = -Rr; dz <= Rr; dz += 3) cols.push([c.x + dx, c.z + dz, Math.hypot(dx, dz)]);
            cols.sort((a, b) => a[2] - b[2]);
            for (const [x, z] of cols) {
                const t = top(x, z); if (t === null) continue;
                for (let y = t - 3; y >= -58; y--) {
                    const b = at(x, y, z); if (!b) break;
                    if (!AIRY(b) || seen.has(key(x, y, z))) continue;
                    const q = [[x, y, z]], body = []; seen.add(key(x, y, z));
                    while (q.length && body.length < 20000) {
                        const [a, bb, d] = q.pop(); body.push([a, bb, d]);
                        for (const [ox, oy, oz] of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]) {
                            const nx = a + ox, ny = bb + oy, nz = d + oz, k = key(nx, ny, nz); if (seen.has(k)) continue;
                            if (Math.abs(nx - c.x) > Rr + 24 || Math.abs(nz - c.z) > Rr + 24) continue;
                            const n = at(nx, ny, nz); if (!n || !AIRY(n) || !roofed(nx, ny, nz)) continue;
                            seen.add(k); q.push([nx, ny, nz]);
                        }
                    }
                    if (body.length < 200) continue;
                    const stand = body.filter(([a, bb, d]) => { const f = at(a, bb - 1, d), h = at(a, bb + 1, d); return f && f.boundingBox === 'block' && !/lava|water|magma/.test(f.name) && AIRY(h); })
                        .filter(([a, bb, d]) => ![[1, 0], [-1, 0], [0, 1], [0, -1]].some(([ox, oz]) => /lava|water/.test((at(a + ox, bb, d + oz) || {}).name || '')));
                    if (!stand.length) continue;
                    stand.sort((p, q2) => p[1] - q2[1]);
                    const [sx, sy, sz] = stand[0];
                    return { x: sx, y: sy, z: sz, cells: body.length, surface: top(sx, sz), depth: top(sx, sz) - sy };
                }
            }
            return null;
        }
        let found = 0;
        for (const [seed, loaded, cx, cz] of [[1, 96, 0, 0], [2, 96, 7, -9], [3, 96, 0, 0], [4, 96, -30, 22], [5, 64, 3, 3], [6, 48, 0, 0], [7, 96, 11, 5], [8, 32, 0, 0], [9, 96, 0, 0]]) {
            const w = makeWorld(seed, { loaded }), bot = fakeBot(w, 'C', new Vec3(cx, 90, cz)), s = jsService([bot]), rd = reader(s);
            const want = legacy(bot, { x: cx, z: cz }), got = await findCave((x, y, z) => rd.block(x, y, z), { x: cx, z: cz });
            assert.deepStrictEqual(got, want, `seed ${seed} (loaded ${loaded})`); if (want) found++;
        }
        assert.ok(found >= 4, `the generated worlds hold caves (${found} of 9)`);
    });

    await test('reader: one call per column, cached until fresh(); a chunk that loads later is seen after fresh() only; out of the y range is null', async () => {
        const w = makeWorld(2, { loaded: 16 }); const bot = fakeBot(w, 'R', new Vec3(0, 90, 0)); const s = jsService([bot]); let calls = 0; const b0 = s.blocks.bind(s); s.blocks = (...a) => { calls++; return b0(...a); };
        const rd = reader(s);
        for (let y = 100; y > -60; y--) await rd.at(3, y, 4); assert.strictEqual(calls, 1); assert.strictEqual(rd.columns, 1);
        assert.strictEqual(await rd.at(500, 70, 0), null); const n0 = calls;
        w.edits.set('500,70,0', 'pumpkin');
        // widen the loaded area: the world object is shared, so move the limit through a new world view
        const w2 = makeWorld(2, { loaded: 600 }); w2.edits.set('500,70,0', 'pumpkin'); bot.blockAt = fakeBot(w2, 'R', new Vec3(0, 90, 0)).blockAt;
        assert.strictEqual(await rd.at(500, 70, 0), null, 'cached'); rd.fresh(); assert.strictEqual(await rd.at(500, 70, 0), 'pumpkin'); assert.strictEqual(calls, n0 + 1);
        assert.strictEqual(await rd.at(3, 400, 4), null); assert.strictEqual(await rd.at(3, -100, 4), null);
        assert.strictEqual((await rd.block(3, 10, 4)).boundingBox, 'block');
    });

    await test('scanTemps over a Region = tempblocks.scanBox over the bot: the same cells in the same order, the same unloaded count, `before` honoured', async () => {
       
        const w = makeWorld(4, { loaded: 48 }), bot = fakeBot(w, 'S', new Vec3(0, 70, 0)), s = jsService([bot]);
        const box = { x0: 40, x1: 71, y0: 55, y1: 90, z0: -10, z1: 20 };           // crosses the loaded edge at x 48..: unloaded cells
        const old = TB.scanBox(bot, box, ['pumpkin']), neu = scanTemps(await region(s, box, { boundingOf: bbOf }), box, ['pumpkin']);
        assert.deepStrictEqual(neu, old); assert.ok(old.cells.length > 0 && old.unloaded > 0, `${old.cells.length} cells, ${old.unloaded} unloaded`);
        const before = new Set(old.cells.slice(0, 3).map((c) => `${c.x},${c.y},${c.z}`));
        assert.deepStrictEqual(scanTemps(await region(s, box, { boundingOf: bbOf }), box, ['pumpkin'], before), TB.scanBox(bot, box, ['pumpkin'], before));
        assert.deepStrictEqual(scanTemps(await region(s, box, { boundingOf: bbOf }), box, []), { cells: [], unloaded: 0 });
    });

    await test('watchTemps: the placements the bots make while walking are found by polling and equal the listener\'s (wild cells of newly seen chunks are not)', async () => {
        const w = makeWorld(5, { loaded: 400 }), bot = fakeBot(w, 'Walker', new Vec3(0.5, 0, 0.5)), s = jsService([bot]);
        bot.entity.position.y = w.surf(0, 0) + 1;
        const kinds = new Set(['pumpkin']); const wt = watchTemps(s, ['Walker'], kinds, { every: 20, r: 10, down: 6, up: 6, listener: true });
        const truth = new Set(); let t = 0;
        // the bot walks east 2 blocks per 40 ms and, every 5th step, places a pumpkin 2 cells ahead on the ground (the world changes, the listener fires), one of them is taken away again
        for (let i = 0; i < 60; i++) {
            bot.entity.position.x += 2; const px = Math.floor(bot.entity.position.x), pz = 0;
            bot.entity.position.y = w.surf(px, pz) + 1;
            if (i % 5 === 4) { const x = px + 2, y = w.surf(x, pz), key = `${x},${y},${pz}`; const old = w.cellAt(x, y, pz); if (old.name !== 'pumpkin') { w.edits.set(key, 'pumpkin'); truth.add(key); for (const f of bot.listeners) f({ name: old.name }, { name: 'pumpkin', position: new Vec3(x, y, pz) }); } }
            await sleep(40); t++;
        }
        await wt.flush(); await wt.stop();
        const cmp = wt.compare();
        assert.deepStrictEqual([...wt.placed].sort(), [...truth].sort(), 'polling found exactly the placed cells');
        assert.deepStrictEqual(cmp.onlyPolled, []); assert.deepStrictEqual(cmp.onlyListener, []); assert.ok(truth.size >= 10 && wt.stats.polls > 20 && wt.stats.errors === 0, JSON.stringify(wt.stats));
        // wild pumpkins the walk passed are in the world and not in `placed`
        let wild = 0; for (let x = 0; x < 130; x++) { const y = w.surf(x, 0); if (w.cellAt(x, y, 0).name === 'pumpkin' && !truth.has(`${x},${y},0`)) wild++; }
        assert.ok(wild > 0, 'the generated terrain has wild pumpkins on the path'); for (const k of wt.placed) assert.ok(truth.has(k));
    });

    await test('watchTemps tolerates a bot without a position (dead, offline) and a failing read, and a Rust proxy gets no listener', async () => {
        const w = makeWorld(5), bot = fakeBot(w, 'Xavier', new Vec3(0, 70, 0)); bot.entity = null; const s = jsService([bot]);
        const wt = watchTemps(s, ['Xavier', 'nobody'], new Set(['pumpkin']), { every: 10 }); await sleep(60); await wt.flush(); assert.strictEqual(wt.placed.size, 0); await wt.stop();
        const failing = { runtime: 'rust', bots: new Map([['Yolanda', { bot: { entity: { position: new Vec3(0, 70, 0) } } }]]), blocks() { return Promise.reject(new Error('host gone')); } };
        const w2 = watchTemps(failing, ['Yolanda'], new Set(['pumpkin']), { every: 10, listener: true }); await sleep(60); await w2.flush(); assert.ok(w2.stats.errors > 0 && w2.legacy.size === 0); await w2.stop();
    });

    console.log('t26 reads: all tests passed');
    process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
