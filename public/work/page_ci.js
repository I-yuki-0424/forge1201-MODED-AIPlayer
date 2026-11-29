'use strict';
// CI page (TASK-20261125-080, strengthened 2026-11-29): the live regression suite's history (scripts/ci/regress.sh on test world 9, recorded by scripts/ci/history.js), newest first.
// Every run has a NAME that says what its commit did ("T075 fix: the tree/hanging pass never mines ..."), why it ran (commit / nightly / manual) and its label; the hash is the small print.
// Per test: the server-graded verdict, trials and seconds, and the change against the previous run of main BOTH ways (worse in red, better in green).
// A run: every test with seed, speed, failures, what it was before, and the snapshots it wrote (Snapshots page). A test (its column header): its history over the runs shown.
// Filters: text (name, commit, hash), what changed, a test. Read-only; everything from the files is shown with textContent. Not bound to a world (the history is the test worlds').
function ciPage() {
    const status = h('span', { class: 'muted small' }), box = h('div', { class: 'stack' }), latest = h('div', {});
    const q = h('input', { class: 'search', type: 'search', placeholder: 'filter: name, commit, hash', 'aria-label': 'filter runs', oninput: () => { Keep.set('ci.q', q.value); render(); } });
    const what = h('select', { class: 'sel', 'aria-label': 'which runs', onchange: () => { Keep.set('ci.what', what.value); render(); } },
        ...[['all', 'every run'], ['worse', 'something got worse'], ['better', 'something got better'], ['fail', 'a test failed'], ['main', 'main only (no label)'], ['nightly', 'nightly only']].map(([v, t]) => h('option', { value: v, text: t })));
    let runs = [];
    q.value = Keep.get('ci.q', ''); what.value = Keep.get('ci.what', 'all');
    const when = (s) => (s ? new Date(s * 1000).toLocaleString() : '');
    const dur = (x) => { const s = (x.ended || 0) - (x.started || 0); return s > 0 ? (s >= 3600 ? `${Math.floor(s / 3600)} h ${Math.round(s % 3600 / 60)} min` : `${Math.round(s / 60)} min`) : ''; };
    const mark = (r, t) => (r.worse || []).includes(`${t.name}/${t.kind}`) ? 'error' : (r.better || []).includes(`${t.name}/${t.kind}`) ? 'ok' : '';
    const cell = (t) => (t.verdict === 'pass' || t.verdict === 'fail' ? `${t.k}/${t.n}${t.sec ? ` ${t.sec}s` : ''}${t.wrong != null ? ` ${t.wrong} wrong` : ''}` : t.verdict.replace('_', ' '));
    const key = (t) => `${t.name}/${t.kind}`;
    const verdictMark = (t) => (t.verdict === 'pass' ? '✓' : t.verdict === 'fail' ? '✗' : '–');
    const failed = (x) => (x.tests || []).some((t) => t.verdict === 'fail' || t.verdict === 'no_result');
    const result = (x) => ((x.worse || []).length ? pill(`${x.worse.length} worse`, 'error') : (x.better || []).length ? pill(`${x.better.length} better`, 'ok') : pill('same', 'muted'));
    const nameCell = (x) => h('td', {}, h('div', { class: 'run-name', title: x.subject || '', text: x.name || x.id }),
        h('div', { class: 'row tight small' }, h('span', { class: 'mono muted', text: x.id }), x.why ? pill(x.why, x.why === 'nightly' ? 'paused' : 'muted') : null, x.label ? pill(x.label, 'warn') : null));
    function visible() {
        const t = q.value.trim().toLowerCase(), w = what.value;
        return runs.filter((x) => (!t || `${x.name} ${x.subject} ${x.id} ${x.sha} ${x.label} ${x.why}`.toLowerCase().includes(t))
            && (w === 'all' || (w === 'worse' && (x.worse || []).length) || (w === 'better' && (x.better || []).length) || (w === 'fail' && failed(x)) || (w === 'main' && !x.label) || (w === 'nightly' && x.why === 'nightly')));
    }
    function render() {
        box.replaceChildren(); latest.replaceChildren();
        if (!runs.length) { box.append(panel('CI', h('p', { class: 'muted', text: 'No CI run recorded yet.' }))); return; }
        const main = runs.find((x) => !x.label) || runs[0];
        latest.append(panel('Latest run of main', h('div', { class: 'stack' },
            h('div', { class: 'row' }, h('strong', { class: 'run-name', text: main.name }), h('span', { class: 'mono small muted', text: main.id }), h('span', { text: `${main.pass}/${main.ran} tests passed` }), result(main), h('span', { class: 'muted small', text: `${when(main.started)} · ${dur(main)}` }),
                h('button', { class: 'btn small', onclick: () => openRun(main.id) }, 'Open')),
            h('div', { class: 'small', text: `worse: ${(main.worse || []).join(', ') || 'none'} · better: ${(main.better || []).join(', ') || 'none'}` }))));
        const list = visible();
        status.textContent = `${list.length} of ${runs.length} runs`;
        const names = []; for (const x of runs) for (const t of x.tests || []) { const k = key(t); if (!names.includes(k)) names.push(k); }
        const head = h('tr', {}, h('th', { text: 'run' }), h('th', { text: 'when' }), h('th', { text: 'passed' }), h('th', { text: 'result' }), h('th', { text: 'time' }),
            ...names.map((k) => h('th', { class: 'small clickable', title: `history of ${k}`, onclick: () => openTest(k), text: k.replace('/fixed', '') })));
        const rows = list.map((x) => h('tr', { class: 'clickable', onclick: () => openRun(x.id) },
            nameCell(x), h('td', { class: 'small', text: when(x.started) }), h('td', { class: failed(x) ? 'error' : '', text: `${x.pass}/${x.ran}` }), h('td', {}, result(x)), h('td', { class: 'small', text: dur(x) }),
            ...names.map((k) => { const t = (x.tests || []).find((z) => key(z) === k); return h('td', { class: `small mono ${t ? mark(x, t) : ''}`, text: t ? `${verdictMark(t)} ${cell(t)}` : '' }); })));
        box.append(panel('Runs (red: worse than the run before, green: better; click a test name for its history)', list.length ? h('div', { class: 'scroll-x' }, h('table', { class: 'tbl' }, h('thead', {}, head), h('tbody', {}, rows))) : h('p', { class: 'muted', text: 'No run matches the filter.' })));
    }
    async function load() {
        let r; try { r = await api('GET', '/api/ci/runs'); } catch (_) { return; }
        runs = r.runs || [];
        status.textContent = !r.available ? 'no CI folder on this console (WORK_CI_DIR)' : `${runs.length} runs`;
        render();
    }
    /** One test over the runs shown: a strip of verdicts (oldest left) and the numbers. */
    function openTest(k) {
        const rows = runs.map((x) => ({ x, t: (x.tests || []).find((z) => key(z) === k) })).filter((o) => o.t), old = [...rows].reverse();
        const strip = h('div', { class: 'row tight' }, ...old.map(({ x, t }) => h('span', { class: `strip ${t.verdict === 'pass' ? 'ok' : t.verdict === 'fail' ? 'error' : 'muted'}`, title: `${x.name}: ${cell(t)}`, text: '' })));
        const secs = rows.filter(({ t }) => t.sec).map(({ t }) => t.sec), pass = rows.filter(({ t }) => t.verdict === 'pass').length;
        modal(`${k}: ${rows.length} runs`, h('div', { class: 'stack' },
            h('div', { class: 'small', text: `${pass} of ${rows.length} passed${secs.length ? ` · time ${Math.min(...secs)}-${Math.max(...secs)} s (newest ${secs[0]} s)` : ''}; the strip runs from the oldest (left) to the newest` }), strip,
            h('table', { class: 'tbl' }, h('thead', {}, h('tr', {}, ...['run', 'when', 'verdict', 'trials / time'].map((z) => h('th', { text: z })))),
                h('tbody', {}, rows.map(({ x, t }) => h('tr', { class: 'clickable', onclick: () => openRun(x.id) }, h('td', { class: 'small', text: x.name || x.id }), h('td', { class: 'small', text: when(x.started) }), h('td', { class: mark(x, t), text: t.verdict }), h('td', { class: 'mono small', text: cell(t) })))))), { wide: true });
    }
    async function openRun(id) {
        let r; try { r = await api('GET', `/api/ci/run/${encodeURIComponent(id)}`); } catch (e) { toast(e.message, true); return; }
        const rows = (r.tests || []).map((t) => {
            const c = t.change;
            return h('tr', {},
                h('td', { class: mark(r, t), text: t.verdict }), h('td', { text: t.name }), h('td', { class: 'small', text: t.kind }), h('td', { class: 'mono small', text: t.seed }), h('td', { text: t.speed ? `x${t.speed}` : '' }),
                h('td', { text: cell(t) }),
                h('td', { class: 'small', text: c ? `rate ${c.rate}, time ${c.time} (was ${c.was.k ?? '-'}/${c.was.n ?? '-'} ${c.was.verdict}${c.was.sec ? ` ${c.was.sec}s` : ''})${c.sameSeed ? '' : ' other seed'}` : 'no baseline' }));
        });
        const fails = (r.tests || []).filter((t) => (t.fails || []).length).map((t) => `${t.name} (${t.kind}):\n  ${t.fails.join('\n  ')}`);
        let m;
        const snaps = (r.snapshots || []).map((n) => h('button', { class: 'btn small', onclick: () => { Keep.set('stuck.run', n); m.close(); show('stuck'); } }, `Snapshots: ${n.replace(/^ci-.*-/, '')} seed`));
        m = modal(r.name || `CI run ${r.id}`, h('div', { class: 'stack' },
            h('div', { class: 'row tight' }, h('span', { class: 'mono small', text: r.id }), r.why ? pill(r.why, r.why === 'nightly' ? 'paused' : 'muted') : null, r.label ? pill(r.label, 'warn') : null, h('span', { class: 'small muted', text: `${r.pass}/${r.ran} tests passed` }), result(r)),
            h('div', { class: 'small', text: `${r.sha} "${r.subject}" (${r.ref}) on ${r.profile}, test world 9, ${when(r.started)} - ${when(r.ended)} (${dur(r)}); baseline ${r.baseline || 'none'}` }),
            h('div', { class: 'small', text: `worse: ${(r.worse || []).join(', ') || 'none'} · better: ${(r.better || []).join(', ') || 'none'}` }),
            snaps.length ? h('div', { class: 'row tight' }, ...snaps) : null,
            h('table', { class: 'tbl' }, h('thead', {}, h('tr', {}, ...['verdict', 'test', 'kind', 'seed', 'speed', 'trials / time', 'against the run before'].map((x) => h('th', { text: x })))), h('tbody', {}, rows)),
            fails.length ? h('pre', { class: 'logbox', text: fails.join('\n\n') }) : null), { wide: true });
    }
    return { el: panel('CI', h('div', { class: 'stack' }, h('div', { class: 'row' }, h('button', { class: 'btn small', onclick: load }, 'Reload'), q, what, status), latest, box)), onShow: () => { q.value = Keep.get('ci.q', ''); what.value = Keep.get('ci.what', 'all'); load(); } };
}
