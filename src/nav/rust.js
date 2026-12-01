'use strict';
// NAV in Rust (TASK-20261201-086, docs/proposed/CORE-RUST-v1.md, rust/aipcore/src/nav.rs): the search of plan.js run by the wasm core, same result as the JS (path, costs, dug cells, expanded).
// plan.js `searchSteps` asks `eligible` first: the part is on (core.enabled('nav', bot)), the world is a real bot world (world.js fromBot with state ids), the goal came from cellGoal /
// surfaceGoal (they carry `spec`), and a custom `score` says what it is (`score.nav`, go.js). Anything else, and any trap or exception inside the Rust call, runs the JS version.
//
// What Rust reads: the world by state id (core.worldOf), world.js's kind per state as the flag bits NAV_K0..2 (computed below from kindOf itself), FALLING and the sky-blocking names as bits,
// and the caller's rules by kind (nav.rs R_*): the pack's dig cost by name, protectedCell, keep, isTemp, avoidFloor. Each is asked once per cell and slice (the world is re-read after a yield).
const core = require('../core');
const T = require('../core/table');
const { BIT } = require('../core/flags');
const { kindOf } = require('../skills/world');
const P = require('./plan');

const KIND_CODE = { partial: 0, air: 1, solid: 2, water: 3, climb: 4, liquid: 5, danger: 6 };          // 7: a vine (climb, or air for a bot with __noVines)
const NODE_KINDS = ['stand', 'swim', 'climb'];
const MOVES = ['start', 'walk', 'dig', 'drop', 'bridge', 'up', 'pillar', 'descend', 'digdown', 'climb', 'swim'];          // nav.rs `M`
const FLAGS = { noDig: 1, noPlace: 2, dig: 4, protect: 8, keep: 16, temp: 32, avoid: 64, foreignFloor: 128, noVines: 256 };
const stats = { rust: 0, js: 0, traps: 0, lastError: null };

/** The table contributor: world.js's kind of the state, the name tests of plan.js. */
function contributor(b, set) {
    let c = KIND_CODE[kindOf(b)];
    if (b.name === 'vine' && c === KIND_CODE.climb) c = 7;
    if (c & 1) set(BIT.NAV_K0);
    if (c & 2) set(BIT.NAV_K1);
    if (c & 4) set(BIT.NAV_K2);
    if (P.SKY_BLOCK.test(b.name)) set(BIT.NAV_NOSKY);
    if (P.FALLING.test(b.name)) set(BIT.NAV_FALLING);
}

const fin = (...v) => v.every((n) => Number.isFinite(n));
function specOk(g) {
    if (!g) return false;
    if (g.type === 'cell') return fin(g.tx, g.tz, g.near, g.nearY) && (Number.isNaN(g.ty) || Number.isFinite(g.ty));
    return g.type === 'surface' && fin(g.S);
}

/** Can the Rust core run this search? */
function eligible(w, start, goal, o) {
    if (!w || !w.bot || !w.sid || !goal || !goal.spec) return false;
    if (!core.enabled('nav', w.bot)) return false;
    const bot = w.bot;
    if (!bot.registry || !bot.world || typeof bot.world.getColumnAt !== 'function') return false;
    if (o.score && !(o.score.nav && (o.score.nav.y0 === null || Number.isFinite(o.score.nav.y0)))) return false;
    if (!(Number.isInteger(start.x) && Number.isInteger(start.y) && Number.isInteger(start.z))) return false;
    if (o.dig && typeof o.dig !== 'function') return false;
    return specOk(goal.spec);
}

/** A trap or an exception inside the Rust call: counted, the caller runs the JS version. */
function trapped(e) { stats.traps++; stats.lastError = e && e.message; stats.js++; }

function decode(a) {
    const path = [];
    let i = 3;
    for (let n = 0; n < a[2]; n++) {
        const node = { x: a[i], y: a[i + 1], z: a[i + 2], kind: NODE_KINDS[a[i + 3]], move: MOVES[a[i + 4]], placed: a[i + 5] === 1, g: a[i + 6], dig: [], place: null };
        const nd = a[i + 7]; i += 8;
        for (let d = 0; d < nd; d++, i += 3) node.dig.push({ x: a[i], y: a[i + 1], z: a[i + 2] });
        if (a[i++] === 1) { node.place = { x: a[i], y: a[i + 1], z: a[i + 2] }; i += 3; }
        path.push(node);
    }
    return { path, partial: a[0] === 1, expanded: a[1] };
}

/** The generator of plan.js `jsSteps`, run by Rust: yields the expansions at each slice, returns { path, partial, expanded } or null. */
function* steps(w, start, goal, o) {
    const bot = w.bot, g = goal.spec;
    const nm = (x, y, z) => String((w.nameAt && w.nameAt(x, y, z)) || '').replace(/^minecraft:/, '');
    const fns = {};
    let f = 0;
    if (o.noDig) f |= FLAGS.noDig;
    if (o.noPlace) f |= FLAGS.noPlace;
    if (o.dig) { f |= FLAGS.dig; fns[1] = (x, y, z) => { const c = o.dig(nm(x, y, z)); return c === null || c === undefined ? NaN : c; }; }
    if (o.protectedCell) { f |= FLAGS.protect; fns[2] = (x, y, z) => !!o.protectedCell(x, y, z); }
    if (o.keep) { f |= FLAGS.keep; fns[3] = (x, y, z) => !!o.keep(x, y, z); }
    if (o.isTemp) { f |= FLAGS.temp; fns[4] = (x, y, z) => !!o.isTemp(x, y, z); }
    if (w.avoidFloor) { f |= FLAGS.avoid; fns[5] = (x, y, z) => !!w.avoidFloor(x, y, z); }
    if (o.foreignFloor) f |= FLAGS.foreignFloor;
    if (w.noVines) f |= FLAGS.noVines;
    const surface = g.type === 'surface';
    const p = [core.table(bot.registry), core.worldOf(bot), 0, f, o.maxNodes || 16000, o.slice || 700, o.radius || 96, o.weight || 1.5,
        Number.isFinite(o.blocks) ? o.blocks : Infinity, o.maxDrop || (w.maxDrop && w.maxDrop()) || P.MAX_DROP,
        start.x, start.y, start.z, start.placed ? 1 : 0, start.ground ? 1 : 0,
        surface ? 1 : 0, surface ? g.S : g.tx, surface ? NaN : g.ty, surface ? 0 : g.tz, surface ? 0 : g.near, surface ? 0 : g.nearY,
        o.score && o.score.nav.y0 !== null ? o.score.nav.y0 : NaN];
    const ctx = core.rules(fns);
    p[2] = ctx;
    let h = 0;
    stats.rust++;
    try {
        const [ptr, n, bytes] = core.f64in(p);
        try { h = core.call('nav_open', ptr, n); } finally { core.free(ptr, bytes); }
        if (h === 0) return null;
        for (;;) {
            const e = core.call('nav_step', h, bot.__avoidFloor ? 1 : 0);
            if (e === 0) break;
            yield e;
        }
        core.call('nav_result', h);
        return decode(core.out());
    } finally {
        if (h > 0) core.wasm().nav_close(h);
        core.release(ctx);
    }
}

// registered on first use: a contributor added later rebuilds the registry's table once
T.contribute(contributor);

module.exports = { eligible, steps, trapped, contributor, stats, KIND_CODE, MOVES };
