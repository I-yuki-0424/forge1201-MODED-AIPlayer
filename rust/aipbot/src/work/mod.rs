//! Port of src/work (docs/implemented/BOT-RUST-v1.md stage 3): the work layer's data model (docs/proposed/bot-rust/work-data.md): the world as
//! data, the registries every bot of a host shares (temporary blocks, sites, fixtures), blueprints. The behaviour (worker loop, jobs, service)
//! is ported on top of it by the later stage-3 parts.

pub mod bot;
pub mod builder;
pub mod fixtures;
pub mod jobs;
pub mod js;
pub mod nbtfile;
pub mod ordmap;
pub mod pat;
pub mod shared;
pub mod sites;
pub mod tempblocks;
pub mod temps;
pub mod values;
pub mod world;
