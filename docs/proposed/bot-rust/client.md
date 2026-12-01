# BOT-RUST client: the per-bot Session, the client State ported from mineflayer, the inventory and act hooks, the L2 replay

`TASK-20261201-087`, stage 2 (docs/proposed/BOT-RUST-v1.md section 5). `rust/aipbot/src/client/` is one bot's session: its connection (or a recorded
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
pub trait InvHook: Send { fn packet(&mut self, p: &aipbot::proto::v767::play_c::Packet); }
pub trait ActHook: Send { fn packet(&mut self, p: &aipbot::proto::v767::play_c::Packet); }
session.set_hooks(Box::new(my_inv), Box::new(my_act));   // NoHook for neither
```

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

(to be completed with the parity results)
