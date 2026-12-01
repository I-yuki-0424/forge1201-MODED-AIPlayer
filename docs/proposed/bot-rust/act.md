# BOT-RUST act: the bot's body and its per-tick loop in Rust (mineflayer's physics loop, the native physics, the fall guard, body.js, bot.dig)

`TASK-20261201-087` stage 2, part `act` (docs/proposed/BOT-RUST-v1.md section 2): `rust/aipbot/src/act/` is the body of one bot: what mineflayer's physics plugin,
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
after the column's chunk) evidently missed those updates. The FORMAT 2 runs show the same signature twice (2044 place_a BrE6 ticks 4276.., 452 ticks; 2108
place_a BrE6, 1 tick: the bot falls with no world change on the wire right after a teleport, the server teleports it back). The iron farm's Bd9b shows it at its first join (falls from the spawn platform at tick 2, teleported back for 156 ticks). Both FORMAT 3 cases are
listed in `KNOWN` of the test (file, last tick, reason); any other FORMAT 3 mismatch fails `scripts/bot/test.sh`.

**FORMAT 2** (the stage-1 corpus; reported, not asserted): 43 files, 546 179 ticks. State: 36 files equal on every tick; the other 7 are explained by the
missing inputs or the oracle: a key pressed and released between two ticks (move_a MvW6, 2 ticks: a jump queued in water), the fall guard's planned-drop columns
(`allow`, not in FORMAT 2: ironfarm Bd8a/d/g/h, 6 ticks, each a guard stop in Rust where JS had the column open), and the oracle divergence above (2044 and 2108
place_a BrE6). Before the dig prediction (`Overlay`) was in, the ironfarm files had 51-149 unequal ticks each: mineflayer's `bot.dig` writes air into its own world at the finish. Packets: the movement group is equal up to the first look or key change the ticks cannot show (unforced
looks, keys toggled between ticks), typically after 100-4 000 packets; that is what FORMAT 3 fixes.

## 4. Open issues

- **Oracle defect** (owner): the JS bot's physics world can miss block updates the server sent (place_b 2234, ironfarm 2300 Bd9b, place_a 2044 / 2108); the server corrects it with
  teleports. Recommended: fix in JS (src/core/mirror.js attach-on-first-use) or accept; the Rust body is not made to reproduce it.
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
- A third case of the oracle defect above: FORMAT 4 move_a MvN8 tick 1304 (one tick, 2 ticks after a server teleport, no world change on the wire;
  the server teleports it back at 80 001 ms). In `KNOWN` of both tests.
