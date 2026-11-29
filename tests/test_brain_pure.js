'use strict';
// The behaviour trace (src/debug/brain.js, routes/brain.js, owner 2026-11-29): events and their filters, the aggregates (ok / skipped / failed by reason, mean, p95), the inference load of a wrapped policy,
// the router's own events (decide, step, run), the HTTP routes (session, closed filters, stats) and that a trace never throws.
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), http = require('http');
const brain = require('../src/debug/brain');

(async () => {
    brain.reset();
    brain.record({ kind: 'expert', name: 'move3', bot: 'Bot1', ok: true, ms: 12, detail: { decisions: 30 } });
    brain.record({ kind: 'expert', name: 'move3', bot: 'Bot1', ok: false, reason: 'stuck', ms: 40, cid: 'w1' });
    brain.record({ kind: 'expert', name: 'move3', bot: 'Bot2', ok: false, skip: true, reason: 'refused', ms: 0 });
    brain.record({ kind: 'router', name: 'decide', bot: 'Bot2', ok: true, ms: 3, detail: { unmet: ['in_reach'], steps: ['move@1,2,3'] } });
    assert.strictEqual(brain.events().length, 4, 'every event is kept');
    assert.deepStrictEqual(brain.events({ bot: 'Bot2' }).map((e) => e.name), ['move3', 'decide'], 'by bot, newest last');
    assert.deepStrictEqual(brain.events({ kind: 'router' }).map((e) => e.name), ['decide']);
    assert.deepStrictEqual(brain.events({ bad: true }).map((e) => e.reason), ['stuck'], 'a refusal is not a failure');
    assert.strictEqual(brain.events({ cid: 'w1' }).length, 1); assert.strictEqual(brain.events({ since: 3 }).length, 1, 'only after a seq');
    const m3 = brain.stats().experts.find((e) => e.name === 'move3');
    assert.deepStrictEqual([m3.calls, m3.ok, m3.skipped, m3.failed, m3.fail.stuck], [3, 1, 1, 1, 1]); assert.strictEqual(m3.maxMs, 40); assert.strictEqual(m3.meanMs, 17.3);
    assert.deepStrictEqual(brain.lastDecisions().map((e) => e.bot).sort(), ['Bot1', 'Bot2']);
    // a trace never throws, whatever it is given
    brain.record(null); brain.record({}); brain.record({ kind: 'x', name: 'y', detail: (() => { const a = {}; a.a = a; return a; })() });
    // inference: a wrapped policy reports its own time, the result passes through, an exception passes through too
    const f = brain.wrap('testnet', (a, b) => { const t = Date.now(); while (Date.now() - t < 3); return a + b; });
    assert.strictEqual(f(2, 3), 5); f(1, 1);
    assert.throws(() => brain.wrap('testnet', () => { throw new Error('boom'); })(), /boom/);
    const inf = brain.stats().inference.find((i) => i.model === 'testnet');
    assert.strictEqual(inf.calls, 3); assert.ok(inf.totalMs >= 4 && inf.lastMin.calls === 3 && inf.lastMin.shareOfWallPct >= 0, JSON.stringify(inf));
    assert.ok(brain.stats().process.rssMB > 10 && brain.stats().process.uptimeS >= 0);
    // the real policies are wrapped (their time is counted)
    brain.reset(); const P3 = require('../src/experts/move3/policy'), PR = require('../src/experts/route/policy'), PP = require('../src/experts/pit/policy');
    PP.choose(null, { mask: [0, 1, 1], feats: new Float32Array(0), glob: new Float32Array(0) });
    assert.ok(brain.stats().inference.some((i) => i.model === 'pit' && i.calls === 1), 'pit.choose counted'); assert.ok(typeof P3.act === 'function' && typeof PR.scores === 'function');
    // the router writes decide / step / run events
    brain.reset(); const R = require('../src/stack/router');
    const goal = { name: 'mine', args: { x: 5, y: 60, z: 5 } }, at = { x: 0, y: 60, z: 0 };
    let tries = 0;
    const deps = { bot: { username: 'Bot7', entities: {} }, w: {}, here: () => at, unmet: () => [], exec: async (n) => (n === 'mine' && tries++ === 0 ? { ok: false, reason: 'precondition_failed', detail: { unmet: [{ need: 'tool_held', item: 'iron_pickaxe' }] } } : { ok: true }) };
    const r = await R.run(deps, goal);
    assert.strictEqual(r.ok, true);
    const ev = brain.events({ bot: 'Bot7' }).map((e) => e.name);
    assert.deepStrictEqual(ev, ['decide', 'step:equip', 'run:mine'], ev.join());
    const dec = brain.events({ name: 'decide' })[0]; assert.deepStrictEqual(dec.detail.unmet, ['tool_held:iron_pickaxe']); assert.deepStrictEqual(dec.detail.steps, ['equip:iron_pickaxe']);
    assert.strictEqual(brain.events({ name: 'run' })[0].ok, true, 'name filter takes the prefix before the colon');
    // over HTTP
    const { WorkService } = require('../src/work/service'), { createConsole } = require('../src/work/web/server');
    const svc = new WorkService({ dataDir: fs.mkdtempSync(path.join(os.tmpdir(), 'brn-')), factory: () => { throw new Error('no bots'); }, envFactory: () => ({}), display: false });
    const { server } = createConsole({ service: svc }); await new Promise((res) => server.listen(0, '127.0.0.1', res)); const port = server.address().port;
    const call = (u, cookie) => new Promise((resolve, reject) => { http.get({ host: '127.0.0.1', port, path: u, headers: { host: `127.0.0.1:${port}`, ...(cookie ? { cookie } : {}) } }, (res) => { const b = []; res.on('data', (c) => b.push(c)); res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, json: (() => { try { return JSON.parse(Buffer.concat(b).toString()); } catch (_) { return null; } })() })); }).on('error', reject); });
    try {
        assert.strictEqual((await call('/api/brain')).status, 401, 'needs the session'); assert.strictEqual((await call('/api/metrics')).status, 401);
        const cookie = String((await call('/api/session')).headers['set-cookie']).split(';')[0];
        const b = await call('/api/brain?stats=1&bot=Bot7', cookie); assert.strictEqual(b.status, 200);
        assert.deepStrictEqual(b.json.events.map((e) => e.name), ['decide', 'step:equip', 'run:mine']); assert.ok(b.json.stats.experts.length && b.json.stats.process); assert.strictEqual(b.json.seq, brain.head());
        assert.strictEqual((await call(`/api/brain?since=${b.json.seq}`, cookie)).json.events.length, 0, 'nothing after the newest');
        for (const bad of ['bot=a', 'bot=x%20y', 'kind=other', 'name=A%20B', 'cid=zz', 'name=..%2F']) assert.strictEqual((await call(`/api/brain?${bad}`, cookie)).status, 400, bad);
        const mt = await call('/api/metrics', cookie); assert.strictEqual(mt.status, 200); assert.deepStrictEqual([mt.json.bots, mt.json.jobsRunning], [0, 0]); assert.strictEqual(mt.json.server, null, 'no RCON: no tick figure'); assert.ok(mt.json.process.rssMB > 10);
        assert.strictEqual((await call('/api/brain/x', cookie)).status, 404);
    } finally { server.close(); await svc.stop(); }
    console.log('test_brain_pure: ok'); process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
