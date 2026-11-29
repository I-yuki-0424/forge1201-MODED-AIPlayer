'use strict';
// The port plan (docker/tw/ports.json, owner 2026-11-29): the Minecraft game range is reserved for the worlds, the console range for the hub. Every published port of docker/tw/*.yaml and every test world
// of the current profile lies inside its range, once; nothing is published on a public address; the world consoles publish nothing; the plan itself is consistent. (scripts/t26/ports.sh checks the running host.)
const assert = require('assert');
const fs = require('fs'), path = require('path');
const root = path.join(__dirname, '..'), tw = path.join(root, 'docker', 'tw');
const plan = JSON.parse(fs.readFileSync(path.join(tw, 'ports.json'), 'utf8'));
const [g0, g1] = plan.game.range, [c0, c1] = plan.console.range;
assert.ok(g0 < g1 && c0 < c1 && g1 < c0 || c1 < g0, 'two separate ranges'); assert.ok(g1 - g0 + 1 >= 11 + 9, 'room for creative, survival, nine test worlds and spares');
assert.strictEqual(plan.bind, '100.77.246.23');

// the assigned game ports are inside the range and do not overlap each other
const used = new Map();
for (const a of plan.game.assigned) for (const p of a.ports ? Array.from({ length: a.ports[1] - a.ports[0] + 1 }, (_, i) => a.ports[0] + i) : [a.port]) { assert.ok(p >= g0 && p <= g1, `${p} in the game range`); assert.ok(!used.has(p), `${p} assigned twice`); used.set(p, a.world); }
assert.ok(plan.game.spare[0] > Math.max(...used.keys()) && plan.game.spare[1] <= g1, 'the spare ports lie above the assigned ones');

// the test worlds of the current profile: portBase + 1..9 inside the test block of the plan; the frozen profile is the legacy range, not the reserved one
const prof = fs.readdirSync(tw).filter((f) => /^fabric-.*\.json$/.test(f)).map((f) => JSON.parse(fs.readFileSync(path.join(tw, f), 'utf8')));
const current = fs.readFileSync(path.join(tw, 'PROFILE'), 'utf8').trim(), cur = prof.find((p) => p.name === current); assert.ok(cur, 'the current profile exists');
for (let n = 1; n <= 9; n++) assert.strictEqual(used.get(cur.portBase + n), 'test worlds 1-9 (profile portBase + N)', `test world ${n} port ${cur.portBase + n}`);
const old = prof.find((p) => p.portBase === plan.game.legacy.range[0] || (p.portBase >= plan.game.legacy.range[0] - 1 && p.portBase + 9 <= plan.game.legacy.range[1])); assert.ok(old && old.name !== current, 'the frozen 26.x profile uses the legacy range');

// what the compose files publish
const pub = [];
for (const f of fs.readdirSync(tw).filter((x) => x.endsWith('.yaml'))) {
    const text = fs.readFileSync(path.join(tw, f), 'utf8').split('\n').filter((l) => !/^\s*#/.test(l)).join('\n');
    for (const m of text.matchAll(/["']?((?:\d{1,3}(?:\.\d{1,3}){3}|\$\{[A-Z_]+[^}]*\}):)?(\$\{[A-Z_]+[^}]*\}|\d{2,5}):(\d{2,5})["']?/g)) if (/ports:|- "|\[ "/.test(text.slice(Math.max(0, m.index - 40), m.index + 1))) pub.push({ file: f, addr: (m[1] || '').replace(/:$/, ''), host: m[2], container: m[3] });
}
const real = pub.filter((x) => /^\d/.test(x.host) || /TW_PORT|TW_PORT/.test(x.host));
const byFile = (f) => real.filter((x) => x.file === f).map((x) => `${x.addr || '*'}:${x.host}`);
assert.deepStrictEqual(byFile('creative.yaml'), ['100.77.246.23:25620'], 'creative publishes its game port on the tailnet address only');
assert.deepStrictEqual(byFile('survival.yaml'), ['100.77.246.23:25630']);
assert.deepStrictEqual(byFile('compose.yaml'), ['100.77.246.23:${TW_PORT:?}'], 'test worlds: the tailnet address and the profile port');
assert.deepStrictEqual(byFile('console.yaml').sort(), ['100.77.246.23:3034', '127.0.0.1:3020'], 'the hub: the tailnet address and loopback (the tunnel origin), nothing else');
for (const x of real) { assert.ok(x.addr === '100.77.246.23' || x.addr === '127.0.0.1', `${x.file}: ${x.host} must not be published on ${x.addr || 'every address'}`); if (/^\d+$/.test(x.host)) { const p = Number(x.host); assert.ok((p >= g0 && p <= g1) || (p >= c0 && p <= c1) || p === 3020, `${x.file}: ${p} is outside the reserved ranges`); } }
assert.ok(!/ports:/.test(fs.readFileSync(path.join(tw, 'creative.yaml'), 'utf8').split('console-creative:')[1] || ''), 'the creative console publishes nothing');
assert.ok(!/^\s*ports:/m.test(fs.readFileSync(path.join(tw, 'survival.yaml'), 'utf8').split('console-survival:')[1] || ''), 'the survival console publishes nothing');
// the scripts that open worlds know the plan
assert.match(fs.readFileSync(path.join(root, 'scripts/t26/up.sh'), 'utf8'), /25620.*25639/, 'up.sh refuses a port outside the range');
console.log('test_ports_pure: ok');
