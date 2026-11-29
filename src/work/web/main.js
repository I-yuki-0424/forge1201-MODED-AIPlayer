'use strict';
// Starts the console from the environment (docs/implemented/WORK-CONSOLE-v1.md): service, Cloudflare Access, listener.
const fs = require('fs');
const path = require('path');
const { WorkService } = require('../service');
const { Access } = require('./access');
const { createConsole } = require('./server');
const watchdog = require('../service/watchdog');
const { HarnessFeed } = require('../../debug/harness_feed');

/** Table of the bots' registry -> (name) -> bool, from BOT_MOD_TABLE (the same file the handshake uses). */
function knownFromTable(file) {
    try {
        const t = JSON.parse(fs.readFileSync(file, 'utf8')), set = new Set(t.blocks.map((b) => b.name));
        return (n) => set.has(n.includes(':') ? n : `minecraft:${n}`);
    } catch (_) { return null; }
}

async function main() {
    const env = process.env, dataDir = path.resolve(env.WORK_DATA || path.join(__dirname, '..', '..', '..', 'data', 'work'));
    const table = env.BOT_MOD_TABLE || path.join(__dirname, '..', '..', '..', 'modpack', 'forgeaip-create.registry.json');
    let kit; try { kit = env.WORK_KIT ? JSON.parse(env.WORK_KIT) : undefined; } catch (_) { console.error('WORK_KIT is not JSON; default kit used'); }
    const service = new WorkService({
        dataDir, worldDir: env.WORK_WORLD || null, host: env.MC_HOST || 'localhost', port: Number(env.MC_PORT) || 25565, known: knownFromTable(table), kit,
        maxBots: Number(env.WORK_MAX_BOTS) || 24,
        rcon: env.RCON_PASSWORD ? { host: env.RCON_HOST || env.MC_HOST || 'localhost', port: Number(env.RCON_PORT) || 25575, password: env.RCON_PASSWORD } : null,
    });
    await service.restore();
    // the bots of a test harness on this world (another process): listed read-only, their brain events merged (src/debug/harness_feed.js; console.sh test N mounts the folder read-only)
    if (env.WORK_HARNESS_DIR) service.harness = new HarnessFeed({ dir: path.resolve(env.WORK_HARNESS_DIR) });
    const access = env.CF_ACCESS_TEAM && env.CF_ACCESS_AUD ? new Access({ team: env.CF_ACCESS_TEAM, aud: env.CF_ACCESS_AUD, emails: (env.WORK_ALLOWED_EMAILS || '').split(',').map((s) => s.trim()).filter(Boolean) }) : null;
    if (env.WORK_PUBLIC_HOST && !access) { console.error('WORK_PUBLIC_HOST needs CF_ACCESS_TEAM and CF_ACCESS_AUD: refusing to serve the public name without Access'); process.exit(1); }
    // the game's pictures for the inventory: the client jar of the server's version (WORK_MC_VERSION, else the version the bots connected with), cached in WORK_ASSETS
    const { AssetStore } = require('./assets/store');
    const assets = new AssetStore({ root: path.resolve(env.WORK_ASSETS || path.join(dataDir, 'assets')), version: () => env.WORK_MC_VERSION || ([...service.bots.values()].find((r) => r.bot && r.bot.version) || { bot: {} }).bot.version || null });
    const { server } = createConsole({ service, access, assets, stuckDir: path.resolve(env.WORK_STUCK_DIR || path.join(dataDir, 'stuck')), ciDir: path.resolve(env.WORK_CI_DIR || path.join(dataDir, 'ci')), publicHost: env.WORK_PUBLIC_HOST || null, allowedHosts: (env.WORK_ALLOWED_HOSTS || '').split(',').map((s) => s.trim().toLowerCase()).filter(Boolean) });
    const bind = env.WORK_BIND || '127.0.0.1', port = Number(env.WORK_PORT) || 3020;
    server.listen(port, bind, () => console.log(`[console] http://${bind}:${port}  server ${service.o.host}:${service.o.port}  table ${service.known ? table : 'none (vanilla names only)'}  rcon ${service.o.rcon ? 'on' : 'off'}  no token (network / Access)`));
    // A loop that never yields would freeze every bot at once (2026-11-09): a second thread notices, writes where it was and kills the process; the container restarts it.
    const wd = watchdog.start({ dir: dataDir, limitMs: (env.WORK_WATCHDOG_S === undefined ? 25 : Number(env.WORK_WATCHDOG_S)) * 1000 });
    if (wd) { const ok = setTimeout(() => watchdog.forget(dataDir), 10 * 60 * 1000); ok.unref(); }       // ten quiet minutes: the freezes are forgotten
    const down = async () => { server.close(); await service.stop(); process.exit(0); };
    process.on('SIGTERM', down); process.on('SIGINT', down);
}

module.exports = { main, knownFromTable };
