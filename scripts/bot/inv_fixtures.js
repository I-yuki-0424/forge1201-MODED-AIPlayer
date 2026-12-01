#!/usr/bin/env node
// L3 fixtures of client::inv (docs/proposed/bot-rust/inv.md, TASK-20261201-087): the JS that runs on Fabric 1.21.1 today is the oracle.
//   facts  every 1.21.1 item name (+ edge names): menu.js factsOf bits (fuel, smeltable, shulker box, bucket, equipment part)
//   menu   random menus of every modelled layout with random stacks (real names, components as strings) and click sequences through the JS
//          Menu (clickJs, the JS rules): slots, carried, off hand, drag state, drops and windows.js's changed slots after every click
//   op     a fake bot with mineflayer 4.39's real inventory and simple_inventory plugins, the native client installed over them
//          (src/native/inventory/mineflayer.js), its state set by real 1.21.1 packets (bytes from minecraft-protocol's serializer, parsed back by its
//          deserializer and emitted as the client would); then one strategy (transfer, putAway, moveSlotItem, withdraw, deposit, equip, unequip,
//          toss, tossStack, setQuickBarSlot, clickWindow) runs and the packets it wrote (bytes), its error and the state after it are recorded
//
//   docker run --rm --network none -v "$PWD":/w -v /home/coder/projects/forge1201-MODED-AIPlayer/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/inv_fixtures.js [out.jsonl.gz] [seed]
'use strict';
const zlib = require('zlib');
const fs = require('fs');
const path = require('path');
const { EventEmitter } = require('events');
const mc = require('minecraft-protocol');
const VERSION = '1.21.1';
const reg = require('prismarine-registry')(VERSION);
const N = require('../../src/native/inventory');
const M = require('../../src/native/inventory/menu');

const out = process.argv[2] || path.join(__dirname, '../../rust/aipbot/tests/fixtures/inv-1.21.1.jsonl.gz');
let seed = Number(process.argv[3] || 20261201) >>> 0;
const rnd = () => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const pick = (a) => a[ri(a.length)];
const lines = [];
const put = (o) => lines.push(JSON.stringify(o));

// ---- facts ------------------------------------------------------------------------------------------------------------------------------
{
    const names = Object.values(reg.items).map((i) => i.name);
    names.push('unknown', '', '_log', 'copper_door', 'copper_trapdoor', 'exposed_copper_door', 'iron_trapdoor', 'mud_brick_slab', 'x_stone_wall', 'stone_y_slab',
        'bamboo_mosaic_slab', 'wooden_thing', 'chainmail_x', 'golden_horse_armor', 'iron_horse_armor', 'x_head', 'shulker_box', 'a_shulker_box', 'shulker_boxx');
    const f = (n) => {
        const fuel = M.isFuel(n), smelt = M.SMELTABLE.test(n);
        const equip = { mainhand: 0, head: 1, chest: 2, legs: 3, feet: 4, offhand: 5 }[M.equipmentOf(n)];
        return (fuel ? 1 : 0) | (smelt ? 2 : 0) | (M.isShulker(n) ? 4 : 0) | (n === 'bucket' ? 8 : 0) | (equip << 4);
    };
    put({ e: 'facts', rows: names.map((n) => [n, f(n)]) });
}

// ---- menu -------------------------------------------------------------------------------------------------------------------------------
const items = N.itemsOf(reg);
const NAMES = ['dirt', 'dirt', 'stone', 'cobblestone', 'sand', 'coal', 'oak_planks', 'bucket', 'lava_bucket', 'iron_boots', 'iron_helmet', 'diamond_chestplate',
    'iron_leggings', 'elytra', 'shield', 'carved_pumpkin', 'white_shulker_box', 'oak_log', 'diamond_sword', 'ender_pearl', 'egg', 'beef', 'iron_ore', 'raw_iron',
    'stick', 'oak_door', 'iron_door', 'stone_slab', 'oak_slab', 'torch'];
const COMPS = ['', '', '', '[{"a":1}]', '[{"b":2}]'];
function stack() {
    const s = items.stack(pick(NAMES), 1, pick(COMPS)), max = items.maxStack(s), r = rnd();
    s.count = r < 0.08 ? 1 + ri(99) : r < 0.5 ? 1 + ri(max) : r < 0.7 ? max : 1 + ri(Math.min(max, 5));
    return s;
}
const enc = (s) => (s ? [s.name, s.count, s.comp || ''] : null);
const TYPES = ['inventory', 'crafting', 'furnace', 'smoker', 'blast_furnace', 'shulker_box', 'hopper', 'generic_3x3', 'dispenser', 'crafter_3x3',
    'generic_9x1', 'generic_9x2', 'generic_9x3', 'generic_9x4', 'generic_9x5', 'generic_9x6'];
function clickOf(m) {
    const size = m.size, slot = () => (rnd() < 0.05 ? -999 : rnd() < 0.02 ? size + ri(3) : rnd() < 0.02 ? -1 : ri(size));
    const r = rnd();
    if (r < 0.34) return [[slot(), ri(2), 0]];
    if (r < 0.52) return [[slot(), ri(2), 1]];
    if (r < 0.64) return [[slot(), pick([0, 1, 2, 3, 4, 5, 6, 7, 8, 40, 40, 9]), 2]];
    if (r < 0.68) return [[slot(), ri(3), 3]];
    if (r < 0.76) return [[slot(), ri(2), 4]];
    if (r < 0.84) return [[slot(), ri(2), 6]];
    const type = pick([0, 0, 1, 1, 2]), o = [[-999, type << 2, 5]];
    for (let k = ri(6); k >= 0; k--) o.push([slot(), type << 2 | 1, 5]);
    if (rnd() < 0.9) o.push([-999, type << 2 | 2, 5]);
    return o;
}
for (let n = 0; n < 1500; n++) {
    const type = pick(TYPES), m = new M.Menu(type, items, [], { rust: false }), fill = rnd();
    for (let i = 0; i < m.size; i++) m.slots[i] = rnd() < fill ? stack() : null;
    if (rnd() < 0.4) m.carried = stack();
    if (rnd() < 0.2) m.offhand = stack();
    const rec = { e: 'menu', type, slots: m.slots.map(enc), carried: enc(m.carried), offhand: enc(m.offhand), steps: [] };
    for (let k = 0; k < 12; k++) {
        for (const [s, b, md] of clickOf(m)) {
            const before = m.clone();
            m.clickJs(s, b, md);
            const changed = M.diff(before, m).slots;
            rec.steps.push({ c: [s, b, md], slots: m.slots.map(enc), carried: enc(m.carried), offhand: enc(m.offhand), qc: [m.qc.status, m.qc.type, ...m.qc.slots],
                drops: m.drops.splice(0).map(enc), changed });
        }
    }
    put(rec);
}

// ---- contents: contents.js planClicks / compare on random containers, signalOf, contentsForSignal ---------------------------------------
{
    const C = require('../../src/native/inventory/contents');
    const CT = ['generic_9x3', 'generic_9x1', 'generic_9x6', 'hopper', 'generic_3x3', 'shulker_box'];
    const GN = ['dirt', 'cobblestone', 'oak_log', 'torch', 'ender_pearl', 'bucket', 'white_shulker_box', 'iron_boots', 'coal'];
    for (let n = 0; n < 600; n++) {
        const type = pick(CT), m = new M.Menu(type, items, [], { rust: false }), cf = rnd(), pf = rnd();
        const mk = () => { const s = items.stack(pick(GN), 1, pick(['', '', '', '[{"a":1}]'])); s.count = 1 + ri(items.maxStack(s)); return s; };
        for (let i = 0; i < m.size; i++) m.slots[i] = (i < m.L.n ? rnd() < cf : rnd() < pf) ? mk() : null;
        if (rnd() < 0.15) m.carried = mk();
        const goal = [];
        for (let k = ri(6); k > 0; k--) goal.push({ slot: rnd() < 0.05 ? m.L.n + ri(3) : ri(m.L.n), item: pick(GN), count: 1 + ri(70), comp: rnd() < 0.15 ? '[{"a":1}]' : '' });
        const exact = rnd() < 0.5;
        const r = C.planClicks(m, goal, { exact });
        put({ e: 'contents', type, slots: m.slots.map(enc), carried: enc(m.carried), goal, exact, clicks: r.clicks, end: r.menu.slots.map(enc),
            endCarried: enc(r.menu.carried), missing: r.missing, noRoom: r.noRoom, compare: C.compare(r.menu, goal, { exact }) });
    }
    const sig = [];
    for (let n = 0; n < 400; n++) {
        const size = pick([1, 5, 9, 27, 54]), rows = [];
        for (let i = 0; i < size; i++) if (rnd() < 0.5) rows.push({ item: pick(GN), count: 1 + ri(64) });
        sig.push([rows.map((r) => [r.item, r.count]), size, C.signalOf(rows, size, (it) => items.maxStack({ name: it, count: 1 }))]);
    }
    const cfs = [];
    for (const size of [1, 5, 9, 27, 54]) for (const ms of [1, 16, 64]) for (let st = -1; st <= 16; st++) {
        let r;
        try { r = C.contentsForSignal({ size, item: 'dirt', maxStack: ms, strength: st }).map((c) => [c.slot, c.count]); } catch (e) { r = String(e.message); }
        cfs.push([size, ms, st, r]);
    }
    put({ e: 'signal', sig, cfs });
}

// ---- op: mineflayer's strategies on the native click, on a fake bot fed real packets -------------------------------------------------------
const serC = mc.createSerializer({ state: 'play', isServer: true, version: VERSION });
const desC = mc.createDeserializer({ state: 'play', isServer: false, version: VERSION, noErrorLogging: true });
const serS = mc.createSerializer({ state: 'play', isServer: false, version: VERSION });
const b64 = (b) => Buffer.from(b).toString('base64');
const bodyOf = (buf) => { let i = 0; while (buf[i] & 0x80) i++; return buf.subarray(i + 1); };
const OP_NAMES = ['dirt', 'dirt', 'cobblestone', 'cobblestone', 'oak_log', 'torch', 'coal', 'raw_iron', 'iron_pickaxe', 'diamond_sword', 'iron_helmet', 'iron_boots',
    'shield', 'bucket', 'ender_pearl', 'white_shulker_box', 'stick', 'egg', 'golden_apple'];
const COMP = [[], [], [], [{ type: 'repair_cost', data: 3 }], [{ type: 'damage', data: 7 }]];
function notch(r) {
    if (!r) return { itemCount: 0 };
    const [name, count, comps] = r, it = reg.itemsByName[name];
    return { itemCount: count, itemId: it.id, addedComponentCount: comps.length, removedComponentCount: 0, components: comps, removeComponents: [] };
}
function randStack(full) {
    const name = pick(OP_NAMES), max = reg.itemsByName[name].stackSize;
    return [name, full ? max : 1 + ri(max), max > 1 ? pick(COMP) : pick([[], [{ type: 'damage', data: 3 }]])];
}
function makeBot() {
    const bot = new EventEmitter();
    bot.registry = reg; bot.version = VERSION; bot.majorVersion = '1.21';
    bot.supportFeature = (f) => reg.supportFeature(f);
    const client = new EventEmitter();
    const writes = [];
    client.write = (name, params) => writes.push([name, params]);
    bot._client = client;
    bot.entity = { id: 1, position: { x: 0, y: 0, z: 0 } };
    require('mineflayer/lib/plugins/inventory')(bot, { hideErrors: true });
    require('mineflayer/lib/plugins/simple_inventory')(bot);
    bot.openBlock = async () => bot.currentWindow;            // the window is already open: the native openBlock extends it
    require('../../src/native/inventory/mineflayer').install(bot);
    return { bot, client, writes };
}
const ALLOW = new Set(['login', 'open_window', 'window_items', 'set_slot', 'held_item_slot', 'close_window']);
function feed(client, name, params, pre) {
    const buf = serC.createPacketBuffer({ name, params });
    const p = desC.parsePacketBuffer(buf).data;
    pre.push([name, b64(bodyOf(buf))]);
    if (!ALLOW.has(name)) throw new Error(name);
    client.emit(p.name, p.params);
}
const state = (bot) => ({
    rows: bot.inventory.slots.map((it, i) => (it ? [i, it.name, it.count] : null)).filter(Boolean),
    quick: bot.quickBarSlot,
    win: bot.currentWindow ? [bot.currentWindow.id, bot.currentWindow.type] : null,
    sel: (bot.currentWindow || bot.inventory).selectedItem ? [(bot.currentWindow || bot.inventory).selectedItem.name, (bot.currentWindow || bot.inventory).selectedItem.count] : null,
});
async function oneOp(n) {
    const { bot, client, writes } = makeBot();
    const pre = [];
    const fill = rnd();
    const inv = []; for (let i = 0; i < 46; i++) inv.push(i >= 9 && rnd() < fill ? randStack(rnd() < 0.3) : (i >= 5 && i <= 8 && rnd() < 0.15 ? pick([['iron_helmet', 1, []], ['iron_boots', 1, []]]) : null));
    feed(client, 'window_items', { windowId: 0, stateId: 1 + ri(50), items: inv.map(notch), carriedItem: notch(null) }, pre);
    if (rnd() < 0.85) feed(client, 'held_item_slot', { slot: ri(9) }, pre);
    let chest = false;
    if (rnd() < 0.45) {
        chest = true;
        const t = pick([0, 1, 2, 2, 2, 5, 6, 16, 20]), size = { 0: 9, 1: 18, 2: 27, 5: 54, 6: 9, 16: 5, 20: 27 }[t], id = 1 + ri(99);
        feed(client, 'open_window', { windowId: id, inventoryType: t, windowTitle: { type: 'compound', value: {} } }, pre);
        const cf = rnd(), items = [];
        for (let i = 0; i < size; i++) items.push(rnd() < cf ? randStack(rnd() < 0.3) : null);
        for (let i = 9; i < 45; i++) items.push(inv[i]);
        feed(client, 'window_items', { windowId: id, stateId: 1 + ri(50), items: items.map(notch), carriedItem: notch(null) }, pre);
    }
    // the game's window -1 (the carried stack) and -2 (the player's inventory), which arrive as 255 / 254 on 1.20.5+ (windows.js since TASK-20261201-087)
    if (rnd() < 0.12) feed(client, 'set_slot', { windowId: 255, stateId: 1 + ri(50), slot: -1, item: notch(rnd() < 0.8 ? randStack(false) : null) }, pre);
    if (rnd() < 0.06) feed(client, 'set_slot', { windowId: 254, stateId: 0, slot: ri(41), item: notch(rnd() < 0.8 ? randStack(false) : null) }, pre);
    writes.length = 0;
    const win = bot.currentWindow || bot.inventory;
    const typeIn = (lo, hi) => { const s = []; for (let i = lo; i < hi; i++) if (win.slots[i]) s.push(win.slots[i].type); return s.length && rnd() < 0.85 ? pick(s) : reg.itemsByName[pick(OP_NAMES)].id; };
    const cnt = () => pick([null, 1, 1 + ri(5), 1 + ri(64), 64, 100]);
    const kinds = chest ? ['withdraw', 'withdraw', 'deposit', 'deposit', 'transfer', 'putAway', 'moveSlotItem', 'clickWindow', 'tossStack', 'toss']
        : ['equip', 'equip', 'unequip', 'toss', 'tossStack', 'transfer', 'putAway', 'moveSlotItem', 'setQuickBarSlot', 'clickWindow'];
    const k = pick(kinds);
    let args;
    let run;
    const S = win.inventoryStart, E = win.inventoryEnd;
    if (k === 'withdraw') { args = [typeIn(0, S), cnt()]; run = async () => (await bot.openBlock()).withdraw(args[0], null, args[1]); }
    else if (k === 'deposit') { args = [typeIn(S, E), cnt()]; run = async () => (await bot.openBlock()).deposit(args[0], null, args[1]); }
    else if (k === 'transfer') {
        const a = ri(E), b = ri(E);
        args = { itemType: typeIn(0, E), count: cnt(), sourceStart: Math.min(a, b), sourceEnd: Math.max(a, b) + 1, destStart: rnd() < 0.15 ? -999 : ri(E), destEnd: null };
        if (args.destStart !== -999) args.destEnd = Math.min(E, args.destStart + 1 + ri(20));
        run = () => bot.transfer({ window: win, metadata: null, ...args });
    } else if (k === 'putAway') { args = [S + ri(E - S)]; run = () => bot.putAway(args[0]); }
    else if (k === 'moveSlotItem') { args = [ri(E), ri(E)]; run = () => bot.moveSlotItem(args[0], args[1]); }
    else if (k === 'clickWindow') { args = [pick([-999, ri(E)]), ri(2), pick([0, 0, 1, 2, 4])]; if (args[2] === 2) args[1] = pick([0, 3, 8, 40]); run = () => bot.clickWindow(...args); }
    else if (k === 'tossStack') { const s = win.items(); args = [s.length ? pick(s).slot : S]; run = () => bot.tossStack(win.slots[args[0]]); }
    else if (k === 'toss') { args = [typeIn(S, E), cnt()]; run = () => bot.toss(args[0], null, args[1]); }
    else if (k === 'equip') {
        const s = bot.inventory.items(); args = [s.length ? pick(s).slot : 9, pick(['hand', 'hand', 'head', 'feet', 'torso', 'legs', 'off-hand'])];
        run = () => bot.equip(bot.inventory.slots[args[0]], args[1]);
    } else if (k === 'unequip') { args = [pick(['hand', 'hand', 'hand', 'head', 'feet'])]; run = () => bot.unequip(args[0]); }
    else { args = [ri(9)]; run = async () => bot.setQuickBarSlot(args[0]); }
    let err = null;
    try { await run(); } catch (e) { err = String(e && e.message); }
    const outs = writes.map(([name, params]) => [name, b64(bodyOf(serS.createPacketBuffer({ name, params })))]);
    put({ e: 'op', n, pre, op: k, args, out: outs, err, after: state(bot) });
}
// ---- craft: mineflayer's craft plugin (bot.craft, recipesFor) on the native click, against a scripted server ---------------------------------
// Timeline events: ['out', name, b64] what the bot wrote; ['in', name, b64] a server packet; ['batch'] the end of one macrotask of server packets
// (the craft's awaits resume after it); ['timer', k] the 1 s wait after the bot's k-th click (1-based) ran out. A click's 1 s timer fires only when
// the scripted server answers that click with nothing; the server answers in one macrotask (setImmediate) right after the click.
const CRAFT_ITEMS = ['stick', 'stick', 'oak_planks', 'oak_planks', 'crafting_table', 'torch', 'chest', 'wooden_pickaxe', 'stone_pickaxe', 'oak_button',
    'bread', 'furnace', 'oak_slab', 'ladder', 'bowl', 'white_wool', 'iron_ingot', 'stone_bricks'];
const STOCK = ['oak_log', 'oak_planks', 'stick', 'cobblestone', 'coal', 'wheat', 'string', 'iron_nugget', 'stone', 'dirt'];
async function oneCraft(n) {
    const { bot, client, writes } = makeBot();
    require('mineflayer/lib/plugins/craft')(bot);
    const pre = [];
    const inv = []; for (let i = 0; i < 46; i++) inv.push(i >= 9 && rnd() < 0.35 ? [pick(STOCK), 1 + ri(64), []] : null);
    feed(client, 'window_items', { windowId: 0, stateId: 1 + ri(50), items: inv.map(notch), carriedItem: notch(null) }, pre);
    feed(client, 'held_item_slot', { slot: ri(9) }, pre);
    writes.length = 0;
    const item = pick(CRAFT_ITEMS), id = reg.itemsByName[item].id, cnt = pick([1, 1, 4, 12]);
    const lists = { noTable: bot.recipesFor(id, null, cnt, null), table: bot.recipesFor(id, null, cnt, true), all: bot.recipesAll(id, null, true) };
    const key = (r) => JSON.stringify([r.result.count, r.inShape && r.inShape.map((row) => row.map((c) => c.id)), r.ingredients && r.ingredients.map((c) => c.id)]);
    let table = false, recipe = lists.noTable[0];
    if (!recipe || rnd() < 0.15) { recipe = lists.table[0] || lists.all[0]; table = !!recipe && (recipe.requiresTable || rnd() < 0.5); }
    const rec = { e: 'craft', n, pre, item, count: cnt, lists: { noTable: lists.noTable.map(key), table: lists.table.map(key), all: lists.all.map(key) },
        recipe: recipe ? key(recipe) : null, table, timeline: [], err: null };
    if (!recipe) { put(rec); return; }
    const tl = rec.timeline;
    let clicks = 0, stateId = 100, winId = 0, decision = null;
    const send = (name, params) => {
        const buf = serC.createPacketBuffer({ name, params });
        tl.push(['in', name, b64(bodyOf(buf))]);
        const p = desC.parsePacketBuffer(buf).data;
        client.emit(p.name, p.params);
    };
    const snapshot = (w) => w.slots.map((it) => (it ? [it.name, it.count, []] : null));
    const respond = (params) => {
        const w = bot.currentWindow || bot.inventory, sync = params.stateId === -1;
        const kind = sync ? 'items' : pick(['none', 'slot0', 'slot0', 'slot0', 'items', 'both', 'empty0']);
        decision = kind;
        if (kind === 'none') return;
        setImmediate(() => {
            const res = [recipe.result.id, recipe.result.count];
            if (kind === 'slot0' || kind === 'both') send('set_slot', { windowId: w.id, stateId: stateId++, slot: 0, item: notch(rnd() < 0.7 ? [reg.items[res[0]].name, res[1], []] : null) });
            if (kind === 'empty0') send('set_slot', { windowId: w.id, stateId: stateId++, slot: 0, item: notch(null) });
            if (kind === 'items' || kind === 'both') {
                const items = snapshot(w); if (rnd() < 0.5) items[0] = null;
                send('window_items', { windowId: w.id, stateId: stateId++, items: items.map(notch), carriedItem: notch(rnd() < 0.85 || !w.selectedItem ? null : [w.selectedItem.name, w.selectedItem.count, []]) });
            }
            tl.push(['batch']);
        });
    };
    client.write = (name, params) => {
        writes.push([name, params]);
        tl.push(['out', name, b64(bodyOf(serS.createPacketBuffer({ name, params })))]);
        if (name === 'window_click') { clicks++; respond(params); }
    };
    bot.activateBlock = () => {
        setImmediate(() => {
            winId = 1 + ri(99);
            send('open_window', { windowId: winId, inventoryType: 12, windowTitle: { type: 'compound', value: {} } });
            const items = [null]; for (let i = 0; i < 9; i++) items.push(null);
            for (let i = 9; i < 45; i++) items.push(bot.inventory.slots[i] ? [bot.inventory.slots[i].name, bot.inventory.slots[i].count, []] : null);
            send('window_items', { windowId: winId, stateId: stateId++, items: items.map(notch), carriedItem: notch(null) });
            tl.push(['batch']);
        });
    };
    const realSetTimeout = global.setTimeout;
    global.setTimeout = (fn, ms, ...a) => {
        if (ms !== 1000) return realSetTimeout(fn, ms, ...a);
        const k = clicks;
        if (decision === 'none') setImmediate(() => { tl.push(['timer', k]); fn(...a); });
        return { unref() {}, ref() {} };
    };
    let hung = false;
    const guard = new Promise((resolve) => realSetTimeout(() => { hung = true; resolve(); }, 5000));
    try { await Promise.race([bot.craft(recipe, 1, table ? { position: { x: 0, y: 0, z: 0 }, name: 'crafting_table' } : null), guard]); } catch (e) { rec.err = String(e && e.message); }
    if (hung) throw new Error(`fixture: craft ${n} (${item}) never finished`);
    global.setTimeout = realSetTimeout;
    rec.after = state(bot);
    put(rec);
}

(async () => {
    for (let n = 0; n < 400; n++) await oneCraft(n);
    for (let n = 0; n < 3000; n++) await oneOp(n);
    fs.writeFileSync(out, zlib.gzipSync(lines.join('\n') + '\n', { level: 9 }));
    const c = {}; for (const l of lines) { const e = JSON.parse(l).e; c[e] = (c[e] || 0) + 1; }
    console.log(out, JSON.stringify(c), fs.statSync(out).size, 'bytes');
})().catch((e) => { console.error(e); process.exit(1); });
