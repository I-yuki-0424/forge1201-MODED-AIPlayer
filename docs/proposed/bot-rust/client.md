# BOT-RUST client: the per-bot Session, the client State ported from mineflayer, the inventory and act hooks, the L2 replay

`TASK-20261201-087`, stage 2 (docs/implemented/BOT-RUST-v1.md section 5). `rust/aipbot/src/client/` is one bot's session: its connection (or a recorded
stream), its Registry, its place in the shared world store, and every piece of client state except the body (`act`) and the inventory (`client/inv`).
The JS bot is the oracle: mineflayer 4.39.0, prismarine-entity 2.6.0, minecraft-protocol 1.68.0, through the real-server corpus (corpus.md).

## 1. Files

| File | What |
| :-- | :-- |
| `client/session.rs` | `Session` (one bot), `Shared` (the host's `world::Worlds` and the Registries built from servers' data), `duty_packet` |
| `client/state.rs` | `State`, `Entity`, `Player`, `Game`, `Time`, `Experience`, `Abilities`, `Chat`, `Event`, `Duty` |
| `client/hooks.rs` | `InvHook`, `ActHook`, `NoHook`, `route` (which packet goes where) |
| `client/js.rs` | the JS number semantics copied (mineflayer conversions.js / math.js, `Math.round`, JS object key order) |
| `client/inv/` | the inventory and windows (the inventory agent's directory) |
| `rec/replay.rs` | the replay driver: a corpus file into a Session, `tick`/`out`/`cmd`/`res` to a `Driver` |
| `tests/client_l2.rs` | L2 over the corpus (section 5) |
| `scripts/bot/client_fixtures.js` | the oracle dumps: the corpus' packets into a real mineflayer (section 5) |

## 2. The hooks (the contract with `client/inv` and `act`)

```rust
pub trait InvHook: Send { fn packet(&mut self, p: &play_c::Packet, v: &View<'_>, out: &mut Vec<play_s::Packet>); }   // client::inv::Inventory implements it
pub trait ActHook: Send { fn packet(&mut self, p: &play_c::Packet, v: &View<'_>, out: &mut Vec<play_s::Packet>); }   // host::bot::Act implements it
session.set_hooks(Box::new(my_inv), Box::new(my_act));   // NoHook for neither; answers are sent at once
session.feed_with(incoming, &mut inv, &mut act, &mut out);   // hooks the caller holds (host::Bot); answers appended to `out` in order
```

(Stage 2b, docs/proposed/bot-rust/bot.md: `View` = the State, Registry and world after the packet; every world packet also reaches act after the
store; act also gets `update_health`, `entity_status`, `set_ticking_state` and the bot's own metadata, effects and attributes. `Session::fork` is a
read-only follower of the same world for the L4 replay.)

Every play packet is decoded once (by `net`) and dispatched in arrival order. For one packet the order is: **world store, State, inventory hook, act
hook**, so a hook sees the State and the world as they are after the packet. `hooks::route(p, me)` decides (`me` = the bot's entity id from `login`):

| Packet | world | State | inv | act |
| :-- | :-: | :-: | :-: | :-: |
| `map_chunk`, `unload_chunk`, `block_change`, `multi_block_change`, `tile_entity_data`, `chunk_biomes` | x | | | |
| `explosion` (cells to air in the store first; knockback is the body's) | x | | | x |
| `set_slot`, `window_items`, `open_window`, `close_window`, `craft_progress_bar`, `held_item_slot`, `open_horse_window`, `trade_list`, `craft_recipe_response` | | | x | |
| `login`, `respawn` | | x | x | x |
| the bot's OWN `entity_velocity`, `entity_teleport`, `rel_entity_move`, `entity_move_look`, `entity_look` (the body) | | | | x |
| entity packets of other entities, `spawn_entity*`, `entity_metadata`, `entity_effect`, `remove_entity_effect`, `entity_update_attributes`, `entity_equipment`, `entity_status`, `entity_head_rotation`, `entity_destroy`, `set_passengers`, `collect`, `animation`, `player_info`, `player_remove`, `update_health`, `experience`, `difficulty`, `game_state_change`, `spawn_position`, `update_time`, `set_ticking_state`, `step_tick`, `abilities`, `custom_payload`, `system_chat`, `player_chat`, `profileless_chat`, `kick_disconnect` | | x | | |
| `update_light` | | | | |
| everything else (`position`, `acknowledge_player_digging`, `block_break_animation`, `damage_event`, `death_combat_event`, `update_view_position`, `set_cooldown`, `vehicle_move`, `face_player`, ...) | | | | x |

The hooks read the State and the world through the Session between packets (`session.state`, `session.world()`, `session.registry()`); the
State keeps the bot's own entity record (effects, attributes, metadata, height when crouching) but never its position, velocity or look.
`State::abilities` (flying, may fly, speeds), `State::me()` effects and attributes are what the physics reads.

## 3. The State (what is kept, from where)

Each handler in `client/state.rs` names its JS origin; inside one packet the updates run in mineflayer's order (plugin load order:
entities, game, health, ...; listener order inside a plugin). `client::view::mineflayer_view` renders the State in the shape the oracle dumps.

| State | mineflayer | Notes (each one checked against mineflayer by the L2 fixtures unless marked) |
| :-- | :-- | :-- |
| `health`, `food`, `food_saturation`, `is_alive` | health.js | the first `update_health` emits `spawn` before the values are stored (its `once` listener); every packet with health <= 0 while dead queues a `Duty::Respawn` (`client_command` 0, as `bot.respawn()` with `respawn: true`) |
| `game` (level type, hardcore, game mode, dimension, min y, height, difficulty, max players, respawn screen, view distance, brand) | game.js | on 1.21.1 `hardcore` is always false (the worldState has no `isHardcore`) and `difficulty` is always undefined after a `difficulty` packet (mineflayer indexes its name table with the mapped NAME); the brand comes from the configuration phase's `minecraft:brand` |
| `time` (`big_time`, `big_age`, cycle; time, time of day, day, is day, moon phase, age derived) | time.js | the low half of an i64 is read SIGNED by protodef and mineflayer ORs it in, so a low half >= 2^31 sign-extends (ported; unit test) |
| `experience`, `oxygen_level`, `spawn_point`, `is_raining`, `rain_state`, `thunder_state`, `is_sleeping` | experience.js, entities.js (breath), spawn_point.js, rain.js, bed.js | any entity's `air_supply` sets the bot's oxygen level (mineflayer does not check the entity); sleeping = the bot's pose 2 or sleeping pos, waking = animation 2 |
| `entities` (`Entity`) | entities.js, prismarine-entity | every packet that names an unknown id creates a bare entity (`fetchEntity`), and mineflayer keeps those; type/name/kind/display name from the registry entry; fixed-point moves `d / 4096` added; angles via conversions.js; velocity `x * (1/8000)`; crouching changes height and eye height of ANY entity; equipment slots as sent (the bot's own equipment is the inventory's, not here) |
| entity metadata | entities.js | only indices 0 (flags), 1 (air), 2 (custom name), 6 (pose), 8 (an item entity's item) are kept: what mineflayer itself or our JS reads (`getCustomName`, `getDroppedItem`); mineflayer keeps all |
| entity `effects`, `attributes` | entities.js | JS object key order (effects by id ascending); attribute keys as minecraft-protocol maps them (`generic.movement_speed`) |
| `players`, `uuid_to_username`, `bot_player` | entities.js (`player_info` bitfield, `player_remove`) | JS object key order; `bot.player` stays set once named; skin data, chat session and display name text are not kept (nothing reads them) |
| `vehicle`, entity `vehicle` / `passengers` | entities.js (`set_passengers`) | a passenger not found in its old vehicle removes that vehicle's LAST passenger (`splice(-1, 1)`), as in JS (unit test) |
| `tick_rate`, `frozen`, `time_scale` | src/transport/time_scale.js | the client clock: GAME_SPEED at start, then tick rate / 20 clamped to [0.1, 10] (per Session; JS has one per process) |
| `abilities` | (none) | the last `abilities` packet: mineflayer keeps none, the body needs flying and the speeds (not checked: no oracle) |
| events (`take_events`), duties (`take_duties`) | the `bot.emit` calls our JS listens to | at most 4096 queued (then dropped and counted): the host drains them per tick |
| chat (`Event::Message(Chat)`) | chat.js + minecraft-protocol chat.js | position (system / game_info / chat), sender, the component(s), and prismarine-chat's `translate`: a system message's key, a player message's chat-type FORMAT string (`<%s> %s`; the 8 vanilla chat types' en_us strings are built in) |

Not kept, on purpose: light, the firework rocket duration (random, nothing reads it), skin textures, entity metadata beyond the five indices,
`entity.onGround` of other entities (mineflayer never updates it).

Findings about the JS bot that the port keeps (they are what the JS code reads today; changing them is a behaviour change, not a port):
`bot.game.difficulty` is always undefined on 1.21.1 (4 readers in src/); `bot.game.hardcore` always false; the server's attribute keys are
`generic.movement_speed` while src/native/physics/index.js looks them up by minecraft-data's `resource` `minecraft:generic.movement_speed`,
so the JS physics never sees the server's attribute values (`act`'s parity must keep that); `bot.oxygenLevel` follows any entity's air supply;
`bot.vehicle` is not cleared when the vehicle is destroyed (mineflayer listens for `entityGone` on the client instead of the bot).

## 4. The Session

```rust
let shared = Arc::new(client::Shared::new());                 // one per host: Worlds + Registries (one per distinct server data, shared by its bots)
let mut s = client::Session::connect(shared.clone(), bot_id, net::Config::offline("127.0.0.1:25620", "Bot1"),
                                     Box::new(net::NotUnderstood), net::Channels::default(), game_speed)?;
s.set_hooks(Box::new(inv), Box::new(act));
loop { s.poll(); /* once per tick: drains net, dispatches, writes duties (respawn) */ for e in s.state.take_events() { .. } }
// replay (no socket): Session::offline(shared, bot_id, "corpus", "Bot1", speed) + rec::replay::run(Reader::open(path)?, &mut s, &mut driver)
```

- The Registry: `Shared::registry_for(ServerData)` builds vanilla + the server's `registry_data` / `tags` once per distinct set of packet bodies
  (held weakly: freed when no Session uses it).
- The world: `login` -> `Worlds::enter(bot, server, worldState.name, Dim)` with min y / height from the dimension type the login names and the
  palette widths from the Registry (state bits = neededBits(highest state), biome bits = neededBits(the server's biome count)); `respawn`
  follows blocks.js (same dimension type: nothing; another type with the same name: `Worlds::reset`; another name: `enter`); `Closed` ->
  `leave` (also on drop). World packets go to the store with the bot's id (`map_chunk`, `multi_block_change`, `tile_entity_data`,
  `chunk_biomes` re-encoded to their body bytes, which L1 shows equal to what was received; `block_change`, `unload_chunk`, `explosion`
  from the typed packet). `Counts` has applied / shadowed / untracked / refused.
- `net` keeps the protocol duties (keep-alive, ping, teleport confirm, chunk batch acks, brand and settings on login); the Session adds only
  what mineflayer writes on its own: `client_command` 0 after a death (`Duty::Respawn`).
- A kick ends the connection inside `net` (`Incoming::Closed("kicked: ...")`); the `kick_disconnect` packet itself reaches the State only in a replay.

## 5. Parity (L2)

`rec::replay::run(reader, &mut session, &mut driver)` streams one corpus file: every `in` (and `bad`: Rust decodes what minecraft-protocol could
not) goes to the Session as net would deliver it (configuration server data collected into `Incoming::Configured`, the state changes around
login success / finish_configuration / start_configuration), `tick` / `out` / `cmd` / `res` / every event to the `Driver` (default methods
empty). `rec::replay::Feeder` does the inbound half alone for drivers of their own.

| Test (`tests/client_l2.rs`) | What | Result (2026-12-01, the 43 FORMAT 2 files of 14 runs) |
| :-- | :-- | :-- |
| `corpus_l2_state_fields` | at every recorded `tick`: `st.health`, `st.food`, `st.saturation`, `st.effects` (the bot's) equal, exactly; the Session refused no world packet and decoded every inbound packet; negative control (the smallest file with food off by one at tick 10) must fail | **546 179 ticks, 2 184 716 fields, 0 mismatches**, 13 s on 12 CPUs; control caught (23 mismatches) |
| `corpus_l2_mineflayer_fixtures` | every 250th tick and at the end: `client::view::mineflayer_view` of the State equals the dump of a real mineflayer fed the same packets (everything in section 3 except abilities: all entities with type, name, kind, position, velocity, angles, head yaw, size, effects, attributes, equipment, kept metadata, dropped item, crouching, vehicle, passengers; players; uuid map; game; time; experience; weather; sleeping; spawn point; vehicle; time scale) and the events emitted since the last dump (in order; frequent kinds counted); numbers bit for bit (-0 != 0); negative control (one coordinate off in its last bit) must fail | **2 204 dumps, 73 143 entity records, 0 differing**, 14 s; control caught |
| unit `client::tests`, `client::js` | the odd semantics on built packets: spawn before health, respawn duty while dead, difficulty undefined, game mode parse (NaN, out of range), signed low half of time, fetchEntity on unknown ids, player removal of the bot's own entry, `splice(-1, 1)`, time scale clamp; `Math.round`, JS key order | pass |

The fixtures: `scripts/bot/client_fixtures.js` builds a minecraft-protocol `Client` (no socket; its own `play` and `pluginChannels` plugins,
so login/configuration state changes, signed-chat events and the brand channel are minecraft-protocol's) under `mineflayer.createBot`
(physics off: the body is `act`'s), emits each recorded inbound packet as minecraft-protocol emits it (`packet`, then the name), and dumps.
World packets are not fed (nothing dumped depends on them; the store's parity is world.md's); `player_chat`'s i64 fields are given back as
protodef's `SignedBigInt` (the recording stored plain pairs, which minecraft-protocol's chat plugin cannot subtract from a BigInt).

```bash
docker run --rm --name cf-all --network none -v "$PWD":/w -v /home/coder/projects/forge1201-MODED-AIPlayer/node_modules:/w/node_modules:ro \
  -v /mnt/data/forgeaip-play/corpus:/corpus:ro -v /mnt/data/forgeaip-play/corpus/client-fixtures:/out -w /w node:20-slim \
  node scripts/bot/client_fixtures.js /corpus /out --every 250 --jobs 3 [run/file.evl.gz ...]      # 43 files in minutes (the iron farm's 8 the longest), 3.3 MB
scripts/bot/test.sh --test client_l2 -- --nocapture                                                 # both L2 tests (skip without the corpus)
```

(The worktree's `node_modules` mount point is left behind as an empty directory: `rmdir node_modules`.)

## 6. Measured

| What | Value |
| :-- | :-- |
| Session heap of its own (State + re-encode buffer; Registry and world shared), end of each file | 5-213 kB; median 57 kB |
| ... peak over each file (sampled every 100 ticks) | 38-268 kB; the largest with 206 entities (move_a, 500-block walk); ~0.7-1.2 kB per entity |
| `size_of` | `Entity` 352 B (+ equipment only once set, + kept metadata at 128 B a value), `Player` 112 B |
| Replay speed | the 43 files (3.4 M inbound packets incl. 17 k chunks through the store) in 13 s on 12 CPUs |

JS for comparison is not measured here (the JS bot's per-bot state is inside the 243-631 MB of BOT-RUST-v1's profile, chunks dominating).

## 7. Open

- Chat text: the State keeps the components and prismarine-chat's `translate`; the rendered `toString()` (translations with the en_us table,
  `%s` substitution, extras) is not ported. Our JS reads `message` only in src/build/drive.js (the bed's spawn message, by `translate`).
- Chat formats: only the 8 vanilla chat types' en_us strings are built in; a server-defined chat type with another vanilla key would give the key.
- `bot.vehicle` / `entity.vehicle` are ids: mineflayer holds the objects, so after a vehicle is destroyed and its id reused, JS keeps the old
  object while Rust names the new entity (7 `set_passengers` in the corpus; whether any vehicle id was reused is not checked).
- Abilities have no oracle (mineflayer keeps none).
- The live path (`Session::connect` + `poll`) is exercised only through `net`'s own tests and the replay; a run on a test world comes with `act`.
- Coverage is what the corpus holds: effects on the bot occur in two files only (place_c Fm7 and Fm7b, effect 23, e.g. 7 700 of Fm7's ticks),
  deaths in move_a MvW6 (2), set_passengers 7 times, game mode changes 10 times, the bot asleep in 22 dumps, no rain (rain.js is
  ported but has no oracle run yet); the unit tests pin deaths, passengers, time and game mode parsing on built packets.

