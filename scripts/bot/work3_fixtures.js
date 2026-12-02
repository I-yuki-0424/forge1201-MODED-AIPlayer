'use strict';
// L3 fixtures of the work bot's part 3 (docs/proposed/bot-rust/work-bot.md section 8): the pure parts of reflex.js (dropBelow, escapeCell), gather.js
// (digPath, withHeadroom) and portal.js (beside) on generated worlds of kinds, the JS answers written for rust/aipbot/tests/work3_l3.rs.
//   docker run --rm --network none -v "$PWD":/w -w /w node:20-slim node scripts/bot/work3_fixtures.js [--out rust/aipbot/tests/fixtures]
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const reflex = require('../../src/work/bot/reflex');
const gather = require('../../src/work/jobs/gather');
const portal = require('../../src/work/bot/portal');

let seed = 20261202;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));

// a world of kinds (as work_bot_fixtures.js): {x0, y0, z0, nx, ny, nz, k}; outside the box: unknown
const KINDS = ['air', 'solid', 'partial', 'water', 'liquid', 'danger', 'climb', 'unknown'];
const LETTER = 'aspwldcu';
function world(nx, ny, nz, weights) {
    const x0 = ri(-40, 40), y0 = ri(-10, 80), z0 = ri(-40, 40), cells = [];
    const tot = weights.reduce((a, b) => a + b, 0);
    for (let i = 0; i < nx * ny * nz; i++) { let r = rnd() * tot, k = 0; while (r >= weights[k]) { r -= weights[k]; k++; } cells.push(LETTER[k]); }
    const k = cells.join('');
    const kindAt = (x, y, z) => { const a = x - x0, b = y - y0, c = z - z0; if (a < 0 || b < 0 || c < 0 || a >= nx || b >= ny || c >= nz) return 'unknown'; return KINDS[LETTER.indexOf(k[(b * nz + c) * nx + a])]; };
    return { spec: { x0, y0, z0, nx, ny, nz, k }, w: { kindAt }, cell: () => ({ x: x0 + ri(0, nx - 1), y: y0 + ri(0, ny - 1), z: z0 + ri(0, nz - 1) }) };
}
const strip = (v) => JSON.parse(JSON.stringify(v === undefined ? null : v));

const out = { worlds: [] };
for (let n = 0; n < 150; n++) {
    const rocky = n % 2 === 0;
    const W = world(ri(6, 14), ri(6, 14), ri(6, 14), rocky ? [3, 14, 0.5, 0.6, 0.2, 0.3, 0.3, 0.1] : [10, 7, 1, 1, 0.4, 0.4, 0.4, 0.2]);
    const w = W.w, cases = [];
    for (let i = 0; i < 30; i++) {
        const a = W.cell(), b = W.cell(), max = ri(1, 6), limit = ri(1, 40), r = ri(1, 6);
        const core = gather.digPath(w, a, max);
        cases.push({
            a, b, max, limit, r,
            drop: reflex.dropBelow(w.kindAt, a.x, a.y, a.z, limit),
            escape: strip(reflex.escapeCell(w.kindAt, a, r)),
            dig: strip(core),
            head: core ? strip(gather.withHeadroom(w, core, a)) : null,
            beside: strip(portal.beside(w, a, b)),
        });
    }
    out.worlds.push({ world: W.spec, cases });
}
fs.mkdirSync(OUT, { recursive: true });
const file = path.join(OUT, 'work3_l3.json.gz');
fs.writeFileSync(file, zlib.gzipSync(Buffer.from(JSON.stringify(out))));
console.log(`${file}: ${out.worlds.length} worlds, ${out.worlds.reduce((n, x) => n + x.cases.length, 0)} cases`);
