'use strict';
// The causes of b081ae5's unfinished end (Fabric 1.21.1 world 5, iron-farm-34, 270 min, 46 wrong cells, 15 pumpkins): a scaffold task whose block already stood held the place stage
// for 98 minutes (no survey, no end rounds), cells dug by escapes were never put back, a pit pillar in a piston head's cell was never offered, and the scaffold of a block another
// claim placed was never served. Each rule has a negative control.
const assert = require('assert');
const { Target } = require('../src/build/target');
const { BuildJob } = require('../src/build/job');

let n = 0;
const queue = [];
const test = (name, fn) => queue.push([name, fn]);

function spec(extra = []) {
    const palette = [{ name: 'minecraft:air', props: {} }, { name: 'minecraft:stone', props: {} }, { name: 'minecraft:piston_head', props: { facing: 'up', type: 'sticky', short: 'false' } }, { name: 'minecraft:spruce_trapdoor', props: { facing: 'east', half: 'top', open: 'true' } }];
    const blocks = []; for (let x = 0; x < 3; x++) for (let z = 0; z < 3; z++) { blocks.push({ x, y: 0, z, s: 1 }); blocks.push({ x, y: 1, z, s: 0 }); blocks.push({ x, y: 2, z, s: 0 }); }
    for (const b of extra) { const i = blocks.findIndex((q) => q.x === b.x && q.y === b.y && q.z === b.z); blocks[i] = b; }
    return { size: [3, 3, 3], palette, blocks };
}
const O = { x: 10, y: 64, z: 10 };

test('a scaffold task whose block stands holds no stage: the place stage is exhausted (negative control: its block still to place holds it)', () => {
    const t = new Target(spec(), O), job = new BuildJob(t, {}); job.stage = 'place'; job.buckets = new Map();
    const seed = { k: '11,64,11', kind: 'place', i: t.idx(11, 64, 11), x: 11, y: 64, z: 11 };
    job.tasks.set(seed.k, seed);
    assert(job._scaffoldFor(seed));
    assert.strictEqual(job.exhausted(), false, 'negative control: the block and its scaffold are work');
    job.report('b', [{ tk: seed, ok: true }]);          // another bot placed the block from another face
    assert(![...job.tasks.values()].some((q) => q.kind === 'scaffold'), 'the unplaced scaffold task goes with its block');
    assert.strictEqual(job.exhausted(), true);
    // a scaffold task left over by any other path (its block gone from the list) does not hold the stage either
    const job2 = new BuildJob(t, {}); job2.stage = 'place';
    job2.tasks.set('12,65,12', { k: '12,65,12', kind: 'scaffold', i: -1, x: 12, y: 65, z: 12, for: '12,64,12' });
    assert.strictEqual(job2.exhausted(), true);
    job2.tasks.set('12,64,12', { k: '12,64,12', kind: 'place', i: t.idx(12, 64, 12), x: 12, y: 64, z: 12 });
    assert.strictEqual(job2.exhausted(), false, 'negative control: its block is still to place');
});

test('nothing done by anybody for the no-progress time with tasks left and none claimed: surveyed again (negative control: recent progress, or a claim held)', () => {
    const t = new Target(spec(), O), job = new BuildJob(t, {}); job.stage = 'place';
    job.tasks.set('11,64,11', { k: '11,64,11', kind: 'place', i: t.idx(11, 64, 11), x: 11, y: 64, z: 11 });
    job.started = Date.now() - 10 * 60000; job.okAt = Date.now() - 10000;
    assert.strictEqual(job.exhausted(), false, 'negative control: something was done 10 s ago');
    job.okAt = Date.now() - 4 * 60000;
    assert.strictEqual(job.exhausted(), true, 'four quiet minutes: a survey');
    job.claims.set('11,64,11', 'a');
    assert.strictEqual(job.exhausted(), false, 'negative control: a bot is at it');
    job.claims.clear(); job.surveyAt = Date.now();
    assert.strictEqual(job.exhausted(), false, 'a survey just ran: the quiet time counts from it');
});

test('a built block dug by any dig of the crew is a place task again at once (negative controls: another block, an air cell, a task already there)', () => {
    const t = new Target(spec([{ x: 1, y: 1, z: 1, s: 3 }]), O), job = new BuildJob(t, {}); job.stage = 'place'; job.buckets = new Map();
    assert.strictEqual(job.reopen({ x: 11, y: 65, z: 11 }, 'spruce_trapdoor'), true);
    assert.strictEqual(job.tasks.get('11,65,11').kind, 'place');
    assert.strictEqual(job.reopen({ x: 11, y: 65, z: 11 }, 'spruce_trapdoor'), false, 'once');
    assert.strictEqual(job.reopen({ x: 10, y: 64, z: 10 }, 'pumpkin'), false, 'negative control: a block that is not the cell\'s (a temporary block, rubble)');
    assert.strictEqual(job.reopen({ x: 10, y: 66, z: 10 }, 'pumpkin'), false, 'negative control: a cell to stay empty');
    assert.strictEqual(job.reopen({ x: 40, y: 64, z: 10 }, 'stone'), false, 'negative control: outside the box');
    // the mover reports every block it breaks to the rules (move.js dig -> onDug)
    const { Mover } = require('../src/build/move');
    let got = null; const m = Object.create(Mover.prototype); m.rules = { onDug: (c, nm) => { got = [c, nm]; } }; m.note = () => {};
    const w = new Map([['11,65,11', 'spruce_trapdoor']]);
    m.bot = { blockAt: (p) => { const nm = w.get(`${p.x},${p.y},${p.z}`) || 'air'; return { name: nm, boundingBox: nm === 'air' ? 'empty' : 'block' }; }, heldItem: null, inventory: { items: () => [] }, dig: async (b) => { w.delete(`${b.name === 'spruce_trapdoor' ? '11,65,11' : ''}`); }, equip: async () => {}, unequip: async () => {} };
    return m.dig({ x: 11, y: 65, z: 11 }, { tool: null }).then((ok) => { assert(ok); assert.deepStrictEqual(got, [{ x: 11, y: 65, z: 11 }, 'spruce_trapdoor']); });
});

test('a temporary block in a piston head\'s cell is offered (negative control: a cell the crew places keeps its own place task)', () => {
    const t = new Target(spec([{ x: 1, y: 1, z: 1, s: 2 }]), O), job = new BuildJob(t, {}); job.stage = 'place';
    for (const c of [{ x: 11, y: 65, z: 11 }, { x: 11, y: 64, z: 11 }]) { job.addTemp(c, 'pillar', 'pit', 'pumpkin'); job.ledger.observe(c, 'pumpkin'); }
    job.ledger.orphan('pit', 'left by the pit');
    job._offerTemps(Date.now(), true);
    assert(job.tasks.has('11,65,11') && job.tasks.get('11,65,11').kind === 'untemp', 'the head\'s cell: untemp');
    assert(!job.tasks.has('11,64,11'), 'negative control: a stone cell is not an untemp task (its place task digs it)');
});

(async () => { for (const [name, fn] of queue) { await fn(); n++; console.log(`  ok ${name}`); } console.log(`test_build_stall_pure: ${n} passed`); })().catch((e) => { console.error(e); process.exit(1); });
