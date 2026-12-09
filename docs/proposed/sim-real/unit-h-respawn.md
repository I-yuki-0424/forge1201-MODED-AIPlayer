# Unit h-respawn: respawning after death took 30 s on a real client (TASK-20261208-094, 2026-12-09)

The owner reported that a respawn takes "an extremely long time" with a real 1.21.1 client on the standing Rust server (unit human). The cause was that serve's
same-level respawn never sent game event 13 (`LEVEL_CHUNKS_LOAD_START`). The vanilla client then keeps its terrain screen open for its full 30 s timeout.

## Cause

This was tested before the fix with the protocol checker, and the client side was read from vanilla source.

- **Client side** (vanilla 1.21.1 client source):
  - `ClientPacketListener.handleRespawn` opens `ReceivingLevelScreen` through `startWaitingForNewLevel`.
  - The screen closes when `LevelLoadStatusManager.levelReady()` holds, or after `CHUNK_LOADING_START_WAIT_LIMIT_MS = 30000`.
  - The status leaves `WAITING_FOR_SERVER` only on game event 13 (`loadingPacketsReceived`). It then waits for the section at the player's position (`WAITING_FOR_PLAYER_CHUNK`).
- **Server side** (vanilla `PlayerList.respawn`): the server sends the respawn packet, the teleport, the default spawn, difficulty and experience. It then calls
  `sendActivePlayerEffects` and `sendLevelInfo`. `sendLevelInfo` sends the border, the time, the default spawn, the weather and game event 13.
- **Rust server:** serve's `respawn_player` (`tools/sim/src/serve/players.rs`) stopped after experience. A dimension change already sent the level info,
  through `dims.rs` `level_info`. Unit human had added event 13 at join, but only in the front end and only with `SIM_HUMAN=1`. A respawn never got it.
- **Measured before the fix.** `scripts/sim/human_check.py ... --respawn near|far` ran against a local `aipbot sim serve --speed 1 --pace speed`, using the deployed
  binary from main 4c953869. The respawn packet and the position arrived 0.05 s after PERFORM_RESPAWN. Game event 13 never arrived, in both the near and the far case.
- **The death screen is not late.** The client opens `DeathScreen` from health 0 in `Minecraft.tick` (`isDeadOrDying`). Health 0 arrived 0.05 s after `/kill @s`.

## Fix

1. **Respawn (`players.rs` `respawn_player`):** after experience it now calls `send_effects` and `level_info` (the port of `PlayerList.sendLevelInfo`). This follows the
   order of `PlayerList.respawn`. `dims.rs` `level_info` and `send_effects` are now `pub(super)`; nothing else in `dims.rs` changed. The End-credits respawn already sent both.
2. **Join (`serve/mod.rs` `join`):** game event 13 now comes after the join's weather, for every client, because vanilla sends it to every client
   (`placeNewPlayer` -> `sendLevelInfo`). The `SIM_HUMAN`-only send in `sim_front.rs` `join` is removed.
3. **Same-level respawn resends the view (`sim_front.rs` `deliver`).** Every respawn packet now clears the client's sent and pending chunks and its tracked view,
   not only a respawn into another level. This follows vanilla:
   - `PlayerList.respawn` removes the old player. `ChunkMap.removeEntity` -> `updatePlayerStatus(false)` empties the view. `PlayerChunkSender.dropChunk` sends no forget
     packet, because the old player is not `isAlive()`.
   - `addRespawnedPlayer` -> `ChunkMap.addEntity` -> `updatePlayerStatus(true)` then sends the cache centre and marks every chunk in view pending again.

**Bots' packet streams change, on purpose, toward vanilla:**

- Every join gets one more packet, game event 13.
- Every respawn gets `update_time`, a second `spawn_position`, the weather events while it rains, game event 13 and `update_view_position`.
- Every respawn also resends the whole view: about 441 chunks at view 10, paced by the chunk sender.

So the `[det]` hashes of CI runs that have deaths change.

## Test

- **Unit tests** (`gate.sh respawnh 1`):
  - `respawnh_respawn_sends_level_info_with_event_13` checks the order through event 13, with and without rain.
  - `respawnh_join_sends_event_13_once` checks that event 13 is sent once at join.
- **Protocol check:**
  - Start a local server: `SIM_HUMAN=1 SIM_GAME_PORT=127.0.0.1:P ... aipbot sim serve --speed 1 --pace speed`. Use a free loopback port, never the owner's container.
  - Run `python3 -I scripts/sim/human_check.py 127.0.0.1 P 60 --respawn near|far`.
  - The checker reports the time from PERFORM_RESPAWN to: the respawn packet, the position, event 13, the chunk at the new position held, and level ready. It fails without event 13 or above 5 s.
  - **Result after the fix** (binary of this branch, local port, 2026-12-09):
    - **near:** respawn, position, event 13 and the chunk all arrived 0.05 s after PERFORM_RESPAWN, so the level was ready after 0.05 s. `RESULT: OK`.
    - **far** (`/tp` 400 blocks away first; at the kill the client held 101 chunks and not the join's chunk): the level was again ready after 0.05 s,
      with the spawn chunk resent within one tick. `RESULT: OK`.
    - **Before the fix,** the same two runs on main 4c953869 showed: `game event 13 never` -> `FAIL ... the client's terrain screen stays 30 s`.
- **Checks:** `gate.sh respawnh 1`: `GATE: ok 2 tests match respawnh`. rust/aipbot: `cargo fmt --check` and `cargo clippy --all-targets -D warnings` are clean.
  The join test `u9fam_rain_events_to_players` now expects event 13 after the weather.

## What remains

- **Death message:** `ServerPlayer.die` sends `ClientboundPlayerCombatKillPacket` with the death message, and broadcasts it as system chat when `showDeathMessages` is on.
  serve sends neither. The death screen therefore shows no cause, and the Rust bot's `rl/damage.rs` never sees the packet. Entity event 3 to the viewers is also not sent.
- **Dead player not removed:** a dead player is removed from its level after 20 death ticks (`LivingEntity.tickDeath`, entity event 60, which also stops chunk sending).
  serve does not do this.
- **Not modelled:** `sendPlayerPermissionLevel` (entity event 24-28), `initialize_world_border` and `ticking_state` are not sent at join or respawn.
  The `doImmediateRespawn` gamerule (game event 11) has no effect on the client.
- **Order:** the front end resets the view at the respawn packet. Its cache centre therefore goes out right after the position, where vanilla sends it after the level info.
- **Owner's check:** not done yet. The owner still has to confirm the time on the real client after the coordinator redeploys `aipsim-human`.
