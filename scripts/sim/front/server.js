'use strict';
// The packet adapter: every client packet becomes a request to the game server (forgeaip-sim serve, ./serve.js), every answer's block changes and
// packets are delivered to the clients; RCON commands go to serve as they are. What stays here is what a socket and a codec would do: the login
// sequence of a real session (the captured configuration and login packets), the chunks each client has (sent from a mirror of serve's world,
// before the position packet that needs them), and the packets' shapes.
const fs = require('fs');
const { registry, Chunk, Vec3, stats, key } = require('./common');
const { Serve } = require('./serve');
const { toNotch, fromNotch } = require('./items');
const { MENUS } = require('../../../src/native/inventory/windows');
const { SyncmaticaServer } = require('./syncmatica');
const { CHANNEL } = require('../../../src/transport/syncmatica');

// item entities: the entity type and the metadata index of the stack (EntityType.ITEM, ItemEntity.DATA_ITEM)
const ITEM_TYPE = (registry.entitiesByName.item || {}).internalId ?? (registry.entitiesByName.item || {}).id;
const ITEM_META = registry.supportFeature('metadataIxOfItem');
const entityUuid = (id) => `00000000-0000-4000-8000-${(id >>> 0).toString(16).padStart(12, '0')}`;
// players: the uuid each fake client has (front/client.js), the entity type
const playerUuid = (name) => '00000000-0000-3000-8000-' + Buffer.from(name).toString('hex').padEnd(12, '0').slice(0, 12);
const PLAYER_TYPE = (registry.entitiesByName.player || {}).internalId ?? (registry.entitiesByName.player || {}).id;
// serve's names for packets that share a protocol name with another shape
const PACKET = { spawn_player: 'spawn_entity', player_meta: 'entity_metadata' };

// the translation key of each menu's title (what the vanilla server sends as the window title)
const TITLES = { generic_9x3: 'container.chest', generic_9x6: 'container.chestDouble', shulker_box: 'container.shulkerBox', hopper: 'container.hopper', generic_3x3: 'container.dispenser',
    furnace: 'container.furnace', blast_furnace: 'container.blast_furnace', smoker: 'container.smoker', crafting: 'container.crafting' };
const GAMEMODES = ['survival', 'creative', 'adventure', 'spectator'];
const text = (translate) => ({ type: 'compound', name: '', value: { translate: { type: 'string', value: translate } } });

class Server {
    constructor() {
        this.players = new Map(); this.capture = null; this.cols = new Map(); this.loading = new Map();
        this.spawn = process.env.SIM_SPAWN ? process.env.SIM_SPAWN.split(',').map(Number) : null;
        // the Syncmatica server (place_c shares and downloads blueprints): its payloads go straight to the player's client
        this.sync = new SyncmaticaServer((to, data) => { const p = this.players.get(to); if (p) p.chain = p.chain.then(() => p.client.send('custom_payload', { channel: CHANNEL, data })); });
    }
    start() {
        const args = process.env.REGIONS ? ['--regions', process.env.REGIONS, '--cx', String(Math.floor((this.spawn ? this.spawn[0] : 0)) >> 4), '--cz', String(Math.floor((this.spawn ? this.spawn[2] : 0)) >> 4), '--r', process.env.SIM_R || '16']
            : ['--trace', process.env.TRACE];
        if (process.env.SIM_DATA) args.push('--data', process.env.SIM_DATA);
        this.serve = new Serve(args, (j) => this.deliver(j));
        return this.serve.ready.then((j) => {
            console.log(`[front] serve ready: ${j.chunks} chunks`);
            if (this.spawn) this.serve.post({ op: 'spawn', x: this.spawn[0], y: this.spawn.length > 2 && Number.isFinite(this.spawn[1]) ? this.spawn[1] : null, z: this.spawn[this.spawn.length - 1], seed: process.env.SIM_SEED || '0' });
            else if (process.env.SIM_SEED) this.serve.post({ op: 'spawn', x: 8, y: null, z: 8, seed: process.env.SIM_SEED });
            if (this.capture && this.capture.tags) this.serve.post({ op: 'tags', ...this.tagNames(this.capture.tags) });
        });
    }
    loadCapture(file) {
        // the configuration (registry data, tags) and login packets of a real session of this version (scripts/sim/capture.js)
        const dec = (v) => { if (v && typeof v === 'object') { if (v.b64 !== undefined && Object.keys(v).length === 1) return Buffer.from(v.b64, 'base64'); if (v.big !== undefined && Object.keys(v).length === 1) return BigInt(v.big); if (Array.isArray(v)) return v.map(dec); const o = {}; for (const [k, x] of Object.entries(v)) o[k] = dec(x); return o; } return v; };
        const pk = fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((p) => p.d === 'in');
        this.capture = { registry: pk.filter((p) => p.n === 'registry_data').map((p) => dec(p.p)), tags: dec((pk.find((p) => p.n === 'tags') || {}).p), login: dec((pk.find((p) => p.n === 'login') || {}).p), chunk: dec((pk.find((p) => p.n === 'map_chunk') || {}).p) };
        if (!this.capture.login) throw new Error(`no login packet in ${file}`);
    }
    /** The item and block tags of the captured `tags` packet, by name (serve answers `clear ... #tag` and `if block ... #tag`). */
    tagNames(tags) {
        const by = (type, table) => { const t = (tags.tags || []).find((x) => x.tagType === type); return Object.fromEntries(((t && t.tags) || []).map((g) => [g.tagName, g.entries.map((id) => (table[id] ? table[id].name : null)).filter(Boolean)])); };
        return { items: by('minecraft:item', registry.items), blocks: by('minecraft:block', registry.blocks) };
    }
    // ---- the world, mirrored from serve per chunk (for map_chunk) ----
    async col(cx, cz) {
        const k = key(cx, cz);
        if (this.cols.has(k)) return this.cols.get(k);
        if (!this.loading.has(k)) this.loading.set(k, this.serve.ask({ op: 'chunk', cx, cz }).then((j) => {
            let c = null;
            if (j.cells) {
                const raw = Buffer.from(j.cells, 'base64'), cells = new Uint16Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.length));  // a pooled Buffer can start at an odd offset
                c = new Chunk({ minY: j.minY, worldHeight: j.height });
                const p = new Vec3(0, 0, 0);
                for (let i = 0; i < cells.length; i++) { if (!cells[i]) continue; p.x = i % 16; p.z = (i >> 4) % 16; p.y = Math.floor(i / 256) + j.minY; c.setBlockStateId(p, cells[i]); }
            }
            this.cols.set(k, c); return c;
        }));
        return this.loading.get(k);
    }
    get(x, y, z) { const c = this.cols.get(key(x >> 4, z >> 4)); return c ? c.getBlockStateId(new Vec3(((x % 16) + 16) % 16, y, ((z % 16) + 16) % 16)) : null; }
    /** An answer of serve: its block changes into the mirror and to every client that has the chunk, its packets to their players in order. */
    deliver(j) {
        for (const [x, y, z, s] of j.changes || []) {
            const c = this.cols.get(key(x >> 4, z >> 4)); if (c) c.setBlockStateId(new Vec3(((x % 16) + 16) % 16, y, ((z % 16) + 16) % 16), s);
            // in order with the player's other packets (one connection: a tick's block changes and its slots reach the client together)
            for (const q of this.players.values()) if (q.sent.has(key(x >> 4, z >> 4))) q.chain = q.chain.then(() => q.client.send('block_change', { location: { x, y, z }, type: s }));
        }
        for (const [to, name, params] of j.out || []) {
            const p = this.players.get(to); if (!p) continue;
            // the chunks around a teleport's target go first (a real server sends them before the client may move there)
            p.chain = p.chain.then(async () => { if (name === 'position') { p.pos = new Vec3(params.x, params.y, params.z); await this.sendChunks(p); } const pk = this.shape(name, params); if (!pk) return; p.client.send(PACKET[name] || name, pk);
                // minecraft-protocol's chat plugin turns system_chat into `systemChat` (mineflayer's 'message' / 'actionBar' come from that)
                if (name === 'system_chat') p.client.signal('systemChat', { positionId: params.isActionBar ? 2 : 1, formattedMessage: JSON.stringify({ translate: params.translate }) }); });
        }
    }
    /** serve's packet params -> the protocol's shapes (items with components, menu ids, text components). */
    shape(name, a) {
        switch (name) {
            case 'window_items': return { ...a, items: a.items.map(toNotch), carriedItem: toNotch(a.carriedItem) };
            case 'set_slot': return { ...a, item: toNotch(a.item) };
            case 'open_window': return { windowId: a.windowId, inventoryType: MENUS.indexOf(a.inventoryType), windowTitle: text(TITLES[a.inventoryType] || 'container.chest') };
            case 'system_chat': return { content: text(a.translate), isActionBar: !!a.isActionBar };
            case 'respawn': return { worldState: { ...this.capture.login.worldState, gamemode: GAMEMODES[a.gamemode] || 'survival', death: undefined }, copyMetadata: 0 };
            case 'spawn_entity': return { ...a, objectUUID: entityUuid(a.entityId), type: ITEM_TYPE, pitch: 0, yaw: 0, headPitch: 0, objectData: 0 };
            case 'entity_metadata': return { entityId: a.entityId, metadata: [{ key: ITEM_META, type: 'item_stack', value: toNotch(a.item) }] };
            case 'spawn_player': return { entityId: a.entityId, objectUUID: playerUuid(a.name), type: PLAYER_TYPE, x: a.x, y: a.y, z: a.z, pitch: a.pitch, yaw: a.yaw, headPitch: a.yaw, objectData: 0, velocity: { x: 0, y: 0, z: 0 } };
            // Entity.DATA_SHARED_FLAGS_ID bit 1 (crouching) and DATA_POSE (5 = CROUCHING)
            case 'player_meta': return { entityId: a.entityId, metadata: [{ key: 0, type: 'byte', value: a.sneak ? 2 : 0 }, { key: 6, type: 'pose', value: a.sneak ? 5 : 0 }] };
            case 'player_info': return { action: { add_player: true, initialize_chat: false, update_game_mode: true, update_listed: true, update_latency: true, update_display_name: false },
                data: a.players.map((q) => ({ uuid: playerUuid(q.name), player: { name: q.name, properties: [] }, gamemode: q.gamemode, listed: 1, latency: 0 })) };
            case 'player_remove': return { players: [playerUuid(a.name)] };
            default: return a;
        }
    }
    async join(client) {
        await this.serve.ready;
        let loggedIn;
        // the join's packets (inventory, position, health) wait for the login packet
        const p = { client, name: client.username, pos: new Vec3(0.5, 100, 0.5), sent: new Set(), chain: new Promise((ok) => { loggedIn = ok; }) };
        this.players.set(p.name, p);
        client.player = p;
        for (const r of this.capture.registry) client.send('registry_data', r, 'configuration');
        if (this.capture.tags) client.send('tags', this.capture.tags, 'configuration');
        const j = await this.serve.ask({ op: 'join', p: p.name });
        client.send('login', { ...this.capture.login, entityId: j.eid });
        loggedIn();
        p.chain = p.chain.then(() => this.sync.join(p.name));
    }
    leave(client) { if (client.player) { this.players.delete(client.player.name); this.sync.leave(client.player.name); this.serve.post({ op: 'leave', p: client.player.name }); } }
    async sendChunks(p) {
        const cx = Math.floor(p.pos.x) >> 4, cz = Math.floor(p.pos.z) >> 4, R = Number(process.env.SIM_VIEW || 4);
        for (let dx = -R; dx <= R; dx++) for (let dz = -R; dz <= R; dz++) {
            const k = key(cx + dx, cz + dz);
            if (p.sent.has(k)) continue;
            p.sent.add(k);
            const col = await this.col(cx + dx, cz + dz);
            if (!col) continue;
            const t = this.capture.chunk || {};
            p.client.send('map_chunk', { ...t, x: cx + dx, z: cz + dz, chunkData: col.dump(), blockEntities: [], skyLightMask: [], blockLightMask: [], emptySkyLightMask: [], emptyBlockLightMask: [], skyLight: [], blockLight: [] });
        }
    }
    /** A client packet -> a serve request (no answer awaited: serve's answers are delivered in order). */
    onPacket(client, name, a) {
        stats.packetsIn++;
        const p = client.player; if (!p) return;
        const post = (q) => this.serve.post({ p: p.name, ...q });
        const loc = (l) => ({ x: l.x, y: l.y, z: l.z });
        switch (name) {
            case 'position': case 'position_look': case 'look': case 'flying': {
                const q = { op: 'move' };
                if (a.x !== undefined) { Object.assign(q, { x: a.x, y: a.y, z: a.z }); p.pos = new Vec3(a.x, a.y, a.z); this.sendChunks(p); }
                if (a.yaw !== undefined) Object.assign(q, { yaw: a.yaw, pitch: a.pitch });
                q.ground = a.onGround !== undefined ? !!a.onGround : !!(a.flags && (a.flags.onGround || a.flags & 1));
                return post(q);
            }
            case 'teleport_confirm': return post({ op: 'confirm', tp: a.teleportId });
            case 'held_item_slot': return post({ op: 'held', slot: a.slotId });
            case 'entity_action': return post({ op: 'action', a: a.actionId });
            case 'block_dig': stats.digs++; return post({ op: 'dig', status: a.status, ...loc(a.location), face: a.face, seq: a.sequence });
            case 'block_place': stats.places++; return post({ op: 'use_on', hand: a.hand, ...loc(a.location), face: a.direction, cx: a.cursorX, cy: a.cursorY, cz: a.cursorZ, seq: a.sequence });
            case 'use_item': return post({ op: 'use', hand: a.hand, seq: a.sequence, ...(a.rotation ? { yaw: a.rotation.x, pitch: a.rotation.y } : {}) });
            case 'window_click': return post({ op: 'click', win: a.windowId, state: a.stateId, slot: a.slot, button: a.mouseButton, mode: a.mode, changed: (a.changedSlots || []).map((c) => [c.location, fromNotch(c.item)]), carried: fromNotch(a.cursorItem) });
            case 'close_window': return post({ op: 'close', win: a.windowId });
            case 'client_command': if ((a.payload ?? a.actionId) === 0) post({ op: 'respawn' }); return undefined;
            case 'set_creative_slot': return post({ op: 'creative', slot: a.slot, item: fromNotch(a.item) });
            case 'custom_payload': if (a.channel === CHANNEL) this.sync.receive(p.name, Buffer.from(a.data)); return undefined;
            default: return undefined;                                                      // settings, keep_alive, arm_animation, chat, ...
        }
    }
    /** RCON: the command as it is, to serve; its answer text back. */
    async rcon(cmd) {
        stats.rcon++;
        const j = await this.serve.ask({ op: 'cmd', line: String(cmd).trim() });
        return j.out_text || '';
    }
}

module.exports = { Server };
