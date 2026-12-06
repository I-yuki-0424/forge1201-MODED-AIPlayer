'use strict';
// The Litematica page on BOT_RUNTIME=rust (unit a3a, docs/proposed/bot-rust/unit-a3a.md): the members of RemoteWorkService that jobs.js
// (`syncPlacements`, `createBuildFromPlacement`), litematic.js (`litematicPreview`, `materialStock`, `materialCheck`, `stageMaterials`) and
// operator.js (`supply`) give the JS service.
// - The placements, the downloads and the preview are the HOST's (rust/aipbot/src/host/service/litematica.rs): the bots' Syncmatica clients live
//   there. A download is asked for and polled (`sync_fetch` answers `pending` until the file is in the data dir's jobs/, hash checked).
// - The material reads and the unpacking are RCON only (no bot): they run in this process with litematic.js's own methods, over this service's
//   RCON (operator.js `rcon`, the same client the JS service opens), as remote.js already borrows pure members of jobs.js.
// - The legacy builder (`builder: 'legacy'`) is not ported: 501.
const { need, int, Problem, ITEM_ID } = require('./common');

/** How long a download may take here (the host expires its own after 60 s). */
const FETCH_MS = 75000;
const notPorted = (what) => new Problem(`${what} is not ported to BOT_RUNTIME=rust yet (docs/proposed/bot-rust/unit-a3a.md)`, 501);
const dimOf = (p) => String(p.dimension || 'minecraft:overworld').replace(/^minecraft:/, '').replace('the_', '');
const sleep = (ms) => new Promise((r) => { const t = setTimeout(r, ms); if (t.unref) t.unref(); });

const members = {
    /** jobs.js `syncPlacements(bot)`: the placements the server shares, as a bot sees them (the host's client). */
    syncPlacements(botName) {
        return this._call('sync_placements', botName ? { bot: String(botName) } : {});
    },

    /** The placement's file in the data dir's jobs/ (downloaded through a bot's Syncmatica client, hash checked): { file, bot, placement }. */
    async _syncFetch(id, bot) {
        need(typeof id === 'string' && id.length <= 64, 'spec.placement (a Syncmatica placement id) missing');
        const a = { placement: id, ...(bot ? { bot: String(bot) } : {}) }, t0 = Date.now();
        for (;;) {
            let r; try { r = await this._call('sync_fetch', a); } catch (e) { if (e.status === 503 || e.code === 'unavailable') throw new Problem(e.message); throw e; }
            if (r.state === 'done') return r;
            if (r.bot) a.bot = r.bot;                                     // the same bot's download, asked again
            if (Date.now() - t0 > FETCH_MS) throw new Problem('the download failed: no answer within 75 s');
            await sleep(250);
        }
    },

    /** The host's plan of a stored placement file. */
    _previewOf(f, origin) {
        const p = f.placement;
        return this._call('litematic_preview', { file: f.file, pos: p.pos, rotation: p.rotation || 'NONE', mirror: p.mirror || 'NONE', subRegions: p.subRegions || 0, ...(origin ? { origin } : {}) });
    },

    /** litematic.js `litematicPreview(spec)`: { name, size, origin, dim, count, materials, unsupported, skipped, ignoredSubRegions }. spec: { placement, bot?, origin? }. Nothing is created. */
    async litematicPreview(spec) {
        need(spec && typeof spec === 'object' && typeof spec.placement === 'string', 'spec.placement (a Syncmatica placement id) missing');
        const o = spec.origin, origin = o ? { x: int(o.x, 'origin.x'), y: int(o.y, 'origin.y'), z: int(o.z, 'origin.z') } : null;
        const f = await this._syncFetch(spec.placement, spec.bot), v = await this._previewOf(f, origin), p = f.placement;
        return { name: p.name || p.fileName, size: v.size, origin: v.origin, dim: dimOf(p), count: v.count, materials: v.materials, unsupported: v.unsupported, skipped: v.skipped, ignoredSubRegions: v.ignoredSubRegions };
    },

    /**
     * jobs.js `createBuildFromPlacement(spec)`: the file downloaded through a bot's Syncmatica client (hash checked), stored in the data dir, and a
     * construct job in the host with the placement's pos / rotation / mirror (`spec.origin` moves the placement so that the box's corner is there).
     * spec: { placement, bot?, bots, origin?, name?, builder? }. BOT_RUNTIME=rust takes the crew at creation: `bots` (or `bot`) is needed.
     */
    async createBuildFromPlacement(spec) {
        need(spec && typeof spec === 'object' && typeof spec.placement === 'string', 'spec.placement (a Syncmatica placement id) missing');
        if (spec.builder === 'legacy') throw notPorted('the legacy builder (builder: \'legacy\', jobs/build.js over a placement; the construct builder is the default)');
        spec = this._withRange(spec);
        need(spec.tile === undefined || (Number.isInteger(spec.tile) && spec.tile >= 8 && spec.tile <= 256), 'tile: an integer 8..256');
        need(spec.bots === undefined || (Array.isArray(spec.bots) && spec.bots.length <= 24), 'bots: a list of names');
        const bots = Array.isArray(spec.bots) && spec.bots.length ? spec.bots.map(String) : spec.bot ? [String(spec.bot)] : [];
        need(bots.length, 'spec.bots: the crew (BOT_RUNTIME=rust takes it at creation)');
        const f = await this._syncFetch(spec.placement, spec.bot || bots[0]), p = f.placement;
        let pos = { x: p.pos.x, y: p.pos.y, z: p.pos.z };
        if (spec.origin) {
            const o = spec.origin, at = { x: int(o.x, 'origin.x'), y: int(o.y, 'origin.y'), z: int(o.z, 'origin.z') };
            const placed = (await this._previewOf(f, null)).origin;
            pos = { x: pos.x + at.x - placed.x, y: pos.y + at.y - placed.y, z: pos.z + at.z - placed.z };
        }
        const name = String(spec.name || p.name || p.fileName).replace(/[^\w .-]/g, '').slice(0, 40) || 'litematic';
        const view = await this._call('create_construct', { file: f.file, placement: { pos, rotation: p.rotation || 'NONE', mirror: p.mirror || 'NONE' }, bots, name, dim: dimOf(p) });
        view.syncmatica = { id: p.id, hash: p.hash, ignoredSubRegions: p.subRegions || 0 };
        this.jobs.set(view.id, view);
        return view;
    },

    /**
     * operator.js `supply(id, bot)`: the materials a build job (the station builder, builder.rs) needs, given over RCON and split over its bots
     * (or the named one), with the scaffold-stair margin of cobblestone per bot. The job is the host's view (refreshed first).
     */
    async supply(id, botName = null) {
        let job = this.jobs.get(id);
        need(job, `no job ${id}`, 404);
        try { job = await this.jobDetail(id); } catch (_) { /* the mirror's view */ }
        need(job.kind === 'build' && job.summary && job.summary.materials, 'only build jobs have materials', 409);
        const names = botName ? [String(botName)] : (job.bots || []).map(String);
        need(names.length, 'no bots assigned', 409);
        for (const n of names) need(this.bots.get(n)?.state === 'online', `bot ${n} is not online`, 409);
        // build.js: layers = maxY - minY + 1 (the job's box: y0 is the lowest cell when the ground is under the origin, as the host plans it)
        const layers = job.box ? job.box.y1 - job.box.y0 + 1 : 1;
        const K = Math.min(10, Math.max(0, layers - 1)), margin = K ? (K * (K + 1)) / 2 + 8 : 0;
        const mats = { ...job.summary.materials }, given = {};
        if (margin) mats.cobblestone = (mats.cobblestone || 0) + margin * names.length;
        for (const [item, total] of Object.entries(mats)) {
            need(ITEM_ID.test(item), 'item id');
            const each = Math.ceil(total / names.length);
            for (const n of names) {
                let left = each;
                while (left > 0) { const c = Math.min(left, 64 * 9); await this._lit().rcon(`give ${n} ${item.includes(':') ? item : 'minecraft:' + item} ${c}`); left -= c; }
            }
            given[item] = each * names.length;
        }
        this.note('info', `materials for ${id} given to ${names.join(', ')}`);
        return { given };
    },

    /** litematic.js `materialStock()` over RCON; the containers' block names from the host's world store. */
    async materialStock() {
        const r = await this._lit().materialStock();
        for (const s of r.sources) { try { s.block = await this.blockAt(s.x, s.y, s.z); } catch (_) { s.block = null; } }
        return r;
    },
    /** litematic.js `materialCheck(spec)`: the preview (host) against the stock (RCON). */
    materialCheck(spec) { return this._lit().materialCheck(spec); },
    /** litematic.js `stageMaterials()`: the shulker boxes of the tagged containers unpacked into barrels over RCON, the barrels tagged. */
    stageMaterials() { return this._lit().stageMaterials(); },

    /**
     * The `this` litematic.js's methods run with: this service, plus RCON (operator.js `rcon`: the JS service's client, opened from the service's
     * `rcon` option; 503 without it) and `_blockName` (null: the containers' names are filled in from the host afterwards).
     */
    _lit() {
        if (this._litCtx) return this._litCtx;
        const svc = this, { LitematicPart } = require('./litematic'), { OperatorPart } = require('./operator');
        if (!this._rconTail) this._rconTail = Promise.resolve();
        const ctx = Object.create(svc);
        for (const m of ['_chestPartner', '_readItems', '_readStock', 'materialStock', 'materialCheck', 'stageMaterials']) ctx[m] = LitematicPart.prototype[m];
        ctx.rcon = (cmd) => OperatorPart.prototype.rcon.call(svc, cmd);
        ctx._blockName = () => null;
        // what writes this service's own state runs on the service itself (a write through `ctx` would land on ctx: `_call`'s request ids)
        for (const m of ['_call', 'note', 'addSite', 'blockAt']) ctx[m] = (...a) => svc[m](...a);
        ctx.litematicPreview = (spec) => svc.litematicPreview(spec);
        this._litCtx = ctx;
        return ctx;
    },
};

/** Puts the members on a class (remote.js: RemoteWorkService). */
function install(Cls) {
    for (const [k, v] of Object.entries(members)) Object.defineProperty(Cls.prototype, k, { value: v, writable: true, configurable: true });
}

module.exports = { install, members, FETCH_MS };
