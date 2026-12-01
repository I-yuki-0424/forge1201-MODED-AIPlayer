'use strict';
// A* over body cells (integer feet positions). Pure: the world comes in as the interface of world.js.
// A node is a cell where the body can be held: standing (solid below), swimming at the surface (world.swimmable), or hanging
// on a ladder/vine (world.climbable). Moves, all of them things a player does with forward + jump (+ nothing):
//   walk      to one of the 8 neighbours at the same height (diagonals only when both side cells are open, no corner
//             clipping); into, out of and through water and climbable cells too (swimming costs SWIM per block)
//   up        one block up onto ground, cardinal only, with head room above the start (from ground, water or a ladder top)
//   drop      walk off an edge and fall 1..MAX_DROP blocks onto ground, or up to MAX_DROP_WATER into water or onto a
//             ladder/vine (which catches the fall), cardinal only
//   climb     one cell up a ladder/vine (hold jump), descend one cell down it (nothing held: the client slides down)
//   swim      one cell up or down inside the surface band of a water column
// No digging, no placing, no diving, no parkour: a target that needs them is reported unreachable.
const { standable, swimmable, climbable, passable, coreBits } = require('./world');
const core = require('../core');

const MAX_DROP = 3, MAX_DROP_WATER = 8;
const SWIM = 2.5, CLIMB = 1.5;      // costs per block relative to walking (water and ladders are 2-4 times slower)
const DIRS = [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]];

class Heap {
    constructor() { this.a = []; }
    get size() { return this.a.length; }
    push(x) {
        const a = this.a; a.push(x);
        for (let i = a.length - 1; i > 0;) { const p = (i - 1) >> 1; if (a[p].f <= a[i].f) break; [a[p], a[i]] = [a[i], a[p]]; i = p; }
    }
    pop() {
        const a = this.a, top = a[0], last = a.pop();
        if (a.length) {
            a[0] = last;
            for (let i = 0; ;) {
                const l = 2 * i + 1, r = l + 1; let m = i;
                if (l < a.length && a[l].f < a[m].f) m = l;
                if (r < a.length && a[r].f < a[m].f) m = r;
                if (m === i) break;
                [a[m], a[i]] = [a[i], a[m]]; i = m;
            }
        }
        return top;
    }
}

const free = (w, x, y, z) => passable(w.kindAt(x, y, z));
// The body can be moved through the cell (air, ladder, or water: water slows but does not block).
const open = (w, x, y, z) => { const k = w.kindAt(x, y, z); return passable(k) || k === 'water'; };

/** What holds the body in this cell: 'stand', 'swim', 'climb', or null (no node). */
function nodeKind(w, x, y, z) {
    if (standable(w, x, y, z)) return 'stand';
    if (swimmable(w, x, y, z)) return 'swim';
    if (climbable(w, x, y, z)) return 'climb';
    return null;
}

/** Neighbour nodes of a node with their move kind and cost. */
function neighbours(w, n) {
    const out = [];
    const here = n.kind || nodeKind(w, n.x, n.y, n.z);
    const push = (x, y, z, kind, move, cost) => out.push({ x, y, z, kind, move, cost: kind === 'swim' || here === 'swim' ? cost * SWIM : cost });
    for (const [dx, dz] of DIRS) {
        const x = n.x + dx, z = n.z + dz, diag = dx && dz;
        const k = nodeKind(w, x, n.y, z);
        if (k) {
            if (diag && !(open(w, n.x + dx, n.y, n.z) && open(w, n.x + dx, n.y + 1, n.z) && open(w, n.x, n.y, n.z + dz) && open(w, n.x, n.y + 1, n.z + dz))) continue;
            push(x, n.y, z, k, 'walk', diag ? Math.SQRT2 : 1);
            continue;
        }
        if (diag) continue;
        if (standable(w, x, n.y + 1, z) && open(w, n.x, n.y + 2, n.z)) { push(x, n.y + 1, z, 'stand', 'up', 2); continue; }
        if (here !== 'swim' && free(w, x, n.y, z) && free(w, x, n.y + 1, z)) {
            for (let d = 1; d <= MAX_DROP_WATER; d++) {
                if (d <= ((w.maxDrop && w.maxDrop()) || MAX_DROP) && standable(w, x, n.y - d, z)) { push(x, n.y - d, z, 'stand', 'drop', 1 + 0.5 * d); break; }
                if (swimmable(w, x, n.y - d, z)) { push(x, n.y - d, z, 'swim', 'drop', 1 + 0.2 * d); break; }
                if (climbable(w, x, n.y - d, z)) { push(x, n.y - d, z, 'climb', 'drop', 1 + 0.5 * d); break; }   // caught by a ladder
                if (!free(w, x, n.y - d, z)) break;
            }
        }
    }
    // Vertical: up a ladder (from the ladder, the ground at its foot, or the water at its foot), down a ladder, inside the
    // surface band of a water column.
    if (climbable(w, n.x, n.y + 1, n.z) && open(w, n.x, n.y + 2, n.z)) push(n.x, n.y + 1, n.z, 'climb', 'climb', CLIMB);
    if (here === 'climb') {
        const k = nodeKind(w, n.x, n.y - 1, n.z);
        if (k === 'climb' || k === 'stand') out.push({ x: n.x, y: n.y - 1, z: n.z, kind: k, move: 'descend', cost: CLIMB });
    }
    if (here === 'swim') {
        for (const dy of [1, -1]) if (swimmable(w, n.x, n.y + dy, n.z)) out.push({ x: n.x, y: n.y + dy, z: n.z, kind: 'swim', move: 'swim', cost: 1 });
    }
    return out;
}

/**
 * Plan from `start` (a standing cell) to the nearest cell satisfying `isGoal(cell)`, guided by the admissible-ish
 * estimate `h(cell)`. Returns {path: [cells from start to goal, each with .move], partial, expanded}; when the goal is
 * not found within `maxNodes`, `path` leads to the expanded cell with the lowest h and `partial` is true.
 * Returns null when start itself is no node (not standing, swimming or climbing).
 */
function* planStepsJs(w, start, isGoal, h, { maxNodes = 20000, slice = 600 } = {}) {
    const k0 = nodeKind(w, start.x, start.y, start.z);
    if (!k0) return null;
    const key = (c) => `${c.x},${c.y},${c.z}`;
    const open = new Heap(), seen = new Map();
    const s = { x: start.x, y: start.y, z: start.z, kind: k0, g: 0, f: h(start), parent: null, move: 'start' };
    seen.set(key(s), s); open.push(s);
    let best = s, expanded = 0;
    while (open.size && expanded < maxNodes) {
        const n = open.pop();
        if (n.closed) continue;
        n.closed = true; expanded++;
        if (expanded % slice === 0) yield expanded;                                   // a slice is done: the asynchronous driver lets other bots run now
        if (isGoal(n)) return { path: unwind(n), partial: false, expanded };
        if (n.f - n.g < best.f - best.g) best = n;
        for (const m of neighbours(w, n)) {
            const g = n.g + m.cost, k = key(m), old = seen.get(k);
            if (old && (old.closed || old.g <= g)) continue;
            const node = { ...m, g, f: g + h(m), parent: n };
            seen.set(k, node); open.push(node);
        }
    }
    return { path: unwind(best), partial: true, expanded };
}


// ---- the Rust version (rust/aipcore/src/walk.rs, CORE_RUST_WALK; docs/proposed/CORE-RUST-v1.md): the same searches, cell for cell, over the bot's chunk store. Only a real bot world
// (fromBot: `w.bot`, `w.sid`) qualifies; a test world made of a plain `kindAt` keeps this file's JS. A trap, or an error of the core itself, falls back to the JS search for that call.
const KINDS = ['stand', 'swim', 'climb'], MOVES = ['start', 'walk', 'up', 'drop', 'climb', 'descend', 'swim'];
const FALLBACK = Symbol('fallback');

function fellBack() { core.stats.walkFallbacks = (core.stats.walkFallbacks || 0) + 1; }

/** The table handle when the Rust search can serve this world and start, else null. */
function rustTable(w, start) {
    const bot = w.bot;
    if (!bot || typeof w.sid !== 'function' || !Number.isInteger(start.x) || !Number.isInteger(start.y) || !Number.isInteger(start.z) || !core.enabled('walk', bot)) return null;
    try { require('../core/table').contribute(coreBits); return core.table(bot.registry); } catch (_) { fellBack(); return null; }
}

/** One search in Rust, in slices (yields between them): the decoded out buffer, null for "no result", or FALLBACK. `make` is the export that starts it, `fns` the rule callbacks. */
function* rustRun(w, tbl, make, o, fns) {
    let cbErr = null;
    const wrapped = {};
    for (const k of Object.keys(fns)) { const f = fns[k]; wrapped[k] = (x, y, z) => { try { return f(x, y, z); } catch (e) { cbErr = e; throw e; } }; }
    const wid = core.world(w.sid), ctx = core.rules(wrapped);
    let h = 0;
    try {
        const a = core.f64in(o);
        try { h = core.call(make, tbl, wid, ctx, a[0], a[1]); } finally { core.free(a[0], a[2]); }
        for (;;) {
            const r = core.call('walk_step', h);
            if (r === 0) { yield 0; continue; }
            return r === 2 ? null : core.out();
        }
    } catch (e) {
        if (e === cbErr) throw e;                   // the caller's own callback threw: the JS search would have thrown it too
        fellBack(); return FALLBACK;
    } finally { if (h > 0) core.wasm().walk_drop(h); core.dropWorld(wid); core.release(ctx); }
}

const worldOpts = (w) => [w.noVines ? 1 : 0, w.avoidFloor && w.bot.__avoidFloor ? 1 : 0, Number((w.maxDrop && w.maxDrop()) || 0) || 0];
const avoidRule = (w) => (x, y, z) => (w.avoidFloor(x, y, z) ? 1 : 0);

function* planStepsRust(tbl, w, start, isGoal, h, { maxNodes = 20000, slice = 600 } = {}) {
    const c = isGoal.nativeCell;
    const nc = c && c === h.nativeCell && Number.isInteger(c.x) && Number.isInteger(c.y) && Number.isInteger(c.z) ? c : null;     // a goal that is just a cell needs no callback
    const fns = { 1: avoidRule(w) };
    if (!nc) { fns[2] = (x, y, z) => (isGoal({ x, y, z }) ? 1 : 0); fns[3] = (x, y, z) => Number(h({ x, y, z })); }
    const o = [...worldOpts(w), start.x, start.y, start.z, maxNodes, slice, nc ? 1 : 0, nc ? nc.x : 0, nc ? nc.y : 0, nc ? nc.z : 0, nc && nc.swim ? 1 : 0];
    const r = yield* rustRun(w, tbl, 'walk_plan_new', o, fns);
    if (r === FALLBACK || r === null) return r;
    const n = r[2], path = new Array(n);
    for (let i = 0; i < n; i++) { const b = 3 + 5 * i; path[i] = { x: r[b], y: r[b + 1], z: r[b + 2], kind: KINDS[r[b + 3]], move: MOVES[r[b + 4]] }; }
    return { path, partial: r[0] === 1, expanded: r[1] };
}

function* reachableStepsRust(tbl, w, start, { maxNodes = 1500, radius = 20, slice = 600 } = {}) {
    const r = yield* rustRun(w, tbl, 'walk_reach_new', [...worldOpts(w), start.x, start.y, start.z, maxNodes, radius, slice], { 1: avoidRule(w) });
    if (r === FALLBACK) return r;
    const n = r[0], cells = new Array(n), par = new Int32Array(n);
    for (let i = 0; i < n; i++) { const b = 1 + 5 * i; cells[i] = [r[b], r[b + 1], r[b + 2], r[b + 3]]; par[i] = r[b + 4]; }
    const R = radius, side = 2 * R + 1;
    const key = (x, y, z) => ((x - start.x + R) * side + (z - start.z + R)) * 1024 + (y - start.y + 512);
    const inside = (x, y, z) => Math.abs(x - start.x) <= R && Math.abs(z - start.z) <= R && Math.abs(y - start.y) < 512;
    let idx = null;                                                              // cell key -> index in `cells`, built on the first has/path (many reaches are only counted)
    const index = () => { if (!idx) { idx = new Map(); for (let i = 0; i < n; i++) idx.set(key(cells[i][0], cells[i][1], cells[i][2]), i); } return idx; };
    const path = (x, y, z) => {
        if (!inside(x, y, z) || !index().has(key(x, y, z))) return null;
        const out = [];
        for (let i = index().get(key(x, y, z)), g = 0; i >= 0 && g < 5000; g++, i = par[i]) out.push({ x: cells[i][0], y: cells[i][1], z: cells[i][2] });
        return out.reverse();
    };
    return { has: (x, y, z) => inside(x, y, z) && index().has(key(x, y, z)), cells, path };
}

function* planSteps(w, start, isGoal, h, opts = {}) {
    const tbl = rustTable(w, start);
    if (tbl !== null) { const r = yield* planStepsRust(tbl, w, start, isGoal, h, opts); if (r !== FALLBACK) return r; }
    return yield* planStepsJs(w, start, isGoal, h, opts);
}

function* reachableSteps(w, start, opts = {}) {
    const tbl = rustTable(w, start);
    if (tbl !== null) { const r = yield* reachableStepsRust(tbl, w, start, opts); if (r !== FALLBACK) return r; }
    return yield* reachableStepsJs(w, start, opts);
}

/** The planner run to the end in one go (every caller that does not mind blocking: the RL candidate lists, tests). */
function plan(w, start, isGoal, h, opts = {}) {
    const it = planSteps(w, start, isGoal, h, opts);
    for (;;) { const r = it.next(); if (r.done) return r.value; }
}

/**
 * The same search, in slices of `slice` expansions with the event loop given back in between (owner 2026-11-07). All bots of the work console live
 * in one Node process: a search of 20,000 cells for a cell nobody can reach took seconds and froze every other bot for that long, so one bot that
 * wandered stopped them all. Same result as `plan` (the slices only pause the loop).
 */
async function planAsync(w, start, isGoal, h, opts = {}) {
    const it = planSteps(w, start, isGoal, h, opts);
    for (;;) { const r = it.next(); if (r.done) return r.value; await new Promise((res) => setImmediate(res)); }
}

function unwind(n) {
    const out = [];
    for (; n; n = n.parent) out.push({ x: n.x, y: n.y, z: n.z, kind: n.kind, move: n.move });
    return out.reverse();
}

/**
 * Every node reachable from `start` within `maxNodes` expansions and `radius` blocks (Dijkstra over the same moves as plan):
 * {has(x, y, z), cells: [[x, y, z, cost], ...]}. What the RL candidate list uses to leave out targets the walker cannot reach.
 */
function reachable(w, start, opts = {}) {
    const it = reachableSteps(w, start, opts);
    for (;;) { const r = it.next(); if (r.done) return r.value; }
}

/** The same search as a generator that yields every `slice` expansions (see planAsync): `reachableAsync` lets the other bots run in between. */
function* reachableStepsJs(w, start, { maxNodes = 1500, radius = 20, slice = 600 } = {}) {
    const R = radius, side = 2 * R + 1;
    const key = (x, y, z) => ((x - start.x + R) * side + (z - start.z + R)) * 1024 + (y - start.y + 512);
    const inside = (x, y, z) => Math.abs(x - start.x) <= R && Math.abs(z - start.z) <= R && Math.abs(y - start.y) < 512;
    const done = new Map(), cells = [], par = new Map();                          // par: cell key -> its parent node (the way the search came), for `path`
    const k0 = nodeKind(w, start.x, start.y, start.z);
    if (k0) {
        const open = new Heap();
        open.push({ x: start.x, y: start.y, z: start.z, kind: k0, f: 0, p: null });
        while (open.size && cells.length < maxNodes) {
            const c = open.pop(), k = key(c.x, c.y, c.z);
            if (done.has(k)) continue;
            done.set(k, c.f); cells.push([c.x, c.y, c.z, c.f]); par.set(k, c.p);
            if (cells.length % slice === 0) yield cells.length;
            for (const m of neighbours(w, c)) if (inside(m.x, m.y, m.z) && !done.has(key(m.x, m.y, m.z))) { m.f = c.f + m.cost; m.p = c; open.push(m); }
        }
    }
    // The cells from the start to (x, y, z) along the search's own way (the shortest by the planner's costs), or null when the cell is not in the reach.
    const path = (x, y, z) => {
        if (!inside(x, y, z) || !done.has(key(x, y, z))) return null;
        const out = []; let n = { x, y, z };
        for (let g = 0; n && g < 5000; g++) { out.push({ x: n.x, y: n.y, z: n.z }); n = par.get(key(n.x, n.y, n.z)); }
        return out.reverse();
    };
    return { has: (x, y, z) => inside(x, y, z) && done.has(key(x, y, z)), cells, path };
}

async function reachableAsync(w, start, opts = {}) {
    const it = reachableSteps(w, start, opts);
    for (;;) { const r = it.next(); if (r.done) return r.value; await new Promise((res) => setImmediate(res)); }
}

module.exports = { plan, planAsync, planSteps, neighbours, reachable, reachableAsync, reachableSteps, nodeKind, MAX_DROP, MAX_DROP_WATER };
