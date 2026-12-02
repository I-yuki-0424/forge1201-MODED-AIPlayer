//! Port of src/nav (docs/implemented/BOT-RUST-v1.md stage 3; docs/proposed/bot-rust/nav-experts.md): NAV, the one movement planner and its
//! walker (docs/implemented/NAV-v1.md). The search is aipcore::nav (the exact port of plan.js's `searchSteps` the JS runs); `plan` is the
//! glue around it, `go` the walker (segments, steps, temporary blocks, sweep), `shelter` the night. src/nav/rust.js is the wasm glue and
//! has no counterpart: the search reads the bot's view of the shared world store and the work layer's rules directly ([`env::Env`]).

pub mod env;
pub mod go;
pub mod l4;
pub mod plan;
pub mod shelter;

pub use env::{Env, ExecO, Spot, TempList, TempRec};
pub use go::{go, sweep, tidy, GoOpts, Target};
pub use plan::Goal;
