# The runtime image (docs/guides/PORTABLE.md): the bot host / Rust server binary and the data it reads at run time, nothing else.
#   docker build -f docker/run.Dockerfile -t aip-run .
#   docker run --rm -v "$PWD/world":/world:ro aip-run aipbot sim serve --socket /tmp/host.sock --data /tmp/data --rcon 127.0.0.1:25575 ...   (needs REGIONS=/world/region, SIM_SEED, SIM_SPAWN)
# Stage 1 builds `aipbot` (tools/sim and rust/aipcore are linked in) with the toolchain of rust-toolchain.toml; stage 2 is Debian slim with the binary and models/experts.
FROM debian:bookworm-slim AS build
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl gcc libc6-dev && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH CARGO_BUILD_JOBS=6
COPY rust-toolchain.toml /w/rust-toolchain.toml
RUN ch=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' /w/rust-toolchain.toml) \
 && curl -fsSL https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu/rustup-init -o /tmp/rustup-init && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain "$ch" && rm /tmp/rustup-init
COPY rust /w/rust
COPY tools/sim /w/tools/sim
WORKDIR /w/rust/aipbot
RUN nice -n 10 cargo build --release --offline -q

FROM debian:bookworm-slim
RUN useradd -m -u 1000 aip
COPY --from=build /w/rust/aipbot/target/release/aipbot /usr/local/bin/aipbot
COPY models/experts /opt/aip/models/experts
ENV AIPBOT_MODELS=/opt/aip/models/experts SIM_EPOCH_MS=1767225600000
USER aip
CMD ["aipbot", "--help"]
