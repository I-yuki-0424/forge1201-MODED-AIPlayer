'use strict';
// The live CI of 2026-12-09 (TASK-20261208-094, B4, docs/proposed/sim-real/B4-RESULT.md): tags, place_b and container_b crashed 'reading x of null' at their first
// position read. The path, modelled here without a server: open() saw the bot on the server (serverHas), started ServerReplay's `replay start` WITHOUT awaiting it and
// returned; the first `replay start` on a new world held the server thread longer than the client's 30 s read timeout, so the bot dropped (and reconnected a moment
// later); the test's `posOf` went over the same RCON link, one command at a time, so it ran only after the start had answered, while the bot was off the server: null.
// lib.js replaySettled (called by open()) waits for the start and then for the server to have every bot again.
const assert = require('assert');
const T = require('../scripts/t26/lib');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A test world in miniature: one RCON link that runs one command at a time, a bot that drops while the server thread is held by the first `replay start`. */
function world({ stallMs = 120, dropAt = 80, backAfter = 60, name = 'Tag9' } = {}) {
    let online = true, queue = Promise.resolve();
    const S = {
        cmd(c) {
            const run = async () => {
                if (/^replay start players /.test(c)) {
                    // the stall: the client's read timeout ends the connection inside it; the host reconnects after its back-off
                    setTimeout(() => { online = false; setTimeout(() => { online = true; }, stallMs - dropAt + backAfter); }, dropAt);
                    await sleep(stallMs);
                    return 'Successfully started 1 recordings';
                }
                const m = /^data get entity (\S+) Pos$/.exec(c);
                if (m) return online && m[1] === name ? `${m[1]} has the following entity data: [1.5d, 64.0d, -2.5d]` : 'No entity was found';
                return '';
            };
            const p = queue.then(run); queue = p.catch(() => {}); return p;
        },
    };
    const svc = { status: () => ({ bots: [{ name, state: online ? 'online' : 'offline' }] }) };
    // replay.js start() in miniature: the first start of every bot in the background, `ready` once it answered
    const replay = (names) => { const first = (async () => { for (const n of names) await S.cmd(`replay start players ${n}`); })(); return { names, ready: first }; };
    return { S, svc, replay, name, isOnline: () => online };
}

const has = (S, svc, names) => T.serverHas(S, svc, names, { settleMs: 40, pollMs: 5, limitMs: 5000 });

(async () => {
    // 1. the old order: open() returned with the start in flight; the test's first read queued behind it and found no bot (the crash of tags/place_b/container_b)
    {
        const w = world();
        await has(w.S, w.svc, [w.name]);
        w.replay([w.name]);
        const p = await T.posOf(w.S, w.name);
        assert.strictEqual(p, null, 'the first read after the unawaited start must see the dropped bot (the live path that failed)');
        await sleep(200);
    }
    // 2. open()'s order now: wait for the start, then for the server to have the bot again; the first read sees it
    {
        const w = world();
        await has(w.S, w.svc, [w.name]);
        const rec = w.replay([w.name]);
        assert.strictEqual(await T.replaySettled(w.S, w.svc, [w.name], rec, has), true);
        assert.ok(w.isOnline(), 'the bot is back when open() returns');
        const p = await T.posOf(w.S, w.name);
        assert.deepStrictEqual(p, { x: 1.5, y: 64, z: -2.5 });
    }
    // 3. no replay (REPLAY=0, the simulated CI, a world without the mod): nothing waited for, nothing asked
    {
        const w = world();
        let asked = 0; const S = { cmd: (c) => { asked++; return w.S.cmd(c); } };
        assert.strictEqual(await T.replaySettled(S, w.svc, [w.name], null, has), false);
        assert.strictEqual(asked, 0);
    }
    // 4. a start that never drops the bot (a world whose chunks exist): one settle window, then on
    {
        const w = world({ dropAt: 1e9 });
        const rec = w.replay([w.name]);
        const t0 = Date.now();
        await T.replaySettled(w.S, w.svc, [w.name], rec, has);
        assert.ok(Date.now() - t0 < 2000);
        assert.ok(await T.posOf(w.S, w.name));
    }
    // 5. the same path through the real scripts/t26/replay.js start(): its `ready` settles once the stalled first start answered, and open()'s wait then sees the bot
    {
        const dir = require('fs').mkdtempSync(require('path').join(require('os').tmpdir(), 'b4replay-'));
        process.env.REPLAY_DIR = dir;
        delete require.cache[require.resolve('../scripts/t26/replay')];
        const R = require('../scripts/t26/replay');
        const w = world();
        await has(w.S, w.svc, [w.name]);
        const rec = R.start(w.S, [w.name], { world: 9, run: 'b4', script: 'tags.js' });
        assert.ok(rec && rec.ready, 'replay.js start() exposes ready');
        assert.strictEqual(await T.replaySettled(w.S, w.svc, [w.name], rec, has), true);
        assert.ok(w.isOnline());
        assert.deepStrictEqual(await T.posOf(w.S, w.name), { x: 1.5, y: 64, z: -2.5 });
        await rec.end();
        require('fs').rmSync(dir, { recursive: true, force: true });
    }
    console.log('test_t26_replay_settle_pure: ok');
    process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
