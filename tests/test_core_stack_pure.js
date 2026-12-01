'use strict';
// The command stack router's standing-cell search in Rust against its JS original (TASK-20261201-086, src/core/stack.js, rust/aipcore/src/stack.rs, src/stack/router.js standCells):
// on generated 1.21.1 worlds (real chunk data) mine / place / entity targets give EXACTLY the same cells in the same order; the aim table of Rust equals world.js's shapes for every state;
// router.decide takes the same steps; the avoid-floor rule, the trap fallback, a speed comparison.
const assert = require('assert');
const core = require('../src/core');
const { makeBot, rng } = require('./lib_core_world');
const { fromBot } = require('../src/skills/world');
const router = require('../src/stack/router');
const { aimRows } = require('../src/core/stack');
const { ENTITY_REACH } = require('../src/skills/geometry');
const { Vec3 } = require('vec3');

const queue = [];
const test = (name, fn) => queue.push([name, fn]);
const on = (v) => { if (v) process.env.CORE_RUST_STACK = '1'; else delete process.env.CORE_RUST_STACK; };
delete process.env.CORE_RUST;

test('the wasm is there', () => assert.ok(core.wasm(), core.stats.loadError));

test('the aim table equals world.js: shapes of every state, the outline rule', () => {
    const W = makeBot(1, { radius: 0 }), w = fromBot(W.bot), reg = W.bot.registry, rows = aimRows(reg);
    let n = 0;
    for (let s = 0; s < rows.ints.length / 3; s++) {
        const i = w.info(s), first = rows.ints[s * 3], cnt = rows.ints[s * 3 + 1], boxes = [];
        for (let k = 0; k < cnt; k++) boxes.push([...rows.boxes.slice((first + k) * 6, (first + k) * 6 + 6)]);
        assert.deepStrictEqual(boxes, i.shapes.map((q) => [...q]), `shapes of state ${s} (${i.name})`);
        const outline = !/^(air|cave_air|void_air|water|lava|bubble_column)$/.test(String(i.name || '').replace(/^minecraft:/, '') || '');
        assert.strictEqual(rows.ints[s * 3 + 2], outline ? 1 : 0, `outline of state ${s} (${i.name})`);
        n++;
    }
    console.log(`  ${n} states: shapes and outline identical`);
});

/** A random target of each kind near the ground of the world. */
function target(W, w, r, kind) {
    for (let tries = 0; tries < 300; tries++) {
        const x = Math.floor((r() - 0.5) * 80), z = Math.floor((r() - 0.5) * 80);
        let top = null; for (let y = 110; y >= 45; y--) if (w.kindAt(x, y, z) !== 'air') { top = y; break; }
        if (top === null) continue;
        const dy = Math.floor((r() - 0.7) * 5);
        if (kind === 'mine') return { kind: 'block', name: 'mine', x, y: top + dy, z };
        if (kind === 'place') return { kind: 'block', name: 'place', x, y: top + 1 + Math.max(0, dy), z };
        if (kind === 'activate') return { kind: 'block', name: 'activate', x, y: top, z };
        return { kind: 'entity', name: 'attack', x, y: top + 1, z, pos: new Vec3(x + r(), top + 1, z + r()) };
    }
    return null;
}

const KINDS = ['mine', 'place', 'activate', 'attack'];
test('standCells: the same cells in the same order for mine, place, activate and entity targets', () => {
    let cases = 0, empty = 0, total = 0, full = 0;
    for (let seed = 1; seed <= 5; seed++) {
        const W = makeBot(seed * 37), w = fromBot(W.bot), r = rng(seed + 100);
        for (let i = 0; i < 80; i++) {
            const t = target(W, w, r, KINDS[i % 4]); if (!t) continue;
            const here = { x: t.x + Math.floor((r() - 0.5) * 12), y: t.y + Math.floor((r() - 0.5) * 6), z: t.z + Math.floor((r() - 0.5) * 12) };
            const opts = r() < 0.7 ? undefined : { radius: 2 + Math.floor(r() * 5), limit: 1 + Math.floor(r() * 20) };
            on(false); const a = router.standCells({ w }, t, here, opts);
            on(true); const b = router.standCells({ w, bot: W.bot }, t, here, opts);
            assert.deepStrictEqual(b, a, `seed ${seed} case ${i} (${t.name} ${t.x},${t.y},${t.z})`);
            cases++; total += a.length; if (!a.length) empty++; if (a.length === (opts ? opts.limit : 14)) full++;
        }
    }
    on(false);
    assert.ok(cases >= 300 && total > 500 && empty > 5, `${cases} cases, ${total} cells, ${empty} empty`);
    console.log(`  ${cases} searches identical (${total} cells, ${empty} with no standing cell, ${full} at the limit)`);
});

test('the Rust path is really taken, and a different target gives different cells (negative control)', () => {
    const W = makeBot(5), w = fromBot(W.bot), r = rng(8);
    on(true);
    for (let i = 0; i < 50; i++) {
        const t = target(W, w, r, 'mine'), here = { x: t.x, y: t.y + 1, z: t.z }, before = core.stats.calls, a = router.standCells({ w, bot: W.bot }, t, here);
        assert.ok(core.stats.calls > before, 'a call into wasm');
        const b = router.standCells({ w, bot: W.bot }, { ...t, x: t.x + 6 }, here);
        if (a.length && b.length) { on(false); assert.notDeepStrictEqual(a, b); return; }
    }
    assert.fail('no target with cells found');
});

test('the avoid-floor rule is honoured the same', () => {
    const W = makeBot(66), r = rng(6); W.bot.__avoidFloor = (x, y, z) => ((x * 5 + y * 11 + z * 3) & 3) === 0;
    const w = fromBot(W.bot); let cases = 0, total = 0;
    for (let i = 0; i < 60; i++) {
        const t = target(W, w, r, KINDS[i % 4]); if (!t) continue; const here = { x: t.x + 2, y: t.y + 1, z: t.z - 1 };
        on(false); const a = router.standCells({ w }, t, here); on(true); const b = router.standCells({ w, bot: W.bot }, t, here);
        assert.deepStrictEqual(b, a, `avoid case ${i}`); cases++; total += a.length;
    }
    on(false); assert.ok(total > 50);
    console.log(`  ${cases} searches with the rule identical (${total} cells)`);
});

test('router.decide takes the same steps with the Rust switch on', async () => {
    const W = makeBot(88), w = fromBot(W.bot), r = rng(12); let cases = 0; const kinds = {};
    for (let i = 0; i < 40; i++) {
        const t = target(W, w, r, i % 2 ? 'mine' : 'place'); if (!t) continue;
        const pos = { x: t.x + Math.floor((r() - 0.5) * 20), y: t.y + 1, z: t.z + Math.floor((r() - 0.5) * 20) };
        let ok = false; for (let y = t.y + 8; y > t.y - 8; y--) if (w.kindAt(pos.x, y, pos.z) === 'air' && w.kindAt(pos.x, y - 1, pos.z) === 'solid') { pos.y = y; ok = true; break; }
        if (!ok) continue;
        const goal = { name: t.name, args: { x: t.x, y: t.y, z: t.z } }, unmet = [{ need: 'in_reach' }];
        const run = async (rust) => { on(rust); try { return await router.decide({ bot: W.bot, w, here: () => ({ ...pos }) }, goal, unmet, { travelled: 0, escaped: 0 }); } finally { on(false); } };
        const a = await run(false), b = await run(true);
        assert.deepStrictEqual(b, a, `decide ${i}`); cases++; const k = a.fail ? a.fail.reason : a.steps.map((s) => s.do).join('+'); kinds[k] = (kinds[k] || 0) + 1;
    }
    assert.ok(cases >= 20);
    console.log(`  ${cases} decisions identical: ${JSON.stringify(kinds)}`);
});

test('a trap or an error in Rust falls back to the JS, counted; a fake bot or world stays on JS', () => {
    const W = makeBot(12), w = fromBot(W.bot), r = rng(2), t = target(W, w, r, 'mine'), here = { x: t.x, y: t.y + 1, z: t.z };
    on(false); const want = router.standCells({ w }, t, here);
    on(true); const before = core.stats.fallbacks || 0, call = core.call;
    core.call = () => { throw new Error('simulated trap'); };
    let got; try { got = router.standCells({ w, bot: W.bot }, t, here); } finally { core.call = call; }
    assert.deepStrictEqual(got, want); assert.strictEqual(core.stats.fallbacks, before + 1);
    const c0 = core.stats.calls; router.standCells({ w, bot: { registry: W.bot.registry } }, t, here); router.standCells({ w: { kindAt: () => 'air', shapesAt: () => [] }, bot: W.bot }, t, here);
    assert.strictEqual(core.stats.calls, c0, 'a bot without a chunk world or a world without sid never calls Rust'); on(false);
    assert.strictEqual(typeof ENTITY_REACH, 'number');
});

test('speed: Rust against JS per search, by kind of target', () => {
    const W = makeBot(404), w = fromBot(W.bot), r = rng(31), out = [];
    for (const kind of KINDS) {
        const cases = [];
        for (let i = 0; i < 40; i++) { const t = target(W, w, r, kind); if (t) cases.push([t, { x: t.x + 3, y: t.y + 1, z: t.z + 2 }]); }
        const time = (rust) => { on(rust); const t0 = process.hrtime.bigint(); let n = 0; for (let rep = 0; rep < 5; rep++) for (const [t, h] of cases) { router.standCells(rust ? { w, bot: W.bot } : { w }, t, h); n++; } on(false); return Number(process.hrtime.bigint() - t0) / 1e6 / n; };
        time(false); time(true);
        const js = time(false), rs = time(true);
        out.push(`${kind} JS ${js.toFixed(2)} ms / Rust ${rs.toFixed(2)} ms (${(js / rs).toFixed(2)}x)`);
    }
    console.log(`  per search: ${out.join('; ')}`);
});

(async () => {
    for (const [name, fn] of queue) { await fn(); console.log(`ok - ${name}`); }
    console.log(`\n${queue.length} core stack tests passed`);
})().catch((e) => { console.error(e); process.exit(1); });
