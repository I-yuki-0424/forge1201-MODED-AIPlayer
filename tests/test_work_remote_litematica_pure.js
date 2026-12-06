'use strict';
// The Litematica page on BOT_RUNTIME=rust (src/work/service/remote_litematica.js, unit a3a) against a FAKE host on a unix socket and an injected RCON:
// the placements forwarded, a download polled until it is there, the preview's shape, the build from a placement (pos / rotation / mirror, `origin`
// moving the box corner, the crew needed, the legacy builder 501), supply over RCON (the scaffold margin), the material reads (loose and boxed).
const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path'), net = require('net');
const { RemoteWorkService } = require('../src/work/service/remote');

setTimeout(() => { console.error('test watchdog: still running after 30 s'); process.exit(2); }, 30000).unref();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(f, ms = 3000) { const t0 = Date.now(); while (!f()) { if (Date.now() - t0 > ms) throw new Error('timed out'); await sleep(10); } }

const PID = '8452b188-941f-487a-a5db-c4c2a9cbf322';
const ROW = { id: PID, name: 'farm', fileName: 'farm.litematic', owner: 'Seia_Y', lastModifiedBy: 'Seia_Y', pos: { x: 100, y: 64, z: -20 }, dimension: 'minecraft:the_nether', rotation: 'CLOCKWISE_90', mirror: 'NONE', subRegions: 2, hash: 'aa', litematicVersion: 7, dataVersion: 3955 };

function fakeHost(sock, dataDir) {
    const H = { seen: [], fetches: 0 };
    const view = (name) => ({ name, state: 'online', dim: 'overworld', job: null, working: false, cmd: null, pos: { x: 0, y: 64, z: 0 } });
    const raw = (name) => ({ name, state: 'online', alive: true, pos: [0, 64, 0], vel: [0, 0, 0], yaw: 0, pitch: 0, onGround: true, health: 20, food: 20, foodSaturation: 5, dim: 'minecraft:overworld', gameMode: 'survival', minY: -64, height: 384, age: 1, timeOfDay: 1, quickBar: 0, items: [], ticks: 1, deaths: 0 });
    const build = { id: 'j4', kind: 'build', state: 'running', bots: ['Lit_1'], summary: { materials: { stone: 100, oak_planks: 10 } }, box: { x0: 0, x1: 4, z0: 0, z1: 4, y0: 64, y1: 66 } };
    H.server = net.createServer((c) => {
        let buf = '';
        const push = (ev, d) => c.write(JSON.stringify({ ev, d }) + '\n');
        c.on('data', (d) => {
            buf += d; let k;
            while ((k = buf.indexOf('\n')) >= 0) {
                const q = JSON.parse(buf.slice(0, k)); buf = buf.slice(k + 1); H.seen.push(q);
                const ok = (r) => c.write(JSON.stringify({ id: q.id, ok: true, r }) + '\n');
                const no = (code, msg, status) => c.write(JSON.stringify({ id: q.id, ok: false, err: { code, msg, status } }) + '\n');
                const a = q.a || {};
                if (q.m === 'hello') ok({ v: 1, runtime: 'rust', settings: {}, sites: [{ name: 'mats', x: 1, y: 2, z: 3, purpose: 'materials', tags: [] }, { name: 'drop', x: 9, y: 2, z: 9, purpose: 'any', tags: [] }], dataDir });
                else if (q.m === 'add_bot') { ok(view(a.name)); setTimeout(() => push('views', { t: Date.now(), bots: [{ view: view(a.name), raw: raw(a.name) }] }), 10); }
                else if (q.m === 'sync_placements') { if (a.bot === 'Nobody') no('not_found', 'no Syncmatica list on that bot', 404); else ok([ROW]); }
                else if (q.m === 'sync_fetch') {
                    if (a.placement !== PID) { no('not_found', `no placement ${a.placement} in the list`, 404); continue; }
                    H.fetches++;
                    if (H.fetches % 3 !== 0) { ok({ state: 'pending', bot: 'Lit_1' }); continue; }               // two answers pending, then done
                    fs.mkdirSync(path.join(dataDir, 'jobs'), { recursive: true }); fs.writeFileSync(path.join(dataDir, 'jobs', 'sm-aa.litematic'), 'x');
                    ok({ state: 'done', file: 'sm-aa.litematic', bytes: 1, bot: 'Lit_1', placement: ROW });
                } else if (q.m === 'litematic_preview') {
                    H.preview = a;
                    ok({ size: [3, 4, 5], origin: a.origin || { x: 96, y: 64, z: -20 }, count: 42, materials: { stone: 40, oak_planks: 2 }, unsupported: [], skipped: { flow: 0, derived: 1, unbuildable: 0 }, ignoredSubRegions: a.subRegions });
                } else if (q.m === 'create_construct') { H.construct = a; ok({ id: 'j3', kind: 'construct', name: a.name, state: 'running', bots: a.bots }); }
                else if (q.m === 'job_detail') { if (a.id === 'j4') ok(build); else no('not_found', `no job ${a.id}`, 404); }
                else if (q.m === 'block_at') ok('chest');
                else if (q.m === 'temps') ok({ size: 0, converted: 0, list: [] });
                else if (q.m === 'stop') ok({ ok: true });
                else no('not_ported', `${q.m} not in the fake`, 501);
            }
        });
    });
    return H;
}

(async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'remlit-')), sock = path.join(dir, 'h.sock'), dataDir = path.join(dir, 'data');
    const H = fakeHost(sock, dataDir);
    await new Promise((r) => H.server.listen(sock, r));
    const rc = [];
    const stack = (id, n) => `1, 2, 3 has the following block data: {Slot: 0b, id: "minecraft:${id}", count: ${n}}`;
    const box = '1, 2, 3 has the following block data: {Slot: 1b, id: "minecraft:red_shulker_box", count: 1, components: {"minecraft:container": [{slot: 0, item: {id: "minecraft:stone", count: 64}}, {slot: 1, item: {id: "minecraft:glass"}}]}}';
    const command = async (cmd) => {
        rc.push(cmd);
        if (/^execute if block/.test(cmd)) return 'Test failed';
        if (cmd === 'data get block 1 2 3 Items[0]') return stack('stone', 30);
        if (cmd === 'data get block 1 2 3 Items[1]') return box;
        if (/^data get block/.test(cmd)) return 'Found no elements matching Items[2]';
        return 'ok';
    };
    const svc = new RemoteWorkService({ dataDir, socket: sock, rcon: { command } });
    await svc.ready;

    // the placements as a bot sees them (the host's), the bot passed on
    const list = await svc.syncPlacements('Lit_1');
    assert.deepStrictEqual(list, [ROW]); assert.deepStrictEqual(H.seen.find((q) => q.m === 'sync_placements').a, { bot: 'Lit_1' });
    assert.deepStrictEqual((await svc.syncPlacements(null)).length, 1);
    await assert.rejects(svc.syncPlacements('Nobody'), (e) => e.status === 404);

    // the preview: a download polled until it is there, then the host's plan with the placement's name and dim
    const pv = await svc.litematicPreview({ placement: PID });
    assert.deepStrictEqual(Object.keys(pv), ['name', 'size', 'origin', 'dim', 'count', 'materials', 'unsupported', 'skipped', 'ignoredSubRegions']);
    assert.strictEqual(pv.name, 'farm'); assert.strictEqual(pv.dim, 'nether'); assert.strictEqual(pv.count, 42); assert.strictEqual(pv.ignoredSubRegions, 2);
    assert.deepStrictEqual(H.preview, { file: 'sm-aa.litematic', pos: ROW.pos, rotation: 'CLOCKWISE_90', mirror: 'NONE', subRegions: 2 });
    const fetchQs = H.seen.filter((q) => q.m === 'sync_fetch');
    assert.strictEqual(fetchQs.length, 3); assert.strictEqual(fetchQs[1].a.bot, 'Lit_1', 'the same bot asked again');
    await assert.rejects(svc.litematicPreview({}), (e) => e.status === 400);
    await assert.rejects(svc.litematicPreview({ placement: PID, origin: { x: 1.5, y: 0, z: 0 } }), (e) => e.status === 400);
    await assert.rejects(svc.litematicPreview({ placement: '00000000-0000-0000-0000-000000000000' }), (e) => e.status === 404);

    // the build from a placement: the crew is needed, legacy is 501, `origin` moves the placement so the box corner is there
    await assert.rejects(svc.createBuildFromPlacement({ placement: PID, builder: 'legacy', bots: ['Lit_1'] }), (e) => e.status === 501 && /legacy/.test(e.message));
    await assert.rejects(svc.createBuildFromPlacement({ placement: PID }), (e) => e.status === 400 && /crew/.test(e.message));
    await assert.rejects(svc.createBuildFromPlacement({ placement: PID, bots: ['Lit_1'], tile: 3 }), (e) => e.status === 400);
    const v = await svc.createBuildFromPlacement({ placement: PID, bots: ['Lit_1'], origin: { x: 0, y: 70, z: 0 }, name: 'my farm!' });
    assert.strictEqual(v.id, 'j3'); assert.strictEqual(svc.jobs.get('j3'), v);
    assert.deepStrictEqual(H.construct, { file: 'sm-aa.litematic', placement: { pos: { x: 100 + 0 - 96, y: 64 + 70 - 64, z: -20 + 0 + 20 }, rotation: 'CLOCKWISE_90', mirror: 'NONE' }, bots: ['Lit_1'], name: 'my farm', dim: 'nether' });
    assert.deepStrictEqual(v.syncmatica, { id: PID, hash: 'aa', ignoredSubRegions: 2 });
    await svc.createBuildFromPlacement({ placement: PID, bot: 'Lit_1' });
    assert.deepStrictEqual(H.construct.placement.pos, ROW.pos, 'without origin: the placement as shared'); assert.strictEqual(H.construct.name, 'farm');

    // supply over RCON: the job's materials split over its bots, the scaffold margin of cobblestone (3 layers: K = 2, 2*3/2 + 8 = 11)
    svc.addBot('Lit_1'); await until(() => svc.bots.get('Lit_1') && svc.bots.get('Lit_1').state === 'online');
    svc.jobs.set('j4', { id: 'j4', kind: 'build' });
    const sup = await svc.supply('j4');
    assert.deepStrictEqual(sup.given, { stone: 100, oak_planks: 10, cobblestone: 11 });
    assert.ok(rc.includes('give Lit_1 minecraft:stone 100') && rc.includes('give Lit_1 minecraft:cobblestone 11'));
    await assert.rejects(svc.supply('j9'), (e) => e.status === 404);
    await assert.rejects(svc.supply('j4', 'Offline_1'), (e) => e.status === 409);

    // the material reads over RCON: the tagged container (not the insert-only `any`), loose and boxed; the block from the host
    const st = await svc.materialStock();
    assert.strictEqual(st.sources.length, 1); assert.strictEqual(st.sources[0].name, 'mats'); assert.strictEqual(st.sources[0].block, 'chest'); assert.strictEqual(st.sources[0].boxes, 1);
    assert.deepStrictEqual(st.total, { stone: { loose: 30, boxed: 64 }, glass: { loose: 0, boxed: 1 } });
    const ck = await svc.materialCheck({ placement: PID });
    assert.deepStrictEqual(ck.rows.map((r) => [r.item, r.need, r.have, r.short]), [['stone', 40, 94, 0], ['oak_planks', 2, 0, 2]]);
    assert.strictEqual(ck.short, 1); assert.strictEqual(ck.preview.materials, undefined);
    // the request ids stay the service's own (the borrowed methods call through it)
    const ids = H.seen.map((q) => q.id); assert.strictEqual(new Set(ids).size, ids.length);

    // without RCON: 503, as the JS service
    const bare = new RemoteWorkService({ dataDir: path.join(dir, 'd2'), socket: sock });
    await bare.ready;
    await assert.rejects(bare.materialStock(), (e) => e.status === 503);
    await assert.rejects(bare.stageMaterials(), (e) => e.status === 503);
    await bare.stop(); await svc.stop();
    H.server.close();
    fs.rmSync(dir, { recursive: true, force: true });
    console.log('test_work_remote_litematica_pure: ok');
    process.exit(0);
})().catch((e) => { console.error(e); process.exit(1); });
