'use strict';
// Items on the wire: the item of a `give` / `item replace` spec and its notchian form with components.
const { registry, Item } = require('./common');

/** The item of a name with the components a `give` / `item replace` names (enchantments, unbreakable, damage): what the client reads back. */
function itemFrom(spec, count) {
    const m = /^(?:minecraft:)?([a-z0-9_]+)(\[(.*)\])?$/.exec(String(spec || ''));
    if (!m || !registry.itemsByName[m[1]]) return null;
    const it = new Item(registry.itemsByName[m[1]].id, count);
    const comps = m[3] || '';
    const ench = [];
    const lv = /enchantments=\{(?:levels:\{)?([^}]*)\}/.exec(comps);
    if (lv) for (const pair of lv[1].split(',')) { const [k, v] = pair.split(':').map((x) => x.replace(/"/g, '').replace(/^minecraft:/, '').trim()); const e = registry.enchantmentsByName && registry.enchantmentsByName[k]; if (e && v) ench.push({ id: e.id, level: Number(v) }); }
    it.__comps = [];
    if (ench.length) it.__comps.push({ type: 'enchantments', data: { enchantments: ench, showTooltip: true } });
    if (/unbreakable=/.test(comps)) it.__comps.push({ type: 'unbreakable', data: true });
    it.__ench = ench;
    return it;
}
const notch = (it) => {
    if (!it) return Item.toNotch(null);
    const n = Item.toNotch(it);
    if (it.__comps && it.__comps.length) { n.components = it.__comps; n.addedComponentCount = it.__comps.length; n.removeComponents = n.removeComponents || []; n.removedComponentCount = n.removeComponents.length; }
    return n;
};
const effOf = (it) => { if (!it) return 0; const e = (it.__ench || []).find((x) => (registry.enchantments[x.id] || {}).name === 'efficiency'); return e ? e.level : 0; };

module.exports = { itemFrom, notch, effOf };
