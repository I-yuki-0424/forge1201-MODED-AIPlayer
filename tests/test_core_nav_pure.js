'use strict';
// NAV in Rust (src/nav/rust.js, rust/aipcore/src/nav.rs) against its JS original (src/nav/plan.js) on generated worlds with real 1.21.1 state ids: thousands of searches through the same
// fromBot world, exact equality of the results (path, kinds, moves, dug cells, placed cells, rounded costs, expanded, partial), the async slicing, and a speed comparison.
// The world is procedural terrain with caves, water, lava, falling blocks, ladders, vines, leaves, partial blocks and fixtures; the options vary like the walker's (pack, protected cells, keep, temp blocks,
// avoided floors, noPlace/noDig, block limit, max drop, foreign floor, weights, radii, slices, the walker's score).
const assert = require('assert');
const core = require('../src/core');
const P = require('../src/nav/plan');
const R = require('../src/nav/rust');
const W = require('../src/skills/world');
const reg = require('prismarine-registry')('1.21.1');

const t0 = Date.now();
let n = 0;
const t = (name, f) => { const r = f(); n++; console.log(`ok - ${name}`); return r; };
assert.ok(core.wasm(), `the wasm core is not loaded: ${core.stats.loadError} (scripts/core/build.sh)`);

function rng(seed) { let a = seed >>> 0; return () => { a = (a + 0x6D2B79F5) >>> 0; let x = Math.imul(a ^ (a >>> 15), 1 | a); x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x; return ((x ^ (x >>> 14)) >>> 0) / 4294967296; }; }
const hash = (x, y, z, s) => { let h = Math.imul(x, 73856093) ^ Math.imul(y, 19349663) ^ Math.imul(z, 83492791) ^ Math.imul(s, 2654435761); h = Math.imul(h ^ (h >>> 13), 1274126177); return (h ^ (h >>> 16)) >>> 0; };
const SID = (name) => { const b = reg.blocksByName[name]; return b ? b.defaultState : null; };

// the world: x, z in [-64, 63] (eight chunks each way), y in [Y0, Y0 + H); outside the box the chunk is not loaded
const X0 = -64, Z0 = -64, SX = 128, SZ = 128, Y0 = 30, H = 90;
function generate(seed) {
    const r = rng(seed), cells = new Int32Array(SX * H * SZ);
    const idx = (x, y, z) => ((x - X0) * H + (y - Y0)) * SZ + (z - Z0);
    const at = (x, y, z) => (y < Y0 ? SID('stone') : y >= Y0 + H ? 0 : cells[idx(x, y, z)]);
    const set = (x, y, z, s) => { if (s !== null && x >= X0 && x < X0 + SX && z >= Z0 && z < Z0 + SZ && y >= Y0 && y < Y0 + H) cells[idx(x, y, z)] = s; };
    const air = 0, stone = SID('stone');
    // heightmap: sums of a few random sine waves
    const waves = Array.from({ length: 4 }, () => ({ fx: (r() * 0.2 + 0.03), fz: (r() * 0.2 + 0.03), p: r() * 6, a: 2 + r() * 7 }));
    const sea = 60 + Math.floor(r() * 5), rough = 0.2 + r() * 0.9;
    const height = (x, z) => Math.round(66 + rough * waves.reduce((s, w) => s + w.a * Math.sin(x * w.fx + w.p) * Math.cos(z * w.fz + w.p * 0.7), 0));
    const top = new Int32Array(SX * SZ);
    const surf = [SID('grass_block'), SID('grass_block'), SID('sand'), SID('gravel'), SID('snow_block'), SID('mud'), SID('dirt_path'), SID('soul_sand')];
    for (let x = X0; x < X0 + SX; x++) for (let z = Z0; z < Z0 + SZ; z++) {
        const h = Math.min(Y0 + H - 6, Math.max(Y0 + 5, height(x, z)));
        top[(x - X0) * SZ + (z - Z0)] = h;
        const sf = surf[hash(x >> 3, 0, z >> 3, seed) % surf.length];
        for (let y = Y0; y <= h; y++) set(x, y, z, y === h ? sf : y >= h - 3 ? SID('dirt') : (y < 40 && hash(x, y, z, seed) % 40 === 0 ? SID('deepslate') : stone));
        for (let y = h + 1; y <= sea; y++) set(x, y, z, SID('water'));
    }
    const topAt = (x, z) => top[(x - X0) * SZ + (z - Z0)];
    const pick = (a) => a[Math.floor(r() * a.length)];
    const sphere = (cx, cy, cz, rad, s) => { for (let x = cx - rad; x <= cx + rad; x++) for (let y = cy - rad; y <= cy + rad; y++) for (let z = cz - rad; z <= cz + rad; z++) if ((x - cx) ** 2 + (y - cy) ** 2 + (z - cz) ** 2 <= rad * rad + 1) set(x, y, z, s); };
    const rx = () => X0 + 4 + Math.floor(r() * (SX - 8)), rz = () => Z0 + 4 + Math.floor(r() * (SZ - 8));
    // caves, some flooded or with lava
    for (let i = 0; i < 22; i++) { const x = rx(), z = rz(), y = Y0 + 8 + Math.floor(r() * 40); const rad = 2 + Math.floor(r() * 4); sphere(x, y, z, rad, air); const f = r(); if (f < 0.15) sphere(x, y - 1, z, rad - 1, SID('water')); else if (f < 0.25) sphere(x, y - 1, z, rad - 1, SID('lava')); }
    // shafts to the surface
    for (let i = 0; i < 6; i++) { const x = rx(), z = rz(); for (let y = Y0 + 20; y <= topAt(x, z); y++) set(x, y, z, air); }
    // trees, cacti, berry bushes, vines, ladders, bamboo, partial blocks, fixtures, falling blocks, powder snow, webs
    const SOLIDS = ['obsidian', 'bedrock', 'netherrack', 'glass', 'ice', 'chest', 'oak_planks', 'cobblestone', 'oak_log', 'iron_block', 'bamboo_block', 'honey_block', 'slime_block', 'red_sand', 'gravel', 'sand', 'oak_leaves', 'cobweb', 'powder_snow', 'magma_block', 'cactus', 'sweet_berry_bush', 'scaffolding', 'pointed_dripstone', 'oak_slab', 'oak_fence', 'cobblestone_wall', 'oak_door', 'oak_trapdoor', 'snow', 'farmland', 'oak_stairs', 'anvil', 'torch', 'short_grass', 'poppy', 'tall_grass', 'ladder', 'vine', 'kelp', 'seagrass', 'tall_seagrass', 'bubble_column', 'fire', 'cave_air', 'nether_portal', 'white_concrete_powder', 'water_cauldron', 'dripstone_block', 'oak_sign', 'lantern', 'bamboo', 'cake', 'lava'];
    const names = SOLIDS.filter((nm) => SID(nm) !== null);
    for (let i = 0; i < 420; i++) {
        const x = rx(), z = rz(), h = topAt(x, z), kind = r();
        if (kind < 0.25) { const nm = pick(names); const ht = 1 + Math.floor(r() * 4); for (let k = 1; k <= ht; k++) set(x, h + k, z, SID(nm)); }
        else if (kind < 0.40) { for (let k = 1; k <= 5; k++) set(x, h + k, z, SID('oak_log')); sphere(x, h + 5, z, 2, SID('oak_leaves')); }
        else if (kind < 0.50) { const ht = 3 + Math.floor(r() * 12); for (let k = 0; k < ht; k++) set(x, h + k, z, SID('ladder')); for (let k = 0; k < ht; k++) set(x, h + k, z + 1, stone); }
        else if (kind < 0.60) { const ht = 3 + Math.floor(r() * 10); for (let k = 0; k < ht; k++) { set(x, h + k, z, SID('vine')); set(x + 1, h + k, z, stone); } }
        else if (kind < 0.72) { const ex = 1 + Math.floor(r() * 4), ez = 1 + Math.floor(r() * 4), ht = 2 + Math.floor(r() * 6); const nm = pick(['stone', 'cobblestone', 'dirt', 'sand', 'gravel', 'deepslate', 'netherrack', 'obsidian']); for (let a = 0; a < ex; a++) for (let b = 0; b < ez; b++) for (let k = 1; k <= ht; k++) set(x + a, h + k, z + b, SID(nm)); }
        else if (kind < 0.82) { const l = 4 + Math.floor(r() * 10); for (let a = 0; a < l; a++) for (let k = 1; k <= 3; k++) set(x + a, h + k, z, stone); }
        else if (kind < 0.90) { sphere(x, h - 1, z, 2 + Math.floor(r() * 2), air); sphere(x, h - 2, z, 1, SID(pick(['water', 'lava', 'air']))); }
        else { const nm = pick(names); set(x, h, z, SID(nm)); set(x, h + 1, z, SID(nm)); }
    }
    // a flat quiet area around the origin with ground, so that starts and goals are common
    const g0 = 66; for (let x = -8; x <= 8; x++) for (let z = -8; z <= 8; z++) { for (let y = g0 + 1; y <= g0 + 8; y++) set(x, y, z, air); set(x, g0, z, SID('grass_block')); for (let y = Y0; y < g0; y++) set(x, y, z, stone); }
    return { at, cells, topAt };
}

function mockBot(world, opts = {}) {
    const cols = new Map();
    const col = (cx, cz) => { const k = cx * 65536 + cz; let c = cols.get(k); if (!c) { c = { getBlockStateId: (p) => world.at(cx * 16 + p.x, p.y, cz * 16 + p.z) }; cols.set(k, c); } return c; };
    const inside = (cx, cz) => cx * 16 >= X0 && cx * 16 < X0 + SX && cz * 16 >= Z0 && cz * 16 < Z0 + SZ;
    const bot = {
        version: '1.21.1', registry: reg,
        world: { getBlockStateId: (p) => world.at(p.x, p.y, p.z), getColumnAt: (p) => { const cx = p.x >> 4, cz = p.z >> 4; return inside(cx, cz) ? col(cx, cz) : null; } },
        __noVines: !!opts.noVines,
    };
    return bot;
}

// the pack: a dig cost by name from the registry's hardness, like go.js digCostFor (without the fixtures), with the tool tier of the case
function digFor(tier) {
    if (tier === 0) return null;
    const memo = new Map();
    return (name) => {
        if (memo.has(name)) return memo.get(name);
        const b = reg.blocksByName[name]; let c = null;
        if (b && b.diggable !== false && Number.isFinite(b.hardness) && b.hardness >= 0 && b.hardness < 20 && !/^(chest|bedrock|ladder)$/.test(name)) { c = b.hardness * (tier === 1 ? 0.5 : tier === 2 ? 2.5 : 6); if (c > 12) c = null; }
        memo.set(name, c); return c;
    };
}

function makeCases(count, seed0) {
    const out = [];
    for (let wi = 0; out.length < count; wi++) {
        const seed = seed0 + wi * 7919, r = rng(seed ^ 0x5bd1e995);
        const world = generate(seed), bot = mockBot(world, { noVines: wi % 5 === 4 });
        const w = W.fromBot(bot);
        assert.ok(w.bot === bot && w.sid);
        const hs = hash.bind(null);
        for (let ci = 0; ci < 70 && out.length < count; ci++) {
            const salt = Math.floor(r() * 1e6);
            const sx = Math.floor(r() * 90) - 45, sz = Math.floor(r() * 90) - 45;
            let start = null;
            for (let tries = 0; tries < 80 && !start; tries++) {
                const x = ci % 3 === 0 ? Math.floor(r() * 12) - 6 : sx, z = ci % 3 === 0 ? Math.floor(r() * 12) - 6 : sz, y = ci % 3 === 0 ? 67 : 40 + Math.floor(r() * 50);
                const c = { x: x + (tries > 40 ? Math.floor(r() * 7) - 3 : 0), y, z };
                if (P.nodeKindOf(P.view(w), c.x, c.y, c.z, false)) start = c;
            }
            if (!start) start = { x: sx, y: 70, z: sz, ground: r() < 0.5 };
            if (r() < 0.1) start.placed = true;
            if (r() < 0.05) start.ground = true;
            const dx = Math.floor(r() * 50) - 25, dz = Math.floor(r() * 50) - 25, ty = start.y + Math.floor(r() * 30) - 15;
            const near = [1, 1, 0, 2, 3][Math.floor(r() * 5)], nearY = [1, 1, 0, 2, 8][Math.floor(r() * 5)];
            const surface = r() < 0.15;
            const goal = surface ? P.surfaceGoal(w, { ...start, ...(r() < 0.5 ? { surfaceY: 70 + Math.floor(r() * 20) } : {}) })
                : P.cellGoal({ x: start.x + dx, y: r() < 0.8 ? ty : undefined, z: start.z + dz }, { near, nearY });
            const tier = [0, 1, 1, 2, 3][Math.floor(r() * 5)];
            const o = { maxNodes: [400, 1000, 2500, 5000][Math.floor(r() * 4)], radius: [10, 30, 96][Math.floor(r() * 3)] };
            const dg = digFor(tier); if (dg) o.dig = dg;
            if (r() < 0.6) o.protectedCell = (x, y, z) => hs(x, y, z, salt) % 23 === 0;
            if (r() < 0.2) o.noDig = true;
            if (r() < 0.2) o.noPlace = true;
            if (r() < 0.3) o.keep = (x, y, z) => hs(x, y, z, salt + 1) % 29 === 0;
            if (r() < 0.3) o.isTemp = (x, y, z) => hs(x, y, z, salt + 2) % 11 === 0;
            if (r() < 0.2) o.blocks = Math.floor(r() * 12);
            if (r() < 0.1) o.maxDrop = 5 + Math.floor(r() * 10);
            if (r() < 0.15) o.foreignFloor = true;
            if (r() < 0.2) o.weight = 1;
            if (r() < 0.3) o.slice = [13, 50, 200][Math.floor(r() * 3)];
            if (!surface && r() < 0.6) { const y0 = start.y; o.score = Object.assign((nn) => goal.h(nn) + 0.6 * Math.max(0, y0 - nn.y - 2), { nav: { y0 } }); }
            else if (surface && r() < 0.5) o.score = Object.assign((nn) => goal.h(nn), { nav: { y0: null } });
            bot.__avoidFloor = null;
            const avoid = r() < 0.25 ? salt + 3 : 0;
            out.push({ w, bot, start, goal, o, avoid, fn: ci % 2 ? 'plan' : 'search' });
        }
    }
    return out;
}

function run(cases, how) {
    process.env.CORE_RUST_NAV = how;
    const res = new Array(cases.length), t = performance.now();
    for (let i = 0; i < cases.length; i++) {
        const c = cases[i];
        c.bot.__avoidFloor = c.avoid ? (x, y, z) => hash(x, y, z, c.avoid) % 31 === 0 : null;
        res[i] = P[c.fn](c.w, c.start, c.goal, { ...c.o });
    }
    return { res, ms: performance.now() - t };
}

const cases = makeCases(Number(process.env.NAV_CASES) || 360, 1201);
const trap0 = core.stats.traps;
const js = run(cases, '0');
assert.strictEqual(R.stats.rust, 0, 'CORE_RUST_NAV=0 must not touch Rust');
const rs = run(cases, '1');

t(`${cases.length} searches: Rust equals JS exactly`, () => {
    let nulls = 0, partial = 0, full = 0, foot = 0, placed = 0, dug = 0, expanded = 0;
    const moves = new Set();
    for (let i = 0; i < cases.length; i++) {
        try { assert.deepStrictEqual(rs.res[i], js.res[i]); } catch (e) { console.error(`case ${i} (${cases[i].fn}) differs`); console.error(JSON.stringify(js.res[i]).slice(0, 1500)); console.error(JSON.stringify(rs.res[i]).slice(0, 1500)); throw e; }
        const r = js.res[i];
        if (!r) { nulls++; continue; }
        r.partial ? partial++ : full++; if (r.foot) foot++; expanded += r.expanded;
        for (const nd of r.path) { moves.add(nd.move); if (nd.place) placed++; if (nd.dig.length) dug++; }
    }
    console.log(`  full ${full}, partial ${partial}, no start ${nulls}, on foot ${foot}, nodes with a placed block ${placed}, with dug cells ${dug}, expanded ${expanded}; moves seen: ${[...moves].sort().join(' ')}`);
    assert.ok(full > cases.length * 0.3 && partial > 20 && dug > 50 && placed > 50, 'the generated cases cover full and partial plans, digging and placing');
    for (const m of ['walk', 'up', 'drop', 'dig', 'digdown', 'pillar', 'bridge', 'climb', 'swim', 'descend']) assert.ok(moves.has(m), `the cases never made a ${m} move`);
    assert.strictEqual(core.stats.traps, trap0, 'no trap');
    assert.ok(R.stats.rust >= cases.length, `Rust ran ${R.stats.rust} searches`);
    assert.strictEqual(R.stats.traps, 0);
});

t('speed', () => {
    const per = js.ms / rs.ms;
    console.log(`  JS ${js.ms.toFixed(0)} ms, Rust ${rs.ms.toFixed(0)} ms for the same ${cases.length} searches: ${per.toFixed(2)}x`);
    assert.ok(rs.ms < js.ms, 'the Rust search is not slower than the JS one');
});

(async () => {
    process.env.CORE_RUST_NAV = '1';
    let slices = 0;
    const sample = cases.filter((c, i) => c.fn === 'plan' && js.res[i] && js.res[i].expanded > 300).slice(0, 12);
    assert.ok(sample.length >= 6, `${sample.length} long searches`);
    for (const c of sample) {
        c.bot.__avoidFloor = c.avoid ? (x, y, z) => hash(x, y, z, c.avoid) % 31 === 0 : null;
        const o = { ...c.o, slice: 40 };
        process.env.CORE_RUST_NAV = '0';
        const a = await P.planAsync(c.w, c.start, c.goal, { ...o, stats: { cpuMs: 0 } });
        process.env.CORE_RUST_NAV = '1';
        const st = { cpuMs: 0 }, before = R.stats.rust;
        const b = await P.planAsync(c.w, c.start, c.goal, { ...o, stats: st });
        assert.deepStrictEqual(b, a);
        assert.ok(R.stats.rust > before && st.cpuMs > 0);
        slices += b.expanded / 40;
    }
    console.log(`ok - planAsync with slice 40 equals JS on ${sample.length} long searches (${Math.round(slices)} slices)`);

    // fakes and unknown things stay on JS: no state ids, no goal spec, a custom score
    process.env.CORE_RUST_NAV = '1';
    const fake = { kindAt: (x, y, z) => (y <= 63 ? 'solid' : 'air'), nameAt: () => 'stone' };
    const before = R.stats.rust;
    const r = P.search(fake, { x: 0, y: 64, z: 0 }, P.cellGoal({ x: 5, y: 64, z: 0 }), {});
    assert.ok(!r.partial && R.stats.rust === before, 'a fake world runs in JS');
    const c = cases[3];
    P.search(c.w, c.start, { ...c.goal, spec: undefined }, { ...c.o });
    P.search(c.w, c.start, c.goal, { ...c.o, score: (nn) => c.goal.h(nn) });
    assert.strictEqual(R.stats.rust, before, 'a goal without spec and an unlabelled score run in JS');
    // a trap or exception falls back to JS: a protectedCell that throws on its first call in Rust is thrown again by the JS run, so use a throwing dig that succeeds in JS the second time
    let calls = 0;
    const c2 = cases.find((cc, i) => js.res[i] && cc.o.dig && cc.fn === 'search' && js.res[i].path.some((nd) => nd.dig.length));
    const flaky = (name) => { if (++calls === 1) throw new Error('flaky'); return c2.o.dig(name); };
    c2.bot.__avoidFloor = c2.avoid ? (x, y, z) => hash(x, y, z, c2.avoid) % 31 === 0 : null;
    const tr0 = R.stats.traps;
    const fb = P.search(c2.w, c2.start, c2.goal, { ...c2.o, dig: flaky });
    assert.strictEqual(R.stats.traps, tr0 + 1, 'the exception was counted');
    process.env.CORE_RUST_NAV = '0';
    assert.deepStrictEqual(fb, P.search(c2.w, c2.start, c2.goal, { ...c2.o }), 'the JS fallback gives the JS result');
    console.log('ok - fakes, unlabelled goals and scores, and an exception inside a Rust search run or fall back to JS');
    console.log(`\n${n + 2} core nav tests passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
})().catch((e) => { console.error(e); process.exit(1); });
