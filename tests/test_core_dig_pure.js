'use strict';
// Dig time in the Rust core against the JS original (TASK-20261201-086, src/native/dig.js destroyJs vs rust/aipcore/src/dig.rs): every block state of 1.21.1 x the tools
// that matter x enchantment / effect / attribute / water / air combinations, compared field by field (the same float progress, the same tick count). A block the table
// cannot answer for falls back to JS and is counted.
const assert = require('assert');
process.env.CORE_RUST_DIG = '1';
const core = require('../src/core');
const dig = require('../src/native/dig');
const D = require('../src/core/dig');
const reg = require('prismarine-registry')('1.21.1');
const Block = require('prismarine-block')(reg);

let n = 0;
const t = (name, f) => { f(); n++; console.log(`ok - ${name}`); };
const rng = (a) => () => { a = (a + 0x6d2b79f5) | 0; let x = Math.imul(a ^ (a >>> 15), 1 | a); x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x; return ((x ^ (x >>> 14)) >>> 0) / 4294967296; };
const rand = rng(86);
const pick = (arr) => arr[Math.floor(rand() * arr.length)];

// every tool item the materials and harvest sets name, no tool, and an item that is no tool
const toolIds = new Set();
for (const m of Object.values(reg.materials)) for (const k of Object.keys(m)) toolIds.add(+k);
for (const b of reg.blocksArray) if (b.harvestTools) for (const k of Object.keys(b.harvestTools)) toolIds.add(+k);
const tools = [null, reg.itemsByName.stick.id, ...toolIds];

const AMP = (name, lv) => (lv ? { [reg.effectsByName[name].id]: { amplifier: lv - 1 } } : {});
const ATTR = (name, value, modifiers) => ({ [reg.attributesByName[name].resource]: { value, modifiers: modifiers || [] } });
/** A player state from numbers. */
function player(tool, c) {
    const held = tool === null ? null : { type: tool, ...(c.eff ? { enchants: { levels: { 'minecraft:efficiency': c.eff } } } : {}) };
    const effects = { ...AMP('Haste', c.haste), ...(c.conduit ? AMP('ConduitPower', c.conduit) : {}), ...AMP('MiningFatigue', c.fat) };
    const attributes = { ...(c.scale === undefined ? {} : ATTR('playerBlockBreakSpeed', c.scale, c.mods)), ...(c.sub === undefined ? {} : ATTR('playerSubmergedMiningSpeed', c.sub)) };
    return { held, helmet: c.aqua ? { enchants: { levels: { 'minecraft:aqua_affinity': 1 } } } : null, effects, attributes, onGround: c.ground, eyeInWater: c.eye };
}
const same = (b, p, label) => {
    const js = dig.destroyJs(reg, b, p), rs = dig.destroy(reg, b, p);
    assert.deepStrictEqual(rs, js, label);
};

t('the table gives every block of 1.21.1 a material and a harvest set that fit', () => {
    const T = require('../src/core/table');
    const r = T.rows(reg);
    let over = 0;
    for (let s = 0; s < r.n; s++) { const hi = r.ints[s * 4 + 1]; if (((hi >>> 24) & 15) === 15 || ((hi >>> 28) & 15) === 15) over++; }
    assert.strictEqual(over, 0, 'an index that did not fit');
});

t('every block (default state) x every tool x 2 random player states: identical progress, ticks, tool flag and speed', () => {
    const base = D.stats.calls;
    let k = 0;
    for (const b of reg.blocksArray) {
        const blk = Block.fromStateId(b.defaultState, 0);
        for (const tool of tools) for (let i = 0; i < 2; i++) {
            const c = { eff: pick([0, 0, 1, 2, 3, 4, 5, 7]), haste: pick([0, 0, 1, 2, 4]), conduit: pick([0, 0, 0, 1]), fat: pick([0, 0, 1, 2, 3, 4, 5]), eye: rand() < 0.3, aqua: rand() < 0.4, ground: rand() < 0.75,
                scale: pick([undefined, undefined, 1, 0.5, 1.5, 0, 3.25]), sub: pick([undefined, undefined, 0.2, 1, 4]), mods: pick([[], [], [{ operation: 0, amount: 0.3 }, { operation: 1, amount: 0.5 }, { operation: 2, amount: -0.25 }]]) };
            same(blk, player(tool, c), `${b.name} tool ${tool} ${JSON.stringify(c)}`); k++;
        }
    }
    assert.strictEqual(D.stats.calls - base, k, 'every call went through Rust');
    console.log(`        (${k} comparisons)`);
});

t('a full grid of player states on 4 blocks x every tool', () => {
    const names = ['stone', 'dirt', 'oak_log', 'white_wool'];
    let k = 0;
    for (const nm of names) {
        const blk = Block.fromStateId(reg.blocksByName[nm].defaultState, 0);
        for (const tool of tools) for (const eff of [0, 5]) for (const haste of [0, 2]) for (const fat of [0, 1, 3]) for (const eye of [false, true]) for (const aqua of [false, true]) for (const ground of [true, false]) for (const scale of [undefined, 1.4]) for (const sub of [undefined, 0.2]) {
            same(blk, player(tool, { eff, haste, conduit: 0, fat, eye, aqua, ground, scale, sub }), `${nm} ${tool}`); k++;
        }
    }
    console.log(`        (${k} comparisons)`);
});

t('every block state (liquid levels, powered, waterlogged ...) with a random tool and player', () => {
    const r = require('../src/core/table').rows(reg);
    let k = 0;
    for (let s = 0; s < r.n; s++) {
        let blk; try { blk = Block.fromStateId(s, 0); } catch (_) { continue; }
        if (!blk.name) continue;
        const c = { eff: pick([0, 2, 5]), haste: pick([0, 1]), conduit: 0, fat: pick([0, 0, 2]), eye: rand() < 0.2, aqua: rand() < 0.5, ground: rand() < 0.8, scale: pick([undefined, 1.2]), sub: pick([undefined, 0.2]) };
        same(blk, player(pick(tools), c), `state ${s} ${blk.name}`); k++;
    }
    console.log(`        (${k} states)`);
});

t('creative and unbreakable blocks answer as in JS; a block the table cannot answer for (or one without a state id) is computed by JS, the first counted', () => {
    const stone = Block.fromStateId(reg.blocksByName.stone.defaultState, 0);
    assert.deepStrictEqual(dig.destroy(reg, stone, { creative: true }), { progress: Infinity, ticks: 0, correctTool: true, speed: Infinity });
    const bedrock = Block.fromStateId(reg.blocksByName.bedrock.defaultState, 0);
    assert.deepStrictEqual(dig.destroy(reg, bedrock, { onGround: true }), dig.destroyJs(reg, bedrock, { onGround: true }));
    const f0 = D.stats.fallbacks;
    const odd = { stateId: 9999999, hardness: 2, material: 'mineable/pickaxe', harvestTools: undefined };
    assert.deepStrictEqual(dig.destroy(reg, odd, { onGround: true }), dig.destroyJs(reg, odd, { onGround: true }));
    assert.strictEqual(D.stats.fallbacks, f0 + 1);
    const fake = { hardness: 2, material: 'default' };
    assert.deepStrictEqual(dig.destroy(reg, fake, { onGround: true }), dig.destroyJs(reg, fake, { onGround: true }));
    assert.strictEqual(D.stats.fallbacks, f0 + 1, 'no state id: JS directly');
    assert.strictEqual(core.stats.traps, 0);
});

t('speed: Rust against JS (printed)', () => {
    const blocks = ['stone', 'dirt', 'oak_log', 'netherrack', 'sand', 'iron_ore'].map((nm) => Block.fromStateId(reg.blocksByName[nm].defaultState, 0));
    const ps = [player(reg.itemsByName.diamond_pickaxe.id, { eff: 3, haste: 1, fat: 0, eye: false, aqua: false, ground: true }), player(reg.itemsByName.iron_pickaxe.id, { eff: 0, haste: 0, fat: 1, eye: true, aqua: false, ground: true })];
    const N = 200000;
    const time = (f) => { const t0 = process.hrtime.bigint(); let acc = 0; for (let i = 0; i < N; i++) acc += f(blocks[i % 6], ps[i & 1]).ticks; return [Number(process.hrtime.bigint() - t0) / 1e6, acc]; };
    time((b, p) => dig.destroy(reg, b, p)); time((b, p) => dig.destroyJs(reg, b, p));
    const [rs, a] = time((b, p) => dig.destroy(reg, b, p)), [js, b] = time((b2, p) => dig.destroyJs(reg, b2, p));
    assert.strictEqual(a, b);
    console.log(`        (rust ${rs.toFixed(0)} ms, js ${js.toFixed(0)} ms for ${N} calls: ${(rs / N * 1000).toFixed(2)} vs ${(js / N * 1000).toFixed(2)} us per call)`);
});

console.log(`\n${n} core dig tests passed`);
