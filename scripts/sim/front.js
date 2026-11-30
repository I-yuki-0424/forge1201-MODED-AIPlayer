'use strict';
// The packet front end, prototype (TASK-20261125-078, docs/implemented/SIM-PARITY-v1.md section 6, backend B): the REAL bot code (mineflayer, the action layer,
// the work layer) runs against a server that lives in this process. Loaded with `node --require` before anything else, it
//   - hands every mineflayer bot a fake protocol client (`createBot({client})`): packets go in and out as objects, no socket, no codec;
//   - answers RCON (src/rl/rcon.js Rcon) with the handful of commands the harness and play.js use;
//   - keeps the players (positions, packs, the click on a slot) and hands the world to `forgeaip-sim serve` (Rust, tools/sim/src/serve.rs): the world
//     of a server's region files (REGIONS=<dir>, SIM_SPAWN=x,y,z the world spawn) or of a recorded run (TRACE=<dir>), digging at >= 70 % of the
//     break time with the tool's drop (straight into the pack: the test worlds' auto-pickup), placement states from the click and the look,
//     supports, water, falling blocks, and the harness's world commands (setblock, fill, clone, execute if/unless block(s)).
//   - runs the clocks SIM_SPEED times faster (performance.now and the physics poll, as src/transport/time_scale.js does up to 10x).
// What it does not have (the list in the doc): entities other than the players (item drops, mobs), fluids over time, light, hunger, containers,
// two-block placements (doors, beds: the lower half only), redstone.
//   node --require ./scripts/sim/record.js --require ./scripts/sim/front.js scripts/sim/play.js  with TRACE=<run> CAPTURE=<capture.jsonl> SIM_SPEED=20
// The modules are in scripts/sim/front/ (common, serve, items, server, client, install); this file is the `--require` entry.
const { install } = require('./front/install');
const { Server } = require('./front/server');
const { Serve } = require('./front/serve');
const { FakeClient } = require('./front/client');
const { stats } = require('./front/common');
const { itemFrom } = require('./front/items');

module.exports = { install, Server, Serve, FakeClient, stats, itemFrom };
if (module.parent && module.parent.id === 'internal/preload') module.exports.server = install();
