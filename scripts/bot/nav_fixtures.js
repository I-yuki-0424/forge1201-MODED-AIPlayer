'use strict';
// L3 parity fixtures of rust/aipbot/src/nav and experts/ground (TASK-20261201-087, docs/proposed/bot-rust/nav-experts.md): the JS originals on generated
// worlds, written as JSON lines (record.js's encoding) that rust/aipbot/tests/nav_l3.rs replays exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w -e CORE_RUST=0 node:20-slim node scripts/bot/nav_fixtures.js [--cases N]
//
// nav_l3.jsonl.gz   per random world (terrain, caves, water, lava, trees, ladders, vines, sand and gravel, partial blocks, containers, unloaded columns):
//                   plan.js seesSky / skyLevel / nodeKindOf / view.digCost and planAsync (the JS search: on foot, then every move; dig costs by name,
//                   protected cells, the structure, own temporary blocks, another bot's floor, maxDrop, the pack's blocks, foreignFloor, the walker's score),
//                   go.js steps / progressDist, shelter.js canDigIn, ground.js columnTop / groundAbove;
//                   and go.js digCostFor for every block name with generated packs
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { Vec3 } = require('vec3');
const { enc } = require('./corpus/record');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const CASES = Number(arg('--cases', 60));
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');
const req = (p) => require(path.join(ROOT, p));

const registry = require('prismarine-registry')('1.21.1');
const Block = require('prismarine-block')(registry);
const W = req('src/skills/world.js');
const P = req('src/nav/plan.js');
const GO = req('src/nav/go.js');
const SH = req('src/nav/shelter.js');
const GR = req('src/experts/ground.js');

let seed = 0x7a11c3;
function rnd() { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }
const ri = (lo, hi) => lo + Math.floor(rnd() * (hi - lo + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const st = (name, props) => Block.fromProperties(name, props || {}, 0).stateId;
const K = (x, y, z) => `${x},${y},${z}`;

const S = {
    air: 0, stone: st('stone'), dirt: st('dirt'), grass: st('grass_block'), sand: st('sand'), gravel: st('gravel'), water: st('water', { level: 0 }), lava: st('lava', { level: 0 }),
    ladder: st('ladder', { facing: 'north' }), vine: st('vine'), leaves: st('oak_leaves'), log: st('oak_log'), glass: st('glass'), slab: st('oak_slab', { type: 'bottom' }), fence: st('oak_fence'),
    chest: st('chest'), bed: st('red_bed'), obsidian: st('obsidian'), bedrock: st('bedrock'), cobweb: st('cobweb'), shortGrass: st('short_grass'), torch: st('torch'), snow: st('snow', { layers: 2 }),
    deepslate: st('deepslate'), iron: st('iron_ore'), magma: st('magma_block'), bamboo: st('bamboo'), scaffolding: st('scaffolding'), cobble: st('cobblestone'), pumpkin: st('pumpkin'),
};
const DIGGABLE = ['stone', 'dirt', 'grass_block', 'sand', 'gravel', 'oak_leaves', 'oak_log', 'glass', 'oak_slab', 'oak_fence', 'deepslate', 'iron_ore', 'cobblestone', 'pumpkin', 'snow', 'bamboo', 'scaffolding', 'magma_block'];

/** A random world in the box (outside: air), with terrain; some columns not loaded. */
function world(box) {
    const cells = new Map(), unloaded = new Set();
    const [x0, y0, z0, x1, y1, z1] = box, ground = ri(y0 + 4, y1 - 6);
    const set = (x, y, z, s) => { if (x >= x0 && x <= x1 && y >= y0 && y <= y1 && z >= z0 && z <= z1) cells.set(K(x, y, z), s); };
    for (let x = x0; x <= x1; x++) for (let z = z0; z <= z1; z++) {
        const top = ground + ri(-1, 1) + (rnd() < 0.08 ? ri(-4, 4) : 0);
        for (let y = y0; y <= Math.min(top, y1); y++) set(x, y, z, y === top ? pick([S.grass, S.grass, S.dirt, S.sand, S.gravel, S.snow, S.slab]) : y < y0 + 2 ? pick([S.deepslate, S.bedrock, S.stone]) : pick([S.stone, S.stone, S.dirt, S.iron, S.gravel, S.obsidian, S.cobble]));
    }
    // caves, pools, lava, trees, ladders and vines, structures
    for (let c = ri(0, 4); c > 0; c--) { const cx = ri(x0, x1), cy = ri(y0 + 2, ground - 1), cz = ri(z0, z1), r = ri(1, 3); for (let dx = -r; dx <= r; dx++) for (let dy = -1; dy <= 1; dy++) for (let dz = -r; dz <= r; dz++) set(cx + dx, cy + dy, cz + dz, S.air); }
    for (let c = ri(0, 3); c > 0; c--) { const cx = ri(x0, x1), cz = ri(z0, z1), r = ri(1, 3), fl = pick([S.water, S.water, S.lava]); for (let dx = -r; dx <= r; dx++) for (let dz = -r; dz <= r; dz++) for (let d = 0; d <= ri(0, 2); d++) set(cx + dx, ground - d, cz + dz, fl); }
    for (let c = ri(0, 3); c > 0; c--) { const tx = ri(x0, x1), tz = ri(z0, z1), h = ri(3, 6); for (let y = 1; y <= h; y++) set(tx, ground + y, tz, S.log); for (let dx = -2; dx <= 2; dx++) for (let dz = -2; dz <= 2; dz++) for (let dy = h - 1; dy <= h + 1; dy++) if (dx || dz || dy > h) set(tx + dx, ground + dy, tz + dz, S.leaves); if (rnd() < 0.5) set(tx + 1, ground + 2, tz, S.vine); }
    for (let c = ri(0, 2); c > 0; c--) { const lx = ri(x0, x1), lz = ri(z0, z1), h = ri(2, 7); for (let y = 0; y < h; y++) { set(lx, ground + 1 + y, lz, S.ladder); set(lx, ground + 1 + y, lz - 1, S.stone); } }
    for (let c = ri(2, 12); c > 0; c--) set(ri(x0, x1), ground + ri(1, 6), ri(z0, z1), pick([S.stone, S.glass, S.fence, S.chest, S.bed, S.cobweb, S.shortGrass, S.torch, S.magma, S.bamboo, S.scaffolding, S.pumpkin, S.sand, S.gravel, S.water]));
    for (let c = ri(0, 2); c > 0; c--) { const px = ri(x0, x1), pz = ri(z0, z1); for (let y = 1; y <= ri(2, 9); y++) set(px, ground + y, pz, S.cobble); }
    if (rnd() < 0.35) unloaded.add(`${ri(x0, x1)},${ri(z0, z1)}`);
    if (rnd() < 0.2) for (let z = z0; z <= z1; z++) unloaded.add(`${x1},${z}`);
    const sid = (x, y, z) => (unloaded.has(`${x},${z}`) ? null : (cells.get(K(x, y, z)) ?? 0));
    const blockAt = (x, y, z) => { const s = sid(x, y, z); if (s === null) return null; const b = Block.fromStateId(s, 0); b.position = new Vec3(x, y, z); return b; };
    const avoid = new Set(), md = { v: 0 };
    const w = { blockAt, kindAt: (x, y, z) => W.kindOf(blockAt(x, y, z)), nameAt: (x, y, z) => blockAt(x, y, z)?.name ?? null, avoidFloor: (x, y, z) => avoid.has(K(x, y, z)), maxDrop: () => md.v };
    const dump = () => ({ cells: [...cells].filter(([, s]) => s !== 0).map(([k, s]) => [...k.split(',').map(Number), s]), unloaded: [...unloaded].map((k) => k.split(',').map(Number)) });
    return { w, dump, ground, avoid, md };
}

function gz(name, lines) {
    fs.mkdirSync(OUT, { recursive: true });
    const buf = zlib.gzipSync(Buffer.from(lines.map((l) => enc(l)).join('\n') + '\n'), { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), buf);
    console.log(`${name}: ${lines.length} lines, ${buf.length} bytes`);
}

const pathOut = (p) => p.map((n) => ({ x: n.x, y: n.y, z: n.z, kind: n.kind, move: n.move, dig: n.dig.map((c) => [c.x, c.y, c.z]), place: n.place ? [n.place.x, n.place.y, n.place.z] : null, placed: !!n.placed, g: n.g }));

async function worldCases() {
    const lines = [];
    for (let c = 0; c < CASES; c++) {
        const box = [0, 40, 0, ri(14, 24), 70, ri(14, 24)];
        const { w, dump, ground, avoid, md } = world(box);
        const cellIn = () => [ri(box[0] - 1, box[3] + 1), ri(ground - 6, ground + 9), ri(box[2] - 1, box[5] + 1)];
        // the rules of this world: dig costs by name, protected cells, the structure, own temporary blocks, another bot's floor
        const costs = {}; for (const n of DIGGABLE) costs[n] = rnd() < 0.15 ? null : pick([0, 0.25, 1, 2.5, 3, 7.5]);
        const prot = new Set(), keep = new Set(), temp = new Set();
        for (let i = ri(0, 30); i > 0; i--) prot.add(K(...cellIn()));
        for (let i = ri(0, 30); i > 0; i--) keep.add(K(...cellIn()));
        for (let i = ri(0, 8); i > 0; i--) temp.add(K(...cellIn()));
        for (let i = ri(0, 10); i > 0; i--) avoid.add(K(...cellIn()));
        md.v = pick([0, 0, 0, 3, 5, 12]);
        const dig = (name) => (Object.prototype.hasOwnProperty.call(costs, name) ? costs[name] : null);
        const q = [];
        const V = P.view(w), VD = P.view(w, { dig, protectedCell: (x, y, z) => prot.has(K(x, y, z)) });
        for (let i = 0; i < 80; i++) {
            const [x, y, z] = cellIn(), placed = rnd() < 0.2;
            q.push({ t: 'cell', c: [x, y, z], placed, sky: P.seesSky(w, x, y, z), skyLevel: P.skyLevel(w, x, y, z), nk: P.nodeKindOf(V, x, y, z, placed), dig: VD.digCost(x, y, z),
                canDigIn: SH.canDigIn(w, { x, y, z }, dig, (a, b, d) => keep.has(K(a, b, d))), top: GR.columnTop(w, x, z, y - 4, y + 20) });
        }
        for (let i = 0; i < 6; i++) { const [x, y, z] = cellIn(), radius = pick([4, 8]), up = pick([10, 80]); q.push({ t: 'ground', c: [x, y, z], radius, up, r: GR.groundAbove(w, { x, y, z }, { radius, up }) }); }
        for (let i = 0; i < 10; i++) {
            // a start on a standing cell when one is found (else any cell: the planner may refuse it)
            let s = cellIn();
            for (let k = 0; k < 30; k++) { const c2 = cellIn(); if (P.nodeKindOf(V, c2[0], c2[1], c2[2], false) === 'stand') { s = c2; break; } }
            const surface = rnd() < 0.15, near = pick([0, 1, 1, 2, 3]), lvl = rnd() < 0.2, g = cellIn();
            const t = surface ? null : { x: g[0], y: lvl ? undefined : g[1], z: g[2] };
            const nearY = lvl ? pick([1, 8]) : pick([0, 1, 1, 3]);
            const goal = surface ? P.surfaceGoal(w, { x: s[0], y: s[1], z: s[2] }) : P.cellGoal(t, { near, nearY });
            const y0 = s[1], score = surface ? (n) => goal.h(n) : (n) => goal.h(n) + 0.6 * Math.max(0, y0 - n.y - 2);
            const o = { dig, protectedCell: (x, y, z) => prot.has(K(x, y, z)), noPlace: rnd() < 0.25, noDig: rnd() < 0.2, maxNodes: pick([300, 2000, 14000]), footNodes: pick([undefined, 200, 9000]), score,
                blocks: pick([Infinity, 0, 3, 64]), keep: rnd() < 0.5 ? (x, y, z) => keep.has(K(x, y, z)) : null, isTemp: (x, y, z) => temp.has(K(x, y, z)), foreignFloor: rnd() < 0.15 };
            const start = { x: s[0], y: s[1], z: s[2], ...(rnd() < 0.5 ? { ground: true } : {}), ...(rnd() < 0.15 ? { placed: true } : {}) };
            const r = await P.planAsync(w, start, goal, o);
            q.push({ t: 'plan', start, surface, goal: surface ? { S: goal.spec.S } : { x: t.x, y: t.y === undefined ? null : t.y, z: t.z, near, nearY }, noPlace: o.noPlace, noDig: o.noDig, maxNodes: o.maxNodes,
                footNodes: o.footNodes === undefined ? null : o.footNodes, blocks: o.blocks, keep: !!o.keep, foreignFloor: o.foreignFloor,
                r: r && { path: pathOut(r.path), partial: r.partial, expanded: r.expanded, foot: !!r.foot }, steps: r ? GO.steps(r.path).map((x) => ({ kind: x.kind, n: x.cells.length, ap: !!x.afterPlace, end: [x.cells[x.cells.length - 1].x, x.cells[x.cells.length - 1].y, x.cells[x.cells.length - 1].z] })) : null,
                prog: t ? GO.progressDist({ x: s[0], y: s[1], z: s[2] }, t) : null,
                is: [cellIn(), cellIn()].map((c2) => [c2, goal.is({ x: c2[0], y: c2[1], z: c2[2], kind: 'stand' }), goal.h({ x: c2[0], y: c2[1], z: c2[2] })]) });
        }
        lines.push({ world: dump(), rules: { costs, prot: [...prot], keep: [...keep], temp: [...temp], avoid: [...avoid], maxDrop: md.v }, q });
    }
    return lines;
}

/** go.js digCostFor with generated packs, for every block name. */
function digCostCases() {
    const tools = ['wooden_pickaxe', 'stone_pickaxe', 'iron_pickaxe', 'diamond_axe', 'stone_shovel', 'iron_hoe', 'wooden_sword', 'shears', 'dirt', 'stick'];
    const out = [];
    for (let c = 0; c < 8; c++) {
        const items = []; for (let i = ri(0, 4); i > 0; i--) { const n = pick(tools), it = registry.itemsByName[n]; items.push({ type: it.id, name: n, count: 1 }); }
        const bot = { registry, inventory: { items: () => items } };
        const f = GO.digCostFor(bot);
        out.push({ t: 'digcost', items: items.map((i) => i.name), r: registry.blocksArray.map((b) => [b.name, f(b.name)]) });
    }
    return out;
}

(async () => {
    gz('nav_l3.jsonl.gz', [...(await worldCases()), ...digCostCases()]);
    process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
