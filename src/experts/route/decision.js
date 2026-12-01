'use strict';
// Chunk-exit routing, the decision of router.js: candidates (candidates.js), their features (features.js) and the policy's scores (policy.js) for one position. Two implementations of the
// same step: the JS one (the original, and the fallback) and the Rust one (src/core/route.js, rust/aipcore/src/route.rs, `core.enabled('route', bot)`: needs a real bot world, so the
// fake worlds of the tests keep JS); a trap or an error in Rust is counted and the JS runs for that decision. tests/test_core_route_pure.js compares the two exactly.
const C = require('./candidates');
const F = require('./features');
const P = require('./policy');
const core = require('../../core');

const now = () => Number(process.hrtime.bigint()) / 1e6;

/**
 * `p`: { here, to, ty, inDest, wp ({left} or null), stalls, legs, failsLeg, back, noFrontier, mem }; `getReach`: async () => the planner's raw reach (called once, after the candidates exist in JS).
 * Resolves to { none: true } (no cell to stand on at the border) or { k, pick, score, c (the chosen candidate), reach ({nodes, path}), prepMs, thinkMs } (+ cands, feat, ctx, scores with `full`).
 */
async function decideJs(w, p, model, getReach, full) {
    const { here, to, ty, inDest, wp, stalls, mem } = p, t0 = now();
    let cands;
    if (inDest) {
        const exact = wp.left <= 1 && ty !== null && w.kindAt(to.x, ty, to.z) !== 'unknown' && C.stands(w, to.x, to.z, ty, ty).length;
        cands = exact ? [{ x: to.x, y: ty, z: to.z, side: 'wp', dir: [0, 0], diag: 0, off: 0 }] : C.waypointCandidates(w, here, to, wp.left <= 1 ? 1 : 1 / (wp.left + 1), { ty });
    } else cands = C.exitCandidates(w, here, to, { back: p.back, ty });
    if (!inDest && !cands.length) cands = C.exitCandidates(w, here, to, { back: true, ty });
    if (inDest && !cands.length) cands = C.exitCandidates(w, here, to, { back: true, ty });
    if (!cands.length) return { none: true };
    const raw = await getReach(), reach = C.reachFrom(raw);
    if (!p.noFrontier && (!inDest || (ty !== null && Math.abs(ty - here.y) > 6))) { const have = new Set(cands.map((q) => `${q.x},${q.y},${q.z}`)); for (const q of C.frontierCandidates(reach, here, to, ty)) if (!have.has(`${q.x},${q.y},${q.z}`)) cands.push(q); }
    const built = F.build({ w, here, to, ty, cands, reach, mem, legs: p.legs, stalls, failsLeg: p.failsLeg, wp: inDest });
    const t1 = now(), sc = P.scores(model, built.feat, built.ctx, built.cands.length), pick = P.argmax(sc), t2 = now();
    const r = { k: built.cands.length, pick, score: sc[pick], c: built.cands[pick], reach, prepMs: t1 - t0, thinkMs: t2 - t1 };
    if (full) { r.cands = built.cands; r.feat = built.feat; r.ctx = built.ctx; r.scores = sc; }
    return r;
}

async function decideRust(bot, w, p, model, getReach, full) {
    const t0 = now(), raw = await getReach();
    const d = require('../../core/route').decide(bot, w, p, raw, model, full);
    if (!d) return { none: true };
    d.reach = { nodes: raw.cells.length, path: raw.path };
    d.prepMs = now() - t0; d.thinkMs = 0;
    return d;
}

/** Whether the Rust version may take this decision. */
function rustOk(env, p) {
    const bot = env.bot;
    return !!bot && core.enabled('route', bot) && require('../../core/kinds').readable(bot, env.w) && require('../../core/route').cellsOk(p);
}

/** One decision, Rust when switched on and possible, else (or after a trap) the JS original. */
async function decide(env, p, model, { full = false, rust = rustOk(env, p) } = {}) {
    let raw = null;
    const getReach = async () => raw || (raw = await C.reachRaw(env.w, p.here));
    if (rust) {
        try { return await decideRust(env.bot, env.w, p, model, getReach, full); } catch (e) { require('../../core/kinds').fell(e); }
    }
    return decideJs(env.w, p, model, getReach, full);
}

module.exports = { decide, decideJs, decideRust, rustOk };
