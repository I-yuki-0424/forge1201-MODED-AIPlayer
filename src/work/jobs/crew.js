'use strict';
// Crew ledger: who does which part of a job, for any number of bots (docs/proposed/WORKERS-v1.md).
// Pure and deterministic (the clock is an argument); no game, no I/O. Four rules carry the whole design:
//   1. A job is regions (a chunk of a pit, a floor of a house) made of ordered UNITS (layer x row). A unit is IDEMPOTENT:
//      running it twice, or after a half-finished run, ends in the same world (mining air is a no-op).
//   2. A bot holds a LEASE on a unit. A lease that is not renewed expires and the unit is free again: a dead bot needs no
//      detection, its work just comes back. A late result for an expired lease is still accepted (idempotent).
//   3. Units of a layer become claimable only when the layer above is settled (done or stuck): digging goes top-down,
//      building bottom-up (the caller orders layers accordingly; the ledger only knows "layer k before k+1").
//   4. A bot with no work of its own helps: it takes units from the TAIL of the busiest region while the owner works from
//      the head, so the two meet in the middle without talking to each other.
// The layer gate (owner 2026-11-10: "fix the leftovers properly before going down a level, or they are out of reach and much harder to deal with"): with `gate` a layer is open to the
// layer below only when its units are settled AND `checkLayer` (pit.js: every cell of the layer is read from the world) found nothing left in it. What is left goes back to work
// (`requeueUnit`, a done or a parked unit alike, a few rounds at most, then it is accepted and reported); the bots of the range wait for that, one of them does the reading (`needCheck`).
// A unit that fails for its own reasons (not the bot's death) is retried by ANOTHER bot, up to maxAttempts, then `stuck`
// (reported, never retried forever; the layer below does not wait for it).
// Failure memory (owner 2026-11-09: "retrying many times toward the same place that already failed is pointless"): a unit that fails twice IN THE SAME WAY (same reason, stage, cell
// and words) is parked at once (`stuck`: the layer goes on, the repair pass tries it later, when the neighbours are dug and the water is sealed), not after `maxAttempts` identical
// tries; and a failed unit is not claimable for a few seconds (`holdMs`), so the bot works on the other units of its range first instead of hammering the one that just failed.

const PENDING = 0, LEASED = 1, DONE = 2, STUCK = 3;
const KEEP_MS = 180000;      // a bot that left (died, disconnected) still keeps its post this long: it comes back to it; after that another bot may take the post over
const BOT_FAULT = new Set(['died', 'disconnected', 'cancelled', 'wrong_dimension']);   // not the unit's fault: no attempt is counted
// A failure that says something about where the bot IS, not about the unit: a bot that respawned far away sees "chunk not loaded".
// Likewise what the bot lacks: another bot with a pickaxe or blocks can run the unit (live run p3: three iron pickaxes wore out at
// ~250 blocks each and every unit they were on was charged as an attempt).
// (another player standing on the block is nobody's failure of the unit: the stander is asked to step aside, the unit waits a moment, nothing is counted)
const playerOn = (detail) => (detail && Array.isArray(detail.unmet) ? detail.unmet.find((u) => u && u.need === 'no_player_on_it') : null) || null;
const isBotSide = (reason, detail) => BOT_FAULT.has(reason) || reason === 'missing_tool' || reason === 'missing_item' || !!playerOn(detail)
    || (reason === 'unreachable' && !!detail && (detail.why === 'target chunk not loaded' || detail.botSide === true));

/** What a failure looked like: its reason, the stage it happened in, the cell and the words. Two failures with the same signature are the same try failing the same way. Null: not enough to compare. */
function failureSig(reason, detail) {
    const d = detail || {}, c = d.cell || d.target;
    const cell = c && Number.isInteger(c.x) ? `${c.x},${c.y},${c.z}` : Array.isArray(c) ? c.join(',') : '';
    const sig = [reason, d.stage || '', cell, String(d.why || d.goal || '').slice(0, 60)].join('|');
    return cell || d.stage || d.why ? sig : null;
}

class Ledger {
    /**
     * @param leaseMs     how long a lease lives without heartbeat
     * @param maxAttempts failures (other than the bot's own death) before a unit is `stuck`
     * @param crowd       score penalty per other bot already in a region (huge = help only when nothing unowned is left)
     */
    constructor({ leaseMs = 60000, maxAttempts = 3, crowd = 1e6, maxLead = Infinity, lanes = false, sameLimit = Infinity, holdMs = 0, gate = false, noShun = false, lookahead = 0 } = {}) {
        this.noShun = noShun;         // builds: a bot may try a unit again that it failed (after the hold): the posts decide who may work where, and the key unit of a structure must not wait for 'another bot'
        this.gate = gate;             // a layer opens the next only after its check (needCheck / checkDone); off for builds
        // Lookahead (pits, TASK-075, 2026-11-27): when nothing of the front layer is claimable and one of its units is still leased (another bot works it), a bot may take a unit up to `lookahead` layers below,
        // in a row whose column above is settled, the rows beside it too. A region's last layers no longer wait behind one slow unit while the crew idles (bt075t8, taiga, 1.21.1:
        // 120 units pending, 1 leased). The front still opens only after its check, and a layer below is checked when the front reaches it.
        this.lookahead = lookahead;
        this.sameLimit = sameLimit;   // identical failures in a row (same reason, stage, cell, words) before a unit is parked as stuck
        this.holdMs = holdMs;         // a unit that failed is not claimable for this long (x2 per identical failure in a row); the bot takes its other units meanwhile
        this.lanes = lanes;           // pit jobs: one range per bot; a bot keeps to its range until it is dug to the bottom, and retries its own failed units itself
        this.maxLead = maxLead;       // a region may start layer f only while f - (the lowest front of any open region) <= maxLead: lanes stay in step
        Object.assign(this, { leaseMs, maxAttempts, crowd });
        this.regions = new Map();
        this.bots = new Map();
        this.byIdx = [];
        this.stuck = [];                    // {region, unit, layer, row, reason, detail}
        this.leased = new Set();            // regions with at least one live lease (reap scans only these)
        this.log = [];                      // bounded event ring for reports
    }

    // `gate(u, botId, pos)`: may unit u be claimed now by this bot (a build: the cells it hangs on are there)? `pick(candidates, {pos, bot})`: the order in which a bot is offered the claimable units (a build: the nearest first).
    addRegion({ id, anchor = { x: 0, z: 0 }, layers, rows, deps = [], meta = {}, gate = null, pick = null }) {
        if (this.regions.has(id)) throw new Error(`region ${id} exists`);
        if (!Number.isInteger(layers) || !Number.isInteger(rows) || layers < 1 || rows < 1) throw new Error(`region ${id}: layers/rows`);
        const n = layers * rows;
        this.regions.set(id, {
            id, anchor, layers, rows, deps, meta, n, gate, pick,
            state: new Uint8Array(n), attempts: new Uint8Array(n), owner: new Int32Array(n).fill(-1),
            until: new Float64Array(n), avoid: new Int32Array(n).fill(-1), hold: new Float64Array(n), sig: new Array(n).fill(null), same: new Uint8Array(n),
            settled: new Int32Array(layers), checked: new Uint8Array(layers), checking: null, front: 0, doneN: 0, stuckN: 0, leasedN: 0, lessees: new Map(), keeper: -1,
        });
    }

    bot(id) {
        let b = this.bots.get(id);
        if (!b) { this.bots.set(id, b = { id, idx: this.bots.size, last: null, home: null, leases: new Set(), done: 0, failed: 0, faults: 0, alive: true, leftAt: 0 }); this.byIdx.push(b); }
        b.alive = true;
        return b;
    }
    join(id) { this.bot(id); }

    complete(r) { return r.front >= r.layers; }
    /** Is the bot with index `idx` still here (working, or gone for less than KEEP_MS)? Its post is then not another bot's to take. */
    _present(idx, now) { const b = this._botByIdx(idx); return !!b && (b.alive || now - b.leftAt < KEEP_MS); }
    /**
     * The bot gives its post up (owner 2026-11-11: Work1 and Work7 died at the End entrance again and again on the way to posts 50 blocks across the void): the range is free for the next bot, this one
     * is offered another (the nearest to where it stands) and not that range again for `ms`. False when it had no post.
     */
    forfeit(botId, now, ms = 600000) {
        const b = this.bots.get(botId); if (!b || b.home === null) return false;
        const r = this.regions.get(b.home); if (r && r.keeper === b.idx) r.keeper = -1;
        b.skip = { region: b.home, until: now + ms }; b.home = null; b.last = null;
        this._ev({ t: now, ev: 'forfeit', bot: botId, region: r && r.id });
        return true;
    }
    /** Who guards which post: { bot: region } for every bot that has one (kept across a restart by the service). */
    homes() { const o = {}; for (const b of this.bots.values()) if (b.home !== null && this.regions.has(b.home)) o[b.id] = b.home; return o; }
    /** Give the bots back their posts after a restart (a post that is finished or unknown is skipped; a post already kept by a bot that is here stays with it). */
    adopt(map, now = Date.now()) {
        let n = 0;
        for (const [id, rid] of Object.entries(map || {})) {
            const r = this.regions.get(rid); if (!r || this.complete(r)) continue;
            const b = this.bot(id);
            if (r.keeper >= 0 && r.keeper !== b.idx && this._present(r.keeper, now)) continue;
            b.home = rid; r.keeper = b.idx; n++;
        }
        return n;
    }
    ready(r) { return r.deps.every((d) => { const x = this.regions.get(d); return !x || this.complete(x); }); }
    finished() { for (const r of this.regions.values()) if (!this.complete(r)) return false; return true; }

    _ev(e) { if (this.log.length > 500) this.log.shift(); this.log.push(e); }

    _release(r, u, now) {
        if (r.state[u] !== LEASED) return;
        const b = this._botByIdx(r.owner[u]);
        if (b) b.leases.delete(`${r.id}\u0000${u}`);
        const k = r.owner[u], c = (r.lessees.get(k) || 1) - 1;
        if (c <= 0) r.lessees.delete(k); else r.lessees.set(k, c);
        r.state[u] = PENDING; r.owner[u] = -1; r.leasedN--;
        if (!r.leasedN) this.leased.delete(r.id);
        this._ev({ t: now, ev: 'release', region: r.id, unit: u });
    }
    _botByIdx(i) { return this.byIdx[i] || null; }

    _settle(r, u) {
        const l = (u / r.rows) | 0;
        r.settled[l]++;
        this._advance(r);
    }
    /** The claimable rows of region r for this bot: { layer, rows } of the front layer, else (lookahead) of a layer below whose column above is settled; null when none. */
    _open(r, botId, pos, now, shun) {
        const ok = (u) => r.state[u] === PENDING && r.avoid[u] !== shun && r.hold[u] <= now && (!r.gate || r.gate(u, botId, pos));
        const rowsOf = (l, allow) => { const out = []; for (let i = 0; i < r.rows; i++) if (allow(i) && ok(l * r.rows + i)) out.push(i); return out; };
        const front = rowsOf(r.front, () => true);
        if (front.length) return { layer: r.front, rows: front };
        // only while a unit of the front layer is still being worked (leased): a settled front waits for its check first (the owner's rule of 2026-11-10, leftovers before the next level)
        let busy = false; for (let i = 0; i < r.rows; i++) if (r.state[r.front * r.rows + i] === LEASED) { busy = true; break; }
        if (!busy) return null;
        const settled = (l, i) => i < 0 || i >= r.rows || r.state[l * r.rows + i] === DONE || r.state[l * r.rows + i] === STUCK;
        for (let k = 1; k <= this.lookahead && r.front + k < r.layers; k++) {
            const L = r.front + k;
            // (the first layer with a row allowed wins: what is claimable higher up comes first; a row under or beside an unsettled one stays for later)
            const rows = rowsOf(L, (i) => { for (let l = r.front; l < L; l++) if (!settled(l, i - 1) || !settled(l, i) || !settled(l, i + 1)) return false; return true; });
            if (rows.length) return { layer: L, rows };
        }
        return null;
    }
    /** The lowest layer that is not open to the next one yet: not settled, or (gate) not checked. */
    _advance(r) { while (r.front < r.layers && r.settled[r.front] === r.rows && (!this.gate || r.checked[r.front])) r.front++; }

    /**
     * Gate: a region whose front layer is fully settled but not checked yet, for `botId` to read (null when there is none or another bot is reading it; a reading that takes longer than
     * two minutes is given to the next bot). The bot's own region first. Returns { region, layer, meta } and marks it as being read.
     */
    needCheck(botId, now) {
        if (!this.gate) return null;
        const b = this.bot(botId), homeId = b.home !== null ? b.home : b.last;
        const open = [...this.regions.values()].filter((r) => r.front < r.layers && r.settled[r.front] === r.rows && !r.checked[r.front] && (!r.checking || r.checking.until <= now) && this.ready(r));
        if (!open.length) return null;
        const r = open.find((x) => x.id === homeId) || open[0];
        r.checking = { bot: botId, layer: r.front, until: now + 120000 };
        this._ev({ t: now, ev: 'check', bot: botId, region: r.id, layer: r.front });
        return { region: r.id, layer: r.front, meta: r.meta };
    }
    /** Is a layer being read right now, or is a unit of a front layer only waiting for its hold to end (the others must not call the job stalled)? */
    checkBusy(now) {
        for (const r of this.regions.values()) {
            if (r.checking && r.checking.until > now) return true;
            if (r.front < r.layers) { const base = r.front * r.rows; for (let i = 0; i < r.rows; i++) if (r.state[base + i] === PENDING && r.hold[base + i] > now) return true; }
        }
        return false;
    }
    /** The reading is over. `clear`: nothing was left, the layer opens the next one. Otherwise the units that hold a block are pending again (requeueUnit) and the layer is read again once they are settled. */
    checkDone(botId, regionId, layer, now, clear) {
        const r = this.regions.get(regionId);
        if (!r || !r.checking || r.checking.bot !== botId || r.checking.layer !== layer) return false;
        r.checking = null;
        if (clear) { r.checked[layer] = 1; this._advance(r); }
        this._ev({ t: now, ev: 'checked', bot: botId, region: regionId, layer, clear: !!clear });
        return true;
    }
    /** One unit back to pending for another try, whatever it was (done, or parked); `holdMs`: not claimable for that long. False when it is pending or leased already. */
    requeueUnit(regionId, u, now, { holdMs = 0 } = {}) {
        const r = this.regions.get(regionId); if (!r) return false;
        const was = r.state[u], l = (u / r.rows) | 0;
        if (was === DONE) { r.doneN--; } else if (was === STUCK) { r.stuckN--; this.stuck = this.stuck.filter((s) => !(s.region === regionId && s.unit === u)); } else return false;
        r.state[u] = PENDING; r.attempts[u] = 0; if (was !== STUCK) r.avoid[u] = -1; r.owner[u] = -1; r.hold[u] = now + holdMs; r.sig[u] = null; r.same[u] = 0;       // a parked unit keeps the bot that failed it to avoid: another bot tries it from another place first
        r.settled[l]--; r.checked[l] = 0;
        if (l < r.front) r.front = l;
        this._ev({ t: now, ev: 'requeue_unit', region: regionId, unit: u });
        return true;
    }

    /** Expired leases go back to pending. */
    reap(now) {
        for (const id of [...this.leased]) {
            const r = this.regions.get(id);
            for (let u = 0; u < r.n && r.leasedN; u++) {
                if (r.state[u] === LEASED && r.until[u] <= now) {
                    const b = this._botByIdx(r.owner[u]); if (b) b.faults++;
                    this._release(r, u, now);
                }
            }
        }
    }

    /** Keep the bot's leases alive. */
    heartbeat(botId, now) {
        const b = this.bots.get(botId); if (!b) return;
        for (const key of b.leases) {
            const [rid, u] = key.split('\u0000'); const r = this.regions.get(rid);
            if (r.state[+u] === LEASED && r.owner[+u] === b.idx) r.until[+u] = now + this.leaseMs;
        }
    }

    /**
     * Give `botId` (standing at pos {x,z}) up to `batch` units, or null when nothing is claimable right now (either all done,
     * or the remaining units wait for a layer to settle: poll again). Returns {region, meta, units: [{unit, layer, row}], role}.
     */
    claim(botId, pos, now, { batch = 1 } = {}) {
        this.reap(now);
        const b = this.bot(botId);
        // A bot is steered away from a unit it just failed only if another live bot exists to take it (else it would never run).
        let alive = 0; for (const x of this.byIdx) if (x.alive) alive++;
        // Owner 2026-11-07: only a bot whose own range is finished helps. Until then it keeps to that range, so a unit it failed cannot go to anybody else:
        // the bot retries it itself (the worker waits between tries) instead of idling with a range full of units it has shunned.
        const homeId = b.home !== null ? b.home : b.last, homeR = homeId ? this.regions.get(homeId) : null, stayHome = !!homeR && !this.complete(homeR);
        const sharedHome = stayHome && homeR.lessees.size - (homeR.lessees.has(b.idx) ? 1 : 0) > 0;           // another bot works this range too: it may take the unit
        const shun = !this.noShun && alive > 1 && !(stayHome && this.lanes && !sharedHome) ? b.idx : -2;
        let best = null, minFront = Infinity;
        if (this.maxLead !== Infinity) for (const r of this.regions.values()) if (r.front < r.layers && r.front < minFront) minFront = r.front;
        // Helping (owner 2026-11-06, tightened 2026-11-07): a bot works its HOME region (the first one it was given). Only a bot whose home region is complete (dug to the bottom) helps.
        // Help ONLY when the own range is dug to the bottom: until then the bot takes units of its own range or waits for them (lanes in step), and never walks off to another lane's depth.
        const postDone = !!homeR && this.complete(homeR);
        // Guard your post (owner 2026-11-10: "the mining location is vague, everyone mines as they please"): a range that another bot keeps (and that is still here) is not taken by a bot that has no
        // post yet or whose own is not finished; only when nothing else is left to take (the end of a job) does a bot without a post help there (second pass).
        for (const pass of [0, 1]) {
        if (best) break;
        for (const r of this.regions.values()) {
            if (stayHome && r !== homeR) continue;
            if (r.front >= r.layers || !this.ready(r)) continue;
            if (b.skip && b.skip.region === r.id && b.skip.until > now) continue;          // a post this bot gave up
            if (pass === 0 && r.keeper >= 0 && r.keeper !== b.idx && this._present(r.keeper, now) && !postDone) continue;
            if (this.maxLead !== Infinity && r.front - minFront > this.maxLead) continue;
            const open = this._open(r, botId, pos, now, shun);
            if (!open) continue;
            const pending = open.rows.length;
            const others = r.lessees.size - (r.lessees.has(b.idx) ? 1 : 0);
            const d = Math.hypot(r.anchor.x - pos.x, r.anchor.z - pos.z);
            const home = (b.home === r.id || (b.home === null && b.last === r.id)) ? -1e12 : 0;
            // The nearest post first (a bot used to take the range with the most work left, wherever it was: 100-150 blocks of void to walk, "no leg", deaths), the one with more work left second.
            const score = home + others * this.crowd + d - pending * 1e-6;
            if (!best || score < best.score) best = { r, score, others, open };
        }
        }
        if (!best) return null;
        const { r, open } = best, layer = open.layer, base = layer * r.rows, units = [];
        const helper = r.keeper >= 0 ? r.keeper !== b.idx : best.others > 0 && !r.lessees.has(b.idx);
        let order = open.rows.slice(); if (helper) order.reverse();       // helpers start at the tail
        if (r.pick) order = r.pick(order, { pos, bot: botId });
        for (const i of order) {
            if (units.length >= batch) break;
            const u = base + i;
            if (r.state[u] !== PENDING || r.avoid[u] === shun || r.hold[u] > now || (r.gate && !r.gate(u, botId, pos))) continue;
            r.state[u] = LEASED; r.owner[u] = b.idx; r.until[u] = now + this.leaseMs; r.leasedN++;
            r.lessees.set(b.idx, (r.lessees.get(b.idx) || 0) + 1);
            b.leases.add(`${r.id}\u0000${u}`);
            units.push({ unit: u, layer, row: i });
        }
        this.leased.add(r.id);
        b.last = r.id;
        if (b.home === null && !helper) { b.home = r.id; r.keeper = b.idx; }
        this._ev({ t: now, ev: 'claim', bot: botId, region: r.id, units: units.map((x) => x.unit), helper });
        return { region: r.id, meta: r.meta, units, role: helper ? 'helper' : 'owner' };
    }

    /** The bot hands a unit back unfinished (it placed what it could, the rest waits for other cells): pending again, no attempt counted, not claimable for `holdMs`. */
    release(botId, regionId, u, now, holdMs = 0) {
        const r = this.regions.get(regionId), b = this.bot(botId);
        if (!r || r.state[u] !== LEASED || r.owner[u] !== b.idx) return false;
        this._release(r, u, now); r.hold[u] = now + holdMs;
        return true;
    }

    /** The unit is done (accepted also after the lease expired or went to another bot: units are idempotent). */
    done(botId, regionId, u, now) {
        const r = this.regions.get(regionId), b = this.bot(botId), was = r.state[u];
        if (was === DONE) return;
        if (was === LEASED) { const o = this._botByIdx(r.owner[u]); if (o) o.leases.delete(`${r.id}\u0000${u}`); this._dropLessee(r, u); }
        if (was === STUCK) { this.stuck = this.stuck.filter((s) => !(s.region === regionId && s.unit === u)); r.stuckN--; }
        r.state[u] = DONE; r.owner[u] = -1; r.doneN++;
        if (was !== STUCK) this._settle(r, u);       // a stuck unit already settled its layer
        b.done++;
        this._ev({ t: now, ev: 'done', bot: botId, region: regionId, unit: u });
    }
    _dropLessee(r, u) {
        const k = r.owner[u], c = (r.lessees.get(k) || 1) - 1;
        if (c <= 0) r.lessees.delete(k); else r.lessees.set(k, c);
        r.leasedN--; if (!r.leasedN) this.leased.delete(r.id);
    }

    /** The unit failed with `reason` (a runner reason). Bot-side reasons do not count against the unit. Returns { parked, same, held } (undefined for a bot-side failure): parked = now `stuck`, held = not claimable for `holdMs`. */
    fail(botId, regionId, u, reason, now, detail = null) {
        if (isBotSide(reason, detail)) reason = 'cancelled';           // the bot's own trouble (see isBotSide): release the unit, count nothing
        const r = this.regions.get(regionId), b = this.bot(botId);
        const on = playerOn(detail);
        if (on && on.player && on.player !== botId) (this.inWay || (this.inWay = new Map())).set(on.player, { at: now, by: botId, cell: on.cell || null });
        if (r.state[u] === DONE || r.state[u] === STUCK) return;
        if (r.state[u] === LEASED && r.owner[u] !== b.idx) return;      // a late report about a lease another bot now holds
        if (r.state[u] === LEASED) this._release(r, u, now);
        if (on && r.state[u] === PENDING) r.hold[u] = Math.max(r.hold[u] || 0, now + 5000);          // a moment for the stander to move
        if (BOT_FAULT.has(reason)) { b.faults++; return; }
        b.failed++;
        r.attempts[u]++; r.avoid[u] = b.idx;
        // The same failure again (not "some" failure): the same try is not made a third time.
        const sig = failureSig(reason, detail);
        r.same[u] = sig && sig === r.sig[u] ? Math.min(250, r.same[u] + 1) : 1; r.sig[u] = sig;
        if (this.holdMs) r.hold[u] = now + this.holdMs * Math.min(8, 2 ** (r.same[u] - 1));
        this._ev({ t: now, ev: 'fail', bot: botId, region: regionId, unit: u, reason, same: r.same[u] });
        if (r.attempts[u] >= this.maxAttempts || r.same[u] >= this.sameLimit) {
            r.state[u] = STUCK; r.stuckN++; this._settle(r, u);
            this.stuck.push({ region: regionId, unit: u, layer: (u / r.rows) | 0, row: u % r.rows, reason, detail });
            return { parked: true, same: r.same[u], why: r.same[u] >= this.sameLimit ? 'same_failure' : 'attempts' };
        }
        return { parked: false, same: r.same[u], held: this.holdMs > 0 };
    }

    /** Was bot `botId` in another bot's way (it stands on a block that bot's unit digs) in the last minute? Returns that note once ({ at, by, cell }), else null. */
    takeInWay(botId, now) {
        const w = this.inWay && this.inWay.get(botId); if (!w) return null;
        this.inWay.delete(botId);
        return now - w.at <= 60000 ? w : null;
    }

    /** The bot is gone (disconnect, death handled elsewhere): its units are free at once, nothing is counted against them. */
    leave(botId, now) {
        const b = this.bots.get(botId); if (!b) return;
        for (const key of [...b.leases]) { const [rid, u] = key.split('\u0000'); this._release(this.regions.get(rid), +u, now); }
        for (const r of this.regions.values()) if (r.checking && r.checking.bot === botId) r.checking = null;          // a bot that leaves while it reads a layer: the next one reads it
        b.alive = false; b.last = null; b.leftAt = now;
    }

    /** Give every stuck unit another round of attempts (a repair pass after the job has finished). `retriable(s)` leaves out the ones a retry cannot help (they stay stuck). Returns how many. */
    requeueStuck(now, retriable = () => true) {
        let n = 0;
        const keep = [];
        for (const s of this.stuck.splice(0)) {
            if (!retriable(s)) { keep.push(s); continue; }
            const r = this.regions.get(s.region);
            r.state[s.unit] = PENDING; r.attempts[s.unit] = 0; r.avoid[s.unit] = -1; r.hold[s.unit] = 0; r.sig[s.unit] = null; r.same[s.unit] = 0; r.stuckN--; r.settled[s.layer]--; r.checked[s.layer] = 0;
            if (s.layer < r.front) r.front = s.layer;
            n++;
        }
        this.stuck.push(...keep);
        if (n) this._ev({ t: now, ev: 'requeue', n });
        return n;
    }

    /**
     * A finished unit turns out not to be in its intended state (a leftover block, a block placed by mistake): back to pending, so
     * that a bot goes back and fixes it (owner 2026-11-06, 1-1). Units are idempotent, so the re-run only touches what is wrong. Layers
     * below wait again until this one is settled. Returns false for a unit that is not done.
     */
    reopen(regionId, u, now) {
        const r = this.regions.get(regionId);
        if (!r || r.state[u] !== DONE) return false;
        r.state[u] = PENDING; r.attempts[u] = 0; r.avoid[u] = -1; r.owner[u] = -1; r.hold[u] = 0; r.sig[u] = null; r.same[u] = 0; r.doneN--;
        const l = (u / r.rows) | 0;
        r.settled[l]--; r.checked[l] = 0;
        if (l < r.front) r.front = l;
        this._ev({ t: now, ev: 'reopen', region: regionId, unit: u });
        return true;
    }

    progress() {
        let total = 0, done = 0, stuck = 0, leased = 0, regionsDone = 0;
        for (const r of this.regions.values()) { total += r.n; done += r.doneN; stuck += r.stuckN; leased += r.leasedN; if (this.complete(r)) regionsDone++; }
        return { total, done, stuck, leased, pending: total - done - stuck - leased, regions: this.regions.size, regionsDone, finished: this.finished() };
    }

    report() {
        const bots = {}; for (const b of this.bots.values()) bots[b.id] = { done: b.done, failed: b.failed, faults: b.faults, alive: b.alive };
        return { ...this.progress(), stuck: this.stuck.slice(), bots };
    }
}

module.exports = { Ledger, PENDING, LEASED, DONE, STUCK, BOT_FAULT, isBotSide, failureSig };
