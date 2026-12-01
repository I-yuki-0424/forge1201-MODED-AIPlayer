'use strict';
// L3 parity fixtures of rust/aipbot/src/work/bot (TASK-20261201-087 stage 3, docs/proposed/bot-rust/work-bot.md): the pure parts of src/work/bot run over
// generated inputs, their outputs written as gzip JSON that rust/aipbot/tests/work_bot_l3.rs reads and compares exactly.
//
//   docker run --rm --network none -e TEMP_BLOCK=pumpkin -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/work_bot_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// Cases (seeded, so the file is the same on every run): abyss.js below / plan / standCells, bridge.js planToward / gapOn / launchCells, moves.js descendStep /
// pickUsable, force.js isHigh / isAbyss / Force.decide, escape.js pick, problems.js headingOf / common, janitor.js plan (with and without a depot and sites) and
// the spots, script.js validate. TEMP_BLOCK must be `pumpkin` (the corpus' harness value): tempblocks.js reads it at load.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
if (process.env.TEMP_BLOCK !== 'pumpkin') throw new Error('run with TEMP_BLOCK=pumpkin');
const B = (p) => require(path.join(__dirname, '..', '..', 'src/work/bot', p));
const abyss = B('abyss'), bridge = B('bridge'), moves = B('moves'), force = B('force'), escape = B('escape'), problems = B('problems'), janitor = B('janitor'), script = B('script');
const { Sites } = B('sites');

// mulberry32
let seed = 0x0870c0de;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];

// A world of kinds: a box of cells, each a kind; outside: unknown. Written as {x0, y0, z0, nx, ny, nz, k: "string of kind letters"}.
const KINDS = ['air', 'solid', 'partial', 'water', 'liquid', 'danger', 'climb', 'unknown'];
const LETTER = 'aspwldcu';
function world(nx, ny, nz, weights) {
    const x0 = ri(-40, 40), y0 = ri(-10, 80), z0 = ri(-40, 40), cells = [];
    const tot = weights.reduce((a, b) => a + b, 0);
    for (let i = 0; i < nx * ny * nz; i++) { let r = rnd() * tot, k = 0; while (r >= weights[k]) { r -= weights[k]; k++; } cells.push(LETTER[k]); }
    const k = cells.join('');
    const kindAt = (x, y, z) => { const a = x - x0, b = y - y0, c = z - z0; if (a < 0 || b < 0 || c < 0 || a >= nx || b >= ny || c >= nz) return 'unknown'; return KINDS[LETTER.indexOf(k[(b * nz + c) * nx + a])]; };
    return { spec: { x0, y0, z0, nx, ny, nz, k }, w: { kindAt }, cell: () => ({ x: x0 + ri(0, nx - 1), y: y0 + ri(0, ny - 1), z: z0 + ri(0, nz - 1) }) };
}
const strip = (v) => JSON.parse(JSON.stringify(v === undefined ? null : v));

const out = { worlds: [], descend: [], pick_usable: [], force: [], escape: [], problems: [], janitor: [], validate: [] };

// ---- worlds: abyss / bridge planning, force, descendStep, the janitor's spots
for (let n = 0; n < 120; n++) {
    const voidy = n % 3 === 0;
    const W = world(ri(6, 14), ri(6, 12), ri(6, 14), voidy ? [12, 5, 1, 1, 0.3, 0.3, 0.3, 0.2] : [8, 8, 1, 1, 0.5, 0.5, 0.5, 0.3]);
    const w = W.w, minY = W.spec.y0 - ri(0, 2), cases = [];
    for (let i = 0; i < 25; i++) {
        const a = W.cell(), b = W.cell(), c = W.cell(), maxLen = ri(1, 12), maxLenT = ri(1, 12), toY = i % 4 === 0 ? b.y : null;
        cases.push({
            a, b, c, minY, maxLen, maxLenT, toY,
            below: abyss.below(w, a.x, a.y, a.z, minY),
            plan: strip(abyss.plan(w, a, { x: b.x, z: b.z, ...(toY !== null ? { y: toY } : {}) }, { maxLen })),
            stand: strip(abyss.standCells(w, c, a)),
            toward: strip(bridge.planToward(w, a, { x: b.x, z: b.z }, { maxLen: maxLenT })),
            gap: strip(bridge.gapOn(w, a, { x: b.x, z: b.z }, minY)),
            launch: i % 5 === 0 ? strip(bridge.launchCells(w, a, { x: b.x, z: b.z }, minY, { radius: 4, n: 3 })) : null,
            high: force.isHigh(w.kindAt, a, 2, 12), abyss: force.isAbyss(w.kindAt, a, 12),
            descend: strip(moves.descendStep(w.kindAt, a)),
            shulker: strip(janitor.shulkerSpot(w, a)), free: strip(janitor.freeSpots(w, a)).map(({ x, y, z }) => ({ x, y, z })), attach: i % 5 === 0 ? strip(janitor.attachSpots(w, a)).map(({ x, y, z }) => ({ x, y, z })) : null,
        });
    }
    out.worlds.push({ world: W.spec, cases });
}

// ---- pickUsable
const TOOLS = ['wooden_pickaxe', 'stone_pickaxe', 'iron_pickaxe', 'golden_pickaxe', 'diamond_pickaxe', 'netherite_pickaxe', 'iron_axe', 'diamond_shovel', 'stone_sword', 'iron_hoe', 'stick'];
const MAXD = { wooden: 59, stone: 131, iron: 250, golden: 32, diamond: 1561, netherite: 2031 };
for (let n = 0; n < 300; n++) {
    const items = [];
    for (let i = ri(0, 8); i > 0; i--) { const name = pick(TOOLS), md = MAXD[name.split('_')[0]] || 0; items.push({ slot: ri(0, 26), name, maxDurability: md || undefined, durabilityUsed: md ? ri(0, md) : 0 }); }
    const cls = pick(['pickaxe', 'axe', 'shovel', 'sword', 'hoe']), r = moves.pickUsable(items, cls);
    out.pick_usable.push({ items: strip(items), cls, pick: r.pick ? { slot: r.pick.slot, name: r.pick.name, durabilityUsed: r.pick.durabilityUsed } : null, worn: r.worn });
}

// ---- force
for (let n = 0; n < 60; n++) {
    let now = 1000;
    const f = new force.Force({ now: () => now }), steps = [];
    for (let i = 0; i < 30; i++) {
        now += ri(500, 20000);
        const name = pick(['a', 'b']), op = rnd();
        if (op < 0.35) { const ok = rnd() < 0.3, reason = ok ? null : pick(['stuck', 'timeout', 'cancelled', 'missing_item', 'died', 'unreachable']); f.unit(name, ok, reason, now); steps.push({ op: 'unit', name, ok, reason, now }); }
        else if (op < 0.45) { const action = pick(['fall', 'kill']); f.did(name, action, now); steps.push({ op: 'did', name, action, now }); }
        else { const v = { working: rnd() < 0.9, act: pick(['unit', 'idle', 'line', null]), sub: pick([null, 'chest', 'walk']), stillMs: ri(0, 90000), busyMs: rnd() < 0.5 ? undefined : ri(0, 40000), high: rnd() < 0.6, now }; const r = f.decide(name, v); steps.push({ op: 'decide', name, v: strip(v), r: strip(r) }); }
    }
    out.force.push(steps);
}

// ---- escape.pick
for (let n = 0; n < 40; n++) {
    const h = new Map(), steps = []; let now = 5000;
    for (let i = 0; i < 80; i++) {
        now += ri(0, 30000);
        const level = ri(1, 7), failure = rnd() < 0.1 ? null : { reason: pick(['stuck', 'timeout', 'unreachable', 'not_visible']) }, pos = { x: ri(-6, 6), y: ri(60, 66), z: ri(-6, 6) };
        const r = escape.pick(h, level, failure, pos, now);
        steps.push({ level, reason: failure && failure.reason, pos, now, fix: r.fix, n: r.n, size: h.size });
    }
    out.escape.push(steps);
}

// ---- problems
for (let n = 0; n < 30; n++) {
    const p = new problems.Problems({ now: () => 7 });
    for (let i = ri(2, 40); i > 0; i--) p.record({ bot: pick(['a', 'b']), kind: pick(['unit', 'walk']), reason: pick(['stuck', 'timeout', null]), stage: pick([undefined, 'approach']) }, { cell: [ri(-40, 40), ri(60, 63), ri(-40, 40)], heading: problems.headingOf(rnd() * 7 - 3.5), below: pick(['stone', 'dirt']) });
    const k = ri(1, 8);
    out.problems.push({ list: strip(p.list), n: k, common: strip(p.common(k)) });
}
const yaws = []; for (let i = 0; i < 200; i++) { const y = rnd() * 14 - 7; yaws.push({ yaw: y, h: problems.headingOf(y) }); }
out.headings = yaws;

// ---- janitor.plan
const NAMES = ['cobblestone', 'dirt', 'cobbled_deepslate', 'gravel', 'raw_iron', 'coal', 'diamond', 'ender_pearl', 'pumpkin', 'stick', 'oak_planks', 'cooked_beef', 'iron_pickaxe', 'flint', 'andesite', 'redstone', 'sand', 'torch', 'shulker_box', 'rotten_flesh'];
for (let n = 0; n < 400; n++) {
    const items = [];
    for (let i = ri(0, 14); i > 0; i--) { const name = pick(NAMES); items.push({ name, count: ri(1, name === 'iron_pickaxe' || name === 'shulker_box' ? 1 : 64) }); }
    const slotsFree = ri(0, 30), worn = rnd() < 0.2 ? [{ name: 'iron_pickaxe', damage: ri(240, 249), left: 3, keep: rnd() < 0.5 }] : [];
    const sites = rnd() < 0.5 ? null : new Sites();
    const siteList = [];
    if (sites) for (const [k, purpose] of [['ore', 'ore'], ['trash', 'trash'], ['any', 'any'], ['tools', 'tools']]) if (rnd() < 0.7) { const s = { name: `ci-${k}`, x: ri(-20, 20), y: 64, z: ri(-20, 20), purpose }; try { sites.add(s); siteList.push(s); } catch (_) { /* a clash */ } }
    const over = {};
    if (rnd() < 0.3) over.depot = { kind: 'chest', x: 1, y: 64, z: 2 };
    if (rnd() < 0.3) { over.storeMin = ri(1, 30); }
    if (rnd() < 0.3) { over.freeTarget = 36; over.freeLow = 36; }
    if (rnd() < 0.2) over.discardWorn = false;
    const policy = janitor.pitPolicy({ ...over, ...(sites ? { sites: () => sites } : {}) });
    out.janitor.push({ items, slotsFree, worn, sites: siteList, hasSites: !!sites, over, ops: strip(janitor.plan(items, slotsFree, policy, worn)) });
}

// ---- script.validate
const STEPS = [
    { take_tool: { class: 'pickaxe', from: 'tools' } }, { take: { item: 'torch', count: 16, from: 'free' } }, { return: 'ok' }, { return: 'maybe' }, { put_away: true }, { put_away: false },
    { cmd: 'craft', args: { item: 'stick', count: 4 } }, { cmd: 'fly' }, { cmd: 'pillar', args: { levels: 2 } }, { cmd: 'mine', args: [] }, { cmd: 'mine', at: 'Bad' }, { log: 'hello' },
    { if: { has: 'coal' }, then: [{ return: 'ok' }] }, { if: { tool: 'spoon' } }, { if: { has: { item: 'coal', min: 3 } } }, { if: { has: { item: 'coal', min: -1 } } },
    { if: { all: [{ tool: 'axe' }, { not: { site: 'ore' } }] }, else: [{ log: 'x' }] }, { if: { any: [] } }, { if: { free_slots: 37 } }, { if: { usable: { class: 'pickaxe', min: 3 } } },
    { if: { planks: 0 } }, { if: { in_pit: true } }, { if: { in_pit: 1 } }, { gather: { target: 'oak_log', count: 4 } }, { gather: { target: 'oak_log', radius: 2 } },
    { make_planks: 4 }, { make_planks: 17 }, { station: 'furnace' }, { station: 'anvil' }, {}, { foo: 1 }, { take: { item: 'Torch', from: 'free' } }, { take_tool: { class: 'axe', from: 'TOOLS' } },
    { take_tool: { class: 'axe', from: 'tools', until: 7 } }, { leave_pit: true }, { go_back: true }, { release_station: true }, 'step', null, { if: { has: 'coal', extra: 1 } },
];
for (let n = 0; n < 400; n++) {
    const steps = [];
    for (let i = ri(0, 5); i > 0; i--) steps.push(JSON.parse(JSON.stringify(pick(STEPS))));
    const sc = { name: pick(['ci-supply', 'Bad', 'x', '', 'replace-tool']), steps: rnd() < 0.05 ? 'nope' : steps };
    let r;
    try { r = { ok: strip(script.validate(sc)) }; } catch (e) { r = { err: String(e.message) }; }
    out.validate.push({ script: sc, r });
}

fs.mkdirSync(OUT, { recursive: true });
const file = path.join(OUT, 'work_bot_l3.json.gz');
fs.writeFileSync(file, zlib.gzipSync(Buffer.from(JSON.stringify(out))));
console.log(`${file}: ${out.worlds.length} worlds, ${out.janitor.length} janitor plans, ${out.validate.length} scripts`);
