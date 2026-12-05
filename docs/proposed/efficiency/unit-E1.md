# Efficiency unit E1: per-tick cost of the Rust bot host (rust/aipbot, rust/aipcore), 2026-12-06

Unit E1 measured the bot host's cost per bot and tick on the simulated CI run and removed the largest waste it could prove, without changing
what any bot sends (host_sim stays byte-identical). Scope: rust/aipbot outside build/ and circuits, rust/aipcore; tools/sim was read only.

## Measurement

- **BENCH** `tests/host_bench.rs` (ignored): the host_sim scenario (bots + `forgeaip-sim serve` in lockstep on the cached CI world) per mode,
  `idle` 50 bots / 400 ticks, `walk` 50 bots / 400 ticks (forward 10, back 10), `cmds` 16 bots (move_to + mine through the router). Run:
  `DIRTY=1 scripts/pc/rust.sh run 'cd rust/aipbot && cargo +1.99.1 test --release --test host_bench -- --ignored --nocapture'`
  (`BENCH_MODE=walk` runs one case). One line per case:
  `BENCH host_sim mode=walk bots=50 ticks=450 ms_per_tick=.. bot_us_per_bot_tick=.. client_us_per_bot_tick=.. poll=.. step=.. brain=.. rest=.. exchange=.. srv_tick=.. deliver=.. pump=.. rss_kb_per_bot=..`
  plus `BENCH idle_workers workers=4 secs=1 passes=..` (wake-ups of idle scheduler workers).
- **Phase timers**: `aipbot sim run ... --prof` (new; `Lockstep::prof`, `None` by default: the normal path reads no clock). Bots: `poll`
  (drain delivered packets: State, world store, inventory), `step` (physics), `brain`, `rest` (position update, flush); the simulated
  server's front end: `exchange` (client packets to serve, answers delivered), `deliver` (serve's tick answer -> packets), `pump` (the
  bots' connections decode what was sent), and `srv_tick` (serve itself, tools/sim, the control).
- **Instructions**: the owner's PC is shared with other sessions; wall times of the same binary varied up to 2x between runs. The figure of
  record is therefore `perf stat -e instructions:u` of the whole bench process (reproducible to 0.05 %), per commit; wall phase times are
  the minimum of three interleaved runs. Profiles: `perf record -g` on a frame-pointer build (`RUSTFLAGS=-C force-frame-pointers=yes`),
  callee breakdowns of the phase functions from `perf script` (`/usr/lib/linux-tools/6.8.0-151-generic/perf`; the `perf` on PATH does not
  match the WSL kernel).

Where the time goes (walk, frame-pointer profile, share of all samples incl. world loading): serve 50 %, world load 20 %, the front end's
deliver 9.6 % + exchange 5.4 % (overlapping 3 %), the bots' passes 8.4 % (poll 4.8, physics 1.8, brain 1.5) and their decode 4.7 %.
A bot costs about 20-40 us of CPU per tick here (poll + step + brain + decode), i.e. 50 bots use 1-2 ms of a 50 ms tick.

## Fixes and results

Whole-process user instructions (G) of the bench per mode, after each commit (exact, `perf stat`):

| commit | change | idle | walk | cmds |
|---|---|---|---|---|
| b53be6c6 | baseline (bench only) | 46.10 | 58.59 | 32.94 |
| 41a81f98 | sim front end: `send_chunks` returns at once when the client's chunk column is the one of its last full sweep (every column in view is already in `sent`; reset when `sent` is cleared); the chunk packet is built from the template's heightmaps only (the captured chunk's data and light were cloned and thrown away per column); palette map Fx instead of SipHash; per delivery with >= 16 packets an index name -> client instead of a scan of all clients per packet | 44.99 (-2.4 %) | 56.83 (-3.0 %) | 31.97 (-3.0 %) |
| 7598d4d1 | in-memory pipe: `MemRead::read` copies the ring's two slices (was a byte-by-byte drain), `Peer::send` writes length and body into the pipe without building the frame in a Vec first; net `Stats` maps on FxMap (SipHash per packet before; the report sorts them) | 43.33 (-3.7 %) | 54.87 (-3.4 %) | 31.35 (-1.9 %) |
| af290121 | `client::State` entities in a BTreeMap: `entities()` (the crosshair's targets in every `Bot::frame`, the observation, guards) gets ids >= 0 in order without collecting and sorting all entities per call; negative ids still by creation | 43.36 (0) | 54.44 (-0.7 %) | 31.21 (-0.4 %) |
| 1fa5e257 | live scheduler: a worker with no bot blocks on its channel (the host's `stop` drops the sender) instead of a pass every `PASS_MS` (10 ms) | (not in this bench) | | |
| **total** | | **-5.9 %** | **-7.1 %** | **-5.3 %** |

The savings are all in the aipbot share of the run (serve and loading are untouched): in walk 4.1 G of the roughly 15 G instructions the
aipbot side executes (estimated from the profile's 25 % share), about a quarter.

Wall time per phase, min of 3 interleaved runs (ms over the whole run), baseline -> all fixes:

| phase | idle | walk | cmds |
|---|---|---|---|
| exchange | 345 -> 257 | 574 -> 412 (-28 %) | 270 -> 121 |
| pump (bots' decode) | 423 -> 341 | 821 -> 648 (-21 %) | 255 -> 172 |
| deliver | 284 -> 258 | 631 -> 516 (-18 %) | 194 -> 147 |
| brain | 3.1 -> 4.2 | 240 -> 128 (-47 %) | 40 -> 14 |
| poll / step | 209 / 105 -> 238 / 107 | 392 / 165 -> 382 / 155 | 138 / 24 -> 117 / 13 |
| srv_tick (control, unchanged code) | 3200 -> 3523 | 4286 -> 4215 | 2300 -> 1908 |

Idle workers: `BENCH idle_workers workers=4 secs=1 passes=0 stop_ms=3` after the fix; before, each idle worker woke 100 times a second
(`thread::sleep(PASS_MS)` with no bot; derived from the code, the old binary has no such test). `aipbot serve --workers N` with fewer bots
than workers no longer burns those wake-ups.

## Tests run

- `tests/host_sim.rs` (determinism: the same run twice and at x200 give byte-identical outbound streams; trials pass), `client_l2`,
  `codec_parity` after each batch; the unit's finish check (fmt, clippy -D warnings, every aipbot and aipcore test) at the end.

## Looked at and left alone

- aipcore `nav.rs` search: flat node arena, Fx maps, one reused move buffer, per-slice caches cleared on purpose (the world may change
  between slices); nothing measurable to take.
- The sim front end's JSON path (serve answer `J` -> `to_json` -> `from_json` -> encode: `deliver` 9.6 % of walk) is the design of the
  front end (server.js parity); building packets directly would be a rewrite, not a local fix.
- `world::Snapshot` per physics step (one FxMap + Vec allocation, an RwLock read and an Arc clone per column): ~1 % of a bot's step.
- Bot-side decode (`V767::decode` 1.3 %, the mpsc send of each `Incoming` 0.4 %): generated code / std; left.

## Further candidates (not done)

| where | what | expected gain |
|---|---|---|
| tools/sim/src/serve/mob/track.rs:32, tracking.rs:29 (`view_r`, `view_chunks`) | `std::env::var("SIM_VIEW")` read and parsed on every call; called per watcher per tick (getenv was 1.8 % of the walk run). Read once (OnceLock) | ~1.5-2 % of a sim run (other units' scope) |
| tools/sim (`Tile::get`, `HashMap<(i32,i32,i32),_>` with SipHash: `hash_one` 4 % of samples) | Fx hasher for the position-keyed maps | several % of a sim run (other units' scope) |
| tools/sim `Section::from_blocks` (`[T]::contains` 2 %, at world load) | palette lookup by linear `contains` per block | load time |
| rust/aipbot/src/client/state.rs:613 (`State::events`) | nothing outside tests drains `take_events`: every bot holds up to `MAX_EVENTS` = 4096 events for its life and counts drops after | memory per bot (bounded) |
| rust/aipbot/src/bot.rs:121 (`Act::notes`) | one `Note::Dig` per dig, never drained (build/mover/moves.rs reads it by index): grows with every dig for the bot's life | memory over time (build/ scope) |
| rust/aipbot/src/net/mod.rs:600 | per inbound packet a stats lock and a map entry by name (0.45 % of walk after Fx); an array by packet id would be cheaper | ~0.4 % |
| rust/aipbot/src/bot.rs:661 (`with_ctx`) | every `Bot::frame` builds the crosshair's target list, the hotbar view and the facts even when the frame neither attacks nor uses; lazily only when the crosshair is looked through | ~1 % of walk (frame_or_release self 1.1 %) |
| rust/aipbot/src/host/sim_front.rs `send` / `deliver` | the same entity packet is shaped, JSON-converted and encoded once per receiving client; encode once per (name, params) | a large part of `deliver` |
