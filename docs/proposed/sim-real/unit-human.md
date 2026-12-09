# Unit human: the Rust server for the owner's own Minecraft 1.21.1 client (TASK-20261208-094, 2026-12-09)

This unit runs one standing copy of the Rust server (tools/sim through `aipbot sim serve`) at normal speed, 20 ticks/s, so the owner can join with their own Fabric 1.21.1 client before B2 is debugged.

## Connect, operate, stop

- **Address:** `100.77.246.23:25632`. This is on the tailnet only. Use Multiplayer > Add Server or Direct Connect, in offline mode, with any name.
  The port is registered in `docker/tw/ports.json` as `sim-human`. It is not in the worlds registry, so the hub attaches no console or RCON to it.
- **World:** the cached pristine regions of seed `-3948922381433624433` (move_a's world, radius 40 chunks). Chunks beyond that are generated
  on demand. The configured spawn is `0,57,0`. Serve's join scatter puts a player at about `-4.5 72 0.5`, on spruce leaves in a forest.
  Start-up sets `time set 6000` (noon) and `gamerule doDaylightCycle false`. Game mode is survival. Mobs spawn as on Normal.
- **Run:** `scripts/sim/human.sh up [--seed S] [--port P]`. It starts the container `aipsim-human` with restart policy unless-stopped,
  `--memory 3g`, `--cpus 2` and `--init`. Inside the container:
  - the host runs `aipbot sim serve --speed 1 --pace speed` with `SIM_HUMAN=1`, `SIM_VIEW=10` and `SIM_GAME_PORT=127.0.0.1:25565`;
  - a node relay forwards `0.0.0.0:25600` to that loopback port;
  - docker publishes the relay only as `100.77.246.23:25632`.

  The host binary and models are copied to `/mnt/data/forgeaip-play/sim/human/` at `up`, so a rebuild in the checkout does not change what is running.
- **Status:** `scripts/sim/human.sh status` shows the container state, CPU and memory, and a real server-list ping over the tailnet address.
- **Console:** `scripts/sim/human.sh rcon <command>`, for example `rcon tp Seia_Y 0 80 0`. RCON listens only on the container's loopback. Its password is in
  `/mnt/data/forgeaip-play/sim/human/.env` (mode 600) and is never printed. In-game `/commands` also work, see below.
- **Stop:** `scripts/sim/human.sh down`. It removes the container by name. Also remove the schedule hold `sch_OwP-z3Il4VtSw2FT`.
- **Load:** about 570-660 MB RSS and 0.4-3 % CPU while idle with no player.

## What changed in the front end (`rust/aipbot/src/host/sim_front.rs`, branch t094-human)

Bots never send a status ping, so answering it is always on. Everything else is behind `SIM_HUMAN=1`, which only `human.sh` sets.
With the switch off, every test and CI run sends the same packet stream as before, so their `[det]` hashes do not change.

| Change | Why a vanilla client needs it |
|---|---|
| Server-list ping answered (`ServerInfo` JSON for 1.21.1 / protocol 767, `Ping` echoed) | Before this, the server list showed the server as unreachable. |
| `keep_alive` every 300 game ticks (15 s at `--speed 1`) | This is what a real server sends. The client answers it, and it guards against silence. |
| Game event 13 `level_chunks_load_start` after the join | `PlayerList.sendLevelInfo` sends it. It is line 50 of the real capture. Without it the client's loading screen waits 30 s. Serve's join does not send it. |
| `strict_error_handling: false` in login success | A packet the client cannot apply is logged instead of ending the connection. |
| Chunk biome = plains (index 39 of the captured biome list) instead of 0 (badlands) | Fixes the grass, foliage, water and sky colours. |
| Chat `/command` runs as a console command (`@s` = the sender) | `/gamemode creative`, `/tp` and `/time` from the client. The answer text is not sent back. |

## Verified (2026-12-09, from the host, over 100.77.246.23:25632)

1. **Strict protocol client** (`python3 -I scripts/sim/human_check.py 100.77.246.23 25632 70`) gave `RESULT: OK`.
   - **Login and configuration:** offline login success arrived with no compression. The configuration phase sent `feature_flags`, then 11 `registry_data`
     packets covering all 11 synced registries, 313 entries, every entry with its NBT, and 1005 tags. Every packet parsed to its last byte.
   - **Known packs:** no `select_known_packs` was sent. A vanilla client then has no pack to fill a bare entry from, which is why every entry
     must carry its NBT, and here they all did.
   - **Join:** play login arrived, then position `-4.50 72.00 0.50` at 0.1 s. The checker answered with `accept_teleportation` and a move, as the client does. Game event 13 arrived.
   - **Chunks:** 453 chunks in 429 batches, each answered with `chunk_batch_received`.
     Every chunk parsed exactly as the vanilla decoder reads it: 24 sections, palette bit widths, the long count of each data array, biomes, and no bytes left over.
   - **Connection:** keep_alive was answered 4-5 times. The longest silence was 0.2 s, far under the client's 30 s read timeout. The checker stayed connected 70 s.
   - **Commands:** `/gamemode creative @s` changed the game mode at 5.3 s.
2. **Mineflayer** (`scripts/sim/human_probe.js` with the production transport, `MC_PLATFORM=fabric`, `--network host`) logged:
   `PASS 1.21.1 at (-10, 72, -3) on spruce_leaves, game mode survival, time of day 6000; 70 s, keep_alive 5, chunks 453, positions 1, update_time 71`.
3. **Exposure:** `ss -ltn` shows `100.77.246.23:25632` and nothing on 0.0.0.0. `scripts/t26/ports.sh check` is ok. `tests/test_ports_pure.js` is ok.
4. **Merge gate:** `scripts/pc/gate.sh sim 1` and `cargo clippy -D warnings` on rust/aipbot, results in the commit message of the merge.

## What a real client may still hit (not verified: no GUI client can run on this VPS; the owner checks visually)

- **Light:** chunks carry empty light masks, and the vanilla client does not compute initial sky light itself. Caves may look fully lit, or the
  surface may look dark. This is the most likely visual difference. Proper light data needs a light engine in serve.
- **Heightmaps:** every chunk reuses one captured heightmap. This affects rain and snow placement only.
- **Block entities:** chunks carry no block entities. Chests, signs and beds placed in generated structures may render without their entity part.
- **Packets missing at join, compared with the real capture:**
  - `declare_commands`: no command tree, so there are no suggestions and commands show red, but they are still sent and run.
  - `unlock_recipes`: the recipe book is empty.
  - `server_data`, `initialize_world_border` and `set_ticking_state`: client defaults are used.
  - `abilities`: it is sent only after a game mode change.
  - Entity spawns are not wrapped in `bundle_delimiter`.
- **Chat:** plain chat messages are ignored, and command output text is not shown.
- **Client mods:** mods that need server-side Fabric API channels (`minecraft:register`) get none. The front end has a Syncmatica server; other mod channels are dropped.
- **Pace:** the game runs at 1x wall time. If the host falls behind (CPU), it does not catch up in a burst. The `[host]` minute line shows `behind=`.
- **Online-mode features:** chat signing and skins do not work. The login uses the UUID the client sends.
