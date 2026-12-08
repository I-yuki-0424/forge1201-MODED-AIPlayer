//! The bot's core in Rust (docs/proposed/CORE-RUST-v1.md). std only, no dependencies.
//!
//! Built twice from the same source: as an rlib for `cargo test` on the host (the modules take their world and rules as traits,
//! tests give them plain maps), and as a wasm32 cdylib that the bot's Node process loads in-process (`src/core/index.js`): no
//! IPC hop, one platform-independent file, no build on the consoles. The JavaScript implementations stay as the oracle and the
//! fallback; every module here has a parity test against its JS original.
//!
//! Layering (only downward):
//!   abi            wasm exports/imports, handles, the out buffer               (wasm32 only)
//!   crew walk nav  the three path calculators (build/move.js, skills/planner.js, nav/plan.js)
//!   route stack    the routers (experts/route, stack/router decide)
//!   physics menu dig   the auxiliary parts (native/physics, native/inventory/menu.js, native/dig.js)
//!   world table flags fx   the shared state: cell reads by state id, the per-state table, the flag bit registry, a fast hash

pub mod flags;
pub mod fx;
pub mod jsmath;
pub mod table;
pub mod world;

pub mod crew;
pub mod dig;
pub mod menu;
pub mod mirror;
pub mod nav;
pub mod physics;
pub mod route;
pub mod stack;
pub mod walk;
pub mod work;

#[cfg(target_arch = "wasm32")]
pub mod abi;

/// The ABI version the JS loader checks (`src/core/index.js` ABI): bump on any change of an export's signature or a buffer layout.
pub const ABI: u32 = 1;
