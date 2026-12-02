// mine_b's grader (scripts/t26/fixtures_kept.js, orchestrator ruling 2026-11-28): a cell `mine` refuses by rule (skills/commands/block.js refusal) is "kept", not dirty.
// The rule is the action layer's own, through the same per-bot fixture option the work service sets (service/bots.js -> library.isFixture).
// Since TASK-20261201-087 the names come from the SERVER (serverNameAt: `execute if block` over RCON, docs/proposed/bot-rust/test-reads.md): tested here against a fake server.
const assert = require('assert');
const { fixturesKept, serverNameAt, BOXES, COLOURS } = require('../scripts/t26/fixtures_kept');
const { refusal } = require('../src/skills/commands/block');
const opts = require('../src/skills/options'), fx = require('../src/skills/fixtures');
async function test(name, fn) { console.log(`--- test: ${name} ---`); await fn(); console.log('[OK]'); }

const placed = new Set();
const bot = {}; opts.configure(bot, { fixture: (n, x, y, z) => !placed.has(`${x},${y},${z}`) && (fx.isBox(n) || fx.isBed(n)) });
const refuse = (c, n) => !!refusal(bot, c, n);
const box = { x0: 0, z0: 0, x1: 3, z1: 3 };
const world = (cells) => (x, y, z) => (cells[`${x},${y},${z}`] !== undefined ? cells[`${x},${y},${z}`] : 'air');

/** A fake server: `execute if block x y z <id>` answered from a cell map ('unloaded' -> the server's refusal), counting the commands. */
function fakeServer(cells) {
    const tags = { '#minecraft:air': (n) => /^(air|cave_air|void_air)$/.test(n), '#minecraft:shulker_boxes': (n) => /shulker_box$/.test(n), '#minecraft:beds': (n) => /_bed$/.test(n) };
    const srv = { n: 0, async cmd(c) {
        srv.n++;
        const m = /^execute if block (-?\d+) (-?\d+) (-?\d+) (\S+)$/.exec(c); assert.ok(m, `an unexpected command: ${c}`);
        const n = cells[`${m[1]},${m[2]},${m[3]}`] === undefined ? 'air' : cells[`${m[1]},${m[2]},${m[3]}`];
        if (n === 'unloaded') return 'That position is not loaded';
        const id = m[4], ok = tags[id] ? tags[id](n) : id === `minecraft:${n}`;
        return ok ? 'Test passed' : 'Test failed';
    } };
    return srv;
}

(async () => {
    await test('a layer whose only block is a natural chest (or a loot barrel) is clean, the chest is listed as kept (mbc075k w3: 4 layers dirty for one chest)', async () => {
        const r = await fixturesKept([-15, -14], box, world({ '1,-15,2': 'minecraft:chest', '2,-14,1': 'barrel', '0,-14,0': 'cave_air' }), refuse);
        assert.deepStrictEqual(r.dirty, []); assert.deepStrictEqual(r.fixtures, [[1, -15, 2, 'chest'], [2, -14, 1, 'barrel']]);
    });
    await test('negative controls: stone or water beside the chest keeps the layer dirty; a chest the bot placed itself is no fixture; an unloaded cell is no judgement', async () => {
        assert.deepStrictEqual((await fixturesKept([5], box, world({ '1,5,2': 'chest', '3,5,3': 'stone' }), refuse)).dirty, [5]);
        assert.deepStrictEqual((await fixturesKept([5], box, world({ '0,5,0': 'water' }), refuse)).dirty, [5]);
        placed.add('1,6,2'); assert.deepStrictEqual((await fixturesKept([6], box, world({ '1,6,2': 'chest' }), refuse)).dirty, [6], 'its own chest it must take away');
        assert.deepStrictEqual((await fixturesKept([7], box, (x, y, z) => (x === 2 ? null : 'air'), refuse)).dirty, [7]);
    });
    await test('a pit worker outside its work area: the cell is refused (outside the work area) and kept, as mine would leave it', async () => {
        const w = { __mineBox: { x0: 10, x1: 20, z0: 10, z1: 20, top: 60, bottom: 0 } }; opts.configure(w, { fixture: () => false });
        assert.deepStrictEqual((await fixturesKept([1], box, world({ '0,1,0': 'stone' }), (c, n) => !!refusal(w, c, n))).fixtures, [[0, 1, 0, 'stone']]);
    });
    await test('serverNameAt: the same verdicts from the server as from the bot (air tag, every box and bed name, other, unloaded), and what it costs', async () => {
        const cells = { '1,-15,2': 'chest', '2,-14,1': 'barrel', '0,-14,0': 'cave_air', '3,-14,3': 'red_bed', '1,-13,1': 'purple_shulker_box', '2,-13,2': 'shulker_box', '0,-12,0': 'stone', '3,-12,0': 'trapped_chest', '2,-11,2': 'unloaded' };
        const S = fakeServer(cells), at = serverNameAt((c) => S.cmd(c));
        assert.strictEqual(await at(0, 0, 0), 'air'); assert.strictEqual(S.n, 1, 'air costs one command');
        assert.strictEqual(await at(0, -14, 0), 'air', 'cave_air is in the tag');
        for (const [k, want] of [['1,-15,2', 'chest'], ['2,-14,1', 'barrel'], ['3,-14,3', 'red_bed'], ['1,-13,1', 'purple_shulker_box'], ['2,-13,2', 'shulker_box'], ['0,-12,0', 'other'], ['3,-12,0', 'trapped_chest']]) {
            const [x, y, z] = k.split(',').map(Number); assert.strictEqual(await at(x, y, z), want, k);
        }
        assert.strictEqual(await at(2, -11, 2), null, 'an unloaded cell is null, not air');
        assert.ok(BOXES.length === 5 && COLOURS.length === 16);
        // the same layers as the bot-read test above, now through the server's names: identical verdicts
        for (const [layers, cs, want] of [[[-15, -14], { '1,-15,2': 'chest', '2,-14,1': 'barrel', '0,-14,0': 'cave_air' }, { dirty: [], fixtures: [[1, -15, 2, 'chest'], [2, -14, 1, 'barrel']] }], [[5], { '1,5,2': 'chest', '3,5,3': 'stone' }, { dirty: [5], fixtures: [] }], [[5], { '0,5,0': 'water' }, { dirty: [5], fixtures: [] }], [[7], { '2,7,0': 'unloaded' }, { dirty: [7], fixtures: [] }]]) {
            const s2 = fakeServer(cs);
            assert.deepStrictEqual(await fixturesKept(layers, box, serverNameAt((c) => s2.cmd(c)), refuse), want);
            assert.deepStrictEqual(await fixturesKept(layers, box, world(Object.fromEntries(Object.entries(cs).map(([k, v]) => [k, v === 'unloaded' ? null : v]))), refuse), want, 'the bot-read answer is the same');
        }
    });
    console.log('fixtures kept: all tests passed');
})().catch((e) => { console.error(e); process.exit(1); });
