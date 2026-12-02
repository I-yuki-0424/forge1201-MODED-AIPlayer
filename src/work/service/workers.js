'use strict';
// The loop of a bot that works a job: start, restock, wait for a tool, retire or cool down, finish the job.
// A part of WorkService (index.js copies these methods onto it).
const { runWorker } = require('../bot/worker');
const scriptLib = require('../bot/script');
const { need, ITEM_ID } = require('./common');
const dimensions = require('../world/dimensions');

class WorkersPart {
    _resume(rec) {
        if (rec.removed || rec.state !== 'online' || !rec.job) return;
        const job = this.jobs.get(rec.job);
        if (job && job.state === 'running') this._startWorker(job, rec);
    }

    /**
     * Into the dimension of a job: through a tagged gate that leads there (walk to it, go in, walk on to the job's site: the pit's middle at its top level; a build's origin).
     * Never by a server move (owner 2026-11-10: units were put into the End and fell; teleportation is prohibited). No gate = the bot does not start, and the log says which gate is missing.
     * Failing is not final: the supervisor (_watchResume) starts the worker again later with a back-off.
     */
    async _enterDim(rec, cancel, job, dim) {
        const s = job.spec, at = job.kind === 'pit'
            ? { x: Math.floor((s.box.x0 + s.box.x1) / 2), z: Math.floor((s.box.z0 + s.box.z1) / 2), y: s.box.top + 1 }
            : { x: s.origin.x, z: s.origin.z, y: s.origin.y };
        const r = await this._journey(rec, cancel, { ...at, dim, gateOnly: true });          // through the gate and no farther: the walk on to the job is the worker's, from the dimension's own surface (the pit's middle at its top level is air over the End's void)
        this.note(r.ok ? 'info' : 'warn', `${rec.name} -> ${dim} for job ${job.id}: ${r.ok ? 'ok' : r.reason}`, { job: job.id });
        return r;
    }

    async _startWorker(job, rec) {
        if (!rec || rec.worker || rec.removed || rec.state !== 'online' || job.state !== 'running' || rec.retired) return;
        const cancel = { cancelled: false };
        rec.worker = { cancel, job: job.id, since: Date.now() }; rec.idleSince = 0;
        let env;
        try {
            if (this.settings.autoKit && this.o.rcon) await this.kitBot(rec.name, { quiet: true }).catch(() => {});
            if (cancel.cancelled || job.state !== 'running' || rec.state !== 'online') { if (rec.worker && rec.worker.cancel === cancel) rec.worker = null; return; }
            // A job in another dimension (spec.dim): the bot goes there first, BEFORE its environment is made (the world model must be the new dimension's).
            const want = job.spec.dim, now = rec.bot.game ? (dimensions.canon(rec.bot.game.dimension) || String(rec.bot.game.dimension)) : null;
            if (want && now && want !== now) {
                const to = await this._enterDim(rec, cancel, job, want);
                if (!to.ok) { if (rec.worker && rec.worker.cancel === cancel) rec.worker = null; this.note('warn', `bot ${rec.name}: could not get into ${want} for job ${job.id} (${to.reason}${to.detail && to.detail.why ? ': ' + to.detail.why : ''})`); this._dirty(); return; }
            }
            if (job.kind === 'construct') { this._driveConstruct(job, rec, cancel); return; }          // the new builder drives its bots itself (src/build/drive.js)
            env = this.envFactory(rec.bot, cancel, { worker: true });
            if (env) env.sites = this.sites;                                                           // the builder fetches its materials from the tagged containers in one visit (build/supply.js)
            if (env) env.jobDim = job.spec.dim ? dimensions.canon(job.spec.dim) : null;                 // the worker stops when the bot is anywhere else (env.wrongDim)
            if (env && job.kind === 'pit') { env.within = job.spec.box; rec.bot.__mineBox = job.spec.box; }          // mining is confined to the pit (skills/commands/block.js)          // a pillar with nothing to stack takes a block from the undug part of the pit (moves.js harvestBlock)
            if (env && env.configure) env.configure({ retireWorn: !!this.settings.retireWorn, defend: this.settings.defend !== false, planNodes: this.o.planNodes || 6000 });
            // Three usable pickaxes in the pack before the work starts (stock-tools: from the tools chest, when one is in reach): a worn one is replaced on the spot.
            // A build needs one pickaxe at most (to take temporary blocks away): the full script crafts a sword, an axe and a shovel and gathers logs for the sticks (live 2026-11-21, creative server:
            // eight builders cut down the trees around the chest while their materials were short).
            const stock = job.kind === 'build' ? scriptLib.validate({ name: 'stock-tools-build', steps: [{ take_tool: { class: 'pickaxe', from: 'tools', until: 1 }, optional: true }, { return: 'ok' }] }) : this.scripts.get('stock-tools');
            if (this.settings.scripts && this.sites.find('tools') && stock) {
                try {
                    const senv = Object.assign(Object.create(env), { sites: this.sites, policy: job.policy, box: job.spec.box });
                    senv.leavePit = (box) => require('../bot/exit').leavePit(senv, box);
                    const sr = await scriptLib.runScript(stock, senv, { cancel });
                    this.note(sr.ok ? 'info' : 'warn', `${rec.name} stock-tools: ${sr.ended}${sr.log && sr.log.length ? ` (${sr.log.slice(-12).join('; ')})` : ''}`, { job: job.id });
                } catch (e) { this.note('warn', `${rec.name} stock-tools failed: ${String(e.message).slice(0, 100)}`); }
            }
        } catch (e) { rec.worker = null; this.note('warn', `bot ${rec.name}: cannot start (${e.message})`); return; }
        this._dirty();
        runWorker(job.impl, rec.name, env, {
            cancel, policy: job.policy, pollMs: 1000, backoff: this.o.backoff,
            // What the bot is doing now (the page shows it, the health row adds up the time): not the last phase of the action layer, which stays on the page for minutes after the bot has stopped.
            act: (name) => { rec.act = name ? { name, at: Date.now(), sub: null } : null; this.health.act(rec.name, name); },
            sub: (name) => { if (rec.act) rec.act.sub = name ? { name, at: Date.now() } : null; this.health.sub(rec.name, name); },
            // What a bot does before it waits for the operator: a missing tool is made (the class the block needs: a sword for a cobweb, a pickaxe for stone), a missing item is fetched
            // from the containers (Ender Storage first). A function picks the script from the failed command.
            handlers: this.settings.scripts ? { missing_tool: (r) => this._toolScript(rec, r && r.detail && r.detail.block), missing_item: (r) => scriptLib.fetchScript(r && r.detail) } : null,
            scriptEnv: () => ({ sites: this.sites, policy: job.policy, box: job.spec.box, need: rec.missingTool }),
            onEvent: (ev, d) => {
                if (ev === 'unit') { this.health.unit(d); this.force.unit(rec.name, d.ok, d.reason, Date.now()); }
                if (ev === 'parked') { this.health.park(d); this.note('info', `${d.id} parked ${d.region} u${d.unit} (${d.reason}${d.detail && d.detail.stage ? ` at ${d.detail.stage}` : ''}${d.detail && (d.detail.why || d.detail.message) ? `: ${String(d.detail.why || d.detail.message).slice(0, 120)}` : ''}): ${d.why === 'same_failure' ? 'the same failure twice' : 'too many tries'}, the range goes on, the repair pass tries it again`, { job: job.id, cell: d.detail && d.detail.cell }); }
                if (ev === 'janitor_done') this.health.deposit(d);
                if (ev === 'janitor_failed') this.health.deposit({ failed: true });
                if (ev === 'unit' && d.ok) { rec.fixes = 0; rec.cool = 0; rec.autoTries = 0; this._clearGlow(rec); }
                // A problem is written down where it happens and the bot glows (problems.js): unit failures that are the unit's or the bot's own trouble,
                // failed repairs, scripts and janitor runs that gave up, a pit range that keeps refilling.
                if ((ev === 'unit' && !d.ok && !['cancelled', 'wrong_dimension'].includes(d.reason)) || ev === 'janitor_failed' || (ev === 'script' && !d.ok) || (ev === 'audit' && d.gaveUp) || ev === 'audit_failed') {
                    this._problem(rec, ev === 'unit' ? 'unit_failed' : ev, { reason: d.reason || d.ended, stage: d.detail && d.detail.stage, why: ev === 'script' ? (d.log || []).slice(-3).join('; ') : d.detail && (d.detail.why || d.detail.goal), block: d.detail && d.detail.block, item: d.detail && (d.detail.item || (Array.isArray(d.detail.tried) ? d.detail.tried.slice(0, 3).join('|') : undefined)), worn: d.detail && d.detail.worn, cell: d.detail && d.detail.cell, job: job.id, region: d.region, unit: d.unit });
                }
                if (ev === 'forfeit') this.note('warn', `${d.id} gave up its post ${d.region}: four units in a row failed on the way to it; it is offered another one near where it stands`, { job: job.id });
                if (ev === 'wrong_dimension') this.note('warn', `${d.id} is in ${d.have}, the job ${job.id} is in ${job.spec.dim}: the worker stops and the bot goes back through the gate`, { job: job.id });
                if (ev === 'defend' && d.fought) this.note('info', `${rec.name} defended itself: ${d.killed}/${d.fought} killed`, { job: job.id });
                if (ev === 'audit') this.note(d.gaveUp ? 'warn' : 'info', `${d.id} range check: ${d.reopened} unit(s) sent back, ${d.gaveUp} given up on`, { job: job.id, first: d.first });
                if (ev === 'layer_check' && (d.reopened || d.leftover || d.error)) this.note(d.error ? 'warn' : 'info', `${d.id} layer ${d.layer} (y ${d.y}) of ${d.region} checked before the next one is opened: ${d.checked} units read, ${d.reopened} sent back to work (blocks left in them), ${d.leftover} given up on${d.unknown ? `, ${d.unknown} cells not loaded` : ''}${d.error ? `, check failed: ${d.error}` : ''}`, { job: job.id, first: d.first });
                if (ev === 'sweep') this.note(d.unknown || d.travelled ? 'info' : 'debug', `${d.id} final sweep of ${d.region} (round ${d.round}): ${d.checked} units read, ${d.reopened} sent back${d.gaveUp ? `, ${d.gaveUp} given up on` : ''}${d.unknown ? `, ${d.unknown} cells not loaded${d.travelled ? ` (walk: ${d.travelled})` : ''}` : ''}`, { job: job.id, first: d.first });
                if (ev === 'sent_back') this.note(d.ok ? 'info' : 'debug', `${d.id} put back on its feet (${d.why}): ${d.ok ? 'ok' : d.reason || 'refused'}`, { job: job.id });
                if (ev === 'temp_cleaned') this.note('info', `${d.id} removed ${d.n} temporary block(s)`, { job: job.id });
                if (ev === 'recover') this.note('debug', `${d.id} fix level ${d.streak + 1} after ${d.reason}`, { job: job.id });
                if (ev === 'unit') {                                                    // a record of what happened, for the job's detail view (why does it stop?)
                    const e = rec.bot && rec.bot.entity && rec.bot.entity.position;
                    (job.recent = job.recent || []).push({ t: Date.now(), bot: d.id, region: d.region, unit: d.unit, ok: d.ok, reason: d.reason || null, ms: d.ms, stage: d.detail && d.detail.stage, cell: d.detail && d.detail.cell, why: d.detail && (d.detail.why || d.detail.goal), pos: e ? [Math.round(e.x * 10) / 10, Math.round(e.y * 10) / 10, Math.round(e.z * 10) / 10] : null, hp: rec.bot && rec.bot.health });
                    if (job.recent.length > 120) job.recent.shift();
                }
                if (ev === 'unit' && !d.ok) {
                    rec.missing = d.reason === 'missing_item' && d.detail && typeof d.detail.item === 'string' && ITEM_ID.test(d.detail.item) ? d.detail.item : null;      // String(undefined) passes ITEM_ID: Work5 "waited for undefined" until somebody pressed Resume (2026-11-09)
                    rec.missingTool = d.reason === 'missing_tool' && d.detail && typeof d.detail.block === 'string' ? d.detail.block : null;
                    if (d.reason === 'missing_tool' || d.reason === 'missing_item') {          // the bot is short of something: say WHAT (the problem list said only "missing_tool")
                        const what = rec.missingTool || (d.detail && (d.detail.item || d.detail.block)) || '?', key = `${d.reason}:${what}`;
                        if (Date.now() - ((rec._needNoted = rec._needNoted || {})[key] || 0) > 300000) { rec._needNoted[key] = Date.now(); this.note('warn', `${rec.name} is short of ${d.reason === 'missing_tool' ? 'a tool for' : 'an item:'} ${String(what).replace('minecraft:', '')} (unit ${d.region} u${d.unit}${d.detail && d.detail.worn ? `, only worn ${d.detail.worn}` : ''})`, { job: job.id }); }
                    }
                    this.note('debug', `${d.id} ${d.region} u${d.unit} ${d.reason}`, { job: job.id, detail: d.detail });
                }
                if (ev === 'janitor_failed') this.note('debug', `${d.id} janitor ${d.reason}`, { job: job.id });
                if (ev === 'script') this.note(d.ok ? 'info' : 'warn', `${d.id} script ${d.name} for ${d.reason}: ${d.ended}${d.log && d.log.length ? ` (${d.log.slice(-12).join('; ')})` : ''}`, { job: job.id });
                if (ev === 'rescue' && (d.filled || d.surfaced)) this.note('info', `${d.id} water rescue: ${d.surfaced ? 'to the shore, ' : ''}${d.filled} filled${d.ok ? '' : ` (${d.reason})`}`, { job: job.id });
            },
        }).then((res) => this._workerEnded(job, rec, res, cancel), (e) => this._workerEnded(job, rec, { ended: 'error', error: String(e.message).slice(0, 160) }, cancel));
    }

    /** Auto-kit: a bot that ran out of something gets exactly that (two stacks) or the kit, and goes on. */
    async _restock(job, rec, reason) {
        if (reason === 'missing_item' && rec.missing) {
            await this.rcon(`give ${rec.name} ${rec.missing.includes(':') ? rec.missing : 'minecraft:' + rec.missing} 128`);
            this.note('info', `restock for ${rec.name}: ${rec.missing} x128`);
        } else await this.kitBot(rec.name, { quiet: false });
        rec.retired = null; rec.missing = null;
        this._resume(rec);
        this._dirty();
    }

    /**
     * The script that makes the tool `block` needs (owner 2026-11-09: "waiting for a sword or shears (to break cobweb)" came back all day, the only script made pickaxes): replace-tool
     * (pickaxe), replace-sword, replace-axe or replace-shovel by the registry's harvest tools. A block nothing the bot can make breaks (shears only): none, the bot waits. No
     * registry data: the pickaxe script, as before.
     */
    _toolScript(rec, block) {
        const reg = rec && rec.bot && rec.bot.registry;
        const cls = scriptLib.craftClassFor(reg, block);
        if (!cls && scriptLib.toolClassesOf(reg, block).length) return null;
        return this.scripts.get(scriptLib.toolScriptName(cls || 'pickaxe')) || this.scripts.get('replace-tool') || null;
    }

    _toolClass(rec, block) {
        const reg = rec.bot && rec.bot.registry, b = reg && reg.blocksByName[block];
        if (!b || !b.harvestTools) return null;
        return [...new Set(Object.keys(b.harvestTools).map((id) => reg.items[id] && reg.items[id].name).filter(Boolean).map((n) => n.split('_').pop()))].join(' or ') || null;
    }
    _canBreak(rec, block) {
        const reg = rec.bot.registry, b = reg.blocksByName[block];
        if (!b || !b.harvestTools) return true;
        const worn = (i) => { try { return require('../../skills/options').isWorn(rec.bot, i); } catch (_) { return false; } };       // a worn-out tool is no tool (the worker thinks so too)
        return rec.bot.inventory.items().some((i) => { const it = reg.itemsByName[i.name]; return it && b.harvestTools[it.id] && !worn(i); });
    }
    /** A bot that waits for a tool or an item goes back to work by itself as soon as the inventory has it (the operator gave it through the GUI). */
    _watchWaiting() {
        for (const rec of this.bots.values()) {
            if (rec.removed || !rec.retired || !rec.waitFor || rec.state !== 'online' || !rec.bot) continue;
            let ok = false;
            try {
                if (rec.waitFor.tool) ok = this._canBreak(rec, rec.waitFor.tool);
                else if (rec.waitFor.item) ok = rec.bot.inventory.items().some((i) => i.name === rec.waitFor.item.replace(/^minecraft:/, '') && i.count > 0);
            } catch (_) { ok = false; }
            if (ok) { rec.retired = null; rec.waitFor = null; rec.fixes = 0; this.note('info', `bot ${rec.name} has what it waited for: continues`); this._resume(rec); this._dirty(); }
            // Waiting for a tool is not waiting for the operator (owner 2026-11-07): every 15 s the bot tries the replace-tool script again (the tools chest, then
            // iron or stone made from what it carries), so a chest that was filled or a mined ingot gets it going without a click.
            else if (rec.waitFor.tool && !rec.script && !rec.worker && this.settings.scripts && Date.now() - (rec.replaceAt || 0) > Math.min(300000, 15000 * 2 ** Math.min(rec.replaceFails || 0, 5))) {      // 15 s, 30 s, ... up to 5 min while nothing works (an empty chest)
                rec.replaceAt = Date.now();
                const sc = this._toolScript(rec, rec.waitFor.tool);
                if (!sc) continue;                                                     // nothing the bot can make breaks this block: it waits for a tool from the operator
                this.runScript(rec.name, sc.name).then((r) => { rec.replaceFails = r.ok ? 0 : (rec.replaceFails || 0) + 1; this.note(r.ok ? 'info' : 'warn', `${rec.name} ${sc.name} while waiting: ${r.ended}${r.log && r.log.length ? ` (${r.log.slice(-12).join('; ')})` : ''}`); }, (e) => this.note('debug', `${rec.name} replace-tool: ${e.message}`));
            }
        }
    }

    /**
     * The design rule (owner 2026-11-07, WORK-CONSOLE-v1 "no permanent retirement") as a supervisor: a bot that is online, belongs to a running job and does nothing
     * (no worker, no script, no operator command) is put back to work after a pause that grows with each try (6 s, 12 s ... 2 min) and starts again at the next finished unit.
     * Before this only some endings restarted themselves; a worker that ended 'stalled' or 'error', a restock that failed, a start that threw, or a bot whose job
     * came back after a restart stayed idle until somebody pressed Resume. A bot that waits for a tool or an item the operator gives keeps waiting, but looks again every 5 minutes.
     */
    _watchResume() {
        const now = Date.now();
        for (const rec of this.bots.values()) {
            if (rec.removed || rec.state !== 'online' || !rec.job || rec.worker || rec.script || (rec.cmd && rec.cmd.status === 'running')) { rec.idleSince = 0; continue; }
            const job = this.jobs.get(rec.job);
            if (!job || job.state !== 'running' || !job.bots.has(rec.name) || (job.impl && job.impl.ledger && job.impl.ledger.finished())) { rec.idleSince = 0; continue; }
            if (rec.retired && /^cooling/.test(rec.retired) && rec.coolTimer) continue;      // has its own timer
            if (!rec.idleSince) { rec.idleSince = now; continue; }
            const waiting = !!rec.waitFor, pause = waiting ? 300000 : Math.min(120000, 6000 * 2 ** Math.min(rec.autoTries || 0, 4));
            if (now - rec.idleSince < pause) continue;
            rec.autoTries = (rec.autoTries || 0) + 1; rec.idleSince = 0;
            this.note('info', `bot ${rec.name} was idle on running job ${job.id}${rec.retired ? ` (${String(rec.retired).slice(0, 60)})` : ''}: resumed automatically (try ${rec.autoTries})`);
            rec.retired = null; rec.waitFor = null; rec.missing = null; rec.fixes = 0;
            this._resume(rec); this._dirty();
        }
    }

    /** Every bot of `job` that has no worker and has not run the job's end yet is un-retired and started (its worker takes the end at once). True when one was started. */
    _endPass(job) {
        let n = 0;
        for (const name of job.bots) {
            const rec = this.bots.get(name);
            if (!rec || rec.removed || rec.state !== 'online' || rec.worker || rec.endFor === job.id) continue;
            rec.endFor = job.id; rec.retired = null; rec.waitFor = null; rec.missing = null; clearTimeout(rec.coolTimer);
            this._startWorker(job, rec); if (rec.worker) n++;
        }
        return n > 0;
    }

    /** The run's time is over before the job (a test harness): the pit's wrap-up (pit.js wrapUp: nothing claimed, the end at once) for every bot, those out of their loop too. */
    wrapJob(id) {
        const job = this.jobs.get(id);
        // a construct job: the build's wrap-up (job.js wrapUp: only the temporary blocks are work from now on; the crew keeps driving)
        if (job && job.kind === 'construct' && job.impl && job.impl.build) { job.impl.build.wrapUp(); return true; }
        if (!job || job.state !== 'running' || !job.impl || !job.impl.wrapUp) return false;
        job.impl.wrapUp();
        // the unit each bot is in stops now (env.js causeNow 'wrap-up'), so the end's cleanup starts at once, not after a walk of minutes
        for (const n of job.bots) { const rec = this.bots.get(n); if (rec && rec.worker && rec.bot) rec.bot.__stopUnit = true; }
        this.note('info', `job ${job.id}: wrapping up (the run's time is over)`);
        if (![...job.bots].some((n) => this.bots.get(n)?.worker)) this._maybeFinish(job); else this._endPass(job);
        this._dirty();
        return true;
    }

    /** Un-retire a bot (after a kit, materials, or a look in the game) and put it back to work. */
    resumeBot(name) {
        const rec = this.bots.get(name);
        need(rec && !rec.removed, `no bot ${name}`, 404);
        rec.retired = null; rec.missing = null; rec.waitFor = null; rec.fixes = 0; rec.cool = 0; clearTimeout(rec.coolTimer);
        this._resume(rec);
        this._dirty();
        return this._botView(rec);
    }

    _stopWorker(rec) { if (rec.worker) { rec.worker.cancel.cancelled = true; } }

    _workerEnded(job, rec, res, cancel) {
        if (rec.worker && rec.worker.cancel === cancel) rec.worker = null;
        if (rec.bot && !rec.worker) rec.bot.__mineBox = null;
        this.note('debug', `bot ${rec.name} ended: ${res.ended}`, { job: job.id, res });
        const L = job.impl.ledger;
        if (job.state === 'running' && !cancel.cancelled) {
            if (res.ended === 'wrong_dimension') setTimeout(() => this._resume(rec), 2000);        // _startWorker walks it to the gate of the job's dimension (_enterDim); a failed entry is retried by _watchResume
            else if (res.ended === 'died') setTimeout(() => this._resume(rec), 4000);           // respawn event restarts it as well; whichever comes first wins
            else if (res.ended === 'unhealthy') {
                const missing = res.last === 'missing_item' || res.last === 'missing_tool';
                if (missing && this.settings.autoKit && this.o.rcon && (rec.fixes = (rec.fixes || 0) + 1) <= 5) { this._restock(job, rec, res.last).catch((e) => { rec.retired = `retired: ${res.last} (restock failed: ${String(e.message).slice(0, 80)})`; this._dirty(); }); return; }
                // A build crew gets its materials from chests: a failed trip (a chest not in sight, another bot in the way, a chest being emptied) is a reason to try again in a moment, not to wait for the operator
                // for ever (TASK-20261121-071, live: two of six builders "waiting for redstone" while the chests held 400).
                if (missing && job.kind === 'build' && (() => { try { return this.sites.sources(null).length > 0; } catch (_) { return false; } })()) { rec.waitFor = null; res.last = 'supply'; }          // (only where the crew has chests to fetch from: without any, the operator is the supply)
                if (res.last === 'missing_tool' && rec.missingTool) {
                    const cls = this._toolClass(rec, rec.missingTool);
                    rec.waitFor = { tool: rec.missingTool };
                    rec.retired = `waiting for ${cls ? 'a ' + cls : 'a tool'} (to break ${rec.missingTool.replace('minecraft:', '')}): give one in Inventory and it continues by itself`;
                } else if (res.last === 'missing_item' && rec.missing) {
                    rec.waitFor = { item: rec.missing };
                    rec.retired = `waiting for ${rec.missing.replace('minecraft:', '')}: give some in Inventory and it continues by itself`;
                } else {                                              // owner 2026-11-07: never retired for good; a short rest, then it tries again, as often as it takes
                    // Repeated failures after fixes and waits: rest a minute, then try again by itself (up to six times in a row).
                    rec.cool = (rec.cool || 0) + 1; rec.retired = `cooling down after ${res.last || 'repeated failures'} (try ${rec.cool}), resumes by itself`;
                    const coolFor = this.o.coolMs * Math.min(24, 2 ** Math.min(rec.cool - 1, 6));      // 5 s, 10, 20, 40, 80, 120 s: a bot that fails over and over (nothing to seal with, no way out) stops hammering the same thing; one finished unit resets it
                    clearTimeout(rec.coolTimer);
                    rec.coolTimer = setTimeout(() => { if (!rec.removed && rec.retired && rec.retired.startsWith('cooling')) { rec.retired = null; this._resume(rec); this._dirty(); } }, coolFor);
                    rec.coolTimer.unref?.();
                }
                this.note('warn', `bot ${rec.name} ${rec.retired}`);
            }
            else if (res.ended === 'stalled') this.note('warn', `bot ${rec.name}: nothing claimable and nothing running (job ${job.id})`);
            else if (res.ended === 'error') { rec.retired = `error: ${res.error}`; this.note('warn', `bot ${rec.name} ${rec.retired}`); }
        }
        if (job.state === 'running' && L.finished()) this._maybeFinish(job);
        else if (cancel.cancelled && job.state === 'running' && rec.job === job.id) this._resume(rec);       // stopped by a pause that was resumed before it ended
        this._dirty();
    }

    /**
     * Every few seconds: a finished job that still has stuck units gets another round when its time has come (setting `autoRepair`, on by default). The crew that is free then does it
     * (else any idle bot); the job runs again, its quick repair passes included, and ends again. After the last round (`gaveUp`) only the Retry button starts it.
     */
    _watchRepair() {
        if (this.settings.autoRepair === false) return;
        const now = Date.now();
        for (const job of this.jobs.values()) {
            const a = job.auto;
            if (job.state !== 'finished' || !a || a.gaveUp || now < a.next) continue;
            const L = job.impl.ledger;
            if (!L.stuck.some(RETRIABLE)) { a.gaveUp = true; continue; }
            const free = (r) => r && !r.removed && r.state === 'online' && !r.job && !r.worker && !r.script && !(r.cmd && r.cmd.status === 'running');
            let bots = (job.crew || []).map((n) => this.bots.get(n)).filter(free);
            if (!bots.length) bots = [...this.bots.values()].filter(free).slice(0, 4);
            if (!bots.length) { a.next = now + 60000; continue; }                                  // nobody free: look again in a minute, the round is not used up
            const n = L.requeueStuck(now, RETRIABLE);
            a.n++; a.next = now + AUTO_REPAIR_MIN[Math.min(a.n, AUTO_REPAIR_MIN.length - 1)] * 60000; a.gaveUp = a.n >= AUTO_REPAIR_MIN.length;
            if (!n) continue;
            job.state = 'paused'; job.repairs = 0; job.bots.clear();
            for (const r of bots) { r.job = job.id; r.retired = null; job.bots.add(r.name); }
            this.note('info', `job ${job.id}: automatic retry ${a.n} of ${AUTO_REPAIR_MIN.length} (${n} stuck units, ${bots.length} bots)`);
            try { this.startJob(job.id); } catch (e) { this.note('warn', `job ${job.id}: automatic retry failed to start: ${String(e.message).slice(0, 100)}`); }
        }
    }

    _maybeFinish(job) {
        if ([...job.bots].some((n) => this.bots.get(n)?.worker)) return;                   // wait for the last worker
        const L = job.impl.ledger;
        // A pit's end (its cleanup: the movement blocks, nav's sweep) runs in each bot's worker; a bot that was out of its loop then (waiting for a tool or an item, cooling down after
        // failures) is put back to work once for it, before the job is called finished (TASK-20261125-075: its last pillars stood, mine_b mb075e w2 and mb075d w4)
        if (job.impl.kind === 'pit' && L.finished() && this._endPass(job)) return;
        if (L.stuck.some(RETRIABLE) && job.repairs < QUICK_REPAIRS) {                      // quick repair passes while the crew is still there (some problems pass by themselves): 3, 6, 12, 24, 48, 60 s
            job.repairs++;
            const wait = Math.min(60000, this.o.repairMs * 2 ** (job.repairs - 1));
            this.note('info', `job ${job.id}: ${L.stuck.length} stuck units, repair pass ${job.repairs} of ${QUICK_REPAIRS} in ${Math.round(wait / 1000)} s`);
            setTimeout(() => {
                if (job.state !== 'running') return;
                const n = L.requeueStuck(Date.now(), RETRIABLE);
                if (n) for (const name of job.bots) this._startWorker(job, this.bots.get(name));
                else this._maybeFinish(job);
            }, wait).unref?.();
            return;
        }
        job.state = 'finished'; job.ended = Date.now();
        // Stuck units that remain are tried again by themselves later, with a growing pause, by whoever of the crew is free then (_watchRepair): nobody has to press Retry (owner 2026-11-10).
        job.crew = [...job.bots];
        if (L.stuck.length) job.auto = { n: job.auto ? job.auto.n : 0, next: Date.now() + AUTO_REPAIR_MIN[Math.min(job.auto ? job.auto.n : 0, AUTO_REPAIR_MIN.length - 1)] * 60000, gaveUp: !L.stuck.some(RETRIABLE) };
        else job.auto = null;
        if (job.kind === 'build') {
            const rec = [...job.bots].map((n) => this.bots.get(n)).find((r) => r && r.state === 'online');
            if (rec) { try { job.diff = job.impl.diff(require('../../skills/world').fromBot(rec.bot)).length; } catch (_) { /* world not readable */ } }
        }
        const crew = [...job.bots];
        for (const n of job.bots) { const rec = this.bots.get(n); if (rec && rec.job === job.id) rec.job = null; }
        job.bots.clear();
        this.note('info', `job ${job.id} finished: ${JSON.stringify(L.progress())}${job.diff !== null ? ` diff ${job.diff}` : ''}`);
        this._endDump(job, crew).catch((e) => this.note('warn', `job ${job.id} end-of-job dump failed: ${String(e.message).slice(0, 120)}`));
    }

    /**
     * The dump at the end of a job (owner 2026-11-09; setting `endDump`, on by default): every bot of the crew puts what it carries, except tools and containers, into the Ender chest
     * of the colours in `endDumpEnder` (white / white / white) and what does not fit into the chest the upkeep would use (bot/enddump.js). Only a FINISHED pit or build triggers it,
     * never a command like Move; a cancelled job does not. Three bots at a time (the chest has one door). The bot is held (rec.worker) so that nothing else starts on it meanwhile.
     */
    async _endDump(job, names) {
        if (this.settings.endDump === false) return;
        const { endDump } = require('../bot/enddump'), janitor = require('../bot/janitor');
        const todo = names.map((n) => this.bots.get(n)).filter((r) => r && !r.removed && r.state === 'online' && r.bot && !r.worker && !r.script && !r.job);
        const one = async (rec) => {
            const cancel = { cancelled: false };
            rec.worker = { cancel, job: job.id, since: Date.now(), dump: true }; this._dirty();
            try {
                const env = this.envFactory(rec.bot, cancel, { worker: true });
                if (env && env.configure) env.configure({ retireWorn: !!this.settings.retireWorn, defend: this.settings.defend !== false, planNodes: this.o.planNodes || 6000 });
                const policy = job.policy || janitor.pitPolicy({ sites: () => this.sites });
                const r = await endDump(env, { sites: this.sites, policy, freq: this.settings.endDumpEnder, box: job.kind === 'pit' ? job.spec.box : null });
                const n = r.dumped.reduce((a, d) => a + d.count, 0);
                this.note(r.ok ? 'info' : 'warn', `${rec.name} end-of-job dump (${job.id}): ${n} items in ${r.dumped.length} deposits${r.left.length ? `, ${r.left.length} stacks stay in the pack (${r.reason}${r.detail && r.detail.why ? `: ${r.detail.why}` : ''})` : ''}`, { job: job.id, left: r.left.slice(0, 6) });
                if (env && env.dispose) env.dispose();
            } finally { if (rec.worker && rec.worker.cancel === cancel) rec.worker = null; this._dirty(); }
        };
        const queue = todo.slice();
        await Promise.all([0, 1, 2].map(async () => { for (let rec = queue.shift(); rec; rec = queue.shift()) { try { await one(rec); } catch (e) { this.note('warn', `${rec.name} end-of-job dump failed: ${String(e.message).slice(0, 120)}`); } } }));
    }
}

/** A failure a retry cannot change: the block is a fixture (never broken) or the arguments are wrong. Everything else (a path, water, a missing tool, a timeout) may be different later. */
const RETRIABLE = (s) => !['protected', 'invalid_args'].includes(s.reason);
const QUICK_REPAIRS = 6;
const AUTO_REPAIR_MIN = [2, 5, 10, 20, 40, 60];            // minutes before automatic round 1, 2, ...; after the last the job is left as it is (the Retry button still works)

module.exports = { WorkersPart, RETRIABLE, AUTO_REPAIR_MIN };
