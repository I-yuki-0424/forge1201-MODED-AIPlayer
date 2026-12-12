//! Port of src/build (docs/implemented/BOT-RUST-v1.md stage 3): the build's data model (docs/proposed/bot-rust/work-data.md). The behaviour that
//! drives bots (job, drive, move, supply, pool, survey, place) is ported on top of it by the later stage-3 parts.
//!
//! - `state`, `rules`, `vanilla`, `pistons`: block states, recipes, vanilla's placement model, the other phase of a piston (pure)
//! - `target`: what the box must hold (shared read-only by the crew), `contents`: the containers' goals, `machine`: the machines of a target
//! - `ledger`: the build's temporary-block ledger (src/build/temps.js), `facts`: the job's facts the crew planner reads (the `host_rule` closures)
//! - `task`: the unit of work; `survey`, `place`, `recover`: the box read into tasks, the clicks that place a state, what a dig gives back
//! - `job`: one build shared by its crew (stages, claims, reports); `mover`: the crew's walk (the planner's glue and the moves);
//!   `drive`: one bot's loop; `supply`, `pool`, `items`, `pauses`: materials, the hand-over, item entities, where the time goes
//!   (docs/proposed/bot-rust/build-crews.md)

pub mod contents;
pub mod drive;
pub mod facts;
pub mod items;
pub mod job;
pub mod ledger;
pub mod lockorder;
pub mod machine;
pub mod mover;
pub mod pauses;
pub mod pistons;
pub mod place;
pub mod pool;
pub mod rails;
pub mod recover;
pub mod rules;
pub mod sequence;
pub mod state;
pub mod supply;
pub mod survey;
pub mod target;
pub mod task;
pub mod vanilla;
