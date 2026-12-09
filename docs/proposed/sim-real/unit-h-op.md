# Unit h-op: operators (`op` / `deop`, permission level, ops.json) on the Rust server

The owner asked for operator rights for Seia_Y on the standing human server; `scripts/sim/human.sh rcon "op Seia_Y"` answered "Unknown or incomplete command" (TASK-20261208-094).

## Cause (tested)
`tools/sim` had no `op` / `deop` (the command table of `serve/commands.rs` falls through to `UNKNOWN`), no operators' list, no permission level, and never
sent the client its level (`ClientboundEntityEventPacket` 24 + level, `PlayerList.sendPlayerPermissionLevel`), so a real client treats the player as level 0:
no F3+F4 game-mode switcher, no creative-only actions. The chat path of the human front end ran every `/command` as the console (level 4) for everybody.

## Fix (`tools/sim/src/serve/ops.rs`, ports of PlayerList.op / deop / sendPlayerPermissionLevel / isOp, MinecraftServer.getProfilePermissions, OpCommand, DeOpCommands, ServerOpList)
- `op <targets>` / `deop <targets>` (name or selector); answers `Made X a server operator`, `Made X no longer a server operator`, `Nothing changed. The player already is an operator` / `... is not an operator`.
  The entry's level is `op-permission-level` (default 4; `SIM_OP_LEVEL` 1-4); the console (RCON, harnesses) is level 4 and never checked.
- The list: `SIM_OPS_FILE` (ops.json in vanilla's format: uuid = offline uuid, name, level, bypassesPlayerLimit) is read at start and rewritten at every change;
  `SIM_OPS=a,b` adds names at start. `human.sh up --op NAME` (repeatable) sets `SIM_OPS`; the file is `/mnt/data/forgeaip-play/sim/human/ops/ops.json` (mounted rw),
  so the list survives a container restart and a later `up` without `--op`.
- Client side: on `op` / `deop` of an online player, `entity_status` 24 + level (28 for level 4). In the front end (SIM_HUMAN only) also on join (after the
  LEVEL_CHUNKS_LOAD_START event; vanilla sends it after the recipes, before the scoreboard) and after every `respawn` packet (PlayerList.respawn).
- A person's chat command (SIM_HUMAN path only, `{"op":"cmd","as":NAME}`) needs the level of its root node: 0 for list, msg/tell/w, me, teammsg/tm, trigger; 2 for most
  (seed included, dedicated server); 3 for op, deop, ban*, pardon*, kick, banlist, whitelist, debug*, raid, tick, setidletimeout, transfer; 4 for stop, save-*, publish, jfr, perf
  (the `requires(hasPermission(n))` of each class). A refused command is answered "Unknown or incomplete command, see below for error" (a system_chat to the person).

## Bots
No change to any bot's packet stream: nothing is sent on join for bots (SIM_HUMAN only), `op` is only used by hand, the `cmd` request without `as` is the old one.
The default ops list is empty, so `[det]` hashes stay equal.

## Tests (`opsh`)
`opsh_op_deop_send_the_permission_event_and_persist` (events 28 / 24, messages, file round trip, offline name, `@a`),
`opsh_a_person_without_the_level_is_refused_as_the_dispatcher_does` (levels, `as`, refusal packet, op-permission-level 2).

## What remains
- The command tree (`ClientboundCommandsPacket`, also re-sent by vanilla with the level) is not modelled: the client does not filter or complete commands by level.
- A command nested in `execute ... run` is checked by its root (`execute`, level 2) only; matters only for `SIM_OP_LEVEL` below 3.
- Refusal text goes out as a system_chat; the client does not show chat text yet (unit-human gap).
- The respawn event is sent after the whole respawn batch of packets, vanilla sends it after sendLevelInfo (same relative position).
- Not run against the real server (no differential scenario for ops).
