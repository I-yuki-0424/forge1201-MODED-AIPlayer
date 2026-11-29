'use strict';
// The one console (owner 2026-11-29): the page, the CI and Snapshots data, and a reverse proxy to the per-world consoles (src/work/web), switched by the world's name in the path.
//   GET  /                      the page (public/work), the same files a world console serves
//   GET  /api/worlds            the configured worlds and whether each answers (bots online, jobs running), cached a few seconds
//   *    /w/<world>/api/...     the same request for that world's console (its session and CSRF value are the hub's business, never the browser's)
//   GET  /api/ci/*, /api/stuck/*  read from the shared folders (WORK_CI_DIR, WORK_STUCK_DIR), whichever world is selected: the history belongs to the test worlds, not to a console
//   *    /api/...               (no /w/ prefix) the first world: old links and tools keep working
// Why a proxy and not one process with every world: the game speed, the temporary block, the watchdog and the bots' libraries are per process, and a test world runs at another speed than the standing ones.
// Why no login: who may reach it is decided by the network (loopback, the tailnet) or, on the public name, by Cloudflare Access (src/work/web/access.js); nothing else is asked (owner 2026-11-29). The world consoles are NOT published
// (compose network only): the hub is the one door. Every non-GET needs the custom header `X-Work: 1` (a page of another site cannot set it without a pre-flight the hub never answers) and, if the browser sends an Origin, the hub's own host.
// Stateless towards the browser: no cookie, so nothing can expire while the page is open and two tabs of two worlds cannot overwrite each other.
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

/** A world's console as seen from the hub: its address and the session the hub holds with it (re-made when the console restarts and forgets it). */
class Upstream {
    constructor(w, timeoutMs) { this.id = w.id; this.label = w.label; this.url = new URL(w.url); this.timeoutMs = timeoutMs; this.cookie = null; this.csrf = null; this.pending = null; }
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

function createHub({ worlds, access = null, publicHost = null, allowedHosts = [], stuckDir = null, ciDir = null, now = Date.now, timeoutMs = 30000 }) {
    if (!Array.isArray(worlds) || !worlds.length) throw new Error('hub: no worlds configured');
    const ups = new Map();
    for (const w of worlds) {
        if (!WORLD_ID.test(String(w.id)) || ups.has(w.id)) throw new Error(`hub: bad or repeated world id ${JSON.stringify(w.id)}`);
        let u; try { u = new URL(w.url); } catch (_) { throw new Error(`hub: bad url of world ${w.id}`); }
        if (u.protocol !== 'http:') throw new Error(`hub: world ${w.id}: only http inside the compose network`);
        ups.set(w.id, new Upstream({ id: w.id, label: String(w.label || w.id).slice(0, 40), url: w.url }, timeoutMs));
    }
    const first = [...ups.keys()][0];
    publicHost = publicHost ? String(publicHost).toLowerCase() : null;
    if (publicHost) allowedHosts = [...allowedHosts, publicHost];
    const local = [require('../web/routes/ci')(null, { ciDir, stuckDir }), require('../web/routes/stuck')(null, { stuckDir, ciDir })];
    let probed = { at: 0, list: null };

    async function listWorlds() {
        if (probed.list && now() - probed.at < 3000) return probed.list;
        const list = await Promise.all([...ups.values()].map(async (u) => {
            try { const s = await u.json('/api/state'); return { id: u.id, label: u.label, up: true, bots: (s.bots || []).length, online: (s.bots || []).filter((b) => b.state === 'online').length, running: (s.jobs || []).filter((j) => j.state === 'running').length }; }
            catch (e) { return { id: u.id, label: u.label, up: false, error: String(e && e.message || e).slice(0, 80) }; }
        }));
        probed = { at: now(), list }; return list;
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
        const w = P_WORLD.exec(p);
        if (!w && !p.startsWith('/api/')) return fail(res, 404, 'not found');
        if (m !== 'GET' && m !== 'HEAD') {
            if (req.headers['x-work'] !== '1') return fail(res, 403, 'X-Work header missing');
            const o = req.headers.origin;
            if (o) { let oh = null; try { oh = new URL(o).host; } catch (_) { /* bad */ } if (oh !== req.headers.host) return fail(res, 403, 'cross-origin request refused'); }
        }
        if (p === '/api/worlds' && m === 'GET') return send(res, 200, { default: first, worlds: await listWorlds() });
        if (LOCAL.test(p)) {
            if (m !== 'GET') return fail(res, 405, 'read only');
            for (const h of local) { const out = await h(req, url, m, p); if (out === undefined) continue; return out instanceof Raw ? send(res, out.status, out.body, out.type, out.extra) : send(res, 200, out); }
            return fail(res, 404, 'not found');
        }
        const id = w ? w[1] : first, rest = w ? w[2] : p;
        const u = ups.get(id); if (!u) return fail(res, 404, 'no such world');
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
    return { server, upstreams: ups };
}

module.exports = { createHub, WORLD_ID };
