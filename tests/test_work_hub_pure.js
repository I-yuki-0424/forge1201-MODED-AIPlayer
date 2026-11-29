'use strict';
// The one console (src/work/hub, owner 2026-11-29): two real world consoles behind one hub. The page and the world list; every request for a world under /w/<id>/ reaches that world only;
// no cookie, no login, no token towards the browser (writes carry X-Work and a same-host Origin instead); the hub's session with a world's console is re-made when that console forgot it
// (a restart); a world that is down is a 502 for itself and nothing else; CI and Snapshots come from the shared folders whatever the world; raw bodies and downloads pass through;
// a proxied request without Cloudflare Access, a foreign Host and every path outside /api/ are refused. Each with its control.
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), http = require('http');
const { EventEmitter } = require('events');
const { WorkService } = require('../src/work/service');
const { createConsole } = require('../src/work/web/server');
const { createHub } = require('../src/work/hub/server');
const { worldsOf } = require('../src/work/hub/main');

setTimeout(() => { console.error('test watchdog: still running after 60 s'); process.exit(2); }, 60000).unref();
let passed = 0;
async function test(name, fn) { await fn(); passed++; console.log(`  ok ${name}`); }
const tmp = (p) => fs.mkdtempSync(path.join(os.tmpdir(), p));
const listen = (srv) => new Promise((r) => srv.listen(0, '127.0.0.1', () => r(srv.address().port)));

(async () => {
    const factory = () => { const b = new EventEmitter(); Object.assign(b, { entity: { position: { x: 1, y: 70, z: 2 } }, inventory: { items: () => [], emptySlotCount: () => 30 } }); b.quit = () => {}; setTimeout(() => b.emit('spawn'), 5); return b; };
    const mk = () => new WorkService({ dataDir: tmp('hubw-'), factory, envFactory: () => ({}), display: false });
    const svcA = mk(), svcB = mk(), cA = createConsole({ service: svcA }), cB = createConsole({ service: svcB });
    const pA = await listen(cA.server), pB = await listen(cB.server);
    const ciDir = tmp('hubci-'), stuckDir = tmp('hubst-');
    fs.mkdirSync(path.join(ciDir, 'runs'));
    fs.writeFileSync(path.join(ciDir, 'history.jsonl'), JSON.stringify({ id: '1128-0034-c788e373', sha: 'c788e373', subject: 'TASK:20261125-075 fix: the tree pass never mines the block the body stands on; defensive: more', pass: 8, ran: 10, tests: [] }) + '\n');
    fs.mkdirSync(path.join(stuckDir, 'ci-1128-0034-c788e373-fixed'));
    fs.writeFileSync(path.join(stuckDir, 'ci-1128-0034-c788e373-fixed', 'index.json'), JSON.stringify({ run: 'ci-1128-0034-c788e373-fixed', events: [{ id: '001-stall-Bot1', cause: 'stall', bot: 'Bot1', t: 1000 }], byKind: { stall: ['001-stall-Bot1'] } }));
    const hub = createHub({ worlds: [{ id: 'creative', label: 'Creative', url: `http://127.0.0.1:${pA}` }, { id: 'survival', label: 'Survival', url: `http://127.0.0.1:${pB}` }], ciDir, stuckDir });
    const port = await listen(hub.server);
    const call = (method, url, { body, raw, headers = {}, host } = {}) => new Promise((resolve, reject) => {
        const data = raw !== undefined ? raw : body !== undefined ? JSON.stringify(body) : null;
        const h = { Host: host || `127.0.0.1:${port}`, ...(data !== null ? { 'Content-Type': raw !== undefined ? 'application/octet-stream' : 'application/json', 'Content-Length': Buffer.byteLength(data) } : {}), ...headers };
        const req = http.request({ host: '127.0.0.1', port, path: url, method, headers: h }, (res) => { const ch = []; res.on('data', (c) => ch.push(c)); res.on('end', () => { const buf = Buffer.concat(ch); let j = null; try { j = JSON.parse(buf.toString()); } catch (_) { /* binary */ } resolve({ status: res.statusCode, json: j, buf, headers: res.headers }); }); });
        req.on('error', reject); if (data !== null) req.write(data); req.end();
    });
    const W = { 'X-Work': '1' };

    await test('the page and the world list: both worlds up, the first is the default, nothing sets a cookie', async () => {
        const page = await call('GET', '/'); assert.strictEqual(page.status, 200); assert.ok(!page.buf.toString().includes('console.token') && !page.buf.toString().includes('id="token"'), 'no sign-in form on the page');
        assert.match(page.headers['content-security-policy'], /default-src 'none'/);
        const w = await call('GET', '/api/worlds'); assert.strictEqual(w.status, 200);
        assert.strictEqual(w.json.default, 'creative'); assert.deepStrictEqual(w.json.worlds.map((x) => [x.id, x.up, x.bots]), [['creative', true, 0], ['survival', true, 0]]);
        assert.strictEqual(w.headers['set-cookie'], undefined, 'stateless towards the browser');
        assert.strictEqual((await call('GET', '/work.js')).status, 200);
    });

    await test('a request for a world reaches that world only', async () => {
        const add = await call('POST', '/w/survival/api/bots', { body: { name: 'Bot1' }, headers: W }); assert.strictEqual(add.status, 200, JSON.stringify(add.json));
        const b = await call('GET', '/w/survival/api/state'), a = await call('GET', '/w/creative/api/state');
        assert.deepStrictEqual(b.json.bots.map((x) => x.name), ['Bot1']); assert.deepStrictEqual(a.json.bots, [], 'control: the other world has none');
        assert.deepStrictEqual((await call('GET', '/api/state')).json.bots, [], 'no prefix: the first world');
        const list = (await call('GET', '/api/worlds')).json.worlds;       // cached for 3 s: the counts may lag, the ids do not
        assert.deepStrictEqual(list.map((x) => x.id), ['creative', 'survival']);
    });

    await test('writes need X-Work and a same-host Origin; reads need nothing (there is no token)', async () => {
        assert.strictEqual((await call('POST', '/w/creative/api/bots', { body: { name: 'Hack1' } })).status, 403, 'no X-Work');
        assert.strictEqual((await call('POST', '/w/creative/api/bots', { body: { name: 'Hack1' }, headers: { ...W, Origin: 'http://evil.example' } })).status, 403, 'foreign Origin');
        assert.strictEqual((await call('POST', '/w/creative/api/bots', { body: { name: 'Hack1' }, headers: { 'X-Work': '0' } })).status, 403, 'wrong value');
        assert.deepStrictEqual((await call('GET', '/w/creative/api/state')).json.bots, [], 'the refused writes did nothing');
        assert.strictEqual((await call('POST', '/w/creative/api/bots', { body: { name: 'Ok1' }, headers: { ...W, Origin: `http://127.0.0.1:${port}` } })).status, 200, 'control: the same Origin');
        assert.strictEqual((await call('POST', '/w/creative/api/bots', { raw: 'name=x', headers: { ...W, 'Content-Type': 'text/plain' } })).status, 415, 'the console still refuses a form post');
        for (const u of ['/api/login', '/w/creative/api/login']) assert.ok([401, 403, 404].includes((await call('POST', u, { body: { token: 'x' }, headers: W })).status), `${u}: there is no login`);
    });

    await test('the hub re-makes its session when a world console restarts and forgets it', async () => {
        assert.strictEqual((await call('GET', '/w/creative/api/state')).status, 200);
        cA.sessions.clear();                                            // what a restart of the console does
        const r = await call('GET', '/w/creative/api/state'); assert.strictEqual(r.status, 200, 'one transparent retry'); assert.ok(Array.isArray(r.json.bots));
        cA.sessions.clear(); assert.strictEqual((await call('POST', '/w/creative/api/bots', { body: { name: 'Ok2' }, headers: W })).status, 200, 'a write too');
    });

    await test('raw bodies and downloads pass through byte for byte, to the chosen world only', async () => {
        const g = await call('POST', '/w/creative/api/structures/generate', { body: { kind: 'box', params: { w: 3, h: 3, d: 3, block: 'stone' }, as: 'cube' }, headers: W }); assert.strictEqual(g.json.blocks, 27);
        const dl = await call('GET', '/w/creative/api/structures/cube/download'); assert.strictEqual(dl.status, 200); assert.ok(dl.buf.length > 20); assert.match(dl.headers['content-disposition'], /cube\.nbt/);
        const up = await call('POST', '/w/survival/api/structures/cube2', { raw: dl.buf, headers: W }); assert.strictEqual(up.status, 200, JSON.stringify(up.json));
        const dl2 = await call('GET', '/w/survival/api/structures/cube2/download'); assert.strictEqual(dl2.buf.length > 20, true);
        assert.ok(!(await call('GET', '/w/creative/api/structures')).json.some((s) => s.name === 'cube2'), 'control: not in the first world');
    });

    await test('CI and Snapshots come from the shared folders, named, whichever world is chosen; read only', async () => {
        const runs = (await call('GET', '/api/ci/runs')).json.runs; assert.strictEqual(runs.length, 1); assert.strictEqual(runs[0].name, 'T075 fix: the tree pass never mines the block the body stands on');
        const one = (await call('GET', '/api/ci/run/1128-0034-c788e373'));
        assert.strictEqual(one.status, 404, 'no record file for it');
        const st = (await call('GET', '/api/stuck/runs')).json.runs; assert.strictEqual(st.length, 1);
        assert.strictEqual(st[0].title, 'CI · T075 fix: the tree pass never mines the block the body stands on · fixed seed'); assert.deepStrictEqual(st[0].ci, { id: '1128-0034-c788e373', kind: 'fixed', why: '', label: '' }); assert.ok(st[0].bytes > 0);
        assert.strictEqual((await call('POST', '/api/ci/runs', { body: {}, headers: W })).status, 405, 'read only');
        assert.strictEqual((await call('GET', '/api/stuck/run/..%2F..')).status, 404); assert.strictEqual((await call('GET', '/api/ci/history.jsonl')).status, 404);
    });

    await test('a world that is down is a 502 for itself and the list says so; the other world goes on', async () => {
        await new Promise((r) => cB.server.close(r)); cB.server.closeAllConnections && cB.server.closeAllConnections();
        const dead = await call('GET', '/w/survival/api/state'); assert.strictEqual(dead.status, 502); assert.match(dead.json.error, /survival.*not reachable/);
        await new Promise((r) => setTimeout(r, 3100));                  // the world list is cached for 3 s
        const w = (await call('GET', '/api/worlds')).json.worlds; assert.deepStrictEqual(w.map((x) => [x.id, x.up]), [['creative', true], ['survival', false]]);
        assert.strictEqual((await call('GET', '/w/creative/api/state')).status, 200, 'control: the first world is fine');
    });

    await test('closed: proxied requests need Access, a foreign Host is refused, nothing outside /api/ is forwarded, bad world ids are not worlds', async () => {
        for (const hd of [{ 'cf-ray': 'abc' }, { 'x-forwarded-for': '1.2.3.4' }, { 'cf-access-jwt-assertion': 'a.b.c' }]) { assert.strictEqual((await call('GET', '/api/worlds', { headers: hd })).status, 403, JSON.stringify(hd)); assert.strictEqual((await call('GET', '/', { headers: hd })).status, 403); }
        assert.strictEqual((await call('GET', '/api/worlds', { host: 'evil.example' })).status, 421);
        for (const u of ['/w/creative/etc/passwd', '/w/creative/', '/w/creative', '/w/CREATIVE/api/state', '/w/nope/api/state', '/../../package.json', '/etc/passwd', '/w/creative/api/../../x']) {
            const r = await call('GET', u); assert.ok([404, 400].includes(r.status), `${u}: ${r.status}`);
        }
    });

    await test('Cloudflare Access on the public name: no assertion 403, a valid one is the whole sign-in (no token, no session of the browser)', async () => {
        const access = { verify: async (t) => (t === 'good' ? { email: 'owner@example.com' } : null) };
        const h2 = createHub({ worlds: [{ id: 'creative', label: 'Creative', url: `http://127.0.0.1:${pA}` }], access, publicHost: 'bots.example.com', ciDir, stuckDir });
        const p2 = await listen(h2.server);
        const c2 = (hd) => new Promise((resolve, reject) => { http.get({ host: '127.0.0.1', port: p2, path: '/w/creative/api/state', headers: hd }, (res) => { res.resume(); res.on('end', () => resolve(res.statusCode)); }).on('error', reject); });
        assert.strictEqual(await c2({ Host: 'bots.example.com' }), 403); assert.strictEqual(await c2({ Host: 'bots.example.com', 'Cf-Access-Jwt-Assertion': 'bad' }), 403);
        assert.strictEqual(await c2({ Host: 'bots.example.com', 'Cf-Access-Jwt-Assertion': 'good' }), 200, 'control');
        h2.server.close();
    });

    await test('configuration: bad world lists are refused', () => {
        const bad = (worlds) => assert.throws(() => createHub({ worlds }), /hub:/);
        bad([]); bad([{ id: 'A b', url: 'http://x:1' }]); bad([{ id: 'a', url: 'http://x:1' }, { id: 'a', url: 'http://y:1' }]); bad([{ id: 'a', url: 'https://x:1' }]); bad([{ id: 'a', url: 'nope' }]);
        assert.strictEqual(worldsOf({ HUB_WORLDS: '[{"id":"a","url":"http://x:1"}]' })[0].id, 'a'); assert.throws(() => worldsOf({ HUB_WORLDS: '{' }), /JSON array/);
    });

    hub.server.close(); cA.server.close(); await svcA.stop(); await svcB.stop();
    console.log(`test_work_hub_pure: ${passed} ok`); process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
