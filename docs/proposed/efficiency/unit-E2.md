# Unit E2: world generation, chunk loading and saving, and light made cheaper in the Rust server (tools/sim)

Unit E2 of TASK-20261206-093 makes the Rust server's world generation, chunk loading and saving, and light engine cheaper without
changing what they compute. The world generation oracle stays at 58294272/58294272 cells (614/614 chunks). Every tools/sim test and
the bot host's byte-identical run (`rust/aipbot/tests/host_sim.rs`) still pass.

## Measurement

`tools/sim/src/wg/e2_bench.rs` holds three ignored tests that print `BENCH <area> <stage> <case> ms_per_chunk=...` lines:

```bash
DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && cargo +1.99.1 test --release -q e2_bench -- --ignored --nocapture --test-threads 1'
#   E2_REPS=3 (repetitions, each line the minimum)   E2_N=5 (grid side)   E2_DIMS=overworld,the_nether,the_end
```

- `e2_bench_wg` uses seed 1082013240725284109 (the CI world's seed) and runs every dimension:
  - **cold**: a 5 x 5 grid at chunk (0, 0) on a new WorldGen and a new structure state.
  - **warm**: a second grid next to the first, with the same WorldGen and structure state.
  - The stages are timed as `generate_carved_post` runs them: biomes (NoiseChunk + BIOMES), noise (doFill), surface, carvers.
  - The decorator runs `structures` (the Beardifier inputs of the 3 x 3 around each chunk), `to_carvers` (the whole CARVERS pipeline
    with beards), `features`, and `serve tile_sections` (what serve/wgen.rs does to put a decorated chunk into the tile).
  - It also times `init`, `noise_chunk_new` and `base_height`.
- `e2_bench_load_save` uses region r.0.0 of the cached CI world (`AIPBOT_SIM_WORLD`, read only; 900 chunks):
  - load: read, inflate, NBT parse, sections + biomes + light, and `serve::load_regions_full` over 33 x 33 chunks.
  - save: NBT write, deflate, and the region file written into a temp dir.
- `e2_bench_light` builds the light of 11 x 11 chunks of the CI world, once with their saved light and once relit. It also times
  `add_chunk`: 25 chunks put back after the build, the way `serve/wgen.rs` lights a chunk it has just generated.

The owner's PC is shared with other units' builds (load average 25-30 on 16 threads), so a single run varies by +-30 %. The CPU clock
(/proc/thread-self/schedstat) ticks in 4 ms steps under WSL2, so it was not used. The comparison method:

1. Build both versions.
2. Run them alternately in the same shell, 3 rounds.
3. Take the minimum wall time of each line.

The baseline is d4e1930d with the bench file added.

Profiles: `perf` is at /usr/lib/linux-tools/6.8.0-151-generic/perf (the `perf` on PATH is a WSL stub). Build with
`CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG=1` into a separate target. Record with
`perf record -F 700 --call-graph dwarf,16384`, then `perf report -g folded`, aggregated by inclusive and self time.

## Results (ms per chunk, minimum of 3 alternated rounds, 2026-12-06)

| BENCH line | before | after | change |
|---|---:|---:|---:|
| wg structures overworld cold (first chunks of a world) | 110.5 | 0.74 | -99 % |
| wg surface overworld cold / warm | 20.9 / 14.9 | 8.2 / 6.8 | -61 / -54 % |
| wg noise overworld cold / warm | 29.5 / 24.8 | 24.9 / 22.7 | -16 / -9 % |
| wg to_carvers overworld cold / warm (whole NOISE..CARVERS with beards) | 47.4 / 44.6 | 33.2 / 34.6 | -30 / -23 % |
| wg features overworld cold / warm | 10.9 / 22.0 | 4.8 / 8.8 | -56 / -60 % |
| wg surface the_nether cold / warm | 14.7 / 11.9 | 9.6 / 7.2 | -34 / -39 % |
| wg to_carvers the_nether cold / warm | 18.1 / 17.6 | 11.5 / 11.6 | -36 / -34 % |
| wg to_carvers the_end cold / warm | 3.9 / 3.3 | 3.2 / 3.2 | -17 / -3 % |
| serve tile_sections overworld cold / warm (same run, old vs new function) | 0.69 / 0.82 | 0.29 / 0.40 | -58 / -51 % |
| load inflate | 0.186 | 0.101 | -46 % |
| load sections (sections + biomes + light per chunk) | 0.255 | 0.113 | -56 % |
| load regions_full | 0.493 | 0.279 | -43 % |
| save deflate | 0.865 | 0.351 | -59 % |
| light add_chunk (a generated chunk lit) | 1.404 | 0.520 | -63 % |
| light build saved / relight | 0.66 / 0.69 | 0.71 / 0.70 | unchanged (noise) |

**Net effect.** An overworld chunk the server generates now costs about 33 ms to CARVERS, 5-9 ms of features, 0.3 ms for the tile
and 0.5 ms of light: about 43 ms, against about 70 ms before. That is under the 50 ms tick budget. The first chunks of a world no
longer pay about 3.5 s of stronghold biome searches. The End's biome stage got slower (0.05 -> 0.12 ms), because each fill is now
recorded.

## The fixes, largest first

1. **Stronghold rings resolved lazily** (`structure/mod.rs`, commit 84a75acf).
   - Before, `is_structure_chunk` built all 128 ring positions, each with a 225 x 225 quart biome search, the first time any chunk
     asked (about 6.4 M climate samples and RTree searches).
   - Now the positions before their searches, and the randoms the searches use, are made once. `r.fork()` in the loop does not depend
     on the searches.
   - A query searches only the positions within 8 chunks of it, because a 112-block search moves a position by at most 7 chunks.
     `ring_positions` still returns the full list.
2. **The neighbours' biome grids are replayed, not refilled** (`biome.rs`, `mod.rs`, `surface.rs`, commit 78fc010d).
   - The surface's BiomeManager zoom reaches into all 8 neighbours. Each neighbour's quart grid was filled on a new NoiseChunk
     (graph wrap, flat caches, 1536 x 6 climate samples).
   - `WorldGen::fill_biomes` now records each fill (per quart: the climate point, the minimum distance, and the first leaf at that
     distance) in a cache bounded to 128 chunks. `grid_of` replays the record.
   - Why the replay is exact: RTree.search from a start leaf returns the start leaf when it is at the minimum distance, else the first
     minimum leaf in tree order, whatever the start. So the replay gives the same grid and leaves the same last result as a real fill,
     ties included.
3. **Block-state properties without allocation** (`data.rs` `prop_str` / `with_prop_index`, `feature/bs.rs` `get_str` / `set`).
   - The tree decorators' updateShape and many predicates read or set one property per block. Each read used to build the state's
     whole property list as Strings, and a set rebuilt it again for `state_of`.
4. **A std FxHasher for the lookup-only maps** (`wg/fx.rs`).
   - The decorated world's chunks (one lookup per `World::get` / `set`), block names and tags, structure starts, preliminary surface
     levels and Proto palettes.
   - SipHash was about 15 % of the features stage. None of these maps is iterated where order could reach a result (std's RandomState
     order is random anyway).
   - `Structures::references` copies only the starts that reach the chunk.
5. **NOISE**:
   - The cell caches and interpolator slices are refilled in place.
   - fillArray's Add takes its second operand from spare arrays, not a new Vec per call.
   - The aquifer's 12-cell scan runs under one borrow.
   - Lava and water in the palette are tested once, not by name per block.
   - ImprovedNoise's gradient table is stored as doubles (the same products and sums).
6. **SURFACE**: the rule's states are mapped to palette ids by address, so `Proto::id` no longer hashes the state name per block.
   The neighbour grids are kept in a short list.
7. **Inflate** (`inflate.rs`):
   - A 9-bit lookup table sits in front of puff's bitwise decode. Longer codes and errors still go through puff's decode from the same
     position. An over-subscribed set keeps the shorter code, as puff does.
   - Back references are copied by slice.
   - A stored block first gives back the whole bytes the decoder read ahead. The new test `inflate_stored_after_huffman_block_e2`
     covers this.
8. **Deflate** (`deflate.rs`): identical output.
   - zlib's check of the byte at the current best length skips candidates that cannot win.
   - The common prefix is compared eight bytes at a time.
   - Codes are reversed with `reverse_bits`.
9. **Sections and light** (`anvil.rs`, `light.rs`):
   - `chunk_sections` builds Section::from_blocks's palette and indices from the stored indices.
   - `light::add_chunk` counts a chunk without edits from its section palettes, as `build` does.
   - `serve/wgen.rs` `tile_chunk` uses `anvil::section_from_blocks`, which keeps the previous block's palette index. The bench checks
     that it gives the same sections as before.
   - `fchunk_of_tile` reads a chunk without edits from the tile.

## Looked at and left alone

- **ImprovedNoise / PerlinNoise sampling** (now about 25 % of NOISE) and **the aquifer's computeSubstance loop** (about 16 % self).
  These are the vanilla algorithm's own arithmetic. The profile shows no allocation or lookups there.
- **The surface rule tree and the BiomeManager zoom per block.** Vanilla evaluates the same: the rule per default-block cell, the
  fiddled zoom once per cell and y.
- **Light build** (0.7 ms per chunk, once per world load) was not profiled further.
- **Section::from_blocks in tile.rs** is outside this unit's scope (it is shared with the server). Only the copies in this unit's
  paths were replaced.

## Further candidates (not done)

| where | what | expected gain |
|---|---|---|
| `wg/mod.rs` `fill_biomes` with `surface.rs` `grid_of` | A chunk's own BIOMES fill could replay the record its neighbour's surface already made. In the serve order (z, x), each chunk is filled about twice. This needs a check that every Cache2D-wrapped function ignores y, because the NoiseChunk's Cache2D state after BIOMES would differ. | about 1.5 ms per chunk (4 %) |
| `wg/chunk.rs` `Ev::compute` / `fill` | Evaluate the wrapped graph as a flat instruction list per NoiseChunk instead of the recursive match. Tree dispatch is about 20 % of NOISE self time. | 3-5 ms per overworld chunk |
| `wg/chunk.rs` `NoiseChunk::new` | Wrap the graph (memo, hash-consing, slot layout) once per RandomState and per chunk only make the slots and fill the flat caches in slot order. | 0.2 ms per NoiseChunk; `base_height` makes one per call |
| `wg/mod.rs` `base_height` | 1.5 ms per call (a NoiseChunk per column), called per jigsaw junction and per structure start. It could cache by (x, z, heightmap). | village starts, cold path |
| `light.rs` `fill_sources`, `build` | Per-cell `Sim::blk` lookups (SipHash on the edits map) in the sky source scan. Read sections when the chunk has no edits. | about 0.2 ms per lit chunk |
| `nbt.rs` `parse` | One String per compound key and per tag. Keys could be interned, or the parser could read the section fields straight into the arrays. | about 0.08 ms per loaded chunk |
| `wg/structure/mod.rs` `references` | 289 cached-start lookups per call, called per feature step with structures. A per-chunk reference list cache would make it one lookup. | small (warm structures 0.07 ms) |

## Tests

- `scripts/pc/gate.sh wg 10`: GATE ok, 95 tests match `wg`.
- `cargo test --release -q wg7_oracle`: ORACLE wg-all total 58294272/58294272 (614/614).
- `rust/aipbot` `cargo test --test host_sim`: 2 passed.
- New: `inflate::tests::inflate_stored_after_huffman_block_e2`. The `e2_bench_wg` comparison of old and new tile sections asserts
  that they are equal.
