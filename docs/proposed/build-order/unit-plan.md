# Static build order: rules, linear planner, areas, dry-build verifier (units U1a-U3, TASK-20261212-097)

The order of a blueprint is computed before any bot moves, as one partial order over every cell, cut into areas with one queue each, and
judged by the Rust server's dry build. Design: `/mnt/data/forgeaip-play/msbuild/design/order.md` (units U1a, U1b, U1c, U2a, U2b, U3).
Code: `rust/aipbot/src/build/sequence/{edges,basins,machine_edges,static_order,areas,planfile,verify}.rs`, `dry.rs` (extended);
`aipbot sequence static|verify` (`sequence/mod.rs`). The job side does not use the plan yet (later unit: claim = queue pop).

## Rules (hard edges; `why` names in `edges::why`)

| rule | where | edge |
|---|---|---|
| support | edges | a block that needs the one under it (`needs_under`: wire, rails, torches, diodes, carpets, gravity blocks ...) after it |
| attachment | edges | wall torch, ladder, button, lever, hanging sign, down-pointing dripstone after the block it hangs on |
| click | static_order | an OR over the allowed faces (`click_mask`: the attached face, the floor, a hopper's output face, a log's axis, a slab's half); the neighbour that stands first becomes the click face and an edge |
| observer | edges, machine_edges | after its watched cell and that cell's neighbours (`watch_around`, only where no cycle); before its output cell and the parts beside it: an observer pulses once when placed (vanilla `updateShape` on its facing side); an observer holding up its watched cell (a comparator on it) is simply first |
| machine | machine_edges | a power source (redstone block, torch, lever on) after every part of its machine within `MR`=5 and the blocks a retracted piston there would push (up to 12): nothing is placed into a powered circuit; pistons are placed retracted, observers and diodes unpowered (`place_spec`) |
| piston heads | edges, machine_edges | heads (and moving pistons) are never steps (`Model::free`); a cell on a head waits for the sources near its piston (`head_gate`) |
| rails | machine_edges | `rails::plan_budget` (20k simulations per group) step chains, temporary rails as R/Q steps around the steps that need them |
| water | basins | per basin (6-connected water, flowing water, bubble columns, waterlogged blocks): every face neighbour, then a gate, then the buckets; a waterlogged block is placed dry and gets a bucket step; no temporaries within 1; flowing water and bubble columns are derived (judged at the end only). Nether portals use the same gate (frame first) |
| contents | edges | fill step after the container, before its last free face closes (the cell above for a chest) |
| temporaries | static_order | a cell with no click face after `DEFER`=12 waves gets temporary blocks: a bridge of up to 4 (breadth first) or a pillar of up to 64, never on no-temp cells (observer watched cells, beside water, scaffolding, temp rails); beside redstone only as a last resort and removed right after the cell; others are kept as click faces for any cell and removed at the end of their area |

Cycles left (observer rings, art rails) are broken at the open step with the fewest unmet predecessors and listed; cells with no click
face and no temporary are placed anyway and counted `unordered`. Both are in the PLAN line's `unordered`.

## Planner and areas

Kahn's algorithm over the step graph, ranks (wave, height, area), O((N+E) log N). Areas: k-d cut of the footprint into N, each plane at
the fewest crossing cell edges within 12 % of balance. Each area's queue is the global order restricted to it; a step's seam
dependencies are, per other area, the last queue index it waits for (through gates). Any interleaving that honours them is a linear
extension: it cannot deadlock (`verify::interleave` checks it).

## File format (`AIPORDER 1`, `planfile.rs` holds the full spec)

```
AIPORDER 1 / size sx sy sz / summary ... / temp_block NAME
area <a> <n> <x0> <z0> <x1> <z1>         then n lines, in order:
<K> <x> <y> <z> <face> [<b>:<i>,...]    K = P place, B bucket, F fill, T/U temp block on/off, R/Q temp rail on/off
                                        face = FACES index toward the clicked block (0 = down = the ground on layer 0), '-' none
                                        b:i = wait until area b has done its steps 0..=i
end
```

## Numbers (2026-12-12)

| | CI-build (8 areas) | main storage (64 areas) |
|---|---|---|
| PLAN | cells=1899 steps=3491 temps=784 unordered=45 seam=160 secs=0.1 | cells=295561 steps=426125 temps=64708 unordered=967 seam=13644 secs=6.6 (7 s CPU, 440 MB) |
| width (bots 12 / 50) | 320 waves, schedule 36.8 % of ideal (a tall, narrow machine) | 184 waves, p50 434, neck < 50 for 57 waves, schedule 98.7 % of ideal |
| dry build | 58 faults, identical in round robin and 5 skewed random interleavings | see MAINSTORAGE below |

CI-build is NOT clean: check 1 (final state = blueprint, no unwanted change) is not met. Its residue (`order_plan_ci_build` holds it
at most 58 and fails if any interleaving differs from round robin): 15 art rails at y 1 (`rails::plan` finds no plan for them), 18 floating
scaffolding at y 318 (nothing in the blueprint holds that line), 8 observers and 4 shulker boxes moved by the flying machine's own
pistons, 8 NoClick (hoppers whose only click face comes later, one dropper, one wire).

MAINSTORAGE (`/mnt/data/forgeaip-play/schematics/main-storage/mainstorage-Original-ver1.litematic`, sha256 fd88bec8..., never in the
repo): plan as above. Dry build per area (area + 2-cell halo, 12 threads): NOT passed. The full per-area run did not finish in 55 min
(a few areas tick to the settle limit at every step: clocks); a 12-area sample (0, 6, ..., 60, 63; 82,028 steps, 3 min) gave 15,474
raw faults: powered-rail shapes 8.4k (parallel tracks bend into each other; their groups exceed the 64 rails `rails::plan` takes, so
only 19 rail groups got chains), water leaving the area world 4.8k (a per-area artefact, excluded since), observers moved or broken
by pistons about 600, hoppers with no click face 35. Raw counts repeat a cell: a rail that fails stays not-standing and every later
change to it counts again; the `has` column of the TSV is the end-of-run state. `aipbot sequence verify ... --per-area --only ...
--faults-out PREFIX` writes every fault.

## Not covered

Rail groups over 64 rails (the main fault class on main storage); scaffolding hanging sideways (distance > 0: an attachment edge to its
distance - 1 neighbour is the fix, not done); temporary rails in blueprint cells filled later (`rails::plan`'s `free` allows them,
`add_rails` does not); the per-area replay is not in `order_plan_ci_build` (whole box + interleavings only).

Stances and access columns per step (design U2b/U7; `access.rs` is not run), container contents in the dry build (fill steps are
counted, not replayed), hopper locking by torches before contents, art-rail groups over 64 rails, the claim-as-queue-pop (U5/U6).
