'use strict';
// B4 (REMAINING-WORK-20261206.md; TASK-20261208-094, docs/proposed/sim-real/unit-b4tool.md): a LIVE CI run on a real server (scripts/ci/regress.sh) next to a SIMULATED
// one (scripts/sim/ci.sh) of the same plan, test by test.
//   node scripts/ci/b4.js <out>/ci-<id> <out>/simci-<id>
// Each argument is the run's own folder (run.env, tests.txt); its results are read from <out>/ci-<id>-<fixed|random>/<test>-w<N>.json. A report: exit 0 whatever it says,
// exit 2 when an input cannot be read. The verdict and wrong-cell rules are history.js's. Nothing here grades. Node's fs and path only.
// loadRun is the only part that reads files; the rest is pure.
const fs = require('fs'), path = require('path');

/** The seed as a STRING of digits (a seed does not fit a double): from "Seed: [-12]" or "-12". */
const seedOf = (s) => (/-?\d+/.exec(String(s ?? '')) || [null])[0];
const num = (v) => (Number.isFinite(v) ? v : null);
const add = (a, v) => (v === null ? a : (a || 0) + v);

/** The numbers of one trial's detail. null = the test does not report it. */
function trialNumbers(d = {}) {
    const st = d.status || {}, temps = d.temps && !Array.isArray(d.temps) ? d.temps : {};
    return {
        deaths: num(d.deaths) ?? num(st.stats?.deaths),
        wrong: d.wrongBy && typeof d.wrongBy === 'object' ? Object.values(d.wrongBy).reduce((a, x) => a + (Number(x) || 0), 0) : num(d.wrong),
        contentsWrong: num(d.contents?.wrong), contentsChecked: num(d.contents?.checked),
        tempsLeft: num(temps.left) ?? num(d.tempScanLeft),
        tempsPlaced: num(st.temps?.n?.placed),                       // temporary blocks the crew put down
        placed: num(st.stats?.placed) ?? num(d.result?.stats?.placed),    // blocks of the build the crew placed
        dirtyLayers: num(d.dirtyLayers),
        sec: num(d.sec) ?? (Number.isFinite(d.minutes) ? d.minutes * 60 : null),     // arrival / finish, harness seconds
    };
}

/** Why a failed trial failed, in one word, from whatever the test recorded. */
function reasonOf(d = {}) {
    if (d.said && d.said.ok === false) return d.said.reason || 'refused';
    const step = Array.isArray(d.steps) ? d.steps.find((s) => s && s.ok === false) : null;
    if (step) return step.timeout ? 'timeout' : step.reason || 'step_failed';
    if (d.run && d.run.ok === false) return d.run.ended || 'run_failed';
    if (d.state && d.state !== 'finished') return d.state;
    if (d.timeout === true) return 'timeout';
    const n = trialNumbers(d);
    if (n.deaths) return 'died';
    if (n.dirtyLayers) return 'dirty_layers';
    if (n.wrong) return 'wrong_cells';
    if (n.contentsWrong) return 'wrong_contents';
    if (n.tempsLeft) return 'temps_left';
    if (d.said && d.said.ok === true) return 'said_ok_but_failed';
    return 'other';
}

/** One test's report JSON as totals. `speed` turns harness seconds into game seconds: a real world at /tick rate 20k does k game seconds in one; the simulator's clock is the game's (1). */
function summarize(doc, speed = 1) {
    const trials = Array.isArray(doc.trials) ? doc.trials : [];
    const s = { k: trials.filter((t) => t.ok).length, n: trials.length, reasons: {}, deaths: null, wrong: null, contentsWrong: null, contentsChecked: null, tempsLeft: null, tempsPlaced: null, placed: null, dirtyLayers: null, done: null, sec: Number.isFinite(doc.sec) ? Math.round(doc.sec * speed) : null };
    for (const t of trials) {
        const n = trialNumbers(t.detail);
        for (const key of ['deaths', 'wrong', 'contentsWrong', 'contentsChecked', 'tempsLeft', 'tempsPlaced', 'placed', 'dirtyLayers']) s[key] = add(s[key], n[key]);
        if (!t.ok) { const r = reasonOf(t.detail); s.reasons[r] = (s.reasons[r] || 0) + 1; continue; }
        if (n.sec === null) continue;
        const sec = Math.round(n.sec * speed);
        s.done = s.done ? [Math.min(s.done[0], sec), Math.max(s.done[1], sec)] : [sec, sec];     // the passed trials only
    }
    return s;
}

/** history.js's verdict: pass = ran and every trial ok; fail; no_result (ran, no report); skipped; no_world. */
const verdictOf = (status, s) => (status !== 'ran' ? status : !s ? 'no_result' : s.n > 0 && s.k === s.n ? 'pass' : 'fail');

/** A run folder -> { id, sha, runtime, backend, tests: [{ name, kind, seed, verdict, speed, s }] }. Throws on unreadable input. */
function loadRun(dir) {
    dir = path.resolve(dir);
    const root = path.dirname(dir);
    const env = Object.fromEntries(fs.readFileSync(path.join(dir, 'run.env'), 'utf8').split('\n').filter((l) => l.includes('=')).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
    if (!env.id) throw new Error(`${dir}/run.env has no id`);
    const sim = /^sim\b/.test(env.backend || '');
    const tests = fs.readFileSync(path.join(dir, 'tests.txt'), 'utf8').split('\n').filter(Boolean).map((line) => {
        const [st, name, kind, seed, , , rate] = line.split(' ');
        const status = st === 'ran' ? 'ran' : st === 'skip' ? 'skipped' : 'no_world';
        // tests.txt's last field is the world's tick rate on a real run and the pacing (SIM_SPEED) on a simulated one. The report's own `speed` says 1 under the Rust host: not used.
        const speed = sim ? 1 : Number(rate) || 1;
        let s = null;
        if (status === 'ran') {
            const res = path.join(root, `ci-${env.id}-${kind}`), re = new RegExp(`^${name.replace(/[^A-Za-z0-9_-]/g, '')}-w\\d+\\.json$`);
            const files = fs.existsSync(res) ? fs.readdirSync(res).filter((f) => re.test(f)).map((f) => path.join(res, f)) : [];
            files.sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs);
            if (files.length) s = summarize(JSON.parse(fs.readFileSync(files[0], 'utf8')), speed);
        }
        return { name, kind, seed: seedOf(seed), verdict: verdictOf(status, s), speed, s };
    });
    return { id: env.id, sha: env.sha || '', runtime: env.runtime || 'js', backend: env.backend || 'real server', tests };
}

const RAN = ['pass', 'fail', 'no_result'];

/**
 * Rows of two runs: each real test with the simulated test of the same name and seed, else of the same name and kind (then the seeds differ). Tests of one side only get a row too.
 * agree: true / false, or null when it is not a B4 comparison (one side did not run it, other seed, no report on either).
 */
function compare(real, sim) {
    const left = [...sim.tests];
    const take = (f) => { const i = left.findIndex(f); return i < 0 ? null : left.splice(i, 1)[0]; };
    const pairs = real.tests.map((r) => [r, take((s) => s.name === r.name && s.seed === r.seed)]);
    for (const p of pairs) if (!p[1]) p[1] = take((s) => s.name === p[0].name && s.kind === p[0].kind);
    for (const s of left) pairs.push([null, s]);
    return pairs.map(([r, s]) => {
        const seedEqual = r && s ? r.seed === s.seed : null;
        const counted = !!seedEqual && RAN.includes(r.verdict) && RAN.includes(s.verdict) && !(r.verdict === 'no_result' && s.verdict === 'no_result');
        return { name: (r || s).name, kind: (r || s).kind, real: r, sim: s, seedEqual, agree: counted ? r.verdict === s.verdict : null };
    });
}

const COLUMNS = [['deaths', 'deaths'], ['wrong', 'wrong'], ['contentsWrong', 'contents_wrong'], ['tempsLeft', 'temps_left'], ['tempsPlaced', 'temps_placed'], ['placed', 'placed'], ['dirtyLayers', 'dirty_layers']];

/** One side's value of one column, as text. */
function value(t, key) {
    const s = t && t.s;
    if (!s) return '-';
    if (key === 'passed') return `${s.k}/${s.n}`;
    if (key === 'fails') return Object.entries(s.reasons).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([r, n]) => `${r}x${n}`).join(',') || '-';
    if (key === 'done') return s.done ? (s.done[0] === s.done[1] ? `${s.done[0]}` : `${s.done[0]}..${s.done[1]}`) : '-';
    if (key === 'contentsWrong') return s.contentsWrong === null ? '-' : `${s.contentsWrong}of${s.contentsChecked}`;
    return s[key] === null ? '-' : String(s[key]);
}

/** The key numbers of a row as "name real|sim"; a number neither side reports is left out. */
function numbers(row) {
    return [['passed', 'passed'], ['fails', 'fails'], ...COLUMNS, ['done', 'done_s'], ['sec', 'test_s']]
        .map(([key, label]) => [label, value(row.real, key), value(row.sim, key)])
        .filter(([, a, b]) => a !== '-' || b !== '-')
        .map(([label, a, b]) => `${label} ${a}|${b}`).join('  ');
}

/** The whole report. */
function format(real, sim, rows = compare(real, sim)) {
    const who = (r) => `${r.id} (${r.sha.slice(0, 8) || '?'}, ${r.runtime} bots, ${r.backend})`;
    const out = [`real ${who(real)}`, `sim  ${who(sim)}${real.sha === sim.sha ? '' : '   NOTE: not the same commit'}`,
        `${'test'.padEnd(18)} ${'seed'.padEnd(6)} ${'real'.padEnd(9)} ${'sim'.padEnd(9)} ${'agree'.padEnd(5)}  numbers real|sim (*_s = game seconds)`];
    for (const r of rows) {
        const name = r.kind === 'fixed' ? r.name : `${r.name}/${r.kind}`;
        const seed = r.seedEqual === null ? '-' : r.seedEqual ? 'equal' : 'OTHER';
        const agree = r.agree === null ? '-' : r.agree ? 'yes' : 'NO';
        out.push(`${name.padEnd(18)} ${seed.padEnd(6)} ${(r.real ? r.real.verdict : '-').padEnd(9)} ${(r.sim ? r.sim.verdict : '-').padEnd(9)} ${agree.padEnd(5)}  ${numbers(r)}`.trimEnd());
    }
    const n = rows.filter((r) => r.agree !== null);
    if (n.length < rows.length) out.push(`not counted: ${rows.length - n.length} of ${rows.length} rows (run on one side only, another seed, or no report on either)`);
    out.push(`B4: ${n.filter((r) => r.agree).length}/${n.length} tests same verdict`);
    return out.join('\n');
}

function main(argv) {
    if (argv.length !== 2) { console.error('usage: node scripts/ci/b4.js <real-run-dir ci-ID> <sim-run-dir simci-ID>'); return 2; }
    let runs;
    try { runs = argv.map(loadRun); } catch (e) { console.error(`b4: unreadable input: ${e.message}`); return 2; }
    console.log(format(...runs));
    return 0;
}

if (require.main === module) process.exitCode = main(process.argv.slice(2));
module.exports = { seedOf, trialNumbers, reasonOf, summarize, verdictOf, loadRun, compare, format };
