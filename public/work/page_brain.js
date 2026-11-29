'use strict';
// Brain page (owner 2026-11-29): how the bots decide and what the deciders cost, live from src/debug/brain.js through GET /api/brain.
//   Load        the console process (CPU, memory, event-loop delay), the game server's tick time, and the learned policies' INFERENCE load (move3, route, pit: calls, ms, share of wall time)
//   Router      what the rule router chose: for each set of unmet conditions the first step it wrote, how often and how it ended
//   Experts     every walker and expert (walk, nav, voidnav, move3, route, legs, escape, pit.station): calls, ok, skipped (a refusal is not a failure), failures by reason, mean / p95 / max ms
//   Harness     the events of a test harness's bots on this world (another process, src/debug/harness_feed.js) are merged in, marked "(harness)"; the figures then count them too
//   Live        the events as they happen, filtered by bot / kind / name / failures; a click opens one with its detail and, for a walk, the layers it went through (same cid)
// Everything from the trace is shown with textContent. Polls every 2 s while the page is open.
function brainPage() {
    const botSel = h('select', { class: 'sel', 'aria-label': 'bot', onchange: () => { buf = []; seq = 0; poll(); } });
    const kindSel = h('select', { class: 'sel', 'aria-label': 'kind', onchange: () => render() }, h('option', { value: '', text: 'router and experts' }), h('option', { value: 'router', text: 'router only' }), h('option', { value: 'expert', text: 'experts only' }));
    const nameQ = h('input', { class: 'search', type: 'search', placeholder: 'name: move3, walk, decide ...', 'aria-label': 'event name', oninput: () => render() });
    const bad = h('input', { type: 'checkbox', onchange: () => render() }), hold = h('input', { type: 'checkbox' });
    const tiles = h('div', { class: 'row' }), loadBox = h('div', {}), routerBox = h('div', {}), expertBox = h('div', {}), lastBox = h('div', {}), liveBox = h('div', {});
    let buf = [], seq = 0, stats = null, timer = null, last = [];
    const MAX = 800;
    const ms = (x) => (x === null || x === undefined ? '' : `${x} ms`);
    const pct = (a, n) => (n ? `${Math.round(100 * a / n)} %` : '');
    const tile = (label, value, sub, cls = '') => h('div', { class: `tile ${cls}` }, h('div', { class: 'tile-label muted small', text: label }), h('div', { class: 'tile-value', text: value }), sub ? h('div', { class: 'muted small', text: sub }) : null);
    const who = (e) => `${e.bot || ''}${e.src ? ' (harness)' : ''}`;           // an event of a test harness's bot (another process, src/debug/harness_feed.js)
    const fails = (o) => Object.entries(o || {}).sort((a, b) => b[1] - a[1]).slice(0, 4).map(([k, n]) => `${k} ${n}`).join(', ');
    const table = (head, rows) => h('div', { class: 'scroll-x' }, h('table', { class: 'tbl' }, h('thead', {}, h('tr', {}, head.map((x) => h('th', { text: x })))), h('tbody', {}, rows)));

    async function poll() {
        if (!session.ready) return;
        const q = new URLSearchParams({ since: String(seq), stats: '1', limit: '300' }); if (botSel.value) q.set('bot', botSel.value);
        let r; try { r = await api('GET', `/api/brain?${q}`); } catch (_) { return; }
        const keep = botSel.value;
        if (r.bots && [...botSel.options].slice(1).map((o) => o.value).join() !== [...r.bots].sort().join()) { botSel.replaceChildren(h('option', { value: '', text: 'every bot' }), ...[...r.bots].sort().map((b) => h('option', { value: b, text: b }))); botSel.value = r.bots.includes(keep) ? keep : ''; }
        if (r.seq < seq) buf = [];                                           // the console restarted: a new trace
        seq = r.seq; stats = r.stats || stats; last = r.last || [];
        if (!hold.checked) { buf = buf.concat(r.events || []); if (buf.length > MAX) buf = buf.slice(-MAX); }
        render();
    }
    function render() {
        if (!stats) return;
        const p = stats.process;
        tiles.replaceChildren(tile('Console CPU', p.cpuPct === null ? '' : `${p.cpuPct} %`, `of one thread · up ${Math.round(p.uptimeS / 60)} min`), tile('Memory', `${p.rssMB} MB`, `heap ${p.heapMB} MB`),
            tile('Event loop', `${p.loopP99Ms ?? ''} ms`, `p99 delay · max ${p.loopMaxMs ?? ''} ms`, p.loopP99Ms > 100 ? 'warn' : ''),
            ...stats.inference.map((i) => tile(`${i.model} inference`, `${i.lastMin.shareOfWallPct} %`, `${i.lastMin.calls} calls/min · p95 ${i.lastMin.p95Ms} ms · max ${i.maxMs} ms`, i.lastMin.shareOfWallPct > 20 ? 'warn' : '')));
        loadBox.replaceChildren(stats.inference.length ? panel('Inference load (the learned policies; last minute)', table(['policy', 'calls (total)', 'mean ms', 'max ms', 'calls last min', 'ms last min', 'p95 ms', 'share of wall time'],
            stats.inference.map((i) => h('tr', {}, h('td', { text: i.model }), h('td', { text: String(i.calls) }), h('td', { text: String(i.meanMs) }), h('td', { text: String(i.maxMs) }), h('td', { text: String(i.lastMin.calls) }), h('td', { text: String(i.lastMin.ms) }), h('td', { text: String(i.lastMin.p95Ms) }), h('td', { text: `${i.lastMin.shareOfWallPct} %` }))))) : panel('Inference load', h('p', { class: 'muted', text: 'No policy has run yet in this console (move3, route and the pit scoring network run while bots walk and dig).' })));
        const ex = stats.experts.filter((e) => e.kind === 'expert'), rt = stats.experts.filter((e) => e.kind === 'router');
        expertBox.replaceChildren(panel('Walkers and experts (since the console started)', ex.length ? table(['name', 'calls', 'ok', 'skipped', 'failed', 'main failures', 'mean', 'p95', 'max', 'per min'],
            ex.map((e) => h('tr', { class: 'clickable', onclick: () => { nameQ.value = e.name; render(); } }, h('td', { class: 'mono', text: e.name }), h('td', { text: String(e.calls) }), h('td', { class: 'ok', text: `${e.ok} ${pct(e.ok, e.calls - e.skipped)}` }), h('td', { class: 'muted', text: String(e.skipped) }), h('td', { class: e.failed ? 'error' : '', text: String(e.failed) }), h('td', { class: 'small', text: fails(e.fail) }), h('td', { text: ms(e.meanMs) }), h('td', { text: ms(e.p95Ms) }), h('td', { text: ms(e.maxMs) }), h('td', { text: String(e.perMin) })))) : h('p', { class: 'muted', text: 'Nothing yet.' })));
        // the router's choices, from the events in view: unmet conditions -> first step
        const by = new Map();
        for (const e of buf) if (e.kind === 'router' && e.name === 'decide' && e.detail) { const k = `${(e.detail.unmet || []).join(' + ') || '(none)'} → ${e.detail.steps ? e.detail.steps.map((s) => s.split('@')[0].split(':')[0]).join(', ') : `fail: ${e.reason}`}`; const x = by.get(k) || { n: 0, ms: 0, bad: 0 }; x.n++; x.ms += e.ms; if (!e.ok) x.bad++; by.set(k, x); }
        routerBox.replaceChildren(panel('Router: what it chose (the events below)', by.size || rt.length ? h('div', { class: 'stack' },
            by.size ? table(['unmet conditions → steps written', 'times', 'refused', 'mean ms'], [...by.entries()].sort((a, b) => b[1].n - a[1].n).slice(0, 14).map(([k, x]) => h('tr', {}, h('td', { class: 'mono small', text: k }), h('td', { text: String(x.n) }), h('td', { class: x.bad ? 'error' : '', text: String(x.bad) }), h('td', { text: String(Math.round(10 * x.ms / x.n) / 10) })))) : null,
            table(['router event', 'calls', 'ok', 'failed', 'main failures', 'mean', 'p95', 'max'], rt.map((e) => h('tr', { class: 'clickable', onclick: () => { nameQ.value = e.name; render(); } }, h('td', { class: 'mono', text: e.name }), h('td', { text: String(e.calls) }), h('td', { text: String(e.ok) }), h('td', { class: e.failed ? 'error' : '', text: String(e.failed) }), h('td', { class: 'small', text: fails(e.fail) }), h('td', { text: ms(e.meanMs) }), h('td', { text: ms(e.p95Ms) }), h('td', { text: ms(e.maxMs) }))))) : h('p', { class: 'muted', text: 'The router has not run yet (it takes the operator\'s commands, gather and, with the setting stackJobs, the jobs).' })));
        lastBox.replaceChildren(last.length ? panel('Last decision of each bot', table(['bot', 'when', 'what', 'result', 'ms'], last.map((e) => h('tr', { class: 'clickable', onclick: () => { botSel.value = e.bot; buf = []; seq = 0; poll(); } }, h('td', { text: who(e) }), h('td', { class: 'small', text: `${Math.round((Date.now() - e.t) / 1000)} s ago` }), h('td', { class: 'mono', text: `${e.kind}/${e.name}` }), h('td', { class: e.ok ? 'ok' : 'error', text: e.ok ? 'ok' : e.reason || 'failed' }), h('td', { text: String(e.ms) }))))) : null);
        const nm = nameQ.value.trim(), list = buf.filter((e) => (!kindSel.value || e.kind === kindSel.value) && (!nm || e.name === nm || e.name.startsWith(`${nm}:`) || e.name.includes(nm)) && (!bad.checked || !(e.ok || e.skip))).slice(-250).reverse();
        liveBox.replaceChildren(panel(`Live events (${list.length} shown of ${buf.length} kept)`, list.length ? table(['time', 'bot', 'event', 'result', 'ms', 'detail'], list.map((e) => h('tr', { class: 'clickable', onclick: () => openEvent(e) },
            h('td', { class: 'small mono', text: new Date(e.t).toLocaleTimeString() }), h('td', { text: who(e) }), h('td', { class: 'mono', text: `${e.kind}/${e.name}` }), h('td', { class: e.ok ? 'ok' : e.skip ? 'muted' : 'error', text: e.ok ? 'ok' : e.skip ? 'skipped' : e.reason || 'failed' }), h('td', { text: String(e.ms) }), h('td', { class: 'small mono', text: e.detail ? JSON.stringify(e.detail).slice(0, 140) : '' })))) : h('p', { class: 'muted', text: 'No event matches.' })));
    }
    async function openEvent(e) {
        let rel = [e]; if (e.cid) { try { rel = (await api('GET', `/api/brain?cid=${encodeURIComponent(e.cid)}${e.src ? `&src=${encodeURIComponent(e.src)}` : ''}&limit=100`)).events; } catch (_) { rel = [e]; } }
        modal(`${e.kind}/${e.name}${e.bot ? ` · ${e.bot}` : ''}`, h('div', { class: 'stack' },
            h('div', { class: 'small', text: `${new Date(e.t).toLocaleString()} · ${e.ok ? 'ok' : e.skip ? 'skipped' : `failed: ${e.reason}`} · ${e.ms} ms${e.cid ? ` · walk ${e.cid}` : ''}` }),
            h('pre', { class: 'logbox', text: JSON.stringify(e.detail, null, 1) || '(no detail)' }),
            rel.length > 1 ? h('div', { class: 'stack' }, h('div', { class: 'small muted', text: 'the whole walk, layer by layer (one `walk` event, the layers it asked inside it):' }), table(['time', 'layer', 'result', 'ms', 'detail'], rel.map((x) => h('tr', {}, h('td', { class: 'small mono', text: new Date(x.t).toLocaleTimeString() }), h('td', { class: 'mono', text: x.name }), h('td', { class: x.ok ? 'ok' : x.skip ? 'muted' : 'error', text: x.ok ? 'ok' : x.skip ? 'skipped' : x.reason || 'failed' }), h('td', { text: String(x.ms) }), h('td', { class: 'small mono', text: x.detail ? JSON.stringify(x.detail).slice(0, 200) : '' }))))) : null), { wide: true });
    }
    const start = () => { poll(); clearInterval(timer); timer = setInterval(() => { if (currentPage === 'brain') poll(); }, 2000); };
    return { el: panel('Brain', h('div', { class: 'stack' },
        h('div', { class: 'row' }, field('Bot', botSel), field('Show', kindSel), field('Event', nameQ), h('label', { class: 'row tight' }, bad, 'only failures'), h('label', { class: 'row tight' }, hold, 'pause the feed'), h('button', { class: 'btn small', onclick: () => { buf = []; render(); } }, 'Clear view'), h('span', { class: 'muted small', text: 'what the stack decided and what it cost; the figures are since the console started' })),
        tiles, loadBox, routerBox, expertBox, lastBox, liveBox)), onShow: start };
}
