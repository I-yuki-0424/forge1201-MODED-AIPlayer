'use strict';
// The work service over the Rust bot host (src/work/service/remote.js, BOT_RUNTIME=rust; docs/proposed/bot-rust/service.md) against a FAKE host on a unix socket:
// the protocol (v, ids, answers, events), the mirror the harness reads synchronously (svc.bots records, rec.bot.entity.position, inventory, rec.cmd, deaths),
// cancel through `rec.cmd.cancel.cancelled = true`, settings writes, sites checked locally and rolled back on the host's refusal, temps, not-ported members (501),
// stop, and the runtime switch in service/index.js.
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), net = require('net');
const { execFileSync } = require('child_process');
const { RemoteWorkService } = require('../src/work/service/remote');

setTimeout(() => { console.error('test watchdog: still running after 40 s'); process.exit(2); }, 40000).unref();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(f, ms = 3000) { const t0 = Date.now(); while (!f()) { if (Date.now() - t0 > ms) throw new Error('timed out'); await sleep(10); } }

function fakeHost(sock) {
    const seen = [], clients = [];
    const raw = (name, o = {}) => ({ spawnPoint: [8, 70, -2], name, state: 'online', alive: true, pos: [10.5, 64, -3.25], vel: [0, -0.08, 0], yaw: 1, pitch: 0, onGround: true, health: 20, food: 18, foodSaturation: 5, dim: 'minecraft:overworld', dimension: 'overworld', gameMode: 'survival', minY: -64, height: 384, age: 1200, timeOfDay: 6000, quickBar: 0, items: [[36, 'diamond_pickaxe', 1, 5, 1561], [10, 'pumpkin', 64, 0, null]], ticks: 40, deaths: 0, ...o });
    const view = (name, o = {}) => ({ name, state: 'online', dim: 'overworld', job: null, working: false, retired: null, error: null, cmd: null, pos: { x: 10.5, y: 64, z: -3.3 }, health: 20, food: 18, pickaxes: 1, free: 35, tools: [], script: null, routine: null, phase: null, act: null, problem: null, inPit: false, reflex: null, moved: null, ...o });
    const push = (ev, d) => { for (const c of clients) c.write(JSON.stringify({ ev, d }) + '\n'); };
    const H = { seen, push, raw, view, refuseSite: null };
    H.server = net.createServer((c) => {
        clients.push(c); let buf = '';
        c.write('this is not json\n');                                      // a broken line from the host is ignored
        c.on('data', (d) => {
            buf += d; let k;
            while ((k = buf.indexOf('\n')) >= 0) {
                const q = JSON.parse(buf.slice(0, k)); buf = buf.slice(k + 1); seen.push(q);
                assert.strictEqual(q.v, 1, 'every request carries the protocol version'); assert.ok(Number.isInteger(q.id) && q.id > 0);
                const ok = (r) => c.write(JSON.stringify({ id: q.id, ok: true, r }) + '\n');
                const no = (code, msg, status) => c.write(JSON.stringify({ id: q.id, ok: false, err: { code, msg, status } }) + '\n');
                const a = q.a || {};
                if (q.m === 'hello') ok({ v: 1, runtime: 'rust', settings: { teleport: 'off', tempBlock: '' }, sites: [{ name: 'home', x: 1, y: 2, z: 3, purpose: 'tools', tags: ['tools'] }], notPorted: ['create_pit'] });
                else if (q.m === 'add_bot') { ok(view(a.name, { state: 'connecting', pos: null })); setTimeout(() => push('views', { t: Date.now(), bots: [{ view: view(a.name), raw: raw(a.name) }] }), 30); }
                else if (q.m === 'run_command') {
                    if (a.command === 'journey') { no('not_ported', 'journey is not ported', 501); continue; }
                    const cmd = { id: 7, name: a.command, status: 'running', since: Date.now(), result: null, progress: null };
                    ok({ started: a.bots, refused: [], cmds: Object.fromEntries(a.bots.map((n) => [n, cmd])) });
                    setTimeout(() => push('cmd', { name: a.bots[0], cmd: { ...cmd, status: 'ok', result: { ok: true, reason: null, detail: '{}', ms: 120 } }, ticks: 3 }), 80);
                } else if (q.m === 'cancel' && H.hang && q.a.id === H.hang) { ok({ cancelled: true }); push('script', { name: q.a.name, id: H.hang, result: { ok: false, ended: 'cancelled', steps: 1, log: [], reason: 'cancelled' } }); H.hang = null; H.hung = true; }
                else if (q.m === 'cancel') ok({ cancelled: true });
                else if (q.m === 'set_settings') { if (a.teleport === 'anywhere') no('invalid', 'teleport: one of off, near, any', 400); else { ok({ teleport: 'off', ...a }); push('settings', { teleport: 'off', tempBlock: '', ...a }); } }
                else if (q.m === 'add_site') { if (H.refuseSite === a.site.name) no('invalid', 'there is nothing at 5 64 5 (air)', 400); else ok(a.site); }
                else if (q.m === 'remove_site' || q.m === 'remove_bot') ok({ ok: true });
                else if (q.m === 'list_sites') ok({ sites: [] });
                else if (q.m === 'temps') ok({ size: 1, converted: 0, list: [{ dim: 'overworld', x: 1, y: 2, z: 3, item: 'pumpkin', kind: 'pillar', by: 'Rem_1', at: 1 }] });
                else if (q.m === 'temps_sample') ok({ seconds: 0, samples: 1, by: {}, how: {}, cellBound: 0 });
                else if (q.m === 'block_at') ok(a.y < 0 ? null : 'stone');
                else if (q.m === 'bot_detail') ok({ ...view(a.name), held: { id: 'diamond_pickaxe', count: 1 } });
                else if (q.m === 'run_script') {
                    H.script = a; const id = 41;
                    ok({ id });
                    if (a.script.name === 'hang') { H.hang = id; continue; }
                    // the outcome may come in the same chunk as the answer: the proxy keeps it for its waiter
                    push('script', { name: a.name, id, result: { ok: true, ended: 'ok', steps: a.script.steps.length, log: ['took torch from ci-free'] } });
                } else if (q.m === 'create_construct') {
                    H.construct = a; const f = path.join(H.dataDir, 'jobs', a.file);
                    if (!/^[\w.-]+\.litematic$/.test(a.file) || !fs.existsSync(f)) no('not_found', `no file jobs/${a.file}`, 404);
                    else { H.bytes = fs.readFileSync(f); ok({ id: 'j3', kind: 'construct', name: a.name || 'litematic', state: 'running', bots: a.bots, progress: { total: 10, done: 0 } }); }
                } else if (q.m === 'build_from') {
                    H.build = a; const f = path.join(H.dataDir, 'jobs', a.file);
                    if (!/^[\w.-]+\.nbt$/.test(a.file) || !fs.existsSync(f)) no('not_found', `no file jobs/${a.file}`, 404);
                    else { H.nbt = fs.readFileSync(f); ok({ id: 'j4', kind: 'build', name: a.name || 'build', state: 'running', bots: a.bots, progress: { total: 3, done: 0 } }); setTimeout(() => push('job', { id: 'j4', kind: 'build', state: 'finished', bots: a.bots }), 20); }
                } else if (q.m === 'create_pit') {
                    H.pit = a;
                    if (!a.box || !Number.isInteger(a.box.x0)) no('invalid', 'x0 must be an integer', 400);
                    else { const v = { id: 'j5', kind: 'pit', name: a.name || 'pit 16x16x8', state: a.start ? 'running' : 'ready', bots: a.bots || [], progress: { total: 64, done: 0, finished: false } }; ok(v); setTimeout(() => push('views', { t: Date.now(), bots: [], jobs: [{ ...v, state: 'running', progress: { total: 64, done: 3, finished: false } }] }), 30); }
                } else if (q.m === 'start_job') ok({ id: a.id, kind: 'pit', state: 'running' });
                else if (q.m === 'job_detail') {
                    H.details = (H.details || 0) + 1; H.detailArgs = (H.detailArgs || []).concat([a]);
                    if (a.id !== 'j3') no('not_found', `no construct job ${a.id}`, 404);
                    else if (JSON.stringify(a).length > 4096) no('invalid_args', 'args: too large', 400);
                    else ok({ id: 'j3', kind: 'construct', state: 'running', history: [], parked: [], stats: {}, ...(a.build ? { build: { open: 2, ...(a.cells ? { classified: a.cells.map(([x, y, z]) => ({ cause: 'c', why: `at ${x},${y},${z}` })) } : {}) } } : {}) });
                } else if (q.m === 'pause_job') { H.pause_job = a.id; ok({ id: a.id, kind: a.id === 'j5' ? 'pit' : 'construct', state: 'paused' }); }
                else if (q.m === 'cancel_job' || q.m === 'wrap_job') { H[q.m] = a.id; ok({ ok: true }); }
                else if (q.m === 'stop') { ok({ ok: true }); setTimeout(() => c.end(), 10); }
                else if (q.m === 'restore') no('conflict', 'restore runs once, before any bot', 409);
                else if (q.m === 'save') ok({ ok: true });
                else no('bad_request', `unknown method ${q.m}`, 400);
            }
        });
    });
    return new Promise((r) => H.server.listen(sock, () => r(H)));
}

(async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'remote-')), sock = path.join(dir, 'h.sock');
    const H = await fakeHost(sock);
    H.dataDir = path.join(dir, 'data');
    const svc = new RemoteWorkService({ dataDir: path.join(dir, 'data'), socket: sock, host: 'mc', port: 25565, maxBots: 4 });

    // addBot is synchronous as in JS (checked here first), then the host's view arrives
    const v0 = svc.addBot('Rem_1');
    assert.strictEqual(v0.state, 'connecting');
    assert.throws(() => svc.addBot('x'), /3-16/); assert.throws(() => svc.addBot('Rem_1'), /exists/);
    await svc.ready;
    assert.strictEqual(svc.settings.teleport, 'off', 'settings from hello');
    assert.ok(svc.sites.get('home'), 'sites from hello');
    await until(() => svc.status().bots.every((b) => b.state === 'online'));
    const rec = svc.bots.get('Rem_1'), bot = rec.bot;
    assert.deepStrictEqual([bot.entity.position.x, bot.entity.position.y, bot.entity.position.z], [10.5, 64, -3.25]);
    assert.ok(typeof bot.entity.position.floored === 'function', 'a Vec3');
    assert.strictEqual(bot.game.dimension, 'minecraft:overworld'); assert.strictEqual(bot.time.age, 1200); assert.strictEqual(bot.health, 20);
    assert.strictEqual(bot.heldItem.name, 'diamond_pickaxe'); assert.strictEqual(bot.heldItem.durabilityUsed, 5);
    assert.deepStrictEqual(bot.inventory.items().map((i) => i.name), ['pumpkin', 'diamond_pickaxe'], 'items() is slots 9..44 in slot order');
    assert.strictEqual(bot.inventory.emptySlotCount(), 34);
    assert.throws(() => bot.blockAt({ x: 0, y: 0, z: 0 }), (e) => e.status === 501 && /blockAt/.test(e.message));
    // a held position keeps its values (a new object per snapshot, as prismarine-physics)
    const held = bot.entity.position;
    let deaths = 0; bot.on('death', () => deaths++);
    H.push('views', { bots: [{ view: H.view('Rem_1'), raw: H.raw('Rem_1', { pos: [11, 64, -3], deaths: 1 }) }] });
    await until(() => bot.entity.position.x === 11);
    assert.strictEqual(held.x, 10.5); assert.strictEqual(deaths, 1, 'a death in the snapshot is the bot\'s death event');

    // runCommand: the command is in the mirror (running) when it resolves; the host's cmd event ends it
    const r = await svc.runCommand({ bots: ['Rem_1'], command: 'mine', args: { x: 1, y: 2, z: 3 } });
    assert.deepStrictEqual(r, { started: ['Rem_1'], refused: [] });
    assert.strictEqual(rec.cmd.status, 'running'); assert.deepStrictEqual(rec.cmd.args, { x: 1, y: 2, z: 3 });
    await until(() => rec.cmd.status === 'ok');
    assert.deepStrictEqual(rec.cmd.result, { ok: true, reason: null, detail: '{}', ms: 120 });
    await assert.rejects(svc.runCommand({ bots: ['Rem_1'], command: 'journey', args: { x: 1, z: 2 } }), (e) => e.status === 501 && e.code === 'not_ported');
    // cancel as the harness does it
    await svc.runCommand({ bots: ['Rem_1'], command: 'move_to', args: { x: 1, y: 2, z: 3 } });
    rec.cmd.cancel.cancelled = true; rec.cmd.cancel.cancelled = true;
    await until(() => H.seen.some((q) => q.m === 'cancel'));
    await sleep(50);
    assert.strictEqual(H.seen.filter((q) => q.m === 'cancel').length, 1, 'one cancel request');
    assert.deepStrictEqual(H.seen.find((q) => q.m === 'cancel').a, { name: 'Rem_1', id: 7 });

    // settings: a write to a key is sent; a refusal becomes a note
    svc.settings.tempBlock = 'pumpkin';
    await until(() => H.seen.some((q) => q.m === 'set_settings' && q.a.tempBlock === 'pumpkin'));
    svc.settings.teleport = 'anywhere';
    await until(() => svc.log.some((e) => /teleport refused/.test(e.msg)));
    const s = await svc.setSettings({ reflex: false }); assert.strictEqual(s.reflex, false);

    // sites: the same rules here at once (sync, as JS), the host's refusal takes it back
    assert.throws(() => svc.addSite({ name: 'Bad Name', x: 1, y: 2, z: 3, purpose: 'tools' }), /site name/);
    svc.addSite({ name: 'ci-free', x: 4, y: 64, z: 4, purpose: 'free' });
    assert.ok(svc.sites.get('ci-free'));
    H.refuseSite = 'ci-air';
    svc.addSite({ name: 'ci-air', x: 5, y: 64, z: 5, purpose: 'free' });
    await until(() => !svc.sites.get('ci-air'));
    assert.ok(svc.log.some((e) => /nothing at/.test(e.msg)));
    assert.deepStrictEqual(svc.removeSite('ci-free'), { ok: true });

    // temps mirror, sample, block reads, detail
    await svc.temps.refresh();
    assert.strictEqual(svc.temps.size, 1); assert.strictEqual(svc.temps.list((q) => q.by === 'Rem_1').length, 1); assert.deepStrictEqual(svc.temps.counts(), { pillar: 1 });
    svc.temps.sample(1); await until(() => svc.temps.over && svc.temps.over.samples === 1);
    assert.strictEqual(await svc.blockAt(0, 64, 0), 'stone'); assert.strictEqual(await svc.blockAt(0, -70, 0), null);
    assert.strictEqual((await svc.botDetail('Rem_1')).held.id, 'diamond_pickaxe');

    // the work layer is not ported: every such member says so (501), the jobs map is empty
    // the work env: scripts run in the host (script.js runScript -> env.runRemote -> run_script), with the env's sites and policy as plain data
    const scriptLib = require('../src/work/bot/script'), rec1 = svc.bots.get('Rem_1');
    assert.deepStrictEqual([rec1.bot.spawnPoint.x, rec1.bot.spawnPoint.y, rec1.bot.spawnPoint.z], [8, 70, -2], 'bot.spawnPoint is mirrored');
    const cancel = { cancelled: false }, env = svc.envFactory(rec1.bot, cancel);
    svc.addSite({ name: 'ci-ore', x: 3, y: 64, z: -2, purpose: 'ore' });
    const senv = Object.assign(Object.create(env), { sites: svc.sites, policy: svc._pitPolicy(null) });
    const out = await scriptLib.runScript(scriptLib.validate({ name: 'ci-store', steps: [{ put_away: true }, { return: 'ok' }] }), senv, { cancel });
    assert.deepStrictEqual(out, { ok: true, ended: 'ok', steps: 2, log: ['took torch from ci-free'] });
    assert.strictEqual(H.script.name, 'Rem_1'); assert.deepStrictEqual(H.script.script.steps, [{ put_away: true }, { return: 'ok' }]);
    assert.strictEqual(H.script.policy.freeLow, 6); assert.strictEqual(H.script.policy.discardWorn, true, 'functions of the policy are read'); assert.ok(!('sites' in H.script.policy));
    assert.ok(H.script.sites.list.some((x) => x.name === 'ci-ore' && x.purpose === 'ore')); assert.strictEqual(H.script.sites.reach, svc.sites.reach);
    // a cancel set by the caller reaches the host once; the script ends cancelled
    const c2 = { cancelled: false }, p2 = scriptLib.runScript(scriptLib.validate({ name: 'hang', steps: [{ put_away: true }] }), Object.assign(Object.create(svc.envFactory(rec1.bot, c2)), { sites: svc.sites, policy: null }), { cancel: c2 });
    await until(() => H.hang); c2.cancelled = true;
    const r2 = await p2; assert.strictEqual(r2.ended, 'cancelled'); assert.strictEqual(H.seen.filter((q) => q.m === 'cancel' && q.a.id === 41).length, 1);
    assert.throws(() => env.exec('mine', {}), (e) => e.status === 501);
    assert.throws(() => svc.envFactory({ username: 'Nobody' }), (e) => e.status === 404);

    for (const m of ['createBuild', 'runScript', 'stageMaterials', 'repairJob']) assert.throws(() => svc[m]({}), (e) => e.status === 501, m);
    assert.strictEqual(svc.jobs.size, 0);
    // the pit job through the host (rust/aipbot/src/host/service/pit.rs): the spec's closed keys go over, the view comes back and is pushed again with the views
    await assert.rejects(svc.createPit({ box: { x0: 0, z0: 0, x1: 15, z1: 15, top: 70, bottom: 63 }, range: { from: 1, to: 2 } }), (e) => e.status === 400 && /range/.test(e.message));
    const pv = await svc.createPit({ box: { x0: 0, z0: 0, x1: 15, z1: 15, top: 70, bottom: 63 }, bots: ['Rem_1'], start: true, plants: true, method: undefined, extra: 1 });
    assert.strictEqual(pv.id, 'j5'); assert.deepStrictEqual(Object.keys(H.pit), ['box', 'bots', 'start', 'plants'], 'only the closed keys, undefined left out');
    assert.strictEqual(svc._jobView(svc.jobs.get('j5')), svc.jobs.get('j5'));
    await until(() => svc.jobs.get('j5').progress.done === 3);
    assert.strictEqual((await svc.pauseJob('j5')).state, 'paused'); assert.strictEqual(svc.jobs.get('j5').state, 'paused');
    assert.strictEqual((await svc.startJob('j5')).state, 'running');
    await assert.rejects(svc.createPit({ box: { x0: 0.5 } }), (e) => e.status === 400);
    svc.jobs.clear();
    // the construct job through the host: the bytes go to the data dir's jobs/ (the host reads the file by name), the view into `jobs`
    await assert.rejects(svc.createConstruct({ file: 'x', placement: { pos: { x: 1, y: 2, z: 3 } }, bots: ['Rem_1'] }), (e) => e.status === 400 && /spec.file/.test(e.message));
    await assert.rejects(svc.createConstruct({ file: Buffer.from('L'), placement: { pos: { x: 1.5, y: 2, z: 3 } }, bots: ['Rem_1'] }), (e) => e.status === 400 && /placement/.test(e.message));
    await assert.rejects(svc.createConstruct({ file: Buffer.from('L'), placement: { pos: { x: 1, y: 2, z: 3 } } }), (e) => e.status === 400 && /bots/.test(e.message));
    const bytes = Buffer.from([0x1f, 0x8b, 1, 2, 3]);
    const jv = await svc.createConstruct({ file: bytes, placement: { pos: { x: 1, y: 64, z: -3 }, rotation: 'CLOCKWISE_90' }, bots: ['Rem_1'], name: 'farm <2>' });
    assert.strictEqual(jv.id, 'j3'); assert.ok(H.bytes.equals(bytes), 'the host read the bytes the proxy wrote');
    assert.deepStrictEqual(H.construct.placement, { pos: { x: 1, y: 64, z: -3 }, rotation: 'CLOCKWISE_90', mirror: 'NONE' }); assert.strictEqual(H.construct.name, 'farm 2');
    assert.ok(/^c\d+-1\.litematic$/.test(H.construct.file)); assert.ok(!('file' in H.construct && Buffer.isBuffer(H.construct.file)));
    assert.strictEqual(svc.jobs.get('j3').state, 'running'); assert.strictEqual(svc.status().jobs.length, 1);
    assert.strictEqual((await svc.jobDetail('j3')).kind, 'construct');
    await assert.rejects(svc.jobDetail('j9'), (e) => e.status === 404);
    await svc.wrapJob('j3'); assert.strictEqual(H.wrap_job, 'j3');
    // build_t's reads (BOT-RUST-v1 section 8): the build's detail; cells to classify in calls under the 4 KiB cap, their answers joined in order
    H.details = 0; H.detailArgs = [];
    assert.strictEqual((await svc.jobDetail('j3', { build: true, reset: true, sinceMs: 60000, leftover: 'Rem_1' })).build.open, 2);
    assert.deepStrictEqual(H.detailArgs[0], { id: 'j3', build: true, reset: true, sinceMs: 60000, leftover: 'Rem_1' });
    const many = Array.from({ length: 400 }, (_, i) => [-29000000 + i, -64, 29000000 - i]);
    H.details = 0; const cl = (await svc.jobDetail('j3', { build: true, cells: many })).build.classified;
    assert.strictEqual(cl.length, 400); assert.strictEqual(cl[399].why, `at ${many[399].join(',')}`); assert.ok(H.details >= 4, 'several calls');
    assert.strictEqual((await svc.jobDetail('j3', { build: true, cells: [] })).build.classified.length, 0);
    assert.strictEqual((await svc.pauseJob('j3')).state, 'paused'); assert.strictEqual(H.pause_job, 'j3'); assert.strictEqual(svc.jobs.get('j3').state, 'paused');
    svc.jobs.get('j3').state = 'running';
    await svc.cancelJob('j3'); assert.strictEqual(H.cancel_job, 'j3'); assert.strictEqual(svc.jobs.get('j3').state, 'cancelled');
    // the station builder through the host (jobs.js _buildFrom): the blueprint goes to jobs/ as structure NBT, the host's `job` event keeps `jobs` fresh
    const BP = require('../src/work/jobs/blueprint'), bpc = BP.fromCells([{ x: 0, y: 0, z: 0, block: 'stone' }, { x: 1, y: 0, z: 0, block: 'oak_planks' }]);
    await assert.rejects(svc._buildFrom(bpc, { x: 1.5, y: 2, z: 3 }, { bots: ['Rem_1'] }, null, {}), (e) => e.status === 400 && /origin/.test(e.message));
    await assert.rejects(svc._buildFrom(bpc, { x: 1, y: 2, z: 3 }, {}, null, {}), (e) => e.status === 400 && /bots/.test(e.message));
    const bv = await svc._buildFrom(bpc, { x: 10, y: 64, z: -3 }, { name: 'iron-farm', bots: ['Rem_1'], start: true, tile: 64, mode: 'area', window: 0 }, null, { dim: 'overworld' });
    assert.strictEqual(bv.id, 'j4'); assert.ok(/^b\d+-2\.nbt$/.test(H.build.file));
    assert.deepStrictEqual(H.build, { file: H.build.file, origin: { x: 10, y: 64, z: -3 }, bots: ['Rem_1'], mode: 'area', window: 0, tile: 64, name: 'iron-farm', dim: 'overworld' });
    assert.deepStrictEqual(BP.cells(await BP.read(H.nbt)).map((c) => c.block), ['stone', 'oak_planks'], 'the host reads the blueprint the proxy wrote');
    // the console's Place page (the JS service's own createLayout / previewLayout over the mirror) ends in the host's build_from
    const pl = svc.previewLayout({ kind: 'floor', block: 'cobblestone', x0: 0, z0: 0, x1: 2, z1: 1, y: 64 });
    assert.ok(pl.ok && pl.count === 6, JSON.stringify(pl));
    assert.strictEqual(svc.previewLayout({ kind: 'floor', block: 'cobblestone', x0: 0, z0: 0, x1: 2, z1: 1, y: 900 }).ok, false);
    const lv = await svc.createLayout({ kind: 'floor', block: 'cobblestone', x0: 0, z0: 0, x1: 2, z1: 1, y: 64, bots: ['Rem_1'] });
    assert.strictEqual(lv.id, 'j4'); assert.strictEqual(H.build.name, 'floor cobblestone');
    assert.strictEqual(BP.cells(await BP.read(H.nbt)).length, 6);
    await until(() => svc.jobs.get('j4').state === 'finished');
    svc.jobs.clear();
    assert.strictEqual(svc.status().runtime, 'rust');
    assert.ok(svc.catalog().some((c) => c.name === 'mine'));

    // the harness wraps _moved and stop (scripts/t26/lib.js): both exist
    assert.strictEqual(typeof svc._moved, 'function');
    // a server move the host made (its `moved` event) reaches _moved (the harness counts there) and the log, as bots.js `_moved`
    const movedSeen = []; const om = svc._moved.bind(svc); svc._moved = (n, x) => { movedSeen.push([n, x.dist]); return om(n, x); };
    svc._event('moved', { name: 'Rem_1', m: { kind: 'server_tp', from: { x: 1, y: 64, z: 2 }, to: { x: 4, y: 64, z: 6 }, dist: 5, purpose: 'job', why: 'back to the job (the station)' } });
    assert.deepStrictEqual(movedSeen, [['Rem_1', 5]]);
    assert.ok(svc.log.some((l) => /Rem_1 was moved by the server 5 blocks \(back to the job \(the station\)\): 1 64 2 -> 4 64 6/.test(l.msg)), 'the note');
    assert.strictEqual(svc.bots.get('Rem_1').moves, 1);
    svc.removeBot('Rem_1'); assert.ok(!svc.bots.has('Rem_1'));
    await svc.stop();
    assert.ok(H.seen.some((q) => q.m === 'stop'));
    await assert.rejects(svc._call('status'), (e) => e.status === 503);
    H.server.close();

    // a SHARED host (the consoles: a sibling container): restore attaches to a running roster, a lost connection is retried, stop saves and leaves the host running
    {
        const sock2 = path.join(dir, 'h2.sock'), H2 = await fakeHost(sock2); H2.dataDir = path.join(dir, 'data3');
        H2.server.on('connection', (c) => { H2.conns = (H2.conns || []).concat([c]); });
        const sh = new RemoteWorkService({ dataDir: path.join(dir, 'data3'), socket: sock2, shared: true });
        assert.deepStrictEqual(await sh.restore(), { attached: true });
        assert.ok(sh.log.some((l) => /attached to the running bot host/.test(l.msg)));
        // the host container restarts: the connection drops, calls fail fast with 503, and the proxy connects again by itself
        const hellos = H2.seen.filter((q) => q.m === 'hello').length;
        for (const c of H2.conns) c.destroy();
        await until(() => sh.log.some((l) => /bot host connection closed: retrying/.test(l.msg)));
        await assert.rejects(sh._call('status'), (e) => e.status === 503);
        await until(() => H2.seen.filter((q) => q.m === 'hello').length > hellos, 5000);
        await until(() => sh.log.some((l) => /bot host connection back/.test(l.msg)));
        await sh.stop();
        assert.ok(H2.seen.some((q) => q.m === 'save') && !H2.seen.some((q) => q.m === 'stop'), 'a shared host is saved, never stopped');
        H2.server.close();
    }

    // the switch: BOT_RUNTIME=rust selects the proxy, anything else the JS service
    const probe = "const s = require('./src/work/service'); console.log(s.WorkService === s.RemoteWorkService ? 'rust' : s.WorkService === s.JsWorkService ? 'js' : '?')";
    const run = (env) => execFileSync(process.execPath, ['-e', probe], { cwd: path.join(__dirname, '..'), env: { ...process.env, BOT_RUNTIME: env } }).toString().trim();
    assert.strictEqual(run('rust'), 'rust'); assert.strictEqual(run('js'), 'js'); assert.strictEqual(run('skills'), 'js');
    // unset: runtime.js decides by platform and version (the Rust host on Fabric 1.21.1 only)
    const runV = (v, p) => execFileSync(process.execPath, ['-e', probe], { cwd: path.join(__dirname, '..'), env: { ...process.env, BOT_RUNTIME: '', MC_VERSION: v, MC_PLATFORM: p } }).toString().trim();
    assert.strictEqual(runV('1.21.1', 'fabric'), 'rust'); assert.strictEqual(runV('1.21.1', ''), 'rust'); assert.strictEqual(runV('26.1.2', 'fabric'), 'js'); assert.strictEqual(runV('1.20.1', ''), 'js'); assert.strictEqual(runV('1.20.1', 'forge'), 'js');
    const { runtime } = require('../src/work/service/runtime');
    assert.strictEqual(runtime({ MC_PLATFORM: 'fabric', MC_VERSION: '1.21.1' }), 'rust'); assert.strictEqual(runtime({ BOT_RUNTIME: 'js', MC_PLATFORM: 'fabric', MC_VERSION: '1.21.1' }), 'js');
    assert.strictEqual(runtime({ MC_FORGE: '0', MC_VERSION: '1.21.1' }), 'rust'); assert.strictEqual(runtime({}), 'js'); assert.strictEqual(runtime({ MC_PLATFORM: 'fabric' }), 'js');

    // without a socket or a binary the proxy says what it needs
    const bad = new RemoteWorkService({ dataDir: path.join(dir, 'data2'), bin: null });
    await assert.rejects(bad.ready, /AIPBOT_SOCKET/);
    clearInterval(bad._tempsTimer);
    fs.rmSync(dir, { recursive: true, force: true });
    console.log('test_work_remote_pure: ok');
    process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
