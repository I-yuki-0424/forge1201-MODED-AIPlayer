'use strict';
// The command stack router's standing-cell search in Rust (rust/aipcore/src/stack.rs; JS original: src/stack/router.js `standCells`).
const core = require('./index');
const kinds = require('./kinds');
const { shapesOf } = require('../skills/world');
const { EYE } = require('../skills/geometry');

const aims = new WeakMap();           // registry -> aim table handle

/** What a ray can hit per state, as world.js `shapesOf` and `shapesAt.outline` see it (rows: first box, count, outline). */
function aimRows(registry) {
    const Block = require('prismarine-block')(registry), n = registry.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId + 1), 0);
    const ints = new Uint32Array(n * 3), boxes = [];
    for (let s = 0; s < n; s++) {
        let b; try { b = Block.fromStateId(s, 0); } catch (_) { b = null; }
        const named = !!(b && b.name), sh = named ? shapesOf(b) : [];
        ints[s * 3] = boxes.length / 6; ints[s * 3 + 1] = sh.length;
        for (const q of sh) boxes.push(q[0], q[1], q[2], q[3], q[4], q[5]);
        ints[s * 3 + 2] = named && /^(air|cave_air|void_air|water|lava|bubble_column)$/.test(b.name) ? 0 : 1;
    }
    return { ints, boxes: Float64Array.from(boxes) };
}

function aim(registry) {
    let h = aims.get(registry);
    if (!h) {
        const r = aimRows(registry), a = core.u32in(r.ints), b = core.f64in(r.boxes);
        try { h = core.call('stack_aim_load', a[0], a[1], b[0], b[1]); } finally { core.free(a[0], a[2]); core.free(b[0], b[2]); }
        aims.set(registry, h);
    }
    return h;
}

/** Can the search take these numbers (a block cell, or an entity position, and where the bot is)? */
function numbersOk(t, here) {
    const cell = [t.x, t.y, t.z].every(Number.isInteger);
    return cell && [here.x, here.y, here.z].every(Number.isFinite) && (t.kind !== 'entity' || (t.pos && Number.isFinite(t.pos.x) && Number.isFinite(t.pos.z)));
}

/** The cells (as router.js `standCells`; same order). `reach` / `entityReach`: AIM_REACH - 0.5 and ENTITY_REACH - 0.8, as the JS computes them. */
function standCells(bot, w, t, here, radius, limit, reach, entityReach) {
    const table = kinds.table(bot), ah = aim(bot.registry), wid = kinds.worldId(w), ctx = kinds.avoidRules(bot, w);
    const kind = t.kind === 'entity' ? 2 : t.name === 'place' ? 1 : 0;
    const a = Float64Array.of(table, ah, wid, ctx, kind, t.x, t.y, t.z, kind === 2 ? t.pos.x : 0, kind === 2 ? t.pos.z : 0, here.x, here.y, here.z, radius, limit, reach, entityReach, EYE);
    const [ptr, n, bytes] = core.f64in(a);
    let r;
    try { r = core.call('stack_stand', ptr, n); } finally { core.free(ptr, bytes); if (ctx) core.release(ctx); }
    const o = core.out(), out = [];
    for (let i = 0; i < r; i++) out.push({ x: o[i * 3], y: o[i * 3 + 1], z: o[i * 3 + 2] });
    return out;
}

module.exports = { standCells, numbersOk, aimRows };
