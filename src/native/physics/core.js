'use strict';
// The native physics in Rust (TASK-20261201-086, docs/proposed/CORE-RUST-v1.md; rust/aipcore/src/physics.rs): the table contributor that turns blocks.js'
// `describe` into the PH_* bits and the two number columns, the f64 layout of the state (State::read / State::write), and one tick through the wasm.
// player.js stays the reference and the fallback; index.js chooses (CORE_RUST_PHYSICS).
const core = require('../../core');
const T = require('../../core/table');
const { BIT, N } = require('../../core/flags');
const { describe } = require('./blocks');

const KIND = { slime: 1, honey: 2, cobweb: 3, berryBush: 4, powderSnow: 5, scaffolding: 6, bubble: 7, bed: 8, ladder: 9, trapdoor: 10 };
const FACING = { north: 1, south: 2, west: 3, east: 4, up: 5, down: 6 };
const bool = (v) => v === true || v === 'true';

/** Thousandths of a factor (n / 1000 in Rust is the same double as the literal here). */
function milli(v) {
    const m = Math.round(v * 1000);
    if (m / 1000 !== v || m < 0 || m > 1023) throw new Error(`physics core: factor ${v} has no exact thousandths form`);
    return m;
}

/** Contributor (src/core/table.js): the facts of describe(block) per state. */
function contribute(b, set, num) {
    const d = describe(b);
    if (d.climbable) set(BIT.PH_CLIMBABLE);
    if (d.fenceLike) set(BIT.PH_FENCE_LIKE);
    if (d.blocksMotion) set(BIT.PH_BLOCKS_MOTION);
    if (/ice$/.test(d.name)) set(BIT.PH_ICE);
    if (d.fluid) { set(BIT.PH_FLUID); if (d.fluid.type === 'lava') set(BIT.PH_LAVA); if (d.fluid.falling) set(BIT.PH_FALLING); }
    if (d.name === 'water' || d.name === 'bubble_column') set(BIT.PH_SPEED_WATER);
    num(N.PHYS0, milli(d.friction) + milli(d.speedFactor) * 1024 + milli(d.jumpFactor) * 1048576);
    let kind = 0;
    for (const k of Object.keys(KIND)) if (d[k]) { kind = KIND[k]; break; }
    const facing = d.props.facing === undefined ? 0 : (FACING[d.props.facing] || 7);
    num(N.PHYS1, kind + (d.fluid ? d.fluid.amount : 0) * 16 + (d.bubble && d.bubble.down ? 256 : 0) + (bool(d.props.open) ? 512 : 0) + facing * 1024
        + (bool(d.props.bottom) ? 8192 : 0) + (Number(d.props.distance ?? 0) !== 0 ? 16384 : 0));
}
T.contribute(contribute);

const FEAT = ['edgeProbeBelowFeet', 'jumpKeepsUpwardSpeed', 'stepCandidates', 'mthDouble', 'normalisedInput'];
const featBits = (feat) => FEAT.reduce((a, k, i) => a | (feat[k] ? 1 << i : 0), 0);
const POSE = { standing: 0, crouching: 1, swimming: 2 }, POSES = ['standing', 'crouching', 'swimming'];
const EYE = { water: 1, lava: 2 }, EYES = [null, 'water', 'lava'];
const KEYS = ['forward', 'back', 'left', 'right', 'jump', 'sprint', 'sneak'];
const ATTR = ['movementSpeed', 'jumpStrength', 'gravity', 'stepHeight', 'sneakingSpeed', 'waterMovementEfficiency', 'movementEfficiency'];
const EFF = ['jumpBoost', 'slowFalling', 'levitation', 'dolphinsGrace'];
const SPRINT_IDS = new Set(['662a6b8d-da3e-4c1c-8813-96ea6097278d', 'minecraft:sprinting', 'sprinting']);
const SLOTS = 63;
const b = (v) => (v ? 1 : 0);

/** The server's speed modifiers the tick applies (its own sprint modifier is the client's `sprinting`). */
const modsOf = (s) => (s.speedModifiers || []).filter((m) => !SPRINT_IDS.has(String(m.id ?? m.uuid ?? '')));

/** Write the state into `a` (State::read's layout, SLOTS + 2 per modifier). */
function packInto(a, s, mods) {
    a[0] = s.x; a[1] = s.y; a[2] = s.z; a[3] = s.vx; a[4] = s.vy; a[5] = s.vz; a[6] = s.yaw; a[7] = s.pitch;
    a[8] = b(s.onGround); a[9] = b(s.horizontalCollision); a[10] = b(s.minorHorizontalCollision); a[11] = b(s.verticalCollision);
    a[12] = s.fallDistance; a[13] = POSE[s.pose] ?? 0; a[14] = b(s.sprinting); a[15] = b(s.swimming); a[16] = b(s.wasTouchingWater);
    a[17] = EYE[s.eyeFluid] || 0; a[18] = b(s.wasEyeInWater); a[19] = s.fluidHeight ? s.fluidHeight.water : 0; a[20] = s.fluidHeight ? s.fluidHeight.lava : 0;
    a[21] = s.noJumpDelay;
    const st = s.stuck, sp = s.supporting;
    a[22] = b(st); a[23] = st ? st[0] : 0; a[24] = st ? st[1] : 0; a[25] = st ? st[2] : 0;
    a[26] = b(sp); a[27] = sp ? sp[0] : 0; a[28] = sp ? sp[1] : 0; a[29] = sp ? sp[2] : 0;
    a[30] = b(s.onGroundNoBlocks); a[31] = b(s.firstTick); a[32] = b(s.inPowderSnow);
    for (let i = 0; i < 7; i++) a[33 + i] = b(s.keys[KEYS[i]]);
    a[40] = b(s.usingItem); a[41] = s.food;
    for (let i = 0; i < 7; i++) a[42 + i] = s.attr[ATTR[i]];
    for (let i = 0; i < 4; i++) a[49 + i] = s.effects[EFF[i]];
    a[53] = b(s.walksOnPowderSnow); a[54] = b(s.ultraWarm); a[55] = s.minY;
    const im = s.imp;
    a[56] = b(im); a[57] = im ? im.zza || 0 : 0; a[58] = im ? im.xxa || 0 : 0; a[59] = b(im && im.sprinting); a[60] = b(im && im.sneak); a[61] = b(im && im.jumping);
    a[62] = mods.length;
    for (let i = 0; i < mods.length; i++) { a[SLOTS + 2 * i] = mods[i].amount; a[SLOTS + 2 * i + 1] = typeof mods[i].operation === 'number' ? mods[i].operation : -1; }
    return a;
}
/** The state as a new Float64Array (tests). */
function pack(s) { const mods = modsOf(s); return packInto(new Float64Array(SLOTS + 2 * mods.length), s, mods); }

/** The fields a tick writes, from State::write's layout into `s`. */
function unpack(o, s) {
    s.x = o[0]; s.y = o[1]; s.z = o[2]; s.vx = o[3]; s.vy = o[4]; s.vz = o[5];
    s.onGround = !!o[8]; s.horizontalCollision = !!o[9]; s.minorHorizontalCollision = !!o[10]; s.verticalCollision = !!o[11];
    s.fallDistance = o[12]; s.pose = POSES[o[13]]; s.sprinting = !!o[14]; s.swimming = !!o[15]; s.wasTouchingWater = !!o[16]; s.eyeFluid = EYES[o[17]];
    s.wasEyeInWater = !!o[18]; s.fluidHeight = { water: o[19], lava: o[20] }; s.noJumpDelay = o[21];
    s.stuck = o[22] ? [o[23], o[24], o[25]] : null; s.supporting = o[26] ? [o[27], o[28], o[29]] : null;
    s.onGroundNoBlocks = !!o[30]; s.firstTick = !!o[31]; s.inPowderSnow = !!o[32];
    if (s.imp) s.keys = { ...s.keys, sneak: !!o[39], jump: !!o[37] };
    return s;
}

// a world id over whatever prismarine world the current tick got (the bot's own chunk store is faster: core.worldOf(bot))
let cur = null;
const V = new (require('vec3').Vec3)(0, 0, 0);
let anyWorld = 0;
function worldFor(world) {
    cur = world;
    if (!anyWorld) {
        anyWorld = core.world((x, y, z) => {
            V.x = x; V.y = y; V.z = z;
            const bl = cur.getBlock(V);
            if (!bl) return null;
            if (bl.stateId === undefined) throw new Error('physics core: a block without a state id');
            return bl.stateId;
        });
    }
    return anyWorld;
}

const stats = { steps: 0, fallbacks: 0, lastError: null };
const featCache = new WeakMap();
// one input buffer in wasm memory for every tick (grown when a state carries more modifiers); its view is rebuilt when the memory grows
const inp = { p: 0, cap: 0, view: null };
function input(w, len) {
    if (len > inp.cap) { if (inp.p) w.dealloc(inp.p, inp.cap * 8); inp.cap = Math.max(len, 2 * SLOTS); inp.p = w.alloc(inp.cap * 8); inp.view = null; }
    if (!inp.view || inp.view.buffer !== w.memory.buffer) inp.view = new Float64Array(w.memory.buffer, inp.p, inp.cap);
    return inp.view;
}

/**
 * One tick of `s` (player.js state, mutated and returned) in Rust: `feat` the feature set (versions.js), `registry` the table's registry, `world` a prismarine
 * world (getBlock), or `wid` a core world id. Throws on a trap or a bad input; the caller falls back to player.js.
 */
function step(feat, registry, s, world, wid) {
    const w = core.wasm();
    if (!w) throw new Error('physics core: wasm not loaded');
    const h = T.handle(registry);
    let fb = featCache.get(feat);
    if (fb === undefined) { fb = featBits(feat); featCache.set(feat, fb); }
    const mods = modsOf(s), n = SLOTS + 2 * mods.length;
    packInto(input(w, n), s, mods);
    try { core.call('physics_step', h, wid || worldFor(world), fb, inp.p, n); } finally { cur = null; }
    stats.steps++;
    return unpack(new Float64Array(w.memory.buffer, w.out_ptr(), w.out_len()), s);
}

module.exports = { contribute, pack, unpack, step, featBits, stats, SLOTS };
