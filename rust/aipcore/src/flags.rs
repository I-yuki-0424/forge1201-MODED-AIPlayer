//! The per-state flag bits. JS computes them once per registry from its own predicates (the same regexes and sets the JS modules use,
//! so a name rule exists once, in JS) and uploads them with the table (`src/core/table.js`). Each module owns a bit range and a pair of
//! number columns; a new bit goes into its module's range here AND into `src/core/flags.js` (the test `test_core_wasm_pure.js` checks
//! that both lists agree).

// --- common (0..16): what a cell holds, independent of any module
pub const AIR: u64 = 1 << 0; //            air, cave_air, void_air
pub const EMPTY_BOX: u64 = 1 << 1; //      boundingBox 'empty'
pub const BLOCK_BOX: u64 = 1 << 2; //      boundingBox 'block'
pub const WATER: u64 = 1 << 3; //          name water
pub const LAVA: u64 = 1 << 4; //           name lava
pub const FIRE: u64 = 1 << 5; //           fire, soul_fire
pub const FULL_CUBE: u64 = 1 << 6; //      one box 0,0,0..1,1,1

// --- crew (16..32): src/build/move.js View
pub const CREW_AVOID_IN: u64 = 1 << 16; // AVOID_IN
pub const CREW_CLIMB: u64 = 1 << 17; //    CLIMB
pub const CREW_NO_STAND: u64 = 1 << 18; // NO_STAND
pub const CREW_PLACEABLE: u64 = 1 << 19; // PLACEABLE
pub const CREW_OFFSET: u64 = 1 << 20; //   OFFSET
pub const CREW_POWDER: u64 = 1 << 21; //   powder_snow
pub const CREW_FIRE: u64 = 1 << 22; //     name fire (nearLava: fire only where the body is; not soul_fire)
pub const CREW_FALLING: u64 = 1 << 23; //  water with level >= 8 (a waterfall: kind 'avoid')
pub const CREW_STANDS: u64 = 1 << 24; //   View.stands' block test: box 'block', not NO_STAND, a top under the cell's middle (standsShape)

// --- walk / nav (32..48): src/skills/world.js kinds, src/nav/plan.js
pub const W_DANGER: u64 = 1 << 32;
pub const W_WATER: u64 = 1 << 33; //       WATER set (water and its plants)
pub const W_CLIMB: u64 = 1 << 34;
pub const W_LIQUID: u64 = 1 << 35;
pub const W_SOLID: u64 = 1 << 36; //       kindOf 'solid'
pub const W_PARTIAL: u64 = 1 << 37; //     kindOf 'partial'
pub const W_INTERACTIVE: u64 = 1 << 38;
pub const NAV_FALLING: u64 = 1 << 39;
// nav (src/nav/rust.js): world.js `kindOf` as a 3-bit code in 40..42 (0 partial, 1 air, 2 solid, 3 water, 4 climb, 5 liquid, 6 danger, 7 vine: climb, or air for a bot with
// `__noVines`), so that a state with no bits (unknown to the registry) is `partial` as in JS; and seesSky's name test.
pub const NAV_K0: u64 = 1 << 40;
pub const NAV_K1: u64 = 1 << 41;
pub const NAV_K2: u64 = 1 << 42;
pub const NAV_NOSKY: u64 = 1 << 43; //     air-kind block whose name blocks the sky (/leaves|water|cobweb/)

// --- route / stack (44..48): the walking kinds src/skills/world.js `kindOf` gives a state (the routers read cells by kind), and its INTERACTIVE rule
pub const R_PASS: u64 = 1 << 44; //        kind 'air' or 'climb': a body passes through
pub const R_SOLID: u64 = 1 << 45; //       kind 'solid'
pub const R_WATER: u64 = 1 << 46; //       kind 'water'
pub const R_INTERACTIVE: u64 = 1 << 47; // isInteractive(name)

// --- physics / dig (48..56): src/native/physics/blocks.js describe (contributor src/native/physics/core.js)
pub const PH_CLIMBABLE: u64 = 1 << 48; //  CLIMBABLE
pub const PH_FENCE_LIKE: u64 = 1 << 49; // fenceLike (getOnPos keeps the cell)
pub const PH_BLOCKS_MOTION: u64 = 1 << 50; // blocksMotion
pub const PH_ICE: u64 = 1 << 51; //        name ends in "ice" (FlowingFluid's solid-face exception)
pub const PH_FLUID: u64 = 1 << 52; //      holds a fluid (water, lava, bubble column, water plants, waterlogged)
pub const PH_LAVA: u64 = 1 << 53; //       that fluid is lava
pub const PH_FALLING: u64 = 1 << 54; //    that fluid is falling (level >= 8)
pub const PH_SPEED_WATER: u64 = 1 << 55; // name water or bubble_column (getBlockSpeedFactor stops at the feet)

// --- dig (56..64): the block's material and harvest-tool set as small indices assigned per registry in JS (src/core/dig.js): 4 bits each, 15 = did not fit.
pub const DIG_MAT0: u64 = 1 << 56;
pub const DIG_MAT1: u64 = 1 << 57;
pub const DIG_MAT2: u64 = 1 << 58;
pub const DIG_MAT3: u64 = 1 << 59;
pub const DIG_MAT_SHIFT: u32 = 56;
pub const DIG_HAR0: u64 = 1 << 60;
pub const DIG_HAR1: u64 = 1 << 61;
pub const DIG_HAR2: u64 = 1 << 62;
pub const DIG_HAR3: u64 = 1 << 63;
pub const DIG_HAR_SHIFT: u32 = 60;

/// Every named bit with its JS name, for the agreement test.
pub const NAMES: &[(&str, u64)] = &[
    ("AIR", AIR),
    ("EMPTY_BOX", EMPTY_BOX),
    ("BLOCK_BOX", BLOCK_BOX),
    ("WATER", WATER),
    ("LAVA", LAVA),
    ("FIRE", FIRE),
    ("FULL_CUBE", FULL_CUBE),
    ("CREW_AVOID_IN", CREW_AVOID_IN),
    ("CREW_CLIMB", CREW_CLIMB),
    ("CREW_NO_STAND", CREW_NO_STAND),
    ("CREW_PLACEABLE", CREW_PLACEABLE),
    ("CREW_OFFSET", CREW_OFFSET),
    ("CREW_POWDER", CREW_POWDER),
    ("CREW_FIRE", CREW_FIRE),
    ("CREW_FALLING", CREW_FALLING),
    ("CREW_STANDS", CREW_STANDS),
    ("W_DANGER", W_DANGER),
    ("W_WATER", W_WATER),
    ("W_CLIMB", W_CLIMB),
    ("W_LIQUID", W_LIQUID),
    ("W_SOLID", W_SOLID),
    ("W_PARTIAL", W_PARTIAL),
    ("W_INTERACTIVE", W_INTERACTIVE),
    ("NAV_FALLING", NAV_FALLING),
    ("PH_CLIMBABLE", PH_CLIMBABLE),
    ("PH_FENCE_LIKE", PH_FENCE_LIKE),
    ("PH_BLOCKS_MOTION", PH_BLOCKS_MOTION),
    ("PH_ICE", PH_ICE),
    ("PH_FLUID", PH_FLUID),
    ("PH_LAVA", PH_LAVA),
    ("PH_FALLING", PH_FALLING),
    ("PH_SPEED_WATER", PH_SPEED_WATER),
    ("NAV_K0", NAV_K0),
    ("NAV_K1", NAV_K1),
    ("NAV_K2", NAV_K2),
    ("NAV_NOSKY", NAV_NOSKY),
    ("R_PASS", R_PASS),
    ("R_SOLID", R_SOLID),
    ("R_WATER", R_WATER),
    ("R_INTERACTIVE", R_INTERACTIVE),
    ("DIG_MAT0", DIG_MAT0),
    ("DIG_MAT1", DIG_MAT1),
    ("DIG_MAT2", DIG_MAT2),
    ("DIG_MAT3", DIG_MAT3),
    ("DIG_HAR0", DIG_HAR0),
    ("DIG_HAR1", DIG_HAR1),
    ("DIG_HAR2", DIG_HAR2),
    ("DIG_HAR3", DIG_HAR3),
];

/// Number columns per state (f64). 0 and 1 are common; each module owns two.
pub const NUMS: usize = 8;
pub const N_HARDNESS: usize = 0; //  block hardness (-1: unbreakable)
pub const N_LEVEL: usize = 1; //     the `level` property of a fluid (0..15), else -1
pub const N_CREW0: usize = 2; //     crew: View.partialTop's block test (the top, or -1)
pub const N_CREW1: usize = 3; //     crew: unused
pub const N_WALK0: usize = 4; //     walk / nav
pub const N_WALK1: usize = 5;
pub const N_PHYS0: usize = 6; //     physics: friction | speed factor << 10 | jump factor << 20, each in thousandths (physics/view.rs)
pub const N_PHYS1: usize = 7; //     physics: kind | fluid amount << 4 | drag, open, facing, scaffolding bits (physics/view.rs)
