'use strict';
// Parity fixtures of rust/aipbot/src/data (TASK-20261201-087): what the JS truth the bot runs on today (prismarine-registry, prismarine-block, the table contributors
// of src/core) says, written as gzip files the Rust tests (rust/aipbot/tests/data_*.rs) read with the crate's own gunzip and compare field by field, floats bit-equal.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/data_fixtures.js [--out rust/aipbot/tests/fixtures] [--version 1.21.1]
//
// Files (JSON with numbers written exactly: "-0" for a negative zero, the strings "inf", "-inf", "nan" for non-finite values):
//   data_tables.json.gz  every table of the registry (blocks without shapes, items, entities, enchantments, foods, effects, biomes, attributes, materials, recipes)
//   data_states.json.gz  every block state id: prismarine-block's Block.fromStateId(s, 0): name, properties, hardness, diggable, harvestTools, material, transparent, boundingBox, shapes
//   data_dig.json.gz     prismarine-block's digTime over a grid of blocks x tools x flags x enchantments/effects
//   data_destroy.json.gz src/native/dig.js destroyJs (the game-accurate f32 variant) over a grid, for the aipcore::dig path through the native table
//   data_rows.bin.gz     src/core/table.js rows(registry) with every contributor registered: u32 n, u32 boxes, ints (4 u32 per state), nums (8 f64), boxes (6 f64)
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const VERSION = arg('--version', '1.21.1');
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');

function num(v) {
    if (Number.isNaN(v)) return '"nan"';
    if (v === Infinity) return '"inf"';
    if (v === -Infinity) return '"-inf"';
    return Object.is(v, -0) ? '-0' : String(v);
}
function ser(v) {
    if (v === null) return 'null';
    if (typeof v === 'number') return num(v);
    if (typeof v === 'boolean') return v ? 'true' : 'false';
    if (typeof v === 'string') return JSON.stringify(v);
    if (Array.isArray(v)) return `[${v.map((x) => (x === undefined ? 'null' : ser(x))).join(',')}]`;
    if (typeof v === 'object') return `{${Object.keys(v).filter((k) => v[k] !== undefined).map((k) => `${JSON.stringify(k)}:${ser(v[k])}`).join(',')}}`;
    throw new Error(`cannot serialise ${typeof v}`);
}
const written = [];
function write(name, buf) {
    fs.mkdirSync(OUT, { recursive: true });
    const z = zlib.gzipSync(buf, { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), z);
    written.push(`${name} ${buf.length} -> ${z.length}`);
}

// ---- the tables, before prismarine-block adds `shapes` to the blocks
const registry = require('prismarine-registry')(VERSION);
{
    const blocks = registry.blocksArray.map((b) => { const o = { ...b }; delete o.shapes; delete o.stateShapes; return o; });
    const t = {
        blocks, items: registry.itemsArray, entities: registry.entitiesArray, enchantments: registry.enchantmentsArray, foods: registry.foodsArray,
        effects: registry.effectsArray, biomes: registry.biomesArray, attributes: registry.attributesArray, materials: registry.materials, recipes: registry.recipes,
        // the lookups the Registry offers by name must agree with prismarine's maps
        byName: {
            blocks: Object.fromEntries(Object.entries(registry.blocksByName).map(([k, v]) => [k, v.id])),
            items: Object.fromEntries(Object.entries(registry.itemsByName).map(([k, v]) => [k, v.id])),
            entities: Object.fromEntries(Object.entries(registry.entitiesByName).map(([k, v]) => [k, v.id])),
            effects: Object.fromEntries(Object.entries(registry.effectsByName).map(([k, v]) => [k, v.id])),
            enchantments: Object.fromEntries(Object.entries(registry.enchantmentsByName).map(([k, v]) => [k, v.id])),
            attributes: Object.fromEntries(Object.entries(registry.attributesByName).map(([k, v]) => [k, v.resource])),
        },
    };
    write('data_tables.json.gz', Buffer.from(ser(t)));
}

const Block = require('prismarine-block')(registry);
const maxState = registry.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId), 0);

// ---- every state
{
    const rows = [];
    for (let s = 0; s <= maxState + 4; s++) {
        const b = Block.fromStateId(s, 0);
        if (!b.name) { rows.push([s]); continue; }
        const props = b.getProperties();
        rows.push([s, b.name, Object.keys(props).map((k) => [k, props[k]]), b.hardness, b.diggable, b.harvestTools === undefined ? null : Object.keys(b.harvestTools).filter((k) => b.harvestTools[k]).map(Number),
            b.material, b.transparent, b.boundingBox, b.shapes === undefined ? null : b.shapes, b.type, b.metadata]);
    }
    write('data_states.json.gz', Buffer.from(ser({ maxState, rows })));
}

// ---- digTime grid
const item = (n) => { const i = registry.itemsByName[n]; if (!i) throw new Error(`item ${n}`); return i.id; };
const TOOLS = [null, 0, item('stick'), item('wooden_pickaxe'), item('stone_pickaxe'), item('iron_pickaxe'), item('golden_pickaxe'), item('diamond_pickaxe'), item('netherite_pickaxe'),
    item('wooden_axe'), item('iron_axe'), item('diamond_shovel'), item('golden_hoe'), item('iron_sword'), item('shears'), item('wooden_shovel')];
const eid = (n) => registry.effectsByName[n].id;
const ench = (n, l) => ({ name: n, lvl: l });
const MODS = [
    [[], []], [[ench('efficiency', 1)], []], [[ench('efficiency', 5)], []], [[ench('minecraft:efficiency', 3)], []], [[ench('aqua_affinity', 1), ench('efficiency', 2)], []],
    [[], [[eid('Haste'), 0]]], [[], [[eid('Haste'), 1]]], [[], [[eid('ConduitPower'), 0]]], [[], [[eid('Haste'), 1], [eid('ConduitPower'), 2]]],
    [[], [[eid('MiningFatigue'), 0]]], [[], [[eid('MiningFatigue'), 1]]], [[], [[eid('MiningFatigue'), 2]]], [[], [[eid('MiningFatigue'), 4]]],
    [[ench('efficiency', 4), ench('aqua_affinity', 1)], [[eid('Haste'), 1], [eid('MiningFatigue'), 1]]],
];
const FLAGS = [[false, false, false], [false, true, false], [false, false, true], [false, true, true], [true, false, false]];   // creative, inWater, notOnGround
{
    const cases = [];
    const caseAll = [], caseReps = [];
    for (let f = 0; f < FLAGS.length; f++) caseAll.push(cases.push([...FLAGS[f], ...MODS[0]]) - 1);
    for (const f of FLAGS) for (const m of MODS) caseReps.push(cases.push([...f, ...m]) - 1);
    const blocks = registry.blocksArray;
    const sig = (b) => `${b.material}|${b.hardness}|${b.harvestTools ? Object.keys(b.harvestTools).sort((p, q) => p - q).join(',') : '*'}`;
    const seen = new Set(), reps = new Set();
    for (const b of blocks) { if (!seen.has(sig(b))) { seen.add(sig(b)); reps.add(b.name); } }
    const out = [];
    for (const b of blocks) {
        const bl = Block.fromStateId(b.defaultState, 0);
        const use = reps.has(b.name) ? caseReps : caseAll;
        for (const t of TOOLS) {
            const vals = use.map((ci) => { const c = cases[ci]; return bl.digTime(t === null ? undefined : t, c[0], c[1], c[2], c[3].map((e) => ({ ...e })), Object.fromEntries(c[4].map(([id, amp]) => [id, { amplifier: amp }]))); });
            out.push([b.name, t, use === caseReps ? 1 : 0, vals]);
        }
    }
    write('data_dig.json.gz', Buffer.from(ser({ cases, reps: [...reps], tools: TOOLS, rows: out })));
}

// ---- the table rows of JS with every contributor, and destroyJs through the native table
const T = require(path.join(ROOT, 'src/core/table'));
require(path.join(ROOT, 'src/core/dig'));
require(path.join(ROOT, 'src/native/physics/core'));
require(path.join(ROOT, 'src/nav/rust'));
T.contribute(require(path.join(ROOT, 'src/skills/world')).coreBits);
T.contribute(require(path.join(ROOT, 'src/core/kinds')).contributor);
T.contribute(require(path.join(ROOT, 'src/build/move')).crewFlags);
{
    const r = T.rows(registry, Block);
    const head = Buffer.alloc(8); head.writeUInt32LE(r.n, 0); head.writeUInt32LE(r.boxes.length / 6, 4);
    const u = (a) => Buffer.from(a.buffer, a.byteOffset, a.byteLength);
    write('data_rows.bin.gz', Buffer.concat([head, u(r.ints), u(r.nums), u(r.boxes)]));
}
{
    const { destroyJs } = require(path.join(ROOT, 'src/native/dig.js'));
    const blocks = registry.blocksArray;
    const sig = (b) => `${b.material}|${b.hardness}|${b.harvestTools ? Object.keys(b.harvestTools).sort((p, q) => p - q).join(',') : '*'}`;
    const seen = new Set(), reps = [];
    for (const b of blocks) { if (!seen.has(sig(b))) { seen.add(sig(b)); reps.push(b); } }
    const tools = [null, item('wooden_pickaxe'), item('iron_pickaxe'), item('diamond_axe'), item('netherite_shovel'), item('golden_hoe'), item('shears'), item('stick')];
    // [eff, haste, fatigue, scale|null, submerged|null, eyeInWater, aqua, onGround]
    const Q = [];
    for (const eff of [0, 3]) for (const haste of [0, 2]) for (const fat of [0, 1, 3]) for (const scale of [null, 0.5]) for (const [eye, sub, aqua] of [[false, null, false], [true, null, false], [true, null, true], [true, 0.2, false]]) for (const g of [true, false]) Q.push([eff, haste, fat, scale, sub, eye, aqua, g]);
    const attr = registry.attributesByName;
    const rows = [];
    for (const b of reps) {
        const bl = Block.fromStateId(b.defaultState, 0);
        for (const t of tools) {
            const vals = [];
            for (const [eff, haste, fat, scale, sub, eye, aqua, g] of Q) {
                const effects = {};
                if (haste) effects[eid('Haste')] = { amplifier: haste - 1 };
                if (fat) effects[eid('MiningFatigue')] = { amplifier: fat - 1 };
                const attributes = {};
                if (scale !== null) attributes[attr.playerBlockBreakSpeed.resource] = { value: scale, modifiers: [] };
                if (sub !== null) attributes[attr.playerSubmergedMiningSpeed.resource] = { value: sub, modifiers: [] };
                const held = t === null ? null : { type: t, enchants: eff ? [{ name: 'efficiency', lvl: eff }] : [] };
                const helmet = aqua ? { enchants: [{ name: 'aqua_affinity', lvl: 1 }] } : null;
                const r = destroyJs(registry, bl, { held, helmet, effects, attributes, onGround: g, eyeInWater: eye });
                vals.push([r.progress, r.ticks, r.correctTool, r.speed]);
            }
            rows.push([bl.stateId, t, vals]);
        }
    }
    write('data_destroy.json.gz', Buffer.from(ser({ q: Q, rows })));
}
console.log(written.join('\n'));
