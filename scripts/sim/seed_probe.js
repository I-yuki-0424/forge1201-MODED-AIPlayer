'use strict';
// Wrapper of one T26 test on the simulated server (scripts/sim/seed_run.sh copies it under /out): runs scripts/t26/$PROBE_TEST unchanged, and
//  - START_TIME=<daytime>: `time set` once the test has opened (a real new world is near 0-2000 then; the simulated server starts at the world folder's level.dat DayTime, 0 when it has none: unit fid);
//  - every PROBE_S game seconds a [probe] line: day time, game time, the level's loaded hostiles (zombie/skeleton/creeper/spider; the simulated server's
//    `execute if entity` counts players only, so `effect give @e[type=K] luck` answers the number), per bot the server's position and death count and the
//    client's position and health;
//  - around each T.onSurface (a teleport) the target's view square is forceloaded: the simulated front end marks a column sent even when it is not generated
//    yet (sim_front.rs send_chunks), so a bot teleported into ungenerated terrain would never receive it;
//  - one [probe] line per finished console command (so a run cut by the wall cap still has its steps).
const ROOT = process.env.PROBE_ROOT || '/app';   // the checkout (the CI containers mount it at /app; scripts/dev.sh sets PROBE_ROOT)
const T = require(`${ROOT}/scripts/t26/lib`);
const KINDS = ['zombie', 'skeleton', 'creeper', 'spider'], open = T.open, command = T.command;
const strip = (s) => String(s).replace(/§./g, '').trim();

T.command = async (svc, name, cmd, args, limitMin) => {
    const r = await command(svc, name, cmd, args, limitMin);
    console.log(`[probe] done ${name} ${cmd} ${JSON.stringify(args)} ok=${r.result && r.result.ok} reason=${r.result && r.result.reason} sec=${r.sec} ticks=${r.ticks} timeout=${r.timeout}`);
    return r;
};
const onSurface = T.onSurface;
T.onSurface = async (S, name, x, z) => {
    const r = (Number(process.env.SIM_VIEW || 4) + 1) * 16, box = `${x - r} ${z - r} ${x + r} ${z + r}`;
    await S.cmd(`forceload add ${box}`); await T.clock.sleep(1000);
    const o = await onSurface(S, name, x, z);
    await S.cmd(`forceload remove ${box}`);
    console.log(`[probe] onSurface ${name} ${x} ${z}: ${JSON.stringify(o.at)}`);
    return o;
};
T.open = async (names, ...rest) => {
    const o = await open(names, ...rest), S = o.S;
    if (process.env.START_TIME) await S.cmd(`time set ${Number(process.env.START_TIME)}`);
    const q = async (c) => strip(await S.cmd(c)), num = (s, re) => { const m = re.exec(s); return m ? Number(m[1]) : 0; };
    (async () => {
        for (;;) {
            try {
                const day = num(await q('time query daytime'), /(\d+)/), age = num(await q('time query gametime'), /(\d+)/), bots = [], mobs = [];
                for (const k of KINDS) { const a = await q(`effect give @e[type=minecraft:${k}] minecraft:luck 1`); mobs.push(/No entity/.test(a) ? 0 : /to (\d+) targets/.test(a) ? num(a, /to (\d+) targets/) : /^Applied/.test(a) ? 1 : '?'); }
                for (const n of names) {
                    const p = await T.posOf(S, n), b = (o.svc.bots.get(n) || {}).bot, c = b && b.entity && b.entity.position;
                    const d = num(await q(`scoreboard players get ${n} t26deaths`), /has (\d+) \[/);
                    bots.push(`${n}@${p ? [p.x, p.y, p.z].map(Math.round).join(',') : '?'} d=${d} cl=${c ? [c.x, c.y, c.z].map(Math.round).join(',') : '?'} hp=${b ? Math.round(b.health) : '?'}`);
                }
                console.log(`[probe] day=${day} age=${age} zscs=${mobs.join('/')} ${bots.join(' | ')}`);
            } catch (e) { console.log(`[probe] ${e.message}`); }
            await T.clock.sleep(Number(process.env.PROBE_S || 60) * 1000);
        }
    })();
    return o;
};
require(`${ROOT}/scripts/t26/${process.env.PROBE_TEST}`);
