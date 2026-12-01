'use strict';
// L3 parity fixtures of rust/aipbot/src/experts (TASK-20261201-087, docs/proposed/bot-rust/nav-experts.md): the JS originals on generated and recorded
// inputs, written as JSON lines (record.js's encoding: -0 and non-finite numbers tagged; float arrays as base64 of their bytes) that
// rust/aipbot/tests/experts_l3.rs replays exactly. The shipped models (models/experts/*.json) run on both sides; the Rust test reads them from the
// repository (scripts/bot/experts_l3.sh mounts it).
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w -e CORE_RUST=0 node:20-slim node scripts/bot/experts_fixtures.js [--cases N]
//
// experts_l3.jsonl.gz   exp: V8's Math.exp on generated values
//                       move3: rules.results / mask / fall, obs.observe, policy.logits and act (greedy, banned, sampled with recorded draws) on the golden
//                              simulator states (tests/golden_move3.json) and on generated windows
//                       pit: model.observe and policy.scores / choose (model, greedy, bans) on the golden chunks (tests/golden_pit.json) and generated ones
//                       skill: features.ctx / cands, policy.forward / choose (greedy and sampled) of the v2 experts on their recorded observations
//                       route: policy.load of models/experts/route.json and heuristicVector, as flat vectors
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { enc } = require('./corpus/record');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const CASES = Number(arg('--cases', 80));
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');
const req = (p) => require(path.join(ROOT, p));

const SPEC = req('src/experts/move3/spec.js');
const M3R = req('src/experts/move3/rules.js');
const M3O = req('src/experts/move3/obs.js');
const M3P = req('src/experts/move3/policy.js');
const PM = req('src/experts/pit/model.js');
const PP = req('src/experts/pit/policy.js');
const F = req('src/experts/features.js');
const POL = req('src/experts/policy.js');
const RP = req('src/experts/route/policy.js');

let seed = 0x3e9b71;
function rnd() { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }
const ri = (lo, hi) => lo + Math.floor(rnd() * (hi - lo + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];
const b64 = (ta) => Buffer.from(ta.buffer, ta.byteOffset, ta.byteLength).toString('base64');

function gz(name, lines) {
    fs.mkdirSync(OUT, { recursive: true });
    const buf = zlib.gzipSync(Buffer.from(lines.map((l) => enc(l)).join('\n') + '\n'), { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), buf);
    console.log(`${name}: ${lines.length} lines, ${buf.length} bytes`);
}

// ---- Math.exp
function expCases() {
    const v = [0, -0, 1, -1, 0.5, -0.5, 1e-300, -1e-300, 2e-9, 0.34657359027997264, 1.0397207708399179, 709.78, 709.79, -745.13, -745.14, -708.4, 700, -700, Infinity, -Infinity, NaN];
    for (let i = 0; i < 4000; i++) v.push((rnd() - 0.5) * pick([1e-8, 0.7, 2, 10, 50, 300, 1400]));
    return [{ t: 'exp', v, r: v.map(Math.exp) }];
}

// ---- move3
/** A window view (as tests/test_move3_pure.js: outside it rock horizontally, air vertically). */
function viewOf(win, box, bots) {
    const buf = Buffer.from(win.data, 'base64');
    return {
        bots: bots.map(([x, y, z]) => ({ x, y, z })),
        code(x, y, z) {
            const i = x - win.x0, j = y - win.y0, k = z - win.z0;
            if (j < 0 || j >= win.ny) return SPEC.CODE.AIR;
            if (i < 0 || i >= win.nx || k < 0 || k >= win.nz) return SPEC.CODE.ROCK;
            return buf.readInt8((i * win.ny + j) * win.nz + k);
        },
        inBox: (x, y, z) => x >= box[0] && x <= box[1] && y >= box[2] && y <= box[3] && z >= box[4] && z <= box[5],
    };
}
const stateOf = (r) => ({ pos: { x: r.pos[0], y: r.pos[1], z: r.pos[2] }, tgt: { x: r.tgt[0], y: r.tgt[1], z: r.tgt[2] }, near: r.near, nearY: r.nearY, pack: r.pack, hp: r.hp, t: r.t, since: r.since, last: r.last,
    visits: new Map(r.visits.map(([x, z, c]) => [`${x},${z}`, c])) });

/** A generated window: layered ground, pits, water, lava, own / other blocks, partial blocks. */
function genWindow() {
    const nx = ri(14, 22), ny = ri(14, 20), nz = ri(14, 22), x0 = ri(-20, 20), y0 = ri(-70, 60), z0 = ri(-20, 20);
    const data = Buffer.alloc(nx * ny * nz), C = SPEC.CODE;
    const ground = ri(3, ny - 8);
    for (let i = 0; i < nx; i++) for (let k = 0; k < nz; k++) {
        const top = ground + ri(-2, 2) + (rnd() < 0.08 ? -ri(2, 5) : 0);
        for (let j = 0; j < ny; j++) {
            let c = j < top ? C.SOLID : C.AIR;
            if (j < top && rnd() < 0.05) c = pick([C.ROCK, C.OWN, C.OTHER, C.PART, C.WATER]);
            if (j === top && rnd() < 0.06) c = pick([C.WATER, C.LAVA, C.OWN, C.OTHER, C.PART]);
            if (j > top && rnd() < 0.015) c = pick([C.SOLID, C.OWN, C.WATER]);
            data[(i * ny + j) * nz + k] = c;
        }
    }
    const win = { x0, y0, z0, nx, ny, nz, data: data.toString('base64') };
    // a standable start inside the window (or any cell)
    let pos = null;
    for (let tries = 0; tries < 200 && !pos; tries++) {
        const x = x0 + ri(2, nx - 3), z = z0 + ri(2, nz - 3), v = viewOf(win, [0, -1, 0, -1, 0, -1], []);
        for (let y = y0 + ny - 3; y > y0 + 1; y--) if (M3R.standable(v, x, y, z)) { pos = [x, y, z]; break; }
    }
    if (!pos) pos = [x0 + 4, y0 + ground, z0 + 4];
    const box = [pos[0] - ri(0, 8), pos[0] + ri(0, 8), pos[1] - ri(0, 6), pos[1] + ri(0, 6), pos[2] - ri(0, 8), pos[2] + ri(0, 8)];
    const bots = []; for (let b = ri(0, 3); b > 0; b--) bots.push([pos[0] + ri(-4, 4), pos[1] + ri(-1, 1), pos[2] + ri(-4, 4)]);
    const visits = []; for (let v = ri(1, 12); v > 0; v--) visits.push([pos[0] + ri(-5, 5), pos[2] + ri(-5, 5), ri(1, 9)]);
    return { pos, tgt: [pos[0] + ri(-30, 30), pos[1] + ri(-10, 10), pos[2] + ri(-30, 30)], near: pick([0, 1, 2, 3]), nearY: pick([0, 1, 2, 8]), pack: pick([0, 0.5, 1, 7, 31, 64, 90]),
        hp: pick([20, 5, 4.5, 13, undefined]), t: ri(0, 240), since: ri(0, 80), last: ri(-2, 20), box, bots, visits, win, scen: 'gen' };
}

function move3Cases(model) {
    const golden = JSON.parse(fs.readFileSync(path.join(ROOT, 'tests/golden_move3.json'), 'utf8'));
    const rows = golden.rows.map((r) => ({ ...r, scen: `golden ${r.scen}` }));
    for (let i = 0; i < CASES; i++) rows.push(genWindow());
    const out = [];
    for (const r of rows) {
        const v = viewOf(r.win, r.box, r.bots), s = stateOf(r), minY = pick([-64, -64, 0, r.pos[1] - 6]);
        const res = M3R.results(v, s, { minY });
        const x = M3O.observe(v, s);
        const l = M3P.logits(model, x);
        const mask = res.map((q) => q.valid), ban = new Set(); for (let a = 0; a < SPEC.NA; a++) if (rnd() < 0.15) ban.add(a);
        const greedy = M3P.act(model, x, mask, null, 0).action, banned = M3P.act(model, x, mask, ban, 0).action;
        // sampled: Math.random as a recorded sequence
        const temp = pick([0.4, 1, 2.5]), draws = [], random = Math.random;
        Math.random = () => { const d = rnd(); draws.push(d); return d; };
        let sampled;
        try { sampled = M3P.act(model, x, mask, ban, temp).action; } finally { Math.random = random; }
        const fx = r.pos[0] + ri(-2, 2), fz = r.pos[2] + ri(-2, 2), fy = r.pos[1] + ri(-1, 6), air = rnd() < 0.5 ? fy - 1 : null;
        out.push({ t: 'move3', scen: r.scen, win: r.win, box: r.box, bots: r.bots, pos: r.pos, tgt: r.tgt, near: r.near, nearY: r.nearY, pack: r.pack, hp: r.hp === undefined ? null : r.hp, st: r.t, since: r.since, last: r.last, visits: r.visits, minY,
            res: res.map((q) => [q.valid, [q.pos.x, q.pos.y, q.pos.z], q.cell ? [q.cell.x, q.cell.y, q.cell.z] : null, q.kind]),
            obs: b64(x), logits: Array.from(l), ban: [...ban], greedy, banned, temp, draws, sampled,
            fall: { x: fx, y: fy, z: fz, air, minY, r: M3R.fall(v, fx, fy, fz, air, minY) }, arrived: M3R.arrived(s.pos, s.tgt, r.near, r.nearY), dist3: M3R.dist3(s.pos, s.tgt) });
    }
    // the trainer's own check: observations from move3_check.json
    const chk = JSON.parse(fs.readFileSync(path.join(ROOT, 'tests/move3_check.json'), 'utf8'));
    for (const o of chk.obs) { const x = Float32Array.from(o); out.push({ t: 'move3_logits', obs: b64(x), logits: Array.from(M3P.logits(model, x)) }); }
    return out;
}

// ---- pit
const gridOf = (b64s) => {
    const buf = Buffer.from(b64s, 'base64'), m = [];
    for (let x = 0; x < PM.N; x++) { m.push([]); for (let z = 0; z < PM.N; z++) { m[x].push(new Int8Array(PM.H)); for (let y = 0; y < PM.H; y++) m[x][z][y] = buf.readInt8((x * PM.N + z) * PM.H + y); } }
    return m;
};
function genGrid() {
    const buf = Buffer.alloc(PM.N * PM.N * PM.H);
    const kind = pick(['flat', 'rough', 'dug', 'island']);
    for (let x = 0; x < PM.N; x++) for (let z = 0; z < PM.N; z++) {
        const h = kind === 'flat' ? 2 : kind === 'dug' ? (rnd() < 0.5 ? ri(0, 1) : 2) : kind === 'island' ? (Math.hypot(x - 7.5, z - 7.5) < 6 ? ri(1, 3) : 0) : ri(0, 4);
        for (let y = 0; y < PM.H; y++) {
            let c = y < h ? PM.SOLID : PM.AIR;
            if (c === PM.SOLID && rnd() < 0.07) c = pick([PM.ROCK, PM.WATER]);
            if (y === h && rnd() < 0.03) c = PM.WATER;
            buf[(x * PM.N + z) * PM.H + y] = c;
        }
    }
    return buf.toString('base64');
}
function pitCases(model) {
    const golden = JSON.parse(fs.readFileSync(path.join(ROOT, 'tests/golden_pit.json'), 'utf8'));
    const rows = golden.rows.map((r) => ({ m: r.m, bot: r.bot, t: r.t, lastN: r.lastN, src: 'golden' }));
    for (let i = 0; i < CASES; i++) rows.push({ m: genGrid(), bot: [ri(0, PM.N - 1), ri(0, PM.N - 1)], t: ri(0, 40), lastN: ri(0, 60), src: 'gen' });
    return rows.map((r) => {
        const o = PM.observe({ m: gridOf(r.m), bot: r.bot, t: r.t, lastN: r.lastN });
        const ban = new Set(); for (let k = 0; k < PM.K; k++) if (rnd() < 0.2) ban.add(k);
        return { t: 'pit', src: r.src, m: r.m, bot: r.bot, st: r.t, lastN: r.lastN, feats: b64(o.feats), mask: Array.from(o.mask), idx: Array.from(o.idx), glob: b64(o.glob), cand: o.cand,
            scores: Array.from(PP.scores(model, o.feats, o.glob)), ban: [...ban], choose: PP.choose(model, o), chooseBan: PP.choose(model, o, ban), greedy: PP.choose(null, o), greedyBan: PP.choose(null, o, ban) };
    });
}

// ---- v2 skill experts
function skillCases() {
    const out = [];
    for (const name of ['move', 'unstick']) {
        const g = JSON.parse(fs.readFileSync(path.join(ROOT, 'tests/data/experts', `golden-${name}.json`), 'utf8'));
        const m = POL.load(JSON.parse(fs.readFileSync(path.join(ROOT, 'models/experts', `${name}.json`), 'utf8')));
        for (const r of g.rows) {
            const ctx = F.ctx(r.obs, g.vocab, m.doc.rel, m.doc.anon), { cand, mask } = F.cands(r.obs, g.vocab, m.doc.rel, m.doc.anon, m.doc.actions);
            const { logits, value } = POL.forward(m, ctx, cand, mask);
            const draws = [rnd(), rnd(), rnd()], sampled = draws.map((d) => POL.choose(logits, mask, { sample: true, rnd: () => d }));
            out.push({ t: 'skill', name, obs: r.obs, ctx: b64(ctx), cand: b64(cand), mask, logits: b64(logits), value, greedy: POL.choose(logits, mask), draws, sampled,
                inv: [...F.inventory(r.obs)], tg: (() => { const x = F.targets(r.obs, m.doc.rel, m.doc.anon); return { out: b64(x.out), g: x.g }; })() });
        }
        out.push({ t: 'vocab', name, vocab: g.vocab });
    }
    return out;
}

function routeCases() {
    const doc = JSON.parse(fs.readFileSync(path.join(ROOT, 'models/experts/route.json'), 'utf8'));
    return [{ t: 'route', v: b64(RP.toVector(RP.load(doc))), hidden: doc.hidden, heuristic: b64(RP.heuristicVector()) }];
}

const m3 = M3P.defaultModel(), pit = PP.defaultModel();
if (!m3 || !pit) { console.error('models/experts/move3.json or pit.json did not load'); process.exit(1); }
gz('experts_l3.jsonl.gz', [...expCases(), ...move3Cases(m3), ...pitCases(pit), ...skillCases(), ...routeCases()]);
process.exit(0);
