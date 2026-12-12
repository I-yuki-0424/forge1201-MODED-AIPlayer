'use strict';
// The work service over the Rust bot host (BOT_RUNTIME=rust; docs/proposed/bot-rust/service.md): the same members the console and the test harness use,
// answered by `aipbot serve` through its unix socket (JSON lines, protocol v1). The bots live in the host; this side keeps a MIRROR of what callers read
// synchronously (svc.bots records, rec.bot.entity.position, rec.cmd, svc.sites, svc.temps, svc.settings, svc.log), refreshed from the host's pushed views.
// Staleness of the mirror: a bot's snapshot is at most SNAP_MS (50) old when the host pushes it, pushes come every viewMs (100), plus one worker pass (10 ms)
// and the socket: a value read here is at most ~160 ms behind the host (temps: refreshed once a second). Writes go to the host; nothing here runs a bot.
// The work bot's scripts run in the host (envFactory -> runRemote, run_script). Stored scripts and routines are the host's (list_scripts, put_script, delete_script, start_routine). Not ported yet (jobs, the world reads of the bot object): those members throw a Problem with status 501 that says so.
// The host: AIPBOT_SOCKET=<path> connects to a running one (a console deployment); else AIPBOT_BIN=<binary> starts one for this process (the harness),
// socket <dataDir>/aipbot.sock, killed with the service. AIPBOT_SHARED=1 (option `shared`; the consoles: the host is a sibling container, docker/tw/*.yaml):
// the host outlives this process: restore() attaches to a host that already runs its roster, a lost connection is retried every 2 s (a restarted host
// container), and stop() saves and disconnects instead of stopping the host.
const fs = require('fs');
const net = require('net');
const path = require('path');
const { EventEmitter } = require('events');
const { Sites } = require('../bot/sites');
const { need, BOT_NAME, DEFAULT_KIT, Problem } = require('./common');

const PROTOCOL = 1;
/** Cells per job_detail call that classifies temporary blocks (each [x, y, z] up to ~24 bytes of JSON: under the host's 4 KiB argument cap). */
const CLASSIFY_CELLS = 150;

/** A Vec3 when the module is there (the harness reads .x/.y/.z and calls .floored(), .offset(), .distanceTo()). */
function vec(x, y, z) { try { const { Vec3 } = require('vec3'); return new Vec3(x, y, z); } catch (_) { return { x, y, z }; } }

const notPorted = (what) => new Problem(`${what} is not ported to BOT_RUNTIME=rust yet (docs/proposed/bot-rust/service.md section 6)`, 501);

/** The mirror of one bot (what mineflayer's bot object gave the callers that read it synchronously). */
class RemoteBot extends EventEmitter {
    constructor(name) {
        super();
        this.username = name; this.version = process.env.MC_VERSION || '1.21.1';
        this.entity = null; this.health = null; this.food = null; this.foodSaturation = null; this.isAlive = false; this.quickBarSlot = 0;
        this.game = { dimension: null, gameMode: null, minY: null, height: null }; this.time = { age: null, timeOfDay: null };
        this._items = []; this._deaths = 0; this._ticks = 0; this.at = 0; this.spawnPoint = null;
        const self = this;
        this.inventory = {
            get slots() { const s = new Array(46).fill(null); for (const i of self._items) if (i.slot >= 0 && i.slot < 46) s[i.slot] = i; return s; },
            items() { return self._items.filter((i) => i.slot >= 9 && i.slot < 45); },
            emptySlotCount() { let n = 36; for (const i of self._items) if (i.slot >= 9 && i.slot < 45) n--; return n; },
            count(name) { return this.items().filter((i) => i.name === name).reduce((n, i) => n + i.count, 0); },
        };
    }
    get heldItem() { return this._items.find((i) => i.slot === 36 + (this.quickBarSlot || 0)) || null; }
    get registry() { if (!this._reg) this._reg = require('prismarine-registry')(this.version); return this._reg; }
    /** One snapshot from the host (raw view): a new position object each time, as prismarine-physics gives a new one each tick. */
    _apply(raw) {
        const was = this.isAlive;
        this.entity = { position: vec(raw.pos[0], raw.pos[1], raw.pos[2]), velocity: vec(raw.vel[0], raw.vel[1], raw.vel[2]), yaw: raw.yaw, pitch: raw.pitch, onGround: raw.onGround, height: 1.8, username: this.username, type: 'player' };
        this.health = raw.health; this.food = raw.food; this.foodSaturation = raw.foodSaturation; this.isAlive = !!raw.alive; this.quickBarSlot = raw.quickBar ?? 0;
        this.game = { dimension: raw.dim, gameMode: raw.gameMode, minY: raw.minY, height: raw.height };
        this.time = { age: raw.age, timeOfDay: raw.timeOfDay };
        this._items = (raw.items || []).map(([slot, name, count, damage, max]) => ({ slot, name, count, type: null, durabilityUsed: damage, maxDurability: max, stackSize: undefined })).sort((a, b) => a.slot - b.slot);
        this._ticks = raw.ticks; this.at = Date.now();
        if (Array.isArray(raw.spawnPoint)) this.spawnPoint = vec(raw.spawnPoint[0], raw.spawnPoint[1], raw.spawnPoint[2]);          // mineflayer's spawn_position (0 0 0 before it)
        if (raw.deaths > this._deaths) { this._deaths = raw.deaths; this.emit('death'); }
        if (!was && this.isAlive && raw.state === 'online') this.emit('spawn');
    }
    blockAt() { throw notPorted('bot.blockAt (the world stays in the host; await svc.blockAt(x, y, z) / svc.blocks(box) / readRegion(svc, box), docs/proposed/bot-rust/test-reads.md)'); }
    findBlocks() { throw notPorted('bot.findBlocks'); }
    chat() { throw notPorted('bot.chat'); }
    quit() { /* the host owns the connection: svc.removeBot */ }
}

/** The temps registry as callers read it: a mirror refreshed once a second; sample() asks the host. */
class RemoteTemps {
    constructor(svc) { this.svc = svc; this.rows = []; this._size = 0; this.over = null; this.converted = 0; }
    get size() { return this._size; }
    list(pred = () => true) { return this.rows.filter(pred); }
    counts() { const o = {}; for (const r of this.rows) o[r.kind] = (o[r.kind] || 0) + 1; return o; }
    toJSON() { return this.rows.slice(); }
    get(dim, c) { return this.rows.find((r) => r.dim === dim && r.x === c.x && r.y === c.y && r.z === c.z) || null; }
    has(dim, c) { return !!this.get(dim, c); }
    sample(dt = 1) { this.svc._call('temps_sample', { dt }).then((o) => { this.over = o; }, () => {}); return this.over; }
    add() { throw notPorted('temps.add'); }
    remove() { throw notPorted('temps.remove'); }
    async refresh() { const r = await this.svc._call('temps', {}); this.rows = r.list; this._size = r.size; this.converted = r.converted; }
}

class RemoteWorkService extends EventEmitter {
    /** The options of WorkService (dataDir, host, port, maxBots, reconnectMs, rcon, kit, known, harness) plus `socket`, `bin`. */
    constructor(opts) {
        super();
        this.o = { host: 'localhost', port: 25565, maxBots: 24, kit: DEFAULT_KIT, reconnectMs: 3000, ...opts };
        this.o.kit = this.o.kit || DEFAULT_KIT;
        need(this.o.dataDir, 'dataDir');
        fs.mkdirSync(this.o.dataDir, { recursive: true });
        fs.mkdirSync(path.join(this.o.dataDir, 'structures'), { recursive: true });   // the structure library (structures.js, run on this side)
        this.runtime = 'rust';
        this.shared = this.o.shared ?? process.env.AIPBOT_SHARED === '1';
        this.known = this.o.known || null;
        this.harness = this.o.harness || null;
        this.bots = new Map();
        this.jobs = new Map();                       // the host's jobs as views: pit jobs pushed with the views (`views.jobs`), construct jobs from their calls
        this.log = [];
        this.problems = { list: [] };
        this.health = { unit() {}, sample() {}, act() {}, sub() {} };
        this.sites = new Sites([]);
        this.temps = new RemoteTemps(this);
        this.started = Date.now();
        this.cmdSeq = 0;
        this._settings = {};
        const self = this;
        // writes to a top-level key go to the host (closed keys and types there); nested writes (settings.display.on = ...) do not: use setSettings
        this.settings = new Proxy(this._settings, {
            set(t, k, v) { t[k] = v; self._call('set_settings', { [k]: v }).catch((e) => self.note('warn', `setting ${String(k)} refused by the host: ${e.message}`)); return true; },
        });
        this._scripts = new Map(); this._scriptDone = new Map();          // run_script: waiters and outcomes that came before their waiter, by "name#id"
        this._upload = 0; this._id = 0; this._pending = new Map(); this._queue = []; this._buf = ''; this._sock = null; this._child = null; this._closed = false;
        this.ready = this._open();
        this.ready.catch((e) => this.note('error', `bot host: ${e.message}`));
        this._tempsTimer = setInterval(() => { this.temps.refresh().catch(() => {}); }, 1000); this._tempsTimer.unref?.();
    }

    // ---- the link ----------------------------------------------------------------------------------------------------------------------

    async _open() {
        let sock = this.o.socket || process.env.AIPBOT_SOCKET || null;
        if (!sock) {
            // the binary: the option, AIPBOT_BIN, else this checkout's build (rust/aipbot/bin/aipbot, scripts/bot/build.sh / ensure.sh)
            const built = path.join(__dirname, '..', '..', '..', 'rust', 'aipbot', 'bin', 'aipbot');
            const bin = this.o.bin || process.env.AIPBOT_BIN || (this.o.bin === undefined && fs.existsSync(built) ? built : null);
            if (!bin) throw new Error('BOT_RUNTIME=rust needs AIPBOT_SOCKET (a running host) or AIPBOT_BIN (start one), or a built rust/aipbot/bin/aipbot (scripts/bot/build.sh); BOT_RUNTIME=js selects the JS runtime');
            if (process.env.SIM_BIN) throw new Error('BOT_RUNTIME=rust cannot run on the simulator front end (scripts/sim/front.js is in-process; the host needs a TCP game server)');
            sock = path.join(this.o.dataDir, 'aipbot.sock');
            const { spawn } = require('child_process');
            const args = ['serve', '--socket', sock, '--data', this.o.dataDir, '--server', `${this.o.host}:${this.o.port}`, '--max-bots', String(Math.min(64, this.o.maxBots)), '--reconnect-ms', String(Math.max(100, Math.min(60000, this.o.reconnectMs)))];
            // AIPBOT_WORKERS=N (1..16): the host's worker threads (default 1); a real 50-bot crew needs several (scripts/bot: the simulated host stays one thread)
            const wk = Number.parseInt(process.env.AIPBOT_WORKERS || '', 10);
            if (wk >= 1 && wk <= 16) args.push('--workers', String(wk));
            // the host's RCON (the work env's server moves and clears, as this service's own): host:port on the command line, the password in the
            // child's environment only (never in its arguments). An injected client ({command}: the harness's shared connection) is this process's;
            // the host then opens its own to the same server (RCON_HOST / RCON_PORT / RCON_PASSWORD, as the harness's own was opened)
            const rc = this.o.rcon, env = { ...process.env };
            delete env.AIPBOT_RCON_PASSWORD;
            // the experts' models (models/experts: the pit's station network, the walks' policies) of this checkout: the host's default is a path of the
            // tree it was compiled in, which a container does not have (the pit then plans greedy where the JS plans with the network)
            if (!env.AIPBOT_MODELS) env.AIPBOT_MODELS = path.join(__dirname, '..', '..', '..', 'models', 'experts');
            const own = rc && typeof rc.command !== 'function' && rc.password ? { host: rc.host || this.o.host, port: rc.port || 25575, password: rc.password }
                : rc && process.env.RCON_PASSWORD ? { host: process.env.RCON_HOST || this.o.host, port: Number(process.env.RCON_PORT) || 25575, password: process.env.RCON_PASSWORD } : null;
            if (own) { args.push('--rcon', `${own.host}:${own.port}`); env.AIPBOT_RCON_PASSWORD = String(own.password); }
            this._child = spawn(bin, args, { stdio: ['ignore', 'inherit', 'inherit'], env });
            this._child.on('exit', (code, sig) => { this._child = null; if (!this._closed) this.note('error', `bot host exited (${code ?? sig})`); });
            process.once('exit', () => { try { if (this._child) this._child.kill('SIGKILL'); } catch (_) { /* gone */ } });
            for (let i = 0; i < 200 && !fs.existsSync(sock); i++) await new Promise((r) => setTimeout(r, 50));
        }
        this._sockPath = sock;
        // a shared host may still be starting (its container comes up next to this one): wait up to 2 min for its socket
        if (this.shared) for (let i = 0; i < 600 && !fs.existsSync(sock); i++) await new Promise((r) => setTimeout(r, 200));
        return this._connect(sock);
    }

    /** One connection to the host's socket and its hello (again after a reconnect of a shared host: settings and sites are taken afresh). */
    async _connect(sock) {
        await new Promise((resolve, reject) => {
            const s = net.createConnection(sock);
            s.once('connect', () => { this._sock = s; this._up = true; resolve(); });
            s.once('error', reject);
            s.setEncoding('utf8');
            s.on('data', (d) => this._data(d));
            s.on('close', () => {
                if (this._sock !== s) return;
                this._sock = null; this._buf = ''; process.emit('aipbot:clock', null);
                for (const p of this._pending.values()) p.reject(new Problem('the bot host closed the connection', 503)); this._pending.clear(); this._endScripts('disconnected');
                if (this._closed) return;
                this.note('error', `bot host connection closed${this.shared ? ': retrying every 2 s' : ''}`);
                if (this.shared) this._retry();
            });
        });
        for (const l of this._queue.splice(0)) this._sock.write(l);
        const h = await this._call('hello', { v: PROTOCOL, client: 'remote.js' });
        Object.assign(this._settings, h.settings); this._hello = h;
        this.sites = new Sites(h.sites || []);
        return h;
    }

    /** A shared host went away (its container restarted): connect again every 2 s until it answers or this service stops. */
    _retry() {
        if (this._retrying || this._closed) return;
        this._retrying = setTimeout(async () => {
            this._retrying = null;
            if (this._closed || this._sock) return;
            try {
                await this._connect(this._sockPath); this.note('info', 'bot host connection back');
                // a restarted host starts empty: give it the roster of its state.json again (a host that kept running answers conflict: attached)
                if (this._restored) await this.restore().catch((e) => this.note('warn', `bot host restore after the reconnect: ${e.message}`));
            } catch (_) { if (this._sock) { try { this._sock.destroy(); } catch (_) { /* gone */ } this._sock = null; } this._retry(); }
        }, 2000);
        this._retrying.unref?.();
    }

    _call(m, a = {}) {
        if (this._closed && m !== 'stop') return Promise.reject(new Problem('the service is stopped', 503));
        if (this.shared && this._up && !this._sock) return Promise.reject(new Problem('the bot host is not connected (retrying every 2 s)', 503));
        const id = ++this._id, line = JSON.stringify({ v: PROTOCOL, id, m, a }) + '\n';
        return new Promise((resolve, reject) => {
            this._pending.set(id, { resolve, reject });
            if (this._sock) this._sock.write(line); else this._queue.push(line);
        });
    }

    _data(d) {
        this._buf += d;
        let k;
        while ((k = this._buf.indexOf('\n')) >= 0) {
            const line = this._buf.slice(0, k); this._buf = this._buf.slice(k + 1);
            let v; try { v = JSON.parse(line); } catch (_) { continue; }
            if (v.ev) {
                try { this._event(v.ev, v.d); } catch (e) { this.note('debug', `event ${v.ev}: ${e.message}`); }
                // the harness clock (scripts/sim/front/follow.js) grants game time again only after this connection has handled an event the harness may act on
                if (v.ev !== 'views' && v.ev !== 'note' && v.ev !== 'clock') process.emit('aipbot:act');
                continue;
            }
            const p = this._pending.get(v.id);
            if (!p) continue;
            this._pending.delete(v.id);
            if (v.ok) p.resolve(v.r);
            else { const e = new Problem(v.err ? v.err.msg : 'error', v.err ? v.err.status : 500); e.code = v.err && v.err.code; p.reject(e); }
        }
    }

    _rec(name) {
        let r = this.bots.get(name);
        if (!r) { r = { name, bot: new RemoteBot(name), state: 'connecting', job: null, cmd: null, error: null, removed: false, since: Date.now(), view: null }; this.bots.set(name, r); }
        return r;
    }

    _cmd(rec, c) {
        if (!c) { rec.cmd = null; return; }
        if (rec.cmd && rec.cmd.id === c.id) { rec.cmd.status = c.status; rec.cmd.result = c.result; rec.cmd.progress = c.progress; return; }
        const self = this;
        let cancelled = false;
        // `rec.cmd.cancel.cancelled = true` is how the harness and commands.js stop a command: the setter sends it to the host
        const cancel = { get cancelled() { return cancelled; }, set cancelled(v) { if (v && !cancelled) { cancelled = true; self._call('cancel', { name: rec.name, id: c.id }).catch(() => {}); } } };
        rec.cmd = { id: c.id, name: c.name, args: c.args || null, status: c.status, started: c.since, result: c.result, progress: c.progress, cancel };
    }

    _event(ev, d) {
        if (ev === 'views') {
            for (const { view, raw } of d.bots) {
                const rec = this._rec(view.name); if (rec.removed) continue;
                const was = rec.state;
                rec.view = view; rec.state = view.state; rec.job = view.job; rec.error = view.error;
                this._cmd(rec, view.cmd);
                rec.bot._apply(raw);
                if (was === 'online' && rec.state !== 'online') rec.bot.emit('end', 'host');
            }
            // the pit jobs' views (host: service::pit), pushed whenever one changed
            if (Array.isArray(d.jobs)) for (const v of d.jobs) if (v && v.id) this.jobs.set(v.id, v);
            this.emit('change');
        } else if (ev === 'cmd') {
            const rec = this.bots.get(d.name); if (rec) this._cmd(rec, d.cmd);
        } else if (ev === 'note') {
            this.log.push(d); if (this.log.length > 400) this.log.shift();
            this.emit('event', d);
        } else if (ev === 'settings') {
            for (const k of Object.keys(this._settings)) if (!(k in d)) delete this._settings[k];
            Object.assign(this._settings, d);
        } else if (ev === 'sites') {
            const s = new Sites(d); if (Number.isInteger(this._settings.reachChunks)) try { s.setReach(this._settings.reachChunks); } catch (_) { /* default reach */ }
            this.sites = s;
        } else if (ev === 'clock') {
            // the simulated host's game time (aipbot sim serve --pace follow): the harness clock (scripts/sim/front/follow.js) advances only as far as this
            // connection has read, so the views before it are in the mirror when a timer fires (docs/proposed/bot-rust/harness-clock.md)
            process.emit('aipbot:clock', d && d.t);
        } else if (ev === 'script') {
            const k = `${d.name}#${d.id}`, w = this._scripts.get(k);
            if (w) { this._scripts.delete(k); w(d.result); } else { this._scriptDone.set(k, d.result); if (this._scriptDone.size > 64) this._scriptDone.delete(this._scriptDone.keys().next().value); }
        } else if (ev === 'removed') {
            this.bots.delete(d.name);
        } else if (ev === 'job') {
            this.jobs.set(d.id, d);                                   // a build job's state changed (host builder.rs)
        } else if (ev === 'moved') {
            this._moved(d.name, d.m);
        }
    }

    // ---- the members the console and the harness use ----------------------------------------------------------------------------------

    note(level, msg, extra = {}) {
        const e = { t: Date.now(), level, msg: String(msg).slice(0, 900), ...extra };
        this.log.push(e); if (this.log.length > 400) this.log.shift();
        this.emit('event', e);
        if (level !== 'debug') console.log(`[work] ${level} ${e.msg}`);
    }

    _localView(rec) {
        return rec.view || { name: rec.name, state: rec.state, dim: null, job: rec.job, working: false, retired: null, error: rec.error, cmd: null, pos: null, health: null, food: null, pickaxes: 0, free: null, tools: [], script: null, routine: null, phase: null, act: null, problem: null, inPit: false, reflex: null, moved: null };
    }

    /** Sync, as WorkService.addBot: checked here first (the same rules), then sent; the host's refusal is a note and the record goes. */
    addBot(name, { job = null } = {}) {
        need(typeof name === 'string' && BOT_NAME.test(name), 'bot name: 3-16 letters, digits or _');
        need(!this.bots.has(name) || this.bots.get(name).removed, `bot ${name} exists`, 409);
        need([...this.bots.values()].filter((b) => !b.removed).length < this.o.maxBots, `at most ${this.o.maxBots} bots`, 409);
        const rec = this._rec(name); rec.job = job;
        this._call('add_bot', job ? { name, job } : { name }).catch((e) => { this.note('warn', `bot ${name}: ${e.message}`); if (this.bots.get(name) === rec && !rec.view) this.bots.delete(name); });
        return this._localView(rec);
    }

    removeBot(name) {
        const rec = this.bots.get(name);
        need(rec && !rec.removed, `no bot ${name}`, 404);
        rec.removed = true; this.bots.delete(name);
        this._call('remove_bot', { name }).catch((e) => this.note('warn', `remove ${name}: ${e.message}`));
    }

    status() {
        return {
            now: Date.now(), uptime: Date.now() - this.started, server: { host: this.o.host, port: this.o.port }, settings: { ...this._settings }, rcon: !!this.o.rcon,
            temps: this.temps.counts(), kit: this.o.kit, maxBots: this.o.maxBots, map: false, problems: 0, runtime: 'rust',
            bots: [...this.bots.values()].filter((b) => !b.removed).map((b) => this._localView(b)),
            jobs: [...this.jobs.values()], harness: this.harnessBots(), log: this.log.filter((e) => e.level !== 'debug').slice(-60),
        };
    }
    harnessBots() { return this.harness ? this.harness.bots(Date.now(), new Set(this.bots.keys())) : []; }

    /** The data dir's jobs/ the HOST reads job files from (its `hello` names its data dir; a host started elsewhere, sim_run.sh, has its own). */
    _jobsDir() { return path.join((this._hello && this._hello.dataDir) || this.o.dataDir, 'jobs'); }

    // ---- the construct job (construct.js createConstruct, through the host: rust/aipbot/src/host/service/construct.rs) ----------------

    /**
     * construct.js `createConstruct(spec)`: the .litematic bytes are written to the data dir's jobs/ first (as construct.js stores them; the host
     * reads the file by name: no bytes over the socket), then the host builds the target and starts one drive per bot. spec: { file: Buffer,
     * placement: { pos: {x,y,z}, rotation?, mirror? }, name?, bots: [names] (the host takes the crew at creation: assign is not ported), dim? }.
     * Async (the JS one is sync): resolves with the job view, which is also in `jobs`.
     */
    async createConstruct(spec) {
        need(spec && Buffer.isBuffer(spec.file), 'spec.file (the .litematic bytes) missing');
        need(spec.placement && spec.placement.pos && ['x', 'y', 'z'].every((k) => Number.isInteger(spec.placement.pos[k])), 'spec.placement.pos {x,y,z} (whole numbers) missing');
        need(Array.isArray(spec.bots) && spec.bots.length > 0 && spec.bots.every((n) => BOT_NAME.test(String(n))), 'spec.bots: the crew (BOT_RUNTIME=rust takes it at creation)');
        // the host's data dir (hello: a host started elsewhere, sim_run.sh's, has its own); this service's when the host does not say
        await this.ready; const dir = this._jobsDir();
        fs.mkdirSync(dir, { recursive: true });
        const file = `c${Date.now()}-${++this._upload}.litematic`;
        fs.writeFileSync(path.join(dir, file), spec.file, { mode: 0o600 });
        const p = spec.placement, placement = { pos: { x: p.pos.x, y: p.pos.y, z: p.pos.z }, rotation: p.rotation || 'NONE', mirror: p.mirror || 'NONE' };
        const a = { file, placement, bots: spec.bots.map(String) };
        if (spec.name) a.name = String(spec.name).replace(/[^\w .-]/g, '').slice(0, 40) || 'litematic';
        if (spec.dim) a.dim = String(spec.dim);
        const view = await this._call('create_construct', a);
        this.jobs.set(view.id, view);
        return view;
    }

    /**
     * jobs.js `_buildFrom(b, origin, spec, structure, extra)`: the station builder (jobs/build.js) over the blueprint `b`, through the host
     * (rust/aipbot/src/host/service/builder.rs). The blueprint is written to the data dir's jobs/ as structure NBT first (as _buildFrom stores
     * it; the host reads the file by name), the crew is `spec.bots` (taken at creation, the job starts at once: `spec.start` is implied).
     * Resolves with the job view (also in `jobs`, kept fresh by the host's `job` events and `jobDetail`).
     */
    async _buildFrom(b, origin, spec, structure, extra = {}) {
        need(b && Array.isArray(b.blocks), 'blueprint missing');
        need(origin && ['x', 'y', 'z'].every((k) => Number.isInteger(origin[k])), 'origin {x,y,z} (whole numbers) missing');
        need(spec && Array.isArray(spec.bots) && spec.bots.length > 0 && spec.bots.every((n) => BOT_NAME.test(String(n))), 'spec.bots: the crew (BOT_RUNTIME=rust takes it at creation)');
        await this.ready; const dir = this._jobsDir();
        fs.mkdirSync(dir, { recursive: true });
        const file = `b${Date.now()}-${++this._upload}.nbt`;
        fs.writeFileSync(path.join(dir, file), require('../jobs/blueprint').write(b), { mode: 0o600 });
        const a = { file, origin: { x: origin.x, y: origin.y, z: origin.z }, bots: spec.bots.map(String), mode: ['layer', 'zlayer'].includes(spec.mode) ? spec.mode : 'area', window: Number(spec.window) || 0 };
        const zones = Math.floor(Number(spec.zones));
        if (zones) a.zones = Math.max(1, Math.min(8, zones));
        if (spec.tile) a.tile = spec.tile;
        if (spec.name || structure) a.name = String(spec.name || `build ${structure}`).replace(/[^\w .-]/g, '').slice(0, 40) || 'build';
        if (extra && extra.dim) a.dim = String(extra.dim);
        const view = await this._call('build_from', a);
        this.jobs.set(view.id, view);
        return view;
    }

    // ---- the pit job (jobs.js createPit, startJob, pauseJob; workers.js: through the host, rust/aipbot/src/host/service/pit.rs) ---------

    /**
     * jobs.js `createPit(spec)`: { name?, box: {x0, z0, x1, z1, top, bottom}, depot?, bots?, start?, force?, lanes?, method?, road?, plants?, dim? } (`range` is
     * not ported: name the bots). Async (the JS one is sync): resolves with the job view, which is also in `jobs` and is pushed again on every change.
     */
    async createPit(spec) {
        need(spec && typeof spec === 'object', 'spec missing');
        need(spec.range === undefined, 'range is not ported to BOT_RUNTIME=rust: name the bots');
        const a = {};
        for (const k of ['name', 'box', 'depot', 'bots', 'start', 'force', 'lanes', 'method', 'road', 'plants', 'dim']) if (spec[k] !== undefined && spec[k] !== null) a[k] = spec[k];
        const view = await this._call('create_pit', a);
        this.jobs.set(view.id, view);
        return view;
    }
    async startJob(id) { const v = await this._call('start_job', { id: String(id) }); this.jobs.set(v.id, v); return v; }
    /** views.js `_jobView(job)`: the host's view (the mirror is the view itself). */
    _jobView(job) { return job; }
    /** `pauseJob(id)`: a pit job's workers stop (pit.rs); a construct job's drives stop (each takes its own temporary blocks away first, as JS `_stopWorker` + drive.js leaving). The job is `paused`. */
    async pauseJob(id) { const v = await this._call('pause_job', { id: String(id) }); this.jobs.set(v.id, v); return v; }
    /** jobs.js `assign(id, names)`, `unassign(id, name)`, `unassignMany(id, names)`; workers.js `resumeBot(name)` (host: resume.rs, unit a3c). */
    async assign(id, names) { const v = await this._call('assign', { id: String(id), bots: [...names].map(String) }); this.jobs.set(v.id, v); return v; }
    async unassign(id, name) { return this.unassignMany(id, [name]); }
    async unassignMany(id, names) {
        if (!names || !names.length) return this.jobs.get(String(id)) || null;
        const v = await this._call('unassign', { id: String(id), bots: [...names].map(String) }); this.jobs.set(v.id, v); return v;
    }
    async resumeBot(name) { return this._call('resume_bot', { name: String(name) }); }
    /**
     * `jobDetail(id, o)`: the host's view of the job (construct: history, parked, stats; pit: report, recent units, regions, endReport); `o.build` adds what a test harness reads of the build (construct.js buildDetail:
     * reset, sinceMs, leftover, cells, items). `o.cells` go in calls of at most CLASSIFY_CELLS (the host's 4 KiB argument cap), their answers joined.
     */
    async jobDetail(id, o = {}) {
        const a = { id: String(id) };
        if (o && o.build) {
            a.build = true;
            for (const k of ['reset', 'items']) if (o[k]) a[k] = true;
            if (o.sinceMs) a.sinceMs = Math.max(0, Math.round(Number(o.sinceMs)));
            if (o.leftover) a.leftover = typeof o.leftover === 'string' ? o.leftover : true;
        }
        const cells = o && o.build && Array.isArray(o.cells) ? o.cells : null;
        if (cells && cells.length <= CLASSIFY_CELLS) a.cells = cells;
        const v = await this._call('job_detail', a);
        if (cells && cells.length > CLASSIFY_CELLS) {
            v.build.classified = [];
            for (let i = 0; i < cells.length; i += CLASSIFY_CELLS) v.build.classified.push(...(await this._call('job_detail', { id: String(id), build: true, cells: cells.slice(i, i + CLASSIFY_CELLS) })).build.classified);
        }
        this.jobs.set(v.id, v);
        return v;
    }
    /** `cancelJob(id)`: every bot's drive is cancelled (each takes its own temporary blocks away first). */
    async cancelJob(id) { const r = await this._call('cancel_job', { id: String(id) }); const j = this.jobs.get(id); if (j && j.state === 'running') j.state = 'cancelled'; return r; }
    /** jobs.js `deleteJob(id)` of a build job (host: service::build_admin): not while running or paused; the bots are freed, the job's blueprint copy removed. */
    async deleteJob(id) { const r = await this._call('delete_job', { id: String(id) }); this.jobs.delete(String(id)); return r; }
    /** jobs.js `repairJob(id)` of a build job: every stuck unit requeued, a finished job runs again. {requeued, job} */
    async repairJob(id) { const r = await this._call('repair_job', { id: String(id) }); if (r.job && r.job.id) this.jobs.set(r.job.id, r.job); return r; }
    /** index.js `_dirty()` for the parts run on this side (the structure library): the console refreshes; nothing of theirs is in state.json. */
    _dirty() { this.emit('change'); }
    /** `wrapJob(id)`: the build's wrap-up (only the temporary blocks are work from now on). */
    wrapJob(id) { return this._call('wrap_job', { id: String(id) }); }
    botDetail(name) { return this._call('bot_detail', { name }); }
    catalog() { return require('../operator/catalog').catalog(); }

    /** As WorkService.runCommand: {started, refused, via?}; the started commands are in the mirror (rec.cmd running) when it resolves. */
    async runCommand({ bots, command, args = {} }) {
        await this.ready;
        const r = await this._call('run_command', { bots, command, args });
        for (const [name, c] of Object.entries(r.cmds || {})) { const rec = this.bots.get(name); if (rec) { this._cmd(rec, { ...c, args }); } }
        const out = { started: r.started, refused: r.refused }; if (r.via) out.via = r.via;
        return out;
    }

    async setSettings(s) { const r = await this._call('set_settings', s); Object.assign(this._settings, r); return this.settings; }

    listSites() { return this._call('list_sites', {}); }
    /** Sync as in JS: the same rules (bot/sites.js) checked on the mirror at once, then the host (it also checks the block is not air: a refusal is a note). */
    addSite(s) {
        let site; try { site = this.sites.add(s); } catch (e) { throw new Problem(e.message); }
        this._call('add_site', { site: s }).catch((e) => { this.note('warn', `site ${s && s.name}: ${e.message}`); try { this.sites.remove(site.name); } catch (_) { /* gone */ } });
        return site;
    }
    removeSite(name) {
        let gone; try { gone = this.sites.remove(String(name)); } catch (e) { throw new Problem(e.message, 409); }
        need(gone, `no site ${String(name).slice(0, 24)}`, 404);
        this._call('remove_site', { name: String(name) }).catch((e) => this.note('warn', `site ${name}: ${e.message}`));
        return { ok: true };
    }
    isFixture(name, x, y, z) { const fx = require('../../skills/fixtures'); return fx.isBox(name) || fx.isBed(name) || !!this.sites.at(x, y, z); }

    /** The block at a cell from the host's world store (null when no bot has the chunk); `o.dim` / `o.bot`: only bots in that dimension / only that bot's world. Same shape as the JS service (library.js). */
    async blockAt(x, y, z, o = {}) { const R = require('./region'); R.checkBox({ x0: x, x1: x, y0: y, y1: y, z0: z, z1: z }); return this._call('block_at', { x, y, z, ...R.scopeArgs(R.checkScope(o)) }); }
    /** A box as `{palette, runs}` (region.js; at most MAX_CELLS cells: `readRegion(svc, box)` asks in slabs), from the host's world store. Same shape as the JS service. */
    async blocks(box, o = {}) { const R = require('./region'), b = R.checkBox(box); return this._call('blocks', { ...b, ...R.scopeArgs(R.checkScope(o)) }); }
    metrics() { return this._call('metrics', {}); }
    problemsView() { return this._call('problems', {}); }

    /** The server moved a bot (the host's `moved` event; the harness wraps this to count server moves): bots.js `_moved`'s note. */
    _moved(name, m) {
        const rec = this.bots.get(name); if (rec) { rec.lastMove = { ...m, at: Date.now() }; rec.moves = (rec.moves || 0) + 1; }
        const c = (v) => (v ? `${v.x} ${v.y} ${v.z}` : '?');
        this.note('info', `${name} was moved by the server ${m && m.dist} blocks (${m && m.why}): ${c(m && m.from)} -> ${c(m && m.to)}`);
    }

    async restore() {
        await this.ready;
        this._restored = true;
        try { return await this._call('restore', {}); } catch (e) {
            // a shared host that already runs (the console restarted, the host container did not): its roster and jobs stand, the views come at its next pass
            if (this.shared && e.code === 'conflict') { this.note('info', 'attached to the running bot host: its bots and jobs are kept'); return { attached: true }; }
            throw e;
        }
    }
    save() { return this._call('save', {}); }

    // ---- the work bot (its env and its scripts run in the host) ------------------------------------------------------------------------

    /**
     * The work env of a bot as the harness uses it (tags.js: `Object.assign(Object.create(svc.envFactory(bot, cancel)), {sites, policy})`, then
     * script.js `runScript(script, env, {cancel})`): runScript hands the script to `runRemote`, which runs it in the host on the bot's work env
     * (run_script) with the env's sites and policy, and resolves with the script's outcome ({ok, ended, steps, log, reason?, detail?}). The rest
     * of the env lives in the host: the other members throw 501.
     */
    envFactory(bot, cancel = { cancelled: false }) {
        const svc = this, name = bot && bot.username;
        need(typeof name === 'string' && this.bots.has(name), `no bot ${name}`, 404);
        const env = {
            bot, cancel, remote: true, sites: this.sites, policy: null, stations: {},
            here() { const p = bot.entity && bot.entity.position; return p ? { x: Math.floor(p.x), y: Math.floor(p.y), z: Math.floor(p.z) } : null; },
            runRemote(script, { cancel: c = cancel } = {}) { return svc._runScript(name, script, this.sites, this.policy, c); },
            dispose() {},
        };
        for (const m of ['exec', 'run', 'travel', 'command', 'climb', 'lift', 'back', 'goBack', 'inv', 'have', 'obtain', 'gather']) env[m] = () => { throw notPorted(`env.${m} (the work env runs in the host: scripts through runScript)`); };
        return env;
    }

    /** jobs.js `_pitPolicy(depot)`: the upkeep policy (pure: janitor.pitPolicy over this service's sites and settings). */
    _pitPolicy(depot) {
        return require('../bot/janitor').pitPolicy({ ...(depot ? { depot, storeMin: depot.minValue || 0 } : {}), sites: () => this.sites, discardWorn: () => this.settings.discardWorn !== false });
    }

    async _runScript(name, script, sites, policy, cancel) {
        await this.ready;
        const a = { name, script: { name: script.name, steps: script.steps } };
        if (sites && typeof sites.list === 'function') a.sites = { reach: sites.reach, list: sites.list().map(siteWire) };
        if (policy) a.policy = policyWire(policy);
        let r;
        try { r = await this._call('run_script', a); } catch (e) { return { ok: false, ended: 'error', steps: 0, log: [], reason: e.code || 'refused', detail: { why: String(e.message).slice(0, 200) } }; }
        const k = `${name}#${r.id}`;
        if (this._scriptDone.has(k)) { const v = this._scriptDone.get(k); this._scriptDone.delete(k); return v; }
        return new Promise((resolve) => {
            let sent = false;
            const t = setInterval(() => { if (cancel && cancel.cancelled && !sent) { sent = true; this._call('cancel', { name, id: r.id }).catch(() => {}); } }, 100);
            if (t.unref) t.unref();
            this._scripts.set(k, (res) => { clearInterval(t); resolve(res); });
        });
    }

    // ---- the stored scripts and routines (library.js; the store is files of the host's data dir: service::scripts, unit a3d) -------------

    listScripts() { return this._call('list_scripts', {}); }
    putScript(sc) { return this._call('put_script', { script: sc }); }
    deleteScript(name) { return this._call('delete_script', { name: String(name) }); }
    /** library.js startRoutine: the host runs the stored script over and over (until Stop, or five failures in a row); returns at once. */
    startRoutine(botName, scriptName, { pauseMs = 2000 } = {}) { return this._call('start_routine', { name: String(botName), script: String(scriptName), pauseMs }); }
    /** library.js runScript: the stored script once on the bot's work env in the host (run_script, as envFactory's runRemote): {ok, ended, steps, log}. */
    async runScript(botName, scriptName) {
        need(this.bots.has(botName), `no online bot ${botName}`, 404);
        const sc = (await this.listScripts()).find((s) => s.name === scriptName);
        need(sc, `no script ${String(scriptName).slice(0, 32)}`, 404);
        return this._runScript(botName, { name: sc.name, steps: sc.steps }, this.sites, null, { cancelled: false });
    }

    _endScripts(reason) {
        for (const [k, w] of [...this._scripts]) { this._scripts.delete(k); w({ ok: false, ended: 'cancelled', steps: 0, log: [], reason }); }
    }

    async stop() {
        if (this._closed) return;
        clearInterval(this._tempsTimer); clearTimeout(this._retrying);
        // a shared host (a sibling container) outlives this process: it saves, the bots go on; else the host stops with this service
        try { await Promise.race([this._call(this.shared ? 'save' : 'stop', {}), new Promise((r) => setTimeout(r, 10000))]); } catch (_) { /* gone already */ }
        this._closed = true;
        this._endScripts('disconnected');
        const child = this._child;
        if (child) await new Promise((r) => { const t = setTimeout(() => { try { child.kill('SIGKILL'); } catch (_) { /* gone */ } r(); }, 8000); child.once('exit', () => { clearTimeout(t); r(); }); });
        if (this._sock) this._sock.end();
    }
}

// The members of WorkService that need the work layer (jobs, scripts, the work bot's env) or the world on this side: not ported.
/** A site as the host's protocol takes it (closed keys). */
const SITE_KEYS = ['name', 'x', 'y', 'z', 'purpose', 'tags', 'dim', 'twin', 'leads', 'ender', 'label', 'via'];
function siteWire(s) { const o = {}; for (const k of SITE_KEYS) if (s[k] !== undefined && s[k] !== null) o[k] = s[k]; return o; }
/** janitor.pitPolicy as plain data (its functions read now, `sites` left out: the script's sites go separately). */
const POLICY_KEYS = ['freeLow', 'surplusTrip', 'freeTarget', 'neverToss', 'keep', 'dumpAll', 'storeMin', 'discardWorn', 'food', 'foodItem', 'depot', 'tempReserve', 'value', 'stack'];
function policyWire(p) { const o = {}; for (const k of POLICY_KEYS) { const v = typeof p[k] === 'function' ? p[k]() : p[k]; if (v !== undefined) o[k] = v; } return o; }

for (const m of ['_envFor', '_command', '_actView',
    'leavePit', 'kitBot',
    'botsInRange', 'inventory', 'moveStack', 'moveAllStacks', 'mapIndex', 'mapRegion', 'mapRefresh',
    'enderStorage', 'players', 'surface', 'survey', 'containersNear', 'nearbyEntities',
    'checkRange', 'dimensionsList', 'rcon']) {
    Object.defineProperty(RemoteWorkService.prototype, m, { value() { throw notPorted(m); }, writable: true, configurable: true });
}

// The console's Place page (a floor, a wall, a room of one block): the JS service's own methods (service/jobs.js), pure over the mirror (the bots'
// dimensions and limits), ending in this proxy's _buildFrom, i.e. a build job in the host (build_from).
{
    const Jobs = Object.values(require('./jobs'))[0];
    for (const m of ['_withRange', '_dimSpec', '_limits', 'createLayout', 'previewLayout']) Object.defineProperty(RemoteWorkService.prototype, m, Object.getOwnPropertyDescriptor(Jobs.prototype, m));
}

// The Litematica page (placements, preview, the build from a placement; material reads and supply over RCON): remote_litematica.js (unit a3a),
// installed after the list above, so its members replace the 501 ones.
require('./remote_litematica').install(RemoteWorkService);

// The structure library (service/structures.js: .nbt files in <dataDir>/structures, names by STRUCT_NAME, no bot) runs on this side, and a build
// from a stored structure (jobs.js createBuild: the structure read and edited here) ends in this proxy's _buildFrom: the blueprint is written to the
// host's jobs/ and the build job runs in the host (build_from). Only the console reads structures/: the host never needs them (unit a3b).
{
    const Structures = Object.values(require('./structures'))[0], Jobs = Object.values(require('./jobs'))[0];
    for (const m of Object.getOwnPropertyNames(Structures.prototype)) if (m !== 'constructor') Object.defineProperty(RemoteWorkService.prototype, m, Object.getOwnPropertyDescriptor(Structures.prototype, m));
    Object.defineProperty(RemoteWorkService.prototype, 'createBuild', Object.getOwnPropertyDescriptor(Jobs.prototype, 'createBuild'));
}

module.exports = { RemoteWorkService, RemoteBot, RemoteTemps, PROTOCOL, siteWire, policyWire };
