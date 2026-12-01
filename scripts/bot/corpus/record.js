'use strict';
// Parity corpus recorder (TASK-20261201-087, docs/proposed/BOT-RUST-v1.md section 4, format: docs/proposed/bot-rust/corpus.md). Loaded with `node --require`
// BEFORE anything else, it hooks the protocol client (minecraft-protocol's createClient, its serializers and its packet parser), mineflayer's createBot (the
// physics tick), the action layer (src/skills execute, src/skills/runner run) and the work service (WorkService methods), and writes per bot connection one
// file <dir>/<username>.evl.gz: one stream of events in the order this Node process handled them (every inbound packet with its bytes and decoded object,
// every outbound packet as serialized, one line per physics tick with the inputs and the state after it, every command and its result). Process-wide
// events (Math.random draws, work-service calls) go to <dir>/@process.evl.gz.
//
//   scripts/t26/run.sh N place_a.js NODE_ARGS=--require=./scripts/bot/corpus/record.js RUN=<run> [CORPUS_DIR=/out/corpus/<run>] [CORPUS_RAND=0]
//
// It changes nothing the bot does: it reads what the client already decoded and serialized, the bot's own state, and the commands' arguments and results.
// No listener that could change behaviour is added (no 'error' listener: client.emit is wrapped instead). Compression runs on the thread pool; the file is a
// chain of gzip members, each carrying its own size (extra field "AB"), written in order; whatever is still buffered at process exit is compressed synchronously.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const FORMAT = 4;                             // 4: read boundaries of `in` (r, m) and the command an input or out belongs to (c); 3: the body's inputs (ctl, look, call, frame, timer) and
                                              // the tick's clock (now, g); 2: negative zero as {"$f":"-0"} (1 wrote it as 0)
const BLOCK = 256 * 1024;                     // raw bytes per gzip member
const CAP = 64 * 1024;                        // largest encoded cmd args / result kept whole
const hr = () => Number(process.hrtime.bigint()) / 1e6;
const ROOT = path.join(__dirname, '..', '..', '..');

/** JSON of a decoded packet object: Buffers {"$b":base64}, BigInts {"$i":"decimal"}, non-finite numbers {"$f":"NaN"}, key order kept, undefined keys dropped.
 *  `b` (optional) is a budget {n}: encoding stops with CUT when the output passes it (command args and results can reach whole bots). With a budget, event
 *  emitters (bots, clients, services) become {"$class": name} and a cycle {"$cycle":1}. */
const CUT = new Error('cut');
const EventEmitter = require('events');
const { AsyncLocalStorage } = require('async_hooks');
/** FORMAT 4: the innermost recorded command of the same connection whose async context an input, a frame, a timer or an out packet runs in (field `c`, its
 *  cmd id; absent: reflexes, the crew's own calls, the service, net housekeeping, or another bot's command). */
const CMD = new AsyncLocalStorage();
const cmdOf = (conn) => { const x = CMD.getStore(); return x && x.conn === conn ? `"c":${x.id},` : ''; };
function enc(v, b, depth = 0, seen = null) {
    switch (typeof v) {
        case 'number': return Number.isFinite(v) ? (v === 0 && 1 / v < 0 ? '{"$f":"-0"}' : JSON.stringify(v)) : `{"$f":"${v}"}`;
        case 'string': if (b && (b.n -= v.length) < 0) throw CUT; return JSON.stringify(v);
        case 'boolean': return v ? 'true' : 'false';
        case 'bigint': return `{"$i":"${v.toString()}"}`;
        case 'undefined': case 'function': case 'symbol': return 'null';
        default: break;
    }
    if (v === null) return 'null';
    if (depth > 64) return '{"$deep":1}';
    if (v instanceof Uint8Array) {
        if (b && (b.n -= v.length * 1.34) < 0) throw CUT;
        return `{"$b":"${Buffer.from(v.buffer, v.byteOffset, v.byteLength).toString('base64')}"}`;
    }
    if (b) {
        if ((b.n -= 8) < 0) throw CUT;
        if (v instanceof EventEmitter) return `{"$class":${JSON.stringify((v.constructor && v.constructor.name) || '?')}}`;
        seen = seen || new Set();
        if (seen.has(v)) return '{"$cycle":1}';
        seen.add(v);
    }
    let s;
    if (Array.isArray(v) || ArrayBuffer.isView(v)) {
        s = '[';
        for (let i = 0; i < v.length; i++) s += (i ? ',' : '') + enc(v[i], b, depth + 1, seen);
        s += ']';
    } else if (v instanceof Map) s = `{"$m":${enc([...v.entries()], b, depth + 1, seen)}}`;
    else if (v instanceof Set) s = `{"$s":${enc([...v], b, depth + 1, seen)}}`;
    else {
        s = '{'; let first = true;
        for (const k of Object.keys(v)) {
            const x = v[k];
            if (x === undefined || typeof x === 'function' || typeof x === 'symbol') continue;
            s += (first ? '' : ',') + JSON.stringify(k) + ':' + enc(x, b, depth + 1, seen);
            first = false;
        }
        s += '}';
    }
    if (seen) seen.delete(v);
    return s;
}
/** enc with a size cap: a larger value becomes {"$cut":true,"keys":[its top-level keys],"kept":{ok, reason, ticks, ms, phases when present}}. */
function encCap(v) {
    try { return enc(v, { n: CAP }); } catch (e) {
        if (e !== CUT) return `{"$err":${JSON.stringify(String(e && e.message))}}`;
        const keep = {};
        if (v && typeof v === 'object') for (const k of ['ok', 'reason', 'ticks', 'ms', 'phases']) if (k in v) keep[k] = v[k];
        let kept = '{}';
        try { kept = enc(keep, { n: CAP }); } catch (_) { /* nothing kept */ }
        return `{"$cut":true,"keys":${JSON.stringify(v && typeof v === 'object' ? Object.keys(v).slice(0, 50) : [])},"kept":${kept}}`;
    }
}

/** One gzip member (RFC 1952) with FEXTRA subfield "AB" = the member's total size (u32 LE), so a reader can step from member to member. */
function member(raw, deflated) {
    const total = 10 + 2 + 8 + deflated.length + 8;
    const h = Buffer.alloc(20);
    h[0] = 0x1f; h[1] = 0x8b; h[2] = 8; h[3] = 4; h[9] = 255;
    h.writeUInt16LE(8, 10); h[12] = 0x41; h[13] = 0x42; h.writeUInt16LE(4, 14); h.writeUInt32LE(total, 16);
    const t = Buffer.alloc(8);
    t.writeUInt32LE(zlib.crc32(raw) >>> 0, 0); t.writeUInt32LE(raw.length >>> 0, 4);
    return Buffer.concat([h, deflated, t]);
}

/** One output file: lines buffered into blocks, each block deflated on the thread pool, written strictly in order. */
class Sink {
    constructor(file) {
        this.file = file; this.fd = fs.openSync(file, 'w'); this.parts = []; this.n = 0; this.q = []; this.closed = false;
        this.raw = 0; this.gz = 0; this.counts = {}; this.ms = 0;
    }
    line(kind, s) {
        if (this.closed) return;
        this.parts.push(s, '\n'); this.n += s.length + 1; this.raw += s.length + 1;
        this.counts[kind] = (this.counts[kind] || 0) + 1;
        if (this.n >= BLOCK) this.submit();
    }
    submit() {
        if (!this.parts.length) return;
        const b = { raw: Buffer.from(this.parts.join('')), gz: null };
        this.parts = []; this.n = 0;
        this.q.push(b);
        zlib.deflateRaw(b.raw, { level: 6 }, (err, d) => {
            if (this.closed) return;
            b.gz = err ? member(b.raw, zlib.deflateRawSync(b.raw, { level: 1 })) : member(b.raw, d);
            this.drain();
        });
    }
    drain() {
        while (this.q.length && this.q[0].gz) {
            const b = this.q.shift(), h = hr();
            try { fs.writeSync(this.fd, b.gz); this.gz += b.gz.length; } catch (_) { /* a full disk must not stop the test */ }
            this.ms += hr() - h;
        }
    }
    /** Synchronous: everything still buffered or in flight is compressed here, in order, and the file closed. */
    close() {
        if (this.closed) return;
        this.submit();
        this.closed = true;
        for (const b of this.q) {
            if (!b.gz) b.gz = member(b.raw, zlib.deflateRawSync(b.raw, { level: 6 }));
            try { fs.writeSync(this.fd, b.gz); this.gz += b.gz.length; } catch (_) { /* ditto */ }
        }
        this.q = [];
        try { fs.closeSync(this.fd); } catch (_) { /* already closed */ }
    }
}

function readVarInt(buf) {
    let v = 0, i = 0;
    for (; i < 5 && i < buf.length; i++) { v |= (buf[i] & 0x7f) << (7 * i); if (!(buf[i] & 0x80)) return [v, i + 1]; }
    return [-1, 0];
}

const S = { dir: null, sinks: [], conns: new Map(), proc: null, run: null, sha: null, t0: 0, h0: 0, rand: [], randT: 0, perf: null, perfHooked: false, digConn: null };
const now = () => Math.round((hr() - S.h0) * 100) / 100;

/** The recorder of one bot connection (one minecraft-protocol client). */
class Conn {
    constructor(client, username) {
        const k = (S.conns.get(username) || 0) + 1; S.conns.set(username, k);
        this.username = username; this.client = client; this.k = 0; this.cmdSeq = 0; this.invHash = null;
        // FORMAT 4 read boundaries: `reads` counts the socket's 'data' events (hookClient), `batch` the synchronous runs that emitted packets: a new run starts at
        // the first packet after a microtask checkpoint (an awaiting command resumes at that checkpoint, after every packet of the run)
        this.reads = 0; this.batch = 0; this.batchOpen = false;
        this.sink = new Sink(path.join(S.dir, k === 1 ? `${username}.evl.gz` : `${username}.${k}.evl.gz`));
        S.sinks.push(this);
        this.ev('hello', `{"e":"hello","format":${FORMAT},"version":${enc(client.version)},"username":${enc(username)},"run":${enc(S.run)},"sha":${enc(S.sha)},"t0":${S.t0},"conn":${k},` +
            `"pid":${process.pid},"script":${enc(path.basename(process.argv[1] || ''))},"world":${enc(process.env.T26_WORLD || null)},"profile":${enc(process.env.TW_PROFILE || null)},"speed":${enc(Number(process.env.GAME_SPEED || 1))},"recorder":"scripts/bot/corpus/record.js"}`);
    }
    ev(kind, s) { this.sink.line(kind, s); }
    inPkt(data, meta, buffer, full) {
        const h = hr();
        try {
            const [id, n] = readVarInt(buffer);
            if (!this.batchOpen) { this.batchOpen = true; this.batch++; queueMicrotask(() => { this.batchOpen = false; }); }
            let s = `{"e":"in","t":${now()},"r":${this.reads},"m":${this.batch},"s":"${meta.state}","id":${id},"n":${JSON.stringify(meta.name)},"b":"${buffer.subarray(n).toString('base64')}","o":${enc(data)}`;
            if (full && full.length > buffer.length) s += `,"rest":"${full.subarray(buffer.length).toString('base64')}"`;          // bytes the parser did not read
            this.ev('in', s + '}');
        } catch (e) { this.ev('err', `{"e":"err","t":${now()},"where":"in","msg":${enc(String(e && e.message))}}`); }
        this.sink.ms += hr() - h;
    }
    outPkt(state, name, params, buf) {
        const h = hr();
        try {
            const [id, n] = readVarInt(buf);
            this.ev('out', `{"e":"out","t":${now()},${cmdOf(this)}"s":"${state}","id":${id},"n":${JSON.stringify(name)},"b":"${buf.subarray(n).toString('base64')}","o":${enc(params)}}`);
            if (name === 'block_dig' && params && params.status === 0 && params.sequence === undefined) S.digConn = this;       // mineflayer's bot.dig (FORMAT 3 timers)
        } catch (e) { this.ev('err', `{"e":"err","t":${now()},"where":"out","msg":${enc(String(e && e.message))}}`); }
        this.sink.ms += hr() - h;
    }
    tick(bot) {
        const h = hr();
        try {
            const e = bot.entity || {}, p = e.position || {}, v = e.velocity || {};
            const c = {};
            for (const key of ['forward', 'back', 'left', 'right', 'jump', 'sprint', 'sneak']) c[key] = !!bot.getControlState(key);
            const rows = [];
            const slots = (bot.inventory && bot.inventory.slots) || [];
            for (let i = 0; i < slots.length; i++) { const it = slots[i]; if (it) rows.push([i, it.name, it.count]); }
            const rs = JSON.stringify(rows);
            let hsh = 0x811c9dc5;
            for (let i = 0; i < rs.length; i++) { hsh ^= rs.charCodeAt(i); hsh = Math.imul(hsh, 0x01000193); }
            const inv = (hsh >>> 0).toString(16).padStart(8, '0');
            const held = bot.heldItem ? [bot.heldItem.name, bot.heldItem.count] : null;
            const w = bot.currentWindow ? { id: bot.currentWindow.id, type: bot.currentWindow.type } : null;
            const eff = [];
            for (const x of Object.values(e.effects || {})) if (x) eff.push([x.id, x.amplifier, x.duration]);
            const st = { pos: [p.x, p.y, p.z], vel: [v.x, v.y, v.z], onGround: !!e.onGround, isInWater: !!e.isInWater, isInLava: !!e.isInLava,
                isCollidedHorizontally: !!e.isCollidedHorizontally, isCollidedVertically: !!e.isCollidedVertically,
                health: bot.health ?? null, food: bot.food ?? null, saturation: bot.foodSaturation ?? null, quickBarSlot: bot.quickBarSlot ?? null, held, inv, win: w, effects: eff };
            let s = `{"e":"tick","t":${now()},"k":${++this.k},"c":${enc(c)},"yaw":${enc(e.yaw)},"pitch":${enc(e.pitch)},"now":${enc(S.perf)},"st":${enc(st)}`;
            if (inv !== this.invHash) { this.invHash = inv; s += `,"rows":${rs}`; }              // the rows whenever the hash changes (first tick included)
            const g = bot.__fallGuard, gs = g ? enc({ on: !!g.on, maxFall: g.maxFall, allow: g.allow ? [...g.allow.entries()] : null }) : 'null';
            if (gs !== this.guard) { this.guard = gs; s += `,"g":${gs}`; }                      // the fall guard (src/build/fallguard.js) whenever it changed: null = not installed
            this.ev('tick', s + '}');
        } catch (err) { this.ev('err', `{"e":"err","t":${now()},"where":"tick","msg":${enc(String(err && err.message))}}`); }
        this.sink.ms += hr() - h;
    }
}

/** A Math.random batch goes out before the next process event (and at a ms boundary), so the process file keeps draws and calls in order. */
function flushRand() {
    if (!S.rand.length || !S.proc) { S.rand = []; return; }
    S.proc.line('rand', `{"e":"rand","t":${S.randT},"v":[${S.rand.join(',')}]}`);
    S.rand = [];
}
function procEv(kind, s) { if (!S.proc) return; flushRand(); S.proc.line(kind, s); }

function hookClient(client, username) {
    if (!client || client.__corpus) return client && client.__corpus;
    const c = new Conn(client, username);
    client.__corpus = c;
    const emit = client.emit;
    client.emit = function corpusEmit(ev, a, b, d, f) {
        if (!c.sink.closed) {
            if (ev === 'packet') c.inPkt(a, b, d, f);
            else if (ev === 'state') c.ev('state', `{"e":"state","t":${now()},"s":${enc(a)},"from":${enc(b)}}`);
            else if (ev === 'error') c.ev('err', `{"e":"err","t":${now()},"where":"client","msg":${enc(String(a && a.message || a).slice(0, 500))}}`);
            else if (ev === 'end') { c.ev('end', `{"e":"end","t":${now()},"reason":${enc(String(a))}}`); }
        }
        const r = emit.apply(this, arguments);
        if (ev === 'end') closeConn(c);
        return r;
    };
    const patch = (ser, state) => {
        if (!ser || ser.__corpus) return;
        ser.__corpus = true;
        const cpb = ser.createPacketBuffer;
        ser.createPacketBuffer = function corpusSerialize(packet) {
            const buf = cpb.call(this, packet);
            if (!c.sink.closed) c.outPkt(state, packet.name, packet.params, buf);
            return buf;
        };
    };
    const setSer = client.setSerializer;
    client.setSerializer = function corpusSetSerializer(state) {
        const r = setSer.call(this, state);
        patch(this.serializer, state); parsers.set(this.deserializer, { c, state });
        return r;
    };
    patch(client.serializer, client.state); parsers.set(client.deserializer, { c, state: client.state });
    // FORMAT 4: the socket's reads (prepended: counted before minecraft-protocol's pipeline sees the bytes)
    const onSocket = (sock) => { if (sock && !sock.__corpus) { sock.__corpus = true; sock.prependListener('data', () => { c.reads++; }); } };
    onSocket(client.socket);
    const setSocket = client.setSocket;
    if (typeof setSocket === 'function') client.setSocket = function corpusSetSocket(sock) { onSocket(sock); return setSocket.apply(this, arguments); };
    const raw = client.writeRaw;
    client.writeRaw = function corpusWriteRaw(buffer) {
        if (!c.sink.closed) c.ev('out', `{"e":"out","t":${now()},"s":"${client.state}","raw":true,"b":"${Buffer.from(buffer).toString('base64')}"}`);
        return raw.apply(this, arguments);
    };
    return c;
}
const parsers = new WeakMap();

function closeConn(c) {
    if (c.sink.closed) return;
    c.ev('stats', `{"e":"stats","t":${now()},"counts":${enc(c.sink.counts)},"raw":${c.sink.raw},"recMs":${Math.round(c.sink.ms)}}`);
    c.sink.close();
}

function hookTicks(bot) {
    const c = bot && bot._client && bot._client.__corpus;
    if (!c || bot.__corpusTicks) return;
    bot.__corpusTicks = true;
    bot.prependListener('physicsTick', () => { if (!c.sink.closed) c.tick(bot); });          // first listener: the state right after mineflayer's step, before anyone reacts
}

// ---- FORMAT 3: the body's inputs. What drives the Rust body (rust/aipbot/src/act) that is not a packet: control changes, looks, the calls of mineflayer's
// body helpers made outside src/skills/body.js, the body's frames, the timers of mineflayer's bot.dig, and performance.now() of each physics tick. A call
// made inside a frame (body.js) or inside mineflayer's dig (digging.js) belongs to the frame or the dig and is not recorded again.
const INPUTS = ['setControlState', 'look', 'swingArm', 'attack', 'useOn', 'activateItem', 'deactivateItem', 'setQuickBarSlot', 'dig', 'stopDigging', '_updateBlockState'];
const OWNED_BY = /[/\\](src[/\\]skills[/\\]body\.js|mineflayer[/\\]lib[/\\]plugins[/\\]digging\.js):/;
const v3 = (p) => (p && typeof p === 'object' ? [p.x, p.y, p.z] : null);
let nativeDig;
/** The held item as the dig time and the use key read it ([name, efficiency level] or null) and the helmet's aqua affinity. */
function heldOf(bot) {
    if (nativeDig === undefined) { try { nativeDig = require(path.join(ROOT, 'src/native/dig.js')); } catch (_) { nativeDig = null; } }
    const h = bot.heldItem, helmet = bot.inventory && bot.inventory.slots ? bot.inventory.slots[5] : null;
    const lv = (it, n) => { try { return nativeDig && it ? nativeDig.enchantLevel(it, n, bot.registry) : 0; } catch (_) { return 0; } };
    return { h: h ? [h.name, lv(h, 'efficiency')] : null, aq: lv(helmet, 'aqua_affinity') > 0 };
}
function callArgs(bot, name, a) {
    switch (name) {
        case 'setControlState': return { k: a[0], v: !!a[1] };
        case 'look': return { yaw: a[0], pitch: a[1], force: !!a[2] };
        case 'attack': case 'useOn': return { id: a[0] && a[0].id, more: a.slice(1) };
        case 'dig': {
            const b = a[0];
            let wt = null;
            try { wt = bot.digTime(b); } catch (_) { /* recorded as null */ }
            return { p: v3(b && b.position), force: a[1] ?? null, face: a[2] && typeof a[2] === 'object' ? v3(a[2]) : (a[2] ?? null), wt, ...heldOf(bot) };
        }
        case '_updateBlockState': return { p: v3(a[0]), s: a[1] };
        default: return { a };
    }
}
/** Wrap the first assignment of each input helper (mineflayer's plugin; the native physics' and any later wrapper go around it). */
function hookInputs(bot) {
    for (const name of INPUTS) {
        let cur;
        Object.defineProperty(bot, name, { configurable: true, enumerable: true, get() { return cur; }, set(fn) {
            if (cur || typeof fn !== 'function') { cur = fn; return; }
            cur = function corpusInput(...a) {
                const k = connOf(bot);
                if (k && !k.sink.closed && !(name === 'setControlState' && bot.getControlState && bot.getControlState(a[0]) === !!a[1])) {
                    const st = (new Error().stack || '').split('\n').slice(2).join('\n');
                    if (!OWNED_BY.test(st)) {
                        const ev = name === 'setControlState' ? 'ctl' : name === 'look' ? 'look' : 'call';
                        try { k.ev(ev, `{"e":"${ev}","t":${now()},"k":${k.k},${cmdOf(k)}${ev === 'call' ? `"n":"${name}",` : ''}"a":${encCap(callArgs(bot, name, a))}}`); } catch (_) { /* never stop the call */ }
                    }
                }
                return fn.apply(this, a);
            };
        } });
    }
}
/** mineflayer's dig timers (setTimeout finishDigging, the 350 ms swing interval): a `timer` event when each callback runs, in the dig's bot's file. */
function hookTimers() {
    const st = global.setTimeout, si = global.setInterval;
    // the dig's connection: the one that serialized the start packet just before (digging.js writes block_dig status 0, then arms both timers synchronously)
    const mark = (fn, kind, k) => function corpusTimer(...a) {
        if (k && !k.sink.closed) k.ev('timer', `{"e":"timer","t":${now()},"k":${k.k},${cmdOf(k)}"kind":"${kind}"}`);
        return fn.apply(this, a);
    };
    global.setTimeout = function corpusSetTimeout(fn, ms, ...a) {
        if (typeof fn === 'function' && fn.name === 'finishDigging' && S.digConn) return st.call(this, mark(fn, 'dig', S.digConn), ms, ...a);
        return st.call(this, fn, ms, ...a);
    };
    global.setInterval = function corpusSetInterval(fn, ms, ...a) {
        if (typeof fn === 'function' && ms === 350 && S.digConn && /swingArm/.test(Function.prototype.toString.call(fn))) return si.call(this, mark(fn, 'swing', S.digConn), ms, ...a);
        return si.call(this, fn, ms, ...a);
    };
}
/** src/skills/body.js: each frame after it was applied, with the held item it read (before Q / F changed it) and the crosshair hits it computed. */
function hookBody(Body) {
    const P = Body.prototype;
    if (P.__corpus) return;
    P.__corpus = true;
    let seq = 0;
    const cross = P.crosshair;
    P.crosshair = function corpusCrosshair() {
        const r = cross.apply(this, arguments);
        if (this.__corpusHits) this.__corpusHits.push(r ? (r.kind === 'entity' ? { e: r.entity && r.entity.id, d: r.dist } : { c: v3(r.block && r.block.position), f: r.face, p: v3(r.point), d: r.dist }) : null);
        return r;
    };
    const record = (body, frame, rel, held) => {
        const k = connOf(body.bot);
        if (!k || k.sink.closed) return;
        const hits = body.__corpusHits || [];
        body.__corpusHits = null;
        if (!body.__corpusId) body.__corpusId = ++seq;
        try { k.ev('frame', `{"e":"frame","t":${now()},"k":${k.k},${cmdOf(k)}"b":${body.__corpusId},${rel ? '"rel":1,' : ''}"f":${encCap(frame)},"x":${enc(hits)},"held":${enc(held)}}`); } catch (_) { /* never stop the frame */ }
    };
    const apply = P.apply;
    P.apply = function corpusApply(frame) {
        if (this.__corpusRel) return apply.apply(this, arguments);
        this.__corpusHits = [];
        const held = heldOf(this.bot);
        try { return apply.apply(this, arguments); } finally { record(this, frame || {}, false, held); }
    };
    const release = P.release;
    P.release = function corpusRelease() {
        this.__corpusHits = []; this.__corpusRel = true;
        const held = heldOf(this.bot);
        try { return release.apply(this, arguments); } finally { this.__corpusRel = false; record(this, {}, true, held); }
    };
}

/** The connection a bot's command belongs to (its client's recorder). */
const connOf = (bot) => (bot && bot._client && bot._client.__corpus) || null;

function wrapCmd(layer, inner, nameOf) {
    const depth = new WeakMap();
    return function corpusCmd(bot, a, args, o) {
        const c = connOf(bot);
        if (!c || c.sink.closed) return inner.apply(this, arguments);
        const id = ++c.cmdSeq, d = depth.get(bot) || 0;
        const h = hr();
        try { c.ev('cmd', `{"e":"cmd","t":${now()},"id":${id},"layer":"${layer}","d":${d},"k":${c.k},"name":${enc(nameOf(a))},"args":${encCap(args)},"opts":${encCap(o)}}`); } catch (_) { /* never stop the command */ }
        c.sink.ms += hr() - h;
        depth.set(bot, d + 1);
        const done = (res, err) => {
            depth.set(bot, d);
            if (c.sink.closed) return;
            const h2 = hr();
            try { c.ev('res', `{"e":"res","t":${now()},"id":${id},"k":${c.k},${err ? `"throw":${enc(String(err && err.stack || err).slice(0, 1500))}` : `"r":${encCap(res)}`}}`); } catch (_) { /* ditto */ }
            c.sink.ms += hr() - h2;
        };
        let p;
        const self = this, argv = arguments;
        try { p = CMD.run({ conn: c, id }, () => inner.apply(self, argv)); } catch (e) { done(null, e); throw e; }
        if (p && typeof p.then === 'function') return p.then((r) => { done(r, null); return r; }, (e) => { done(null, e); throw e; });
        done(p, null);
        return p;
    };
}

// read-only views and helpers of the work service the console polls; everything else (bots, jobs, sites, commands, materials, settings) is recorded
const SVC_SKIP = new Set(['catalog', 'botDetail', 'nearbyEntities', 'containersNear', 'problemsView', 'displayState', 'inventory', 'botsInRange', 'dimensionsList', 'listSites',
    'isFixture', 'listScripts', 'litematicPreview', 'materialStock', 'materialCheck', 'players', 'getStructure', 'structureFile', 'listStructures', 'structureDetail', 'structureLayer',
    'jobDetail', 'harnessBots', 'status', 'mapIndex', 'mapRegion', 'note', 'save', 'setInterval', 'rcon', 'on', 'once', 'emit']);
function wrapService(WorkService) {
    let seq = 0;
    for (const name of Object.getOwnPropertyNames(WorkService.prototype)) {
        if (name === 'constructor' || name.startsWith('_') || SVC_SKIP.has(name)) continue;
        const desc = Object.getOwnPropertyDescriptor(WorkService.prototype, name);
        if (!desc || typeof desc.value !== 'function') continue;
        const inner = desc.value;
        Object.defineProperty(WorkService.prototype, name, { ...desc, value: function corpusSvc(...args) {
            const id = ++seq;
            procEv('cmd', `{"e":"cmd","t":${now()},"id":${id},"layer":"svc","name":"${name}","args":${encCap(args)}}`);
            const done = (res, err) => procEv('res', `{"e":"res","t":${now()},"id":${id},${err ? `"throw":${enc(String(err && err.message || err).slice(0, 1500))}` : `"r":${encCap(res)}`}}`);
            let p;
            try { p = inner.apply(this, args); } catch (e) { done(null, e); throw e; }
            if (p && typeof p.then === 'function') return p.then((r) => { done(r, null); return r; }, (e) => { done(null, e); throw e; });
            done(p, null);
            return p;
        } });
    }
}

function install({ dir = process.env.CORPUS_DIR || path.join('/out/corpus', process.env.RUN || `r${Date.now().toString(36)}`), rand = process.env.CORPUS_RAND !== '0' } = {}) {
    const skillsIndex = require.resolve(path.join(ROOT, 'src/skills/index.js'));
    if (require.cache[skillsIndex]) throw new Error('scripts/bot/corpus/record.js: src/skills was loaded before the recorder (load it with node --require)');
    fs.mkdirSync(dir, { recursive: true });
    Object.assign(S, { dir, run: process.env.RUN || null, sha: process.env.RUN_SHA || null, t0: Date.now(), h0: hr() });
    S.proc = new Sink(path.join(dir, '@process.evl.gz'));
    S.proc.line('hello', `{"e":"hello","format":${FORMAT},"version":null,"username":"@process","run":${enc(S.run)},"sha":${enc(S.sha)},"t0":${S.t0},"pid":${process.pid},"script":${enc(path.basename(process.argv[1] || ''))},"world":${enc(process.env.T26_WORLD || null)},"recorder":"scripts/bot/corpus/record.js"}`);

    // the protocol client: every connection, from the handshake on
    const mcPath = require.resolve('minecraft-protocol', { paths: [ROOT] });
    const mc = require(mcPath);
    const createClient = mc.createClient;
    mc.createClient = function corpusCreateClient(options) {
        const client = createClient.apply(this, arguments);
        try { hookClient(client, String(client.username || (options && options.username) || 'unknown').replace(/[^A-Za-z0-9_]/g, '_')); } catch (e) { console.error(`[corpus] ${e.message}`); }
        return client;
    };
    // packets the parser could not decode (dropped by minecraft-protocol, never emitted): their bytes
    const { FullPacketParser } = require(require.resolve('protodef', { paths: [path.dirname(mcPath)] }));
    const parse = FullPacketParser.prototype.parsePacketBuffer;
    FullPacketParser.prototype.parsePacketBuffer = function corpusParse(buffer) {
        try { return parse.call(this, buffer); } catch (e) {
            const p = parsers.get(this);
            if (p && !p.c.sink.closed) { const [id, n] = readVarInt(buffer); p.c.ev('bad', `{"e":"bad","t":${now()},"s":"${p.state}","id":${id},"b":"${buffer.subarray(n).toString('base64')}","msg":${enc(String(e && e.message).slice(0, 300))}}`); }
            throw e;
        }
    };
    // mineflayer: the physics tick of every bot
    const mf = require(require.resolve('mineflayer', { paths: [ROOT] }));
    const createBot = mf.createBot;
    mf.createBot = function corpusCreateBot() {
        // performance.now() as the physics loop reads it (src/transport/time_scale.js has replaced it by now): the last value is the tick's `now`
        if (!S.perfHooked) {
            S.perfHooked = true;
            const { performance } = require('perf_hooks');
            const pn = performance.now;
            performance.now = function corpusNow() { const v = pn.call(this); S.perf = v; return v; };
        }
        const bot = createBot.apply(this, arguments);
        try { hookTicks(bot); hookInputs(bot); } catch (e) { console.error(`[corpus] ${e.message}`); }
        return bot;
    };
    // the action layer and the work service
    const runner = require(path.join(ROOT, 'src/skills/runner.js'));
    runner.run = wrapCmd('run', runner.run, (fn) => (fn && fn.name) || 'anonymous');
    const index = require(skillsIndex);
    index.execute = wrapCmd('execute', index.execute, (n) => n);
    hookBody(require(path.join(ROOT, 'src/skills/body.js')).Body);
    hookTimers();
    try { wrapService(require(path.join(ROOT, 'src/work/service/index.js')).WorkService); } catch (e) { console.error(`[corpus] work service not hooked: ${e.message}`); }
    // Math.random: the draws, batched per millisecond (the values are passed through unchanged)
    if (rand) {
        const random = Math.random;
        Math.random = function corpusRandom() {
            const v = random();
            const t = now();
            if (S.rand.length && (t - S.randT >= 1 || S.rand.length >= 512)) flushRand();
            if (!S.rand.length) S.randT = t;
            S.rand.push(v);
            return v;
        };
    }
    // flush at least every 5 s (a killed process loses at most that), close everything at exit (synchronously)
    const timer = setInterval(() => { flushRand(); for (const c of S.sinks) if (!c.sink.closed) c.sink.submit(); S.proc.submit(); }, 5000);
    if (timer.unref) timer.unref();
    process.on('exit', () => {
        for (const c of S.sinks) closeConn(c);
        flushRand();
        const u = process.cpuUsage();
        const recMs = S.sinks.reduce((a, c) => a + c.sink.ms, 0);
        S.proc.line('stats', `{"e":"stats","t":${now()},"counts":${enc(S.proc.counts)},"raw":${S.proc.raw},"conns":${S.sinks.length},"recMsAll":${Math.round(recMs)},"cpuMs":${Math.round((u.user + u.system) / 1000)},"wallMs":${Math.round(hr() - S.h0)}}`);
        S.proc.close();
    });
    console.log(`[corpus] recording to ${dir} (format ${FORMAT})`);
    return S;
}

module.exports = { install, enc, member, Sink, FORMAT };
// Loaded with --require: install at once.
if (require.main !== module && module.parent && module.parent.id === 'internal/preload') install();
