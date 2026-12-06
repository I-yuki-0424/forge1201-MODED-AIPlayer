# Unit W10: the level follows its players beyond its window (TASK-20261203-089)

The server's level was a fixed window of chunks (`Tile`, serve::open's `--r`, the End at least 7); a player who walked out met unloaded
chunks for ever. Now chunks outside the window come into the level when a player's view reaches them (read from the region files when
saved there FULL, generated otherwise through the W6/W8/W9 pipeline) and leave it again when no player has been near for a while.

## Design

- **Index** (`tile.rs`): the window (`cx0, cz0, w, h, chunks`) stays the level's first extent, untouched. Chunks beyond it live in
  `Tile.extra` (`map` by chunk, `seq` = load sequence). `Tile::get` looks in `extra` only for a cell outside the window and only when it
  is not empty (one branch more on an out-of-window read). `chunk / has / put / take / loaded / count` are the API; `loaded()` is the
  window row by row (z, then x: the old order) followed by `seq`.
- **Who loads** (`serve/wgen_w10.rs`, `Server::w10_tick` before `gen_tick` in `tick_level`): the square of the generation radius
  (SIM_GEN_RADIUS / SIM_VIEW, default 4) around every player, chunks not in the window and not loaded, nearest first then (cz, cx):
  the parked copy, else the region file (the save folder first, then the world's own), else noted *absent* and left to `gen_tick`
  (generation keeps its per-tick budget, W6). Before a generation batch (`w10_before_gen`) the 5 x 5 around each chunk to make is read
  from disk where saved FULL (the decoration reads them as saved neighbours, as vanilla loads them) and stored proto chunks (Status
  features / carvers) beyond the window go into the decorator once, as `load_protos` does for the window.
- **When it grows**: only once a player stands outside the window (or chunks beyond it are loaded). While every player stays inside,
  the level is the old fixed window, a view reaching over its edge included; this keeps worlds whose window is all saved (the CI
  worlds, save_tests' reopened 3 x 3 world) byte-identical. SIM_FOLLOW=0 turns the unit off.
- **What loads with a chunk** (`w10_read` / `w10_attach`): sections (ChunkSerializer.read, Status full only), biomes, structure starts
  and references (`structs.read`), the saved light (`light::add_chunk_lit`: queueSectionData + retainData, section statuses,
  setLightEnabled(true), no lightChunk; without saved light: lightChunk as W6), the random tick index (`ticking::add_chunk`, also for
  every generated chunk now), POI from the blocks plus the stored free tickets, block entities' contents and block / fluid ticks
  (`load_chunk_extra_of`), entities (`load_entities` of the chunk). The column-height cache is cleared.
- **Unloading** (`w10_unload_pass`, every 20 ticks): a chunk beyond the window that no player has had within radius + 2 (vanilla's
  border ring of the view) for `keep` ticks (SIM_UNLOAD_TICKS, default 100) leaves, in load order. With saving on (SIM_SAVE, not
  save-off) the level is saved first (`w10_save_level` = ServerLevel.save of the active level), then the chunk is dropped with its
  edits, block entities, ticks and biomes, its light column (`light::remove_chunk`: every section empty, setLightEnabled(false), the
  column freed for reuse), its random tick sections and its POI records (`PoiManager::w10_unload`); returning reads it back from the save
  folder. With saving off the chunk is *parked*: its sections with the edits folded in and its biomes stay in memory (`Follow.parked`)
  and come back unchanged; a parked chunk with folded edits is marked `dirty`, so a later save writes it as changed. A chunk holding an
  entity never unloads (entities do not unload with chunks yet); with saving off neither does one holding a block entity's contents,
  a waiting tick, an end gateway or a forced ticket (nothing is lost).
- **Window chunks never unload** (they are the old level; unloading them would change the fixed-window case).

## Ordering rules

| loop | order |
| --- | --- |
| random ticks / spawning (`ticking::chunks_begin`, shuffled with Level.random) | `Tile::loaded()`: window row by row, then extras by load; the shuffle's draws are the old ones while nothing is beyond |
| light build, POI build, ticking index build | the same order; extras get light columns after the window's `w * h` (freed columns reused LIFO) |
| saving (region / entities / poi) | `Tile::loaded()`; region files in BTreeSet order as before |
| loads in a tick | per player square: distance, then (cz, cx); generation batches as W6 (sorted (cz, cx)) |
| unloads | load sequence |

## Per-tick cost

Only loaded chunks tick, and the loaded chunks beyond the window are bounded by the players' border squares plus what `keep` holds
(a player walking a chunk every 10 ticks: at most 51 extra chunks with radius 2, test `wg10_walk_keeps_loaded_chunks_bounded`). Chunks
beyond the window tick as window chunks do (the random tick loop's closeness test: within 8 chunks of a player); vanilla ticks only the
chunks within the simulation distance, which this matches for the extras because they unload beyond radius + 2. Parked chunks cost
memory only (sections + biomes), never time.

Fixed window (E3 bench on the cached CI world, PC, wall time per tick, noisy; the digests are the equality check):

| case | before us/tick | after us/tick | digest before = after |
| --- | --- | --- | --- |
| idle players=1 | 1708 | 589 | 623bdb211ccb37b0 |
| idle players=50 | 1052 | 612 | 273ab487a4373ce2 |
| machines | 2508 | 1054 | bf50b25fe6234764 |
| spawning players=1 | 4684 | 1415 | e8de2fb2e91fb025 |
| spawning players=50 | 5918 | 4153 | 601b5f7b468cdf92 |

(The "before" run was the first on a cold PC; the wall-time drop is noise, not this unit. `w10_tick` with every player inside the
window is one pass over the players and an early return.) Walking player on a generated flat world, radius 2, saving on, a chunk every
10 ticks, 60 chunks: 3.5-3.9 ms a tick including generation of 320 chunks and a level save every unload pass.

## Tests

`cargo test --release -q wg10 -- --nocapture` in tools/sim (6 tests):
- `wg10_generated_beyond_window_equals_centred_window`: seed 42 noise world, player teleported 40 chunks out of a radius-2 window:
  `ORACLE wg10 generated 42 9/9 chunks 40 out of the window equal to a window centred there`, then four chunks walked, each loaded.
- `wg10_saved_regions_beyond_window`: `ORACLE wg10 saved 25/25 chunks beyond the window equal to the region files`, nothing generated,
  the set block there.
- `wg10_unload_saving_on_and_return`: 25 extras unload, the loaded count is the window's again, the edit gone from memory; back: the
  same cells, the set block read from the save folder.
- `wg10_unload_saving_off_parks_and_return`: 25 parked, marked dirty, restored unchanged with the set block.
- `wg10_walk_keeps_loaded_chunks_bounded`, `wg10_inside_window_changes_nothing`.

`wg6_oracle` (served 42 25/25), `wg7_oracle` (wg-all 100 %), rust/aipbot host_sim and every tools/sim test stay green; the DT check
passes as before.

## What is left

- **Entities do not unload with their chunk** (vanilla: EntityStorage, entity sections with their own tickets): a chunk holding a mob,
  item, arrow or TNT stays loaded; passive mobs far away keep their chunks.
- **Window chunks never unload**, and the window is not a vanilla notion (vanilla: spawn chunks radius 2 + tickets). A view reaching
  over the window's edge while every player is inside it still meets unloaded chunks (the price of byte-identity for the fixed case).
- **Ticket levels**: one radius for loading and generating (no lower-status border chunks), a fixed `keep` delay instead of
  vanilla's immediate unload on the ticket drop; no loading on worker threads (reads are synchronous; generation keeps W6's budget).
- **Saving before unload** saves the whole active level (ChunkMap.save of only the dropped chunks would be cheaper); a parked level
  (another dimension in `dims.parked`) has no save settings of its own, so its chunks park instead.
- **Parked chunks** keep growing with the area visited (memory, not time); POI free tickets of a parked chunk are rebuilt full.
- **Light** across the border of a new or unloaded chunk is not re-propagated into neighbours beyond what the chunk's own propagation
  reaches (as W8/W9 note); no light oracle measures it.
- **Generated chunks unloaded with saving off and edits from post-processing** are parked with the edits; a chunk's waiting fluid ticks
  keep it loaded until they ran.
