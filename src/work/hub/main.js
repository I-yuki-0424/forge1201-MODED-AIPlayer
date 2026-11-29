'use strict';
// Starts the one console from the environment: the worlds (HUB_WORLDS = JSON array of {id, label, url}, or HUB_WORLDS_FILE), Cloudflare Access (public name), the shared CI and snapshot folders, the listener.
const fs = require('fs');
const path = require('path');
const { Access } = require('../web/access');
const { createHub } = require('./server');

function worldsOf(env) {
    const text = env.HUB_WORLDS || (env.HUB_WORLDS_FILE ? fs.readFileSync(env.HUB_WORLDS_FILE, 'utf8') : '');
    let w; try { w = JSON.parse(text); } catch (_) { throw new Error('HUB_WORLDS (or HUB_WORLDS_FILE) must be a JSON array of {id, label, url}'); }
    return w;
}

async function main(env = process.env) {
    const worlds = worldsOf(env);
    const access = env.CF_ACCESS_TEAM && env.CF_ACCESS_AUD ? new Access({ team: env.CF_ACCESS_TEAM, aud: env.CF_ACCESS_AUD, emails: (env.WORK_ALLOWED_EMAILS || '').split(',').map((s) => s.trim()).filter(Boolean) }) : null;
    if (env.WORK_PUBLIC_HOST && !access) { console.error('WORK_PUBLIC_HOST needs CF_ACCESS_TEAM and CF_ACCESS_AUD: refusing to serve the public name without Access'); process.exit(1); }
    const { server } = createHub({
        worlds, access, publicHost: env.WORK_PUBLIC_HOST || null, allowedHosts: (env.WORK_ALLOWED_HOSTS || '').split(',').map((s) => s.trim().toLowerCase()).filter(Boolean),
        stuckDir: env.WORK_STUCK_DIR ? path.resolve(env.WORK_STUCK_DIR) : null, ciDir: env.WORK_CI_DIR ? path.resolve(env.WORK_CI_DIR) : null,
    });
    const bind = env.WORK_BIND || '127.0.0.1', port = Number(env.WORK_PORT) || 3020;
    server.listen(port, bind, () => console.log(`[hub] http://${bind}:${port}  worlds ${worlds.map((w) => `${w.id}=${w.url}`).join(' ')}  no token (network / Access)`));
    const down = () => { server.close(); process.exit(0); };
    process.on('SIGTERM', down); process.on('SIGINT', down);
}

module.exports = { main, worldsOf };
