# Unit DT4: random ticks, TNT and a comparator tick of the differential test, found by tracing Level.random on both servers

Unit DT4 made seven differential-test scenarios behave the same on the real Fabric 1.21.1 server and on tools/sim (rt_wheat,
rt_cane_cactus, rt_fire, tnt_redstone, tnt_chain, ds_dispense_tnt_fire, rs_comparator_subtract; rt_grass_spread and rt_ice_snow stay
the same) by logging every Level.random draw on both sides and fixing the first draw that differed (docs/proposed/fabric-engine/dt.md).

## The draw trace (off by default)

- Real side: `DT_TRACE=id,id|all scripts/dt/run.sh ...` passes `-Ddt.trace` to tools/dt-mod; it writes `<id>.trace` next to the dumps:
  `T <game time>` before each server tick, `C <command>`, `D <bits> <value> <4 caller frames>` for each LegacyRandomSource.next of the
  scenario's Level.random (mixin RandomTrace; frames in intermediary names, map them with Loom's mappings.tiny), `P x y z` for each
  Level.getBlockRandomPos (BlockPosTrace), `X x y z` / `B n` for each explosion's centre and block count (ExplosionTrace).
- Rust side: `DT_TRACE=id forgeaip-sim dt dt/<id>.json` writes the same lines on stderr; `D` carries the calling file:line
  (`#[track_caller]` on JRandom's drawing methods; a random is traced by its `set_trace` mark, which moves with it).
- Compare the two line by line on (kind, bits, value); the first differing line names the cause.

## Causes found and fixed

| scenario | first differing draw | cause and fix |
|---|---|---|
| rs_comparator_subtract | (no draw) a comparator tick in the setup | `item replace` into a chest is BaseContainerBlockEntity.setItem, which calls setChanged: the comparator is told. DT1 had made every container silent; now only the hopper (HopperBlockEntity.setItem) is, and a furnace tells only for a new item in slot 0 (commands.rs) |
| rt_wheat (first in a run) | the first chunk of the loop | real-side harness: the forced chunks -2..2 load asynchronously, so a first scenario saw only the spawn chunks -1..1 tick. The mod now starts a scenario only when all 25 chunks are entity and block ticking |
| rt_fire and any scenario after one with `rules` | the number of iceandsnow draws per chunk | real-side harness: a scenario's game rules stayed for the next scenarios (rt_fire ran at randomTickSpeed 200, the TNT scenarios at 100 or 200). The runner's rules are now set again before every scenario |
| rt_cane_cactus | positions in section y -16..-1 | LevelChunkSection.setBlockState counts every non-empty fluid into tickingFluidCount (recalcBlockCounts only lava): a section a fluid was placed in ticks randomly. ticking.rs keeps that count (Java short semantics, may go negative) |
| rt_wheat | a nextFloat in ItemEntity.tick | FarmBlock.fallOn draws level.random.nextFloat() for every entity landing on farmland, items included (fluid.rs) |
| tnt_redstone, tnt_chain | resting items' motion | Entity.ENTITY_COUNTER is one counter: items took ids from Sim::next_id, mobs and TNT from Server::next_eid, so ItemEntity's `(tickCount + id) % 4` ran out of phase. `Server::alloc_eid` takes the next of both |
| tnt_chain | the third explosion's centre | getSeenPercent's rays from the grid points on the ground: AABB.clip takes only faces the ray enters at t > 0, so a ray leaving the top of a block misses it; mob::clip counted a start on the face as a hit (t = 0), less knockback |
| tnt_chain | item Health | Explosion.explode hurts and pushes item entities (ItemEntity.hurt, Health saved) (boom.rs, fluid.rs) |
| ds_dispense_tnt_fire | nextInt(21) where Rust drew the ItemEntity motion | a container destroyed by an explosion spills through Containers.dropItemStack (onRemove), not Block.popResource (boom.rs); and dropContents calls dropItemStack for every slot, whose three position draws come before the loop that skips an empty stack (entities.rs drop_contents) |

The previous unit's "the explosion destroys (4,-1,3) instead of (4,-1,2)" was the leftover randomTickSpeed on the real side: the rays
draw from Level.random after the random ticks of the same tick.

## Tests

`cargo test dtr_` in tools/sim (serve/dtr_tests.rs, 9): the chest and furnace comparator notice, the fluid section count, the farmland
draw, items in explosions, the shared entity counter, the ray from a block's top, the trace switch, the position draws of empty slots.

## What is left

Nothing in these scenarios. The trace stays as a tool for the other units (rt_sapling, pl_item_use's fire age, the item scenarios).
