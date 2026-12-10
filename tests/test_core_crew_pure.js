'use strict';
// The crew's path search in Rust (rust/aipcore/src/crew.rs, TASK-20261201-086, docs/proposed/CORE-RUST-v1.md) against its JS original (src/build/move.js planJs) on
// generated 1.21.1 worlds: terrain with holes, water (still and falling), lava (sealed and open), slabs, ladders, vines, powder snow, fences, beds, trapdoors, unloaded chunks,
// the job's rules with random answers (some absent), overlays, boxes, flood mode, and the time budget on a clock driven by the search itself. Every output must be
// identical: the path, and plan.last's why, nodes, closest, best, placed, region and all. Then a trap falls back to JS, and a speed comparison on the same searches.
// CREW_N sets the number of generated searches (default 1500).
const assert = require('assert');
const M = require('../src/build/move');
const core = require('../src/core');

process.env.CORE_RUST_CREW = '1';
assert.ok(core.wasm() && core.wasm().crew_begin, `the wasm has no crew search (scripts/core/build.sh): ${core.stats.loadError}`);

const reg = require('prismarine-registry')('1.21.1');
const ID = (name, r) => { const b = reg.blocksByName[name]; assert.ok(b, name); return r === undefined ? b.defaultState : b.minStateId + Math.floor(r * (b.maxStateId - b.minStateId + 1)); };
const AIR = ID('air');
const key = (x, y, z) => `${x},${y},${z}`;

function rng(seed) { let a = seed >>> 0; return () => { a = (a + 0x6d2b79f5) >>> 0; let t = a; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const hash = (s, k, x, y, z) => { let h = Math.imul(s ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul(k, 0xc2b2ae35) ^ Math.imul(x, 0x27d4eb2f) ^ Math.imul(y, 0x165667b1) ^ Math.imul(z, 0xd3a2646c); h ^= h >>> 15; h = Math.imul(h, 0x2c1b3c6d); h ^= h >>> 12; return (h >>> 0) / 4294967296; };

/** A world of cells (Map 'x,y,z' -> state id, air elsewhere) as a mineflayer bot's chunk store; `gone`: chunk keys 'cx,cz' not loaded. */
function fakeBot(cells, gone, tools) {
    const at = (x, y, z) => { const s = cells.get(key(x, y, z)); return s === undefined ? AIR : s; };
    const loaded = (x, z) => !gone.has(`${x >> 4},${z >> 4}`);
    const world = {
        getColumnAt(p) { const x = Math.floor(p.x), z = Math.floor(p.z); if (!loaded(x, z)) return null; const cx = x >> 4, cz = z >> 4; return { getBlockStateId: (q) => at(cx * 16 + q.x, q.y, cz * 16 + q.z) }; },
        getBlockStateId(p) { return at(p.x, p.y, p.z); },
    };
    return { username: 'c1', registry: reg, world, version: '1.21.1', inventory: { items: () => tools }, blockAt: () => null };
}

const MISC = ['smooth_stone_slab', 'oak_slab', 'ladder', 'vine', 'powder_snow', 'cobweb', 'magma_block', 'oak_fence', 'white_bed', 'oak_trapdoor', 'soul_sand', 'chest', 'redstone_wire',
    'short_grass', 'snow', 'scaffolding', 'fire', 'soul_fire', 'bamboo', 'cactus', 'farmland', 'glass', 'oak_leaves', 'sweet_berry_bush', 'campfire', 'dirt_path', 'water', 'lava', 'bedrock',
    'cobblestone_wall', 'repeater', 'daylight_detector', 'hopper', 'torch', 'twisting_vines', 'seagrass', 'oak_stairs', 'mud', 'iron_bars', 'glass_pane'];

/** A random world around the origin (x, z in -12..27, ground about y 64) and a fake bot over it. */
function makeWorld(r) {
    const cells = new Map(), set = (x, y, z, s) => cells.set(key(x, y, z), s);
    const X0 = -12, X1 = 27, base = 60 + Math.floor(r() * 6), rough = r() * 3;
    const top = new Map();
    for (let x = X0; x <= X1; x++) for (let z = X0; z <= X1; z++) {
        let h = base + Math.round(Math.sin(x / 4 + r() * 0.3) * rough + Math.cos(z / 5) * rough);
        if (r() < 0.04) h -= 2 + Math.floor(r() * 8);          // a hole
        if (r() < 0.03) h += 1 + Math.floor(r() * 5);          // a step or a column
        top.set(`${x},${z}`, h);
        for (let y = 50; y <= h; y++) set(x, y, z, y === h ? ID(r() < 0.7 ? 'grass_block' : 'stone') : y > h - 3 ? ID('dirt') : ID(r() < 0.03 ? 'lava' : 'stone'));
    }
    // a pool, a lava pocket open to the air, a waterfall
    const pool = () => { const cx = X0 + Math.floor(r() * 36), cz = X0 + Math.floor(r() * 36), w = 1 + Math.floor(r() * 4); return [cx, cz, w]; };
    if (r() < 0.6) { const [cx, cz, w] = pool(); for (let x = cx; x < cx + w; x++) for (let z = cz; z < cz + w; z++) { const h = top.get(`${x},${z}`); if (h === undefined) continue; for (let d = 0; d < 1 + Math.floor(r() * 3); d++) set(x, h - d, z, ID('water')); } }
    if (r() < 0.4) { const [cx, cz, w] = pool(); for (let x = cx; x < cx + w; x++) for (let z = cz; z < cz + w; z++) { const h = top.get(`${x},${z}`); if (h !== undefined) set(x, h, z, ID('lava', r())); } }
    if (r() < 0.3) { const [cx, cz] = pool(); const h = top.get(`${cx},${cz}`); if (h !== undefined) for (let d = 1; d < 6; d++) set(cx, h + d, cz, ID('water', 0.55 + r() * 0.4)); }
    // odd blocks on the ground and in the air, with random states
    const nMisc = Math.floor(r() * 160);
    for (let i = 0; i < nMisc; i++) {
        const x = X0 + Math.floor(r() * 40), z = X0 + Math.floor(r() * 40), h = top.get(`${x},${z}`), n = MISC[Math.floor(r() * MISC.length)];
        const y = r() < 0.8 ? h + 1 : h + 2 + Math.floor(r() * 6);
        set(x, y, z, ID(n, r() < 0.5 ? undefined : r()));
    }
    // a floating platform
    if (r() < 0.4) { const cx = X0 + Math.floor(r() * 30), cz = X0 + Math.floor(r() * 30), y = base + 4 + Math.floor(r() * 6); for (let x = cx; x < cx + 4; x++) for (let z = cz; z < cz + 3; z++) set(x, y, z, ID(r() < 0.8 ? 'oak_planks' : 'smooth_stone_slab', r())); }
    const gone = new Set();
    if (r() < 0.3) gone.add(`${r() < 0.5 ? -1 : 1},${r() < 0.5 ? 0 : 1}`);
    const tools = r() < 0.5 ? [] : [{ name: 'iron_pickaxe', count: 1, type: reg.itemsByName.iron_pickaxe.id }, ...(r() < 0.5 ? [{ name: 'stone_shovel', count: 1, type: reg.itemsByName.stone_shovel.id }] : [])];
    return { bot: fakeBot(cells, gone, tools), top, X0, gone };
}

/** The job's rules with random answers (fixed per cell and seed), each present or not. */
function makeRules(r, s, start) {
    const p = (k, x, y, z) => hash(s, k, x, y, z);
    const own = new Set(); const hcol = Math.floor(r() * 7);
    for (let d = 1; d <= hcol; d++) own.add(key(start.x, start.y - d, start.z));
    const R = { canDig: (x, y, z, b) => !/bedrock|chest/.test(b.name) && p(1, x, y, z) < 0.85 };
    const maybe = (n, f) => { if (r() < 0.7) R[n] = f; };
    maybe('ownTemp', (x, y, z) => own.has(key(x, y, z)) || p(2, x, y, z) < 0.04);
    maybe('occupied', (x, y, z) => p(3, x, y, z) < 0.03);
    maybe('othersMove', (x, y, z) => p(4, x, y, z) < 0.03);
    maybe('columnBusy', (x, z) => p(5, x, 0, z) < 0.1);
    maybe('buildBlock', (x, y, z) => (p(6, x, y, z) < 0.1 ? 'stone' : null));
    maybe('tempCost', (x, y, z, view) => { const v = p(7, x, y, z); assert.ok(view && view.raw); return v < 0.05 ? Infinity : v < 0.08 ? undefined : v < 0.2 ? 60 : 0; });
    maybe('noPillar', (x, y, z) => p(8, x, y, z) < 0.1);
    maybe('noTemp', (x, y, z) => p(9, x, y, z) < 0.05);
    maybe('doomed', (x, y, z) => p(10, x, y, z) < 0.03);
    maybe('othersTemp', (x, y, z) => p(11, x, y, z) < 0.05);
    maybe('noBridge', (x, y, z, tx, tz) => p(12, x * 7 + tx, y, z * 7 + tz) < 0.1);
    return R;
}

let clock = null;
const realNow = Date.now;
Date.now = () => (clock === null ? realNow() : clock);

/** One search case: start, goal, options; `pops` counts the goal's calls (one per node taken from the heap). */
function makeCase(r, s) {
    const w = makeWorld(r);
    const pick = () => { const x = w.X0 + 2 + Math.floor(r() * 36), z = w.X0 + 2 + Math.floor(r() * 36); return { x, y: w.top.get(`${x},${z}`) + 1, z }; };
    const start = r() < 0.9 ? pick() : { x: Math.floor(r() * 20), y: 60 + Math.floor(r() * 12), z: Math.floor(r() * 20) };
    const to = r() < 0.85 ? pick() : { x: start.x + Math.floor(r() * 9) - 4, y: start.y + Math.floor(r() * 9) - 2, z: start.z + Math.floor(r() * 9) - 4 };
    const g0 = r();
    const goal = g0 < 0.75 ? (x, y, z) => x === to.x && y === to.y && z === to.z : g0 < 0.85 ? (x, y) => y >= to.y : (x, y, z) => Math.abs(x - to.x) + Math.abs(z - to.z) <= 1 && y === to.y;
    const o = { maxNodes: 100 + Math.floor(r() * 3000), temps: r() < 0.3 ? 0 : Math.floor(r() * 24), maxDrop: r() < 0.5 ? 4 : 6, lavaCost: r() < 0.8 ? 0 : 60, leanDepth: r() < 0.8 ? 4 : 2, budgetMs: 1e9 };
    if (r() < 0.15) { o.flood = true; o.maxNodes = 50 + Math.floor(r() * 2000); }
    if (r() < 0.15) o.box = { x0: start.x - 6, y0: start.y - 4, z0: start.z - 6, x1: start.x + 6, y1: start.y + 6, z1: start.z + 6 };
    const rules = makeRules(r, s, start);
    const over = [];
    if (r() < 0.2) for (let i = 0; i < 6; i++) over.push([key(start.x + Math.floor(r() * 5) - 2, start.y + Math.floor(r() * 4) - 2, start.z + Math.floor(r() * 5) - 2), ['free', 'solid', 'water', 'avoid', 'unknown', 'weird'][Math.floor(r() * 6)]]);
    return { w, start, to, goal: o.flood ? () => false : goal, o, rules, over };
}

const pops = { n: 0 };
async function runOne(fn, cs, tick) {
    const view = new M.View(cs.w.bot, cs.rules);
    for (const [k, v] of cs.over) view.over.set(k, v);
    const out = {};
    const goal = (x, y, z) => { pops.n++; if (tick) clock += tick; return cs.goal(x, y, z); };
    const path = await fn(view, cs.start, goal, cs.to, { ...cs.o, out });
    return { path, out };
}
/** plan.last as plain data (Maps as entry lists, node chains as lists of cells and fields). */
function plain(out) {
    const chain = (nd) => { const a = []; for (let q = nd; q; q = q.p) a.push({ ...q, p: undefined }); return a; };
    const r = {};
    for (const k of Object.keys(out)) {
        const v = out[k];
        if (k === 'all') r.all = v ? [...v].map(([kk, nd]) => [kk, chain(nd)]) : v;
        else if (v instanceof Map) r[k] = [...v];
        else r[k] = v;
    }
    if (out.region) assert.strictEqual(out.region, out.best, 'region is best itself');
    return r;
}

(async () => {
    const N = Number(process.env.CREW_N || 1500);
    const seen = { found: 0, nodes: 0, 'no more cells': 0, time: 0, flood: 0 };
    let checked = 0;
    // 1. generated cases, both versions, outputs identical
    for (let i = 0; i < N; i++) {
        const s = 1000 + i, cs = makeCase(rng(s), s);
        const timed = i % 10 === 9;          // a tenth on the search's own clock with a small budget: why 'time' at the same node
        if (timed) { cs.o.budgetMs = 20 + (i % 7) * 15; cs.o.maxNodes = 4000; }
        clock = timed ? 1e12 : null;
        const js = await runOne(M.planJs, cs, timed ? 1 : 0);
        clock = timed ? 1e12 : null;
        const before = M.PLANS.rust || 0;
        const rs = await runOne(M.plan0, cs, timed ? 1 : 0);
        clock = null;
        assert.strictEqual((M.PLANS.rust || 0) - before, 1, 'the Rust search ran');
        const ctx = `case ${i} (seed ${s}, ${cs.o.flood ? 'flood' : 'walk'}, temps ${cs.o.temps}, maxNodes ${cs.o.maxNodes})`;
        assert.deepStrictEqual(rs.path, js.path, `${ctx}: path`);
        assert.deepStrictEqual(plain(rs.out), plain(js.out), `${ctx}: plan.last`);
        if (js.path) seen.found++; else seen[js.out.why]++;
        if (cs.o.flood) seen.flood++;
        checked++;
        // (core.worlds holds each world's stateAt, which holds the case's bot and its cells: released here, else 1500 worlds stay live, about 1.4 MB each,
        // and node's default 2 GB heap on the GitHub runner ran out, run 48413542416)
        core.dropWorld(core.hostWorldOf(cs.w.bot));
    }
    assert.strictEqual(M.PLANS.rustTraps || 0, 0, 'no trap');
    console.log(`ok - ${checked} searches identical in JS and Rust (${JSON.stringify(seen)})`);
    if (N >= 100) for (const k of ['found', 'nodes', 'no more cells', 'time', 'flood']) assert.ok(seen[k] > 0, `cases with ${k}`);

    // 2. a trap in Rust: the JS search for that call, counted
    {
        const cs = makeCase(rng(7), 7), js = await runOne(M.planJs, cs);
        const call = core.call;
        core.call = (name, ...a) => { if (name === 'crew_run') { core.call = call; throw new WebAssembly.RuntimeError('unreachable'); } return call(name, ...a); };
        const t0 = M.PLANS.rustTraps || 0, rs = await runOne(M.plan0, cs);
        core.call = call;
        assert.strictEqual((M.PLANS.rustTraps || 0) - t0, 1);
        assert.deepStrictEqual(rs.path, js.path);
        console.log('ok - a trap falls back to the JS search and is counted');
    }

    // 3. off: the JS search (no Rust call)
    {
        process.env.CORE_RUST_CREW = '0';
        const cs = makeCase(rng(9), 9), n0 = M.PLANS.rust || 0;
        await runOne(M.plan0, cs);
        assert.strictEqual(M.PLANS.rust || 0, n0);
        process.env.CORE_RUST_CREW = '1';
        console.log('ok - CORE_RUST_CREW=0 runs the JS search');
    }

    // 4. speed on the same searches (long walks and floods), nodes taken from the heap per second
    {
        const cases = []; for (let i = 0; i < 30; i++) { const s = 50000 + i, cs = makeCase(rng(s), s); cs.o.maxNodes = 20000; cases.push(cs); }
        const speed = async (fn) => { pops.n = 0; const t0 = process.hrtime.bigint(); for (const cs of cases) await runOne(fn, cs); const ms = Number(process.hrtime.bigint() - t0) / 1e6; return { ms, nodes: pops.n }; };
        await speed(M.planJs); await speed(M.plan0);          // warm-up (JIT, the table)
        const j = await speed(M.planJs), r = await speed(M.plan0);
        assert.strictEqual(r.nodes, j.nodes);
        console.log(`ok - speed: ${j.nodes} nodes, JS ${j.ms.toFixed(0)} ms (${Math.round(j.nodes / j.ms)} k nodes/s), Rust ${r.ms.toFixed(0)} ms (${Math.round(r.nodes / r.ms)} k nodes/s), ${(j.ms / r.ms).toFixed(1)}x`);
    }
    Date.now = realNow;
    console.log('\ncore crew tests passed');
})().catch((e) => { console.error(e); process.exit(1); });
