'use strict';
// L3 parity fixtures of rust/aipbot/src/act (TASK-20261201-087, docs/proposed/bot-rust/act.md): the JS originals on generated cases the corpus does not
// reach, written as JSON lines (record.js's encoding: -0 and non-finite numbers tagged) that rust/aipbot/tests/act_l3.rs replays.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w -e CORE_RUST=0 node:20-slim node scripts/bot/act_fixtures.js [--cases N]
//
// act_fallguard.jsonl.gz  src/build/fallguard.js: `held` on random worlds and positions, and the installed guard's edit of one physics step (from, to,
//                         velocity, flags, game mode, open drop columns)
// act_body.jsonl.gz       src/skills/body.js: random frame sequences (keys, look, hotbar, Q, F, attack, use, blind cells) on a mock mineflayer bot whose
//                         helpers are mineflayer 4.39's (setControlState, look, setQuickBarSlot, swingArm, attack, useOn, activateItem, deactivateItem)
//                         and whose dig time is src/native/dig.js; every packet serialized by minecraft-protocol 1.21.1 (bytes after the packet id)
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { Vec3 } = require('vec3');
const { enc } = require('./corpus/record');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const CASES = Number(arg('--cases', 150));
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const ROOT = path.resolve(__dirname, '..', '..');
const VERSION = '1.21.1';

const registry = require('prismarine-registry')(VERSION);
const Block = require('prismarine-block')(registry);
const conv = require('mineflayer/lib/conversions');
const mc = require('minecraft-protocol');
const serializer = mc.createSerializer({ state: 'play', isServer: false, version: VERSION });
const FG = require(path.join(ROOT, 'src/build/fallguard.js'));
const { Body } = require(path.join(ROOT, 'src/skills/body.js'));
const nativeDig = require(path.join(ROOT, 'src/native/dig.js'));

let seed = 0x5eed1234;
function rnd() { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }
const pick = (a) => a[Math.floor(rnd() * a.length)];
const ri = (lo, hi) => lo + Math.floor(rnd() * (hi - lo + 1));

function state(name, props) { return Block.fromProperties(name, props || {}, 0).stateId; }
const PALETTE = [
    ['air'], ['air'], ['air'], ['stone'], ['stone'], ['dirt'], ['oak_slab', { type: 'bottom' }], ['oak_slab', { type: 'top' }], ['water', { level: 0 }], ['lava', { level: 0 }],
    ['ladder', { facing: 'north' }], ['vine'], ['scaffolding'], ['magma_block'], ['cactus'], ['oak_fence'], ['white_carpet'], ['oak_trapdoor', { open: true, facing: 'east', half: 'bottom' }],
    ['oak_trapdoor', { open: false, half: 'bottom' }], ['snow', { layers: 3 }], ['powder_snow'], ['bubble_column'], ['campfire'], ['dirt_path'], ['glass'], ['oak_stairs', { facing: 'west', half: 'bottom' }],
    ['lever', { face: 'wall', facing: 'north' }], ['stone_button', { face: 'floor' }], ['torch'], ['oak_fence_gate', { open: true }], ['cobweb'], ['short_grass'], ['chest'], ['crafting_table'], ['oak_door'],
    ['bedrock'], ['obsidian'], ['sand'], ['oak_leaves'],
].map(([n, p]) => state(n, p));

/** A random world: cells in [x0, x1] x [y0, y1] x [z0, z1] (outside: air), some columns not loaded. */
function world(box) {
    const cells = new Map(), unloaded = new Set();
    for (let x = box[0]; x <= box[3]; x++) for (let y = box[1]; y <= box[4]; y++) for (let z = box[2]; z <= box[5]; z++) {
        const lowFloor = y <= box[1] + 1 && rnd() < 0.6;
        cells.set(`${x},${y},${z}`, lowFloor ? pick([PALETTE[3], PALETTE[4], PALETTE[5]]) : pick(PALETTE));
    }
    if (rnd() < 0.3) unloaded.add(`${ri(box[0], box[3])},${ri(box[2], box[5])}`);
    const sid = (x, y, z) => (unloaded.has(`${x},${z}`) ? null : (cells.get(`${x},${y},${z}`) ?? 0));
    const getBlock = (p) => { const x = Math.floor(p.x), y = Math.floor(p.y), z = Math.floor(p.z), s = sid(x, y, z); if (s === null) return null; const b = Block.fromStateId(s, 0); b.position = new Vec3(x, y, z); return b; };
    return { cells, unloaded, sid, getBlock, set: (x, y, z, s) => cells.set(`${x},${y},${z}`, s), dump: () => ({ cells: [...cells].filter(([, s]) => s !== 0).map(([k, s]) => [...k.split(',').map(Number), s]), unloaded: [...unloaded].map((k) => k.split(',').map(Number)) }) };
}

function gz(name, lines) {
    fs.mkdirSync(OUT, { recursive: true });
    const buf = zlib.gzipSync(Buffer.from(lines.join('\n') + '\n'), { level: 9, mtime: 0 });
    fs.writeFileSync(path.join(OUT, name), buf);
    console.log(`${name}: ${lines.length} lines, ${buf.length} bytes`);
}

// ---- the fall guard
function fallguardCases() {
    const lines = [];
    for (let c = 0; c < CASES; c++) {
        const box = [-3, 60, -3, 3, 68, 3], w = world(box);
        const held = [];
        for (let i = 0; i < 12; i++) {
            const x = -2 + rnd() * 4, y = ri(61, 67) + pick([0, 0, 0.5, 0.125, 0.0625, 0.9375, rnd()]), z = -2 + rnd() * 4, d = pick([3, 3, 0, 1, 2, 5]);
            held.push([x, y, z, d, FG.held(w, x, y, z, d)]);
        }
        const steps = [];
        for (let i = 0; i < 6; i++) {
            const from = [-1.5 + rnd() * 3, ri(61, 66) + pick([0, 0, 0.5, rnd()]), -1.5 + rnd() * 3];
            const to = rnd() < 0.15 ? [from[0], from[1] - rnd() * 0.5, from[2]] : [from[0] + (rnd() - 0.5) * 0.8, from[1] + pick([0, 0, -0.08, 0.42]), from[2] + (rnd() - 0.5) * 0.8];
            const vel = [(rnd() - 0.5) * 0.3, -0.0784000015258789, (rnd() - 0.5) * 0.3];
            const flags = { isInWater: rnd() < 0.1, isInLava: rnd() < 0.05, elytraFlying: rnd() < 0.03 };
            const mode = pick(['survival', 'survival', 'survival', 'creative', 'spectator', 'adventure']);
            const on = rnd() < 0.95;
            const allow = rnd() < 0.3 ? [...Array(ri(1, 3))].map(() => [ri(-2, 2), ri(-2, 2), pick([3, 5, 10, undefined])]) : null;
            const bot = { game: { gameMode: mode }, physics: { simulatePlayer: (st) => { st.pos.x = to[0]; st.pos.y = to[1]; st.pos.z = to[2]; st.vel.x = vel[0]; st.vel.y = vel[1]; st.vel.z = vel[2]; Object.assign(st, flags); return st; } } };
            const g = FG.install(bot);
            g.on = on;
            if (allow) { const m = new Map(); for (const [x, z, d] of allow) { const k = `${x},${z}`; m.set(k, Math.max(m.get(k) || 0, d ?? g.maxFall)); } g.allow = m; }
            const st = { pos: new Vec3(...from), vel: new Vec3(0, 0, 0), isInWater: false, isInLava: false, elytraFlying: false };
            bot.physics.simulatePlayer(st, w);
            steps.push({ from, to, vel, flags, mode, on, allow: g.allow ? [...g.allow.entries()] : null, pos: [st.pos.x, st.pos.y, st.pos.z], outVel: [st.vel.x, st.vel.y, st.vel.z], stops: g.stops });
        }
        lines.push(enc({ box, world: w.dump(), held, steps }));
    }
    gz('act_fallguard.jsonl.gz', lines);
}

// ---- the body
const ITEMS = [null, ['stone', 0], ['diamond_pickaxe', 0], ['diamond_pickaxe', 5], ['iron_shovel', 2], ['bread', 0], ['stick', 0], ['water_bucket', 0], ['oak_planks', 0], ['bow', 0]];
const ENTITY_NAMES = ['zombie', 'cow', 'item', 'player', 'arrow', 'skeleton'];

function mockBot(w, hb) {
    const out = [];
    const write = (name, params) => { const b = serializer.createPacketBuffer({ name, params }); out.push([name, b]); };
    const ctl = { forward: false, back: false, left: false, right: false, jump: false, sprint: false, sneak: false };
    const bot = {
        registry, _client: { write }, quickBarSlot: 0, usingHeldItem: false,
        game: { gameMode: rnd() < 0.1 ? 'creative' : 'survival' },
        entity: { id: 7, position: new Vec3(0.5 + (rnd() - 0.5) * 0.6, 64, 0.5 + (rnd() - 0.5) * 0.6), yaw: rnd() * 6.28 - 3.14, pitch: (rnd() - 0.5) * 3, onGround: rnd() < 0.85, effects: {}, attributes: {} },
        entities: {},
        inventory: { hotbarStart: 36, slots: [], updateSlot(i, it) { this.slots[i] = it; } },
    };
    bot.entities[7] = bot.entity;
    for (let i = 0; i < ri(0, 3); i++) {
        const id = ri(20, 40), name = pick(ENTITY_NAMES), d = registry.entitiesByName[name];
        bot.entities[id] = { id, name, position: new Vec3(bot.entity.position.x + (rnd() - 0.5) * 6, 64 + (rnd() < 0.5 ? 0 : rnd()), bot.entity.position.z + (rnd() - 0.5) * 6), width: d ? d.width : 0, height: d ? d.height : 0 };
    }
    for (let i = 0; i < 9; i++) {
        const it = hb[i];
        if (it) bot.inventory.slots[36 + i] = { name: it[0], type: registry.itemsByName[it[0]].id, count: 3, enchants: it[1] ? [{ name: 'efficiency', lvl: it[1] }] : [] };
    }
    Object.defineProperty(bot, 'heldItem', { get: () => bot.inventory.slots[36 + bot.quickBarSlot] });
    // mineflayer 4.39's helpers (physics.js, simple_inventory.js, entities.js, inventory.js)
    bot.getControlState = (k) => ctl[k];
    bot.setControlState = (k, v) => {
        if (ctl[k] === v) return;
        ctl[k] = v;
        if (k === 'sprint') write('entity_action', { entityId: bot.entity.id, actionId: v ? 3 : 4, jumpBoost: 0 });
        else if (k === 'sneak') write('entity_action', { entityId: bot.entity.id, actionId: v ? 0 : 1, jumpBoost: 0 });
    };
    bot.setQuickBarSlot = (s) => { if (bot.quickBarSlot === s) return; bot.quickBarSlot = s; write('held_item_slot', { slotId: s }); };
    bot.look = async (yaw, pitch, force) => {
        const sensitivity = conv.fromNotchianPitch(0.15);
        const yawChange = Math.round((yaw - bot.entity.yaw) / sensitivity) * sensitivity;
        const pitchChange = Math.round((pitch - bot.entity.pitch) / sensitivity) * sensitivity;
        if (yawChange === 0 && pitchChange === 0) return;
        bot.entity.yaw += yawChange; bot.entity.pitch += pitchChange;
        void force;
    };
    bot.swingArm = () => write('arm_animation', { hand: 0 });
    const useEntity = (target, leftClick) => write('use_entity', { target: target.id, mouse: leftClick, sneaking: ctl.sneak, location: new Vec3(0, 0, 0) });
    bot.attack = (e) => { useEntity(e, 1); bot.swingArm(); };
    bot.useOn = (e) => useEntity(e, 0);
    let sequence = 0;
    bot.activateItem = () => { bot.usingHeldItem = true; sequence++; write('use_item', { hand: 0, sequence, rotation: { x: conv.toNotchianYaw(bot.entity.yaw), y: conv.toNotchianPitch(bot.entity.pitch) } }); };
    bot.deactivateItem = () => { write('block_dig', { status: 5, location: new Vec3(0, 0, 0), face: 0, sequence: 0 }); bot.usingHeldItem = false; };
    bot.blockAt = (p) => w.getBlock(p);
    bot.digTime = nativeDig.botDigTime(bot);
    return { bot, out };
}

function randomFrame(bot) {
    const f = {};
    for (const k of ['forward', 'back', 'left', 'right', 'jump', 'sprint', 'sneak']) if (rnd() < 0.15) f[k] = true;
    if (rnd() < 0.5) f.attack = true;
    if (rnd() < 0.3) f.use = true;
    if (rnd() < 0.4) f.yaw = bot.entity.yaw + (rnd() - 0.5) * pick([0.01, 0.5, 3]);
    if (rnd() < 0.4) f.pitch = pick([bot.entity.pitch + (rnd() - 0.5) * 0.5, -1.2, 1.2, 2, -0.3]);
    if (rnd() < 0.1) f.hotbar = ri(0, 8);
    if (rnd() < 0.05) f.drop = pick(['one', 'stack']);
    if (rnd() < 0.04) f.swap = true;
    if (rnd() < 0.15) f.cell = { x: ri(-2, 2), y: ri(62, 66), z: ri(-2, 2), ...(rnd() < 0.8 ? { face: ri(0, 5) } : {}), ...(rnd() < 0.3 ? { cursor: { x: rnd(), y: rnd(), z: rnd() } } : {}) };
    return f;
}

function bodyCases() {
    const lines = [];
    for (let c = 0; c < CASES; c++) {
        const box = [-4, 60, -4, 4, 68, 4], w = world(box);
        // the bot stands in a cleared column
        for (let y = 64; y <= 66; y++) w.set(0, y, 0, 0);
        const world0 = w.dump();
        const hb = [...Array(9)].map(() => pick(ITEMS));
        const { bot, out } = mockBot(w, hb);
        const start = { pos: bot.entity.position.toArray(), yaw: bot.entity.yaw, pitch: bot.entity.pitch, onGround: bot.entity.onGround, mode: bot.game.gameMode,
            entities: Object.values(bot.entities).filter((e) => e !== bot.entity).map((e) => [e.id, e.name, e.position.toArray(), e.width, e.height]) };
        const body = new Body(bot);
        const steps = [];
        const n = ri(5, 30);
        for (let i = 0; i < n; i++) {
            const frame = rnd() < 0.05 ? null : randomFrame(bot);
            const held = bot.heldItem ? [bot.heldItem.name, (bot.heldItem.enchants[0] || {}).lvl || 0] : null;
            out.length = 0;
            let err = null;
            try { if (frame) body.apply(frame); else body.release(); } catch (e) { err = String(e.message); }
            const step = { frame, rel: !frame, held, packets: out.map(([nm, b]) => [nm, b.subarray(1)]), err, after: { yaw: bot.entity.yaw, pitch: bot.entity.pitch, slot: bot.quickBarSlot } };
            // the server between frames: sometimes it clears the block being dug, or another cell
            if (rnd() < 0.2) { const t = body.dig ? body.dig.pos : new Vec3(ri(-2, 2), ri(62, 66), ri(-2, 2)); w.set(t.x, t.y, t.z, 0); step.clear = [t.x, t.y, t.z]; }
            steps.push(step);
        }
        lines.push(enc({ box, world: world0, hotbar: hb, start, steps }));
    }
    gz('act_body.jsonl.gz', lines);
}

fallguardCases();
bodyCases();
