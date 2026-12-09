'use strict';
// scripts/sim/human_probe.js: a mineflayer client (the production transport, MC_PLATFORM=fabric) on the human Rust server (scripts/sim/human.sh) for
// STAY seconds: keep_alives answered, chunks, positions, the block under it; exit 0 when it stayed connected and saw them (docs/proposed/sim-real/unit-human.md).
//   docker run --rm --network host -v "$PWD":/app -w /app -e MC_PLATFORM=fabric -e MC_VERSION=1.21.1 -e MC_HOST=100.77.246.23 -e MC_PORT=25632 node:20-slim node scripts/sim/human_probe.js
const { createBot } = require('../../src/transport');
const stay = Number(process.env.STAY) || 70;
const bot = createBot({ host: process.env.MC_HOST, port: Number(process.env.MC_PORT), username: process.env.PROBE_NAME || 'HumanProbe' });
const n = { ka: 0, chunks: 0, pos: 0, time: 0 }; const t0 = Date.now(); let ended = null;
bot._client.on('keep_alive', () => n.ka++);
bot._client.on('map_chunk', () => n.chunks++);
bot._client.on('position', () => n.pos++);
bot._client.on('update_time', () => n.time++);
const done = (code, msg) => { if (ended === 'done') return; ended = ended || 'done'; console.log(`[human] ${msg}; ${((Date.now() - t0) / 1000).toFixed(0)} s, keep_alive ${n.ka}, chunks ${n.chunks}, positions ${n.pos}, update_time ${n.time}`); try { bot.quit(); } catch (_) { /* gone */ } setTimeout(() => process.exit(code), 500); };
bot.once('spawn', () => setTimeout(() => {
    const p = bot.entity.position; const below = bot.blockAt(p.offset(0, -1, 0));
    const ok = n.ka >= Math.floor(stay / 15) - 1 && n.chunks > 0 && n.pos > 0;
    done(ok ? 0 : 1, `${ok ? 'PASS' : 'FAIL'} ${bot.version} at ${p.floored()} on ${below && below.name}, game mode ${bot.game.gameMode}, time of day ${bot.time.timeOfDay}`);
}, stay * 1000));
bot.on('kicked', (r) => { ended = 'kicked'; done(1, `FAIL kicked: ${JSON.stringify(r).slice(0, 300)}`); });
bot.on('end', (r) => { if (!ended) { ended = 'end'; done(1, `FAIL connection ended: ${r}`); } });
bot.on('error', (e) => { ended = 'error'; done(1, `FAIL ${e.message}`); });
