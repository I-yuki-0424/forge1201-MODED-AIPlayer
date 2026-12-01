'use strict';
// The oracle dumps of the client state (TASK-20261201-087 stage 2, docs/proposed/bot-rust/client.md section 5): every recorded inbound packet of
// a FORMAT 2 corpus file is emitted, in order, on a real minecraft-protocol Client (no socket; its own login/configuration/chat/plugin-channel
// plugins attached) under a real mineflayer bot, and mineflayer's state is dumped every N recorded ticks and at the end. tests/client_l2.rs
// replays the same file through client::Session and must produce the same dumps.
//
//   node scripts/bot/client_fixtures.js <corpus root> <out dir> [--every 250] [--jobs 4] [run/file.evl.gz ...]    (all FORMAT 2 files when none given)
//   node scripts/bot/client_fixtures.js --one <file.evl.gz> <out file> <every>                                    (one file; what --jobs runs)
//
// Not fed: the world packets (map_chunk, update_light, chunk_biomes, block_change, multi_block_change, tile_entity_data, unload_chunk) and `bad`
// (minecraft-protocol dropped those): nothing dumped depends on them, and skipping them keeps a file in seconds. Physics is off (the body is act's).
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { spawn } = require('child_process');

const ROOT = path.join(__dirname, '..', '..');
const VERSION = '1.21.1';
const SKIP = new Set(['map_chunk', 'update_light', 'chunk_biomes', 'block_change', 'multi_block_change', 'tile_entity_data', 'unload_chunk']);
const COUNTED = new Set(['health', 'time', 'breath', 'entitySpawn', 'entityGone', 'experience', 'game', 'rain']);

/** The recorder's tags back to JS values: {"$b"} Buffer, {"$i"} BigInt, {"$f"} -0 / NaN / Infinity. */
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

/** protodef's own i64 value of a recorded [high, low] pair. */
function i64([hi, lo]) {
    const b = Buffer.alloc(8);
    b.writeInt32BE(hi, 0); b.writeInt32BE(lo, 4);
    return require('protodef/src/datatypes/numeric').i64[0](b, 0).value;
}

/** JSON with the corpus' tags for what JSON cannot hold (-0, NaN, Infinity, BigInt); undefined fields are left out. */
function enc(x) {
    return JSON.stringify(x, (k, v) => {
        if (typeof v === 'bigint') return { $i: v.toString() };
        if (typeof v === 'number') {
            if (Object.is(v, -0)) return { $f: '-0' };
            if (!Number.isFinite(v)) return { $f: String(v) };
        }
        return v;
    });
}

/** Lines of a corpus file (a chain of gzip members: zlib's gunzip reads them all). */
function* lines(file) {
    const raw = zlib.gunzipSync(fs.readFileSync(file)).toString('utf8');
    let i = 0;
    while (i < raw.length) {
        let j = raw.indexOf('\n', i);
        if (j < 0) j = raw.length;
        if (j > i) yield raw.slice(i, j);
        i = j + 1;
    }
}


function dumpState(bot, k, line, evs) {
    const me = bot.entity;
    const ents = [];
    for (const e of Object.values(bot.entities)) {
        const o = {
            id: e.id, type: e.type, name: e.name, entityType: e.entityType, kind: e.kind, displayName: e.displayName, username: e.username, uuid: e.uuid,
            headYaw: e.headYaw, height: e.height, width: e.width, eyeHeight: e.eyeHeight,
            effects: Object.values(e.effects || {}).filter(Boolean).map((x) => [x.id, x.amplifier, x.duration]),
            attributes: e.attributes ? Object.entries(e.attributes).map(([key, a]) => [key, a.value, (a.modifiers || []).map((m) => [m.uuid, m.amount, m.operation])]) : undefined,
            // the bot's own equipment is a getter over its inventory after `spawn` (inventory.js): the inventory part's, not dumped here
            equipment: e === me ? undefined : (e.equipment || []).map((it, i) => (it ? [i, it.type, it.count] : null)).filter(Boolean),
            meta: [0, 1, 2, 6].filter((i) => e.metadata && e.metadata[i] !== undefined).map((i) => [i, e.metadata[i]]),
            dropped: (() => { try { const it = e.getDroppedItem && e.getDroppedItem(); return it ? [it.type, it.count] : null; } catch (_) { return 'throws'; } })(),
            crouching: e.crouching, elytraFlying: e.elytraFlying,
            vehicle: e.vehicle ? e.vehicle.id : null, passengers: (e.passengers || []).map((p) => p.id), count: e.count,
        };
        if (e !== me) { o.position = [e.position.x, e.position.y, e.position.z]; o.velocity = [e.velocity.x, e.velocity.y, e.velocity.z]; o.yaw = e.yaw; o.pitch = e.pitch; }
        ents.push(o);
    }
    const t = bot.time;
    const g = bot.game || {};
    return {
        e: 'dump', k, line,
        username: bot.username, me: me ? me.id : null,
        health: bot.health, food: bot.food, foodSaturation: bot.foodSaturation, isAlive: bot.isAlive,
        game: { levelType: g.levelType, hardcore: g.hardcore, gameMode: g.gameMode, dimension: g.dimension, minY: g.minY, height: g.height, difficulty: g.difficulty,
            maxPlayers: g.maxPlayers, enableRespawnScreen: g.enableRespawnScreen, serverViewDistance: g.serverViewDistance, serverBrand: g.serverBrand },
        time: t && t.time !== null ? { doDaylightCycle: t.doDaylightCycle, bigTime: t.bigTime, time: t.time, timeOfDay: t.timeOfDay, day: t.day, isDay: t.isDay, moonPhase: t.moonPhase, bigAge: t.bigAge, age: t.age } : null,
        experience: bot.experience && bot.experience.level !== null ? { level: bot.experience.level, points: bot.experience.points, progress: bot.experience.progress } : null,
        oxygenLevel: bot.oxygenLevel, spawnPoint: [bot.spawnPoint.x, bot.spawnPoint.y, bot.spawnPoint.z],
        isRaining: bot.isRaining, rainState: bot.rainState, thunderState: bot.thunderState, isSleeping: bot.isSleeping,
        vehicle: bot.vehicle ? bot.vehicle.id : null,
        timeScale: require(path.join(ROOT, 'src/transport/time_scale.js')).scale,
        entities: ents,
        players: Object.values(bot.players).map((p) => ({ username: p.username, uuid: p.uuid, gamemode: p.gamemode, listed: p.listed, ping: p.ping, entity: p.entity ? p.entity.id : null })),
        uuidToUsername: Object.entries(bot.uuidToUsername),
        player: bot.player ? bot.player.username : null,
        events: evs,
    };
}

async function one(file, out, every) {
    const mc = require('minecraft-protocol');
    const mineflayer = require('mineflayer');
    const it = lines(file);
    const hello = JSON.parse(it.next().value, revive);
    process.env.GAME_SPEED = String(hello.speed || 1);
    const ts = require(path.join(ROOT, 'src/transport/time_scale.js'));
    ts.fromEnv();
    const client = new mc.Client(false, VERSION);
    const outs = [];
    client.write = (name, params) => outs.push(name);
    client.writeRaw = () => {};
    client.end = () => {};
    const opts = { version: VERSION, username: hello.username };
    require('minecraft-protocol/src/client/play')(client, opts);
    require('minecraft-protocol/src/client/pluginChannels')(client, opts);
    const bot = mineflayer.createBot({ client, version: VERSION, username: hello.username, physicsEnabled: false, hideErrors: true, logErrors: false, ...ts.botOptions() });
    ts.follow(bot);
    await new Promise((r) => bot.once('inject_allowed', () => setImmediate(r)));
    bot.physicsEnabled = false;
    let evs = [];
    const counts = {};
    const ev = (s) => evs.push(s);
    const count = (s) => { counts[s] = (counts[s] || 0) + 1; };
    for (const name of COUNTED) bot.on(name, () => count(name));
    for (const name of ['spawn', 'death', 'respawn', 'sleep', 'wake', 'login']) bot.on(name, () => ev(name));
    bot.on('playerCollect', (a, b) => ev(`collect:${a.id}:${b.id}`));
    bot.on('playerJoined', (p) => ev(`joined:${p.username}`));
    bot.on('playerLeft', (p) => ev(`left:${p.username}`));
    bot.on('kicked', () => ev('kicked'));
    bot.on('message', (m, pos) => ev(`message:${pos}:${m.translate === undefined ? '' : m.translate}`));
    const fd = zlib.createGzip();
    const w = fs.createWriteStream(out);
    fd.pipe(w);
    fd.write(enc({ e: 'fixture', source: path.basename(path.dirname(file)) + '/' + path.basename(file), every, version: VERSION, generator: 'scripts/bot/client_fixtures.js', mineflayer: require('mineflayer/package.json').version }) + '\n');
    let line = 1, ticks = 0, errors = 0, firstError = null, fed = 0;
    const flushEvents = () => { const e = evs; evs = []; for (const k of Object.keys(counts).sort()) { e.push(`${k}x${counts[k]}`); delete counts[k]; } return e; };
    for (const l of it) {
        line++;
        const j = JSON.parse(l, revive);
        if (j.e === 'in') {
            if (SKIP.has(j.n)) continue;
            const meta = { name: j.n, state: j.s };
            // protodef reads an i64 as a SignedBigInt (an Array whose valueOf is a BigInt); the recording kept it as a plain [high, low] pair, which
            // minecraft-protocol's chat plugin cannot subtract from a BigInt: give player_chat its i64 fields back as protodef made them
            if (j.n === 'player_chat') for (const f of ['timestamp', 'salt']) if (Array.isArray(j.o[f])) j.o[f] = i64(j.o[f]);
            fed++;
            try { client.emit('packet', j.o, meta, Buffer.alloc(0), Buffer.alloc(0)); client.emit(j.n, j.o, meta); } catch (e) { errors++; if (!firstError) firstError = `line ${line} ${j.n}: ${e && e.stack}`; }
        } else if (j.e === 'tick') {
            ticks++;
            if (ticks % every === 0) fd.write(enc(dumpState(bot, j.k, line, flushEvents())) + '\n');
        } else if (j.e === 'end') {
            try { bot.emit('end', j.reason); } catch (_) { /* nothing */ }
        }
    }
    fd.write(enc(dumpState(bot, -1, line, flushEvents())) + '\n');
    fd.write(enc({ e: 'summary', lines: line, ticks, fed, errors, firstError }) + '\n');
    fd.end();
    await new Promise((r) => w.on('close', r));
    console.log(`${file}: ${line} lines, ${ticks} ticks, ${fed} packets fed, ${errors} handler errors${firstError ? ` (first: ${firstError.split('\n')[0]})` : ''}`);
    process.exit(0);
}

function format2(file) {
    try {
        const fd = fs.openSync(file, 'r'); const b = Buffer.alloc(1 << 16); const n = fs.readSync(fd, b, 0, b.length, 0); fs.closeSync(fd);
        // the first member holds the hello line
        const first = zlib.gunzipSync(b.subarray(0, n), { finishFlush: zlib.constants.Z_SYNC_FLUSH }).toString('utf8').split('\n')[0];
        return JSON.parse(first).format === 2;
    } catch (_) { return false; }
}

async function all(root, outDir, every, jobs, only) {
    fs.mkdirSync(outDir, { recursive: true });
    let files = [];
    if (only.length) files = only.map((f) => path.join(root, f));
    else for (const run of fs.readdirSync(root).sort()) {
        const d = path.join(root, run);
        if (!fs.statSync(d).isDirectory()) continue;
        for (const f of fs.readdirSync(d).sort()) if (f.endsWith('.evl.gz') && !f.startsWith('@') && format2(path.join(d, f))) files.push(path.join(d, f));
    }
    let next = 0, failed = 0;
    const worker = async () => {
        while (next < files.length) {
            const f = files[next++];
            const out = path.join(outDir, `${path.basename(path.dirname(f))}__${path.basename(f).replace(/\.evl\.gz$/, '')}.l2.jsonl.gz`);
            const code = await new Promise((r) => { const p = spawn(process.execPath, ['--max-old-space-size=6144', __filename, '--one', f, out, String(every)], { stdio: 'inherit' }); p.on('close', r); });
            if (code !== 0) { failed++; console.error(`FAILED ${f}: exit ${code}`); }
        }
    };
    await Promise.all(Array.from({ length: jobs }, worker));
    console.log(`client fixtures: ${files.length} files, ${failed} failed -> ${outDir}`);
    process.exit(failed ? 1 : 0);
}

const a = process.argv.slice(2);
if (a[0] === '--one') one(a[1], a[2], Number(a[3]) || 250).catch((e) => { console.error(e && e.stack); process.exit(1); });
else {
    const flag = (n, d) => { const i = a.indexOf(n); if (i < 0) return d; const v = a[i + 1]; a.splice(i, 2); return v; };
    const every = Number(flag('--every', 250)), jobs = Number(flag('--jobs', 4));
    if (a.length < 2) { console.error('usage: client_fixtures.js <corpus root> <out dir> [--every N] [--jobs N] [run/file.evl.gz ...]'); process.exit(2); }
    all(a[0], a[1], every, jobs, a.slice(2)).catch((e) => { console.error(e && e.stack); process.exit(1); });
}
