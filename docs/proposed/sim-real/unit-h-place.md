# Unit h-place: Tweakeroo flexible placement on the Rust server (TASK-20261208-094, 2026-12-09)

The owner reported that diagonal placement with Tweakeroo did not work on the standing Rust server (`aipsim-human`). This page records what
Tweakeroo sends, what the Rust server did with it, what was changed to match vanilla 1.21.1, and what is still open.

## What Tweakeroo sends (read in its source)

Source: sakura-ryoko/tweakeroo branch 1.21, `PlacementTweaks.java`: `tryPlaceBlock`, `handleFlexibleBlockPlacement`,
`processRightClickBlockWrapper`.

- With the Carpet accurate-placement protocol off (the default), every flexible mode uses only vanilla packets. Rotation, offset (the
  "diagonal" one) and adjacent all work the same way:
  1. a `LookAndOnGround` packet with a cardinal yaw (`facing.asRotation()`; in offset/adjacent mode without rotation, that is the player's
     own direction rounded to a cardinal yaw);
  2. a `UseItemOn` packet. Its block position is the replaceable target cell itself, not a neighbour. The face is turned in rotation mode.
     The hit point is moved by the same whole blocks as the cell;
  3. a second `LookAndOnGround` that turns the player back.
- On the server, `BlockPlaceContext` sees that the clicked cell can be replaced (`replaceClicked`) and places the block in that cell. That
  is how a block ends up "in the air" or diagonal. The server only checks `handleUseItemOn`'s reach (`canInteractWithBlock(pos, 1.0)`) and
  the hit point (within 1.0000001 of the cell's centre).
- With the protocol on, Tweakeroo encodes the facing in hit x (`x = pos.x + 2 + facing*2 ...`). Vanilla rejects that hit point as too far
  from the centre. The owner's server is vanilla, so this mode cannot work there, as on a real vanilla server.

## What the Rust server did (tested with scripted packets, `place_h.rs`)

- The look packet then the use packet in the same tick: handled in arrival order (`sim_front.rs` `play_packet` hands each packet to serve at
  once; `moved` applies the rotation). The use on an air cell replaces that cell. Offset/diagonal placement in the air, slab and stair halves
  from the hit height, log axes from the turned face, hoppers from the face, and repeaters needing a block below all worked already.
  **The owner's failure was not reproduced at the packet level.** Its cause is not known (inferred possibilities: the client's own settings,
  for example the accurate-placement protocol being on; a block family listed below; the client-side check against the chunk data).
- Differences from vanilla that were found and fixed:
  1. **Head yaw.** `Direction.orderedByNearest(player)` reads `getViewYRot(1)`. For a living entity that is `yHeadRot`, which
     `Player.serverAiStep` copies from `yRot` once per `ServerPlayer.doTick`. A look packet handled later in the same tick therefore does
     **not** change the looking order on vanilla, but the pitch is current. The sim used the packet's yaw for everything.
     - Now `Conn.head` is set in `conn_tick` (not while dead).
     - `placement_head` and `placement_attached_head` take the head yaw for the looking order. This covers pistons, observers, dispensers,
       droppers, barrels, crafters, levers, buttons, lanterns and tripwire hooks.
     - `getHorizontalDirection` still reads yRot, so stairs, repeaters, chests, gates, doors, beds and rails follow the new yaw.
     - In practice, on vanilla a Tweakeroo rotation of a piston or observer horizontally only takes effect if the look was already applied
       on an earlier tick; the sim now does the same.
  2. **Torches, signs, banners, ladders.** `StandingAndWallBlockItem.getPlacementState`, `WallTorchBlock`, `WallSignBlock`,
     `WallBannerBlock` and `LadderBlock.getStateForPlacement` walk `getNearestLookingDirections`. The sim took the clicked face instead.
     - Before: a torch or sign clicked on a bottom face was never placed, and a ladder clicked on a floor was never placed.
     - Before: on a replaced cell (Tweakeroo) the clicked face decided instead of the look.
     - Now `place_h::placement_wall` ports the loop: the wall state is computed once, then the standing state when DOWN comes first, and
       ladders are refused when stacked out of a ladder's face.
  3. **Doors clicked on a bottom face.** `DoorBlock` refuses only by the cell above. A replaced cell clicked on its bottom face is now placed.
     A normal bottom-face click is still refused by the cell-above check.
  4. **Hit-vector check.** It is now computed as vanilla does: `(pos + cursor) - (pos + 0.5)` in doubles. This rounds the same way far
     from the origin.

## Tests (`gate.sh placeh 2`)

`tools/sim/src/serve/place_h.rs` has 4 tests, `placeh_*`:
- the rotation sequence (look, use, look) in one tick for 9 families, plus the next-tick case;
- offset into the air;
- reach and the hit-vector limits;
- the wall families following the look.

## Do the bots' packet streams change?

Yes, in two cases. A bot that sends a look and a use in the same tick now gets the vanilla state, built from the previous tick's head yaw,
for pistons, observers, dispensers, droppers, barrels, crafters and the attached blocks. Torches, signs, ladders and doors clicked as
described above now place where vanilla places them. Everything else is unchanged.

## What remains

- `ServerPlayer.teleportTo` sets `yHeadRot` at once. The sim updates it on the next tick (the teleport code is in `dims.rs`, which another
  branch is changing).
- Tracking sends the body yaw as the head yaw (`tracking.rs`). Vanilla sends `yHeadRot`; this unit leaves that unchanged.
- The test is at the serve level; it was not run with a real Tweakeroo client. The owner should retry after the redeploy, with the
  accurate-placement protocol off. If it still fails, a packet capture of the client (`scripts/sim/human_check.py`) is the next step.
- Other families that use the looking order and are not modelled (for example hanging signs, wall skulls) were not reviewed.
