'use strict';
// The harness's game clock (TASK-20261201-087, docs/proposed/bot-rust/harness-clock.md): scripts/t26/clock.js on a real server (world age, interpolation, the wall floor and the game
// floor of a wait, the guard) and scripts/sim/front/follow.js (the harness clock that follows the Rust host: clock events move it, grants only when nothing is in flight,
// the smaller of the two connections' times, the stand-in driver when the host goes away) against a fake host on a unix socket.
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), net = require('net');
const { serverClock, makeClock, ageOf } = require('../scripts/t26/clock');
const wallTimeout = global.setTimeout;

async function test(name, fn) { console.log(`--- test: ${name} ---`); await fn(); console.log('[OK]'); }

/** A fake wall clock and a fake server age: `step(ms)` moves wall time; the server ticks `rate` game ms per wall ms. */
function fakeWorld(rate = 1, period = 1000) {
    const w = { wall: 0, game: 0, rate, frozen: false };
    w.age = () => Math.floor(Math.floor(w.game / period) * period / 50);     // the server sends the age every `period` game ms
    w.step = (ms) => { w.wall += ms; if (!w.frozen) w.game += ms * w.rate; };
    return w;
}

(async () => {
    await test('ageOf reads the largest age of the online bots, null without one', async () => {
        const bots = new Map([['a', { bot: { time: { age: 100 } } }], ['b', { bot: { time: { age: 140 } } }], ['c', { bot: null }], ['d', { bot: { time: { age: null } } }]]);
        assert.strictEqual(ageOf({ bots }), 140);
        assert.strictEqual(ageOf({ bots: new Map() }), null);
        assert.strictEqual(ageOf(null), null);
    });

    await test('server clock: world age x 50, interpolated between updates, at most one period ahead, never back', async () => {
        const w = fakeWorld(1);
        const c = serverClock(() => w.age(), { wall: () => w.wall, rate0: () => 1 });
        assert.strictEqual(c.now(), 0);
        w.step(400); assert.strictEqual(c.now(), 400);           // between updates: wall x rate
        w.step(700); assert.strictEqual(c.now(), 1000);          // the update of 1000 is seen when sampled (here, 100 ms after it came)
        w.step(100); assert.strictEqual(c.now(), 1100);
        w.frozen = true; w.step(5000);
        assert.ok(c.now() <= 1000 + 1000 + 1e-9, `capped one period ahead: ${c.now()}`);
        const before = c.now(); w.frozen = false; w.step(10); assert.ok(c.now() >= before, 'monotonic');
    });

    await test('limit and timeout (unit clock): game time on a fast server, the wall time as the guard', async () => {
        const w = fakeWorld(4);
        const c = makeClock({ wall: () => w.wall, wait: async (ms) => { w.step(ms); }, rate0: () => 4, log: () => {} });
        c.attach({ bots: new Map([['a', { bot: { time: { get age() { return w.age(); } } } }]]) });
        const lim = c.limit(60000);
        w.step(14000); assert.ok(!lim.over(), `56 game s: ${lim.gameMs()}`);
        w.step(2000); assert.ok(lim.over(), `64 game s after 16 wall s at 4x: ${lim.gameMs()}`);
        w.frozen = true; const l2 = c.limit(10000); w.step(9999); assert.ok(!l2.over()); w.step(1); assert.ok(l2.over(), 'a frozen world ends at the wall guard');
        w.frozen = false; const t0 = w.wall;
        assert.strictEqual(await c.timeout(new Promise(() => {}), 8000, 'timeout'), 'timeout');
        assert.ok(w.wall - t0 <= 3000, `8 game s at 4x in ${w.wall - t0} wall ms`);
        assert.strictEqual(await c.timeout(Promise.resolve(7), 8000, 'timeout'), 7);
    });

    await test('server clock: the rate is measured once two updates are 2 s apart (a 3x server)', async () => {
        const w = fakeWorld(3);
        const c = serverClock(() => w.age(), { wall: () => w.wall, rate0: () => 1 });
        for (let i = 0; i < 40; i++) { w.step(100); c.now(); }
        assert.ok(Math.abs(c.rate() - 3) < 0.4, `rate ${c.rate()}`);
    });

    // makeClock on a real server: a fake service whose bot's age is the fake world's; the clock's own waits move the fake wall
    const realServerClock = (w) => {
        const svc = { bots: new Map([['b', { bot: { time: { get age() { return w.age(); } } } }]]) };
        const logs = [];
        const c = makeClock({ wall: () => w.wall, wait: async (ms) => { w.step(ms); }, rate0: () => 1, log: (m) => logs.push(m) });
        c.attach(svc);
        return { c, logs };
    };

    await test('a wait on a real server at its rate: exactly its wall time (as before the change)', async () => {
        for (const rate of [1, 3, 4]) {
            const w = fakeWorld(rate); const { c } = realServerClock(w);
            for (let i = 0; i < 30; i++) w.step(100);
            const w0 = w.wall; await c.sleep(2500);
            assert.strictEqual(w.wall - w0, 2500, `rate ${rate}: ${w.wall - w0}`);
            assert.strictEqual(c.kind, 'server');
        }
    });

    await test('a wait on a server that falls behind lasts until its game time has passed', async () => {
        const w = fakeWorld(0.5); const { c } = realServerClock(w);
        for (let i = 0; i < 40; i++) w.step(100);
        const w0 = w.wall, g0 = w.game; await c.sleep(3000);
        assert.ok(w.game - g0 >= 3000 - 1000, `game ${w.game - g0}`);         // within one update period of the server's own count
        assert.ok(w.wall - w0 >= 4000, `wall ${w.wall - w0}`);
    });

    await test('a frozen server (tick freeze): once the age has stood still 5 s, a wait is its wall time (no 10x guard per wait)', async () => {
        const w = fakeWorld(1); const { c, logs } = realServerClock(w);
        for (let i = 0; i < 30; i++) w.step(100);
        w.frozen = true; for (let i = 0; i < 20; i++) { w.step(100); c.now(); }       // past the one period the clock may run ahead of the last update
        let w0 = w.wall; await c.sleep(1000);
        assert.ok(w.wall - w0 >= 3000 && w.wall - w0 <= 3100, `first wait: until the age stood still 5 s: ${w.wall - w0}`);
        w0 = w.wall; await c.sleep(1000);
        assert.ok(w.wall - w0 >= 1000 && w.wall - w0 <= 1100, `later waits: their wall time: ${w.wall - w0}`);
        assert.strictEqual(c.guards, 0); assert.strictEqual(logs.length, 1); assert.ok(/stands still/.test(logs[0]));
        // the game goes on again (tick unfreeze): game time counts again
        w.frozen = false; for (let i = 0; i < 30; i++) w.step(100);
        w0 = w.wall; await c.sleep(2000);
        assert.strictEqual(w.wall - w0, 2000);
    });

    await test('no bot reports an age: plain wall time', async () => {
        const w = { wall: 0 };
        const c = makeClock({ wall: () => w.wall, wait: async (ms) => { w.wall += ms; }, rate0: () => 1, log: () => {} });
        await c.sleep(1234); assert.strictEqual(w.wall, 1234);
    });

    // ---- follow.js against a fake host (this installs the virtual clock for the rest of this process: last) ----
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'clock-')), sockPath = path.join(dir, 'h.sock');
    const host = { t: 0, grants: [], conns: [], lines: [] };
    const server = net.createServer((s) => {
        host.conns.push(s); let buf = '';
        s.setEncoding('utf8');
        s.on('data', (d) => {
            buf += d; let k;
            while ((k = buf.indexOf('\n')) >= 0) {
                const v = JSON.parse(buf.slice(0, k)); buf = buf.slice(k + 1); host.lines.push(v);
                if (v.m === 'clock') { if (v.a.until) host.grants.push(v.a.until); s.write(JSON.stringify({ id: v.id, ok: true, r: { t: host.t, follow: true } }) + '\n'); }
            }
        });
    });
    await new Promise((r) => server.listen(sockPath, r));
    const emit = (t, ext) => { host.t = t; for (const s of host.conns) s.write(JSON.stringify({ ev: 'clock', d: ext ? { t, ext } : { t } }) + '\n'); };
    // the simulator's TCP game port for an outside client (place_c's sharing bot; unit pcdet): follow.js counts sockets to SIM_GAME_PORT
    const gameConns = [], game = net.createServer((s) => gameConns.push(s));
    await new Promise((r) => game.listen(0, '127.0.0.1', r));
    process.env.SIM_GAME_PORT = `127.0.0.1:${game.address().port}`;
    const realWait = (ms) => new Promise((r) => wallTimeout(r, ms));         // wall time (the clock below replaces the global timers)
    const { follow } = require('../scripts/sim/front/follow');
    const f = follow({ socket: sockPath, speed: 20, log: () => {} });
    const { RemoteWorkService } = require('../src/work/service/remote');
    const settle = () => realWait(30);

    // a timer's due is the clock's time + its delay, and the clock's time includes the wall ms since the last step (below 50: front/clock.js's sub-step), so dues are
    // checked against the tick they fall in
    const tick = (x) => Math.ceil(x / 50) * 50;

    await test('follow: the harness clock moves only with the host, and timers fire at the host\'s game time', async () => {
        await settle();
        assert.strictEqual(f.clk.game, 0);
        const fired = []; setTimeout(() => fired.push(Date.now()), 1000);
        await realWait(80);
        assert.deepStrictEqual(fired, [], 'no host time, no timer (whatever the wall clock does)');
        emit(950); await settle();
        assert.deepStrictEqual(fired, []);
        emit(1050); await settle();
        assert.strictEqual(fired.length, 1);
        assert.strictEqual(f.clk.game, 1050);
    });

    await test('follow: a parked harness grants its next timer; a request in flight withholds the grant', async () => {
        host.grants.length = 0;
        let done = false; setTimeout(() => { done = true; }, 2000);
        const g1 = tick(f.clk.nextDue());
        await settle();
        assert.ok(g1 === 3050 || g1 === 3100, `due ${g1}`);
        assert.deepStrictEqual(host.grants, [g1], `grant to the timer's tick: ${host.grants}`);
        // a request in flight (RemoteWorkService._call is counted): a new timer does not bring a grant until it is answered
        const svc = Object.create(RemoteWorkService.prototype); Object.assign(svc, { _closed: false, _id: 0, _pending: new Map(), _queue: [], _sock: null });
        const p = svc._call('status', {});
        assert.strictEqual(f.inflight, 1);
        host.grants.length = 0; setTimeout(() => {}, 500); const g2 = tick(f.clk.nextDue()); await settle();
        assert.deepStrictEqual(host.grants, [], 'nothing granted while a request is in flight');
        svc._pending.get(1).resolve({}); await p; await settle();
        assert.strictEqual(f.inflight, 0);
        assert.deepStrictEqual(host.grants, [g2], `granted again once answered: ${host.grants}`);
        emit(g2); await settle(); assert.ok(!done); emit(g1); await settle();
        assert.ok(done);
    });

    await test('follow: with the service\'s connection attached the clock waits for the slower of the two', async () => {
        const t0 = f.clk.game, fired = []; setTimeout(() => fired.push(1), 500);
        const due = tick(f.clk.nextDue());
        process.emit('aipbot:clock', t0 + 100);                            // the service's connection has read up to here
        emit(due + 100); await settle();
        assert.strictEqual(f.clk.game, t0 + 100); assert.deepStrictEqual(fired, []);
        process.emit('aipbot:clock', due + 100); await settle();
        assert.strictEqual(f.clk.game, due + 100); assert.deepStrictEqual(fired, [1]);
        process.emit('aipbot:clock', null);                                // the service's connection closed
    });

    await test('follow: after an event the harness may act on, no grant until the service\'s connection has handled it', async () => {
        process.emit('aipbot:clock', f.clk.game);                          // attached again
        host.grants.length = 0;
        for (const s of host.conns) s.write(JSON.stringify({ ev: 'cmd', d: { name: 'B', cmd: { status: 'ok' } } }) + '\n');
        setTimeout(() => {}, 700); await settle();
        assert.deepStrictEqual(host.grants, [], 'withheld: the service has not read the event yet');
        process.emit('aipbot:act'); await settle();
        assert.strictEqual(host.grants.length, 1, `granted once it has: ${host.grants}`);
        emit(host.grants[0]); process.emit('aipbot:clock', host.grants[0]); await settle();
        process.emit('aipbot:clock', null);
    });

    await test('follow: with an outside client, no grant until the host connection\'s clock event of the current time (its counts) is in', async () => {
        // unit pcdet: the service's connection moved the clock to t, the harness acted and granted with the counts of t-1 from its own
        // connection; what the server sent the client at t was then read and answered during the grant, at a wall-time tick
        const t0 = f.clk.game, c = net.connect(game.address().port, '127.0.0.1');
        await new Promise((r) => c.once('connect', r));
        emit(t0, [1, 0, 0, 0]); await settle();
        process.emit('aipbot:clock', t0); await settle();                  // the service's connection attached at t0
        host.grants.length = 0;
        process.emit('aipbot:clock', t0 + 50);                             // the service's connection is at t0 + 50, the host connection at t0
        setTimeout(() => {}, 1000); await settle();                        // the harness's next timer: a grant to it would go out now
        assert.strictEqual(f.clk.game, t0 + 50);
        assert.deepStrictEqual(host.grants, [], `no grant on the counts of t0: ${host.grants}`);
        emit(t0 + 50, [1, 0, 0, 0]); await settle();                       // its clock event of t0 + 50, nothing new for the client
        assert.strictEqual(host.grants.length, 1, `granted once the counts of t0 + 50 are in: ${host.grants}`);
        emit(host.grants[0], [1, 0, 0, 0]); process.emit('aipbot:clock', host.grants[0]); await settle();
        // one tick's bytes that cross the socket in two reads reach the client as one data event, once all of them are in
        const reads = []; c.on('data', (b) => reads.push(b.toString()));
        const t1 = f.clk.game + 50;
        emit(t1, [1, 0, 0, 4]); process.emit('aipbot:clock', t1); await settle();
        gameConns[0].write('ab'); await settle();
        assert.deepStrictEqual(reads, [], 'half of the tick\'s bytes: nothing handed over yet');
        gameConns[0].write('cd'); await settle();
        assert.deepStrictEqual(reads, ['abcd'], `one data event: ${JSON.stringify(reads)}`);
        process.emit('aipbot:clock', null); c.destroy(); game.close(); await settle();
    });

    await test('follow: when the host goes away the clock runs on by itself (a test fails, it does not hang)', async () => {
        const g0 = f.clk.game, fired = []; setTimeout(() => fired.push(1), 1000);
        for (const s of host.conns) s.destroy();
        await realWait(250);
        assert.ok(f.clk.game > g0, `moved on: ${f.clk.game}`);
        assert.deepStrictEqual(fired, [1]);
    });

    server.close(); fs.rmSync(dir, { recursive: true, force: true });
    console.log('all clock tests passed');
    process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
