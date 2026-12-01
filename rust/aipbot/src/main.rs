//! The bot host binary (stage 4 of docs/proposed/BOT-RUST-v1.md). Until then it only reports its version.
fn main() {
    println!("aipbot {}", env!("CARGO_PKG_VERSION"));
}
