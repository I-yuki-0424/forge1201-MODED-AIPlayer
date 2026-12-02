'use strict';
// L3 parity fixtures of rust/aipbot/src/build/job.rs (TASK-20261201-087 stage 3, docs/proposed/bot-rust/build-crews.md): src/build/job.js's BuildJob driven
// through seeded op sequences (surveys, claims, claimNext, reports, the world changing, temporary blocks, orphans, wrap-up, stock, floods, readiness, leftovers)
// over real Targets (the fixture litematics) and generated worlds; every op's result, the job's state after it and its log lines are written as gzip JSON that
// rust/aipbot/tests/build_job_l3.rs replays through job.rs and compares exactly.
//
// The job's seams are fixed fakes on both sides, so that only the job's own logic is compared: the world (world.js seen, place.js botWorld), the bot's feet
// (move.js feet), the claim's View (move.js View: simple rules over the cell names), the click search (place.js ways / clickable: a hash of the cell, the stance
// and what the world holds under the cell) and recover.js getBack (a hash). survey.js is the real one (over the fake seen); its output is recorded and handed to
// the Rust job as the bot's survey (survey.rs has its own L3). Date.now is a fake clock.
//
//   docker run --rm --network none -e TEMP_BLOCK=pumpkin -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim \
//       node scripts/bot/build_job_fixtures.js [--out rust/aipbot/tests/fixtures] [--scenarios N]
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const ROOT = path.join(__dirname, '..', '..');
const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };
const OUT = path.resolve(arg('--out', 'rust/aipbot/tests/fixtures'));
const NS = Number(arg('--scenarios', 60));
if (process.env.TEMP_BLOCK !== 'pumpkin') throw new Error('run with TEMP_BLOCK=pumpkin');

let T = 1764600000000;
Date.now = () => T;

// mulberry32
let seed = 0x0b1d70b5;
const rnd = () => { seed |= 0; seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (a) => a[Math.floor(rnd() * a.length)];

/** The fakes' hash (Rust: tests/build_job_l3.rs `h`). */
const H = (...a) => { let h = 0x9e3779b1 | 0; for (const v of a) { h = Math.imul(h ^ (v | 0), 0x85ebca6b); h ^= h >>> 13; } return h >>> 0; };
const strH = (s) => { let h = 7; for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0; return h; };
const key = (x, y, z) => `${x},${y},${z}`;
const AIRS = new Set(['air', 'cave_air', 'void_air']);

// ---- the fake world and seams, installed before job.js loads (it destructures seen, View, feet, survey) ----
let WORLD = new Map();          // key -> {name, props} | null (not loaded); absent = air
const seenOf = (x, y, z) => { const v = WORLD.get(key(x, y, z)); if (v === null) return null; if (v === undefined) return { name: 'air', props: {}, shape: 'empty' }; return { name: v.name, props: v.props, shape: 'block' }; };
const W = require(path.join(ROOT, 'src/build/world'));
W.seen = (bot, c) => seenOf(c.x, c.y, c.z);
const SV = require(path.join(ROOT, 'src/build/survey'));
let SURVEYS = [];
const realSurvey = SV.survey;
SV.survey = async (t, bot, o) => { const sv = await realSurvey(t, bot, o); SURVEYS.push(svJson(t, sv)); return sv; };
const MV = require(path.join(ROOT, 'src/build/move'));
const kindOf = (v) => { if (v === null) return 'unknown'; if (!v || AIRS.has(v.name) || v.name === 'short_grass') return 'free'; if (v.name === 'water') return 'water'; if (v.name === 'lava') return 'avoid'; return 'solid'; };
class FakeView {
    constructor(bot, rules) { this.bot = bot; this.rules = rules; this.over = new Map(); }
    raw(x, y, z) { const v = WORLD.get(key(x, y, z)); if (v === null) return null; return { name: v ? v.name : 'air' }; }
    kind(x, y, z) { return kindOf(WORLD.get(key(x, y, z))); }
    free(x, y, z) { const k = this.kind(x, y, z); return k === 'free' || k === 'water'; }
    placeable(x, y, z) { const v = WORLD.get(key(x, y, z)); if (v === null) return false; return !v || AIRS.has(v.name) || v.name === 'water' || v.name === 'short_grass'; }
    fits(x, y, z) { return this.free(x, y, z) && this.free(x, y + 1, z); }
    stands(x, y, z) { const v = WORLD.get(key(x, y, z)); return kindOf(v) === 'solid' && !/(hopper|_slab|_trapdoor)$/.test(v.name); }
    nearLava(x, y, z) { for (let dy = -2; dy <= 3; dy++) for (let dx = -2; dx <= 2; dx++) for (let dz = -2; dz <= 2; dz++) { if (Math.abs(dx) + Math.abs(dz) > 2) continue; const v = WORLD.get(key(x + dx, y + dy, z + dz)); if (v && v.name === 'lava') return true; } return false; }
    diggable(x, y, z) { const v = WORLD.get(key(x, y, z)); return kindOf(v) === 'solid' && v.name !== 'bedrock' && !/chest$/.test(v.name); }
    digTicks() { return 10; }
}
MV.View = FakeView;
MV.feet = (bot) => ({ ...bot.__feet });
const P = require(path.join(ROOT, 'src/build/place'));
P.botWorld = (bot, over = null) => ({
    block(x, y, z) {
        const k = key(x, y, z);
        if (over && over.has(k)) return over.get(k);
        const v = WORLD.get(k);
        if (v === null) return null;
        if (!v || AIRS.has(v.name)) return P.AIR;
        return { name: v.name, props: v.props, shapes: [[0, 0, 0, 1, 1, 1]] };
    },
});
const solidB = (b) => !!b && !AIRS.has(b.name) && b.name !== 'water' && b.name !== 'lava';
P.ways = (world, tk, want, item, stations, opts = {}) => {
    const f = stations[0], lean = f.lean ? 1 + (f.lean[0] + 1) * 3 + (f.lean[1] + 1) : 0;
    const h = H(tk.x, tk.y, tk.z, f.x, f.y, f.z, lean, opts.noUnder ? 1 : 0, strH(item));
    if (world.block(tk.x, tk.y, tk.z) === null) return [];
    const sup = solidB(world.block(tk.x, tk.y - 1, tk.z));
    if (h % 4 === 0 && !sup) return [];
    return [{ id: h % 1000, n: [tk.x, tk.y - 1, tk.z], face: 'up', lean: f.lean || undefined }];
};
P.clickable = (world, at, f, opts = {}) => {
    const h = H(at.x, at.y, at.z, f.x, f.y, f.z, opts.faces ? 7 : 0);
    if (world.block(at.x, at.y, at.z) === null || h % 5 === 0) return null;
    return { face: 'up', id: h % 1000 };
};
const RC = require(path.join(ROOT, 'src/build/recover'));
RC.getBack = (b, block, item) => (H(strH(b.username), strH(block), strH(item)) % 3 !== 0 ? { ok: true, tool: null } : { ok: false, why: 'needs Silk Touch' });

const { BuildJob } = require(path.join(ROOT, 'src/build/job'));
const CD = require(path.join(ROOT, 'scripts/bot/corpus/crew_dump'));
const DUMPS = process.argv.includes('--dumps') ? [] : null;
const L = require(path.join(ROOT, 'src/work/jobs/litematic'));
const { Target } = require(path.join(ROOT, 'src/build/target'));
const S = require(path.join(ROOT, 'src/build/state'));
const FULLRE = /^(stone|smooth_stone|cobblestone|stone_bricks|glass|dirt|netherrack|obsidian|blackstone|basalt|polished_.*|.*_planks|.*_concrete|.*_terracotta|.*_wool|redstone_block|iron_block|gold_block|diamond_block|emerald_block|lapis_block|coal_block|quartz_block|.*_stained_glass|tinted_glass|sandstone|end_stone|purpur_block|deepslate.*|tuff|calcite|andesite|diorite|granite|bricks|mud_bricks|.*_log|.*_wood)$/;
// drive.js ownBlockItem (not exported there)
function ownBlockItem(job, x, y, z) {
    if (!job.t.inside(x, y, z)) return null;
    const i = job.t.idx(x, y, z); if (job.t.isAir(i)) return null;
    const w = job.t.stateOf(i), n = S.bare(w.name);
    if (!FULLRE.test(n) || Object.keys(S.decidedProps(w.name, w.props) || {}).length) return null;
    const r = job.t.recipe[i]; return r && r.item && !r.deps.length ? r.item : r && r.item && r.deps.every((d) => d[1] === -1 && d[0] === 0 && d[2] === 0) ? r.item : null;
}

// ---- canonical forms (Rust writes the same) ----
// (a field JS has not set yet reads as 0 wherever the job reads it: `|| 0`, a falsy test)
const num = (v) => (v === undefined ? '0' : v === null ? 'n' : String(v));
const rle = (a) => { const o = []; for (const v of a) { if (o.length && o[o.length - 1][0] === v) o[o.length - 1][1]++; else o.push([v, 1]); } return o; };
let HPAL = [], HIX = new Map();
function hIx(h) { const k = JSON.stringify([h.name, Object.entries(h.props || {})]); let i = HIX.get(k); if (i === undefined) { i = HPAL.length; HPAL.push(JSON.parse(k)); HIX.set(k, i); } return i; }
function svJson(t, sv) {
    const portalIx = (p) => t.portals.indexOf(p);
    const tk = (q) => [q.k, q.kind, q.i, q.x, q.y, q.z, q.want ? [q.want.name, Object.entries(q.want.props || {})] : null, !!q.wrong, q.kind === 'fix' ? [q.clicks, q.look ? (q.look.h === undefined ? 'u' : q.look.h) : null] : null, q.portal ? portalIx(q.portal) : -1, !!q.waterlogged];
    return { tasks: sv.tasks.map(tk), kept: sv.kept.map(tk), unknown: sv.unknown, right: sv.right, dynamic: sv.dynamic, phased: sv.phased, have: rle(sv.have.map((h) => (h ? hIx(h) : -1))) };
}
function taskLine(tk) {
    return [tk.k, tk.kind, tk.i, tk.after || '', tk.waitFor || '', tk.stageAs || '', tk.convert ? 1 : 0, num(tk.lowSince), tk.digBy ? [...tk.digBy].join('+') : '', tk.loses || '', tk.for || '', tk.unblock || ''].join(':');
}
function state(job) {
    const L2 = [];
    L2.push(['stage', job.stage, num(job.frontier), num(job.frontierMax), num(job.clearTop), job.relaxed ? 1 : 0, num(job.stallSince), num(job.winBoost), job.done ? 1 : 0, job.rounds, num(job.tempRounds), job.endgame ? 1 : 0, job.wrapping ? 1 : 0, job.pouredOnce ? 1 : 0, job.fluidLeft ? 1 : 0, num(job.pitRounds), job.nothingWhy || '', num(job.settleAt), num(job.okAt)].join('|'));
    L2.push('tasks ' + [...job.tasks.values()].map(taskLine).join(' '));
    L2.push('claims ' + [...job.claims].map(([k, n]) => `${k}=${n}`).join(' '));
    L2.push('parked ' + [...job.parked].map(([k, w]) => `${k}=${w}`).join(' '));
    L2.push('cool ' + [...job.cool].map(([k, w]) => `${k}=${w}`).join(' '));
    L2.push('fails ' + [...job.fails].map(([k, w]) => `${k}=${w}`).join(' '));
    L2.push('noStance ' + [...job.noStance].map(([k, w]) => `${k}=${w}`).join(' '));
    L2.push('skips ' + [...job.skips].map(([k, w]) => `${k}=${w}`).join(' '));
    L2.push('scaffoldFor ' + [...(job.scaffoldFor || new Map())].map(([k, w]) => `${k}=${w}`).join(' '));
    L2.push('untemps ' + [...job.untemps].map((t) => t.k).join(' '));
    L2.push('buckets ' + [...job.buckets].map(([k, l]) => `${k}:${l.length}`).join(' '));
    L2.push('bots ' + [...job.bots].map(([n, b]) => `${n}=${b.station ? key(b.station[0].x, b.station[0].y, b.station[0].z) : '-'}/${b.pos ? key(b.pos.x, b.pos.y, b.pos.z) : '-'}`).join(' '));
    L2.push('parkedTk ' + [...(job.parkedTk || new Map())].map(([k, v]) => `${k}=${v.tk.kind}@${v.at}`).join(' '));
    L2.push('unblocks ' + [...(job.unblocks || new Map())].map(([k, v]) => `${k}=${v}`).join(' '));
    L2.push('lost ' + [...(job.lost || new Map())].map(([k, v]) => `${k}=${v}`).join(' '));
    L2.push('sector ' + [...job.sector].map(([k, v]) => `${k}=${v}`).join(' ') + ' parts ' + (job._parts ? job._parts.map((p) => `${p.x0}..${p.x1}/${p.z0}..${p.z1}:${p.work}`).join(' ') : '-'));
    L2.push('ledger ' + job.ledger.list().map((e) => [key(e.x, e.y, e.z), e.state, e.by, e.how, e.item, e.released ? e.released.why : '', e.orphan ? e.orphan.why : '', e.keep || '', e.wetOk ? 1 : 0, e.convert || ''].join(':')).join(' '));
    L2.push('lnum ' + JSON.stringify(job.ledger.n));
    L2.push('stats ' + JSON.stringify(job.stats));
    L2.push('pocketed ' + [...(job.pocketed || new Set())].join(' ') + ' probes ' + [...(job.probes || new Map())].map(([n, l]) => `${n}=${l.map((f) => key(f.x, f.y, f.z)).join('+')}`).join(' '));
    return L2;
}
/** FNV-1a 32 of a line's UTF-8 (8 hex digits). */
function fnv(line) { let h = 0x811c9dc5; for (const b of Buffer.from(line, 'utf8')) { h ^= b; h = Math.imul(h, 0x01000193) >>> 0; } return h.toString(16).padStart(8, '0'); }
function wayStr(w) { if (w === true) return 'T'; if (!w) return '-'; if (w.light) return `L${key(w.light.x, w.light.y, w.light.z)}c${w.click.id}`; if (w.click) return `C${w.click.id}`; if (w.n) return `W${w.id}${w.lean ? 'l' + w.lean.join('_') : ''}`; return `D${w.id}`; }
function claimJson(r) {
    if (!r) return null;
    if (r.need) return { need: Object.entries(r.need) };
    if (r.moveOff) return { moveOff: true };
    return { station: [r.station.x, r.station.y, r.station.z], run: r.run || null, tasks: r.tasks.map((t) => [t.k, t.kind, t.descend ? 'D' : wayStr(t.way)]) };
}

// ---- scenarios ----
const FILES = ['sorter-cell.litematic', 'easy-ironfarm-fixd.litematic', 'iron-farm-34-nether-side-main.litematic', 'ironfarm-3x-nether-side.litematic'];
const WRONG = ['stone', 'dirt', 'glass', 'cobblestone', 'oak_planks', 'netherrack', 'gravel'];
const scenarios = [];
async function run() {
    for (let s = 0; s < NS; s++) {
        const file = FILES[s % FILES.length], rotation = pick(['NONE', 'CLOCKWISE_90', 'CLOCKWISE_180', 'COUNTERCLOCKWISE_90']);
        const buf = fs.readFileSync(path.join(ROOT, 'rust/aipbot/tests/fixtures/litematic', file));
        const pl = L.place(L.parse(buf), { pos: { x: 100, y: 64, z: -200 }, rotation, mirror: 'NONE' }, { keepAir: true });
        const t = new Target(pl.bp, pl.origin), b = t.box;
        T = 1764600000000 + s * 1e7; SURVEYS = []; HPAL = []; HIX = new Map();
        const logs = [];
        const job = new BuildJob(t, { log: (m) => logs.push(m) });
        // 0 fresh site, 1 half built, 2 mostly built, 3 wet, 4 with temps, 5 unloaded patches, 6-7 a cleared site (no wrong blocks: the place stage),
        // 8 wrong blocks after the pit's rounds (parked 'left by the pit', own kinds placed again), 9 cleared and nearly built (the tail)
        const style = s % 10;
        WORLD = new Map();
        const pRight = [0.05, 0.5, 0.92, 0.4, 0.6, 0.5, 0.3, 0.7, 0.5, 0.95][style];
        const clean = style === 6 || style === 7 || style === 9;
        const palette = [], pIx = new Map(), cells = [];
        const setW = (x, y, z, v) => { WORLD.set(key(x, y, z), v); };
        for (let y = b.y - 2; y < b.y + b.sy + 2; y++) for (let z = b.z - 3; z < b.z + b.sz + 3; z++) for (let x = b.x - 3; x < b.x + b.sx + 3; x++) {
            const inside = t.inside(x, y, z);
            let v;
            if (inside) {
                const want = t.stateOf(t.idx(x, y, z)), r = rnd();
                if (r < pRight) v = AIRS.has(want.name) ? undefined : { name: want.name, props: { ...want.props } };
                else if (r < pRight + 0.25 || clean) v = undefined;
                else if (r < pRight + 0.3) v = { name: 'short_grass', props: {} };
                else if (style === 3 && r < pRight + 0.4) v = rnd() < 0.7 ? { name: 'water', props: { level: '0' } } : { name: 'lava', props: { level: '0' } };
                else if (style === 5 && r < pRight + 0.33) v = null;
                else v = { name: pick(WRONG), props: {} };
            } else if (y < b.y) v = rnd() < 0.05 && style === 3 ? { name: 'water', props: { level: '0' } } : { name: pick(['stone', 'dirt', 'grass_block']), props: {} };
            else v = rnd() < 0.03 && style === 3 ? { name: 'lava', props: { level: '0' } } : undefined;
            if (v !== undefined) setW(x, y, z, v);
        }
        const wlist = () => [...WORLD].map(([k, v]) => { const c = k.split(',').map(Number); if (v === null) return [...c, -1]; const pk = JSON.stringify([v.name, Object.entries(v.props)]); let i = pIx.get(pk); if (i === undefined) { i = palette.length; palette.push([v.name, Object.entries(v.props)]); pIx.set(pk, i); } return [...c, i]; });
        const world0 = wlist();
        const items = [...t.items.keys()];
        const avail = rnd() < 0.8 ? items.filter(() => rnd() < 0.9) : null;
        if (avail) job.available = new Set(avail);
        if (rnd() < 0.7) job.tempItem = 'pumpkin';
        const ownBlock = rnd() < 0.5;
        if (ownBlock) job.ownBlock = (x, y, z) => !!ownBlockItem(job, x, y, z);
        const nb = ri(1, 3), bots = [];
        for (let i = 0; i < nb; i++) {
            const name = `Bd${s}${'abc'[i]}`, f = { x: b.x + ri(-2, b.sx + 1), y: b.y + ri(0, 2), z: b.z + ri(-2, b.sz + 1) };
            const pack = {}; for (const it of items) if (rnd() < 0.6) pack[it] = ri(0, 70); if (rnd() < 0.7) pack.pumpkin = ri(0, 40);
            bots.push({ username: name, __feet: f, feet0: [f.x, f.y, f.z], pack, last: null });
        }
        if (style === 8) job.pitRounds = 3;
        const ops = []; let nd = 0;
        const mark = () => { const l = logs.splice(0); return l; };
        const step = (op, args, out) => { const st = state(job); ops.push({ op, args, out, t: T, stage: st[0], state: st.map(fnv), logs: mark() }); if (DUMPS && scenarios.length % 3 === 0 && nd < 4 && (ops.length % 7 === 1 || op === 'claim')) { nd++; DUMPS.push(JSON.stringify({ s: scenarios.length, op: ops.length - 1, d: CD.dump(job) })); } };
        const sv0 = SURVEYS.length;
        await job.resurvey(bots[0], `${bots[0].username}: start`);
        step('survey', { bot: 0 }, { sv: SURVEYS.length - sv0 });
        const N = ri(40, 90);
        for (let n = 0; n < N; n++) {
            const r = rnd(), bi = ri(0, nb - 1), bot = bots[bi];
            if (r < 0.05) { T += ri(100, 70000); step('tick', { t: T }, null); continue; }
            if (r < 0.32) {
                const has = (it) => bot.pack[it] || 0, skipSet = new Set(items.filter(() => rnd() < 0.1));
                const cr = job.claim(bot, bot.username, T, has, (it) => skipSet.has(it));
                bot.last = cr && cr.tasks ? cr : null;
                if (cr && cr.station) bot.__feet = { ...cr.station };
                step('claim', { bot: bi, skip: [...skipSet] }, claimJson(cr));
                continue;
            }
            if (r < 0.40 && bot.last && bot.last.tasks) {
                const placed = bot.last.tasks.filter((x) => x.kind === 'place').map((x) => ({ x: x.x, y: x.y, z: x.z }));
                const prev = placed.length ? { station: bot.last.station, placed, dir: bot.last.run || null } : null;
                const has = (it) => bot.pack[it] || 0;
                const cr = prev ? job.claimNext(bot, bot.username, prev, has, T) : null;
                if (cr && cr.tasks) { bot.last = cr; bot.__feet = { ...cr.station }; }
                step('claimNext', { bot: bi, prev: prev ? { station: [prev.station.x, prev.station.y, prev.station.z], placed: placed.map((c) => [c.x, c.y, c.z]), dir: prev.dir } : null }, claimJson(cr));
                continue;
            }
            if (r < 0.58 && bot.last && bot.last.tasks) {
                const res = bot.last.tasks.map((tk) => { const q = rnd(); return { tk, ok: q < 0.6, why: q < 0.6 ? undefined : q < 0.8 ? 'skipped' : pick(['no way', 'got minecraft:air', 'still stone']) }; });
                // the world follows what held
                const changed = [];
                for (const { tk, ok } of res) {
                    if (!ok) continue;
                    let v;
                    if (tk.kind === 'place' || tk.kind === 'fix') { const w = t.wantOf(tk); v = AIRS.has(w.name) ? undefined : { name: w.name, props: { ...w.props } }; }
                    else if (tk.kind === 'clear' || tk.kind === 'untemp') v = undefined;
                    else if (tk.kind === 'seal' || tk.kind === 'fill' || tk.kind === 'scaffold') v = { name: 'pumpkin', props: {} };
                    else continue;
                    if (v === undefined) WORLD.delete(key(tk.x, tk.y, tk.z)); else WORLD.set(key(tk.x, tk.y, tk.z), v);
                    changed.push([tk.x, tk.y, tk.z, v ? v.name : 'air', v ? Object.entries(v.props) : []]);
                }
                job.report(bot.username, res, T);
                bot.last = null;
                step('report', { bot: bi, res: res.map((x) => [x.tk.k, x.ok, x.why === undefined ? null : x.why]), changed }, null);
                continue;
            }
            if (r < 0.64) {
                const k = ri(1, 6), changed = [];
                for (let i = 0; i < k; i++) {
                    const x = b.x + ri(-1, b.sx), y = b.y + ri(0, b.sy), z = b.z + ri(-1, b.sz), q = rnd();
                    const v = q < 0.4 ? undefined : q < 0.5 ? { name: 'water', props: { level: '0' } } : q < 0.55 ? { name: 'lava', props: { level: '0' } } : t.inside(x, y, z) && q < 0.85 ? (() => { const w = t.stateOf(t.idx(x, y, z)); return AIRS.has(w.name) ? undefined : { name: w.name, props: { ...w.props } }; })() : { name: pick(WRONG.concat(['pumpkin'])), props: {} };
                    if (v === undefined) WORLD.delete(key(x, y, z)); else WORLD.set(key(x, y, z), v);
                    if (job.ledger.size) job.ledger.observe({ x, y, z }, v ? v.name : 'air');
                    changed.push([x, y, z, v ? v.name : 'air', v ? Object.entries(v.props) : []]);
                }
                step('world', { changed }, null);
                continue;
            }
            if (r < 0.70) {
                const c = { x: b.x + ri(-2, b.sx + 1), y: b.y + ri(0, b.sy), z: b.z + ri(-2, b.sz + 1) }, how = pick(['pillar', 'bridge', 'scaffold', 'seal', 'fill', 'escape']);
                job.addTemp(c, how, bot.username, 'pumpkin');
                const placed = rnd() < 0.8; if (placed) { WORLD.set(key(c.x, c.y, c.z), { name: 'pumpkin', props: {} }); job.ledger.observe(c, 'pumpkin'); }
                const rel = rnd() < 0.5; if (rel) job.ledger.release(bot.username, {});
                step('temp', { bot: bi, c: [c.x, c.y, c.z], how, placed, rel }, null);
                continue;
            }
            if (r < 0.73) { const l = job.ledger.list(); if (l.length) { const e = pick(l); WORLD.delete(key(e.x, e.y, e.z)); job.dropTemp({ x: e.x, y: e.y, z: e.z }); step('dropTemp', { c: [e.x, e.y, e.z] }, null); } continue; }
            if (r < 0.80) {
                const ex = job.exhausted();
                let sv = 0;
                if (ex) { const a = SURVEYS.length; await job.resurvey(bot, `${bot.username}: stage ${job.stage} done`); sv = SURVEYS.length - a; }
                step('exhausted', { bot: bi }, { ex, sv });
                continue;
            }
            if (r < 0.82) { const why = pick(['died', 'left the crew']), n2 = job.orphanOf(bot.username, why); step('orphan', { bot: bi, why }, { n: n2 }); continue; }
            if (r < 0.83 && n > N / 2) { job.wrapUp(); step('wrapUp', {}, null); continue; }
            if (r < 0.86) { const out = new Set(items.filter(() => rnd() < 0.15)); const st = job.stock(out); step('stock', { out: [...out] }, st); continue; }
            if (r < 0.90) {
                const f = bot.__feet, cost = new Map(), placedM = new Map();
                for (let dx = -6; dx <= 6; dx++) for (let dy = -2; dy <= 4; dy++) for (let dz = -6; dz <= 6; dz++) { if (rnd() < 0.5) continue; cost.set(key(f.x + dx, f.y + dy, f.z + dz), ri(0, 40)); if (rnd() < 0.1) placedM.set(key(f.x + dx, f.y + dy, f.z + dz), ri(0, 3)); }
                const complete = rnd() < 0.4;
                (job.floods || (job.floods = new Map())).set(bot.username, { from: key(f.x, f.y, f.z), at: T, cost, placed: placedM, complete });
                (job.tempsOf || (job.tempsOf = new Map())).set(bot.username, bot.pack.pumpkin || 0);
                (job.moverRules || (job.moverRules = new Map())).set(bot.username, {});
                step('flood', { bot: bi, cost: [...cost].map(([k, v]) => [...k.split(',').map(Number), v]), placed: [...placedM].map(([k, v]) => [...k.split(',').map(Number), v]), complete, temps: bot.pack.pumpkin || 0 }, null);
                continue;
            }
            if (r < 0.95) {
                const tl = [...job.tasks.values()].slice(0, 60), out = [];
                for (const tk of tl) out.push([tk.k, job.ready(tk, bot, T) ? 1 : 0, job.whyNot(tk, bot, T)]);
                step('ready', { bot: bi }, out);
                continue;
            }
            if (r < 0.97) { const lo = job.leftover(bot); step('leftover', { bot: bi }, { n: lo.n, byWhy: Object.entries(lo.byWhy), cells: lo.cells.slice(0, 80) }); continue; }
            { const c = { x: b.x + ri(0, b.sx - 1), y: b.y + ri(0, b.sy - 1), z: b.z + ri(0, b.sz - 1) }, w = t.stateOf(t.idx(c.x, c.y, c.z)); const ok = job.reopen(c, rnd() < 0.7 ? w.name : 'stone'); step('reopen', { c: [c.x, c.y, c.z], name: ok ? w.name : 'stone' }, { ok }); }
        }
        scenarios.push({ file, rotation, style, pitRounds: job.pitRounds === 3 && style === 8 ? 3 : 0, avail, tempItem: job.tempItem || null, ownBlock: !!job.ownBlock, bots: bots.map((x) => ({ name: x.username, pack: Object.entries(x.pack), feet: x.feet0 })), palette, world: world0, hpal: HPAL, surveys: SURVEYS, ops });
    }
    fs.mkdirSync(OUT, { recursive: true });
    // --dumps: the job's state as data after ops (every fourth and every claim; scripts/bot/corpus/crew_dump.js), for rust/aipbot/tests/build_load_l3.rs: a Rust job built from
    // each dump has the same 21 state digests as the JS job at that op (the generator and build_job.json.gz are unchanged by it: the dump only reads); JSON lines
    if (DUMPS) { const f2 = path.join(OUT, 'build_load.json.gz'); fs.writeFileSync(f2, zlib.gzipSync(DUMPS.join('\n'), { level: 9 })); console.log(`wrote ${f2}: ${DUMPS.length} dumps, ${fs.statSync(f2).size} bytes`); }
    const file = path.join(OUT, 'build_job.json.gz');
    fs.writeFileSync(file, zlib.gzipSync(JSON.stringify({ seed: 0x0b1d70b5, scenarios }), { level: 9 }));
    const n = scenarios.reduce((a, s2) => a + s2.ops.length, 0);
    console.log(`wrote ${file}: ${scenarios.length} scenarios, ${n} ops, ${fs.statSync(file).size} bytes`);
}
run().catch((e) => { console.error(e); process.exit(1); });
