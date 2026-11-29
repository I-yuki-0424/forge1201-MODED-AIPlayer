'use strict';
// The file hand-off of a test harness's bots to its world's console (owner 2026-11-30: "the test servers' bots are shown as players").
// A harness (scripts/t26/*.js) runs its own WorkService in its own process; the console cannot see it. So the harness WRITES, the console READS, through a folder and nothing else
// (no listener in the harness, no route into it):
//   <base>/<run>-<pid>/roster.json    { v: 1, run, script, pid, world, started, at (heartbeat), ended?, bots: [{ name, state, job, cmd, cmdStatus }] }, rewritten every 5 s (tmp + rename)
//   <base>/<run>-<pid>/events.jsonl   the harness's brain events (src/debug/brain.js), one JSON per line; past MAX_FILE it is renamed to events.jsonl.1 (one old file kept, the reader skips it)
// The console (scripts/t26/console.sh test N mounts the folder read-only as WORK_HARNESS_DIR) lists a run's bots while its heartbeat is fresh (FRESH_MS) and merges its events into its own
// trace, tagged `src: h:<run>-<pid>`. Read-only: those bots are not in the service's roster, so no control route can reach them. Every field is matched by a closed pattern; a line or a roster
// that does not match is dropped. A poll stats the files and reads only what was added, never more than the last TAIL bytes, at most MAX_EVENTS events, and at most once every MIN_POLL_MS.
const fs = require('fs'), path = require('path');
const brain = require('./brain');

const FRESH_MS = 30000, MIN_POLL_MS = 2000, TAIL = 256 * 1024, MAX_EVENTS = 500, MAX_FILE = 1024 * 1024, MAX_ROSTER = 64 * 1024, MAX_LINE = 4096, MAX_DIRS = 16, KEEP_MS = 3600000;
const BOT = /^[A-Za-z0-9_]{3,16}$/, DIR = /^[A-Za-z0-9_.-]{1,64}$/, RUN = /^[A-Za-z0-9_.-]{1,64}$/, NAME = /^[A-Za-z0-9_.:@-]{1,64}$/, REASON = /^[A-Za-z0-9_.:\- ]{1,80}$/, CID = /^w\d{1,9}$/;
const JOB = /^[A-Za-z0-9_.:-]{1,48}$/, CMD = /^[a-z0-9_]{1,32}$/, CMD_STATUS = /^[a-z_]{1,16}$/, STATES = new Set(['online', 'offline', 'connecting']);
const int = (x, lo, hi) => Number.isInteger(x) && x >= lo && x <= hi;
const opt = (x, re) => x === null || x === undefined || (typeof x === 'string' && re.test(x));

/** A roster file's text -> the roster, or null when it does not match (a bot entry that does not match is dropped alone). */
function parseRoster(text, now = Date.now()) {
    if (typeof text !== 'string' || text.length > MAX_ROSTER) return null;
    let r; try { r = JSON.parse(text); } catch (_) { return null; }
    if (!r || typeof r !== 'object' || r.v !== 1 || typeof r.run !== 'string' || !RUN.test(r.run) || !opt(r.script, RUN) || !int(r.pid, 1, 4194304) || !int(r.world, 0, 99)) return null;
    if (!int(r.started, 0, now + 60000) || !int(r.at, 0, now + 60000) || (r.ended !== undefined && typeof r.ended !== 'boolean') || !Array.isArray(r.bots) || r.bots.length > 64) return null;
    const bots = [];
    for (const b of r.bots) {
        if (!b || typeof b !== 'object' || typeof b.name !== 'string' || !BOT.test(b.name) || !STATES.has(b.state) || !opt(b.job, JOB) || !opt(b.cmd, CMD) || !opt(b.cmdStatus, CMD_STATUS)) continue;
        bots.push({ name: b.name, state: b.state, job: b.job || null, cmd: b.cmd || null, cmdStatus: b.cmdStatus || null });
    }
    return { run: r.run, script: r.script || null, pid: r.pid, world: r.world, started: r.started, at: r.at, ended: !!r.ended, bots };
}

/** One events line -> the event (brain.record's shape plus its time t), or null when it does not match. */
function parseEvent(line, now = Date.now()) {
    if (typeof line !== 'string' || !line || line.length > MAX_LINE) return null;
    let e; try { e = JSON.parse(line); } catch (_) { return null; }
    if (!e || typeof e !== 'object' || Array.isArray(e)) return null;
    if ((e.kind !== 'router' && e.kind !== 'expert') || typeof e.name !== 'string' || !NAME.test(e.name) || !opt(e.bot, BOT) || typeof e.ok !== 'boolean' || typeof e.skip !== 'boolean') return null;
    if (!opt(e.reason, REASON) || !opt(e.cid, CID) || typeof e.ms !== 'number' || !Number.isFinite(e.ms) || e.ms < 0 || e.ms > 1e7 || !int(e.t, now - 86400000, now + 60000)) return null;
    if (e.detail !== null && e.detail !== undefined && (typeof e.detail !== 'object' || JSON.stringify(e.detail).length > 1024)) return null;
    return { t: e.t, kind: e.kind, name: e.name, bot: e.bot || null, ok: e.ok, skip: e.skip, reason: e.reason || null, ms: e.ms, cid: e.cid || null, detail: e.detail === undefined ? null : e.detail };
}

/**
 * The complete lines added to `file` since `st` ({ ino, off }, updated in place), never more than the last `tail` bytes: a new file (rotated, or first seen) and a gap larger than `tail`
 * are read from size - tail, the partial first line dropped. A trailing line without its newline waits for the next poll. Symbolic links and non-files are refused.
 */
function readNew(file, st, tail = TAIL) {
    let s; try { s = fs.lstatSync(file); } catch (_) { return []; }
    if (!s.isFile()) return [];
    if (st.ino === s.ino && st.off === s.size) return [];                       // nothing new: one lstat, the usual case
    let off = st.off, cut = false;
    if (st.ino !== s.ino || s.size < st.off) { off = Math.max(0, s.size - tail); cut = off > 0; st.ino = s.ino; }
    else if (s.size - off > tail) { off = s.size - tail; cut = true; }
    const n = s.size - off; if (n <= 0) { st.off = s.size; return []; }
    let fd; try { fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0)); } catch (_) { return []; }
    let buf; try { buf = Buffer.alloc(n); const got = fs.readSync(fd, buf, 0, n, off); buf = buf.subarray(0, got); } catch (_) { return []; } finally { fs.closeSync(fd); }
    let start = 0;
    if (cut) { const i = buf.indexOf(10); if (i < 0) { st.off = off; return []; } start = i + 1; }
    const end = buf.lastIndexOf(10);
    if (end < start) { st.off = off + start; return []; }
    st.off = off + end + 1;
    return buf.subarray(start, end).toString('utf8').split('\n').filter(Boolean);
}

/** The console's side: the runs under `dir`, their fresh bots, their events merged into this process's brain trace. */
class HarnessFeed {
    constructor({ dir, freshMs = FRESH_MS, minPollMs = MIN_POLL_MS, tail = TAIL, maxEvents = MAX_EVENTS, ingest = brain.ingest } = {}) {
        this.o = { dir, freshMs, minPollMs, tail, maxEvents, ingest };
        this.runs = new Map();           // dir name -> { st: {ino, off}, roster }
        this.last = 0; this.dropped = 0; this.read = 0;
    }

    /** Read what changed (at most every minPollMs). Never throws. */
    poll(now = Date.now(), force = false) {
        if (!force && now - this.last < this.o.minPollMs) return;
        this.last = now;
        try {
            let names; try { names = fs.readdirSync(this.o.dir, { withFileTypes: true }).filter((d) => d.isDirectory() && DIR.test(d.name)).map((d) => d.name); } catch (_) { names = []; }
            const runs = [];
            for (const n of names) {
                let roster = null;
                try { const f = path.join(this.o.dir, n, 'roster.json'), s = fs.lstatSync(f); if (s.isFile() && s.size <= MAX_ROSTER && now - s.mtimeMs < KEEP_MS) roster = parseRoster(fs.readFileSync(f, 'utf8'), now); } catch (_) { roster = null; }
                if (roster && now - roster.at < KEEP_MS) runs.push({ n, roster });
            }
            runs.sort((a, b) => b.roster.at - a.roster.at);
            const keep = new Set(runs.slice(0, MAX_DIRS).map((r) => r.n));
            for (const k of [...this.runs.keys()]) if (!keep.has(k)) this.runs.delete(k);
            let budget = this.o.maxEvents;
            for (const { n, roster } of runs.slice(0, MAX_DIRS)) {
                let r = this.runs.get(n); if (!r) this.runs.set(n, r = { st: { ino: null, off: 0 }, roster });
                r.roster = roster;
                let lines = readNew(path.join(this.o.dir, n, 'events.jsonl'), r.st, this.o.tail);
                this.read += lines.length;
                if (lines.length > budget) { this.dropped += lines.length - budget; lines = lines.slice(-budget); }       // the newest are kept
                budget -= lines.length;
                for (const l of lines) { const e = parseEvent(l, now); if (e) this.o.ingest(e, `h:${n}`); else this.dropped++; }
            }
        } catch (_) { /* a feed must not stop the console */ }
    }

    /** The bots of the runs whose heartbeat is fresh (not ended), without the names in `exclude` (the console's own bots win a name clash). */
    bots(now = Date.now(), exclude = null) {
        this.poll(now);
        const out = [], seen = new Set();
        for (const [n, r] of this.runs) {
            const ro = r.roster; if (ro.ended || now - ro.at >= this.o.freshMs) continue;
            for (const b of ro.bots) { if (seen.has(b.name) || (exclude && exclude.has(b.name))) continue; seen.add(b.name); out.push({ ...b, run: ro.run, src: `h:${n}`, script: ro.script, started: ro.started, at: ro.at }); }
        }
        return out;
    }
}

/**
 * The harness's side: write the roster of `svc` (a WorkService) every `everyMs` and every brain event of this process to `<base>/<run>-<pid>/`. Returns { dir, stop() }.
 * Stale runs (no heartbeat for KEEP_MS) under `base` are removed first. Never throws past the start (a feed must not stop a test).
 */
function startFeed(svc, { base, run, script = null, world = 0, everyMs = 5000, flushMs = 1000, maxFile = MAX_FILE } = {}) {
    const name = `${String(run).replace(/[^A-Za-z0-9_.-]/g, '_').slice(0, 48)}-${process.pid}`, dir = path.join(base, name), started = Date.now();
    fs.mkdirSync(dir, { recursive: true });
    try { for (const d of fs.readdirSync(base, { withFileTypes: true })) { if (!d.isDirectory() || !DIR.test(d.name) || d.name === name) continue; const f = path.join(base, d.name, 'roster.json'); let old = true; try { old = Date.now() - fs.statSync(f).mtimeMs > KEEP_MS; } catch (_) { old = true; } if (old) fs.rmSync(path.join(base, d.name), { recursive: true, force: true }); } } catch (_) { /* pruning is a courtesy */ }
    const evFile = path.join(dir, 'events.jsonl'), rosterFile = path.join(dir, 'roster.json');
    let pending = [];
    // written in the shape the reader accepts (a free-text reason or name is folded into its pattern, not lost)
    const fold = (x, n) => (x ? String(x).replace(/[^A-Za-z0-9_.:\- ]/g, '_').slice(0, n) : null);
    const untap = brain.tap((ev) => { if (pending.length < 5000) pending.push(JSON.stringify({ t: ev.t, kind: ev.kind, name: fold(ev.name, 64).replace(/ /g, '_'), bot: ev.bot && BOT.test(ev.bot) ? ev.bot : null, ok: ev.ok, skip: ev.skip, reason: fold(ev.reason, 80), ms: ev.ms, cid: ev.cid && CID.test(ev.cid) ? ev.cid : null, detail: ev.detail })); });
    const flush = () => {
        if (!pending.length) return;
        const text = pending.join('\n') + '\n'; pending = [];
        try { let size = 0; try { size = fs.statSync(evFile).size; } catch (_) { size = 0; } if (size + text.length > maxFile) fs.renameSync(evFile, `${evFile}.1`); } catch (_) { /* rotate next time */ }
        try { fs.appendFileSync(evFile, text); } catch (_) { /* lost: a trace only */ }
    };
    const roster = (ended = false) => {
        const bots = [...svc.bots.values()].filter((r) => !r.removed).slice(0, 64).map((r) => ({ name: r.name, state: r.state, job: r.job || null, cmd: (r.cmd && r.cmd.name) || null, cmdStatus: (r.cmd && r.cmd.status) || null }));
        try { const tmp = `${rosterFile}.tmp`; fs.writeFileSync(tmp, JSON.stringify({ v: 1, run: name, script, pid: process.pid, world, started, at: Date.now(), ended, bots })); fs.renameSync(tmp, rosterFile); } catch (_) { /* next beat */ }
    };
    roster();
    const tf = setInterval(flush, flushMs), tr = setInterval(() => roster(), everyMs); tf.unref(); tr.unref();
    return { dir, flush, roster, stop() { clearInterval(tf); clearInterval(tr); untap(); flush(); roster(true); } };
}

module.exports = { HarnessFeed, startFeed, parseRoster, parseEvent, readNew, FRESH_MS, TAIL, MAX_EVENTS };
