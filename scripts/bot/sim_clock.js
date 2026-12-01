'use strict';
// The JS harness's clock for BOT_RUNTIME=rust on the simulator (docs/proposed/bot-rust/sim.md): loaded with `node --require` in place of
// scripts/sim/front.js. The bots and the server run in the Rust host (`aipbot sim serve`, its game clock at SIM_SPEED times wall time);
// this puts the test script's own Date.now, performance.now and timers on a clock SIM_SPEED times faster than wall time too
// (scripts/sim/front/clock.js, the same as on the JS front end), so its polls, settle waits and wall-minute budgets mean the same game
// time as on front.js. The two clocks are not one: when the host falls behind its pace, this clock runs on (the host logs it).
const SPEED = Math.max(1, Math.min(50, Number(process.env.SIM_SPEED || 20)));
require('../sim/front/clock').install(SPEED, () => {});
console.log(`[sim-clock] harness clock x${SPEED} (BOT_RUNTIME=rust on the simulator)`);
