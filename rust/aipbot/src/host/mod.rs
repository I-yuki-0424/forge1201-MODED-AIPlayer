//! The host: many bots in one process (docs/implemented/BOT-RUST-v1.md section 2; this stage: docs/proposed/bot-rust/bot.md).
//!
//! - the bot itself is `crate::bot` (one bot assembled from its parts; below the logic layers, which drive it)
//! - [`sched`]: the live scheduler: worker threads that each drive a share of the bots at the server's tick rate
//! - [`live`]: the live checks (`aipbot live`, `aipbot swarm`) with [`rcon`] (the server's view)

#[cfg(test)]
mod clock094_tests;
#[cfg(test)]
mod lat094_tests;
pub mod live;
pub mod rcon;
pub mod sched;
pub mod service;
pub mod sim;
pub mod sim_front;
pub mod sim_lat;
pub mod sim_rcon;
pub mod sim_sync;
pub mod sim_tcp;

pub use crate::bot::{At, Bot, Kit, Note, Options};
