'use strict';
// The JS fall-through (TASK-20261201-087, docs/proposed/bot-rust/act.md "The JS fall-through"): the world mirror's one-column read cache
// (rust/aipcore/src/mirror.rs `Mirror::last`) started as (key 0, slot 0), and key 0 is column (0, 0); an unload reset it to (u64::MAX, slot 0), and
// u64::MAX is column (-1, -1). Until a read of some other column replaced the cache, every cell of column (0, 0) (after an unload: of (-1, -1)) was read
// from whatever column sat in slot 0, the first one loaded. The bots of the test worlds spawn in column (0, 0): the Rust physics (CORE_RUST_PHYSICS,
// through core.worldOf = this mirror) stood them on the wrong column, they fell through the spawn platform the server had sent and the server teleported
// them back, up to 210 times (corpus 1201-2234 place_b Bld9; 2300 ironfarm Bd9b). Each case below failed before the fix.
const assert = require('assert');
const { EventEmitter } = require('events');
const { Vec3 } = require('vec3');
const core = require('../src/core');
const mirror = require('../src/core/mirror');
const FB = require('../src/build/fastblock');

const VERSION = '1.21.1';
const reg = require('prismarine-registry')(VERSION);
const Chunk = require('prismarine-chunk')(reg);
const World = require('prismarine-world')(VERSION);
const MIN_Y = -64, HEIGHT = 384;
const STONE = reg.blocksByName.stone.defaultState, DIRT = reg.blocksByName.dirt.defaultState, GLASS = reg.blocksByName.glass.defaultState;

let n = 0, bad = 0;
const t = (name, f) => { try { f(); n++; console.log(`ok - ${name}`); } catch (e) { bad++; console.log(`not ok - ${name}: ${e.message}`); } };

function makeBot() {
    const bot = new EventEmitter();
    bot.version = VERSION; bot.registry = reg;
    bot.world = new World(null).sync;
    for (const ev of ['blockUpdate', 'chunkColumnLoad', 'chunkColumnUnload']) bot.world.on(ev, (...a) => bot.emit(ev, ...a));
    return bot;
}
/** A column with one layer of `state` at y (the rest air), through the wire format as map_chunk loads it. */
function layer(state, y) {
    const c = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT });
    for (let z = 0; z < 16; z++) for (let x = 0; x < 16; x++) c.setBlockStateId(new Vec3(x, y, z), state);
    const w = new Chunk({ minY: MIN_Y, worldHeight: HEIGHT }); w.load(c.dump()); return w;
}
/** One cell read through the mirror (the first read of the mirror when nothing read it before). */
function read(wid, x, y, z) { core.call('mirror_dump', wid, x, y, z, x, y, z); return core.out()[0]; }

const save = { ...process.env };
process.env.CORE_RUST_MIRROR = '1'; process.env.CORE_RUST_PHYSICS = '1';
assert.ok(core.wasm(), core.stats.loadError);

t('first read of column (0, 0) when another column was loaded first: (0, 0)\'s own cells', () => {
    const bot = makeBot();
    bot.world.setColumn(-1, 1, layer(GLASS, 70));        // slot 0 (place_b Bld9: map_chunk -1,1 came before 0,0)
    bot.world.setColumn(0, 0, layer(STONE, 70));         // slot 1: the spawn column
    const wid = core.worldOf(bot);
    assert.ok(wid >= mirror.BIT);
    assert.strictEqual(read(wid, 4, 70, 3), STONE, 'cell (4, 70, 3) read from column (-1, 1)');
    assert.strictEqual(read(wid, 4, 70, 3), FB.stateId(bot, 4, 70, 3));
    bot.emit('end');
});

t('first read of column (-1, -1) after an unload: (-1, -1)\'s own cells', () => {
    const bot = makeBot();
    bot.world.setColumn(3, 3, layer(GLASS, 70));         // slot 0
    bot.world.setColumn(-1, -1, layer(DIRT, 70));        // slot 1
    bot.world.setColumn(5, 5, layer(GLASS, 70));
    const wid = core.worldOf(bot);
    assert.strictEqual(read(wid, 50, 70, 50), GLASS);    // the cache now holds column (3, 3)
    bot.world.unloadColumn(5, 5);                        // an unload resets the cache
    assert.strictEqual(read(wid, -5, 70, -5), DIRT, 'cell (-5, 70, -5) read from column (3, 3)');
    bot.emit('end');
});

t('a column reloaded into a freed slot after the cache named it: the new column', () => {
    const bot = makeBot();
    bot.world.setColumn(2, 2, layer(GLASS, 70));
    bot.world.setColumn(0, 0, layer(STONE, 70));
    const wid = core.worldOf(bot);
    assert.strictEqual(read(wid, 4, 70, 3), STONE);
    bot.world.unloadColumn(0, 0); bot.world.unloadColumn(2, 2);
    bot.world.setColumn(0, 0, layer(DIRT, 70));          // takes a freed slot
    assert.strictEqual(read(wid, 4, 70, 3), DIRT);
    assert.strictEqual(read(wid, 36, 70, 36), -1);       // (2, 2) is gone
    bot.emit('end');
});

t('the Rust physics on the spawn platform of column (0, 0): stands (fell through it before)', () => {
    const { Physics } = require('../src/native/physics');
    const { fresh } = require('../src/native/physics/player');
    const bot = makeBot();
    bot.world.setColumn(-1, 1, layer(0, 70));            // an empty column first: slot 0
    bot.world.setColumn(0, 0, layer(STONE, 70));
    const ph = Physics(reg, { bot });
    const world = { getBlock: (p) => FB.blockAt(bot, Math.floor(p.x), Math.floor(p.y), Math.floor(p.z)) };
    let s = fresh({}); s.x = 4.5; s.y = 71; s.z = 3.5;
    for (let k = 0; k < 20; k++) s = ph.step(s, world);
    assert.strictEqual(require('../src/native/physics/core').stats.fallbacks, 0);
    assert.strictEqual(s.y, 71, `fell to y ${s.y}`);
    assert.strictEqual(s.onGround, true);
    bot.emit('end');
});

process.env = save;
if (bad) { console.log(`\n${bad} mirror first-read tests FAILED`); process.exit(1); }
console.log(`\n${n} mirror first-read tests passed`);
