'use strict';
// The Rust core's foundation (TASK-20261201-086, docs/proposed/CORE-RUST-v1.md): the committed wasm is built from the committed sources (stamp), the flag
// bits agree between src/core/flags.js and rust/aipcore/src/flags.rs, the wasm loads with the loader's ABI, a 1.21.1 table round-trips through Rust, and a
// world read goes JS -> Rust -> JS.
const assert = require('assert');
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');
const core = require('../src/core');
const T = require('../src/core/table');
const { BIT, NUMS, N } = require('../src/core/flags');

const root = path.join(__dirname, '..');
let n = 0;
const t = (name, f) => { f(); n++; console.log(`ok - ${name}`); };

t('the wasm is built from the sources in git (scripts/core/build.sh after any change under rust/aipcore)', () => {
    const files = [];
    const walk = (d) => { for (const e of fs.readdirSync(path.join(root, d), { withFileTypes: true })) { const p = `${d}/${e.name}`; if (e.isDirectory()) { if (p !== 'rust/aipcore/target') walk(p); } else if (e.name.endsWith('.rs') || e.name === 'Cargo.toml') files.push(p); } };
    walk('rust/aipcore');
    files.sort((a, b) => (Buffer.compare(Buffer.from(a), Buffer.from(b))));
    const h = crypto.createHash('sha256');
    for (const f of files) { h.update(`${f}\n`); h.update(fs.readFileSync(path.join(root, f))); }
    assert.strictEqual(fs.readFileSync(path.join(root, 'src/core/aipcore.stamp'), 'utf8').trim(), h.digest('hex'), 'stale src/core/aipcore.wasm: run scripts/core/build.sh');
});

t('flag bits agree with flags.rs', () => {
    const rs = fs.readFileSync(path.join(root, 'rust/aipcore/src/flags.rs'), 'utf8');
    const bits = {}, nums = {};
    for (const m of rs.matchAll(/pub const ([A-Z_0-9]+): u64 = 1 << (\d+);/g)) bits[m[1]] = Number(m[2]);
    for (const m of rs.matchAll(/pub const N_([A-Z_0-9]+): usize = (\d+);/g)) nums[m[1]] = Number(m[2]);
    assert.deepStrictEqual(bits, BIT);
    assert.deepStrictEqual(nums, N);
    assert.strictEqual(Number(/pub const NUMS: usize = (\d+);/.exec(rs)[1]), NUMS);
});

t('the wasm loads with the loader ABI', () => {
    const w = core.wasm();
    assert.ok(w, `not loaded: ${core.stats.loadError}`);
    assert.strictEqual(w.abi_version(), core.ABI);
});

t('a 1.21.1 table round-trips through Rust', () => {
    const reg = require('prismarine-registry')('1.21.1');
    const r = T.rows(reg);
    assert.ok(r.n > 20000);
    const h = T.upload(r);
    const row = (name, props) => { const b = reg.blocksByName[name]; return b.minStateId + (props || 0); };
    const read = (s) => { core.call('table_row', h, s); const o = core.out(); return { lo: o[0], hi: o[1], nums: [...o.slice(2, 2 + NUMS)], boxes: o[2 + NUMS] }; };
    const air = read(row('air')), stone = read(row('stone')), water = read(row('water'));
    assert.ok(air.lo & (1 << BIT.AIR) && air.lo & (1 << BIT.EMPTY_BOX) && !(air.lo & (1 << BIT.BLOCK_BOX)));
    assert.ok(stone.lo & (1 << BIT.BLOCK_BOX) && stone.lo & (1 << BIT.FULL_CUBE));
    assert.strictEqual(stone.nums[N.HARDNESS], 1.5);
    assert.strictEqual(stone.boxes, 1);
    assert.ok(water.lo & (1 << BIT.WATER));
    assert.strictEqual(water.nums[N.LEVEL], 0);
    const lava8 = read(row('lava', 8));
    assert.ok(lava8.lo & (1 << BIT.LAVA)); assert.strictEqual(lava8.nums[N.LEVEL], 8);
    // a contributor's high bit lands in the high word
    T.contribute((b, set) => { if (b.name === 'stone') set(BIT.W_SOLID); });
    const h2 = T.handle(reg);
    core.call('table_row', h2, row('stone'));
    assert.strictEqual(core.out()[1], 1 << (BIT.W_SOLID - 32));
});

t('a world read goes through host_state, unloaded is -1', () => {
    const wid = core.world((x, y, z) => (y < 0 ? null : x * 100 + z));
    assert.strictEqual(core.wasm().world_probe(wid, 3, 5, 7), 307);
    assert.strictEqual(core.wasm().world_probe(wid, 3, -1, 7), -1);
    core.dropWorld(wid);
    assert.strictEqual(core.wasm().world_probe(wid, 3, 5, 7), -1);
});

t('enabled: off by default, CORE_RUST and CORE_RUST_<PART> switch it', () => {
    const save = { ...process.env };
    delete process.env.CORE_RUST; delete process.env.CORE_RUST_CREW;
    delete process.env.MC_PLATFORM;
    assert.strictEqual(core.enabled('crew', { version: '1.21.1' }), false);          // forge (the default platform): not accepted
    process.env.MC_PLATFORM = 'fabric';
    assert.strictEqual(core.enabled('crew', { version: '1.21.1' }), true);           // accepted on Fabric 1.21.1
    assert.strictEqual(core.enabled('menu', { version: '1.21.1' }), false);          // exact but slower than JS: not accepted
    assert.strictEqual(core.enabled('crew', { version: '1.21.4' }), false);
    process.env.CORE_RUST = '1'; assert.strictEqual(core.enabled('crew', null), true);
    process.env.CORE_RUST_CREW = '0'; assert.strictEqual(core.enabled('crew', null), false);
    assert.throws(() => core.enabled('nope'));
    process.env = save;
});

console.log(`\n${n} core wasm tests passed`);
