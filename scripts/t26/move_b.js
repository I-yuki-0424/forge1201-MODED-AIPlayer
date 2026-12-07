'use strict';
// T26 test MOVE B (owner 2026-11-14): 1 bot per world starts at the deepest standable point of the cave nearest the world spawn and must get to the surface.
// Kit: full tools, 64 temporary blocks, food; Normal, no keepInventory. A trial passes when the SERVER says the bot's feet cell can see the sky (location predicate can_see_sky),
// with no server move. A death fails the trial (mobs may kill it: the owner counts 80 % as a success for this test). Starting point: test/harness only (a spectator scan of the loaded chunks).
//   scripts/t26/run.sh N move_b.js [LIMIT_MIN=20] [CONTROL=noop]
const T = require('./lib');
const { findCave, findCaveBot } = require('./cave');          // the finder reads the world through the work service (await), scripts/t26/reads.js
const LIMIT_MIN = Number(process.env.LIMIT_MIN || 20), name = `Cave${T.WORLD}`;

(async () => {
    const rep = T.reporter('move_b');
    const { S, svc, seed } = await T.open([name], {}, 'normal');
    const deaths = T.countDeaths(svc, [name], S), moves = T.countMoves(svc), rd = T.reader(svc, { bot: name });
    const p0 = await T.posOf(S, name), sp = { x: Math.floor(p0.x), z: Math.floor(p0.z) };
    await S.must(`gamemode spectator ${name}`);
    // the cave: around the spawn first, then around four points 96 blocks away (a spawn with no cave within 56 blocks is a world without a test, not a bot failure; 2026-12-07)
    let cave = null;
    for (const [dx, dz] of [[0, 0], [96, 0], [-96, 0], [0, 96], [0, -96]]) {
        if (cave) break;
        const c = { x: sp.x + dx, z: sp.z + dz }; await S.must(`tp ${name} ${c.x} 100 ${c.z}`);
        for (let i = 0; i < (dx || dz ? 12 : 30) && !cave; i++) { await T.sleep(2000); rd.fresh(); cave = await findCave((x, y, z) => rd.block(x, y, z), c); }
    }
    if (!cave) { rep.trial(name, false, { why: 'harness: no cave found within 56 blocks of the spawn or of four points 96 blocks from it', spawn: sp }); rep.write({ seed }); await svc.stop(); process.exit(3); }
    // READS_CROSSCHECK=1 (JS runtime): the finder of the old code on the bot's own chunks, now, and every cell of the search area compared; a quiet moment (the bot is above, in spectator)
    if (process.env.READS_CROSSCHECK === '1' && !T.isRust(svc)) { const old = findCaveBot(svc.bots.get(name).bot, sp); console.log(`[reads] cross-check cave: bot ${JSON.stringify(old)} service ${JSON.stringify(cave)} -> ${JSON.stringify(old) === JSON.stringify(cave) ? 'SAME' : 'DIFFERENT'}`); await T.crossCheckBox(svc, name, { x0: cave.x - 24, x1: cave.x + 24, y0: cave.y - 8, y1: cave.y + 60, z0: cave.z - 24, z1: cave.z + 24 }, 'around the cave'); }
    await S.must(`tp ${name} ${cave.x + 0.5} ${cave.y} ${cave.z + 0.5}`);
    await S.must(`gamemode survival ${name}`);
    await T.clock.sleep(2500);
    await T.kit(S, name);
    const start = await T.posOf(S, name);
    const skyAtStart = await T.seesSky(S, cave.x, cave.y, cave.z);
    // temporary blocks (pumpkins) from the cave to the surface: the column over the cave +-24, scanned before and after (TASK-20261125-075: none may be left)
    const area = { x0: cave.x - 24, x1: cave.x + 24, z0: cave.z - 24, z1: cave.z + 24, y0: cave.y - 8, y1: cave.y + 140 };
    const before0 = new Set(T.scanTemps(await T.region(svc, area, { bot: name }), area).cells.map((c) => `${c.x},${c.y},${c.z}`));
    await T.say(S, `move_b: ${name} starts in a cave at ${cave.x} ${cave.y} ${cave.z} (${cave.cells} cells of air)`);
    const r = await T.command(svc, name, process.env.CMD || 'surface', {}, LIMIT_MIN);
    const p = await T.posOf(S, name), f = p && { x: Math.floor(p.x), y: Math.floor(p.y + 0.01), z: Math.floor(p.z) };
    const sky = !!f && await T.seesSky(S, f.x, f.y, f.z);
    if (process.env.READS_CROSSCHECK === '1' && !T.isRust(svc)) await T.crossCheckBox(svc, name, area, 'the scan area at the end');
    const tempScan = T.scanTemps(await T.region(svc, area, { bot: name }), area, null, before0), tempsRegistered = svc.temps.list((q) => q.by === name).length;
    console.log(`[temps] ${tempScan.cells.length} temporary blocks left from the cave to the surface (${tempScan.unloaded} not loaded), ${tempsRegistered} still registered: ${JSON.stringify(tempScan.cells.slice(0, 20))}`);
    if (deaths.read) await deaths.read();
    rep.trial(name, sky && deaths[name] === 0 && !moves[name] && !skyAtStart, { tempScanLeft: tempScan.cells.length, tempScanCells: tempScan.cells.slice(0, 40), tempsRegistered, cave, start: start && [start.x, start.y, start.z].map(Math.round), skyAtStart, at: f, sky, deaths: deaths[name], serverMoves: moves[name] || 0, sec: r.sec, timeout: r.timeout, said: r.result });
    const k = rep.write({ seed, spawn: sp });
    await svc.stop(); process.exit(k ? 0 : 1);
})().catch((e) => { console.error(e); process.exit(2); });
