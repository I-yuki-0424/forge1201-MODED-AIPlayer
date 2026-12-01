//! See src/lib.rs and docs/proposed/BOT-RUST-v1.md section 2.
//! The parity corpus (section 4): `corpus` reads the files scripts/bot/corpus/record.js writes (format: docs/proposed/bot-rust/corpus.md),
//! `json` is the minimal JSON they need. The replayers (L1 codec, L2 client state, L4 command) build on `corpus::Reader`.
pub mod corpus;
pub mod json;
