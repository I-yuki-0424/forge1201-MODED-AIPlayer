'use strict';
// Parity fixtures of rust/aipbot/src/{work,build} (TASK-20261201-087 stage 3, docs/proposed/bot-rust/work-data.md): the JS originals of the work layer's
// data model run over generated and real inputs, their outputs written as gzip JSON that rust/aipbot/tests/work_l3.rs reads and compares exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/work_fixtures.js [--out rust/aipbot/tests/fixtures]
//
// Long outputs are compared through FNV-1a 32 digests of canonical lines (the same canonical form is written by the Rust test): a mismatch names the
// block, state or layer it is in. The litematic files are rust/aipbot/tests/fixtures/litematic/*.litematic (copies of tests/fixtures/*.litematic and
// /mnt/data/forgeaip-play/t26/out/bp-076/*.litematic).
//
// Files:
//   work_patterns.json.gz   every regular expression the ported files use, over every block and item name of 1.21.1 plus edge strings
//   work_states.json.gz     state.js (decided, decidedProps, normalise, itemOf, matches, dynamicPair), rules.js recipe, orient.js model/recipes,
//                           vanilla.js predict, litematic itemCount, over every block state of 1.21.1
//   work_blueprints.json.gz litematic parse / toBlueprint / place (4 rotations x 3 mirrors x keepAir) of the real files, blueprint operations, Target
//                           (palette, cells, recipes, items, portals, contents, pistons, cycles, supports, machines, other phases), layout, dimensions
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');
const LIT = path.join(ROOT, 'rust/aipbot/tests/fixtures/litematic');
const only = arg('--only', null);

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

console.log(written.join('\n'));
