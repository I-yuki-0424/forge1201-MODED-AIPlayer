'use strict';
// L3 parity fixtures of rust/aipbot/src/build/mover (TASK-20261201-087 stage 3, the port of src/build/move.js): the mover's pure parts run over generated
// 1.21.1 worlds, their outputs written as gzip JSON that rust/aipbot/tests/build_mover_l3.rs reads and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/build_mover_fixtures.js [--out rust/aipbot/tests/fixtures] [--n 300]
//
// Cases (seeded, the file is the same on every run):
// - plan: move.js plan0 (the Rust core in wasm, CORE_RUST_CREW=1: the JS default on the profile) on the worlds and rules of tests/test_core_crew_pure.js
//   (terrain, holes, water, lava, slabs, ladders, vines, powder snow, beds, trapdoors, unloaded chunks; the job's rules as seeded hashes, some absent;
//   overlays, boxes, floods; a tenth on the search's own clock with a small budget): the path, plan.last's why / nodes / closest, best and placed (count,
//   hash, the first entries), region, and for floods `all` (count, key hash, sampled keys with their node chains = the _fromFlood routes);
// - leaveColumn over its whole input grid, bridgeLean, toolFor and digTicksOf over random packs and states, feet over random bodies, place.js rayFirst and
//   clickable (the bot's world through P.botWorld), Number.prototype.toFixed.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { Vec3 } = require('vec3');

process.env.CORE_RUST_CREW = '1';
const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const N = Number(arg('--n', '300'));
const M = require('../../src/build/move');
const P = require('../../src/build/place');
const core = require('../../src/core');
if (!core.wasm() || !core.wasm().crew_begin) throw new Error(`the wasm has no crew search: ${core.stats.loadError}`);

const reg = require('prismarine-registry')('1.21.1');
const Block = require('prismarine-block')(reg);
const ID = (name, r) => { const b = reg.blocksByName[name]; if (!b) throw new Error(name); return r === undefined ? b.defaultState : b.minStateId + Math.floor(r * (b.maxStateId - b.minStateId + 1)); };
const AIR = ID('air');
const key = (x, y, z) => `${x},${y},${z}`;

function rng(seed) { let a = seed >>> 0; return () => { a = (a + 0x6d2b79f5) >>> 0; let t = a; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const hash = (s, k, x, y, z) => { let h = Math.imul(s ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul(k, 0xc2b2ae35) ^ Math.imul(x, 0x27d4eb2f) ^ Math.imul(y, 0x165667b1) ^ Math.imul(z, 0xd3a2646c); h ^= h >>> 15; h = Math.imul(h, 0x2c1b3c6d); h ^= h >>> 12; return (h >>> 0) / 4294967296; };
// FNV-1a 32 of a string's UTF-16 units (ASCII here)
const fnv = (s) => { let h = 0x811c9dc5; for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; } return h >>> 0; };

/** A world of cells (Map 'x,y,z' -> state id, air elsewhere) as a mineflayer bot's chunk store; `gone`: chunk keys 'cx,cz' not loaded. */
function fakeBot(cells, gone, tools, entity = null) {
    const at = (x, y, z) => { const s = cells.get(key(x, y, z)); return s === undefined ? AIR : s; };
    const loaded = (x, z) => !gone.has(`${x >> 4},${z >> 4}`);
    const world = {
        getColumnAt(p) { const x = Math.floor(p.x), z = Math.floor(p.z); if (!loaded(x, z)) return null; const cx = x >> 4, cz = z >> 4; return { getBlockStateId: (q) => at(cx * 16 + q.x, q.y, cz * 16 + q.z) }; },
        getBlockStateId(p) { return at(p.x, p.y, p.z); },
    };
    const blockAt = (p) => { const x = Math.floor(p.x), y = Math.floor(p.y), z = Math.floor(p.z); if (!loaded(x, z)) return null; return Block.fromStateId(at(x, y, z), 0); };
    return { username: 'c1', registry: reg, world, version: '1.21.1', inventory: { items: () => tools }, blockAt, entity };
}

const MISC = ['smooth_stone_slab', 'oak_slab', 'ladder', 'vine', 'powder_snow', 'cobweb', 'magma_block', 'oak_fence', 'white_bed', 'oak_trapdoor', 'soul_sand', 'chest', 'redstone_wire',
    'short_grass', 'snow', 'scaffolding', 'fire', 'soul_fire', 'bamboo', 'cactus', 'farmland', 'glass', 'oak_leaves', 'sweet_berry_bush', 'campfire', 'dirt_path', 'water', 'lava', 'bedrock',
    'cobblestone_wall', 'repeater', 'daylight_detector', 'hopper', 'torch', 'twisting_vines', 'seagrass', 'oak_stairs', 'mud', 'iron_bars', 'glass_pane'];
const TOOLS = ['wooden_pickaxe', 'stone_pickaxe', 'iron_pickaxe', 'golden_pickaxe', 'diamond_pickaxe', 'netherite_pickaxe', 'stone_shovel', 'iron_shovel', 'wooden_axe', 'diamond_axe',
    'iron_hoe', 'golden_hoe', 'shears', 'stick', 'dirt', 'iron_sword', 'netherite_axe', 'stone_hoe'];

/** A random world around the origin (x, z in -12..27, ground about y 64) (tests/test_core_crew_pure.js makeWorld). */
function makeWorld(r) {
    const cells = new Map(), set = (x, y, z, s) => cells.set(key(x, y, z), s);
    const X0 = -12, X1 = 27, base = 60 + Math.floor(r() * 6), rough = r() * 3;
    const top = new Map();
    for (let x = X0; x <= X1; x++) for (let z = X0; z <= X1; z++) {
        let h = base + Math.round(Math.sin(x / 4 + r() * 0.3) * rough + Math.cos(z / 5) * rough);
        if (r() < 0.04) h -= 2 + Math.floor(r() * 8);
        if (r() < 0.03) h += 1 + Math.floor(r() * 5);
        top.set(`${x},${z}`, h);
        for (let y = 50; y <= h; y++) set(x, y, z, y === h ? ID(r() < 0.7 ? 'grass_block' : 'stone') : y > h - 3 ? ID('dirt') : ID(r() < 0.03 ? 'lava' : 'stone'));
    }
    const pool = () => { const cx = X0 + Math.floor(r() * 36), cz = X0 + Math.floor(r() * 36), w = 1 + Math.floor(r() * 4); return [cx, cz, w]; };
    if (r() < 0.6) { const [cx, cz, w] = pool(); for (let x = cx; x < cx + w; x++) for (let z = cz; z < cz + w; z++) { const h = top.get(`${x},${z}`); if (h === undefined) continue; for (let d = 0; d < 1 + Math.floor(r() * 3); d++) set(x, h - d, z, ID('water')); } }
    if (r() < 0.4) { const [cx, cz, w] = pool(); for (let x = cx; x < cx + w; x++) for (let z = cz; z < cz + w; z++) { const h = top.get(`${x},${z}`); if (h !== undefined) set(x, h, z, ID('lava', r())); } }
    if (r() < 0.3) { const [cx, cz] = pool(); const h = top.get(`${cx},${cz}`); if (h !== undefined) for (let d = 1; d < 6; d++) set(cx, h + d, cz, ID('water', 0.55 + r() * 0.4)); }
    const nMisc = Math.floor(r() * 160);
    for (let i = 0; i < nMisc; i++) {
        const x = X0 + Math.floor(r() * 40), z = X0 + Math.floor(r() * 40), h = top.get(`${x},${z}`), n = MISC[Math.floor(r() * MISC.length)];
        const y = r() < 0.8 ? h + 1 : h + 2 + Math.floor(r() * 6);
        set(x, y, z, ID(n, r() < 0.5 ? undefined : r()));
    }
    if (r() < 0.4) { const cx = X0 + Math.floor(r() * 30), cz = X0 + Math.floor(r() * 30), y = base + 4 + Math.floor(r() * 6); for (let x = cx; x < cx + 4; x++) for (let z = cz; z < cz + 3; z++) set(x, y, z, ID(r() < 0.8 ? 'oak_planks' : 'smooth_stone_slab', r())); }
    const gone = new Set();
    if (r() < 0.3) gone.add(`${r() < 0.5 ? -1 : 1},${r() < 0.5 ? 0 : 1}`);
    const tools = [];
    const nt = r() < 0.4 ? 0 : 1 + Math.floor(r() * 4);
    for (let i = 0; i < nt; i++) { const n = TOOLS[Math.floor(r() * TOOLS.length)]; tools.push({ name: n, count: 1, type: reg.itemsByName[n].id }); }
    return { cells, top, X0, gone, tools, bot: fakeBot(cells, gone, tools) };
}
/** The world as runs per column: [x, z, y0, n, state, y0, n, state, ...] (air elsewhere). */
function encodeWorld(w) {
    const cols = new Map();
    for (const [k, s] of w.cells) { if (s === AIR) continue; const [x, y, z] = k.split(',').map(Number); const ck = `${x},${z}`; if (!cols.has(ck)) cols.set(ck, []); cols.get(ck).push([y, s]); }
    const out = [];
    for (const [ck, ys] of cols) {
        ys.sort((a, b) => a[0] - b[0]);
        const [x, z] = ck.split(',').map(Number), row = [x, z];
        let i = 0;
        while (i < ys.length) { let j = i; while (j + 1 < ys.length && ys[j + 1][0] === ys[j][0] + 1 && ys[j + 1][1] === ys[i][1]) j++; row.push(ys[i][0], j - i + 1, ys[i][1]); i = j + 1; }
        out.push(row);
    }
    return { cols: out, gone: [...w.gone].map((g) => g.split(',').map(Number)), tools: w.tools.map((t) => [t.name, t.type]) };
}

const RULES = ['ownTemp', 'occupied', 'othersMove', 'columnBusy', 'buildBlock', 'tempCost', 'noPillar', 'noTemp', 'doomed', 'othersTemp', 'noBridge'];
/** The job's rules with seeded answers (tests/test_core_crew_pure.js makeRules), and what the Rust side needs to rebuild them. */
function makeRules(r, s, start) {
    const p = (k, x, y, z) => hash(s, k, x, y, z);
    const own = new Set(); const hcol = Math.floor(r() * 7);
    for (let d = 1; d <= hcol; d++) own.add(key(start.x, start.y - d, start.z));
    const R = { canDig: (x, y, z, b) => !/bedrock|chest/.test(b.name) && p(1, x, y, z) < 0.85 };
    const present = [];
    const maybe = (n, f) => { if (r() < 0.7) { R[n] = f; present.push(n); } };
    maybe('ownTemp', (x, y, z) => own.has(key(x, y, z)) || p(2, x, y, z) < 0.04);
    maybe('occupied', (x, y, z) => p(3, x, y, z) < 0.03);
    maybe('othersMove', (x, y, z) => p(4, x, y, z) < 0.03);
    maybe('columnBusy', (x, z) => p(5, x, 0, z) < 0.1);
    maybe('buildBlock', (x, y, z) => (p(6, x, y, z) < 0.1 ? 'stone' : null));
    maybe('tempCost', (x, y, z) => { const v = p(7, x, y, z); return v < 0.05 ? Infinity : v < 0.08 ? undefined : v < 0.2 ? 60 : 0; });
    maybe('noPillar', (x, y, z) => p(8, x, y, z) < 0.1);
    maybe('noTemp', (x, y, z) => p(9, x, y, z) < 0.05);
    maybe('doomed', (x, y, z) => p(10, x, y, z) < 0.03);
    maybe('othersTemp', (x, y, z) => p(11, x, y, z) < 0.05);
    maybe('noBridge', (x, y, z, tx, tz) => p(12, x * 7 + tx, y, z * 7 + tz) < 0.1);
    return { R, spec: { s, present, hcol } };
}

let clock = null;
const realNow = Date.now;
Date.now = () => (clock === null ? realNow() : clock);
const OVER = ['free', 'solid', 'water', 'avoid', 'unknown', 'weird'];
const MOVES = ['start', 'walk', 'up', 'drop', 'swim', 'bridge', 'pillar', 'down', 'sink'];
const cellA = (c) => (c ? [c.x, c.y, c.z] : null);
const digA = (d) => (d ? d.map(cellA) : null);
const num = (v) => (Number.isNaN(v) ? 'NaN' : v === Infinity ? 'Infinity' : v === -Infinity ? '-Infinity' : v);
const mapRows = (m) => { let n = 0, s = ''; const first = []; for (const [k, v] of m) { n++; s += `${k}=${String(v)};`; if (first.length < 40) first.push([k, num(v)]); } return { n, h: fnv(s), first }; };

async function planCase(i) {
    const s = 1000 + i, r = rng(s), w = makeWorld(r);
    const pick = () => { const x = w.X0 + 2 + Math.floor(r() * 36), z = w.X0 + 2 + Math.floor(r() * 36); return { x, y: w.top.get(`${x},${z}`) + 1, z }; };
    const start = r() < 0.9 ? pick() : { x: Math.floor(r() * 20), y: 60 + Math.floor(r() * 12), z: Math.floor(r() * 20) };
    const to = r() < 0.85 ? pick() : { x: start.x + Math.floor(r() * 9) - 4, y: start.y + Math.floor(r() * 9) - 2, z: start.z + Math.floor(r() * 9) - 4 };
    const g0 = r(), gk = g0 < 0.75 ? 0 : g0 < 0.85 ? 1 : 2;
    const goal0 = gk === 0 ? (x, y, z) => x === to.x && y === to.y && z === to.z : gk === 1 ? (x, y) => y >= to.y : (x, y, z) => Math.abs(x - to.x) + Math.abs(z - to.z) <= 1 && y === to.y;
    const o = { maxNodes: 100 + Math.floor(r() * 3000), temps: r() < 0.3 ? 0 : Math.floor(r() * 24), maxDrop: r() < 0.5 ? 4 : 6, lavaCost: r() < 0.8 ? 0 : 60, leanDepth: r() < 0.8 ? 4 : 2, budgetMs: 1e9 };
    if (r() < 0.15) { o.flood = true; o.maxNodes = 50 + Math.floor(r() * 2000); }
    if (r() < 0.15) o.box = { x0: start.x - 6, y0: start.y - 4, z0: start.z - 6, x1: start.x + 6, y1: start.y + 6, z1: start.z + 6 };
    const { R, spec } = makeRules(r, s, start);
    const over = [];
    if (r() < 0.2) for (let k = 0; k < 6; k++) over.push([start.x + Math.floor(r() * 5) - 2, start.y + Math.floor(r() * 4) - 2, start.z + Math.floor(r() * 5) - 2, OVER[Math.floor(r() * 6)]]);
    const timed = i % 10 === 9;
    if (timed) { o.budgetMs = 20 + (i % 7) * 15; o.maxNodes = 4000; }
    const view = new M.View(w.bot, R);
    for (const [x, y, z, v] of over) view.over.set(key(x, y, z), v);
    const out = {};
    clock = timed ? 1e12 : 1e12;
    const goal = o.flood ? () => { if (timed) clock += 1; return false; } : (x, y, z) => { if (timed) clock += 1; return goal0(x, y, z); };
    const before = M.PLANS.rust || 0;
    const route = await M.plan0(view, start, goal, to, { ...o, out });
    clock = null;
    if ((M.PLANS.rust || 0) - before !== 1) throw new Error(`case ${i}: the Rust search did not run`);
    const res = { route: route ? route.map((n) => [n.x, n.y, n.z, MOVES.indexOf(n.move), digA(n.dig), cellA(n.place), n.off ? 1 : 0, n.tempOnly ? 1 : 0, cellA(n.sink)]) : null };
    if (!route) {
        const l = out;
        res.why = l.why; res.nodes = l.nodes;
        res.closest = l.closest ? [l.closest.x, l.closest.y, l.closest.z, l.closest.d, l.closest.t, l.closest.g] : null;
        res.best = mapRows(l.best); res.placed = l.placed ? mapRows(l.placed) : null;
        res.region = l.region === undefined ? -1 : l.region === null ? 0 : (l.region === l.best ? 2 : 1);
        res.hasAll = l.all === undefined ? -1 : l.all === null ? 0 : 1;
        if (l.all) {
            const keys = [...l.all.keys()];
            res.all = { n: keys.length, h: fnv(keys.join(';')), sample: [] };
            const rr = rng(s ^ 0x5eed);
            const want = Math.min(25, keys.length);
            for (let k = 0; k < want; k++) {
                const kk = keys[Math.floor(rr() * keys.length)];
                const chain = []; for (let q = l.all.get(kk); q; q = q.p) chain.push([q.x, q.y, q.z, num(q.g), num(q.f), q.t, MOVES.indexOf(q.move), q.col, q.off ? 1 : 0, q.tempOnly ? 1 : 0, cellA(q.place), q.dig === undefined ? null : digA(q.dig), cellA(q.sink)]);
                res.all.sample.push([kk, chain]);
            }
        }
    }
    return { seed: s, world: encodeWorld(w), start: [start.x, start.y, start.z], to: [to.x, to.y, to.z], gk, o: { ...o, box: o.box ? [o.box.x0, o.box.y0, o.box.z0, o.box.x1, o.box.y1, o.box.z1] : null, flood: !!o.flood }, timed, rules: spec, over, res };
}

(async () => {
    const t0 = realNow();
    const plan = [];
    const seen = {};
    for (let i = 0; i < N; i++) { const c = await planCase(i); plan.push(c); const k = c.res.route ? 'found' : c.res.why; seen[k] = (seen[k] || 0) + 1; if (c.o.flood) seen.flood = (seen.flood || 0) + 1; }

    // leaveColumn over its input grid
    const leave = [];
    for (let col = 0; col <= 8; col++) for (const mv of ['walk', 'bridge', 'up', 'drop', 'swim', 'pillar', 'down', 'sink']) for (const orth of [true, false]) for (const level of [true, false]) for (const depth of [4, 2]) leave.push([col, MOVES.indexOf(mv), orth ? 1 : 0, level ? 1 : 0, depth, M.leaveColumn(col, mv, orth, level, depth)]);
    const lean = [1, 0.99, 0.989, 0.5, 0.5625, 0.125, 0.875, 0.9375, 0, 1.5].map((t) => [t, M.bridgeLean(t)]);

    // toolFor and digTicksOf over random packs and states
    const r2 = rng(77);
    const tool = [];
    const states = reg.blocksArray.length;
    for (let i = 0; i < 1500; i++) {
        const items = []; const n = Math.floor(r2() * 5); for (let k = 0; k < n; k++) { const nm = TOOLS[Math.floor(r2() * TOOLS.length)]; items.push({ name: nm, count: 1, type: reg.itemsByName[nm].id }); }
        const b = reg.blocksArray[Math.floor(r2() * states)], sid = b.minStateId + Math.floor(r2() * (b.maxStateId - b.minStateId + 1));
        const bot = { registry: reg, inventory: { items: () => items } };
        const blk = Block.fromStateId(sid, 0);
        // (toolFor is not exported: the index by a copy of its rule; digTicksOf below runs the module's own toolFor)
        const m = String(blk.material || ''), cls = /pickaxe/.test(m) ? 'pickaxe' : /shovel/.test(m) ? 'shovel' : /axe/.test(m) ? 'axe' : /hoe/.test(m) ? 'hoe' : /leaves|wool|cobweb/.test(blk.name) ? 'shears' : null;
        let idx = null;
        if (cls) { const TIER = ['netherite', 'diamond', 'iron', 'golden', 'stone', 'wooden']; const cand = items.map((it, k) => [it, k]).filter(([it]) => (cls === 'shears' ? it.name === 'shears' : it.name.endsWith('_' + cls))); cand.sort((x, y) => TIER.indexOf(x[0].name.split('_')[0]) - TIER.indexOf(y[0].name.split('_')[0])); idx = cand.length ? cand[0][1] : null; }
        // digTicksOf through the module (its own toolFor) for the ticks
        const ticks = M.View.prototype.digTicks.call({ raw: () => blk, bot }, 0, 0, 0);
        tool.push([items.map((it) => [it.name, it.type]), sid, idx, num(ticks)]);
    }

    // feet over random bodies on the worlds of the first plan cases
    const feetRows = [], rayRows = [], clickRows = [];
    const r3 = rng(4242);
    for (let w = 0; w < 30; w++) {
        const ww = makeWorld(rng(1000 + w));
        const pickXZ = () => [ww.X0 + 1 + r3() * 37, ww.X0 + 1 + r3() * 37];
        for (let k = 0; k < 60; k++) {
            const [x, z] = pickXZ(), h = ww.top.get(`${Math.floor(x)},${Math.floor(z)}`) ?? 64;
            const dy = [0, 0, 0.5, -0.5, 0.0625, -0.125, 0.03, 0.1, -0.44, 0.875 - 1, 1.5][Math.floor(r3() * 11)];
            const pos = new Vec3(x, h + 1 + dy, z), onGround = r3() < 0.8;
            const bot = fakeBot(ww.cells, ww.gone, [], { position: pos, onGround });
            const f = M.feet(bot);
            feetRows.push([w, [pos.x, pos.y, pos.z], onGround ? 1 : 0, [f.x, f.y, f.z]]);
        }
        // bodies on partial blocks (a slab, a bed, a repeater: the feet are the cell over them) and over the edges of blocks beside their cell
        const partial = [];
        for (const [k, s] of ww.cells) { const b = Block.fromStateId(s, 0); if (b.boundingBox !== 'block' || !b.shapes.length) continue; const t = Math.max(...b.shapes.map((q) => q[4])); if (t > 0 && t < 1) partial.push([...k.split(',').map(Number), t]); }
        for (let k = 0; k < 40 && partial.length; k++) {
            const [cx, cy, cz, t] = partial[Math.floor(r3() * partial.length)];
            const pos = new Vec3(cx - 0.25 + r3() * 1.5, cy + t + [0, 0, 0.02, -0.02, 0.07][Math.floor(r3() * 5)], cz - 0.25 + r3() * 1.5), onGround = r3() < 0.9;
            const f = M.feet(fakeBot(ww.cells, ww.gone, [], { position: pos, onGround }));
            feetRows.push([w, [pos.x, pos.y, pos.z], onGround ? 1 : 0, [f.x, f.y, f.z]]);
        }
        for (let k = 0; k < 20; k++) {
            const [x, z] = pickXZ(), cx = Math.floor(x), cz = Math.floor(z), h = ww.top.get(`${cx},${cz}`) ?? 64;
            const pos = new Vec3(cx + [-0.28, -0.1, 1.1, 1.28][Math.floor(r3() * 4)], h + 1, cz + r3()), onGround = true;
            const f = M.feet(fakeBot(ww.cells, ww.gone, [], { position: pos, onGround }));
            feetRows.push([w, [pos.x, pos.y, pos.z], onGround ? 1 : 0, [f.x, f.y, f.z]]);
        }
        for (let k = 0; k < 60; k++) {
            const [x, z] = pickXZ(), h = ww.top.get(`${Math.floor(x)},${Math.floor(z)}`) ?? 64;
            const a = [x, h + 1 + r3() * 2.5, z], b = [a[0] + (r3() - 0.5) * 9, a[1] + (r3() - 0.7) * 6, a[2] + (r3() - 0.5) * 9];
            const hit = P.rayFirst(P.botWorld(ww.bot), a, b);
            rayRows.push([w, a, b, hit ? [hit.cell, hit.prev, hit.unknown ? 1 : 0] : null]);
            const T = { x: Math.floor(x) + Math.floor(r3() * 5) - 2, y: h + Math.floor(r3() * 4) - 1, z: Math.floor(z) + Math.floor(r3() * 5) - 2 };
            const st = { x: Math.floor(x), y: h + 1, z: Math.floor(z) };
            const c = P.clickable(P.botWorld(ww.bot), T, st);
            clickRows.push([w, [T.x, T.y, T.z], [st.x, st.y, st.z], c ? [c.face, c.hit, c.look] : null]);
        }
    }

    // Number.prototype.toFixed
    const r4 = rng(99), fixed = [];
    for (let i = 0; i < 3000; i++) { const v = i % 3 === 0 ? (Math.floor(r4() * 4000) - 2000) / 8 : (r4() - 0.5) * 400; const d = Math.floor(r4() * 4); fixed.push([v, d, v.toFixed(d)]); }
    for (const v of [0.25, -0.25, 1.005, 2.5, -2.5, 0.05, 1e-7, 64.95, -0]) for (const d of [0, 1, 2, 3]) fixed.push([v, d, v.toFixed(d)]);

    const file = path.join(OUT, 'build_mover_l3.json.gz');
    fs.writeFileSync(file, zlib.gzipSync(JSON.stringify({ plan, leave, lean, tool, feet: feetRows, ray: rayRows, click: clickRows, fixed })));
    console.log(`${file}: ${plan.length} plans ${JSON.stringify(seen)}, ${leave.length} leaveColumn, ${tool.length} toolFor, ${feetRows.length} feet, ${rayRows.length} rays, ${clickRows.length} clickable, ${fixed.length} toFixed; ${((realNow() - t0) / 1000).toFixed(1)} s`);
})().catch((e) => { console.error(e); process.exit(1); });
