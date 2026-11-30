'use strict';
// The packet front end (TASK-20261125-078, TASK-20261130-085; docs/implemented/SIM-PARITY-v1.md section 7, docs/proposed/SIM-SERVER-v1.md): the REAL
// bot code (mineflayer, the action layer, the work layer) runs against the game server forgeaip-sim serve (Rust, tools/sim/src/serve/), which owns
// all game state: the world (a server's region files, REGIONS=<dir> SIM_SPAWN=x,y,z, or a recorded run, TRACE=<dir>), block entities, players with
// their inventories, menus and health, the game clock. Loaded with `node --require` before anything else, this file
//   - hands every mineflayer bot a fake protocol client (`createBot({client})`): packets go in and out as objects, no socket, no codec, and each
//     packet becomes a request to serve (front/server.js, the packet adapter);
//   - answers RCON (src/rl/rcon.js Rcon) by passing the command to serve;
//   - steps the game clock SIM_SPEED times faster than wall time, with Date.now, performance.now and the timers on it (front/clock.js).
// serve runs fluids, item entities, redstone and pistons, crafting and furnaces; the front end adds the Syncmatica server (front/syncmatica.js).
// Not modelled yet (docs/proposed/SIM-SERVER-v1.md): mobs, light beyond the sky test, hunger, hoppers.
// Modules: front/common.js, serve.js, items.js, server.js, client.js, clock.js, install.js, syncmatica.js.
//   node --require ./scripts/sim/record.js --require ./scripts/sim/front.js scripts/sim/play.js  with TRACE=<run> CAPTURE=<capture.jsonl> SIM_SPEED=20
const { install } = require('./front/install');
const { Server } = require('./front/server');
const { Serve } = require('./front/serve');
const { FakeClient } = require('./front/client');
const { stats } = require('./front/common');
const { itemFrom } = require('./front/items');

module.exports = { install, Server, Serve, FakeClient, stats, itemFrom };
if (module.parent && module.parent.id === 'internal/preload') module.exports.server = install();
