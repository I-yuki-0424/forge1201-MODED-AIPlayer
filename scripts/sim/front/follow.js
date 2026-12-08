'use strict';
// The harness clock that FOLLOWS the Rust host's game clock (BOT_RUNTIME=rust on the simulator, `aipbot sim serve --pace follow`;
// docs/proposed/bot-rust/harness-clock.md). Loaded by scripts/bot/sim_clock.js when SIM_PACE=follow, before the test script.
//
// One clock for the harness and the game: Date.now, performance.now and the timers of this process run on front/clock.js's virtual clock
// (external mode), and that clock moves only when the host says where its game is (`clock` events, one per tick while the game is paced,
// one when a grant is reached). Then the harness's sleeps, polls and limits are game time whatever the CPU does: a host that falls behind
// slows the harness with it (sim.md section 8's "two clocks" are one).
//
// Grants: when the harness has nothing in flight (no RCON command and no host request unanswered: counted by wrapping Rcon.command /
// connect and RemoteWorkService._call) and only timers to wait for, nothing it can do happens before its next timer, so it tells the host
// `clock {until: <that timer's game time>}` and the host runs the game as fast as the CPU allows up to there. Any request withdraws the
// grant on the host (the harness acts again: the game stands still until the next grant).
//
// Order: the host writes the views and the finished commands of a reached grant before its clock event, on every connection. The test's
// RemoteWorkService has its own connection; it forwards the clock events it reads (`process.emit('aipbot:clock', t)`), and this clock
// follows that connection's time once it is attached (this connection's before), so a timer never fires before the mirror it reads holds
// that time; the events of a tick come before its clock line and are handled before the clock moves (`later`).
// Determinism (unit SIMDET, docs/proposed/efficiency/unit-SIMDET.md): the host's game stands still unless a grant runs (no paced ticks
// while the harness acts), so a request takes effect at the tick the game stopped at, and every tick depends only on the game state.
// A host that goes away: the clock goes on at SIM_SPEED x wall by itself (the test then fails on its requests, it does not hang).
const net = require('net');
const path = require('path');
const { install } = require('./clock');

const ROOT = path.join(__dirname, '..', '..', '..');

function follow({ socket, speed = 20, log = (m) => console.log(m) }) {
    let sock = null, buf = '', own = 0, remote = null, actsOwn = 0, actsRemote = 0, inflight = 0, granted = 0, id = 0, wantRef = true, fallback = null, checking = false;
    const stats = { events: 0, grants: 0, requests: 0 };
    // the clock's keep-alive (front/clock.js keepAlive): the host connection, or the stand-in driver once the host is gone
    const keep = { ref() { wantRef = true; const d = sock || fallback; if (d) d.ref(); }, unref() { wantRef = false; const d = sock || fallback; if (d) d.unref(); } };
    const ep = Number(process.env.SIM_EPOCH_MS);
    const clk = install(speed, () => {}, { external: keep, epoch: Number.isFinite(ep) && ep > 0 ? ep : undefined });
    // the service connection's time once it is attached (its mirror and its events are then of that time, whatever the other connection
    // read already; unit SIMDET: the smaller of the two let a handler see a time that depended on how the lines were split into reads)
    const now = () => (remote === null ? own : remote);

    // Outside clients (unit SIMDET2): a client of the test's own that connects to the simulator's TCP game port (place_c's sharing bot,
    // createBot to MC_HOST:MC_PORT) is not a host request. Its packets used to reach the server at whatever tick the game had run to
    // when the bytes crossed the socket (wall time). Now the host's clock events carry its counts of that traffic (`ext`: connections,
    // closed, bytes in, bytes out; it also ends a grant at a tick that sent such a client anything) and the harness grants only when
    // its own sockets agree: every connection made and every one ended has reached the host, every byte written has reached the
    // server's side, every byte the server queued has been read here (and handled: the check runs after the read's handlers).
    const GAME_PORT = Number(process.env.SIM_GAME_PORT ? String(process.env.SIM_GAME_PORT).split(':').pop() : process.env.MC_PORT || 25565);
    // The server's bytes for an outside client are handed to it only once the clock stands at the tick they were sent in: the host's
    // clock event of that tick (its `ext` bytes out) and the TCP bytes come on two sockets in either order, and a client that read them
    // before the clock moved started its timers (place_c: the sleep after the share) one tick earlier in some runs.
    // The counts come only on this connection's clock events, while the clock may move on the service connection's (`now`): a harness that
    // acted at t (a timer, then a request) and granted before this connection's clock event of t was read compared its clients with the
    // counts of t-1 and missed what the server sent at t; the client then read it and answered while the grant ran, at a wall-time tick
    // (unit pcdet: place_c's sharing bot answered the chunk batch of t675 at t676 in one run and t677 in the next). So with an outside
    // client, a grant waits for this connection's clock event of the current time too (`extT`).
    const outside = [], extAt = []; let hostExt = [0, 0, 0, 0], extT = -1, unsettled = 0, seq = 0, covered = 0;
    // All of it at once (unit pcdet): the bridge thread takes the server's bytes at wall times, so one tick's packets reached the client in
    // one TCP read in one run and in two in the next. Handed over read by read, the client's answer to the first part (place_c: the
    // Syncmatica custom_payload of t661) ran before or after its handling of the second (that tick's chunk batch), and its two packets went
    // out in either order. So nothing is handed over until every byte up to the current tick's count has crossed the socket, and then each
    // socket gets those bytes as ONE data event: what the client reads, and in what pieces, depends only on game time.
    const deliver = () => {
        while (extAt.length && extAt[0][0] <= clk.game) covered = extAt.shift()[1];
        if (seq < covered && !outside.some((s) => s.simHeld.some((e) => e.end === null))) return;   // a socket that ended has nothing more to come
        for (const s of outside) {
            const parts = [];
            const flush = () => {
                if (!parts.length) return;
                const b = parts.length === 1 ? parts[0] : Buffer.concat(parts);
                parts.length = 0; s.simRead += b.length;
                s.simEmit.call(s, 'data', b);
            };
            while (s.simHeld.length && (s.simHeld[0].end === null || s.simHeld[0].end <= covered)) {
                const e = s.simHeld.shift();
                if (e.ev === 'data' && Buffer.isBuffer(e.a[0])) { parts.push(e.a[0]); continue; }
                flush();
                if (e.ev === 'data') s.simRead += e.a[0].length;
                s.simEmit.call(s, e.ev, ...e.a);
            }
            flush();
        }
    };
    const origConnect = net.Socket.prototype.connect;
    net.Socket.prototype.connect = function connectCounted(...a) {
        const o = Array.isArray(a[0]) ? a[0][0] : a[0];
        const port = o && typeof o === 'object' ? o.port : o;
        if (o && !(typeof o === 'object' && o.path) && Number(port) === GAME_PORT && !outside.includes(this)) {
            outside.push(this);
            this.simHeld = []; this.simRead = 0; this.simEmit = this.emit;
            this.emit = function heldEmit(ev, ...b) {
                if (ev === 'data') { seq += b[0].length; this.simHeld.push({ ev, a: b, end: seq }); }
                else if ((ev === 'end' || ev === 'close') && this.simHeld.length) this.simHeld.push({ ev, a: b, end: null });
                else return this.simEmit.call(this, ev, ...b);
                deliver(); later();
                return true;
            };
            this.once('connect', () => { this.simConnected = true; later(); });
            this.once('close', later);
        }
        return origConnect.apply(this, a);
    };
    const extReady = () => {
        if (!outside.length) return true;
        if (extT < now()) return false;   // this connection's counts of the current time are not in yet (its clock event calls `later` again)
        const live = outside.filter((s) => s.simConnected || (s.connecting && !s.destroyed)), on = outside.filter((s) => s.simConnected);
        const ended = on.filter((s) => s.writableEnded || s.destroyed), open = on.length > ended.length;
        const wrote = on.reduce((a, s) => a + s.bytesWritten, 0), read = on.reduce((a, s) => a + s.simRead, 0);
        return hostExt[0] >= live.length && hostExt[1] >= ended.length && hostExt[2] >= wrote && (!open || read >= hostExt[3]);
    };

    /** The harness is parked: nothing in flight, its next timer in the future -> ask the host to run there unpaced. */
    const check = () => {
        if (checking) return; checking = true;
        setImmediate(() => {
            checking = false;
            if (!sock || fallback || inflight > 0) return;
            if (!extReady()) {
                // a client that never settles (its socket died unread) must not hang the test: after 5 s of wall time the harness grants anyway
                if (!unsettled) { unsettled = clk.real.now(); clk.real.setTimeout(check, 5100); return; }
                if (clk.real.now() - unsettled < 5000) return;
                log(`[det] outside client not settled after 5 s at t${Math.round(clk.game / 50)}: host ${hostExt.join(',')}, harness ${outside.length} sockets`);
            }
            unsettled = 0;
            if (remote !== null && (actsRemote < actsOwn || remote < own)) return;   // the service's connection has not handled an event or a time this one has seen
            const due = clk.nextDue(); if (due === null) return;
            const until = Math.ceil(due / 50) * 50;
            if (until <= clk.game || until === granted) return;
            granted = until; stats.grants++;
            if (trace) trace(`grant ${until / 50}`);
            sock.write(JSON.stringify({ v: 1, id: ++id, m: 'clock', a: { until } }) + '\n');
        });
    };
    const moved = () => { const t = now(); if (t > clk.game) clk.advance(t); deliver(); if (granted && clk.game >= granted) granted = 0; check(); };
    // A clock line ends the host's output of its tick (views, events, then the time). The clock moves (and the timers fire) only after
    // everything read before it is handled, its promise chains included: a timer at t then sees the events of t however the lines were
    // split into reads (unit SIMDET: moved at once, a poll at t saw a command still running or done depending on the read boundary).
    let pend = false;
    const later = () => { if (pend) return; pend = true; setImmediate(() => { pend = false; moved(); }); };
    clk.onTimer(check);

    // in-flight requests of the harness: RCON (src/rl/rcon.js) and the host's socket (src/work/service/remote.js)
    // SIM_TRACE=1: every request and grant with the game time (two runs that part show where the harness acted differently; unit SIMDET)
    const trace = ['1', '2', 'ext'].includes(process.env.SIM_TRACE) ? (m) => log(`[follow] t${Math.round(clk.game / 50)} ${m}`) : null;
    const counted = (fn) => function countedRequest(...a) {
        if (trace) trace(`req ${String(a[0]).slice(0, 80)}`);
        inflight++; stats.requests++; granted = 0;
        let p; try { p = fn.apply(this, a); } catch (e) { inflight--; check(); throw e; }
        Promise.resolve(p).then(() => { inflight--; check(); }, () => { inflight--; check(); });
        return p;
    };
    const { Rcon } = require(path.join(ROOT, 'src/rl/rcon.js'));
    Rcon.prototype.command = counted(Rcon.prototype.command);
    Rcon.prototype.connect = counted(Rcon.prototype.connect);
    const { RemoteWorkService } = require(path.join(ROOT, 'src/work/service/remote.js'));
    RemoteWorkService.prototype._call = counted(RemoteWorkService.prototype._call);
    process.on('aipbot:clock', (t) => {
        // attached (its first clock event) or detached: the two connections' counts of acting events start level
        if ((remote === null) !== (t === null)) actsRemote = actsOwn;
        remote = t === null ? null : Number(t); later();
    });
    process.on('aipbot:act', () => { actsRemote++; check(); });

    const goAlone = (why) => {
        if (fallback) return;
        log(`[sim-clock] the host's clock is gone (${why}): the harness clock runs on at x${speed} by itself`);
        remote = null;
        fallback = clk.real.setInterval(() => { own = clk.game + 50; moved(); }, Math.max(1, 50 / speed));
        if (!wantRef) fallback.unref();
    };
    sock = net.createConnection(socket);
    if (!wantRef) sock.unref();
    sock.setEncoding('utf8');
    sock.on('connect', () => sock.write(JSON.stringify({ v: 1, id: ++id, m: 'clock', a: { until: 0 } }) + '\n'));
    sock.on('data', (d) => {
        buf += d; let k;
        while ((k = buf.indexOf('\n')) >= 0) {
            const line = buf.slice(0, k); buf = buf.slice(k + 1);
            let v; try { v = JSON.parse(line); } catch (_) { continue; }
            if (v.ev === 'clock' && v.d && Number.isFinite(v.d.t)) {
                stats.events++; own = Math.max(own, v.d.t); extT = Math.max(extT, v.d.t);
                // the outside clients' traffic moved: a grant that was running was cut there (sim.rs), grant again once settled
                if (Array.isArray(v.d.ext) && v.d.ext.join() !== hostExt.join()) { hostExt = v.d.ext.map(Number); extAt.push([v.d.t, hostExt[3]]); granted = 0; if (trace) trace(`ext ${v.d.t / 50} ${hostExt.join(',')}`); }
                later();
            }
            // an event the harness may act on (a finished command, a script's end): the host withdrew the grant (clock.rs acts_on); grant again once parked
            else if (v.ev && v.ev !== 'views' && v.ev !== 'note') { actsOwn++; granted = 0; check(); }
            else if (v.id && v.ok && v.r && Number.isFinite(v.r.t)) {
                if (v.r.follow === false) goAlone('the host does not follow grants (aipbot sim serve without --pace follow)');
                else { own = Math.max(own, v.r.t); later(); }
            }
        }
    });
    sock.on('error', (e) => goAlone(e.message));
    sock.on('close', () => { sock = null; goAlone('connection closed'); });
    process.on('exit', () => log(`[sim-clock] game ${(clk.game / 1000).toFixed(1)} s, ${stats.events} clock events, ${stats.grants} grants, ${stats.requests} requests counted`));
    return { clk, stats, get inflight() { return inflight; } };
}

module.exports = { follow };
