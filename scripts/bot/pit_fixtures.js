'use strict';
// L3 parity fixtures of rust/aipbot/src/work/jobs/pit* (TASK-20261201-087 stage 3, docs/proposed/bot-rust/pit-jobs.md): the pure parts of src/work/jobs/pit.js,
// pit_expert.js, pit_lake.js, pit_trees.js and pit_sweep.js run over generated inputs, their outputs written as gzip JSON that rust/aipbot/tests/pit_l3.rs reads
// and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/pit_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// Cases (seeded): planPit (boxes, methods, lanes, tiles, road; errors), unitCells of every kind, lineCells, sealPlan / orderFill / exposed, cellState and audit over
// the crew ledger, the expert's buildModel / hopStation / footingStation inputs, the lake's component / chooseStation / blocked, the tree pass's scan / groundOf /
// columnsFor, the sweep's look.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const J = (p) => require(path.join(__dirname, '..', '..', 'src/work/jobs', p));
const pit = J('pit'), lake = J('pit_lake'), trees = J('pit_trees'), crew = J('crew');

// mulberry32
let seed = 0x0917c0de;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const strip = (v) => JSON.parse(JSON.stringify(v === undefined ? null : v));

// A world of kinds and names: a box of cells, outside: unknown (name null). Written as {x0, y0, z0, nx, ny, nz, k: kind letters, names: [..], n: name indices as
// letters 'a'.. (index into names)}.
const KINDS = ['air', 'solid', 'partial', 'water', 'liquid', 'danger', 'climb', 'unknown'];
const LETTER = 'aspwldcu';
const NAMES = {
    a: ['air', 'air', 'air', 'cave_air'],
    s: ['stone', 'stone', 'dirt', 'cobblestone', 'deepslate', 'bedrock', 'oak_leaves', 'oak_log', 'birch_leaves', 'grass_block', 'bamboo', 'budding_amethyst', 'red_mushroom_block', 'barrier', 'pumpkin'],
    p: ['oak_slab', 'snow', 'oak_leaves'],
    w: ['water'],
    l: ['bubble_column', 'water'],
    d: ['lava', 'fire', 'magma_block'],
    c: ['vine', 'short_grass', 'glow_lichen', 'ladder', 'bamboo_sapling'],
    u: [null],
};
const NAME_LIST = []; const nameIdx = (n) => { let i = NAME_LIST.indexOf(n); if (i < 0) { i = NAME_LIST.length; NAME_LIST.push(n); } return i; };
for (const l of LETTER) for (const n of NAMES[l]) nameIdx(n);
function world(nx, ny, nz, weights, { x0 = ri(-40, 40), y0 = ri(-10, 80), z0 = ri(-40, 40) } = {}) {
    const kc = [], nc = [];
    const tot = weights.reduce((a, b) => a + b, 0);
    for (let i = 0; i < nx * ny * nz; i++) {
        let r = rnd() * tot, k = 0; while (r >= weights[k]) { r -= weights[k]; k++; }
        const l = LETTER[k]; kc.push(l); nc.push(String.fromCharCode(97 + nameIdx(pick(NAMES[l]))));
    }
    const spec = { x0, y0, z0, nx, ny, nz, k: kc.join(''), n: nc.join('') };
    return mkWorld(spec);
}
function mkWorld(spec) {
    const { x0, y0, z0, nx, ny, nz } = spec;
    const kk = spec.k.split(''), nn = spec.n.split('');
    const idx = (x, y, z) => { const a = x - x0, b = y - y0, c = z - z0; return a < 0 || b < 0 || c < 0 || a >= nx || b >= ny || c >= nz ? -1 : (b * nz + c) * nx + a; };
    const w = {
        kindAt: (x, y, z) => { const i = idx(x, y, z); return i < 0 ? 'unknown' : KINDS[LETTER.indexOf(kk[i])]; },
        nameAt: (x, y, z) => { const i = idx(x, y, z); return i < 0 ? null : NAME_LIST[nn[i].charCodeAt(0) - 97]; },
        set: (x, y, z, kind, name) => { const i = idx(x, y, z); if (i < 0) return false; kk[i] = LETTER[KINDS.indexOf(kind)]; nn[i] = String.fromCharCode(97 + nameIdx(name)); return true; },
        spec: () => ({ x0, y0, z0, nx, ny, nz, k: kk.join(''), n: nn.join('') }),
    };
    return { spec, w, cell: () => ({ x: x0 + ri(0, nx - 1), y: y0 + ri(0, ny - 1), z: z0 + ri(0, nz - 1) }) };
}

const planJson = (p) => ({
    box: p.box, layers: p.layers, lanes: p.lanes, method: p.method,
    regions: p.regions.map((r) => ({ id: r.id, anchor: r.anchor, layers: r.layers, rows: r.rows, meta: r.meta })),
    road: p.road.cells.map((c) => [c.x, c.z, c.keepTo]),
});
const cellsJson = (cs) => ({ cells: cs.map((c) => [c.x, c.y, c.z]), station: cs.station ? [cs.station.x, cs.station.y, cs.station.z] : null });

const out = { names: NAME_LIST, plans: [], lines: [], seals: [], audits: [], water: [], exits: [], dumps: [] };

// ---- planPit, unitCells
for (let n = 0; n < 600; n++) {
    const big = n % 50 === 0;
    const x0 = ri(-70, 70), z0 = ri(-70, 70), w = big ? ri(200, 5000) : ri(1, 40), d = big ? ri(200, 5000) : ri(1, 40), top = ri(-30, 120), depth = big ? ri(10, 200) : ri(1, 30);
    const box = { x0, z0, x1: x0 + w - 1, z1: z0 + d - 1, top, bottom: top - depth + 1 };
    if (n % 37 === 5) box.x1 = box.x0 - 1;                                    // empty
    if (n % 41 === 7) box.top = 1.5;                                          // not an integer
    const method = n % 31 === 3 ? 'spiral' : pick(['rows', 'sweep', 'expert']);
    const lanes = n % 3 === 0 ? ri(0, 12) : 0, tile = n % 29 === 4 ? 8 : n % 4 === 0 ? ri(1, 7) : 5, road = n % 2 === 0;
    const opts = { lanes, method, tile, road };
    let plan = null, error = null;
    try { plan = pit.planPit(box, opts); } catch (e) { error = e.message; }
    const units = [];
    if (plan && !big) {
        for (let i = 0; i < 6; i++) {
            const r = pick(plan.regions), u = ri(0, r.layers * r.rows - 1);
            units.push({ region: r.id, u, cells: cellsJson(pit.unitCells(plan, r, u)) });
        }
    }
    out.plans.push({ box, opts, error, plan: plan && !big ? planJson(plan) : null, units, unitsTotal: plan ? plan.regions.reduce((a, r) => a + r.layers * r.rows, 0) : null });
}

// ---- lineCells
for (let n = 0; n < 200; n++) {
    const a = { x: ri(-20, 20), y: ri(0, 9), z: ri(-20, 20) }, b = { x: ri(-20, 20), y: ri(0, 9), z: ri(-20, 20) }, y = ri(-5, 70);
    out.lines.push({ a, b, y, cells: pit.lineCells(a, b, y).map((c) => [c.x, c.y, c.z]) });
}

// ---- sealPlan, orderFill, exposed
for (let n = 0; n < 150; n++) {
    const W = world(ri(5, 10), ri(5, 9), ri(5, 10), [6, 6, 1, 5, 1, 1, 1, 0.3]);
    const cases = [];
    for (let i = 0; i < 20; i++) {
        const cells = Array.from({ length: ri(1, 5) }, () => W.cell()), c = W.cell(), f = W.cell();
        const sp = pit.sealPlan(W.w, cells);
        cases.push({ cells: cells.map((q) => [q.x, q.y, q.z]), fill: sp.fill.map((q) => [q.x, q.y, q.z]), unsupported: sp.unsupported.map((q) => [q.x, q.y, q.z]),
            f: [f.x, f.y, f.z], c: [c.x, c.y, c.z], exposed: pit.exposed(W.w, f, c), fluid: pit.isFluid(W.w, f.x, f.y, f.z) });
    }
    out.seals.push({ world: W.spec, cases });
}

// ---- cellState and audit over the crew ledger
for (let n = 0; n < 120; n++) {
    const x0 = ri(-20, 20), z0 = ri(-20, 20), w = ri(3, 24), d = ri(3, 24), top = ri(40, 60), depth = ri(2, 10);
    const box = { x0, z0, x1: x0 + w - 1, z1: z0 + d - 1, top, bottom: top - depth + 1 };
    const method = pick(['rows', 'sweep', 'expert']);
    let plan; try { plan = pit.planPit(box, { method, road: n % 2 === 0, lanes: n % 5 === 0 ? 4 : 0 }); } catch (_) { n--; continue; }
    plan.accepted = new Set(); plan.clearPlants = n % 3 === 0;
    const W = world(w + 2, depth + 2, d + 2, [6, 5, 1, 1, 0.5, 0.5, 1, 0.4], { x0: x0 - 1, y0: box.bottom - 1, z0: z0 - 1 });
    for (let i = 0; i < 5; i++) { const c = W.cell(); plan.accepted.add(`${c.x},${c.y},${c.z}`); }
    const L = new crew.Ledger({ lookahead: 2 });
    for (const r of plan.regions) L.addRegion(r);
    const states = [];
    for (const r of plan.regions) {
        const reg = L.regions.get(r.id);
        for (let u = 0; u < reg.n; u++) { const s = rnd() < 0.6 ? crew.DONE : rnd() < 0.3 ? crew.STUCK : crew.PENDING; reg.state[u] = s; if (s === crew.DONE) reg.doneN++; if (s === crew.STUCK) reg.stuckN++; }
        states.push({ region: r.id, state: Array.from(reg.state) });
    }
    const cellStates = [];
    for (let i = 0; i < 8; i++) { const r = pick(plan.regions), u = ri(0, r.layers * r.rows - 1), cs = pit.cellState(plan, r, u, W.w); cellStates.push({ region: r.id, u, wrong: cs.wrong.map((q) => [q.x, q.y, q.z]), unknown: cs.unknown }); }
    const st = { cursor: new Map(), counts: new Map() }, calls = [];
    for (let k = 0; k < 6; k++) {
        const budget = ri(1, 30), full = k === 5, maxReopen = ri(0, 3);
        // flip some units back to DONE between calls (as finished work does) so that the cursor and the counts both matter
        for (const r of plan.regions) { const reg = L.regions.get(r.id); for (let u = 0; u < reg.n; u++) if (reg.state[u] === crew.PENDING && rnd() < 0.3) { reg.state[u] = crew.DONE; reg.doneN++; } }
        const before = plan.regions.map((r) => Array.from(L.regions.get(r.id).state));
        const res = pit.audit(plan, L, W.w, 1000 * k, st, { budget, full, maxReopen });
        calls.push({ budget, full, maxReopen, before, res: strip(res), after: plan.regions.map((r) => Array.from(L.regions.get(r.id).state)) });
    }
    out.audits.push({ box, method, road: n % 2 === 0, lanes: n % 5 === 0 ? 4 : 0, clearPlants: plan.clearPlants, accepted: [...plan.accepted], world: W.spec, states, cellStates, calls });
}

// ---- water.js shoreCell / floodPlan / inWater, exit.js sides / ground / inPit, enddump.js planDump
const water = require(path.join(__dirname, '..', '..', 'src/work/bot/water')), exit = require(path.join(__dirname, '..', '..', 'src/work/bot/exit')), enddump = require(path.join(__dirname, '..', '..', 'src/work/bot/enddump'));
for (let n = 0; n < 120; n++) {
    const W = world(ri(8, 14), ri(6, 12), ri(8, 14), [6, 6, 1, 5, 1, 0.5, 1, 0.2]);
    const s = W.spec, box = { x0: s.x0 + ri(0, 3), z0: s.z0 + ri(0, 3), x1: s.x0 + s.nx - 1 - ri(0, 3), z1: s.z0 + s.nz - 1 - ri(0, 3), top: s.y0 + s.ny - 2, bottom: s.y0 + ri(0, 2) };
    const cases = [];
    for (let i = 0; i < 10; i++) {
        const f = W.cell(), R = ri(2, 8), max = ri(4, 48), sr = ri(3, 14);
        const fp = water.floodPlan(W.w, box, f, { R, max });
        cases.push({ f: [f.x, f.y, f.z], R, max, inWater: water.inWater(W.w, f), shore: strip(water.shoreCell(W.w, f, sr)), shoreR: sr,
            flood: { fill: fp.fill.map((q) => [q.x, q.y, q.z]), unsupported: fp.unsupported.map((q) => [q.x, q.y, q.z]), inside: fp.inside, outside: fp.outside },
            sides: strip(exit.sides(box, f)), grounds: exit.sides(box, f).map((sd) => strip(exit.ground(W.w, box, sd))), inPit: exit.inPit({ here: () => f, w: W.w }, box) });
    }
    out.water.push({ world: s, box, cases });
}
const DUMP_ITEMS = ['cobblestone', 'diamond', 'raw_iron', 'iron_pickaxe', 'shulker_box', 'dirt', 'coal', 'emerald', 'oak_log', 'bucket', 'torch', 'gold_ingot'];
for (let n = 0; n < 200; n++) {
    const items = Array.from({ length: ri(0, 8) }, () => ({ name: pick(DUMP_ITEMS), count: ri(0, 64) }));
    const policy = n % 3 === 0 ? { value: { cobblestone: ri(0, 20), dirt: 50 } } : {};
    out.dumps.push({ items, policy, plan: strip(enddump.planDump(items, policy)) });
}

fs.mkdirSync(OUT, { recursive: true });
const file = path.join(OUT, 'pit_l3.json.gz');
fs.writeFileSync(file, zlib.gzipSync(JSON.stringify(out), { level: 9 }));
console.log(`${file}: plans ${out.plans.length}, lines ${out.lines.length}, seal worlds ${out.seals.length}, audits ${out.audits.length}`);
module.exports = { world, mkWorld, NAME_LIST, KINDS, LETTER, rnd, ri, pick, strip };
