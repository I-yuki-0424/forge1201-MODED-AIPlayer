'use strict';
// Installation: the game clock (./clock.js), mineflayer's createBot with a fake client per bot, the RCON class answered by serve.
const path = require('path');
const { ROOT, VERSION, SPEED, stats } = require('./common');
const { Server } = require('./server');
const { FakeClient } = require('./client');

function install() {
    const server = new Server();
    server.loadCapture(process.env.CAPTURE || `/out/simrec/capture-${VERSION}.jsonl`);
    server.start();
    // serve's game tick on every step of the clock (posted: its answer, block changes and packets, is delivered when it comes)
    require('./clock').install(SPEED, () => { if (server.serve.info) server.serve.post({ op: 'tick' }); });
    // the client's clock scale stays 1: the waits time_scale.js stretches by the tick rate are game time already (GAME_SPEED must be unset)
    if (process.env.GAME_SPEED && Number(process.env.GAME_SPEED) !== 1) console.warn('[front] GAME_SPEED is ignored on the front end (its clock is the game clock)');
    delete process.env.GAME_SPEED;
    require(path.join(ROOT, 'src/transport/time_scale.js'));
    // every bot gets a fake client
    const mineflayer = require('mineflayer');
    const create = mineflayer.createBot;
    mineflayer.createBot = (o = {}) => create({ ...o, version: VERSION, client: new FakeClient(server, o.username || 'Player') });
    // RCON answered by serve
    const rconMod = require(path.join(ROOT, 'src/rl/rcon.js'));
    rconMod.Rcon = class FakeRcon { constructor() {} async connect() { await server.serve.ready; return this; } async command(c) { return server.rcon(c); } end() {} close() {} };
    process.on('exit', () => { console.log(`[front] ${JSON.stringify(stats)}`); server.serve.close(); });
    console.log(`[front] in-process server for ${VERSION}, clocks x${SPEED}`);
    return server;
}

module.exports = { install };
