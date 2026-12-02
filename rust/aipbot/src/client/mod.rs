//! See src/lib.rs and docs/implemented/BOT-RUST-v1.md section 2; this module: docs/proposed/bot-rust/client.md.
//!
//! The per-bot session and the client state, ported from mineflayer (the JS bot is the oracle, through the corpus):
//! - [`Session`]: one `net::Conn` (or a recorded stream), the Registry from the configuration phase, the bot's place in the shared
//!   `world::Worlds`, the [`State`]; it dispatches each play packet once, in arrival order, to the world store, the State and the
//!   two hooks ([`InvHook`], [`ActHook`]; who gets what: [`hooks::route`]).
//! - [`State`]: health, food, game, time, experience, weather, entities, players, chat, sleeping, spawn point, ticking.
//! - `inv`: the inventory and windows (the inventory agent's directory).

pub mod hooks;
pub mod inv;
pub mod js;
mod session;
pub mod state;
pub mod view;

pub use hooks::{ActHook, InvHook, NoHook, Route};
pub use session::{duty_packet, Counts, Session, Shared};
pub use state::{Chat, ChatBody, Duty, Entity, Event, Player, State};

#[cfg(test)]
mod tests;
