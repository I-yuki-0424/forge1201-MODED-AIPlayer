'use strict';
// Parity corpus recorder (TASK-20261201-087, docs/implemented/BOT-RUST-v1.md section 4, format: docs/proposed/bot-rust/corpus.md). Loaded with `node --require`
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

const FORMAT = 8;                             // 8 (builder): a station builder's unit (builder/run.js runUnit) as a `work` command `builder_unit` (args {plan, unit}, opts: the
                                              // job's state the unit reads at its start), the other bots' places it reads (`builder_others`);
                                              // 8 (pit, docs/proposed/bot-rust/pit-jobs.md section 5): a pit job's plan (`pit_plan`) and each unit as a `work` command
                                              // `pit_unit` with the plan's shared state at its start (accepted cells, tree marks, lake fill, floor pending, wrap-up);
                                              // 8 (build crews): the claims (`crew_job`, `crew_claim`: the job's state, the seams' answers, the clock);
                                              // 7: the reflexes (work/bot/reflex.js): their timers when they fire (`timer` kind sleep with `rx`, also the timers of
                                              // src/skills/inputs.js they await), what they report (`fact` reflex: onEvent's name and detail) and the rules that switch them
                                              // off (`bot` __builderOwns, __noReflexUntil); the operator's journey as a `work` command;
                                              // 6: the work layer's scripts as commands (layer `work`: script, maintain; opts: the sites, the policy), the job's
                                              // hold-back of materials (`bot` __reserve, a Map as an object) and the walkers' event-loop turns (`timer` kind turn);
                                              // 5: the layers above the action layer as commands (layer `nav`: go, sweep, shelter, walk3, route, drive; layer `expert`: the
                                              // learned policies' decisions), the temporary-block registry's changes in every connection file (`temps`), the work layer's
                                              // per-bot rules (`bot`: __avoidFloor, __keep, __noCollect, __maxDrop, __noVines, __mineBox, __preempt) and the facts the walkers
                                              // read from it (`fact`), and the walkers' own waits (`timer` kind sleep);
                                              // 4: read boundaries of `in` (r, m) and the command an input or out belongs to (c); 3: the body's inputs (ctl, look, call, frame, timer) and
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
/** FORMAT 7: the connection of the bot whose reflex fired, entered by the `__preempt` hook in the reflex watcher's synchronous run (its timers' file). */
const RX = new AsyncLocalStorage();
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

const S = { dir: null, sinks: [], conns: new Map(), proc: null, run: null, sha: null, t0: 0, h0: 0, rand: [], randT: 0, perf: null, perfHooked: false, digConn: null, tempsIds: new WeakMap(), tempsList: [], tempsSeq: 0, fnSeq: 0 };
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
        // FORMAT 5: the registries that exist already, whole (their later changes follow as ops)
        for (const w of S.tempsList) { const T = w.deref(); if (T) this.ev('temps', tempsSnap(S.tempsIds.get(T), T)); }
        if (S.difficulty !== undefined) this.ev('fact', `{"e":"fact","t":${now()},"k":"difficulty","v":${enc(S.difficulty)}}`);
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
        // FORMAT 5: a wait of the walkers (`await sleep(ms)` in a nav command's own code): when it fires, in the walker's file
        const x = typeof fn === 'function' ? CMD.getStore() : null;
        if (x && x.layer === 'nav' && !x.conn.sink.closed) {
            const k = x.conn, id = x.id;
            return st.call(this, function corpusSleep(...b) { if (!k.sink.closed) k.ev('timer', `{"e":"timer","t":${now()},"k":${k.k},"c":${id},"kind":"sleep","ms":${enc(ms)}}`); return fn.apply(this, b); }, ms, ...a);
        }
        // FORMAT 7: a wait of a reflex (reflex.js `sleep`, and inputs.js `tick` / `sleep` it awaits): when it fires, in the reflex's bot's file. The reflexes
        // run outside any command (no `c`); which bot: the async context the `__preempt` hook entered when the reflex fired (RX)
        const rx = typeof fn === 'function' && !x ? RX.getStore() : null;
        if (rx) {
            const by = reflexArm();
            const k = by && rx.conn;
            if (k && !k.sink.closed) return st.call(this, function corpusReflexTimer(...b) { if (!k.sink.closed) k.ev('timer', `{"e":"timer","t":${now()},"k":${k.k},"kind":"sleep","rx":1,"by":"${by}","ms":${enc(ms)}}`); return fn.apply(this, b); }, ms, ...a);
        }
        return st.call(this, fn, ms, ...a);
    };
    // FORMAT 6: the walkers' event-loop turns (`await setImmediate`: a sliced search's slice boundaries): when each fires, in the walker's file. Between two
    // of them the JS search read the world as the packets before the marker left it (the replay re-reads the world there).
    // (2026-12-02, same FORMAT: also the walk planner's slices inside the action layer's commands, src/skills/planner.js planAsync / reachableAsync, `c` the
    // innermost command; a reader tells them from the walkers' by the layer of `c`. Older readers ignore `turn` outside nav: their actors record timers.)
    const sim = global.setImmediate;
    const PLANNER = /[/\\]src[/\\]skills[/\\]planner\.js:/;
    global.setImmediate = function corpusSetImmediate(fn, ...a) {
        const x = typeof fn === 'function' ? CMD.getStore() : null;
        if (x && !x.conn.sink.closed && (x.layer === 'nav' || PLANNER.test(new Error().stack || ''))) {
            const k = x.conn, id = x.id;
            return sim.call(this, function corpusTurn(...b) { if (!k.sink.closed) k.ev('timer', `{"e":"timer","t":${now()},"k":${k.k},"c":${id},"kind":"turn"}`); return fn.apply(this, b); }, ...a);
        }
        return sim.call(this, fn, ...a);
    };
    global.setInterval = function corpusSetInterval(fn, ms, ...a) {
        if (typeof fn === 'function' && ms === 350 && S.digConn && /swingArm/.test(Function.prototype.toString.call(fn))) return si.call(this, mark(fn, 'swing', S.digConn), ms, ...a);
        return si.call(this, fn, ms, ...a);
    };
}
/** FORMAT 7: which reflex code arms a timer: 'reflex' (work/bot/reflex.js), 'inputs' (src/skills/inputs.js called from a reflex), else null. From the call stack
 *  (with V8's async frames: an inputs.js wait awaited by a reflex names reflex.js further down). */
const REFLEX_JS = /[/\\]src[/\\]work[/\\]bot[/\\]reflex\.js:/, INPUTS_JS = /[/\\]src[/\\]skills[/\\]inputs\.js:/;
function reflexArm() {
    const st = new Error().stack || '';
    if (!REFLEX_JS.test(st)) return null;
    // the timer's own arming code must be the reflex's `sleep` or an inputs.js wait it awaits; a timer some helper arms on its own behalf (mineflayer's equip:
    // a 500 ms window timeout the reflex never waits for) is not the reflex's
    const first = st.split('\n').slice(2).find((l) => /\.js:\d+/.test(l) && !/record\.js:/.test(l)) || '';
    return INPUTS_JS.test(first) ? 'inputs' : REFLEX_JS.test(first) ? 'reflex' : null;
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
        try { p = CMD.run({ conn: c, id, layer }, () => inner.apply(self, argv)); } catch (e) { done(null, e); throw e; }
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
    // FORMAT 7: the operator's journey (commands.js `_journey(rec, cancel, args)`) as a command of layer `work` in its bot's file (`opts`: the sites route.js reads)
    const jr = WorkService.prototype._journey;
    if (typeof jr === 'function') {
        let svcNow = null;
        const w = wrapLayer('work', 'journey', jr, (a) => a[0] && a[0].bot, -1, (a) => a[2], () => ({ sites: sitesOf(svcNow && svcNow.sites) }));
        WorkService.prototype._journey = function corpusJourney(...a) { svcNow = this; return w.apply(this, a); };
    }
    // FORMAT 7: what a reflex reports (bots.js `_reflexEvent(rec, name, detail)`), in its bot's file, no command
    const re = WorkService.prototype._reflexEvent;
    if (typeof re === 'function') {
        WorkService.prototype._reflexEvent = function corpusReflex(rec, name, d) {
            const k = rec && connOf(rec.bot);
            if (k && !k.sink.closed) { try { k.ev('fact', `{"e":"fact","t":${now()},"k":"reflex","v":${encCap({ n: name, d })}}`); } catch (_) { /* never stop the reflex */ } }
            return re.apply(this, arguments);
        };
    }
}

// ---- FORMAT 5: the walkers and the experts (docs/proposed/bot-rust/nav-experts.md). What a replay of nav's `go` needs besides the inbound stream: the
// walker's calls as commands, the temporary-block registry it reads (every change, in every connection file, so each file has the registry's history in its
// own order), the work layer's per-bot rules, the facts it asks the work layer (other bots' positions, the dimension check, the pack's temporary blocks, the
// structure's cells), when its waits fired, and the learned policies' inputs and decisions (L3 on recorded inputs).
const tempsRec = (r) => ({ dim: r.dim, x: r.x, y: r.y, z: r.z, item: r.item, kind: r.kind, by: r.by, job: r.job, at: r.at });
const tempsSnap = (id, T) => `{"e":"temps","t":${now()},"i":${id},"op":"all","list":${enc([...T.map.values()].map(tempsRec))}}`;
const allConns = (fn) => { for (const c of S.sinks) if (!c.sink.closed) fn(c); };
/** src/work/bot/temps.js Temps: add / remove / load, in every open connection file (`i` = the registry's number in this process). */
function hookTemps(Temps) {
    const P = Temps.prototype;
    if (!P || P.__corpus) return;
    P.__corpus = true;
    const idOf = (T) => {
        let id = S.tempsIds.get(T);
        if (!id) { id = ++S.tempsSeq; S.tempsIds.set(T, id); S.tempsList.push(new WeakRef(T)); allConns((c) => c.ev('temps', tempsSnap(id, T))); }
        return id;
    };
    const add = P.add, remove = P.remove, load = P.load;
    P.add = function corpusTempsAdd() {
        const id = idOf(this), r = add.apply(this, arguments);
        if (r) allConns((c) => c.ev('temps', `{"e":"temps","t":${now()},${cmdOf(c)}"i":${id},"op":"add","r":${enc(tempsRec(r))}}`));
        return r;
    };
    P.remove = function corpusTempsRemove(dim, c0) {
        const id = idOf(this), r = remove.apply(this, arguments);
        if (r && c0) allConns((c) => c.ev('temps', `{"e":"temps","t":${now()},${cmdOf(c)}"i":${id},"op":"del","dim":${enc(dim)},"c":${enc([c0.x, c0.y, c0.z])}}`));
        return r;
    };
    // load sets `at` after its adds: the whole registry again
    P.load = function corpusTempsLoad() { const id = idOf(this), r = load.apply(this, arguments); allConns((c) => c.ev('temps', tempsSnap(id, this))); return r; };
}

const BOT_RULES = ['__avoidFloor', '__keep', '__noCollect', '__maxDrop', '__noVines', '__mineBox', '__preempt', '__reserve', '__builderOwns', '__noReflexUntil'];
/** The work layer's per-bot rules: every assignment (`bot` event; a function as {fn: id}); the structure's cells (`__keep`) answer once per cell and function (`fact` keep). */
function hookBotRules(bot) {
    for (const name of BOT_RULES) {
        let cur = bot[name];
        Object.defineProperty(bot, name, { configurable: true, enumerable: true, get() { return cur; }, set(v) {
            let rec = v instanceof Map ? Object.fromEntries(v) : v;          // FORMAT 6: __reserve is a Map (name -> count)
            if (typeof v === 'function') {
                if (!v.__corpusId) {
                    const id = ++S.fnSeq, inner = v, seen = new Map();
                    v = name !== '__keep' ? inner : function corpusKeep(x, y, z) {
                        const r = inner.apply(this, arguments), key = `${x},${y},${z}`;
                        if (!seen.has(key)) { seen.set(key, !!r); const k = connOf(bot); if (k && !k.sink.closed) k.ev('fact', `{"e":"fact","t":${now()},${cmdOf(k)}"k":"keep","f":${id},"c":[${x},${y},${z}],"v":${r ? 'true' : 'false'}}`); }
                        return r;
                    };
                    Object.defineProperty(v, '__corpusId', { value: id });
                }
                rec = { fn: v.__corpusId };
            }
            cur = v;
            const k = connOf(bot);
            if (name === '__preempt' && v === true && k) RX.enterWith({ conn: k });          // FORMAT 7: the reflex about to start runs in this bot's context
            if (k && !k.sink.closed) { try { k.ev('bot', `{"e":"bot","t":${now()},"k":${k.k},${cmdOf(k)}"n":"${name}","v":${encCap(rec === undefined ? null : rec)}}`); } catch (_) { /* never stop the bot */ } }
        } });
    }
}

/** A fact the walker read from the work layer, in the file of its bot, attributed to the running command. */
function fact(bot, k, v) {
    const c = connOf(bot);
    if (c && !c.sink.closed) { try { c.ev('fact', `{"e":"fact","t":${now()},${cmdOf(c)}"k":"${k}","v":${encCap(v === undefined ? null : v)}}`); } catch (_) { /* never stop the walk */ } }
}
/** The env a walker gets, with the work layer's answers recorded (spots, wrongDim, tempItem, profile) and the first `cancelled` it reads. Same prototype chain. */
function factEnv(env) {
    if (!env || typeof env !== 'object' || env.__corpusEnv) return env;
    const bot = env.bot, e = Object.create(env);
    Object.defineProperty(e, '__corpusEnv', { value: true });
    if (typeof env.spots === 'function') e.spots = function corpusSpots() { const v = env.spots.apply(this, arguments); fact(bot, 'spots', Array.isArray(v) ? v.map((s) => ({ name: s.name, x: s.x, y: s.y, z: s.z })) : v); return v; };
    if (typeof env.wrongDim === 'function') e.wrongDim = function corpusWrongDim() { const v = env.wrongDim.apply(this, arguments); fact(bot, 'wrongDim', !!v); return v; };
    if (typeof env.tempItem === 'function') e.tempItem = function corpusTempItem() { const v = env.tempItem.apply(this, arguments); fact(bot, 'tempItem', v); return v; };
    if (typeof env.profile === 'function') e.profile = function corpusProfile() { const v = env.profile.apply(this, arguments); fact(bot, 'profile', v && { minY: v.minY }); return v; };
    const base = env.cancel;
    if (base && typeof base === 'object') {
        let told = false;
        e.cancel = { get cancelled() { const v = !!base.cancelled; if (v && !told) { told = true; fact(bot, 'cancel', true); } return v; } };
    }
    return e;
}
/** A walker (layer nav): its call as a command of its bot's connection (`args` the target, `opts` its options), its env with the facts recorded. */
function wrapNav(name, inner, botOf, envAt) { return wrapLayer('nav', name, inner, botOf, envAt, (a) => a[1], (a) => a[2]); }
/** A command of `layer` (nav: the walkers; work, FORMAT 6: the scripts and the upkeep) in its bot's connection file. */
function wrapLayer(layer, name, inner, botOf, envAt, argsOf, optsOf) {
    return function corpusNav(...a) {
        const bot = botOf(a), c = connOf(bot);
        if (!c || c.sink.closed) return inner.apply(this, a);
        if (envAt >= 0) a[envAt] = factEnv(a[envAt]);
        const x = CMD.getStore(), d = x && x.conn === c ? 1 : 0, id = ++c.cmdSeq;
        try { c.ev('cmd', `{"e":"cmd","t":${now()},"id":${id},"layer":"${layer}","d":${d},"k":${c.k},"name":"${name}","args":${encCap(argsOf(a))},"opts":${encCap(optsOf(a))}}`); } catch (_) { /* never stop the walk */ }
        const done = (res, err) => { if (c.sink.closed) return; try { c.ev('res', `{"e":"res","t":${now()},"id":${id},"k":${c.k},${err ? `"throw":${enc(String(err && err.stack || err).slice(0, 1500))}` : `"r":${encCap(res)}`}}`); } catch (_) { /* ditto */ } };
        let p;
        const self = this;
        try { p = CMD.run({ conn: c, id, layer }, () => inner.apply(self, a)); } catch (e) { done(null, e); throw e; }
        if (p && typeof p.then === 'function') return p.then((r) => { done(r, null); return r; }, (e) => { done(null, e); throw e; });
        done(p, null);
        return p;
    };
}
/** FORMAT 6: a janitor policy as data (its functions resolved, the sites apart). */
function policyOf(p) {
    if (!p || typeof p !== 'object') return null;
    const out = {};
    for (const [k, v] of Object.entries(p)) { if (k === 'sites') continue; out[k] = typeof v === 'function' ? v() : v; }
    return out;
}
/** FORMAT 6: the sites a script or the upkeep reads (the registry's reach and list). */
function sitesOf(s) {
    const x = typeof s === 'function' ? s() : s;
    return x && typeof x.list === 'function' ? { reach: x.reach, list: x.list() } : null;
}
/** FORMAT 6: the work layer's scripts (script.js runScript) and the upkeep (janitor.js maintain) as commands of layer `work`. */
function hookWork() {
    const req = (p) => require(path.join(ROOT, p));
    const sc = req('src/work/bot/script.js');
    sc.runScript = wrapLayer('work', 'script', sc.runScript, (a) => a[1] && a[1].bot, -1, (a) => a[0],
        (a) => ({ sites: sitesOf(a[1] && a[1].sites), policy: policyOf(a[1] && a[1].policy), box: (a[1] && a[1].box) || null, within: (a[1] && a[1].within) || null }));
    const jn = req('src/work/bot/janitor.js');
    jn.maintain = wrapLayer('work', 'maintain', jn.maintain, (a) => a[0] && a[0].bot, -1, (a) => policyOf(a[1]), (a) => ({ sites: sitesOf(a[1] && a[1].sites) }));
}
/**
 * FORMAT 7 (builder, docs/proposed/bot-rust/builder.md): the Litematica station builder's decisions, in the file of the unit's bot. `bplan`: the blueprint and
 * the options a build job was planned from (once per job and connection, before its first unit there; `id` numbers the jobs of the process, `digest` is a
 * fingerprint of the plan); `bunit` ph begin / end: a unit run (run.js runUnit), its number, the feet cell, its result; `bstation`: one chooseStation call
 * of a unit (the cells asked for as plan seqs, from, avoid, skip, plan.lateOk, the reach predicate's answers in the order it was asked, the answer and the
 * diagnostics). Info only: they write nothing and say nothing about a tick's update (rec::follow `info_only`).
 */
function hookBuilder() {
    const req = (p) => require(path.join(ROOT, p));
    const { AsyncLocalStorage } = require('async_hooks');
    const BLD = new AsyncLocalStorage(), specs = new WeakMap(), sent = new WeakMap();
    let jobs = 0;
    const build = req('src/work/jobs/build.js'), R = req('src/work/builder/run.js'), St = req('src/work/builder/stations.js'), POLICY = req('src/work/builder/policy.js');
    const create = build.createBuildJob;
    build.createBuildJob = function corpusBuildJob(cells, origin, ledgerOpts = {}, planOpts = {}) {
        const job = create.apply(this, arguments);
        try {
            const names = [...new Set(cells.map((c) => String(c.block).replace(/^minecraft:/, '')))];
            const unknown = typeof planOpts.known === 'function' ? names.filter((b) => !planOpts.known(b)) : [];
            const p = job.plan, digest = p.list.map((c) => `${c.k}${c.sup || '-'}${c.seed ? 's' : ''}`).join(' ').length + ':' + p.units.length + ':' + p.list.length;
            specs.set(job.plan, { id: ++jobs, digest, spec: { cells: cells.map((c) => [c.x, c.y, c.z, String(c.block), Object.entries(c.props || {})]), origin, zones: planOpts.zones || 1, mode: planOpts.mode || 'area', window: planOpts.window || 0, groundTop: planOpts.groundTop === undefined ? null : planOpts.groundTop, weights: planOpts.weights === undefined ? POLICY.fromEnv() : planOpts.weights, unknown, units: p.units.map((u) => u.map((c) => c.seq)), sups: p.list.map((c) => c.sup || null) } });
        } catch (e) { console.error(`[corpus] bplan: ${e.message}`); }
        return job;
    };
    const runUnit = R.runUnit;
    // FORMAT 8: what a unit reads of the job at its start besides the world and the pack (the replay's starting state; times are the recorded clock's)
    const unitState = (plan, job, env, u) => {
        const me = env.bot && env.bot.username, r = job.ledger && job.ledger.regions.get('b0'), n = u && u.unit, cs = Array.isArray(job.first) ? job.first : [];
        return {
            now: Date.now(), me, lateOk: plan.lateOk === undefined ? null : plan.lateOk, lastProgress: job.lastProgress || 0, first: cs.map((v) => (v === undefined ? null : v)),
            waits: (job.waits || {})[n] || 0, noStation: (job.noStation || {})[n] || 0, budget: (job.budget || {})[n] || 0,
            strand: (job.strand && job.strand[me]) || null, strandHist: (job.strandHist && job.strandHist[me]) || [], digWalk: job.digWalk || {},
            wanted: plan.wanted || {}, supplyMem: [...(plan.supplyMem || new Map())].map(([k, s]) => [k, [...s]]), state: r ? Array.from(r.state) : [],
            sites: sitesOf(env.sites), tempTry: (env.bot && env.bot.__tempTry) || 0, bedsOwn: !!(env.bot && env.bot.__bedsOwn === plan),
        };
    };
    R.runUnit = function corpusRunUnit(plan, job, regionId, u, env) {
        const bot = env && env.bot, c = connOf(bot), sp = specs.get(plan);
        if (!c || c.sink.closed || !sp) return runUnit.apply(this, arguments);
        let snap = null;
        try {
            let s = sent.get(c); if (!s) sent.set(c, s = new Set());
            if (!s.has(sp.id)) { s.add(sp.id); c.ev('bplan', `{"e":"bplan","t":${now()},"k":${c.k},"id":${sp.id},"digest":${enc(sp.digest)},"spec":${enc(sp.spec)}}`); }
            const f = env.here();
            c.ev('bunit', `{"e":"bunit","t":${now()},"k":${c.k},"ph":"begin","plan":${sp.id},"unit":${enc(u && u.unit)},"here":[${f.x},${f.y},${f.z}]}`);
            snap = unitState(plan, job, env, u);
        } catch (_) { /* never stop the build */ }
        const end = (r) => { if (c.sink.closed) return; try { c.ev('bunit', `{"e":"bunit","t":${now()},"k":${c.k},"ph":"end","plan":${sp.id},"unit":${enc(u && u.unit)},"r":${encCap(r)}}`); } catch (_) { /* ditto */ } };
        // FORMAT 8: the other bots' places as the unit reads them (env.others: one line per call, in order), the unit as a `work` command
        const o0 = env.others, self = this, args = arguments;
        if (typeof o0 === 'function') env.others = function corpusOthers() { const v = o0.apply(this, arguments); try { if (!c.sink.closed) c.ev('builder_others', `{"e":"builder_others","t":${now()},"k":${c.k},"v":${enc((v || []).map((o) => [o.x, o.y, o.z]))}}`); } catch (_) { /* never stop the build */ } return v; };
        const unit = wrapLayer('work', 'builder_unit', () => runUnit.apply(self, args), () => bot, -1, () => ({ plan: sp.id, unit: u && u.unit }), () => snap);
        const p = BLD.run({ conn: c, plan, id: sp.id }, () => unit());
        const restore = () => { if (env.others !== o0 && typeof o0 === 'function') env.others = o0; };
        return p.then((r) => { restore(); end(r); return r; }, (e) => { restore(); end({ throw: String(e && e.message) }); throw e; });
    };
    const choose = St.chooseStation;
    St.chooseStation = function corpusChoose(view, cells, o = {}) {
        const x = BLD.getStore();
        if (!x || x.conn.sink.closed) return choose.apply(this, arguments);
        const asked = [], reach = o.reach;
        const o2 = reach ? { ...o, reach: (a, b, d) => { const v = !!reach(a, b, d); asked.push([a, b, d, v]); return v; } } : o;
        const r = choose.call(this, view, cells, o2);
        if (o.diag && o2 !== o) Object.assign(o.diag, o2.diag);
        try {
            const c = x.conn, out = r && { S: [r.S.x, r.S.y, r.S.z], kind: r.kind, serves: r.serves.map((v) => [v.cell.seq, v.sup, v.temp ? [v.temp.x, v.temp.y, v.temp.z] : null, !!v.jump]), base: r.base ? [r.base.x, r.base.y, r.base.z] : null, bridge: r.bridge ? [r.bridge.g, r.bridge.from.x, r.bridge.from.y, r.bridge.from.z, !!r.bridge.far] : null, score: r.score };
            const from = o.from || cells[0];
            c.ev('bstation', `{"e":"bstation","t":${now()},"k":${c.k},"plan":${x.id},"todo":${enc(cells.map((q) => q.seq))},"from":[${from.x},${from.y},${from.z}],"avoid":${enc((o.avoid || []).map((a) => [a.x, a.y, a.z]))},"skip":${enc([...(o.skip || [])])},"lateOk":${enc(x.plan.lateOk === undefined ? null : x.plan.lateOk)},"diag":${o.diag ? 'true' : 'false'},"reach":${reach ? enc(asked) : 'null'},"r":${enc(out)},"dg":${enc(o.diag || null)}}`);
        } catch (_) { /* never stop the build */ }
        return r;
    };
}
/**
 * FORMAT 8 (pit, docs/proposed/bot-rust/pit-jobs.md section 5): what a replay of one pit unit (pit.js createPitJob's runUnit: runUnit, then unitTidy) needs besides the
 * packets, the temps registry (`temps`), the bot's rules (`bot` __mineBox) and its nested commands. `pit_plan` (once per job and connection, before its first unit
 * there): `id` numbers the pit jobs of the process, `box` the box the plan was made from, `ledger` the crew ledger's options, `opts` createPitJob's options as it
 * reads them (lanes, method, tile, road, plants). Each unit: a command of layer `work` named `pit_unit`, `args` {plan, region, unit: the claim's unit object},
 * `opts` {st: the plan's shared state at the unit's start (accepted cells, tree marks, failed tree cells, lake fill, floor pending or null, wrapping, clearPlants),
 * within: the env's `within`}; its result is the unit's. `pit_plan` is info only (rec::follow `info_only`).
 */
function hookPit() {
    const req = (p) => require(path.join(ROOT, p));
    const pit = req('src/work/jobs/pit.js');
    const plans = new WeakMap(), sent = new WeakMap();
    let jobs = 0;
    const cells = (set) => [...(set || [])].map((k) => String(k).split(',').map(Number));
    const stOf = (plan) => ({
        accepted: cells(plan.accepted),
        trees: [...(plan.trees || new Map())].map(([id, t]) => [id, { busy: !!t.busy, by: t.by || null, done: !!t.done, again: !!t.again, n: t.n || 0, error: t.error || null }]),
        treeFailed: cells(plan.treeFailed),
        lakeFilled: cells(plan.lakeFilled),
        floorPending: plan.floorPending ? cells(plan.floorPending.keys()) : null,
        wrapping: !!plan.wrapping,
        clearPlants: !!plan.clearPlants,
    });
    const create = pit.createPitJob;
    pit.createPitJob = function corpusPitJob(box, ledgerOpts = {}, opts = {}) {
        const job = create.apply(this, arguments);
        try {
            const id = ++jobs, o = opts || {};
            const spec = { box: { x0: box.x0, z0: box.z0, x1: box.x1, z1: box.z1, top: box.top, bottom: box.bottom }, ledger: ledgerOpts || {},
                opts: { lanes: o.lanes || 0, method: o.method || 'rows', tile: o.tile === undefined ? pit.TILE : o.tile, road: o.road === undefined ? true : !!o.road, plants: !!o.plants } };
            plans.set(job.plan, { id, spec });
            const unit = wrapLayer('work', 'pit_unit', job.runUnit, (a) => a[2] && a[2].bot, -1, (a) => ({ plan: id, region: a[0], unit: a[1] }),
                (a) => ({ st: stOf(job.plan), within: (a[2] && a[2].within) || null }));
            job.runUnit = function corpusPitUnit(regionId, u, env) {
                const c = connOf(env && env.bot);
                if (c && !c.sink.closed) {
                    try {
                        let s = sent.get(c); if (!s) sent.set(c, s = new Set());
                        if (!s.has(id)) { s.add(id); c.ev('pit_plan', `{"e":"pit_plan","t":${now()},"k":${c.k},"id":${id},"box":${enc(spec.box)},"ledger":${enc(spec.ledger)},"opts":${enc(spec.opts)}}`); }
                    } catch (_) { /* never stop the pit */ }
                }
                return unit.apply(this, arguments);
            };
        } catch (e) { console.error(`[corpus] pit_plan: ${e.message}`); }
        return job;
    };
}
const f32b64 = (v) => (v && ArrayBuffer.isView(v) ? { $b: Buffer.from(v.buffer, v.byteOffset, v.byteLength).toString('base64') } : v);
/** A learned policy's decision (layer expert): its inputs and its answer, in the file of the running command's bot (else the process file). Synchronous. */
function wrapExpert(name, inner, argsOf, resOf) {
    return function corpusExpert(...a) {
        const r = inner.apply(this, a);
        try {
            const x = CMD.getStore(), c = x && !x.conn.sink.closed ? x.conn : null;
            const args = enc(argsOf(a)), res = enc(resOf(r));
            if (c) { const id = ++c.cmdSeq, t = now(); c.ev('cmd', `{"e":"cmd","t":${t},"id":${id},"layer":"expert","d":1,"k":${c.k},"name":"${name}","args":${args}}`); c.ev('res', `{"e":"res","t":${t},"id":${id},"k":${c.k},"r":${res}}`); }
            else procEv('cmd', `{"e":"cmd","t":${now()},"id":0,"layer":"expert","name":"${name}","args":${args},"r":${res}}`);
        } catch (_) { /* never stop the decision */ }
        return r;
    };
}
const b64 = (v) => (v && v.$b ? { $b: v.$b } : v);
// ---- FORMAT 8 (build crews, docs/proposed/bot-rust/corpus.md section 2.9): the survival builder's claims (src/build/job.js claim / claimNext) with the job's
// state as data before the claim (scripts/bot/corpus/crew_dump.js), every answer of the seams the claim read (the bot's world, its feet, the View's rules,
// place.js's click search, recover.js's getBack, the pack and the skip rules), the job's clock reads, the answer and the state digests after it. In the
// claiming bot's file; sampled (CREW_EVERY, CREW_FIRST, CREW_MAX) because a dump is the whole job.
function hookCrews() {
    const req = (p) => require(path.join(ROOT, p));
    const jobPath = require.resolve(path.join(ROOT, 'src/build/job.js'));
    if (require.cache[jobPath]) throw new Error('src/build/job.js was loaded before the crew hooks');
    const W = req('src/build/world'), MV = req('src/build/move'), P = req('src/build/place'), RC = req('src/build/recover'), CD = req('scripts/bot/corpus/crew_dump.js');
    const EVERY = Math.max(1, Number(process.env.CREW_EVERY || 10)), FIRST = Number(process.env.CREW_FIRST || 40), MAX = Number(process.env.CREW_MAX || 400);
    let CUR = null;                                   // the claim being recorded: {bot, tape: Map, clk: [], mute}
    const K = (x, y, z) => `${x},${y},${z}`;
    const put = (k, v) => { if (CUR && !CUR.tape.has(k)) CUR.tape.set(k, v); };
    // a seam's own work reads no recorded clock (its answer is taped; the Rust seam reads none)
    const quiet = (fn) => { if (!CUR) return fn(); CUR.mute++; try { return fn(); } finally { CUR.mute--; } };
    const mine = (bot) => CUR && bot === CUR.bot;
    const stOf = (h) => (h ? { name: h.name, props: h.props || {} } : null);
    const blk = (b) => (b ? { name: b.name, props: b.props || {}, shapes: b.shapes || [] } : null);
    const overKey = (over) => (over ? [...over.keys()].sort().map((k) => `${k}=${over.get(k) ? over.get(k).name : 'null'}`).join(';') : '');
    const seen0 = W.seen;
    W.seen = function corpusSeen(bot, c) { const h = quiet(() => seen0.apply(this, arguments)); if (mine(bot)) put(`s|${K(c.x, c.y, c.z)}`, stOf(h)); return h; };
    const feet0 = MV.feet;
    MV.feet = function corpusFeet(bot) { const f = quiet(() => feet0.apply(this, arguments)); if (mine(bot)) put('f', [f.x, f.y, f.z]); return f; };
    const View0 = MV.View;
    class CrewView extends View0 {}
    for (const m of ['kind', 'free', 'fits', 'stands', 'placeable', 'nearLava', 'diggable']) {
        const f0 = View0.prototype[m];
        if (typeof f0 !== 'function') continue;
        CrewView.prototype[m] = function corpusView(x, y, z) { const v = quiet(() => f0.call(this, x, y, z)); if (mine(this.bot)) put(`v|${m}|${K(x, y, z)}`, v); return v; };
    }
    { const raw0 = View0.prototype.raw; CrewView.prototype.raw = function corpusRaw(x, y, z) { const b = quiet(() => raw0.call(this, x, y, z)); if (mine(this.bot)) put(`v|raw|${K(x, y, z)}`, b ? b.name : null); return b; }; }
    MV.View = CrewView;
    const bw0 = P.botWorld;
    P.botWorld = function corpusBotWorld(bot, over = null) {
        const w = bw0.apply(this, arguments);
        if (!mine(bot)) return w;
        const b0 = w.block.bind(w);
        w.block = (x, y, z) => { const r = quiet(() => b0(x, y, z)); const k = K(x, y, z); if (!(over && over.has(k)) && CUR) put(`b|${k}`, blk(r)); return r; };
        w.__crew = CUR;
        return w;
    };
    const lean = (f) => (f.lean ? f.lean.join(',') : '');
    const ways0 = P.ways;
    P.ways = function corpusWays(world, T, want, item, stations, opts = {}) {
        const r = quiet(() => ways0.apply(this, arguments));
        if (CUR && world && world.__crew === CUR) { const f = stations[0]; put(`w|${T.k}|${T.kind}|${item}|${K(f.x, f.y, f.z)}|${lean(f)}|${opts.noUnder ? 1 : 0}|${overKey(world.over)}`, r[0] || null); }
        return r;
    };
    const click0 = P.clickable;
    P.clickable = function corpusClickable(world, T, s, opts = {}) {
        const r = quiet(() => click0.apply(this, arguments));
        if (CUR && world && world.__crew === CUR) put(`c|${K(T.x, T.y, T.z)}|${K(s.x, s.y, s.z)}|${lean(s)}|${opts.faces ? opts.faces.join(',') : ''}|${overKey(world.over)}`, r || null);
        return r;
    };
    const gb0 = RC.getBack;
    RC.getBack = function corpusGetBack(b, block, item) { const r = quiet(() => gb0.apply(this, arguments)); if (CUR) put(`g|${b && b.username}|${block}|${item}`, { ok: !!(r && r.ok), why: (r && r.why) || null }); return r; };
    const { BuildJob } = require(jobPath);
    const ids = new WeakMap(); let jobs = 0;
    const sent = new WeakMap();                       // conn -> Set of job ids whose crew_job it has
    const specs = new WeakMap();                      // job -> {lit (base64), placement}
    // the construct job's .litematic and placement (construct.js createConstruct): the target the replay builds
    try {
        const C = req('src/work/service/construct.js').ConstructPart.prototype, cc = C.createConstruct, ci = C._constructImpl;
        let pending = null;
        C.createConstruct = function corpusCreateConstruct(spec) { pending = spec && Buffer.isBuffer(spec.file) ? { lit: spec.file.toString('base64'), placement: spec.placement } : null; try { return cc.apply(this, arguments); } finally { pending = null; } };
        C._constructImpl = function corpusImpl(target, id) { const r = ci.apply(this, arguments); if (pending && r && r.build) specs.set(r.build, { ...pending, placement: { pos: { ...pending.placement.pos }, rotation: pending.placement.rotation || 'NONE', mirror: pending.placement.mirror || 'NONE' } }); return r; };
    } catch (e) { console.error(`[corpus] construct not hooked: ${e.message}`); }
    const wrap = (m, nowAt, hasAt, skipAt) => {
        const f0 = BuildJob.prototype[m];
        BuildJob.prototype[m] = function corpusClaim(...a) {
            const bot = a[0], c = connOf(bot);
            if (CUR || !c || c.sink.closed) return f0.apply(this, a);
            let id = ids.get(this); if (id === undefined) { id = ++jobs; ids.set(this, id); this.__crewN = 0; }
            const n = ++this.__crewN;
            if (!(n <= FIRST || n % EVERY === 0) || n > FIRST + MAX * EVERY) return f0.apply(this, a);
            let dump = null, pool = null;
            try {
                dump = CD.dump(this);
                pool = this.pool ? [...this.pool.bots].map(([nm, b]) => [nm, !!(b && b.entity)]) : null;
                let s = sent.get(c); if (!s) sent.set(c, s = new Set());
                if (!s.has(id)) { s.add(id); const sp = specs.get(this) || null; c.ev('crew_job', `{"e":"crew_job","t":${now()},"k":${c.k},"job":${id},"spec":${enc(sp)}}`); }
            } catch (e) { c.ev('err', `{"e":"err","t":${now()},"where":"crew_claim","msg":${enc(String(e && e.message))}}`); return f0.apply(this, a); }
            const cur = { bot, tape: new Map(), clk: [], at: [], mute: 0, logs: [], has: {}, skip: {} };
            const args = { name: a[1] };
            if (m === 'claim') { args.now = a[2] === undefined ? null : a[2]; }
            else { const p = a[2]; args.prev = p ? { station: [p.station.x, p.station.y, p.station.z], placed: (p.placed || []).map((q) => [q.x, q.y, q.z]), dir: p.dir || null } : null; args.now = a[4] === undefined ? null : a[4]; }
            if (typeof a[hasAt] === 'function') { const h = a[hasAt]; a[hasAt] = (it) => { const v = quiet(() => h(it)); cur.has[it] = v; return v; }; } else args.hasDefault = true;
            if (skipAt !== null) { if (typeof a[skipAt] === 'function') { const sk = a[skipAt]; a[skipAt] = (it) => { const v = quiet(() => sk(it)); cur.skip[it] = !!v; return v; }; } else args.skipDefault = true; }
            const lg = this.log, dn = Date.now;
            this.log = (msg) => { cur.logs.push(String(msg)); return quiet(() => lg.call(this, msg)); };
            // (each read with the line that made it: the replay's reads are compared site by site when their count differs)
            Date.now = function corpusNow() { const v = dn(); if (CUR === cur && !cur.mute) { cur.clk.push(v); const m = /[/\\]src[/\\]build[/\\](\w+)\.js:(\d+)/.exec(String(new Error().stack).split('\n')[2] || ''); cur.at.push(m ? `${m[1]}:${m[2]}` : '?'); } return v; };
            CUR = cur;
            let r, err = null;
            try { r = f0.apply(this, a); } catch (e) { err = e; }
            finally { CUR = null; Date.now = dn; this.log = lg; }
            try {
                const out = r === null || r === undefined ? null : r.need ? { need: Object.entries(r.need) } : r.moveOff ? { moveOff: true }
                    : { station: [r.station.x, r.station.y, r.station.z, ...(r.station.lean ? [r.station.lean] : [])], run: r.run || null, tasks: r.tasks.map((t) => [t.k, t.kind, t.descend ? 'D' : null, t.way === undefined ? null : t.way]) };
                const post = CD.stateLines(this).map(CD.fnv);
                c.ev('crew_claim', `{"e":"crew_claim","t":${now()},"k":${c.k},"job":${id},"n":${n},"m":"${m}","args":${enc(args)},"pool":${enc(pool)},"has":${enc(cur.has)},"skip":${enc(cur.skip)},"clk":${enc(cur.clk)},"clkAt":${enc(cur.at)},"tape":${enc([...cur.tape])},"r":${enc(out)},"err":${enc(err && String(err.message))},"logs":${enc(cur.logs)},"post":${enc(post)},"st":${enc(dump)}}`);
            } catch (e) { c.ev('err', `{"e":"err","t":${now()},"where":"crew_claim","msg":${enc(String(e && e.message))}}`); }
            if (err) throw err;
            return r;
        };
    };
    wrap('claim', 2, 3, 4);
    wrap('claimNext', 4, 3, null);
}

function hookWalkers() {
    const req = (p) => require(path.join(ROOT, p));
    const go = req('src/nav/go.js');
    go.go = wrapNav('go', go.go, (a) => a[0] && a[0].bot, 0);
    go.sweep = wrapNav('sweep', go.sweep, (a) => a[0] && a[0].bot, 0);
    const sh = req('src/nav/shelter.js');
    sh.shelter = wrapNav('shelter', sh.shelter, (a) => a[0] && a[0].bot, 0);
    const setD = sh.setDifficulty;
    sh.setDifficulty = function corpusDifficulty(d) { const r = setD.apply(this, arguments); S.difficulty = d ? String(d).toLowerCase() : null; allConns((c) => c.ev('fact', `{"e":"fact","t":${now()},"k":"difficulty","v":${enc(S.difficulty)}}`)); return r; };
    const w3 = req('src/experts/move3/walk.js');
    w3.walk3 = wrapNav('walk3', w3.walk3, (a) => a[0] && a[0].bot, 0);
    const rt = req('src/experts/route/router.js');
    rt.route = wrapNav('route', rt.route, (a) => a[0] && a[0].bot, 0);
    const ex = req('src/experts/index.js');
    ex.drive = wrapNav('drive', ex.drive, (a) => a[0], -1);
    // the policies' decisions
    const pp = req('src/experts/pit/policy.js');
    pp.choose = wrapExpert('pit', pp.choose, ([m, o, ban]) => ({ model: m ? (m.meta && m.meta.name) || 'pit' : null, feats: b64(f32b64(o.feats)), glob: b64(f32b64(o.glob)), mask: Array.from(o.mask), ban: ban ? [...ban] : null }), (r) => r);
    const mp = req('src/experts/move3/policy.js');
    mp.act = wrapExpert('move3', mp.act, ([m, x, mask, ban, temp]) => ({ model: m && m.meta ? m.meta.name || null : null, x: b64(f32b64(x)), mask: Array.from(mask), ban: ban ? [...ban] : null, temperature: temp || 0 }), (r) => ({ action: r.action }));
    const rp = req('src/experts/route/policy.js');
    rp.scores = wrapExpert('route', rp.scores, ([m, feat, ctx, K]) => ({ model: m && m.name ? m.name : null, feat: b64(f32b64(feat)), ctx: b64(f32b64(ctx)), K }), (r) => b64(f32b64(r)));
    // the pack's temporary blocks as go.js `packBlocks` and move3 view.js `packCount` count them (tempblocks.order's caller decides which)
    const tb = req('src/work/bot/tempblocks.js'), order = tb.order;
    tb.order = function corpusOrder(held) {
        const r = order.apply(this, arguments);
        try {
            const st = new Error().stack || '', x = CMD.getStore();
            const which = /at packBlocks /.test(st) ? 'packBlocks' : /at packCount /.test(st) ? 'packCount' : null;
            if (which && x && x.layer === 'nav' && Array.isArray(held)) {
                const names = new Set(r), strip = (n) => String(n || '').replace(/^minecraft:/, '');
                const n = held.reduce((s, i) => s + ((which === 'packBlocks' ? names.has(i.name) : names.has(strip(i.name))) ? i.count : 0), 0);
                const c = x.conn; if (!c.sink.closed) c.ev('fact', `{"e":"fact","t":${now()},${cmdOf(c)}"k":"${which}","v":${enc(n)}}`);
            }
        } catch (_) { /* never stop the count */ }
        return r;
    };
    hookTemps(req('src/work/bot/temps.js').Temps);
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
        try { hookTicks(bot); hookInputs(bot); hookBotRules(bot); } catch (e) { console.error(`[corpus] ${e.message}`); }
        return bot;
    };
    // the action layer and the work service
    const runner = require(path.join(ROOT, 'src/skills/runner.js'));
    runner.run = wrapCmd('run', runner.run, (fn) => (fn && fn.name) || 'anonymous');
    const index = require(skillsIndex);
    index.execute = wrapCmd('execute', index.execute, (n) => n);
    hookBody(require(path.join(ROOT, 'src/skills/body.js')).Body);
    hookTimers();
    // (before the work service: it loads src/build/job.js, which takes seen, View and feet at load)
    try { hookCrews(); } catch (e) { console.error(`[corpus] crews not hooked: ${e.message}`); }
    try { wrapService(require(path.join(ROOT, 'src/work/service/index.js')).WorkService); } catch (e) { console.error(`[corpus] work service not hooked: ${e.message}`); }
    try { hookWalkers(); } catch (e) { console.error(`[corpus] walkers not hooked: ${e.message}`); }
    try { hookWork(); } catch (e) { console.error(`[corpus] work scripts not hooked: ${e.message}`); }
    try { hookBuilder(); } catch (e) { console.error(`[corpus] builder not hooked: ${e.message}`); }
    try { hookPit(); } catch (e) { console.error(`[corpus] pit not hooked: ${e.message}`); }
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
