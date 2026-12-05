# CIRCUIT-CLASSES-v1: circuit classes from teacher samples, for build plans that extrapolate past the CI sample

`TASK-20261205-091`. The plan agreed with the owner on 2026-12-05: the survival builder's order is computed before anyone moves, and the
parts of that order a blueprint cannot show (what a circuit is for, what must go first, what is dangerous) come from classifying its units
against teacher samples the owner builds. CI-build (TASK-090) only checks the basics; the targets are the owner's main-storage blueprints
(`water-base-main-storage.litematic`, `ms_Self_Assigning_SuperBulk.litematic`; MAIN-STORAGE-v1.md has the first one's numbers).

## 1. The architecture

1. **Classify** the blueprint's units by function (section 5 exact, section 6 learned).
2. **Class rules**: each class carries a few explicit constraints on order, contents and safety (section 4).
3. **Geometry by search**: support, gravity, attachment, click access (a cell is placed before its last clickable face is closed),
   rail shapes (TASK-090's rail planner: the CI sample's 26 rails, L-shapes included, in 0.17 s), temporary blocks.
4. **Dynamics by simulation**: the whole order is run on the Rust server; a circuit that fires during the build (an observer, a piston,
   TNT) is a fault, and the order is repaired around it.
5. **Execute** with areas per bot, stations, kept access per area and one supply bill per tour; a failure re-plans one area from the
   world as it stands.

Learning sits only in step 1 (and optionally in proposing orders where search is slow): supervised learning on small labelled data, not
reinforcement learning. The Rust server decides whether an order is right; geometry and dynamics need no class, so an unknown unit still
gets a correct order and only its intent rules are missing.

## 2. Why classes, not whole designs

A bedrock breaker, a sorter or a shulker loader exists in many variants (the owner alone has at least five sorter designs); patterns of
whole machines do not extrapolate, and other players' designs would teach their habits. A class is defined by its components, their
orientations and how the circuit splits into units. The intent rules that a blueprint cannot show belong to the class:

- order and contents: "a sorter needs its dropper first", "this hopper must hold its filter items before it is closed in";
- hazard: "the trigger of a bedrock breaker goes in last; no bot within the blast radius once the circuit can close".

## 3. Teacher samples (owner's format)

- **One world per label**, a void superflat world (preset "The Void"; on a server `level-type=minecraft:flat`,
  `generator-settings={"layers":[{"block":"minecraft:air","height":1}],"biome":"minecraft:the_void"}`). The world's folder name is the
  label unless one is given.
- **The label server** (`scripts/circuits/label.sh`, compose `docker/tw/labels.yaml`): one Fabric server of the current profile at
  100.77.246.23:25631 (tailnet), creative, peaceful, nothing spawns, grows or burns; every label is its own void world in the volume
  `forgeaip-labels_data` (`label.sh up <label>` opens it, another label is saved and closed first; `label.sh list`). A barrier platform at
  the spawn (chunk 0,0) is the only thing to stand on; barriers are never part of a sample. `label.sh extract <label>` saves the world and
  writes `/mnt/data/forgeaip-play/labels/<label>.jsonl`; `label.sh match <label> <blueprint>` finds the samples in a blueprint.
- **One sample per chunk**: everything non-air in a chunk column is that sample (its block entities too: the filter items of a sorter are
  part of it). Nothing may cross a chunk border.
- **Minimal units**: a "sorter" that only decides whether an item from above is its own is one label; one that also stores into chests and
  throws the overflow out is a composition of labels, not a new monolith.
- **Stand-ins** for blocks that only have to be of a kind (blocks no circuit uses, `circuits/wild.rs`):

| stand-in | means |
|---|---|
| `mud_bricks` | any opaque full cube that conducts redstone and moves like stone (concrete, wool, cobblestone, planks ...) |
| `prismarine_brick_slab` | any slab with the same `type` and `waterlogged` |
| `purple_stained_glass` | any glass block (a full cube that does not conduct redstone) |

  "Moves like stone" excludes obsidian and other immovables, block entities, slime / honey / ice, gravity blocks, redstone parts and power
  sources, glowstone / sea lantern, soul sand / magma, leaves and glazed terracotta.
- A sample is built in one orientation; the matcher tries the 8 horizontal symmetries. Air inside a sample's box means "anything".

## 4. Class rules

Kept short and explicit, next to the classes (not in model weights), and checked by the planner and the simulation. The first ones come
with the first labels; the owner writes or confirms each.

## 5. The exact baseline classifier (built)

`rust/aipbot/src/circuits/` (Rust):

- `aipbot circuits extract <world dir> [--label L] > samples.jsonl`: one JSON line per sample (label, chunk, origin, size, blocks as
  `[x, y, z, "name[props]"]`, stand-ins counted, block entities with their items `[slot, id, count, custom name]`).
- `aipbot circuits match <samples.jsonl> <blueprint.litematic>`: per label the hits and the blueprint cells they cover.

Properties compared are the builder's decided ones (`build::state::decided_props`): a powered, lit or triggered state does not change what
a unit is. The coverage of a target blueprint by exact hits is the first measure; the uncovered rest is what section 6 is for.

## 6. Learned classifier (next)

A graph classifier over the component graph of a unit (block kinds, orientation relative to neighbours, adjacency, signal paths), trained on
the samples (Python, the machine-learning exception), answering a class or "unknown". Evaluation on held-out units only: designs not in the
teacher set, some taken from the main-storage blueprints themselves (the leakage rule of DPOD).

## 7. Measures

Before extrapolating from CI-build to main storage: blocks per bot per minute, temporary blocks per placed block, repairs that succeed,
circuits firing during the build (must be none), coverage of the target by classified units.
