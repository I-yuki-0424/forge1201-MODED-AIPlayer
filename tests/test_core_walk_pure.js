'use strict';
// The Rust path calculator (rust/aipcore/src/walk.rs) against its JS original (src/skills/planner.js) on generated worlds of real 1.21.1 state ids, read through
// world.js `fromBot` of a fake bot (the same model, the same cells, both paths): the same path, the same expansions, the same reach cells with the same costs, bit for bit.
// Also: the table bits agree with kindOf for every state, the V8 hypot port, slicing, the trap fallback, a throwing callback, and the speed of the two.
const assert = require('assert');
const core = require('../src/core');
const T = require('../src/core/table');
const { BIT, N } = require('../src/core/flags');
const W = require('../src/skills/world');
const P = require('../src/skills/planner');
const { cellGoal } = require('../src/skills/motion');
const reg = require('prismarine-registry')('1.21.1');

let n = 0;
const queue = [];
const t = (name, f) => { queue.push([name, f]); };
const setWalk = (on) => { process.env.CORE_RUST_WALK = on ? '1' : '0'; };
delete process.env.CORE_RUST;

const rng = (seed) => () => { seed = (seed + 0x6D2B79F5) | 0; let x = Math.imul(seed ^ (seed >>> 15), 1 | seed); x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x; return ((x ^ (x >>> 14)) >>> 0) / 4294967296; };
const sid = (name, k = 0) => { const b = reg.blocksByName[name]; return b.minStateId + Math.min(k, b.maxStateId - b.minStateId); };
const ST = { air: sid('air'), stone: sid('stone'), dirt: sid('dirt'), water: sid('water'), lava: sid('lava') };

const FEATURES = ['oak_slab', 'oak_fence', 'cobweb', 'cactus', 'fire', 'magma_block', 'bubble_column', 'seagrass', 'tall_seagrass', 'kelp', 'soul_sand', 'farmland', 'powder_snow', 'nether_portal', 'torch', 'short_grass',
    'glass', 'oak_door', 'sweet_berry_bush', 'campfire', 'chest', 'snow', 'oak_stairs', 'cave_air', 'ladder', 'vine', 'dirt_path', 'mud', 'iron_bars'].filter((x) => reg.blocksByName[x]);

/** A world of 48 x 48 columns, y -8..24: rolling ground with ponds, lava, towers, ladders, vines, odd blocks, and a few unloaded chunks. Returns { cells: Map, loaded(cx, cz) }. */
function genWorld(seed) {
    const r = rng(seed), cells = new Map(), key = (x, y, z) => `${x},${y},${z}`;
    const A = -24, B = 23, ph = [r() * 6, r() * 6, r() * 6], amp = 1 + r() * 4;
    const hAt = (x, z) => Math.max(0, Math.round(2 + amp * (Math.sin(x / 5 + ph[0]) + Math.sin(z / 4 + ph[1]) + 0.5 * Math.sin((x + z) / 3 + ph[2])) / 2.5));
    const H = new Map();
    for (let x = A; x <= B; x++) for (let z = A; z <= B; z++) { const h = hAt(x, z); H.set(`${x},${z}`, h); for (let y = -8; y <= h; y++) cells.set(key(x, y, z), y === h ? ST.dirt : ST.stone); }
    const rect = () => { const x = A + 2 + Math.floor(r() * 40), z = A + 2 + Math.floor(r() * 40); return [x, z, x + 1 + Math.floor(r() * 6), z + 1 + Math.floor(r() * 6)]; };
    const each = (R, f) => { for (let x = R[0]; x <= R[2]; x++) for (let z = R[1] + 0; z <= R[3]; z++) if (x <= B && z <= B) f(x, z); };
    for (let i = 0; i < 3 + Math.floor(r() * 4); i++) {            // a levelled pond: water up to the lowest shore, the ground above it cleared, now and then a layer of air-less surface
        const R = rect(); let L = 99; each(R, (x, z) => { L = Math.min(L, H.get(`${x},${z}`)); }); L = Math.max(L, 1);
        each(R, (x, z) => { for (let y = L + 1; y <= H.get(`${x},${z}`); y++) cells.set(key(x, y, z), ST.air); cells.set(key(x, L - 3, z), ST.stone); for (let y = L - 2; y <= L; y++) cells.set(key(x, y, z), r() < 0.93 ? sid('water', r() < 0.85 ? 0 : 1 + Math.floor(r() * 7)) : ST.air); if (r() < 0.1) cells.set(key(x, L + 1, z), sid('water')); });
    }
    for (let i = 0; i < 2; i++) { const R = rect(); each(R, (x, z) => cells.set(key(x, H.get(`${x},${z}`), z), r() < 0.8 ? sid('lava', r() < 0.7 ? 0 : 5) : ST.stone)); }
    for (let i = 0; i < 6; i++) { const x = A + Math.floor(r() * 48), z = A + Math.floor(r() * 48), h = H.get(`${x},${z}`) + 1 + Math.floor(r() * 7); for (let y = H.get(`${x},${z}`) + 1; y <= h; y++) cells.set(key(x, y, z), ST.stone); }
    for (let i = 0; i < 22; i++) {                                  // a climbable column against a wall
        const x = A + 2 + Math.floor(r() * 44), z = A + 2 + Math.floor(r() * 44), h = H.get(`${x},${z}`), top = h + 2 + Math.floor(r() * 6), nm = r() < 0.5 ? 'ladder' : 'vine';
        for (let y = h + 1; y <= top; y++) { cells.set(key(x + 1, y, z), ST.stone); cells.set(key(x, y, z), sid(nm, Math.floor(r() * 4))); }
    }
    for (let i = 0; i < 150; i++) { const x = A + Math.floor(r() * 48), z = A + Math.floor(r() * 48), y = H.get(`${x},${z}`) + 1 + (r() < 0.2 ? 1 : 0); cells.set(key(x, y, z), sid(FEATURES[Math.floor(r() * FEATURES.length)], Math.floor(r() * 6))); }
    const hole = new Set(); for (let i = 0; i < 1 + Math.floor(r() * 2); i++) hole.add(`${Math.floor(r() * 4) - 2},${Math.floor(r() * 4) - 2}`);
    return { cells, loaded: (cx, cz) => cx >= -2 && cx <= 1 && cz >= -2 && cz <= 1 && !hole.has(`${cx},${cz}`), H, A, B };
}

function botFor(g, { avoid, noVines, maxDrop }) {
    // dense arrays per chunk (as prismarine's sections are): a read costs about what the real one does, so the speed numbers are the searches' own
    const Y0 = -8, NY = 40, chunks = new Map();
    for (let cx = -2; cx <= 1; cx++) for (let cz = -2; cz <= 1; cz++) if (g.loaded(cx, cz)) {
        const a = new Int32Array(16 * NY * 16).fill(ST.air);
        for (let x = 0; x < 16; x++) for (let z = 0; z < 16; z++) for (let y = 0; y < NY; y++) { const v = g.cells.get(`${(cx << 4) + x},${y + Y0},${(cz << 4) + z}`); if (v !== undefined) a[(y * 16 + z) * 16 + x] = v; }
        chunks.set(`${cx},${cz}`, { getBlockStateId: (l) => { const y = l.y - Y0; return y < 0 || y >= NY ? ST.air : a[(y * 16 + l.z) * 16 + l.x]; } });
    }
    const world = { getBlockStateId: () => 0, getColumnAt: (p) => chunks.get(`${p.x >> 4},${p.z >> 4}`) || null };
    const bot = { registry: reg, version: '1.21.1', world };
    if (avoid) bot.__avoidFloor = (x, y, z) => ((x * 73856093) ^ (y * 19349663) ^ (z * 83492791)) % 19 === 0;
    if (noVines) bot.__noVines = true;
    if (maxDrop) bot.__maxDrop = maxDrop;
    return bot;
}

const both = (f) => { setWalk(false); const a = f(); setWalk(true); const c0 = core.stats.calls, b = f(); const ran = core.stats.calls > c0; setWalk(false); return [a, b, ran]; };

// ---- the table bits
t('every 1.21.1 state: the walk bits are exactly kindOf\'s answer, vines are marked', () => {
    T.contribute(W.coreBits);
    const r = T.rows(reg), Block = require('prismarine-block')(reg), bits = { danger: BIT.W_DANGER, water: BIT.W_WATER, climb: BIT.W_CLIMB, liquid: BIT.W_LIQUID, solid: BIT.W_SOLID, partial: BIT.W_PARTIAL };
    const seen = {};
    for (let s = 0; s < r.n; s++) {
        let b; try { b = Block.fromStateId(s, 0); } catch (_) { b = null; }
        if (!b || !b.name) continue;
        const k = W.kindOf(b), hi = r.ints[s * 4 + 1], lo = r.ints[s * 4], walk = hi & 0xff;
        assert.strictEqual(walk, bits[k] ? (1 << (bits[k] - 32)) : 0, `${b.name} ${k}`);
        if (k === 'air') assert.ok(lo & (1 << BIT.EMPTY_BOX), `${b.name}: air has the empty box bit`);
        assert.strictEqual(r.nums[s * 8 + N.WALK0], b.name === 'vine' ? 1 : 0);
        seen[k] = (seen[k] || 0) + 1;
    }
    for (const k of ['air', 'solid', 'partial', 'water', 'climb', 'liquid', 'danger']) assert.ok(seen[k] > 0, k);
});

t('hypot: the port of V8\'s Math.hypot gives the same bits for every integer pair up to 400', () => {
    const w = core.wasm();
    let bad = 0;
    for (let a = -400; a <= 400; a++) for (let b = -400; b <= 400; b++) { const x = w.walk_hypot(a, b), y = Math.hypot(a, b); if (!Object.is(x, y)) { if (bad++ < 3) console.log('hypot differs', a, b, x, y); } }
    for (const [a, b] of [[0.1, 0.2], [1e-200, 1e-200], [1e200, 1e200], [NaN, 1], [Infinity, NaN], [5, 0]]) assert.ok(Object.is(w.walk_hypot(a, b), Math.hypot(a, b)), `${a},${b}`);
    assert.strictEqual(bad, 0);
});

// ---- generated worlds
const stats = { plans: 0, partial: 0, none: 0, goal: 0, reaches: 0, reachCells: 0, jsMs: 0, rsMs: 0, hasChecks: 0, paths: 0, nodeKinds: 0, nbs: 0, kinds: {}, moves: {} };

function suite(seed, cfg) {
    const g = genWorld(seed), r = rng(seed * 7 + 1), bot = botFor(g, cfg), w = W.fromBot(bot);
    const rc = (lo, hi) => lo + Math.floor(r() * (hi - lo + 1));
    const standCell = () => { for (let i = 0; i < 400; i++) { const x = rc(g.A, g.B), z = rc(g.A, g.B), y = rc(-2, 14); if (W.standable(w, x, y, z)) return { x, y, z }; } return { x: rc(g.A, g.B), y: rc(-2, 14), z: rc(g.A, g.B) }; };
    const anyCell = () => (r() < 0.8 ? standCell() : { x: rc(g.A - 4, g.B + 4), y: rc(-4, 16), z: rc(g.A - 4, g.B + 4) });
    const target = () => (r() < 0.7 ? standCell() : anyCell());

    setWalk(false);
    const sampled = P.reachable(w, standCell(), { maxNodes: 1200, radius: 30 }).cells, wet = sampled.filter((q) => ['swim', 'climb'].includes(P.nodeKind(w, q[0], q[1], q[2])));
    for (let i = 0; i < 40; i++) {                                    // nodeKind and neighbours of random cells and of cells the search reaches (swimming and climbing nodes among them)
        const q = i % 4 === 0 ? anyCell() : i % 4 === 1 && wet.length ? wet[rc(0, wet.length - 1)] : sampled.length ? sampled[rc(0, sampled.length - 1)] : null, c = q ? (Array.isArray(q) ? { x: q[0], y: q[1], z: q[2] } : q) : anyCell(), k = P.nodeKind(w, c.x, c.y, c.z);
        const wid0 = core.world(w.sid); let b; try { const o = core.f64in([cfg.noVines ? 1 : 0, cfg.avoid ? 1 : 0, cfg.maxDrop || 0, c.x, c.y, c.z]); const ctx0 = core.rules({ 1: (x, y, z) => (w.avoidFloor(x, y, z) ? 1 : 0) }); b = core.call('walk_node_kind', core.table(reg), wid0, ctx0, o[0], o[1]); core.free(o[0], o[2]); core.release(ctx0); } finally { core.dropWorld(wid0); }
        assert.strictEqual(b, k === null ? 3 : ['stand', 'swim', 'climb'].indexOf(k), `nodeKind ${JSON.stringify(c)}`); stats.nodeKinds++;
        if (k) {
            const js = P.neighbours(w, { ...c, kind: k });
            const wid = core.world(w.sid), tb = core.table(reg);
            try {
                const o = core.f64in([cfg.noVines ? 1 : 0, cfg.avoid ? 1 : 0, cfg.maxDrop || 0, c.x, c.y, c.z, ['stand', 'swim', 'climb'].indexOf(k)]);
                const ctx = core.rules({ 1: (x, y, z) => (w.avoidFloor(x, y, z) ? 1 : 0) });
                core.call('walk_neighbours', tb, wid, ctx, o[0], o[1]); core.free(o[0], o[2]); core.release(ctx);
                const out = core.out(), m = out[0], rs = [];
                for (let j = 0; j < m; j++) { const q = 1 + 6 * j; rs.push({ x: out[q], y: out[q + 1], z: out[q + 2], kind: ['stand', 'swim', 'climb'][out[q + 3]], move: ['start', 'walk', 'up', 'drop', 'climb', 'descend', 'swim'][out[q + 4]], cost: out[q + 5] }); }
                assert.deepStrictEqual(rs, js, `neighbours ${JSON.stringify(c)} ${k}`);
                for (const q of js) { stats.kinds[q.kind] = (stats.kinds[q.kind] || 0) + 1; stats.moves[q.move] = (stats.moves[q.move] || 0) + 1; }
                stats.nbs++;
            } finally { core.dropWorld(wid); }
        }
    }

    for (let i = 0; i < 22; i++) {                                    // plans: a cell goal, a callback goal, a goal nobody reaches
        const s = r() < 0.9 ? standCell() : anyCell(), tg = target(), kind = i % 3;
        const maxNodes = [50, 400, 2500, 20000][rc(0, 3)];
        let isGoal, h;
        if (kind === 0) { const gl = cellGoal(tg, 'x', { swim: r() < 0.3 }); isGoal = gl.isGoal; h = gl.h; }
        else if (kind === 1) { const rad = rc(1, 4), eye = (c) => Math.hypot(c.x - tg.x, c.y - tg.y, c.z - tg.z); isGoal = (c) => eye(c) <= rad && (c.x + c.z) % 2 === 0; h = (c) => Math.max(0, eye(c) - rad) + 0.5 * Math.abs(c.y - tg.y); }
        else { isGoal = () => false; h = cellGoal(tg).h; }
        const slice = [600, 37, 1][rc(0, 2)];
        const [a, b, ran] = both(() => { const t0 = process.hrtime.bigint(); const x = P.plan(w, s, isGoal, h, { maxNodes, slice }); (core.enabled('walk', bot) ? (stats.rsMs += Number(process.hrtime.bigint() - t0) / 1e6) : (stats.jsMs += Number(process.hrtime.bigint() - t0) / 1e6)); return x; });
        assert.ok(ran, 'the Rust path ran'); assert.deepStrictEqual(b, a, `plan seed ${seed} #${i} ${JSON.stringify([s, tg, kind, maxNodes])}`);
        stats.plans++; if (!a) stats.none++; else if (a.partial) stats.partial++; else stats.goal++;
    }

    for (let i = 0; i < 7; i++) {                                     // reach, then has / path over the box
        const s = r() < 0.9 ? standCell() : anyCell(), maxNodes = [10, 300, 1500, 9000][rc(0, 3)], radius = [3, 12, 20, 40][rc(0, 3)];
        const [a, b, ran] = both(() => { const t0 = process.hrtime.bigint(); const x = P.reachable(w, s, { maxNodes, radius, slice: [600, 41][rc(0, 1)] }); (core.enabled('walk', bot) ? (stats.rsMs += Number(process.hrtime.bigint() - t0) / 1e6) : (stats.jsMs += Number(process.hrtime.bigint() - t0) / 1e6)); return x; });
        assert.ok(ran, 'the Rust path ran');
        assert.deepStrictEqual(b.cells, a.cells, `reach cells seed ${seed} #${i}`);
        const R = Math.min(radius, 12);
        for (let x = s.x - R; x <= s.x + R; x++) for (let z = s.z - R; z <= s.z + R; z++) for (let y = s.y - 3; y <= s.y + 4; y++) { assert.strictEqual(b.has(x, y, z), a.has(x, y, z)); stats.hasChecks++; }
        assert.strictEqual(b.has(s.x + radius + 1, s.y, s.z), false); assert.strictEqual(b.has(s.x, s.y + 600, s.z), false);
        for (let j = 0; j < 12 && a.cells.length; j++) { const c = a.cells[rc(0, a.cells.length - 1)]; assert.deepStrictEqual(b.path(c[0], c[1], c[2]), a.path(c[0], c[1], c[2])); stats.paths++; }
        assert.deepStrictEqual(b.path(s.x + 99, s.y, s.z), a.path(s.x + 99, s.y, s.z));
        stats.reaches++; stats.reachCells += a.cells.length;
    }
}

t('plans, reach, nodeKind and neighbours agree on 60 generated worlds (avoid-floor, no-vines and max-drop variants among them)', () => {
    for (let seed = 1; seed <= 60; seed++) suite(seed, { avoid: seed % 3 === 0, noVines: seed % 4 === 1, maxDrop: [0, 0, 5, 8, 2][seed % 5] });
    console.log(`   ${stats.plans} plans (${stats.goal} to the goal, ${stats.partial} partial, ${stats.none} no start), ${stats.reaches} reaches (${stats.reachCells} cells), ${stats.hasChecks} has, ${stats.paths} paths, ${stats.nodeKinds} nodeKinds, ${stats.nbs} neighbour lists`);
    console.log(`   neighbour kinds ${JSON.stringify(stats.kinds)} moves ${JSON.stringify(stats.moves)}`);
    for (const k of ['stand', 'swim', 'climb']) assert.ok(stats.kinds[k] > 0, `${k} nodes occur`);
    for (const m of ['walk', 'up', 'drop', 'climb', 'descend', 'swim']) assert.ok(stats.moves[m] > 0, `${m} moves occur`);
    assert.ok(stats.goal > 100 && stats.partial > 50 && stats.none > 5);
    assert.strictEqual(core.stats.traps, 0); assert.ok(!core.stats.walkFallbacks);
});

// ---- the contract around it
t('the sliced async variants give the same answer, and the generators yield between slices', () => {
    const g = genWorld(99), bot = botFor(g, {}), w = W.fromBot(bot), s = { x: 0, y: g.H.get('0,0') + 1, z: 0 }, tg = cellGoal({ x: 17, y: g.H.get('17,9') + 1, z: 9 });
    setWalk(true);
    const it = P.planSteps(w, s, () => false, tg.h, { maxNodes: 1000, slice: 100 });
    let yields = 0, r; for (;;) { r = it.next(); if (r.done) break; yields++; }
    assert.ok(yields >= 9, `yielded ${yields}`); assert.strictEqual(r.value.expanded, 1000);
    const it2 = P.reachableSteps(w, s, { maxNodes: 500, slice: 50 }); let y2 = 0; for (;;) { const q = it2.next(); if (q.done) { assert.strictEqual(q.value.cells.length, 500); break; } y2++; }
    assert.ok(y2 >= 9, `reach yielded ${y2}`);
    setWalk(false);
    return Promise.all([P.planAsync(w, s, tg.isGoal, tg.h, { slice: 20 }), P.reachableAsync(w, s, { maxNodes: 800, slice: 20 })]).then(([pa, ra]) => {
        setWalk(true); const pb = P.plan(w, s, tg.isGoal, tg.h), rb = P.reachable(w, s, { maxNodes: 800 }); setWalk(false);
        assert.deepStrictEqual(pa, pb); assert.deepStrictEqual(ra.cells, rb.cells);
    });
});

t('a trap in Rust falls back to the JS search for that call and is counted; a throwing callback throws', () => {
    const g = genWorld(5), bot = botFor(g, {}), w = W.fromBot(bot), s = { x: 1, y: g.H.get('1,1') + 1, z: 1 }, tg = cellGoal({ x: 9, y: g.H.get('9,9') + 1, z: 9 });
    setWalk(false); const want = P.plan(w, s, tg.isGoal, tg.h); const wantR = P.reachable(w, s, { maxNodes: 300 });
    setWalk(true);
    const call = core.call, before = core.stats.walkFallbacks || 0;
    core.call = (name, ...a) => { if (name === 'walk_step') throw new WebAssembly.RuntimeError('unreachable'); return call(name, ...a); };
    try { assert.deepStrictEqual(P.plan(w, s, tg.isGoal, tg.h), want); assert.deepStrictEqual(P.reachable(w, s, { maxNodes: 300 }).cells, wantR.cells); } finally { core.call = call; }
    assert.strictEqual((core.stats.walkFallbacks || 0) - before, 2);
    const boom = new Error('goal exploded');
    assert.throws(() => P.plan(w, s, () => { throw boom; }, tg.h), (e) => e === boom);
    assert.deepStrictEqual(P.plan(w, s, tg.isGoal, tg.h), want, 'the search still works after a callback threw');
    setWalk(false);
});

t('off: no Rust call; a fake world without a bot keeps the JS path even when the part is on', () => {
    setWalk(false);          // (not the default: on Fabric 1.21.1 walk is ACCEPTED)
    const g = genWorld(7), bot = botFor(g, {}), w = W.fromBot(bot), s = { x: 0, y: g.H.get('0,0') + 1, z: 0 };
    const c0 = core.stats.calls; P.reachable(w, s, { maxNodes: 100 }); assert.strictEqual(core.stats.calls, c0, 'no Rust call when off');
    setWalk(true);
    const fake = { kindAt: (x, y, z) => (y <= 0 ? 'solid' : 'air'), shapesAt: () => [] };
    const c1 = core.stats.calls; const r = P.reachable(fake, { x: 0, y: 1, z: 0 }, { maxNodes: 50 }); assert.strictEqual(core.stats.calls, c1); assert.strictEqual(r.cells.length, 50);
    setWalk(false);
});

t('speed: the same searches in JS and Rust', () => {
    const g = genWorld(11), bot = botFor(g, {}), w = W.fromBot(bot), r = rng(3);
    const starts = []; for (let i = 0; i < 400 && starts.length < 12; i++) { const x = Math.floor(r() * 40) - 20, z = Math.floor(r() * 40) - 20, y = g.H.get(`${x},${z}`) + 1; if (W.standable(w, x, y, z)) starts.push({ x, y, z }); }
    const run = (on) => {
        setWalk(on); const t0 = process.hrtime.bigint(); let cells = 0, exp = 0;
        for (let rep = 0; rep < 3; rep++) for (const s of starts) {
            cells += P.reachable(w, s, { maxNodes: 3000, radius: 36 }).cells.length;
            exp += P.plan(w, s, () => false, cellGoal({ x: s.x + 30, y: s.y, z: s.z - 30 }).h, { maxNodes: 4000 }).expanded;
            exp += P.plan(w, s, cellGoal({ x: s.x + 9, y: s.y, z: s.z }).isGoal, cellGoal({ x: s.x + 9, y: s.y, z: s.z }).h).expanded;
        }
        return [Number(process.hrtime.bigint() - t0) / 1e6, cells, exp];
    };
    run(false); run(true);
    const [js, c1, e1] = run(false), [rs, c2, e2] = run(true); setWalk(false);
    assert.strictEqual(c1, c2); assert.strictEqual(e1, e2);
    console.log(`   ${starts.length * 3} x (reach 3000 + two plans): JS ${js.toFixed(0)} ms, Rust ${rs.toFixed(0)} ms (x${(js / rs).toFixed(1)}), ${c1} reach cells, ${e1} expansions`);
    console.log(`   in the parity runs above: JS ${stats.jsMs.toFixed(0)} ms, Rust ${stats.rsMs.toFixed(0)} ms (x${(stats.jsMs / Math.max(1, stats.rsMs)).toFixed(1)})`);
    assert.ok(rs < js, 'Rust is faster');
});

(async () => {
    for (const [name, f] of queue) { await f(); n++; console.log(`ok - ${name}`); }
    console.log(`\n${n} core walk tests passed`);
})().catch((e) => { console.error(e); process.exit(1); });
