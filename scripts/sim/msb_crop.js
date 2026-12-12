'use strict';
// scripts/sim/msb_crop.js: a litematic cut down to one box (TASK-20261212-097, docs/proposed/sim-real/unit-msbench.md): the MS bench builds a part of the owner's main storage
// so that a run ends in minutes of wall time. crop(buf, 'x0,y0,z0,x1,y1,z1') -> the bytes of a one-region .litematic holding the cells x0..x1, y0..y1, z0..z1 (inclusive, blueprint
// coordinates from the enclosing box's minimum corner, as src/work/jobs/litematic.js toBlueprint reads them), block entities inside the box kept. Harness code: no bot logic.
//   node scripts/sim/msb_crop.js IN.litematic OUT.litematic x0,y0,z0,x1,y1,z1
const fs = require('fs');
const zlib = require('zlib');
const nbt = require('prismarine-nbt');
const lit = require('../../src/work/jobs/litematic');

const AIR = /^(minecraft:)?(air|cave_air|void_air)$/;

function parseBox(spec) {
    const v = String(spec).split(',').map((s) => Number(s.trim()));
    if (v.length !== 6 || v.some((n) => !Number.isInteger(n) || n < 0) || v[3] < v[0] || v[4] < v[1] || v[5] < v[2]) throw new Error(`REGION must be x0,y0,z0,x1,y1,z1 (non-negative integers, max >= min), got ${JSON.stringify(spec)}`);
    return v;
}

function crop(buf, spec) {
    const [x0, y0, z0, x1, y1, z1] = parseBox(spec), parsed = lit.parse(buf), regions = parsed.regions;
    const o = { x: Math.min(...regions.map((r) => r.min.x)), y: Math.min(...regions.map((r) => r.min.y)), z: Math.min(...regions.map((r) => r.min.z)) };
    const hi = { x: Math.max(...regions.map((r) => r.min.x + r.size.x)), y: Math.max(...regions.map((r) => r.min.y + r.size.y)), z: Math.max(...regions.map((r) => r.min.z + r.size.z)) };
    if (x1 >= hi.x - o.x || y1 >= hi.y - o.y || z1 >= hi.z - o.z) throw new Error(`REGION ${spec} lies outside the blueprint (${hi.x - o.x}x${hi.y - o.y}x${hi.z - o.z})`);
    const sx = x1 - x0 + 1, sy = y1 - y0 + 1, sz = z1 - z0 + 1, volume = sx * sy * sz;
    const palette = [{ name: 'minecraft:air', props: {} }], pidx = new Map([['minecraft:air{}', 0]]), key = (p) => `${p.name}${JSON.stringify(p.props)}`;
    const idx = new Uint32Array(volume), set = new Uint8Array(volume), tiles = [];   // idx 0 = air; set = a region wrote a cell (a later region's air does not overwrite: toBlueprint's rule)
    for (const r of regions) {
        const map = r.palette.map((p) => { const k = key(p); if (!pidx.has(k)) { pidx.set(k, palette.length); palette.push({ name: p.name, props: { ...p.props } }); } return pidx.get(k); });
        const air = r.palette.map((p) => AIR.test(p.name));
        for (let y = 0; y < r.size.y; y++) {
            const cy = y + r.min.y - o.y; if (cy < y0 || cy > y1) continue;
            for (let z = 0; z < r.size.z; z++) {
                const cz = z + r.min.z - o.z; if (cz < z0 || cz > z1) continue;
                for (let x = 0; x < r.size.x; x++) {
                    const cx = x + r.min.x - o.x; if (cx < x0 || cx > x1) continue;
                    const s = r.idx[(y * r.size.z + z) * r.size.x + x], i = ((cy - y0) * sz + (cz - z0)) * sx + (cx - x0);
                    if (air[s] && set[i]) continue;
                    idx[i] = map[s]; set[i] = 1;
                    const t = r.tiles.get(`${x},${y},${z}`);
                    if (t) { const v = { ...t.value, x: nbt.int(cx - x0), y: nbt.int(cy - y0), z: nbt.int(cz - z0) }; tiles[i] = v; } else tiles[i] = undefined;
                }
            }
        }
    }
    const bits = Math.max(2, Math.ceil(Math.log2(palette.length))), longs = new BigUint64Array(Math.ceil((volume * bits) / 64));
    for (let i = 0; i < volume; i++) {
        const v = BigInt(idx[i]), bit = i * bits, w = Math.floor(bit / 64), off = BigInt(bit % 64);
        longs[w] |= (v << off) & 0xFFFFFFFFFFFFFFFFn;
        if (off + BigInt(bits) > 64n) longs[w + 1] |= v >> (64n - off);
    }
    const longArr = [...longs].map((l) => [Number(BigInt.asIntN(32, l >> 32n)), Number(BigInt.asIntN(32, l & 0xFFFFFFFFn))]);
    const vec = (a) => nbt.comp({ x: nbt.int(a.x), y: nbt.int(a.y), z: nbt.int(a.z) }), size = { x: sx, y: sy, z: sz };
    let total = 0; for (let i = 0; i < volume; i++) if (idx[i]) total++;
    const root = nbt.comp({
        Version: nbt.int(6), SubVersion: nbt.int(1), MinecraftDataVersion: nbt.int(parsed.meta.dataVersion || 3955),
        Metadata: nbt.comp({ Name: nbt.string(`${parsed.meta.name || 'blueprint'}-crop`), Author: nbt.string('scripts/sim/msb_crop.js'), Description: nbt.string(`box ${spec}`), EnclosingSize: vec(size), TotalBlocks: nbt.int(total), TotalVolume: nbt.int(volume), RegionCount: nbt.int(1), TimeCreated: nbt.long([0, 0]), TimeModified: nbt.long([0, 0]) }),
        Regions: nbt.comp({ crop: nbt.comp({
            Position: vec({ x: 0, y: 0, z: 0 }), Size: vec(size),
            BlockStatePalette: nbt.list(nbt.comp(palette.map((p) => (Object.keys(p.props).length ? { Name: nbt.string(p.name), Properties: nbt.comp(Object.fromEntries(Object.entries(p.props).map(([k, v]) => [k, nbt.string(v)]))) } : { Name: nbt.string(p.name) })))),
            BlockStates: { type: 'longArray', value: longArr },
            TileEntities: nbt.list(nbt.comp(tiles.filter(Boolean))),
            Entities: nbt.list(nbt.comp([])), PendingBlockTicks: nbt.list(nbt.comp([])), PendingFluidTicks: nbt.list(nbt.comp([])),
        }) }),
    });
    return zlib.gzipSync(nbt.writeUncompressed(root, 'big'));
}

module.exports = { crop, parseBox };
if (require.main === module) {
    const [inp, out, box] = process.argv.slice(2);
    if (!inp || !out || !box) { console.error('usage: node scripts/sim/msb_crop.js IN.litematic OUT.litematic x0,y0,z0,x1,y1,z1'); process.exit(2); }
    const b = crop(fs.readFileSync(inp), box); fs.writeFileSync(out, b); console.log(`${out}: ${b.length} bytes`);
}
