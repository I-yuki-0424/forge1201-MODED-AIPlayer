# BOT-RUST world store: one shared World per (server, dimension), the primary-tracker rule, parity and measurements

The `world` module of `rust/aipbot` (BOT-RUST-v1 section 3, TASK-20261201-087 stage 1) holds every chunk column the host's bots
receive, once per (server, dimension), decodes the 1.21.1 world packets from their bytes, and serves lock-free reads to the planners.

## 1. Files

| File | What |
| :-- | :-- |
| `rust/aipbot/src/world/container.rs` | the paletted container (single / indirect / direct over prismarine's `BitArrayNoSpan` words) and the literal port of `PaletteContainer.set`; copied with adaptations from `rust/aipcore/src/mirror.rs` |
| `rust/aipbot/src/world/decode.rs` | byte reader, network NBT skipper, chunk data, `map_chunk`, `unload_chunk`, `block_change`, `multi_block_change`, `chunk_biomes`, `tile_entity_data` |
| `rust/aipbot/src/world/store.rs` | `Worlds`, `World`, trackers, handover logs, copy-on-write sections, versions, counters, memory accounting |
| `rust/aipbot/src/world/read.rs` | `Snapshot` (per search) and the direct reader; both implement `aipcore::world::World` |
| `rust/aipbot/src/world/tests.rs` | the conflict cases below, reader consistency under a concurrent writer |
| `rust/aipbot/tests/world_parity.rs`, `tests/fixtures/world-1.21.1.bin.gz` | parity with prismarine-chunk (section 4) |
| `rust/aipbot/tests/world_bench.rs` | benchmarks and memory (section 5), ignored by default |
| `scripts/bot/world_fixtures.js` | the fixture generator (prismarine-chunk + minecraft-protocol 1.21.1) and the JS memory measurement (`--mem`) |

## 2. API (what `net` / `client` call)

Every write takes the `BotId` of the connection that received the packet; packet bodies are the bytes after the packet id.

| Event | Call |
| :-- | :-- |
| `login`, `respawn` into another dimension | `Worlds::enter(bot, server, worldState.name, Dim { min_y, height, widths })` -> `Arc<World>`; releases the bot's columns in its previous world; a world nobody is in is dropped. `min_y`/`height` from the server's `dimension_type` entry, `widths.state_bits` = neededBits(highest state id) (15 on 1.21.1), `widths.biome_bits` = neededBits(biome count) (7). An existing world with another shape: `Err(its Dim)`. |
| `respawn` that mineflayer treats as `switchWorld` in the same world (dimension type changed, name unchanged, `copyMetadata` false) | `Worlds::reset(bot)` |
| disconnect | `Worlds::leave(bot)` |
| `map_chunk` (0x27) | `World::map_chunk(bot, body)` |
| `unload_chunk` (0x21) | `let (x, z) = decode::unload_chunk(body)?; World::unload(bot, x, z)` |
| `block_change` (0x09) / `multi_block_change` (0x49) | `World::block_change(bot, body)` / `World::multi_block_change(bot, body)` |
| `tile_entity_data` (0x07) | `World::block_entity_data(bot, body)` (TAG_End removes) |
| `chunk_biomes` (0x0e) | `World::chunk_biomes(bot, body)` (mineflayer ignores this packet; the store applies it) |
| `explosion` (0x20) | `World::explosion(bot, x, y, z, &offsets)` (mineflayer sets the cells to air; the server's block updates follow) |
| `update_light` (0x2a) | nothing (light is not kept, section 3) |
| one cell | `World::state(x, y, z)`, `biome`, `block_entity`, `block_entities(cx, cz)` |
| a search | `World::snapshot()` (every loaded column) or `World::snapshot_for(bot)` (only what the bot tracks, i.e. what its own mineflayer world would hold: use this for parity runs) |
| caches | `World::version(cx, sy, cz)`, `Snapshot::version`, `Snapshot::is_current()` |
| host | `World::sweep()` once a second (trims handover logs), `World::counts()`, `World::bytes()` |

Each write returns `Outcome::Applied` (written), `Shadowed` (tracked but not primary: logged, not written) or `Untracked`. A packet
that does not decode returns `Err` and changes nothing. Reads follow prismarine's `getBlockStateId`: `None` for a column that is
not loaded, 0 above and below the sections. Light and heightmaps are parsed (to validate the packet) and dropped.

## 3. What is kept

Per column: the section list `Arc<[Arc<Section>]>` (block states in the wire/prismarine format, plus a version), the biome
containers, the block entities (local x, y, local z -> type and raw network NBT), the trackers (primary first) and the handover
logs. Not kept: light (nothing in `src/` reads `block.light`/`skyLight`, and prismarine's light is the larger part of a JS column,
section 5), heightmaps, the non-air count (prismarine updates it but nothing reads it). Same-content reloads keep the old section
Arcs and versions.

## 4. The conflict rule and its cases

Every bot's connection carries the same history of a column, each at its own point. The server sends a block update to every
player tracking the chunk (`ChunkHolder.broadcastChanges` sends one packet to all of them), so the primary's stream carries
every update any tracker receives, as long as the server tracks the chunk for the primary. **Rule:** the column's first
tracker is its primary; only the primary's chunks, block updates, block entities and biomes are written. A non-primary tracker's
packets are not applied but kept for `window` (5 s) in its **handover log** (a full chunk restarts the log; a full chunk equal to
the column as it is now is not stored at all, the log just restarts empty; a differing one shares every equal section's Arc). When
the primary unloads or leaves, the next tracker is promoted and its log is replayed in order. Replaying any contiguous piece of a
bot's stream that starts at or before the first update the store lacks gives the right state (each update sets a cell; later ones
win), and a log that starts with its full chunk is that bot's whole view: the replay ends exactly where its own JS bot would be.

| Case | Outcome (test in `world/tests.rs`) |
| :-- | :-- |
| A second bot loads a column already held | its chunk is not written, it becomes a tracker (`first_tracker_writes_and_a_second_is_shadowed`) |
| Updates only from a non-primary | not written (`Shadowed`, counted); the primary's own copy writes them (same test) |
| The primary leaves, others stay; the next one's stream is ahead (it got updates after the server forgot the chunk for the primary) | promoted, its logged updates replayed: nothing lost (`primary_leaves_and_the_next_replays_what_it_saw_ahead`) |
| ... its chunk was newer than the store | its logged chunk is replayed (`the_next_primary_newer_chunk_is_replayed`) |
| ... its stream is behind | the store shows the older state until its stream delivers the rest (`a_lagging_next_primary_shows_old_state_until_it_catches_up`) |
| Every tracker leaves, a bot loads it again | the column is freed; the reload is fresh, versions never reused (`every_tracker_leaves_and_a_reload_is_fresh`) |
| Dimension change of one bot | `Worlds::enter` releases all its columns in the old world (promotions as above) (`dimension_change_of_one_bot`) |
| Two bots in different dimensions, same chunk coordinates | different `World`s, independent (same test) |
| Unload / update for a column the bot does not track | ignored, counted (`untracked_updates_are_ignored`) |
| Block entities, biomes | the same rule (`block_entities_and_biomes_follow_the_primary`) |
| Parity: two bots on the same stream, either primary; the primary leaving mid-run | every cell equal to prismarine (`tests/world_parity.rs`) |

**Where the store can show stale state, and for how long:**

1. *Promoted tracker behind the old primary.* The replay ends at the new primary's own point, older than what the store had:
   cells changed in between show their older value until its stream delivers those updates. Its lag behind the old primary: on one
   host over the same server, the difference in per-connection processing, normally well under one game tick (50 ms); bounded
   by that connection's backlog.
2. *Log older than the window.* If the promoted tracker received the missing updates (or its newer chunk) more than `window` (5 s)
   before the promotion, they are gone: the cells stay stale **until they change again** (`an_expired_handover_log_is_not_replayed`).
   It needs the two streams to be more than 5 s apart, i.e. a connection stalled that long; such a bot is about to time out anyway.
3. *Log over 8 192 entries* inside the window (a tracker receiving more than ~1 600 updates per second for one column): the oldest
   go (`log_dropped`), same consequence as 2.
4. *A non-primary chunk equal to the store by coincidence* (the column went through changes and back between the store's point
   and the new tracker's snapshot): its log restarts at a point that is not its true snapshot point; changes the store missed in
   between stay stale until they change again. Needs an exact content match after a round trip of changes; not observed.
5. *Bot-scoped reads.* `snapshot()` shows columns only other bots track; JS would read those as unloaded. `snapshot_for(bot)` is
   exact (the parity tests read through it).

Deliberate differences from mineflayer: `update_light` for an unknown column creates an all-air column in mineflayer (it builds an
empty `Chunk` to hold the light); the store does not. A chunk that fails to decode changes nothing here; prismarine may have
replaced some sections of a reused column before throwing. A bot's own digs and placements are not predicted into the store.

## 5. Measurements (2026-12-01, rust:1-bookworm container on the VPS, `--release`, 12 logical CPUs reported, shared host)

`scripts/bot/test.sh --release --test world_bench -- --ignored --nocapture --test-threads 1`; JS: `node --expose-gc scripts/bot/world_fixtures.js x --mem full|sky|none` (node 20).
The column is the fixture's terrain column; the read box is CORE-RUST-v1's (9 columns, 48 x 192 x 48 = 442 368 cells per pass).

| Reads | M reads/s |
| :-- | :-- |
| JS `host_state` (CORE-RUST-v1, wasm calling into prismarine) | 4.8 |
| JS mirror through `with_world` (CORE-RUST-v1, wasm) | 72.8 |
| Snapshot, 1 thread, a new snapshot per pass | 119.0 |
| Direct reader (`World::state`, two read locks per cell), 1 thread | 45.4 |
| Snapshot, 8 reader threads (total / per thread) | 557 / 70 |
| Snapshot, 50 reader threads (total / per thread; 12 CPUs) | 661 / 13 |
| the same with a writer applying a block update every 50 us | 102 (1 thread), 562 (8), 620 (50) |
| Direct reader, 8 threads on one column (lock contention) | 14.3 total |

A planner should read through a snapshot; the direct reader is for single lookups. Decoding and loading a terrain column: 0.033 ms.

| Memory per terrain column | bytes |
| :-- | :-- |
| store (states + biomes + bookkeeping, no light) | 22 654 |
| prismarine column, block states only (heap 13 434 + array buffers 18 349) | 31 783 |
| prismarine + sky light arrays from the surface up | 73 248 |
| prismarine + light as prismarine allocates it when the server marks the other sections empty (2 kB each, both kinds) | 155 473 |

Which light layout real servers send decides the JS figure (unverified until the corpus shows it); the store's figure does not depend on it.

| Bots at one site (view distance 10, spread over 5 x 5 chunks) | columns | store | one copy per bot, Rust format | one copy per bot, JS (states only / full light) |
| :-- | :-- | :-- | :-- | :-- |
| 1 | 441 | 10.0 MB | 10.0 MB | 14 / 69 MB |
| 8 | 548 | 13.5 MB | 79.9 MB | 112 / 549 MB |
| 50 | 625 | 21.8 MB | 499.5 MB | 701 / 3 428 MB |

The shadowed chunks of those runs (2 980 and 21 425) were equal to the store and kept nothing. A differing chunk from a second
tracker kept 2.5 kB (one section) for its window.

## 6. Open

- The real-server corpus (`/mnt/data/forgeaip-play/corpus/<run>/*.evl.gz`, docs/proposed/bot-rust/corpus.md) did not exist when
  this landed; its map_chunk / block_change / unload replay against prismarine is to be added to `tests/world_parity.rs` once it does.
- `World::sweep` must be called by the host (otherwise a log is only trimmed when its tracker receives another packet for that column).
