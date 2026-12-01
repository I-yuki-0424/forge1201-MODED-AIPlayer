'use strict';
// mine_b's grader (orchestrator ruling 2026-11-28): a block the bots must not break is not "dirty". The cells of a dirty layer that `mine` refuses by rule (skills/commands/block.js
// refusal(): a box or bed no bot placed, a tagged block, outside a pit worker's work area) are listed as "fixtures kept"; a layer whose only non-air cells are such fixtures is clean.
// `nameAt(x, y, z)` -> block name or null (unloaded), `refuse(cell, name)` -> truthy when mine refuses it; both may be async. Returns { dirty: [y...], fixtures: [[x, y, z, name]...] }.
// The test reads the names from the SERVER (serverNameAt, RCON; docs/proposed/bot-rust/test-reads.md: grading never reads the bot's world).
const OPEN = /^(air|cave_air|void_air)$/;
async function fixturesKept(layers, box, nameAt, refuse) {
    const dirty = [], fixtures = [];
    for (const y of layers) {
        let other = false; const here = [];
        for (let x = box.x0; x <= box.x1 && !other; x++) for (let z = box.z0; z <= box.z1; z++) {
            const n = await nameAt(x, y, z);
            if (n === null || n === undefined) { other = true; break; }          // not loaded: no judgement, the layer stays dirty
            const b = String(n).replace(/^minecraft:/, '');
            if (OPEN.test(b)) continue;
            if (await refuse({ x, y, z }, b)) here.push([x, y, z, b]); else { other = true; break; }
        }
        if (other) dirty.push(y); else fixtures.push(...here);
    }
    return { dirty, fixtures };
}

// What `refuse` can tell apart by name (skills/fixtures.js BOX and BED; a tagged site refuses whatever its name): the server is asked for these, any other block is 'other'.
const BOXES = ['chest', 'trapped_chest', 'barrel', 'ender_chest', 'shulker_box'];
const COLOURS = ['white', 'orange', 'magenta', 'light_blue', 'yellow', 'lime', 'pink', 'gray', 'light_gray', 'cyan', 'purple', 'blue', 'brown', 'green', 'red', 'black'];

/**
 * The cell's name as the SERVER has it, by `execute if block` (one answer per test): 'air' (the tag minecraft:air: air, cave_air, void_air), a box (chest, trapped_chest, barrel,
 * ender_chest, [colour_]shulker_box), a bed ('<colour>_bed'), or 'other' for any block `mine` has no name rule for. null when the cell is not loaded (the server says so).
 * `cmd(c)` sends one command (colour codes stripped by the caller's helper). The cost is one command for air, up to 7 for another block.
 */
function serverNameAt(cmd) {
    const strip = (s) => String(s).replace(/\x1b\[[0-9;]*m/g, '').replace(/§./g, '').trim();
    return async (x, y, z) => {
        const test = async (id) => {
            const o = strip(await cmd(`execute if block ${x} ${y} ${z} ${id}`));
            if (/^Test passed/.test(o)) return true;
            if (/^Test failed/.test(o)) return false;
            if (/not loaded|unloaded/i.test(o)) return null;
            throw new Error(`rcon "execute if block ${x} ${y} ${z} ${id}": ${o.slice(0, 120)}`);
        };
        let r = await test('#minecraft:air'); if (r === null) return null; if (r) return 'air';
        for (const n of BOXES) if (await test(`minecraft:${n}`)) return n;
        if (await test('#minecraft:shulker_boxes')) { for (const c of COLOURS) if (await test(`minecraft:${c}_shulker_box`)) return `${c}_shulker_box`; return 'shulker_box'; }
        if (await test('#minecraft:beds')) { for (const c of COLOURS) if (await test(`minecraft:${c}_bed`)) return `${c}_bed`; return 'white_bed'; }
        return 'other';
    };
}
module.exports = { fixturesKept, serverNameAt, BOXES, COLOURS };
