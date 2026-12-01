'use strict';
// The native physics in Rust (rust/aipcore/src/physics.rs, TASK-20261201-086) against its JS original (src/native/physics/player.js): the sine table, every golden
// trace replayed by both in lockstep with every state field compared exactly (Object.is, so -0 counts), random differential runs over special blocks, fluids,
// sneaking edges and step-ups on three feature sets, the switch and the trap fallback, and the time per tick of each.
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const core = require('../src/core');
const RC = require('../src/native/physics/core');
const { Physics } = require('../src/native/physics');
const { Tick, fresh } = require('../src/native/physics/player');
const M = require('../src/native/physics/mth');
const { featuresOf, DV } = require('../src/native/physics/versions');
const trace = require('../src/native/trace');
const { world } = require('./native_world');

let n = 0;
const t = (name, fn) => { fn(); n++; console.log(`  ok  ${name}`); };
assert.ok(core.wasm(), `wasm not loaded: ${core.stats.loadError}`);

const FIELDS = ['x', 'y', 'z', 'vx', 'vy', 'vz', 'onGround', 'horizontalCollision', 'minorHorizontalCollision', 'verticalCollision', 'fallDistance', 'pose', 'sprinting',
    'swimming', 'wasTouchingWater', 'eyeFluid', 'wasEyeInWater', 'noJumpDelay', 'onGroundNoBlocks', 'firstTick', 'inPowderSnow'];
function diff(a, b) {
    for (const k of FIELDS) if (!Object.is(a[k], b[k])) return `${k}: js ${a[k]} rust ${b[k]}`;
    for (const k of ['water', 'lava']) if (!Object.is(a.fluidHeight[k], b.fluidHeight[k])) return `fluidHeight.${k}: js ${a.fluidHeight[k]} rust ${b.fluidHeight[k]}`;
    for (const k of ['stuck', 'supporting']) if (JSON.stringify(a[k]) !== JSON.stringify(b[k])) return `${k}: js ${JSON.stringify(a[k])} rust ${JSON.stringify(b[k])}`;
    for (const k of ['sneak', 'jump']) if (a.keys[k] !== b.keys[k]) return `keys.${k}`;
    return null;
}
const clone = (s) => ({ ...s, keys: { ...s.keys }, attr: { ...s.attr }, effects: { ...s.effects }, fluidHeight: { ...s.fluidHeight }, speedModifiers: [...s.speedModifiers],
    stuck: s.stuck && [...s.stuck], supporting: s.supporting && [...s.supporting], imp: s.imp && { ...s.imp } });

t('the sine table is the same 65536 floats in Rust and JS', () => {
    core.call('physics_sin_table');
    const r = core.out();
    assert.strictEqual(r.length, 65536);
    for (let i = 0; i < 65536; i++) if (!Object.is(r[i], Math.fround(Math.sin((i * Math.PI * 2) / 65536)))) assert.fail(`entry ${i}: ${r[i]}`);
    assert.strictEqual(M.sin(1.234), r[Math.trunc(Math.fround(Math.fround(1.234) * Math.fround(10430.378))) & 65535]);
});

t('the state layout round-trips through Rust (State::read / write) for every field', () => {
    const s = fresh({ x: 1.25, y: -3.5, z: 7, vx: -0.1, vy: 0.2, vz: 0.3, yaw: 91.5, pitch: -12, onGround: true, fallDistance: 2.5, pose: 'crouching', eyeFluid: 'lava',
        stuck: [0.25, 0.05, 0.25], supporting: [1, -2, 3], noJumpDelay: 4, fluidHeight: { water: 0.3, lava: 0.1 } });
    const a = RC.pack(s), [p, len, bytes] = core.f64in(a);
    try { core.call('physics_step', core.table(require('prismarine-registry')('1.21.1')), core.world(() => null), 0, p, len); } finally { core.free(p, bytes); }
    const o = core.out();
    assert.strictEqual(o.length, RC.SLOTS);
    // an unloaded world: nothing to collide with, no fluid; the inputs come back where the tick does not change them
    assert.deepStrictEqual([o[6], o[7], o[41], o[42], o[55]], [91.5, -12, 20, 0.1, -64]);
});

// ---- golden traces: both implementations in lockstep, every field after every tick
const dir = path.join(__dirname, 'golden_native');
let goldenTicks = 0;
for (const file of fs.readdirSync(dir).filter((x) => x.endsWith('.jsonl')).sort()) {
    t(`golden trace ${file}: Rust equals JS on every field of every tick`, () => {
        const tr = trace.parse(fs.readFileSync(path.join(dir, file), 'utf8'));
        const reg = require('prismarine-registry')(tr.hello.version);
        const w = trace.traceWorld(tr, reg), tk = new Tick(reg.version.dataVersion, new Map());
        const r0 = tr.ticks[0].row;
        const a = fresh({ x: r0[3], y: r0[4], z: r0[5], vx: r0[6], vy: r0[7], vz: r0[8], onGround: !!r0[11], minY: tr.hello.minY ?? -64, food: 20 }), b = clone(a);
        for (const tick of tr.ticks.slice(1)) {
            const r = tick.row;
            w.until(tick.tick);
            for (const s of [a, b]) { s.yaw = Math.fround((Math.PI - r[9]) * 180 / Math.PI); s.pitch = Math.fround(-r[10] * 180 / Math.PI); s.keys = trace.keysOf(r[2]); }
            tk.step(a, w); RC.step(tk.feat, reg, b, w);
            const d = diff(a, b); assert.strictEqual(d, null, `${file} tick ${tick.tick}: ${d}`);
            goldenTicks++;
        }
    });
}

// ---- random differential runs
function rng(seed) { let s = seed >>> 0; return () => { s = (s + 0x6D2B79F5) >>> 0; let q = s; q = Math.imul(q ^ (q >>> 15), q | 1); q ^= q + Math.imul(q ^ (q >>> 7), q | 61); return ((q ^ (q >>> 14)) >>> 0) / 4294967296; }; }
const FACINGS = ['north', 'south', 'east', 'west'];
const PALETTE = [
    ['stone'], ['ice'], ['blue_ice'], ['packed_ice'], ['slime_block'], ['honey_block'], ['soul_sand'], ['cobweb'], ['sweet_berry_bush', () => ({ age: 2 })], ['powder_snow'],
    ['scaffolding', (r) => ({ distance: Math.floor(r() * 3), bottom: r() < 0.5 })], ['ladder', (r) => ({ facing: FACINGS[Math.floor(r() * 4)] })],
    ['oak_trapdoor', (r) => ({ open: r() < 0.6, facing: FACINGS[Math.floor(r() * 4)], half: r() < 0.5 ? 'bottom' : 'top' })],
    ['water', (r) => ({ level: Math.floor(r() * 16) })], ['water', () => ({ level: 0 })], ['lava', (r) => ({ level: Math.floor(r() * 16) })],
    ['bubble_column', (r) => ({ drag: r() < 0.5 })], ['oak_slab', (r) => ({ type: r() < 0.5 ? 'bottom' : 'top', waterlogged: r() < 0.2 })],
    ['oak_stairs', (r) => ({ facing: FACINGS[Math.floor(r() * 4)] })], ['oak_fence'], ['cobblestone_wall'], ['red_bed', (r) => ({ facing: FACINGS[Math.floor(r() * 4)] })],
    ['seagrass'], ['kelp_plant'], ['vine', () => ({ north: true })], ['cave_vines_plant'], ['glass'], ['magma_block'], ['oak_leaves'], ['snow', (r) => ({ layers: 1 + Math.floor(r() * 7) })],
];
function randomWorld(version, r) {
    const w = world(version);
    const floorBlock = ['stone', 'ice', 'soul_sand', 'slime_block', 'honey_block', 'stone', 'stone'][Math.floor(r() * 7)];
    w.fill(-8, 0, -8, 8, 0, 8, floorBlock);
    if (r() < 0.3) {                                                                          // open ground with low steps: step-ups, sneaking along their edges
        const low = [['oak_slab', { type: 'bottom' }], ['oak_stairs', { facing: 'north' }], ['snow', { layers: 4 }], ['soul_sand'], ['honey_block'], ['oak_slab', { type: 'bottom', waterlogged: true }]];
        for (let x = -6; x <= 6; x++) for (let z = -6; z <= 6; z++) if (r() < 0.3) { const [name, props] = low[Math.floor(r() * low.length)]; w.set(x, 1, z, name, props); }
        return w;
    }
    const dense = 0.1 + r() * 0.35;
    for (let x = -6; x <= 6; x++) for (let y = 1; y <= 6; y++) for (let z = -6; z <= 6; z++) {
        if (r() > dense * (y < 3 ? 1 : 0.5)) continue;
        const [name, props] = PALETTE[Math.floor(r() * PALETTE.length)];
        w.set(x, y, z, name, props ? props(r) : undefined);
    }
    if (r() < 0.25) w.fill(-3, 1, -3, 3, 1 + Math.floor(r() * 4), 3, 'water');          // a pool
    if (r() < 0.15) w.fill(-8, -8, -8, 8, -1, 8, 'air').fill(-1, 0, -1, 1, 0, 1, 'stone'); // a pillar top: sneaking edges
    return w;
}
function randomState(r) {
    const s = fresh({ x: -2 + r() * 4, y: 1 + Math.floor(r() * 4) + (r() < 0.5 ? 0 : r()), z: -2 + r() * 4, yaw: r() * 720 - 360, pitch: r() * 180 - 90, onGround: r() < 0.5,
        vx: (r() - 0.5) * 0.3, vy: (r() - 0.5) * 0.5, vz: (r() - 0.5) * 0.3 });
    if (r() < 0.3) s.walksOnPowderSnow = true;
    if (r() < 0.2) s.attr.movementEfficiency = r() < 0.5 ? 1 : 0.5;
    if (r() < 0.2) s.attr.waterMovementEfficiency = Math.floor(r() * 4) / 3;
    if (r() < 0.15) s.effects.jumpBoost = 1 + Math.floor(r() * 2);
    if (r() < 0.1) s.effects.slowFalling = 1;
    if (r() < 0.05) s.effects.levitation = 1;
    if (r() < 0.1) s.effects.dolphinsGrace = 1;
    if (r() < 0.2) s.speedModifiers = [{ id: 'minecraft:effect.speed', amount: 0.2, operation: 2 }, { id: 'x', amount: 0.01, operation: 0 }, { id: 'minecraft:sprinting', amount: 0.3, operation: 2 }];
    if (r() < 0.1) s.food = 4;
    if (r() < 0.05) s.ultraWarm = true;
    if (r() < 0.05) s.imp = { zza: 1, xxa: r() < 0.5 ? 0 : -1, sprinting: r() < 0.5, sneak: r() < 0.3, jumping: r() < 0.3 };
    return s;
}
const KEYS = ['forward', 'back', 'left', 'right', 'jump', 'sprint', 'sneak'];
const PROB = { forward: 0.6, back: 0.1, left: 0.2, right: 0.2, jump: 0.3, sprint: 0.4, sneak: 0.25 };

let diffTicks = 0;
const seen = { water: 0, lava: 0, swimming: 0, stuck: 0, powder: 0, climb: 0, stepUp: 0, sneakEdge: 0, crouching: 0, bounce: 0, supportOff: 0, minorHit: 0 };
function cover(tk, w, prev, s) {
    if (s.wasTouchingWater) seen.water++;
    if (s.fluidHeight.lava > 0) seen.lava++;
    if (s.swimming) seen.swimming++;
    if (s.stuck) seen.stuck++;
    if (s.inPowderSnow) seen.powder++;
    tk.view.reset(w); if (tk.onClimbable(s)) seen.climb++;
    if (prev.onGround && s.onGround && s.y - prev.y > 0.1) seen.stepUp++;
    if (s.keys.sneak && s.onGround && [[0.3, 0], [-0.3, 0], [0, 0.3], [0, -0.3]].some(([dx, dz]) => tk.canFallAtLeast(s, dx, dz, 0.6))) seen.sneakEdge++;
    if (s.pose === 'crouching') seen.crouching++;
    if (prev.vy < -0.1 && s.vy > 0.1) seen.bounce++;
    if (s.supporting && (s.supporting[0] !== Math.floor(s.x) || s.supporting[2] !== Math.floor(s.z))) seen.supportOff++;
    if (s.minorHorizontalCollision) seen.minorHit++;
}
for (const [label, version, dv] of [['1.21.1', '1.21.1', DV['1.21.1']], ['1.20.1 (old edge probe and step)', '1.20.1', DV['1.20.1']], ['1.21.5 features (step candidates, double sine, normalised input) on the 1.21.1 table', '1.21.1', DV['1.21.5']]]) {
    const trials = version === '1.20.1' ? 40 : 80, ticks = 120;
    t(`random differential, ${label}: ${trials} worlds x ${ticks} ticks, every field exact`, () => {
        const reg = require('prismarine-registry')(version);
        const r = rng(dv * 7 + trials);
        for (let k = 0; k < trials; k++) {
            const w = randomWorld(version, r), tk = new Tick(dv, new Map());
            const a = randomState(r), b = clone(a);
            for (let i = 0; i < ticks; i++) {
                if (i % 8 === 0) for (const key of KEYS) a.keys[key] = r() < PROB[key];
                if (r() < 0.05) a.usingItem = !a.usingItem;
                if (r() < 0.1) { a.yaw = Math.fround(a.yaw + (r() - 0.5) * 90); a.pitch = Math.fround(Math.max(-90, Math.min(90, a.pitch + (r() - 0.5) * 30))); }
                b.keys = { ...a.keys }; b.usingItem = a.usingItem; b.yaw = a.yaw; b.pitch = a.pitch;
                const prev = { x: a.x, y: a.y, z: a.z, vy: a.vy, onGround: a.onGround };
                tk.step(a, w); RC.step(tk.feat, reg, b, w);
                const d = diff(a, b);
                assert.strictEqual(d, null, `${label} world ${k} tick ${i}: ${d}`);
                cover(tk, w, prev, a);
                diffTicks++;
            }
        }
    });
}

t('the random runs reached every special case (ticks per case)', () => {
    console.log(`      ${JSON.stringify(seen)}`);
    for (const [k, v] of Object.entries(seen)) assert.ok(v >= 20, `${k}: only ${v} ticks`);
});

// ---- the switch and the trap fallback
t('Physics(registry): CORE_RUST_PHYSICS=1 steps in Rust, =0 in JS, a failing Rust call falls back to JS and is counted', () => {
    const save = { ...process.env };
    const w = world('1.21.1').floor(0);
    const go = () => { const ph = Physics(w.registry), s = fresh({ x: 0.5, y: 1, z: 0.5, onGround: true, keys: { ...fresh().keys, forward: true } }); for (let i = 0; i < 20; i++) ph.step(s, w); return s; };
    process.env.CORE_RUST_PHYSICS = '0'; let s0 = RC.stats.steps; const js = go(); assert.strictEqual(RC.stats.steps, s0);
    process.env.CORE_RUST_PHYSICS = '1'; s0 = RC.stats.steps; const rs = go(); assert.strictEqual(RC.stats.steps, s0 + 20);
    assert.strictEqual(diff(js, rs), null);
    // a world whose blocks carry no state id makes the Rust tick throw: that tick runs in JS
    const bad = { getBlock: (p) => { const b = w.getBlock(p); return { ...b, stateId: undefined, getProperties: () => b.getProperties(), shapes: b.shapes, name: b.name }; } };
    const f0 = RC.stats.fallbacks, ph = Physics(w.registry), s = fresh({ x: 0.5, y: 1, z: 0.5, onGround: true });
    ph.step(s, bad);
    assert.strictEqual(RC.stats.fallbacks, f0 + 1); assert.strictEqual(s.y, 1);
    // and the module still works afterwards (no state left behind by the unwound call)
    const again = go(); assert.strictEqual(diff(js, again), null);
    // a bot's physics reads its chunk store (core.worldOf: fastblock's state ids), not the world argument; a version string builds its table too
    const bot = { version: '1.21.1', world: { getColumnAt: ({ x: cx, z: cz }) => ({ getBlockStateId: ({ x, y, z }) => w.getBlock({ x: (cx & ~15) + x, y, z: (cz & ~15) + z }).stateId }) } };
    const s0b = RC.stats.steps, viaBot = Physics(w.registry, { bot }), sb = fresh({ x: 0.5, y: 1, z: 0.5, onGround: true, keys: { ...fresh().keys, forward: true } });
    for (let i = 0; i < 20; i++) viaBot.step(sb, { getBlock: () => { throw new Error('the world argument is not read'); } });
    assert.strictEqual(RC.stats.steps, s0b + 20); assert.strictEqual(diff(js, sb), null);
    const f1 = RC.stats.fallbacks, byName = Physics('1.21.1'), sn = fresh({ x: 0.5, y: 1, z: 0.5, onGround: true, keys: { ...fresh().keys, forward: true } });
    for (let i = 0; i < 20; i++) byName.step(sn, w);
    assert.strictEqual(RC.stats.fallbacks, f1, RC.stats.lastError); assert.strictEqual(diff(js, sn), null);
    process.env = save;
});

// ---- time per tick
t('time per tick: JS vs Rust on the same world (shared Blocks per state, as fastblock.js serves the bot; Rust reads state ids directly)', () => {
    const reg = require('prismarine-registry')('1.21.1');
    const r = rng(42), base = randomWorld('1.21.1', r);
    const Block = require('prismarine-block')(reg), sid = new Map(), blocks = new Map();
    const sidAt = (x, y, z) => { const k = ((x + 512) * 1024 + (y + 512)) * 1024 + (z + 512); let v = sid.get(k); if (v === undefined) { v = base.getBlock({ x, y, z }).stateId; sid.set(k, v); } return v; };
    const fast = { getBlock(p) { const s = sidAt(Math.floor(p.x), Math.floor(p.y), Math.floor(p.z)); let b = blocks.get(s); if (!b) { b = Block.fromStateId(s, 0); blocks.set(s, b); } return b; } };
    const wid = core.world(sidAt), feat = featuresOf(DV['1.21.1']);
    const N = 20000;
    const run = (stepFn) => {
        const s = fresh({ x: 0.5, y: 1, z: 0.5, onGround: true, yaw: 37 });
        const t0 = process.hrtime.bigint();
        for (let i = 0; i < N; i++) {
            if (i % 40 === 0) { s.keys = { forward: true, back: false, left: (i / 40) % 3 === 0, right: false, jump: (i / 40) % 2 === 0, sprint: (i / 40) % 4 === 0, sneak: (i / 40) % 5 === 0 }; s.yaw = (s.yaw + 77) % 360; }
            if (Math.abs(s.x) > 5 || Math.abs(s.z) > 5 || s.y < -2 || s.y > 9) Object.assign(s, { x: 0.5, y: 1, z: 0.5, vx: 0, vy: 0, vz: 0 });
            stepFn(s);
        }
        return Number(process.hrtime.bigint() - t0) / 1000 / N;
    };
    const tk = new Tick(DV['1.21.1'], new Map());
    run((s) => tk.step(s, fast)); RC.step(feat, reg, fresh(), fast, wid);               // warm-up
    const js = run((s) => tk.step(s, fast)), rs = run((s) => RC.step(feat, reg, s, fast, wid));
    console.log(`      JS ${js.toFixed(2)} us/tick, Rust ${rs.toFixed(2)} us/tick (x${(js / rs).toFixed(2)}), ${N} ticks each`);
    core.dropWorld(wid);
});

console.log(`core physics: ${n} passed (${goldenTicks} golden ticks, ${diffTicks} random ticks compared exactly)`);
