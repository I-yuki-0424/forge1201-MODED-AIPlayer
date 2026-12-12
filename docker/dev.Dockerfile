# The development image (docs/guides/PORTABLE.md): everything to build, test and run the simulated CI of this repo in one container, as a non-root user.
# Debian bookworm slim + the Rust toolchain pinned by rust-toolchain.toml (copied into the build context by dev.Dockerfile.dockerignore) + Node 20 (the
# exact image of scripts/t26/profile.sh NODE_IMG, the one the test harness runs on) + python3 + git + a C linker. Nothing else.
#   docker build -f docker/dev.Dockerfile -t aip-dev .      (scripts/dev.sh and .devcontainer/devcontainer.json do this for you)
ARG NODE_IMG=node@sha256:2cf067cfed83d5ea958367df9f966191a942351a2df77d6f0193e162b5febfc0
FROM ${NODE_IMG} AS node

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl git python3 gcc libc6-dev libstdc++6 \
 && rm -rf /var/lib/apt/lists/* && git config --system safe.directory '*'
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx
# the toolchain: world-readable under /usr/local, so any user id can run it (rustup is only read at run time)
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
COPY rust-toolchain.toml /tmp/rust-toolchain.toml
RUN ch=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' /tmp/rust-toolchain.toml) \
 && curl -fsSL https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu/rustup-init -o /tmp/rustup-init && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain "$ch" -c rustfmt -c clippy \
 && rm -rf /tmp/rustup-init /tmp/rust-toolchain.toml /usr/local/rustup/downloads /usr/local/rustup/tmp
# run time: the caches live under /cache (named volumes in scripts/dev.sh and the devcontainer), writable by any user id; the repo is mounted at /w
RUN useradd -m -u 1000 -s /bin/bash dev && mkdir -p /cache/cargo /cache/npm /cache/home /w && chmod -R 1777 /cache && chown dev /w
ENV AIP_IN_DEV=1 AIP_NATIVE=1 AIP_DATA=/w/.aip-data HOME=/cache/home npm_config_cache=/cache/npm CARGO_HOME=/cache/cargo CARGO_BUILD_JOBS=6 GIT_LFS_SKIP_SMUDGE=1
USER dev
WORKDIR /w
CMD ["bash"]
