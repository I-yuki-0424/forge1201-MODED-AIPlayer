'use strict';
// The JS harness's clock for BOT_RUNTIME=rust on the simulator (docs/proposed/bot-rust/sim.md): loaded with `node --require` in place of
// scripts/sim/front.js. The bots and the server run in the Rust host (`aipbot sim serve`, its game clock at SIM_SPEED times wall time);
// this puts the test script's own Date.now, performance.now and timers on a clock SIM_SPEED times faster than wall time too
// (scripts/sim/front/clock.js, the same as on the JS front end), so its polls, settle waits and wall-minute budgets mean the same game
// time as on front.js. The two clocks are not one: when the host falls behind its pace, this clock runs on (the host logs it).
const SPEED = Math.max(1, Math.min(50, Number(process.env.SIM_SPEED || 20)));
// A fixed epoch (SIM_EPOCH_MS, unit SIMDET) makes the harness's random ids repeatable too (unit SIMDET2): crypto.randomUUID is a hash of
// the epoch, the seed and a counter. place_c's sharing bot names its Syncmatica placement with one (src/transport/syncmatica.js share),
// and the id travels in the packets (register_metadata, send_litematic, ...): a new one every run changed the run's fingerprint.
if (Number(process.env.SIM_EPOCH_MS) > 0) {
    const crypto = require('crypto');
    let n = 0;
    crypto.randomUUID = function randomUUID() {
        const b = crypto.createHash('sha256').update(`simdet:${process.env.SIM_EPOCH_MS}:${process.env.SIM_SEED || ''}:${++n}`).digest();
        b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
        const h = b.toString('hex', 0, 16);
        return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
    };
}
// SIM_PACE=follow (scripts/sim/front/follow.js, docs/proposed/bot-rust/harness-clock.md): one clock, the host's; the game runs unpaced
// while the harness only waits. The host must run with the same SIM_PACE (aipbot sim serve reads it).
if (process.env.SIM_PACE === 'follow' && process.env.AIPBOT_SOCKET) {
    require('../sim/front/follow').follow({ socket: process.env.AIPBOT_SOCKET, speed: SPEED });
    console.log(`[sim-clock] harness clock = the host's game clock (SIM_PACE=follow, x${SPEED} while the harness acts)`);
} else {
    require('../sim/front/clock').install(SPEED, () => {});
    console.log(`[sim-clock] harness clock x${SPEED} (BOT_RUNTIME=rust on the simulator)`);
}
