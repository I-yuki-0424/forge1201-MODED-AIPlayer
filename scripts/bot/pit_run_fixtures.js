'use strict';
// L3 parity fixtures of the pit's behaviour (rust/aipbot/src/work/jobs/pit_unit.rs, pit_lake.rs, pit_trees.rs; docs/proposed/bot-rust/pit-jobs.md): runUnit of
// src/work/jobs/pit.js (rows, sweep, expert, with the tree pass, the lake and floor fills, goToStation, stairDown, sweepDrops) driven by a FAKE env over a generated
// ground world, every env call logged with its arguments, its result and what it changed (world cells, pack, position, the clock, the temp view). The Rust test
// (rust/aipbot/tests/pit_runs.rs) replays the log: its own runUnit must ask for the same calls in the same order with the same arguments and end with the same
// result and plan state. The fake env's physics is random (seeded) but recorded, so the Rust side never re-implements it.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/pit_run_fixtures.js [--out ...] [--n 300]
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const N = Number(arg('--n', 300));
for (const k of ['PIT_LAKE', 'PIT_LAKE_MODE', 'PIT_FLOOR', 'PIT_FLOOR_FIRST', 'PIT_TREES', 'TEMP_BLOCK']) delete process.env[k];

// the fake clock: advances only inside env calls (after their first await), so the JS reads Date.now exactly where the Rust reads env.now()
let T = 1.7e12;
Date.now = () => T;
const R = (p) => require(path.join(__dirname, '..', '..', p));
const moves = R('src/work/bot/moves');
moves.cleanTemp = async (env) => env.__cleanTemp();
const pit = R('src/work/jobs/pit');

let seed = 0x0917a11e;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const strip = (v) => JSON.parse(JSON.stringify(v === undefined ? null : v));

const KINDS = ['air', 'solid', 'partial', 'water', 'liquid', 'danger', 'climb', 'unknown'];
const LETTER = 'aspwldcu';
const NAMES = [null];
const nameIdx = (n) => { let i = NAMES.indexOf(n); if (i < 0) { i = NAMES.length; NAMES.push(n); } return i; };
const SOLID_NAMES = ['stone', 'stone', 'stone', 'dirt', 'cobblestone', 'deepslate', 'granite', 'tuff'];
const TREES = ['oak_log', 'oak_leaves', 'birch_leaves', 'spruce_log', 'vine', 'bamboo'];

/** A ground world around the box: terrain, water pockets and lakes, trees, plants, bedrock; outside the grid: unknown. */
function groundWorld(box) {
    const x0 = box.x0 - 6, z0 = box.z0 - 6, y0 = box.bottom - 4, nx = box.x1 - box.x0 + 13, nz = box.z1 - box.z0 + 13, ny = box.top - box.bottom + 14;
    const k = new Array(nx * ny * nz).fill('a'), n = new Array(nx * ny * nz).fill(nameIdx('air'));
    const id = (x, y, z) => { const a = x - x0, b = y - y0, c = z - z0; return a < 0 || b < 0 || c < 0 || a >= nx || b >= ny || c >= nz ? -1 : (b * nz + c) * nx + a; };
    const set = (x, y, z, kind, name) => { const i = id(x, y, z); if (i >= 0) { k[i] = LETTER[KINDS.indexOf(kind)]; n[i] = nameIdx(name); } };
    const ground = box.top + ri(-2, 1), wet = rnd() < 0.45, lakeLvl = box.top - ri(0, 2), treesOn = rnd() < 0.5;
    for (let x = x0; x < x0 + nx; x++) for (let z = z0; z < z0 + nz; z++) {
        const h = ground + (rnd() < 0.3 ? ri(-1, 1) : 0);
        for (let y = y0; y <= h; y++) set(x, y, z, 'solid', y === y0 ? (rnd() < 0.5 ? 'bedrock' : 'stone') : y === h ? (rnd() < 0.7 ? 'grass_block' : 'dirt') : pick(SOLID_NAMES));
        if (rnd() < 0.15) set(x, h + 1, z, 'climb', pick(['short_grass', 'fern', 'glow_lichen']));
        if (wet && Math.hypot(x - (box.x0 + box.x1) / 2, z - (box.z0 + box.z1) / 2) < (box.x1 - box.x0) / 2 + 1) {
            for (let y = lakeLvl - ri(1, 3); y <= Math.min(h, lakeLvl); y++) if (rnd() < 0.85) set(x, y, z, 'water', 'water');
        }
        if (rnd() < 0.04) { const y = ri(box.bottom, box.top); set(x, y, z, 'water', 'water'); }
        if (rnd() < 0.02) set(x, ri(box.bottom, h), z, 'danger', 'lava');
        if (rnd() < 0.01) set(x, ri(box.bottom, h), z, 'solid', 'budding_amethyst');
        if (treesOn && rnd() < 0.06) {
            const t = pick(TREES), top = h + ri(2, 7);
            if (t === 'bamboo') { for (let y = h + 1; y <= top; y++) set(x, y, z, 'solid', 'bamboo'); }
            else for (let y = h + 1; y <= top; y++) set(x, y, z, t === 'vine' ? 'climb' : 'solid', y === top || t.endsWith('leaves') ? 'oak_leaves' : t);
            if (rnd() < 0.5) for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) set(x + dx, top, z + dz, 'solid', 'oak_leaves');
        }
    }
    const w = {
        kindAt: (x, y, z) => { const i = id(x, y, z); return i < 0 ? 'unknown' : KINDS[LETTER.indexOf(k[i])]; },
        nameAt: (x, y, z) => { const i = id(x, y, z); return i < 0 ? null : NAMES[n[i]]; },
        set,
        spec: () => ({ x0, y0, z0, nx, ny, nz, k: k.join(''), n: n.map((v) => String.fromCharCode(48 + v)).join('') }),
        groundAt: (x, z) => { for (let y = y0 + ny - 1; y >= y0; y--) { const kk = w.kindAt(x, y, z); if (kk === 'solid' || kk === 'partial') return y; } return y0; },
    };
    return w;
}

const STANDARD_ITEMS = ['cobblestone', 'dirt', 'raw_iron', 'coal', 'oak_log', 'gravel', 'flint'];

/** The fake env (module doc). */
function fakeEnv(w, box, start, opts) {
    const log = [], inv = new Map(opts.inv), temp = new Map(), reg = new Map(opts.reg.map((r) => [`${r.x},${r.y},${r.z}`, { kind: r.kind }]));
    let pos = { ...start }, cancelled = false, calls = 0;
    const cancel = { get cancelled() { return cancelled; } };
    const eyeD = (c) => Math.hypot(pos.x + 0.5 - (c.x + 0.5), pos.y + 1.62 - (c.y + 0.5), pos.z + 0.5 - (c.z + 0.5));
    const unbreak = (nm) => /^(bedrock|barrier)$/.test(String(nm || ''));
    const call = async (f, a, o, body) => {
        await null;
        const diff = [], invBefore = new Map(inv), pos0 = { ...pos }, tempBefore = [...temp.keys()].join('|');
        const set = (c, kind, name) => { w.set(c.x, c.y, c.z, kind, name); diff.push([c.x, c.y, c.z, kind, name]); };
        const dt = { exec: ri(200, 3500), run: ri(1000, 6000), nav: ri(2000, 20000), travel: ri(2000, 20000), lift: 1500, rejoin: 500, recover: ri(500, 2500) }[f.split(':')[0]] || 0;
        T += dt;
        let r;
        if (++calls > opts.maxCalls && !cancelled) cancelled = true;
        if (cancelled && !['pause', 'items', 'cleanTemp'].includes(f)) r = { ok: false, reason: 'cancelled' };
        else r = body(set);
        const invD = []; for (const [kk, v] of inv) if (invBefore.get(kk) !== v) invD.push([kk, v]); for (const [kk] of invBefore) if (!inv.has(kk)) invD.push([kk, 0]);
        const e = { f, a: strip(a), r: strip(r), t: T };
        if (o !== undefined) e.o = strip(o);
        if (diff.length) e.d = diff;
        if (invD.length) e.inv = invD;
        if (pos.x !== pos0.x || pos.y !== pos0.y || pos.z !== pos0.z) e.h = [pos.x, pos.y, pos.z];
        const tv = [...temp.keys()].join('|'); if (tv !== tempBefore) e.tv = [...temp.keys()];
        if (cancelled) e.cx = 1;
        log.push(e);
        return r;
    };
    const fail = (reason, detail) => (detail ? { ok: false, reason, detail } : { ok: false, reason });
    const execBody = (name, a) => (set) => {
        const roll = rnd();
        if (name === 'mine') {
            const c = a, kd = w.kindAt(c.x, c.y, c.z), nm = w.nameAt(c.x, c.y, c.z), d = eyeD(c);
            if (kd === 'air' || kd === 'unknown') return fail('invalid_target', { why: 'nothing to dig' });
            if (unbreak(nm)) return fail('invalid_target', { why: 'unbreakable' });
            if (d > (a.blind ? 5.0 : 4.6)) return roll < 0.5 ? fail('unreachable', { why: 'no standing cell within reach' }) : fail('precondition_failed', { unmet: [{ need: 'in_reach', have: Math.round(d * 100) / 100 }] });
            if (roll < 0.1) return fail(pick(['not_visible', 'stuck', 'target_lost', 'timeout', 'not_confirmed']), { why: 'flaky' });
            if (roll < 0.12) return fail('protected', { why: 'fixture' });
            if (roll < 0.13) return fail('precondition_failed', { unmet: [{ need: 'no_player_on_it' }] });
            if (roll < 0.133) return fail('died');
            const flows = ['water'].includes(w.kindAt(c.x + 1, c.y, c.z)) || w.kindAt(c.x, c.y + 1, c.z) === 'water';
            set(c, flows && rnd() < 0.5 ? 'water' : 'air', flows ? 'water' : 'air');
            if (a.collect !== false && !/leaves/.test(nm || '')) inv.set('cobblestone', (inv.get('cobblestone') || 0) + 1);
            return { ok: true, reason: null, detail: { dug: nm } };
        }
        if (name === 'place') {
            const c = a, d = eyeD(c);
            if ((inv.get(a.item) || 0) < 1) return fail('missing_item', { item: a.item });
            if (d > (a.blind ? 5.0 : 4.5)) return fail('unreachable', { why: 'too far' });
            if (roll < 0.15) return fail(pick(['unreachable', 'not_visible', 'stuck', 'precondition_failed']), { why: 'flaky' });
            set(c, 'solid', a.item); inv.set(a.item, inv.get(a.item) - 1);
            return { ok: true, reason: null, detail: { placed: a.item } };
        }
        if (name === 'move_to') {
            if (roll < 0.65) { pos = { x: a.x, y: a.y, z: a.z }; return { ok: true, reason: null }; }
            return fail(pick(['unreachable', 'stuck', 'timeout']), { why: 'no path', goal: 'there' });
        }
        if (name === 'tunnel') {
            if (roll < 0.7) { const dd = { north: [0, -1], east: [1, 0], south: [0, 1], west: [-1, 0] }[a.dir]; pos = { x: pos.x + dd[0], y: pos.y - 1, z: pos.z + dd[1] }; set(pos, 'air', 'air'); set({ x: pos.x, y: pos.y + 1, z: pos.z }, 'air', 'air'); return { ok: true, reason: null }; }
            return fail(pick(['invalid_target', 'unreachable', 'stuck']), { why: 'fluid behind' });
        }
        if (name === 'pickup') return roll < 0.8 ? { ok: true, reason: null } : fail('target_lost');
        return fail('invalid_args', { why: `fake env: ${name}` });
    };
    const env = {
        w, cancel, within: box,
        bot: { username: 'P1', game: { dimension: 'overworld' }, __temps: null },
        here: () => ({ ...pos }),
        have: (item) => inv.get(item) || 0,
        tempItem: (n = 1) => ((inv.get('pumpkin') || 0) >= n ? 'pumpkin' : null),
        temp: { get size() { return temp.size; }, has: (k) => temp.has(k), set: (k, v) => temp.set(k, v) },
        temps: { get: (dim, q) => reg.get(`${q.x},${q.y},${q.z}`) || null, list: () => [], remove: () => {} },
        others: () => opts.others.map((o) => ({ ...o })),
        profile: () => ({ voidBelow: !!opts.voidBelow, minY: -64 }),
        wrongDim: () => false,
        exec: (name, a, o) => call(`exec:${name}`, a, o === undefined ? {} : o, execBody(name, a)),
        run: (name, a) => call(`run:${name}`, a, undefined, (set) => {
            const roll = rnd();
            if (name === 'pillar') {
                const got = roll < 0.75 ? a.levels : Math.floor(a.levels * rnd());
                for (let i = 0; i < got; i++) set({ x: pos.x, y: pos.y + i, z: pos.z }, 'solid', 'pumpkin');
                pos = { x: pos.x, y: pos.y + got, z: pos.z };
                const last = got ? { x: pos.x, y: pos.y - 1, z: pos.z } : undefined;
                return got === a.levels ? { ok: true, reason: null, detail: { levels: got, last } } : { ok: false, reason: pick(['not_confirmed', 'missing_item']), detail: { levels: got, last, crowded: rnd() < 0.2 } };
            }
            if (name === 'descend') { const got = roll < 0.6 ? ri(1, Math.max(1, a.levels)) : 0; pos = { x: pos.x, y: pos.y - got, z: pos.z }; return got ? { ok: true, reason: null, detail: { levels: got } } : { ok: false, reason: 'invalid_target', detail: { levels: 0 } }; }
            if (name === 'harvest') { if (roll < 0.5) { inv.set('cobblestone', (inv.get('cobblestone') || 0) + 1); return { ok: true, reason: null, detail: { got: 1 } }; } return { ok: false, reason: 'missing_item', detail: {} }; }
            return fail('invalid_args');
        }),
        nav: (t, o) => call('nav', t, o, () => {
            const roll = rnd();
            if (roll < 0.03) return fail('died');
            if (roll < 0.55) { pos = { x: t.x + ((o.near || 0) > 0 ? ri(-1, 1) : 0), y: t.y, z: t.z }; return { ok: true, reason: null, detail: { nav: { planMs: ri(1, 900), moveMs: ri(100, 9000), waitMs: rnd() < 0.3 ? ri(1, 99) : 0 } } }; }
            return fail(pick(['unreachable', 'stuck', 'timeout']), { why: 'no route', nav: { planMs: ri(1, 900), planCpuMs: ri(1, 300) } });
        }),
        travel: (t, o) => call('travel', t, o, () => {
            if (rnd() < 0.5) { if (Number.isInteger(t.x) && Number.isInteger(t.z) && w.kindAt(t.x, box.top, t.z) !== 'unknown') pos = { x: t.x, y: (Number.isInteger(t.y) ? t.y : w.groundAt(t.x, t.z) + 1), z: t.z }; return { ok: true, legs: 1 }; }
            return fail('unreachable', { why: 'blocked' });
        }),
        lift: (c, o) => call('lift', c, o, () => { if (rnd() < 0.4) { pos = { x: c.x, y: c.y, z: c.z }; return { ok: true }; } return fail('refused', { why: 'no RCON' }); }),
        rejoin: (c) => call('rejoin', c, undefined, () => fail('refused', { why: 'no RCON' })),
        recover: (level, m) => call('recover', { level, reason: m && m.reason !== undefined ? m.reason : null }, undefined, () => undefined),
        pause: (ticks) => call('pause', { ticks }, undefined, () => { T += ticks * 50; return undefined; }),
        items: (near, r) => {
            // sync in the JS env: logged as a call with no time
            const list = Array.from({ length: ri(0, 3) }, (_, i) => ({ id: 100 + i, name: pick(STANDARD_ITEMS) }));
            const diff = undefined; void diff;
            log.push({ f: 'items', a: strip({ near, r }), r: list, t: T });
            return list;
        },
        __cleanTemp: () => call('cleanTemp', {}, undefined, () => { temp.clear(); return undefined; }),
    };
    env.bot.__temps = env.temps;
    if (opts.bridgeOn) {
        // sync reads in the JS env: logged as calls with no time
        env.gapOn = (S) => { const r = rnd() < 0.5 ? null : { edge: { x: pos.x + ri(-2, 2), z: pos.z + ri(-2, 2) }, atEdge: rnd() < 0.5 }; log.push({ f: 'gapOn', a: strip(S), r: strip(r), t: T }); return r; };
        env.launchCells = (S) => { const r = Array.from({ length: ri(0, 2) }, () => ({ x: pos.x + ri(-3, 3), y: pos.y + ri(0, 2), z: pos.z + ri(-3, 3) })); log.push({ f: 'launchCells', a: strip(S), r, t: T }); return r; };
        env.bridgeToward = (t, o) => call('bridge', t, o === undefined ? {} : o, () => { if (rnd() < 0.5) { if (Number.isInteger(t.y)) pos = { x: t.x, y: t.y, z: t.z }; return { ok: true, placed: ri(1, 6) }; } return fail(pick(['unreachable', 'missing_item']), { why: 'gap too wide' }); });
    }
    return { env, log, pos: () => pos };
}

const stateJson = (plan) => ({
    accepted: [...plan.accepted].map((k) => k.split(',').map(Number)),
    lakeFilled: [...(plan.lakeFilled || [])].map((k) => k.split(',').map(Number)),
    floorPending: [...(plan.floorPending || new Map()).keys()].map((k) => k.split(',').map(Number)),
    trees: [...(plan.trees || new Map())].map(([id, t]) => [id, { busy: !!t.busy, by: t.by || null, done: !!t.done, n: t.n || 0, error: t.error || null }]),
    treeFailed: [...(plan.treeFailed || [])].map((k) => k.split(',').map(Number)),
});

const runs = [];
(async () => {
    for (let n = 0; n < N; n++) {
        const method = pick(['rows', 'sweep', 'expert', 'expert']);
        const x0 = ri(-30, 30), z0 = ri(-30, 30), wdt = ri(3, method === 'expert' ? 16 : 9), dpt = ri(3, method === 'expert' ? 16 : 9), top = ri(55, 70), depth = ri(2, 4);
        const box = { x0, z0, x1: x0 + wdt - 1, z1: z0 + dpt - 1, top, bottom: top - depth + 1 };
        let plan;
        try { plan = pit.planPit(box, { method, road: method === 'rows' && rnd() < 0.5 }); } catch (_) { n--; continue; }
        plan.accepted = new Set(); plan.clearPlants = rnd() < 0.5;
        const w = groundWorld(box), spec0 = w.spec();
        const sx = box.x0 + ri(-2, wdt + 1), sz = box.z0 + ri(-2, dpt + 1), start = { x: sx, y: w.groundAt(sx, sz) + 1, z: sz };
        const where = rnd();
        if (where < 0.12) start.y += ri(4, 9);                  // high on a pillar
        else if (where < 0.22) start.y -= ri(4, 8);             // below the work (a cave)
        else if (where < 0.3) { start.x += 70; }                // far away (rejoin)
        const inv = [['cobblestone', ri(0, 6)], ['dirt', ri(0, 3)], ['pumpkin', ri(0, 20)]].filter((e) => e[1] > 0);
        const reg = Array.from({ length: ri(0, 3) }, () => ({ x: ri(box.x0, box.x1), y: ri(box.bottom, box.top + 1), z: ri(box.z0, box.z1), kind: pick(['lake', 'seal', 'pillar', 'rescue']) }));
        const others = rnd() < 0.3 ? [{ x: box.x0 + ri(0, wdt - 1) + 0.5, y: box.top + 1, z: box.z0 + ri(0, dpt - 1) + 0.5 }] : [];
        const bridgeOn = rnd() < 0.3, voidBelow = bridgeOn && rnd() < 0.5;
        const F = fakeEnv(w, box, start, { inv, reg, others, maxCalls: 1500, bridgeOn, voidBelow });
        const units = [];
        const t0 = T;
        for (let k = 0; k < ri(1, 3); k++) {
            const region = pick(plan.regions), u = ri(0, Math.min(region.layers * region.rows - 1, method === 'expert' ? 1 : 2 * region.rows));
            const from = F.log.length;
            let res, err = null;
            try { res = await pit.runUnit(plan, region, { unit: u }, F.env); } catch (e) { err = String(e && e.stack || e).slice(0, 400); }
            units.push({ region: region.id, u, log: F.log.slice(from), res: strip(res), err, state: stateJson(plan) });
        }
        runs.push({ bridgeOn, voidBelow, method, box, road: !!plan.road.cells.length, clearPlants: plan.clearPlants, world: spec0, start, inv, reg, others, t0, units });
    }
    fs.mkdirSync(OUT, { recursive: true });
    const file = path.join(OUT, 'pit_runs.json.gz');
    fs.writeFileSync(file, zlib.gzipSync(JSON.stringify({ names: NAMES, kinds: KINDS, letters: LETTER, model: JSON.parse(fs.readFileSync(R('src/experts/pit/policy').MODEL_FILE, 'utf8')), runs }), { level: 9 }));
    const calls = runs.reduce((a, r) => a + r.units.reduce((b, u) => b + u.log.length, 0), 0), errs = runs.reduce((a, r) => a + r.units.filter((u) => u.err).length, 0);
    console.log(`${file}: ${runs.length} runs, ${runs.reduce((a, r) => a + r.units.length, 0)} units, ${calls} env calls, ${errs} JS errors`);
})();
