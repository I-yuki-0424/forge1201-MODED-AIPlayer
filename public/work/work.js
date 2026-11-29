'use strict';
// Work console pages (served by src/work/console.js). Layout after Grafana (panels, stat tiles, sparklines) and the AWS instance
// console (filterable table with checkboxes, bulk actions, a detail pane with tabs below). State is polled every 2 s.
let S = null, players = [], currentPage = 'overview';
const pages = {}, HIST = { t: [], online: [], done: [] };
const getS = () => S, getPlayers = () => players;
const ACTIVE = ['running', 'paused', 'ready'];

// ------------------------------------------------------------------------------------------------ worlds, navigation, polling
// No login (owner 2026-11-29): the network or Cloudflare Access decides who reaches the page. The page asks the hub which worlds there are (/api/worlds), takes the one the owner chose last
// (this browser's memory, or `#world=<id>` in a link) and sends every request for it under /w/<id>/. A different world = a fresh page load: nothing of the old world stays on screen.
// `#kiosk` (remembered until `#kiosk=0`) switches to larger controls for a small screen in the game.
const FRAG = new URLSearchParams(location.hash.replace(/^#/, ''));
// `#goto=tags&x=1&y=2&z=3` (the in-game Tag Tool): open that page with the coordinates filled in
const PREFILL = FRAG.get('goto') ? { page: FRAG.get('goto'), x: Number(FRAG.get('x')), y: Number(FRAG.get('y')), z: Number(FRAG.get('z')) } : null;
try { if (FRAG.has('kiosk')) localStorage.setItem('wc_kiosk', FRAG.get('kiosk') === '0' ? '' : '1'); document.body.classList.toggle('kiosk', !!localStorage.getItem('wc_kiosk')); } catch (_) { /* no storage: normal layout */ }
if (document.body.classList.contains('kiosk') && typeof installKiosk === 'function') installKiosk();          // the game's web view draws no native pop-ups (kiosk.js)
const FRAG_WORLD = FRAG.get('world');
if (FRAG.has('kiosk') || FRAG.has('goto') || FRAG.has('world')) history.replaceState(null, '', location.pathname + location.search);
const GLOBAL_PAGES = ['ci', 'stuck'];                      // not bound to a world: they read the shared folders, so they work while the selected world is down
let offline = false, worlds = [];

function worldText(w) { return `${w.label}${w.up ? ` · ${w.online}/${w.bots} bots${w.running ? `, ${w.running} running` : ''}` : ' · offline'}`; }
function renderWorlds() {
    const sel = $('#world'); if (!sel) return;
    sel.replaceChildren(...worlds.map((w) => h('option', { value: w.id, text: worldText(w), title: [w.kind, w.game && w.game.port ? `game port ${w.game.port}` : '', w.mc, w.seed ? `seed ${w.seed}` : ''].filter(Boolean).join(' · ') })));
    if (!worlds.some((w) => w.id === WORLD)) sel.append(h('option', { value: WORLD, text: `${WORLD} · stopped` }));          // the world this page shows went (a test world was taken down)
    sel.value = WORLD;
}
async function loadWorlds() { try { const r = await api('GET', '/api/worlds'); worlds = r.worlds || []; renderWorlds(); return r; } catch (_) { return null; } }
$('#world').addEventListener('change', () => { Keep.set('world', $('#world').value); location.reload(); });
setInterval(() => { if (session.ready) loadWorlds(); }, 6000);

function bootFail(msg) {
    $('#app').classList.add('hidden'); $('#bootfail').classList.remove('hidden'); $('#bootError').textContent = msg;
}
$('#bootRetry').addEventListener('click', () => { $('#bootfail').classList.add('hidden'); boot(); });
async function boot() {
    let r; try { r = await api('GET', '/api/worlds'); } catch (e) { return bootFail(`The console is not answering (${e.message}). If you came in through the public name, Cloudflare Access has to let you in first.`); }
    worlds = r.worlds || [];
    const want = FRAG_WORLD || Keep.get('world');
    WORLD = worlds.some((w) => w.id === want) ? want : r.default;
    if (!WORLD) return bootFail('No world is registered yet (scripts/t26/creative.sh, survival.sh or up.sh N start one).');
    Keep.set('world', WORLD); document.title = `Work console · ${(worlds.find((w) => w.id === WORLD) || {}).label || WORLD}`;
    renderWorlds(); session.ready = true;
    $('#bootfail').classList.add('hidden'); $('#app').classList.remove('hidden');
    if (!pages.overview) buildPages();
    await refreshAll(); show(PREFILL && PREFILL.page in pages ? PREFILL.page : location.hash.slice(1) in pages ? location.hash.slice(1) : 'overview');
}

const NAV = [['overview', 'Overview', 'grid'], ['map', 'Map', 'map'], ['bots', 'Bots', 'bot'], ['pits', 'Pits', 'layers'], ['place', 'Place', 'brick'], ['structures', 'Structures', 'box'], ['litematic', 'Litematica', 'blueprint'], ['jobs', 'Jobs', 'clipboard'], ['inventory', 'Inventory', 'pack'], ['tags', 'Tags', 'tag'], ['auto', 'Automation', 'target'], ['stuck', 'Snapshots', 'eye'], ['brain', 'Brain', 'cpu'], ['ci', 'CI', 'pulse'], ['log', 'Log', 'log']];
const blocked = (name) => !S && !GLOBAL_PAGES.includes(name);        // a world page with nothing from its world yet (the world is down): a notice instead
function show(name) {
    currentPage = name; history.replaceState(null, '', `#${name}`);
    const wait = blocked(name);
    for (const [k, p] of Object.entries(pages)) p.el.classList.toggle('hidden', k !== name || wait);
    $('#offline').classList.toggle('hidden', !wait);
    $$('#nav button').forEach((b) => b.classList.toggle('on', b.dataset.page === name));
    $('#pagetitle').textContent = (NAV.find((n) => n[0] === name) || [])[1] || '';
    if (wait) return;
    if (pages[name].onShow) pages[name].onShow();
    if (S && pages[name].update) pages[name].update(S);
}
async function refreshState() {
    try { S = await api('GET', '/api/state'); offline = false; } catch (_) { offline = true; if (S === null) renderChrome(); return; }
    sample(); renderChrome();
    if (!$('#offline').classList.contains('hidden')) show(currentPage);         // the world came up
}
async function refreshAll() { await refreshState(); const p = pages[currentPage]; if (p && p.update && S) p.update(S); if (S) { syncMapTools(S); redrawMaps(); } }
window.refreshAll = refreshAll;
setInterval(() => { if (session.ready) refreshAll(); }, 2000);
async function refreshPlayers() { if (!session.ready || !S || !S.rcon) return; try { players = await api('GET', '/api/players'); } catch (_) { players = []; } if (S) renderChrome(); const p = pages[currentPage]; if (p && p.players) p.players(); redrawMaps(); }
setInterval(refreshPlayers, 6000);

function sample() {
    const now = Date.now(); if (HIST.t.length && now - HIST.t[HIST.t.length - 1] < 4500) return;
    const done = S.jobs.reduce((n, j) => n + j.progress.done, 0);
    HIST.t.push(now); HIST.online.push(S.bots.filter((b) => b.state === 'online').length); HIST.done.push(done);
    if (HIST.t.length > 90) for (const k of Object.keys(HIST)) HIST[k].shift();
}
function renderChrome() {
    if (!S) { $('#srv').textContent = ''; $('#chips').replaceChildren(h('span', { class: 'chip-stat warn' }, 'world not reachable')); return; }
    const on = S.bots.filter((b) => b.state === 'online').length, run = S.jobs.filter((j) => j.state === 'running').length;
    $('#srv').textContent = `${S.server.host}:${S.server.port}`;
    $('#chips').replaceChildren(h('span', { class: 'chip-stat' }, stateDot(on ? 'online' : 'offline'), `${on}/${S.bots.length} bots`), h('span', { class: 'chip-stat' }, stateDot(run ? 'running' : 'paused'), `${run} running`),
        h('span', { class: 'chip-stat muted' }, `${players.filter((p) => !p.bot).length} players`), offline ? h('span', { class: 'chip-stat warn', title: 'the console of this world does not answer; the page shows its last state' }, 'not reachable') : null, S.rcon ? null : h('span', { class: 'chip-stat warn', title: 'RCON_PASSWORD missing: positions, give, inventories and teleport are off' }, 'no RCON'));
}

// ------------------------------------------------------------------------------------------------ pages
function buildPages() {
    $('#nav').replaceChildren(...NAV.map(([k, t, ic]) => h('button', { 'data-page': k, onclick: () => show(k) }, icon(ic, 18), h('span', { text: t }))));
    const host = $('#page');
    host.append(h('div', { id: 'offline', class: 'hidden' }, panel('This world is not reachable', h('p', { class: 'muted', text: 'Its console does not answer (the server or the console is stopped, or restarting). The page continues by itself when it comes back. CI and Snapshots do not depend on it; the world list above shows which worlds are up.' }))));
    const add = (name, p) => { pages[name] = p; p.el.classList.add('page', 'hidden'); host.append(p.el); };
    add('overview', overviewPage()); add('map', mapPage()); add('bots', botsPage()); add('pits', pitsPage()); add('place', placePage()); add('structures', structuresPage()); add('litematic', litematicPage()); add('jobs', jobsPage()); add('inventory', inventoryPage()); add('tags', tagsPage()); add('auto', automationPage()); add('stuck', stuckPage()); add('brain', brainPage()); add('ci', ciPage()); add('log', logPage());
}

boot();
