//! Port of src/build (docs/proposed/BOT-RUST-v1.md stage 3): the build's data model (docs/proposed/bot-rust/work-data.md). The behaviour that
//! drives bots (job, drive, move, supply, pool, survey, place) is ported on top of it by the later stage-3 parts.
//!
//! - `state`, `rules`, `vanilla`, `pistons`: block states, recipes, vanilla's placement model, the other phase of a piston (pure)
//! - `target`: what the box must hold (shared read-only by the crew), `contents`: the containers' goals, `machine`: the machines of a target
//! - `ledger`: the build's temporary-block ledger (src/build/temps.js), `facts`: the job's facts the crew planner reads (the `host_rule` closures)

pub mod contents;
pub mod facts;
pub mod ledger;
pub mod machine;
pub mod pistons;
pub mod rules;
pub mod state;
pub mod target;
pub mod vanilla;
