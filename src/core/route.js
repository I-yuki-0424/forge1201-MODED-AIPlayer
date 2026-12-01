'use strict';
// The chunk-exit router's decision in Rust (rust/aipcore/src/route.rs; JS original: src/experts/route/{candidates,features,policy}.js): candidates, features and the policy's scores in
// one call. The path calculator's reach comes in as the planner's raw result; the control loop (experts/route/router.js) stays in JS.
const core = require('./index');
const kinds = require('./kinds');

const SIDES = ['fwd', 'lat', 'back', 'wp', 'reach'];
const HDR = 29, DK = 21, DC = 9, ROW = 9;
const flatOf = new WeakMap();

/** The policy's parameters as one vector: lin, W1 (row-major), b1, w2. */
function flat(m) {
    let v = flatOf.get(m);
    if (!v) { v = Float64Array.from([...m.lin, ...m.w1, ...m.b1, ...m.w2]); flatOf.set(m, v); }
    return v;
}

const row = (o, i) => ({ x: o[i], y: o[i + 1], z: o[i + 2], side: SIDES[o[i + 3]], dir: [o[i + 4], o[i + 5]], diag: o[i + 6], ...(o[i + 3] === 3 ? { off: o[i + 7] } : {}), rc: Number.isNaN(o[i + 8]) ? undefined : o[i + 8] });

/** Are the numbers of this decision integers the Rust side may take as cells? */
const cellsOk = (p) => [p.here.x, p.here.y, p.here.z, p.to.x, p.to.z].every(Number.isInteger) && (p.ty === null || Number.isInteger(p.ty));

/**
 * One decision: `p` = { here, to, ty, inDest, wp ({left} | null), stalls, legs, failsLeg, back, noFrontier, mem }, `raw` the planner's reach ({cells: [[x, y, z, cost]]}), `model` a policy (policy.js).
 * Returns null for no candidate at all, else { k, pick, score, c, ctx, scores, feat, cands } (the last four only with `full`). Throws on a trap or an error (the caller counts it and runs the JS version).
 */
function decide(bot, w, p, raw, model, full) {
    const table = kinds.table(bot), wid = kinds.worldId(w), params = flat(model), cells = raw.cells;
    const visits = [...p.mem.visits], failed = p.mem.failed, mv = p.mem.move, prev = p.mem.prev;
    const a = new Float64Array(HDR + cells.length * 4 + visits.length * 3 + failed.length * 3 + params.length);
    const ctx = kinds.avoidRules(bot, w), pc = prev ? prev.split(',').map(Number) : null;
    a[0] = table; a[1] = wid; a[2] = ctx; a[3] = p.here.x; a[4] = p.here.y; a[5] = p.here.z; a[6] = p.to.x; a[7] = p.to.z; a[8] = p.ty === null ? NaN : p.ty;
    a[9] = p.inDest ? 1 : 0; a[10] = p.wp ? p.wp.left : 0; a[11] = p.stalls; a[12] = p.legs; a[13] = p.failsLeg; a[14] = p.back ? 1 : 0; a[15] = p.noFrontier ? 1 : 0;
    a[16] = raw.radius || 32; a[17] = cells.length < (raw.maxNodes || 2500) ? 1 : 0;
    a[18] = pc ? 1 : 0; a[19] = pc ? pc[0] : 0; a[20] = pc ? pc[1] : 0; a[21] = mv ? 1 : 0; a[22] = mv ? mv.x : 0; a[23] = mv ? mv.z : 0; a[24] = full ? 1 : 0;
    a[25] = model.hidden; a[26] = cells.length; a[27] = visits.length; a[28] = failed.length;
    let o = HDR;
    for (const c of cells) { a[o++] = c[0]; a[o++] = c[1]; a[o++] = c[2]; a[o++] = c[3]; }
    for (const [key, n] of visits) { const [cx, cz] = key.split(','); a[o++] = Number(cx); a[o++] = Number(cz); a[o++] = n; }
    for (const f of failed) { a[o++] = f.x; a[o++] = f.y; a[o++] = f.z; }
    a.set(params, o);
    const [ptr, n, bytes] = core.f64in(a);
    let r;
    try { r = core.call('route_decide', ptr, n); } finally { core.free(ptr, bytes); if (ctx) core.release(ctx); }
    if (r === 1) return null;
    const out = core.out(), k = out[0], res = { k, pick: out[1], score: out[2], c: row(out, 3) };
    if (full) {
        res.ctx = out.slice(12, 12 + DC); res.scores = out.slice(12 + DC, 12 + DC + k); res.feat = out.slice(12 + DC + k, 12 + DC + k + k * DK);
        res.cands = []; for (let i = 0, b = 12 + DC + k + k * DK; i < k; i++) res.cands.push(row(out, b + i * ROW));
    }
    return res;
}

module.exports = { decide, cellsOk };
