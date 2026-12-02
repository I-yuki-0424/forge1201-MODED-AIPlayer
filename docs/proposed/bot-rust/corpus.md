# BOT-RUST corpus: the format of the parity corpus recorded from the JS bot on real Fabric 1.21.1 test worlds

`TASK-20261201-087`, stage 1 (docs/implemented/BOT-RUST-v1.md section 4). The corpus is what the JS bot saw and did on a real server, recorded once and replayed into
the Rust bot as often as needed (L1 codec, L2 client state, L4 command): per bot connection every packet in and out (bytes and decoded object), every physics tick
(inputs and the state after it), every command with its result. Recorder: `scripts/bot/corpus/record.js`. Reader: `rust/aipbot/src/rec/corpus.rs`.

## 1. Recording

```bash
# one harness run with the recorder (it must be the first --require: it hooks minecraft-protocol, mineflayer and src/skills before they are used)
REPO=$PWD scripts/t26/run.sh N place_a.js NODE_ARGS=--require=./scripts/bot/corpus/record.js RUN=<run> [CORPUS_DIR=/out/corpus/<run>] [CORPUS_RAND=0]
# the corpus runs: each test of scripts/ci/plan.txt on a NEW world of its fixed seed at the profile's speed for it, or `ironfarm`; moved to /mnt/data/forgeaip-play/corpus/<run>/
scripts/bot/corpus/run.sh SLOT move_a tags place_a ...          # one world slot, tests one after the other; the world is purged afterwards
NOREC=1 scripts/bot/corpus/run.sh SLOT place_a                    # the same without the recorder (control-* runs: its overhead, section 4.2)
python3 -I scripts/bot/corpus/stats.py --total /mnt/data/forgeaip-play/corpus/corpus-*      # the numbers of section 4
docker run --rm --network none -v "$PWD":/w -w /w node:20-slim node scripts/bot/corpus/test_record.js [rust/aipbot/src/rec/fixture.evl.gz]   # recorder unit test (+ the Rust fixture)
scripts/bot/test.sh rec::                                         # the Rust reader's tests; with the corpus mounted (/corpus) it reads every recorded file
```

Where: `/mnt/data/forgeaip-play/corpus/<run>/` holds `<username>.evl.gz` per bot connection (a reconnect of the same name: `<username>.2.evl.gz`, ...),
`@process.evl.gz` (process-wide events), `harness.log` (the test's output), `report/` (the harness's own report when it writes one).
`/mnt/data/forgeaip-play/corpus/README.txt` has one line per run: run, test, seed, speed, arguments, exit code, wall time, connections, size, commit, verdict
(the harness's last "trials passed" / PASS / FAIL line). Up/harness logs: `corpus/logs/`. The directory is read-only input for the Rust tests; nothing in the repo.

What the recorder changes in the bot: nothing it decides. It reads what minecraft-protocol already decoded and serialized, mineflayer's state after each
tick, and the commands' arguments and results; Math.random returns the same values. It adds no `error` listener (it wraps `client.emit` instead) and one
`physicsTick` listener (prepended, read-only). Its cost is in section 4.

## 2. The file

`FORMAT = 8` (sections 2.4, 2.5, 2.7-2.9: 8 = 7 plus the station builder's units `builder_*`, the pit's `pit_*` and the build crews' claims `crew_*`; history: 1 = the first recording, which wrote negative zero as `0`; 2 writes it as `{"$f": "-0"}`, which L1 needs: 8 474 outbound packets of
the FORMAT 1 runs differed from the Rust encoder only by the sign of a zero; 3 = 2 plus the body's input events, section 2.1; 4 = 3 plus read boundaries
and command attribution, section 2.2; 5 = 4 plus the walkers and the experts, section 2.3. The reader reads all five; every field and event a format adds is optional, older files read as before). A file is a chain of gzip members (RFC 1952). Each member has FLG.FEXTRA with one subfield `AB` (SI1 = 0x41, SI2 = 0x42, LEN = 4) holding the
member's total size in bytes (u32 LE), so a reader steps from member to member without inflating to find the end (BGZF's idea; `zcat` reads the file as one
stream). A member holds about 256 KB of JSON lines; the recorder compresses on the thread pool and writes members strictly in order, flushes at least every 5 s,
and compresses whatever is left synchronously at process exit. A killed process (SIGKILL by `timeout`) loses at most the last 5 s; such a file has no closing
`stats` line. A plain one-member gzip file without `AB` is also accepted by the reader (read whole).

Each line is one JSON object with `e` = its kind. Lines are in the order the Node process handled them (one event loop: the order is total within a file).
`t` is ms since the file's `t0` (monotonic clock, 0.01 ms). Numbers are JS doubles written by `JSON.stringify` (shortest round-trip: Rust's `f64` parse gives
the same bits). Positions, velocities and look angles are unrounded.

### Encoding of decoded objects (`o`, `args`, `opts`, `r`)

minecraft-protocol's object as it is, key order kept (it is the order of the protocol's fields), with these tags:

| Value | Written as |
| :-- | :-- |
| Buffer / Uint8Array | `{"$b": "<base64>"}` |
| BigInt (i64 / u64 fields, e.g. keep-alive ids, `long` in NBT) | `{"$i": "<decimal>"}` |
| NaN, Infinity, -Infinity | `{"$f": "NaN"}` ... |
| -0 (FORMAT 2) | `{"$f": "-0"}` (also in tick fields: `vel`, `yaw` ...) |
| undefined object field, function, symbol | field left out (`null` inside an array) |
| Map / Set | `{"$m": [[k, v], ...]}` / `{"$s": [...]}` |
| nesting deeper than 64 | `{"$deep": 1}` |

Command arguments and results (`args`, `opts`, `r`) are encoded with a 64 KB budget: an event emitter (bot, client, service) becomes `{"$class": "<name>"}`, a
cycle `{"$cycle": 1}`, and a value over the budget `{"$cut": true, "keys": [top-level keys], "kept": {ok, reason, ticks, ms, phases}}`.

### Events

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `hello` | `format`, `version` (the client's game version, "1.21.1"), `username`, `run` (env RUN), `sha` (env RUN_SHA: the checkout's commit), `t0` (epoch ms of t = 0), `conn` (1, 2, ... per username), `pid`, `script`, `world` (T26_WORLD), `profile`, `speed` (GAME_SPEED at start), `recorder` | first line of every file; in `@process` `username` is "@process", `version` null |
| `in` | `t`, `s` (state: handshaking, login, configuration, play), `id` (packet id), `n` (minecraft-protocol's name), `b` (base64 of the decompressed packet after the id varint), `o` (decoded object), `rest` (only when the parser read less than the packet: base64 of the unread tail) | every inbound packet minecraft-protocol emits, at its `packet` event, before any handler runs |
| `out` | `t`, `s`, `id`, `n`, `b` (base64 of the serialized packet after the id, before compression), `o` (the params given to `client.write`) ; a `writeRaw` is `{"e":"out","t","s","raw":true,"b"}` with the whole raw buffer | when the serializer turns a written packet into bytes |
| `bad` | `t`, `s`, `id`, `b`, `msg` | an inbound packet the parser threw on (minecraft-protocol drops it; on 1.21.1 `declare_recipes`, id 119, every login) |
| `state` | `t`, `s` (new state), `from` | the client's protocol state changes |
| `tick` | `t`, `k` (tick number of the connection, from 1), `c` {forward, back, left, right, jump, sprint, sneak} (control state), `yaw`, `pitch` (entity look, radians, mineflayer convention), `st` {see below}, `rows` (only when the inventory hash changed, and on the first tick) | each mineflayer `physicsTick`, as its first listener: after the physics step was applied, before the position packet of that tick is written and before the action layer's listeners |
| `cmd` | `t`, `id` (per file from 1), `layer` (`execute` = src/skills/index.js execute, `run` = src/skills/runner.js run), `d` (nesting depth within the layer), `k` (tick count at the start), `name` (command name; for `run` the function's name), `args`, `opts` | a command starts |
| `res` | `t`, `id` (the `cmd`'s), `k`, `r` (the result: {ok, reason, detail, ticks, ms, phases, trace} for the action layer) or `throw` (the error's stack) | it ends |
| `end` | `t`, `reason` | the connection ends (the file is closed right after) |
| `err` | `t`, `where` (in, out, tick, client), `msg` | a client `error` event, or the recorder failed to encode one event (the event is then missing) |
| `stats` | `t`, `counts` {kind: lines before this one}, `raw` (uncompressed bytes), `recMs` (main-thread ms spent in the recorder) | last line of a file closed normally |

`st` of a tick: `pos` [x, y, z], `vel` [x, y, z], `onGround`, `isInWater`, `isInLava`, `isCollidedHorizontally`, `isCollidedVertically`, `health`, `food`,
`saturation`, `quickBarSlot`, `held` [name, count] or null, `inv` (FNV-1a 32 of the JSON of the rows, 8 hex digits), `win` {id, type} of the open window or
null, `effects` [[id, amplifier, duration], ...]. `rows` = [[slot, name, count], ...] of `bot.inventory.slots` (window slot numbering: 36-44 the hotbar).

`@process.evl.gz` holds what belongs to no single connection:

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `rand` | `t`, `v` [draws] | Math.random draws, batched: one line per run of draws within 1 ms (at most 512), always written before the next process event (CORPUS_RAND=0: off) |
| `cmd` / `res` | as above with `layer` `svc`: `name` the WorkService method, `args` the argument list | a work-service method is called (every public method except the read-only views the console polls and `rcon`: see `SVC_SKIP` in record.js) |
| `stats` | `counts`, `raw`, `conns`, `recMsAll` (recorder main-thread ms over all files), `cpuMs` (process CPU, all threads), `wallMs` | at process exit |

### 2.1 FORMAT 3: the body's inputs (the act L2 replay, docs/proposed/bot-rust/act.md)

FORMAT 2 records what the body did, not what drove it: a key pressed and released between two ticks, an unforced look, mineflayer's dig timers and the
clock of the one-second position update leave no trace a replay could use. FORMAT 3 adds (record.js `hookInputs`, `hookTimers`, `hookBody`; a call made inside
src/skills/body.js or inside mineflayer's digging.js belongs to that frame or dig and is not recorded again, decided from the call stack):

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `ctl` | `t`, `k` (the tick count), `a` {k: key, v} | `bot.setControlState` changes a key (any caller outside body.js: the crew, reflexes, clearControlStates) |
| `look` | `t`, `k`, `a` {yaw, pitch, force} | `bot.look` (also through `bot.lookAt`) outside body.js and digging.js |
| `call` | `t`, `k`, `n` (swingArm, attack, useOn, activateItem, deactivateItem, setQuickBarSlot, dig, stopDigging, _updateBlockState), `a` (attack / useOn: {id}; dig: {p, force, face, wt = bot.digTime(block), h = [held name, efficiency], aq}; _updateBlockState: {p, s}; else {a: args}) | the helper is called outside body.js and digging.js |
| `frame` | `t`, `k`, `b` (the Body object's number), `f` (the frame), `rel` (1: `release()`), `x` (the crosshair hits it computed: {e, d} or {c, f, p, d} or null), `held` {h, aq} as read before the frame | after `Body.apply` / `Body.release` returned (its packets come before this line) |
| `timer` | `t`, `k`, `kind` (`dig`: finishDigging, `swing`: the 350 ms swing interval) | mineflayer's dig timer callback runs (before it writes) |

The `tick` line gains `now` (the `performance.now()` value the physics loop ticked with: mineflayer's one-second update compares it) and `g` (the fall guard
{on, maxFall, allow: [["x,z", depth], ...]}, or null = not installed) whenever the guard changed (and on the first tick). The helpers are wrapped at their first
assignment (an accessor installed on the bot before mineflayer's plugins load), so the native physics' and other later wrappers go around the recording one.

### 2.2 FORMAT 4: read boundaries and the command of each input (the whole-bot L2 and the L4 replay, docs/proposed/bot-rust/bot.md)

| Field | On | What | Why |
| :-- | :-- | :-- | :-- |
| `r` | `in` | the connection's socket reads so far (`'data'` events of the client's socket, counted by a listener prepended at `setSocket`) | the read a packet came in |
| `m` | `in` | the synchronous run that emitted it, per connection from 1: a new run starts at the first packet after a microtask checkpoint (`queueMicrotask` closes the run) | an awaiting command (a craft's `await` for slot 0) resumes at the next microtask checkpoint, i.e. after the LAST packet of the run. A socket read alone is not that boundary: minecraft-protocol inflates compressed packets asynchronously (zlib on the thread pool), so the packets of one read arrive in several runs, and one run can follow another without a read between them |
| `c` | `out`, `ctl`, `look`, `call`, `frame`, `timer` | the id of the innermost recorded command of the SAME connection whose async context wrote it (an `AsyncLocalStorage` entered in the `cmd` wrapper; propagates through awaits, timers and the runner's `physicsTick` continuations); absent for reflexes, the crew's own calls, the service, net housekeeping and other bots' commands | the L4 replay gives a command's own inputs to the command's actor and replays everything else as the environment; FORMAT 3 has to attribute every input between `cmd` and `res` to the command |

Cost: the `in` line grows by ~16 bytes; `AsyncLocalStorage` puts a hook on every promise of the process (Node 20). No A/B control was run for
FORMAT 4 (section 4.2 is FORMAT 2's); process CPU per run is in `README.txt` (`cpuMs`). The microtask that closes a run is queued from the packet
hook and runs at the same checkpoint as the bot's own microtasks; the verdicts of the FORMAT 4 runs equal the CI history of the same seeds.

### 2.3 FORMAT 5: the walkers and the experts (nav L4, docs/proposed/bot-rust/nav-experts.md)

What a replay of nav's `go` needs besides the inbound stream, and the learned policies' inputs (record.js `hookWalkers`, `hookTemps`, `hookBotRules`):

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `cmd` / `res` layer `nav` | as section 2 (`args` the target, `opts` the options; `d` 1 when inside another recorded command of the connection) | src/nav/go.js `go` and `sweep`, shelter.js `shelter`, move3/walk.js `walk3`, route/router.js `route`, experts/index.js `drive` are called through their module (calls inside a module, e.g. go's own `sweep`, are part of the caller) |
| `cmd` + `res` layer `expert` | `name` pit / move3 / route; `args` the policy's inputs (`feats`, `glob`, `x`, `feat`, `ctx` as `{"$b"}` of the typed array, `mask`, `ban`, `temperature`, `model` name or null); `r` the decision | a policy decides (pit `choose`, move3 `act`, route `scores`): in the file of the running command's bot, else in `@process` as one `cmd` line with `r` |
| `temps` | `i` (the registry's number), `op`: `all` with `list` [{dim, x, y, z, item, kind, by, job, at}], `add` with `r`, `del` with `dim`, `c`; `c` (the command) when inside one | work/bot/temps.js `add` / `remove` / `load`, in EVERY open connection file (each file has the registry's history in its own order); `all` when a file opens or a registry is first seen or loaded |
| `bot` | `k`, `n` (__avoidFloor, __keep, __noCollect, __maxDrop, __noVines, __mineBox, __preempt), `v` (a function as `{fn: id}`) | the work layer assigns one of these on the bot |
| `fact` | `k`: `keep` (`f`, `c`, `v`: once per function and cell), `spots`, `wrongDim`, `tempItem`, `profile` ({minY}), `packBlocks` / `packCount` (the count go.js / view.js computed), `cancel` (the first time the walk reads its cancel set), `difficulty` (in every file); `v` | the walker reads the work layer (its `env` is wrapped with the same prototype chain; tempblocks.js `order` sees its caller) |
| `timer` kind `sleep` | `c` (the nav command), `ms` | a `setTimeout` armed in a nav command's own code fires |

The L2/L4 replays treat a `sleep` timer as no body input. Recorded 2026-12-02 04:13-04:50 on test worlds 7, 8, 9 (commit e1973a97): corpus-1202-0413-move_a
(3/4), -0426-tags (2/2), -0429-place_c (0/1 as every run on this seed), -0413-mine_b (1/1), -0417-move_b (1/1), -0421-place_a (2/4, the known x4 flake),
-0424-place_b (1/1), -0426-build_t (1/1), -0430-container_b (1/1), -0413-ironfarm (0/1, timeout by design); `README.txt` has every line.

### 2.4 FORMAT 6: the work layer's scripts, the job's hold-back, the walkers' turns (work bot L4, docs/proposed/bot-rust/work-bot.md)

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `cmd` / `res` layer `work` | `name` `script` (`args` the script, `opts` {sites: {reach, list}, policy (the janitor policy, its functions resolved, without the sites), box, within}) or `maintain` (`args` the policy, `opts` {sites}); `d` 1 when inside another recorded command | src/work/bot/script.js `runScript` and janitor.js `maintain` are called through their module (record.js `hookWork`) |
| `bot` `__reserve` | `v` the Map as an object {item: count} | a build job sets or clears the materials it holds back from temporary use (builder/run.js); the bridge's and the pillar's block choice reads it (tempblocks.js `freeHeld`) |
| `timer` kind `turn` | `c` (the nav command) | a `setImmediate` armed in a nav command's own code fires: the boundaries of a sliced search's slices (plan.js `searchAsync`); the packets between two markers are what the JS search's next slice saw |
| `timer` kind `turn` inside an action-layer command | `c` (the action-layer command) | the same marker for the walk planner's slices (src/skills/planner.js reachableAsync / planStepsAsync) inside `move_to` and the other walking commands; added under FORMAT 6 by the per-slice work (nav-experts.md section 5), older readers ignore it |

Readers: `rec::corpus::FORMAT` = 6; rec::follow forks on layer `work` too; act L2, rec::follow and nav L4 treat `timer` kind `turn` as no body input; nav L4's
prescan treats a walk inside a `work` command as top-level. Recorded 2026-12-02 on test world 7 (commit 20db7e8a's recorder, without the `turn` markers):
corpus-1202-0638-tags (2/2), corpus-1202-*-place_c (`README.txt`).

### 2.5 FORMAT 7: the reflexes, the operator's journey (work bot part 3, docs/proposed/bot-rust/work-bot.md section 8)

What a replay of the reflex watcher (work/bot/reflex.js) needs besides FORMAT 6: when its own waits end, what it reported, the rules that switch it
off; and the operator's `journey` as a command (record.js `hookTimers`, `wrapService`, `BOT_RULES`):

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `timer` kind `sleep` with `rx: 1` | `by` (`reflex`: reflex.js `sleep`; `inputs`: a src/skills/inputs.js wait the reflex awaits), `ms`; no `c` | a timer armed by the reflex's own waiting code fires (the arming frame is reflex.js or inputs.js; a helper's own timer, e.g. mineflayer equip's 500 ms, is not one). The bot: the async context the `__preempt` hook entered when the reflex fired |
| `fact` k `reflex` | `v` {n: onEvent's name (`reflex`, `reflex_end`, `reflex_placed`), d: its detail}; no `c` | bots.js `_reflexEvent` |
| `bot` `__builderOwns`, `__noReflexUntil` | as section 2.3 | a structure builder takes / gives back a bot's fall and breath rules; service/force.js's forced fall |
| `cmd` / `res` layer `work` name `journey` | `args` the journey's arguments, `opts` {sites} | commands.js `_journey` |

All are info for older readers (`timer` sleep is no body input, `fact` and `bot` without `c` are info-only). Readers: `rec::corpus::FORMAT` = 7.
Recorded 2026-12-02 on test world 5 and 6 (the branch's recorder, `corpus-pending/work3`): corpus-1202-1033-move_b (1/1; 14 reflex falls),
corpus-1202-1104-move_a (2/4 as the seed's history; 11 fights, 3 breaths, 4 journeys).

### 2.6 FORMAT 7, builder kinds: the station builder's decisions (builder L4, docs/proposed/bot-rust/builder.md)

Same FORMAT number (7), kinds of their own; older readers skip them, rec::follow treats them as info only (`info_only`: they write nothing
and say nothing about a tick's update). In the file of the unit's bot (record.js `hookBuilder`):

| `e` | Fields | When |
| :-- | :-- | :-- |
| `bplan` | `id` (the build job's number in the process), `digest`, `spec` {cells [[x, y, z, block, [[k, v]...]]...], origin, zones, mode, window, groundTop, weights (policy.fromEnv() when the job gave none), unknown (the blueprint's blocks `known` refused), units (plan seqs), sups} | before the first unit of that job on that connection |
| `bunit` | `ph` begin (`plan`, `unit`, `here`) / end (`plan`, `unit`, `r`: the unit's result) | around run.js `runUnit` |
| `bstation` | `plan`, `todo` (plan seqs), `from`, `avoid`, `skip`, `lateOk`, `diag`, `reach` ([x, y, z, answer] in the order the predicate was asked, null without one), `r` (the station: S, kind, serves [[seq, sup, temp, jump]], base, bridge [g, x, y, z, far], score), `dg` | after each `chooseStation` call made inside a unit |

### 2.7 FORMAT 8, builder kinds: the station builder's units (builder unit L4, docs/proposed/bot-rust/builder.md section 2.3)

What a replay of one unit (run.js `runUnit`) needs besides the packets and FORMAT 7: the unit as a command (so its children nest under it and rec::follow
forks at it), the job's state it reads at its start, and the other bots' places it reads (record.js `hookBuilder`, in the unit's bot's file):

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `cmd` / `res` layer `work` name `builder_unit` | `args` {plan (the `bplan` id), unit}; `opts` {now, me, lateOk, lastProgress, first [per area], waits, noStation, budget (this unit's counts), strand (this bot's {x, y, z, n} or null), strandHist (this bot's times), digWalk {"x,y,z": n}, wanted {item: time}, supplyMem [[item, ["x,y,z"...]]...], state (the ledger region `b0`'s unit states), sites {reach, list}, tempTry, bedsOwn}; `r` the unit's result | around runUnit (after `bunit` begin, before `bunit` end); its action-layer commands, work moves and walks are its children (`d` 1, `c` its id) |
| `builder_others` | `v` [[x, y, z]...]: what `env.others()` answered, one line per call, in order | each call of `env.others` during the unit (the wrapper is put on the env for the unit and taken off after) |

Older readers skip FORMAT 8 runs (`rec::corpus::FORMAT` checks); rec::follow treats `builder_*` as info only, and a `work` command it has no actor for is not
forked. Readers: `rec::corpus::FORMAT` = 8; tests/builder_unit_l4.rs (`work::builder::l4_unit`).

### 2.8 FORMAT 8, pit kinds: the pit's units (pit L4, docs/proposed/bot-rust/pit-jobs.md section 5)

What a replay of one pit unit (pit.js createPitJob's `runUnit`: the unit, then `unitTidy`) needs besides FORMAT 7: the plan it was cut from and the plan's
shared state when it starts (record.js `hookPit`). The other FORMAT 8 kinds (crews, builder) are their parts'; each part's kinds carry its prefix.

| `e` | Fields | Written when |
| :-- | :-- | :-- |
| `pit_plan` | `id` (the pit job's number in the process), `box` {x0, z0, x1, z1, top, bottom} as createPitJob got it, `ledger` (the crew ledger's options), `opts` {lanes, method, tile, road, plants} as createPitJob reads them (its defaults filled in) | once per job and connection, before that job's first unit on it (a construct job's pit phases are jobs too) |
| `cmd` / `res` layer `work` name `pit_unit` | `args` {plan: the `pit_plan` id, region, unit: the claim's unit object {unit, layer, row}}, `opts` {st: the plan's shared state at the unit's start {accepted, trees [[region, {busy, by, done, again, n, error}]], treeFailed, lakeFilled, floorPending (null when the plan has none yet), wrapping, clearPlants}, within: the env's `within`}; `r` the unit's result | each unit a worker runs (the job's `runUnit`) |

`pit_plan` is info only (rec::follow `info_only`). A `pit_unit` is a `work` command: the commands it issues are its children (`d` 1, `c` attribution), which
the other L4s still fork as before (they fork any command while no tested one runs). Readers: `rec::corpus::FORMAT` = 8. Recorded 2026-12-02 on test world 8
(this branch's recorder, `corpus-pending/pits2`): see pit-jobs.md section 5.

### 2.9 FORMAT 8, crew kinds: the build crews' claims (crew L4, docs/proposed/bot-rust/build-crews.md section 7)

FORMAT 8 (record.js `hookCrews`, installed before the work service loads src/build/job.js, whose `seen`, `View` and `feet` are taken at load).
Kinds prefixed `crew_` (other agents' FORMAT 8 kinds use their own prefixes); older readers skip them, rec::follow treats them as info only. In the
claiming bot's file:

| `e` | Fields | When |
| :-- | :-- | :-- |
| `crew_job` | `job` (the build job's number in the process), `spec` {lit: the .litematic's bytes (base64), placement {pos, rotation, mirror}} (null: not a construct job of the service) | before the first `crew_claim` of that job on that connection |
| `crew_claim` | `job`, `n` (the job's claim count), `m` (`claim` / `claimNext`), `args` {name, now (null: the JS default parameter, the first clock read), prev (claimNext: station, placed, dir), hasDefault / skipDefault}, `pool` ([[name, has an entity]] in the pool's order, null: no pool), `has` / `skip` (the pack's and the skip rule's answers by item), `clk` (every Date.now the job read in the claim, in order: the seams', the log's and the callbacks' own reads muted), `clkAt` (each read's src/build file:line), `tape` ([[question, answer]]: `s|x,y,z` seen, `f` feet, `v|<kind,free,fits,stands,placeable,nearLava,diggable,raw>|x,y,z` the View's rules, `b|x,y,z` botWorld blocks outside the stance's overrides, `w|k|kind|item|x,y,z|lean|noUnder|overrides` place.js ways' first answer, `c|x,y,z|x,y,z|lean|faces|overrides` clickable, `g|bot|block|item` getBack), `r` (the answer: null, {need: [[item, n]]}, {moveOff}, {station [x, y, z], run, tasks [[k, kind, 'D' for a descent, way]]}), `err`, `logs` (the job's log lines in the claim), `post` (the 21 state digests after it: crew_dump.js `stateLines`), `st` (the job before it: crew_dump.js `dump`, its tags in that file's head; includes `machineCache`, machine.js's 5 s answers kept on the target) | after a sampled claim: the first CREW_FIRST (default 40) of each job, then every CREW_EVERY-th (10), at most CREW_MAX (400) after the first ones |

A dump is the whole job (the iron farm's: ~2.5 MB of JSON), hence the sampling. The JS spends the dump's time before the claim, outside the clock it
records, so the claim's own time limits (60 ms scan, 250 / 400 ms seeds) are unchanged; the run's pace is not (CPU per run in README.txt).
Readers: `rec::corpus::FORMAT` = 8; tests/build_crew_l4.rs (the claims' L4) reads `crew_job` and `crew_claim`.

### Order and timing notes for the replayers

- `in` order is minecraft-protocol's emit order. Bundles (`bundle_delimiter` ... `bundle_delimiter`) are emitted together when the closing delimiter arrives,
  so their `t` is that moment, in wire order.
- The position / look packet of a tick follows its `tick` line (mineflayer's updatePosition runs after `physicsTick`); the native physics' sprint
  `entity_action` (src/native/index.js) is written during the step and so precedes it; inputs set by the action layer in reaction to tick k show up in tick k+1's `c`.
- The physics poll runs at the server's tick rate (`set_ticking_state`, src/transport/time_scale.js): `t` between ticks is 50 ms / speed. Ticks are not
  emitted while mineflayer skips physics (not in play, no position yet, chunk not loaded); `k` counts emitted ticks only.
- Cross-file order (bots of one process, and `@process`) is by `t0 + t` only.
- mineflayer's tickPhysics is step, `physicsTick`, updatePosition: the synchronous `physicsTick` listeners (reflexes that look or press keys at once)
  run BEFORE the tick's position packet, their `look` / `ctl` / `call` lines come between the `tick` line and that packet; the action layer's frames
  run after it (the runner resumes in a microtask). The replays split the tick (`Body::tick_step` / `tick_update`) and run the update when its packet
  or any other event comes (rust/aipbot/src/rec/follow.rs `resolve_update`); a `ctl` / `look` / `call` before the packet goes first. A connection
  that ends inside the tick writes no position packet.

## 3. The Rust reader (`rust/aipbot/src/rec/`)

`corpus::Reader::open(path)` is an iterator of `Result<Event, String>`, one member in memory at a time (inflated with `crate::zlib::gunzip`). `Event` is
`Hello`, `In(Packet)`, `Out(Packet)`, `Bad(Packet)`, `Tick`, `Cmd`, `Res`, `Rand {t, v}`, or `Other {kind, obj}` (state, end, err, stats). `Packet` = {t, state,
id, name, body: Vec<u8>, obj: Json, rest, msg}; `Tick` = {t, k, controls, yaw, pitch, st: TickState, rows}. `corpus::run_files(dir)` lists a run's files,
`corpus::count(path)` counts events by kind and returns what the file's `stats` line states (it accepts `corpus::FORMATS` = 1 to 6; `corpus::FORMAT` = 6 is what the recorder writes now). FORMAT 3's input events are `Other {kind, obj}`; `Tick` carries `now` and `guard`; FORMAT 4's `r`, `m`, `c` are `Packet::read`, `batch`, `cmd` (and `c` in the input events' JSON). `json::Json` keeps key order and reads the tags (`bytes()`,
`bigint()`, `float()`). Damaged input (cut member, bad gzip, bad JSON or base64) is an `Err`, never a panic.

Tests: `rec::json` (values, tags, bad input), `rec::corpus` on `fixture.evl.gz` (written by `test_record.js`: 2009 lines in 5 members), and
`recorded_corpus_reads_and_counts`, which with `AIPBOT_CORPUS` set (scripts/bot/test.sh: the corpus at /corpus) reads every file of every run and checks the
counts by kind against each file's `stats` line; it returns at once when the variable or the directory is absent.

## 4. Measured

Recorded 2026-12-01 on test worlds 6, 7 and 8 (Fabric 1.21.1 profile `w121`, each run on a NEW world of its fixed seed, at the profile's speed for the test),
checkout commits d3a28874 (FORMAT 1) and 043b75b2 / 9eeafc2d (FORMAT 2; the recorder is the same apart from negative zero). Runs, seeds and verdicts:
`/mnt/data/forgeaip-play/corpus/README.txt`. Use the FORMAT 2 runs below; the FORMAT 1 set (corpus-1201-19xx, -2002, -2006: same tests, same seeds) stays as the first recording.

### 4.1 The FORMAT 2 runs

| Run | Test (args of plan.txt) | Seed | Speed | Verdict | Conns | gz MB | raw MB | in | out | tick | cmd | Recorder / process CPU |
| :-- | :-- | --: | --: | :-- | --: | --: | --: | --: | --: | --: | --: | :-- |
| corpus-1201-2031-move_a | move_a DIST=500 | -3948922381433624433 | 1 | 3/4 | 4 | 85.7 | 672 | 984 000 | 29 558 | 40 047 | 438 | 22.1 / 134.1 s (16.5 %) |
| corpus-1201-2036-move_b | move_b | 7909747904445256419 | 3 | 1/1 | 1 | 6.4 | 55 | 108 360 | 5 002 | 8 295 | 502 | 2.1 / 29.4 s (7.2 %) |
| corpus-1201-2032-mine_b | mine_b DEPTH=8 | 8573729881198107154 | 3 | 1/1 | 1 | 5.1 | 43 | 89 715 | 8 520 | 10 289 | 4 125 | 2.1 / 26.1 s (7.9 %) |
| corpus-1201-2041-tags | tags | 1082013240725284109 | 1 | 2/2 | 1 | 3.5 | 29 | 13 724 | 516 | 1 355 | 22 | 0.9 / 7.5 s (12.4 %) |
| corpus-1201-2044-place_a | place_a | -4868116279633443435 | 4 | 1/4 (four more runs: 4/4 each) | 4 | 14.9 | 126 | 74 377 | 5 223 | 21 741 | 13 | 4.9 / 27.6 s (17.9 %) |
| corpus-1201-2040-place_b | place_b | -1779212649668294440 | 3 | 1/1 | 1 | 7.2 | 72 | 64 082 | 3 588 | 7 294 | 544 | 2.6 / 18.6 s (13.9 %) |
| corpus-1201-2044-place_c | place_c BOTS=3 | 8905895637385764084 | 1 | 0/1 | 4 | 68.0 | 677 | 277 049 | 58 361 | 59 128 | 3 852 | 23.8 / 191.7 s (12.4 %) |
| corpus-1201-2034-build_t | build_t sorter-cell BOTS=2 SEED_SITE=1 | 1910909542698516191 | 1 | 1/1 | 2 | 6.6 | 54 | 55 578 | 2 491 | 6 434 | 44 | 1.8 / 21.2 s (8.5 %) |
| corpus-1201-2047-container_b | container_b (ironfarm nether side) | 5477162645604014481 | 1 | 1/1 | 1 | 10.7 | 93 | 10 145 | 5 450 | 5 310 | 373 | 2.4 / 18.5 s (12.8 %) |
| corpus-1201-2038-ironfarm | build_t iron-farm-34 BOTS=8 LIMIT_MIN=20 SITE_BOX=14,76,8 | -4836043745211547969 | 1 | 0/1 (timeout by design: 8 897 of 17 621 cells still wrong) | 8 | 203.0 | 1 716 | 3 463 390 | 210 406 | 299 850 | 20 266 | 61.9 / 634.8 s (9.8 %) |

`cmd` counts both layers (`execute` and the `run` it calls); `res` equals `cmd` except where the harness ended with a command in flight (place_c: 1).
Conns counts files: place_c has a fourth connection (`Sh7`, the throw-away bot that uploads the blueprint as a Syncmatica placement, next to the crew Fm7, Fm7a, Fm7b); move_a's bots of the FORMAT 1 run reconnected once (8 files).
Every connection has exactly one `bad`: `declare_recipes` (play id 119), which minecraft-protocol 1.68 cannot parse on 1.21.1 and drops. `rand`: 24 draws
per process, all in the first second (module start-up); none during the tests. In total the FORMAT 2 set is 411 MB compressed, 3.5 GB of JSON, 5.1 M inbound packets.

Expected failures, matching the live CI history on the same seeds (scripts/ci/history: move_a 1-3/4, place_c 0/1 on every run of 2026-11-28): they are
recordings of what the JS bot does, failures included.

### 4.1b The FORMAT 4 runs (2026-12-02, test worlds 7, 8, 9, commit 1efc3bb7's recorder; `README.txt` has every line)

| Run | Test | Speed | Verdict | Conns | gz MB |
| :-- | :-- | --: | :-- | --: | --: |
| corpus-1201-2357-tags | tags | 1 | 2/2 | 1 | 3.5 |
| corpus-1202-0000-mine_b | mine_b DEPTH=8 | 3 | 1/1 | 1 | 5.2 |
| corpus-1202-0005-move_b | move_b | 3 | 1/1 | 1 | 6.1 |
| corpus-1202-0000-move_a | move_a DIST=500 | 1 | 3/4 (MvW8 failed) | 4 | 94 |
| corpus-1202-0014-place_a | place_a | 4 | 4/4 | 4 | 16 |
| corpus-1202-0033-place_b | place_b | 3 | 1/1 | 1 | 2.6 |
| corpus-1202-0013-place_c | place_c BOTS=3 | 1 | 0/1 (as every CI run on this seed) | 4 | 92 |
| corpus-1202-0017-build_t | build_t sorter-cell BOTS=2 | 1 | 1/1 | 2 | 7.8 |
| corpus-1202-0022-container_b | container_b (ironfarm nether side) | 1 | 1/1 | 1 | 7.0 |
| corpus-1202-0000-ironfarm | build_t iron-farm-34 BOTS=8 LIMIT_MIN=20 | 1 | 0/1 (timeout by design) | 8 | 199 |

### 4.2 The recorder's cost

A/B on the same seeds, same harness, one run at a time per world (`NOREC=1 scripts/bot/corpus/run.sh`, cpu.js prints the process's CPU, all threads):

| Test | Without recorder | With recorder |
| :-- | :-- | :-- |
| place_a (4 bots, x4, ~85 s) | CPU 12.5 / 12.7 / 13.6 / 16.8 s, RSS 194-240 MB; trials 4, 2, 2, 0 of 4 | CPU 27.1 / 27.4 / 27.6 / 27.8 / 28.6 s, RSS ~300 MB; trials 4, 4, 4, 4, 1 of 4 |
| iron farm (8 bots, x1, 33 min) | CPU 467 s, RSS 519 MB, 8 766 cells wrong at the limit, 6 event-loop stalls > 2 s | CPU 635 s (+36 %), RSS 534 MB, 8 897 cells wrong, 6 stalls |

The recorder roughly doubles the CPU of a short multi-bot test (+0.17 core) and adds a third to a long one; about half of it is on the main thread
(encoding, `stats.recMs`: 7-18 % of the process), the rest is deflate on the thread pool. It changed no verdict in a way that points at it: place_a passed
25 of 28 trials with it and 8 of 16 without; the failures without it are bridges cancelled 2 s in with nothing placed (`solid 0`), a flake of the test at x4
that the slower recorded runs hit less, not something the recorder causes. Build progress of the iron farm is the same within noise. A faster encoder was tried
(native `JSON.stringify` with swapped `toJSON` and a replacer; scripts/bot/corpus/bench_enc.js): identical output on 200 000 recorded packets but 30 % slower
than `enc`, so `enc` stays.

### 4.3 Inbound packets of all FORMAT 2 runs, by count (body bytes = the decompressed bytes after the id)

What the codec must decode first: the entity movement family (head rotation, velocity, move/look, relative move: 3.5 M of 5.1 M packets), block changes
and break animations, then the rest. `map_chunk` (17 013 packets, 652 MB) and `update_light` (58 MB) carry most of the bytes.

| state | packet | count | bytes |
| :-- | :-- | --: | --: |
| play | entity_head_rotation | 1020952 | 3062856 |
| play | entity_velocity | 874451 | 7870059 |
| play | entity_move_look | 822299 | 9867588 |
| play | rel_entity_move | 800840 | 7207560 |
| play | block_break_animation | 399062 | 4788744 |
| play | block_change | 150066 | 1491264 |
| play | entity_teleport | 140310 | 4209300 |
| play | animation | 138716 | 416148 |
| play | entity_update_attributes | 115863 | 5085294 |
| play | entity_equipment | 107520 | 1162371 |
| play | entity_metadata | 105323 | 900510 |
| play | world_event | 74487 | 1340766 |
| play | entity_look | 41968 | 251808 |
| play | multi_block_change | 41397 | 1163190 |
| play | sound_effect | 32732 | 1080156 |
| play | bundle_delimiter | 31858 | 0 |
| play | acknowledge_player_digging | 29421 | 88263 |
| play | set_slot | 26753 | 321081 |
| play | unload_chunk | 22930 | 206370 |
| play | update_time | 22341 | 402138 |
| play | custom_payload | 18410 | 541395 |
| play | map_chunk | 17013 | 652342866 |
| play | chunk_batch_start | 17000 | 0 |
| play | chunk_batch_finished | 17000 | 51000 |
| play | spawn_entity | 15927 | 860058 |
| play | entity_destroy | 14921 | 44763 |
| play | update_light | 14634 | 58200042 |
| play | entity_status | 12184 | 73104 |
| play | block_action | 2964 | 35568 |
| play | collect | 1539 | 9234 |
| play | keep_alive | 1412 | 12708 |
| play | update_view_position | 1270 | 6468 |
| play | position | 1179 | 42444 |
| play | unlock_recipes | 1051 | 40461 |
| play | player_info | 863 | 87231 |
| play | damage_event | 567 | 3459 |
| play | window_items | 517 | 198231 |
| play | tile_entity_data | 431 | 9870 |
| configuration | registry_data | 297 | 2154519 |
| play | open_window | 278 | 9768 |
| play | system_chat | 266 | 89718 |
| play | experience | 204 | 1224 |
| play | player_chat | 186 | 61320 |
| play | advancements | 181 | 258987 |
| play | update_health | 142 | 1278 |
| configuration | custom_payload | 54 | 4212 |
| play | world_particles | 51 | 2448 |
| play | abilities | 41 | 369 |
| play | game_state_change | 35 | 210 |
| play | spawn_position | 31 | 372 |
| play | set_ticking_state | 31 | 186 |
| play | entity_effect | 31 | 186 |
| play | difficulty | 29 | 87 |
| play | declare_commands | 29 | 39759 |
| play | initialize_world_border | 29 | 1131 |
| play | step_tick | 29 | 87 |
| login | compress | 27 | 81 |
| login | success | 27 | 648 |
| configuration | ping | 27 | 162 |
| configuration | feature_flags | 27 | 567 |
| configuration | select_known_packs | 27 | 2025 |
| configuration | tags | 27 | 1045791 |
| configuration | finish_configuration | 27 | 0 |
| play | login | 27 | 2916 |
| play | held_item_slot | 27 | 81 |
| play | server_data | 27 | 1458 |
| play | open_sign_entity | 9 | 81 |
| play | set_passengers | 7 | 39 |
| play | remove_entity_effect | 5 | 15 |
| play | hurt_animation | 3 | 18 |
| play | player_remove | 3 | 54 |
| play | spawn_entity_experience_orb | 2 | 60 |
| play | death_combat_event | 2 | 504 |
| play | respawn | 2 | 132 |
| play | enter_combat_event | 1 | 0 |
| play | end_combat_event | 1 | 3 |
