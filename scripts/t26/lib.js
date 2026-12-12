'use strict';
// Shared code of the T26 tests (docs/implemented/TEST-WORLDS-T26.md). Test code. Every result is graded from the SERVER (RCON), never from what the bot says.
// The owner's standard (2026-11-14): three or more worlds in parallel, a new random seed every run, only the prerequisite kit given; a rate of 80 % or below is a failure,
// 90 % is WIP, 100 % is a success (each test names its own required rate). One trial = one bot doing its task once.
const fs = require('fs');
const L = require('../real/lib');

const sleep = L.sleep;
// the harness's game clock (scripts/t26/clock.js, docs/proposed/bot-rust/harness-clock.md): `clock.sleep(ms)` for the waits that mean game time (the world and the bots go on),
// `sleep` (wall) for the ones that protect against a hung process or wait for real-time work (a login, chunks sent after a teleport)
const clock = require('./clock').makeClock();
const strip = (s) => String(s).replace(/\x1b\[[0-9;]*m/g, '').replace(/§./g, '');
let CURRENT_DIFFICULTY = null;
let LAST_REPORT = null;                                    // the last reporter write of this run: the verdict its server replay is kept or deleted by (scripts/t26/replay.js)
const PROFILE = process.env.TW_PROFILE || null;            // the test-world profile (docker/tw/<name>.json): the game version every result is stated with
const WORLD = Number(process.env.T26_WORLD || 0), RUN = process.env.RUN || `r${Date.now().toString(36)}`, CONTROL = process.env.CONTROL || '';

/** Tools: plain diamond (the owner's "full set of tools"); BEST=1 netherite, efficiency 255, unbreakable (strip-mining: "give the best possible tools"). */
function toolItems(best) {
    const ench = best ? '[enchantments={efficiency:255},unbreakable={}]' : '';
    const m = best ? 'netherite' : 'diamond';
    return ['pickaxe', 'axe', 'shovel', 'sword', 'hoe'].map((k) => `minecraft:${m}_${k}${ench} 1`).concat([`minecraft:shears${best ? '[unbreakable={}]' : ''} 1`]);
}

/** The temporary block of the test worlds (owner Small 4, 2026-11-25: every temporary block is a pumpkin, so a leftover is seen at once). run.sh sets TEMP_BLOCK; the bots' choice reads the same variable. */
const TEMP_BLOCK = (process.env.TEMP_BLOCK || 'pumpkin').split(',')[0].trim().replace(/^minecraft:/, '');

/** Give the kit: the pack is emptied first, then tools, `blocks` temporary blocks (TEMP_BLOCK: pumpkins), food. */
async function kit(S, name, { blocks = 64, block = TEMP_BLOCK, best = false, food = 32 } = {}) {
    await S.cmd(`clear ${name}`);
    for (const it of toolItems(best)) await S.must(`give ${name} ${it}`);
    for (let n = blocks; n > 0; n -= 64) await S.must(`give ${name} minecraft:${block} ${Math.min(64, n)}`);
    if (food) await S.must(`give ${name} minecraft:cooked_beef ${food}`);
    await S.cmd(`effect clear ${name}`);
}

/** How many of an item a player holds, read by the server (`clear <name> <item> 0` counts without taking). Item tags (#minecraft:logs) work too. */
async function holds(S, name, item) {
    const o = strip(await S.cmd(`clear ${name} ${item.startsWith('#') ? item : 'minecraft:' + item} 0`));
    const m = /Found (\d+) matching/.exec(o);
    return m ? Number(m[1]) : 0;
}

/** Can the cell (x, y, z) see the sky (the server's own test)? The chunk must be loaded (a bot nearby or forceloaded). */
async function seesSky(S, x, y, z) {
    return /^Test passed/.test(strip(await S.cmd(`execute positioned ${x} ${y} ${z} if predicate {condition:"minecraft:location_check",predicate:{can_see_sky:true}}`)));
}

/** Put a player on the surface near (x, z): the server's own spreadplayers (never on a liquid). Returns the position the server reports. */
async function onSurface(S, name, x, z) {
    await S.cmd(`forceload add ${x} ${z}`);
    const o = strip(await S.cmd(`spreadplayers ${x} ${z} 0 3 false ${name}`));
    await S.cmd(`forceload remove ${x} ${z}`);
    await clock.sleep(1500);
    const p = await L.posOf(S, name);
    return { said: o.slice(0, 120), at: p };
}

/**
 * Deaths per bot, counted by the SERVER (a deathCount scoreboard objective, created at the start). The bot's own death event was not enough: after a death the service may connect a new bot
 * object and the listener was gone (pb-b, 2026-11-15: two deaths in the server log, 0 in the report). The returned object is filled in by `await deaths.read()`; until then it holds the
 * event count as a lower bound.
 */
function countDeaths(svc, names, S = null) {
    const d = Object.fromEntries(names.map((n) => [n, 0]));
    for (const n of names) { const r = svc.bots.get(n); if (r && r.bot) r.bot.on('death', () => { d[n]++; }); }
    if (S) {
        S.cmd('scoreboard objectives add t26deaths deathCount').catch(() => {});
        for (const n of names) S.cmd(`scoreboard players set ${n} t26deaths 0`).catch(() => {});
        Object.defineProperty(d, 'read', { enumerable: false, value: async () => { for (const n of names) { const m = /has (\d+) \[/.exec(strip(await S.cmd(`scoreboard players get ${n} t26deaths`))); if (m) d[n] = Math.max(d[n], Number(m[1])); } return d; } });
    }
    return d;
}

/** Count every server move (a test that the bot did it on its own: teleport stays off, a server move fails the trial). */
function countMoves(svc) {
    const m = {}; const om = svc._moved.bind(svc);
    svc._moved = (n, x) => { m[n] = (m[n] || 0) + 1; return om(n, x); };
    return m;
}

/**
 * A test's time limit counted in GAME minutes (TASK-20261125-079, docs/implemented/SPEED-v1.md): on a world ticking k times as fast the limit comes k times sooner in wall time, so a
 * test gives the bots the same game time at every speed. Game time is the server's world age as the bot receives it (update_time, every 20 ticks), so a server that cannot keep its
 * rate does not cut the bots short; `limitMin` wall minutes stay the outer bound (never longer than the standard at 1x). `bot` is a getter (a dead bot is replaced by a new object).
 */
// BUDGET_WALL_X=k (default 1): the wall guard is k times the limit; scripts/sim/msbench.sh sets it so that a bench of GAME_MIN game minutes is not cut short by a simulated server slower than real time
const WALL_X = Math.max(1, Number(process.env.BUDGET_WALL_X || 1));
function budget(bot, limitMin) {
    const age = () => { const b = bot(); const a = b && b.time ? Number(b.time.age) : NaN; return Number.isFinite(a) && a > 0 ? a : null; };
    // the wall guard is the process's real clock (T.clock.wall: on the simulator Date.now is game time already; unit clock, TASK-20261208-094)
    // and the harness's game clock bounds it too (on the simulator: the host's game time, as Date.now was there before)
    const w0 = clock.wall(), g0 = clock.now(), a0 = age();
    return {
        over: () => { const a = age(); return clock.wall() - w0 >= limitMin * 60000 * WALL_X || clock.now() - g0 >= limitMin * 60000 || (a0 !== null && a !== null && a - a0 >= limitMin * 1200); },
        ticks: () => { const a = age(); return a0 !== null && a !== null ? a - a0 : null; },
    };
}

/** Run a console command on one bot and wait for it (or `limitMin` game minutes, `budget`); returns {result, sec, ticks, timeout}. CONTROL=noop sends nothing (the negative control). */
async function command(svc, name, cmd, args, limitMin) {
    const t0 = Date.now(), rec = svc.bots.get(name), b = budget(() => (svc.bots.get(name) || {}).bot, limitMin);
    if (CONTROL === 'noop') { await clock.sleep(5000); return { result: null, sec: 5, control: true }; }
    const r = await svc.runCommand({ bots: [name], command: cmd, args });
    if (!r.started || !r.started.length) return { result: { ok: false, refused: r }, sec: 0 };
    while (!b.over() && rec.cmd && rec.cmd.status === 'running') await clock.sleep(1000);
    const timeout = !!(rec.cmd && rec.cmd.status === 'running');
    if (timeout) { rec.cmd.cancel.cancelled = true; await clock.sleep(3000); }
    return { result: rec.cmd && rec.cmd.result, sec: Math.round((Date.now() - t0) / 1000), ticks: b.ticks(), timeout };
}

/** The test's report: trials [{bot, ok, detail}], written to /out/<RUN>/<test>-w<WORLD>.json; the suite (suite.js) adds the worlds up. */
function reporter(test) {
    const trials = [], t0 = Date.now(), meta = { test, world: WORLD, run: RUN, control: CONTROL || null, profile: PROFILE, version: process.env.MC_VERSION || null };
    return {
        meta,
        trial(bot, ok, detail) { trials.push({ bot, ok: !!ok, detail }); console.log(`[${test} w${WORLD}] ${ok ? 'PASS' : 'FAIL'} ${bot} ${JSON.stringify(detail).slice(0, 700)}`); },
        write(extra = {}) {
            const dir = `${process.env.T26_OUT || '/out'}/${RUN}`; fs.mkdirSync(dir, { recursive: true });
            const k = trials.filter((t) => t.ok).length, file = `${dir}/${test}-w${WORLD}${CONTROL ? '-' + CONTROL : ''}.json`;
            const out = { ...meta, difficulty: CURRENT_DIFFICULTY, speed: require('../../src/transport/time_scale').scale, ...extra, sec: Math.round((Date.now() - t0) / 1000), passed: k, trials };
            fs.writeFileSync(file, JSON.stringify(out, null, 1));
            LAST_REPORT = { ...out, json: file };
            console.log(`[${test} w${WORLD}] ${k}/${trials.length} trials passed${CONTROL ? ' (CONTROL ' + CONTROL + ')' : ''}`);
            return k;
        },
    };
}

/**
 * Game rule names differ between versions: snake_case on 26.x (keep_inventory), camelCase up to 1.21.x (keepInventory). Every `gamerule` command of the harness goes through here:
 * one the server rejects is sent once more in the other spelling, and the spelling that worked is used from then on. Test code may write either.
 */
function ruleSpellings(shared) {
    if (shared.__rules) return; shared.__rules = new Map();
    const send = shared.command.bind(shared);
    const other = (n) => (n.includes('_') ? n.replace(/_([a-z])/g, (_, c) => c.toUpperCase()) : n.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`));
    const rejected = (o) => /^(Unknown|Incorrect|Expected)|<--\[HERE\]/i.test(strip(o).trim());
    shared.command = async (c) => {
        const m = /^gamerule ([A-Za-z_]+)(.*)$/s.exec(c);
        if (!m) return send(c);
        const known = shared.__rules.get(m[1]);
        if (known) return send(`gamerule ${known}${m[2]}`);
        const out = await send(c);
        if (!rejected(out)) { shared.__rules.set(m[1], m[1]); return out; }
        const out2 = await send(`gamerule ${other(m[1])}${m[2]}`);
        if (!rejected(out2)) shared.__rules.set(m[1], other(m[1]));
        return rejected(out2) ? out : out2;
    };
}

/** Say something in the game (the owner watching sees what the test does). */
async function say(S, text) { try { await S.cmd(`tellraw @a ${JSON.stringify({ text: `[test] ${text}`, color: 'aqua' })}`); } catch (_) { /* chat is a courtesy */ } }

/**
 * Difficulty (owner 2026-11-16): the movement tests (move_a, move_b) run on Normal, with the night's mobs; every other test runs PEACEFUL, so that a failure cannot be a hostile mob
 * (which the system cannot tell apart from a system fault). `open(names, settings, 'normal')` is how a movement test says so; DIFFICULTY=normal|easy|hard|peaceful overrides for one run.
 */
/**
 * Wait until the SERVER has every bot (its Pos answers) while the client calls each one online, the same for SETTLE_MS on end. A bot online on the client is not proof:
 * on a new world the first login times out about 37 s in and the bot reconnects, so the test read null positions ('reading x of null') or drove bots the server had
 * dropped (stuck at start: place_a 2026-12-01). A drop or reconnect inside the window starts it again. Throws after 240 s, naming the bots missing.
 */
async function serverHas(S, svc, names, { settleMs = Number(process.env.SETTLE_MS || 6000), limitMs = 240000, pollMs = 1000 } = {}) {
    const t0 = Date.now(); let since = null, missing = names;
    for (;;) {
        const online = new Set(svc.status().bots.filter((b) => b.state === 'online').map((b) => b.name));
        missing = [];
        for (const n of names) if (!online.has(n) || !(await L.posOf(S, n))) missing.push(n);
        if (missing.length) since = null; else if (since === null) since = Date.now(); else if (Date.now() - since >= settleMs) return;
        if (Date.now() - t0 > limitMs) throw new Error(`the server does not have ${missing.join(', ')} after ${Math.round(limitMs / 1000)} s`);
        await sleep(pollMs);
    }
}

/**
 * Wait for the first `replay start` of the replay `rec` (replay.js start) to answer, then until the server has every bot again (serverHas). Returns whether it waited.
 * Why (B4, TASK-20261208-094, docs/proposed/sim-real/B4-RESULT.md): on a NEW world ServerReplay's first `replay start` records from the server's view distance (10, the
 * bots ask 4) and held the server thread 30-40 s and more (B1 2026-12-07: an RCON timeout after 60 s); nothing reached the bots for longer than the client's 30 s read
 * timeout (rust/aipbot net `read_timeout`), so they dropped and reconnected. open() returned at once (the start was not awaited) and the test's first RCON read
 * (`posOf`) queued behind the start on the one RCON link, ran after the drop and read null: tags, place_b and container_b crashed 'reading x of null' in the live CI
 * of 2026-12-09, and every other test began with its bots dropping under it. Now the stall and the reconnect happen before the test starts.
 */
async function replaySettled(S, svc, names, rec, has = serverHas) {
    if (!rec || !rec.ready) return false;
    await rec.ready;
    await has(S, svc, names);
    return true;
}

async function open(names, settings = {}, difficulty = 'peaceful') {
    const { shared, S } = await L.connectRcon();
    ruleSpellings(shared);
    const seed = strip(await S.cmd('seed'));
    const diff = process.env.DIFFICULTY || difficulty;
    if (!['peaceful', 'easy', 'normal', 'hard'].includes(diff)) throw new Error(`bad difficulty ${diff}`);
    await S.cmd('gamerule keep_inventory false'); await S.cmd(`difficulty ${diff}`);
    for (const g of ['send_command_feedback', 'log_admin_commands']) await S.cmd(`gamerule ${g} false`).catch(() => {});      // no "[Rcon: ...]" echo of the display's and the harness's commands
    CURRENT_DIFFICULTY = diff; console.log(`[t26] difficulty ${diff}, profile ${PROFILE}, temporary block ${TEMP_BLOCK}`);
    // FALL_GUARD=0: the work service's fall guard off for one run (an A/B of the guard; never evidence of a pass)
    const svc = await L.openService(shared, names, { teleport: 'off', tempBlock: TEMP_BLOCK, ...(process.env.FALL_GUARD === '0' ? { fallGuard: false } : process.env.FALL_GUARD === '1' ? { fallGuard: true } : {}), ...settings });
    clock.attach(svc);
    await serverHas(S, svc, names);
    // the console of this test world lists these bots as harness bots and shows their brain events (src/debug/harness_feed.js): a roster and an events file under /out/brain/w<N>/,
    // which scripts/t26/console.sh test N mounts read-only. BRAIN_OUT=<dir> writes elsewhere, BRAIN_OUT=0 not at all; without /out (not run by run.sh) nothing is written.
    const feedBase = process.env.BRAIN_OUT === '0' ? null : process.env.BRAIN_OUT || (WORLD && fs.existsSync('/out') ? `/out/brain/w${WORLD}` : null);
    if (feedBase) {
        try {
            const feed = require('../../src/debug/harness_feed').startFeed(svc, { base: feedBase, run: RUN, script: require('path').basename(process.argv[1] || 'harness'), world: WORLD });
            const stopF = svc.stop.bind(svc); svc.stop = async (...a) => { feed.stop(); return stopF(...a); };
            process.once('exit', () => { try { feed.stop(); } catch (_) { /* exiting */ } });
        } catch (e) { console.log(`[t26] no brain feed: ${e.message}`); }
    }
    // a server-side replay of every bot (ServerReplay on the test worlds, scripts/t26/replay.js; REPLAY=0: none): started now, stopped and saved before the bots leave, then named and kept
    // or deleted by this run's verdict (the reporter's last write) when the service stops
    let rec = null;
    try {
        rec = require('./replay').start(S, names, { world: WORLD, run: RUN, script: process.argv[1] });
        if (rec) {
            const stopR = svc.stop.bind(svc);
            svc.stop = async (...a) => {
                await rec.end().catch((e) => console.log(`[replay] stop: ${e.message}`));          // while the bots are still on the server
                const r = await stopR(...a);
                await rec.finish(LAST_REPORT).catch((e) => console.log(`[replay] not kept: ${e.message}`));
                return r;
            };
        }
    } catch (e) { console.log(`[replay] off: ${e.message}`); }
    await replaySettled(S, svc, names, rec);
    // the two-per-bot measure of the work registry, once a second of wall time (TASK-20261125-075; Temps.sample), printed when the service stops
    if (svc.temps && typeof svc.temps.sample === 'function') {
        const iv = setInterval(() => { try { svc.temps.sample(1); } catch (_) { /* a measure only */ } }, 1000); iv.unref();
        const stop0 = svc.stop.bind(svc);
        svc.stop = async (...a) => { clearInterval(iv); const o = svc.temps.over || { seconds: 0, samples: 0, by: {}, how: {}, cellBound: 0 }; console.log(`[temps] over two: ${o.seconds} bot-seconds of ${o.samples} s sampled; by bot ${JSON.stringify(o.by)}; by what was held ${JSON.stringify(o.how)}; cell-bound peak ${o.cellBound}`); return stop0(...a); };
    }
    return { shared, S, svc, seed, difficulty: diff };
}

/**
 * The cause table of src/build/temps.js `table(cells)` over cells already classified ({cause, why} each, the ledger's `classify` answers as the work service's
 * jobDetail gives them): { total, a, b, c, d, why: {'c: unreachable': n ...} }. Kept equal to temps.js by tests/test_t26_build_reads_pure.js.
 */
function tempTable(rs) {
    const t = { total: 0, a: 0, b: 0, c: 0, d: 0, why: {} };
    for (const r of rs) { t.total++; t[r.cause]++; const w = `${r.cause}: ${r.why.replace(/-?\d+/g, '#').replace(/step \S+/, 'step').slice(0, 70)}`; t.why[w] = (t.why[w] || 0) + 1; }
    return t;
}

module.exports = { ...L, ...require('./reads'), serverHas, replaySettled, sleep, clock, strip, WORLD, RUN, CONTROL, PROFILE, TEMP_BLOCK, ruleSpellings, kit, holds, seesSky, onSurface, countDeaths, countMoves, budget, command, reporter, say, open, toolItems, tempTable };
