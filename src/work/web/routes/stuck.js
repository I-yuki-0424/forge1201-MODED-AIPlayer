'use strict';
// Routes: the stuck snapshots (src/debug/stuck.js, TASK-20261127-084), read-only, from the stuck folder only (WORK_STUCK_DIR). Same session as every route. Every path part is
// matched by a closed pattern before it touches the disk, and the file found must resolve (symlinks followed) inside the folder: no traversal, no other files.
//   GET /api/stuck/runs                          the runs, newest first, with their counts per cause
//   GET /api/stuck/run/<run>                     a run's index (events grouped by cause) with its title, meta.json and size
//   (a run's `title` is what a person calls it: meta.json's, written by src/debug/stuck.js from the script and commit; `ci-<id>-<kind>` folders take the CI run's name (src/debug/names.js))
//   GET /api/stuck/event/<run>/<id>              one event's facts (event.json)
//   GET /api/stuck/img/<run>/<id>/<view>.png     one of its pictures (top | along | across, or progress)
//   (/api/stuck/runs also returns status.json: the folder's bytes and its budget)
const fs = require('fs');
const path = require('path');
const { Raw } = require('../http');
const { Problem } = require('../../service');
const { runName } = require('../../../debug/names');

const RUN = '([A-Za-z0-9][A-Za-z0-9_-]{0,63})', ID = '(\\d{3,6}-[a-z_]{1,20}-[A-Za-z0-9_]{1,16})';
const P_RUN = new RegExp(`^/api/stuck/run/${RUN}$`), P_EVENT = new RegExp(`^/api/stuck/event/${RUN}/${ID}$`), P_IMG = new RegExp(`^/api/stuck/img/${RUN}/${ID}/(top|along|across|progress)\\.png$`);
const MAX = 8 * 1024 * 1024;

const CI_RUN = /^ci-(\d{4}-\d{4}-[0-9a-f]{8}(?:-[a-z0-9-]{1,24})?)-(fixed|random)$/;
/** Bytes in a folder tree (files only). */
function du(dir) { let n = 0; try { for (const d of fs.readdirSync(dir, { withFileTypes: true })) { const f = path.join(dir, d.name); if (d.isDirectory()) n += du(f); else if (d.isFile()) n += fs.statSync(f).size; } } catch (_) { /* gone */ } return n; }

module.exports = (service, { stuckDir = null, ciDir = null } = {}) => {
    const sizes = new Map();                       // run -> { key: index.json's mtime, bytes }: a run's size is counted again only when its index changed
    const bytesOf = (run, key) => { const c = sizes.get(run); if (c && c.key === key) return c.bytes; const bytes = du(path.join(stuckDir, run)); sizes.set(run, { key, bytes }); return bytes; };
    let ciCache = { key: null, byId: new Map() };
    /** The CI history's runs by id (name, why), re-read when history.jsonl changes. */
    function ciById() {
        try {
            const f = path.join(fs.realpathSync(ciDir), 'history.jsonl'), key = fs.statSync(f).mtimeMs;
            if (ciCache.key !== key) { const byId = new Map(); for (const l of fs.readFileSync(f, 'utf8').split('\n')) { if (!l) continue; try { const r = JSON.parse(l); if (r && r.id) byId.set(r.id, { name: runName(r), why: r.why || '', label: r.label || '' }); } catch (_) { /* torn */ } } ciCache = { key, byId }; }
        } catch (_) { return new Map(); }
        return ciCache.byId;
    }
    /** The file `parts` under the stuck folder, if it is a regular file inside it (after symlinks); else null. */
    function inside(...parts) {
        if (!stuckDir) return null;
        try {
            const root = fs.realpathSync(stuckDir), real = fs.realpathSync(path.join(root, ...parts));
            if (!real.startsWith(root + path.sep)) return null;
            const st = fs.statSync(real); return st.isFile() && st.size <= MAX ? real : null;
        } catch (_) { return null; }
    }
    /** The names of a run: its meta.json (the script and commit it ran), else the CI run it belongs to, else just the folder's name. */
    function describe(run) {
        let meta = null; const mf = inside(run, 'meta.json'); if (mf) { try { meta = JSON.parse(fs.readFileSync(mf, 'utf8')); } catch (_) { meta = null; } }
        const m = CI_RUN.exec(run), ci = m ? ciById().get(m[1]) : null;
        const title = meta && meta.title ? String(meta.title).slice(0, 100) : ci ? `CI · ${ci.name} · ${m[2]} seed` : run;
        return { title, meta: meta && { script: meta.script || null, sha: meta.sha || null, subject: meta.subject || null, world: meta.world || null, mc: meta.mc || null, speed: meta.speed || null, started: meta.started || null }, ci: m ? { id: m[1], kind: m[2], why: ci ? ci.why : '', label: ci ? ci.label : '' } : null };
    }
    const readJson = (...parts) => { const f = inside(...parts); if (!f) throw new Problem('not found', 404); try { return JSON.parse(fs.readFileSync(f, 'utf8')); } catch (_) { throw new Problem('unreadable', 500); } };
    return async (req, url, m, p) => {
        if (m !== 'GET' || !p.startsWith('/api/stuck/')) return undefined;
        if (p === '/api/stuck/runs') {
            if (!stuckDir || !fs.existsSync(stuckDir)) return { available: false, runs: [] };
            const runs = [];
            for (const d of fs.readdirSync(stuckDir, { withFileTypes: true })) {
                if (!d.isDirectory() || !new RegExp(`^${RUN}$`).test(d.name)) continue;
                const f = inside(d.name, 'index.json'); if (!f) continue;
                try {
                    const ix = JSON.parse(fs.readFileSync(f, 'utf8')), by = {}, mtime = fs.statSync(f).mtimeMs, ts = (ix.events || []).map((e) => e.t).filter(Number.isFinite);
                    for (const [k, v] of Object.entries(ix.byKind || {})) by[k] = Array.isArray(v) ? v.length : 0;
                    runs.push({ run: d.name, ...describe(d.name), updated: ix.updated || null, events: (ix.events || []).length, byKind: by, first: ts.length ? Math.min(...ts) : null, last: ts.length ? Math.max(...ts) : null, bytes: bytesOf(d.name, mtime), mtime });
                } catch (_) { /* skipped */ }
            }
            runs.sort((a, b) => b.mtime - a.mtime);
            let status = null; const sf = inside('status.json'); if (sf) { try { status = JSON.parse(fs.readFileSync(sf, 'utf8')); } catch (_) { status = null; } }
            return { available: true, runs: runs.slice(0, 200), status };
        }
        let x = P_RUN.exec(p); if (x) { const ix = readJson(x[1], 'index.json'); return { ...ix, ...describe(x[1]), bytes: du(path.join(stuckDir, x[1])) }; }
        x = P_EVENT.exec(p); if (x) return readJson(x[1], x[2], 'event.json');
        x = P_IMG.exec(p);
        if (x) { const f = inside(x[1], x[2], `${x[3]}.png`); if (!f) throw new Problem('not found', 404); return new Raw(fs.readFileSync(f), 'image/png', { 'Cache-Control': 'private, max-age=3600' }); }
        throw new Problem('not found', 404);           // every other path under /api/stuck/ (a traversal attempt among them)
    };
};
