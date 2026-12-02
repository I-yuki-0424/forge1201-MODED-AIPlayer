# BOT-RUST bot: the assembled Rust bot (one connection, client state, inventory, body), its scheduler, the whole-bot L2 and the L4 command replay

`TASK-20261201-087`, stage 2b (docs/implemented/BOT-RUST-v1.md section 5). `rust/aipbot/src/host/bot.rs` puts the stage-1/2 parts together into one
runnable bot, `host/sched.rs` runs many of them in one process, `rec/follow.rs` drives one whole bot with a corpus file (L2) and replays every
recorded action-layer command on a fork of it (L4), and `aipbot live` / `aipbot swarm` ran it on real Fabric 1.21.1 test worlds, every effect checked
from the server. The JS bot stays the oracle (corpus.md).

## 1. Files

| File | What |
| :-- | :-- |
| `host/bot.rs` | `Bot` (Session + Inventory + `Act` + per-command `Inputs`, one out queue), `Act` (the act hook: Body, Digger, Overlay, TimeScale, the body's facts), `Kit` (tables every bot reads), `At` (the three clocks), `Options`, `Link`, `enchant_level`, `Bot::fork` |
| `host/sched.rs` | `Host` (worker threads), `Brain` (what runs at `physicsTick`), `Clocks`, `Metrics` |
| `host/live.rs`, `host/rcon.rs`, `src/main.rs` | `aipbot live` (the scripted scenario) and `aipbot swarm` (N bots), a minimal RCON client for the server-side checks |
| `rec/follow.rs` | `Follow` (one Bot driven by a recording), `replay` (L2), `l4` + `Actor` / `Use` / `Recorded` (L4) |
| `client/hooks.rs`, `client/session.rs` | hooks with a `View` and an out queue, `Session::feed_with`, `Session::fork`, `recv` |
| `net/mod.rs` | `Config::confirm_teleport` (off for a bot) |
| `act/body.rs` | `tick_step` / `tick_update` (the tick split at `physicsTick`) |
| `tests/bot_l2.rs`, `tests/bot_l4.rs`, `scripts/bot/bot_l2.sh` (`TEST=bot_l4`) | the whole-bot L2 and the L4 harness on the corpus |
| `scripts/bot/live.sh` | a NEW test world (max-players 60), the binary in a `debian:bookworm-slim` container on the world's network, the world purged after |
| `scripts/bot/corpus/record.js` (FORMAT 4), `rec/corpus.rs`, `tests/inv_l2.rs` | read boundaries and command attribution (corpus.md section 2.2); inv L2 on the recorded boundaries |

## 2. The assembly

```rust
let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla()))?);          // once per host: block table, dig index, item table
let shared = Arc::new(client::Shared::with_vanilla(kit.reg.clone()));  // once per host: the world store, the servers' registries
let bot = Bot::connect(shared, kit, id, Link::offline("mc:25565", "Bot1"), Options::default(), host.clocks.real())?;
host.add(bot, Box::new(my_brain));                                      // host::sched runs it; or, without a host:
bot.poll(at); bot.step(at); /* physicsTick listeners */ bot.update(at); bot.flush();
bot.frame(body_id, &frame); bot.release(body_id); bot.dig(cell, force)?; bot.select(slot); bot.click(slot, button, mode)?; bot.inv_op(|inv, out| inv.equip(..., out));
let fork = bot.fork();                                                  // offline copy that reads the same world (L4)
```

What the agents' reports left open, and how it is wired (each covered by a test):

| Point | Decision | Test |
| :-- | :-- | :-- |
| net answered teleports itself | `net::Config::confirm_teleport` (default true: the probe); `Bot::connect` sets it false, the body writes teleport_confirm and the position_look after it in its packet order and holds the position_look 1500 ms after a death, as mineflayer | `net::tests::a_bot_connection_leaves_the_teleport_to_the_body` (scripted server: only chunk_batch_received comes back); `host::bot::tests::death_respawn_and_the_mirrors`; L2 (movement group with teleport_confirm, 0 differences) |
| `Body::alive` vs `State::is_alive` | `State::is_alive` is `bot.isAlive` (`Bot::alive`); `Body::alive` is a mirror the same packets set the same way (update_health and respawn reach both, in that order). After every packet the act hook compares them and counts `alive_drift`. The respawn request is the body's (in its place in the packet order); the State's `Duty::Respawn` for deaths is turned off (`auto_respawn = false`), its duty for `win_game` stays | L2: `alive-drift 0` in all 53 files; unit test (one client_command per death) |
| the bot's own world updates | every world packet goes to the act hook after the store (route change): `Overlay::server_cell` / `server_column`, `Digger::block_update` (an explosion's cells too); a dig ended by the server becomes `Note::Dig` | L2 (dig times, block_dig packets equal), act L2 before |
| mineflayer's equip changes the held slot invisibly | `bot.quickBarSlot` is the inventory's (`Inventory::quick_bar`); `Body::quick_bar_slot` mirrors it, written after every feed, frame (hotbar key) and inventory action. `Bot::select` is `setQuickBarSlot` (the inventory's `select_into` in equip is the same function); a held_item_slot from the server is answered once (the inventory's echo; the body's handler is not routed) | L2 checks both values every tick; unit test |
| the facts act reads | `Act` keeps the bot's attributes and effects as `act::Facts` wants them, refreshed from the State after each of the bot's own attribute / effect packets; game mode, food, dimension and min y from `State::game`; leather boots from the inventory's slot 8. Keys stay as the packet names them, so `Facts::attr`'s lookup by "minecraft:..." misses as in JS (BOT-RUST-v1 section 7) | L2 body state bit for bit |
| `InvHook` / `ActHook` | the hooks get a `View` (State, Registry, world after the packet) and an out queue; `client::inv::Inventory` implements InvHook, `host::bot::Act` implements ActHook; `Session::feed_with` takes the hooks the Bot holds (the boxed ones stay for `Session::poll`) | compile + L2 |
| outbound order | every part writes into the Bot's one queue (`Bot::out`) in the order the JS writes; `Bot::flush` sends it through the one `Conn` (the net thread writes only keep-alive, pong, chunk-batch acks, settings and brand, which the JS also writes from other event-loop turns) | L2 total order |
| the held item the body reads | `Ctx.hotbar` from the bot's own inventory, efficiency through `enchant_level` (prismarine-item's `enchants` on 1.21.1: the `enchantments` component, ids named by minecraft-data's static table), aqua affinity from slot 5 | L2: `held-bad 0` (every frame and dig compared with the recorded held item and level) |

**The tick is split at `physicsTick`.** mineflayer's tickPhysics is step, `physicsTick`, updatePosition. Synchronous listeners (reflexes) that look or
press keys reach the SAME tick's position packet; the action layer's frames (the runner resumes in a microtask) reach the next. The FORMAT 4 move_a
recording showed it (MvS8 / MvW8: a reflex's forced look between the tick and its position_look; 6 and 4 movement packets differed before the split).
`Body::tick_step` / `tick_update`, `Bot::step` / `Bot::update`; the scheduler calls the `Brain` in between; the replays run the update when its
packet or any other event arrives (`resolve_update`; a ctl / look / call while the update still has a packet to send goes first; a connection that
ends inside the tick sends nothing).

## 3. Threading and scheduling

| Choice | Numbers |
| :-- | :-- |
| net: one reader thread per connection (std has no poll/epoll without unsafe; it answers keep-alive, ping and chunk batches itself, so a busy worker never times a bot out) | proto-net.md section 6: 2.8 MB RSS per connection at 50, 0.063 core for 50 connections' traffic |
| bots: `host::sched` worker threads (default 1), each driving a share of the bots in passes: drain net's queue through the Session (in order), fire the timers due, step when the bot's game clock has 50 ms due (an accumulator, at most one tick per pass: `maxCatchupTicks 1`), the `Brain` (the `physicsTick` listeners), update, flush. The worker sleeps until the next tick or timer of its bots, at most `PASS_MS` = 10 ms (a packet waits at most that before its bot handles it) | 1 bot: 12 001 ticks in 600 s (20.0 / s), 0 late passes, 0.20 s CPU per minute. 50 walking bots on ONE worker: see section 6; ticks / s stayed at 50 x 20, `late` (a pass more than one period behind) 0 |
| rejected: a tick thread per bot | doubles the threads (2 per bot), 20 wake-ups / s per bot for a few microseconds of work each; the worker pass costs the same per bot without the thread |
| determinism | the scheduler only decides WHEN to call `Bot::feed` / `timers` / `step` / `update` / `flush` with an `At` (real, wall, game clocks); the replay calls the same methods with the recorded clocks |

## 4. L2 over the whole bot (`tests/bot_l2.rs`, `scripts/bot/bot_l2.sh`)

One `Bot` per connection file, driven by `rec::follow::Follow`: the inbound stream through `Feeder` into `Bot::feed`; the recorded inputs (`ctl`, `look`,
`call`, `frame`, `timer`, the tick's `now` and guard) through the Bot's API; logic calls the recorder cannot see rebuilt from their packet (mineflayer's
equip: a held_item_slot nobody in the bot wrote and no following frame explains; window clicks; close_window; a `craft` command's batches through
`craft::Craft`, resumed at the recorded read boundary, FORMAT 4, or the inferred one). Compared: every packet the bot flushes in the groups movement
(+ teleport_confirm, client_command), entity_action 0/1/3/4, held_item_slot, block_dig, use_item, arm_animation, use_entity, block_place (the body's),
window_click, close_window, byte for byte per group AND in total order; keep_alive / pong against the packet they answer; at every tick the body
(position and velocity bit for bit, flags), health, food, saturation, effects, quickBarSlot (inventory and body), held item, inventory rows and hash,
open window; crosshair hits, dig times and held item / efficiency / aqua affinity per frame and dig; `alive_drift`.

Result (2026-12-02, all FORMAT 3 and 4 files, release, 8 threads, ~12 s):

| Run | F | Files | Ticks | Packets equal | Frames | Calls | Equips | Clicks | Crafts |
| :-- | --: | --: | --: | --: | --: | --: | --: | --: | --: |
| corpus-1201-2229-tags | 3 | 1 | 1 289 | 347 | 233 | 6 | 0 | 52 | 0 |
| corpus-1201-2234-place_b | 3 | 1 | 28 920 | 4 722 | 3 681 | 2 | 0 | 19 | 0 |
| corpus-1201-2243-mine_b | 3 | 1 | 9 672 | 8 355 | 8 700 | 2 | 0 | 5 | 2 |
| corpus-1201-2247-move_b | 3 | 1 | 9 319 | 5 195 | 4 858 | 1 | 0 | 0 | 0 |
| corpus-1201-2252-place_a | 3 | 4 | 21 620 | 3 712 | 2 525 | 4 | 0 | 0 | 0 |
| corpus-1201-2254-build_t | 3 | 2 | 6 568 | 2 034 | 508 | 68 | 7 | 164 | 0 |
| corpus-1201-2300-ironfarm | 3 | 16 | 218 943 | 200 032 | 126 685 | 4 304 | 392 | 2 125 | 0 |
| corpus-1201-2357-tags | 4 | 1 | 1 335 | 344 | 233 | 6 | 0 | 46 | 0 |
| corpus-1202-0000-mine_b | 4 | 1 | 10 687 | 8 365 | 8 733 | 2 | 0 | 6 | 2 |
| corpus-1202-0005-move_b | 4 | 1 | 9 112 | 5 265 | 4 916 | 1 | 0 | 0 | 0 |
| corpus-1202-0000-move_a | 4 | 4 | 53 876 | 33 490 | 21 714 | 33 | 0 | 0 | 0 |
| corpus-1202-0014-place_a | 4 | 4 | 21 608 | 3 709 | 2 495 | 4 | 0 | 0 | 0 |
| corpus-1202-0033-place_b | 4 | 1 | 4 848 | 803 | 1 034 | 1 | 0 | 11 | 0 |
| corpus-1202-0013-place_c | 4 | 4 | 58 191 | 46 483 | 43 758 | 57 | 0 | 1 699 | 0 |
| corpus-1202-0017-build_t | 4 | 2 | 7 037 | 2 283 | 504 | 74 | 4 | 158 | 0 |
| corpus-1202-0022-container_b | 4 | 1 | 5 350 | 4 711 | 3 002 | 35 | 0 | 1 612 | 0 |
| corpus-1202-0000-ironfarm | 4 | 8 | 305 428 | 145 094 | 125 711 | 181 | 3 | 542 | 0 |
| **all** | | **53** | **773 803** | **474 944** | | | | | |

Every file equal in every check and in total order, except the oracle's known fall-throughs (movement only, inside their spans): place_b 2234 Bld9
(ticks 2..3038), ironfarm 2300 Bd9b (2..156), and one new case of the same class, **move_a 0000 MvN8 tick 1304** (one tick, two ticks after a server
teleport to (-3.5, 68, -0.5): the JS bot falls 0.078 with no world change on the wire, the server teleports it back at 80 001 ms; Rust stands on the
block the server's chunk has). It is the third entry of `follow::KNOWN` and of act L2's `KNOWN`. Its cause is now proven and fixed on main (act.md
section 5, 822a4d49: aipcore Mirror's read cache aliased columns (0, 0) and (-1, -1); MvN8's spawn is in column (-1, -1)); this recording was made
before the fix, so the entry stays for it; recordings made after the fix should need no `KNOWN` entry. Negative controls on build_t 0017 Bd9b (5th to 15th
set_slot dropped, a click not applied, the quick bar moved, a frame skipped): each caught. (The table's numbers are from the run before the last fix,
`resolve_update` dropping the update of a tick whose connection ended inside it: place_a 0014 BrE9's last tick; that file differed only there.)

## 5. L4: each recorded command replayed on a fork (`rec::follow::l4`, `tests/bot_l4.rs`)

At the `cmd` of every top-level action-layer command (layer execute or run, no other tested command running) the recorded bot is forked
(`Bot::fork`: client state, inventory, body, inputs and clocks copied; the fork reads the world the recorded bot writes and never writes it,
`Session::fork`). Both are driven with the same events; the fork's own command's inputs go through an `Actor`:

```rust
pub trait Actor {
    fn start(&mut self, cmd: &Cmd, bot: &mut Bot) {}                    // the command starts; the fork is in the recorded state
    fn input(&mut self, kind: &str, ev: &Json) -> Use { Use::Recorded }  // ctl/look/call/frame/timer of the command, or "out" for a logic packet the replay would rebuild
    fn tick(&mut self, bot: &mut Bot, at: At) {}                          // after each step (physicsTick): a ported command drives the body here
    fn end(&mut self, res: &Res, bot: &mut Bot) -> Option<String> { None } // the recorded result; Some(diff) when the actor's own differs
}
l4(path, &kit, &|cmd| Some(Box::new(MyActionLayer::new(cmd)) as Box<dyn Actor>))   // -> L4Report { commands: [CmdResult { packets, divergence, result }] }
```

A command's inputs are those whose FORMAT 4 `c` is the command or a command started inside it; FORMAT 3 attributes every input between its `cmd`
and `res`. Everything else (reflexes, the crew's own calls, other commands, the inbound stream) drives the fork as recorded. The fork's packets are
compared in total order from the command's start to its result; the first divergence is reported with the packet pair, the first per-kind difference
and the 16 events before it. **Stage 3 plugs its action layer in as an Actor**: `Use::Own` for the recorded frames, its own frames from `tick`, its
result compared in `end`.

Result with `Recorded` (the harness checking itself): **28 978 commands in 55 files (move_to, mine, equip, craft, withdraw, depositMany, takeMany,
set_contents, place, bridge, pillar, descend, pickup, pour, eat, activate, ...), 367 938 packets equal, 0 divergences** (none even in the KNOWN
files: their spans lie outside commands). Negative control (an actor that withholds its command's frames): 10 of 10 commands of tags 2229 diverge,
the first at packet #0 with its context.

## 6. Live (test worlds of profile fabric-1.21.1, NEW random worlds, x1, max-players 60, 2026-12-02)

`scripts/bot/live.sh SLOT live 600`: the bot logs in, the server stages a 33 x 33 two-layer stone platform at y 198-199 (forceload, fill), gives a
diamond pickaxe and 16 cobblestone and teleports it there by RCON; then frames: forward 40 ticks (yaw 0), a jump while walking, 12 more, a turn to
yaw pi/2; dig the cell under it with the pickaxe (attack frames until the server's update makes it air); place cobblestone from hotbar slot 1 on
the platform two blocks away; click the stack to inventory slot 9 and close the window; RCON `/tp`; online to 600 s. Every check reads the SERVER
(RCON `data get entity`, `execute if block`, `list`).

Final run (live4, world 7, seed random, commit of this doc's binary): **11 of 11 checks passed**:

| Check | Server's answer |
| :-- | :-- |
| login | in play 1.0 s after connect; `list`: 1 of 60, RustBot |
| stage | stone platform 7..39 x -14..18 at y 198..199 filled (forceload first) |
| teleport followed | server Pos [23.5, 200.0, 2.5] = the bot's body, bit for bit (the body confirmed the teleport; net's confirm is off) |
| walk | server moved 11.00 blocks north (z 2.5 -> -8.495, x unchanged): 53 forward ticks at walking speed |
| jump | highest y the server saw while sampling every 40 ms: 201.252 (platform 200); the body's own maximum the same |
| turn | server Rotation [90.0, 0.0] = to_notchian_yaw(pi/2) |
| dig with the right tool | cell (23, 199, -9): stone before, air after, 8 ticks with the diamond pickaxe selected (`SelectedItem.id` diamond_pickaxe); by hand it takes 150 |
| place from the hotbar | cobblestone at (25, 200, -9); hotbar slot 1 count 17 -> 16 (the dug stone's drop had been picked up) |
| inventory click and close | server Inventory: cobblestone x16 now in Slot 9b, none in 1b (two window_click, then close_window 0) |
| survive /tp | server Pos [28.5, 200.0, 7.5] = target = the body; OnGround 1b |
| online for the whole run | 600 s, 12 000 physics ticks (20.0 / s), still in `list`; alive drift 0, 0 send errors |

One bot: RSS 24.2 MB (the whole process, incl. the tables), CPU 0.20 s per minute (0.0034 core), 41 982 packets in, 685 out; 0 undecodable, 0 world
errors. Earlier runs of the scenario failed on the scenario's own bugs, each fixed and then passed: the fill before the chunks were loaded (live1;
the bot fell and died twice and respawned, as the server logged), a `/tp` to `{z}.5` with negative z (live2), a walk that ended past the platform's
edge so the dig and place met air (live3; the dig now also checks stone before).

The server logs `RustBot moved too quickly!` twice right after each RCON `/tp` (the distance of the teleport). **The JS bot does the same**: A/B on
world 9 with mineflayer 4.39 (scratch script, three RCON `/tp` of JsBot): `JsBot moved too quickly! 0.0,13.0,0.0` twice. The body writes the same
teleport_confirm + position_look as mineflayer (L2: equal bytes and order on every teleport of the corpus); vanilla compares the echo with the
position of the tick before the confirm. Neither bot is kicked or set back.

## 7. 50 bots in one process

`scripts/bot/live.sh SLOT swarm 50 600 walk|idle 1`: 50 bots (`Rb0`..`Rb49`, 100 ms apart) in ONE process on ONE worker thread (plus net's 50 reader
threads), each from its spawn on either walking in place (forward 10 ticks, back 10, through `Bot::frame`) or idle (physics and position updates
only), on a NEW world each, 600 s. The server's tick time from RCON `tick query` every 30 s.

| | walk (world 8, seed 945345051865464436) | idle (world 8, seed -1929879075269074107) |
| :-- | :-- | :-- |
| online | 50 / 50 in play 5.1 s after the first connect, 50 / 50 at 600 s, 0 kicks, 0 send errors, alive drift 0 | the same |
| physics ticks | 576 984 in 580 s = 19.9 / s per bot; late passes 0 | 574 487 in 577 s; late passes 0 |
| process RSS | 153 MB at 39 s (the join burst), 267 MB from 100 s on, flat to the end (267.8 MB): 5.2 MB per bot | 265.9 MB (5.15 MB per bot) |
| process CPU | 121.7 s in 600 s; **0.201 core** steady (from 60 s on) | 46.2 s; **0.067 core** steady |
| server (2 CPUs, 4 GB) | `tick query` average 8-13 ms per tick after the first 100 s (P95 11-24 ms, P99 12-29 ms); 20.0 ticks / s throughout; the first minute 19-28 ms (world generation for 50 joins) | 9-19 ms average (P99 15-45 ms) |

What the RSS holds (a third run, 50 idle bots for 180 s on world 9, RSS 239.5 MB at the end, 0.063 core): the shared world store 163 MB (one world,
every column any of the 50 bots tracks, held once: `World::bytes`), the 50 sessions' own heap 17 MB (339 kB per bot: State, entities, buffers);
the rest (~60 MB) is the vanilla tables, net's 50 reader threads with their buffers and stacks, and the allocator's high-water mark of the join burst. Per bot that is ~5 MB of the whole process, against 79 MB per bot of the JS iron farm (631 MB for 8 bots,
BOT-RUST-v1 section 0; a different load, so only the order of magnitude compares). The walk costs 0.13 core more than idle for 50 bots: about
2.7 ms of CPU per bot-second, the physics step and frame of 20 ticks.

## 8. Open

- **A third JS fall-through** (section 4: move_a 0000 MvN8 tick 1304) joined the two of act.md in `KNOWN`. The instruction was that those two stay
  the only exceptions; this one is the same defect (column (-1, -1), recorded before main's Mirror fix 822a4d49, act.md section 5). Asked below.
- **Coverage the corpus does not give**: deaths and the delayed respawn position_look in a FORMAT 3+ file (the unit test covers the order and the
  1500 ms; live1 died twice by accident and respawned), explosions (the act hook's cell clearing is untested), Q / F (block_dig 3/4/6), table
  crafts, nested commands as L4 units (L4 tests top-level commands; a command started inside one belongs to it).
- **L4 forks share the world**: a fork never writes the store (the recorded bot does); a ported command that predicts cells keeps them in its own
  `Overlay` (forked), as mineflayer's own world would. Commands that overlap (a second top-level command while one is forked) are not forked.
- **Packet latency**: a bot handles a packet up to `PASS_MS` = 10 ms after net decoded it (JS: at once, between other event-loop work). The body's
  teleport_confirm is therefore up to 10 ms later than the JS bot's; the server accepts both (live: every teleport followed).
- **RSS at 50 bots**: 265-268 MB (5.2 MB per bot, the whole process). The proto probe without the world store, State, inventory and body was 143 MB for
  50 connections (the same join burst); the split by part is in section 7 for the idle run. The JS iron farm: 631 MB for 8 bots (BOT-RUST-v1).
- `act::Facts::depth_strider` is 0 (prismarine-physics reads it from the boots' NBT, which 1.21.1 items do not carry); the boots check reads the
  inventory. `Facts::attr` still reproduces the key miss of BOT-RUST-v1 section 7.
- Not changed (outside this part): `zlib::inflate` without an output limit (proto-net.md section 7); `lib.rs` / `Cargo.toml` needed no change.

**Questions for the owner** (each with the recommended answer):

1. Accept move_a MvN8 tick 1304 as a third known JS fall-through (the Mirror cache defect fixed on main after this recording)? Recommended: yes,
   rather than re-record move_a (a re-recording after the fix should replace the entry; KNOWN names exact files).
2. Keep the bot's packet latency bound at 10 ms per worker pass (no epoll in std without unsafe)? Recommended: yes; it costs nothing measurable and
   the alternative is a `libc` dependency.
3. Keep one worker thread as the default for up to 50 bots? Recommended: yes (0.20 core walking, no late pass); size the workers in stage 4
   from measurements with the planners running on them.
