'use strict';
// Parity fixtures of rust/aipbot/src/build/{survey,place,recover}.rs (TASK-20261201-087 stage 3, the survival build crews): the JS originals (src/build/survey.js,
// place.js, recover.js, fastblock.js) run over real Targets (the fixture litematics, several placements) and generated worlds of real 1.21.1 states around them;
// rust/aipbot/tests/build_place_l3.rs recomputes everything and compares exactly (long outputs through FNV-1a digests of the same canonical lines).
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/build_place_fixtures.js [--out DIR]
//
// Files (rust/aipbot/tests/fixtures):
//   build_place_survey.json.gz  per placement and world: the world (per-palette state ids + overrides + unloaded chunks), survey (every task with every field,
//                               counts, kept, have digest), a second survey with the same lit set; place.ways / clickable / rayFirst cases on that world
//   build_place_states.json.gz  per block (every 1.21.1 state): botWorld's block (name, props, shapes), full, outline, faceOf and sturdy toward six directions;
//                               hand-made shapes; clicksFor over state pairs
//   build_place_recover.json.gz per block: gives over items x tools (none, every tier of every tool, shears, enchantments as components), getBack over
//                               inventories, enchantsOf of every tool
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const ROOT = path.resolve(__dirname, '..', '..');
const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', path.join(ROOT, 'rust/aipbot/tests/fixtures')));
const LIT = path.join(ROOT, 'rust/aipbot/tests/fixtures/litematic');

const reg = require('prismarine-registry')('1.21.1');
const Block = require('prismarine-block')(reg);
const S = require(path.join(ROOT, 'src/build/state'));
const SV = require(path.join(ROOT, 'src/build/survey'));
const P = require(path.join(ROOT, 'src/build/place'));
const FB = require(path.join(ROOT, 'src/build/fastblock'));
const RC = require(path.join(ROOT, 'src/build/recover'));
const PI = require(path.join(ROOT, 'src/build/pistons'));
const L = require(path.join(ROOT, 'src/work/jobs/litematic'));
const { Target } = require(path.join(ROOT, 'src/build/target'));

// mulberry32
let seed = 20261202;
function rnd() { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }
const ri = (n) => Math.floor(rnd() * n);
const pick = (a) => a[ri(a.length)];

const num = (v) => String(v);
function fnv(h, s) { const b = Buffer.from(s, 'utf8'); for (let i = 0; i < b.length; i++) { h ^= b[i]; h = Math.imul(h, 0x01000193) >>> 0; } return h >>> 0; }
const FNV0 = 0x811c9dc5;
const props = (p) => Object.entries(p || {}).map(([k, v]) => `${k}=${v}`).join(';');
const stc = (s) => (s ? `${s.name}[${props(s.props)}]` : '~');
function write(name, obj) {
    fs.mkdirSync(OUT, { recursive: true });
    const buf = Buffer.from(JSON.stringify(obj));
    const z = zlib.gzipSync(buf, { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), z);
    console.log(`${name} ${buf.length} -> ${z.length}`);
}

const maxState = reg.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId), 0);
const sid = (n, p = {}) => { try { const b = Block.fromProperties(n, p, 0); return b.name === S.bare(n) && Number.isInteger(b.stateId) ? b.stateId : 0; } catch (_) { return 0; } };
const anyState = (n) => { const b = reg.blocksByName[n]; return b ? b.minStateId + ri(b.maxStateId - b.minStateId + 1) : 0; };
const stOf = (id) => { const b = Block.fromStateId(id, 0); const p = b.getProperties(); return { name: b.name, props: Object.fromEntries(Object.keys(p).map((k) => [k, String(p[k])])) }; };

// ---------------------------------------------------------------------------------------------------------------- shared canonical forms
const taskKeys = new Set(['k', 'kind', 'i', 'x', 'y', 'z', 'want', 'wrong', 'clicks', 'look', 'portal', 'waterlogged']);
function taskC(t, tk) {
    for (const k of Object.keys(tk)) if (!taskKeys.has(k)) throw new Error(`a task field the Rust Task lacks: ${k}`);
    const look = tk.look === undefined || tk.look === null ? 'N' : (tk.look.h === undefined || tk.look.h === null ? '~' : tk.look.h);
    return [tk.k, tk.kind, tk.i, `${tk.x},${tk.y},${tk.z}`, tk.want ? stc(tk.want) : '~', tk.wrong ? 1 : 0, tk.clicks === undefined ? '~' : num(tk.clicks), look,
        tk.portal ? t.portals.indexOf(tk.portal) : '~', tk.waterlogged ? 1 : 0].join('|');
}
const v3 = (a) => a.map(num).join(',');
function wayC(stations, w) {
    return [stations.indexOf(w.station), w.face, w.n.join(','), v3(w.hit), v3(w.look), w.sneak ? 1 : 0, w.lean ? w.lean.join(',') : '~', w.aim ? `${num(w.aim.yaw)},${num(w.aim.pitch)}` : '~', w.under ? 1 : 0].join('|');
}
const rayC = (r) => (r ? `${r.cell.join(',')}|${r.prev ? r.prev.join(',') : '~'}|${r.unknown ? 1 : 0}` : 'null');
const clickC = (c) => (c ? `${c.face}|${v3(c.hit)}|${v3(c.look)}` : 'null');
const faceC = (f) => (f ? `${f.axis}:${num(f.plane)}:${f.rect.map((r) => r.map(num).join('/')).join(',')}:${f.others.join(',')}` : '~');
const shapesC = (sh) => (Array.isArray(sh) ? sh.map((s) => s.map(num).join(',')).join(';') : 'U');
const DIRS = ['down', 'up', 'north', 'south', 'west', 'east'];
function blockC(b) {
    if (!b) return 'null';
    const f = DIRS.map((d) => faceC(P.faceOf(b, d))).join(' '), st = DIRS.map((d) => (P.sturdy(b, d) ? 1 : 0)).join('');
    return `${b.name}[${props(b.props)}]|${shapesC(b.shapes)}|${P.full(b) ? 1 : 0}|${f}|${st}`;
}

// ---------------------------------------------------------------------------------------------------------------- worlds and the survey, place cases on them
const SPICE = ['water', 'lava', 'bubble_column', 'seagrass', 'tall_seagrass', 'kelp', 'kelp_plant', 'short_grass', 'tall_grass', 'fern', 'snow', 'fire', 'soul_fire', 'vine', 'glow_lichen',
    'moving_piston', 'piston_head', 'stone', 'glass', 'obsidian', 'nether_portal', 'chest', 'note_block', 'repeater', 'comparator', 'lever', 'oak_fence_gate', 'oak_door', 'iron_door',
    'spruce_trapdoor', 'daylight_detector', 'hopper', 'observer', 'redstone_wire', 'torch', 'redstone_torch', 'oak_slab', 'stone_brick_wall', 'smooth_stone', 'cobblestone', 'dirt',
    'piston', 'sticky_piston', 'slime_block', 'redstone_block', 'cave_air', 'void_air', 'light', 'structure_void', 'leaf_litter', 'oak_stairs', 'white_carpet', 'rail', 'lily_pad'];
const OVER = { air: () => P.AIR, dirt: () => ({ name: 'dirt', props: {}, shapes: [[0, 0, 0, 1, 1, 1]] }), stone_ns: () => ({ name: 'stone', props: {} }), null: () => null,
    slab: () => ({ name: 'smooth_stone_slab', props: { type: 'bottom' }, shapes: [[0, 0, 0, 1, 0.5, 1]] }), torch: () => ({ name: 'torch', props: {}, shapes: [] }) };
const PLACE_NAMES = ['repeater', 'comparator', 'oak_stairs', 'stone_brick_stairs', 'oak_slab', 'smooth_stone_slab', 'chest', 'trapped_chest', 'torch', 'redstone_torch', 'lever', 'stone_button',
    'spruce_trapdoor', 'iron_trapdoor', 'observer', 'hopper', 'piston', 'sticky_piston', 'dispenser', 'dropper', 'stone_brick_wall', 'oak_fence', 'oak_fence_gate', 'oak_log', 'ladder',
    'oak_door', 'white_bed', 'smooth_stone', 'glass', 'redstone_wire', 'rail', 'powered_rail', 'oak_sign', 'lantern', 'chain', 'end_rod', 'lightning_rod', 'bell', 'grindstone', 'water', 'lava'];

const placements = [
    ['sorter-cell.litematic', 'NONE', 'NONE', [100, 64, -200], true, 8],
    ['sorter-cell.litematic', 'CLOCKWISE_90', 'FRONT_BACK', [-37, 70, 51], true, 6],
    ['easy-ironfarm-fixd.litematic', 'NONE', 'NONE', [100, 64, -200], true, 2],
    ['easy-ironfarm-fixd.litematic', 'CLOCKWISE_90', 'LEFT_RIGHT', [7, -20, 9], false, 2],
    ['iron-farm-34-nether-side-main.litematic', 'NONE', 'NONE', [100, 64, -200], true, 2],
    ['iron-farm-34-nether-side-main.litematic', 'CLOCKWISE_180', 'NONE', [-5, 40, 30], true, 2],
    ['ironfarm-3x-nether-side.litematic', 'COUNTERCLOCKWISE_90', 'NONE', [50, 10, 50], true, 2],
];

async function surveys() {
const surveyOut = [];
let rightTotal = 0, taskTotal = 0, waysFound = 0;
for (const [file, rotation, mirror, pos, keepAir, nScen] of placements) {
    const pl = L.place(L.parse(fs.readFileSync(path.join(LIT, file))), { pos: { x: pos[0], y: pos[1], z: pos[2] }, rotation, mirror }, { keepAir });
    const t = new Target(pl.bp, pl.origin), bx = t.box;
    const palSid = t.palette.map((st) => sid(st.name, st.props));
    const scen = [];
    for (let s = 0; s < nScen; s++) {
        const R = [bx.x - 2, bx.y - 2, bx.z - 2, bx.sx + 4, bx.sy + 4, bx.sz + 4];
        const ridx = (x, y, z) => ((y - R[1]) * R[5] + (z - R[2])) * R[3] + (x - R[0]);
        const inR = (x, y, z) => x >= R[0] && y >= R[1] && z >= R[2] && x < R[0] + R[3] && y < R[1] + R[4] && z < R[2] + R[5];
        const ov = new Map();
        const pRight = [70, 90, 35, 55][s % 4];
        for (let i = 0; i < t.n; i++) {
            const c = t.cell(i), want = t.stateOf(i);
            if (ri(100) < pRight) continue;
            const r = ri(10);
            let id;
            if (r < 2) id = 0;
            else if (r < 5 && !S.AIR.has(want.name)) id = anyState(want.name);
            else if (r < 6 && want.props.waterlogged !== undefined) id = sid(want.name, { ...want.props, waterlogged: want.props.waterlogged === 'true' ? 'false' : 'true' });
            else if (r < 9) id = anyState(pick(SPICE));
            else id = ri(maxState + 1);
            ov.set(ridx(c.x, c.y, c.z), id);
        }
        // outside the box: air, now and then a fluid, a waterlogged block, a plant or stone
        for (let x = R[0]; x < R[0] + R[3]; x++) for (let y = R[1]; y < R[1] + R[4]; y++) for (let z = R[2]; z < R[2] + R[5]; z++) {
            if (t.inside(x, y, z) || ri(8)) continue;
            ov.set(ridx(x, y, z), pick([anyState('water'), sid('water'), anyState('lava'), sid('oak_slab', { type: 'bottom', waterlogged: 'true' }), sid('seagrass'), sid('kelp_plant'), anyState('bubble_column'), sid('stone'), sid('dirt'), sid('oak_stairs', { waterlogged: 'true' })]));
        }
        // pistons: in the other phase, in their own phase with the row moved on, in motion, or as the blueprint has them
        for (const p of t.pistons) {
            if (!p.f) continue;
            const r = Math.max(0, ri(6) - 1), st = t.stateOf(p.i), at = (k) => [p.at.x + p.f[0] * k, p.at.y + p.f[1] * k, p.at.z + p.f[2] * k];
            const put = (c, id) => { if (inR(c[0], c[1], c[2])) ov.set(ridx(c[0], c[1], c[2]), id); };
            if (r === 0) {
                put([p.at.x, p.at.y, p.at.z], sid(st.name, { ...st.props, extended: p.extended ? 'false' : 'true' }));
                const cells = PI.otherPhase(t, p) || [];
                for (const c of cells) put([c.x, c.y, c.z], c.state ? sid(c.state.name, c.state.props) : 0);
                // a block of that phase still to place (its cell empty): a place task with the phase's own state
                for (const c of cells) if (c.state && c.state.name !== 'piston_head' && ri(2)) put([c.x, c.y, c.z], 0);
                if (cells.length && ri(3) === 0) { const c = pick(cells); put([c.x, c.y, c.z], pick([anyState('moving_piston'), sid('stone'), 0, anyState('piston_head')])); }
            } else if (r === 1) {
                put([p.at.x, p.at.y, p.at.z], sid(st.name, st.props));
                const b1 = t.at(...at(1)), b2 = t.at(...at(2));
                const row = [b1, b2].find((b) => b && !S.AIR.has(b.name) && b.name !== 'piston_head');
                if (row) put(at(1 + ri(3)), sid(row.name, row.props));
            } else if (r === 2) {
                put([p.at.x, p.at.y, p.at.z], sid(st.name, { ...st.props, extended: p.extended ? 'false' : 'true' }));
                put(at(1), anyState('moving_piston'));
            } else put([p.at.x, p.at.y, p.at.z], sid(st.name, st.props));
        }
        for (const p of t.portals) for (const i of p.cells) { if (ri(2)) continue; const c = t.cell(i); ov.set(ridx(c.x, c.y, c.z), pick([0, anyState('fire'), anyState('nether_portal'), sid('obsidian'), anyState('water')])); }
        const unloaded = new Set();
        for (let cx = Math.floor(R[0] / 16); cx <= Math.floor((R[0] + R[3] - 1) / 16); cx++) for (let cz = Math.floor(R[2] / 16); cz <= Math.floor((R[2] + R[5] - 1) / 16); cz++) if (ri(9) === 0 && s % 2 === 1) unloaded.add(`${cx},${cz}`);
        const cellAt = (x, y, z) => { if (inR(x, y, z)) { const k = ridx(x, y, z); if (ov.has(k)) return ov.get(k); } return t.inside(x, y, z) ? palSid[t.t[t.idx(x, y, z)]] : 0; };
        // (a cell coordinate NaN, a ray of length 0: prismarine-world has no column there)
        const world = { getColumnAt: ({ x, z }) => { if (!Number.isFinite(x) || !Number.isFinite(z)) return null; const cx = Math.floor(x / 16), cz = Math.floor(z / 16); if (unloaded.has(`${cx},${cz}`)) return null; return { getBlockStateId: ({ x: lx, y, z: lz }) => cellAt(cx * 16 + lx, y, cz * 16 + lz) }; } };
        const bot = { registry: reg, world };
        // the survey, twice with one lit set (a portal's ignite task is made once)
        const lit = new Set();
        const sv = await SV.survey(t, bot, { lit });
        const sv2 = await SV.survey(t, bot, { lit });
        const haveL = sv.have.map((h) => stc(h ? { name: h.name, props: h.props } : null));
        let hh = FNV0; for (const l of haveL) hh = fnv(hh, `${l}\n`);
        rightTotal += sv.right; taskTotal += sv.tasks.length;
        // long lists as digests (every line), with every 50th line kept to locate a difference; the small targets' lists whole
        const dig = (list) => { const lines = list.map((tk) => taskC(t, tk)); let h = FNV0; for (const l of lines) h = fnv(h, `${l}\n`); return { n: lines.length, h, some: t.n < 100 ? lines.map((l, i) => [i, l]) : lines.map((l, i) => [i, l]).filter((e) => e[0] % 50 === 0) }; };
        const survey = { unknown: sv.unknown, right: sv.right, dynamic: sv.dynamic, phased: sv.phased, have: hh, haveSome: haveL.map((l, i) => [i, l]).filter((e) => t.n < 100 || e[0] % 50 === 0), tasks: dig(sv.tasks), kept: dig(sv.kept), tasks2: dig(sv2.tasks),
            counts2: [sv2.unknown, sv2.right, sv2.dynamic, sv2.phased] };
        // place: ways, clickable, rayFirst on this world (with and without `over`)
        const nCases = t.n < 100 ? 120 : 300;
        const placeTasks = sv.tasks.filter((tk) => tk.kind === 'place' || tk.kind === 'fix' || tk.kind === 'clear');
        const ways = [], clicks = [], rays = [];
        const rcell = () => t.cell(ri(t.n));
        // `over`: none, or the target cell emptied (job.js _world's body cells) and a few cells around it changed
        const overOf = (T) => { const r = ri(4); if (r === 0) return null; const o = []; if (r > 1) o.push([T.x, T.y, T.z, 'air']); if (r !== 2) for (let k = ri(4) + 1; k > 0; k--) o.push([T.x + ri(3) - 1, T.y + ri(3) - 1, T.z + ri(3) - 1, pick(Object.keys(OVER))]); return o; };
        const mkWorld = (o) => P.botWorld(bot, o ? new Map(o.map(([x, y, z, kd]) => [`${x},${y},${z}`, OVER[kd]()])) : null);
        for (let q = 0; q < nCases; q++) {
            let T, want;
            if (placeTasks.length && ri(10) < 6) { const tk = pick(placeTasks); T = { x: tk.x, y: tk.y, z: tk.z }; want = t.wantOf(tk); }
            else { const c = rcell(); T = c; want = t.at(c.x, c.y, c.z); }
            if (!want || S.AIR.has(want.name) || ri(5) === 0) want = ri(2) ? stOf(anyState(pick(PLACE_NAMES))) : stOf(ri(maxState + 1));
            if (S.AIR.has(want.name)) want = stOf(anyState('repeater'));
            const item = S.itemOf(want.name, want.props) || want.name;
            const stations = [];
            for (let k = ri(6) + 1; k > 0; k--) {
                const r = ri(6), st = r === 0 ? { x: T.x, y: T.y + 2, z: T.z } : r < 4 ? { x: T.x + ri(5) - 2, y: T.y + ri(3) - 1, z: T.z + ri(5) - 2 } : { x: T.x + ri(7) - 3, y: T.y + ri(5) - 2, z: T.z + ri(7) - 3 };
                if (ri(5) === 0) st.lean = pick([[1, 0], [-1, 0], [0, 1], [0, -1], [0, 0]]);
                stations.push(st);
            }
            const opts = {};
            if (ri(2)) opts.max = ri(3) + 1;
            if (ri(3) === 0) opts.noUnder = true;
            if (ri(6) === 0) opts.sneakAlways = true;
            if (ri(5) === 0) opts.reach = 3.5;
            const o = overOf(T), w = mkWorld(o);
            const res = P.ways(w, T, want, item, stations, opts);
            waysFound += res.length ? 1 : 0;
            ways.push({ T: [T.x, T.y, T.z], want: [want.name, Object.entries(want.props)], item, stations: stations.map((st) => [st.x, st.y, st.z, st.lean || null]), opts: [opts.max ?? null, opts.reach ?? null, opts.sneakAlways ? 1 : 0, opts.noUnder ? 1 : 0], over: o, res: res.map((x) => wayC(stations, x)) });
        }
        for (let q = 0; q < nCases; q++) {
            const T = placeTasks.length && ri(2) ? pick(placeTasks) : rcell(), s0 = { x: T.x + ri(7) - 3, y: T.y + ri(5) - 2, z: T.z + ri(7) - 3 };
            const faces = pick([null, null, ['up'], ['north', 'down'], ['east', 'west', 'south']]), reach = ri(4) === 0 ? 3 : undefined;
            const o = overOf(T), w = mkWorld(o);
            clicks.push({ T: [T.x, T.y, T.z], s: [s0.x, s0.y, s0.z], faces, reach: reach ?? null, over: o, res: clickC(P.clickable(w, T, s0, { reach, faces })) });
        }
        for (let q = 0; q < nCases; q++) {
            const c = rcell(), a = [c.x + rnd(), c.y + rnd() * 2, c.z + rnd()];
            const b = q % 50 === 0 ? [...a] : [a[0] + (rnd() - 0.5) * 12, a[1] + (rnd() - 0.5) * 8, a[2] + (rnd() - 0.5) * 12];
            if (q % 37 === 0) b[ri(3)] = a[0];            // axis-aligned now and then
            const o = overOf(c), w = mkWorld(o);
            rays.push({ a, b, over: o, res: rayC(P.rayFirst(w, a, b)) });
        }
        // overrides delta-coded: [d0, id0, d1, id1, ...] with d the region index minus the previous one
        const ovs = [...ov].sort((p, q) => p[0] - q[0]), flat = []; let prev = 0; for (const [k, id] of ovs) { flat.push(k - prev, id); prev = k; }
        scen.push({ region: R, unloaded: [...unloaded], ov: flat, survey, ways, clicks, rays });
    }
    surveyOut.push({ placement: [file, rotation, mirror, ...pos, keepAir], palSid, scen });
}
console.log(`surveys: ${surveyOut.reduce((a, p) => a + p.scen.length, 0)} worlds, ${rightTotal} right cells, ${taskTotal} tasks; ways cases with a result: ${waysFound}`);
return surveyOut;
}

// ---------------------------------------------------------------------------------------------------------------- per state: botWorld's block, full, faceOf, sturdy; clicksFor
function states() {
    const blocks = [];
    const bot = { registry: reg, world: { getColumnAt: () => ({ getBlockStateId: () => 0 }) } };
    for (const b of reg.blocksArray) {
        let h = FNV0, n = 0;
        for (let id = b.minStateId; id <= b.maxStateId; id++) {
            const e = FB.entry(bot, id), blk = e.air ? P.AIR : e.place;
            h = fnv(h, `${id}|${blockC(blk)}\n`); n++;
        }
        blocks.push([b.name, n, h]);
    }
    const hand = [];
    const shapes = [[], [[0, 0, 0, 1, 1, 1]], [[0, 0, 0, 1, 0.5, 1]], [[0, 0.5, 0, 1, 1, 1]], [[0, 0, 0, 1, 1.5, 1]], [[0.25, 0, 0.25, 0.75, 1.5, 0.75]], [[0, 0, 0, 0.5, 1, 1], [0.5, 0, 0, 1, 1, 1]],
        [[0, 0, 0, 1, 0.5, 1], [0, 0.5, 0, 0.5, 1, 1]], [[0, 0, 0, 1, 1, 0.1875]], [[0.0625, 0, 0.0625, 0.9375, 0.875, 0.9375]], [[0, 0, 0, 1, 1, 1], [0, 0, 0, 1, 1, 1]], [[-0, 0, 0, 1, 1, 1]], [[0, 0, 0, 1.0000001, 1, 1]],
        [[0.2, 0.2, 0.2, 0.8, 0.8, 0.8], [0.1, 0.1, 0.1, 0.9, 0.3, 0.9]], [[0, 0, 0, 1, 0.9999995, 1]]];
    for (const name of ['stone', 'water', 'air', 'cave_air', 'bubble_column', 'lava', 'oak_slab']) for (const sh of shapes) { const b = { name, props: {}, shapes: sh }; hand.push([name, sh, blockC(b)]); }
    hand.push(['torch', null, blockC({ name: 'torch', props: {} })]);
    // outlineOf over every block name and some edge names
    let oh = FNV0;
    const outNames = [...reg.blocksArray.map((b) => b.name), 'redstone_wire_x', 'x_redstone_wire', 'moss_carpet', 'minecraft:torch', 'minecraft:snow', 'snow_block', 'rail_x', 'x_rail', 'tripwire_hook'];
    for (const n of outNames) oh = fnv(oh, `${n}|${shapesC(outline(n))}\n`);
    // clicksFor over pairs of states: of the same block (most), of other blocks, with missing properties
    // (inputs as state ids: [want, have, a property deleted from have or 0, want named minecraft:name 1/0])
    const clicks = [];
    for (const b of reg.blocksArray) {
        let h = FNV0;
        const cnt = b.maxStateId - b.minStateId + 1, pairs = cnt === 1 ? 2 : Math.min(20, cnt * 3), inputs = [];
        for (let k = 0; k < pairs; k++) {
            const wid = b.minStateId + ri(cnt), hid = ri(8) === 0 ? ri(maxState + 1) : b.minStateId + ri(cnt);
            const w = stOf(wid), hv = stOf(hid);
            let del = 0; if (ri(10) === 0) { const ks = Object.keys(hv.props); if (ks.length) { del = pick(ks); delete hv.props[del]; } }
            const pre = ri(12) === 0 ? 1 : 0; if (pre) w.name = `minecraft:${w.name}`;
            const r = SV.clicksFor(w, hv);
            const rs = r ? `${num(r.clicks)}/${r.look === null ? 'N' : (r.look.h === undefined ? '~' : r.look.h)}` : 'null';
            inputs.push([wid, hid, del, pre, rs]);
            h = fnv(h, `${stc(w)}>${stc(hv)}=${rs}\n`);
        }
        blocks.find((x) => x[0] === b.name).push(inputs, h);
    }
    // hand-made pairs (non-numeric notes, NaN, wrap-around)
    const hp = [[['note_block', { note: '3' }], ['note_block', { note: '20' }]], [['note_block', { note: 'x' }], ['note_block', { note: '2' }]], [['note_block', { note: '' }], ['note_block', { note: '2' }]],
        [['repeater', { delay: '1', facing: 'north' }], ['repeater', { delay: '4', facing: 'north' }]], [['birch_fence_gate', { facing: 'west', open: 'true' }], ['birch_fence_gate', { facing: 'west', open: 'false' }]],
        [['oak_fence_gate', { open: 'true' }], ['oak_fence_gate', { open: 'false' }]], [['iron_trapdoor', { open: 'true' }], ['iron_trapdoor', { open: 'false' }]], [['comparator', { mode: 'subtract' }], ['comparator', { mode: 'compare' }]],
        [['lever', { powered: 'true', face: 'wall' }], ['lever', { powered: 'false', face: 'floor' }]], [['daylight_detector', { inverted: 'true' }], ['daylight_detector', { inverted: 'false' }]],
        [['hopper', { facing: 'north' }], ['hopper', { facing: 'south' }]], [['note_block', { note: '3', powered: 'true' }], ['note_block', { note: '3', powered: 'false' }]], [['stone', {}], ['stone', {}]]];
    for (const [w, h] of hp) { const r = SV.clicksFor({ name: w[0], props: w[1] }, { name: h[0], props: h[1] }); clicks.push(['hand', w[0], Object.entries(w[1]), h[0], Object.entries(h[1]), r ? num(r.clicks) : null, r ? (r.look === null ? 'N' : (r.look.h === undefined ? '~' : r.look.h)) : null]); }
    // the regexes over every name
    const names = [...reg.blocksArray.map((b) => b.name), 'grass', 'minecraft:water', 'seagrass_x', ''];
    const rx = names.map((n) => [n, SV.REPLACEABLE.test(n) ? 1 : 0, SV.WATERY.test(n) ? 1 : 0, SV.FLUID({ name: n, props: { waterlogged: 'true' } }) ? 1 : 0]);
    return { blocks, hand, outline: oh, clicks, rx, consts: [SV.CLICKS.note, SV.CLICKS.delay, P.REACH, P.EYE, P.EYE_SNEAK] };
}
// place.js keeps outlineOf private: the same function read from its source
const outline = (() => { const src = fs.readFileSync(path.join(ROOT, 'src/build/place.js'), 'utf8'); const m = /const OUTLINE = [^\n]*\n[\s\S]*?(function outlineOf\(b\) \{[\s\S]*?\n\})/.exec(src); const OUTLINE = [[0.25, 0, 0.25, 0.75, 0.5, 0.75]]; void OUTLINE; return (n) => eval(`(${m[1]})`)({ name: n }); })();   // eslint-disable-line no-eval

// ---------------------------------------------------------------------------------------------------------------- recover
function recover() {
    const E = (n) => reg.enchantmentsByName[n].id;
    const ench = (list) => ({ type: 'enchantments', data: { enchantments: list.map(([id, level]) => ({ id, level })), showTooltip: true } });
    const stored = (list) => ({ type: 'stored_enchantments', data: { enchantments: list.map(([id, level]) => ({ id, level })), showTooltip: true } });
    const TIERS = ['wooden', 'stone', 'iron', 'golden', 'diamond', 'netherite'], KINDS = ['pickaxe', 'axe', 'shovel', 'hoe', 'sword'];
    const specs = [];
    for (const t of TIERS) for (const k of KINDS) specs.push([`${t}_${k}`, []]);
    specs.push(['shears', []], ['stick', []], ['enchanted_book', [['stored', [[E('silk_touch'), 1]]]]]);
    specs.push(['diamond_pickaxe', [['ench', [[E('silk_touch'), 1]]]]], ['iron_pickaxe', [['ench', [[E('efficiency'), 3]]]]], ['shears', [['ench', [[E('silk_touch'), 1]]]]],
        ['diamond_axe', [['ench', [[E('silk_touch'), 1], [E('unbreaking'), 2]]]]], ['netherite_shovel', [['ench', [[E('silk_touch'), 0]]]]], ['golden_hoe', [['stored', [[E('silk_touch'), 1]]]]],
        ['wooden_pickaxe', [['ench', [[999, 1], [E('silk_touch'), 2]]]]], ['stone_pickaxe', [['ench', [[999, 1]]]]], ['iron_axe', [['ench', [[E('silk_touch'), 1], [E('silk_touch'), 0]]]]],
        ['netherite_pickaxe', [['ench', [[E('fortune'), 3]]], ['ench', [[E('silk_touch'), 1]]]]], ['diamond_hoe', [['ench', [[-1, 1], [E('silk_touch'), 1]]]]], ['iron_sword', [['ench', [[E('sharpness'), 5]]]]]);
    const mk = ([name, comps]) => ({ name, type: reg.itemsByName[name].id, count: 1, components: comps.map(([k, l]) => (k === 'ench' ? ench(l) : stored(l))) });
    const tools = specs.map(mk);
    const enchants = tools.map((t) => [...RC.enchantsOf({ registry: reg }, t)].map(([n, l]) => `${n}=${num(l)}`).join(','));
    // inventories as indexes into `specs` (no stack twice: the answer names a position)
    const invs = [[], [10], [33, 20], [34, 33, 10], [30, 5, 6, 31, 18], [36, 35, 12], [39, 40, 42], [41, 43, 37, 38, 44], [25, 0, 29], [32, 38]];
    const loot = reg.blockLoot;
    const blocks = [...reg.blocksArray.map((b) => b.name), 'grass', 'minecraft:glass', 'not_a_block'];
    const out = [];
    for (const name of blocks) {
        const items = [...new Set([S.bare(name), ...((loot[name] && loot[name].drops) || []).map((d) => d.item), S.itemOf(S.bare(name)) || 'stone', 'cobblestone'])];
        const gv = items.map((it) => [null, ...tools].map((t) => (RC.gives({ registry: reg }, name, it, t) ? 1 : 0)).join('')).join(' ');
        const gb = [];
        for (const it of items) for (const inv of invs) {
            const bot = { registry: reg, inventory: { items: () => inv.map((i) => tools[i]) } };
            const r = RC.getBack(bot, name, it);
            gb.push(r.ok ? `1:${r.tool ? inv.map((i) => tools[i]).indexOf(r.tool) : '~'}` : `0:${r.why}`);
        }
        out.push([name, items, gv, gb.join('|')]);
    }
    return { specs, enchants, invs, blocks: out };
}

(async () => {
    write('build_place_survey.json.gz', { placements: await surveys() });
    write('build_place_states.json.gz', states());
    write('build_place_recover.json.gz', recover());
})().catch((e) => { console.error(e); process.exit(1); });
