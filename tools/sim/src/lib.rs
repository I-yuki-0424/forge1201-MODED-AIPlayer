//! forgeaip-sim as a library (std only): the simulator's modules for the `forgeaip-sim` binary (src/main.rs) and for the bot host
//! `rust/aipbot`, which links `serve` in-process for the simulated CI (docs/proposed/bot-rust/sim.md: Rust bots against the Rust server in
//! one process, in lockstep). The binary's commands and their behaviour are unchanged.
pub mod anvil;
pub mod anvil_save;
pub mod bonemeal;
pub mod data;
pub mod deg;
pub mod deflate;
pub mod export;
pub mod fire;
pub mod fluid;
pub mod gravity;
pub mod grow;
pub mod inflate;
pub mod jrand;
pub mod json;
pub mod level;
pub mod light;
pub mod mobs;
pub mod moves;
pub mod nbt;
pub mod obs;
pub mod physics;
pub mod plants;
pub mod poi;
pub mod redstone;
pub mod replay;
pub mod rsupport;
pub mod run;
pub mod scan;
pub mod scenario;
pub mod serve;
pub mod sim;
pub mod ticking;
pub mod tile;
pub mod weather;
pub mod wg;
