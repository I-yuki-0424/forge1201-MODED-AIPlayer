'use strict';
// The walking kinds of src/skills/world.js as flag bits (flags.js R_*), for the Rust routers (route.rs, stack.rs): the kind of a state is computed once, here, by
// world.js's own `kindOf` and `isInteractive`, so a name rule exists once. The bot's world is read by state id; a cell's kind is its state's bits.
const core = require('./index');
const T = require('./table');
const { BIT } = require('./flags');
const { kindOf, isInteractive } = require('../skills/world');

function contributor(b, set) {
    const k = kindOf(b);
    if (k === 'air' || k === 'climb') set(BIT.R_PASS);
    if (k === 'solid') set(BIT.R_SOLID);
    if (k === 'water') set(BIT.R_WATER);
    if (isInteractive(b.name)) set(BIT.R_INTERACTIVE);
}

/** The table handle of the bot's registry with these bits. */
function table(bot) { if (!core.wasm()) throw new Error('core: wasm not loaded'); T.contribute(contributor); return core.table(bot.registry); }

/** Can the Rust routers read this bot's world (a chunk store with state ids, and the skills world over it)? */
const readable = (bot, w) => !!(bot && bot.registry && bot.world && typeof bot.world.getColumnAt === 'function' && w && typeof w.sid === 'function');

// The world id of a skills world (src/skills/world.js `fromBot`): its own `sid` reads the chunk column of the last lookup once per column, which is cheaper than core.worldOf's
// per-cell lookup. The id holds the world weakly and is dropped with it (a bot's world is replaced at login, respawn and dimension change).
const ids = new WeakMap(), gone = new FinalizationRegistry((wid) => core.dropWorld(wid));
function worldId(w) {
    let wid = ids.get(w);
    if (!wid) {
        const ref = new WeakRef(w);
        wid = core.world((x, y, z) => { const ww = ref.deref(); const s = ww ? ww.sid(x, y, z) : -1; return s < 0 ? null : s; });
        ids.set(w, wid); gone.register(w, wid);
    }
    return wid;
}

/** A rules context for `bot.__avoidFloor` (rule kind 1), or 0 when the bot has none. Release with core.release. */
const avoidRules = (bot, w) => (bot.__avoidFloor ? core.rules({ 1: (x, y, z) => (w.avoidFloor(x, y, z) ? 1 : 0) }) : 0);

/** A trap or an error in Rust: count it, the caller runs the JS version. */
function fell(e) { core.stats.fallbacks = (core.stats.fallbacks || 0) + 1; core.stats.lastError = String((e && e.message) || e).slice(0, 200); }

module.exports = { contributor, table, worldId, readable, avoidRules, fell };
