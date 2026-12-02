'use strict';
// Routes: the behaviour trace of the bots (src/debug/brain.js, owner 2026-11-29) and the process / world figures the hub and other systems read. Read-only, behind the session.
//   GET /api/brain?since=<seq>&bot=&kind=router|expert&name=&bad=1&cid=&src=h:<run>&limit=&stats=1   the events after `since` (newest last), the last decision of each bot, with stats=1 the aggregates:
//                                                                                          router and expert calls (ok, failures by reason, mean / p95 / max ms), the policies' inference load, the process
//   GET /api/metrics                                                                       one small JSON for the hub's /metrics and the dashboard: bots, jobs, process load, inference load, the game server's tick time
// Every filter is matched by a closed pattern before it is used.
const brain = require('../../../debug/brain');
const { Problem } = require('../../service');

const BOT = /^[A-Za-z0-9_]{3,16}$/, NAME = /^[a-z0-9_.:-]{1,32}$/, CID = /^w\d{1,9}$/, SRC = /^h:[A-Za-z0-9_.-]{1,64}$/;
const arg = (url, k, re) => { const v = url.searchParams.get(k); if (v === null || v === '') return null; if (!re.test(v)) throw new Problem(`bad ${k}`, 400); return v; };

module.exports = (service) => {
    let tick = { at: 0, v: null };
    /** The game server's own load, asked at most every 8 s: `tick query` (Average time per tick, target rate). null without RCON or when it does not answer. */
    async function serverTick() {
        if (!service.o || !service.o.rcon) return null;
        if (Date.now() - tick.at < 8000) return tick.v;
        tick = { at: Date.now(), v: tick.v };
        try {
            const t = String(await service.rcon('tick query')), a = /Average time per tick: ([\d.]+)ms/.exec(t), r = /Target tick rate: ([\d.]+)/.exec(t), p = /P95: ([\d.]+)ms/.exec(t);
            tick = { at: Date.now(), v: a ? { msptMean: Number(a[1]), msptP95: p ? Number(p[1]) : null, targetTps: r ? Number(r[1]) : null } : null };
        } catch (_) { tick = { at: Date.now(), v: null }; }
        return tick.v;
    }
    return async (req, url, m, p) => {
        if (m !== 'GET') return undefined;
        if (p === '/api/brain') {
            const harness = service.harnessBots();                 // also merges the harness's new events into the trace (at most every 2 s)
            const kind = arg(url, 'kind', /^(router|expert)$/), since = Math.max(0, Number(url.searchParams.get('since')) || 0);
            const out = {
                seq: brain.head(), now: Date.now(),
                events: brain.events({ since, bot: arg(url, 'bot', BOT), kind, name: arg(url, 'name', NAME), bad: url.searchParams.get('bad') === '1', cid: arg(url, 'cid', CID), src: arg(url, 'src', SRC), limit: Math.max(1, Math.min(500, Number(url.searchParams.get('limit')) || 300)) }),
                last: brain.lastDecisions().slice(0, 40).map((e) => ({ bot: e.bot, t: e.t, kind: e.kind, name: e.name, ok: e.ok, reason: e.reason, ms: e.ms, src: e.src })),
                bots: [...service.bots.keys(), ...harness.map((b) => b.name)], harness: harness.map((b) => ({ name: b.name, run: b.run, src: b.src })),
            };
            if (url.searchParams.get('stats') === '1') out.stats = brain.stats();
            return out;
        }
        if (p === '/api/metrics') {
            const bots = [...service.bots.values()].filter((r) => !r.removed), s = brain.stats();
            return {
                at: Date.now(), bots: bots.length, online: bots.filter((r) => r.state === 'online').length, jobsRunning: [...service.jobs.values()].filter((j) => j.state === 'running').length,
                process: s.process, inference: s.inference.map((i) => ({ model: i.model, calls: i.calls, meanMs: i.meanMs, p95Ms: i.lastMin.p95Ms, callsPerMin: i.lastMin.calls, sharePct: i.lastMin.shareOfWallPct })),
                walks: (s.experts.find((e) => e.kind === 'expert' && e.name === 'walk') || null), server: await serverTick(),
                // BOT_RUNTIME=rust: the bots live in the Rust host (a sibling container): its own load (rssKb, cpuS, bots, ticks, passes, late)
                ...(service.runtime === 'rust' && typeof service.metrics === 'function' ? { runtime: 'rust', host: await service.metrics().catch(() => null) } : { runtime: 'js' }),
            };
        }
        if (p.startsWith('/api/brain/') || p.startsWith('/api/metrics/')) throw new Problem('not found', 404);
        return undefined;
    };
};
