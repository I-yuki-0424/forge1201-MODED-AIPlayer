# Unit P03: a save folder other than the world folder no longer brings back old chunks (TASK-20261206-093)

Item P0-3 of REMAINING-WORK-20261206, found by unit W11: with `SIM_SAVE` / `serve --save DIR` pointing at a folder other than the world
folder that was read (`Server.save.dir` != `Server.dims.root`), a later save could restore old chunks and old entities. Vanilla has one
folder; here the save folder is now the world folder's **copy-on-write overlay**. Code: `tools/sim/src/serve/save.rs` (`store_kind`),
`tools/sim/src/serve/wgen_w11.rs` (`w11_entity_dir`); tests `tools/sim/src/serve/save_p03_tests.rs`.

## Cause

`store_kind` (region/, entities/, poi/ of one level) with `same == false`:
1. copied every source region file (.mca/.mcc) the save did not touch into the save folder on **every** save, over the files an earlier
   save there (W10's `w10_save_level` before chunks beyond the window unload) had written: a chunk edited and unloaded reverted;
2. built every touched region from the **source** file, so the save folder's copy of a chunk that was no longer loaded (kept as stored)
   was replaced by the world folder's;
3. removed a region file whose chunks had all been removed (an entity region whose last entities died): the save folder then lacked the
   file, so a reload (`w11_entity_dir`) and the next save read the world folder's older copy again: dead entities came back.
4. `w11_entity_dir` took the first folder whose region file **holds** the chunk; a save-folder file without the chunk (its entities
   removed) fell through to the world folder.

## Fix

- A source file is copied only while the save folder lacks it.
- A touched region starts from the save folder's file when there is one, else the source's.
- An emptied region whose source file exists is written as an empty region (an 8 KiB zero header) instead of being removed.
- `w11_entity_dir`: the first folder (save folder, then world folder) that has the region **file** decides.
- Block chunks and POI were already read save folder first (`w10_dirs`); save_protos reads/writes the save folder's file after
  `store_kind`, so it follows the overlay too.
- Saving into the world folder itself (`same == true`) takes exactly the old path (no copy loop; the save folder is the source; an
  emptied region is removed as before).

## Tests (`cargo test --release -q p03save`, 5 tests; the first four fail on the old code)

- `p03save_untouched_region_keeps_earlier_save`: chunk 40 (region 1,0, untouched by the later save) edited, unloaded into the save
  folder, a later save, read back: the gold block is there.
- `p03save_touched_region_starts_from_save_folder`: the same with chunk 30 (region 0,0, rewritten by the later save).
- `p03save_source_file_copied_only_when_missing`: a world file is copied when the save folder lacks it, never over the save folder's own.
- `p03save_removed_entities_stay_removed`: a cow stored in the world folder, killed, its chunk unloaded into the save folder: the chunk
  comes back without the cow.
- `p03save_same_folder_as_before`: saving into the world folder itself keeps the edit and leaves an untouched region file alone.

Gate: `scripts/pc/gate.sh p03save 3` = `GATE: ok 5 tests match p03save` (whole tools/sim suite, no warnings).

## What is left

- The overlay is per file: `.mcc` external chunk files are copied with their region only while the save folder lacks them; a stale
  `.mcc` left beside a rewritten region is not cleaned (as before).
- `level.dat`, `data/` and player files are written whole by every save and were never affected.
- No differential (dt) scenario covers a separate save folder: vanilla has none to compare with.
