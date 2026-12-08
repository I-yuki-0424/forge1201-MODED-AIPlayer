'use strict';
// The harness's game clock, T.clock (docs/proposed/bot-rust/harness-clock.md; TASK-20261201-087, BOT-RUST-v1 section 8; L16). Test code.
// A wait of the harness that means "let the world and the bots go on for a while" is game time; a wait that protects against a hung process
// (an outer limit, a connect, an RCON timeout) is wall time. This is the clock of the first kind, the same calls on every backend:
//   - on the simulator the process's own clock IS the game clock: scripts/sim/front.js (BOT_RUNTIME=js, one process with the bots) and
//     scripts/sim/front/follow.js (BOT_RUNTIME=rust, the host's clock) put Date.now and the timers on it; `sleep` is a timer, `now` Date.now.
//     There the game runs as fast as the CPU allows while the harness only waits (follow), so a converted wait costs no wall time of its own.
//   - on a real server the clock follows the server's world age as the bots receive it (JS: update_time every 20 ticks; Rust: the mirror's
//     views), interpolated at the measured rate between updates. A real server paces itself, so nothing gets faster here; a wait keeps its
//     wall time as a floor (the T26 speeds of SPEED-v1 were validated with these waits in wall time, and the real-time parts of a world
//     (chunks sent, logins, RCON) do not scale with the tick rate) and gets the game time it names as a second floor: on a server that
//     falls behind (fewer ticks than wall time promised) the wait lasts until the game time has passed, so the bots get what it promised.
//     A server whose world age stands still for STILL_MS of wall (`tick freeze`, as container_b sets up its containers) gives no game time to wait
//     for: the wait ends at its wall floor, as before the game clock. A guard of ten times the wait + 30 s of wall time ends it in any case.

const realSleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Wall ms without a change of the world age after which the game counts as standing still (a 1x server updates it every second). */
const STILL_MS = 5000;

/** The world age (ticks) a service's bots report: the largest of the online ones (null when none has it yet). */
function ageOf(svc) {
    let best = null;
    if (!svc || !svc.bots) return null;
    for (const r of svc.bots.values()) {
        const a = r && r.bot && r.bot.time ? Number(r.bot.time.age) : NaN;
        if (Number.isFinite(a) && a > 0 && (best === null || a > best)) best = a;
    }
    return best;
}

/**
 * A clock over a real server. `source()` -> world age in ticks or null; `wall()` -> wall ms. now() is game ms (age x 50, interpolated at the
 * measured rate between updates, never more than one update period (1000 game ms) ahead of the last update, never going back).
 */
function serverClock(source, { wall = () => Date.now(), rate0 = () => 1 } = {}) {
    let last = null, first = null, out = -Infinity, wallBase = null;
    const sample = () => {
        const a = source(), w = wall();
        if (a === null || a === undefined || !Number.isFinite(a)) return;
        if (!last || a !== last.age) { last = { age: a, w }; if (!first || a < first.age) first = { age: a, w }; }
    };
    const rate = () => {
        if (first && last && last.w - first.w >= 2000 && last.age > first.age) return Math.max(0.05, Math.min(20, ((last.age - first.age) * 50) / (last.w - first.w)));
        return Math.max(0.05, Math.min(20, Number(rate0()) || 1));
    };
    const now = () => {
        sample();
        let t;
        if (!last) { if (wallBase === null) wallBase = wall(); t = wall() - wallBase; } else t = last.age * 50 + Math.min(1000, (wall() - last.w) * rate());
        if (t > out) out = t;
        return out;
    };
    /** Wall ms since the world age last changed (0 before any age: then the clock is wall time anyway). */
    const stillMs = () => { sample(); return last ? wall() - last.w : 0; };
    return { kind: 'server', now, rate, sample, stillMs, get hasGame() { return !!last; } };
}

/**
 * T.clock: `now()` game ms, `sleep(ms)` ms of game time (see the head of this file), `kind` 'front' | 'host' | 'server'. `attach(svc)` gives a server clock its source
 * (lib.js open() does it); before that, and when no bot reports an age, a server clock is wall time.
 */
function makeClock({ wall = () => Date.now(), wait = realSleep, rate0 = null, log = (m) => console.log(m) } = {}) {
    const g = global.__aipGameClock;
    if (g) {
        const c = { kind: g.kind, now: () => Date.now(), wall: () => g.real.Date.now(), sleep: (ms) => realSleep(Math.max(0, Number(ms) || 0)), attach() {}, guards: 0 };
        c.limit = (ms, opts) => limitOn(c, ms, opts);
        // this process's timers are the game clock already: one timer, cleared when `p` settles (the grants are those of a plain setTimeout race)
        c.timeout = async (p, ms, value) => { let t; try { return await Promise.race([p, new Promise((res) => { t = setTimeout(() => res(value), ms); })]); } finally { clearTimeout(t); } };
        return c;
    }
    let svc = null;
    const scale = rate0 || (() => { try { return require('../../src/transport/time_scale').scale; } catch (_) { return 1; } });
    const sc = serverClock(() => ageOf(svc), { wall, rate0: scale });
    const c = {
        kind: 'server', guards: 0, still: 0, now: sc.now, rate: sc.rate, wall,
        limit: (ms, opts) => limitOn(c, ms, opts),
        attach(s) { svc = s; sc.sample(); },
        async sleep(ms) {
            ms = Math.max(0, Number(ms) || 0);
            const w0 = wall(), g0 = sc.now(), guard = ms * 10 + 30000;
            for (;;) {
                const dw = wall() - w0, dg = sc.now() - g0;
                if (dw >= ms && dg >= ms) return;
                // the game stands still (tick freeze): no game time will come, the wall floor is the wait
                if (dw >= ms && sc.stillMs() >= STILL_MS) { if (!c.still++) log(`[t26 clock] the world age stands still (${Math.round(sc.stillMs())} wall ms): waits end at their wall time`); return; }
                if (dw >= guard) { c.guards++; log(`[t26 clock] a ${ms} ms wait ended by its wall guard: ${Math.round(dg)} game ms passed in ${dw} wall ms`); return; }
                await wait(Math.max(1, Math.min(100, dw < ms ? ms - dw : 100)));
            }
        },
    };
    /** `p`, or `value` once `ms` of game time passed (`limit`: wall time `ms` as the guard), whichever comes first. */
    c.timeout = async (p, ms, value) => {
        const lim = c.limit(ms); let done = false;
        const watch = (async () => { while (!done && !lim.over()) await wait(Math.max(1, Math.min(1000, lim.left()))); return value; })();
        try { return await Promise.race([p, watch]); } finally { done = true; }
    };
    return c;
}

/**
 * A test's time limit in GAME time (TASK-20261208-094, unit clock: TOTAL_MIN, WRAP_MIN, LIMIT_MIN ...), the same on every backend: `over()` once `ms` of the
 * clock's game time have passed since the limit was made, or `guardMs` of real wall time (default `ms`: never longer than the limit at 1x; lib.js `budget` does the
 * same with the world age). On the simulator the game time is the host's and the guard the process's real clock (front/clock.js keeps it), so no limit there
 * depends on how fast the machine ran; on a real server at k x the limit comes k times sooner in wall time and gives the bots the same game time.
 * `gameMs()` / `wallMs()`: what has passed. Reads only: no timer, no request (a simulated run's grants stay as they were).
 */
function limitOn(c, ms, { guardMs = ms } = {}) {
    const g0 = c.now(), w0 = c.wall();
    const gameMs = () => c.now() - g0, wallMs = () => c.wall() - w0;
    return { ms, gameMs, wallMs, over: () => gameMs() >= ms || wallMs() >= guardMs, left: () => Math.max(0, ms - gameMs()) };
}

module.exports = { makeClock, serverClock, ageOf, limitOn, STILL_MS };
