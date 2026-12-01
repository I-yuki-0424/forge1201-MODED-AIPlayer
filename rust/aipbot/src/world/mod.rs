//! THE world store: one [`World`] per (server, dimension), shared by every bot of the host (BOT-RUST-v1 section 3; API, conflict
//! rule, cases and measurements in docs/proposed/bot-rust/world.md).
//!
//! What the client side calls, per bot connection (`bot` = the host's id of that connection; bodies are packet bytes after the id):
//!
//! - `login` / `respawn`: [`Worlds::enter`] with the server id, the dimension key (`worldState.name`) and its [`Dim`] (min y and height
//!   from the dimension_type registry, palette widths from the block/biome registries); [`Worlds::reset`] for mineflayer's
//!   `switchWorld` inside the same world; [`Worlds::leave`] on disconnect.
//! - play packets on the returned world: [`World::map_chunk`], [`World::unload`] (with [`decode::unload_chunk`]),
//!   [`World::block_change`], [`World::multi_block_change`], [`World::block_entity_data`], [`World::chunk_biomes`],
//!   [`World::explosion`]. `update_light` is not stored (nothing reads light).
//! - reads: [`World::snapshot`] / [`World::snapshot_for`] per search (lock-free after the first read of a column, implements
//!   `aipcore::world::World`), [`World::state`] for a single cell, [`World::version`] for caches.

mod container;
pub mod decode;
mod read;
mod store;

pub use container::{Bits, Container};
pub use decode::{BlockEntity, ColumnData, Widths};
pub use read::Snapshot;
pub use store::{BotId, Counts, Dim, Outcome, Section, World, Worlds};

#[cfg(test)]
mod tests;
