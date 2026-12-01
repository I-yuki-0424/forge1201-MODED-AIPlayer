'use strict';
// The per-state flag bits shared with rust/aipcore/src/flags.rs (the test test_core_wasm_pure.js checks that both lists agree). Bits are numbers
// 0..63; a state's flags travel as two u32 words. Each module owns a range (common 0-15, crew 16-31, walk/nav 32-47, physics/dig 48-55) and
// two number columns (NUMS per state). A module adds its bits here AND in flags.rs, and computes them in its contributor (src/core/table.js).

const BIT = {
    AIR: 0, EMPTY_BOX: 1, BLOCK_BOX: 2, WATER: 3, LAVA: 4, FIRE: 5, FULL_CUBE: 6,
    CREW_AVOID_IN: 16, CREW_CLIMB: 17, CREW_NO_STAND: 18, CREW_PLACEABLE: 19, CREW_OFFSET: 20, CREW_POWDER: 21, CREW_FIRE: 22, CREW_FALLING: 23, CREW_STANDS: 24,
    W_DANGER: 32, W_WATER: 33, W_CLIMB: 34, W_LIQUID: 35, W_SOLID: 36, W_PARTIAL: 37, W_INTERACTIVE: 38, NAV_FALLING: 39,
    PH_CLIMBABLE: 48, PH_FENCE_LIKE: 49, PH_BLOCKS_MOTION: 50, PH_ICE: 51, PH_FLUID: 52, PH_LAVA: 53, PH_FALLING: 54, PH_SPEED_WATER: 55,
    NAV_K0: 40, NAV_K1: 41, NAV_K2: 42, NAV_NOSKY: 43,
    R_PASS: 44, R_SOLID: 45, R_WATER: 46, R_INTERACTIVE: 47,
    DIG_MAT0: 56, DIG_MAT1: 57, DIG_MAT2: 58, DIG_MAT3: 59, DIG_HAR0: 60, DIG_HAR1: 61, DIG_HAR2: 62, DIG_HAR3: 63,
};

const NUMS = 8;
const N = { HARDNESS: 0, LEVEL: 1, CREW0: 2, CREW1: 3, WALK0: 4, WALK1: 5, PHYS0: 6, PHYS1: 7 };

/** The common bits and numbers of a prismarine Block (contributor 0 of every table). */
function common(b, set, num) {
    const n = b.name;
    if (n === 'air' || n === 'cave_air' || n === 'void_air') set(BIT.AIR);
    if (b.boundingBox === 'empty') set(BIT.EMPTY_BOX);
    if (b.boundingBox === 'block') set(BIT.BLOCK_BOX);
    if (n === 'water') set(BIT.WATER);
    if (n === 'lava') set(BIT.LAVA);
    if (n === 'fire' || n === 'soul_fire') set(BIT.FIRE);
    const s = b.shapes || [];
    if (s.length === 1 && s[0][0] === 0 && s[0][1] === 0 && s[0][2] === 0 && s[0][3] === 1 && s[0][4] === 1 && s[0][5] === 1) set(BIT.FULL_CUBE);
    num(N.HARDNESS, typeof b.hardness === 'number' ? b.hardness : -1);
    let lv = -1;
    try { const p = b.getProperties ? b.getProperties() : {}; if (p && p.level !== undefined && (n === 'water' || n === 'lava')) lv = Number(p.level); } catch (_) { /* no properties */ }
    num(N.LEVEL, lv);
}

module.exports = { BIT, NUMS, N, common };
