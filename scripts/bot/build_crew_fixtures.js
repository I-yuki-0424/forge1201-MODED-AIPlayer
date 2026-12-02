'use strict';
// L3 parity fixtures of rust/aipbot/src/work/jobs/crew.rs (TASK-20261201-087 stage 3): random operation sequences run through the crew ledger
// (src/work/jobs/crew.js), every result written as gzip JSON that rust/aipbot/tests/build_crew_l3.rs replays and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/build_crew_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// A case: ledger options, regions (anchors, deps, meta, and per region optional gate / pick hooks that are deterministic functions of their
// arguments AND of how often they were called, so the Rust side must call them exactly as often and in the same order), then steps: join,
// claim (several bots, batches), done, fail (reasons x details, incl. bot-side ones, players in the way, long words cut inside an emoji),
// release, heartbeat, reap, leave, forfeit, adopt (with and without `now`: Date.now is the step's clock), requeueUnit, reopen, requeueStuck,
// needCheck / checkDone (right reader, wrong bot, wrong layer), checkBusy, takeInWay, homes, addRegion mid-run (and a duplicate id). After each
// step: the result, the events it logged, a hash of the whole ledger state (every typed array, bot, set, map
// order), the full state every 40 steps, report() (with progress()) every 20 steps, the hooks' call counts (when they changed). Seeded (mulberry32): the file is the same on every run.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { Ledger, failureSig, isBotSide } = require(path.join(__dirname, '..', '..', 'src/work/jobs/crew'));

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const CASES = +arg('--cases', 360);
const FULL = process.argv.includes('--full');           // the full state after every step (debugging a difference)

let seed = 0x0c4e3087;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const chance = (p) => rnd() < p;

// numbers that JSON cannot hold
const num = (v) => (typeof v !== 'number' || Number.isFinite(v) ? v : String(v));
const fnv = (s) => { let h = 0x811c9dc5; for (const b of Buffer.from(s, 'utf8')) { h ^= b; h = Math.imul(h, 0x01000193) >>> 0; } return h >>> 0; };
const bh = (s) => { let h = 0; for (let i = 0; i < s.length; i++) h += s.charCodeAt(i); return h; };

function hooksOf(spec, cnt) {
    const out = { gate: null, pick: null };
    if (spec.gate) {
        const { m, salt } = spec.gate;
        out.gate = (u, bot, pos) => { cnt.g++; const h = u * 31 + bh(bot) * 7 + cnt.g * 13 + salt + Math.floor(pos.x); return ((h % m) + m) % m !== 0; };
    }
    if (spec.pick) {
        const { kind, salt } = spec.pick;
        out.pick = (cands, o) => {
            cnt.p++;
            if (kind === 'rev') return cands.slice().reverse();
            if (kind === 'rot') { const n = cands.length; if (!n) return []; const q = cnt.p % n; return cands.slice(q).concat(cands.slice(0, q)); }
            if (kind === 'near') { const px = ((Math.floor(o.pos.x) % 7) + 7) % 7, key = (r) => Math.abs(((r * 5 + salt) % 7) - px); return cands.slice().sort((a, b) => key(a) - key(b)); }
            return cands.concat(cands.length ? [cands[0]] : [], [spec.rows + (salt % 2)]);           // bogus: a duplicate and a row past the layer
        };
    }
    return out;
}

function stateStr(L) {
    const parts = [];
    const f = (a) => Array.from(a).map(String).join('.');
    for (const r of L.regions.values()) {
        parts.push([r.id, r.front, r.keeper, r.doneN, r.stuckN, r.leasedN, Array.from(r.state).join(''), f(r.attempts), f(r.owner), f(r.until), f(r.avoid), f(r.hold), f(r.same), f(r.settled), Array.from(r.checked).join(''),
            r.checking ? `${r.checking.bot}@${r.checking.layer}@${r.checking.until}` : '-', [...r.lessees].map(([k, v]) => `${k}=${v}`).join(',')].join(':'));
    }
    for (const b of L.byIdx) {
        parts.push([b.id, b.idx, b.home === null ? '~' : b.home, b.last === null ? '~' : b.last, [...b.leases].map((k) => k.replace('\u0000', '#')).join(','), b.done, b.failed, b.faults, b.alive, b.leftAt,
            b.skip ? `${b.skip.region}@${b.skip.until}` : '-'].join(':'));
    }
    parts.push('L=' + [...L.leased].join(','));
    parts.push('S=' + L.stuck.map((s) => `${s.region}/${s.unit}/${s.layer}/${s.row}/${s.reason}`).join(','));
    parts.push('W=' + (L.inWay ? [...L.inWay].map(([k, w]) => `${k}/${w.at}/${w.by}/${w.cell ? [w.cell.x, w.cell.y, w.cell.z].join(',') : 'null'}`).join(',') : ''));
    parts.push('G=' + L.log.length);
    return parts.join('|');
}
const entries = (o) => Object.entries(o);
const report = (L) => { const r = L.report(); return { ...r, bots: entries(r.bots) }; };

const REASONS = ['stuck', 'timeout', 'unreachable', 'not_visible', 'missing_tool', 'missing_item', 'died', 'disconnected', 'cancelled', 'wrong_dimension', 'stuck', 'timeout', 'unreachable', 'precondition_failed'];
const LONG_A = 'x'.repeat(59) + '\u{1F600}tail', LONG_B = 'x'.repeat(59) + '\u{1F601}other', LONG_C = 'é'.repeat(70), LONG_D = 'y'.repeat(58) + '\u{1F600}';
function detailOf(bots) {
    return pick([
        null, null, null,
        { stage: 'mine', cell: { x: ri(-1, 1), y: 61, z: ri(-1, 1) }, why: 'blocked' },
        { cell: [ri(0, 1), ri(0, 1), 2] },
        { target: { x: 1.5, y: 2, z: 3 } },
        { target: { x: ri(0, 1), y: 2 } },
        { why: 'target chunk not loaded' },
        { botSide: true }, { botSide: 1 },
        { goal: 'reach' }, { goal: 'reach', stage: 'walk' },
        { why: LONG_A }, { why: LONG_B }, { why: LONG_C }, { why: LONG_D },
        { unmet: [null, { need: 'x' }, { need: 'no_player_on_it', player: pick(bots), cell: { x: 1, y: 2, z: ri(0, 1) } }] },
        { unmet: [{ need: 'no_player_on_it', player: pick(bots) }] },
        { unmet: [{ need: 'no_player_on_it', player: '' }] },
        { unmet: 'no' },
        { stage: 0, why: 0 }, { stage: 5 }, { why: { a: 1 } }, { cell: 'abc', stage: 'walk' }, { cell: [1, [2, 3], null] }, { cell: { x: 2, y: true, z: 'q' }, why: 7.25 },
        'oops', 0,
        { cell: { x: ri(0, 1), y: ri(0, 1), z: 0 }, stage: pick(['mine', 'approach']) },
    ]);
}

function regionSpec(i, ids) {
    const id = chance(0.04) ? '' : chance(0.05) ? String(ri(0, 9)) : `r${i}`;
    const layers = ri(1, 5), rows = ri(1, 6);
    const spec = { id, anchor: { x: pick([ri(-200, 200), ri(-200, 200) + 0.5, 0]), z: ri(-200, 200) }, layers, rows, deps: [], meta: { k: i, tag: `m${i}` } };
    if (ids.length && chance(0.3)) spec.deps.push(pick(ids));
    if (chance(0.05)) spec.deps.push('ghost');
    if (chance(0.35)) spec.gate = { m: ri(2, 6), salt: ri(0, 50) };
    if (chance(0.35)) spec.pick = { kind: pick(['rev', 'rot', 'near', 'bogus']), salt: ri(0, 50), rows };
    if (chance(0.1)) spec.anchorDefault = true;
    return spec;
}
function addRegion(L, spec, cnts) {
    const cnt = { g: 0, p: 0 }, h = hooksOf(spec, cnt);
    const o = { id: spec.id, layers: spec.layers, rows: spec.rows, deps: spec.deps, meta: spec.meta, gate: h.gate, pick: h.pick };
    if (!spec.anchorDefault) o.anchor = spec.anchor;
    try { L.addRegion(o); } catch (e) { return String(e.message); }
    cnts.push(cnt);
    return null;
}

function genOpts() {
    const o = {};
    if (chance(0.7)) o.leaseMs = pick([1000, 5000, 45000, 60000]);
    if (chance(0.7)) o.maxAttempts = pick([1, 2, 3, 10, 100]);
    if (chance(0.4)) o.crowd = pick([1e6, 1e12, 0, Infinity]);
    if (chance(0.4)) o.maxLead = pick([Infinity, 0, 1, 2]);
    if (chance(0.4)) o.lanes = chance(0.6);
    if (chance(0.4)) o.sameLimit = pick([Infinity, 2, 3]);
    if (chance(0.5)) o.holdMs = pick([0, 2000, 5000]);
    if (chance(0.5)) o.gate = chance(0.6);
    if (chance(0.3)) o.noShun = chance(0.5);
    if (chance(0.4)) o.lookahead = pick([0, 1, 2]);
    return o;
}

function runCase(ci, scripted) {
    const opts = scripted ? scripted.opts : genOpts();
    let clock = 1000;
    Date.now = () => clock;
    const L = new Ledger(opts);
    let stepEv = [];
    const ev0 = L._ev.bind(L);
    L._ev = (e) => { stepEv.push(JSON.parse(JSON.stringify(e))); ev0(e); };
    const bots = scripted ? scripted.bots : ['A', 'B', 'C', 'D', '7', '12', '0', 'w1'].filter(() => chance(0.5)).concat(['Z']).slice(0, ri(1, 6));
    const specs = [], cnts = [], ids = [];
    const nreg = scripted ? 0 : ri(1, 6);
    for (let i = 0; i < nreg; i++) { const sp = regionSpec(i, ids); const err = addRegion(L, sp, cnts); specs.push({ ...sp, err }); if (!err) ids.push(sp.id); }
    if (scripted) for (const sp of scripted.regions) { addRegion(L, sp, cnts); specs.push({ ...sp, err: null }); ids.push(sp.id); }
    if (!ids.length) { const sp = { ...regionSpec(0, ids), id: 'rf' }; addRegion(L, sp, cnts); specs.push({ ...sp, err: null }); ids.push(sp.id); }
    const init = specs.slice(), steps = [], claims = [];
    let gcLast = '[]';
    let lastCheck = null, now = 1000;
    const nsteps = scripted ? scripted.steps.length : ri(40, 220);
    const anyUnit = () => { const r = L.regions.get(pick(ids)); return { region: r.id, unit: ri(0, r.n - 1) }; };
    const someUnit = () => (claims.length && chance(0.8) ? pick(claims) : anyUnit());
    for (let s = 0; s < nsteps; s++) {
        stepEv = [];
        let st;
        if (scripted) st = scripted.steps[s];
        else {
            now += pick([0, 0, 1, 250, 1000, 1000, 5000, 20000, 46000, 61000, 130000, 200000]) + (chance(0.05) ? 0.5 : 0);
            const bot = pick(bots), x = rnd();
            if (x < 0.30) { const r = L.regions.get(pick(ids)); const pos = chance(0.7) ? { x: r.anchor.x + ri(-30, 30), z: r.anchor.z + ri(-30, 30) } : { x: ri(-300, 300) + (chance(0.2) ? 0.5 : 0), z: ri(-300, 300) }; st = { op: 'claim', bot, pos, batch: pick([1, 1, 1, 2, 3, 6, Infinity, 0]), dflt: chance(0.3) }; }
            else if (x < 0.45) { const c = someUnit(); st = { op: 'done', bot: c.bot && chance(0.8) ? c.bot : bot, region: c.region, unit: c.unit }; }
            else if (x < 0.60) { const c = someUnit(); st = { op: 'fail', bot: c.bot && chance(0.8) ? c.bot : bot, region: c.region, unit: c.unit, reason: pick(REASONS), detail: detailOf(bots), dflt: chance(0.1) }; }
            else if (x < 0.64) { const c = someUnit(); st = { op: 'release', bot: c.bot && chance(0.8) ? c.bot : bot, region: chance(0.05) ? 'nope' : c.region, unit: c.unit, hold: pick([0, 5000, undefined]) }; }
            else if (x < 0.68) st = { op: 'heartbeat', bot: chance(0.05) ? 'nobody' : bot };
            else if (x < 0.70) st = { op: 'reap' };
            else if (x < 0.73) st = { op: 'leave', bot: chance(0.05) ? 'nobody' : bot };
            else if (x < 0.75) st = { op: 'join', bot };
            else if (x < 0.77) st = { op: 'forfeit', bot: chance(0.1) ? 'nobody' : bot, ms: pick([undefined, 1000, 600000]) };
            else if (x < 0.785) { const m = []; for (const [k, v] of Object.entries(L.homes())) if (chance(0.7)) m.push([k, v]); for (let i = ri(0, 3); i > 0; i--) m.push([pick(bots.concat(['3', 'new', '01'])), pick(ids.concat(['nope']))]); st = { op: 'adopt', map: m, at: chance(0.5) ? now - ri(0, 400000) : undefined }; }
            else if (x < 0.815) { const c = someUnit(); st = { op: 'requeueUnit', region: chance(0.05) ? 'nope' : c.region, unit: c.unit, hold: pick([undefined, 0, 1000, 20000]) }; }
            else if (x < 0.835) { const c = someUnit(); st = { op: 'reopen', region: chance(0.05) ? 'nope' : c.region, unit: c.unit }; }
            else if (x < 0.85) st = { op: 'requeueStuck', mode: pick(['all', 'odd', 'reason']) };
            else if (x < 0.90) st = { op: 'needCheck', bot };
            else if (x < 0.94) { const c = lastCheck && chance(0.8) ? lastCheck : { region: pick(ids), layer: ri(0, 3) }; st = { op: 'checkDone', bot: c.bot && chance(0.8) ? c.bot : bot, region: c.region, layer: chance(0.9) ? c.layer : c.layer + 1, clear: chance(0.6) }; }
            else if (x < 0.96) st = { op: 'checkBusy' };
            else if (x < 0.98) st = { op: 'takeInWay', bot };
            else if (x < 0.99) st = { op: 'homes' };
            else { const sp = chance(0.3) && specs.length ? { ...pick(specs), err: undefined } : regionSpec(specs.length, ids); st = { op: 'add', spec: sp }; }
            st.now = now;
        }
        clock = st.now;
        let r = null;
        switch (st.op) {
            case 'claim': { const c = st.dflt ? L.claim(st.bot, st.pos, st.now) : L.claim(st.bot, st.pos, st.now, { batch: st.batch }); if (c) { r = { region: c.region, meta: c.meta, units: c.units, role: c.role }; for (const u of c.units) claims.push({ bot: st.bot, region: c.region, unit: u.unit }); } break; }
            case 'done': L.done(st.bot, st.region, st.unit, st.now); break;
            case 'fail': { const v = st.dflt ? L.fail(st.bot, st.region, st.unit, st.reason, st.now) : L.fail(st.bot, st.region, st.unit, st.reason, st.now, st.detail); r = { v: v === undefined ? null : v, sig: failureSig(st.reason, st.dflt ? null : st.detail), bs: isBotSide(st.reason, st.dflt ? null : st.detail) }; break; }
            case 'release': r = st.hold === undefined ? L.release(st.bot, st.region, st.unit, st.now) : L.release(st.bot, st.region, st.unit, st.now, st.hold); break;
            case 'heartbeat': L.heartbeat(st.bot, st.now); break;
            case 'reap': L.reap(st.now); break;
            case 'leave': L.leave(st.bot, st.now); break;
            case 'join': L.join(st.bot); break;
            case 'forfeit': r = st.ms === undefined ? L.forfeit(st.bot, st.now) : L.forfeit(st.bot, st.now, st.ms); break;
            case 'adopt': { const m = {}; for (const [k, v] of st.map) m[k] = v; r = st.at === undefined ? L.adopt(m) : L.adopt(m, st.at); break; }
            case 'requeueUnit': r = st.hold === undefined ? L.requeueUnit(st.region, st.unit, st.now) : L.requeueUnit(st.region, st.unit, st.now, { holdMs: st.hold }); break;
            case 'reopen': r = L.reopen(st.region, st.unit, st.now); break;
            case 'requeueStuck': r = st.mode === 'all' ? L.requeueStuck(st.now) : L.requeueStuck(st.now, st.mode === 'odd' ? (x) => x.unit % 2 === 1 : (x) => x.reason !== 'stuck'); break;
            case 'needCheck': { const c = L.needCheck(st.bot, st.now); r = c; if (c) lastCheck = { bot: st.bot, region: c.region, layer: c.layer }; break; }
            case 'checkDone': r = L.checkDone(st.bot, st.region, st.layer, st.now, st.clear); break;
            case 'checkBusy': r = L.checkBusy(st.now); break;
            case 'takeInWay': r = L.takeInWay(st.bot, st.now); break;
            case 'homes': r = entries(L.homes()); break;
            case 'add': { r = addRegion(L, st.spec, cnts); if (!r) { specs.push(st.spec); ids.push(st.spec.id); } break; }
            default: throw new Error(st.op);
        }
        const S = stateStr(L);
        const rec = { st: { ...st, now: num(st.now), batch: st.batch === undefined ? undefined : num(st.batch) }, r: r === undefined ? null : r, ev: stepEv, h: fnv(S) };
        const gc = JSON.stringify(cnts.map((c) => [c.g, c.p])); if (gc !== gcLast) { rec.gc = JSON.parse(gc); gcLast = gc; }
        if (FULL || s % 40 === 39 || s === nsteps - 1) rec.s = S;
        if (s % 20 === 19 || s === nsteps - 1) rec.rep = report(L);
        steps.push(JSON.parse(JSON.stringify(rec)));
    }
    const o = {}; for (const k of Object.keys(opts)) o[k] = num(opts[k]);
    return { opts: o, regions: init.map((sp) => JSON.parse(JSON.stringify(sp))), steps };
}

const out = { cases: [] };
for (let ci = 0; ci < CASES; ci++) out.cases.push(runCase(ci, null));
// scripted: the Uint8Array of attempts wraps at 256 (maxAttempts 300 is never reached); varied words so the same-failure rule does not park it
{
    const steps = [];
    for (let i = 0; i < 270; i++) steps.push({ op: 'fail', bot: i % 2 ? 'A' : 'B', region: 'w', unit: 0, reason: 'stuck', detail: { stage: 's', why: `w${i % 3}` }, now: 1000 + i });
    steps.push({ op: 'claim', bot: 'A', pos: { x: 0, z: 0 }, batch: 1, now: 2000 });
    out.cases.push(runCase(-1, { opts: { maxAttempts: 300, leaseMs: 1e9 }, bots: ['A', 'B'], regions: [{ id: 'w', anchor: { x: 0, z: 0 }, layers: 1, rows: 1, deps: [], meta: {} }], steps }));
}
// scripted: crowd Infinity makes 0 * Infinity = NaN scores: the first candidate stays the best
{
    const steps = [{ op: 'claim', bot: 'A', pos: { x: 300, z: 0 }, batch: 1, now: 1 }, { op: 'claim', bot: 'B', pos: { x: 300, z: 0 }, batch: 1, now: 2 }, { op: 'claim', bot: 'C', pos: { x: 0, z: 0 }, batch: 1, now: 3 }];
    out.cases.push(runCase(-2, { opts: { crowd: Infinity }, bots: ['A', 'B', 'C'], regions: [0, 1, 2].map((i) => ({ id: `n${i}`, anchor: { x: i * 150, z: 0 }, layers: 2, rows: 2, deps: [], meta: {} })), steps }));
}

// scripted: KEEP_MS at its edges, a post kept 179999 ms after its bot left and free at 180000 (also through adopt); the lease edge (until <= now)
{
    const P = { x: 0, z: 0 }, steps = [];
    for (const [t, gap] of [[1000, 179999], [500000, 180000], [900000, 180001]]) {
        steps.push({ op: 'claim', bot: 'A', pos: P, batch: 1, now: t }, { op: 'leave', bot: 'A', now: t + 1 });
        steps.push({ op: 'claim', bot: 'B', pos: P, batch: 1, now: t + 1 + gap }, { op: 'leave', bot: 'B', now: t + 2 + gap });
        steps.push({ op: 'adopt', map: [['C', 'k0']], at: t + 1 + gap, now: t + 2 + gap });
        steps.push({ op: 'forfeit', bot: 'C', now: t + 3 + gap }, { op: 'forfeit', bot: 'A', now: t + 3 + gap });
    }
    steps.push({ op: 'claim', bot: 'D', pos: P, batch: 1, now: 2000000 }, { op: 'claim', bot: 'E', pos: P, batch: 1, now: 2000000 + 45000 - 1 }, { op: 'claim', bot: 'E', pos: P, batch: 1, now: 2000000 + 45000 });
    out.cases.push(runCase(-3, { opts: { leaseMs: 45000, lanes: true }, bots: ['A', 'B', 'C', 'D', 'E'], regions: [0, 1, 2, 3].map((i) => ({ id: `k${i}`, anchor: { x: i * 10, z: 0 }, layers: 3, rows: 3, deps: [], meta: {} })), steps }));
}

fs.mkdirSync(OUT, { recursive: true });
const file = path.join(OUT, 'build_crew.json.gz');
fs.writeFileSync(file, zlib.gzipSync(Buffer.from(JSON.stringify(out)), { level: 9 }));
const n = out.cases.reduce((a, c) => a + c.steps.length, 0);
console.log(`${file}: ${out.cases.length} cases, ${n} steps, ${fs.statSync(file).size} bytes`);
