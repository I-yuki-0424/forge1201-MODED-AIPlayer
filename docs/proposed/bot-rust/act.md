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

RESULTS

## 4. Open issues

OPEN
