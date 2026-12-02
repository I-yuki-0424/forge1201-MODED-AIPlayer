//! Port of src/rl (docs/implemented/BOT-RUST-v1.md stage 3; docs/proposed/bot-rust/rl.md): the bot side of the RL environment. The DPOD
//! file API (two JSON-lines files, docs/implemented/RL-INTERFACE-v1.md) stays byte-identical: the Python learners cannot tell which runtime
//! wrote the stream.
//!
//! - [`js`]: JSON.stringify, Number#toString, Math.log1p, localeCompare: the JS the messages are made of, bit for bit
//! - [`spec`] (action_spec.js), [`goal`] (goal.js), [`observation`] (observation.js, mineflayer's crosshair)
//! - [`space`] (skill_space.js: the K candidates and the skill-level observation; the experts build on it), [`reward`] (crafter_reward.js)

pub mod board;
pub mod channel;
pub mod controls;
pub mod damage;
pub mod drive;
pub mod env;
pub mod events;
pub mod goal;
pub mod js;
pub mod observation;
pub mod progress;
pub mod rcon;
pub mod reward;
pub mod run_env;
pub mod run_skill_env;
pub mod sha256;
pub mod space;
pub mod spec;
