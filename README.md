# ML AIBOT For Minecraft

This repository is a BOT system for Minecraft. Unlike the usual systems that run with a general-purpose LLM at their core, it operates on determinism, RL, and ML.
The system is roughly able to handle movement, mining, building, and crafting (under development), and aims to be somewhat useful for building large machines and structures in survival.
The source code was originally JS based on Mineflayer, but due to memory efficiency and load problems it was migrated to Rust, and the BOT system runs considerably lighter than one that keeps an LLM resident to do the work. Actual memory usage is still under development and fluctuates heavily, so it cannot be measured yet.
The current development environment is Fabric 1.21.1.
Decision-Process-order-driven, another repository I maintain, is derived from this AIBOT and reimports RL elements, but as expected it no longer resembles the original, so please regard it as sloppy research by a self-proclaimed ML researcher.

## Feature Overview

- WEBUI console: There is a console with pages separated per world, where you can check the BOT's status, instructions, and load. If you turn on some items such as RCON and the BOT has permissions, it starts holding debug items. This is completely cheating, so be careful.
- Pit: Performs open-pit mining. Select an area in the console and press the button, and the assigned BOTs start working. Operation has been confirmed at 2*2 chunks, but a problem occasionally occurs where temporary blocks for movement remain.
- Place: Simple block placement. It performs work of that level, such as laying ground to smooth it after open-pit mining. Actual testing has not been done.
- Structure: Builds NBT. There is a track record of building a simple house, but it is not the main element.
- Litematica: Builds from Litematica blueprints. If the server has Syncmatica, the system can load and work from the blueprint sharing feature.
  This is an element currently under development: it can perform actions such as aligning the direction of observers, laying rails made only of L-shaped turns, and packing filters into hoppers, and it can also place blocks at high places.
  Currently I am developing a mechanism to correctly place structures where placement has an order, such as sorting machines, and so far it can create almost everything as long as no advanced circuits are included. As an example, it succeeded in building 90% of a blueprint of the Extremely Efficient Portal based Farm by Verixs, stacked 10 layers vertically.
  In most cases it cannot destroy a few temporary blocks, and sometimes cannot place one trapdoor. Please look forward to future improvements.
- Inventory: You can directly view the BOTs' inventories and move items to yourself or to other BOTs. It is somewhat cheating, but it is not a required feature.
- Tag: You can tag chests, shulker boxes, and ender chests. From tags such as trash bin, tool supply, and ore, it is also possible to tag a "chest containing items for XX-chain furnace In" and have it used as a furnace. However, I have not verified operation of this.
  BOTs supply what they lack from tagged blocks with inventories.

The WEBUI has other tabs, but these are for development. The Snapshot tab renders the surroundings in 2D when a BOT gets stuck, for example.
Brain lets you see the judgments and load of the model called "router," which is the foundation of this BOT system.
CI is literally the CI results, and LOG needs no explanation.

## Running on your own Linux / WSL box

You need only Cargo (rustup; `rust-toolchain.toml` picks 1.99.1). The Rust server and the Rust bots build and run from any checkout:

```bash
AIP_NATIVE=1 tools/sim/build.sh            # the Rust server -> tools/sim/target/bookworm/release/forgeaip-sim
AIP_NATIVE=1 scripts/bot/build.sh          # the bot host  -> rust/aipbot/bin/aipbot
mkdir -p /tmp/w/region && rust/aipbot/bin/aipbot sim run --regions /tmp/w/region --seed 42 --spawn auto --bots 2 --ticks 600 --mode walk --hash
(cd tools/sim && cargo test --release)     # tests whose fixtures are absent print SKIP
```

`scripts/env.sh` sets the roots: `AIP_DATA` holds local data such as cached worlds, the recorded corpus, results and build dirs. It defaults to
`~/.local/share/aip`; set it, or put `: "${AIP_DATA:=/path}"` in `~/.config/aip/env`. `AIP_NATIVE=1` uses the host's cargo instead of the rust
container, and it is the default when docker is missing. The login capture is compiled into `aipbot`, and an empty region folder is generated
by the server from the seed. The T26 tests (`scripts/sim/ci.sh`, `sweep.sh`) still need Node 20, `node_modules` and docker. The real-server
scripts (`scripts/t26/up.sh`, the consoles, `scripts/ops/`) are tied to the maintainer's server.

## Other

- I am building a Rust-made server that is close to Fabric 1.21.1 compatibility for debugging. I have not fully grasped the tick load, but it handles 15 times the simple speed of Java. It accepts clients, but it should not be expected to reach the level of something like Pumpkin.
- My name or things that should not be seen might be somewhere in here. If you find them, please quietly let me know.
- 100% of the code was made by Claude Code. I am not sure whether I can declare that I made it, but the architecture and such are things I thought of, so please let me declare that.
- Please overlook the fact that the repository name clearly differs from the README. I originally started building it for Forge 1.20.1, but with the plan to support vanilla before Mod support, I am developing it on Fabric. I will eventually support MODs.

## Acknowledgments

I express my gratitude to the members of PrismarineJS, the developers of mineflayer, which is the origin.
I express my gratitude to Taichi of the Taichi server, which was the trigger for making this.
