'use strict';
// Menu clicks in the Rust core (rust/aipcore/src/menu.rs): src/native/inventory/menu.js `Menu.click` marshals the menu as numbers, Rust applies the click,
// and the result (changed slots, carried stack, off hand, drag state, drops) is written back. Rust never sees a string: every non-null stack of the menu is a
// template (identity of name + components, identity of the name, its max size, the name's facts: fuel, smeltable, shulker box, bucket, equipment part), and
// a result stack is (template, count), rebuilt as `{ ...templateObject, count }`, which is all `I.copy` does. A slot Rust did not change keeps its object.
const core = require('./index');

const stats = { calls: 0, fallbacks: 0 };
const LAY = { player: 0, crafting: 1, furnace: 2, smoker: 2, blast_furnace: 2, shulker_box: 3 };
const I32 = (v) => v === (v | 0);
let buf = null;                                  // the input buffer in wasm memory, kept between calls: { p, cap (i32s) }

function input(n) {
    const w = core.wasm();
    if (!buf || buf.cap < n) {
        if (buf) core.free(buf.p, buf.cap * 4);
        const cap = Math.max(1024, n * 2);
        buf = { p: w.alloc(cap * 4), cap };
    }
    return new Int32Array(w.memory.buffer, buf.p, n);
}

/**
 * Apply `click(slot, button, mode)` of Menu `m` with Rust. `m.factsOf(name)` gives { nid, facts } of an item name and `m.identity(s, nid)` the id of
 * name + components. Throws (the menu untouched) when the click cannot be marshalled or Rust refuses or traps: the caller then runs the JS version.
 */
function click(m, slot, button, mode) {
    const w = core.wasm();
    if (!w) throw new Error('menu: no wasm');
    if (!I32(slot) || !I32(button) || !I32(mode)) throw new Error('menu: non-integer click');
    const slots = m.slots, size = slots.length, qs = m.qc.slots, nq = qs.length, carried = m.carried, offhand = m.offhand;
    const objs = [], rows = [];
    const tpl = (s) => {
        if (!s) return -1;
        const f = m.factsOf(s.name), mx = m.max(s);
        if (!I32(s.count) || !I32(mx)) throw new Error('menu: value out of range');
        rows.push(m.identity(s, f.nid), f.nid, mx, f.facts);
        return objs.push(s) - 1;
    };
    const ts = new Array(size + 2);
    for (let i = 0; i < size; i++) ts[i] = tpl(slots[i]);
    ts[size] = tpl(carried); ts[size + 1] = tpl(offhand);
    const nt = objs.length, total = 14 + nq + 4 * nt + 2 * size;
    const a = input(total);
    a[0] = LAY[m.L.type] === undefined ? 4 : LAY[m.L.type]; a[1] = m.L.n; a[2] = slot; a[3] = button; a[4] = mode; a[5] = m.qc.status; a[6] = m.qc.type; a[7] = nq;
    let q = 8;
    for (let i = 0; i < nq; i++) a[q++] = qs[i];
    a[q++] = nt;
    for (let i = 0; i < rows.length; i++) a[q++] = rows[i];
    a[q++] = size;
    for (let i = 0; i < size; i++) { a[q++] = ts[i]; a[q++] = ts[i] < 0 ? 0 : slots[i].count; }
    a[q++] = ts[size]; a[q++] = carried ? carried.count : 0;
    a[q++] = ts[size + 1]; a[q++] = offhand ? offhand.count : 0;
    stats.calls++;
    core.call('menu_click', buf.p, q);
    const o = new Float64Array(w.memory.buffer, w.out_ptr(), w.out_len());
    const mk = (t, c) => (t < 0 ? null : { ...objs[t], count: c });
    let r = 0;
    const ct = o[r++], cc = o[r++], ot = o[r++], oc = o[r++];
    const qc = { status: o[r++], type: o[r++], slots: [] };
    for (let k = o[r++]; k > 0; k--) qc.slots.push(o[r++]);
    const drops = [];
    for (let k = o[r++]; k > 0; k--, r += 2) drops.push(mk(o[r], o[r + 1]));
    for (let k = o[r++]; k > 0; k--, r += 3) slots[o[r]] = mk(o[r + 1], o[r + 2]);
    if (ct !== ts[size] || cc !== (carried ? carried.count : 0)) m.carried = mk(ct, cc);
    if (ot !== ts[size + 1] || oc !== (offhand ? offhand.count : 0)) m.offhand = mk(ot, oc);
    m.qc = qc;
    for (const d of drops) m.drops.push(d);
}

module.exports = { click, stats };
