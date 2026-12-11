'use strict';
// T26 test MINE B (owner 2026-11-14): 1 bot strip-mines the world spawn's chunk from the top of its terrain down to y -59 (above the bedrock band). Best tools (netherite, efficiency 255,
// unbreakable), 2 stacks of temporary blocks, food; Normal, no keepInventory. The job counts as done ONLY if not a single block (fluids included) is left in the box: the SERVER compares
// every layer with air in the sky (`execute if blocks ... masked`; the untouched chunk must fail the same check: the control). Required: 100 %.
//   scripts/t26/run.sh N mine_b.js [LIMIT_MIN=240] [DEPTH=layers from the top, a rehearsal] [W=16] [METHOD=sweep|expert|rows] [CONTROL=noop]
//   [KILL_AT_END=1 [KILL_AFTER_MS=4000]]: kill the bot during the end's cleanup at the time limit (TASK-075's negative test: nothing may be left anyway)
//   [POND=WxD] plants a pond (W x W cells across, D deep, flush with the ground, source blocks) in the middle of the box before the run: a SMOKE test of the water rule, never evidence
//   (built with commands); [PIT_LAKE=0] turns the lake fill off (A/B). The natural coast/aquifer chunks are the evidence.
const T = require('./lib');
const LIMIT_MIN = Number(process.env.LIMIT_MIN || 240), DEPTH = Number(process.env.DEPTH || 0), W = Number(process.env.W || 16), name = `Pit${T.WORLD}`;

(async () => {
    const rep = T.reporter('mine_b');
    const { S, svc, seed } = await T.open([name]);
    const deaths = T.countDeaths(svc, [name], S), moves = T.countMoves(svc), bot = svc.bots.get(name).bot;
    // THE WORLD SPAWN's chunk (the owner's definition), the same for every run of a seed: a bot joins at a random spot around the spawn, and boxes taken from its position differed between two
    // runs of one seed (found 2026-11-16: cmp-sweep-a/cmp-expert-a compared different chunks). T.spawnPoint (bot.spawnPoint) is the spawn_position packet; the bot's own position only if it is missing.
    const sp = T.spawnPoint(svc, name), p0 = sp ? { x: sp.x, y: sp.y, z: sp.z } : await T.posOf(S, name), cx = Math.floor(Math.floor(p0.x) / 16), cz = Math.floor(Math.floor(p0.z) / 16);
    const x0 = cx * 16, z0 = cz * 16, x1 = x0 + W - 1, z1 = z0 + W - 1;
    await S.must(`forceload add ${x0} ${z0} ${x1} ${z1}`);
    // the top of the terrain in the box (the bot's view), the bot then stands beside the box on the surface
    // "Top of terrain" (owner): tree blocks are not terrain. A canopy 10 blocks over the ground (seed -8223826995433110289: 150 leaves at y 88-96 over ground at 85) would otherwise set the box top, and the pit
    // leaves such trees alone by design (pit.js aerialTree: out of reach for a bot on the ground). Tree blocks BELOW the terrain top, rooted in the box, are in the box and are graded like anything else.
    const TREE = /(_leaves|_log|_wood|_vines?|^vine|^bamboo|^mangrove_roots)$/;
    // read through the work service (await T.region, this bot's own chunks): the box's columns, read again at each try until every column is in
    const colBox = { x0, x1, z0, z1, y0: -64, y1: 319 };
    let reg = await T.region(svc, colBox, { bot: name });
    const colTop = (x, z) => { let seen = false; for (let y = 319; y >= -64; y--) { const b = reg.at(x, y, z); if (!b) continue; seen = true; if (b.name !== 'air' && b.name !== 'cave_air' && !TREE.test(b.name)) return y; } return seen ? -64 : null; };
    // the box's chunk must be in the bot's view before it is measured (a loaded server delayed it past a fixed wait: "y must be between -64 and 319")
    let top = -64;
    for (let tries = 0; tries < 40; tries++) {
        await T.sleep(1500); reg = await T.region(svc, colBox, { bot: name }); top = -64; let missing = 0;
        for (let x = x0; x <= x1; x += 3) for (let z = z0; z <= z1; z += 3) { const t = colTop(x, z); if (t === null) missing++; else top = Math.max(top, t); }
        if (!missing) break;
    }
    reg = await T.region(svc, colBox, { bot: name });
    for (let x = x0; x <= x1; x++) for (let z = z0; z <= z1; z++) top = Math.max(top, colTop(x, z) ?? -64);
    if (top <= -64) throw new Error('mine_b: the box chunk never loaded');
    // READS_CROSSCHECK=1 (JS runtime): the old reads of the bot's own chunks beside the service's, now and at the end: the box top, every cell of the columns, the fluid ring, the scan area, the fixtures grader
    const CC = process.env.READS_CROSSCHECK === '1' && !T.isRust(svc);
    if (CC) {
        const bot0 = svc.bots.get(name).bot, { Vec3: V3 } = require('vec3'); let t2 = -64;
        const lt = (x, z) => { let seen = false; for (let y = 319; y >= -64; y--) { const b = bot0.blockAt(new V3(x, y, z)); if (!b) continue; seen = true; if (b.name !== 'air' && b.name !== 'cave_air' && !TREE.test(b.name)) return y; } return seen ? -64 : null; };
        for (let x = x0; x <= x1; x++) for (let z = z0; z <= z1; z++) t2 = Math.max(t2, lt(x, z) ?? -64);
        console.log(`[reads] cross-check box top: bot ${t2}, service ${top} -> ${t2 === top ? 'SAME' : 'DIFFERENT'}`);
        await T.crossCheckBox(svc, name, colBox, 'the box columns');
    }
    let bottom = DEPTH ? top - DEPTH + 1 : -59;
    const box = { x0, z0, x1, z1, top, bottom };
    let pond = null;
    if (process.env.POND) {
        const [pw, pd] = process.env.POND.split('x').map(Number), px = x0 + Math.floor((W - pw) / 2), pz = z0 + Math.floor((W - pw) / 2), g = colTop(px + (pw >> 1), pz + (pw >> 1));
        await S.must(`fill ${px} ${g - pd + 1} ${pz} ${px + pw - 1} ${g} ${pz + pw - 1} minecraft:water`);
        pond = { px, pz, pw, pd, surface: g }; await T.clock.sleep(2500);
        top = Math.min(top, g + 2); bottom = g - pd; box.top = top; box.bottom = bottom;          // the smoke box is the pond's own layers (+ the air layers above), the rest is not the question
    }
    const refY = Math.max(top + 20, 200);
    const layerClean = async (y) => /^Test passed/.test(T.strip(await S.cmd(`execute if blocks ${x0} ${y} ${z0} ${x1} ${y} ${z1} ${x0} ${refY} ${z0} masked`)));
    const dirty = async () => { const out = []; for (let y = bottom; y <= top; y++) if (!(await layerClean(y))) out.push(y); return out; };
    // fluid in the box and in the one-cell ring around it (the water the pit has to deal with), read from the bot's own chunks through the work service (T.region)
    const fReg = await T.region(svc, { x0: x0 - 1, x1: x1 + 1, y0: bottom, y1: top, z0: z0 - 1, z1: z1 + 1 }, { bot: name });
    const fluidAt = (x, y, z) => { const b = fReg.at(x, y, z); return b ? (/water|lava|bubble_column|kelp|seagrass/.test(b.name) || b.getProperties().waterlogged === true ? b.name : null) : null; };
    if (process.env.READS_CROSSCHECK === '1' && !T.isRust(svc)) await T.crossCheckBox(svc, name, { x0: x0 - 1, x1: x1 + 1, y0: bottom, y1: top, z0: z0 - 1, z1: z1 + 1 }, 'the fluid ring');
    const fluid = { box: 0, ring: 0, kinds: {} };
    for (let y = bottom; y <= top; y++) for (let x = x0 - 1; x <= x1 + 1; x++) for (let z = z0 - 1; z <= z1 + 1; z++) {
        const f = fluidAt(x, y, z); if (!f) continue;
        const inside = x >= x0 && x <= x1 && z >= z0 && z <= z1; fluid[inside ? 'box' : 'ring']++; fluid.kinds[f] = (fluid.kinds[f] || 0) + 1;
    }
    const before = await dirty();
    const controlOk = before.length > 0;                           // the untouched chunk must fail
    await T.onSurface(S, name, x1 + 3, z0 + 8);
    await T.kit(S, name, { blocks: 128, best: true });
    // A tools chest beside the start (a world condition like a player's base, TASK-075 2026-11-27, orchestrator): a bot that died lost its pack (keep_inventory false) and takes its
    // pickaxe there (the service's missing_tool script, site purpose 'tools'), as a player would; without it the bot wandered for cobblestone with no pickaxe (mb075p w2)
    { const p = await T.posOf(S, name), cx = Math.floor(p.x) + 2, cy = Math.floor(p.y), cz = Math.floor(p.z);
      await S.must(`setblock ${cx} ${cy} ${cz} minecraft:chest replace`);
      const spare = T.toolItems ? T.toolItems(true) : [];
      for (const [j, it] of [...spare, ...spare].entries()) await S.must(`item replace block ${cx} ${cy} ${cz} container.${j} with ${it}`);
      await S.must(`item replace block ${cx} ${cy} ${cz} container.20 with minecraft:cooked_beef 32`);
      // the bot's world must have the chest before the site is added (fg075a w1: "there is nothing at 22 74 6 (air)", the block update had not arrived yet)
      for (let i = 0; i < 50 && !/chest/.test((await svc.blockAt(cx, cy, cz, { bot: name })) || ''); i++) await T.sleep(200);
      svc.addSite({ name: 'tools', x: cx, y: cy, z: cz, purpose: 'tools' });
      // the respawn point beside the chest (what a bed at a player's base does): the box is at the world spawn, so a bot that died woke on the floor of its own dug pit with an
      // empty pack, 83 levels under the chest, and could not climb out (mb075r w1, 1.21.1)
      await S.must(`spawnpoint ${name} ${Math.floor(p.x)} ${Math.floor(p.y)} ${Math.floor(p.z)}`);
      console.log(`[mine_b w${T.WORLD}] tools chest at ${cx} ${cy} ${cz}: ${spare.length * 2} tools`); }
    await T.clock.sleep(2000);
    await T.say(S, `mine_b: ${name} strip-mines ${JSON.stringify(box)} (${W * W * (top - bottom + 1)} cells)`);
    // temporary blocks (pumpkins) around the box before the job: the end scan counts only new ones (TASK-20261125-075)
    const TB = require('../../src/work/bot/tempblocks'), scanArea = { x0: x0 - 12, x1: x1 + 12, z0: z0 - 12, z1: z1 + 12, y0: bottom - 4, y1: top + 24 };
    if (process.env.READS_CROSSCHECK === '1' && !T.isRust(svc)) await T.crossCheckBox(svc, name, scanArea, 'the scan area before');
    const scan0 = T.scanTemps(await T.region(svc, scanArea, { bot: name }), scanArea), before0 = new Set(scan0.cells.map((c) => `${c.x},${c.y},${c.z}`));
    // The history of every cell that turned into a temporary-block kind during the run (TASK-075's cause table: placed by which command, registered or not, removed from the
    // registry by which code path): printed at the end for each block the scan still finds
    const hist = new Map(), kinds0 = new Set(TB.only()), kOf = (c) => `${c.x},${c.y},${c.z}`;
    // (JS runtime only: the bot's block updates and its __moveTag / __lastCmd are JS bot internals; under rust the table below says 'history not available')
    if (!T.isRust(svc)) bot.on('blockUpdate', (o, b) => { if (!b || !b.position) return; const k = kOf(b.position); if (kinds0.has(b.name) && (!o || o.name !== b.name)) { const h0 = hist.get(k) || {}; hist.set(k, { ...h0, at: Date.now(), tag: bot.__moveTag || null, last: bot.__lastCmd || null, rm: null, reg: h0.reg && Date.now() - h0.reg.at < 5000 ? h0.reg : null }); } else if (hist.has(k) && o && kinds0.has(o.name) && !kinds0.has(b.name)) hist.get(k).gone = Date.now(); });
    if (!T.isRust(svc)) { const T = svc.temps, add0 = T.add.bind(T), rm0 = T.remove.bind(T);
      T.add = (e) => { const r = add0(e); if (r) { const h = hist.get(kOf(r)) || {}; h.reg = { kind: r.kind, by: r.by, at: Date.now() }; hist.set(kOf(r), h); } return r; };
      T.remove = (dim, c) => { const h = hist.get(kOf(c)); if (h && T.has(dim, c)) h.rm = { at: Date.now(), by: String(new Error().stack).split('\n').slice(2, 4).map((l) => l.trim().replace(/^at /, '').replace(/\(\/app\//, '(')).join(' < ') }; return rm0(dim, c); }; }
    const t0 = Date.now();
    let state = 'control';
    if (!T.CONTROL) {
        const pit = await svc.createPit({ box, bots: [name], start: true, plants: true, ...(process.env.METHOD ? { method: process.env.METHOD } : {}) });
        let last = 0, killed = false;
        // KILL_AT_END=1 when the job ends by itself: armed from the worker's own end-pass event (worker.js 'work_end_pass'), so an end shorter than the 3 s poll is hit too
        // (mbc075k w3: the kill never fired); KILL_END_MS (default 300) after the event
        if (process.env.KILL_AT_END === '1') { const b0 = svc.bots.get(name).bot; b0.once('work_end_pass', () => { if (killed) return; killed = true; setTimeout(() => { console.log(`[wrap] killing ${name} during the job's own end (KILL_AT_END, end-pass event)`); S.cmd(`kill ${name}`).catch(() => {}); }, Number(process.env.KILL_END_MS || 300)); }); }
        for (const limit = T.budget(() => (svc.bots.get(name) || {}).bot, LIMIT_MIN); !limit.over();) {
            const j = svc.jobs.get(pit.id); if (!j || j.state === 'finished' || j.state === 'cancelled') { state = j ? j.state : 'gone'; break; }
            // KILL_AT_END=1 when the job ends by itself: the ledger is finished and the worker's end pass (cleanup, nav's sweep) is running; the bot is killed in it (mb075k ended before the limit)
            if (process.env.KILL_AT_END === '1' && !killed && j.impl && j.impl.ledger && j.impl.ledger.finished && j.impl.ledger.finished()) { killed = true; await T.clock.sleep(Number(process.env.KILL_AFTER_MS || 4000)); console.log(`[wrap] killing ${name} during the job's own end (KILL_AT_END)`); await S.cmd(`kill ${name}`); }
            if (Date.now() - last > 120000) { last = Date.now(); const v = svc._jobView(j); const fg = ((svc.bots.get(name) || {}).bot || {}).__fallGuard; console.log(`[mine_b w${T.WORLD}] ${Math.round((Date.now() - t0) / 60000)} min ${JSON.stringify(v.progress || v.summary || {}).slice(0, 200)} temps ${svc.temps.size}${fg ? ` guard ${fg.stops} last ${JSON.stringify(fg.lastStop)}` : ''}${process.env.PLAN_STATS === '1' ? ` plans ${JSON.stringify(((svc.bots.get(name) || {}).bot || {}).__planStats || null)}` : ''}`); if (fg && fg.episodes) { for (const e of fg.episodes) if (e.at > (fg.__printed || 0)) console.log(`[guard w${T.WORLD}] ${e.n} stops from ${e.from} to ${e.to} by ${e.tag} under ${e.under}`); fg.__printed = Date.now(); } const b = (svc.bots.get(name) || {}).bot; if (b && b.entity) { const p = b.entity.position; console.log(`[where w${T.WORLD}] ${p.x.toFixed(2)} ${p.y.toFixed(2)} ${p.z.toFixed(2)} ground ${b.entity.onGround} ctl ${JSON.stringify(Object.keys(b.controlState || {}).filter((k) => b.controlState[k]))} tag ${JSON.stringify(b.__moveTag || null).slice(0, 300)}`); } }
            // BOX_DIFF=1 (diagnostics, unit b2mbwater): every 2 game minutes, the box cells that were air (or unloaded) at the last look and hold a block or fluid now (the bot's
            // chunks): bridges left behind, seals, lake fill and water flowing in show up here with their time; nothing is decided from it
            if (process.env.BOX_DIFF === '1' && Date.now() - (T.__bd || 0) > 120000) { T.__bd = Date.now(); try { const reg = await T.region(svc, { x0, x1, z0, z1, y0: bottom, y1: top }, { bot: name }); const now = new Map(); for (let y = bottom; y <= top; y++) for (let x = x0; x <= x1; x++) for (let z = z0; z <= z1; z++) { const b = reg.at(x, y, z); if (b && b.name !== 'air' && b.name !== 'cave_air' && b.name !== 'void_air') now.set(`${x},${y},${z}`, b.name); } const prev = T.__bdPrev; if (prev) { const add = []; for (const [k, n] of now) if (!prev.has(k)) add.push(`${k}:${n}`); const fl = [...now.values()].filter((n) => /water|lava/.test(n)).length; console.log(`[boxdiff w${T.WORLD}] ${Math.round((Date.now() - t0) / 60000)} min left ${now.size} fluid ${fl} new ${add.length} ${JSON.stringify(add.slice(0, 40))}`); } T.__bdPrev = now; } catch (e) { console.log(`[boxdiff] ${e.message}`); } }
            // WHERE=1: every 15 s while the bot has not moved for 15 s or more, its place, controls, the command moving it and what the service says it does (the 6-minute 'unit:walk' stalls)
            if (process.env.WHERE === '1' && Date.now() - (T.__w || 0) > 15000) { T.__w = Date.now(); const rec = svc.bots.get(name), b = rec && rec.bot; const av = rec && svc._actView(rec); if (b && b.entity && av && av.still >= 15) { const p = b.entity.position; console.log(`[still w${T.WORLD}] ${p.x.toFixed(2)} ${p.y.toFixed(2)} ${p.z.toFixed(2)} ground ${b.entity.onGround} ctl ${JSON.stringify(Object.keys(b.controlState || {}).filter((k) => b.controlState[k]))} tag ${JSON.stringify(b.__moveTag || null).slice(0, 240)} act ${JSON.stringify(av).slice(0, 240)}`); } }
            await T.clock.sleep(3000);
        }
        if (state === 'control') {
            state = 'timeout'; const j = svc.jobs.get(pit.id);
            // the time is over before the pit: the crew takes its movement blocks away first (pit.js wrapUp; owner list 5 Large 1: a clean site at the end of every run), WRAP_MIN at most
            if (j && j.impl && j.impl.wrapUp && Number(process.env.WRAP_MIN ?? 5) > 0) {
                if (svc.wrapJob) svc.wrapJob(pit.id); else j.impl.wrapUp(); const tw = Date.now(), wrapLim = T.clock.limit(Number(process.env.WRAP_MIN ?? 5) * 60000);   // WRAP_MIN: game minutes (T.clock.limit, wall as the guard)
                // KILL_AT_END=1: the bot is killed a few seconds into the end's cleanup (the live negative test of TASK-075 item 4: the respawned bot must still take every block away)
                if (process.env.KILL_AT_END === '1' && !killed) { await T.clock.sleep(Number(process.env.KILL_AFTER_MS || 4000)); console.log(`[wrap] killing ${name} during the end (KILL_AT_END)`); await S.cmd(`kill ${name}`); }
                while (!wrapLim.over()) { const jj = svc.jobs.get(pit.id); if (!jj || jj.state !== 'running') break; await T.clock.sleep(3000); }
                console.log(`[wrap] ${Math.round((Date.now() - tw) / 1000)} s, job ${(svc.jobs.get(pit.id) || {}).state}, registered ${svc.temps.size}: ${JSON.stringify(((svc.jobs.get(pit.id) || {}).impl || {}).plan ? svc.jobs.get(pit.id).impl.plan.endReport || {} : {}).slice(0, 300)}`);
            }
            if (j && j.state === 'running' && svc.pauseJob) try { svc.pauseJob(pit.id); } catch (_) { /* best effort */ }
        }
    }
    await T.clock.sleep(3000);
    // fixtures kept (orchestrator ruling 2026-11-28): a cell mine refuses by rule (block.js refusal: a natural chest or barrel, a bed, a tagged block) is not dirty; its layer is clean when
    // nothing else is left in it, each such cell confirmed by the server and listed in the verdict
    // the names come from the SERVER (`execute if block`, fixtures_kept.serverNameAt), never from the bot's chunks: this decides whether a dirty layer is clean
    const FK = require('./fixtures_kept');
    const dl = await dirty(), refuseBot = (c, n) => { if (T.isRust(svc) && svc.isFixture) return !!svc.isFixture(n, c.x, c.y, c.z); const b = (svc.bots.get(name) || {}).bot; return !!(b && require('../../src/skills/commands/block').refusal(b, c, n)); };
    const fk = await FK.fixturesKept(dl, box, FK.serverNameAt((c) => S.cmd(c)), refuseBot);
    if (process.env.READS_CROSSCHECK === '1' && !T.isRust(svc)) {          // the grader as it was (names from the bot's chunks) beside the server's names: the same layers, the same fixtures
        const { Vec3: V3 } = require('vec3'), b0 = (svc.bots.get(name) || {}).bot, old = await FK.fixturesKept(dl, box, (x, y, z) => { const k = b0 && b0.blockAt(new V3(x, y, z)); return k ? k.name : null; }, refuseBot);
        console.log(`[reads] cross-check fixtures grader over ${dl.length} dirty layers: bot ${JSON.stringify(old.dirty)} / ${old.fixtures.length} fixtures, server ${JSON.stringify(fk.dirty)} / ${fk.fixtures.length} -> ${JSON.stringify(old.dirty) === JSON.stringify(fk.dirty) && JSON.stringify(old.fixtures.map((f) => f.slice(0, 3))) === JSON.stringify(fk.fixtures.map((f) => f.slice(0, 3))) ? 'SAME' : 'DIFFERENT'}`);
    }
    const fixtures = [];
    // each fixture confirmed by the server once more; 'other' = a block the name rules do not know (a tagged one): confirmed as not air
    for (const f of fk.fixtures) { if (/passed/i.test(T.strip(await S.cmd(f[3] === 'other' ? `execute unless block ${f[0]} ${f[1]} ${f[2]} #minecraft:air` : `execute if block ${f[0]} ${f[1]} ${f[2]} minecraft:${f[3]}`)))) fixtures.push(f); else fk.dirty.push(f[1]); }
    const left = [...new Set(fk.dirty)].sort((a, b) => a - b);
    if (fixtures.length) console.log(`[mine_b w${T.WORLD}] fixtures kept: ${JSON.stringify(fixtures.slice(0, 20))}`);
    let jobEnd = null; try { const j = [...svc.jobs.values()][0]; if (j) { const v = await svc.jobDetail(j.id); const jj = svc.jobs.get(j.id); jobEnd = { problems: (svc.problems && svc.problems.list || []).slice(-14).map((q) => JSON.stringify(q).slice(0, 420)), endReport: (jj && jj.impl && jj.impl.plan && jj.impl.plan.endReport) || v.endReport || null, progress: v.progress, stuck: v.stuck, report: JSON.stringify(v.report || {}).slice(0, 1200) }; } } catch (_) { /* informational */ }
    if (jobEnd && jobEnd.endReport) console.log(`[mine_b w${T.WORLD}] endReport ${JSON.stringify(jobEnd.endReport).slice(0, 1500)}`);
    // B2 unit b2mineb (diagnostics only): what the dirty layers hold, read from the bot's chunks (the verdict above stays the server's): up to 3 layers, 12 cells each
    const dirtyCells = []; try { for (const y of left.slice(0, 3)) { const reg = await T.region(svc, { x0, x1, z0, z1, y0: y, y1: y }, { bot: name }); let n = 0; for (let x = x0; x <= x1 && n < 12; x++) for (let z = z0; z <= z1 && n < 12; z++) { const b = reg.at(x, y, z); if (b && b.name !== 'air' && b.name !== 'cave_air' && b.name !== 'void_air') { dirtyCells.push([x, y, z, b.name]); n++; } } } } catch (_) { /* informational */ }
    if (dirtyCells.length) console.log(`[mine_b w${T.WORLD}] dirty cells (bot view): ${JSON.stringify(dirtyCells)}`);
    const tempsLeft = svc.temps.list((r) => r.x >= x0 - 2 && r.x <= x1 + 2 && r.z >= z0 - 2 && r.z <= z1 + 2).map((r) => [r.x, r.y, r.z, r.kind]);
    const tempScan = T.scanTemps(await T.region(svc, scanArea, { bot: name }), scanArea, null, before0);
    if (process.env.READS_CROSSCHECK === '1' && !T.isRust(svc)) await T.crossCheckBox(svc, name, scanArea, 'the scan area at the end');
    console.log(`[temps] ${tempScan.cells.length} temporary blocks left around the box (${tempScan.unloaded} cells not loaded): ${JSON.stringify(tempScan.cells.slice(0, 20))}`);
    for (const c of tempScan.cells.slice(0, 20)) { const h = hist.get(kOf(c)); const still = svc.temps.list((r) => r.x === c.x && r.y === c.y && r.z === c.z)[0]; console.log(`[temps] left ${kOf(c)}: ${h ? JSON.stringify({ ago: Math.round((Date.now() - h.at) / 1000), tag: h.tag, last: h.last, reg: h.reg, rm: h.rm, stillRegistered: still ? still.kind : null }).slice(0, 600) : 'no block update seen (placed out of view, or a world block)'}`); }
    console.log(`[temps] registered anywhere at the end: ${svc.temps.size} (${JSON.stringify(svc.temps.counts())}); converted to terrain: ${svc.temps.converted || 0}`);
    if (deaths.read) await deaths.read();
    rep.trial(name, controlOk && left.length === 0 && !moves[name] && !tempScan.unloaded, { tempScanLeft: tempScan.cells.length, tempScanUnloaded: tempScan.unloaded, tempScanCells: tempScan.cells.slice(0, 40), spawn: p0, pond, lakeFill: process.env.PIT_LAKE !== '0', method: process.env.METHOD || 'default', fluid, sec: Math.round((Date.now() - t0) / 1000), jobEnd, box, controlDirtyLayers: before.length, state, min: Math.round((Date.now() - t0) / 60000), dirtyLayers: left.length, firstDirty: left.slice(0, 12), dirtyCells, fixturesKept: fixtures.slice(0, 20), registeredTempsLeft: tempsLeft.length, temps: tempsLeft.slice(0, 20), deaths: deaths[name], serverMoves: moves[name] || 0, guardStops: ((svc.bots.get(name) || {}).bot || {}).__fallGuard ? svc.bots.get(name).bot.__fallGuard.stops : null, nativePhysics: process.env.NATIVE_PHYSICS !== '0' });
    await S.cmd(`forceload remove ${x0} ${z0} ${x1} ${z1}`);
    const k = rep.write({ seed });
    await svc.stop(); process.exit(k ? 0 : 1);
})().catch((e) => { console.error(e); process.exit(2); });
