'use strict';
// The names of runs (src/debug/names.js, owner 2026-11-29): a CI run is named after what its commit did, a harness run after its script and commit; short, one line, no markup, never empty.
const assert = require('assert');
const N = require('../src/debug/names');

const subj = 'TASK:20261125-075 fix: the tree/hanging pass never mines the block the body stands on (pit.js supportsBody), as the units already do; defensive: mbc075t w1 fell 40 blocks';
assert.strictEqual(N.digest(subj), 'T075 fix: the tree/hanging pass never mines the block the body stands on', 'task number, kind, the first clause up to a semicolon or a bracket');
assert.strictEqual(N.digest('TASK:20261125-081 docs: BUILD-v2 stage C: mine_b set 10 (21 worlds with zero temporary blocks)'), 'T081 docs: BUILD-v2 stage C: mine_b set 10');
assert.strictEqual(N.digest('Fix the thing'), 'Fix the thing', 'a subject without the task form is used as it is');
assert.ok(N.digest('TASK:20261125-075 fix: ' + 'word '.repeat(60)).length <= 72, 'at most 72 characters');
assert.ok(N.digest('TASK:20261125-075 fix: ' + 'word '.repeat(60)).endsWith('…'), 'cut at a word with an ellipsis');
assert.strictEqual(N.digest('TASK:20261125-075 fix: a\u0000b\nc <b>'), 'T075 fix: a b c b', 'control characters and angle brackets never reach the page');
assert.strictEqual(N.digest(''), ''); assert.strictEqual(N.digest(undefined), '');

assert.strictEqual(N.runName({ subject: subj, sha: 'abcdef012345', id: '1128-1015-abcdef01' }), 'T075 fix: the tree/hanging pass never mines the block the body stands on');
assert.strictEqual(N.runName({ name: 'negative control: no pit fix', subject: subj }), 'negative control: no pit fix', 'a name given by hand wins');
assert.strictEqual(N.runName({ subject: '', sha: 'abcdef012345', id: 'x' }), 'abcdef01', 'no subject: the short hash, never an empty name');

assert.strictEqual(N.harnessTitle({ run: 'mbc075t', script: 'scripts/t26/mine_b.js', sha: '9eea401f' + 'a'.repeat(32), subject: 'TASK:20261125-075 fix: the expert\'s few cells no station reaches (at most 8) go once' }), "mine_b · 9eea401f T075 fix: the expert's few cells no station reaches");
assert.strictEqual(N.harnessTitle({ run: 'mbc075t', script: 'mine_b.js' }), 'mine_b', 'script only');
assert.strictEqual(N.harnessTitle({ run: 'mbc075t' }), 'mbc075t', 'nothing known: the run id');
assert.strictEqual(N.harnessTitle({ run: 'x', title: 'my name', script: 'a.js' }), 'my name', 'RUN_TITLE wins');

console.log('test_run_names_pure: ok');
