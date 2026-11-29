'use strict';
// The bots of a test harness on a world's console (src/debug/harness_feed.js, owner 2026-11-30): the harness writes a roster and its brain events to a folder, the console reads it read-only,
// lists the bots while the heartbeat is fresh and merges the events into its trace tagged `src`. Each with its negative control: a stale or ended roster is not listed, a malformed line or roster
// is dropped, an oversized file is read only at its tail, a symbolic link is refused, a harness bot is a bot (not a player) yet no control reaches it, a bad `src` filter is a 400.
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), http = require('http');
const brain = require('../src/debug/brain');
const F = require('../src/debug/harness_feed');

const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 'hfeed-'));
const now = Date.now();
const roster = (o = {}) => JSON.stringify({ v: 1, run: 'r1-42', script: 'build_t.js', pid: 42, world: 3, started: now - 60000, at: now - 1000, ended: false, bots: [{ name: 'Build1', state: 'online', job: 'j1', cmd: null, cmdStatus: null }], ...o });
const ev = (o = {}) => JSON.stringify({ t: now - 500, kind: 'expert', name: 'walk', bot: 'Build1', ok: true, skip: false, reason: null, ms: 12.5, cid: 'w3', detail: { to: [1, 2, 3] }, ...o });

(async () => {
    // --- parsing: closed patterns
    assert.strictEqual(F.parseRoster(roster(), now).bots[0].name, 'Build1');
    for (const bad of [roster({ v: 2 }), roster({ run: '../x' }), roster({ pid: -1 }), roster({ at: now + 3600000 }), roster({ bots: 'x' }), '{', 'x'.repeat(70000), roster({ script: 'a b' })]) assert.strictEqual(F.parseRoster(bad, now), null, bad.slice(0, 60));
    assert.deepStrictEqual(F.parseRoster(roster({ bots: [{ name: 'ok_1', state: 'online' }, { name: 'a', state: 'online' }, { name: 'Bad<x>', state: 'online' }, { name: 'Ok2', state: 'dancing' }] }), now).bots.map((b) => b.name), ['ok_1'], 'a bad bot entry is dropped alone');
    assert.strictEqual(F.parseEvent(ev(), now).name, 'walk');
    for (const bad of [ev({ kind: 'shell' }), ev({ name: '<script>' }), ev({ bot: 'x y' }), ev({ ok: 'yes' }), ev({ ms: -1 }), ev({ ms: 'NaN' }), ev({ cid: 'zz' }), ev({ t: now - 2 * 86400000 }), ev({ reason: 'a\nb' }), ev({ detail: { s: 'x'.repeat(2000) } }), ev({ detail: 'str' }), '[1]', 'not json', ev().slice(0, -2), 'x'.repeat(5000)])
        assert.strictEqual(F.parseEvent(bad, now), null, bad.slice(0, 60));

    // --- the reader: fresh / stale / ended rosters, malformed lines, symlinks
    const base = tmp(), got = [];
    const mk = (name, r, lines) => { fs.mkdirSync(path.join(base, name)); fs.writeFileSync(path.join(base, name, 'roster.json'), r); if (lines) fs.writeFileSync(path.join(base, name, 'events.jsonl'), lines.join('\n') + '\n'); };
    mk('r1-42', roster(), [ev(), 'garbage {', ev({ name: 'nav', ok: false, reason: 'stuck' }), ev({ kind: 'evil' })]);
    mk('old-7', roster({ run: 'old-7', pid: 7, at: now - 45000, bots: [{ name: 'Stale1', state: 'online' }] }), [ev({ bot: 'Stale1' })]);
    mk('end-8', roster({ run: 'end-8', pid: 8, ended: true, bots: [{ name: 'Ended1', state: 'online' }] }), null);
    mk('bad-9', '{"v":1,', null);
    fs.mkdirSync(path.join(base, 'lnk-1')); fs.writeFileSync(path.join(base, 'lnk-1', 'roster.json'), roster({ run: 'lnk-1', bots: [{ name: 'Link1', state: 'online' }] }));
    const secret = path.join(tmp(), 'secret.jsonl'); fs.writeFileSync(secret, ev({ bot: 'Secret1' }) + '\n'); fs.symlinkSync(secret, path.join(base, 'lnk-1', 'events.jsonl'));
    fs.symlinkSync(path.join(base, 'r1-42'), path.join(base, 'alias-1'));                   // a linked folder is not a run
    const feed = new F.HarnessFeed({ dir: base, ingest: (e, src) => got.push({ ...e, src }) });
    const listed = feed.bots(now).map((b) => b.name).sort();
    assert.deepStrictEqual(listed, ['Build1', 'Link1'], `fresh only (stale, ended, malformed are not listed): ${listed}`);
    assert.deepStrictEqual(got.map((e) => `${e.src}/${e.name}/${e.ok}`).sort(), ['h:old-7/walk/true', 'h:r1-42/nav/false', 'h:r1-42/walk/true'], 'valid lines kept, malformed dropped (a stale run\'s events still merge: only its bots are not listed)');
    assert.ok(!got.some((e) => e.bot === 'Secret1'), 'a symbolic link is not followed');
    assert.strictEqual(feed.dropped, 2, 'the two malformed lines counted');
    assert.deepStrictEqual(feed.bots(now, new Set(['Build1'])).map((b) => b.name), ['Link1'], "the console's own bot wins a name clash");
    assert.strictEqual(feed.bots(now + 31000).length, 0, 'heartbeat older than 30 s: not listed');
    // incremental: only what was added; a line without its newline waits
    got.length = 0; const evf = path.join(base, 'r1-42', 'events.jsonl');
    fs.appendFileSync(evf, ev({ name: 'move3' }) + '\n' + ev({ name: 'route' }).slice(0, 20));
    feed.poll(now + 5000, true); assert.deepStrictEqual(got.map((e) => e.name), ['move3'], 'only the new complete line');
    fs.appendFileSync(evf, ev({ name: 'route' }).slice(20) + '\n'); feed.poll(now + 6000, true); assert.deepStrictEqual(got.map((e) => e.name), ['move3', 'route'], 'the rest of the line on the next poll');
    feed.poll(now + 7000, true); assert.strictEqual(got.length, 2, 'nothing new: nothing read');
    got.length = 0; feed.poll(now + 7500); assert.strictEqual(got.length, 0, 'polled at most every 2 s');
    // rotation: a new file is read from its start
    fs.renameSync(evf, `${evf}.1`); fs.writeFileSync(evf, ev({ name: 'legs' }) + '\n'); feed.poll(now + 9000, true); assert.deepStrictEqual(got.map((e) => e.name), ['legs'], 'rotated file read anew');

    // --- an oversized file is read only at its tail, at most maxEvents per poll
    const big = tmp(); fs.mkdirSync(path.join(big, 'big-1')); fs.writeFileSync(path.join(big, 'big-1', 'roster.json'), roster({ run: 'big-1' }));
    const lines = []; for (let i = 0; i < 20000; i++) lines.push(ev({ name: `n${i}` }));
    fs.writeFileSync(path.join(big, 'big-1', 'events.jsonl'), lines.join('\n') + '\n');
    const size = fs.statSync(path.join(big, 'big-1', 'events.jsonl')).size; assert.ok(size > 2e6, `the file is big: ${size}`);
    const g2 = [], f2 = new F.HarnessFeed({ dir: big, tail: 64 * 1024, maxEvents: 100, ingest: (e) => g2.push(e.name) });
    f2.poll(now, true);
    assert.strictEqual(g2.length, 100, 'capped per poll'); assert.strictEqual(g2[g2.length - 1], 'n19999', 'the newest kept');
    const st = { ino: null, off: 0 }, tailLines = F.readNew(path.join(big, 'big-1', 'events.jsonl'), st, 64 * 1024);
    assert.ok(tailLines.length < 64 * 1024 / 100 && tailLines.length > 100, `only the tail read: ${tailLines.length} lines`); assert.ok(tailLines.every((l) => F.parseEvent(l, now)), 'the cut first line is dropped, never parsed half');
    assert.strictEqual(st.off, size, 'the offset is at the end'); assert.strictEqual(F.readNew(path.join(big, 'big-1', 'events.jsonl'), st, 64 * 1024).length, 0);

    // --- the writer: roster + events, read back by the reader into the brain trace (tagged, not passed back to the taps)
    brain.reset();
    const fakeSvc = { bots: new Map([['Work1', { name: 'Work1', state: 'online', job: 'j2', cmd: { name: 'mine', status: 'running' } }], ['Gone1', { name: 'Gone1', removed: true }]]) };
    const wbase = tmp(); fs.mkdirSync(path.join(wbase, 'ancient-1')); fs.writeFileSync(path.join(wbase, 'ancient-1', 'roster.json'), '{}'); fs.utimesSync(path.join(wbase, 'ancient-1', 'roster.json'), new Date(now - 7200000), new Date(now - 7200000));
    const w = F.startFeed(fakeSvc, { base: wbase, run: 'r x/1', script: 'build_t.js', world: 3, everyMs: 60000, flushMs: 60000, maxFile: 4096 });
    assert.ok(!fs.existsSync(path.join(wbase, 'ancient-1')), 'a stale run folder is pruned');
    assert.ok(/^r_x_1-\d+$/.test(path.basename(w.dir)), path.basename(w.dir));
    brain.record({ kind: 'expert', name: 'walk', bot: 'Work1', ok: false, reason: 'stuck: "no way"\n', ms: 3, cid: 'w1', detail: { a: 1 } });
    brain.record({ kind: 'router', name: 'run:mine', bot: 'Work1', ok: true, ms: 1 });
    w.flush();
    for (let i = 0; i < 60; i++) brain.record({ kind: 'expert', name: 'nav', bot: 'Work1', ok: true, ms: 1, detail: { pad: 'x'.repeat(40) } });
    w.flush(); assert.ok(fs.existsSync(path.join(w.dir, 'events.jsonl.1')), 'rotated past maxFile');
    brain.reset();
    const rf = new F.HarnessFeed({ dir: wbase }); const hb = rf.bots(Date.now());
    assert.deepStrictEqual(hb.map((b) => [b.name, b.job, b.cmd, b.cmdStatus, b.script]), [['Work1', 'j2', 'mine', 'running', 'build_t.js']], JSON.stringify(hb));
    const merged = brain.events({ limit: 500 }); assert.ok(merged.length >= 1 && merged.every((e) => e.src === `h:${path.basename(w.dir)}` && e.name === 'nav'), `the current file merged, tagged: ${merged.length}`);
    let tapped = 0; const untap = brain.tap(() => tapped++); brain.ingest(F.parseEvent(ev(), Date.now()), 'h:x'); untap(); assert.strictEqual(tapped, 0, 'an ingested event is not passed to the taps (no echo)');
    // the folded reason of the first file is valid for the reader
    const first = fs.readFileSync(path.join(w.dir, 'events.jsonl.1'), 'utf8').split('\n').filter(Boolean).map((l) => F.parseEvent(l, Date.now()));
    assert.ok(first.length && first.every(Boolean), 'every written line is accepted by the reader'); assert.strictEqual(first[0].reason, 'stuck: _no way__');
    w.stop(); assert.strictEqual(new F.HarnessFeed({ dir: wbase }).bots(Date.now()).length, 0, 'a stopped harness (ended) is not listed');

    // --- in the console: a harness bot is a bot, not a player; listed in the state; its events in /api/brain; no control reaches it
    brain.reset();
    const { WorkService } = require('../src/work/service'), { createConsole } = require('../src/work/web/server');
    const hdir = tmp();
    fs.mkdirSync(path.join(hdir, 'r1-42')); fs.writeFileSync(path.join(hdir, 'r1-42', 'roster.json'), roster({ at: Date.now() - 1000 })); fs.writeFileSync(path.join(hdir, 'r1-42', 'events.jsonl'), ev({ t: Date.now() - 200 }) + '\n');
    const rcon = { command: async (c) => (c === 'list' ? 'There are 2 of a max of 20 players online: Build1, Owner' : c.startsWith('data get entity') ? 'no data' : '') };
    const svc = new WorkService({ dataDir: tmp(), factory: () => { throw new Error('no bots'); }, envFactory: () => ({}), display: false, rcon, harness: new F.HarnessFeed({ dir: hdir }) });
    const ps = await svc.players();
    assert.deepStrictEqual(ps.map((p) => [p.name, p.bot, p.harness || null]), [['Build1', true, 'r1-42'], ['Owner', false, null]], JSON.stringify(ps));
    assert.deepStrictEqual(svc.status().harness.map((b) => b.name), ['Build1']); assert.deepStrictEqual(svc.status().bots, [], 'not in the console\'s own roster');
    assert.throws(() => svc.removeBot('Build1'), /no bot/, 'no control action on a harness bot');
    const { server } = createConsole({ service: svc }); await new Promise((res) => server.listen(0, '127.0.0.1', res)); const port = server.address().port;
    const call = (u, cookie) => new Promise((resolve, reject) => { http.get({ host: '127.0.0.1', port, path: u, headers: { host: `127.0.0.1:${port}`, ...(cookie ? { cookie } : {}) } }, (res) => { const b = []; res.on('data', (c) => b.push(c)); res.on('end', () => resolve({ status: res.statusCode, json: (() => { try { return JSON.parse(Buffer.concat(b).toString()); } catch (_) { return null; } })(), headers: res.headers })); }).on('error', reject); });
    try {
        const cookie = String((await call('/api/session')).headers['set-cookie']).split(';')[0];
        const b = await call('/api/brain?bot=Build1', cookie); assert.strictEqual(b.status, 200);
        assert.deepStrictEqual(b.json.events.map((e) => [e.name, e.src]), [['walk', 'h:r1-42']]); assert.ok(b.json.bots.includes('Build1')); assert.deepStrictEqual(b.json.harness, [{ name: 'Build1', run: 'r1-42', src: 'h:r1-42' }]);
        assert.strictEqual((await call('/api/brain?cid=w3&src=h:r1-42', cookie)).json.events.length, 1, 'a harness walk by its cid and src');
        assert.strictEqual((await call('/api/brain?cid=w3', cookie)).json.events.length, 0, "a cid alone is this console's own (cids are per process)");
        for (const bad of ['src=x', 'src=h:..%2F', 'src=h:a%20b']) assert.strictEqual((await call(`/api/brain?${bad}`, cookie)).status, 400, bad);
        assert.strictEqual((await call('/api/brain', null)).status, 401, 'still behind the session');
    } finally { server.close(); await svc.stop(); }
    console.log('test_work_harness_feed_pure: ok');
})().catch((e) => { console.error(e); process.exit(1); });
