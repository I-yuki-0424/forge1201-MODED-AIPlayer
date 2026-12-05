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
- **Designs (2026-12-05)**: `label.sh designs <label> <n>` gives a label's world n void dimensions `<label>:d01..dNN`, one per design,
  all open at once (`/execute in sorter.select:d05 run tp @s 8 64 8`); variants of one design go in chunks of its dimension. `extract`
  then reads the design dimensions only and the sample's `world` is the design, so the classifier is tested on a design it has not seen
  (`ml.sh <label> <blueprint> -- --leave-out d05`). sorter.select: d01-d03 = the first samples 1-3 (cloned with their contents), d04 = the
  Krebs sorter the owner trimmed in review.krebs, d05-d12 empty.
- **Shared blocks (owner 2026-12-05)**: one block can serve two units: in Krebs the observer of a shulker loader is the solid block the
  sorter needs. Observers, droppers, dispensers, crafters, note blocks, lamps and retracted pistons therefore also fit `mud_bricks`
  (`wild::shared`), while staying themselves for their own unit.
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

## 6. Learned classifier (built 2026-12-05, first evaluation)

`circuits_ml/` (Python standard library, the machine-learning exception; `scripts/circuits/ml.sh <label> <blueprint>... [-- --leave-out i]`).
Input is `aipbot circuits cells` (Rust: the stand-in rules stay in one place): per block a token (the stand-in kind it fits, else the bare
name with its decided properties) and the full state.

- **Features.** Every block that is not a stand-in kind is an anchor; it is described by its rooted paths of length 1..3 through
  6-neighbours, each step labelled relative to the block it leaves (up, down, front, back, side; "h" for a block without a horizontal
  facing). Horizontal facings and axes are dropped from labels, so the features are equal under the 8 horizontal symmetries. Container
  contents are not identity (blueprints hold a filter in some sorter hoppers and not in others); what a container must hold is a class rule.
- **Learned weights.** A path feature weighs log((N+1)/(df+1)) + 1 over the anchors of a background of non-storage blueprints
  (tests/fixtures: iron-farm-34, CI-build, easy-ironfarm-fixd, iron-farm-34-nether-side-main): parts every machine has count little.
- **Unit score.** A placement puts one of a sample's three most telling parts on a target block of its kind under one of the 8 symmetries;
  every other part of the sample is looked up at its own position, and the score is the weighted share of the sample's parts present there,
  each counted by the share of its paths the target block also has. Extra blocks around a unit cost nothing; a missing or different part
  costs its weight. (A first version credited a part to any matching block nearby; in tiled storage the neighbouring units filled in
  missing parts, so truncated units scored 1.0. Fixed and covered by a test.)
- **Decision.** A unit is the class at score >= tau = max(0.75, the background's best score + 0.05); below that it is "unknown", with the
  nearest look-alike's score reported. Units are counted once each, at the sample's primary part (its most telling part of a kind that
  occurs once in it).

**Review loop (owner's method, 2026-12-06, `circuits_ml/propose.py`).** The classifier proposes, the owner only rejects:
`propose` scores every gathered blueprint against the teacher samples, keeps placements >= 0.5 and groups them by what the blueprint holds
at the sample's own cells (stand-in tokens, in the sample's frame): one candidate per way of differing from a sample, with its count.
Each candidate is placed in a chunk of the review world (`label.sh up review.sorter`, chunks from 2,2 in rows of 16, a sign on a barrier
at the chunk corner: number, sample, score, count, blueprint). Right: leave it; wrong: put a netherite block in its chunk. `collect`
turns the extracted review world into verdicts (right / wrong / empty). Round 1 (29 of the owner's 30 PC blueprints; the 530w world eater
has a region of negative size, which the litematic reader rejects): 48 candidates for 3 119 placements (scores: 0.5-0.6 18, 0.6-0.7 11,
0.7-0.8 9, 0.8-0.9 5, 0.9-1.0 3, 1.0 2); none in the iron farms, shulker / villager farms, box loaders or world eaters. Verdicts go back
as data: a right one is a variant of its sample's design, a wrong one a hard negative that sets the threshold above it.

**Round 1 verdicts (owner 2026-12-06).** Judged by "the place is right and the cut misses nothing" (the owner: strictly by the part
that only sorts, quite a few would be wrong; that strictness is not what accuracy here means): 47 right, 1 wrong (#37, Krebs, d01:3,0,
0.562). The right ones span 0.508-1.0, so the default threshold is now max(0.5, background best + 0.05) and CI-build left the background
(it holds a D3; the iron farms reach 0.295).

**Round 2 (2026-12-06).** 37 circuit blueprints the owner collected (PC `schematics/anything-not-sorted`, all readable; copied to
/mnt/data/forgeaip-play/schematics/pc-20261206-any). The six designs find one candidate (DigSort_V4, 16 placements, 0.667), while 21 of
them hold hoppers with >= 4 filled slots (MIS 233, a variable loader 90, DigSort_V4 65, ...): the shape matcher does not see other genres.
So round 2 asks per location (`propose filters`): is there a sorter around this filter hopper? 57 candidates (at most 3 distinct
neighbourhoods per blueprint, 7x7x7 cut, filter at the centre) in review.sorter from chunk row z 6, signs "F1".."F57". The verdicts label
locations for the structure learner (`weak.py`) without built samples. 14 pale oak trapdoors (newer than 1.21.1) could not be placed.

**Round 2 verdicts (owner 2026-12-06).** 2 right (F35, F37: Global_Reset_Variable_Loader), 52 wrong, 3 marked with a diamond block
(F19-F21, 8gt_Multi_Box_Sorter_Testing: the blueprint itself holds command blocks where a version mismatch shifted ids; left out). A
hopper holding a filter is a weak hint: in other players' circuits most are not this class. Owner's decisions: shulker-box sorters are
not sorter.select (another principle, and they are built into the loader that fills the boxes; a label of their own later); for circuits
the owner does not know, the verdict comes from a guessed name and principle and may be wrong.

**Structure learner on the verdicts (2026-12-06, `circuits_ml/learn.py`).** 255 reviewed locations in 27 blueprints (202 right, 53
wrong), plus anchors of 9 blueprints without sorters (3 iron farms, item memory, hex-to-bin, two dropper lines, IsBox_IsFull, an
unloader). Leave one blueprint out: AUC 0.996, accuracy 0.98 at 0.5, recall of right 0.99; errors: DigSort_V4's 3 wrong locations
called right (best 0.659), Global_Reset_Variable_Loader's 2 right ones missed (0.068). No-sorter blueprints held out one at a time: none
over 0.5 except iron-farm-34-nether-side (1.5 % of its anchors, best 0.975). Caveat: 200 of the 202 right locations come from the owner's
own water-base family (water-base and its drafts, CI-build), so a held-out blueprint of that family is not a held-out genre; the only
right location of another genre was missed. The learner tells the owner's sorters from other players' filter circuits; an unseen sorter
genre is still out of reach, and the nether-side iron farm must be a training negative in the model that is used.

**Weak supervision from blueprints (2026-12-06, `circuits_ml/weak.py`).** Owner: no more teacher samples; CI-build holds a D3 (its 0.597
in the "background" was a correct partial match, so CI-build is no background); iron farms must never match. Free labels: a hopper with
>= 4 filled slots is a sorter's filter (Krebs 1 162, water-base 1 778, SuperBulk 216, CI-build 12; the iron farms have none), so its
3-block neighbourhood is a positive bag; iron-farm anchors and storage anchors more than 8 blocks from any filter are negatives. A
logistic model over the hashed path features is trained by multiple-instance learning (each bag's best anchor is its positive). Teacher
samples are only test data.

| fold | train | held-out storage: filters found / far false share | held-out iron farms: max p / share > 0.5 |
|---|---|---|---|
| A | Krebs, SuperBulk, iron-farm-34 | water-base 0.864 / 2.1 %, CI-build 10 of 12 | easy 0.038 / 0; nether-side 0.966 / 3.0 % (12 sideways hoppers + 12 repeaters) |
| B | water-base, SuperBulk, iron-farm-34 | Krebs 0.095 / 0 %, CI-build 0 of 12 | easy 0.017 / 0; nether-side 0.25 / 0 |

It learns structure without samples and carries over to water-base's genre from Krebs + SuperBulk, but not to Krebs's genre from
water-base, and fold A puts sorter scores on an iron farm. Three storage blueprints hold about three genres: more storage blueprints are
the data it needs (the owner's PC folder main-storage has IL002_Main_Storage, Displacement Set PEIS and The Ultimate Storage; using
other players' designs for classification is the owner's decision, section 2 excludes them for order rules).

**Third evaluation (6 designs from the owner, 2026-12-05 night, 12 samples; d04:4,0 left out as a probable leftover).** Designs:
d01 comparator straight against the container (4 variants), d06 the same with one solid block between (2), d02 the double-speed sorter's
two alternating slices (2), d03 those two joined, d04 the normal-speed one (2), d05 that joined. Genres: {d01, d06}, {d02, d03}, {d04, d05}.
tau 0.75, background best 0.597.

| left out | held-out samples' best score by the rest |
|---|---|
| one design whose genre stays in | d03 1.0 (from d02), d05 1.0 (from d04), d06 0.889 / 0.577, d01 0.849 / 0.491 / 0.34 / 0.157, d02 0.638 / 0.552, d04 0.587 / 0.507 |
| a whole genre | {d02, d03} 0.552-0.638, {d04, d05} 0.507-0.593, {d01, d06} 0.0 |

A joined design is recognised from its slices, and a variant from its nearest sibling; a sorter of a genre without samples is not: its
best scores (0.0-0.64) overlap the non-sorter background (0.597), so no threshold separates it. Krebs: 0 units without d04:4,0 (the owner's
d01 rebuilds of that type differ from Krebs in 6 of 14 cells), 90 with it (0.925). water-base 512 (d02) + 128 (d03), SuperBulk 0.
The shape classifier recognises known genres and their variants, not unseen genres; that needs features of function (the comparator that
reads the filter container and the signal path that locks the hopper below), next.

**Second evaluation (4 designs d01-d04, shared blocks, 2026-12-05 evening).** tau 0.75, background best 0.571. Krebs: 90 units of d04
at 1.0, nothing else above 0.31; water-base: 237 (d02) + 256 (d03), the row ends now just under tau (0.75 rounded); SuperBulk: 0 (best
0.166). Leave one design out: d01 and d04 are recognised by no other design (0.0 / 0.535 at best), d02 by d03 0.861, d03 by d02 0.741.
Krebs's other filter-hopper bank (y 44-56, 1 230 filter hoppers) is still unknown: a design without a sample yet.

**First evaluation (label sorter.select, 3 samples, 2026-12-05).** tau 0.75; background best 0.556 (iron-farm-34).

| target | units >= tau | best score of the rest | note |
|---|---|---|---|
| water-base-main-storage | 256 per sample 2 / 3 | 0.66 | 110 exact (score 1.0 = a strict geometric check), 127 at 0.87 (only the top hopper missing), 19 at 0.75-0.8 (row ends: repeater line differs in 8 cells) |
| Krebs Main Storage System | 0 | 0.308 (sample 1) | 1 643 filter hoppers in its own designs; no part resembles samples 2 / 3 (best 0.0) |
| ms_Self_Assigning_SuperBulk | 0 | 0.0 | |
| tests/fixtures/sorter-cell | 0 | 0.0 | |

Leave one sample out (held-out design, the classifier trained on the other two): sample 2 from sample 3 scores 0.862 (recognised), sample
3 from sample 2 0.743 (just below tau), sample 1 from samples 2 and 3 0.0 (a different design is not recognised). What this says: Krebs is
told apart from the samples with a wide margin (0.308 vs tau 0.75, below even the iron farms' 0.556), variants of one design carry over,
and a new sorter design needs its own teacher sample. Whether Krebs's filter-hopper units are sorter.select by function is the owner's
call: the review world `review.krebs` on the label server (chunks 2..5, ticks frozen) holds one 1-wide slice per filter-hopper band of Krebs
(y 44-56: 1 230 filter hoppers, y 65-77: 90, y 76-87: 278, y 94-100: 6), placed from the blueprint without container contents.
`python3 -m circuits_ml.review` lists repeated units around a kind of block for this.

## 7. Measures

Before extrapolating from CI-build to main storage: blocks per bot per minute, temporary blocks per placed block, repairs that succeed,
circuits firing during the build (must be none), coverage of the target by classified units.
