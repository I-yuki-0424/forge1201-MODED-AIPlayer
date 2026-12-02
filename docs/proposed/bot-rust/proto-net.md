# BOT-RUST proto and net: the protocol 767 codec generated from minecraft-data, and one connection per bot in the Rust host

`TASK-20261201-087`, stage 1 (docs/implemented/BOT-RUST-v1.md section 2). `rust/aipbot/src/proto/` decodes and encodes every packet of protocol 767
(Fabric/vanilla 1.21.1) with typed Rust values; `rust/aipbot/src/net/` runs one connection from the TCP handshake to play. Both are checked against
minecraft-protocol (the JS bot's codec) on generated fixtures and on the recorded corpus, and the connection was tested on a real test world.

## 1. What landed

| Piece | Where | What |
| :-- | :-- | :-- |
| Generator | `scripts/bot/gen_proto.js` (+ `gen_proto.sh`: Node in docker, then rustfmt) | minecraft-data's `pc/1.21.1/protocol.json` (what minecraft-protocol compiles) -> `rust/aipbot/src/proto/v767/gen.rs` |
| Schema patches | `scripts/bot/proto_patches.js` | corrections where minecraft-data disagrees with the server, applied by the generator and by the fixture maker (section 4) |
| Runtime | `proto/codec.rs` (reader, writer, ProtoDef helpers), `proto/json.rs` (minecraft-protocol's object shape), `proto/nbt.rs` (network NBT, text of a component) | the generic part; `gen.rs` is match arms and field lists over it |
| Version glue | `proto/v767/mod.rs` | `V767: Protocol`: the one place that maps 767's packets to the version-independent `Event`/`Out` of `proto/mod.rs` |
| Connection | `net/mod.rs`, `net/md5.rs` (offline UUID) | framing, compression, login, configuration, play housekeeping, channels, login-plugin hook, stats |
| Probe | `aipbot probe <host:port> <name> <seconds> [connections]` (`src/main.rs`) | stays online, drains every connection once per 50 ms tick, prints packets by name, RSS, CPU |
| Fixtures | `scripts/bot/codec_fixtures.js` (+ `.sh`) -> `rust/aipbot/tests/fixtures/codec-767.jsonl.gz` (0.4 MB) | objects from the schema serialized by minecraft-protocol's own compiled codec |
| Tests | `tests/codec_parity.rs`, `tests/corpus_l1.rs`, unit tests in `proto/*`, `net/*` | section 5 |

### The generated table

- Every state and direction is a module (`hand_s`, `stat_c`, `stat_s`, `logi_c`, `logi_s`, `conf_c`, `conf_s`, `play_c`, `play_s`) with `enum Packet { <Name>(<Type>), ..., Raw { id, body } }`
  and `decode(id, body)`, `id()`, `name()`, `write(w)`, `to_json()`, `from_json(name, j)`. An id outside the table stays `Raw`; a known id must consume its body exactly.
  Shared named types (Slot, SlotComponent, Particle, entity metadata, command nodes, ...) are in `types`. `v767::Packet` wraps the ten groups.
- ProtoDef to Rust: container -> struct (field names snake_case, JSON names kept); `option` -> `Option<T>` (`Box` only on recursive types); a `switch` whose
  non-void branches share one type -> `Option<T>` (most of them: boss_bar, teams, player_info, ...), otherwise an enum with one variant per distinct branch type;
  `mapper` -> newtype over the id with a const per name and a name table (an id outside the mapping is kept, as minecraft-protocol keeps the number);
  `bitflags` -> newtype with flag accessors; `bitfield` -> struct (`Position` is one); `registryEntryHolder(Set)` -> enum; anonymous switch/bitfield fields are
  flattened in JSON as minecraft-protocol spreads them (`Slot`'s item fields). `compareTo`/`count` paths (`../action/add_player`, `flags/has_redirect_node`) are
  resolved at generation time to the enclosing locals, so read and from-JSON run in one function per named type with nested containers inlined.
- Payload kinds the world/data modules decode themselves stay bytes: chunk data, light arrays, `custom_payload` bodies (keyed by channel), login-plugin data.
- Text components are network NBT (`Nbt`, with `text()` for a plain string); registry and tags packets are typed and also kept as raw bodies (`net::ServerData`).
- Hostile input: every read is bounds-checked; counts above 0xffffff or negative are errors; preallocation is capped by the remaining bytes; recursive named
  types are limited to 64 levels and NBT to 512; no `unwrap`, `expect`, panic or `unsafe` on network data (a fuzz pass over every id with random bodies is a test).

### Versions are tables

`proto::Protocol` is the contract `net` uses: `decode`, `meta`, `write`, `event` (packet -> `Event`: Disconnect, Compression, LoginSuccess, LoginPlugin,
CookieRequest, KeepAlive, Ping, KnownPacks, RegistryData, Tags, FeatureFlags, FinishConfiguration, StartConfiguration, Teleport, ChunkBatchStart/Finished,
CustomPayload, JoinGame, AddResourcePack, Other) and `make` (`Out` -> packet). A second version (Forge 1.20.1 = 763) is `gen_proto.sh` on its protocol.json into
`proto/v763/gen.rs` plus a ~250-line glue like `v767/mod.rs`, and `Conn<V763>`; `net` and everything above stay as they are. FML3 goes into a `LoginPluginHook`
(and the handshake host marker into `Config.host`), not into `net`.

## 2. The connection (`net::Conn<P>`)

Flow, matching minecraft-protocol 1.68.0 + mineflayer 4.39.0 byte for byte where they send something (the corpus' `out` events are the reference):

| Step | Sent |
| :-- | :-- |
| connect | `set_protocol` (767, host, port, next 2), `login_start` (name, offline UUID = v3 of "OfflinePlayer:<name>", as minecraft-protocol) |
| login | `compress` sets the threshold both ways; `login_plugin_request` -> the hook (default `NotUnderstood`: response without data, as vanilla); `cookie_request` -> empty response; `encryption_begin` closes (offline mode only; the cipher would wrap `Wire` and `write_frame`) |
| `success` | `login_acknowledged`, state configuration, `settings` with minecraft-protocol's defaults (en_us, 10, chat 0, colors, skin 127, right hand, no filtering, listing) |
| configuration | `select_known_packs` -> `KnownPacksReply::Empty` (as minecraft-protocol: the server then sends every registry entry with its data) or `Echo` (vanilla's answer); `registry_data`, `tags`, `feature_flags` collected into `ServerData`; keep-alive, ping; `finish_configuration` -> answer, state play, `Incoming::Configured(ServerData)` |
| play `login` | `minecraft:brand` "vanilla" (mineflayer's game plugin), then `settings` (mineflayer's defaults: en_US, view distance 12) |
| play | `keep_alive` echo, `ping` -> `pong`, `position` -> `teleport_confirm` (+ `position_look` echo when `echo_teleport`, for a client without physics: the probe), `chunk_batch_finished` -> `chunk_batch_received` with mineflayer's/vanilla's clamped running average (7 / ms per chunk), `start_configuration` -> `configuration_acknowledged` and configuration again |
| end | kick text, EOF, IO error, or `close()` (socket shutdown, as the vanilla client) -> `Incoming::Closed(reason)` |

1.21.1 has no `player_loaded` (1.21.4+) and no code-of-conduct step; resource-pack requests are delivered upward unanswered (as mineflayer without `acceptResourcePack`).

**Undecodable packets.** A known id whose body does not parse is reported as `Incoming::Bad {state, id, error, body}` and dropped; the connection goes on, as
minecraft-protocol does (it emits an error and drops the packet). Framing and decompression errors close the connection. This mattered at once: see section 4.

**Plugin channels.** `Channels` maps a channel name to a `Channel` handler (`payload(state, data, reply)`), in configuration and play; unregistered channels reach
the bot as packets. The server's `minecraft:brand` is kept in `ServerData`.

**Threads (choice and numbers).** std has no poll/epoll without `libc`/`unsafe`, so: one reader thread per connection with blocking reads (idle = no CPU, no
wake-ups; 1 MiB stack reserved, only touched pages count), which also answers keep-alive, ping, teleports and chunk batches itself so a busy bot loop can
never time a connection out. The bot side holds `Conn`: `send` frames and writes under a mutex from any thread (checking the packet belongs to the current
state, so a play packet during reconfiguration is refused before it reaches the wire); `rx` (an mpsc channel) delivers every decoded packet in order. The
host drains `rx` once per tick. Measured cost: section 6.

## 3. Choices and limits

- Compression out uses `zlib::zlib_stored` (stored deflate blocks): valid zlib, no compressor needed; client packets are small (largest seen: settings, 28 B).
- `varlong` (only in entity metadata `long`): minecraft-protocol reads it with 32-bit arithmetic (wrong above 2^31); Rust reads 64 bits. Fixtures keep it in 0..2^31.
- From a JS-shaped object (`from_json`), a missing integer or bool field encodes as 0/false and a missing float as NaN, as minecraft-protocol writes `undefined` (the corpus has `block_dig` without `sequence`).
- JSON shape: 64-bit integers as decimal strings (protodef's `[high, low]` pairs are accepted on input), buffers base64, UUID hyphenated, unknown mapper ids as numbers.
- **Inflate has no output limit** (`crate::zlib::zlib` is not mine to change): the frame header's claimed size is checked (<= 8 MiB, as vanilla) and the result must
  match it, but a hostile server can still make the inflater allocate before the check. Fix: an `inflate_limit(d, max)` in `zlib.rs` (one line in the loop); asked in the report.

## 4. Schema patches

`scripts/bot/proto_patches.js` (one so far): minecraft-data 3.119.0's 1.21.1 recipe-type mapper still lists `crafting_special_banneraddpattern`, removed in 1.20.5,
so every recipe type from 11 on is off by one. In the corpus minecraft-protocol fails on **every** `declare_recipes` ("Missing characters in string", the `bad`
events), and the unpatched Rust table failed too (`nbt: bad tag 18`). With the entry removed, all 1290 recipes of a Fabric 1.21.1 server decode with 0 bytes
left. The fixture maker applies the same patch to minecraft-protocol's codec, so the fixtures test the corrected schema. Other mappers are only as right as the
corpus shows (it covers what a survival bot meets; e.g. every particle type is not in it).

## 5. Tests

| Test | Result (2026-12-01) |
| :-- | :-- |
| `codec_parity` (fixtures): decode bytes == minecraft-protocol's object, re-encode == bytes, encode the JS object == bytes | **2770 fixtures over all 226 packets of 767, all equal** (every packet has a "min" and a "max" object and 8 random ones, 64 for packets with items, particles, metadata, commands, recipes; 58 slot component types, 33 metadata types, 25 recipe types, 24 command parsers covered). Negative control: three altered fixtures (one field, one byte, one i64) are each caught. |
| `corpus_l1` (AIPBOT_CORPUS, `scripts/bot/test.sh` mounts `/mnt/data/forgeaip-play/corpus`): every `in` decodes to its recorded object and re-encodes to its bytes; every `out` object encodes to its bytes | **23 files (6 runs), 1 840 073 lines, 1 651 304 packets equal, 0 different** in 43 s; 8474 `out` packets equal except a float `-0` the recorder wrote as `0` (`JSON.stringify(-0)` is `"0"`; counted, not a failure: both encodings decode to the same value); the 23 `declare_recipes` minecraft-protocol could not parse all decode in Rust (asserted). Skips when the corpus is absent. |
| `codec_parity::unknown_id_stays_raw_and_garbage_is_an_error` | raw passthrough; short and long bodies are errors; every id of login/configuration/play on random bodies: no panic |
| unit: `codec` (varints, bitfields, counts), `json`, `nbt` (round trip, 2000-deep hostile list rejected), `md5` (RFC 1321), `net` (offline UUID = Java's for "Notch"; a scripted server through compression, login plugin, known packs, a compressed registry, keep-alive, finish, teleport with echo, chunk batch) | pass |

Commands: `scripts/bot/test.sh` (all), `scripts/bot/test.sh --test codec_parity -- --nocapture`, `scripts/bot/gen_proto.sh`, `scripts/bot/codec_fixtures.sh`.

## 6. Measured

All on test world 9 (Fabric 1.21.1, profile `fabric-1.21.1`, a NEW random world, seed -4663946946119192105, game speed x1, 2 CPUs / 4 GB server), the probe in a
`debian:bookworm-slim` container on the world's network, 2026-12-01 20:07-20:20 JST. The probe decodes every packet and discards it (no world store yet), so
these are the costs of `proto` + `net` alone.

| Run | Result |
| :-- | :-- |
| 1 connection, 120 s | online the whole time, server log "logged in ... lost connection: Disconnected" (clean close); 72 254 packets in (3.4 MB on the wire, 16 MB of chunk data decompressed), **0 undecodable**; 453 `map_chunk`, 214 chunk batches acknowledged, 7 keep-alives answered, 1 ping, 1 teleport confirmed; process RSS 4.3 MB, CPU 0.35 s in 120 s (0.003 core) |
| **50 connections from one process, 300 s** (max-players raised to 60 by a compose override for this run) | all 50 in play 5.1 s after the first connect (100 ms apart), **50/50 online for 300 s**, 50 clean disconnects; 8 856 235 packets in (221 MB on the wire, 22 650 chunks), 0 undecodable; **RSS 143 MB (2.8 MB per connection), CPU 19.6 s total, 0.063 core steady** (6.3 % of one core for 50 bots' traffic, ~590 packets/s per bot: a new world full of mobs) |
| the same with `MALLOC_ARENA_MAX=2`, 150 s | 50/50 online, CPU the same (0.066 core), **RSS 483 MB**: fewer glibc arenas fragment worse under 50 reader threads; keep the default |

Reading: CPU is not the constraint for 50 bots (the server was: 108 % of its 2 CPUs during the run). The 143 MB is mostly the allocator's high-water mark
of the join burst (50 bots loading ~450 chunks each at once, decoded chunk packets queued until the 50 ms drain) and is not returned to the OS; idle per
connection it is ~1.9 MB (the 1-connection run). Unverified split; the world store of stage 1 replaces the per-bot chunk copies anyway.

**Build** (rust:1-bookworm container, clean target dir, includes aipcore): release (LTO, 1 codegen unit) 22.8 s, test profile (`--no-run`) 18 s;
`gen.rs` 27 113 lines / 684 KB after rustfmt; release binary 915 KB stripped; `size_of::<v767::Packet>()` 400 bytes. The corpus L1 test reads 1.84 M lines in 43 s.

## 7. Open

- `zlib::inflate` needs an output limit (section 3).
- The client layer (stage 2) will read packets through `v767` types (`play_c::MapChunk`, ...): typed, but version-bound. When a second version arrives,
  either the client gets a thin per-version adapter next to the glue, or the shared fields move into version-independent views in `proto`. Decide with stage 2.
- Corpus: the recorder writes `-0` as `0` and 64-bit values as `[high, low]` pairs (the L1 test aligns both); a `$f` tag for `-0` would make every `out` exact.
- `KnownPacksReply::Empty` is the default (minecraft-protocol's answer; the registries arrive with their data). Vanilla answers with its own packs; switch with the data module if wanted.
