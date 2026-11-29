'use strict';
// b081af7 (Fabric 1.21.1 world 7, the build's clearing pit): eight bots waited in the last region on their own pillars, every unit left had to dig a block another bot stood on, the router
// answered 'invalid_args: no rule for no_player_on_it', the units were parked one after the other and no unit was done for 13 minutes. Now: the precondition failure goes back as it is,
// the crew counts nothing against the unit and notes the stander, and the stander, when it has nothing to claim, steps aside. Each rule has a negative control.
const assert = require('assert');
const router = require('../src/stack/router');
const { Ledger, isBotSide } = require('../src/work/jobs/crew');
const { runWorker } = require('../src/work/bot/worker');
const { EventEmitter } = require('events');

let n = 0;
const test = async (name, fn) => { await fn(); n++; console.log(`  ok ${name}`); };

(async () => {
    await test('router: another player on the block is the precondition failure itself, not "no rule" (negative control: a need with no rule at all)', async () => {
        const deps = { here: () => ({ x: 0, y: 64, z: 0 }), w: { kindAt: () => 'air' } };
        const d = await router.decide(deps, { name: 'mine', args: { x: 3, y: 64, z: 0 } }, [{ need: 'no_player_on_it', player: 'B', cell: { x: 3, y: 64, z: 0 } }], {});
        assert.strictEqual(d.fail && d.fail.reason, 'precondition_failed', JSON.stringify(d));
        const e = await router.decide(deps, { name: 'mine', args: { x: 3, y: 64, z: 0 } }, [{ need: 'no_such_need' }], {});
        assert.strictEqual(e.fail && e.fail.reason, 'invalid_args', 'negative control: an unknown need still has no rule');
    });

    await test('crew: a unit refused because another bot stands on it is never parked; the stander is noted once, the unit waits a moment (negative control: the same failure of another kind parks it)', () => {
        const L = new Ledger({ maxAttempts: 3 }); L.addRegion({ id: 'r', anchor: { x: 0, z: 0 }, layers: 1, rows: 1 });
        const det = { unmet: [{ need: 'no_player_on_it', player: 'B', cell: { x: 1, y: 2, z: 3 } }] };
        assert(isBotSide('precondition_failed', det));
        let t = 1000;
        for (let i = 0; i < 6; i++) { const c = L.claim('A', { x: 0, z: 0 }, t); assert(c, `claimable again (try ${i})`); L.fail('A', 'r', c.units[0].u !== undefined ? c.units[0].u : 0, 'precondition_failed', t, det); assert(!L.claim('A', { x: 0, z: 0 }, t + 1000), 'held a moment'); t += 6000; }
        assert.strictEqual(L.stuck.length, 0, 'not parked');
        const w = L.takeInWay('B', t); assert(w && w.by === 'A' && w.cell.z === 3); assert.strictEqual(L.takeInWay('B', t), null, 'once');
        const L2 = new Ledger({ maxAttempts: 3 }); L2.addRegion({ id: 'r', anchor: { x: 0, z: 0 }, layers: 1, rows: 1 });
        for (let i = 0; i < 3; i++) { const c = L2.claim('A', { x: 0, z: 0 }, 1000 + i * 1e6); if (c) L2.fail('A', 'r', 0, 'unreachable', 1000 + i * 1e6, { why: 'x' }); }
        assert.strictEqual(L2.stuck.length, 1, 'negative control: a real failure three times parks the unit');
    });

    await test('worker: a bot with nothing to claim that stands in another bot\'s way steps aside (negative control: not in the way, it only waits)', async () => {
        const run = async (inWay) => {
            const L = new Ledger({ maxAttempts: 3 }); L.addRegion({ id: 'r', anchor: { x: 0, z: 0 }, layers: 1, rows: 1 });
            L.claim('A', { x: 0, z: 0 }, Date.now());                                        // A holds the only unit: B has nothing to claim
            if (inWay) L.fail('A', 'r', 0, 'precondition_failed', Date.now(), { unmet: [{ need: 'no_player_on_it', player: 'B', cell: { x: 0, y: 0, z: 0 } }] }), L.claim('A', { x: 0, z: 0 }, Date.now() + 6000);
            const cancel = { cancelled: false }; let asides = 0;
            const env = { bot: new EventEmitter(), pos: () => ({ x: 0, z: 0 }), here: () => ({ x: 0, y: 0, z: 0 }), now: Date.now, exec: async () => ({ ok: true }), stepAside: async () => { asides++; return { ok: true }; } };
            setTimeout(() => { cancel.cancelled = true; }, 150);
            await runWorker({ ledger: L, runUnit: async () => ({ ok: true }) }, 'B', env, { cancel, pollMs: 5, backoff: () => 1 });
            return asides;
        };
        assert.strictEqual(await run(true), 1);
        assert.strictEqual(await run(false), 0, 'negative control');
    });

    console.log(`test_stack_yield_pure: ${n} passed`);
})().catch((e) => { console.error(e); process.exit(1); });
