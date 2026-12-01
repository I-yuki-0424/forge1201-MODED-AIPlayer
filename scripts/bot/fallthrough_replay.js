'use strict';
// The JS fall-through (TASK-20261201-087, docs/proposed/bot-rust/act.md "The JS fall-through"): replays one corpus file's inbound packets into a real
// mineflayer bot (fake client, no socket) with the repository's native physics wired as the transport wires it (src/native, CORE_RUST by the env), steps
// mineflayer's physics at every recorded tick with the recorded keys and look, and reports per tick: the replayed position against the recorded one, and the
// first tick where the world the physics reads (the Rust mirror, src/core/mirror.js) differs from mineflayer's chunk store around the bot.
//
//   docker run --rm --network none -v "$PWD":/w -v <main>/node_modules:/w/node_modules:ro -v /mnt/data/forgeaip-play/corpus:/corpus:ro -w /w \
//       -e MC_PLATFORM=fabric node:20-slim node scripts/bot/fallthrough_replay.js /corpus/<run>/<file>.evl.gz [--ticks N] [--box R] [--quiet] [--nodiff] [--sections]
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const ROOT = path.join(__dirname, '..', '..');
const VERSION = '1.21.1';
const arg = (k, d) => { const i = process.argv.indexOf(k); return i >= 0 ? process.argv[i + 1] : d; };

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
function* lines(file) {
    const raw = zlib.gunzipSync(fs.readFileSync(file)).toString('utf8');
    let i = 0;
    while (i < raw.length) { let j = raw.indexOf('\n', i); if (j < 0) j = raw.length; if (j > i) yield raw.slice(i, j); i = j + 1; }
}

async function main() {
    const file = process.argv[2];
    const maxTicks = Number(arg('--ticks', 1e9)), R = Number(arg('--box', 2)), quiet = process.argv.includes('--quiet');
    // --nodiff: no mirror reads besides the physics' own. The diff reads a box around the bot through the mirror, and a read of any other column replaces the
    // mirror's one-column cache: with the old cache defect that read itself repaired the stale cache before the step (the probe hid the fall it looked for)
    const nodiff = process.argv.includes('--nodiff');
    const mc = require('minecraft-protocol');
    const mineflayer = require('mineflayer');
    const { PlayerState } = require('prismarine-physics');
    const core = require(path.join(ROOT, 'src/core'));
    const FB = require(path.join(ROOT, 'src/build/fastblock'));
    const it = lines(file);
    const hello = JSON.parse(it.next().value, revive);
    process.env.GAME_SPEED = String(hello.speed || 1);
    const ts = require(path.join(ROOT, 'src/transport/time_scale.js'));
    ts.fromEnv();
    const client = new mc.Client(false, VERSION);
    client.write = () => {}; client.writeRaw = () => {}; client.end = () => {};
    const opts = { version: VERSION, username: hello.username };
    require('minecraft-protocol/src/client/play')(client, opts);
    require('minecraft-protocol/src/client/pluginChannels')(client, opts);
    const bot = mineflayer.createBot({ client, version: VERSION, username: hello.username, physicsEnabled: false, hideErrors: true, logErrors: false, ...ts.botOptions() });
    require(path.join(ROOT, 'src/native')).wire(bot);
    ts.follow(bot);
    await new Promise((r) => bot.once('inject_allowed', () => setImmediate(r)));
    bot.physicsEnabled = false;
    let guardOn = false;
    const world = { getBlock: (p) => bot.blockAt(p, false) };

    /** Cells of the box around p where the mirror and the chunk store disagree: [[x, y, z, mirror, store], ...] (-1 = not loaded). */
    function diff(p) {
        const h = require(path.join(ROOT, 'src/core/mirror'))._handle(bot);
        if (!h) return null;
        const x0 = Math.floor(p.x) - R, y0 = Math.floor(p.y) - R, z0 = Math.floor(p.z) - R, x1 = x0 + 2 * R, y1 = y0 + 2 * R, z1 = z0 + 2 * R;
        core.call('mirror_dump', (h | 0x80000000) >>> 0, x0, y0, z0, x1, y1, z1);
        const o = core.out(), bad = [];
        let i = 0;
        for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) for (let x = x0; x <= x1; x++) {
            const s = FB.stateId(bot, x, y, z), st = s === null || s === undefined ? -1 : s;
            if (o[i] !== st) bad.push([x, y, z, o[i], st]);
            i++;
        }
        return bad;
    }

    /** Per section of the column at p: its format in the chunk store and the cells where the mirror differs. */
    function sections(p) {
        const h = require(path.join(ROOT, 'src/core/mirror'))._handle(bot);
        const cx = Math.floor(p.x) >> 4, cz = Math.floor(p.z) >> 4, col = bot.world.getColumn(cx, cz);
        col.sections.forEach((s, i) => {
            const y0 = col.minY + 16 * i;
            core.call('mirror_dump', (h | 0x80000000) >>> 0, cx * 16, y0, cz * 16, cx * 16 + 15, y0 + 15, cz * 16 + 15);
            const o = core.out();
            // --other X,Z: also count the cells where the mirror's column differs from mineflayer's column (X, Z) (which column the mirror served instead)
            const oth = arg('--other', null), [ox, oz] = oth ? oth.split(',').map(Number) : [0, 0];
            let n = 0, k = 0, ex = null, no = 0;
            for (let y = y0; y < y0 + 16; y++) for (let z = cz * 16; z < cz * 16 + 16; z++) for (let x = cx * 16; x < cx * 16 + 16; x++) {
                const st = FB.stateId(bot, x, y, z);
                if (o[k] !== st) { n++; if (!ex) ex = [x, y, z, o[k], st]; }
                if (oth && o[k] !== FB.stateId(bot, ox * 16 + (x & 15), y, oz * 16 + (z & 15))) no++;
                k++;
            }
            const d = s && s.data;
            const fmt = !s ? 'null' : d.palette ? `indirect bits=${d.data.bitsPerValue} pal=${d.palette.length} words=${d.data.data.length} cap=${d.data.capacity}` : d.data ? `direct bits=${d.data.bitsPerValue}` : `single ${d.value}`;
            console.log(`section ${i} y${y0}: ${fmt} ${s ? `${s.data.constructor.name}` : ''} differ ${n}${ex ? ` e.g. ${ex}` : ''}${oth ? `, from column ${oth}: ${no}` : ''}`);
        });
    }

    let line = 1, ticks = 0, unequal = 0, lastUnequal = null, diffTicks = 0, firstUnequal = null, firstDiff = null, tps = 0, inPkts = 0;
    const events = [];
    for (const l of it) {
        line++;
        const j = JSON.parse(l, revive);
        if (j.e === 'in') {
            if (j.n === 'player_chat') continue;
            const meta = { name: j.n, state: j.s };
            inPkts++;
            try { client.emit('packet', j.o, meta, Buffer.alloc(0), Buffer.alloc(0)); client.emit(j.n, j.o, meta); } catch (e) { if (!quiet) console.log(`line ${line} ${j.n}: handler error ${e.message}`); }
            if (j.n === 'position') { tps++; if (!quiet && tps <= 6) events.push(`t=${j.t} teleport ${tps}`); }
        } else if (j.e === 'tick') {
            if (!guardOn && j.g && j.g.on) { require(path.join(ROOT, 'src/build/fallguard')).install(bot); guardOn = true; }
            if (j.g && bot.__fallGuard) { bot.__fallGuard.on = !!j.g.on; bot.__fallGuard.allow = j.g.allow ? new Map(j.g.allow) : null; }
            ticks++;
            // the state mineflayer's loop would step: the recorded keys and look of this tick
            const ctl = j.c;
            bot.entity.yaw = j.yaw; bot.entity.pitch = j.pitch;
            const before = bot.entity.position.clone();
            const pre = nodiff ? null : diff(before);
            bot.physics.simulatePlayer(new PlayerState(bot, ctl), world).apply(bot);
            const p = bot.entity.position, rp = j.st.pos;
            const eq = p.x === rp[0] && p.y === rp[1] && p.z === rp[2];
            const post = nodiff ? null : diff(p);
            if (pre && pre.length && !firstDiff) firstDiff = { k: j.k, t: j.t, when: 'before step', cells: pre.slice(0, 8), n: pre.length };
            else if (post && post.length && !firstDiff) firstDiff = { k: j.k, t: j.t, when: 'after step', cells: post.slice(0, 8), n: post.length };
            if ((pre && pre.length) || (post && post.length)) diffTicks++;
            if (!eq) { unequal++; lastUnequal = j.k; if (!firstUnequal) firstUnequal = { k: j.k, replay: [p.x, p.y, p.z], recorded: rp }; }
            if (!quiet && j.k <= 8) console.log(`tick ${j.k} t=${j.t} replay ${p.x},${p.y},${p.z} og=${bot.entity.onGround} recorded ${rp} og=${j.st.onGround} ${eq ? 'equal' : 'UNEQUAL'} mirrorDiff=${pre ? pre.length : 'none'}`);
            // keep the replay on the recorded state (the replay checks one tick at a time)
            bot.entity.position.set(rp[0], rp[1], rp[2]); bot.entity.velocity.set(j.st.vel[0], j.st.vel[1], j.st.vel[2]); bot.entity.onGround = j.st.onGround;
            if (process.argv.includes('--sections') && ticks === 1) sections(p);
            if (ticks >= maxTicks) break;
        } else if (j.e === 'end') break;
    }
    console.log(JSON.stringify({ file: path.basename(file), ticks, inPkts, teleports: tps, unequal, lastUnequal, diffTicks, firstUnequal, firstDiff, mirror: require(path.join(ROOT, 'src/core/mirror')).stats, physics: require(path.join(ROOT, 'src/native/physics/core')).stats, core: core.stats, events }));
    process.exit(0);
}
main().catch((e) => { console.error(e); process.exit(1); });
