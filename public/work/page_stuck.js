'use strict';
// Snapshots page (TASK-20261127-084, strengthened 2026-11-29): the pictures src/debug/stuck.js wrote when a bot got stuck, lost time, or a build's interval was over, one run at a time.
// A run has a TITLE a person can read (the harness script and the commit it ran: "mine_b · 9eea401f T075 fix: the expert's few cells ..."; a CI run's folder takes the CI run's name), its size
// and its time span; its meta panel says what it ran and links to the CI run. Filters: kind, bot, text of the log line, order; long kinds show 24 cards and "Show more".
// Click a card: the event's facts, the lines around it and the pictures at full size, with Previous / Next (arrow keys) through the filtered list. Not bound to a world (the folder is shared).
// Read-only; everything from the files is shown with textContent (the log lines carry whatever the bots and the server wrote).
const SNAP_KINDS = {
    stall: 'no action for a minute', no_stance: 'no way to the stance', move_no_start: 'the planner found no start', no_progress: 'no progress', evacuate: 'evacuated from the site',
    death: 'died', guard: 'held at an edge by the fall guard, again and again', slow_plan: 'a plan kept the thread for long', retry: 'trying again after a failure for long',
    long_wait: 'a long wait for another bot or the server', progress: 'a build, every 10 minutes',
};
function stuckPage() {
    const runQ = h('input', { class: 'search', type: 'search', placeholder: 'find a run: title, script, hash', 'aria-label': 'find a run', oninput: () => fillRuns() });
    const runSel = h('select', { class: 'sel wide', 'aria-label': 'run', onchange: () => { Keep.set('stuck.run', runSel.value); loadRun(); } });
    const kindSel = h('select', { class: 'sel', 'aria-label': 'kind', onchange: () => { Keep.set('stuck.kind', kindSel.value); render(); } });
    const botSel = h('select', { class: 'sel', 'aria-label': 'bot', onchange: () => render() });
    const textQ = h('input', { class: 'search', type: 'search', placeholder: 'text of the log line', 'aria-label': 'filter by log text', oninput: () => render() });
    const orderSel = h('select', { class: 'sel', 'aria-label': 'order', onchange: () => { Keep.set('stuck.order', orderSel.value); render(); } }, h('option', { value: 'new', text: 'newest first' }), h('option', { value: 'old', text: 'oldest first' }));
    orderSel.value = Keep.get('stuck.order', 'new');
    const status = h('span', { class: 'muted small' }), meta = h('div', {}), box = h('div', { class: 'stack' });
    let runs = [], index = null, shown = {};
    const PAGE = 24;
    const mb = (b) => (b >= 1073741824 ? `${(b / 1073741824).toFixed(1)} GB` : b >= 1048576 ? `${(b / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`);
    const span = (a, z) => (a ? (z && z - a > 60000 ? `${new Date(a).toLocaleString()} - ${new Date(z).toLocaleTimeString()}` : new Date(a).toLocaleString()) : '');
    const img = (run, id, view, cls = 'snap-thumb') => h('img', { class: cls, src: wurl(`/api/stuck/img/${encodeURIComponent(run)}/${encodeURIComponent(id)}/${view}.png`), alt: `${view} of ${id}`, loading: 'lazy' });
    const runText = (x) => `${x.title}${x.title !== x.run ? ` [${x.run}]` : ''} — ${x.events} events, ${mb(x.bytes || 0)}${x.last ? `, ${new Date(x.last).toLocaleDateString()}` : ''}`;

    function fillRuns() {
        const t = runQ.value.trim().toLowerCase(), keep = Keep.get('stuck.run') || runSel.value;
        const list = runs.filter((x) => !t || `${x.title} ${x.run} ${(x.meta && `${x.meta.script} ${x.meta.sha} ${x.meta.subject}`) || ''}`.toLowerCase().includes(t));
        runSel.replaceChildren(...list.map((x) => h('option', { value: x.run, text: runText(x) })));
        if (list.some((x) => x.run === keep)) runSel.value = keep;
        if (runSel.value !== (index && index.run)) loadRun();
    }
    async function loadRuns() {
        let r; try { r = await api('GET', '/api/stuck/runs'); } catch (_) { return; }
        runs = r.runs || []; index = null;
        const st = r.status;
        status.textContent = !r.available ? 'no snapshot folder on this console (WORK_STUCK_DIR)' : `${runs.length} runs${st ? ` · folder ${mb(st.bytes)} of ${mb(st.budget)}${st.pruned ? `, ${st.pruned} old events pruned` : ''}` : ''}`;
        fillRuns();
    }
    async function loadRun() {
        if (!runSel.value) { index = null; renderMeta(); return render(); }
        try { index = await api('GET', `/api/stuck/run/${encodeURIComponent(runSel.value)}`); } catch (_) { index = null; }
        shown = {};
        const kinds = Object.keys((index && index.byKind) || {}), keep = kindSel.value || Keep.get('stuck.kind') || '';
        kindSel.replaceChildren(h('option', { value: '', text: 'every kind' }), ...kinds.map((k) => h('option', { value: k, text: `${k} (${index.byKind[k].length})` })));
        kindSel.value = kinds.includes(keep) ? keep : '';
        const bots = [...new Set(((index && index.events) || []).map((e) => e.bot || e.job).filter(Boolean))].sort();
        botSel.replaceChildren(h('option', { value: '', text: 'every bot' }), ...bots.map((b) => h('option', { value: b, text: b })));
        renderMeta(); render();
    }
    function renderMeta() {
        meta.replaceChildren();
        if (!index) return;
        const x = runs.find((r) => r.run === index.run) || {}, m = index.meta, ci = index.ci;
        const rows = [['title', index.title], ['run', index.run], ['script', m && m.script], ['commit', m && m.sha ? `${m.sha.slice(0, 8)} ${m.subject || ''}` : ''], ['world / game', m ? [m.world && `test world ${m.world}`, m.mc, m.speed && `x${m.speed}`].filter(Boolean).join(' · ') : ''],
            ['time', span(x.first || (m && Date.parse(m.started)), x.last)], ['events', `${(index.events || []).length}${index.pruned ? ` (${index.pruned} old ones pruned)` : ''}`], ['size', mb(index.bytes || 0)]].filter(([, v]) => v);
        meta.append(h('div', { class: 'snap-run' },
            h('div', { class: 'row tight' }, h('strong', { class: 'run-name', text: index.title }), ci ? pill(`CI ${ci.kind}`, 'muted') : null, ci && ci.why ? pill(ci.why, ci.why === 'nightly' ? 'paused' : 'muted') : null,
                ci ? h('button', { class: 'btn small', onclick: () => { Keep.set('ci.q', ci.id); Keep.set('ci.what', 'all'); show('ci'); } }, 'Open the CI run') : null),
            h('table', { class: 'tbl' }, h('tbody', {}, rows.map(([k, v]) => h('tr', {}, h('td', { class: 'muted', text: k }), h('td', { class: 'mono small', text: String(v) })))))));
    }
    /** The events after every filter, in the order shown. */
    function filtered() {
        if (!index) return [];
        const t = textQ.value.trim().toLowerCase(), b = botSel.value;
        const list = (index.events || []).filter((e) => (!kindSel.value || e.cause === kindSel.value) && (!b || (e.bot || e.job) === b) && (!t || `${e.line} ${e.bot || ''}`.toLowerCase().includes(t)));
        return orderSel.value === 'old' ? list : [...list].reverse();
    }
    function render() {
        box.replaceChildren();
        if (!index) { box.append(panel('Snapshots', h('p', { class: 'muted', text: runs.length ? 'Choose a run.' : 'No snapshots yet. They are written while a harness run or a console has STUCK_SNAPSHOTS on.' }))); return; }
        const list = filtered(), groups = {};
        for (const e of list) (groups[e.cause] = groups[e.cause] || []).push(e);
        if (!list.length) { box.append(panel('Snapshots', h('p', { class: 'muted', text: 'No event matches the filter.' }))); return; }
        for (const [kind, evs] of Object.entries(groups).sort((a, b) => b[1].length - a[1].length)) {
            const n = shown[kind] || PAGE;
            const cards = evs.slice(0, n).map((e) => h('div', { class: 'snap-card' },
                h('div', { class: 'row tight' }, h('strong', { text: e.bot || e.job || '' }), h('span', { class: 'muted small mono', text: new Date(e.t).toLocaleString() }), e.diff ? h('span', { class: 'pill warn', title: 'cells where the bot\'s world and the server disagree', text: `${e.diff} differ` }) : null),
                h('div', { class: 'small mono snap-line', text: e.line }),
                h('div', { class: 'row tight' }, ...(e.images || []).map((f) => { const v = f.replace(/\.png$/, ''); const im = img(index.run, e.id, v); im.addEventListener('click', () => openEvent(list, list.indexOf(e))); return im; }))));
            box.append(panel(`${kind} — ${SNAP_KINDS[kind] || ''} (${evs.length})`, h('div', { class: 'stack' }, h('div', { class: 'snap-grid' }, cards),
                evs.length > n ? h('button', { class: 'btn small snap-more', onclick: () => { shown[kind] = n + PAGE; render(); } }, `Show ${Math.min(PAGE, evs.length - n)} more (${evs.length - n} left)`) : null)));
        }
    }
    /** The event at position i of `list` in a box with Previous / Next (and the arrow keys). */
    function openEvent(list, i) {
        const run = index.run, body = h('div', { class: 'stack' }), nav = h('div', { class: 'row tight' });
        const m = modal('', h('div', { class: 'stack' }, nav, body), { wide: true, onClose: () => document.removeEventListener('keydown', key) });
        const title = $('.panel-title', m.el);
        async function go(k) {
            if (k < 0 || k >= list.length) return;
            i = k;
            let ev; try { ev = await api('GET', `/api/stuck/event/${encodeURIComponent(run)}/${encodeURIComponent(list[i].id)}`); } catch (e) { toast(e.message, true); return; }
            title.textContent = `${ev.kind}: ${ev.bot || ev.job || ''} (${ev.id}) — ${i + 1} of ${list.length}`;
            nav.replaceChildren(h('button', { class: 'btn small', disabled: i === 0, onclick: () => go(i - 1) }, '← Previous'), h('button', { class: 'btn small', disabled: i === list.length - 1, onclick: () => go(i + 1) }, 'Next →'), h('span', { class: 'muted small', text: index.title }));
            body.replaceChildren(...eventBody(run, ev));
        }
        const key = (e) => { if (e.key === 'ArrowLeft') go(i - 1); else if (e.key === 'ArrowRight') go(i + 1); };
        document.addEventListener('keydown', key);
        go(i);
    }
    function eventBody(run, ev) {
        const facts = [
            ['when', ev.time], ['kind', ev.kind], ['bot', ev.bot || ''], ['position', ev.pos ? `${ev.pos.x.toFixed(2)} ${ev.pos.y.toFixed(3)} ${ev.pos.z.toFixed(2)}` : ''], ['facing', ev.scene ? ev.scene.dir : ''],
            ['on the ground', ev.onGround === undefined ? '' : String(ev.onGround)], ['health / food', ev.health === undefined ? '' : `${ev.health} / ${ev.food}`], ['controls', (ev.controls || []).join(' ')],
            ['phase', ev.phase ? ev.phase.name : ''], ['fall guard', ev.guard ? `${ev.guard.stops} stops${ev.guard.lastStop ? `, last at ${ev.guard.lastStop.x} ${ev.guard.lastStop.y} ${ev.guard.lastStop.z}` : ''}` : ''],
            ['server truth', ev.server ? (ev.server.error || `${ev.server.checked} cells checked, ${Object.keys(ev.server.diff || {}).length} differ${ev.server.unchecked ? `, ${ev.server.unchecked} not checked` : ''}`) : ''],
            ['textures', ev.textures || ''], ['size', `${Math.round((ev.bytes || 0) / 1024)} KB, drawn in ${ev.renderMs} ms`], ['error', ev.error || ''],
        ].filter(([, v]) => v);
        const diffs = Object.entries((ev.server && ev.server.diff) || {}).map(([k, v]) => `${k} ${v}`);
        return [
            h('div', { class: 'small mono snap-line', text: ev.line }),
            h('table', { class: 'tbl' }, h('tbody', {}, facts.map(([k, v]) => h('tr', {}, h('td', { class: 'muted', text: k }), h('td', { class: 'mono', text: String(v) }))))),
            ...(ev.images || []).map((f) => img(run, ev.id, f.replace(/\.png$/, ''), 'snap-full')),
            diffs.length ? h('pre', { class: 'logbox', text: `bot's world vs server:\n${diffs.slice(0, 80).join('\n')}` }) : null,
            h('pre', { class: 'logbox', text: ['before:', ...(ev.before || []), '', `>> ${ev.line}`, '', 'after:', ...(ev.after || [])].join('\n') }),
            ev.status ? h('pre', { class: 'logbox', text: JSON.stringify(ev.status, null, 1) }) : null];
    }
    return { el: panel('Snapshots', h('div', { class: 'stack' }, h('div', { class: 'row' }, h('button', { class: 'btn small', onclick: loadRuns }, 'Reload'), runQ, field('Run', runSel), status),
        meta, h('div', { class: 'row' }, field('Kind', kindSel), field('Bot', botSel), field('Text', textQ), field('Order', orderSel)), box)), onShow: loadRuns };
}
