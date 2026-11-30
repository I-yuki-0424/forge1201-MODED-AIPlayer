'use strict';
// One build: the target, the work a survey found, who holds which piece of it, the stage the build is in, and the end. Shared by every bot of the crew (one process); each bot
// claims a station and the tasks it can reach from there (drive.js does them). No world reads of its own: the bot that claims lends its view.
//
// Stages, each starting when the one before has no task left (a survey decides; every survey sees the whole box again, so a cell spoiled later is work again):
//   prepare   seal fluids outside the box next to it, fill fluids inside that must go, clear what must go (top-down, never next to a fluid)
//   place     every block by its recipe, bottom-up within a window of layers, dependencies first (support, chest partner, the cell an observer watches); clicks right after
//   late      fluids poured and portals and fires lit, when every block stands
//   settle    a few seconds for the circuit, then one more survey: nothing left = done
const S = require('./state');
const MC = require('./machine');
const SV = require('./survey');
const { survey } = SV;
const { seen, eyeOf, boxDist } = require('./world');
const { View, feet } = require('./move');
const P = require('./place');
const RC = require('./recover');
const { TempLedger } = require('./temps');

const REACH = 4.4;                 // eye to the cell's box (a vanilla client picks within 4.5)
const WINDOW = 7;                  // (7: what one stance reaches, eye +-4.4, owner list 4 problem 4; 4 held 3 900 cells above the local window, live ha4 w2) layers above the lowest open one that may be placed at the same time (2 left 1.8 tasks per place claim in thin layers, a pillar for each, live 2026-11-23 gc1 w3)
const MAX_FAILS = 8;               // tries of one cell before it is parked (reported, not tried again until the next round)
const BATCH = 64;                  // tasks per claim (everything within reach of the stance: walking was the largest share of the time, live 2026-11-22)
const ROUNDS = 3;                  // extra rounds for parked cells before the build ends with them reported
const TEMP_ROUNDS = 3;             // rounds at the end for temporary blocks still standing (the build is not done while one stands)
const PER_SECTOR = 2;              // bots working in one area at a time (its own bot and one helper; the rest wait out of the way: eight bots crowded a one-chunk Nether build, owner 2026-11-23 list 4 problem 7)
const TILE = 4;                    // columns per side of a tile: the ground plan's unit for areas and for the local layer window
const REVIVE_MS = 90000;
const REVIVE_MAX = 3;               // revivals of one cell while its stage lasts; after them it waits for the end rounds (_finish), so the stage can end           // parked cells come back while the build runs (not only in the end rounds) once they have waited this long and the crew has nothing ready
const PIT_ROUNDS = 3;               // pit jobs over the site's terrain (job.planPit): the first, and up to two more over what a pit left
const FEW_LEFT = 150, FEW_MS = 300000;   // the place stage's tail: under this many place tasks for this long, the machine rule goes (job._fewLeft)
const STALL_MS = 40000;
const QUIET_TAIL = 40;             // at most this many open cells in the stage: the quiet crew's tail rule (_quietTail); more is not a tail (the first trips of a build are quiet too)
const NOPROGRESS_MS = Number(process.env.BUILD_NOPROGRESS_S || 180) * 1000;          // nothing done by anybody this long while tasks are left and none is claimed: the box is surveyed again (b081ae5: 98 min idle on 4 scaffold tasks no claim could see)            // nothing ready for anybody this long while work is left: the ordering rules are relaxed (a dependency that cannot be met)
const STAGE_OF = { seal: 'prepare', fill: 'prepare', clear: 'prepare', place: 'place', fix: 'place', scaffold: 'place', pour: 'late', ignite: 'late', contents: 'late', untemp: 'cleanup' };
// a task's stage: its kind's, or the one it was given (a block of the build dug out of a cell to stay empty is part of placing, not the site's clearing)
const stageOf = (tk) => tk.stageAs || STAGE_OF[tk.kind];
const ORDER = ['prepare', 'place', 'late', 'cleanup'];
const OUT_OF_STOCK = /^out of stock: /;
const key = (x, y, z) => `${x},${y},${z}`;
// natural ground a stance may be dug into (outside the box)
const TERRAIN = /^(dirt|grass_block|coarse_dirt|podzol|rooted_dirt|mud|clay|stone|deepslate|cobblestone|andesite|diorite|granite|tuff|calcite|gravel|sand|red_sand|sandstone|red_sandstone|terracotta|[a-z_]+_terracotta|netherrack|basalt|blackstone|soul_sand|soul_soil|crimson_nylium|warped_nylium|snow_block|moss_block|[a-z_]*_ore|end_stone|smooth_basalt|dripstone_block)$/;
// blocks that are full cubes (the click search may count one the claim places before as standing)
const FULL = /^(stone|smooth_stone|cobblestone|stone_bricks|glass|dirt|netherrack|obsidian|blackstone|basalt|polished_.*|.*_planks|.*_concrete|.*_terracotta|.*_wool|redstone_block|iron_block|gold_block|diamond_block|emerald_block|lapis_block|coal_block|quartz_block|.*_stained_glass|tinted_glass|sandstone|end_stone|purpur_block|deepslate.*|tuff|calcite|andesite|diorite|granite|bricks|mud_bricks|.*_log|.*_wood)$/;

/** Is a block of this name one the build places that terrain never makes (a block of the blueprint's items that no world generates: smooth stone, glass, slabs, pistons)? */
const NATURAL = /^(stone|granite|diorite|andesite|deepslate|tuff|calcite|dirt|coarse_dirt|rooted_dirt|podzol|mycelium|grass_block|mud|clay|sand|red_sand|sandstone|red_sandstone|gravel|snow_block|ice|packed_ice|blue_ice|obsidian|netherrack|basalt|blackstone|end_stone|terracotta|.*_terracotta|.*_ore|.*_log|.*_wood|.*_leaves|moss_block|dripstone_block|amethyst_block|budding_amethyst|magma_block|soul_sand|soul_soil|glowstone|pumpkin|melon|cobblestone|mossy_cobblestone|bedrock)$/;
function ownKind(t, name) { const n = S.bare(name); return !NATURAL.test(n) && t.items.has(n); }

class BuildJob {
    /**
     * @param target  Target (target.js)
     * @param opts    { sealItem, available: Set(item) | null (null = not read yet), log(fn), now }
     */
    constructor(target, opts = {}) {
        this.t = target;
        this.o = { reach: REACH, window: WINDOW, ...opts };
        this.log = opts.log || (() => {});
        this.stage = 'survey';
        this.tasks = new Map();            // k -> task
        this.buckets = new Map();          // 'bx,by,bz' (8-cell buckets) -> tasks, for claims near the bot
        this.claims = new Map();           // k -> bot name
        this.fails = new Map();            // k -> tries that did not hold
        this.parked = new Map();           // k -> reason
        this.cool = new Map();             // k -> time before which it is not offered
        this.bots = new Map();             // name -> { station: [cells], pos }
        this.noPath = new Map();           // name -> walks in a row that found no way
        this.skips = new Map();            // task -> times skipped
        this.noStance = new Map();         // task -> when a look first found no stance
        this.surveying = null;
        this.rounds = 0;
        this.history = [];
        this.started = Date.now();
        this.done = false;
        this.result = null;
        this.available = opts.available || null;
        this.sealItem = opts.sealItem || 'smooth_stone';
        this.lit = new Set();
        // every block the crew puts down that is not a blueprint cell, from the click to its removal (temps.js); an entry whose step is over and that its placer could not take
        // away is an untemp task at once (owner list 5 Large 1: no "still needed")
        this.ledger = new TempLedger();
        this.untemps = new Set();          // the untemp tasks
        this.sector = new Map();           // bot -> its share of the box's ground plan (a pit's lane: the same bot works the same piece, owner 2026-11-23 problem 3)
        this.tempItem = opts.tempItem || null;
        this.time = { walk: 0, dig: 0, place: 0, trip: 0, idle: 0, claim: 0, peer: 0 };
        this.stats = { placed: 0, cleared: 0, scaffolds: 0, sealed: 0, filled: 0, fixed: 0, poured: 0, lit: 0, contents: 0, untemp: 0, failed: 0, surveys: 0, escapes: 0, trips: 0 };
    }

    // ---- surveys ---------------------------------------------------------------------------------------------------------------------------------------------------------

    /** Survey with `bot`'s view; sets the stage from what is left. One bot at a time; the others wait for it. */
    async resurvey(bot, why) {
        if (this.surveying) return this.surveying;
        this.surveying = (async () => {
            const sv = await survey(this.t, bot, { lit: new Set() });
            this.stats.surveys++;
            this.surveyAt = Date.now();
            if (sv.unknown) { this.log(`survey: ${sv.unknown} cells not loaded for ${bot.username}`); }
            const tasks = new Map();
            // fluids the blueprint has are poured at the end, when their basin stands: while blocks are still to be placed or cleared, a fluid in the box (even one where the blueprint
            // has it, as the world made it) is filled, or it runs into every cell that is opened next to it (live 2026-11-21 run n5: clearing next to natural lava waited for ever)
            // (once the late stage has poured, fluids stay: a block put back afterwards next to them is placed into a finished basin)
            if (!this.pouredOnce && sv.tasks.some((tk) => STAGE_OF[tk.kind] === 'prepare' || STAGE_OF[tk.kind] === 'place')) for (const tk of sv.kept) sv.tasks.push(tk);
            // temporary blocks whose step is over and that still stand: untemp tasks (inside the box only where the cell is to be empty: elsewhere the survey's own clear-then-place
            // task has it); the rest belong to a bot's step that is still going on
            // nothing but temporary blocks left: every step of the build is over, so every block of every bot is due now (a bot's column at the last stance included)
            this.endgame = !sv.tasks.some((tk) => STAGE_OF[tk.kind] === 'prepare' || STAGE_OF[tk.kind] === 'place' || STAGE_OF[tk.kind] === 'late');
            if (this.wrapping || !sv.tasks.some((tk) => STAGE_OF[tk.kind] === 'prepare' || STAGE_OF[tk.kind] === 'place' || STAGE_OF[tk.kind] === 'late')) for (const e of this.ledger.list((q) => q.how !== 'seal')) { if (!e.released && !e.orphan) { e.released = { at: Date.now(), why: 'the build is done' }; this.ledger.n.released++; } e.wetOk = !this._floodsInto(e); }
            for (const e of this.ledger.list()) { const c = { x: e.x, y: e.y, z: e.z }, h = seen(bot, c); if (e.keep && (e.how !== 'seal' || this.wrapping || this.endgame)) e.keep = null; if (h) this.ledger.check(c, h.name); if (!this.ledger.has(c) || !this._offerable(e)) continue; sv.tasks.push({ k: e.k, kind: 'untemp', i: -1, x: e.x, y: e.y, z: e.z }); }
            // a seal (outside the box) that holds no fluid back any more goes at the end; one that still does is part of the result and is counted as kept (the only kept rule)
            if (this.wrapping || !sv.tasks.some((tk) => STAGE_OF[tk.kind] === 'prepare' || STAGE_OF[tk.kind] === 'place' || STAGE_OF[tk.kind] === 'late')) for (const e of this.ledger.list((q) => q.how === 'seal' && !q.released)) { const into = wetAround(bot, e) ? this._floodsInto(e) : null; if (into) { e.convert = `seal: the fluid behind it would run into the finished box at ${into}`; if (!sv.tasks.some((tk) => tk.k === e.k)) sv.tasks.push({ k: e.k, kind: 'untemp', i: -1, x: e.x, y: e.y, z: e.z, convert: true }); } else { e.released = { at: Date.now(), why: 'the box is done' }; e.wetOk = true; if (!sv.tasks.some((tk) => tk.k === e.k)) sv.tasks.push({ k: e.k, kind: 'untemp', i: -1, x: e.x, y: e.y, z: e.z }); } }
            // the blueprint's container contents: a goal per container and item, once its container stands as the blueprint has it (late stage: when every block does)
            for (const g of this.t.contents || []) { const h = sv.have[g.i]; if (!(this.contentsDone && this.contentsDone.has(g.k)) && h && S.matches(this.t.stateOf(g.i), h)) sv.tasks.push(this._contentsTask(g)); }
            for (const tk of sv.tasks) {
                if (this.parked.has(tk.k)) continue;
                if (tk.kind !== 'seal' && tk.kind !== 'ignite' && this.available && !this._itemOk(tk)) { const it = this._itemOf(tk); if (this.outOfStock && this.outOfStock.has(it)) this._park(tk, `out of stock: ${it}`); else this.parked.set(tk.k, `missing_item ${it}`); continue; }
                tasks.set(tk.k, tk);
            }
            // wrapping up (the run's time is over, wrapUp): only the temporary blocks are work now
            if (this.wrapping) for (const [k, tk] of tasks) if (tk.kind !== 'untemp') tasks.delete(k);
            this.tasks = tasks;
            this.untemps = new Set([...tasks.values()].filter((tk) => tk.kind === 'untemp'));
            this.fluidLeft = [...tasks.values()].some((tk) => tk.kind === 'fill' || tk.kind === 'seal');
            this._breakCycles(bot);
            // the terrain is the pit's alone: once its rounds are used up, what it left (a cell it could not dig, water that came back) is parked with that reason, the builder
            // does not dig the site itself (owner list 5 Large 3: no builder-specific digger)
            if (this.pitRounds >= PIT_ROUNDS && !(this.pitPhase && !this.pitPhase.done)) {
                let n = 0, adopted = 0; const ex = [], by = {};
                const tempNames = new Set(require('../work/bot/tempblocks').only());
                for (const [k, tk] of [...tasks]) {
                    if (!(tk.kind === 'clear' || tk.kind === 'fill' || tk.kind === 'seal')) continue;
                    const h = bot ? seen(bot, tk) : null;
                    // a temporary block of the operator's kind that no ledger knows (the pit's movement blocks of a bot whose list did not hold them, b081h: 4 pumpkins): the crew's
                    // to take away like any orphan, not ground left by the pit
                    if (h && tempNames.has(S.bare(h.name)) && tk.kind === 'clear') { this.ledger.intend(tk, h.name, 'pillar', 'pit'); this.ledger.observe(tk, h.name); const e = this.ledger.get(tk); if (e) { e.orphan = { at: Date.now(), why: 'left by the pit' }; e.released = e.released || { at: Date.now(), why: 'left by the pit' }; } tasks.delete(k); adopted++; continue; }
                    // a block of the build itself in a cell the blueprint (or the phase its piston rests in) has otherwise: the crew's own placing, or one of its pistons moved it
                    // (b081m: 12 cells, slabs pulled under their layer, glass pushed up, a sticky piston, smooth stone over a retracted piston). Not terrain: the crew digs it and
                    // places what belongs there, as with any block of its own
                    // (in the place stage: as a clear of the site it put the stage back to prepare, where nothing of the build is placed, and the crew stood still, b081o)
                    if (h && tk.kind === 'clear' && ownKind(this.t, h.name)) { tk.stageAs = 'place'; (this.stats.ownRedo = (this.stats.ownRedo || 0) + 1); continue; }
                    this._park(tk, 'left by the pit'); tasks.delete(k); n++;
                    const nm = h ? S.bare(h.name) : '?'; by[nm] = (by[nm] || 0) + 1; if (ex.length < 12) ex.push(`${k} ${tk.kind} ${nm}`);
                }
                if (adopted) { this.log(`${adopted} temporary blocks the pit left (in no ledger) are the crew's to take away`); setTimeout(() => this._offerTemps(Date.now(), true), 0); }
                if (n) this.log(`${n} cells the pit left after ${this.pitRounds} rounds are parked (the builder does not dig the site): ${JSON.stringify(by)}; ${ex.join('; ')}`);
            }
            this.buckets = new Map();
            for (const tk of tasks.values()) { const k = `${Math.floor(tk.x / 8)},${Math.floor(tk.y / 8)},${Math.floor(tk.z / 8)}`; (this.buckets.get(k) || this.buckets.set(k, []).get(k)).push(tk); }
            this.claims.clear();
            this.relaxed = false; this.stallSince = 0;
            const by = {}; for (const tk of tasks.values()) by[tk.kind] = (by[tk.kind] || 0) + 1;
            let stage = 'settle';
            for (const st of ORDER) if ([...tasks.values()].some((tk) => stageOf(tk) === st)) { stage = st; break; }
            if (sv.unknown) stage = this.stage === 'survey' ? 'survey' : stage;
            this.history.push({ t: Date.now(), why, stage, right: sv.right, dynamic: sv.dynamic, unknown: sv.unknown, by, parked: this.parked.size });
            this.log(`survey (${why}): ${sv.right} right, ${sv.dynamic} dynamic, ${sv.phased} pistons in the other phase, ${sv.unknown} unknown, work ${JSON.stringify(by)}, parked ${this.parked.size} -> ${stage}`);
            // the tail by name (what each cell holds and should hold): a cell that keeps coming back shows itself here
            if (tasks.size && tasks.size <= 40) this.log(`survey tail: ${[...tasks.values()].map((tk) => { const h = sv.have && tk.i >= 0 ? sv.have[tk.i] : null, w = tk.i >= 0 ? this.t.wantOf(tk) : null; return `${tk.kind} ${tk.k}${w ? ' want ' + S.str(w.name, S.decidedProps(w.name, w.props)).replace('minecraft:', '') : ''}${h ? ' has ' + S.str(h.name, S.decidedProps(h.name, h.props)).replace('minecraft:', '') : ''}${this.fails.get(tk.k) ? ' x' + this.fails.get(tk.k) : ''}`; }).join(' | ')}`);
            if (stage === 'settle') {
                if (this.stage === 'settle' && !sv.unknown) { this._finish(sv); }
                this.stage = 'settle';
                this.settleAt = Date.now() + 4000;
            } else this.stage = stage;
            if (stage === 'late') this.pouredOnce = true;
            // areas cut before the first survey (a supply trip asked for the area's bill first) were cut on no work at all: cut again now that the work is known
            if (this._parts && this._parts.uniform && this.tasks.size) { this._parts = null; this._tileSec = null; }
            this._frontier();
        })();
        try { await this.surveying; } finally { this.surveying = null; }
    }

    _itemOf(tk) { if (tk.kind === 'fill' || tk.kind === 'seal' || tk.kind === 'scaffold') return this.tempItem || this.sealItem; if (tk.kind === 'ignite') return 'flint_and_steel'; if (tk.kind === 'contents') return tk.item; const r = tk.i >= 0 ? this.t.recipeOf(tk) : null; return r && r.item; }
    /** A container goal as a task: a closed one (no face of it open in the finished build) in the place stage, the rest late. */
    _contentsTask(g) { return { ...g, kind: 'contents', ...(g.closed ? { stageAs: 'place' } : {}) }; }
    /** The container just placed at tk: its closed goals are work now (the next survey may come too late: its last open face is placed meanwhile). */
    _contentsAfter(tk) {
        for (const g of (this.t.contentsAt && this.t.contentsAt.get(tk.k)) || []) {
            if (!g.closed || (this.contentsDone && this.contentsDone.has(g.k)) || this.tasks.has(g.k) || this.parked.has(g.k)) continue;
            const t = this._contentsTask(g); this.tasks.set(t.k, t);
            const bk = `${Math.floor(t.x / 8)},${Math.floor(t.y / 8)},${Math.floor(t.z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(t);
        }
    }
    /** Would placing tk close the last open face of a closed container whose contents are not set yet? (it waits for them; a goal parked or given up does not hold it) */
    _closesUnfilled(tk, bot) {
        const at = this.t.contentsAt; if (!at || !at.size) return false;
        const N6 = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
        for (const [dx, dy, dz] of N6) {
            const c = { x: tk.x + dx, y: tk.y + dy, z: tk.z + dz }, gs = at.get(key(c.x, c.y, c.z));
            if (!gs || !gs.some((g) => g.closed && !(this.contentsDone && this.contentsDone.has(g.k)) && !this.parked.has(g.k))) continue;
            const open = N6.filter(([ex, ey, ez]) => { const q = { x: c.x + ex, y: c.y + ey, z: c.z + ez }, h = seen(bot, q); return !h || S.AIR.has(h.name) || SV.REPLACEABLE.test(h.name); });
            if (open.length === 1 && open[0][0] === -dx && open[0][1] === -dy && open[0][2] === -dz) return true;
        }
        return false;
    }
    /** How many of its item a task needs: a container's goal its count, a block one. */
    _countOf(tk) { return tk.kind === 'contents' ? tk.count : 1; }
    /** The goals of the closed container that place task tk puts down, not set yet and in stock: they are set from the same stance right after the placement (drive.work), so
     *  the block and its contents are one piece of work (b081y5: the goals made tasks after the placement needed a second walk, 20-30 cells down into the Nether box, and
     *  the walks ended 'no plan'). */
    _closedGoals(tk) {
        if (tk.kind !== 'place' || !this.t.contentsAt) return [];
        const gs = this.t.contentsAt.get(tk.k) || [];
        return gs.filter((g) => g.closed && !(this.contentsDone && this.contentsDone.has(g.k)) && !this.parked.has(g.k) && (!this.available || this.available.has(g.item)));
    }
    /** What a task takes from the pack: [[item, count]] (a closed container's placing: its block and its contents). */
    _needs(tk) { const it = this._itemOf(tk), out = it ? [[it, this._countOf(tk)]] : []; for (const g of this._closedGoals(tk)) out.push([g.item, g.count]); return out; }
    /** need[item] += what tk takes (items `skip` says not to ask for left out). */
    _addNeeds(need, tk, skip = () => false) { for (const [it, n] of this._needs(tk)) if (!skip(it)) need[it] = (need[it] || 0) + n; return need; }
    /** Does the pack (`has`) hold all that tk takes? */
    _carries(tk, has) { return this._needs(tk).every(([it, n]) => has(it) >= n); }
    _itemOk(tk) { if (tk.kind === 'clear' || tk.kind === 'fix') return true; const it = this._itemOf(tk); return !it || this.available.has(it); }

    _finish(sv) {
        // wrapping up with temporary blocks still standing: not finished (finished, the crew left and its last blocks were orphaned for good, bt075e w3); their parked untemp tasks
        // are tried again, as long as the run's wrap-up time lasts
        if (this.wrapping && this.ledger.list((e) => !e.keep).length) {
            this.parked.clear(); this.fails.clear(); this.cool.clear(); if (this.parkedTk) this.parkedTk.clear();
            this._offerTemps(Date.now(), true); this.stage = 'survey';
            return;
        }
        // temporary blocks still standing at the end: the build is not finished while one stands (b081ai1-3, 1.21.1: all three ended by themselves with 14 / 4 / 8 pumpkins,
        // parked 'no stance' or orphaned as the crew left): their parked untemp tasks are tried again, with stances that build up to them (endgame), up to TEMP_ROUNDS times
        if (this.ledger.list((e) => !e.keep && e.state !== 'pending').length && (this.tempRounds || 0) < TEMP_ROUNDS) {
            this.tempRounds = (this.tempRounds || 0) + 1; this.endgame = true;
            this.log(`temporary blocks round ${this.tempRounds}: ${this.ledger.size} still standing, their tasks tried again`);
            for (const [k, { tk }] of [...(this.parkedTk || new Map())]) if (tk.kind === 'untemp') this._unpark(k, tk);
            for (const e of this.ledger.list()) if (!e.released && !e.orphan) { e.released = { at: Date.now(), why: 'the build is done' }; this.ledger.n.released++; }
            this._offerTemps(Date.now(), true); this.stage = 'survey';
            return;
        }
        // parked cells get more rounds (a neighbour that was missing may stand now, a mob may have moved): every cell is tried again, up to ROUNDS times
        if (this.parked.size && this.rounds < ROUNDS) {
            this.rounds++;
            this.log(`round ${this.rounds + 1}: ${this.parked.size} parked cells are tried again`);
            if (this.revived) this.revived.clear();
            this.parked.clear(); this.fails.clear(); this.cool.clear(); if (this.parkedTk) this.parkedTk.clear();
            this.stage = 'survey';
            return;
        }
        this.done = true;
        const parked = [...this.parked.entries()].map(([k, why]) => ({ k, why }));
        this.result = { ok: parked.length === 0, right: sv.right, dynamic: sv.dynamic, parked, minutes: Math.round((Date.now() - this.started) / 6000) / 10, stats: { ...this.stats } };
        this.log(`build finished: ${parked.length ? parked.length + ' cells parked' : 'every cell right'} after ${this.result.minutes} min`);
    }

    /** The lowest layer that still has blocks to place (the window starts there), and the highest that still has blocks to clear. */
    _frontier() {
        let f = Infinity, fAll = Infinity, c = -Infinity; const now = Date.now(), b = this.t.box, nx = Math.ceil(b.sx / TILE), nz = Math.ceil(b.sz / TILE), own = new Float64Array(nx * nz).fill(Infinity), lowTk = new Array(nx * nz), work = new Uint8Array(nx * nz);
        for (const tk of this.tasks.values()) {
            if (this.parked.has(tk.k)) continue;
            if ((tk.kind === 'place' || tk.kind === 'fix') && this.t.inside(tk.x, tk.y, tk.z)) work[Math.floor((tk.x - b.x) / TILE) + Math.floor((tk.z - b.z) / TILE) * nx] = 1;
            if ((tk.kind === 'place' || tk.kind === 'fix') && tk.y < fAll) fAll = tk.y;
            // a cell no stance has reached for 15 s does not hold the window (four unreachable cells in the lowest layer left eight bots idle with 7 500 blocks above, live
            // 2026-11-23 fy1 w2); it is still offered and tried, and parked after two minutes
            const ns = this.noStance.get(tk.k); if (ns && now - ns > 15000 && (tk.kind === 'place' || tk.kind === 'fix')) continue;
            if ((tk.kind === 'place' || tk.kind === 'fix') && tk.y < f) f = tk.y;
            // a cell that has been its tile's lowest for three minutes without being placed (a dependency, an item, a stance it does not get) no longer holds the tile's window;
            // it is still offered and tried (3 925 of 4 425 cells waited above the window behind a few such cells, live 2026-11-24 ha25 w2)
            if ((tk.kind === 'place' || tk.kind === 'fix') && this.t.inside(tk.x, tk.y, tk.z) && !(tk.lowSince && now - tk.lowSince > 180000)) { const i = Math.floor((tk.x - b.x) / TILE) + Math.floor((tk.z - b.z) / TILE) * nx; if (tk.y < own[i]) { own[i] = tk.y; lowTk[i] = tk; } }
            if (tk.kind === 'clear' && tk.y > c) c = tk.y;
        }
        for (const t of lowTk) if (t && !t.lowSince) t.lowSince = now;
        // each tile's window starts at the lowest open layer of the tile and its eight neighbours (a tower is not built up beside a part still open low down, whose stances it would hide)
        const low = new Float64Array(nx * nz).fill(Infinity); let hi = -Infinity;
        for (let tz = 0; tz < nz; tz++) for (let tx = 0; tx < nx; tx++) {
            let m = Infinity;
            for (let az = Math.max(0, tz - 1); az <= Math.min(nz - 1, tz + 1); az++) for (let ax = Math.max(0, tx - 1); ax <= Math.min(nx - 1, tx + 1); ax++) m = Math.min(m, own[ax + az * nx]);
            low[tx + tz * nx] = m; if (work[tx + tz * nx] && m > hi) hi = m;
        }
        // (the claim's scan reads layers up to frontierMax + the window: a tile whose cells no longer hold the window (none fresh, topAt Infinity) has no upper bound either. Taken
        // as -Infinity, every remaining cell old, the scan read nothing: b081z5 (mineflayer, 1.21.1) and b081y4 (native) tails, 142 / 332 cells whyNot called ready, claims
        // 'nothing ready' for 25+ minutes, 1 000 empty claims a minute; the stale-station guess of b8c14b20 was not it)
        this._local = { nx, nz, low }; this.frontierMax = hi === -Infinity ? Infinity : hi; this._frontDirty = false; this._frontAt = Date.now();
        // (every cell left one no stance reaches: the band's low end is the lowest of them, not Infinity, or the scan read nothing: b081ab4's last 5 cells, 'frontier -',
        // 'scanned 0' for the run's last 15 minutes)
        this.frontier = Number.isFinite(f) ? f : fAll; this.clearTop = c;
    }

    // ---- what may be done now --------------------------------------------------------------------------------------------------------------------------------------------

    /** Is task `tk` ready in `bot`'s view of the world? (`pending`: cells this bot has just sent a placement for and not read back yet: they count as standing.) */
    ready(tk, bot, now, pending = null, soft = false) {
        if (this.parked.has(tk.k) || (this.cool.get(tk.k) || 0) > now) return false;
        if (tk.kind === 'untemp') {
            // any stage; the top of a stack first; never one that holds back a fluid (a temporary block taken away beside the Nether's lava let it run onto the crew: 22 deaths
            // "tried to swim in lava" on two worlds, live 2026-11-23 fz1)
            if (this.tasks.has(key(tk.x, tk.y + 1, tk.z)) && this.tasks.get(key(tk.x, tk.y + 1, tk.z)).kind === 'untemp') return false;
            // one that holds a fluid back now is kept by that named rule (counted, looked at again at the next survey), not offered for ever; a seal whose fluid cannot reach a
            // box cell that must stay open goes anyway (the owner wants a clean site: a seal is a temporary block too)
            // at the job's end (the wrap-up, or nothing of the build left) such a block is not kept: it is turned into terrain, dug and replaced by the box's own rubble at once
            // (the orchestrator's ruling of 2026-11-28, contract item 5 as for lake fills: pc075a c0 ended with six pumpkins 'holds a fluid back' outside the box)
            if (tk.convert) return true;
            if (wetAround(bot, tk) && !(this.ledger.get(tk) || {}).wetOk && (this.wrapping || this.endgame)) { tk.convert = true; return true; }
            if (wetAround(bot, tk) && !(this.ledger.get(tk) || {}).wetOk) { this.ledger.keep(tk, 'holds a fluid back'); if (this.tasks.get(tk.k) === tk) this.tasks.delete(tk.k); this.untemps.delete(tk); return false; }
            return true;
        }
        // a wrong block dug out of a cell to place (kind clear, `after` place) belongs to the place stage: it was never ready there and held the crew idle for good (live 2026-11-23 fx1 w1)
        // a portal whose frame stands is lit in the place stage too: cells that no stance reaches (parked, tried again every 90 s) held that stage 100 min with 36 portals unlit (b081ac5 w5)
        if (stageOf(tk) !== this.stage && !(tk.after && STAGE_OF[tk.after] === this.stage) && !this._lightsEarly(tk, bot)) return false;
        // relaxed (a stall): the order rules go, never the fluid rule (relaxed clearing dug the rock round lava pockets and the lava ran through the dug box: five deaths in six
        // seconds, live 2026-11-23 fz8 w5)
        // a machine is not powered while it is built: its power sources last, an observer after the cell it watches (machine.js)
        // (not in a stall: the cells its machine waits for are ones no stance reaches, parked and tried again in turn, and its sources waited to the end of the run with the
        // place stage, so the 36 portals were never lit: b081w4/w5, 25 power sources behind 30-53 cells high in the air for 90 minutes)
        if ((tk.kind === 'place' || tk.kind === 'fix') && !this.relaxed && !this._fewLeft(now) && this._machineWaits(tk, now)) return false;
        if (this.relaxed) return !(tk.kind === 'clear' && [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]].some(([dx, dy, dz]) => { const h = seen(bot, { x: tk.x + dx, y: tk.y + dy, z: tk.z + dz }); return h && (h.name === 'water' || h.name === 'lava' || h.props.waterlogged === 'true'); }));
        if (tk.kind === 'scaffold') return true;
        if (tk.kind === 'clear') {
            // (a clear task now is a wrong block in a cell to build, or a scaffold's cell: the site's terrain and fluids are the pit's, job.planPit)
            // a scaffold stays until the block it was put there for stands (its lifetime, _scaffoldServed), not while any block beside it waits
            if (this.scaffoldFor && this.scaffoldFor.has(tk.k)) return false;
            // never next to a fluid (it would run in)
            for (const [dx, dy, dz] of [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]]) { const h = seen(bot, { x: tk.x + dx, y: tk.y + dy, z: tk.z + dz }); if (h && (h.name === 'water' || h.name === 'lava' || h.props.waterlogged === 'true')) return false; }
            return true;
        }
        if (tk.kind === 'place' || tk.kind === 'fix') {
            // never the last open face of a closed container before its contents are set (the owner's Nether blueprint: droppers and hoppers with no face open when built)
            if (tk.kind === 'place' && this._closesUnfilled(tk, bot)) return false;
            // a block dug out to open a closed-in cell goes back after that cell is placed (or given up)
            // (never a wait on a block that itself rests on this one: a cycle, nobody places either)
            if (tk.waitFor && this.tasks.has(tk.waitFor) && !this.parked.has(tk.waitFor) && !this._restsOn(this.tasks.get(tk.waitFor), tk)) return false;
            if (tk.y > this.topAt(tk.x, tk.z)) return false;
            const r = this.t.recipeOf(tk);
            if (tk.kind === 'place' && r) for (const d of r.deps) {
                const x = tk.x + d[0], y = tk.y + d[1], z = tk.z + d[2];
                if (pending && pending.has(key(x, y, z))) continue;
                // a dependency that is parked does not hold the block (it waited for good and held the window, live 2026-11-23 ga2 w2): the block is tried, the click search decides
                if (this.parked.has(key(x, y, z))) continue;
                const want = this.t.at(x, y, z), h = seen(bot, { x, y, z });
                if (!want || !h || !S.matches(want, h)) {
                    // a soft dependency (the cell an observer watches) holds only while that cell can be placed now itself: a chain of observers watching observers up past the
                    // window waited for ever (live 2026-11-21 run n7)
                    if (r.soft && r.soft.includes(d) && !soft) { const dt = this.tasks.get(key(x, y, z)); if (!dt || !this.ready(dt, bot, now, pending, true)) continue; }
                    return false;
                }
            }
            return true;
        }
        return true;
    }

    /** The window of layers over the frontier that may be placed now: two, five for 20 s after a claim found fewer ready cells than bots (a few stuck low cells held the crew idle
     *  with 7 500 blocks above, live 2026-11-23 gb1 w2); the dependencies still decide. */
    win() { return (this.winBoost || 0) > Date.now() ? this.o.window + 3 : this.o.window; }

    /** The highest layer that may be placed now at column (x, z): the lowest open layer of its own tile and the eight around it, plus the window. A small part of the build (a 3x3
     *  unit of smooth stone, slabs, a bed and a trapdoor) is built up to the reach of one stance while the rest of the box waits elsewhere: one global window of four layers
     *  held every part at the height of the lowest open cell anywhere (owner 2026-11-23 list 4 problem 4). Infinity where nothing is left to place around the column. */
    topAt(x, z) {
        if (this._frontDirty && Date.now() - (this._frontAt || 0) > 1500) this._frontier();
        const L = this._local, b = this.t.box;
        if (!L) return this.frontier + this.win();
        const tx = Math.floor((x - b.x) / TILE), tz = Math.floor((z - b.z) / TILE);
        if (tx < 0 || tz < 0 || tx >= L.nx || tz >= L.nz) return Infinity;
        return L.low[tx + tz * L.nx] + this.win();
    }

    /**
     * A place task that no stance reaches because the build closed it in (a hopper between smooth stone and the glass placed over it first: no click gives its facing, the best
     * crew's last 96 cells waited 30 minutes, hc1 w2): a built neighbour whose removal gives a click from one of the stances in range (`cands`) is dug out (kind clear, `after`
     * place, `waitFor` the closed cell) and placed again once the closed cell is. Only a block the crew gets back: a bot whose tools return it as its own item digs it (`digBy`,
     * recover.js: glass needs Silk Touch), or the supply holds a spare beyond the blueprint's need (`loses`). Never a container, a block another block rests on, a block beside
     * an observer (the change sets the machine off), a cell with a task or a claim. Once per closed cell. True when a dig-out was added.
     */
    _unblock(bot, name, seed, cands) {
        if (seed.kind !== 'place' || process.env.BUILD_UNBLOCK === '0' || !cands.length) return false;
        const u = this.unblocks || (this.unblocks = new Map());
        if (u.has(seed.k)) return false;
        u.set(seed.k, null);
        const crew = this.pool ? [...this.pool.bots] : [[name, bot]];
        const N6 = [[0, 1, 0], [0, -1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]], why = [];
        for (const [dx, dy, dz] of N6) {
            const c = { x: seed.x + dx, y: seed.y + dy, z: seed.z + dz }, k = key(c.x, c.y, c.z);
            if (!this.t.inside(c.x, c.y, c.z) || this.tasks.has(k) || this.parked.has(k) || this.claims.has(k)) continue;
            const i = this.t.idx(c.x, c.y, c.z); if (this.t.isAir(i)) continue;
            const want = this.t.at(c.x, c.y, c.z), h = seen(bot, c);
            if (!want || !h || !S.matches(want, h)) continue;
            if (/(chest|barrel|shulker_box|hopper|furnace|dropper|dispenser|_bed|piston|piston_head)$/.test(h.name)) { why.push(`${S.bare(h.name)}: kept`); continue; }
            // nothing rests on it, nothing watches it
            const rests = N6.some(([ex, ey, ez]) => { const n = { x: c.x + ex, y: c.y + ey, z: c.z + ez, i: this.t.inside(c.x + ex, c.y + ey, c.z + ez) ? this.t.idx(c.x + ex, c.y + ey, c.z + ez) : -1 }; if (n.i < 0) return false; const hn = seen(bot, n); if (hn && hn.name === 'observer') return true; const r = this.t.recipeOf(n); return !!r && (r.deps || []).some((d) => n.x + d[0] === c.x && n.y + d[1] === c.y && n.z + d[2] === c.z) && hn && !S.AIR.has(hn.name); });
            if (rests) { why.push(`${S.bare(h.name)}: holds or is watched`); continue; }
            // does it open a click?
            const opens = cands.slice(0, 8).some((cd) => { const w = this._world(bot, cd.standing ? null : cd.f, cd.dug ? cd.f : null); w.over.set(k, P.AIR); return !!this._way(w, seed, cd.f, { noUnder: true }); });          // (a click that the removal opens: not the under-the-feet one, which needs no removal)
            if (!opens) { why.push(`${S.bare(h.name)}: opens no click`); continue; }
            const item = (this.t.recipeOf({ ...c, i }) || {}).item;
            if (!item) continue;
            const by = new Set(); for (const [n, b] of crew) if (b && b.entity && RC.getBack(b, h.name, item).ok) by.add(n);
            const spare = this.spareOf(item);
            if (!by.size && spare < 1) { why.push(`${S.bare(h.name)}: ${RC.getBack(bot, h.name, item).why}, no spare ${item}`); continue; }
            const t = { k, x: c.x, y: c.y, z: c.z, i, kind: 'clear', after: 'place', waitFor: seed.k, unblock: seed.k, digBy: by.size ? by : null, loses: by.size ? null : item };
            this.tasks.set(k, t);
            const bk = `${Math.floor(c.x / 8)},${Math.floor(c.y / 8)},${Math.floor(c.z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(t);
            u.set(seed.k, k); this.noStance.delete(seed.k); this.stats.unblocks = (this.stats.unblocks || 0) + 1;
            if (!by.size) (this.lost || (this.lost = new Map())).set(item, ((this.lost && this.lost.get(item)) || 0) + 1);          // the spare is taken now (two dig-outs never count on one)
            this.log(`unblock: ${S.bare(h.name)} at ${k} is dug out for the closed-in ${S.bare(this.t.wantOf(seed).name)} at ${seed.k} and put back after it (${by.size ? `got back by ${[...by].join(', ')}` : `not got back: one of the ${spare} spare ${item}`})`);
            return true;
        }
        if (why.length) this.log(`unblock: nothing to dig out for ${S.bare(this.t.wantOf(seed).name)} at ${seed.k} (${why.join('; ')})`);
        return false;
    }
    /** Items of `item` the supply holds beyond what the blueprint needs, less those lost by dig-outs (the harness fills the chest with about 5 % more). */
    spareOf(item) { const tot = (this.supply && this.supply.totals[item]) || 0, need = this.t.items.get(item) || 0; return tot - need - ((this.lost && this.lost.get(item)) || 0); }

    /** Does the block of place task a need the cell of b (a dependency of its recipe: its support, the cell it faces)? */
    _restsOn(a, b) { const r = a.i >= 0 ? this.t.recipeOf(a) : null; return !!r && r.deps.some((d) => a.x + d[0] === b.x && a.y + d[1] === b.y && a.z + d[2] === b.z); }
    /** A scaffold task in a cell beside tk that is to end up empty (below first), unless one is there already. */
    _scaffoldFor(tk) {
        // only a cell whose block, clicked, gives the wanted state (Target.supportsOf): a trapdoor facing west, top half, goes against the block east of it or above it, never
        // the one below it (the 64 floating trapdoors of iron-farm-34 got a scaffold below and stayed 'ready, no stance' to the end of hc1/hd1)
        const sup = tk.i >= 0 ? this.t.supportsOf(tk.i) : null;
        // the block over it gives the click (from on top of it, under the feet: a trapdoor's top half) and the blueprint has one there still to place: the cell waits for it
        // instead of a scaffold in the air (b081k: scaffolds of the floating trapdoors were 75 % of the bot-seconds over two temporary blocks)
        if (sup && sup.some(([x, y, z]) => x === tk.x && y === tk.y + 1 && z === tk.z)) {
            const ak = key(tk.x, tk.y + 1, tk.z), at = this.tasks.get(ak);
            // (not when the block over it rests on this cell: a redstone torch, a repeater or a wire on the stone waited for, which waited for its support for good: b081ab4's
            // last torch tower at 126,70..111,200, six stones and six torches 'ready' and never claimable, 1.21.1)
            if (at && at.kind === 'place' && !this.parked.has(ak) && !this._restsOn(at, tk)) { tk.waitFor = ak; this.log(`${S.bare(this.t.wantOf(tk).name)} at ${tk.k} waits for the block over it (${S.bare(this.t.wantOf(at).name)}), then goes in under the feet`); return true; }
        }
        const dirs = sup ? sup.map(([x, y, z]) => [x - tk.x, y - tk.y, z - tk.z]).sort((a, b) => (a[1] < 0 ? 0 : a[1] > 0 ? 1 : 2) - (b[1] < 0 ? 0 : b[1] > 0 ? 1 : 2)) : [[0, -1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]];          // below first when it gives the state, then above (the bot stands on the scaffold and puts the block in under its feet, owner ruling 2026-11-26), then beside
        for (const [dx, dy, dz] of dirs) {
            const c = { x: tk.x + dx, y: tk.y + dy, z: tk.z + dz }, k = key(c.x, c.y, c.z);
            if (this.parked.has(k)) continue;
            if (this.tasks.has(k)) { if (this.tasks.get(k).kind === 'scaffold') return false; continue; }
            if (this.t.inside(c.x, c.y, c.z) && !this.t.isAir(this.t.idx(c.x, c.y, c.z))) continue;
            // never beside a wire or a pane of the blueprint (built or to be built): its shape would change as the scaffold goes in and out (owner list 5 Small 2, TASK-077)
            if (require('./drive').touchesShape(require('./drive').planned(this), c.x, c.y, c.z)) continue;
            const s = { k, x: c.x, y: c.y, z: c.z, i: -1, kind: 'scaffold', for: tk.k };
            this.tasks.set(k, s); (this.scaffoldFor || (this.scaffoldFor = new Map())).set(k, tk.k);          // its lifetime: until that block stands (or is parked)
            const bk = `${Math.floor(c.x / 8)},${Math.floor(c.y / 8)},${Math.floor(c.z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(s);
            this.log(`scaffold at ${k} for ${tk.kind} ${tk.k} (${S.bare(this.t.wantOf(tk).name)})`);
            return true;
        }
        return false;
    }

    /** Is the cell of task tk already what the task would make it? */
    _already(tk, bot) {
        const h = seen(bot, tk);
        if (!h) return false;
        // (a clear task with a placing after it is not done on an empty cell: it turns into the placing, it is not dropped)
        if (tk.kind === 'clear' || tk.kind === 'untemp') return S.AIR.has(h.name) && !tk.after;
        if (tk.kind === 'seal' || tk.kind === 'fill') return h.name !== 'water' && h.name !== 'lava' && h.props.waterlogged !== 'true' && !/^(seagrass|tall_seagrass|kelp|kelp_plant|bubble_column)$/.test(h.name);
        if (tk.kind === 'place' && tk.i >= 0) { const w = this.t.wantOf(tk); return S.matches(w, h); }
        return false;
    }

    /**
     * The tail of the place stage: under FEW_LEFT place tasks for FEW_MS. The machine rule goes then too (b081x4: the stall rule never fired with two bots holding claims, and 25
     * power sources waited on 56-78 cells no stance reached while the run's time ran out). Counted at most every 10 s.
     */
    _fewLeft(now) {
        if (this.stage !== 'place') return false;
        const f = this._few || (this._few = { at: 0, n: Infinity, since: 0 });
        if (now - f.at > 10000) { f.at = now; let n = 0; for (const t of this.tasks.values()) if (t.kind === 'place' && ++n >= FEW_LEFT) break; f.n = n; if (n >= FEW_LEFT) f.since = 0; else if (!f.since) f.since = now; }
        return f.n < FEW_LEFT && !!f.since && now - f.since >= FEW_MS;
    }

    /**
     * Rule: a portal is lit as soon as every block round its opening stands, even while unrelated cells of the place stage are still open (only the late stage lit before).
     * Cells outside the frame (a trapdoor, glass, a scaffold no stance reaches) cannot keep the lighting from starting.
     */
    _lightsEarly(tk, bot) {
        if (tk.kind !== 'ignite' || this.stage !== 'place' || !tk.portal) return false;
        const p = tk.portal, t = this.t, own = new Set(p.cells);
        for (const j of p.cells) {
            const c = t.cell(j);
            for (const [dx, dy, dz] of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]) {
                if (p.axis === 'x' ? dz : dx) continue;          // along the portal's thickness is the open side, not the frame
                const x = c.x + dx, y = c.y + dy, z = c.z + dz; if (!t.inside(x, y, z) || own.has(t.idx(x, y, z))) continue;
                const want = t.at(x, y, z), h = seen(bot, { x, y, z });
                if (!want || !h || !S.matches(want, h)) return false;
            }
        }
        return true;
    }

    /** Bots at work per area, `name` left out: sector index -> bots whose stance lies in it and that hold a claim now. */
    _busySectors(name) {
        const active = new Set(this.claims.values()), busy = new Map();
        for (const [n, b] of this.bots) { if (n === name || !b.station || !active.has(n)) continue; const o = b.station[0], si = this.sectorAt(o.x, o.z); if (si >= 0) busy.set(si, (busy.get(si) || 0) + 1); }
        return busy;
    }

    /** The machine rule for tk (machine.js): why it waits, or null. */
    _machineWaits(tk, now) {
        return MC.waits(this.t, tk, (j) => { const c = this.t.cell(j), k = key(c.x, c.y, c.z), q = this.tasks.get(k); return !!q && q !== tk && (q.kind === 'place' || q.kind === 'fix') && !this.parked.has(k); }, now);
    }

    /** Why task `tk` is not ready (for the stall log): the first rule that holds it. */
    whyNot(tk, bot, now) {
        if (this.parked.has(tk.k)) return 'parked';
        { const mw = (tk.kind === 'place' || tk.kind === 'fix') ? this._machineWaits(tk, now) : null; if (mw) return mw; }
        if ((this.cool.get(tk.k) || 0) > now) return 'cooling';
        if (stageOf(tk) !== this.stage && !(tk.after && STAGE_OF[tk.after] === this.stage) && !this._lightsEarly(tk, bot)) return this.stage === 'prepare' ? 'the site is being cleared (the pit)' : `stage ${STAGE_OF[tk.kind]}`;
        if ((tk.kind === 'place' || tk.kind === 'fix') && tk.y > this.topAt(tk.x, tk.z)) return `above the window (local top ${this.topAt(tk.x, tk.z)})`;
        const r = tk.i >= 0 ? this.t.recipeOf(tk) : null;
        if (tk.kind === 'place' && r) for (const d of r.deps) {
            const x = tk.x + d[0], y = tk.y + d[1], z = tk.z + d[2], want = this.t.at(x, y, z), h = seen(bot, { x, y, z });
            if (!want || !h || !S.matches(want, h)) return `waits for ${x},${y},${z} ${want ? S.str(want.name, S.decidedProps(want.name, want.props)) : '?'} (has ${h ? S.str(h.name, S.decidedProps(h.name, h.props)) : '?'}${this.parked.has(key(x, y, z)) ? ', parked' : ''})`;
        }
        if (tk.kind === 'clear') {
            for (let dx = -1; dx <= 1; dx++) for (let dz = -1; dz <= 1; dz++) { const up = this.tasks.get(key(tk.x + dx, tk.y + 1, tk.z + dz)); if (up && up.kind === 'clear') return 'under a cell to clear'; }
            for (const [dx, dy, dz] of [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]]) { const h = seen(bot, { x: tk.x + dx, y: tk.y + dy, z: tk.z + dz }); if (h && (h.name === 'water' || h.name === 'lava' || h.props.waterlogged === 'true')) return `next to ${h.name} at ${tk.x + dx},${tk.y + dy},${tk.z + dz}`; }
        }
        return 'ready';
    }

    /** Every task left, with why it is left (owner list 5 Large 3.1: find why the placements left in a run were left): kind, block, the order rule or state that holds it, no stance,
     *  fails, parked reason; `byWhy` counts them. `bot` reads the world (default: a crew member). */
    leftover(bot = null) {
        const b = bot || (this.pool && [...this.pool.bots.values()].find((x) => x && x.entity)) || null, now = Date.now(), cells = [], byWhy = {};
        for (const tk of this.tasks.values()) {
            if (tk.kind === 'untemp') continue;
            let why = this.parked.has(tk.k) ? `parked: ${this.parked.get(tk.k)}` : b ? this.whyNot(tk, b, now) : '?';
            if (why === 'ready' && this.noStance.has(tk.k)) why = 'ready, no stance';
            if (this.claims.has(tk.k)) why += ' (claimed)';
            const block = tk.i >= 0 ? S.bare(this.t.wantOf(tk).name) : tk.kind;
            const k = `${tk.kind} ${block}: ${why.replace(/-?\d+/g, '#').replace(/ \(has .*$/, '').slice(0, 70)}`; byWhy[k] = (byWhy[k] || 0) + 1;
            if (cells.length < 400) cells.push({ k: tk.k, kind: tk.kind, block, why: why.slice(0, 160), fails: this.fails.get(tk.k) || 0, unblock: this.unblocks && this.unblocks.has(tk.k) ? this.unblocks.get(tk.k) : undefined });
        }
        for (const [k, why] of this.parked) if (!this.tasks.has(k)) { const kk = `parked: ${String(why).replace(/-?\d+/g, '#').slice(0, 70)}`; byWhy[kk] = (byWhy[kk] || 0) + 1; if (cells.length < 400) cells.push({ k, why: `parked: ${why}` }); }
        return { n: cells.length, byWhy: Object.fromEntries(Object.entries(byWhy).sort((x, y) => y[1] - x[1])), cells };
    }

    /**
     * Cells a station must not take: the bodies of the other bots, the cells of tasks other bots hold now (they are about to be filled), and in the late stage the cells that will hold
     * a block. A target cell that is not claimed yet may be stood in: a player stands on the floor it builds (forbidding every target cell of the window left the inside of a 48x48
     * floor out of reach for good, live 2026-11-22); a block whose cell a body occupies waits until it moves.
     */
    standBlocked(name) {
        const busy = new Set();
        for (const [n, b] of this.bots) if (n !== name && b.station) for (const c of b.station) busy.add(key(c.x, c.y, c.z));
        for (const [k, n] of this.claims) if (n !== name) busy.add(k);
        const t = this.t, stage = this.stage;
        return (x, y, z) => {
            if (busy.has(key(x, y, z))) return true;
            if (stage !== 'late' || !t.inside(x, y, z)) return false;
            return !t.isAir(t.idx(x, y, z));
        };
    }

    // ---- temporary blocks (temps.js: the ledger) ---------------------------------------------------------------------------------------------------------------------------

    /** A bot is about to put a temporary block at c (registered before the click): `how` pillar | bridge | scaffold | fill | seal | escape. */
    addTemp(c, how, by, item) { return this.ledger.intend(c, item || this.tempItem || 'unknown', how, by); }
    /** The block at c was taken away (by whoever): its entry ends, its untemp task too. */
    dropTemp(c) { const k = key(c.x, c.y, c.z); this.ledger.removed(c); const tk = this.tasks.get(k); if (tk && tk.kind === 'untemp') { this.tasks.delete(k); this.untemps.delete(tk); } }
    /** The placer died or left: every block of it is the crew's untemp task at once (owner list 5 Large 1, point 4). */
    orphanOf(name, why) { const l = this.ledger.orphan(name, why); if (l.length) { this.log(`${name} ${why}: its ${l.length} temporary blocks are the crew's to take away`); this._offerTemps(Date.now(), true); } return l.length; }
    /**
     * The run's time is over before the build is (a harness limit, an operator's stop): the crew does not leave its temporary blocks standing (owner list 5 Large 1: a clean site
     * at the end of every run). Every step is over now: the next survey keeps only the untemp tasks, and the job ends when they are done.
     */
    wrapUp() { if (this.wrapping) return; this.wrapping = true; if (this.pitPhase && !this.pitPhase.done && this.pitPhase.impl.wrapUp) this.pitPhase.impl.wrapUp();          // a pit still at work ends with its own wrap-up (its movement blocks)
        this.log(`wrapping up: ${this.ledger.size} temporary blocks to take away, nothing else`); this.stage = 'survey'; }
    /**
     * The site's terrain goes through the pit (owner list 5 Large 3: "pit has proven mining, yet removing terrain in the way of a build is a separate custom system: reuse the
     * dedicated mechanism"): after the first survey, the box's columns from the highest cell to clear down to the lowest are an open-pit job (src/work/jobs/pit.js, the same plan,
     * units, layer gate, water rules and final sweep as a pit of the work console), worked by the crew before anything is placed (drive.js clearByPit). Null when nothing is to
     * be dug.
     */
    planPit(bot = null) {
        if (this.pitPhase && !this.pitPhase.done) return this.pitPhase;
        // once per survey (its tasks): a pit that left cells (its sweep gave up on them) is followed by another one over what is left, PIT_ROUNDS at most
        if (this.pitFor === this.tasks) return null;
        this.pitFor = this.tasks;
        if ((this.pitRounds || 0) >= PIT_ROUNDS) return null;
        // a round that stalled (wrapped up by drive.js's watchdog) would stall again on the same cells: no more rounds
        // the site only, before the first block of the build stands (a pit digs every block of its columns, built ones too)
        // (either way no more rounds: the survey runs again so that what is left is parked, not dug by the builder)
        if ((this.pitPhase && this.pitPhase.stalled) || this.stats.placed > 0) {
            if ([...this.tasks.values()].some((tk) => tk.kind === 'clear' || tk.kind === 'fill' || tk.kind === 'seal')) this.stage = 'survey';
            this.pitRounds = PIT_ROUNDS; return null;
        }
        // the box: the columns of the cells to dig, not the whole site (b081z4, 1.21.1: rounds 2 and 3 for one and two cells were pits over all 48 x 48 columns, 720 and 576
        // units, a final sweep and an end pass over the site: 12 minutes each)
        let top = -Infinity, bottom = Infinity, n = 0, x0 = Infinity, x1 = -Infinity, z0 = Infinity, z1 = -Infinity;
        for (const tk of this.tasks.values()) {
            if (!(tk.kind === 'clear' || tk.kind === 'fill' || (tk.kind === 'place' && tk.wrong))) continue;
            if (!this.t.inside(tk.x, tk.y, tk.z)) continue;
            n++; if (tk.y > top) top = tk.y; if (tk.y < bottom) bottom = tk.y;
            if (tk.x < x0) x0 = tk.x; if (tk.x > x1) x1 = tk.x; if (tk.z < z0) z0 = tk.z; if (tk.z > z1) z1 = tk.z;
        }
        if (!n) return null;
        this.pitRounds = (this.pitRounds || 0) + 1;
        const box = { x0, x1, z0, z1, top, bottom };
        const pit = require('../work/jobs/pit'), { PIT_LEDGER } = require('../work/service/common');
        // a lane per bot, no more lanes than tiles of the box (a 1 x 1 box is one bot's)
        const lanes = Math.max(1, Math.min(this.bots.size || 1, Math.floor((x1 - x0 + 1) * (z1 - z0 + 1) / 25))), method = process.env.BUILD_PIT_METHOD === 'rows' ? 'rows' : 'sweep';          // sweep or rows only (the expert's model sees plants as air): sweep, dug with sight from a station per tile (on the same mine_b box, cmp4: sweep PASS, expert FAIL; b081b: expert stations 'could not stand' 18x)
        const impl = pit.createPitJob(box, PIT_LEDGER, { lanes, method, road: false, plants: true });          // plants: a cell of a build site holding grass, a flower, a snow layer is still to dig (075, 32b7b157)
        this.pitPhase = { box, impl, done: false, cells: n, at: Date.now(), method };
        this.log(`clearing by the pit (round ${this.pitRounds}): ${n} cells to dig in ${box.x0}..${box.x1} x ${box.z0}..${box.z1}, y ${bottom}..${top} (${impl.plan.regions.length} regions, method ${method})`);
        return this.pitPhase;
    }
    /** The pit is done (every unit, or the operator's time): the box is surveyed again and the build goes on with what is left. */
    pitDone(why) {
        const P = this.pitPhase; if (!P || P.done) return;
        P.done = true; this.stage = 'survey';
        const pr = P.impl.ledger.progress ? P.impl.ledger.progress() : {};
        this.log(`clearing by the pit done (${why}) after ${Math.round((Date.now() - P.at) / 1000)} s: ${JSON.stringify(pr).slice(0, 300)}`);
    }

    /**
     * Support cycles of the blueprint (Target.cycles: two hoppers facing each other, each the other's only click support): the cell `via` holds a temporary block first (a scaffold
     * task in that cell, the block of `cell` waits for it), the block of `cell` goes against it, the scaffold is taken out and `via` gets its own place task back (_scaffoldServed).
     * Only while `cell` is still to place and `via` is empty; at every survey (the tasks are new then).
     */
    _breakCycles(bot) {
        for (const { cell, via } of this.t.cycles()) {
            const A = this.t.cell(cell), B = this.t.cell(via), ka = key(A.x, A.y, A.z), kb = key(B.x, B.y, B.z), ta = this.tasks.get(ka), tb = this.tasks.get(kb);
            if (!ta || ta.kind !== 'place' || !tb || tb.kind !== 'place') continue;
            const h = bot ? seen(bot, B) : null;
            // the scaffold stands already (a survey while it serves): it stays, the cell's own task waits for the cycle's first block
            if (h && !S.AIR.has(h.name)) { if (this.ledger.has(B)) { this.tasks.delete(kb); (this.scaffoldFor || (this.scaffoldFor = new Map())).set(kb, ka); } continue; }
            const s = { k: kb, x: B.x, y: B.y, z: B.z, i: -1, kind: 'scaffold', for: ka, cycle: via };
            this.tasks.set(kb, s); (this.scaffoldFor || (this.scaffoldFor = new Map())).set(kb, ka); ta.waitFor = kb;
            this.stats.cycles = (this.stats.cycles || 0) + 1;
            this.log(`support cycle: ${S.bare(this.t.stateOf(cell).name)} at ${ka} goes against a temporary block in ${kb} (${S.bare(this.t.stateOf(via).name)}'s cell), then ${kb} gets its own block`);
        }
    }

    /** A scaffold's block stands (or it was parked): the scaffold has served. */
    _scaffoldServed(k, why) {
        for (const [sk, fk] of this.scaffoldFor || []) {
            if (fk !== k) continue;
            this.scaffoldFor.delete(sk);
            { const st = this.tasks.get(sk); if (st && st.kind === 'scaffold' && !this.claims.has(sk)) this.tasks.delete(sk); }          // not placed yet: nothing to place now
            // a cycle's scaffold stands in a build cell: that cell's own block is work again now (its place task digs the scaffold out first)
            { const [x, y, z] = sk.split(',').map(Number); if (this.t.inside(x, y, z) && !this.t.isAir(this.t.idx(x, y, z)) && !this.tasks.has(sk)) { const nt = { k: sk, i: this.t.idx(x, y, z), x, y, z, kind: 'place' }; this.tasks.set(sk, nt); const bk = `${Math.floor(x / 8)},${Math.floor(y / 8)},${Math.floor(z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(nt); this.log(`support cycle: ${sk} gets its own block now (${why})`); } }
            const [x, y, z] = sk.split(',').map(Number), e = this.ledger.get({ x, y, z });
            if (e && !e.released) { e.released = { at: Date.now(), why }; this.ledger.n.released++; }
        }
    }

    /**
     * Would the fluid behind seal e run into the finished box if e went? The first box cell beside e that is not a full block of the blueprint (air, a slab, a hopper ...), as 'x,y,z',
     * or null: a seal against full blocks only holds nothing the build needs and is taken away.
     */
    _floodsInto(e) {
        for (const [dx, dy, dz] of [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, -1, 0]]) {
            const x = e.x + dx, y = e.y + dy, z = e.z + dz;
            if (!this.t.inside(x, y, z)) continue;
            const w = this.t.stateOf(this.t.idx(x, y, z));
            if (!w || !FULL.test(S.bare(w.name))) return `${x},${y},${z}`;
        }
        return null;
    }

    /**
     * Is ledger entry e an untemp task now? Its step is over (or its placer gone) and nothing but its removal is left: not a fill (its cell's own clear or place task digs it, with the
     * fluid rule), not in a blueprint cell that is to hold a block (that cell's place task digs it out first), not kept by the named rule.
     */
    _offerable(e) {
        if (!this.ledger.due(e) || e.how === 'fill') return false;
        // (a piston head's or a moving block's cell is not one the crew places: the piston makes it, so a block of ours there is only ever ours to take: b081ae5's pit pillar
        // in front of a sticky piston at 40,77,31 was never offered and stood to the end, in the machine's way; nor a portal's cell, lit by fire, never placed: b081ag6, three
        // portals unlit for a pumpkin inside each frame, owner's visual check 2026-11-30)
        if (this.t.inside(e.x, e.y, e.z) && !this.t.isAir(this.t.idx(e.x, e.y, e.z)) && !/^(piston_head|moving_piston|nether_portal|end_portal|end_gateway)$/.test(S.bare(this.t.at(e.x, e.y, e.z).name))) return false;
        return true;
    }

    /**
     * Every temporary block whose step is over and that its placer did not take away is an untemp task at once, in any stage. No block is kept because someone might use it again,
     * because a bot is near, or because placing is left around it (owner list 5 Large 1: those rules kept 500-1 700 blocks per crew queued at the end of hc1).
     */
    _offerTemps(now, force = false) {
        if (!force && now - (this._offerAt || 0) < 1000) return;
        this._offerAt = now;
        for (const e of this.ledger.list()) {
            if (this.tasks.has(e.k) || this.parked.has(e.k) || !this._offerable(e)) continue;
            const tk = { k: e.k, kind: 'untemp', i: -1, x: e.x, y: e.y, z: e.z };
            this.tasks.set(e.k, tk); this.untemps.add(tk);
        }
    }

    /**
     * A bot broke the block in cell c (any of its digs: an escape, an unwedge, a way out through the build). When that block was the blueprint's own for the cell, the cell is a place
     * task again at once (b081ae5: nine slabs, trapdoors and a smooth stone dug by unwedge and the way-out mover stayed air to the end: no survey came to put them back).
     */
    reopen(c, name) {
        if (!this.t.inside(c.x, c.y, c.z)) return false;
        const i = this.t.idx(c.x, c.y, c.z); if (this.t.isAir(i)) return false;
        const k = key(c.x, c.y, c.z); if (this.tasks.has(k) || S.bare(this.t.stateOf(i).name) !== S.bare(name)) return false;
        this.parked.delete(k);
        const tk = { k, i, x: c.x, y: c.y, z: c.z, kind: 'place' }; this.tasks.set(k, tk);
        const bk = `${Math.floor(c.x / 8)},${Math.floor(c.y / 8)},${Math.floor(c.z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(tk);
        this._lowered(tk); this.stats.reopened = (this.stats.reopened || 0) + 1;
        this.log(`a built ${S.bare(name)} at ${k} was dug: a place task again`);
        return true;
    }

    /** Park the place tasks that need items the supply is out of (tried again next round). */
    parkItems(items) {
        const set = new Set(items); let n = 0;
        for (const tk of [...this.tasks.values()]) if (tk.kind === 'place' && set.has(this._itemOf(tk)) && !this.claims.has(tk.k)) { this.parked.set(tk.k, `missing_item ${this._itemOf(tk)}`); this.tasks.delete(tk.k); n++; }
        if (n) { this.log(`parked ${n} cells: the supply is out of ${items.join(', ')}`); this._frontier(); }
    }

    /** What the cells of `name`'s sector need over the next eight layers ({item: count}): a supply trip takes it at once (one trip per item made trips a third of all bot
     *  time, live 2026-11-23 gg1 w3). Computed at most every 30 s per bot. */
    sectorNeeds(name) {
        const c = this._sn || (this._sn = new Map()), hit = c.get(name), now = Date.now();
        if (hit && now - hit.at < 30000) return hit.need;
        // the whole area, every layer: a bot carries everything its area needs and makes one trip, not one per few layers (owner 2026-11-23 list 4 problem 4)
        const sec = this.sectorOf(name), need = {};
        for (const tk of this.tasks.values()) {
            if (tk.kind !== 'place' || tk.x < sec.x0 || tk.x > sec.x1 || tk.z < sec.z0 || tk.z > sec.z1) continue;
            this._addNeeds(need, tk);
        }
        c.set(name, { at: now, need });
        return need;
    }

    /** What the planner said about stance f for bot `name` (true/cost, false) in the last minute, or undefined. */
    reachKnown(name, f) { const m = this.known && this.known.get(name); if (!m) return undefined; const r = m.get(key(f.x, f.y, f.z)); if (!r || r.until < Date.now()) return undefined; return r.cost === null ? false : r.cost; }
    setReach(name, f, cost) { const m = this.known || (this.known = new Map()); let s = m.get(name); if (!s) m.set(name, (s = new Map())); if (s.size > 4000) s.clear(); s.set(key(f.x, f.y, f.z), { cost, until: Date.now() + 60000 }); }

    /** A stance `name` found no way to: not offered to it again for three minutes. */
    avoid(name, f) { const m = this.bad || (this.bad = new Map()); let s = m.get(name); if (!s) m.set(name, (s = new Map())); s.set(key(f.x, f.y, f.z), Date.now() + 180000); }
    avoided(name, f) { const s = this.bad && this.bad.get(name); if (!s) return false; const k = key(f.x, f.y, f.z), t = s.get(k); if (!t) return false; if (t < Date.now()) { s.delete(k); return false; } return true; }

    // ---- sectors -----------------------------------------------------------------------------------------------------------------------------------------------------------

    /**
     * The bot's sector: the box's ground plan cut into one piece per crew member (columns x rows, pieces as square as the box allows), given once in the order the bots first claim
     * (a bot keeps its piece; a piece whose bot is gone is helped like any other). Eight bots seeded by the lowest or highest cell anywhere crowded one corner of the box, several on
     * the same cell, and their stances moved a few cells at each claim (owner 2026-11-23, problems 3 and 9).
     */
    sectorOf(name) {
        const n = Math.max(this.bots.size, this.sector.size + (this.sector.has(name) ? 0 : 1), 1);
        if (!this._parts || this._parts.length < n) this._planSectors(n);
        if (!this.sector.has(name)) { const used = new Set(this.sector.values()); this.sector.set(name, [...this._parts.keys()].find((i) => !used.has(i)) ?? this.sector.size % this._parts.length); }
        return this._parts[this.sector.get(name)];
    }

    /** The area of column (x, z): its index in _parts, or -1 outside the box. */
    sectorAt(x, z) {
        const b = this.t.box, T = this._tileSec;
        if (!T) return -1;
        const tx = Math.floor((x - b.x) / TILE), tz = Math.floor((z - b.z) / TILE);
        return tx < 0 || tz < 0 || tx >= T.nx || tz >= T.nz ? -1 : T.at[tx + tz * T.nx];
    }

    /**
     * The areas: the box's ground plan cut in two again and again (k-d) into n pieces of about equal WORK (blocks to place count 1, blocks to clear a quarter), each cut on a line
     * where the work is sparse: a cut is scored by how far it is from an even share and by how much work lies on both sides of it in the same rows (a unit cut in half). Equal
     * pieces of ground cut the small 3x3 units of the Overworld farm apart and gave one bot all the work and another none (owner 2026-11-23 list 4 problem 4).
     */
    _planSectors(n) {
        const b = this.t.box, nx = Math.ceil(b.sx / TILE), nz = Math.ceil(b.sz / TILE), w = new Float64Array(nx * nz);
        for (const tk of this.tasks.values()) { if (!this.t.inside(tk.x, tk.y, tk.z)) continue; w[Math.floor((tk.x - b.x) / TILE) + Math.floor((tk.z - b.z) / TILE) * nx] += tk.kind === 'place' || tk.kind === 'fix' ? 1 : tk.kind === 'clear' ? 0.25 : 0; }
        const uniform = !w.some((v) => v > 0); if (uniform) w.fill(1);
        const parts = [], at = new Int16Array(nx * nz).fill(-1);
        const sum = (x0, x1, z0, z1) => { let t = 0; for (let z = z0; z <= z1; z++) for (let x = x0; x <= x1; x++) t += w[x + z * nx]; return t; };
        const cut = (x0, x1, z0, z1, k) => {
            if (k <= 1 || (x0 === x1 && z0 === z1)) { for (let z = z0; z <= z1; z++) for (let x = x0; x <= x1; x++) at[x + z * nx] = parts.length; parts.push({ x0: b.x + x0 * TILE, x1: Math.min(b.x + b.sx - 1, b.x + (x1 + 1) * TILE - 1), z0: b.z + z0 * TILE, z1: Math.min(b.z + b.sz - 1, b.z + (z1 + 1) * TILE - 1), work: sum(x0, x1, z0, z1) }); return; }
            const kl = Math.floor(k / 2), total = sum(x0, x1, z0, z1) || 1, frac = kl / k;
            let best = null;
            for (const ax of (x1 - x0 >= z1 - z0 ? ['x', 'z'] : ['z', 'x'])) {
                const lo = ax === 'x' ? x0 : z0, hi = ax === 'x' ? x1 : z1;
                if (hi === lo) continue;
                const line = (i) => (ax === 'x' ? sum(i, i, z0, z1) : sum(x0, x1, i, i));
                let left = 0;
                for (let i = lo; i < hi; i++) {
                    left += line(i);
                    let across = 0;
                    if (ax === 'x') for (let z = z0; z <= z1; z++) across += Math.min(w[i + z * nx], w[i + 1 + z * nx]); else for (let x = x0; x <= x1; x++) across += Math.min(w[x + i * nx], w[x + (i + 1) * nx]);
                    const score = Math.abs(left / total - frac) * 4 + across / total;
                    if (!best || score < best.score) best = { ax, i, score };
                }
                if (best) break;          // the longer side when it can be cut at all
            }
            if (!best) { for (let z = z0; z <= z1; z++) for (let x = x0; x <= x1; x++) at[x + z * nx] = parts.length; parts.push({ x0: b.x + x0 * TILE, x1: b.x + b.sx - 1, z0: b.z + z0 * TILE, z1: b.z + b.sz - 1, work: total }); return; }
            if (best.ax === 'x') { cut(x0, best.i, z0, z1, kl); cut(best.i + 1, x1, z0, z1, k - kl); } else { cut(x0, x1, z0, best.i, kl); cut(x0, x1, best.i + 1, z1, k - kl); }
        };
        cut(0, nx - 1, 0, nz - 1, n);
        this._parts = parts; parts.uniform = uniform; this._tileSec = { nx, nz, at };
        this.log(`areas for ${n} bots: ${parts.map((p) => `${p.x0}..${p.x1}/${p.z0}..${p.z1} (${Math.round(p.work)})`).join(', ')}`);
    }

    // ---- claims --------------------------------------------------------------------------------------------------------------------------------------------------------------

    /**
     * A station and the tasks `bot` can do from it: { station: {x,y,z} (feet cell; the mover gets there, on a pillar when nothing is under it), tasks: [{...tk, way}] }, or
     * { need: {item: n} } when the ready work near the bot needs items it does not carry, or null (nothing ready). `has(item)`: the count the bot carries.
     * The seed is the lowest (placing) / highest (clearing) ready task near the bot and away from the others; the station is one from which a survival player's click (place.js)
     * or dig reaches the seed, the one that reaches the most other ready tasks wins.
     */
    claim(bot, name, now = Date.now(), has = () => Infinity, skip = () => false) {
        const me = feet(bot), others = [...this.bots.entries()].filter(([n, b]) => n !== name && b.station).map(([, b]) => b.station[0]);
        const ready = [], G = 8; let scanned = 0;
        this._offerTemps(now);
        const sec = this.sectorOf(name), inSec = (tk) => tk.x >= sec.x0 && tk.x <= sec.x1 && tk.z >= sec.z0 && tk.z <= sec.z1;
        // bots at work per area (by their stances): an area with PER_SECTOR of them takes no more helpers (owner 2026-11-23 list 4 problem 7)
        // (only bots that hold a claim now: a station is kept after its work ends, and in b081y4's tail two such stale stations closed the sector all 332 ready cells lay in,
        // 'nothing ready' for 25 minutes while 1 000 claims a minute came back empty)
        const busy = this._busySectors(name);
        const full = (tk) => { if (inSec(tk)) return false; const si = this.sectorAt(tk.x, tk.z); return si >= 0 && (busy.get(si) || 0) >= PER_SECTOR; };
        // the bot's own sector first, nearest first within it; the rest of the box after it (helping where a sector is done or its bot is gone)
        const keys = [...this.buckets.keys()].map((k) => { const [x, y, z] = k.split(',').map(Number), mine = x * G + G - 1 >= sec.x0 && x * G <= sec.x1 && z * G + G - 1 >= sec.z0 && z * G <= sec.z1; return { k, d: Math.hypot(x * G + G / 2 - me.x, (y * G + G / 2 - me.y) * 1.5, z * G + G / 2 - me.z) + (mine ? 0 : 1000) }; }).sort((a, b) => a.d - b.d);
        // temporary blocks to take away near the bot, in any stage
        for (const tk of [...this.untemps]) {
            if (this.tasks.get(tk.k) !== tk) { this.untemps.delete(tk); continue; }
            if (this.claims.has(tk.k) || Math.hypot(tk.x - me.x, tk.y - me.y, tk.z - me.z) > (this.wrapping || (this.ledger.get(tk) || {}).by === name ? 200 : 24)) continue;
            if (this._already(tk, bot)) { this.tasks.delete(tk.k); this.untemps.delete(tk); this.ledger.check(tk, 'air'); continue; }
            if (this.ready(tk, bot, now)) ready.push(tk);
        }
        // the portals whose frames stand, in the place stage (below the window, so the bucket scan below would skip them)
        if (this.stage === 'place' && !this.wrapping) {
            if (!this._ign || this._ign.b !== this.buckets) this._ign = { b: this.buckets, l: [...this.tasks.values()].filter((tk) => tk.kind === 'ignite') };
            for (const tk of this._ign.l) if (this.tasks.get(tk.k) === tk && !this.claims.has(tk.k) && this.ready(tk, bot, now)) ready.push(tk);
        }
        const lo = this.stage === 'place' ? this.frontier : -Infinity, hi = this.stage === 'place' ? this.frontierMax + this.win() : Infinity;
        const tScan = Date.now();
        for (const { k } of keys) {
            if (this.wrapping) break;                  // wrapping up: the temporary blocks only
            // the scan is synchronous: at most 60 ms of it per claim (eight bots claiming over 17 000 tasks blocked every bot's keep-alive for seconds, live 2026-11-23 fx3 profile)
            if (Date.now() - tScan > 60) break;
            const [, by] = k.split(',').map(Number);
            if (by * G > hi || by * G + G - 1 < lo) continue;
            // done tasks leave their bucket here (kept, 23 000 cleared cells filled the scan budget and a claim saw 5 ready tasks out of thousands, live 2026-11-22 sD2)
            const live = this.buckets.get(k).filter((tk) => this.tasks.get(tk.k) === tk);
            if (live.length) this.buckets.set(k, live); else { this.buckets.delete(k); continue; }
            for (const tk of live) {
                if (this.claims.has(tk.k) || tk.kind === 'untemp' || full(tk)) continue;
                scanned++;
                // the cheap reasons first (map lookups only): most of a box to clear lies under cells still to clear, most of a box to build above the window; the costly
                // checks (the world's blocks) only for the rest (6 000 costly checks per claim saw 5 ready tasks out of 28 000, the ready top layer out of reach, live 2026-11-22 sM2)
                // (a covered cell is looked at again after 2 s: 14 000 of them checked on every claim used up the scan's 60 ms before it reached the ready ones, live 2026-11-23 fz4 w2)
                // (in every stage: in the prepare stage the scan read the world for 7 500 blocks above the window and ran out of time before the ready ones, live 2026-11-23 fz6 w2)
                if ((tk.kind === 'place' || tk.kind === 'fix') && !this.relaxed && tk.y > this.topAt(tk.x, tk.z)) continue;
                // already as it should be (dug on someone's way, leaves that decayed, a block another bot put there): done, not offered (a clear task on air found no stance and was parked, live 2026-11-22)
                if (tk.after) { const h = seen(bot, tk); if (h && S.AIR.has(h.name)) { tk.kind = tk.after; delete tk.after; } }
                if (this._already(tk, bot)) { this.tasks.delete(tk.k); this._lowered(tk); continue; }
                // a wrong block where one is to be placed (rubble left, a block pushed or dropped there): dug out first, then placed (nobody removed it and the cell was parked, live 2026-11-22 sW w2)
                if (tk.kind === 'place') { const h = seen(bot, tk); if (h && !S.AIR.has(h.name) && !SV.FLUID(h)) { tk.kind = 'clear'; tk.after = 'place'; } }          // grass, snow too: the ray of a click stops in them (parked smooth stone on short grass, live 2026-11-22 sN2 w3)
                if (this.ready(tk, bot, now)) ready.push(tk);
            }
            if (ready.length >= 300 || scanned >= 60000) break;
        }
        if (ready.length < this.bots.size && !this.relaxed && (this.winBoost || 0) < now) this.winBoost = now + 20000;
        if (!ready.length && this._revive(now)) return null;
        if (!ready.length) {
            this.nothingWhy = `nothing ready in stage ${this.stage} (${this.tasks.size} tasks, ${this.claims.size} claimed by others, frontier ${Number.isFinite(this.frontier) ? this.frontier : '-'}, parked ${this.parked.size})`;
            this._stall(bot, now);
            return null;
        }
        // what the bot can do with what it carries; the rest says what to fetch
        const item = (tk) => this._itemOf(tk);
        // never the block a bot stands on (in the Nether a bot fell into the lava when another cleared its floor, live 2026-11-21)
        const floors = new Set([...this.bots.values()].map((b) => b.pos && key(b.pos.x, b.pos.y - 1, b.pos.z)).concat([...this.bots.values()].filter((b) => b.station).map((b) => key(b.station[0].x, b.station[0].y - 1, b.station[0].z))));
        floors.add(key(me.x, me.y - 1, me.z));
        const doable = ready.filter((tk) => { if ((tk.kind === 'clear' || tk.kind === 'untemp') && floors.has(tk.k)) return false; if (tk.digBy && !tk.digBy.has(name)) return false; return tk.kind === 'clear' || tk.kind === 'fix' || tk.kind === 'untemp' || this._carries(tk, has); });
        // most of the ready placing needs items this bot does not carry and it can do little else: it fetches them (a crew took temporary blocks away while 187 of 234 ready
        // cells waited for items nobody went for, ha26 w4)
        { const dp = doable.filter((tk) => tk.kind === 'place').length, wait = ready.filter((tk) => tk.kind === 'place' && !doable.includes(tk));
          if (wait.length >= 30 && dp < 10) { const need = {}; for (const tk of wait.slice(0, 200)) this._addNeeds(need, tk, skip); if (Object.keys(need).length) return { need }; } }
        // only temporary blocks to take away, while blocks wait for items this bot does not carry: it fetches the items first (with an untemp always doable, no bot went for
        // materials and the crew took 110 temporary blocks a minute away while it placed 25, live 2026-11-23 gf1 w3)
        if (doable.length && doable.every((tk) => tk.kind === 'untemp')) {
            const need = {}; for (const tk of ready.slice(0, 200)) { if (tk.kind !== 'place' || doable.includes(tk)) continue; this._addNeeds(need, tk, skip); }
            if (Object.keys(need).length) return { need };
        }
        if (!doable.length) {
            // the work left is under bots' feet: the one standing on it steps off (idle bots stood on the last cells to clear for half an hour, live 2026-11-22 sI w2)
            if (ready.some((tk) => (tk.kind === 'clear' || tk.kind === 'untemp') && tk.k === key(me.x, me.y - 1, me.z))) return { moveOff: true };
            // only cells under bots' feet are ready (temporary blocks they stand on): as good as nothing ready, so the stall rule still applies
            if (ready.every((tk) => tk.kind === 'clear' || tk.kind === 'untemp')) { this.nothingWhy = `only cells under bots' feet are ready (${ready.length})`; this._stall(bot, now); return null; }
            // items the chest is out of (`skip`) are not asked for: other bots carry them and place those cells
            const need = {}; for (const tk of ready.slice(0, 200)) { if (tk.kind === 'fix' || tk.kind === 'clear') continue; this._addNeeds(need, tk, skip); }
            if (!Object.keys(need).length) { this.nothingWhy = `the ready work needs items other bots carry (${[...new Set(ready.slice(0, 50).map(item).filter(Boolean))].slice(0, 4).join(', ')})`; return null; }
            return { need };
        }
        const down = this.stage === 'prepare';
        const crowd = (tk) => others.reduce((s, o) => s + (Math.hypot(o.x - tk.x, o.z - tk.z, (o.y - tk.y) / 2) < 6 ? 1 : 0), 0);
        // own sector first (400 outweighs any height or distance), then the layer (top-down clearing, bottom-up placing), then nearness: a bot works on where it is; a second bot
        // within six cells costs as much as ten layers; temporary blocks near the bot go first (they are in someone's way)
        const seedScore = (tk) => {
            const d = Math.hypot(tk.x - me.x, tk.y - me.y, tk.z - me.z);
            // a temporary block whose step is over ranks as a placing at the same distance; the bot's own (its placer could not take it from the stance) first (owner list 5
            // Large 1: it goes before the bot starts unrelated work); with no block kept by a "still needed" rule there are few of them (hc1: 500-1 700 queued per crew)
            if (tk.kind === 'untemp') { const e = this.ledger.get(tk), dv0 = Math.hypot(tk.x - me.x, (tk.y - me.y) * 2, tk.z - me.z); return 2000 + tk.y + dv0 * 2 + crowd(tk) * 30 - (e && e.by === name ? 300 : 0); }
            // a cell that found no stance a moment ago goes after every other one (the same twelve stance-less cells were the only seeds tried, 38 empty claims a minute with
            // 290 doable cells, live 2026-11-23 ha7 w3)
            // placing: the nearest cell first, a climb counting double, the layer only a little (the local window keeps the order): at three points a layer against 0.6 a cell,
            // a bot on a floor 20 up went five layers down elsewhere for its next stance and climbed back; walking was 65 % of bot time and claims placed two blocks (ha24)
            const dv = Math.hypot(tk.x - me.x, (tk.y - me.y) * 2, tk.z - me.z);
            return (tk.kind === 'place' || tk.kind === 'fix' ? 2000 + tk.y + dv * 2 - d * 0.6 : (down ? -tk.y : tk.y) * 2) + d * 0.6 + crowd(tk) * 30 + (inSec(tk) ? 0 : 400) + (tk.kind === 'seal' || tk.kind === 'fill' ? -1000 : 0) + (this.noStance.has(tk.k) ? 5000 : 0);
        };
        doable.sort((a, b) => seedScore(a) - seedScore(b));
        // its own temporary blocks that its step could not take away (out of reach or sight from the stance) come before any other work (owner list 5 Large 1: "before it starts
        // unrelated work"; left to the crew's ranking they stood for minutes and the bot held 6-18 at once, tb3 w4)
        { const own = doable.filter((tk) => tk.kind === 'untemp' && (this.ledger.get(tk) || {}).by === name); if (own.length) doable.splice(0, doable.length, ...own, ...doable.filter((tk) => !own.includes(tk))); }
        // the block its scaffold was put there for comes first too (scaffold and block are one step: a scaffold left for a later claim, or another bot, stood for minutes)
        { const sk = this.scafNext && this.scafNext.get(name), t = sk ? doable.find((tk) => tk.k === sk) : null; if (t) { doable.splice(doable.indexOf(t), 1); doable.unshift(t); } else if (sk && !this.tasks.has(sk)) this.scafNext.delete(name); }
        // the stance cells are judged with the bot's own mover rules (what it may dig, blocks about to go, cells no temporary block may take): judged with rules of its own,
        // the claim sent a bot 30 000 cells of search to a cell three above it that the mover may not dig (live 2026-11-24 ha18 w2)
        const MR = this.moverRules && this.moverRules.get(name), view = new View(bot, MR || { canDig: () => false }), blocked = this.standBlocked(name);
        // the cells this bot can reach, when a search from where it stands found them all (move.js plan region): only stances among them
        const R = this.reachOf && this.reachOf.get(name), inReach = R && R.from === key(me.x, me.y, me.z) ? (f) => R.cells.has(key(f.x, f.y, f.z)) : null;
        // the mover's own flood from where the bot stands (drive.js, Mover.flood): a stance in it is reachable at its cost; one outside a complete flood is not reachable at all;
        // one outside an incomplete flood is unknown and ranks below the known ones (the claim's own picture of pillars and bridges sent bots to cells the planner never found)
        const FL = this.floods && this.floods.get(name), fl = FL && FL.from === key(me.x, me.y, me.z) && now - FL.at < 40000 ? FL : null;
        // a spatial index of the doable tasks: a stance is first ranked by how many it has within reach (cheap); the click search (place.ways: rays and the vanilla model) runs only for
        // the best few (live 2026-11-21 sv5: the search for every stance and task blocked the process 4.5 s per claim)
        const grid = new Map(), g = (v) => Math.floor(v / 4);
        for (const tk of doable) { const kk = `${g(tk.x)},${g(tk.y)},${g(tk.z)}`; (grid.get(kk) || grid.set(kk, []).get(kk)).push(tk); }
        const near = (eye) => { const out = []; for (let gx = g(eye.x - 5); gx <= g(eye.x + 5); gx++) for (let gy = g(eye.y - 5); gy <= g(eye.y + 5); gy++) for (let gz = g(eye.z - 5); gz <= g(eye.z + 5); gz++) { const l = grid.get(`${gx},${gy},${gz}`); if (l) for (const tk of l) if (boxDist(eye, tk) <= this.o.reach) out.push(tk); } return out; };
        // seeds until one has a stance, within a quarter second (three seeds and five stances each left bots idle with hundreds of ready tasks: the best-ranked stances were inside
        // rock, where the line of sight is blocked, live 2026-11-22 sV)
        const t0 = Date.now(); let outOfReach = 0, probe = null;
        const own0 = this.ledger.get({ x: me.x, y: me.y - 1, z: me.z }), onOwnCol = !!own0 && own0.by === name && own0.how === 'pillar';
        // bridges that turn: per level L, the distance (bridge cells) from anything a bot can stand on at that level to each free cell at L, over free cells with room for the
        // body above (one breadth-first search per level and claim, 40 around the first stance asked); a stance in the air at L + 1 is supported when it is reached
        const bms = new Map();
        const bridgeMap = (L, f) => {
            let m = bms.get(L);
            if (!m) {
                m = new Map(); bms.set(L, m); const q = [], R = 40, cx = f.x, cz = f.z;
                for (let dx = -R; dx <= R; dx++) for (let dz = -R; dz <= R; dz++) { const x = cx + dx, z = cz + dz; if (view.stands(x, L, z) && view.fits(x, L + 1, z)) { m.set(`${x},${z}`, 0); q.push([x, z]); } }
                for (let i = 0; i < q.length && i < 20000; i++) {
                    const [x, z] = q[i], d = m.get(`${x},${z}`);
                    if (d >= 40) continue;
                    for (const [ax, az] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) { const X = x + ax, Z = z + az, k = `${X},${Z}`; if (m.has(k) || Math.abs(X - cx) > R || Math.abs(Z - cz) > R) continue; if (!view.placeable(X, L, Z) || !view.fits(X, L + 1, Z)) continue; m.set(k, d + 1); q.push([X, Z]); }
                }
            }
            const d = m.get(`${f.x},${f.z}`);
            return d ? d : null;
        };
        for (const seed of doable.slice(0, 12)) {
            if (Date.now() - t0 > 250) break;
            let best = null;
            const cands = [], rej = { blocked: 0, lava: 0, solid: 0, unsupported: 0, far: 0, way: 0, nothingToClick: 0 };
            // a block to place with nothing beside it (a part of the build in the air): it is clicked onto the top of the pillar the bot stands on, so only stances whose pillar
            // top touches the cell can do it (ranked by pillar height, they never made the first twelve: 4 495 cells parked, live 2026-11-22 sB2 w2)
            const AIRY = (h) => !h || S.AIR.has(h.name) || h.name === 'water' || h.name === 'lava';
            const lonely = (seed.kind === 'place' || seed.kind === 'scaffold') && [[0, 1, 0], [0, -1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]].every(([dx, dy, dz]) => AIRY(seen(bot, { x: seed.x + dx, y: seed.y + dy, z: seed.z + dz })));
            // the top of a column of temporary blocks deeper than the landing takes back (move.js LEAN_DEPTH): from on top, dug down as the bot comes down, when its top is reached
            // on foot; dug from beside, its top went and the rest stood out of reach (released columns of 5-10 were 54-87 % of the seconds over two, bt075a w1-w3)
            if (seed.kind === 'untemp' && !this.ledger.has({ x: seed.x, y: seed.y + 1, z: seed.z })) {
                let d = 0; while (d < 64 && this.ledger.has({ x: seed.x, y: seed.y - 1 - d, z: seed.z })) d++;
                const f = { x: seed.x, y: seed.y + 1, z: seed.z }, fk = key(f.x, f.y, f.z), fc2 = fl ? fl.cost.get(fk) : undefined;
                if (d >= 4 && view.fits(f.x, f.y, f.z) && !blocked(f.x, f.y, f.z) && !(inReach && !inReach(f)) && fl && fc2 !== undefined && !((fl.placed && fl.placed.get(fk)) > 0)) best = { f, batch: [{ ...seed, way: true, descend: true }] };
            }
            for (const f of (best ? [] : stationsAround(seed, this.o.reach, down))) {
                if (cands.length >= 40 || Date.now() - t0 > 400) break;          // (1.7 s claims in a pocket blocked every bot's keep-alive, live 2026-11-23 ha2 w1)
                if (blocked(f.x, f.y, f.z) || blocked(f.x, f.y + 1, f.z) || bodyCovers(f, seed) || this.avoided(name, f)) { rej.blocked++; continue; }
                if (inReach && !inReach(f)) { rej.unreachable = (rej.unreachable || 0) + 1; outOfReach++; continue; }
                const fc = fl ? fl.cost.get(key(f.x, f.y, f.z)) : undefined;
                if (fl && fc === undefined && fl.complete) { rej.unreachable = (rej.unreachable || 0) + 1; outOfReach++; continue; }
                if (view.nearLava(f.x, f.y, f.z)) { rej.lava++; continue; }                 // the mover never goes there: offered, it cost a 4 s search each time
                // clearing: a stance may be inside rock that is to be cleared anyway (a box sunk in rock has no open cell near its top layer); the walk digs its way in
                const dug = !view.fits(f.x, f.y, f.z);
                // a stance dug into the ground: cells to clear anyway, or natural terrain outside the box (the edge cells of a box sunk in rock had no stance and everything
                // under them stayed unmined, owner 2026-11-23 list 3 problem 2); never a built cell; on a floor
                const diggableAt = (y) => { if (view.free(f.x, y, f.z)) return true; if (MR && !view.diggable(f.x, y, f.z)) return false; if ((this.tasks.get(key(f.x, y, f.z)) || {}).kind === 'clear') return true; if (this.t.inside(f.x, y, f.z)) return false; const q = view.raw(f.x, y, f.z); return !!q && TERRAIN.test(q.name); };
                if (dug && !([f.y, f.y + 1].every(diggableAt) && (view.stands(f.x, f.y - 1, f.z) || view.kind(f.x, f.y - 1, f.z) === 'solid'))) { rej.solid++; continue; }
                const wet = view.kind(f.x, f.y, f.z) === 'water';
                const standing = wet || dug || view.stands(f.x, f.y - 1, f.z);
                let h = 0;
                // a stance in the air needs temporary blocks: a bot with none is never sent to one (bots without blocks were sent 61 times in a row, live 2026-11-23 ha3 w2)
                // a column of the blueprint's own plain blocks under the stance is climbed by building it (no temporary block, nothing left behind: owner 2026-11-23 V11)
                let ownCol = false;
                if (!standing && this.ownBlock) { let j = 1; while (j <= 12 && view.free(f.x, f.y - j, f.z) && this.ownBlock(f.x, f.y - j, f.z)) j++; ownCol = j > 1 && view.stands(f.x, f.y - j, f.z); }
                if (!standing && !ownCol && !((this.tempsOf && this.tempsOf.get(name)) > 0)) { rej.unsupported++; continue; }
                // the planner's own answer for this cell (drive.js asks it for stances the model below calls unsupported): reachable by any mix of pillars and turning bridges
                const known = standing ? undefined : ownCol ? 1 : fc !== undefined ? fc : this.reachKnown(name, f);          // (in the flood: reachable too)
                if (known === false) { rej.unsupported++; continue; }
                if (known !== undefined) h = Math.min(20, Math.ceil(known / 3));
                else if (!standing) {
                    h = 1; while (h <= 65 && view.free(f.x, f.y - 1 - h, f.z) && !view.stands(f.x, f.y - 1 - h, f.z)) h++;
                    if (h > 64 || !view.stands(f.x, f.y - 1 - h, f.z)) {
                        // nothing to pillar from (a box over a cavern, over the Nether's lava sea): a bridge of temporary blocks from ground at the same height, at most 24 cells away
                        const br = this._bridgeFrom(view, f) || bridgeMap(f.y - 1, f);
                        if (!br) { rej.unsupported++; (probe || (probe = [])).push(f); continue; }
                        h = 4 + br;
                    } else {
                        // a pillar only through cells a block can go into (a stance over built wire or torches had a pillar the server refused: owner 2026-11-23 problem 1)
                        let okp = true; for (let j = 1; j <= h && okp; j++) if (!view.placeable(f.x, f.y - j, f.z)) okp = false;
                        if (!okp) { rej.unsupported++; (probe || (probe = [])).push(f); continue; }
                    }
                }
                // a temporary block is taken away only from where the bot can stand now: a new pillar to reach an old one made pillars without end (owner 2026-11-23)
                // (nor a standing cell the way to which places blocks: the same treadmill one step removed, owner list 5 Large 1)
                // (but the bot's own block, and any block once the run is wrapping up, from a stance that needs blocks too: since a route leaves no column of its own standing
                // out of reach (move.js leaveColumn) the pillar to such a stance is dug as the bot comes down, one step with the block it takes, so the count only goes down;
                // on foot only, 13-17 released blocks in the air were never tried in ten minutes of wrap-up, build_t-w121-smoke w1-w3, "c: released, not tried yet")
                const mayBuildUp = this.wrapping || this.endgame || (this.ledger.get(seed) || {}).by === name;          // (and once nothing but temporary blocks is left: b081ai1-3, 1.21.1, floating stacks of another bot or the pit parked 'not tried yet' and left at the build's end)
                if (seed.kind === 'untemp' && !mayBuildUp && (!standing || (fl && (fl.placed && fl.placed.get(key(f.x, f.y, f.z))) > 0))) { rej.unsupported++; continue; }
                if (lonely && (standing || dug || wet || Math.abs(f.x - seed.x) + Math.abs(f.y - 1 - seed.y) + Math.abs(f.z - seed.z) !== 1)) { rej.nothingToClick++; continue; }
                const eye = eyeOf({ x: f.x + 0.5, y: f.y, z: f.z + 0.5 });
                if (boxDist(eye, seed) > this.o.reach) { rej.far++; continue; }
                const reach = near(eye).filter((tk) => !bodyCovers(f, tk));
                const guess = Math.hypot(f.x - me.x, f.y - me.y, f.z - me.z) * 0.08 + (standing || ownCol ? 0 : 10 + 3 * h) + (dug ? 20 : 0);
                // a stance on temporary blocks more than one high ranks below every stance on the ground, on the build, or on one block (owner 2026-11-23 V11)
                const tall = !standing && !ownCol && h > 1 ? 15 + 4 * h : 0;
                // on its own column now: a stance on that same column is its next step (the column serves on, dug down to that height if lower); any other stance means the column
                // is dug down first, so the work around the column is taken while the bot is on it, as a player does (owner list 5 Large 1: no column is kept for later)
                const sameCol = onOwnCol && f.x === me.x && f.z === me.z ? 8 : 0;
                cands.push({ f, standing, dug, reach, score: reach.length - tall + sameCol - (fc !== undefined ? fc * 0.1 : guess + (fl ? 10 : 0)) });
            }
            cands.sort((a, b) => b.score - a.score);
            for (const c of cands.slice(0, 12)) {
                const world = this._world(bot, c.standing ? null : c.f, c.dug ? c.f : null);
                const way = this._way(world, seed, c.f);
                if (!way) { rej.way++; continue; }
                const batch = [{ ...seed, way }];
                for (const tk of c.reach) { if (tk === seed || batch.length >= BATCH) continue; const w = this._way(world, tk, c.f); if (w) batch.push({ ...tk, way: w }); }
                if (seed.kind === 'place') this._widen(bot, world, c.f, batch, has, now);
                best = { f: c.f, batch, reach: c.reach.length, noWay: c.reach.length + 1 - batch.length };
                break;
            }
            // a temporary block at the top of a column with no stance beside it: the bot climbs onto it and digs the column down under itself (1 080 of them waited at the
            // end of the best run, most with every stance unsupported, ha26 w4)
            // only when the top is reached on foot: a top reached by a new pillar beside it left that pillar for the next bot, which climbed a third to dig it (in the tail of
            // hc1 the crews placed 1 200-3 700 new temporary blocks an hour while they took as many away and placed 0-530 blueprint blocks: owner list 5 Large 1)
            if (!best && seed.kind === 'untemp' && view.fits(seed.x, seed.y + 1, seed.z) && !blocked(seed.x, seed.y + 1, seed.z) && !(inReach && !inReach({ x: seed.x, y: seed.y + 1, z: seed.z }))) {
                const f = { x: seed.x, y: seed.y + 1, z: seed.z }, fk = key(f.x, f.y, f.z), fc2 = fl ? fl.cost.get(fk) : undefined;
                if (fl && fc2 !== undefined && !((fl.placed && fl.placed.get(fk)) > 0)) { best = { f, batch: [{ ...seed, way: true, descend: true }] }; }
            }
            if (!best) {
                // stances the model calls unsupported: the nearest three are given to the planner (drive.js) before the cell is counted against
                // (at most six questions a minute per bot: a Nether crew asked 1 017 of them and never worked, live 2026-11-23 ha9 w2)
                const pb = this.probeLog || (this.probeLog = new Map()), pl = (pb.get(name) || []).filter((t) => now - t < 60000); pb.set(name, pl);
                if (probe && probe.length && pl.length < 6) { const q = this.probes || (this.probes = new Map()); const l = q.get(name) || []; for (const f of probe.slice(0, 3)) if (l.length < 3 && this.reachKnown(name, f) === undefined) { l.push(f); pl.push(now); } q.set(name, l); probe = null; if (l.length) continue; }
                // out of this bot's reach only (it is in a pocket): nothing against the cell, another bot may reach it (one bot's pocket parked 570 cells for the crew, live
                // 2026-11-23 gb4 w6)
                if (rej.unreachable && !cands.length) continue;
                this.cool.set(seed.k, now + 6000);
                // a block in the air whose own orientation no pillar edge gives (a chest faces the player): a scaffold block beside it first, in a cell that stays empty in the
                // end, below it if that can be; the block then goes against the scaffold from any side (Nether chests over the lava sea were parked, live 2026-11-22 sG2 w6)
                if (lonely && seed.kind === 'place' && this._scaffoldFor(seed)) { this.noStance.delete(seed.k); continue; }
                // a task no stance reaches is parked after a few looks (it waits for the next round, when the build has changed what can be reached): a handful of hidden cells
                // held the whole build in the prepare stage (live 2026-11-22 sv8)
                // a fluid task is never parked (the cells next to it wait on it for good): it cools and is looked at again
                if (seed.kind === 'fill' || seed.kind === 'seal') { this.cool.set(seed.k, now + 30000); continue; }
                const ns = this.noStance.get(seed.k) || now; this.noStance.set(seed.k, ns);
                // closed in by the build itself (a block placed first took every click): the built neighbour whose removal opens a click is dug out and put back after it
                if (now - ns > 20000 && this._unblock(bot, name, seed, cands)) continue;
                if (now - ns > 60000) { this._park(seed, `no stance (${cands.length} in range)`); this.tasks.delete(seed.k); this.log(`parked ${seed.kind} ${seed.k} (${seed.i >= 0 ? S.bare(this.t.wantOf(seed).name) : 'outside'}): no stance reaches it (${cands.length} stances in range; rejected ${JSON.stringify(rej)}; the cell holds ${(seen(bot, seed) || {}).name}; neighbours ${['up', 'down', 'north', 'south', 'west', 'east'].map((d, i) => { const o = [[0, 1, 0], [0, -1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]][i], h = seen(bot, { x: seed.x + o[0], y: seed.y + o[1], z: seed.z + o[2] }); return `${d}:${h ? S.bare(h.name) : '?'}`; }).join(' ')})`); this._frontier(); }
                continue;
            }
            this.lastClaimInfo = `scanned ${scanned}, ready ${ready.length}, doable ${doable.length}, seeds to here ${doable.indexOf(seed) + 1}, batch ${best.batch.length}, ${Date.now() - t0} ms in seeds`;
            if (seed.kind === 'place') { const q = this.pstat || (this.pstat = { n: 0, ready: 0, doable: 0, reach: 0, batch: 0 }); q.n++; q.ready += ready.length; q.doable += doable.length; q.batch += best.batch.length; q.reach += best.reach || 0; q.noWay = (q.noWay || 0) + Math.max(0, best.noWay || 0); }
            // never the stance's own floor (it is not dug from on top of it)
            const tasks = best.batch.filter((tk) => tk.descend || !((tk.kind === 'clear' || tk.kind === 'untemp') && tk.x === best.f.x && tk.z === best.f.z && tk.y === best.f.y - 1)).sort((a, b) => ((a.kind === 'clear') !== (b.kind === 'clear') ? (a.kind === 'clear' ? -1 : 1) : 0) || (a.kind === 'clear' ? b.y - a.y : a.y - b.y) || a.x - b.x || a.z - b.z);
            if (!tasks.length) { this.cool.set(seed.k, now + 3000); continue; }
            this.stallSince = 0;
            for (const tk of tasks) this.claims.set(tk.k, name);
            this.bots.set(name, { station: [best.f, { x: best.f.x, y: best.f.y + 1, z: best.f.z }], pos: me });
            return { station: best.f, tasks };
        }
        if (now - (this._frontierAt || 0) > 5000) { this._frontierAt = now; this._frontier(); }
        this._stall(bot, now);            // ready work that no stance reaches counts as nothing ready for the stall rule (a single unreachable cell kept a crew idle)
        // ready work there is, but only out of the bot's reach: it is in a pocket (drive.js takes it out)
        if (inReach && outOfReach) (this.pocketed || (this.pocketed = new Set())).add(name);
        // the flood was searched out and the work lies outside it: a pocket too (drive.js takes the bot out); a bot on a Nether bench pocket was offered 470 tasks it could not reach
        else if (fl && fl.complete && outOfReach) { (this.pocketed || (this.pocketed = new Set())).add(name); (this.reachOf || (this.reachOf = new Map())).set(name, { from: fl.from, cells: new Set(fl.cost.keys()) }); }
        this.lastClaimInfo = `no stance: scanned ${scanned}, ready ${ready.length}, doable ${doable.length}, ${Date.now() - t0} ms in seeds`;
        // what can be done with what it carries reaches nowhere, but ready work waits for items: fetch them (a crew stood idle with ready blocks and empty packs, live 2026-11-22)
        { const need = {}; for (const tk of ready) { if (doable.includes(tk)) continue; this._addNeeds(need, tk, skip); } if (Object.keys(need).length) return { need }; }
        if (now - (this.diagAt || 0) > 30000) {
            this.diagAt = now;
            // every task by the cheap reasons, the costly reason for the first 4000 of the rest
            const why = { claimed: 0, 'under a cell to clear': 0, 'above the window': 0 }; let n = 0;
            for (const tk of this.tasks.values()) {
                if (this.claims.has(tk.k)) { why.claimed++; continue; }
                if ((tk.kind === 'place' || tk.kind === 'fix') && this.stage === 'place' && tk.y > this.topAt(tk.x, tk.z)) { why['above the window']++; continue; }
                if (n++ > 4000) { why['not looked at'] = (why['not looked at'] || 0) + 1; continue; }
                const w = this.whyNot(tk, bot, now).replace(/ \d.*$/, '').replace(/waits for .*/, 'waits for a dependency').replace(/next to .*/, 'next to a fluid'); why[w] = (why[w] || 0) + 1;
            }
            { const low = [...this.tasks.values()].filter((t) => t.kind === 'place' && !this.parked.has(t.k)).sort((a, b2) => a.y - b2.y).slice(0, 5); this.log(`lowest cells left: ${low.map((t) => `${t.k} ${t.i >= 0 ? S.bare(this.t.wantOf(t).name) : ''} (${this.whyNot(t, bot, now).slice(0, 60)}${this.claims.has(t.k) ? ', claimed' : ''}${this.noStance.has(t.k) ? ', no stance' : ''}${this.fails.get(t.k) ? ', x' + this.fails.get(t.k) : ''})`).join(' | ')}`); }
            this.log(`claim by ${name}: ${ready.length} ready, ${doable.length} doable with what it carries, no stance for the first ${Math.min(12, doable.length)} (${doable.slice(0, 3).map((t) => `${t.kind} ${t.k}`).join(', ')}); the others: ${JSON.stringify(why)}; frontier ${this.frontier}`);
        }
        return null;
    }

    /** Nothing ready for anybody for STALL_MS while work is left: the ordering rules are relaxed until the next survey (a dependency that cannot be met). */
    _stall(bot, now) {
        // (at most one bot working: one bot's claim kept the stall rule off while seven stood idle)
        if (new Set(this.claims.values()).size <= 1 && this.tasks.size && !this.relaxed) {
            if (!this.stallSince) this.stallSince = now;
            else if (now - this.stallSince > STALL_MS) {
                this.relaxed = true;
                const why = {}; const ex = [];
                for (const tk of this.tasks.values()) { const w = this.whyNot(tk, bot, now); const k = w.replace(/ \d.*$/, '').replace(/waits for .*/, 'waits'); why[k] = (why[k] || 0) + 1; if (ex.length < 6 && /waits/.test(w)) ex.push(`${tk.k} ${tk.i >= 0 ? S.bare(this.t.wantOf(tk).name) : tk.kind} ${w}`); }
                this.log(`stall in ${this.stage} (${this.tasks.size} tasks, none ready for ${Math.round((now - this.stallSince) / 1000)} s): order rules relaxed until the next survey; why ${JSON.stringify(why)}; e.g. ${ex.join(' | ')}`);
            }
        }
    }

    /**
     * Placing from one stance as a player does it: every block in reach whose supports stand or are in the claim before it (bottom-up), not only the ones that were ready when the
     * claim began. One block per stance was the rule in layers of thin parts (owner 2026-11-23). The claim's own blocks count as standing for the click search when they are full cubes.
     */
    _widen(bot, world, f, batch, has, now) {
        const inB = new Set(batch.map((t) => t.k)), eye = eyeOf({ x: f.x + 0.5, y: f.y, z: f.z + 0.5 }), cand = [];
        const cube = (tk) => { const w = this.t.wantOf(tk); if (w && FULL.test(S.bare(w.name))) world.over.set(tk.k, { name: S.bare(w.name), props: {}, shapes: [[0, 0, 0, 1, 1, 1]] }); };
        for (const t of batch) if (t.kind === 'place') cube(t);
        for (let dy = -5; dy <= 4; dy++) for (let dx = -5; dx <= 5; dx++) for (let dz = -5; dz <= 5; dz++) {
            const x = f.x + dx, y = f.y + dy, z = f.z + dz, k = key(x, y, z), tk = this.tasks.get(k);
            if (!tk || tk.kind !== 'place' || (!this.relaxed && tk.y > this.topAt(x, z)) || inB.has(k) || this.claims.has(k) || this.parked.has(k) || (this.cool.get(k) || 0) > now) continue;
            if (bodyCovers(f, tk) || boxDist(eye, tk) > this.o.reach) continue;
            if (!this._carries(tk, has)) continue;
            cand.push(tk);
        }
        cand.sort((a, b) => a.y - b.y || Math.hypot(a.x - f.x, a.z - f.z) - Math.hypot(b.x - f.x, b.z - f.z));
        let added = 0;
        for (let pass = 0; pass < 2; pass++) for (const tk of cand) {
            if (batch.length >= BATCH) break;
            if (inB.has(tk.k)) continue;
            const h = seen(bot, tk); if (!h || !(S.AIR.has(h.name) || SV.REPLACEABLE.test(h.name))) continue;
            if (!this.ready(tk, bot, now, inB)) continue;
            const w = this._way(world, tk, f);
            if (!w) continue;
            batch.push({ ...tk, way: w }); inB.add(tk.k); cube(tk); added++;
        }
        return added;
    }

    /** How far (cells) a stance in the air is from ground at its own height that a bridge can start from, in a straight line over free cells; null when none within 24. */
    _bridgeFrom(view, f) {
        // ground at the stance's height, or up to eight lower (a pillar there first), up to 48 cells away in a straight line over free cells (a box over the Nether's lava sea had
        // every stance "unsupported" with its cliff 30 away, live 2026-11-23 gf1 w5)
        for (let k = 1; k <= 48; k++) for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
            const x = f.x + dx * k, z = f.z + dz * k;
            let line = true;
            for (let j = 1; j < k && line; j++) { const xx = f.x + dx * j, zz = f.z + dz * j; if (!view.fits(xx, f.y, zz) || view.kind(xx, f.y - 1, zz) !== 'free') line = false; }
            if (!line) break;
            for (let dy = 0; dy <= 8; dy++) {
                if (!view.fits(x, f.y - dy, z)) break;
                if (view.stands(x, f.y - 1 - dy, z)) return k + dy * 2;
            }
        }
        return null;
    }

    /** The world for click search: the bot's view, plus a pillar's top block under a stance that stands on nothing yet. */
    _world(bot, pillarAt, bodyAt = null) {
        const over = new Map();
        if (bodyAt) { over.set(`${bodyAt.x},${bodyAt.y},${bodyAt.z}`, P.AIR); over.set(`${bodyAt.x},${bodyAt.y + 1},${bodyAt.z}`, P.AIR); }
        if (pillarAt) over.set(`${pillarAt.x},${pillarAt.y - 1},${pillarAt.z}`, { name: this.tempItem || 'dirt', props: {}, shapes: [[0, 0, 0, 1, 1, 1]] });
        const w = P.botWorld(bot, over); w.over = over;
        return w;
    }

    /** How a task is done from stance f: a click (place.ways) for blocks, a face in sight for digging, or true for work that brings its own aim. Null: not from here. */
    _way(world, tk, f, { noUnder = false } = {}) {
        const k = tk.kind;
        if (k === 'clear' || k === 'untemp') { const c = P.clickable(world, tk, f); return c || null; }
        if (k === 'fix') { const c = P.clickable(world, tk, f); return c ? { click: c } : null; }
        if (k === 'seal' || k === 'fill') { const it = this.tempItem; if (!it) return null; return P.ways(world, tk, { name: it, props: {} }, it, [f], { max: 1 })[0] || null; }
        if (k === 'place' || k === 'scaffold') {
            let want, item;
            if (k === 'scaffold') { item = this.tempItem; if (!item) return null; want = { name: item, props: {} }; }
            else {
                const r = this.t.recipeOf(tk); if (!r || !r.item) return null; want = this.t.wantOf(tk); item = r.item;
                // a two-cell block (a bed's head, a door's upper half): its other cell empty at the click, in this stance's world too (its pillar block is not in it)
                if (r.room && r.room.some((d) => { const b = world.block(tk.x + d[0], tk.y + d[1], tk.z + d[2]); return !b || !(S.AIR.has(S.bare(b.name)) || SV.REPLACEABLE.test(S.bare(b.name))); })) return null;
                // nor while a body is in that cell: the server checks only the clicked cell against bodies and sets the other half regardless, and a bot standing in a bed's head
                // cell is embedded in the bed it placed (owner 2026-11-27, b081r4 world 4): the stance's own body and every crew member's stance
                if (r.room && r.room.some((d) => { const c = { x: tk.x + d[0], y: tk.y + d[1], z: tk.z + d[2] }; if (bodyCovers(f, c)) return true; for (const o of this.bots.values()) { const st = o && o.station && (Array.isArray(o.station) ? o.station[0] : o.station); if (st && bodyCovers(st, c)) return true; } return false; })) return null;
            }
            const w = P.ways(world, tk, want, item, [f], { max: 1, noUnder })[0];
            if (w) return w;
            // beside the top of the block it stands on (a cell in the air): leaning over the edge toward it
            const dx = tk.x - f.x, dz = tk.z - f.z;
            if (tk.y === f.y - 1 && Math.abs(dx) + Math.abs(dz) === 1) return P.ways(world, tk, want, item, [{ ...f, lean: [dx, dz] }], { max: 1 })[0] || null;
            return null;
        }
        if (k === 'ignite') { const at = tk.portal ? tk.portal.light : { x: tk.x, y: tk.y - 1, z: tk.z }; const c = P.clickable(world, at, f, { faces: ['up'] }); return c ? { light: at, click: c } : null; }
        if (k === 'pour') return true;
        // a container's screen opens from any face in sight (the use key on the block)
        if (k === 'contents') { if (boxDist(eyeOf({ x: f.x + 0.5, y: f.y, z: f.z + 0.5 }), tk) > 4.2) return null; const c = P.clickable(world, tk, f); return c ? { click: c } : null; }          // (set_contents' own reach: 4.2)
        return null;
    }

    /**
     * The next stance of a run (owner list 5 Large 3.2: a unit is what one bot places in one continuous motion, a line along a bridge or a wall, a floor strip walked along, not
     * a fixed area): after a batch of placing, the bot steps on along the line its blocks lie on (the longer axis of what it placed) by one to three cells on the same level,
     * onto ground or the build, and takes what it reaches there. Local and cheap: the cells near the next stance only, no scan of the box, no seed ranking, no flood (the full
     * claim cost 0.4-0.5 s of the shared thread each time, the largest class of pauses). Null when the line ends (nothing new in reach, no standing cell): a full claim then.
     */
    claimNext(bot, name, prev, has = () => Infinity, now = Date.now()) {
        if (this.wrapping || this.relaxed || this.stage === 'survey' || this.stage === 'settle' || !prev || !prev.station || !prev.placed || !prev.placed.length) return null;
        const f0 = prev.station, xs = prev.placed.map((c) => c.x), zs = prev.placed.map((c) => c.z);
        const ax = Math.max(...xs) - Math.min(...xs) >= Math.max(...zs) - Math.min(...zs) ? [1, 0] : [0, 1];
        const dirs = prev.dir ? [prev.dir, [-prev.dir[0], -prev.dir[1]]] : [ax, [-ax[0], -ax[1]]];
        const MR = this.moverRules && this.moverRules.get(name), view = new View(bot, MR || { canDig: () => false }), blocked = this.standBlocked(name);
        const floors = new Set([...this.bots.entries()].filter(([n]) => n !== name).map(([, b]) => b.pos && key(b.pos.x, b.pos.y - 1, b.pos.z)));
        const inReach0 = (tk) => boxDist(eyeOf({ x: f0.x + 0.5, y: f0.y, z: f0.z + 0.5 }), tk) <= this.o.reach;
        let best = null;
        for (const d of dirs) {
            for (let s = 1; s <= 3; s++) {
                const f = { x: f0.x + d[0] * s, y: f0.y, z: f0.z + d[1] * s };
                if (!view.fits(f.x, f.y, f.z) || !view.stands(f.x, f.y - 1, f.z) || blocked(f.x, f.y, f.z) || blocked(f.x, f.y + 1, f.z) || this.ledger.has({ x: f.x, y: f.y - 1, z: f.z })) break;
                // every cell on the way stands too (a walk, no pillar, no drop)
                const eye = eyeOf({ x: f.x + 0.5, y: f.y, z: f.z + 0.5 }), cand = [];
                for (let dy = -2; dy <= 3; dy++) for (let dx = -5; dx <= 5; dx++) for (let dz = -5; dz <= 5; dz++) {
                    const tk = this.tasks.get(key(f.x + dx, f.y + dy, f.z + dz));
                    if (!tk || tk.kind !== 'place' || this.claims.has(tk.k) || this.parked.has(tk.k) || floors.has(tk.k) || bodyCovers(f, tk) || boxDist(eye, tk) > this.o.reach) continue;
                    if (!this._carries(tk, has)) continue;
                    if (!this.ready(tk, bot, now)) continue;
                    cand.push(tk);
                }
                const fresh = cand.filter((tk) => !inReach0(tk)).length;
                if (!fresh) continue;
                if (!best || fresh > best.fresh) best = { f, cand, fresh, d };
                if (fresh >= 3) break;
            }
            if (best) break;
        }
        if (!best) return null;
        const world = this._world(bot, null), batch = [];
        cand: for (const tk of best.cand.sort((a, b) => a.y - b.y)) { if (batch.length >= BATCH) break cand; const w = this._way(world, tk, best.f); if (w) batch.push({ ...tk, way: w }); }
        if (!batch.length) return null;
        this._widen(bot, world, best.f, batch, has, now);
        const tasks = batch.sort((a, b) => a.y - b.y || a.x - b.x || a.z - b.z);
        for (const tk of tasks) this.claims.set(tk.k, name);
        this.bots.set(name, { station: [best.f, { x: best.f.x, y: best.f.y + 1, z: best.f.z }], pos: feet(bot) });
        this.stats.runSteps = (this.stats.runSteps || 0) + 1; this.stallSince = 0;
        return { station: best.f, tasks, run: best.d };
    }

    /** The bot is done with its claim: what held, what did not. */
    report(name, results, now = Date.now()) {
        const rec = this.record(name);
        for (const { ok, why } of results) { if (ok) rec.ok.push(now); else if (why !== 'skipped') rec.bad.push(now); }
        if (results.some((r) => r.ok)) { this.okAt = now; this._quietLogged = false; }
        // a place that holds serves its scaffold whoever placed it (b081ae5: a scaffold under a slab another claim placed stood 3.7 h, its task of placing it stayed for ever)
        for (const { tk, ok } of results) if (ok && tk.kind === 'place') this._scaffoldServed(tk.k, 'its block stands');
        for (const { tk, ok, why } of results) {
            this.claims.delete(tk.k);
            if (ok && tk.after) { const o = this.tasks.get(tk.k); if (o) { o.kind = tk.after; delete o.after; this.cool.set(tk.k, now + 500); } this.stats.cleared++; continue; }
            if (ok && tk.kind === 'place') { const it = this._itemOf(tk); if (it) { const u = this.used || (this.used = new Map()); (u.get(name) || u.set(name, new Map()).get(name)).set(it, now); } }
            if (ok) { this.tasks.delete(tk.k); this.stats[{ seal: 'sealed', fill: 'filled', clear: 'cleared', scaffold: 'scaffolds', place: 'placed', fix: 'fixed', pour: 'poured', ignite: 'lit', contents: 'contents', untemp: 'untemp' }[tk.kind]]++; if (tk.kind === 'contents') (this.contentsDone || (this.contentsDone = new Set())).add(tk.k); if (tk.kind === 'untemp') this.ledger.check(tk, 'air'); if (tk.kind === 'scaffold') { (this.scaffolds = this.scaffolds || new Set()).add(tk.k); if (tk.for) (this.scafNext || (this.scafNext = new Map())).set(name, tk.for); } if (tk.kind === 'place') { this._scaffoldServed(tk.k, 'its block stands'); this._contentsAfter(tk); } if (tk.kind === 'fill') this._afterFill(tk); if (tk.kind === 'fill' || tk.kind === 'seal') this.fluidLeft = [...this.tasks.values()].some((q) => q.kind === 'fill' || q.kind === 'seal'); if (tk.kind === 'place' || tk.kind === 'fix' || tk.kind === 'clear') this._lowered(tk); continue; }
            if (why === 'skipped') {
                // skipped over and over (out of reach, its own floor, no item at hand) counts as a failure in the end: a task skipped for ever held a stage (live 2026-11-22)
                const sk = (this.skips.get(tk.k) || 0) + 1; this.skips.set(tk.k, sk);
                this.cool.set(tk.k, now + 1500);
                if (sk % 20 !== 0) continue;
            }
            if (STAGE_OF[tk.kind] === 'late') this.log(`${name}: ${tk.kind} ${tk.k} failed: ${why}`);
            const n = (this.fails.get(tk.k) || 0) + 1; this.fails.set(tk.k, n); this.stats.failed++;
            this.cool.set(tk.k, now + 2000 * Math.min(n, 5));
            // a fluid task is never parked (everything beside it waits on it: 10 275 cells under 17 cells next to lava whose fills were parked, live 2026-11-23 gb5 w5)
            if (n >= MAX_FAILS && (tk.kind === 'fill' || tk.kind === 'seal')) { this.fails.set(tk.k, 0); this.cool.set(tk.k, now + 60000); continue; }
            if (n >= MAX_FAILS) { this._park(tk, why || 'failed'); this.tasks.delete(tk.k); this.log(`parked ${tk.kind} ${tk.k} after ${n} tries: ${why}`); this._frontier(); }
        }
    }
    /**
     * A fill is a temporary block in a box cell (owner list 5 Large 1, point 5: water countermeasures that are not the result are temporary): its removal is planned with it. The cell
     * gets its own work back at once: cleared where the blueprint has air (or a fluid, poured later), its block placed (after the fill is dug out) where it has one. Without this the
     * fill stood until the next survey, and an Overworld crew surveyed once in 210 minutes (hc1).
     */
    _afterFill(tk) {
        if (!(tk.i >= 0)) return;
        const wn = S.bare(this.t.wantOf(tk).name), kind = S.AIR.has(wn) || S.FLUIDS.has(wn) ? 'clear' : 'place';
        const nt = { k: tk.k, i: tk.i, x: tk.x, y: tk.y, z: tk.z, kind };
        this.tasks.set(tk.k, nt);
        const bk = `${Math.floor(tk.x / 8)},${Math.floor(tk.y / 8)},${Math.floor(tk.z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(nt);
    }
    /** Park a task (it waits; `_revive` brings it back while the build runs). A scaffold that was there for it has served. */
    _park(tk, why) { if (tk.kind === 'place') this._scaffoldServed(tk.k, 'its block was parked'); this.parked.set(tk.k, why); (this.parkedTk || (this.parkedTk = new Map())).set(tk.k, { tk, at: Date.now() }); }

    /**
     * Parked cells (no stance, failed) back into the work once they have waited REVIVE_MS and the crew finds nothing ready: the build has changed around them since (a support stands,
     * a bot moved away). They came back only in the end rounds, which never started while a few clear tasks held the stage: a farm with 3 blocks left stood still for an hour with
     * 179 parked cells (live 2026-11-23 gh1 w1).
     */
    _revive(now) {
        if (!this.parkedTk || !this.parkedTk.size || now - (this._reviveAt || 0) < 30000) return 0;
        this._reviveAt = now;
        let n = 0;
        for (const [k, { tk, at }] of this.parkedTk) {
            if (now - at < REVIVE_MS || this.tasks.has(k)) continue;
            if (OUT_OF_STOCK.test(this.parked.get(k) || '')) continue;          // back only when its item is (stock)
            // (a cell no stance reaches came back every 90 s, was parked again, and held the place stage for good: the 36 portals of the late stage were never lit; b081ab4,
            // native, 1.21.1, minute ~195: one smooth stone under a bed, 'no stance reaches it', the crew idle for 50 minutes)
            const rv = this.revived || (this.revived = new Map()), nr = (rv.get(k) || 0) + 1;
            if (nr > REVIVE_MAX) continue;
            rv.set(k, nr);
            this._unpark(k, tk);
            n++;
        }
        if (n) { this.log(`${n} parked cells are tried again (the crew had nothing ready)`); this._frontier(); }
        return n;
    }
    _unpark(k, tk) {
        this.parkedTk.delete(k); this.parked.delete(k); this.fails.delete(k); this.noStance.delete(k); this.cool.delete(k); this.skips.delete(k);
        this.tasks.set(k, tk);
        const bk = `${Math.floor(tk.x / 8)},${Math.floor(tk.y / 8)},${Math.floor(tk.z / 8)}`; (this.buckets.get(bk) || this.buckets.set(bk, []).get(bk)).push(tk);
        if (tk.kind === 'untemp') this.untemps.add(tk);
    }

    /**
     * The items nobody has any more (`out`: every container was seen without it, no pack of the crew holds one, none lies on the site): their cells cannot be placed by anyone,
     * so they are parked 'out of stock' and the place stage can end (b081q5: the stock ran out with 276 cells left, the stage never ended and the 36 portals were never lit; the
     * power sources of a machine wait only for cells still open, so they go in too). An item that is back (picked up, put into the chest) brings its cells back.
     * Returns { parked, back }.
     */
    stock(out) {
        if (!this.available) return { parked: 0, back: 0 };
        const oos = this.outOfStock || (this.outOfStock = new Set());
        for (const it of out) if (this.available.has(it)) { this.available.delete(it); oos.add(it); }
        for (const it of [...oos]) if (!out.has(it)) { oos.delete(it); this.available.add(it); }
        let parked = 0, back = 0;
        for (const [k, tk] of [...this.tasks]) {
            if (tk.kind !== 'place' || this.parked.has(k) || this.claims.has(k)) continue;
            const it = this._itemOf(tk); if (!it || !oos.has(it)) continue;
            this._park(tk, `out of stock: ${it}`); this.tasks.delete(k); parked++;
        }
        if (this.parkedTk) for (const [k, { tk }] of [...this.parkedTk]) {
            const why = this.parked.get(k) || ''; if (!(OUT_OF_STOCK.test(why) || /^missing_item /.test(why)) || this.tasks.has(k)) continue;
            const it = this._itemOf(tk); if (!it || oos.has(it) || !this.available.has(it)) continue;
            this._unpark(k, tk); back++;
        }
        if (parked || back) this._frontier();
        return { parked, back };
    }

    /** The bot's record over the last ten minutes: tasks that held, tasks that failed, supply turns that brought nothing. The supply's queue serves the best record first. */
    record(name) { const m = this.recs || (this.recs = new Map()); let r = m.get(name); if (!r) m.set(name, (r = { ok: [], bad: [], empty: [] })); const t = Date.now() - 600000; for (const a of [r.ok, r.bad, r.empty]) while (a.length && a[0] < t) a.shift(); return r; }
    merit(name) { const r = this.record(name); return r.ok.length - 2 * r.bad.length - 20 * r.empty.length; }

    /** The whole crew's need of each item ({item: count of place tasks}), for the fair share of scarce items (computed at most every 30 s). */
    crewNeeds() {
        if (this._cn && Date.now() - this._cn.at < 30000) return this._cn.need;
        const need = {}; for (const tk of this.tasks.values()) { if (tk.kind !== 'place') continue; const it = this._itemOf(tk); if (it) need[it] = (need[it] || 0) + 1; }
        this._cn = { at: Date.now(), need };
        return need;
    }

    release(name, tasks) { for (const tk of tasks) if (this.claims.get(tk.k) === name) this.claims.delete(tk.k); }
    leave(name) { for (const [k, n] of this.claims) if (n === name) this.claims.delete(k); this.bots.delete(name); }
    _lowered(tk) { if (tk.kind === 'place' || tk.kind === 'fix') this._frontDirty = true; if (tk.y === this.frontier || tk.y === this.clearTop) this._frontier(); }

    /** Nothing left in the current stage (no task, none claimed): time for a survey. */
    exhausted() {
        if (this.stage === 'survey') return true;
        if (this.stage === 'settle') return Date.now() >= this.settleAt;
        if (this.claims.size) return false;
        // a scaffold task whose block is no longer to be placed holds no stage; and with nothing done by anybody for NOPROGRESS_MS the survey decides again from the world
        // (b081ae5, 1.21.1: four scaffold tasks for blocks already standing kept the place stage open from minute 162 to the time limit, claims scanned none, no survey ran, the
        // nine cells the escapes had dug never came back and the end rounds, which take the temporary blocks away, never came)
        const now = Date.now(), quiet = now - Math.max(this.okAt || 0, this.surveyAt || 0, this.started) > NOPROGRESS_MS;
        const open = [];
        for (const tk of this.tasks.values()) {
            if (stageOf(tk) !== this.stage || this.parked.has(tk.k)) continue;
            if (tk.kind === 'scaffold' && tk.for && !this.tasks.has(tk.for)) continue;
            if (!quiet) return false;
            open.push(tk);
        }
        if (open.length) {
            if (!this._quietLogged) { this._quietLogged = true; this.log(`no progress for ${Math.round(NOPROGRESS_MS / 1000)} s with ${this.tasks.size} tasks left in ${this.stage} and none claimed: surveyed again`); }
            // (only once the site is the crew's: in the prepare stage the pit does the work and no claim is made, so 'quiet' is no tail; b081ag7, 1.21.1: the rule fired at
            // minute 0 with the pit running and used the end rounds before the first block was placed)
            if (open.length <= QUIET_TAIL && this.stage !== 'prepare' && !(this.pitPhase && !this.pitPhase.done)) this._quietTail(open, now);
        }
        return true;
    }

    /**
     * The tail with the crew quiet (exhausted's no-progress rule): the cells left wait for cells that are parked (a power source for its machine, a comparator above the window of a
     * parked cell), and parked cells come back only in the end rounds, which wait for the stage to have no open cell: nobody moves (b081af5 / b081af7, 1.21.1: 9 and 5 cells
     * 'above the window' or 'placed when its machine stands' and 69 / 34 parked, idle from minute ~220 to the time limit). The end round is taken now: every parked cell is
     * tried again (up to ROUNDS); with the rounds used up the waiting cells are parked too, so the stage ends, the cleanup takes the temporary blocks and the build ends by itself.
     */
    _quietTail(open, now) {
        if (this.parked.size && this.rounds < ROUNDS) {
            this.rounds++;
            this.log(`round ${this.rounds + 1} (the crew quiet with ${open.length} cells left waiting): ${this.parked.size} parked cells are tried again`);
            if (this.revived) this.revived.clear();
            for (const [k, { tk }] of [...(this.parkedTk || new Map())]) if (!OUT_OF_STOCK.test(this.parked.get(k) || '')) this._unpark(k, tk);
            for (const k of [...this.parked.keys()]) if (!OUT_OF_STOCK.test(this.parked.get(k) || '')) this.parked.delete(k);
            this.fails.clear(); this.cool.clear();
        } else {
            for (const tk of open) { this._park(tk, `waited with the crew quiet (round ${this.rounds + 1})`); this.tasks.delete(tk.k); }
            this.log(`the crew quiet, the end rounds used: ${open.length} waiting cells parked, the stage can end`);
        }
        this.okAt = now; this._quietLogged = false; this._frontier();
    }

    /** For the page and the logs. */
    status() {
        const by = {}; for (const tk of this.tasks.values()) by[tk.kind] = (by[tk.kind] || 0) + 1;
        const last = this.history[this.history.length - 1];
        return { temps: this.ledger.status(), stage: this.done ? 'done' : this.stage, time: Object.fromEntries(Object.entries(this.time).map(([k, v]) => [k, Math.round(v / 1000)])), work: by, claimed: this.claims.size, parked: this.parked.size, right: last ? last.right : 0, total: this.t.n, stats: this.stats, frontier: Number.isFinite(this.frontier) ? this.frontier - this.t.box.y : null, result: this.result };
    }
}

/** A fluid in one of the six cells around c (lava or water would run into c once its block is gone). */
function wetAround(bot, c) {
    for (const [dx, dy, dz] of [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0], [0, -1, 0]]) { const h = seen(bot, { x: c.x + dx, y: c.y + dy, z: c.z + dz }); if (h && (h.name === 'water' || h.name === 'lava' || h.props.waterlogged === 'true')) return true; }
    return false;
}

/** Does a body with its feet in f cover cell c (then nothing can be placed there)? */
const bodyCovers = (f, c) => c.x === f.x && c.z === f.z && (c.y === f.y || c.y === f.y + 1);

/** Feet cells around a task cell, nearest first: above it for placing (the work is below), beside and above for clearing. */
function stationsAround(c, reach, down) {
    const out = [], R = Math.floor(reach);
    for (let dy = -3; dy <= 6; dy++) for (let dx = -R; dx <= R; dx++) for (let dz = -R; dz <= R; dz++) {
        const d = Math.hypot(dx, dz);
        if (d > reach) continue;
        out.push({ x: c.x + dx, y: c.y + dy, z: c.z + dz, s: d * 0.5 + Math.abs(dy - (down ? 0 : 1)) });
    }
    return out.sort((a, b) => a.s - b.s);
}

module.exports = { BuildJob, REACH, STAGE_OF, FULL };
