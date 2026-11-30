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
    const palette = [{ name: 'minecraft:air', props: {} }, { name: 'minecraft:stone', props: {} }, { name: 'minecraft:piston_head', props: { facing: 'up', type: 'sticky', short: 'false' } }, { name: 'minecraft:spruce_trapdoor', props: { facing: 'east', half: 'top', open: 'true' } }, { name: 'minecraft:nether_portal', props: { axis: 'x' } }];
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
    for (let i = 0; i < 40; i++) job.tasks.set(`m${i}`, { k: `m${i}`, kind: 'place', i: -1, x: 100 + i, y: 64, z: 0 });          // more than a tail: the tail rule stays out of this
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
    // a portal's cell (lit by fire, never placed): b081ag6 left three portals unlit for a pumpkin inside each frame
    const t2 = new Target(spec([{ x: 2, y: 1, z: 2, s: 4 }]), O), job2 = new BuildJob(t2, {}); job2.stage = 'place';
    job2.addTemp({ x: 12, y: 65, z: 12 }, 'pillar', 'pit', 'pumpkin'); job2.ledger.observe({ x: 12, y: 65, z: 12 }, 'pumpkin'); job2.ledger.orphan('pit', 'left by the pit');
    job2._offerTemps(Date.now(), true);
    assert(job2.tasks.has('12,65,12') && job2.tasks.get('12,65,12').kind === 'untemp', 'the portal cell: untemp');
});

test('the quiet tail: cells waiting on parked cells bring the end round now, then the stage ends (negative controls: a big stage is no tail; progress keeps it)', () => {
    const t = new Target(spec(), O), job = new BuildJob(t, {}); job.stage = 'place'; job.buckets = new Map();
    const mk = (x, z) => ({ k: `${x},64,${z}`, kind: 'place', i: t.idx(x, 64, z), x, y: 64, z });
    const waiting = mk(10, 10), parked = mk(12, 12);
    job.tasks.set(waiting.k, waiting); job._park(parked, 'no stance (3 in range)');
    job.started = Date.now() - 10 * 60000; job.okAt = Date.now() - 1000;
    assert.strictEqual(job.exhausted(), false, 'negative control: something was done a second ago');
    job.okAt = Date.now() - 4 * 60000;
    assert.strictEqual(job.exhausted(), true);
    assert(job.tasks.has(parked.k) && !job.parked.has(parked.k) && job.rounds === 1, 'round 2: the parked cell is work again');
    // the rounds used up: the waiting cells are parked, the stage has nothing open
    job.rounds = 3; job.okAt = Date.now() - 4 * 60000; job._park(parked, 'no stance'); job.tasks.delete(parked.k);
    assert.strictEqual(job.exhausted(), true);
    assert(job.parked.has(waiting.k) && !job.tasks.has(waiting.k), 'the waiting cell is parked: the stage can end');
    // a stage of more than the tail is never parked by this rule (the first trips of a build are quiet too)
    const job2 = new BuildJob(t, {}); job2.stage = 'place'; job2.started = Date.now() - 10 * 60000; job2.okAt = Date.now() - 4 * 60000;
    for (let i = 0; i < 41; i++) job2.tasks.set(`k${i}`, { k: `k${i}`, kind: 'place', i: -1, x: 100 + i, y: 64, z: 0 });
    job2.rounds = 3; assert.strictEqual(job2.exhausted(), true); assert.strictEqual(job2.parked.size, 0, 'negative control: 41 open cells are no tail');
    // the prepare stage (the pit's) is never a quiet tail: b081ag7 used the end rounds at minute 0
    const job3 = new BuildJob(t, {}); job3.stage = 'prepare'; job3.started = Date.now() - 10 * 60000; job3.okAt = Date.now() - 4 * 60000;
    job3.tasks.set('c1', { k: 'c1', kind: 'clear', i: -1, x: 200, y: 64, z: 0 }); job3._park(mk(12, 12), 'no stance');
    assert.strictEqual(job3.exhausted(), true); assert.strictEqual(job3.rounds, 0, 'no round used in the prepare stage'); assert(job3.tasks.has('c1'), 'nothing parked');
});

test('the build is not finished while a temporary block stands: its parked untemp comes back, up to the temp rounds (negative control: none standing, finished at once)', () => {
    const t = new Target(spec(), O), job = new BuildJob(t, {}); job.stage = 'settle'; job.buckets = new Map();
    const c = { x: 12, y: 66, z: 12 }; job.addTemp(c, 'pillar', 'pit', 'pumpkin'); job.ledger.observe(c, 'pumpkin'); job.ledger.orphan('pit', 'left by the pit');
    job._offerTemps(Date.now(), true); const tk = job.tasks.get('12,66,12'); job._park(tk, 'no stance (40 in range)'); job.tasks.delete(tk.k);
    const sv = { right: 1, dynamic: 0 };
    job._finish(sv);
    assert(!job.done && job.tempRounds === 1 && job.tasks.has('12,66,12') && job.endgame, 'not done: the untemp is work again, stances may build up');
    assert.strictEqual(job.stage, 'survey');
    for (let i = 0; i < 8 && !job.done; i++) { job._park(job.tasks.get('12,66,12') || tk, 'no stance'); job.tasks.delete('12,66,12'); job._finish(sv); }
    assert.strictEqual(job.tempRounds, 3);
    assert(job.done, 'after the temp rounds the build ends (reporting what is left)');
    const job2 = new BuildJob(t, {}); job2.stage = 'settle'; job2._finish(sv);
    assert(job2.done && job2.result.ok, 'negative control: nothing standing, finished at once');
});

test('an idle holder does not keep items for the cells near it; a placing one does (b081ai2: 12 repeaters kept by idle bots, the asker found the store empty)', () => {
    const t = new Target(spec(), O), job = new BuildJob(t, {}); job.stage = 'place';
    job.tasks.set('11,64,11', { k: '11,64,11', kind: 'place', i: t.idx(11, 64, 11), x: 11, y: 64, z: 11 });
    const { Pool } = require('../src/build/pool'), pool = new Pool(job);
    const bot = { entity: { position: { x: 11.5, y: 65, z: 12.5, floored() { return { x: 11, y: 65, z: 12 }; } } } };
    pool.join('h', bot);
    assert.deepStrictEqual(pool.keeps('h'), {}, 'idle: nothing kept for cells near it');
    job.record('h').ok.push(Date.now()); pool.cache.clear();
    assert.deepStrictEqual(pool.keeps('h'), { stone: 1 }, 'negative control: placing, it keeps the items of the cells near it');
});

(async () => { for (const [name, fn] of queue) { await fn(); n++; console.log(`  ok ${name}`); } console.log(`test_build_stall_pure: ${n} passed`); })().catch((e) => { console.error(e); process.exit(1); });
