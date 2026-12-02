'use strict';
// L3 parity fixtures of rust/aipbot/src/build/{supply,pool,items,pauses}.rs (TASK-20261201-087 stage 3): the pure parts of src/build/supply.js, pool.js,
// items.js and pauses.js run over generated inputs, their outputs written as gzip JSON that rust/aipbot/tests/build_supply_l3.rs reads and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/build_supply_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// Cases (seeded, so the file is the same on every run): packs with shulker boxes with and without container components (boxHolds, carried, freeSlots,
// emptyBox, supplyBoxes, stackOf, the containers' totals as storeRead / readSupply count them), tempFrom with and without the operator's names,
// pool.room and pool.near over generated views, the Pool's bookkeeping over generated crews, tasks and clocks (keeps, spare, canSpare, busy, offers,
// open / close / forGiver / leave, status, the job's log), ItemWatch event sequences with their queries and log, pauses sequences (nested labels,
// packets, ticks, failures, synchronous sections) with table(). TEMP_BLOCK must be unset (tempFrom's first phase); the second phase sets it.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
if (process.env.TEMP_BLOCK) throw new Error('run without TEMP_BLOCK');
const SRC = path.join(__dirname, '..', '..', 'src');
const R = (p) => require(path.join(SRC, p));

// mulberry32
let seed = 0x5bb1e087;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const strip = (v) => JSON.parse(JSON.stringify(v === undefined ? null : v));
const ent = (o) => Object.entries(o);          // a JS object as [[k, v], ...] (key order kept)

// ---- a registry: ids, names, stack sizes (some unknown ids in the packs' boxes)
const ITEMS = ['smooth_stone', 'glass', 'repeater', 'redstone', 'dirt', 'cobblestone', 'pumpkin', 'white_bed', 'torch', 'oak_planks', 'diamond_pickaxe', 'iron_axe',
    'shears', 'white_shulker_box', 'shulker_box', 'red_shulker_box', 'obsidian', 'netherrack', 'stone', 'ender_pearl', 'weird', 'stone_shovel', 'andesite', 'spruce_planks'];
const STACK = { white_bed: 1, diamond_pickaxe: 1, iron_axe: 1, shears: 1, white_shulker_box: 1, shulker_box: 1, red_shulker_box: 1, stone_shovel: 1, ender_pearl: 16, weird: 0 };
const reg = { items: {}, itemsByName: {} };
ITEMS.forEach((n, i) => { const it = { id: i + 1, name: n, stackSize: STACK[n] ?? 64 }; reg.items[i + 1] = it; reg.itemsByName[n] = it; });
const REG = ITEMS.map((n, i) => [i + 1, n, STACK[n] ?? 64]);
const isBox = (n) => /(^|_)shulker_box$/.test(n);

function boxEntries() {
    const out = [];
    for (let i = ri(0, 6); i > 0; i--) {
        const r = rnd();
        if (r < 0.08) out.push(null);
        else if (r < 0.12) out.push(7);
        else if (r < 0.2) out.push({ itemCount: 0 });
        else out.push({ itemId: rnd() < 0.1 ? 900 + ri(0, 5) : ri(1, ITEMS.length), ...(rnd() < 0.15 ? {} : { itemCount: rnd() < 0.1 ? 0 : ri(1, 64) }) });
    }
    return out;
}
function boxComponents() {
    const r = rnd();
    if (r < 0.15) return undefined;
    if (r < 0.25) return [];
    if (r < 0.32) return [{ type: 'custom_name', data: 'x' }];
    if (r < 0.38) return [{ type: 'container' }];
    if (r < 0.45) return [null, { type: 'container', data: { contents: boxEntries() } }];
    return [{ type: 'container', data: { contents: boxEntries() } }];
}
// the object entries of a stack's container component, as the Rust side reads them: [itemId|null, itemCount|null]
function entriesOf(it) {
    const c = (it.components || []).find((k) => k && k.type === 'container');
    return ((c && c.data && c.data.contents) || []).filter((s) => s && typeof s === 'object').map((s) => [s.itemId ?? null, s.itemCount ?? null]);
}
function genStack(slot, names = ITEMS) {
    const name = pick(names), max = STACK[name] ?? 64;
    const it = { name, count: ri(1, Math.max(1, max || 64)), slot, type: ITEMS.indexOf(name) + 1 };
    if (isBox(name) || rnd() < 0.05) it.components = boxComponents();
    return it;
}
function genPack(n = ri(0, 36), names = ITEMS) {
    const slots = []; for (let s = 9; s < 45; s++) slots.push(s);
    for (let i = slots.length - 1; i > 0; i--) { const j = Math.floor(rnd() * (i + 1)); [slots[i], slots[j]] = [slots[j], slots[i]]; }
    const use = slots.slice(0, Math.min(n, 36)).sort((a, b) => a - b);
    if (rnd() < 0.05) use.push(pick([5, 45, 46]));
    return use.map((s) => genStack(s, names));
}
const stackJson = (it) => ({ slot: it.slot, name: it.name, count: it.count, type: it.type, entries: entriesOf(it) });
const botOf = (stacks) => ({ registry: reg, inventory: { items: () => stacks } });

const out = { registry: REG, supply: [], temps: [], room: [], near: [], pool: [], items: [], pauses: [] };

// ---- 1. supply: packs and containers
{
    const SUP = R('build/supply');
    for (let n = 0; n < 400; n++) {
        const pack = genPack(), bot = botOf(pack);
        const build = rnd() < 0.3 ? null : new Set(ITEMS.filter(() => rnd() < 0.3));
        const win = { containerItems: () => pack };
        const names = ITEMS.filter(() => rnd() < 0.3);
        out.supply.push({
            pack: pack.map(stackJson), build: build ? [...build] : null,
            holds: pack.map((it) => ent(SUP.boxHolds(bot, it))),
            carried: ent(SUP.carried(bot)), free: SUP.freeSlots(bot),
            empty: pack.map((it) => isBox(it.name) && Object.keys(SUP.boxHolds(bot, it)).length === 0),
            boxes: SUP.supplyBoxes(bot, build).map((i) => i.slot),
            stackOf: names.map((k) => [k, SUP.stackOf(bot, k)]).concat([['nonesuch', SUP.stackOf(bot, 'nonesuch')]]),
            _win: win,
        });
    }
}
// the containers' totals: readSupply over fake sites (reach ok, open gives the window), as the material ledger reads them
(async () => {
    const SUP = R('build/supply');
    for (const c of out.supply) {
        const win = c._win; delete c._win;
        const bot = { ...botOf([]), blockAt: () => ({ name: 'chest' }), openContainer: async () => ({ containerItems: win.containerItems, slots: [], inventoryStart: 27, inventoryEnd: 63 }), closeWindow: () => {} };
        const r = await SUP.readSupply(bot, [{ x: 1, y: 2, z: 3 }], async () => ({ ok: true }), {});
        c.totals = ent(r.totals);
    }

    // ---- 2. tempFrom: without the operator's names (TEMPS), then with them (TEMP_BLOCK set, setExtra)
    {
        const SUP = R('build/supply');
        const gen = () => { const t = {}; for (const n of [...SUP.TEMPS, 'pumpkin', 'glass', 'weird'].filter(() => rnd() < 0.4)) t[n] = rnd() < 0.2 ? 0 : ri(1, 99); return t; };
        for (let n = 0; n < 150; n++) { const totals = gen(), used = new Set([...SUP.TEMPS, 'pumpkin'].filter(() => rnd() < 0.3)); out.temps.push({ only: [], totals: ent(totals), used: [...used], r: SUP.tempFrom(totals, used) }); }
        process.env.TEMP_BLOCK = 'pumpkin';
        for (const k of Object.keys(require.cache)) if (/src\/work\/bot\/tempblocks\.js$/.test(k)) delete require.cache[k];
        const TB = R('work/bot/tempblocks');
        for (let n = 0; n < 150; n++) {
            const extra = ['pumpkin', 'dirt', 'netherrack', 'glass', 'oak_planks', 'weird'].filter(() => rnd() < 0.4).slice(0, 5);
            TB.setExtra(extra.length ? extra : ['pumpkin']);
            const totals = gen(), used = new Set([...SUP.TEMPS, 'pumpkin', 'glass'].filter(() => rnd() < 0.3));
            out.temps.push({ only: TB.only(), totals: ent(totals), used: [...used], r: SUP.tempFrom(totals, used) });
        }
        delete process.env.TEMP_BLOCK;
    }

    // ---- 3. room
    {
        const { room } = R('build/pool');
        for (let n = 0; n < 300; n++) {
            const pack = genPack(ri(0, 36), ['smooth_stone', 'glass', 'white_bed', 'ender_pearl', 'dirt', 'weird', 'nonesuch']);
            const items = {}; for (const k of ['smooth_stone', 'glass', 'white_bed', 'ender_pearl', 'weird', 'nonesuch', 'torch'].filter(() => rnd() < 0.5)) items[k] = ri(1, 300);
            const r = room(botOf(pack), items);
            out.room.push({ pack: pack.map(stackJson), items: ent(items), r: ent(r) });
        }
    }

    // ---- 4. near(gf, view, floors) over generated views
    {
        const { near } = R('build/pool');
        for (let n = 0; n < 200; n++) {
            const gf = { x: ri(-20, 20), y: ri(50, 80), z: ri(-20, 20) }, W = 11, H = 6;
            const x0 = gf.x - 5, y0 = gf.y - 3, z0 = gf.z - 5;
            const free = [], stands = [];
            for (let i = 0; i < W * H * W; i++) { free.push(rnd() < 0.7 ? 1 : 0); stands.push(rnd() < 0.6 ? 1 : 0); }
            const at = (a, x, y, z) => { const i = x - x0, j = y - y0, k = z - z0; if (i < 0 || j < 0 || k < 0 || i >= W || j >= H || k >= W) return false; return !!a[(j * W + k) * W + i]; };
            const view = { free: (x, y, z) => at(free, x, y, z), stands: (x, y, z) => at(stands, x, y, z) };
            const mode = n % 3, g = near(gf, mode === 0 ? null : view, { floors: mode !== 2 });
            let bits = '';
            for (let y = gf.y - 2; y <= gf.y + 2; y++) for (let z = gf.z - 4; z <= gf.z + 4; z++) for (let x = gf.x - 4; x <= gf.x + 4; x++) bits += g(x, y, z) ? '1' : '0';
            out.near.push({ gf, x0, y0, z0, w: W, h: H, free: free.join(''), stands: stands.join(''), mode, bits });
        }
    }

    // ---- 5. the Pool's bookkeeping over generated crews
    {
        const { Pool } = R('build/pool');
        const realNow = Date.now;
        for (let n = 0; n < 60; n++) {
            let clock = 1.7e12 + ri(0, 1e9);
            Date.now = () => clock;
            const names = ['Ba', 'Bb', 'Bc', 'Bd', 'Be'].slice(0, ri(2, 5));
            const items = ['smooth_stone', 'glass', 'repeater', 'redstone', 'dirt', 'cobblestone', 'diamond_pickaxe', 'white_shulker_box', 'pumpkin', 'netherrack', 'torch'];
            const logs = [];
            const job = {
                tasks: new Map(), parked: new Map(), noStance: new Map(), claims: new Map(), recs: new Map(),
                t: { items: new Set(items.filter(() => rnd() < 0.6)) }, gate: rnd() < 0.5 ? { inside: new Set() } : null, log: (m) => logs.push(m),
                record(name) { let r = this.recs.get(name); if (!r) this.recs.set(name, (r = { ok: [], bad: [], empty: [] })); const t = Date.now() - 600000; for (const a of [r.ok, r.bad, r.empty]) while (a.length && a[0] < t) a.shift(); return r; },
                _addNeeds(need, tk) { for (const [it, k] of tk.needs) need[it] = (need[it] || 0) + k; return need; },
            };
            const state = {};          // name -> {pos, water, alive, pack}
            const bots = {};
            const mkBot = (nm) => {
                const s = state[nm];
                return { get entity() { return s.alive ? { position: s.pos, isInWater: s.water, onGround: false } : null; }, registry: reg, inventory: { items: () => s.pack } };
            };
            const randPos = () => ({ x: ri(-30, 30) + rnd(), y: ri(60, 70) + (rnd() < 0.5 ? 0 : rnd()), z: ri(-30, 30) + rnd() });
            for (const nm of names) { state[nm] = { pos: randPos(), water: rnd() < 0.1, alive: rnd() < 0.92, pack: genPack(ri(0, 20), items) }; bots[nm] = mkBot(nm); }
            const pool = new Pool(job);
            const joined = [];
            for (const nm of names) if (rnd() < 0.9) { pool.join(nm, bots[nm], null); joined.push(nm); }
            const snap = () => Object.fromEntries(names.map((nm) => [nm, { pos: state[nm].pos, water: state[nm].water, alive: state[nm].alive, pack: state[nm].pack.map(stackJson) }]));
            const init = { clock, names, joined, buildItems: [...job.t.items], gate: job.gate ? true : null, bots: snap() };
            const ops = [], reqs = [];
            const tk = () => { const k = `${ri(-30, 30)},${ri(58, 72)},${ri(-30, 30)}`, [x, y, z] = k.split(',').map(Number); return { k, kind: pick(['place', 'place', 'place', 'clear', 'fix']), x, y, z, needs: items.filter(() => rnd() < 0.25).map((it) => [it, ri(1, 40)]) }; };
            for (let i = 0; i < 12; i++) { const t = tk(); job.tasks.set(t.k, t); }
            init.tasks = [...job.tasks.values()].map(strip);
            const need = () => { const o = {}; for (const it of items.filter(() => rnd() < 0.35)) o[it] = ri(1, 120); return o; };
            for (let i = 0; i < 160; i++) {
                const r = rnd(), nm = pick(names), op = {};
                if (r < 0.1) { op.op = 'tick'; op.ms = pick([0, 100, 1000, 4999, 5000, 6000, 15001, 61000, 125000]); clock += op.ms; }
                else if (r < 0.16) { op.op = 'move'; op.name = nm; op.pos = randPos(); op.water = rnd() < 0.1; op.alive = rnd() < 0.92; Object.assign(state[nm], { pos: op.pos, water: op.water, alive: op.alive }); }
                else if (r < 0.2) { op.op = 'pack'; op.name = nm; state[nm].pack = genPack(ri(0, 20), items); op.pack = state[nm].pack.map(stackJson); }
                else if (r < 0.24) { op.op = 'task'; const t = tk(); job.tasks.set(t.k, t); op.task = strip(t); }
                else if (r < 0.27) { op.op = 'claim'; const ks = [...job.tasks.keys()]; op.k = pick(ks); op.name = rnd() < 0.2 ? null : nm; if (op.name) job.claims.set(op.k, op.name); else job.claims.delete(op.k); }
                else if (r < 0.29) { op.op = 'park'; op.k = pick([...job.tasks.keys()]); op.on = rnd() < 0.6; if (op.on) job.parked.set(op.k, 'x'); else job.parked.delete(op.k); }
                else if (r < 0.31) { op.op = 'nostance'; op.k = pick([...job.tasks.keys()]); op.at = rnd() < 0.3 ? null : clock - pick([0, 10000, 15000, 15001, 40000]); if (op.at === null) job.noStance.delete(op.k); else job.noStance.set(op.k, op.at); }
                else if (r < 0.34) { op.op = 'ok'; op.name = nm; op.at = clock - pick([0, 30000, 59999, 60000, 70000, 700000]); job.record(nm).ok.push(op.at); }
                else if (r < 0.36) { op.op = 'gate'; op.name = nm; op.on = rnd() < 0.5; if (job.gate) { if (op.on) job.gate.inside.add(nm); else job.gate.inside.delete(nm); } }
                else if (r < 0.43) { op.op = 'keeps'; op.name = nm; op.r = ent(pool.keeps(nm)); }
                else if (r < 0.5) { op.op = 'spare'; op.name = nm; op.it = pick(items); op.r = pool.spare(nm, op.it); }
                else if (r < 0.55) { op.op = 'canSpare'; op.name = nm; op.it = pick(items); op.r = pool.canSpare(nm, op.it); }
                else if (r < 0.6) { op.op = 'busy'; op.name = nm; const b = pool.busy(nm); op.r = b ? b.id : null; }
                else if (r < 0.7) { op.op = 'offers'; op.name = nm; op.need = ent(need()); op.r = pool.offers(nm, Object.fromEntries(op.need)).map((o) => ({ to: o.to, items: ent(o.items), amount: o.amount, dist: o.dist, score: o.score })); }
                else if (r < 0.79) { op.op = 'open'; op.from = nm; op.to = pick(names); op.items = ent(need()); const q = pool.open(op.from, op.to, Object.fromEntries(op.items)); reqs.push(q); op.r = q.id; }
                else if (r < 0.87 && reqs.length) {
                    op.op = 'close'; const q = pick(reqs); op.id = q.id; op.state = pick(['done', 'failed', 'failed']); op.why = pick(['', 'giver gone', 'did not meet']);
                    op.got = rnd() < 0.5 ? ent(need()) : []; op.declined = rnd() < 0.4 ? [['close', ri(1, 5)], ['no floor', ri(1, 3)]].filter(() => rnd() < 0.7) : null;
                    if (q.state === 'coming' || q.state === 'tossed') { q.got = Object.fromEntries(op.got); if (op.declined) q.declined = Object.fromEntries(op.declined); }
                    else op.skip = true;
                    pool.close(q, op.state, op.why);
                } else if (r < 0.9 && reqs.length) { op.op = 'toss'; const q = pick(reqs); op.id = q.id; if (q.state === 'coming') q.state = 'tossed'; else op.skip = true; }
                else if (r < 0.95) { op.op = 'forGiver'; op.name = nm; const q = pool.forGiver(nm); op.r = q ? q.id : null; }
                else if (r < 0.97) { op.op = 'leave'; op.name = nm; pool.leave(nm); }
                else if (r < 0.98) { op.op = 'join'; op.name = nm; pool.join(nm, bots[nm], null); }
                else { op.op = 'status'; op.r = strip(pool.status()); }
                op.log = logs.splice(0);
                ops.push(op);
            }
            out.pool.push({ init, ops, status: strip(pool.status()) });
        }
        Date.now = realNow;
    }

    // ---- 6. ItemWatch sequences
    {
        const { ItemWatch, DESPAWN_MS } = R('build/items');
        for (let n = 0; n < 120; n++) {
            let clock = 1.7e12 + ri(0, 1e9);
            const logs = [];
            const box = rnd() < 0.1 ? null : { x: ri(-20, 20), y: ri(50, 70), z: ri(-20, 20), sx: ri(4, 12), sy: ri(4, 12), sz: ri(4, 12) };
            const bitems = ['repeater', 'smooth_stone', 'glass', 'redstone', 'torch'].filter(() => rnd() < 0.6);
            const job = { t: box ? { box, items: new Set(bitems) } : { items: new Set(bitems) }, drops: [], log: (m) => logs.push(m) };
            const W = new ItemWatch(job, { now: () => clock });
            const names = ['Ba', 'Bb', 'Bc'];
            const ents = { Ba: new Map(), Bb: new Map(), Bc: new Map() };
            const bx = box || { x: 0, y: 64, z: 0, sx: 8, sy: 8, sz: 8 };
            const cell = () => ({ x: bx.x + ri(-2, bx.sx + 1), y: bx.y + ri(-2, bx.sy + 1), z: bx.z + ri(-2, bx.sz + 1) });
            const recent = [];
            const cellR = () => { if (!(recent.length && rnd() < 0.6)) return cell(); const c = { ...pick(recent) }; if (rnd() < 0.5) c[pick(['x', 'y', 'z'])] += pick([-1, 1]); return c; };
            const pos = () => { const c = rnd() < 0.05 ? { x: 500, y: 64, z: 500 } : rnd() < 0.5 && recent.length ? { ...pick(recent), y: pick(recent).y + ri(-1, 2) } : cell(); return { x: c.x + rnd(), y: c.y + rnd() * 0.5, z: c.z + rnd() }; };
            const mats = ['repeater', 'smooth_stone', 'glass', 'dirt', 'cobblestone', 'redstone'];
            const ops = [];
            let nextId = 100;
            const live = [];
            for (let i = 0; i < 220; i++) {
                const r = rnd(), nm = pick(names), op = {};
                if (r < 0.12) { op.op = 'tick'; op.ms = pick([10, 10, 50, 50, 300, 499, 501, 1400, 1600, 2400, 2600, 3100, 9000, 11000, 16000, DESPAWN_MS - 600, DESPAWN_MS, DESPAWN_MS + 5]); clock += op.ms; }
                else if (r < 0.2) { op.op = 'toss'; op.by = nm; op.pos = pos(); op.why = pick(['hand-over', 'drop']); W.tossed(op.by, op.pos, op.why); }
                else if (r < 0.28) { op.op = 'dig'; op.by = nm; op.c = cellR(); recent.push(op.c); if (recent.length > 6) recent.shift(); op.free = ri(0, 36); W.dug(op.by, op.c, op.free); }
                else if (r < 0.38) { op.op = 'block'; op.c = cellR(); recent.push(op.c); if (recent.length > 6) recent.shift(); op.old = pick([null, '', 'smooth_stone', 'repeater', 'air', 'cave_air', 'glass', 'water']); op.new = pick([null, 'air', 'cave_air', 'water', 'moving_piston', 'stone', 'repeater']); W.block(op.c, op.old, op.new); }
                else if (r < 0.42) { op.op = 'death'; op.by = nm; const c = cell(); op.d = { x: c.x, y: c.y, z: c.z, at: clock, by: nm }; job.drops.push({ ...op.d, n: 3, items: {} }); }
                else if (r < 0.58) {
                    op.op = 'spawn'; op.name = nm;
                    const id = live.length && rnd() < 0.35 ? pick(live) : nextId++; if (!live.includes(id)) live.push(id);
                    let e = ents[nm].get(id);
                    if (!e) { const p = pos(); e = { id, name: 'item', position: p, item: rnd() < 0.5 ? null : { name: pick(mats), count: rnd() < 0.1 ? 0 : ri(1, 64) } }; e.getDroppedItem = () => e.item; ents[nm].set(id, e); }
                    op.id = id; op.pos = e.position; op.item = e.item ? { ...e.item } : null;
                    W.spawn(nm, e);
                } else if (r < 0.66) {
                    op.op = 'meta'; op.name = nm; const ids = [...ents[nm].keys()]; if (!ids.length) { op.skip = true; ops.push(op); continue; }
                    op.id = pick(ids); const e = ents[nm].get(op.id); e.item = rnd() < 0.1 ? null : { name: pick(mats), count: rnd() < 0.1 ? 0 : ri(1, 64) }; op.pos = e.position; op.item = e.item ? { ...e.item } : null;
                } else if (r < 0.74) {
                    op.op = 'lost'; op.name = nm; const ids = [...ents[nm].keys()]; op.id = ids.length && rnd() < 0.9 ? pick(ids) : 99999; ents[nm].delete(op.id); W.lost(nm, op.id);
                } else if (r < 0.8) { op.op = 'collect'; op.id = live.length ? pick(live) : 1; op.who = pick([null, 'Ba', 'Bb', 'zombie', '']); op.crewSet = ['Ba', 'Bb']; const n2 = op.who; W.collect(op.id, n2 || '?', !!n2 && op.crewSet.includes(n2)); }
                else if (r < 0.88) { op.op = 'refresh'; W.refresh(); }
                else if (r < 0.92) { op.op = 'cause'; op.p = pos(); op.r = strip(W.cause(op.p)); }
                else { op.op = 'query'; const only = rnd() < 0.5 ? null : mats.filter(() => rnd() < 0.5); op.only = only; op.ground = ent(W.ground()); op.despawned = ent(W.despawned()); op.summary = ent(W.summary(only ? (it) => only.includes(it) : null)).map(([k, v]) => [k, { spawned: ent(v.spawned), crew: v.picked.crew, other: v.picked.other, despawned: v.despawned, early: v.early, ground: v.ground }]); }
                op.log = logs.splice(0);
                ops.push(op);
            }
            const recs = [...W.recs.values()].map((r) => ({ id: r.id, at: r.at, pos: r.pos, item: r.item, count: r.count, cause: r.cause, by: r.by ?? null, detail: r.detail ?? null, seers: [...r.seers], fate: r.fate, fateBy: r.fateBy ?? null }));
            out.items.push({ clock0: clock, box, items: bitems, ops, recs, logged: W.logged });
        }
    }

    // ---- 7. pauses sequences (a fresh module per sequence; process.hrtime and Date.now on fake clocks)
    {
        const realHr = process.hrtime.bigint, realNow = Date.now;
        for (let n = 0; n < 120; n++) {
            for (const k of Object.keys(require.cache)) if (/src\/build\/pauses\.js$/.test(k)) delete require.cache[k];
            const PZ = R('build/pauses');
            let us = BigInt(ri(1, 1e9)) * 1000n, date = 1.7e12 + ri(0, 1e9);
            process.hrtime.bigint = () => us * 1000n;
            Date.now = () => date;
            const bots = ['Pa', 'Pb', 'Pc'], fake = {}, stops = {};
            for (const b of bots) { const f = { entity: { position: { x: 0, y: 64, z: 0 } }, _client: { write() {} }, on() {}, removeListener() {} }; fake[b] = f; }
            const LABELS = ['wait: hand-over', 'server: click', 'cpu: plan', 'retry: no way', 'other: idle', 'walk', 'server: container (x)', 'wait: chest held by another bot', 'cpu: flood (the claim\'s reach)'];
            const res = [];
            const gen = (depth, store) => {
                const ops = [];
                for (let i = ri(depth ? 1 : 20, depth ? 5 : 60); i > 0; i--) {
                    const r = rnd(), bot = pick(bots);
                    if (r < 0.2) ops.push({ op: 'adv', us: pick([0, 1, 30, 39, 41, 120, 499, 501, 650, 2000, 9000, 130000]) * 1000 + ri(0, 999), ms: ri(0, 3000) });
                    else if (r < 0.32) ops.push({ op: 'packet', bot, name: pick(['block_place', 'use_item', 'window_click', 'use_entity', 'position', 'block_dig']), status: pick([0, 1, 2, 3, null]) });
                    else if (r < 0.4) ops.push({ op: 'tick', bot, pos: rnd() < 0.1 ? null : { x: pick([0, 0.01, 0.02, 0.5]), y: 64, z: pick([0, 0.02]) } });
                    else if (r < 0.52 && depth < 3) { const s = pick([...bots, 'ghost']); ops.push({ op: 'within', store: s, label: pick(LABELS), body: gen(depth + 1, s) }); }
                    else if (r < 0.58 && depth < 3) { const s = pick([...bots, 'ghost']); ops.push({ op: 'sync', store: s, label: pick(['claim', 'plan', 'flood']), body: gen(depth + 1, s) }); }
                    else if (r < 0.62) ops.push({ op: 'slice', store: pick([...bots, 'ghost']), label: 'slice', back: pick([10, 39, 41, 500]) * 1000 });
                    else if (r < 0.67) ops.push({ op: 'setSub', store: pick(bots), label: pick([null, '', 'other: claim', 'wait: idle']) });
                    else if (r < 0.71) ops.push({ op: 'failed', store: pick(bots), why: pick([null, '', 'no way to 12,-3,40', 'walk failed after -5 tries', 'x'.repeat(70) + '9']) });
                    else if (r < 0.76) ops.push({ op: 'open', bot: pick([...bots, 'nobody']) });
                    else if (r < 0.78 && !depth) ops.push({ op: pick(['attach', 'detach']), bot });
                    else if (r < 0.8 && !depth) ops.push({ op: 'table', since: pick([0, date + 5000]) });
                    else ops.push({ op: 'adv', us: ri(0, 900) * 1000, ms: ri(0, 900) });
                }
                return ops;
            };
            const run = (ops) => {
                for (const o of ops) {
                    if (o.op === 'adv') { us += BigInt(o.us); date += o.ms; }
                    else if (o.op === 'attach') { const s = PZ.attach(fake[o.bot], o.bot); if (!stops[o.bot]) stops[o.bot] = s; }
                    else if (o.op === 'detach') { if (stops[o.bot]) { stops[o.bot](); delete stops[o.bot]; } }
                    else if (o.op === 'packet') fake[o.bot]._client.write(o.name, o.status === null ? {} : { status: o.status });
                    else if (o.op === 'tick') { if (o.pos) fake[o.bot].entity = { position: o.pos }; else fake[o.bot].entity = null; fake[o.bot]._tick && fake[o.bot]._tick(); }
                    else if (o.op === 'within') PZ.run(o.store, () => PZ.within(o.label, () => run(o.body)));
                    else if (o.op === 'sync') PZ.run(o.store, () => PZ.sync(o.label, () => run(o.body)));
                    else if (o.op === 'slice') PZ.run(o.store, () => PZ.slice(o.label, PZ.now() - o.back / 1000));
                    else if (o.op === 'setSub') PZ.run(o.store, () => PZ.setSub(o.label));
                    else if (o.op === 'failed') PZ.run(o.store, () => PZ.failed(o.why));
                    else if (o.op === 'open') res.push(strip(PZ.open(o.bot)));
                    else if (o.op === 'table') res.push(strip(PZ.table({ since: o.since })));
                }
            };
            // the tick listener: attach registers it with bot.on; the fake keeps it to call
            for (const b of bots) fake[b].on = (ev, fn) => { if (ev === 'physicsTick') fake[b]._tick = fn; };
            for (const b of bots) fake[b].removeListener = () => { fake[b]._tick = null; };
            // pauses' write hook wraps _client.write (attach); a detached bot's write is the plain one again
            const ops = [{ op: 'attach', bot: 'Pa' }, { op: 'attach', bot: 'Pb' }, ...gen(0, null)];
            const us0 = us, date0 = date;
            run(ops);
            out.pauses.push({ us0: Number(us0), date0, ops, res, list: strip(PZ.list), table: strip(PZ.table({ since: 0 })) });
        }
        process.hrtime.bigint = realHr; Date.now = realNow;
    }

    fs.mkdirSync(OUT, { recursive: true });
    const file = path.join(OUT, 'build_supply.json.gz');
    fs.writeFileSync(file, zlib.gzipSync(Buffer.from(JSON.stringify(out))));
    console.log(`${file}: ${out.supply.length} packs, ${out.temps.length} tempFrom, ${out.room.length} room, ${out.near.length} near, ${out.pool.length} crews (${out.pool.reduce((a, c) => a + c.ops.length, 0)} ops), ${out.items.length} item sequences (${out.items.reduce((a, c) => a + c.ops.length, 0)} ops), ${out.pauses.length} pause sequences`);
})().catch((e) => { console.error(e); process.exit(1); });
