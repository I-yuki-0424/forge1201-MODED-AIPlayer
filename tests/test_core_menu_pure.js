'use strict';
// Menu clicks in the Rust core against the JS original (TASK-20261201-086, src/native/inventory/menu.js vs rust/aipcore/src/menu.rs): tens of thousands of random
// clicks (every mode, every button the game sends and some it does not, slots in and out of range, drags in three stages) over random menus of every layout (player
// inventory, crafting table, furnace / smoker / blast furnace, shulker box, hopper, dispenser, chests of 1-6 rows) and random stacks (items with their slot rules,
// components, a size override, over-full and zero-count objects), compared exactly after every click: slots, carried stack, off hand, drag state, drops. A menu the
// layout does not match falls back to JS and is counted.
const assert = require('assert');
const core = require('../src/core');
const N = require('../src/native/inventory');
const R = require('../src/core/menu');

const reg = require('prismarine-registry')('1.21.1');
const items = N.itemsOf(reg);
const rng = (a) => () => { a = (a + 0x6d2b79f5) | 0; let x = Math.imul(a ^ (a >>> 15), 1 | a); x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x; return ((x ^ (x >>> 14)) >>> 0) / 4294967296; };
const rand = rng(1201);
const ri = (n) => Math.floor(rand() * n);
const pick = (arr) => arr[ri(arr.length)];

const NAMES = ['dirt', 'dirt', 'stone', 'cobblestone', 'sand', 'coal', 'oak_planks', 'bucket', 'lava_bucket', 'iron_boots', 'iron_helmet', 'diamond_chestplate', 'iron_leggings', 'elytra', 'shield', 'carved_pumpkin',
    'white_shulker_box', 'oak_log', 'diamond_sword', 'ender_pearl', 'egg', 'beef', 'iron_ore', 'raw_iron', 'stick', 'oak_door', 'iron_door', 'stone_slab', 'oak_slab', 'torch'];
const COMPS = ['', '', '', '{"a":1}', '{"b":2}'];
let wireId = 0;
function stack() {
    const name = pick(NAMES), s = items.stack(name, 1, pick(COMPS)), max = items.maxStack(s);
    const r = rand();
    s.count = r < 0.03 ? 0 : r < 0.08 ? 1 + ri(99) : r < 0.5 ? 1 + ri(max) : r < 0.7 ? max : 1 + ri(Math.min(max, 5));
    if (rand() < 0.05) s.maxStack = pick([1, 16, 64, 99]);
    if (rand() < 0.2) s.wire = { w: wireId++ };
    return s;
}
const TYPES = ['inventory', 'crafting', 'furnace', 'smoker', 'blast_furnace', 'shulker_box', 'hopper', 'generic_3x3', 'dispenser', 'generic_9x1', 'generic_9x2', 'generic_9x3', 'generic_9x4', 'generic_9x5', 'generic_9x6'];
const OPTS = [{}, {}, { isFuel: (n) => /coal|stick|log/.test(n), smeltable: (n) => /ore|raw_|beef|sand/.test(n) }];
function menus() {
    const type = pick(TYPES), o = pick(OPTS), probe = new N.Menu(type, items, [], o), fill = rand();
    const stacks = [];
    for (let i = 0; i < probe.size; i++) stacks.push(rand() < fill ? stack() : null);
    // the constructor drops zero-count stacks (copy of an empty one); put them back, as the protocol's updates can leave them
    const mk = (rust) => { const m = new N.Menu(type, items, stacks, { ...o, rust }); for (let i = 0; i < stacks.length; i++) m.slots[i] = stacks[i] ? { ...stacks[i] } : null; return m; };
    const a = mk(false), b = mk(true);
    const c = rand() < 0.4 ? stack() : null;
    if (c) { a.carried = N.copy(c, c.count); b.carried = N.copy(c, c.count); }
    if (rand() < 0.2) { const h = stack(); a.offhand = N.copy(h, h.count); b.offhand = N.copy(h, h.count); }
    return [a, b, type];
}
/** One random click: [slot, button, mode]; a drag is three of them. */
function click(m) {
    const size = m.size, slot = () => (rand() < 0.05 ? -999 : rand() < 0.02 ? size + ri(3) : rand() < 0.02 ? -1 : ri(size));
    const r = rand();
    if (r < 0.34) return [[slot(), ri(2), 0]];
    if (r < 0.52) return [[slot(), ri(2), 1]];
    if (r < 0.64) return [[slot(), pick([0, 1, 2, 3, 4, 5, 6, 7, 8, 40, 40, 9]), 2]];
    if (r < 0.68) return [[slot(), ri(3), 3]];
    if (r < 0.76) return [[slot(), ri(2), 4]];
    if (r < 0.84) return [[slot(), ri(2), 6]];
    if (r < 0.88) return [[slot(), ri(2), pick([0, 1, 2, 4, 6])]];
    const type = pick([0, 0, 1, 1, 2]), out = [[-999, type << 2, 5]];
    for (let k = ri(6); k >= 0; k--) out.push([slot(), type << 2 | 1, 5]);
    if (rand() < 0.9) out.push([-999, type << 2 | 2, 5]);
    if (rand() < 0.05) out.splice(1 + ri(out.length), 0, [slot(), ri(8), 5]);
    return out;
}
const state = (m) => ({ slots: m.slots, carried: m.carried, offhand: m.offhand, drops: m.drops, qc: m.qc });

let n = 0;
const t = (name, f) => { f(); n++; console.log(`ok - ${name}`); };
const TOTAL = Number(process.env.MENU_CLICKS || 60000);

t(`${TOTAL} random clicks over random menus of every layout: identical slots, carried stack, off hand, drag state and drops after every click`, () => {
    const f0 = R.stats.fallbacks, c0 = R.stats.calls;
    let done = 0, menusN = 0;
    const kinds = {};
    while (done < TOTAL) {
        const [a, b, type] = menus(); menusN++;
        for (let k = 0; k < 14 && done < TOTAL; k++) {
            for (const [s, bt, md] of click(a)) {
                // the JS one is the oracle; the stacks keep their `wire` objects, so deepStrictEqual also checks that a result is built from the right source stack
                a.click(s, bt, md);
                b.click(s, bt, md);
                assert.deepStrictEqual(state(b), state(a), `${type} click ${s},${bt},${md} (menu ${menusN}, click ${k})`);
                done++;
                kinds[md] = (kinds[md] || 0) + 1;
            }
        }
    }
    assert.strictEqual(R.stats.fallbacks, f0, 'no fallback');
    assert.ok(R.stats.calls - c0 >= TOTAL, 'every click ran in Rust');
    assert.strictEqual(core.stats.traps, 0);
    console.log(`        (${done} clicks in ${menusN} menus; per mode ${JSON.stringify(kinds)})`);
});

t('a click sequence on one menu with the drag state kept between calls (carried through the wire, not remembered by Rust)', () => {
    const [a, b] = menus();
    a.carried = items.stack('dirt', 17); b.carried = N.copy(a.carried);
    for (const c of [[-999, 0, 5], [0, 1, 5], [1, 1, 5], [2, 1, 5], [-999, 2, 5]]) { a.click(...c); b.click(...c); assert.deepStrictEqual(state(b), state(a)); }
});

t('a menu that does not fit the layout falls back to JS and is counted', () => {
    const m = new N.Menu('generic_9x3', items, [], { rust: true });
    m.slots.length = 20;                       // not a chest of 27 + 36
    const f0 = R.stats.fallbacks;
    m.click(0, 0, 0);
    assert.strictEqual(R.stats.fallbacks, f0 + 1);
    const m2 = new N.Menu('generic_9x3', items, [items.stack('dirt', 3)], { rust: true });
    m2.click(0, 0, 0);
    assert.strictEqual(m2.carried.count, 3);
    assert.strictEqual(R.stats.fallbacks, f0 + 1);
});

t('the default is off; CORE_RUST_MENU / CORE_RUST switch the Windows client\'s menus (opts.rust overrides)', () => {
    const save = { ...process.env };
    delete process.env.CORE_RUST; delete process.env.CORE_RUST_MENU;
    const c0 = R.stats.calls;
    new N.Menu('hopper', items, [items.stack('dirt', 3)]).click(0, 0, 0);
    assert.strictEqual(R.stats.calls, c0, 'off by default');
    process.env.CORE_RUST_MENU = '1';
    new N.Menu('hopper', items, [items.stack('dirt', 3)]).click(0, 0, 0);
    assert.strictEqual(R.stats.calls, c0 + 1);
    process.env.CORE_RUST_MENU = '0'; process.env.CORE_RUST = '1';
    new N.Menu('hopper', items, [items.stack('dirt', 3)]).click(0, 0, 0);
    assert.strictEqual(R.stats.calls, c0 + 1);
    process.env = save;
});

t('speed: Rust against JS on the same clicks (printed)', () => {
    const run = (rust) => {
        const rr = rng(7); let acc = 0;
        const m = new N.Menu('generic_9x3', items, Array.from({ length: 63 }, (_, i) => (i % 3 ? items.stack('dirt', 1 + (i % 60)) : items.stack('stone', 20))), { rust });
        const t0 = process.hrtime.bigint();
        for (let i = 0; i < 100000; i++) { m.click(Math.floor(rr() * 63), Math.floor(rr() * 2), Math.floor(rr() * 2)); m.drops.length = 0; acc += m.slots[3] ? m.slots[3].count : 0; }
        return [Number(process.hrtime.bigint() - t0) / 1e6, acc];
    };
    run(true); run(false);
    const [rs, a] = run(true), [js, b] = run(false);
    assert.strictEqual(a, b);
    console.log(`        (rust ${rs.toFixed(0)} ms, js ${js.toFixed(0)} ms for 100000 clicks: ${(rs / 100).toFixed(2)} vs ${(js / 100).toFixed(2)} us per click)`);
});

console.log(`\n${n} core menu tests passed`);
