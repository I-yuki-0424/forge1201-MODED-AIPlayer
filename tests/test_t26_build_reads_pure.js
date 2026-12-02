'use strict';
// build_t reads its job through the work service (BOT-RUST-v1 section 8): the JS service's jobDetail({build}) gives the same values the harness read from the in-process
// BuildJob before (status, the ledger's status with its reset, history, result, the pit line, classify, leftover, items), wrapJob wraps a construct job up, and lib.js
// tempTable adds classified cells up exactly as temps.js table(cells).
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const lit = require('../src/work/jobs/litematic');
const { Target } = require('../src/build/target');
const { BuildJob } = require('../src/build/job');
const { TempLedger } = require('../src/build/temps');
const { buildDetail } = require('../src/work/service/construct');
const { ViewsPart } = require('../src/work/service/views');
const { WorkersPart } = require('../src/work/service/workers');
const { tempTable } = require('../scripts/t26/lib');

let seed = 7; const rnd = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };

// 1. tempTable == TempLedger.table over random ledgers (every cause, numbers and step names in the reasons)
for (let round = 0; round < 50; round++) {
    const L = new TempLedger(), cells = [];
    for (let i = 0; i < 40; i++) {
        const c = { x: Math.floor(rnd() * 9) - 4, y: 60 + Math.floor(rnd() * 4), z: Math.floor(rnd() * 9) - 4 }, k = `${c.x},${c.y},${c.z}`, r = rnd();
        const e = { k, ...c, item: 'pumpkin', how: ['pillar', 'bridge', 'seal'][i % 3], by: `B${i % 4}`, step: `s${i}-${Math.floor(rnd() * 99)}`, state: rnd() < 0.3 ? 'pending' : 'placed', keep: null, released: null, orphan: null, lastFail: null };
        if (r < 0.2) e.keep = `rule ${i}`; else if (r < 0.4) e.released = { at: 1, why: 'x' }; else if (r < 0.5) e.orphan = { why: `left at ${i}` }; else if (r < 0.6) { e.released = { at: 1, why: 'y' }; e.lastFail = `unreachable from ${i} 64 -${i}`; }
        if (rnd() < 0.15) L.hist.set(k, e); else L.map.set(k, e);
        cells.push(c);
    }
    cells.push({ x: 99, y: 99, z: 99 });
    assert.deepStrictEqual(tempTable(cells.map((c) => L.classify(c))), L.table(cells), `round ${round}`);
}

// 2. buildDetail over a real build job (the sorter cell placed at a corner)
const file = fs.readFileSync(path.join(__dirname, 'fixtures', 'sorter-cell.litematic'));
const placed = lit.place(lit.parse(file), { pos: { x: 10, y: 64, z: -20 }, rotation: 'NONE', mirror: 'NONE' }, { keepAir: true });
const build = new BuildJob(new Target(placed.bp, placed.origin), { log: () => {} });
const e1 = { k: '1,70,2', x: 1, y: 70, z: 2, item: 'pumpkin', how: 'pillar', by: 'Ba', step: 's1', state: 'placed', keep: null, released: null, orphan: null, lastFail: null };
build.ledger.map.set(e1.k, e1); build.ledger.hist.set('3,70,4', { ...e1, k: '3,70,4', x: 3, z: 4, item: 'dirt', state: 'removed' });
build.ledger.peak.set('Ba', 5); build.ledger.peakEver.set('Ba', 5); build.ledger.looseEver.set('Bb', 2);
const before = { status: build.status(), temps: build.ledger.status() };
const d = buildDetail(build, () => null, { reset: true, sinceMs: 60000, cells: [[1, 70, 2], [3, 70, 4], [0, 0, 0]], items: true, leftover: true });
assert.deepStrictEqual(d.status, before.status); assert.deepStrictEqual(d.temps, before.temps);
assert.strictEqual(build.ledger.peak.size, 0, 'reset: the peaks start a new period'); assert.strictEqual(build.ledger.peakEver.get('Ba'), 5);
assert.strictEqual(d.open, 1); assert.strictEqual(d.result, null); assert.strictEqual(d.history, build.history); assert.strictEqual(d.pit, null);
assert.deepStrictEqual(d.classified, [build.ledger.classify({ x: 1, y: 70, z: 2 }), build.ledger.classify({ x: 3, y: 70, z: 4 }), build.ledger.classify({ x: 0, y: 0, z: 0 })]);
assert.deepStrictEqual(d.items.sort(), ['dirt', 'pumpkin']); assert.deepStrictEqual(d.peakByBot, { Ba: 5 }); assert.deepStrictEqual(d.looseByBot, { Bb: 2 });
assert.deepStrictEqual(d.leftover, build.leftover(null)); assert.ok(d.pauses && typeof d.pauses.pauses === 'number');
// the pit line as build_t printed it: { round, done (the ledger's), units, stuck, leased, regionsDone }
build.pitRounds = 2; build.pitPhase = { done: true, impl: { ledger: { progress: () => ({ total: 4, done: 3, stuck: 1, leased: 0, regionsDone: 1 }) } } };
{ const P = build.pitPhase, g = P.impl.ledger.progress(); assert.strictEqual(JSON.stringify(buildDetail(build, () => null).pit), JSON.stringify({ round: build.pitRounds, done: P.done, units: g.total, done: g.done, stuck: g.stuck, leased: g.leased, regionsDone: g.regionsDone })); } // eslint-disable-line no-dupe-keys
build.pitPhase = null;

// 3. the service: jobDetail adds `build` only when asked (the page's response is unchanged); wrapJob wraps a construct job up whatever its state
const job = { id: 'j1', kind: 'construct', name: 'c', state: 'running', spec: {}, bots: new Set(), impl: { build, ledger: { progress: () => ({}), report: () => ({}), stuck: [], regions: new Map(), finished: () => false } } };
const svc = Object.assign(Object.create(ViewsPart.prototype), { jobs: new Map([['j1', job]]), bots: new Map(), _job: (id) => job, _jobBox: () => null });
assert.ok(!('build' in svc.jobDetail('j1')));
assert.deepStrictEqual(svc.jobDetail('j1', { build: true }).build.status, build.status());
let wrapped = 0; build.wrapUp = () => { wrapped++; };
assert.strictEqual(WorkersPart.prototype.wrapJob.call({ jobs: new Map([['j1', job]]) }, 'j1'), true); assert.strictEqual(wrapped, 1);
job.state = 'paused'; assert.strictEqual(WorkersPart.prototype.wrapJob.call({ jobs: new Map([['j1', job]]) }, 'j1'), true); assert.strictEqual(wrapped, 2);
console.log('t26 build reads: ok');
