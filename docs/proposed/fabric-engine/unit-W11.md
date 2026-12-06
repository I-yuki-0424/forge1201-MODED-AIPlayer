# Unit W11: entities, view, light and unload timing of the chunks beyond the window (TASK-20261203-089)

Unit W10 let the level follow its players beyond its initial window; W11 closes the four gaps its "what is left" listed: entities now load
and unload with their chunk, a generating level's view loads over the window's edge, light crosses the border of a chunk that comes in
late, and chunks leave on vanilla's timing with each dimension holding its own follow state. Code: `tools/sim/src/serve/wgen_w11.rs` (new),
hooks in `wgen_w10.rs`, `light.rs` (`pull_from_neighbours`), one line each in `mob/mod.rs` (tick_mobs) and `dims.rs` (swap_slot).

## What now matches vanilla

- **Entities unload with their chunk** (PersistentEntitySectionManager.processChunkUnload -> storeChunkSections -> EntityStorage.storeEntities).
  A chunk that leaves takes its entities with it: mobs and vehicles with their passengers, arrows, primed TNT, falling blocks, leash knots,
  snowballs, fireballs, experience orbs, end crystals and item entities. Saving on: the level's save before the unload writes them to
  `entities/r.x.z.mca`, and they leave memory. Saving off: their saved tags are parked with the chunk. Removal is
  Entity.setRemoved(UNLOADED_TO_CHUNK): the clients are told the entity is gone, nothing drops, nobody dies, a boat keeps its lead in its
  tag. When the chunk comes back from a region file, its entities are read from the entity storage that holds the chunk (the save folder
  first, items included: `w11_load_items`). A parked chunk gets its parked tags back through EntityType.loadEntitiesRecursive. Either way
  the state is the same as before the unload (tests: kind, UUID, position, rotation, health, persistence; item id, count, position, age,
  pickup delay). Persistence plays no part in this: a despawning zombie is stored and comes back non-persistent, and only checkDespawn
  removes mobs. **A chunk holding entities no longer stays loaded.**
- **HIDDEN sections**: an entity whose chunk is not loaded is not ticked and not asked to despawn. ServerLevel.tick's entityTickList holds
  only the entities of TICKING sections; here this is `w11_skip`, hooked at the top of tick_mobs, and it applies only while the level
  follows its players, so the fixed window keeps its old loop. At the next unload pass such entities are stored, as vanilla's autoSave
  stores a HIDDEN chunk's sections, merged with that chunk's stored list (save.rs keeps the stored list and appends them). They leave
  memory and are noted in `Follow.stored`, so they come in with the chunk whichever way it arrives: read from a region file, or generated
  (`w11_stored_tick`, PersistentEntitySectionManager.requestChunkLoad). Saving off: those in a parked chunk join its parked tags.
- **The view over the window's edge** (`w11_view`). A level whose window the generator had to make, wholly or in part (generation on, and
  a window chunk missing from the region files or already generated), loads or generates every chunk of its players' views, also while
  they stand inside the window, as vanilla's player tickets do. A level opened on a window its region files hold entirely is the fixed
  set its opener chose, and grows only once a player leaves it (W10). The rule is decided once, at the level's first tick. Why the CI
  worlds and the save test stay byte-identical: host/sim.rs and e3_bench open the cached CI world with its pregenerated radius (meta.json
  r = 16), and save_tests' reopened world has the 3 x 3 window the first server saved. Both windows are held entirely by their region files,
  so view loading does not apply to them. The rule follows from how the world was opened, not from a test's name.
- **Light across a late chunk's border** (`light::pull_from_neighbours`). In vanilla a chunk is lit after its neighbours' sections exist
  (ChunkStatus.LIGHT after INITIALIZE_LIGHT around it), so light crosses each border both ways. Here a chunk lit without saved light
  sends its own light into its loaded neighbours (propagate_sources, as before), then pulls theirs: each face cell of a lit neighbour with
  a stored level above 1 propagates once toward the chunk (QueueEntry.increaseOnlyOneDirection). On unload, vanilla's light engine drops
  the chunk's sections without decreasing the neighbours, and so does remove_chunk.
- **Unload timing** (`keep_ticks`, default 1, was a fixed 100; SIM_UNLOAD_TICKS still overrides). DistanceManager.PlayerTicketTracker
  releases the player ticket the tick after the chunk left the view. ChunkMap.processUnloads then drops the chunk in that tick's
  ServerChunkCache.tick. No ticket type delays this: PORTAL (300) and POST_TELEPORT (5) belong to portals and teleports, not to walking.
  The pass now runs in any tick a chunk is due, and at least every 20 ticks for the hidden entities. Chunks held with saving off are
  rechecked every 20 ticks only.
- **Each dimension follows with its own state**: `Server.w10` swaps with the level (dims.rs swap_slot). Before, all levels shared the active
  level's seen / absent / parked maps. A parked dimension now loads and unloads its own chunks and saves them under the server's save
  settings (vanilla's save-off sets noSave on every level), instead of mixing its chunk keys with another level's.

## Differences that remain

- Saving off: vanilla does not unload at all (ChunkMap.tick skips processUnloads when noSave). Its chunks stay in memory, but they are not
  FULL and do not tick. Parking matches that in effect: memory only, no ticking, back unchanged. Vanilla's entity manager still writes the
  entities of HIDDEN chunks to disk; parking keeps them in memory instead. Entities that walk into a never-loaded chunk with saving off
  stay in memory, hidden.
- Not stored with a chunk (not saved by save.rs at all): llama spit, shulker bullets, wither skulls, lightning, evoker fangs, potions and
  clouds. Items in unloaded chunks are removed with their chunk, but a hidden item still ticks (the item phase is Sim-level; no hook).
- An item entity read back gets a new entity id, so its saved UUID changes; mob UUIDs are kept. Vanilla refuses an entity whose UUID is
  already loaded; that check is not made here.
- Light: vanilla also re-lights a chunk read from disk only from its saved arrays; so does this. Sky light into sections without a layer
  (above the column's top) relies on the existing from-empty-sections logic and is covered only by the test scene's roof/cave layout.
- The view rule is a stated substitute for vanilla, where every level loads its view. A saved generated world reopened on a window its
  files fully hold becomes a fixed set until a player leaves the window.
- ~~With a save folder distinct from the world folder, a later save copies the world's untouched region files again (save.rs store_kind
  reads the source), which can revert a chunk saved by an earlier unload.~~ Fixed by unit P03 (unit-P03.md): the save folder is now the
  world folder's copy-on-write overlay.
- Ticket levels are still one radius (+2 ring for FULL), with no lower-status border chunks. Saving before an unload still saves the
  whole active level.

## Tests

`cargo test --release -q wg11 -- --nocapture` in tools/sim (6 tests):
- `wg11_entities_unload_with_chunk_saving_on`: 25 chunks unloaded with 3 entities (cow hurt to 7, zombie, 3 diamonds), the cow and items
  stored in `entities/r.0.0.mca`, `back 2/2 mobs 1/1 items the same`.
- `wg11_entities_park_with_chunk_saving_off`: 25 chunks parked with 3 entities, restored the same.
- `wg11_hidden_entity_does_not_tick_and_is_stored`: a cow in chunk 60 (not loaded) neither moves nor ticks, is stored at the pass and leaves
  memory, and comes back when the player goes there and the chunk is generated.
- `wg11_view_over_window_edge`: generating level, 25/25 chunks of the view loaded from inside a 3 x 3 window; the same world reopened:
  view off, 0 chunks beyond the window.
- `wg11_light_across_loading_chunk_borders`: 3 x 3 chunks with border glowstone, a cave and a half roof, loaded one by one (in the window,
  and as extra chunks with one unloaded and loaded again): 92160/92160 cells' block and sky light equal to the engine run over the whole
  area at once (687 cells differed without the pull).
- `wg11_unload_the_tick_after_the_view_leaves`: chunk 30,0 is parked one tick after the player left for 60,0.

Fixed window unchanged (E3 bench on the cached CI world, `E3_DIGEST=1`, digests before = after W11): idle players=1 623bdb211ccb37b0,
idle players=50 273ab487a4373ce2, machines bf50b25fe6234764, spawning players=1 e8de2fb2e91fb025, spawning players=50 601b5f7b468cdf92.
rust/aipbot host_sim 2 passed. All 899 tools/sim tests pass (`wg6_oracle`: served 42 25/25; `wg7_oracle`: wg-all 100 %). The DT check
passes for all 257 scenarios outside KNOWN_DIFF (strict). Per-tick cost: the hidden check is one chunk lookup per entity, only while the
level follows. The due check is one pass over the loaded extra chunks. Walk bench (wg10, radius 2, saving on, a chunk every 10 ticks):
4.3-4.6 ms a tick, at most 40 chunks beyond the window (was 45 with the 100-tick delay).
