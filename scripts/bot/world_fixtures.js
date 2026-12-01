#!/usr/bin/env node
// World-store parity fixtures (docs/proposed/bot-rust/world.md, TASK-20261201-087): prismarine-chunk 1.21.1 is the oracle, exactly as
// mineflayer's blocks.js uses it. Builds columns (terrain-like, random with palettes grown to direct, empty, block entities), writes them
// as real 1.21.1 map_chunk packets (minecraft-protocol's serializer), parses every packet back with minecraft-protocol's deserializer and
// applies it the way mineflayer does (addColumn / setBlockStateId / multi_block_change records / unload / tile_entity_data), and dumps
// the packets' bytes and, at checkpoints, every cell of every loaded column. The Rust test (rust/aipbot/tests/world_parity.rs) feeds the
// same bytes to the store and must agree on every cell, biome and block entity.
//
//   docker run --rm --network none -v "$PWD":/w -w /w node:20-slim node scripts/bot/world_fixtures.js [out.bin.gz] [seed]
//
// File: gzip of records [u8 tag][u32 LE length][payload]. 0 header (JSON), 1 packet ([u8 name length][name][body after the id]),
// 2 expect (u32 columns; per column i32 cx, i32 cz, u16 LE states of all sections (index (y<<8)|(z<<4)|x), u8 biomes (64 per section),
// u32 block entities, each u8 x, i32 y, u8 z, u32 n, n bytes of network NBT). Block entities are sorted by (x, y, z).
'use strict';
const zlib = require('zlib');
const fs = require('fs');
const path = require('path');
const mc = require('minecraft-protocol');
const nbt = require('prismarine-nbt');
const VERSION = '1.21.1';
const registry = require('prismarine-registry')(VERSION);
const Chunk = require('prismarine-chunk')(registry);

const out = process.argv[2] || path.join(__dirname, '../../rust/aipbot/tests/fixtures/world-1.21.1.bin.gz');
let seed = Number(process.argv[3] || 20261201) >>> 0;
const rnd = () => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed / 4294967296; };
const below = (n) => Math.floor(rnd() * n);

const MIN_Y = -64, HEIGHT = 384, N = HEIGHT >> 4;
const ser = mc.createSerializer({ state: 'play', isServer: true, version: VERSION });
const des = mc.createDeserializer({ state: 'play', isServer: false, version: VERSION, noErrorLogging: true });
const S = (name) => { const b = registry.blocksByName[name]; if (!b) throw new Error(name); return b.defaultState; };
const maxState = Object.values(registry.blocks).reduce((m, b) => Math.max(m, b.maxStateId), 0);

const records = [];
const rec = (tag, payload) => { const h = Buffer.alloc(5); h.writeUInt8(tag, 0); h.writeUInt32LE(payload.length, 1); records.push(h, payload); };

// ---- the oracle: mineflayer's handling of each packet on prismarine-chunk ----
const columns = new Map();
const ck = (x, z) => `${x},${z}`;
function apply (name, p) {
    if (name === 'map_chunk') {
        let column = columns.get(ck(p.x, p.z));
        if (!column) column = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
        column.load(p.chunkData);
        column.loadParsedLight(p.skyLight, p.blockLight, p.skyLightMask, p.blockLightMask, p.emptySkyLightMask, p.emptyBlockLightMask);
        columns.set(ck(p.x, p.z), column);
        for (const be of p.blockEntities) column.setBlockEntity(be, be.nbtData);
    } else if (name === 'unload_chunk') {
        columns.delete(ck(p.chunkX, p.chunkZ));
    } else if (name === 'block_change') {
        setState(p.location.x, p.location.y, p.location.z, p.type);
    } else if (name === 'multi_block_change') {
        for (const r of p.records) {
            const z = (r >> 4) & 0x0f, x = (r >> 8) & 0x0f, y = r & 0x0f;
            setState(p.chunkCoordinates.x * 16 + x, p.chunkCoordinates.y * 16 + y, p.chunkCoordinates.z * 16 + z, r >> 12);
        }
    } else if (name === 'tile_entity_data') {
        const column = columns.get(ck(p.location.x >> 4, p.location.z >> 4));
        if (column) column.setBlockEntity({ x: p.location.x & 0xf, y: p.location.y, z: p.location.z & 0xf }, p.nbtData);
    } else throw new Error(name);
}
// prismarine-world setBlockStateId: the column at (x >> 4, z >> 4), the cell in chunk coordinates
function setState (x, y, z, s) {
    const column = columns.get(ck(x >> 4, z >> 4));
    if (column) column.setBlockStateId({ x: x & 15, y, z: z & 15 }, s);
}

function send (name, params) {
    const buf = ser.createPacketBuffer({ name, params });
    const parsed = des.parsePacketBuffer(buf).data;
    if (parsed.name !== name) throw new Error(`parsed ${parsed.name}`);
    let o = 0; while (buf[o] & 0x80) o++; o++;              // strip the packet id (varint)
    const nm = Buffer.from(name);
    rec(1, Buffer.concat([Buffer.from([nm.length]), nm, buf.subarray(o)]));
    apply(name, parsed.params);
}

const netNbt = (tag) => { const b = nbt.writeUncompressed({ ...tag, name: '' }); return Buffer.concat([b.subarray(0, 1), b.subarray(3)]); };
function expect () {
    const parts = [];
    const head = Buffer.alloc(4); head.writeUInt32LE(columns.size); parts.push(head);
    for (const [k, column] of columns) {
        const [cx, cz] = k.split(',').map(Number);
        const h = Buffer.alloc(8); h.writeInt32LE(cx, 0); h.writeInt32LE(cz, 4); parts.push(h);
        const st = Buffer.alloc(N * 4096 * 2), bi = Buffer.alloc(N * 64);
        const p = { x: 0, y: 0, z: 0 };
        for (let s = 0; s < N; s++) {
            for (let i = 0; i < 4096; i++) {
                p.x = i & 15; p.z = (i >> 4) & 15; p.y = MIN_Y + s * 16 + (i >> 8);
                const v = column.getBlockStateId(p);
                if (!(v >= 0 && v < 65536)) throw new Error(`state ${v}`);
                st.writeUInt16LE(v, (s * 4096 + i) * 2);
            }
            for (let i = 0; i < 64; i++) {
                p.x = (i & 3) * 4; p.z = ((i >> 2) & 3) * 4; p.y = MIN_Y + s * 16 + (i >> 4) * 4;
                bi.writeUInt8(column.getBiome(p), s * 64 + i);
            }
        }
        parts.push(st, bi);
        const bes = Object.entries(column.blockEntities).filter(([, t]) => t !== undefined && t !== null)
            .map(([key, t]) => [key.split(',').map(Number), t]).sort((a, b) => a[0][0] - b[0][0] || a[0][1] - b[0][1] || a[0][2] - b[0][2]);
        const n = Buffer.alloc(4); n.writeUInt32LE(bes.length); parts.push(n);
        for (const [[x, y, z], t] of bes) {
            const body = netNbt(t);
            const e = Buffer.alloc(10); e.writeUInt8(x, 0); e.writeInt32LE(y, 1); e.writeUInt8(z, 5); e.writeUInt32LE(body.length, 6);
            parts.push(e, body);
        }
    }
    rec(2, Buffer.concat(parts));
}

// ---- columns ----
function terrain (cx, cz) {
    const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
    const ores = ['coal_ore', 'iron_ore', 'copper_ore', 'gravel', 'andesite', 'diorite', 'granite', 'dirt'].map(S);
    for (let x = 0; x < 16; x++) {
        for (let z = 0; z < 16; z++) {
            const h = 58 + Math.floor(6 * Math.sin((cx * 16 + x) / 9) + 5 * Math.cos((cz * 16 + z) / 7));
            for (let y = MIN_Y; y <= Math.max(h, 62); y++) {
                let s;
                if (y === MIN_Y) s = S('bedrock');
                else if (y > h) s = S('water');
                else if (y < 0) s = rnd() < 0.04 ? S('deepslate_iron_ore') : S('deepslate');
                else if (y < h - 3) s = rnd() < 0.08 ? ores[below(ores.length)] : S('stone');
                else if (y < h) s = S('dirt');
                else s = h < 62 ? S('sand') : S('grass_block');
                c.setBlockStateId({ x, y, z }, s);
            }
            if (h >= 63 && rnd() < 0.05) for (let y = h + 1; y < h + 5; y++) c.setBlockStateId({ x, y, z }, S('oak_log'));
        }
    }
    for (let s = 0; s < N; s++) c.biomes[s].set({ x: 0, y: 0, z: 0 }, 0);   // biomes stay single per section except below
    c.setBiome({ x: 0, y: 0, z: 0 }, 3); c.setBiome({ x: 4, y: 4, z: 8 }, 7);
    return c;
}
function random (distinctBySection) {
    const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
    for (let s = 0; s < N; s++) {
        const d = distinctBySection(s);
        if (d === 0) continue;
        const pal = Array.from({ length: d }, () => below(maxState + 1));
        const fill = d === 1 ? 4096 : 1500;
        for (let k = 0; k < fill; k++) {
            const i = d === 1 ? k : below(4096);
            c.setBlockStateId({ x: i & 15, y: MIN_Y + s * 16 + (i >> 8), z: (i >> 4) & 15 }, pal[below(d)]);
        }
        for (let b = 0; b < 64; b += 1 + below(20)) c.biomes[s].set({ x: b & 3, y: b >> 4, z: (b >> 2) & 3 }, below(60));
    }
    return c;
}
const chest = (x, y, z, items) => ({ x, y, z, type: 1, nbtData: nbt.comp({ Items: nbt.list(nbt.comp(items)), id: nbt.string('minecraft:chest'), Lock: nbt.int(x * 1000 + y) }) });
function mapChunk (x, z, c, blockEntities = []) {
    const light = c.dumpLight();
    send('map_chunk', {
        x, z, heightmaps: nbt.comp({ MOTION_BLOCKING: nbt.longArray(Array.from({ length: 37 }, (_, i) => [0, i])) }),
        chunkData: c.dump(), blockEntities, trustEdges: true, ...light
    });
}

// ---- memory of one column in a mineflayer world (`--mem full|sky|none`, run with node --expose-gc): the terrain column loaded from its packet as
// mineflayer does, with the light a real overworld chunk carries (sky light arrays from the surface section up, block light empty) ----
if (process.argv.includes('--mem')) {
    const c0 = terrain(0, 0), data = c0.dump();
    const full = Array.from({ length: N + 2 }, (_, i) => i >= 8);                // sections 7 (y 48..63) and up: sky light sent
    const mask = (f) => { const l = [0, 0]; f.forEach((on, i) => { if (on) l[i >> 5 === 0 ? 1 : 0] |= (1 << (i & 31)); }); return [l.map((v) => v | 0)]; };
    const sky = full.filter(Boolean).map(() => new Uint8Array(2048).fill(0xff));
    const empty = full.map((on) => !on);
    // light 'full': sky arrays from the surface up, every other section in the empty masks (prismarine allocates 2 kB for an empty one
    // too); 'sky': sky arrays only, nothing marked empty; 'none': no light (the block states alone)
    const which = process.argv[process.argv.indexOf('--mem') + 1];             // one mode per process (freed ArrayBuffers are reclaimed late)
    for (const light of ['full', 'sky', 'none'].filter((m) => !which || m === which)) {
        const K = 400, keep = [];
        global.gc(); const m0 = process.memoryUsage();
        for (let k = 0; k < K; k++) {
            const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
            c.load(data);
            if (light === 'full') c.loadParsedLight(sky, [], mask(full), mask([]), mask(empty), mask(Array(N + 2).fill(true)));
            if (light === 'sky') c.loadParsedLight(sky, [], mask(full), mask([]), mask([]), mask([]));
            keep.push(c);
        }
        global.gc(); const m1 = process.memoryUsage();
        const per = (k) => Math.round((m1[k] - m0[k]) / K);
        console.log(JSON.stringify({ light, columns: K, heapUsedPerColumn: per('heapUsed'), arrayBuffersPerColumn: per('arrayBuffers'), rssPerColumn: per('rss'), kept: keep.length }));
        keep.length = 0;
    }
    process.exit(0);
}

// ---- the scenario ----
rec(0, Buffer.from(JSON.stringify({ version: VERSION, minY: MIN_Y, height: HEIGHT, stateBits: new Chunk({}).maxBitsPerBlock, biomeBits: new Chunk({}).maxBitsPerBiome, maxState, seed })));
const t1 = terrain(0, 0);
t1.setSkyLight({ x: 1, y: 70, z: 1 }, 15); t1.setBlockLight({ x: 2, y: 20, z: 2 }, 9);
mapChunk(0, 0, t1, [chest(3, 64, 4, [{ Slot: nbt.byte(0), id: nbt.string('minecraft:stone'), count: nbt.int(3) }]), chest(15, -60, 0, [])]);
mapChunk(-1, 0, terrain(-1, 0));
mapChunk(3, -2, random((s) => [1, 3, 16, 17, 40, 255, 256, 300][s % 8]));
mapChunk(-5, -7, random((s) => (s % 5 === 0 ? 0 : below(400))));
mapChunk(1, 1, new Chunk({ minY: MIN_Y, worldHeight: HEIGHT }));
expect();

const loaded = [[0, 0], [-1, 0], [3, -2], [-5, -7], [1, 1]];
const anyState = () => (rnd() < 0.2 ? 0 : rnd() < 0.5 ? below(64) * 7 : below(maxState + 1));
const cellIn = ([cx, cz]) => ({ x: cx * 16 + below(16), y: MIN_Y - 2 + below(HEIGHT + 4), z: cz * 16 + below(16) });
for (let k = 0; k < 3000; k++) {
    const c = loaded[below(loaded.length)];
    if (rnd() < 0.9) send('block_change', { location: cellIn(c), type: anyState() });
    else {
        const sy = (MIN_Y >> 4) + below(N), n = 1 + below(64);
        const recs = Array.from({ length: n }, () => (anyState() * 4096) + (below(16) << 8) + (below(16) << 4) + below(16));
        send('multi_block_change', { chunkCoordinates: { x: c[0], y: sy, z: c[1] }, records: recs });
    }
}
// updates for a column that is not loaded (ignored by both)
send('block_change', { location: { x: 100, y: 10, z: 100 }, type: 5 });
// grow one section of the empty column through every palette width to direct
for (let v = 1; v <= 300; v++) send('block_change', { location: { x: 16 + (v & 15), y: 0, z: 16 + ((v >> 4) & 15) }, type: v * 13 });
expect();

// reload a loaded column with other content (mineflayer loads into the same column object), unload one, block entity changes
mapChunk(-1, 0, random((s) => (s < 4 ? 2 : 1)));
send('unload_chunk', { chunkX: 3, chunkZ: -2 });
send('block_change', { location: { x: 50, y: 0, z: -30 }, type: 9 });
send('tile_entity_data', { location: { x: 3, y: 64, z: 4 }, action: 1, nbtData: undefined });
send('tile_entity_data', { location: { x: -5, y: 70, z: 9 }, action: 2, nbtData: nbt.comp({ Text: nbt.string('hi') }) });
send('tile_entity_data', { location: { x: -5, y: 71, z: 9 }, action: 2, nbtData: undefined });
mapChunk(3, -2, terrain(3, -2), [chest(0, 60, 0, [])]);
for (let k = 0; k < 1500; k++) send('block_change', { location: cellIn(loaded[below(loaded.length)]), type: anyState() });
expect();

const gz = zlib.gzipSync(Buffer.concat(records), { level: 9 });
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, gz);
console.log(`${out}: ${records.length / 2} records, ${gz.length} bytes gzip, maxState ${maxState}`);
