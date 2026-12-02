'use strict';
// Which server-side replays of the test worlds are kept (TASK-20261130-086, docs/implemented/TEST-WORLDS-T26.md "Replays"). Pure: no file or network access; scripts/t26/replay.js does the IO.
// Owner 2026-11-30: record each test run, keep the replay of each test's best result (for the introduction video), and about two passing pit and movement runs from CI.
//   - a run outside CI competes per test name: a passing run beats a failing one, then the higher pass rate, then fewer wrong cells, then the higher score, then the newer run;
//     the one best run per test is kept, every other run's files are deleted once its verdict is known
//   - a CI run (RUN starts with "ci-") never competes with those (its tests are shortened); a PASSING CI run of a pit test (mine_a, mine_b) or a movement test (move_a, move_b) is kept,
//     the two newest per group; every other CI replay is deleted
//   - a negative control (CONTROL=noop ...) or a run without a report is never kept
//   - a disk cap over everything under the replay folder: files of no index entry (left by a harness that was killed) go first, oldest first, then older CI replays of a group; never a test's best or a group's newest (over the cap the folder stays over)
//   - files of no index entry older than `strayMs` go in any case

const REQUIRED = { move_a: 1, move_b: 0.8, mine_a: 0.9, mine_b: 1, place_a: 1, place_b: 1, place_c: 0.5, build_t: 1 };     // the rates each test needs (TEST-WORLDS-T26, place_c: its own 50 %)
const CI_GROUPS = { mine_a: 'pit', mine_b: 'pit', move_a: 'move', move_b: 'move' };
const DEFAULTS = { capBytes: 20 * 1024 ** 3, ciKeep: 2, strayMs: 6 * 3600e3 };

const isCi = (run) => /^ci-/.test(String(run || ''));
const ciGroup = (test) => CI_GROUPS[test] || null;

/** A file-name-safe word (test, run, bot names come from the environment and the reports). */
const safe = (s, max = 80) => String(s == null ? '' : s).replace(/[^A-Za-z0-9._-]+/g, '_').replace(/^[._-]+/, '').slice(0, max) || 'x';

/** The name of one bot's replay of a run: <test>-<RUN>-w<N>-<bot>[-k].mcpr (k > 0 when a bot was recorded more than once, e.g. after a reconnect). */
function fileName(test, run, world, bot, k = 0) {
    return `${safe(test, 32)}-${safe(run)}-w${Number(world) || 0}-${safe(bot, 32)}${k ? '-' + k : ''}.mcpr`;
}

/** The verdict of a report (lib.js reporter: {test, passed, trials, control, ...}): pass/fail, rate, wrong cells (sum of numeric `wrong` of the trials, or the report's own), score. */
function summarize(report) {
    if (!report || !Array.isArray(report.trials)) return { verdict: 'none', passed: 0, total: 0, rate: 0, wrong: null, score: null };
    const total = report.trials.length, passed = report.trials.filter((t) => t && t.ok).length, rate = total ? passed / total : 0;
    const need = REQUIRED[report.test] != null ? REQUIRED[report.test] : 1;
    let wrong = Number.isFinite(report.wrong) ? report.wrong : null;
    for (const t of report.trials) { const w = t && t.detail && t.detail.wrong; if (Number.isFinite(w)) wrong = (wrong || 0) + w; }
    const score = Number.isFinite(report.score) ? report.score : null;
    return { verdict: total > 0 && rate >= need - 1e-9 ? 'pass' : 'fail', passed, total, rate, wrong, score };
}

/** a better than b (both summaries with `date`)? The order of the header. */
function better(a, b) {
    const k = (e) => [e.verdict === 'pass' ? 1 : 0, e.rate || 0, e.wrong == null ? -Infinity : -e.wrong, e.score == null ? -Infinity : e.score, e.date || 0];
    const x = k(a), y = k(b);
    for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return x[i] > y[i];
    return false;
}

const sizeOf = (e) => (e.files || []).reduce((s, f) => s + (f.size || 0), 0);

/**
 * The decision for one finished run. `index` = {v: 1, entries: [...]}, `cand` = {test, run, world, seed, control, date, files: [{name, size, sha256}], ...summarize(report)},
 * `strays` = [{name, size, date}] files under the folder that no entry names (cand's own files excluded), `now` the clock.
 * Returns {index (new), remove: [file names], kept: bool, why}. Never mutates its inputs.
 */
function decide(index, cand, strays = [], now = Date.now(), opts = {}) {
    const o = { ...DEFAULTS, ...opts };
    let entries = ((index && index.entries) || []).map((e) => ({ ...e }));
    const remove = [];
    const drop = (e) => { for (const f of e.files || []) remove.push(f.name); };
    let kept = false, why;
    const c = { ...cand, size: sizeOf(cand) };
    if (!c.files || !c.files.length) why = 'no replay file';
    else if (c.control) { why = 'a negative control is never kept'; drop(c); }
    else if (c.pin) { entries.push({ ...c, kind: 'pin' }); kept = true; why = `pinned (REPLAY_PIN=${c.pin}): kept whatever its verdict, never replaced and never removed by the cap`; }     // opt-in, for a run made for the video (2026-12-02: the 8-bot iron-farm builds were deleted as "not better" than a short passing build_t)
    else if (c.verdict === 'none') { why = 'no report: the verdict is unknown'; drop(c); }
    else if (isCi(c.run)) {
        const g = ciGroup(c.test);
        if (!g) { why = `CI keeps only the pit and movement tests, not ${c.test}`; drop(c); }
        else if (c.verdict !== 'pass') { why = 'CI keeps passing runs only'; drop(c); }
        else {
            entries.push({ ...c, kind: 'ci', group: g });
            const grp = entries.filter((e) => e.kind === 'ci' && e.group === g).sort((a, b) => (b.date || 0) - (a.date || 0));
            const out = new Set(grp.slice(o.ciKeep));
            for (const e of out) drop(e);
            entries = entries.filter((e) => !out.has(e));
            kept = entries.some((e) => e.run === c.run && e.world === c.world && e.kind === 'ci');
            why = kept ? `CI ${g}: one of the ${o.ciKeep} newest passing runs` : 'CI: older than the kept ones';
        }
    } else {
        const best = entries.find((e) => e.kind === 'best' && e.test === c.test);
        if (!best || better(c, best)) {
            if (best) { drop(best); entries = entries.filter((e) => e !== best); }
            entries.push({ ...c, kind: 'best' }); kept = true;
            why = best ? `better than ${best.run} w${best.world} (${best.verdict} ${best.passed}/${best.total})` : `the first replay of ${c.test}`;
        } else { why = `not better than the kept ${best.run} w${best.world} (${best.verdict} ${best.passed}/${best.total})`; drop(c); }
    }
    // strays: old ones go; then the cap, strays first (oldest first), then kept entries (oldest first)
    const gone = new Set(remove);
    let left = strays.filter((s) => !gone.has(s.name));
    for (const s of left) if (now - (s.date || 0) > o.strayMs) remove.push(s.name);
    left = left.filter((s) => now - (s.date || 0) <= o.strayMs).sort((a, b) => (a.date || 0) - (b.date || 0));
    let total = entries.reduce((s, e) => s + sizeOf(e), 0) + left.reduce((s, x) => s + (x.size || 0), 0);
    while (total > o.capBytes && left.length) { const s = left.shift(); remove.push(s.name); total -= s.size || 0; }
    // then the older CI replays of a group (oldest first), never the newest of a group and never a test's best: over the cap the folder stays over it (the owner, 2026-11-30:
    // a short excess is fine, a cap that leaves no replay is not)
    entries.sort((a, b) => (a.date || 0) - (b.date || 0));
    const last = (e) => e.kind !== 'ci' || !entries.some((q) => q !== e && q.kind === 'ci' && q.group === e.group && (q.date || 0) > (e.date || 0));
    for (const e of [...entries]) {
        if (total <= o.capBytes) break;
        if (last(e)) continue;
        drop(e); entries = entries.filter((q) => q !== e); total -= sizeOf(e);
        if (e.run === c.run && e.world === c.world) { kept = false; why += '; removed again by the disk cap'; }
    }
    return { index: { v: 1, entries }, remove: [...new Set(remove)], kept, why, totalBytes: total, over: total > o.capBytes };
}

/** The file names in a zip (its central directory); null when the buffer's tail holds no valid end record. `tail` = the last bytes of the file, `size` its full length. */
function zipNames(tail, size = tail.length) {
    const base = size - tail.length;
    for (let i = tail.length - 22; i >= 0 && i >= tail.length - 22 - 65535; i--) {
        if (tail.readUInt32LE(i) !== 0x06054b50) continue;
        const n = tail.readUInt16LE(i + 10), cdSize = tail.readUInt32LE(i + 12), cdOff = tail.readUInt32LE(i + 16);
        if (cdOff + cdSize > size || cdOff < base) return null;
        const names = []; let p = cdOff - base;
        for (let k = 0; k < n; k++) {
            if (p + 46 > tail.length || tail.readUInt32LE(p) !== 0x02014b50) return null;
            const ln = tail.readUInt16LE(p + 28), le = tail.readUInt16LE(p + 30), lc = tail.readUInt16LE(p + 32);
            names.push(tail.toString('utf8', p + 46, p + 46 + ln)); p += 46 + ln + le + lc;
        }
        return names;
    }
    return null;
}

/** A replay file ReplayMod can open: a zip that holds metaData.json and recording.tmcpr. */
const validReplay = (names) => Array.isArray(names) && names.includes('metaData.json') && names.includes('recording.tmcpr');

module.exports = { REQUIRED, CI_GROUPS, DEFAULTS, isCi, ciGroup, safe, fileName, summarize, better, decide, zipNames, validReplay };
