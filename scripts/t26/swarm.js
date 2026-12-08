'use strict';
// N bots in ONE bot host on a real test world (docs/implemented/BOT-RUST-v1.md, target "50 bots on this server"): they join through the work service (the T26 harness's
// own T.open), walk to random cells of a stone arena for WALK_MIN minutes (move_to through runCommand), then (PIT_MIN > 0) work one pit job together. Every SAMPLE_S
// seconds: the host's RSS and CPU (svc.metrics(); BOT_RUNTIME=js: this process's), the server's tick time (RCON `tick query`), the bots online. Graded from the
// server: every bot stayed online, its last walk ended where the server has it, the pit's cells dug (counted by RCON). Needs MAX_PLAYERS above N on the world
// (MAX_PLAYERS=60 scripts/t26/up.sh N --new).
//   scripts/t26/run.sh N swarm.js BOTS=50 [IDLE_MIN=0] WALK_MIN=10 PIT_MIN=5 [BOT_RUNTIME=js]   (IDLE_MIN: standing first, the idle cost per bot)
const T = require('./lib');

const IDLE_MIN = Number(process.env.IDLE_MIN ?? 0), N = Number(process.env.BOTS) || 50, WALK_MIN = Number(process.env.WALK_MIN ?? 10), PIT_MIN = Number(process.env.PIT_MIN ?? 5), SAMPLE_S = Number(process.env.SAMPLE_S) || 30;
const R = 28;                                                                   // the arena's half side
const names = Array.from({ length: N }, (_, i) => `Sw${T.WORLD}_${String(i + 1).padStart(2, '0')}`);
let seed = 12345; const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);

(async () => {
    const rep = T.reporter('swarm');
    const t0 = Date.now();
    const { S, svc, seed: worldSeed } = await T.open(names);
    const joinS = Math.round((Date.now() - t0) / 1000);
    const runtime = svc.runtime || 'js';
    console.log(`[swarm] ${N} bots online in ${joinS} s (runtime ${runtime})`);
    const p0 = await T.posOf(S, names[0]), c = { x: Math.floor(p0.x), z: Math.floor(p0.z) };
    await T.onSurface(S, names[0], c.x, c.z);
    const Y = Math.floor((await T.posOf(S, names[0])).y);
    await S.must(`forceload add ${c.x - R - 2} ${c.z - R - 2} ${c.x + R + 2} ${c.z + R + 2}`);
    for (let dy = 5; dy >= 1; dy--) await S.must(`fill ${c.x - R} ${Y - dy} ${c.z - R} ${c.x + R} ${Y - dy} ${c.z + R} minecraft:stone`);
    for (let y = Y; y <= Y + 7; y++) await S.must(`fill ${c.x - R} ${y} ${c.z - R} ${c.x + R} ${y} ${c.z + R} minecraft:air`);
    await S.cmd('gamerule doDaylightCycle false'); await S.cmd('time set day'); await S.cmd('gamerule doMobSpawning false');
    for (const n of names) { await S.must(`tp ${n} ${c.x + 0.5 + Math.round((rnd() - 0.5) * 2 * (R - 4))} ${Y} ${c.z + 0.5 + Math.round((rnd() - 0.5) * 2 * (R - 4))}`); await T.kit(S, n, { blocks: 0, food: 16 }); }
    await T.clock.sleep(5000);

    const samples = [];
    const sample = async (phase) => {
        let host = null; try { host = typeof svc.metrics === 'function' ? await svc.metrics() : null; } catch (_) { /* no host */ }
        if (!host) { const u = process.cpuUsage(); host = { rssKb: Math.round(process.memoryUsage().rss / 1024), cpuS: (u.user + u.system) / 1e6, own: 'node' }; }
        const t = T.strip(await S.cmd('tick query')), a = /Average time per tick: ([\d.]+)ms/.exec(t), p95 = /P95: ([\d.]+)ms/.exec(t);
        const online = [...svc.bots.values()].filter((r) => !r.removed && r.state === 'online').length;
        const s = { t: Math.round((Date.now() - t0) / 1000), phase, rssKb: host.rssKb, cpuS: host.cpuS, online, msptMean: a ? Number(a[1]) : null, msptP95: p95 ? Number(p95[1]) : null };
        samples.push(s); console.log(`[swarm] ${JSON.stringify(s)}`);
    };
    let phase = IDLE_MIN > 0 ? 'idle' : 'walk';
    const sampler = setInterval(() => { sample(phase).catch(() => {}); }, SAMPLE_S * 1000);
    await sample('start');
    // IDLE_MIN: the bots stand on the arena (physics, keep-alive, chunks: the idle cost per bot)
    if (IDLE_MIN > 0) { await T.clock.sleep(IDLE_MIN * 60000); await sample('idle-end'); phase = 'walk'; }

    // walking: every bot walks to random arena cells until WALK_MIN is over
    const walks = { ok: 0, failed: 0, reasons: {} }, last = new Map();
    const walkLim = T.clock.limit(WALK_MIN * 60000);   // WALK_MIN / PIT_MIN: game minutes (T.clock.limit, wall as the guard)
    await Promise.all(names.map(async (n, i) => {
        await T.clock.sleep(i * 100);
        while (!walkLim.over()) {
            const to = { x: c.x + Math.round((rnd() - 0.5) * 2 * (R - 3)), y: Y, z: c.z + Math.round((rnd() - 0.5) * 2 * (R - 3)) };
            const r = await T.command(svc, n, 'move_to', to, 2);
            const ok = !!(r.result && r.result.ok);
            if (ok) walks.ok++; else { walks.failed++; const k = (r.result && r.result.reason) || (r.timeout ? 'timeout' : 'none'); walks.reasons[k] = (walks.reasons[k] || 0) + 1; }
            last.set(n, { to, ok });
        }
    }));
    await sample('walk-end');
    let near = 0;
    for (const n of names) { const l = last.get(n), at = await T.posOf(S, n); if (l && l.ok && at && Math.hypot(at.x - l.to.x - 0.5, at.z - l.to.z - 0.5) <= 1.0) near++; }
    const onlineAfterWalk = [...svc.bots.values()].filter((r) => !r.removed && r.state === 'online').length;
    rep.trial('walk-all-online', onlineAfterWalk === N, { runtime, online: onlineAfterWalk, of: N });
    rep.trial('walk-ends-where-the-server-has-them', near >= Math.floor(0.95 * N), { runtime, near, of: N, walks });

    // the pit: one job, every bot
    let pitDetail = null;
    if (PIT_MIN > 0) {
        phase = 'pit';
        const box = { x0: c.x - 12, z0: c.z - 12, x1: c.x + 11, z1: c.z + 11, top: Y - 1, bottom: Y - 3 };
        let job = null;
        try { job = await svc.createPit({ name: 'swarm pit', box, bots: names, lanes: Math.min(32, N), start: true }); } catch (e) { console.log(`[swarm] pit not created: ${e.message}`); }
        const pEnd = Date.now() + PIT_MIN * 60000, pitLim = T.clock.limit(PIT_MIN * 60000);
        while (job && !pitLim.over()) {
            const j = svc.jobs.get(job.id) || job;
            if (j.state === 'finished' || (j.progress && j.progress.finished)) break;
            await T.clock.sleep(5000);
        }
        let dug = 0; const cells = (box.x1 - box.x0 + 1) * (box.z1 - box.z0 + 1) * (box.top - box.bottom + 1);
        // counted cell by cell by the server (1 728 commands)
        for (let x = box.x0; x <= box.x1; x++) for (let z = box.z0; z <= box.z1; z++) for (let y = box.bottom; y <= box.top; y++) if (/^Test passed/.test(T.strip(await S.cmd(`execute if block ${x} ${y} ${z} minecraft:air`)))) dug++;
        const j = job ? (svc.jobs.get(job.id) || job) : null;
        pitDetail = { box, cells, dug, min: Math.round((Date.now() - (pEnd - PIT_MIN * 60000)) / 6000) / 10, job: j && { state: j.state, progress: j.progress } };
        await sample('pit-end');
        rep.trial('pit-worked', job !== null && dug > 0, { runtime, ...pitDetail });
    }
    clearInterval(sampler);
    const walkS = samples.filter((s) => s.phase === 'walk' || s.phase === 'walk-end');
    const peak = Math.max(...samples.map((s) => s.rssKb)), first = samples[0], lastS = samples[samples.length - 1];
    const idle = samples.filter((x) => x.phase === 'idle' || x.phase === 'idle-end');
    const summary = { runtime, bots: N, joinS, idleMin: IDLE_MIN, walkMin: WALK_MIN, pitMin: PIT_MIN, peakRssMb: Math.round(peak / 1024), rssPerBotMb: Math.round(peak / 1024 / N * 10) / 10,
        idleRssMb: idle.length ? Math.round(idle[idle.length - 1].rssKb / 1024) : null, idleCpuCores: idle.length > 1 ? Math.round(((idle[idle.length - 1].cpuS - idle[0].cpuS) / (idle[idle.length - 1].t - idle[0].t)) * 1000) / 1000 : null,
        cpuCoresWalk: walkS.length > 1 ? Math.round(((walkS[walkS.length - 1].cpuS - walkS[0].cpuS) / (walkS[walkS.length - 1].t - walkS[0].t)) * 1000) / 1000 : null,
        cpuS: lastS.cpuS - first.cpuS, msptMeanMax: Math.max(...samples.map((s) => s.msptMean || 0)), msptMeanAvg: Math.round(samples.reduce((a, s) => a + (s.msptMean || 0), 0) / samples.length * 10) / 10, walks, pit: pitDetail };
    console.log(`[swarm] summary ${JSON.stringify(summary)}`);
    await S.cmd(`forceload remove ${c.x - R - 2} ${c.z - R - 2} ${c.x + R + 2} ${c.z + R + 2}`);
    rep.write({ seed: worldSeed, runtime, summary, samples });
    await svc.stop(); process.exit(0);
})().catch((e) => { console.error('[swarm] crashed:', e && e.stack || e); process.exit(1); });
