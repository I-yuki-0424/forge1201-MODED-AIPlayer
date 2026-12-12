//! aipbot: the whole bot in Rust (docs/implemented/BOT-RUST-v1.md, TASK-20261201-087). std only.
//!
//! Layering is one way: `proto` <- `net` <- `client` <- `act` <- `bot` <- logic (`skills`, `stack`, `nav`, `experts`, `build`, `work`, `rl`) <- `host`; `data` and `world` are used by everything above `proto`.
//! Nothing above `proto`/`net`/`data` knows a protocol version or a mod: versions are tables, mods are data and registered channels.
//!
//! - `proto`: codec of protocol 767 (Fabric 1.21.1), generated packet table, raw passthrough of unknown packets
//! - `net`: one connection: framing, compression, login/configuration/play, keep-alive, channels and the login-plugin hook
//! - `data`: generated vanilla tables + the Registry built from them and the server's registry data
//! - `world`: THE world store: one World per (server, dimension), shared by all bots of the host
//! - `client`: per-bot state from packets (player, entities, inventory, windows, time)
//! - `act`: the per-tick loop: physics, controls, dig, place, use; input frames -> packets
//! - `bot`: one bot assembled from its parts (Session, Inventory, Body), driven with explicit time
//! - logic (stage 3, ports of src/): `skills` (action layer), `stack` (router), `nav`, `experts`, `build` (crews), `work` (bots, jobs, service logic), `rl`
//! - `host`: many bots, scheduler, control socket (the src/work/service API), metrics
//! - `rec`: the parity corpus: reader and replayers (L1 codec, L2 client state, L4 command)
//! - `zlib`: inflate (zlib, gzip) and a stored-block zlib writer, shared by `net` and `rec`

// the planner's test fixtures and event heap (build/sequence) use tuple types and a doc list that clippy 1.99 flags; kept here so those files stay free for their owners
#![allow(clippy::type_complexity, clippy::doc_lazy_continuation)]

pub mod act;
pub mod bot;
pub mod build;
pub mod circuits;
pub mod client;
pub mod data;
pub mod experts;
pub mod host;
pub mod nav;
pub mod net;
pub mod proto;
pub mod rec;
pub mod rl;
pub mod skills;
pub mod stack;
pub mod work;
pub mod world;
pub mod zlib;
