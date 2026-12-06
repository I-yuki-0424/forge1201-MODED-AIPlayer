'use strict';
// The game clock of the front end, stepped, not scaled: every 50 / SIM_SPEED ms of wall time it advances one game tick (50 game ms), runs each
// bot's physics poll once and asks serve to tick. Scaling the wall clock instead (src/transport/time_scale.js) let mineflayer's accumulator catch
// up several physics steps inside one poll when the event loop lagged, and the action layer's runner saw one tick for several steps (walks came
// out about 5 ticks short on move_b); a late poll now slows the game instead.
//
// Everything the bot code times runs on this clock, so a run behaves as on a real server at 1x (the bot code reads Date.now() about 400 times:
// watchdogs, claim deadlines, chest waits, planner budgets):
//   - performance.now(): the game clock, exactly 50 ms per tick (mineflayer's physics counts its ticks from it);
//   - Date.now() and `new Date()`: start epoch + game ms + the wall ms since the last step (so a CPU-bound slice or a planner budget still
//     measures CPU time as on the real 1x harness, while idle time follows the game clock), never going back;
//   - setTimeout / setInterval with a delay: due on that same clock, fired in order at the step (or, inside a step, after the wall ms left).
// On wall time stay: the clock's own driver and its sub-step timer, setImmediate and process.nextTick, the pipe to serve, and timers created
// through require('timers/promises') (the bot code uses none). src/transport/time_scale.js keeps scale 1 (GAME_SPEED unset): its waits that
// stretch a budget by the tick rate are already in game time here.
const { performance } = require('perf_hooks');

/**
 * `opts.external` (scripts/sim/front/follow.js): no driver of its own; the clock moves only when `advance(t)` is called with the game time
 * of the server it follows (the Rust host under BOT_RUNTIME=rust), and `external.ref()` / `unref()` stand for the driver's keep-alive.
 */
function install(SPEED, onTick, opts = {}) {
    const real = { now: performance.now.bind(performance), setTimeout: global.setTimeout, clearTimeout: global.clearTimeout, setInterval: global.setInterval, clearInterval: global.clearInterval, Date: global.Date };
    let game = opts.external ? 0 : real.now(), stepAt = real.now(), last = 0;
    // `opts.epoch` (follow.js, SIM_EPOCH_MS): the host's fixed epoch, so the harness's dates are the host's and the same in every run (unit SIMDET)
    const epoch = Number.isFinite(opts.epoch) ? opts.epoch : real.Date.now() - game;
    let timerHook = null;
    // what the harness's T.clock (scripts/t26/clock.js) asks: this process's Date.now and timers are a game clock already
    global.__aipGameClock = { kind: opts.external ? 'host' : 'front', speed: SPEED, real };
    // external: no wall time inside a tick either (the harness's Date.now is the host's game time exactly; unit SIMDET)
    const sub = opts.external ? () => 0 : () => Math.min(49.999, Math.max(0, real.now() - stepAt));
    const vnow = () => game + sub();
    const dateNow = () => { const t = Math.floor(epoch + vnow()); if (t > last) last = t; return last; };
    performance.now = () => game;
    class SimDate extends real.Date { constructor(...a) { if (a.length === 0) super(dateNow()); else super(...a); } static now() { return dateNow(); } }
    global.Date = SimDate;

    // ---- timers: a heap ordered by (due, seq) ----
    const heap = []; const live = new Map(); let seq = 1, refs = 0;
    const less = (a, b) => a.due < b.due || (a.due === b.due && a.seq < b.seq);
    const push = (t) => { heap.push(t); let i = heap.length - 1; while (i > 0) { const p = (i - 1) >> 1; if (!less(heap[i], heap[p])) break; [heap[i], heap[p]] = [heap[p], heap[i]]; i = p; } };
    const pop = () => { const top = heap[0], end = heap.pop(); if (heap.length) { heap[0] = end; let i = 0; for (;;) { const l = 2 * i + 1, r = l + 1; let m = i; if (l < heap.length && less(heap[l], heap[m])) m = l; if (r < heap.length && less(heap[r], heap[m])) m = r; if (m === i) break; [heap[i], heap[m]] = [heap[m], heap[i]]; i = m; } } return top; };
    const polls = new Map(); let nextPoll = 1;
    let driver = null, subTimer = null, subDue = Infinity;
    const keepAlive = () => { if (!driver) return; if (refs > 0 || polls.size > 0) driver.ref(); else driver.unref(); };
    class Handle {
        constructor(t) { this.t = t; }
        ref() { if (!this.t.ref) { this.t.ref = true; if (live.has(this.t.id)) refs++; keepAlive(); } return this; }
        unref() { if (this.t.ref) { this.t.ref = false; if (live.has(this.t.id)) refs--; keepAlive(); } return this; }
        hasRef() { return this.t.ref; }
        refresh() { if (live.has(this.t.id)) { this.t.dead = true; const t = { ...this.t, dead: false, due: vnow() + this.t.ms, seq: seq++ }; live.set(t.id, t); this.t = t; push(t); arm(); } return this; }
        close() { cancel(this); return this; }
        [Symbol.toPrimitive]() { return this.t.id; }
    }
    const add = (fn, ms, args, repeat) => {
        ms = Math.max(1, Number(ms) || 0);
        const t = { id: seq, seq: seq++, due: vnow() + ms, ms, fn, args, repeat, ref: true, dead: false };
        live.set(t.id, t); refs++; push(t); keepAlive(); arm();
        if (timerHook) timerHook();
        return new Handle(t);
    };
    const cancel = (h) => {
        const id = h instanceof Handle ? h.t.id : Number(h);
        const t = live.get(id); if (!t) return false;
        t.dead = true; live.delete(id); if (t.ref) refs--; keepAlive();
        return true;
    };
    /** Fire every timer due by now, in order (a callback's own new timers due by now fire too, as Node's would at the next loop turn). */
    const fire = () => {
        const now = vnow();
        while (heap.length && (heap[0].dead || heap[0].due <= now)) {
            const t = pop();
            if (t.dead) continue;
            if (t.repeat) { const n = { ...t, due: t.due + t.ms, seq: seq++ }; live.set(t.id, n); push(n); } else { live.delete(t.id); if (t.ref) refs--; }
            try { t.fn(...t.args); } catch (e) { process.nextTick(() => { throw e; }); }
        }
        keepAlive(); arm();
    };
    /** A timer due before the next step fires after the wall ms left until it (the sub-step part of the clock). */
    function arm() {
        while (heap.length && heap[0].dead) pop();
        const due = heap.length ? heap[0].due : Infinity;
        if (due >= game + 50 || due >= subDue) return;
        if (subTimer) real.clearTimeout(subTimer);
        subDue = due;
        subTimer = real.setTimeout(() => { subTimer = null; subDue = Infinity; fire(); }, Math.max(0, due - vnow()));
        subTimer.unref();
    }
    global.setTimeout = function setTimeout(fn, ms, ...args) { if (typeof fn !== 'function') return real.setTimeout(fn, ms, ...args); return add(fn, ms, args, false); };
    global.setInterval = function setInterval(fn, ms, ...args) {
        if (typeof fn !== 'function') return real.setInterval(fn, ms, ...args);
        // mineflayer's physics poll runs once per step
        if (fn.name === 'doPhysics') { const id = nextPoll++; polls.set(id, fn); keepAlive(); const h = { front: id, ref() { return h; }, unref() { return h; }, hasRef: () => true, [Symbol.toPrimitive]: () => -id }; return h; }
        return add(fn, ms, args, true);
    };
    global.clearTimeout = global.clearInterval = function clearTimer(h) {
        if (h && h.front) { polls.delete(h.front); keepAlive(); return; }
        if (h instanceof Handle || (typeof h === 'number' && live.has(h))) { cancel(h); return; }
        real.clearTimeout(h);
    };
    const timers = require('timers');
    Object.assign(timers, { setTimeout: global.setTimeout, setInterval: global.setInterval, clearTimeout: global.clearTimeout, clearInterval: global.clearInterval });

    let ticks = 0;
    if (opts.external) {
        // a clock that follows: one jump to the server's time t (the timers due by then fire in order), no physics polls (the bots are elsewhere)
        stepAt = real.now();
        driver = opts.external; keepAlive();
        const advance = (t) => { if (!(t > game)) return; game = t; stepAt = real.now(); ticks++; fire(); const n = ticks; setImmediate(() => onTick(n)); };
        const nextDue = () => { while (heap.length && heap[0].dead) pop(); return heap.length ? heap[0].due : null; };
        return { get ticks() { return ticks; }, get game() { return game; }, vnow, real, advance, nextDue, keepAlive, onTimer: (fn) => { timerHook = fn; } };
    }
    driver = real.setInterval(() => {
        game += 50; stepAt = real.now(); ticks++;
        for (const fn of [...polls.values()]) { try { fn(); } catch (e) { console.error('[front] physics poll', e && e.message); } }
        fire();
        // the server's tick comes after what the clients did on this step: their physics packets (sent in the poll) and what the bot code
        // sends when it wakes on the poll's physicsTick (promise continuations: a click, a dig, a hotbar key). On a real server the client's
        // packets are handled between ticks and the next tick (ChunkHolder.broadcastChanges, broadcastChanges of the menu, the acknowledgement)
        // follows within the tick period, before the client's next poll (r085 place_b: the chunk's block change 1-13 ms after the click's
        // two block updates in 20 of 22 placements, ServerReplay timestamps at 60 tps); ticking before those continuations put every answer a tick late.
        const n = ticks;
        setImmediate(() => onTick(n));
    }, Math.max(1, 50 / SPEED));
    keepAlive();
    return { get ticks() { return ticks; }, vnow, real };
}

module.exports = { install };
