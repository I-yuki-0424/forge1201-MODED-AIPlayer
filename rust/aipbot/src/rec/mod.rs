//! See src/lib.rs and docs/implemented/BOT-RUST-v1.md section 2.
//! The parity corpus (section 4): `corpus` reads the files scripts/bot/corpus/record.js writes (format: docs/proposed/bot-rust/corpus.md);
//! its JSON is the crate's one parser, `crate::proto::json` (the recorder's tags: `Json::tag_bytes`, `bigint`, `float`). The replayers
//! (L1 codec, L2 client state, L4 command) build on `corpus::Reader`; `follow` drives a whole `host::Bot` with a file (the bot's L2 and L4).
pub mod corpus;
pub mod follow;
pub mod replay;
