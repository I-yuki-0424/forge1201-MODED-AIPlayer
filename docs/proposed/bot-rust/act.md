# BOT-RUST act: the bot's body and its per-tick loop in Rust (mineflayer's physics loop, the native physics, the fall guard, body.js, bot.dig)

`TASK-20261201-087` stage 2, part `act` (docs/implemented/BOT-RUST-v1.md section 2): `rust/aipbot/src/act/` is the body of one bot: what mineflayer's physics plugin,
src/native (physics, dig time, the sprint notice), src/build/fallguard.js, src/transport/time_scale.js, src/skills/body.js and mineflayer's `bot.dig` do on
Fabric 1.21.1 today, ported call for call, with the JS as the oracle (the corpus, L2; generated cases, L3).

## 1. Files

| File | Port of | What |
| :-- | :-- | :-- |
| `act/body.rs` | mineflayer 4.39 lib/plugins/physics.js, health.js (alive, respawn request), simple_inventory.js (`setQuickBarSlot`), entities.js (own entity_velocity), src/native/index.js (`wirePhysics`: the sprint notice) | `Body`: entity, controls, the tick, movement packets, forced update, teleport + confirm, knockback, `look`, `set_control` |
| `act/physics.rs` | src/native/physics/index.js (toNative / fromNative, `carry`), prismarine-physics `PlayerState` | `Physics::simulate` over `aipcore::physics::step` (the exact port of player.js) |
| `act/fallguard.rs` | src/build/fallguard.js | `held`, `held_in`, `FallGuard::check` (the wrapper's edit of a step), `open` / `close` (`allowing`) |
| `act/inputs.rs` | src/skills/body.js, src/skills/geometry.js (`viewDir`, `rayBox`, `raycast`), world.js (`shapesOf`, `isInteractive`), src/native/dig.js (`botDigTime`), mineflayer's swingArm / attack / useOn / activateItem / deactivateItem | `Inputs::apply(frame)` (one per command, as JS makes one Body per command), the dig state machine, use / place, the crosshair |
| `act/digger.rs` | mineflayer lib/plugins/digging.js `dig` (the 'auto' face, forced look) | `Digger`: start, wall-clock timers (finish, 350 ms swing), the early end on a server clear, `stop` |
| `act/overlay.rs` | mineflayer's `_updateBlockState` predictions | `Overlay`: the bot's own predicted cells in front of the shared store's snapshot |
| `act/clock.rs` | src/transport/time_scale.js | `TimeScale`: game-time clock at the server's tick rate, continuous across `set_ticking_state` |
| `act/conv.rs`, `act/facts.rs` | mineflayer conversions.js / math.js; what the body reads from `client::State` | angles; `Facts` (game mode, food, attributes, effects, boots, dimension, physicsEnabled) |

Tests: `tests/act_l2.rs` (the corpus, `scripts/bot/act_l2.sh`), `tests/act_l3.rs` (fixtures from `scripts/bot/act_fixtures.js`), unit tests in conv / clock / inputs.

## 2. API (what the client and the host call)

```rust
let mut body = Body::new(&registry);                    // per bot; body.guard = Some(FallGuard::default()) at spawn for work bots (src/work/service/bots.js)
body.packet(&play_c_packet, &clock, &facts, &mut out);  // login, position (teleport), own entity_velocity, explosion, update_health, respawn, held_item_slot,
                                                        // entity_status, start_configuration; everything else is ignored
body.poll(&clock, &mut out);                            // the position_look held back 1500 ms after a death (body.due() says when)
let t = body.tick(&clock, &reg, &table, &mut overlay.over(world.snapshot_for(bot)), &facts, &mut out);   // one physics poll; t.stepped = physicsTick
body.set_control(Key::Sprint, true, &mut out);          // bot.setControlState
body.look(yaw, pitch, force);                           // bot.look; set_look for known resulting angles (replays)
body.set_quick_bar_slot(slot, &mut out);
let mut inputs = Inputs::new();                         // one per command (body.js `new Body(bot)`)
inputs.apply(&frame, &mut body, &mut Ctx { reg, table, dig: &rows.dig, world, entities, hotbar, counts, offhand, helmet_aqua_affinity, facts, scale }, &mut out, &mut inv);
inputs.release(..);                                     // all keys up, dig cancelled, item use stopped
let mut digger = Digger::new();                         // bot.dig: start(body, cell, digTime ms, force, wall, out); poll(wall, out) -> (Done, cell to predict as air)
overlay.predict(cell, 0); overlay.server_cell(cell); overlay.server_column(cx, cz);
```

`Clock { now, wall }`: mineflayer reads `performance.now()` as time_scale.js scales it (the forced update: a position packet when
`Math.round((now - lastSent.time) / 50) * 50 >= 1000`) and `Date.now()` (the respawn delay; mineflayer's dig timers run on real setTimeout / setInterval, so the
Digger takes wall ms too). Outgoing packets are `proto::v767::play_s::Packet`, in the order the JS writes them. `InvChange` (Q / F) tells the inventory what the
client changed without a server answer (body.js updates its copy).

**For the orchestrator (merge).** (a) `net` answers a teleport with teleport_confirm itself (`Conn::handle`, `echo_teleport`); with a Body attached the body owns
teleport_confirm and the position_look (it delays them after a death), so net must not send them for bot connections. (b) `client::State` keeps health; the
body keeps its own `alive` from update_health / respawn (the health plugin's `isAlive`, which the 20-tick packet stop and the respawn request read). (c) The
body's predictions are per bot (`Overlay`); the client clears a cell when this bot's connection receives an update of it, and must also tell `Digger::block_update`
(mineflayer's `blockUpdate:<pos>`), which the replay does. (d) `Facts::attr` looks attributes up by the registry's resource name, as JS does; see open issues.

## 3. Parity

### 3.1 L3: generated cases against the JS originals (`scripts/bot/act_fixtures.js`, `tests/act_l3.rs`)

| Module | Cases | Result |
| :-- | :-- | :-- |
| fall guard `held` | 1 800 positions and depths on 150 random worlds (slabs, trapdoors, ladders, vines, scaffolding, water, lava, magma, cactus, powder snow, snow layers, unloaded columns) | all equal |
| fall guard wrapper (one physics step: from, to, velocity, water / lava / elytra flags, game mode, guard on/off, open drop columns) | 900 steps | all equal (position and velocity bit for bit, stops) |
| body.js frames on a mock bot with mineflayer's helpers, every packet serialized by minecraft-protocol 1.21.1 | 150 sequences, 2 570 frames (keys, looks, hotbar, Q, F, attack / dig on the crosshair and on blind cells, use / place / item use / entity use, release, the server clearing cells) | 5 836 packets byte-equal (arm_animation 1 532, block_dig 2 111, block_place 512, entity_action 1 233, held_item_slot 217, use_entity 13, use_item 218); the look after each frame and the held slot equal |

### 3.2 L2: the corpus

Replay (`scripts/bot/act_l2.sh [RUNS=...]`, `tests/act_l2.rs`; module doc there for the details): every connection file in order; `in` packets to the world
store (one `World` per file, `snapshot_for(bot)`), the bot's predictions (`Overlay`) and the body; the facts mineflayer tracks (attributes, effects, food, game
mode) and the entities (for the crosshair); at each `tick` the body ticks and its state must equal the recorded one bit for bit (position, velocity with -0,
onGround, in water / lava, both collision flags); the body's packets must equal the recorded `out` bytes in order per group (movement packets with
teleport_confirm and client_command; entity_action 0/1/3/4; held_item_slot, block_dig, use_item, arm_animation, use_entity, body.js's block_place). FORMAT 3
replays the recorded inputs (corpus.md 2.1) and is strict; FORMAT 2 has no inputs and is reported only. Whole corpus: 623 567 ticks in 0.7 min (release, 8 threads).

**FORMAT 3** (recorded for this part, 2026-12-01 on test world 9, commit 9b38a11c's recorder, the tests' fixed seeds and speeds, `/mnt/data/forgeaip-play/corpus/`):

| Run | Files | Ticks | State | Packets equal (by group) | Inputs replayed | Result |
| :-- | --: | --: | :-- | :-- | :-- | :-- |
| corpus-1201-2229-tags | 1 | 1 289 | equal | 290 (movement 282, arm 5, entity_action 2, held slot 1) | 233 frames, 6 calls | exact |
| corpus-1201-2243-mine_b | 1 | 9 672 | equal | 8 326 (block_dig 3 624, arm 1 813, movement 2 723, held slot 148, entity_action 18) | 8 700 frames | exact |
| corpus-1201-2247-move_b | 1 | 9 319 | equal | 5 195 (arm 2 447, movement 2 158, block_dig 546, held slot 30, block_place 12) | 4 858 frames | exact |
| corpus-1201-2252-place_a (3/4 trials) | 4 | 21 620 | equal | 3 712 | 2 525 frames | exact, all four bots |
| corpus-1201-2254-build_t (sorter-cell, 2 bots: mineflayer `bot.dig`, the crew's clicks) | 2 | 6 568 | equal | 1 847 (block_dig 58, arm 416, movement 1 311) | 508 frames, 68 calls (dig, look, swing), dig timers | exact |
| corpus-1201-2300-ironfarm (iron-farm-34, 8 bots, 25 min; each bot reconnected once: 16 files) | 16 | 218 943 | equal, except Bd9b's first connection (ticks 2..156) | 197 381: e.g. Bd9a.2 24 045 (movement 14 680, arm 6 294, block_dig 2 388, entity_action 420, held slot 225, block_place 38); none unequal | 126 685 frames, 4 304 calls (bot.dig, looks, swings, stops), dig timers, the fall guard's open drop columns (Bd9d.2: 2 guard stops, as in JS) | exact; Bd9b.evl: **oracle divergence** |
| corpus-1201-2234-place_b | 1 | 28 920 | 214 ticks unequal, all in ticks 2..3038, equal after | 2 758 (+1 945 movement packets unequal from the same span on) | 3 681 frames | **oracle divergence** (below) |

Crosshair hits recomputed by Rust equal the recorded ones in every frame, and every `bot.dig` time equals the JS one (after two fixes found here: V8's
fdlibm trigonometry, and `bot.entity.eyeHeight` 1.27 while the server's metadata says the bot crouches, which `lookAt` aims from) (with std's sin / cos, 7 of 3 681 place_b frames differed in the last bit of the hit distance).

**The one divergence is the JS bot's, not the body's.** place_b 2234, Bld9: the test sets the bot's platform by block updates at t 2712-2714 ms; the JS bot falls
through it at tick 2 and keeps falling for 50 s; the server answers with 210 teleports back onto the platform (it has the blocks); the Rust body, fed the same
packets, stands on them. The JS physics world (src/core/mirror.js, the aipcore mirror under `CORE_RUST_PHYSICS`, attached lazily at the first physics tick, 260 ms
after the column's chunk) read a wrong column: **cause proven in section 5** (aipcore `Mirror`'s read cache aliased columns (0,0) and (-1,-1); fixed 822a4d49). The FORMAT 2 runs show the same signature twice (2044 place_a BrE6 ticks 4276.., 452 ticks; 2108
place_a BrE6, 1 tick: the bot falls with no world change on the wire right after a teleport, the server teleports it back). The iron farm's Bd9b shows it at its first join (falls from the spawn platform at tick 2, teleported back for 156 ticks). Both FORMAT 3 cases are
listed in `KNOWN` of the test (file, last tick, reason); any other FORMAT 3 mismatch fails `scripts/bot/test.sh`.

**Packets after the client's own quit** (2026-12-02, integration of TASK-087): a connection that ended `disconnect.quitting` (the harness quit the bot)
writes nothing after `client.end()` (minecraft-protocol's `write` returns while the serializer is not writable, so the recorder, which hooks the serializer,
sees nothing either). The release frame of the cancelled command and the last tick's update come after that moment: JS drops them, the replay's body
writes them. Rust packets left over at the end of such a recording, in a group with nothing recorded left over and every one emitted after the
recording's last outbound packet, are counted as `after-quit` and not compared. The four place_c recordings of the builder branch
(corpus-1202-1253-place_c Fm7a, corpus-1202-1802-place_c Fm7 / Fm7a / Fm7b: one packet each) are the only files with any; before the rule they
failed act L2 on main too. The recorder does not mark the moment of `end()`; a later FORMAT that writes it would make the rule exact instead of bounded.
The same rule is in rec::follow (bot L2 and every L4 that forks there: `Report::after_quit`, also for a held-item check after the last outbound
packet, whose held_item_slot went the same way; an L4 fork ends at its command's result, so it is finished as if quitting at the last outbound
packet so far and the command is marked diverged at the file's end when the connection wrote again or did not end by a quit).

**FORMAT 2** (the stage-1 corpus; reported, not asserted): 43 files, 546 179 ticks. State: 36 files equal on every tick; the other 7 are explained by the
missing inputs or the oracle: a key pressed and released between two ticks (move_a MvW6, 2 ticks: a jump queued in water), the fall guard's planned-drop columns
(`allow`, not in FORMAT 2: ironfarm Bd8a/d/g/h, 6 ticks, each a guard stop in Rust where JS had the column open), and the oracle divergence above (2044 and 2108
place_a BrE6). Before the dig prediction (`Overlay`) was in, the ironfarm files had 51-149 unequal ticks each: mineflayer's `bot.dig` writes air into its own world at the finish. Packets: the movement group is equal up to the first look or key change the ticks cannot show (unforced
looks, keys toggled between ticks), typically after 100-4 000 packets; that is what FORMAT 3 fixes.

## 4. Open issues

- **Oracle defect** (owner): the JS bot's physics world can miss block updates the server sent (place_b 2234, ironfarm 2300 Bd9b, place_a 2044 / 2108); the server corrects it with
  teleports. **Resolved:** the cause was aipcore `Mirror`'s read cache, not the attach (section 5); fixed 822a4d49; the Rust body does not reproduce it.
- **JS keys 1.21.1 attributes without the namespace** ("generic.movement_speed"), while src/native/physics/index.js and dig.js look them up as
  "minecraft:generic.movement_speed": the server's movement speed modifiers, gravity, step height, jump strength and block break speed attributes are never
  applied on 1.21.1. `Facts::attr` reproduces the miss (parity). Recommended: keep for parity now, fix in both together later (it changes behaviour under
  speed effects).
- mineflayer's `equip` changes the held slot through its own closure, invisible to the recorder; the replay takes those held_item_slot packets as inputs (the
  inventory's equip will call `Body::set_quick_bar_slot`). Chat send is not ported here (mineflayer's chat plugin with minecraft-protocol's last-seen
  bookkeeping belongs with the client's chat state); `bot.placeBlock` and the crew's raw block_place writes are logic output, not the body's.
- Not exercised by the corpus: death and the delayed respawn position_look (2 client_command in FORMAT 2, both equal), explosions, entity attack / use (13 use_entity in L3
  only), the RL environment's `physicsEnabled = false`, game speed changes mid-run, the 1.21.2+ protocol paths. 
- Merge points for the orchestrator: section 2 (net's teleport confirm, `alive`, the overlay and `Digger::block_update`). **Done in stage 2b**
  (docs/proposed/bot-rust/bot.md section 2): `net::Config::confirm_teleport` off for bots, `State::is_alive` the source with `Body::alive` a checked
  mirror, the act hook clears predictions and ends digs on this connection's updates, the inventory owns `quickBarSlot`.
- **The tick is split** (`Body::tick_step` / `tick_update`, 2026-12-02): mineflayer emits `physicsTick` between the step and updatePosition, so a
  synchronous listener's look or keys reach the same tick's position packet. The FORMAT 4 move_a recording showed it (a reflex's forced look before
  the packet, MvS8 / MvW8); tests/act_l2.rs runs the update when its packet or another event comes (`resolve_update`), as rec::follow does.
- A third case of the oracle defect above: FORMAT 4 move_a MvN8 tick 1304 (one tick, 2 ticks after a server teleport to (-3.5, 68, -0.5), i.e.
  column (-1, -1), no world change on the wire; the server teleports it back at 80 001 ms). Recorded at 1efc3bb7, before the Mirror fix of section 5
  (822a4d49): the same cause. In `KNOWN` of both tests.

## 5. The JS fall-through

The oracle divergence of section 3.2 (the JS bot falls through blocks the server sent and is teleported back) is a defect of the JS bot's Rust world mirror, found and
fixed under TASK-20261201-087 (sections 3.2 and 4 point here).

**Cause.** `Mirror` in rust/aipcore/src/mirror.rs (compiled into src/core/aipcore.wasm; the JS bot's physics reads its cells from there by default on Fabric 1.21.1:
`CORE_RUST_PHYSICS` + `CORE_RUST_MIRROR`, `core.worldOf(bot)`) keeps a one-column read cache `last = (column key, slab slot)`. The cache started as `(0, 0)` (derived
`Default`), and an unload reset it to `(u64::MAX, 0)`. Both are real keys: `key(0, 0) = 0` and `key(-1, -1) = u64::MAX`. So, until the first read of some other column
replaced the cache, every cell of column (0, 0) (after any unload: of column (-1, -1)) came from slab slot 0, which holds the first column loaded (or the one that
reused that slot). The test bots spawn and build in exactly those two columns, at the world spawn. Their physics stood them on the wrong column, usually air at the
platform's height, so the bot fell and the server teleported it back. This repeated until any reader of another column (nav, the crew's planner, a physics read
across a chunk border) replaced the cache. That reader decides how long the fall lasts (place_b 2234: 3 038 ticks live; 3 588 in a replay where only the
physics reads), which is why the fall was intermittent.

The other suspects are cleared. `src/core/mirror.js` pushed every loaded column at attach and followed every load, unload and block update: right after attach, mineflayer's
chunk store and the mirror's contents differ only through the read path. Chunk order, prismarine's store and the fall guard are not involved.

**Proof.**
- `scripts/bot/fallthrough_replay.js` replays a corpus file's inbound packets into a real mineflayer bot (fake client) with src/native wired as the transport wires it. At
  each recorded tick it steps mineflayer's physics with the recorded keys and look from the recorded state, and compares the result with the recorded state (`--nodiff`).
  Without `--nodiff` it also diffs the mirror against mineflayer's store around the bot. That diff reads a box through the mirror and so repairs the stale cache itself:
  with the diff on, the old wasm did not reproduce Bd9b and BrE6. Results:

| File | Recorded server teleports | Old wasm (`--nodiff`): ticks unequal to the JS recording | Fixed wasm: ticks unequal (the replay stands where JS fell) | act L2 (Rust body) |
| :-- | --: | :-- | :-- | :-- |
| 2234 place_b Bld9 (column 0,0) | 210 | 0 in ticks 1..3 452 (then 130 in 3 453..3 588: the replay's cache stayed stale longer than live) | 216, ticks 2..3 038 | 214, ticks 2..3 038 |
| 2300 ironfarm Bd9b (column 0,0) | 71 | 0 | 74, ticks 2..156 | ticks 2..156 |
| 2044 place_a BrE6 (FORMAT 2, column -1,-1 after unloads) | 450 | 0 | 452, ticks 4 276..5 464 | 452 ticks from 4 276 |
| 2108 place_a BrE6 (FORMAT 2, column -1,-1) | 5 | 0 | 1, tick 4 620 | 1 tick |

  With the old wasm, the diff at place_b tick 1 already shows 83 of 125 cells around the bot differing (the mirror's air over mineflayer's stone at y 69). Column by
  column, the mirror's (0, 0) is the content of column (-1, 1), the first map_chunk of that connection.
- `tests/test_core_mirror_first_read_pure.js` (in tests/suite.txt) failed in all four cases before the fix: the first read of (0, 0) when another column was loaded first
  (read glass from (-1, 1) instead of stone); the first read of (-1, -1) after an unload; a column reloaded into a freed slot; and the Rust physics on a stone platform in
  (0, 0) with an empty column loaded first, which fell to y 57.7 instead of standing at 71. The Rust unit test `first_read_of_column_0_0_and_minus_1_after_unload_is_its_own`
  covers the same cases inside aipcore. The old randomized parity tests missed the defect because they always read column (-R-1, -R-1) first.

**Fix.** `last: Cell<Option<(u64, u32)>>`: `None` means empty, both at the start and after an unload, so no key value doubles as "empty". The wasm was rebuilt with
scripts/core/build.sh and the stamp updated. Hot-path cost: one Option match per read (same branch count as before).

As a control, the fixed wasm (`--nodiff`) reproduces the other FORMAT 3 files exactly: tags 2229 / 2357, mine_b, move_b, place_a 2252 (four bots) and ironfarm
Bd9a all have 0 unequal ticks. build_t Bd9a / Bd9b (1 / 4 ticks) and ironfarm Bd9b.2 (129 ticks from 17 852) differ by the same amounts under the old wasm. Those
gaps belong to the replay tool, which does not repeat mineflayer's own `bot.dig` writes into its world (act's `Overlay` does); the mirror plays no part in them.
`npm test`: 118 files green.

**Live (Fabric 1.21.1 test worlds 3 and 4, fixed seeds, the profile's speeds; scripts/bot/fallthrough_live.sh; "before" = the same checkout with the old wasm,
both arms side by side; 2026-12-02 00:00-00:45).**
- place_a, seed -4868116279633443435, x4, without the recorder (where the flake shows), 8 runs per arm. Before: 19/32 trials passed. 6 failed the flake's way,
  as in sch_c_Snk7wO4c3LgttS: `solid 0` at 1-3 s, all six in column (0, 0) or (-1, -1). Five of them follow a `reflex fall (17-39 blocks of air below)` on
  the platform. The sixth ended `stuck` in phase `start` at 2 s with no reflex line; it is the same signature but not proven to be the same cause. After: 15/28
  passed (one run lost to a harness error: `posOf` null). **0** failed that way, and the place_a runs had no reflex falls at all. The other failures appear in both arms and are not
  this defect: a bridge reported done with one or two cells missing (before 7 trials, after 9), `stuck` / `invalid_target` at a bridge edge, and 3 trials lost
  to `socketClosed` disconnects in one after-run. With the recorder, one run per arm: before 3/4 (one `stuck` at a bridge edge), after 4/4.
- place_b, seed -1779212649668294440, x3, recorded, 4 runs per arm: every run passed, with 2 server teleports per bot in both arms (the test's own). The
  210-teleport fall did not recur in the 4 before-runs: whether it strikes depends on which column a connection loads first and whether another reader replaces
  the cache before the bot stands still. Wall time per run was before 136 / 200 / 128 / 224 s and after 179 / 99 / 105 / 79 s. That is an observation, not a
  measured effect.
- act L2 on these 24 recorded connection files (96 296 ticks, both arms): 0 mismatches. The live runs do not contradict the fix, and the offline replay is the proof.

**The place_a x4 flake (sch_c_Snk7wO4c3LgttS) is this defect** for its signature failure: bridges cancelled about 2 s in with nothing placed. The corpus control
runs show the same picture: every `solid 0` failure there (control 2105, 2109, 2111 and corpus 2044 place_a) follows a `reflex fall` of 38-40 blocks in column
(0, 0) or (-1, -1). The recorder made the flake rarer because its extra work changed the timing of the first reads after a teleport. The remaining place_a
failures (a reported-complete bridge missing one or two cells) are a separate, still-open defect.

**What the Rust body must keep.** It reads its own `World` (`snapshot_for(bot)`, not aipcore's `Mirror`) and stands where the server says. That is correct. It must
not be made to reproduce these falls, and the `KNOWN` entries in tests/act_l2.rs stay exactly as they are: they mark this recorded JS defect in four old
recordings, and recordings made after the fix should not need them. Any Rust code that caches a column lookup (the Rust nav, crew and route running on aipcore's
`Mirror` share this fix) keeps "empty" out of the key space, as `Option` does, and has a test that reads column (0, 0) first and (-1, -1) right after an unload.
