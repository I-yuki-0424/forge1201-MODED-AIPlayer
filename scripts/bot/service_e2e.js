'use strict';
// Live end-to-end of the host seam (docs/proposed/bot-rust/service.md section 8): the work service of the running runtime (BOT_RUNTIME=rust: remote.js over
// `aipbot serve`; js: the JS service) adds 4 bots through T.open (as the tests do), then sends each a move_to and a mine through runCommand (as the console does)
// and grades every result from the SERVER over RCON. Also: the host adds no TCP listener in this container's network namespace (the host's only door is its unix socket).
//   scripts/t26/run.sh N ../bot/service_e2e.js [BOT_RUNTIME=rust] [REPLAY=0]
const fs = require('fs');
const T = require('../t26/lib');

const names = ['a', 'b', 'c', 'd'].map((s) => `Se${s}${T.WORLD}`);
const DIRS = [[1, 0], [-1, 0], [0, 1], [0, -1]];

/** TCP sockets in LISTEN state in this network namespace (/proc/net/tcp*, state 0A). */
function listeners() {
    const out = [];
    for (const f of ['/proc/net/tcp', '/proc/net/tcp6']) {
        let t = ''; try { t = fs.readFileSync(f, 'utf8'); } catch (_) { continue; }
        for (const l of t.split('\n').slice(1)) { const c = l.trim().split(/\s+/); if (c[3] === '0A') out.push(`${f.slice(10)} ${c[1]}`); }
    }
    return out;
}

(async () => {
    const rep = T.reporter('service_e2e');
    const before = listeners();
    const { S, svc, seed } = await T.open(names);
    const runtime = svc.runtime || 'js';
    console.log(`[e2e] runtime ${runtime}, listeners before ${JSON.stringify(before)} after open ${JSON.stringify(listeners())}`);
    const p0 = await T.posOf(S, names[0]), c = { x: Math.floor(p0.x), z: Math.floor(p0.z) };
    await T.onSurface(S, names[0], c.x, c.z);
    const Y = Math.floor((await T.posOf(S, names[0])).y);
    await S.must(`forceload add ${c.x - 13} ${c.z - 13} ${c.x + 13} ${c.z + 13}`);
    await S.must(`fill ${c.x - 12} ${Y - 3} ${c.z - 12} ${c.x + 12} ${Y - 1} ${c.z + 12} minecraft:stone`);
    await S.must(`fill ${c.x - 12} ${Y} ${c.z - 12} ${c.x + 12} ${Y + 6} ${c.z + 12} minecraft:air`);
    for (const n of names) { await S.must(`tp ${n} ${c.x + 0.5} ${Y} ${c.z + 0.5}`); await T.kit(S, n, { blocks: 0, food: 8 }); }
    await T.sleep(3000);
    const results = await Promise.all(names.map((n, i) => (async () => {
        const [dx, dz] = DIRS[i], to = { x: c.x + dx * 8, y: Y, z: c.z + dz * 8 };
        const mv = await T.command(svc, n, 'move_to', to, 3);
        const at = await T.posOf(S, n);
        const off = at ? Math.hypot(at.x - to.x - 0.5, at.z - to.z - 0.5) : null;
        // a stone column two blocks further out: the floor cell under it is mined (the router walks into reach and equips the pickaxe)
        const cell = { x: to.x + dx * 2, y: Y - 1, z: to.z + dz * 2 };
        const mn = await T.command(svc, n, 'mine', cell, 3);
        const air = /^Test passed/.test(T.strip(await S.cmd(`execute if block ${cell.x} ${cell.y} ${cell.z} minecraft:air`)));
        const held = await T.holds(S, n, 'cobblestone');
        return { n, to, mv, off, cell, mn, air, held };
    })()));
    const after = listeners();
    for (const r of results) {
        const moveOk = !!(r.mv.result && r.mv.result.ok) && r.off !== null && r.off <= 1.0;
        const mineOk = !!(r.mn.result && r.mn.result.ok) && r.air;
        rep.trial(`${r.n}-move_to`, moveOk, { runtime, target: r.to, off: r.off, said: r.mv.result, sec: r.mv.sec });
        rep.trial(`${r.n}-mine`, mineOk, { runtime, cell: r.cell, air: r.air, cobblestone: r.held, said: r.mn.result, sec: r.mn.sec });
    }
    // 127.0.0.11 is docker's embedded DNS of the network (there before the host starts): the check is that the host adds no listener
    rep.trial('no-new-tcp-listener', after.every((l) => before.includes(l)), { runtime, before, after });
    await S.cmd(`forceload remove ${c.x - 13} ${c.z - 13} ${c.x + 13} ${c.z + 13}`);
    rep.write({ seed, runtime, site: { x: c.x, y: Y, z: c.z } });
    await svc.stop(); process.exit(0);
})().catch((e) => { console.error('[e2e] crashed:', e && e.stack || e); process.exit(1); });
