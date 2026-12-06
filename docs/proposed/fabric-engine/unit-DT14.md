# Unit DT14: item frames, paintings and armor stands in the Rust server, checked by the differential test

Unit DT14 adds the hanging entities (item frame, glow item frame, painting) and the armor stand to tools/sim, ported from vanilla 1.21.1, and
28 `n4_` differential scenarios; all of them and n2_place_hanging are identical to the real Fabric 1.21.1 server in strict mode, and so is
the whole catalogue (353 of 353, report-20261206-172920 and -173217).

## What now matches vanilla

- `serve/hanging.rs` (BlockAttachedEntity, HangingEntity, ItemFrame, GlowItemFrame, Painting, HangingEntityItem, ItemFrameItem):
  the box and position by face, the rotation (a frame on the floor or ceiling: pitch -90 / 90), survives (block collision, the frame's
  block behind solid or a diode, the painting's whole support box, no other hanging entity in the box; fixed frames always), the check on
  the 101st tick (checkInterval++ == 100), placement (the id and the entity random are drawn before survives is asked, as the constructor
  does), Painting.create (the `placeable` tag in its order, the largest area, the draw with the painting's random), the item put in and
  one taken from the stack, the 8 rotation steps, hits (the item out with ItemDropChance's draw, then the frame; a fixed frame ignores a
  survival player), dropItem's order and position (0.15 along the facing, the level's random motion), updateNeighbourForOutputSignal on
  every setItem / setRotation, the comparator reading of exactly one frame behind a conductor (Rs.frames, ComparatorBlock.getItemFrame:
  max of frame and block), the saved keys and summon tags (Air 300 and Fire 0 when the tag has none), loading from region files.
- `serve/mob/armor_stand.rs` (ArmorStand, ArmorStandItem, ArmorItem.dispenseArmor): the armor stand is `Kind::ArmorStand` and rides on
  the mob tick (LivingEntity physics), with ArmorStand's changes as hook lines: no AI step, no ambient clock, tickHeadTurn, not pushable,
  travel only with physics (marker / NoGravity), ArmorStand.hurt (wobble then a break within 5 ticks: the item, then hands and armour at
  the block above; explosions, fire tags, out_of_world), interactAt (getClickedSlot, disabledSlots' bits, swapItem), placement (the clicked
  or the next cell, the free box, EntityType.create's getYOffset and its yaw draw from the level's random, the 45-degree snap), the
  dispenser's armour onto stands and mobs (canTakeItem), the saved keys without Mob keys, attributes only the living ones, the summon tag
  (Small, ShowArms, NoBasePlate, Marker, Invisible, DisabledSlots, Pose, ArmorItems, HandItems, NoGravity).
- Packets: frames and paintings through ClientboundAddEntityPacket (block position, data = 3D facing) to players within 10 chunks, entity
  data (frame item 8 via `entity_metadata`, rotation 9, painting variant 8 as `{width, height, assetId}` as rust/aipbot's codec names it,
  invisible flag), the changes on the next tick, the removal; the armor stand as a mob with data 15 (client flags) and 16-21 (poses).

## Tests

`cargo test dt14` (9): boxes and rotations, variant registry ids, n2_place_hanging's real values, frame item / rotation / hits / comparator,
the 101st-tick check and the fixed frame, frame packets (spawn, item, rotation, removal), the painting variant packet, armor stand slots and
filter flags, armor stand hits and equipment. Gate `scripts/pc/gate.sh dt14 6`: ok; host_sim: ok (its hash unchanged). Two older tests that
used `minecraft:armor_stand` as an unmodelled entity now use `minecraft:marker` (Kind count 81 -> 82).

## What is left

- ArmorStand.pushEntities (rideable minecarts pushed by a stand), pistons and explosions moving or breaking hanging entities, maps in frames
  (MapItemSavedData frames), the custom name of a dropped armor stand, ArmorItem dispensing onto players: not modelled, not in a scenario.
- Hanging entities tick after the mobs (vanilla: in the level's entity order); only their drops draw from the level's random, so the order
  matters only when another entity draws in the same tick.
- The painting variant's network form follows rust/aipbot's codec (direct width / height / assetId); vanilla 1.21.1 sends a registry holder.
