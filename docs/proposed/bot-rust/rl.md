# BOT-RUST rl: the bot side of the RL environment in Rust (control level and skill level), DPOD file API byte-identical, the JS as the oracle

`TASK-20261201-087`, stage 3 (docs/implemented/BOT-RUST-v1.md section 5; the owner put src/rl in scope: "matrix work on one JS thread is slow; Python
stays for its libraries"). `rust/aipbot/src/rl/` ports src/rl. The external contract is unchanged: the two JSON-lines files of the DPOD file API
(docs/implemented/RL-INTERFACE-v1.md, DPOD `integrations/botsystem/PROTOCOL.md` v1), written as `JSON.stringify` writes them; the Python side
(DPOD, `rl3/`, `moe/`) cannot tell which runtime produced a stream. Python training stays Python.

## 1. Files

| File | Port of | What |
| :-- | :-- | :-- |
| `rl/js.rs` | (JavaScript itself) | `stringify` (key order as built, `Number#toString` digits incl. its even-tie rule and exponent forms, `\u00xx` escapes; NaN refused or null), `Object.keys` order, `Math.log1p` (V8's fdlibm), `js_round`, `localeCompare` for item names (ICU root order of `[a-z0-9_:.]`), `toPrecision`, mulberry32 |
| `rl/sha256.rs` | node crypto | the spec hash |
| `rl/spec.rs` | action_spec.js | `full` / `min` / `min_pitch`, `check`, `validate` (the JS error texts, incl. `Object.keys` of non-objects), `key_schedule`, `g6`, `Spec::hash` |
| `rl/goal.rs` | goal.js | `Goal::validate` (closed schema, the JS messages), `encode`, `assess` |
| `rl/observation.rs` | observation.js + mineflayer ray_trace.js + prismarine-world raycast | `category_of`, `obs_spec`, `observe`, `inventory_counts`; `block_at_cursor` / `entity_at_cursor` exactly as mineflayer (see section 4) |
| `rl/controls.rs` | controls.js | key schedule per tick, tick-counted digging, attack with cooldown, `use`: mineflayer's `placeBlock` (look, swing, block_place, settle on the server's update or 5 s) or `activateItem` |
| `rl/env.rs` | env.js | `McEnv`: `cmd` (RCON with the refusal patterns), `wait_for`, `run_ticks`, `preflight`, `reset`, `step` |
| `rl/drive.rs` | (mineflayer's loop) | `Drive`: one bot on its thread with explicit time: packets fed in order, then the kept packets and the mineflayer events to the env's listeners, the physics tick at the server's rate with the `physicsTick` hook between step and position update |
| `rl/space.rs` | skill_space.js | `vocab`, `SkillSpace` (`candidates`, `encode`, `observe`, `feat`, `last_nodes`), `obs_spec`, `action_spec`, `reason_list`, `describe`, `select` |
| `rl/reward.rs`, `rl/data/*.json` | crafter_reward.js, reward-v6.json, progress-list.json | `Table`, `CrafterReward` (`score`, `progress`), `PEvent`; the JSON files are copies (the test container sees only rust/): the L3 fixture compares them with what the JS loaded |
| `rl/progress.rs`, `rl/data/advancements.json` | progress.js, modpack/forgeaip-create.advancements.json | `ProgressTracker` (statistics request / reply, deltas, advancements, dawn, death) |
| `rl/damage.rs` | damage_log.js | `DamageLog` |
| `rl/board.rs` | live_board.js | `LiveBoard` (stats, warnings, snapshot, atomic write); it belongs to the skill env (tools/train-dash reads its file) |
| `rl/channel.rs`, `rl/events.rs`, `rl/rcon.rs` | jsonl_channel.js, events.js, rcon.js | the file channel, the event log (`toISOString`), the RCON client with multi-part replies (host::rcon stays the live checks' one-packet client; this one could replace it) |
| `rl/run_env.rs`, `rl/run_skill_env.rs`, `src/main.rs` | run_env.js, run_skill_env.js | `aipbot rl env <run_env.js args>`, `aipbot rl skills <run_skill_env.js args>` (same arguments, environment variables, exit codes) |
| `tests/rl_l3.rs`, `tests/fixtures/rl_pure.jsonl.gz`, `scripts/bot/rl_fixtures.js` | | L3 (section 3) |
| `scripts/bot/rl_episode.sh`, `rl_policy.py`, `rl_compare.py` | | the episode check on a test world (section 3.3) |

## 2. The piece the experts use

```rust
let voc = rl::space::vocab(&bot.kit.reg, None);          // experts/index.js vocabOf: skill_space.vocab(bot.registry, null)
let mut sp = rl::space::SkillSpace::new(voc);
let base = sp.candidates(&bot, &rules);                   // up to K, `wait` last; sp.last_nodes = the walker's reachable cells of this call
let f = sp.feat(&bot, Some([x + 0.5, y, z + 0.5]), 0.0, false);   // the candidate features
sp.cands = my_candidates;                                 // ExpertSpace overrides candidates(): set them, then
let obs = sp.encode(&bot, &rules, &progress, &last, &killed, clock);   // Json::Obj in the JS key order; append scan / cand_scan / cand_seen
```

`rules` is the bot's `skills::Rules` (`Rules::default()` for an RL bot; a work bot's `__noVines` / `__avoidFloor` are in its Rules, as fromBot reads them).
`K`, `CAND_F`, `CMDS`, `Cand {cmd, args, item, ent, feat}` are public. Committed first (cd51423d).

## 3. Parity

### 3.1 L3 on generated cases (`tests/rl_l3.rs` `pure`, fixture `tests/fixtures/rl_pure.jsonl.gz`)

`scripts/bot/rl_fixtures.js --pure` (node 20, the main checkout's node_modules read-only): the specs `full` / `min` / `min_pitch` at 1, 2, 4, 8 ticks and
`skills_v1` (JSON, hash, check), g6, 600 random actions (validation error text, key schedule), 400 random goals (normalised goal or the error text,
encoding, 6 assessments each), 60 sequences of 30 reward steps (score, terms, progress, kills, days, stage rewards incl. the `doc` stage), the
tables (the Rust copies of reward-v6.json / progress-list.json equal what the JS loaded), `categoryOf` of all 26 684 states of 1.21.1, both obs
specs, the vocabulary, REASON_LIST, `localeCompare` order of every item name, 5 000 numbers as JSON.stringify writes them and their `Math.log1p`,
mulberry32 and run_env's goal sampling. **All equal** (every number bit for bit, every string as written).

### 3.2 L3 on the real-server corpus (`tests/rl_l3.rs` `corpus`, fixtures `/mnt/data/forgeaip-play/corpus/rl-fixtures/`)

`scripts/bot/rl_fixtures.js --corpus` feeds every recorded inbound packet of a FORMAT 3/4 file to a real mineflayer bot (fake client, physics
off; its body, quick bar and inventory follow the recording's `tick` lines) and at every 300th tick (at most 50 per file) runs, with seeded random
episode inputs: observation.js `observe`, `SkillSpace.observe` (candidates, the reach flood, the view rays), mineflayer's `blockAtCursor`,
run_skill_env.js `countLogs` / `groundCell` / `describe`; then a **generated state** at the same moment (a random reachable cell, a random look
incl. exact zeros, random items put into the pack and armour slots) observed the same way. The Rust test drives one `Bot` through `rec::follow`
over the same file and computes the same at the same ticks (the generated state on a `Bot::fork` with set_slot packets). The damage log and the
progress tracker run on both streams. Result (2026-12-02, release):

| | |
| :-- | :-- |
| files | 24 (move_a x4, move_b x2, mine_b x2, place_a x2, place_b, place_c x4, build_t x2, container_b, tags, ironfarm x5) |
| sampled ticks | 704, each recorded + generated (1 408 observations of each kind) |
| candidates compared (cmd, args, item, ent, features) | 28 514 |
| damage rows / progress events (advancements, deaths) compared | 21 / 19 |
| differences | **0** (keys in order, numbers bit for bit) |
| negative control (the recorded state with the body 1 cm east) | caught at 704 of 704 ticks |

### 3.3 The episode check on a test world (`scripts/bot/rl_episode.sh`)

NEW test world 5 (Fabric 1.21.1, seed 20261202, speed 1), the world spawn and a forceloaded arena at (0, 121, 0). The JS control-level env
(`node src/rl/run_env.js`, MC_PLATFORM=fabric) and then the Rust one (`aipbot rl env`), each in a container on the world's network, each
answered by `scripts/bot/rl_policy.py` (the action of (episode, step) is a pure function of the two: every key mode, yaw / pitch deltas,
hotbar, attack and use), spec `full`, 4 ticks per step, 3 episodes (reach, collect one log, reach; 40 steps each), seed 7.

`scripts/bot/rl_compare.py`: **125 of 125 messages equal** (hello, 123 observations: steps 0 to 40 of three episodes, bye), every field except the envelope's
wall clock `t`: positions, velocities, look, grid, cursor, entities, goal vectors, rewards (episode returns -0.02790161488858086, 0,
0.3398331394917984 in both), terminated / truncated. Server-side randomness never reached the stream in this scenario (no drops picked up);
where it does (an item entity's spread, a pickup a tick later), the corpus L3 above is the exact check.

The skill-level env ran on the same world (`aipbot rl skills`, 1 bot, episodes of 0.05 day, the policy picks candidate (7e + 3s) mod n):
2 episodes, 52 commands (move_to, mine, tunnel, place, attack, wait), statistics deltas as progress events (mined grass_block, killed sheep, the
adventure/root advancement), sites rejected and used, exit at the end of the 6 site candidates (`sites_exhausted`). The JS skill env cannot run on
Fabric 1.21.1 (it creates a Forge bot and needs tools/tickrate's `tickrate`), so its parity is 3.2's.

### 3.4 Speed

| Measure | JS | Rust |
| :-- | --: | --: |
| control env, 120 steps of 4 ticks on the test world: mean step (wall, bounded by the server's 20 ticks/s) | 195.6 ms | 189.9 ms |
| same run, process CPU (cgroup) | 3.51 s | 0.37 s (9.6x less) |
| skill env, 52 commands in 185 s, process CPU | (not runnable on 1.21.1) | 2.23 s (0.012 core) |
| `SkillSpace.observe` per call (candidates, reach flood, 128 view rays; 1 408 corpus states) | 21.4 ms | 2.2-3.5 ms |
| observation.js `observe` per call | 2.21 ms | 0.017-0.034 ms |

A step is the server's 4 ticks (200 ms) plus the 25 ms settle either way: the steps per second on a live server are the same (4.4 - 5.1 / s per
bot); what the port removes is the CPU per step (the old 8-bot PPO's 26.8 kept steps/s were bounded by the JS env's CPU on one thread).
The per-call numbers: JS while writing the fixtures (4 node processes in parallel), Rust in the test (8 threads, release); both on this VPS.

## 4. JS behaviours kept for parity (each to change in both runtimes, after the switch)

| Behaviour | Where |
| :-- | :-- |
| mineflayer's `blockAtCursor` looks from position + `entity.height` (1.8, 1.5 crouching), not the eye, and returns nothing while yaw or pitch is exactly 0 (`!entity.pitch \|\| !entity.yaw`); prismarine-world's raycast tests the first cell with the shapes translated by the unfloored start | observation.rs |
| controls.js writes block_dig without `sequence` (minecraft-protocol writes 0) | controls.rs |
| On 1.21.1 the damage log has no damage-type names (the JS reads them from the login packet's codec, gone since 1.20.2: `type<id>`) and no death key (the NBT death message has no `translate` the JS reads: "?") | damage.rs |
| progress.js reports an advancement only when its key is in the Forge Create modpack's advancement table (data/advancements.json, copied) | progress.rs |
| A collect goal with two logs on a diagonal heading can floor both logs into one cell; the second setblock fails and the reset raises (episode script uses one log) | env.rs |
| JSON.parse's error text of an invalid `--goal` argument is V8's; Rust writes its own (the process ends with exit 1 either way) | run_env.rs |
| `space.cands[act.action && act.action.candidate]`: an action that is the number 0, or a candidate given as the string "3", selects a candidate | space.rs `select` |

## 5. Open

- **The skill env on Fabric 1.21.1** differs from the JS one by design, not by port: vocabulary of the 1.21.1 registry (the JS: minecraft-data
  1.20.1 + the Create table), vanilla `/tick rate` (the JS: tools/tickrate's `tickrate`), one thread per bot (the JS: one event loop). The hello
  carries the sizes; a learner trained on the Forge vocabulary needs its embedding tables rebuilt. Decision asked below.
- **attack** ends as `target_lost` when the target dies (skills.md section 5: client::State reports no entityDead yet); seen live (sheep).
- **Timing inside a pass**: the Rust bot handles packets at most `PASS_MS` (10 ms) after arrival, and after an RCON command it drains what came
  meanwhile; JS handles them as they arrive. The episode check showed no effect; a race the JS also has (a teleport ahead of its chunks: "ground is
  null") stays a race.
- **Not ported**: the Forge raw advancements parser (progress.js `parseAdvancements`: Fabric's packet arrives decoded), `forgeRegistrySync` naming.
- `host::rcon` (one packet per reply) and `rl::rcon` (multi-part, marker) are two clients; `host` could use `rl::rcon` (orchestrator, outside this part).

**Questions for the owner** (each with the recommended answer):

1. The skill env now speaks Fabric 1.21.1 (registry vocabulary, `/tick rate`). Keep the JS Forge env for the old checkpoints and train new ones on
   the Rust env? Recommended: yes; Forge is history (BOT-RUST-v1 section 1), the Python side reads the sizes from `hello`.
2. Fix the JS defects of section 4 (crosshair from the head top and blind at yaw 0, the damage names / death key on 1.21.1, the two-log scenario) in
   both runtimes after the switch? Recommended: yes, one deliberate change with the corpus re-recorded; the crosshair one changes what v1 policies saw.
