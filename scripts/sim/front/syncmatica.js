'use strict';
// The Syncmatica server side (0.3.20) of the packet front end: the server-wide list of Litematica placements and their files, over the mod's
// channel `syncmatica:main`, with the wire format of src/transport/syncmatica.js (the bots' client; docs/implemented/SYNCMATICA-v1.md). Kept in
// the front end: it is protocol framing and a file store, no game state. The exchange the server side of the mod runs (ServerCommunicationManager):
//   join                -> register_version (server version)    client register_version -> feature_request    client feature -> feature, confirm_user (the list)
//   register_metadata   -> request_download (a file this server already has, by hash: listed at once); send_litematic -> received_litematic per chunk;
//                          finished_litematic: hash checked, the placement listed, register_metadata to every confirmed player (cancel_share on a bad hash)
//   request_download    -> send_litematic (16384 a packet), the next after each received_litematic, finished_litematic after the last (cancel_litematic: no file)
//   remove_syncmatic    -> the placement removed, remove_syncmatic to everyone
const { Writer, Reader, encode, decode, readMetadata, writeMetadata, hashOf, VERSION, FEATURES, CHUNK } = require('../../../src/transport/syncmatica');

const MAX_FILE = 32 * 1024 * 1024;
const uuid = (id) => new Writer().uuid(id).done();

class SyncmaticaServer {
    /** `send(player, payload)`: one custom payload on the channel to one player. */
    constructor(send) { this.send = send; this.list = new Map(); this.files = new Map(); this.users = new Map(); }
    out(name, type, body) { this.send(name, encode(type, body)); }
    join(name) {
        this.users.set(name, { features: new Set(FEATURES), ready: false, up: new Map(), down: new Map() });
        this.out(name, 'register_version', new Writer().utf(VERSION).done());
    }
    leave(name) { this.users.delete(name); }
    /** One payload from a player; a bad packet is logged and dropped. */
    receive(name, buf) {
        const u = this.users.get(name); if (!u) return;
        let m; try { m = decode(buf); } catch (e) { return console.error(`[front] syncmatica: undecodable payload from ${name}`); }
        if (!m.type) return;
        try { this.handle(name, u, m.type, new Reader(m.body)); } catch (e) { console.error(`[front] syncmatica ${m.type} from ${name}: ${e.message}`); }
    }
    handle(name, u, type, r) {
        switch (type) {
            case 'register_version': r.utf(64); this.out(name, 'feature_request'); break;
            case 'feature_request': this.out(name, 'feature', new Writer().utf(FEATURES.join('\n')).done()); break;
            case 'feature': {
                const theirs = new Set(r.utf(32767).split('\n').filter(Boolean));
                u.features = new Set(FEATURES.filter((f) => theirs.has(f)));
                this.out(name, 'feature', new Writer().utf(FEATURES.join('\n')).done());
                const w = new Writer().int(this.list.size); const parts = [w.done()];
                for (const p of this.list.values()) parts.push(writeMetadata(p, u.features));
                u.ready = true;
                this.out(name, 'confirm_user', Buffer.concat(parts));
                break;
            }
            case 'register_metadata': {
                const p = readMetadata(r, u.features);
                if (this.files.has(p.hash)) this.publish(p);
                else { u.up.set(p.id, { p, chunks: [], size: 0 }); this.out(name, 'request_download', uuid(p.id)); }
                break;
            }
            case 'send_litematic': {
                const id = r.uuid(), n = r.int(), up = u.up.get(id);
                if (!up || n < 0 || n > r.left()) { this.out(name, 'cancel_litematic', uuid(id)); break; }
                up.size += n; up.chunks.push(Buffer.from(r.bytes(n)));
                if (up.size > MAX_FILE) { u.up.delete(id); this.out(name, 'cancel_litematic', uuid(id)); break; }
                this.out(name, 'received_litematic', uuid(id));
                break;
            }
            case 'finished_litematic': {
                const id = r.uuid(), up = u.up.get(id);
                if (!up) break;
                u.up.delete(id);
                const file = Buffer.concat(up.chunks);
                if (hashOf(file) !== up.p.hash) { this.out(name, 'cancel_share', uuid(id)); break; }
                this.files.set(up.p.hash, file);
                this.publish(up.p);
                break;
            }
            case 'request_download': {
                const id = r.uuid(), p = this.list.get(id), file = p && this.files.get(p.hash);
                if (!file) { this.out(name, 'cancel_litematic', uuid(id)); break; }
                u.down.set(id, { file, offset: 0 });
                this.chunk(name, u, id);
                break;
            }
            case 'received_litematic': this.chunk(name, u, r.uuid()); break;
            case 'remove_syncmatic': {
                const id = r.uuid();
                if (this.list.delete(id)) for (const [n, o] of this.users) if (o.ready) this.out(n, 'remove_syncmatic', uuid(id));
                break;
            }
            default: break;      // modify requests, messages: nothing the bots send
        }
    }
    /** The next chunk of a download, or the end of it. */
    chunk(name, u, id) {
        const d = u.down.get(id); if (!d) return;
        if (d.offset >= d.file.length) { u.down.delete(id); this.out(name, 'finished_litematic', uuid(id)); return; }
        const part = d.file.subarray(d.offset, d.offset + CHUNK);
        d.offset += part.length;
        this.out(name, 'send_litematic', new Writer().uuid(id).int(part.length).bytes(part).done());
    }
    /** A placement into the list and to every confirmed player. */
    publish(p) {
        this.list.set(p.id, p);
        for (const [n, o] of this.users) if (o.ready) this.out(n, 'register_metadata', writeMetadata(p, o.features));
    }
}

module.exports = { SyncmaticaServer };
