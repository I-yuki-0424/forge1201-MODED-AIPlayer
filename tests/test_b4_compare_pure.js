'use strict';
// B4, live CI next to simulated CI (scripts/ci/b4.js, TASK-20261208-094 unit b4tool) on small extracts of real runs (tests/fixtures/b4: only the keys b4.js reads).
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path');
const { spawnSync } = require('child_process');
const B4 = require('../scripts/ci/b4');

const FIX = path.join(__dirname, 'fixtures', 'b4');
const load = (d) => B4.loadRun(path.join(FIX, d));
const cli = (...a) => spawnSync(process.execPath, [path.join(__dirname, '..', 'scripts/ci/b4.js'), ...a], { encoding: 'utf8' });

// 1. the A4 pairs: build_ci live 781 / 774 wrong cells, simulated 727; the same verdict on the same seed
for (const [real, sim, want] of [
    ['ci-1207-1752-71a97106-a4-first', 'simci-1207-1456-efc89f5f-a2-int', { wrong: 781, deaths: 2, contentsWrong: 22, tempsLeft: 1, tempsPlaced: 2672, placed: 1127, sec: 1123 }],
    ['ci-1208-0647-c61ea975-a4-after-b2', 'simci-1208-0517-5f4413d6-b2-nw', { wrong: 774, deaths: 3, contentsWrong: 23, tempsLeft: 16, tempsPlaced: 3398, placed: 1124, sec: 1111 }],
]) {
    const [row, ...more] = B4.compare(load(real), load(sim));
    assert.strictEqual(more.length, 0);
    assert.deepStrictEqual([row.name, row.seedEqual, row.real.verdict, row.sim.verdict, row.agree], ['build_ci', true, 'fail', 'fail', true]);
    for (const [k, v] of Object.entries(want)) assert.strictEqual(row.real.s[k], v, `${real} ${k}`);
    assert.deepStrictEqual([row.sim.s.wrong, row.sim.s.tempsLeft, row.sim.s.tempsPlaced, row.sim.s.placed, row.sim.s.deaths], [727, 0, 3123, 1162, 3]);
    assert.deepStrictEqual(row.real.s.reasons, { timeout: 1 });
    const r = cli(path.join(FIX, real), path.join(FIX, sim));
    assert.strictEqual(r.status, 0, r.stderr);
    assert.match(r.stdout, new RegExp(`build_ci +equal +fail +fail +yes .*wrong ${want.wrong}\\|727 .*temps_left ${want.tempsLeft}\\|0 `));
    assert.match(r.stdout, /not the same commit/);
    assert.strictEqual(r.stdout.trim().split('\n').pop(), 'B4: 1/1 tests same verdict');
}

// 2. game seconds (a live mine_b world at x3 against the simulator, whose tests.txt "20" is the pacing, not a tick rate), a disagreement, a test of one side only
const live = load('ci-1128-1645-bbc252bd'), sim = load('simci-1209-0045-430cda70-fidall');
const rows = B4.compare(live, sim);
assert.deepStrictEqual(rows.map((r) => [r.name, r.agree]), [['move_a', false], ['mine_b', true], ['move_b', null]]);
assert.deepStrictEqual([rows[1].real.speed, rows[1].sim.speed], [3, 1]);
assert.deepStrictEqual([rows[1].real.s.done, rows[1].sim.s.done], [[342, 342], [309, 309]]);
assert.deepStrictEqual(rows[0].real.s.reasons, { died: 1 });
assert.strictEqual(rows[2].real, null);
assert.match(B4.format(live, sim), /not counted: 1 of 3 rows[^\n]*\nB4: 1\/2 tests same verdict$/);

// 3. pure parts: another seed is not counted, a missing report is no_result and counts against a verdict, seeds are compared as strings
const T = (name, seed, verdict, kind = 'fixed') => ({ name, kind, seed, verdict, speed: 1, s: null });
const run = (...tests) => ({ id: 'x', sha: 'a', runtime: 'rust', backend: 'b', tests });
const got = B4.compare(
    run(T('a', '-3948922381433624433', 'fail'), T('b', '1', 'no_result'), T('c', '1', 'skipped'), T('d', '1', 'no_result'), T('a', '5', 'pass', 'random')),
    run(T('a', '-3948922381433624434', 'fail'), T('b', '1', 'fail'), T('c', '1', 'pass'), T('d', '1', 'no_result')));
assert.deepStrictEqual(got.map((r) => [r.name, r.kind, r.seedEqual, r.agree]), [['a', 'fixed', false, null], ['b', 'fixed', true, false], ['c', 'fixed', true, null], ['d', 'fixed', true, null], ['a', 'random', null, null]]);
assert.strictEqual(B4.seedOf('Seed: [-3948922381433624433]'), '-3948922381433624433');
assert.strictEqual(B4.verdictOf('ran', null), 'no_result');
assert.strictEqual(B4.reasonOf({ state: 'finished', dirtyLayers: 2 }), 'dirty_layers');
assert.strictEqual(B4.reasonOf({ steps: [{ ok: true }, { ok: false, reason: 'unreachable', timeout: false }] }), 'unreachable');
assert.strictEqual(B4.reasonOf({ said: { ok: true }, deaths: 0 }), 'said_ok_but_failed');

// 4. a run whose test wrote no report: no_result, exit 0. Unreadable input (no run folder, a cut report, a missing argument): exit 2
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'b4-'));
const copy = (d) => fs.cpSync(path.join(FIX, d), path.join(tmp, d), { recursive: true });
const A = 'ci-1208-0647-c61ea975-a4-after-b2', S = 'simci-1208-0517-5f4413d6-b2-nw', report = path.join(tmp, `${A}-fixed`, 'build_ci-w9.json');
copy(A); copy(S);
let r = cli(path.join(tmp, A), path.join(tmp, S));           // neither report copied yet
assert.strictEqual(r.status, 0, r.stderr);
assert.match(r.stdout, /build_ci +equal +no_result +no_result +-\n/);
copy(`${A}-fixed`);
r = cli(path.join(tmp, A), path.join(tmp, S));
assert.match(r.stdout, /build_ci +equal +fail +no_result +NO /);
fs.writeFileSync(report, '{"trials": [');
r = cli(path.join(tmp, A), path.join(tmp, S));
assert.deepStrictEqual([r.status, /unreadable input/.test(r.stderr)], [2, true]);
assert.strictEqual(cli(path.join(tmp, 'nothing'), path.join(tmp, S)).status, 2);
assert.strictEqual(cli(path.join(tmp, A)).status, 2);
fs.rmSync(tmp, { recursive: true, force: true });

console.log('PASS test_b4_compare_pure');
