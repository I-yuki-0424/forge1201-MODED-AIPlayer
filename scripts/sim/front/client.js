'use strict';
// The fake protocol client every mineflayer bot gets (createBot({client})): packets in and out as objects, no socket, no codec.
const { EventEmitter } = require('events');
const { VERSION, stats } = require('./common');

class FakeClient extends EventEmitter {
    constructor(server, username) {
        super();
        this.server = server; this.username = username; this.version = VERSION; this.state = 'play'; this.wait_connect = false; this.ended = false;
        this.uuid = '00000000-0000-3000-8000-' + Buffer.from(username).toString('hex').padEnd(12, '0').slice(0, 12);
        this.socket = { setNoDelay() {}, setTimeout() {}, on() {}, once() {}, removeListener() {}, write() {}, end() {}, destroy() {} };
        setTimeout(() => { this.emit('connect'); server.join(this); }, 10);
    }
    write(name, params) { if (!this.ended) this.server.onPacket(this, name, params); }
    writeRaw() {}
    registerChannel() {} unregisterChannel() {} writeChannel() {}
    chat() {}
    end(reason) { if (this.ended) return; this.ended = true; this.server.leave(this); setImmediate(() => this.emit('end', reason || 'quit')); }
    /** An event the protocol library's own plugins would emit (not a packet). */
    signal(name, data) { this.queue(() => this.emit(name, data)); }
    send(name, params, state = 'play') {
        stats.packetsOut++;
        const meta = { name, state };
        this.queue(() => { this.emit(name, params, meta); this.emit('packet', params, meta, Buffer.alloc(0), Buffer.alloc(0)); });
    }
    /**
     * Packets reach the client as from a socket: everything sent before the client's next turn is emitted in one go, in order, with no promise
     * continuation in between (a real client parses one TCP read's packets in a loop: a tick's block change and its slots, flushed together by
     * the server, are both applied before any code that waits on the first one runs).
     */
    queue(fn) {
        if (!this.pending) {
            this.pending = [];
            setImmediate(() => { const q = this.pending; this.pending = null; for (const f of q) { if (this.ended) return; try { f(); } catch (e) { console.error('[front] client', e && e.stack); } } });
        }
        this.pending.push(fn);
    }
}

module.exports = { FakeClient };
