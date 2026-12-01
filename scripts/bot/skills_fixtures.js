'use strict';
// L3 parity fixtures of rust/aipbot/src/skills and src/stack (TASK-20261201-087, docs/proposed/bot-rust/skills.md): the JS originals on generated
// cases, written as JSON lines (record.js's encoding: -0 and non-finite numbers tagged) that rust/aipbot/tests/skills_l3.rs replays exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w -e CORE_RUST=0 node:20-slim node scripts/bot/skills_fixtures.js [--cases N]
//
// skills_states.jsonl.gz  world.js kindOf / shapesOf / isInteractive for every block state of 1.21.1; gui.js fuelValue for every item name
// skills_world.jsonl.gz   random worlds: world.js standable / swimmable / climbable, planner.js nodeKind, motion.js clearLine / supportCell /
//                         stepOffCell / feetCell, geometry.js aimPoints / raycast / lookAngles / angleDiff / distToBox, block.js supports /
//                         tunnelCells / tunnelProblem / faceToward / overlaps, preconditions.js cubeDist, planner.js plan and reachable
// skills_decide.jsonl.gz  router.js decide on random worlds, goals, unmet conditions and router states (the JS standCells and reach search)
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { Vec3 } = require('vec3');
const { enc } = require('./corpus/record');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const CASES = Number(arg('--cases', 60));
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');
const VERSION = '1.21.1';

const registry = require('prismarine-registry')(VERSION);
const Block = require('prismarine-block')(registry);
const W = require(path.join(ROOT, 'src/skills/world.js'));
const G = require(path.join(ROOT, 'src/skills/geometry.js'));
const M = require(path.join(ROOT, 'src/skills/motion.js'));
const P = require(path.join(ROOT, 'src/skills/planner.js'));
const B = require(path.join(ROOT, 'src/skills/commands/block.js'));
const PRE = require(path.join(ROOT, 'src/skills/preconditions.js'));
const GUI = require(path.join(ROOT, 'src/skills/commands/gui.js'));
const R = require(path.join(ROOT, 'src/stack/router.js'));

let seed = 0x51c1e5;
function rnd() { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }
const pick = (a) => a[Math.floor(rnd() * a.length)];
const ri = (lo, hi) => lo + Math.floor(rnd() * (hi - lo + 1));
const rf = (lo, hi) => lo + rnd() * (hi - lo);

function state(name, props) { return Block.fromProperties(name, props || {}, 0).stateId; }
const PALETTE = [
    ['air'], ['air'], ['air'], ['air'], ['stone'], ['stone'], ['dirt'], ['oak_slab', { type: 'bottom' }], ['oak_slab', { type: 'top' }], ['water', { level: 0 }], ['lava', { level: 0 }],
    ['ladder', { facing: 'north' }], ['vine'], ['scaffolding'], ['magma_block'], ['cactus'], ['oak_fence'], ['white_carpet'], ['oak_trapdoor', { open: true, facing: 'east', half: 'bottom' }],
    ['snow', { layers: 3 }], ['powder_snow'], ['bubble_column'], ['dirt_path'], ['glass'], ['mud'], ['soul_sand'], ['farmland'], ['seagrass'], ['kelp'],
    ['lever', { face: 'wall', facing: 'north' }], ['stone_button', { face: 'floor' }], ['torch'], ['oak_fence_gate', { open: true }], ['cobweb'], ['short_grass'], ['chest'], ['crafting_table'],
    ['oak_door'], ['obsidian'], ['sand'], ['oak_leaves'], ['furnace'], ['barrel'],
].map(([n, p]) => state(n, p));
const SOLID = [state('stone'), state('dirt'), state('grass_block')];

/** A random world in the box (outside: air), some columns not loaded; the world.js interface over it. */
function world(box) {
    const cells = new Map(), unloaded = new Set();
    for (let x = box[0]; x <= box[3]; x++) for (let y = box[1]; y <= box[4]; y++) for (let z = box[2]; z <= box[5]; z++) {
        const floor = y <= box[1] + 1 && rnd() < 0.75;
        cells.set(`${x},${y},${z}`, floor ? pick(SOLID) : pick(PALETTE));
    }
    if (rnd() < 0.3) unloaded.add(`${ri(box[0], box[3])},${ri(box[2], box[5])}`);
    const sid = (x, y, z) => (unloaded.has(`${x},${z}`) ? null : (cells.get(`${x},${y},${z}`) ?? 0));
    const blockAt = (x, y, z) => { const s = sid(x, y, z); if (s === null) return null; const b = Block.fromStateId(s, 0); b.position = new Vec3(x, y, z); return b; };
    const w = {
        blockAt,
        kindAt: (x, y, z) => W.kindOf(blockAt(x, y, z)),
        shapesAt: (x, y, z) => W.shapesOf(blockAt(x, y, z)),
        nameAt: (x, y, z) => blockAt(x, y, z)?.name ?? null,
        avoidFloor: () => false,
        maxDrop: () => 0,
    };
    const OUTLINE = [[0.125, 0, 0.125, 0.875, 0.8125, 0.875]];
    w.shapesAt.outline = (x, y, z) => { const n = String(w.nameAt(x, y, z) || ''); return !n || /^(air|cave_air|void_air|water|lava|bubble_column)$/.test(n.replace(/^minecraft:/, '')) ? [] : OUTLINE; };
    const dump = () => ({ cells: [...cells].filter(([, s]) => s !== 0).map(([k, s]) => [...k.split(',').map(Number), s]), unloaded: [...unloaded].map((k) => k.split(',').map(Number)) });
    return { w, dump };
}

function gz(name, lines) {
    fs.mkdirSync(OUT, { recursive: true });
    const buf = zlib.gzipSync(Buffer.from(lines.map((l) => enc(l)).join('\n') + '\n'), { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), buf);
    console.log(`${name}: ${lines.length} lines, ${buf.length} bytes`);
}

function states() {
    const n = registry.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId + 1), 0), lines = [];
    for (let s = 0; s < n; s++) {
        let b = null;
        try { b = Block.fromStateId(s, 0); } catch (_) { /* none */ }
        lines.push({ s, kind: W.kindOf(b && b.name ? b : null), shapes: W.shapesOf(b), inter: W.isInteractive(b ? b.name : '') });
    }
    for (const it of registry.itemsArray) lines.push({ item: it.name, fuel: GUI.fuelValue(it.name) });
    return lines;
}

const BOX = [0, 60, 0, 9, 67, 9];
const cellIn = () => [ri(BOX[0] - 1, BOX[3] + 1), ri(BOX[1] - 1, BOX[4] + 1), ri(BOX[2] - 1, BOX[5] + 1)];
const posIn = () => ({ x: rf(BOX[0], BOX[3] + 1), y: rf(BOX[1], BOX[4] + 1), z: rf(BOX[2], BOX[5] + 1) });
const C = (c) => ({ x: c[0], y: c[1], z: c[2] });

function worldCases() {
    const lines = [];
    for (let c = 0; c < CASES; c++) {
        const { w, dump } = world(BOX), q = [];
        for (let i = 0; i < 60; i++) {
            const [x, y, z] = cellIn();
            q.push({ t: 'cell', c: [x, y, z], kind: w.kindAt(x, y, z), st: W.standable(w, x, y, z), sw: W.swimmable(w, x, y, z), cl: W.climbable(w, x, y, z), nk: P.nodeKind(w, x, y, z),
                shapes: w.shapesAt(x, y, z), outline: w.shapesAt.outline(x, y, z), name: w.nameAt(x, y, z), supports: B.supports(w, C([x, y, z])),
                stepOff: M.stepOffCell(w, C([x, y, z])) });
        }
        for (let i = 0; i < 25; i++) {
            const p = posIn(), q2 = posIn(), y = ri(BOX[1], BOX[4]);
            q.push({ t: 'line', p, q: q2, y, r: M.clearLine(w, p, q2, y), sup: M.supportCell(w, p), feet: M.feetCell(p) });
        }
        for (let i = 0; i < 25; i++) {
            const eye = posIn(), cell = cellIn(), reach = pick([4.2, 4.5, 64]), face = rnd() < 0.3 ? ri(0, 5) : null, limit = pick([1, 4, 5]);
            q.push({ t: 'aim', eye, cell, reach, face, limit, r: G.aimPoints(eye, C(cell), w.shapesAt, { reach, face, limit }) });
            const yaw = rf(-4, 4), pitch = rf(-1.6, 1.6), d = G.viewDir(yaw, pitch), max = pick([3, 4.5, 64]);
            const lp = posIn();
            q.push({ t: 'ray', o: eye, cell, yaw, pitch, d, max, r: G.raycast(eye, d, max, w.shapesAt), lp, look: G.lookAngles(eye, lp), ad: G.angleDiff(yaw, pitch * 3),
                face: B.faceToward(eye, C(cell)), ov: B.overlaps(eye, C(cell)), cube: PRE.cubeDist(eye, C(cell)) });
            const bx = [rf(0, 9), rf(60, 66), rf(0, 9)];
            q.push({ t: 'box', p: eye, b: G.entityBox({ x: bx[0], y: bx[1], z: bx[2] }, rf(0.2, 1.4), rf(0.3, 2.5)) });
            q[q.length - 1].r = G.distToBox(eye, q[q.length - 1].b);
        }
        for (let i = 0; i < 12; i++) {
            const f = cellIn(), dir = pick(['north', 'south', 'east', 'west']), dy = ri(-1, 1);
            q.push({ t: 'tunnel', f, dir, dy, cells: B.tunnelCells(C(f), dir, dy), why: B.tunnelProblem(w, C(f), dir, dy) });
        }
        for (let i = 0; i < 6; i++) {
            const s = cellIn(), g = cellIn(), maxNodes = pick([50, 400, 2000]);
            const goal = M.cellGoal(C(g), 'g', { swim: rnd() < 0.2 });
            const r = P.plan(w, C(s), goal.isGoal, goal.h, { maxNodes });
            q.push({ t: 'plan', s, g, swim: !!goal.isGoal.nativeCell.swim, maxNodes, r: r && { path: r.path.map((n) => [n.x, n.y, n.z, n.kind, n.move]), partial: r.partial, expanded: r.expanded } });
            const rm = pick([100, 2500]), rr = pick([5, 32]), re = P.reachable(w, C(s), { maxNodes: rm, radius: rr });
            q.push({ t: 'reach', s, maxNodes: rm, radius: rr, cells: re.cells });
        }
        lines.push({ world: dump(), q });
    }
    return lines;
}

const NEEDS = [{ need: 'in_reach', dist: 6, max: 4.2 }, { need: 'line_of_sight', target: 'x' }, { need: 'chunk_loaded' }, { need: 'cell_free' }, { need: 'tool_held', item: 'stone_pickaxe' },
    { need: 'item_held', item: 'cobblestone' }, { need: 'item_in_pack', item: 'torch', count: 3 }, { need: 'item_in_pack', item: 'oak_planks' }, { need: 'no_player_on_it', player: 'p' }];

async function decideCases() {
    const lines = [];
    for (let c = 0; c < CASES; c++) {
        const { w, dump } = world(BOX), q = [];
        for (let i = 0; i < 6; i++) {
            const here = cellIn(), name = pick(['mine', 'place', 'activate', 'set_contents', 'tunnel', 'attack']);
            const t = rnd() < 0.15 ? [ri(40, 60), ri(60, 67), ri(-20, 20)] : cellIn();
            const unmet = NEEDS.filter(() => rnd() < 0.3), st = { travelled: ri(0, 3), escaped: ri(0, 2) };
            const deps = { bot: { entities: {}, entity: { position: new Vec3(here[0] + 0.5, here[1], here[2] + 0.5) } }, w, here: () => C(here) };
            const args = name === 'attack' ? { entity: 7 } : name === 'tunnel' ? { dir: 'north', dy: 0 } : C(t);
            const d = await R.decide(deps, { name, args }, unmet, st);
            q.push({ here, name, args, unmet, st, d });
        }
        lines.push({ world: dump(), q });
    }
    return lines;
}

(async () => {
    gz('skills_states.jsonl.gz', states());
    gz('skills_world.jsonl.gz', worldCases());
    gz('skills_decide.jsonl.gz', await decideCases());
})().catch((e) => { console.error(e); process.exit(1); });
