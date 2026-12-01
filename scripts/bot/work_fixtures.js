'use strict';
// Parity fixtures of rust/aipbot/src/{work,build} (TASK-20261201-087 stage 3, docs/proposed/bot-rust/work-data.md): the JS originals of the work layer's
// data model run over generated and real inputs, their outputs written as gzip JSON that rust/aipbot/tests/work_l3.rs reads and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro [-v /mnt/data/forgeaip-play/sim/worlds:/sw:ro] -w /w node:20-slim \
//       node scripts/bot/work_fixtures.js [--out rust/aipbot/tests/fixtures] [--only patterns|states|blueprints|registries|world|syncmatica]
//
// Long outputs are compared through FNV-1a 32 digests of canonical lines (the same canonical form is written by the Rust test): a mismatch names the
// block, state or layer it is in. The litematic files are rust/aipbot/tests/fixtures/litematic/*.litematic (copies of tests/fixtures/*.litematic and
// /mnt/data/forgeaip-play/t26/out/bp-076/*.litematic).
//
// Files:
//   work_patterns.json.gz   every regular expression the ported files use, over every block and item name of 1.21.1 plus edge strings
//   work_states.json.gz     state.js (decided, decidedProps, normalise, itemOf, matches, dynamicPair), rules.js recipe, orient.js model/recipes,
//                           vanilla.js predict, litematic itemCount, over every block state of 1.21.1
//   work_registries.json.gz the ledger, the temporary-block registry, tempblocks (three TEMP_BLOCK modes), sites, Ender Storage, and the crew planner's
//                           facts (drive.js rules + the Mover's) over generated job states, bots and worlds on the iron farm's target
//   work_world.json.gz      mca readRegion (real 1.21.1 region files + a synthetic one with every error branch), column topAt, SNBT, the map index
//   work_syncmatica.json.gz the Syncmatica client against scripted servers: every payload in and out, every event, the placement list after each step
//   work_blueprints.json.gz litematic parse / toBlueprint / place (4 rotations x 3 mirrors x keepAir) of the real files, blueprint operations, Target
//                           (palette, cells, recipes, items, portals, contents, pistons, cycles, supports, machines, other phases), layout, dimensions
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');
const LIT = path.join(ROOT, 'rust/aipbot/tests/fixtures/litematic');
const only = process.argv.includes('--mem') ? 'mem' : arg('--only', null);
// --mem (node --expose-gc): what the JS originals hold for the 8-bot iron farm's build state (rust/aipbot/tests/work_bench.rs measures the Rust side)
if (only === 'mem') {
    const L = require(path.join(ROOT, 'src/work/jobs/litematic')), { Target } = require(path.join(ROOT, 'src/build/target')), MC = require(path.join(ROOT, 'src/build/machine'));
    const { TempLedger } = require(path.join(ROOT, 'src/build/temps')), { Temps } = require(path.join(ROOT, 'src/work/bot/temps'));
    const used = () => { global.gc(); global.gc(); const m = process.memoryUsage(); return m.heapUsed + m.arrayBuffers; };
    const buf = fs.readFileSync(path.join(LIT, 'iron-farm-34.litematic'));
    const m0 = used(); let t0 = process.hrtime.bigint();
    let pl = L.place(L.parse(buf), { pos: { x: 100, y: 64, z: -200 }, rotation: 'NONE', mirror: 'NONE' }, { keepAir: true });
    const t = new Target(pl.bp, pl.origin); const built = Number(process.hrtime.bigint() - t0) / 1e6; t0 = process.hrtime.bigint();
    const cyc = t.cycles().length, mach = MC.machines(t).gate.size; const lazy = Number(process.hrtime.bigint() - t0) / 1e6;
    pl = null; const m1 = used();
    console.log(`target: ${t.n} cells, ${t.palette.length} palette states, ${cyc} cycles, ${mach} gates; built ${built.toFixed(1)} ms, cycles+machines ${lazy.toFixed(1)} ms; retained ${((m1 - m0) / 1024).toFixed(0)} kB`);
    const l = new TempLedger({ now: () => 1000 });
    for (let b = 0; b < 8; b++) for (let k = 0; k < 30; k++) { const c = { x: b * 10, y: 64 + k, z: 0 }; l.intend(c, 'pumpkin', 'pillar', `bot${b}`); l.observe(c, 'pumpkin'); }
    for (let k = 0; k < 5000; k++) { const c = { x: 1000 + (k % 100), y: 64 + Math.floor(k / 100), z: 5 }; l.intend(c, 'pumpkin', 'bridge', 'bot0'); l.observe(c, 'pumpkin'); l.observe(c, 'air'); }
    const m2 = used();
    const T = new Temps(() => 1000); for (let k = 0; k < 4000; k++) T.add({ dim: 'overworld', x: k, y: 64, z: 0, item: 'pumpkin', kind: 'pillar', by: 'bot1' });
    const m3 = used();
    console.log(`ledger: ${l.size} alive + ${l.hist.size} ended, retained ${((m2 - m1) / 1024).toFixed(0)} kB; service registry ${T.size} entries, retained ${((m3 - m2) / 1024).toFixed(0)} kB`);
    void t; void l; void T;
    process.exit(0);
}

// ---------------------------------------------------------------------------------------------------------------- canonical forms
function num(v) { return String(v); }                      // String(number): what the Rust side writes with js::num_str
function fnv(h, s) { const b = Buffer.from(s, 'utf8'); for (let i = 0; i < b.length; i++) { h ^= b[i]; h = Math.imul(h, 0x01000193) >>> 0; } return h >>> 0; }
const FNV0 = 0x811c9dc5;
const props = (p) => Object.entries(p || {}).map(([k, v]) => `${k}=${v}`).join(';');
const stc = (s) => (s ? `${s.name}[${props(s.props)}]` : '~');
const cellsC = (a) => (a ? a.map((d) => (d ? d.join(',') : '~')).join(';') : '~');
const lookC = (l) => (l ? `${l.h === undefined || l.h === null ? '~' : l.h}/${l.v === undefined || l.v === null ? '~' : l.v}/${l.yaw16 === undefined ? '~' : num(l.yaw16)}` : '~');
function recC(r) {
    if (r === null || r === undefined) return 'null';
    return [r.op, r.item ?? '~', r.face ?? '~', r.cursor ? r.cursor.map(num).join(',') : '~', lookC(r.look), r.sneak ? 1 : 0, num(r.clicks ?? 0), lookC(r.clickLook), cellsC(r.deps),
        cellsC(r.soft), cellsC(r.room), r.again ? r.again.face : '~', r.repeat === undefined ? '~' : num(r.repeat), r.late ? 1 : 0, r.portal ? 1 : 0, r.waterlog ? 1 : 0].join('|');
}
const tryC = (f) => { try { return f(); } catch (e) { return `ERR`; } };
/** A typed NBT tag as JSON with longs as decimal strings (the Rust Nbt::to_json form; compared key-order-free). */
function nbtJ(t) {
    const L = (v) => (BigInt.asIntN(32, BigInt(v[0])) << 32n | BigInt(v[1] >>> 0)).toString();
    const pay = (type, v) => {
        switch (type) {
            case 'long': return L(v);
            case 'longArray': return v.map(L);
            case 'list': return { type: v.type, value: v.value.map((e) => pay(v.type, e)) };
            case 'compound': return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, nbtJ(x)]));
            default: return v;
        }
    };
    return t.type === 'end' ? { type: 'end' } : { type: t.type, value: pay(t.type, t.value) };
}

const written = [];
function write(name, obj) {
    fs.mkdirSync(OUT, { recursive: true });
    const buf = Buffer.from(JSON.stringify(obj));
    const z = zlib.gzipSync(buf, { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), z);
    written.push(`${name} ${buf.length} -> ${z.length}`);
}
const src = (f) => fs.readFileSync(path.join(ROOT, f), 'utf8');
/** A regex literal `const NAME = /.../flags;` of a source file (for patterns a module does not export). */
function reOf(file, name) {
    const m = new RegExp(`const ${name} = (\\/.*\\/[a-z]*);`).exec(src(file));
    if (!m) throw new Error(`${name} not found in ${file}`);
    return eval(m[1]);                                                                    // eslint-disable-line no-eval
}

// ---------------------------------------------------------------------------------------------------------------- inputs
const registry = require('prismarine-registry')('1.21.1');
const Block = require('prismarine-block')(registry);
const maxState = registry.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId), 0);
const STATES = [];
for (let s = 0; s <= maxState; s++) {
    const b = Block.fromStateId(s, 0); if (!b.name) continue;
    const p = b.getProperties(); STATES.push({ name: b.name, props: Object.fromEntries(Object.keys(p).map((k) => [k, String(p[k])])) });
}
const blockNames = registry.blocksArray.map((b) => b.name), itemNames = registry.itemsArray.map((i) => i.name);
const EDGE = ['', 'a', '_', 'air', 'minecraft:air', 'minecraft:stone', 'create:andesite_casing', 'create:brass_casing', 'foo:bar:baz', 'minecraft:minecraft:air', ':air', 'air:',
    'x_wall_sign', 'oak_wall_hanging_sign', 'a_wall_b_wall_sign', 'stairs', 'slab', '_slab', 'chest', 'ender_chest', 'red_shulker_box', 'Red_shulker_box', 'shulker_box', '_shulker_box',
    'a1_shulker_box', 'red_x_shulker_box', 'enderstorage:ender_chest', 'enderstorage:ender_tank', 'enderstorage:ender_pouch', 'x\n_fence', 'potted_', 'potted_\n', 'stripped_', 'candle',
    'xcandle', 'a:candle', 'jack_o_lantern', 'x_lantern', 'piston', 'moving_piston', 'sticky_piston_x', 'wall_torch', 'copper_wall_torch', 'iron_bars', 'glass', 'snow', 'snow_block',
    'redstone_wire', 'redstone', 'lever', 'stone_button', 'grindstone', 'bell', 'a_bed', '_bed', 'white_bed', 'minecraft:white_bed', 'create:x_bed', 'x:y:white_bed', 'mod:chest',
    'trapped_chest', 'barrel', 'hopper', 'dropper', 'dispenser', 'ender_chest_x', 'chest_x', 'xchest', 'cobblestone', 'CobbleStone', 'pumpkin', 'oak_log', 'stone_bricks'];
const NAMES = [...new Set([...blockNames, ...itemNames, ...blockNames.map((n) => `minecraft:${n}`), ...EDGE])];

// ---------------------------------------------------------------------------------------------------------------- patterns
if (!only || only === 'patterns') {
    const S = require(path.join(ROOT, 'src/build/state'));
    const R = require(path.join(ROOT, 'src/build/rules'));
    const V = require(path.join(ROOT, 'src/build/vanilla'));
    const MC = require(path.join(ROOT, 'src/build/machine'));
    const CT = require(path.join(ROOT, 'src/native/inventory/contents'));
    const O = require(path.join(ROOT, 'src/work/jobs/orient'));
    const L = require(path.join(ROOT, 'src/work/jobs/litematic'));
    const pats = {
        bp_air: reOf('src/work/jobs/blueprint.js', 'AIR'),
        st_connects: reOf('src/build/state.js', 'CONNECTS'),
        st_face_decided: reOf('src/build/state.js', 'FACE_DECIDED'),
        r_floor: R.FLOOR, r_gravity: R.GRAVITY,
        r_pistonlike: reOf('src/build/rules.js', 'PISTONLIKE'), r_hor_opp: reOf('src/build/rules.js', 'HOR_OPP'), r_hor_same: reOf('src/build/rules.js', 'HOR_SAME'),
        r_click_face: reOf('src/build/rules.js', 'CLICK_FACE'), r_click_axis: reOf('src/build/rules.js', 'CLICK_AXIS'), r_wall_attach: reOf('src/build/rules.js', 'WALL_ATTACH'),
        r_face_attached: reOf('src/build/rules.js', 'FACE_ATTACHED'),
        v_interactive: V.INTERACTIVE, v_hor_opp: reOf('src/build/vanilla.js', 'HOR_OPP'), v_hor_same: reOf('src/build/vanilla.js', 'HOR_SAME'),
        v_pistonlike: reOf('src/build/vanilla.js', 'PISTONLIKE'), v_click_face: reOf('src/build/vanilla.js', 'CLICK_FACE'), v_click_axis: reOf('src/build/vanilla.js', 'CLICK_AXIS'),
        p_immovable: reOf('src/build/pistons.js', 'IMMOVABLE'), m_part: MC.PART, m_source: MC.SOURCE, ct_container: CT.CONTAINER,
        l_no_item: reOf('src/work/jobs/litematic.js', 'NO_ITEM'),
    };
    const out = { names: NAMES, regex: {}, fn: {} };
    for (const [k, re] of Object.entries(pats)) out.regex[k] = NAMES.map((n) => (re.test(n) ? '1' : '0')).join('');
    const bare = (n) => n.replace(/^minecraft:/, '');
    out.fn.orient_family = NAMES.map((n) => O.family(n));
    out.fn.orient_item_of = NAMES.map((n) => O.itemOf(n));
    out.fn.state_item_of = NAMES.map((n) => S.itemOf(n, {}) ?? '~');
    out.fn.lit_item_count = NAMES.map((n) => { const r = L.itemCount(n, {}); return `${r.item ?? '~'}|${num(r.n)}`; });
    out.fn.lit_unwall = NAMES.map((n) => bare(n).replace(/^(.*)_wall_(sign|banner|head|hanging_sign)$/, '$1_$2'));
    out.fn.decided = NAMES.map((n) => ['lit', 'waterlogged', 'shape', 'type', 'north', 'up', 'open', 'level', 'axis', 'age', 'facing', 'power', 'half'].map((k) => (S.decided(n, k) ? '1' : '0')).join(''));
    // localeCompare over the names (sites, ender summaries sort with it): the sorted order
    out.fn.locale_sorted = [...NAMES].sort((a, b) => a.localeCompare(b));
    // the registries' predicates: fixtures (box, bed, container top), janitor values and classes, sites' classify, tempblocks' shapes
    const FX = require(path.join(ROOT, 'src/skills/fixtures'));
    const J = require(path.join(ROOT, 'src/work/bot/janitor'));
    const SI = require(path.join(ROOT, 'src/work/bot/sites'));
    const TB = require(path.join(ROOT, 'src/work/bot/tempblocks'));
    const DR = require(path.join(ROOT, 'src/build/drive'));
    const JOB = src('src/build/job.js');
    const FULL = eval(/const FULL = (\/.*\/);/.exec(JOB)[1]);                                    // eslint-disable-line no-eval
    const DRV = src('src/build/drive.js');
    const UNBREAKABLE = eval(/const UNBREAKABLE = (\/.*\/);/.exec(DRV)[1]), DCONTAINER = eval(/const CONTAINER = (\/.*\/);/.exec(DRV)[1]);   // eslint-disable-line no-eval
    Object.assign(out.regex, { fx_box: FX.BOX, fx_bed: FX.BED, fx_container_top: FX.CONTAINER_TOP, j_tool: J.TOOL, j_food: J.FOOD, tb_gravity: TB.GRAVITY, tb_shape: TB.SHAPE,
        job_full: FULL, drive_unbreakable: UNBREAKABLE, drive_container: DCONTAINER, col_not_ground: require(path.join(ROOT, 'src/work/world/column')).NOT_GROUND, mca_air: reOf('src/work/world/mca.js', 'AIR') });
    for (const k of ['fx_box', 'fx_bed', 'fx_container_top', 'j_tool', 'j_food', 'tb_gravity', 'tb_shape', 'job_full', 'drive_unbreakable', 'drive_container', 'col_not_ground', 'mca_air']) out.regex[k] = NAMES.map((n) => (out.regex[k].test(n) ? '1' : '0')).join('');
    out.fn.value_of = NAMES.map((n) => num(J.valueOf(n, {})));
    out.fn.classify = NAMES.map((n) => SI.classify(n, {}));
    out.fn.dim_of = NAMES.map((n) => FX.dimOf({ game: { dimension: n } }));
    out.fn.touches = NAMES.map((n) => [DR.touchesShape((x, y, z) => (y === -1 && x === 0 ? n : null), 0, 0, 0) ?? '~', DR.touchesShape((x, y, z) => (x === 1 && y === 0 ? n : null), 0, 0, 0) ?? '~', DR.touchesShape((x, y, z) => (x === 1 && y === -1 ? n : null), 0, 0, 0) ?? '~'].join(','));
    write('work_patterns.json.gz', out);
}

// ---------------------------------------------------------------------------------------------------------------- states
if (!only || only === 'states') {
    const S = require(path.join(ROOT, 'src/build/state'));
    const R = require(path.join(ROOT, 'src/build/rules'));
    const V = require(path.join(ROOT, 'src/build/vanilla'));
    const O = require(path.join(ROOT, 'src/work/jobs/orient'));
    const L = require(path.join(ROOT, 'src/work/jobs/litematic'));
    const stone = { name: 'stone', props: {} }, air = { name: 'air', props: {} };
    const rows = [];
    const byBlock = new Map();
    for (const st of STATES) {
        const self = { name: st.name, props: st.props };
        // the recipe with four neighbour patterns: nothing (outside), stone everywhere, air everywhere, the same state everywhere
        const rec = [() => null, () => stone, () => air, () => self].map((at) => tryC(() => recC(R.recipe(st, at)))).join('#');
        const norm = S.normalise(st.name, st.props, null);
        const dyn = [stone, air, { name: 'piston_head', props: {} }, { name: 'water', props: { level: '3' } }, { name: 'water', props: { level: '0' } }, self].map((h) => `${S.matches(st, h) ? 1 : 0}${S.dynamicPair(st, h) ? 1 : 0}${S.matches(h, st) ? 1 : 0}${S.dynamicPair(h, st) ? 1 : 0}`).join('');
        const lc = L.itemCount(st.name, st.props);
        rows.push([st.name, Object.entries(st.props), rec, props(S.decidedProps(st.name, st.props)), stc(norm), S.itemOf(st.name, st.props) ?? '~', dyn, `${lc.item ?? '~'}|${num(lc.n)}`,
            O.derivedCell(st.name, st.props) ? 1 : 0, props(O.staticProps(st.name, st.props)), props(O.useProps(st.name, st.props))]);
        (byBlock.get(st.name) || byBlock.set(st.name, []).get(st.name)).push(st);
    }
    // orient: model over every context per block name, recipes per state with five solid patterns (a digest per block)
    const solids = [() => true, () => false, (d) => d === 'down', (d) => d !== 'down', (d) => d === 'north'];
    const orient = [];
    for (const [name, sts] of byBlock) {
        let h = FNV0;
        for (const clicked of ['up', 'down', 'north', 'south', 'east', 'west']) for (const hy of [0.25, 0.75]) for (const pitch of ['level', 'down', 'up']) for (let k = 0; k < 16; k++) {
            const yRot = k * 22.5;
            for (let si = 0; si < 2; si++) { const r = O.model(name, { clicked, hy, yRot, pitch }, solids[si]); h = fnv(h, r ? `${r.name}[${props(r.props)}]\n` : 'null\n'); }
        }
        let hr = FNV0;
        for (const st of sts) for (const sol of solids) {
            const rs = O.recipes(name, st.props, sol);
            hr = fnv(hr, rs.map((r) => `${r.clicked},${num(r.hy)},${num(r.yRot)},${r.pitch},${r.support},${r.face},${r.name}[${props(r.props)}]`).join('/') + '\n');
        }
        orient.push([name, h, hr]);
    }
    // predict over every item with six faces, twenty looks, four heights, sneak, three neighbour patterns (a digest per item)
    const looks = []; for (const [x, z] of [[0, -1], [0, 1], [-1, 0], [1, 0]]) looks.push([x, 0, z], [x * 0.02, -1, z * 0.02], [x * 0.02, 1, z * 0.02], [x, -0.5, z], [x, 0.5, z]);
    looks.push([0.3, -0.7, 0.3], [-0.6, 0.2, 0.61], [0, 0, 0], [0.5, 0.5, -0.5]);
    const facings = ['north', 'east', 'south', 'west'];
    const pats = [
        { at: () => null, solid: () => false },
        { at: () => stone, solid: () => true },
        { at: (item) => (dx, dy, dz) => ({ name: item, props: { facing: facings[((dx + 2 * dz + 3 * dy) % 4 + 4) % 4], type: 'single' } }), solid: (dx, dy, dz) => dy <= 0 },
    ];
    const predict = [];
    for (const item of [...new Set([...itemNames, ...blockNames, 'redstone'])]) {
        let h = FNV0;
        for (const face of V.DIRS) for (const look of looks) for (const hitY of [0, 0.25, 0.75, 1]) for (const sneak of [false, true]) for (const p of pats) {
            const at = p.at.length === 1 ? p.at(item) : p.at;
            const r = tryC(() => { const g = V.predict(item, { face, hitY, look, sneak, at, solid: p.solid }); return g ? `${g.name}[${props(g.props)}]` : 'null'; });
            h = fnv(h, r + '\n');
        }
        predict.push([item, h]);
    }
    const nearest = looks.map((l) => V.orderedByNearest(...l).join(',') + '|' + V.horizontalOf(l[0], l[2]));
    write('work_states.json.gz', { rows, orient, predict, looks, nearest });
}

// ---------------------------------------------------------------------------------------------------------------- blueprints, targets, layout, dimensions
if (!only || only === 'blueprints') {
    const L = require(path.join(ROOT, 'src/work/jobs/litematic'));
    const B = require(path.join(ROOT, 'src/work/jobs/blueprint'));
    const { Target } = require(path.join(ROOT, 'src/build/target'));
    const MC = require(path.join(ROOT, 'src/build/machine'));
    const P = require(path.join(ROOT, 'src/build/pistons'));
    const bpC = (bp) => {
        const layers = new Map();
        for (const b of bp.blocks) layers.set(b.y, fnv(layers.get(b.y) ?? FNV0, `${b.x},${b.z},${b.s}${b.nbt ? ',n' : ''}\n`));
        let order = FNV0; for (const b of bp.blocks) order = fnv(order, `${b.x},${b.y},${b.z},${b.s}\n`);
        return { size: bp.size, offset: bp.offset || null, dataVersion: bp.dataVersion, palette: bp.palette.map(stc), count: bp.blocks.length, order,
            layers: [...layers].sort((a, b) => a[0] - b[0]), nbt: bp.blocks.filter((b) => b.nbt).map((b) => [b.x, b.y, b.z, nbtJ(b.nbt)]) };
    };
    const files = fs.readdirSync(LIT).filter((f) => f.endsWith('.litematic')).sort();
    const out = { files: [] };
    for (const f of files) {
        const buf = fs.readFileSync(path.join(LIT, f));
        const parsed = L.parse(buf);
        const F = { file: f, isLitematic: L.isLitematic(buf), meta: parsed.meta, regions: parsed.regions.map((r) => {
            let h = FNV0; for (let i = 0; i < r.idx.length; i++) h = fnv(h, `${r.idx[i]}\n`);
            return { name: r.name, pos: r.pos, size: r.size, min: r.min, palette: r.palette.map(stc), idx: h, tiles: r.tiles.size, entities: r.entities };
        }), placements: [] };
        F.plain = bpC(L.toBlueprint(parsed)); F.materials = L.materials(L.toBlueprint(parsed)).map((m) => [m.item, m.n]);
        F.air = bpC(L.toBlueprint(parsed, { keepAir: true }));
        for (const rotation of ['NONE', 'CLOCKWISE_90', 'CLOCKWISE_180', 'COUNTERCLOCKWISE_90']) for (const mirror of ['NONE', 'LEFT_RIGHT', 'FRONT_BACK']) for (const keepAir of [false, true]) {
            const pl = L.place(parsed, { pos: { x: 100, y: 64, z: -200 }, rotation, mirror, subRegions: [{}, {}] }, { keepAir });
            const e = { rotation, mirror, keepAir, origin: pl.origin, ignored: pl.ignored, bp: bpC(pl.bp) };
            if (keepAir) {
                const t = new Target(pl.bp, pl.origin);
                let ht = FNV0, hr = FNV0;
                for (let i = 0; i < t.n; i++) { ht = fnv(ht, `${t.t[i]}\n`); hr = fnv(hr, recC(t.recipe[i]) + '\n'); }
                const cyc = t.cycles();
                let hs = FNV0; for (let i = 0; i < t.n; i++) { const s = t.supportsOf(i); hs = fnv(hs, s === null ? '~\n' : s.map((c) => c.join(',')).join(';') + '\n'); }
                const M = MC.machines(t);
                e.target = {
                    box: t.box, n: t.n, palette: t.palette.map(stc), t: ht, recipe: hr, items: [...t.items].map(([k, v]) => [k, v]),
                    portals: t.portals.map((p) => ({ axis: p.axis ?? null, cells: p.cells, light: [p.light.x, p.light.y, p.light.z], at: [p.at.x, p.at.y, p.at.z] })),
                    contents: t.contents.map((g) => [g.k, g.i, g.item, g.count, g.closed, g.slots.map((s) => [s.slot, s.item, s.count]), g.all.length]),
                    pistons: t.pistons.map((p) => [p.i, p.at.x, p.at.y, p.at.z, p.f ? p.f.join(',') : '~', p.sticky, p.extended, tryC(() => { const o = P.otherPhase(t, p); return o ? o.map((c) => `${c.x},${c.y},${c.z}:${stc(c.state)}`).join(';') : 'null'; })]),
                    cycles: cyc.map((c) => [c.cell, c.via]), supports: hs,
                    machines: { gate: [...M.gate].map(([p, m]) => [p, m.id, m.cells.length, fnv(FNV0, m.cells.join(','))]), watch: [...M.watch], groups: M.groups, sources: [...M.sources].map(([k, v]) => [k, v]) },
                };
            }
            F.placements.push(e);
        }
        out.files.push(F);
    }
    // blueprint operations on the smallest file and on a generated one
    {
        const sorter = L.toBlueprint(L.parse(fs.readFileSync(path.join(LIT, 'sorter-cell.litematic'))));
        const ops = [];
        const run = (label, f) => { try { ops.push([label, bpC(f())]); } catch (e) { ops.push([label, `ERR ${e.message}`]); } };
        for (const t of [0, 1, 2, 3, -1, 5, 1.5, -1.5, 2.5, NaN]) run(`rotate ${t}`, () => B.rotate(sorter, t));
        for (const a of ['x', 'z', 'y']) run(`mirror ${a}`, () => B.mirror(sorter, a));
        run('replace', () => B.replace(sorter, { 'minecraft:hopper': 'minecraft:dropper', stone: 'minecraft:oak_stairs[facing=east,half=top]', 'minecraft:chest[type=single]': 'barrel' }));
        run('replace bad', () => B.replace(sorter, { 'Bad Name': 'stone' }));
        run('remove', () => B.remove(sorter, ['hopper', 'minecraft:comparator']));
        run('crop', () => B.crop(sorter, { x0: 0, y0: 0, z0: 0, x1: 1, y1: 2, z1: 1 }));
        run('crop empty', () => B.crop(sorter, { x0: 2, y0: 0, z0: 0, x1: 1, y1: 2, z1: 1 }));
        run('fill', () => B.fill(sorter, { x0: 0, y0: 0, z0: 0, x1: 1, y1: 1, z1: 1 }, 'minecraft:oak_log[axis=x]'));
        run('fill out', () => B.fill(sorter, { x0: 0, y0: 0, z0: 0, x1: 99, y1: 1, z1: 1 }, 'stone'));
        run('merge', () => B.merge([{ bp: sorter, at: { x: 0, y: 0, z: 0 } }, { bp: B.rotate(sorter, 1), at: { x: -2, y: 1, z: 3 } }]));
        run('fromCells', () => B.fromCells([{ x: 0, y: 0, z: 0, block: 'stone' }, { x: 2, y: 1, z: 0, block: 'oak_stairs[facing=west]' }, { x: 0, y: 3, z: 1, block: 'create:x', props: { a: 'b' } }]));
        const states = ['stone', 'minecraft:oak_stairs[facing=north,half=bottom]', ' oak_log[axis=y] ', 'a:b/c', 'stone[]', 'stone[a=b,]', 'stone[a=b=c]', 'Stone', 'x[y]', '[a=b]', 'stone[a=b]x',
            'minecraft:stone[waterlogged=true,facing=NORTH]', 'a:b:c', 'stone]', 'stone[a=b]]', 'stone[a=b'];
        const parse = states.map((s) => tryC(() => { const p = B.parseState(s); return `${p.name}[${props(p.props)}]`; }));
        const stats = B.stats(sorter, (n) => !n.includes('hopper'));
        const layer = B.layer(sorter, 1);
        const cells = B.cells(sorter).map((c) => `${c.x},${c.y},${c.z},${c.block}[${props(c.props)}]`);
        const rotP = STATES.filter((s, i) => i % 7 === 0).map((s) => [0, 1, 2, 3].map((q) => props(B.rotateProps(s.name, s.props, q))).join('#') + '#' + ['x', 'z'].map((a) => props(B.mirrorProps(s.name, s.props, a))).join('#'));
        const rotIn = STATES.filter((s, i) => i % 7 === 0).map((s) => [s.name, Object.entries(s.props)]);
        out.ops = { ops, states, parse, stats: [stats.size, stats.blocks, stats.names.map((x) => [x.name, x.n]), stats.mods, stats.blockEntities, stats.unknown], layer: [layer.w, layer.d, layer.grid, layer.palette], cells, rotIn, rotP };
        // a structure file written by JS, read by Rust
        out.ops.written = B.write(sorter).toString('base64');
    }
    // layout and dimensions over generated specs
    {
        const LY = require(path.join(ROOT, 'src/work/jobs/layout'));
        const D = require(path.join(ROOT, 'src/work/world/dimensions'));
        const specs = [];
        let seed = 7; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return seed % n; };
        for (let i = 0; i < 400; i++) {
            const s = { kind: ['floor', 'wall', 'room', 'fill', 'pit'][rnd(5)], block: ['stone', 'minecraft:oak_planks', 'create:andesite_casing', 'water', 'Bad', 'air', 'minecraft:bedrock'][rnd(7)],
                x0: rnd(40) - 20, z0: rnd(40) - 20, x1: rnd(40) - 20, z1: rnd(40) - 20, y: rnd(500) - 100 };
            if (rnd(3)) s.height = [1, 3, 64, 65, 256, 0, 1.5][rnd(7)];
            if (rnd(4) === 0) s.dim = ['nether', 'end', 'twilightforest:twilight_forest', 'bad dim'][rnd(4)];
            if (rnd(5) === 0) s.limits = { minY: -64, height: 384 };
            if (rnd(9) === 0) s.x1 = s.x0; if (rnd(9) === 0) s.z1 = s.z0;
            if (rnd(13) === 0) s.x1 = s.x0 + 300;
            specs.push(s);
        }
        const layouts = specs.map((s) => tryC(() => { const r = LY.layout(s); let h = FNV0; for (const c of r.cells) h = fnv(h, `${c.x},${c.y},${c.z}\n`); return [r.origin, r.size, r.count, h, r.describe, r.block, r.kind, r.height, r.boxes, r.along ?? null]; }));
        const layoutErr = specs.map((s) => { try { LY.layout(s); return null; } catch (e) { return e.message; } });
        const names = ['overworld', 'minecraft:overworld', 'NETHER', ' the_nether ', 'end', 'minecraft:the_end', 'twilightforest:twilight_forest', 'a:b/c', 'a:b/../c', 'a:', ':b', 'a:b:c', 'x', '', 'a:./b', 'Mod:Dim', 'minecraft:custom'];
        const canon = names.map((n) => D.canon(n));
        const learned = [null, { minY: -64, height: 384 }, { minY: 0, height: 256 }, { minY: -32, height: 128 }, { minY: 0, height: 8 }, { minY: 1.5, height: 256 }];
        const profiles = [];
        for (const n of names) for (const l of learned) profiles.push(tryC(() => { const p = D.profile(n, l); return [p.name, p.rcon, p.known, p.minY, p.maxY, p.work, p.bedrock.lo, p.bedrock.hi, p.voidBelow, p.scale, p.ceiling, !!p.learned]; }));
        const ranges = [];
        for (let i = 0; i < 300; i++) {
            const s = { x0: rnd(4000) - 2000, x1: rnd(4000) - 2000, z0: rnd(400) - 200, z1: rnd(400) - 200 };
            if (rnd(2)) s.y0 = rnd(600) - 200; if (rnd(2)) s.y1 = rnd(600) - 200;
            if (rnd(2)) s.dim = names[rnd(names.length)];
            if (rnd(10) === 0) s.x0 = 1.5;
            const l = learned[rnd(learned.length)];
            ranges.push([s, l, (() => { try { const r = D.designate(s, { learned: l }); return [r.dim, r.x0, r.z0, r.x1, r.z1, r.y0, r.y1, r.warnings]; } catch (e) { return `ERR ${e.message}`; } })()]);
        }
        const conv = [];
        for (const [a, b] of [['overworld', 'nether'], ['nether', 'overworld'], ['end', 'overworld'], ['overworld', 'overworld'], ['x:y', 'nether']]) for (const p of [{ x: 17, y: 64, z: -9 }, { x: -1, y: 0, z: -8 }]) { const r = D.convert(p, a, b); conv.push([r.x, r.y, r.z, r.dim, r.exact]); }
        out.layout = { specs, layouts, layoutErr };
        out.dims = { names, canon, learned, profiles, ranges, conv };
    }
    write('work_blueprints.json.gz', out);
}

// ---------------------------------------------------------------------------------------------------------------- registries: ledger, temps, tempblocks, sites, ender, facts
if (!only || only === 'registries') {
    const { TempLedger } = require(path.join(ROOT, 'src/build/temps'));
    const out = {};
    let seed = 99; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
    const pickOf = (a) => a[rnd(a.length)];
    // ---- the ledger: random operation sequences on a small region (collisions), every result recorded
    {
        const runs = [];
        const BOTS = ['a', 'b', 'c'], HOW = ['pillar', 'bridge', 'scaffold', 'fill', 'seal', 'escape', 'fixture'], NAMES2 = ['pumpkin', 'minecraft:pumpkin', 'dirt', 'air', 'cave_air', 'water', 'lava', 'stone', 'cobblestone'];
        const cellR = () => ({ x: rnd(4), y: 60 + rnd(7), z: rnd(4) });
        const ent = (e) => (e ? [e.k, e.item, e.how, e.by, e.step, e.state, e.at, e.seenAt, e.released ? `${e.released.at}/${e.released.why}` : '~', e.orphan ? `${e.orphan.at}/${e.orphan.why}` : '~', e.keep ?? '~',
            Object.entries(e.fails).map(([k, v]) => `${k}=${v}`).join(';'), e.lastFail ?? '~', e.refused ? 1 : 0, e.endedAt ?? '~', e.into ?? '~'].join('|') : 'null');
        const stat = (s) => JSON.stringify([s.inPlace, s.pending, s.due, s.kept, s.loose, s.looseEver, s.looseOver2s, s.looseHow, s.peak, s.peakEver, s.over2, s.n, s.byHow]);
        for (let run = 0; run < 40; run++) {
            let t = 1000; const L = new TempLedger({ now: () => t }); const ops = [];
            for (let i = 0; i < 400; i++) {
                const k = rnd(100); let op, res;
                if (k < 10) { const d = pickOf([0, 1, 100, 900, 4000, 5001, 15000, 20000]); t += d; op = ['tick', d]; res = null; }
                else if (k < 16) { const by = pickOf(BOTS), lb = pickOf(['claim', 'trip', 'pit']); op = ['begin', by, lb]; res = L.begin(by, lb); }
                else if (k < 38) { const c = cellR(), it = pickOf(['pumpkin', 'minecraft:pumpkin', 'dirt']), how = pickOf(HOW), by = pickOf(BOTS); op = ['intend', c.x, c.y, c.z, it, how, by]; res = ent(L.intend(c, it, how, by)); }
                else if (k < 58) { const c = cellR(), n = pickOf(NAMES2); op = ['observe', c.x, c.y, c.z, n]; res = ent(L.observe(c, n)); }
                else if (k < 66) { const c = cellR(), n = pickOf(NAMES2); op = ['check', c.x, c.y, c.z, n]; res = ent(L.check(c, n)); }
                else if (k < 72) { const c = cellR(); op = ['removed', c.x, c.y, c.z]; res = ent(L.removed(c)); }
                else if (k < 76) { const c = cellR(), r = pickOf(['unreachable', 'no face in sight', '', 'x'.repeat(70), 'step 12 of 3 failed at -5']); op = ['fail', c.x, c.y, c.z, r]; res = ent(L.fail(c, r)); }
                else if (k < 81) { const by = pickOf(BOTS), st = pickOf(['none', 'even']), why = pickOf(['step done', 'trip']); op = ['release', by, st, why]; res = L.release(by, { stay: st === 'even' ? (e) => e.y % 2 === 0 : null, why }).map((e) => e.k).join(';'); }
                else if (k < 83) { const by = pickOf(BOTS), why = pickOf(['died', 'left']); op = ['orphan', by, why]; res = L.orphan(by, why).map((e) => e.k).join(';'); }
                else if (k < 85) { const c = cellR(), r = pickOf(['holds water', 'kept']); op = ['keep', c.x, c.y, c.z, r]; res = ent(L.keep(c, r)); }
                else if (k < 90) { const by = pickOf(BOTS), f = rnd(3) ? cellR() : null; op = ['sample', by, f ? [f.x, f.y, f.z] : null]; res = `${L.sample(by, f)}|${L.lastLoose.join(';')}`; }
                else if (k < 93) { const r = !!rnd(2); op = ['status', r]; res = stat(L.status({ reset: r })); }
                else if (k < 96) { const c = cellR(); op = ['classify', c.x, c.y, c.z]; const r = L.classify(c); res = `${r.cause}|${r.why}`; }
                else if (k < 98) { const cs = [cellR(), cellR(), cellR(), cellR()]; op = ['table', cs.map((c) => [c.x, c.y, c.z])]; res = JSON.stringify(L.table(cs)); }
                else { const by = pickOf(BOTS), c = cellR(); op = ['query', by, c.x, c.y, c.z]; res = `${L.inPlace(by)}|${L.has(c) ? 1 : 0}|${L.size}|${L.of(by).length}|${L.due(L.get(c)) ? 1 : 0}|${L.stepOf(by)}|${L.list((e) => e.state === 'pending').length}`; }
                ops.push([op, res]);
            }
            runs.push(ops);
        }
        out.ledger = runs;
    }
    // ---- the service's temporary-block registry
    {
        const { Temps, holdsNothingBack, cleanTemps } = require(path.join(ROOT, 'src/work/bot/temps'));
        const runs = [];
        const BOTS = ['A', 'B', 'C'], DIMS = ['overworld', 'nether', '', 'end'], KINDS = ['seal', 'pillar', 'scaffold', 'reflex', 'rescue', 'lake', 'bridge', 'road', 'bogus', ''];
        for (let run = 0; run < 30; run++) {
            let t = 1000; const alive = new Set(['A', 'B', 'C']); let others = [];
            const T = new Temps(() => t).attach({ alive: (n) => alive.has(n), others: () => others });
            const ops = [];
            const rec = (r) => (r ? [r.dim, r.x, r.y, r.z, r.item ?? '~', r.kind, r.by ?? '~', r.job ?? '~', r.at, r.claimBy ?? '~', r.claimUntil ?? '~'].join('|') : 'null');
            const cellR = () => ({ x: rnd(6) - 2, y: 60 + rnd(6), z: rnd(6) - 2 });
            for (let i = 0; i < 300; i++) {
                const k = rnd(100); let op, res;
                if (k < 8) { const d = pickOf([0, 1000, 5000, 19999, 20001, 40000, 3 * 24 * 3600 * 1000]); t += d; op = ['tick', d]; res = null; }
                else if (k < 12) { const b = pickOf(BOTS); if (alive.has(b)) alive.delete(b); else alive.add(b); op = ['alive', [...alive].sort()]; res = null; }
                else if (k < 16) { others = BOTS.filter(() => rnd(2)).map((n) => ({ name: n, x: rnd(80) / 10 - 2, y: 60 + rnd(80) / 10, z: rnd(80) / 10 - 2 })); op = ['others', others]; res = null; }
                else if (k < 40) { const c = cellR(), e = { dim: pickOf(DIMS), x: rnd(20) ? c.x : 1.5, y: c.y, z: c.z, item: pickOf(['cobblestone', '', 'pumpkin']), kind: pickOf(KINDS), by: pickOf([...BOTS, '']), job: pickOf(['', 'j1']) }; op = ['add', e]; res = rec(T.add(e)); }
                else if (k < 50) { const c = cellR(), d = pickOf(DIMS) || 'overworld'; op = ['remove', d, c.x, c.y, c.z]; res = T.remove(d, c) ? 1 : 0; }
                else if (k < 56) { const c = cellR(), d = pickOf(DIMS) || 'overworld'; op = ['get', d, c.x, c.y, c.z]; res = `${rec(T.get(d, c))}|${T.has(d, c) ? 1 : 0}|${T.size}`; }
                else if (k < 60) { op = ['counts']; res = JSON.stringify(T.counts()); }
                else if (k < 63) { op = ['toJSON']; res = JSON.stringify(T.toJSON()); }
                else if (k < 66) { const dt = pickOf([1, 0.5]); op = ['sample', dt]; res = JSON.stringify(T.sample(dt)); }
                else if (k < 74) { const c = cellR(), d = pickOf(DIMS) || 'overworld', who = pickOf(BOTS), ms = pickOf([30000, 1000]); op = ['claim', d, c.x, c.y, c.z, who, ms]; res = T.claim(d, c, who, ms) ? 1 : 0; }
                else if (k < 82) { const b = pickOf(BOTS), d = pickOf(['minecraft:overworld', 'minecraft:the_nether']), p = { x: rnd(80) / 10 - 2, y: 60 + rnd(80) / 10, z: rnd(80) / 10 - 2 }; const bot = { username: b, game: { dimension: d }, entity: { position: p } };
                    op = ['view', b, d, [p.x, p.y, p.z]]; const v = T.view(bot); res = `${v.size}|${[...v].map(([kk]) => kk).join(';')}|${T.list().map((r) => (T.mayClean(bot, r) ? 1 : 0)).join('')}`; }
                else if (k < 86) { const b = pickOf(BOTS), d = pickOf(['minecraft:overworld', 'minecraft:the_nether']), c = cellR(); const v = T.view({ username: b, game: { dimension: d }, entity: { position: { x: 0, y: 60, z: 0 } } });
                    const key = pickOf([`${c.x},${c.y},${c.z}`, 'nonsense', `0${c.x},${c.y},${c.z}`, `-0,${c.y},${c.z}`]); const what = pickOf(['set', 'delete', 'has']);
                    op = ['vop', b, d, what, key, c.x, c.y, c.z]; res = what === 'set' ? (v.set(key, { ...c, item: 'dirt' }), 1) : what === 'delete' ? (v.delete(key) ? 1 : 0) : (v.has(key) ? 1 : 0); }
                else if (k < 92) {
                    // cleanTemps' list: the order its kindAt calls come in (every cell answers 'unknown': nothing is touched)
                    const b = pickOf(BOTS), f0 = { x: rnd(6) - 2, y: 62, z: rnd(6) - 2 }, box = rnd(2) ? { x0: -1, x1: 2, z0: -1, z1: 1, top: 63, bottom: 61 } : null, radius = pickOf([undefined, 3, 12]), reach = !!rnd(2);
                    const kinds = rnd(2) ? null : ['seal', 'pillar'];
                    const calls = []; const env = { bot: { username: b, game: { dimension: 'minecraft:overworld' } }, temps: T, here: () => f0, w: { kindAt: (x, y, z) => { calls.push(`${x},${y},${z}`); return 'unknown'; } }, exec: async () => ({ ok: false }) };
                    // (cleanTemps is async but returns before its first await when every cell is unknown)
                    cleanTemps(env, { box, radius, reach, kinds: kinds ? new Set(kinds) : undefined });
                    op = ['clean', b, [f0.x, f0.y, f0.z], box, radius ?? null, reach, kinds]; res = calls.join(';');
                } else {
                    const list = JSON.parse(JSON.stringify(T.toJSON())); list.push({ dim: 'x'.repeat(90), x: 1, y: 1, z: 1 }, { x: 'a' }, { dim: 'nether', x: 1, y: 2, z: 3, at: 'bad' });
                    const U = new Temps(() => t); U.load(list); op = ['load', list]; res = JSON.stringify(U.toJSON());
                }
                ops.push([op, res]);
            }
            runs.push(ops);
        }
        out.temps = runs;
        const hnb = [];
        for (let i = 0; i < 200; i++) { const m = {}; for (const d of ['1,0,0', '-1,0,0', '0,0,1', '0,0,-1', '0,1,0', '0,-1,0']) m[d] = pickOf(['air', 'solid', 'water', 'liquid', 'danger', 'unknown']); hnb.push([m, holdsNothingBack({ kindAt: (x, y, z) => m[`${x},${y},${z}`] || 'air' }, { x: 0, y: 0, z: 0 }) ? 1 : 0]); }
        out.hnb = hnb;
    }
    // ---- tempblocks, with and without TEMP_BLOCK (module state: loaded fresh per mode)
    {
        const J = require(path.join(ROOT, 'src/work/bot/janitor'));
        const registry = require('prismarine-registry')('1.21.1');
        const modes = [];
        for (const env of ['', 'pumpkin', 'pumpkin,minecraft:melon, dirt']) {
            const file = require.resolve(path.join(ROOT, 'src/work/bot/tempblocks')); delete require.cache[file];
            if (env) process.env.TEMP_BLOCK = env; else delete process.env.TEMP_BLOCK;
            const TB = require(file);
            const res = [];
            const names = ['cobblestone', 'minecraft:dirt', 'pumpkin', 'melon', 'sand', 'oak_planks', 'end_stone', 'obsidian', 'bedrock', 'create:limestone', 'minecraft:create:x', 'diamond', 'stone_slab', 'deepslate', 'netherrack', 'grass_block', 'coarse_dirt', 'gravel', 'tuff', 'basalt', 'mud', 'clay', 'glass', 'oak_log', 'iron_ore', 'cobbled_deepslate', ''];
            const vo = (n) => J.valueOf(n, { value: { oak_planks: 3, iron_ore: 9 } });
            for (const n of names) res.push(['isTemp', n, [TB.isTemp(n), TB.isTemp(n, registry), TB.isTemp(n, registry, vo)].map((b) => (b ? 1 : 0)).join('')]);
            for (let i = 0; i < 60; i++) {
                const held = []; for (let k = 0; k < 1 + rnd(6); k++) held.push({ name: pickOf(names), count: rnd(3) ? rnd(200) : 0 });
                const m = new Map(); for (const h of held) m.set(h.name, (m.get(h.name) || 0) + h.count);
                const min = pickOf([undefined, 1, 6, 99]), hand = !!rnd(2), reg = rnd(2) ? registry : null, rn = pickOf([64, 10, 300]);
                res.push(['order', held, min ?? null, hand, !!reg, TB.order(held, reg, { hand, valueOf: reg ? vo : null }).join(','), TB.choose(held, reg, { min, hand, valueOf: reg ? vo : null }) ?? '~',
                    JSON.stringify([...TB.reserve(m, rn, reg, reg ? vo : null)]), rn]);
            }
            res.push(['setExtra', JSON.stringify(TB.setExtra('stone, minecraft:dirt,stone')), TB.preferred(), TB.only().join(','), TB.BASE.join(',')]);
            let err = null; try { TB.setExtra('Bad'); } catch (e) { err = e.message; } res.push(['setExtraBad', err]);
            try { TB.setExtra('a,b,c,d,e,f'); } catch (e) { err = e.message; } res.push(['setExtraMany', err]);
            res.push(['afterSet', TB.isTemp('stone') ? 1 : 0, TB.isTemp('pumpkin') ? 1 : 0, TB.order([{ name: 'cobblestone', count: 9 }, { name: 'stone', count: 3 }]).join(',')]);
            const bot = { inventory: { items: () => [{ name: 'dirt', count: 30 }, { name: 'minecraft:dirt', count: 5 }, { name: 'stone', count: 3 }, { name: 'oak_planks', count: 10 }] }, __reserve: new Map([['dirt', 10], ['oak_planks', 12]]) };
            res.push(['freeHeld', JSON.stringify(TB.freeHeld(bot))]);
            modes.push([env, res]);
        }
        delete process.env.TEMP_BLOCK;
        out.tempblocks = modes;
    }
    // ---- sites
    {
        const { Sites } = require(path.join(ROOT, 'src/work/bot/sites'));
        const runs = [];
        const NAMESS = ['tools1', 'ore', 'trash', 'a', 'b', 'c', 'gate-n', 'gate-o', 'Bad', 'x'.repeat(25), 'any1', 'free', 'f1'];
        const PURP = ['tools', 'ore', 'trash', 'food', 'blocks', 'any', 'materials', 'free', 'furnace', 'portal', 'other', 'junk', 'storage', 'machine', 'wood', '', undefined];
        const ITEMS = ['diamond', 'dirt', 'iron_pickaxe', 'bread', 'oak_log', 'raw_iron', 'create:zinc_ingot', 'mod:x_nugget', 'cobblestone', 'emerald'];
        const site = () => {
            const s = { name: pickOf(NAMESS), x: rnd(20) ? rnd(2000) - 1000 : 1.5, y: 64, z: rnd(2000) - 1000 };
            if (rnd(4)) s.purpose = pickOf(PURP); else s.tags = [pickOf(PURP), pickOf(PURP)].filter((x) => x !== undefined);
            if (rnd(5) === 0) s.dim = pickOf(['nether', 'the_end', 'twilightforest:tf', 'bad dim']);
            if (rnd(6) === 0) s.twin = pickOf(NAMESS); if (rnd(6) === 0) s.leads = pickOf(['nether', 'overworld', 'bad']);
            if (rnd(5) === 0) s.label = pickOf(['the big tree', '  ', 'a<b', 'x'.repeat(41)]);
            if (rnd(4) === 0) s.via = pickOf(NAMESS);
            if (rnd(8) === 0) s.ender = { left: pickOf(['white', 'Light Blue', 'silver', 3, 'teal']), middle: 'red', right: 'blue', owner: pickOf([undefined, '0123abcd-0000-0000-0000-00000000abcd', 'nope']) };
            return s;
        };
        const sc = (s) => (s ? [s.name, s.x, s.y, s.z, s.purpose, s.label ?? '~', s.via ?? '~', s.ender ? `${s.ender.left}/${s.ender.middle}/${s.ender.right}/${s.ender.owner ?? '~'}` : '~', s.dim ?? '~', s.twin ?? '~', s.leads ?? '~', s.linked ?? '~'].join('|') : 'null');
        for (let run = 0; run < 30; run++) {
            const stored = []; for (let i = 0; i < 6; i++) stored.push(site());
            const S = new Sites(stored);
            const ops = [['new', stored, `${S.list().map(sc).join('#')}|${JSON.stringify(S.migrated)}`]];
            for (let i = 0; i < 120; i++) {
                const k = rnd(100); let op, res;
                const from = rnd(3) ? { x: rnd(3000) - 1500, z: rnd(3000) - 1500, dim: pickOf([undefined, 'overworld', 'nether']) } : null;
                try {
                    if (k < 35) { const s = site(), loose = !rnd(4); op = ['add', s, loose]; res = sc(S.add(s, { loose })); }
                    else if (k < 42) { const n = pickOf(NAMESS); op = ['remove', n]; res = S.remove(n) ? 1 : 0; }
                    else if (k < 50) { const t = pickOf(PURP.filter(Boolean)); op = ['find', t, from]; res = sc(S.find(t, from)); }
                    else if (k < 56) { const t = pickOf([...NAMESS, ...PURP.filter(Boolean)]); op = ['pick', t, from]; res = sc(S.pick(t, from)); }
                    else if (k < 62) { const t = pickOf(PURP.filter(Boolean)); op = ['findAll', t, from]; res = S.findAll(t, from).map(sc).join('#'); }
                    else if (k < 70) { const p = pickOf([undefined, 'tools', 'food', 'trash', 'junk']); op = ['sources', from, p ?? null]; res = S.sources(from, p).map(sc).join('#'); }
                    else if (k < 78) { const it = pickOf(ITEMS); op = ['placeFor', it, from]; res = sc(S.placeFor(it, from, {})); }
                    else if (k < 84) { const it = pickOf(ITEMS); op = ['storesFor', it, from]; res = S.storesFor(it, from, {}).map(sc).join('#'); }
                    else if (k < 88) { const it = pickOf(ITEMS); op = ['classSite', it]; res = sc(S.classSite(it, {})); }
                    else if (k < 92) { const c = rnd(2) ? S.list()[0] : { x: 1, y: 2, z: 3 }; op = ['through', c ? [c.x, c.y, c.z] : [0, 0, 0]]; res = JSON.stringify(c ? S.through(c.x, c.y, c.z) : null); }
                    else if (k < 95) { const ch = pickOf([10, 1, 200, 0, 1.5]); op = ['setReach', ch]; S.setReach(ch); res = S.reach; }
                    else if (k < 98) { const n = pickOf(NAMESS); op = ['withdrawable', n]; res = S.withdrawable(n) ? 1 : 0; }
                    else { op = ['list']; res = S.list().map(sc).join('#'); }
                } catch (e) { res = `ERR ${e.message}`; }
                ops.push([op, res]);
            }
            runs.push(ops);
        }
        out.sites = runs;
    }
    // ---- Ender Storage
    {
        const es = require(path.join(ROOT, 'src/work/world/enderstorage'));
        const cols = ['white', 'Light Blue', 'lightBlue', 'light_blue', 'light-blue', 'LIGHT BLUE', 'silver', 'grey', 'Light Grey', 'teal', '', 0, 15, 16, -1, 1.5, ' red ', 'aBC', 'abCdE'];
        const colours = cols.map((c) => { try { return es.colour(c); } catch (e) { return `ERR ${e.message}`; } });
        const keys = ['left=white,middle=red,right=blue,type=item', 'left=white,middle=red,right=blue,owner=0123abcd-0000-0000-0000-00000000abcd,type=item', 'left=white,middle=red,right=blue,owner=0123abcd-0000-0000-0000-00000000ABCD,type=item',
            'left=teal,middle=red,right=blue,type=item', 'left=white,middle=red,right=blue,type=liquid', 'left=white,middle=red,right=blue', 'x', 'left=white,middle=red,right=blue,owner=--------------------------------------,type=item'];
        const parsed = keys.map((k) => { const p = es.parseKey(k); return p ? `${es.keyOf(p, p.type)}|${es.label(p)}` : 'null'; });
        const items = [{ id: 'minecraft:dirt', Count: 5 }, { id: 'minecraft:stone', Count: 64 }, { id: 'minecraft:dirt', Count: 3 }, { id: 'minecraft:air', Count: 9 }, { id: 'minecraft:apple', Count: 8 }, { id: 'minecraft:Apple', Count: 8 }, { Count: 2 }, { id: 'x', Count: 'bad' }];
        const summary = es.summarize(items).map((s) => [s.item, s.count]);
        // two data files (the newer wins) written as the mod writes them
        const nbtw = require('prismarine-nbt');
        const file = (content) => zlib.gzipSync(nbtw.writeUncompressed({ type: 'compound', name: '', value: Object.fromEntries(Object.entries(content).map(([k, v]) => [k, { type: 'compound', value: { size: { type: 'byte', value: v.size }, Items: { type: 'list', value: { type: 'compound', value: v.items.map((it, i) => ({ Slot: { type: 'byte', value: i }, id: { type: 'string', value: it.id }, Count: { type: 'byte', value: it.n }, ...(it.tag ? { tag: { type: 'compound', value: { Damage: { type: 'int', value: 3 } } } } : {}) })) } } } }])) }, 'big'));
        const os = require('os'); const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ender-')); fs.mkdirSync(path.join(dir, 'EnderStorage'));
        const d1 = file({ 'left=white,middle=white,right=white,type=item': { size: 1, items: [{ id: 'minecraft:dirt', n: 5 }, { id: 'minecraft:diamond_pickaxe', n: 1, tag: true }] }, 'left=red,middle=red,right=red,owner=0123abcd-0000-0000-0000-00000000abcd,type=item': { size: 2, items: [{ id: 'minecraft:air', n: 0 }] }, garbage: { size: 0, items: [] } });
        const d2 = file({ 'left=blue,middle=white,right=white,type=item': { size: 0, items: [{ id: 'minecraft:stone', n: 64 }, { id: 'minecraft:stone', n: 3 }] } });
        fs.writeFileSync(path.join(dir, 'EnderStorage', 'data1.dat'), d1); fs.writeFileSync(path.join(dir, 'EnderStorage', 'data2.dat'), d2);
        fs.utimesSync(path.join(dir, 'EnderStorage', 'data1.dat'), 1000, 1000); fs.utimesSync(path.join(dir, 'EnderStorage', 'data2.dat'), 2000, 2000);
        let store = null; es.readStore(dir).then((s) => { store = s; });
        const done = () => new Promise((r) => setImmediate(r));
        out.ender = { cols, colours, keys, parsed, items, summary, d1: d1.toString('base64'), d2: d2.toString('base64'), pending: () => store };
        out.enderStore = done;
    }
    // ---- the crew planner's facts: drive.js rules(job, bot) + the Mover's, over generated job states, bots and worlds
    {
        const { Target } = require(path.join(ROOT, 'src/build/target'));
        const L = require(path.join(ROOT, 'src/work/jobs/litematic'));
        const DR = require(path.join(ROOT, 'src/build/drive'));
        const { View } = require(path.join(ROOT, 'src/build/move'));
        const registry = require('prismarine-registry')('1.21.1');
        const parsed = L.parse(fs.readFileSync(path.join(LIT, 'iron-farm-34.litematic')));
        const pl = L.place(parsed, { pos: { x: 100, y: 64, z: -200 }, rotation: 'CLOCKWISE_90', mirror: 'NONE' }, { keepAir: true });
        const t = new Target(pl.bp, pl.origin);
        const sid = (n, p = {}) => { const b = registry.blocksByName[n]; const B = require('prismarine-block')(registry); const x = B.fromProperties(n, p, 0); return x.stateId; };
        const extra = [sid('air'), sid('stone'), sid('water'), sid('lava'), sid('chest'), sid('redstone_wire'), sid('glass_pane'), sid('oak_slab', { waterlogged: true }), sid('bedrock'), sid('pumpkin'), sid('cobblestone_wall'), sid('hopper'), sid('white_bed')];
        const scen = [];
        const RK = { canDig: 1, ownTemp: 2, occupied: 3, othersMove: 4, columnBusy: 5, buildBlock: 6, tempCost: 7, noPillar: 8, noTemp: 9, doomed: 10, othersTemp: 11, noBridge: 15 };
        for (let s = 0; s < 12; s++) {
            // a region of the target box (plus a margin): world states from the target's own states and the extras
            const bx = t.box, x0 = bx.x + rnd(Math.max(1, bx.sx - 12)) - 2, y0 = bx.y + rnd(Math.max(1, bx.sy - 8)) - 1, z0 = bx.z + rnd(Math.max(1, bx.sz - 12)) - 2, W = 14, H = 10, D = 14;
            const B = require('prismarine-block')(registry);
            const cells = new Map(), unloaded = new Set();
            for (let cx = Math.floor((x0 - 2) / 16); cx <= Math.floor((x0 + W + 2) / 16); cx++) for (let cz = Math.floor((z0 - 2) / 16); cz <= Math.floor((z0 + D + 2) / 16); cz++) if (rnd(9) === 0) unloaded.add(`${cx},${cz}`);
            const list = [];
            for (let x = x0 - 2; x < x0 + W + 2; x++) for (let y = y0 - 2; y < y0 + H + 2; y++) for (let z = z0 - 2; z < z0 + D + 2; z++) {
                let st;
                const r = rnd(10);
                if (r < 5 && t.inside(x, y, z)) { const w = t.at(x, y, z); try { st = B.fromProperties(w.name, w.props, 0).stateId; } catch (_) { st = extra[0]; } if (st === undefined || st === null || Number.isNaN(st)) st = extra[0]; }
                else st = pickOf(extra);
                cells.set(`${x},${y},${z}`, st); list.push(st);
            }
            const world = { getColumnAt: ({ x, z }) => (unloaded.has(`${Math.floor(x / 16)},${Math.floor(z / 16)}`) ? null : { getBlockStateId: ({ x: lx, y, z: lz }) => { const wx = Math.floor(x / 16) * 16 + lx, wz = Math.floor(z / 16) * 16 + lz; const v = cells.get(`${wx},${y},${wz}`); return v === undefined ? 0 : v; } }) };
            // the job
            const L2 = new TempLedger({ now: () => 5000 });
            const names = ['a', 'b', 'c', 'd'];
            const rc = () => ({ x: x0 + rnd(W), y: y0 + rnd(H), z: z0 + rnd(D) });
            for (let i = 0; i < 40; i++) { const c = rc(), by = pickOf(names); L2.intend(c, 'pumpkin', pickOf(['pillar', 'bridge', 'scaffold', 'fill', 'seal']), by); if (rnd(2)) L2.observe(c, 'pumpkin'); if (rnd(4) === 0) L2.release(by, { why: 'x' }); if (rnd(6) === 0) L2.orphan(by, 'died'); }
            const tasks = new Map(), claims = new Map();
            for (let i = 0; i < 60; i++) { const c = rc(), k = `${c.x},${c.y},${c.z}`; tasks.set(k, { kind: pickOf(['untemp', 'clear', 'place', 'fill']) }); if (rnd(2)) claims.set(k, pickOf(names)); }
            const bots = new Map(names.map((n) => [n, { station: rnd(4) ? [rc()] : [] }]));
            const routes = new Map(); for (const n of names) if (rnd(2)) { const fl = new Set(); for (let i = 0; i < 20; i++) { const c = rc(); fl.add(`${c.x},${c.y},${c.z}`); } routes.set(n, { floors: fl, until: pickOf([4000, 9000]) }); }
            const columns = new Map(); for (let i = 0; i < 10; i++) { const c = rc(); columns.set(`${c.x},${c.z}`, { by: pickOf(names), until: pickOf([4000, 9000]) }); }
            const depot = []; for (let i = 0; i < 3; i++) { const c = rc(); const d = { x: c.x, y: c.y, z: c.z }; if (rnd(2)) d.fx = rnd(3) - 1; if (rnd(2)) d.fy = rnd(3) - 1; if (rnd(2)) d.fz = rnd(3) - 1; depot.push(d); }
            const sites = [rc(), rc()];
            const anchorAt = rnd(2) ? rc() : null;
            const job = { t, ledger: L2, tasks, claims, bots, routes, columns, depot, sites, anchorAt };
            // the bots and their views
            const pos = new Map(names.map((n) => { const c = rc(); return [n, { x: c.x + rnd(100) / 100, y: c.y + pickOf([0, 0.5, -0.2]), z: c.z + rnd(100) / 100 }]; }));
            const items = (n) => [{ name: 'pumpkin', count: 9 }, ...(rnd(2) ? [{ name: pickOf(['stone', 'glass', 'smooth_stone', 'oak_planks']), count: 4 }] : [])];
            const res = [];
            const realNow = Date.now; Date.now = () => 5000;
            try {
                for (const me of names) {
                    const players = {}; for (const n of names) if (rnd(5)) players[n] = { username: n, entity: { position: pos.get(n) } };
                    players.stranger = { username: 'stranger', entity: { position: pos.get('a') } };
                    const its = items(me), mine = new Set(); for (let i = 0; i < 5; i++) { const c = rc(); mine.add(`${c.x},${c.y},${c.z}`); }
                    const bot = { username: me, registry, world, entity: { position: pos.get(me) }, players, inventory: { items: () => its }, __mine: mine, blockAt: () => null };
                    const R = DR.rules(job, bot);
                    const badPillar = new Map(), badBridge = new Map();
                    for (let i = 0; i < 6; i++) { const c = rc(); badPillar.set(`${c.x},${c.y},${c.z}`, pickOf([4000, 9000])); const d = pickOf([[1, 0], [-1, 0], [0, 1], [0, -1]]); badBridge.set(`${c.x},${c.y},${c.z}>${c.x + d[0]},${c.z + d[1]}`, pickOf([4000, 9000])); }
                    R.noPillar = (x, y, z) => (badPillar.get(`${x},${y},${z}`) || 0) > Date.now();
                    R.noBridge = (x, y, z, tx, tz) => (badBridge.get(`${x},${y},${z}>${tx},${tz}`) || 0) > Date.now();
                    const view = new View(bot, R);
                    // the functions planRust hands to the planner (move.js planRust: fns)
                    const yes = (f) => (x, y, z) => !!f(x, y, z);
                    const fns = {
                        [RK.canDig]: (x, y, z) => { const k = `${x},${y},${z}`, c = view.digC || (view.digC = new Map()); let v = c.get(k); if (v === undefined) { const b = view.raw(x, y, z); v = !!b && R.canDig(x, y, z, b, view); c.set(k, v); } return !!v; },
                    };
                    for (const n of ['ownTemp', 'occupied', 'othersMove', 'buildBlock', 'noPillar', 'noTemp', 'doomed', 'othersTemp']) fns[RK[n]] = yes(R[n]);
                    fns[RK.columnBusy] = (x, y, z) => !!R.columnBusy(x, z);
                    fns[RK.tempCost] = (x, y, z) => { const v = R.tempCost(x, y, z, view); return typeof v === 'number' ? v : NaN; };
                    [[1, 0], [-1, 0], [0, 1], [0, -1]].forEach(([dx, dz], i) => { fns[RK.noBridge + i] = (x, y, z) => !!R.noBridge(x, y, z, x + dx, z + dz); });
                    const host = (k, x, y, z) => { const f = fns[k]; if (!f) return 0; const v = f(x, y, z); return typeof v === 'boolean' ? (v ? 1 : 0) : (v === undefined || v === null ? 0 : v); };
                    const q = [];
                    for (let i = 0; i < 1500; i++) { const c = i < 600 ? rc() : { x: x0 - 1 + rnd(W + 2), y: y0 - 1 + rnd(H + 2), z: z0 - 1 + rnd(D + 2) }; const k = pickOf([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 16, 17, 18]); q.push([k, c.x, c.y, c.z, num(host(k, c.x, c.y, c.z))]); }
                    // the cells of the crew's bodies: occupied, and canDig under them (underCrew)
                    for (const p of Object.values(players)) { const fx = Math.floor(p.entity.position.x), fy = Math.floor(p.entity.position.y + 0.16), fz = Math.floor(p.entity.position.z); for (const [k, dy] of [[3, 0], [1, -1], [1, -2], [1, -3], [3, 1]]) q.push([k, fx, fy + dy, fz, num(host(k, fx, fy + dy, fz))]); }
                    // the non-planner closures the drive reads directly
                    const more = [];
                    for (let i = 0; i < 300; i++) { const c = rc(); more.push([c.x, c.y, c.z, R.isTemp(c.x, c.y, c.z) ? 1 : 0, R.ownPillar(c.x, c.y, c.z) ? 1 : 0, R.mayDig(c.x, c.y, c.z) ? 1 : 0, R.buildBlock(c.x, c.y, c.z) ?? '~']); }
                    res.push({ me, pos: pos.get(me), crew: Object.values(players).filter((p) => p.username !== me && bots.has(p.username)).map((p) => [p.entity.position.x, p.entity.position.y, p.entity.position.z]), items: its.map((i) => [i.name, i.count]), mine: [...mine],
                        badPillar: [...badPillar], badBridge: [...badBridge], q, more });
                }
            } finally { Date.now = realNow; }
            scen.push({ region: [x0 - 2, y0 - 2, z0 - 2, W + 4, H + 4, D + 4], cells: list, unloaded: [...unloaded], ledger: L2.list().map((e) => [e.x, e.y, e.z, e.item, e.how, e.by, e.state, e.released ? 1 : 0, e.orphan ? 1 : 0]),
                tasks: [...tasks].map(([k, v]) => [k, v.kind]), claims: [...claims], bots: [...bots].map(([n, b]) => [n, b.station.map((c) => [c.x, c.y, c.z])]), routes: [...routes].map(([n, r]) => [n, [...r.floors], r.until]),
                columns: [...columns].map(([k, v]) => [k, v.by, v.until]), depot, sites: sites.map((c) => [c.x, c.y, c.z]), anchorAt: anchorAt ? [anchorAt.x, anchorAt.y, anchorAt.z] : null, res });
        }
        out.facts = { placement: ['iron-farm-34.litematic', 'CLOCKWISE_90', 'NONE', 100, 64, -200], scen };
    }
    // (the Ender Storage read is async: finish it, then write)
    const finish = async () => { await out.enderStore(); await new Promise((r) => setTimeout(r, 50)); const st = out.ender.pending(); delete out.enderStore; delete out.ender.pending;
        out.ender.store = st && { file: st.file ? path.basename(st.file) : null, frequencies: st.frequencies.map((f) => [f.key, f.type, f.left, f.middle, f.right, f.owner ?? '~', f.size, f.used, f.items.map((i) => [i.item, i.count]), f.slots.map((s) => [s.slot, s.id, s.count, s.tag ? 1 : 0])]) };
        write('work_registries.json.gz', out); console.log(written.join('\n')); };
    finish().catch((e) => { console.error(e); process.exit(1); });
}

// ---------------------------------------------------------------------------------------------------------------- world: region files, columns, SNBT, map index
if (!only || only === 'world') {
    const MCA = require(path.join(ROOT, 'src/work/world/mca'));
    const COL = require(path.join(ROOT, 'src/work/world/column'));
    const SN = require(path.join(ROOT, 'src/work/world/snbt'));
    const { MapStore } = require(path.join(ROOT, 'src/work/world/maps'));
    const nbtw = require('prismarine-nbt');
    const W = path.join(ROOT, 'rust/aipbot/tests/fixtures/mca');
    // a synthetic region r.5.5.mca: chunks that exercise every branch (gzip, raw, external flag, a bad length, bad NBT, missing yPos, not full,
    // no heightmap, an all-air section, a palette of one, data too short, a heightmap too short), beside the real files of a 1.21.1 world
    {
        const L = (v) => [Number(BigInt.asIntN(32, v >> 32n)), Number(BigInt.asIntN(32, v & 0xffffffffn))];
        const pack = (vals, bits) => { const per = Math.floor(64 / bits), n = Math.ceil(vals.length / per), out = []; for (let k = 0; k < n; k++) { let w = 0n; for (let j = 0; j < per; j++) { const i = k * per + j; if (i < vals.length) w |= BigInt(vals[i]) << BigInt(j * bits); } out.push(L(w)); } return out; };
        const sec = (Y, palette, fill) => {
            const o = { Y: { type: 'byte', value: Y }, block_states: { type: 'compound', value: { palette: { type: 'list', value: { type: 'compound', value: palette.map((n) => ({ Name: { type: 'string', value: n } })) } } } } };
            if (fill) { const bits = Math.max(4, Math.ceil(Math.log2(palette.length))); o.block_states.value.data = { type: 'longArray', value: pack(Array.from({ length: 4096 }, (_, i) => fill(i)), bits) }; }
            return o;
        };
        const hm = (h) => ({ type: 'longArray', value: pack(Array.from({ length: 256 }, (_, i) => h(i)), 9) });
        const chunk = (o) => {
            const v = { sections: { type: 'list', value: { type: 'compound', value: o.secs } } };
            if (o.yPos !== undefined) v.yPos = { type: 'int', value: o.yPos };
            if (o.status) v.Status = { type: 'string', value: o.status };
            if (o.hm) v.Heightmaps = { type: 'compound', value: { MOTION_BLOCKING: o.hm } };
            return nbtw.writeUncompressed({ type: 'compound', name: '', value: v }, 'big');
        };
        const P = ['minecraft:air', 'minecraft:stone', 'minecraft:grass_block', 'minecraft:water', 'minecraft:oak_leaves', 'minecraft:dirt', 'minecraft:oak_log', 'minecraft:torch', 'minecraft:sand'];
        const good = (seed) => ({ yPos: -4, status: 'minecraft:full', hm: hm((i) => 64 + 64 + ((i * 7 + seed) % 20)), secs: [sec(-4, ['minecraft:bedrock']), sec(3, P, (i) => (i * 13 + seed) % P.length), sec(4, P, (i) => ((i >> 8) > 8 ? 0 : (i * 5 + seed) % P.length)), sec(5, ['minecraft:air'])] });
        const chunks = new Map();
        const put = (i, comp, body, extra = {}) => chunks.set(i, { comp, body, ...extra });
        put(0, 2, zlib.deflateSync(chunk(good(1))));
        put(1, 1, zlib.gzipSync(chunk(good(2))));
        put(2, 3, chunk(good(3)));                                                   // raw bytes under the id 3 (LZ4 in 24w04a+): parsed as they are
        put(3, 130, zlib.deflateSync(chunk(good(4))));                               // external chunk flag
        put(4, 2, zlib.deflateSync(chunk(good(5))), { len: 1 });                     // a length under 2
        put(5, 2, Buffer.from('not zlib at all'));
        put(6, 2, zlib.deflateSync(chunk({ ...good(6), yPos: undefined })));
        put(7, 2, zlib.deflateSync(chunk({ ...good(7), status: 'minecraft:features' })));
        put(8, 2, zlib.deflateSync(chunk({ ...good(8), hm: undefined })));
        put(9, 2, zlib.deflateSync(chunk({ ...good(9), secs: [sec(3, P, (i) => i % 3), { Y: { type: 'byte', value: 4 }, block_states: { type: 'compound', value: { palette: { type: 'list', value: { type: 'compound', value: [{ Name: { type: 'string', value: 'minecraft:stone' } }, { Name: { type: 'string', value: 'minecraft:dirt' } }] } }, data: { type: 'longArray', value: [[0, 1]] } } } }] })));
        put(10, 2, zlib.deflateSync(chunk({ ...good(10), hm: { type: 'longArray', value: [[0, 5]] } })));
        put(11, 2, zlib.deflateSync(chunk({ ...good(11), status: 'full', secs: [sec(4, ['minecraft:air', 'minecraft:cave_air']), sec(3, ['minecraft:air', 'minecraft:stone', 'x:air', 'minecraft:void_air'], (i) => (i * 3) % 4)] })));
        put(40, 2, zlib.deflateSync(chunk(good(12))));
        put(1023, 2, zlib.deflateSync(chunk(good(13))));
        // lay out: sectors from 2
        const sectors = []; let at = 2; const hdr = Buffer.alloc(8192);
        for (const [i, c] of chunks) {
            const len = c.len !== undefined ? c.len : c.body.length + 1;
            const raw = Buffer.alloc(5 + c.body.length); raw.writeInt32BE(len, 0); raw[4] = c.comp; c.body.copy(raw, 5);
            const n = Math.ceil(raw.length / 4096), pad = Buffer.alloc(n * 4096); raw.copy(pad);
            hdr.writeUIntBE(at, i * 4, 3); hdr[i * 4 + 3] = n; sectors.push(pad); at += n;
        }
        hdr.writeUIntBE(9999, 50 * 4, 3); hdr[50 * 4 + 3] = 1;                       // a chunk past the end of the file
        fs.writeFileSync(path.join(W, 'region', 'r.5.5.mca'), Buffer.concat([hdr, ...sectors]));
    }
    // real chunks of a 1.21.1 world (the simulator's seed -3948922381433624433, region r.1.1): ten full chunks and two that are not, their stored bytes
    // copied as they are into r.0.0.mca (when the source is mounted at /sw; the copy is kept in the repo)
    {
        const srcf = '/sw/-3948922381433624433/region/r.1.1.mca';
        if (fs.existsSync(srcf)) {
            const b = fs.readFileSync(srcf), hdr = Buffer.alloc(8192), parts = []; let at = 2, full = 0, other = 0;
            for (let i = 0; i < 1024 && (full < 10 || other < 2); i++) {
                const off = b.readUIntBE(i * 4, 3), n = b[i * 4 + 3]; if (!off || !n) continue;
                const len = b.readInt32BE(off * 4096), v = nbtw.parseUncompressed(zlib.inflateSync(b.subarray(off * 4096 + 5, off * 4096 + 4 + len)), 'big').value;
                const isFull = v.Status && v.Status.value === 'minecraft:full';
                if (isFull ? full >= 10 : other >= 2) continue;
                if (isFull) full++; else other++;
                const chunk = b.subarray(off * 4096, (off + n) * 4096);
                hdr.writeUIntBE(at, i * 4, 3); hdr[i * 4 + 3] = n; parts.push(chunk); at += n;
            }
            fs.writeFileSync(path.join(W, 'region', 'r.0.0.mca'), Buffer.concat([hdr, ...parts]));
        }
    }
    const out = { regions: [], tops: [], snbt: [], replies: [], index: null };
    const digest = (a) => { let h = FNV0; for (let i = 0; i < a.length; i += 4096) h = fnv(h, Buffer.from(a.buffer, a.byteOffset + i, Math.min(4096, a.length - i)).toString('hex')); return h; };
    for (const f of ['r.0.0.mca', 'r.5.5.mca']) for (const top of [null, -10, 40, 63, 70, 200, 319]) {
        const r = MCA.readRegion(path.join(W, 'region', f), top);
        out.regions.push([f, top, r.names.map((n) => (n === undefined ? null : n)), digest(r.idx), digest(r.h), r.chunks, r.skipped]);
    }
    let seed = 5; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
    for (let i = 0; i < 400; i++) {
        const x = i < 300 ? rnd(512) : 5 * 512 + rnd(512), z = i < 300 ? rnd(64) : 5 * 512 + rnd(64);
        let r; try { const t = COL.topAt(path.join(W, 'region'), x, z); r = t ? `${t.y}|${t.block}` : 'null'; } catch (e) { r = 'ERR'; }
        let r2; try { const t = COL.topAt(path.join(W, 'region'), x, z, (n) => n !== 'minecraft:air'); r2 = t ? `${t.y}|${t.block}` : 'null'; } catch (e) { r2 = 'ERR'; }
        out.tops.push([x, z, r, r2]);
    }
    const texts = ['{a: 1b, s: "x", l: [1, 2], arr: [I; 1, 2]}', '{}', '[]', '[B;]', '{"quoted key": \'v\\\'q\', n: -1.5e3f, b: true, c: false, w: word}', '{a:1,}', '{a:1', '"unterminated', '"esc\\', '1 2', '',
        '  {x: {y: {z: [ {}, [1b,2s,3L], "s" ]}}}  ', '{2: a, 1: b, x: c, 1: d}', '{a: .5, b: 1., c: 1e, d: -0, e: 007, f: 1.5D, g: +1}', 'x'.repeat(300), '[' .repeat(45) + ']'.repeat(45), '{a: [1, 2,]}',
        '{a=1}', '{"a":1}', "{'k': 'v'}", '[L; 1L, -2L]', '{a: "\\u00e9"}', '{ä: 1}', '{a: 1}{', '{Inventory: [{Slot: 0b, id: "minecraft:stone", count: 64}]}'];
    for (const t of texts) { let r; try { r = JSON.stringify(SN.parse(t)); } catch (e) { r = `ERR ${e.message}`; } out.snbt.push([t, r]); }
    const replies = ['Bot1 has the following entity data: {Health: 20.0f}', '\x1b[0mThe block at 1, 2, 3 has the following block data: {Items: []}', 'No entity was found', '', 'Storage x has the following storage data: [1, 2]',
        'data: 5b and more', 'Found data: entity data: {a: 1}'];
    for (const t of replies) { let r; try { r = JSON.stringify(SN.fromReply(t)); } catch (e) { r = `ERR ${e.message}`; } out.replies.push([t, r]); }
    const st = new MapStore(W);
    out.index = { available: st.available, overworld: st.index('overworld').map((r) => [r.rx, r.rz, r.bytes]), nether: st.index('nether').map((r) => [r.rx, r.rz]) };
    write('work_world.json.gz', out);
}

// ---------------------------------------------------------------------------------------------------------------- Syncmatica: scripted servers
if (!only || only === 'syncmatica') {
    const sm = require(path.join(ROOT, 'src/transport/syncmatica'));
    const crypto = require('crypto');
    const realST = global.setTimeout, realCT = global.clearTimeout, realUUID = crypto.randomUUID;
    global.setTimeout = () => ({ unref() {} }); global.clearTimeout = () => {};
    let uidN = 0; crypto.randomUUID = () => `00000000-0000-4000-8000-${String(++uidN).padStart(12, '0')}`;
    let seed = 31; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
    const pickOf = (a) => a[rnd(a.length)];
    const F = new Set(sm.FEATURES);
    const uuid = () => Array.from({ length: 4 }, () => (rnd(0x10000) * 0x10000 + rnd(0x10000)).toString(16).padStart(8, '0')).join('').replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5');
    const pc = (p) => [p.id, p.fileName, p.hash, p.name ?? '~', p.owner ?? '~', p.ownerName ?? '~', p.lastModifiedBy ?? '~', p.lastModifiedName ?? '~', p.litematicVersion ?? '~', p.dataVersion ?? '~',
        `${p.pos.x},${p.pos.y},${p.pos.z}`, p.dimension, p.rotation, p.mirror, (p.subRegions || []).map((q) => `${q.name}@${q.pos.x},${q.pos.y},${q.pos.z}@${q.rotation}@${q.mirror}`).join(';')].join('|');
    const meta = () => ({ id: uuid(), fileName: pickOf(['a.litematic', 'farm.litematic', 'ü.litematic']), hash: uuid(), name: pickOf(['a', 'farm', '']), owner: uuid(), ownerName: pickOf(['Seia_Y', 'x']),
        lastModifiedBy: uuid(), lastModifiedName: pickOf(['', 'y']), litematicVersion: pickOf([7, 6, 300]), dataVersion: pickOf([5023, 3955]), pos: { x: rnd(2000) - 1000, y: rnd(300) - 64, z: rnd(2000) - 1000 },
        dimension: pickOf(['minecraft:overworld', 'minecraft:the_nether']), rotation: pickOf(sm.ROTATIONS), mirror: pickOf(sm.MIRRORS), subRegions: rnd(3) ? [] : [{ name: 'r', pos: { x: 1, y: 2, z: 3 }, rotation: 'CLOCKWISE_90', mirror: 'NONE' }] });
    const enc = (t, b) => sm.encode(t, b);
    const W = () => new sm.Writer();
    const runs = [];
    const finish = async () => {
        for (let run = 0; run < 25; run++) {
            const sent = [], events = [], prom = [];
            const c = new sm.SyncmaticaClient({}, { send: (b) => sent.push(b.toString('hex')) });
            c.on('ready', (l) => events.push(`ready:${l.map(pc).join('#')}`)); c.on('placement', (p) => events.push(`placement:${pc(p)}`)); c.on('removed', (id) => events.push(`removed:${id}`));
            c.on('message', (m) => events.push(`message:${m.type}|${m.text}`)); c.on('log', (s) => events.push(`log:${s}`)); c.on('error_packet', (t, e) => events.push(`error:${t}|${e.message}`));
            const files = new Map(); const fetched = new Set();
            const steps = [], queue = [];
            for (let i = 0; i < 80; i++) {
                const k = i === 0 ? 15 : rnd(100); let step;
                if (queue.length && rnd(3)) step = queue.shift(); else {
                const ids = [...c.placements.keys()], known = () => (ids.length && rnd(4) ? pickOf(ids) : uuid());
                if (k < 6) step = ['in', enc('register_version', W().utf(pickOf(['0.3.20', 'x'])).done())];
                else if (k < 9) step = ['in', enc('feature_request')];
                else if (k < 12) step = ['in', enc('feature', W().utf('CORE\nFEATURE\nCORE\n').done())];
                else if (k < 20) { const ps = Array.from({ length: rnd(3) }, meta); const w = W().int(ps.length); for (const p of ps) w.bytes(sm.writeMetadata(p, F)); const b = w.done(); step = ['in', enc('confirm_user', rnd(6) ? b : b.subarray(0, Math.max(4, b.length - 5)))]; }
                else if (k < 28) { const p = meta(); const b = sm.writeMetadata(p, F); step = ['in', enc('register_metadata', rnd(6) ? b : b.subarray(0, 20))]; }
                else if (k < 32) step = ['in', enc('remove_syncmatic', W().uuid(known()).done())];
                else if (k < 40) { const id = known(), p = meta(); const w = W().uuid(id); sm.readPosition; const pw = new sm.Writer(); const body = Buffer.concat([w.done(), (() => { const x = new sm.Writer(); x.pos(p.pos).utf(p.dimension).int(rnd(5) - 1).int(rnd(4)).int(0); return x.done(); })(), rnd(2) ? W().uuid(uuid()).utf('mod').done() : Buffer.alloc(0)]); void pw; step = ['in', enc('modify', rnd(7) ? body : body.subarray(0, 18))]; }
                else if (k < 43) step = ['in', enc('mesage', W().utf('info').utf('hello').done())];
                else if (k < 45) step = ['in', Buffer.concat([W().utf('syncmatica:nope').done(), Buffer.from([1, 2])])];
                else if (k < 46) step = ['in', Buffer.from([0xff, 0xff, 0xff, 0xff, 0xff, 0xff])];
                else if (k < 54) { if (!ids.length) continue; const id = pickOf(ids); step = ['fetch', id]; }
                else if (k < 64) { const id = rnd(4) ? uuid() : pickOf([...fetched, uuid()]); const f = files.get(id) || Buffer.alloc(30000 + rnd(9000), rnd(256)); files.set(id, f); const n = pickOf([16384, 5000, 30]); const part = f.subarray(0, n);
                    step = ['in', enc('send_litematic', rnd(8) ? W().uuid(id).int(part.length).bytes(part).done() : W().uuid(id).int(999999).done())]; }
                else if (k < 70) { const id = pickOf([...fetched, uuid()]); step = ['in', enc('finished_litematic', W().uuid(id).done())]; }
                else if (k < 72) { const id = pickOf([...fetched, uuid()]); step = ['in', enc('cancel_litematic', W().uuid(id).done())]; }
                else if (k < 78) { const f = Buffer.alloc(rnd(40000), 3); step = ['share', f.toString('hex'), pickOf(['farm', 'x']), rnd(2000) - 1000, 64, 5]; }
                else if (k < 90) { const id = `00000000-0000-4000-8000-${String(1 + rnd(Math.max(1, uidN))).padStart(12, '0')}`; step = ['in', enc(pickOf(['request_download', 'received_litematic']), W().uuid(id).done())]; }
                else if (k < 95) { // a download the client asked for with the right hash: set the placement's hash to the file it will get
                    if (!ids.length) continue; const id = pickOf(ids); const f = Buffer.alloc(20000 + rnd(5000), 9); files.set(id, f); step = ['hash', id, sm.hashOf(f)]; }
                else step = ['in', enc('modify_finish', W().uuid(uuid()).done())];
                // a whole download or upload, its packets queued in order (other steps may come between them)
                if (step[0] === 'fetch' && rnd(2)) { const id = step[1], f = Buffer.alloc(20000 + rnd(30000), 1 + rnd(200)); queue.push(['fetch', id]); step = ['hash', id, rnd(5) ? sm.hashOf(f) : uuid()];
                    for (let o = 0; o < f.length; o += sm.CHUNK) queue.push(['in', enc('send_litematic', W().uuid(id).int(Math.min(sm.CHUNK, f.length - o)).bytes(f.subarray(o, o + sm.CHUNK)).done())]);
                    queue.push(['in', enc('finished_litematic', W().uuid(id).done())]); }
                if (step[0] === 'share') { const n = Math.ceil(step[1].length / 2 / sm.CHUNK); const id = `00000000-0000-4000-8000-${String(uidN + 1).padStart(12, '0')}`;
                    queue.push(['in', enc('request_download', W().uuid(id).done())]); for (let q = 0; q < n; q++) queue.push(['in', enc('received_litematic', W().uuid(id).done())]); }
                }
                sent.length = 0; events.length = 0; prom.length = 0;
                if (step[0] === 'in') { step[1] = step[1].toString('hex'); c.receive(Buffer.from(step[1], 'hex')); }
                else if (step[0] === 'fetch') { const id = step[1]; if (fetched.has(id) && c.downloads.has(id)) { c.fetch(id); } else { fetched.add(id); c.fetch(id).then((f) => prom.push(`downloaded:${id}:${sm.hashOf(f)}`), (e) => prom.push(`downloadFailed:${id}:${e.message}`)); } }
                else if (step[0] === 'hash') { c.placements.get(step[1]).hash = step[2]; }
                else if (step[0] === 'share') { const p = c.share({ file: Buffer.from(step[1], 'hex'), name: step[2], pos: { x: step[3], y: step[4], z: step[5] }, owner: '734c8e10-06c7-37ad-9971-6f79965693a1', ownerName: 'Seia_Y' }); p.then((q) => prom.push(`uploaded:${q.id}:${q.already}`), (e) => prom.push(`uploadFailed:${e.message}`)); step.push(uidN); }
                await null; await null; await null;
                steps.push([step, [...sent], [...events], [...prom], [...c.placements.values()].map(pc).join('#'), c.ready ? 1 : 0]);
            }
            runs.push(steps);
        }
        global.setTimeout = realST; global.clearTimeout = realCT; crypto.randomUUID = realUUID;
        write('work_syncmatica.json.gz', { runs }); if (only === 'syncmatica') console.log(written.join('\n'));
    };
    finish().catch((e) => { console.error(e); process.exit(1); });
}

if (only !== 'registries' && only !== 'syncmatica') console.log(written.join('\n'));
