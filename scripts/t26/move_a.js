'use strict';
// T26 test MOVE A (owner 2026-11-14): 4 bots per world, each sent 2000 blocks east, west, south or north of the world spawn. Kit: full tools, 64 temporary blocks, food; Normal, no keepInventory.
// A trial passes when the SERVER has the bot within 4 blocks (across) of its target, alive (no death on the way) and no server move. Required: 100 %.
//   scripts/t26/run.sh N move_a.js [DIST=2000] [LIMIT_MIN=90] [CONTROL=noop] [START_TIME=13000]
// START_TIME (harness only, TASK-20261208-094 unit fid): `time set` before the bots set out (the CI's move_n: a journey through the night).
const T = require('./lib');
const DIST = Number(process.env.DIST || 2000), LIMIT_MIN = Number(process.env.LIMIT_MIN || 90);
const DIRS = [['E', 1, 0], ['W', -1, 0], ['S', 0, 1], ['N', 0, -1]], names = DIRS.map(([d]) => `Mv${d}${T.WORLD}`);

(async () => {
    const rep = T.reporter(process.env.REPORT || 'move_a');   // REPORT: the result's name (the CI's move_n)
    const { S, svc, seed } = await T.open(names, {}, 'normal');
    if (process.env.START_TIME) await S.must(`time set ${Number(process.env.START_TIME)}`);
    const deaths = T.countDeaths(svc, names, S), moves = T.countMoves(svc);
    const p0 = await T.posOf(S, names[0]), sp = { x: Math.floor(p0.x), z: Math.floor(p0.z) };
    for (const n of names) { await T.onSurface(S, n, sp.x, sp.z); await T.kit(S, n); }
    await T.clock.sleep(3000);
    // The cells that turned into a temporary-block kind during the run, as the bots' worlds saw them change (a placement, never a chunk load): the end scan counts only these.
    // Pumpkins grow wild: ma075s (seed 7601, 97ac3537) counted 10 'left' at x 663-675 y 67, and the same 10 cells are pumpkins in the untouched world (scan.js on a new world of that seed).
    // Found by polling the work service's world reads (T.watchTemps, every 500 ms around each bot), not by the bots' blockUpdate events: a Rust bot has none (docs/proposed/bot-rust/test-reads.md).
    // READS_CROSSCHECK=1 (JS runtime): the listener of the old code runs beside it and the two sets are compared at each trial's end.
    const TB0 = require('../../src/work/bot/tempblocks'), kinds = new Set(TB0.only()), watch = kinds.size ? T.watchTemps(svc, names, kinds, { listener: process.env.READS_CROSSCHECK === '1' }) : null, placed = watch ? watch.placed : new Set();
    await T.say(S, `move_a: 4 bots, ${DIST} blocks E/W/S/N of ${sp.x} ${sp.z}`);
    const runs = DIRS.map(([d, dx, dz], i) => (async () => {
        const n = names[i], t = { x: sp.x + dx * DIST, z: sp.z + dz * DIST };
        const r = await T.command(svc, n, 'journey', t, LIMIT_MIN);
        const p = await T.posOf(S, n), off = p ? Math.round(Math.hypot(p.x - t.x - 0.5, p.z - t.z - 0.5)) : null;
        // temporary blocks (pumpkins) the walk left: around where it ended (+-24) by a scan, along the way by the registry (TASK-20261125-075: none may be left)
        const q = p || t, area = { x0: Math.floor(q.x) - 24, x1: Math.floor(q.x) + 24, z0: Math.floor(q.z) - 24, z1: Math.floor(q.z) + 24, y0: Math.floor(q.y || 64) - 16, y1: Math.floor(q.y || 64) + 24 };
        if (watch) await watch.flush();
        const scan = T.scanTemps(await T.region(svc, area, { bot: n }), area), wild = !kinds.size ? [] : scan.cells.filter((c) => !placed.has(`${c.x},${c.y},${c.z}`)), tempScan = kinds.size ? { ...scan, cells: scan.cells.filter((c) => placed.has(`${c.x},${c.y},${c.z}`)) } : scan, tempsRegistered = svc.temps.list((r0) => r0.by === n).length;
        if (deaths.read) await deaths.read();
        if (process.env.READS_CROSSCHECK === '1') await T.crossCheckBox(svc, n, area, `${n} end area`);
        if (watch && process.env.READS_CROSSCHECK === '1') { const w = (k) => { const [x, y, z] = k.split(',').map(Number); return x >= area.x0 && x <= area.x1 && y >= area.y0 && y <= area.y1 && z >= area.z0 && z <= area.z1; }; console.log(`[reads] ${n} placement sets, polled vs listener, inside the end area: ${JSON.stringify(watch.compare(w))}; all: ${watch.placed.size} polled, ${watch.legacy.size} listener, ${JSON.stringify(watch.stats)}`); }
        rep.trial(n, off !== null && off <= 4 && deaths[n] === 0 && !moves[n], { tempScanLeft: tempScan.cells.length, wildTempKinds: wild.length, tempScanCells: tempScan.cells.slice(0, 20), tempsRegistered, dir: d, target: t, at: p && [p.x, p.y, p.z].map(Math.round), off, deaths: deaths[n], serverMoves: moves[n] || 0, sec: r.sec, timeout: r.timeout, said: r.result });
    })());
    await Promise.all(runs);
    if (watch) await watch.stop();
    const k = rep.write({ seed, spawn: sp, dist: DIST });
    await svc.stop(); process.exit(k === names.length ? 0 : 1);
})().catch((e) => { console.error(e); process.exit(2); });
