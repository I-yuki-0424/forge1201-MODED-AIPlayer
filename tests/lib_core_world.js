'use strict';
// A generated 1.21.1 world for the parity tests of the Rust core (tests/test_core_*_pure.js): real chunk data with real state ids (prismarine-chunk), a bot-like object
// (`registry`, `world`, `blockAt`) so that src/skills/world.js `fromBot` and the core's `worldOf` read the same cells. Rolling terrain, water, lava, cliffs, caves, ledges, plants,
// slabs, fences, chests, levers, buttons, torches and fence gates; chunks outside `radius` are not loaded.
const { Vec3 } = require('vec3');
const registry = require('prismarine-registry')('1.21.1');
const Chunk = require('prismarine-chunk')(registry);
const World = require('prismarine-world')(registry);

const rng = (seed) => () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const st = (name, props) => {
    const b = registry.blocksByName[name]; if (!b) throw new Error(`no block ${name}`);
    if (!props) return b.defaultState;
    const Block = require('prismarine-block')(registry);
    return Block.fromProperties(b.id, props, 0).stateId;
};

/** A bot over a generated world. `radius`: chunks loaded around the origin (-radius..radius). */
function makeBot(seed, { radius = 4, hills = 1 } = {}) {
    const r = rng(seed), world = new World(null).sync;
    const ph = [r() * 6.28, r() * 6.28, r() * 6.28, r() * 6.28], amp = 3 + r() * 9 * hills, base = 62 + Math.floor(r() * 8);
    const h = (x, z) => Math.round(base + amp * (Math.sin(x / 11 + ph[0]) + Math.sin(z / 9 + ph[1]) + 0.5 * Math.sin((x + z) / 5 + ph[2]) + 0.5 * Math.cos((x - z) / 7 + ph[3])) / 3);
    const S = { stone: st('stone'), dirt: st('dirt'), grass: st('grass_block'), water: st('water'), lava: st('lava'), air: st('air'), log: st('oak_log'), cobble: st('cobblestone'), glass: st('glass'),
        slab: st('oak_slab', { type: 'bottom', waterlogged: false }), fence: st('oak_fence'), chest: st('chest'), torch: st('torch'), web: st('cobweb'), vine: st('vine'), ladder: st('ladder'), cactus: st('cactus'), sand: st('sand'),
        lever: st('lever', { face: 'wall', facing: 'north', powered: false }), leverFloor: st('lever', { face: 'floor', facing: 'north', powered: false }), button: st('stone_button', { face: 'ceiling', facing: 'east', powered: false }),
        gate: st('oak_fence_gate', { facing: 'north', in_wall: false, open: false, powered: false }), stairs: st('oak_stairs', { facing: 'north', half: 'bottom', shape: 'straight', waterlogged: false }), grassPlant: st('short_grass'), snow: st('snow', { layers: 3 }) };
    const specials = [S.slab, S.fence, S.chest, S.torch, S.web, S.vine, S.ladder, S.cactus, S.lever, S.leverFloor, S.button, S.gate, S.stairs, S.grassPlant, S.snow, S.glass, S.log, S.lava];
    for (let cx = -radius; cx <= radius; cx++) for (let cz = -radius; cz <= radius; cz++) {
        const ch = new Chunk({ minY: -64, worldHeight: 384 });
        for (let i = 0; i < 16; i++) for (let k = 0; k < 16; k++) {
            const x = cx * 16 + i, z = cz * 16 + k, top = h(x, z), v = new Vec3(i, 0, k);
            const cliff = r() < 0.01 ? 4 + Math.floor(r() * 6) : 0, top2 = top + cliff;
            for (let y = 40; y <= top2; y++) { v.y = y; ch.setBlockStateId(v, y === top2 ? (r() < 0.1 ? S.sand : S.grass) : y > top2 - 3 ? S.dirt : S.stone); }
            if (top < 64) for (let y = top + 1; y <= 63; y++) { v.y = y; ch.setBlockStateId(v, S.water); }
            if (r() < 0.02) for (let y = top2 - 3; y <= top2 - 1; y++) { v.y = y; ch.setBlockStateId(v, S.air); }             // a cave pocket under the surface
            if (r() < 0.03) { v.y = top2 + 1; ch.setBlockStateId(v, specials[Math.floor(r() * specials.length)]); }
            if (r() < 0.01) { for (let y = top2 + 1; y <= top2 + 3; y++) { v.y = y; ch.setBlockStateId(v, S.cobble); } }      // a pillar
            if (r() < 0.004) { v.y = top2; ch.setBlockStateId(v, S.lava); }
            if (r() < 0.01) { v.y = top2 + 2; ch.setBlockStateId(v, S.cobble); }                                            // a roof stone: a ledge under it
        }
        world.setColumn(cx, cz, ch);
    }
    const bot = { registry, world, blockAt: (p) => world.getBlock(p) };
    return { bot, S, r, h, rng, radius };
}

module.exports = { makeBot, registry, rng, st };
