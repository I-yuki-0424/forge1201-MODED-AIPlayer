'use strict';
// Server-side replays of a harness run (TASK-20261130-086, docs/implemented/TEST-WORLDS-T26.md "Replays"). Test code. ServerReplay (a server mod of the test worlds, docker/tw/<profile>.json
// "replayMods") records each bot as a player, from the server's view distance: `/replay start players <bot>` over RCON when the test begins, `/replay stop players <bot>` when it ends.
// The server writes /replays/players/<bot>/<date-time>.mcpr into raw/w<N>/ (docker/tw/compose.yaml, docker/tw/server-replay.json); this module waits until the files are saved, names them
// <test>-<RUN>-w<N>-<bot>.mcpr in /replays (= /mnt/data/forgeaip-play/t26/replays, run.sh and dev.sh mount it), and keeps or deletes them by src/debug/replay_keep.js, under a lock, in index.json.
// REPLAY=0 records nothing; without the /replays mount (a run not started by run.sh / dev.sh) nothing is recorded either. A failure here never fails a test: it is logged and skipped.
const fs = require('fs'), path = require('path'), crypto = require('crypto');
const K = require('../../src/debug/replay_keep');

const ROOT = process.env.REPLAY_DIR || '/replays';
const strip = (s) => String(s).replace(/\x1b\[[0-9;]*m/g, '').replace(/§./g, '');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (m) => console.log(`[replay] ${m}`);

/** The lock of index.json: a directory (atomic), taken over when older than 3 minutes (a harness killed while holding it). */
async function withLock(fn) {
    const lock = path.join(ROOT, '.lock'), t0 = Date.now();
    for (;;) {
        try { fs.mkdirSync(lock); break; } catch (e) {
            if (e.code !== 'EEXIST') throw e;
            try { if (Date.now() - fs.statSync(lock).mtimeMs > 180000) { fs.rmdirSync(lock); continue; } } catch (_) { continue; }
            if (Date.now() - t0 > 120000) throw new Error('replay index lock held for 2 minutes');
            await sleep(250 + Math.random() * 500);
        }
    }
    try { return await fn(); } finally { try { fs.rmdirSync(lock); } catch (_) { /* gone */ } }
}

function readIndex() {
    try { const j = JSON.parse(fs.readFileSync(path.join(ROOT, 'index.json'), 'utf8')); if (j && Array.isArray(j.entries)) return j; } catch (_) { /* none yet or broken: start over */ }
    return { v: 1, entries: [] };
}
function writeIndex(ix) { const p = path.join(ROOT, 'index.json'); fs.writeFileSync(p + '.tmp', JSON.stringify(ix, null, 1)); fs.renameSync(p + '.tmp', p); }

function sha256(file) { const h = crypto.createHash('sha256'), fd = fs.openSync(file, 'r'), b = Buffer.alloc(1 << 20); let n; try { while ((n = fs.readSync(fd, b, 0, b.length, null)) > 0) h.update(b.subarray(0, n)); } finally { fs.closeSync(fd); } return h.digest('hex'); }

/** The names inside a zip, read from its tail (1 MB, enough for the central directory of a replay). */
function zipNamesOf(file) {
    const size = fs.statSync(file).size, len = Math.min(size, 1 << 20), b = Buffer.alloc(len), fd = fs.openSync(file, 'r');
    try { fs.readSync(fd, b, 0, len, size - len); } finally { fs.closeSync(fd); }
    return K.zipNames(b, size);
}

/** The .mcpr files of the kept folder and the raw folders, with size and date (the strays are those no index entry names). */
function listAll() {
    const out = [];
    const walk = (d, rel) => { let es = []; try { es = fs.readdirSync(d, { withFileTypes: true }); } catch (_) { return; } for (const e of es) { const p = path.join(d, e.name), r = rel ? `${rel}/${e.name}` : e.name; if (e.isSymbolicLink()) continue; if (e.isDirectory()) walk(p, r); else if (e.isFile() && /\.mcpr$/.test(e.name)) { const s = fs.statSync(p); out.push({ name: r, size: s.size, date: s.mtimeMs }); } } };
    walk(ROOT, '');
    return out;
}

/**
 * Start recording `names` on world `world` (RCON `S`). Returns null when recording is off, else {end(), finish(report)}: end() stops the recordings (the server saves them), finish() waits for the
 * files, names them, decides by the report (lib.js reporter's last write) and returns the decision. A bot that reconnects is recorded again (a check every 20 s).
 */
function start(S, names, { world, run, script } = {}) {
    if (process.env.REPLAY === '0' || !fs.existsSync(ROOT) || !world) return null;
    const raw = path.join(ROOT, 'raw', `w${world}`, 'players'), t0 = Date.now();
    const begin = async (n) => { const o = strip(await S.cmd(`replay start players ${n}`)); return o; };
    // one command at a time: answers of parallel commands on the shared RCON were seen mixed up (a 'tick query' answer for a 'replay start')
    const first = (async () => { const o = []; for (const n of names) o.push(await begin(n).catch((e) => `error ${e.message}`)); log(`start ${names.join(',')} on w${world}: ${o.map((x) => x.trim().slice(0, 60)).join(' | ')}`); return o; })();
    let stopped = false;
    const iv = setInterval(async () => { if (stopped) return; for (const n of names) { try { const o = strip(await S.cmd(`replay start players ${n}`)); if (/started [1-9]/i.test(o)) log(`${n} recorded again (it reconnected): ${o.trim().slice(0, 80)}`); } catch (_) { /* the next round */ } } }, 20000);
    iv.unref();
    return {
        names, t0,
        /** Settles once the first `replay start` of every bot has answered (lib.js open() waits for it: B4, TASK-20261208-094). */
        ready: first.then(() => undefined, () => undefined),
        /** End the recordings (the server saves them); called while the bots are still on the server. */
        async end() {
            if (stopped) return; stopped = true; clearInterval(iv);
            await first;
            for (const n of names) { try { const o = strip(await S.cmd(`replay stop players ${n}`)); if (!/stop/i.test(o)) log(`stop ${n}: ${o.trim().slice(0, 100)}`); } catch (e) { log(`stop ${n}: ${e.message}`); } }
        },
        /** Wait for the saved files, name them, keep or delete them by `report`; returns the decision (null when no file came). */
        async finish(report) {
            await this.end();
            // the server saves asynchronously (compressing the raw recording): wait until every bot's new files exist and keep their size for 3 s, at most 5 minutes
            const mine = () => { const fs0 = []; for (const n of names) { let es = []; try { es = fs.readdirSync(path.join(raw, n)); } catch (_) { continue; } for (const f of es) { const p = path.join(raw, n, f); let s; try { s = fs.statSync(p); } catch (_) { continue; } if (s.isFile() && /\.mcpr$/.test(f) && s.mtimeMs >= t0 - 2000) fs0.push({ bot: n, p, size: s.size }); } } return fs0; };
            const pending = () => { for (const n of names) { let es = []; try { es = fs.readdirSync(path.join(raw, n)); } catch (_) { continue; } if (es.some((f) => !/\.mcpr$/.test(f))) return true; } return false; };
            let last = '', same = 0; const w0 = Date.now();
            while (Date.now() - w0 < 300000) {
                const cur = mine(), key = cur.map((f) => `${f.p}:${f.size}`).sort().join('|');
                if (cur.length >= names.length && !pending() && key === last) { if (++same >= 3) break; } else same = 0;
                last = key; await sleep(1000);
            }
            const got = mine();
            if (!got.length) { log(`no replay file of ${names.join(',')} on w${world} (the mod is not on this world? up.sh with REPLAY=0?)`); return null; }
            const sum = K.summarize(report), test = (report && report.test) || path.basename(script || 'harness', '.js'), runId = (report && report.run) || run;
            return withLock(async () => {           // the files are named inside the lock: another world's harness never sees them unindexed
                const files = [], seen = {};
                for (const f of got.sort((a, b) => a.p.localeCompare(b.p))) {
                    const names0 = zipNamesOf(f.p);
                    if (!K.validReplay(names0)) { log(`${f.p}: not a valid replay (entries ${JSON.stringify(names0)}), deleted`); try { fs.unlinkSync(f.p); } catch (_) { /* gone */ } continue; }
                    const k = seen[f.bot] = (seen[f.bot] == null ? 0 : seen[f.bot] + 1);
                    const name = K.fileName(test, runId, world, f.bot, k), dst = path.join(ROOT, name);
                    fs.renameSync(f.p, dst); try { fs.chownSync(dst, 0, 0); fs.chmodSync(dst, 0o644); } catch (_) { /* not root: leave it */ }
                    files.push({ name, bot: f.bot, size: fs.statSync(dst).size, sha256: sha256(dst) });
                }
                const cand = { test, run: runId, world, seed: report && report.seed != null ? ((/-?\d{2,}/.exec(String(report.seed)) || [String(report.seed)])[0]) : null, control: (report && report.control) || null, pin: process.env.REPLAY_PIN || null, date: Date.now(),
                    profile: (report && report.profile) || process.env.TW_PROFILE || null, sha: process.env.RUN_SHA || null, result: report && report.json || null, ...sum, files };
                const ix = readIndex(), named = new Set(ix.entries.flatMap((e) => (e.files || []).map((f) => f.name)).concat(files.map((f) => f.name)));
                // strays: unindexed files in the kept folder, and raw files only once they are old (a raw file may be another world's recording in progress)
                const strays = listAll().filter((f) => !named.has(f.name) && (!f.name.startsWith('raw/') || Date.now() - f.date > K.DEFAULTS.strayMs));
                const d = K.decide(ix, cand, strays, Date.now());
                for (const n of d.remove) { try { fs.unlinkSync(path.join(ROOT, n)); } catch (e) { if (e.code !== 'ENOENT') log(`delete ${n}: ${e.message}`); } }
                writeIndex(d.index);
                log(`${test} ${runId} w${world} ${sum.verdict} ${sum.passed}/${sum.total}: ${d.kept ? 'KEPT' : 'not kept'} (${d.why}); ${files.length} file(s), ${(files.reduce((s, f) => s + f.size, 0) / 1e6).toFixed(1)} MB; removed ${d.remove.length}; folder ${(d.totalBytes / 1e9).toFixed(2)} GB`);
                return d;
            });
        },
    };
}

module.exports = { start, ROOT };
