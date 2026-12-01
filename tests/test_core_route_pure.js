'use strict';
// The chunk-exit router's decision in Rust against its JS original (TASK-20261201-086, src/core/route.js, rust/aipcore/src/route.rs, src/experts/route/decision.js): on generated 1.21.1
// worlds (real chunk data) both versions get the same cells and the same reach and must agree EXACTLY: the candidates in order, every feature bit, the context, every score, the pick.
// Also: V8's tanh and hypot reproduced bit for bit, the avoid-floor rule, the trap fallback, a speed comparison.
const assert = require('assert');
const core = require('../src/core');
const { makeBot, rng } = require('./lib_core_world');
const { fromBot } = require('../src/skills/world');
const { reachableAsync } = require('../src/skills/planner');
const D = require('../src/experts/route/decision');
const P = require('../src/experts/route/policy');
const C = require('../src/experts/route/candidates');
const { route, heuristicModel, defaultModel } = require('../src/experts/route/router');

const same = (a, b, what) => assert.ok(Object.is(a, b) || (a === b), `${what}: js ${a} rust ${b}`);
const queue = [];
const test = (name, fn) => queue.push([name, fn]);

test('the wasm is there', () => assert.ok(core.wasm(), core.stats.loadError));

test('Math.tanh and Math.hypot are reproduced bit for bit', () => {
    const r = rng(7), w = core.wasm();
    const vals = [0, -0, 1e-300, 1e-9, 1e-8, 0.3, 0.5, 0.5493, 0.55, 0.999, 1, 1.0001, 2, 5, 20, 21.9, 22, 22.1, 40, 700, 800, Infinity, NaN, 3e-9, -1e-5, -0.5493];
    for (let i = 0; i < 4000; i++) vals.push((r() - 0.5) * Math.pow(10, Math.floor(r() * 6) - 3));
    let n = 0;
    for (const x of vals) for (const y of [0, 3, -4.5, x * 0.7 + 1]) {
        const z = y * 0.31 - 2;
        w.route_math(x, y, z); const o = core.out();
        same(Math.tanh(x), o[0], `tanh(${x})`); same(Math.hypot(x, y, z), o[1], `hypot(${x}, ${y}, ${z})`);
        n++;
    }
    console.log(`  ${n} (tanh, hypot) results identical`);
});

/** A random state of the router at a standable cell of the world. */
function scenario(sc, w, r) {
    for (let tries = 0; tries < 200; tries++) {
        const x = Math.floor((r() - 0.5) * 100), z = Math.floor((r() - 0.5) * 100);
        let y = null; for (let yy = 110; yy >= 45; yy--) if (w.kindAt(x, yy, z) === 'air' && w.kindAt(x, yy - 1, z) === 'solid' && w.kindAt(x, yy + 1, z) === 'air') { y = yy; break; }
        if (y === null) continue;
        const here = { x, y, z }, near = r() < 0.3, ang = r() * 6.283, dist = near ? 2 + r() * 14 : 18 + r() * 80;
        const to = { x: Math.round(x + Math.cos(ang) * dist), z: Math.round(z + Math.sin(ang) * dist) };
        const ty = r() < 0.3 ? null : y + Math.floor((r() - 0.5) * 40);
        const inDest = C.chunkOf(here.x) === C.chunkOf(to.x) && C.chunkOf(here.z) === C.chunkOf(to.z);
        const visits = new Map(), n = Math.floor(r() * 5);
        for (let i = 0; i < n; i++) visits.set(C.ckey(C.chunkOf(x) + Math.floor(r() * 5) - 2, C.chunkOf(z) + Math.floor(r() * 5) - 2), 1 + Math.floor(r() * 4));
        const failed = []; for (let i = Math.floor(r() * 4); i > 0; i--) failed.push({ x: x + Math.floor((r() - 0.5) * 40), y: y + Math.floor((r() - 0.5) * 6), z: z + Math.floor((r() - 0.5) * 40) });
        const mem = { visits, failed, prev: r() < 0.5 ? C.ckey(C.chunkOf(x) + Math.floor(r() * 3) - 1, C.chunkOf(z) + Math.floor(r() * 3) - 1) : null, move: r() < 0.6 ? { x: Math.floor((r() - 0.5) * 30), z: Math.floor((r() - 0.5) * 30) } : null };
        return { here, to, ty, inDest, wp: inDest ? { left: Math.floor(r() * 7) } : null, stalls: Math.floor(r() * 4), legs: Math.floor(r() * 25), failsLeg: Math.floor(r() * 5), back: r() < 0.3, noFrontier: r() < 0.15, mem };
    }
    return null;
}

const compare = (a, b, tag) => {
    assert.strictEqual(!!a.none, !!b.none, `${tag}: no candidates`);
    if (a.none) return;
    assert.strictEqual(a.k, b.k, `${tag}: k`); assert.strictEqual(a.pick, b.pick, `${tag}: pick`); same(a.score, b.score, `${tag} score`);
    for (const f of ['x', 'y', 'z', 'side', 'diag', 'rc']) same(a.c[f], b.c[f], `${tag} chosen.${f}`);
    for (let k = 0; k < a.k; k++) {
        const p = a.cands[k], q = b.cands[k];
        for (const f of ['x', 'y', 'z', 'side', 'diag', 'rc']) same(p[f], q[f], `${tag} cand ${k}.${f}`);
        same(p.dir[0], q.dir[0], `${tag} cand ${k}.dir0`); same(p.dir[1], q.dir[1], `${tag} cand ${k}.dir1`);
        if (p.side === 'wp') same(p.off, q.off, `${tag} cand ${k}.off`);
        same(a.scores[k], b.scores[k], `${tag} score ${k}`);
    }
    assert.strictEqual(a.feat.length, b.feat.length, `${tag}: features`);
    for (let i = 0; i < a.feat.length; i++) same(a.feat[i], b.feat[i], `${tag} feature ${i} (cand ${Math.floor(i / 21)}, f ${i % 21})`);
    for (let i = 0; i < 9; i++) same(a.ctx[i], b.ctx[i], `${tag} ctx ${i}`);
};

const randomModel = (r, hidden = 16) => { const v = P.heuristicVector(hidden); for (let i = P.DIN; i < v.length; i++) v[i] = (r() - 0.5) * 1.4; for (let i = 0; i < P.DIN; i++) v[i] += (r() - 0.5) * 0.6; const m = P.fromVector(v, hidden); m.name = 'random'; return m; };

test('decisions agree exactly with the JS on generated worlds (candidates, features, context, scores, pick)', async () => {
    let cases = 0, none = 0, kinds = new Set(), kmax = 0, wp = 0, frontier = 0, over = 0;
    const shipped = (() => { try { return defaultModel(); } catch (_) { return null; } })();
    for (let seed = 1; seed <= 6; seed++) {
        const W = makeBot(seed * 101), w = fromBot(W.bot), env = { w, bot: W.bot }, r = rng(seed * 7 + 1);
        const models = [heuristicModel(), randomModel(r), randomModel(r, 8), ...(shipped ? [shipped] : [])];
        for (let i = 0; i < 70; i++) {
            const p = scenario(W, w, r); if (!p) continue;
            const raw = await reachableAsync(w, p.here, { maxNodes: 2500, radius: 32 }), getReach = async () => raw, model = models[i % models.length];
            const js = await D.decideJs(w, p, model, getReach, true), rs = await D.decideRust(W.bot, w, p, model, getReach, true);
            compare(js, rs, `seed ${seed} case ${i}`);
            cases++; if (js.none) none++; else { js.cands.forEach((c) => kinds.add(c.side)); kmax = Math.max(kmax, js.k); if (p.inDest) wp++; if (js.cands.some((c) => c.side === 'reach')) frontier++; if (js.k === 48) over++; }
        }
    }
    assert.ok(cases >= 300, `only ${cases} cases`); assert.ok(kinds.has('fwd') && kinds.has('lat') && kinds.has('wp') && kinds.has('reach') && kinds.has('back'), [...kinds].join());
    console.log(`  ${cases} decisions identical (${none} with no candidate, ${wp} in the destination chunk, ${frontier} with frontier cells, ${over} cut to 48, sides ${[...kinds].join('/')}, up to ${kmax} candidates)`);
});

test('the avoid-floor rule (another bot\'s scaffolding is no floor) is honoured the same', async () => {
    const W = makeBot(555), r = rng(9), bad = (x, y, z) => ((x * 7 + y * 13 + z * 3) & 7) === 0;
    W.bot.__avoidFloor = bad;
    const w = fromBot(W.bot); let cases = 0;
    for (let i = 0; i < 40; i++) {
        const p = scenario(W, w, r); if (!p) continue;
        const raw = await reachableAsync(w, p.here, { maxNodes: 2500, radius: 32 }), getReach = async () => raw, m = heuristicModel();
        compare(await D.decideJs(w, p, m, getReach, true), await D.decideRust(W.bot, w, p, m, getReach, true), `avoid case ${i}`); cases++;
    }
    const clean = makeBot(555), wc = fromBot(clean.bot), pc = scenario(clean, wc, rng(9)), rawc = await reachableAsync(wc, pc.here, { maxNodes: 2500, radius: 32 });
    const a = await D.decideJs(wc, pc, heuristicModel(), async () => rawc, true); W.bot.__avoidFloor = (x, y, z) => y > -100;       // negative control: no floor anywhere -> no candidates
    const w2 = fromBot(W.bot), b = await D.decideRust(W.bot, w2, pc, heuristicModel(), async () => rawc, true);
    assert.ok(b.none && !a.none, 'a world with no floor has no candidate');
    console.log(`  ${cases} decisions with the rule identical; no floor at all -> none (control)`);
});

test('an unloaded world and an unknown cell give the same answer', async () => {
    const W = makeBot(77, { radius: 2 }), w = fromBot(W.bot), r = rng(3); let cases = 0;
    for (let i = 0; i < 40; i++) {
        const p = scenario(W, w, r); if (!p) continue; p.to = { x: p.to.x + 150, z: p.to.z - 90 }; p.inDest = false; p.wp = null;
        const raw = await reachableAsync(w, p.here, { maxNodes: 2500, radius: 32 }), g = async () => raw;
        compare(await D.decideJs(w, p, heuristicModel(), g, true), await D.decideRust(W.bot, w, p, heuristicModel(), g, true), `edge ${i}`); cases++;
    }
    console.log(`  ${cases} decisions at the edge of the loaded chunks identical`);
});

test('a trap or an error in Rust falls back to the JS, counted; the switch is off by default', async () => {
    const W = makeBot(11), w = fromBot(W.bot), r = rng(5), p = scenario(W, w, r), env = { w, bot: W.bot };
    delete process.env.CORE_RUST; delete process.env.CORE_RUST_ROUTE;
    assert.strictEqual(D.rustOk(env, p), false, 'off by default');
    process.env.CORE_RUST_ROUTE = '1'; assert.strictEqual(D.rustOk(env, p), true); assert.strictEqual(D.rustOk({ w, bot: null }, p), false, 'no bot: JS');
    assert.strictEqual(D.rustOk({ w: { kindAt: () => 'air' }, bot: W.bot }, p), false, 'a fake world: JS');
    const m = heuristicModel(), raw = await reachableAsync(w, p.here, { maxNodes: 2500, radius: 32 });
    const want = await D.decideJs(w, p, m, async () => raw, true);
    const before = core.stats.fallbacks || 0, call = core.call;
    core.call = () => { throw new Error('simulated trap'); };
    let got; try { got = await D.decide(env, p, m, { full: true }); } finally { core.call = call; }
    compare(want, got, 'fallback'); assert.strictEqual(core.stats.fallbacks, before + 1);
    const ok = await D.decide(env, p, m, { full: true }); compare(want, ok, 'rust again'); assert.strictEqual(core.stats.fallbacks, before + 1);
    delete process.env.CORE_RUST_ROUTE;
});

test('a whole walk with the Rust switch on makes the same moves as with the JS', async () => {
    const W = makeBot(31, { hills: 0.5 }), w = fromBot(W.bot), r = rng(4);
    const walk = async (rust, from, to) => {
        process.env.CORE_RUST_ROUTE = rust ? '1' : '0';
        const pos = { ...from }, moves = [];
        const env = { w, bot: W.bot, here: () => ({ ...pos }), cancel: { cancelled: false }, exec: async (n, a) => { moves.push([a.x, a.y, a.z]); pos.x = a.x; pos.y = a.y; pos.z = a.z; return { ok: true }; } };
        const res = await route(env, to, { model: heuristicModel() });
        return { res, moves };
    };
    let walks = 0, legs = 0;
    for (let i = 0; i < 8; i++) {
        const p = scenario(W, w, r); if (!p) continue;
        const a = await walk(false, p.here, { x: p.to.x, z: p.to.z }), b = await walk(true, p.here, { x: p.to.x, z: p.to.z });
        assert.deepStrictEqual(b.moves, a.moves, `walk ${i}: moves`); assert.strictEqual(b.res.ok, a.res.ok); assert.strictEqual(b.res.route.decisions, a.res.route.decisions);
        walks++; legs += a.moves.length;
    }
    delete process.env.CORE_RUST_ROUTE;
    assert.ok(legs > 8);
    console.log(`  ${walks} walks, ${legs} moves identical`);
});

test('speed: Rust against JS per decision (the reach is given, not timed)', async () => {
    const W = makeBot(909), w = fromBot(W.bot), r = rng(21), cases = [];
    for (let i = 0; i < 60; i++) { const p = scenario(W, w, r); if (!p) continue; cases.push([p, await reachableAsync(w, p.here, { maxNodes: 2500, radius: 32 })]); }
    const m = defaultModel(), time = async (f) => { const t = process.hrtime.bigint(); let n = 0; for (let rep = 0; rep < 3; rep++) for (const [p, raw] of cases) { await f(p, raw); n++; } return Number(process.hrtime.bigint() - t) / 1e6 / n; };
    await time((p, raw) => D.decideJs(w, p, m, async () => raw, false)); await time((p, raw) => D.decideRust(W.bot, w, p, m, async () => raw, false));         // warm up
    const js = await time((p, raw) => D.decideJs(w, p, m, async () => raw, false)), rs = await time((p, raw) => D.decideRust(W.bot, w, p, m, async () => raw, false));
    console.log(`  per decision: JS ${js.toFixed(2)} ms, Rust ${rs.toFixed(2)} ms (${(js / rs).toFixed(2)}x) over ${cases.length} cases`);
});

(async () => {
    for (const [name, fn] of queue) { await fn(); console.log(`ok - ${name}`); }
    console.log(`\n${queue.length} core route tests passed`);
})().catch((e) => { console.error(e); process.exit(1); });
