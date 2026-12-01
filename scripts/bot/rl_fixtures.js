'use strict';
// L3 parity fixtures of rust/aipbot/src/rl (TASK-20261201-087, docs/proposed/bot-rust/rl.md): the JS originals of src/rl on generated cases and on
// states of the real-server corpus, written as JSON lines (record.js's encoding: -0 and non-finite numbers tagged) that rust/aipbot/tests/rl_l3.rs
// replays exactly.
//
//   docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w -e CORE_RUST=0 node:20-slim node scripts/bot/rl_fixtures.js --pure [--out DIR]
//   ... node scripts/bot/rl_fixtures.js --corpus <corpus root> <out dir> [--every N] [--max N] [--jobs N] run/file.evl.gz ...
//
// rl_pure.jsonl.gz      action_spec (specs, hashes, g6, validation, key schedules), goal (validate, encode, assess), crafter_reward (score,
//                       progress, stageReward) on random event sequences, observation categoryOf of every 1.21.1 state, obs/action specs,
//                       vocab, localeCompare order of every item name, JSON number formatting, Math.log1p, mulberry32, run_env goalFor
// <run>__<file>.rl.jsonl.gz   one line per sampled tick of a corpus file: every inbound packet is fed to a real mineflayer bot (fake client,
//                       physics off); at the sampled tick its body, quick bar and inventory are set from the recording (`st`, `rows`), then
//                       observation.js observe and SkillSpace.observe (with its candidates) run with seeded random episode inputs; a second,
//                       generated state follows (a reachable cell, a random look, items put into the pack) and is observed the same way.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { spawn } = require('child_process');
const { enc } = require('./corpus/record');

const ROOT = path.resolve(__dirname, '..', '..');
const VERSION = '1.21.1';

let seed = 0x7a1c3e;
function rnd() { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }
const pick = (a) => a[Math.floor(rnd() * a.length)];
const ri = (lo, hi) => lo + Math.floor(rnd() * (hi - lo + 1));
const rf = (lo, hi) => lo + rnd() * (hi - lo);

function gz(file, lines) {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    const buf = zlib.gzipSync(Buffer.from(lines.map((l) => enc(l)).join('\n') + '\n'), { level: 9, mtime: 0 });
    fs.writeFileSync(file, buf);
    console.log(`${file}: ${lines.length} lines, ${buf.length} bytes`);
}

// ---- pure

function pure(out) {
    const A = require(path.join(ROOT, 'src/rl/action_spec.js'));
    const G = require(path.join(ROOT, 'src/rl/goal.js'));
    const O = require(path.join(ROOT, 'src/rl/observation.js'));
    const CR = require(path.join(ROOT, 'src/rl/crafter_reward.js'));
    const S = require(path.join(ROOT, 'src/rl/skill_space.js'));
    const RE = require(path.join(ROOT, 'src/rl/run_env.js'));
    const registry = require('prismarine-registry')(VERSION);
    const Block = require('prismarine-block')(registry);
    const lines = [];
    // specs
    for (const name of Object.keys(A.SPECS)) for (const t of [1, 2, 4, 8]) {
        const spec = A.SPECS[name](t);
        let check = null;
        try { A.checkSpec(spec); } catch (e) { check = e.message; }
        lines.push({ t: 'spec', name, ticks: t, spec, hash: A.specHash(spec), check });
    }
    lines.push({ t: 'spec', name: 'skills_v1', ticks: 1, spec: S.actionSpec(), hash: A.specHash(S.actionSpec()), check: null });
    for (const v of [15, -45, 0.5, 0, -0, 1 / 3, 123456.7, 1e-5, 2.5]) lines.push({ t: 'g6', v, s: A.g6(v) });
    // actions: random (mostly valid, some broken) against each spec
    for (let i = 0; i < 600; i++) {
        const name = pick(Object.keys(A.SPECS)), spec = A.SPECS[name](4), a = {};
        for (const c of spec.components) a[c.name] = c.kind === 'key' ? pick(c.modes) : c.kind === 'axis' ? pick(c.values) : ri(0, c.n - 1);
        const r = rnd();
        if (r < 0.05) a[pick(spec.components).name] = pick(['tap2', 7, null, 'hold', 1.5]);
        else if (r < 0.08) delete a[pick(spec.components).name];
        else if (r < 0.1) a.extra = 'off';
        let err = null;
        try { A.validate(spec, a); } catch (e) { err = e.message; }
        lines.push({ t: 'act', spec: name, a, err, sch: err ? null : A.keySchedule(spec, a) });
    }
    // goals
    const goalIn = () => {
        const r = rnd();
        if (r < 0.45) { const g = { v: 1, type: 'reach', offset: [rf(-70, 70), rf(-70, 70)].map((x) => Math.round(x * 4) / 4) }; if (rnd() < 0.3) g.tolerance = pick([0.4, 0.5, 1, 2.5, 5, 6]); if (rnd() < 0.3) g.max_steps = pick([0, 1, 150, 2000, 2001, 7.5]); return g; }
        if (r < 0.9) { const g = { v: 1, type: 'collect', item: pick([...G.ITEMS, 'netherite_block']), count: pick([0, 1, 2, 8, 9, 1.5]) }; if (rnd() < 0.2) g.max_steps = pick([1, 300]); return g; }
        return pick([null, [], 7, 'x', { v: 2, type: 'reach', offset: [1, 1] }, { v: 1, type: 'fly' }, { v: 1 }, { v: 1, type: 'reach', offset: [1, 1], extra: 1 }, { v: 1, type: 'reach', offset: [1] }, { v: 1, type: 'collect', count: 1 }]);
    };
    for (let i = 0; i < 400; i++) {
        const g = goalIn();
        let goal = null, err = null;
        try { goal = G.validateGoal(g); } catch (e) { err = e.message; }
        const line = { t: 'goal', g, goal, err };
        if (goal) {
            const pos = { x: rf(-30, 30), y: rf(60, 70), z: rf(-30, 30) }, origin = { x: rf(-30, 30), y: rf(60, 70), z: rf(-30, 30) };
            line.pos = pos; line.origin = origin; line.enc = G.encodeGoal(goal, pos, origin);
            const snaps = [];
            let prev = null;
            for (let k = 0; k < 6; k++) {
                const inv = {};
                if (rnd() < 0.7) inv[pick(G.ITEMS)] = ri(0, 9);
                if (rnd() < 0.5) inv[goal.item || 'oak_log'] = ri(0, 9);
                const snap = { pos: { x: rf(-30, 30), y: rf(59, 72), z: rf(-30, 30) }, origin, inv, dead: rnd() < 0.05 };
                snaps.push({ snap, prev: !!prev, r: G.assess(goal, snap, prev) });
                prev = snap;
            }
            line.snaps = snaps;
        }
        lines.push(line);
    }
    // reward v6 on random event sequences
    const entityNames = ['zombie', 'skeleton', 'cow', 'creeper', 'pig', 'minecraft:spider'];
    const any = CR.LIST.entries.flatMap((e) => (e.any || []).map((n) => [e.stat, n]));
    const ev = () => {
        const r = rnd();
        if (r < 0.15) return { type: 'dawn', slept: rnd() < 0.4 };
        if (r < 0.22) return { type: 'death' };
        if (r < 0.35) return { type: 'failed', reason: pick(['unreachable', 'died', 'stuck', 'timeout', 'target_lost', 'cancelled', 'invalid_args', 'missing_tool']) };
        if (r < 0.45) return { type: 'killed', entity: `minecraft:${pick(entityNames).replace('minecraft:', '')}`, n: ri(0, 3) };
        if (r < 0.5) return { type: 'advancement', id: 'minecraft:story/mine_stone' };
        const [stat, name] = rnd() < 0.8 ? pick(any) : [pick(['mined', 'crafted', 'used', 'picked_up']), pick(['dirt', 'stone', 'oak_button'])];
        if (stat === 'mined') return { type: 'mined', block: `minecraft:${name}`, n: ri(0, 4) };
        if (stat === 'killed') return { type: 'killed', entity: `minecraft:${name}`, n: ri(1, 2) };
        return { type: 'stat', stat: `minecraft:${stat}`, name: rnd() < 0.8 ? `minecraft:${name}` : name, n: ri(0, 5) };
    };
    for (let i = 0; i < 60; i++) {
        const r = new CR.CrafterReward(), steps = [];
        for (let k = 0; k < 30; k++) {
            const reset = rnd() < 0.05;
            if (reset) r.newEpisode();
            const evs = Array.from({ length: ri(0, 4) }, ev);
            const sc = r.score(evs);
            steps.push({ reset, evs, sc, progress: r.progress(), days: r.days, slept: r.slept, deaths: r.deaths, done: [...r.done], kills: [...r.kills], stage: CR.stageReward(sc.terms, 'days'), doc: CR.stageReward(sc.terms, 'doc') });
        }
        lines.push({ t: 'reward', steps });
    }
    lines.push({ t: 'tables', table: CR.TABLE, list: CR.LIST, terms: CR.TERMS, milestones: CR.MILESTONES, dim: CR.PROGRESS_DIM });
    // categories of every state, specs and vocabulary
    const n = registry.blocksArray.reduce((m, b) => Math.max(m, b.maxStateId + 1), 0), cats = [];
    for (let s = 0; s < n; s++) { let b = null; try { b = Block.fromStateId(s, 0); } catch (_) { /* none */ } cats.push(O.categoryOf(b && b.name ? b : null)); }
    lines.push({ t: 'cats', cats });
    const voc = S.vocab(registry, null);
    lines.push({ t: 'specs', obs: O.obsSpec(), skill: S.obsSpec(voc.entities.length), voc, reasons: S.REASON_LIST, cmds: S.CMDS, K: S.K });
    const names = registry.itemsArray.map((i) => i.name);
    lines.push({ t: 'locale', sorted: names.slice().sort((a, b) => a.localeCompare(b)) });
    // numbers as JSON.stringify writes them, Math.log1p
    const nums = [];
    for (let i = 0; i < 3000; i++) {
        const e = ri(-12, 24), m = rf(-1, 1);
        const x = pick([m * 10 ** e, Math.round(m * 1e4) / 1e4, ri(-1e6, 1e6) / 1e4, m, (m * 1e4) / 1e4]);
        nums.push([x, JSON.stringify(x), Math.log1p(Math.abs(x)), Math.round(x * 1e4) / 1e4]);
    }
    for (let st = 0; st < 2000; st++) nums.push([st, JSON.stringify(st), Math.log1p(st), Math.round(Math.log1p(st) / 10 * 1e4) / 1e4]);
    lines.push({ t: 'nums', nums });
    // run_env: mulberry32 and goal sampling
    for (const sd of [0, 1, 5, 123456]) for (const ep of [0, 1, 7]) {
        const o = RE.parseArgs(['--run-id', 'r', '--sample', pick(['reach', 'collect']), '--seed', String(sd)]);
        const rng = RE.mulberry32((sd * 1000003 + ep) >>> 0);
        const draws = [rng(), rng(), rng()];
        const rng2 = RE.mulberry32((sd * 1000003 + ep) >>> 0);
        lines.push({ t: 'mulberry', a: (sd * 1000003 + ep) >>> 0, draws, sample: o.sample, goal: RE.goalFor(o, rng2, ep), heading: Math.floor(rng2() * 8) * 45 });
    }
    gz(path.join(out, 'rl_pure.jsonl.gz'), lines);
}

// ---- corpus

function revive(k, v) {
    if (v && typeof v === 'object' && !Array.isArray(v)) {
        const ks = Object.keys(v);
        if (ks.length === 1) {
            if (ks[0] === '$b') return Buffer.from(v.$b, 'base64');
            if (ks[0] === '$i') return BigInt(v.$i);
            if (ks[0] === '$f') return v.$f === '-0' ? -0 : Number(v.$f);
        }
    }
    return v;
}
function i64([hi, lo]) {
    const b = Buffer.alloc(8);
    b.writeInt32BE(hi, 0); b.writeInt32BE(lo, 4);
    return require('protodef/src/datatypes/numeric').i64[0](b, 0).value;
}
function* readLines(file) {
    const raw = zlib.gunzipSync(fs.readFileSync(file)).toString('utf8');
    let i = 0;
    while (i < raw.length) {
        let j = raw.indexOf('\n', i);
        if (j < 0) j = raw.length;
        if (j > i) yield raw.slice(i, j);
        i = j + 1;
    }
}

const POOL = ['oak_log', 'oak_planks', 'stick', 'cobblestone', 'coal', 'raw_iron', 'iron_ingot', 'crafting_table', 'furnace', 'wooden_pickaxe',
    'stone_pickaxe', 'iron_pickaxe', 'apple', 'bread', 'cooked_beef', 'beef', 'iron_chestplate', 'leather_boots', 'white_bed', 'torch', 'sand',
    'dirt', 'iron_nugget', 'diamond', 'birch_log', 'spruce_planks', 'gold_ingot', 'string', 'white_wool', 'flint'];

async function one(file, out, every, max) {
    process.env.CORE_RUST = process.env.CORE_RUST || '0';
    const mc = require('minecraft-protocol');
    const mineflayer = require('mineflayer');
    const O = require(path.join(ROOT, 'src/rl/observation.js'));
    const G = require(path.join(ROOT, 'src/rl/goal.js'));
    const S = require(path.join(ROOT, 'src/rl/skill_space.js'));
    const CR = require(path.join(ROOT, 'src/rl/crafter_reward.js'));
    const { Vec3 } = require('vec3');
    seed = 0x5eed ^ path.basename(file).split('').reduce((h, c) => (h * 31 + c.charCodeAt(0)) | 0, 7);
    const it = readLines(file);
    const hello = JSON.parse(it.next().value, revive);
    if (!(hello.format >= 3)) { console.log(`${file}: FORMAT ${hello.format}, skipped`); process.exit(0); }
    process.env.GAME_SPEED = String(hello.speed || 1);
    const ts = require(path.join(ROOT, 'src/transport/time_scale.js'));
    ts.fromEnv();
    const client = new mc.Client(false, VERSION);
    client.write = () => {};
    client.writeRaw = () => {};
    client.end = () => {};
    const opts = { version: VERSION, username: hello.username };
    require('minecraft-protocol/src/client/play')(client, opts);
    require('minecraft-protocol/src/client/pluginChannels')(client, opts);
    const bot = mineflayer.createBot({ client, version: VERSION, username: hello.username, physicsEnabled: false, hideErrors: true, logErrors: false, ...ts.botOptions() });
    ts.follow(bot);
    await new Promise((r) => bot.once('inject_allowed', () => setImmediate(r)));
    bot.physicsEnabled = false;
    bot.on('error', () => {});
    const Item = require('prismarine-item')(bot.registry);
    const voc = S.vocab(bot.registry, null);
    const space = new S.SkillSpace(bot, voc);
    // the damage log and the progress tracker on the same stream (no statistics: the recorded bots never asked); physics ticks are counted
    // from the tick lines (physics is off here)
    const { DamageLog } = require(path.join(ROOT, 'src/rl/damage_log.js'));
    const { ProgressTracker } = require(path.join(ROOT, 'src/rl/progress.js'));
    const dmg = new DamageLog(bot), tracker = new ProgressTracker(bot);
    const { performance } = require('perf_hooks');
    const lines = [{ e: 'fixture', source: `${path.basename(path.dirname(file))}/${path.basename(file)}`, every, version: VERSION, generator: 'scripts/bot/rl_fixtures.js',
        mineflayer: require('mineflayer/package.json').version }];
    let line = 1, ticks = 0, rows = null, samples = 0, errors = 0;
    const bench = { obs: 0, sk: 0, n: 0 };
    const setRows = (rs) => {
        for (let i = 0; i < bot.inventory.slots.length; i++) bot.inventory.slots[i] = null;
        for (const [i, name, count] of rs) { const d = bot.registry.itemsByName[name]; if (d) bot.inventory.slots[i] = new Item(d.id, count); }
    };
    const randomInputs = () => {
        const goal = G.validateGoal(rnd() < 0.5 ? { v: 1, type: 'reach', offset: [ri(-20, 20), ri(-20, 20)] } : { v: 1, type: 'collect', item: pick(G.ITEMS), count: ri(1, 8), max_steps: ri(1, 400) });
        const p = bot.entity.position;
        const ep = { goal, origin: { x: p.x + rf(-10, 10), y: p.y + rf(-3, 3), z: p.z + rf(-10, 10) }, step: ri(0, goal.max_steps) };
        const progress = Array.from({ length: CR.PROGRESS_DIM }, () => pick([0, 0, 1, rnd()]));
        const last = { reason: pick(['ok', 'unreachable', 'stuck', 'nonsense', 'precondition_failed', 'cancelled']), ticks: pick([1, ri(1, 400), rf(0, 50)]) };
        const killed = new Map();
        for (let k = ri(0, 3); k > 0; k--) killed.set(pick(['zombie', 'cow', 'iron_golem', 'nothing', 'skeleton']), ri(1, 90));
        const clock = { frac: rf(-0.2, 1.3), step: ri(0, 3000), tod: rnd() };
        return { ep, sp: { progress, last, killed: [...killed], clock } };
    };
    const observe = (inp) => {
        const t0 = performance.now();
        const o = O.observe(bot, inp.ep);
        const t1 = performance.now();
        const sk = space.observe(inp.sp.progress, inp.sp.last, new Map(inp.sp.killed), inp.sp.clock);
        const t2 = performance.now();
        bench.obs += t1 - t0; bench.sk += t2 - t1; bench.n++;
        const cur = bot.blockAtCursor(5);
        return { obs: o, sk, cands: space.cands.map((c) => [c.cmd, c.args, c.item, c.ent, c.feat]), nodes: space.lastNodes ? space.lastNodes.length : null,
            nodesFirst: (space.lastNodes || []).slice(0, 50).map((n) => [n[0], n[1], n[2]]),
            cursor: cur ? [cur.position.x, cur.position.y, cur.position.z, cur.face, cur.intersect.x, cur.intersect.y, cur.intersect.z] : null };
    };
    for (const l of it) {
        line++;
        if (max && samples >= max) break;
        const j = JSON.parse(l, revive);
        if (j.e === 'in') {
            const meta = { name: j.n, state: j.s };
            if (j.n === 'player_chat') for (const f of ['timestamp', 'salt']) if (Array.isArray(j.o[f])) j.o[f] = i64(j.o[f]);
            try { client.emit('packet', j.o, meta, Buffer.alloc(0), Buffer.alloc(0)); client.emit(j.n, j.o, meta); } catch (_) { errors++; }
        } else if (j.e === 'tick') {
            ticks++;
            dmg.tick++;
            if (j.rows) rows = j.rows;
            // the body follows the recording at every tick (physics is off here): what the damage log reads between samples
            if (bot.entity) bot.entity.position = new Vec3(j.st.pos[0], j.st.pos[1], j.st.pos[2]);
            if (ticks % every !== 0 || !bot.entity) continue;
            const st = j.st;
            const e = bot.entity;
            e.position = new Vec3(st.pos[0], st.pos[1], st.pos[2]);
            e.velocity = new Vec3(st.vel[0], st.vel[1], st.vel[2]);
            e.yaw = j.yaw; e.pitch = j.pitch;
            e.onGround = !!st.onGround; e.isInWater = !!st.isInWater; e.isInLava = !!st.isInLava;
            bot.quickBarSlot = st.quickBarSlot;
            if (rows) setRows(rows);
            const inp = randomInputs();
            let rec;
            try { rec = observe(inp); } catch (err) { errors++; console.error(`line ${line}: ${err && err.stack}`); continue; }
            // a generated state at the same moment: a reachable cell (or a small offset), a random look, items put into the pack
            const nodes = space.lastNodes || [];
            const cell = nodes.length ? pick(nodes) : null;
            const pos = cell ? [cell[0] + 0.5, cell[1], cell[2] + 0.5] : [st.pos[0] + rf(-1, 1), st.pos[1], st.pos[2] + rf(-1, 1)];
            const yaw = pick([0, rf(-Math.PI, Math.PI), rf(-7, 7)]), pitch = pick([0, rf(-Math.PI / 2, Math.PI / 2)]);
            const slots = [];
            for (let k = ri(0, 6); k > 0; k--) slots.push([ri(9, 44), pick(POOL), ri(1, 64)]);
            if (rnd() < 0.3) slots.push([pick([5, 6, 7, 8]), pick(['iron_helmet', 'leather_boots', 'iron_chestplate']), 1]);
            e.position = new Vec3(...pos); e.yaw = yaw; e.pitch = pitch;
            for (const [i, name, count] of slots) bot.inventory.slots[i] = new Item(bot.registry.itemsByName[name].id, count);
            const inp2 = randomInputs();
            let gen;
            try { gen = observe(inp2); } catch (err) { errors++; console.error(`line ${line} (gen): ${err && err.stack}`); continue; }
            // run_skill_env.js's site checks and describe() at the recorded cell
            const RS = require(path.join(ROOT, 'src/rl/run_skill_env.js'));
            const W = require(path.join(ROOT, 'src/skills/world.js'));
            const fw = W.fromBot(bot), fc = [Math.floor(st.pos[0]), Math.floor(st.pos[1]), Math.floor(st.pos[2])];
            const site = { logs: RS.countLogs(fw, fc[0], fc[1], fc[2]), cell: RS.groundCell(fw, fc[0], fc[1], fc[2]), labels: space.cands.map((c) => RS.describe(bot, c)) };
            lines.push({ e: 'sample', k: j.k, line, site, dmg: dmg.take(), prog: tracker.pending.splice(0), rec: { ...inp, ...rec }, gen: { pos, yaw, pitch, slots, ...inp2, ...gen } });
            samples++;
        }
    }
    lines.push({ e: 'summary', lines: line, ticks, samples, errors, bench, advErrors: tracker.advErrors });
    gz(out, lines);
    process.exit(errors ? 1 : 0);
}

async function corpusAll(root, outDir, every, max, jobs, files) {
    let next = 0, failed = 0;
    const worker = async () => {
        while (next < files.length) {
            const f = path.join(root, files[next++]);
            const out = path.join(outDir, `${path.basename(path.dirname(f))}__${path.basename(f).replace(/\.evl\.gz$/, '')}.rl.jsonl.gz`);
            const code = await new Promise((r) => { const p = spawn(process.execPath, ['--max-old-space-size=6144', __filename, '--one', f, out, String(every), String(max)], { stdio: 'inherit' }); p.on('close', r); });
            if (code !== 0) { failed++; console.error(`FAILED ${f}: exit ${code}`); }
        }
    };
    await Promise.all(Array.from({ length: jobs }, worker));
    console.log(`rl fixtures: ${files.length} files, ${failed} failed -> ${outDir}`);
    process.exit(failed ? 1 : 0);
}

const a = process.argv.slice(2);
const flag = (n, d) => { const i = a.indexOf(n); if (i < 0) return d; const v = a[i + 1]; a.splice(i, 2); return v; };
if (a[0] === '--one') one(a[1], a[2], Number(a[3]) || 200, Number(a[4]) || 0).catch((e) => { console.error(e && e.stack); process.exit(1); });
else if (a[0] === '--pure') { a.shift(); pure(path.resolve(flag('--out', 'rust/aipbot/tests/fixtures'))); }
else if (a[0] === '--corpus') {
    a.shift();
    const every = Number(flag('--every', 200)), max = Number(flag('--max', 0)), jobs = Number(flag('--jobs', 4));
    if (a.length < 3) { console.error('usage: rl_fixtures.js --corpus <corpus root> <out dir> [--every N] [--max N] [--jobs N] run/file.evl.gz ...'); process.exit(2); }
    corpusAll(a[0], a[1], every, max, jobs, a.slice(2)).catch((e) => { console.error(e && e.stack); process.exit(1); });
} else { console.error('usage: rl_fixtures.js --pure | --corpus ...'); process.exit(2); }
