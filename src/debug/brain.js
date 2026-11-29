'use strict';
// The behaviour trace of the bots (owner 2026-11-29: "router selection, inference load and the experts' results, on the console"). One per process (every world's console is its own process, so one per world).
//   events      what was decided and what came of it: the router's decisions and steps, every walker / expert call and its result, the pit expert's station choice. A ring of the last RING events, newest last.
//   aggregates  per kind/name: calls, ok, failures by reason, time (mean, p95 of the last 256, max), calls per minute
//   inference   the time the learned policies spend computing (move3's MLP, the route policy, the pit scoring network): calls, ms, the share of the last minute's wall time, p95 of one call
//   process     CPU, memory and the event loop's delay (the load the bots put on the console's one thread)
// Cost: an event is one object push and a few additions; inference is two hrtime reads per policy call. BRAIN_TRACE=0 turns the events off (the aggregates of inference stay: they are the load figure).
// Never throws: a trace must not stop a bot. Pure bookkeeping; nothing here decides anything.
const { monitorEventLoopDelay } = require('perf_hooks');

const RING = 2000, SAMPLES = 256, WINDOW_MS = 60000, DETAIL_MAX = 700;
let seq = 0, on = process.env.BRAIN_TRACE !== '0';
const ring = [], per = new Map(), inf = new Map(), lastByBot = new Map(), taps = new Set();
const started = Date.now();
const LOOP_RES = 20;              // the histogram's timer resolution: every reading carries it (an idle loop reads about 20 ms), so it is taken off
let loop = null; try { loop = monitorEventLoopDelay({ resolution: LOOP_RES }); loop.enable(); } catch (_) { loop = null; }
const lag = (ns) => Math.max(0, r1(ns / 1e6 - LOOP_RES));
let cpuLast = { at: Date.now(), cpu: process.cpuUsage() };

/** A detail object as a short, JSON-safe copy (the page shows it as text). */
function clip(d) {
    if (d === undefined || d === null) return null;
    try { const s = JSON.stringify(d); return s.length <= DETAIL_MAX ? JSON.parse(s) : { truncated: s.slice(0, DETAIL_MAX) }; } catch (_) { return null; }
}
const mean = (a) => (a.length ? a.reduce((x, y) => x + y, 0) / a.length : 0);
const p95 = (a) => { if (!a.length) return 0; const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.floor(s.length * 0.95))]; };
const r1 = (x) => Math.round(x * 10) / 10;

/**
 * One event. e: { kind: 'router' | 'expert', name, bot?, ok, reason?, ms?, cid?, detail? }. `skip: true` is a refusal (the expert declined the case: not a failure).
 * o.src / o.t: an event of another process (a test harness, src/debug/harness_feed.js) with its own time; it is tagged `src` and not passed to the taps.
 */
function record(e, o = {}) {
    try {
        const ms = Number.isFinite(e.ms) ? e.ms : 0, key = `${e.kind}/${e.name}`, t = Number.isFinite(o.t) ? o.t : Date.now();
        let s = per.get(key); if (!s) per.set(key, s = { kind: e.kind, name: e.name, n: 0, ok: 0, skip: 0, fail: {}, ms: 0, max: 0, samples: [], first: t, last: t });
        s.n++; s.last = t; s.ms += ms; s.max = Math.max(s.max, ms); s.samples.push(ms); if (s.samples.length > SAMPLES) s.samples.shift();
        if (e.skip) s.skip++; else if (e.ok) s.ok++; else { const k = e.reason || 'unknown'; s.fail[k] = (s.fail[k] || 0) + 1; }
        if (!on) return;
        const ev = { seq: ++seq, t, kind: e.kind, name: e.name, bot: e.bot || null, ok: !!e.ok, skip: !!e.skip, reason: e.reason || null, ms: r1(ms), cid: e.cid || null, detail: clip(e.detail), src: o.src || null };
        ring.push(ev); if (ring.length > RING) ring.shift();
        if (ev.bot && !(lastByBot.has(ev.bot) && lastByBot.get(ev.bot).t > t)) lastByBot.set(ev.bot, ev);
        if (!o.src) for (const f of taps) { try { f(ev); } catch (_) { /* a listener must not stop a bot */ } }
    } catch (_) { /* a trace must not stop a bot */ }
}

/** One policy call of `ms` milliseconds (model: 'move3' | 'route' | 'pit'). */
function infer(model, ms) {
    try {
        let s = inf.get(model); if (!s) inf.set(model, s = { calls: 0, ms: 0, max: 0, recent: [] });
        s.calls++; s.ms += ms; s.max = Math.max(s.max, ms);
        const t = Date.now(); s.recent.push([t, ms]);
        if (s.recent.length > 4000 || (s.recent.length % 512 === 0)) { const from = t - WINDOW_MS; while (s.recent.length && s.recent[0][0] < from) s.recent.shift(); }
    } catch (_) { /* never */ }
}

/** `fn` that reports its own run time as inference of `model`. */
function wrap(model, fn) {
    return function wrapped(...a) {
        const t = process.hrtime.bigint();
        try { return fn.apply(this, a); } finally { infer(model, Number(process.hrtime.bigint() - t) / 1e6); }
    };
}

/** Events after `since` (a seq), newest last, filtered: { bot, kind, name, bad (only failures), cid, src (null: this process's own when a cid is asked, a cid is only unique per process) }, at most `limit`. */
function events({ since = 0, bot = null, kind = null, name = null, bad = false, cid = null, src = null, limit = 300 } = {}) {
    const out = [];
    for (let i = ring.length - 1; i >= 0 && out.length < limit; i--) {
        const e = ring[i];
        if (e.seq <= since) break;
        if (bot && e.bot !== bot) continue; if (kind && e.kind !== kind) continue; if (name && e.name !== name && !String(e.name).startsWith(`${name}:`)) continue;
        if (bad && (e.ok || e.skip)) continue; if (cid && (e.cid !== cid || e.src !== src)) continue; if (src && e.src !== src) continue;
        out.push(e);
    }
    return out.reverse();
}

/** The aggregates, the inference load and the process load. */
function stats() {
    const t = Date.now(), up = Math.max(1, t - started);
    const experts = [...per.values()].map((s) => ({
        kind: s.kind, name: s.name, calls: s.n, ok: s.ok, skipped: s.skip, failed: s.n - s.ok - s.skip, fail: s.fail,
        meanMs: r1(s.n ? s.ms / s.n : 0), p95Ms: r1(p95(s.samples)), maxMs: r1(s.max), totalMs: Math.round(s.ms), perMin: r1(s.n / (up / 60000)), lastAgoS: Math.round((t - s.last) / 1000),
    })).sort((a, b) => (a.kind === b.kind ? b.calls - a.calls : a.kind < b.kind ? -1 : 1));
    const inference = [...inf.entries()].map(([model, s]) => {
        const from = t - WINDOW_MS, w = s.recent.filter((r) => r[0] >= from), ms = w.reduce((x, r) => x + r[1], 0), win = Math.min(WINDOW_MS, up);
        return { model, calls: s.calls, totalMs: Math.round(s.ms), meanMs: r1(s.calls ? s.ms / s.calls : 0), maxMs: r1(s.max), lastMin: { calls: w.length, ms: Math.round(ms), p95Ms: r1(p95(w.map((r) => r[1]))), shareOfWallPct: r1(100 * ms / win) } };
    });
    const cpu = process.cpuUsage(), dt = Math.max(1, t - cpuLast.at), used = (cpu.user - cpuLast.cpu.user + cpu.system - cpuLast.cpu.system) / 1000;
    const cpuPct = dt >= 500 ? r1(100 * used / dt) : null; if (dt >= 500) cpuLast = { at: t, cpu };
    const m = process.memoryUsage();
    const proc = { uptimeS: Math.round(up / 1000), cpuPct, rssMB: Math.round(m.rss / 1048576), heapMB: Math.round(m.heapUsed / 1048576), loopMeanMs: loop ? lag(loop.mean) : null, loopP99Ms: loop ? lag(loop.percentile(99)) : null, loopMaxMs: loop ? lag(loop.max) : null };
    if (loop) loop.reset();
    return { process: proc, experts, inference };
}

/** The last decision of each bot (what it was last seen doing in the stack). */
function lastDecisions() { return [...lastByBot.values()].sort((a, b) => b.t - a.t); }

/** An event of another process (validated by the caller), tagged `src`, at its own time. */
const ingest = (e, src) => record(e, { t: e.t, src });
/** `fn(ev)` for every event of this process (the harness writes them to its feed); returns the function that removes it. */
const tap = (fn) => { taps.add(fn); return () => taps.delete(fn); };

const reset = () => { ring.length = 0; per.clear(); inf.clear(); lastByBot.clear(); taps.clear(); seq = 0; };
const setOn = (v) => { on = !!v; };
const head = () => seq;

module.exports = { record, ingest, tap, infer, wrap, events, stats, lastDecisions, reset, setOn, head, RING };
