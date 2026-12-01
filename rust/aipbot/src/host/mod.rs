//! The host: many bots in one process (docs/proposed/BOT-RUST-v1.md section 2; this stage: docs/proposed/bot-rust/bot.md).
//!
//! - [`bot`]: one bot assembled from its parts (Session, Inventory, Body and the rest of `act`), driven with explicit time
//! - [`sched`]: the live scheduler: worker threads that each drive a share of the bots at the server's tick rate
//! - [`live`]: the live checks (`aipbot live`, `aipbot swarm`) with [`rcon`] (the server's view)

pub mod bot;
pub mod live;
pub mod rcon;
pub mod sched;

pub use bot::{At, Bot, Kit, Note, Options};
