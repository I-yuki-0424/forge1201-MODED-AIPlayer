'use strict';
// Items between serve's JSON ({id, n, ench: [[name, level]], unb, dmg, box: [[slot, item]]}) and the protocol's Slot with components (1.21.1:
// what node-minecraft-protocol decodes from a real server: enchantments {enchantments: [{id, level}], showTooltip}, unbreakable, damage,
// container {contents: [Slot ...]} up to the last filled slot).
const { registry } = require('./common');

const EMPTY = () => ({ itemCount: 0 });
const enchId = (n) => { const e = registry.enchantmentsByName && registry.enchantmentsByName[n]; return e ? e.id : null; };
const enchName = (id) => { const e = registry.enchantments && registry.enchantments[id]; return e ? e.name : null; };

/** serve's item -> a notchian Slot (null -> empty). */
function toNotch(j) {
    if (!j || !j.n) return EMPTY();
    const info = registry.itemsByName[j.id];
    if (!info) return EMPTY();
    const comps = [];
    if (j.dmg) comps.push({ type: 'damage', data: j.dmg });
    if (j.unb) comps.push({ type: 'unbreakable', data: true });
    if (j.ench && j.ench.length) comps.push({ type: 'enchantments', data: { enchantments: j.ench.map(([n, l]) => ({ id: enchId(n), level: l })).filter((e) => e.id !== null), showTooltip: true } });
    if (j.box && j.box.length) {
        const last = Math.max(...j.box.map((b) => b[0])), contents = [];
        for (let s = 0; s <= last; s++) { const b = j.box.find((x) => x[0] === s); contents.push(b ? toNotch(b[1]) : EMPTY()); }
        comps.push({ type: 'container', data: { contents } });
    }
    return { itemCount: j.n, itemId: info.id, addedComponentCount: comps.length, removedComponentCount: 0, components: comps, removeComponents: [] };
}
/** A notchian Slot (what the client sends in a click or a creative slot) -> serve's item. */
function fromNotch(s) {
    if (!s || !s.itemCount) return null;
    const info = registry.items[s.itemId];
    if (!info) return null;
    const j = { id: info.name, n: s.itemCount };
    for (const c of s.components || []) {
        if (c.type === 'damage') j.dmg = c.data;
        else if (c.type === 'unbreakable') j.unb = true;
        else if (c.type === 'enchantments') j.ench = ((c.data && c.data.enchantments) || []).map((e) => [enchName(e.id), e.level]).filter((e) => e[0]);
        else if (c.type === 'container') j.box = ((c.data && c.data.contents) || []).map((x, k) => [k, fromNotch(x)]).filter((e) => e[1]);
    }
    return j;
}
/** A `give` / `item replace` item spec as serve's item (count, enchantments, unbreakable): kept for callers of the old front end. */
function itemFrom(spec, count) {
    const m = /^(?:minecraft:)?([a-z0-9_]+)(\[(.*)\])?$/.exec(String(spec || ''));
    if (!m || !registry.itemsByName[m[1]]) return null;
    const j = { id: m[1], n: count }, comps = m[3] || '';
    const lv = /enchantments=\{(?:levels:\{)?([^}]*)\}/.exec(comps);
    if (lv) j.ench = lv[1].split(',').map((p) => p.split(':').map((x) => x.replace(/"/g, '').replace(/^minecraft:/, '').trim())).filter(([k, v]) => k && v).map(([k, v]) => [k, Number(v)]);
    if (/unbreakable=/.test(comps)) j.unb = true;
    return j;
}

module.exports = { toNotch, fromNotch, itemFrom };
