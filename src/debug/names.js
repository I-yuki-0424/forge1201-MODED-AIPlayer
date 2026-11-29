'use strict';
// Names a person can read for the runs the console lists (owner 2026-11-29: "names like the commit hash don't tell me what anything is"): a CI run is named after what its commit did,
// a harness run (stuck snapshots) after the script and the commit it ran. Pure; the one place the wording is decided (scripts/ci/history.js, the console's CI and Snapshots routes, src/debug/stuck.js).
//   "TASK:20261125-075 fix: the tree/hanging pass never mines the block the body stands on; defensive: ..."  ->  "T075 fix: the tree/hanging pass never mines the block the body…"
const CLEAN = /[\u0000-\u001f\u007f<>]/g;

/** One line of at most `max` characters, cut at a word. */
function cut(s, max) {
    s = String(s || '').replace(CLEAN, ' ').replace(/\s+/g, ' ').trim();
    if (s.length <= max) return s;
    const k = s.lastIndexOf(' ', max - 1);
    return `${s.slice(0, k > max * 0.6 ? k : max - 1).replace(/[\s,;:(-]+$/, '')}…`;
}

/** What a commit subject says, short: the task number, the kind of change and the first clause. */
function digest(subject, max = 72) {
    const s = String(subject || '').replace(CLEAN, ' ').trim();
    const m = /^TASK:\d{8}-(\d{2,4})\s+([A-Za-z]+):\s*(.*)$/.exec(s);
    const body = (m ? m[3] : s).split(/;\s|\s\(/)[0];
    return m ? cut(`T${m[1]} ${m[2].toLowerCase()}: ${body}`, max) : cut(body, max);
}

/** The name of a CI run: its commit's digest; a run started by hand carries its own `name` (regress.sh NAME=...), a label ([negative]) and the trigger (nightly) come beside it. */
function runName(r) {
    const own = cut(r.name, 60);
    if (own) return own;
    return digest(r.subject) || String(r.sha || r.id || '').slice(0, 8);
}

/** The title of a harness run (a folder of stuck snapshots): "<script> · <commit digest>" with what the environment told, else the run's own name. */
function harnessTitle({ run, script, sha, subject, title }) {
    if (title) return cut(title, 90);
    const parts = [];
    if (script) parts.push(String(script).replace(/^.*\//, '').replace(/\.js$/, ''));
    const d = digest(subject, 60); if (d) parts.push(`${String(sha || '').slice(0, 8)} ${d}`.trim()); else if (sha) parts.push(String(sha).slice(0, 8));
    return parts.length ? cut(parts.join(' · '), 100) : String(run || '');
}

module.exports = { cut, digest, runName, harnessTitle };
