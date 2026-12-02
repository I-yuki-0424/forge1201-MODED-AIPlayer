'use strict';
// Live check of the work service's world reads (TASK-20261201-087, docs/proposed/bot-rust/test-reads.md) on either runtime: `svc.blockAt` and `svc.blocks` / `T.region` against the SERVER.
// One bot, a small structure built by commands (stone, water, a waterlogged slab, stairs, chests, glass, air pockets), then every cell of a box and 300 random cells are read through the service
// and each answer is asked of the server (`execute if block`); a box 5000 blocks away must read as not loaded; `dim` and `bot` scopes are tried. Passes when nothing differs.
//   scripts/t26/run.sh N reads_probe.js [BOT_RUNTIME=rust]
const T = require('./lib');
const name = `Rp${T.WORLD}`;
const WL = /_slab$|_stairs$|chest$|trapdoor$|_fence$/;          // blocks with a waterlogged property: the server is also asked that the flag is right

(async () => {
    const rep = T.reporter('reads_probe');
    const { S, svc } = await T.open([name]);
    const runtime = svc.runtime || 'js';
    const p0 = await T.posOf(S, name), c = { x: Math.floor(p0.x), z: Math.floor(p0.z) };
    await T.onSurface(S, name, c.x, c.z);
    const Y = Math.floor((await T.posOf(S, name)).y);
    await S.must(`forceload add ${c.x - 20} ${c.z - 20} ${c.x + 20} ${c.z + 20}`);
    const box = { x0: c.x - 6, x1: c.x + 6, y0: Y - 4, y1: Y + 5, z0: c.z - 6, z1: c.z + 6 };
    await S.must(`fill ${box.x0} ${box.y0} ${box.z0} ${box.x1} ${box.y1} ${box.z1} minecraft:air`);
    await S.must(`fill ${box.x0} ${box.y0} ${box.z0} ${box.x1} ${Y - 1} ${box.z1} minecraft:stone`);
    await S.must(`fill ${c.x - 4} ${Y - 3} ${c.z - 4} ${c.x - 1} ${Y - 1} ${c.z - 1} minecraft:water`);
    for (const [dx, dz, st] of [[1, 1, 'oak_slab[waterlogged=true,type=bottom]'], [2, 1, 'oak_slab[waterlogged=false,type=top]'], [3, 1, 'stone_stairs[facing=north,waterlogged=true]'], [4, 1, 'stone_stairs[facing=east]'], [1, 3, 'chest[facing=north]'], [2, 3, 'glass'], [3, 3, 'red_bed[facing=north,part=foot]'], [4, 3, 'oak_fence[waterlogged=true]'], [5, 3, 'lava'], [1, 5, 'oak_trapdoor[waterlogged=true]'], [2, 5, 'cobweb'], [3, 5, 'pumpkin']]) await S.must(`setblock ${c.x + dx} ${Y - 1} ${c.z + dz} minecraft:${st} replace`);
    await S.must(`setblock ${c.x + 3} ${Y} ${c.z - 3} minecraft:cave_air replace`);
    await S.must(`tp ${name} ${c.x + 0.5} ${Y + 2} ${c.z + 0.5}`);
    await T.sleep(4000);
    const is = async (x, y, z, st) => /^Test passed/.test(T.strip(await S.cmd(`execute if block ${x} ${y} ${z} minecraft:${st}`)));
    const bad = [], seen = new Map(); let checked = 0, unloaded = 0;
    const check = async (b, x, y, z, via) => {
        if (!b) { unloaded++; bad.push({ via, at: [x, y, z], why: 'not loaded' }); return; }
        checked++; seen.set(b.name, (seen.get(b.name) || 0) + 1);
        const wl = b.getProperties().waterlogged === true;
        if (!(await is(x, y, z, b.name + (wl ? '[waterlogged=true]' : '')))) bad.push({ via, at: [x, y, z], has: b.name, wl });
        else if (!wl && WL.test(b.name) && (await is(x, y, z, `${b.name}[waterlogged=true]`))) bad.push({ via, at: [x, y, z], has: b.name, wl: 'the server says waterlogged' });
    };
    const reg = await T.region(svc, box, { bot: name });
    for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.y0; y <= box.y1; y++) await check(reg.at(x, y, z), x, y, z, 'region');
    const rng = T.rng(7);
    for (let i = 0; i < 300; i++) {
        const x = box.x0 + Math.floor(rng() * 13), z = box.z0 + Math.floor(rng() * 13), y = box.y0 + Math.floor(rng() * 10), n = await svc.blockAt(x, y, z, { bot: name });
        const r = reg.at(x, y, z);
        if (n !== (r ? r.name : null)) bad.push({ via: 'blockAt', at: [x, y, z], has: n, region: r && r.name });
    }
    // a box the bot has not got: all null; a scope that is not this bot / this dimension: all null
    const far = await T.region(svc, { x0: c.x + 5000, x1: c.x + 5002, y0: 60, y1: 62, z0: c.z, z1: c.z + 1 }, {}); let farLoaded = 0;
    for (let x = c.x + 5000; x <= c.x + 5002; x++) for (let z = c.z; z <= c.z + 1; z++) for (let y = 60; y <= 62; y++) if (far.at(x, y, z)) farLoaded++;
    const nether = await svc.blockAt(c.x, Y, c.z, { dim: 'nether' }), other = await svc.blockAt(c.x, Y, c.z, { bot: 'Nobody_1' }), own = await svc.blockAt(c.x, Y - 2, c.z, { dim: 'overworld', bot: name });
    // a big box in slabs (more than one call), compared with single cells
    const big = { x0: c.x - 16, x1: c.x + 16, y0: -64, y1: 319, z0: c.z - 16, z1: c.z + 16 }, t0 = Date.now(), bigReg = await T.region(svc, big, { bot: name }), ms = Date.now() - t0;
    let bigBad = 0; for (let i = 0; i < 200; i++) { const x = big.x0 + Math.floor(rng() * 33), z = big.z0 + Math.floor(rng() * 33), y = -64 + Math.floor(rng() * 384), n = await svc.blockAt(x, y, z, { bot: name }), r = bigReg.at(x, y, z); if (n !== (r ? r.name : null)) bigBad++; }
    const ok = bad.length === 0 && farLoaded === 0 && nether === null && other === null && own === 'stone' && bigBad === 0;
    rep.trial(name, ok, { runtime, checked, unloaded, kinds: Object.fromEntries(seen), bad: bad.slice(0, 20), badCount: bad.length, farLoaded, nether, other, own, bigMs: ms, bigBad, bigCells: (big.x1 - big.x0 + 1) * (big.y1 - big.y0 + 1) * (big.z1 - big.z0 + 1) });
    const k = rep.write({ runtime });
    await S.cmd(`forceload remove ${c.x - 20} ${c.z - 20} ${c.x + 20} ${c.z + 20}`);
    await svc.stop(); process.exit(k ? 0 : 1);
})().catch((e) => { console.error(e); process.exit(2); });
