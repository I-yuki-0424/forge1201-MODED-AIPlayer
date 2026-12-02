'use strict';
// L3 parity fixtures of rust/aipbot/src/work/builder (TASK-20261201-087 stage 3, docs/proposed/bot-rust/builder.md): the pure parts of src/work/builder run
// over generated inputs, their outputs written as gzip JSON that rust/aipbot/tests/builder_l3.rs reads and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/builder_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// Cases (seeded, the file is the same on every run): planBuild of the owner's iron golem trap and of generated blueprints (portals, fluids, waterlogged
// blocks, beds, doors, torches, redstone, floating pieces) in every mode, with zones, windows, weights and unknown blocks; the costsim walk (every
// chooseStation call of it, both virtual worlds); chooseStation on partly built worlds with other bots, failed stations, a reach predicate and the
// diagnostics; gateOf / plainOpen with generated ledgers and posts on a fake clock; posts.order; needsOf / remaining / batch / wishes / surplus;
// diffBuild / extrasOf.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const R0 = path.join(__dirname, '..', '..');
const lit = require(path.join(R0, 'src/work/jobs/litematic')), bpm = require(path.join(R0, 'src/work/jobs/blueprint'));
const P = require(path.join(R0, 'src/work/builder/plan')), S = require(path.join(R0, 'src/work/builder/stations')), R = require(path.join(R0, 'src/work/builder/run'));
const C = require(path.join(R0, 'src/work/builder/cells')), CS = require(path.join(R0, 'src/work/builder/costsim')), posts = require(path.join(R0, 'src/work/builder/posts'));
const supply = require(path.join(R0, 'src/work/builder/supply')), POLICY = require(path.join(R0, 'src/work/builder/policy'));

// mulberry32
let seed = 0x0b11d3e5;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const key = (c) => `${c.x},${c.y},${c.z}`;
const pe = (p) => Object.entries(p || {});

// ---- the virtual world of test_build_plan_pure.js (costsim's is CS.world): set ops are recorded so Rust builds the same world
const THIN_T = /(torch|sign|redstone_wire|repeater|comparator)$/, PART_T = /(stairs|trapdoor|hopper|chest|bed|piston|composter|fence_gate|wall|slab)$/;
function testWorld(deckY) {
    const m = new Map(), wl = new Set();
    const get = (x, y, z) => m.get(key({ x, y, z })) || (y <= deckY ? { name: 'stone', props: {} } : { name: 'air', props: {} });
    return {
        set: (x, y, z, name, props = {}) => m.set(key({ x, y, z }), { name, props }), waterlog: (x, y, z) => wl.add(key({ x, y, z })),
        nameAt: (x, y, z) => get(x, y, z).name,
        kindAt: (x, y, z) => { const n = get(x, y, z).name; return n === 'air' ? 'air' : n === 'water' ? 'water' : n === 'lava' ? 'danger' : THIN_T.test(n) ? 'air' : PART_T.test(n) ? 'partial' : 'solid'; },
        blockAt: (x, y, z) => { const b = get(x, y, z); return { name: b.name, getProperties: () => ({ ...b.props, level: '0', ...(wl.has(key({ x, y, z })) ? { waterlogged: 'true' } : {}) }) }; },
    };
}
/** A world with its set / waterlog ops recorded: { w, ops, spec() }. */
function recWorld(deckY, costsim) {
    const w = costsim ? CS.world(deckY) : testWorld(deckY), ops = [];
    const set = w.set, waterlog = w.waterlog;
    w.set = (x, y, z, name, props = {}) => { ops.push([x, y, z, name, pe(props)]); return set(x, y, z, name, props); };
    w.waterlog = (x, y, z) => { ops.push([x, y, z, null]); return waterlog(x, y, z); };
    return { w, spec: () => ({ deck: deckY, costsim: !!costsim, ops: ops.slice() }) };
}

// ---- blueprints
const SOLIDS = ['stone', 'cobblestone', 'oak_planks', 'glass', 'stone_bricks', 'dirt', 'obsidian', 'smooth_stone', 'iron_block', 'observer', 'piston', 'redstone_block', 'oak_log', 'hopper', 'chest', 'composter', 'oak_fence', 'cobblestone_wall', 'glass_pane', 'iron_bars'];
const H = ['north', 'south', 'east', 'west'];
function randBlock() {
    const r = rnd();
    if (r < 0.45) { const b = pick(SOLIDS); return { block: b, props: b === 'observer' || b === 'piston' ? { facing: pick([...H, 'up', 'down']) } : b === 'hopper' ? { facing: pick([...H, 'down']) } : b === 'chest' ? { facing: pick(H), type: 'single' } : b === 'oak_log' ? { axis: pick(['x', 'y', 'z']) } : {} }; }
    if (r < 0.52) return { block: pick(['stone_brick_stairs', 'oak_stairs']), props: { facing: pick(H), half: pick(['top', 'bottom']), shape: 'straight', waterlogged: rnd() < 0.2 ? 'true' : 'false' } };
    if (r < 0.58) return { block: pick(['stone_slab', 'oak_slab']), props: { type: pick(['top', 'bottom', 'double']), waterlogged: rnd() < 0.2 ? 'true' : 'false' } };
    if (r < 0.63) return { block: pick(['oak_trapdoor', 'iron_trapdoor']), props: { facing: pick(H), half: pick(['top', 'bottom']), open: pick(['true', 'false']), powered: 'false', waterlogged: 'false' } };
    if (r < 0.67) return { block: 'torch', props: {} };
    if (r < 0.70) return { block: 'wall_torch', props: { facing: pick(H) } };
    if (r < 0.73) return { block: 'redstone_wire', props: { power: '0', north: 'none', south: 'none', east: 'none', west: 'none' } };
    if (r < 0.76) return { block: 'repeater', props: { facing: pick(H), delay: String(ri(1, 4)), locked: 'false', powered: 'false' } };
    if (r < 0.78) return { block: 'comparator', props: { facing: pick(H), mode: pick(['compare', 'subtract']), powered: 'false' } };
    if (r < 0.80) return { block: 'lever', props: { face: pick(['floor', 'wall']), facing: pick(H), powered: 'false' } };
    if (r < 0.82) return { block: 'redstone_torch', props: { lit: 'true' } };
    if (r < 0.84) return { block: 'ladder', props: { facing: pick(H), waterlogged: 'false' } };
    if (r < 0.86) return { block: 'oak_sign', props: { rotation: String(ri(0, 15)), waterlogged: 'false' } };
    if (r < 0.88) return { block: 'oak_wall_sign', props: { facing: pick(H), waterlogged: 'false' } };
    if (r < 0.91) return { block: 'water', props: { level: rnd() < 0.7 ? '0' : String(ri(1, 7)) } };
    if (r < 0.92) return { block: 'lava', props: { level: '0' } };
    if (r < 0.94) return { block: 'note_block', props: { note: String(ri(0, 24)), instrument: 'harp', powered: 'false' } };
    if (r < 0.96) return { block: 'stone_button', props: { face: 'wall', facing: pick(H), powered: 'false' } };
    if (r < 0.98) return { block: 'white_carpet', props: {} };
    return { block: 'air', props: {} };
}
/** A generated blueprint: a few stacked boxes (floors, walls, pillars), random blocks, beds and doors, portals, a floating piece, relative to 0,0,0. */
function genBlueprint() {
    const cells = new Map(), put = (x, y, z, block, props = {}) => cells.set(key({ x, y, z }), { x, y, z, block, props });
    const W = ri(3, 10), D = ri(3, 10), Hh = ri(2, 7);
    for (let x = 0; x < W; x++) for (let z = 0; z < D; z++) if (rnd() < 0.85) put(x, 0, z, pick(['stone', 'cobblestone', 'smooth_stone']));
    for (let y = 1; y <= Hh; y++) for (let x = 0; x < W; x++) for (let z = 0; z < D; z++) {
        const edge = x === 0 || z === 0 || x === W - 1 || z === D - 1;
        if ((edge && rnd() < 0.6) || rnd() < 0.12) { const b = randBlock(); put(x, y, z, b.block, b.props); }
    }
    if (rnd() < 0.5) { const x = ri(1, W), z = ri(1, D), f = pick(H), d = { north: [0, -1], south: [0, 1], east: [1, 0], west: [-1, 0] }[f]; put(x, 1, z, 'white_bed', { facing: f, part: 'foot', occupied: 'false' }); put(x + d[0], 1, z + d[1], 'white_bed', { facing: f, part: 'head', occupied: 'false' }); }
    if (rnd() < 0.5) { const x = ri(0, W - 1), z = ri(0, D - 1), f = pick(H); put(x, 1, z, 'oak_door', { facing: f, half: 'lower', hinge: 'left', open: 'false', powered: 'false' }); put(x, 2, z, 'oak_door', { facing: f, half: 'upper', hinge: 'left', open: 'false', powered: 'false' }); }
    if (rnd() < 0.35) {   // a portal: an obsidian frame 4 x 5 with the portal blocks inside
        const x0 = ri(0, W), z0 = ri(0, D), y0 = ri(1, 3), axis = pick(['x', 'z']);
        for (let a = 0; a < 4; a++) for (let b = 0; b < 5; b++) {
            const x = axis === 'x' ? x0 + a : x0, z = axis === 'x' ? z0 : z0 + a, inner = a > 0 && a < 3 && b > 0 && b < 4;
            put(x, y0 + b, z, inner ? 'nether_portal' : 'obsidian', inner ? { axis } : {});
        }
    }
    if (rnd() < 0.3) { const x = ri(0, W - 1), z = ri(0, D - 1); put(x, 1, z, 'soul_sand'); put(x, 2, z, 'soul_fire'); }
    if (rnd() < 0.5) { const y = Hh + ri(2, 5), x = ri(0, W), z = ri(0, D); for (let k = 0; k < ri(1, 6); k++) { const b = randBlock(); put(x + ri(-1, 1), y, z + ri(-1, 1), b.block, b.props); } }
    if (rnd() < 0.3) {   // a small lava pit with walls (the lid waits)
        const x = ri(1, W), z = ri(1, D);
        for (let dx = -1; dx <= 1; dx++) for (let dz = -1; dz <= 1; dz++) for (let y = 1; y <= 4; y++) if (dx || dz) put(x + dx, y, z + dz, 'glass');
        put(x, 1, z, 'lava', { level: '0' }); put(x, 5, z, 'stone');
    }
    return [...cells.values()];
}
function ironFarm() {
    const file = fs.readFileSync(path.join(R0, 'tests/fixtures/easy-ironfarm-fixd.litematic'));
    const placed = lit.place(lit.parse(file), { pos: { x: 22, y: 201, z: 20 } }, { keepAir: false });
    return { cells: bpm.cells(placed.bp), origin: placed.origin };
}

// ---- summaries (the Rust test builds the same shapes)
const ks = (k) => k;
function planSummary(plan) {
    const lv = (L) => ({ list: L.list, of: [...L.of].map(([l, us]) => [l, us]) });
    return {
        count: plan.count, box: [plan.box.x0, plan.box.x1, plan.box.z0, plan.box.z1, plan.box.y0, plan.box.y1], minY: plan.minY, maxY: plan.maxY, groundTop: plan.groundTop,
        mode: plan.mode, levelWindow: plan.levelWindow, axis: plan.zones.axis, zonesN: plan.zones.n,
        list: plan.list.map((c) => [ks(c.k), c.block, c.sup || null, !!c.seed, c.seq, c.layer, c.zone, !!c.late, !!c.tempInStruct, (c.pre || []).join('|'), (c.dirs || []).join(','), pe(c.props).map(([a, b]) => `${a}=${b}`).join(';'), !!c.waterlog, c.of || null, !!c.ignite, (c.frame || []).join('|'), c.body || 0]),
        units: plan.units.map((u) => u.map((c) => c.seq)), deps: plan.deps, zoneUnits: plan.zones.units, zoneOfUnit: plan.zones.ofUnit, seedUnit: plan.seedUnit, unitLayer: plan.unitLayer,
        centre: plan.centre.map((c) => [c.x, c.y, c.z]), zoneCentre: plan.zones.centre.map((c) => [c.x, c.z]), materials: Object.entries(plan.materials), unsupported: plan.unsupported,
        unbuildable: plan.unbuildable.map((u) => [u.at, u.why]), skipped: [plan.skipped.flow, plan.skipped.derived, plan.skipped.unbuildable, plan.skipped.portalCells],
        levels: lv(plan.levels), zoneLevels: plan.zoneLevels.map(lv),
    };
}
const stationOut = (s) => s && { S: [s.S.x, s.S.y, s.S.z], kind: s.kind, serves: s.serves.map((v) => [v.cell.seq, v.sup, v.temp ? [v.temp.x, v.temp.y, v.temp.z] : null, !!v.jump]), base: s.base ? [s.base.x, s.base.y, s.base.z] : null, bridge: s.bridge ? [s.bridge.g, s.bridge.from.x, s.bridge.from.y, s.bridge.from.z, !!s.bridge.far] : null, score: s.score };
/** The reach predicate of the generated calls (32-bit hash of the cell, as Math.imul computes it). */
const reachOf = (k) => (x, y, z) => (((Math.imul(x, 73856093) ^ Math.imul(y, 19349663) ^ Math.imul(z, 83492791)) >>> 0) % 10) < k;

// ---- the cases
const STACK = { white_bed: 1, water_bucket: 1, lava_bucket: 1, oak_sign: 16, snowball: 16, flint_and_steel: 1, oak_door: 64 };
const out = { stack: STACK, plans: [], walks: [], stations: [], gates: [], supply: [], diffs: [] };
const blueprints = [{ name: 'ironfarm', ...ironFarm() }];
for (let n = 0; n < 36; n++) blueprints.push({ name: `gen${n}`, cells: genBlueprint(), origin: { x: ri(-30, 30), y: ri(60, 120), z: ri(-30, 30) } });
{ const hc = C.house({ w: 7, d: 6, h: 3 }); blueprints.push({ name: 'house', cells: hc.map((c) => ({ ...c, props: {} })), origin: { x: 5, y: 70, z: -3 } }); }

const opts = [];
for (const bp of blueprints) {
    const variants = bp.name === 'ironfarm' ? [{ zones: 1 }, { zones: 3 }, { zones: 3, mode: 'layer' }, { zones: 3, mode: 'zlayer', window: 1 }, { zones: 2, weights: [8, 1, 0, 0, 0, 0, 0, 0] }]
        : [{ zones: ri(1, 4), mode: pick(['area', 'area', 'layer', 'zlayer']), window: ri(0, 3) }, { zones: ri(1, 3), weights: rnd() < 0.5 ? null : Array.from({ length: 8 }, () => Math.round(rnd() * 400 - 100) / 100), groundTop: rnd() < 0.3 ? bp.origin.y : null }];
    for (const v of variants) {
        const unknown = bp.name !== 'ironfarm' && rnd() < 0.25 ? [pick(SOLIDS)] : [];
        const o = { zones: v.zones, mode: v.mode || 'area', window: v.window || 0, weights: v.weights === undefined ? null : v.weights, ...(v.groundTop !== undefined && v.groundTop !== null ? { groundTop: v.groundTop } : {}), ...(unknown.length ? { known: (b) => !unknown.includes(b) } : {}) };
        let plan = null, err = null;
        try { plan = P.planBuild(bp.cells, bp.origin, o); } catch (e) { err = e.message; }
        const spec = { name: bp.name, cells: bp.cells.map((c) => [c.x, c.y, c.z, c.block, pe(c.props)]), origin: bp.origin, zones: o.zones, mode: o.mode, window: o.window, weights: o.weights, groundTop: o.groundTop === undefined ? null : o.groundTop, unknown };
        out.plans.push({ spec, err, plan: plan && planSummary(plan) });
        if (plan) opts.push({ bp, o, plan, idx: out.plans.length - 1 });
    }
}

// the costsim walk (every station call), on costsim's world and on the test world
for (const { plan, idx } of opts) {
    for (const costsim of [true, false]) {
        if (!costsim && plan.count > 600 && idx !== 0) continue;
        const trace = [], orig = S.chooseStation;
        S.chooseStation = function (view, cells, o) { const r = orig(view, cells, o); trace.push({ from: [o.from.x, o.from.y, o.from.z], todo: cells.map((c) => c.seq), got: stationOut(r) }); return r; };
        let res;
        try {
            if (costsim) res = CS.simulate(plan);
            else {
                // test_build_plan_pure.js's walk: one bot over every unit, its own world
                const o = plan.origin, w = testWorld(o.y - 1), view = S.viewOf(w, plan.cellSet); let feet = { x: o.x, y: o.y, z: o.z - 4 };
                res = { placed: 0, stations: 0, failed: 0 };
                for (let pass = 0; pass < 8; pass++) {
                    let progress = 0;
                    for (let u = 0; u < plan.units.length; u++) for (let round = 0; round < 12; round++) {
                        const unit = plan.units[u], ready = unit.filter((c) => !R.right(c, w) && R.cellReady(plan, c, w));
                        if (!ready.length) break;
                        const todo = unit.filter((c) => !R.right(c, w)), s = S.chooseStation(view, todo, { from: feet, skip: new Set(), ok: (c, local) => R.readyLocal(plan, c, w, local) });
                        if (!s) { if (pass === 7) res.failed++; break; }
                        res.stations++; feet = s.S;
                        for (const sv of s.serves) { const c = sv.cell; if (c.waterlog) w.waterlog(c.x, c.y, c.z); else { const pr = { ...c.props }; delete pr.waterlogged; w.set(c.x, c.y, c.z, c.block, pr); } res.placed++; progress++; }
                    }
                    if (!progress) break;
                }
            }
        } finally { S.chooseStation = orig; }
        out.walks.push({ plan: idx, costsim, res: costsim ? { time: res.time, span: res.span, temps: res.temps, stations: res.stations, placed: res.placed, failed: res.failed, climb: res.climb, seeds: res.seeds, perZone: res.perZone } : res, trace });
    }
}

// chooseStation on partly built worlds: other bots, failed stations, reach, first, diagnostics
for (const { plan, idx } of opts) {
    for (let n = 0; n < (idx === 0 ? 30 : 6); n++) {
        const o = plan.origin, W = recWorld(o.y - 1, rnd() < 0.5), w = W.w, upto = ri(0, plan.list.length);
        for (const c of plan.list.slice(0, upto)) { if (rnd() < 0.1) continue; if (c.waterlog) w.waterlog(c.x, c.y, c.z); else { const pr = { ...c.props }; delete pr.waterlogged; w.set(c.x, c.y, c.z, c.block, pr); } }
        for (let k = ri(0, 12); k > 0; k--) w.set(o.x + ri(-8, 14), o.y + ri(-1, 8), o.z + ri(-8, 14), pick(['stone', 'pumpkin', 'water', 'lava', 'glass', 'oak_slab', 'air']));
        const u = ri(0, plan.units.length - 1), todo = plan.units[u].filter((c) => !R.right(c, w));
        if (!todo.length) continue;
        const c0 = todo[0], from = { x: c0.x + ri(-6, 6), y: c0.y + ri(-3, 3), z: c0.z + ri(-6, 6) };
        const avoid = Array.from({ length: ri(0, 3) }, () => ({ x: c0.x + rnd() * 12 - 6, y: c0.y + rnd() * 6 - 3, z: c0.z + rnd() * 12 - 6 }));
        const skip = new Set(); for (let k = ri(0, 6); k > 0; k--) skip.add(`${c0.x + ri(-4, 4)},${c0.y + ri(-3, 3)},${c0.z + ri(-4, 4)}`);
        const reachK = rnd() < 0.5 ? ri(3, 10) : null, lateOk = pick([undefined, false, true]);
        plan.lateOk = lateOk;
        const dg = {}, s = S.chooseStation(S.viewOf(w, plan.cellSet), todo, { diag: dg, reach: reachK === null ? undefined : reachOf(reachK), first: (c) => R.cellReady(plan, c, w), from, avoid, skip, ok: (c, local) => R.readyLocal(plan, c, w, local) });
        const ready = todo.map((c) => R.cellReady(plan, c, w));
        delete plan.lateOk;
        out.stations.push({ plan: idx, world: W.spec(), unit: u, todo: todo.map((c) => c.seq), from: [from.x, from.y, from.z], avoid: avoid.map((a) => [a.x, a.y, a.z]), skip: [...skip], reachK, lateOk: lateOk === undefined ? null : lateOk, got: stationOut(s), diag: dg, ready, reachTo: todo.map((c) => S.reachTo(from, c)) });
    }
}

// gateOf / plainOpen / posts on generated ledgers, a fake clock
const realNow = Date.now;
for (const { bp, o, plan, idx } of opts) {
    for (let n = 0; n < (idx === 0 ? 12 : 3); n++) {
        let NOW = 1e12 + ri(0, 1e6); Date.now = () => NOW;
        try {
            const job = require(path.join(R0, 'src/work/jobs/build')).createBuildJob(bp.cells, bp.origin, { leaseMs: 45000 }, o);
            const pl = job.plan, r = job.ledger.regions.get('b0'), nu = pl.units.length;
            const states = [], attempts = [];
            for (let u = 0; u < nu; u++) { const v = rnd(); r.state[u] = v < 0.4 ? 0 : v < 0.55 ? 1 : v < 0.9 ? 2 : 3; r.attempts[u] = rnd() < 0.2 ? ri(1, 3) : 0; states.push(r.state[u]); attempts.push(r.attempts[u]); }
            const bots = ['Fa', 'Fb', 'Fc', 'Fd'].slice(0, ri(1, 4)), botsOut = [];
            for (const id of bots) { const alive = rnd() < 0.8, leftAt = alive ? 0 : NOW - ri(0, 200000); job.ledger.bots.set(id, { id, alive, leftAt }); botsOut.push([id, alive, leftAt]); }
            const W = recWorld(pl.origin.y - 1, true), w = W.w, upto = ri(0, pl.list.length);
            for (const c of pl.list.slice(0, upto)) { if (rnd() < 0.15) continue; if (c.waterlog) w.waterlog(c.x, c.y, c.z); else { const pr = { ...c.props }; delete pr.waterlogged; w.set(c.x, c.y, c.z, c.block, pr); } }
            job.world = rnd() < 0.15 ? null : w;
            job.lastProgress = NOW - pick([0, 5000, 20000, 70000, 100000, 200000]);
            if (rnd() < 0.3) job.lateAt = NOW - ri(0, 5000);
            const lateAt0 = job.lateAt || 0, lp = job.lastProgress;
            const calls = [];
            for (let k = 0; k < Math.min(nu * 2, 160); k++) {
                const u = ri(0, nu - 1), id = rnd() < 0.2 ? null : pick(bots), pos = { x: pl.origin.x + ri(-10, 20), y: pl.origin.y, z: pl.origin.z + ri(-10, 20) };
                if (rnd() < 0.3) { NOW += ri(0, 4000); }
                let op = null;
                if (id && rnd() < 0.2) { const wu = ri(0, nu - 1); posts.working(pl, job, id, wu); op = ['work', id, wu]; } else if (id && rnd() < 0.1) { posts.resting(job, id); op = ['rest', id]; }
                const g = R.gateOf(pl, job, u, id, id ? pos : null);
                calls.push({ now: NOW, u, id, pos: [pos.x, pos.z], g, op, lateOk: pl.lateOk === undefined ? null : pl.lateOk });
            }
            const post = { owner: [...Array(pl.zones.n)].map((_, z) => job.posts.owner[z] || null), of: [...job.posts.of].sort(), ownAt: [...job.posts.ownAt].sort() };
            // posts.order for every bot
            const cands = []; for (let u = 0; u < nu; u++) if (rnd() < 0.5) cands.push(u);
            const ords = bots.map((id) => { const pos = { x: pl.origin.x + ri(-5, 15), z: pl.origin.z + ri(-5, 15) }; return { id, pos: [pos.x, pos.z], now: NOW, order: posts.order(pl, job, cands, { pos, bot: id }, NOW) }; });
            out.gates.push({ plan: idx, states, attempts, bots: botsOut, world: job.world ? W.spec() : null, lastProgress: lp, lateAt: lateAt0, calls, post, lateOk: pl.lateOk === undefined ? null : pl.lateOk, first: (job.first || []).map((v) => (v === undefined ? null : v)), cands, orders: ords });
        } finally { Date.now = realNow; }
    }
}

// supply: needsOf / remaining / batch / wishes / surplus with generated packs
for (const { plan, idx } of opts) {
    for (let n = 0; n < (idx === 0 ? 10 : 2); n++) {
        const W = recWorld(plan.origin.y - 1, true), w = W.w, upto = ri(0, plan.list.length);
        for (const c of plan.list.slice(0, upto)) if (!c.waterlog && rnd() < 0.8) w.set(c.x, c.y, c.z, c.block, c.props);
        const mats = Object.keys(plan.materials), slots = new Array(45).fill(null);
        for (let s = 9; s < 45; s++) { const v = rnd(); if (v < 0.35) slots[s] = { name: pick(mats), count: ri(1, 64) }; else if (v < 0.45) slots[s] = { name: pick(['diamond_pickaxe', 'cobblestone', 'pumpkin', 'bread']), count: ri(1, 64) }; }
        const bot = { inventory: { inventoryStart: 9, inventoryEnd: 45, slots, items: () => slots.slice(9, 45).filter(Boolean) }, registry: { itemsByName: Object.fromEntries(Object.entries(STACK).map(([k, v]) => [k, { stackSize: v }])) } };
        const u = ri(0, plan.units.length - 1), unitNeed = P.needsOf(plan.units[u], w), left = supply.remaining(plan, w);
        const wo = { reserve: pick([3, 10]), topup: rnd() < 0.5, maxStacks: pick([1, 2]), share: pick([2, 3]) };
        out.supply.push({
            plan: idx, world: W.spec(), slots: slots.slice(9, 45).map((s) => s && [s.name, s.count]), unit: u,
            unitNeed: Object.entries(unitNeed), needsAll: Object.entries(P.needsOf(plan.units[u])), remaining: Object.entries(left),
            batch: Object.entries(supply.batch(bot, plan, u, w, unitNeed)), wo, wishes: supply.wishes(bot, unitNeed, left, wo).map((i) => [i.item, i.count]),
            surplus: supply.surplus(bot, plan, unitNeed).map((i) => [i.item, i.count]), slotsOf: supply.slotsOf(bot, left), empty: supply.emptySlots(bot),
        });
    }
}

// diffBuild / extrasOf
for (const { plan, idx } of opts) {
    const W = recWorld(plan.origin.y - 1, true), w = W.w, upto = ri(0, plan.list.length);
    for (const c of plan.list.slice(0, upto)) { if (rnd() < 0.2) continue; if (c.waterlog) w.waterlog(c.x, c.y, c.z); else w.set(c.x, c.y, c.z, rnd() < 0.05 ? 'stone' : c.block, rnd() < 0.1 ? {} : c.props); }
    const b = plan.box; for (let k = ri(0, 10); k > 0; k--) w.set(ri(b.x0 - 6, b.x1 + 6), ri(plan.groundTop + 1, b.y1 + 6), ri(b.z0 - 6, b.z1 + 6), pick(['cobblestone', 'pumpkin', 'chest', 'stone', 'dirt']));
    out.diffs.push({ plan: idx, world: W.spec(), diff: P.diffBuild(plan, w).map((c) => c.seq), extras: P.extrasOf(plan, w).map((e) => [e.x, e.y, e.z, e.block]) });
}

fs.mkdirSync(OUT, { recursive: true });
const file = path.join(OUT, 'builder_l3.json.gz');
fs.writeFileSync(file, zlib.gzipSync(Buffer.from(JSON.stringify(out))));
console.log(`${file}: plans ${out.plans.length}, walks ${out.walks.length} (${out.walks.reduce((n, w) => n + w.trace.length, 0)} station calls), stations ${out.stations.length}, gates ${out.gates.length} (${out.gates.reduce((n, g) => n + g.calls.length, 0)} calls), supply ${out.supply.length}, diffs ${out.diffs.length}; ${fs.statSync(file).size} bytes`);
void POLICY;
