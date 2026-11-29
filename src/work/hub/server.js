'use strict';
// The one console (owner 2026-11-29): the page, the CI and Snapshots data, and a reverse proxy to the per-world consoles, switched by the world's name in the path.
//   GET  /                      the page (public/work), the same files a world console serves
//   GET  /api/worlds            the worlds and whether each answers: kind, slot, game address, containers, bots, jobs, process / inference / game-server load (cached a few seconds)
//   GET  /metrics               the same figures as Prometheus text (forgeaip_world_*): for the VPS dashboard and anything else that wants to track the worlds
//   *    /w/<world>/api/...     the same request for that world's console (its session and CSRF value are the hub's business, never the browser's)
//   GET  /api/ci/*, /api/stuck/*  read from the shared folders (WORK_CI_DIR, WORK_STUCK_DIR), whichever world is selected: the history belongs to the test worlds, not to a console
//   *    /api/...               (no /w/ prefix) the first world: old links and tools keep working
// WHICH worlds: the registry directory (HUB_REGISTRY, docs/implemented/WORLDS-REGISTRY-v1.md): one small JSON file per world that exists, written by scripts/t26 when a world (and its console) starts, removed when it
// stops (up to nine test worlds at once, plus the standing creative and survival ones); read again on every list, so a world that appears is usable at once. `worlds` (a fixed list) is for tests and for a hub without a registry.
// Why a proxy and not one process with every world: the game speed, the temporary block, the watchdog and the bots' libraries are per process, and a test world runs at another speed than the standing ones.
// Why no login: who may reach it is decided by the network (loopback, the tailnet) or, on the public name (bots.i-yuki.com), by Cloudflare Access (src/work/web/access.js); nothing else is asked (owner 2026-11-29). The world consoles
// are NOT published (compose network only): the hub is the one door. Every non-GET needs the custom header `X-Work: 1` (a page of another site cannot set it without a pre-flight the hub never answers) and, if the browser sends an
// Origin, the hub's own host. Stateless towards the browser: no cookie, so nothing can expire while the page is open and two tabs of two worlds cannot overwrite each other.
const http = require('http');
const fs = require('fs');
const path = require('path');
const { Problem } = require('../service');
const { MAX_UPLOAD, hostAllowed, send, fail, readBody, Raw } = require('../web/http');

const PUBLIC = path.join(__dirname, '..', '..', '..', 'public', 'work');
const TYPES = { '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8' };
const STATIC_NAME = /^\/([a-z0-9_]{1,24})\.(js|css)$/;
const WORLD_ID = /^[a-z0-9_-]{1,24}$/;
const P_WORLD = /^\/w\/([a-z0-9_-]{1,24})(\/api\/.*)$/;
const LOCAL = /^\/api\/(ci|stuck)\//;
const PROXY_HEADERS = ['cf-ray', 'cf-connecting-ip', 'x-forwarded-for', 'x-forwarded-host', 'forwarded', 'cf-access-jwt-assertion'];
const COPY = ['content-type', 'content-encoding', 'content-length', 'vary', 'cache-control', 'content-disposition', 'x-content-type-options', 'referrer-policy', 'content-security-policy', 'cross-origin-resource-policy'];
const KINDS = ['creative', 'survival', 'test', 'other'], HOST = /^[a-z0-9][a-z0-9.-]{0,62}$/, CNAME = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$/;
const MAX_REGISTRY = 64, MAX_ENTRY = 8192;

/** A world's console as seen from the hub: its address and the session the hub holds with it (re-made when the console restarts and forgets it). */
class Upstream {
    constructor(w, timeoutMs) { this.id = w.id; this.label = w.label; this.url = new URL(w.url); this.href = w.url; this.timeoutMs = timeoutMs; this.cookie = null; this.csrf = null; this.pending = null; }
    /** One request to the console, resolved with its response (not yet read). */
    raw(method, p, { headers = {}, body = null, timeoutMs = this.timeoutMs } = {}) {
        return new Promise((resolve, reject) => {
            const h = { host: '127.0.0.1', ...headers };            // the console accepts localhost and IP literals as Host, not a container's name
            if (body && body.length) h['content-length'] = body.length;
            const req = http.request({ host: this.url.hostname, port: this.url.port || 80, path: p, method, headers: h, timeout: timeoutMs }, resolve);
            req.on('timeout', () => req.destroy(new Error('timeout'))); req.on('error', reject);
            req.end(body && body.length ? body : undefined);
        });
    }
    async session() {
        if (this.cookie) return;
        this.pending = this.pending || (async () => {
            const res = await this.raw('GET', '/api/session');
            const chunks = []; for await (const c of res) chunks.push(c);
            if (res.statusCode !== 200) throw new Error(`session: HTTP ${res.statusCode}`);
            const ck = String((res.headers['set-cookie'] || [''])[0]).split(';')[0], j = JSON.parse(Buffer.concat(chunks).toString());
            if (!ck || typeof j.csrf !== 'string') throw new Error('session: no cookie');
            this.cookie = ck; this.csrf = j.csrf;
        })().finally(() => { this.pending = null; });
        return this.pending;
    }
    /** A request with the hub's session; once more with a new session if the console had forgotten it. */
    async call(method, p, opts = {}) {
        const go = async () => { await this.session(); return this.raw(method, p, { ...opts, headers: { ...(opts.headers || {}), cookie: this.cookie, 'x-csrf': this.csrf } }); };
        let res = await go();
        if (res.statusCode === 401) { res.resume(); this.cookie = null; res = await go(); }
        return res;
    }
    async json(p) { const res = await this.call('GET', p, { timeoutMs: 2500 }); const ch = []; for await (const c of res) ch.push(c); if (res.statusCode !== 200) throw new Error(`HTTP ${res.statusCode}`); return JSON.parse(Buffer.concat(ch).toString()); }
}

/** One registry file as a world, or null (anything that does not fit is dropped: the registry is a directory the owner's scripts write, but the hub still reads it as untrusted). */
function fromEntry(o) {
    try {
        if (!o || typeof o !== 'object' || !WORLD_ID.test(String(o.id))) return null;
        const u = new URL(String(o.console && o.console.url)); if (u.protocol !== 'http:' || !HOST.test(u.hostname)) return null;
        const kind = KINDS.includes(o.kind) ? o.kind : 'other', slot = Number.isInteger(o.slot) && o.slot >= 0 && o.slot <= 99 ? o.slot : null;
        const g = o.game && typeof o.game === 'object' ? { host: HOST.test(String(o.game.host)) || /^[0-9.]{7,15}$/.test(String(o.game.host)) ? String(o.game.host) : null, port: Number.isInteger(o.game.port) && o.game.port > 0 && o.game.port < 65536 ? o.game.port : null } : null;
        const c = {}; for (const [k, v] of Object.entries(o.containers && typeof o.containers === 'object' ? o.containers : {})) if (['server', 'console'].includes(k) && CNAME.test(String(v))) c[k] = String(v);
        return { id: o.id, label: String(o.label || o.id).replace(/[\u0000-\u001f<>]/g, ' ').slice(0, 40), url: `http://${u.hostname}:${u.port || 3020}`, kind, slot, mc: typeof o.mc === 'string' ? o.mc.slice(0, 16) : null, profile: typeof o.profile === 'string' ? o.profile.slice(0, 32) : null,
            game: g, containers: c, started: Number.isFinite(o.started) ? o.started : null, seed: o.seed !== undefined && o.seed !== null ? String(o.seed).slice(0, 24) : null };
    } catch (_) { return null; }
}

function createHub({ worlds = [], registryDir = null, access = null, publicHost = null, allowedHosts = [], stuckDir = null, ciDir = null, now = Date.now, timeoutMs = 30000 }) {
    const ups = new Map(), info = new Map(), fixed = new Set();
    const add = (w, meta, isFixed) => {
        const old = ups.get(w.id);
        if (!old || old.href !== w.url) ups.set(w.id, new Upstream({ id: w.id, label: w.label, url: w.url }, timeoutMs)); else old.label = w.label;
        info.set(w.id, meta); if (isFixed) fixed.add(w.id);
    };
    for (const w of worlds) {
        if (!WORLD_ID.test(String(w.id)) || ups.has(w.id)) throw new Error(`hub: bad or repeated world id ${JSON.stringify(w.id)}`);
        let u; try { u = new URL(w.url); } catch (_) { throw new Error(`hub: bad url of world ${w.id}`); }
        if (u.protocol !== 'http:') throw new Error(`hub: world ${w.id}: only http inside the compose network`);
        add({ id: w.id, label: String(w.label || w.id).slice(0, 40), url: w.url }, { kind: 'other', slot: null }, true);
    }
    if (!worlds.length && !registryDir) throw new Error('hub: no worlds configured (a list or a registry directory)');
    publicHost = publicHost ? String(publicHost).toLowerCase() : null;
    if (publicHost) allowedHosts = [...allowedHosts, publicHost];
    const local = [require('../web/routes/ci')(null, { ciDir, stuckDir }), require('../web/routes/stuck')(null, { stuckDir, ciDir })];
    let scanned = -1e9, probed = { at: 0, list: null };

    /** The registry directory, read again (at most every 2 s): worlds that appeared are added, those whose file went are dropped. Returns the world ids in display order. */
    function scan(force = false) {
        if (registryDir && (force || now() - scanned >= 2000)) {
            scanned = now();
            const seen = new Set();
            try {
                for (const f of fs.readdirSync(registryDir).filter((n) => /^[a-z0-9_-]{1,24}\.json$/.test(n)).slice(0, MAX_REGISTRY)) {
                    try {
                        const full = path.join(registryDir, f), st = fs.statSync(full); if (!st.isFile() || st.size > MAX_ENTRY) continue;
                        const w = fromEntry(JSON.parse(fs.readFileSync(full, 'utf8'))); if (!w || `${w.id}.json` !== f || fixed.has(w.id)) continue;
                        add(w, w, false); seen.add(w.id);
                    } catch (_) { /* a torn or foreign file */ }
                }
            } catch (_) { /* no registry yet: the fixed worlds only */ }
            for (const id of [...ups.keys()]) if (!fixed.has(id) && !seen.has(id)) { ups.delete(id); info.delete(id); }
        }
        const order = (id) => { const m = info.get(id) || {}; return [fixed.has(id) ? 0 : 1, KINDS.indexOf(m.kind), m.slot === null || m.slot === undefined ? 99 : m.slot, id]; };
        return [...ups.keys()].sort((a, b) => { const x = order(a), y = order(b); for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1; return 0; });
    }

    async function listWorlds() {
        const ids = scan();
        if (probed.list && now() - probed.at < 3000 && probed.list.map((w) => w.id).join() === ids.join()) return probed.list;
        const list = await Promise.all(ids.map(async (id) => {
            const u = ups.get(id), m = info.get(id) || {}, base = { id, label: u.label, kind: m.kind, slot: m.slot, mc: m.mc || null, profile: m.profile || null, game: m.game || null, containers: m.containers || {}, started: m.started || null, seed: m.seed || null };
            const t0 = Date.now();
            try { const s = await u.json('/api/metrics'); return { ...base, up: true, latencyMs: Date.now() - t0, bots: s.bots, online: s.online, running: s.jobsRunning, process: s.process, inference: s.inference, server: s.server, walks: s.walks }; }
            catch (e) { return { ...base, up: false, error: String(e && e.message || e).slice(0, 80) }; }
        }));
        probed = { at: now(), list }; return list;
    }

    /** The worlds' figures as Prometheus text (forgeaip_*): what a dashboard needs to follow every world without knowing about the hub's internals. */
    async function metricsText() {
        const esc = (s) => String(s).replace(/[\\"\n]/g, '_'), lines = [], seen = new Set();
        const g = (name, help, labels, v) => { if (v === null || v === undefined || !Number.isFinite(Number(v))) return; if (!seen.has(name)) { seen.add(name); lines.push(`# HELP ${name} ${help}`, `# TYPE ${name} gauge`); } lines.push(`${name}{${Object.entries(labels).map(([k, x]) => `${k}="${esc(x)}"`).join(',')}} ${Number(v)}`); };
        const m = process.memoryUsage();
        g('forgeaip_hub_rss_bytes', 'resident memory of the hub process', {}, m.rss); g('forgeaip_hub_worlds', 'worlds in the registry', {}, ups.size);
        for (const w of await listWorlds()) {
            const L = { world: w.id, kind: w.kind || 'other', slot: w.slot === null || w.slot === undefined ? '' : w.slot };
            g('forgeaip_world_up', '1 when the world\'s console answers', L, w.up ? 1 : 0); g('forgeaip_world_game_port', 'the game port on the tailnet address', L, w.game && w.game.port); g('forgeaip_world_started_seconds', 'unix time the world was registered', L, w.started);
            if (!w.up) continue;
            g('forgeaip_world_console_latency_ms', 'the hub\'s round trip to the console', L, w.latencyMs); g('forgeaip_world_bots', 'bots in the roster', L, w.bots); g('forgeaip_world_bots_online', 'bots online', L, w.online); g('forgeaip_world_jobs_running', 'running jobs', L, w.running);
            const p = w.process || {};
            g('forgeaip_console_cpu_percent', 'CPU of the console process (percent of one thread)', L, p.cpuPct); g('forgeaip_console_rss_bytes', 'resident memory of the console process', L, (p.rssMB || 0) * 1048576); g('forgeaip_console_heap_bytes', 'heap in use of the console process', L, (p.heapMB || 0) * 1048576);
            g('forgeaip_console_loop_delay_p99_ms', 'event-loop delay p99 since the last look', L, p.loopP99Ms);
            for (const i of w.inference || []) { const LI = { ...L, model: i.model }; g('forgeaip_inference_share_percent', 'share of wall time the policy computes (last minute)', LI, i.sharePct); g('forgeaip_inference_calls_per_minute', 'policy calls in the last minute', LI, i.callsPerMin); g('forgeaip_inference_p95_ms', 'p95 of one policy call (last minute)', LI, i.p95Ms); }
            if (w.server) { g('forgeaip_server_mspt', 'game server mean time per tick, ms', L, w.server.msptMean); g('forgeaip_server_tps_target', 'game server target ticks per second', L, w.server.targetTps); }
        }
        return `${lines.join('\n')}\n`;
    }

    async function proxy(req, res, u, p, search) {
        const m = req.method;
        const body = m === 'GET' || m === 'HEAD' ? null : await readBody(req, MAX_UPLOAD);
        const headers = {}; for (const k of ['content-type', 'accept', 'accept-encoding']) if (req.headers[k]) headers[k] = req.headers[k];
        let up; try { up = await u.call(m, p + search, { headers, body }); } catch (e) { return fail(res, 502, `world "${u.id}" is not reachable (${String(e && e.message || e).slice(0, 60)})`); }
        const out = {}; for (const k of COPY) if (up.headers[k] !== undefined) out[k] = up.headers[k];
        res.writeHead(up.statusCode, out); up.pipe(res); up.on('error', () => res.destroy());
    }

    async function route(req, res, url) {
        const { pathname: p } = url, m = req.method;
        const jwtUser = access && req.headers['cf-access-jwt-assertion'] ? await access.verify(req.headers['cf-access-jwt-assertion']) : null;
        if (publicHost && String(req.headers.host || '').toLowerCase().replace(/:\d+$/, '') === publicHost && !jwtUser) return fail(res, 403, 'Cloudflare Access required');
        if (PROXY_HEADERS.some((k) => req.headers[k] !== undefined) && !jwtUser) return fail(res, 403, 'Cloudflare Access required');     // came through a proxy: the network is not the authentication

        if (m === 'GET' && (p === '/' || STATIC_NAME.test(p))) {
            const file = p === '/' ? 'index.html' : p.slice(1), full = path.join(PUBLIC, file);
            if (!fs.existsSync(full)) return fail(res, 404, 'not found');
            return send(res, 200, fs.readFileSync(full), file === 'index.html' ? 'text/html; charset=utf-8' : TYPES[path.extname(file)]);
        }
        if (m === 'GET' && p === '/metrics') return send(res, 200, await metricsText(), 'text/plain; version=0.0.4; charset=utf-8');
        const w = P_WORLD.exec(p);
        if (!w && !p.startsWith('/api/')) return fail(res, 404, 'not found');
        if (m !== 'GET' && m !== 'HEAD') {
            if (req.headers['x-work'] !== '1') return fail(res, 403, 'X-Work header missing');
            const o = req.headers.origin;
            if (o) { let oh = null; try { oh = new URL(o).host; } catch (_) { /* bad */ } if (oh !== req.headers.host) return fail(res, 403, 'cross-origin request refused'); }
        }
        if (p === '/api/worlds' && m === 'GET') { const list = await listWorlds(); return send(res, 200, { default: list.length ? list[0].id : null, worlds: list }); }
        if (LOCAL.test(p)) {
            if (m !== 'GET') return fail(res, 405, 'read only');
            for (const h of local) { const out = await h(req, url, m, p); if (out === undefined) continue; return out instanceof Raw ? send(res, out.status, out.body, out.type, out.extra) : send(res, 200, out); }
            return fail(res, 404, 'not found');
        }
        let ids = scan(); if (w && !ups.has(w[1])) ids = scan(true);           // a world that has just been registered
        const id = w ? w[1] : ids[0], rest = w ? w[2] : p;
        const u = id && ups.get(id); if (!u) return fail(res, 404, 'no such world');
        return proxy(req, res, u, rest, url.search);
    }

    const server = http.createServer((req, res) => {
        if (!hostAllowed(req.headers.host, allowedHosts)) return fail(res, 421, 'host not allowed');
        let url; try { url = new URL(req.url, 'http://x'); } catch (_) { return fail(res, 400, 'bad url'); }
        route(req, res, url).catch((e) => {
            if (res.headersSent) return res.destroy();
            if (e instanceof Problem) return fail(res, e.status, e.message);
            console.error('[hub] internal error:', e && e.stack || e); fail(res, 500, 'internal error');
        });
    });
    server.requestTimeout = 120000; server.headersTimeout = 15000; server.maxHeadersCount = 40;
    return { server, upstreams: ups, scan, listWorlds };
}

module.exports = { createHub, fromEntry, WORLD_ID };
