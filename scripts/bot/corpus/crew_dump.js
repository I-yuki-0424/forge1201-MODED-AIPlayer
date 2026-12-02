'use strict';
// The build crew's job state as data (FORMAT 8 `crew_*` kinds, docs/proposed/bot-rust/corpus.md section 2.7; TASK-20261201-087): what the recorder writes
// with each recorded claim, and what rust/aipbot/src/build/job/load.rs builds a Rust BuildJob from. Test and recorder code: it only reads the job.
//
// dump(job) -> {v, tasks: [task...], job: {field: value}, ledger: {field: value}}. Values: JSON as written, with tags for what JSON lacks:
//   {"$f": "-0" | "NaN" | "Infinity" | "-Infinity"}   numbers
//   {"$m": [[k, v] ...]}                               a Map (insertion order)
//   {"$s": [v ...]}                                    a Set
//   {"$t": i}                                          the task object number i of `tasks` (JS object identity: the same object in several maps is one i)
//   {"$fn": name}                                      a function (not data)
//   {"$c": class}                                      an object of another class, not written (the target, the pool, timers)
//   {"$u": 1}                                          undefined (a key whose value is undefined is kept: JS `in` and `||` read it)
// A task object is an object with a string `k`, a string `kind` and a number `x`; its own fields are written in `tasks` (in the same encoding), its `portal`
// as {"$portal": index in target.portals} and its `goal` as {"$goal": index in target.contents} (the target's own objects).
const NOT_DATA = new Set(['t', 'log', 'pool', 'ledger', 'itemWatch', 'boxLocks', 'surveying', 'o']);

function dump(job) {
    const ids = new Map(), tasks = [];
    const isTask = (o) => o && typeof o === 'object' && !Array.isArray(o) && typeof o.k === 'string' && typeof o.kind === 'string' && typeof o.x === 'number' && Object.getPrototypeOf(o) === Object.prototype;
    const tid = (o) => { let i = ids.get(o); if (i === undefined) { i = tasks.length; ids.set(o, i); tasks.push(null); tasks[i] = taskEnc(o); } return i; };
    const T = job.t || { portals: [], contents: [] };
    function taskEnc(o) {
        const out = {};
        for (const k of Object.keys(o)) {
            if (k === 'portal' && o.portal && typeof o.portal === 'object') out.portal = { $portal: T.portals.indexOf(o.portal) };
            else if (k === 'goal' && o.goal && typeof o.goal === 'object') out.goal = { $goal: (T.contents || []).indexOf(o.goal) };
            else out[k] = enc(o[k], 1);
        }
        return out;
    }
    function num(v) { return Number.isFinite(v) ? (v === 0 && 1 / v < 0 ? { $f: '-0' } : v) : { $f: String(v) }; }
    function enc(v, depth, own = false) {
        if (v === undefined) return { $u: 1 };
        if (v === null || typeof v === 'boolean' || typeof v === 'string') return v;
        if (typeof v === 'number') return num(v);
        if (typeof v === 'function') return { $fn: v.name || 'anonymous' };
        if (typeof v !== 'object' || depth > 12) return { $c: 'deep' };
        if (!own && isTask(v)) return { $t: tid(v) };
        if (Array.isArray(v)) return v.map((x) => enc(x, depth + 1));
        if (ArrayBuffer.isView(v) && typeof v.length === 'number') return Array.from(v, num);          // a typed array (the windows' Float64Array, Int32Array): its numbers
        if (v instanceof Map) return { $m: [...v].map(([k, x]) => [enc(k, depth + 1), enc(x, depth + 1)]) };
        if (v instanceof Set) return { $s: [...v].map((x) => enc(x, depth + 1)) };
        const proto = Object.getPrototypeOf(v);
        if (proto !== Object.prototype && proto !== null) return { $c: (v.constructor && v.constructor.name) || 'object' };
        const o = {};
        for (const k of Object.keys(v)) o[k] = enc(v[k], depth + 1);
        return o;
    }
    // the job's maps first in their own order (task numbers follow job.tasks' order, then the rest as met)
    for (const tk of job.tasks.values()) tid(tk);
    const out = {};
    for (const k of Object.keys(job)) {
        if (NOT_DATA.has(k)) continue;
        if (k === 'moverRules') { out.moverRules = job.moverRules ? [...job.moverRules.keys()] : null; continue; }
        if (k === 'ownBlock') { out.ownBlock = !!job.ownBlock; continue; }
        if (k === 'pitPhase') { const P = job.pitPhase; out.pitPhase = P ? enc({ box: P.box, done: P.done, stalled: !!P.stalled, cells: P.cells, at: P.at, method: P.method, lanes: P.lanes }, 1) : null; continue; }
        if (k === 'pitFor') { out.pitFor = { same: job.pitFor === job.tasks }; continue; }          // (a Map's identity: the tasks of the survey a pit was planned for)
        if (k === '_parts') { out._parts = job._parts ? { list: enc([...job._parts], 1), uniform: !!job._parts.uniform } : null; continue; }          // (an array with a property)
        if (k === '_ign') { const g = job._ign; out._ign = g ? { same: g.b === job.buckets, l: g.l.map((t) => ({ $t: tid(t) })) } : null; continue; }
        out[k] = enc(job[k], 1);
    }
    const L = job.ledger, led = {};
    for (const k of Object.keys(L)) if (k !== 'now') led[k] = enc(L[k], 1);
    return { v: 1, tasks, job: out, ledger: led };
}

module.exports = { dump };
