//! Port of src/stack (docs/implemented/BOT-RUST-v1.md stage 3; docs/proposed/bot-rust/skills.md): the router of the command stack
//! (docs/implemented/COMMAND-STACK-v1.md, binding) and the goal layer above it (explore, obtain). Async over the same task machinery as the
//! action layer (`skills::exec`); what they need from the walkers, the experts and the work layer is the [`router::Deps`] /
//! [`explore::Goals`] traits.

pub mod explore;
pub mod obtain;
pub mod router;

pub use router::{decide, run, Decision, Deps, Do, St, Travel};
