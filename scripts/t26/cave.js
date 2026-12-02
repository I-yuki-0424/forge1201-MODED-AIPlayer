'use strict';
// move_b's start finder (setup, never grading): the nearest real cave and its lowest standable cell. `at(x, y, z)` is ASYNC and returns a block-like ({name, boundingBox}) or null when the
// chunk is not loaded: scripts/t26/reads.js `reader(svc).block` (the work service's world reads, both runtimes). Before TASK-20261201-087 it was the same code with `bot.blockAt` and
// no awaits (tests/test_t26_reads_pure.js keeps that version and shows both give the same cave on generated worlds).
const AIRY = (b) => !!b && (b.name === 'air' || b.name === 'cave_air');

/** The nearest real cave (a connected body of 200+ cells of air under a roof: rock between it and the sky) and its lowest standable cell, read from the loaded chunks. */
async function findCave(at, c, R = 56) {
    const tops = new Map();
    const top = async (x, z) => { const k = `${x},${z}`; if (tops.has(k)) return tops.get(k); let t = null; for (let y = 200; y >= -60; y--) { const b = await at(x, y, z); if (!b) break; if (!AIRY(b) && b.boundingBox === 'block' && !/leaves|water/.test(b.name)) { t = y; break; } } tops.set(k, t); return t; };
    const roofed = async (x, y, z) => { const t = await top(x, z); return t !== null && y < t - 2; };
    const seen = new Set(), key = (x, y, z) => `${x},${y},${z}`;
    const cols = [];
    for (let dx = -R; dx <= R; dx += 3) for (let dz = -R; dz <= R; dz += 3) cols.push([c.x + dx, c.z + dz, Math.hypot(dx, dz)]);
    cols.sort((a, b) => a[2] - b[2]);
    for (const [x, z] of cols) {
        const t = await top(x, z); if (t === null) continue;
        for (let y = t - 3; y >= -58; y--) {
            const b = await at(x, y, z); if (!b) break;
            if (!AIRY(b) || seen.has(key(x, y, z))) continue;
            // a body of underground air: flood it (6-neighbour, air under a roof only), at most 20000 cells
            const q = [[x, y, z]], body = []; seen.add(key(x, y, z));
            while (q.length && body.length < 20000) {
                const [a, bb, d] = q.pop(); body.push([a, bb, d]);
                for (const [ox, oy, oz] of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]) {
                    const nx = a + ox, ny = bb + oy, nz = d + oz, k = key(nx, ny, nz); if (seen.has(k)) continue;
                    if (Math.abs(nx - c.x) > R + 24 || Math.abs(nz - c.z) > R + 24) continue;
                    const n = await at(nx, ny, nz); if (!n || !AIRY(n) || !(await roofed(nx, ny, nz))) continue;
                    seen.add(k); q.push([nx, ny, nz]);
                }
            }
            if (body.length < 200) continue;
            // the lowest cell to stand on: air for feet and head, a full block under it, no liquid beside the feet
            const stand = [];
            for (const [a, bb, d] of body) {
                const f = await at(a, bb - 1, d), h = await at(a, bb + 1, d);
                if (f && f.boundingBox === 'block' && !/lava|water|magma/.test(f.name) && AIRY(h)) stand.push([a, bb, d]);
            }
            const open = [];
            for (const [a, bb, d] of stand) {
                let wet = false;
                for (const [ox, oz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) if (/lava|water/.test(((await at(a + ox, bb, d + oz)) || {}).name || '')) { wet = true; break; }
                if (!wet) open.push([a, bb, d]);
            }
            if (!open.length) continue;
            open.sort((p, q2) => p[1] - q2[1]);
            const [sx, sy, sz] = open[0];
            return { x: sx, y: sy, z: sz, cells: body.length, surface: await top(sx, sz), depth: (await top(sx, sz)) - sy };
        }
    }
    return null;
}

/** The finder as it was before TASK-20261201-087: `bot.blockAt`, no awaits. Kept for READS_CROSSCHECK=1 (JS runtime): the same cave from the bot's chunks and from the service's, at the same moment. */
function findCaveBot(bot, c, R = 56) {
    const { Vec3 } = require('vec3'), at = (x, y, z) => bot.blockAt(new Vec3(x, y, z)), tops = new Map();
    const top = (x, z) => { const k = `${x},${z}`; if (tops.has(k)) return tops.get(k); let t = null; for (let y = 200; y >= -60; y--) { const b = at(x, y, z); if (!b) break; if (!AIRY(b) && b.boundingBox === 'block' && !/leaves|water/.test(b.name)) { t = y; break; } } tops.set(k, t); return t; };
    const roofed = (x, y, z) => { const t = top(x, z); return t !== null && y < t - 2; };
    const seen = new Set(), key = (x, y, z) => `${x},${y},${z}`, cols = [];
    for (let dx = -R; dx <= R; dx += 3) for (let dz = -R; dz <= R; dz += 3) cols.push([c.x + dx, c.z + dz, Math.hypot(dx, dz)]);
    cols.sort((a, b) => a[2] - b[2]);
    for (const [x, z] of cols) {
        const t = top(x, z); if (t === null) continue;
        for (let y = t - 3; y >= -58; y--) {
            const b = at(x, y, z); if (!b) break;
            if (!AIRY(b) || seen.has(key(x, y, z))) continue;
            const q = [[x, y, z]], body = []; seen.add(key(x, y, z));
            while (q.length && body.length < 20000) {
                const [a, bb, d] = q.pop(); body.push([a, bb, d]);
                for (const [ox, oy, oz] of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]) {
                    const nx = a + ox, ny = bb + oy, nz = d + oz, k = key(nx, ny, nz); if (seen.has(k)) continue;
                    if (Math.abs(nx - c.x) > R + 24 || Math.abs(nz - c.z) > R + 24) continue;
                    const n = at(nx, ny, nz); if (!n || !AIRY(n) || !roofed(nx, ny, nz)) continue;
                    seen.add(k); q.push([nx, ny, nz]);
                }
            }
            if (body.length < 200) continue;
            const stand = body.filter(([a, bb, d]) => { const f = at(a, bb - 1, d), h = at(a, bb + 1, d); return f && f.boundingBox === 'block' && !/lava|water|magma/.test(f.name) && AIRY(h); })
                .filter(([a, bb, d]) => ![[1, 0], [-1, 0], [0, 1], [0, -1]].some(([ox, oz]) => /lava|water/.test((at(a + ox, bb, d + oz) || {}).name || '')));
            if (!stand.length) continue;
            stand.sort((p, q2) => p[1] - q2[1]);
            const [sx, sy, sz] = stand[0];
            return { x: sx, y: sy, z: sz, cells: body.length, surface: top(sx, sz), depth: top(sx, sz) - sy };
        }
    }
    return null;
}

module.exports = { findCave, findCaveBot, AIRY };
