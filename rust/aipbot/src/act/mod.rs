//! `act`: the bot's body and its per-tick loop (docs/implemented/BOT-RUST-v1.md section 2; docs/proposed/bot-rust/act.md).
//!
//! The JS that runs on Fabric 1.21.1 today is the specification, ported call for call:
//!
//! - [`body`]: mineflayer's physics plugin (the tick, the movement packets, the forced update, teleport + confirm, knockback, controls and
//!   their entity_action packets, `look`), the bot's own entity_velocity, the health plugin's death / respawn request, the held-slot echo;
//!   the native physics' sprint notice (src/native/index.js) and the fall guard in the tick
//! - [`physics`]: src/native/physics/index.js (PlayerState <-> native state, the carried fields) over `aipcore::physics`
//! - [`fallguard`] (src/build/fallguard.js)
//! - [`inputs`]: src/skills/body.js (one input frame per tick: keys, look, hotbar, Q / F, attack with the dig state machine, use with
//!   placing and item use) and the mineflayer helpers it calls (swingArm, attack, useOn, activateItem, deactivateItem)
//! - [`clock`]: src/transport/time_scale.js; [`conv`]: mineflayer's angle conversions; [`facts`]: what the body reads from the client
//!
//! Outgoing packets are the generated 767 types (`proto::v767::play_s::Packet`), in the order the JS writes them.

pub mod body;
pub mod clock;
pub mod conv;
pub mod digger;
pub mod facts;
pub mod fallguard;
pub mod inputs;
pub mod jsmath;
pub mod overlay;
pub mod physics;

pub use body::{Body, Clock, Out, Ticked};
pub use clock::TimeScale;
pub use digger::Digger;
pub use facts::{Attr, Facts, GameMode, Modifier};
pub use fallguard::FallGuard;
pub use inputs::{Frame, Inputs};
pub use overlay::Overlay;
pub use physics::{Controls, Entity, Key, Physics, KEYS};
