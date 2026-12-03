# Audit 4: player-facing server logic, Rust `tools/sim/src/serve` vs vanilla 1.21.1

Method: static read of the Rust files and the Mojang-named vanilla sources in `/mnt/data/forgeaip-play/vanilla/1.21.1/src` (lang text from `/mnt/data/forgeaip/mc-assets/1.21.1/lang/en_us.json`). Nothing was run. "match" means I compared the vanilla code line by line. Rust paths are relative to `tools/sim/src/serve/`. Vanilla paths are under `net/minecraft/`.
Statuses: MATCH, DIFFERS, MISSING. Items marked (unverified) rest on code I could not read (data tables, front end).

## 1. Container clicks (AbstractContainerMenu.doClick, ServerGamePacketListenerImpl.handleContainerClick)

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| QUICK_CRAFT header/type/slot-add/finish, single-slot -> PICKUP, even/one/max split, `canItemQuickReplace`, `mayPlace`, creative type 2 | AbstractContainerMenu.doClick:301-354 | containers.rs:220-254 | MATCH (incl. slot.getMaxStackSize clamp, `getQuickCraftPlaceCount`) | none |
| PICKUP (left, right, swap, same-item merge, take-into-carried when `mayPlace` false), drop outside window | doClick:355-410 | containers.rs:259-285 | MATCH. Bundle `overrideStackedOnOther` not modelled (bundle is feature-flagged in 1.21.1, fine) | none |
| QUICK_MOVE loop `while !empty && isSameItem` | doClick:376-386 | containers.rs:261-266 | MATCH | none |
| SWAP with hotbar key / offhand (button 40) | doClick:411-445 | containers.rs:287-308 | MATCH for ordinary slots | none |
| SWAP on a crafting-result slot | ResultSlot.onTake via doClick SWAP branch (`slot.onTake(player, itemStack)`) | containers.rs:214 routes only PICKUP/QUICK_MOVE/THROW to `result_click`; SWAP slot 0 falls to `click_slots` (287-308, branch `(None, Some(h))`) which moves the result without `take_craft()` | DIFFERS | **dupe**: swapping the result into an empty hotbar slot yields the product and keeps every ingredient (`recompute` then rebuilds the result) |
| THROW (Q / ctrl+Q) on the result slot | `slot.safeTake(count = button==0 ? 1 : getItem().getCount())`, `onTake` once (doClick:450-454) | containers.rs:208 always `r.with(1)` and ignores `button` | DIFFERS | ctrl+Q throws 1 item, vanilla throws the whole result stack (4 planks) for one craft |
| THROW elsewhere | same | containers.rs:312-318 | MATCH | none |
| CLONE (creative, empty carried) | doClick:446-450 | containers.rs:309-311 | MATCH | none |
| PICKUP_ALL pass order, full-stack skip on pass 0, direction by button | doClick:455-476 | containers.rs:319-337 | MATCH except the exclusion rule: vanilla excludes only the result slot of InventoryMenu/CraftingMenu (`canTakeItemForPickAll`, InventoryMenu.java:196, CraftingMenu.java:184); AbstractFurnaceMenu does not override it | DIFFERS (small) | double-click in a furnace menu cannot collect from the output slot in Rust, can in vanilla |
| `Slot.getMaxStackSize` | FurnaceFuelSlot.getMaxStackSize (bucket = 1), armour slots 1 | containers.rs:74 handles armour only | DIFFERS (small) | empty buckets stack in a furnace fuel slot |
| `ShulkerBoxSlot.mayPlace` = `canFitInsideContainerItems` (BlockItem: not a ShulkerBoxBlock) | ShulkerBoxSlot.mayPlace | containers.rs:66 | MATCH | none |
| `FurnaceFuelSlot.mayPlace` = menu.isFuel or bucket | FurnaceFuelSlot.java:16 | containers.rs:67 (`fuel_value > 0 || bucket`) | MATCH if Sim::fuel_value matches the fuel map (unverified) | none |
| `Slot.mayPickup` (curse of binding on armour) | Slot/ArmorSlot | containers.rs:72 always true | MISSING | binding armour can be shift-clicked off |
| quickMoveStack: Chest/Shulker/Hopper/Dispenser/Inventory/Crafting | each menu | containers.rs:128-164 | MATCH (index ranges and directions checked against InventoryMenu, CraftingMenu, ChestMenu, HopperMenu, DispenserMenu) | none |
| quickMoveStack Furnace: `canSmelt` is per furnace type (recipeType quick check) | AbstractFurnaceMenu.quickMoveStack | containers.rs:147 uses `Sim::smelt_result` for all three types | DIFFERS | shift-click of non-food into a smoker goes to the input slot (vanilla: falls to the player-inventory branch) |
| `moveItemStackTo` | AbstractContainerMenu.java:560-640 | containers.rs:101-126 | MATCH | none |
| result click QUICK_MOVE craft loop | CraftingMenu.quickMoveStack + doClick loop | containers.rs:200-207 (cap 64 iterations) | MATCH within cap (vanilla loops until the result changes) | none |
| ResultSlot.onTake remainder placement (bucket etc.) | ResultSlot.onTake / CraftingRecipe.getRemainingItems | containers.rs:177-185, craft.rs:46-48 | MATCH for bucket/honey/dragon breath. Special recipes (repair, firework, banner, map, shield, armour dye, book clone, tipped arrow, suspicious stew, shulker dye) absent | MISSING (recipes) | those crafts yield nothing |
| handleContainerClick: window id check, spectator -> sendAllDataToRemote, `stillValid` before the click, valid slot index, stateId compare, setRemoteSlotNoCopy, broadcastFullState / broadcastChanges | ServerGamePacketListenerImpl.java:1618-1649 | containers.rs:441-477 | MATCH except: spectator gets no resync (returns, 443); no `stillValid` check at click time (only per tick, 433) | DIFFERS (small) | none in practice |
| `sendSlotChange` / stateId increments, carried as window -1 slot -1 | AbstractContainerMenu.broadcastChanges / ServerPlayer synchronizer | containers.rs:390-410 | MATCH | none |
| close: `handleContainerClose` always `doCloseContainer()` (no id check); InventoryMenu.removed returns carried and the 2x2 grid | ServerGamePacketListenerImpl.handleContainerClose, InventoryMenu.removed | mod.rs:373 closes only a matching *open* menu; window 0 never closed | DIFFERS | carried stack and 2x2 grid items stay put when the client closes its inventory (vanilla returns them) |
| `inventoryMenu.transferState(containerMenu)` on close | ServerPlayer.doCloseContainer | containers.rs:425-431 does not copy the remote copy | MISSING | after closing a chest, `sync` compares against the stale inventory-menu copy and emits spurious `set_slot` for every pack slot changed inside the chest menu |
| `stillValid` for crafting table (block is the table, within 4.5+4.0) | CraftingMenu.stillValid | containers.rs:435 `if o.cells.is_empty() { return; }`; `open_menu` stores no cell for the table (place.rs:126) | MISSING | crafting menu never closes when the table is broken or the player walks away |
| `stillValid` for block containers | Container.stillValidBlockEntity range 4.0 | containers.rs:433-438 | MATCH (4.5 + 4.0, all halves of a double chest) | none |
| menu titles | `container.barrel` "Barrel", `container.dropper` "Dropper" | containers.rs:22-24: barrel and trapped chest = "Chest", dropper = "Dispenser" | DIFFERS | window title text wrong for barrel and dropper |
| open: container counter `% 100 + 1`, open_window then window_items (+ furnace data) | ServerPlayer.openMenu / initMenu | containers.rs:412-422 | MATCH | none |
| creative slot packet (`handleSetCreativeModeSlot`) | ServerGamePacketListenerImpl | mod.rs:375-379 | DIFFERS: no drop for slot < 0, no `count <= 99` check, no immediate `broadcastChanges`, grid result not recomputed | small |
| recipe-book place packet, `container_button_click` (enchanting, stonecutter, loom), `rename_item`, `select_trade`, `set_beacon`, `edit_book`, `update_sign` | handlePlaceRecipe etc. | MISSING | MISSING | anvil, enchanting table, brewing, grindstone, stonecutter, loom, smithing, cartography, beacon, lectern, trading, sign text are all impossible |

## 2. Digging (ServerPlayerGameMode, handlePlayerAction)

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| destroy progress `speed / hardness / (30 or 100)`, Efficiency `level^2+1` only if speed > 1, water /5, air /5 | Block.getDestroyProgress, Player.getDestroySpeed | dig.rs:13-19, 135-143 | MATCH. Differs: haste / mining fatigue (no effect system), conduit, waterlogged blocks at the eye (only `name == "water"`, dig.rs:18) | MISSING (effects) | digging with haste is too slow |
| progress arithmetic | `float` (f32): `f*(j+1)`, `f >= 1.0F`, `g >= 0.7F` | f64, `>= 0.7` (dig.rs:43) and `>= 1.0` (dig.rs:73) | DIFFERS (risk) | a block whose progress hits exactly 1.0 or 0.7 on a tick boundary may break one tick early or late; 0.7F is 0.699999988 |
| START: `canInteractWithBlock(pos, 1.0)` too far -> **no packet** | handleBlockBreakAction:100-103 | dig.rs:27 sends `block_change` | DIFFERS | extra packet |
| START: y >= maxBuildHeight -> block update; `mayInteract` (spawn protection) -> block update | same:104-112 | MISSING | MISSING | no height or spawn-protection refusal |
| START air block: sets destroy state, sends update of previous destroyPos | :130-146 | dig.rs:31 ignores air, sends no update | DIFFERS (small) | |
| START with another dig running: update for old destroyPos whenever `isDestroyingBlock` | :140 | dig.rs:34 only when `old != c` | DIFFERS (small) | |
| START: `blockState.attack` (note block, dragon egg), `EnchantmentHelper.onHitBlock` | :128-131 | MISSING | MISSING | note blocks do not play on punch, dragon egg does not teleport |
| STOP: matches `destroyPos` even when `isDestroyingBlock` is false; not destroyed -> **no packet** | :148-168 | dig.rs:37-48 requires `dig` set, and sends `block_change` whenever `!done` (48) | DIFFERS | extra packet; STOP after ABORT cannot destroy in Rust |
| delayed destroy tick | ServerPlayerGameMode.tick:84-94 | dig.rs:61-69 | MATCH | none |
| ABORT clears; block-destruction animation (`destroyBlockProgress`) to other players | :170-181 | dig.rs:60 clears; no animation packets | MISSING (packets) | other bots never see break progress |
| `destroyBlock`: `canAttackBlock` (sword, **mace, trident**, debug stick) in creative | Item/SwordItem/MaceItem/TridentItem.canAttackBlock | dig.rs:89 sword only | DIFFERS | creative mace/trident break blocks in Rust |
| destroy: `playerWillDestroy`, tall plants/doors both halves, bed halves, piston heads | Block.playerWillDestroy | via `Sim.break_block_pub` (sim.rs, outside this audit) | (unverified) | |
| tool damage: `Item.mineBlock` = Tool.damagePerBlock only if `getDestroySpeed != 0`; sword/mace/trident = 2, shears = 1 always (not fire), other tools 1 | Item.java:195-206, ShearsItem:41 | dig.rs:109: sword always 2 even on hardness-0 blocks; mace/trident 1 | DIFFERS | sword on grass, flowers, torches wastes 2 durability each; mace/trident wear half |
| `Block.playerDestroy` (0.005 exhaustion, drops) only when removed **and** correct tool | ServerPlayerGameMode.destroyBlock:249-251 | dig.rs:108 exhausts always | DIFFERS (small) | hand-mining stone costs 0.005 exhaustion in Rust, 0 in vanilla |
| drops, Fortune/Silk Touch/loot tables | LootTable | `Sim::break_block_pub` + scratch pack (dig.rs:92-107) | (unverified) one-item-per-block heuristic (`mine_loot` commands.rs:419 uses `drops.first()`) | gravel flint, leaves saplings/apples, ores' multi-drops, fortune likely absent |
| drop item / drop stack / swap hands (status 3/4/6), release use (5) | handlePlayerAction:1033-1055 | dig.rs:54-64 | DIFFERS: no spectator guard on drop and swap; status 6 swaps without checking `inv[45]` rules (fine) | small |
| interaction range: 4.5, **creative 5.0** (`creative_mode_block_range` +0.5) | ServerPlayer.updatePlayerAttributes | players.rs:50-53 constant 4.5 | DIFFERS | creative reach is 0.5 short; clicks at 5.5-6.0 refused |
| adventure mode (`blockActionRestricted`, `mayBuild`) | Player.mayUseItemAt | MISSING (only creative / spectator known) | MISSING | adventure players can break and place |

## 3. Item use, placement (handleUseItemOn, BlockItem.place, getStateForPlacement)

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| out of reach: **no packets at all**; in reach: the two `block_change` always | handleUseItemOn:1092-1119 | place.rs:17-19 sends both updates even out of reach | DIFFERS | extra packets |
| hit-offset sanity (`|hit - centre| < 1.0000001`), `y >= maxBuildHeight` -> `build.tooHigh` overlay, `mayInteract` | :1094-1116 | MISSING | MISSING | no too-high message; spawn protection absent |
| `awaitingPositionFromClient` blocks use-on (not use) | :1100 | place.rs:17 blocks use-on (correct); use_item (place.rs:70) also blocks on `tp_wait` and on `dead` | DIFFERS (small) | |
| secondary use: sneaking with an item in either hand skips the block's own use | ServerPlayerGameMode.useItemOn | place.rs:27-28 | MATCH | none |
| `useWithoutItem` set: chest/barrel/shulker/hopper/dispenser/dropper/furnaces/crafting table/repeater/comparator/lever/buttons/daylight sensor/note block/doors/trapdoors/gates/beds | each Block | place.rs:102-154 | MATCH for those; chest blocked check and shulker lid check present. MISSING: ender chest, anvil, enchanting table, brewing stand, grindstone, stonecutter, loom, cartography, smithing, beacon, lectern, jukebox, bell, cauldron, composter, respawn anchor, sign edit, flower pot, campfire cook, cake, candle | MISSING | those blocks do nothing |
| bed use: range from bottom-centre of either half (<=3, <=2 vertical), obstructed check, spawn set before the day check, `set_spawn` message only if changed | ServerPlayer.startSleepInBed / bedInRange | place.rs:158-173 | MATCH (day window 12542..23460 matches clear-weather `isDay`; thunder not modelled). Sleeping, `OCCUPIED`, monsters nearby (`not_safe`) absent | DIFFERS (small) | cannot sleep through the night |
| BlockItem.canPlace: `state.canSurvive` for every block | BlockItem.canPlace | place.rs:311-336 checks only diode, wire, torch, ladder, sign | MISSING | rails, buttons, levers, pressure plates, carpets, plants on dirt, doors (sturdy below), cactus, sugar cane, kelp, vines, scaffolding, lanterns, saplings place anywhere |
| `Level.isUnobstructed` against entities with `blocksBuilding` | BlockItem.canPlace | place.rs:236-240 players only (standing 1.8, sneaking 1.5, no crawl / swim pose) | DIFFERS (mobs, boats, minecarts, armour stands, item frames not modelled) | |
| replaceable target: `BlockState.canBeReplaced(ctx)` incl. same-item stacking (snow layers, candles, sea pickles, turtle eggs, slabs) | BlockPlaceContext.canPlace | place.rs:197-209 slabs only | DIFFERS | cannot stack snow, candles, pickles, eggs |
| stairs: facing, half, **shape**, waterlogged | StairBlock.getStateForPlacement | place.rs:306: no `shape` | DIFFERS | corner stairs wrong |
| doors: facing, **hinge**, **powered/open from neighbour signal** | DoorBlock.getStateForPlacement | place.rs:320 facing only | DIFFERS | hinge side and powered doors wrong |
| trapdoor: `replacingClickedOnBlock` choice, **powered/open** | TrapDoorBlock.getStateForPlacement | place.rs:308 uses `horiz(clicked)` only | DIFFERS | placement into a replaceable cell and powered placement wrong |
| fence gate `in_wall`, `powered/open` | FenceGateBlock.getStateForPlacement | place.rs:318 facing only | DIFFERS | |
| chest pairing: sneaking on a non-horizontal face must stay single | ChestBlock.getStateForPlacement | place.rs:258-264 pairs also when sneaking on up/down | DIFFERS (small) | |
| waterlogging only for a water **source** | StairBlock etc.: `fluidState.getType() == Fluids.WATER` | place.rs:217 `tn == "water"` includes flowing water | DIFFERS | stairs/slabs placed into flowing water become waterlogged |
| hopper, observer, dispenser/dropper/piston/barrel, shulker, pillars, torches, signs | each getStateForPlacement | place.rs:289-339 | MATCH (observer's `getOpposite().getOpposite()` = look is replicated) | none |
| buttons, levers, pressure plates, rails (shape), end rod, lantern, bell, campfire, glazed terracotta, lightning rod, amethyst buds, vines, sea pickle, item frames, banners (wall), heads (wall), tripwire hook, redstone components other than diode/wire | getStateForPlacement | place.rs:337 default state for anything not listed | MISSING | wrong `face`/`facing`/`shape`/`attached` |
| item uses not tied to a block: flint and steel only; bucket via `use`; eating | Item.useOn / use | place.rs:40-62, 68-85, food.rs:69-75 | MISSING: hoe tilling, axe stripping, shovel path/extinguish, bone meal, ender eye, spawn eggs, boats, minecarts, armour stands, item frames, paintings, lead, water bottle, sign dye, glass bottle, dispensers' items, projectiles (snowball, egg, pearl, bow, crossbow, trident), fishing rod | |
| attack / interact entity, swing, `pick_item`, `client_command` stats | handleInteract | MISSING (no op) | MISSING | no combat, no villagers, no entity clicks |

## 4. Food, health, damage, death, respawn

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| FoodData.tick (exhaustion > 4, saturation first, Peaceful keeps food, regen 10/80 ticks, starvation 10 / 1 / 0 health by Easy / Normal / Hard) | FoodData.tick | food.rs:45-67 | MATCH | none |
| `addExhaustion` cap 40, creative/spectator exempt | FoodData.addExhaustion, Player.causeFoodExhaustion | food.rs:21-25 | MATCH | none |
| movement exhaustion (swim 0.01/m 3D when swimming or eye in water, 2D in water, sprint 0.1/m on ground, rounded to cm), jump 0.05 / 0.2 | Player.checkMovementStatistics, jumpFromGround | food.rs:29-41 | MATCH (swimming pose approximated by eye in water) | none |
| damage exhaustion (`DamageType.exhaustion`, 0.1 for most) | Player.actuallyHurt | mod.rs:268-273 `hurt` has none | MISSING | irrelevant for fall/starve/void (exhaustion 0.0), relevant once mobs/fire exist |
| Peaceful regeneration: heal 1 every 20 ticks, **saturation +1 every 20 ticks to 20**, food +1 every 10 ticks, on `tickCount` | Player.aiStep:513-525 | mod.rs:162-167 uses server `now`; no saturation gain | DIFFERS | saturation stays low on Peaceful; phase is the server tick, not the player's `tickCount` since join |
| eating: duration 32 (kelp 16, honey 40), `canEat` (food < 20 or always-edible or invulnerable abilities), `FoodData.eat`, converts-to item, cancel on hotbar change | Item.use, LivingEntity.updatingUsingItem, FoodData.eat | food.rs:14-17, 69-94 | MATCH. Food effects (golden apple, rotten flesh, suspicious stew, chorus fruit, honey cure), `canAlwaysEat` for spectator, milk, potions | MISSING (effects) | golden apple gives food only |
| tick order within a tick: level tick (`ServerPlayer.tick`: gameMode.tick, **broadcastChanges**), then connection tick (**ack**, then `doTick`: eat, FoodData.tick, **update_health**) | ServerGamePacketListenerImpl.tick:251-262, ServerPlayer.tick:491, doTick:565 | mod.rs:158-175 sends update_health and applies eat/regen **before** `sync` + `acks` (mod.rs:398) | DIFFERS | packet order: update_health precedes set_slot and ack; a food item's consumption `set_slot` arrives one tick early; 1-tick timing of eat vs inventory change differs |
| `update_health` condition (health, food, or saturation==0 changed) | ServerPlayer.doTick:565-572 | mod.rs:178-185 compares saturation value, not `saturation == 0` flag | DIFFERS | extra `update_health` packets on every saturation change |
| fall distance, `Entity.checkFallDamage`, reset in water/climbable/cobweb, damage `ceil((f - 3) * mult)` | Entity.checkFallDamage, LivingEntity.calculateFallDamage | mod.rs:230-265 | MATCH core. Block under feet = column under centre at y-0.2; vanilla uses `mainSupportingBlockPos` (block that supports) | DIFFERS (edge) | standing on an edge of hay/slime/bed uses the wrong block |
| bed landing | BedBlock.fallOn: `super.fallOn(f * 0.5)` i.e. `ceil(f*0.5 - 3)` | mod.rs:259 mult 0.5 -> `ceil((f - 3) * 0.5)` | DIFFERS | fall of 10 onto a bed: vanilla 2, Rust 4 |
| pointed dripstone | PointedDripstoneBlock.fallOn: only tip pointing up: `causeFallDamage(f + 2.0, 2.0)` | mod.rs:259 `(f - 3) * 2` for any dripstone block | DIFFERS | wrong amount and wrong blocks |
| farmland landing turns to dirt with p = f - 0.5; turtle egg breaks | FarmBlock.fallOn, TurtleEggBlock.fallOn | MISSING | MISSING | farmland not trampled |
| hay/honey 0.2, slime 0 unless sneaking, powder snow none | HayBlock, HoneyBlock, SlimeBlock, PowderSnowBlock | mod.rs:259 | MATCH | none |
| void damage: `checkBelowWorld` **every tick** for every game mode that is not bypass-immune (creative also dies) | Entity.checkBelowWorld, LivingEntity.onBelowWorld | mod.rs:243 returns early for creative/spectator; 265 only on a move packet | DIFFERS | creative bots in the void survive, and a still bot below the world takes no damage |
| `LivingEntity.hurt` cooldown (`invulnerableTime` 20, only the excess over `lastHurt` within 10 ticks), `spawnInvulnerableTime` 60 after join, armour/enchant/absorption/resistance, difficulty scaling | LivingEntity.hurt:1074-1127, ServerPlayer.hurt:761, Player.hurt | mod.rs:268-273 subtracts the amount | MISSING | repeated hits stack; no 3 s spawn protection; fall + starve in one window both apply |
| health as float (f32) | LivingEntity.health | players.rs `hp: f64` | DIFFERS (rounding) | `heal(sat/6)` chains drift from vanilla f32 values; `update_health` floats differ at ~1e-7 |
| death: `combat_kill`, death message, `entity_status 3`, dropAllDeathLoot, deathCount, keepInventory | ServerPlayer.die:658-715 | mod.rs:276-292 (update_health 0, drop pack, deathCount, entity destroyed for others at once, tracking.rs:45) | DIFFERS: no `combat_kill` packet, no death animation, no xp drop, `doImmediateRespawn` ignored (rule stored, mod.rs:109, never read) | |
| respawn: `findRespawnPositionAndUseSpawnBlock` (bed stand-up search, anchor, forced point y+0.1) | ServerPlayer:805-832, BedBlock.findStandUpPosition:231-285 | mod.rs:322-331 `stand_up`: fixed 8-neighbour order around both halves, y+0.5625 on top | DIFFERS | respawn cell beside a bed is not vanilla's (vanilla: 10 offsets starting clockwise of the bed's facing, `DismountHelper`, two passes, then on the bed) |
| forced respawn point (spawnpoint command) position | `new Vec3(x+0.5, y+0.1, z+0.5)` when both cells `isPossibleToRespawnInThis` | mod.rs:301 `fits`, position y+0.0 | DIFFERS (0.1) | |
| missing bed: `game_state_change` reason 0 (NO_RESPAWN_BLOCK_AVAILABLE) | PlayerList.respawn:455-457 | mod.rs:303 `system_chat` with the translation key | DIFFERS | mineflayer sees a chat line instead of the game event |
| respawn packet order and content: [event 0], respawn, teleport, default spawn, difficulty, experience, effects, window items | PlayerList.respawn:459-475 | mod.rs:307-315: respawn, position, update_health, window_items, spawn_position | DIFFERS | order; difficulty, experience, effects missing |
| spawn radius: `ServerPlayer.adjustSpawnLocation` random in `spawnRadius` (default 10) on join and no-bed respawn | ServerPlayer.adjustSpawnLocation | mod.rs:209-214 exact spawn (documented as deliberate) | DIFFERS (by design) | join/respawn points never spread |
| join packet order | PlayerList.placeNewPlayer | mod.rs:187-207 (spawn_position first, then difficulty, held slot, tab, window items, position) | DIFFERS (order; abilities, recipes, world border, weather, experience, effects absent here, front end may add them) | |

## 5. Movement and per-tick server work (ServerGamePacketListenerImpl.handleMovePlayer, ServerPlayer.tick)

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| speed check (`moved too quickly`, 100 or 300 elytra) and collision re-simulation (`moved wrongly`, 0.0625 error) -> teleport back | handleMovePlayer | mod.rs:230-235 takes the client position (documented, players.rs:1) | MISSING | a bot that walks into blocks or exceeds speed is never rubber-banded; the sim accepts what vanilla would refuse. **Largest fidelity hole for movement tests** |
| `clientIsFloating` kick after 80 airborne ticks, teleport resend after 20 ticks without confirm | ServerGamePacketListenerImpl.tick:265-274, handleMovePlayer | MISSING | MISSING | no kick for hovering; unconfirmed teleports are never resent |
| after a `tp`: `setOnGround(true)`, fall reset | TeleportCommand | mod.rs:221-228 resets fall only | DIFFERS (small) | |
| sneak, sprint, stop-sleeping, **start fall flying** (command 8) | handlePlayerCommand:1415-1463 | mod.rs:364 handles 0,1,3,4 | MISSING (elytra) | |
| selected slot change stops eating | handleSetCarriedItem | mod.rs:362 | MATCH | |
| `ServerPlayer.tick`: invulnerableTime--, spawnInvulnerableTime--, stillValid close, advancements | ServerPlayer.tick | mod.rs:145-176 (no timers) | MISSING (timers) | see hurt row |
| tickCount (per player) | `Player.tickCount` | uses server `now` for regen phases (mod.rs:164-165) and dig timing (`gameTicks`) | DIFFERS | phase offset after join |

## 6. Entity tracking, chunk tracking (ChunkMap.TrackedEntity, ServerEntity)

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| pairing range `min(effective range, viewDistance*16)` horizontally **and** `isChunkTracked` | ChunkMap.TrackedEntity.updatePlayer:1264-1273 | tracking.rs:15-65 circle of `SIM_VIEW*16` (default 4 chunks = 64 blocks), no chunk-watch test; real worlds use view-distance 10 (docker/tw/compose.yaml:31) = 160 blocks | DIFFERS | players seen at 64 instead of 160 blocks unless SIM_VIEW is set |
| per-player loaded chunk set, spiral order, batch start/finish, unload | ChunkMap / ChunkTrackingView | MISSING in this module (`chunk` op is a raw read, mod.rs:337-342) | MISSING (front end, unverified) | |
| position packets every `updateInterval` 2 ticks; threshold `delta lengthSqr >= 7.6293945E-6`; **every 60 ticks a position packet even without movement**; absolute `entity_teleport` when the move overflows a short, `teleportDelay > 400`, or **`onGround` changed** | ServerEntity.sendChanges:117-166 | tracking.rs:77-92: sends when any encoded delta != 0 (>= 1/4096 block), never on ground change, never at 60/400 | DIFFERS | different packet set and more small moves; landing and jumping produce `entity_teleport` in vanilla only |
| head rotation inside the 2-tick block | ServerEntity.sendChanges:204-208 | tracking.rs:74-76 every tick | DIFFERS | head packets twice as frequent |
| pairing data: add entity, entity data (non-default), attributes, equipment, motion | ServerEntity.sendPairingData:238-278 | tracking.rs:16-23 spawn, head, sneak flag | MISSING: attributes, equipment (held item and armour never shown), skin-layer metadata | other bots see an empty-handed player |
| equipment changes (`detectEquipmentUpdates`), swing animation, hurt animation / damage event, sneak pose entity data | LivingEntity | only sneak flag (tracking.rs:50-53) | MISSING | |
| dead player stays tracked until respawn, with `entity_status 3` | ServerPlayer.die | tracking.rs:45-48 destroys at once (documented) | DIFFERS | |
| tab list: `player_info` add on join, remove on leave, latency every 600 ticks | PlayerList | tracking.rs:28-43 | MATCH (latency/gamemode updates absent) | |

## 7. RCON commands (vs brigadier, text from lang/en_us.json)

| command | vanilla text / behaviour | Rust (commands.rs) | status | consequence |
|---|---|---|---|---|
| unknown / bad syntax | "Unknown or incomplete command, see below for error" **plus a second line with the input and `<--[HERE]`** | :50 first line only | DIFFERS | harness that matches the context line fails |
| give | "Gave %s %s to %s" / "... to %s players" ✓ (:165-177). Rest that does not fit: `player.drop(stack, false)` from the eye with throw velocity, target = player, no pickup delay | give_rest = item at the player's feet with zero motion (entities.rs:39-43) | DIFFERS (small) | |
| clear | per player "Removed %s item(s) from player %s" / "Found %s matching item(s) on player %s" ✓; **many targets: one aggregated line** "... from %s players" / "No items were found on %s players" | :178-195 one line per player | DIFFERS (multi target) | |
| difficulty, gamerule texts | ✓ | :90-105 | MATCH. Unknown rules are errors in Rust: only 16 rules are known (mod.rs:107-109); vanilla has ~60 (`doInsomnia`, `doTraderSpawning`, `doPatrolSpawning`, `playersSleepingPercentage`, `showDeathMessages`, `drowningDamage`, `fireDamage`, `disableRaids`, `doEntityDrops`, `doMobLoot`, `maxEntityCramming`, `reducedDebugInfo` ...); values are not validated (`maybe` accepted) | DIFFERS | harness `gamerule doInsomnia false` fails |
| time | `set` prints `(int)(dayTime % 24000)`; units `d`, `s`, `t` | :106-114 prints the raw number, ignores `d`/`s` | DIFFERS | `time set 1d` sets 0 |
| tick rate | "Set the target tick rate to %s per second" (value as float "20.0") | :120 "Set the target tick rate to 20" and no effect | DIFFERS | |
| tick freeze/unfreeze/query | "The game is frozen" / "The game is running normally" | :117-119 | MATCH | |
| weather | texts ✓ (:115); no weather state at all | DIFFERS (functionality) | rain/thunder never happen |
| gamemode | "Set %s's game mode to %s Mode" ✓; abilities flags 13/7 ✓; `Set own game mode to ...` for self | :133-148 | MATCH | |
| effect give / clear | "Applied effect %s to %s" with the **effect display name** ("Speed"), no-op | :149-153 echoes the raw argument, applies nothing | DIFFERS / MISSING | no status effects exist (haste, regen, saturation, slow falling, fire resistance ...) |
| tag | list without tags: "%s has no tags"; add existing: failure "Target already has that tag" | :154-163 "has 0 tags:" and always adds | DIFFERS (small) | |
| kill | one entity: "Killed %s" (name); `type=item` one item entity -> its name | :221-231 "Killed N entities" even for 1 | DIFFERS (small) | |
| tp / teleport | "Teleported %s to %f, %f, %f" ✓ for one target; many: "Teleported %s entities to ..."; bounds check "Invalid position for teleport" | :309-335 first name only; no bounds | DIFFERS (small) | |
| setworldspawn | sends `spawn_position` to every player | :218 sets the field, sends nothing | DIFFERS | clients keep the old compass target |
| spawnpoint | ✓ text and `forced=true` | :199-207 | MATCH | |
| spreadplayers | "... with an average distance of %s blocks apart" (random spread within range, safe y) | :233-242 "block(s)", all players at the centre | DIFFERS | |
| forceload | "Marked chunk %s in %s to be force loaded" (single) / "Marked %s chunks in %s from %s to %s to be force loaded" | :123-132 "Marked N chunk(s) in minecraft:overworld to be force loaded"; query/list texts differ | DIFFERS | |
| locate | "Could not find a structure of type \"%s\" nearby" / biome variant | :243 'within reasonable distance' for both | DIFFERS | and always fails: no structures |
| summon | spawns entities | :244 always "Unable to summon entity" | MISSING | no mobs from commands |
| xp / experience, title, playsound, particle, attribute, bossbar, advancement, recipe, stopsound | each prints a message ("Gave 1 experience levels to X", ...) | :89 empty string and no effect (not "Unknown command") | DIFFERS | xp is never given; scripts that read output get "" |
| execute | `as @a` / `at @a` run once per target; "Test passed, count: %s" ✓ | :256-298 takes the first target only | DIFFERS (multi player) | |
| RCON source position | `Vec3.atLowerCornerOf(sharedSpawnPos)` (corner, not centre) | :56 `world_spawn()` (x+0.5, z+0.5) | DIFFERS | `~` offsets 0.5 off in x/z |
| data get entity `Inventory` and `Inventory[n]` order | Inventory.save: hotbar 0-8, main 9-35, armour 100 (feet) .. 103 (head), offhand -106 | commands.rs:467 iterates menu order: armour head..feet (103..100) first, then main 9-35, then hotbar, then offhand | DIFFERS | `Inventory[0]` is the helmet or main slot, not hotbar slot 0; equality checks on the list fail |
| data get entity other paths (Pos, Rotation, Health, foodLevel, SelectedItem, Spawn*) | ✓ formats | :468-481 | MATCH (`XpLevel`, `DeathTime` constants) | |
| setblock / fill / clone texts and limits | ✓ | world.rs:30-70 | MATCH texts; DIFFERS: `Clearable.tryClear` runs even when the new state equals the old (world.rs:30 `put` returns early), `clone` accepts overlap, `fill destroy` drops nothing | small |

## 8. Items and crafting data model

| behaviour | vanilla | Rust | status | consequence |
|---|---|---|---|---|
| components compared by `isSameItemSameComponents` | all data components | items.rs:9,17 models enchantments, unbreakable, damage, container, custom name only | DIFFERS | stack merging/equality wrong for banners (16), fireworks, custom_data, dyed armour, potions in dispensers; enchanted books, potions, trims, lore, map ids, repair cost, attribute modifiers lost |
| recipe match (shaped with mirror, shapeless multiset, first recipe wins) | RecipeManager.getRecipeFor | craft.rs:13-35 first match in table order | MATCH structurally; order of overlapping recipes unverified | |
| special recipes (repair, dye, firework, banner, map, shield, book) | CraftingRecipe specials | MISSING | MISSING | |
| furnace tick | AbstractFurnaceBlockEntity.serverTick | craft.rs:70-117 | MATCH (burn/cook/decay, blast and smoker half fuel and cook time) | |
| blasting recipe set | all ores, raw metals, armour/tools -> nuggets | craft.rs:60 `r.ends_with("_ingot")` only | DIFFERS | blast furnace refuses coal/diamond/emerald/lapis/redstone/quartz ores and nugget recipes; smoker refuses dried kelp (`cooked_`/`baked_potato` only, craft.rs:61) |
| `max()` stack size | Item max stack | items.rs:19 damage > 0 -> 1 | MATCH | |

## Prioritised fix list (sizes: S <= 1 h, M <= 1 day, L > 1 day)

1. **Result-slot SWAP dupe** (containers.rs:214, 287): route SWAP slot 0 through the result path, call `take_craft` once. S. Also result THROW with button 1 must throw the whole result (containers.rs:208). S.
2. **Crafting menu never closes** (containers.rs:435): store the table cell in `Open`, `stillValid` = block is `crafting_table` and `can_reach(c, 4.0)`. S.
3. **Fall damage table** (mod.rs:259): bed = `ceil(f*0.5 - 3)`, pointed dripstone only tip-up with `f + 2`, supporting block instead of the centre column, farmland trample (`rand < f - 0.5`). S, farmland M.
4. **Tool wear and creative canAttackBlock** (dig.rs:89, 109): sword damage only if hardness != 0, mace/trident 2, creative cannot break with mace/trident; `playerDestroy` exhaustion only when the tool harvests. S.
5. **Creative block range 5.0** (players.rs:50-53). S.
6. **Packet parity of refusals**: no `block_change` for out-of-reach dig and use-on, none on a not-yet-finished STOP, `y >= 320` refusal and `build.tooHigh` overlay (dig.rs:27, 48; place.rs:17-19). S.
7. **`data get entity Inventory` order** (commands.rs:467): hotbar, main, armour feet..head, offhand. S.
8. **Close of window 0 / stale close** (mod.rs:373): `doCloseContainer` always; InventoryMenu.removed returns carried and the 2x2 grid; `transferState` on close so no spurious `set_slot`. S-M.
9. **Tick packet order and timing** (mod.rs:158-175, 398): run eat/food/peaceful after `sync` + `acks`; `update_health` condition on `saturation == 0` flag; per-player `tickCount` for regen phases; Peaceful saturation +1/20 ticks. S-M.
10. **Respawn parity** (mod.rs:296-331): `BedBlock.findStandUpPosition` offsets and `DismountHelper` safety, forced point y+0.1, `game_state_change` 0 instead of chat, vanilla packet order, honour `doImmediateRespawn`, `combat_kill` packet. M.
11. **Damage model** (mod.rs:268): `invulnerableTime`/`lastHurt`, `spawnInvulnerableTime` 60, per-tick `checkBelowWorld` including creative, f32 health. M. Armour, enchantment protection, absorption, resistance need an effect/attribute system. L.
12. **Movement validation** (mod.rs:230): speed check, collision re-simulation with the player box (the sim already has physics.rs), `moved wrongly` teleport, teleport resend after 20 ticks, floating kick. L (largest fidelity gain for movement tests).
13. **ServerEntity parity** (tracking.rs:55-96): 60-tick position, `onGround` and 400-tick teleports, 7.6e-6 threshold, head rotation inside the 2-tick block, equipment/attributes in pairing data, view distance 10 default and chunk-tracked requirement. M.
14. **Command texts**: brigadier context line, `tick rate`, `time` units and value, `forceload`, `locate`, `tag`, `kill`, `spreadplayers`, aggregated `clear` for many targets, `execute as/at @a` per target, RCON position as lower corner, `setworldspawn` packet, full gamerule list with value validation, `effect` names. S each, M together.
15. **Placement states and survival rules** (place.rs:289-339): generic `canSurvive`, stairs `shape`, door hinge/powered, trapdoor/gate powered, `in_wall`, buttons/levers/rails/pressure plates/lanterns/end rods, same-item stacking (snow, candles, sea pickle, turtle egg), flowing-water waterlogging, entity obstruction beyond players. L.
16. **Missing menus and packets**: anvil, enchanting, grindstone, stonecutter, loom, smithing, cartography, beacon, brewing, ender chest, lectern, jukebox; attack/interact entity, sign update, `container_button_click`, rename item, trade select. L each.
17. **Status effects and food effects**: new subsystem (mob effects, haste/fatigue, regeneration, saturation, slow falling, golden apples, rotten flesh, milk). L.
18. **Component model**: potion contents, stored enchantments, banner patterns, dyed colour, firework data, custom data, trim, lore. M.
19. **Blasting/smoking recipe sets and per-type `canSmelt` in quickMove** (craft.rs:56-64, containers.rs:147). M (needs the recipe table).
20. **Menu titles** barrel/dropper, furnace PICKUP_ALL output, fuel-slot bucket limit, curse of binding. S.
21. **f32 arithmetic in dig progress** (dig.rs:13-19, 43, 73): compute in f32 and compare with `0.7_f32`. S; add a boundary test.
