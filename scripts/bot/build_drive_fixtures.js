'use strict';
// L3 parity fixtures of rust/aipbot/src/build/drive/pure.rs (TASK-20261201-087 stage 3): drive.js's functions that read only what they are given
// (underBody, bodyIn, underCrew, holds, holdsFluid, lavaWithin, shutsInAt, closesIn, keepRubble, needsFor, worn, materials, outOfStock) run over
// seeded worlds, positions and counts; written as gzip JSON that rust/aipbot/tests/build_drive_l3.rs replays and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/build_drive_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// drive.js exports some of them only: the module is compiled here with its unexported functions added to its exports (the file is not changed).
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const Module = require('module');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
if (process.env.TEMP_BLOCK) throw new Error('run without TEMP_BLOCK');
const SRC = path.join(__dirname, '..', '..', 'src');
const file = path.join(SRC, 'build', 'drive.js');
const m = new Module(file, module);
m.filename = file; m.paths = Module._nodeModulePaths(path.dirname(file));
m._compile(fs.readFileSync(file, 'utf8') + '\nmodule.exports = { ...module.exports, keepRubble, shutsInAt, lavaWithin, holdsFluid, underCrew, crewAt };\n', file);
const D = m.exports;
const { Vec3 } = require('vec3');

let seed = 0x0d71e087;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const NOW = 1_700_000_000_000;
Date.now = () => NOW;

// blocks: [name, props, boundingBox]
const BLOCKS = [['air', {}, 'empty'], ['air', {}, 'empty'], ['air', {}, 'empty'], ['stone', {}, 'block'], ['stone', {}, 'block'], ['glass', {}, 'block'], ['water', { level: '0' }, 'empty'],
    ['lava', { level: '0' }, 'empty'], ['torch', {}, 'empty'], ['oak_slab', { type: 'bottom', waterlogged: 'true' }, 'block'], ['oak_slab', { type: 'bottom', waterlogged: 'false' }, 'block'],
    ['kelp', { age: '3' }, 'empty'], ['seagrass', {}, 'empty'], ['redstone_wire', { power: '0' }, 'empty'], ['piston_head', { facing: 'up' }, 'block'], ['dirt', {}, 'block']];
function world(n, dens) {
    const w = new Map();
    for (let i = 0; i < n; i++) { const b = rnd() < dens ? pick(BLOCKS.slice(3)) : pick(BLOCKS); w.set(`${ri(-4, 4)},${ri(60, 68)},${ri(-4, 4)}`, b); }
    return w;
}
const wl = (w) => [...w.entries()].map(([k, b]) => [k, b[0], Object.entries(b[1]), b[2]]);
const UNLOADED = (x, y, z) => x === 9 && z === 9;
function fakeBot(w, pos, players = {}) {
    return {
        username: 'me',
        entity: pos ? { position: new Vec3(pos[0], pos[1], pos[2]), onGround: false } : undefined,
        players,
        blockAt: (p) => { if (UNLOADED(p.x, p.y, p.z)) return null; const b = w.get(`${p.x},${p.y},${p.z}`) || BLOCKS[0]; return { name: b[0], getProperties: () => b[1], boundingBox: b[2] }; },
    };
}
const P = (n) => Array.from({ length: n }, () => [ri(-30, 30) / 10 + 0.5, 60 + ri(0, 80) / 10, ri(-30, 30) / 10 + 0.5]);
const out = { cases: [] };
const push = (c) => out.cases.push(c);

for (let k = 0; k < 400; k++) {
    const w = world(ri(20, 200), rnd());
    const pos = rnd() < 0.1 ? null : [ri(-40, 40) / 10, 60 + ri(0, 80) / 10, ri(-40, 40) / 10];
    const ps = P(ri(0, 4));
    const players = {}; ps.forEach((p, i) => { players[`b${i}`] = { username: `b${i}`, entity: { position: new Vec3(...p) } }; });
    if (pos && rnd() < 0.7) players.me = { username: 'me', entity: null };
    const bot = fakeBot(w, pos, players);
    if (pos && players.me) players.me.entity = bot.entity;
    const members = new Map(ps.filter(() => rnd() < 0.7).map((_, i) => [`b${i}`, {}]));
    const job = { bots: members, routes: null };
    const c = { x: ri(-4, 4), y: ri(60, 68), z: ri(-4, 4) };
    const f = { x: ri(-3, 3), y: ri(60, 66), z: ri(-3, 3) };
    push({
        w: wl(w), pos, players: ps, me: !!players.me, members: [...members.keys()], c: [c.x, c.y, c.z], f: [f.x, f.y, f.z],
        underBody: D.underBody(bot, c), bodyIn: D.bodyIn(bot, c), underCrew: D.underCrew(job, bot, c.x, c.y, c.z),
        holdsFluid: D.holdsFluid(bot, c.x, c.y, c.z), lava1: D.lavaWithin(bot, c, 1), lava2: D.lavaWithin(bot, c, 2), shuts: D.shutsInAt(bot, f, c),
    });
}
// closesIn: a box, the bot inside, members
for (let k = 0; k < 300; k++) {
    const w = world(ri(50, 400), 0.3 + rnd() * 0.6);
    const box = { x: -3, y: 60, z: -3, sx: ri(3, 7), sy: ri(3, 7), sz: ri(3, 7) };
    const pos = [ri(-3, 3) + 0.5, ri(60, 65), ri(-3, 3) + 0.5];
    const ps = P(ri(0, 3));
    const players = {}; ps.forEach((p, i) => { players[`b${i}`] = { username: `b${i}`, entity: { position: new Vec3(...p) } }; });
    const bot = fakeBot(w, pos, players);
    const job = { bots: new Map(ps.map((_, i) => [`b${i}`, {}])), t: { box } };
    const c = { x: ri(-3, 3), y: ri(60, 66), z: ri(-3, 3) };
    push({ closes: true, w: wl(w), box: [box.x, box.y, box.z, box.sx, box.sy, box.sz], pos, players: ps, c: [c.x, c.y, c.z], out: D.closesIn(job, bot, c) });
}
// holds
const WANTS = [['stone', {}], ['oak_slab', { type: 'bottom' }], ['water', { level: '0' }], ['air', {}], ['redstone_wire', { power: '3' }], ['piston', { facing: 'up', extended: 'false' }], ['glass', {}]];
for (let k = 0; k < 400; k++) {
    const w = world(ri(5, 60), rnd());
    const bot = fakeBot(w, [0, 64, 0]);
    const kind = pick(['seal', 'fill', 'clear', 'untemp', 'scaffold', 'place', 'fix', 'ignite', 'ignite']);
    const c = { x: ri(-4, 4), y: ri(60, 68), z: ri(-4, 4) };
    if (rnd() < 0.05) { c.x = 9; c.z = 9; }
    const tk = { kind, x: c.x, y: c.y, z: c.z, k: `${c.x},${c.y},${c.z}`, want: { name: pick(WANTS)[0], props: {} } };
    const wn = pick(WANTS); tk.want = { name: wn[0], props: wn[1] };
    let portal = null;
    if (kind === 'ignite' && rnd() < 0.7) { portal = [ri(-4, 4), ri(60, 68), ri(-4, 4)]; tk.portal = { at: { x: portal[0], y: portal[1], z: portal[2] } }; if (rnd() < 0.5) w.set(portal.join(), ['nether_portal', { axis: 'x' }, 'empty']); }
    const job = { t: { wantOf: (t) => t.want } };
    const r = D.holds(job, bot, tk);
    push({ holds: true, w: wl(w), kind, c: [c.x, c.y, c.z], want: [tk.want.name, Object.entries(tk.want.props)], portal, ok: r.ok, why: r.why === undefined ? null : r.why });
}
// keepRubble sequences
const NAMES = ['dirt', 'cobblestone', 'netherrack', 'stone', 'glass', 'pumpkin', 'smooth_stone', 'redstone', 'torch', 'oak_planks', 'andesite', 'cobbled_deepslate'];
for (let k = 0; k < 200; k++) {
    const items = new Map(NAMES.filter(() => rnd() < 0.3).map((n) => [n, ri(1, 50)]));
    const available = new Set(NAMES.filter(() => rnd() < 0.3));
    const keep = D.keepRubble({ t: { items }, available });
    const seq = Array.from({ length: ri(1, 20) }, () => [pick(NAMES), ri(1, 64)]);
    push({ keep: true, items: [...items.keys()], available: [...available], seq, out: seq.map(([n, c]) => keep(n, c)) });
}
// needsFor
const TOOLS = ['diamond_pickaxe', 'iron_pickaxe', 'stone_shovel', 'iron_axe', 'golden_axe'];
const STACK = { white_bed: 1, diamond_pickaxe: 1, iron_pickaxe: 1, stone_shovel: 1, iron_axe: 1, golden_axe: 1, ender_pearl: 16 };
const DUR = { diamond_pickaxe: 1561, iron_pickaxe: 250, stone_shovel: 131, iron_axe: 250, golden_axe: 32 };
const ALL = NAMES.concat(TOOLS, ['white_bed', 'ender_pearl', 'repeater']);
for (let k = 0; k < 400; k++) {
    const pack = Array.from({ length: ri(0, 12) }, () => { const n = pick(ALL); return { name: n, count: STACK[n] === 1 ? 1 : ri(1, 64), durabilityUsed: DUR[n] ? ri(0, DUR[n]) : 0 }; });
    const registry = { itemsByName: {} }; for (const n of ALL) registry.itemsByName[n] = { name: n, stackSize: STACK[n] || 64, maxDurability: DUR[n] };
    const bot = { inventory: { items: () => pack }, registry };
    const totals = {}; for (const n of ALL.filter(() => rnd() < 0.5)) totals[n] = ri(0, 400);
    const crew = {}; for (const n of ALL.filter(() => rnd() < 0.3)) crew[n] = ri(0, 300);
    const outOf = new Map(ALL.filter(() => rnd() < 0.15).map((n) => [n, NOW + (rnd() < 0.5 ? 1000 : -1000)]));
    const items = new Map(NAMES.filter(() => rnd() < 0.3).map((n) => [n, 1]));
    const job = { crewNeeds: () => crew, supply: rnd() < 0.1 ? null : { totals }, t: { items }, tempItem: rnd() < 0.2 ? null : pick(['dirt', 'cobblestone', 'netherrack']), outOf: rnd() < 0.1 ? null : outOf };
    const need = {}; for (const n of ALL.filter(() => rnd() < 0.3)) need[n] = ri(1, 200);
    const r = D.needsFor(job, bot, need);
    push({
        needs: true, pack: pack.map((i) => [i.name, i.count, i.durabilityUsed]), stack: Object.entries(STACK), dur: Object.entries(DUR), totals: job.supply ? Object.entries(totals) : null, crew: Object.entries(crew),
        out_of: job.outOf ? [...outOf.entries()] : [], items: [...items.keys()], temp: job.tempItem, need: Object.entries(need), out: Object.entries(r),
    });
}
// materials / outOfStock
for (let k = 0; k < 300; k++) {
    const its = NAMES.filter(() => rnd() < 0.5);
    const items = new Map(its.map((n) => [n, ri(1, 300)]));
    const tasks = new Map(); for (let i = 0; i < ri(0, 60); i++) { const kind = pick(['place', 'place', 'clear', 'untemp']); tasks.set(`t${i}`, { kind, item: rnd() < 0.9 ? pick(its.length ? its : NAMES) : null }); }
    const parkedTk = rnd() < 0.5 ? null : new Map(Array.from({ length: ri(0, 20) }, (_, i) => [`p${i}`, { tk: { kind: pick(['place', 'clear']), item: pick(NAMES) } }]));
    const totals = {}; for (const n of NAMES.filter(() => rnd() < 0.6)) totals[n] = ri(0, 500);
    const packs = new Map(Array.from({ length: ri(0, 4) }, (_, i) => { const o = {}; for (const n of NAMES.filter(() => rnd() < 0.3)) o[n] = ri(0, 64); return [`b${i}`, o]; }));
    const hold = () => { const o = {}; for (const n of NAMES.filter(() => rnd() < 0.3)) o[n] = ri(0, 100); return o; };
    const sites = rnd() < 0.15 ? [] : [{ x: 0, y: 64, z: 0, holdsAll: rnd() < 0.2 ? undefined : hold() }];
    const depot = Array.from({ length: ri(0, 3) }, () => ({ holds: rnd() < 0.3 ? undefined : hold() }));
    const ground = hold(), gone = hold(), sum = {}; for (const n of NAMES.filter(() => rnd() < 0.3)) sum[n] = { spawned: hold() };
    const lost = new Map(NAMES.filter(() => rnd() < 0.2).map((n) => [n, ri(1, 10)]));
    const outOf = rnd() < 0.2 ? null : new Map(NAMES.filter(() => rnd() < 0.4).map((n) => [n, NOW + 5]));
    const job = { supply: { totals }, tasks, parkedTk, _itemOf: (tk) => tk.item, packs, sites, depot, t: { items }, lost, outOf,
        itemWatch: { ground: () => ground, despawned: () => gone, summary: () => sum } };
    const left = []; for (const tk of tasks.values()) if (tk.kind === 'place' && tk.item) left.push(tk.item); if (parkedTk) for (const { tk } of parkedTk.values()) if (tk.kind === 'place' && tk.item) left.push(tk.item);
    push({
        mat: true, totals: Object.entries(totals), left, packs: [...packs.values()].map(ent => Object.entries(ent)), site: sites.length ? (sites[0].holdsAll ? Object.entries(sites[0].holdsAll) : null) : null, has_site: sites.length > 0,
        depot: depot.filter((d) => d.holds).map((d) => Object.entries(d.holds)), ground: Object.entries(ground), gone: Object.entries(gone), summary: Object.entries(sum).map(([k, v]) => [k, Object.entries(v.spawned)]),
        items: [...items.entries()], lost: [...lost.entries()], out_of: outOf ? [...outOf.entries()] : null,
        materials: D.materials(job).map((r) => [r.it, r.supplied, r.placed, r.packs, r.store, r.unaccounted, r.ground, r.despawned, r.dugLost, r.other, r.needLeft, Object.entries(r.spawned)]),
        oos: [...D.outOfStock(job)],
    });
}
fs.mkdirSync(OUT, { recursive: true });
fs.writeFileSync(path.join(OUT, 'build_drive.json.gz'), zlib.gzipSync(JSON.stringify(out), { level: 9 }));
console.log(`build_drive.json.gz: ${out.cases.length} cases`);
