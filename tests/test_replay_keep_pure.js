'use strict';
// Which server replays of the test worlds are kept (src/debug/replay_keep.js, TASK-20261130-086): the best run per test, the two newest passing CI runs of the pit and the movement tests,
// a disk cap, the verdict of a report, the zip check. Each rule with its negative control: a worse run is not kept, a control or a run without a report is never kept, a failing CI run is not
// kept, a CI test outside the two groups is not kept, a CI run never displaces the best non-CI run, the cap removes strays before kept files.
const assert = require('assert');
const K = require('../src/debug/replay_keep');

const GB = 1024 ** 3;
let clock = 1e12;
const run = (o = {}) => {
    const r = { test: 'move_a', run: 'r1', world: 1, seed: '5', control: null, date: (clock += 1000), verdict: 'pass', passed: 4, total: 4, rate: 1, wrong: null, score: null, ...o };
    if (!r.files) r.files = [{ name: K.fileName(r.test, r.run, r.world, 'Bot'), size: o.size || 1000, sha256: 'x' }];
    return r;
};
const names = (ix) => ix.entries.map((e) => `${e.kind}:${e.test}:${e.run}`).sort();

// --- summarize: the verdict from a reporter's JSON
assert.deepStrictEqual(K.summarize({ test: 'move_a', trials: [{ ok: true }, { ok: true }, { ok: true }, { ok: true }] }).verdict, 'pass');
assert.strictEqual(K.summarize({ test: 'move_a', trials: [{ ok: true }, { ok: true }, { ok: true }, { ok: false }] }).verdict, 'fail', 'move_a needs 100 %');
assert.strictEqual(K.summarize({ test: 'mine_a', trials: [{ ok: true }, { ok: true }, { ok: true }, { ok: false }] }).verdict, 'fail', 'mine_a needs 90 %: 3/4 fails');
assert.strictEqual(K.summarize({ test: 'move_b', trials: [{ ok: true }, { ok: true }, { ok: true }, { ok: true }, { ok: false }] }).verdict, 'pass', 'move_b needs 80 %');
assert.strictEqual(K.summarize({ test: 'x', trials: [] }).verdict, 'fail', 'no trial is no pass');
assert.strictEqual(K.summarize(null).verdict, 'none');
assert.strictEqual(K.summarize({ test: 'place_c', trials: [{ ok: false, detail: { wrong: 7 } }, { ok: false, detail: { wrong: 3 } }] }).wrong, 10, 'wrong cells summed over trials');

// --- better: pass > fail, then rate, then fewer wrong, then score, then newer
assert.ok(K.better(run(), run({ verdict: 'fail', passed: 3, rate: 0.75 })));
assert.ok(!K.better(run({ verdict: 'fail', passed: 3, rate: 0.75 }), run()), 'a failing run never beats a passing one');
assert.ok(K.better(run({ verdict: 'fail', passed: 3, rate: 0.75 }), run({ verdict: 'fail', passed: 1, rate: 0.25 })));
assert.ok(K.better(run({ verdict: 'fail', rate: 0, wrong: 5 }), run({ verdict: 'fail', rate: 0, wrong: 50 })), 'fewer wrong cells');
assert.ok(!K.better(run({ verdict: 'fail', rate: 0, wrong: 50 }), run({ verdict: 'fail', rate: 0, wrong: 5 })));
assert.ok(K.better(run({ score: 9 }), run({ score: 1 })));

// --- best per test: the first is kept, a worse one is deleted, a better one replaces the old
let ix = { v: 1, entries: [] };
let d = K.decide(ix, run({ run: 'a', verdict: 'fail', passed: 2, rate: 0.5 }), [], clock);
assert.ok(d.kept && d.remove.length === 0); ix = d.index;
d = K.decide(ix, run({ run: 'b', verdict: 'fail', passed: 1, rate: 0.25 }), [], clock);
assert.ok(!d.kept, 'a worse run is not kept'); assert.deepStrictEqual(d.remove, [K.fileName('move_a', 'b', 1, 'Bot')]); assert.deepStrictEqual(names(d.index), ['best:move_a:a']); ix = d.index;
d = K.decide(ix, run({ run: 'c' }), [], clock);
assert.ok(d.kept, 'a passing run replaces a failing one'); assert.deepStrictEqual(d.remove, [K.fileName('move_a', 'a', 1, 'Bot')]); assert.deepStrictEqual(names(d.index), ['best:move_a:c']); ix = d.index;
d = K.decide(ix, run({ run: 'd', test: 'mine_b' }), [], clock);
assert.ok(d.kept, 'another test has its own best'); assert.deepStrictEqual(names(d.index), ['best:mine_b:d', 'best:move_a:c']); ix = d.index;
d = K.decide(ix, run({ run: 'e' }), [], clock);
assert.ok(d.kept, 'equal verdict and rate: the newer run'); assert.deepStrictEqual(d.remove, [K.fileName('move_a', 'c', 1, 'Bot')]); ix = d.index;

// --- never kept: a negative control, a run without a report
d = K.decide(ix, run({ run: 'f', control: 'noop', date: clock + 1e6 }), [], clock);
assert.ok(!d.kept); assert.strictEqual(d.remove.length, 1); assert.deepStrictEqual(names(d.index), names(ix), 'a control changes nothing');
d = K.decide(ix, run({ run: 'g', verdict: 'none', passed: 0, total: 0, rate: 0 }), [], clock);
assert.ok(!d.kept && d.remove.length === 1, 'no report, no keep');

// --- CI: the two newest passing runs per group (pit, move); failing and other tests deleted; never mixed with the best
let ci = { v: 1, entries: [] };
for (const [r, t] of [['ci-1-fixed', 'mine_b'], ['ci-2-fixed', 'mine_b'], ['ci-3-random', 'mine_b']]) { d = K.decide(ci, run({ run: r, test: t, world: 9 }), [], clock); ci = d.index; }
assert.deepStrictEqual(names(ci), ['ci:mine_b:ci-2-fixed', 'ci:mine_b:ci-3-random'], 'the two newest pit runs');
assert.deepStrictEqual(d.remove, [K.fileName('mine_b', 'ci-1-fixed', 9, 'Bot')]);
d = K.decide(ci, run({ run: 'ci-4-fixed', test: 'move_b', world: 9 }), [], clock); ci = d.index;
d = K.decide(ci, run({ run: 'ci-4-fixed', test: 'move_a', world: 9 }), [], clock); ci = d.index;
d = K.decide(ci, run({ run: 'ci-5-fixed', test: 'move_a', world: 9 }), [], clock); ci = d.index;
assert.deepStrictEqual(names(ci).filter((n) => /move/.test(n)), ['ci:move_a:ci-4-fixed', 'ci:move_a:ci-5-fixed'], 'move_a and move_b share the movement group');
d = K.decide(ci, run({ run: 'ci-6-fixed', test: 'mine_b', world: 9, verdict: 'fail', passed: 0, rate: 0 }), [], clock);
assert.ok(!d.kept && d.remove.length === 1, 'a failing CI run is not kept'); assert.deepStrictEqual(names(d.index), names(ci));
d = K.decide(ci, run({ run: 'ci-7-fixed', test: 'place_a', world: 9 }), [], clock);
assert.ok(!d.kept && d.remove.length === 1, 'CI keeps only the pit and movement groups');
d = K.decide({ v: 1, entries: [...ix.entries, ...ci.entries] }, run({ run: 'ci-8-fixed', test: 'move_a', world: 9 }), [], clock);
assert.ok(d.index.entries.some((e) => e.kind === 'best' && e.test === 'move_a' && e.run === 'e'), 'a CI run never displaces the best non-CI run');
assert.ok(K.isCi('ci-1129-0100-abcdef12-fixed') && !K.isCi('pa-b') && !K.isCi('xci-1'));

// --- the disk cap: strays (oldest first) before kept entries; old strays go in any case
const big = { v: 1, entries: [run({ run: 'old', test: 'place_b', size: 8 * GB, date: 1 }), run({ run: 'mid', test: 'mine_a', size: 8 * GB, date: 2 })].map((e) => ({ ...e, kind: 'best' })) };
const strays = [{ name: 'raw/w1/players/A/x.mcpr', size: 3 * GB, date: clock - 1000 }, { name: 'lost.mcpr', size: 1 * GB, date: clock - 2000 }, { name: 'ancient.mcpr', size: 1, date: clock - 7 * 3600e3 }];
d = K.decide(big, run({ run: 'new', test: 'move_b', size: 2 * GB }), strays, clock);
assert.ok(d.remove.includes('ancient.mcpr'), 'a stray older than 6 h goes');
assert.ok(d.remove.includes('lost.mcpr') && d.remove.includes('raw/w1/players/A/x.mcpr'), 'the cap removes strays first');
assert.ok(d.kept && !d.remove.some((n) => /-(old|mid)-/.test(n)), `18 GB of kept files fit under 20 GB: none removed (${d.remove})`);
d = K.decide(big, run({ run: 'new', test: 'move_b', size: 6 * GB }), [], clock);
// over the cap with nothing but each test's best: nothing of them goes, the folder stays over the cap (owner 2026-11-30: never no replay left); the old rule removed place_b's best
assert.ok(d.kept && !d.remove.some((n) => /-(old|mid|new)-/.test(n)), `a test's best is never removed by the cap (${d.remove})`);
assert.ok(d.over && d.totalBytes > K.DEFAULTS.capBytes, 'over the cap, and said so');
// older CI replays of a group do go (oldest first) while the group's newest stays
const cis = { v: 1, entries: [1, 2, 3].map((k) => ({ ...run({ run: `ci-1130-010${k}-abcdef12-fixed`, test: 'mine_b', size: 8 * GB, date: k }), kind: 'ci', group: 'pit' })) };
d = K.decide(cis, run({ run: 'x', test: 'place_b', size: 1 * GB }), [], clock);
assert.ok(d.remove.some((n) => /ci-1130-0101/.test(n)) && !d.remove.some((n) => /ci-1130-0103/.test(n)), `the oldest CI replay goes, the newest stays (${d.remove})`);
assert.ok(d.totalBytes <= K.DEFAULTS.capBytes);

// --- names are file-name safe
assert.strictEqual(K.fileName('move_a', 'r/../x y', 3, 'MvE3', 1), 'move_a-r_.._x_y-w3-MvE3-1.mcpr');
assert.ok(!/[/ ]/.test(K.fileName('../../etc', '..', 1, 'a/b')));

// --- zip check: a replay holds metaData.json and recording.tmcpr; a truncated or foreign file is not one
function zip(files) {
    const parts = [], cd = []; let off = 0;
    for (const n of files) {
        const nb = Buffer.from(n), data = Buffer.from('data');
        const lh = Buffer.alloc(30); lh.writeUInt32LE(0x04034b50, 0); lh.writeUInt16LE(nb.length, 26); lh.writeUInt32LE(data.length, 18); lh.writeUInt32LE(data.length, 22);
        parts.push(lh, nb, data);
        const ch = Buffer.alloc(46); ch.writeUInt32LE(0x02014b50, 0); ch.writeUInt16LE(nb.length, 28); ch.writeUInt32LE(off, 42); cd.push(ch, nb);
        off += 30 + nb.length + data.length;
    }
    const cdb = Buffer.concat(cd), e = Buffer.alloc(22); e.writeUInt32LE(0x06054b50, 0); e.writeUInt16LE(files.length, 8); e.writeUInt16LE(files.length, 10); e.writeUInt32LE(cdb.length, 12); e.writeUInt32LE(off, 16);
    return Buffer.concat([...parts, cdb, e]);
}
const good = zip(['metaData.json', 'recording.tmcpr', 'markers.json']);
assert.deepStrictEqual(K.zipNames(good), ['metaData.json', 'recording.tmcpr', 'markers.json']);
assert.ok(K.validReplay(K.zipNames(good)));
assert.ok(!K.validReplay(K.zipNames(zip(['metaData.json']))), 'no recording.tmcpr');
assert.strictEqual(K.zipNames(good.subarray(0, good.length - 10)), null, 'truncated: no end record');
assert.strictEqual(K.zipNames(Buffer.from('not a zip at all, just text '.repeat(4))), null);
assert.strictEqual(K.zipNames(good.subarray(good.length - 30), good.length), null, 'a tail that does not reach the central directory says so (null), the caller reads more');

// REPLAY_PIN: a pinned run is kept whatever its verdict, does not compete with the best run, is not replaced by a later better run and survives the disk cap; a pinned control is still dropped
{
    const pinned = run({ test: 'build_t', run: 'farm', verdict: 'fail', passed: 0, total: 1, rate: 0, wrong: 60, pin: 'video', size: 5 * GB });
    let d = K.decide({ v: 1, entries: [] }, pinned, [], clock);
    assert.ok(d.kept && d.remove.length === 0, 'a failing pinned run is kept');
    d = K.decide(d.index, run({ test: 'build_t', run: 'small', verdict: 'pass', passed: 1, total: 1, rate: 1 }), [], clock);
    assert.deepStrictEqual(names(d.index), ['best:build_t:small', 'pin:build_t:farm'], 'a later passing run is kept beside the pin, not instead of it');
    d = K.decide(d.index, run({ test: 'build_t', run: 'later', verdict: 'fail', passed: 0, total: 1, rate: 0, wrong: 1 }), [], clock, { capBytes: 1 * GB });
    assert.ok(d.index.entries.some((e) => e.kind === 'pin'), 'the cap never removes a pin');
    assert.ok(!K.decide({ v: 1, entries: [] }, run({ pin: 'video', control: 'noop' }), [], clock).kept, 'a pinned negative control is not kept');
    assert.ok(K.decide({ v: 1, entries: [] }, run({ pin: 'video', verdict: 'none' }), [], clock).kept, 'a pinned run without a report is kept (its replay is the point)');
}

console.log('test_replay_keep_pure: all passed');
