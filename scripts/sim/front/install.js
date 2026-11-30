'use strict';
// Installation: the stepped game clock, mineflayer's createBot and the RCON class replaced.
const path = require('path');
const { ROOT, VERSION, SPEED, stats } = require('./common');
const { Server } = require('./server');
const { FakeClient } = require('./client');

function install() {
    const server = new Server();
    server.start();
    server.loadCapture(process.env.CAPTURE || `/out/simrec/capture-${VERSION}.jsonl`);
    // One game clock for every bot, stepped, not scaled: every 50 / SPEED ms of wall time it advances exactly one tick (performance.now + 50 ms) and runs each
    // bot's physics poll once. Scaling the wall clock instead (time_scale.js) let mineflayer's accumulator catch up several physics steps in one poll when the
    // event loop lagged, and the action layer's runner, which counts 'physicsTick' events between its awaits, saw one tick for several steps: walks
    // measured about 5 ticks short on move_b (mvb-r1 traces: one jump arc of four steps inside one counted tick). A late poll now slows the game instead.
    const { performance } = require('perf_hooks');
    let virtual = performance.now();
    performance.now = () => virtual;
    const si = global.setInterval, ci = global.clearInterval;
    const polls = new Map(); let nextPoll = 1;
    let ticks = 0;
    si.call(global, () => {
        virtual += 50; ticks++;
        for (const fn of [...polls.values()]) { try { fn(); } catch (e) { console.error('[front] physics poll', e && e.message); } }
        server.delayed();
        // the world clocks of serve (falling blocks landing) on the same game clock, one request per 5 ticks
        if (ticks % 5 === 0 && server.serve.info) server.serve.ask({ op: 'tick', n: 5 }).then((j) => server.apply(j.changes));
    }, Math.max(1, 50 / SPEED));
    global.setInterval = function stepped(fn, ms, ...rest) {
        if (fn && fn.name === 'doPhysics') { const h = { front: nextPoll++ }; polls.set(h.front, fn); return h; }
        return si.call(this, fn, ms, ...rest);
    };
    global.clearInterval = function (h) { if (h && h.front) { polls.delete(h.front); return; } return ci.call(this, h); };
    const ts = require(path.join(ROOT, 'src/transport/time_scale.js'));
    ts.setTimeScale = () => SPEED;                                                     // the transport's own scaling is this one
    // every bot gets a fake client
    const mineflayer = require('mineflayer');
    const create = mineflayer.createBot;
    mineflayer.createBot = (o = {}) => create({ ...o, version: VERSION, client: new FakeClient(server, o.username || 'Player') });
    // RCON answered here
    const rconMod = require(path.join(ROOT, 'src/rl/rcon.js'));
    rconMod.Rcon = class FakeRcon { constructor() {} async connect() { await server.serve.ready; return this; } async command(c) { return server.rcon(c); } end() {} close() {} };
    process.on('exit', () => { console.log(`[front] ${JSON.stringify(stats)}`); server.serve.close(); });
    console.log(`[front] in-process server for ${VERSION}, clocks x${SPEED}`);
    return server;
}

module.exports = { install };
