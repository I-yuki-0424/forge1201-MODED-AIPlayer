'use strict';
// NAV, the walker (docs/implemented/NAV-v1.md): plan a segment with plan.js, carry it out with the action layer's own commands, replan, until the goal holds. One mover for every
// walk the bots make (env.travel: journeys, pit stations, the router's `travel` and `unstick` steps), in place of the chain voidnav -> learned walk -> chunk router -> legs -> movement expert.
//
// Temporary blocks are this file's business from placement to removal, so none outlives the walk that needed it (owner 2026-11-14, problem 1):
//   - a run of pillar steps in one column is ONE pillar move (each level breaks the block two below), so a climb of n levels leaves one block, under the feet at the top;
//   - a bridge across a gap takes each block away once the bot has passed it (bridge move without `keep`), so it too leaves one block, under the feet;
//   - that last block, and any registered block of this bot within reach, is broken as soon as the bot stands on something else, before the next segment;
//   - removal never walks: what is out of reach stays registered for the next pass, and the walk's result says so (`left`). The cleanup's own moves never place a block.
const P = require('./plan');
const night = require('./shelter');
const fixtures = require('../skills/fixtures');
const { refusal } = require('../skills/commands/block');

const FATAL = new Set(['died', 'disconnected', 'cancelled', 'wrong_dimension']);
const WALKS = new Set(['walk', 'up', 'drop', 'swim', 'climb']);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const hd = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);
// The progress of a walk toward its goal: across, and up or down when the goal has a level (a station 14 levels above a bot in a dug pit: the climb is progress too; with the
// horizontal distance alone the walk gave up after 8 pillar segments, '8 segments without getting closer (29 blocks left)', bt075u3, 1.21.1)
const progressDist = (a, t) => Math.hypot(a.x - t.x, a.z - t.z, Number.isInteger(t.y) ? a.y - t.y : 0);
const TRACE = !!process.env.NAV_TRACE;
const T0 = Date.now(), say = (env, m) => { if (TRACE) console.log(`[nav] ${Math.round((Date.now() - T0) / 100) / 10}s ${env.bot ? env.bot.username : '?'} ${m}`); };          // seconds since the process began

/**
 * The watch over a walk (owner 2026-11-14, Move A: a bot was blown up by a creeper 20 s after it set out, Normal difficulty at night). A hostile mob that comes close stops the step at once
 * (the walker's cancel token) and is fought (the action layer's `attack`, sword first); hunger is fed between steps. Melee mobs within 4.5 blocks and level, a creeper within 7.
 */
const MOBS = /^(zombie|zombie_villager|husk|drowned|skeleton|stray|bogged|spider|cave_spider|creeper|witch|pillager|vindicator|slime|silverfish|endermite|phantom|breeze|parched|zombie_nautilus|camel_husk)$/;
function watch(env) {
    const bot = env.bot;
    // hurt a moment ago: the shooter is fought too (a skeleton or a pillager within 16; T26: bots were shot dead walking on)
    let hp = bot && bot.health, hurtAt = 0;
    const onHealth = () => { if (Number.isFinite(hp) && bot.health < hp) hurtAt = Date.now(); hp = bot.health; };
    if (bot && bot.on) bot.on('health', onHealth);
    const dispose = () => { if (bot && bot.removeListener) bot.removeListener('health', onHealth); };
    const danger = () => {
        if (!bot || !bot.entity || !bot.entities) return null;
        const p = bot.entity.position, hurt = Date.now() - hurtAt < 3000; let best = null;
        for (const e of Object.values(bot.entities)) {
            if (!e || e === bot.entity || !e.position || !MOBS.test(String(e.name || ''))) continue;
            const d = e.position.distanceTo(p), r = e.name === 'creeper' ? 7 : hurt ? 16 : 4.5;
            if (d <= r && Math.abs(e.position.y - p.y) <= (hurt ? 8 : 3) && (!best || d < best.d)) best = { id: e.id, name: e.name, d };
        }
        return best;
    };
    const base = env.cancel || { cancelled: false };
    // The fighting itself is the fight reflex's (work/bot/reflex.js: in sight only, for every command). The walk only notices that a reflex took the body (its step comes back
    // cancelled) and plans again; stopping a step for a mob it could not see (behind a wall, across water) cost T26 two walks ("eight segments without getting closer").
    const token = { get cancelled() { return !!base.cancelled; }, fighting: false };
    const fight = async () => {
        token.fighting = true; let fought = 0;
        try {
            for (let i = 0; i < 8 && !base.cancelled; i++) {
                const t = danger(); if (!t) break;
                fought++;
                const r = await env.exec('attack', { entity: t.id }, { raw: true, maxTicks: 240, cancel: base });
                if (r && ['died', 'disconnected'].includes(r.reason)) return { fought, ended: r.reason };
            }
        } finally { token.fighting = false; }
        return { fought };
    };
    const feed = async () => { if (bot && bot.food !== undefined && (bot.food <= 14 || (bot.health < 12 && bot.food < 20))) await env.exec('eat', {}, { raw: true, maxTicks: 200, cancel: base }); };
    return { danger, token, fight, feed, dispose };
}

/** What breaking a block costs with the bot's pack (null: never). Hardness 0..~5 with the right tool, more by hand; obsidian and harder, and unbreakable blocks, are never broken by a walk. */
function digCostFor(bot) {
    const reg = bot.registry, tools = new Set(bot.inventory.items().map((i) => i.type));
    const memo = new Map();
    return (name) => {
        if (memo.has(name)) return memo.get(name);
        const b = reg.blocksByName[name];
        let c = null;
        if (b && b.diggable !== false && Number.isFinite(b.hardness) && b.hardness >= 0 && b.hardness < 20 && !fixtures.isBox(name) && !fixtures.isBed(name) && !/^(chest|trapped_chest|ender_chest|barrel|furnace|blast_furnace|smoker|crafting_table|spawner|end_portal_frame|bedrock|reinforced_deepslate)$/.test(name)) {
            const harvest = !b.harvestTools || Object.keys(b.harvestTools).some((id) => tools.has(Number(id)));
            const toolFits = b.material && bot.inventory.items().some((i) => reg.items[i.type] && /_(pickaxe|axe|shovel|hoe|sword)$/.test(reg.items[i.type].name) && String(b.material).includes(reg.items[i.type].name.split('_').pop()));
            c = b.hardness * (toolFits ? 0.5 : harvest ? 2.5 : 6);
            if (c > 12) c = null;                                                  // by hand through stone: walk round instead
        }
        memo.set(name, c);
        return c;
    };
}

/** Cells the walk must leave alone: containers and beds, another bot's temporary blocks (it may stand on them), the feet cell of another bot. */
function protectedFor(env, refused = null) {
    const bot = env.bot, w = env.w, T = bot && bot.__temps, dim = fixtures.dimOf(bot), me = bot && bot.username;
    const spots = env.spots ? env.spots() : [];
    return (x, y, z) => {
        if (refused && refused.has(`${x},${y},${z}`)) return true;                                 // `mine` refused it on this walk: not planned again
        const n = String((w.nameAt && w.nameAt(x, y, z)) || '');
        if (fixtures.isBox(n) || fixtures.isBed(n)) return true;
        if (bot && bot.__keep && bot.__keep(x, y, z)) return true;                                  // a cell of the structure the bot is building
        const r = T && T.get(dim, { x, y, z });
        if (r && r.by && r.by !== me) return true;
        if (bot && refusal(bot, { x, y, z }, n.replace(/^minecraft:/, ''))) return true;              // what `mine` would refuse (a fixture, outside a pit's work area): never planned as a dig
        return spots.some((s) => s.name !== me && Math.floor(s.x) === x && Math.floor(s.z) === z && (Math.floor(s.y) - 1 === y || Math.floor(s.y) === y || Math.floor(s.y) + 1 === y));
    };
}

/** Is the block at (x, y, z) a movement block this bot placed (pillar, bridge, scaffold, descent)? */
function ownTemp(env) {
    const bot = env.bot, T = bot && bot.__temps, dim = fixtures.dimOf(bot), me = bot && bot.username;
    return (x, y, z) => { if (!T) return false; const r = T.get(dim, { x, y, z }); return !!r && r.by === me && ['pillar', 'bridge', 'scaffold', 'reflex'].includes(r.kind); };
}

/** Break the movement blocks of this bot within reach (never the one under its feet, never walking for it). Returns {removed, left: [cells out of reach]}. */
const LATE_MS = 5000;          // a registered block not seen yet is kept this long (the server may apply the placement late)
async function tidy(env, { reach = 4.2 } = {}) {
    const bot = env.bot, T = bot && bot.__temps, out = { removed: 0, left: [] };
    if (!T) return out;
    const dim = fixtures.dimOf(bot), me = bot.username, f = env.here();
    const mine = T.list((r) => r.dim === dim && r.by === me && (r.kind === 'pillar' || r.kind === 'bridge' || r.kind === 'scaffold' || r.kind === 'reflex'));
    for (const r of mine) {
        if (env.cancel && env.cancel.cancelled) break;
        // gone already; but an entry younger than a placement's late window may be a block the server has not shown yet: kept (forgotten at once, a late block was in nobody's list:
        // the pit's orphan pumpkins of 081's b081h, TASK-075)
        if (env.w.kindAt(r.x, r.y, r.z) !== 'solid') { if (Date.now() - (r.at || 0) >= LATE_MS) T.remove(dim, r); continue; }
        const nm = String((env.w.nameAt && env.w.nameAt(r.x, r.y, r.z)) || '');
        if ((r.item && !nm.endsWith(String(r.item).replace(/^minecraft:/, ''))) || (bot.__keep && bot.__keep(r.x, r.y, r.z))) { T.remove(dim, r); continue; }      // another block there now (a wall of the build took the cell): not ours any more
        const P0 = bot.entity.position, under = r.y === f.y - 1 && P0.x + 0.3 > r.x && P0.x - 0.3 < r.x + 1 && P0.z + 0.3 > r.z && P0.z - 0.3 < r.z + 1;
        if (under) { out.left.push(r); continue; }           // standing on it, the feet cell or the edge of the body (a bot on a wall's edge fell when its pillar block went: a loop of pillar, step, fall)
        const p = bot.entity.position, d = Math.hypot(r.x + 0.5 - p.x, r.y + 0.5 - (p.y + 1.62), r.z + 0.5 - p.z);
        if (d > reach + 0.6) { out.left.push(r); continue; }
        // a builder (bot.__keepTemps off) has blocks to spare and does not walk after the drop of a temporary block (collect_drop was a tenth of its time)
        let m = await env.exec('mine', { x: r.x, y: r.y, z: r.z, collect: !bot.__noCollect }, { raw: true, maxTicks: 200 });
        if (!m.ok && env.w.kindAt(r.x, r.y, r.z) === 'solid') m = await env.exec('mine', { x: r.x, y: r.y, z: r.z, collect: false, blind: true }, { raw: true, maxTicks: 200 });
        if (m.ok || env.w.kindAt(r.x, r.y, r.z) !== 'solid') { T.remove(dim, r); out.removed++; } else out.left.push(r);
    }
    return out;
}

/** A standing cell next to `here` on ground that is not a registered block, still a goal cell: where the bot steps to take away the block it stands on. */
function stepOff(env, here, goal) {
    const w = env.w, T = env.bot && env.bot.__temps, dim = fixtures.dimOf(env.bot);
    for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]]) for (const dy of [0, 1, -1]) {
        const c = { x: here.x + dx, y: here.y + dy, z: here.z + dz };
        if (P.nodeKindOf(P.view(w), c.x, c.y, c.z, false) !== 'stand') continue;
        if (T && T.has(dim, { x: c.x, y: c.y - 1, z: c.z })) continue;
        if (goal.is({ ...c, kind: 'stand' })) return c;
    }
    return null;
}

/** The plan cut into steps the action layer runs: walks (one move_to to the end of a run of walking moves), digs, a pillar run, a bridge run, a dig down. */
function steps(path) {
    const out = [];
    for (let i = 1; i < path.length; i++) {
        const n = path[i], last = out[out.length - 1];
        // the first walk cell after a pillar, bridge or descent is a step of its own: the walker's tidy after it breaks the block left under the feet while it is still beside it (a run
        // of 16 cells took the bot out of reach first, and the end's sweep, which places nothing, could not get back to a pillar top in a cave: mbc075c w1, 1.21.1, two pumpkins 8 cells
        // outside the box at y 27 and 31, both placed by a pillar)
        if (WALKS.has(n.move) && !(n.dig && n.dig.length)) { if (last && last.kind === 'walk' && last.cells.length < 16 && !last.afterPlace) last.cells.push(n); else out.push({ kind: 'walk', cells: [n], ...(last && ['pillar', 'bridge', 'descend'].includes(last.kind) ? { afterPlace: true } : {}) }); continue; }
        if (n.move === 'pillar') { if (last && last.kind === 'pillar' && last.cells[last.cells.length - 1].x === n.x && last.cells[last.cells.length - 1].z === n.z) last.cells.push(n); else out.push({ kind: 'pillar', cells: [n] }); continue; }
        if (n.move === 'descend') { const e = last && last.kind === 'descend' && last.cells[last.cells.length - 1]; if (e && e.x === n.x && e.z === n.z && e.y === n.y + 1) last.cells.push(n); else out.push({ kind: 'descend', cells: [n] }); continue; }
        if (n.move === 'bridge') { if (last && last.kind === 'bridge' && last.cells[last.cells.length - 1].y === n.y && last.cells.length < 32) last.cells.push(n); else out.push({ kind: 'bridge', cells: [n] }); continue; }
        out.push({ kind: n.move === 'digdown' ? 'digdown' : 'dig', cells: [n] });
    }
    return out;
}

/** How many temporary blocks the pack holds (what pillars and bridges may use): the same rule as the moves' choice of a block. */
function packBlocks(bot) {
    if (!bot || !bot.inventory) return Infinity;
    const tb = require('../work/bot/tempblocks'), held = tb.freeHeld(bot), names = new Set(tb.order(held, bot.registry, { valueOf: require('../work/bot/janitor').valueOf }));
    return held.reduce((n, i) => n + (names.has(i.name) ? i.count : 0), 0);
}

/** Break `c` until it is passable (a falling block above it refills it: up to six times). */
async function clearCell(env, c) {
    for (let i = 0; i < 6; i++) {
        const k = env.w.kindAt(c.x, c.y, c.z);
        if (k === 'air' || k === 'climb' || k === 'water') return { ok: true };
        let m = await env.exec('mine', { x: c.x, y: c.y, z: c.z, collect: false }, { raw: true, maxTicks: 400 });
        if (!m.ok && !['air', 'climb', 'water'].includes(env.w.kindAt(c.x, c.y, c.z)) && !FATAL.has(m.reason)) m = await env.exec('mine', { x: c.x, y: c.y, z: c.z, collect: false, blind: true }, { raw: true, maxTicks: 400 });
        if (!m.ok && FATAL.has(m.reason)) return m;
        if (!m.ok && !['air', 'climb', 'water'].includes(env.w.kindAt(c.x, c.y, c.z))) return m;
        await sleep(120);
    }
    // done only when the cell is open: a partial block (bamboo, a fence) the mine did not break passed as "not solid" and the walk went on as if it were gone
    const k = env.w.kindAt(c.x, c.y, c.z);
    if (k === 'air' || k === 'climb' || k === 'water') return { ok: true };
    return { ok: false, reason: 'stuck', detail: { why: k === 'solid' ? 'a falling block keeps filling the cell' : `the ${k} block was not broken`, cell: c } };
}

/** Carry out one step; {ok, reason?, detail?}. */
async function perform(env, s) {
    const end = s.cells[s.cells.length - 1];
    switch (s.kind) {
        case 'walk': {
            const r = await env.exec('move_to', { x: end.x, y: end.y, z: end.z }, { raw: true, maxTicks: 60 + 40 * s.cells.length });
            if (r.ok || FATAL.has(r.reason)) return r;
            say(env, `    walk to the run's end failed: ${r.reason} ${JSON.stringify(r.detail || {}).slice(0, 160)} ticks ${r.ticks}`);
            // the action layer's own planner may not take the same way: cell by cell
            for (const c of s.cells) { const q = await env.exec('move_to', { x: c.x, y: c.y, z: c.z }, { raw: true, maxTicks: 120 }); if (!q.ok) return q; }
            return { ok: true };
        }
        case 'dig': {
            for (const c of end.dig) { const r = await clearCell(env, c); if (!r.ok) return r; }
            return env.exec('move_to', { x: end.x, y: end.y, z: end.z }, { raw: true, maxTicks: 160 });
        }
        case 'digdown': {
            const f0 = env.here();
            // the block under the feet is in reach as it is: mined blind, no walk to a place with a view (the action layer's walk cannot start on a partial top: "start cell not
            // standable", the bot on bamboo, 079's probe), then the plain clear for what is left
            const fl = end.dig[0];
            if (!['air', 'climb', 'water'].includes(env.w.kindAt(fl.x, fl.y, fl.z))) { const m = await env.exec('mine', { x: fl.x, y: fl.y, z: fl.z, collect: false, blind: true }, { raw: true, maxTicks: 400 }); if (!m.ok && FATAL.has(m.reason)) return m; }
            const r = await clearCell(env, fl);
            if (!r.ok) return r;
            for (let i = 0; i < 40; i++) { const f = env.here(); if (f.y < f0.y && env.bot.entity.onGround) return { ok: true }; await sleep(100); }
            return { ok: false, reason: 'stuck', detail: { why: 'the floor was broken but the bot did not come down' } };
        }
        case 'pillar': {
            for (const n of s.cells) for (const c of n.dig) { /* the pillar move clears the head room itself */ void c; }
            return env.run('pillar', { levels: s.cells.length });
        }
        case 'descend': return env.run('descend', { levels: s.cells.length });
        case 'bridge': {
            const f = env.here();
            return env.run('bridge', { y: f.y, cells: s.cells.map((c) => ({ x: c.x, z: c.z })) });
        }
        default: return { ok: false, reason: 'internal', detail: { why: `no step ${s.kind}` } };
    }
}

/**
 * Walk to `target`: {x, z, y?} (a cell; without y the column at any level), {x, z, level} (that column, near that level), or {surface: true} (a standing cell under the open sky).
 * `o`: near (default 1), nearY (default 1; 8 for a level), noPlace (no pillar or bridge), noDig, maxSegments (default 80), maxNodes (per segment, default 14000).
 * `env`: w, here(), exec(name, args, opts), run(name, args), bot, cancel?, spots?, wrongDim?.
 * Returns {ok, reason?, detail: {segments, steps, pillars, bridges, digs, removed, left, at}}.
 */
async function go(env0, target, o = {}) {
    const W = watch(env0), bot = env0.bot, keep = bot && bot.__keep;
    // `digStructure` (a builder walled in by its own work): the cells of the structure may be dug on this walk; the unit that owns a dug cell places it again
    if (o.digStructure && bot) bot.__keep = null;
    try {
        const r = await walk(W, env0, target, o);
        // a walk that ended without its goal (stuck, unreachable, a timeout) takes its own movement blocks within 48 away too, never placing (a pillar stood at the end of move_b
        // mbv075a w1 when the walk gave up; at the goal the walk sweeps itself)
        // (a caller with a deadline, the pit's trip within reach of a cell: only its blocks nearby, 8; the rest go at its next unit's cleanTemp and the job's end. b081m: navS outside planning and steps)
        if (!r.ok && !o.noSweep && !['cancelled', 'died', 'disconnected', 'wrong_dimension'].includes(r.reason)) { try { const ts = Date.now(); const sw = await sweep(env0, { max: 12, radius: o.deadline ? 8 : 48 }); if (r.detail && r.detail.nav) { r.detail.nav.sweptAfter = sw.removed; r.detail.nav.sweepMs = (r.detail.nav.sweepMs || 0) + Date.now() - ts; } } catch (_) { /* the walk's result stands */ } }
        return r;
    } finally { W.dispose(); if (o.digStructure && bot) bot.__keep = keep; }
}

async function walk(W, env0, target, o) {
    const env = Object.create(env0);
    env.exec = (n, a, opt = {}) => env0.exec(n, a, { ...opt, cancel: opt.cancel || W.token });
    env.run = env0.run;
    const bot = env.bot, info = { segments: 0, steps: 0, pillars: 0, bridges: 0, digs: 0, removed: 0, left: 0, replans: 0, fights: 0, planCpuMs: 0, planMs: 0, moveMs: 0, sweepMs: 0, waitMs: 0 };
    const stats = { cpuMs: 0 };          // the planner's own CPU time (plan.js searchAsync); planMs is its wall time (with the other bots' turns), moveMs the steps (moving, digging, waiting for the server)
    const surface = !!target.surface;
    const lvl = Number.isInteger(target.level) && !Number.isInteger(target.y);
    const t = surface ? null : { x: target.x, y: Number.isInteger(target.y) ? target.y : (lvl ? target.level : undefined), z: target.z };
    const near = o.near === undefined ? 1 : o.near, nearY = o.nearY === undefined ? (lvl ? 8 : 1) : o.nearY;
    const goal = surface ? P.surfaceGoal(env.w, env.here()) : P.cellGoal(t, { near, nearY });
    const done = (r) => ({ ...r, detail: { ...(r.detail || {}), nav: { ...info, at: env.here() } } });
    say(env, `goal ${surface ? 'surface' : JSON.stringify(t)} near ${near}/${nearY}${o.why ? ' (' + o.why + ')' : ''} from ${JSON.stringify(env.here())}${TRACE ? ' <- ' + String(new Error().stack).split('\n').slice(3, 7).map((l) => l.trim().replace(/^at /, '').replace(/\(\/app\//, '(')).join(' < ') : ''}`);
    // cells `mine` refused to break on this walk (protected, not a block it can break): the next plans go round them, instead of the same plan failing at the same dig segment after
    // segment (fg075c: 8 segments, 35 s per goal, for six minutes)
    const refused = new Set();
    let bestD = surface ? Infinity : progressDist(env.here(), t), still = 0, failsHere = 0, lastFail = null, firstFailAt = 0, swept = false, noNode = 0;
    const maxSeg = o.maxSegments || 80;
    for (let seg = 0; seg < maxSeg; seg++) {
        if (env0.cancel && env0.cancel.cancelled) return done({ ok: false, reason: 'cancelled' });
        if (env.wrongDim && env.wrongDim()) return done({ ok: false, reason: 'wrong_dimension' });
        // o.deadline (ms since the epoch): a caller with a cheaper way out (the pit hands the cell back) stops the walk between segments (TASK-075: NAV trips to canopy leaves took up to 221 s)
        if (o.deadline && Date.now() > o.deadline && !goal.is({ ...env.here(), kind: 'stand' })) return done({ ok: false, reason: 'timeout', detail: { why: 'the caller\'s deadline passed' } });
        const here = env.here();
        if (goal.is({ ...here, kind: 'stand' })) {
            let td = await tidy(env); info.removed += td.removed;
            // standing on its own last block (the top of a pillar, the end of a bridge): one step onto natural ground that still satisfies the goal, then that block goes too
            if (td.left.some((r) => r.x === here.x && r.z === here.z && r.y === here.y - 1)) {
                const off = stepOff(env, here, goal);
                if (off && (await env.exec('move_to', off, { raw: true, maxTicks: 120 })).ok) { td = await tidy(env); info.removed += td.removed; }
            }
            // its own movement blocks left on the way (out of reach when it passed them, or under its feet then): walked back to and broken now, at the walk's end, never with a
            // new block (a journey has no job end and its sweep: move_a w4 MvE4 arrived with one 15 blocks behind it, ma075a)
            // (once per walk: when that took it off the goal, it walks back to it, and then ends)
            if (!o.noSweep && !swept) { swept = true; const ts = Date.now(); const sw = await sweep(env0, { max: 12, radius: o.deadline ? 8 : 48 }); info.sweepMs += Date.now() - ts; info.removed += sw.removed; if (sw.left) info.sweptLeft = sw.left; if (!goal.is({ ...env.here(), kind: 'stand' })) continue; td = await tidy(env); }
            info.left = td.left.length;
            return done({ ok: true, ...(td.left.length ? { left: td.left.map((r) => ({ x: r.x, y: r.y, z: r.z })) } : {}) });
        }
        // the night under the open sky: fight what is close, then dig in until the morning (shelter.js); `noShelter` for walks that must not wait (a reflex, the cleanup)
        if (!o.noShelter && night.isNight(bot) && P.seesSky(env.w, here.x, here.y, here.z)) {
            const sh = await night.shelter(env, digCostFor(bot), { cancel: env0.cancel });
            info.nights = (info.nights || 0) + 1; info.waited = (info.waited || 0) + (sh.waited || 0);
            say(env, `night: ${sh.ok ? `sheltered ${sh.waited} s` : sh.reason}`);
            if (sh.ok && sh.waited) continue;                                      // the morning: plan again from the hole
        }
        // the plan: the goal, or (beyond the loaded chunks) the reachable cell nearest it, not deep under the start
        // (`.nav` says the same to the Rust core: the goal's estimate, plus the depth penalty from y0 when it is a number)
        const y0 = here.y, score = surface ? Object.assign((n) => goal.h(n), { nav: { y0: null } }) : Object.assign((n) => goal.h(n) + 0.6 * Math.max(0, y0 - n.y - 2), { nav: { y0 } });
        // under water (sunk in a lake or the sea, T26 move_a: "not standing anywhere the planner can start from" at the sea floor, a pillar tried from the bottom): up to the surface first
        if (bot && bot.entity && bot.entity.isInWater && !P.nodeKindOf(P.view(env.w), here.x, here.y, here.z, false)) {
            bot.setControlState('jump', true);
            for (let i = 0; i < 60 && bot.entity.isInWater && !P.nodeKindOf(P.view(env.w), env.here().x, env.here().y, env.here().z, false); i++) await sleep(100);
            bot.setControlState('jump', false);
            if (P.nodeKindOf(P.view(env.w), env.here().x, env.here().y, env.here().z, false)) continue;
        }
        // the block under the bot's feet counts as a temporary block of its own when anybody's registered block is there (the action layer refuses to start a walk from another bot's block, and a bot
        // that stood on one for good was stuck 'eight segments' in the builds: it breaks it and comes down)
        const own0 = ownTemp(env), T0 = bot && bot.__temps, dim0 = fixtures.dimOf(bot);
        const foreign = !!(T0 && T0.get(dim0, { x: here.x, y: here.y - 1, z: here.z }));
        const own = (x, y, z) => own0(x, y, z) || (foreign && x === here.x && y === here.y - 1 && z === here.z), underTemp = !!own(here.x, here.y - 1, here.z);
        const start = { ...here, ...(bot && bot.entity && bot.entity.onGround && !bot.entity.isInWater ? { ground: true } : {}), ...(underTemp ? { placed: true } : {}) };           // on a slab, a fence top, a bed: a start the grid would not call a node; on its own temporary block: a descent is possible
        const tp = Date.now();
        const plan = await P.planAsync(env.w, start, goal, { stats, dig: digCostFor(bot), protectedCell: protectedFor(env, refused), noPlace: !!o.noPlace, noDig: !!o.noDig, maxNodes: o.maxNodes || 14000, footNodes: o.footNodes, score, blocks: packBlocks(bot), keep: bot && bot.__keep ? bot.__keep : null, isTemp: own, foreignFloor: foreign && !own0(here.x, here.y - 1, here.z) });
        info.segments++; info.planMs += Date.now() - tp; info.planCpuMs = Math.round(stats.cpuMs);
        if (!plan) {
            // not on a node (in a bush, half in a wall, mid-air): let the body settle, then the action layer's walk to the nearest cell
            // (for up to 8 s: a fight's knock-back or a fall keeps the body off any node for a few seconds; five tries in two seconds ended move_b mbv075a w1 'stuck' mid-fight)
            await sleep(400); info.waitMs += 400;
            if (++noNode > 20) return done({ ok: false, reason: 'stuck', detail: { why: 'the bot is not standing anywhere the planner can start from', at: here } });
            continue;
        }
        say(env, `seg ${seg} from ${here.x},${here.y},${here.z}: ${plan.partial ? 'partial' : 'full'} plan, ${plan.path.length - 1} moves (${[...new Set(plan.path.slice(1).map((n) => n.move))].join(',')}), ${plan.expanded} cells`);
        if (plan.path.length <= 1) return done({ ok: false, reason: 'unreachable', detail: { why: plan.partial ? 'no move gets the bot any closer (every way is closed or unsafe)' : 'no way', expanded: plan.expanded } });
        const list = steps(plan.path);
        let failed = null;
        for (const s of list) {
            if (env0.cancel && env0.cancel.cancelled) return done({ ok: false, reason: 'cancelled' });
            if (o.deadline && Date.now() > o.deadline) return done({ ok: false, reason: 'timeout', detail: { why: 'the caller\'s deadline passed (between steps)' } });          // (bt075t10: one segment ran 150 s past a 60 s deadline)
            await W.feed();
            const tm = Date.now();
            const r = await perform(env, s);
            info.moveMs += Date.now() - tm;
            if (!r.ok && r.reason === 'cancelled' && !(env0.cancel && env0.cancel.cancelled)) { for (let i = 0; i < 150 && bot && bot.__preempt; i++) await sleep(100); info.fights++; failed = { step: s.kind, reason: 'interrupted', at: env.here(), reflex: true }; break; }
            info.steps++;
            if (s.kind === 'pillar') info.pillars += s.cells.length; else if (s.kind === 'bridge') info.bridges += s.cells.length; else if (s.kind === 'dig' || s.kind === 'digdown') info.digs++;
            say(env, `  ${s.kind} x${s.cells.length} -> ${s.cells[s.cells.length - 1].x},${s.cells[s.cells.length - 1].y},${s.cells[s.cells.length - 1].z}: ${r.ok ? 'ok' : r.reason + ' ' + JSON.stringify(r.detail || {}).slice(0, 200)}`);
            if (!r.ok && (s.kind === 'dig' || s.kind === 'digdown') && ['protected', 'invalid_target'].includes(r.reason)) for (const c of (r.detail && r.detail.target ? [r.detail.target] : s.cells[s.cells.length - 1].dig || [])) refused.add(`${c.x},${c.y},${c.z}`);
            if (!r.ok) { failed = { step: s.kind, reason: r.reason, why: r.detail && (r.detail.why || r.detail.goal), at: env.here() }; if (FATAL.has(r.reason)) return done({ ok: false, reason: r.reason, detail: { failed } }); break; }
            // a movement block of this bot that it no longer stands on goes now
            if (s.kind === 'walk' || s.kind === 'dig' || s.kind === 'digdown') { const td = await tidy(env); info.removed += td.removed; }
        }
        if (failed) {
            info.replans++;
            const k = `${failed.at.x},${failed.at.y},${failed.at.z}:${failed.step}`;
            if (failed.reason !== 'interrupted') { if (k === lastFail) failsHere++; else { failsHere = 1; firstFailAt = Date.now(); } lastFail = k; }
            // four failures at one place AND a minute spent there (a server that lags while it generates chunks timed four quick tries out at the start of a 2000-block walk)
            if (failsHere >= 4 && Date.now() - firstFailAt > 60000) return done({ ok: false, reason: failed.reason || 'stuck', detail: { why: `the same step failed four times here: ${failed.step} (${failed.why || failed.reason})`, failed } });
            { const ms = Math.min(4000, 250 * 2 ** Math.min(4, failsHere)); await sleep(ms); info.waitMs += ms; }
        }
        const now = env.here(), d = surface ? 0 : progressDist(now, t);
        if (!surface && !(failed && failed.reason === 'interrupted')) { if (d < bestD - 2) { bestD = d; still = 0; } else if (++still >= (o.stuckAfter || 8)) return done({ ok: false, reason: 'stuck', detail: { why: `${o.stuckAfter || 8} segments without getting closer (${Math.round(d)} blocks left)`, failed } }); }
    }
    return done({ ok: false, reason: 'timeout', detail: { why: `more than ${maxSeg} segments` } });
}

/**
 * The end of a job (or anything that wants none left): walk to each movement block of this bot still registered in its dimension, nearest first, never placing a block on the way, and break it.
 * Returns {removed, left}. `max` blocks per call.
 */
async function sweep(env, { max = 60, radius = Infinity } = {}) {
    const bot = env.bot, T = bot && bot.__temps, out = { removed: 0, left: 0, cells: [] };
    if (!T) return out;
    const dim = fixtures.dimOf(bot), me = bot.username, tried = new Set();
    for (let i = 0; i < max; i++) {
        if (env.cancel && env.cancel.cancelled) break;
        const f = env.here(), list = T.list((r) => r.dim === dim && r.by === me && ['pillar', 'bridge', 'scaffold', 'reflex'].includes(r.kind) && !tried.has(`${r.x},${r.y},${r.z}`) && Math.hypot(r.x - f.x, r.z - f.z) <= radius).sort((a, b) => Math.hypot(a.x - f.x, a.y - f.y, a.z - f.z) - Math.hypot(b.x - f.x, b.y - f.y, b.z - f.z));
        if (!list.length) break;
        const r = list[0];
        if (env.w.kindAt(r.x, r.y, r.z) === 'unknown' && Math.hypot(r.x - f.x, r.z - f.z) > 100) { out.left = list.length; break; }
        const before = T.size;
        let td = await tidy(env); out.removed += td.removed;
        if (T.size < before) continue;
        const t = { x: r.x, y: r.y + 1, z: r.z }, opt = { near: 3, nearY: 3, noPlace: true, noShelter: true, maxSegments: 12, noSweep: true };
        const g = env.nav ? await env.nav(t, opt) : await go(env, t, opt);
        td = await tidy(env); out.removed += td.removed;
        // unreachable without placing: reported and left in the registry (forgotten, it stood in the world in nobody's list: owner list 5 Large 1, cause a), not walked to again in this sweep
        if (T.size >= before) { tried.add(`${r.x},${r.y},${r.z}`); out.left++; if (out.cells.length < 20) out.cells.push({ x: r.x, y: r.y, z: r.z, why: g.ok ? 'reached, not broken' : String(g.reason || 'unreachable') }); }
    }
    return out;
}

module.exports = { progressDist, go, tidy, sweep, steps, digCostFor, protectedFor, perform, ownTemp };
