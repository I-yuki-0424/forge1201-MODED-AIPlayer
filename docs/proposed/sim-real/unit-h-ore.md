# Unit h-ore: mined iron and copper ore came back, then broke later (TASK-20261208-094, 2026-12-09)

The owner reported this while playing survival on the standing Rust server with a real 1.21.1 client. Iron ore and copper ore, once mined, briefly
reappeared in place. A while later the ore broke and went into the inventory. Coal ore did not do this.

## Cause (tested)

The server's block table (`tools/sim/data/data-1.21.1.json`, built from minecraft-data 1.21.1) gives the wrong tool speeds for 101 blocks.
These are the blocks in `#needs_stone_tool`, `#needs_iron_tool` and `#needs_diamond_tool`: the iron, copper, gold, diamond, lapis, redstone
and emerald ores, their storage blocks, the copper building blocks, obsidian, ancient debris, the crafter, and others. minecraft-data files
them under the material `incorrect_for_wooden_tool`, which is the wooden tools' deniesDrops tag, instead of `mineable/pickaxe`. As a result
their multipliers are 2 for the wooden shovel, pickaxe, axe and hoe, and nothing for any other tool.

Vanilla works differently. In `VanillaBlockTagsProvider`, all 101 blocks are in `#mineable/pickaxe` and in no other mineable tag. This was
checked by script against the source. A pickaxe's `Tool` is `[deniesDrops(incorrect tag), minesAndDrops(#mineable/pickaxe, tier speed)]`
(`Tier.createToolProperties`). `Tool.getMiningSpeed` takes the first rule that has a speed, so every pickaxe mines these blocks at its tier's
speed, and every other tool mines them at 1.

What this did with a stone pickaxe on iron ore:

| Side | Progress per tick | Time to break |
|---|---|---|
| Client | 4 / 3 / 30 | 23 ticks, then it sends STOP |
| Server (`dig.rs destroy_progress`) | 1 / 3 / 30 | at STOP: 0.26, below the 0.7 threshold |

`ServerPlayerGameMode.handleBlockBreakAction` therefore did not break the block at STOP. It started the delayed destroy instead. At the end of
the tick, the sequence acknowledgement made the client drop its prediction and show the ore again. The ore broke in `tick()` at tick 90, and
the drop went into the pack. Coal ore is filed as `mineable/pickaxe` and was correct, which is why coal was not affected.

Hypotheses (b), the ack ordering, and (c), the delayed destroy path, were read against the Java. Both already match vanilla. They only made
the speed difference visible.

## Fix

`tools/sim/src/serve/dig.rs` has a new function, `tool_speed`, a port of `Tool.getMiningSpeed`. For a block whose multiplier set is the
bogus four-wooden-tools set, a pickaxe gets its tier's speed (`Tiers`: wood 2, stone 4, iron 6, diamond 8, netherite 9, gold 12) and any
other tool gets 1. All other blocks keep the table's multiplier.

The fix applies only to serve's digging. The JSON file is unchanged, and so is the old simulator `tools/sim/src/sim.rs`. It is not gated on
`SIM_HUMAN`.

## Tests (FILTER `oreh`)

- `oreh_needs_tool_blocks_take_the_pickaxe_speed` checks break times in ticks:

  | Block | Tool | Ticks |
  |---|---|---|
  | iron ore, copper ore, coal ore | stone pickaxe | 23 each |
  | iron ore | iron pickaxe | 15 |
  | deepslate iron ore | stone pickaxe | 34 |
  | diamond ore | diamond pickaxe | 12 |
  | iron ore | wooden pickaxe | 150 |
  | iron ore | wooden shovel | 300 |
  | iron ore | hand | 300 |
  | crafter | wooden pickaxe | 23 |
  | obsidian | diamond pickaxe | 188 |

  It also checks the harvest flags and that Efficiency adds on top of the tier speed.
- `oreh_client_stop_breaks_ore_at_once` replays the client's packets: START, 22 ticks, then STOP. Iron, copper and coal ore all break at
  STOP, no `block_change` sends the ore back, and the raw ore is in the pack.

## Bots

The Rust bot reads the same minecraft-data material (`rust/aipbot` registry, `aipcore::dig`). With a stone pickaxe it times iron ore at 90 ticks
and sends STOP then. The server breaks the block at STOP both before and after this fix, so for pickaxes of stone tier and above **the bots'
packet streams do not change**.

There is one exception: a wooden shovel, axe or hoe used on one of these blocks. The bot still predicts speed 2, but the server now counts 1.
At STOP the server reaches 0.5, so the block is broken by the delayed destroy at twice the bot's time. That is what a real server does.

## What remains (bot side, not changed here)

- **Slow ore digs:** the bot digs these 101 blocks up to 4x slower than a real client would (90 instead of 23 ticks for iron ore with a stone
  pickaxe). The cause is the minecraft-data material in the bot's registry. This matters for B2's mining time.
- **No pickaxe from the mover:** `rust/aipbot/src/build/mover.rs tool_for` classes tools by `material.contains("pickaxe")`. It finds no tool
  class for `incorrect_for_wooden_tool`, so the mover digs these blocks with whatever is in hand.
- **Fix belongs in the registry:** both bot problems are fixed by correcting the material in the bot's registry load: treat
  `incorrect_for_wooden_tool` as `mineable/pickaxe` for speed and tool class. That change belongs to a bot unit, and it changes bot packet
  streams.
