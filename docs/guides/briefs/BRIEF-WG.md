# Common rules for the world generation units (TASK-20261203-089)

Read BRIEF-COMMON.md first, in the same folder. These rules add to it.

- Goal: tools/sim generates chunks exactly as vanilla 1.21.1, the same block states at the same positions for the same seed, at every chunk status. Each unit owns some stages of that pipeline.
- The oracle is what the REAL Fabric 1.21.1 server generates, read from /mnt/data/forgeaip-play/wg/oracle/. The format and how to make new requests are in docs/proposed/fabric-engine/wg-oracle.md (scripts/wg/oracle.sh). Each stage is dumped separately (noise, surface, carvers, features, full, post), plus density.json (NoiseRouter values and biomes at sample points) and structures.json.
  - Make more oracle data whenever you need it: new seeds, chunks or sample points. Each run is a throwaway server with no network.
- Tests run through scripts/pc/rust.sh (on the VPS since 2026-12-07; the oracle data is read in place there).
  - The first unit that needs it adds a `wgfx` form to scripts/pc/rust.sh that copies /mnt/data/forgeaip-play/wg/oracle to /root/aip/fx/wg/oracle on the PC, and exports SIM_WG_ORACLE=/root/aip/fx/wg/oracle in env_lines. Copy it again whenever you add oracle data.
  - Oracle tests read SIM_WG_ORACLE. They skip with a message when it is unset, but a successful comparison must print a line starting with `ORACLE ` (e.g. `ORACLE noise 1082013240725284109 34/34 chunks exact`). Your test command greps for that line, so a skipped test cannot pass.
- Vanilla's world generation is data-driven. Read the worldgen JSON (noise_settings, density_function, noise, biome, configured_feature, placed_feature, structure, structure_set, template_pool, processor_list, and the structure .nbt templates) from the server jar at /mnt/data/forgeaip-play/fabric/1.21.1/base/versions/1.21.1/server-1.21.1.jar.
  - Follow tools/sim/gen_loot.py: a generator script writes compact data files into tools/sim/data/ that tools/sim loads, or embed them as tools/sim does for its other data. Do not hand-copy data.
- Exactness:
  - Port the Java faithfully: the same random source and seeding (RandomState, PositionalRandomFactory, WorldgenRandom with its decoration and feature seeds), the same float and double arithmetic, the same order.
  - Where the output does not match the oracle, find the cause; never tune numbers to make it match.
  - Report the match rate per stage per seed, and list every remaining difference with its cause.
- Performance: generating a chunk must stay reasonable (record ms per chunk at each stage in your unit doc). The server generates chunks only where it has no saved region data.
- Where the server uses generation: dims.rs / ensure_level makes "empty air" levels today, and the overworld outside a saved region is unloaded. Hooking generation into the server (on chunk load, the level's generator from level.dat WorldGenSettings) is the last unit's job unless your brief says otherwise. Until then, the pipeline is a library with an API (generate chunk (cx, cz) up to status S), used by your tests.
- HARD RULE: worlds with saved regions (every CI world) must behave byte-identically. The bot host's determinism test rust/aipbot/tests/host_sim.rs is part of every unit's test command.
