# Unit h-proj: thrown projectiles and dropped items on a real client (TASK-20261208-094, 2026-12-09)

The owner (real 1.21.1 client, standing server `aipsim-human`): "Thrown snowballs: for a moment the velocity appeared to be 0 and it fell, then it immediately
flew along its proper parabolic arc. The hitbox was on the parabolic path." The server-side path was right; the client was told too late.

## Cause (read from the Java, not yet seen on a GUI client)

- `ClientboundAddEntityPacket` carries a velocity, but the 1.21.1 client does **not** apply it: `Entity.recreateFromPacket` sets position, rotation, id and UUID only.
  The motion of a spawned non-living entity comes from `ClientboundSetEntityMotionPacket`, which `ServerEntity.sendPairingData` appends to the pairing
  (`bl && !(entity instanceof LivingEntity)`, `bl` = `EntityType.trackDeltas()`, true for snowballs, eggs, pearls, potions, arrows, items, TNT, falling blocks ...).
- This server sent the add packet only. The first `entity_velocity` came from `send_object_changes` at object tick 10 (`updateInterval` 10, and `tick > 0`), so the
  client's snowball had zero motion for 10 ticks (0.5 s), fell under its own gravity, and then jumped onto the real arc. The hitbox (server side) was never wrong.
- The same gap existed for every projectile (snowball, egg, experience bottle, potion, arrow/trident, fireballs, shulker bullets, wind charges), primed TNT, boats and
  minecarts, falling blocks and dropped items (item entities have `updateInterval` 20: a dropped or thrown stack hung for a second on the client).
- Pairing was also not one `ClientboundBundlePacket` (`ServerEntity.addPairing` sends `new ClientboundBundlePacket(list)`), so a client tick could fall between the add packet and
  its data.

## Fix (faithful to ServerEntity.addPairing / sendPairingData)

- `tools/sim/src/serve/mob/track.rs`: `spawn_object_with` sends one bundle: add packet, the entity data when it is not at its default, and the motion packet
  (`entity_velocity` = `lastSentMovement`) for the kinds with `trackDeltas` (`Server::track_deltas`: not end crystals, evoker fangs, leash knots, paintings, item frames).
  `spawn_object_to` (every projectile, TNT, vehicles, frames) goes through it. `spawn_mob_to` is wrapped in a bundle too.
- Entity data now sent at pairing: the item stack of a snowball, egg and experience bottle (`ThrowableItemProjectile.DATA_ITEM_STACK`, one item), and of a thrown potion
  (`potion_contents`); TNT's fuse and a cloud's radius stay as they were, now inside the bundle.
- An egg and an experience bottle were paired with type `snowball` (they share the snowball store): they now use their own entity type (`keys.thrown_as`, dt10.rs).
- Dropped items (`entities.rs spawn_packets`, also the join's `pair_items`) and falling blocks (`falling.rs`) get the same bundle with the motion packet.
- `rust/aipbot/src/host/sim_front.rs`: the `bundle_delimiter` packet (empty body) is a known serve packet (`SERVE_PACKETS`, `static_name`, the sample table).

## Tests (`cargo test projh`, `serve/projh_tests.rs`)

- snowball: bundle_delimiter, spawn, item data (one snowball), entity_velocity equal to the spawn velocity and pointing along the throw (yaw 0, pitch -20), bundle_delimiter;
- egg / experience bottle: own entity type and item; dropped item (Q): bundle with stack and a non-zero motion; `track_deltas` by entity type;
- `u15fam_every_serve_packet_encodes` (front end) covers the new packet name.

## Do bots' packet streams change? Yes

Every pairing of an object now has an `entity_velocity` right after the spawn, and every pairing (mobs included) is framed by two `bundle_delimiter` packets.
Same state, more packets; bots that apply `entity_velocity` to a tracked entity now know a projectile's motion at once (vanilla behaviour). The `[det]` hashes of CI runs change.
`aipbot` ignores the delimiter (no handler); the frozen JS front end passes the unknown name through.

## What remains

- The spawn snapshot is taken when this server's tracker runs, after the entity's first move of that tick; vanilla pairs at `addFreshEntity` (position and motion before the first move,
  then a relative move in the same tick). The client ends in the same state; one tick of lerp differs.
- `send_object_changes` still sends `entity_teleport` with rotation 0 and `onGround` false every `updateInterval`, where vanilla sends relative `Pos`/`PosRot`/`Rot` moves (arrows always `PosRot`), a
  teleport only when more than 8 blocks, every 400 ticks or on a ground change. The client re-derives a projectile's rotation from its motion, so it is hardly visible.
- Arrow entity data (crit flag, pierce level, `in_ground`, tipped colour) and firework rocket type/data are not sent (rockets still appear as snowballs). Ender pearls do not exist in this server.
- `spawn_mob_to` still sends an `entity_head_rotation` that vanilla's `sendPairingData` does not (the add packet carries the head rotation).
