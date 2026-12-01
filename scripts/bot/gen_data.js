'use strict';
// Generator of the vanilla tables of rust/aipbot/src/data/gen/*.bin (TASK-20261201-087, docs/proposed/bot-rust/data.md).
// Reads node_modules/minecraft-data for pc 1.21.1 (dataPaths.json says which version folder holds each file) and writes compact little-endian binaries
// that the Rust crate embeds with include_bytes!. Deterministic: the same minecraft-data gives the same bytes (gen/STAMP holds the sha256 of each file).
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/gen_data.js [--version 1.21.1] [--out rust/aipbot/src/data/gen]
//
// Layout of every file: u32 magic, strings (u32 count, then u16 length + utf-8 bytes each), then the body. A string in the body is a u16 index into the table.
// Block collision shapes follow prismarine-block's rule (`shapes` of a block name: one shape id, or one per state with shape 0 as the default of a missing state),
// resolved here to one shape id per state, shapes de-duplicated by content, box coordinates as u8 indices into a pool of the distinct doubles.
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const VERSION = arg('--version', '1.21.1');
const OUT = path.resolve(arg('--out', 'rust/aipbot/src/data/gen'));
const mdRoot = path.join(path.dirname(require.resolve('minecraft-data')), 'minecraft-data', 'data');
const mdVersion = JSON.parse(fs.readFileSync(path.join(path.dirname(require.resolve('minecraft-data')), 'package.json'), 'utf8')).version;
const paths = JSON.parse(fs.readFileSync(path.join(mdRoot, 'dataPaths.json'), 'utf8')).pc[VERSION];
if (!paths) throw new Error(`no pc ${VERSION} in dataPaths.json`);
const load = (name) => JSON.parse(fs.readFileSync(path.join(mdRoot, paths[name], `${name}.json`), 'utf8'));

class W {
    constructor(magic) { this.b = []; this.strs = []; this.idx = new Map(); this.magic = magic; }
    u8(v) { if (!(Number.isInteger(v) && v >= 0 && v < 256)) throw new Error(`u8 ${v}`); this.b.push(Buffer.from([v])); }
    u16(v) { if (!(Number.isInteger(v) && v >= 0 && v < 65536)) throw new Error(`u16 ${v}`); const x = Buffer.alloc(2); x.writeUInt16LE(v); this.b.push(x); }
    u32(v) { if (!(Number.isInteger(v) && v >= 0 && v < 2 ** 32)) throw new Error(`u32 ${v}`); const x = Buffer.alloc(4); x.writeUInt32LE(v); this.b.push(x); }
    i32(v) { if (!Number.isInteger(v) || v < -(2 ** 31) || v >= 2 ** 31) throw new Error(`i32 ${v}`); const x = Buffer.alloc(4); x.writeInt32LE(v); this.b.push(x); }
    f64(v) { if (typeof v !== 'number') throw new Error(`f64 ${v}`); const x = Buffer.alloc(8); x.writeDoubleLE(v); this.b.push(x); }
    bool(v) { if (typeof v !== 'boolean') throw new Error(`bool ${v}`); this.u8(v ? 1 : 0); }
    s(v) {
        if (typeof v !== 'string') throw new Error(`string ${v}`);
        let i = this.idx.get(v);
        if (i === undefined) { i = this.strs.length; this.strs.push(v); this.idx.set(v, i); }
        this.u16(i);
    }
    /** An optional list of strings: u8 0, or u8 1 + u16 count + strings. */
    optStrs(v) { if (v === undefined) { this.u8(0); return; } this.u8(1); this.strs16(v); }
    strs16(v) { this.u16(v.length); for (const x of v) this.s(x); }
    finish() {
        const head = [];
        const m = Buffer.alloc(4); m.write(this.magic, 'latin1'); head.push(m);
        const c = Buffer.alloc(4); c.writeUInt32LE(this.strs.length); head.push(c);
        for (const x of this.strs) { const t = Buffer.from(x, 'utf8'); const l = Buffer.alloc(2); l.writeUInt16LE(t.length); head.push(l, t); }
        return Buffer.concat([...head, ...this.b]);
    }
}

const files = {};

// ---- blocks, states, shapes
{
    const blocks = load('blocks');
    const cs = load('blockCollisionShapes');
    const w = new W('AIPB');
    // shapes by content
    const shapeIds = new Map(), shapes = [];
    const shapeOf = (boxes) => {
        if (boxes === undefined) return 0xffff;
        const k = JSON.stringify(boxes);
        let i = shapeIds.get(k);
        if (i === undefined) { i = shapes.length; shapes.push(boxes); shapeIds.set(k, i); }
        return i;
    };
    const stateShape = [];
    blocks.forEach((b, i) => {
        if (b.id !== i) throw new Error(`block ids are not dense at ${i}`);
        if (b.maxStateId - b.minStateId + 1 !== (b.states || []).reduce((n, p) => n * p.num_values, 1)) throw new Error(`state count of ${b.name}`);
        const sid = cs.blocks[b.name];
        const n = b.maxStateId - b.minStateId + 1;
        for (let k = 0; k < n; k++) {
            let boxes;
            if (Array.isArray(sid)) {
                // prismarine-block: stateShapes[metadata], else shape 0 of the list (`missingStateShape`)
                const one = sid[k] !== undefined ? cs.shapes[sid[k]] : undefined;
                boxes = one !== undefined ? one : cs.shapes[sid[0]];
            } else boxes = cs.shapes[sid];
            const st = b.minStateId + k;
            if (stateShape[st] !== undefined) throw new Error(`state ${st} twice`);
            stateShape[st] = shapeOf(boxes);
        }
    });
    for (let s = 0; s < stateShape.length; s++) if (stateShape[s] === undefined) throw new Error(`state ids are not dense at ${s}`);
    if (shapes.length >= 0xffff) throw new Error('too many shapes');
    const pool = [...new Set(shapes.flat(2))].sort((a, b) => a - b);
    if (pool.length > 256) throw new Error(`shape pool ${pool.length}`);
    for (const v of pool) if (Object.is(v, -0)) throw new Error('negative zero in a shape');
    const pidx = new Map(pool.map((v, i) => [v, i]));
    w.u16(pool.length); for (const v of pool) w.f64(v);
    w.u32(shapes.length);
    for (const sh of shapes) { w.u8(sh.length); for (const bx of sh) { if (bx.length !== 6) throw new Error('box'); for (const v of bx) w.u8(pidx.get(v)); } }
    w.u32(blocks.length);
    for (const b of blocks) {
        w.u32(b.id); w.s(b.name); w.s(b.displayName); w.f64(b.hardness); w.f64(b.resistance); w.u32(b.stackSize); w.bool(b.diggable); w.s(b.material);
        w.bool(b.transparent); w.u8(b.emitLight); w.u8(b.filterLight); w.u32(b.minStateId); w.u32(b.maxStateId); w.u32(b.defaultState);
        if (b.boundingBox !== 'block' && b.boundingBox !== 'empty') throw new Error(`bounding box ${b.boundingBox}`);
        w.u8(b.boundingBox === 'block' ? 0 : 1);
        w.u8((b.states || []).length);
        for (const p of b.states || []) {
            w.s(p.name);
            if (p.type === 'bool') { if (p.values !== undefined || p.num_values !== 2) throw new Error('bool property'); w.u8(0); w.u8(2); }
            else if (p.type === 'enum' || p.type === 'int') {
                if (!p.values || p.values.length !== p.num_values) throw new Error(`property ${b.name}.${p.name}`);
                w.u8(p.type === 'enum' ? 1 : 2); w.u8(p.num_values); for (const v of p.values) w.s(v);
            } else throw new Error(`property type ${p.type}`);
        }
        if (b.harvestTools === undefined) w.u8(0);
        else {
            const ids = Object.keys(b.harvestTools);
            for (const k of ids) if (b.harvestTools[k] !== true) throw new Error('harvestTools value');
            w.u8(1); w.u16(ids.length); for (const k of ids.map(Number).sort((a, c) => a - c)) w.u32(k);
        }
        w.u16(b.drops.length); for (const d of b.drops) w.u32(d);
    }
    w.u32(stateShape.length); for (const v of stateShape) w.u16(v);
    files['blocks.bin'] = w.finish();
}

// ---- items
{
    const items = load('items');
    const w = new W('AIPI');
    w.u32(items.length);
    items.forEach((it, i) => {
        if (it.id !== i) throw new Error('item ids are not dense');
        w.u32(it.id); w.s(it.name); w.s(it.displayName); w.u32(it.stackSize);
        if (it.maxDurability === undefined) w.u32(0xffffffff); else w.u32(it.maxDurability);
        w.optStrs(it.enchantCategories); w.optStrs(it.repairWith);
    });
    files['items.bin'] = w.finish();
}

// ---- entities
{
    const ents = load('entities');
    const w = new W('AIPE');
    w.u32(ents.length);
    ents.forEach((e, i) => {
        if (e.id !== i) throw new Error('entity ids are not dense');
        w.u32(e.id); w.u32(e.internalId); w.s(e.name); w.s(e.displayName); w.f64(e.width); w.f64(e.height); w.s(e.type); w.s(e.category); w.strs16(e.metadataKeys);
    });
    files['entities.bin'] = w.finish();
}

// ---- enchantments, foods, effects, biomes, attributes, materials
{
    const w = new W('AIPM');
    const ench = load('enchantments');
    w.u32(ench.length);
    for (const e of ench) {
        w.u32(e.id); w.s(e.name); w.s(e.displayName); w.u32(e.maxLevel); w.f64(e.minCost.a); w.f64(e.minCost.b); w.f64(e.maxCost.a); w.f64(e.maxCost.b);
        w.bool(e.treasureOnly); w.bool(e.curse); w.strs16(e.exclude); w.s(e.category); w.u32(e.weight); w.bool(e.tradeable); w.bool(e.discoverable);
    }
    const foods = load('foods');
    w.u32(foods.length);
    for (const f of foods) { w.u32(f.id); w.s(f.name); w.u32(f.stackSize); w.s(f.displayName); w.f64(f.foodPoints); w.f64(f.saturation); w.f64(f.effectiveQuality); w.f64(f.saturationRatio); }
    const eff = load('effects');
    w.u32(eff.length);
    for (const e of eff) { w.u32(e.id); w.s(e.name); w.s(e.displayName); w.s(e.type); }
    const bio = load('biomes');
    w.u32(bio.length);
    for (const b of bio) { w.u32(b.id); w.s(b.name); w.s(b.category); w.f64(b.temperature); w.bool(b.has_precipitation); w.s(b.dimension); w.s(b.displayName); w.i32(b.color); }
    const attr = load('attributes');
    w.u32(attr.length);
    for (const a of attr) { w.s(a.name); w.s(a.resource); w.f64(a.min); w.f64(a.max); w.f64(a.default); }
    const mats = load('materials');
    const names = Object.keys(mats);
    w.u32(names.length);
    for (const n of names) {
        w.s(n);
        // JS orders integer-like keys ascending: the same order here (Object.keys)
        const ks = Object.keys(mats[n]);
        w.u32(ks.length); for (const k of ks) { w.u32(Number(k)); w.f64(mats[n][k]); }
    }
    files['misc.bin'] = w.finish();
}

// ---- recipes
{
    const rec = load('recipes');
    const w = new W('AIPR');
    const keys = Object.keys(rec);
    w.u32(keys.length);
    for (const k of keys) {
        w.u32(Number(k));
        w.u16(rec[k].length);
        for (const r of rec[k]) {
            w.u32(r.result.id); w.u32(r.result.count);
            if (r.inShape) {
                const rows = r.inShape.length, cols = r.inShape[0].length;
                if (!r.inShape.every((x) => x.length === cols)) throw new Error('ragged recipe');
                w.u8(0); w.u8(rows); w.u8(cols);
                for (const row of r.inShape) for (const c of row) w.i32(c === null ? -1 : c);
            } else if (r.ingredients) {
                w.u8(1); w.u8(r.ingredients.length); for (const c of r.ingredients) w.i32(c);
            } else throw new Error('recipe kind');
            if (r.outShape !== undefined) throw new Error('outShape');
        }
    }
    files['recipes.bin'] = w.finish();
}

fs.mkdirSync(OUT, { recursive: true });
const stamp = [`minecraft-data ${mdVersion} pc ${VERSION}`];
let total = 0;
for (const [n, buf] of Object.entries(files).sort()) {
    fs.writeFileSync(path.join(OUT, n), buf);
    total += buf.length;
    stamp.push(`${crypto.createHash('sha256').update(buf).digest('hex')}  ${n}  ${buf.length}`);
}
fs.writeFileSync(path.join(OUT, 'STAMP'), `${stamp.join('\n')}\n`);
console.log(`${stamp.join('\n')}\ntotal ${total} bytes`);
